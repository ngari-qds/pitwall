//! Where Pitwall keeps its files. Shared by the desktop app and the CLI.

use std::path::{Path, PathBuf};

/// The default data directory:
///
/// * macOS: `~/Library/Application Support/Pitwall`
/// * Windows: `%APPDATA%\Pitwall`
/// * Linux and others: `$XDG_DATA_HOME/pitwall`, else `~/.local/share/pitwall`
pub fn default_home() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        var("APPDATA").map(|d| d.join("Pitwall"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support/Pitwall"))
    } else {
        var("XDG_DATA_HOME")
            .map(|d| d.join("pitwall"))
            .or_else(|| var("HOME").map(|h| h.join(".local/share/pitwall")))
    }
}

/// `profile.json` and the renewal lock. No secrets live here.
pub fn session_dir(home: &Path) -> PathBuf {
    home.join("session")
}

/// One database per BRAIN account, so switching accounts never mixes research records.
pub fn account_db(home: &Path, user_id: &str) -> PathBuf {
    let safe: String = user_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    home.join("accounts").join(safe).join("pitwall.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_paths_cannot_escape_the_home() {
        let p = account_db(Path::new("/h"), "../../etc");
        assert_eq!(p, Path::new("/h/accounts/______etc/pitwall.db"));
    }
}
