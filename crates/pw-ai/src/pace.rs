//! Keeping to a provider's rate limits: requests to one service are spaced by a gap that grows when
//! the service says it is too busy (HTTP 429) and shrinks again as requests go through, shared by
//! every request to that service in this process. The reset headers services send say how long to
//! wait before a retry.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The widest gap kept between two requests to one service.
const MAX_GAP: Duration = Duration::from_secs(30);
/// The gap after a first 429.
const FIRST_GAP: Duration = Duration::from_secs(2);

/// The spacing of requests to one service.
#[derive(Debug)]
pub struct Pacer {
    state: Mutex<(Instant, Duration)>,
}

impl Pacer {
    fn new() -> Self {
        Self {
            state: Mutex::new((Instant::now(), Duration::ZERO)),
        }
    }

    /// Waits for this request's turn, then holds the next one back by the gap.
    pub async fn wait(&self) {
        let until = {
            let Ok(mut s) = self.state.lock() else { return };
            let now = Instant::now();
            let at = s.0.max(now);
            s.0 = at + s.1;
            at
        };
        let now = Instant::now();
        if until > now {
            tokio::time::sleep(until - now).await;
        }
    }

    /// The service refused for its rate limit: widen the gap (to at least what it asked for) and
    /// hold every request back until then.
    pub fn limited(&self, retry_after: Option<Duration>) {
        if let Ok(mut s) = self.state.lock() {
            let wider = (s.1 * 2)
                .max(FIRST_GAP)
                .max(retry_after.unwrap_or_default().min(MAX_GAP));
            s.1 = wider.min(MAX_GAP);
            s.0 =
                s.0.max(Instant::now() + retry_after.unwrap_or(s.1).min(Duration::from_secs(120)));
        }
    }

    /// A request went through: narrow the gap again, a little at a time.
    pub fn ok(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.1 = if s.1 < Duration::from_millis(200) {
                Duration::ZERO
            } else {
                s.1 * 3 / 4
            };
        }
    }

    /// The gap now (for tests and the log).
    pub fn gap(&self) -> Duration {
        self.state.lock().map(|s| s.1).unwrap_or_default()
    }
}

/// The pacer of a service (by its name and address), shared across the process.
pub fn pacer(key: &str) -> Arc<Pacer> {
    static PACERS: OnceLock<Mutex<HashMap<String, Arc<Pacer>>>> = OnceLock::new();
    let map = PACERS.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut m) = map.lock() else {
        return Arc::new(Pacer::new());
    };
    m.entry(key.to_string())
        .or_insert_with(|| Arc::new(Pacer::new()))
        .clone()
}

/// `2m59.56s`, `7.66s`, `20ms`, `1h0m0s`: the durations OpenAI and Groq send in reset headers.
fn go_duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    if let Ok(secs) = s.parse::<f64>() {
        return (secs >= 0.0).then(|| Duration::from_secs_f64(secs));
    }
    let mut total = 0.0f64;
    let mut num = String::new();
    let mut chars = s.chars().peekable();
    let mut any = false;
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        let unit = if c == 'm' && chars.peek() == Some(&'s') {
            chars.next();
            "ms"
        } else {
            match c {
                'h' => "h",
                'm' => "m",
                's' => "s",
                _ => return None,
            }
        };
        let v: f64 = num.parse().ok()?;
        num.clear();
        any = true;
        total += match unit {
            "h" => v * 3600.0,
            "m" => v * 60.0,
            "s" => v,
            _ => v / 1000.0,
        };
    }
    (any && num.is_empty()).then(|| Duration::from_secs_f64(total))
}

/// How long a service asks to wait, from its headers: `retry-after` (seconds), or a reset time
/// (`x-ratelimit-reset` as epoch seconds or milliseconds, `x-ratelimit-reset-requests` and
/// `-tokens` as durations). The longest one given, at most two minutes.
pub fn reset_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let text = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).map(str::trim);
    let mut waits: Vec<Duration> = Vec::new();
    if let Some(v) = text("retry-after")
        && let Ok(secs) = v.parse::<f64>()
    {
        waits.push(Duration::from_secs_f64(secs.max(0.0)));
    }
    if let Some(v) = text("x-ratelimit-reset")
        && let Ok(n) = v.parse::<f64>()
    {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        // Epoch milliseconds (OpenRouter), epoch seconds, or seconds from now.
        let at = if n > 1e12 { n / 1000.0 } else { n };
        let wait = if at > 1e9 { at - now } else { at };
        if wait > 0.0 {
            waits.push(Duration::from_secs_f64(wait));
        }
    }
    for k in ["x-ratelimit-reset-requests", "x-ratelimit-reset-tokens"] {
        if let Some(d) = text(k).and_then(go_duration) {
            waits.push(d);
        }
    }
    waits.into_iter().max().map(|d| d.min(Duration::from_secs(120)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_headers_are_read_in_every_form() {
        assert_eq!(go_duration("2m59.5s"), Some(Duration::from_secs_f64(179.5)));
        assert_eq!(go_duration("20ms"), Some(Duration::from_millis(20)));
        assert_eq!(go_duration("1h0m0s"), Some(Duration::from_secs(3600)));
        assert_eq!(go_duration("7"), Some(Duration::from_secs(7)));
        assert_eq!(go_duration("soon"), None);
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("retry-after", "3".parse().unwrap());
        h.insert("x-ratelimit-reset-requests", "7.5s".parse().unwrap());
        assert_eq!(reset_after(&h), Some(Duration::from_secs_f64(7.5)));
        let ms = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() + 4_000).to_string();
        let mut o = reqwest::header::HeaderMap::new();
        o.insert("x-ratelimit-reset", ms.parse().unwrap());
        let w = reset_after(&o).unwrap();
        assert!(w > Duration::from_secs(2) && w <= Duration::from_secs(4), "{w:?}");
        assert_eq!(reset_after(&reqwest::header::HeaderMap::new()), None);
    }

    #[tokio::test]
    async fn the_gap_widens_on_a_limit_and_narrows_as_requests_go_through() {
        let p = pacer("test-service");
        assert_eq!(p.gap(), Duration::ZERO);
        p.limited(None);
        assert_eq!(p.gap(), FIRST_GAP);
        p.limited(Some(Duration::from_secs(5)));
        assert_eq!(p.gap(), Duration::from_secs(5));
        for _ in 0..30 {
            p.ok();
        }
        assert_eq!(p.gap(), Duration::ZERO);
        assert!(Arc::ptr_eq(&p, &pacer("test-service")), "one pacer per service");
    }
}
