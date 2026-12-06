//! Statistical process control for live alphas: is an alpha still the process it was in sample?
//!
//! Daily PnL is summed by calendar week (Monday to Sunday). The in-sample weeks, those before the
//! out-of-sample start (the submission), set the centre line and the spread; every week since is
//! a point on the chart, judged by the classic rules:
//!
//! - **3σ**: a week below the lower 3σ limit (and, as a volatility flag, above the upper one);
//! - **2 of 3**: two of three weeks in a row below the lower 2σ limit;
//! - **run**: eight weeks in a row below the centre line;
//! - **EWMA** (λ = 0.2, limits at 3σ of the EWMA): a slow drift below the centre;
//! - **CUSUM** (lower, k = 0.5σ, h = 4σ): a sustained shift down of about a standard deviation.
//!
//! An alpha is *out of control* when its EWMA or CUSUM says so now, or a week broke the 3σ limit
//! in the last eight; it is on *watch* for a recent 2-of-3 or run signal, or a volatility flag.

use serde::Serialize;

/// Weeks of in-sample history needed for a baseline.
pub const MIN_BASELINE_WEEKS: usize = 26;
/// Weeks out of sample before the chart says anything.
pub const MIN_OS_WEEKS: usize = 4;
const LAMBDA: f64 = 0.2;
const K: f64 = 0.5;
const H: f64 = 4.0;
/// A 3σ, 2-of-3 or run signal counts as current for this many weeks.
const RECENT_WEEKS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ControlStatus {
    InControl,
    Watch,
    OutOfControl,
    /// Fewer than [`MIN_OS_WEEKS`] weeks out of sample.
    TooNew,
    /// Fewer than [`MIN_BASELINE_WEEKS`] in-sample weeks, or no spread in them.
    NoBaseline,
}

/// One week on the chart.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekPoint {
    /// The Monday that starts the week (days since 1970-01-01).
    pub week: i32,
    pub pnl: f64,
    /// Trading days in the week.
    pub days: u32,
    /// In sample (part of the baseline) or monitored.
    pub baseline: bool,
    /// For monitored weeks: the EWMA, its lower limit, and the lower CUSUM.
    pub ewma: Option<f64>,
    pub ewma_lcl: Option<f64>,
    pub cusum: Option<f64>,
}

/// A rule that fired.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlSignal {
    /// `3sigma`, `2of3`, `run`, `ewma`, `cusum`, `volatility`.
    pub rule: String,
    /// The week it fired (its Monday), the first time.
    pub week: i32,
    /// Whether it still counts now.
    pub current: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlChart {
    pub status: ControlStatus,
    pub points: Vec<WeekPoint>,
    /// The baseline's weekly mean and standard deviation.
    pub center: Option<f64>,
    pub sigma: Option<f64>,
    /// The CUSUM's decision interval (h·σ).
    pub cusum_limit: Option<f64>,
    pub signals: Vec<ControlSignal>,
    /// Annualised Sharpe of daily PnL in and out of sample.
    pub is_sharpe: Option<f64>,
    pub os_sharpe: Option<f64>,
    pub baseline_weeks: usize,
    pub os_weeks: usize,
}

/// The Monday that starts the week of `day` (1970-01-01 was a Thursday).
pub fn week_of(day: i32) -> i32 {
    day - (day + 3).rem_euclid(7)
}

fn mean_sd(x: &[f64]) -> Option<(f64, f64)> {
    if x.len() < 2 {
        return None;
    }
    let m = x.iter().sum::<f64>() / x.len() as f64;
    let v = x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / (x.len() - 1) as f64;
    Some((m, v.sqrt()))
}

fn sharpe(x: &[f64]) -> Option<f64> {
    let (m, s) = mean_sd(x)?;
    (s > 0.0).then(|| m / s * 252f64.sqrt())
}

/// The control chart of one alpha's daily PnL against its in-sample baseline.
pub fn chart(days: &[i32], pnl: &[f64], os_start: Option<i32>) -> ControlChart {
    let os = os_start.unwrap_or(i32::MAX);
    // Weekly sums.
    let mut points: Vec<WeekPoint> = Vec::new();
    for (&d, &v) in days.iter().zip(pnl) {
        if !v.is_finite() {
            continue;
        }
        let w = week_of(d);
        match points.last_mut() {
            Some(p) if p.week == w => {
                p.pnl += v;
                p.days += 1;
                // A week that straddles the OS start counts as monitored.
                p.baseline &= d < os;
            }
            _ => points.push(WeekPoint {
                week: w,
                pnl: v,
                days: 1,
                baseline: d < os,
                ewma: None,
                ewma_lcl: None,
                cusum: None,
            }),
        }
    }
    let is_daily: Vec<f64> = days
        .iter()
        .zip(pnl)
        .filter(|(d, v)| **d < os && v.is_finite())
        .map(|(_, v)| *v)
        .collect();
    let os_daily: Vec<f64> = days
        .iter()
        .zip(pnl)
        .filter(|(d, v)| **d >= os && v.is_finite())
        .map(|(_, v)| *v)
        .collect();
    let base: Vec<f64> = points.iter().filter(|p| p.baseline).map(|p| p.pnl).collect();
    let mut out = ControlChart {
        status: ControlStatus::NoBaseline,
        center: None,
        sigma: None,
        cusum_limit: None,
        signals: Vec::new(),
        is_sharpe: sharpe(&is_daily),
        os_sharpe: sharpe(&os_daily),
        baseline_weeks: base.len(),
        os_weeks: points.iter().filter(|p| !p.baseline).count(),
        points: Vec::new(),
    };
    // Not submitted: nothing is out of sample to watch.
    let baseline =
        mean_sd(&base).filter(|(_, s)| *s > 0.0 && base.len() >= MIN_BASELINE_WEEKS && os_start.is_some());
    let Some((mu, sd)) = baseline else {
        out.points = points;
        return out;
    };
    out.center = Some(mu);
    out.sigma = Some(sd);
    out.cusum_limit = Some(H * sd);
    if out.os_weeks < MIN_OS_WEEKS {
        out.status = ControlStatus::TooNew;
        out.points = points;
        return out;
    }
    let first_os = points.iter().position(|p| !p.baseline).unwrap_or(points.len());
    let (mut z, mut c) = (mu, 0.0f64);
    let mut below_centre = 0usize;
    let mut fired: Vec<ControlSignal> = Vec::new();
    let mut fire = |rule: &str, week: i32, i: usize, n: usize, message: String| {
        let current = n - i <= RECENT_WEEKS;
        match fired.iter_mut().find(|s| s.rule == rule) {
            Some(s) => s.current |= current,
            None => fired.push(ControlSignal {
                rule: rule.into(),
                week,
                current,
                message,
            }),
        }
    };
    let n = points.len() - first_os;
    for (j, p) in points[first_os..].iter_mut().enumerate() {
        let i = j + 1;
        let x = p.pnl;
        z = LAMBDA * x + (1.0 - LAMBDA) * z;
        let sz = sd * (LAMBDA / (2.0 - LAMBDA) * (1.0 - (1.0 - LAMBDA).powi(2 * i as i32))).sqrt();
        c = (c + (mu - K * sd) - x).max(0.0);
        p.ewma = Some(z);
        p.ewma_lcl = Some(mu - 3.0 * sz);
        p.cusum = Some(c);
        if x < mu - 3.0 * sd {
            fire(
                "3sigma",
                p.week,
                i,
                n,
                "A week fell below the lower 3σ limit.".into(),
            );
        }
        if x > mu + 3.0 * sd {
            fire(
                "volatility",
                p.week,
                i,
                n,
                "A week rose above the upper 3σ limit: the spread has changed, even if the mean has not."
                    .into(),
            );
        }
        below_centre = if x < mu { below_centre + 1 } else { 0 };
        if below_centre >= 8 {
            fire(
                "run",
                p.week,
                i,
                n,
                "Eight weeks in a row below the in-sample centre line.".into(),
            );
        }
    }
    // 2 of 3 below 2σ, over the monitored weeks.
    let os_points = &points[first_os..];
    for i in 2..os_points.len() {
        let low = os_points[i - 2..=i]
            .iter()
            .filter(|p| p.pnl < mu - 2.0 * sd)
            .count();
        if low >= 2 {
            fire(
                "2of3",
                os_points[i].week,
                i + 1,
                n,
                "Two of three weeks in a row below the lower 2σ limit.".into(),
            );
        }
    }
    // EWMA and CUSUM judge the present.
    if let Some(last) = os_points.last() {
        if last.ewma.zip(last.ewma_lcl).is_some_and(|(z, l)| z < l) {
            let first = os_points
                .iter()
                .find(|p| p.ewma.zip(p.ewma_lcl).is_some_and(|(z, l)| z < l))
                .map_or(last.week, |p| p.week);
            fired.push(ControlSignal {
                rule: "ewma".into(),
                week: first,
                current: true,
                message:
                    "The EWMA of weekly PnL is below its lower limit: a drift down from the in-sample level."
                        .into(),
            });
        }
        if last.cusum.is_some_and(|c| c > H * sd) {
            let first = os_points
                .iter()
                .find(|p| p.cusum.is_some_and(|c| c > H * sd))
                .map_or(last.week, |p| p.week);
            fired.push(ControlSignal { rule: "cusum".into(), week: first, current: true, message: "The lower CUSUM crossed its limit: a sustained fall of about one standard deviation a week.".into() });
        }
    }
    let now = |r: &str| fired.iter().any(|s| s.rule == r && s.current);
    out.status = if now("ewma") || now("cusum") || now("3sigma") {
        ControlStatus::OutOfControl
    } else if now("2of3") || now("run") || now("volatility") {
        ControlStatus::Watch
    } else {
        ControlStatus::InControl
    };
    fired.sort_by_key(|s| s.week);
    out.signals = fired;
    out.points = points;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Weekday days from `start`, `n` of them.
    fn weekdays(start: i32, n: usize) -> Vec<i32> {
        (start..).filter(|d| (d + 3).rem_euclid(7) < 5).take(n).collect()
    }

    fn noise(i: usize) -> f64 {
        // Deterministic, roughly normal: sum of three sines of different periods.
        let x = i as f64;
        ((x * 1.3).sin() + (x * 0.7 + 1.0).sin() + (x * 2.9 + 2.0).sin()) / 1.6
    }

    #[test]
    fn a_steady_alpha_stays_in_control_and_a_decayed_one_does_not() {
        assert_eq!(
            week_of(0),
            -3,
            "1970-01-01 was a Thursday; its Monday is 1969-12-29"
        );
        assert_eq!(week_of(4), 4, "1970-01-05 was a Monday");
        let days = weekdays(10_000, 600);
        let os = days[400];
        let steady: Vec<f64> = (0..600).map(|i| 100.0 + 400.0 * noise(i)).collect();
        let c = chart(&days, &steady, Some(os));
        assert!(
            c.baseline_weeks >= 75 && c.os_weeks >= 38,
            "{} {}",
            c.baseline_weeks,
            c.os_weeks
        );
        assert_eq!(c.status, ControlStatus::InControl, "{:?}", c.signals);
        assert!(c.is_sharpe.unwrap() > 2.0);
        // The same alpha losing its edge after submission: the mean falls by a weekly σ.
        let sd = c.sigma.unwrap();
        let decayed: Vec<f64> = (0..600)
            .map(|i| {
                if i < 400 {
                    steady[i]
                } else {
                    steady[i] - sd / 5.0 * 1.2
                }
            })
            .collect();
        let d = chart(&days, &decayed, Some(os));
        assert_eq!(d.status, ControlStatus::OutOfControl, "{:?}", d.signals);
        assert!(
            d.signals.iter().any(|s| s.rule == "cusum" || s.rule == "ewma"),
            "{:?}",
            d.signals
        );
        assert!(d.os_sharpe.unwrap() < c.os_sharpe.unwrap());
        // A crash week breaks the 3σ limit.
        let mut crash = steady.clone();
        for v in crash.iter_mut().skip(590) {
            *v -= 3_000.0;
        }
        assert!(
            chart(&days, &crash, Some(os))
                .signals
                .iter()
                .any(|s| s.rule == "3sigma" && s.current)
        );
    }

    #[test]
    fn too_little_history_says_so() {
        let days = weekdays(10_000, 300);
        let x: Vec<f64> = (0..300).map(noise).collect();
        assert_eq!(
            chart(&days, &x, None).status,
            ControlStatus::NoBaseline,
            "not submitted: nothing monitored"
        );
        assert_eq!(chart(&days, &x, Some(days[290])).status, ControlStatus::TooNew);
        assert_eq!(
            chart(&days[..60], &x[..60], Some(days[50])).status,
            ControlStatus::NoBaseline
        );
    }
}
