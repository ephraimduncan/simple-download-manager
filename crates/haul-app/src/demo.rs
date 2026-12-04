//! Deterministic demo dataset used by headless `--snap` scenes and UI tests.

use chrono::{Datelike, Duration as ChronoDuration, TimeZone, Utc};
use haul_core::model::{
    CategoryId, ChecksumStatus, ClockTime, DiskInfo, DoneAction, Download, DownloadSource,
    MAIN_QUEUE_ID, OVERNIGHT_QUEUE_ID, SeedRatioPolicy, Segment, SpeedHistory, TorrentFileItem,
    TorrentMeta,
};
use haul_core::state::download::DownloadState;
use rune::ColorScheme;
use uuid::Uuid;

use crate::app_state::HaulState;

/// Builds the deterministic dataset shown in `--snap` scenes.
pub fn paper_demo_state(dark: bool) -> HaulState {
    let mut s = HaulState::new_empty();
    s.appearance = if dark { ColorScheme::Dark } else { ColorScheme::Light };

    // Anchor "Today" to Tue 2 Dec 2026 12:06 local time.
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 12, 6, 0).unwrap();
    s.scene_now = Some(now);
    s.total_speed_bps = 50_900_000;
    s.disk = DiskInfo {
        volume_name: "Macintosh HD".into(),
        total_bytes: 504_761_904_761, // 58% used -> 212 GB free
        free_bytes: 212_000_000_000,
    };
    s.speed_history = SpeedHistory::from_samples(
        vec![
            9.0, 12.0, 15.0, 19.0, 23.0, 24.0, 23.8, 27.0, 30.0, 28.0, 30.5, 39.0, 44.0, 41.0,
            44.0, 48.5, 43.8, 38.0, 39.8, 41.0, 36.0, 36.0, 43.5, 46.8, 45.0, 48.2, 53.5, 50.0,
            43.5, 44.0, 44.5, 38.5, 36.0, 42.0, 44.8, 42.0, 44.0, 49.2, 46.5, 40.0, 40.0, 41.0,
            35.2, 32.0, 38.0, 42.2, 40.5, 43.2, 50.5, 50.0, 44.4, 44.8, 46.5, 41.2, 36.8, 41.5,
            45.2, 42.8, 44.4, 50.9,
        ]
        .into_iter()
        .map(|m| m * 1_000_000.0)
        .collect(),
    );


    let mk_time = |days_ago: i64, hh: u32, mm: u32| {
        let base = now - ChronoDuration::days(days_ago);
        let local_dt = chrono::Local
            .with_ymd_and_hms(base.year(), base.month(), base.day(), hh, mm, 0)
            .single()
            .unwrap();
        local_dt.with_timezone(&Utc)
    };

    // 16 connections of uneven length, each at its own progress, as `(relative length, percent done)`.
    let lane_specs: &[(u64, u64)] = &[
        (12, 75), (6, 35), (6, 60), (3, 100), (9, 30), (6, 50), (3, 90), (6, 20),
        (12, 35), (6, 30), (6, 25), (3, 80), (6, 15), (6, 35), (5, 10), (5, 20),
    ];
    let total_w: u64 = lane_specs.iter().map(|(w, _)| *w).sum();
    let wwdc_total = 3_200_000_000u64;
    let mut off = 0u64;
    let wwdc_segs: Vec<Segment> = lane_specs
        .iter()
        .enumerate()
        .map(|(i, &(w, pct))| {
            let len = wwdc_total * w / total_w;
            let cur = off + (len * pct / 100);
            let seg = Segment { id: i as u8, start: off, current: cur, end: off + len };
            off += len;
            seg
        })
        .collect();

    let id_wwdc = Uuid::from_u128(1);
    let id_sprite = Uuid::from_u128(2);
    let id_nils = Uuid::from_u128(3);
    let id_xcode = Uuid::from_u128(4);
    let id_blender = Uuid::from_u128(5);
    let id_obsidian = Uuid::from_u128(6);

    let torrent_buckets: Vec<u8> = vec![
        100, 100, 100, 100, 100, 100, 100, 100, 100, 100, 100, 50, 30, 0, 40, 0, 0, 20, 0, 30,
        0, 10, 0, 0, 20, 0, 0, 0, 30, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0,
    ];

    let torrent_files = vec![
        TorrentFileItem { index: 0, path: "sprite-fright-4k.mov".into(), size_bytes: 4_820_000_000, selected: true, downloaded_bytes: 1_900_000_000, is_dir_summary: false },
        TorrentFileItem { index: 1, path: "sprite-fright-1080p.mp4".into(), size_bytes: 1_210_000_000, selected: true, downloaded_bytes: 180_000_000, is_dir_summary: false },
        TorrentFileItem { index: 2, path: "stems".into(), size_bytes: 312_000_000, selected: false, downloaded_bytes: 0, is_dir_summary: true },
        TorrentFileItem { index: 3, path: "sprite-fright.en.srt".into(), size_bytes: 84_000, selected: true, downloaded_bytes: 84_000, is_dir_summary: false },
        TorrentFileItem { index: 4, path: "README.txt".into(), size_bytes: 4_000, selected: true, downloaded_bytes: 4_000, is_dir_summary: false },
    ];

    let mk_done = |id_n: u128, name: &str, host: &str, cat: CategoryId, size: u64, days: i64, hh: u32, mm: u32| Download {
        id: Uuid::from_u128(id_n),
        name: name.into(),
        host: host.into(),
        source: DownloadSource::Http {
            url: format!("https://{host}/{name}"),
            referrer: None,
            cookies: None,
            user_agent: None,
            etag: None,
            last_modified: None,
            supports_ranges: true,
        },
        state: DownloadState::Finished,
        category: cat,
        save_dir: format!("~/Downloads/{}", cat.label()),
        file_path: format!("/Users/demo/Downloads/{}/{name}", cat.label()),
        queue_id: MAIN_QUEUE_ID.into(),
        done_action: DoneAction::Notify,
        total_bytes: Some(size),
        downloaded_bytes: size,
        speed_bps: 0,
        max_connections: 16,
        speed_limit_bps: None,
        segments: Vec::new(),
        torrent: None,
        added_at: mk_time(days, hh, mm),
        added_from: "Chrome".into(),
        finished_at: Some(mk_time(days, hh, mm)),
        duration_secs: Some((size / 4_200_000).max(1)),
        avg_speed_bps: Some(4_200_000),
        page_count: None,
        expected_sha256: None,
        checksum: ChecksumStatus::Unchecked,
    };

    let mut pdf = mk_done(7, "Inspection-Report-1482-Maple-Ave.pdf", "spectora.com", CategoryId::Documents, 8_400_000, 0, 11, 18);
    pdf.page_count = Some(64);
    let mut node = mk_done(10, "node-v24.11.0.pkg", "nodejs.org", CategoryId::Programs, 74_600_000, 1, 18, 3);
    node.checksum = ChecksumStatus::Matched { sha256: "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08".into() };

    s.downloads = vec![
        Download {
            id: id_wwdc,
            name: "102_hd_platforms_state_of_the_union.mp4".into(),
            host: "devstreaming-cdn.apple.com".into(),
            source: DownloadSource::Http {
                url: "https://devstreaming-cdn.apple.com/videos/wwdc/2025/102/102_hd_platforms_state_of_the_union.mp4".into(),
                referrer: None, cookies: None, user_agent: None, etag: None, last_modified: None, supports_ranges: true,
            },
            state: DownloadState::Downloading { active_conns: 16 },
            category: CategoryId::Video,
            save_dir: "~/Downloads/Video".into(),
            file_path: "/Users/demo/Downloads/Video/102_hd_platforms_state_of_the_union.mp4".into(),
            queue_id: MAIN_QUEUE_ID.into(),
            done_action: DoneAction::Notify,
            total_bytes: Some(wwdc_total),
            downloaded_bytes: (wwdc_total * 41) / 100,
            speed_bps: 24_600_000,
            max_connections: 16,
            speed_limit_bps: None,
            segments: wwdc_segs,
            torrent: None,
            added_at: mk_time(0, 12, 4),
            added_from: "Safari".into(),
            finished_at: None, duration_secs: None, avg_speed_bps: None, page_count: None,
            expected_sha256: None, checksum: ChecksumStatus::Unchecked,
        },
        Download {
            id: id_sprite,
            name: "sprite-fright".into(),
            host: "Magnet link from Firefox".into(),
            source: DownloadSource::Torrent {
                uri: "magnet:?xt=urn:btih:spritefright2025".into(),
                torrent_file_path: None,
            },
            state: DownloadState::Downloading { active_conns: 31 },
            category: CategoryId::Video,
            save_dir: "~/Downloads/Video".into(),
            file_path: "/Users/demo/Downloads/Video/sprite-fright".into(),
            queue_id: MAIN_QUEUE_ID.into(),
            done_action: DoneAction::Notify,
            total_bytes: Some(6_030_088_000),
            downloaded_bytes: (6_030_088_000 * 34) / 100,
            speed_bps: 21_400_000,
            max_connections: 1,
            speed_limit_bps: None,
            segments: Vec::new(),
            torrent: Some(TorrentMeta {
                info_hash: "a7c2e41b".into(),
                source_label: "Magnet link from Firefox".into(),
                root_folder: Some("sprite-fright".into()),
                files: torrent_files,
                total_pieces: 400,
                piece_buckets: torrent_buckets,
                peers_connected: 31,
                peers_total: 44,
                upload_speed_bps: 1_400_000,
                uploaded_bytes: 340_000_000,
                play_early: true,
                seed_policy: SeedRatioPolicy::Ratio(2.0),
            }),
            added_at: mk_time(0, 11, 52),
            added_from: "Firefox".into(),
            finished_at: None, duration_secs: None, avg_speed_bps: None, page_count: None,
            expected_sha256: None, checksum: ChecksumStatus::Unchecked,
        },
        Download {
            id: id_nils,
            name: "drive-download-20261202T113812Z-001.zip".into(),
            host: "drive.google.com".into(),
            source: DownloadSource::Http {
                url: "https://drive.usercontent.google.com/download?id=1Zr8m3Kq&export=download".into(),
                referrer: None, cookies: None, user_agent: None, etag: None, last_modified: None, supports_ranges: true,
            },
            state: DownloadState::Downloading { active_conns: 8 },
            category: CategoryId::Compressed,
            save_dir: "~/Downloads/Archives".into(),
            file_path: "/Users/demo/Downloads/Archives/drive-download-20261202T113812Z-001.zip".into(),
            queue_id: MAIN_QUEUE_ID.into(),
            done_action: DoneAction::Notify,
            total_bytes: Some(1_120_000_000),
            downloaded_bytes: (1_120_000_000 * 18) / 100,
            speed_bps: 4_900_000,
            max_connections: 8,
            speed_limit_bps: None,
            segments: Vec::new(),
            torrent: None,
            added_at: mk_time(0, 11, 40),
            added_from: "Safari".into(),
            finished_at: None, duration_secs: None, avg_speed_bps: None, page_count: None,
            expected_sha256: None, checksum: ChecksumStatus::Unchecked,
        },
        Download {
            id: id_xcode,
            name: "Xcode_26.1.xip".into(),
            host: "developer.apple.com".into(),
            source: DownloadSource::Http {
                url: "https://developer.apple.com/downloads/Xcode_26.1.xip".into(),
                referrer: None, cookies: None, user_agent: None, etag: None, last_modified: None, supports_ranges: true,
            },
            state: DownloadState::Queued { starts_at: Some(ClockTime::new(1, 0)) },
            category: CategoryId::Compressed,
            save_dir: "~/Downloads/Archives".into(),
            file_path: "/Users/demo/Downloads/Archives/Xcode_26.1.xip".into(),
            queue_id: OVERNIGHT_QUEUE_ID.into(),
            done_action: DoneAction::SleepMac,
            total_bytes: Some(3_080_000_000),
            downloaded_bytes: 0,
            speed_bps: 0,
            max_connections: 16,
            speed_limit_bps: None,
            segments: Vec::new(),
            torrent: None,
            added_at: mk_time(0, 10, 31),
            added_from: "Safari".into(),
            finished_at: None, duration_secs: None, avg_speed_bps: None, page_count: None,
            expected_sha256: None, checksum: ChecksumStatus::Unchecked,
        },
        Download {
            id: id_blender,
            name: "blender-4.5.3-macos-arm64.dmg".into(),
            host: "download.blender.org".into(),
            source: DownloadSource::Http {
                url: "https://download.blender.org/release/Blender4.5/blender-4.5.3-macos-arm64.dmg".into(),
                referrer: None, cookies: None, user_agent: None, etag: None, last_modified: None, supports_ranges: true,
            },
            state: DownloadState::Queued { starts_at: None },
            category: CategoryId::Programs,
            save_dir: "~/Downloads/Apps".into(),
            file_path: "/Users/demo/Downloads/Apps/blender-4.5.3-macos-arm64.dmg".into(),
            queue_id: MAIN_QUEUE_ID.into(),
            done_action: DoneAction::Notify,
            total_bytes: Some(412_000_000),
            downloaded_bytes: 0,
            speed_bps: 0,
            max_connections: 16,
            speed_limit_bps: None,
            segments: Vec::new(),
            torrent: None,
            added_at: mk_time(0, 10, 30),
            added_from: "Chrome".into(),
            finished_at: None, duration_secs: None, avg_speed_bps: None, page_count: None,
            expected_sha256: None, checksum: ChecksumStatus::Unchecked,
        },
        Download {
            id: id_obsidian,
            name: "Obsidian-1.9.12.dmg".into(),
            host: "github.com".into(),
            source: DownloadSource::Http {
                url: "https://github.com/obsidianmd/obsidian-releases/releases/download/v1.9.12/Obsidian-1.9.12.dmg".into(),
                referrer: None, cookies: None, user_agent: None, etag: None, last_modified: None, supports_ranges: true,
            },
            state: DownloadState::Failed {
                reason: "Link expired (HTTP 403)".into(),
                stopped_pct: 64,
                expired_link: true,
            },
            category: CategoryId::Programs,
            save_dir: "~/Code/Releases".into(),
            file_path: "/Users/demo/Code/Releases/Obsidian-1.9.12.dmg".into(),
            queue_id: MAIN_QUEUE_ID.into(),
            done_action: DoneAction::Notify,
            total_bytes: Some(182_000_000),
            downloaded_bytes: 116_480_000,
            speed_bps: 0,
            max_connections: 16,
            speed_limit_bps: None,
            segments: Vec::new(),
            torrent: None,
            added_at: mk_time(0, 11, 52),
            added_from: "Chrome".into(),
            finished_at: None, duration_secs: None, avg_speed_bps: None, page_count: None,
            expected_sha256: None, checksum: ChecksumStatus::Unchecked,
        },
        pdf,
        mk_done(8, "ES_Sunday Errands - Lone Canyon.wav", "epidemicsound.com", CategoryId::Music, 46_100_000, 0, 9, 15),
        mk_done(9, "jonas-weber-4Jd8kPq2LmA-unsplash.jpg", "unsplash.com", CategoryId::Images, 14_200_000, 0, 8, 57),
        node,
        mk_done(11, "googlechrome.dmg", "dl.google.com", CategoryId::Programs, 231_600_000, 1, 16, 40),
        mk_done(12, "train-clean-100.tar.gz", "openslr.org", CategoryId::Compressed, 6_387_000_000, 1, 14, 12),
        mk_done(13, "Invoice-7F3A2C1D-0012.pdf", "pay.stripe.com", CategoryId::Documents, 61_000, 1, 11, 7),
        mk_done(14, "IMG_4821.MOV", "icloud.com", CategoryId::Video, 512_000_000, 1, 9, 44),
        mk_done(15, "wetransfer_site-photos_2026-11-30_2241.zip", "wetransfer.com", CategoryId::Compressed, 318_000_000, 2, 22, 41),
        mk_done(16, "GMT20261130-190512_Recording_1920x1080.mp4", "zoom.us", CategoryId::Video, 1_400_000_000, 2, 19, 5),
        mk_done(17, "Slack-4.47.69-macOS.dmg", "downloads.slack-edge.com", CategoryId::Programs, 186_400_000, 2, 15, 30),
        mk_done(18, "f1040es.pdf", "irs.gov", CategoryId::Documents, 312_000, 2, 13, 12),
        mk_done(19, "Q4 Planning.pdf", "docs.google.com", CategoryId::Documents, 1_160_000, 2, 10, 58),
        mk_done(20, "Product Shots.zip", "dropbox.com", CategoryId::Compressed, 2_800_000_000, 2, 9, 20),
        mk_done(21, "Lease Renewal 2027.pdf", "docusign.net", CategoryId::Documents, 412_000, 2, 8, 41),
    ];

    s.selected_id = Some(if dark { id_sprite } else { id_wwdc });
    s
}
