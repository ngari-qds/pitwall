//! BRAIN's rules as data (ADR-0008): submission thresholds, hard region rules, settings priors and
//! region notes, each with the title of the BRAIN document it comes from.
//!
//! The rulebook explains and pre-checks; it never decides. BRAIN's `/check` result always wins, and
//! when BRAIN reports a different limit for a check, the entry is reported as stale (see
//! [`Rulebook::stale`]). The default book ships as TOML in this crate; your edits are overrides kept
//! by the app with a reason.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The rulebook that ships with this version.
pub const DEFAULT: &str = include_str!("../rulebook/default.toml");

#[derive(Debug, thiserror::Error)]
pub enum RulebookError {
    #[error("the rulebook does not parse: {0}")]
    Parse(String),
    #[error("no rule {0}")]
    Unknown(String),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    #[serde(rename = ">=")]
    Ge,
    #[serde(rename = ">")]
    Gt,
    #[serde(rename = "<=")]
    Le,
    #[serde(rename = "<")]
    Lt,
}

impl Op {
    pub fn holds(self, value: f64, limit: f64) -> bool {
        match self {
            Op::Ge => value >= limit,
            Op::Gt => value > limit,
            Op::Le => value <= limit,
            Op::Lt => value < limit,
        }
    }

    /// How far a value is on the passing side of the limit (negative when it fails).
    pub fn margin(self, value: f64, limit: f64) -> f64 {
        match self {
            Op::Ge | Op::Gt => value - limit,
            Op::Le | Op::Lt => limit - value,
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Op::Ge => "≥",
            Op::Gt => ">",
            Op::Le => "≤",
            Op::Lt => "<",
        }
    }
}

/// A submission threshold, matched to BRAIN's check of the same name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Threshold {
    pub id: String,
    /// BRAIN's check name, for example `LOW_SHARPE`.
    pub check: String,
    pub op: Op,
    pub value: f64,
    /// Regions it applies to; empty means every region.
    #[serde(default)]
    pub regions: Vec<String>,
    #[serde(default)]
    pub delay: Option<u8>,
    /// Consultants only (`true`), everyone else (`false`), or anyone.
    #[serde(default)]
    pub consultant: Option<bool>,
    pub source: String,
    #[serde(default)]
    pub note: Option<String>,
}

/// A hard rule (L0): never overridden by evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    #[serde(default)]
    pub regions: Vec<String>,
    /// The setting it constrains (`maxTrade`, `delay`, …) or `code`.
    pub setting: String,
    /// The value it requires, when it requires one.
    #[serde(default)]
    pub require: Option<Value>,
    pub text: String,
    pub source: String,
}

/// The neutralization a data category usually wants (L1), first choice first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryPrior {
    pub category: String,
    pub neutralization: Vec<String>,
    pub reason: String,
    pub source: String,
}

/// A documented default for one setting (L1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingPrior {
    pub setting: String,
    pub value: Value,
    #[serde(default)]
    pub low: Option<f64>,
    #[serde(default)]
    pub high: Option<f64>,
    pub reason: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionNote {
    pub regions: Vec<String>,
    pub text: String,
    pub source: String,
}

/// The IS-ladder test: a whole-period floor and pass thresholds for the last N years.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ladder {
    pub fail: f64,
    /// `(years, sharpe)` from 2 years upward; empty means the ladder is not evaluated.
    #[serde(default)]
    pub pass: Vec<(u32, f64)>,
    #[serde(default = "one")]
    pub low_turnover_factor: f64,
    #[serde(default)]
    pub low_turnover_below: f64,
    pub source: String,
    #[serde(default)]
    pub note: Option<String>,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rulebook {
    pub version: String,
    #[serde(default, rename = "threshold")]
    pub thresholds: Vec<Threshold>,
    #[serde(default, rename = "rule")]
    pub rules: Vec<Rule>,
    #[serde(default, rename = "prior")]
    pub priors: Vec<CategoryPrior>,
    #[serde(default, rename = "setting")]
    pub settings: Vec<SettingPrior>,
    #[serde(default, rename = "note")]
    pub notes: Vec<RegionNote>,
    #[serde(default)]
    pub ladder: Option<Ladder>,
}

/// Who and where a rule is evaluated for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub region: String,
    pub delay: u8,
    pub consultant: bool,
}

/// Statistics a pre-check reads (BRAIN's in-sample numbers).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stats {
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
}

/// One threshold evaluated locally, for explanation: BRAIN's own check decides.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreCheck {
    pub id: String,
    pub check: String,
    pub op: Op,
    pub limit: f64,
    pub value: Option<f64>,
    pub pass: Option<bool>,
    /// Distance to the limit on the passing side (negative when failing).
    pub margin: Option<f64>,
    pub source: String,
    pub note: Option<String>,
}

/// A rulebook entry BRAIN contradicts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaleRule {
    pub id: String,
    pub check: String,
    pub rulebook: f64,
    pub brain: f64,
}

/// One edit of the rulebook: a threshold's value (`id`), a setting prior's value (`setting:NAME`),
/// or a category's neutralizations (`prior:CATEGORY`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Override {
    pub id: String,
    pub value: Value,
}

const EPS: f64 = 1e-9;

fn applies(regions: &[String], region: &str) -> bool {
    regions.is_empty() || regions.iter().any(|r| r.eq_ignore_ascii_case(region))
}

impl Rulebook {
    pub fn parse(text: &str) -> Result<Self, RulebookError> {
        let book: Rulebook = toml::from_str(text).map_err(|e| RulebookError::Parse(e.to_string()))?;
        book.validate()?;
        Ok(book)
    }

    /// The rulebook this version ships with.
    pub fn default_book() -> Self {
        Self::parse(DEFAULT).unwrap_or_else(|_| Rulebook {
            version: "empty".into(),
            thresholds: Vec::new(),
            rules: Vec::new(),
            priors: Vec::new(),
            settings: Vec::new(),
            notes: Vec::new(),
            ladder: None,
        })
    }

    pub fn to_toml(&self) -> Result<String, RulebookError> {
        toml::to_string_pretty(self).map_err(|e| RulebookError::Parse(e.to_string()))
    }

    fn validate(&self) -> Result<(), RulebookError> {
        let mut ids = std::collections::BTreeSet::new();
        for t in &self.thresholds {
            if !t.value.is_finite() {
                return Err(RulebookError::Invalid(format!(
                    "{}: the value is not a number",
                    t.id
                )));
            }
            if !ids.insert(t.id.as_str()) {
                return Err(RulebookError::Invalid(format!("{} appears twice", t.id)));
            }
        }
        for r in &self.rules {
            if !ids.insert(r.id.as_str()) {
                return Err(RulebookError::Invalid(format!("{} appears twice", r.id)));
            }
        }
        Ok(())
    }

    /// Applies your edits, in order. Unknown ids are refused so a typo never goes unnoticed.
    pub fn apply(&mut self, overrides: &[Override]) -> Result<(), RulebookError> {
        for o in overrides {
            if let Some(name) = o.id.strip_prefix("setting:") {
                let s = self
                    .settings
                    .iter_mut()
                    .find(|s| s.setting == name)
                    .ok_or_else(|| RulebookError::Unknown(o.id.clone()))?;
                s.value = o.value.clone();
            } else if let Some(cat) = o.id.strip_prefix("prior:") {
                let list: Vec<String> = serde_json::from_value(o.value.clone()).map_err(|_| {
                    RulebookError::Invalid(format!("{}: give a list of neutralizations", o.id))
                })?;
                match self.priors.iter_mut().find(|p| p.category == cat) {
                    Some(p) => p.neutralization = list,
                    None => self.priors.push(CategoryPrior {
                        category: cat.into(),
                        neutralization: list,
                        reason: "Your own prior.".into(),
                        source: "You".into(),
                    }),
                }
            } else {
                let t = self
                    .thresholds
                    .iter_mut()
                    .find(|t| t.id == o.id)
                    .ok_or_else(|| RulebookError::Unknown(o.id.clone()))?;
                t.value = o
                    .value
                    .as_f64()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| RulebookError::Invalid(format!("{}: give a number", o.id)))?;
            }
        }
        Ok(())
    }

    /// The threshold that applies for each check in a context: the most specific match wins
    /// (region over consultant over delay).
    pub fn thresholds_for(&self, ctx: &Context) -> Vec<&Threshold> {
        let mut best: Vec<(&Threshold, u8)> = Vec::new();
        for t in &self.thresholds {
            let ok = applies(&t.regions, &ctx.region)
                && t.delay.is_none_or(|d| d == ctx.delay)
                && t.consultant.is_none_or(|c| c == ctx.consultant);
            if !ok {
                continue;
            }
            let score = u8::from(!t.regions.is_empty()) * 4
                + u8::from(t.consultant.is_some()) * 2
                + u8::from(t.delay.is_some());
            // Two thresholds on one check in opposite directions (turnover min and max) both stand.
            let side = matches!(t.op, Op::Ge | Op::Gt);
            match best
                .iter_mut()
                .find(|(b, _)| b.check == t.check && matches!(b.op, Op::Ge | Op::Gt) == side)
            {
                Some(slot) if slot.1 < score => *slot = (t, score),
                Some(_) => {}
                None => best.push((t, score)),
            }
        }
        best.into_iter().map(|(t, _)| t).collect()
    }

    /// Evaluates the thresholds that apply on BRAIN's in-sample numbers, for explanation.
    pub fn precheck(&self, ctx: &Context, stats: &Stats) -> Vec<PreCheck> {
        self.thresholds_for(ctx)
            .into_iter()
            .map(|t| {
                let value = match t.check.as_str() {
                    "LOW_SHARPE" => stats.sharpe,
                    "LOW_FITNESS" => stats.fitness,
                    "HIGH_TURNOVER" | "LOW_TURNOVER" => stats.turnover,
                    _ => None,
                };
                PreCheck {
                    id: t.id.clone(),
                    check: t.check.clone(),
                    op: t.op,
                    limit: t.value,
                    pass: value.map(|v| t.op.holds(v, t.value)),
                    margin: value.map(|v| t.op.margin(v, t.value)),
                    value,
                    source: t.source.clone(),
                    note: t.note.clone(),
                }
            })
            .collect()
    }

    /// The entry BRAIN contradicts, if it does: BRAIN reported `limit` for `check` in this context.
    pub fn stale(&self, ctx: &Context, check: &str, limit: f64) -> Option<StaleRule> {
        self.thresholds_for(ctx)
            .into_iter()
            .filter(|t| t.check == check)
            .find(|t| {
                (t.value - limit).abs() > EPS * t.value.abs().max(1.0) && (t.value - limit).abs() > 1e-6
            })
            .map(|t| StaleRule {
                id: t.id.clone(),
                check: t.check.clone(),
                rulebook: t.value,
                brain: limit,
            })
    }

    /// Hard rules for a region.
    pub fn rules_for(&self, region: &str) -> Vec<&Rule> {
        self.rules
            .iter()
            .filter(|r| applies(&r.regions, region))
            .collect()
    }

    pub fn notes_for(&self, region: &str) -> Vec<&RegionNote> {
        self.notes
            .iter()
            .filter(|n| n.regions.iter().any(|r| r.eq_ignore_ascii_case(region)))
            .collect()
    }

    /// The neutralization prior for a data category (BRAIN's category ids, any case).
    pub fn prior_for(&self, category: &str) -> Option<&CategoryPrior> {
        let c = category.to_ascii_lowercase().replace(['-', '_', ' '], "");
        self.priors
            .iter()
            .find(|p| p.category.to_ascii_lowercase().replace(['-', '_', ' '], "") == c)
    }

    pub fn setting(&self, name: &str) -> Option<&SettingPrior> {
        self.settings.iter().find(|s| s.setting == name)
    }

    /// The IS ladder, when thresholds are filled in.
    pub fn ladder(&self) -> Option<&Ladder> {
        self.ladder.as_ref().filter(|l| !l.pass.is_empty())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    fn ctx(region: &str, delay: u8, consultant: bool) -> Context {
        Context {
            region: region.into(),
            delay,
            consultant,
        }
    }

    #[test]
    fn the_default_book_parses_and_round_trips() {
        let book = Rulebook::parse(DEFAULT).unwrap();
        assert!(book.thresholds.len() >= 10);
        assert!(book.thresholds.iter().all(|t| !t.source.is_empty()));
        let again = Rulebook::parse(&book.to_toml().unwrap()).unwrap();
        assert_eq!(again, book);
        assert!(book.ladder().is_none(), "the ladder ships empty");
    }

    #[test]
    fn the_most_specific_threshold_applies() {
        let book = Rulebook::default_book();
        let sharpe = |c: &Context| {
            book.thresholds_for(c)
                .into_iter()
                .find(|t| t.check == "LOW_SHARPE")
                .unwrap()
                .value
        };
        assert_eq!(sharpe(&ctx("USA", 1, false)), 1.25);
        assert_eq!(sharpe(&ctx("USA", 1, true)), 1.58);
        assert_eq!(sharpe(&ctx("CHN", 1, true)), 2.08);
        assert_eq!(sharpe(&ctx("USA", 0, false)), 2.0);
        // Turnover keeps both its floor and its ceiling; India's ceiling is lower.
        let turnover: Vec<f64> = book
            .thresholds_for(&ctx("IND", 1, false))
            .into_iter()
            .filter(|t| t.check.ends_with("TURNOVER"))
            .map(|t| t.value)
            .collect();
        assert_eq!(turnover.len(), 2);
        assert!(turnover.contains(&0.4) && turnover.contains(&0.01));
    }

    #[test]
    fn prechecks_explain_and_staleness_is_found() {
        let book = Rulebook::default_book();
        let c = ctx("USA", 1, false);
        let p = book.precheck(
            &c,
            &Stats {
                sharpe: Some(1.1),
                fitness: Some(1.2),
                turnover: Some(0.3),
            },
        );
        let s = p.iter().find(|x| x.check == "LOW_SHARPE").unwrap();
        assert_eq!(s.pass, Some(false));
        assert!((s.margin.unwrap() + 0.15).abs() < 1e-9);
        assert!(book.stale(&c, "LOW_SHARPE", 1.25).is_none());
        let st = book.stale(&c, "LOW_SHARPE", 1.3).unwrap();
        assert_eq!((st.rulebook, st.brain), (1.25, 1.3));
    }

    #[test]
    fn overrides_change_values_and_refuse_unknown_ids() {
        let mut book = Rulebook::default_book();
        book.apply(&[
            Override {
                id: "sharpe.d1".into(),
                value: json!(1.3),
            },
            Override {
                id: "setting:truncation".into(),
                value: json!(0.05),
            },
            Override {
                id: "prior:option".into(),
                value: json!(["MARKET"]),
            },
        ])
        .unwrap();
        assert_eq!(
            book.thresholds
                .iter()
                .find(|t| t.id == "sharpe.d1")
                .unwrap()
                .value,
            1.3
        );
        assert_eq!(book.setting("truncation").unwrap().value, json!(0.05));
        assert_eq!(book.prior_for("Option").unwrap().neutralization, ["MARKET"]);
        assert!(
            book.apply(&[Override {
                id: "nope".into(),
                value: json!(1)
            }])
            .is_err()
        );
        assert!(
            book.apply(&[Override {
                id: "sharpe.d1".into(),
                value: json!("x")
            }])
            .is_err()
        );
        assert_eq!(
            book.rules_for("JPN")
                .iter()
                .filter(|r| r.setting == "maxTrade")
                .count(),
            1
        );
        assert!(book.rules_for("USA").iter().all(|r| r.setting != "maxTrade"));
        assert!(!book.notes_for("EUR").is_empty());
    }
}
