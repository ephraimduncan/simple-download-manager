//! Explicit state machine for one HTTP range connection + IDM-style dynamic range splitting.

use rune_core::machine::{Attempt, Effects, Seq};

use crate::model::Segment;

/// Minimum remaining bytes required before a segment is split in half for an idle connection.
pub const MIN_SPLIT_BYTES: u64 = 256 * 1024;
pub const MAX_CONN_RETRIES: u8 = 5;

#[derive(Clone, Debug, PartialEq)]
pub enum ConnState {
    Idle,
    Connecting {
        attempt: Attempt,
        segment_id: u8,
        retries: u8,
        start: u64,
        end: u64,
    },
    Streaming {
        attempt: Attempt,
        segment_id: u8,
        retries: u8,
        start: u64,
        cursor: u64,
        end: u64,
    },
    Retrying {
        attempt: Attempt,
        segment_id: u8,
        due: f64,
        retries: u8,
        start: u64,
        cursor: u64,
        end: u64,
    },
    Done,
    Failed {
        reason: String,
        expired_link: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConnEvent {
    Assign { segment_id: u8, start: u64, end: u64 },
    Connected { attempt: Attempt },
    ChunkWritten { attempt: Attempt, bytes: u64 },
    RangeTrimmed { new_end: u64 },
    Eof { attempt: Attempt },
    TransportError { attempt: Attempt, now: f64, reason: String, status_code: Option<u16> },
    RetryDue { attempt: Attempt, now: f64 },
    Abort,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConnEffect {
    OpenRange { attempt: Attempt, segment_id: u8, start: u64, end: u64 },
    WakeAt { attempt: Attempt, due: f64 },
    RequestWorkSteal,
    ReportFailure { reason: String, expired_link: bool },
}

pub fn step(seq: &mut Seq, state: &mut ConnState, event: ConnEvent) -> Effects<ConnEffect> {
    match (&*state, event) {
        (ConnState::Idle | ConnState::Done, ConnEvent::Assign { segment_id, start, end }) => {
            if start >= end {
                *state = ConnState::Done;
                return Effects::one(ConnEffect::RequestWorkSteal);
            }
            let attempt = seq.next();
            *state = ConnState::Connecting { attempt, segment_id, retries: 0, start, end };
            Effects::one(ConnEffect::OpenRange { attempt, segment_id, start, end })
        }
        (
            ConnState::Connecting { attempt, segment_id, retries, start, end },
            ConnEvent::Connected { attempt: a },
        ) if *attempt == a => {
            let (attempt, segment_id, retries, start, end) =
                (*attempt, *segment_id, *retries, *start, *end);
            *state = ConnState::Streaming { attempt, segment_id, retries, start, cursor: start, end };
            Effects::none()
        }
        (
            ConnState::Streaming { attempt, segment_id, start, cursor, end, .. },
            ConnEvent::ChunkWritten { attempt: a, bytes },
        ) if *attempt == a => {
            let next_cursor = cursor.saturating_add(bytes).min(*end);
            if next_cursor >= *end {
                *state = ConnState::Done;
                Effects::one(ConnEffect::RequestWorkSteal)
            } else {
                *state = ConnState::Streaming {
                    attempt: *attempt,
                    segment_id: *segment_id,
                    retries: 0,
                    start: *start,
                    cursor: next_cursor,
                    end: *end,
                };
                Effects::none()
            }
        }
        (
            ConnState::Streaming { attempt, segment_id, retries, start, cursor, end },
            ConnEvent::RangeTrimmed { new_end },
        ) => {
            let trimmed = new_end.min(*end);
            if *cursor >= trimmed {
                *state = ConnState::Done;
                Effects::one(ConnEffect::RequestWorkSteal)
            } else {
                *state = ConnState::Streaming {
                    attempt: *attempt,
                    segment_id: *segment_id,
                    retries: *retries,
                    start: *start,
                    cursor: *cursor,
                    end: trimmed,
                };
                Effects::none()
            }
        }
        (ConnState::Streaming { attempt, cursor, end, .. }, ConnEvent::Eof { attempt: a })
            if *attempt == a =>
        {
            if *cursor >= *end {
                *state = ConnState::Done;
                Effects::one(ConnEffect::RequestWorkSteal)
            } else {
                let reason = "Connection closed before range end".to_owned();
                *state = ConnState::Failed { reason: reason.clone(), expired_link: false };
                Effects::one(ConnEffect::ReportFailure { reason, expired_link: false })
            }
        }
        (
            ConnState::Connecting { attempt, segment_id, retries, start, end },
            ConnEvent::TransportError { attempt: a, now, reason, status_code },
        ) if *attempt == a => {
            let expired = matches!(status_code, Some(401 | 403 | 404 | 410));
            let next_retries = retries.saturating_add(1);
            if expired || next_retries > MAX_CONN_RETRIES {
                *state = ConnState::Failed { reason: reason.clone(), expired_link: expired };
                return Effects::one(ConnEffect::ReportFailure { reason, expired_link: expired });
            }
            let retry_attempt = seq.next();
            let backoff = (1u64 << (next_retries - 1).min(3)) as f64;
            let due = now + backoff;
            *state = ConnState::Retrying {
                attempt: retry_attempt,
                segment_id: *segment_id,
                due,
                retries: next_retries,
                start: *start,
                cursor: *start,
                end: *end,
            };
            Effects::one(ConnEffect::WakeAt { attempt: retry_attempt, due })
        }
        (
            ConnState::Streaming { attempt, segment_id, retries, start, cursor, end },
            ConnEvent::TransportError { attempt: a, now, reason, status_code },
        ) if *attempt == a => {
            let expired = matches!(status_code, Some(401 | 403 | 404 | 410));
            let next_retries = retries.saturating_add(1);
            if expired || next_retries > MAX_CONN_RETRIES {
                *state = ConnState::Failed { reason: reason.clone(), expired_link: expired };
                return Effects::one(ConnEffect::ReportFailure { reason, expired_link: expired });
            }
            let retry_attempt = seq.next();
            let backoff = (1u64 << (next_retries - 1).min(3)) as f64;
            let due = now + backoff;
            *state = ConnState::Retrying {
                attempt: retry_attempt,
                segment_id: *segment_id,
                due,
                retries: next_retries,
                start: *start,
                cursor: *cursor,
                end: *end,
            };
            Effects::one(ConnEffect::WakeAt { attempt: retry_attempt, due })
        }
        (
            ConnState::Retrying { attempt, segment_id, due, retries, start: _, cursor, end },
            ConnEvent::RetryDue { attempt: a, now },
        ) if *attempt == a && now >= *due => {
            if *retries > MAX_CONN_RETRIES {
                let reason = "Exceeded max retries".to_owned();
                *state = ConnState::Failed { reason: reason.clone(), expired_link: false };
                return Effects::one(ConnEffect::ReportFailure { reason, expired_link: false });
            }
            let next_attempt = seq.next();
            let (segment_id, retries, start, end) = (*segment_id, *retries, *cursor, *end);
            *state = ConnState::Connecting { attempt: next_attempt, segment_id, retries, start, end };
            Effects::one(ConnEffect::OpenRange { attempt: next_attempt, segment_id, start, end })
        }
        (_, ConnEvent::Abort) => {
            *state = ConnState::Idle;
            Effects::none()
        }
        _ => Effects::none(),
    }
}

/// Builds the initial partition of `[0, total_bytes)` across up to `max_conns` connections.
/// Ensures each segment is at least `min_split` bytes (except when the whole file is smaller).
pub fn initial_segments(total_bytes: u64, max_conns: u8, min_split: u64) -> Vec<Segment> {
    if total_bytes == 0 {
        return Vec::new();
    }
    let desired = (max_conns.clamp(1, 16) as u64).min((total_bytes / min_split.max(1)).max(1));
    let count = desired.max(1);
    let chunk = total_bytes / count;
    let mut out = Vec::with_capacity(count as usize);
    let mut offset = 0u64;
    for i in 0..count {
        let end = if i + 1 == count { total_bytes } else { offset + chunk };
        out.push(Segment { id: i as u8, start: offset, current: offset, end });
        offset = end;
    }
    out
}

/// IDM-style dynamic work stealing: finds the segment with the largest remaining byte range,
/// halves its remaining range `[current..end)` into `[current..mid)` + `[mid..end)`, updates
/// the donor's `end = mid`, and returns `(donor_index, stolen_segment)`.
pub fn steal_largest_range(segments: &mut Vec<Segment>, min_split: u64) -> Option<(usize, Segment)> {
    let (donor_idx, donor_rem) = segments
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s.remaining()))
        .max_by_key(|&(_, rem)| rem)?;

    if donor_rem < min_split * 2 {
        return None;
    }

    let next_id = segments.iter().map(|s| s.id).max().map_or(0, |m| m.saturating_add(1));
    let donor = &mut segments[donor_idx];
    let mid = donor.current + donor_rem / 2;
    let stolen_end = donor.end;
    donor.end = mid;

    let stolen = Segment { id: next_id, start: mid, current: mid, end: stolen_end };
    segments.insert(donor_idx + 1, stolen.clone());
    Some((donor_idx, stolen))
}
