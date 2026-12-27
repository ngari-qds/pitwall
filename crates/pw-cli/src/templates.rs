//! `pitwall template fill` and `pitwall template save`: the Template Studio from the command line.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use pw_auto::race;
use pw_auto::spec::DataStrategy;
use pw_auto::templates::{self, Fill, FillRequest, RunInstance, RunRequest, TemplateDraft};
use serde_json::json;

use crate::race::{catalog, overrides};
use crate::{Ctx, Outcome, ScopeArgs, failure};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

/// `value-score`, `valueScore` and `value_score` all name the same strategy.
fn strategy(s: &str) -> Result<DataStrategy, Outcome> {
    let key: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    Ok(match key.as_str() {
        "balanced" => DataStrategy::Balanced,
        "valuescore" => DataStrategy::ValueScore,
        "leastcrowded" => DataStrategy::LeastCrowded,
        "coverage" => DataStrategy::Coverage,
        "pyramidmultiplier" => DataStrategy::PyramidMultiplier,
        "uniform" => DataStrategy::Uniform,
        "untapped" => DataStrategy::Untapped,
        _ => {
            return Err(err(format!(
                "unknown strategy {s}: balanced, value-score, least-crowded, coverage, pyramid-multiplier, uniform or untapped"
            )));
        }
    })
}

#[allow(clippy::too_many_arguments)]
pub async fn fill(
    ctx: &Ctx,
    id: &str,
    values: &[String],
    strategy_name: &str,
    categories: &[String],
    count: usize,
    scope: &ScopeArgs,
    set: &[String],
    run: bool,
) -> Res {
    let settings = race::settings_for(
        &ctx.store,
        scope.instrument.as_deref(),
        scope.region.as_deref(),
        scope.delay,
        scope.universe.as_deref(),
        &overrides(set)?,
    )
    .map_err(err)?;
    let fill = if values.is_empty() {
        Fill::Auto {
            slot_data: Default::default(),
            strategy: strategy(strategy_name)?,
            categories: categories.to_vec(),
            datasets: Vec::new(),
            fields: vec![],
            dataset_groups: false,
            rules: Default::default(),
        }
    } else {
        let mut by_slot: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for kv in values {
            let (k, v) = kv
                .split_once('=')
                .ok_or_else(|| err(format!("--value takes SLOT=VALUE, not {kv}")))?;
            by_slot
                .entry(k.trim().to_string())
                .or_default()
                .push(v.trim().to_string());
        }
        Fill::Manual { values: by_slot }
    };
    let cat = catalog(ctx);
    let instances = templates::fill(
        &ctx.store,
        cat.as_ref(),
        &FillRequest {
            template_id: id.into(),
            settings: settings.clone(),
            fill,
            count,
            seed: None,
        },
    )
    .map_err(err)?;
    let mut human = String::new();
    for i in &instances {
        let pf = &i.preflight;
        let _ = writeln!(
            human,
            "{} {}{}{}",
            if pf.simulatable { "ok " } else { "err" },
            i.expression,
            if pf.duplicate.is_some() {
                "  (simulated before)"
            } else {
                ""
            },
            i.category
                .as_ref()
                .map(|c| format!("  [{c}]"))
                .unwrap_or_default()
        );
    }
    let fresh: Vec<&templates::Instance> = instances
        .iter()
        .filter(|i| i.preflight.simulatable && i.preflight.duplicate.is_none())
        .collect();
    let mut queued = Vec::new();
    if run && !fresh.is_empty() {
        queued = templates::run(
            &ctx.store,
            cat.as_ref(),
            &RunRequest {
                template_id: id.into(),
                settings,
                instances: fresh
                    .iter()
                    .map(|i| RunInstance {
                        expression: i.expression.clone(),
                        bindings: i.bindings.clone(),
                        category: i.category.clone(),
                    })
                    .collect(),
                label: None,
                again: false,
            },
        )
        .map_err(err)?;
        let _ = write!(
            human,
            "Queued {} simulation(s); `pitwall queue` follows them and each result counts for {id}.",
            queued.iter().filter(|q| q.trial_id.is_some()).count()
        );
    } else {
        let _ = write!(
            human,
            "{} instance(s), {} new and compiling.{}",
            instances.len(),
            fresh.len(),
            if fresh.is_empty() {
                ""
            } else {
                " Add --run to simulate them."
            }
        );
    }
    Ok(Outcome::ok(
        human,
        json!({ "instances": instances, "queued": queued }),
    ))
}

pub fn save(
    ctx: &Ctx,
    name: &str,
    expression: Option<&str>,
    template: Option<&str>,
    structure: Option<&str>,
    rationale: &str,
) -> Res {
    let (text, found, categories) = match (expression, template) {
        (Some(e), _) => {
            let cat = catalog(ctx);
            let t = templates::templatize(e, cat.as_ref()).map_err(err)?;
            (t.template, Some(t.structure), t.categories)
        }
        (None, Some(t)) => (t.to_string(), None, Vec::new()),
        (None, None) => return Err(err("give --expression or --template")),
    };
    let a = templates::save(
        &ctx.store,
        &TemplateDraft {
            name: name.into(),
            template: text,
            rationale: rationale.into(),
            structure: structure.map(str::to_string).or(found),
            categories,
            ..TemplateDraft::default()
        },
    )
    .map_err(err)?;
    Ok(Outcome::ok(
        format!("Saved {} ({}): {}", a.id, a.structure, a.template),
        json!(a),
    ))
}
