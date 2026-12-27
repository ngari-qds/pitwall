//! The research kernel's method registry: one catalogue of every way Pitwall creates, reworks,
//! judges and learns from alphas — the deterministic (rules) methods and the AI-crew ones. It is the
//! single source of truth the UI reads to show what the system can do, and the place a new method is
//! declared. Adding a method is one row here; nothing else needs to know the list.

use std::collections::HashSet;

use serde::Serialize;

/// Where the ids of the methods you turned off are kept (the store's `meta` table, a JSON list).
pub const DISABLED_KEY: &str = "methods.disabled";

/// Where a method acts in the research loop.
pub mod stage {
    pub const GENERATE: &str = "generate";
    pub const REWORK: &str = "rework";
    pub const JUDGE: &str = "judge";
    pub const LEARN: &str = "learn";
}

/// Whether a method is deterministic or needs an AI provider.
pub mod kind {
    pub const RULES: &str = "rules";
    pub const AI: &str = "ai";
}

/// One method of the research kernel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Method {
    /// Stable id (`group.name`).
    pub id: &'static str,
    pub name: &'static str,
    /// One line, for the list.
    pub summary: &'static str,
    /// A sentence or two: what it does and when it is used.
    pub detail: &'static str,
    /// `rules` or `ai`.
    pub kind: &'static str,
    /// `generate`, `rework`, `judge` or `learn`.
    pub stage: &'static str,
    /// Whether you may turn it off. Generating and reworking methods may be; the judging and
    /// learning ones are the safety net every result passes through, so they always run.
    pub toggleable: bool,
}

const fn m(
    id: &'static str,
    name: &'static str,
    kind: &'static str,
    stage: &'static str,
    summary: &'static str,
    detail: &'static str,
) -> Method {
    // `judge` and `learn` start with letters no other stage does (a const fn cannot compare strs).
    // An AI method is never core: it only runs with a provider, so you may always turn it off.
    let core = matches!(stage.as_bytes()[0], b'j' | b'l') && kind.as_bytes()[0] != b'a';
    Method {
        id,
        name,
        summary,
        detail,
        kind,
        stage,
        toggleable: !core,
    }
}

/// The methods you turned off (only ones that may be: an unknown or core id in the stored list is
/// ignored, so a stale entry can never switch off a safety check).
pub fn disabled(store: &pw_store::Store) -> HashSet<String> {
    store
        .meta(DISABLED_KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|id| METHODS.iter().any(|m| m.id == id && m.toggleable))
        .collect()
}

/// Turns a method on or off and returns the ids now off, sorted.
pub fn set_enabled(store: &pw_store::Store, id: &str, on: bool) -> pw_store::Result<Vec<String>> {
    let Some(method) = METHODS.iter().find(|m| m.id == id) else {
        return Err(pw_store::StoreError::NotFound(format!("method {id}")));
    };
    if !method.toggleable {
        return Err(pw_store::StoreError::Refused(format!(
            "{} always runs: results are judged and learned from by it",
            method.name
        )));
    }
    let mut off = disabled(store);
    if on {
        off.remove(id);
    } else {
        off.insert(id.to_string());
    }
    let mut list: Vec<String> = off.into_iter().collect();
    list.sort();
    store.set_meta(DISABLED_KEY, &serde_json::to_string(&list)?)?;
    Ok(list)
}

/// Every method the kernel has, in reading order (generate, then rework, judge, learn).
pub const METHODS: &[Method] = &[
    // ---- Generate (rules) ----
    m(
        "gen.templates",
        "Templates",
        kind::RULES,
        stage::GENERATE,
        "Fill a proven shape with your data",
        "Alpha templates (and SuperAlpha selection templates) expanded over the fields and variables you choose — many alphas from one idea.",
    ),
    m(
        "gen.grammar.nesting",
        "Nesting",
        kind::RULES,
        stage::GENERATE,
        "Operators wrapped inside one another",
        "The operator grammar nests transforms (inside-out), each parameter filled by its own rule, lookbacks turning through the field's cadence.",
    ),
    m(
        "gen.grammar.arithmetic",
        "Arithmetic",
        kind::RULES,
        stage::GENERATE,
        "Signals combined by + − × ÷",
        "The grammar joins two signals arithmetically — a product, a difference, one tilting another — not just a single nested chain.",
    ),
    m(
        "gen.grammar.transform",
        "Transform",
        kind::RULES,
        stage::GENERATE,
        "A single series put through one operator",
        "The simplest shape: one field through one operator in the form its signature allows, lookbacks by cadence.",
    ),
    m(
        "gen.grammar.logic",
        "Logic / events",
        kind::RULES,
        stage::GENERATE,
        "Trade only on eventful days",
        "Conditional shapes (`trade_when`): hold a signal, entered and exited on a second quantity's moves.",
    ),
    m(
        "gen.regime",
        "Regime-conditioned",
        kind::RULES,
        stage::GENERATE,
        "A signal that flips with its own volatility regime",
        "One signal followed while the instrument is calm and faded when its volatility is high against its own past year (`if_else(ts_rank(ts_std_dev(x, w), 252) > t, -s, s)`).",
    ),
    m(
        "gen.seasonality",
        "Seasonality",
        kind::RULES,
        stage::GENERATE,
        "What this time of year did before",
        "Year-over-year growth of a positive quantity, the same quarter a year earlier for slow data, or the coming month's average in each of the last two years for a return — through `ts_delay`.",
    ),
    m(
        "gen.pairspread",
        "Pair spread",
        kind::RULES,
        stage::GENERATE,
        "Relative value between two related fields",
        "Two quantities ranked so they compare, the gap between them measured against its own history (`ts_zscore`) and traded back toward its norm.",
    ),
    m(
        "gen.risk-adjusted-drift",
        "Risk-adjusted drift",
        kind::RULES,
        stage::GENERATE,
        "Directional move scaled by its historical variation",
        "Divides recent change by longer-window variation and ranks the result across instruments. An alternate pipeline backfills gaps and bounds the normalised signal when those operators are available.",
    ),
    m(
        "gen.lagged-innovation",
        "Surprise versus prior history",
        kind::RULES,
        stage::GENERATE,
        "New information relative to an earlier baseline",
        "Scales a field's deviation from its previous mean by prior volatility. Available to the shared Workbench and Campaign generator.",
    ),
    m(
        "gen.relative-acceleration",
        "Relative acceleration",
        kind::RULES,
        stage::GENERATE,
        "Short versus long change in a relative rank",
        "Compares short and long daily change rates in the spread between two cross-sectional ranks.",
    ),
    m(
        "gen.mutation",
        "Mutation",
        kind::RULES,
        stage::GENERATE,
        "A known expression varied",
        "Takes an expression that worked and varies it — swapped operators, moved windows, other fields — following each operator's rules.",
    ),
    m(
        "gen.ladder",
        "Operator Ladder",
        kind::RULES,
        stage::GENERATE,
        "Fields through every operator, rung by rung",
        "Rung 0 runs your fields through every operator; the best are wrapped again each rung until a target, the budget, or a rung that improves nothing.",
    ),
    m(
        "gen.combos",
        "SuperAlpha combos",
        kind::RULES,
        stage::GENERATE,
        "Weighting programs from generate_stats",
        "Fresh, non-repeating combo expressions — a series through a measure, made positive, divided by a risk spread — spread across BRAIN's operators.",
    ),
    m(
        "gen.selections",
        "SuperAlpha selections",
        kind::RULES,
        stage::GENERATE,
        "Which of your alphas a SuperAlpha picks",
        "Selection filters written from your record and the vocabulary (self or non-self), drawn so fields spread, skeletons not written before skipped.",
    ),
    // ---- Rework (rules) ----
    m(
        "rework.decorrelate",
        "Decorrelate rewrites",
        kind::RULES,
        stage::REWORK,
        "The same idea distributed differently",
        "Against its own history, within groups, another shape across stocks, its data's common part removed, another horizon, eventful days only — each reading only the alpha's own data.",
    ),
    m(
        "rework.wrap",
        "Wrap to cut turnover / drawdown",
        kind::RULES,
        stage::REWORK,
        "The whole alpha inside a taming operator",
        "Wraps an alpha in the operators that lower turnover or drawdown, reruns it, and keeps what still trades well.",
    ),
    m(
        "rework.genetic",
        "Genetic operator swaps",
        kind::RULES,
        stage::REWORK,
        "Operators replaced by ones that fit",
        "Replaces one operator or all, with others of the same shape, keywords as each rule says — one offspring per change or all at once.",
    ),
    m(
        "rework.datafield",
        "Datafield engineering",
        kind::RULES,
        stage::REWORK,
        "The structure carried onto other fields",
        "Keeps an alpha's structure and swaps its field for others of the same kind — one offspring per field, the same idea on fresh data.",
    ),
    m(
        "rework.settings",
        "Settings sweep",
        kind::RULES,
        stage::REWORK,
        "The alpha as it is, other settings",
        "Reruns an alpha in other universes and neutralizations of its region to find where it is strongest.",
    ),
    m(
        "rework.negation",
        "Negation",
        kind::RULES,
        stage::REWORK,
        "A backwards alpha turned forwards",
        "Ranks by absolute metrics and applies the sign, so a strong-but-negative alpha is kept as its negation.",
    ),
    m(
        "rework.transfer",
        "Cross-region transfer",
        kind::RULES,
        stage::REWORK,
        "An alpha carried to another region",
        "Takes an alpha that works in one region and re-expresses it on another region's equivalent fields.",
    ),
    // ---- Judge (rules) ----
    m(
        "judge.gates",
        "Quality gates",
        kind::RULES,
        stage::JUDGE,
        "Sharpe, fitness, turnover, drawdown bars",
        "Every candidate is held to BRAIN's bars — Sharpe, fitness, a turnover band, and a drawdown that stays below the returns — before it counts.",
    ),
    m(
        "judge.reliability",
        "Reliability guard",
        kind::RULES,
        stage::JUDGE,
        "Trust the result, repair by failure",
        "Results that cannot be trusted are set aside; failures are diagnosed and repaired by their cause, with a graded reward and later outcomes credited back.",
    ),
    m(
        "judge.brain",
        "BRAIN's own checks",
        kind::RULES,
        stage::JUDGE,
        "The platform's submission checks",
        "Runs BRAIN's own checks and correlations on candidates that pass the other bars, to see exactly what each would fail.",
    ),
    m(
        "judge.robustness",
        "Robustness",
        kind::RULES,
        stage::JUDGE,
        "Plateau, ablation, rank, transfer",
        "Stress tests a candidate — plateau and ablation of its parts, a rank test, out-of-sample transfer — before you submit it.",
    ),
    m(
        "judge.diversity",
        "Inner correlation",
        kind::RULES,
        stage::JUDGE,
        "Prefer a diverse book",
        "Osmosis tie-breaks near-equal allocations by lower inner correlation, so the book is diverse, not just high-Sharpe.",
    ),
    // ---- Learn (rules) ----
    m(
        "learn.record",
        "Learning kernel",
        kind::RULES,
        stage::LEARN,
        "What helped and what hurt, per region",
        "Every simulated offspring is compared with its parent; the operator changes that improved a metric (and those that hurt) are recorded by region and data category.",
    ),
    m(
        "learn.coverage",
        "Coverage intelligence",
        kind::RULES,
        stage::LEARN,
        "Where the free ground is",
        "Reads dataset coverage and your record to recommend fields no one uses yet (0 users / 0 alphas), which cost no simulations.",
    ),
    // ---- AI crew (needs a provider; off under rules-only mode) ----
    m(
        "ai.draft",
        "AI drafting",
        kind::AI,
        stage::GENERATE,
        "The crew writes candidates",
        "With a provider connected and AI-assisted mode on, the Pit Crew drafts expressions alongside the rules, split across the structure classes.",
    ),
    m(
        "ai.review",
        "AI review",
        kind::AI,
        stage::JUDGE,
        "The crew scores and critiques",
        "The crew reviews candidates and results, explaining what it would keep or change — the rules remain the deterministic fallback.",
    ),
    m(
        "ai.hypothesis",
        "AI hypotheses",
        kind::AI,
        stage::LEARN,
        "An idea behind an orphan alpha",
        "For a potential alpha with no hypothesis, the crew reads its expression and writes one, saved for resimulation and improvement.",
    ),
    m(
        "ai.direction",
        "AI direction",
        kind::AI,
        stage::GENERATE,
        "Where to look next",
        "The crew picks a research direction — a pyramid or category to fill — and hands a field shortlist to the deterministic generators.",
    ),
];

/// The whole catalogue (owned), for returning across the IPC boundary.
pub fn catalog() -> Vec<Method> {
    METHODS.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_is_well_formed() {
        assert!(METHODS.len() >= 20, "the kernel should list many methods");
        // Ids are unique.
        let mut ids: Vec<&str> = METHODS.iter().map(|x| x.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), METHODS.len(), "method ids must be unique");
        // Every method has a valid kind and stage.
        for x in METHODS {
            assert!(
                [kind::RULES, kind::AI].contains(&x.kind),
                "{} has a bad kind",
                x.id
            );
            assert!(
                [stage::GENERATE, stage::REWORK, stage::JUDGE, stage::LEARN].contains(&x.stage),
                "{} has a bad stage",
                x.id
            );
            assert!(!x.name.is_empty() && !x.summary.is_empty() && !x.detail.is_empty());
        }
        // There are methods of every stage, and both kinds.
        for s in [stage::GENERATE, stage::REWORK, stage::JUDGE, stage::LEARN] {
            assert!(METHODS.iter().any(|m| m.stage == s), "no method for stage {s}");
        }
        assert!(METHODS.iter().any(|m| m.kind == kind::AI));
        assert!(METHODS.iter().any(|m| m.kind == kind::RULES));
    }
}
