//! The result explainer (roadmap 5.8): what a simulated alpha's numbers and BRAIN's checks say, in
//! plain words, and what usually fixes each failing check. The rules always answer; with an AI
//! provider the Analyst adds a diagnosis that may only cite the numbers it was given, and up to
//! three rewrites (another expression, decay or neutralization), each checked like a simulation
//! (compiles here, settings this account may use, never simulated before) before you see it.

use pw_brain::{Alpha, Settings, SimulationKind};
use pw_fx::Catalog;
use pw_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::race::{ManualRequest, Preflight, RaceError};

/// Most rewrites shown.
pub const MAX_REWRITES: usize = 3;

/// One thing the numbers say.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// The check's name (`LOW_SHARPE`…) or the measure (`yearly`, `integrity`, `lint`).
    pub topic: String,
    /// `fail`, `warn` or `ok`.
    pub level: String,
    /// What it measured, in words, with the numbers.
    pub text: String,
    /// What usually helps; empty when nothing needs fixing.
    pub remedy: String,
}

/// A rewrite the Analyst proposed that passed the checks.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rewrite {
    pub expression: String,
    /// The settings to simulate it with (the alpha's, with the decay or neutralization changed).
    pub settings: Settings,
    pub change: String,
    pub why: String,
    pub preflight: Preflight,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Explanation {
    pub alpha_id: String,
    pub expression: String,
    pub settings: Option<Settings>,
    pub findings: Vec<Finding>,
    /// The Analyst's diagnosis; `None` without AI or when it cited numbers it was not given.
    pub diagnosis: Option<String>,
    pub rewrites: Vec<Rewrite>,
    /// Rewrites dropped by the checks.
    pub dropped: usize,
    /// Who explained it (`rules` or the provider and model).
    pub crew: String,
    /// Why there is no AI diagnosis, when there is none.
    pub error: Option<String>,
}

/// What the Analyst answers (`Crew::explain`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiExplanation {
    pub diagnosis: String,
    pub rewrites: Vec<AiRewrite>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiRewrite {
    pub expression: String,
    pub decay: Option<i64>,
    pub neutralization: Option<String>,
    pub change: String,
    pub why: String,
}

fn num(v: &Option<Value>) -> Option<f64> {
    v.as_ref().and_then(|x| {
        x.as_f64()
            .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
    })
}

fn f2(x: Option<f64>) -> String {
    x.map_or("—".into(), |v| format!("{v:.2}"))
}

fn pct(x: Option<f64>) -> String {
    x.map_or("—".into(), |v| format!("{:.1}%", v * 100.0))
}

/// What a failing (or warning) check means and what usually fixes it.
fn check_words(name: &str, value: Option<f64>, limit: Option<f64>) -> (String, &'static str) {
    let measured = match (value, limit) {
        (Some(v), Some(l)) => format!("{v:.3} against the limit {l:.3}"),
        (Some(v), None) => format!("{v:.3}"),
        _ => "as BRAIN reported it".into(),
    };
    let (what, remedy) = match name {
        "LOW_SHARPE" => (
            "In-sample Sharpe below the floor",
            "The signal is weak or noisy: rank or zscore it cross-sectionally, smooth it over a window (ts_mean, ts_decay_exp_window), neutralize by the group its data compares within (industry, subindustry), or pair it with a complementary field from the same dataset. If every year is negative, test the negated signal.",
        ),
        "LOW_FITNESS" => (
            "Fitness below the floor",
            "Fitness grows with Sharpe and returns and falls with turnover: lower the turnover (more decay, longer windows) or lift returns (less truncation, trade only when the signal is strong with trade_when).",
        ),
        "HIGH_TURNOVER" => (
            "Turnover above the ceiling",
            "The positions change too often: add decay, lengthen the windows, smooth with ts_mean or ts_decay_exp_window, or hold positions until the signal moves with hump or trade_when.",
        ),
        "LOW_TURNOVER" => (
            "Turnover below the floor",
            "The positions barely change: shorten the windows, lower the decay, or use changes (ts_delta, ts_rank over a short window) instead of levels.",
        ),
        "CONCENTRATED_WEIGHT" => (
            "Too much weight in a few stocks",
            "Spread the weight: rank or zscore the signal, lower the truncation (0.05 to 0.08), and avoid ratios whose denominator can be near zero.",
        ),
        "LOW_SUB_UNIVERSE_SHARPE" => (
            "Sharpe in the smaller sub-universe below its floor",
            "The result rests on the largest names: neutralize within groups (group_rank, group_neutralize), prefer fields with wide coverage, and check the universe ladder in Robustness.",
        ),
        "SELF_CORRELATION" => (
            "Too correlated with an alpha you submitted",
            "Change the idea, not the parameters: other data, another structure or horizon. The most correlated list shows which alpha it repeats.",
        ),
        "PROD_CORRELATION" => (
            "Too correlated with alphas already in production",
            "The idea is crowded: other data, a less used dataset or a different horizon.",
        ),
        "IS_LADDER_SHARPE" | "LOW_2Y_SHARPE" => (
            "Recent Sharpe below its floor",
            "The signal faded lately: look at Sharpe by year, and prefer data and horizons that still work in the last two years.",
        ),
        "MATCHES_COMPETITION" | "MATCHES_PYRAMID" | "MATCHES_THEMES" => (
            "A theme or competition condition",
            "This is BRAIN's own matching; it changes no score unless the theme requires it.",
        ),
        "UNITS" => (
            "Fields with different units combined",
            "Rank or zscore each field before adding or comparing them.",
        ),
        _ => ("A BRAIN check", "See the check's description on BRAIN's site."),
    };
    (format!("{what}: {measured}"), remedy)
}

/// The rules' findings for a simulated alpha.
pub fn findings(store: &Store, catalog: &dyn Catalog, alpha: &Alpha) -> pw_store::Result<Vec<Finding>> {
    let mut out = Vec::new();
    let is = alpha.in_sample.as_ref();
    for c in is.map(|s| s.checks.as_slice()).unwrap_or_default() {
        let level = match c.result.as_deref().map(str::to_ascii_uppercase).as_deref() {
            Some("FAIL") => "fail",
            Some("WARNING") => "warn",
            _ => continue,
        };
        let (text, remedy) = check_words(&c.name, num(&c.value), num(&c.limit));
        out.push(Finding {
            topic: c.name.clone(),
            level: level.into(),
            text,
            remedy: remedy.into(),
        });
    }
    if let Some(s) = is
        && out.iter().all(|f| f.level != "fail")
    {
        out.push(Finding {
            topic: "statistics".into(),
            level: "ok".into(),
            text: format!(
                "Every check BRAIN reported passes: Sharpe {}, fitness {}, turnover {}, returns {}, drawdown {}",
                f2(s.sharpe),
                f2(s.fitness),
                pct(s.turnover),
                pct(s.returns),
                pct(s.drawdown)
            ),
            remedy: String::new(),
        });
    }
    if let Some(series) = store.series(&alpha.id, pw_sync::pnl::PNL)? {
        let years = pw_store::compare::yearly_sharpe(&series.days, &series.values);
        let judged: Vec<(i32, f64)> = years
            .iter()
            .filter_map(|y| y.sharpe.map(|s| (y.year, s)))
            .collect();
        let negative: Vec<String> = judged
            .iter()
            .filter(|(_, s)| *s < 0.0)
            .map(|(y, s)| format!("{y} ({s:.2})"))
            .collect();
        if !judged.is_empty() {
            let last = judged
                .last()
                .map(|(y, s)| format!("{y} {s:.2}"))
                .unwrap_or_default();
            out.push(Finding {
                topic: "yearly".into(),
                level: if negative.len() * 3 > judged.len() { "warn" } else { "ok" }.into(),
                text: if negative.is_empty() {
                    format!("Positive in all {} years with daily PnL; the latest {last}", judged.len())
                } else {
                    format!(
                        "Negative in {} of {} years: {}; the latest {last}",
                        negative.len(),
                        judged.len(),
                        negative.join(", ")
                    )
                },
                remedy: if negative.len() * 3 > judged.len() {
                    "A signal that loses in many years is fragile: look for the regime it depends on, or a field that works across them.".into()
                } else {
                    String::new()
                },
            });
        }
    }
    if let Some(fi) = store
        .family_integrity(&alpha.id, pw_store::integrity::ASSUMED_IS_DAYS)
        .ok()
        .flatten()
    {
        let weak = fi.deflated < 0.5;
        out.push(Finding {
            topic: "integrity".into(),
            level: if weak { "warn" } else { "ok" }.into(),
            text: format!(
                "Deflated Sharpe {:.3} over {:.1} effective tries in a family of {}",
                fi.deflated, fi.effective_trials, fi.family_size
            ),
            remedy: if weak {
                "Luck alone could explain a result this good after this many tries: file it under a hypothesis and stop varying the same idea.".into()
            } else {
                String::new()
            },
        });
    }
    if let Some(code) = alpha.regular.as_ref().and_then(|c| c.code.as_deref()) {
        let r = pw_fx::check(code, catalog, &pw_fx::CheckOptions::default());
        for d in r
            .diagnostics
            .iter()
            .filter(|d| d.severity == pw_fx::Severity::Warning)
            .take(3)
        {
            out.push(Finding {
                topic: "lint".into(),
                level: "warn".into(),
                text: d.message.clone(),
                remedy: d.help.clone().unwrap_or_default(),
            });
        }
    }
    Ok(out)
}

/// The numbers the Analyst is given (and the only ones its diagnosis may cite).
pub fn facts(alpha: &Alpha, findings: &[Finding]) -> Value {
    let is = alpha.in_sample.as_ref();
    json!({
        "task": "explain",
        "alpha": alpha.id,
        "expression": alpha.regular.as_ref().and_then(|c| c.code.clone()),
        "settings": alpha.settings.as_ref().map(|s| json!({
            "region": s.region, "delay": s.delay, "universe": s.universe,
            "neutralization": s.neutralization, "decay": s.decay, "truncation": s.truncation
        })),
        "inSample": is.map(|s| json!({
            "sharpe": s.sharpe, "fitness": s.fitness, "turnover": s.turnover, "returns": s.returns,
            "drawdown": s.drawdown, "margin": s.margin, "longCount": s.long_count, "shortCount": s.short_count
        })),
        "checks": is.map(|s| s.checks.iter().map(|c| json!({
            "name": c.name, "result": c.result, "value": c.value, "limit": c.limit
        })).collect::<Vec<_>>()),
        "findings": findings.iter().map(|f| json!({"topic": f.topic, "level": f.level, "text": f.text})).collect::<Vec<_>>(),
    })
}

/// Explains a simulated regular alpha in your store.
pub async fn explain(
    store: &Store,
    catalog: &(dyn Catalog + Sync),
    crew: &dyn crate::crew::Crew,
    crew_label: &str,
    alpha_id: &str,
) -> crate::race::Result<Explanation> {
    let alpha = store
        .alpha(alpha_id)
        .map_err(|_| RaceError::Invalid(format!("{alpha_id} is not in your alphas; fetch it first")))?;
    let Some(expression) = alpha.regular.as_ref().and_then(|c| c.code.clone()) else {
        return Err(RaceError::Invalid(
            "only a regular alpha can be explained; a SuperAlpha has the out-of-sample re-run".into(),
        ));
    };
    let findings = findings(store, catalog, &alpha)?;
    let mut out = Explanation {
        alpha_id: alpha_id.to_string(),
        expression: expression.clone(),
        settings: alpha.settings.clone(),
        findings,
        diagnosis: None,
        rewrites: Vec::new(),
        dropped: 0,
        crew: crew_label.to_string(),
        error: None,
    };
    if let Some(why) = crew_label.strip_prefix("rules") {
        let why = why.trim().trim_matches(['(', ')']);
        out.error = Some(if why.is_empty() {
            "no AI provider is connected (Settings → AI & crew); the rules' reading stands".into()
        } else {
            format!("no AI is available: {why}")
        });
        return Ok(out);
    }
    let facts = facts(&alpha, &out.findings);
    let ai = match crew.explain(&facts).await {
        Ok(a) => a,
        Err(e) => {
            out.error = Some(e);
            return Ok(out);
        }
    };
    let mut numbers = Vec::new();
    crate::ai::facts_of(&facts, &mut numbers);
    let diagnosis = ai.diagnosis.trim();
    match crate::ai::numbers_ok(diagnosis, &numbers) {
        Ok(()) if !diagnosis.is_empty() => out.diagnosis = Some(diagnosis.to_string()),
        Ok(()) => out.error = Some("the Analyst answered without a diagnosis".into()),
        Err(e) => out.error = Some(format!("the Analyst's diagnosis was dropped: {e}")),
    }
    let Some(base) = alpha.settings.clone() else {
        out.dropped = ai.rewrites.len();
        return Ok(out);
    };
    for r in ai.rewrites.iter().take(MAX_REWRITES * 2) {
        if out.rewrites.len() >= MAX_REWRITES {
            break;
        }
        let expr = r.expression.trim();
        let mut settings = base.clone();
        if let Some(d) = r.decay {
            settings.decay = d.clamp(0, 512) as u32;
        }
        if let Some(n) = r
            .neutralization
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            settings.neutralization = n.to_ascii_uppercase();
        }
        let written = if expr.is_empty() {
            expression.clone()
        } else {
            expr.to_string()
        };
        let request = ManualRequest {
            expression: pw_fx::complete_keywords(&written, catalog).unwrap_or(written),
            settings: settings.clone(),
            label: None,
            hypothesis_id: None,
            kind: SimulationKind::Regular,
            selection: None,
            combo: None,
        };
        let preflight = crate::race::preflight(store, catalog, &request)?;
        let cited = crate::ai::numbers_ok(&r.why, &numbers).is_ok();
        let meant =
            pw_fx::check(&request.expression, catalog, &pw_fx::CheckOptions::default()).fit_to_draft();
        if !preflight.simulatable
            || !meant
            || preflight.duplicate.is_some()
            || !preflight.settings_problems.is_empty()
            || !cited
        {
            out.dropped += 1;
            continue;
        }
        out.rewrites.push(Rewrite {
            expression: request.expression,
            settings,
            change: r.change.trim().to_string(),
            why: r.why.trim().to_string(),
            preflight,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(checks: Value) -> Alpha {
        serde_json::from_value(json!({
            "id": "A1", "type": "REGULAR", "status": "UNSUBMITTED",
            "settings": {
                "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000", "delay": 1, "decay": 4,
                "neutralization": "SUBINDUSTRY", "truncation": 0.08, "pasteurization": "ON",
                "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
            },
            "regular": {"code": "rank(close)"},
            "is": {"sharpe": 0.9, "fitness": 0.6, "turnover": 0.82, "returns": 0.05, "drawdown": 0.11, "checks": checks}
        }))
        .unwrap()
    }

    #[test]
    fn failing_checks_are_explained_with_their_numbers_and_a_remedy() {
        let store = Store::open_in_memory().unwrap();
        let a = alpha(json!([
            {"name": "LOW_SHARPE", "result": "FAIL", "limit": 1.25, "value": 0.9},
            {"name": "HIGH_TURNOVER", "result": "FAIL", "limit": 0.7, "value": 0.82},
            {"name": "LOW_FITNESS", "result": "PASS", "limit": 1.0, "value": 1.1},
            {"name": "SOMETHING_NEW", "result": "WARNING"}
        ]));
        let f = findings(&store, &pw_fx::NoCatalog, &a).unwrap();
        let sharpe = f.iter().find(|x| x.topic == "LOW_SHARPE").unwrap();
        assert_eq!(sharpe.level, "fail");
        assert!(
            sharpe.text.contains("0.900") && sharpe.text.contains("1.250"),
            "{}",
            sharpe.text
        );
        assert!(!sharpe.remedy.is_empty());
        assert!(
            f.iter()
                .any(|x| x.topic == "HIGH_TURNOVER" && x.remedy.contains("decay"))
        );
        assert!(f.iter().any(|x| x.topic == "SOMETHING_NEW" && x.level == "warn"));
        assert!(
            !f.iter().any(|x| x.topic == "LOW_FITNESS"),
            "a passing check needs no words"
        );
        assert!(!f.iter().any(|x| x.topic == "statistics"), "not all pass");
        let facts = facts(&a, &f);
        assert_eq!(facts["task"], "explain");
        assert_eq!(facts["inSample"]["sharpe"], 0.9);
    }

    /// An Analyst that answers from a script; everything else is the rules'.
    struct Scripted(AiExplanation);

    #[async_trait::async_trait]
    impl crate::crew::Crew for Scripted {
        fn name(&self) -> String {
            "Analyst · test".into()
        }
        async fn plan(
            &self,
            store: &Store,
            intent: &str,
        ) -> pw_store::Result<(crate::spec::MissionPlan, String)> {
            crate::crew::RuleCrew.plan(store, intent).await
        }
        async fn propose(
            &self,
            thread: &str,
            spec: &crate::spec::CampaignSpec,
            archetypes: &[pw_store::knowledge::Archetype],
            fields: &[String],
            n: usize,
        ) -> Vec<crate::crew::Draft> {
            crate::crew::RuleCrew
                .propose(thread, spec, archetypes, fields, n)
                .await
        }
        async fn scrutinize(
            &self,
            spec: &crate::spec::CampaignSpec,
            proposals: &[crate::generator::Proposal],
        ) -> Vec<crate::crew::Verdict> {
            crate::crew::RuleCrew.scrutinize(spec, proposals).await
        }
        async fn refine(
            &self,
            spec: &crate::spec::CampaignSpec,
            candidate: &pw_store::campaigns::Candidate,
            alpha: &Alpha,
        ) -> Vec<crate::crew::Refinement> {
            crate::crew::RuleCrew.refine(spec, candidate, alpha).await
        }
        async fn describe(
            &self,
            candidate: &pw_store::campaigns::Candidate,
            archetype: Option<&pw_store::knowledge::Archetype>,
        ) -> String {
            crate::crew::RuleCrew.describe(candidate, archetype).await
        }
        async fn lessons(&self, store: &Store, campaign_id: &str) -> Vec<crate::crew::LessonDraft> {
            crate::crew::RuleCrew.lessons(store, campaign_id).await
        }
        async fn summarise(&self, store: &Store, mission_id: &str) -> String {
            crate::crew::RuleCrew.summarise(store, mission_id).await
        }
        async fn explain(&self, _facts: &Value) -> Result<AiExplanation, String> {
            Ok(self.0.clone())
        }
    }

    #[tokio::test]
    async fn the_analysts_rewrites_are_checked_and_its_numbers_must_be_in_the_facts() {
        let store = Store::open_in_memory().unwrap();
        let a = alpha(json!([{"name": "HIGH_TURNOVER", "result": "FAIL", "limit": 0.7, "value": 0.82}]));
        store.upsert_alpha(&a, None).unwrap();
        let rewrite = |expression: &str, decay: Option<i64>, why: &str| AiRewrite {
            expression: expression.into(),
            decay,
            neutralization: None,
            change: "smoother".into(),
            why: why.into(),
        };
        let crew = Scripted(AiExplanation {
            diagnosis: "Turnover of 82% is above the 70% ceiling, so the Sharpe of 0.9 is eaten by trading."
                .into(),
            rewrites: vec![
                rewrite("rank(ts_mean(close, 21))", None, "addresses the turnover of 0.82"),
                rewrite("rank(close", None, "does not parse"),
                rewrite("", Some(12), "decay cuts turnover"),
                rewrite("rank(ts_mean(close, 10))", None, "lifts returns by 35%"),
            ],
        });
        let x = explain(&store, &pw_fx::NoCatalog, &crew, "Analyst · test", "A1")
            .await
            .unwrap();
        assert!(x.diagnosis.as_deref().is_some_and(|d| d.contains("82%")), "{x:?}");
        assert_eq!(x.error, None);
        let exprs: Vec<&str> = x.rewrites.iter().map(|r| r.expression.as_str()).collect();
        assert_eq!(
            exprs,
            ["rank(ts_mean(close, 21), rate=2)", "rank(close, rate=2)"],
            "the decay-only rewrite keeps the expression, keywords written out"
        );
        assert_eq!(x.rewrites[1].settings.decay, 12);
        assert_eq!(
            x.dropped, 2,
            "one does not parse, one cites a number it was not given"
        );
        // A diagnosis with a made-up number is dropped, and says why.
        let liar = Scripted(AiExplanation {
            diagnosis: "This would reach a Sharpe of 3.4 with more data.".into(),
            rewrites: Vec::new(),
        });
        let y = explain(&store, &pw_fx::NoCatalog, &liar, "Analyst · test", "A1")
            .await
            .unwrap();
        assert!(
            y.diagnosis.is_none() && y.error.as_deref().is_some_and(|e| e.contains("3.4")),
            "{y:?}"
        );
        // Without a provider the rules' reading stands.
        let z = explain(&store, &pw_fx::NoCatalog, &crate::crew::RuleCrew, "rules", "A1")
            .await
            .unwrap();
        assert!(z.diagnosis.is_none() && z.error.as_deref().is_some_and(|e| e.contains("no AI provider")));
        assert!(z.findings.iter().any(|f| f.topic == "HIGH_TURNOVER"));
    }

    #[test]
    fn a_clean_result_says_so() {
        let store = Store::open_in_memory().unwrap();
        let a = alpha(json!([{"name": "LOW_SHARPE", "result": "PASS", "limit": 1.25, "value": 1.6}]));
        let f = findings(&store, &pw_fx::NoCatalog, &a).unwrap();
        assert!(
            f.iter()
                .any(|x| x.topic == "statistics" && x.level == "ok" && x.text.contains("0.90"))
        );
    }
}
