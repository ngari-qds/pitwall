//! Backups of an account's database, safe while Pitwall runs.
//!
//! A backup is a consistent snapshot written with SQLite's `VACUUM INTO` (compact, and readable on
//! its own), kept in `backups/` beside the database. Restoring copies a backup into the live
//! database through SQLite's online-backup API, so every open connection (the app, the CLI) sees
//! the restored records at once; the current state is snapshotted first, so a restore can itself
//! be undone. Automatic backups follow your policy (off, daily or weekly; the newest few kept),
//! and the snapshots Pitwall takes on its own (before a reset or a restore) keep only the last two,
//! so the folder never fills the disk. Backups you take yourself stay until you delete them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;

use crate::{Result, Store, StoreError, now_ms};

/// Automatic backups kept unless you choose otherwise (yours are never removed automatically).
pub const KEEP_AUTO: usize = 2;
/// Snapshots taken before a restore that are kept.
pub const KEEP_BEFORE_RESTORE: usize = 2;
/// Snapshots taken before a reset of fetched data that are kept.
pub const KEEP_SAFETY: usize = 2;
const LAST_AUTO_KEY: &str = "backup.last_auto";
const POLICY_KEY: &str = "backup.policy";

/// How often an automatic backup is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Every {
    Off,
    Day,
    #[default]
    Week,
}

impl Every {
    fn ms(self) -> Option<i64> {
        match self {
            Every::Off => None,
            Every::Day => Some(24 * 3_600_000),
            Every::Week => Some(7 * 24 * 3_600_000),
        }
    }
}

/// Your automatic-backup policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupPolicy {
    pub every: Every,
    /// Automatic backups kept, 1 to 10.
    pub keep: usize,
}

impl Default for BackupPolicy {
    fn default() -> Self {
        Self {
            every: Every::Week,
            keep: KEEP_AUTO,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupKind {
    /// Asked for.
    Manual,
    /// Daily, kept [`KEEP_AUTO`] deep.
    Auto,
    /// Taken just before a restore, so the restore can be undone.
    BeforeRestore,
    /// Taken by Pitwall before it clears data (a reset), so that can be undone; the last
    /// [`KEEP_SAFETY`] are kept.
    Safety,
}

impl BackupKind {
    fn tag(self) -> &'static str {
        match self {
            BackupKind::Manual => "manual",
            BackupKind::Auto => "auto",
            BackupKind::BeforeRestore => "before-restore",
            BackupKind::Safety => "safety",
        }
    }

    fn from_name(name: &str) -> Self {
        if name.contains("-auto") {
            BackupKind::Auto
        } else if name.contains("-before-restore") {
            BackupKind::BeforeRestore
        } else if name.contains("-safety") {
            BackupKind::Safety
        } else {
            BackupKind::Manual
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub name: String,
    pub path: PathBuf,
    pub kind: BackupKind,
    pub bytes: u64,
    /// Unix ms, from the file.
    pub created_at: i64,
    /// The database schema version inside.
    pub schema_version: Option<u32>,
}

/// Where backups of the database at `db` are kept.
pub fn backups_dir(db: &Path) -> PathBuf {
    db.parent().unwrap_or_else(|| Path::new(".")).join("backups")
}

/// `YYYYMMDD-HHMMSS` in UTC, for file names.
pub fn stamp(ms: i64) -> String {
    let secs = ms / 1000;
    let day = (secs.div_euclid(86_400)) as i32;
    let t = secs.rem_euclid(86_400);
    format!(
        "{}-{:02}{:02}{:02}",
        crate::series::date_string(day).replace('-', ""),
        t / 3600,
        (t / 60) % 60,
        t % 60
    )
}

fn info(path: &Path) -> Option<BackupInfo> {
    let name = path.file_name()?.to_str()?.to_string();
    if !name.starts_with("pitwall-") || !name.ends_with(".db") {
        return None;
    }
    let meta = std::fs::metadata(path).ok()?;
    let created_at = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    let schema_version = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .ok()
        .and_then(|c| c.pragma_query_value(None, "user_version", |r| r.get(0)).ok());
    Some(BackupInfo {
        kind: BackupKind::from_name(&name),
        name,
        path: path.to_path_buf(),
        bytes: meta.len(),
        created_at,
        schema_version,
    })
}

/// Backups of the database at `db`, newest first.
pub fn list(db: &Path) -> Result<Vec<BackupInfo>> {
    let dir = backups_dir(db);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    let mut out: Vec<BackupInfo> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| info(&e.path()))
        .collect();
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.name.cmp(&a.name)));
    Ok(out)
}

/// The backup called `name` (a bare file name; no paths).
pub fn find(db: &Path, name: &str) -> Result<BackupInfo> {
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err(StoreError::Invalid(format!("not a backup name: {name}")));
    }
    info(&backups_dir(db).join(name)).ok_or_else(|| StoreError::NotFound(format!("backup {name}")))
}

/// Writes a consistent, compact copy of the database at `db` to `dest` (which must not exist).
/// It reads through its own connection, so the app keeps writing while it runs.
pub fn snapshot(db: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        return Err(StoreError::Invalid(format!("{} already exists", dest.display())));
    }
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| StoreError::Invalid(format!("{}: {e}", dir.display())))?;
    }
    let target = dest
        .to_str()
        .ok_or_else(|| StoreError::Invalid("the backup path is not valid text".into()))?;
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    conn.execute("VACUUM INTO ?1", [target])?;
    Ok(())
}

impl Store {
    /// Takes a backup of this store (whose file is `db`) into its backups folder.
    pub fn backup(&self, db: &Path, kind: BackupKind) -> Result<BackupInfo> {
        let mut name = format!("pitwall-{}-{}.db", stamp(now_ms()), kind.tag());
        let dir = backups_dir(db);
        let mut n = 1;
        while dir.join(&name).exists() {
            n += 1;
            name = format!("pitwall-{}-{}-{n}.db", stamp(now_ms()), kind.tag());
        }
        let path = dir.join(&name);
        snapshot(db, &path)?;
        match kind {
            BackupKind::Auto => {
                self.set_meta(LAST_AUTO_KEY, &now_ms().to_string())?;
                prune(db, BackupKind::Auto, self.backup_policy()?.keep)?;
            }
            BackupKind::Safety => {
                prune(db, BackupKind::Safety, KEEP_SAFETY)?;
            }
            BackupKind::BeforeRestore => {
                prune(db, BackupKind::BeforeRestore, KEEP_BEFORE_RESTORE)?;
            }
            BackupKind::Manual => {}
        }
        info(&path).ok_or_else(|| StoreError::Invalid(format!("the backup {name} could not be read back")))
    }

    /// Your automatic-backup policy (weekly, the newest two kept, unless you chose otherwise).
    pub fn backup_policy(&self) -> Result<BackupPolicy> {
        let mut p: BackupPolicy = self
            .meta(POLICY_KEY)?
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        p.keep = p.keep.clamp(1, 10);
        Ok(p)
    }

    /// Sets the policy and removes automatic backups beyond what it keeps.
    pub fn set_backup_policy(&self, db: &Path, policy: BackupPolicy) -> Result<BackupPolicy> {
        let policy = BackupPolicy {
            keep: policy.keep.clamp(1, 10),
            ..policy
        };
        self.set_meta(POLICY_KEY, &serde_json::to_string(&policy)?)?;
        self.prune_backups(db)?;
        Ok(policy)
    }

    /// Removes what the policies no longer keep: automatic backups beyond yours, and Pitwall's own
    /// snapshots beyond the last two of each kind. Returns how many files were removed.
    pub fn prune_backups(&self, db: &Path) -> Result<usize> {
        Ok(prune(db, BackupKind::Auto, self.backup_policy()?.keep)?
            + prune(db, BackupKind::BeforeRestore, KEEP_BEFORE_RESTORE)?
            + prune(db, BackupKind::Safety, KEEP_SAFETY)?)
    }

    /// An automatic backup when the policy says one is due; the old ones it no longer keeps are
    /// removed either way.
    pub fn auto_backup_if_due(&self, db: &Path) -> Result<Option<BackupInfo>> {
        self.prune_backups(db)?;
        let Some(every) = self.backup_policy()?.every.ms() else {
            return Ok(None);
        };
        let last: i64 = self
            .meta(LAST_AUTO_KEY)?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if now_ms() - last < every {
            return Ok(None);
        }
        self.backup(db, BackupKind::Auto).map(Some)
    }

    /// Replaces this store's records with a backup's. The current state is backed up first (and
    /// returned), the backup is checked before anything changes, and every open connection sees
    /// the restored records. A backup from an older Pitwall is migrated forward.
    pub fn restore_from(&self, db: &Path, backup: &Path) -> Result<BackupInfo> {
        let src = Connection::open_with_flags(backup, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let problems: Vec<String> = {
            let mut stmt = src.prepare("PRAGMA integrity_check")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?
                .into_iter()
                .filter(|r| r != "ok")
                .collect()
        };
        if !problems.is_empty() {
            return Err(StoreError::Invalid(format!(
                "the backup is damaged and was not restored: {}",
                problems.join("; ")
            )));
        }
        let theirs: u32 = src.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let ours = self.schema_version()?;
        if theirs > ours {
            return Err(StoreError::Invalid(format!(
                "the backup comes from a newer Pitwall (schema {theirs}, this one {ours}); update Pitwall first"
            )));
        }
        let undo = self.backup(db, BackupKind::BeforeRestore)?;
        {
            let mut conn = self.conn();
            let b = rusqlite::backup::Backup::new(&src, &mut conn)?;
            b.run_to_completion(256, Duration::from_millis(10), None)?;
        }
        let mut conn = self.conn();
        crate::migrate(&mut conn)?;
        Ok(undo)
    }
}

/// Deletes one backup by name (a bare file name).
pub fn delete(db: &Path, name: &str) -> Result<()> {
    let b = find(db, name)?;
    std::fs::remove_file(&b.path).map_err(|e| StoreError::Invalid(format!("{}: {e}", b.path.display())))
}

/// Removes backups of one kind beyond the newest `keep`.
pub fn prune(db: &Path, kind: BackupKind, keep: usize) -> Result<usize> {
    let mut removed = 0;
    for b in list(db)?.into_iter().filter(|b| b.kind == kind).skip(keep) {
        if std::fs::remove_file(&b.path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

/// The sync service a path sits in (OneDrive, Dropbox, iCloud Drive, Google Drive…), if any. A live
/// database in a synced folder can be copied half-written and corrupted.
pub fn synced_folder(path: &Path) -> Option<&'static str> {
    const SERVICES: [(&str, &str); 9] = [
        ("onedrive", "OneDrive"),
        ("dropbox", "Dropbox"),
        ("icloud drive", "iCloud Drive"),
        ("mobile documents", "iCloud Drive"),
        ("google drive", "Google Drive"),
        ("googledrive", "Google Drive"),
        ("box sync", "Box"),
        ("pcloud", "pCloud"),
        ("mega", "MEGA"),
    ];
    path.components().find_map(|c| {
        let part = c.as_os_str().to_string_lossy().to_ascii_lowercase();
        SERVICES
            .iter()
            .find(|(k, _)| {
                part == *k || part.starts_with(&format!("{k} ")) || part.starts_with(&format!("{k}-"))
            })
            .map(|(_, v)| *v)
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn synced_folders_are_recognised() {
        assert_eq!(
            synced_folder(Path::new("/Users/a/Dropbox/pitwall")),
            Some("Dropbox")
        );
        assert_eq!(
            synced_folder(Path::new("C:/Users/a/OneDrive - Acme/Pitwall")),
            Some("OneDrive")
        );
        assert_eq!(
            synced_folder(Path::new(
                "/Users/a/Library/Mobile Documents/com~apple~CloudDocs/x"
            )),
            Some("iCloud Drive")
        );
        assert_eq!(synced_folder(Path::new("/home/a/.local/share/pitwall")), None);
        assert_eq!(synced_folder(Path::new("/home/a/megadata/pitwall")), None);
    }

    #[test]
    fn backups_restore_and_undo() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("accounts/u/pitwall.db");
        let store = Store::open(&db).unwrap();
        store.set_meta("note", "first").unwrap();
        let b = store.backup(&db, BackupKind::Manual).unwrap();
        assert_eq!(b.kind, BackupKind::Manual);
        assert_eq!(b.schema_version, Some(store.schema_version().unwrap()));
        store.set_meta("note", "second").unwrap();

        // Another connection (the CLI, say) sees the restored records.
        let other = Store::open(&db).unwrap();
        assert_eq!(other.meta("note").unwrap().as_deref(), Some("second"));
        let undo = store.restore_from(&db, &b.path).unwrap();
        assert_eq!(undo.kind, BackupKind::BeforeRestore);
        assert_eq!(store.meta("note").unwrap().as_deref(), Some("first"));
        assert_eq!(other.meta("note").unwrap().as_deref(), Some("first"));
        // And the restore can be undone.
        store.restore_from(&db, &undo.path).unwrap();
        assert_eq!(store.meta("note").unwrap().as_deref(), Some("second"));

        // Daily backups: one when due, none again the same day, at most KEEP_AUTO kept.
        assert!(store.auto_backup_if_due(&db).unwrap().is_some());
        assert!(store.auto_backup_if_due(&db).unwrap().is_none());
        // The policy decides: off writes none, and only the newest kept stay.
        store
            .set_backup_policy(
                &db,
                BackupPolicy {
                    every: Every::Off,
                    keep: 1,
                },
            )
            .unwrap();
        store.set_meta(LAST_AUTO_KEY, "0").unwrap();
        assert!(store.auto_backup_if_due(&db).unwrap().is_none(), "off");
        for _ in 0..3 {
            store.backup(&db, BackupKind::Safety).unwrap();
        }
        assert_eq!(
            list(&db)
                .unwrap()
                .iter()
                .filter(|b| b.kind == BackupKind::Safety)
                .count(),
            KEEP_SAFETY
        );
        for _ in 0..KEEP_AUTO + 2 {
            store.backup(&db, BackupKind::Auto).unwrap();
        }
        let all = list(&db).unwrap();
        assert_eq!(
            all.iter().filter(|b| b.kind == BackupKind::Auto).count(),
            1,
            "the policy keeps one"
        );
        store.set_backup_policy(&db, BackupPolicy::default()).unwrap();
        for _ in 0..KEEP_AUTO + 2 {
            store.backup(&db, BackupKind::Auto).unwrap();
        }
        let all = list(&db).unwrap();
        assert_eq!(
            all.iter().filter(|b| b.kind == BackupKind::Auto).count(),
            KEEP_AUTO
        );
        assert!(
            all.iter().any(|b| b.kind == BackupKind::Manual),
            "manual backups are kept"
        );
        assert!(find(&db, "../pitwall.db").is_err());

        // A damaged file is refused before anything changes.
        let bad = backups_dir(&db).join("pitwall-bad-manual.db");
        std::fs::write(&bad, b"not a database").unwrap();
        assert!(store.restore_from(&db, &bad).is_err());
        assert_eq!(store.meta("note").unwrap().as_deref(), Some("second"));
    }
}
