//! Strategy commands (roadmap Phase 8): the pool map, pyramids with the Genius figures, and the
//! SuperAlpha combo lab.

use pw_auto::strategy::{self, ComboLab, ComboRequest, PoolMap, PoolMapOptions, StrategyOverview};

use crate::core::{CmdResult, Core};

impl Core {
    pub async fn strategy_pool_map(&self, options: PoolMapOptions) -> CmdResult<PoolMap> {
        let (_, store) = self.gate().await?;
        Ok(strategy::pool_map(&store, &options)?)
    }

    pub async fn strategy_overview(&self) -> CmdResult<StrategyOverview> {
        let (_, store) = self.gate().await?;
        Ok(strategy::overview(&store)?)
    }

    /// Where your research has gone, per pyramid, over the last `days` days.
    pub async fn coverage_map(&self, days: u32) -> CmdResult<pw_auto::coverage::CoverageMap> {
        let (_, store) = self.gate().await?;
        crate::care::blocking(move || pw_auto::coverage::coverage_map(&store, days)).await
    }

    /// What worked: the operator changes that improved an alpha in a region (or every region when
    /// none), by data category, learned from the research ledger over the last `days` days.
    pub async fn learnings(
        &self,
        region: Option<String>,
        days: u32,
    ) -> CmdResult<pw_auto::learning::Learnings> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        crate::care::blocking(move || {
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            pw_auto::learning::learnings(&store, cat, region.as_deref(), days)
        })
        .await
    }

    /// A scope's fields no alpha has used (free to simulate — BRAIN does not count them against the
    /// daily limit), grouped by dataset, with the PV1 support fields allowed beside them.
    pub async fn free_fields(
        &self,
        scope: pw_store::catalog::ScopeKey,
    ) -> CmdResult<pw_auto::coverage::FreeFieldReport> {
        let (_, store) = self.gate().await?;
        let scope = pw_store::catalog::ScopeKey::new(
            &scope.instrument_type,
            &scope.region,
            scope.delay,
            &scope.universe,
        );
        crate::care::blocking(move || pw_auto::coverage::free_fields(&store, &scope)).await
    }

    /// Process control: each live alpha's weekly PnL since submission against its in-sample weeks.
    pub async fn process_control(&self, alpha_id: Option<String>) -> CmdResult<pw_auto::spc::ControlWatch> {
        let (_, store) = self.gate().await?;
        crate::care::blocking(move || pw_auto::spc::watch(&store, alpha_id.as_deref())).await
    }

    pub async fn strategy_combo_lab(&self, request: ComboRequest) -> CmdResult<ComboLab> {
        let (_, store) = self.gate().await?;
        Ok(strategy::combo_lab(&store, &request)?)
    }
}
