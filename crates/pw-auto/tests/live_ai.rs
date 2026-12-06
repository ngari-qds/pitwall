#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Live timings against a real AI provider: how long connecting takes (listing its models), which
//! models Pitwall picks, and how long each kind of request a button makes takes. Ignored by
//! default; the key comes from the environment and is never stored:
//!
//! ```sh
//! PITWALL_LIVE_KEY=… PITWALL_LIVE_PRESET=nvidia \
//!   cargo test -p pw-auto --test live_ai -- --ignored --nocapture
//! ```
//!
//! `PITWALL_LIVE_DEEP` and `PITWALL_LIVE_FAST` choose the models instead of Pitwall.

use std::sync::Arc;
use std::time::Instant;

use pw_ai::{PrivacyMode, ProviderConfig};
use pw_auto::ai::{AiCrew, AiSettings, providers_from};
use pw_auto::crew::Crew;
use pw_store::Store;
use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
use serde_json::json;

fn store() -> (tempfile::TempDir, Arc<Store>) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(dir.path().join("pitwall.db")).unwrap());
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let field = |id: &str, ds: &str, d: &str| {
        FieldRow::from_brain(
            &json!({"id": id, "description": d, "dataset": {"id": ds}, "type": "MATRIX", "coverage": 0.9}),
        )
        .unwrap()
    };
    store
        .upsert_fields(
            &usa,
            &[
                field("close", "pv1", "Daily close price"),
                field("volume", "pv1", "Daily volume"),
                field("assets", "fnd6", "Total assets"),
                field("operating_income", "fnd6", "Operating income"),
            ],
        )
        .unwrap();
    let ds = |id: &str, cat: &str| {
        DatasetRow::from_brain(&json!({"id": id, "name": id, "category": {"id": cat}})).unwrap()
    };
    store
        .upsert_datasets(&usa, &[ds("pv1", "pv"), ds("fnd6", "fundamental")])
        .unwrap();
    (dir, store)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "calls a real AI provider; needs PITWALL_LIVE_KEY"]
async fn ai_request_timings() {
    let Ok(key) = std::env::var("PITWALL_LIVE_KEY") else {
        eprintln!("PITWALL_LIVE_KEY is not set");
        return;
    };
    let preset = std::env::var("PITWALL_LIVE_PRESET").unwrap_or_else(|_| "nvidia".into());
    let (_d, store) = store();
    let settings = AiSettings {
        provider: "live".into(),
        privacy: PrivacyMode::ProviderFull,
        providers: vec![ProviderConfig {
            id: "live".into(),
            preset,
            deep_model: std::env::var("PITWALL_LIVE_DEEP").ok(),
            fast_model: std::env::var("PITWALL_LIVE_FAST").ok(),
            ..ProviderConfig::default()
        }],
        ..AiSettings::default()
    };
    let keys = move |id: &str| (id == "live").then(|| key.clone());
    let t = Instant::now();
    let (providers, skipped) = providers_from(&settings, &keys);
    assert!(providers.iter().any(|(id, _)| id == "live"), "{skipped:?}");
    let crew = AiCrew::connect_many(providers, store.clone(), settings)
        .await
        .unwrap();
    println!(
        "connect (lists the models): {:.1} s → {}",
        t.elapsed().as_secs_f64(),
        crew.name()
    );
    for role in pw_auto::prompts::CrewRole::ALL {
        let (seat, model) = crew.route(role);
        println!("  {:<11} {}:{}", role.as_str(), seat.id, model.id);
    }

    let time = |what: &str, t: Instant, outcome: String| {
        println!(
            "{what:<34} {:>6.1} s  {}",
            t.elapsed().as_secs_f64(),
            outcome.chars().take(110).collect::<String>().replace('\n', " ")
        );
    };
    let t = Instant::now();
    let a = crew
        .answer(&json!({"question": "Which of my datasets should I try next?", "sources": [{"id": "s1", "text": "fnd6 had 12 tries with a 25% hit rate; pv1 had 40 tries with 5%."}]}))
        .await;
    time(
        "Ask Pitwall (Team Principal)",
        t,
        format!("{:?}", a.map(|x| x.len())),
    );

    let t = Instant::now();
    let e = crew
        .explain(&json!({"expression": "rank(ts_delta(close, 5))", "sharpe": 0.8, "fitness": 0.5, "turnover": 0.62, "checks": [{"name": "LOW_FITNESS", "result": "FAIL"}, {"name": "HIGH_TURNOVER", "result": "PASS"}]}))
        .await;
    time(
        "Explain an alpha (Analyst)",
        t,
        format!("{:?}", e.map(|x| x.diagnosis)),
    );

    let spec = pw_auto::CampaignSpec::default();
    let fields: Vec<String> = ["close", "volume", "assets", "operating_income"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let t = Instant::now();
    let w = crew
        .write(
            "alpha",
            &spec,
            "value stocks whose operating income grows faster than assets",
            &fields,
            3,
        )
        .await;
    time(
        "Write with AI, 3 drafts (Engineer)",
        t,
        format!("{:?}", w.map(|d| d.len())),
    );

    let calls = store.ai_calls(50).unwrap();
    println!("{} provider call(s):", calls.len());
    for c in calls.iter().rev() {
        println!(
            "  {:<18} {:<40} in {:>6} out {:>5} ok {}  {}",
            c.call.feature,
            c.call.model,
            c.call.input_tokens,
            c.call.output_tokens,
            c.call.ok,
            c.call
                .response_preview
                .clone()
                .unwrap_or_default()
                .chars()
                .take(60)
                .collect::<String>()
                .replace('\n', " ")
        );
    }
}
