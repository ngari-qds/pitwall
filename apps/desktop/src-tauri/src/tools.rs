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
