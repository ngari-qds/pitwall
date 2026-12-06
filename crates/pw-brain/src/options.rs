//! What this account may simulate, from `OPTIONS /simulations`.
//!
//! BRAIN describes every setting under `actions.POST.settings.children`. A setting's `choices` is
//! either a list (`[{"value": …, "label": …}]`) or nested by the settings it depends on, for example
//! `{"instrumentType": {"EQUITY": {"region": {"USA": [...]}}}}`. Nothing here assumes which
//! regions, delays, universes or neutralizations exist: they differ by account and over time, and the
//! response is the only authority.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One allowed value of a setting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub value: Value,
    pub label: String,
}

impl Choice {
    /// The value as text (`"USA"`, `"1"`).
    pub fn text(&self) -> String {
        match &self.value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }
    }
}

/// A setting resolved for one context (instrument type, region, delay…), for building a form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingSpec {
    pub name: String,
    pub label: String,
    /// BRAIN's type: `choice`, `integer`, `float`, `boolean`, `string`…
    pub kind: String,
    /// Allowed values in this context; empty for free inputs.
    pub choices: Vec<Choice>,
    /// Anything else BRAIN said about the setting (bounds, defaults, help).
    pub extra: Map<String, Value>,
}

/// The settings schema of an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsSchema {
    children: Map<String, Value>,
}

/// The dimensions a choice tree can be nested by, and the context key each one reads. `type` is
/// the alpha type (`REGULAR`, `SUPER`).
const DIMENSIONS: [&str; 5] = ["type", "instrumentType", "region", "delay", "universe"];

/// Settings only SuperAlphas take, when BRAIN's description does not say which types a setting is for.
pub const SUPER_ONLY: &[&str] = &["selectionHandling", "selectionLimit", "componentActivation"];

/// The value a context gives a dimension; without one, an alpha-type level reads `REGULAR`.
fn wanted<'a>(ctx: &'a BTreeMap<String, String>, dim: &str) -> Option<std::borrow::Cow<'a, str>> {
    ctx.get(dim)
        .map(|v| std::borrow::Cow::Borrowed(v.as_str()))
        .or_else(|| {
            // A regular alpha in the `ALL` region is BRAIN's REGION_AGNOSTIC type.
            let all = ctx.get("region").is_some_and(|r| r.eq_ignore_ascii_case("ALL"));
            (dim == "type").then_some(std::borrow::Cow::Borrowed(if all {
                REGION_AGNOSTIC
            } else {
                "REGULAR"
            }))
        })
}

const REGION_AGNOSTIC: &str = "REGION_AGNOSTIC";

/// The child of a choice-tree level for one value (case-insensitive). A REGION_AGNOSTIC lookup
/// falls back to REGULAR when BRAIN does not tell the two apart.
fn child<'a>(by_value: &'a Map<String, Value>, dim: &str, want: &str) -> Option<&'a Value> {
    let find = |w: &str| {
        by_value.get(w).or_else(|| {
            by_value
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(w))
                .map(|(_, v)| v)
        })
    };
    find(want).or_else(|| {
        (dim == "type" && want.eq_ignore_ascii_case(REGION_AGNOSTIC))
            .then(|| find("REGULAR"))
            .flatten()
    })
}

/// Whether a setting applies to an alpha type: what BRAIN says (`types`, `alphaTypes`) when it
/// says, else SuperAlpha-only for the selection settings, else both.
fn applies(name: &str, spec: &Value, kind: crate::SimulationKind, agnostic: bool) -> bool {
    let wanted = match kind {
        crate::SimulationKind::Regular => "REGULAR",
        crate::SimulationKind::Super => "SUPER",
    };
    for key in ["types", "alphaTypes"] {
        if let Some(list) = spec.get(key).and_then(Value::as_array) {
            let named: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
            if agnostic && named.iter().any(|t| t.eq_ignore_ascii_case(REGION_AGNOSTIC)) {
                return true;
            }
            return named.iter().any(|t| t.eq_ignore_ascii_case(wanted));
        }
    }
    if name == "type" {
        return false;
    }
    !(SUPER_ONLY.contains(&name) && kind == crate::SimulationKind::Regular)
}

fn choices_of(list: &Value) -> Vec<Choice> {
    list.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|c| match c {
                    Value::Object(o) => {
                        let value = o.get("value")?.clone();
                        let label = o
                            .get("label")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| match &value {
                                Value::String(s) => s.clone(),
                                v => v.to_string(),
                            });
                        Some(Choice { value, label })
                    }
                    Value::String(s) => Some(Choice {
                        value: Value::String(s.clone()),
                        label: s.clone(),
                    }),
                    v @ Value::Number(_) => Some(Choice {
                        value: v.clone(),
                        label: v.to_string(),
                    }),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Walks a choice tree down the context. Each nesting level is an object with one dimension key.
fn resolve(node: &Value, ctx: &BTreeMap<String, String>) -> Vec<Choice> {
    match node {
        Value::Array(_) => choices_of(node),
        Value::Object(o) => {
            for dim in DIMENSIONS {
                if let Some(Value::Object(by_value)) = o.get(dim) {
                    let Some(want) = wanted(ctx, dim) else {
                        return Vec::new();
                    };
                    return child(by_value, dim, want.as_ref())
                        .map(|n| resolve(n, ctx))
                        .unwrap_or_default();
                }
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

/// The values of a dimension that appear as keys at some nesting level of a choice tree.
fn keys_at(node: &Value, dim: &str, ctx: &BTreeMap<String, String>) -> Vec<String> {
    let Value::Object(o) = node else { return Vec::new() };
    for d in DIMENSIONS {
        if let Some(Value::Object(by_value)) = o.get(d) {
            if d == dim {
                return by_value.keys().cloned().collect();
            }
            let Some(want) = wanted(ctx, d) else {
                return Vec::new();
            };
            return child(by_value, d, want.as_ref())
                .map(|n| keys_at(n, dim, ctx))
                .unwrap_or_default();
        }
    }
    Vec::new()
}

impl SettingsSchema {
    /// Parses an `OPTIONS /simulations` response. `None` if it has no settings description.
    pub fn from_options(v: &Value) -> Option<Self> {
        let children = v.pointer("/actions/POST/settings/children")?.as_object()?.clone();
        Some(Self { children })
    }

    /// The raw description, for storing.
    pub fn to_value(&self) -> Value {
        serde_json::json!({"actions": {"POST": {"settings": {"children": self.children}}}})
    }

    pub fn setting_names(&self) -> Vec<String> {
        self.children.keys().cloned().collect()
    }

    /// Allowed values of `setting` in a context such as `{instrumentType: EQUITY, region: USA}`.
    pub fn choices(&self, setting: &str, ctx: &BTreeMap<String, String>) -> Vec<Choice> {
        self.children
            .get(setting)
            .and_then(|s| s.get("choices"))
            .map(|c| resolve(c, ctx))
            .unwrap_or_default()
    }

    fn ctx(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    pub fn instrument_types(&self) -> Vec<String> {
        let direct: Vec<String> = self
            .choices("instrumentType", &BTreeMap::new())
            .iter()
            .map(Choice::text)
            .collect();
        if !direct.is_empty() {
            return direct;
        }
        // Older shapes list instrument types only as keys of the region tree.
        self.children
            .get("region")
            .and_then(|r| r.get("choices"))
            .map(|c| keys_at(c, "instrumentType", &BTreeMap::new()))
            .unwrap_or_default()
    }

    /// Regions for regular alphas, with `ALL` when BRAIN offers region-agnostic alphas.
    pub fn regions(&self, instrument_type: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in ["REGULAR", REGION_AGNOSTIC] {
            for c in self.choices(
                "region",
                &Self::ctx(&[("type", t), ("instrumentType", instrument_type)]),
            ) {
                let r = c.text();
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
        out
    }

    pub fn delays(&self, instrument_type: &str, region: &str) -> Vec<u8> {
        self.choices(
            "delay",
            &Self::ctx(&[("instrumentType", instrument_type), ("region", region)]),
        )
        .iter()
        .filter_map(|c| c.value.as_u64().or_else(|| c.text().parse().ok()))
        .filter_map(|d| u8::try_from(d).ok())
        .collect()
    }

    pub fn universes(&self, instrument_type: &str, region: &str, delay: u8) -> Vec<String> {
        let d = delay.to_string();
        self.choices(
            "universe",
            &Self::ctx(&[
                ("instrumentType", instrument_type),
                ("region", region),
                ("delay", &d),
            ]),
        )
        .iter()
        .map(Choice::text)
        .collect()
    }

    pub fn neutralizations(&self, instrument_type: &str, region: &str, delay: u8) -> Vec<String> {
        let d = delay.to_string();
        self.choices(
            "neutralization",
            &Self::ctx(&[
                ("instrumentType", instrument_type),
                ("region", region),
                ("delay", &d),
            ]),
        )
        .iter()
        .map(Choice::text)
        .collect()
    }

    /// Every (instrument type, region, delay) this account may use, with its universes and
    /// neutralizations.
    pub fn access(&self) -> Vec<Access> {
        let mut out = Vec::new();
        for it in self.instrument_types() {
            for region in self.regions(&it) {
                for delay in self.delays(&it, &region) {
                    out.push(Access {
                        universes: self.universes(&it, &region, delay),
                        neutralizations: self.neutralizations(&it, &region, delay),
                        instrument_type: it.clone(),
                        region: region.clone(),
                        delay,
                    });
                }
            }
        }
        out
    }

    /// The alpha types this account may simulate: BRAIN's `type` choices when it lists them, else
    /// regular alphas, and SuperAlphas when SuperAlpha settings are described.
    pub fn alpha_types(&self) -> Vec<crate::SimulationKind> {
        let listed: Vec<crate::SimulationKind> = self
            .children
            .get("type")
            .and_then(|t| t.get("choices"))
            .map(choices_of)
            .unwrap_or_default()
            .iter()
            .filter_map(|c| match c.text().to_ascii_uppercase().as_str() {
                "REGULAR" => Some(crate::SimulationKind::Regular),
                "SUPER" => Some(crate::SimulationKind::Super),
                _ => None,
            })
            .collect();
        if !listed.is_empty() {
            return listed;
        }
        let mut out = vec![crate::SimulationKind::Regular];
        if SUPER_ONLY.iter().any(|n| self.children.contains_key(*n)) {
            out.push(crate::SimulationKind::Super);
        }
        out
    }

    /// Every setting resolved for one context, for generating a regular alpha's settings form.
    pub fn form(
        &self,
        instrument_type: &str,
        region: &str,
        delay: u8,
        universe: Option<&str>,
    ) -> Vec<SettingSpec> {
        self.form_for(
            crate::SimulationKind::Regular,
            instrument_type,
            region,
            delay,
            universe,
        )
    }

    /// The settings an alpha type takes, resolved for one context: a SuperAlpha's form has its
    /// selection settings, a regular alpha's does not.
    pub fn form_for(
        &self,
        kind: crate::SimulationKind,
        instrument_type: &str,
        region: &str,
        delay: u8,
        universe: Option<&str>,
    ) -> Vec<SettingSpec> {
        let d = delay.to_string();
        let agnostic = kind == crate::SimulationKind::Regular && region.eq_ignore_ascii_case("ALL");
        let type_name = match kind {
            crate::SimulationKind::Regular if agnostic => REGION_AGNOSTIC,
            crate::SimulationKind::Regular => "REGULAR",
            crate::SimulationKind::Super => "SUPER",
        };
        let mut pairs = vec![
            ("type", type_name),
            ("instrumentType", instrument_type),
            ("region", region),
            ("delay", d.as_str()),
        ];
        if let Some(u) = universe {
            pairs.push(("universe", u));
        }
        let ctx = Self::ctx(&pairs);
        self.children
            .iter()
            .filter(|(name, spec)| applies(name, spec, kind, agnostic))
            .map(|(name, spec)| {
                let mut extra = spec.as_object().cloned().unwrap_or_default();
                let label = extra
                    .remove("label")
                    .and_then(|l| l.as_str().map(str::to_string))
                    .unwrap_or_else(|| name.clone());
                let kind = extra
                    .remove("type")
                    .and_then(|l| l.as_str().map(str::to_string))
                    .unwrap_or_else(|| "string".into());
                let choices = extra
                    .remove("choices")
                    .map(|c| resolve(&c, &ctx))
                    .unwrap_or_default();
                SettingSpec {
                    name: name.clone(),
                    label,
                    kind,
                    choices,
                    extra,
                }
            })
            .collect()
    }
}

/// One (instrument type, region, delay) the account may simulate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universes: Vec<String>,
    pub neutralizations: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        let c = |vals: &[&str]| -> Value { vals.iter().map(|v| json!({"value": v, "label": v})).collect() };
        json!({"actions": {"POST": {"settings": {"children": {
            "instrumentType": {"type": "choice", "label": "Instrument type", "choices": [{"value": "EQUITY", "label": "Equity"}]},
            "region": {"type": "choice", "label": "Region", "choices": {"instrumentType": {"EQUITY": c(&["USA", "EUR"])}}},
            "delay": {"type": "choice", "label": "Delay", "choices": {"instrumentType": {"EQUITY": {"region": {
                "USA": [{"value": 1}, {"value": 0}], "EUR": [{"value": 1}]}}}}},
            "universe": {"type": "choice", "label": "Universe", "choices": {"instrumentType": {"EQUITY": {"region": {
                "USA": c(&["TOP3000", "TOP1000"]), "EUR": c(&["TOP2500"])}}}}},
            "neutralization": {"type": "choice", "label": "Neutralization", "choices": {"instrumentType": {"EQUITY": {"region": {
                "USA": c(&["MARKET", "SUBINDUSTRY"]), "EUR": c(&["MARKET", "COUNTRY"])}}}}},
            "decay": {"type": "integer", "label": "Decay", "minValue": 0, "maxValue": 512},
            "truncation": {"type": "float", "label": "Truncation"}
        }}}}})
    }

    #[test]
    fn each_alpha_type_gets_its_own_settings() {
        let mut v = sample();
        let children = v.pointer_mut("/actions/POST/settings/children").unwrap();
        children["selectionHandling"] = json!({"type": "choice", "label": "Selection handling",
            "choices": [{"value": "POSITIVE"}, {"value": "NON_ZERO"}, {"value": "NON_NAN"}]});
        children["selectionLimit"] =
            json!({"type": "integer", "label": "Selection limit", "minValue": 10, "maxValue": 1000});
        // A setting BRAIN marks for regular alphas only, and one nested by alpha type.
        children["maxTrade"] = json!({"type": "choice", "label": "Max trade", "types": ["REGULAR"], "choices": [{"value": "OFF"}, {"value": "ON"}]});
        children["pasteurization"] = json!({"type": "choice", "label": "Pasteurization",
            "choices": {"type": {"REGULAR": [{"value": "ON"}, {"value": "OFF"}], "SUPER": [{"value": "ON"}]}}});
        let s = SettingsSchema::from_options(&v).unwrap();
        assert_eq!(
            s.alpha_types(),
            vec![crate::SimulationKind::Regular, crate::SimulationKind::Super]
        );
        let names = |kind| -> Vec<String> {
            s.form_for(kind, "EQUITY", "USA", 1, Some("TOP3000"))
                .into_iter()
                .map(|f| f.name)
                .collect()
        };
        let regular = names(crate::SimulationKind::Regular);
        let superalpha = names(crate::SimulationKind::Super);
        assert!(
            !regular.contains(&"selectionLimit".to_string()) && regular.contains(&"maxTrade".to_string())
        );
        assert!(
            superalpha.contains(&"selectionLimit".to_string())
                && !superalpha.contains(&"maxTrade".to_string())
        );
        let past = |kind| {
            s.form_for(kind, "EQUITY", "USA", 1, None)
                .into_iter()
                .find(|f| f.name == "pasteurization")
                .unwrap()
                .choices
                .len()
        };
        assert_eq!(
            (
                past(crate::SimulationKind::Regular),
                past(crate::SimulationKind::Super)
            ),
            (2, 1)
        );
        // Without SuperAlpha settings, only regular alphas.
        assert_eq!(
            SettingsSchema::from_options(&sample()).unwrap().alpha_types(),
            vec![crate::SimulationKind::Regular]
        );
    }

    #[test]
    fn reads_what_the_account_may_use() {
        let s = SettingsSchema::from_options(&sample()).unwrap();
        assert_eq!(s.instrument_types(), vec!["EQUITY"]);
        assert_eq!(s.regions("EQUITY"), vec!["USA", "EUR"]);
        assert_eq!(s.delays("EQUITY", "USA"), vec![1, 0]);
        assert_eq!(s.delays("EQUITY", "EUR"), vec![1]);
        assert_eq!(s.universes("EQUITY", "EUR", 1), vec!["TOP2500"]);
        assert_eq!(s.neutralizations("EQUITY", "EUR", 1), vec!["MARKET", "COUNTRY"]);
        assert!(s.regions("CRYPTO").is_empty(), "nothing is assumed");
        let access = s.access();
        assert_eq!(access.len(), 3);
        let form = s.form("EQUITY", "USA", 1, None);
        let decay = form.iter().find(|f| f.name == "decay").unwrap();
        assert_eq!(
            (decay.kind.as_str(), decay.extra["maxValue"].as_i64()),
            ("integer", Some(512))
        );
        let universe = form.iter().find(|f| f.name == "universe").unwrap();
        assert_eq!(universe.choices.len(), 2);
        let back = SettingsSchema::from_options(&s.to_value()).unwrap();
        assert_eq!(back, s);
        assert!(SettingsSchema::from_options(&json!({"detail": "x"})).is_none());
    }

    #[test]
    fn instrument_types_fall_back_to_region_tree_keys() {
        let v = json!({"actions": {"POST": {"settings": {"children": {
            "region": {"choices": {"instrumentType": {"EQUITY": [{"value": "USA"}], "CRYPTO": [{"value": "GLB"}]}}}
        }}}}});
        let s = SettingsSchema::from_options(&v).unwrap();
        let mut its = s.instrument_types();
        its.sort();
        assert_eq!(its, vec!["CRYPTO", "EQUITY"]);
        assert_eq!(s.regions("CRYPTO"), vec!["GLB"]);
    }
}
