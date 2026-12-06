//! Full-history listing of your own alphas.
//!
//! `/users/self/alphas` refuses offsets at or beyond roughly 1,000. To list everything, the date range is
//! bisected until each window holds at most [`WINDOW_TARGET`] alphas, then each window is paged normally.
//! This is the approach ACE Studio uses; here it is iterative and bounded.

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde_json::Value;

use crate::client::BrainClient;
use crate::error::Result;
use crate::model::AlphaQuery;

/// Largest window paged directly (safely below the ~1,000 offset ceiling).
pub const WINDOW_TARGET: u64 = 900;
const PAGE: u32 = 100;
/// Never split below one minute, so a pathological burst still terminates.
const MIN_WINDOW: ChronoDuration = ChronoDuration::minutes(1);

/// Statistics of a full listing, for progress and diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListingStats {
    pub windows: usize,
    pub pages: usize,
}

/// Lists every alpha created in `[from, before)` that matches `base` (its limit, offset and date bounds
/// are overwritten). Results are de-duplicated by `id`.
pub async fn list_all_alphas(
    client: &BrainClient,
    base: &AlphaQuery,
    from: DateTime<Utc>,
    before: DateTime<Utc>,
) -> Result<(Vec<Value>, ListingStats)> {
    let mut stats = ListingStats::default();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut stack = vec![(from, before)];

    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo {
            continue;
        }
        let mut q = base.clone();
        q.limit = PAGE;
        q.offset = 0;
        q.created_from = Some(lo);
        q.created_before = Some(hi);
        let first = client.list_alphas(&q).await?;
        stats.windows += 1;
        stats.pages += 1;

        if first.count > WINDOW_TARGET && hi - lo > MIN_WINDOW {
            let mid = lo + (hi - lo) / 2;
            // Push the later half first so results come out oldest-window-last (newest first overall).
            stack.push((lo, mid));
            stack.push((mid, hi));
            continue;
        }

        let total = first.count;
        let mut fetched = first.results.len() as u64;
        let mut page_rows = first.results;
        loop {
            for row in page_rows.drain(..) {
                let id = row.get("id").and_then(Value::as_str).map(str::to_string);
                if id.is_none_or(|id| seen.insert(id)) {
                    out.push(row);
                }
            }
            if fetched >= total || fetched >= 999 {
                break;
            }
            q.offset = u32::try_from(fetched).unwrap_or(u32::MAX);
            let page = client.list_alphas(&q).await?;
            stats.pages += 1;
            if page.results.is_empty() {
                break;
            }
            fetched += page.results.len() as u64;
            page_rows = page.results;
        }
    }
    Ok((out, stats))
}
