//! HTTP 429 handling. Hosts supply wall time for dates and a clock for measuring delays.

use std::ops::Sub;
use std::time::{Duration, SystemTime};

/// A local cooldown or an HTTP 429; no request is automatically replayed.
#[derive(Debug, Clone, Copy)]
pub struct RateLimited {
    /// The server's `Retry-After`, if it sent a valid one.
    pub retry_after_seconds: Option<u64>,
    /// How long to wait before the next request.
    pub retry_in_seconds: u64,
}

impl std::fmt::Display for RateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Wanderlog rate limited the request (HTTP 429); retry in {} seconds",
            self.retry_in_seconds
        )
    }
}

impl std::error::Error for RateLimited {}

impl RateLimited {
    /// Accept HTTP dates or whole seconds. A missing or invalid Retry-After uses 60 seconds.
    pub fn from_header(header: Option<&str>, now: SystemTime) -> Self {
        let retry_after_seconds = header.and_then(|value| {
            let value = value.trim();
            if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
                Some(value.parse::<u64>().unwrap_or(u64::MAX))
            } else {
                httpdate::parse_http_date(value).ok().map(|date| {
                    date.duration_since(now)
                        .map(|duration| {
                            duration
                                .as_secs()
                                .saturating_add(u64::from(duration.subsec_nanos() > 0))
                        })
                        .unwrap_or(0)
                })
            }
        });
        Self {
            retry_after_seconds,
            retry_in_seconds: retry_after_seconds.unwrap_or(60),
        }
    }
}

/// One login's rate limit. Use an Instant on native or host-provided elapsed time on Wasm.
pub struct Cooldown<T>(Option<(T, RateLimited)>);

impl<T> Default for Cooldown<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Copy + Ord + Sub<Output = Duration>> Cooldown<T> {
    /// Remaining whole seconds, rounded up. Never advance the clock on reads.
    pub fn remaining(&mut self, now: T) -> Option<RateLimited> {
        let (start, mut limit) = self.0?;
        let elapsed = (now.max(start) - start).as_secs();
        limit.retry_in_seconds = limit.retry_in_seconds.saturating_sub(elapsed);
        if limit.retry_in_seconds == 0 {
            self.0 = None;
            return None;
        }
        Some(limit)
    }

    /// A second concurrent 429 can extend the deadline, but cannot shorten it.
    pub fn record(&mut self, now: T, limit: RateLimited) {
        if self
            .remaining(now)
            .is_none_or(|active| active.retry_in_seconds <= limit.retry_in_seconds)
        {
            self.0 = Some((now, limit));
        }
    }
}

#[cfg(test)]
#[path = "tests/rate.rs"]
mod tests;
