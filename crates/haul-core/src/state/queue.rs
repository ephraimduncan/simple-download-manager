//! Explicit state machine for download queues and scheduled start/stop windows.

use rune_core::machine::Effects;

use crate::model::{ClockTime, DoneAction, DownloadId, QueueConfig};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueMode {
    Idle,
    ScheduledWait { next_start: ClockTime },
    Running { active: usize },
    Paused,
    Completed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueEvent {
    Tick {
        now: ClockTime,
        active_ids: Vec<DownloadId>,
        pending_ids: Vec<DownloadId>,
        config: QueueConfig,
    },
    PauseQueue {
        active_ids: Vec<DownloadId>,
    },
    ResumeQueue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueueEffect {
    StartDownload(DownloadId),
    PauseDownload(DownloadId),
    RunDoneAction(DoneAction),
}

pub fn step(mode: &mut QueueMode, event: QueueEvent) -> Effects<QueueEffect> {
    match (*mode, event) {
        (_, QueueEvent::PauseQueue { active_ids }) => {
            *mode = QueueMode::Paused;
            let mut out = Effects::none();
            for id in active_ids {
                out.push(QueueEffect::PauseDownload(id));
            }
            out
        }
        (QueueMode::Paused, QueueEvent::ResumeQueue) => {
            *mode = QueueMode::Idle;
            Effects::none()
        }
        (QueueMode::Paused, QueueEvent::Tick { .. }) => Effects::none(),
        (
            prev,
            QueueEvent::Tick { now, active_ids, pending_ids, config },
        ) => {
            // Check schedule window if the queue has a start time.
            if let Some(start) = config.start_time {
                let inside = ClockTime::in_window(now, start, config.stop_time);
                if !inside {
                    *mode = QueueMode::ScheduledWait { next_start: start };
                    let mut out = Effects::none();
                    for id in active_ids {
                        out.push(QueueEffect::PauseDownload(id));
                    }
                    return out;
                }
            }

            // Inside active window (or unscheduled queue).
            if active_ids.is_empty() && pending_ids.is_empty() {
                if matches!(prev, QueueMode::Running { .. }) {
                    *mode = QueueMode::Completed;
                    return Effects::one(QueueEffect::RunDoneAction(config.done_action));
                }
                *mode = QueueMode::Idle;
                return Effects::none();
            }

            let mut out = Effects::none();
            let slots = config.max_concurrent.saturating_sub(active_ids.len());
            let started = slots.min(pending_ids.len());
            for id in pending_ids.into_iter().take(started) {
                out.push(QueueEffect::StartDownload(id));
            }
            *mode = QueueMode::Running { active: active_ids.len() + started };
            out
        }
        _ => Effects::none(),
    }
}
