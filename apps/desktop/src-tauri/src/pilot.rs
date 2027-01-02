use crate::core::{CmdResult, CommandError, Core};
use pw_auto::Crew;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Capability {
    id: &'static str,
    screen: &'static str,
    label: &'static str,
    detail: &'static str,
    effect: &'static str,
    feature: Option<&'static str>,
}

const fn route(
    id: &'static str,
    screen: &'static str,
    label: &'static str,
    detail: &'static str,
) -> Capability {
    Capability {
        id,
        screen,
        label,
        detail,
        effect: "navigate",
        feature: None,
    }
}

const ACTIONS: &[Capability] = &[
    route(
        "home",
        "home",
        "Pit Wall",
        "See account, quota and current activity.",
    ),
    route(
        "missions",
        "missions",
        "Mission Control",
        "Plan experiments and inspect running campaigns.",
    ),
    route(
        "autopilot",
        "missions",
        "Campaign Autopilot",
        "Configure scope, research budget, scheduling and stop rules.",
    ),
    route(
        "workbench",
        "workbench",
        "Regular alpha",
        "Edit a Fast Expression and check it before simulating.",
    ),
    route(
        "invent",
        "workbench",
        "Invent",
        "Generate scoped candidates with rules or the AI Engineer.",
    ),
    route(
        "templates",
        "workbench",
        "Templates",
        "Choose a dataset and fields for each template placeholder.",
    ),
    route(
        "super",
        "workbench",
        "SuperAlpha",
        "Validate selection, count matches, and test combination weights.",
    ),
    route(
        "python",
        "workbench",
        "Python alpha",
        "Prepare and validate Python alpha code.",
    ),
    route(
        "decorrelate",
        "workbench",
        "Decorrelation",
        "Compare variants and their measured correlation and quality.",
    ),
    route(
        "harvest",
        "workbench",
        "Harvest",
        "Review promising simulation results.",
    ),
    route(
        "spc",
        "workbench",
        "SPC prompts",
        "Draft, execute and validate a prompt before competition submission.",
    ),
    Capability {
        feature: Some("ladder"),
        ..route(
            "ladder",
            "workbench",
            "Operator Ladder",
            "Explore fields and wrappers in successive rungs.",
        )
    },
    Capability {
        feature: Some("spc-research"),
        ..route(
            "spc-research",
            "workbench",
            "SPC Research Studio",
            "Review evidence and grounded repeat runs.",
        )
    },
    Capability {
        feature: Some("china-lab"),
        ..route(
            "china-lab",
            "workbench",
            "China Factor Lab",
            "Compare matched-sign CHN candidates.",
        )
    },
    route(
        "research",
        "research",
        "Research",
        "Record a hypothesis, method and holdout.",
    ),
    route(
        "compare",
        "research",
        "Experiment Compare",
        "Review a control and its variants on comparable evidence.",
    ),
    route(
        "queue",
        "queue",
        "Queue",
        "Inspect job status, results and controls.",
    ),
    route(
        "alphas",
        "alphas",
        "Alphas",
        "Filter cached alphas and inspect simulation results and checks.",
    ),
    route(
        "repair",
        "repair",
        "Alpha Repair",
        "Inspect failed BRAIN checks, limits and validated repair variants.",
    ),
    route(
        "portfolio",
        "portfolio",
        "Portfolio",
        "Review portfolio evidence and competition workflows.",
    ),
    route(
        "competitions",
        "portfolio",
        "Competitions",
        "Browse and inspect competitions your account can access.",
    ),
    route(
        "data",
        "data",
        "Data",
        "Inspect data scope, datasets, field coverage and operator availability.",
    ),
    route(
        "scopes",
        "data",
        "Data scopes",
        "Inspect mounted field catalogs and missing scopes.",
    ),
    route(
        "settings",
        "settings",
        "Settings",
        "Configure session, simulation and application preferences.",
    ),
    route(
        "providers",
        "settings",
        "AI & crew settings",
        "Select providers, models and token limits.",
    ),
    Capability {
        id: "inspect-alpha",
        effect: "navigate",
        ..route(
            "inspect-alpha",
            "alphas",
            "Inspect selected alpha",
            "Open the cached alpha details.",
        )
    },
    Capability {
        effect: "navigate",
        ..route(
            "repair-alpha",
            "repair",
            "Inspect failed checks",
            "Open repair with the eligible selected alpha.",
        )
    },
    Capability {
        effect: "navigate",
        ..route(
            "compare-alpha",
            "research",
            "Compare selected alpha",
            "Open Experiment Compare with the selected baseline.",
        )
    },
    Capability {
        effect: "navigate",
        ..route(
            "decorrelate-alpha",
            "workbench",
            "Decorrelate selected alpha",
            "Prepare the selected alpha in Decorrelation.",
        )
    },
    Capability {
        effect: "brain",
        ..route(
            "refresh-checks",
            "repair",
            "Refresh BRAIN checks",
            "Fetch new submission check results for the selected alpha. Does not submit.",
        )
    },
    Capability {
        effect: "browser",
        ..route(
            "browser-search",
            "research",
            "Open web search",
            "Open a search for your explicitly entered public query in the system browser.",
        )
    },
    Capability {
        effect: "web",
        ..route(
            "web-research",
            "research",
            "Research public sources",
            "Use a web-capable configured model to investigate an explicitly entered public question.",
        )
    },
    Capability {
        effect: "local",
        ..route(
            "save-experiment",
            "missions",
            "Save bounded experiment",
            "Create a scoped draft experiment for review. Does not start simulations.",
        )
    },
];

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Context {
    screen: String,
    alpha_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    account: String,
    actions: Vec<Capability>,
    evidence: Option<Value>,
    scopes: Vec<pw_store::catalog::ScopeKey>,
    latest_run: Option<Run>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    id: String,
    status: &'static str,
    goal: String,
    budget: u64,
    campaigns: usize,
}

const LATEST_RUN: &str = "research.pilot.latest";

#[derive(Serialize)]
pub(crate) struct Reply {
    answer: String,
    action: Option<String>,
    source: &'static str,
}

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new("invalid", message)
}

fn enabled(action: &Capability, private_china: bool) -> bool {
    action.feature.is_none_or(pw_auto::features::is_enabled)
        && (action.feature != Some("china-lab") || private_china)
}

fn visible_reply(text: &str, unavailable: &[&Capability]) -> bool {
    let normalized = text.to_ascii_lowercase().replace(['-', '_'], " ");
    unavailable.iter().all(|action| {
        !normalized.contains(&action.id.replace('-', " "))
            && !normalized.contains(&action.label.to_ascii_lowercase())
    })
}

fn recommendations(snapshot: &Snapshot, screen: &str, question: Option<&str>) -> Vec<Capability> {
    let question = question.unwrap_or_default().to_ascii_lowercase();
    let preferred: &[&str] = if question.contains("fail") || question.contains("check") {
        &["repair-alpha", "repair", "refresh-checks"]
    } else if question.contains("decorrelat") || question.contains("correlation") {
        &["decorrelate-alpha", "decorrelate"]
    } else if question.contains("idea") || question.contains("experiment") {
        &["invent", "save-experiment", "compare"]
    } else {
        &[]
    };
    let mut actions: Vec<_> = snapshot
        .actions
        .iter()
        .copied()
        .filter(|a| preferred.contains(&a.id))
        .collect();
    actions.sort_by_key(|action| preferred.iter().position(|id| *id == action.id));
    for action in &snapshot.actions {
        if actions.len() >= 5 {
            break;
        }
        if action.screen == screen && !actions.iter().any(|a| a.id == action.id) {
            actions.push(*action);
        }
    }
    actions
}

impl Core {
    async fn pilot_snapshot(&self, context: &Context) -> CmdResult<Snapshot> {
        crate::require_feature("research-pilot")?;
        let (cap, store) = self.gate().await?;
        if !ACTIONS.iter().any(|a| a.screen == context.screen) {
            return Err(invalid("Choose a Pitwall workspace."));
        }
        let private_china =
            pw_auto::features::is_enabled("china-lab") && self.china_lab_store().await.is_ok();
        let alpha = match context.alpha_id.as_deref() {
            Some(id) if id.len() <= 32 && !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                store.alpha(id).ok()
            }
            _ => None,
        };
        let evidence = if let Some(alpha) = &alpha {
            let checks = store.alpha_checks(&alpha.id)?;
            Some(json!({
                "alphaId": alpha.id,
                "scope": alpha.settings.as_ref().map(|s| json!({"instrumentType": s.instrument_type, "region": s.region, "delay": s.delay, "universe": s.universe})),
                "metrics": alpha.in_sample.as_ref().map(|m| json!({"sharpe": m.sharpe, "fitness": m.fitness, "turnover": m.turnover, "returns": m.returns, "drawdown": m.drawdown})),
                "checks": checks.iter().take(24).map(|c| json!({"name": c.name, "result": c.result, "value": c.value, "limit": c.limit, "fetchedAt": c.fetched_at})).collect::<Vec<_>>()
            }))
        } else {
            None
        };
        let repair = if let Some(alpha) = &alpha {
            store.repair_eligible(&alpha.id)?
        } else {
            false
        };
        let positive = alpha
            .as_ref()
            .and_then(|a| a.in_sample.as_ref())
            .is_some_and(|m| m.returns.is_some_and(|n| n > 0.0) && m.sharpe.is_some_and(|n| n > 0.0));
        let scopes = store.catalog_scopes()?;
        let actions = ACTIONS
            .iter()
            .filter(|a| enabled(a, private_china))
            .filter(|a| match a.id {
                "repair-alpha" => repair,
                "refresh-checks" => repair && positive,
                "decorrelate-alpha" => alpha
                    .as_ref()
                    .is_some_and(|a| a.regular.as_ref().and_then(|c| c.code.as_ref()).is_some()),
                "inspect-alpha" | "compare-alpha" => alpha.is_some(),
                "save-experiment" => !scopes.is_empty(),
                _ => true,
            })
            .copied()
            .collect();
        let latest_run = if let Some(id) = store.meta(LATEST_RUN)? {
            store
                .mission(&id)
                .ok()
                .filter(|m| m.deleted_at.is_none())
                .and_then(|m| {
                    let mut plan = pw_auto::spec::MissionPlan::from_value(&m.plan).ok()?;
                    plan.retotal();
                    Some(Run {
                        id: m.id,
                        status: m.status.as_str(),
                        goal: m.intent,
                        budget: plan.estimated_sims,
                        campaigns: plan.campaigns.len(),
                    })
                })
        } else {
            None
        };
        Ok(Snapshot {
            account: cap.user_id().to_string(),
            actions,
            evidence,
            scopes,
            latest_run,
        })
    }
}

#[tauri::command]
pub(crate) async fn pilot_context(core: State<'_, Arc<Core>>, context: Context) -> CmdResult<Snapshot> {
    core.pilot_snapshot(&context).await
}

#[tauri::command]
pub(crate) async fn pilot_ask(
    core: State<'_, Arc<Core>>,
    context: Context,
    question: String,
    use_model: bool,
    share_evidence: bool,
    active_view: Option<String>,
) -> CmdResult<Reply> {
    let question = question.trim();
    if question.is_empty() || question.chars().count() > 1_200 {
        return Err(invalid("Enter a question of up to 1,200 characters."));
    }
    let snapshot = core.pilot_snapshot(&context).await?;
    let suggestions = recommendations(&snapshot, &context.screen, Some(question));
    let question_lower = question.to_ascii_lowercase();
    let saved_failures = snapshot
        .evidence
        .as_ref()
        .and_then(|e| e["checks"].as_array())
        .map(|checks| {
            checks
                .iter()
                .filter(|c| matches!(c["result"].as_str(), Some("FAIL" | "WARNING" | "WARN")))
                .take(3)
                .map(|c| {
                    let label = c["name"].as_str().unwrap_or("BRAIN check").replace('_', " ");
                    let display = |key: &str| {
                        c[key]
                            .as_f64()
                            .map_or_else(|| "unavailable".into(), |number| format!("{number:.3}"))
                    };
                    format!(
                        "{label} — measured {}, BRAIN limit {}.",
                        display("value"),
                        display("limit")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|s| !s.is_empty());
    let fallback = Reply {
        answer: if let Some(failures) =
            saved_failures.filter(|_| question_lower.contains("fail") || question_lower.contains("check"))
        {
            format!("Saved failed checks and warnings for the selected alpha:\n{failures}")
        } else {
            suggestions.first().map_or(
                "Select a workspace or a cached alpha to get started.".into(),
                |a| a.detail.into(),
            )
        },
        action: suggestions.first().map(|a| a.id.into()),
        source: "Pitwall rules",
    };
    if !use_model {
        return Ok(fallback);
    }
    let (cap, store) = core.gate().await?;
    if cap.user_id() != snapshot.account {
        return Err(invalid("The signed-in account changed."));
    }
    core.ensure_crew(cap.user_id(), &store, false).await;
    let unavailable: Vec<_> = ACTIONS
        .iter()
        .filter(|a| a.feature.is_some() && !snapshot.actions.iter().any(|b| b.id == a.id))
        .collect();
    if !visible_reply(question, &unavailable) {
        return Ok(fallback);
    }
    let view = active_view.filter(|v| v.chars().count() <= 80 && visible_reply(v, &unavailable));
    let allowed: Vec<_> = snapshot
        .actions
        .iter()
        .filter(|a| share_evidence || !a.id.ends_with("-alpha") && a.id != "refresh-checks")
        .collect();
    let facts = json!({
        "question": question, "workspace": context.screen, "view": view,
        "capabilities": allowed,
        "evidence": if share_evidence { snapshot.evidence } else { None }
    });
    let Some(answer) = core.research().crew.pilot(&facts).await else {
        return Ok(fallback);
    };
    let Some(text) = answer["answer"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 2_400 && visible_reply(s, &unavailable))
    else {
        return Ok(fallback);
    };
    let action = answer["action"]
        .as_str()
        .filter(|id| allowed.iter().any(|a| a.id == *id))
        .map(str::to_owned);
    Ok(Reply {
        answer: text.into(),
        action,
        source: "AI guidance",
    })
}

#[tauri::command]
pub(crate) async fn pilot_execute(
    core: State<'_, Arc<Core>>,
    app: AppHandle,
    context: Context,
    account: String,
    action: String,
    argument: Option<String>,
) -> CmdResult<Value> {
    let snapshot = core.pilot_snapshot(&context).await?;
    if account != snapshot.account {
        return Err(invalid("The signed-in account changed."));
    }
    if matches!(
        action.as_str(),
        "start-run" | "pause-run" | "resume-run" | "stop-run"
    ) {
        let run = snapshot
            .latest_run
            .ok_or_else(|| invalid("No Pilot experiment is active."))?;
        let request: Value = serde_json::from_str(argument.as_deref().unwrap_or_default())
            .map_err(|_| invalid("Review the latest experiment first."))?;
        if request["id"] != run.id
            || request["budget"].as_u64() != Some(run.budget)
            || request["status"] != run.status
        {
            return Err(invalid(
                "The experiment changed. Refresh and review it before continuing.",
            ));
        }
        if action == "start-run" {
            if run.status != "draft" || run.budget == 0 || run.budget > 25 {
                return Err(invalid(
                    "Start an eligible draft with a total budget of at most 25 simulations.",
                ));
            }
            core.mission_start(&run.id).await?;
        } else {
            let command = action.strip_suffix("-run").unwrap_or_default();
            core.mission_action(&run.id, command).await?;
        }
        return Ok(
            json!({"message": format!("Experiment control applied: {}.", action.trim_end_matches("-run")), "missionId": run.id}),
        );
    }
    if !snapshot.actions.iter().any(|a| a.id == action) {
        return Err(invalid("This action is unavailable in the current context."));
    }
    match action.as_str() {
        "refresh-checks" => {
            core.submission_fetch(context.alpha_id.as_deref().unwrap_or_default(), "checks")
                .await?;
            Ok(json!({"message": "BRAIN checks refreshed."}))
        }
        "browser-search" => {
            let query = argument.as_deref().unwrap_or_default().trim();
            if query.is_empty() || query.chars().count() > 200 {
                return Err(invalid("Enter a public search query of up to 200 characters."));
            }
            let mut url =
                reqwest::Url::parse("https://www.google.com/search").map_err(|e| invalid(e.to_string()))?;
            url.query_pairs_mut().append_pair("q", query);
            app.opener()
                .open_url(url.as_str(), None::<&str>)
                .map_err(|e| invalid(e.to_string()))?;
            Ok(json!({"message": "Opened your public search in the system browser."}))
        }
        "web-research" => {
            let question = argument.as_deref().unwrap_or_default().trim();
            if question.is_empty() || question.chars().count() > 400 {
                return Err(invalid(
                    "Enter a public research question of up to 400 characters.",
                ));
            }
            let models = core.research_models().await?;
            let mut searchable = models.into_iter().filter(|m| m.can_search).peekable();
            let fallback = searchable.peek().cloned();
            let model = searchable
                .find(|m| m.is_default)
                .or(fallback)
                .ok_or_else(|| invalid("Enable a web-capable provider in AI & crew settings first."))?;
            let research = core
                .public_research(question.into(), (model.provider, model.model), Vec::new(), true)
                .await?;
            Ok(json!({"message": "Grounded research completed.", "report": research}))
        }
        "save-experiment" => {
            let value: Value = serde_json::from_str(argument.as_deref().unwrap_or_default())
                .map_err(|_| invalid("Enter a goal and simulation budget."))?;
            let goal = value["goal"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().count() <= 200)
                .ok_or_else(|| invalid("Enter a goal of up to 200 characters."))?;
            let budget = value["budget"]
                .as_u64()
                .filter(|n| (1..=25).contains(n))
                .ok_or_else(|| invalid("Choose a budget from 1 to 25 simulations."))?
                as u32;
            let scope: pw_store::catalog::ScopeKey = serde_json::from_value(value["scope"].clone())
                .map_err(|_| invalid("Choose a mounted data scope."))?;
            if !snapshot.scopes.contains(&scope) {
                return Err(invalid("This scope is outside your local catalog."));
            }
            let result = core.quota_experiment(goal.into(), scope, budget).await?;
            let (cap, store) = core.gate().await?;
            if cap.user_id() != account {
                return Err(invalid("The signed-in account changed."));
            }
            store.set_meta(LATEST_RUN, &result.mission.id)?;
            Ok(
                json!({"message": "Experiment saved in Mission Control. Review it before starting.", "missionId": result.mission.id}),
            )
        }
        _ => Err(invalid("This is a navigation action.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_features_are_filtered_before_use() {
        let china = ACTIONS.iter().find(|a| a.id == "china-lab").unwrap();
        assert!(!enabled(china, false));
        assert!(!visible_reply("Open China Factor Lab", &[china]));
        assert!(visible_reply("Test a smaller window in Invent", &[china]));
    }

    #[test]
    fn suggested_actions_come_from_the_filtered_catalog() {
        let actions = ACTIONS.iter().copied().filter(|a| a.id == "repair").collect();
        let snapshot = Snapshot {
            account: "test".into(),
            actions,
            evidence: None,
            scopes: Vec::new(),
            latest_run: None,
        };
        let suggestions = recommendations(&snapshot, "alphas", Some("what checks failed?"));
        assert_eq!(suggestions.iter().map(|a| a.id).collect::<Vec<_>>(), ["repair"]);
    }
}
