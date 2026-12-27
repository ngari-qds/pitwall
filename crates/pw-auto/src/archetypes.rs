//! Templates (archetypes) and their rendering. A new system has none: you write them in the
//! Template Studio or Pitwall learns them from your survivors. [`builtin`] is a set of examples
//! for tests and for trying the engine by hand, never added to a database by Pitwall.
//!
//! An archetype is an idea with an economic rationale and a template whose slots are typed:
//! `{f1}`, `{f2}` data fields; `{w}`, `{w2}` windows from the canonical grid; `{g}` a grouping. The
//! structure class fixes how the fields relate: one field, two fields from one dataset, or two
//! fields from different datasets spanning at most two categories. The library is written for
//! Pitwall; you can add your own archetypes, which are versioned like these.

use std::collections::BTreeMap;

use pw_store::knowledge::Archetype;
use serde_json::json;

/// BRAIN-friendly lookbacks (about a week, two weeks, a month, two months, a quarter, half a year,
/// a year). Refinement looks for plateaus across neighbours on this grid, never fine tuning.
pub const CANONICAL_WINDOWS: [u32; 7] = [5, 10, 21, 42, 63, 126, 252];
pub const GROUPS: [&str; 3] = ["industry", "subindustry", "sector"];

struct Def {
    id: &'static str,
    name: &'static str,
    template: &'static str,
    structure: &'static str,
    windows: &'static [u32],
    sign: i64,
    horizon: &'static str,
    categories: &'static [&'static str],
    rationale: &'static str,
}

const LIBRARY: &[Def] = &[
    Def {
        id: "sf-smoothed-acceleration",
        name: "Smoothed trend change",
        template: "rank(ts_delta(ts_mean({f1}, {w}), {w}))",
        structure: "singleField",
        windows: &[5, 21, 63],
        sign: 1,
        horizon: "medium",
        categories: &[],
        rationale: "Smooth noisy measurements before comparing how quickly their trend is changing across instruments.",
    },
    // ── Single field ──
    Def {
        id: "sf-lagged-innovation",
        name: "Surprise versus prior history",
        template: crate::grammar::LAGGED_INNOVATION,
        structure: "singleField",
        windows: &[21, 63, 126],
        sign: 1,
        horizon: "medium",
        categories: &[],
        rationale: "Rank new information against the level and dispersion known through the preceding observation.",
    },
    Def {
        id: "xd-bounded-relative-gap",
        name: "Bounded relative gap",
        template: "(rank({f1}) - rank({f2})) / (abs(rank({f1})) + abs(rank({f2})) + 0.0001)",
        structure: "crossDataset",
        windows: &[],
        sign: 1,
        horizon: "medium",
        categories: &[],
        rationale: "Compare two information sources after ranking them, using a symmetric denominator to control the scale of their disagreement.",
    },
    Def {
        id: "sf-reversal",
        name: "Short-term reversal",
        template: "-rank(ts_delta({f1}, {w}))",
        structure: "singleField",
        windows: &[5, 10, 21],
        sign: 1,
        horizon: "fast",
        categories: &[],
        rationale: "Short-term moves in a quantity often overshoot as liquidity-demanding traders push it; those who supply liquidity are paid when it partly reverts.",
    },
    Def {
        id: "sf-drift",
        name: "Slow information drift",
        template: "rank(ts_delta({f1}, {w}))",
        structure: "singleField",
        windows: &[21, 42, 63],
        sign: 1,
        horizon: "medium",
        categories: &["fundamental", "analyst", "model", "sentiment"],
        rationale: "Investors underreact to gradual changes in slow-moving information (revisions, fundamentals), so changes tend to continue.",
    },
    Def {
        id: "sf-own-history",
        name: "Extreme versus own history",
        template: "-ts_zscore({f1}, {w})",
        structure: "singleField",
        windows: &[63, 126, 252],
        sign: 1,
        horizon: "medium",
        categories: &[],
        rationale: "A value far from its own history is more likely to be temporary than permanent, so the extreme tends to fade.",
    },
    Def {
        id: "sf-peer-relative",
        name: "Relative to peers",
        template: "group_rank({f1}, {g})",
        structure: "singleField",
        windows: &[],
        sign: 1,
        horizon: "slow",
        categories: &["fundamental", "analyst", "model"],
        rationale: "Comparing a company with its industry peers removes common shocks and isolates firm-specific mispricing.",
    },
    Def {
        id: "sf-smoothed-level",
        name: "Persistent level",
        template: "rank(ts_mean({f1}, {w}))",
        structure: "singleField",
        windows: &[21, 63, 126],
        sign: 1,
        horizon: "slow",
        categories: &["fundamental", "model", "analyst"],
        rationale: "A characteristic that is persistently high (quality, profitability) carries a premium; smoothing removes noise and lowers turnover.",
    },
    Def {
        id: "sf-range-position",
        name: "Position in its recent range",
        template: "-ts_rank({f1}, {w})",
        structure: "singleField",
        windows: &[10, 21, 63],
        sign: 1,
        horizon: "fast",
        categories: &["pv", "sentiment"],
        rationale: "Near the top of its recent range a crowded quantity is more likely to fall back than to keep rising.",
    },
    Def {
        id: "sf-gap-to-average",
        name: "Gap to moving average",
        template: "-rank(ts_av_diff({f1}, {w}))",
        structure: "singleField",
        windows: &[10, 21, 42],
        sign: 1,
        horizon: "fast",
        categories: &["pv"],
        rationale: "A gap between a value and its moving average reflects temporary pressure that tends to close.",
    },
    // ── Single dataset, two fields ──
    Def {
        id: "sd-ratio",
        name: "Ratio of related quantities",
        template: "rank({f1} / {f2})",
        structure: "singleDataset",
        windows: &[],
        sign: 1,
        horizon: "slow",
        categories: &["fundamental", "analyst"],
        rationale: "Scaling one quantity by a related one from the same source (earnings by assets, estimates by price) makes companies comparable and reveals efficiency or value.",
    },
    Def {
        id: "sd-divergence",
        name: "Divergence of two related measures",
        template: "rank(ts_delta({f1}, {w}) - ts_delta({f2}, {w}))",
        structure: "singleDataset",
        windows: &[21, 63],
        sign: 1,
        horizon: "medium",
        categories: &[],
        rationale: "When two measures from the same source usually move together, one pulling ahead signals news the market has not yet priced.",
    },
    Def {
        id: "sd-agreement",
        name: "Two signals that agree",
        template: "rank({f1}) * rank({f2})",
        structure: "singleDataset",
        windows: &[],
        sign: 1,
        horizon: "slow",
        categories: &["fundamental", "analyst", "model"],
        rationale: "Two different measures from one dataset pointing the same way are less likely to be noise than either one alone.",
    },
    Def {
        id: "sd-decoupling",
        name: "Broken co-movement",
        template: "-ts_corr({f1}, {f2}, {w})",
        structure: "singleDataset",
        windows: &[21, 63],
        sign: 1,
        horizon: "medium",
        categories: &["pv"],
        rationale: "When two quantities that normally co-move decouple, the relationship tends to reassert itself, rewarding the side that lagged.",
    },
    // ── Cross-dataset, two fields, at most two categories ──
    Def {
        id: "cd-confirmed",
        name: "Signal confirmed by a second source",
        template: "rank({f1}) * rank(ts_mean({f2}, {w}))",
        structure: "crossDataset",
        windows: &[21, 63],
        sign: 1,
        horizon: "medium",
        categories: &[],
        rationale: "Independent sources that agree carry more information than either alone; the second source confirms the first.",
    },
    Def {
        id: "cd-disagreement",
        name: "Disagreement between sources",
        template: "rank(ts_zscore({f1}, {w})) - rank(ts_zscore({f2}, {w}))",
        structure: "crossDataset",
        windows: &[63, 126],
        sign: 1,
        horizon: "medium",
        categories: &[],
        rationale: "When one source has moved and an independent one has not, prices often follow the more informed source.",
    },
    Def {
        id: "cd-peer-blend",
        name: "Peer-relative blend of two sources",
        template: "group_rank({f1}, {g}) + group_rank({f2}, {g})",
        structure: "crossDataset",
        windows: &[],
        sign: 1,
        horizon: "slow",
        categories: &[],
        rationale: "Blending two genuinely independent sources, each compared within peers, diversifies the signal better than tuning either one.",
    },
    Def {
        id: "cd-conditioned-reversal",
        name: "Reversal conditioned on a second source",
        template: "-rank(ts_delta({f1}, {w})) * rank({f2})",
        structure: "crossDataset",
        windows: &[5, 10, 21],
        sign: 1,
        horizon: "fast",
        categories: &["pv"],
        rationale: "Short-term reversal is stronger where a second, slower source says the move was not justified by news.",
    },
];

/// Example templates (for tests and [`add_examples`]); Pitwall itself never adds them.
pub fn builtin() -> Vec<Archetype> {
    LIBRARY
        .iter()
        .map(|d| {
            let mut slots = BTreeMap::new();
            slots.insert("f1", json!({"type": "field", "kinds": ["MATRIX"]}));
            if d.template.contains("{f2}") {
                slots.insert("f2", json!({"type": "field", "kinds": ["MATRIX"]}));
            }
            if d.template.contains("{w}") {
                slots.insert("w", json!({"type": "window", "grid": d.windows}));
            }
            if d.template.contains("{g}") {
                slots.insert("g", json!({"type": "group", "choices": GROUPS}));
            }
            Archetype {
                id: d.id.into(),
                version: 1,
                name: d.name.into(),
                template: d.template.into(),
                slots: serde_json::to_value(slots).unwrap_or_default(),
                rationale: d.rationale.into(),
                expected_sign: Some(d.sign),
                horizon: Some(d.horizon.into()),
                structure: d.structure.into(),
                categories: d.categories.iter().map(|c| c.to_string()).collect(),
                builtin: true,
                enabled: true,
                deleted_at: None,
                created_at: 0,
                origin: "builtin".into(),
                learned_from: None,
            }
        })
        .collect()
}

/// Adds the example templates to a store. **Pitwall never calls this**: a new system starts with
/// no templates, and you write or learn every one. It exists for tests and for trying the engine
/// out by hand. Returns how many were added. Examples added on purpose stay: the one-time
/// retirement of older versions' built-ins is marked done first.
pub fn add_examples(store: &pw_store::Store) -> pw_store::Result<usize> {
    store.set_meta(RETIRED, "1")?;
    let mut n = 0;
    for a in builtin() {
        if store.seed_archetype(&a)? {
            n += 1;
        }
    }
    Ok(n)
}

/// Once per database: the built-in templates earlier versions added are removed where you never
/// used them, so every template in the library is one you wrote, ran or learned.
pub fn retire_builtins(store: &pw_store::Store) -> pw_store::Result<usize> {
    if store.meta(RETIRED)?.is_some() {
        return Ok(0);
    }
    let n = store.retire_unused_builtin_archetypes()?;
    store.set_meta(RETIRED, "1")?;
    Ok(n)
}

/// Meta key: the one-time retirement of built-in templates has run.
const RETIRED: &str = "archetypes.builtins.retired";

/// Fills `{slot}` placeholders.
pub fn render(template: &str, bindings: &BTreeMap<String, String>) -> String {
    let mut out = template.to_string();
    for (k, v) in bindings {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// The window grid an archetype allows (the canonical grid if it does not say).
pub fn windows_of(a: &Archetype) -> Vec<u32> {
    a.slots
        .get("w")
        .and_then(|w| w.get("grid"))
        .and_then(|g| g.as_array())
        .map(|g| {
            g.iter()
                .filter_map(|x| x.as_u64().map(|x| x as u32))
                .collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .unwrap_or_else(|| CANONICAL_WINDOWS.to_vec())
}

/// How many data fields an archetype's template takes.
pub fn field_slots(a: &Archetype) -> usize {
    ["{f1}", "{f2}"]
        .iter()
        .filter(|s| a.template.contains(*s))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_is_well_formed() {
        let lib = builtin();
        assert!(lib.len() >= 12);
        let ids: std::collections::HashSet<_> = lib.iter().map(|a| a.id.clone()).collect();
        assert_eq!(ids.len(), lib.len(), "unique ids");
        for a in &lib {
            let slots = field_slots(a);
            match a.structure.as_str() {
                "singleField" => assert_eq!(slots, 1, "{}", a.id),
                "singleDataset" | "crossDataset" => assert_eq!(slots, 2, "{}", a.id),
                other => panic!("{other}"),
            }
            assert!(
                windows_of(a).iter().all(|w| CANONICAL_WINDOWS.contains(w)),
                "{}",
                a.id
            );
            // Every template parses once its slots are filled.
            let mut b = BTreeMap::new();
            b.insert("f1".to_string(), "close".to_string());
            b.insert("f2".to_string(), "volume".to_string());
            b.insert("w".to_string(), "21".to_string());
            b.insert("g".to_string(), "industry".to_string());
            let code = render(&a.template, &b);
            assert!(pw_fx::canonical(&code).is_some(), "{}: {code}", a.id);
            assert!(a.rationale.len() > 60);
        }
    }
}
