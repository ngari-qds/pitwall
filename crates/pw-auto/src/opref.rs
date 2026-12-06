//! The reference catalog of BRAIN's operators, bundled with Pitwall (`data/operators.csv`: every
//! operator with its category, scopes, definition, description, documentation page and level).
//!
//! It is a reference, not the account's access: what this account may use is what BRAIN's operator
//! list sends for it (synced into the store). The reference gives every operator its usage rules
//! ([`crate::oprules`]) and lets the Operators screen show the ones your account does not have.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Serialize;

const CSV: &str = include_str!("../data/operators.csv");

/// One operator of the reference catalog, its scopes merged.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefOperator {
    pub name: String,
    pub category: String,
    /// `REGULAR`, `COMBO`, `SELECTION`.
    pub scopes: Vec<String>,
    pub definition: String,
    pub description: String,
    pub documentation: Option<String>,
    /// `ALL` when BRAIN opens it to every account; empty otherwise.
    pub level: Option<String>,
}

/// Rows of a CSV text (RFC 4180: quoted fields, doubled quotes, newlines inside quotes).
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                if row.iter().any(|f| !f.is_empty()) {
                    rows.push(std::mem::take(&mut row));
                } else {
                    row.clear();
                }
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// The reference catalog, by name.
pub fn reference() -> &'static BTreeMap<String, RefOperator> {
    static CELL: OnceLock<BTreeMap<String, RefOperator>> = OnceLock::new();
    CELL.get_or_init(|| {
        let rows = parse_csv(CSV);
        let mut out: BTreeMap<String, RefOperator> = BTreeMap::new();
        let Some((head, body)) = rows.split_first() else {
            return out;
        };
        let col = |n: &str| head.iter().position(|h| h.trim().eq_ignore_ascii_case(n));
        let (Some(name), Some(cat), Some(scope), Some(def), Some(desc)) = (
            col("name"),
            col("category"),
            col("scope"),
            col("definition"),
            col("description"),
        ) else {
            return out;
        };
        let (doc, level) = (col("documentation"), col("level"));
        for r in body {
            let get = |i: usize| r.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
            let n = get(name);
            if n.is_empty() {
                continue;
            }
            let e = out.entry(n.clone()).or_insert_with(|| RefOperator {
                name: n.clone(),
                category: get(cat),
                scopes: Vec::new(),
                definition: get(def),
                description: get(desc),
                documentation: doc.map(get).filter(|s| !s.is_empty()),
                level: level.map(get).filter(|s| !s.is_empty()),
            });
            let s = get(scope).to_ascii_uppercase();
            if !s.is_empty() && !e.scopes.contains(&s) {
                e.scopes.push(s);
            }
            if e.level.is_none() {
                e.level = level.map(get).filter(|s| !s.is_empty());
            }
        }
        out
    })
}

/// The reference's regular-alpha operators.
pub fn regular() -> impl Iterator<Item = &'static RefOperator> {
    reference()
        .values()
        .filter(|o| o.scopes.iter().any(|s| s == "REGULAR"))
}

/// Operators Pitwall never puts in a new alpha, whatever the account may use — a research choice, not
/// an access limit. They still parse and translate, so existing alphas that use them keep working;
/// only generation (the Ladder, Invent, genetic engineering, decorrelation wraps) never selects them.
pub const BLACKLIST: &[&str] = &["ts_decay_linear"];

/// Whether an operator is blacklisted from alpha creation (see [`BLACKLIST`]).
pub fn blacklisted(name: &str) -> bool {
    BLACKLIST.iter().any(|b| b.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_catalog_reads_whole() {
        let r = reference();
        assert_eq!(r.len(), 186, "distinct operators");
        assert_eq!(regular().count(), 167, "regular operators");
        let add = &r["add"];
        assert_eq!(add.category, "Arithmetic");
        assert!(add.scopes.contains(&"COMBO".to_string()) && add.scopes.contains(&"REGULAR".to_string()));
        assert!(add.definition.starts_with("add(x, y, filter = false)"));
        // A definition with a line break inside its quotes stays one operator.
        assert!(
            r["bucket"].definition.contains("buckets"),
            "{}",
            r["bucket"].definition
        );
        assert_eq!(
            parse_csv("a,\"b,\"\"c\"\"\"\n1,2\n"),
            vec![
                vec!["a".to_string(), "b,\"c\"".into()],
                vec!["1".into(), "2".into()]
            ]
        );
    }

    #[test]
    fn blacklisted_operators_are_never_generated_but_still_exist() {
        // The blacklist never puts an operator in a new alpha, whatever the account's access.
        assert!(blacklisted("ts_decay_linear"));
        assert!(blacklisted("TS_DECAY_LINEAR"), "case-insensitive");
        assert!(!blacklisted("ts_mean"));
        // Blacklisted operators remain in the reference so existing alphas still parse and translate.
        for b in BLACKLIST {
            assert!(reference().contains_key(*b), "{b} dropped from the reference");
        }
    }
}
