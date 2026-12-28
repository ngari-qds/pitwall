//! # pw-sync: the local warehouse follows BRAIN
//!
//! [`sync_alphas`] mirrors every alpha you own into the account database, including the ones made on
//! the website or with other tools, so trial counts and family statistics see all of your work. Each
//! alpha's code is run through the Fast Expression compiler to record its semantic hash (the same
//! expression however it was written) and its family hash (the same structure with any fields and
//! constants).
//!
//! What is fetched is a choice ([`AlphaSet`]): by default your *submitted* alphas, live and
//! decommissioned, so status changes are seen, always over their whole history (an alpha is often
//! submitted long after it was created); the live ones are what Portfolio works with, and the sync
//! job also fetches their daily PnL. Unsubmitted alphas, or every alpha, are fetched only when asked,
//! with filters (creation dates, alpha type, a minimum Sharpe or fitness).
//!
//! Unsubmitted and whole-account syncs are incremental: each lists alphas created since the previous
//! sync's high-water mark, minus an overlap day. `full` re-lists everything. A sync can cover the
//! whole account or one slice of it (a region, a delay, a universe, a status); each slice keeps its
//! own high-water mark.
//!
//! [`catalog`] fetches what the account may use and the catalog of each accessible scope; [`pnl`]
//! fetches daily PnL; [`jobs`] runs all of them as resumable tasks.

pub mod account;
pub mod catalog;
pub mod jobs;
pub mod pnl;

use chrono::{DateTime, Duration, TimeZone, Utc};
use pw_brain::paging::WINDOW_TARGET;
use pw_brain::{Alpha, AlphaQuery, SimulationKind};
use pw_governor::Governor;
use pw_session::{SessionError, SessionManager};
use pw_store::Store;
use pw_store::alphas::{AlphaScope, CodeHashes};
use serde::{Deserialize, Serialize};

/// Where the previous sync stopped (RFC 3339), in the `meta` table.
pub const HIGH_WATER_KEY: &str = "sync.alphas.until";
/// Re-list this much before the high-water mark, for alphas whose creation raced the last sync.
const OVERLAP: Duration = Duration::days(1);

/// No BRAIN alpha predates this; a first sync starts here.
fn epoch() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2015, 1, 1, 0, 0, 0)
        .single()
        .unwrap_or_default()
}

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    Store(#[from] pw_store::StoreError),
    /// BRAIN asked for a pause longer than a sync sits through; the work resumes after it.
    #[error("BRAIN asked to wait {} minutes before more requests", .0.as_secs().div_ceil(60))]
    Wait(std::time::Duration),
    #[error("{0}")]
    Unexpected(String),
}

/// Which of your alphas a fetch lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AlphaSet {
    /// Submitted alphas, live and decommissioned (so a decommission is seen), over their whole
    /// history; the sync job also fetches daily PnL for the live ones. What Portfolio works with.
    #[default]
    Submitted,
    /// Alphas you have not submitted: only when asked, usually with filters.
    Unsubmitted,
    /// Every alpha you own.
    All,
}

impl AlphaSet {
    pub fn label(self) -> &'static str {
        match self {
            AlphaSet::Submitted => "submitted",
            AlphaSet::Unsubmitted => "unsubmitted",
            AlphaSet::All => "all",
        }
    }

    /// Whether an alpha with this status belongs to the set.
    pub fn holds(self, status: Option<&str>) -> bool {
        let unsubmitted = status.is_none_or(|s| s.eq_ignore_ascii_case("UNSUBMITTED"));
        match self {
            AlphaSet::Submitted => !unsubmitted,
            AlphaSet::Unsubmitted => unsubmitted,
            AlphaSet::All => true,
        }
    }
}

/// Filters a fetch applies on top of the set and the scope. Dates and the type are asked of BRAIN;
/// a minimum Sharpe or fitness keeps the alphas below it out of the warehouse.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlphaFetchFilter {
    /// Only alphas created at or after this time (and the high-water mark is left alone).
    pub created_from: Option<DateTime<Utc>>,
    /// Only alphas created before this time.
    pub created_before: Option<DateTime<Utc>>,
    /// Only regular alphas or only SuperAlphas.
    pub kind: Option<SimulationKind>,
    pub min_sharpe: Option<f64>,
    pub min_fitness: Option<f64>,
}

impl AlphaFetchFilter {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// Whether a listed alpha passes the statistics filters.
    fn keeps(&self, a: &Alpha) -> bool {
        let is = a.in_sample.as_ref();
        let at_least = |min: Option<f64>, v: Option<f64>| min.is_none_or(|m| v.is_some_and(|v| v >= m));
        at_least(self.min_sharpe, is.and_then(|s| s.sharpe))
            && at_least(self.min_fitness, is.and_then(|s| s.fitness))
    }

    /// A short description, for task titles and reports.
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        let day = |d: &DateTime<Utc>| d.format("%Y-%m-%d").to_string();
        match (&self.created_from, &self.created_before) {
            (Some(a), Some(b)) => parts.push(format!("created {} to {}", day(a), day(b))),
            (Some(a), None) => parts.push(format!("created since {}", day(a))),
            (None, Some(b)) => parts.push(format!("created before {}", day(b))),
            (None, None) => {}
        }
        if let Some(k) = self.kind {
            parts.push(
                match k {
                    SimulationKind::Regular => "regular only",
                    SimulationKind::Super => "SuperAlphas only",
                }
                .into(),
            );
        }
        if let Some(v) = self.min_sharpe {
            parts.push(format!("Sharpe ≥ {v}"));
        }
        if let Some(v) = self.min_fitness {
            parts.push(format!("fitness ≥ {v}"));
        }
        parts.join(", ")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlphaSyncOptions {
    /// Ignore the high-water mark and list every alpha (in the scope).
    pub full: bool,
    /// Only this slice of the account; the default is every alpha.
    pub scope: AlphaScope,
    /// Which alphas: submitted (the default), unsubmitted, or all.
    pub set: AlphaSet,
    pub filter: AlphaFetchFilter,
    /// Do not fetch daily PnL for live submitted alphas after listing them.
    pub skip_pnl: bool,
    /// Harvest only alphas at or above this in-sample Sharpe (`is.sharpe>=…`); none: no bound. With
    /// `set: Unsubmitted` this fetches just the promising unsubmitted alphas, not every one.
    pub min_sharpe: Option<f64>,
    /// Harvest only alphas at or above this in-sample fitness (`is.fitness>=…`); none: no bound.
    pub min_fitness: Option<f64>,
}

impl AlphaSyncOptions {
    /// Every alpha you own, submitted or not.
    pub fn all() -> Self {
        Self {
            set: AlphaSet::All,
            ..Self::default()
        }
    }

    /// What the fetch covers, for titles: `"submitted alphas: USA/D1"`.
    pub fn label(&self) -> String {
        let filter = self.filter.label();
        format!(
            "{} alphas: {}{}",
            self.set.label(),
            self.scope.label(),
            if filter.is_empty() {
                String::new()
            } else {
                format!(" ({filter})")
            }
        )
    }

    /// Whether the job fetches daily PnL for the live submitted alphas after listing.
    pub fn fetches_pnl(&self) -> bool {
        !self.skip_pnl && self.set == AlphaSet::Submitted
    }
}

/// The high-water key for a slice of the account (all alphas, or the unsubmitted ones).
pub fn high_water_key(scope: &AlphaScope) -> String {
    if scope.is_all() {
        HIGH_WATER_KEY.to_string()
    } else {
        format!("{HIGH_WATER_KEY}:{}", scope.label())
    }
}

fn set_high_water_key(set: AlphaSet, scope: &AlphaScope) -> String {
    match set {
        AlphaSet::All => high_water_key(scope),
        other => format!("{HIGH_WATER_KEY}.{}:{}", other.label(), scope.label()),
    }
}

/// Whether a listed alpha belongs to the scope (BRAIN filters too; this keeps counts honest).
fn in_scope(a: &Alpha, scope: &AlphaScope, set: AlphaSet) -> bool {
    let n = scope.normalized();
    let eq = |want: &Option<String>, have: Option<&str>| {
        want.as_ref()
            .is_none_or(|w| have.is_some_and(|h| h.eq_ignore_ascii_case(w)))
    };
    let s = a.settings.as_ref();
    eq(
        &n.instrument_type,
        Some(s.map_or("EQUITY", |s| s.instrument_type.as_str())),
    ) && eq(&n.region, s.map(|s| s.region.as_str()))
        && n.delay.is_none_or(|d| s.map(|s| s.delay) == Some(d))
        && eq(&n.universe, s.map(|s| s.universe.as_str()))
        && eq(&n.status, a.status.as_deref())
        && set.holds(a.status.as_deref())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlphaSyncReport {
    /// Alphas BRAIN listed in the window.
    pub listed: usize,
    /// Alphas written to the warehouse.
    pub stored: usize,
    /// Alphas whose code parsed, so their semantic and family hashes are known.
    pub hashed: usize,
    /// Listed rows that could not be read as alphas (kept out, reported).
    pub unreadable: usize,
    /// Date windows and pages requested (the cost of the sync in API calls).
    pub windows: usize,
    pub pages: usize,
    pub from: DateTime<Utc>,
    pub until: DateTime<Utc>,
    /// Total alphas in the warehouse afterwards.
    pub total: i64,
    /// The slice synced, for example `"USA/D1"` or `"all alphas"`.
    pub scope: String,
    /// Listed alphas inside the slice.
    pub in_scope: usize,
    /// Which alphas were fetched.
    pub set: AlphaSet,
    /// Listed alphas left out by a minimum Sharpe or fitness.
    pub filtered_out: usize,
}

/// Semantic and family hashes of an alpha's code, if it parses: a regular alpha's expression, or a
/// SuperAlpha's selection and combo (`super:<selection>:<combo>`, as the Workbench hashes them, so a
/// mirrored SuperAlpha is found as a duplicate and has a family for the integrity statistics).
pub fn code_hashes(alpha: &Alpha) -> Option<CodeHashes> {
    fn code(c: &Option<pw_brain::Code>) -> Option<&str> {
        c.as_ref()?
            .code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
    if let Some(code) = code(&alpha.regular) {
        let canonical = pw_fx::canonical(code)?;
        return Some(CodeHashes {
            canonical_hash: canonical.hash,
            family_hash: canonical.family_hash,
        });
    }
    let selection = pw_fx::canonical(code(&alpha.selection)?)?;
    let combo = pw_fx::canonical(code(&alpha.combo)?)?;
    Some(CodeHashes {
        canonical_hash: format!("super:{}:{}", selection.hash, combo.hash),
        family_hash: format!("super:{}:{}", selection.family_hash, combo.family_hash),
    })
}

fn mark(store: &Store, key: &str) -> Result<Option<DateTime<Utc>>, SyncError> {
    Ok(store
        .meta(key)?
        .and_then(|m| DateTime::parse_from_rfc3339(&m).ok())
        .map(|d| d.with_timezone(&Utc)))
}

/// Where an interrupted alpha fetch stopped, so the next run continues instead of starting over.
/// Windows are completed newest first, so everything in `[before, until)` of the current pass is
/// stored already.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlphaCursor {
    /// 0: visible alphas, 1: hidden alphas.
    pub pass: u8,
    pub from: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    /// Lower edge of what this pass has stored.
    pub before: Option<DateTime<Utc>>,
    /// Alphas stored so far in this run.
    pub found: usize,
    pub windows: usize,
    pub pages: usize,
    /// What BRAIN counted for the whole range, per pass (for progress).
    pub expected: Vec<u64>,
    /// The windows of the current pass still to list (`[from, before)` already split), so a
    /// resumed fetch continues with them instead of splitting the rest of the range again.
    #[serde(default)]
    pub pending: Vec<(DateTime<Utc>, DateTime<Utc>)>,
}

/// Lists your alphas created since the last sync (or ever, with `full`) and stores them.
pub async fn sync_alphas(
    session: &SessionManager,
    store: &Store,
    options: AlphaSyncOptions,
    progress: &(dyn Fn(&str) + Send + Sync),
) -> Result<AlphaSyncReport, SyncError> {
    sync_alphas_from(session, store, None, options, None, progress, &|_| {}).await
}

/// One page of your alphas behind the session gate, paced by the governor when there is one; a
/// short rate limit is waited out and a dropped connection tried again.
async fn alpha_page(
    session: &SessionManager,
    governor: Option<&Governor>,
    q: &AlphaQuery,
) -> Result<pw_brain::Page<serde_json::Value>, SyncError> {
    let mut requests = 0;
    catalog::call(session, governor, &mut requests, |c| {
        let q = q.clone();
        async move { c.list_alphas(&q).await }
    })
    .await
}

/// Stores listed rows; returns (stored, hashed, unreadable, inside the slice, filtered out).
fn store_rows(
    store: &Store,
    rows: Vec<serde_json::Value>,
    scope: &AlphaScope,
    set: AlphaSet,
    filter: &AlphaFetchFilter,
    observe: Option<&(dyn Fn(&Alpha) + Send + Sync)>,
) -> Result<(usize, usize, usize, usize, usize), SyncError> {
    let mut unreadable = 0;
    let mut filtered = 0;
    let alphas: Vec<(Alpha, Option<CodeHashes>)> = rows
        .into_iter()
        .filter_map(|row| match serde_json::from_value::<Alpha>(row) {
            Ok(a) if !filter.keeps(&a) => {
                filtered += 1;
                None
            }
            Ok(a) => {
                let h = code_hashes(&a);
                Some((a, h))
            }
            Err(e) => {
                unreadable += 1;
                tracing::warn!("skipping an alpha BRAIN listed in an unexpected shape: {e}");
                None
            }
        })
        .collect();
    let hashed = alphas.iter().filter(|(_, h)| h.is_some()).count();
    let mut inside = 0;
    for (a, _) in alphas.iter().filter(|(a, _)| in_scope(a, scope, set)) {
        inside += 1;
        if let Some(observe) = observe { observe(a); }
    }
    for chunk in alphas.chunks(500) {
        store.upsert_alphas(chunk)?;
    }
    Ok((alphas.len(), hashed, unreadable, inside, filtered))
}

/// [`sync_alphas`], resuming from `cursor` and reporting a new cursor after every stored window.
///
/// Like ACE Studio, it lists visible and hidden alphas, newest first, and splits any date window
/// holding more than [`WINDOW_TARGET`] alphas in two (BRAIN refuses offsets near 1,000), so the whole
/// history is reachable. Each window is stored as soon as it is listed.
pub async fn sync_alphas_from(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    options: AlphaSyncOptions,
    cursor: Option<AlphaCursor>,
    progress: &(dyn Fn(&str) + Send + Sync),
    on_cursor: &(dyn Fn(&AlphaCursor) + Send + Sync),
) -> Result<AlphaSyncReport, SyncError> {
    sync_alpha_windows(session, store, governor, options, cursor, progress, on_cursor, None).await
}

/// Reads a complete fresh listing and observes the in-scope records in that listing.
/// Snapshot consumers receive an error if any listing page is incomplete or unreadable.
pub async fn sync_alphas_observed(
    session: &SessionManager,
    store: &Store,
    options: AlphaSyncOptions,
    observe: &(dyn Fn(&Alpha) + Send + Sync),
) -> Result<AlphaSyncReport, SyncError> {
    sync_alpha_windows(session, store, None, options, None, &|_| {}, &|_| {}, Some(ListingObserver::Typed(observe))).await
}

enum ListingObserver<'a> {
    Typed(&'a (dyn Fn(&Alpha) + Send + Sync)),
    Raw(&'a (dyn Fn(&serde_json::Value) + Send + Sync)),
}

#[allow(clippy::too_many_arguments)]
async fn sync_alpha_windows(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    options: AlphaSyncOptions,
    cursor: Option<AlphaCursor>,
    progress: &(dyn Fn(&str) + Send + Sync),
    on_cursor: &(dyn Fn(&AlphaCursor) + Send + Sync),
    observe: Option<ListingObserver<'_>>,
) -> Result<AlphaSyncReport, SyncError> {
    let scope = options.scope.normalized();
    let set = options.set;
    let filter = AlphaFetchFilter {
        min_sharpe: options.filter.min_sharpe.or(options.min_sharpe),
        min_fitness: options.filter.min_fitness.or(options.min_fitness),
        ..options.filter.clone()
    };
    let key = set_high_water_key(set, &scope);
    // Submitted alphas are always listed over their whole history: an alpha is often submitted
    // long after it was created, so a creation-date mark would miss it. Explicit dates are a
    // one-off window that leaves the mark alone.
    let incremental = !options.full && set != AlphaSet::Submitted && filter.is_empty();
    let mut cur = cursor.unwrap_or_default();
    let until = match cur.until {
        Some(u) => u,
        None => filter
            .created_before
            .unwrap_or_else(|| Utc::now() + Duration::minutes(1)),
    };
    let from = match cur.from {
        Some(f) => f,
        None => {
            // A whole-account sync also covers every slice, so a slice starts from the later of the two.
            let since = if !incremental {
                None
            } else {
                match (
                    mark(store, &key)?,
                    (!scope.is_all() || set != AlphaSet::All)
                        .then(|| mark(store, HIGH_WATER_KEY))
                        .transpose()?
                        .flatten(),
                ) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                }
            };
            filter
                .created_from
                .unwrap_or_else(|| since.map_or_else(epoch, |d| d - OVERLAP))
        }
    };
    cur.from = Some(from);
    cur.until = Some(until);
    let what = match (set, scope.is_all()) {
        (AlphaSet::All, true) => "your alphas".to_string(),
        (AlphaSet::All, false) => format!("your {} alphas", scope.label()),
        (s, true) => format!("your {} alphas", s.label()),
        (s, false) => format!("your {} {} alphas", s.label(), scope.label()),
    };
    // The status asked of BRAIN: a status in the scope wins inside its set.
    let (status, exclude_status) = match (set, scope.status.clone()) {
        (AlphaSet::Unsubmitted, _) => (Some("UNSUBMITTED".to_string()), None),
        (AlphaSet::Submitted, Some(s)) if !s.eq_ignore_ascii_case("UNSUBMITTED") => (Some(s), None),
        (AlphaSet::Submitted, _) => (None, Some("UNSUBMITTED".to_string())),
        (AlphaSet::All, s) => (s, None),
    };
    let (mut stored, mut hashed, mut unreadable, mut inside, mut filtered_out) = (0, 0, 0, 0, 0);

    for pass in cur.pass..2 {
        let hidden = pass == 1;
        let base = AlphaQuery {
            hidden: Some(hidden),
            status: status.clone(),
            exclude_status: exclude_status.clone(),
            kind: filter.kind,
            instrument_type: scope.instrument_type.clone(),
            region: scope.region.clone(),
            delay: scope.delay,
            universe: scope.universe.clone(),
            min_sharpe: filter.min_sharpe,
            min_fitness: filter.min_fitness,
            limit: 100,
            ..AlphaQuery::default()
        };
        if cur.pass != pass {
            cur.pass = pass;
            cur.before = None;
            cur.pending.clear();
        }
        let top = cur.before.unwrap_or(until);
        // Resumed: the windows the interrupted run had left, already split; else the whole range.
        let mut stack = if cur.pending.is_empty() {
            vec![(from, top)]
        } else {
            std::mem::take(&mut cur.pending)
        };
        while let Some((lo, hi)) = stack.pop() {
            if hi <= lo {
                continue;
            }
            let mut q = base.clone();
            q.offset = 0;
            q.created_from = Some(lo);
            q.created_before = Some(hi);
            let first = alpha_page(session, governor, &q).await?;
            cur.windows += 1;
            cur.pages += 1;
            if lo == from && hi == until {
                cur.expected.resize(usize::from(pass) + 1, 0);
                cur.expected[usize::from(pass)] = first.count;
            }
            if first.count > WINDOW_TARGET && hi - lo > Duration::seconds(1) {
                let mid = lo + (hi - lo) / 2;
                // Older half below, newer half on top: windows finish newest first.
                stack.push((lo, mid));
                stack.push((mid, hi));
                continue;
            }
            let mut rows = first.results;
            let mut fetched = rows.len() as u64;
            while fetched < first.count && fetched < 999 {
                q.offset = u32::try_from(fetched).unwrap_or(u32::MAX);
                let page = alpha_page(session, governor, &q).await?;
                cur.pages += 1;
                if page.results.is_empty() {
                    break;
                }
                fetched += page.results.len() as u64;
                rows.extend(page.results);
            }
            if fetched < first.count && (observe.is_some() || set == AlphaSet::Unsubmitted) {
                return Err(SyncError::Unexpected("BRAIN returned an incomplete alpha listing".into()));
            }
            let typed = match &observe {
                Some(ListingObserver::Typed(observe)) => Some(*observe),
                Some(ListingObserver::Raw(observe)) => {
                    for row in &rows { observe(row); }
                    None
                }
                None => None,
            };
            let (s, h, u, i, f) = store_rows(store, rows, &scope, set, &filter, typed)?;
            if typed.is_some() && u != 0 {
                return Err(SyncError::Unexpected("BRAIN returned unreadable alphas in the listing".into()));
            }
            stored += s;
            hashed += h;
            unreadable += u;
            inside += i;
            filtered_out += f;
            cur.found += s;
            cur.before = Some(lo);
            cur.pending = stack.clone();
            on_cursor(&cur);
            let expected: u64 = cur.expected.iter().sum();
            progress(&if expected > 0 {
                format!("Fetching {what}… {} of about {expected} found", cur.found)
            } else {
                format!("Fetching {what}… {} found", cur.found)
            });
        }
    }
    if filter.is_empty() {
        store.set_meta(&key, &until.to_rfc3339())?;
    }

    Ok(AlphaSyncReport {
        listed: cur.found,
        stored,
        hashed,
        unreadable,
        windows: cur.windows,
        pages: cur.pages,
        from,
        until,
        total: store.alpha_count()?,
        scope: scope.label(),
        in_scope: inside,
        set,
        filtered_out,
    })
}
