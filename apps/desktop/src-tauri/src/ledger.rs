//! The research ledger's commands: hypotheses (written, sealed, decided), their trials and
//! integrity, notes, and filing trials that ran without a hypothesis.

use pw_store::ledger::{HypothesisDraft, HypothesisStatus};
use pw_store::research::{HypothesisView, LedgerOverview, LedgerTrial, TrialScope};
use serde::Serialize;

use crate::core::{CmdResult, CommandError, Core};

/// The result of writing a hypothesis for a potential alpha: the new hypothesis, whether the AI
/// wrote it (else the structural starter), why the AI did not when it did not, and how many trials
/// were filed under it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hypothesized {
    pub view: HypothesisView,
    pub from_ai: bool,
    pub note: Option<String>,
    pub filed: usize,
}

impl Core {
    pub async fn ledger_overview(&self) -> CmdResult<LedgerOverview> {
        let (_, store) = self.gate().await?;
        Ok(store.ledger_overview()?)
    }

    pub async fn ledger_hypothesis(&self, id: &str) -> CmdResult<HypothesisView> {
        let (_, store) = self.gate().await?;
        Ok(store.hypothesis_view(id)?)
    }

    pub async fn ledger_create(&self, draft: &HypothesisDraft) -> CmdResult<HypothesisView> {
        let (_, store) = self.gate().await?;
        let id = store.create_hypothesis(draft)?;
        Ok(store.hypothesis_view(&id)?)
    }

    /// A draft named for today, for a quick idea; its trials count like any other.
    pub async fn ledger_scratch(&self) -> CmdResult<HypothesisView> {
        let (_, store) = self.gate().await?;
        let today =
            pw_store::series::date_string(i32::try_from(pw_store::now_ms() / 86_400_000).unwrap_or(0));
        let id = store.create_hypothesis(&HypothesisDraft {
            title: format!("Scratch · {today}"),
            idea: "Quick exploration; write the idea down when it becomes one.".into(),
            ..HypothesisDraft::default()
        })?;
        Ok(store.hypothesis_view(&id)?)
    }

    pub async fn ledger_update(&self, id: &str, draft: &HypothesisDraft) -> CmdResult<HypothesisView> {
        let (_, store) = self.gate().await?;
        store.update_hypothesis(id, draft)?;
        Ok(store.hypothesis_view(id)?)
    }

    pub async fn ledger_seal(&self, id: &str, rationale: &str) -> CmdResult<HypothesisView> {
        let (_, store) = self.gate().await?;
        store.seal_hypothesis(id, rationale)?;
        Ok(store.hypothesis_view(id)?)
    }

    pub async fn ledger_unseal(&self, id: &str, rationale: &str) -> CmdResult<HypothesisView> {
        let (_, store) = self.gate().await?;
        if rationale.trim().is_empty() {
            return Err(CommandError::new(
                "invalid",
                "say why you are looking at the held-out period",
            ));
        }
        store.unseal_hypothesis(id, rationale)?;
        Ok(store.hypothesis_view(id)?)
    }

    pub async fn ledger_decide(
        &self,
        id: &str,
        status: HypothesisStatus,
        rationale: &str,
        trial_ids: &[String],
    ) -> CmdResult<HypothesisView> {
        let (_, store) = self.gate().await?;
        store.set_hypothesis_status(id, status, rationale, trial_ids)?;
        Ok(store.hypothesis_view(id)?)
    }

    pub async fn ledger_delete(&self, id: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        Ok(store.delete_hypothesis(id)?)
    }

    pub async fn ledger_note(&self, id: &str, body: &str) -> CmdResult<HypothesisView> {
        let (_, store) = self.gate().await?;
        if body.trim().is_empty() {
            return Err(CommandError::new("invalid", "the note is empty"));
        }
        store.add_note(Some(id), None, body.trim())?;
        Ok(store.hypothesis_view(id)?)
    }

    pub async fn ledger_unfiled(&self, limit: u32) -> CmdResult<Vec<LedgerTrial>> {
        let (_, store) = self.gate().await?;
        Ok(store.ledger_trials(&TrialScope::Unfiled, limit)?)
    }

    pub async fn ledger_file(
        &self,
        trial_ids: &[String],
        hypothesis_id: &str,
        reason: &str,
    ) -> CmdResult<usize> {
        let (_, store) = self.gate().await?;
        Ok(store.file_trials(trial_ids, hypothesis_id, reason)?)
    }

    /// Writes the hypothesis a potential alpha's expression implies (the Strategist when an AI
    /// provider is connected, else a starter from the expression's structure), creates it, and files
    /// the given trials under it so they can be re-simulated under a hypothesis.
    pub async fn ledger_hypothesize(
        &self,
        expression: &str,
        numbers: Option<serde_json::Value>,
        trial_ids: &[String],
    ) -> CmdResult<Hypothesized> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let (crew, _label) = pw_auto::connect_crew(store.clone(), &self.keys()).await;
        // AI hypotheses turned off (Settings → Methods): the structural starter, no AI asked.
        let ai_on = !pw_auto::methods::disabled(&store).contains("ai.hypothesis");
        let rules = pw_auto::crew::RuleCrew;
        let crew: &dyn pw_auto::crew::Crew = if ai_on { crew.as_ref() } else { &rules };
        let drafted = pw_auto::hypothesize::draft(cat, crew, expression, numbers.as_ref()).await;
        self.flush_calls().await;
        let id = store.create_hypothesis(&drafted.draft)?;
        let filed = if trial_ids.is_empty() {
            0
        } else {
            store.file_trials(
                trial_ids,
                &id,
                "filed under the hypothesis written for this potential alpha",
            )?
        };
        let view = store.hypothesis_view(&id)?;
        if drafted.from_ai {
            self.notify("ai", "Strategy hypothesis ready", format!("{} · {filed} trials filed in Research.", view.hypothesis.draft.title));
        }
        Ok(Hypothesized {
            view,
            from_ai: drafted.from_ai,
            note: drafted.note,
            filed,
        })
    }
}
