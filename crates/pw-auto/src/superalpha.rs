//! SuperAlphas the way BRAIN builds them, step by step: selection templates expanded over the
//! values you give, a count of the alphas each selection picks (asked of BRAIN, no simulation
//! spent), and the grid of selections × combos × universes × neutralizations to simulate.
//!
//! A SuperAlpha combines your existing alphas: the selection picks them by their properties (not by
//! data fields) and the combo weights them. BRAIN never multi-simulates them and runs at most three
//! at once; the queue enforces both.

use std::collections::{BTreeMap, BTreeSet};

use pw_brain::{Fetch, SelectionQuery, Settings, SimulationKind};
use pw_governor::Governor;
use pw_session::SessionManager;
use serde::{Deserialize, Serialize};

use crate::race::ManualRequest;

/// A selection under this many alphas makes a thin SuperAlpha; the lab marks it not usable.
pub const MIN_COMPONENTS: u32 = 10;
/// Selections counted per request at most (each count is one call to BRAIN).
pub const MAX_COUNTS: usize = 60;
/// How long BRAIN gets to count one selection.
pub const COUNT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(40);
/// How long counting a list of selections may take in all.
pub const COUNT_DEADLINE: std::time::Duration = std::time::Duration::from_secs(180);
/// Expressions one expansion makes at most.
pub const MAX_EXPANSION: usize = 500;

/// One property a selection can test.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribute {
    pub name: &'static str,
    /// `enum`, `numeric`, `string`, `list` (membership with `in(...)`) or `flag`.
    pub kind: &'static str,
    pub values: Vec<&'static str>,
    pub example: &'static str,
    pub help: &'static str,
}

/// What selections and combos are written from.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Vocabulary {
    pub attributes: Vec<Attribute>,
    /// Members of `generate_stats(alpha)` a combo can weight by.
    pub stats: Vec<&'static str>,
    pub selection_examples: Vec<&'static str>,
    pub combo_examples: Vec<&'static str>,
    pub min_components: u32,
    pub max_concurrent: u32,
}

/// Scope names defined by BRAIN, independent of datasets and the operator catalog.
pub fn scope_problem(source: &str, scope: pw_fx::Scope, report: &pw_fx::Report) -> Option<String> {
    if !matches!(scope, pw_fx::Scope::Selection | pw_fx::Scope::Combo) {
        return None;
    }
    let fields = &report.analysis.as_ref()?.fields;
    let vocabulary = vocabulary();
    let documented = |name: &str| {
        vocabulary.attributes.iter().any(|property| property.name == name)
            || matches!(
                name,
                "datasets"
                    | "name"
                    | "competitions"
                    | "datacategory_count"
                    | "author_yield_rate"
                    | "author_quarter_yield_rate"
                    | "author_tenure"
                    | "author_activity"
                    | "author_self_correlation"
                    | "author_prod_correlation"
                    | "author_sharpe"
                    | "author_turnover"
                    | "author_fitness"
                    | "author_returns_to_drawdown"
                    | "author_distinct_count_regions"
                    | "author_distinct_count_datasetcategory"
                    | "author_distinct_count_dataset"
                    | "author_distinct_count_datafield"
                    | "author_distinct_count_operator"
                    | "author_distinct_quarter_count_datasetcategory"
                    | "author_distinct_quarter_count_dataset"
                    | "author_distinct_quarter_count_datafield"
                    | "author_distinct_quarter_count_operator"
            )
    };
    if let Some(field) = fields.iter().find(|field| match scope {
        pw_fx::Scope::Selection => field.name != "nan" && !documented(&field.name),
        pw_fx::Scope::Combo => !matches!(field.name.as_str(), "alpha" | "nan" | "inf"),
        _ => false,
    }) {
        return Some(format!("`{}` is not a BRAIN {scope:?} input.", field.name));
    }
    {
        use pw_fx::ast::{ExprKind, StmtKind};
        let mut unsupported = None;
        for statement in pw_fx::parse(source).program.stmts {
            if let StmtKind::Assign { value, .. } | StmtKind::Expr(value) = statement.kind {
                value.walk(&mut |expr| {
                    if scope == pw_fx::Scope::Combo && let ExprKind::Member { field, .. } = &expr.kind
                        && !vocabulary.stats.contains(&field.name.as_str())
                        && field.name != "pnl" {
                        unsupported.get_or_insert_with(|| format!("`{}` is not a BRAIN combo statistic.", field.name));
                    }
                    if scope == pw_fx::Scope::Selection
                        && let ExprKind::Call { callee, args } = &expr.kind
                        && callee.name == "in"
                        && let [property, class] = args.as_slice()
                        && matches!(&property.value.kind, ExprKind::Ident(name) if name == "classifications")
                        && !matches!(&class.value.kind, ExprKind::Str { value, .. } if matches!(value.as_str(), "ATOM" | "POWER_POOL"))
                    {
                        unsupported.get_or_insert_with(|| "BRAIN classifications require ATOM or POWER_POOL.".into());
                    }
                    if scope == pw_fx::Scope::Selection
                        && let ExprKind::Binary { op, lhs, rhs } = &expr.kind
                        && matches!(op, pw_fx::ast::BinOp::Eq | pw_fx::ast::BinOp::Ne | pw_fx::ast::BinOp::Lt | pw_fx::ast::BinOp::Le | pw_fx::ast::BinOp::Gt | pw_fx::ast::BinOp::Ge)
                    {
                        for (property, literal) in [(lhs, rhs), (rhs, lhs)] {
                            if let (ExprKind::Ident(name), ExprKind::Str { value, .. }) = (&property.kind, &literal.kind)
                                && let Some(attribute) = vocabulary.attributes.iter().find(|a| a.name == name)
                                && (attribute.kind == "numeric" || (matches!(name.as_str(), "color" | "category") && !attribute.values.contains(&value.as_str())))
                            {
                                unsupported.get_or_insert_with(|| format!("`{value}` is not a valid value for BRAIN selection property `{name}`."));
                            }
                        }
                    }
                });
            }
        }
        unsupported
    }
}

const fn a(
    name: &'static str,
    kind: &'static str,
    example: &'static str,
    help: &'static str,
) -> (&'static str, &'static str, &'static str, &'static str) {
    (name, kind, example, help)
}

/// BRAIN's selection properties (its selection-features table) and `generate_stats` members.
pub fn vocabulary() -> Vocabulary {
    let enums: BTreeMap<&str, Vec<&str>> = BTreeMap::from([
        (
            "category",
            vec![
                "PRICE_REVERSION",
                "PRICE_MOMENTUM",
                "VOLUME",
                "FUNDAMENTAL",
                "ANALYST",
                "PRICE_VOLUME",
                "RELATION",
                "SENTIMENT",
                "NONE",
            ],
        ),
        ("color", vec!["GREEN", "BLUE", "PURPLE", "YELLOW", "RED", "NONE"]),
        (
            "datacategories",
            vec![
                "analyst",
                "broker",
                "earnings",
                "fundamental",
                "imbalance",
                "insiders",
                "institutions",
                "macro",
                "model",
                "news",
                "option",
                "other",
                "pv",
                "risk",
                "sentiment",
                "shortinterest",
                "socialmedia",
            ],
        ),
        (
            "neutralization",
            vec!["NONE", "MARKET", "SECTOR", "INDUSTRY", "SUBINDUSTRY"],
        ),
        ("classifications", vec!["POWER_POOL", "ATOM"]),
    ]);
    let attributes = [
        a(
            "own",
            "flag",
            "own",
            "Only your own alphas; put it first (`own && …`)",
        ),
        a(
            "category",
            "enum",
            "category == \"PRICE_MOMENTUM\"",
            "The alpha's category",
        ),
        a(
            "color",
            "enum",
            "color == \"GREEN\"",
            "The color you gave the alpha",
        ),
        a(
            "datacategories",
            "list",
            "in(datacategories, \"fundamental\")",
            "Data categories the alpha uses",
        ),
        a(
            "dataset",
            "list",
            "in(datasets, \"fundamental6\")",
            "Datasets the alpha uses",
        ),
        a(
            "datafields",
            "list",
            "in(datafields, \"returns\")",
            "Data fields the alpha uses",
        ),
        a("tags", "list", "in(tags, \"pitwall\")", "Your tags on the alpha"),
        a(
            "classifications",
            "list",
            "in(classifications, \"POWER_POOL\")",
            "BRAIN's classifications",
        ),
        a(
            "neutralization",
            "enum",
            "neutralization == \"SUBINDUSTRY\"",
            "The alpha's neutralization",
        ),
        a("decay", "numeric", "decay <= 4", "The alpha's decay"),
        a(
            "truncation",
            "numeric",
            "truncation <= 0.08",
            "The alpha's truncation",
        ),
        a("turnover", "numeric", "turnover < 0.3", "In-sample turnover"),
        a(
            "self_correlation",
            "numeric",
            "self_correlation <= 0.6",
            "Highest correlation with your other alphas",
        ),
        a(
            "prod_correlation",
            "numeric",
            "prod_correlation <= 0.7",
            "Highest correlation with production alphas",
        ),
        a(
            "operator_count",
            "numeric",
            "operator_count < 10",
            "Operators in the expression",
        ),
        a(
            "datafield_count",
            "numeric",
            "datafield_count <= 3",
            "Data fields in the expression",
        ),
        a(
            "dataset_count",
            "numeric",
            "dataset_count <= 2",
            "Datasets in the expression",
        ),
        a(
            "long_count",
            "numeric",
            "long_count > 600",
            "Average instruments held long",
        ),
        a(
            "short_count",
            "numeric",
            "short_count > 600",
            "Average instruments held short",
        ),
        a(
            "universe_size",
            "numeric",
            "universe_size(universe) >= 2000",
            "Size of the alpha's universe",
        ),
        a(
            "os_start_date",
            "string",
            "os_start_date > \"2022-01-01\"",
            "When out-of-sample began",
        ),
        a("favorite", "flag", "not(favorite)", "Alphas you marked favorite"),
    ]
    .into_iter()
    .map(|(name, kind, example, help)| Attribute {
        name,
        kind,
        values: enums.get(name).cloned().unwrap_or_default(),
        example,
        help,
    })
    .collect();
    Vocabulary {
        attributes,
        stats: vec![
            "returns",
            "turnover",
            "drawdown",
            "trade_pnl",
            "trade_value",
            "trade_shares",
            "hold_pnl",
            "hold_value",
            "hold_shares",
            "long_count",
            "long_value",
            "short_count",
            "short_value",
        ],
        // Filters times a score, so BRAIN ranks the survivors instead of taking any N of them.
        selection_examples: vec![
            "(own && category == \"{category}\") * (1 - self_correlation)",
            "(own && turnover < {turnover}) * (1 - self_correlation)",
            "(own && in(datacategories, \"{datacategory}\")) * (1 - prod_correlation)",
            "(own && color == \"GREEN\") * (1 - self_correlation)",
            "(own && operator_count < 8 && long_count > 500) * (1 / (1 + operator_count))",
        ],
        // Weights stay positive (a negative weight flips an alpha): risk parity and its tilts.
        combo_examples: vec![
            "1",
            "s = generate_stats(alpha); r = s.returns; 1 / (ts_std_dev(r, 252) + 0.0001)",
            "s = generate_stats(alpha); r = s.returns; c = self_corr(r, 252); ic = if_else(c == 1.0, nan, c); max(1 - reduce_max(ic), 0) / (ts_std_dev(r, 126) + 0.0001)",
            "s = generate_stats(alpha); r = s.returns; sigmoid(ts_ir(r, 252)) / (ts_std_dev(r, 252) + 0.0001)",
            "s = generate_stats(alpha); r = s.returns; 1 / (ts_std_dev(min(r, 0), 252) + 0.0001)",
        ],
        min_components: MIN_COMPONENTS,
        max_concurrent: pw_store::queue::SUPER_CONCURRENCY,
    }
}

/// What an expansion made, and why it stopped if it did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Expansion {
    pub expressions: Vec<String>,
    pub truncated: bool,
    pub error: Option<String>,
}

fn variables_in(template: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else { break };
        let name = &after[..end];
        if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.insert(name.to_string());
        }
        rest = &after[end + 1..];
    }
    out
}

fn fill(template: &str, values: &BTreeMap<&str, &str>) -> String {
    let mut out = template.to_string();
    for (k, v) in values {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Expands selection templates such as `own && category == "{category}"` over the values given
/// for each `{variable}`: every combination, except that variables `paired` together advance in
/// step (the first values together, then the second…), as ACE Studio does. Duplicates are dropped
/// and at most `cap` expressions are made.
pub fn expand(
    templates: &[String],
    variables: &BTreeMap<String, Vec<String>>,
    paired: &[Vec<String>],
    cap: usize,
) -> Expansion {
    let cap = cap.clamp(1, MAX_EXPANSION);
    let templates: Vec<&str> = templates
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .collect();
    if templates.is_empty() {
        return Expansion {
            error: Some("Add at least one selection first.".into()),
            ..Expansion::default()
        };
    }
    let mut out = Expansion::default();
    let mut seen = BTreeSet::new();
    for t in templates {
        let used = variables_in(t);
        if let Some(missing) = used.iter().find(|u| variables.get(*u).is_none_or(Vec::is_empty)) {
            out.error = Some(format!(
                "`{t}` uses {{{missing}}} but no values were given for it."
            ));
            return out;
        }
        // Axes: each paired group present in this template advances together; the rest alone.
        let mut axes: Vec<Vec<BTreeMap<&str, &str>>> = Vec::new();
        let mut grouped: BTreeSet<&str> = BTreeSet::new();
        for g in paired {
            let g: Vec<&str> = g
                .iter()
                .map(String::as_str)
                .filter(|v| used.contains(*v))
                .collect();
            if g.len() < 2 {
                continue;
            }
            let n = g.iter().map(|v| variables[*v].len()).min().unwrap_or(0);
            axes.push(
                (0..n)
                    .map(|i| g.iter().map(|v| (*v, variables[*v][i].as_str())).collect())
                    .collect(),
            );
            grouped.extend(g);
        }
        for v in used.iter().map(String::as_str).filter(|v| !grouped.contains(v)) {
            axes.push(
                variables[v]
                    .iter()
                    .map(|x| BTreeMap::from([(v, x.as_str())]))
                    .collect(),
            );
        }
        // Walk the product like an odometer.
        let mut idx = vec![0usize; axes.len()];
        'combos: loop {
            let mut values = BTreeMap::new();
            for (a, i) in axes.iter().zip(&idx) {
                values.extend(a[*i].iter().map(|(k, v)| (*k, *v)));
            }
            let e = fill(t, &values);
            if seen.insert(e.clone()) {
                out.expressions.push(e);
                if out.expressions.len() >= cap {
                    out.truncated = true;
                    return out;
                }
            }
            let mut k = axes.len();
            loop {
                if k == 0 {
                    break 'combos;
                }
                k -= 1;
                idx[k] += 1;
                if idx[k] < axes[k].len() {
                    continue 'combos;
                }
                idx[k] = 0;
            }
        }
    }
    out
}

/// How many alphas one selection picks, as BRAIN counted them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionCount {
    pub selection: String,
    pub count: Option<u32>,
    pub message: String,
    /// At least [`MIN_COMPONENTS`] alphas.
    pub usable: bool,
}

/// BRAIN's preview of one selection in the settings' scope (its selection limit and handling),
/// listing up to `list` of the alphas it picks; `None` when BRAIN did not answer in time.
async fn preview(
    session: &SessionManager,
    settings: &Settings,
    selection: &str,
    list: u32,
) -> Result<Option<pw_brain::SelectionCount>, pw_session::SessionError> {
    let limit = settings.selection_limit.unwrap_or(1000);
    let handling = settings
        .selection_handling
        .clone()
        .unwrap_or_else(|| "POSITIVE".into());
    session
        .run(|c| {
            let (it, region, sel, handling) = (
                settings.instrument_type.clone(),
                settings.region.clone(),
                selection.to_string(),
                handling.clone(),
            );
            let delay = settings.delay;
            async move {
                for _ in 0..5 {
                    let q = SelectionQuery {
                        instrument_type: &it,
                        region: &region,
                        delay,
                        selection: &sel,
                        selection_limit: limit,
                        selection_handling: &handling,
                        list,
                    };
                    match c.super_selection(&q).await? {
                        Fetch::Ready(r) => return Ok(Some(r)),
                        Fetch::Wait(d) => tokio::time::sleep(d.min(std::time::Duration::from_secs(5))).await,
                    }
                }
                Ok(None)
            }
        })
        .await
}

/// The alphas a selection picks, as far as BRAIN lists them (up to its selection limit, at most
/// 1,000); empty when it lists none or refuses. Costs no simulations; paced by the governor.
pub async fn list_selection(
    session: &SessionManager,
    governor: &Governor,
    settings: &Settings,
    selection: &str,
) -> Result<Vec<String>, crate::driver::DriverError> {
    governor.pace().await;
    let list = settings.selection_limit.unwrap_or(1000).clamp(1, 1000);
    match preview(session, settings, selection, list).await {
        Ok(Some(r)) => Ok(r.alpha_ids),
        Ok(None) => Ok(Vec::new()),
        Err(pw_session::SessionError::Brain(e)) => {
            tracing::info!("BRAIN did not list the alphas of {selection}: {e}");
            Ok(Vec::new())
        }
        Err(other) => Err(other.into()),
    }
}

/// Asks BRAIN how many alphas each selection picks in the settings' scope, with their selection
/// limit and handling. Costs no simulations; calls are paced by the governor.
pub async fn count_selections(
    session: &SessionManager,
    governor: &Governor,
    settings: &Settings,
    selections: &[String],
) -> Result<Vec<SelectionCount>, crate::driver::DriverError> {
    let mut out = Vec::new();
    let started = std::time::Instant::now();
    for selection in selections
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .take(MAX_COUNTS)
    {
        let checked = pw_fx::check(
            selection,
            &pw_fx::NoCatalog,
            &pw_fx::CheckOptions {
                scope: pw_fx::Scope::Selection,
                ..Default::default()
            },
        );
        if let Some(message) = scope_problem(selection, pw_fx::Scope::Selection, &checked).or_else(|| {
            checked
                .diagnostics
                .iter()
                .find(|d| d.severity == pw_fx::Severity::Error)
                .map(|d| d.message.clone())
        }) {
            out.push(SelectionCount {
                selection: selection.into(),
                count: None,
                usable: false,
                message,
            });
            continue;
        }
        // Bounded: each selection gets COUNT_TIMEOUT, all of them COUNT_DEADLINE; what is left
        // is answered with why, never waited for.
        if started.elapsed() >= COUNT_DEADLINE {
            out.push(SelectionCount {
                selection: selection.to_string(),
                usable: false,
                count: None,
                message: format!(
                    "not counted: counting stops after {} s; count fewer selections at once",
                    COUNT_DEADLINE.as_secs()
                ),
            });
            continue;
        }
        let asked = tokio::time::timeout(COUNT_TIMEOUT, async {
            governor.pace().await;
            preview(session, settings, selection, 10).await
        })
        .await;
        let (count, message) = match asked {
            Err(_) => (
                None,
                format!(
                    "BRAIN did not count it within {} s (it may be busy or rate limiting); try again",
                    COUNT_TIMEOUT.as_secs()
                ),
            ),
            Ok(Ok(Some(r))) => (r.count, r.message),
            Ok(Ok(None)) => (None, "BRAIN was still counting after 5 checks; try again".into()),
            Ok(Err(pw_session::SessionError::Brain(e))) => (None, e.to_string()),
            Ok(Err(other)) => return Err(other.into()),
        };
        out.push(SelectionCount {
            selection: selection.to_string(),
            usable: count.is_some_and(|c| c >= MIN_COMPONENTS),
            count,
            message,
        });
    }
    Ok(out)
}

/// The settings a SuperAlpha grid varies over the base settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sweep {
    #[serde(default)]
    pub universes: Vec<String>,
    #[serde(default)]
    pub neutralizations: Vec<String>,
}

/// Every selection × combo × universe × neutralization as SuperAlpha requests (one simulation
/// each, never batched). An empty sweep list keeps the base setting.
pub fn grid(
    selections: &[String],
    combos: &[String],
    sweep: &Sweep,
    base: &Settings,
    label: Option<&str>,
) -> Vec<ManualRequest> {
    let keep = |v: &[String], d: &str| -> Vec<String> {
        let v: Vec<String> = v
            .iter()
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect();
        if v.is_empty() { vec![d.to_string()] } else { v }
    };
    let universes = keep(&sweep.universes, &base.universe);
    let neutralizations = keep(&sweep.neutralizations, &base.neutralization);
    let combos = keep(combos, "1");
    let mut out = Vec::new();
    for sel in selections.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        for combo in &combos {
            for u in &universes {
                for n in &neutralizations {
                    let mut settings = base.clone();
                    settings.universe = u.clone();
                    settings.neutralization = n.clone();
                    out.push(ManualRequest {
                        expression: String::new(),
                        settings,
                        label: label.map(str::to_string),
                        hypothesis_id: None,
                        kind: SimulationKind::Super,
                        selection: Some(sel.to_string()),
                        combo: Some(combo.clone()),
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invented_selection_fields_classifications_and_combo_members() {
        for (scope, expression, invalid) in [
            (pw_fx::Scope::Selection, "own && invented_sharpe > 2", true),
            (
                pw_fx::Scope::Selection,
                "own && in(classifications, \"BEST\")",
                true,
            ),
            (
                pw_fx::Scope::Selection,
                "own && in(classifications, \"ATOM\") && turnover < 0.4",
                false,
            ),
            (
                pw_fx::Scope::Combo,
                "s = generate_stats(alpha); s.invented_ratio",
                true,
            ),
            (pw_fx::Scope::Combo, "s = generate_stats(alpha); s.returns", false),
        ] {
            let report = pw_fx::check(
                expression,
                &pw_fx::NoCatalog,
                &pw_fx::CheckOptions {
                    scope,
                    ..Default::default()
                },
            );
            assert_eq!(
                scope_problem(expression, scope, &report).is_some(),
                invalid,
                "{expression}"
            );
        }
    }

    fn vars(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.iter().map(|x| x.to_string()).collect()))
            .collect()
    }

    #[test]
    fn templates_expand_over_every_combination_and_pairs_move_together() {
        let t = vec!["own && category == \"{c}\" && turnover < {t}".to_string()];
        let v = vars(&[("c", &["VOLUME", "ANALYST"]), ("t", &["0.2", "0.3", "0.4"])]);
        let e = expand(&t, &v, &[], 100);
        assert_eq!(e.expressions.len(), 6);
        assert!(
            e.expressions
                .contains(&"own && category == \"ANALYST\" && turnover < 0.4".to_string())
        );
        // Paired: the first values together, then the second.
        let v = vars(&[("lo", &["0.1", "0.2"]), ("hi", &["0.3", "0.5", "0.9"])]);
        let t = vec!["own && turnover > {lo} && turnover < {hi}".to_string()];
        let e = expand(&t, &v, &[vec!["lo".into(), "hi".into()]], 100);
        assert_eq!(
            e.expressions,
            vec![
                "own && turnover > 0.1 && turnover < 0.3",
                "own && turnover > 0.2 && turnover < 0.5"
            ]
        );
        // Plain selections pass through; duplicates go; the cap holds.
        let t = vec![
            "own".to_string(),
            "own".to_string(),
            "own && color == \"{c}\"".to_string(),
        ];
        let v = vars(&[("c", &["GREEN", "BLUE", "RED"])]);
        let e = expand(&t, &v, &[], 3);
        assert_eq!(e.expressions.len(), 3);
        assert!(e.truncated);
        // A variable without values is named.
        let e = expand(&["own && decay <= {d}".to_string()], &BTreeMap::new(), &[], 10);
        assert!(e.error.as_deref().is_some_and(|m| m.contains("{d}")));
    }

    #[test]
    fn the_grid_covers_selections_combos_universes_and_neutralizations() {
        let mut base = Settings::usa_default();
        base.selection_limit = Some(100);
        let g = grid(
            &["own".into(), "own && color == \"GREEN\"".into()],
            &[],
            &Sweep {
                universes: vec!["TOP3000".into(), "TOP1000".into()],
                neutralizations: vec![],
            },
            &base,
            Some("lab"),
        );
        assert_eq!(g.len(), 4);
        assert!(
            g.iter()
                .all(|r| r.kind == SimulationKind::Super && r.combo.as_deref() == Some("1"))
        );
        assert!(g.iter().all(|r| r.settings.neutralization == base.neutralization));
    }

    #[test]
    fn selections_written_from_the_vocabulary_compile_in_their_scope() {
        let v = vocabulary();
        for a in &v.attributes {
            let r = pw_fx::check(
                &format!("own && {}", a.example),
                &pw_fx::NoCatalog,
                &pw_fx::CheckOptions {
                    scope: pw_fx::Scope::Selection,
                    ..Default::default()
                },
            );
            assert!(r.is_simulatable(), "{}: {:?}", a.example, r.diagnostics);
        }
        for c in &v.combo_examples {
            let r = pw_fx::check(
                c,
                &pw_fx::NoCatalog,
                &pw_fx::CheckOptions {
                    scope: pw_fx::Scope::Combo,
                    ..Default::default()
                },
            );
            assert!(r.is_simulatable(), "{c}: {:?}", r.diagnostics);
        }
    }
}
