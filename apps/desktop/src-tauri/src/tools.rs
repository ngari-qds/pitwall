//! Research tools in the desktop app: the Operator Ladder in the Workbench, your operators'
//! standing and the quarter's audit, Your record, the Untapped Fields finder, the Power Pool
//! picker, the Osmosis frontier and the Genius snapshots. Everything here reads the local store
//! (nothing is sent to BRAIN); a ladder's rung is simulated through the Race queue like any other.

use std::sync::Arc;

use pw_auto::ladder::{LadderSpec, OperatorStanding, Rung, RungRequest, TrialJudged};
use pw_auto::powerpool::{Marks, Picked};
use pw_auto::record::{Record, RecordRequest};
use pw_auto::strategy::GeniusSnapshot;
use pw_auto::untapped::{FinderRequest, Found};
use pw_store::Store;
use pw_store::catalog::ScopeKey;

use crate::core::{CmdResult, CommandError, Core};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenedAlpha {
    pub alpha: pw_store::alphas::AlphaRow,
    pub datasets: Vec<String>,
    pub new_datasets: usize,
    pub recent_dataset_uses: usize,
    pub history_years: f64,
    pub passing_checks: usize,
    pub total_checks: usize,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsubmittedScreen {
    pub rows: Vec<ScreenedAlpha>,
    pub missing_pnl: Vec<String>,
    pub rejected_history: usize,
}

fn internal(e: impl std::fmt::Display) -> CommandError {
    CommandError::new("internal", e.to_string())
}

/// Runs `f` with the store off the async threads (these read many rows).
async fn blocking<T: Send + 'static>(
    store: Arc<Store>,
    f: impl FnOnce(&Store) -> pw_store::Result<T> + Send + 'static,
) -> CmdResult<T> {
    tokio::task::spawn_blocking(move || f(&store))
        .await
        .map_err(internal)?
        .map_err(CommandError::from)
}

impl Core {
    /// A bounded, local review of passing unsubmitted alphas. The first priority is a
    /// dataset absent from the scope's recent active book and the shortlist so far.
    pub async fn screen_unsubmitted(
        &self,
        mut filter: pw_store::alphas::AlphaFilter,
        history_years: u8,
        needs_repair: bool,
    ) -> CmdResult<UnsubmittedScreen> {
        use pw_store::alphas::{AlphaFilter, AlphaOrder, AlphaRow};
        use std::collections::{HashMap, HashSet};
        let (_, store) = self.gate().await?;
        let Some(catalog) = self.compiler_catalog(&store).await? else {
            return Err(CommandError::new("invalid", "Sync the field catalog before screening datasets."));
        };
        blocking(store, move |store| {
            let datasets = |row: &AlphaRow| row.code.as_ref()
                .and_then(|source| pw_fx::check(source, catalog.as_ref(), &Default::default()).analysis)
                .map_or_else(Vec::new, |analysis| analysis.datasets);
            filter.kind = Some("REGULAR".into());
            filter.status = Some("UNSUBMITTED".into());
            filter.passing_checks = false;
            filter.limit = Some(600);
            filter.offset = None;
            filter.order = AlphaOrder::SharpeDesc;
            let active = store.alphas(&AlphaFilter {
                kind: filter.kind.clone(), status: Some("ACTIVE".into()), region: filter.region.clone(),
                delay: filter.delay, limit: Some(1_500), ..Default::default()
            })?;
            let mut use_count = HashMap::<_, usize>::new();
            let scope = |row: &AlphaRow| (row.region.clone(), row.delay);
            for row in &active {
                for dataset in datasets(row) {
                    *use_count.entry((scope(row), dataset)).or_default() += 1;
                }
            }
            let mut families = HashSet::new();
            let mut candidates = Vec::new();
            let mut missing_pnl = Vec::new();
            let mut rejected_history = 0;
            let rows = store.alphas(&filter)?;
            let ids: Vec<_> = rows.iter().map(|alpha| alpha.alpha_id.clone()).collect();
            let pnl: HashMap<_, _> = store.series_many(&ids, pw_sync::pnl::PNL)?.into_iter().collect();
            for alpha in rows {
                let checks = store.alpha_checks(&alpha.alpha_id)?;
                let (passed, total, failed) = pw_auto::repair::check_score(&checks);
                let qualifies = total > 0 && if needs_repair { failed > 0 && passed * 4 >= total * 3 } else { passed == total };
                if !qualifies { continue; }
                let stats = store.alpha(&alpha.alpha_id).ok().and_then(|alpha| alpha.in_sample);
                if stats.as_ref().is_none_or(|stats| pw_auto::judge::unreliable(stats).is_some()) {
                    rejected_history += 1;
                    continue;
                }
                let Some(series) = pnl.get(&alpha.alpha_id) else {
                    missing_pnl.push(alpha.alpha_id);
                    continue;
                };
                let history = pw_auto::repair::history(Some(series), history_years.clamp(6, 8));
                if history.problem.is_some() {
                    rejected_history += 1;
                    continue;
                }
                let fields = datasets(&alpha);
                let family = alpha.family_hash.as_ref().unwrap_or(&alpha.alpha_id);
                if !fields.is_empty() && families.insert((scope(&alpha), family.clone())) {
                    candidates.push((alpha, fields, history.years, passed, total));
                }
            }
            let mut out = Vec::new();
            while !candidates.is_empty() && out.len() < 40 {
                let diversity = |alpha: &AlphaRow, ids: &[String]| {
                    let mut novel = 0;
                    let mut total = 0;
                    for id in ids {
                        let count = use_count.get(&(scope(alpha), id.clone())).copied().unwrap_or_default();
                        novel += usize::from(count == 0);
                        total += count;
                    }
                    (novel, total)
                };
                // Preserve Sharpe order for ties, and favor alphas using less represented data.
                let (best, (new_datasets, recent_dataset_uses)) = candidates.iter().enumerate()
                    .map(|(i, (alpha, ids, _, _, _))| (i, diversity(alpha, ids)))
                    .min_by_key(|(i, (novel, used))| (std::cmp::Reverse(*novel), *used, *i))
                    .expect("nonempty candidates");
                let (alpha, datasets, history_years, passing_checks, total_checks) = candidates.remove(best);
                for dataset in &datasets {
                    *use_count.entry((scope(&alpha), dataset.clone())).or_default() += 1;
                }
                out.push(ScreenedAlpha { alpha, datasets, new_datasets, recent_dataset_uses, history_years, passing_checks, total_checks });
            }
            Ok(UnsubmittedScreen { rows: out, missing_pnl, rejected_history })
        }).await
    }

    pub async fn repair_plan(&self, alpha_id: String) -> CmdResult<pw_auto::repair::RepairPlan> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        blocking(store, move |store| {
            let catalog: &dyn pw_fx::Catalog = match &catalog {
                Some(catalog) => catalog.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            pw_auto::repair::plan(store, catalog, &alpha_id)
        }).await
    }

    /// One rung of the Operator Ladder: the fields (rung 0), or the trials to wrap, through every
    /// chosen operator, with what was left out and why.
    pub async fn ladder_rung(&self, req: RungRequest) -> CmdResult<Rung> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| pw_auto::ladder::manual_rung(s, &req)).await
    }

    /// A ladder's simulated trials, judged: trusted results ranked by fitness, then Sharpe, with
    /// what failed and the repair to try.
    pub async fn ladder_judge(
        &self,
        trial_ids: Vec<String>,
        spec: LadderSpec,
    ) -> CmdResult<Vec<TrialJudged>> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| {
            pw_auto::ladder::judge_trials(s, &trial_ids, &spec)
        })
        .await
    }

    /// Your best and usual operators, and which the quarter's submitted alphas use.
    pub async fn operator_standing(&self) -> CmdResult<OperatorStanding> {
        let (_, store) = self.gate().await?;
        blocking(store, pw_auto::ladder::standing).await
    }

    pub async fn operator_quarter(&self, quarter: String) -> CmdResult<pw_auto::audit::OperatorAudit> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| pw_auto::audit::quarter_history(s, &quarter)).await
    }

    pub async fn operator_submissions(&self, quarter: String, operator: String) -> CmdResult<Vec<pw_auto::audit::OperatorSubmission>> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| pw_auto::audit::operator_submissions(s, &quarter, &operator)).await
    }

    pub async fn refresh_quarter_operators(&self) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        let result = pw_sync::account::sync_quarter_operators(self.session(), &store, Some(self.governor())).await;
        self.flush_calls().await;
        Ok(result?)
    }

    /// What did best for you in each market.
    pub async fn your_record(&self, req: RecordRequest) -> CmdResult<Record> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| pw_auto::record::record(s, &req)).await
    }

    /// Fields few researchers use whose coverage and history are good, ranked by your record.
    pub async fn untapped_fields(&self, req: FinderRequest) -> CmdResult<Found> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| pw_auto::untapped::find(s, &req)).await
    }

    /// Alphas that clear the Power Pool marks, least correlated with each other first.
    pub async fn power_pool(&self, marks: Marks) -> CmdResult<Picked> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| pw_auto::powerpool::pick(s, &marks)).await
    }

    /// Reviews the PowerPoolSelected-tagged alphas of a region: which to keep, which to untag, and
    /// how far the region is from the target of 25.
    pub async fn power_pool_review(&self, marks: Marks) -> CmdResult<pw_auto::powerpool::Review> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| pw_auto::powerpool::review(s, &marks)).await
    }

    /// The efficient frontier of an Osmosis scope's alphas, with the tangency portfolio and the
    /// greedy best n.
    pub async fn osmosis_frontier(
        &self,
        scope: ScopeKey,
        include_super: bool,
    ) -> CmdResult<Option<pw_quant::frontier::Frontier>> {
        let (_, store) = self.gate().await?;
        tokio::task::spawn_blocking(move || pw_auto::osmosis::frontier(&store, &scope, include_super))
            .await
            .map_err(internal)?
            .map_err(|e| CommandError::new("invalid", e.to_string()))
    }

    /// Kept Genius snapshots, newest first, with what moved since the one before.
    pub async fn genius_history(&self, limit: u32) -> CmdResult<Vec<GeniusSnapshot>> {
        let (_, store) = self.gate().await?;
        blocking(store, move |s| {
            pw_auto::strategy::genius_history(s, limit.clamp(1, 400))
        })
        .await
    }
}
