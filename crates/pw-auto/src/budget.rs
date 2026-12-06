//! The daily simulation budget, shared between running campaigns by how well each is doing.
//!
//! BRAIN's own daily quota (and the reserve kept for your manual work) is the governor's job. This
//! is what you choose to spend on campaigns each day, when you set one: it is shared between the
//! running campaigns in proportion to how often their recent simulations passed the screen
//! (Beta(1, 1) to start, so a new campaign gets an even share until it has a record). A campaign
//! that has used its share for the day waits until tomorrow; the others keep theirs.

use pw_store::Store;
use pw_store::campaigns::CampaignPace;
use serde::{Deserialize, Serialize};

/// Where the daily budget is kept (the store's `meta` table).
pub const DAILY_KEY: &str = "budget.daily";

/// How far back a campaign's record counts.
const WINDOW_DAYS: i64 = 7;
const DAY_MS: i64 = 86_400_000;

/// The simulations a day you allow campaigns, or `None` (no daily limit beyond BRAIN's quota).
pub fn daily(store: &Store) -> Option<u32> {
    store
        .meta(DAILY_KEY)
        .ok()
        .flatten()
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|n| *n > 0)
}

/// Sets the daily budget (`None` or 0 to remove it).
pub fn set_daily(store: &Store, n: Option<u32>) -> pw_store::Result<()> {
    store.set_meta(
        DAILY_KEY,
        &n.filter(|n| *n > 0).map(|n| n.to_string()).unwrap_or_default(),
    )
}

/// One campaign's part of today's budget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub campaign_id: String,
    pub name: String,
    /// Its recent pass rate, smoothed (0 to 1).
    pub rate: f64,
    /// Simulations it may send today.
    pub allowed: u32,
    pub sent_today: u32,
}

/// Today's budget plan: the daily total (if set) and each running campaign's share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub daily: Option<u32>,
    pub sent_today: u32,
    pub shares: Vec<Share>,
}

/// Shares `daily` between campaigns by their smoothed pass rates; each gets at least one.
pub fn shares(daily: u32, pace: &[CampaignPace]) -> Vec<Share> {
    let rates: Vec<f64> = pace
        .iter()
        .map(|p| (f64::from(p.passed) + 1.0) / (f64::from(p.judged) + 2.0))
        .collect();
    let total: f64 = rates.iter().sum();
    pace.iter()
        .zip(&rates)
        .map(|(p, r)| Share {
            campaign_id: p.campaign_id.clone(),
            name: p.name.clone(),
            rate: (r * 1000.0).round() / 1000.0,
            allowed: if total > 0.0 {
                ((f64::from(daily) * r / total).floor() as u32).max(1)
            } else {
                daily
            },
            sent_today: p.sent_today,
        })
        .collect()
}

fn day_start(now: i64) -> i64 {
    now - now.rem_euclid(DAY_MS)
}

/// Today's plan.
pub fn plan(store: &Store) -> pw_store::Result<Plan> {
    let now = pw_store::now_ms();
    let pace = store.campaign_pace(day_start(now), now - WINDOW_DAYS * DAY_MS)?;
    let daily = daily(store);
    Ok(Plan {
        daily,
        sent_today: pace.iter().map(|p| p.sent_today).sum(),
        shares: daily.map(|d| shares(d, &pace)).unwrap_or_default(),
    })
}

/// How many more simulations a campaign may send today: `None` when no daily budget is set.
pub fn allowance(store: &Store, campaign_id: &str) -> pw_store::Result<Option<usize>> {
    let Some(d) = daily(store) else { return Ok(None) };
    let now = pw_store::now_ms();
    let pace = store.campaign_pace(day_start(now), now - WINDOW_DAYS * DAY_MS)?;
    Ok(Some(
        shares(d, &pace)
            .into_iter()
            .find(|s| s.campaign_id == campaign_id)
            .map_or(0, |s| s.allowed.saturating_sub(s.sent_today) as usize),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pace(id: &str, judged: u32, passed: u32, sent: u32) -> CampaignPace {
        CampaignPace {
            campaign_id: id.into(),
            name: id.into(),
            sent_today: sent,
            judged,
            passed,
        }
    }

    #[test]
    fn the_better_campaign_gets_more_and_a_new_one_an_even_bet() {
        let s = shares(
            100,
            &[
                pace("good", 40, 30, 0),
                pace("poor", 40, 2, 0),
                pace("new", 0, 0, 0),
            ],
        );
        let get = |id: &str| s.iter().find(|x| x.campaign_id == id).unwrap().allowed;
        assert!(get("good") > get("new") && get("new") > get("poor"), "{s:?}");
        assert!(s.iter().map(|x| x.allowed).sum::<u32>() <= 100);
        // Everyone gets at least one.
        let tiny = shares(1, &[pace("a", 10, 9, 0), pace("b", 10, 0, 0)]);
        assert!(tiny.iter().all(|x| x.allowed >= 1));
    }

    #[test]
    fn the_day_starts_at_midnight_utc() {
        assert_eq!(day_start(DAY_MS * 3 + 5), DAY_MS * 3);
    }
}
