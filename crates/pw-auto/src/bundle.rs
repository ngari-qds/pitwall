//! Your templates and settings as one file, to move to another machine or keep.
//!
//! The bundle holds your own and learned templates, your rulebook edits, the settings below
//! (methods turned off, budget, digest, concurrency, alpha tag, AI choices…) and whatever the
//! window remembers (passed through as is). Never secrets: API keys and your BRAIN password stay in
//! the OS keychain. Importing adds the templates you do not have yet, re-applies the rulebook edits
//! and replaces the settings it carries.

use std::collections::BTreeMap;

use pw_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::templates::TemplateDraft;

pub const FORMAT: &str = "pitwall-settings";
pub const VERSION: u32 = 1;

/// The stored settings a bundle carries (none hold a secret).
pub const SETTING_KEYS: &[&str] = &[
    "methods.disabled",
    "budget.daily",
    "digest.settings",
    "app.osNotifications",
    "app.keepAwake",
    "queue.concurrency",
    "queue.concurrency.super",
    "queue.concurrency.agnostic",
    "queue.concurrency.agents",
    "queue.lanes",
    "queue.batchSize",
    "tag.handle",
    "tag.enabled",
    "tag.mode",
    "tag.custom",
    "fx.params",
    "fx.quoting",
    "backup.policy",
    "cleanup.policy",
    "ai.settings",
];

/// One rulebook edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSetting {
    pub rule_id: String,
    pub value: Value,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub format: String,
    pub version: u32,
    pub exported_at: i64,
    #[serde(default)]
    pub templates: Vec<TemplateDraft>,
    #[serde(default)]
    pub rules: Vec<RuleSetting>,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// What the window remembers (its own keys and values), passed through untouched.
    #[serde(default)]
    pub ui: Value,
}

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub templates_added: usize,
    pub templates_known: usize,
    /// Templates that would not save, with why.
    pub templates_refused: Vec<String>,
    pub rules: usize,
    pub settings: usize,
    /// The window's part, for the window to apply.
    pub ui: Value,
}

fn draft_of(a: &pw_store::knowledge::Archetype) -> TemplateDraft {
    let windows = a
        .slots
        .as_object()
        .and_then(|m| {
            m.values()
                .find(|v| v.get("type").and_then(Value::as_str) == Some("window"))
                .and_then(|v| v.get("grid"))
                .and_then(|g| serde_json::from_value::<Vec<u32>>(g.clone()).ok())
        })
        .unwrap_or_default();
    TemplateDraft {
        id: None,
        name: a.name.clone(),
        template: a.template.clone(),
        rationale: a.rationale.clone(),
        structure: Some(a.structure.clone()),
        categories: a.categories.clone(),
        horizon: a.horizon.clone(),
        windows,
    }
}

/// Everything worth carrying, with the window's part as given.
pub fn export(store: &Store, ui: Value) -> pw_store::Result<Bundle> {
    let templates = store
        .archetypes()?
        .iter()
        .filter(|a| !a.builtin && a.deleted_at.is_none())
        .map(draft_of)
        .collect();
    let rules = store
        .rule_overrides()?
        .into_iter()
        .map(|r| RuleSetting {
            rule_id: r.rule_id,
            value: r.value,
            reason: r.reason,
        })
        .collect();
    let mut settings = BTreeMap::new();
    for k in SETTING_KEYS {
        if let Some(v) = store.meta(k)? {
            settings.insert((*k).to_string(), v);
        }
    }
    Ok(Bundle {
        format: FORMAT.into(),
        version: VERSION,
        exported_at: pw_store::now_ms(),
        templates,
        rules,
        settings,
        ui,
    })
}

/// Applies a bundle. Settings outside [`SETTING_KEYS`] are ignored, so a bundle cannot write
/// anything else.
pub fn import(store: &Store, bundle: &Bundle) -> Result<ImportReport, String> {
    if bundle.format != FORMAT {
        return Err("this file is not a Pitwall settings export".into());
    }
    if bundle.version > VERSION {
        return Err(format!(
            "this export is from a newer Pitwall (format {}); update the app to import it",
            bundle.version
        ));
    }
    let mut report = ImportReport {
        ui: bundle.ui.clone(),
        ..ImportReport::default()
    };
    let have: Vec<(String, String)> = store
        .archetypes()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|a| a.deleted_at.is_none())
        .map(|a| {
            (
                a.name.trim().to_lowercase(),
                a.template.split_whitespace().collect::<String>(),
            )
        })
        .collect();
    for t in &bundle.templates {
        let key = (
            t.name.trim().to_lowercase(),
            t.template.split_whitespace().collect::<String>(),
        );
        if have.iter().any(|h| h.1 == key.1 || h.0 == key.0) {
            report.templates_known += 1;
            continue;
        }
        let draft = TemplateDraft {
            id: None,
            ..t.clone()
        };
        match crate::templates::save(store, &draft) {
            Ok(_) => report.templates_added += 1,
            Err(e) => report.templates_refused.push(format!("{}: {e}", t.name)),
        }
    }
    for r in &bundle.rules {
        let reason = if r.reason.trim().is_empty() {
            "imported".to_string()
        } else {
            r.reason.clone()
        };
        store
            .add_rule_edit(&r.rule_id, &r.value, &reason)
            .map_err(|e| e.to_string())?;
        report.rules += 1;
    }
    for (k, v) in &bundle.settings {
        if SETTING_KEYS.contains(&k.as_str()) {
            store.set_meta(k, v).map_err(|e| e.to_string())?;
            report.settings += 1;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_round_trips_and_writes_only_known_settings() {
        let a = Store::open_in_memory().unwrap();
        crate::templates::save(
            &a,
            &TemplateDraft {
                name: "Mine".into(),
                template: "rank(ts_mean({f1}, {w}))".into(),
                rationale: "slow mean".into(),
                windows: vec![20, 60],
                ..TemplateDraft::default()
            },
        )
        .unwrap();
        a.set_meta("budget.daily", "120").unwrap();
        a.set_meta("sync.alphas.until", "x").unwrap();
        let mut b = export(&a, serde_json::json!({"pw.k": "1"})).unwrap();
        assert_eq!(b.templates.len(), 1);
        assert_eq!(b.templates[0].windows, vec![20, 60]);
        assert_eq!(b.settings.get("budget.daily").map(String::as_str), Some("120"));
        assert!(!b.settings.contains_key("sync.alphas.until"));
        b.settings.insert("license.key".into(), "nope".into());

        let text = serde_json::to_string(&b).unwrap();
        let back: Bundle = serde_json::from_str(&text).unwrap();
        let c = Store::open_in_memory().unwrap();
        let r = import(&c, &back).unwrap();
        assert_eq!((r.templates_added, r.settings), (1, 1), "{r:?}");
        assert_eq!(c.meta("budget.daily").unwrap().as_deref(), Some("120"));
        assert_eq!(
            c.meta("license.key").unwrap(),
            None,
            "unknown keys are never written"
        );
        assert_eq!(r.ui["pw.k"], "1");
        // A second import finds the template already there.
        let again = import(&c, &back).unwrap();
        assert_eq!((again.templates_added, again.templates_known), (0, 1));
    }

    #[test]
    fn a_foreign_file_is_refused() {
        let s = Store::open_in_memory().unwrap();
        let b = Bundle {
            format: "other".into(),
            version: 1,
            exported_at: 0,
            templates: vec![],
            rules: vec![],
            settings: BTreeMap::new(),
            ui: Value::Null,
        };
        assert!(import(&s, &b).is_err());
    }
}
