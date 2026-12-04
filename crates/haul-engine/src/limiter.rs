//! Async token-bucket bandwidth limiter for global, queue, and per-download speed caps.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

#[derive(Debug)]
pub struct SpeedLimiter {
    limit_bps: AtomicU64,
    bucket: Mutex<Bucket>,
}

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    last: Instant,
}

impl SpeedLimiter {
    pub fn new(limit_bps: Option<u64>) -> Self {
        let cap = limit_bps.unwrap_or(0);
        Self {
            limit_bps: AtomicU64::new(cap),
            bucket: Mutex::new(Bucket { tokens: cap as f64, last: Instant::now() }),
        }
    }

    pub fn set_limit(&self, limit_bps: Option<u64>) {
        self.limit_bps.store(limit_bps.unwrap_or(0), Ordering::Relaxed);
    }

    pub fn limit(&self) -> Option<u64> {
        let v = self.limit_bps.load(Ordering::Relaxed);
        (v > 0).then_some(v)
    }

    /// Waits until `bytes` tokens are available under the current bytes/sec limit.
    pub async fn acquire(&self, bytes: usize) {
        let rate = self.limit_bps.load(Ordering::Relaxed);
        if rate == 0 || bytes == 0 {
            return;
        }
        let mut remaining = bytes as f64;
        while remaining > 0.0 {
            let rate = self.limit_bps.load(Ordering::Relaxed);
            if rate == 0 {
                return;
            }
            let rate_f = rate as f64;
            let wait = {
                let mut b = self.bucket.lock().await;
                let now = Instant::now();
                let elapsed = now.saturating_duration_since(b.last).as_secs_f64();
                b.last = now;
                b.tokens = (b.tokens + elapsed * rate_f).min(rate_f);
                if b.tokens >= remaining {
                    b.tokens -= remaining;
                    remaining = 0.0;
                    Duration::ZERO
                } else {
                    let take = b.tokens.max(0.0);
                    remaining -= take;
                    b.tokens = 0.0;
                    let chunk = remaining.min(rate_f * 0.25);
                    Duration::from_secs_f64((chunk / rate_f).clamp(0.005, 0.25))
                }
            };
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
    }
}
