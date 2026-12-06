//! What a campaign pre-registers (its spec) and what a mission plan contains.

use pw_brain::Settings;
use pw_fx::Structure;
use serde::{Deserialize, Serialize};

/// The share of a campaign's candidates each structure class should get.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureShare {
    pub structure: Structure,
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScopeSpec {
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universe: String,
}

/// No scope is assumed: plans fill it from what the account may use, and a spec without one is
/// refused.
impl Default for ScopeSpec {
    fn default() -> Self {
        Self {
            instrument_type: String::new(),
            region: String::new(),
            delay: 1,
            universe: String::new(),
        }
    }
}

impl ScopeSpec {
    pub fn key(&self) -> pw_store::catalog::ScopeKey {
        pw_store::catalog::ScopeKey::new(&self.instrument_type, &self.region, self.delay, &self.universe)
    }

    pub fn label(&self) -> String {
        format!("{}·{}·{}", self.region, self.delay, self.universe)
    }
}

/// Simulation settings besides the scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsSpec {
    pub neutralization: String,
    pub decay: u32,
    pub truncation: f64,
    pub pasteurization: String,
    pub nan_handling: String,
    pub unit_handling: String,
    /// BRAIN's test period (an ISO-8601 duration such as `P1Y`): held out of IS during the search.
    pub test_period: Option<String>,
}

impl Default for SettingsSpec {
    fn default() -> Self {
        Self {
            neutralization: "INDUSTRY".into(),
            decay: 0,
            truncation: 0.08,
            pasteurization: "ON".into(),
            nan_handling: "OFF".into(),
            unit_handling: "VERIFY".into(),
            test_period: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Budget {
    /// Simulations for the whole campaign.
    pub sims: u64,
    /// Simulations per UTC day (on top of the governor's reserve for your manual work).
    pub sims_per_day: u64,
    /// AI tokens for the whole campaign (0 = no AI).
    pub ai_tokens: u64,
    /// Wall-clock limit in hours.
    pub wall_hours: f64,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            sims: 300,
            sims_per_day: 200,
            ai_tokens: 150_000,
            wall_hours: 72.0,
        }
    }
}

/// Funnel thresholds (docs/AUTOMATION.md §6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gates {
    pub min_sharpe: f64,
    pub min_fitness: f64,
    pub min_turnover: f64,
    pub max_turnover: f64,
    /// Profit per dollar traded, in basis points; `None` = not gated.
    pub min_margin_bps: Option<f64>,
    /// BRAIN's own checks must not report a failure.
    pub brain_checks: bool,
    /// Deflated Sharpe against the campaign family.
    pub min_deflated: f64,
    pub max_self_correlation: f64,
    /// Sharpe over the most recent two years of daily PnL; `None` = not gated.
    pub min_recent_sharpe: Option<f64>,
    /// Holdout: the most recent two years of daily PnL are held out and must keep at least this
    /// share of the Sharpe the earlier years earned (an alpha fitted to its history fades in the
    /// part it did not see); `None` = not gated.
    pub min_holdout_ratio: Option<f64>,
    /// Stability by year: the share of calendar years (in daily PnL) with a positive Sharpe must
    /// reach this; `None` = not gated.
    pub min_positive_years: Option<f64>,
    /// And no year's Sharpe below this; `None` = not gated.
    pub min_year_sharpe: Option<f64>,
    /// BRAIN's sub-universe check gets a gate of its own in the trail (it passes when BRAIN did
    /// not report it).
    pub sub_universe: bool,
    /// Stop spending simulations on an expression family after this many of its candidates failed
    /// with none passing the screen; `None` = never.
    pub family_burn: Option<u32>,
    /// Results that cannot be trusted are rejected: a 2-year Sharpe of 0 (the data stopped
    /// updating), or a Sharpe of 5 or more, or 3 or more with a drawdown under 1% (stale or
    /// look-ahead data).
    pub reliability: bool,
}

impl Default for Gates {
    fn default() -> Self {
        Self {
            min_sharpe: 1.25,
            min_fitness: 1.0,
            min_turnover: 0.01,
            max_turnover: 0.7,
            min_margin_bps: None,
            brain_checks: true,
            min_deflated: 0.95,
            max_self_correlation: 0.7,
            min_recent_sharpe: Some(0.5),
            min_holdout_ratio: Some(0.5),
            min_positive_years: Some(0.6),
            min_year_sharpe: None,
            sub_universe: true,
            family_burn: Some(6),
            reliability: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StopRules {
    /// Stop after this many shortlisted candidates.
    pub shortlist_target: u64,
    /// Stop after this many waves in a row without a candidate reaching the local gates.
    pub max_waves_without_progress: u64,
}

impl Default for StopRules {
    fn default() -> Self {
        Self {
            shortlist_target: 5,
            max_waves_without_progress: 15,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RefinePolicy {
    pub enabled: bool,
    /// Extra simulations per survivor (neighbouring windows, the neutralization ladder).
    pub max_per_survivor: u32,
    /// A near miss the screen rejects gets one repair chosen by what failed (reverse, smooth,
    /// longer or shorter windows, rank, another neutralization); which repair works is learned.
    pub repairs: bool,
}

impl Default for RefinePolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            max_per_survivor: 3,
            repairs: true,
        }
    }
}

/// Settings an expression is tried in besides the campaign's own, after it is generated: other
/// universes of the same region and delay, and other neutralizations. Only universes the account
/// may use and whose catalog is fetched (so the expression is checked there before it is sent),
/// and only neutralizations the account is offered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SweepSpec {
    pub universes: Vec<String>,
    pub neutralizations: Vec<String>,
    /// Every candidate is tried in every setting; otherwise (the default) only candidates that
    /// pass the local gates are, which costs far fewer simulations.
    pub every: bool,
}

impl SweepSpec {
    pub fn is_empty(&self) -> bool {
        self.universes.is_empty() && self.neutralizations.is_empty()
    }
}

/// How a data field is preferred when the generator picks one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DataStrategy {
    /// Covered fields, less crowded ones first when `prefer_uncrowded` is set.
    #[default]
    Balanced,
    /// Fields from datasets BRAIN scores highly (its value score for the scope).
    ValueScore,
    /// Fields few researchers and alphas use.
    LeastCrowded,
    /// The best-covered fields.
    Coverage,
    /// Datasets with a high pyramid multiplier (pyramids that pay more because few alphas use them).
    PyramidMultiplier,
    /// Every usable field equally likely.
    Uniform,
    /// Fields few researchers use whose coverage is good, from the datasets and categories your
    /// own record says hold up best (the Untapped Fields finder's ranking); no bookkeeping fields.
    Untapped,
}

impl DataStrategy {
    pub fn label(self) -> &'static str {
        match self {
            DataStrategy::Balanced => "balanced",
            DataStrategy::ValueScore => "value score",
            DataStrategy::LeastCrowded => "least crowded",
            DataStrategy::Coverage => "coverage",
            DataStrategy::PyramidMultiplier => "pyramid multiplier",
            DataStrategy::Uniform => "uniform",
            DataStrategy::Untapped => "untapped",
        }
    }
}

/// Where a wave's candidates come from; shares are normalised over the sources that can produce
/// anything (mutation needs results to mutate, the grammar needs the account's operators).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceMix {
    /// Archetypes: ideas with an economic rationale and typed slots.
    pub templates: f64,
    /// New operator compositions from the account's own operator catalog.
    pub grammar: f64,
    /// Changes to the campaign's best results so far (field, operator, group, smoothing, sign).
    pub mutation: f64,
}

impl Default for SourceMix {
    fn default() -> Self {
        Self {
            templates: 0.4,
            grammar: 0.35,
            mutation: 0.25,
        }
    }
}

/// How the deterministic generator searches (with or without AI).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GeneratorSpec {
    pub sources: SourceMix,
    pub data: DataStrategy,
    /// At most this many candidates of one expression family (the same operators, any fields and
    /// windows) in a wave.
    pub max_per_family_per_wave: usize,
    /// At most this many candidates of one family over the whole campaign; every extra try counts
    /// against the family's deflated Sharpe.
    pub max_per_family: usize,
    /// Operators the grammar and mutations never use.
    pub exclude_operators: Vec<String>,
    /// Grammar shapes (by id) or kinds of idea (`nesting`, `arithmetic`, `transform`, `logic`) the
    /// grammar may use; empty: all of them.
    pub shapes: Vec<String>,
    /// Also use the datasets' own group fields (not only industry, subindustry, sector, market…).
    pub dataset_groups: bool,
    /// Expressions the AI Engineer drafts per wave, split across the structure classes by their
    /// shares (only when the campaign uses AI and a provider is connected).
    pub ai_drafts: usize,
}

/// The AI Engineer's drafts per wave unless a plan says otherwise.
pub const AI_DRAFTS_DEFAULT: usize = 3;
/// At most this many AI drafts per wave.
pub const AI_DRAFTS_MAX: usize = 50;

impl Default for GeneratorSpec {
    fn default() -> Self {
        Self {
            sources: SourceMix::default(),
            data: DataStrategy::Balanced,
            max_per_family_per_wave: 2,
            max_per_family: 12,
            exclude_operators: Vec::new(),
            shapes: Vec::new(),
            dataset_groups: false,
            ai_drafts: AI_DRAFTS_DEFAULT,
        }
    }
}

/// What a campaign searches for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CampaignKind {
    /// New alphas from data fields (the generator's templates, grammar and mutations).
    #[default]
    Regular,
    /// SuperAlphas: selections of your existing alphas, combined by a combo.
    SuperAlpha,
    /// The Operator Ladder: fields through every operator, the best wrapped again, rung by rung.
    Ladder,
}

impl CampaignKind {
    /// The campaign row's kind.
    pub fn as_str(self) -> &'static str {
        match self {
            CampaignKind::Regular => "regular",
            CampaignKind::SuperAlpha => "superalpha",
            CampaignKind::Ladder => "ladder",
        }
    }
}

/// What a SuperAlpha campaign tries: selection templates (with `{variables}`) × combos. Empty
/// lists are written from your alphas in the scope when the campaign runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SuperSpec {
    /// Self SuperAlphas (`Some(true)`: every selection keeps `own`, only your alphas) or non-self
    /// (`Some(false)`: no `own` condition). `None` until you choose; the campaign does not start
    /// before you do.
    pub own: Option<bool>,
    /// Selection templates; empty: new ones are written each wave, never one used before.
    pub selections: Vec<String>,
    pub variables: std::collections::BTreeMap<String, Vec<String>>,
    pub combos: Vec<String>,
    /// A selection must pick at least this many alphas (BRAIN counts them; no simulation spent).
    pub min_components: u32,
    pub selection_limit: u32,
    /// `POSITIVE`, `NON_ZERO` or the like, as BRAIN offers.
    pub selection_handling: String,
}

impl Default for SuperSpec {
    fn default() -> Self {
        Self {
            own: None,
            selections: Vec::new(),
            variables: std::collections::BTreeMap::new(),
            combos: Vec::new(),
            min_components: crate::superalpha::MIN_COMPONENTS,
            selection_limit: 100,
            selection_handling: "POSITIVE".into(),
        }
    }
}

/// A time-boxed theme's limits on every candidate (docs/AUTOMATION.md §7), on top of the
/// campaign's structure mix and data. Candidates that break them are never simulated.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThemeSpec {
    /// The preset it came from (`power-pool`, `single-dataset`, `lean`), for display.
    pub id: String,
    /// At most this many operators, as BRAIN counts them (the compiler's operator count).
    pub max_operators: Option<usize>,
    /// Every data field from one data category.
    pub single_category: bool,
    /// Every data field from one dataset.
    pub single_dataset: bool,
}

/// A theme you can pick for a campaign.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePreset {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub theme: ThemeSpec,
}

/// The theme presets.
pub fn theme_presets() -> Vec<ThemePreset> {
    let t = |id: &str, max_operators: Option<usize>, single_category: bool, single_dataset: bool| ThemeSpec {
        id: id.into(),
        max_operators,
        single_category,
        single_dataset,
    };
    vec![
        ThemePreset {
            id: "power-pool",
            label: "Power Pool",
            description: "At most 8 operators (as BRAIN counts them) and every field from one data category; the structural part of the Power Pool rules.",
            theme: t("power-pool", Some(8), true, false),
        },
        ThemePreset {
            id: "single-dataset",
            label: "One dataset",
            description: "Every field from a single dataset: no cross-dataset alphas.",
            theme: t("single-dataset", None, true, true),
        },
        ThemePreset {
            id: "lean",
            label: "Lean",
            description: "At most 5 operators: short expressions overfit less and are easier to explain.",
            theme: t("lean", Some(5), false, false),
        },
    ]
}

impl ThemeSpec {
    /// The preset with this id.
    pub fn preset(id: &str) -> Option<ThemeSpec> {
        theme_presets()
            .into_iter()
            .find(|p| p.id.eq_ignore_ascii_case(id.trim()))
            .map(|p| p.theme)
    }

    /// True when a compiled candidate keeps within the theme.
    pub fn allows(&self, analysis: &pw_fx::Analysis) -> bool {
        self.max_operators.is_none_or(|m| analysis.operator_count <= m)
            && (!self.single_category || analysis.categories.len() <= 1)
            && (!self.single_dataset || analysis.datasets.len() <= 1)
    }

    /// The theme in a few words, for plans and reports.
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if let Some(m) = self.max_operators {
            parts.push(format!("≤ {m} operators"));
        }
        if self.single_dataset {
            parts.push("one dataset".into());
        } else if self.single_category {
            parts.push("one data category".into());
        }
        let name = theme_presets()
            .into_iter()
            .find(|p| p.id == self.id)
            .map_or(self.id.clone(), |p| p.label.to_string());
        if parts.is_empty() {
            name
        } else {
            format!("{name} ({})", parts.join(", "))
        }
    }
}

/// A pre-registered automated search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CampaignSpec {
    /// Regular alphas from data, or SuperAlphas from your alphas.
    pub kind: CampaignKind,
    /// What a SuperAlpha campaign tries (ignored by regular campaigns).
    pub superalpha: SuperSpec,
    /// What an Operator Ladder runs with (ignored by other campaigns); its fields are `fields`.
    pub ladder: crate::ladder::LadderSpec,
    pub scope: ScopeSpec,
    pub settings: SettingsSpec,
    /// Structure mix; shares are normalised.
    pub structures: Vec<StructureShare>,
    /// Multi-field alphas use at most this many data fields (the research target is two).
    pub max_fields: usize,
    /// Allowed data categories (empty: any).
    pub categories: Vec<String>,
    /// Allowed datasets (empty: any).
    pub datasets: Vec<String>,
    /// Allowed data fields (empty: any field of the allowed datasets).
    pub fields: Vec<String>,
    /// Allowed archetype ids (empty: every enabled one).
    pub archetypes: Vec<String>,
    /// Minimum field coverage in the scope.
    pub min_coverage: f64,
    /// Prefer fields few researchers use.
    pub prefer_uncrowded: bool,
    pub budget: Budget,
    /// Candidates per wave (BRAIN batches up to ten simulations).
    pub wave_size: usize,
    pub gates: Gates,
    pub stop: StopRules,
    pub refine: RefinePolicy,
    /// Other universes and neutralizations to try expressions in.
    pub sweep: SweepSpec,
    /// How candidates are generated without AI (and alongside it).
    pub generator: GeneratorSpec,
    /// Let the AI crew propose and review candidates (deterministic fallbacks otherwise).
    pub use_ai: bool,
    /// Hours (UTC) the campaign may run in; empty = any time.
    pub hours_utc: Vec<u8>,
    /// A theme's limits on every candidate (Power Pool, one dataset, lean); `None`: no theme.
    pub theme: Option<ThemeSpec>,
    /// How candidates get their settings: the campaign's for all, each the Setup Sheet's for its
    /// data, or spread across chosen settings in turn.
    pub settings_plan: crate::allocate::SettingsPlan,
    /// Fields picked by what they are (prefix, words, type, meaning, crowding, coverage), on top
    /// of the categories and datasets.
    #[serde(default)]
    pub field_rules: crate::fieldrules::FieldRules,
}

impl Default for CampaignSpec {
    fn default() -> Self {
        Self {
            kind: CampaignKind::Regular,
            superalpha: SuperSpec::default(),
            ladder: crate::ladder::LadderSpec::default(),
            scope: ScopeSpec::default(),
            settings: SettingsSpec::default(),
            structures: default_structures(),
            max_fields: 2,
            categories: Vec::new(),
            datasets: Vec::new(),
            fields: Vec::new(),
            archetypes: Vec::new(),
            min_coverage: 0.6,
            prefer_uncrowded: true,
            budget: Budget::default(),
            wave_size: 10,
            gates: Gates::default(),
            stop: StopRules::default(),
            refine: RefinePolicy::default(),
            sweep: SweepSpec::default(),
            generator: GeneratorSpec::default(),
            use_ai: true,
            hours_utc: Vec::new(),
            theme: None,
            settings_plan: crate::allocate::SettingsPlan::Same,
            field_rules: crate::fieldrules::FieldRules::default(),
        }
    }
}

/// The default mix: single field, single dataset and cross-dataset alphas.
pub fn default_structures() -> Vec<StructureShare> {
    vec![
        StructureShare {
            structure: Structure::SingleField,
            share: 0.4,
        },
        StructureShare {
            structure: Structure::SingleDataset,
            share: 0.35,
        },
        StructureShare {
            structure: Structure::CrossDataset,
            share: 0.25,
        },
    ]
}

impl CampaignSpec {
    /// The simulation settings this spec implies.
    pub fn simulation_settings(&self) -> Settings {
        let mut s = Settings::usa_default();
        s.instrument_type = self.scope.instrument_type.clone();
        s.region = self.scope.region.clone();
        s.universe = self.scope.universe.clone();
        s.delay = self.scope.delay;
        s.neutralization = self.settings.neutralization.clone();
        s.decay = self.settings.decay;
        s.truncation = self.settings.truncation;
        s.pasteurization = self.settings.pasteurization.clone();
        s.nan_handling = self.settings.nan_handling.clone();
        s.unit_handling = self.settings.unit_handling.clone();
        s.test_period = self.settings.test_period.clone();
        if self.kind == CampaignKind::SuperAlpha {
            s.selection_limit = Some(self.superalpha.selection_limit);
            s.selection_handling = Some(self.superalpha.selection_handling.clone());
        }
        s
    }

    /// Problems that make the spec unusable; empty when it is fine.
    /// Puts a theme on the campaign: a one-dataset theme drops cross-dataset alphas from the mix.
    pub fn set_theme(&mut self, theme: Option<ThemeSpec>) {
        if let Some(t) = &theme
            && t.single_dataset
        {
            self.structures.retain(|s| s.structure != Structure::CrossDataset);
            if self.structures.iter().all(|s| s.share <= 0.0) {
                self.structures = vec![StructureShare {
                    structure: Structure::SingleField,
                    share: 1.0,
                }];
            }
        }
        self.theme = theme;
    }

    /// True when a compiled candidate keeps within the campaign's theme (always, without one).
    pub fn theme_allows(&self, analysis: &pw_fx::Analysis) -> bool {
        self.theme.as_ref().is_none_or(|t| t.allows(analysis))
    }

    pub fn problems(&self) -> Vec<String> {
        let mut p = Vec::new();
        if self.scope.instrument_type.trim().is_empty()
            || self.scope.region.trim().is_empty()
            || self.scope.universe.trim().is_empty()
        {
            p.push("no scope chosen (instrument type, region and universe)".into());
        }
        if self.structures.iter().all(|s| s.share <= 0.0) {
            p.push("the structure mix is empty".into());
        }
        if self.structures.iter().any(|s| s.structure == Structure::Wide) {
            p.push("wide alphas (more than two data categories) are outside the research targets".into());
        }
        if !(1..=2).contains(&self.max_fields) {
            p.push("multi-field alphas use at most two fields".into());
        }
        if self.wave_size == 0 || self.wave_size > 500 {
            p.push("a wave holds between 1 and 500 candidates".into());
        }
        if self.budget.sims == 0 {
            p.push("the simulation budget is zero".into());
        }
        if !(0.0..=1.0).contains(&self.min_coverage) {
            p.push("coverage is a fraction between 0 and 1".into());
        }
        let m = &self.generator.sources;
        if [m.templates, m.grammar, m.mutation].iter().any(|x| *x < 0.0)
            || m.templates + m.grammar + m.mutation <= 0.0
        {
            p.push("the generator's source mix is empty".into());
        }
        if self.generator.max_per_family_per_wave == 0 || self.generator.max_per_family == 0 {
            p.push("family limits must allow at least one candidate".into());
        }
        if self.kind == CampaignKind::Ladder {
            if self.fields.is_empty() {
                p.push("an Operator Ladder starts from one or more fields: choose them".into());
            }
            if self.ladder.top_k == 0 {
                p.push("the ladder must wrap at least one result per rung".into());
            }
            if self.ladder.windows.iter().any(|w| *w == 0 || *w > 512) {
                p.push("ladder windows are between 1 and 512 days".into());
            }
        }
        if self.kind == CampaignKind::SuperAlpha {
            match self.superalpha.own {
                None => p.push(
                    "choose self SuperAlphas (only your alphas: every selection has `own`) or non-self"
                        .into(),
                ),
                Some(false)
                    if self
                        .superalpha
                        .selections
                        .iter()
                        .any(|s| crate::supercampaign::mentions_own(s)) =>
                {
                    p.push("non-self SuperAlphas: a selection uses `own`".into());
                }
                _ => {}
            }
            if self.superalpha.min_components == 0 {
                p.push("a SuperAlpha selection must pick at least one alpha".into());
            }
            if self.superalpha.selection_limit == 0 {
                p.push("the selection limit must be at least one".into());
            }
        }
        p
    }

    pub fn to_value(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    pub fn from_value(v: &serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(v.clone())
    }

    /// Problems with what this account may use, as BRAIN reported it (`OPTIONS /simulations`).
    /// Empty before access is known: nothing is refused on a guess.
    pub fn access_problems(&self, store: &pw_store::Store) -> pw_store::Result<Vec<String>> {
        let mut p = Vec::new();
        if store.may_use(&self.scope.key())? == Some(false) {
            let mut regions: Vec<String> = store
                .access()?
                .into_iter()
                .map(|a| format!("{}·{}", a.region, a.delay))
                .collect();
            regions.dedup();
            p.push(format!(
                "this account may not use {} (it may use {})",
                self.scope.label(),
                regions.join(", ")
            ));
            return Ok(p);
        }
        let allowed =
            store.neutralizations_for(&self.scope.instrument_type, &self.scope.region, self.scope.delay)?;
        if !allowed.is_empty()
            && !allowed
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&self.settings.neutralization))
        {
            p.push(format!(
                "neutralization {} is not offered in {} (choose one of {})",
                self.settings.neutralization,
                self.scope.label(),
                allowed.join(", ")
            ));
        }
        Ok(p)
    }

    /// Fills what access settles: an unset instrument type (from the region's access row) and a
    /// neutralization the region does not offer (the nearest offered one in BRAIN's own order).
    pub fn fit_to_access(&mut self, store: &pw_store::Store) -> pw_store::Result<()> {
        let access = store.access()?;
        if self.scope.instrument_type.trim().is_empty() {
            if let Some(a) = access
                .iter()
                .find(|a| a.region.eq_ignore_ascii_case(&self.scope.region) && a.delay == self.scope.delay)
                .or_else(|| {
                    access
                        .iter()
                        .find(|a| a.region.eq_ignore_ascii_case(&self.scope.region))
                })
            {
                self.scope.instrument_type = a.instrument_type.clone();
            } else if let Some(s) = store
                .catalog_scopes()?
                .into_iter()
                .find(|s| s.region.eq_ignore_ascii_case(&self.scope.region))
            {
                self.scope.instrument_type = s.instrument_type;
            }
        }
        let allowed =
            store.neutralizations_for(&self.scope.instrument_type, &self.scope.region, self.scope.delay)?;
        if !allowed.is_empty()
            && !allowed
                .iter()
                .any(|n| n.eq_ignore_ascii_case(&self.settings.neutralization))
        {
            // BRAIN lists choices from none to finest; the middle of the offered list is a
            // moderate default when the planned one is not available.
            let offered: Vec<&String> = allowed
                .iter()
                .filter(|n| !n.eq_ignore_ascii_case("NONE"))
                .collect();
            let pick = if offered.is_empty() {
                allowed.first()
            } else {
                Some(offered[(offered.len() - 1) / 2])
            };
            if let Some(n) = pick {
                self.settings.neutralization = n.clone();
            }
        }
        Ok(())
    }
}

/// One campaign in a mission plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedCampaign {
    pub name: String,
    pub objective: String,
    pub why: String,
    pub spec: CampaignSpec,
}

/// What the Strategist (or the recommender) proposes. You can edit it before pressing Start.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MissionPlan {
    pub title: String,
    pub summary: String,
    pub rationale: Vec<String>,
    pub campaigns: Vec<PlannedCampaign>,
    pub estimated_sims: u64,
    pub estimated_hours: f64,
    pub warnings: Vec<String>,
    /// The research hypothesis its campaigns are filed under (their trials count against it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hypothesis_id: Option<String>,
}

impl MissionPlan {
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    pub fn from_value(v: &serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(v.clone())
    }

    /// Recomputes the totals from the campaigns.
    pub fn retotal(&mut self) {
        self.estimated_sims = self.campaigns.iter().map(|c| c.spec.budget.sims).sum();
        // Pacing: about 4 simulations a minute once batches flow, never above the daily caps.
        self.estimated_hours = self
            .campaigns
            .iter()
            .map(|c| {
                let per_day = c.spec.budget.sims_per_day.max(1) as f64;
                (c.spec.budget.sims as f64 / per_day * 24.0).min(c.spec.budget.wall_hours)
            })
            .fold(0.0, f64::max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_bounds_candidates_and_a_one_dataset_theme_drops_cross_dataset_alphas() {
        let check = |e: &str| {
            pw_fx::check(e, &pw_fx::NoCatalog, &pw_fx::CheckOptions::default())
                .analysis
                .unwrap()
        };
        let lean = ThemeSpec::preset("LEAN").unwrap();
        assert!(lean.allows(&check("rank(ts_mean(close, 21))")));
        assert!(!lean.allows(&check(
            "rank(ts_mean(close, 21)) - rank(ts_delta(volume, 5)) * ts_std_dev(returns, 63)"
        )));
        assert!(ThemeSpec::preset("nope").is_none());
        let mut spec = CampaignSpec::default();
        assert!(spec.theme_allows(&check(
            "rank(ts_mean(close, 21)) - rank(ts_delta(volume, 5)) * ts_std_dev(returns, 63)"
        )));
        spec.set_theme(ThemeSpec::preset("single-dataset"));
        assert!(
            spec.structures
                .iter()
                .all(|s| s.structure != Structure::CrossDataset)
        );
        assert!(spec.theme.as_ref().is_some_and(|t| t.single_dataset));
        assert_eq!(
            ThemeSpec::preset("power-pool").unwrap().label(),
            "Power Pool (≤ 8 operators, one data category)"
        );
        let back: CampaignSpec = serde_json::from_value(serde_json::to_value(&spec).unwrap()).unwrap();
        assert_eq!(back.theme, spec.theme);
    }

    #[test]
    fn specs_round_trip_and_validate() {
        assert_eq!(CampaignSpec::default().problems().len(), 1, "no scope is assumed");
        let spec = CampaignSpec {
            scope: ScopeSpec {
                instrument_type: "EQUITY".into(),
                region: "EUR".into(),
                delay: 1,
                universe: "TOP2500".into(),
            },
            ..CampaignSpec::default()
        };
        assert!(spec.problems().is_empty());
        let back = CampaignSpec::from_value(&spec.to_value()).unwrap();
        assert_eq!(back, spec);
        // Missing fields take defaults, so plans written by an AI stay usable.
        let partial: CampaignSpec =
            serde_json::from_str(r#"{"scope": {"region": "EUR", "universe": "TOP2500"}}"#).unwrap();
        assert_eq!((partial.scope.region.as_str(), partial.max_fields), ("EUR", 2));
        let bad = CampaignSpec {
            max_fields: 3,
            structures: vec![StructureShare {
                structure: Structure::Wide,
                share: 1.0,
            }],
            ..spec.clone()
        };
        assert_eq!(bad.problems().len(), 2);
        let settings = partial.simulation_settings();
        assert_eq!(
            (settings.region.as_str(), settings.universe.as_str()),
            ("EUR", "TOP2500")
        );
    }
}
