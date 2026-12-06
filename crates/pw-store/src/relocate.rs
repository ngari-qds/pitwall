//! Moving the data folder, and removing an account's data (roadmap 12.4).
//!
//! A move copies the data folder to a new place: every account's database as a consistent snapshot
//! (SQLite's `VACUUM INTO`, safe while the app has it open), everything else as files. The default
//! data folder then holds a pointer (`location.txt`) to the new place, read at start-up by the app
//! and the CLI; the old copy is left where it was until you remove it. `PITWALL_HOME` still wins.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{Result, StoreError, backup, paths};

/// The pointer file in the default data folder.
pub const POINTER: &str = "location.txt";
/// Each account's database file name.
const DB_FILE: &str = "pitwall.db";

/// The data folder to use: `PITWALL_HOME` (or an explicit one) if given, else where a move pointed
/// the default folder, else the default folder.
pub fn resolve_home(explicit: Option<PathBuf>) -> Option<PathBuf> {
    explicit
        .or_else(|| {
            std::env::var_os("PITWALL_HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| paths::default_home().map(|d| pointed(&d).unwrap_or(d)))
}

/// Where a pointer in `default` sends the data folder, when it names an existing absolute folder.
pub fn pointed(default: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(default.join(POINTER)).ok()?;
    let p = PathBuf::from(text.trim());
    (p.is_absolute() && p.is_dir()).then_some(p)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveReport {
    pub from: String,
    pub to: String,
    pub databases: usize,
    pub files: usize,
    pub bytes: u64,
    /// Where the pointer was written (the default data folder), if one was needed.
    pub pointer: Option<String>,
    /// The sync service the new folder sits in, if any.
    pub synced: Option<&'static str>,
}

fn invalid(m: impl Into<String>) -> StoreError {
    StoreError::Invalid(m.into())
}

fn io(p: &Path, e: std::io::Error) -> StoreError {
    invalid(format!("{}: {e}", p.display()))
}

/// Checks a move's target: absolute, not inside the data folder (or the other way round), and
/// either missing or an empty folder.
pub fn check_target(from: &Path, to: &Path) -> Result<()> {
    if !to.is_absolute() {
        return Err(invalid("the new data folder must be a full path"));
    }
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (f, t) = (canon(from), canon(to));
    if t.starts_with(&f) || f.starts_with(&t) {
        return Err(invalid(
            "the new data folder cannot be inside the current one, or hold it",
        ));
    }
    if to.exists() {
        if !to.is_dir() {
            return Err(invalid(format!("{} is a file", to.display())));
        }
        if std::fs::read_dir(to).map_err(|e| io(to, e))?.next().is_some() {
            return Err(invalid(format!(
                "{} is not empty; choose an empty or new folder",
                to.display()
            )));
        }
    }
    Ok(())
}

/// Copies the data folder `from` to `to` (see [`check_target`]): each account's database as a
/// consistent snapshot, its write-ahead files left out, every other file as it is. `from` is not
/// changed.
pub fn copy_home(from: &Path, to: &Path) -> Result<MoveReport> {
    check_target(from, to)?;
    let mut report = MoveReport {
        from: from.display().to_string(),
        to: to.display().to_string(),
        databases: 0,
        files: 0,
        bytes: 0,
        pointer: None,
        synced: backup::synced_folder(to),
    };
    std::fs::create_dir_all(to).map_err(|e| io(to, e))?;
    copy_dir(from, to, true, &mut report)?;
    Ok(report)
}

fn copy_dir(src: &Path, dst: &Path, top: bool, report: &mut MoveReport) -> Result<()> {
    for entry in std::fs::read_dir(src).map_err(|e| io(src, e))? {
        let entry = entry.map_err(|e| io(src, e))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let target = dst.join(&*name);
        let kind = entry.file_type().map_err(|e| io(&path, e))?;
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| io(&target, e))?;
            copy_dir(&path, &target, false, report)?;
            continue;
        }
        // The pointer stays with the default folder; a database's live journal is in its snapshot.
        if top && name == POINTER {
            continue;
        }
        if name.ends_with(&format!("{DB_FILE}-wal"))
            || name.ends_with(&format!("{DB_FILE}-shm"))
            || name.ends_with(&format!("{DB_FILE}-journal"))
        {
            continue;
        }
        if name == DB_FILE {
            backup::snapshot(&path, &target)?;
            report.databases += 1;
        } else {
            std::fs::copy(&path, &target).map_err(|e| io(&path, e))?;
            report.files += 1;
        }
        report.bytes += std::fs::metadata(&target).map_or(0, |m| m.len());
    }
    Ok(())
}

/// Points the default data folder `default` at `to` (writing its `location.txt`), or removes the
/// pointer when `to` is the default folder itself. Returns where the pointer was written.
pub fn point(default: &Path, to: &Path) -> Result<Option<PathBuf>> {
    let pointer = default.join(POINTER);
    if default == to {
        if pointer.exists() {
            std::fs::remove_file(&pointer).map_err(|e| io(&pointer, e))?;
        }
        return Ok(None);
    }
    std::fs::create_dir_all(default).map_err(|e| io(default, e))?;
    std::fs::write(&pointer, format!("{}\n", to.display())).map_err(|e| io(&pointer, e))?;
    Ok(Some(pointer))
}

/// Size of a folder's files, recursively.
pub fn folder_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => folder_bytes(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Removes everything kept for one account in `home`: its database, write-ahead files and backups.
/// Returns the bytes removed.
pub fn remove_account_data(home: &Path, user_id: &str) -> Result<u64> {
    let db = paths::account_db(home, user_id);
    let Some(dir) = db.parent() else {
        return Ok(0);
    };
    if !dir.exists() {
        return Ok(0);
    }
    let bytes = folder_bytes(dir);
    std::fs::remove_dir_all(dir).map_err(|e| io(dir, e))?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    #[test]
    fn a_home_moves_with_consistent_databases_and_a_pointer() {
        let root = tempfile::tempdir().unwrap();
        let from = root.path().join("old");
        let db = paths::account_db(&from, "XY123");
        let store = Store::open(&db).unwrap();
        store.set_meta("probe", "kept").unwrap();
        std::fs::create_dir_all(from.join("exports")).unwrap();
        std::fs::write(from.join("exports/a.csv"), "x,y\n").unwrap();
        std::fs::write(from.join(POINTER), "/nowhere\n").unwrap();
        let to = root.path().join("new");
        // The store stays open (as the app keeps it) while it is copied.
        let r = copy_home(&from, &to).unwrap();
        assert_eq!((r.databases, r.files), (1, 1), "{r:?}");
        assert!(
            !to.join(POINTER).exists(),
            "the pointer stays with the default folder"
        );
        assert!(!to.join("accounts/XY123/pitwall.db-wal").exists());
        let moved = Store::open(paths::account_db(&to, "XY123")).unwrap();
        assert_eq!(moved.meta("probe").unwrap().as_deref(), Some("kept"));
        assert_eq!(
            std::fs::read_to_string(to.join("exports/a.csv")).unwrap(),
            "x,y\n"
        );
        // A second move into a folder that is not empty, or inside the old one, is refused.
        assert!(copy_home(&from, &to).is_err());
        assert!(copy_home(&from, &from.join("inner")).is_err());
        assert!(copy_home(&from, Path::new("relative")).is_err());
        // The pointer sends the default folder to the new one, and is removed on the way back.
        let default = root.path().join("default");
        let p = point(&default, &to).unwrap().unwrap();
        assert_eq!(pointed(&default).as_deref(), Some(to.as_path()));
        assert!(p.ends_with(POINTER));
        assert_eq!(
            resolve_home(Some(from.clone())),
            Some(from.clone()),
            "explicit wins"
        );
        point(&default, &default).unwrap();
        assert_eq!(pointed(&default), None);
        drop(store);
    }

    #[test]
    fn removing_an_account_takes_its_database_and_backups_and_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let db = paths::account_db(home, "XY123");
        let store = Store::open(&db).unwrap();
        store.backup(&db, backup::BackupKind::Manual).unwrap();
        drop(store);
        let other = paths::account_db(home, "OTHER1");
        drop(Store::open(&other).unwrap());
        let bytes = remove_account_data(home, "XY123").unwrap();
        assert!(bytes > 0);
        assert!(!db.parent().unwrap().exists());
        assert!(other.exists(), "another account's data stays");
        assert_eq!(
            remove_account_data(home, "XY123").unwrap(),
            0,
            "nothing left to remove"
        );
    }
}
