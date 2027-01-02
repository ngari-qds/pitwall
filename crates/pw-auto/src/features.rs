//! Build-time feature locking.
//!
//! A shared build hides a feature by setting `PITWALL_LOCK` at compile time to a comma-separated
//! list of feature ids (for example `PITWALL_LOCK=ladder`). A locked feature's screen is compiled
//! out of the web view, its IPC command refuses, and its CLI subcommand is absent — it is not
//! present in that build, not merely disabled. The list is baked in at compile time; the empty
//! default locks the China lab unless the private owner ID is configured.
//!
//! This module is the single source of truth the desktop commands and the CLI read. The web view
//! reads the same list through the `features` IPC command and a Vite compile-time define, so a
//! locked screen's code is tree-shaken out of the bundle too.

/// A feature a shared build can lock out: the id used in `PITWALL_LOCK`, and a human label.
pub struct Feature {
    pub id: &'static str,
    pub label: &'static str,
}

/// Every feature that can be locked out of a build. Add a row to make a feature lockable.
pub const LOCKABLE: &[Feature] = &[
    Feature { id: "research-pilot", label: "Research Pilot" },
    Feature { id: "china-lab", label: "China Alpha Factor Lab" },
    Feature { id: "spc-research", label: "SPC Research Studio" },
    Feature {
        id: "ladder",
        label: "Operator Ladder",
    },
    Feature {
        id: "advanced-alpha",
        label: "Advanced alpha methods",
    },
    Feature {
        // Owner-only tools (issuing licences). Lock this out of every public release so the capability
        // is absent, not merely hidden — issuing is impossible in a locked build even with a key file.
        id: "owner",
        label: "Owner tools",
    },
];

/// The comma-separated ids locked at compile time (`PITWALL_LOCK`), or none.
const LOCKED: Option<&str> = option_env!("PITWALL_LOCK");

fn ids(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').map(str::trim).filter(|s| !s.is_empty())
}

fn locked_in(list: Option<&str>, id: &str) -> bool {
    list.is_some_and(|l| ids(l).any(|f| f.eq_ignore_ascii_case(id)))
}

/// Whether `id` is locked out of this build (absent from the web view and the CLI; its IPC
/// command refuses).
pub fn is_locked(id: &str) -> bool {
    locked_in(LOCKED, id) || (id.eq_ignore_ascii_case("china-lab") && china_lab_private_lock())
}

fn china_lab_private_lock() -> bool {
    option_env!("PITWALL_CHINA_LAB_OWNER").is_none_or(|owner| owner.trim().is_empty())
        || locked_in(LOCKED, "owner")
}

/// Whether `id` is present in this build.
pub fn is_enabled(id: &str) -> bool {
    !is_locked(id)
}

/// Every locked feature id in this build, lowercased, in the order `PITWALL_LOCK` gives them.
pub fn locked() -> Vec<String> {
    let mut locked: Vec<_> = LOCKED
        .into_iter()
        .flat_map(ids)
        .map(str::to_ascii_lowercase)
        .collect();
    if china_lab_private_lock() && !locked_in(LOCKED, "china-lab") {
        locked.push("china-lab".into());
    }
    locked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_list_is_parsed_case_and_space_insensitively() {
        assert!(locked_in(Some("ladder"), "ladder"));
        assert!(locked_in(Some(" Ladder , music "), "ladder"));
        assert!(locked_in(Some("music,ladder"), "LADDER"));
        assert!(!locked_in(Some("music"), "ladder"));
        assert!(!locked_in(Some(""), "ladder"));
        assert!(!locked_in(None, "ladder"));
    }

    #[test]
    fn an_ordinary_build_locks_the_private_lab() {
        assert!(is_enabled("ladder"));
        assert!(!is_locked("ladder"));
        assert!(is_locked("CHINA-LAB"));
        assert_eq!(locked(), ["china-lab"]);
    }
}
