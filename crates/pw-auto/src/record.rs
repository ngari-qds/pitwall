//! Your record: what did best for you in each market (region · delay · universe), learned from the
//! alphas you submitted (or all your alphas, when asked). Each setting, dataset, data category,
//! outer operator, crowding and coverage band, and field count gets its alphas' average in-sample
//! Sharpe and fitness and, where BRAIN has it, out-of-sample Sharpe, and a score: the in-sample
//! fitness (each alpha counted up to 5, so one lucky alpha cannot carry a group) pulled toward the
//! market's average for small samples, with the out-of-sample Sharpe counted in once two alphas
//! have one. Every number carries its n.
//!
//! It answers the questions a friend's notes raise from their own alphas (few users held up best
//! out of sample; coverage under 50% worst; two fields beat one) with your own evidence, and feeds
//! the Untapped Fields ranking.

use std::collections::{BTreeMap, HashMap};

use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use pw_store::catalog::{PoolField, ScopeKey};
use serde::{Deserialize, Serialize};

/// Small samples are pulled toward the market's average by this many alphas' worth.
pub const SHRINK: f64 = 5.0;

/// What to learn from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecordRequest {
    pub region: Option<String>,
    pub delay: Option<u8>,
    pub universe: Option<String>,
    /// Alphas created on or after this day (`YYYY-MM-DD`).
    pub since: Option<String>,
    /// Only submitted alphas (the default); otherwise every regular alpha with figures.
    pub submitted_only: bool,
}

impl Default for RecordRequest {
    fn default() -> Self {
        Self {
            region: None,
            delay: None,
            universe: None,
            since: None,
            submitted_only: true,
        }
    }
}

/// One value's record (a neutralization, a dataset…).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stat {
    pub value: String,
    pub n: u32,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub os_sharpe: Option<f64>,
    pub n_os: u32,
    /// For ranking: shrunk toward the market's average, out-of-sample counted in.
    pub score: f64,
}

/// One market's record.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketRecord {
    pub market: String,
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universe: String,
    pub alphas: u32,
    pub with_os: u32,
    /// The market's average capped fitness (the prior small groups are pulled toward).
    pub prior: f64,
    pub neutralization: Vec<Stat>,
    pub decay: Vec<Stat>,
    pub truncation: Vec<Stat>,
    pub datasets: Vec<Stat>,
    pub categories: Vec<Stat>,
    /// The outermost operator of the alpha's last statement (after a minus).
    pub outer_operators: Vec<Stat>,
    /// The fewest researchers using any of its fields.
    pub crowding: Vec<Stat>,
    /// The lowest coverage of its fields.
    pub coverage: Vec<Stat>,
    pub field_count: Vec<Stat>,
    /// Matrix only, or with a vector field.
    pub field_type: Vec<Stat>,
}

impl MarketRecord {
    /// The score of a dataset or category here, when your alphas have used it.
    pub fn score_of(&self, dataset: Option<&str>, category: Option<&str>) -> Option<(f64, u32)> {
        let find = |list: &[Stat], v: Option<&str>| {
            v.and_then(|v| list.iter().find(|s| s.value.eq_ignore_ascii_case(v)))
                .map(|s| (s.score, s.n))
        };
        find(&self.datasets, dataset).or_else(|| find(&self.categories, category))
    }
}

/// What your record says overall.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub markets: Vec<MarketRecord>,
    pub alphas: u32,
    /// Alphas read but left out (no settings, no figures, a SuperAlpha).
    pub left_out: u32,
    pub notes: Vec<String>,
}

struct Row {
    sharpe: Option<f64>,
    fitness: Option<f64>,
    os: Option<f64>,
    keys: Vec<(&'static str, String)>,
}

fn avg(xs: impl Iterator<Item = Option<f64>>) -> (Option<f64>, u32) {
    let v: Vec<f64> = xs.flatten().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        (None, 0)
    } else {
        (Some(v.iter().sum::<f64>() / v.len() as f64), v.len() as u32)
    }
}

fn stats(rows: &[Row], group: &str, prior: f64) -> Vec<Stat> {
    let mut by: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for r in rows {
        for (g, v) in &r.keys {
            if *g == group && !v.is_empty() {
                by.entry(v.clone()).or_default().push(r);
            }
        }
    }
    let mut out: Vec<Stat> = by
        .into_iter()
        .map(|(value, rs)| {
            let (sharpe, _) = avg(rs.iter().map(|r| r.sharpe));
            let (fitness, _) = avg(rs.iter().map(|r| r.fitness));
            let (capped, nc) = avg(rs.iter().map(|r| r.fitness.map(|f| f.clamp(-2.0, 5.0))));
            let mut score = match capped {
                Some(c) => (c * f64::from(nc) + prior * SHRINK) / (f64::from(nc) + SHRINK),
                None => prior,
            };
            let (os, n_os) = avg(rs.iter().map(|r| r.os));
            if let Some(o) = os
                && n_os >= 2
            {
                score =
                    0.7 * score + 0.3 * ((o * f64::from(n_os) + score * SHRINK) / (f64::from(n_os) + SHRINK));
            }
            Stat {
                value,
                n: rs.len() as u32,
                sharpe,
                fitness,
                os_sharpe: os,
                n_os,
                score,
            }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| b.n.cmp(&a.n)));
    out
}

/// The crowding band of a researcher count.
pub fn crowding_band(users: Option<i64>) -> String {
    match users {
        None => "unknown".into(),
        Some(0) => "0 (virgin)".into(),
        Some(1..=5) => "1–5".into(),
        Some(6..=50) => "6–50".into(),
        Some(51..=500) => "51–500".into(),
        Some(_) => "over 500".into(),
    }
}

/// The coverage band of a fraction.
pub fn coverage_band(c: Option<f64>) -> String {
    match c {
        None => "unknown".into(),
        Some(c) if c >= 0.9 => "90% or more".into(),
        Some(c) if c >= 0.7 => "70–90%".into(),
        Some(c) if c >= 0.5 => "50–70%".into(),
        Some(_) => "under 50%".into(),
    }
}

fn decay_band(d: u32) -> String {
    match d {
        0 => "0".into(),
        1..=3 => "1–3".into(),
        4..=8 => "4–8".into(),
        _ => "9 or more".into(),
    }
}

fn truncation_band(t: f64) -> String {
    if t <= 0.02 {
        "0.02 or less".into()
    } else if t <= 0.05 {
        "0.03–0.05".into()
    } else if t <= 0.1 {
        "0.06–0.10".into()
    } else {
        "over 0.10".into()
    }
}

/// The outer operator of an expression's last statement (after a minus).
pub fn outer_operator(code: &str) -> Option<String> {
    let last = crate::judge::statements(code).pop()?;
    let t = last.trim().trim_start_matches('-').trim_start_matches('(').trim();
    crate::judge::outer_call(t)
        .map(|(n, _)| n.to_ascii_lowercase())
        .or_else(|| {
            let open = t.find('(')?;
            let name = t[..open].trim();
            (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .then(|| name.to_ascii_lowercase())
        })
}

/// Your record, by market.
pub fn record(store: &Store, req: &RecordRequest) -> pw_store::Result<Record> {
    let alphas = store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        region: req.region.clone(),
        delay: req.delay.map(i64::from),
        universe: req.universe.clone(),
        limit: Some(20_000),
        ..AlphaFilter::default()
    })?;
    // Each market's fields, loaded once.
    let mut fields: HashMap<ScopeKey, HashMap<String, PoolField>> = HashMap::new();
    let mut markets: BTreeMap<(String, String, u8, String), Vec<Row>> = BTreeMap::new();
    let mut left_out = 0;
    for row in alphas {
        if req.submitted_only && row.date_submitted.is_none() {
            continue;
        }
        if let Some(since) = &req.since
            && row
                .date_created
                .as_deref()
                .is_some_and(|d| d.get(..10).unwrap_or(d) < since.as_str())
        {
            continue;
        }
        let (Some(code), Some(is)) = (row.code.as_deref(), row.is.as_ref()) else {
            left_out += 1;
            continue;
        };
        let Ok(alpha) = store.alpha(&row.alpha_id) else {
            left_out += 1;
            continue;
        };
        let Some(s) = alpha.settings.as_ref() else {
            left_out += 1;
            continue;
        };
        let scope = ScopeKey::new(&s.instrument_type, &s.region, s.delay, &s.universe);
        let known = fields.entry(scope.clone()).or_insert_with(|| {
            store
                .field_pool(&scope)
                .unwrap_or_default()
                .into_iter()
                .map(|f| (f.id.clone(), f))
                .collect()
        });
        let names: std::collections::BTreeSet<String> = known.keys().cloned().collect();
        let (_, used) = pw_store::intel::operators_and_fields(code, &names);
        let used: Vec<&PoolField> = used
            .iter()
            .filter_map(|f| known.get(f))
            .filter(|f| !f.kind.eq_ignore_ascii_case("GROUP"))
            .collect();
        let os = store.alpha_metric(&row.alpha_id, "os")?.and_then(|m| m.sharpe);
        let mut keys: Vec<(&'static str, String)> = vec![
            ("neutralization", s.neutralization.to_ascii_uppercase()),
            ("decay", decay_band(s.decay)),
            ("truncation", truncation_band(s.truncation)),
        ];
        for f in &used {
            if let Some(d) = &f.dataset_id {
                keys.push(("dataset", d.clone()));
            }
            if let Some(c) = &f.category {
                keys.push(("category", c.clone()));
            }
        }
        keys.sort();
        keys.dedup();
        if let Some(op) = outer_operator(code) {
            keys.push(("outer", op));
        }
        if !used.is_empty() {
            let fewest = used.iter().filter_map(|f| f.user_count).min();
            keys.push(("crowding", crowding_band(fewest)));
            let lowest = used
                .iter()
                .filter_map(|f| f.coverage)
                .fold(None::<f64>, |a, c| Some(a.map_or(c, |a| a.min(c))));
            keys.push(("coverage", coverage_band(lowest)));
            keys.push((
                "fields",
                match used.len() {
                    1 => "1 field".to_string(),
                    2 => "2 fields".to_string(),
                    _ => "3 or more".to_string(),
                },
            ));
            keys.push((
                "type",
                if used.iter().any(|f| f.kind.eq_ignore_ascii_case("VECTOR")) {
                    "with a vector field".to_string()
                } else {
                    "matrix only".to_string()
                },
            ));
        }
        markets
            .entry((
                s.instrument_type.clone(),
                s.region.clone(),
                s.delay,
                s.universe.clone(),
            ))
            .or_default()
            .push(Row {
                sharpe: is.sharpe,
                fitness: is.fitness,
                os,
                keys,
            });
    }
    let mut out = Vec::new();
    let mut total = 0;
    for ((instrument_type, region, delay, universe), rows) in markets {
        total += rows.len() as u32;
        let (prior, _) = avg(rows.iter().map(|r| r.fitness.map(|f| f.clamp(-2.0, 5.0))));
        let prior = prior.unwrap_or(0.0);
        out.push(MarketRecord {
            market: format!("{region} D{delay} {universe}"),
            alphas: rows.len() as u32,
            with_os: rows.iter().filter(|r| r.os.is_some()).count() as u32,
            prior,
            neutralization: stats(&rows, "neutralization", prior),
            decay: stats(&rows, "decay", prior),
            truncation: stats(&rows, "truncation", prior),
            datasets: stats(&rows, "dataset", prior),
            categories: stats(&rows, "category", prior),
            outer_operators: stats(&rows, "outer", prior),
            crowding: stats(&rows, "crowding", prior),
            coverage: stats(&rows, "coverage", prior),
            field_count: stats(&rows, "fields", prior),
            field_type: stats(&rows, "type", prior),
            instrument_type,
            region,
            delay,
            universe,
        });
    }
    out.sort_by(|a, b| b.alphas.cmp(&a.alphas).then_with(|| a.market.cmp(&b.market)));
    let mut notes = Vec::new();
    if out.is_empty() {
        notes.push(if req.submitted_only {
            "no submitted regular alphas with settings and figures yet: fetch your alphas on the Data screen, or include unsubmitted ones".into()
        } else {
            "no regular alphas with settings and figures yet: fetch your alphas on the Data screen".into()
        });
    }
    Ok(Record {
        markets: out,
        alphas: total,
        left_out,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_and_outer_operators_read_as_written() {
        assert_eq!(crowding_band(Some(0)), "0 (virgin)");
        assert_eq!(crowding_band(Some(4)), "1–5");
        assert_eq!(coverage_band(Some(0.95)), "90% or more");
        assert_eq!(coverage_band(Some(0.4)), "under 50%");
        assert_eq!(
            outer_operator("a = rank(close); -ts_rank(a, 21)").as_deref(),
            Some("ts_rank")
        );
        assert_eq!(
            outer_operator("-(group_rank(x, sector))").as_deref(),
            Some("group_rank")
        );
        assert_eq!(outer_operator("close").as_deref(), None);
    }

    #[test]
    fn small_groups_are_pulled_toward_the_average() {
        let row = |f: f64, os: Option<f64>, v: &str| Row {
            sharpe: Some(f),
            fitness: Some(f),
            os,
            keys: vec![("dataset", v.to_string())],
        };
        let rows = vec![
            row(2.5, None, "lucky"),
            row(1.5, Some(1.2), "steady"),
            row(1.6, Some(1.4), "steady"),
            row(1.4, Some(1.3), "steady"),
            row(1.5, Some(1.1), "steady"),
            row(1.6, Some(1.2), "steady"),
            row(1.5, None, "steady"),
        ];
        let s = stats(&rows, "dataset", 1.0);
        // One lucky alpha (fitness 2.5) does not outrank six steady ones that held up out of sample.
        assert_eq!(s[0].value, "steady", "{s:?}");
        assert_eq!(s[0].n, 6);
        assert_eq!(s[0].n_os, 5);
    }
}
