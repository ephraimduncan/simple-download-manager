//! Explicit state machine for a single download lifecycle.

use rune_core::machine::{Attempt, Effects, Seq};
use serde::{Deserialize, Serialize};

use crate::model::{ClockTime, SeedRatioPolicy};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DownloadState {
    Probing {
        attempt: u32,
    },
    Queued {
        starts_at: Option<ClockTime>,
    },
    Downloading {
        active_conns: u8,
    },
    Paused,
    RefreshingLink {
        attempt: u32,
        previous_url: String,
    },
    Verifying {
        attempt: u32,
    },
    Seeding {
        ratio: f32,
    },
    Finished,
    Failed {
        reason: String,
        stopped_pct: u8,
        expired_link: bool,
    },
    Cancelled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DownloadEvent {
    Start,
    Queue { starts_at: Option<ClockTime> },
    ProbeFinished { attempt: Attempt, ok: bool, reason: Option<String> },
    ConnectionsChanged { active_conns: u8 },
    Pause,
    Resume,
    BeginLinkRefresh { new_url: String, previous_url: String },
    LinkRefreshFinished { attempt: Attempt, ok: bool, reason: Option<String> },
    TransferComplete { needs_checksum: bool, is_torrent: bool, seed_policy: SeedRatioPolicy },
    ChecksumFinished { attempt: Attempt, matched: bool, reason: Option<String> },
    SeedProgress { ratio: f32, policy: SeedRatioPolicy, downloaded: u64, uploaded: u64 },
    StopSeeding,
    Fail { reason: String, stopped_pct: u8, expired_link: bool },
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadEffect {
    RunProbe { attempt: Attempt },
    StartTransfer,
    StopTransfer,
    VerifyRefreshedLink { attempt: Attempt, new_url: String },
    RunSha256 { attempt: Attempt },
    StopSeeding,
    Persist,
    NotifyCompleted,
    RunDoneAction,
}

pub fn step(seq: &mut Seq, state: &mut DownloadState, event: DownloadEvent) -> Effects<DownloadEffect> {
    match (&*state, event) {
        (DownloadState::Queued { .. } | DownloadState::Paused | DownloadState::Failed { .. }, DownloadEvent::Start) => {
            let attempt = seq.next();
            *state = DownloadState::Probing { attempt: attempt.0 };
            Effects::two(DownloadEffect::RunProbe { attempt }, DownloadEffect::Persist)
        }
        (_, DownloadEvent::Queue { starts_at }) => {
            let was_running = matches!(state, DownloadState::Downloading { .. } | DownloadState::Probing { .. });
            *state = DownloadState::Queued { starts_at };
            if was_running {
                Effects::two(DownloadEffect::StopTransfer, DownloadEffect::Persist)
            } else {
                Effects::one(DownloadEffect::Persist)
            }
        }
        (DownloadState::Probing { attempt }, DownloadEvent::ProbeFinished { attempt: a, ok, reason })
            if *attempt == a.0 =>
        {
            if ok {
                *state = DownloadState::Downloading { active_conns: 1 };
                Effects::two(DownloadEffect::StartTransfer, DownloadEffect::Persist)
            } else {
                *state = DownloadState::Failed {
                    reason: reason.unwrap_or_else(|| "Probe failed".into()),
                    stopped_pct: 0,
                    expired_link: false,
                };
                Effects::one(DownloadEffect::Persist)
            }
        }
        (DownloadState::Downloading { .. }, DownloadEvent::ConnectionsChanged { active_conns }) => {
            *state = DownloadState::Downloading { active_conns };
            Effects::none()
        }
        (
            DownloadState::Downloading { .. } | DownloadState::Probing { .. } | DownloadState::Queued { .. },
            DownloadEvent::Pause,
        ) => {
            *state = DownloadState::Paused;
            Effects::two(DownloadEffect::StopTransfer, DownloadEffect::Persist)
        }
        (DownloadState::Seeding { .. }, DownloadEvent::Pause | DownloadEvent::StopSeeding) => {
            *state = DownloadState::Finished;
            Effects::two(DownloadEffect::StopSeeding, DownloadEffect::Persist)
        }
        (DownloadState::Paused | DownloadState::Queued { .. } | DownloadState::Failed { .. }, DownloadEvent::Resume) => {
            *state = DownloadState::Downloading { active_conns: 1 };
            Effects::two(DownloadEffect::StartTransfer, DownloadEffect::Persist)
        }
        (
            DownloadState::Failed { .. } | DownloadState::Paused | DownloadState::Downloading { .. },
            DownloadEvent::BeginLinkRefresh { new_url, previous_url },
        ) => {
            let attempt = seq.next();
            *state = DownloadState::RefreshingLink { attempt: attempt.0, previous_url };
            let mut out = Effects::none();
            out.push(DownloadEffect::StopTransfer);
            out.push(DownloadEffect::VerifyRefreshedLink { attempt, new_url });
            out.push(DownloadEffect::Persist);
            out
        }
        (
            DownloadState::RefreshingLink { attempt, .. },
            DownloadEvent::LinkRefreshFinished { attempt: a, ok, reason },
        ) if *attempt == a.0 => {
            if ok {
                *state = DownloadState::Downloading { active_conns: 1 };
                Effects::two(DownloadEffect::StartTransfer, DownloadEffect::Persist)
            } else {
                *state = DownloadState::Failed {
                    reason: reason.unwrap_or_else(|| "Refreshed link rejected".into()),
                    stopped_pct: 0,
                    expired_link: true,
                };
                Effects::one(DownloadEffect::Persist)
            }
        }
        (
            DownloadState::Downloading { .. },
            DownloadEvent::TransferComplete { needs_checksum, is_torrent, seed_policy },
        ) => {
            if needs_checksum {
                let attempt = seq.next();
                *state = DownloadState::Verifying { attempt: attempt.0 };
                Effects::two(DownloadEffect::RunSha256 { attempt }, DownloadEffect::Persist)
            } else if is_torrent && !matches!(seed_policy, SeedRatioPolicy::Immediate) {
                *state = DownloadState::Seeding { ratio: 0.0 };
                let mut out = Effects::none();
                out.push(DownloadEffect::Persist);
                out.push(DownloadEffect::NotifyCompleted);
                out.push(DownloadEffect::RunDoneAction);
                out
            } else {
                *state = DownloadState::Finished;
                let mut out = Effects::none();
                out.push(DownloadEffect::Persist);
                out.push(DownloadEffect::NotifyCompleted);
                out.push(DownloadEffect::RunDoneAction);
                out
            }
        }
        (
            DownloadState::Verifying { attempt },
            DownloadEvent::ChecksumFinished { attempt: a, matched, reason },
        ) if *attempt == a.0 => {
            if matched {
                *state = DownloadState::Finished;
                let mut out = Effects::none();
                out.push(DownloadEffect::Persist);
                out.push(DownloadEffect::NotifyCompleted);
                out.push(DownloadEffect::RunDoneAction);
                out
            } else {
                *state = DownloadState::Failed {
                    reason: reason.unwrap_or_else(|| "SHA-256 mismatch".into()),
                    stopped_pct: 100,
                    expired_link: false,
                };
                Effects::one(DownloadEffect::Persist)
            }
        }
        (
            DownloadState::Seeding { .. },
            DownloadEvent::SeedProgress { ratio, policy, downloaded, uploaded },
        ) => {
            if policy.reached(downloaded, uploaded) {
                *state = DownloadState::Finished;
                Effects::two(DownloadEffect::StopSeeding, DownloadEffect::Persist)
            } else {
                *state = DownloadState::Seeding { ratio };
                Effects::none()
            }
        }
        (
            DownloadState::Downloading { .. } | DownloadState::Probing { .. },
            DownloadEvent::Fail { reason, stopped_pct, expired_link },
        ) => {
            *state = DownloadState::Failed { reason, stopped_pct, expired_link };
            Effects::two(DownloadEffect::StopTransfer, DownloadEffect::Persist)
        }
        (_, DownloadEvent::Cancel) => {
            *state = DownloadState::Cancelled;
            Effects::two(DownloadEffect::StopTransfer, DownloadEffect::Persist)
        }
        _ => Effects::none(),
    }
}
