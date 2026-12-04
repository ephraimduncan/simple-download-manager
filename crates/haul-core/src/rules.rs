//! Site rules and extension-based auto-categorization.

use url::Url;

use crate::model::{CategoryId, OtherFilesPolicy, Settings};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedDestination {
    pub category: CategoryId,
    pub folder: String,
    pub matched_site_rule: Option<String>,
    pub should_ask: bool,
}

/// Extracts a normalized lowercase extension, preserving compound archive suffixes (`tar.gz`, etc.).
pub fn extension_of(filename: &str) -> Option<String> {
    let lower = filename.to_ascii_lowercase();
    for compound in ["tar.gz", "tar.xz", "tar.bz2"] {
        if lower.ends_with(&format!(".{compound}")) {
            return Some(compound.into());
        }
    }
    let dot = lower.rfind('.')?;
    if dot == 0 || dot + 1 >= lower.len() {
        return None;
    }
    Some(lower[dot + 1..].to_owned())
}

/// Extracts a reasonable filename from a URL when Content-Disposition is absent.
pub fn filename_from_url(raw: &str) -> String {
    if raw.starts_with("magnet:?") {
        if let Ok(u) = Url::parse(raw) {
            for (k, v) in u.query_pairs() {
                if k == "dn" && !v.is_empty() {
                    return v.into_owned();
                }
            }
        }
        return "Magnet torrent".into();
    }
    if let Ok(u) = Url::parse(raw) {
        if let Some(seg) = u.path_segments().and_then(|mut s| s.rfind(|p| !p.is_empty())) {
            let clean = percent_decode_lossy(seg);
            if !clean.is_empty() {
                return clean;
            }
        }
        if let Some(host) = u.host_str() {
            return format!("{host}.bin");
        }
    }
    "download.bin".into()
}

pub fn host_from_url(raw: &str) -> String {
    if raw.starts_with("magnet:?") {
        return "Magnet link".into();
    }
    Url::parse(raw).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default()
}

/// Resolves category and folder for a URL + filename.
/// Per-site rules are ALWAYS checked before file-extension categories.
pub fn resolve_destination(raw_url: &str, filename: &str, settings: &Settings) -> ResolvedDestination {
    let parsed = Url::parse(raw_url).ok();
    let host = parsed.as_ref().and_then(|u| u.host_str()).map(|h| h.to_ascii_lowercase());
    let path = parsed.as_ref().map(|u| u.path()).unwrap_or("");

    // 1. Check per-site rules first.
    if let Some(ref h) = host {
        for rule in &settings.site_rules {
            let rule_host = rule.host.to_ascii_lowercase();
            let host_matches = h == &rule_host || h.ends_with(&format!(".{rule_host}"));
            if !host_matches {
                continue;
            }
            let path_matches = match &rule.path_prefix {
                None => true,
                Some(prefix) => path.contains(prefix.as_str()),
            };
            if path_matches {
                let category = rule
                    .category
                    .or_else(|| classify_by_extension(filename, settings))
                    .unwrap_or(CategoryId::Other);
                return ResolvedDestination {
                    category,
                    folder: rule.folder.clone(),
                    matched_site_rule: Some(rule.host.clone()),
                    should_ask: false,
                };
            }
        }
    }

    // 2. Fall back to extension categories.
    if let Some(cat) = classify_by_extension(filename, settings) {
        return ResolvedDestination {
            category: cat,
            folder: settings.category_folder(cat).to_owned(),
            matched_site_rule: None,
            should_ask: false,
        };
    }

    // 3. Unlisted file type.
    ResolvedDestination {
        category: CategoryId::Other,
        folder: settings.default_folder.clone(),
        matched_site_rule: None,
        should_ask: settings.other_files == OtherFilesPolicy::AskEachTime,
    }
}

pub fn classify_by_extension(filename: &str, settings: &Settings) -> Option<CategoryId> {
    let ext = extension_of(filename)?;
    settings
        .categories
        .iter()
        .find(|c| c.extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)))
        .map(|c| c.id)
}

fn percent_decode_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
