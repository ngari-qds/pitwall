//! Data intelligence commands: datasets as pages, what changed in the catalog, the decommission
//! watch, and field dossiers from probes (roadmap Phase 6 and 8.7).

use pw_auto::probes::{self, DatasetProbePlan, Dossier};
use pw_store::intel::{CatalogChange, DatasetCard, DatasetPage, DecommissionWatch};

use crate::core::{CmdResult, CommandError, Core};

fn scope(label: &str) -> CmdResult<pw_store::catalog::ScopeKey> {
    probes::scope_from_label(label)
        .ok_or_else(|| CommandError::new("invalid", format!("not a scope: {label}")))
}

fn race_err(e: pw_auto::race::RaceError) -> CommandError {
    match e {
        pw_auto::race::RaceError::Invalid(m) => CommandError::new("invalid", m),
        e => CommandError::new("store", e.to_string()),
    }
}

impl Core {
    pub async fn datasets_overview(&self) -> CmdResult<Vec<DatasetCard>> {
        let (_, store) = self.gate().await?;
        Ok(store.datasets_overview()?)
    }

    pub async fn dataset_page(&self, id: &str) -> CmdResult<DatasetPage> {
        let (_, store) = self.gate().await?;
        Ok(store.dataset_page(id)?)
    }

    pub async fn catalog_changes(&self, days: u32) -> CmdResult<Vec<CatalogChange>> {
        let (_, store) = self.gate().await?;
        let since = pw_store::now_ms() - i64::from(days.clamp(1, 3650)) * 86_400_000;
        Ok(store.catalog_changes(since, 2000)?)
    }

    pub async fn decommission_watch(&self) -> CmdResult<DecommissionWatch> {
        let (_, store) = self.gate().await?;
        Ok(store.decommission_watch()?)
    }

    pub async fn field_dossier(&self, field: &str, scope_label: &str) -> CmdResult<Dossier> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        probes::dossier(&store, cat, field, &scope(scope_label)?).map_err(race_err)
    }

    /// Queues a field's quick (or full) dossier, then returns it.
    pub async fn field_probe(&self, field: &str, scope_label: &str, full: bool) -> CmdResult<Dossier> {
        {
            let (_, store) = self.gate().await?;
            let catalog = self.compiler_catalog(&store).await?;
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            probes::queue_dossier(&store, cat, field, &scope(scope_label)?, full).map_err(race_err)?;
        }
        self.field_dossier(field, scope_label).await
    }

    pub async fn dataset_probe_plan(&self, dataset: &str, scope_label: &str) -> CmdResult<DatasetProbePlan> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        probes::dataset_probe_plan(&store, cat, dataset, &scope(scope_label)?).map_err(race_err)
    }

    /// Queues the quick dossier of one field per family of a dataset; returns how many simulations.
    pub async fn dataset_probe(&self, dataset: &str, scope_label: &str) -> CmdResult<usize> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        probes::queue_dataset_probes(&store, cat, dataset, &scope(scope_label)?).map_err(race_err)
    }
}
