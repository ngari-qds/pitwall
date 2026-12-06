//! Your records as tables for a spreadsheet, a notebook or another tool: alphas with their
//! metrics, trials with their results, hypotheses, decisions and daily PnL, written as CSV, JSON
//! or JSON lines. Timestamps are written as UTC RFC 3339 and dates as `YYYY-MM-DD`.

use std::io::Write;

use rusqlite::types::ValueRef;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Result, Store, StoreError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportKind {
    /// Every alpha in the warehouse with its IS and OS metrics.
    Alphas,
    /// Every trial with its expression, settings and result.
    Trials,
    Hypotheses,
    /// The append-only decision log of every hypothesis.
    Decisions,
    /// Daily PnL, one row per alpha and day.
    Pnl,
}

impl ExportKind {
    pub const ALL: [ExportKind; 5] = [
        ExportKind::Alphas,
        ExportKind::Trials,
        ExportKind::Hypotheses,
        ExportKind::Decisions,
        ExportKind::Pnl,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ExportKind::Alphas => "alphas",
            ExportKind::Trials => "trials",
            ExportKind::Hypotheses => "hypotheses",
            ExportKind::Decisions => "decisions",
            ExportKind::Pnl => "pnl",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| StoreError::Invalid(format!("nothing to export called {s}")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportFormat {
    #[default]
    Csv,
    Json,
    Jsonl,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Csv => "csv",
            ExportFormat::Json => "json",
            ExportFormat::Jsonl => "jsonl",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "csv" => Ok(ExportFormat::Csv),
            "json" => Ok(ExportFormat::Json),
            "jsonl" | "ndjson" => Ok(ExportFormat::Jsonl),
            _ => Err(StoreError::Invalid(format!(
                "unknown format {s}; use csv, json or jsonl"
            ))),
        }
    }
}

/// Which rows: everything, or narrowed (fields that do not apply to a kind are ignored).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportFilter {
    pub region: Option<String>,
    pub delay: Option<i64>,
    /// Alpha status (ACTIVE, UNSUBMITTED, DECOMMISSIONED…).
    pub status: Option<String>,
    /// Trials and decisions of one hypothesis (trials filed under it included).
    pub hypothesis_id: Option<String>,
    /// PnL of these alphas only.
    pub alpha_ids: Vec<String>,
}

/// A table: column names and rows of JSON values (null, number, text).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

const ALPHAS: &str = "SELECT a.alpha_id, a.type, a.name, a.region, a.delay, a.universe, a.neutralization,
        json_extract(a.settings_json, '$.decay') AS decay, json_extract(a.settings_json, '$.truncation') AS truncation,
        a.status, a.date_created, a.date_submitted, a.os_start_date, a.category, a.color, a.tags_json AS tags,
        a.code, a.selection, a.combo, a.family_hash,
        i.sharpe AS is_sharpe, i.fitness AS is_fitness, i.turnover AS is_turnover, i.returns AS is_returns,
        i.drawdown AS is_drawdown, i.margin AS is_margin,
        o.sharpe AS os_sharpe, o.fitness AS os_fitness, o.turnover AS os_turnover, o.returns AS os_returns,
        o.drawdown AS os_drawdown
     FROM alpha a
     LEFT JOIN alpha_metric i ON i.alpha_id = a.alpha_id AND i.period = 'is'
     LEFT JOIN alpha_metric o ON o.alpha_id = a.alpha_id AND o.period = 'os'
     WHERE (?1 IS NULL OR a.region = ?1) AND (?2 IS NULL OR a.delay = ?2) AND (?3 IS NULL OR a.status = ?3)
     ORDER BY a.date_created DESC, a.alpha_id";

const TRIALS: &str = "SELECT t.id AS trial_id, COALESCE(t.hypothesis_id, f.hypothesis_id) AS hypothesis_id,
        f.trial_id IS NOT NULL AS filed, t.kind, t.origin, t.state, t.created_at, e.source_text AS expression,
        e.family_hash, json_extract(t.settings_json, '$.region') AS region,
        json_extract(t.settings_json, '$.delay') AS delay, json_extract(t.settings_json, '$.universe') AS universe,
        json_extract(t.settings_json, '$.neutralization') AS neutralization,
        json_extract(t.settings_json, '$.decay') AS decay, json_extract(t.settings_json, '$.truncation') AS truncation,
        t.alpha_id, COALESCE(m.sharpe, json_extract(t.capsule_json, '$.result.sharpe')) AS sharpe,
        COALESCE(m.fitness, json_extract(t.capsule_json, '$.result.fitness')) AS fitness,
        COALESCE(m.turnover, json_extract(t.capsule_json, '$.result.turnover')) AS turnover,
        COALESCE(m.returns, json_extract(t.capsule_json, '$.result.returns')) AS returns,
        COALESCE(m.drawdown, json_extract(t.capsule_json, '$.result.drawdown')) AS drawdown,
        t.post_unseal, t.parent_trial_id
     FROM trial t JOIN expression e ON e.id = t.expression_id
     LEFT JOIN trial_filing f ON f.trial_id = t.id
     LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
     WHERE (?1 IS NULL OR json_extract(t.settings_json, '$.region') = ?1)
       AND (?2 IS NULL OR json_extract(t.settings_json, '$.delay') = ?2)
       AND (?3 IS NULL OR t.hypothesis_id = ?3 OR f.hypothesis_id = ?3)
     ORDER BY t.created_at DESC, t.id";

const HYPOTHESES: &str =
    "SELECT id, title, status, idea, mechanism, counterparty, data_rationale, expected_sign,
        horizon_class, expected_turnover_band, scope_json AS scope, kill_criteria, budget_sims, test_period,
        sealed_at, unsealed_at, created_at, updated_at
     FROM hypothesis ORDER BY created_at DESC, id";

const DECISIONS: &str = "SELECT d.id, d.hypothesis_id, h.title AS hypothesis, d.kind, d.rationale,
        d.trial_ids_json AS trial_ids, d.at
     FROM decision d JOIN hypothesis h ON h.id = d.hypothesis_id
     WHERE (?1 IS NULL OR d.hypothesis_id = ?1)
     ORDER BY d.at, d.id";

/// Columns holding Unix milliseconds, written as RFC 3339.
const TIMES: [&str; 6] = [
    "created_at",
    "updated_at",
    "sealed_at",
    "unsealed_at",
    "at",
    "synced_at",
];
/// Columns holding JSON arrays, written as their JSON text in CSV and as arrays in JSON.
const JSON_COLUMNS: [&str; 3] = ["tags", "scope", "trial_ids"];
/// 0/1 columns written as booleans.
const FLAGS: [&str; 2] = ["filed", "post_unseal"];

/// The daily PnL series name.
const PNL: &str = "pnl";

fn rfc3339(ms: i64) -> Value {
    let secs = ms.div_euclid(1000);
    let Ok(day) = i32::try_from(secs.div_euclid(86_400)) else {
        return Value::Null;
    };
    let t = secs.rem_euclid(86_400);
    Value::String(format!(
        "{}T{:02}:{:02}:{:02}Z",
        crate::series::date_string(day),
        t / 3600,
        (t / 60) % 60,
        t % 60
    ))
}

fn cell(column: &str, v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) if TIMES.contains(&column) => rfc3339(i),
        ValueRef::Integer(i) if FLAGS.contains(&column) => Value::Bool(i != 0),
        ValueRef::Integer(i) => Value::from(i),
        ValueRef::Real(f) => serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number),
        ValueRef::Text(t) => {
            let s = String::from_utf8_lossy(t).to_string();
            if JSON_COLUMNS.contains(&column) {
                serde_json::from_str(&s).unwrap_or(Value::String(s))
            } else {
                Value::String(s)
            }
        }
        ValueRef::Blob(_) => Value::Null,
    }
}

impl Store {
    fn query_table(&self, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Result<Table> {
        let conn = self.read();
        let mut stmt = conn.prepare(sql)?;
        let columns: Vec<String> = stmt.column_names().into_iter().map(str::to_string).collect();
        let mut rows = Vec::new();
        let mut q = stmt.query(params)?;
        while let Some(r) = q.next()? {
            let mut row = Vec::with_capacity(columns.len());
            for (i, c) in columns.iter().enumerate() {
                row.push(cell(c, r.get_ref(i)?));
            }
            rows.push(row);
        }
        Ok(Table { columns, rows })
    }

    /// The rows of one kind of record.
    pub fn export_table(&self, kind: ExportKind, f: &ExportFilter) -> Result<Table> {
        match kind {
            ExportKind::Alphas => self.query_table(ALPHAS, &[&f.region, &f.delay, &f.status]),
            ExportKind::Trials => self.query_table(TRIALS, &[&f.region, &f.delay, &f.hypothesis_id]),
            ExportKind::Hypotheses => self.query_table(HYPOTHESES, &[]),
            ExportKind::Decisions => self.query_table(DECISIONS, &[&f.hypothesis_id]),
            ExportKind::Pnl => {
                let ids = if f.alpha_ids.is_empty() {
                    let mut ids = self.alphas_with_series(PNL)?;
                    if f.region.is_some() || f.delay.is_some() || f.status.is_some() {
                        let wanted = self.query_table(ALPHAS, &[&f.region, &f.delay, &f.status])?;
                        let keep: std::collections::HashSet<&str> =
                            wanted.rows.iter().filter_map(|r| r[0].as_str()).collect();
                        ids.retain(|id| keep.contains(id.as_str()));
                    }
                    ids
                } else {
                    f.alpha_ids.clone()
                };
                let mut table = Table {
                    columns: vec!["alpha_id".into(), "date".into(), "pnl".into()],
                    rows: Vec::new(),
                };
                for (id, s) in self.series_many(&ids, PNL)? {
                    let (days, values) = s.since(i32::MIN);
                    for (d, v) in days.iter().zip(values) {
                        table.rows.push(vec![
                            Value::String(id.clone()),
                            Value::String(crate::series::date_string(*d)),
                            serde_json::Number::from_f64(*v).map_or(Value::Null, Value::Number),
                        ]);
                    }
                }
                Ok(table)
            }
        }
    }
}

fn csv_field(v: &Value) -> String {
    let s = match v {
        Value::Null => return String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if s.contains([',', '"', '\n', '\r']) || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

impl Table {
    fn object(&self, row: &[Value]) -> Value {
        let mut m = Map::new();
        for (c, v) in self.columns.iter().zip(row) {
            m.insert(c.clone(), v.clone());
        }
        Value::Object(m)
    }

    /// Writes the table; returns the number of rows.
    pub fn write(&self, format: ExportFormat, out: &mut dyn Write) -> std::io::Result<usize> {
        match format {
            ExportFormat::Csv => {
                let header: Vec<String> = self
                    .columns
                    .iter()
                    .map(|c| csv_field(&Value::String(c.clone())))
                    .collect();
                out.write_all(header.join(",").as_bytes())?;
                out.write_all(b"\r\n")?;
                for row in &self.rows {
                    let line: Vec<String> = row.iter().map(csv_field).collect();
                    out.write_all(line.join(",").as_bytes())?;
                    out.write_all(b"\r\n")?;
                }
            }
            ExportFormat::Json => {
                let all: Vec<Value> = self.rows.iter().map(|r| self.object(r)).collect();
                serde_json::to_writer_pretty(&mut *out, &all)?;
                out.write_all(b"\n")?;
            }
            ExportFormat::Jsonl => {
                for row in &self.rows {
                    serde_json::to_writer(&mut *out, &self.object(row))?;
                    out.write_all(b"\n")?;
                }
            }
        }
        out.flush()?;
        Ok(self.rows.len())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn csv_quotes_only_what_needs_it() {
        let t = Table {
            columns: vec!["a".into(), "b".into(), "c".into()],
            rows: vec![
                vec![json_s("rank(close, 5)"), Value::Null, json_s("say \"hi\"")],
                vec![Value::from(1.5), Value::Bool(true), json_s("-rank(x)")],
            ],
        };
        let mut out = Vec::new();
        assert_eq!(t.write(ExportFormat::Csv, &mut out).unwrap(), 2);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "a,b,c\r\n\"rank(close, 5)\",,\"say \"\"hi\"\"\"\r\n1.5,true,-rank(x)\r\n"
        );
        let mut out = Vec::new();
        t.write(ExportFormat::Jsonl, &mut out).unwrap();
        let first: Value =
            serde_json::from_str(String::from_utf8(out).unwrap().lines().next().unwrap()).unwrap();
        assert_eq!(first["a"], "rank(close, 5)");
        assert!(first["b"].is_null());
    }

    fn json_s(s: &str) -> Value {
        Value::String(s.into())
    }

    #[test]
    fn every_kind_exports_from_an_empty_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("p.db")).unwrap();
        for k in ExportKind::ALL {
            let t = store.export_table(k, &ExportFilter::default()).unwrap();
            assert!(t.rows.is_empty());
            assert!(!t.columns.is_empty(), "{k:?}");
            assert_eq!(ExportKind::parse(k.as_str()).unwrap(), k);
        }
        let h = store
            .create_hypothesis(&crate::ledger::HypothesisDraft {
                title: "Reversal".into(),
                ..Default::default()
            })
            .unwrap();
        let t = store
            .export_table(ExportKind::Hypotheses, &ExportFilter::default())
            .unwrap();
        assert_eq!(t.rows.len(), 1);
        let col = |name: &str| t.columns.iter().position(|c| c == name).unwrap();
        assert_eq!(t.rows[0][col("id")], h.as_str());
        assert!(t.rows[0][col("created_at")].as_str().unwrap().ends_with('Z'));
        assert!(t.rows[0][col("scope")].is_array());
    }
}
