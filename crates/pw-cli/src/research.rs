//! Missions, campaigns, tasks, the runner, archetypes, lessons and AI settings.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pw_auto::{AiSettings, Engine, MissionPlan, connect_crew};
use pw_store::campaigns::Stage;
use pw_store::knowledge::AiRole;
use pw_store::tasks::{TaskFilter, TaskState};
use serde_json::{Value, json};

use crate::{
    AiCommand, ArchetypeCommand, CampaignCommand, Ctx, Env, LessonCommand, MissionCommand, Outcome,
    TaskCommand, failure, read_input, signed_in,
};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

/// Looks up each provider's key in the OS credential store by its id.
pub(crate) fn keys(env: &Env) -> impl Fn(&str) -> Option<String> + Send + Sync + use<> {
    let secrets = env.secrets.clone();
    move |id: &str| secrets.get(pw_ai::KEYCHAIN_SERVICE, id).ok().flatten()
}

pub(crate) async fn engine(env: &Env, ctx: &Ctx) -> (Engine, String) {
    let (crew, who) = connect_crew(ctx.store.clone(), &keys(env)).await;
    (
        Engine::new(ctx.store.clone(), ctx.session.clone(), ctx.governor.clone(), crew),
        who,
    )
}

fn date(ms: i64) -> String {
    chrono_like(ms)
}

/// `YYYY-MM-DD HH:MM` in UTC without a date library.
fn chrono_like(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, (rem % 3600) / 60)
}

fn plan_text(plan: &MissionPlan) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "{}\n{}", plan.title, plan.summary);
    for r in &plan.rationale {
        let _ = writeln!(s, "  · {r}");
    }
    for (i, c) in plan.campaigns.iter().enumerate() {
        let mix: Vec<String> = c
            .spec
            .structures
            .iter()
            .map(|x| {
                format!(
                    "{} {:.0}%",
                    pw_auto::generator::structure_name(x.structure),
                    x.share * 100.0
                )
            })
            .collect();
        let _ = writeln!(
            s,
            "\n{}. {}  ({})\n   {}\n   categories: {} · structures: {} · at most {} fields\n   budget: {} simulations · {} · decay {} · turnover ≤ {:.0}%\n   why: {}",
            i + 1,
            c.name,
            c.spec.scope.label(),
            c.objective,
            if c.spec.categories.is_empty() {
                "any".into()
            } else {
                c.spec.categories.join(", ")
            },
            mix.join(", "),
            c.spec.max_fields,
            c.spec.budget.sims,
            c.spec.settings.neutralization,
            c.spec.settings.decay,
            c.spec.gates.max_turnover * 100.0,
            c.why
        );
    }
    let _ = writeln!(
        s,
        "\nIn total: {} simulations, about {:.1} h.",
        plan.estimated_sims, plan.estimated_hours
    );
    for w in &plan.warnings {
        let _ = writeln!(s, "! {w}");
    }
    s
}

pub async fn mission(env: &Env, cmd: &MissionCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    match cmd {
        MissionCommand::Plan { intent } => {
            let (engine, who) = engine(env, &ctx).await;
            let intent = intent.join(" ");
            let id = engine.plan_mission(&intent).await.map_err(err)?;
            let m = store.mission(&id).map_err(err)?;
            let plan = MissionPlan::from_value(&m.plan).map_err(err)?;
            Ok(Outcome::ok(
                format!(
                    "{}\nMission {id} (draft, planned by {}; crew: {who}).\nEdit with `pitwall mission edit {id} plan.json`, then `pitwall mission start {id} --run`.",
                    plan_text(&plan),
                    m.planner
                ),
                json!({ "mission": m, "crew": who }),
            ))
        }
        MissionCommand::List { trash } => {
            let ms = store.missions(*trash).map_err(err)?;
            let mut s = String::new();
            for m in &ms {
                let title = m.plan.get("title").and_then(Value::as_str).unwrap_or("");
                let _ = writeln!(
                    s,
                    "{}  {:<10} {}  {}",
                    m.id,
                    m.status.as_str(),
                    date(m.created_at),
                    title
                );
            }
            if ms.is_empty() {
                s.push_str("No missions. Start one with `pitwall mission plan <what you want>`.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(ms)))
        }
        MissionCommand::Show { id } => {
            let m = store.mission(id).map_err(err)?;
            let plan = MissionPlan::from_value(&m.plan).map_err(err)?;
            let campaigns = store.campaigns(Some(id), false).map_err(err)?;
            let mut s = format!(
                "Mission {} · {} · planned by {}\n{}",
                m.id,
                m.status.as_str(),
                m.planner,
                plan_text(&plan)
            );
            for c in &campaigns {
                let _ = writeln!(
                    s,
                    "campaign {} · {} · {} simulations · {}",
                    c.id,
                    c.status.as_str(),
                    c.sims_used,
                    c.stop_reason.clone().unwrap_or_default()
                );
            }
            Ok(Outcome::ok(
                s.trim_end(),
                json!({ "mission": m, "campaigns": campaigns }),
            ))
        }
        MissionCommand::Edit { id, file } => {
            let text = read_input(env, Some(file)).map_err(failure)?;
            let plan: MissionPlan = serde_json::from_str(&text).map_err(err)?;
            let (engine, _) = engine(env, &ctx).await;
            engine.edit_mission_plan(id, &plan).map_err(err)?;
            Ok(Outcome::ok(
                format!("Updated the plan of mission {id}."),
                json!({ "mission": id }),
            ))
        }
        MissionCommand::Start { id, run } => {
            let (engine, who) = engine(env, &ctx).await;
            let tasks = engine.start_mission(id).map_err(err)?;
            let mut human = format!("Started {} campaign(s) (crew: {who}).", tasks.len());
            if *run {
                human.push('\n');
                human.push_str(&run_engine(env, &engine).await);
            } else {
                human.push_str(" Run them with `pitwall run`.");
            }
            ctx.flush_calls();
            Ok(Outcome::ok(human, json!({ "mission": id, "tasks": tasks })))
        }
        MissionCommand::Pause { id } => {
            engine(env, &ctx).await.0.pause_mission(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Paused mission {id}."),
                json!({ "mission": id }),
            ))
        }
        MissionCommand::Resume { id } => {
            engine(env, &ctx).await.0.resume_mission(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Resumed mission {id}. Run it with `pitwall run`."),
                json!({ "mission": id }),
            ))
        }
        MissionCommand::Stop { id } => {
            engine(env, &ctx).await.0.stop_mission(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Stopped mission {id}."),
                json!({ "mission": id }),
            ))
        }
        MissionCommand::Delete { id } => {
            store.delete_mission(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Moved mission {id} to the trash."),
                json!({ "mission": id }),
            ))
        }
        MissionCommand::Restore { id } => {
            store.restore_mission(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Restored mission {id}."),
                json!({ "mission": id }),
            ))
        }
        MissionCommand::Purge { id } => {
            store.purge_mission(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Deleted mission {id} for good. Its counted trials remain in the ledger."),
                json!({ "mission": id }),
            ))
        }
    }
}

/// Runs queued campaigns until none is runnable; Ctrl-C stops after the current step.
async fn run_engine(env: &Env, engine: &Engine) -> String {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let prompt = env.prompt.clone();
    let watcher = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            prompt.progress("Stopping after the current step; the campaign resumes from here next time.");
            flag.store(true, Ordering::Relaxed);
        }
    });
    let recovered = engine.recover().unwrap_or(0);
    if recovered > 0 {
        env.prompt.progress(&format!(
            "Recovered {recovered} interrupted task(s) or simulation(s)."
        ));
    }
    env.prompt.progress("Running queued campaigns…");
    let result = engine.run_queued(&stop).await;
    watcher.abort();
    let waiting = engine
        .store
        .tasks(&TaskFilter {
            states: vec![TaskState::Waiting],
            ..TaskFilter::default()
        })
        .map(|t| t.len())
        .unwrap_or(0);
    match result {
        Ok(n) => format!(
            "Ran {n} campaign task(s).{}",
            if waiting > 0 {
                format!(
                    " {waiting} task(s) wait for sign-in, quota or their schedule; `pitwall run` again later."
                )
            } else {
                String::new()
            }
        ),
        Err(e) => format!("The runner stopped: {e}"),
    }
}

pub async fn run_queued(env: &Env) -> Res {
    let ctx = signed_in(env).await?;
    let (engine, who) = engine(env, &ctx).await;
    let text = run_engine(env, &engine).await;
    ctx.flush_calls();
    Ok(Outcome::ok(
        format!("{text} (crew: {who})"),
        json!({ "crew": who }),
    ))
}

pub async fn campaign(env: &Env, cmd: &CampaignCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    match cmd {
        CampaignCommand::List { mission, trash } => {
            let cs = store.campaigns(mission.as_deref(), *trash).map_err(err)?;
            let mut s = String::new();
            for c in &cs {
                let funnel = store.funnel(&c.id).unwrap_or_default();
                let short = funnel.get("shortlisted").copied().unwrap_or(0)
                    + funnel.get("described").copied().unwrap_or(0);
                let _ = writeln!(
                    s,
                    "{}  {:<9} {:>5} sims  {:>3} shortlisted  {}",
                    c.id,
                    c.status.as_str(),
                    c.sims_used,
                    short,
                    c.name
                );
            }
            if cs.is_empty() {
                s.push_str("No campaigns.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(cs)))
        }
        CampaignCommand::Show { id } => {
            let c = store.campaign(id).map_err(err)?;
            let funnel = store.funnel(id).map_err(err)?;
            let rejections = store.rejections_by_gate(id).map_err(err)?;
            let journal = store.journal_entries(Some(id), None, 12).map_err(err)?;
            let mut s = format!(
                "{} · {} · spec v{} · {} simulations in {} waves{}\n\nFunnel:",
                c.name,
                c.status.as_str(),
                c.spec_version,
                c.sims_used,
                c.waves,
                c.stop_reason
                    .as_ref()
                    .map(|r| format!(" · {r}"))
                    .unwrap_or_default()
            );
            for st in Stage::ALL {
                if let Some(n) = funnel.get(st.as_str()) {
                    let _ = write!(s, "  {} {n}", st.as_str());
                }
            }
            if !rejections.is_empty() {
                s.push_str("\nRejected at:");
                for (g, n) in &rejections {
                    let _ = write!(s, "  {g} {n}");
                }
            }
            s.push_str("\n\nJournal:");
            for j in &journal {
                let _ = write!(
                    s,
                    "\n  {}  {:<9} {:<28} {}",
                    date(j.at),
                    j.kind,
                    j.actor.chars().take(28).collect::<String>(),
                    j.message.lines().next().unwrap_or("")
                );
            }
            Ok(Outcome::ok(
                s,
                json!({ "campaign": c, "funnel": funnel, "rejections": rejections, "journal": journal }),
            ))
        }
        CampaignCommand::Candidates { id, stage, limit } => {
            let stages: Vec<Stage> = match stage {
                Some(s) => vec![Stage::parse(s).map_err(err)?],
                None => Vec::new(),
            };
            let cs = store.candidates(id, &stages, Some(*limit)).map_err(err)?;
            let mut s = String::new();
            for c in &cs {
                let _ = writeln!(
                    s,
                    "{}  {:<11} {:<13} {:>6}  {}",
                    c.id,
                    c.stage.as_str(),
                    c.structure.clone().unwrap_or_default(),
                    c.score.map(|x| format!("{x:.2}")).unwrap_or_default(),
                    c.expression
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!(cs)))
        }
        CampaignCommand::Dossier { candidate } => {
            let (engine, _) = engine(env, &ctx).await;
            let md = engine.dossier(candidate).map_err(err)?;
            Ok(Outcome::ok(
                md.clone(),
                json!({ "candidate": candidate, "markdown": md }),
            ))
        }
        CampaignCommand::Journal { id, limit } => {
            let journal = store.journal_entries(Some(id), None, *limit).map_err(err)?;
            let mut s = String::new();
            for j in &journal {
                let _ = writeln!(
                    s,
                    "#{:<5} {}  {:<9} {}\n    {}",
                    j.id,
                    date(j.at),
                    j.kind,
                    j.actor,
                    j.message.replace('\n', "\n    ")
                );
            }
            Ok(Outcome::ok(s.trim_end(), json!(journal)))
        }
        CampaignCommand::Note { id, text } => {
            let c = store.campaign(id).map_err(err)?;
            let note = store
                .add_note_entry(Some(id), c.mission_id.as_deref(), &text.join(" "))
                .map_err(err)?;
            Ok(Outcome::ok("Noted.", json!({ "entry": note })))
        }
        CampaignCommand::Approve { entry } => {
            let id = engine(env, &ctx).await.0.approve_proposal(*entry).map_err(err)?;
            Ok(Outcome::ok(
                format!("Approved: candidate {id} joins the campaign and runs within its budget."),
                json!({ "candidate": id }),
            ))
        }
        CampaignCommand::Reject { entry, reason } => {
            engine(env, &ctx)
                .await
                .0
                .reject_proposal(*entry, &reason.join(" "))
                .map_err(err)?;
            Ok(Outcome::ok("Rejected.", json!({ "proposal": entry })))
        }
        CampaignCommand::Report { id, out } => {
            let md = pw_auto::report::campaign_report(store, id).map_err(err)?;
            match out {
                Some(p) => {
                    std::fs::write(p, &md).map_err(|e| err(format!("{}: {e}", p.display())))?;
                    Ok(Outcome::ok(
                        format!("Wrote the report to {}.", p.display()),
                        json!({ "campaign": id, "path": p }),
                    ))
                }
                None => Ok(Outcome::ok(
                    md.trim_end(),
                    json!({ "campaign": id, "markdown": md }),
                )),
            }
        }
        CampaignCommand::Themes => {
            let presets = pw_auto::spec::theme_presets();
            let lines: Vec<String> = presets
                .iter()
                .map(|p| format!("{:<15} {}  {}", p.id, p.theme.label(), p.description))
                .collect();
            Ok(Outcome::ok(lines.join("\n"), json!(presets)))
        }
        CampaignCommand::Spec { id, version } => {
            let v = match version {
                Some(n) => store.campaign_spec_version(id, *n),
                None => store.campaign_spec(id),
            }
            .map_err(err)?;
            let all = store.campaign_spec_versions(id).map_err(err)?;
            let text = serde_json::to_string_pretty(&v.spec).map_err(err)?;
            Ok(Outcome::ok(
                text,
                json!({ "version": v.version, "spec": v.spec, "versions": all }),
            ))
        }
        CampaignCommand::Amend {
            id,
            spec,
            name,
            objective,
            reason,
        } => {
            let c = store.campaign(id).map_err(err)?;
            let value = match spec {
                Some(p) => {
                    let raw = if p.as_os_str() == "-" {
                        let mut s = String::new();
                        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(err)?;
                        s
                    } else {
                        std::fs::read_to_string(p).map_err(|e| err(format!("{}: {e}", p.display())))?
                    };
                    serde_json::from_str(&raw).map_err(|e| err(format!("spec: {e}")))?
                }
                None => store.campaign_spec(id).map_err(err)?.spec,
            };
            let parsed = pw_auto::CampaignSpec::from_value(&value).map_err(|e| err(format!("spec: {e}")))?;
            let version = engine(env, &ctx)
                .await
                .0
                .amend_campaign(
                    id,
                    name.as_deref().unwrap_or(&c.name),
                    objective.as_deref().unwrap_or(&c.objective),
                    &parsed,
                    reason.as_deref().unwrap_or_default(),
                )
                .map_err(err)?;
            let text = if version == c.spec_version {
                format!("Campaign {id} keeps spec version {version}.")
            } else {
                format!("Campaign {id} now runs spec version {version}.")
            };
            Ok(Outcome::ok(
                text,
                json!({ "campaign": id, "specVersion": version }),
            ))
        }
        CampaignCommand::Pause { id } => {
            engine(env, &ctx).await.0.pause_campaign(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Paused campaign {id}."),
                json!({ "campaign": id }),
            ))
        }
        CampaignCommand::Resume { id } => {
            engine(env, &ctx).await.0.resume_campaign(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Resumed campaign {id}; run it with `pitwall run`."),
                json!({ "campaign": id }),
            ))
        }
        CampaignCommand::Stop { id } => {
            engine(env, &ctx)
                .await
                .0
                .stop_campaign(id, "stopped by you")
                .map_err(err)?;
            Ok(Outcome::ok(
                format!("Stopped campaign {id}."),
                json!({ "campaign": id }),
            ))
        }
        CampaignCommand::Delete { id } => {
            store.delete_campaign(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Moved campaign {id} to the trash."),
                json!({ "campaign": id }),
            ))
        }
        CampaignCommand::Restore { id } => {
            store.restore_campaign(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Restored campaign {id}."),
                json!({ "campaign": id }),
            ))
        }
        CampaignCommand::Purge { id } => {
            store.purge_campaign(id).map_err(err)?;
            Ok(Outcome::ok(
                format!("Deleted campaign {id} for good. Its counted trials remain in the ledger."),
                json!({ "campaign": id }),
            ))
        }
    }
}

pub async fn task(env: &Env, cmd: &TaskCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    let done = |verb: &str, id: &str| Outcome::ok(format!("{verb} task {id}."), json!({ "task": id }));
    match cmd {
        TaskCommand::List { states, limit } => {
            let states = states
                .iter()
                .map(|s| TaskState::parse(s))
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?;
            let tasks = store
                .tasks(&TaskFilter {
                    states,
                    limit: Some(*limit),
                    ..TaskFilter::default()
                })
                .map_err(err)?;
            let mut s = String::new();
            for t in &tasks {
                let _ = writeln!(
                    s,
                    "{}  {:<9} {:<9} {}  {}{}",
                    t.id,
                    t.state.as_str(),
                    t.kind,
                    t.title,
                    t.progress.message,
                    t.wait_reason
                        .as_ref()
                        .map(|w| format!(" (waits: {w})"))
                        .unwrap_or_default()
                );
            }
            if tasks.is_empty() {
                s.push_str("No tasks.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(tasks)))
        }
        TaskCommand::Show { id } => {
            let t = store.task(id).map_err(err)?;
            let log = store.task_log(id, 50).map_err(err)?;
            let mut s = format!(
                "{} · {} · {} · attempt {}\n{}",
                t.title,
                t.kind,
                t.state.as_str(),
                t.attempts,
                t.progress.message
            );
            if let Some(e) = &t.last_error {
                let _ = write!(s, "\nlast error: {e}");
            }
            for l in &log {
                let _ = write!(s, "\n  {}  {:<5} {}", date(l.at), l.level, l.message);
            }
            Ok(Outcome::ok(s, json!({ "task": t, "log": log })))
        }
        TaskCommand::Pause { id } => pw_auto::engine::control_task(store, id, "pause", None)
            .map(|()| done("Paused", id))
            .map_err(err),
        TaskCommand::Resume { id } => pw_auto::engine::control_task(store, id, "resume", None)
            .map(|()| done("Resumed", id))
            .map_err(err),
        TaskCommand::Retry { id } => pw_auto::engine::control_task(store, id, "retry", None)
            .map(|()| done("Re-queued", id))
            .map_err(err),
        TaskCommand::Cancel { id } => pw_auto::engine::control_task(store, id, "cancel", None)
            .map(|()| done("Cancelled", id))
            .map_err(err),
        TaskCommand::Delete { id } => store.delete_task(id).map(|()| done("Deleted", id)).map_err(err),
        TaskCommand::Priority { id, priority } => store
            .set_task_priority(id, *priority)
            .map(|()| done("Re-prioritised", id))
            .map_err(err),
    }
}

pub async fn archetype(env: &Env, cmd: &ArchetypeCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    pw_auto::archetypes::retire_builtins(store).map_err(err)?;
    match cmd {
        ArchetypeCommand::List => {
            let all = pw_auto::templates::library(store).map_err(err)?;
            let mut s = String::new();
            for t in &all {
                let a = &t.template;
                let _ = writeln!(
                    s,
                    "{:<28} v{} {:<4} {:<8} {:<13} {:>4.0}%  {:>3} tries {:>3} hits  {}",
                    a.id,
                    a.version,
                    if a.enabled { "on" } else { "off" },
                    a.origin,
                    a.structure,
                    t.promise * 100.0,
                    t.stats.tries,
                    t.stats.hits,
                    a.name
                );
            }
            if all.is_empty() {
                s.push_str("No templates yet: save one with `pitwall template save`, or run campaigns and Pitwall learns them from your survivors.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(all)))
        }
        ArchetypeCommand::Fill {
            id,
            values,
            strategy,
            categories,
            count,
            scope,
            set,
            run,
        } => crate::templates::fill(&ctx, id, values, strategy, categories, *count, scope, set, *run).await,
        ArchetypeCommand::Save {
            name,
            expression,
            template,
            structure,
            rationale,
        } => crate::templates::save(
            &ctx,
            name,
            expression.as_deref(),
            template.as_deref(),
            structure.map(|s| s.name()),
            rationale,
        ),
        ArchetypeCommand::Show { id } => {
            let a = store.archetype(id, None).map_err(err)?;
            Ok(Outcome::ok(
                format!(
                    "{} (v{}, {})\n{}\n\n{}\n\nexpected sign: {} · horizon: {}",
                    a.name,
                    a.version,
                    a.structure,
                    a.template,
                    a.rationale,
                    a.expected_sign
                        .map(|s| if s < 0 { "negative" } else { "positive" })
                        .unwrap_or("?"),
                    a.horizon.clone().unwrap_or_else(|| "?".into())
                ),
                json!(a),
            ))
        }
        ArchetypeCommand::Enable { id } => {
            store.set_archetype_enabled(id, true).map_err(err)?;
            Ok(Outcome::ok(format!("Enabled {id}."), json!({ "archetype": id })))
        }
        ArchetypeCommand::Disable { id } => {
            store.set_archetype_enabled(id, false).map_err(err)?;
            Ok(Outcome::ok(format!("Disabled {id}."), json!({ "archetype": id })))
        }
        ArchetypeCommand::Delete { id } => {
            let deleted = store.delete_archetype(id).map_err(err)?;
            Ok(Outcome::ok(
                if deleted {
                    format!("Deleted {id} (moved to the trash; the results that used it stay).")
                } else {
                    format!("{id} was already deleted.")
                },
                json!({ "archetype": id, "deleted": deleted }),
            ))
        }
    }
}

pub async fn lesson(env: &Env, cmd: &LessonCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    match cmd {
        LessonCommand::List { status } => {
            let ls = store.lessons(status.as_deref()).map_err(err)?;
            let mut s = String::new();
            for l in &ls {
                let _ = writeln!(s, "{}  {:<9} {:<9} {}", l.id, l.status, l.source, l.statement);
            }
            if ls.is_empty() {
                s.push_str("No lessons yet. Finished campaigns propose them.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(ls)))
        }
        LessonCommand::Add { text } => {
            let id = store
                .add_lesson(&text.join(" "), &json!({"source": "you"}), &json!({}), "you")
                .map_err(err)?;
            Ok(Outcome::ok(
                format!("Added lesson {id}."),
                json!({ "lesson": id }),
            ))
        }
        LessonCommand::Verify { id } => {
            store.update_lesson(id, None, Some("verified")).map_err(err)?;
            Ok(Outcome::ok(
                format!("Verified {id}; plans will use it."),
                json!({ "lesson": id }),
            ))
        }
        LessonCommand::Retire { id } => {
            store.update_lesson(id, None, Some("retired")).map_err(err)?;
            Ok(Outcome::ok(format!("Retired {id}."), json!({ "lesson": id })))
        }
        LessonCommand::Edit { id, text } => {
            store
                .update_lesson(id, Some(&text.join(" ")), None)
                .map_err(err)?;
            Ok(Outcome::ok(format!("Updated {id}."), json!({ "lesson": id })))
        }
        LessonCommand::Delete { id } => {
            store.delete_lesson(id).map_err(err)?;
            Ok(Outcome::ok(format!("Deleted {id}."), json!({ "lesson": id })))
        }
    }
}

/// `pitwall log`: BRAIN's calls and every AI provider's, with what came back.
pub async fn api_log(env: &Env, source: Option<&str>, failures: bool, limit: u32) -> Res {
    let ctx = signed_in(env).await?;
    let rows = ctx.store.api_log(source, failures, limit).map_err(err)?;
    let mut s = String::new();
    for r in &rows {
        let _ = writeln!(
            s,
            "{}  {:<10} {:<6} {}{}{}",
            date(r.ts),
            r.source,
            r.status.map_or_else(
                || if r.ok {
                    "ok".to_string()
                } else {
                    "failed".to_string()
                },
                |x| x.to_string()
            ),
            r.what,
            r.latency_ms.map(|l| format!(" · {l} ms")).unwrap_or_default(),
            r.tokens.map(|t| format!(" · {t} tokens")).unwrap_or_default(),
        );
        if let Some(resp) = &r.response {
            let _ = writeln!(
                s,
                "    {}",
                resp.chars().take(200).collect::<String>().replace('\n', " ")
            );
        }
    }
    if rows.is_empty() {
        s.push_str("Nothing logged yet for this choice.");
    }
    Ok(Outcome::ok(s.trim_end(), json!(rows)))
}

pub async fn ai(env: &Env, cmd: &AiCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    let mut settings = AiSettings::load(store).map_err(err)?;
    match cmd {
        AiCommand::Status => {
            let keys = keys(env);
            let (_, who) = connect_crew(ctx.store.clone(), &keys).await;
            let used = store
                .ai_tokens_since(pw_store::now_ms() - 86_400_000)
                .unwrap_or(0);
            let roles = store.ai_roles().map_err(err)?;
            let providers: Vec<Value> = settings
                .provider_configs()
                .iter()
                .map(|p| {
                    json!({"id": p.id, "preset": p.preset, "enabled": p.enabled, "local": p.is_local(),
                           "keyStored": keys(&p.id).is_some(), "needsKey": p.needs_key()})
                })
                .collect();
            let mut s = format!(
                "default provider: {} · privacy: {} ({}) · cross-review: {}\ndeep model: {} · fast model: {}\ntokens in the last 24 h: {used} of {}\ncrew: {who}\n{}\nPitwall has no server: nothing is uploaded anywhere else. `pitwall ai log` lists every request sent.\nproviders:",
                settings.provider,
                settings.privacy.label(),
                settings.privacy.as_str(),
                if settings.cross_review { "on" } else { "off" },
                settings.deep_model.clone().unwrap_or_else(|| "auto".into()),
                settings.fast_model.clone().unwrap_or_else(|| "auto".into()),
                settings.daily_tokens,
                settings.privacy.explain()
            );
            for p in &providers {
                let _ = write!(
                    s,
                    "\n  {} ({}){}{}{}",
                    p["id"].as_str().unwrap_or_default(),
                    p["preset"].as_str().unwrap_or_default(),
                    if p["enabled"] == true { "" } else { " · off" },
                    if p["local"] == true {
                        " · on this computer"
                    } else {
                        ""
                    },
                    if p["needsKey"] == true && p["keyStored"] != true {
                        " · no key"
                    } else {
                        ""
                    }
                );
            }
            s.push_str("\nroles:");
            for r in &roles {
                let _ = write!(
                    s,
                    "\n  {} {}{}{}{}",
                    r.role,
                    if r.enabled { "on" } else { "off" },
                    r.provider.as_ref().map(|p| format!(" · {p}")).unwrap_or_default(),
                    r.model.as_ref().map(|m| format!(" · {m}")).unwrap_or_default(),
                    r.budget.map(|b| format!(" · {b} tokens")).unwrap_or_default()
                );
            }
            Ok(Outcome::ok(
                s,
                json!({ "settings": settings, "keyStored": keys(&settings.provider).is_some(), "crew": who,
                        "tokens24h": used, "roles": roles, "providers": providers }),
            ))
        }
        AiCommand::Test { provider, model } => {
            let id = provider.clone().unwrap_or_else(|| settings.provider.clone());
            let config = settings
                .provider_configs()
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| err(format!("no provider called {id}; see `pitwall ai provider list`")))?;
            let p = config.connect(keys(env)(&id)).map_err(err)?;
            let model = model.clone().or_else(|| {
                (id == settings.provider)
                    .then(|| settings.deep_model.clone())
                    .flatten()
            });
            let r = pw_ai::probe(&id, p.as_ref(), model.as_deref()).await;
            let mut s = format!(
                "{id} · {} · {} model(s) listed in {:.1}s",
                r.model.as_deref().unwrap_or("no model"),
                r.models_listed,
                r.list_ms as f64 / 1000.0
            );
            if let Some(ms) = r.answer_ms {
                let _ = write!(s, " · answered in {:.1}s", ms as f64 / 1000.0);
            }
            let _ = write!(s, "\n{}", if r.ok { "works" } else { "does not work" });
            if let Some(e) = &r.error {
                let _ = write!(s, ": {e}");
            }
            if let Some(h) = &r.hint {
                let _ = write!(s, "\n{h}");
            }
            let mut out = Outcome::ok(s, json!(r));
            if !r.ok {
                out.code = crate::EXIT_FAILURE;
            }
            Ok(out)
        }
        AiCommand::Models { provider } => {
            let id = provider.clone().unwrap_or_else(|| settings.provider.clone());
            let config = settings
                .provider_configs()
                .into_iter()
                .find(|p| p.id == id)
                .ok_or_else(|| err(format!("no provider called {id}; see `pitwall ai provider list`")))?;
            let p = config.connect(keys(env)(&id)).map_err(err)?;
            let models = p.models().await.map_err(err)?;
            let chosen = if id == settings.provider {
                settings.deep_model.as_deref()
            } else {
                None
            };
            let picked = pw_ai::models::pick(&models, chosen).map(|m| m.id.clone());
            let mut s = String::new();
            for m in &models {
                let _ = writeln!(
                    s,
                    "{} {:<36} {}{}",
                    if Some(&m.id) == picked.as_ref() { "*" } else { " " },
                    m.id,
                    m.display_name,
                    m.max_input_tokens
                        .map(|t| format!(" · {}k context", t / 1000))
                        .unwrap_or_default()
                );
            }
            s.push_str("\n* used for planning and critique unless you choose another (`pitwall ai set --deep <id>` or `pitwall ai role <role> --provider <id> --model <id>`).");
            Ok(Outcome::ok(
                s,
                json!({ "provider": id, "models": models, "picked": picked }),
            ))
        }
        AiCommand::Set {
            provider,
            privacy,
            deep,
            fast,
            daily_tokens,
            local_url,
            cross_review,
            general_provider,
            general_model,
        } => {
            if let Some(p) = provider {
                if !settings.provider_configs().iter().any(|c| &c.id == p) {
                    return Err(err(format!(
                        "no provider called {p}; see `pitwall ai provider list`"
                    )));
                }
                settings.provider = p.clone();
            }
            if let Some(c) = cross_review {
                settings.cross_review = *c;
            }
            if let Some(p) = privacy {
                settings.privacy = pw_ai::PrivacyMode::parse(p)
                    .ok_or_else(|| err("privacy is off, localOnly, providerMetadata or providerFull"))?;
            }
            let choose = |v: &String| (v != "auto").then(|| v.clone());
            if let Some(d) = deep {
                settings.deep_model = choose(d);
            }
            if let Some(f) = fast {
                settings.fast_model = choose(f);
            }
            if let Some(t) = daily_tokens {
                settings.daily_tokens = *t;
            }
            if let Some(u) = local_url {
                settings.local_url = Some(u.clone());
            }
            if let Some(g) = general_provider {
                let g = choose(g);
                if let Some(p) = &g
                    && !settings.provider_configs().iter().any(|c| &c.id == p)
                {
                    return Err(err(format!(
                        "no provider called {p}; see `pitwall ai provider list`"
                    )));
                }
                settings.general_provider = g;
            }
            if let Some(m) = general_model {
                settings.general_model = choose(m);
            }
            settings.save(store).map_err(err)?;
            Ok(Outcome::ok("Saved the AI settings.", json!(settings)))
        }
        AiCommand::Key {
            provider,
            delete,
            stdin,
        } => {
            if !settings.provider_configs().iter().any(|c| &c.id == provider) {
                return Err(err(format!(
                    "no provider called {provider}; see `pitwall ai provider list`"
                )));
            }
            if *delete {
                env.secrets
                    .delete(pw_ai::KEYCHAIN_SERVICE, provider)
                    .map_err(err)?;
                return Ok(Outcome::ok(
                    format!("Removed the {provider} key."),
                    json!({ "provider": provider, "keyStored": false }),
                ));
            }
            let key = if *stdin {
                (env.stdin)().map_err(err)?
            } else {
                env.prompt
                    .password(&format!("{provider} API key (hidden): "))
                    .map_err(err)?
            };
            let key = key.trim().to_string();
            if key.is_empty() {
                return Err(err("no key given"));
            }
            env.secrets
                .set(pw_ai::KEYCHAIN_SERVICE, provider, &key)
                .map_err(err)?;
            // Another key may see other models: list them afresh.
            pw_auto::ai::forget_listed_models(store, Some(provider));
            let (_, who) = connect_crew(ctx.store.clone(), &keys(env)).await;
            Ok(Outcome::ok(
                format!("Stored the {provider} key in the OS credential store. Crew: {who}"),
                json!({ "provider": provider, "keyStored": true, "crew": who }),
            ))
        }
        AiCommand::Provider(cmd) => crate::agents::provider(env, store, &mut settings, cmd),
        AiCommand::Charter { role, file, reset } => {
            crate::agents::charter(env, store, role, file.as_ref(), *reset)
        }
        AiCommand::Role {
            role,
            enabled,
            provider,
            model,
            budget,
        } => {
            if !pw_auto::prompts::CrewRole::ALL.iter().any(|r| r.as_str() == role) {
                return Err(err("unknown role; see `pitwall ai status`"));
            }
            let mut r = store
                .ai_roles()
                .map_err(err)?
                .into_iter()
                .find(|r| &r.role == role)
                .unwrap_or(AiRole {
                    role: role.clone(),
                    enabled: true,
                    provider: None,
                    model: None,
                    budget: None,
                });
            if let Some(e) = enabled {
                r.enabled = *e;
            }
            if let Some(p) = provider {
                if p != "auto" && !settings.provider_configs().iter().any(|c| &c.id == p) {
                    return Err(err(format!(
                        "no provider called {p}; see `pitwall ai provider list`"
                    )));
                }
                r.provider = (p != "auto").then(|| p.clone());
            }
            if let Some(m) = model {
                r.model = (m != "auto").then(|| m.clone());
            }
            if let Some(b) = budget {
                r.budget = Some(*b);
            }
            store.set_ai_role(&r).map_err(err)?;
            Ok(Outcome::ok(format!("Saved the {role} settings."), json!(r)))
        }
        AiCommand::Log { limit } => {
            let calls = store.ai_calls(*limit).map_err(err)?;
            let mut s = String::new();
            for c in &calls {
                let _ = writeln!(
                    s,
                    "{}  {:<16} {}:{}  in {} · out {} · cached {} · {}\n    {}",
                    date(c.ts),
                    c.call.feature,
                    c.call.provider,
                    c.call.model,
                    c.call.input_tokens,
                    c.call.output_tokens,
                    c.call.cache_read_tokens,
                    c.call.privacy_mode,
                    c.call
                        .payload_preview
                        .clone()
                        .unwrap_or_default()
                        .chars()
                        .take(160)
                        .collect::<String>()
                        .replace('\n', " ")
                );
            }
            if calls.is_empty() {
                s.push_str("Nothing has been sent to an AI provider.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(calls)))
        }
    }
}

/// `pitwall mcp`: serves the governed tools on stdin/stdout until the agent disconnects. Nothing else
/// is written to standard output; logs go to standard error.
pub async fn mcp(env: &Env) -> Res {
    let ctx = signed_in(env).await?;
    let (engine, who) = engine(env, &ctx).await;
    tracing::info!("serving MCP; crew: {who}");
    let server = pw_mcp::Server::new(ctx.store.clone(), ctx.session.clone(), engine);
    let reader = tokio::io::BufReader::new(tokio::io::stdin());
    server.serve(reader, tokio::io::stdout()).await.map_err(err)?;
    ctx.flush_calls();
    Ok(Outcome::ok("", Value::Null))
}

/// `pitwall ask`: the places in your records that answer a question, and with `--ai` a cited answer.
pub async fn ask(env: &Env, question: &str, ai: bool, limit: u32) -> Res {
    let ctx = signed_in(env).await?;
    let answer = if ai {
        let (crew, _) = pw_auto::connect_crew(ctx.store.clone(), &keys(env)).await;
        pw_auto::ask::ask(&ctx.store, crew.as_ref(), question, true, limit).await
    } else {
        pw_auto::ask::ask(&ctx.store, &pw_auto::RuleCrew, question, false, limit).await
    }
    .map_err(|e| failure(e.into()))?;
    let mut h = String::new();
    if answer.hits.is_empty() {
        h.push_str("Nothing in your records matches.");
    } else {
        if let Some(text) = &answer.answer {
            let _ = writeln!(h, "{text}\n  ({})\n", answer.by);
        } else if ai {
            let _ = writeln!(
                h,
                "(No AI answer: the crew could not answer from these sources, or AI is off.)\n"
            );
        }
        for (i, hit) in answer.hits.iter().enumerate() {
            let _ = writeln!(
                h,
                "[{}] {} · {} · {}\n    {}",
                i + 1,
                hit.kind,
                pw_store::series::date_string(hit.at.div_euclid(86_400_000) as i32),
                hit.title,
                hit.snippet.replace('\n', " ")
            );
        }
    }
    Ok(Outcome::ok(h.trim_end(), json!(answer)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates_render_in_utc() {
        assert_eq!(super::chrono_like(0), "1970-01-01 00:00");
        assert_eq!(super::chrono_like(1_760_000_000_000), "2025-10-09 08:53");
    }
}
