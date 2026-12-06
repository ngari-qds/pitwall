//! Every Fast Expression, selection and combo expression that appears in the BRAIN documentation
//! (Starter, Intermediate and example packs, settings, neutralization, consultant guides, SuperAlpha
//! pages). Each must parse without errors, format idempotently, and keep its canonical hash through
//! formatting.

use pw_fx::{CheckOptions, NoCatalog, Scope, canonical, check, format, parse};

const REGULAR: &[&str] = &[
    "volume",
    "inventory_turnover",
    "-ts_delta(close, 5)",
    "-Delta(close, 5)",
    "1/close",
    "close/open",
    "rank(sales/assets)",
    "rank(-returns)",
    "ts_rank(operating_income,252)",
    "-ts_rank(fn_liab_fair_val_l1_a,252)",
    "liabilities/assets",
    "group_rank(ts_rank(est_eps/close, 60),industry)",
    "-ts_std_dev(scl12_buzz, 10)",
    "group_rank(-ts_zscore(enterprise_value/cashflow, 63),industry)",
    "-ts_corr(est_ptp,est_fcf,252)",
    "implied_volatility_call_120/parkinson_volatility_120",
    "trade_when(pcr_oi_270 < 1, (implied_volatility_call_270-implied_volatility_put_270), -1)",
    "(implied_volatility_call_180- implied_volatility_put_180)/implied_volatility_mean_180",
    "cum_rel_return = (1+ts_delay(rel_ret_all,4))*(1+ts_delay(rel_ret_all,3))*(1+ts_delay(rel_ret_all,2))*(1+ts_delay(rel_ret_all,1))*(1+rel_ret_all);\n\
     cum_return = (1+ts_delay(returns,4))*(1+ts_delay(returns,3))*(1+ts_delay(returns,2))*(1+ts_delay(returns,1))*(1+returns);\n\
     cum_rel_return -cum_return",
    "ts_regression(ts_sum(ts_backfill(fnd6_newqv1300_ivltq,60),252),ts_step(1),756,rettype = 2)",
    "ts_decay_linear(ts_scale(est_cashflow_op,252),22)-ts_decay_linear(ts_scale(est_capex,252),22)",
    "slope = ts_regression(ts_backfill(news_pct_1min,60), ts_step(1), 5, rettype=2);\n\
     winsorize(-ts_backfill(news_max_up_ret,60) * abs(slope),std = 4)",
    "group_rank(pasteurize(sales_growth),sector) - group_rank(sales_growth,sector)",
    "ts_zscore(etz_eps, 252)",
    "is_nan(ts_zscore(etz_eps, 252)) ? ts_zscore(est_eps, 252) : ts_zscore(etz_eps, 252)",
    "groupmax(sales, industry)",
    "datafield",
    "datafield != 0 ? 1 : 0",
    "ts_std_dev(datafield,22) != 0 ? 1 : 0",
    "abs(datafield) > 1",
    "ts_median(datafield, 1000) > 0.5",
    "0.2 < scale_down(datafield) && scale_down(datafield) < 0.4",
    "close <= 0",
    "asset_group = bucket(rank(assets), range=\"0.1, 1, 0.1\");\ngroup_zscore(ts_rank(eps, 252), densify(asset_group))",
    "alpha = ts_rank(eps, 252); group = densify(group_cartesian_product(industry, country)); group_neutralize(alpha, group)",
    "group = group_cartesian_product(sector, sta1_top1000c50); alpha = group_rank(ts_rank(eps, 252), group); group_neutralize(alpha, group)",
    "vec_count(nws12_afterhsz_120_min)",
    "vec_avg(scl15_d1_sentiment)",
    "vec_choose(x, nth=0)",
    "vec_percentage(x, percentage=0.5)",
    "trade_when(ts_mean(opt6_fcstr2imp, 60) > 0.5, signal, -1)",
    "subtract(ts_zscore(x, 60), ts_zscore(y, 60))",
    "ts_regression(x, y, 60, rettype=0)",
    "ts_decay_linear(signal, 5) * rank(volume*close) + ts_decay_linear(signal, 10) * (1 - rank(volume*close))",
    "rank(cap) < 0.6 ? rank(cap) > 0.1 ? cap : 0 : 0",
    "event=days_from_last_change(eps)<=5 && ts_delay(est_eps,10) <eps ;\ntrade_when(event,rank(eps/est_eps),-1)",
    "event = days_from_last_change(eps)<=5 && ts_delay(est_eps,10) < eps ;\nif_else(event, 0.5 + rank(sales/assets), rank(sales/assets) )",
    "ts_rank(rank(returns))",
    "new_group = densify(country) + densify(industry)*100; group_neutralize(rank(eps), new_group)",
    "/* block comment */ rank(close) /* trailing */",
    "a = 1;\n/* comment between statements */\nb = rank(a * close);\nb",
];

const SELECTION: &[&str] = &[
    "in(tags, \"my_example_tag\")",
    "category == \"NONE\"",
    "color == \"GREEN\"",
    "in(datasets, \"fundamental6\")",
    "decay <= 2",
    "not(favorite)",
    "long_count > 600",
    "name == \"good_alpha\"",
    "neutralization == \"MARKET\"",
    "operator_count < 10",
    "turnover < 0.30",
    "universe == \"TOP1000\"",
    "universe_size(universe) >= 2000",
    "in(datafields, \"returns\")",
    "dataset_count == 1",
    "self_correlation <= 0.6",
    "os_start_date > \"2020-01-01\"",
    "not(in(datacategories, \"fundamental\"))",
    "in(classifications, \"POWER_POOL\")",
    "author_activity > 0.7 && author_activity < 0.9",
    "in(datafields, 'country')",
    "neutralization == 'COUNTRY'",
    "os_start_date <= '2022-01-23'",
    "(turnover <= 0.2) + 100 * own",
    "in(datacategories, \"analyst\") && datafield_count<=3 && turnover>=0.5 && turnover<0.51 && os_start_date>\"2020-01-01\"",
];

const COMBO: &[&str] = &[
    "1",
    "stats = generate_stats(alpha); ts_ir(stats.returns, 250)",
    "stats = generate_stats(alpha); innerCorr = self_corr(stats.returns, 500); ic = if_else(innerCorr == 1.0, nan, innerCorr); maxCorr = reduce_max(ic); 1 - maxCorr",
    "stats = generate_stats(alpha); ts_ir(stats.returns, 500)",
];

fn assert_round_trip(src: &str, scope: Scope) {
    let parsed = parse(src);
    let errors: Vec<_> = parsed
        .diagnostics
        .iter()
        .filter(|d| d.severity == pw_fx::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "parse errors in {src:?}: {errors:#?}");

    let once = format(src).expect("formats");
    let twice = format(&once).expect("formats again");
    assert_eq!(once, twice, "formatting is not idempotent for {src:?}");

    let before = canonical(src).expect("canonical");
    let after = canonical(&once).expect("canonical after formatting");
    assert_eq!(
        before.hash, after.hash,
        "formatting changed the identity of {src:?}"
    );

    let report = check(
        src,
        &NoCatalog,
        &CheckOptions {
            scope,
            ..CheckOptions::default()
        },
    );
    assert!(report.is_simulatable(), "{src:?}: {:#?}", report.diagnostics);
}

#[test]
fn regular_expressions_from_the_docs() {
    // The docs show this one only to explain nesting; BRAIN needs ts_rank's window, and Pitwall
    // knows that even before the operators are synced.
    let incomplete = ["ts_rank(rank(returns))"];
    for src in REGULAR.iter().filter(|s| !incomplete.contains(s)) {
        assert_round_trip(src, Scope::Regular);
    }
    let report = check("ts_rank(rank(returns))", &NoCatalog, &CheckOptions::default());
    assert!(report.diagnostics.iter().any(|d| d.code == "FX0011"));
}

#[test]
fn selection_expressions_from_the_docs() {
    for src in SELECTION {
        assert_round_trip(src, Scope::Selection);
    }
}

#[test]
fn combo_expressions_from_the_docs() {
    for src in COMBO {
        assert_round_trip(src, Scope::Combo);
    }
}

/// Operator definitions written the way BRAIN's `/operators` gives them, quirks included: infix
/// definitions, a second form after the call, `..` for any number of inputs, spaces in names.
const BRAIN_DEFINITIONS: &[(&str, &str)] = &[
    ("abs", "abs(x)"),
    ("add", "add(x, y, filter = false), x + y"),
    ("subtract", "subtract(x, y, filter=false), x - y"),
    ("multiply", "multiply(x ,y, ... , filter=false), x * y"),
    ("divide", "divide(x, y), x / y"),
    ("inverse", "inverse(x)"),
    ("log", "log(x)"),
    ("max", "max(x, y, ..)"),
    ("min", "min(x, y ..)"),
    ("power", "power(x, y)"),
    ("sign", "sign(x)"),
    ("signed_power", "signed_power(x, y)"),
    ("and", "and(input1, input2)"),
    ("or", "or(input1, input2)"),
    ("not", "not(x)"),
    ("less", "input1 < input2"),
    ("greater", "input1 > input2"),
    ("equal", "input1 == input2"),
    ("not_equal", "input1!= input2"),
    ("if_else", "if_else(input1, input2, input 3)"),
    ("is_nan", "is_nan(input)"),
    ("days_from_last_change", "days_from_last_change(x)"),
    ("ts_delay", "ts_delay(x, d)"),
    ("ts_delta", "ts_delta(x, d)"),
    ("ts_mean", "ts_mean(x, d)"),
    ("ts_median", "ts_median(x, d)"),
    ("ts_rank", "ts_rank(x, d, constant = 0)"),
    ("ts_scale", "ts_scale(x, d, constant = 0)"),
    ("ts_std_dev", "ts_std_dev(x, d)"),
    ("ts_sum", "ts_sum(x, d)"),
    ("ts_zscore", "ts_zscore(x, d)"),
    ("ts_corr", "ts_corr(x, y, d)"),
    ("ts_regression", "ts_regression(y, x, d, lag = 0, rettype = 0)"),
    ("ts_decay_linear", "ts_decay_linear(x, d, dense = false)"),
    ("ts_backfill", "ts_backfill(x,lookback = d, k=1)"),
    ("ts_step", "ts_step(1)"),
    ("kth_element", "kth_element(x, d, k)"),
    ("rank", "rank(x, rate=2)"),
    ("winsorize", "winsorize(x, std=4)"),
    ("pasteurize", "pasteurize(x)"),
    ("group_rank", "group_rank(x, group)"),
    ("group_zscore", "group_zscore(x, group)"),
    ("group_neutralize", "group_neutralize(x, group)"),
    ("group_cartesian_product", "group_cartesian_product(g1, g2)"),
    (
        "bucket",
        "bucket(rank(x), range=\"0, 1, 0.1\" or buckets = \"2,5,6,7,10\")",
    ),
    ("densify", "densify(x)"),
    ("trade_when", "trade_when(x, y, z)"),
    ("vec_avg", "vec_avg(x)"),
    ("vec_count", "vec_count(x)"),
    ("ts_quantile", "ts_quantile(x,d, driver=\"gaussian\" )"),
];

fn brain_catalog() -> pw_fx::MemoryCatalog {
    let mut c = pw_fx::MemoryCatalog::default();
    for (name, def) in BRAIN_DEFINITIONS {
        c.add_named_operator(name, def, &[Scope::Regular], None);
    }
    c
}

#[test]
fn documented_expressions_pass_the_argument_checks() {
    let catalog = brain_catalog();
    // The docs show this one only to explain nesting; BRAIN needs ts_rank's window.
    let incomplete = ["ts_rank(rank(returns))"];
    for src in REGULAR.iter().filter(|s| !incomplete.contains(s)) {
        let report = check(src, &catalog, &CheckOptions::default());
        let wrong: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|d| d.severity == pw_fx::Severity::Error && d.code != "FX0007")
            .collect();
        assert!(wrong.is_empty(), "{src:?}: {wrong:#?}");
    }
    let report = check("ts_rank(rank(returns))", &catalog, &CheckOptions::default());
    assert!(report.diagnostics.iter().any(|d| d.code == "FX0011"));
}

#[test]
fn arguments_are_checked_like_brain_does() {
    let catalog = brain_catalog();
    let codes = |src: &str| -> Vec<&'static str> {
        check(src, &catalog, &CheckOptions::default())
            .diagnostics
            .iter()
            .filter(|d| d.severity == pw_fx::Severity::Error)
            .map(|d| d.code)
            .collect()
    };
    let ok = |src: &str| assert!(codes(src).is_empty(), "{src}: {:?}", codes(src));
    // Literal defaults go by name; a default that names a value (`lookback = d`) may be positional.
    assert_eq!(codes("ts_rank(close, 20, 1)"), ["FX0012"]);
    ok("ts_rank(close, 20, constant=1)");
    ok("ts_backfill(close, 60)");
    assert_eq!(codes("ts_backfill(close, 60, 2)"), ["FX0012"]);
    assert_eq!(codes("rank(close, 2)"), ["FX0012"]);
    assert_eq!(codes("ts_decay_linear(close, 10, true)"), ["FX0012"]);
    // Nothing is assumed about an operator beyond its definition: `k` has no default, so it may
    // go by position until BRAIN says otherwise (see `learned_parameters_are_asked_for`).
    ok("kth_element(close, 20, 5)");
    ok("kth_element(close, 20, k=5)");
    // Unknown and repeated names.
    assert_eq!(codes("ts_rank(close, 20, const=1)"), ["FX0008"]);
    assert_eq!(codes("rank(close, rate=1, rate=2)"), ["FX0008"]);
    ok("ts_rank(x=close, d=20)");
    // Too few, too many; any number for add and max.
    assert_eq!(codes("ts_mean(close)"), ["FX0011"]);
    assert_eq!(codes("ts_mean(close, 20, 5)"), ["FX0011"]);
    ok("add(close, open, high)");
    ok("add(close, open, filter=true)");
    ok("max(close, open, high, low)");
    // Operators whose definition is not a call still have their shape.
    ok("less(close, open)");
    assert_eq!(codes("less(close)"), ["FX0011"]);
    ok("if_else(close > open, 1, -1)");
    assert_eq!(codes("if_else(close > open, 1)"), ["FX0011"]);
    // Usage rules.
    assert_eq!(codes("bucket(rank(cap), range=\"0,1,0.1\")"), ["FX0013"]);
    assert_eq!(codes("group_zscore(close, bucket(rank(cap)))"), ["FX0013"]);
    ok("group_zscore(close, bucket(rank(cap), range=\"0,1,0.1\"))");
    assert!(codes("group_rank(close, bucket(rank(cap), \"0,1,0.1\"))").contains(&"FX0012"));
    assert_eq!(codes("densify(rank(close))"), ["FX0013"]);
    ok("densify(industry)");
    assert_eq!(codes("ts_regression(close, close, 20)"), ["FX0013"]);
    ok("ts_regression(close, ts_delay(close, 1), 20)");
    assert_eq!(codes("ts_delay(close, -1)"), ["FX0014"]);
    // What each argument holds.
    assert_eq!(codes("ts_mean(close, 20.5)"), ["FX0015"]);
    assert_eq!(codes("ts_mean(close, 0)"), ["FX0015"]);
    assert_eq!(codes("ts_mean(close, ts_rank(volume, 5))"), ["FX0015"]);
    ok("w = 20; ts_mean(close, w)");
    assert_eq!(codes("group_rank(close, 3)"), ["FX0015"]);
    assert_eq!(codes("group_rank(close, rank(volume))"), ["FX0015"]);
    ok("group_rank(close, subindustry)");
    ok("g = industry; group_rank(close, g)");
    assert_eq!(codes("ts_decay_linear(close, 10, dense=1)"), ["FX0016"]);
    ok("ts_decay_linear(close, 10, dense=true)");
    assert_eq!(codes("rank(close, rate=\"2\")"), ["FX0016"]);
    assert_eq!(codes("ts_rank(close, 20, constant=close)"), ["FX0016"]);
    assert!(codes("group_rank(close, bucket(rank(cap), range=\"0,1\"))").contains(&"FX0016"));
    assert_eq!(codes("vec_avg(rank(close))"), ["FX0009"]);
    assert_eq!(codes("close / 0"), ["FX0016"]);
    ok("ts_backfill(close, lookback=60)");
    ok("ts_backfill(close, 60)");
    ok("ts_regression(close, ts_delay(close, 1), 20, lag=0, rettype=2)");
    ok("ts_delay(close, 5) * -1");
    ok("-ts_delay(close, 1)");
    // Values BRAIN accepts for parameters with a fixed range.
    assert_eq!(
        codes("ts_regression(close, ts_delay(close, 1), 20, rettype=12)"),
        ["FX0016"]
    );
    assert_eq!(
        codes("ts_regression(close, ts_delay(close, 1), 20, lag=-1)"),
        ["FX0016"]
    );
    assert_eq!(codes("ts_backfill(close, 60, k=0)"), ["FX0016"]);
    assert_eq!(codes("winsorize(close, std=0)"), ["FX0016"]);
    assert_eq!(codes("ts_quantile(close, 20, driver=\"normal\")"), ["FX0016"]);
    ok("ts_quantile(close, 20, driver=\"cauchy\")");
}

#[test]
fn reports_serialise_to_json() {
    let report = check("rank(ts_mean(close, 37))", &NoCatalog, &CheckOptions::default());
    let json = serde_json::to_value(&report).expect("serialises");
    assert_eq!(json["diagnostics"][0]["code"], "FX0101");
    assert_eq!(json["diagnostics"][0]["severity"], "info");
}

mod properties {
    use super::*;
    use proptest::prelude::*;

    /// Small random expressions over a few fields and operators.
    fn expr() -> impl Strategy<Value = String> {
        let leaf = prop_oneof![
            Just("close".to_string()),
            Just("volume".to_string()),
            Just("returns".to_string()),
            (1u32..300).prop_map(|n| n.to_string()),
            (0u32..100).prop_map(|n| format!("0.{n:02}")),
        ];
        leaf.prop_recursive(5, 48, 4, |inner| {
            prop_oneof![
                (
                    inner.clone(),
                    inner.clone(),
                    prop::sample::select(vec!["+", "-", "*", "/", "<", ">=", "&&", "=="])
                )
                    .prop_map(|(a, b, op)| format!("({a} {op} {b})")),
                inner.clone().prop_map(|a| format!("-{a}")),
                inner.clone().prop_map(|a| format!("rank({a})")),
                (inner.clone(), 1u32..300).prop_map(|(a, n)| format!("ts_mean({a}, {n})")),
                (inner.clone(), inner.clone(), inner.clone())
                    .prop_map(|(a, b, c)| format!("({a} ? {b} : {c})")),
                (inner.clone(), 0u32..5)
                    .prop_map(|(a, n)| format!("ts_regression({a}, ts_step(1), 20, rettype={n})")),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(400))]

        #[test]
        fn format_is_idempotent_and_identity_preserving(src in expr()) {
            let once = format(&src).expect("generated source parses");
            prop_assert_eq!(&format(&once).expect("formatted source parses"), &once);
            prop_assert_eq!(canonical(&src).expect("canonical").hash, canonical(&once).expect("canonical").hash);
        }

        #[test]
        fn parser_never_panics_on_noise(src in "[a-z0-9_ ()+*/<>=!&|?:,;.\"'-]{0,80}") {
            let _ = check(&src, &NoCatalog, &CheckOptions::default());
        }
    }
}

#[test]
fn keywords_are_checked_even_before_the_operators_are_synced() {
    let codes = |src: &str| -> Vec<&'static str> {
        check(src, &NoCatalog, &CheckOptions::default())
            .diagnostics
            .iter()
            .filter(|d| d.severity == pw_fx::Severity::Error)
            .map(|d| d.code)
            .collect()
    };
    // What BRAIN documents stands in for the catalog.
    assert_eq!(codes("ts_rank(close, 20, 1)"), ["FX0012"]);
    assert_eq!(codes("ts_rank(close, 20, const=1)"), ["FX0008"]);
    assert_eq!(
        codes("normalize(close, usestd=true)"),
        ["FX0008"],
        "names are case-sensitive"
    );
    assert!(codes("normalize(close, useStd=true, limit=0.5)").is_empty());
    assert_eq!(codes("quantile(close, driver=\"normal\")"), ["FX0016"]);
    assert!(codes("quantile(close, driver=\"gaussian\", sigma=0.5)").is_empty());
    // An operator nothing describes cannot have its keywords checked, so they are not sent.
    assert_eq!(codes("my_new_operator(close, mode=2)"), ["FX0008"]);
    assert!(codes("my_new_operator(close, 2)").is_empty());
}

/// Definitions as an account's `/operators` lists them (curly quotes, `…`, several forms,
/// placeholder defaults), and what BRAIN said about parameters, decide the checks.
#[test]
fn learned_parameters_are_asked_for() {
    let mut c = pw_fx::MemoryCatalog::default();
    for def in [
        "vec_choose(x,nth=k)",
        "vec_avg(x)",
        "ts_backfill(x,lookback = d, k=1)",
        "ts_decay_exp_window(x, d, factor = f)",
        "kth_element(x, d, k, ignore=\u{201c}NaN\u{201d})",
        "quantile(x, driver = gaussian, sigma = 1.0)",
        "group_coalesce(original_group, group2, group3, \u{2026})",
        "bucket(rank(x), range=\u{201c}0, 1, 0.1\u{201d}, skipBoth=False, NaNGroup=False)\nor\nbucket(rank(x), buckets = \u{201c}2,5,6,7,10\u{201d}, skipBoth=False, NaNGroup=False)",
        "group_rank(x, group)",
        "rank(x, rate=2)",
    ] {
        c.add_operator_definition(def, &[Scope::Regular], None);
    }
    c.add_operator_definition("reduce_choose(input, nth, ignoreNan=true)", &[Scope::Combo], None);
    let codes = |c: &pw_fx::MemoryCatalog, src: &str| -> Vec<&'static str> {
        check(src, c, &CheckOptions::default())
            .diagnostics
            .iter()
            .filter(|d| d.severity == pw_fx::Severity::Error)
            .map(|d| d.code)
            .collect()
    };
    // A placeholder default (`nth = k`, `lookback = d`, `factor = f`) is required.
    assert_eq!(codes(&c, "vec_choose(close)"), ["FX0011"]);
    let help = check("vec_choose(close)", &c, &CheckOptions::default())
        .diagnostics
        .into_iter()
        .find(|d| d.code == "FX0011")
        .and_then(|d| d.help)
        .unwrap_or_default();
    assert!(help.contains("nth=…"), "{help}");
    assert!(codes(&c, "vec_choose(close, nth=1)").is_empty());
    assert_eq!(codes(&c, "ts_backfill(close)"), ["FX0011"]);
    assert!(codes(&c, "ts_backfill(close, 60)").is_empty());
    assert_eq!(codes(&c, "ts_decay_exp_window(close, 20)"), ["FX0011"]);
    assert!(codes(&c, "ts_decay_exp_window(close, 20, factor=0.5)").is_empty());
    // A word default is a value: optional, and by name.
    assert!(codes(&c, "quantile(close)").is_empty());
    assert_eq!(codes(&c, "quantile(close, gaussian)"), ["FX0012"]);
    // Curly quotes, `…` and several forms are read as BRAIN's pages write them.
    assert!(codes(&c, "kth_element(close, 20, 3, ignore=\"NaN\")").is_empty());
    assert!(codes(&c, "group_coalesce(industry, sector, market, subindustry)").is_empty());
    assert!(codes(&c, "group_rank(close, bucket(rank(cap), range=\"0,1,0.1\"))").is_empty());
    assert!(codes(&c, "group_rank(close, bucket(rank(cap), buckets=\"2,5,6\"))").is_empty());
    assert_eq!(
        pw_fx::complete_keywords("bucket(rank(cap), range=\"0,1,0.1\")", &c).unwrap(),
        "bucket(rank(cap, rate=2), range=\"0,1,0.1\", skipBoth=false, NaNGroup=false)",
        "the other form's parameters are not written out"
    );
    // A combo operator is a combo operator.
    assert!(codes(&c, "reduce_choose(close)").contains(&"FX0010"));
    // What BRAIN said about a parameter is asked for from then on.
    let mut learned = c.clone();
    let op = learned.operators.get_mut("kth_element").unwrap();
    op.signature.as_mut().unwrap().learn("k", true);
    assert_eq!(codes(&learned, "kth_element(close, 20, 5)"), ["FX0012"]);
    assert!(codes(&learned, "kth_element(close, 20, k=5)").is_empty());
    let op = learned.operators.get_mut("vec_avg").unwrap();
    op.signature.as_mut().unwrap().learn("weights", false);
    assert_eq!(codes(&learned, "vec_avg(close)"), ["FX0011"]);
}
