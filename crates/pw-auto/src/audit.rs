//! The operator audit for a quarter: which of the account's operators your alphas submitted this
//! quarter use (regular alphas, SuperAlpha selections and combos), and which you have not used yet.
//! Genius counts distinct operators, so the Operator Ladder can prefer the unused ones.

use std::collections::{BTreeMap, BTreeSet};

use pw_fx::MemoryCatalog;
use pw_fx::catalog::Scope;
use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use serde::Serialize;

/// One operator in the audit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditedOperator {
    pub name: String,
    pub category: Option<String>,
    /// Submitted this quarter: in regular alphas, in selections, in combos.
    pub regular: u32,
    pub selection: u32,
    pub combo: u32,
    /// Where BRAIN lets it be used (`REGULAR`, `SELECTION`, `COMBO`).
    pub scopes: Vec<String>,
}

/// The audit of one quarter.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorAudit {
    /// `2026Q4`.
    pub quarter: String,
    /// Its first day, `YYYY-MM-DD`.
    pub since: String,
    /// Alphas submitted this quarter that were read.
    pub alphas: u32,
    pub used: Vec<AuditedOperator>,
    /// Operators the account may use that no alpha submitted this quarter uses, by category.
    pub unused: Vec<AuditedOperator>,
}

impl OperatorAudit {
    /// The unused operators' names.
    pub fn unused_names(&self) -> BTreeSet<String> {
        self.unused.iter().map(|o| o.name.clone()).collect()
    }
}

fn scope_label(s: Scope) -> &'static str {
    match s {
        Scope::Regular => "REGULAR",
        Scope::Selection => "SELECTION",
        Scope::Combo => "COMBO",
    }
}

/// The audit for the quarter holding `today` (days since 1970-01-01).
pub fn quarter(store: &Store, catalog: &MemoryCatalog, today: i32) -> pw_store::Result<OperatorAudit> {
    let (quarter, since) = pw_store::intel::quarter_of(today);
    let rows = store.alphas(&AlphaFilter {
        limit: Some(20_000),
        ..AlphaFilter::default()
    })?;
    let mut counts: BTreeMap<String, [u32; 3]> = BTreeMap::new();
    let mut alphas = 0;
    for a in rows {
        let Some(day) = a.date_submitted.as_deref() else {
            continue;
        };
        if day.get(..10).is_none_or(|d| d < since.as_str()) {
            continue;
        }
        alphas += 1;
        let mut bump = |code: Option<&str>, slot: usize| {
            let Some(code) = code else { return };
            let ops: BTreeSet<String> = crate::dossier::operators_used(code).into_iter().collect();
            for op in ops {
                counts.entry(op).or_default()[slot] += 1;
            }
        };
        bump(a.code.as_deref(), 0);
        bump(a.selection.as_deref(), 1);
        bump(a.combo.as_deref(), 2);
    }
    let mut used = Vec::new();
    let mut unused = Vec::new();
    let mut names: Vec<&String> = catalog.operators.keys().collect();
    names.sort();
    for name in names {
        if catalog.withheld.contains_key(name) {
            continue;
        }
        let info = &catalog.operators[name];
        let c = counts.get(name).copied().unwrap_or_default();
        let row = AuditedOperator {
            name: name.clone(),
            category: info.category.clone(),
            regular: c[0],
            selection: c[1],
            combo: c[2],
            scopes: info.scopes.iter().map(|s| scope_label(*s).to_string()).collect(),
        };
        if c.iter().sum::<u32>() > 0 {
            used.push(row);
        } else {
            unused.push(row);
        }
    }
    used.sort_by(|a, b| {
        (b.regular + b.selection + b.combo)
            .cmp(&(a.regular + a.selection + a.combo))
            .then_with(|| a.name.cmp(&b.name))
    });
    unused.sort_by(|a, b| a.category.cmp(&b.category).then_with(|| a.name.cmp(&b.name)));
    Ok(OperatorAudit {
        quarter,
        since,
        alphas,
        used,
        unused,
    })
}

/// Days since 1970-01-01, today (UTC).
pub fn today() -> i32 {
    (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
        / 86_400) as i32
}
