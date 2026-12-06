#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The MCP server over its stdio protocol: handshake, tool listing, read tools with the privacy mode
//! applied, a proposal that waits for approval, the session gate and the audit log.

use std::sync::Arc;

use pw_auto::{AiSettings, Engine, MissionPlan, RuleCrew};
use pw_brain::BrainClient;
use pw_governor::{Governor, GovernorConfig};
use pw_mcp::Server;
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
use serde_json::{Value, json};

async fn exchange(server: &Server, requests: &[Value]) -> Vec<Value> {
    let input: String = requests.iter().map(|r| format!("{r}\n")).collect();
    let mut out: Vec<u8> = Vec::new();
    server
        .serve(tokio::io::BufReader::new(input.as_bytes()), &mut out)
        .await
        .unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn call(id: i64, name: &str, args: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_reads_proposes_and_waits_for_approval() {
    let mock = MockBrain::start(MockConfig {
        email: "r@example.com".into(),
        password: "pw".into(),
        existing_alphas: 30,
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
    session.sign_in("r@example.com", "pw", true).await.unwrap();
    let store = Arc::new(Store::open(dir.path().join("pitwall.db")).unwrap());
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let field = |id: &str, ds: &str| {
        FieldRow::from_brain(&json!({"id": id, "dataset": {"id": ds}, "type": "MATRIX", "coverage": 0.9}))
            .unwrap()
    };
    store
        .upsert_fields(
            &usa,
            &[
                field("close", "pv1"),
                field("volume", "pv1"),
                field("returns", "pv1"),
            ],
        )
        .unwrap();
    store
        .upsert_datasets(
            &usa,
            &[DatasetRow::from_brain(&json!({"id": "pv1", "category": {"id": "pv"}})).unwrap()],
        )
        .unwrap();
    pw_sync::sync_alphas(&session, &store, pw_sync::AlphaSyncOptions::all(), &|_: &str| {})
        .await
        .unwrap();
    let engine = || {
        Engine::new(
            store.clone(),
            session.clone(),
            Governor::new(GovernorConfig::default()),
            Arc::new(RuleCrew),
        )
    };
    let server = Server::new(store.clone(), session.clone(), engine());

    let replies = exchange(
        &server,
        &[
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test-agent", "version": "1"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            call(3, "check_expression", json!({"expression": "rank(ts_delta(close, 5))"})),
            call(4, "list_alphas", json!({"limit": 3})),
            call(5, "propose_mission", json!({"intent": "USA price-volume single field alphas, 20 sims"})),
            call(6, "get_alpha", json!({"alphaId": "NOPE"})),
            json!({"jsonrpc": "2.0", "id": 7, "method": "resources/list"}),
            json!({"jsonrpc": "2.0", "id": 8, "method": "ping"}),
        ],
    )
    .await;
    assert_eq!(replies.len(), 8, "the notification gets no reply");
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "pitwall");
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert!(tools.len() >= 15);
    assert!(
        tools
            .iter()
            .all(|t| !t["name"].as_str().unwrap().contains("submit")),
        "no tool can submit"
    );
    assert_eq!(
        replies[2]["result"]["structuredContent"]["structure"],
        "singleField"
    );
    let alphas = &replies[3]["result"]["structuredContent"]["alphas"];
    assert_eq!(alphas.as_array().unwrap().len(), 3);
    assert!(
        alphas[0]["code"].as_str().unwrap().starts_with("<withheld"),
        "Cloud: metadata withholds code"
    );
    let mission = replies[4]["result"]["structuredContent"]["missionId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        store.mission(&mission).unwrap().status,
        pw_store::campaigns::RunStatus::Draft,
        "nothing starts by itself"
    );
    assert_eq!(replies[5]["result"]["isError"], true);
    assert_eq!(replies[6]["error"]["code"], -32601);
    assert_eq!(replies[7]["result"], json!({}));

    // The researcher starts the mission; the agent proposes an expression; nothing runs until approved.
    let e = engine();
    let mut plan = MissionPlan::from_value(&store.mission(&mission).unwrap().plan).unwrap();
    plan.campaigns.truncate(1);
    plan.campaigns[0].spec.categories = vec!["pv".into()];
    e.edit_mission_plan(&mission, &plan).unwrap();
    e.start_mission(&mission).unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0).id;
    let replies = exchange(
        &server,
        &[
            call(9, "propose_candidate", json!({"campaignId": campaign, "expression": "-rank(ts_delta(volume, 21))", "rationale": "Volume spikes revert."})),
            call(10, "propose_candidate", json!({"campaignId": campaign, "expression": "rank(close * volume * returns)", "rationale": "Three fields."})),
        ],
    )
    .await;
    let proposal = replies[0]["result"]["structuredContent"]["proposal"]
        .as_i64()
        .unwrap();
    assert_eq!(
        replies[1]["result"]["isError"], true,
        "three fields break the structure rules"
    );
    assert!(
        store
            .candidates(&campaign, &[], None)
            .unwrap()
            .iter()
            .all(|c| !c.arm.starts_with("external"))
    );
    let candidate = e.approve_proposal(proposal).unwrap();
    let c = store.candidate(&candidate).unwrap();
    assert!(c.arm.starts_with("external|") && c.origin == "ai");
    let trail = store.gate_trail(&candidate).unwrap();
    assert!(
        trail
            .iter()
            .any(|g| g.gate == "approval" && g.detail.contains("mcp:test-agent")),
        "{trail:?}"
    );
    assert!(e.approve_proposal(proposal).is_err(), "decided once");

    // The agent can search the researcher's records; a template's text stays withheld.
    store
        .create_hypothesis(&pw_store::ledger::HypothesisDraft {
            title: "Volume spikes revert".into(),
            ..Default::default()
        })
        .unwrap();
    pw_auto::archetypes::add_examples(&store).unwrap();
    let r = exchange(
        &server,
        &[
            call(20, "search_records", json!({"question": "volume spikes"})),
            call(21, "search_records", json!({"question": "rank"})),
        ],
    )
    .await;
    let hits = r[0]["result"]["structuredContent"]["hits"].as_array().unwrap();
    assert_eq!(hits[0]["kind"], "hypothesis", "{hits:?}");
    let templates: Vec<&Value> = r[1]["result"]["structuredContent"]["hits"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| h["kind"] == "template")
        .collect();
    assert!(!templates.is_empty());
    assert!(
        templates
            .iter()
            .all(|h| h["passage"].as_str().unwrap().starts_with("<withheld"))
    );

    // Cloud: full lets expressions out; signing out closes the gate.
    AiSettings {
        privacy: pw_ai::PrivacyMode::ProviderFull,
        ..AiSettings::default()
    }
    .save(&store)
    .unwrap();
    let full = Server::new(store.clone(), session.clone(), engine());
    let r = exchange(&full, &[call(11, "list_alphas", json!({"limit": 1}))]).await;
    assert!(
        r[0]["result"]["structuredContent"]["alphas"][0]["code"]
            .as_str()
            .unwrap()
            .contains("rank(")
    );
    session.sign_out(false).await.unwrap();
    let r = exchange(&full, &[call(12, "coverage", json!({}))]).await;
    assert_eq!(r[0]["result"]["isError"], true);
    assert!(
        r[0]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("signed out")
    );

    // Every call is in the transmission log, attributed to the agent.
    let log = store.ai_calls(100).unwrap();
    assert!(log.iter().filter(|c| c.call.provider == "mcp").count() >= 8);
    assert!(
        log.iter()
            .any(|c| c.call.model == "test-agent" && c.call.feature == "mcp.propose_mission")
    );
}
