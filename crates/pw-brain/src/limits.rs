//! Quota and rate-limit headers.

use std::time::Duration;

use reqwest::header::HeaderMap;
use serde::Serialize;

/// Limits reported on a response. Each field is present only if BRAIN sent the header.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RateLimits {
    /// Daily simulation quota (`X-Ratelimit-Limit`, on `POST /simulations`).
    pub daily_limit: Option<u32>,
    pub daily_remaining: Option<u32>,
    /// Seconds until the daily quota resets (`X-Ratelimit-Reset`).
    pub daily_reset_secs: Option<u64>,
    pub minute_limit: Option<u32>,
    pub minute_remaining: Option<u32>,
    pub second_limit: Option<u32>,
    pub second_remaining: Option<u32>,
}

impl RateLimits {
    pub fn from_headers(h: &HeaderMap) -> Self {
        let num = |name: &str| {
            h.get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<f64>().ok())
        };
        let u32_of = |name: &str| num(name).filter(|v| *v >= 0.0).map(|v| v as u32);
        Self {
            daily_limit: u32_of("x-ratelimit-limit"),
            daily_remaining: u32_of("x-ratelimit-remaining"),
            daily_reset_secs: num("x-ratelimit-reset").filter(|v| *v >= 0.0).map(|v| v as u64),
            minute_limit: u32_of("x-ratelimit-limit-minute"),
            minute_remaining: u32_of("x-ratelimit-remaining-minute"),
            second_limit: u32_of("x-ratelimit-limit-second"),
            second_remaining: u32_of("x-ratelimit-remaining-second"),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Parses `Retry-After` (seconds, possibly fractional). Zero or absent means "ready now".
pub fn retry_after(h: &HeaderMap) -> Option<Duration> {
    let secs: f64 = h.get("retry-after")?.to_str().ok()?.trim().parse().ok()?;
    (secs.is_finite() && secs > 0.0).then(|| Duration::from_secs_f64(secs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{HeaderName, HeaderValue};

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    #[test]
    fn parses_daily_and_window_limits() {
        let l = RateLimits::from_headers(&headers(&[
            ("X-Ratelimit-Limit", "5000"),
            ("X-Ratelimit-Remaining", "4213"),
            ("X-Ratelimit-Reset", "3600"),
            ("x-ratelimit-remaining-minute", "58"),
        ]));
        assert_eq!(l.daily_limit, Some(5000));
        assert_eq!(l.daily_remaining, Some(4213));
        assert_eq!(l.daily_reset_secs, Some(3600));
        assert_eq!(l.minute_remaining, Some(58));
        assert_eq!(l.second_remaining, None);
    }

    #[test]
    fn retry_after_handles_fractions_and_zero() {
        assert_eq!(
            retry_after(&headers(&[("Retry-After", "2.5")])),
            Some(Duration::from_millis(2500))
        );
        assert_eq!(retry_after(&headers(&[("Retry-After", "0")])), None);
        assert_eq!(retry_after(&headers(&[])), None);
    }
}
