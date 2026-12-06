#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A research run end to end against the mock BRAIN, with scripted agents and a local stand-in
//! for the web: the Scout's sources are read by Pitwall itself (an unreachable one is dropped, a
//! passage not on the page is not kept, BRAIN's site is never read), the Strategist's hypotheses
//! are pre-registered, the Engineer's drafts are moved to forms that suit their data and queued
//! within the budget, the Analyst waits for the simulations and sends the Engineer back once, and
//! the Scribe's report carries every source and result. Nothing is submitted.

use std::sync::{Arc, Mutex};

use pw_auto::agents::{self, Agents, Stage, StartRequest};
use pw_auto::prompts::CrewRole;
use pw_auto::spec::ScopeSpec;
use pw_auto::web::Web;
use pw_brain::BrainClient;
use pw_governor::{Governor, GovernorConfig};
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
use serde_json::{Value, json};

const EMAIL: &str = "researcher@example.com";
const PASSWORD: &str = "pw";

async fn rig() -> (MockBrain, tempfile::TempDir, Arc<SessionManager>, Arc<Store>) {
    let mock = MockBrain::start(MockConfig {
        email: EMAIL.into(),
        password: PASSWORD.into(),
        ..MockConfig::default()
    })
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let session = SessionManager::new(
        BrainClient::new(&mock.base_url()).unwrap(),
        Arc::new(MemoryStore::default()),
        dir.path().join("session"),
        SessionConfig::default(),
    );
    session.restore().await;
    session.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    let store = Arc::new(Store::open(dir.path().join("pitwall.db")).unwrap());
    pw_sync::catalog::sync_access(&session, &store, None)
        .await
        .unwrap();
    pw_sync::catalog::sync_operators(&session, &store, None, &mut 0)
        .await
        .unwrap();
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let field = |id: &str, ds: &str, description: &str| {
        FieldRow::from_brain(&json!({
            "id": id, "description": description, "dataset": {"id": ds}, "type": "MATRIX", "coverage": 0.95,
            "userCount": 1_000, "alphaCount": 10_000
        }))
        .unwrap()
    };
    store
        .upsert_fields(
            &usa,
            &[
                field("close", "pv1", "Daily close price"),
                field("volume", "pv1", "Daily volume"),
                field("returns", "pv1", "Daily returns"),
                field("shares_q", "pv1", "Shares outstanding, quarterly"),
                field("sales", "fnd6", "Sales (quarterly)"),
                field("assets", "fnd6", "Total assets"),
            ],
        )
        .unwrap();
    let dataset = |id: &str, cat: &str| {
        DatasetRow::from_brain(&json!({
            "id": id, "name": id, "category": {"id": cat}, "coverage": 0.95, "valueScore": 2.0,
            "userCount": 1_000, "alphaCount": 10_000, "fieldCount": 3
        }))
        .unwrap()
    };
    store
        .upsert_datasets(&usa, &[dataset("pv1", "pv"), dataset("fnd6", "fundamental")])
        .unwrap();
    (mock, dir, session, store)
}

const PAPER: &str = "<html><head><title>Short-Term Reversal and Liquidity</title></head><body>\
    <h1>Abstract</h1><p>We show that losers over the past week rebound the next week, because liquidity \
    providers are paid for absorbing order imbalances.</p></body></html>";

const ATOM: &str = "<feed><entry><id>http://arxiv.org/abs/2101.00001v1</id><published>2021-01-02T00:00:00Z</published>\
    <title>Weekly Reversal</title><summary>Weekly losers outperform.</summary>\
    <author><name>A. Author</name></author></entry></feed>";

/// The web as the agents see it: a paper, and both paper-search APIs.
async fn web_stand_in() -> String {
    use axum::routing::get;
    let app = axum::Router::new()
        .route("/paper", get(|| async { axum::response::Html(PAPER) }))
        .route("/arxiv", get(|| async { ATOM }))
        .route(
            "/s2",
            get(|| async {
                axum::Json(json!({"data": [{
                    "title": "Liquidity Provision and Reversals", "abstract": "Market makers earn the reversal.",
                    "url": "https://www.semanticscholar.org/paper/abc", "year": 2019,
                    "authors": [{"name": "C. Author"}]
                }]}))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// Agents that follow a script, calling their tools as a model would, and recording what they
/// were given.
struct Scripted {
    base: String,
    seen: Mutex<Vec<(CrewRole, Value)>>,
    tool_errors: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl pw_auto::Crew for Scripted {
    fn name(&self) -> String {
        "scripted".into()
    }
    async fn research(
        &self,
        role: CrewRole,
        _system: &str,
        tools: &[pw_ai::ToolSpec],
        _schema: Value,
        input: &Value,
        host: &dyn pw_ai::agent::ToolHost,
        _web: bool,
        _rounds: u32,
        _budget: u64,
    ) -> Result<Value, String> {
        self.seen.lock().unwrap().push((role, input.clone()));
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        let call = |name: &'static str, args: Value| async move {
            let r = host.call(name, &args).await;
            if let Err(e) = &r {
                self.tool_errors.lock().unwrap().push(format!("{name}: {e}"));
            }
            r
        };
        match role {
            CrewRole::Librarian => {
                assert_eq!(names, ["search_papers", "fetch_page", "browse_page"]);
                // A shortlist ranked by coverage, history and crowding, before anything is read.
                let shortlist = input["fields"].as_array().unwrap();
                assert!(
                    shortlist.iter().any(|f| f["id"] == "returns")
                        && shortlist
                            .iter()
                            .all(|f| f["coverage"].is_number() && f.get("researchers").is_some()),
                    "{input}"
                );
                let found = call("search_papers", json!({"query": "short-term reversal"})).await?;
                assert_eq!(found["papers"].as_array().unwrap().len(), 2, "{found}");
                let page = call("fetch_page", json!({"url": format!("{}/paper", self.base)})).await?;
                assert!(
                    page["text"]
                        .as_str()
                        .unwrap()
                        .contains("losers over the past week rebound")
                );
                assert!(
                    call(
                        "fetch_page",
                        json!({"url": "https://platform.worldquantbrain.com/alpha/1"})
                    )
                    .await
                    .is_err()
                );
                Ok(json!({
                    "topic": "short-term reversal",
                    "sources": [
                        {"url": format!("{}/paper", self.base), "title": "", "mechanism": "Liquidity providers are paid to absorb order imbalances.",
                         "quote": "losers over the past week rebound the next week"},
                        {"url": "https://www.semanticscholar.org/paper/abc", "title": "Liquidity Provision and Reversals",
                         "mechanism": "Market makers earn it.", "quote": "a sentence that is not in the abstract at all"},
                        {"url": "http://127.0.0.1:9/gone", "title": "Gone", "mechanism": "x", "quote": ""},
                    ],
                    "summary": "Weekly losers rebound; the reversal pays for liquidity.",
                    "fields": [
                        {"id": "returns", "why": "The weekly loss is the signal.", "source": format!("{}/paper", self.base)},
                        {"id": "close", "why": "Price changes show the same loss."},
                        {"id": "shares_q", "why": "Issuance shifts liquidity."},
                        {"id": "not_on_the_list", "why": "invented"},
                    ],
                    "rejected": [{"id": "volume", "why": "crowded"}],
                }))
            }
            CrewRole::Strategist => {
                let fields = call("search_fields", json!({"query": "returns"})).await?;
                assert_eq!(fields["fields"][0]["id"], "returns", "{fields}");
                assert!(
                    call("check_expression", json!({"expression": "rank(close)"}))
                        .await
                        .is_err(),
                    "not the Strategist's tool"
                );
                assert_eq!(
                    input["sources"].as_array().unwrap().len(),
                    2,
                    "the unreachable source was dropped"
                );
                let picked: Vec<&str> = input["fields"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f["id"].as_str().unwrap())
                    .collect();
                assert_eq!(
                    picked,
                    ["returns", "close", "shares_q"],
                    "only the shortlist's fields"
                );
                assert_eq!(input["rejected"][0]["id"], "volume");
                Ok(json!({"hypotheses": [{
                    "title": "Weekly losers rebound", "idea": "Buy last week's losers.", "mechanism": "Liquidity provision is paid.",
                    "counterparty": "Impatient sellers", "dataRationale": "Daily returns show it.",
                    "expectedSign": -1, "horizon": "fast", "killCriteria": "", "fields": ["returns", "close", "shares_q", "sales"],
                    "weakestPoint": "Costs eat a weekly reversal.",
                    "sources": [format!("{}/paper", self.base)],
                }, {
                    "title": "Sales growth", "idea": "x", "mechanism": "x", "counterparty": "x", "dataRationale": "x",
                    "expectedSign": 1, "horizon": "slow", "killCriteria": "", "fields": ["sales"], "sources": [],
                }]}))
            }
            CrewRole::Engineer => {
                let h = input["hypotheses"][0]["id"].as_str().unwrap().to_string();
                assert_eq!(
                    input["hypotheses"].as_array().unwrap().len(),
                    1,
                    "the one on no picked field was dropped"
                );
                assert_eq!(
                    input["hypotheses"][0]["fields"],
                    json!(["returns", "close", "shares_q"])
                );
                assert_eq!(input["fields"].as_array().unwrap().len(), 3);
                let checked = call(
                    "check_expression",
                    json!({"expression": "rank(ts_delta(sales, 5))"}),
                )
                .await?;
                assert_eq!(checked["compiles"], true, "{checked}");
                assert!(
                    checked["suggested"].as_str().is_some_and(|s| s.contains("63")),
                    "{checked}"
                );
                let round = input["round"].as_i64().unwrap();
                let drafts = if round == 1 {
                    assert!(input["feedback"].is_null());
                    vec![
                        json!({"hypothesisId": h, "expression": "-rank(ts_mean(returns, 5))", "rationale": "a week"}),
                        json!({"hypothesisId": h, "expression": "-rank(ts_delta(close, 5))", "rationale": "price change"}),
                        json!({"hypothesisId": h, "expression": "rank(ts_delta(shares_q, 5))", "rationale": "issuance"}),
                        json!({"hypothesisId": h, "expression": "rank(ts_delta(sales, 5))", "rationale": "not picked"}),
                        json!({"hypothesisId": "not-ours", "expression": "rank(volume)", "rationale": ""}),
                        json!({"hypothesisId": h, "expression": "rank(no_such_field)", "rationale": ""}),
                    ]
                } else {
                    assert_eq!(input["feedback"], "Try other windows.");
                    assert_eq!(input["tried"].as_array().unwrap().len(), 3);
                    vec![
                        json!({"hypothesisId": h, "expression": "-rank(ts_mean(returns, 5))", "rationale": "again"}),
                        json!({"hypothesisId": h, "expression": "-rank(ts_mean(returns, 10))", "rationale": "two weeks"}),
                        json!({"hypothesisId": h, "expression": "-rank(ts_mean(returns, 3))", "rationale": "three days"}),
                        json!({"hypothesisId": h, "expression": "-rank(ts_mean(returns, 21))", "rationale": "a month"}),
                    ]
                };
                Ok(json!({ "drafts": drafts }))
            }
            CrewRole::Analyst => {
                let results = input["results"].as_array().unwrap();
                assert!(
                    results
                        .iter()
                        .all(|r| r["state"] == "done" && r["sharpe"].is_number()),
                    "{results:?}"
                );
                let first = input["round"] == 1;
                Ok(json!({
                    "verdicts": results.iter().enumerate().map(|(i, r)| json!({
                        "trialId": r["trialId"], "verdict": if i == 0 { "promising" } else { "weak" }, "why": "in-sample only"
                    })).collect::<Vec<_>>(),
                    "hypotheses": [{"hypothesisId": input["hypotheses"][0]["id"], "status": "supported", "why": "it holds"}],
                    "feedback": "Try other windows.",
                    "continue": first,
                }))
            }
            CrewRole::Scribe => Ok(json!({"report": "## Summary\n\nWeekly reversal held up in-sample."})),
            other => panic!("{other:?} has no part in a research run"),
        }
    }
    async fn plan(&self, store: &Store, intent: &str) -> pw_store::Result<(pw_auto::MissionPlan, String)> {
        pw_auto::RuleCrew.plan(store, intent).await
    }
    async fn propose(
        &self,
        _thread: &str,
        _spec: &pw_auto::spec::CampaignSpec,
        _archetypes: &[pw_store::knowledge::Archetype],
        _fields: &[String],
        _n: usize,
    ) -> Vec<pw_auto::crew::Draft> {
        Vec::new()
    }
    async fn scrutinize(
        &self,
        spec: &pw_auto::spec::CampaignSpec,
        proposals: &[pw_auto::generator::Proposal],
    ) -> Vec<pw_auto::crew::Verdict> {
        pw_auto::RuleCrew.scrutinize(spec, proposals).await
    }
    async fn refine(
        &self,
        spec: &pw_auto::spec::CampaignSpec,
        candidate: &pw_store::campaigns::Candidate,
        alpha: &pw_brain::Alpha,
    ) -> Vec<pw_auto::crew::Refinement> {
        pw_auto::RuleCrew.refine(spec, candidate, alpha).await
    }
    async fn describe(
        &self,
        candidate: &pw_store::campaigns::Candidate,
        archetype: Option<&pw_store::knowledge::Archetype>,
    ) -> String {
        pw_auto::RuleCrew.describe(candidate, archetype).await
    }
    async fn lessons(&self, store: &Store, campaign_id: &str) -> Vec<pw_auto::crew::LessonDraft> {
        pw_auto::RuleCrew.lessons(store, campaign_id).await
    }
    async fn summarise(&self, store: &Store, mission_id: &str) -> String {
        pw_auto::RuleCrew.summarise(store, mission_id).await
    }
}

async fn drain(session: &SessionManager, store: &Store, governor: &Arc<Governor>) {
    for _ in 0..1000 {
        pw_auto::driver::step(session, store, governor).await.unwrap();
        let c = store.queue_counts().unwrap();
        if c.queued + c.sending + c.sent == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the queue did not drain");
}

fn usa() -> ScopeSpec {
    ScopeSpec {
        instrument_type: "EQUITY".into(),
        region: "USA".into(),
        delay: 1,
        universe: "TOP3000".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_research_run_goes_from_sources_to_a_report_within_its_budget() {
    let (_mock, _dir, session, store) = rig().await;
    let governor = Governor::new(GovernorConfig::default());
    let base = web_stand_in().await;
    let crew = Arc::new(Scripted {
        base: base.clone(),
        seen: Mutex::new(Vec::new()),
        tool_errors: Mutex::new(Vec::new()),
    });

    // Refused before anything starts.
    let bad = |budget: u32, region: &str| StartRequest {
        topic: "x".into(),
        scope: ScopeSpec {
            region: region.into(),
            ..usa()
        },
        budget_sims: budget,
        max_rounds: 2,
        category: String::new(),
        shortlist: 100,
    };
    assert!(agents::start(&store, &bad(0, "USA")).is_err(), "no budget");
    assert!(agents::start(&store, &bad(5, "")).is_err(), "no region");
    assert!(
        agents::start(&store, &bad(5, "MARS")).is_err(),
        "a region this account is not offered"
    );

    let id = agents::start(
        &store,
        &StartRequest {
            topic: String::new(),
            scope: usa(),
            budget_sims: 5,
            max_rounds: 2,
            category: String::new(),
            shortlist: 100,
        },
    )
    .unwrap();
    let agents = Agents::new(store.clone(), crew.clone(), Web::for_tests(&base)).polling_every(0);
    for _ in 0..300 {
        let ran = agents.work_one("test", &Stage::ALL).await.unwrap();
        drain(&session, &store, &governor).await;
        let run = store.research_run(&id).unwrap();
        assert_ne!(
            run.status,
            "failed",
            "{:?}: {:?}",
            run.note,
            store.research_steps(&id, 50).unwrap()
        );
        if run.status == "done" {
            break;
        }
        if !ran {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
    let run = store.research_run(&id).unwrap();
    assert_eq!(
        (run.status.as_str(), run.stage.as_str()),
        ("done", "done"),
        "{:?}",
        run.note
    );
    assert_eq!(run.topic, "short-term reversal", "the Scout chose the topic");
    assert_eq!(run.round, 1, "the Analyst sent the Engineer back once");
    assert_eq!(
        run.sims_used,
        5,
        "never more than the budget: {:?}",
        store.research_steps(&id, 80).unwrap()
    );

    // Sources: read by Pitwall; the unreachable one dropped, an unfound passage not kept.
    let sources = store.research_sources(&id).unwrap();
    assert_eq!(sources.len(), 2, "{sources:?}");
    assert_eq!(
        sources[0].title.as_deref(),
        Some("Short-Term Reversal and Liquidity"),
        "the page's own title"
    );
    assert_eq!(
        sources[0].quote.as_deref(),
        Some("losers over the past week rebound the next week")
    );
    assert_eq!(sources[1].quote, None, "{sources:?}");
    assert!(
        crew.tool_errors
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.contains("BRAIN's own site")),
        "{:?}",
        crew.tool_errors.lock().unwrap()
    );

    // The hypothesis was pre-registered before any simulation, and every trial is filed under it.
    let hyps = store.research_links(&id, "hypothesis").unwrap();
    assert_eq!(hyps.len(), 1);
    let h = store.hypothesis(&hyps[0]).unwrap();
    assert!(h.sealed_at.is_some());
    assert_eq!(h.draft.expected_sign, Some(-1));
    assert!(
        !h.draft.kill_criteria.is_empty(),
        "kill criteria filled in when the Strategist left them out"
    );
    let trials = store.research_trials(&id).unwrap();
    assert_eq!(trials.len(), 5, "{trials:#?}");
    assert!(
        trials
            .iter()
            .all(|t| t.hypothesis_id.as_deref() == Some(h.id.as_str()) && t.state == "done")
    );
    for t in &trials {
        assert!(h.sealed_at.unwrap() <= t.created_at);
    }
    let exprs: Vec<&str> = trials.iter().map(|t| t.expression.as_str()).collect();
    assert!(
        exprs.iter().any(|e| e.contains("ts_delta(shares_q, 63)")),
        "a quarterly field's change over a quarter: {exprs:?}"
    );
    assert!(
        !exprs
            .iter()
            .any(|e| e.contains("volume") || e.contains("no_such_field") || e.contains("sales")),
        "only the Scout's fields: {exprs:?}"
    );
    let h_text = store
        .hypothesis(&store.research_links(&id, "hypothesis").unwrap()[0])
        .unwrap();
    assert!(h_text.draft.data_rationale.contains("Weakest point: Costs eat"));

    // The report: the Scribe's text, then every source and result. Nothing submitted.
    let report = run.report_md.unwrap();
    assert!(
        report.starts_with("# short-term reversal\n\n## Summary"),
        "{report}"
    );
    for want in [
        "## Sources",
        "Short-Term Reversal and Liquidity",
        "## Simulations (5 of 5 budgeted)",
        "promising",
        "Nothing was submitted",
    ] {
        assert!(report.contains(want), "{want}: {report}");
    }
    assert_eq!(
        report.matches("\n| Weekly losers rebound |").count(),
        5,
        "{report}"
    );
    let roles: Vec<CrewRole> = crew.seen.lock().unwrap().iter().map(|(r, _)| *r).collect();
    assert_eq!(
        roles,
        [
            CrewRole::Librarian,
            CrewRole::Strategist,
            CrewRole::Engineer,
            CrewRole::Analyst,
            CrewRole::Engineer,
            CrewRole::Analyst,
            CrewRole::Scribe
        ]
    );
    let steps = store.research_steps(&id, 200).unwrap();
    assert!(
        steps
            .iter()
            .any(|s| s.role == "engineer" && s.message.contains("ts_delta(shares_q, 63)")),
        "the repair is logged"
    );
    for want in [
        "Dropped rank(ts_delta(sales, 5)): reads sales, which the Scout did not pick",
        "Dropped “Sales growth”: it rests on no field the Scout picked",
        "Left out not_on_the_list: not on the shortlist",
        "kept 3: returns, close, shares_q; rejected 1",
    ] {
        assert!(
            steps.iter().any(|s| s.message.contains(want)),
            "{want}: {steps:#?}"
        );
    }
    assert!(steps.iter().any(|s| {
        s.message
            .starts_with("Dropped rank(volume): not for one of the run's open hypotheses")
    }));
    assert!(
        steps
            .iter()
            .any(|s| s.message.starts_with("Not queued rank(no_such_field)")
                || s.message.starts_with("Dropped rank(no_such_field)"))
    );

    // A stopped run takes no more steps.
    let other = agents::start(
        &store,
        &StartRequest {
            topic: "momentum".into(),
            scope: usa(),
            budget_sims: 3,
            max_rounds: 1,
            category: "pv".into(),
            shortlist: 100,
        },
    )
    .unwrap();
    agents::stop(&store, &other).unwrap();
    assert!(
        !agents.work_one("test", &Stage::ALL).await.unwrap(),
        "its Scout's step was cancelled"
    );
    assert_eq!(store.research_run(&other).unwrap().status, "stopped");
}
