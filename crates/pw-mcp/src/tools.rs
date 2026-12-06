//! The governed tools. Read tools return data from the local database; proposals wait for the
//! researcher. Expressions are withheld unless the privacy mode is "AI provider: with expressions".

use pw_ai::PrivacyMode;
use pw_ai::agent::ToolHost;
use pw_auto::ai::CrewTools;
use pw_store::alphas::{AlphaFilter, AlphaOrder};
use pw_store::campaigns::Stage;
use pw_store::catalog::ScopeKey;
use pw_store::integrity::CorrelationScope;
use serde_json::{Value, json};

use crate::Server;

const WITHHELD: &str = "<withheld by the researcher's privacy mode>";

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

fn tool(name: &str, title: &str, description: &str, schema: Value, read_only: bool) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": schema,
        "annotations": {"readOnlyHint": read_only, "destructiveHint": false, "openWorldHint": false},
    })
}

/// Every tool, with its input schema.
pub fn tool_list() -> Vec<Value> {
    let s = |d: &str| json!({"type": "string", "description": d});
    let i = |d: &str| json!({"type": "integer", "description": d});
    vec![
        tool(
            "account_access",
            "What this account may use",
            "The regions, delays, universes and neutralizations this BRAIN account may use (as BRAIN reports them), and how much of the catalog and of the researcher's alphas is stored for each scope. Use only these scopes.",
            obj(json!({}), &[]),
            true,
        ),
        tool(
            "search_fields",
            "Search data fields",
            "Search the synced field catalog by words in the id or description. Optionally limit to one scope.",
            obj(
                json!({"query": s("Words to search for"), "region": s("A region this account may use (see account_access)"), "delay": i("0 or 1"), "universe": s("A universe this account may use in that region"), "limit": i("At most 25")}),
                &["query"],
            ),
            true,
        ),
        tool(
            "check_expression",
            "Check an expression",
            "Compile a Fast Expression with Pitwall's compiler: errors, warnings, fields, data categories and the structure class (single field, single dataset, cross-dataset, wide).",
            obj(json!({"expression": s("The Fast Expression")}), &["expression"]),
            true,
        ),
        tool(
            "coverage",
            "Coverage by pyramid",
            "Submitted alphas per (region, delay, data category). Pyramids with fewer than three are under-covered.",
            obj(json!({}), &[]),
            true,
        ),
        tool(
            "list_datasets",
            "Datasets in a scope",
            "Datasets synced for a scope, with category, coverage, value score, crowding and pyramid multiplier.",
            obj(
                json!({"region": s("A region this account may use (see account_access)"), "delay": i("0 or 1"), "universe": s("A universe this account may use in that region")}),
                &["region", "universe"],
            ),
            true,
        ),
        tool(
            "list_alphas",
            "List alphas",
            "The researcher's mirrored alphas, best Sharpe first.",
            obj(
                json!({"region": s("A region this account may use (see account_access)"), "status": s("UNSUBMITTED or ACTIVE"), "minSharpe": json!({"type": "number"}), "limit": i("At most 100")}),
                &[],
            ),
            true,
        ),
        tool(
            "get_alpha",
            "Get an alpha",
            "One alpha: settings, in-sample statistics, checks, and its code when the privacy mode allows.",
            obj(json!({"alphaId": s("The alpha id")}), &["alphaId"]),
            true,
        ),
        tool(
            "alpha_integrity",
            "Deflated Sharpe",
            "How much of an alpha's Sharpe survives the search that produced it: the deflated Sharpe against its expression family, with assumptions.",
            obj(json!({"alphaId": s("The alpha id")}), &["alphaId"]),
            true,
        ),
        tool(
            "local_correlation",
            "Most correlated alphas",
            "The researcher's alphas whose daily PnL most closely tracks this one (last four years).",
            obj(
                json!({"alphaId": s("The alpha id"), "scope": json!({"type": "string", "enum": ["sameRegion", "submitted", "all"]}), "top": i("At most 50")}),
                &["alphaId"],
            ),
            true,
        ),
        tool(
            "pnl_summary",
            "Daily PnL summary",
            "Summary statistics of an alpha's daily PnL (never the series itself): days, Sharpe, recent Sharpe, maximum drawdown.",
            obj(json!({"alphaId": s("The alpha id")}), &["alphaId"]),
            true,
        ),
        tool(
            "search_records",
            "Search the researcher's records",
            "Full-text search over the researcher's hypotheses, decisions, notes, lessons, missions, campaigns, journals, crew messages and templates; best matches first, each with its kind, the id to open and the matching passage. Cite what you use.",
            obj(
                json!({"question": s("Words or a question"), "limit": i("At most 30")}),
                &["question"],
            ),
            true,
        ),
        tool(
            "list_lessons",
            "Verified lessons",
            "Lessons the researcher verified from earlier campaigns.",
            obj(json!({}), &[]),
            true,
        ),
        tool(
            "list_missions",
            "List missions",
            "Missions with their status and budgets.",
            obj(json!({}), &[]),
            true,
        ),
        tool(
            "get_mission",
            "Get a mission",
            "A mission's plan, its campaigns' funnels and the latest journal entries.",
            obj(json!({"missionId": s("The mission id")}), &["missionId"]),
            true,
        ),
        tool(
            "get_campaign",
            "Get a campaign",
            "A campaign's spec, funnel, rejections by gate and candidates (expressions withheld unless the privacy mode allows).",
            obj(
                json!({"campaignId": s("The campaign id"), "stage": s("Only candidates at this stage, e.g. described"), "limit": i("At most 100")}),
                &["campaignId"],
            ),
            true,
        ),
        tool(
            "osmosis_compare",
            "Compare Osmosis methods",
            "Every Osmosis allocation method side by side on a scope's submitted alphas, with the recommendation and reasons.",
            obj(
                json!({"region": s("A region this account may use (see account_access)"), "delay": i("0 or 1"), "universe": s("A universe this account may use in that region")}),
                &["region", "universe"],
            ),
            true,
        ),
        tool(
            "propose_mission",
            "Propose a mission",
            "Draft a mission from a description of what to research. The researcher reviews the plan and starts it; nothing runs now.",
            obj(
                json!({"intent": s("What to research, in plain words: regions, data, structure, turnover, simulations")}),
                &["intent"],
            ),
            false,
        ),
        tool(
            "propose_candidate",
            "Propose an expression",
            "Suggest an expression for a running campaign, with its economic rationale. It is simulated only after the researcher approves it, within the campaign's budget.",
            obj(
                json!({"campaignId": s("The campaign id"), "expression": s("A Fast Expression using at most two data fields"), "rationale": s("Why it should work: the mechanism")}),
                &["campaignId", "expression", "rationale"],
            ),
            false,
        ),
        tool(
            "add_note",
            "Add a journal note",
            "Write a note into a mission's or campaign's journal.",
            obj(
                json!({"missionId": s("A mission id"), "campaignId": s("A campaign id"), "text": s("The note")}),
                &["text"],
            ),
            false,
        ),
    ]
}

fn str_arg<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}

fn need<'a>(args: &'a Value, k: &str) -> Result<&'a str, String> {
    str_arg(args, k).ok_or_else(|| format!("{k} is required"))
}

/// The scope named by `region`, `delay` and `universe`, among those the account may use (or has a
/// synced catalog for); the instrument type comes from there.
fn scope_of(store: &pw_store::Store, args: &Value) -> Option<ScopeKey> {
    let region = str_arg(args, "region")?.to_ascii_uppercase();
    let universe = str_arg(args, "universe")?.to_ascii_uppercase();
    let delay = args.get("delay").and_then(Value::as_u64).unwrap_or(1) as u8;
    let mut known = store.accessible_scopes().unwrap_or_default();
    known.extend(store.catalog_scopes().unwrap_or_default());
    known
        .into_iter()
        .find(|s| s.region == region && s.delay == delay && s.universe == universe)
}

fn store_err(e: pw_store::StoreError) -> String {
    e.to_string()
}

/// Removes code and expressions from a value when the privacy mode does not allow them out.
fn redact(privacy: PrivacyMode, mut v: Value) -> Value {
    if privacy == PrivacyMode::ProviderFull {
        return v;
    }
    fn walk(v: &mut Value) {
        match v {
            Value::Object(o) => {
                for (k, x) in o.iter_mut() {
                    if matches!(k.as_str(), "code" | "expression" | "template") && x.is_string() {
                        *x = Value::String(WITHHELD.into());
                    } else {
                        walk(x);
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut v);
    v
}

pub async fn call(server: &Server, name: &str, args: &Value) -> Result<Value, String> {
    let store = &server.store;
    let crew_tools = |scope: Option<ScopeKey>| CrewTools::new(store.clone(), scope);
    let out = match name {
        "search_fields" => {
            let input = json!({"query": need(args, "query")?, "limit": args.get("limit").and_then(Value::as_u64).unwrap_or(15).min(25)});
            crew_tools(scope_of(store, args))
                .call("search_fields", &input)
                .await?
        }
        // The agent wrote the expression, so checking it sends nothing new out.
        "check_expression" => {
            return crew_tools(None)
                .call(
                    "check_expression",
                    &json!({"expression": need(args, "expression")?}),
                )
                .await;
        }
        "coverage" | "list_lessons" => crew_tools(None).call(name, &json!({})).await?,
        "search_records" => {
            let question = need(args, "question")?;
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(10).min(30) as u32;
            let hits = store.recall(question, limit).map_err(store_err)?;
            let hits: Vec<Value> = hits
                .into_iter()
                .map(|h| {
                    // A template's text is code: it leaves only when the privacy mode allows.
                    let code = h.kind == "template" && server.privacy != PrivacyMode::ProviderFull;
                    json!({
                        "kind": h.kind,
                        "ref": h.r#ref,
                        "date": pw_store::series::date_string(h.at.div_euclid(86_400_000) as i32),
                        "title": h.title,
                        "passage": if code { WITHHELD.to_string() } else { h.snippet },
                    })
                })
                .collect();
            json!({ "question": question, "hits": hits })
        }
        "account_access" => json!({
            "access": store.access().map_err(store_err)?,
            "fetchedAt": store.access_fetched_at().map_err(store_err)?,
            "scopes": store.scope_status().map_err(store_err)?,
        }),
        "list_datasets" => {
            let s = scope_of(store, args)
                .ok_or("name a region, delay and universe this account may use (see account_access)")?;
            crew_tools(None)
                .call(
                    "list_datasets",
                    &json!({"region": s.region, "delay": s.delay, "universe": s.universe}),
                )
                .await?
        }
        "list_alphas" => {
            let rows = store
                .alphas(&AlphaFilter {
                    region: str_arg(args, "region").map(str::to_uppercase),
                    status: str_arg(args, "status").map(str::to_uppercase),
                    min_sharpe: args.get("minSharpe").and_then(Value::as_f64),
                    order: AlphaOrder::SharpeDesc,
                    limit: Some(args.get("limit").and_then(Value::as_u64).unwrap_or(30).min(100) as u32),
                    ..AlphaFilter::default()
                })
                .map_err(store_err)?;
            json!({ "alphas": rows })
        }
        "get_alpha" => {
            let a = store.alpha(need(args, "alphaId")?).map_err(store_err)?;
            serde_json::to_value(a).unwrap_or_default()
        }
        "alpha_integrity" => {
            let id = need(args, "alphaId")?;
            let fi = store
                .family_integrity(id, pw_store::integrity::ASSUMED_IS_DAYS)
                .map_err(store_err)?;
            json!({ "alphaId": id, "integrity": fi })
        }
        "local_correlation" => {
            let id = need(args, "alphaId")?;
            let scope = match str_arg(args, "scope") {
                Some("submitted") => CorrelationScope::Submitted,
                Some("all") => CorrelationScope::All,
                _ => CorrelationScope::SameRegion,
            };
            let top = args.get("top").and_then(Value::as_u64).unwrap_or(10).clamp(1, 50) as usize;
            match store.local_correlations(id, scope, top).map_err(store_err)? {
                Some(c) => json!({ "alphaId": id, "correlated": c }),
                None => {
                    json!({ "alphaId": id, "correlated": null, "note": "daily PnL is not synced for this alpha" })
                }
            }
        }
        "pnl_summary" => {
            let id = need(args, "alphaId")?;
            match store.series(id, pw_sync::pnl::PNL).map_err(store_err)? {
                None => json!({ "alphaId": id, "note": "daily PnL is not synced for this alpha" }),
                Some(s) => {
                    let all = pw_quant::Moments::of(&s.values);
                    let recent = pw_quant::Moments::of(&s.values[s.values.len().saturating_sub(504)..]);
                    let mut peak = 0.0_f64;
                    let mut cum = 0.0_f64;
                    let mut max_dd = 0.0_f64;
                    for v in &s.values {
                        cum += v;
                        peak = peak.max(cum);
                        max_dd = max_dd.max(peak - cum);
                    }
                    json!({
                        "alphaId": id,
                        "days": s.values.len(),
                        "firstDay": s.days.first(), "lastDay": s.days.last(),
                        "sharpe": all.map(|m| m.annual_sharpe()),
                        "recentSharpe": recent.map(|m| m.annual_sharpe()),
                        "totalPnl": cum,
                        "maxDrawdown": max_dd,
                        "skew": all.map(|m| m.skew), "kurtosis": all.map(|m| m.kurtosis),
                    })
                }
            }
        }
        "list_missions" => {
            let ms = store.missions(false).map_err(store_err)?;
            json!({ "missions": ms.iter().map(|m| json!({
                "id": m.id, "status": m.status, "intent": m.intent, "mode": m.mode, "planner": m.planner,
                "title": m.plan.get("title"), "estimatedSims": m.plan.get("estimatedSims"), "createdAt": m.created_at,
            })).collect::<Vec<_>>() })
        }
        "get_mission" => {
            let id = need(args, "missionId")?;
            let m = store.mission(id).map_err(store_err)?;
            let campaigns = store.campaigns(Some(id), false).map_err(store_err)?;
            let mut cs = Vec::new();
            for c in &campaigns {
                cs.push(json!({
                    "campaign": c,
                    "funnel": store.funnel(&c.id).map_err(store_err)?,
                    "rejectionsByGate": store.rejections_by_gate(&c.id).map_err(store_err)?,
                }));
            }
            let journal = store.journal_entries(None, Some(id), 40).map_err(store_err)?;
            json!({ "mission": m, "campaigns": cs, "journal": journal })
        }
        "get_campaign" => {
            let id = need(args, "campaignId")?;
            let c = store.campaign(id).map_err(store_err)?;
            let stages: Vec<Stage> = match str_arg(args, "stage") {
                Some(s) => vec![Stage::parse(s).map_err(store_err)?],
                None => vec![Stage::Shortlisted, Stage::Described, Stage::Robust, Stage::Local],
            };
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(30).min(100) as u32;
            json!({
                "campaign": c,
                "spec": store.campaign_spec(id).map_err(store_err)?.spec,
                "funnel": store.funnel(id).map_err(store_err)?,
                "rejectionsByGate": store.rejections_by_gate(id).map_err(store_err)?,
                "candidates": store.candidates(id, &stages, Some(limit)).map_err(store_err)?,
            })
        }
        "osmosis_compare" => {
            let s = scope_of(store, args)
                .ok_or("name a region, delay and universe this account may use (see account_access)")?;
            let c = pw_auto::osmosis::compare(store, &s, &pw_auto::osmosis::Options::default())
                .map_err(|e| e.to_string())?;
            pw_auto::osmosis::facts(&c)
        }
        "propose_mission" => {
            let intent = need(args, "intent")?;
            let id = server
                .engine
                .plan_mission(intent)
                .await
                .map_err(|e| e.to_string())?;
            let m = store.mission(&id).map_err(store_err)?;
            store
                .journal(
                    None,
                    Some(&id),
                    "agent",
                    &format!("mcp:{}", server.client()),
                    &format!("Proposed by an outside agent: {intent}"),
                    &Value::Null,
                )
                .map_err(store_err)?;
            json!({
                "missionId": id,
                "status": "draft",
                "title": m.plan.get("title"),
                "summary": m.plan.get("summary"),
                "campaigns": m.plan.get("campaigns").and_then(Value::as_array).map(|cs| cs.iter().map(|c| json!({
                    "name": c.get("name"), "objective": c.get("objective"), "sims": c.pointer("/spec/budget/sims"),
                })).collect::<Vec<_>>()),
                "next": "The researcher reviews this draft and presses Start in Mission Control. Nothing runs until then.",
            })
        }
        "propose_candidate" => {
            let id = server
                .engine
                .propose_candidate(
                    need(args, "campaignId")?,
                    need(args, "expression")?,
                    need(args, "rationale")?,
                    &format!("mcp:{}", server.client()),
                )
                .map_err(|e| e.to_string())?;
            return Ok(json!({
                "proposal": id,
                "next": "Waiting for the researcher's approval in Mission Control; once approved it is simulated within the campaign's budget.",
            }));
        }
        "add_note" => {
            let text = need(args, "text")?;
            let entry = store
                .journal(
                    str_arg(args, "campaignId"),
                    str_arg(args, "missionId"),
                    "agent",
                    &format!("mcp:{}", server.client()),
                    text,
                    &Value::Null,
                )
                .map_err(store_err)?;
            return Ok(json!({ "entry": entry }));
        }
        other => return Err(format!("unknown tool {other}")),
    };
    Ok(redact(server.privacy, out))
}
