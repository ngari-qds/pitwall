//! # pw-quant: research-integrity statistics
//!
//! Everything Pitwall needs to say how much of a backtest is real:
//!
//! - [`stats`]: moments of a PnL series and Sharpe conversions (daily ↔ BRAIN's annualised).
//! - [`integrity`]: Sharpe standard error, PSR, **deflated Sharpe**, minimum track record length, and the
//!   Jobson–Korkie–Memmel test for "is variant B really better than A?".
//! - [`pbo`]: probability of backtest overfitting by full CSCV.
//! - [`correlation`]: PnL correlations, the effective number of independent trials, BRAIN's
//!   self-correlation rule.
//! - [`brain`]: BRAIN's summary metrics, fitness, sub-universe threshold and the IS ladder.
//! - [`osmosis`]: Osmosis point allocation by every method Pitwall offers, with exact integer points.
//!
//! Every Sharpe passed to [`integrity`] is a **daily** ratio. See the module docs for why that matters.

pub mod brain;
pub mod correlation;
pub mod frontier;
pub mod integrity;
pub mod normal;
pub mod osmosis;
pub mod pbo;
pub mod pool;
pub mod spc;
pub mod stats;

pub use integrity::{Deflated, SharpeDifference, compare_sharpes, deflated_from_annual, deflated_sharpe};
pub use pbo::{Pbo, cscv};
pub use stats::{Moments, annual_from_daily, daily_from_annual};
