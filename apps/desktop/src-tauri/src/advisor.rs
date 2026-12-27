//! The rulebook, the Setup Sheet and its experiment, and transfer studies (roadmap Phase 7).

use pw_auto::advisor::{self, AdvisorReport, RulebookView, SetupSheet};
use pw_auto::probes::scope_from_label;
use pw_store::catalog::{FieldMatrix, FieldSet, ScopeKey};
use pw_store::intel::TransferStudy;
use serde_json::Value;

use crate::core::{CmdResult, CommandError, Core};

fn scope(label: &str) -> CmdResult<pw_store::catalog::ScopeKey> {
    scope_from_label(label).ok_or_else(|| CommandError::new("invalid", format!("not a scope: {label}")))
}

fn race_err(e: pw_auto::race::RaceError) -> CommandError {
    match e {
        pw_auto::race::RaceError::Invalid(m) => CommandError::new("invalid", m),
        e => CommandError::new("store", e.to_string()),
    }
}

impl Core {
    pub async fn rulebook_view(&self) -> CmdResult<RulebookView> {
        let (_, store) = self.gate().await?;
        advisor::rulebook_view(&store, self.consultant()).map_err(race_err)
    }

    /// Edits one rulebook entry (`null` returns it to the shipped value), with a reason.
    pub async fn rule_edit(&self, id: &str, value: Value, reason: &str) -> CmdResult<RulebookView> {
        {
            let (_, store) = self.gate().await?;
            advisor::edit_rule(&store, id, &value, reason).map_err(race_err)?;
        }
        self.rulebook_view().await
    }

    /// The rulebook in force, as TOML, to keep or share.
    pub async fn rulebook_export(&self) -> CmdResult<String> {
        let (_, store) = self.gate().await?;
        let (book, _, _) = advisor::rulebook(&store).map_err(race_err)?;
        book.to_toml()
            .map_err(|e| CommandError::new("invalid", e.to_string()))
    }

    pub async fn setup_sheet(&self, dataset: &str, scope_label: &str) -> CmdResult<SetupSheet> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        advisor::setup_sheet(&store, cat, dataset, &scope(scope_label)?).map_err(race_err)
    }

    /// Queues the experiment's cells that have no result yet, then returns the sheet.
    pub async fn advisor_run(&self, dataset: &str, scope_label: &str) -> CmdResult<SetupSheet> {
        {
            let (_, store) = self.gate().await?;
            let catalog = self.compiler_catalog(&store).await?;
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            advisor::run_experiment(&store, cat, dataset, &scope(scope_label)?).map_err(race_err)?;
        }
        self.setup_sheet(dataset, scope_label).await
    }

    pub async fn advisor_report(&self) -> CmdResult<AdvisorReport> {
        let (_, store) = self.gate().await?;
        advisor::advisor_report(&store).map_err(race_err)
    }

    pub async fn transfer_study(&self, from: &str, to: &str) -> CmdResult<TransferStudy> {
        let (_, store) = self.gate().await?;
        Ok(store.transfer_study(&scope(from)?, &scope(to)?)?)
    }

    pub async fn field_matrix(&self, scopes: Vec<ScopeKey>, minimum: usize, query: String, coverage: f64, offset: usize) -> CmdResult<FieldMatrix> {
        let (_, store) = self.gate().await?;
        crate::care::blocking(move || store.field_matrix(&scopes, minimum, &query, coverage, offset)).await
    }

    pub async fn field_sets(&self, edit: Option<(String, Option<FieldSet>)>) -> CmdResult<Vec<FieldSet>> {
        let (_, store) = self.gate().await?;
        crate::care::blocking(move || match edit {
            Some((name, set)) => store.edit_field_set(&name, set),
            None => store.field_sets(),
        }).await
    }

    /// Your winners worth carrying to another region, best first (nothing is simulated).
    pub async fn transfer_plan(&self, limit: usize) -> CmdResult<Vec<pw_auto::transfer::TransferCandidate>> {
        let (_, store) = self.gate().await?;
        crate::care::blocking(move || pw_auto::transfer::plan(&store, limit.clamp(1, 200))).await
    }
}
