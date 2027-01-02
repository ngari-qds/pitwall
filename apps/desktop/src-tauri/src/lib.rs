//! The Pitwall desktop app: a Tauri window over the Rust core.
//!
//! The web view gets a small, typed command surface (see `src/ipc/types.ts`) and the `session-state`
//! event. It has no file-system, shell or network permissions of its own.

pub mod advisor;
pub mod agentruns;
pub mod agents;
pub mod alphas;
mod awake;
mod china_lab;
mod community;
mod system_health;
pub mod care;
pub mod core;
pub mod data;
pub mod intel;
pub mod ledger;
pub mod license;
pub mod methods;
pub mod onboarding;
pub mod owner;
pub mod profiles;
pub mod race;
pub mod research;
mod pilot;
mod pilot_loop;
mod pilot_browser;
mod pilot_workflows;
pub mod spc;
pub mod strategy;
pub mod superlab;
pub mod templates;
pub mod tools;
pub mod writeup;

use std::sync::Arc;
use std::time::Duration;

use pw_session::{SessionConfig, SessionState};
use tauri::{Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use crate::core::{AppInfo, CmdResult, CommandError, Core, FxCheckArgs, FxReport, HomeSummary, ScopeArg};

/// Runs `start` in the background and starts it again whenever it ends by panicking (an
/// unexpected error): the runners keep their state in the database, so a restart resumes where
/// it stopped. A runner that returns normally (it was asked to stop) is not restarted.
fn supervise<F, Fut>(core: Arc<Core>, name: &'static str, start: F)
where
    F: Fn(Arc<Core>) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    tauri::async_runtime::spawn(async move {
        let mut restarts: u64 = 0;
        loop {
            match tauri::async_runtime::spawn(start(core.clone())).await {
                Ok(()) => break,
                Err(e) => {
                    restarts += 1;
                    tracing::error!("the {name} stopped unexpectedly ({e}); starting it again");
                    core.notify(
                        "restarted",
                        format!("The {name} restarted"),
                        "It stopped after an unexpected error and picked up where it was; nothing was lost.",
                    );
                    // A runner that keeps failing is not restarted in a tight loop.
                    tokio::time::sleep(Duration::from_secs((5 * restarts).min(120))).await;
                }
            }
        }
    });
}

#[tauri::command]
fn app_info(app: tauri::AppHandle, core: State<'_, Arc<Core>>) -> AppInfo {
    core.app_info(app.package_info().version.to_string())
}

#[tauri::command]
fn session_state(core: State<'_, Arc<Core>>) -> SessionState {
    // The window sees a masked email only (`ed•••l@g•••.com`), never the address itself.
    core.session().state().masked()
}

#[tauri::command]
async fn sign_in(
    core: State<'_, Arc<Core>>,
    email: String,
    password: String,
    remember: bool,
) -> CmdResult<SessionState> {
    core.sign_in(&email, &password, remember)
        .await
        .map(SessionState::masked)
}

#[tauri::command]
async fn license_status(core: State<'_, Arc<Core>>) -> CmdResult<license::LicenseStatus> {
    Ok(core.license_status().await)
}

/// Reads the owner's revocation list again, then the licence status.
#[tauri::command]
async fn license_refresh(core: State<'_, Arc<Core>>) -> CmdResult<license::LicenseStatus> {
    Ok(core.license_refresh().await)
}

/// Starts removing Pitwall (at the user's request); closes the app when the uninstaller started.
#[tauri::command]
fn app_uninstall(app: tauri::AppHandle) -> license::Uninstall {
    let u = license::uninstall();
    if u.started {
        app.exit(0);
    }
    u
}

#[tauri::command]
fn owner_view(core: State<'_, Arc<Core>>) -> CmdResult<owner::OwnerView> {
    require_feature("owner")?;
    core.owner_view()
}

#[tauri::command]
async fn owner_revoke_license(
    core: State<'_, Arc<Core>>,
    id: String,
    reason: String,
) -> CmdResult<owner::OwnerView> {
    require_feature("owner")?;
    core.owner_revoke_license(id, reason).await
}

#[tauri::command]
async fn owner_restore_license(core: State<'_, Arc<Core>>, id: String) -> CmdResult<owner::OwnerView> {
    require_feature("owner")?;
    core.owner_restore_license(id).await
}

#[tauri::command]
async fn owner_revoke_account(
    core: State<'_, Arc<Core>>,
    user: String,
    reason: String,
) -> CmdResult<owner::OwnerView> {
    require_feature("owner")?;
    core.owner_revoke_account(user, reason).await
}

#[tauri::command]
async fn owner_restore_account(core: State<'_, Arc<Core>>, user: String) -> CmdResult<owner::OwnerView> {
    require_feature("owner")?;
    core.owner_restore_account(user).await
}

#[tauri::command]
async fn owner_publish(core: State<'_, Arc<Core>>) -> CmdResult<owner::OwnerView> {
    require_feature("owner")?;
    core.owner_publish().await
}

#[tauri::command]
fn owner_checkin_config(core: State<'_, Arc<Core>>) -> CmdResult<owner::CheckinConfig> {
    require_feature("owner")?;
    core.owner_checkin_config()
}

#[tauri::command]
fn owner_set_checkin(
    core: State<'_, Arc<Core>>,
    url: Option<String>,
    token: Option<String>,
) -> CmdResult<owner::CheckinConfig> {
    require_feature("owner")?;
    core.owner_set_checkin(url, token)
}

#[tauri::command]
async fn owner_users(core: State<'_, Arc<Core>>) -> CmdResult<Vec<owner::CheckinRow>> {
    require_feature("owner")?;
    core.owner_users().await
}

#[tauri::command]
async fn license_install(core: State<'_, Arc<Core>>, text: String) -> CmdResult<license::LicenseStatus> {
    core.license_install(&text).await
}

#[tauri::command]
fn license_can_issue(core: State<'_, Arc<Core>>) -> bool {
    // Never in a build that locks owner tools (every public release), whatever files are present.
    !pw_auto::features::is_locked("owner") && core.license_can_issue()
}

#[tauri::command]
fn license_issue(
    core: State<'_, Arc<Core>>,
    user: String,
    name: String,
    days: Option<u32>,
) -> CmdResult<license::Issued> {
    require_feature("owner")?;
    core.license_issue(&user, &name, days)
}

/// After a session ended in use: starts BRAIN's biometric check (you clicked) and opens it.
#[tauri::command]
async fn request_biometric(app: tauri::AppHandle, core: State<'_, Arc<Core>>) -> CmdResult<SessionState> {
    let state = core.request_biometric().await?;
    if let SessionState::BiometricRequired { url, .. } = &state {
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|e| CommandError::new("internal", format!("could not open the browser: {e}")))?;
    }
    Ok(state.masked())
}

#[tauri::command]
fn open_release_downloads(app: tauri::AppHandle) -> CmdResult<()> {
    app.opener()
        .open_url("https://github.com/sigmarift/pitwall-releases/releases/latest", None::<&str>)
        .map_err(|e| CommandError::new("internal", format!("Could not open release downloads: {e}")))
}

#[tauri::command]
fn open_biometric(app: tauri::AppHandle, core: State<'_, Arc<Core>>) -> CmdResult<()> {
    let url = core.biometric_url()?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| CommandError {
            kind: "internal",
            message: format!("could not open the browser: {e}"),
        })
}

#[tauri::command]
async fn complete_biometric(core: State<'_, Arc<Core>>) -> CmdResult<SessionState> {
    core.complete_biometric().await.map(SessionState::masked)
}

#[tauri::command]
fn cancel_biometric(core: State<'_, Arc<Core>>) {
    core.session().cancel_biometric();
}

#[tauri::command]
async fn sign_out(core: State<'_, Arc<Core>>, forget: bool) -> CmdResult<SessionState> {
    core.sign_out(forget).await.map(SessionState::masked)
}

#[tauri::command]
async fn home_summary(core: State<'_, Arc<Core>>) -> CmdResult<HomeSummary> {
    core.home_summary().await
}

#[tauri::command]
async fn fx_check(core: State<'_, Arc<Core>>, args: FxCheckArgs) -> CmdResult<FxReport> {
    core.fx_check(&args).await
}

#[tauri::command]
async fn sync_alphas(core: State<'_, Arc<Core>>, full: bool) -> CmdResult<pw_sync::AlphaSyncReport> {
    core.sync_alphas(full).await
}

#[tauri::command]
async fn screen_unsubmitted(
    core: State<'_, Arc<Core>>,
    filter: pw_store::alphas::AlphaFilter,
    history_years: u8,
    needs_repair: bool,
) -> CmdResult<tools::UnsubmittedScreen> {
    core.screen_unsubmitted(filter, history_years, needs_repair).await
}

#[tauri::command]
async fn repair_plan(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<pw_auto::repair::RepairPlan> {
    core.repair_plan(alpha_id).await
}

#[tauri::command]
async fn alphas_matching(
    core: State<'_, Arc<Core>>,
    filter: pw_store::alphas::AlphaFilter,
) -> CmdResult<i64> {
    core.alphas_matching(&filter).await
}

#[tauri::command]
async fn alphas_list(
    core: State<'_, Arc<Core>>,
    filter: pw_store::alphas::AlphaFilter,
) -> CmdResult<Vec<pw_store::alphas::AlphaRow>> {
    core.alphas(&filter).await
}

#[tauri::command]
async fn alpha_checks(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<Vec<pw_store::alphas::CheckRow>> {
    core.alpha_checks(&alpha_id).await
}

#[tauri::command]
async fn alphas_edit(
    core: State<'_, Arc<Core>>,
    ids: Vec<String>,
    edit: pw_auto::properties::PropertyEdit,
) -> CmdResult<pw_auto::properties::EditReport> {
    core.alphas_edit(ids, edit).await
}

#[tauri::command]
async fn alphas_compare(
    core: State<'_, Arc<Core>>,
    ids: Vec<String>,
) -> CmdResult<pw_store::compare::Comparison> {
    core.alphas_compare(ids).await
}

#[tauri::command]
async fn alpha_tags(core: State<'_, Arc<Core>>) -> CmdResult<Vec<alphas::TagCount>> {
    core.alpha_tags().await
}

#[tauri::command]
async fn alphas_export(
    core: State<'_, Arc<Core>>,
    filter: pw_store::alphas::AlphaFilter,
) -> CmdResult<care::Exported> {
    core.alphas_export(filter).await
}

#[tauri::command]
async fn alpha_integrity(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<Option<pw_store::integrity::FamilyIntegrity>> {
    core.alpha_integrity(&alpha_id).await
}

#[tauri::command]
async fn sync_pnl(
    core: State<'_, Arc<Core>>,
    limit: Option<u32>,
    alpha_ids: Vec<String>,
    sets: Option<Vec<String>>,
) -> CmdResult<pw_sync::pnl::PnlSyncReport> {
    core.sync_pnl(limit, alpha_ids, sets.unwrap_or_default()).await
}

#[tauri::command]
async fn alpha_recordset(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    name: String,
) -> CmdResult<Option<pw_store::recordsets::StoredSet>> {
    core.alpha_recordset(&alpha_id, &name).await
}

#[tauri::command]
async fn alpha_pnl(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<Option<pw_store::series::Series>> {
    core.alpha_pnl(&alpha_id).await
}

#[tauri::command]
async fn research_daily_pnl(
    core: State<'_, Arc<Core>>,
    alpha_ids: Vec<String>,
) -> CmdResult<Vec<Option<pw_store::series::Series>>> {
    if alpha_ids.len() > 12 {
        return Err(CommandError::new("invalid", "Use up to 12 alpha series per comparison."));
    }
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || {
        alpha_ids.iter().map(|id| {
            Ok(store.series_with_source(id, pw_sync::pnl::PNL)?
                .and_then(|(series, source)| (source == "daily-pnl").then_some(series)))
        }).collect()
    }).await.map_err(|error| CommandError::new("internal", error.to_string()))?
}

#[tauri::command]
async fn research_repair_inbox(
    core: State<'_, Arc<Core>>,
) -> CmdResult<Vec<(String, u32, i64)>> {
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || Ok(store.repair_inbox()?))
        .await.map_err(|error| CommandError::new("internal", error.to_string()))?
}

#[tauri::command]
async fn research_failed_checks(
    core: State<'_, Arc<Core>>,
    alpha_ids: Vec<String>,
) -> CmdResult<Vec<(String, u32)>> {
    if alpha_ids.len() > 300 {
        return Err(CommandError::new("invalid", "Use up to 300 visible alpha IDs."));
    }
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || Ok(store.failed_check_counts(&alpha_ids)?))
        .await.map_err(|error| CommandError::new("internal", error.to_string()))?
}

#[derive(serde::Serialize)]
struct ResearchDependencies {
    templates: Vec<String>,
    campaigns: Vec<(String, String)>,
}

#[tauri::command]
async fn research_dependencies(
    core: State<'_, Arc<Core>>,
    field: String,
    scope: pw_store::catalog::ScopeKey,
) -> CmdResult<ResearchDependencies> {
    if field.len() > 256 || field.is_empty() || !field.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(CommandError::new("invalid", "Use an exact catalog field ID."));
    }
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || {
        let dataset = store.fields_in_scope(&scope)?.into_iter().find(|(id, _, _)| id == &field).and_then(|(_, _, dataset)| dataset);
        let templates = store.archetypes()?.into_iter().filter(|a| a.enabled && a.deleted_at.is_none() && a.template
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|token| token == field)).map(|a| a.name).collect();
        let missions: std::collections::HashMap<_, _> = store.missions(false)?.into_iter().map(|mission| {
            let title = mission.plan.get("title").and_then(serde_json::Value::as_str).map(str::to_owned).unwrap_or(mission.intent);
            (mission.id, title)
        }).collect();
        let mut campaigns = Vec::new();
        for campaign in store.campaigns(None, false)? {
            let Ok(spec) = serde_json::from_value::<pw_auto::spec::CampaignSpec>(store.campaign_spec(&campaign.id)?.spec) else { continue };
            if spec.scope.region != scope.region || spec.scope.delay != scope.delay || spec.scope.instrument_type != scope.instrument_type || spec.scope.universe != scope.universe { continue; }
            let selected = spec.fields.contains(&field) || (spec.fields.is_empty() && dataset.as_ref().is_some_and(|d| spec.datasets.contains(d)));
            if selected {
                let mission = campaign.mission_id.as_ref().and_then(|id| missions.get(id)).cloned().unwrap_or_default();
                campaigns.push((mission, campaign.name));
            }
        }
        Ok(ResearchDependencies { templates, campaigns })
    }).await.map_err(|error| CommandError::new("internal", error.to_string()))?
}

#[derive(serde::Serialize)]
struct ResearchAlphaStructure {
    settings: Option<pw_brain::Settings>,
    fields: Vec<String>,
    datasets: Vec<String>,
}

#[tauri::command]
async fn research_alpha_structure(
    core: State<'_, Arc<Core>>,
    alpha_ids: Vec<String>,
) -> CmdResult<Vec<ResearchAlphaStructure>> {
    if alpha_ids.len() > 2 {
        return Err(CommandError::new("invalid", "Choose up to two alphas to compare."));
    }
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || alpha_ids.iter().map(|id| {
        let alpha = store.alpha(id)?;
        let code = alpha.regular.as_ref().and_then(|regular| regular.code.as_deref());
        let fields: Vec<String> = code.and_then(|source| pw_fx::check(source, &pw_fx::NoCatalog, &Default::default()).analysis)
            .map(|analysis| analysis.fields.into_iter().filter(|f| f.kind != pw_fx::FieldKind::Group).map(|f| f.name).collect()).unwrap_or_default();
        let datasets = store.fields_described(&fields)?.into_iter().filter_map(|field| field.dataset_id).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        Ok(ResearchAlphaStructure { settings: alpha.settings, fields, datasets })
    }).collect()).await.map_err(|error| CommandError::new("internal", error.to_string()))?
}

#[tauri::command]
async fn system_resources(core: State<'_, Arc<Core>>) -> CmdResult<system_health::Resources> {
    core.gate().await?;
    let home = core.home().to_path_buf();
    tokio::task::spawn_blocking(move || system_health::read(&home))
        .await.map_err(|error| CommandError::new("internal", error.to_string()))
}

#[tauri::command]
async fn alpha_correlations(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    scope: pw_store::integrity::CorrelationScope,
    top: usize,
) -> CmdResult<Option<Vec<pw_store::integrity::Correlated>>> {
    core.alpha_correlations(&alpha_id, scope, top).await
}

#[tauri::command]
async fn catalog_search(
    core: State<'_, Arc<Core>>,
    query: String,
    scope: Option<ScopeArg>,
    limit: u32,
    kind: Option<String>,
) -> CmdResult<Vec<pw_store::catalog::FieldHit>> {
    core.catalog_search(&query, scope.as_ref(), kind.as_deref(), limit).await
}

#[tauri::command]
async fn catalog_operators(
    core: State<'_, Arc<Core>>,
    scope: Option<String>,
) -> CmdResult<Vec<pw_store::catalog::OperatorRow>> {
    core.catalog_operators(scope.as_deref()).await
}

#[tauri::command]
async fn operator_reference(core: State<'_, Arc<Core>>) -> CmdResult<core::OperatorReference> {
    core.operator_reference().await
}

#[tauri::command]
async fn operator_forget_learned(core: State<'_, Arc<Core>>) -> CmdResult<()> {
    core.operator_forget_learned().await
}

#[tauri::command]
async fn agent_runs(core: State<'_, Arc<Core>>) -> CmdResult<crate::agentruns::AgentRunsOverview> {
    core.agent_runs().await
}

#[tauri::command]
async fn agent_run(core: State<'_, Arc<Core>>, id: String) -> CmdResult<crate::agentruns::ResearchDetail> {
    core.agent_run(&id).await
}

#[tauri::command]
async fn agent_run_start(
    core: State<'_, Arc<Core>>,
    req: pw_auto::agents::StartRequest,
) -> CmdResult<String> {
    core.agent_run_start(req).await
}

#[tauri::command]
async fn agent_run_stop(core: State<'_, Arc<Core>>, id: String) -> CmdResult<()> {
    core.agent_run_stop(&id).await
}

#[tauri::command]
async fn agent_run_delete(core: State<'_, Arc<Core>>, id: String) -> CmdResult<()> {
    core.agent_run_delete(&id).await
}

#[tauri::command]
async fn agents_restart(core: State<'_, Arc<Core>>) -> CmdResult<crate::agentruns::AgentRunsOverview> {
    core.agents_restart().await
}

#[tauri::command]
async fn field_profiles(
    core: State<'_, Arc<Core>>,
    dataset_id: String,
) -> CmdResult<Vec<crate::profiles::FieldProfileView>> {
    core.field_profiles(&dataset_id).await
}

#[tauri::command]
async fn field_profile_set(
    core: State<'_, Arc<Core>>,
    field_id: String,
    kind: Option<String>,
    cadence: Option<String>,
) -> CmdResult<()> {
    core.field_profile_set(&field_id, kind, cadence).await
}

#[tauri::command]
async fn field_profiles_classify(
    core: State<'_, Arc<Core>>,
    dataset_id: String,
) -> CmdResult<crate::profiles::Classified> {
    core.field_profiles_classify(&dataset_id).await
}

#[tauri::command]
async fn operator_access(
    core: State<'_, Arc<Core>>,
    name: String,
    choice: Option<bool>,
) -> CmdResult<crate::core::OperatorReference> {
    core.operator_access(&name, choice).await
}

// ── Research ledger ──────────────────────────────────────────────────────────────────────────────

#[tauri::command]
async fn ledger_overview(core: State<'_, Arc<Core>>) -> CmdResult<pw_store::research::LedgerOverview> {
    core.ledger_overview().await
}

#[tauri::command]
async fn ledger_hypothesis(
    core: State<'_, Arc<Core>>,
    id: String,
) -> CmdResult<pw_store::research::HypothesisView> {
    core.ledger_hypothesis(&id).await
}

#[tauri::command]
async fn ledger_create(
    core: State<'_, Arc<Core>>,
    draft: pw_store::ledger::HypothesisDraft,
) -> CmdResult<pw_store::research::HypothesisView> {
    core.ledger_create(&draft).await
}

#[tauri::command]
async fn ledger_scratch(core: State<'_, Arc<Core>>) -> CmdResult<pw_store::research::HypothesisView> {
    core.ledger_scratch().await
}

#[tauri::command]
async fn ledger_update(
    core: State<'_, Arc<Core>>,
    id: String,
    draft: pw_store::ledger::HypothesisDraft,
) -> CmdResult<pw_store::research::HypothesisView> {
    core.ledger_update(&id, &draft).await
}

#[tauri::command]
async fn ledger_seal(
    core: State<'_, Arc<Core>>,
    id: String,
    rationale: String,
) -> CmdResult<pw_store::research::HypothesisView> {
    core.ledger_seal(&id, &rationale).await
}

#[tauri::command]
async fn ledger_unseal(
    core: State<'_, Arc<Core>>,
    id: String,
    rationale: String,
) -> CmdResult<pw_store::research::HypothesisView> {
    core.ledger_unseal(&id, &rationale).await
}

#[tauri::command]
async fn ledger_decide(
    core: State<'_, Arc<Core>>,
    id: String,
    status: pw_store::ledger::HypothesisStatus,
    rationale: String,
    trial_ids: Vec<String>,
) -> CmdResult<pw_store::research::HypothesisView> {
    core.ledger_decide(&id, status, &rationale, &trial_ids).await
}

#[tauri::command]
async fn ledger_delete(core: State<'_, Arc<Core>>, id: String) -> CmdResult<()> {
    core.ledger_delete(&id).await
}

#[tauri::command]
async fn ledger_note(
    core: State<'_, Arc<Core>>,
    id: String,
    body: String,
) -> CmdResult<pw_store::research::HypothesisView> {
    core.ledger_note(&id, &body).await
}

#[tauri::command]
async fn ledger_unfiled(
    core: State<'_, Arc<Core>>,
    limit: u32,
) -> CmdResult<Vec<pw_store::research::LedgerTrial>> {
    core.ledger_unfiled(limit).await
}

#[tauri::command]
async fn experiments(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_store::experiments::ExperimentSummary>> {
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || store.unfiled_experiments(60))
        .await.map_err(|e| CommandError::new("internal", e.to_string()))?.map_err(CommandError::from)
}

#[tauri::command]
async fn alpha_family_scores(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_store::experiments::AlphaFamilyScore>> {
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || store.alpha_family_scores())
        .await.map_err(|e| CommandError::new("internal", e.to_string()))?.map_err(CommandError::from)
}

#[tauri::command]
async fn experiment(core: State<'_, Arc<Core>>, reference: String) -> CmdResult<Option<pw_store::experiments::ExperimentView>> {
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || store.experiment(&reference))
        .await.map_err(|e| CommandError::new("internal", e.to_string()))?.map_err(CommandError::from)
}

#[tauri::command]
async fn experiment_feedback(core: State<'_, Arc<Core>>, id: String, feedback: String) -> CmdResult<()> {
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || store.set_experiment_feedback(&id, &feedback))
        .await.map_err(|e| CommandError::new("internal", e.to_string()))?.map_err(CommandError::from)
}

#[tauri::command]
async fn ledger_file(
    core: State<'_, Arc<Core>>,
    trial_ids: Vec<String>,
    hypothesis_id: String,
    reason: String,
) -> CmdResult<usize> {
    core.ledger_file(&trial_ids, &hypothesis_id, &reason).await
}

#[tauri::command]
async fn ledger_hypothesize(
    core: State<'_, Arc<Core>>,
    expression: String,
    numbers: Option<serde_json::Value>,
    trial_ids: Option<Vec<String>>,
) -> CmdResult<crate::ledger::Hypothesized> {
    core.ledger_hypothesize(&expression, numbers, &trial_ids.unwrap_or_default())
        .await
}

// ── Write-ups ────────────────────────────────────────────────────────────────────────────────────

#[tauri::command]
async fn writeup_view(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<pw_auto::writeup::WriteupView> {
    core.writeup_view(&alpha_id).await
}

#[tauri::command]
async fn writeup_write(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<pw_auto::writeup::WriteupView> {
    core.writeup_write(&alpha_id).await
}

#[tauri::command]
async fn writeup_save(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    draft: pw_auto::writeup::Draft,
) -> CmdResult<pw_auto::writeup::WriteupView> {
    core.writeup_save(&alpha_id, draft).await
}

#[tauri::command]
async fn writeup_queue(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<pw_auto::writeup::WriteupView> {
    core.inner().writeup_queue(&alpha_id).await
}

#[tauri::command]
async fn writeup_advance(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<pw_auto::writeup::WriteupView> {
    core.inner().writeup_advance(&alpha_id).await
}

// ── Data intelligence ────────────────────────────────────────────────────────────────────────────

#[tauri::command]
async fn datasets_overview(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_store::intel::DatasetCard>> {
    core.datasets_overview().await
}

#[tauri::command]
async fn dataset_page(core: State<'_, Arc<Core>>, id: String) -> CmdResult<pw_store::intel::DatasetPage> {
    core.dataset_page(&id).await
}

#[tauri::command]
async fn catalog_changes(
    core: State<'_, Arc<Core>>,
    days: u32,
) -> CmdResult<Vec<pw_store::intel::CatalogChange>> {
    core.catalog_changes(days).await
}

#[tauri::command]
async fn decommission_watch(core: State<'_, Arc<Core>>) -> CmdResult<pw_store::intel::DecommissionWatch> {
    core.decommission_watch().await
}

#[tauri::command]
async fn field_dossier(
    core: State<'_, Arc<Core>>,
    field: String,
    scope: String,
) -> CmdResult<pw_auto::probes::Dossier> {
    core.field_dossier(&field, &scope).await
}

#[tauri::command]
async fn field_probe(
    core: State<'_, Arc<Core>>,
    field: String,
    scope: String,
    full: bool,
) -> CmdResult<pw_auto::probes::Dossier> {
    core.field_probe(&field, &scope, full).await
}

#[tauri::command]
async fn dataset_probe_plan(
    core: State<'_, Arc<Core>>,
    dataset: String,
    scope: String,
) -> CmdResult<pw_auto::probes::DatasetProbePlan> {
    core.dataset_probe_plan(&dataset, &scope).await
}

#[tauri::command]
async fn dataset_probe(core: State<'_, Arc<Core>>, dataset: String, scope: String) -> CmdResult<usize> {
    core.dataset_probe(&dataset, &scope).await
}

// ── Rulebook and Setup Sheet ─────────────────────────────────────────────────────────────────────

#[tauri::command]
async fn rulebook_view(core: State<'_, Arc<Core>>) -> CmdResult<pw_auto::advisor::RulebookView> {
    core.rulebook_view().await
}

#[tauri::command]
async fn rule_edit(
    core: State<'_, Arc<Core>>,
    id: String,
    value: serde_json::Value,
    reason: String,
) -> CmdResult<pw_auto::advisor::RulebookView> {
    core.rule_edit(&id, value, &reason).await
}

#[tauri::command]
async fn rulebook_export(core: State<'_, Arc<Core>>) -> CmdResult<String> {
    core.rulebook_export().await
}

#[tauri::command]
async fn setup_sheet(
    core: State<'_, Arc<Core>>,
    dataset: String,
    scope: String,
) -> CmdResult<pw_auto::advisor::SetupSheet> {
    core.setup_sheet(&dataset, &scope).await
}

#[tauri::command]
async fn advisor_run(
    core: State<'_, Arc<Core>>,
    dataset: String,
    scope: String,
) -> CmdResult<pw_auto::advisor::SetupSheet> {
    core.advisor_run(&dataset, &scope).await
}

#[tauri::command]
async fn advisor_report(core: State<'_, Arc<Core>>) -> CmdResult<pw_auto::advisor::AdvisorReport> {
    core.advisor_report().await
}

#[tauri::command]
async fn transfer_study(
    core: State<'_, Arc<Core>>,
    from: String,
    to: String,
) -> CmdResult<pw_store::intel::TransferStudy> {
    core.transfer_study(&from, &to).await
}

#[tauri::command]
async fn field_matrix(
    core: State<'_, Arc<Core>>,
    scopes: Vec<pw_store::catalog::ScopeKey>,
    minimum: usize,
    query: String,
    coverage: f64,
    offset: usize,
) -> CmdResult<pw_store::catalog::FieldMatrix> {
    core.field_matrix(scopes, minimum, query, coverage, offset).await
}

#[tauri::command]
async fn field_sets(
    core: State<'_, Arc<Core>>,
    edit: Option<(String, Option<pw_store::catalog::FieldSet>)>,
) -> CmdResult<Vec<pw_store::catalog::FieldSet>> {
    core.field_sets(edit).await
}

/// Your winners worth carrying to other regions where all their fields exist, best first.
#[tauri::command]
async fn transfer_plan(
    core: State<'_, Arc<Core>>,
    limit: usize,
) -> CmdResult<Vec<pw_auto::transfer::TransferCandidate>> {
    core.transfer_plan(limit).await
}

// ── Template Studio ──────────────────────────────────────────────────────────────────────────────

#[tauri::command]
async fn template_library(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_auto::templates::TemplateView>> {
    core.template_library().await
}

#[tauri::command]
async fn template_fill(
    core: State<'_, Arc<Core>>,
    request: pw_auto::templates::FillRequest,
) -> CmdResult<Vec<pw_auto::templates::Instance>> {
    core.template_fill(&request).await
}

#[tauri::command]
async fn workbench_invent(
    core: State<'_, Arc<Core>>,
    request: pw_auto::invent::InventRequest,
) -> CmdResult<pw_auto::invent::Invented> {
    core.workbench_invent(&request).await
}

#[tauri::command]
async fn alpha_explain(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<pw_auto::explain::Explanation> {
    core.alpha_explain(&alpha_id).await
}

#[tauri::command]
async fn ai_write(
    core: State<'_, Arc<Core>>,
    request: pw_auto::write::WriteRequest,
) -> CmdResult<pw_auto::write::Written> {
    core.ai_write(&request).await
}

#[tauri::command]
async fn template_run(
    core: State<'_, Arc<Core>>,
    request: pw_auto::templates::RunRequest,
) -> CmdResult<Vec<pw_auto::race::Queued>> {
    core.template_run(&request).await
}

#[tauri::command]
async fn template_templatize(
    core: State<'_, Arc<Core>>,
    expression: String,
) -> CmdResult<pw_auto::templates::Templatized> {
    core.template_templatize(&expression).await
}

#[tauri::command]
async fn template_check(
    core: State<'_, Arc<Core>>,
    draft: pw_auto::templates::TemplateDraft,
) -> CmdResult<pw_auto::templates::TemplateCheck> {
    core.template_check(&draft).await
}

#[tauri::command]
async fn template_save(
    core: State<'_, Arc<Core>>,
    draft: pw_auto::templates::TemplateDraft,
) -> CmdResult<pw_store::knowledge::Archetype> {
    core.template_save(&draft).await
}

#[tauri::command]
async fn spc_overview(core: State<'_, Arc<Core>>) -> CmdResult<crate::spc::SpcOverview> {
    core.spc_overview().await
}

#[tauri::command]
async fn spc_generate(
    core: State<'_, Arc<Core>>,
    guidance: String,
    region: Option<String>,
    sector: Option<String>,
) -> CmdResult<crate::spc::SpcView> {
    core.spc_generate(guidance, region, sector).await
}

#[tauri::command]
async fn spc_design(core: State<'_, Arc<Core>>, thesis: String, region: Option<String>, sector: Option<String>) -> CmdResult<crate::spc::SpcView> {
    core.spc_design(thesis, region, sector).await
}

#[tauri::command]
async fn spc_set_sector(core: State<'_, Arc<Core>>, id: String, isin: String, sector: String) -> CmdResult<crate::spc::SpcView> {
    core.spc_set_sector(id, isin, sector).await
}

#[tauri::command]
async fn spc_remote_coverage(core: State<'_, Arc<Core>>) -> CmdResult<pw_auto::spc_prompts::RemoteCoverage> {
    core.spc_remote_coverage().await
}

#[tauri::command]
async fn spc_save(
    core: State<'_, Arc<Core>>,
    draft: pw_store::spc_prompts::SpcPromptDraft,
) -> CmdResult<crate::spc::SpcView> {
    core.spc_save(draft).await
}

#[tauri::command]
async fn spc_run(core: State<'_, Arc<Core>>, id: String, search: bool, selected: Option<(String, String)>) -> CmdResult<crate::spc::SpcView> {
    core.spc_run(id, search, selected).await
}

#[tauri::command]
async fn spc_studio(core: State<'_, Arc<Core>>, action: String, input: serde_json::Value) -> CmdResult<serde_json::Value> {
    require_feature("spc-research")?;
    core.spc_studio(&action, input).await
}

#[tauri::command]
async fn china_lab_access(core: State<'_, Arc<Core>>) -> CmdResult<bool> {
    Ok(core.china_lab_store().await.is_ok())
}

#[tauri::command]
async fn china_lab_browse(core: State<'_, Arc<Core>>, request: china_lab::BrowseRequest) -> CmdResult<china_lab::BrowsePage> {
    core.china_lab_browse(request).await
}

#[tauri::command]
async fn china_lab_inspect(core: State<'_, Arc<Core>>, request: china_lab::Request) -> CmdResult<china_lab::Report> {
    core.china_lab_inspect(request).await
}

#[tauri::command]
async fn china_lab_queue(core: State<'_, Arc<Core>>, baseline: String, methods: Vec<String>) -> CmdResult<Vec<pw_auto::race::Queued>> {
    core.china_lab_queue(baseline, methods).await
}

#[tauri::command]
async fn china_lab_trials(core: State<'_, Arc<Core>>, baseline: String) -> CmdResult<Vec<pw_store::race::ManualTrial>> {
    core.china_lab_trials(baseline).await
}

#[tauri::command]
async fn china_lab_fetch_pnl(core: State<'_, Arc<Core>>, ids: Vec<String>) -> CmdResult<pw_sync::pnl::PnlSyncReport> {
    core.china_lab_fetch_pnl(ids).await
}

#[tauri::command]
async fn china_lab_checks(core: State<'_, Arc<Core>>, alpha_id: String) -> CmdResult<Vec<pw_store::alphas::CheckRow>> {
    core.china_lab_checks(alpha_id).await
}

#[tauri::command]
async fn spc_run_history(core: State<'_, Arc<Core>>, id: String) -> CmdResult<Vec<pw_store::spc_prompts::SpcRunRecord>> {
    core.spc_run_history(id).await
}

#[tauri::command]
async fn public_research(core: State<'_, Arc<Core>>, question: String, selected: (String, String), urls: Vec<String>, search: bool) -> CmdResult<pw_auto::crew::PublicResearch> {
    core.public_research(question, selected, urls, search).await
}

#[tauri::command]
async fn read_public_page(core: State<'_, Arc<Core>>, url: String) -> CmdResult<pw_auto::web::Page> {
    core.read_public_page(url).await
}

#[tauri::command]
async fn research_models(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_auto::crew::SpcModel>> {
    core.research_models().await
}

#[tauri::command]
async fn community_drafts(core: State<'_, Arc<Core>>, edit: Option<pw_store::community::CommunityEdit>) -> CmdResult<Vec<pw_store::community::CommunityDraft>> {
    core.owner_home()?;
    let (_, store) = core.gate().await?;
    crate::care::blocking(move || store.community_drafts(edit)).await
}

#[tauri::command]
fn open_spc_chat(app: tauri::AppHandle, service: &str) -> CmdResult<()> {
    let url = match service {
        "chatgpt" => "https://chatgpt.com/",
        "claude" => "https://claude.ai/new",
        "gemini" => "https://gemini.google.com/app",
        _ => return Err(CommandError::new("invalid", "Unknown SPC chat service")),
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| CommandError::new("internal", format!("could not open the browser: {e}")))
}

#[tauri::command]
fn open_community(app: tauri::AppHandle) -> CmdResult<()> {
    app.opener()
        .open_url("https://support.worldquantbrain.com/hc/en-us/community/topics", None::<&str>)
        .map_err(|error| CommandError::new("internal", format!("could not open Community: {error}")))
}

#[tauri::command]
async fn spc_verify(core: State<'_, Arc<Core>>, id: String) -> CmdResult<crate::spc::SpcView> {
    core.spc_verify(id).await
}

#[tauri::command]
async fn spc_drop_unlisted(core: State<'_, Arc<Core>>, id: String) -> CmdResult<crate::spc::SpcView> {
    core.spc_drop_unlisted(id).await
}

#[tauri::command]
async fn spc_set_openfigi_key(core: State<'_, Arc<Core>>, key: Option<String>) -> CmdResult<()> {
    core.spc_set_openfigi_key(key).await
}

#[tauri::command]
async fn spc_check(
    core: State<'_, Arc<Core>>,
    id: String,
    output: String,
    model: Option<String>,
    model_version: Option<String>,
) -> CmdResult<crate::spc::SpcView> {
    core.spc_check(id, output, model, model_version).await
}

#[tauri::command]
async fn spc_mark(core: State<'_, Arc<Core>>, id: String, submitted: bool) -> CmdResult<crate::spc::SpcView> {
    core.spc_mark(id, submitted).await
}

#[tauri::command]
async fn spc_delete(core: State<'_, Arc<Core>>, id: String) -> CmdResult<()> {
    core.spc_delete(id).await
}

#[tauri::command]
async fn template_delete(core: State<'_, Arc<Core>>, id: String) -> CmdResult<bool> {
    core.template_delete(&id).await
}

#[tauri::command]
async fn template_campaign(
    core: State<'_, Arc<Core>>,
    request: pw_auto::templates::TemplateCampaign,
) -> CmdResult<String> {
    core.template_campaign(&request).await
}

// ── Mission Control ──────────────────────────────────────────────────────────────────────────────

use crate::research::{
    AiOverview, CampaignDetail, MissionDetail, ResearchOverview, ReviewItem, RoleInput, TaskView,
};

#[tauri::command]
async fn research_overview(core: State<'_, Arc<Core>>) -> CmdResult<ResearchOverview> {
    core.research_overview().await
}

#[tauri::command]
async fn mission_plan(core: State<'_, Arc<Core>>, intent: String) -> CmdResult<MissionDetail> {
    core.mission_plan(&intent).await
}

#[tauri::command]
async fn quota_experiment(core: State<'_, Arc<Core>>, goal: String, scope: pw_store::catalog::ScopeKey, budget: u32) -> CmdResult<MissionDetail> {
    core.quota_experiment(goal, scope, budget).await
}

#[tauri::command]
async fn research_mode(core: State<'_, Arc<Core>>, mode: Option<String>) -> CmdResult<String> {
    core.research_mode(mode.as_deref()).await
}

#[tauri::command]
async fn mission_detail(core: State<'_, Arc<Core>>, id: String) -> CmdResult<MissionDetail> {
    core.mission_detail(&id).await
}

#[tauri::command]
async fn mission_save_plan(
    core: State<'_, Arc<Core>>,
    id: String,
    plan: serde_json::Value,
) -> CmdResult<MissionDetail> {
    core.mission_save_plan(&id, &plan).await
}

#[tauri::command]
async fn mission_start(core: State<'_, Arc<Core>>, id: String) -> CmdResult<MissionDetail> {
    core.mission_start(&id).await
}

#[tauri::command]
async fn mission_action(core: State<'_, Arc<Core>>, id: String, action: String) -> CmdResult<()> {
    core.mission_action(&id, &action).await
}

#[tauri::command]
async fn campaign_detail(core: State<'_, Arc<Core>>, id: String) -> CmdResult<CampaignDetail> {
    core.campaign_detail(&id).await
}

/// Your templates, rulebook edits and settings, to a file in the exports folder.
#[tauri::command]
async fn settings_export(
    core: State<'_, Arc<Core>>,
    ui: serde_json::Value,
) -> CmdResult<crate::methods::SettingsExported> {
    core.settings_export(ui).await
}

/// Applies a settings export (the file's text).
#[tauri::command]
async fn settings_import(
    core: State<'_, Arc<Core>>,
    text: String,
) -> CmdResult<pw_auto::bundle::ImportReport> {
    core.settings_import(text).await
}

/// The daily digest settings.
#[tauri::command]
async fn digest_settings(core: State<'_, Arc<Core>>) -> CmdResult<pw_auto::digest::DigestSettings> {
    core.digest_settings().await
}

#[tauri::command]
async fn digest_set(
    core: State<'_, Arc<Core>>,
    settings: pw_auto::digest::DigestSettings,
) -> CmdResult<pw_auto::digest::DigestSettings> {
    core.digest_set(settings).await
}

/// Today's digest, sent now.
#[tauri::command]
async fn digest_now(core: State<'_, Arc<Core>>) -> CmdResult<pw_auto::digest::Digest> {
    core.digest_now().await
}

/// Your best uncorrelated set of alphas, written as a SuperAlpha.
#[tauri::command]
async fn ensemble_build(
    core: State<'_, Arc<Core>>,
    region: String,
    delay: i64,
    size: usize,
    max_corr: f64,
) -> CmdResult<pw_auto::ensemble::Ensemble> {
    core.ensemble_build(region, delay, size, max_corr).await
}

/// Why a campaign candidate failed, the repairs tried since, and the next one worth trying.
#[tauri::command]
async fn candidate_timeline(
    core: State<'_, Arc<Core>>,
    id: String,
) -> CmdResult<pw_auto::timeline::Timeline> {
    core.candidate_timeline(id).await
}

/// The theme presets a campaign (or Invent) can keep within.
#[tauri::command]
fn campaign_themes() -> Vec<pw_auto::spec::ThemePreset> {
    pw_auto::spec::theme_presets()
}

#[tauri::command]
async fn campaign_amend(
    core: State<'_, Arc<Core>>,
    id: String,
    name: String,
    objective: String,
    spec: serde_json::Value,
    reason: String,
) -> CmdResult<CampaignDetail> {
    core.campaign_amend(&id, &name, &objective, &spec, &reason).await
}

#[tauri::command]
async fn campaign_report(core: State<'_, Arc<Core>>, id: String) -> CmdResult<care::Exported> {
    core.campaign_report(&id).await
}

#[tauri::command]
async fn campaign_action(core: State<'_, Arc<Core>>, id: String, action: String) -> CmdResult<()> {
    core.campaign_action(&id, &action).await
}

#[tauri::command]
async fn review_queue(core: State<'_, Arc<Core>>) -> CmdResult<Vec<ReviewItem>> {
    core.review_queue().await
}

#[tauri::command]
async fn candidate_review(core: State<'_, Arc<Core>>, id: String, decision: String) -> CmdResult<()> {
    core.candidate_review(&id, &decision).await
}

#[tauri::command]
async fn candidate_dossier(core: State<'_, Arc<Core>>, id: String) -> CmdResult<String> {
    core.candidate_dossier(&id).await
}

#[tauri::command]
async fn journal_note(
    core: State<'_, Arc<Core>>,
    mission_id: Option<String>,
    campaign_id: Option<String>,
    text: String,
) -> CmdResult<i64> {
    core.journal_note(mission_id.as_deref(), campaign_id.as_deref(), &text)
        .await
}

#[tauri::command]
async fn proposal_decide(
    core: State<'_, Arc<Core>>,
    journal_id: i64,
    approve: bool,
    reason: String,
) -> CmdResult<()> {
    core.proposal_decide(journal_id, approve, &reason).await
}

#[tauri::command]
async fn journal_edit(core: State<'_, Arc<Core>>, id: i64, text: String) -> CmdResult<()> {
    core.journal_edit(id, &text).await
}

#[tauri::command]
async fn journal_delete(core: State<'_, Arc<Core>>, id: i64) -> CmdResult<()> {
    core.journal_delete(id).await
}

#[tauri::command]
async fn tasks_list(
    core: State<'_, Arc<Core>>,
    states: Vec<String>,
) -> CmdResult<Vec<pw_store::tasks::Task>> {
    core.tasks(&states).await
}

#[tauri::command]
async fn task_view(core: State<'_, Arc<Core>>, id: String) -> CmdResult<TaskView> {
    core.task_view(&id).await
}

#[tauri::command]
async fn task_action(
    core: State<'_, Arc<Core>>,
    id: String,
    action: String,
    priority: Option<i64>,
) -> CmdResult<()> {
    core.task_action(&id, &action, priority).await
}

#[tauri::command]
async fn lessons_list(
    core: State<'_, Arc<Core>>,
    status: Option<String>,
) -> CmdResult<Vec<pw_store::knowledge::Lesson>> {
    core.lessons(status.as_deref()).await
}

#[tauri::command]
async fn lesson_add(core: State<'_, Arc<Core>>, text: String) -> CmdResult<String> {
    core.lesson_add(&text).await
}

#[tauri::command]
async fn lesson_update(
    core: State<'_, Arc<Core>>,
    id: String,
    statement: Option<String>,
    status: Option<String>,
) -> CmdResult<()> {
    core.lesson_update(&id, statement.as_deref(), status.as_deref())
        .await
}

#[tauri::command]
async fn lesson_delete(core: State<'_, Arc<Core>>, id: String) -> CmdResult<()> {
    core.lesson_delete(&id).await
}

#[tauri::command]
async fn archetypes_list(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_store::knowledge::Archetype>> {
    core.archetypes().await
}

#[tauri::command]
async fn archetype_enable(core: State<'_, Arc<Core>>, id: String, enabled: bool) -> CmdResult<()> {
    core.archetype_enable(&id, enabled).await
}

#[tauri::command]
async fn ai_overview(core: State<'_, Arc<Core>>) -> CmdResult<AiOverview> {
    core.ai_overview().await
}

#[tauri::command]
async fn ai_save(core: State<'_, Arc<Core>>, settings: pw_auto::AiSettings) -> CmdResult<AiOverview> {
    core.ai_save(&settings).await
}

#[tauri::command]
async fn ai_set_key(
    core: State<'_, Arc<Core>>,
    provider: Option<String>,
    key: Option<String>,
) -> CmdResult<AiOverview> {
    core.ai_set_key(provider.as_deref(), key.as_deref()).await
}

#[tauri::command]
async fn ai_test(
    core: State<'_, Arc<Core>>,
    provider: Option<String>,
    model: Option<String>,
) -> CmdResult<pw_ai::Probe> {
    core.ai_test(provider.as_deref(), model.as_deref()).await
}

#[tauri::command]
async fn ai_models(core: State<'_, Arc<Core>>, provider: Option<String>) -> CmdResult<Vec<pw_ai::ModelInfo>> {
    core.ai_models(provider.as_deref()).await
}

#[tauri::command]
async fn ai_save_role(core: State<'_, Arc<Core>>, role: RoleInput) -> CmdResult<AiOverview> {
    core.ai_save_role(&role).await
}

#[tauri::command]
async fn ai_log(core: State<'_, Arc<Core>>, limit: u32) -> CmdResult<Vec<pw_store::oplog::AiCallRow>> {
    core.ai_log(limit).await
}

/// AI usage per provider and model, last day and last week (the usage meter).
#[tauri::command]
async fn ai_usage(core: State<'_, Arc<Core>>) -> CmdResult<crate::research::AiUsageView> {
    core.ai_usage().await
}

#[tauri::command]
async fn api_log(
    core: State<'_, Arc<Core>>,
    source: Option<String>,
    failures_only: bool,
    limit: u32,
) -> CmdResult<pw_store::oplog::ApiLogPage> {
    core.api_log(source, failures_only, limit).await
}

#[tauri::command]
async fn ai_charter_save(
    core: State<'_, Arc<Core>>,
    role: String,
    charter: Option<pw_auto::charter::Charter>,
) -> CmdResult<AiOverview> {
    core.ai_charter_save(&role, charter.as_ref()).await
}

#[tauri::command]
async fn crew_threads(core: State<'_, Arc<Core>>) -> CmdResult<Vec<agents::ThreadView>> {
    core.crew_threads().await
}

#[tauri::command]
async fn crew_messages(
    core: State<'_, Arc<Core>>,
    thread: String,
    limit: u32,
) -> CmdResult<Vec<pw_store::crew::CrewMessage>> {
    core.crew_messages(&thread, limit).await
}

#[tauri::command]
async fn crew_note(
    core: State<'_, Arc<Core>>,
    note: agents::NoteInput,
) -> CmdResult<Vec<pw_store::crew::CrewMessage>> {
    core.crew_note(&note).await
}

#[tauri::command]
async fn autopilots(
    core: State<'_, Arc<Core>>,
    trash: bool,
) -> CmdResult<Vec<pw_auto::autopilot::AutopilotStatus>> {
    core.autopilots(trash).await
}

#[tauri::command]
async fn autopilot_get(
    core: State<'_, Arc<Core>>,
    id: String,
) -> CmdResult<pw_auto::autopilot::AutopilotStatus> {
    core.autopilot_get(&id).await
}

#[tauri::command]
async fn autopilot_save(
    core: State<'_, Arc<Core>>,
    id: Option<String>,
    name: String,
    charter: pw_auto::autopilot::AutopilotCharter,
) -> CmdResult<pw_auto::autopilot::AutopilotStatus> {
    core.autopilot_save(id.as_deref(), &name, &charter).await
}

#[tauri::command]
async fn autopilot_action(
    core: State<'_, Arc<Core>>,
    id: String,
    action: String,
) -> CmdResult<pw_auto::autopilot::AutopilotStatus> {
    core.inner().autopilot_action(&id, &action).await
}

// ── Osmosis ──────────────────────────────────────────────────────────────────────────────────────

#[tauri::command]
async fn osmosis_scopes(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_store::osmosis::OsmosisScope>> {
    core.osmosis_scopes().await
}

#[tauri::command]
async fn osmosis_alphas(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
) -> CmdResult<Vec<pw_store::osmosis::OsmosisAlpha>> {
    core.osmosis_alphas(&scope).await
}

#[tauri::command]
async fn osmosis_compare(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
    options: Option<pw_auto::osmosis::Options>,
    explain: bool,
) -> CmdResult<research::OsmosisView> {
    core.osmosis_compare(&scope, &options.unwrap_or_default(), explain)
        .await
}

#[tauri::command]
async fn osmosis_shadow(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
    challenger: Option<Vec<(String, u32)>>,
) -> CmdResult<Option<pw_auto::osmosis::ShadowAllocation>> {
    let (_, store) = core.gate().await?;
    tokio::task::spawn_blocking(move || pw_auto::osmosis::shadow_allocation(&store, &scope, challenger))
        .await.map_err(|e| CommandError::new("internal", e.to_string()))?
        .map_err(research::osmosis_error)
}

#[tauri::command]
async fn osmosis_save_plan(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
    index: usize,
    options: Option<pw_auto::osmosis::Options>,
) -> CmdResult<String> {
    core.osmosis_save_plan(&scope, index, &options.unwrap_or_default())
        .await
}

#[tauri::command]
async fn osmosis_plans(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_store::knowledge::OsmosisPlan>> {
    core.osmosis_plans().await
}

#[tauri::command]
async fn osmosis_apply(
    core: State<'_, Arc<Core>>,
    plan_id: String,
    dry_run: bool,
) -> CmdResult<pw_auto::osmosis::ApplyReport> {
    core.osmosis_apply(&plan_id, dry_run).await
}

#[tauri::command]
async fn osmosis_clear(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
    dry_run: bool,
) -> CmdResult<pw_auto::osmosis::ApplyReport> {
    core.osmosis_clear(&scope, dry_run).await
}

#[tauri::command]
async fn osmosis_delete_plan(core: State<'_, Arc<Core>>, plan_id: String) -> CmdResult<()> {
    core.osmosis_delete_plan(&plan_id).await
}

#[tauri::command]
async fn data_overview(core: State<'_, Arc<Core>>) -> CmdResult<crate::data::DataOverview> {
    core.data_overview().await
}

#[tauri::command]
async fn sync_queue(core: State<'_, Arc<Core>>, job: pw_sync::jobs::SyncJob) -> CmdResult<String> {
    core.sync_queue(job).await
}

#[tauri::command]
async fn sync_everything(core: State<'_, Arc<Core>>, fields: bool) -> CmdResult<Vec<String>> {
    core.sync_everything(fields).await
}

#[tauri::command]
async fn settings_form(
    core: State<'_, Arc<Core>>,
    query: crate::data::FormQuery,
) -> CmdResult<Option<crate::data::SettingsForm>> {
    core.settings_form(query).await
}

#[tauri::command]
async fn settings_allocate(
    core: State<'_, Arc<Core>>,
    base: pw_brain::Settings,
    expressions: Vec<String>,
    plan: pw_auto::allocate::SettingsPlan,
) -> CmdResult<Vec<pw_brain::Settings>> {
    core.settings_allocate(base, expressions, plan).await
}

#[tauri::command]
async fn py_check(
    core: State<'_, Arc<Core>>,
    source: String,
    settings: pw_brain::Settings,
) -> CmdResult<pw_pyalpha::PyReport> {
    core.py_check(source, settings).await
}

#[tauri::command]
async fn py_translate(
    core: State<'_, Arc<Core>>,
    expression: String,
    settings: pw_brain::Settings,
    ai: bool,
) -> CmdResult<pw_auto::pylane::PyTranslation> {
    core.py_translate(expression, settings, ai).await
}

#[tauri::command]
async fn decorrelate_candidates(
    core: State<'_, Arc<Core>>,
    limit: u32,
) -> CmdResult<Vec<pw_auto::decorrelate::Original>> {
    core.decorrelate_candidates(limit).await
}

#[tauri::command]
async fn decorrelate_plan(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    refresh: Option<bool>,
    goal: Option<pw_auto::decorrelate::Goal>,
    field: Option<String>,
) -> CmdResult<pw_auto::decorrelate::Plan> {
    core.decorrelate_plan(
        alpha_id,
        refresh.unwrap_or(false),
        goal.unwrap_or_default(),
        field,
    )
    .await
}

#[tauri::command]
async fn decorrelate_genetic(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    goal: Option<pw_auto::decorrelate::Goal>,
    spec: pw_auto::genetic::GeneticSpec,
) -> CmdResult<Vec<pw_auto::decorrelate::Variant>> {
    core.decorrelate_genetic(alpha_id, goal.unwrap_or_default(), spec)
        .await
}

#[tauri::command]
async fn decorrelate_field_swaps(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    fields: Vec<String>,
) -> CmdResult<Vec<pw_auto::decorrelate::Variant>> {
    core.decorrelate_field_swaps(alpha_id, fields).await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DecorrelateView {
    #[serde(flatten)]
    comparison: pw_auto::decorrelate::Comparison,
    /// The daily-PnL fetch queued, when one was.
    job: Option<String>,
}

#[tauri::command]
async fn decorrelate_compare(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    fetch: bool,
    goal: Option<pw_auto::decorrelate::Goal>,
) -> CmdResult<DecorrelateView> {
    let (comparison, job) = core
        .decorrelate_compare(alpha_id, fetch, goal.unwrap_or_default())
        .await?;
    Ok(DecorrelateView { comparison, job })
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DecorrelateChecked {
    #[serde(flatten)]
    comparison: pw_auto::decorrelate::Comparison,
    /// How many variants BRAIN checked now.
    checked: usize,
}

#[tauri::command]
async fn decorrelate_checks(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    goal: Option<pw_auto::decorrelate::Goal>,
) -> CmdResult<DecorrelateChecked> {
    let (comparison, checked) = core
        .decorrelate_checks(alpha_id, goal.unwrap_or_default())
        .await?;
    Ok(DecorrelateChecked { comparison, checked })
}

#[tauri::command]
async fn queue_stop_running(
    core: State<'_, Arc<Core>>,
    job_ids: Vec<String>,
) -> CmdResult<pw_auto::race::StopReport> {
    core.queue_stop_running(job_ids).await
}

#[tauri::command]
async fn queue_release_sends(core: State<'_, Arc<Core>>) -> CmdResult<()> {
    core.queue_release_sends().await
}

#[tauri::command]
async fn py_batch(
    core: State<'_, Arc<Core>>,
    req: pw_auto::pylane::PyBatchRequest,
) -> CmdResult<pw_auto::pylane::PyBatch> {
    core.py_batch(req).await
}

#[tauri::command]
fn py_kit() -> pw_auto::pylane::PyKit {
    pw_auto::pylane::kit()
}

/// The feature ids locked out of this build (`PITWALL_LOCK`). The web view hides their screens;
/// this is the same list, so the two never disagree.
#[tauri::command]
fn features() -> Vec<String> {
    pw_auto::features::locked()
}

/// The research kernel's method catalogue: every way the system creates, reworks, judges and learns
/// from alphas (rules and AI), for the Methods panel. Static; no account needed.
#[tauri::command]
fn research_methods() -> Vec<pw_auto::methods::Method> {
    pw_auto::methods::catalog()
}

/// The research methods turned off (Settings → Methods).
#[tauri::command]
async fn methods_disabled(core: State<'_, Arc<Core>>) -> CmdResult<Vec<String>> {
    core.methods_disabled().await
}

/// Today's campaign budget and each running campaign's share.
#[tauri::command]
async fn budget_plan(core: State<'_, Arc<Core>>) -> CmdResult<pw_auto::budget::Plan> {
    core.budget_plan().await
}

/// Sets the daily simulations campaigns may use (null or 0: no daily limit).
#[tauri::command]
async fn budget_set_daily(
    core: State<'_, Arc<Core>>,
    daily: Option<u32>,
) -> CmdResult<pw_auto::budget::Plan> {
    core.budget_set_daily(daily).await
}

/// Turns a research method on or off; the judging and learning ones always run.
#[tauri::command]
async fn method_set_enabled(core: State<'_, Arc<Core>>, id: String, on: bool) -> CmdResult<Vec<String>> {
    core.method_set_enabled(id, on).await
}

/// Refuses a command that belongs to a feature compiled out of this build. The web view never
/// renders a locked feature's screen, so this only guards a hand-crafted call.
fn require_feature(id: &str) -> CmdResult<()> {
    if pw_auto::features::is_locked(id) {
        return Err(CommandError::new(
            "locked",
            format!("{id} is not available in this build"),
        ));
    }
    Ok(())
}

#[tauri::command]
async fn ladder_rung(
    core: State<'_, Arc<Core>>,
    req: pw_auto::ladder::RungRequest,
) -> CmdResult<pw_auto::ladder::Rung> {
    require_feature("ladder")?;
    core.ladder_rung(req).await
}

#[tauri::command]
async fn ladder_judge(
    core: State<'_, Arc<Core>>,
    trial_ids: Vec<String>,
    spec: Option<pw_auto::ladder::LadderSpec>,
) -> CmdResult<Vec<pw_auto::ladder::TrialJudged>> {
    require_feature("ladder")?;
    core.ladder_judge(trial_ids, spec.unwrap_or_default()).await
}

#[tauri::command]
async fn operator_standing(core: State<'_, Arc<Core>>) -> CmdResult<pw_auto::ladder::OperatorStanding> {
    require_feature("ladder")?;
    core.operator_standing().await
}

#[tauri::command]
async fn operator_quarter(core: State<'_, Arc<Core>>, quarter: String) -> CmdResult<pw_auto::audit::OperatorAudit> {
    core.operator_quarter(quarter).await
}

#[tauri::command]
async fn operator_submissions(core: State<'_, Arc<Core>>, quarter: String, operator: String) -> CmdResult<Vec<pw_auto::audit::OperatorSubmission>> {
    core.operator_submissions(quarter, operator).await
}

#[tauri::command]
async fn refresh_quarter_operators(core: State<'_, Arc<Core>>) -> CmdResult<()> {
    core.refresh_quarter_operators().await
}

#[tauri::command]
async fn your_record(
    core: State<'_, Arc<Core>>,
    req: Option<pw_auto::record::RecordRequest>,
) -> CmdResult<pw_auto::record::Record> {
    core.your_record(req.unwrap_or_default()).await
}

#[tauri::command]
async fn untapped_fields(
    core: State<'_, Arc<Core>>,
    req: pw_auto::untapped::FinderRequest,
) -> CmdResult<pw_auto::untapped::Found> {
    core.untapped_fields(req).await
}

#[tauri::command]
async fn harvest(
    core: State<'_, Arc<Core>>,
    min_sharpe: f64,
    min_fitness: f64,
    limit: u32,
) -> CmdResult<Vec<pw_auto::harvest::HarvestItem>> {
    core.harvest(min_sharpe, min_fitness, limit).await
}

#[tauri::command]
async fn harvest_correlation(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    min_sharpe: f64,
    min_fitness: f64,
) -> CmdResult<pw_auto::harvest::HarvestItem> {
    core.harvest_correlation(alpha_id, min_sharpe, min_fitness).await
}

#[tauri::command]
async fn power_pool(
    core: State<'_, Arc<Core>>,
    marks: Option<pw_auto::powerpool::Marks>,
) -> CmdResult<pw_auto::powerpool::Picked> {
    core.power_pool(marks.unwrap_or_default()).await
}

#[tauri::command]
async fn power_pool_review(
    core: State<'_, Arc<Core>>,
    marks: Option<pw_auto::powerpool::Marks>,
) -> CmdResult<pw_auto::powerpool::Review> {
    core.power_pool_review(marks.unwrap_or_default()).await
}

#[tauri::command]
async fn osmosis_frontier(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
    include_super: bool,
) -> CmdResult<Option<pw_quant::frontier::Frontier>> {
    core.osmosis_frontier(scope, include_super).await
}

#[tauri::command]
async fn genius_history(
    core: State<'_, Arc<Core>>,
    limit: Option<u32>,
) -> CmdResult<Vec<pw_auto::strategy::GeniusSnapshot>> {
    core.genius_history(limit.unwrap_or(60)).await
}

#[tauri::command]
async fn py_generate(
    core: State<'_, Arc<Core>>,
    fields: Vec<String>,
    settings: pw_brain::Settings,
    count: usize,
    seed: u64,
    ai: bool,
) -> CmdResult<pw_auto::pylane::PyGeneration> {
    core.py_generate(fields, settings, count, seed, ai).await
}

#[tauri::command]
async fn py_harness(
    core: State<'_, Arc<Core>>,
    source: String,
    options: pw_pyalpha::harness::HarnessOptions,
) -> CmdResult<pw_pyalpha::harness::HarnessReport> {
    core.py_harness(source, options).await
}

#[tauri::command]
async fn py_setup(core: State<'_, Arc<Core>>) -> CmdResult<pw_pyalpha::harness::PythonSetup> {
    core.py_setup().await
}

#[tauri::command]
async fn sim_preflight(
    core: State<'_, Arc<Core>>,
    request: pw_auto::race::ManualRequest,
) -> CmdResult<pw_auto::race::Preflight> {
    core.sim_preflight(request).await
}

#[tauri::command]
async fn sim_queue(
    core: State<'_, Arc<Core>>,
    requests: Vec<pw_auto::race::ManualRequest>,
    allow_repeat: bool,
) -> CmdResult<Vec<pw_auto::race::Queued>> {
    core.sim_queue(requests, allow_repeat).await
}

#[tauri::command]
async fn queue_overview(core: State<'_, Arc<Core>>, compact: Option<bool>) -> CmdResult<crate::race::QueueOverview> {
    core.queue_overview(compact.unwrap_or(false)).await
}

#[tauri::command]
async fn queue_cancel(
    core: State<'_, Arc<Core>>,
    job_id: Option<String>,
    trial_id: Option<String>,
    abandon: Option<bool>,
) -> CmdResult<()> {
    core.queue_cancel(job_id, trial_id, abandon.unwrap_or(false))
        .await
}

#[tauri::command]
async fn queue_cancel_many(
    core: State<'_, Arc<Core>>,
    source: Option<String>,
    trial_ids: Vec<String>,
) -> CmdResult<usize> {
    core.queue_cancel_many(source, trial_ids).await
}

#[tauri::command]
async fn queue_pause_process(
    core: State<'_, Arc<Core>>,
    experiment_id: String,
    paused: bool,
) -> CmdResult<()> {
    core.queue_pause_process(&experiment_id, paused).await
}

#[tauri::command]
async fn queue_stop_process(core: State<'_, Arc<Core>>, experiment_id: String) -> CmdResult<()> {
    core.queue_stop_process(&experiment_id).await
}

#[tauri::command]
async fn queue_dismiss_process(core: State<'_, Arc<Core>>, id: String) -> CmdResult<()> {
    core.queue_dismiss_process(&id).await
}

#[tauri::command]
async fn queue_cancel_process_waiting(core: State<'_, Arc<Core>>, experiment_id: String) -> CmdResult<usize> {
    core.queue_cancel_process_waiting(&experiment_id).await
}

#[tauri::command]
async fn strategy_pool_map(
    core: State<'_, Arc<Core>>,
    options: Option<pw_auto::strategy::PoolMapOptions>,
) -> CmdResult<pw_auto::strategy::PoolMap> {
    core.strategy_pool_map(options.unwrap_or_default()).await
}

#[tauri::command]
async fn process_control(
    core: State<'_, Arc<Core>>,
    alpha_id: Option<String>,
) -> CmdResult<pw_auto::spc::ControlWatch> {
    core.process_control(alpha_id).await
}

#[tauri::command]
async fn strategy_overview(core: State<'_, Arc<Core>>) -> CmdResult<pw_auto::strategy::StrategyOverview> {
    core.strategy_overview().await
}

#[tauri::command]
async fn coverage_map(
    core: State<'_, Arc<Core>>,
    days: Option<u32>,
) -> CmdResult<pw_auto::coverage::CoverageMap> {
    core.coverage_map(days.unwrap_or(90)).await
}

#[tauri::command]
async fn free_fields(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
) -> CmdResult<pw_auto::coverage::FreeFieldReport> {
    core.free_fields(scope).await
}

#[tauri::command]
async fn learnings(
    core: State<'_, Arc<Core>>,
    region: Option<String>,
    days: Option<u32>,
) -> CmdResult<pw_auto::learning::Learnings> {
    core.learnings(region, days.unwrap_or(180)).await
}

#[tauri::command]
async fn strategy_combo_lab(
    core: State<'_, Arc<Core>>,
    request: pw_auto::strategy::ComboRequest,
) -> CmdResult<pw_auto::strategy::ComboLab> {
    core.strategy_combo_lab(request).await
}

#[tauri::command]
async fn tag_state(core: State<'_, Arc<Core>>) -> CmdResult<pw_store::tags::TagState> {
    core.tag_state().await
}

#[tauri::command]
async fn tag_set(
    core: State<'_, Arc<Core>>,
    handle: Option<String>,
    enabled: Option<bool>,
    mode: Option<String>,
    custom: Option<Vec<String>>,
) -> CmdResult<pw_store::tags::TagState> {
    core.tag_set(handle, enabled, mode, custom).await
}

#[tauri::command]
async fn data_care(core: State<'_, Arc<Core>>) -> CmdResult<crate::care::DataCare> {
    core.data_care().await
}

#[tauri::command]
async fn backup_policy_set(
    core: State<'_, Arc<Core>>,
    policy: pw_store::backup::BackupPolicy,
) -> CmdResult<pw_store::backup::BackupPolicy> {
    core.backup_policy_set(policy).await
}

#[tauri::command]
async fn keep_awake_get(core: State<'_, Arc<Core>>) -> CmdResult<bool> {
    core.keep_awake_get().await
}

#[tauri::command]
async fn keep_awake_set(core: State<'_, Arc<Core>>, on: bool) -> CmdResult<bool> {
    core.keep_awake_set(on).await
}

#[tauri::command]
async fn cleanup_get(core: State<'_, Arc<Core>>) -> CmdResult<care::CleanupView> {
    core.cleanup_get().await
}

#[tauri::command]
async fn cleanup_set(
    core: State<'_, Arc<Core>>,
    policy: pw_store::cleanup::CleanupPolicy,
) -> CmdResult<care::CleanupView> {
    core.cleanup_set(policy).await
}

#[tauri::command]
async fn cleanup_now(core: State<'_, Arc<Core>>) -> CmdResult<pw_store::cleanup::CleanupReport> {
    core.cleanup_now().await
}

#[tauri::command]
async fn delete_local_simulations(core: State<'_, Arc<Core>>) -> CmdResult<u64> {
    core.delete_local_simulations().await
}

#[tauri::command]
async fn backup_delete(core: State<'_, Arc<Core>>, name: String) -> CmdResult<()> {
    core.backup_delete(name).await
}

#[tauri::command]
async fn backup_now(core: State<'_, Arc<Core>>) -> CmdResult<pw_store::backup::BackupInfo> {
    core.backup_now().await
}

#[tauri::command]
async fn backup_restore(core: State<'_, Arc<Core>>, name: String) -> CmdResult<pw_store::backup::BackupInfo> {
    core.backup_restore(name).await
}

#[tauri::command]
async fn data_move(core: State<'_, Arc<Core>>, to: String) -> CmdResult<pw_store::relocate::MoveReport> {
    core.data_move(to).await
}

#[tauri::command]
async fn account_wipe(core: State<'_, Arc<Core>>, confirm: String) -> CmdResult<crate::care::Wiped> {
    core.account_wipe(confirm).await
}

#[tauri::command]
async fn data_reset(
    core: State<'_, Arc<Core>>,
    confirm: String,
    forget_ai: bool,
) -> CmdResult<pw_store::reset::FullReset> {
    core.data_reset(confirm, forget_ai).await
}

/// Starts the app again (after the data folder moved).
#[tauri::command]
fn app_restart(app: tauri::AppHandle) {
    app.restart();
}

#[tauri::command]
async fn export_data(
    core: State<'_, Arc<Core>>,
    what: pw_store::export::ExportKind,
    format: pw_store::export::ExportFormat,
    filter: Option<pw_store::export::ExportFilter>,
) -> CmdResult<crate::care::Exported> {
    core.export_data(what, format, filter.unwrap_or_default()).await
}

/// Shows an export or a backup in the file manager (nothing outside those folders).
#[tauri::command]
async fn reveal_file(app: tauri::AppHandle, core: State<'_, Arc<Core>>, path: String) -> CmdResult<()> {
    let path = core.revealable(&path).await?;
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| CommandError::new("internal", format!("could not open the file manager: {e}")))
}

/// Opens an alpha's page on BRAIN's website in the browser.
#[tauri::command]
fn open_in_brain(app: tauri::AppHandle, alpha_id: String) -> CmdResult<()> {
    let id = alpha_id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(CommandError::new("invalid", "not an alpha id"));
    }
    app.opener()
        .open_url(
            format!("https://platform.worldquantbrain.com/alpha/{id}"),
            None::<&str>,
        )
        .map_err(|e| CommandError::new("internal", format!("could not open the browser: {e}")))
}

#[tauri::command]
async fn submission_checked_at(core: State<'_, Arc<Core>>, alpha_id: String) -> CmdResult<Option<i64>> {
    core.submission_checked_at(&alpha_id).await
}

#[tauri::command]
async fn ask_records(
    core: State<'_, Arc<Core>>,
    question: String,
    ai: Option<bool>,
) -> CmdResult<pw_auto::ask::Answer> {
    core.ask_records(&question, ai.unwrap_or(false)).await
}

#[tauri::command]
async fn onboarding_state(core: State<'_, Arc<Core>>) -> CmdResult<crate::onboarding::OnboardingState> {
    core.onboarding_state().await
}

#[tauri::command]
async fn onboarding_finish(core: State<'_, Arc<Core>>) -> CmdResult<()> {
    core.onboarding_finish().await
}

#[tauri::command]
fn super_vocabulary(core: State<'_, Arc<Core>>) -> pw_auto::superalpha::Vocabulary {
    core.super_vocabulary()
}

#[tauri::command]
async fn super_expand(
    core: State<'_, Arc<Core>>,
    templates: Vec<String>,
    variables: std::collections::BTreeMap<String, Vec<String>>,
    paired: Option<Vec<Vec<String>>>,
) -> CmdResult<crate::superlab::ExpansionView> {
    core.super_expand(templates, variables, paired.unwrap_or_default())
        .await
}

#[tauri::command]
async fn super_count(
    core: State<'_, Arc<Core>>,
    settings: pw_brain::Settings,
    selections: Vec<String>,
) -> CmdResult<Vec<pw_auto::superalpha::SelectionCount>> {
    core.super_count(settings, selections).await
}

#[tauri::command]
async fn super_suggest(
    core: State<'_, Arc<Core>>,
    settings: pw_brain::Settings,
    own: bool,
    count: usize,
    pool: Option<String>,
    combos_only: Option<bool>,
) -> CmdResult<crate::superlab::Suggested> {
    core.super_suggest(settings, own, count, pool, combos_only.unwrap_or(false)).await
}

#[tauri::command]
async fn super_os_rerun(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
) -> CmdResult<pw_store::campaigns::GateRecord> {
    core.super_os_rerun(alpha_id).await
}

#[tauri::command]
async fn super_queue(
    core: State<'_, Arc<Core>>,
    selections: Vec<String>,
    combos: Vec<String>,
    sweep: Option<pw_auto::superalpha::Sweep>,
    settings: pw_brain::Settings,
    label: Option<String>,
) -> CmdResult<Vec<pw_auto::race::Queued>> {
    core.super_queue(selections, combos, sweep.unwrap_or_default(), settings, label)
        .await
}

#[tauri::command]
async fn queue_process_results(core: State<'_, Arc<Core>>, id: String, offset: u32, limit: u32) -> CmdResult<Vec<pw_store::race::ManualTrial>> {
    let (_, store) = core.gate().await?;
    Ok(store.queue_process_results(&id, offset, limit.clamp(1, 100))?)
}

#[tauri::command]
async fn queue_trials(
    core: State<'_, Arc<Core>>,
    source: Option<String>,
    limit: Option<u32>,
) -> CmdResult<Vec<pw_store::race::ManualTrial>> {
    core.queue_trials(source, limit.unwrap_or(200)).await
}

#[tauri::command]
async fn queue_dismiss_no_potential(core: State<'_, Arc<Core>>, source: Option<String>) -> CmdResult<usize> {
    core.queue_dismiss_no_potential(source).await
}

#[tauri::command]
async fn queue_no_potential_count(core: State<'_, Arc<Core>>, source: Option<String>) -> CmdResult<u32> {
    core.queue_no_potential_count(source).await
}

#[tauri::command]
async fn queue_restore_dismissed(core: State<'_, Arc<Core>>) -> CmdResult<usize> {
    core.queue_restore_dismissed().await
}

#[tauri::command]
async fn scope_datasets(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
) -> CmdResult<Vec<pw_store::catalog::PoolDataset>> {
    core.scope_datasets(scope).await
}

#[tauri::command]
async fn refresh_dataset(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
    dataset: String,
) -> CmdResult<usize> {
    core.refresh_dataset(scope, dataset).await
}

#[tauri::command]
async fn field_kinds(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_store::catalog::KindCorrection>> {
    core.field_kinds().await
}

#[tauri::command]
async fn set_field_kind(core: State<'_, Arc<Core>>, target: String, kind: Option<String>) -> CmdResult<()> {
    core.set_field_kind(target, kind).await
}

#[tauri::command]
async fn scope_fields(
    core: State<'_, Arc<Core>>,
    scope: pw_store::catalog::ScopeKey,
    datasets: Vec<String>,
) -> CmdResult<Vec<crate::data::ScopeField>> {
    core.scope_fields(scope, datasets).await
}

#[tauri::command]
async fn concurrency_get(core: State<'_, Arc<Core>>) -> CmdResult<pw_store::queue::Concurrency> {
    core.concurrency_get().await
}

#[tauri::command]
async fn concurrency_set(
    core: State<'_, Arc<Core>>,
    settings: pw_store::queue::ConcurrencySettings,
) -> CmdResult<pw_store::queue::Concurrency> {
    core.concurrency_set(settings).await
}

#[tauri::command]
async fn queue_set_concurrency(
    core: State<'_, Arc<Core>>,
    limit: u32,
) -> CmdResult<pw_store::queue::Concurrency> {
    core.queue_set_concurrency(limit).await
}

#[tauri::command]
async fn queue_retry(
    core: State<'_, Arc<Core>>,
    job_ids: Option<Vec<String>>,
) -> CmdResult<pw_store::queue::RetryReport> {
    core.queue_retry(job_ids.unwrap_or_default()).await
}

#[tauri::command]
async fn submission_review(core: State<'_, Arc<Core>>, alpha_id: String) -> CmdResult<pw_auto::race::Review> {
    core.submission_review(&alpha_id).await
}

#[tauri::command]
async fn submission_fetch(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    step: String,
) -> CmdResult<pw_auto::race::Review> {
    core.submission_fetch(&alpha_id, &step).await
}

#[tauri::command]
async fn submission_waive(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    item: String,
    reason: String,
) -> CmdResult<pw_auto::race::Review> {
    core.submission_waive(&alpha_id, &item, &reason).await
}

#[tauri::command]
async fn robustness(core: State<'_, Arc<Core>>, alpha_id: String) -> CmdResult<pw_auto::robust::Robustness> {
    core.robustness(&alpha_id).await
}

#[tauri::command]
async fn robustness_run(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    instruments: Vec<pw_auto::robust::Instrument>,
) -> CmdResult<pw_auto::robust::Robustness> {
    core.robustness_run(&alpha_id, instruments).await
}

#[tauri::command]
async fn aqp_plan(core: State<'_, Arc<Core>>, event_id: String) -> CmdResult<pw_auto::aqp::Plan> {
    core.aqp_plan(event_id).await
}

#[tauri::command]
async fn aqp_allocate(
    core: State<'_, Arc<Core>>,
    event_id: String,
    alpha_id: String,
    confirm: bool,
) -> CmdResult<()> {
    core.aqp_allocate(event_id, alpha_id, confirm).await
}

#[tauri::command]
async fn spc_remote(core: State<'_, Arc<Core>>, offset: u32) -> CmdResult<serde_json::Value> {
    core.spc_remote(offset).await
}

#[tauri::command]
async fn spc_submit_live(
    core: State<'_, Arc<Core>>,
    id: String,
    confirm: bool,
) -> CmdResult<serde_json::Value> {
    core.spc_submit_live(id, confirm).await
}

#[tauri::command]
async fn spc_weight_live(
    core: State<'_, Arc<Core>>,
    id: String,
    weight: f64,
    confirm: bool,
) -> CmdResult<()> {
    core.spc_weight_live(id, weight, confirm).await
}

#[tauri::command]
async fn active_competitions(core: State<'_, Arc<Core>>) -> CmdResult<Vec<pw_brain::Competition>> {
    core.active_competitions().await
}

#[tauri::command]
async fn competition_submit(
    core: State<'_, Arc<Core>>,
    competition_id: String,
    alpha_id: String,
    confirm: bool,
) -> CmdResult<crate::race::SubmitResult> {
    core.competition_submit(&competition_id, &alpha_id, confirm).await
}

#[tauri::command]
async fn submission_submit(
    core: State<'_, Arc<Core>>,
    alpha_id: String,
    confirm: bool,
) -> CmdResult<crate::race::SubmitResult> {
    core.submission_submit(&alpha_id, confirm).await
}

#[tauri::command]
async fn notifications_get(core: State<'_, Arc<Core>>) -> CmdResult<bool> {
    core.notifications_get().await
}

#[tauri::command]
fn native_notice(app: tauri::AppHandle, core: State<'_, Arc<Core>>, title: String, body: String) {
    if core.native_notices_enabled() {
        let title: String = title.chars().take(90).collect();
        let body: String = body.chars().take(190).collect();
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

#[tauri::command]
async fn notifications_set(core: State<'_, Arc<Core>>, enabled: bool) -> CmdResult<bool> {
    core.notifications_set(enabled).await
}

/// Builds the core from the environment: `PITWALL_HOME` and `PITWALL_BRAIN_URL` override the defaults;
/// a data folder moved from the app is found through the default folder's pointer.
fn build_core() -> Result<Core, String> {
    let home =
        pw_store::relocate::resolve_home(None).ok_or("cannot find a data directory; set PITWALL_HOME")?;
    let brain_url =
        std::env::var("PITWALL_BRAIN_URL").unwrap_or_else(|_| pw_brain::DEFAULT_BASE_URL.to_string());
    Core::new(
        home,
        &brain_url,
        Arc::new(pw_session::secrets::KeychainStore),
        SessionConfig {
            // One BRAIN account per device: keep a copy of the binding outside the data folder too.
            device_binding_files: pw_session::device::default_config_dir()
                .map(|d| vec![d.join(pw_session::device::BINDING_FILE)])
                .unwrap_or_default(),
            ..SessionConfig::default()
        },
    )
    .map_err(|e| e.message)
}

/// The id the Linux desktop knows the app by: `pitwall`, whatever the binary is called. Wayland
/// compositors match a window's app id to the launcher `pitwall.desktop`, and X11 docks match its
/// WM_CLASS to the launcher's `StartupWMClass=pitwall`; both then show the launcher's icon. Set
/// before GTK starts (GTK otherwise takes the binary's name, `pitwall-desktop`, which no launcher
/// is named after).
fn name_the_app() {
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    {
        glib::set_prgname(Some(APP_ID));
        glib::set_application_name("Pitwall");
    }
}

/// The app's id on the Linux desktop (see [`name_the_app`]): the launcher is `pitwall.desktop`.
pub const APP_ID: &str = "pitwall";

pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("PITWALL_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    // Started by the app as one of its research agents: no window, only the agent's work.
    if let Some((stages, db)) = agentruns::agent_mode() {
        std::process::exit(agentruns::run_agent(stages, db));
    }

    name_the_app();
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let core = Arc::new(build_core()?);
            core.license_gate()
                .set_version(app.package_info().version.to_string());
            app.manage(core.clone());

            // Notices go to the window, and (unless you turned it off) to the OS.
            let notices = app.handle().clone();
            core.set_notifier(Arc::new(move |n: &crate::core::Notice| {
                if let Err(e) = notices.emit("notice", n.clone()) {
                    tracing::warn!("could not send a notice to the window: {e}");
                }
                let body = if matches!(n.kind, "failed" | "ai-failed") {
                    "Open Problems in Pitwall to see the details.".to_owned()
                } else { n.body.chars().take(190).collect() };
                if n.os
                    && let Err(e) = notices
                        .notification()
                        .builder()
                        .title(&n.title)
                        .body(body)
                        .show()
                {
                    tracing::info!("no OS notification: {e}");
                }
            }));

            // Push every session change to the web view.
            let handle = app.handle().clone();
            let mut rx = core.session().subscribe();
            let watching = core.clone();
            tauri::async_runtime::spawn(async move {
                let mut previous_account = None;
                while rx.changed().await.is_ok() {
                    let state = rx.borrow_and_update().clone();
                    let account = match &state {
                        SessionState::Active(session) => Some(session.user_id.clone()),
                        _ => None,
                    };
                    if previous_account.is_some() && previous_account != account {
                        pilot_browser::close_signed_browsers(&handle);
                    }
                    // The session ended while in use: every task waits for sign-in at once.
                    let held = if previous_account.is_some() && account.is_none() {
                        watching.hold_tasks_for_sign_in().await
                    } else {
                        0
                    };
                    previous_account = account;
                    let paused = if held > 0 {
                        format!(" {held} task(s) paused; they resume after you sign in.")
                    } else {
                        String::new()
                    };
                    match &state {
                        SessionState::BiometricRequired { .. } => watching.notify(
                            "signIn",
                            "BRAIN asks for a biometric check",
                            format!("Open Pitwall to finish signing in.{paused}"),
                        ),
                        SessionState::Locked {
                            reason: pw_session::LockReason::BiometricRequired,
                            ..
                        } => watching.notify(
                            "signIn",
                            "Your BRAIN session ended",
                            format!("Pitwall is locked. Verify with biometrics when you are ready.{paused}"),
                        ),
                        SessionState::Locked { .. } => watching.notify(
                            "signIn",
                            "Pitwall is locked",
                            format!("Sign in again to continue.{paused}"),
                        ),
                        _ => {}
                    }
                    if let Err(e) = handle.emit("session-state", state.masked()) {
                        tracing::warn!("could not send the session state to the window: {e}");
                    }
                }
            });

            // Restore the last session: no network call while its token is valid.
            let restoring = core.clone();
            tauri::async_runtime::spawn(async move {
                restoring.session().restore().await;
            });

            // Every half minute: persist the API call log, renew a session that is about to expire,
            // and lock one that has run out.
            let ticking = core.clone();
            tauri::async_runtime::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(30));
                loop {
                    tick.tick().await;
                    ticking.flush_calls().await;
                    ticking.keep_alive().await;
                }
            });

            // Each background runner is supervised: if one ever ends by an unexpected error, it
            // starts again from the database (nothing it did is lost) and says so, so work left
            // overnight carries on instead of stopping silently.
            // Mission Control's runner: works through queued campaigns while signed in.
            supervise(core.clone(), "campaign runner", |c| c.run_research());
            if pw_auto::features::is_enabled("research-pilot") {
                supervise(core.clone(), "research pilot", |c| c.run_pilot());
            }
            // The Data screen's runner: sync jobs (access, catalog, alphas, PnL), alongside campaigns.
            supervise(core.clone(), "sync runner", |c| c.run_syncs());
            // Automatic backups as your policy sets them (weekly, two kept, by default).
            supervise(core.clone(), "backup runner", |c| c.run_backups());
            // Says when BRAIN asks everything to wait (429) and when requests resume.
            supervise(core.clone(), "rate-limit watch", |c| c.run_rate_watch());
            // The owner's revocation list kept current, and check-ins (licensed builds only).
            supervise(core.clone(), "licence watch", |c| c.run_license_watch());
            // The daily digest at your hour: what ran, what is ready to submit, the quota left.
            supervise(core.clone(), "daily digest", |c| c.run_digest());
            // Keeps the computer from sleeping while simulations and research run.
            supervise(core.clone(), "keep-awake", |c| c.run_keep_awake());
            // The research agents' processes: started while a research run needs them.
            supervise(core.clone(), "research agents", |c| c.keep_agents());
            // Race Control's runner: your Workbench simulations, whether or not a campaign runs.
            supervise(core, "simulation queue", |c| c.run_queue());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            session_state,
            license_status,
            license_install,
            license_refresh,
            app_uninstall,
            owner_view,
            owner_revoke_license,
            owner_restore_license,
            owner_revoke_account,
            owner_restore_account,
            owner_publish,
            owner_checkin_config,
            owner_set_checkin,
            owner_users,
            license_can_issue,
            license_issue,
            sign_in,
            open_biometric,
            open_release_downloads,
            request_biometric,
            complete_biometric,
            cancel_biometric,
            sign_out,
            home_summary,
            fx_check,
            catalog_search,
            catalog_operators,
            operator_reference,
            operator_forget_learned,
            operator_access,
            field_profiles,
            field_profile_set,
            field_profiles_classify,
            agent_runs,
            py_batch,
            py_kit,
            features,
            research_methods,
            methods_disabled,
            budget_plan,
            candidate_timeline,
            ensemble_build,
            digest_settings,
            digest_set,
            digest_now,
            settings_export,
            settings_import,
            budget_set_daily,
            method_set_enabled,
            ladder_rung,
            ladder_judge,
            operator_standing,
            operator_quarter,
            operator_submissions,
            refresh_quarter_operators,
            your_record,
            untapped_fields,
            harvest,
            harvest_correlation,
            power_pool,
            power_pool_review,
            osmosis_frontier,
            genius_history,
            agent_run,
            agent_run_start,
            agent_run_stop,
            agent_run_delete,
            agents_restart,
            ledger_overview,
            ledger_hypothesis,
            ledger_create,
            ledger_scratch,
            ledger_update,
            ledger_seal,
            ledger_unseal,
            ledger_decide,
            ledger_delete,
            ledger_note,
            ledger_unfiled,
            experiments,
            alpha_family_scores,
            experiment,
            experiment_feedback,
            ledger_file,
            ledger_hypothesize,
            writeup_view,
            writeup_write,
            writeup_save,
            writeup_queue,
            writeup_advance,
            datasets_overview,
            dataset_page,
            catalog_changes,
            decommission_watch,
            field_dossier,
            field_probe,
            dataset_probe_plan,
            dataset_probe,
            rulebook_view,
            rule_edit,
            rulebook_export,
            setup_sheet,
            advisor_run,
            advisor_report,
            transfer_study,
            field_matrix,
            field_sets,
            transfer_plan,
            template_library,
            template_fill,
            workbench_invent,
            ai_write,
            alpha_explain,
            template_run,
            template_templatize,
            template_check,
            template_save,
            template_delete,
            spc_overview,
            spc_generate,
            spc_design,
            spc_set_sector,
            spc_remote_coverage,
            spc_save,
            spc_run,
            spc_run_history,
            spc_studio,
            public_research,
            pilot::pilot_context,
            pilot::pilot_ask,
            pilot::pilot_execute,
            pilot_loop::pilot_loop,
            pilot_loop::pilot_read_page,
            pilot_loop::pilot_model_check,
            pilot_browser::pilot_signed_browser,
            pilot_workflows::pilot_workflow,
            read_public_page,
            research_models,
            community_drafts,
            community::community_access,
            community::community_generate,
            open_community,
            open_spc_chat,
            spc_verify,
            spc_drop_unlisted,
            spc_set_openfigi_key,
            spc_check,
            spc_mark,
            spc_delete,
            template_campaign,
            sync_alphas,
            alphas_list,
            alphas_matching,
            screen_unsubmitted,
            repair_plan,
            alpha_integrity,
            alpha_checks,
            alphas_edit,
            alphas_compare,
            alpha_tags,
            alphas_export,
            sync_pnl,
            alpha_pnl,
            research_daily_pnl,
            research_repair_inbox,
            research_failed_checks,
            research_dependencies,
            research_alpha_structure,
            system_resources,
            china_lab_access,
            china_lab_browse,
            china_lab_inspect,
            china_lab_queue,
            china_lab_trials,
            china_lab_fetch_pnl,
            china_lab_checks,
            alpha_recordset,
            alpha_correlations,
            research_overview,
            mission_plan,
            quota_experiment,
            research_mode,
            mission_detail,
            mission_save_plan,
            mission_start,
            mission_action,
            campaign_detail,
            campaign_amend,
            campaign_themes,
            campaign_report,
            campaign_action,
            review_queue,
            candidate_review,
            candidate_dossier,
            journal_note,
            proposal_decide,
            journal_edit,
            journal_delete,
            tasks_list,
            task_view,
            task_action,
            lessons_list,
            lesson_add,
            lesson_update,
            lesson_delete,
            archetypes_list,
            archetype_enable,
            ai_overview,
            ai_save,
            ai_set_key,
            ai_models,
            ai_test,
            ai_save_role,
            ai_log,
            ai_usage,
            api_log,
            ai_charter_save,
            crew_threads,
            crew_messages,
            crew_note,
            autopilots,
            autopilot_get,
            autopilot_save,
            autopilot_action,
            osmosis_scopes,
            osmosis_alphas,
            osmosis_compare,
            osmosis_shadow,
            osmosis_save_plan,
            osmosis_plans,
            osmosis_apply,
            osmosis_clear,
            osmosis_delete_plan,
            data_overview,
            sync_queue,
            sync_everything,
            settings_form,
            sim_preflight,
            py_check,
            py_translate,
            py_generate,
            py_harness,
            py_setup,
            queue_stop_running,
            queue_release_sends,
            data_reset,
            decorrelate_candidates,
            decorrelate_plan,
            decorrelate_compare,
            decorrelate_checks,
            decorrelate_genetic,
            decorrelate_field_swaps,
            field_kinds,
            set_field_kind,
            settings_allocate,
            sim_queue,
            queue_overview,
            queue_cancel,
            queue_cancel_many,
            queue_pause_process,
            queue_stop_process,
            queue_cancel_process_waiting,
            queue_dismiss_process,
            queue_retry,
            queue_set_concurrency,
            concurrency_get,
            scope_datasets,
            refresh_dataset,
            scope_fields,
            queue_trials,
            queue_process_results,
            queue_dismiss_no_potential,
            queue_no_potential_count,
            queue_restore_dismissed,
            concurrency_set,
            super_vocabulary,
            super_suggest,
            strategy_pool_map,
            strategy_overview,
            process_control,
            coverage_map,
            free_fields,
            learnings,
            strategy_combo_lab,
            data_care,
            tag_state,
            tag_set,
            backup_now,
            backup_policy_set,
            backup_delete,
            cleanup_get,
            keep_awake_get,
            keep_awake_set,
            cleanup_set,
            cleanup_now,
            delete_local_simulations,
            backup_restore,
            data_move,
            account_wipe,
            app_restart,
            export_data,
            reveal_file,
            ask_records,
            onboarding_state,
            onboarding_finish,
            super_expand,
            super_count,
            super_os_rerun,
            super_queue,
            submission_review,
            submission_fetch,
            submission_checked_at,
            open_in_brain,
            submission_submit,
            active_competitions,
            aqp_plan,
            aqp_allocate,
            spc_remote,
            spc_submit_live,
            spc_weight_live,
            competition_submit,
            submission_waive,
            robustness,
            robustness_run,
            notifications_get,
            native_notice,
            notifications_set,
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        tracing::error!("Pitwall could not start: {e}");
        std::process::exit(1);
    }
}
