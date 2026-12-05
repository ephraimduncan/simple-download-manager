//! HTTP/HTTPS URL prober: extracts filename, total size, byte-range resume support, ETag, and Last-Modified.

use anyhow::{Context, Result};
use sdm_core::rules::filename_from_url;
use reqwest::header::{
    ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, COOKIE, ETAG, HeaderMap,
    LAST_MODIFIED, RANGE, REFERER, USER_AGENT,
};
use reqwest::{Client, StatusCode};

#[derive(Clone, Debug, Default)]
pub struct RequestHeaders {
    pub referrer: Option<String>,
    pub cookies: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeResult {
    pub final_url: String,
    pub filename: String,
    pub total_bytes: Option<u64>,
    pub supports_ranges: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

pub fn apply_headers(
    mut req: reqwest::RequestBuilder,
    extra: &RequestHeaders,
) -> reqwest::RequestBuilder {
    if let Some(ref r) = extra.referrer {
        req = req.header(REFERER, r);
    }
    if let Some(ref c) = extra.cookies {
        req = req.header(COOKIE, c);
    }
    let ua = extra.user_agent.as_deref().unwrap_or("SimpleDownloadManager/0.1 (Macintosh; macOS)");
    req = req.header(USER_AGENT, ua);
    req
}

/// Probes `url` with HEAD first, falling back to `GET Range: bytes=0-0` when servers reject HEAD
/// or omit `Accept-Ranges` / `Content-Length`.
pub async fn probe_url(client: &Client, url: &str, headers: &RequestHeaders) -> Result<ProbeResult> {
    let head = apply_headers(client.head(url), headers).send().await;
    if let Ok(resp) = head
        && resp.status().is_success()
    {
        let info = parse_response_meta(resp.url().as_str(), resp.headers(), false);
        if info.supports_ranges && info.total_bytes.is_some() {
            return Ok(info);
        }
        // Try a 1-byte range probe to verify range support reliably.
        if let Ok(ranged) = probe_range_zero(client, &info.final_url, headers).await {
            return Ok(ProbeResult {
                final_url: ranged.final_url,
                filename: if ranged.filename != "download.bin" { ranged.filename } else { info.filename },
                total_bytes: ranged.total_bytes.or(info.total_bytes),
                supports_ranges: ranged.supports_ranges || info.supports_ranges,
                etag: ranged.etag.or(info.etag),
                last_modified: ranged.last_modified.or(info.last_modified),
            });
        }
        return Ok(info);
    }

    probe_range_zero(client, url, headers)
        .await
        .with_context(|| format!("probe failed for {url}"))
}

async fn probe_range_zero(
    client: &Client,
    url: &str,
    headers: &RequestHeaders,
) -> Result<ProbeResult> {
    let resp = apply_headers(client.get(url).header(RANGE, "bytes=0-0"), headers).send().await?;
    let status = resp.status();
    if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
        anyhow::bail!("HTTP {}", status.as_u16());
    }
    let is_partial = status == StatusCode::PARTIAL_CONTENT;
    Ok(parse_response_meta(resp.url().as_str(), resp.headers(), is_partial))
}

fn parse_response_meta(final_url: &str, headers: &HeaderMap, is_partial: bool) -> ProbeResult {
    let filename = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_disposition)
        .unwrap_or_else(|| filename_from_url(final_url));

    let total_from_range = headers
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_total);

    let content_len = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());

    let total_bytes = if is_partial { total_from_range } else { total_from_range.or(content_len) };

    let accept_bytes = headers
        .get(ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().contains("bytes"));

    let supports_ranges = (is_partial || accept_bytes) && total_bytes.is_some_and(|n| n > 0);
    let etag = headers.get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let last_modified = headers.get(LAST_MODIFIED).and_then(|v| v.to_str().ok()).map(str::to_owned);

    ProbeResult { final_url: final_url.to_owned(), filename, total_bytes, supports_ranges, etag, last_modified }
}

/// Parses `Content-Range: bytes 0-0/12345` -> `Some(12345)`.
fn parse_content_range_total(header: &str) -> Option<u64> {
    let (_, total) = header.split_once('/')?;
    let t = total.trim();
    if t == "*" { None } else { t.parse::<u64>().ok() }
}

/// Parses RFC 6266 / RFC 5987 `Content-Disposition` filename.
pub fn parse_content_disposition(header: &str) -> Option<String> {
    for part in header.split(';') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("filename*=").or_else(|| p.strip_prefix("FILENAME*=")) {
            let value = rest.trim().trim_matches('"');
            if let Some((_, encoded)) = value.rsplit_once("''") {
                return Some(percent_decode(encoded));
            }
        }
    }
    for part in header.split(';') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("filename=").or_else(|| p.strip_prefix("FILENAME=")) {
            let value = rest.trim().trim_matches('"');
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(val) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(val);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
