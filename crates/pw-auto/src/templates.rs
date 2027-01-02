//! The Template Studio: templates (archetypes) you fill with data and run, from the Workbench or as
//! a campaign, and a library that keeps growing.
//!
//! - **Library.** Built-in templates, yours, and templates Pitwall *learned*: a grammar or mutation
//!   candidate that passes the local gates is turned back into a template (its fields, windows and
//!   groups become slots), so a structure that worked once can be tried on other data. Every
//!   template carries its record: candidates in campaigns and your Workbench runs together, per
//!   data category.
//! - **Fill.** You choose the values of each slot (fields, windows, groups) and Pitwall makes the
//!   combinations, or Pitwall chooses the fields by a data strategy (value score, least crowded,
//!   coverage…) exactly as a campaign would. Every instance is checked like a Workbench simulation:
//!   it compiles, it repeats earlier work or not, its family's trial count.
//! - **Run.** Simulate chosen instances now (each counts for the template), or start a campaign
//!   restricted to chosen templates, which learns which fit which data as it goes.
//! - **Templatize.** Any expression becomes a template: fields → `{f1}`/`{f2}`, windows → `{w}`/`{w2}`,
//!   groups → `{g}`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use pw_brain::{Settings, SimulationKind};
use pw_fx::ast::{Expr, ExprKind, StmtKind};
use pw_fx::{Catalog, FieldKind, Span};
use pw_store::Store;
use pw_store::campaigns::Stage;
use pw_store::catalog::PoolField;
use pw_store::knowledge::{Archetype, TemplateStats};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::archetypes::{CANONICAL_WINDOWS, GROUPS, render, windows_of};
use crate::generator::{self, History};
use crate::race::{self, ManualRequest, Preflight, Queued};
use crate::spec::{
    Budget, CampaignSpec, DataStrategy, MissionPlan, PlannedCampaign, ScopeSpec, SettingsSpec, SourceMix,
    StructureShare,
};

#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    #[error(transparent)]
    Store(#[from] pw_store::StoreError),
    #[error(transparent)]
    Race(#[from] race::RaceError),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, TemplateError>;

fn invalid(msg: impl Into<String>) -> TemplateError {
    TemplateError::Invalid(msg.into())
}

/// Most instances one fill makes.
pub const MAX_INSTANCES: usize = 10_000;
/// A template's hit rate is shrunk toward the library's with the weight of this many tries.
const PRIOR_WEIGHT: f64 = 10.0;
/// The library's rate until it has twenty tries of its own: about one in ten passing is typical.
const PRIOR_RATE: f64 = 0.1;

/// One placeholder of a template.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub name: String,
    /// `field`, `window` or `group`.
    pub kind: String,
    /// Windows or groups the template suggests (fields come from the catalog).
    pub choices: Vec<String>,
}

/// A template with its slots, its record and how promising it looks.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateView {
    pub template: Archetype,
    pub slots: Vec<Slot>,
    pub stats: TemplateStats,
    /// Its hit rate, shrunk toward the whole library's (worth ten tries): a template never tried
    /// scores the library's rate, one with a long record its own.
    pub promise: f64,
}

/// The `{slot}` names in a template, in order of first appearance.
pub fn slot_names(template: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start + 1..].find('}') else {
            break;
        };
        let name = &rest[start + 1..start + 1 + len];
        if !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !out.iter().any(|n| n == name)
        {
            out.push(name.to_string());
        }
        rest = &rest[start + 1 + len..];
    }
    out
}

fn slot_kind(name: &str) -> &'static str {
    if name.starts_with('w') {
        "window"
    } else if name.starts_with('g') {
        "group"
    } else {
        "field"
    }
}

/// A template's slots with their suggested choices.
pub fn slots_of(a: &Archetype) -> Vec<Slot> {
    slot_names(&a.template)
        .into_iter()
        .map(|name| {
            let kind = slot_kind(&name);
            let choices = match kind {
                "window" => {
                    let grid = a
                        .slots
                        .get(&name)
                        .and_then(|s| s.get("grid"))
                        .and_then(Value::as_array)
                        .map(|g| {
                            g.iter()
                                .filter_map(Value::as_u64)
                                .map(|w| w.to_string())
                                .collect::<Vec<_>>()
                        })
                        .filter(|g| !g.is_empty());
                    grid.unwrap_or_else(|| windows_of(a).iter().map(u32::to_string).collect())
                }
                "group" => a
                    .slots
                    .get(&name)
                    .and_then(|s| s.get("choices"))
                    .and_then(Value::as_array)
                    .map(|g| {
                        g.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .filter(|g| !g.is_empty())
                    .unwrap_or_else(|| GROUPS.iter().map(|g| g.to_string()).collect()),
                _ => Vec::new(),
            };
            Slot {
                name,
                kind: kind.into(),
                choices,
            }
        })
        .collect()
}

/// Every template that is not deleted, with its record, most promising first within each origin.
pub fn library(store: &Store) -> Result<Vec<TemplateView>> {
    crate::archetypes::retire_builtins(store)?;
    let stats: HashMap<String, TemplateStats> = store
        .template_stats()?
        .into_iter()
        .map(|s| (s.archetype_id.clone(), s))
        .collect();
    let (hits, tries) = stats
        .values()
        .fold((0i64, 0i64), |(h, t), s| (h + s.hits, t + s.tries));
    let base = if tries >= 20 {
        (hits as f64 / tries as f64).clamp(0.01, 0.9)
    } else {
        PRIOR_RATE
    };
    let mut out: Vec<TemplateView> = store
        .archetypes()?
        .into_iter()
        .map(|a| {
            let s = stats.get(&a.id).cloned().unwrap_or_else(|| TemplateStats {
                archetype_id: a.id.clone(),
                ..TemplateStats::default()
            });
            let promise = (s.hits as f64 + PRIOR_WEIGHT * base) / (s.tries as f64 + PRIOR_WEIGHT);
            TemplateView {
                slots: slots_of(&a),
                template: a,
                stats: s,
                promise,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.promise
            .total_cmp(&a.promise)
            .then(b.stats.tries.cmp(&a.stats.tries))
            .then(a.template.name.cmp(&b.template.name))
    });
    Ok(out)
}

// ── Templatize ───────────────────────────────────────────────────────────────────────────────────

/// An expression turned into a template.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Templatized {
    pub template: String,
    /// `singleField`, `singleDataset` or `crossDataset`.
    pub structure: String,
    /// What each slot held in the expression (rendering them gives the expression back).
    pub bindings: BTreeMap<String, String>,
    /// The slots' descriptions, as stored with the template.
    pub slots: Value,
    pub categories: Vec<String>,
}

/// The canonical windows around `w`: its nearest grid value and the neighbours on each side.
fn window_grid(w: u32) -> Vec<u32> {
    let i = CANONICAL_WINDOWS
        .iter()
        .enumerate()
        .min_by_key(|(_, c)| c.abs_diff(w))
        .map_or(2, |(i, _)| i);
    let lo = i.saturating_sub(1);
    let hi = (i + 1).min(CANONICAL_WINDOWS.len() - 1);
    CANONICAL_WINDOWS[lo..=hi].to_vec()
}

fn visit<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    out.push(e);
    match &e.kind {
        ExprKind::Unary { expr, .. } => visit(expr, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            visit(lhs, out);
            visit(rhs, out);
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            visit(cond, out);
            visit(then, out);
            visit(otherwise, out);
        }
        ExprKind::Call { args, .. } => {
            for a in args {
                visit(&a.value, out);
            }
        }
        ExprKind::Member { object, .. } => visit(object, out),
        _ => {}
    }
}

/// Turns an expression into a template: each data field becomes `{f1}` or `{f2}`, each grouping
/// `{g}`, and the windows of time-series operators `{w}` and `{w2}`. At most two data fields: a
/// template is an idea, not a whole alpha.
pub fn templatize(source: &str, catalog: &dyn Catalog) -> Result<Templatized> {
    let report = pw_fx::check(source, catalog, &pw_fx::CheckOptions::default());
    let analysis = report
        .analysis
        .as_ref()
        .filter(|_| report.is_simulatable())
        .ok_or_else(|| invalid("the expression does not compile; fix it before saving it as a template"))?;
    let program = pw_fx::parse(source).program;
    let kinds: HashMap<&str, &pw_fx::analysis::FieldUse> =
        analysis.fields.iter().map(|f| (f.name.as_str(), f)).collect();

    let mut exprs: Vec<&Expr> = Vec::new();
    for stmt in &program.stmts {
        match &stmt.kind {
            StmtKind::Assign { value, .. } => visit(value, &mut exprs),
            StmtKind::Expr(e) => visit(e, &mut exprs),
            StmtKind::Error => {}
        }
    }
    exprs.sort_by_key(|e| e.span.start);

    let mut slot_of: BTreeMap<String, String> = BTreeMap::new();
    let mut bindings: BTreeMap<String, String> = BTreeMap::new();
    let mut data_fields: Vec<&pw_fx::analysis::FieldUse> = Vec::new();
    let (mut n_fields, mut n_groups) = (0, 0);
    let mut windows: Vec<(String, String)> = Vec::new(); // (raw, slot)
    let mut edits: Vec<(Span, String)> = Vec::new();
    for e in &exprs {
        match &e.kind {
            ExprKind::Ident(name) => {
                let Some(f) = kinds.get(name.as_str()) else {
                    continue;
                };
                let slot = match slot_of.get(name) {
                    Some(s) => s.clone(),
                    None => {
                        let s = if f.kind == FieldKind::Group {
                            n_groups += 1;
                            if n_groups == 1 {
                                "g".to_string()
                            } else {
                                format!("g{n_groups}")
                            }
                        } else {
                            n_fields += 1;
                            data_fields.push(f);
                            format!("f{n_fields}")
                        };
                        slot_of.insert(name.clone(), s.clone());
                        bindings.insert(s.clone(), name.clone());
                        s
                    }
                };
                edits.push((e.span, format!("{{{slot}}}")));
            }
            ExprKind::Call { callee, args } if callee.name.starts_with("ts_") => {
                for a in args.iter().skip(1).filter(|a| a.name.is_none()) {
                    let ExprKind::Number { value, raw } = &a.value.kind else {
                        continue;
                    };
                    if value.fract() != 0.0 || *value < 2.0 {
                        continue;
                    }
                    let slot = match windows.iter().find(|(r, _)| r == raw) {
                        Some((_, s)) => s.clone(),
                        None if windows.len() < 2 => {
                            let s = if windows.is_empty() {
                                "w".to_string()
                            } else {
                                "w2".to_string()
                            };
                            windows.push((raw.clone(), s.clone()));
                            bindings.insert(s.clone(), raw.clone());
                            s
                        }
                        None => continue,
                    };
                    edits.push((a.value.span, format!("{{{slot}}}")));
                }
            }
            _ => {}
        }
    }
    if n_fields == 0 {
        return Err(invalid("a template needs at least one data field to fill"));
    }
    if n_fields > 2 {
        return Err(invalid(format!(
            "a template takes at most two data fields; this expression uses {n_fields}"
        )));
    }
    edits.sort_by_key(|(s, _)| std::cmp::Reverse(s.start));
    let mut template = source.to_string();
    for (span, text) in edits {
        template.replace_range(span.start..span.end, &text);
    }
    let structure = match data_fields.as_slice() {
        [_] => "singleField",
        [a, b] => match (&a.dataset, &b.dataset) {
            (Some(x), Some(y)) if x != y => "crossDataset",
            _ => "singleDataset",
        },
        _ => "singleDataset",
    };
    let mut slots = serde_json::Map::new();
    for s in slot_names(&template) {
        let v = match slot_kind(&s) {
            "window" => {
                let w: u32 = bindings.get(&s).and_then(|r| r.parse().ok()).unwrap_or(21);
                json!({"type": "window", "grid": window_grid(w)})
            }
            "group" => json!({"type": "group", "choices": GROUPS}),
            _ => json!({"type": "field", "kinds": ["MATRIX"]}),
        };
        slots.insert(s, v);
    }
    Ok(Templatized {
        template: template.trim().to_string(),
        structure: structure.into(),
        bindings,
        slots: Value::Object(slots),
        categories: analysis.categories.clone(),
    })
}

/// A template to save (a new one, or a new version of yours).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TemplateDraft {
    /// Set to save a new version of an existing template.
    pub id: Option<String>,
    pub name: String,
    pub template: String,
    pub rationale: String,
    /// Worked out from the slots when left out.
    pub structure: Option<String>,
    pub categories: Vec<String>,
    /// `fast`, `medium` or `slow`.
    pub horizon: Option<String>,
    /// Windows `{w}` may take; the canonical grid when empty.
    pub windows: Vec<u32>,
}

fn slug(name: &str) -> String {
    let s: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    s.chars().take(40).collect()
}

/// Checks a template: its slots are known, it takes one or two fields, and it compiles once filled.
fn check_template(template: &str) -> Result<usize> {
    let names = slot_names(template);
    let fields = names.iter().filter(|n| slot_kind(n) == "field").count();
    if fields == 0 {
        return Err(invalid("a template needs a data field slot, {f1}"));
    }
    if fields > 2 {
        return Err(invalid("a template takes at most two data fields, {f1} and {f2}"));
    }
    if let Some(bad) = names
        .iter()
        .find(|n| !matches!(n.as_str(), "f1" | "f2" | "w" | "w2" | "g" | "g2"))
    {
        return Err(invalid(format!(
            "unknown slot {{{bad}}}: use {{f1}}, {{f2}}, {{w}}, {{w2}}, {{g}} or {{g2}}"
        )));
    }
    let sample: BTreeMap<String, String> = [
        ("f1", "close"),
        ("f2", "volume"),
        ("w", "21"),
        ("w2", "63"),
        ("g", "industry"),
        ("g2", "sector"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    if pw_fx::canonical(&render(template, &sample)).is_none() {
        return Err(invalid("the template does not compile once its slots are filled"));
    }
    Ok(fields)
}

/// What a draft template amounts to before it is saved: an example instance and anything that would
/// stop it from being saved.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateCheck {
    pub problems: Vec<String>,
    /// The template with sample values in its slots (close, volume, 21, 63, industry, sector).
    pub example: String,
    /// Data field slots it has (`{f1}`, `{f2}`).
    pub fields: usize,
    pub structure: String,
}

fn structure_of(draft: &TemplateDraft, fields: usize) -> Result<String> {
    let structure = match draft.structure.as_deref() {
        Some(s @ ("singleField" | "singleDataset" | "crossDataset")) => s.to_string(),
        Some(other) => return Err(invalid(format!("unknown structure {other}"))),
        None if fields == 1 => "singleField".into(),
        None => "singleDataset".into(),
    };
    if (structure == "singleField") != (fields == 1) {
        return Err(invalid(if structure == "singleField" {
            format!("a one-field template uses {{f1}} only; this one has {fields} field slots")
        } else {
            format!(
                "a {} template uses two fields, {{f1}} and {{f2}}; this one has {fields}",
                if structure == "singleDataset" {
                    "one-dataset"
                } else {
                    "two-dataset"
                }
            )
        }));
    }
    Ok(structure)
}

/// Checks a draft without saving it.
pub fn check_draft(draft: &TemplateDraft) -> TemplateCheck {
    let template = draft.template.trim();
    let sample: BTreeMap<String, String> = [
        ("f1", "close"),
        ("f2", "volume"),
        ("w", "21"),
        ("w2", "63"),
        ("g", "industry"),
        ("g2", "sector"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let fields = slot_names(template)
        .iter()
        .filter(|n| slot_kind(n) == "field")
        .count();
    let mut problems = Vec::new();
    if let Err(e) = check_template(template) {
        problems.push(e.to_string());
    }
    let structure = match structure_of(draft, fields) {
        Ok(s) => s,
        Err(e) => {
            if fields > 0 && fields <= 2 {
                problems.push(e.to_string());
            }
            draft.structure.clone().unwrap_or_default()
        }
    };
    if draft.name.trim().is_empty() {
        problems.push("give the template a name".into());
    }
    TemplateCheck {
        problems,
        example: render(template, &sample),
        fields,
        structure,
    }
}

/// Saves a template as yours (or as a learned one, from the library learner).
pub fn save(store: &Store, draft: &TemplateDraft) -> Result<Archetype> {
    save_as(store, draft, "yours", None)
}

fn save_as(
    store: &Store,
    draft: &TemplateDraft,
    origin: &str,
    learned_from: Option<&str>,
) -> Result<Archetype> {
    let template = draft.template.trim();
    let fields = check_template(template)?;
    if draft.name.trim().is_empty() {
        return Err(invalid("give the template a name"));
    }
    let structure = structure_of(draft, fields)?;
    let rationale = if draft.rationale.trim().is_empty() {
        "Your template; say why it should work so the crew and your future self know.".to_string()
    } else {
        draft.rationale.trim().to_string()
    };
    let mut slots = serde_json::Map::new();
    for s in slot_names(template) {
        let v = match slot_kind(&s) {
            "window" => {
                let grid: Vec<u32> = if draft.windows.is_empty() {
                    CANONICAL_WINDOWS.to_vec()
                } else {
                    draft.windows.clone()
                };
                json!({"type": "window", "grid": grid})
            }
            "group" => json!({"type": "group", "choices": GROUPS}),
            _ => json!({"type": "field", "kinds": ["MATRIX"]}),
        };
        slots.insert(s, v);
    }
    let id = match &draft.id {
        Some(id) => {
            let existing = store.archetype(id, None)?;
            if existing.builtin {
                return Err(invalid(
                    "a built-in template cannot be changed; save a copy under a new name",
                ));
            }
            id.clone()
        }
        None => {
            let base = format!(
                "{}-{}",
                if origin == "learned" { "learned" } else { "you" },
                slug(&draft.name)
            );
            let mut id = base.clone();
            let mut n = 2;
            while store.archetype(&id, None).is_ok() {
                id = format!("{base}-{n}");
                n += 1;
            }
            id
        }
    };
    let a = Archetype {
        id: id.clone(),
        version: 0,
        name: draft.name.trim().to_string(),
        template: template.to_string(),
        slots: Value::Object(slots),
        rationale,
        expected_sign: Some(1),
        horizon: draft
            .horizon
            .clone()
            .filter(|h| matches!(h.as_str(), "fast" | "medium" | "slow")),
        structure,
        categories: draft.categories.clone(),
        builtin: false,
        enabled: true,
        deleted_at: None,
        created_at: 0,
        origin: origin.into(),
        learned_from: learned_from.map(str::to_string),
    };
    store.save_archetype(&a)?;
    Ok(store.archetype(&id, None)?)
}

// ── Fill ─────────────────────────────────────────────────────────────────────────────────────────

/// How to fill a template's slots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "mode")]
pub enum Fill {
    /// Your values per slot; every combination is made (spread evenly when there are more than
    /// asked for). Window and group slots left empty take the template's suggestions.
    Manual {
        #[serde(default)]
        values: BTreeMap<String, Vec<String>>,
    },
    /// Pitwall chooses the fields by a data strategy, as a campaign would.
    Auto {
        #[serde(default)]
        strategy: DataStrategy,
        #[serde(default)]
        categories: Vec<String>,
        #[serde(default)]
        datasets: Vec<String>,
        /// Only these fields (empty: any of the datasets').
        #[serde(default)]
        fields: Vec<String>,
        /// Also the datasets' own group fields for a group slot (not only the common ones).
        #[serde(default)]
        dataset_groups: bool,
        /// Fields picked by what they are (prefix, words, type, meaning, crowding, coverage).
        #[serde(default)]
        rules: Box<crate::fieldrules::FieldRules>,
        #[serde(default, rename = "slotData")]
        slot_data: BTreeMap<String, SlotData>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SlotData {
    pub kinds: Vec<String>,
    pub categories: Vec<String>,
    pub datasets: Vec<String>,
    pub fields: Vec<String>,
    pub rules: crate::fieldrules::FieldRules,
}

impl SlotData {
    fn allows(&self, field: &PoolField) -> bool {
        let matches = |choices: &[String], value: Option<&str>| {
            choices.is_empty() || value.is_some_and(|v| choices.iter().any(|x| x.eq_ignore_ascii_case(v)))
        };
        matches(&self.categories, field.category.as_deref())
            && matches(&self.datasets, field.dataset_id.as_deref())
            && matches(&self.fields, Some(&field.id))
            && matches(&self.kinds, Some(&field.kind))
            && self.rules.allows(field)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FillRequest {
    pub template_id: String,
    /// The simulation settings (their scope says where the data comes from).
    pub settings: Settings,
    pub fill: Fill,
    #[serde(default = "default_count")]
    pub count: usize,
    #[serde(default)]
    pub seed: Option<i64>,
}

fn default_count() -> usize {
    10
}

/// One filled template, checked like a Workbench simulation.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub expression: String,
    pub bindings: BTreeMap<String, String>,
    pub fields: Vec<String>,
    /// The first field's data category.
    pub category: Option<String>,
    pub preflight: Preflight,
}

/// The slot values that render `template` into `expression`, if it is one of its instances.
pub fn bindings_of(template: &str, expression: &str) -> Option<BTreeMap<String, String>> {
    // Split the template into literal text and slots, then match greedily from the left.
    let mut parts: Vec<(bool, String)> = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let end = rest[start..].find('}')? + start;
        parts.push((false, rest[..start].to_string()));
        parts.push((true, rest[start + 1..end].to_string()));
        rest = &rest[end + 1..];
    }
    parts.push((false, rest.to_string()));
    let mut out = BTreeMap::new();
    let mut pos = 0;
    let mut i = 0;
    while i < parts.len() {
        let (is_slot, text) = &parts[i];
        if !is_slot {
            if !expression[pos..].starts_with(text.as_str()) {
                return None;
            }
            pos += text.len();
            i += 1;
            continue;
        }
        // The slot's value runs up to the next literal (balanced parentheses).
        let next = parts.get(i + 1).map(|(_, t)| t.as_str()).unwrap_or("");
        let mut depth = 0i32;
        let mut end = None;
        for (j, c) in expression[pos..].char_indices() {
            if depth == 0 && !next.is_empty() && expression[pos + j..].starts_with(next) && j > 0 {
                end = Some(pos + j);
                break;
            }
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
        }
        let end = if next.is_empty() { expression.len() } else { end? };
        let value = expression[pos..end].to_string();
        if let Some(prev) = out.get(text)
            && prev != &value
        {
            return None;
        }
        out.insert(text.clone(), value);
        pos = end;
        i += 1;
    }
    (pos == expression.len()).then_some(out)
}

fn scope_of(settings: &Settings) -> ScopeSpec {
    ScopeSpec {
        instrument_type: settings.instrument_type.clone(),
        region: settings.region.clone(),
        delay: settings.delay,
        universe: settings.universe.clone(),
    }
}

/// Slot values as they go into the expression: a VECTOR field gets a `vec_` reducer.
fn operands(
    bindings: &BTreeMap<String, String>,
    kinds: &HashMap<String, String>,
    vocab: &crate::grammar::Vocabulary,
) -> BTreeMap<String, String> {
    // The account's own reducer; with none, the field stays bare and the compiler refuses it.
    let reducer = generator::account_reducer(vocab);
    bindings
        .iter()
        .map(|(k, v)| {
            let wrapped = kinds
                .get(v)
                .filter(|kind| kind.eq_ignore_ascii_case("VECTOR"))
                .and_then(|_| reducer.map(|r| format!("{r}({v})")));
            (k.clone(), wrapped.unwrap_or_else(|| v.clone()))
        })
        .collect()
}

/// Fills a template's slots straight from `fields` (any of them will do), keeping the template's
/// dataset relation where the data allows it, and only instances that compile.
#[allow(clippy::too_many_arguments)]
fn fill_any(
    template: &Archetype,
    slots: &[Slot],
    fields: &[&PoolField],
    slot_data: &BTreeMap<String, SlotData>,
    groups: &[String],
    vocab: &crate::grammar::Vocabulary,
    want: usize,
    seen: &mut BTreeSet<String>,
    catalog: &dyn Catalog,
    rng: &mut crate::rng::Rng,
) -> Vec<(String, BTreeMap<String, String>)> {
    let structure = generator::structure_of(&template.structure);
    let mut out = Vec::new();
    for _ in 0..want * 25 {
        if out.len() >= want {
            break;
        }
        let mut bindings = BTreeMap::new();
        let mut rendered = BTreeMap::new();
        let mut used: Vec<&PoolField> = Vec::new();
        let mut complete = true;
        for s in slots {
            let value = match s.kind.as_str() {
                "field" => {
                    let free: Vec<&PoolField> = fields
                        .iter()
                        .copied()
                        .filter(|f| slot_data.get(&s.name).is_none_or(|choice| choice.allows(f)))
                        .filter(|f| !used.iter().any(|u| u.id == f.id))
                        .collect();
                    let related: Vec<&PoolField> = match (structure, used.first()) {
                        (Some(pw_fx::Structure::SingleDataset), Some(first)) => free
                            .iter()
                            .copied()
                            .filter(|f| f.dataset_id == first.dataset_id)
                            .collect(),
                        (Some(pw_fx::Structure::CrossDataset), Some(first)) => free
                            .iter()
                            .copied()
                            .filter(|f| f.dataset_id != first.dataset_id)
                            .collect(),
                        _ => Vec::new(),
                    };
                    let from = if related.is_empty() { &free } else { &related };
                    if from.is_empty() {
                        complete = false;
                        break;
                    }
                    let f = from[rng.below(from.len())];
                    used.push(f);
                    rendered.insert(s.name.clone(), generator::leaf(f, vocab, rng));
                    f.id.clone()
                }
                kind => {
                    let choices = if kind == "group" && !groups.is_empty() {
                        groups
                    } else {
                        &s.choices
                    };
                    if choices.is_empty() {
                        complete = false;
                        break;
                    }
                    let v = choices[rng.below(choices.len())].clone();
                    rendered.insert(s.name.clone(), v.clone());
                    v
                }
            };
            bindings.insert(s.name.clone(), value);
        }
        if !complete {
            continue;
        }
        let e = render(&template.template, &rendered);
        let e = pw_fx::complete_keywords(&e, catalog).unwrap_or(e);
        if !seen.insert(e.clone()) {
            continue;
        }
        if pw_fx::check(&e, catalog, &pw_fx::CheckOptions::default()).fit_to_draft() {
            out.push((e, bindings));
        }
    }
    out
}

/// Fills a template and checks every instance.
pub fn fill(store: &Store, catalog: &dyn Catalog, req: &FillRequest) -> Result<Vec<Instance>> {
    let template = store.archetype(&req.template_id, None)?;
    let count = req.count.clamp(1, MAX_INSTANCES);
    let scope = scope_of(&req.settings);
    let with_record = matches!(&req.fill, Fill::Auto { strategy: DataStrategy::Untapped, .. });
    let pool = generator::load_pool_for(store, &scope, with_record)?;
    let category_of: HashMap<String, Option<String>> = pool
        .fields
        .iter()
        .map(|f| (f.id.clone(), f.category.clone()))
        .collect();
    let slots = slots_of(&template);
    let vocab = crate::grammar::Vocabulary::from_catalog(&pool.catalog, &[]);
    let kinds: HashMap<String, String> = pool
        .fields
        .iter()
        .map(|f| (f.id.clone(), f.kind.clone()))
        .collect();

    let drafts: Vec<(String, BTreeMap<String, String>)> = match &req.fill {
        Fill::Manual { values } => {
            let mut axes: Vec<(String, Vec<String>)> = Vec::new();
            for s in &slots {
                let chosen: Vec<String> = values
                    .get(&s.name)
                    .map(|v| {
                        v.iter()
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                let vals = if !chosen.is_empty() {
                    chosen
                } else if s.kind == "field" {
                    return Err(invalid(format!("choose at least one field for {{{}}}", s.name)));
                } else if s.kind == "group" && !pool.groups.is_empty() {
                    // Common groups; the datasets' own ones only when you pick them.
                    generator::groups_for(&CampaignSpec::default(), &pool)
                } else {
                    s.choices.clone()
                };
                axes.push((s.name.clone(), vals));
            }
            let total = axes.iter().fold(1_usize, |total, (_, values)| total.saturating_mul(values.len()));
            let take = total.min(count);
            let mut seen = BTreeSet::new();
            let mut out = Vec::new();
            for k in 0..take {
                // Spread the picks over every combination.
                let mut index = if take == total { k } else { (k as u128 * total as u128 / take as u128) as usize };
                let mut bindings = BTreeMap::new();
                for (name, vals) in &axes {
                    bindings.insert(name.clone(), vals[index % vals.len()].clone());
                    index /= vals.len();
                }
                // Two field slots never take the same field.
                if let (Some(a), Some(b)) = (bindings.get("f1"), bindings.get("f2"))
                    && a == b
                {
                    continue;
                }
                let e = render(&template.template, &operands(&bindings, &kinds, &vocab));
                if seen.insert(e.clone()) {
                    out.push((e, bindings));
                }
            }
            out
        }
        Fill::Auto {
            strategy,
            categories,
            datasets,
            fields,
            dataset_groups,
            rules,
            slot_data,
        } => {
            if pool.fields.is_empty() {
                return Err(invalid(format!(
                    "no data fields stored for {}; sync its catalog with fields on the Data screen",
                    scope.label()
                )));
            }
            let structure = generator::structure_of(&template.structure)
                .ok_or_else(|| invalid(format!("unknown structure {}", template.structure)))?;
            let mut spec = CampaignSpec {
                scope: scope.clone(),
                structures: vec![StructureShare {
                    structure,
                    share: 1.0,
                }],
                categories: categories.clone(),
                datasets: datasets.clone(),
                fields: fields.clone(),
                archetypes: vec![template.id.clone()],
                wave_size: count,
                use_ai: false,
                ..CampaignSpec::default()
            };
            spec.generator.dataset_groups = *dataset_groups;
            spec.field_rules = (**rules).clone();
            spec.generator.sources = SourceMix {
                templates: 1.0,
                grammar: 0.0,
                mutation: 0.0,
            };
            spec.generator.data = *strategy;
            spec.generator.max_per_family_per_wave = count;
            spec.generator.max_per_family = count * 10;
            let mut wave_pool = pool.clone();
            for a in wave_pool.archetypes.iter_mut().filter(|a| a.id == template.id) {
                a.enabled = true;
                // The data you pick wins over the template's own preference.
                if !categories.is_empty() || !datasets.is_empty() {
                    a.categories.clear();
                }
            }
            let seed = req.seed.unwrap_or_else(|| pw_store::now_ms() % 1_000_000);
            let mut drafts: Vec<(String, BTreeMap<String, String>)> = if slot_data.is_empty() {
                generator::wave(
                    &spec,
                    &wave_pool,
                    &History::default(),
                    seed,
                    0,
                    &HashMap::new(),
                    &mut |_| false,
                )
                .into_iter()
                .map(|p| {
                    let b = bindings_of(&template.template, &p.expression).unwrap_or_default();
                    (p.expression, b)
                })
                .collect()
            } else {
                Vec::new()
            };
            // The template's structure may ask for what the data cannot give (two datasets when
            // you chose one, say): the rest come from the fields you chose, exactly as a campaign
            // reads your choice (categories, datasets, single fields, rules; any letter case).
            if drafts.len() < count {
                let eligible = generator::usable_fields(&spec, &pool.fields, &vocab);
                if eligible.is_empty() {
                    return Err(invalid(format!(
                        "none of the data you chose has fields Pitwall can use in {}: choose other datasets or fields, or fetch this scope's fields on the Data screen",
                        scope.label()
                    )));
                }
                let mut seen: BTreeSet<String> = drafts.iter().map(|(e, _)| e.clone()).collect();
                let mut rng = crate::rng::Rng::for_wave(seed, 1, "template-fill");
                let more = fill_any(
                    &template,
                    &slots,
                    &eligible,
                    slot_data,
                    &pool.groups,
                    &vocab,
                    count - drafts.len(),
                    &mut seen,
                    pool.catalog.as_ref(),
                    &mut rng,
                );
                drafts.extend(more);
            }
            drafts
        }
    };
    let mut vector_variants = Vec::new();
    let reducers = crate::ladder::vector_reducers(&pool);
    let filter = pool.catalog.operators.contains_key("vec_filter") && !pool.catalog.withheld.contains_key("vec_filter");
    let mut covered = BTreeSet::new();
    for (expression, bindings) in &drafts {
        if vector_variants.len() >= MAX_INSTANCES { break; }
        let rendered = bindings_of(&template.template, expression).unwrap_or_else(|| bindings.clone());
        let has_vector = slots.iter().filter(|slot| slot.kind == "field").any(|slot| {
            bindings.get(&slot.name).is_some_and(|value| {
                kinds.get(generator::field_of(value)).is_some_and(|kind| kind.eq_ignore_ascii_case("VECTOR"))
            })
        });
        // An explicit vector operator in the template already decides how to consume the field.
        // Offer that checked binding before trying implicit adapters for scalar slots.
        if has_vector {
            let direct = render(&template.template, bindings);
            if direct != *expression && pw_fx::check(&direct, pool.catalog.as_ref(), &Default::default()).fit_to_draft() {
                vector_variants.push((direct, bindings.clone()));
            }
        }
        for slot in slots.iter().filter(|slot| slot.kind == "field") {
            let Some(field) = bindings.get(&slot.name).map(|input| generator::field_of(input)) else { continue; };
            if !kinds.get(field).is_some_and(|kind| kind.eq_ignore_ascii_case("VECTOR")) {
                continue;
            }
            if !covered.insert((slot.name.clone(), field.to_owned(), rendered.clone())) { continue; }
            for input in std::iter::once(field.to_owned())
                .chain(filter.then(|| format!("vec_filter({field}, value=nan)"))) {
                for reducer in &reducers {
                    let Some((operand, _)) = pool.catalog.operators.get(reducer)
                        .and_then(|op| crate::ladder::call(op, &input, 20, "sector").ok()) else { continue; };
                    let mut operands = rendered.clone();
                    operands.insert(slot.name.clone(), operand);
                    let expression = render(&template.template, &operands);
                    if pw_fx::check(&expression, pool.catalog.as_ref(), &Default::default()).fit_to_draft() {
                        vector_variants.push((expression, bindings.clone()));
                    }
                    if vector_variants.len() >= MAX_INSTANCES { break; }
                }
            }
        }
    }
    let vector_count = vector_variants.len();
    // Each instance moved to the nearest form that makes sense for its data; one with no near fix
    // is dropped when Pitwall chose its fields, kept (with the pre-flight's notes) when you did.
    let manual = matches!(req.fill, Fill::Manual { .. });
    let mut drafts: Vec<(String, BTreeMap<String, String>)> = vector_variants.into_iter().chain(drafts)
        .into_iter()
        .filter_map(|(e, b)| match pool.sensible(&e) {
            Some(r) => Some((
                pw_fx::complete_keywords(&r.expression, catalog).unwrap_or(r.expression),
                b,
            )),
            None if manual => Some((e, b)),
            None => None,
        })
        .collect();
    let mut unique = BTreeSet::new();
    drafts.retain(|(expression, _)| unique.insert(
        pw_fx::canonical(expression).map_or_else(|| expression.clone(), |canonical| canonical.hash),
    ));
    drafts.truncate(count.max(vector_count).min(MAX_INSTANCES));
    if drafts.is_empty() {
        return Err(invalid(
            "no instance compiles with these choices, or every one pairs data with operators that do not suit it; pick other fields or another template",
        ));
    }

    let mut out = Vec::new();
    let scoped = crate::catalog::ScopedCatalog::new(store, catalog, &req.settings)?;
    let settings = race::settings_problems_for(store, &req.settings, SimulationKind::Regular)?;
    for (expression, bindings) in drafts {
        let preflight = race::preflight_scoped(
            store,
            &scoped,
            &ManualRequest {
                expression: expression.clone(),
                settings: req.settings.clone(),
                label: None,
                hypothesis_id: None,
                kind: SimulationKind::Regular,
                selection: None,
                combo: None,
            },
            settings.clone(),
        )?;
        let fields: Vec<String> = slots
            .iter()
            .filter(|s| s.kind == "field")
            .filter_map(|s| bindings.get(&s.name).map(|v| generator::field_of(v).to_string()))
            .collect();
        let category = fields.iter().find_map(|f| category_of.get(f).cloned().flatten());
        out.push(Instance {
            expression,
            bindings,
            fields,
            category,
            preflight,
        });
    }
    Ok(out)
}

// ── Run ──────────────────────────────────────────────────────────────────────────────────────────

/// Instances to simulate now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    pub template_id: String,
    pub settings: Settings,
    pub instances: Vec<RunInstance>,
    #[serde(default)]
    pub label: Option<String>,
    /// Spend simulations even on requests simulated before.
    #[serde(default)]
    pub again: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInstance {
    pub expression: String,
    #[serde(default)]
    pub bindings: BTreeMap<String, String>,
    #[serde(default)]
    pub category: Option<String>,
}

/// Queues the instances like Workbench simulations; each one's result counts for the template.
pub fn run(store: &Store, catalog: &dyn Catalog, req: &RunRequest) -> Result<Vec<Queued>> {
    let template = store.archetype(&req.template_id, None)?;
    if req.instances.is_empty() || req.instances.len() > crate::race::MAX_QUEUED_AT_ONCE {
        return Err(invalid(format!(
            "run between 1 and {} instances at a time",
            crate::race::MAX_QUEUED_AT_ONCE
        )));
    }
    let label = req
        .label
        .clone()
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| format!("template · {}", template.name));
    let requests: Vec<ManualRequest> = req
        .instances
        .iter()
        .map(|i| ManualRequest {
            expression: i.expression.clone(),
            settings: req.settings.clone(),
            label: Some(label.clone()),
            hypothesis_id: None,
            kind: SimulationKind::Regular,
            selection: None,
            combo: None,
        })
        .collect();
    let queued = race::queue_manual(store, catalog, &requests, req.again)?;
    for (q, i) in queued.iter().zip(&req.instances) {
        if let Some(trial) = &q.trial_id {
            store.record_template_use(
                trial,
                &template.id,
                template.version,
                &json!(i.bindings),
                i.category.as_deref(),
            )?;
        }
    }
    Ok(queued)
}

/// A campaign restricted to chosen templates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateCampaign {
    pub template_ids: Vec<String>,
    pub settings: Settings,
    #[serde(default)]
    pub strategy: DataStrategy,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub datasets: Vec<String>,
    /// Simulations for the whole campaign.
    pub sims: u64,
    /// Let the AI crew review candidates too.
    #[serde(default)]
    pub use_ai: bool,
}

/// A mission plan with one campaign that fills only the chosen templates; its bandit learns which
/// template suits which data category as it goes, and its results update every template's record.
pub fn campaign_plan(store: &Store, req: &TemplateCampaign) -> Result<MissionPlan> {
    if req.template_ids.is_empty() {
        return Err(invalid("choose at least one template"));
    }
    if req.sims < 10 {
        return Err(invalid("give the campaign at least 10 simulations"));
    }
    let chosen: Vec<Archetype> = req
        .template_ids
        .iter()
        .map(|id| store.archetype(id, None))
        .collect::<pw_store::Result<_>>()?;
    let mut structures: BTreeMap<String, usize> = BTreeMap::new();
    for a in &chosen {
        *structures.entry(a.structure.clone()).or_default() += 1;
    }
    let shares: Vec<StructureShare> = structures
        .iter()
        .filter_map(|(s, n)| {
            generator::structure_of(s).map(|structure| StructureShare {
                structure,
                share: *n as f64 / chosen.len() as f64,
            })
        })
        .collect();
    let s = &req.settings;
    let mut spec = CampaignSpec {
        scope: scope_of(s),
        settings: SettingsSpec {
            neutralization: s.neutralization.clone(),
            decay: s.decay,
            truncation: s.truncation,
            pasteurization: s.pasteurization.clone(),
            nan_handling: s.nan_handling.clone(),
            unit_handling: s.unit_handling.clone(),
            test_period: s.test_period.clone(),
        },
        structures: shares,
        categories: req.categories.clone(),
        datasets: req.datasets.clone(),
        archetypes: req.template_ids.clone(),
        budget: Budget {
            sims: req.sims,
            ..Budget::default()
        },
        use_ai: req.use_ai,
        ..CampaignSpec::default()
    };
    spec.generator.sources = SourceMix {
        templates: 1.0,
        grammar: 0.0,
        mutation: 0.0,
    };
    spec.generator.data = req.strategy;
    let mut problems = spec.problems();
    problems.extend(spec.access_problems(store).map_err(|e| invalid(e.to_string()))?);
    if !problems.is_empty() {
        return Err(invalid(problems.join("; ")));
    }
    let names: Vec<&str> = chosen.iter().map(|a| a.name.as_str()).collect();
    let name = format!(
        "Templates: {}{}",
        names.iter().take(3).copied().collect::<Vec<_>>().join(", "),
        if names.len() > 3 {
            format!(" and {} more", names.len() - 3)
        } else {
            String::new()
        }
    );
    let mut plan = MissionPlan {
        title: name.clone(),
        summary: format!(
            "Fill {} template(s) in {} with data chosen by {}, {} simulations.",
            chosen.len(),
            spec.scope.label(),
            req.strategy.label(),
            req.sims
        ),
        rationale: vec![
            "Started from the Template Studio: only the chosen templates are filled.".into(),
            "The bandit learns which template suits which data category as results arrive.".into(),
        ],
        campaigns: vec![PlannedCampaign {
            name,
            objective: "Find which data each chosen template works with.".into(),
            why: chosen
                .iter()
                .map(|a| format!("{}: {}", a.name, a.rationale))
                .collect::<Vec<_>>()
                .join(" "),
            spec,
        }],
        ..MissionPlan::default()
    };
    plan.retotal();
    Ok(plan)
}

// ── Learn ────────────────────────────────────────────────────────────────────────────────────────

/// Turns candidates that passed the local gates into learned templates, when they came from the
/// operator grammar, a mutation or the AI (a template's own candidates teach its record instead).
/// A template already in the library is not added twice. Returns the new templates' ids.
pub fn learn(store: &Store, catalog: &dyn Catalog, campaign_id: &str) -> Result<Vec<String>> {
    let passed = store.candidates(
        campaign_id,
        &[
            Stage::Local,
            Stage::Robust,
            Stage::Shortlisted,
            Stage::Described,
            Stage::Submitted,
        ],
        None,
    )?;
    let known: BTreeSet<String> = store
        .archetypes()?
        .iter()
        .map(|a| a.template.split_whitespace().collect::<String>())
        .collect();
    let mut known = known;
    let mut out = Vec::new();
    for c in passed {
        let from_template = !c.arm.starts_with("g:") && !c.arm.starts_with("m:") && c.origin == "generator";
        if from_template || c.origin == "refinement" || store.learned_from(&c.id)? {
            continue;
        }
        let Ok(t) = templatize(&c.expression, catalog) else {
            continue;
        };
        let key = t.template.split_whitespace().collect::<String>();
        if !known.insert(key) {
            continue;
        }
        let sharpe = c.metrics.get("sharpe").and_then(Value::as_f64);
        let fitness = c.metrics.get("fitness").and_then(Value::as_f64);
        let operators: Vec<String> = {
            let report = pw_fx::check(&c.expression, catalog, &pw_fx::CheckOptions::default());
            report
                .analysis
                .map(|a| a.calls.keys().take(3).cloned().collect())
                .unwrap_or_default()
        };
        let name = if operators.is_empty() {
            format!("Learned {}", &c.id[..c.id.len().min(8)])
        } else {
            format!("Learned: {}", operators.join(" · "))
        };
        let rationale = format!(
            "{} Learned from candidate {} ({}), which passed the local gates with Sharpe {} and fitness {}.",
            if c.rationale.trim().is_empty() {
                "A structure that held up on real data."
            } else {
                c.rationale.trim()
            },
            c.id,
            c.expression,
            sharpe.map_or("—".into(), |x| format!("{x:.2}")),
            fitness.map_or("—".into(), |x| format!("{x:.2}")),
        );
        let draft = TemplateDraft {
            name,
            template: t.template.clone(),
            rationale,
            structure: Some(t.structure.clone()),
            categories: t.categories.clone(),
            windows: t
                .slots
                .get("w")
                .and_then(|w| w.get("grid"))
                .and_then(Value::as_array)
                .map(|g| g.iter().filter_map(|x| x.as_u64().map(|x| x as u32)).collect())
                .unwrap_or_default(),
            ..TemplateDraft::default()
        };
        if let Ok(a) = save_as(store, &draft, "learned", Some(&c.id)) {
            store.journal(
                Some(campaign_id),
                None,
                "learned",
                "librarian",
                &format!("Learned a template from {}: {}", c.id, a.template),
                &json!({ "template": a.id, "candidate": c.id }),
            )?;
            out.push(a.id);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_fx::MemoryCatalog;

    fn catalog() -> MemoryCatalog {
        let mut c = MemoryCatalog::default();
        let f = |id: &str, kind, dataset: &str, category: &str| pw_fx::FieldInfo {
            id: id.into(),
            kind,
            dataset: Some(dataset.into()),
            category: Some(category.into()),
        };
        c.add_field(f("close", FieldKind::Matrix, "pv1", "pv"))
            .add_field(f("volume", FieldKind::Matrix, "pv1", "pv"))
            .add_field(f("eps", FieldKind::Matrix, "fundamental6", "fundamental"))
            .add_field(f("industry", FieldKind::Group, "pv1", "pv"));
        c
    }

    #[test]
    fn a_new_template_is_checked_against_its_structure() {
        let draft = |t: &str, s: &str| TemplateDraft {
            name: "mine".into(),
            template: t.into(),
            structure: Some(s.into()),
            ..TemplateDraft::default()
        };
        let ok = check_draft(&draft("rank(ts_delta({f1}, {w}))", "singleField"));
        assert!(ok.problems.is_empty(), "{:?}", ok.problems);
        assert_eq!(ok.example, "rank(ts_delta(close, 21))");
        assert_eq!(ok.fields, 1);
        // Two fields where one is asked, and the other way round.
        assert!(
            !check_draft(&draft("rank({f1}) - rank({f2})", "singleField"))
                .problems
                .is_empty()
        );
        assert!(
            !check_draft(&draft("rank({f1})", "crossDataset"))
                .problems
                .is_empty()
        );
        assert!(
            check_draft(&draft("rank({f1}) - rank({f2})", "crossDataset"))
                .problems
                .is_empty()
        );
        // Unknown slots and broken text are named.
        assert!(check_draft(&draft("rank({x1})", "singleField")).problems[0].contains("{f1}"));
        assert!(
            !check_draft(&draft("rank(ts_delta({f1}, {w})", "singleField"))
                .problems
                .is_empty()
        );
    }

    #[test]
    fn any_expression_becomes_a_template_that_renders_back() {
        let src = "group_neutralize(rank(ts_delta(close, 21) / ts_mean(eps, 63)), industry)";
        let t = templatize(src, &catalog()).unwrap();
        assert_eq!(
            t.template,
            "group_neutralize(rank(ts_delta({f1}, {w}) / ts_mean({f2}, {w2})), {g})"
        );
        assert_eq!(t.structure, "crossDataset");
        assert_eq!(render(&t.template, &t.bindings), src);
        assert_eq!(t.slots["w"]["grid"], json!([10, 21, 42]));
        // Repeated fields and windows share one slot.
        let t = templatize("rank(ts_mean(close, 5) - ts_mean(close, 21))", &catalog()).unwrap();
        assert_eq!(t.template, "rank(ts_mean({f1}, {w}) - ts_mean({f1}, {w2}))");
        assert_eq!(t.structure, "singleField");
        assert!(templatize("rank(close + volume + eps)", &catalog()).is_err());
        assert!(templatize("rank(close", &catalog()).is_err());
    }

    #[test]
    fn instances_give_their_bindings_back() {
        let t = "-rank(ts_delta({f1}, {w})) * rank({f2})";
        let b = bindings_of(t, "-rank(ts_delta(vec_avg(nws_x), 10)) * rank(close)").unwrap();
        assert_eq!(b["f1"], "vec_avg(nws_x)");
        assert_eq!(b["w"], "10");
        assert_eq!(b["f2"], "close");
        assert!(bindings_of(t, "rank(close)").is_none());
        assert_eq!(slot_names("group_rank({f1}, {g}) + {f1}"), vec!["f1", "g"]);
    }

    #[test]
    fn templates_are_checked_before_they_are_saved() {
        assert!(check_template("rank({f1})").is_ok());
        assert!(check_template("rank(close)").is_err());
        assert!(check_template("rank({f1} + {f2} + {f3})").is_err());
        assert!(check_template("rank({x})").is_err());
        assert!(check_template("rank({f1}").is_err());
        assert_eq!(window_grid(37), vec![21, 42, 63]);
        assert_eq!(window_grid(5), vec![5, 10]);
        assert_eq!(slug("Peer-relative  quality!"), "peer-relative-quality");
    }
}
