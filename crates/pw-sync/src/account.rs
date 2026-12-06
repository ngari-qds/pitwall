//! Your account's own figures from BRAIN: the alphas in each pyramid this quarter, each pyramid's
//! multiplier, daily simulations (for the streak) and submissions, and your Genius level. Each part
//! is fetched on its own; one BRAIN will not give is noted and the rest are kept.

use chrono::{Datelike, Duration, NaiveDate, Utc};
use pw_brain::{Activity, ActivityKind};
use pw_governor::Governor;
use pw_session::SessionManager;
use pw_store::account::{AccountActivity, streak};
use pw_store::{Store, now_ms};
use serde::Serialize;

use crate::SyncError;
use crate::catalog::call;

/// How far back simulation records are asked for, widening while the streak reaches the oldest day.
const STREAK_WINDOWS: [i64; 4] = [120, 400, 1_200, 4_000];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountReport {
    pub quarter: String,
    pub pyramids: Option<usize>,
    pub active_pyramids: Option<usize>,
    pub streak: Option<u32>,
    pub streak_at_least: bool,
    pub submissions: Option<u32>,
    /// Parts BRAIN would not give, with the reason.
    pub unavailable: Vec<String>,
}

fn quarter_start(today: NaiveDate) -> NaiveDate {
    let month = (today.month0() / 3) * 3 + 1;
    NaiveDate::from_ymd_opt(today.year(), month, 1).unwrap_or(today)
}

/// Fetches the account figures and stores them. Only a long rate-limit pause fails the run.
pub async fn sync_account(
    session: &SessionManager,
    store: &Store,
    governor: Option<&Governor>,
    progress: &(dyn Fn(&str) + Sync),
) -> Result<AccountReport, SyncError> {
    let today = Utc::now().date_naive();
    let start = quarter_start(today);
    let fmt = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    let (start_s, today_s) = (fmt(start), fmt(today));
    let quarter = format!("{}Q{}", today.year(), today.month0() / 3 + 1);
    let mut a = AccountActivity {
        fetched_at: now_ms(),
        quarter: quarter.clone(),
        quarter_start: start_s.clone(),
        quarter_end: today_s.clone(),
        ..AccountActivity::default()
    };
    let mut requests = 0;
    let note = |a: &mut AccountActivity, part: &str, e: SyncError| -> Result<(), SyncError> {
        if let SyncError::Wait(_) = e {
            return Err(e);
        }
        a.errors.insert(part.into(), e.to_string());
        Ok(())
    };

    progress("Step 1 of 4 · pyramid counts this quarter");
    match call(session, governor, &mut requests, |c| {
        let (s, t) = (start_s.clone(), today_s.clone());
        async move { c.pyramid_alphas(&s, &t).await }
    })
    .await
    {
        Ok(p) => a.pyramids = Some(p),
        Err(e) => note(&mut a, "pyramids", e)?,
    }
    progress("Step 2 of 4 · pyramid multipliers");
    match call(session, governor, &mut requests, |c| async move {
        c.pyramid_multipliers().await
    })
    .await
    {
        Ok(m) => a.multipliers = Some(m),
        Err(e) => note(&mut a, "multipliers", e)?,
    }

    // The streak: ask further back only while the run reaches the oldest day returned.
    let day = pw_store::series::day_number(&today_s).unwrap_or_default();
    for (i, back) in STREAK_WINDOWS.iter().enumerate() {
        progress(&format!("Step 3 of 4 · daily simulations, last {back} days"));
        let since = fmt(today - Duration::days(*back));
        let got: Result<Activity, SyncError> = call(session, governor, &mut requests, |c| {
            let s = since.clone();
            async move { c.activity(ActivityKind::Simulations, Some(&s)).await }
        })
        .await;
        match got {
            Ok(sims) if sims.is_daily() => {
                let s = streak(&sims.days, day, pw_store::series::day_number(&since));
                a.simulations = Some(sims);
                a.simulations_since = Some(since);
                if !s.at_least {
                    break;
                }
            }
            // A wider window answered by week or month: keep the daily one already held.
            Ok(_) if i > 0 => break,
            Ok(sims) => {
                a.simulations = Some(sims);
                a.simulations_since = Some(since);
                break;
            }
            Err(e) if i > 0 => {
                if let SyncError::Wait(_) = e {
                    return Err(e);
                }
                break;
            }
            Err(e) => {
                note(&mut a, "simulations", e)?;
                break;
            }
        }
    }

    progress("Step 4 of 4 · daily submissions and Genius level");
    let before = fmt(start - Duration::days(1));
    match call(session, governor, &mut requests, |c| {
        let s = before.clone();
        async move { c.activity(ActivityKind::Submissions, Some(&s)).await }
    })
    .await
    {
        Ok(s) => a.submissions = Some(s),
        Err(e) => note(&mut a, "submissions", e)?,
    }
    match call(session, governor, &mut requests, |c| async move {
        c.genius_level().await
    })
    .await
    {
        Ok(level) => a.genius_level = level,
        Err(e) => note(&mut a, "level", e)?,
    }

    store.save_account_activity(&a)?;
    let s = a.simulations.as_ref().filter(|s| s.is_daily()).map(|s| {
        streak(
            &s.days,
            day,
            a.simulations_since
                .as_deref()
                .and_then(pw_store::series::day_number),
        )
    });
    Ok(AccountReport {
        quarter,
        pyramids: a
            .pyramids
            .as_ref()
            .map(|p| p.iter().filter(|p| p.alphas > 0).count()),
        active_pyramids: a
            .pyramids
            .as_ref()
            .map(|p| p.iter().filter(|p| p.alphas >= 3).count()),
        streak: s.map(|s| s.current),
        streak_at_least: s.is_some_and(|s| s.at_least),
        submissions: a.submissions.as_ref().filter(|s| s.is_daily()).map(|s| {
            s.days
                .iter()
                .filter(|(d, _)| d.as_str() >= start_s.as_str())
                .map(|(_, n)| *n)
                .sum()
        }),
        unavailable: a.errors.iter().map(|(k, v)| format!("{k}: {v}")).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarters_start_on_their_first_month() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(quarter_start(d(2026, 10, 23)), d(2026, 10, 1));
        assert_eq!(quarter_start(d(2026, 3, 31)), d(2026, 1, 1));
        assert_eq!(quarter_start(d(2026, 6, 1)), d(2026, 4, 1));
    }
}
