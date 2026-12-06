//! Python alphas composed from NumPy building blocks, so each draft carries an operation of its own
//! rather than one of a fixed list. A draft is a small program: each field's history window goes
//! through a chain of time-series steps (changes, log changes, rolling means and deviations,
//! exponential smoothing, cumulative sums, cross-sectional demeaning or ranking within each day,
//! signed logs), sometimes combined with another chain (a spread, a product, a ratio, a maximum);
//! the result is reduced over time to one value per instrument (its slope, its last value against
//! the window, where today sits in its range, how long since its peak, its skew, its
//! autocorrelation, its share of up days, its correlation with another chain…), shaped across
//! instruments (rank, z-score, tanh, signed root, clipping, a condition on another signal) and
//! finished as a rank or a z-score. The steps are written out as NumPy in a helper function named
//! after what it computes, so every draft is readable and different.
//!
//! Every draft is written in BRAIN's form (the fields listed in the decorator, the universe
//! masked, a float32 return), NaN-safe throughout, and checked like any Python alpha before it is
//! offered.

use crate::generate::PyDraft;

/// A small, seeded random source (SplitMix64): the same seed gives the same drafts.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// The helper's body as it is written, with fresh names for its intermediate values.
struct Body {
    lines: Vec<String>,
    next: usize,
}

impl Body {
    fn fresh(&mut self, stem: &str) -> String {
        self.next += 1;
        format!("{stem}_{}", self.next)
    }
    fn line(&mut self, text: String) {
        self.lines.push(text);
    }
}

/// A day-by-instrument array: its variable, the rows it keeps of the window, what it is, and
/// whether it takes both signs (a change does; a price, a volatility or a rank does not), which
/// decides the steps that make sense on it.
#[derive(Clone)]
struct Panel {
    var: String,
    rows: u32,
    what: String,
    signed: bool,
}

/// One value per instrument, and what it is.
struct Vector {
    var: String,
    what: String,
}

/// The fewest rows a reduction over time is given.
const MIN_ROWS: u32 = 8;

/// A time-series step on a panel, when it leaves enough rows.
fn step(b: &mut Body, rng: &mut Rng, p: &Panel) -> Option<Panel> {
    let x = &p.var;
    let spare = p.rows.saturating_sub(MIN_ROWS);
    let choice = rng.below(11);
    let (k, need) = {
        let k = *rng.pick(&[2u32, 3, 5, 10, 20]);
        (k, k)
    };
    if need > spare && matches!(choice, 0 | 2 | 3 | 4 | 10) {
        return None;
    }
    let t = b.fresh("step");
    // A running total only of something that rises and falls.
    if choice == 9 && !p.signed {
        return None;
    }
    let (rows, what, signed) = match choice {
        0 => {
            b.line(format!("{t} = {x}[{k}:] - {x}[:-{k}]"));
            (p.rows - k, format!("the {k}-day change of {}", p.what), true)
        }
        1 => {
            if spare < 1 {
                return None;
            }
            b.line(format!(
                "{t} = np.diff(np.log(np.where({x} > 0, {x}, np.nan)), axis=0)"
            ));
            (p.rows - 1, format!("the daily log change of {}", p.what), true)
        }
        2 => {
            b.line(format!(
                "{t} = ({x}[{k}:] - {x}[:-{k}]) / np.where(np.abs({x}[:-{k}]) > 0, np.abs({x}[:-{k}]), np.nan)"
            ));
            (
                p.rows - k,
                format!("the {k}-day percentage change of {}", p.what),
                true,
            )
        }
        3 | 4 => {
            // A rolling mean (3) or standard deviation (4) over k days, from running sums.
            let (v, s, q, n) = (
                b.fresh("valid"),
                b.fresh("sums"),
                b.fresh("squares"),
                b.fresh("counts"),
            );
            b.line(format!("{v} = ~np.isnan({x})"));
            b.line(format!(
                "{s} = np.concatenate([np.zeros((1, {x}.shape[1])), np.cumsum(np.where({v}, {x}, 0.0), axis=0, dtype=np.float64)])"
            ));
            b.line(format!(
                "{n} = np.concatenate([np.zeros((1, {x}.shape[1])), np.cumsum({v}, axis=0, dtype=np.float64)])"
            ));
            let count = format!("({n}[{k}:] - {n}[:-{k}])");
            let mean = format!("({s}[{k}:] - {s}[:-{k}]) / np.maximum({count}, 1)");
            if choice == 3 {
                b.line(format!("{t} = np.where({count} > 0, {mean}, np.nan)"));
                (
                    p.rows - k + 1,
                    format!("the {k}-day average of {}", p.what),
                    p.signed,
                )
            } else {
                b.line(format!(
                    "{q} = np.concatenate([np.zeros((1, {x}.shape[1])), np.cumsum(np.where({v}, {x}, 0.0) ** 2, axis=0, dtype=np.float64)])"
                ));
                b.line(format!(
                    "{t} = np.where({count} > 1, np.sqrt(np.maximum(({q}[{k}:] - {q}[:-{k}]) / np.maximum({count}, 1) - ({mean}) ** 2, 0.0)), np.nan)"
                ));
                (
                    p.rows - k + 1,
                    format!("the {k}-day volatility of {}", p.what),
                    false,
                )
            }
        }
        5 => {
            let a = *rng.pick(&[0.1f32, 0.2, 0.3, 0.5]);
            b.line(format!("{t} = np.array({x}, dtype=np.float64)"));
            b.line(format!("for day in range(1, {t}.shape[0]):"));
            b.line(format!("    before, now = {t}[day - 1], {t}[day]"));
            b.line(format!(
                "    {t}[day] = np.where(np.isnan(now), before, np.where(np.isnan(before), now, {a} * now + {} * before))",
                1.0 - a
            ));
            (
                p.rows,
                format!("{} smoothed exponentially (weight {a})", p.what),
                p.signed,
            )
        }
        6 => {
            b.line(format!(
                "{t} = {x} - np.nansum({x}, axis=1, keepdims=True) / np.maximum(np.sum(~np.isnan({x}), axis=1, keepdims=True), 1)"
            ));
            (
                p.rows,
                format!("{} less each day's cross-sectional mean", p.what),
                true,
            )
        }
        7 => {
            let o = b.fresh("order");
            b.line(format!(
                "{o} = np.argsort(np.argsort(np.where(np.isnan({x}), np.inf, {x}), axis=1), axis=1).astype(np.float64)"
            ));
            b.line(format!(
                "{t} = np.where(np.isnan({x}), np.nan, {o} / np.maximum(np.sum(~np.isnan({x}), axis=1, keepdims=True) - 1, 1))"
            ));
            (p.rows, format!("{} ranked within each day", p.what), false)
        }
        8 => {
            b.line(format!("{t} = np.sign({x}) * np.log1p(np.abs({x}))"));
            (p.rows, format!("the signed log of {}", p.what), p.signed)
        }
        9 => {
            b.line(format!(
                "{t} = np.cumsum(np.where(np.isnan({x}), 0.0, {x}), axis=0)"
            ));
            (p.rows, format!("the running total of {}", p.what), true)
        }
        _ => {
            // Detrended: the value less its own k-day average.
            let inner = step_mean(b, x, k);
            b.line(format!("{t} = {x}[{k} - 1:] - {inner}"));
            (
                p.rows - k + 1,
                format!("{} less its {k}-day average", p.what),
                true,
            )
        }
    };
    Some(Panel {
        var: t,
        rows,
        what,
        signed,
    })
}

/// The k-day rolling mean of `x`, aligned to its last rows.
fn step_mean(b: &mut Body, x: &str, k: u32) -> String {
    let (v, s, n, t) = (
        b.fresh("valid"),
        b.fresh("sums"),
        b.fresh("counts"),
        b.fresh("mean"),
    );
    b.line(format!("{v} = ~np.isnan({x})"));
    b.line(format!(
        "{s} = np.concatenate([np.zeros((1, {x}.shape[1])), np.cumsum(np.where({v}, {x}, 0.0), axis=0, dtype=np.float64)])"
    ));
    b.line(format!(
        "{n} = np.concatenate([np.zeros((1, {x}.shape[1])), np.cumsum({v}, axis=0, dtype=np.float64)])"
    ));
    b.line(format!(
        "{t} = np.where(({n}[{k}:] - {n}[:-{k}]) > 0, ({s}[{k}:] - {s}[:-{k}]) / np.maximum({n}[{k}:] - {n}[:-{k}], 1), np.nan)"
    ));
    t
}

/// Two panels combined day by day, over the rows they share.
fn combine(b: &mut Body, rng: &mut Rng, a: &Panel, c: &Panel) -> Panel {
    let m = b.fresh("rows");
    let t = b.fresh("both");
    let rows = a.rows.min(c.rows);
    b.line(format!("{m} = min({}.shape[0], {}.shape[0])", a.var, c.var));
    let (l, r) = (format!("{}[-{m}:]", a.var), format!("{}[-{m}:]", c.var));
    // A product or a ratio takes the sign of a side that has one; a difference or a maximum of
    // two things of different scales is one-sided in practice, so it counts as two-signed only
    // when both sides are.
    let either = a.signed || c.signed;
    let both = a.signed && c.signed;
    let (code, what, signed) = match rng.below(5) {
        0 => (format!("{l} - {r}"), format!("{} less {}", a.what, c.what), both),
        1 => (
            format!("{l} * {r}"),
            format!("{} times {}", a.what, c.what),
            either,
        ),
        2 => (
            format!("{l} / np.where(np.abs({r}) > 0, {r}, np.nan)"),
            format!("{} relative to {}", a.what, c.what),
            either,
        ),
        3 => (
            format!("np.fmax({l}, {r})"),
            format!("the larger of {} and {}", a.what, c.what),
            both,
        ),
        _ => (
            format!("np.where({l} > {r}, 1.0, -1.0) * np.abs({l} - {r})"),
            format!("how far {} is above or below {}", a.what, c.what),
            both,
        ),
    };
    b.line(format!("{t} = {code}"));
    Panel {
        var: t,
        rows,
        what,
        signed,
    }
}

/// A reduction over time: one value per instrument.
fn reduce(b: &mut Body, rng: &mut Rng, p: &Panel, other: Option<&Panel>) -> Vector {
    let x = &p.var;
    let t = b.fresh("per_stock");
    let count = b.fresh("count");
    let mean = b.fresh("average");
    let stats = |b: &mut Body| {
        b.line(format!("{count} = np.sum(~np.isnan({x}), axis=0)"));
        b.line(format!(
            "{mean} = np.nansum({x}, axis=0) / np.maximum({count}, 1)"
        ));
    };
    let mut choice = if other.is_some() && rng.chance(35) {
        99
    } else {
        rng.below(12)
    };
    // The share of up days, or of upward movement, means something only for what can fall.
    if matches!(choice, 9 | 10) && !p.signed {
        choice = *rng.pick(&[3usize, 4, 5, 11]);
    }
    let what = match choice {
        0 => {
            b.line(format!("{t} = {x}[-1]"));
            format!("{}, today", p.what)
        }
        1 => {
            stats(b);
            b.line(format!("{t} = np.where({count} > 0, {mean}, np.nan)"));
            format!("the average of {} over the window", p.what)
        }
        2 => {
            stats(b);
            b.line(format!(
                "{t} = np.where({count} > 1, np.sqrt(np.nansum(({x} - {mean}) ** 2, axis=0) / np.maximum({count} - 1, 1)), np.nan)"
            ));
            format!("how much {} varies over the window", p.what)
        }
        3 => {
            let (v, d, dm, cov, var) = (
                b.fresh("valid"),
                b.fresh("days"),
                b.fresh("mid"),
                b.fresh("cov"),
                b.fresh("var"),
            );
            stats(b);
            b.line(format!("{v} = ~np.isnan({x})"));
            b.line(format!(
                "{d} = np.where({v}, np.arange({x}.shape[0], dtype=np.float64)[:, None], np.nan)"
            ));
            b.line(format!("{dm} = np.nansum({d}, axis=0) / np.maximum({count}, 1)"));
            b.line(format!(
                "{cov} = np.nansum(({d} - {dm}) * ({x} - {mean}), axis=0)"
            ));
            b.line(format!("{var} = np.nansum(({d} - {dm}) ** 2, axis=0)"));
            b.line(format!(
                "{t} = np.where({var} > 0, {cov} / np.where({var} > 0, {var}, 1.0), np.nan)"
            ));
            format!("the trend (slope) of {}", p.what)
        }
        4 => {
            b.line(format!(
                "{t} = np.where(np.isnan({x}[-1]), np.nan, np.sum({x}[:-1] < {x}[-1], axis=0) / np.maximum(np.sum(~np.isnan({x}[:-1]), axis=0), 1))"
            ));
            format!("where {} today ranks within its own history", p.what)
        }
        5 => {
            let (hi, lo) = (b.fresh("high"), b.fresh("low"));
            b.line(format!(
                "{hi} = np.max(np.where(np.isnan({x}), -np.inf, {x}), axis=0)"
            ));
            b.line(format!(
                "{lo} = np.min(np.where(np.isnan({x}), np.inf, {x}), axis=0)"
            ));
            b.line(format!(
                "{t} = np.where(np.isfinite({hi}) & ({hi} > {lo}), ({x}[-1] - {lo}) / np.where({hi} > {lo}, {hi} - {lo}, 1.0), np.nan)"
            ));
            format!("where {} sits today between its window low and high", p.what)
        }
        6 => {
            let any = b.fresh("seen");
            let peak = rng.chance(50);
            let (fill, f, word) = if peak {
                ("-np.inf", "argmax", "high")
            } else {
                ("np.inf", "argmin", "low")
            };
            b.line(format!("{any} = np.any(~np.isnan({x}), axis=0)"));
            b.line(format!(
                "{t} = np.where({any}, np.{f}(np.where(np.isnan({x}[::-1]), {fill}, {x}[::-1]), axis=0), np.nan)"
            ));
            format!("the days since the window {word} of {}", p.what)
        }
        7 => {
            let sd = b.fresh("spread");
            stats(b);
            b.line(format!(
                "{sd} = np.sqrt(np.nansum(({x} - {mean}) ** 2, axis=0) / np.maximum({count}, 1))"
            ));
            b.line(format!(
                "{t} = np.where(({count} > 2) & ({sd} > 0), np.nansum((({x} - {mean}) / np.where({sd} > 0, {sd}, 1.0)) ** 3, axis=0) / np.maximum({count}, 1), np.nan)"
            ));
            format!("the skew of {}", p.what)
        }
        8 => {
            let (a, c) = (b.fresh("later"), b.fresh("earlier"));
            b.line(format!("{a}, {c} = {x}[1:], {x}[:-1]"));
            pair_corr(b, &t, &a, &c);
            format!("how much {} follows its own previous day", p.what)
        }
        9 => {
            b.line(format!(
                "{t} = np.where(np.sum(~np.isnan({x}), axis=0) > 0, np.sum({x} > 0, axis=0) / np.maximum(np.sum(~np.isnan({x}), axis=0), 1), np.nan)"
            ));
            format!("the share of days {} is positive", p.what)
        }
        10 => {
            let (up, total) = (b.fresh("up"), b.fresh("total"));
            b.line(format!("{up} = np.nansum(np.where({x} > 0, {x}, 0.0), axis=0)"));
            b.line(format!("{total} = np.nansum(np.abs({x}), axis=0)"));
            b.line(format!(
                "{t} = np.where({total} > 0, {up} / np.where({total} > 0, {total}, 1.0), np.nan)"
            ));
            format!("the upward share of the movement of {}", p.what)
        }
        11 => {
            let sd = b.fresh("spread");
            stats(b);
            b.line(format!(
                "{sd} = np.sqrt(np.nansum(({x} - {mean}) ** 2, axis=0) / np.maximum({count} - 1, 1))"
            ));
            b.line(format!(
                "{t} = np.where(({count} > 1) & ({sd} > 0), ({x}[-1] - {mean}) / np.where({sd} > 0, {sd}, 1.0), np.nan)"
            ));
            format!("{} today against its window, in standard deviations", p.what)
        }
        _ => {
            let o = other.expect("a second panel");
            let m = b.fresh("rows");
            let (a, c) = (b.fresh("first"), b.fresh("second"));
            b.line(format!("{m} = min({x}.shape[0], {}.shape[0])", o.var));
            b.line(format!("{a}, {c} = {x}[-{m}:], {}[-{m}:]", o.var));
            pair_corr(b, &t, &a, &c);
            format!("the correlation over time of {} with {}", p.what, o.what)
        }
    };
    Vector { var: t, what }
}

/// `t` = each instrument's correlation over time of `a` and `c` (equal shapes), where both exist.
fn pair_corr(b: &mut Body, t: &str, a: &str, c: &str) {
    let (both, n, am, cm, ad, cd, num, den) = (
        b.fresh("both"),
        b.fresh("count"),
        b.fresh("mean_a"),
        b.fresh("mean_b"),
        b.fresh("dev_a"),
        b.fresh("dev_b"),
        b.fresh("num"),
        b.fresh("den"),
    );
    b.line(format!("{both} = ~np.isnan({a}) & ~np.isnan({c})"));
    b.line(format!("{n} = np.sum({both}, axis=0)"));
    b.line(format!(
        "{am} = np.sum(np.where({both}, {a}, 0.0), axis=0) / np.maximum({n}, 1)"
    ));
    b.line(format!(
        "{cm} = np.sum(np.where({both}, {c}, 0.0), axis=0) / np.maximum({n}, 1)"
    ));
    b.line(format!("{ad} = np.where({both}, {a} - {am}, 0.0)"));
    b.line(format!("{cd} = np.where({both}, {c} - {cm}, 0.0)"));
    b.line(format!("{num} = np.sum({ad} * {cd}, axis=0)"));
    b.line(format!(
        "{den} = np.sqrt(np.sum({ad} ** 2, axis=0) * np.sum({cd} ** 2, axis=0))"
    ));
    b.line(format!(
        "{t} = np.where(({n} > 2) & ({den} > 0), {num} / np.where({den} > 0, {den}, 1.0), np.nan)"
    ));
}

/// Cross-sectional z-score of `v` into a new name.
fn zscore(b: &mut Body, v: &str) -> String {
    let (m, s, t) = (b.fresh("mid"), b.fresh("width"), b.fresh("z"));
    b.line(format!(
        "{m} = np.nansum({v}) / max(int(np.sum(~np.isnan({v}))), 1)"
    ));
    b.line(format!(
        "{s} = np.sqrt(np.nansum(({v} - {m}) ** 2) / max(int(np.sum(~np.isnan({v}))) - 1, 1))"
    ));
    b.line(format!(
        "{t} = ({v} - {m}) / {s} if {s} > 0 else np.full_like({v}, np.nan)"
    ));
    t
}

/// Cross-sectional rank of `v` (0 to 1, NaN kept) into a new name.
fn rank(b: &mut Body, v: &str) -> String {
    let (o, n, t) = (b.fresh("order"), b.fresh("count"), b.fresh("rank"));
    b.line(format!(
        "{o} = np.argsort(np.argsort(np.where(np.isnan({v}), np.inf, {v}))).astype(np.float64)"
    ));
    b.line(format!("{n} = int(np.sum(~np.isnan({v})))"));
    b.line(format!(
        "{t} = np.where(np.isnan({v}), np.nan, {o} / max({n} - 1, 1))"
    ));
    t
}

/// A shaping step across instruments.
fn shape(b: &mut Body, rng: &mut Rng, v: Vector, other: Option<&Vector>) -> Vector {
    let choice = if other.is_some() && rng.chance(40) {
        99
    } else {
        rng.below(6)
    };
    match choice {
        0 => {
            let z = zscore(b, &v.var);
            let t = b.fresh("shaped");
            b.line(format!("{t} = np.tanh({z} / 2.0)"));
            Vector {
                var: t,
                what: format!("{}, squashed (tanh of its z-score)", v.what),
            }
        }
        1 => {
            let t = b.fresh("shaped");
            b.line(format!("{t} = np.sign({v}) * np.sqrt(np.abs({v}))", v = v.var));
            Vector {
                var: t,
                what: format!("the signed square root of {}", v.what),
            }
        }
        2 => {
            let z = zscore(b, &v.var);
            let t = b.fresh("shaped");
            b.line(format!("{t} = np.clip({z}, -3.0, 3.0)"));
            Vector {
                var: t,
                what: format!("{}, z-scored and clipped at three", v.what),
            }
        }
        3 => {
            let t = b.fresh("shaped");
            b.line(format!("{t} = -{}", v.var));
            Vector {
                var: t,
                what: format!("against {}", v.what),
            }
        }
        4 => {
            let z = zscore(b, &v.var);
            let t = b.fresh("shaped");
            b.line(format!("{t} = np.sign({z}) * {z} ** 2"));
            Vector {
                var: t,
                what: format!("{}, its extremes stretched", v.what),
            }
        }
        5 => {
            let r = rank(b, &v.var);
            let t = b.fresh("shaped");
            b.line(format!("{t} = {r} - 0.5"));
            Vector {
                var: t,
                what: format!("{}, ranked and centred", v.what),
            }
        }
        _ => {
            let o = other.expect("a second signal");
            let (ra, rb, t) = (rank(b, &v.var), rank(b, &o.var), b.fresh("shaped"));
            match rng.below(3) {
                0 => {
                    b.line(format!("{t} = {ra} - {rb}"));
                    Vector {
                        var: t,
                        what: format!("{} ranked against {}", v.what, o.what),
                    }
                }
                1 => {
                    b.line(format!("{t} = ({ra} - 0.5) * ({rb} - 0.5)"));
                    Vector {
                        var: t,
                        what: format!("{} where {} agrees", v.what, o.what),
                    }
                }
                _ => {
                    b.line(format!("{t} = np.where({rb} > 0.5, {ra} - 0.5, 0.5 - {ra})"));
                    Vector {
                        var: t,
                        what: format!("{}, reversed where {} is low", v.what, o.what),
                    }
                }
            }
        }
    }
}

/// A short, valid identifier from a field id.
fn short(field: &str) -> String {
    let s: String = field
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    s.chars()
        .take(20)
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

/// FNV-1a, for a short tag naming each composition.
fn tag(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:04x}", h & 0xffff)
}

/// The leading word of what a reduction measures, for the draft's name.
fn stem(what: &str) -> &'static str {
    let w = what.to_ascii_lowercase();
    [
        ("trend", "trend"),
        ("correlation", "comove"),
        ("follows", "persistence"),
        ("skew", "skew"),
        ("days since", "recency"),
        ("between its window low and high", "range"),
        ("ranks within its own history", "percentile"),
        ("standard deviations", "zscore"),
        ("varies", "volatility"),
        ("share of days", "breadth"),
        ("upward", "updraft"),
        ("average", "level"),
    ]
    .iter()
    .find(|(k, _)| w.contains(k))
    .map_or("signal", |(_, s)| s)
}

/// One composed draft from `fields` (matrix fields), different for each `seed`. `None` when the
/// composition did not come together (too little history for its steps).
pub fn compose(fields: &[&str], seed: u64) -> Option<PyDraft> {
    if fields.is_empty() {
        return None;
    }
    let mut rng = Rng(seed ^ 0xA5A5_5A5A_1234_5678);
    let window = *rng.pick(&[30u32, 40, 60, 90, 120]);
    // One or two fields; a second chain of the same field is a different reading of it.
    let first = *rng.pick(fields);
    let second = if fields.len() > 1 && rng.chance(55) {
        let mut f = *rng.pick(fields);
        for _ in 0..4 {
            if f != first {
                break;
            }
            f = *rng.pick(fields);
        }
        Some(f).filter(|f| *f != first)
    } else {
        None
    };
    let used: Vec<&str> = std::iter::once(first).chain(second).collect();
    let args: Vec<String> = used.iter().map(|f| format!("{}_window", short(f))).collect();
    let mut b = Body {
        lines: Vec::new(),
        next: 0,
    };
    let chain = |b: &mut Body, rng: &mut Rng, var: &str, field: &str| -> Panel {
        // A field's level is treated as one-signed (prices, sizes, counts): its changes are not.
        let mut p = Panel {
            var: var.to_string(),
            rows: window,
            what: field.to_string(),
            signed: false,
        };
        for _ in 0..1 + rng.below(3) {
            if let Some(next) = step(b, rng, &p) {
                p = next;
            }
        }
        p
    };
    let a = chain(&mut b, &mut rng, &args[0], first);
    let other = match second {
        Some(f) => Some(chain(&mut b, &mut rng, &args[1], f)),
        // The same field read another way, now and then.
        None if rng.chance(30) => {
            let p = chain(&mut b, &mut rng, &args[0], first);
            (p.what != a.what).then_some(p)
        }
        None => None,
    };
    // Combined day by day, or each reduced on its own and combined across instruments.
    let joined = other.is_some() && rng.chance(40);
    let main = match (&other, joined) {
        (Some(o), true) => combine(&mut b, &mut rng, &a, o),
        _ => a.clone(),
    };
    if main.rows < MIN_ROWS / 2 {
        return None;
    }
    let reduced = reduce(
        &mut b,
        &mut rng,
        &main,
        if joined { None } else { other.as_ref() },
    );
    let partner = match (&other, joined) {
        (Some(o), false) if rng.chance(50) => Some(reduce(&mut b, &mut rng, o, None)),
        _ => None,
    };
    let mut v = shape(&mut b, &mut rng, reduced, partner.as_ref());
    if rng.chance(35) {
        v = shape(&mut b, &mut rng, v, None);
    }
    // Finished as a rank or a z-score across instruments.
    let (out, finish) = if rng.chance(60) {
        (rank(&mut b, &v.var), "ranked across instruments")
    } else {
        (zscore(&mut b, &v.var), "z-scored across instruments")
    };
    let idea = format!("{}, {finish}.", capitalize(&v.what));
    let body_text = b.lines.join("\n");
    let name = format!("{}_{}_{}", stem(&v.what), short(first), tag(&body_text));
    let helper_name = format!("{name}_signal");
    let mut helper = format!(
        "def {helper_name}({}) -> npt.NDArray[np.float32]:\n    \"\"\"{idea}\"\"\"\n    with np.errstate(all=\"ignore\"):\n",
        args.iter()
            .map(|a| format!("{a}: npt.NDArray[np.float32]"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for l in &b.lines {
        helper.push_str("        ");
        helper.push_str(l);
        helper.push('\n');
    }
    helper.push_str(&format!(
        "    return np.where(np.isfinite({out}), {out}, np.nan).astype(np.float32)\n"
    ));
    let windows: String = used
        .iter()
        .zip(&args)
        .map(|(f, a)| format!("    {a} = data.{f}[-LOOKBACK_DAYS:].astype(np.float32)\n"))
        .collect();
    let body = format!("{windows}    alpha_values = {helper_name}({})\n", args.join(", "));
    let code = crate::generate::write(&name, &idea, &used, &[(&helper_name, &helper)], window, &body);
    Some(PyDraft {
        name,
        idea,
        code,
        fields: used.iter().map(|f| f.to_string()).collect(),
        lookback: window,
    })
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositions_are_new_checked_and_run() {
        let fields = ["close", "volume", "returns"];
        let mut names = std::collections::BTreeSet::new();
        let mut bodies = std::collections::BTreeSet::new();
        let mut stems = std::collections::BTreeSet::new();
        let mut ran_any = false;
        for seed in 0..80u64 {
            let Some(d) = compose(&fields, seed) else { continue };
            names.insert(d.name.clone());
            bodies.insert(d.code.clone());
            stems.insert(d.name.split('_').next().unwrap_or_default().to_string());
            let r = crate::check(&d.code, &pw_fx::NoCatalog);
            assert!(
                r.diagnostics.is_empty(),
                "{}: {:#?}\n{}",
                d.name,
                r.diagnostics,
                d.code
            );
            assert!(d.fields.iter().all(|f| fields.contains(&f.as_str())));
            if seed % 4 == 0 {
                let ran = crate::harness::run(
                    &d.code,
                    &d.fields,
                    &crate::harness::HarnessOptions {
                        lookback: d.lookback,
                        days: 6,
                        ..Default::default()
                    },
                );
                if ran
                    .error
                    .as_ref()
                    .is_some_and(|e| e.kind == "python" || e.kind == "numpy")
                {
                    continue; // no Python and NumPy here
                }
                ran_any = true;
                assert!(ran.ok, "{}: {ran:#?}\n{}", d.name, d.code);
                // Never a vector that is all NaN (a composition that says the same for everyone).
                assert!(
                    ran.nan_share.is_none_or(|s| s < 0.95),
                    "{}: all NaN\n{}",
                    d.name,
                    d.code
                );
            }
        }
        assert!(
            bodies.len() >= 70,
            "almost every seed a different program: {}",
            bodies.len()
        );
        assert_eq!(names.len(), bodies.len(), "each named after its own composition");
        assert!(stems.len() >= 8, "many kinds of reduction: {stems:?}");
        let _ = ran_any;
        assert_eq!(compose(&["close"], 5).unwrap().fields, ["close"]);
        assert!(compose(&[], 1).is_none());
    }
}
