//! The SuperAlpha lab: selection templates expanded and checked, BRAIN's count of the alphas each
//! selection picks, and the grid of selections × combos × settings queued as SuperAlphas.

use std::collections::BTreeMap;

use pw_auto::race::{self, Queued};
use pw_auto::spec::{CampaignKind, CampaignSpec, ScopeSpec, SuperSpec};
use pw_auto::superalpha::{self, SelectionCount, Sweep, Vocabulary};
use pw_brain::Settings;
use serde::Serialize;

use crate::care::blocking;
use crate::core::{CmdResult, CommandError, Core};

/// Selection templates and combo expressions generated without AI, for the lab's "Generate" buttons.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggested {
    pub selections: Vec<String>,
    pub combos: Vec<String>,
}

/// One expanded selection and whether it compiles in the selection scope.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandedSelection {
    pub expression: String,
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpansionView {
    pub selections: Vec<ExpandedSelection>,
    pub truncated: bool,
    pub error: Option<String>,
}

fn driver_err(e: pw_auto::driver::DriverError) -> CommandError {
    match e {
        pw_auto::driver::DriverError::Session(s) => CommandError::from(s),
        pw_auto::driver::DriverError::Store(s) => CommandError::from(s),
    }
}

/// Most SuperAlphas one lab run queues (each is one simulation; they run at most three at once).
const MAX_GRID: usize = pw_auto::race::MAX_QUEUED_AT_ONCE;

impl Core {
    pub fn super_vocabulary(&self) -> Vocabulary {
        superalpha::vocabulary()
    }

    /// Expands templates over their variables and checks each selection in its own scope.
    pub async fn super_expand(
        &self,
        templates: Vec<String>,
        variables: BTreeMap<String, Vec<String>>,
        paired: Vec<Vec<String>>,
    ) -> CmdResult<ExpansionView> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let e = superalpha::expand(&templates, &variables, &paired, superalpha::MAX_EXPANSION);
        let options = pw_fx::CheckOptions {
            scope: pw_fx::Scope::Selection,
            ..Default::default()
        };
        let selections = e
            .expressions
            .into_iter()
            .map(|expression| {
                let r = pw_fx::check(&expression, cat, &options);
                let error = r
                    .diagnostics
                    .iter()
                    .find(|d| d.severity == pw_fx::Severity::Error)
                    .map(|d| d.message.clone())
                    .or_else(|| superalpha::scope_problem(&expression, pw_fx::Scope::Selection, &r));
                ExpandedSelection {
                    ok: r.is_simulatable() && error.is_none(),
                    expression,
                    error,
                }
            })
            .collect();
        Ok(ExpansionView {
            selections,
            truncated: e.truncated,
            error: e.error,
        })
    }

    /// Fresh selection templates and combo expressions, generated on demand without AI from your
    /// account's vocabulary and record — the same engine a SuperAlpha campaign uses, drawn so
    /// operators and fields spread, and skipping anything written before. The "Generate" buttons in
    /// the lab call this; the AI crew, when connected, is a separate path.
    pub async fn super_suggest(&self, settings: Settings, own: bool, count: usize, pool: Option<String>, combos_only: bool) -> CmdResult<Suggested> {
        let (_, store) = self.gate().await?;
        let prepared = if pool.is_some() || combos_only { self.compiler_catalog(&store).await? } else { None };
        let count = count.clamp(1, 60);
        blocking(move || {
            let spec = CampaignSpec {
                kind: CampaignKind::SuperAlpha,
                superalpha: SuperSpec {
                    own: Some(own),
                    selections: Vec::new(),
                    combos: Vec::new(),
                    ..Default::default()
                },
                scope: ScopeSpec {
                    instrument_type: settings.instrument_type,
                    region: settings.region,
                    delay: settings.delay,
                    universe: settings.universe,
                },
                ..Default::default()
            };
            if pool.is_some() || combos_only {
                let catalog = prepared
                    .filter(|catalog| !catalog.operators.is_empty())
                    .ok_or_else(|| pw_store::StoreError::Invalid("Sync the BRAIN operator catalog before generating.".into()))?;
                let compiles = |text: &str, scope: pw_fx::Scope| {
                    let report = pw_fx::check(text, catalog.as_ref(), &pw_fx::CheckOptions { scope, ..Default::default() });
                    report.is_simulatable() && superalpha::scope_problem(text, scope, &report).is_none()
                };
                use pw_auto::supercampaign::squash;
                let (mut used_selections, mut used_combos) = pw_auto::supercampaign::used_parts(&store)?;
                used_selections.extend(store.draft_identities("super-selection")?);
                used_combos.extend(store.draft_identities("super-combo")?);
                if combos_only {
                    let has = |name: &str| catalog.operators.get(name).is_some_and(|operator| operator.scopes.contains(&pw_fx::Scope::Combo)) && !catalog.withheld.contains_key(name);
                    let mut rng = pw_auto::rng::Rng::for_wave(pw_store::now_ms(), 0, "super-combo-lab");
                    let used: Vec<_> = used_combos.into_iter().collect();
                    let mut combos = Vec::new();
                    for combo in pw_auto::combos::fresh_diversifying(&mut rng, count, &used, &has, &|text| compiles(text, pw_fx::Scope::Combo)) {
                        if store.claim_drafts(&[("super-combo", &pw_auto::combos::skeleton(&combo))])? {
                            combos.push(combo);
                        }
                    }
                    return Ok(Suggested { selections: Vec::new(), combos });
                }
                use pw_auto::supercampaign::ComponentPool;
                let target = match pool.as_deref() {
                    Some("atom") => ComponentPool::Atom,
                    Some("powerPool") => ComponentPool::PowerPool,
                    Some("both") => ComponentPool::Both,
                    _ => return Err(pw_store::StoreError::Invalid("Choose Atom, Power Pool or both.".into())),
                };
                let mut selections = Vec::new();
                for text in pw_auto::supercampaign::targeted_selections(
                    own, target, pw_store::now_ms(), count, &used_selections,
                    &|text| compiles(text, pw_fx::Scope::Selection),
                ) {
                    if store.claim_drafts(&[("super-selection", &squash(&text))])? {
                        selections.push(text);
                    }
                }
                return Ok(Suggested { selections, combos: Vec::new() });
            }
            // A Generate you clicked writes what you asked for, whatever methods campaigns skip.
            let options =
                pw_auto::supercampaign::fresh_options_with(&store, &spec, pw_store::now_ms(), 0, false)?;
            let mut selections: Vec<String> = Vec::new();
            let mut combos: Vec<String> = Vec::new();
            for o in options {
                if !selections.contains(&o.selection) {
                    selections.push(o.selection);
                }
                if !o.combo.is_empty() && o.combo != "1" && !combos.contains(&o.combo) {
                    combos.push(o.combo);
                }
            }
            selections.truncate(count);
            combos.truncate(count);
            Ok(Suggested { selections, combos })
        })
        .await
    }

    /// Asks BRAIN how many of your alphas each selection picks (no simulation spent).
    pub async fn super_count(
        &self,
        settings: Settings,
        selections: Vec<String>,
    ) -> CmdResult<Vec<SelectionCount>> {
        let _ = self.gate().await?;
        superalpha::count_selections(self.session(), self.governor(), &settings, &selections)
            .await
            .map_err(driver_err)
    }

    /// The anti-overfit check of a SuperAlpha you have: BRAIN lists the alphas its selection picks
    /// (no simulation spent), their missing daily PnL is synced, and the combo is re-run with each
    /// counted only from its OS start.
    pub async fn super_os_rerun(&self, alpha_id: String) -> CmdResult<pw_store::campaigns::GateRecord> {
        let (_, store) = self.gate().await?;
        pw_auto::overfit::run(self.session(), self.governor(), &store, &alpha_id, None)
            .await
            .map_err(driver_err)
    }

    /// Queues every selection × combo × universe × neutralization as a SuperAlpha.
    pub async fn super_queue(
        &self,
        selections: Vec<String>,
        combos: Vec<String>,
        sweep: Sweep,
        settings: Settings,
        label: Option<String>,
    ) -> CmdResult<Vec<Queued>> {
        let grid = superalpha::grid(&selections, &combos, &sweep, &settings, label.as_deref());
        if grid.is_empty() {
            return Err(CommandError::new("invalid", "add at least one selection"));
        }
        if grid.len() > MAX_GRID {
            return Err(CommandError::new(
                "invalid",
                format!(
                    "{} SuperAlphas is more than {MAX_GRID} at once; narrow the selections, combos or sweep",
                    grid.len()
                ),
            ));
        }
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        race::queue_manual(&store, cat, &grid, false).map_err(|e| match e {
            race::RaceError::Invalid(m) => CommandError::new("invalid", m),
            race::RaceError::Session(s) => CommandError::from(s),
            race::RaceError::Store(s) => CommandError::from(s),
        })
    }
}
