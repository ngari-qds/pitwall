//! Settings for many alphas at once: the same for all, each its own from the Setup Sheet of the
//! dataset it uses, or spread across settings you choose so one batch covers several of them
//! without multiplying its cost (each alpha gets one setting, in turn).
//!
//! Used by Invent and the Template Studio before they queue, and by campaigns (missions and the
//! autopilot) for every candidate a wave drafts.

use std::collections::HashMap;

use pw_brain::Settings;
use pw_fx::Catalog;
use pw_store::Store;
use pw_store::catalog::ScopeKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How alphas get their settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "mode")]
pub enum SettingsPlan {
    /// The settings given, for every alpha.
    #[default]
    Same,
    /// Each alpha the Setup Sheet's settings for the dataset it uses (its neutralization prior,
    /// decay, truncation and the rest), on top of the settings given.
    Advised,
    /// Each alpha one of the combinations of these lists, in turn (an empty list keeps the
    /// setting given).
    #[serde(rename_all = "camelCase")]
    Spread {
        #[serde(default)]
        universes: Vec<String>,
        #[serde(default)]
        neutralizations: Vec<String>,
        #[serde(default)]
        decays: Vec<u32>,
        #[serde(default)]
        truncations: Vec<f64>,
    },
}

impl SettingsPlan {
    pub fn is_same(&self) -> bool {
        matches!(self, SettingsPlan::Same)
    }

    /// In a few words, for plans and reports.
    pub fn label(&self) -> String {
        match self {
            SettingsPlan::Same => "the same settings for every alpha".into(),
            SettingsPlan::Advised => "each alpha the Setup Sheet's settings for its data".into(),
            SettingsPlan::Spread {
                universes,
                neutralizations,
                decays,
                truncations,
            } => {
                let mut parts = Vec::new();
                if !universes.is_empty() {
                    parts.push(format!("universes {}", universes.join("/")));
                }
                if !neutralizations.is_empty() {
                    parts.push(format!("neutralizations {}", neutralizations.join("/")));
                }
                if !decays.is_empty() {
                    parts.push(format!(
                        "decays {}",
                        decays.iter().map(u32::to_string).collect::<Vec<_>>().join("/")
                    ));
                }
                if !truncations.is_empty() {
                    parts.push(format!(
                        "truncations {}",
                        truncations
                            .iter()
                            .map(f64::to_string)
                            .collect::<Vec<_>>()
                            .join("/")
                    ));
                }
                format!("spread across {}", parts.join(", "))
            }
        }
    }
}

/// Settings a Setup Sheet row may set on an alpha (BRAIN's names).
const ADVISABLE: &[&str] = &[
    "neutralization",
    "decay",
    "truncation",
    "universe",
    "pasteurization",
    "nanHandling",
    "unitHandling",
];

/// The settings the Setup Sheet advises for `dataset` in `base`'s scope, applied to `base`.
fn advised(store: &Store, catalog: &dyn Catalog, base: &Settings, dataset: &str) -> Settings {
    let scope = ScopeKey::new(&base.instrument_type, &base.region, base.delay, &base.universe);
    let Ok(sheet) = crate::advisor::setup_sheet(store, catalog, dataset, &scope) else {
        return base.clone();
    };
    let Ok(Value::Object(mut map)) = serde_json::to_value(base) else {
        return base.clone();
    };
    for row in &sheet.rows {
        if let Some(v) = &row.apply
            && ADVISABLE.contains(&row.setting.as_str())
        {
            map.insert(row.setting.clone(), v.clone());
        }
    }
    serde_json::from_value(Value::Object(map)).unwrap_or_else(|_| base.clone())
}

/// One setting combination per index, for the Spread plan.
fn combinations(base: &Settings, plan: &SettingsPlan) -> Vec<Settings> {
    let SettingsPlan::Spread {
        universes,
        neutralizations,
        decays,
        truncations,
    } = plan
    else {
        return vec![base.clone()];
    };
    let or_base = |v: &Vec<String>, b: &str| -> Vec<String> {
        if v.is_empty() {
            vec![b.to_string()]
        } else {
            v.clone()
        }
    };
    let us = or_base(universes, &base.universe);
    let ns = or_base(neutralizations, &base.neutralization);
    let ds = if decays.is_empty() {
        vec![base.decay]
    } else {
        decays.clone()
    };
    let ts = if truncations.is_empty() {
        vec![base.truncation]
    } else {
        truncations.clone()
    };
    let mut out = Vec::new();
    for u in &us {
        for n in &ns {
            for d in &ds {
                for t in &ts {
                    let mut s = base.clone();
                    s.universe = u.clone();
                    s.neutralization = n.clone();
                    s.decay = *d;
                    s.truncation = *t;
                    out.push(s);
                }
            }
        }
    }
    out
}

/// Settings for each expression by the plan: the same, advised per dataset, or spread in turn.
pub fn allocate(
    store: &Store,
    catalog: &dyn Catalog,
    base: &Settings,
    expressions: &[String],
    plan: &SettingsPlan,
) -> Vec<Settings> {
    match plan {
        SettingsPlan::Same => vec![base.clone(); expressions.len()],
        SettingsPlan::Spread { .. } => {
            let combos = combinations(base, plan);
            (0..expressions.len())
                .map(|i| combos[i % combos.len()].clone())
                .collect()
        }
        SettingsPlan::Advised => {
            let mut by_dataset: HashMap<String, Settings> = HashMap::new();
            expressions
                .iter()
                .map(|e| {
                    let dataset = pw_fx::check(e, catalog, &pw_fx::CheckOptions::default())
                        .analysis
                        .and_then(|a| a.datasets.first().cloned());
                    match dataset {
                        Some(d) => by_dataset
                            .entry(d.clone())
                            .or_insert_with(|| advised(store, catalog, base, &d))
                            .clone(),
                        None => base.clone(),
                    }
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_gives_each_alpha_one_combination_in_turn() {
        let store = Store::open_in_memory().unwrap();
        let base = Settings::usa_default();
        let plan = SettingsPlan::Spread {
            universes: vec!["TOP3000".into(), "TOP1000".into()],
            neutralizations: vec!["INDUSTRY".into(), "SUBINDUSTRY".into()],
            decays: vec![],
            truncations: vec![],
        };
        let exprs: Vec<String> = (0..6)
            .map(|i| format!("rank(ts_mean(close, {}))", 5 + i))
            .collect();
        let s = allocate(&store, &pw_fx::NoCatalog, &base, &exprs, &plan);
        assert_eq!(s.len(), 6);
        let pairs: Vec<(String, String)> = s
            .iter()
            .map(|x| (x.universe.clone(), x.neutralization.clone()))
            .collect();
        assert_eq!(pairs[0], ("TOP3000".into(), "INDUSTRY".into()));
        assert_eq!(pairs[3], ("TOP1000".into(), "SUBINDUSTRY".into()));
        assert_eq!(pairs[4], pairs[0], "in turn");
        assert!(
            s.iter().all(|x| x.decay == base.decay),
            "an empty list keeps the setting given"
        );
        // The same plan: every alpha the base.
        assert!(
            allocate(&store, &pw_fx::NoCatalog, &base, &exprs, &SettingsPlan::Same)
                .iter()
                .all(|x| *x == base)
        );
        // Advised without a catalog: nothing to read the dataset from, so the base stands.
        assert!(
            allocate(&store, &pw_fx::NoCatalog, &base, &exprs, &SettingsPlan::Advised)
                .iter()
                .all(|x| *x == base)
        );
        let round: SettingsPlan =
            serde_json::from_value(serde_json::json!({"mode": "spread", "decays": [0, 4]})).unwrap();
        assert!(plan.label().contains("TOP1000") && round.label().contains("0/4"));
    }
}
