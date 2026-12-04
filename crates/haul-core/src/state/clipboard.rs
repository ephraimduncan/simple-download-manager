//! Explicit state machine for clipboard link detection (HTTP(S) downloadable URLs & magnet links).

use rune_core::machine::{Attempt, Effects, Seq};
use url::Url;

use crate::rules::extension_of;

#[derive(Clone, Debug, PartialEq)]
pub enum ClipboardState {
    Disabled,
    Watching {
        last_seen: Option<String>,
    },
    Detected {
        attempt: Attempt,
        url: String,
        is_magnet: bool,
    },
    Dismissed {
        url: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClipboardEvent {
    SetEnabled(bool),
    ClipboardText(String),
    Accepted { attempt: Attempt },
    Dismissed { attempt: Attempt },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardEffect {
    OfferUrl { attempt: Attempt, url: String, is_magnet: bool },
}

pub fn step(seq: &mut Seq, state: &mut ClipboardState, event: ClipboardEvent) -> Effects<ClipboardEffect> {
    match (&*state, event) {
        (_, ClipboardEvent::SetEnabled(false)) => {
            *state = ClipboardState::Disabled;
            Effects::none()
        }
        (ClipboardState::Disabled, ClipboardEvent::SetEnabled(true)) => {
            *state = ClipboardState::Watching { last_seen: None };
            Effects::none()
        }
        (ClipboardState::Disabled, _) => Effects::none(),
        (current, ClipboardEvent::ClipboardText(raw)) => {
            let trimmed = raw.trim();
            let Some((url, is_magnet)) = classify_clipboard_link(trimmed) else {
                return Effects::none();
            };
            let already_seen = match current {
                ClipboardState::Watching { last_seen } => last_seen.as_deref() == Some(url.as_str()),
                ClipboardState::Detected { url: u, .. } | ClipboardState::Dismissed { url: u } => {
                    u == &url
                }
                ClipboardState::Disabled => true,
            };
            if already_seen {
                return Effects::none();
            }
            let attempt = seq.next();
            *state = ClipboardState::Detected { attempt, url: url.clone(), is_magnet };
            Effects::one(ClipboardEffect::OfferUrl { attempt, url, is_magnet })
        }
        (ClipboardState::Detected { attempt, url, .. }, ClipboardEvent::Accepted { attempt: a })
            if *attempt == a =>
        {
            *state = ClipboardState::Watching { last_seen: Some(url.clone()) };
            Effects::none()
        }
        (ClipboardState::Detected { attempt, url, .. }, ClipboardEvent::Dismissed { attempt: a })
            if *attempt == a =>
        {
            *state = ClipboardState::Dismissed { url: url.clone() };
            Effects::none()
        }
        _ => Effects::none(),
    }
}

/// Returns `Some((url, is_magnet))` when clipboard text is a direct magnet link or downloadable HTTP(S) URL.
pub fn classify_clipboard_link(text: &str) -> Option<(String, bool)> {
    if text.is_empty() || text.contains('\n') || text.contains(' ') {
        return None;
    }
    if text.starts_with("magnet:?xt=urn:btih:") || text.starts_with("magnet:?xt=urn:btmh:") {
        return Some((text.to_owned(), true));
    }
    let parsed = Url::parse(text).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    let last_seg = parsed.path_segments()?.rfind(|s| !s.is_empty())?;
    let is_download_file = extension_of(last_seg).is_some_and(|ext| {
        matches!(
            ext.as_str(),
            "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" | "mp3" | "flac" | "wav" | "m4a"
                | "pdf" | "epub" | "docx" | "xlsx" | "pptx" | "zip" | "rar" | "7z" | "tar.gz"
                | "tgz" | "tar.xz" | "xip" | "dmg" | "pkg" | "iso" | "exe" | "msi" | "appimage"
                | "torrent" | "jpg" | "png" | "heic" | "webp"
        )
    });
    let looks_like_video_page = parsed.path().contains("/videos/") || parsed.path().contains("/releases/download/");
    if is_download_file || looks_like_video_page {
        Some((text.to_owned(), false))
    } else {
        None
    }
}
