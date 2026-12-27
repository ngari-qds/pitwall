//! The operator audit for a quarter: which of the account's operators your alphas submitted this
//! quarter use (regular alphas, SuperAlpha selections and combos), and which you have not used yet.
//! Genius counts distinct operators, so the Operator Ladder can prefer the unused ones.

use std::collections::{BTreeMap, BTreeSet};

use pw_fx::MemoryCatalog;
use pw_fx::catalog::Scope;
use pw_store::Store;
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
    pub unreadable_alphas: u32,
    pub synced_at: Option<i64>,
    pub complete: bool,
    pub used: Vec<AuditedOperator>,
    /// Operators the account may use that no alpha submitted this quarter uses, by category.
    pub unused: Vec<AuditedOperator>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperatorSubmission {
    pub alpha_id: String,
    pub date: String,
    pub parts: Vec<&'static str>,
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
    quarter_snapshot(store, catalog, today, false)
}

/// Last available day in a requested calendar quarter. The active quarter ends today.
pub fn quarter_end(label: &str, today: i32) -> pw_store::Result<i32> {
    let invalid = || pw_store::StoreError::Invalid("Choose a past or current quarter in YYYYQn format".into());
    let (year, quarter) = label.split_once('Q').ok_or_else(invalid)?;
    let year = year.parse::<i32>().ok().filter(|y| (1970..=9998).contains(y) && label.len() == 6).ok_or_else(invalid)?;
    let quarter = quarter.parse::<i32>().ok().filter(|q| (1..=4).contains(q)).ok_or_else(invalid)?;
    let date = |year, month| pw_store::series::day_number(&format!("{year:04}-{month:02}-01")).ok_or_else(invalid);
    let first = date(year, (quarter - 1) * 3 + 1)?;
    if first > today {
        return Err(invalid());
    }
    let next = if quarter == 4 { date(year + 1, 1)? } else { date(year, quarter * 3 + 1)? };
    Ok(today.min(next - 1))
}

pub fn quarter_history(store: &Store, label: &str) -> pw_store::Result<OperatorAudit> {
    let today = today();
    let day = quarter_end(label, today)?;
    let catalog = crate::catalog::compiler_catalog(store)?.unwrap_or_default();
    quarter_snapshot(store, &catalog, day, label != pw_store::intel::quarter_of(today).0)
}

fn alpha_parts(alpha: &pw_store::intel::QuarterAlpha) -> [Option<&str>; 3] {
    if alpha.is_super() {
        [None, alpha.selection.as_deref(), alpha.combo.as_deref()]
    } else if alpha.is_python() {
        [None, None, None]
    } else {
        [alpha.code.as_deref(), None, None]
    }
}

pub fn operator_submissions(store: &Store, label: &str, operator: &str) -> pw_store::Result<Vec<OperatorSubmission>> {
    let day = quarter_end(label, today())?;
    let name = operator.trim().to_ascii_lowercase();
    let mut matches: Vec<_> = store.quarter_alphas(day)?.into_iter().filter_map(|alpha| {
        let parts: Vec<_> = alpha_parts(&alpha).into_iter().zip(["Regular", "Selection", "Combo"])
            .filter(|(code, _)| code.and_then(pw_store::catalog::checked_operators_in).is_some_and(|ops| ops.contains(&name)))
            .map(|(_, part)| part).collect();
        (!parts.is_empty()).then(|| OperatorSubmission {
            alpha_id: alpha.id, date: pw_store::series::date_string(alpha.submitted_on), parts,
        })
    }).collect();
    matches.sort_unstable_by(|a, b| b.date.cmp(&a.date).then_with(|| a.alpha_id.cmp(&b.alpha_id)));
    Ok(matches)
}

fn quarter_snapshot(store: &Store, catalog: &MemoryCatalog, today: i32, historical: bool) -> pw_store::Result<OperatorAudit> {
    let (quarter, since) = pw_store::intel::quarter_of(today);
    let rows = store.quarter_alphas(today)?;
    let sync = store.quarter_operator_sync()?.filter(|sync| sync.quarter == quarter);
    let synced_at = sync.as_ref().map(|sync| sync.fetched_at);
    let mut counts: BTreeMap<String, [u32; 3]> = BTreeMap::new();
    let alphas = rows.len() as u32;
    let mut unreadable_alphas = sync.as_ref().map_or(0, |s| s.unknown_submission_dates as u32);
    for a in &rows {
        let mut bump = |code: Option<&str>, slot: usize| {
            let Some(ops) = code.and_then(pw_store::catalog::checked_operators_in) else { return false };
            for op in ops {
                counts.entry(op).or_default()[slot] += 1;
            }
            true
        };
        let [regular, selection, combo] = alpha_parts(a);
        let readable = if a.is_super() {
            let selection = bump(selection, 1);
            let combo = bump(combo, 2);
            selection && combo
        } else {
            bump(regular, 0)
        };
        unreadable_alphas += u32::from(!readable);
    }
    let complete = !historical && unreadable_alphas == 0
        && synced_at.is_some_and(|at| pw_store::now_ms().saturating_sub(at) < 86_400_000);
    let mut used = Vec::new();
    let mut unused = Vec::new();
    let mut names: Vec<&String> = catalog.operators.keys().collect();
    names.sort();
    for name in names {
        if catalog.withheld.contains_key(name) {
            continue;
        }
        let info = &catalog.operators[name];
        let c = counts.remove(&name.to_ascii_lowercase()).unwrap_or_default();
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
        } else if complete {
            unused.push(row);
        }
    }
    if historical {
        used.extend(counts.into_iter().map(|(name, [regular, selection, combo])| AuditedOperator {
            name, category: None, regular, selection, combo, scopes: Vec::new(),
        }));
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
        unreadable_alphas,
        synced_at,
        complete,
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

#[cfg(test)]
mod tests {
    use super::*;
    use pw_fx::catalog::OperatorInfo;
    use serde_json::json;

    #[test]
    fn historical_quarters_use_submission_dates_and_ast_parts() {
        let store = Store::open_in_memory().unwrap();
        let day = pw_store::series::day_number("2021-04-16").unwrap();
        assert_eq!(pw_store::series::date_string(quarter_end("2021Q1", day).unwrap()), "2021-03-31");
        assert_eq!(quarter_end("2021Q2", day).unwrap(), day);
        assert!(quarter_end("2021Q3", day).is_err());
        assert!(quarter_end("2021Q9", day).is_err());
        for raw in [
            json!({"id":"r1","dateCreated":"2020-01-01", "dateSubmitted":"2021-03-31", "regular":{"code":"rank(rank(close))"}}),
            json!({"id":"s1","type":"SUPER","dateSubmitted":"2021-02-03","selection":{"code":"rank(sharpe)"},"combo":{"code":"rank(returns)"}}),
            json!({"id":"r2","dateCreated":"2021-03-31","dateSubmitted":"2021-04-01","regular":{"code":"rank(close)"}}),
        ] {
            let alpha = serde_json::from_value(raw).unwrap();
            store.upsert_alpha(&alpha, None).unwrap();
        }
        let audit = quarter_history(&store, "2021Q1").unwrap();
        let rank = audit.used.iter().find(|row| row.name == "rank").unwrap();
        assert_eq!((rank.regular, rank.selection, rank.combo), (1, 1, 1));
        assert!(!audit.complete);
        assert!(audit.unused.is_empty());
        let rows = operator_submissions(&store, "2021Q1", "Rank").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].alpha_id, "r1");
        assert_eq!(rows[1].parts, ["Selection", "Combo"]);
    }

    #[test]
    fn unused_requires_complete_current_quarter_inventory() {
        let store = Store::open_in_memory().unwrap();
        let day = pw_store::series::day_number("2026-12-17").unwrap();
        let mut catalog = MemoryCatalog::default();
        for name in ["rank", "divide", "abs", "log", "sign"] {
            catalog.add_operator(OperatorInfo {
                name: name.to_string(), scopes: vec![Scope::Regular], category: None,
                signature: None,
            });
        }
        for value in [
            json!({"id":"old-created", "status":"DECOMMISSIONED", "dateCreated":"2020-01-01", "dateSubmitted":"2026-10-01T01:00:00Z", "regular":{"code":"signal = rank(close / open);"}}),
            json!({"id":"hidden-super", "type":"SUPER", "dateSubmitted":"2026-12-17", "selection":{"code":"abs(sharpe)"}, "combo":{"code":"log(1 + 2)"}}),
            json!({"id":"prior", "dateSubmitted":"2026-09-30", "regular":{"code":"sign(close)"}}),
            json!({"id":"future", "dateSubmitted":"2026-12-18", "regular":{"code":"sign(close)"}}),
        ] {
            store.upsert_alpha(&serde_json::from_value(value).unwrap(), None).unwrap();
        }
        let partial = quarter(&store, &catalog, day).unwrap();
        assert!(!partial.complete && partial.unused.is_empty());
        store.set_meta(pw_store::intel::QUARTER_OPERATORS_SYNC, &serde_json::to_string(&pw_store::intel::QuarterOperatorSync {
            quarter: "2026Q4".into(), fetched_at: pw_store::now_ms(), unknown_submission_dates: 0, evidence: Vec::new(),
        }).unwrap()).unwrap();
        let audit = quarter(&store, &catalog, day).unwrap();
        assert_eq!(audit.alphas, 2);
        assert_eq!(audit.used.len(), 4);
        assert_eq!(audit.unused_names(), BTreeSet::from(["sign".into()]));
        store.upsert_alpha(&serde_json::from_value(json!({"id":"broken", "dateSubmitted":"2026-12-17", "regular":{"code":"rank("}})).unwrap(), None).unwrap();
        let partial = quarter(&store, &catalog, day).unwrap();
        assert_eq!(partial.unreadable_alphas, 1);
        assert!(partial.unused_names().is_empty());
    }
}
