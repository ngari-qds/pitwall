//! # pw-store: the local system of record
//!
//! One SQLite database per BRAIN account (`pitwall.db`), in WAL mode. The schema lives in
//! `migrations/` and is documented in `docs/DATA-MODEL.md`. Integrity rules that matter for research
//! honesty are triggers in the database itself, so no code path can bypass them:
//!
//! * a sealed hypothesis's pre-registration cannot change, and it can be unsealed only once;
//! * trials are never deleted, and what a trial tested cannot be edited afterwards;
//! * trials recorded after unsealing are marked `post_unseal`;
//! * research decisions are append-only.
//!
//! The API is synchronous. Async callers run it on a blocking thread.

pub mod access;
pub mod account;
pub mod agents;
pub mod ai_failures;
pub mod alphas;
pub mod backup;
pub mod campaigns;
pub mod catalog;
pub mod cleanup;
pub mod community;
pub mod compare;
pub mod crew;
pub mod export;
pub mod harvest;
pub mod integrity;
pub mod intel;
pub mod knowledge;
pub mod ledger;
pub mod experiments;
pub mod oplog;
pub mod osmosis;
pub mod paths;
pub mod profiles;
pub mod queue;
pub mod race;
pub mod recall;
pub mod recordsets;
pub mod refusals;
pub mod relocate;
pub mod research;
pub mod reset;
pub mod rules;
pub mod series;
pub mod spc_prompts;
pub mod tags;
pub mod tasks;
pub mod waivers;
pub mod writeups;

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, Transaction};

pub use rusqlite;

/// Forward-only migrations. The database's `user_version` is the number applied.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    include_str!("../migrations/0002_series.sql"),
    include_str!("../migrations/0003_automation.sql"),
    include_str!("../migrations/0004_race_control.sql"),
    include_str!("../migrations/0005_shared_fields.sql"),
    include_str!("../migrations/0006_crew.sql"),
    include_str!("../migrations/0007_templates.sql"),
    include_str!("../migrations/0008_ledger.sql"),
    include_str!("../migrations/0009_waivers.sql"),
    include_str!("../migrations/0010_catalog_changes.sql"),
    include_str!("../migrations/0011_rulebook.sql"),
    include_str!("../migrations/0012_recall.sql"),
    include_str!("../migrations/0013_tags.sql"),
    include_str!("../migrations/0014_recordsets.sql"),
    include_str!("../migrations/0015_spc_prompts.sql"),
    include_str!("../migrations/0016_spc_sectors.sql"),
    include_str!("../migrations/0017_operator_access.sql"),
    include_str!("../migrations/0018_field_profiles.sql"),
    include_str!("../migrations/0019_research_runs.sql"),
    include_str!("../migrations/0020_learning_and_snapshots.sql"),
    include_str!("../migrations/0021_call_responses.sql"),
    include_str!("../migrations/0022_field_kinds.sql"),
    include_str!("../migrations/0023_trial_dismissed.sql"),
    include_str!("../migrations/0024_alpha_writeup.sql"),
    include_str!("../migrations/0025_osmosis_review.sql"),
    include_str!("../migrations/0026_spc_runs.sql"),
    include_str!("../migrations/0027_catalog_underutilized.sql"),
    include_str!("../migrations/0028_generated_drafts.sql"),
    include_str!("../migrations/0029_screening_index.sql"),
];

/// A migration starting with this line runs with foreign-key enforcement off (needed to rebuild a
/// referenced table, as SQLite documents). Every foreign key is checked before it commits.
const FOREIGN_KEYS_OFF: &str = "-- pitwall:foreign-keys-off";

/// The schema version this build writes.
pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("stored JSON is malformed: {0}")]
    Json(#[from] serde_json::Error),
    /// The database was written by a newer Pitwall. Opening it would risk corrupting it.
    #[error("this database uses schema v{found}; this build understands up to v{supported}. Update Pitwall.")]
    TooNew { found: u32, supported: u32 },
    #[error("{0} not found")]
    NotFound(String),
    /// An integrity rule refused the change (for example, editing a sealed hypothesis).
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

impl StoreError {
    /// Maps a `RAISE(ABORT, ...)` from an integrity trigger to [`StoreError::Refused`].
    fn from_sqlite(e: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(f, Some(msg)) = &e
            && f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_TRIGGER
        {
            return StoreError::Refused(msg.clone());
        }
        StoreError::Sqlite(e)
    }
}

pub(crate) trait SqlResultExt<T> {
    /// Like `?` on a rusqlite result, but surfacing integrity-trigger refusals as `Refused`.
    fn refusable(self) -> Result<T>;
}

impl<T> SqlResultExt<T> for rusqlite::Result<T> {
    fn refusable(self) -> Result<T> {
        self.map_err(StoreError::from_sqlite)
    }
}

/// Current time in Unix milliseconds.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// A new unique id that sorts by creation order, even within one millisecond.
pub fn new_id() -> String {
    static GENERATOR: Mutex<ulid::Generator> = Mutex::new(ulid::Generator::new());
    let mut generator = GENERATOR.lock().unwrap_or_else(PoisonError::into_inner);
    generator
        .generate()
        .unwrap_or_else(|_| ulid::Ulid::new())
        .to_string()
}

pub struct Store {
    /// The one connection that writes (and reads inside its own transactions).
    conn: Mutex<Connection>,
    /// Connections that only read. With the write-ahead log, a read never waits for a write: a
    /// screen stays quick while a sync or a campaign writes. Empty for an in-memory database (a
    /// second connection would be another database), where reads use the writer.
    readers: Vec<Mutex<Connection>>,
    next_reader: std::sync::atomic::AtomicUsize,
    compiler_catalog: Mutex<Option<(String, std::sync::Arc<pw_fx::MemoryCatalog>)>>,
}

/// Read-only connections for a database file.
const READERS: usize = 4;

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Store {
    /// Opens (creating if needed) and migrates the database at `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| StoreError::Invalid(format!("{}: {e}", dir.display())))?;
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let mut store = Self::setup(conn)?;
        for _ in 0..READERS {
            let r = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            r.pragma_update(None, "busy_timeout", 5_000)?;
            r.pragma_update(None, "temp_store", "MEMORY")?;
            // A reader that tried to write would be a bug: SQLite refuses it.
            r.pragma_update(None, "query_only", "ON")?;
            store.readers.push(Mutex::new(r));
        }
        Ok(store)
    }

    /// A private in-memory database, for tests and previews.
    pub fn open_in_memory() -> Result<Self> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "busy_timeout", 5_000)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        migrate(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            readers: Vec::new(),
            next_reader: std::sync::atomic::AtomicUsize::new(0),
            compiler_catalog: Mutex::new(None),
        })
    }

    /// The writer.
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A connection to read with: a free reader, else the next one in turn (the writer for an
    /// in-memory database). Sees everything committed before it is taken.
    pub(crate) fn read(&self) -> MutexGuard<'_, Connection> {
        let n = self.readers.len();
        if n == 0 {
            return self.conn();
        }
        let start = self
            .next_reader
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            % n;
        for i in 0..n {
            if let Ok(c) = self.readers[(start + i) % n].try_lock() {
                return c;
            }
        }
        self.readers[start].lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `f` in a transaction that commits if it returns `Ok`.
    pub(crate) fn tx<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn schema_version(&self) -> Result<u32> {
        Ok(self
            .read()
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }

    pub fn cached_compiler_catalog(
        &self,
        build: impl FnOnce(&Self) -> Result<Option<pw_fx::MemoryCatalog>>,
    ) -> Result<Option<std::sync::Arc<pw_fx::MemoryCatalog>>> {
        let mut cached = self.compiler_catalog.lock().unwrap_or_else(PoisonError::into_inner);
        let revision = self.fx_learned_at()?;
        if let Some((at, catalog)) = cached.as_ref()
            && *at == revision
        {
            return Ok(Some(catalog.clone()));
        }
        let rebuilt = build(self)?.map(std::sync::Arc::new);
        *cached = rebuilt.as_ref().map(|catalog| (revision, catalog.clone()));
        Ok(rebuilt)
    }

    /// Reads a value from the `meta` table.
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .read()
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Record independent draft identities together. Another generation may have claimed one
    /// while this batch was being checked.
    pub fn claim_drafts(&self, drafts: &[(&str, &str)]) -> Result<bool> {
        self.tx(|tx| {
            let mut seen = tx.prepare_cached("SELECT 1 FROM generated_draft WHERE kind = ?1 AND identity = ?2")?;
            let mut insert = tx.prepare_cached("INSERT INTO generated_draft (kind, identity) VALUES (?1, ?2)")?;
            for &(kind, identity) in drafts {
                if seen.exists([kind, identity])? {
                    return Ok(false);
                }
            }
            for &(kind, identity) in drafts {
                insert.execute([kind, identity])?;
            }
            Ok(true)
        })
    }

    pub fn draft_identities(&self, kind: &str) -> Result<Vec<String>> {
        let db = self.read();
        let mut select = db.prepare_cached("SELECT identity FROM generated_draft WHERE kind = ?1")?;
        Ok(select.query_map([kind], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub fn claim_draft_batch(&self, kind: &str, identities: &[String]) -> Result<Vec<bool>> {
        self.tx(|tx| {
            let mut insert = tx.prepare_cached(
                "INSERT INTO generated_draft (kind, identity) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
            )?;
            identities.iter().map(|identity| Ok(insert.execute([kind, identity])? > 0)).collect()
        })
    }

    /// Checks the database file for corruption. Returns SQLite's findings; empty means healthy.
    pub fn integrity_check(&self) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt = conn.prepare("PRAGMA integrity_check")?;
        let rows: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows.into_iter().filter(|r| r != "ok").collect())
    }
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let current: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if current > SCHEMA_VERSION {
        return Err(StoreError::TooNew {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let version = i as u32 + 1;
        let fk_off = sql.starts_with(FOREIGN_KEYS_OFF);
        if fk_off {
            // Must be set outside a transaction to take effect.
            conn.pragma_update(None, "foreign_keys", "OFF")?;
        }
        let applied = apply(conn, sql, version, fk_off);
        if fk_off {
            conn.pragma_update(None, "foreign_keys", "ON")?;
        }
        applied?;
        tracing::info!(version, "applied database migration");
    }
    Ok(())
}

fn apply(conn: &mut Connection, sql: &str, version: u32, check_keys: bool) -> Result<()> {
    {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        if check_keys {
            let broken: i64 =
                tx.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
            if broken > 0 {
                return Err(StoreError::Invalid(format!(
                    "migration {version} would leave {broken} broken references; nothing was changed"
                )));
            }
        }
        tx.pragma_update(None, "user_version", version)?;
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('app_version', ?1)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [env!("CARGO_PKG_VERSION")],
        )?;
        tx.commit()?;
    }
    Ok(())
}

/// Serializes to JSON text for a `*_json` column.
pub(crate) fn to_json<T: serde::Serialize + ?Sized>(v: &T) -> Result<String> {
    Ok(serde_json::to_string(v)?)
}

/// Parses a `*_json` column.
pub(crate) fn from_json<T: serde::de::DeserializeOwned>(s: &str) -> Result<T> {
    Ok(serde_json::from_str(s)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebuilding_trial_keeps_rows_references_and_rules() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        // A database at schema v2 with research in it.
        for (i, sql) in MIGRATIONS.iter().take(2).enumerate() {
            apply(&mut conn, sql, i as u32 + 1, false).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO hypothesis (id, title, created_at, updated_at) VALUES ('h1', 'drift', 1, 1);
             INSERT INTO expression (id, canonical_hash, family_hash, canonical_text, source_text, created_at)
                 VALUES ('e1', 'c', 'f', 'rank(close)', 'rank(close)', 1);
             INSERT INTO trial (id, hypothesis_id, expression_id, settings_json, request_hash, kind, origin,
                 created_at, updated_at) VALUES ('t1', 'h1', 'e1', '{}', 'r1', 'selection', 'human', 1, 1);
             INSERT INTO trial (id, hypothesis_id, expression_id, settings_json, request_hash, kind, origin,
                 parent_trial_id, created_at, updated_at)
                 VALUES ('t2', 'h1', 'e1', '{}', 'r2', 'diagnostic', 'ai', 't1', 2, 2);
             INSERT INTO trial_tag (trial_id, tag) VALUES ('t1', 'kept');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let store = Store {
            conn: Mutex::new(conn),
            readers: Vec::new(),
            next_reader: std::sync::atomic::AtomicUsize::new(0),
            compiler_catalog: Mutex::new(None),
        };
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        let conn = store.conn();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM trial", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
        let fk: i64 = conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1, "foreign keys are enforced again");
        // The integrity rules came back with the table.
        assert!(conn.execute("DELETE FROM trial WHERE id = 't1'", []).is_err());
        assert!(
            conn.execute("UPDATE trial SET request_hash = 'x' WHERE id = 't1'", [])
                .is_err()
        );
        // The new origin is allowed, and references are still enforced.
        conn.execute(
            "INSERT INTO trial (id, expression_id, settings_json, request_hash, kind, origin, created_at, updated_at)
             VALUES ('t3', 'e1', '{}', 'r3', 'selection', 'auto', 3, 3)",
            [],
        )
        .unwrap();
        assert!(
            conn.execute(
                "INSERT INTO trial_tag (trial_id, tag) VALUES ('missing', 'x')",
                []
            )
            .is_err()
        );
        let tagged: String = conn
            .query_row("SELECT trial_id FROM trial_tag", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tagged, "t1");
    }

    #[test]
    fn migrates_once_and_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pitwall.db");
        {
            let s = Store::open(&path).unwrap();
            assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
            assert_eq!(
                s.meta("app_version").unwrap().as_deref(),
                Some(env!("CARGO_PKG_VERSION"))
            );
            s.set_meta("k", "v").unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.meta("k").unwrap().as_deref(), Some("v"));
        assert!(s.integrity_check().unwrap().is_empty());
        let mode: String = s
            .conn()
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }

    #[test]
    fn refuses_a_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pitwall.db");
        drop(Store::open(&path).unwrap());
        {
            let c = Connection::open(&path).unwrap();
            c.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
        }
        assert!(matches!(Store::open(&path), Err(StoreError::TooNew { .. })));
    }
}
