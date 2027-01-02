//! The local mirror of BRAIN alphas and their metrics.

use pw_brain::{Alpha, Check, Stats};
use rusqlite::types::Value as SqlValue;
use rusqlite::{OptionalExtension, Transaction, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::{Result, Store, StoreError, from_json, now_ms, to_json};

/// Expression hashes for an alpha's code, from the Fast Expression compiler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeHashes {
    pub canonical_hash: String,
    pub family_hash: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    pub drawdown: Option<f64>,
    pub margin: Option<f64>,
    pub long_count: Option<f64>,
    pub short_count: Option<f64>,
    pub pnl: Option<f64>,
}

impl From<&Stats> for Metrics {
    fn from(s: &Stats) -> Self {
        Self {
            sharpe: s.sharpe,
            fitness: s.fitness,
            turnover: s.turnover,
            returns: s.returns,
            drawdown: s.drawdown,
            margin: s.margin,
            long_count: s.long_count,
            short_count: s.short_count,
            pnl: s.pnl,
        }
    }
}

impl Metrics {
    fn from_value(v: &serde_json::Value) -> Option<Self> {
        let num = |k: &str| v.get(k).and_then(serde_json::Value::as_f64);
        let m = Self {
            sharpe: num("sharpe"),
            fitness: num("fitness"),
            turnover: num("turnover"),
            returns: num("returns"),
            drawdown: num("drawdown"),
            margin: num("margin"),
            long_count: num("longCount"),
            short_count: num("shortCount"),
            pnl: num("pnl"),
        };
        (m != Self::default()).then_some(m)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlphaRow {
    pub alpha_id: String,
    pub kind: Option<String>,
    pub region: Option<String>,
    pub delay: Option<i64>,
    pub universe: Option<String>,
    pub neutralization: Option<String>,
    pub code: Option<String>,
    /// A SuperAlpha's selection and combo expressions (`code` is empty for one).
    pub selection: Option<String>,
    pub combo: Option<String>,
    pub status: Option<String>,
    pub date_created: Option<String>,
    pub date_submitted: Option<String>,
    pub name: Option<String>,
    /// BRAIN's colour mark (`RED`, `GREEN`…) and category, as set on the alpha.
    pub color: Option<String>,
    pub category: Option<String>,
    /// A regular alpha's description on BRAIN.
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub family_hash: Option<String>,
    pub is: Option<Metrics>,
    /// BRAIN's own operator count for a regular alpha (`regular.operatorCount`), as received.
    pub operator_count: Option<i64>,
}

/// One submission check as BRAIN last reported it for an alpha.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckRow {
    pub name: String,
    /// `PASS`, `FAIL`, `WARNING`, `PENDING`…
    pub result: Option<String>,
    pub limit: Option<f64>,
    pub value: Option<f64>,
    pub date: Option<String>,
    pub fetched_at: i64,
}

/// Properties set on an alpha on BRAIN, mirrored locally once BRAIN accepted them. `None` leaves a
/// property as it is; an empty name or colour clears it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlphaProperties {
    pub name: Option<String>,
    pub color: Option<String>,
    pub category: Option<String>,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AlphaOrder {
    #[default]
    Newest,
    Oldest,
    SharpeDesc,
    FitnessDesc,
}

/// Filters for the alpha list. Everything is optional; all given filters must match.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlphaFilter {
    /// The alpha type as BRAIN names it: `REGULAR` or `SUPER`.
    pub kind: Option<String>,
    pub region: Option<String>,
    pub delay: Option<i64>,
    pub universe: Option<String>,
    pub status: Option<String>,
    pub submitted_only: bool,
    pub submitted_from: Option<String>,
    pub submitted_through: Option<String>,
    pub created_from: Option<String>,
    pub created_before: Option<String>,
    pub family_hash: Option<String>,
    pub min_sharpe: Option<f64>,
    pub min_fitness: Option<f64>,
    pub max_turnover: Option<f64>,
    pub passing_checks: bool,
    /// Substring of the code.
    pub code_contains: Option<String>,
    /// Alphas carrying this tag.
    pub tag: Option<String>,
    /// BRAIN's colour mark (`RED`, `GREEN`…); `NONE` for alphas without one.
    pub color: Option<String>,
    /// Substring of the alpha's name.
    pub name_contains: Option<String>,
    /// Literal substring of the ID, name or regular expression.
    pub search: Option<String>,
    /// Restrict the list to saved Fast Expression equity runs with regular code.
    pub fast_equity_only: bool,
    /// Only these alphas.
    pub ids: Option<Vec<String>>,
    pub order: AlphaOrder,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// A slice of your alphas by simulation settings and status, for syncing part of the account
/// (one region, one delay, only active alphas…). Every part is optional; empty means all alphas.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlphaScope {
    pub instrument_type: Option<String>,
    pub region: Option<String>,
    pub delay: Option<u8>,
    pub universe: Option<String>,
    pub status: Option<String>,
}

impl AlphaScope {
    pub fn is_all(&self) -> bool {
        self == &Self::default()
    }

    /// Upper-cased copy, so labels and filters match however the user typed them.
    pub fn normalized(&self) -> Self {
        let up = |o: &Option<String>| {
            o.as_ref()
                .map(|s| s.trim().to_ascii_uppercase())
                .filter(|s| !s.is_empty())
        };
        Self {
            instrument_type: up(&self.instrument_type),
            region: up(&self.region),
            delay: self.delay,
            universe: up(&self.universe),
            status: up(&self.status),
        }
    }

    /// For example `"USA/D1/TOP3000"`, `"EUR/ACTIVE"` or `"all alphas"`.
    pub fn label(&self) -> String {
        let n = self.normalized();
        let parts: Vec<String> = [
            n.instrument_type.clone(),
            n.region.clone(),
            n.delay.map(|d| format!("D{d}")),
            n.universe.clone(),
            n.status.clone(),
        ]
        .into_iter()
        .flatten()
        .collect();
        if parts.is_empty() {
            "all alphas".into()
        } else {
            parts.join("/")
        }
    }

    /// SQL conditions on table alias `a`, with numbered parameters starting after `first`.
    pub(crate) fn sql(&self, first: usize) -> (String, Vec<SqlValue>) {
        let n = self.normalized();
        let mut sql = String::new();
        let mut args = Vec::new();
        let mut push = |col: &str, v: SqlValue| {
            args.push(v);
            sql.push_str(&format!(" AND {col} = ?{}", first + args.len()));
        };
        if let Some(v) = n.instrument_type {
            push("upper(COALESCE(a.instrument_type, 'EQUITY'))", SqlValue::Text(v));
        }
        if let Some(v) = n.region {
            push("upper(a.region)", SqlValue::Text(v));
        }
        if let Some(v) = n.delay {
            push("a.delay", SqlValue::Integer(i64::from(v)));
        }
        if let Some(v) = n.universe {
            push("upper(a.universe)", SqlValue::Text(v));
        }
        if let Some(v) = n.status {
            push("upper(a.status)", SqlValue::Text(v));
        }
        (sql, args)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CorrelationMethod {
    /// Pearson over the last four years of daily PnL, computed locally.
    Local4y,
    /// BRAIN's self-correlation endpoint.
    ApiSelf,
}

impl CorrelationMethod {
    fn as_str(self) -> &'static str {
        match self {
            CorrelationMethod::Local4y => "local_4y",
            CorrelationMethod::ApiSelf => "api_self",
        }
    }
}

fn kind_name(a: &Alpha) -> Option<String> {
    a.kind
        .and_then(|k| serde_json::to_value(k).ok())
        .and_then(|v| v.as_str().map(str::to_string))
}

fn upsert_one(tx: &Transaction<'_>, a: &Alpha, hashes: Option<&CodeHashes>, now: i64) -> Result<()> {
    let s = a.settings.as_ref();
    let code = |c: &Option<pw_brain::Code>| c.as_ref().and_then(|c| c.code.clone());
    let mut raw = serde_json::to_value(a).map_err(|e| crate::StoreError::Invalid(e.to_string()))?;
    if let Some(count) = a.operator_count() {
        if !raw["regular"].is_object() { raw["regular"] = serde_json::json!({}); }
        raw["regular"]["operatorCount"] = serde_json::json!(count);
    }
    tx.execute(
        "INSERT INTO alpha (alpha_id, type, instrument_type, region, delay, universe, neutralization, language,
            settings_json, code, selection, combo, canonical_hash, family_hash, status, date_created,
            date_submitted, os_start_date, name, color, category, tags_json, raw_json, synced_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20,
            ?21, ?22, ?23, ?24)
         ON CONFLICT (alpha_id) DO UPDATE SET
            type = excluded.type, instrument_type = excluded.instrument_type, region = excluded.region,
            delay = excluded.delay, universe = excluded.universe, neutralization = excluded.neutralization,
            language = COALESCE(excluded.language, alpha.language), settings_json = excluded.settings_json,
            code = COALESCE(excluded.code, alpha.code), selection = COALESCE(excluded.selection, alpha.selection),
            combo = COALESCE(excluded.combo, alpha.combo),
            canonical_hash = COALESCE(excluded.canonical_hash, alpha.canonical_hash),
            family_hash = COALESCE(excluded.family_hash, alpha.family_hash),
            status = excluded.status, date_created = excluded.date_created,
            date_submitted = COALESCE(excluded.date_submitted, alpha.date_submitted), os_start_date = excluded.os_start_date,
            name = excluded.name, color = excluded.color, category = excluded.category,
            tags_json = excluded.tags_json, raw_json = CASE
                WHEN json_extract(excluded.raw_json, '$.regular.operatorCount') IS NULL
                     AND json_extract(alpha.raw_json, '$.regular.operatorCount') IS NOT NULL
                     AND (excluded.code IS NULL OR excluded.code = alpha.code)
                THEN json_patch(excluded.raw_json, json_object('regular',
                    json_patch(CASE WHEN json_type(excluded.raw_json, '$.regular') = 'object'
                                    THEN json_extract(excluded.raw_json, '$.regular') ELSE '{}' END,
                        json_object('operatorCount', json_extract(alpha.raw_json, '$.regular.operatorCount')))))
                ELSE excluded.raw_json END, synced_at = excluded.synced_at",
        params![
            a.id,
            kind_name(a),
            s.map(|s| s.instrument_type.clone()),
            s.map(|s| s.region.clone()),
            s.map(|s| i64::from(s.delay)),
            s.map(|s| s.universe.clone()),
            s.map(|s| s.neutralization.clone()),
            s.map(|s| s.language.clone()),
            s.map(to_json).transpose()?,
            code(&a.regular),
            code(&a.selection),
            code(&a.combo),
            hashes.map(|h| h.canonical_hash.as_str()),
            hashes.map(|h| h.family_hash.as_str()),
            a.status,
            a.date_created,
            a.date_submitted,
            a.os_start_date(),
            a.name,
            a.color,
            a.category,
            to_json(&a.tags)?,
            to_json(&raw)?,
            now
        ],
    )?;
    let periods: [(&str, Option<Metrics>); 4] = [
        ("is", a.in_sample.as_ref().map(Metrics::from)),
        ("train", a.train.as_ref().map(Metrics::from)),
        ("test", a.test.as_ref().map(Metrics::from)),
        ("os", a.os.as_ref().and_then(Metrics::from_value)),
    ];
    for (period, metrics) in periods {
        match metrics {
            Some(m) => put_metrics(tx, &a.id, period, &m, now)?,
            None => {
                tx.execute(
                    "DELETE FROM alpha_metric WHERE alpha_id = ?1 AND period = ?2",
                    params![a.id, period],
                )?;
            }
        }
    }
    if let Some(is) = &a.in_sample
        && !is.checks.is_empty()
    {
        put_checks_tx(tx, &a.id, &is.checks, now)?;
    }
    Ok(())
}

fn put_metrics(tx: &Transaction<'_>, alpha_id: &str, period: &str, m: &Metrics, now: i64) -> Result<()> {
    tx.execute(
        "INSERT INTO alpha_metric (alpha_id, period, sharpe, fitness, turnover, returns, drawdown, margin,
            long_count, short_count, pnl, as_of)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT (alpha_id, period) DO UPDATE SET
            sharpe = excluded.sharpe, fitness = excluded.fitness, turnover = excluded.turnover,
            returns = excluded.returns, drawdown = excluded.drawdown, margin = excluded.margin,
            long_count = excluded.long_count, short_count = excluded.short_count, pnl = excluded.pnl,
            as_of = excluded.as_of",
        params![
            alpha_id,
            period,
            m.sharpe,
            m.fitness,
            m.turnover,
            m.returns,
            m.drawdown,
            m.margin,
            m.long_count,
            m.short_count,
            m.pnl,
            now
        ],
    )?;
    Ok(())
}

fn put_checks_tx(tx: &Transaction<'_>, alpha_id: &str, checks: &[Check], now: i64) -> Result<()> {
    for c in checks {
        let num = |v: &Option<serde_json::Value>| v.as_ref().and_then(serde_json::Value::as_f64);
        let date = c.extra.get("date").and_then(|d| d.as_str()).map(str::to_string);
        tx.execute(
            "INSERT INTO alpha_check (alpha_id, name, result, limit_value, value, date, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (alpha_id, name) DO UPDATE SET result = excluded.result,
                limit_value = excluded.limit_value, value = excluded.value, date = excluded.date,
                fetched_at = excluded.fetched_at",
            params![
                alpha_id,
                c.name,
                c.result,
                num(&c.limit),
                num(&c.value),
                date,
                now
            ],
        )?;
    }
    Ok(())
}

impl Store {
    /// Inserts or refreshes alphas from BRAIN in one transaction.
    pub fn upsert_alphas(&self, alphas: &[(Alpha, Option<CodeHashes>)]) -> Result<usize> {
        let now = now_ms();
        let n = self.tx(|tx| {
            for (a, h) in alphas {
                upsert_one(tx, a, h.as_ref(), now)?;
            }
            Ok(alphas.len())
        })?;
        self.confirm_operators_of(alphas.iter().map(|(a, _)| a))?;
        Ok(n)
    }

    pub fn upsert_alpha(&self, alpha: &Alpha, hashes: Option<&CodeHashes>) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| upsert_one(tx, alpha, hashes, now))?;
        self.confirm_operators_of(std::iter::once(alpha))?;
        Ok(())
    }

    /// Every alpha BRAIN holds for you was simulated by you: the operators it calls work here.
    fn confirm_operators_of<'a>(&self, alphas: impl Iterator<Item = &'a Alpha>) -> Result<usize> {
        let mut names: Vec<String> = alphas
            .flat_map(|a| {
                [&a.regular, &a.selection, &a.combo]
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.code.clone())
                    .collect::<Vec<_>>()
            })
            .flat_map(|code| crate::catalog::calls_in(&code))
            .collect();
        names.sort();
        names.dedup();
        self.confirm_operators(&names, "an alpha of yours uses it", false)
    }

    /// The alpha as BRAIN last returned it.
    pub fn alpha(&self, alpha_id: &str) -> Result<Alpha> {
        let raw: String = self
            .read()
            .query_row(
                "SELECT raw_json FROM alpha WHERE alpha_id = ?1",
                [alpha_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("alpha {alpha_id}")))?;
        from_json(&raw)
    }

    /// Narrow facts for the record explorer and its dataset ranking. This avoids decoding
    /// the detailed BRAIN response (checks, code and other statistics) for each result.
    pub fn record_settings(
        &self,
        alpha_ids: &[&str],
    ) -> Result<std::collections::HashMap<String, (pw_brain::Settings, Option<f64>)>> {
        let ids = to_json(&alpha_ids)?;
        let conn = self.read();
        let mut statement = conn.prepare_cached(
            "SELECT a.alpha_id, a.settings_json, os.sharpe
             FROM json_each(?1) picked JOIN alpha a ON a.alpha_id = picked.value
             LEFT JOIN alpha_metric os ON os.alpha_id = a.alpha_id AND os.period = 'os'
             WHERE a.settings_json IS NOT NULL",
        )?;
        let rows = statement.query_map([ids], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?)))?;
        let mut facts = std::collections::HashMap::new();
        for row in rows {
            let (id, settings, os) = row?;
            if let Ok(settings) = from_json(&settings) {
                facts.insert(id, (settings, os));
            }
        }
        Ok(facts)
    }

    /// One period's statistics for an alpha (`is`, `train`, `test`, `os`, `rn` or `ic`).
    pub fn alpha_metric(&self, alpha_id: &str, period: &str) -> Result<Option<Metrics>> {
        Ok(self
            .read()
            .query_row(
                "SELECT sharpe, fitness, turnover, returns, drawdown, margin, long_count, short_count, pnl
                 FROM alpha_metric WHERE alpha_id = ?1 AND period = ?2",
                [alpha_id, period],
                |r| {
                    Ok(Metrics {
                        sharpe: r.get(0)?,
                        fitness: r.get(1)?,
                        turnover: r.get(2)?,
                        returns: r.get(3)?,
                        drawdown: r.get(4)?,
                        margin: r.get(5)?,
                        long_count: r.get(6)?,
                        short_count: r.get(7)?,
                        pnl: r.get(8)?,
                    })
                },
            )
            .optional()?)
    }

    /// The statuses your mirrored alphas have, most common first (for filters; nothing assumed).
    pub fn alpha_statuses(&self) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT status FROM alpha WHERE status IS NOT NULL GROUP BY status ORDER BY COUNT(*) DESC, status",
        )?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    pub fn alpha_count(&self) -> Result<i64> {
        Ok(self
            .read()
            .query_row("SELECT COUNT(*) FROM alpha", [], |r| r.get(0))?)
    }

    /// How many alphas the filter matches (its limit and offset aside).
    pub fn alphas_matching(&self, f: &AlphaFilter) -> Result<i64> {
        let (conditions, args) = alpha_conditions(f)?;
        Ok(self.read().query_row(
            &format!(
                "SELECT COUNT(*) FROM alpha a LEFT JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
                 WHERE 1 = 1{conditions}"
            ),
            params_from_iter(args),
            |r| r.get(0),
        )?)
    }

    /// Lists alphas with their in-sample metrics. Every filter runs in SQL.
    pub fn alphas(&self, f: &AlphaFilter) -> Result<Vec<AlphaRow>> {
        let mut sql = String::from(
            "SELECT a.alpha_id, a.type, a.region, a.delay, a.universe, a.neutralization, a.code, a.status,
                    a.date_created, a.name, a.tags_json, a.family_hash,
                    m.alpha_id IS NOT NULL, m.sharpe, m.fitness, m.turnover, m.returns, m.drawdown, m.margin,
                    m.long_count, m.short_count, m.pnl, a.selection, a.combo, a.date_submitted, a.color,
                    a.category, json_extract(a.raw_json, '$.regular.description'),
                    json_extract(a.raw_json, '$.regular.operatorCount')
             FROM alpha a LEFT JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
             WHERE 1 = 1",
        );
        let (conditions, args) = alpha_conditions(f)?;
        sql.push_str(&conditions);
        sql.push_str(match f.order {
            AlphaOrder::Newest => " ORDER BY a.date_created DESC, a.alpha_id",
            AlphaOrder::Oldest => " ORDER BY a.date_created ASC, a.alpha_id",
            AlphaOrder::SharpeDesc => " ORDER BY m.sharpe IS NULL, m.sharpe DESC, m.fitness IS NULL, m.fitness DESC, m.turnover IS NULL, m.turnover ASC, a.date_created DESC, a.alpha_id",
            AlphaOrder::FitnessDesc => " ORDER BY m.fitness IS NULL, m.fitness DESC, m.sharpe IS NULL, m.sharpe DESC, m.turnover IS NULL, m.turnover ASC, a.date_created DESC, a.alpha_id",
        });
        sql.push_str(&format!(
            " LIMIT {} OFFSET {}",
            f.limit.unwrap_or(500).min(10_000),
            f.offset.unwrap_or(0)
        ));

        let conn = self.read();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(args), |r| {
                let has_metrics: bool = r.get(12)?;
                Ok((
                    AlphaRow {
                        alpha_id: r.get(0)?,
                        kind: r.get(1)?,
                        region: r.get(2)?,
                        delay: r.get(3)?,
                        universe: r.get(4)?,
                        neutralization: r.get(5)?,
                        code: r.get(6)?,
                        selection: r.get(22)?,
                        combo: r.get(23)?,
                        status: r.get(7)?,
                        date_created: r.get(8)?,
                        date_submitted: r.get(24)?,
                        name: r.get(9)?,
                        color: r.get(25)?,
                        category: r.get(26)?,
                        description: r.get::<_, Option<String>>(27).ok().flatten(),
                        operator_count: r.get::<_, Option<i64>>(28).ok().flatten(),
                        tags: Vec::new(),
                        family_hash: r.get(11)?,
                        is: has_metrics
                            .then(|| -> rusqlite::Result<Metrics> {
                                Ok(Metrics {
                                    sharpe: r.get(13)?,
                                    fitness: r.get(14)?,
                                    turnover: r.get(15)?,
                                    returns: r.get(16)?,
                                    drawdown: r.get(17)?,
                                    margin: r.get(18)?,
                                    long_count: r.get(19)?,
                                    short_count: r.get(20)?,
                                    pnl: r.get(21)?,
                                })
                            })
                            .transpose()?,
                    },
                    r.get::<_, String>(10)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(mut row, tags)| {
                row.tags = from_json(&tags)?;
                Ok(row)
            })
            .collect()
    }

    /// In-sample Sharpe ratios (annualised, as BRAIN reports them) of every alpha in an expression
    /// family, including alphas simulated outside Pitwall. Feeds the deflated Sharpe ratio.
    pub fn family_is_sharpes(&self, family_hash: &str) -> Result<Vec<f64>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT m.sharpe FROM alpha a JOIN alpha_metric m ON m.alpha_id = a.alpha_id AND m.period = 'is'
             WHERE a.family_hash = ?1 AND m.sharpe IS NOT NULL ORDER BY a.alpha_id",
        )?;
        let rows = stmt
            .query_map([family_hash], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<f64>>>()?;
        Ok(rows)
    }

    /// Alphas whose code has the same canonical hash: the "you already simulated this" check.
    pub fn alphas_with_canonical_hash(&self, canonical_hash: &str) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT alpha_id FROM alpha WHERE canonical_hash = ?1 ORDER BY date_created")?;
        let rows = stmt
            .query_map([canonical_hash], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    pub fn put_checks(&self, alpha_id: &str, checks: &[Check]) -> Result<()> {
        let now = now_ms();
        self.tx(|tx| put_checks_tx(tx, alpha_id, checks, now))
    }

    /// The submission checks BRAIN last reported for an alpha (from its listing or a check run).
    pub fn alpha_checks(&self, alpha_id: &str) -> Result<Vec<CheckRow>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT name, result, limit_value, value, date, fetched_at FROM alpha_check WHERE alpha_id = ?1
             ORDER BY CASE result WHEN 'FAIL' THEN 0 WHEN 'ERROR' THEN 1 WHEN 'WARNING' THEN 2
                      WHEN 'PENDING' THEN 3 ELSE 4 END, name",
        )?;
        let rows = stmt
            .query_map([alpha_id], |r| {
                Ok(CheckRow {
                    name: r.get(0)?,
                    result: r.get(1)?,
                    limit: r.get(2)?,
                    value: r.get(3)?,
                    date: r.get(4)?,
                    fetched_at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Shared eligibility for inbox listings and direct inspection by ID.
    /// Keep the Sharpe, drawdown and recent-history boundaries aligned with the Ladder judge.
    /// Check the saved submission history first, then inspect embedded BRAIN checks.
    const REPAIR_ELIGIBLE: &str = "
        coalesce(a.type, 'REGULAR') = 'REGULAR' AND a.date_submitted IS NULL
        AND upper(coalesce(a.status, '')) NOT IN ('ACTIVE','DECOMMISSIONED','SUBMITTED')
        AND abs(json_extract(a.raw_json, '$.is.sharpe')) >= CASE WHEN a.status = 'UNSUBMITTED' THEN 1.25 ELSE 1.58 END
        AND abs(json_extract(a.raw_json, '$.is.sharpe')) < 5
        AND NOT (abs(json_extract(a.raw_json, '$.is.sharpe')) >= 3
            AND coalesce(abs(json_extract(a.raw_json, '$.is.drawdown')), 1) < 0.01)
        AND NOT EXISTS (SELECT 1 FROM alpha_check AS trailing WHERE trailing.alpha_id = a.alpha_id
            AND upper(trailing.name) = 'LOW_2Y_SHARPE' AND abs(trailing.value) < 0.01)
        AND NOT EXISTS (SELECT 1 FROM json_each(a.raw_json, '$.is.checks') AS trailing
            WHERE upper(json_extract(trailing.value, '$.name')) = 'LOW_2Y_SHARPE'
            AND abs(json_extract(trailing.value, '$.value')) < 0.01
            AND NOT EXISTS (SELECT 1 FROM alpha_check AS saved WHERE saved.alpha_id = a.alpha_id
                AND upper(saved.name) = 'LOW_2Y_SHARPE' AND saved.value IS NOT NULL))
        AND (a.region <> 'CHN' OR (json_extract(a.raw_json, '$.is.returns') > 0 AND json_extract(a.raw_json, '$.is.sharpe') > 0))
        AND NOT EXISTS (SELECT 1 FROM alpha_check AS trust WHERE trust.alpha_id = a.alpha_id
            AND upper(trust.name) LIKE '%NOT%TRUSTED%' AND upper(coalesce(trust.result, '')) NOT IN ('PASS','IGNORE','WAIVED'))
        AND NOT EXISTS (SELECT 1 FROM json_each(a.raw_json, '$.is.checks') AS raw_check
            WHERE upper(json_extract(raw_check.value, '$.name')) LIKE '%NOT%TRUSTED%'
            AND upper(coalesce(json_extract(raw_check.value, '$.result'), '')) NOT IN ('PASS','IGNORE','WAIVED')
            AND NOT EXISTS (SELECT 1 FROM alpha_check AS saved WHERE saved.alpha_id = a.alpha_id
                AND upper(saved.name) = upper(json_extract(raw_check.value, '$.name'))))
    ";

    pub fn repair_eligible(&self, alpha_id: &str) -> Result<bool> {
        let sql = format!("SELECT EXISTS (SELECT 1 FROM alpha AS a WHERE a.alpha_id = ?1 AND {})", Self::REPAIR_ELIGIBLE);
        Ok(self.read().query_row(&sql, [alpha_id], |row| row.get(0))?)
    }

    /// Recent saved failures and warnings for potential candidates.
    pub fn repair_inbox(&self) -> Result<Vec<(String, u32, i64)>> {
        let conn = self.read();
        // Read each sign in index order. A row outside the first 250 of either sign
        // cannot make the global top 250 by absolute Sharpe.
        let ranked_side = |range: &str, direction: &str| format!(
            "SELECT a.alpha_id, m.sharpe FROM alpha_metric AS m INDEXED BY alpha_metric_is_by_sharpe
             CROSS JOIN alpha AS a ON a.alpha_id = m.alpha_id
             WHERE m.period = 'is' AND m.sharpe IS NOT NULL AND {range}
             AND {} AND EXISTS (SELECT 1 FROM alpha_check AS c WHERE c.alpha_id = a.alpha_id
                 AND upper(c.result) IN ('FAIL','WARNING','WARN'))
             ORDER BY m.sharpe {direction} LIMIT 250", Self::REPAIR_ELIGIBLE
        );
        let positive = ranked_side("m.sharpe >= 1.25 AND m.sharpe < 5", "DESC");
        let negative = ranked_side("m.sharpe <= -1.25 AND m.sharpe > -5", "ASC");
        let sql = format!(
            "WITH positive AS ({positive}), negative AS ({negative}), candidates AS (
                SELECT * FROM positive UNION ALL SELECT * FROM negative
             )
             SELECT p.alpha_id,
                (SELECT count(*) FROM alpha_check AS c WHERE c.alpha_id = p.alpha_id AND upper(c.result) IN ('FAIL','WARNING','WARN')),
                (SELECT max(fetched_at) FROM alpha_check AS c WHERE c.alpha_id = p.alpha_id AND upper(c.result) IN ('FAIL','WARNING','WARN')) AS latest
             FROM candidates AS p ORDER BY abs(p.sharpe) DESC, latest DESC, p.alpha_id LIMIT 250"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn failed_check_counts(&self, ids: &[String]) -> Result<Vec<(String, u32)>> {
        let conn = self.read();
        let mut stmt = conn.prepare("SELECT count(*) FROM alpha_check WHERE alpha_id = ?1 AND upper(result) = 'FAIL'")?;
        let mut counts = Vec::new();
        for id in ids {
            let count = stmt.query_row([id], |row| row.get::<_, u32>(0))?;
            if count > 0 { counts.push((id.clone(), count)); }
        }
        Ok(counts)
    }

    /// Mirrors properties BRAIN accepted for an alpha: the columns and the stored BRAIN record.
    pub fn apply_alpha_properties(&self, alpha_id: &str, p: &AlphaProperties) -> Result<()> {
        let raw: String = self
            .conn()
            .query_row(
                "SELECT raw_json FROM alpha WHERE alpha_id = ?1",
                [alpha_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("alpha {alpha_id}")))?;
        let mut v: serde_json::Value = serde_json::from_str(&raw)?;
        let blank = |s: &Option<String>| {
            s.as_ref()
                .map(|x| x.trim().to_string())
                .map(|x| (!x.is_empty()).then_some(x))
        };
        let name = blank(&p.name);
        let color = blank(&p.color).map(|c| c.map(|c| c.to_ascii_uppercase()).filter(|c| c != "NONE"));
        let category = blank(&p.category);
        if let Some(obj) = v.as_object_mut() {
            if let Some(n) = &name {
                obj.insert("name".into(), serde_json::json!(n));
            }
            if let Some(c) = &color {
                obj.insert("color".into(), serde_json::json!(c));
            }
            if let Some(c) = &category {
                obj.insert("category".into(), serde_json::json!(c));
            }
            if let Some(t) = &p.tags {
                obj.insert("tags".into(), serde_json::json!(t));
            }
            if let (Some(d), Some(regular)) = (
                blank(&p.description),
                obj.get_mut("regular").and_then(|r| r.as_object_mut()),
            ) {
                regular.insert("description".into(), serde_json::json!(d));
            }
        }
        self.conn().execute(
            "UPDATE alpha SET
                name = CASE WHEN ?2 THEN ?3 ELSE name END,
                color = CASE WHEN ?4 THEN ?5 ELSE color END,
                category = CASE WHEN ?6 THEN ?7 ELSE category END,
                tags_json = COALESCE(?8, tags_json),
                raw_json = ?9
             WHERE alpha_id = ?1",
            params![
                alpha_id,
                name.is_some(),
                name.clone().flatten(),
                color.is_some(),
                color.clone().flatten(),
                category.is_some(),
                category.clone().flatten(),
                p.tags.as_ref().map(to_json).transpose()?,
                serde_json::to_string(&v)?,
            ],
        )?;
        Ok(())
    }

    /// Every tag on your alphas, most used first.
    pub fn alpha_tags(&self) -> Result<Vec<(String, u32)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT t.value, COUNT(*) FROM alpha a, json_each(a.tags_json) t
             GROUP BY t.value ORDER BY COUNT(*) DESC, t.value",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Stores a correlation for an unordered pair.
    pub fn put_correlation(
        &self,
        a: &str,
        b: &str,
        method: CorrelationMethod,
        value: f64,
        window_end: Option<&str>,
    ) -> Result<()> {
        if a == b {
            return Err(StoreError::Invalid(
                "an alpha's correlation with itself is not stored".into(),
            ));
        }
        if !value.is_finite() || !(-1.0..=1.0).contains(&value) {
            return Err(StoreError::Invalid(format!(
                "correlation {value} is outside [-1, 1]"
            )));
        }
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        self.conn().execute(
            "INSERT INTO correlation (alpha_a, alpha_b, method, value, window_end, computed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (alpha_a, alpha_b, method) DO UPDATE SET value = excluded.value,
                window_end = excluded.window_end, computed_at = excluded.computed_at",
            params![lo, hi, method.as_str(), value, window_end, now_ms()],
        )?;
        Ok(())
    }

    /// Stored correlations of `alpha_id` with others, strongest first: `(other, method, value)`.
    pub fn correlations_of(&self, alpha_id: &str) -> Result<Vec<(String, String, f64)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT CASE WHEN alpha_a = ?1 THEN alpha_b ELSE alpha_a END, method, value
             FROM correlation WHERE alpha_a = ?1 OR alpha_b = ?1 ORDER BY ABS(value) DESC",
        )?;
        let rows = stmt
            .query_map([alpha_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}
/// The filter's conditions (after `WHERE 1 = 1`) and their arguments, for listing and counting.
fn alpha_conditions(f: &AlphaFilter) -> Result<(String, Vec<SqlValue>)> {
    let mut sql = String::new();
    if f.submitted_only {
        sql.push_str(" AND NULLIF(a.date_submitted, '') IS NOT NULL");
    }
    if f.passing_checks {
        sql.push_str(" AND EXISTS (SELECT 1 FROM alpha_check c WHERE c.alpha_id = a.alpha_id AND c.result = 'PASS')
            AND NOT EXISTS (SELECT 1 FROM alpha_check c WHERE c.alpha_id = a.alpha_id
                AND (c.result IS NULL OR c.result NOT IN ('PASS', 'NOT_APPLICABLE')))");
    }
    if f.fast_equity_only {
        sql.push_str(" AND a.type = 'REGULAR' AND NULLIF(trim(a.code), '') IS NOT NULL
            AND json_extract(a.settings_json, '$.instrumentType') = 'EQUITY'
            AND json_extract(a.settings_json, '$.language') = 'FASTEXPR'");
    }
    let mut args: Vec<SqlValue> = Vec::new();
    let mut push = |clause: &str, v: SqlValue| {
        args.push(v);
        sql.push_str(&clause.replace('?', &format!("?{}", args.len())));
    };
    if let Some(v) = &f.kind {
        // Alphas BRAIN returned without a type are regular ones.
        push(
            " AND COALESCE(a.type, 'REGULAR') = ?",
            SqlValue::Text(v.to_ascii_uppercase()),
        );
    }
    if let Some(v) = &f.region {
        push(" AND a.region = ?", SqlValue::Text(v.clone()));
    }
    if let Some(v) = f.delay {
        push(" AND a.delay = ?", SqlValue::Integer(v));
    }
    if let Some(v) = &f.universe {
        push(" AND a.universe = ?", SqlValue::Text(v.clone()));
    }
    if let Some(v) = &f.status {
        push(" AND a.status = ?", SqlValue::Text(v.clone()));
    }
    if let Some(v) = &f.submitted_from {
        push(" AND substr(a.date_submitted, 1, 10) >= ?", SqlValue::Text(v.clone()));
    }
    if let Some(v) = &f.submitted_through {
        push(" AND substr(a.date_submitted, 1, 10) <= ?", SqlValue::Text(v.clone()));
    }
    if let Some(v) = &f.created_from {
        push(" AND a.date_created >= ?", SqlValue::Text(v.clone()));
    }
    if let Some(v) = &f.created_before {
        push(" AND a.date_created < ?", SqlValue::Text(v.clone()));
    }
    if let Some(v) = &f.family_hash {
        push(" AND a.family_hash = ?", SqlValue::Text(v.clone()));
    }
    if let Some(v) = f.min_sharpe {
        push(" AND m.sharpe >= ?", SqlValue::Real(v));
    }
    if let Some(v) = f.min_fitness {
        push(" AND m.fitness >= ?", SqlValue::Real(v));
    }
    if let Some(v) = f.max_turnover {
        push(" AND m.turnover BETWEEN 0 AND ?", SqlValue::Real(v));
    }
    if let Some(v) = &f.code_contains {
        let escaped = v.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        push(
            " AND (a.code LIKE ? ESCAPE '\\' OR a.selection LIKE ? ESCAPE '\\' OR a.combo LIKE ? ESCAPE '\\')",
            SqlValue::Text(format!("%{escaped}%")),
        );
    }
    if let Some(v) = &f.tag {
        push(
            " AND EXISTS (SELECT 1 FROM json_each(a.tags_json) t WHERE t.value = ?)",
            SqlValue::Text(v.clone()),
        );
    }
    if let Some(v) = &f.color {
        push(
            " AND COALESCE(a.color, 'NONE') = ?",
            SqlValue::Text(v.to_ascii_uppercase()),
        );
    }
    if let Some(v) = &f.ids {
        push(
            " AND a.alpha_id IN (SELECT value FROM json_each(?))",
            SqlValue::Text(to_json(v)?),
        );
    }
    if let Some(v) = &f.name_contains {
        let escaped = v.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        push(
            " AND a.name LIKE ? ESCAPE '\\'",
            SqlValue::Text(format!("%{escaped}%")),
        );
    }
    if let Some(v) = &f.search {
        let escaped = v.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
        push(
            " AND (a.alpha_id LIKE ? ESCAPE '\\' OR a.name LIKE ? ESCAPE '\\' OR a.code LIKE ? ESCAPE '\\')",
            SqlValue::Text(format!("%{escaped}%")),
        );
    }
    Ok((sql, args))
}
