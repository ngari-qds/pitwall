//! Your account's own figures, as BRAIN reports them: daily simulations and submissions, the alphas
//! in each pyramid this quarter and each pyramid's multiplier.
//!
//! Shapes follow ACE Studio's account sync (`GET /users/self/activities/...`). Parsing is tolerant: an
//! unknown or missing part reads as empty, never as a guessed value.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One kind of daily activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    Simulations,
    Submissions,
}

impl ActivityKind {
    pub fn path(self) -> &'static str {
        match self {
            Self::Simulations => "/users/self/activities/simulations",
            Self::Submissions => "/users/self/activities/submissions",
        }
    }
}

/// Daily activity: one count per day, oldest first, with BRAIN's own period totals when given.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    /// `DAILY` when each record is one day (the only granularity a streak can be read from).
    pub granularity: Option<String>,
    /// `(YYYY-MM-DD, count)`, oldest first.
    pub days: Vec<(String, u32)>,
    pub yesterday: Option<u32>,
    pub current: Option<u32>,
    pub previous: Option<u32>,
    pub ytd: Option<u32>,
    pub total: Option<u32>,
}

impl Activity {
    pub fn parse(v: &Value) -> Self {
        let block = |k: &str| {
            v.get(k)
                .and_then(|b| b.get("value"))
                .and_then(Value::as_u64)
                .map(|n| n as u32)
        };
        let rows = v
            .get("records")
            .and_then(|r| r.get("records").or(Some(r)))
            .and_then(Value::as_array);
        let mut days: Vec<(String, u32)> = rows
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let a = row.as_array()?;
                let day = a.first()?.as_str()?;
                let n = a
                    .get(1)
                    .and_then(|n| n.as_u64().or_else(|| n.as_str()?.parse().ok()))?;
                Some((day.get(..10).unwrap_or(day).to_string(), n as u32))
            })
            .collect();
        days.sort();
        days.dedup_by(|a, b| a.0 == b.0);
        Self {
            granularity: v.get("type").and_then(Value::as_str).map(str::to_string),
            days,
            yesterday: block("yesterday"),
            current: block("current"),
            previous: block("previous"),
            ytd: block("ytd"),
            total: block("total"),
        }
    }

    /// Whether each record is one day.
    pub fn is_daily(&self) -> bool {
        self.granularity
            .as_deref()
            .is_none_or(|g| g.eq_ignore_ascii_case("DAILY"))
    }
}

/// One pyramid (region × delay × data category) as BRAIN names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PyramidKey {
    pub region: String,
    pub delay: u8,
    /// The category id (`pv`, `fundamental`…), the same id datasets carry.
    pub category: String,
    pub category_name: Option<String>,
}

/// A pyramid with your alphas in it over a period (`pyramid-alphas`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PyramidCount {
    #[serde(flatten)]
    pub key: PyramidKey,
    pub alphas: u32,
}

/// A pyramid's current multiplier (`pyramid-multipliers`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PyramidMultiplier {
    #[serde(flatten)]
    pub key: PyramidKey,
    pub multiplier: f64,
}

fn pyramid_key(p: &Value) -> Option<PyramidKey> {
    let region = p.get("region")?.as_str()?.to_ascii_uppercase();
    let delay = p
        .get("delay")
        .and_then(|d| d.as_u64().or_else(|| d.as_str()?.parse().ok()))
        .unwrap_or(1) as u8;
    let (category, category_name) = match p.get("category") {
        Some(Value::Object(c)) => {
            let id = c.get("id").and_then(Value::as_str);
            let name = c.get("name").and_then(Value::as_str);
            (id.or(name)?.to_string(), name.map(str::to_string))
        }
        Some(Value::String(s)) => (s.clone(), None),
        _ => return None,
    };
    Some(PyramidKey {
        region,
        delay,
        category,
        category_name,
    })
}

fn pyramids(v: &Value) -> impl Iterator<Item = &Value> {
    v.get("pyramids")
        .or(Some(v))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// Parses a `pyramid-alphas` body.
pub fn parse_pyramid_counts(v: &Value) -> Vec<PyramidCount> {
    pyramids(v)
        .filter_map(|p| {
            Some(PyramidCount {
                key: pyramid_key(p)?,
                alphas: p.get("alphaCount").and_then(Value::as_u64).unwrap_or(0) as u32,
            })
        })
        .collect()
}

/// Parses a `pyramid-multipliers` body.
pub fn parse_pyramid_multipliers(v: &Value) -> Vec<PyramidMultiplier> {
    pyramids(v)
        .filter_map(|p| {
            Some(PyramidMultiplier {
                key: pyramid_key(p)?,
                multiplier: p.get("multiplier").and_then(Value::as_f64)?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_daily_activity_records() {
        let a = Activity::parse(&json!({
            "type": "DAILY",
            "yesterday": {"value": 9}, "total": {"value": 900},
            "records": {"records": [["2026-10-21", 40], ["2026-10-20", 12]]}
        }));
        assert!(a.is_daily());
        assert_eq!(a.days, vec![("2026-10-20".into(), 12), ("2026-10-21".into(), 40)]);
        assert_eq!((a.yesterday, a.total, a.ytd), (Some(9), Some(900), None));
        assert!(Activity::parse(&json!({})).days.is_empty());
    }

    #[test]
    fn reads_pyramids_by_category_id() {
        let counts = parse_pyramid_counts(&json!({"pyramids": [
            {"region": "usa", "delay": 1, "category": {"id": "pv", "name": "Price Volume"}, "alphaCount": 3},
            {"region": "EUR", "delay": 0, "category": {"name": "Model"}},
            {"delay": 1, "category": {"id": "x"}, "alphaCount": 2}
        ]}));
        assert_eq!(counts.len(), 2);
        assert_eq!(counts[0].key.region, "USA");
        assert_eq!(counts[0].key.category, "pv");
        assert_eq!(counts[0].key.category_name.as_deref(), Some("Price Volume"));
        assert_eq!(counts[0].alphas, 3);
        assert_eq!((counts[1].key.category.as_str(), counts[1].alphas), ("Model", 0));
        let m = parse_pyramid_multipliers(&json!({"pyramids": [
            {"region": "USA", "delay": 1, "category": {"id": "pv"}, "multiplier": 1.5},
            {"region": "USA", "delay": 1, "category": {"id": "fundamental"}}
        ]}));
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].multiplier, 1.5);
    }
}
