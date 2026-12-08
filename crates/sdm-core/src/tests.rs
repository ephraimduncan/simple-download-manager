use std::io::Cursor;

use rune_core::machine::{Attempt, Seq};
use uuid::Uuid;

use crate::model::{
    CategoryId, ClockTime, DoneAction, QueueConfig, SeedRatioPolicy, Segment, Settings,
};
use crate::protocol::{BrowserKind, HostRequest, PROTOCOL_VERSION, read_frame, write_frame};
use crate::rules::{extension_of, filename_from_url, resolve_destination};
use crate::state::clipboard::{self, ClipboardEffect, ClipboardEvent, ClipboardState};
use crate::state::connection::{
    self, ConnEffect, ConnEvent, ConnState, MIN_SPLIT_BYTES, initial_segments, steal_largest_range,
};
use crate::state::download::{self, DownloadEffect, DownloadEvent, DownloadState};
use crate::state::handshake::{self, HandshakeEffect, HandshakeEvent, HandshakeState};
use crate::state::queue::{self, QueueEffect, QueueEvent, QueueMode};

#[test]
fn dynamic_segmentation_splits_largest_remaining_range_in_half() {
    let mut segs = initial_segments(16 * 1024 * 1024, 4, MIN_SPLIT_BYTES);
    assert_eq!(segs.len(), 4);
    assert_eq!(segs[0].start, 0);
    assert_eq!(segs[3].end, 16 * 1024 * 1024);

    // Segment 0 finishes; segment 2 has moved least so it holds the largest remaining range.
    segs[0].current = segs[0].end;
    segs[1].current = segs[1].start + 2 * 1024 * 1024;
    segs[2].current = segs[2].start + 256 * 1024;
    segs[3].current = segs[3].start + 3 * 1024 * 1024;

    let orig_end = segs[2].end;
    let orig_rem = segs[2].remaining();
    let (donor_idx, stolen) = steal_largest_range(&mut segs, MIN_SPLIT_BYTES).expect("split");
    assert_eq!(donor_idx, 2);
    assert_eq!(segs.len(), 5);
    assert_eq!(segs[donor_idx].end, stolen.start);
    assert_eq!(stolen.end, orig_end);
    assert_eq!(segs[donor_idx].remaining() + stolen.remaining(), orig_rem);
    assert!((segs[donor_idx].remaining() as i64 - stolen.remaining() as i64).abs() <= 1);
}

#[test]
fn dynamic_segmentation_refuses_split_below_threshold() {
    let mut segs = vec![Segment { id: 0, start: 0, current: 0, end: MIN_SPLIT_BYTES }];
    assert!(steal_largest_range(&mut segs, MIN_SPLIT_BYTES).is_none());
}

#[test]
fn connection_machine_fences_stale_attempts_and_handles_trim_and_expiry() {
    let mut seq = Seq::default();
    let mut st = ConnState::Idle;
    let eff: Vec<_> = connection::step(&mut seq, &mut st, ConnEvent::Assign {
        segment_id: 0,
        start: 0,
        end: 1_000_000,
    })
    .into_iter()
    .collect();
    let attempt = match eff[0] {
        ConnEffect::OpenRange { attempt, .. } => attempt,
        _ => panic!("expected OpenRange"),
    };

    // Stale connected event is ignored.
    connection::step(&mut seq, &mut st, ConnEvent::Connected { attempt: Attempt(999) });
    assert!(matches!(st, ConnState::Connecting { .. }));

    // Matching connected transitions to Streaming.
    connection::step(&mut seq, &mut st, ConnEvent::Connected { attempt });
    assert!(matches!(st, ConnState::Streaming { cursor: 0, end: 1_000_000, .. }));

    // Range trimmed by work-stealer, then chunk finishes exact range -> RequestWorkSteal.
    connection::step(&mut seq, &mut st, ConnEvent::RangeTrimmed { new_end: 500_000 });
    let eff: Vec<_> = connection::step(&mut seq, &mut st, ConnEvent::ChunkWritten {
        attempt,
        bytes: 500_000,
    })
    .into_iter()
    .collect();
    assert_eq!(st, ConnState::Done);
    assert_eq!(eff, vec![ConnEffect::RequestWorkSteal]);

    // 403 error marks expired_link immediately without retry loop.
    connection::step(&mut seq, &mut st, ConnEvent::Assign {
        segment_id: 1,
        start: 500_000,
        end: 1_000_000,
    });
    let a2 = seq.current();
    let eff: Vec<_> = connection::step(&mut seq, &mut st, ConnEvent::TransportError {
        attempt: a2,
        now: 10.0,
        reason: "403 Forbidden".into(),
        status_code: Some(403),
    })
    .into_iter()
    .collect();
    assert!(matches!(st, ConnState::Failed { expired_link: true, .. }));
    assert!(matches!(eff[0], ConnEffect::ReportFailure { expired_link: true, .. }));
}

#[test]
fn download_machine_handles_refresh_link_checksum_and_seeding_ratio() {
    let mut seq = Seq::default();
    let mut st = DownloadState::Failed {
        reason: "403 expired".into(),
        stopped_pct: 64,
        expired_link: true,
    };

    // Refresh link keeps download moving into RefreshingLink -> Downloading.
    let eff: Vec<_> = download::step(&mut seq, &mut st, DownloadEvent::BeginLinkRefresh {
        new_url: "https://cdn.example.com/fresh.dmg".into(),
        previous_url: "https://cdn.example.com/old.dmg".into(),
    })
    .into_iter()
    .collect();
    let refresh_attempt = eff
        .iter()
        .find_map(|e| match e {
            DownloadEffect::VerifyRefreshedLink { attempt, .. } => Some(*attempt),
            _ => None,
        })
        .expect("VerifyRefreshedLink");

    download::step(&mut seq, &mut st, DownloadEvent::LinkRefreshFinished {
        attempt: refresh_attempt,
        ok: true,
        reason: None,
    });
    assert!(matches!(st, DownloadState::Downloading { .. }));

    // Transfer complete with expected checksum -> Verifying -> Finished.
    let eff: Vec<_> = download::step(&mut seq, &mut st, DownloadEvent::TransferComplete {
        needs_checksum: true,
        is_torrent: false,
        seed_policy: SeedRatioPolicy::Immediate,
    })
    .into_iter()
    .collect();
    let verify_attempt = eff
        .iter()
        .find_map(|e| match e {
            DownloadEffect::RunSha256 { attempt } => Some(*attempt),
            _ => None,
        })
        .expect("RunSha256");
    download::step(&mut seq, &mut st, DownloadEvent::ChecksumFinished {
        attempt: verify_attempt,
        matched: true,
        reason: None,
    });
    assert_eq!(st, DownloadState::Finished);

    // Torrent enters Seeding and stops cleanly when ratio 2.0 is reached.
    let mut t_st = DownloadState::Downloading { active_conns: 4 };
    download::step(&mut seq, &mut t_st, DownloadEvent::TransferComplete {
        needs_checksum: false,
        is_torrent: true,
        seed_policy: SeedRatioPolicy::Ratio(2.0),
    });
    assert!(matches!(t_st, DownloadState::Seeding { .. }));
    let eff: Vec<_> = download::step(&mut seq, &mut t_st, DownloadEvent::SeedProgress {
        ratio: 2.05,
        policy: SeedRatioPolicy::Ratio(2.0),
        downloaded: 1_000,
        uploaded: 2_050,
    })
    .into_iter()
    .collect();
    assert_eq!(t_st, DownloadState::Finished);
    assert!(eff.contains(&DownloadEffect::StopSeeding));
}

#[test]
fn queue_scheduler_enforces_time_window_concurrency_and_done_action() {
    let cfg = QueueConfig {
        id: "overnight".into(),
        name: "Overnight".into(),
        max_concurrent: 2,
        start_time: Some(ClockTime::new(1, 0)),
        stop_time: Some(ClockTime::new(7, 0)),
        speed_limit_bps: None,
        done_action: DoneAction::SleepMac,
        overnight_icon: true,
    };
    let d1 = Uuid::new_v4();
    let d2 = Uuid::new_v4();
    let d3 = Uuid::new_v4();
    let mut mode = QueueMode::Idle;

    // Outside schedule window (23:30) -> ScheduledWait, starts nothing.
    let eff: Vec<_> = queue::step(&mut mode, QueueEvent::Tick {
        now: ClockTime::new(23, 30),
        active_ids: vec![],
        pending_ids: vec![d1, d2, d3],
        config: cfg.clone(),
    })
    .into_iter()
    .collect();
    assert!(matches!(mode, QueueMode::ScheduledWait { .. }));
    assert!(eff.is_empty());

    // Inside window (01:05) -> starts up to max_concurrent (2).
    let eff: Vec<_> = queue::step(&mut mode, QueueEvent::Tick {
        now: ClockTime::new(1, 5),
        active_ids: vec![],
        pending_ids: vec![d1, d2, d3],
        config: cfg.clone(),
    })
    .into_iter()
    .collect();
    assert_eq!(mode, QueueMode::Running { active: 2 });
    assert_eq!(eff, vec![QueueEffect::StartDownload(d1), QueueEffect::StartDownload(d2)]);

    // When all downloads finish inside window -> triggers DoneAction.
    let eff: Vec<_> = queue::step(&mut mode, QueueEvent::Tick {
        now: ClockTime::new(2, 0),
        active_ids: vec![],
        pending_ids: vec![],
        config: cfg,
    })
    .into_iter()
    .collect();
    assert_eq!(mode, QueueMode::Completed);
    assert_eq!(eff, vec![QueueEffect::RunDoneAction(DoneAction::SleepMac)]);
}

#[test]
fn site_rules_take_precedence_over_file_extension_categories() {
    let settings = Settings::default();
    let gh = resolve_destination(
        "https://github.com/ghostty-org/ghostty/releases/download/v1.2.3/Ghostty-1.2.3.dmg",
        "Ghostty-1.2.3.dmg",
        &settings,
    );
    assert_eq!(gh.category, CategoryId::Programs);
    assert_eq!(gh.folder, "~/Code/Releases");
    assert_eq!(gh.matched_site_rule.as_deref(), Some("github.com"));

    let hf = resolve_destination(
        "https://huggingface.co/datasets/imagenet/resolve/main/imagenet-sample-val.tar.gz",
        "imagenet-sample-val.tar.gz",
        &settings,
    );
    assert_eq!(hf.folder, "~/Datasets");
    assert_eq!(hf.category, CategoryId::Compressed);

    let mov = resolve_destination(
        "https://developer.apple.com/wwdc25/sotu.mov",
        "sotu.mov",
        &settings,
    );
    assert_eq!(mov.category, CategoryId::Video);
    assert_eq!(mov.folder, "~/Downloads/Video");
    assert!(!mov.should_ask);

    let unknown = resolve_destination("https://example.com/file.xyz123", "file.xyz123", &settings);
    assert_eq!(unknown.category, CategoryId::Other);
    assert!(unknown.should_ask);

    assert_eq!(extension_of("archive.tar.gz").as_deref(), Some("tar.gz"));
    assert_eq!(
        filename_from_url("magnet:?xt=urn:btih:abc&dn=Sprite+Fright"),
        "Sprite Fright"
    );
}

#[test]
fn handshake_and_clipboard_state_machines_and_protocol_framing() {
    let mut seq = Seq::default();
    let mut hs = HandshakeState::Disconnected;
    handshake::step(&mut seq, &mut hs, HandshakeEvent::ClientAttached { now: 1.0 });
    assert!(matches!(hs, HandshakeState::AwaitingHello { .. }));

    let eff: Vec<_> = handshake::step(&mut seq, &mut hs, HandshakeEvent::HelloReceived {
        protocol_version: PROTOCOL_VERSION,
        browser: BrowserKind::Safari,
        extension_version: "0.1.0".into(),
        client_attempt: 7,
        now: 1.2,
    })
    .into_iter()
    .collect();
    assert!(matches!(hs, HandshakeState::Connected { browser: BrowserKind::Safari, .. }));
    assert_eq!(eff, vec![HandshakeEffect::SendHelloAck { accepted: true, client_attempt: 7 }]);

    let mut clip = ClipboardState::Watching { last_seen: None };
    let eff: Vec<_> = clipboard::step(
        &mut seq,
        &mut clip,
        ClipboardEvent::ClipboardText("https://developer.apple.com/videos/play/wwdc2025/256/".into()),
    )
    .into_iter()
    .collect();
    assert!(matches!(eff.first(), Some(ClipboardEffect::OfferUrl { is_magnet: false, .. })));
    // Repeating same clipboard URL emits no duplicate offer.
    let dup = clipboard::step(
        &mut seq,
        &mut clip,
        ClipboardEvent::ClipboardText("https://developer.apple.com/videos/play/wwdc2025/256/".into()),
    );
    assert!(dup.is_empty());

    // Frame round-trip
    let req = HostRequest::Ping { ts: 42 };
    let bytes = serde_json::to_vec(&req).unwrap();
    let mut buf = Vec::new();
    write_frame(&mut buf, &bytes).unwrap();
    let decoded = read_frame(Cursor::new(buf)).unwrap().unwrap();
    assert_eq!(serde_json::from_slice::<HostRequest>(&decoded).unwrap(), req);
}
