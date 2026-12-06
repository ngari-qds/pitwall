//! Alphas side by side (roadmap 2.4): their in-sample figures, Sharpe by calendar year from daily
//! PnL, and how their daily PnL correlate. Read from the warehouse only.

use serde::Serialize;

use crate::alphas::{AlphaFilter, AlphaRow};
use crate::{Result, Store, StoreError};

/// The most alphas compared at once.
pub const MAX_COMPARED: usize = 6;
/// BRAIN's self-correlation looks at about the last four years of trading days.
const WINDOW: usize = 4 * 252;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YearSharpe {
    pub year: i32,
    /// Annualised Sharpe of that year's daily PnL; `None` with fewer than 20 days.
    pub sharpe: Option<f64>,
    pub pnl: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Compared {
    pub alpha: AlphaRow,
    /// Days of daily PnL stored (0 when not fetched).
    pub pnl_days: usize,
    pub years: Vec<YearSharpe>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub alphas: Vec<Compared>,
    /// Row-major correlation of daily PnL over the last four years they share; `None` where a pair
    /// lacks PnL or shares too few days.
    pub correlation: Vec<Vec<Option<f64>>>,
    /// Every year any of them has PnL in, ascending.
    pub years: Vec<i32>,
}

fn year_of(day: i32) -> i32 {
    crate::series::date_string(day)[..4].parse().unwrap_or(1970)
}

/// Sharpe by calendar year of a daily PnL series.
pub fn yearly_sharpe(days: &[i32], values: &[f64]) -> Vec<YearSharpe> {
    let mut out: Vec<YearSharpe> = Vec::new();
    let mut i = 0;
    while i < days.len() {
        let year = year_of(days[i]);
        let mut j = i;
        while j < days.len() && year_of(days[j]) == year {
            j += 1;
        }
        let v = &values[i..j];
        let n = v.len() as f64;
        let mean = v.iter().sum::<f64>() / n;
        let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
        out.push(YearSharpe {
            year,
            sharpe: (v.len() >= 20 && var > 0.0).then(|| mean / var.sqrt() * 252f64.sqrt()),
            pnl: v.iter().sum(),
        });
        i = j;
    }
    out
}

impl Store {
    /// Two to [`MAX_COMPARED`] alphas side by side.
    pub fn compare_alphas(&self, ids: &[String]) -> Result<Comparison> {
        let mut ids: Vec<String> = ids
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        ids.dedup();
        if ids.len() < 2 || ids.len() > MAX_COMPARED {
            return Err(StoreError::Invalid(format!(
                "compare two to {MAX_COMPARED} alphas ({} given)",
                ids.len()
            )));
        }
        let mut alphas = Vec::with_capacity(ids.len());
        let mut series = Vec::with_capacity(ids.len());
        for id in &ids {
            // The list query narrowed to this alpha: the same row the list shows.
            let row = self
                .alphas(&AlphaFilter {
                    ids: Some(vec![id.clone()]),
                    ..AlphaFilter::default()
                })?
                .into_iter()
                .next()
                .ok_or_else(|| StoreError::NotFound(format!("alpha {id}")))?;
            let s = self.series(id, "pnl")?;
            let years = s
                .as_ref()
                .map(|s| yearly_sharpe(&s.days, &s.values))
                .unwrap_or_default();
            alphas.push(Compared {
                alpha: row,
                pnl_days: s.as_ref().map_or(0, |s| s.len()),
                years,
            });
            series.push(s);
        }
        let k = ids.len();
        let mut correlation = vec![vec![None; k]; k];
        for i in 0..k {
            correlation[i][i] = series[i].as_ref().map(|_| 1.0);
            for j in (i + 1)..k {
                let r = match (&series[i], &series[j]) {
                    (Some(a), Some(b)) => pw_quant::correlation::dated_pearson(
                        &a.days,
                        &a.values,
                        &b.days,
                        &b.values,
                        Some(WINDOW),
                    )
                    .map(|c| c.rho),
                    _ => None,
                };
                correlation[i][j] = r;
                correlation[j][i] = r;
            }
        }
        let mut years: Vec<i32> = alphas
            .iter()
            .flat_map(|a| a.years.iter().map(|y| y.year))
            .collect();
        years.sort_unstable();
        years.dedup();
        Ok(Comparison {
            alphas,
            correlation,
            years,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::series::day_number;

    #[test]
    fn sharpe_by_calendar_year() {
        let start = day_number("2024-12-01").unwrap();
        let days: Vec<i32> = (0..62).map(|i| start + i).collect();
        let values: Vec<f64> = (0..62).map(|i| if i % 2 == 0 { 2.0 } else { -1.0 }).collect();
        let y = yearly_sharpe(&days, &values);
        assert_eq!(y.iter().map(|y| y.year).collect::<Vec<_>>(), vec![2024, 2025]);
        assert!(y[0].sharpe.unwrap() > 0.0);
        assert_eq!(y[0].pnl, 17.0);
        // Too few days for a Sharpe.
        assert!(yearly_sharpe(&days[..5], &values[..5])[0].sharpe.is_none());
    }
}
