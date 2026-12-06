//! `py generate`, `py check`, `py run`, `py translate`, `py ops`: Python alphas drafted, compiled,
//! checked and run locally, offline (no sign-in needed, except `--ai`). `py research`: batches
//! from the operator kit's directions, simulated one each with `--simulate` (signed in).

use pw_fx::NoCatalog;
use pw_pyalpha::Severity;
use pw_pyalpha::harness::{HarnessOptions, run};
use serde_json::json;

use crate::{EXIT_FAILURE, Env, Outcome, PyCommand, failure, read_input};

pub async fn run_cmd(env: &Env, cmd: &PyCommand) -> Result<Outcome, Outcome> {
    match cmd {
        PyCommand::Translate { file, ai } => translate(env, file.as_ref(), *ai).await,
        PyCommand::Generate {
            fields,
            count,
            seed,
            ai,
        } => generate(env, fields, *count, *seed, *ai).await,
        PyCommand::Ops { filter } => Ok(ops(filter.as_deref())),
        PyCommand::Research {
            fields,
            directions,
            ideas,
            refine,
            region,
            delay,
            universe,
            count,
            neutralization,
            decay,
            simulate,
            out,
        } => {
            research(
                env,
                ResearchArgs {
                    fields,
                    directions,
                    ideas,
                    refine,
                    region,
                    delay: *delay,
                    universe,
                    count: *count,
                    neutralization,
                    decay,
                    simulate: *simulate,
                    out: out.as_ref(),
                },
            )
            .await
        }
        PyCommand::Check { file } => {
            let source = read_input(env, file.as_ref()).map_err(failure)?;
            let report = pw_pyalpha::check(&source, &NoCatalog);
            let name = file
                .as_ref()
                .map_or("<stdin>".to_string(), |p| p.display().to_string());
            let mut lines: Vec<String> = report
                .diagnostics
                .iter()
                .map(|d| {
                    let level = if d.severity == Severity::Error {
                        "error"
                    } else {
                        "warning"
                    };
                    let mut s = format!("{name}:{}: {level}[{}]: {}", d.line, d.code, d.message);
                    if let Some(fix) = &d.fix {
                        s.push_str(&format!("\n    fix: {fix}"));
                    }
                    s
                })
                .collect();
            let ok = report.is_simulatable();
            lines.push(if ok {
                format!(
                    "{name}: follows BRAIN's rules for Python alphas{}",
                    if report.fields.is_empty() {
                        String::new()
                    } else {
                        format!(" (reads {})", report.fields.join(", "))
                    }
                )
            } else {
                format!("{name}: fix the errors before copying it into BRAIN")
            });
            Ok(Outcome {
                human: lines.join("\n"),
                json: json!(report),
                code: if ok { 0 } else { EXIT_FAILURE },
            })
        }
        PyCommand::Run {
            file,
            lookback,
            days,
            instruments,
            python,
        } => {
            let source = read_input(env, file.as_ref()).map_err(failure)?;
            let report = pw_pyalpha::check(&source, &NoCatalog);
            let options = HarnessOptions {
                lookback: *lookback,
                days: *days,
                instruments: *instruments,
                python: python.clone().unwrap_or_default(),
                ..HarnessOptions::default()
            };
            let r = run(&source, &report.fields, &options);
            let mut human = match (&r.error, r.ok) {
                (_, true) => format!(
                    "Ran {} days on synthetic data (Python {}, NumPy {}): {:.2} ms a day, at most {:.2}.",
                    r.days_run,
                    r.python.as_deref().unwrap_or("?"),
                    r.numpy.as_deref().unwrap_or("?"),
                    r.mean_ms.unwrap_or(0.0),
                    r.max_ms.unwrap_or(0.0)
                ),
                (Some(e), false) => format!(
                    "{}{}{}: {}",
                    e.kind,
                    e.day.map(|d| format!(" on day {}", d + 1)).unwrap_or_default(),
                    e.line.map(|l| format!(" at line {l}")).unwrap_or_default(),
                    e.message
                ),
                (None, false) => "The run failed without a reason.".into(),
            };
            for w in &r.warnings {
                human.push_str(&format!("\nnote: {w}"));
            }
            Ok(Outcome {
                human,
                code: if r.ok { 0 } else { EXIT_FAILURE },
                json: json!(r),
            })
        }
    }
}

async fn translate(env: &Env, file: Option<&std::path::PathBuf>, ai: bool) -> Result<Outcome, Outcome> {
    let source = read_input(env, file).map_err(failure)?;
    let settings = pw_brain::Settings::usa_default();
    let t = if ai {
        let ctx = crate::signed_in(env).await?;
        let (crew, _) = pw_auto::connect_crew(ctx.store.clone(), &crate::research::keys(env)).await;
        pw_auto::pylane::translate_for_bench(&ctx.store, crew.as_ref(), &NoCatalog, &source, &settings, true)
            .await
    } else {
        let store = pw_store::Store::open_in_memory().map_err(|e| failure(e.into()))?;
        pw_auto::pylane::translate_for_bench(
            &store,
            &pw_auto::crew::RuleCrew,
            &NoCatalog,
            &source,
            &settings,
            false,
        )
        .await
    };
    let ok = t
        .report
        .as_ref()
        .is_some_and(pw_pyalpha::PyReport::is_simulatable);
    let mut human = match &t.code {
        Some(code) => format!(
            "{code}\n# by {} · lookback {} · {}",
            t.by.as_deref().unwrap_or("?"),
            t.lookback,
            if ok {
                "follows BRAIN's rules"
            } else {
                "has errors: run `pitwall py check`"
            }
        ),
        None => format!(
            "Not translated: {}{}",
            t.rules.unsupported.join(", "),
            t.ai_error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default()
        ),
    };
    for n in t.rules.notes.iter().chain(t.ai_notes.iter()) {
        human.push_str(&format!("\n# note: {n}"));
    }
    Ok(Outcome {
        human,
        code: if t.code.is_some() && ok { 0 } else { EXIT_FAILURE },
        json: json!(t),
    })
}

async fn generate(
    env: &Env,
    fields: &[String],
    count: usize,
    seed: u64,
    ai: bool,
) -> Result<Outcome, Outcome> {
    let settings = pw_brain::Settings::usa_default();
    let g = if ai {
        let ctx = crate::signed_in(env).await?;
        let (crew, _) = pw_auto::connect_crew(ctx.store.clone(), &crate::research::keys(env)).await;
        pw_auto::pylane::generate_for_bench(
            &ctx.store,
            crew.as_ref(),
            &NoCatalog,
            fields,
            &settings,
            count,
            seed,
            true,
        )
        .await
    } else {
        let store = pw_store::Store::open_in_memory().map_err(|e| failure(e.into()))?;
        pw_auto::pylane::generate_for_bench(
            &store,
            &pw_auto::crew::RuleCrew,
            &NoCatalog,
            fields,
            &settings,
            count,
            seed,
            false,
        )
        .await
    };
    let mut parts: Vec<String> = g
        .drafts
        .iter()
        .map(|d| {
            format!(
                "# ── {} · by {} · lookback {} · {}\n{}",
                d.name, d.by, d.lookback, d.idea, d.code
            )
        })
        .collect();
    for s in &g.skipped {
        parts.push(format!("note: left out {s}"));
    }
    if let Some(e) = &g.ai_error {
        parts.push(format!("note: {e}"));
    }
    if !g.drafts.is_empty() {
        parts.push(format!(
            "{} draft(s) from {}, each following BRAIN's rules. Pitwall does not simulate Python alphas: copy one into BRAIN's Python editor.",
            g.drafts.len(),
            g.fields.join(", ")
        ));
    }
    Ok(Outcome {
        human: parts.join("\n\n"),
        code: if g.drafts.is_empty() { EXIT_FAILURE } else { 0 },
        json: json!(g),
    })
}

fn ops(filter: Option<&str>) -> Outcome {
    let kit = pw_auto::pylane::kit();
    let f = filter.map(str::to_ascii_lowercase);
    let mut human = String::new();
    let shown: Vec<&[String; 4]> = kit
        .operators
        .iter()
        .filter(|o| {
            f.as_deref()
                .is_none_or(|f| o[0].contains(f) || o[1] == f || o[3].to_ascii_lowercase().contains(f))
        })
        .collect();
    for o in &shown {
        human.push_str(&format!("{:<16} {:<40} {}\n", o[1], o[2], o[3]));
    }
    if f.is_none() {
        human.push_str("\nDirections:\n");
        for d in &kit.directions {
            human.push_str(&format!(
                "  {:<11} {} (decay {}, {}): {} ideas\n",
                d.name,
                d.about,
                d.decay,
                d.neutralization,
                d.ideas.len()
            ));
        }
    }
    Outcome::ok(
        human.trim_end(),
        json!({ "operators": shown, "directions": kit.directions }),
    )
}

struct ResearchArgs<'a> {
    fields: &'a [String],
    directions: &'a [String],
    ideas: &'a [String],
    refine: &'a [String],
    region: &'a str,
    delay: u8,
    universe: &'a str,
    count: usize,
    neutralization: &'a [String],
    decay: &'a [u32],
    simulate: bool,
    out: Option<&'a std::path::PathBuf>,
}

async fn research(env: &Env, a: ResearchArgs<'_>) -> Result<Outcome, Outcome> {
    use pw_auto::driver;
    use pw_auto::race::{self, ManualRequest};
    let ctx = crate::signed_in(env).await?;
    let store = &ctx.store;
    let settings = race::settings_for(
        store,
        Some("EQUITY"),
        Some(a.region),
        Some(a.delay),
        Some(a.universe),
        &serde_json::Map::new(),
    )
    .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
    let catalog = pw_auto::catalog::compiler_catalog(store)
        .map_err(|e| failure(e.into()))?
        .unwrap_or_default();
    let req = pw_auto::pylane::PyBatchRequest {
        settings: Some(settings),
        fields: a
            .fields
            .iter()
            .flat_map(|f| f.split_whitespace())
            .map(str::to_string)
            .collect(),
        directions: a.directions.to_vec(),
        expressions: a.ideas.to_vec(),
        refine_trials: a.refine.to_vec(),
        count: a.count,
        neutralizations: a.neutralization.to_vec(),
        decays: a.decay.to_vec(),
        ..pw_auto::pylane::PyBatchRequest::default()
    };
    let batch = pw_auto::pylane::batch(store, &catalog, &req).map_err(|e| failure(anyhow::anyhow!("{e}")))?;
    let mut human = String::new();
    for (k, i) in batch.items.iter().enumerate() {
        human.push_str(&format!(
            "{:>3}. {} · lookback {} · {} · {}\n",
            k + 1,
            i.expression,
            i.lookback,
            i.settings.neutralization,
            i.why
        ));
    }
    for n in &batch.notes {
        human.push_str(&format!("note: {n}\n"));
    }
    if let Some(dir) = a.out {
        std::fs::create_dir_all(dir).map_err(|e| failure(e.into()))?;
        for (k, i) in batch.items.iter().enumerate() {
            std::fs::write(dir.join(format!("alpha_{:03}.py", k + 1)), &i.code)
                .map_err(|e| failure(e.into()))?;
        }
        human.push_str(&format!(
            "Wrote {} file(s) to {}\n",
            batch.items.len(),
            dir.display()
        ));
    }
    let mut trials = Vec::new();
    if a.simulate && !batch.items.is_empty() {
        let requests: Vec<ManualRequest> = batch
            .items
            .iter()
            .map(|i| ManualRequest {
                expression: i.code.clone(),
                settings: i.settings.clone(),
                label: Some(format!("Python: {}", i.why)),
                hypothesis_id: None,
                kind: Default::default(),
                selection: None,
                combo: None,
            })
            .collect();
        let queued = race::queue_manual(store, &catalog, &requests, false)
            .map_err(|e| failure(anyhow::anyhow!("{e}")))?;
        let ids: Vec<String> = queued.iter().filter_map(|q| q.trial_id.clone()).collect();
        for q in queued.iter().filter(|q| q.error.is_some()) {
            human.push_str(&format!("not sent: {}\n", q.error.as_deref().unwrap_or_default()));
        }
        env.prompt.progress(&format!(
            "Simulating {} Python alpha(s), one at a time per slot…",
            ids.len()
        ));
        for _ in 0..36_000 {
            match driver::step(&ctx.session, store, &ctx.governor).await {
                Ok(r) if r.held.is_some() => {
                    human.push_str(&format!("held: {}\n", r.held.unwrap_or_default()));
                    break;
                }
                Ok(_) => {}
                Err(e) => return Err(failure(anyhow::anyhow!("{e}"))),
            }
            let done = ids.iter().all(|id| {
                store
                    .trial(id)
                    .is_ok_and(|t| matches!(t.state.as_str(), "done" | "failed" | "cancelled"))
            });
            if done {
                break;
            }
            tokio::time::sleep(driver::next_wait(store).min(std::time::Duration::from_secs(2))).await;
        }
        for id in &ids {
            let Ok(t) = store.trial(id) else { continue };
            let is = t
                .alpha_id
                .as_deref()
                .and_then(|x| store.alpha(x).ok())
                .and_then(|x| x.in_sample);
            human.push_str(&format!(
                "{} {} {}: Sharpe {} · fitness {} · turnover {}\n",
                t.state,
                t.id,
                t.alpha_id.as_deref().unwrap_or("—"),
                is.as_ref()
                    .and_then(|s| s.sharpe)
                    .map_or("—".into(), |x| format!("{x:.2}")),
                is.as_ref()
                    .and_then(|s| s.fitness)
                    .map_or("—".into(), |x| format!("{x:.2}")),
                is.as_ref()
                    .and_then(|s| s.turnover)
                    .map_or("—".into(), |x| format!("{:.1}%", x * 100.0)),
            ));
            trials.push(t.id);
        }
        human.push_str(&format!(
            "Next round: pitwall py research --refine {}\n",
            trials.join(",")
        ));
        ctx.flush_calls();
    }
    Ok(Outcome::ok(
        human.trim_end(),
        json!({ "batch": batch, "trials": trials }),
    ))
}
