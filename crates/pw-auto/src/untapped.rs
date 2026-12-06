//! The Untapped Fields finder: fields few researchers use (none, for virgin fields) whose coverage
//! and history are good enough to trade on, ranked by the quality your own record expects of them,
//! spread over datasets and categories, and with the other regions each one is listed in.
//!
//! Candidates: at most `max_users` researchers (`virgin_only`: no alpha uses it at all), coverage
//! and history (date coverage) at or above their floors, not a bookkeeping field (ids, timestamps,
//! update flags, sequence numbers…), matrix fields first. The expected quality starts from your
//! record in this market (the dataset's score, else its category's, shrunk toward the market's
//! average), then adds a crowding bonus that decays with users, and coverage and history above
//! their floors. A field your record knows nothing about starts at the market's average. The top
//! ones are worth a probe (a quick dossier in two simulations) before a ladder spends more.

use std::collections::{BTreeMap, HashMap, HashSet};

use pw_store::Store;
use pw_store::catalog::{FinderRow, ScopeKey};
use serde::{Deserialize, Serialize};

/// What to look for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FinderRequest {
    pub instrument_type: String,
    pub region: String,
    pub delay: u8,
    pub universe: String,
    /// At most this many researchers use it (`None`: any).
    pub max_users: Option<i64>,
    /// No alpha uses it at all.
    pub virgin_only: bool,
    pub min_coverage: f64,
    /// History: the share of dates with data.
    pub min_history: f64,
    /// Field types to include (`MATRIX`, `VECTOR`).
    pub kinds: Vec<String>,
    /// Only these datasets or categories (empty: any).
    pub datasets: Vec<String>,
    pub categories: Vec<String>,
    /// At least this value score for the field's dataset (`None`: any).
    pub min_value_score: Option<f64>,
    /// How many to return.
    pub count: usize,
    /// Spread the result over datasets, categories, types and history bands (round-robin, best
    /// first in each), instead of the best overall.
    pub stratify: bool,
}

impl Default for FinderRequest {
    fn default() -> Self {
        Self {
            instrument_type: "EQUITY".into(),
            region: String::new(),
            delay: 1,
            universe: String::new(),
            max_users: Some(10),
            virgin_only: false,
            min_coverage: 0.7,
            min_history: 0.8,
            kinds: vec!["MATRIX".into(), "VECTOR".into()],
            datasets: Vec::new(),
            categories: Vec::new(),
            min_value_score: None,
            count: 30,
            stratify: true,
        }
    }
}

/// One field found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundField {
    pub id: String,
    pub kind: String,
    pub dataset_id: Option<String>,
    pub category: Option<String>,
    pub description: Option<String>,
    pub coverage: Option<f64>,
    pub history: Option<f64>,
    pub users: Option<i64>,
    pub alphas: Option<i64>,
    /// BRAIN's value score of its dataset in this scope.
    pub value_score: Option<f64>,
    /// Expected quality (a fitness-like number; higher is better).
    pub expected: f64,
    /// What the expectation is made of.
    pub why: Vec<String>,
    /// Other regions (same delay) that list it: the same idea can be simulated in each.
    pub regions: Vec<String>,
}

/// What the finder found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub scope: String,
    pub fields: Vec<FoundField>,
    /// Fields in the scope.
    pub considered: usize,
    /// Fields that passed every filter (before the count).
    pub eligible: usize,
    /// Why the others were left out, with how many.
    pub left_out: BTreeMap<String, usize>,
    /// Whether your record in this market informed the ranking, and from how many alphas.
    pub record_alphas: u32,
    pub notes: Vec<String>,
}

/// Descriptions of fields that are not data to trade on.
const NOT_A_SIGNAL: &[&str] = &[
    "not a signal",
    "not intended as a signal",
    "not a trading signal",
    "bookkeeping",
    "internal sequence",
    "internal use",
    "internal logging",
    "sequence logging",
    "record id",
    "record number",
    "identifier",
    "unique id",
    "timestamp",
    "row number",
    "version number",
    "update flag",
    "update indicator",
    "data updated",
    "data was updated",
    "flag of an update",
    "flag for an update",
];
/// Id parts of fields that are not data to trade on.
const NOT_A_SIGNAL_ID: &[&str] = &[
    "update_flag",
    "updated_flag",
    "record_id",
    "row_id",
    "seq_no",
    "sequence_no",
];
/// Id parts of label fields (they group, they are not data).
const LABEL_ID: &[&str] = &["cluster", "grouping", "_group_", "bucket"];

/// Why a field is bookkeeping rather than data, when it is.
pub fn not_a_signal(id: &str, description: Option<&str>) -> Option<&'static str> {
    let d = description.unwrap_or_default().to_ascii_lowercase();
    if NOT_A_SIGNAL.iter().any(|p| d.contains(p)) {
        return Some("its description says it is bookkeeping, not data to trade on");
    }
    let low = id.to_ascii_lowercase();
    if NOT_A_SIGNAL_ID.iter().any(|p| low.contains(p)) {
        return Some("an id, a sequence number or an update flag");
    }
    if LABEL_ID.iter().any(|p| low.contains(p)) {
        return Some("a label that groups, not data");
    }
    None
}

fn history_band(h: Option<f64>) -> &'static str {
    match h {
        Some(h) if h >= 0.9 => "90",
        Some(h) if h >= 0.8 => "80",
        Some(h) if h >= 0.6 => "60",
        Some(_) => "lt60",
        None => "?",
    }
}

/// The expected quality of a field, and why.
pub fn expect(
    f: &FinderRow,
    market: Option<&crate::record::MarketRecord>,
    req: &FinderRequest,
) -> (f64, Vec<String>) {
    let mut why = Vec::new();
    let prior = market.map(|m| m.prior).unwrap_or(1.0);
    let base = match market.and_then(|m| m.score_of(f.dataset_id.as_deref(), f.category.as_deref())) {
        Some((score, n)) => {
            why.push(format!(
                "your record with {} here: {score:.2} over {n} alpha(s)",
                f.dataset_id
                    .as_deref()
                    .or(f.category.as_deref())
                    .unwrap_or("this data")
            ));
            score
        }
        None => {
            why.push(if market.is_some() {
                format!("not in your record here: the market's average {prior:.2}")
            } else {
                "no record in this market yet: a neutral start".to_string()
            });
            prior
        }
    };
    let users = f.user_count.unwrap_or(0).max(0) as f64;
    let crowd = 0.6 / (1.0 + users / 5.0);
    why.push(match f.user_count {
        Some(0) => "nobody uses it yet".to_string(),
        Some(u) => format!("{u} researcher(s) use it"),
        None => "researchers using it: unknown".to_string(),
    });
    let cov = f.coverage.map_or(0.0, |c| (c - req.min_coverage).max(0.0));
    let hist = f.date_coverage.map_or(0.0, |h| (h - req.min_history).max(0.0));
    if let Some(c) = f.coverage {
        why.push(format!("coverage {:.0}%", c * 100.0));
    }
    if let Some(h) = f.date_coverage {
        why.push(format!("history {:.0}%", h * 100.0));
    }
    let matrix = if f.kind.eq_ignore_ascii_case("MATRIX") {
        0.1
    } else {
        0.0
    };
    (base + crowd + 0.5 * cov + 0.3 * hist + matrix, why)
}

/// The finder.
pub fn find(store: &Store, req: &FinderRequest) -> pw_store::Result<Found> {
    let scope = ScopeKey::new(&req.instrument_type, &req.region, req.delay, &req.universe);
    let rows = store.finder_fields(&scope)?;
    let record = crate::record::record(
        store,
        &crate::record::RecordRequest {
            region: Some(req.region.clone()),
            delay: Some(req.delay),
            universe: Some(req.universe.clone()),
            ..crate::record::RecordRequest::default()
        },
    )?;
    let market = record.markets.into_iter().find(|m| {
        m.region.eq_ignore_ascii_case(&req.region)
            && m.delay == req.delay
            && m.universe.eq_ignore_ascii_case(&req.universe)
            && m.instrument_type.eq_ignore_ascii_case(&req.instrument_type)
    });
    let considered = rows.len();
    let mut left_out: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = |why: &str| *left_out.entry(why.to_string()).or_default() += 1;
    let within = |list: &[String], v: Option<&str>| {
        list.is_empty() || v.is_some_and(|v| list.iter().any(|x| x.eq_ignore_ascii_case(v)))
    };
    let mut eligible: Vec<FoundField> = Vec::new();
    for f in &rows {
        if !req.kinds.is_empty() && !req.kinds.iter().any(|k| k.eq_ignore_ascii_case(&f.kind)) {
            out("not a type asked for (groups are labels)");
            continue;
        }
        if !within(&req.datasets, f.dataset_id.as_deref()) || !within(&req.categories, f.category.as_deref())
        {
            out("another dataset or category");
            continue;
        }
        if req.virgin_only && f.alpha_count != Some(0) {
            out("used by some alpha already (virgin only)");
            continue;
        }
        if let Some(max) = req.max_users
            && f.user_count.is_none_or(|u| u > max)
        {
            out("too many researchers use it, or unknown");
            continue;
        }
        if f.coverage.is_none_or(|c| c < req.min_coverage) {
            out("coverage under the floor");
            continue;
        }
        if req.min_history > 0.0 && f.date_coverage.is_none_or(|h| h < req.min_history) {
            out("history under the floor");
            continue;
        }
        if let Some(why) = not_a_signal(&f.id, f.description.as_deref()) {
            out(why);
            continue;
        }
        if let Some(v) = req.min_value_score
            && f.value_score.is_none_or(|s| s < v)
        {
            out("its dataset's value score is under the floor");
            continue;
        }
        let (expected, why) = expect(f, market.as_ref(), req);
        eligible.push(FoundField {
            id: f.id.clone(),
            kind: f.kind.clone(),
            dataset_id: f.dataset_id.clone(),
            category: f.category.clone(),
            description: f.description.clone(),
            coverage: f.coverage,
            history: f.date_coverage,
            users: f.user_count,
            alphas: f.alpha_count,
            value_score: f.value_score,
            expected,
            why,
            regions: Vec::new(),
        });
    }
    // Best first; matrix fields before vector ones at equal expectation.
    eligible.sort_by(|a, b| {
        b.expected
            .total_cmp(&a.expected)
            .then_with(|| {
                (!a.kind.eq_ignore_ascii_case("MATRIX")).cmp(&!b.kind.eq_ignore_ascii_case("MATRIX"))
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    let n_eligible = eligible.len();
    let want = req.count.clamp(1, 500);
    let mut picked: Vec<FoundField> = if req.stratify {
        // Round-robin over strata (dataset, category, type, history band), best first in each, the
        // strata in the order of their best field.
        let mut strata: Vec<(String, Vec<FoundField>)> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for f in eligible {
            let key = format!(
                "{}|{}|{}|{}",
                f.dataset_id.as_deref().unwrap_or(""),
                f.category.as_deref().unwrap_or(""),
                f.kind,
                history_band(f.history)
            );
            match at.get(&key) {
                Some(i) => strata[*i].1.push(f),
                None => {
                    at.insert(key.clone(), strata.len());
                    strata.push((key, vec![f]));
                }
            }
        }
        for s in &mut strata {
            s.1.reverse(); // pop from the end: best first
        }
        let mut v = Vec::new();
        while v.len() < want && strata.iter().any(|s| !s.1.is_empty()) {
            for s in &mut strata {
                if let Some(f) = s.1.pop() {
                    v.push(f);
                    if v.len() >= want {
                        break;
                    }
                }
            }
        }
        v
    } else {
        eligible.into_iter().take(want).collect()
    };
    let ids: Vec<String> = picked.iter().map(|f| f.id.clone()).collect();
    let regions = store.field_regions(&ids, &req.instrument_type, req.delay)?;
    for f in &mut picked {
        f.regions = regions
            .get(&f.id)
            .map(|r| {
                r.iter()
                    .filter(|x| !x.eq_ignore_ascii_case(&req.region))
                    .cloned()
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect()
            })
            .unwrap_or_default();
        f.regions.sort();
    }
    let mut notes = Vec::new();
    if considered == 0 {
        notes.push(format!(
            "no fields stored for {} {} D{} {}: sync its catalog on the Data screen",
            req.instrument_type, req.region, req.delay, req.universe
        ));
    } else if n_eligible == 0 {
        notes.push(
            "no field passes these filters: allow more researchers, or lower the coverage or history floor"
                .into(),
        );
    }
    if market.is_none() && considered > 0 {
        notes.push(
            "your record has no submitted alphas in this market yet: fields are ranked by crowding, coverage and history"
                .into(),
        );
    }
    Ok(Found {
        scope: format!(
            "{} {} D{} {}",
            req.instrument_type, req.region, req.delay, req.universe
        ),
        fields: picked,
        considered,
        eligible: n_eligible,
        left_out,
        record_alphas: market.as_ref().map_or(0, |m| m.alphas),
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookkeeping_fields_are_not_data() {
        assert!(not_a_signal("fnd_x", Some("Internal sequence logging number")).is_some());
        assert!(not_a_signal("anl_update_flag_q", None).is_some());
        assert!(not_a_signal("mdl_cluster_7", None).is_some());
        assert!(not_a_signal("fnd6_sales", Some("Net sales for the quarter")).is_none());
    }

    #[test]
    fn fewer_users_and_better_history_rank_higher_without_a_record() {
        let row = |id: &str, users: i64, cov: f64, hist: f64| FinderRow {
            id: id.into(),
            kind: "MATRIX".into(),
            description: None,
            dataset_id: Some("d".into()),
            category: Some("c".into()),
            coverage: Some(cov),
            date_coverage: Some(hist),
            user_count: Some(users),
            alpha_count: Some(users * 3),
            value_score: None,
        };
        let req = FinderRequest::default();
        let (virgin, why) = expect(&row("a", 0, 0.95, 0.95), None, &req);
        let (crowded, _) = expect(&row("b", 40, 0.95, 0.95), None, &req);
        let (patchy, _) = expect(&row("c", 0, 0.72, 0.81), None, &req);
        assert!(virgin > crowded && virgin > patchy, "{virgin} {crowded} {patchy}");
        assert!(why.iter().any(|w| w.contains("nobody uses it")));
    }
}
