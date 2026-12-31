//! The Template Studio's commands: the library with its record, filling templates by hand or by a
//! data strategy, running instances, saving any expression as a template, and starting a campaign
//! of chosen templates.

use pw_auto::race::Queued;
use pw_auto::templates::{
    self, FillRequest, Instance, RunRequest, TemplateCampaign, TemplateDraft, TemplateError, TemplateView,
    Templatized,
};
use pw_store::knowledge::Archetype;

use crate::core::{CmdResult, CommandError, Core};

fn template_err(e: TemplateError) -> CommandError {
    match e {
        TemplateError::Store(s) => s.into(),
        TemplateError::Race(pw_auto::race::RaceError::Session(s)) => s.into(),
        TemplateError::Race(pw_auto::race::RaceError::Store(s)) => s.into(),
        TemplateError::Race(pw_auto::race::RaceError::Invalid(m)) | TemplateError::Invalid(m) => {
            CommandError::new("invalid", m)
        }
    }
}

impl Core {
    pub async fn template_library(&self) -> CmdResult<Vec<TemplateView>> {
        let (_, store) = self.gate().await?;
        templates::library(&store).map_err(template_err)
    }

    pub async fn template_fill(&self, req: &FillRequest) -> CmdResult<Vec<Instance>> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let req = req.clone();
        tokio::task::spawn_blocking(move || {
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            let mut instances = templates::fill(&store, cat, &req).map_err(template_err)?;
            if matches!(req.fill, templates::Fill::Auto { .. }) {
                let identities: Vec<_> = instances.iter().map(|instance| {
                    instance.preflight.request_hash.clone().unwrap_or_else(|| instance.expression.clone())
                }).collect();
                let fresh = store.claim_draft_batch("regular-generation", &identities)?;
                instances = instances.into_iter().zip(fresh)
                    .filter_map(|(instance, is_fresh)| is_fresh.then_some(instance)).collect();
            }
            Ok::<_, CommandError>(instances)
        })
        .await
        .map_err(|e| CommandError::new("internal", e.to_string()))?
    }

    pub async fn template_run(&self, req: &RunRequest) -> CmdResult<Vec<Queued>> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        templates::run(&store, cat, req).map_err(template_err)
    }

    /// Fresh expressions for a scope from the operator grammar (and templates, when asked), each
    /// checked like a Workbench simulation and never simulated before.
    pub async fn workbench_invent(
        &self,
        req: &pw_auto::invent::InventRequest,
    ) -> CmdResult<pw_auto::invent::Invented> {
        let (cap, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        // The AI Engineer drafts too when asked and a provider is connected; the rules otherwise.
        let (crew, label): (std::sync::Arc<dyn pw_auto::Crew>, String) = if req.ai {
            self.research_crew(cap.user_id(), &store).await
        } else {
            (
                std::sync::Arc::new(pw_auto::RuleCrew),
                "rules (AI ideas not asked for)".into(),
            )
        };
        let out = if label.starts_with("rules") {
            let store = store.clone();
            let request = req.clone();
            let runtime = tokio::runtime::Handle::current();
            tokio::task::spawn_blocking(move || {
                let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
                    Some(c) => c.as_ref(),
                    None => &pw_fx::NoCatalog,
                };
                runtime.block_on(pw_auto::invent::invent_with_crew(
                    &store,
                    cat,
                    crew.as_ref(),
                    &label,
                    &request,
                ))
            })
            .await
            .map_err(|e| CommandError::new("internal", e.to_string()))?
        } else {
            pw_auto::invent::invent_with_crew(&store, cat, crew.as_ref(), &label, req).await
        }
        .map_err(crate::race::race_err);
        if out.as_ref().is_ok_and(|o| o.ai_error.is_some()) {
            // Invent shows this failure itself; the runner does not report it again.
            let _ = store.set_meta(
                crate::research::AI_FAILURES_SHOWN,
                &pw_store::now_ms().to_string(),
            );
        }
        if let Ok(result) = &out {
            if req.ai && !result.ideas.is_empty() {
                self.notify("ai", "Invent research ready", format!(
                    "{} validated ideas · {} from AI · {} from rules. Open Workbench → Invent.",
                    result.ideas.len(), result.ai_ideas, result.ideas.len() - result.ai_ideas,
                ));
            }
        }
        self.flush_calls().await;
        out
    }

    /// The AI Engineer writes from your idea (Regular alpha, a new template, the SuperAlpha lab);
    /// what it writes is checked before it is shown.
    pub async fn ai_write(&self, req: &pw_auto::write::WriteRequest) -> CmdResult<pw_auto::write::Written> {
        let (cap, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let (crew, label) = self.research_crew(cap.user_id(), &store).await;
        let out = pw_auto::write::write(&store, cat, crew.as_ref(), &label, req)
            .await
            .map_err(crate::race::race_err);
        if let Ok(written) = &out {
            if let Some(error) = &written.error {
                let _ = store.set_meta(
                    crate::research::AI_FAILURES_SHOWN,
                    &pw_store::now_ms().to_string(),
                );
                self.notify("ai", "AI Engineer could not write drafts", error);
            } else if written.drafts.is_empty() {
                self.notify("ai", "No AI drafts passed", "Review the checks or try another research idea.");
            } else {
                self.notify(
                    "ai",
                    "AI Engineer finished",
                    format!("{} checked drafts are ready to review.", written.drafts.len()),
                );
            }
        }
        self.flush_calls().await;
        out
    }

    /// Explains a simulated alpha: the rules' reading of its checks, and the Analyst's diagnosis and
    /// checked rewrites when an AI provider is connected.
    pub async fn alpha_explain(&self, alpha_id: &str) -> CmdResult<pw_auto::explain::Explanation> {
        let (cap, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let (crew, label) = self.research_crew(cap.user_id(), &store).await;
        let out = pw_auto::explain::explain(&store, cat, crew.as_ref(), &label, alpha_id)
            .await
            .map_err(crate::race::race_err);
        if out.as_ref().is_ok_and(|o| o.error.is_some()) {
            // The screen shows this failure itself; the runner does not report it again.
            let _ = store.set_meta(
                crate::research::AI_FAILURES_SHOWN,
                &pw_store::now_ms().to_string(),
            );
        }
        self.flush_calls().await;
        out
    }

    /// An expression as a template (fields, windows and groups become slots), not saved yet.
    pub async fn template_templatize(&self, expression: &str) -> CmdResult<Templatized> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        templates::templatize(expression, cat).map_err(template_err)
    }

    /// Checks a template being written: an example instance, and what would stop it from saving.
    pub async fn template_check(&self, draft: &TemplateDraft) -> CmdResult<templates::TemplateCheck> {
        let _ = self.gate().await?;
        Ok(templates::check_draft(draft))
    }

    pub async fn template_save(&self, draft: &TemplateDraft) -> CmdResult<Archetype> {
        let (_, store) = self.gate().await?;
        templates::save(&store, draft).map_err(template_err)
    }

    /// Moves a template to the trash in one click, used or not (an older version's built-in
    /// too): the results that used it stay in your records. `false` when it was already gone.
    pub async fn template_delete(&self, id: &str) -> CmdResult<bool> {
        let (_, store) = self.gate().await?;
        Ok(store.delete_archetype(id)?)
    }

    /// Creates and starts a mission whose one campaign fills only the chosen templates.
    pub async fn template_campaign(&self, req: &TemplateCampaign) -> CmdResult<String> {
        let (engine, store) = self.engine().await?;
        let plan = templates::campaign_plan(&store, req).map_err(template_err)?;
        let id = engine
            .mission_from_plan(&plan.title, &plan)
            .map_err(|e| CommandError::new("invalid", e.to_string()))?;
        engine
            .start_mission(&id)
            .map_err(|e| CommandError::new("invalid", e.to_string()))?;
        self.research().set_status(false, "starting");
        Ok(id)
    }
}
