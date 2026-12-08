//! Human-readable formatting for sizes, speeds, ETAs, paths, extensions, and date groups.

use chrono::{DateTime, Datelike, Local, Timelike, Utc};

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1_000.0;
    const MB: f64 = 1_000_000.0;
    const GB: f64 = 1_000_000_000.0;
    const TB: f64 = 1_000_000_000_000.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        let g = b / GB;
        if g >= 100.0 {
            format!("{g:.0} GB")
        } else if g >= 10.0 {
            format!("{g:.1} GB")
        } else {
            format!("{g:.2} GB")
        }
    } else if b >= MB {
        let m = b / MB;
        if m >= 100.0 { format!("{m:.0} MB") } else { format!("{m:.1} MB") }
    } else if b >= KB {
        let k = b / KB;
        format!("{k:.0} KB")
    } else {
        format!("{bytes} B")
    }
}

pub fn format_speed(bps: u64) -> String {
    if bps == 0 {
        return "0 B/s".into();
    }
    const KB: f64 = 1_000.0;
    const MB: f64 = 1_000_000.0;
    const GB: f64 = 1_000_000_000.0;
    let b = bps as f64;
    if b >= GB {
        format!("{:.1} GB/s", b / GB)
    } else if b >= MB {
        format!("{:.1} MB/s", b / MB)
    } else if b >= KB {
        format!("{:.0} KB/s", b / KB)
    } else {
        format!("{bps} B/s")
    }
}

pub fn format_eta_short(secs: u64) -> String {
    if secs < 60 {
        format!("{} s", secs.max(1))
    } else if secs < 3600 {
        format!("{} min", (secs + 30) / 60)
    } else {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if m == 0 { format!("{h} h") } else { format!("{h} h {m} min") }
    }
}

pub fn format_eta_left(secs: u64) -> String {
    format!("{} left", format_eta_short(secs))
}

pub fn format_time_hm(dt: DateTime<Utc>) -> String {
    let local = dt.with_timezone(&Local);
    format!("{:02}:{:02}", local.hour(), local.minute())
}

pub fn day_group_label(dt: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let d = dt.with_timezone(&Local).date_naive();
    let today = now.with_timezone(&Local).date_naive();
    let delta = (today - d).num_days();
    if delta <= 0 {
        "Today".into()
    } else if delta == 1 {
        "Yesterday".into()
    } else if delta < 7 {
        match d.weekday() {
            chrono::Weekday::Mon => "Monday",
            chrono::Weekday::Tue => "Tuesday",
            chrono::Weekday::Wed => "Wednesday",
            chrono::Weekday::Thu => "Thursday",
            chrono::Weekday::Fri => "Friday",
            chrono::Weekday::Sat => "Saturday",
            chrono::Weekday::Sun => "Sunday",
        }
        .into()
    } else {
        d.format("%e %b").to_string().trim().to_owned()
    }
}

pub fn format_extensions_summary(exts: &[String], max_shown: usize) -> String {
    if exts.len() <= max_shown {
        exts.join(", ")
    } else {
        let head = exts[..max_shown].join(", ");
        let rest = exts.len() - max_shown;
        format!("{head} and {rest} more")
    }
}

pub fn folder_leaf(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(path)
}

pub fn contract_tilde(path: &str, home: Option<&str>) -> String {
    if let Some(h) = home
        && let Some(rest) = path.strip_prefix(h)
    {
        if rest.is_empty() {
            return "~".into();
        }
        if rest.starts_with('/') {
            return format!("~{rest}");
        }
    }
    path.to_owned()
}

pub fn expand_tilde(path: &str, home: Option<&str>) -> String {
    if let Some(h) = home {
        if path == "~" {
            return h.to_owned();
        }
        if let Some(rest) = path.strip_prefix("~/") {
            return format!("{}/{rest}", h.trim_end_matches('/'));
        }
    }
    path.to_owned()
}
