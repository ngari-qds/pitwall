//! `pitwall research`: research runs by Pitwall's agents (see `pw_auto::agents`). A Scout reads
//! papers and pages online, a Strategist pre-registers hypotheses, an Engineer drafts and queues
//! simulations within the run's budget, an Analyst judges them, a Scribe writes the report.
//! Nothing is ever submitted.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pw_auto::agents::{self, Agents, Stage, StartRequest};
use pw_auto::spec::ScopeSpec;
use pw_auto::web::Web;
use serde_json::json;

use crate::{Env, Outcome, ResearchCommand, failure, signed_in};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

pub async fn run(env: &Env, cmd: &ResearchCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = ctx.store.clone();
    match cmd {
        ResearchCommand::Start {
            topic,
            category,
            shortlist,
            instrument,
            region,
            delay,
            universe,
            budget,
            rounds,
            run,
        } => {
            let req = StartRequest {
                topic: topic.join(" "),
                scope: ScopeSpec {
                    instrument_type: instrument.clone(),
                    region: region.to_ascii_uppercase(),
                    delay: *delay,
                    universe: universe.to_ascii_uppercase(),
                },
                budget_sims: *budget,
                max_rounds: *rounds,
                category: category.trim().to_string(),
                shortlist: *shortlist,
            };
            let id = agents::start(&store, &req).map_err(err)?;
            if *run {
                let text = work(env, &ctx, &Stage::ALL, true).await;
                let r = store.research_run(&id).map_err(err)?;
                return Ok(Outcome::ok(format!("{text}\n\n{}", header(&r)), json!(r)));
            }
            Ok(Outcome::ok(
                format!(
                    "Started research run {id}. `pitwall research work` runs its agents here (or leave the desktop app open), \
                     `pitwall research show {id}` follows it."
                ),
                json!({ "id": id }),
            ))
        }
        ResearchCommand::List => {
            let runs = store.research_runs().map_err(err)?;
            let mut s = String::new();
            for r in &runs {
                let _ = writeln!(s, "{}", header(r));
            }
            if runs.is_empty() {
                s.push_str("No research runs. `pitwall research start <topic> --region USA --universe TOP3000` starts one.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(runs)))
        }
        ResearchCommand::Show { id } => {
            let r = store.research_run(id).map_err(err)?;
            let sources = store.research_sources(id).map_err(err)?;
            let trials = store.research_trials(id).map_err(err)?;
            let steps = store.research_steps(id, 15).map_err(err)?;
            let mut s = header(&r);
            if !sources.is_empty() {
                s.push_str("\n\nSources:");
                for src in &sources {
                    let _ = write!(s, "\n  {} — {}", src.title.as_deref().unwrap_or(""), src.url);
                }
            }
            if !trials.is_empty() {
                s.push_str("\n\nSimulations:");
                for t in &trials {
                    let _ = write!(
                        s,
                        "\n  {:<9} {:>6} {:>6}  {}",
                        t.state,
                        t.sharpe.map_or("–".into(), |v| format!("{v:.2}")),
                        t.fitness.map_or("–".into(), |v| format!("{v:.2}")),
                        t.expression
                    );
                }
            }
            if !steps.is_empty() {
                s.push_str("\n\nLatest:");
                for st in steps.iter().rev() {
                    let _ = write!(s, "\n  {:<10} {}", st.role, st.message);
                }
            }
            if r.report_md.is_some() {
                let _ = write!(s, "\n\n`pitwall research report {id}` prints the report.");
            }
            Ok(Outcome::ok(
                s,
                json!({ "run": r, "sources": sources, "trials": trials, "steps": steps }),
            ))
        }
        ResearchCommand::Report { id, out } => {
            let r = store.research_run(id).map_err(err)?;
            let md = r.report_md.clone().ok_or_else(|| {
                err(format!(
                    "no report yet: the run is at the {} ({})",
                    r.stage, r.status
                ))
            })?;
            if let Some(path) = out {
                std::fs::write(path, &md).map_err(err)?;
                return Ok(Outcome::ok(
                    format!("Wrote {}", path.display()),
                    json!({ "path": path }),
                ));
            }
            Ok(Outcome::ok(md.clone(), json!({ "report": md })))
        }
        ResearchCommand::Stop { id } => {
            agents::stop(&store, id).map_err(err)?;
            Ok(Outcome::ok(
                format!(
                    "Stopped {id}. Simulations it already queued still run; `pitwall queue --cancel-all` cancels unsent ones."
                ),
                json!({ "id": id }),
            ))
        }
        ResearchCommand::Delete { id } => {
            agents::delete(&store, id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Deleted {id}. Its hypotheses and simulations stay in the ledger."),
                json!({ "id": id }),
            ))
        }
        ResearchCommand::Work { stage } => {
            let stages: Vec<Stage> = if stage.is_empty() {
                Stage::ALL.to_vec()
            } else {
                stage
                    .iter()
                    .map(|s| {
                        Stage::parse(s).ok_or_else(|| {
                            err(format!(
                                "{s} is not an agent (scout, strategist, engineer, analyst, scribe)"
                            ))
                        })
                    })
                    .collect::<Result<_, _>>()?
            };
            let all = stages.len() == Stage::ALL.len();
            let text = work(env, &ctx, &stages, all).await;
            Ok(Outcome::ok(text, json!({ "stages": stages })))
        }
    }
}

fn header(r: &pw_store::agents::ResearchRun) -> String {
    format!(
        "{}  {:<8} {:<11} {:>3}/{:<3} sims  round {}/{}  {}{}",
        r.id,
        r.status,
        r.stage,
        r.sims_used,
        r.budget_sims,
        r.round + 1,
        r.max_rounds,
        if r.topic.is_empty() {
            "(choosing a topic)"
        } else {
            &r.topic
        },
        r.note.as_deref().map(|n| format!(" — {n}")).unwrap_or_default()
    )
}

/// Runs the agents of `stages` here until Ctrl-C, or, with `until_idle`, until no run is left
/// running or waiting. With `simulate`, this process also sends the runs' simulations.
async fn work(env: &Env, ctx: &crate::Ctx, stages: &[Stage], simulate: bool) -> String {
    let (crew, who) = pw_auto::connect_crew(ctx.store.clone(), &crate::research::keys(env)).await;
    let agents = Agents::new(ctx.store.clone(), crew, Web::new());
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let prompt = env.prompt.clone();
    let watcher = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            prompt.progress("Stopping after the current step; the run resumes from there next time.");
            flag.store(true, Ordering::Relaxed);
        }
    });
    let owner = format!("cli-{}", std::process::id());
    env.prompt.progress(&format!(
        "Research agents working: {} (crew: {who}){}",
        stages.iter().map(|s| s.title()).collect::<Vec<_>>().join(", "),
        if simulate {
            "; simulations are sent from here too"
        } else {
            ""
        }
    ));
    let mut steps = 0;
    let mut last = String::new();
    while !stop.load(Ordering::Relaxed) {
        let ran = match agents.work_one(&owner, stages).await {
            Ok(r) => r,
            Err(e) => {
                env.prompt.progress(&format!("An agent could not work: {e}"));
                false
            }
        };
        if ran {
            steps += 1;
        }
        if simulate && let Err(e) = pw_auto::driver::step(&ctx.session, &ctx.store, &ctx.governor).await {
            env.prompt.progress(&format!("Simulations: {e}"));
        }
        let runs = ctx.store.research_runs().unwrap_or_default();
        let live: Vec<_> = runs
            .iter()
            .filter(|r| matches!(r.status.as_str(), "running" | "waiting"))
            .collect();
        let now = live.iter().map(|r| header(r)).collect::<Vec<_>>().join("\n");
        if now != last && !now.is_empty() {
            env.prompt.progress(&now);
            last = now;
        }
        if simulate && stages.len() == Stage::ALL.len() && live.is_empty() {
            break;
        }
        if !ran {
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    watcher.abort();
    ctx.flush_calls();
    format!("{steps} agent step(s) taken.")
}
