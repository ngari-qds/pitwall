use crate::core::{CmdResult, CommandError, Core};
use pw_auto::ladder::{LadderSpec, RungRequest};
use pw_auto::race::ManualRequest;
use pw_brain::{Settings, SimulationKind};
use pw_store::catalog::ScopeKey;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::State;

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new("invalid", message)
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "kebab-case")]
pub(crate) enum Workflow {
    LadderPreview {
        scope: ScopeKey,
        fields: Vec<String>,
        parent: Option<String>,
    },
    LadderQueue {
        scope: ScopeKey,
        fields: Vec<String>,
        parent: Option<String>,
        reviewed: Vec<String>,
    },
    LadderResults {
        batch: String,
    },
    SpcCoverage,
    SpcDraft {
        goal: String,
        region: Option<String>,
        sector: Option<String>,
    },
    SpcRun {
        id: String,
        model: Option<(String, String)>,
    },
    SpcVerify {
        id: String,
    },
    ChinaPreview {
        baseline: String,
    },
    ChinaPair {
        baseline: String,
    },
    ChinaFollowUp {
        baseline: String,
    },
    ChinaQueueFollowUp {
        baseline: String,
        method: String,
    },
}

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 40 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn ladder_settings(scope: &ScopeKey) -> Settings {
    Settings {
        instrument_type: scope.instrument_type.clone(),
        region: scope.region.clone(),
        delay: scope.delay,
        universe: scope.universe.clone(),
        ..Settings::usa_default()
    }
}

fn ladder_label(batch: &str) -> String {
    format!("Pilot Ladder · {batch}")
}

impl Core {
    async fn pilot_ladder(
        &self,
        scope: ScopeKey,
        fields: Vec<String>,
        parent: Option<String>,
        reviewed: Option<Vec<String>>,
    ) -> CmdResult<Value> {
        crate::require_feature("ladder")?;
        let (_, store) = self.gate().await?;
        if !store.scope_has_fields(&scope)? {
            return Err(invalid("Mount the selected scope before previewing."));
        }
        if fields.len() > 6 || fields.iter().any(|field| field.is_empty() || field.len() > 160) {
            return Err(invalid("Choose up to six mounted fields."));
        }
        let mut settings = ladder_settings(&scope);
        let mut baseline = fields;
        let mut wrap = Vec::new();
        if let Some(batch) = &parent {
            if !identifier(batch) {
                return Err(invalid("Enter a valid Pilot Ladder batch ID."));
            }
            let trials = store.manual_trials_for_label(Some(&ladder_label(batch)), 20)?;
            let ids = trials.iter().map(|trial| trial.id.clone()).collect();
            let ranked = self.ladder_judge(ids, LadderSpec::default()).await?;
            let best = ranked
                .iter()
                .filter(|row| row.rank.is_some() && row.unreliable.is_none())
                .min_by_key(|row| row.rank)
                .ok_or_else(|| invalid("Wait for a trusted result before wrapping the batch."))?;
            let original = trials
                .iter()
                .find(|trial| trial.id == best.trial_id)
                .ok_or_else(|| invalid("Could not load the parent settings."))?;
            settings =
                serde_json::from_value(original.settings.clone()).map_err(|err| invalid(err.to_string()))?;
            if settings.region != scope.region
                || settings.universe != scope.universe
                || settings.delay != scope.delay
                || settings.instrument_type != scope.instrument_type
            {
                return Err(invalid("Choose the original batch's exact scope."));
            }
            baseline.clear();
            wrap.push(best.trial_id.clone());
        } else {
            let mounted = store.fields_in_scope(&scope)?;
            if baseline.is_empty() {
                baseline = mounted
                    .iter()
                    .filter(|(_, kind, _)| {
                        kind.eq_ignore_ascii_case("MATRIX") || kind.eq_ignore_ascii_case("VECTOR")
                    })
                    .take(3)
                    .map(|(name, _, _)| name.clone())
                    .collect();
            }
            if baseline.is_empty()
                || baseline
                    .iter()
                    .any(|field| !mounted.iter().any(|(name, _, _)| name == field))
            {
                return Err(invalid("Choose fields that exist in this scope."));
            }
        }
        let rejects =
            pw_auto::race::settings_problems(&store, &settings).map_err(|e| invalid(e.to_string()))?;
        if !rejects.is_empty() {
            return Err(invalid(rejects.join(". ")));
        }
        let is_baseline = wrap.is_empty();
        let request = RungRequest {
            settings: settings.clone(),
            fields: baseline,
            baseline: is_baseline,
            wrap,
            spec: LadderSpec::default(),
            rung: u32::from(!is_baseline),
        };
        let rung = self.ladder_rung(request).await?;
        let mut seen = std::collections::HashSet::new();
        let candidates: Vec<_> = rung
            .items
            .into_iter()
            .filter(|row| seen.insert(row.canonical_hash.clone()))
            .take(8)
            .collect();
        if let Some(reviewed) = reviewed {
            if reviewed.is_empty()
                || reviewed.len() > 8
                || reviewed.len() != candidates.len()
                || !reviewed
                    .iter()
                    .zip(&candidates)
                    .all(|(hash, candidate)| *hash == candidate.canonical_hash)
            {
                return Err(invalid("The candidates changed. Review a fresh preview."));
            }
            let batch = pw_store::new_id();
            let requests = candidates
                .into_iter()
                .map(|row| ManualRequest {
                    expression: row.expression,
                    settings: settings.clone(),
                    kind: SimulationKind::Regular,
                    label: Some(ladder_label(&batch)),
                    hypothesis_id: None,
                    selection: None,
                    combo: None,
                })
                .collect();
            let queued = self.sim_queue(requests, false).await?;
            Ok(json!({"batch":batch,"parent":parent,"queued":queued}))
        } else {
            Ok(
                json!({"scope":scope,"parent":parent,"settings":settings,"rung":rung.rung,"candidates":candidates,"notes":rung.notes}),
            )
        }
    }
}

#[tauri::command]
pub(crate) async fn pilot_workflow(core: State<'_, Arc<Core>>, request: Workflow) -> CmdResult<Value> {
    crate::require_feature("research-pilot")?;
    let (_, store) = core.gate().await?;
    match request {
        Workflow::LadderPreview {
            scope,
            fields,
            parent,
        } => core.pilot_ladder(scope, fields, parent, None).await,
        Workflow::LadderQueue {
            scope,
            fields,
            parent,
            reviewed,
        } => core.pilot_ladder(scope, fields, parent, Some(reviewed)).await,
        Workflow::LadderResults { batch } => {
            crate::require_feature("ladder")?;
            if !identifier(&batch) {
                return Err(invalid("Enter a valid Pilot Ladder batch ID."));
            }
            let trials = store.manual_trials_for_label(Some(&ladder_label(&batch)), 20)?;
            if trials.is_empty() {
                return Err(invalid(
                    "There are no new trials for that batch. Check its queue receipt for reused results.",
                ));
            }
            let judged = core
                .ladder_judge(
                    trials.iter().map(|trial| trial.id.clone()).collect(),
                    LadderSpec::default(),
                )
                .await?;
            Ok(json!({"batch":batch,"settings":trials[0].settings,"results":judged}))
        }
        Workflow::SpcCoverage => Ok(json!(core.spc_remote_coverage().await?)),
        Workflow::SpcDraft { goal, region, sector } => {
            let coverage = core.spc_remote_coverage().await?;
            let least = |choices: &[&str]| {
                choices
                    .iter()
                    .min_by_key(|choice| coverage.segments.get(**choice).copied().unwrap_or(0))
                    .map(|choice| (*choice).to_owned())
            };
            let region = region.or_else(|| least(&pw_auto::spc_prompts::REGIONS));
            let sector = sector.or_else(|| least(&pw_auto::spc_prompts::SECTORS));
            let draft = core.spc_design(goal, region, sector).await?;
            Ok(json!({"coverage":coverage,"draft":draft}))
        }
        Workflow::SpcRun { id, model } => {
            if !identifier(&id) || store.spc_prompt(&id)?.status == "submitted" {
                return Err(invalid("Select an unsubmitted SPC draft."));
            }
            Ok(json!(core.spc_run(id, true, model).await?))
        }
        Workflow::SpcVerify { id } => {
            if !identifier(&id) || store.spc_prompt(&id)?.status == "submitted" {
                return Err(invalid("Select an unsubmitted SPC draft."));
            }
            Ok(json!(core.spc_verify(id).await?))
        }
        Workflow::ChinaPreview { baseline } | Workflow::ChinaFollowUp { baseline } => {
            let _ = core.china_lab_store().await?;
            if !identifier(&baseline) {
                return Err(invalid("Enter a cached CHN alpha ID."));
            }
            let mut study = core.china_pilot_study(baseline.clone()).await?;
            study["trials"] = json!(core.china_lab_trials(baseline).await?);
            Ok(study)
        }
        Workflow::ChinaQueueFollowUp { baseline, method } => {
            let _ = core.china_lab_store().await?;
            if !identifier(&baseline) {
                return Err(invalid("Enter a cached CHN alpha ID."));
            }
            let study = core.china_pilot_study(baseline.clone()).await?;
            if study["advice"]["method"].as_str() != Some(method.as_str()) {
                return Err(invalid(
                    "The evidence changed. Review the latest recommendation first.",
                ));
            }
            Ok(json!(core.china_lab_queue(baseline, vec![method]).await?))
        }
        Workflow::ChinaPair { baseline } => {
            let _ = core.china_lab_store().await?;
            if !identifier(&baseline) {
                return Err(invalid("Enter a cached CHN alpha ID."));
            }
            Ok(json!(
                core.china_lab_queue(baseline, vec!["original".into(), "inverse".into()])
                    .await?
            ))
        }
    }
}
