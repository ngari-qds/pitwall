//! Your account's own figures as BRAIN last reported them: the alphas in each pyramid this quarter,
//! each pyramid's multiplier, your daily simulations and submissions and your Genius level. Pyramids
//! and the Genius tracker read these first; nothing here is estimated.

use std::collections::BTreeMap;

use pw_brain::{Activity, PyramidCount, PyramidMultiplier};
use serde::{Deserialize, Serialize};

use crate::{Result, Store};

/// Where the snapshot lives in the `meta` table.
pub const ACCOUNT_KEY: &str = "brain.account";

/// One fetch of the account figures. A part BRAIN would not give (not exposed for this account, or
/// failed) is `None`, with the reason in `errors`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountActivity {
    /// Milliseconds since the epoch.
    pub fetched_at: i64,
    /// The quarter the pyramid counts cover (`2026Q4`), from its first day to the fetch day.
    pub quarter: String,
    pub quarter_start: String,
    pub quarter_end: String,
    pub pyramids: Option<Vec<PyramidCount>>,
    pub multipliers: Option<Vec<PyramidMultiplier>>,
    pub simulations: Option<Activity>,
    pub submissions: Option<Activity>,
    pub genius_level: Option<String>,
    /// The day the simulation records were asked from: a streak reaching it may be longer.
    pub simulations_since: Option<String>,
    #[serde(default)]
    pub errors: BTreeMap<String, String>,
}

impl Store {
    /// The last account figures fetched from BRAIN, if any.
    pub fn account_activity(&self) -> Result<Option<AccountActivity>> {
        Ok(self
            .meta(ACCOUNT_KEY)?
            .and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn save_account_activity(&self, a: &AccountActivity) -> Result<()> {
        self.set_meta(ACCOUNT_KEY, &serde_json::to_string(a)?)
    }
}

/// A run of days with at least one simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Streak {
    /// The run ending on the latest active day, when that day is today or yesterday; else 0.
    pub current: u32,
    /// The longest run in the records.
    pub longest: u32,
    /// The current run reaches the first day asked for, so it may be longer.
    pub at_least: bool,
}

/// Streaks from daily counts (`YYYY-MM-DD`, any order). `today` and `since` are day numbers; `since`
/// is the day the records were asked from (records start the day after it).
pub fn streak(days: &[(String, u32)], today: i32, since: Option<i32>) -> Streak {
    let active: std::collections::BTreeSet<i32> = days
        .iter()
        .filter(|(_, n)| *n > 0)
        .filter_map(|(d, _)| crate::series::day_number(d))
        .collect();
    let mut longest = 0;
    let mut run = 0;
    let mut prev: Option<i32> = None;
    for &d in &active {
        run = if prev == Some(d - 1) { run + 1 } else { 1 };
        longest = longest.max(run);
        prev = Some(d);
    }
    // BRAIN dates its records in its own time zone, a day either side of UTC.
    let Some(&last) = active.iter().next_back() else {
        return Streak::default();
    };
    if last < today - 1 {
        return Streak {
            longest,
            ..Streak::default()
        };
    }
    let mut current = 0;
    let mut d = last;
    while active.contains(&d) {
        current += 1;
        d -= 1;
    }
    Streak {
        current,
        longest,
        at_least: since.is_some_and(|s| d <= s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::series::day_number;

    fn days(list: &[(&str, u32)]) -> Vec<(String, u32)> {
        list.iter().map(|(d, n)| (d.to_string(), *n)).collect()
    }

    #[test]
    fn the_streak_counts_back_from_today_or_yesterday() {
        let today = day_number("2026-10-23").unwrap();
        let recs = days(&[
            ("2026-10-18", 4),
            ("2026-10-19", 0),
            ("2026-10-20", 7),
            ("2026-10-21", 9),
            ("2026-10-22", 1),
        ]);
        let s = streak(&recs, today, None);
        assert_eq!((s.current, s.longest, s.at_least), (3, 3, false));
        // Broken two days ago: no current streak, the longest stays.
        let s = streak(&recs[..3], today, None);
        assert_eq!((s.current, s.longest), (0, 1));
        assert_eq!(streak(&[], today, None), Streak::default());
    }

    #[test]
    fn a_streak_reaching_the_first_day_asked_is_at_least() {
        let today = day_number("2026-10-23").unwrap();
        let recs = days(&[("2026-10-21", 3), ("2026-10-22", 2), ("2026-10-23", 5)]);
        let s = streak(&recs, today, day_number("2026-10-20"));
        assert_eq!((s.current, s.at_least), (3, true));
        let s = streak(&recs, today, day_number("2026-10-01"));
        assert!(!s.at_least);
    }
}
