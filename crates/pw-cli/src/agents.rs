//! `pitwall ai provider|charter`, `pitwall crew` and `pitwall autopilot`: the agents' providers and
//! charters, their message board, and research that runs itself within a charter.

use std::fmt::Write as _;
use std::path::PathBuf;

use pw_ai::registry::{PRESETS, ProviderConfig, preset_by_id};
use pw_auto::AiSettings;
use pw_auto::autopilot::{self, AutopilotCharter};
use pw_auto::charter::{self, Charter};
use pw_auto::prompts::CrewRole;
use pw_store::Store;
use pw_store::crew::NewMessage;
use serde_json::json;

use crate::{AutopilotCommand, CrewCommand, Env, Outcome, ProviderCommand, failure, read_input, signed_in};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

pub fn provider(env: &Env, store: &Store, settings: &mut AiSettings, cmd: &ProviderCommand) -> Res {
    let keys = crate::research::keys(env);
    match cmd {
        ProviderCommand::List => {
            let configured = settings.provider_configs();
            let mut s = String::from("Set up:\n");
            for p in &configured {
                let _ = writeln!(
                    s,
                    "  {}{:<14} {:<26} {}{}{}",
                    if p.id == settings.provider { "*" } else { " " },
                    p.id,
                    p.preset().map(|x| x.label).unwrap_or("?"),
                    p.base(),
                    if p.is_local() { " · on this computer" } else { "" },
                    match (p.enabled, p.needs_key(), keys(&p.id).is_some()) {
                        (false, _, _) => " · off",
                        (true, true, false) => " · no key (`pitwall ai key --provider <id>`)",
                        _ => "",
                    }
                );
            }
            s.push_str("\nPresets (`pitwall ai provider add <id> --preset <preset>`):\n");
            for p in PRESETS {
                let many = if p.aggregator {
                    " [many models, one key]"
                } else {
                    ""
                };
                let _ = writeln!(s, "  {:<11} {:<32} {}{many}", p.id, p.label, p.note);
            }
            s.push_str(
                "\nWith one aggregator key each role can use a different vendor's model (`pitwall ai role <role> --model <id>`); reviewers then get a second opinion from another vendor.",
            );
            s.push_str("\n* the default provider. Keys stay in the OS credential store; requests go only to the provider you chose.");
            Ok(Outcome::ok(
                s.trim_end(),
                json!({ "providers": configured, "presets": PRESETS, "default": settings.provider }),
            ))
        }
        ProviderCommand::Add {
            id,
            preset,
            url,
            local,
            json_schema,
        } => {
            if preset_by_id(preset).is_none() {
                return Err(err(format!(
                    "unknown preset {preset}; see `pitwall ai provider list`"
                )));
            }
            let config = ProviderConfig {
                id: id.clone(),
                preset: preset.clone(),
                base_url: url.clone(),
                json_schema: *json_schema,
                local: *local,
                enabled: true,
                ..ProviderConfig::default()
            };
            let problems = config.problems();
            if !problems.is_empty() {
                return Err(err(problems.join("; ")));
            }
            settings.providers.retain(|p| &p.id != id);
            settings.providers.push(config.clone());
            settings.save(store).map_err(err)?;
            let next = if config.needs_key() && keys(id).is_none() {
                format!(" Store its key with `pitwall ai key --provider {id}`.")
            } else {
                String::new()
            };
            Ok(Outcome::ok(
                format!("Set up {id} ({}).{next}", config.base()),
                json!({ "provider": config }),
            ))
        }
        ProviderCommand::Enable { id, on } => {
            let mut found = false;
            for p in &mut settings.providers {
                if &p.id == id {
                    p.enabled = *on;
                    found = true;
                }
            }
            if !found {
                // A built-in provider is copied into your list to switch it.
                let mut b = settings
                    .provider_configs()
                    .into_iter()
                    .find(|p| &p.id == id)
                    .ok_or_else(|| err(format!("no provider called {id}")))?;
                b.enabled = *on;
                settings.providers.push(b);
            }
            settings.save(store).map_err(err)?;
            Ok(Outcome::ok(
                format!("{id} is {}.", if *on { "on" } else { "off" }),
                json!({ "provider": id, "enabled": on }),
            ))
        }
        ProviderCommand::Remove { id } => {
            let before = settings.providers.len();
            settings.providers.retain(|p| &p.id != id);
            if settings.providers.len() == before {
                return Err(err(format!("{id} is not a provider you set up")));
            }
            if settings.provider == *id {
                settings.provider = "anthropic".into();
            }
            settings.save(store).map_err(err)?;
            let _ = env.secrets.delete(pw_ai::KEYCHAIN_SERVICE, id);
            Ok(Outcome::ok(
                format!("Removed {id} and its key."),
                json!({ "removed": id }),
            ))
        }
    }
}

pub fn charter(env: &Env, store: &Store, role: &str, file: Option<&PathBuf>, reset: bool) -> Res {
    let Some(r) = CrewRole::ALL.iter().find(|r| r.as_str() == role) else {
        return Err(err(
            "unknown role; strategist, engineer, scrutineer, analyst, scribe, librarian or principal",
        ));
    };
    if reset {
        charter::save_charter(store, role, None).map_err(err)?;
    } else if let Some(f) = file {
        let text = read_input(env, Some(f)).map_err(failure)?;
        let c: Charter = serde_json::from_str(&text).map_err(|e| err(format!("charter: {e}")))?;
        charter::save_charter(store, role, Some(&c)).map_err(err)?;
    }
    let c = charter::charter_for(store, *r);
    Ok(Outcome::ok(
        format!("{} · charter {}\n{}", r.label(), c.version(), c.render())
            .trim_end()
            .to_string(),
        json!(c),
    ))
}

fn when(ms: i64) -> String {
    let secs = (pw_store::now_ms() - ms) / 1000;
    match secs {
        s if s < 60 => format!("{s}s ago"),
        s if s < 3_600 => format!("{}m ago", s / 60),
        s if s < 86_400 => format!("{}h ago", s / 3_600),
        s => format!("{}d ago", s / 86_400),
    }
}

pub async fn crew(env: &Env, cmd: &CrewCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    match cmd {
        CrewCommand::Threads => {
            let threads = store.threads(50).map_err(err)?;
            let mut s = String::new();
            for (t, n, at) in &threads {
                let _ = writeln!(s, "{t:<28} {n:>4} message(s) · {}", when(*at));
            }
            if threads.is_empty() {
                s.push_str("No messages yet. Missions, campaigns and autopilots post here as they run.");
            }
            Ok(Outcome::ok(
                s.trim_end(),
                json!(
                    threads
                        .iter()
                        .map(|(t, n, at)| json!({"thread": t, "messages": n, "lastAt": at}))
                        .collect::<Vec<_>>()
                ),
            ))
        }
        CrewCommand::Show { thread, limit } => {
            let msgs = store.messages(thread, *limit).map_err(err)?;
            let mut s = String::new();
            for m in &msgs {
                let _ = writeln!(
                    s,
                    "{} {} → {} [{}]{}\n    {}",
                    when(m.created_at),
                    m.from_role,
                    m.to_role,
                    m.kind,
                    m.model
                        .as_ref()
                        .map(|x| format!(" {}:{x}", m.provider.as_deref().unwrap_or("")))
                        .unwrap_or_default(),
                    m.body
                );
            }
            if msgs.is_empty() {
                s.push_str("Nothing in this thread yet.");
            }
            Ok(Outcome::ok(s.trim_end(), json!(msgs)))
        }
        CrewCommand::Note { thread, to, text } => {
            let roles: Vec<&str> = CrewRole::ALL.iter().map(|r| r.as_str()).collect();
            if to != "all" && !roles.contains(&to.as_str()) {
                return Err(err(format!("to is all or one of {}", roles.join(", "))));
            }
            let body = text.join(" ");
            let id = store
                .post_message(&NewMessage {
                    thread: thread.clone(),
                    from_role: "you".into(),
                    to_role: to.clone(),
                    kind: "note".into(),
                    body,
                    ..NewMessage::default()
                })
                .map_err(err)?;
            Ok(Outcome::ok(
                format!("Noted for {to}; it reaches them in their next brief."),
                json!({ "id": id }),
            ))
        }
    }
}

fn read_charter(env: &Env, file: Option<&PathBuf>) -> Result<AutopilotCharter, Outcome> {
    match file {
        None => Ok(AutopilotCharter::default()),
        Some(f) => {
            let text = read_input(env, Some(f)).map_err(failure)?;
            serde_json::from_str(&text).map_err(|e| err(format!("charter: {e}")))
        }
    }
}

fn describe(st: &autopilot::AutopilotStatus) -> String {
    let c = &st.charter;
    let mut s = format!(
        "{} · {} · {}\nGoal: {}\nProgress: {} of {} shortlisted · {} of {} simulations · {} of {} missions\n",
        st.autopilot.name,
        st.autopilot.status.as_str(),
        st.autopilot.id,
        c.goal,
        st.shortlisted,
        c.target_shortlisted,
        st.sims_used,
        c.max_sims,
        st.missions.len(),
        c.max_missions
    );
    let _ = writeln!(
        s,
        "Boundaries: regions {} · data {} · methods {} · {} sims per mission · AI {}",
        if c.regions.is_empty() {
            "any".into()
        } else {
            c.regions.join(", ")
        },
        if c.categories.is_empty() {
            "any".into()
        } else {
            c.categories.join(", ")
        },
        c.strategies()
            .iter()
            .map(|d| d.label())
            .collect::<Vec<_>>()
            .join(", "),
        c.sims_per_mission,
        if c.use_ai { "on" } else { "off" }
    );
    if let Some(r) = &st.autopilot.stop_reason {
        let _ = writeln!(s, "Stopped: {r}");
    }
    for m in &st.missions {
        let _ = writeln!(
            s,
            "  {} {:<9} {} sims · {} shortlisted · {}",
            m.id,
            m.status.as_str(),
            m.sims,
            m.shortlisted,
            m.title
        );
    }
    s
}

pub async fn autopilot(env: &Env, cmd: &AutopilotCommand) -> Res {
    let ctx = signed_in(env).await?;
    let store = ctx.store.clone();
    let (engine, who) = crate::research::engine(env, &ctx).await;
    let out = match cmd {
        AutopilotCommand::New { name, file } => {
            let mut charter = read_charter(env, file.as_ref())?;
            // Without a charter file, AI is on only when a provider is connected.
            if file.is_none() {
                charter.use_ai = !who.starts_with("rules");
            }
            let id = engine.create_autopilot(name, &charter).map_err(err)?;
            let st = autopilot::status(&store, &id).map_err(err)?;
            Outcome::ok(
                format!("{}Start it with `pitwall autopilot start {id}`.", describe(&st)),
                json!(st),
            )
        }
        AutopilotCommand::List { trash } => {
            let list = store.autopilots(*trash).map_err(err)?;
            let mut s = String::new();
            let mut rows = Vec::new();
            for a in &list {
                let st = autopilot::status(&store, &a.id).map_err(err)?;
                let _ = writeln!(
                    s,
                    "{} {:<9} {:<28} {} of {} shortlisted · {} sims · {} missions",
                    a.id,
                    a.status.as_str(),
                    a.name,
                    st.shortlisted,
                    st.charter.target_shortlisted,
                    st.sims_used,
                    st.missions.len()
                );
                rows.push(st);
            }
            if list.is_empty() {
                s.push_str(
                    "No autopilots. `pitwall autopilot new <name>` creates one with the default charter.",
                );
            }
            Outcome::ok(s.trim_end(), json!(rows))
        }
        AutopilotCommand::Show { id } => {
            let st = autopilot::status(&store, id).map_err(err)?;
            Outcome::ok(describe(&st).trim_end(), json!(st))
        }
        AutopilotCommand::Edit { id, file } => {
            let charter = read_charter(env, Some(file))?;
            let a = store.autopilot(id).map_err(err)?;
            engine.edit_autopilot(id, &a.name, &charter).map_err(err)?;
            Outcome::ok("Saved; it applies from the next step.", json!(charter))
        }
        AutopilotCommand::Start { id, run } => {
            let task = engine.start_autopilot(id).map_err(err)?;
            if *run {
                env.prompt.progress(&format!("Running the autopilot with {who}…"));
                let stop = std::sync::atomic::AtomicBool::new(false);
                engine.run_autopilot(id, &stop).await.map_err(err)?;
            }
            let st = autopilot::status(&store, id).map_err(err)?;
            Outcome::ok(
                if *run {
                    describe(&st)
                } else {
                    format!("Started (task {task}). The desktop app runs it, or `pitwall run`.")
                },
                json!(st),
            )
        }
        AutopilotCommand::Pause { id } => {
            engine.pause_autopilot(id).map_err(err)?;
            Outcome::ok("Paused, with its missions.", json!({ "paused": id }))
        }
        AutopilotCommand::Resume { id } => {
            engine.resume_autopilot(id).map_err(err)?;
            Outcome::ok("Resumed, with its missions.", json!({ "resumed": id }))
        }
        AutopilotCommand::Stop { id } => {
            engine.stop_autopilot(id, "stopped by you").map_err(err)?;
            Outcome::ok(
                "Stopped, with its missions; their unsent simulations were cancelled.",
                json!({ "stopped": id }),
            )
        }
        AutopilotCommand::Delete { id } => {
            let a = store.autopilot(id).map_err(err)?;
            if matches!(
                a.status,
                pw_store::campaigns::RunStatus::Running | pw_store::campaigns::RunStatus::Paused
            ) {
                engine.stop_autopilot(id, "deleted").map_err(err)?;
            }
            store.delete_autopilot(id).map_err(err)?;
            Outcome::ok("Moved to the trash.", json!({ "deleted": id }))
        }
    };
    ctx.flush_calls();
    Ok(out)
}
