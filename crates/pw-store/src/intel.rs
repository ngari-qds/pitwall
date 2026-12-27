//! Data intelligence (roadmap Phase 6 and 8.7): what changed in the catalog, datasets as pages,
//! families of near-identical fields, which fields your alphas use, and the alphas that depend on
//! fields or datasets BRAIN no longer lists.
//!
//! Everything here is read from the local warehouse: no call to BRAIN, no simulation.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;

use crate::catalog::ScopeKey;
use crate::{Result, Store, StoreError, new_id, now_ms};

const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogChange {
    pub id: String,
    /// `field_added`, `field_removed`, `dataset_added` or `dataset_removed`.
    pub kind: String,
    pub item_id: String,
    pub dataset_id: Option<String>,
    pub scope: String,
    pub at: i64,
}

/// Fields that differ only in their numbers (`implied_volatility_call_30`, `…_120`, `…_360`):
/// probing or trying one of them first usually says enough about the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldFamily {
    /// The name with every run of digits replaced by `#`.
    pub stem: String,
    pub members: Vec<String>,
}

/// The family stem of a field id.
pub fn family_stem(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    let mut in_digits = false;
    for c in id.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            out.push(c);
            in_digits = false;
        }
    }
    out
}

/// Families of two or more fields, largest first; members in name order.
pub fn field_families(ids: &[String]) -> Vec<FieldFamily> {
    let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in ids {
        by.entry(family_stem(id)).or_default().push(id.clone());
    }
    let mut out: Vec<FieldFamily> = by
        .into_iter()
        .filter(|(_, m)| m.len() > 1)
        .map(|(stem, mut members)| {
            members.sort();
            members.dedup();
            FieldFamily { stem, members }
        })
        .filter(|f| f.members.len() > 1)
        .collect();
    out.sort_by(|a, b| b.members.len().cmp(&a.members.len()).then(a.stem.cmp(&b.stem)));
    out
}

/// The identifiers in an expression (field ids, operators, variables), comments left out.
pub fn code_identifiers(code: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut cur = String::new();
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        // Skip `/* … */` and `#` / `//` line comments.
        if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut prev = ' ';
            for d in chars.by_ref() {
                if prev == '*' && d == '/' {
                    break;
                }
                prev = d;
            }
            continue;
        }
        if (c == '/' && chars.peek() == Some(&'/')) || c == '#' {
            for d in chars.by_ref() {
                if d == '\n' {
                    break;
                }
            }
            continue;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            cur.push(c);
        } else if !cur.is_empty() {
            if !cur.starts_with(|x: char| x.is_ascii_digit()) {
                out.insert(std::mem::take(&mut cur));
            }
            cur.clear();
        }
    }
    if !cur.is_empty() && !cur.starts_with(|x: char| x.is_ascii_digit()) {
        out.insert(cur);
    }
    out
}

/// The operators (identifiers called like functions) and data fields (identifiers the catalog lists)
/// in an expression.
pub fn operators_and_fields(
    code: &str,
    known_fields: &BTreeSet<String>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut ops = BTreeSet::new();
    let mut fields = BTreeSet::new();
    let parsed = pw_fx::parse(code);
    let mut assigned = BTreeSet::new();
    for stmt in &parsed.program.stmts {
        let expr = match &stmt.kind {
            pw_fx::ast::StmtKind::Assign { value, .. } | pw_fx::ast::StmtKind::Expr(value) => value,
            pw_fx::ast::StmtKind::Error => continue,
        };
        expr.walk(&mut |node| {
            if let Some(op) = crate::catalog::expression_operator(node) {
                ops.insert(op.to_string());
            }
            if let pw_fx::ast::ExprKind::Ident(name) = &node.kind
                && known_fields.contains(name)
                && !assigned.contains(name)
            {
                fields.insert(name.clone());
            }
        });
        if let pw_fx::ast::StmtKind::Assign { name, .. } = &stmt.kind {
            assigned.insert(name.name.clone());
        }
    }
    (ops, fields)
}

/// An alpha's operators and data fields the way BRAIN counts them for Genius: every operator use,
/// infix ones too (`a + b` is one), but not `ts_backfill` / `group_backfill`; and distinct data
/// fields, not group fields (industry, sector…, and a dataset's own GROUP fields). `None` when the
/// code does not parse.
pub fn genius_counts(code: &str, groups: &pw_fx::MemoryCatalog) -> Option<(usize, usize)> {
    let program = crate::catalog::submitted_program(code)?;
    let source = if let Some(pw_fx::ast::StmtKind::Assign { name, .. }) = program.stmts.last().map(|stmt| &stmt.kind) {
        std::borrow::Cow::Owned(format!("{code}\n;\n{}", name.name))
    } else {
        std::borrow::Cow::Borrowed(code)
    };
    let report = pw_fx::check(&source, groups, &pw_fx::CheckOptions::default());
    let a = report.analysis?;
    Some((a.operator_count, a.unique_fields_excluding_groups))
}

/// How often your alphas use a field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub alphas: u32,
    /// Of them, submitted and live (status ACTIVE).
    pub active: u32,
}

/// A dataset in one scope.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetScope {
    pub scope: String,
    pub region: String,
    pub delay: u8,
    pub universe: String,
    pub coverage: Option<f64>,
    pub value_score: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    /// Fields BRAIN says the dataset has here.
    pub field_count: Option<i64>,
    /// Fields fetched here (exactly, or shared from a sibling universe).
    pub fields_fetched: u32,
    pub pyramid_multiplier: Option<f64>,
    pub themes: Vec<Value>,
    pub fetched_at: i64,
}

/// One row of the dataset list.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetCard {
    pub id: String,
    pub name: Option<String>,
    pub category: Option<String>,
    pub subcategory: Option<String>,
    pub scopes: u32,
    pub regions: Vec<String>,
    pub underutilized_regions: Vec<String>,
    pub fields: u32,
    pub best_coverage: Option<f64>,
    pub value_score: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    pub pyramid_multiplier: Option<f64>,
    /// Your alphas using any of its fields.
    pub used_by_me: u32,
    /// Fields that appeared in the last seven days.
    pub new_fields: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetField {
    pub id: String,
    pub kind: String,
    pub description: Option<String>,
    /// Coverage per scope label, where it was fetched.
    pub coverage: BTreeMap<String, f64>,
    pub underutilized_scopes: Vec<String>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    pub usage: Usage,
    pub family: String,
    pub first_seen: i64,
}

/// A region and delay where the dataset is offered, and whether you already have a live alpha in
/// its category there (BRAIN counts pyramids as region × delay × category).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pyramid {
    pub region: String,
    pub delay: u8,
    pub category: String,
    /// Your live alphas in this region, delay and category.
    pub live: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetPage {
    pub id: String,
    pub name: Option<String>,
    pub category: Option<String>,
    pub subcategory: Option<String>,
    pub description: Option<String>,
    pub first_seen: i64,
    pub scopes: Vec<DatasetScope>,
    pub fields: Vec<DatasetField>,
    pub families: Vec<FieldFamily>,
    pub pyramids: Vec<Pyramid>,
    pub changes: Vec<CatalogChange>,
    /// Your alphas using any of its fields.
    pub used_by_me: Usage,
}

/// One of your alphas that uses something BRAIN no longer lists.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlphaAtRisk {
    pub alpha_id: String,
    pub status: Option<String>,
    pub scope: String,
    pub code: String,
    /// Fields no longer listed in the alpha's scope.
    pub fields: Vec<String>,
    /// Their datasets, where known.
    pub datasets: Vec<String>,
    pub sharpe: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecommissionWatch {
    /// Live and unsubmitted alphas at risk, live first.
    pub at_risk: Vec<AlphaAtRisk>,
    /// Alphas BRAIN has already decommissioned.
    pub decommissioned: u32,
    /// Removals seen in the catalog so far (fields and datasets).
    pub removals: u32,
}

/// One of your alphas with out-of-sample statistics, for "what has generalised for you".
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsRecord {
    pub alpha_id: String,
    pub region: String,
    pub delay: u8,
    pub universe: Option<String>,
    pub neutralization: Option<String>,
    /// Data categories of the fields its code uses.
    pub categories: Vec<String>,
    pub is_sharpe: f64,
    pub os_sharpe: f64,
}

/// Fields two scopes share, per dataset (Transfer Studies: which ideas can travel as they are).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferStudy {
    pub from: String,
    pub to: String,
    pub both: u32,
    pub only_from: u32,
    pub only_to: u32,
    pub datasets: Vec<TransferDataset>,
    /// Your alphas in `from` whose every field is also listed in `to`.
    pub portable_alphas: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferDataset {
    pub dataset_id: String,
    pub both: u32,
    pub only_from: u32,
    pub only_to: u32,
    /// Up to 50 shared field ids.
    pub shared: Vec<String>,
}

/// One of your alphas for the pool map: where it trades, how it did, what data it uses.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolRow {
    pub alpha_id: String,
    pub region: String,
    pub delay: u8,
    pub universe: Option<String>,
    pub status: Option<String>,
    pub sharpe: Option<f64>,
    pub turnover: Option<f64>,
    pub categories: Vec<String>,
    pub date_submitted: Option<String>,
    pub os_start: Option<String>,
}

/// One pyramid: a region, delay and data category, and your alphas in it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyramidCell {
    pub region: String,
    pub delay: u8,
    pub category: String,
    /// Live (submitted, active) alphas among those fetched.
    pub live: u32,
    /// Alphas submitted this quarter: BRAIN's own count when fetched, else counted from your
    /// fetched alphas.
    pub this_quarter: u32,
    /// Whether the pyramid is open to you: listed by BRAIN, or (before that is fetched) offered by
    /// the fetched catalog.
    pub offered: bool,
    /// BRAIN's current multiplier for it, when fetched.
    pub multiplier: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyramidGrid {
    pub quarter: String,
    pub rows: Vec<(String, u8)>,
    pub categories: Vec<String>,
    /// Category names as BRAIN gives them, by id.
    pub labels: BTreeMap<String, String>,
    pub cells: Vec<PyramidCell>,
    /// `brain`: the quarter's counts are BRAIN's own; `alphas`: counted from your fetched alphas
    /// (BRAIN's pyramid counts not fetched this quarter).
    pub source: String,
    /// When BRAIN's account figures were fetched (ms), if ever.
    pub fetched_at: Option<i64>,
}

/// What the Genius program looks at. Each figure comes from BRAIN or from the alphas fetched from
/// it; a figure not fetched is `None`, never estimated.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeniusStats {
    pub quarter: String,
    /// Alphas submitted this quarter (BRAIN's daily submission records when fetched).
    pub signals: u32,
    pub signals_from_brain: bool,
    /// Pyramids holding an alpha submitted this quarter.
    pub pyramids: u32,
    pub pyramids_from_brain: bool,
    /// Operators and data fields per regular alpha submitted this quarter, on average (lower is
    /// better): operators as BRAIN counted them (`operatorCount`) where the fetched alpha carries it.
    pub avg_operators: Option<f64>,
    pub avg_fields: Option<f64>,
    /// The operator sum and denominator use BRAIN's count per alpha, with a local fallback.
    pub operators_sum: Option<f64>,
    pub operators_over: u32,
    pub fields_sum: Option<f64>,
    /// Alphas averaged, and how many of them had BRAIN's operator count.
    pub counted: u32,
    pub operators_from_brain: u32,
    pub regular_submissions: u32,
    /// Distinct operators and fields across them (higher is better).
    pub total_operators: u32,
    pub total_fields: u32,
    /// Consecutive days with a simulation, ending today or yesterday, from BRAIN's daily records.
    pub streak: Option<u32>,
    /// The streak reaches the oldest record fetched, so it is at least this long.
    pub streak_at_least: bool,
    pub longest_streak: Option<u32>,
    /// Simulations BRAIN counted today.
    pub simulations_today: Option<u32>,
    pub genius_level: Option<String>,
    pub live: u32,
    /// When BRAIN's account figures were fetched (ms), if ever.
    pub fetched_at: Option<i64>,
}

/// The calendar quarter of a day (days since 1970-01-01): its label and first day as `YYYY-MM-DD`.
pub fn quarter_of(day: i32) -> (String, String) {
    let date = crate::series::date_string(day);
    let year = &date[..4];
    let month: u32 = date[5..7].parse().unwrap_or(1);
    let q = (month - 1) / 3 + 1;
    (format!("{year}Q{q}"), format!("{year}-{:02}-01", (q - 1) * 3 + 1))
}

pub const QUARTER_OPERATORS_SYNC: &str = "quarter.operators.sync";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct QuarterOperatorSync {
    pub quarter: String,
    pub fetched_at: i64,
    pub unknown_submission_dates: usize,
    #[serde(default)]
    pub evidence: Vec<QuarterAlpha>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct QuarterAlpha {
    pub id: String,
    pub submitted_on: i32,
    pub kind: Option<String>,
    pub language: Option<String>,
    pub code: Option<String>,
    pub selection: Option<String>,
    pub combo: Option<String>,
    pub brain_count: Option<u32>,
}

impl QuarterAlpha {
    pub fn from_listing(id: &str, row: &serde_json::Value, submitted_on: i32) -> Self {
        let text = |path: &str| row.pointer(path).and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty()).map(str::to_owned);
        let count = |path: &str| {
            let value = row.pointer(path)?;
            value.as_u64().and_then(|n| u32::try_from(n).ok()).or_else(|| value.as_str()?.parse().ok())
        };
        Self {
            id: id.to_owned(),
            submitted_on,
            kind: text("/type"),
            language: text("/settings/language").or_else(|| text("/language")),
            code: text("/regular/code"),
            selection: text("/selection/code"),
            combo: text("/combo/code"),
            brain_count: count("/regular/operatorCount").or_else(|| count("/operatorCount")),
        }
    }

    pub fn with_fallback(mut self, older: &Self) -> Self {
        self.kind = self.kind.or_else(|| older.kind.clone());
        self.language = self.language.or_else(|| older.language.clone());
        self.code = self.code.or_else(|| older.code.clone());
        self.selection = self.selection.or_else(|| older.selection.clone());
        self.combo = self.combo.or_else(|| older.combo.clone());
        self.brain_count = self.brain_count.or(older.brain_count);
        self
    }

    pub fn is_super(&self) -> bool {
        self.kind.as_deref().is_some_and(|kind| kind.eq_ignore_ascii_case("SUPER"))
            || self.selection.is_some() || self.combo.is_some()
    }

    pub fn is_python(&self) -> bool {
        self.language.as_deref().is_some_and(|language| language.eq_ignore_ascii_case("PYTHON"))
    }
}

impl Store {
    /// Selects by submission day before any application-level limits or portfolio scope filters.
    pub fn quarter_alphas(&self, today: i32) -> Result<Vec<QuarterAlpha>> {
        let (quarter, _) = quarter_of(today);
        let mut records: std::collections::BTreeMap<_, _> = self.cached_quarter_alphas(today)?
            .into_iter().map(|a| (a.id.clone(), a)).collect();
        if let Some(snapshot) = self.quarter_operator_sync()?.filter(|s| s.quarter == quarter) {
            for alpha in snapshot.evidence.into_iter().filter(|a| a.submitted_on <= today) {
                let id = alpha.id.clone();
                let alpha = match records.remove(&id) {
                    Some(cached) => alpha.with_fallback(&cached),
                    None => alpha,
                };
                records.insert(id, alpha);
            }
        }
        Ok(records.into_values().collect())
    }

    pub fn cached_quarter_alphas(&self, today: i32) -> Result<Vec<QuarterAlpha>> {
        let (_, start) = quarter_of(today);
        let end = crate::series::date_string(today.saturating_add(1));
        let conn = self.read();
        let mut stmt = conn.prepare("SELECT alpha_id, type, language, code, selection, combo,
             json_extract(raw_json, '$.regular.operatorCount'), json_extract(raw_json, '$.operatorCount'),
             substr(date_submitted, 1, 10)
             FROM alpha WHERE date_submitted >= ?1 AND date_submitted < ?2
             AND date(substr(date_submitted, 1, 10)) IS NOT NULL
             AND upper(COALESCE(status, '')) <> 'UNSUBMITTED' ORDER BY date_submitted, alpha_id")?;
        Ok(stmt.query_map(params![start, end], |row| {
            let count = |column| row.get::<_, u32>(column).ok()
                .or_else(|| row.get::<_, String>(column).ok()?.parse().ok());
            let brain_count = count(6).or_else(|| count(7));
            let date: String = row.get(8)?;
            Ok(QuarterAlpha { id: row.get(0)?, submitted_on: crate::series::day_number(&date).unwrap_or_default(), kind: row.get(1)?, language: row.get(2)?,
                code: row.get(3)?, selection: row.get(4)?, combo: row.get(5)?, brain_count })
        })?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn cached_submission_day(&self, id: &str) -> Result<Option<i32>> {
        let day: Option<String> = self.read().query_row(
            "SELECT substr(date_submitted, 1, 10) FROM alpha WHERE alpha_id = ?1",
            [id], |row| row.get(0),
        ).optional()?.flatten();
        Ok(day.as_deref().and_then(crate::series::day_number))
    }

    pub fn quarter_operator_sync(&self) -> Result<Option<QuarterOperatorSync>> {
        self.meta(QUARTER_OPERATORS_SYNC)?.map(|value| crate::from_json(&value)).transpose()
    }
}

/// One field in one scope, as the catalog lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldInScope {
    pub id: String,
    pub kind: String,
    pub dataset_id: Option<String>,
    pub description: Option<String>,
    pub coverage: Option<f64>,
    pub date_coverage: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
}

/// A dataset's name, category, subcategory, description and first sighting.
type DatasetHead = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
);
/// The (region, delay) pairs something was removed from.
type RegionDelays = BTreeSet<(String, u8)>;
/// An alpha with OS data: id, region, delay, universe, neutralization, code, IS and OS Sharpe.
type OsRow = (
    String,
    String,
    u8,
    Option<String>,
    Option<String>,
    Option<String>,
    f64,
    f64,
);
/// An alpha the watch checks: id, status, region, delay, scope label, code, in-sample Sharpe.
type WatchedAlpha = (String, Option<String>, String, u8, String, String, Option<f64>);

fn insert_change(
    tx: &rusqlite::Transaction<'_>,
    kind: &str,
    item: &str,
    dataset: Option<&str>,
    scope: &str,
    at: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO catalog_change (id, kind, item_id, dataset_id, scope_key, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![new_id(), kind, item, dataset, scope, at],
    )?;
    Ok(())
}

impl Store {
    /// Records what a scope's dataset listing changed, given the datasets it listed before. A
    /// dataset no longer listed is removed from the scope only when the listing was complete.
    pub fn note_dataset_listing(
        &self,
        scope: &ScopeKey,
        before: &[String],
        now_listed: &[String],
        complete: bool,
    ) -> Result<()> {
        if before.is_empty() {
            return Ok(());
        }
        let at = now_ms();
        let label = scope.label();
        let listed: BTreeSet<&String> = now_listed.iter().collect();
        let had: BTreeSet<&String> = before.iter().collect();
        self.tx(|tx| {
            for d in listed.difference(&had) {
                insert_change(tx, "dataset_added", d, Some(d), &label, at)?;
            }
            if complete {
                for d in had.difference(&listed) {
                    tx.execute(
                        "DELETE FROM dataset_availability
                         WHERE dataset_id = ?1 AND instrument_type = ?2 AND region = ?3 AND delay = ?4 AND universe = ?5",
                        params![d, scope.instrument_type, scope.region, scope.delay, scope.universe],
                    )?;
                    insert_change(tx, "dataset_removed", d, Some(d), &label, at)?;
                }
            }
            Ok(())
        })
    }

    /// After every page of a dataset's fields in a scope was fetched (starting at `started`):
    /// fields not listed this time are removed from the scope (and from universes that borrowed
    /// them), and fields new to a dataset fetched before are logged as added.
    pub fn note_field_listing(
        &self,
        scope: &ScopeKey,
        dataset_id: &str,
        started: i64,
    ) -> Result<(usize, usize)> {
        let label = scope.label();
        let at = now_ms();
        self.tx(|tx| {
            let gone: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT a.field_id FROM datafield_availability a JOIN datafield f ON f.id = a.field_id
                     WHERE f.dataset_id = ?1 AND a.instrument_type = ?2 AND a.region = ?3 AND a.delay = ?4
                       AND a.universe = ?5 AND a.inferred_from IS NULL AND a.fetched_at < ?6",
                )?;
                stmt.query_map(
                    params![dataset_id, scope.instrument_type, scope.region, scope.delay, scope.universe, started],
                    |r| r.get(0),
                )?
                .collect::<rusqlite::Result<_>>()?
            };
            for f in &gone {
                tx.execute(
                    "DELETE FROM datafield_availability
                     WHERE field_id = ?1 AND ((instrument_type = ?2 AND region = ?3 AND delay = ?4 AND universe = ?5)
                        OR inferred_from = ?6)",
                    params![f, scope.instrument_type, scope.region, scope.delay, scope.universe, label],
                )?;
                insert_change(tx, "field_removed", f, Some(dataset_id), &label, at)?;
            }
            let fetched_before: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM datafield WHERE dataset_id = ?1 AND first_seen < ?2)",
                params![dataset_id, started],
                |r| r.get(0),
            )?;
            let mut added = 0;
            if fetched_before {
                let new: Vec<String> = {
                    let mut stmt = tx.prepare(
                        "SELECT f.id FROM datafield f WHERE f.dataset_id = ?1 AND f.first_seen >= ?2
                           AND NOT EXISTS (SELECT 1 FROM catalog_change c WHERE c.kind = 'field_added' AND c.item_id = f.id)",
                    )?;
                    stmt.query_map(params![dataset_id, started], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?
                };
                for f in &new {
                    insert_change(tx, "field_added", f, Some(dataset_id), &label, at)?;
                }
                added = new.len();
            }
            Ok((added, gone.len()))
        })
    }

    /// A field as listed in a scope, or `None` when that scope does not list it.
    pub fn field_in_scope(&self, field: &str, scope: &ScopeKey) -> Result<Option<FieldInScope>> {
        Ok(self
            .read()
            .query_row(
                &format!(
                    "SELECT f.id, {}, f.dataset_id, f.description, a.coverage, a.date_coverage, a.user_count, a.alpha_count
                 FROM datafield f JOIN datafield_availability a ON a.field_id = f.id
                 WHERE f.id = ?1 AND a.instrument_type = ?2 AND a.region = ?3 AND a.delay = ?4 AND a.universe = ?5",
                    crate::catalog::KIND_IN_SCOPE
                ),
                params![field, scope.instrument_type, scope.region, scope.delay, scope.universe],
                |r| {
                    Ok(FieldInScope {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        dataset_id: r.get(2)?,
                        description: r.get(3)?,
                        coverage: r.get(4)?,
                        date_coverage: r.get(5)?,
                        user_count: r.get(6)?,
                        alpha_count: r.get(7)?,
                    })
                },
            )
            .optional()?)
    }

    /// Catalog changes since a time, newest first.
    pub fn catalog_changes(&self, since: i64, limit: u32) -> Result<Vec<CatalogChange>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, kind, item_id, dataset_id, scope_key, at FROM catalog_change
             WHERE at >= ?1 ORDER BY at DESC, kind, item_id LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![since, limit.clamp(1, 10_000)], |r| {
                Ok(CatalogChange {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    item_id: r.get(2)?,
                    dataset_id: r.get(3)?,
                    scope: r.get(4)?,
                    at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// For every field your alphas mention, how many alphas use it (regular alphas' code only).
    pub fn field_usage(&self) -> Result<HashMap<String, Usage>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT code, status FROM alpha WHERE code IS NOT NULL AND code <> ''")?;
        let rows: Vec<(String, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        drop(stmt);
        let known: BTreeSet<String> = {
            let mut s = conn.prepare("SELECT id FROM datafield")?;
            s.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let mut out: HashMap<String, Usage> = HashMap::new();
        for (code, status) in rows {
            let live = status.as_deref() == Some("ACTIVE");
            for id in code_identifiers(&code) {
                if known.contains(&id) {
                    let u = out.entry(id).or_default();
                    u.alphas += 1;
                    u.active += u32::from(live);
                }
            }
        }
        Ok(out)
    }

    /// Every dataset with its reach, crowding and your use of it.
    pub fn datasets_overview(&self) -> Result<Vec<DatasetCard>> {
        let week = now_ms() - 7 * DAY_MS;
        let conn = self.read();
        // Your alphas per dataset: an alpha counts once however many of its fields it uses.
        let by_dataset: HashMap<String, u32> = {
            let mut stmt = conn.prepare("SELECT code FROM alpha WHERE code IS NOT NULL AND code <> ''")?;
            let codes: Vec<String> = stmt
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let mut field_ds =
                conn.prepare("SELECT id, dataset_id FROM datafield WHERE dataset_id IS NOT NULL")?;
            let map: HashMap<String, String> = field_ds
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut out: HashMap<String, u32> = HashMap::new();
            for code in codes {
                let ds: BTreeSet<&String> = code_identifiers(&code)
                    .iter()
                    .filter_map(|i| map.get(i))
                    .collect();
                for d in ds {
                    *out.entry(d.clone()).or_default() += 1;
                }
            }
            out
        };
        let mut stmt = conn.prepare(
            "SELECT d.id, d.name, d.category, d.subcategory,
                    COUNT(DISTINCT a.instrument_type || a.region || a.delay || a.universe),
                    GROUP_CONCAT(DISTINCT a.region),
                    MAX(a.coverage), MAX(a.value_score), MAX(a.user_count), MAX(a.alpha_count),
                    MAX(a.pyramid_multiplier),
                    (SELECT COUNT(*) FROM datafield f WHERE f.dataset_id = d.id),
                    (SELECT COUNT(*) FROM datafield f WHERE f.dataset_id = d.id AND f.first_seen >= ?1
                        AND EXISTS (SELECT 1 FROM catalog_change c WHERE c.kind = 'field_added' AND c.item_id = f.id)),
                    GROUP_CONCAT(DISTINCT CASE WHEN a.underutilized = 1 THEN a.region END)
             FROM dataset d LEFT JOIN dataset_availability a ON a.dataset_id = d.id
             GROUP BY d.id ORDER BY d.category, d.id",
        )?;
        let rows = stmt
            .query_map([week], |r| {
                let regions: Option<String> = r.get(5)?;
                Ok(DatasetCard {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    category: r.get(2)?,
                    subcategory: r.get(3)?,
                    scopes: r.get(4)?,
                    regions: regions
                        .map(|s| {
                            let mut v: Vec<String> = s.split(',').map(String::from).collect();
                            v.sort();
                            v.dedup();
                            v
                        })
                        .unwrap_or_default(),
                    best_coverage: r.get(6)?,
                    value_score: r.get(7)?,
                    user_count: r.get(8)?,
                    alpha_count: r.get(9)?,
                    pyramid_multiplier: r.get(10)?,
                    fields: r.get(11)?,
                    new_fields: r.get(12)?,
                    underutilized_regions: r.get::<_, Option<String>>(13)?
                        .map(|regions| regions.split(',').map(str::to_owned).collect())
                        .unwrap_or_default(),
                    used_by_me: 0,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|mut c| {
                c.used_by_me = by_dataset.get(&c.id).copied().unwrap_or(0);
                c
            })
            .collect())
    }

    /// Everything known about one dataset, with its fields grouped into families and the pyramids it
    /// would add for you.
    pub fn dataset_page(&self, id: &str) -> Result<DatasetPage> {
        let usage = self.field_usage()?;
        let conn = self.read();
        let head: Option<DatasetHead> = conn
            .query_row(
                "SELECT name, category, subcategory, description, first_seen FROM dataset WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let (name, category, subcategory, description, first_seen) =
            head.ok_or_else(|| StoreError::NotFound(format!("dataset {id}")))?;
        let scopes: Vec<DatasetScope> = {
            let mut stmt = conn.prepare(
                "SELECT a.instrument_type, a.region, a.delay, a.universe, a.coverage, a.value_score, a.user_count,
                        a.alpha_count, a.field_count, a.pyramid_multiplier, a.themes_json, a.fetched_at,
                        (SELECT COUNT(*) FROM datafield_availability x JOIN datafield f ON f.id = x.field_id
                          WHERE f.dataset_id = a.dataset_id AND x.instrument_type = a.instrument_type
                            AND x.region = a.region AND x.delay = a.delay AND x.universe = a.universe)
                 FROM dataset_availability a WHERE a.dataset_id = ?1
                 ORDER BY a.region, a.delay DESC, a.universe",
            )?;
            stmt.query_map([id], |r| {
                let it: String = r.get(0)?;
                let region: String = r.get(1)?;
                let delay: u8 = r.get(2)?;
                let universe: String = r.get(3)?;
                let themes: Option<String> = r.get(10)?;
                Ok(DatasetScope {
                    scope: ScopeKey::new(&it, &region, delay, &universe).label(),
                    region,
                    delay,
                    universe,
                    coverage: r.get(4)?,
                    value_score: r.get(5)?,
                    user_count: r.get(6)?,
                    alpha_count: r.get(7)?,
                    field_count: r.get(8)?,
                    pyramid_multiplier: r.get(9)?,
                    themes: themes
                        .and_then(|t| serde_json::from_str(&t).ok())
                        .unwrap_or_default(),
                    fetched_at: r.get(11)?,
                    fields_fetched: r.get(12)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        let mut fields: Vec<DatasetField> = {
            let mut stmt = conn.prepare(&format!(
                "SELECT f.id, {}, f.description, f.first_seen, MAX(a.user_count), MAX(a.alpha_count)
                 FROM datafield f LEFT JOIN datafield_availability a ON a.field_id = f.id
                 WHERE f.dataset_id = ?1 GROUP BY f.id ORDER BY f.id LIMIT 5000",
                crate::catalog::KIND_ANY_SCOPE
            ))?;
            stmt.query_map([id], |r| {
                let fid: String = r.get(0)?;
                Ok(DatasetField {
                    family: family_stem(&fid),
                    usage: usage.get(&fid).copied().unwrap_or_default(),
                    id: fid,
                    kind: r.get(1)?,
                    description: r.get(2)?,
                    first_seen: r.get(3)?,
                    user_count: r.get(4)?,
                    alpha_count: r.get(5)?,
                    coverage: BTreeMap::new(),
                    underutilized_scopes: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        {
            let mut stmt = conn.prepare(
                "SELECT a.field_id, a.instrument_type, a.region, a.delay, a.universe, a.coverage, a.underutilized
                 FROM datafield_availability a JOIN datafield f ON f.id = a.field_id
                 WHERE f.dataset_id = ?1 AND (a.coverage IS NOT NULL OR a.underutilized = 1)",
            )?;
            let rows = stmt
                .query_map([id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                        r.get::<_, u8>(3)?, r.get::<_, String>(4)?, r.get::<_, Option<f64>>(5)?,
                        r.get::<_, Option<bool>>(6)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let index: HashMap<String, usize> = fields
                .iter()
                .enumerate()
                .map(|(i, f)| (f.id.clone(), i))
                .collect();
            for (fid, it, region, delay, universe, cov, underutilized) in rows {
                if let Some(&i) = index.get(&fid) {
                    let label = ScopeKey::new(&it, &region, delay, &universe).label();
                    if underutilized == Some(true) {
                        fields[i].underutilized_scopes.push(label.clone());
                    }
                    if let Some(cov) = cov {
                        fields[i].coverage.insert(label, cov);
                    }
                }
            }
        }
        let ids: Vec<String> = fields.iter().map(|f| f.id.clone()).collect();
        let families = field_families(&ids);
        let used_by_me = {
            let mut stmt =
                conn.prepare("SELECT code, status FROM alpha WHERE code IS NOT NULL AND code <> ''")?;
            let rows: Vec<(String, Option<String>)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let set: BTreeSet<&String> = ids.iter().collect();
            let mut u = Usage::default();
            for (code, status) in rows {
                if code_identifiers(&code).iter().any(|i| set.contains(i)) {
                    u.alphas += 1;
                    u.active += u32::from(status.as_deref() == Some("ACTIVE"));
                }
            }
            u
        };
        let pyramids = match &category {
            Some(cat) => {
                let live = self.live_pyramids_locked(&conn)?;
                let mut seen = BTreeSet::new();
                scopes
                    .iter()
                    .filter(|s| seen.insert((s.region.clone(), s.delay)))
                    .map(|s| Pyramid {
                        region: s.region.clone(),
                        delay: s.delay,
                        category: cat.clone(),
                        live: live
                            .get(&(s.region.clone(), s.delay, cat.clone()))
                            .copied()
                            .unwrap_or(0),
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        let changes: Vec<CatalogChange> = {
            let mut stmt = conn.prepare(
                "SELECT id, kind, item_id, dataset_id, scope_key, at FROM catalog_change
                 WHERE dataset_id = ?1 ORDER BY at DESC LIMIT 200",
            )?;
            stmt.query_map([id], |r| {
                Ok(CatalogChange {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    item_id: r.get(2)?,
                    dataset_id: r.get(3)?,
                    scope: r.get(4)?,
                    at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        Ok(DatasetPage {
            id: id.into(),
            name,
            category,
            subcategory,
            description,
            first_seen,
            scopes,
            fields,
            families,
            pyramids,
            changes,
            used_by_me,
        })
    }

    /// Your live alphas per (region, delay, data category), from the fields their code uses.
    fn live_pyramids_locked(
        &self,
        conn: &rusqlite::Connection,
    ) -> Result<HashMap<(String, u8, String), u32>> {
        let mut stmt = conn.prepare(
            "SELECT code, region, delay FROM alpha WHERE status = 'ACTIVE' AND code IS NOT NULL AND code <> ''
               AND region IS NOT NULL AND delay IS NOT NULL",
        )?;
        let rows: Vec<(String, String, u8)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut cat = conn.prepare(
            "SELECT f.id, d.category FROM datafield f JOIN dataset d ON d.id = f.dataset_id WHERE d.category IS NOT NULL",
        )?;
        let category: HashMap<String, String> = cat
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut out: HashMap<(String, u8, String), u32> = HashMap::new();
        for (code, region, delay) in rows {
            let cats: BTreeSet<&String> = code_identifiers(&code)
                .iter()
                .filter_map(|i| category.get(i))
                .collect();
            for c in cats {
                *out.entry((region.clone(), delay, c.clone())).or_default() += 1;
            }
        }
        Ok(out)
    }

    /// The exact field intersection of two scopes, per dataset, and your alphas that could move.
    pub fn transfer_study(&self, from: &ScopeKey, to: &ScopeKey) -> Result<TransferStudy> {
        let conn = self.read();
        let fields = |s: &ScopeKey| -> Result<BTreeMap<String, Option<String>>> {
            let mut stmt = conn.prepare(
                "SELECT f.id, f.dataset_id FROM datafield f JOIN datafield_availability a ON a.field_id = f.id
                 WHERE a.instrument_type = ?1 AND a.region = ?2 AND a.delay = ?3 AND a.universe = ?4",
            )?;
            let rows = stmt
                .query_map(params![s.instrument_type, s.region, s.delay, s.universe], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        };
        let a = fields(from)?;
        let b = fields(to)?;
        let mut per: BTreeMap<String, TransferDataset> = BTreeMap::new();
        let entry = |per: &mut BTreeMap<String, TransferDataset>, d: &Option<String>| -> String {
            let k = d.clone().unwrap_or_else(|| "?".into());
            per.entry(k.clone()).or_insert_with(|| TransferDataset {
                dataset_id: k.clone(),
                both: 0,
                only_from: 0,
                only_to: 0,
                shared: Vec::new(),
            });
            k
        };
        for (id, d) in &a {
            let k = entry(&mut per, d);
            let t = per.get_mut(&k).unwrap_or_else(|| unreachable!());
            if b.contains_key(id) {
                t.both += 1;
                if t.shared.len() < 50 {
                    t.shared.push(id.clone());
                }
            } else {
                t.only_from += 1;
            }
        }
        for (id, d) in &b {
            if !a.contains_key(id) {
                let k = entry(&mut per, d);
                if let Some(t) = per.get_mut(&k) {
                    t.only_to += 1;
                }
            }
        }
        let mut datasets: Vec<TransferDataset> = per.into_values().collect();
        datasets.sort_by(|x, y| y.both.cmp(&x.both).then(x.dataset_id.cmp(&y.dataset_id)));
        let portable_alphas = {
            let mut stmt = conn.prepare(
                "SELECT alpha_id, code FROM alpha WHERE code IS NOT NULL AND code <> ''
                   AND region = ?1 AND delay = ?2 AND COALESCE(universe, ?3) = ?3",
            )?;
            let rows: Vec<(String, String)> = stmt
                .query_map(params![from.region, from.delay, from.universe], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            rows.into_iter()
                .filter(|(_, code)| {
                    let ids: Vec<String> = code_identifiers(code)
                        .into_iter()
                        .filter(|i| a.contains_key(i))
                        .collect();
                    !ids.is_empty() && ids.iter().all(|i| b.contains_key(i))
                })
                .map(|(id, _)| id)
                .collect()
        };
        Ok(TransferStudy {
            from: from.label(),
            to: to.label(),
            both: datasets.iter().map(|d| d.both).sum(),
            only_from: datasets.iter().map(|d| d.only_from).sum(),
            only_to: datasets.iter().map(|d| d.only_to).sum(),
            datasets,
            portable_alphas,
        })
    }

    /// Your alphas for the pool map, with the data categories their code uses.
    pub fn pool_rows(
        &self,
        submitted_only: bool,
        region: Option<&str>,
        delay: Option<u8>,
    ) -> Result<Vec<PoolRow>> {
        let conn = self.read();
        let category: HashMap<String, String> = {
            let mut cat = conn.prepare(
                "SELECT f.id, d.category FROM datafield f JOIN dataset d ON d.id = f.dataset_id WHERE d.category IS NOT NULL",
            )?;
            cat.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut stmt = conn.prepare(
            "SELECT a.alpha_id, a.region, a.delay, a.universe, a.status, m.sharpe, m.turnover, a.code,
                    a.date_submitted, a.os_start_date
             FROM alpha a LEFT JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
             WHERE a.region IS NOT NULL AND a.delay IS NOT NULL
               AND (?1 = 0 OR a.status = 'ACTIVE')
               AND (?2 IS NULL OR a.region = ?2) AND (?3 IS NULL OR a.delay = ?3)
             ORDER BY m.sharpe DESC NULLS LAST, a.alpha_id",
        )?;
        let rows = stmt
            .query_map(params![i64::from(submitted_only), region, delay], |r| {
                let code: Option<String> = r.get(7)?;
                Ok((
                    PoolRow {
                        alpha_id: r.get(0)?,
                        region: r.get(1)?,
                        delay: r.get(2)?,
                        universe: r.get(3)?,
                        status: r.get(4)?,
                        sharpe: r.get(5)?,
                        turnover: r.get(6)?,
                        categories: Vec::new(),
                        date_submitted: r.get(8)?,
                        os_start: r.get(9)?,
                    },
                    code,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|(mut row, code)| {
                let cats: BTreeSet<String> = code
                    .map(|c| {
                        code_identifiers(&c)
                            .iter()
                            .filter_map(|i| category.get(i).cloned())
                            .collect()
                    })
                    .unwrap_or_default();
                row.categories = cats.into_iter().collect();
                row
            })
            .collect())
    }

    /// Pyramids (region × delay × data category): BRAIN's own list with its count of your alphas
    /// this quarter and its multiplier when fetched, with your live alphas in each. Before BRAIN's
    /// figures are fetched, the quarter is counted from your fetched alphas and the pyramids are the
    /// fetched catalog's.
    pub fn pyramid_grid(&self, today: i32) -> Result<PyramidGrid> {
        let (quarter, start) = quarter_of(today);
        let rows = self.pool_rows(false, None, None)?;
        let account = self.account_activity()?;
        let counts = account
            .as_ref()
            .filter(|a| a.quarter == quarter)
            .and_then(|a| a.pyramids.as_ref());
        let multipliers = account.as_ref().and_then(|a| a.multipliers.as_ref());
        let listed = counts.is_some() || multipliers.is_some();
        let mut cells: BTreeMap<(String, u8, String), PyramidCell> = BTreeMap::new();
        let mut labels = BTreeMap::new();
        let blank = |region: &str, delay: u8, category: &str, offered: bool| PyramidCell {
            region: region.to_string(),
            delay,
            category: category.to_string(),
            live: 0,
            this_quarter: 0,
            offered,
            multiplier: None,
        };
        if listed {
            for m in multipliers.into_iter().flatten() {
                let k = &m.key;
                if let Some(n) = &k.category_name {
                    labels.insert(k.category.clone(), n.clone());
                }
                cells
                    .entry((k.region.clone(), k.delay, k.category.clone()))
                    .or_insert_with(|| blank(&k.region, k.delay, &k.category, true))
                    .multiplier = Some(m.multiplier);
            }
            for p in counts.into_iter().flatten() {
                let k = &p.key;
                if let Some(n) = &k.category_name {
                    labels.insert(k.category.clone(), n.clone());
                }
                cells
                    .entry((k.region.clone(), k.delay, k.category.clone()))
                    .or_insert_with(|| blank(&k.region, k.delay, &k.category, true))
                    .this_quarter = p.alphas;
            }
        } else {
            let conn = self.read();
            let mut stmt = conn.prepare(
                "SELECT DISTINCT a.region, a.delay, d.category FROM dataset_availability a
                 JOIN dataset d ON d.id = a.dataset_id WHERE d.category IS NOT NULL",
            )?;
            for row in stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, u8>(1)?, r.get::<_, String>(2)?))
            })? {
                let (region, delay, category) = row?;
                cells.insert(
                    (region.clone(), delay, category.clone()),
                    blank(&region, delay, &category, true),
                );
            }
        }
        for r in &rows {
            let live = r.status.as_deref() == Some("ACTIVE");
            // Decommissioned alphas are not live, and not counted this quarter either.
            let decommissioned = r.status.as_deref() == Some("DECOMMISSIONED");
            let recent = counts.is_none()
                && !decommissioned
                && r.date_submitted.as_deref().is_some_and(|d| d >= start.as_str());
            if !live && !recent {
                continue;
            }
            for c in &r.categories {
                let cell = cells
                    .entry((r.region.clone(), r.delay, c.clone()))
                    .or_insert_with(|| blank(&r.region, r.delay, c, false));
                cell.live += u32::from(live);
                cell.this_quarter += u32::from(recent);
            }
        }
        let mut row_keys: Vec<(String, u8)> = cells.keys().map(|(r, d, _)| (r.clone(), *d)).collect();
        row_keys.dedup();
        let categories: Vec<String> = cells
            .keys()
            .map(|(_, _, c)| c.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(PyramidGrid {
            quarter,
            rows: row_keys,
            categories,
            labels,
            cells: cells.into_values().collect(),
            source: if counts.is_some() { "brain" } else { "alphas" }.into(),
            fetched_at: account.map(|a| a.fetched_at),
        })
    }

    /// Keeps today's Genius figures (one snapshot a day; a later one the same day replaces it).
    pub fn snapshot_genius(&self, today: i32, stats: &GeniusStats) -> Result<()> {
        let day = crate::series::date_string(today);
        let json = serde_json::to_string(stats).map_err(|e| StoreError::Invalid(e.to_string()))?;
        self.conn().execute(
            "INSERT INTO genius_snapshot (day, stats_json, taken_at) VALUES (?1, ?2, ?3)
             ON CONFLICT (day) DO UPDATE SET stats_json = excluded.stats_json, taken_at = excluded.taken_at",
            params![day, json, now_ms()],
        )?;
        Ok(())
    }

    /// Kept Genius snapshots, newest first: `(day, figures)`.
    pub fn genius_snapshots(&self, limit: u32) -> Result<Vec<(String, Value)>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT day, stats_json FROM genius_snapshot ORDER BY day DESC LIMIT ?1")?;
        let rows = stmt
            .query_map([limit.max(1)], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .map(|(d, j)| (d, serde_json::from_str(&j).unwrap_or(Value::Null)))
            .collect())
    }

    /// The Genius figures this quarter: BRAIN's own where fetched (submissions, pyramids, the
    /// simulation streak), the rest counted from the alphas fetched from BRAIN.
    pub fn genius_stats(&self, today: i32) -> Result<GeniusStats> {
        let (quarter, start) = quarter_of(today);
        let end = crate::series::date_string(today.saturating_add(1));
        let rows = self.pool_rows(false, None, None)?;
        let account = self.account_activity()?;
        let conn = self.read();
        // Data fields (to list the distinct ones) and the group fields BRAIN does not count.
        let known: BTreeSet<String> = {
            let mut s = conn.prepare("SELECT id FROM datafield WHERE upper(type) <> 'GROUP'")?;
            s.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        let groups = {
            let mut s = conn.prepare("SELECT DISTINCT id FROM datafield WHERE upper(type) = 'GROUP'")?;
            let mut c = pw_fx::MemoryCatalog::default();
            for id in s.query_map([], |r| r.get::<_, String>(0))? {
                c.add_field(pw_fx::FieldInfo {
                    id: id?,
                    kind: pw_fx::FieldKind::Group,
                    dataset: None,
                    category: None,
                });
            }
            c
        };
        drop(conn);
        let recent = self.quarter_alphas(today)?;
        let ids: BTreeSet<_> = recent.iter().map(|alpha| alpha.id.as_str()).collect();
        let mut all_ops = BTreeSet::new();
        let mut all_fields = BTreeSet::new();
        let (mut operators_sum, mut fields_sum) = (0.0, 0.0);
        let (mut operators_over, mut counted, mut from_brain, mut regular_submissions) = (0, 0, 0, 0);
        let mut pyramids = BTreeSet::new();
        for r in rows.iter().filter(|r| ids.contains(r.alpha_id.as_str())) {
            for c in &r.categories {
                pyramids.insert((r.region.clone(), r.delay, c.clone()));
            }
        }
        for alpha in recent.iter().filter(|a| !a.is_super()) {
            regular_submissions += 1;
            let local = if alpha.is_python() { None } else { alpha.code.as_deref().and_then(|code| genius_counts(code, &groups).map(|counts| (code, counts))) };
            if let Some((code, (_, fields))) = local {
                counted += 1;
                fields_sum += fields as f64;
                let (ops, fields) = operators_and_fields(code, &known);
                all_ops.extend(
                    ops.into_iter()
                        .filter(|o| !pw_fx::catalog::UNCOUNTED_OPERATORS.contains(&o.as_str())),
                );
                all_fields.extend(fields);
            }
            if let Some(n) = alpha.brain_count {
                from_brain += 1;
                operators_over += 1;
                operators_sum += f64::from(n);
            } else if let Some((_, (ops, _))) = local {
                operators_over += 1;
                operators_sum += ops as f64;
            }
        }
        let this_quarter = account.as_ref().filter(|a| a.quarter == quarter);
        // Submissions this quarter from BRAIN's daily records.
        let submitted = this_quarter
            .and_then(|a| a.submissions.as_ref())
            .filter(|s| s.is_daily())
            .map(|s| {
                s.days
                    .iter()
                    .filter(|(d, _)| d.as_str() >= start.as_str() && d.as_str() < end.as_str())
                    .map(|(_, n)| *n)
                    .sum::<u32>()
            });
        let brain_pyramids = this_quarter
            .and_then(|a| a.pyramids.as_ref())
            .map(|p| p.iter().filter(|p| p.alphas > 0).count() as u32);
        let sims = account
            .as_ref()
            .and_then(|a| a.simulations.as_ref())
            .filter(|s| s.is_daily());
        let streak = sims.map(|s| {
            crate::account::streak(
                &s.days,
                today,
                account
                    .as_ref()
                    .and_then(|a| a.simulations_since.as_deref())
                    .and_then(crate::series::day_number),
            )
        });
        let today_label = crate::series::date_string(today);
        Ok(GeniusStats {
            quarter,
            signals: submitted.unwrap_or(recent.len() as u32),
            signals_from_brain: submitted.is_some(),
            pyramids: brain_pyramids.unwrap_or(pyramids.len() as u32),
            pyramids_from_brain: brain_pyramids.is_some(),
            avg_operators: (operators_over > 0).then(|| operators_sum / operators_over as f64),
            avg_fields: (counted > 0).then(|| fields_sum / f64::from(counted)),
            operators_sum: (operators_over > 0).then_some(operators_sum),
            operators_over,
            fields_sum: (counted > 0).then_some(fields_sum),
            counted,
            operators_from_brain: from_brain,
            regular_submissions,
            total_operators: all_ops.len() as u32,
            total_fields: all_fields.len() as u32,
            streak: streak.map(|s| s.current),
            streak_at_least: streak.is_some_and(|s| s.at_least),
            longest_streak: streak.map(|s| s.longest),
            simulations_today: sims.map(|s| {
                s.days
                    .iter()
                    .find(|(d, _)| *d == today_label)
                    .map_or(0, |(_, n)| *n)
            }),
            genius_level: account.as_ref().and_then(|a| a.genius_level.clone()),
            live: rows
                .iter()
                .filter(|r| r.status.as_deref() == Some("ACTIVE"))
                .count() as u32,
            fetched_at: account.map(|a| a.fetched_at),
        })
    }

    /// Your alphas with both in-sample and out-of-sample Sharpe, with the data categories they use.
    pub fn os_history(&self) -> Result<Vec<OsRecord>> {
        let conn = self.read();
        let category: HashMap<String, String> = {
            let mut cat = conn.prepare(
                "SELECT f.id, d.category FROM datafield f JOIN dataset d ON d.id = f.dataset_id WHERE d.category IS NOT NULL",
            )?;
            cat.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut stmt = conn.prepare(
            "SELECT a.alpha_id, a.region, a.delay, a.universe, a.neutralization, a.code, i.sharpe, o.sharpe
             FROM alpha a
             JOIN alpha_metric i ON i.alpha_id = a.alpha_id AND i.period = 'is'
             JOIN alpha_metric o ON o.alpha_id = a.alpha_id AND o.period = 'os'
             WHERE a.region IS NOT NULL AND a.delay IS NOT NULL AND i.sharpe IS NOT NULL AND o.sharpe IS NOT NULL",
        )?;
        let rows: Vec<OsRow> = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows
            .into_iter()
            .map(
                |(alpha_id, region, delay, universe, neutralization, code, is_sharpe, os_sharpe)| {
                    let cats: BTreeSet<String> = code
                        .map(|c| {
                            code_identifiers(&c)
                                .iter()
                                .filter_map(|i| category.get(i).cloned())
                                .collect()
                        })
                        .unwrap_or_default();
                    OsRecord {
                        alpha_id,
                        region,
                        delay,
                        universe,
                        neutralization,
                        categories: cats.into_iter().collect(),
                        is_sharpe,
                        os_sharpe,
                    }
                },
            )
            .collect())
    }

    /// Your alphas whose code uses a field BRAIN no longer lists in the alpha's region and delay
    /// (or whose dataset it no longer lists there), live ones first.
    pub fn decommission_watch(&self) -> Result<DecommissionWatch> {
        let conn = self.read();
        // Field → (dataset, scopes it was removed from), and dataset → scopes it was removed from.
        let mut removed_field: HashMap<String, (Option<String>, RegionDelays)> = HashMap::new();
        let mut removed_dataset: HashMap<String, RegionDelays> = HashMap::new();
        let removals: u32;
        {
            let mut stmt = conn.prepare(
                "SELECT kind, item_id, dataset_id, scope_key FROM catalog_change
                 WHERE kind IN ('field_removed', 'dataset_removed')",
            )?;
            let rows: Vec<(String, String, Option<String>, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<_>>()?;
            removals = rows.len() as u32;
            for (kind, item, dataset, scope) in rows {
                let mut parts = scope.split('·');
                let (_, region, delay) = (parts.next(), parts.next(), parts.next());
                let (Some(region), Some(delay)) = (region, delay.and_then(|d| d.parse::<u8>().ok())) else {
                    continue;
                };
                if kind == "field_removed" {
                    removed_field
                        .entry(item)
                        .or_insert_with(|| (dataset.clone(), BTreeSet::new()))
                        .1
                        .insert((region.to_string(), delay));
                } else {
                    removed_dataset
                        .entry(item)
                        .or_default()
                        .insert((region.to_string(), delay));
                }
            }
        }
        let field_dataset: HashMap<String, String> = {
            let mut stmt =
                conn.prepare("SELECT id, dataset_id FROM datafield WHERE dataset_id IS NOT NULL")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        // Still listed somewhere in the same region and delay: not at risk there.
        let listed_in = |field: &str, region: &str, delay: u8| -> Result<bool> {
            Ok(conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM datafield_availability WHERE field_id = ?1 AND region = ?2 AND delay = ?3)",
                params![field, region, delay],
                |r| r.get(0),
            )?)
        };
        let decommissioned: u32 = conn.query_row(
            "SELECT COUNT(*) FROM alpha WHERE status = 'DECOMMISSIONED'",
            [],
            |r| r.get(0),
        )?;
        let alphas: Vec<WatchedAlpha> = {
            let mut stmt = conn.prepare(
                "SELECT a.alpha_id, a.status, a.region, a.delay, COALESCE(a.instrument_type, 'EQUITY') || '·' || a.region
                        || '·' || a.delay || '·' || COALESCE(a.universe, '?'), a.code, m.sharpe
                 FROM alpha a LEFT JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
                 WHERE a.code IS NOT NULL AND a.code <> '' AND a.region IS NOT NULL AND a.delay IS NOT NULL
                   AND COALESCE(a.status, '') <> 'DECOMMISSIONED'",
            )?;
            stmt.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        let mut at_risk = Vec::new();
        for (alpha_id, status, region, delay, scope, code, sharpe) in alphas {
            let mut fields = BTreeSet::new();
            let mut datasets = BTreeSet::new();
            for id in code_identifiers(&code) {
                let field_gone = removed_field
                    .get(&id)
                    .is_some_and(|(_, s)| s.contains(&(region.clone(), delay)));
                let ds = field_dataset
                    .get(&id)
                    .cloned()
                    .or_else(|| removed_field.get(&id).and_then(|(d, _)| d.clone()));
                let dataset_gone = ds
                    .as_ref()
                    .and_then(|d| removed_dataset.get(d))
                    .is_some_and(|s| s.contains(&(region.clone(), delay)));
                if (field_gone || dataset_gone) && !listed_in(&id, &region, delay)? {
                    fields.insert(id.clone());
                    if let Some(d) = ds {
                        datasets.insert(d);
                    }
                }
            }
            if !fields.is_empty() {
                at_risk.push(AlphaAtRisk {
                    alpha_id,
                    status,
                    scope,
                    code,
                    fields: fields.into_iter().collect(),
                    datasets: datasets.into_iter().collect(),
                    sharpe,
                });
            }
        }
        at_risk.sort_by(|a, b| {
            (b.status.as_deref() == Some("ACTIVE"))
                .cmp(&(a.status.as_deref() == Some("ACTIVE")))
                .then(a.alpha_id.cmp(&b.alpha_id))
        });
        Ok(DecommissionWatch {
            at_risk,
            decommissioned,
            removals,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genius_counts_operators_and_fields_like_brain() {
        let mut groups = pw_fx::MemoryCatalog::default();
        groups.add_field(pw_fx::FieldInfo {
            id: "pv13_sector_group".into(),
            kind: pw_fx::FieldKind::Group,
            dataset: None,
            category: None,
        });
        // Every use counts, infix too; backfill does not; group fields are not data fields.
        assert_eq!(
            genius_counts("rank(ts_backfill(close, 5)) - rank(close)", &groups),
            Some((3, 1))
        );
        assert_eq!(
            genius_counts(
                "group_neutralize(ts_rank(assets / sales, 20), pv13_sector_group)",
                &groups
            ),
            Some((3, 2))
        );
        assert_eq!(
            genius_counts("group_rank(close, industry)", &groups),
            Some((1, 1))
        );
        assert_eq!(genius_counts("rank(", &groups), None);
    }

    #[test]
    fn quarterly_ops_average_prefers_brain_per_alpha_and_keeps_local_fallbacks() {
        let store = Store::open_in_memory().unwrap();
        let today = crate::series::day_number("2026-12-17").unwrap();
        for value in [
            serde_json::json!({"id":"remote", "dateSubmitted":"2026-10-01", "regular":{"operatorCount":"6"}}),
            serde_json::json!({"id":"remote", "dateSubmitted":"2026-10-01"}),
            serde_json::json!({"id":"local", "dateCreated":"2020-10-01", "dateSubmitted":"2026-12-17", "regular":{"code":"signal = rank(close) + rank(open);"}}),
            serde_json::json!({"id":"no-evidence", "dateSubmitted":"2026-12-17"}),
            serde_json::json!({"id":"prior", "dateSubmitted":"2026-09-30", "regular":{"operatorCount":50}}),
            serde_json::json!({"id":"future", "dateSubmitted":"2026-12-18", "regular":{"operatorCount":50}}),
            serde_json::json!({"id":"super", "type":"SUPER", "dateSubmitted":"2026-12-17", "operatorCount":50}),
        ] {
            store.upsert_alpha(&serde_json::from_value(value).unwrap(), None).unwrap();
        }
        let stats = store.genius_stats(today).unwrap();
        assert_eq!(stats.regular_submissions, 3);
        assert_eq!((stats.operators_from_brain, stats.operators_over), (1, 2));
        assert_eq!(stats.avg_operators, Some(4.5));
    }

    #[test]
    fn families_group_names_that_differ_in_numbers() {
        let ids: Vec<String> = [
            "implied_volatility_call_30",
            "implied_volatility_call_120",
            "implied_volatility_put_30",
            "close",
            "implied_volatility_call_360",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let f = field_families(&ids);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].stem, "implied_volatility_call_#");
        assert_eq!(
            f[0].members,
            [
                "implied_volatility_call_120",
                "implied_volatility_call_30",
                "implied_volatility_call_360"
            ]
        );
        assert_eq!(family_stem("fnd6_newa2v1300_rdipa"), "fnd#_newa#v#_rdipa");
    }

    #[test]
    fn identifiers_skip_numbers_and_comments() {
        let ids = code_identifiers("/* uses close */ rank(ts_mean(returns, 21)) # volume\n+ x_2");
        assert_eq!(
            ids.into_iter().collect::<Vec<_>>(),
            ["rank", "returns", "ts_mean", "x_2"]
        );
    }
}
