#![allow(clippy::unwrap_used)] // test fixture plumbing
//! Cross-checks pw-quant against an independent numpy/scipy implementation
//! (`tools/reference/quant_reference.py`, which generated `fixtures/reference.json`).

use pw_quant::correlation::{correlation_matrix, effective_trials};
use pw_quant::{Moments, compare_sharpes, cscv, deflated_sharpe};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/reference.json")).expect("valid fixture")
}

fn trials(v: &Value) -> Vec<Vec<f64>> {
    v["trials"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            t.as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap())
                .collect()
        })
        .collect()
}

fn close(actual: f64, expected: &Value, tol: f64, what: &str) {
    let e = expected.as_f64().unwrap_or_else(|| panic!("{what} missing"));
    assert!(
        (actual - e).abs() <= tol * e.abs().max(1.0),
        "{what}: {actual} vs {e}"
    );
}

#[test]
fn moments_match() {
    let v = fixture();
    let t = trials(&v);
    let m = Moments::of(&t[v["selected"].as_u64().unwrap() as usize]).unwrap();
    close(m.mean, &v["moments"]["mean"], 1e-10, "mean");
    close(m.std, &v["moments"]["std"], 1e-10, "std");
    close(m.skew, &v["moments"]["skew"], 1e-9, "skew");
    close(m.kurtosis, &v["moments"]["kurtosis"], 1e-9, "kurtosis");
}

#[test]
fn effective_trials_and_deflated_sharpe_match() {
    let v = fixture();
    let t = trials(&v);
    let refs: Vec<&[f64]> = t.iter().map(Vec::as_slice).collect();
    let n_eff = effective_trials(&correlation_matrix(&refs), refs.len());
    close(n_eff, &v["effective_trials"], 1e-10, "effective trials");

    let sharpes: Vec<f64> = t.iter().map(|x| Moments::of(x).unwrap().sharpe()).collect();
    let selected = Moments::of(&t[v["selected"].as_u64().unwrap() as usize]).unwrap();
    let d = deflated_sharpe(&selected, &sharpes, n_eff);
    close(d.sharpe, &v["deflated"]["sharpe"], 1e-10, "sharpe");
    close(d.benchmark, &v["deflated"]["benchmark"], 1e-10, "benchmark");
    close(d.dsr, &v["deflated"]["dsr"], 1e-9, "dsr");
    close(d.psr_zero, &v["deflated"]["psr_zero"], 1e-9, "psr vs zero");
    assert!(d.dsr < d.psr_zero, "deflation must lower the probability");
}

#[test]
fn paired_sharpe_test_matches() {
    let v = fixture();
    let t = trials(&v);
    let r = compare_sharpes(&t[0], &t[7]).unwrap();
    let e = &v["memmel_0_7"];
    close(r.difference, &e["difference"], 1e-10, "difference");
    close(r.z, &e["z"], 1e-9, "z");
    close(r.p_value, &e["p_value"], 1e-9, "p-value");
    close(r.correlation, &e["correlation"], 1e-10, "correlation");
}

#[test]
fn pbo_matches_full_cscv() {
    let v = fixture();
    let t = trials(&v);
    let refs: Vec<&[f64]> = t.iter().map(Vec::as_slice).collect();
    for (blocks, key) in [(8, "pbo_8_blocks"), (16, "pbo_16_blocks")] {
        let r = cscv(&refs, blocks).unwrap();
        let e = &v[key];
        assert_eq!(r.splits as u64, e["splits"].as_u64().unwrap(), "{key} splits");
        close(r.pbo, &e["pbo"], 1e-12, &format!("{key} pbo"));
        close(r.mean_logit, &e["mean_logit"], 1e-9, &format!("{key} mean logit"));
        close(
            r.degradation_slope,
            &e["degradation_slope"],
            1e-8,
            &format!("{key} slope"),
        );
        close(
            r.probability_of_loss,
            &e["probability_of_loss"],
            1e-12,
            &format!("{key} loss"),
        );
    }
}

/// The defect found in ACE Studio 2.4.9: annualised Sharpe tested against daily observations with
/// "trials" set to the number of days. Pitwall's API takes daily Sharpe and real trial counts; this test
/// pins the difference so the mistake cannot creep back in.
#[test]
fn annualised_sharpe_against_daily_sample_is_wrong() {
    use pw_quant::integrity::probabilistic_sharpe;
    let n = 2520;
    let wrong = probabilistic_sharpe(0.3, 0.0, n, 0.0, 3.0); // annualised 0.3 misused as daily
    let right = probabilistic_sharpe(pw_quant::daily_from_annual(0.3), 0.0, n, 0.0, 3.0);
    assert!(wrong > 0.999_999);
    assert!((right - 0.8285).abs() < 1e-3, "{right}");
}
