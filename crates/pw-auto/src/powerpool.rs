//! The Power Pool picker: from your regular alphas in a region, keep the good performers (low
//! turnover, high returns, low drawdown, turnover in the same ballpark as returns, a moderate,
//! consistent in-sample record, a low production correlation), then pick the ones least correlated
//! with each other. Every mark is editable; the defaults are a friend's, from their own Power Pool
//! submissions. Nothing is submitted: the list is what to review.

use pw_store::Store;
use pw_store::alphas::AlphaFilter;
use serde::{Deserialize, Serialize};

/// The marks a Power Pool alpha clears. Returns, turnover and drawdown are fractions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Marks {
    pub region: String,
    pub delay: Option<u8>,
    pub max_turnover: f64,
    pub min_returns: f64,
    pub max_drawdown: f64,
    pub min_sharpe: f64,
    pub min_fitness: f64,
    /// Turnover between this many times the returns…
    pub turnover_to_returns_low: f64,
    /// …and this many.
    pub turnover_to_returns_high: f64,
    /// Production correlation (BRAIN's check), at most.
    pub max_prod_correlation: f64,
    /// Daily-PnL correlation with every alpha already picked, at most.
    pub max_pairwise: f64,
    /// Only alphas reading exactly one data field.
    pub single_field: bool,
    /// Also alphas already submitted and still active (decommissioned ones never count).
    pub include_submitted: bool,
    pub count: usize,
    pub ordering: PickOrder,
    pub require_overlap: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PickOrder {
    #[default]
    StrongestFirst,
    LowestAverage,
    LowestWorstPair,
}

impl Default for Marks {
    fn default() -> Self {
        Self {
            region: String::new(),
            delay: None,
            max_turnover: 0.2,
            min_returns: 0.08,
            max_drawdown: 0.05,
            min_sharpe: 1.25,
            min_fitness: 1.0,
            turnover_to_returns_low: 0.5,
            turnover_to_returns_high: 1.7,
            max_prod_correlation: 0.5,
            max_pairwise: 0.3,
            single_field: false,
            include_submitted: true,
            count: 20,
            ordering: PickOrder::StrongestFirst,
            require_overlap: false,
        }
    }
}

/// One alpha the picker looked at.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub alpha_id: String,
    pub name: Option<String>,
    pub code: Option<String>,
    pub universe: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    pub drawdown: Option<f64>,
    pub prod_correlation: Option<f64>,
    pub submitted: bool,
    /// Why it misses the marks; `None` for a good performer.
    pub fails: Option<String>,
    /// Its highest daily-PnL correlation with an alpha picked before it, when picked or turned
    /// away for it.
    pub max_correlation: Option<f64>,
    pub compared_with: Option<String>,
    pub shared_days: Option<usize>,
    pub picked: bool,
}

/// What the picker found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Picked {
    pub picked: Vec<Candidate>,
    /// Good performers turned away for correlating with one picked.
    pub correlated: Vec<Candidate>,
    /// Alphas missing a mark.
    pub missed: Vec<Candidate>,
    pub notes: Vec<String>,
}

/// The BRAIN tag that marks an alpha as chosen for the Power Pool.
pub const POWER_POOL_TAG: &str = "PowerPoolSelected";
/// The Power Pool wants at least this many tagged alphas in every region.
pub const TARGET: usize = 25;

/// One `PowerPoolSelected` alpha, evaluated: its marks, how alike it is to the others kept, and
/// whether to keep the tag or take it off.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tagged {
    pub alpha_id: String,
    pub name: Option<String>,
    pub code: Option<String>,
    pub universe: Option<String>,
    pub sharpe: Option<f64>,
    pub fitness: Option<f64>,
    pub turnover: Option<f64>,
    pub returns: Option<f64>,
    pub drawdown: Option<f64>,
    pub prod_correlation: Option<f64>,
    pub submitted: bool,
    /// Its highest absolute daily-PnL correlation with another tagged alpha kept.
    pub inner_correlation: Option<f64>,
    /// `keep` or `remove` (take the tag off).
    pub recommend: &'static str,
    /// Why.
    pub reason: String,
}

/// The review of a region's `PowerPoolSelected` alphas: which to keep, which to untag, and whether
/// the region holds the target number.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub region: String,
    pub alphas: Vec<Tagged>,
    pub keep: usize,
    pub remove: usize,
    pub target: usize,
    /// How many more good, distinct alphas the region needs to reach the target (0 when met).
    pub short_by: usize,
    /// Mean absolute pairwise correlation of the kept alphas (lower is a more diverse pool).
    pub mean_inner_correlation: Option<f64>,
    pub notes: Vec<String>,
}

/// Reviews the `PowerPoolSelected` alphas in a region: each is kept or recommended for untagging
/// (misses the marks, decommissioned, or too alike a better one already kept), and the region is
/// checked against the target of [`TARGET`]. Nothing is changed on BRAIN; the list is what to act on.
pub fn review(store: &Store, m: &Marks) -> pw_store::Result<Review> {
    let rows = store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        region: (!m.region.is_empty()).then(|| m.region.clone()),
        delay: m.delay.map(i64::from),
        tag: Some(POWER_POOL_TAG.into()),
        order: pw_store::alphas::AlphaOrder::SharpeDesc,
        limit: Some(5_000),
        ..AlphaFilter::default()
    })?;
    let mut alphas: Vec<Tagged> = Vec::new();
    let mut notes = Vec::new();
    let mut kept_series: Vec<pw_store::series::Series> = Vec::new();
    let mut keep = 0usize;
    let mut remove = 0usize;
    let mut without_pnl = 0usize;
    for r in rows {
        let decommissioned = r
            .status
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("DECOMMISSIONED"));
        let submitted = r.date_submitted.is_some()
            || r.status
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("ACTIVE"));
        let checks = store.alpha_checks(&r.alpha_id)?;
        let prod = checks
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case("PROD_CORRELATION"))
            .and_then(|c| c.value);
        let is = r.is.unwrap_or_default();
        let cand = Candidate {
            alpha_id: r.alpha_id.clone(),
            name: r.name.clone(),
            code: r.code.clone(),
            universe: r.universe.clone(),
            sharpe: is.sharpe,
            fitness: is.fitness,
            turnover: is.turnover,
            returns: is.returns,
            drawdown: is.drawdown,
            prod_correlation: prod,
            submitted,
            fails: None,
            max_correlation: None,
            compared_with: None,
            shared_days: None,
            picked: false,
        };
        let missed = fails(&cand, m);
        // How alike it is to the alphas already kept (best Sharpe first).
        let series = store.series(&r.alpha_id, pw_sync::pnl::PNL)?;
        if series.is_none() {
            without_pnl += 1;
        }
        let inner = series.as_ref().and_then(|s| {
            kept_series
                .iter()
                .filter_map(|o| pearson(s, o))
                .map(f64::abs)
                .fold(None, |a: Option<f64>, x| Some(a.map_or(x, |a| a.max(x))))
        });
        let (recommend, reason) = if decommissioned {
            ("remove", "decommissioned: it is not live".to_string())
        } else if let Some(why) = &missed {
            ("remove", format!("misses the marks: {why}"))
        } else if inner.is_some_and(|c| c > m.max_pairwise) {
            (
                "remove",
                format!(
                    "daily PnL correlates {:.2} with a stronger tagged alpha (over {:.2}): the pool gains little from both",
                    inner.unwrap_or_default(),
                    m.max_pairwise
                ),
            )
        } else {
            ("keep", "clears the marks and adds something distinct".to_string())
        };
        if recommend == "keep" {
            keep += 1;
            if let Some(s) = series {
                kept_series.push(s);
            }
        } else {
            remove += 1;
        }
        alphas.push(Tagged {
            alpha_id: cand.alpha_id,
            name: cand.name,
            code: cand.code,
            universe: cand.universe,
            sharpe: cand.sharpe,
            fitness: cand.fitness,
            turnover: cand.turnover,
            returns: cand.returns,
            drawdown: cand.drawdown,
            prod_correlation: cand.prod_correlation,
            submitted: cand.submitted,
            inner_correlation: inner,
            recommend,
            reason,
        });
    }
    // The mean pairwise correlation of the kept pool, from the series kept as we went.
    let mean_inner_correlation = mean_pairwise(&kept_series);
    let short_by = TARGET.saturating_sub(keep);
    if short_by > 0 {
        notes.push(format!(
            "{keep} of {TARGET} kept{}: tag {short_by} more good, distinct alpha(s) in {} (use the picker below to find them)",
            if m.region.is_empty() { String::new() } else { format!(" in {}", m.region) },
            if m.region.is_empty() { "this region".into() } else { m.region.clone() }
        ));
    }
    if remove > 0 {
        notes.push(format!(
            "{remove} tagged alpha(s) are recommended for untagging on BRAIN (they miss the marks, are decommissioned, or duplicate a stronger one)"
        ));
    }
    if without_pnl > 0 {
        notes.push(format!(
            "{without_pnl} tagged alpha(s) have no daily PnL fetched, so their inner correlation could not be checked: fetch PnL on the Data screen"
        ));
    }
    if alphas.is_empty() {
        notes.push(format!(
            "no alpha here carries the {POWER_POOL_TAG} tag: tag your Power Pool alphas on BRAIN (or in the picker below), then fetch them again"
        ));
    }
    Ok(Review {
        region: m.region.clone(),
        alphas,
        keep,
        remove,
        target: TARGET,
        short_by,
        mean_inner_correlation,
        notes,
    })
}

/// Mean absolute pairwise correlation of a set of PnL series (lower is more diverse); `None` under
/// two series or too little shared history.
fn mean_pairwise(series: &[pw_store::series::Series]) -> Option<f64> {
    let mut sum = 0.0;
    let mut pairs = 0u32;
    for a in 0..series.len() {
        for b in (a + 1)..series.len() {
            if let Some(c) = pearson(&series[a], &series[b]) {
                sum += c.abs();
                pairs += 1;
            }
        }
    }
    (pairs > 0).then(|| sum / f64::from(pairs))
}

/// Why `c` misses the marks, or `None`.
pub fn fails(c: &Candidate, m: &Marks) -> Option<String> {
    let (Some(t), Some(r), Some(d), Some(sh), Some(fi)) =
        (c.turnover, c.returns, c.drawdown, c.sharpe, c.fitness)
    else {
        return Some("missing figures".into());
    };
    let pct = |x: f64| format!("{:.1}%", x * 100.0);
    if t > m.max_turnover {
        return Some(format!("turnover {} over {}", pct(t), pct(m.max_turnover)));
    }
    if r < m.min_returns {
        return Some(format!("returns {} under {}", pct(r), pct(m.min_returns)));
    }
    if d.abs() > m.max_drawdown {
        return Some(format!("drawdown {} over {}", pct(d.abs()), pct(m.max_drawdown)));
    }
    if sh < m.min_sharpe {
        return Some(format!("Sharpe {sh:.2} under {}", m.min_sharpe));
    }
    if fi < m.min_fitness {
        return Some(format!("fitness {fi:.2} under {}", m.min_fitness));
    }
    if t > r * m.turnover_to_returns_high {
        return Some(format!("turnover {} far above returns {}", pct(t), pct(r)));
    }
    if t < r * m.turnover_to_returns_low {
        return Some(format!("turnover {} far below returns {}", pct(t), pct(r)));
    }
    if let Some(p) = c.prod_correlation
        && p > m.max_prod_correlation
    {
        return Some(format!(
            "production correlation {p:.2} over {}",
            m.max_prod_correlation
        ));
    }
    None
}

fn pearson(a: &pw_store::series::Series, b: &pw_store::series::Series) -> Option<f64> {
    pair_evidence(a, b).map(|(value, _)| value)
}

fn pair_evidence(a: &pw_store::series::Series, b: &pw_store::series::Series) -> Option<(f64, usize)> {
    let mut x = Vec::new();
    let mut y = Vec::new();
    let mut j = 0;
    for (i, d) in a.days.iter().enumerate() {
        while j < b.days.len() && b.days[j] < *d {
            j += 1;
        }
        if j < b.days.len() && b.days[j] == *d {
            x.push(a.values[i]);
            y.push(b.values[j]);
        }
    }
    if x.len() < 60 {
        return None;
    }
    let days = x.len();
    let n = days as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (u, v) in x.iter().zip(&y) {
        sxy += (u - mx) * (v - my);
        sxx += (u - mx).powi(2);
        syy += (v - my).powi(2);
    }
    let d = (sxx * syy).sqrt();
    (d > 0.0).then(|| ((sxy / d).clamp(-1.0, 1.0), days))
}

struct PoolChoice {
    candidate: Candidate,
    pnl: Option<pw_store::series::Series>,
    comparisons: usize,
    total_correlation: f64,
}

impl PoolChoice {
    fn compare_with(&mut self, other: &Self) {
        let Some((rho, days)) = self.pnl.as_ref().zip(other.pnl.as_ref())
            .and_then(|(a, b)| pair_evidence(a, b)) else { return };
        let correlation = rho.abs();
        self.comparisons += 1;
        self.total_correlation += correlation;
        if self.candidate.max_correlation.is_none_or(|previous| correlation > previous) {
            self.candidate.max_correlation = Some(correlation);
            self.candidate.compared_with = Some(other.candidate.alpha_id.clone());
            self.candidate.shared_days = Some(days);
        }
    }

    fn score(&self, order: PickOrder) -> f64 {
        match order {
            PickOrder::StrongestFirst => 0.0,
            PickOrder::LowestAverage if self.comparisons > 0 => self.total_correlation / self.comparisons as f64,
            PickOrder::LowestWorstPair => self.candidate.max_correlation.unwrap_or(f64::INFINITY),
            PickOrder::LowestAverage => f64::INFINITY,
        }
    }
}

/// The picker.
pub fn pick(store: &Store, m: &Marks) -> pw_store::Result<Picked> {
    let rows = store.alphas(&AlphaFilter {
        kind: Some("REGULAR".into()),
        region: (!m.region.is_empty()).then(|| m.region.clone()),
        delay: m.delay.map(i64::from),
        order: pw_store::alphas::AlphaOrder::SharpeDesc,
        limit: Some(5_000),
        ..AlphaFilter::default()
    })?;
    let mut good: Vec<Candidate> = Vec::new();
    let mut missed: Vec<Candidate> = Vec::new();
    let mut notes = Vec::new();
    let (mut decommissioned, mut hidden_submitted) = (0usize, 0usize);
    let seen = rows.len();
    for r in rows {
        // A decommissioned alpha is not live: it is never a Power Pool candidate.
        if r.status
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("DECOMMISSIONED"))
        {
            decommissioned += 1;
            continue;
        }
        let submitted = r.date_submitted.is_some()
            || r.status
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("ACTIVE"));
        if submitted && !m.include_submitted {
            hidden_submitted += 1;
            continue;
        }
        let checks = store.alpha_checks(&r.alpha_id)?;
        let prod = checks
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case("PROD_CORRELATION"))
            .and_then(|c| c.value);
        let is = r.is.unwrap_or_default();
        let mut c = Candidate {
            alpha_id: r.alpha_id.clone(),
            name: r.name.clone(),
            code: r.code.clone(),
            universe: r.universe.clone(),
            sharpe: is.sharpe,
            fitness: is.fitness,
            turnover: is.turnover,
            returns: is.returns,
            drawdown: is.drawdown,
            prod_correlation: prod,
            submitted,
            fails: None,
            max_correlation: None,
            compared_with: None,
            shared_days: None,
            picked: false,
        };
        c.fails = fails(&c, m);
        if c.fails.is_none()
            && m.single_field
            && let Some(code) = &c.code
        {
            let known: std::collections::BTreeSet<String> = Default::default();
            let fields: Vec<String> = pw_store::intel::operators_and_fields(code, &known)
                .1
                .into_iter()
                .filter(|f| !pw_fx::catalog::GROUPING_FIELDS.contains(&f.as_str()))
                .collect();
            if fields.len() != 1 {
                c.fails = Some(format!("reads {} data fields, not one", fields.len()));
            }
        }
        if c.fails.is_some() {
            missed.push(c);
        } else {
            good.push(c);
        }
    }
    let mut without_pnl = 0;
    let mut pending = good.into_iter().map(|candidate| {
        let pnl = store.series(&candidate.alpha_id, pw_sync::pnl::PNL)?;
        without_pnl += usize::from(pnl.is_none());
        Ok(PoolChoice { candidate, pnl, comparisons: 0, total_correlation: 0.0 })
    }).collect::<pw_store::Result<Vec<_>>>()?;
    let mut picked = Vec::new();
    while picked.len() < m.count.max(1) {
        let best = pending.iter().enumerate().filter(|(_, entry)| {
            entry.candidate.max_correlation.is_none_or(|value| value <= m.max_pairwise)
                && (!m.require_overlap || (entry.pnl.is_some() && entry.comparisons == picked.len()))
        }).min_by(|(a, first), (b, second)| first.score(m.ordering).total_cmp(&second.score(m.ordering)).then(a.cmp(b)))
            .map(|(index, _)| index);
        let Some(best) = best else { break };
        let mut chosen = pending.remove(best);
        chosen.candidate.picked = true;
        for entry in &mut pending {
            entry.compare_with(&chosen);
        }
        picked.push(chosen.candidate);
    }
    let mut correlated = Vec::new();
    let mut incomplete = 0;
    for mut entry in pending {
        if entry.candidate.max_correlation.is_some_and(|value| value > m.max_pairwise) {
            correlated.push(entry.candidate);
        } else if m.require_overlap && (entry.pnl.is_none() || entry.comparisons < picked.len()) {
            incomplete += 1;
            entry.candidate.fails = Some("Fewer than 60 usable shared PnL days with at least one pick, or no daily PnL".into());
            missed.push(entry.candidate);
        }
    }
    if incomplete > 0 {
        notes.push(format!("{incomplete} candidate(s) were withheld for incomplete pairwise PnL evidence"));
    }
    if without_pnl > 0 {
        notes.push(format!(
            "{without_pnl} good performer(s) have no daily PnL fetched, so their correlation could not be checked: fetch PnL on the Data screen"
        ));
    }
    if decommissioned > 0 {
        notes.push(format!(
            "{decommissioned} decommissioned alpha(s) left out: they are not live"
        ));
    }
    if picked.is_empty() && missed.is_empty() && hidden_submitted > 0 {
        notes.push(format!(
            "{hidden_submitted} submitted alpha(s) here are left out: tick \"Submitted too\" to see them"
        ));
    } else if picked.is_empty() && missed.is_empty() && seen == 0 {
        notes.push("no regular alphas here yet: fetch your alphas on the Data screen".into());
    }
    Ok(Picked {
        picked,
        correlated,
        missed,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(t: f64, r: f64, d: f64, sh: f64, fi: f64) -> Candidate {
        Candidate {
            alpha_id: "a".into(),
            name: None,
            code: None,
            universe: None,
            sharpe: Some(sh),
            fitness: Some(fi),
            turnover: Some(t),
            returns: Some(r),
            drawdown: Some(d),
            prod_correlation: Some(0.3),
            submitted: false,
            fails: None,
            max_correlation: None,
            compared_with: None,
            shared_days: None,
            picked: false,
        }
    }

    #[test]
    fn marks_are_checked_in_order_with_their_values() {
        let m = Marks::default();
        assert_eq!(fails(&c(0.10, 0.12, 0.03, 1.6, 1.2), &m), None);
        assert!(
            fails(&c(0.30, 0.12, 0.03, 1.6, 1.2), &m)
                .unwrap()
                .starts_with("turnover 30.0%")
        );
        assert!(
            fails(&c(0.10, 0.05, 0.03, 1.6, 1.2), &m)
                .unwrap()
                .starts_with("returns")
        );
        assert!(
            fails(&c(0.04, 0.12, 0.03, 1.6, 1.2), &m)
                .unwrap()
                .contains("far below")
        );
        let mut crowded = c(0.10, 0.12, 0.03, 1.6, 1.2);
        crowded.prod_correlation = Some(0.8);
        assert!(fails(&crowded, &m).unwrap().contains("production"));
    }

    /// Submitted, active alphas are candidates by default; decommissioned ones never are.
    #[test]
    fn active_alphas_count_and_decommissioned_ones_do_not() {
        let store = Store::open_in_memory().unwrap();
        for (id, status, submitted) in [
            ("LIVE1", "ACTIVE", true),
            ("GONE1", "DECOMMISSIONED", true),
            ("NEW1", "UNSUBMITTED", false),
        ] {
            let mut v = serde_json::json!({
                "id": id, "type": "REGULAR", "status": status, "dateCreated": "2025-01-02T00:00:00Z",
                "settings": {
                    "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000", "delay": 1, "decay": 4,
                    "neutralization": "SUBINDUSTRY", "truncation": 0.08, "pasteurization": "ON",
                    "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
                },
                "regular": {"code": format!("rank(ts_delta(close_{id}, 5))")},
                "is": {"sharpe": 1.6, "fitness": 1.2, "turnover": 0.1, "returns": 0.12, "drawdown": 0.03}
            });
            if submitted {
                v["dateSubmitted"] = serde_json::json!("2025-03-01T00:00:00Z");
            }
            let a: pw_brain::Alpha = serde_json::from_value(v).unwrap();
            store.upsert_alpha(&a, None).unwrap();
        }
        let marks = Marks {
            region: "USA".into(),
            ..Marks::default()
        };
        let got = pick(&store, &marks).unwrap();
        let ids: Vec<&str> = got
            .picked
            .iter()
            .chain(&got.missed)
            .chain(&got.correlated)
            .map(|c| c.alpha_id.as_str())
            .collect();
        assert!(ids.contains(&"LIVE1") && ids.contains(&"NEW1"), "{ids:?}");
        assert!(!ids.contains(&"GONE1"), "decommissioned");
        assert!(got.notes.iter().any(|n| n.contains("decommissioned")));
        // Unsubmitted only: the active one is hidden, and the note says so when nothing is left.
        let only_new = Marks {
            region: "USA".into(),
            include_submitted: false,
            ..Marks::default()
        };
        let got = pick(&store, &only_new).unwrap();
        assert!(got.picked.iter().chain(&got.missed).all(|c| c.alpha_id == "NEW1"));
    }

    /// The review looks only at PowerPoolSelected alphas: it keeps the good, distinct ones, flags the
    /// rest for untagging, and says how far the region is from the target.
    #[test]
    fn review_keeps_the_good_tagged_alphas_and_flags_the_short_region() {
        let store = Store::open_in_memory().unwrap();
        // Three tagged (good, misses-the-marks, decommissioned) and one good but untagged.
        for (id, status, tagged, turnover) in [
            ("GOOD1", "ACTIVE", true, 0.10),
            ("BAD1", "ACTIVE", true, 0.30),
            ("GONE1", "DECOMMISSIONED", true, 0.10),
            ("UNTAG1", "ACTIVE", false, 0.10),
        ] {
            let v = serde_json::json!({
                "id": id, "type": "REGULAR", "status": status, "dateCreated": "2025-01-02T00:00:00Z",
                "dateSubmitted": "2025-03-01T00:00:00Z",
                "tags": if tagged { vec![POWER_POOL_TAG] } else { vec![] },
                "settings": {
                    "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000", "delay": 1, "decay": 4,
                    "neutralization": "SUBINDUSTRY", "truncation": 0.08, "pasteurization": "ON",
                    "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
                },
                "regular": {"code": format!("rank(ts_delta(close_{id}, 5))")},
                "is": {"sharpe": 1.6, "fitness": 1.2, "turnover": turnover, "returns": 0.12, "drawdown": 0.03}
            });
            let a: pw_brain::Alpha = serde_json::from_value(v).unwrap();
            store.upsert_alpha(&a, None).unwrap();
        }
        let r = review(
            &store,
            &Marks {
                region: "USA".into(),
                ..Marks::default()
            },
        )
        .unwrap();
        let find = |id: &str| r.alphas.iter().find(|a| a.alpha_id == id);
        assert!(find("UNTAG1").is_none(), "only tagged alphas are reviewed");
        assert_eq!(find("GOOD1").unwrap().recommend, "keep");
        assert_eq!(find("BAD1").unwrap().recommend, "remove");
        assert!(find("BAD1").unwrap().reason.contains("marks"));
        assert_eq!(find("GONE1").unwrap().recommend, "remove");
        assert!(find("GONE1").unwrap().reason.contains("decommissioned"));
        assert_eq!(r.keep, 1);
        assert_eq!(r.remove, 2);
        assert_eq!(r.short_by, TARGET - 1);
        assert!(r.notes.iter().any(|n| n.contains(&format!("of {TARGET} kept"))));
    }
}
