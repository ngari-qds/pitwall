//! Daily series per alpha, starting with daily PnL (roadmap 2.2).

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::{Result, Store, StoreError, now_ms};

/// A daily series: strictly increasing day numbers (days since 1970-01-01) and one value per day.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Series {
    pub days: Vec<i32>,
    pub values: Vec<f64>,
}

impl Series {
    /// Builds a series, rejecting mismatched lengths, unordered or repeated days, and non-finite values.
    pub fn new(days: Vec<i32>, values: Vec<f64>) -> Result<Self> {
        if days.len() != values.len() {
            return Err(StoreError::Invalid(format!(
                "{} days but {} values",
                days.len(),
                values.len()
            )));
        }
        if days.is_empty() {
            return Err(StoreError::Invalid("an empty series".into()));
        }
        if days.windows(2).any(|w| w[1] <= w[0]) {
            return Err(StoreError::Invalid("days must be strictly increasing".into()));
        }
        if values.iter().any(|v| !v.is_finite()) {
            return Err(StoreError::Invalid("values must be finite".into()));
        }
        Ok(Self { days, values })
    }

    pub fn len(&self) -> usize {
        self.days.len()
    }

    pub fn is_empty(&self) -> bool {
        self.days.is_empty()
    }

    /// The part of the series on or after `first_day`.
    pub fn since(&self, first_day: i32) -> (&[i32], &[f64]) {
        let start = self.days.partition_point(|d| *d < first_day);
        (&self.days[start..], &self.values[start..])
    }
}

/// Days since 1970-01-01 for a `YYYY-MM-DD` date (also accepts a longer ISO timestamp).
pub fn day_number(date: &str) -> Option<i32> {
    let d = date.get(..10)?;
    let mut parts = d.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm), exact for the proleptic Gregorian calendar.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    i32::try_from(era * 146_097 + doe - 719_468).ok()
}

/// `YYYY-MM-DD` for a day number.
pub fn date_string(day: i32) -> String {
    let z = i64::from(day) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn encode_days(days: &[i32]) -> Vec<u8> {
    days.iter().flat_map(|d| d.to_le_bytes()).collect()
}

fn encode_values(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub(crate) fn decode_blobs(days: &[u8], data: &[u8]) -> Result<Series> {
    if !days.len().is_multiple_of(4) || !data.len().is_multiple_of(8) || days.len() / 4 != data.len() / 8 {
        return Err(StoreError::Invalid("a stored series is corrupt".into()));
    }
    let days = days
        .chunks_exact(4)
        .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let values = data
        .chunks_exact(8)
        .map(|c| f64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
        .collect();
    Ok(Series { days, values })
}

/// How many alphas have a series, out of how many alphas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesCoverage {
    pub with_series: i64,
    pub alphas: i64,
}

impl Store {
    /// Stores (or replaces) an alpha's series. `source` records which record set it came from.
    pub fn put_series(&self, alpha_id: &str, name: &str, series: &Series, source: &str) -> Result<()> {
        let n = series.len();
        self.conn().execute(
            "INSERT INTO alpha_series (alpha_id, name, first_day, last_day, points, days, data, source, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (alpha_id, name) DO UPDATE SET first_day = excluded.first_day,
                last_day = excluded.last_day, points = excluded.points, days = excluded.days,
                data = excluded.data, source = excluded.source, fetched_at = excluded.fetched_at",
            params![
                alpha_id,
                name,
                series.days[0],
                series.days[n - 1],
                i64::try_from(n).unwrap_or(i64::MAX),
                encode_days(&series.days),
                encode_values(&series.values),
                source,
                now_ms()
            ],
        )?;
        Ok(())
    }

    pub fn series(&self, alpha_id: &str, name: &str) -> Result<Option<Series>> {
        let row: Option<(Vec<u8>, Vec<u8>)> = self
            .read()
            .query_row(
                "SELECT days, data FROM alpha_series WHERE alpha_id = ?1 AND name = ?2",
                params![alpha_id, name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(d, v)| decode_blobs(&d, &v)).transpose()
    }

    /// Returns a series and its recorded provenance from the same snapshot.
    pub fn series_with_source(&self, alpha_id: &str, name: &str) -> Result<Option<(Series, String)>> {
        let row: Option<(Vec<u8>, Vec<u8>, String)> = self.read().query_row(
            "SELECT days, data, source FROM alpha_series WHERE alpha_id = ?1 AND name = ?2",
            params![alpha_id, name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).optional()?;
        row.map(|(days, values, source)| Ok((decode_blobs(&days, &values)?, source))).transpose()
    }

    /// Series of several alphas at once (those that have one), in the order given.
    pub fn series_many(&self, alpha_ids: &[String], name: &str) -> Result<Vec<(String, Series)>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare_cached("SELECT days, data FROM alpha_series WHERE alpha_id = ?1 AND name = ?2")?;
        let mut out = Vec::new();
        for id in alpha_ids {
            let row: Option<(Vec<u8>, Vec<u8>)> = stmt
                .query_row(params![id, name], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            if let Some((d, v)) = row {
                out.push((id.clone(), decode_blobs(&d, &v)?));
            }
        }
        Ok(out)
    }

    /// Alphas without the named series, newest first: the queue for a series sync.
    pub fn alphas_missing_series(&self, name: &str, limit: u32) -> Result<Vec<String>> {
        self.alphas_missing_series_in(name, &crate::alphas::AlphaScope::default(), limit)
    }

    /// Alphas in a scope without the named series, newest first.
    pub fn alphas_missing_series_in(
        &self,
        name: &str,
        scope: &crate::alphas::AlphaScope,
        limit: u32,
    ) -> Result<Vec<String>> {
        let (cond, mut args) = scope.sql(2);
        let sql = format!(
            "SELECT a.alpha_id FROM alpha a
             WHERE NOT EXISTS (SELECT 1 FROM alpha_series s WHERE s.alpha_id = a.alpha_id AND s.name = ?1){cond}
             ORDER BY a.date_created DESC, a.alpha_id LIMIT ?2"
        );
        args.insert(0, rusqlite::types::Value::Integer(i64::from(limit)));
        args.insert(0, rusqlite::types::Value::Text(name.to_string()));
        let conn = self.read();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// Alphas in a scope whose named series is missing or was fetched before `fetched_before`
    /// (ms since the epoch), newest first: a live alpha's PnL grows every day.
    pub fn alphas_with_stale_series_in(
        &self,
        name: &str,
        scope: &crate::alphas::AlphaScope,
        fetched_before: i64,
        limit: u32,
    ) -> Result<Vec<String>> {
        let (cond, mut args) = scope.sql(3);
        let sql = format!(
            "SELECT a.alpha_id FROM alpha a
             LEFT JOIN alpha_series s ON s.alpha_id = a.alpha_id AND s.name = ?1
             WHERE (s.alpha_id IS NULL OR s.fetched_at < ?3){cond}
             ORDER BY a.date_created DESC, a.alpha_id LIMIT ?2"
        );
        args.insert(0, rusqlite::types::Value::Integer(fetched_before));
        args.insert(0, rusqlite::types::Value::Integer(i64::from(limit)));
        args.insert(0, rusqlite::types::Value::Text(name.to_string()));
        let conn = self.read();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// Alphas in a scope (for refetching a slice of the account).
    pub fn alpha_ids_in(&self, scope: &crate::alphas::AlphaScope) -> Result<Vec<String>> {
        let (cond, args) = scope.sql(0);
        let sql = format!(
            "SELECT a.alpha_id FROM alpha a WHERE 1 = 1{cond} ORDER BY a.date_created DESC, a.alpha_id"
        );
        let conn = self.read();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// Every alpha that has the named series.
    pub fn alphas_with_series(&self, name: &str) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt = conn.prepare("SELECT alpha_id FROM alpha_series WHERE name = ?1 ORDER BY alpha_id")?;
        let rows = stmt
            .query_map([name], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    pub fn series_coverage(&self, name: &str) -> Result<SeriesCoverage> {
        Ok(self.read().query_row(
            "SELECT (SELECT COUNT(*) FROM alpha_series WHERE name = ?1), (SELECT COUNT(*) FROM alpha)",
            [name],
            |r| {
                Ok(SeriesCoverage {
                    with_series: r.get(0)?,
                    alphas: r.get(1)?,
                })
            },
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_numbers_round_trip_across_eras_and_leap_years() {
        assert_eq!(day_number("1970-01-01"), Some(0));
        assert_eq!(day_number("2000-02-29"), Some(11_016));
        assert_eq!(day_number("2026-10-12T00:00:00Z"), Some(20_738));
        for day in [-1, 0, 59, 60, 11_016, 20_738, 40_000] {
            assert_eq!(day_number(&date_string(day)), Some(day), "{day}");
        }
        assert_eq!(day_number("2026-13-01"), None);
        assert_eq!(day_number("bad"), None);
    }

    #[test]
    fn series_validation() {
        assert!(Series::new(vec![1, 2], vec![1.0]).is_err());
        assert!(Series::new(vec![2, 1], vec![1.0, 2.0]).is_err());
        assert!(Series::new(vec![1, 1], vec![1.0, 2.0]).is_err());
        assert!(Series::new(vec![1], vec![f64::NAN]).is_err());
        let s = Series::new(vec![1, 3, 5], vec![1.0, 2.0, 3.0]).unwrap();
        assert_eq!(s.since(3), (&[3, 5][..], &[2.0, 3.0][..]));
        assert_eq!(s.since(9).0.len(), 0);
    }
}
