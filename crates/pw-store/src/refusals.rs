//! Keyword arguments BRAIN refused: remembered so the compiler refuses them before another
//! simulation is spent on them. Also the recent expressions the generator reads to vary its
//! operators.

use serde::{Deserialize, Serialize};

use crate::{Result, Store, now_ms};

const KEY: &str = "fx.refusals";
/// What BRAIN said about operator parameters (required, or by name only).
const PARAMS_KEY: &str = "fx.params";
/// When anything was last learned (so a cached compiler catalog knows to rebuild).
pub(crate) const LEARNED_AT: &str = "fx.learned.at";
/// How BRAIN wants keyword values written (quoted or bare), per operator and keyword.
const QUOTING_KEY: &str = "fx.quoting";
/// The most refusals kept (the oldest go first).
const KEEP: usize = 500;

/// BRAIN said a call must give this parameter of this operator ("Parameter "nth" is required"),
/// and, when `by_name`, that it must be given by name. Learned from this account's own failed
/// simulations: what one account's operators need is never assumed for another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxParam {
    pub operator: String,
    pub param: String,
    #[serde(default)]
    pub by_name: bool,
    pub message: String,
    pub at: i64,
}

/// How BRAIN wants an operator's keyword values written in this account: quoted (`side="long"`)
/// when it read a bare word as an unknown variable, bare when it refused the quoted one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxQuoting {
    pub operator: String,
    pub param: String,
    pub quoted: bool,
    pub message: String,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FxRefusal {
    pub operator: String,
    pub keyword: String,
    /// The value as written (canonical form).
    pub value: String,
    pub message: String,
    pub at: i64,
}

/// One simulation, briefly (for the coverage map).
#[derive(Debug, Clone, PartialEq)]
pub struct TrialBrief {
    pub settings_json: String,
    pub expression: String,
    pub state: String,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
}

impl Store {
    pub fn fx_refusals(&self) -> Result<Vec<FxRefusal>> {
        Ok(match self.meta(KEY)? {
            Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            None => Vec::new(),
        })
    }

    /// Remembers that BRAIN refused `operator(…, keyword=value)` with this message. Returns false
    /// when it was already known.
    pub fn record_fx_refusal(
        &self,
        operator: &str,
        keyword: &str,
        value: &str,
        message: &str,
    ) -> Result<bool> {
        let mut all = self.fx_refusals()?;
        if all
            .iter()
            .any(|r| r.operator == operator && r.keyword == keyword && r.value == value)
        {
            return Ok(false);
        }
        all.push(FxRefusal {
            operator: operator.into(),
            keyword: keyword.into(),
            value: value.into(),
            message: message.chars().take(400).collect(),
            at: now_ms(),
        });
        if all.len() > KEEP {
            let drop = all.len() - KEEP;
            all.drain(..drop);
        }
        self.set_meta(KEY, &serde_json::to_string(&all)?)?;
        self.set_meta(LEARNED_AT, &now_ms().to_string())?;
        Ok(true)
    }

    /// Forgets every remembered refusal and parameter rule (after BRAIN changed an operator, for
    /// example).
    pub fn clear_fx_refusals(&self) -> Result<()> {
        self.set_meta(KEY, "[]")?;
        self.set_meta(PARAMS_KEY, "[]")?;
        self.set_meta(QUOTING_KEY, "[]")?;
        self.set_meta(LEARNED_AT, &now_ms().to_string())
    }

    /// How BRAIN wants keyword values written, per operator and keyword.
    pub fn fx_quoting(&self) -> Result<Vec<FxQuoting>> {
        Ok(match self.meta(QUOTING_KEY)? {
            Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            None => Vec::new(),
        })
    }

    /// Remembers how BRAIN wants `operator`'s `param` values written. Only the first word on it
    /// counts (a later refusal of the other form is a refused value, not a quoting rule). Returns
    /// whether it was new.
    pub fn record_fx_quoting(
        &self,
        operator: &str,
        param: &str,
        quoted: bool,
        message: &str,
    ) -> Result<bool> {
        let mut all = self.fx_quoting()?;
        if all.iter().any(|q| q.operator == operator && q.param == param) {
            return Ok(false);
        }
        all.push(FxQuoting {
            operator: operator.into(),
            param: param.into(),
            quoted,
            message: message.chars().take(400).collect(),
            at: now_ms(),
        });
        self.set_meta(QUOTING_KEY, &serde_json::to_string(&all)?)?;
        self.set_meta(LEARNED_AT, &now_ms().to_string())?;
        Ok(true)
    }

    /// What BRAIN said about operator parameters, oldest first.
    pub fn fx_params(&self) -> Result<Vec<FxParam>> {
        Ok(match self.meta(PARAMS_KEY)? {
            Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            None => Vec::new(),
        })
    }

    /// Remembers that BRAIN requires `operator`'s `param` (by name, when `by_name`). Returns false
    /// when that was already known.
    pub fn record_fx_param(&self, operator: &str, param: &str, by_name: bool, message: &str) -> Result<bool> {
        let mut all = self.fx_params()?;
        if let Some(known) = all
            .iter_mut()
            .find(|p| p.operator == operator && p.param == param)
        {
            if known.by_name || !by_name {
                return Ok(false);
            }
            known.by_name = true;
            known.message = message.chars().take(400).collect();
            known.at = now_ms();
        } else {
            all.push(FxParam {
                operator: operator.into(),
                param: param.into(),
                by_name,
                message: message.chars().take(400).collect(),
                at: now_ms(),
            });
        }
        if all.len() > KEEP {
            let drop = all.len() - KEEP;
            all.drain(..drop);
        }
        self.set_meta(PARAMS_KEY, &serde_json::to_string(&all)?)?;
        self.set_meta(LEARNED_AT, &now_ms().to_string())?;
        Ok(true)
    }

    /// When a refusal or parameter rule was last learned (empty when never): a cached compiler
    /// catalog built before then is out of date.
    /// Marks that what the compiler should know changed (an operator refused or turned on…), so
    /// a cached compiler catalog is built again.
    pub fn touch_fx_learned(&self) -> Result<()> {
        self.set_meta(LEARNED_AT, &now_ms().to_string())
    }

    pub fn fx_learned_at(&self) -> Result<String> {
        Ok(self.meta(LEARNED_AT)?.unwrap_or_default())
    }

    /// Failed simulations whose message mentions one of `words` (any case), newest first: the
    /// trial, its expression and BRAIN's message.
    pub fn failed_trials_mentioning(
        &self,
        words: &[&str],
        limit: u32,
    ) -> Result<Vec<(String, String, String)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT t.id, e.source_text, t.error_json FROM trial t
             JOIN expression e ON e.id = t.expression_id
             WHERE t.state = 'failed' AND t.error_json IS NOT NULL
             ORDER BY t.updated_at DESC LIMIT ?1",
        )?;
        let words: Vec<String> = words.iter().map(|w| w.to_ascii_lowercase()).collect();
        let rows = stmt
            .query_map([limit.saturating_mul(20)], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(id, expr, raw)| {
                let message = serde_json::from_str::<serde_json::Value>(&raw)
                    .ok()
                    .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_string))
                    .unwrap_or(raw);
                let lower = message.to_ascii_lowercase();
                words
                    .iter()
                    .any(|w| lower.contains(w.as_str()))
                    .then_some((id, expr, message))
            })
            .take(limit as usize)
            .collect())
    }

    /// The expressions of the latest simulations (any source), newest first.
    pub fn recent_expressions(&self, limit: u32) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT e.source_text FROM trial t JOIN expression e ON e.id = t.expression_id
             WHERE e.canonical_hash NOT LIKE 'super:%'
             ORDER BY t.created_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map([limit], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// What earlier SuperAlphas were written as (`selection: …\ncombo: …`): simulated ones and
    /// candidates of SuperAlpha campaigns, newest first.
    pub fn super_texts(&self, limit: u32) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT text FROM (
               SELECT e.source_text AS text, t.created_at AS at FROM trial t
               JOIN expression e ON e.id = t.expression_id WHERE e.canonical_hash LIKE 'super:%'
               UNION ALL
               SELECT c.expression, c.created_at FROM candidate c
               JOIN campaign k ON k.id = c.campaign_id WHERE k.kind = 'superalpha'
               UNION ALL
               SELECT 'selection: ' || a.selection || char(10) || 'combo: ' || a.combo, a.synced_at
               FROM alpha a WHERE a.type = 'SUPER' AND a.selection IS NOT NULL AND a.combo IS NOT NULL
             ) ORDER BY at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map([limit], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// Regular simulations since `since` (ms), newest first: settings, expression, state, and
    /// the in-sample Sharpe and fitness of the alpha when it is known.
    pub fn trials_since(&self, since: i64, limit: u32) -> Result<Vec<TrialBrief>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT t.settings_json, e.source_text, t.state, m.sharpe, m.fitness
             FROM trial t JOIN expression e ON e.id = t.expression_id
             LEFT JOIN alpha_metric m ON m.alpha_id = t.alpha_id AND m.period = 'is'
             WHERE t.created_at >= ?1 AND e.canonical_hash NOT LIKE 'super:%'
             ORDER BY t.created_at DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(rusqlite::params![since, limit], |r| {
                Ok(TrialBrief {
                    settings_json: r.get(0)?,
                    expression: r.get(1)?,
                    state: r.get(2)?,
                    sharpe: r.get(3)?,
                    fitness: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The expression text a trial simulated.
    pub fn trial_expression(&self, trial_id: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension as _;
        Ok(self
            .read()
            .query_row(
                "SELECT e.source_text FROM trial t JOIN expression e ON e.id = t.expression_id WHERE t.id = ?1",
                [trial_id],
                |r| r.get(0),
            )
            .optional()?)
    }
}
