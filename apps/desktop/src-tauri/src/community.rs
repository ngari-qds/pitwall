use crate::core::{CmdResult, CommandError, Core};
use pw_auto::Crew;
use pw_store::community::{CommunityChart, CommunityDraft, CommunityEdit};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use tauri::State;

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new("invalid", message)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CommunityRequest {
    kind: String,
    topic: String,
    notes: String,
    urls: Vec<String>,
    comparison: Option<(String, [String; 2])>,
}

#[tauri::command]
pub(crate) async fn community_access(core: State<'_, Arc<Core>>) -> CmdResult<bool> {
    core.gate().await?;
    Ok(core.owner_home().is_ok())
}

#[tauri::command]
pub(crate) async fn community_generate(
    core: State<'_, Arc<Core>>,
    request: CommunityRequest,
) -> CmdResult<Vec<CommunityDraft>> {
    core.owner_home()?;
    let (session, store) = core.gate().await?;
    let topic = request.topic.trim();
    let normalized = topic
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if normalized.is_empty()
        || normalized.len() > 230
        || topic.chars().count() > 160
        || request.notes.chars().count() > 2_000
        || request.urls.len() > 4
        || !matches!(
            request.kind.as_str(),
            "question" | "tip" | "idea" | "discussion" | "feedback"
        )
    {
        return Err(invalid(
            "Enter a short research topic, up to 2,000 characters of notes, and at most four public sources.",
        ));
    }
    core.ensure_crew(session.user_id(), &store, false).await;
    let crew = core.research().crew.clone();
    if crew.name().starts_with("rules") {
        return Err(invalid(
            "Enable a text provider in Settings → AI & crew to generate a draft.",
        ));
    }
    let mut evidence = format!("topic:{normalized}");
    let mut comparison = None;
    let mut chart = None;
    if let Some((hypothesis, [left, right])) = request.comparison {
        let view = store.hypothesis_view(&hypothesis)?;
        let find = |id: &str| {
            view.trials
                .iter()
                .find(|trial| trial.id == id && trial.state == "done")
        };
        let a = find(&left).ok_or_else(|| invalid("Choose a completed baseline on this hypothesis."))?;
        let b = find(&right).ok_or_else(|| invalid("Choose a completed variant on this hypothesis."))?;
        let (Some(a_id), Some(b_id)) = (a.alpha_id.as_ref(), b.alpha_id.as_ref()) else {
            return Err(invalid("Both runs must have a BRAIN alpha."));
        };
        if a_id == b_id {
            return Err(invalid("Choose two different completed runs."));
        }
        let values = |trial: &pw_store::research::LedgerTrial| {
            let row = [trial.sharpe?, trial.fitness?, trial.turnover?];
            row.iter().all(|value| value.is_finite()).then_some(row)
        };
        let original = values(a).ok_or_else(|| invalid("Baseline metrics are missing."))?;
        let variant = values(b).ok_or_else(|| invalid("Variant metrics are missing."))?;
        let mut ids = [a_id, b_id];
        ids.sort();
        evidence = serde_json::to_string(&ids).map_err(|error| invalid(error.to_string()))?;
        comparison = Some(json!({
            "period": "in-sample", "metrics": ["Sharpe", "Fitness", "Turnover (fraction)"],
            "baseline": original, "variant": variant, "baselineSettings": a.settings, "variantSettings": b.settings,
        }));
        chart = Some(CommunityChart { original, variant });
    }
    let previous = store.community_drafts(None)?;
    let titles: Vec<_> = previous.iter().take(40).map(|draft| &draft.title).collect();
    let mut sources = Vec::new();
    let mut links = Vec::new();
    for url in request.urls {
        let page = core.read_public_page(url).await?;
        if links.contains(&page.url) {
            continue;
        }
        links.push(page.url.clone());
        sources.push(json!({ "title": page.title, "excerpt": pw_auto::web::clip(&page.text, 2_500) }));
    }
    let output = crew
        .community_write(&json!({
            "kind": request.kind, "topic": topic, "notes": request.notes,
            "priorTitles": titles, "approvedSources": sources, "comparison": comparison,
        }))
        .await
        .map_err(|error| CommandError::new("ai", error))?;
    let title = output["title"].as_str().unwrap_or_default().trim();
    let body = output["body"].as_str().unwrap_or_default().trim();
    if title.is_empty() || body.is_empty() || body.contains("https://") || body.contains("http://") {
        return Err(invalid(
            "The model returned an incomplete draft or added unverified links. Try again with clearer notes.",
        ));
    }
    let title = title.to_owned();
    let body = if links.is_empty() {
        body.to_owned()
    } else {
        format!(
            "{body}\n\n## Sources reviewed\n{}",
            links
                .iter()
                .map(|url| format!("- {url}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    };
    // Bind the saved draft to the account that authorized the request.
    core.owner_home()?;
    let (current, _) = core.gate().await?;
    if current.user_id() != session.user_id() {
        return Err(invalid("The active BRAIN account changed."));
    }
    let chart_brief = output["chartBrief"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    crate::care::blocking(move || {
        store.community_drafts(Some(CommunityEdit::Save {
            id: None,
            kind: request.kind,
            title,
            body,
            evidence: Some(evidence),
            chart,
            chart_brief,
        }))
    })
    .await
}
