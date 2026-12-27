//! Strategy (roadmap Phase 8): your pool as a whole.
//!
//! - **Pool map**: your alphas clustered by the correlation of their daily PnL, in an order that
//!   puts correlated alphas next to each other (a readable heatmap), with the crowded corners named:
//!   several alphas that move together are one idea counted several times.
//! - **Pyramids and Genius**: region × delay × data category with your live alphas and this
//!   quarter's submissions (three in a pyramid make it count), the quarter's figures as the
//!   warehouse sees them, and the pyramids your account may use that you have not touched.
//! - **Combo lab**: a set of your alphas combined by SuperAlpha-like weightings on their daily PnL,
//!   to compare before any simulation is spent.
//!
//! Everything here is local and read-only; BRAIN's own figures decide.

use std::collections::{BTreeMap, BTreeSet};

use pw_quant::osmosis::AlphaInput;
use pw_quant::pool::{Combo, cluster, compare_combos};
use pw_store::intel::{GeniusStats, PoolRow, PyramidGrid};
use pw_store::{Result, Store, now_ms};
use serde::{Deserialize, Serialize};

/// Alphas a pyramid needs in a quarter to count.
pub const PYRAMID_THRESHOLD: u32 = 3;
/// A cluster this large is a crowded corner of the pool.
pub const CROWDED_SIZE: usize = 3;
const DEFAULT_THRESHOLD: f64 = 0.5;
const DEFAULT_LIMIT: usize = 60;
const MAX_LIMIT: usize = 150;

fn today() -> i32 {
    (now_ms() / 86_400_000) as i32
}

// ── Pool map ─────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PoolMapOptions {
    pub region: Option<String>,
    pub delay: Option<u8>,
    /// Alphas whose average correlation is at least this join one cluster (default 0.5).
    pub threshold: Option<f64>,
    /// The best this many alphas by Sharpe (default 60, at most 150).
    pub limit: Option<usize>,
    /// Unsubmitted alphas too (default: submitted, live ones).
    pub include_unsubmitted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolAlpha {
    pub alpha_id: String,
    pub region: String,
    pub delay: u8,
    pub universe: Option<String>,
    pub sharpe: Option<f64>,
    pub categories: Vec<String>,
    /// Index into [`PoolMap::clusters`].
    pub cluster: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolCluster {
    pub members: Vec<String>,
    pub mean_correlation: f64,
    /// The data categories its members use most, with how many use each.
    pub categories: Vec<(String, u32)>,
    pub crowded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolMap {
    /// In heatmap order: correlated alphas adjacent, clusters together.
    pub alphas: Vec<PoolAlpha>,
    /// Row-major correlations in the same order (`None` where two alphas share too few days).
    pub matrix: Vec<Option<f64>>,
    pub clusters: Vec<PoolCluster>,
    pub threshold: f64,
    /// Alphas without daily PnL (sync it to place them).
    pub without_pnl: Vec<String>,
    /// Alphas beyond the limit, left out.
    pub left_out: usize,
    /// Average absolute correlation between different alphas.
    pub mean_abs_correlation: Option<f64>,
    /// Share of the mapped alphas that sit in crowded clusters.
    pub crowded_share: f64,
}

fn top_categories(rows: &[&PoolRow]) -> Vec<(String, u32)> {
    let mut count: BTreeMap<&str, u32> = BTreeMap::new();
    for r in rows {
        for c in &r.categories {
            *count.entry(c).or_default() += 1;
        }
    }
    let mut v: Vec<(String, u32)> = count.into_iter().map(|(c, n)| (c.to_string(), n)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v.truncate(3);
    v
}

/// Your alphas clustered by the correlation of their daily PnL.
pub fn pool_map(store: &Store, o: &PoolMapOptions) -> Result<PoolMap> {
    let threshold = o.threshold.unwrap_or(DEFAULT_THRESHOLD).clamp(0.05, 0.99);
    let limit = o.limit.unwrap_or(DEFAULT_LIMIT).clamp(2, MAX_LIMIT);
    let rows = store.pool_rows(!o.include_unsubmitted, o.region.as_deref(), o.delay)?;
    let mut with: Vec<(PoolRow, pw_store::series::Series)> = Vec::new();
    let mut without_pnl = Vec::new();
    let mut left_out = 0;
    for r in rows {
        if with.len() >= limit {
            left_out += 1;
            continue;
        }
        match store.series(&r.alpha_id, pw_sync::pnl::PNL)? {
            Some(s) if s.days.len() >= 20 => with.push((r, s)),
            _ => without_pnl.push(r.alpha_id),
        }
    }
    let n = with.len();
    let refs: Vec<(&[i32], &[f64])> = with
        .iter()
        .map(|(_, s)| (s.days.as_slice(), s.values.as_slice()))
        .collect();
    let raw =
        pw_quant::correlation::dated_correlation_matrix(&refs, Some(pw_store::integrity::CORRELATION_DAYS));
    let c = cluster(&raw, n, threshold);
    let position: BTreeMap<usize, usize> = c.order.iter().enumerate().map(|(p, i)| (*i, p)).collect();
    let cluster_of: BTreeMap<usize, usize> = c
        .clusters
        .iter()
        .enumerate()
        .flat_map(|(k, g)| g.iter().map(move |i| (*i, k)))
        .collect();
    let alphas: Vec<PoolAlpha> = c
        .order
        .iter()
        .map(|&i| {
            let r = &with[i].0;
            PoolAlpha {
                alpha_id: r.alpha_id.clone(),
                region: r.region.clone(),
                delay: r.delay,
                universe: r.universe.clone(),
                sharpe: r.sharpe,
                categories: r.categories.clone(),
                cluster: cluster_of[&i],
            }
        })
        .collect();
    let mut matrix = vec![None; n * n];
    let mut abs_sum = 0.0;
    let mut pairs = 0usize;
    for i in 0..n {
        for j in 0..n {
            let v = raw[i * n + j];
            if v.is_finite() {
                matrix[position[&i] * n + position[&j]] = Some((v * 1000.0).round() / 1000.0);
                if i < j {
                    abs_sum += v.abs();
                    pairs += 1;
                }
            }
        }
    }
    let clusters: Vec<PoolCluster> = c
        .clusters
        .iter()
        .zip(&c.mean_correlation)
        .map(|(g, m)| {
            let members: Vec<&PoolRow> = g.iter().map(|i| &with[*i].0).collect();
            PoolCluster {
                members: members.iter().map(|r| r.alpha_id.clone()).collect(),
                mean_correlation: (m * 1000.0).round() / 1000.0,
                categories: top_categories(&members),
                crowded: g.len() >= CROWDED_SIZE,
            }
        })
        .collect();
    let crowded: usize = clusters
        .iter()
        .filter(|c| c.crowded)
        .map(|c| c.members.len())
        .sum();
    Ok(PoolMap {
        alphas,
        matrix,
        clusters,
        threshold,
        without_pnl,
        left_out,
        mean_abs_correlation: (pairs > 0).then(|| abs_sum / pairs as f64),
        crowded_share: if n == 0 { 0.0 } else { crowded as f64 / n as f64 },
    })
}

// ── Pyramids and Genius ──────────────────────────────────────────────────────────────────────────

/// A pyramid open to you (listed by BRAIN, or offered by the fetched catalog) with no alpha of yours.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PyramidGap {
    pub region: String,
    pub delay: u8,
    pub category: String,
    /// BRAIN's current multiplier for it, when fetched.
    pub multiplier: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrategyOverview {
    pub grid: PyramidGrid,
    pub genius: GeniusStats,
    pub threshold: u32,
    /// Pyramids with at least [`PYRAMID_THRESHOLD`] alphas submitted this quarter.
    pub complete: u32,
    /// Pyramids with some, but fewer, submitted this quarter.
    pub started: u32,
    /// Untouched pyramids: the highest multiplier first, then the least covered regions.
    pub gaps: Vec<PyramidGap>,
}

/// One day's kept Genius figures, and how they moved since the snapshot before it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeniusSnapshot {
    pub day: String,
    pub stats: serde_json::Value,
    /// Figure → change since the previous snapshot (numbers only).
    pub change: std::collections::BTreeMap<String, f64>,
}

/// Kept Genius snapshots, newest first, each with what moved since the one before.
pub fn genius_history(store: &Store, limit: u32) -> Result<Vec<GeniusSnapshot>> {
    let rows = store.genius_snapshots(limit.saturating_add(1))?;
    let mut out = Vec::new();
    for (i, (day, stats)) in rows.iter().enumerate().take(limit as usize) {
        let mut change = std::collections::BTreeMap::new();
        if let Some((_, before)) = rows.get(i + 1)
            && let (Some(now), Some(then)) = (stats.as_object(), before.as_object())
        {
            for (k, v) in now {
                if let (Some(a), Some(b)) = (v.as_f64(), then.get(k).and_then(serde_json::Value::as_f64))
                    && (a - b).abs() > 1e-9
                {
                    change.insert(k.clone(), a - b);
                }
            }
        }
        out.push(GeniusSnapshot {
            day: day.clone(),
            stats: stats.clone(),
            change,
        });
    }
    Ok(out)
}

/// The pyramid grid, the quarter's Genius figures and the untouched pyramids.
pub fn overview(store: &Store) -> Result<StrategyOverview> {
    let day = today();
    let grid = store.pyramid_grid(day)?;
    let genius = store.genius_stats(day)?;
    // Today's figures are kept (one snapshot a day), so dates can be compared later.
    if let Err(e) = store.snapshot_genius(day, &genius) {
        tracing::info!("could not keep today's Genius snapshot: {e}");
    }
    let allowed: BTreeSet<(String, u8)> = store
        .access()?
        .into_iter()
        .map(|a| (a.region.to_ascii_uppercase(), a.delay))
        .collect();
    let complete = grid
        .cells
        .iter()
        .filter(|c| c.this_quarter >= PYRAMID_THRESHOLD)
        .count() as u32;
    let started = grid
        .cells
        .iter()
        .filter(|c| c.this_quarter > 0 && c.this_quarter < PYRAMID_THRESHOLD)
        .count() as u32;
    // Rows with the fewest live alphas first: that is where a new pyramid is cheapest to reach.
    let mut live_by_row: BTreeMap<(String, u8), u32> = BTreeMap::new();
    for c in &grid.cells {
        *live_by_row.entry((c.region.clone(), c.delay)).or_default() += c.live;
    }
    let mut gaps: Vec<PyramidGap> = grid
        .cells
        .iter()
        .filter(|c| c.offered && c.live == 0 && c.this_quarter == 0)
        .filter(|c| allowed.is_empty() || allowed.contains(&(c.region.to_ascii_uppercase(), c.delay)))
        .map(|c| PyramidGap {
            region: c.region.clone(),
            delay: c.delay,
            category: c.category.clone(),
            multiplier: c.multiplier,
        })
        .collect();
    // The highest multiplier first (BRAIN's figures, when fetched), then the least covered rows.
    gaps.sort_by_key(|g| {
        (
            std::cmp::Reverse(g.multiplier.map_or(0, |m| (m * 1000.0).round() as i64)),
            live_by_row
                .get(&(g.region.clone(), g.delay))
                .copied()
                .unwrap_or(0),
            g.region.clone(),
            g.delay,
            g.category.clone(),
        )
    });
    gaps.truncate(40);
    Ok(StrategyOverview {
        grid,
        genius,
        threshold: PYRAMID_THRESHOLD,
        complete,
        started,
        gaps,
    })
}

// ── Combo lab ────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ComboRequest {
    pub region: String,
    pub delay: u8,
    /// Only alphas using this data category.
    pub category: Option<String>,
    /// These alphas (otherwise the best `top` by Sharpe in the region and delay).
    pub alpha_ids: Vec<String>,
    pub top: Option<usize>,
    /// Trading days to combine over (default two years).
    pub window: Option<usize>,
    /// Each alpha counts only from its out-of-sample start, as a SuperAlpha component does.
    pub os_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComboMember {
    pub alpha_id: String,
    pub sharpe: Option<f64>,
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComboLab {
    pub members: Vec<ComboMember>,
    pub missing_pnl: Vec<String>,
    /// Every weighting, best Sharpe first.
    pub combos: Vec<Combo>,
    pub window: usize,
    pub os_only: bool,
}

/// Combines a set of your submitted alphas by each weighting on their daily PnL.
pub fn combo_lab(store: &Store, req: &ComboRequest) -> Result<ComboLab> {
    let window = req.window.unwrap_or(504).clamp(60, 2520);
    let top = req.top.unwrap_or(20).clamp(2, 100);
    let rows = store.pool_rows(true, Some(&req.region), Some(req.delay))?;
    let chosen: Vec<PoolRow> = if req.alpha_ids.is_empty() {
        rows.into_iter()
            .filter(|r| req.category.as_ref().is_none_or(|c| r.categories.contains(c)))
            .take(top)
            .collect()
    } else {
        rows.into_iter()
            .filter(|r| req.alpha_ids.contains(&r.alpha_id))
            .collect()
    };
    let mut inputs = Vec::new();
    let mut members = Vec::new();
    let mut missing_pnl = Vec::new();
    for r in chosen {
        match store.series(&r.alpha_id, pw_sync::pnl::PNL)? {
            Some(s) if s.days.len() >= 20 => {
                inputs.push(AlphaInput {
                    id: r.alpha_id.clone(),
                    days: s.days,
                    pnl: s.values,
                    os_start: r.os_start.as_deref().and_then(pw_store::series::day_number),
                    os_sharpe: None,
                    is_sharpe: None,
                    turnover: r.turnover,
                    investability_ratio: None,
                });
                members.push(ComboMember {
                    alpha_id: r.alpha_id,
                    sharpe: r.sharpe,
                    categories: r.categories,
                });
            }
            _ => missing_pnl.push(r.alpha_id),
        }
    }
    Ok(ComboLab {
        combos: compare_combos(&inputs, window, req.os_only),
        members,
        missing_pnl,
        window,
        os_only: req.os_only,
    })
}
