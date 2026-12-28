//! The BRAIN catalog: operators, datasets, data fields and simulation options.
//!
//! Concepts (a dataset, a field) are stored once; per-scope metrics (coverage, user and alpha counts)
//! are stored per instrument·region·delay·universe, so cross-region questions are joins.

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ledger::fts_query;
use crate::{Result, Store, StoreError, from_json, new_id, now_ms, to_json};

/// Instrument·region·delay·universe.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeKey {
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universe: String,
}

impl ScopeKey {
    pub fn new(instrument_type: &str, region: &str, delay: u8, universe: &str) -> Self {
        Self {
            instrument_type: instrument_type.to_ascii_uppercase(),
            region: region.to_ascii_uppercase(),
            delay,
            universe: universe.to_ascii_uppercase(),
        }
    }

    /// `EQUITY·USA·1·TOP3000`
    pub fn label(&self) -> String {
        format!(
            "{}·{}·{}·{}",
            self.instrument_type, self.region, self.delay, self.universe
        )
    }
}

impl From<&pw_brain::CatalogScope> for ScopeKey {
    fn from(s: &pw_brain::CatalogScope) -> Self {
        Self::new(&s.instrument_type, &s.region, s.delay, &s.universe)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorRow {
    pub name: String,
    pub scopes: Vec<String>,
    pub category: Option<String>,
    pub definition: Option<String>,
    pub description: Option<String>,
    pub level: Option<String>,
    /// BRAIN lists it.
    pub available: bool,
    /// Whether this account uses it: `open` (BRAIN lists it for this account), `confirmed` (and an
    /// alpha of yours or a simulation that worked uses it), `on` (you turned it on), `denied`
    /// (BRAIN refused it here), `off` (you turned it off), `gone` (BRAIN no longer lists it for this
    /// account). Only the first three are used: what BRAIN's operator list sends is what this
    /// account has.
    #[serde(default)]
    pub access: String,
    /// Why: BRAIN's words when it refused it, or what confirmed it.
    #[serde(default)]
    pub access_note: Option<String>,
}

impl OperatorRow {
    /// Pitwall writes and checks expressions with it.
    pub fn usable(&self) -> bool {
        matches!(self.access.as_str(), "open" | "confirmed" | "on")
    }

    /// Parses one entry of `GET /operators`.
    pub fn from_brain(v: &Value) -> Option<Self> {
        let scopes = match v.get("scope") {
            Some(Value::Array(a)) => a.iter().filter_map(|s| s.as_str().map(str::to_string)).collect(),
            Some(Value::String(s)) => vec![s.clone()],
            _ => Vec::new(),
        };
        Some(Self {
            name: v.get("name")?.as_str()?.to_string(),
            scopes,
            category: text(v, "category"),
            definition: text(v, "definition"),
            description: text(v, "description"),
            level: text(v, "level"),
            available: true,
            access: String::new(),
            access_note: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetRow {
    pub id: String,
    pub name: Option<String>,
    pub category: Option<String>,
    pub subcategory: Option<String>,
    pub description: Option<String>,
    pub coverage: Option<f64>,
    pub value_score: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    pub field_count: Option<i64>,
    pub themes: Vec<Value>,
    pub pyramid_multiplier: Option<f64>,
    #[serde(default)]
    pub underutilized: Option<bool>,
}

impl DatasetRow {
    /// Parses one entry of `GET /data-sets`.
    pub fn from_brain(v: &Value) -> Option<Self> {
        Some(Self {
            id: v.get("id")?.as_str()?.to_string(),
            name: text(v, "name"),
            category: id_or_text(v, "category"),
            subcategory: id_or_text(v, "subcategory"),
            description: text(v, "description"),
            coverage: num(v, "coverage"),
            value_score: num(v, "valueScore"),
            user_count: int(v, "userCount"),
            alpha_count: int(v, "alphaCount"),
            field_count: int(v, "fieldCount"),
            themes: v
                .get("themes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            pyramid_multiplier: num(v, "pyramidMultiplier"),
            underutilized: v.get("underutilized").and_then(Value::as_bool),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldRow {
    pub id: String,
    pub dataset_id: Option<String>,
    /// MATRIX, VECTOR, GROUP, ...
    pub kind: String,
    pub description: Option<String>,
    pub coverage: Option<f64>,
    pub date_coverage: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    #[serde(default)]
    pub underutilized: Option<bool>,
}

/// A field's type in a query over `datafield f` joined to its scope's `datafield_availability a`:
/// your (or a learned) correction of the field, else of its dataset (for matrix and vector fields
/// only), else what that scope's listing said, else the last listing's.
pub(crate) const KIND_IN_SCOPE: &str = "COALESCE(
    (SELECT k.kind FROM field_kind k WHERE k.target = 'field:' || f.id),
    CASE WHEN COALESCE(a.type, f.type) IN ('MATRIX', 'VECTOR')
         THEN (SELECT k.kind FROM field_kind k WHERE k.target = 'dataset:' || f.dataset_id) END,
    a.type, f.type)";

/// The same over `datafield f` alone (no scope).
pub(crate) const KIND_ANY_SCOPE: &str = "COALESCE(
    (SELECT k.kind FROM field_kind k WHERE k.target = 'field:' || f.id),
    CASE WHEN f.type IN ('MATRIX', 'VECTOR')
         THEN (SELECT k.kind FROM field_kind k WHERE k.target = 'dataset:' || f.dataset_id) END,
    f.type)";

/// A field's dataset, and the type each scope's listing gives it (`scope → type`).
pub type ListedKinds = (Option<String>, Vec<(String, String)>);

/// A correction of a field's or a dataset's type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KindCorrection {
    /// `field:<id>` or `dataset:<id>`.
    pub target: String,
    /// `MATRIX` or `VECTOR`.
    pub kind: String,
    /// `you`, or `learned` (from BRAIN's refusals).
    pub source: String,
    pub reason: Option<String>,
    pub at: i64,
}

impl Store {
    /// Sets (or, with `None`, removes) the type a field or a whole dataset is treated as, in every
    /// scope: `target` is `field:<id>` or `dataset:<id>`. A learned correction never replaces one
    /// you made.
    pub fn set_kind_correction(
        &self,
        target: &str,
        kind: Option<&str>,
        source: &str,
        reason: Option<&str>,
    ) -> Result<()> {
        let target = target.trim();
        if !(target.starts_with("field:") || target.starts_with("dataset:")) || target.ends_with(':') {
            return Err(StoreError::Invalid(format!(
                "a type correction is for field:<id> or dataset:<id>, not {target}"
            )));
        }
        let conn = self.conn();
        match kind.map(|k| k.trim().to_ascii_uppercase()) {
            None => {
                conn.execute("DELETE FROM field_kind WHERE target = ?1", [target])?;
            }
            Some(k) if k == "MATRIX" || k == "VECTOR" => {
                conn.execute(
                    "INSERT INTO field_kind (target, kind, source, reason, at) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (target) DO UPDATE SET kind = excluded.kind, source = excluded.source,
                        reason = excluded.reason, at = excluded.at
                     WHERE field_kind.source = 'learned' OR excluded.source = 'you'",
                    params![target, k, source, reason, now_ms()],
                )?;
            }
            Some(k) => {
                return Err(StoreError::Invalid(format!(
                    "a field is treated as MATRIX or VECTOR, not {k}"
                )));
            }
        }
        drop(conn);
        // The compiler's catalog is built again with it.
        self.set_meta(crate::refusals::LEARNED_AT, &now_ms().to_string())?;
        Ok(())
    }

    /// The fields whose type in `scope` differs from the one the compiler's catalog holds (their
    /// listing in this scope says otherwise): `field → type in this scope`.
    pub fn scope_kind_differences(
        &self,
        scope: &ScopeKey,
    ) -> Result<std::collections::HashMap<String, String>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT f.id, {KIND_IN_SCOPE} FROM datafield f
             JOIN datafield_availability a ON a.field_id = f.id
             WHERE a.instrument_type = ?1 AND a.region = ?2 AND a.delay = ?3 AND a.universe = ?4
               AND a.type IS NOT NULL AND a.type <> f.type"
        ))?;
        let rows = stmt
            .query_map(
                params![scope.instrument_type, scope.region, scope.delay, scope.universe],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )?
            .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// Every type correction, newest first.
    pub fn kind_corrections(&self) -> Result<Vec<KindCorrection>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT target, kind, source, reason, at FROM field_kind ORDER BY at DESC, target")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(KindCorrection {
                    target: r.get(0)?,
                    kind: r.get(1)?,
                    source: r.get(2)?,
                    reason: r.get(3)?,
                    at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The types the scopes' listings give a field (`region/delay/universe → type`), with its
    /// dataset; what a correction is weighed against.
    pub fn listed_kinds(&self, field_id: &str) -> Result<ListedKinds> {
        let conn = self.read();
        let dataset: Option<String> = conn
            .query_row(
                "SELECT dataset_id FROM datafield WHERE id = ?1",
                [field_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let mut stmt = conn.prepare(
            "SELECT a.instrument_type || '/' || a.region || '/' || a.delay || '/' || a.universe,
                    COALESCE(a.type, f.type)
             FROM datafield_availability a JOIN datafield f ON f.id = a.field_id
             WHERE a.field_id = ?1 ORDER BY 1",
        )?;
        let rows = stmt
            .query_map([field_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((dataset, rows))
    }
}

impl FieldRow {
    /// Parses one entry of `GET /data-fields`.
    pub fn from_brain(v: &Value) -> Option<Self> {
        Some(Self {
            id: v.get("id")?.as_str()?.to_string(),
            dataset_id: id_or_text(v, "dataset"),
            kind: text(v, "type").unwrap_or_else(|| "UNKNOWN".into()),
            description: text(v, "description"),
            coverage: num(v, "coverage"),
            date_coverage: num(v, "dateCoverage"),
            user_count: int(v, "userCount"),
            alpha_count: int(v, "alphaCount"),
            underutilized: v.get("underutilized").and_then(Value::as_bool),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogStats {
    pub operators: i64,
    pub fields: i64,
    /// Unix ms of the most recent sync of any kind.
    pub last_sync: Option<i64>,
}

/// A search hit, with the field's metrics in the scope that was searched.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldHit {
    pub id: String,
    pub dataset_id: Option<String>,
    pub kind: String,
    pub description: Option<String>,
    pub coverage: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
}

/// A field with BRAIN's description of it and of its dataset.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DescribedField {
    pub id: String,
    pub kind: Option<String>,
    pub description: Option<String>,
    pub dataset_id: Option<String>,
    pub dataset_name: Option<String>,
    pub dataset_category: Option<String>,
    pub dataset_description: Option<String>,
}

/// A field the generator may use in a scope, with what it needs to choose well.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolField {
    pub id: String,
    /// `MATRIX`, `VECTOR`, `GROUP`, …
    pub kind: String,
    /// BRAIN's description of the field.
    #[serde(default)]
    pub description: Option<String>,
    pub dataset_id: Option<String>,
    pub category: Option<String>,
    pub coverage: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    /// BRAIN's value score of the field's dataset in this scope (BRAIN scores datasets, not fields).
    #[serde(default)]
    pub value_score: Option<f64>,
    pub underutilized: Option<bool>,
    pub dataset_underutilized: Option<bool>,
}

/// A field in a scope, as the field finder weighs it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinderRow {
    pub id: String,
    pub kind: String,
    pub description: Option<String>,
    pub dataset_id: Option<String>,
    pub category: Option<String>,
    pub coverage: Option<f64>,
    /// History: the share of dates with data.
    pub date_coverage: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    /// BRAIN's value score of the field's dataset in this scope.
    pub value_score: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldMatrixRow {
    pub id: String,
    pub markets: Vec<Option<FinderRow>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldMatrix {
    pub rows: Vec<FieldMatrixRow>,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldSet {
    pub name: String,
    pub scopes: Vec<ScopeKey>,
    pub fields: Vec<String>,
}

const FIELD_SETS: &str = "catalog.field_sets";

fn validate_matrix_scopes(scopes: &[ScopeKey]) -> Result<()> {
    if !(1..=8).contains(&scopes.len())
        || scopes.iter().collect::<std::collections::HashSet<_>>().len() != scopes.len()
    {
        return Err(StoreError::Invalid("Choose 1–8 different scopes".into()));
    }
    Ok(())
}

/// A dataset in a scope, for planning.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolDataset {
    pub id: String,
    pub name: Option<String>,
    pub category: Option<String>,
    pub coverage: Option<f64>,
    pub value_score: Option<f64>,
    pub user_count: Option<i64>,
    pub alpha_count: Option<i64>,
    pub field_count: Option<i64>,
    pub pyramid_multiplier: Option<f64>,
    pub underutilized: Option<bool>,
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}
fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64)
}
fn int(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(Value::as_f64).map(|x| x as i64)
}
/// BRAIN nests some references as `{"id": ..., "name": ...}` and sends others as plain strings.
fn id_or_text(v: &Value, k: &str) -> Option<String> {
    match v.get(k)? {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.get("id").and_then(Value::as_str).map(str::to_string),
        _ => None,
    }
}

fn snapshot(
    tx: &Transaction<'_>,
    kind: &str,
    scope: &str,
    payload: &impl Serialize,
    n: usize,
    now: i64,
) -> Result<()> {
    use sha2::{Digest, Sha256};
    let digest = hex::encode(Sha256::digest(to_json(payload)?.as_bytes()));
    tx.execute(
        "INSERT INTO catalog_snapshot (id, kind, scope_key, fetched_at, payload_hash, item_count)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![new_id(), kind, scope, now, digest, n as i64],
    )?;
    Ok(())
}

/// Each operator with this account's access to it (see [`OperatorRow::access`]).
const OPERATOR_ACCESS_SQL: &str = "
    SELECT o.*, CASE
        WHEN o.available = 0 THEN 'gone'
        WHEN o.access_choice = 'off' THEN 'off'
        WHEN o.access_choice = 'on' THEN 'on'
        WHEN o.access_denied_at IS NOT NULL THEN 'denied'
        WHEN o.access_confirmed_at IS NOT NULL THEN 'confirmed'
        ELSE 'open'
    END AS access
    FROM operator o";

/// The names called in an expression (`name(`), however it is written; the caller keeps the ones
/// that are operators.
pub fn calls_in(code: &str) -> Vec<String> {
    let mut calls = Vec::new();
    walk_code(code, |node| {
        if let Some(name) = node.call_name() {
            calls.push(name.to_string());
        }
    });
    calls
}

/// Visits expression nodes in source order. Each assignment is visited before its binding.
pub(crate) fn walk_code(code: &str, mut visit: impl FnMut(&pw_fx::ast::Expr)) {
    let parsed = pw_fx::parse(code);
    walk_program(&parsed.program, &mut visit);
}

fn walk_program(program: &pw_fx::ast::Program, mut visit: impl FnMut(&pw_fx::ast::Expr)) {
    use pw_fx::ast::StmtKind;
    for statement in &program.stmts {
        if let StmtKind::Assign { value, .. } | StmtKind::Expr(value) = &statement.kind {
            value.walk(&mut visit);
        }
    }
}

/// The BRAIN names for calls and symbolic operators.
pub(crate) fn expression_operator(node: &pw_fx::ast::Expr) -> Option<&str> {
    use pw_fx::ast::{BinOp, ExprKind, UnaryOp};
    Some(match &node.kind {
        ExprKind::Call { callee, .. } => &callee.name,
        ExprKind::Binary { op, .. } => match op {
            BinOp::Add => "add",
            BinOp::Sub => "subtract",
            BinOp::Mul => "multiply",
            BinOp::Div => "divide",
            BinOp::And => "and",
            BinOp::Or => "or",
            BinOp::Lt => "less",
            BinOp::Le => "less_equal",
            BinOp::Gt => "greater",
            BinOp::Ge => "greater_equal",
            BinOp::Eq => "equal",
            BinOp::Ne => "not_equal",
        },
        ExprKind::Unary { op: UnaryOp::Neg, .. } => "reverse",
        ExprKind::Unary { op: UnaryOp::Not, .. } => "not",
        ExprKind::Ternary { .. } => "if_else",
        _ => return None,
    })
}

/// Distinct operators used by a Fast Expression, including arithmetic and comparisons.
pub fn operators_in(code: &str) -> std::collections::BTreeSet<String> {
    let mut used = std::collections::BTreeSet::new();
    walk_code(code, |node| {
        if let Some(op) = expression_operator(node) {
            used.insert(op.to_string());
        }
    });
    used
}

/// A failed parse cannot prove that any operator is absent from an alpha.
pub fn checked_operators_in(code: &str) -> Option<std::collections::BTreeSet<String>> {
    let program = submitted_program(code)?;
    let mut operators = std::collections::BTreeSet::new();
    walk_program(&program, |node| {
        if let Some(name) = expression_operator(node) { operators.insert(name.to_ascii_lowercase()); }
    });
    Some(operators)
}

/// Existing BRAIN records can end with a binding. Its value still has a complete syntax tree,
/// even though the draft compiler asks a new simulation to end with a bare expression.
pub(crate) fn submitted_program(code: &str) -> Option<pw_fx::ast::Program> {
    let parsed = pw_fx::parse(code);
    let invalid = parsed.diagnostics.iter().any(|d| d.severity == pw_fx::Severity::Error && d.code != "FX0002");
    (!invalid && !parsed.program.stmts.is_empty()).then_some(parsed.program)
}

impl Store {
    /// Replaces the operator list. Operators BRAIN no longer lists stay, marked unavailable.
    pub fn sync_operators(&self, ops: &[OperatorRow]) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            tx.execute("UPDATE operator SET available = 0", [])?;
            for o in ops {
                tx.execute(
                    "INSERT INTO operator (name, scopes_json, category, definition, description, level, available,
                        first_seen, last_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
                     ON CONFLICT (name) DO UPDATE SET scopes_json = excluded.scopes_json,
                        category = excluded.category, definition = excluded.definition,
                        description = excluded.description, level = excluded.level,
                        available = excluded.available, last_seen = excluded.last_seen",
                    params![
                        o.name,
                        to_json(&o.scopes)?,
                        o.category,
                        o.definition,
                        o.description,
                        o.level,
                        o.available,
                        now
                    ],
                )?;
            }
            snapshot(tx, "operators", "*", &ops, ops.len(), now)
        })?;
        // What your alphas already use is open to this account, whatever its level says.
        self.confirm_operators_from_alphas()?;
        self.touch_fx_learned()
    }

    /// The operators BRAIN lists, each with whether this account uses it; with `only_usable`, the
    /// ones it does (see [`OperatorRow::access`]). When BRAIN gives no levels at all, every listed
    /// operator is open.
    pub fn operators(&self, only_usable: bool) -> Result<Vec<OperatorRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT name, scopes_json, category, definition, description, level, available, access, access_note
             FROM ({OPERATOR_ACCESS_SQL})
             WHERE ?1 = 0 OR access IN ('open', 'confirmed', 'on')
             ORDER BY category, name"
        ))?;
        let rows = stmt
            .query_map([only_usable], |r| {
                Ok((
                    OperatorRow {
                        name: r.get(0)?,
                        scopes: Vec::new(),
                        category: r.get(2)?,
                        definition: r.get(3)?,
                        description: r.get(4)?,
                        level: r.get(5)?,
                        available: r.get(6)?,
                        access: r.get(7)?,
                        access_note: r.get(8)?,
                    },
                    r.get::<_, String>(1)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(mut o, scopes)| {
                o.scopes = from_json(&scopes)?;
                Ok(o)
            })
            .collect()
    }

    /// Records that this account can use these operators: one of its alphas or a simulation that
    /// worked calls them. `fresh` (a simulation that just worked) also clears an earlier refusal;
    /// an old alpha does not. Names that are not operators are ignored. Returns how many changed.
    pub fn confirm_operators(&self, names: &[String], how: &str, fresh: bool) -> Result<usize> {
        if names.is_empty() {
            return Ok(0);
        }
        let now = now_ms();
        self.tx(|tx| {
            let mut stmt = tx.prepare_cached(
                "UPDATE operator SET access_confirmed_at = ?2, access_note = ?3,
                    access_denied_at = CASE WHEN ?4 THEN NULL ELSE access_denied_at END
                 WHERE name = ?1 AND (access_confirmed_at IS NULL OR (?4 AND access_denied_at IS NOT NULL))
                   AND (?4 OR access_denied_at IS NULL)",
            )?;
            let mut n = 0;
            for name in names {
                n += stmt.execute(params![name, now, how, fresh])?;
            }
            Ok(n)
        })
        .and_then(|n| {
            if n > 0 {
                self.touch_fx_learned()?;
            }
            Ok(n)
        })
    }

    /// Records that BRAIN refused an operator for this account, in its own words. Returns whether
    /// the name is an operator.
    pub fn deny_operator(&self, name: &str, message: &str) -> Result<bool> {
        let note: String = message.chars().take(300).collect();
        let n = self.conn().execute(
            "UPDATE operator SET access_denied_at = ?2, access_note = ?3, access_confirmed_at = NULL
             WHERE name = ?1",
            params![name, now_ms(), note],
        )?;
        self.touch_fx_learned()?;
        Ok(n > 0)
    }

    /// Your choice for an operator: `Some(true)` use it, `Some(false)` never, `None` let Pitwall
    /// decide (open to everyone, or shown to work here).
    pub fn set_operator_access(&self, name: &str, choice: Option<bool>) -> Result<()> {
        let choice = choice.map(|on| if on { "on" } else { "off" });
        let n = self.conn().execute(
            "UPDATE operator SET access_choice = ?2,
                access_denied_at = CASE WHEN ?2 = 'on' THEN NULL ELSE access_denied_at END
             WHERE name = ?1",
            params![name, choice],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("operator {name}")));
        }
        self.touch_fx_learned()
    }

    /// Forgets BRAIN's refusals of operators (after your level changed, say). Returns how many.
    pub fn forget_operator_denials(&self) -> Result<usize> {
        let n = self.conn().execute(
            "UPDATE operator SET access_denied_at = NULL, access_note = NULL WHERE access_denied_at IS NOT NULL",
            [],
        )?;
        self.touch_fx_learned()?;
        Ok(n)
    }

    /// Confirms the operators your alphas use (every alpha BRAIN holds for you was simulated by
    /// you, so its operators work in this account). Returns how many were newly confirmed.
    pub fn confirm_operators_from_alphas(&self) -> Result<usize> {
        let codes: Vec<String> = {
            let conn = self.read();
            let mut stmt = conn.prepare(
                "SELECT code FROM alpha WHERE code IS NOT NULL UNION SELECT selection FROM alpha WHERE selection IS NOT NULL UNION SELECT combo FROM alpha WHERE combo IS NOT NULL",
            )?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut names: Vec<String> = codes.iter().flat_map(|c| operators_in(c)).collect();
        names.sort();
        names.dedup();
        self.confirm_operators(&names, "an alpha of yours uses it", false)
    }

    pub fn upsert_datasets(&self, scope: &ScopeKey, rows: &[DatasetRow]) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| {
            for d in rows {
                tx.execute(
                    "INSERT INTO dataset (id, name, category, subcategory, description, first_seen, last_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
                     ON CONFLICT (id) DO UPDATE SET name = COALESCE(excluded.name, dataset.name),
                        category = COALESCE(excluded.category, dataset.category),
                        subcategory = COALESCE(excluded.subcategory, dataset.subcategory),
                        description = COALESCE(excluded.description, dataset.description),
                        last_seen = excluded.last_seen",
                    params![d.id, d.name, d.category, d.subcategory, d.description, now],
                )?;
                tx.execute(
                    "INSERT INTO dataset_availability (dataset_id, instrument_type, region, delay, universe,
                        coverage, value_score, user_count, alpha_count, field_count, themes_json,
                        pyramid_multiplier, fetched_at, underutilized)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                     ON CONFLICT (dataset_id, instrument_type, region, delay, universe) DO UPDATE SET
                        coverage = excluded.coverage, value_score = excluded.value_score,
                        user_count = excluded.user_count, alpha_count = excluded.alpha_count,
                        field_count = excluded.field_count, themes_json = excluded.themes_json,
                        pyramid_multiplier = excluded.pyramid_multiplier, fetched_at = excluded.fetched_at,
                        underutilized = excluded.underutilized",
                    params![
                        d.id,
                        scope.instrument_type,
                        scope.region,
                        scope.delay,
                        scope.universe,
                        d.coverage,
                        d.value_score,
                        d.user_count,
                        d.alpha_count,
                        d.field_count,
                        to_json(&d.themes)?,
                        d.pyramid_multiplier,
                        now,
                        d.underutilized
                    ],
                )?;
            }
            snapshot(tx, "datasets", &scope.label(), &rows, rows.len(), now)
        })
    }

    pub fn upsert_fields(&self, scope: &ScopeKey, rows: &[FieldRow]) -> Result<()> {
        let now = now_ms();
        // A thousand fields per transaction: a scope of a hundred thousand fields never holds the
        // writer for long, so a setting saved or a simulation recorded meanwhile is not kept waiting.
        let chunks: Vec<&[FieldRow]> = rows.chunks(1_000).collect();
        let last = chunks.len().saturating_sub(1);
        for (i, chunk) in chunks.iter().enumerate() {
            self.tx(|tx| {
                let mut field = tx.prepare_cached(
                    "INSERT INTO datafield (id, dataset_id, type, description, first_seen, last_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?5)
                     ON CONFLICT (id) DO UPDATE SET dataset_id = COALESCE(excluded.dataset_id, datafield.dataset_id),
                        type = excluded.type, description = COALESCE(excluded.description, datafield.description),
                        last_seen = excluded.last_seen",
                )?;
                let mut available = tx.prepare_cached(
                    "INSERT INTO datafield_availability (field_id, instrument_type, region, delay, universe,
                        coverage, date_coverage, user_count, alpha_count, fetched_at, type, underutilized)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                     ON CONFLICT (field_id, instrument_type, region, delay, universe) DO UPDATE SET
                        coverage = excluded.coverage, date_coverage = excluded.date_coverage,
                        user_count = excluded.user_count, alpha_count = excluded.alpha_count,
                        fetched_at = excluded.fetched_at, inferred_from = NULL, type = excluded.type,
                        underutilized = excluded.underutilized",
                )?;
                for f in chunk.iter() {
                    field.execute(params![f.id, f.dataset_id, f.kind, f.description, now])?;
                    available.execute(params![
                        f.id,
                        scope.instrument_type,
                        scope.region,
                        scope.delay,
                        scope.universe,
                        f.coverage,
                        f.date_coverage,
                        f.user_count,
                        f.alpha_count,
                        now,
                        f.kind,
                        f.underutilized
                    ])?;
                }
                if i == last {
                    snapshot(tx, "fields", &scope.label(), &rows, rows.len(), now)?;
                }
                Ok(())
            })?;
        }
        if rows.is_empty() {
            self.tx(|tx| snapshot(tx, "fields", &scope.label(), &rows, 0, now))?;
        } else {
            self.touch_fx_learned()?;
        }
        Ok(())
    }

    /// Shares a dataset's fields, fetched in `from`, with other universes of the same instrument
    /// type, region and delay that list the dataset. Rows fetched exactly for a universe are kept.
    /// Returns how many rows were written.
    pub fn share_fields(&self, dataset_id: &str, from: &ScopeKey, to: &[ScopeKey]) -> Result<usize> {
        let now = now_ms();
        let label = from.label();
        self.tx(|tx| {
            let mut n = 0;
            for t in to.iter().filter(|t| *t != from) {
                let written = tx.execute(
                    "INSERT INTO datafield_availability (field_id, instrument_type, region, delay, universe,
                        coverage, date_coverage, user_count, alpha_count, fetched_at, inferred_from, type)
                     SELECT a.field_id, ?1, ?2, ?3, ?4, a.coverage, a.date_coverage, a.user_count, a.alpha_count,
                        ?5, ?6, a.type
                     FROM datafield_availability a JOIN datafield f ON f.id = a.field_id
                     WHERE f.dataset_id = ?7 AND a.instrument_type = ?8 AND a.region = ?9 AND a.delay = ?10
                       AND a.universe = ?11
                     ON CONFLICT (field_id, instrument_type, region, delay, universe) DO UPDATE SET
                        coverage = excluded.coverage, date_coverage = excluded.date_coverage,
                        user_count = excluded.user_count, alpha_count = excluded.alpha_count,
                        fetched_at = excluded.fetched_at, inferred_from = excluded.inferred_from,
                        type = excluded.type
                     WHERE datafield_availability.inferred_from IS NOT NULL",
                    params![
                        t.instrument_type,
                        t.region,
                        t.delay,
                        t.universe,
                        now,
                        label,
                        dataset_id,
                        from.instrument_type,
                        from.region,
                        from.delay,
                        from.universe
                    ],
                )?;
                n += written;
                snapshot(tx, "fields", &t.label(), &json!({ "sharedFrom": label, "dataset": dataset_id }), written, now)?;
            }
            Ok(n)
        })
    }

    /// Dataset ids listed in a scope.
    pub fn dataset_ids(&self, scope: &ScopeKey) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT dataset_id FROM dataset_availability
             WHERE instrument_type = ?1 AND region = ?2 AND delay = ?3 AND universe = ?4 ORDER BY dataset_id",
        )?;
        let rows = stmt
            .query_map(
                params![scope.instrument_type, scope.region, scope.delay, scope.universe],
                |r| r.get(0),
            )?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// Full-text field search, limited to fields available in `scope` when one is given. A field
    /// whose id is the query comes first. A word found in very many fields (`close`, `price`) is
    /// ranked among its first few thousand matches, so a search stays instant on a catalog of a
    /// hundred thousand fields.
    pub fn search_fields(&self, query: &str, scope: Option<&ScopeKey>, limit: u32) -> Result<Vec<FieldHit>> {
        self.search_fields_kind(query, scope, None, limit)
    }

    pub fn search_fields_kind(&self, query: &str, scope: Option<&ScopeKey>, kind: Option<&str>, limit: u32) -> Result<Vec<FieldHit>> {
        let Some(q) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let (it, region, delay, universe) = match scope {
            Some(s) => (
                s.instrument_type.as_str(),
                s.region.as_str(),
                s.delay,
                s.universe.as_str(),
            ),
            None => ("", "", 0, ""),
        };
        let hit = |r: &rusqlite::Row<'_>| {
            Ok(FieldHit {
                id: r.get(0)?,
                dataset_id: r.get(1)?,
                kind: r.get(2)?,
                description: r.get(3)?,
                coverage: r.get(4)?,
                user_count: r.get(5)?,
                alpha_count: r.get(6)?,
            })
        };
        let conn = self.read();
        let exact_id = query.trim().to_ascii_lowercase();
        let mut out: Vec<FieldHit> = conn
            .prepare(
                &format!(
                    "SELECT f.id, f.dataset_id, {KIND_IN_SCOPE}, f.description, a.coverage, a.user_count, a.alpha_count
                 FROM datafield f
                 LEFT JOIN datafield_availability a ON a.field_id = f.id
                    AND a.instrument_type = ?2 AND a.region = ?3 AND a.delay = ?4 AND a.universe = ?5
                 WHERE f.id = ?1 AND (?6 = 0 OR a.field_id IS NOT NULL) AND (?7 IS NULL OR {KIND_IN_SCOPE} = ?7)"
                ),
            )?
            .query_map(
                params![exact_id, it, region, delay, universe, scope.is_some(), kind],
                hit,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT id, dataset_id, kind, description, coverage, user_count, alpha_count FROM (
                SELECT f.id, f.dataset_id, {KIND_IN_SCOPE} AS kind, f.description, a.coverage, a.user_count, a.alpha_count,
                       bm25(datafield_fts, 4.0, 1.0) AS score
                FROM datafield_fts
                JOIN datafield f ON f.rowid = datafield_fts.rowid
                LEFT JOIN datafield_availability a ON a.field_id = f.id
                   AND a.instrument_type = ?2 AND a.region = ?3 AND a.delay = ?4 AND a.universe = ?5
                WHERE datafield_fts MATCH ?1 AND (?6 = 0 OR a.field_id IS NOT NULL) AND (?8 IS NULL OR {KIND_IN_SCOPE} = ?8)
                LIMIT 3000
             ) ORDER BY score LIMIT ?7"
        ))?;
        let ranked = stmt
            .query_map(
                params![
                    q,
                    it,
                    region,
                    delay,
                    universe,
                    scope.is_some(),
                    limit + out.len() as u32,
                    kind
                ],
                hit,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for h in ranked {
            if out.len() >= limit as usize {
                break;
            }
            if !out.iter().any(|x| x.id == h.id) {
                out.push(h);
            }
        }
        Ok(out)
    }

    /// Field ids, types and datasets known in `scope`, for the Fast Expression compiler's catalog.
    pub fn fields_in_scope(&self, scope: &ScopeKey) -> Result<Vec<(String, String, Option<String>)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT f.id, {KIND_IN_SCOPE}, f.dataset_id FROM datafield f
             JOIN datafield_availability a ON a.field_id = f.id
             WHERE a.instrument_type = ?1 AND a.region = ?2 AND a.delay = ?3 AND a.universe = ?4
             ORDER BY f.id"
        ))?;
        let rows = stmt
            .query_map(
                params![scope.instrument_type, scope.region, scope.delay, scope.universe],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// True when any field of `scope` was synced.
    pub fn scope_has_fields(&self, scope: &ScopeKey) -> Result<bool> {
        Ok(self.read().query_row(
            "SELECT EXISTS (SELECT 1 FROM datafield_availability
             WHERE instrument_type = ?1 AND region = ?2 AND delay = ?3 AND universe = ?4)",
            params![scope.instrument_type, scope.region, scope.delay, scope.universe],
            |r| r.get(0),
        )?)
    }

    /// Every field available in `scope`, with its dataset's category and its crowding.
    pub fn field_pool(&self, scope: &ScopeKey) -> Result<Vec<PoolField>> {
        self.field_pool_for_datasets(scope, &[])
    }

    pub fn field_pool_for_datasets(&self, scope: &ScopeKey, datasets: &[String]) -> Result<Vec<PoolField>> {
        let conn = self.read();
        let datasets_json = to_json(datasets)?;
        let mut stmt = conn.prepare(&format!(
            "SELECT f.id, {KIND_IN_SCOPE}, f.dataset_id, d.category, a.coverage, a.user_count, a.alpha_count, f.description,
                    da.value_score, a.underutilized, da.underutilized
             FROM datafield f
             JOIN datafield_availability a ON a.field_id = f.id
             LEFT JOIN dataset d ON d.id = f.dataset_id
             LEFT JOIN dataset_availability da ON da.dataset_id = f.dataset_id
                  AND da.instrument_type = a.instrument_type AND da.region = a.region
                  AND da.delay = a.delay AND da.universe = a.universe
             WHERE a.instrument_type = ?1 AND a.region = ?2 AND a.delay = ?3 AND a.universe = ?4
               AND (?5 = '[]' OR f.dataset_id IN (SELECT value FROM json_each(?5)))
             ORDER BY f.id"
        ))?;
        let rows = stmt
            .query_map(
                params![scope.instrument_type, scope.region, scope.delay, scope.universe, datasets_json],
                |r| {
                    Ok(PoolField {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        description: r.get(7)?,
                        dataset_id: r.get(2)?,
                        category: r.get(3)?,
                        coverage: r.get(4)?,
                        user_count: r.get(5)?,
                        alpha_count: r.get(6)?,
                        value_score: r.get(8)?,
                        underutilized: r.get(9)?,
                        dataset_underutilized: r.get(10)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Compare exact catalog scopes. A missing metric never passes a positive coverage floor.
    pub fn field_matrix(
        &self,
        scopes: &[ScopeKey],
        minimum: usize,
        query: &str,
        coverage: f64,
        offset: usize,
    ) -> Result<FieldMatrix> {
        validate_matrix_scopes(scopes)?;
        if !(1..=scopes.len()).contains(&minimum) || !(0.0..=1.0).contains(&coverage) {
            return Err(StoreError::Invalid("Invalid field matrix thresholds".into()));
        }
        let query = query.trim().to_ascii_lowercase();
        let mut rows = std::collections::BTreeMap::new();
        for (index, scope) in scopes.iter().enumerate() {
            for field in self.finder_fields(scope)? {
                if coverage > 0.0 && field.coverage.is_none_or(|value| value < coverage) {
                    continue;
                }
                let markets = rows.entry(field.id.clone())
                    .or_insert_with(|| vec![None; scopes.len()]);
                markets[index] = Some(field);
            }
        }
        let mut total = 0;
        let mut page = Vec::new();
        for (id, markets) in rows {
            let present = markets.iter().flatten();
            let matches = query.is_empty() || id.to_ascii_lowercase().contains(&query)
                || present.clone().any(|field| {
                    [field.dataset_id.as_deref(), field.description.as_deref()]
                        .into_iter().flatten().any(|value| value.to_ascii_lowercase().contains(&query))
                });
            if matches && present.count() >= minimum {
                if total >= offset && page.len() < 60 {
                    page.push(FieldMatrixRow { id, markets });
                }
                total += 1;
            }
        }
        Ok(FieldMatrix { rows: page, total })
    }

    pub fn field_sets(&self) -> Result<Vec<FieldSet>> {
        self.meta(FIELD_SETS)?.map_or_else(|| Ok(Vec::new()), |value| from_json(&value))
    }

    pub fn edit_field_set(&self, name: &str, set: Option<FieldSet>) -> Result<Vec<FieldSet>> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(StoreError::Invalid("Use a field set name of 1–100 characters".into()));
        }
        let set = set.map(|mut set| -> Result<FieldSet> {
            validate_matrix_scopes(&set.scopes)?;
            set.name = name.to_owned();
            set.fields.sort_unstable();
            set.fields.dedup();
            if !(1..=500).contains(&set.fields.len())
                || set.fields.iter().any(|id| id.is_empty() || id.len() > 512) {
                return Err(StoreError::Invalid("Choose 1–500 fields for the set".into()));
            }
            Ok(set)
        }).transpose()?;
        self.tx(|tx| {
            let stored: Option<String> = tx.query_row(
                "SELECT value FROM meta WHERE key = ?1", [FIELD_SETS], |row| row.get(0),
            ).optional()?;
            let mut sets: Vec<FieldSet> = stored.map_or_else(|| Ok(Vec::new()), |value| from_json(&value))?;
            sets.retain(|saved| !saved.name.eq_ignore_ascii_case(name));
            sets.extend(set);
            sets.sort_by_cached_key(|saved| saved.name.to_ascii_lowercase());
            tx.execute(
                "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![FIELD_SETS, to_json(&sets)?],
            )?;
            Ok(sets)
        })
    }

    /// Every field in `scope` with what a field finder weighs: coverage, history (date coverage),
    /// researchers and alphas using it.
    pub fn finder_fields(&self, scope: &ScopeKey) -> Result<Vec<FinderRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT f.id, {KIND_IN_SCOPE}, f.description, f.dataset_id, d.category, a.coverage, a.date_coverage,
                    a.user_count, a.alpha_count, da.value_score
             FROM datafield f
             JOIN datafield_availability a ON a.field_id = f.id
             LEFT JOIN dataset d ON d.id = f.dataset_id
             LEFT JOIN dataset_availability da ON da.dataset_id = f.dataset_id
                  AND da.instrument_type = a.instrument_type AND da.region = a.region
                  AND da.delay = a.delay AND da.universe = a.universe
             WHERE a.instrument_type = ?1 AND a.region = ?2 AND a.delay = ?3 AND a.universe = ?4
             ORDER BY f.id"
        ))?;
        let rows = stmt
            .query_map(
                params![scope.instrument_type, scope.region, scope.delay, scope.universe],
                |r| {
                    Ok(FinderRow {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        description: r.get(2)?,
                        dataset_id: r.get(3)?,
                        category: r.get(4)?,
                        coverage: r.get(5)?,
                        date_coverage: r.get(6)?,
                        user_count: r.get(7)?,
                        alpha_count: r.get(8)?,
                        value_score: r.get(9)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The other regions (same instrument type and delay) whose catalog lists each of these fields.
    pub fn field_regions(
        &self,
        ids: &[String],
        instrument_type: &str,
        delay: u8,
    ) -> Result<std::collections::HashMap<String, Vec<String>>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT region FROM datafield_availability
             WHERE field_id = ?1 AND instrument_type = ?2 AND delay = ?3 ORDER BY region",
        )?;
        let mut out = std::collections::HashMap::new();
        for id in ids {
            let regions = stmt
                .query_map(params![id, instrument_type, delay], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            out.insert(id.clone(), regions);
        }
        Ok(out)
    }

    /// Every dataset available in `scope`.
    pub fn dataset_pool(&self, scope: &ScopeKey) -> Result<Vec<PoolDataset>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT d.id, d.name, d.category, a.coverage, a.value_score, a.user_count, a.alpha_count, a.field_count,
                    a.pyramid_multiplier, a.underutilized
             FROM dataset d
             JOIN dataset_availability a ON a.dataset_id = d.id
             WHERE a.instrument_type = ?1 AND a.region = ?2 AND a.delay = ?3 AND a.universe = ?4
             ORDER BY d.id",
        )?;
        let rows = stmt
            .query_map(
                params![scope.instrument_type, scope.region, scope.delay, scope.universe],
                |r| {
                    Ok(PoolDataset {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        category: r.get(2)?,
                        coverage: r.get(3)?,
                        value_score: r.get(4)?,
                        user_count: r.get(5)?,
                        alpha_count: r.get(6)?,
                        field_count: r.get(7)?,
                        pyramid_multiplier: r.get(8)?,
                        underutilized: r.get(9)?,
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Dataset id → category, for every dataset stored.
    pub fn dataset_categories(&self) -> Result<std::collections::HashMap<String, String>> {
        let conn = self.read();
        let mut stmt = conn.prepare("SELECT id, category FROM dataset WHERE category IS NOT NULL")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
        Ok(rows)
    }

    /// Scopes the catalog has fields for.
    pub fn catalog_scopes(&self) -> Result<Vec<ScopeKey>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT instrument_type, region, delay, universe FROM datafield_availability
             ORDER BY region, delay, universe",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ScopeKey {
                    instrument_type: r.get(0)?,
                    region: r.get(1)?,
                    delay: r.get(2)?,
                    universe: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// How much of the catalog is stored locally.
    pub fn catalog_stats(&self) -> Result<CatalogStats> {
        Ok(self.read().query_row(
            "SELECT (SELECT COUNT(*) FROM operator WHERE available = 1),
                    (SELECT COUNT(*) FROM datafield),
                    (SELECT MAX(fetched_at) FROM catalog_snapshot)",
            [],
            |r| {
                Ok(CatalogStats {
                    operators: r.get(0)?,
                    fields: r.get(1)?,
                    last_sync: r.get(2)?,
                })
            },
        )?)
    }

    /// Every stored field's id, type and dataset, across scopes (for the compiler's catalog).
    pub fn all_fields(&self) -> Result<Vec<(String, String, Option<String>)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT f.id, {KIND_ANY_SCOPE}, f.dataset_id FROM datafield f ORDER BY f.id"
        ))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// What the catalog says about each of these fields: its type, BRAIN's description, and its
    /// dataset's name, category and description. Fields it does not know are left out.
    pub fn fields_described(&self, ids: &[String]) -> Result<Vec<DescribedField>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT f.id, {KIND_ANY_SCOPE}, f.description, f.dataset_id, d.name, d.category, d.description
             FROM datafield f LEFT JOIN dataset d ON d.id = f.dataset_id WHERE f.id = ?1"
        ))?;
        let mut out: Vec<DescribedField> = Vec::new();
        for id in ids {
            if out.iter().any(|f| &f.id == id) {
                continue;
            }
            let found = stmt
                .query_row([id], |r| {
                    Ok(DescribedField {
                        id: r.get(0)?,
                        kind: r.get(1)?,
                        description: r.get(2)?,
                        dataset_id: r.get(3)?,
                        dataset_name: r.get(4)?,
                        dataset_category: r.get(5)?,
                        dataset_description: r.get(6)?,
                    })
                })
                .optional()?;
            out.extend(found);
        }
        Ok(out)
    }

    /// The type (`MATRIX`, `VECTOR`, `GROUP`…) of each of these fields that the catalog knows.
    pub fn field_types(&self, ids: &[String]) -> Result<std::collections::HashMap<String, String>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {KIND_ANY_SCOPE} FROM datafield f WHERE f.id = ?1"
        ))?;
        let mut out = std::collections::HashMap::new();
        for id in ids {
            if out.contains_key(id) {
                continue;
            }
            let kind: Option<Option<String>> = stmt.query_row([id], |r| r.get(0)).optional()?;
            if let Some(Some(k)) = kind {
                out.insert(id.clone(), k);
            }
        }
        Ok(out)
    }

    /// Records that a scope's fields were fetched completely just now (also when it lists no
    /// dataset with fields), so a "missing" sync does not visit it again.
    pub fn note_fields_fetched(&self, scope: &ScopeKey) -> Result<()> {
        let now = now_ms();
        let n: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM datafield_availability
             WHERE instrument_type = ?1 AND region = ?2 AND delay = ?3 AND universe = ?4",
            params![scope.instrument_type, scope.region, scope.delay, scope.universe],
            |r| r.get(0),
        )?;
        self.tx(|tx| {
            snapshot(
                tx,
                "fields",
                &scope.label(),
                &json!({ "complete": true, "fields": n }),
                n as usize,
                now,
            )
        })
    }

    /// When a catalog kind was last fetched for a scope (`"*"` for operators), in Unix ms.
    pub fn catalog_fetched_at(&self, kind: &str, scope_label: &str) -> Result<Option<i64>> {
        Ok(self.read().query_row(
            "SELECT MAX(fetched_at) FROM catalog_snapshot WHERE kind = ?1 AND scope_key = ?2",
            params![kind, scope_label],
            |r| r.get(0),
        )?)
    }

    pub fn put_settings_options(
        &self,
        instrument_type: &str,
        region: &str,
        delay: u8,
        universes: &[String],
        neutralizations: &[String],
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO settings_options (instrument_type, region, delay, universes_json, neutralizations_json,
                fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (instrument_type, region, delay) DO UPDATE SET universes_json = excluded.universes_json,
                neutralizations_json = excluded.neutralizations_json, fetched_at = excluded.fetched_at",
            params![
                instrument_type,
                region,
                delay,
                to_json(universes)?,
                to_json(neutralizations)?,
                now_ms()
            ],
        )?;
        Ok(())
    }
}
