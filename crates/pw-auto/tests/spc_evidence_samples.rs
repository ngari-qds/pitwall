use std::collections::BTreeSet;

use pw_auto::spc_prompts::{Position, check_output, segments_of};
use serde::Deserialize;

#[derive(Deserialize)]
struct EvidenceRun {
    model: String,
    output: String,
}

#[test]
fn chatgpt_and_claude_browser_samples_pass_current_spc_validation() {
    // Both ChatGPT and Claude Sonnet 5.6 returned these exact positions for the new three-region fixture.
    let sample = r#"[
      {"company_name":"Microsoft Corporation","ticker":"MSFT","isin":"US5949181045","mic":"XNAS","confidence_score":0.40,"investment_horizon":20,"return_prediction":0.05},
      {"company_name":"Novartis AG","ticker":"NOVN","isin":"CH0012005267","mic":"XSWX","confidence_score":0.405,"investment_horizon":31,"return_prediction":0.022},
      {"company_name":"Mitsubishi UFJ Financial Group, Inc.","ticker":"8306","isin":"JP3902900004","mic":"XTKS","confidence_score":0.393,"investment_horizon":20,"return_prediction":0.05}
    ]"#;
    let checked = check_output(sample);
    assert!(checked.problems.is_empty(), "{:?}", checked.problems);
    let mut instruments = checked.instruments();
    assert_eq!(instruments.len(), 3);
    for (instrument, sector) in instruments.iter_mut().zip(["Information Technology", "Health Care", "Financials"]) {
        instrument.sector = Some(sector.into());
    }
    assert_eq!(segments_of(&instruments.iter().collect::<Vec<_>>()).len(), 6);
}

#[test]
fn new_evidence_samples_pass_current_validation_and_cover_six_segments() {
    let cases: Vec<EvidenceRun> =
        serde_json::from_str(include_str!("../../../docs/SPC-EVIDENCE-SAMPLES.json")).unwrap();
    let expected = [
        vec![
            ("US5949181045", "MSFT", "XNAS", "Information Technology", 0.400, 20, 0.050),
            ("US67066G1040", "NVDA", "XNAS", "Information Technology", 0.350, 20, 0.040),
        ],
        vec![("CH0012005267", "NOVN", "XSWX", "Health Care", 0.405, 31, 0.022)],
        vec![("JP3902900004", "8306", "XTKS", "Financials", 0.393, 20, 0.050)],
    ];
    assert_eq!(cases.len(), expected.len());
    let mut coverage = BTreeSet::new();
    for (case, verified) in cases.iter().zip(expected) {
        assert_eq!(case.model, "phi3.5:3.8b");
        let raw: Vec<Position> = serde_json::from_str(&case.output).expect("exact bare JSON array");
        let checked = check_output(&case.output);
        assert!(checked.problems.is_empty(), "{:?}", checked.problems);
        assert_eq!(raw.len(), verified.len());
        let mut instruments = checked.instruments();
        for (instrument, (isin, ticker, mic, sector, confidence, horizon, ret)) in
            instruments.iter_mut().zip(verified)
        {
            assert_eq!((instrument.isin.as_str(), instrument.ticker.as_str(), instrument.mic.as_str()), (isin, ticker, mic));
            assert_eq!((instrument.confidence, instrument.horizon, instrument.ret), (confidence, horizon, ret));
            instrument.sector = Some(sector.into());
        }
        coverage.extend(segments_of(&instruments.iter().collect::<Vec<_>>()));
    }
    assert_eq!(
        coverage,
        ["Americas", "EMEA", "APAC", "Information Technology", "Health Care", "Financials"]
            .map(str::to_owned)
            .into(),
    );
}

#[tokio::test]
#[ignore = "uses public internet access"]
async fn fetches_the_issuer_listing_without_an_ai_provider() {
    let web = pw_auto::web::Web::new();
    let page = web.fetch("https://www.novartis.com/investors/share-data-and-analysis/share-overview").await.unwrap();
    assert_eq!(page.via, "fetch");
    assert!(page.text.contains("CH0012005267"));
    assert!(page.text.to_ascii_uppercase().contains("SIX SWISS EXCHANGE"));
}
