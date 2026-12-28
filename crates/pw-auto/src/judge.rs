//! Judging a simulated result before it teaches anything: whether it can be trusted, what it
//! fails, what it is worth to the bandit, and which repair to try first. The rules come from
//! experience running research terminals and BRAIN's own checks, kept in one place so the campaign
//! funnel, the Operator Ladder and the research agents judge alike.
//!
//! - **Reliability.** A 2-year Sharpe of 0 means the data stopped updating (the PnL goes flat for
//!   the last two years; BRAIN only warns). A Sharpe of 5 or more, or 3 or more with a drawdown
//!   under 1%, is a near-straight PnL: stale or look-ahead data, not an alpha. Both are worse than
//!   a refusal and never a lesson to repeat.
//! - **Reward.** Strength `0.6·|fitness| + 0.4·|Sharpe|` (each up to 3), +1.5 for passing every
//!   check, +1 for passing only reversed, +0.3 for one failing check (a near miss), −0.5 for
//!   turnover over 70%, −0.3 for concentrated weight; −0.5 when BRAIN refused it, −1 unreliable.
//! - **Later outcomes.** +2 submitted, −1 production correlation over 0.7, +0.5 at or under 0.5,
//!   −0.5 self-correlation over 0.7: credited back to the arm that made the alpha.
//! - **Repairs.** What failed decides what to try: the wrong sign is reversed; turnover is
//!   smoothed or given longer windows; concentrated weight is ranked or neutralized differently;
//!   an alpha too slow gets shorter windows or loses its smoothing; a weak one gets another
//!   neutralization or other windows. Which repair works is learned per kind of failure.

use pw_brain::Stats;
use serde::Serialize;

use crate::archetypes::CANONICAL_WINDOWS;

/// Checks that never decide whether an alpha can be submitted (labels, quotas, descriptions you
/// write at submission).
pub(crate) fn counts(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    !matches!(
        n.as_str(),
        "MATCHES_THEMES"
            | "OSMOSIS_ALLOCATION"
            | "MATCHES_COMPETITION"
            | "CLUSTER_TEST"
            | "REGULAR_SUBMISSION"
            | "D0_SUBMISSION"
            | "SUPER_SUBMISSION"
    ) && !n.starts_with("POWER_POOL_DESCRIPTION")
        && !n.starts_with("SELECTION_DESCRIPTION")
        && !n.starts_with("COMBO_DESCRIPTION")
}

fn num(v: &Option<serde_json::Value>) -> Option<f64> {
    v.as_ref().and_then(serde_json::Value::as_f64)
}

/// The 2-year Sharpe from BRAIN's `LOW_2Y_SHARPE` check, when BRAIN reported it.
pub fn two_year_sharpe(s: &Stats) -> Option<f64> {
    s.checks
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case("LOW_2Y_SHARPE"))
        .and_then(|c| num(&c.value))
}

/// Why a result cannot be trusted, or `None` when it can.
pub fn unreliable(s: &Stats) -> Option<String> {
    if let Some(two) = two_year_sharpe(s)
        && two.abs() < 0.01
    {
        return Some("its 2-year Sharpe is 0: the data stops before the last two years (a flat PnL)".into());
    }
    let sharpe = s.sharpe.unwrap_or(0.0).abs();
    if sharpe >= 5.0 {
        return Some(format!(
            "a Sharpe of {sharpe:.2} is too high to be real (stale or look-ahead data)"
        ));
    }
    if sharpe >= 3.0
        && let Some(dd) = s.drawdown
        && dd.abs() < 0.01
    {
        return Some(format!(
            "a Sharpe of {sharpe:.2} with a {:.2}% drawdown: a near-straight PnL (stale or look-ahead data)",
            dd.abs() * 100.0
        ));
    }
    None
}

/// The checks it fails: BRAIN's FAILs, and a 2-year Sharpe under its limit that BRAIN only warns
/// about (recent performance matters when submitting).
pub fn fails(s: &Stats) -> Vec<String> {
    let mut out: Vec<String> = s
        .checks
        .iter()
        .filter(|c| {
            counts(&c.name)
                && c.result
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case("FAIL"))
        })
        .map(|c| c.name.to_ascii_uppercase())
        .collect();
    if let Some(c) = s
        .checks
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case("LOW_2Y_SHARPE"))
        && !c
            .result
            .as_deref()
            .is_some_and(|r| r.eq_ignore_ascii_case("FAIL"))
        && let (Some(v), Some(l)) = (num(&c.value), num(&c.limit))
        && v.abs() < l
    {
        out.push("LOW_2Y_SHARPE".into());
    }
    if drawdown_below_returns(s) == Some(false) {
        out.push(DRAWDOWN_CHECK.into());
    }
    out.sort();
    out.dedup();
    out
}

/// The check Pitwall adds to BRAIN's: the drawdown must stay below the returns, always.
pub const DRAWDOWN_CHECK: &str = "DRAWDOWN_ABOVE_RETURNS";

/// Whether the in-sample drawdown is below the in-sample returns (both as BRAIN reports them, a
/// drawdown as a positive share); `None` when either is unknown. An alpha that loses more at its
/// worst than it makes in a year is not one to keep, whatever else it passes.
pub fn drawdown_below_returns(s: &Stats) -> Option<bool> {
    let (dd, ret) = (s.drawdown?, s.returns?);
    Some(dd.abs() < ret)
}

/// It passes every check that counts (BRAIN reported some).
pub fn passes(s: &Stats) -> bool {
    s.checks.iter().any(|c| counts(&c.name)) && fails(s).is_empty()
}

/// It would pass reversed: everything it fails is a lower bound on a sign-bound figure (`LOW_…`,
/// turnover aside) that it clears once flipped.
pub fn passes_reversed(s: &Stats) -> bool {
    let failed: Vec<&pw_brain::Check> = s
        .checks
        .iter()
        .filter(|c| {
            counts(&c.name)
                && c.result
                    .as_deref()
                    .is_some_and(|r| r.eq_ignore_ascii_case("FAIL"))
        })
        .collect();
    !failed.is_empty()
        && failed.iter().all(|c| {
            let name = c.name.to_ascii_uppercase();
            match (num(&c.value), num(&c.limit)) {
                (Some(v), Some(l)) => {
                    name.starts_with("LOW_") && !name.contains("TURNOVER") && v < 0.0 && -v >= l.abs()
                }
                _ => false,
            }
        })
}

/// What a simulated result is worth (a bandit reward on roughly a −1 to 4.5 scale). `refused`:
/// BRAIN would not simulate it.
pub fn reward(s: Option<&Stats>, refused: bool) -> f64 {
    if refused {
        return -0.5;
    }
    let Some(s) = s else { return 0.0 };
    if unreliable(s).is_some() {
        return -1.0;
    }
    let cap = |v: Option<f64>| v.unwrap_or(0.0).abs().min(3.0);
    let mut r = 0.6 * cap(s.fitness) + 0.4 * cap(s.sharpe.or(s.fitness));
    let failed = fails(s);
    if passes(s) {
        r += 1.5;
    } else if passes_reversed(s) {
        r += 1.0;
    } else if failed.len() == 1 {
        r += 0.3;
    }
    if s.turnover.unwrap_or(0.0) > 0.7 {
        r -= 0.5;
    }
    if failed.iter().any(|f| f == "CONCENTRATED_WEIGHT") {
        r -= 0.3;
    }
    r
}

/// A reward on the bandit's 0–1 scale (a fractional success for its Beta posterior).
pub fn graded(reward: f64) -> f64 {
    ((reward + 1.0) / 5.5).clamp(0.0, 1.0)
}

/// What happened after the simulation, once known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Later {
    pub submitted: bool,
    pub prod_correlation: Option<f64>,
    pub self_correlation: Option<f64>,
}

/// Extra reward from later outcomes (−1.5 to 2.5).
pub fn later_reward(o: &Later) -> f64 {
    let mut r = 0.0;
    if o.submitted {
        r += 2.0;
    }
    if let Some(p) = o.prod_correlation {
        r += if p > 0.7 {
            -1.0
        } else if p <= 0.5 {
            0.5
        } else {
            0.0
        };
    }
    if o.self_correlation.is_some_and(|s| s > 0.7) {
        r -= 0.5;
    }
    r
}

/// What kind of failure a result shows, grouped by what fixes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FailKind {
    Sign,
    Turnover,
    Concentrated,
    /// The drawdown is not below the returns.
    Drawdown,
    Slow,
    Weak,
}

impl FailKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FailKind::Sign => "sign",
            FailKind::Turnover => "turnover",
            FailKind::Concentrated => "concentrated",
            FailKind::Drawdown => "drawdown",
            FailKind::Slow => "slow",
            FailKind::Weak => "weak",
        }
    }

    /// The repairs worth trying, the usual first.
    pub fn repairs(self) -> &'static [RepairAction] {
        match self {
            FailKind::Sign => &[RepairAction::Reverse],
            FailKind::Turnover => &[RepairAction::Smooth, RepairAction::Longer],
            FailKind::Concentrated => &[RepairAction::Rank, RepairAction::Neutralization],
            // A drawdown is cut by trading the trend (smoothing), betting within finer groups,
            // clipping the extreme days, and capping how much any one stock may weigh.
            FailKind::Drawdown => &[
                RepairAction::Smooth,
                RepairAction::Neutralization,
                RepairAction::Winsorize,
                RepairAction::Truncation,
            ],
            FailKind::Slow => &[RepairAction::Shorter, RepairAction::Unsmooth],
            FailKind::Weak => &[
                RepairAction::Neutralization,
                RepairAction::Longer,
                RepairAction::Shorter,
            ],
        }
    }
}

/// What to repair first: the wrong sign (it would pass, or nearly, reversed); then turnover (too
/// high, or low fitness from trading too much); concentrated weight; turnover too low; otherwise
/// weak Sharpe or fitness. `None` when nothing fails.
pub fn fail_kind(s: &Stats) -> Option<FailKind> {
    let failed = fails(s);
    let fitness = s.fitness.unwrap_or(0.0);
    let turnover = s.turnover.unwrap_or(0.0);
    let has = |n: &str| failed.iter().any(|f| f == n);
    if passes_reversed(s) || (fitness < -0.5 && failed.len() <= 3 && !failed.is_empty()) {
        return Some(FailKind::Sign);
    }
    if has("HIGH_TURNOVER") || (has("LOW_FITNESS") && turnover > 0.3) {
        return Some(FailKind::Turnover);
    }
    if has("CONCENTRATED_WEIGHT") {
        return Some(FailKind::Concentrated);
    }
    if has(DRAWDOWN_CHECK) {
        return Some(FailKind::Drawdown);
    }
    if has("LOW_TURNOVER") {
        return Some(FailKind::Slow);
    }
    (!failed.is_empty()).then_some(FailKind::Weak)
}

/// A change made to a failing alpha to fix what failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RepairAction {
    Reverse,
    Smooth,
    Unsmooth,
    Longer,
    Shorter,
    Rank,
    Neutralization,
    /// Its extreme values clipped (`winsorize`).
    Winsorize,
    /// A lower truncation: no stock weighs as much.
    Truncation,
}

impl RepairAction {
    pub fn as_str(self) -> &'static str {
        match self {
            RepairAction::Reverse => "reverse",
            RepairAction::Smooth => "smooth",
            RepairAction::Unsmooth => "unsmooth",
            RepairAction::Longer => "longer",
            RepairAction::Shorter => "shorter",
            RepairAction::Rank => "rank",
            RepairAction::Neutralization => "neutralization",
            RepairAction::Winsorize => "winsorize",
            RepairAction::Truncation => "truncation",
        }
    }

    /// The rework method ([`crate::methods`]) this repair belongs to, which you can turn off.
    pub fn method(self) -> &'static str {
        match self {
            RepairAction::Reverse => "rework.negation",
            RepairAction::Neutralization | RepairAction::Truncation => "rework.settings",
            RepairAction::Smooth
            | RepairAction::Unsmooth
            | RepairAction::Longer
            | RepairAction::Shorter
            | RepairAction::Rank
            | RepairAction::Winsorize => "rework.wrap",
        }
    }
}

/// The bandit arm that learns how a repair does on a kind of failure (`r:turnover:smooth`).
pub fn repair_arm(kind: FailKind, action: RepairAction) -> String {
    format!("r:{}:{}", kind.as_str(), action.as_str())
}

/// A repaired alpha: its expression and, for a change of neutralization, the new one.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repaired {
    pub expression: String,
    pub neutralization: Option<String>,
    /// A new truncation, for a repair that lowers it.
    pub truncation: Option<f64>,
    pub kind: FailKind,
    pub action: RepairAction,
    pub reason: String,
}

/// Smoothing operators, the usual first.
const SMOOTHERS: &[&str] = &["ts_decay_linear", "ts_mean", "ts_decay_exp_window"];

/// Statements split at top-level `;` (outside brackets and quotes), blanks left out.
pub fn statements(expression: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut cur) = (0i32, None::<char>, String::new());
    for c in expression.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            '(' | '[' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                cur.push(c);
            }
            ';' if depth == 0 => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// The expression with its last statement changed by `f` (earlier assignments kept).
pub fn with_last(expression: &str, f: impl FnOnce(&str) -> Option<String>) -> Option<String> {
    let mut parts = statements(expression);
    let last = parts.pop()?;
    let changed = f(&last)?;
    parts.push(changed);
    Some(parts.join("; "))
}

/// The outermost call of a statement and its arguments' text, when the statement is one call.
pub fn outer_call(statement: &str) -> Option<(String, Vec<String>)> {
    let s = statement.trim();
    let open = s.find('(')?;
    let name = s[..open].trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    if !s.ends_with(')') {
        return None;
    }
    let inner = &s[open + 1..s.len() - 1];
    // The call's own closing bracket must be the last character.
    let mut depth = 0i32;
    for c in inner.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    Some((name.to_string(), split_args(inner)))
}

/// Top-level comma-separated arguments.
pub fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut depth, mut quote, mut cur) = (0i32, None::<char>, String::new());
    for c in text.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                cur.push(c);
            }
            '(' | '[' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() || !out.is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Every window on the canonical grid moved one step longer (or shorter); `None` when none moves.
fn move_windows(expression: &str, longer: bool) -> Option<String> {
    let mut out = expression.to_string();
    let mut moved = false;
    let windows = crate::crew::window_literals(expression);
    // Longest first going longer (and shortest first going shorter), so a moved window is not
    // moved again.
    let mut order = windows.clone();
    order.sort_unstable();
    if longer {
        order.reverse();
    }
    for w in order {
        let Some(i) = CANONICAL_WINDOWS.iter().position(|x| *x == w) else {
            continue;
        };
        let to = if longer {
            CANONICAL_WINDOWS.get(i + 1)
        } else {
            i.checked_sub(1).and_then(|j| CANONICAL_WINDOWS.get(j))
        };
        if let Some(to) = to
            && !windows.contains(to)
        {
            out = crate::crew::replace_window(&out, w, *to);
            moved = true;
        }
    }
    moved.then_some(out)
}

/// The next neutralization to try: one rung finer, wrapping to MARKET, among those offered.
pub fn next_neutralization(current: &str, offered: &[String]) -> Option<String> {
    const LADDER: &[&str] = &["MARKET", "SECTOR", "INDUSTRY", "SUBINDUSTRY"];
    let at = LADDER.iter().position(|n| n.eq_ignore_ascii_case(current));
    let order: Vec<&str> = match at {
        Some(i) => LADDER[i + 1..]
            .iter()
            .chain(LADDER[..i].iter())
            .copied()
            .collect(),
        None => LADDER.to_vec(),
    };
    order
        .into_iter()
        .find(|n| offered.is_empty() || offered.iter().any(|o| o.eq_ignore_ascii_case(n)))
        .map(str::to_string)
}

/// `expression` changed by one repair, or `None` when the repair changes nothing here (smoothed
/// already, windows already longest…). `has` says whether the account lists an operator.
pub fn repair(
    expression: &str,
    kind: FailKind,
    action: RepairAction,
    neutralization: &str,
    offered: &[String],
    has: &dyn Fn(&str) -> bool,
) -> Option<Repaired> {
    repair_with(expression, kind, action, neutralization, 0.08, offered, has)
}

/// [`repair`] knowing the alpha's truncation (what a lower truncation starts from).
#[allow(clippy::too_many_arguments)]
pub fn repair_with(
    expression: &str,
    kind: FailKind,
    action: RepairAction,
    neutralization: &str,
    truncation: f64,
    offered: &[String],
    has: &dyn Fn(&str) -> bool,
) -> Option<Repaired> {
    let out = |expression: String, neutralization: Option<String>, reason: String| Repaired {
        expression,
        neutralization,
        truncation: None,
        kind,
        action,
        reason,
    };
    match action {
        RepairAction::Reverse => {
            let e = with_last(expression, |last| {
                let t = last.trim();
                if let Some(inner) = t.strip_prefix("-(").and_then(|r| r.strip_suffix(')'))
                    && outer_call(&format!("f({inner})")).is_some()
                {
                    return Some(inner.to_string());
                }
                Some(format!("-({t})"))
            })?;
            Some(out(
                e,
                None,
                format!(
                    "repair ({}): reversed, it works the other way round",
                    kind.as_str()
                ),
            ))
        }
        RepairAction::Smooth => {
            // ts_decay_linear is blacklisted from alpha creation, so the repair skips to the next
            // smoother the account lists. (The detection below keeps the full list so an alpha that
            // already uses it is still recognized and not double-smoothed.)
            let smoother = SMOOTHERS
                .iter()
                .find(|s| has(s) && !crate::opref::blacklisted(s))?;
            let e = with_last(expression, |last| {
                if outer_call(last).is_some_and(|(n, _)| SMOOTHERS.contains(&n.as_str())) {
                    return None;
                }
                Some(format!("{smoother}({last}, 10)"))
            })?;
            Some(out(
                e,
                None,
                format!(
                    "repair ({}): smoothed with {smoother} over 10 days so it trades less",
                    kind.as_str()
                ),
            ))
        }
        RepairAction::Unsmooth => {
            let e = with_last(expression, |last| {
                let (name, args) = outer_call(last)?;
                SMOOTHERS
                    .contains(&name.as_str())
                    .then(|| args.first().cloned())
                    .flatten()
            })?;
            Some(out(
                e,
                None,
                format!(
                    "repair ({}): the smoothing taken off so it trades more",
                    kind.as_str()
                ),
            ))
        }
        RepairAction::Longer | RepairAction::Shorter => {
            let longer = action == RepairAction::Longer;
            let e = move_windows(expression, longer)?;
            Some(out(
                e,
                None,
                format!(
                    "repair ({}): every window one step {}",
                    kind.as_str(),
                    if longer { "longer" } else { "shorter" }
                ),
            ))
        }
        RepairAction::Rank => {
            if !has("rank") {
                return None;
            }
            let e = with_last(expression, |last| {
                (!outer_call(last).is_some_and(|(n, _)| n == "rank")).then(|| format!("rank({last})"))
            })?;
            Some(out(
                e,
                None,
                format!(
                    "repair ({}): ranked, so no stock carries too much weight",
                    kind.as_str()
                ),
            ))
        }
        RepairAction::Winsorize => {
            if !has("winsorize") {
                return None;
            }
            let e = with_last(expression, |last| {
                (!outer_call(last).is_some_and(|(n, _)| n == "winsorize"))
                    .then(|| format!("winsorize({last}, std=3)"))
            })?;
            Some(out(
                e,
                None,
                format!(
                    "repair ({}): its extremes clipped at 3 standard deviations, so a few days stop driving its losses",
                    kind.as_str()
                ),
            ))
        }
        RepairAction::Truncation => {
            // Half the current cap, never under 1%: no stock weighs as much.
            let lower = ((truncation / 2.0) * 1000.0).round() / 1000.0;
            if truncation <= 0.0 || lower < 0.01 {
                return None;
            }
            let mut r = out(
                expression.to_string(),
                None,
                format!(
                    "repair ({}): truncation {lower} instead of {truncation}, so no stock weighs as much",
                    kind.as_str()
                ),
            );
            r.truncation = Some(lower);
            Some(r)
        }
        RepairAction::Neutralization => {
            let n = next_neutralization(neutralization, offered)?;
            if n.eq_ignore_ascii_case(neutralization) {
                return None;
            }
            Some(out(
                expression.to_string(),
                Some(n.clone()),
                format!(
                    "repair ({}): neutralized by {n} instead of {neutralization}",
                    kind.as_str()
                ),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_brain::Check;

    fn check(name: &str, result: &str, value: f64, limit: f64) -> Check {
        Check {
            name: name.into(),
            result: Some(result.into()),
            limit: Some(limit.into()),
            value: Some(value.into()),
            extra: Default::default(),
        }
    }

    fn stats(sharpe: f64, fitness: f64, turnover: f64, checks: Vec<Check>) -> Stats {
        Stats {
            sharpe: Some(sharpe),
            fitness: Some(fitness),
            turnover: Some(turnover),
            drawdown: Some(0.05),
            checks,
            ..Stats::default()
        }
    }

    #[test]
    fn flat_or_too_smooth_results_are_not_trusted() {
        let flat = stats(1.6, 1.2, 0.2, vec![check("LOW_2Y_SHARPE", "WARNING", 0.0, 1.58)]);
        assert!(unreliable(&flat).unwrap().contains("2-year"));
        assert_eq!(reward(Some(&flat), false), -1.0);
        let mut smooth = stats(3.4, 3.0, 0.1, vec![]);
        smooth.drawdown = Some(0.004);
        assert!(unreliable(&smooth).unwrap().contains("straight"));
        assert!(unreliable(&stats(5.2, 2.0, 0.1, vec![])).is_some());
        assert!(
            unreliable(&stats(
                1.8,
                1.3,
                0.2,
                vec![check("LOW_2Y_SHARPE", "PASS", 1.9, 1.58)]
            ))
            .is_none()
        );
    }

    #[test]
    fn rewards_follow_strength_checks_and_trading() {
        let pass = stats(2.0, 1.5, 0.2, vec![check("LOW_SHARPE", "PASS", 2.0, 1.25)]);
        let near = stats(1.2, 0.9, 0.2, vec![check("LOW_SHARPE", "FAIL", 1.2, 1.25)]);
        let reversed = stats(
            -2.0,
            -1.5,
            0.2,
            vec![
                check("LOW_SHARPE", "FAIL", -2.0, 1.25),
                check("LOW_FITNESS", "FAIL", -1.5, 1.0),
            ],
        );
        assert!(passes(&pass) && !passes(&near));
        assert!(passes_reversed(&reversed));
        assert!(reward(Some(&pass), false) > reward(Some(&reversed), false));
        assert!(reward(Some(&reversed), false) > reward(Some(&near), false));
        let churn = stats(2.0, 1.5, 0.8, vec![check("LOW_SHARPE", "PASS", 2.0, 1.25)]);
        assert!((reward(Some(&pass), false) - reward(Some(&churn), false) - 0.5).abs() < 1e-9);
        assert_eq!(reward(None, true), -0.5);
        assert!(graded(reward(Some(&pass), false)) > 0.5 && graded(-1.0) == 0.0);
        assert_eq!(
            later_reward(&Later {
                submitted: true,
                prod_correlation: Some(0.4),
                self_correlation: Some(0.8)
            }),
            2.0
        );
        assert_eq!(
            later_reward(&Later {
                prod_correlation: Some(0.75),
                ..Later::default()
            }),
            -1.0
        );
    }

    #[test]
    fn what_failed_picks_the_repair() {
        let reversed = stats(-2.0, -1.5, 0.2, vec![check("LOW_SHARPE", "FAIL", -2.0, 1.25)]);
        assert_eq!(fail_kind(&reversed), Some(FailKind::Sign));
        let churn = stats(1.3, 0.7, 0.6, vec![check("LOW_FITNESS", "FAIL", 0.7, 1.0)]);
        assert_eq!(fail_kind(&churn), Some(FailKind::Turnover));
        let heavy = stats(
            1.5,
            1.1,
            0.2,
            vec![check("CONCENTRATED_WEIGHT", "FAIL", 0.3, 0.1)],
        );
        assert_eq!(fail_kind(&heavy), Some(FailKind::Concentrated));
        let slow = stats(1.5, 1.1, 0.005, vec![check("LOW_TURNOVER", "FAIL", 0.005, 0.01)]);
        assert_eq!(fail_kind(&slow), Some(FailKind::Slow));
        let weak = stats(0.9, 0.6, 0.2, vec![check("LOW_SHARPE", "FAIL", 0.9, 1.25)]);
        assert_eq!(fail_kind(&weak), Some(FailKind::Weak));
        assert_eq!(
            fail_kind(&stats(
                2.0,
                1.5,
                0.2,
                vec![check("LOW_SHARPE", "PASS", 2.0, 1.25)]
            )),
            None
        );
    }

    #[test]
    fn repairs_change_the_last_statement_or_the_settings() {
        let all = |_: &str| true;
        let r = repair(
            "a = rank(close); ts_delta(a, 5)",
            FailKind::Sign,
            RepairAction::Reverse,
            "MARKET",
            &[],
            &all,
        )
        .unwrap();
        assert_eq!(r.expression, "a = rank(close); -(ts_delta(a, 5))");
        let back = repair(
            &r.expression,
            FailKind::Sign,
            RepairAction::Reverse,
            "MARKET",
            &[],
            &all,
        )
        .unwrap();
        assert_eq!(back.expression, "a = rank(close); ts_delta(a, 5)");
        let s = repair(
            "rank(ts_delta(close, 5))",
            FailKind::Turnover,
            RepairAction::Smooth,
            "MARKET",
            &[],
            &all,
        )
        .unwrap();
        // ts_decay_linear is blacklisted from alpha creation, so the smooth repair uses the next
        // smoother the account lists (ts_mean). It still counts as already-smoothed below.
        assert_eq!(s.expression, "ts_mean(rank(ts_delta(close, 5)), 10)");
        assert!(
            repair(
                &s.expression,
                FailKind::Turnover,
                RepairAction::Smooth,
                "MARKET",
                &[],
                &all
            )
            .is_none()
        );
        let u = repair(
            &s.expression,
            FailKind::Slow,
            RepairAction::Unsmooth,
            "MARKET",
            &[],
            &all,
        )
        .unwrap();
        assert_eq!(u.expression, "rank(ts_delta(close, 5))");
        let l = repair(
            "rank(ts_delta(close, 5))",
            FailKind::Turnover,
            RepairAction::Longer,
            "MARKET",
            &[],
            &all,
        )
        .unwrap();
        assert_eq!(l.expression, "rank(ts_delta(close, 10))");
        assert!(
            repair(
                "rank(close)",
                FailKind::Weak,
                RepairAction::Longer,
                "MARKET",
                &[],
                &all
            )
            .is_none()
        );
        let n = repair(
            "rank(close)",
            FailKind::Weak,
            RepairAction::Neutralization,
            "SECTOR",
            &["MARKET".into(), "INDUSTRY".into()],
            &all,
        )
        .unwrap();
        assert_eq!(n.neutralization.as_deref(), Some("INDUSTRY"));
        assert!(
            repair(
                "rank(close)",
                FailKind::Concentrated,
                RepairAction::Rank,
                "MARKET",
                &[],
                &all
            )
            .is_none()
        );
        assert_eq!(
            repair_arm(FailKind::Turnover, RepairAction::Smooth),
            "r:turnover:smooth"
        );
    }

    /// An alpha whose drawdown is not below its returns fails, whatever BRAIN says, and is
    /// repaired by what cuts a drawdown.
    #[test]
    fn a_drawdown_above_the_returns_fails_and_is_repaired() {
        let mut deep = stats(1.8, 1.3, 0.2, vec![check("LOW_SHARPE", "PASS", 1.8, 1.25)]);
        deep.returns = Some(0.06);
        deep.drawdown = Some(0.09);
        assert_eq!(drawdown_below_returns(&deep), Some(false));
        assert_eq!(fails(&deep), [DRAWDOWN_CHECK]);
        assert!(!passes(&deep));
        assert_eq!(fail_kind(&deep), Some(FailKind::Drawdown));
        let mut fine = deep.clone();
        fine.drawdown = Some(-0.04);
        assert!(passes(&fine), "a drawdown reported as negative is its size");
        let mut unknown = deep.clone();
        unknown.returns = None;
        assert!(passes(&unknown), "unknown: not held against it");

        let all = |_: &str| true;
        let w = repair_with(
            "rank(close)",
            FailKind::Drawdown,
            RepairAction::Winsorize,
            "MARKET",
            0.08,
            &[],
            &all,
        )
        .unwrap();
        assert_eq!(w.expression, "winsorize(rank(close), std=3)");
        assert!(
            repair_with(
                &w.expression,
                FailKind::Drawdown,
                RepairAction::Winsorize,
                "MARKET",
                0.08,
                &[],
                &all
            )
            .is_none(),
            "not clipped twice"
        );
        let t = repair_with(
            "rank(close)",
            FailKind::Drawdown,
            RepairAction::Truncation,
            "MARKET",
            0.08,
            &[],
            &all,
        )
        .unwrap();
        assert_eq!((t.expression.as_str(), t.truncation), ("rank(close)", Some(0.04)));
        assert!(
            repair_with(
                "rank(close)",
                FailKind::Drawdown,
                RepairAction::Truncation,
                "MARKET",
                0.015,
                &[],
                &all
            )
            .is_none()
        );
        let s = repair_with(
            "rank(close)",
            FailKind::Drawdown,
            RepairAction::Smooth,
            "MARKET",
            0.08,
            &[],
            &all,
        )
        .unwrap();
        // The smoother is ts_mean: ts_decay_linear is blacklisted from alpha creation.
        assert!(s.expression.starts_with("ts_mean("), "{}", s.expression);
        assert_eq!(
            repair_arm(FailKind::Drawdown, RepairAction::Truncation),
            "r:drawdown:truncation"
        );
    }
}
