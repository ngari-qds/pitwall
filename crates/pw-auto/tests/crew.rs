#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The AI crew with a scripted provider: valid answers are used, invalid ones fall back to the
//! rules with a recorded reason, the privacy mode keeps expressions local, and every call is logged.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use pw_ai::{AiError, ChatRequest, ChatResponse, ModelInfo, Part, PrivacyMode, Provider, Stop, Usage};
use pw_auto::{AiCrew, AiSettings, CampaignSpec, Crew};
use pw_brain::Alpha;
use pw_store::Store;
use pw_store::campaigns::{Candidate, Stage};
use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
use serde_json::{Value, json};

#[derive(Default)]
struct Scripted {
    answers: Mutex<HashMap<String, Value>>,
    calls: Mutex<Vec<String>>,
    requests: Mutex<Vec<ChatRequest>>,
    search_enabled: bool,
}

impl Scripted {
    fn answer(&self, role: &str, v: Value) {
        self.answers.lock().unwrap().insert(role.into(), v);
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl Provider for Scripted {
    fn name(&self) -> &str {
        "scripted"
    }
    fn is_local(&self) -> bool {
        false
    }
    fn web_search(&self, _: &ModelInfo) -> bool {
        self.search_enabled
    }
    async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        Ok(vec![ModelInfo {
            id: "test-model".into(),
            display_name: "Test".into(),
            created_at: Some("2026-01-01T00:00:00Z".into()),
            max_input_tokens: None,
            max_tokens: None,
            capabilities: json!({"structured_outputs": {"supported": true}}),
        }])
    }
    async fn chat(&self, r: &ChatRequest, _: &ModelInfo) -> Result<ChatResponse, AiError> {
        self.requests.lock().unwrap().push(r.clone());
        let role = r
            .system
            .split("ROLE: ")
            .nth(1)
            .and_then(|s| s.split('.').next())
            .unwrap_or_else(|| {
                if r.system.starts_with(pw_auto::prompts::SPC_WRITER) {
                    "Engineer, writing a prompt for the SPC competition"
                } else {
                    "unknown scripted role"
                }
            })
            .to_string();
        self.calls.lock().unwrap().push(role.clone());
        let answer = self
            .answers
            .lock()
            .unwrap()
            .get(&role)
            .cloned()
            .ok_or_else(|| AiError::Unavailable(format!("no script for {role}")))?;
        if answer.get("__rateLimited").is_some() {
            return Err(AiError::RateLimited { retry_after: None });
        }
        Ok(ChatResponse {
            parts: vec![Part::text(answer.to_string())],
            raw: None,
            stop: Stop::EndTurn,
            usage: Usage {
                input_tokens: 100,
                output_tokens: 50,
                web_searches: u64::from(self.search_enabled && r.web_search.is_some()),
                ..Usage::default()
            },
            model: "test-model".into(),
        })
    }
}

#[tokio::test]
async fn spc_replay_uses_the_same_model_and_prompt_with_a_smaller_search_and_output_budget() {
    let (_dir, store) = store();
    let provider = Arc::new(Scripted { search_enabled: true, ..Scripted::default() });
    provider.answer("the model the SPC competition runs a consultant's prompt on", json!({"positions": [
        {"company_name":"SAP SE","ticker":"SAP","isin":"DE0007164600","mic":"XETR","confidence_score":0.5,"investment_horizon":30,"return_prediction":0.04}
    ]}));
    let crew = AiCrew::connect(provider.clone(), store, AiSettings::default()).await.unwrap();
    let prompt = "Find dated evidence of earnings revisions.";
    let models = crew.spc_models();
    let choice = models.iter().find(|choice| choice.model == "test-model").unwrap();
    let selected = Some((choice.provider.as_str(), choice.model.as_str()));
    let first = crew.spc_run_on(prompt, true, selected, false).await.unwrap();
    let second = crew.spc_run_on(prompt, true, selected, true).await.unwrap();
    assert_eq!((first.model, first.text, first.searches), (second.model, second.text, second.searches));
    let requests = provider.requests.lock().unwrap();
    let [first, replay] = requests.as_slice() else { panic!("Expected two requests") };
    assert_eq!(first.model, replay.model);
    assert_eq!(first.web_search.unwrap().max_uses, 16);
    assert_eq!(replay.web_search.unwrap().max_uses, 6);
    assert!(replay.max_tokens < first.max_tokens);
    assert_eq!(replay.effort, Some(pw_ai::Effort::Low));
    assert!(!replay.thinking);
    assert!(replay.system.contains(pw_auto::prompts::SPC_REPLAY_LIMITS));
    let user = |r: &ChatRequest| match &r.turns[0].parts[0] {
        Part::Text { text } => serde_json::from_str::<Value>(text).unwrap(),
        _ => panic!("Expected a text prompt"),
    };
    assert_eq!(user(first)["prompt"], user(replay)["prompt"]);
}

fn store() -> (tempfile::TempDir, Arc<Store>) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(dir.path().join("pitwall.db")).unwrap());
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let field = |id: &str, ds: &str| {
        FieldRow::from_brain(&json!({"id": id, "description": format!("{id} for the test"), "dataset": {"id": ds}, "type": "MATRIX", "coverage": 0.9})).unwrap()
    };
    store
        .upsert_fields(
            &usa,
            &[
                field("close", "pv1"),
                field("assets", "fnd6"),
                field("operating_income", "fnd6"),
                field("est_eps", "analyst4"),
            ],
        )
        .unwrap();
    let ds = |id: &str, cat: &str| {
        DatasetRow::from_brain(&json!({"id": id, "name": id, "category": {"id": cat}})).unwrap()
    };
    store
        .upsert_datasets(
            &usa,
            &[
                ds("pv1", "pv"),
                ds("fnd6", "fundamental"),
                ds("analyst4", "analyst"),
            ],
        )
        .unwrap();
    pw_auto::archetypes::add_examples(&store).unwrap();
    (dir, store)
}

async fn crew(store: &Arc<Store>, privacy: PrivacyMode) -> (Arc<Scripted>, AiCrew) {
    let provider = Arc::new(Scripted::default());
    let settings = AiSettings {
        privacy,
        ..AiSettings::default()
    };
    let crew = AiCrew::connect(provider.clone(), store.clone(), settings)
        .await
        .unwrap();
    (provider, crew)
}

fn candidate(expression: &str, fields: &[&str]) -> Candidate {
    Candidate {
        id: "c1".into(),
        campaign_id: "k".into(),
        spec_version: 1,
        wave: 1,
        arm: "sd-ratio|fundamental".into(),
        archetype_id: Some("sd-ratio".into()),
        archetype_version: Some(1),
        expression: expression.into(),
        canonical_hash: None,
        family_hash: None,
        structure: Some("singleDataset".into()),
        fields: fields.iter().map(|f| f.to_string()).collect(),
        settings: json!({}),
        request_hash: "r".into(),
        rationale: "Profitability scaled by size.".into(),
        origin: "generator".into(),
        parent_id: None,
        stage: Stage::Local,
        reject_gate: None,
        trial_id: None,
        alpha_id: Some("A1".into()),
        metrics: Value::Null,
        score: None,
        description: None,
        created_at: 0,
        updated_at: 0,
    }
}

fn alpha() -> Alpha {
    serde_json::from_value(
        json!({"id": "A1", "is": {"sharpe": 1.6, "fitness": 1.2, "turnover": 0.5, "checks": []}}),
    )
    .unwrap()
}

#[tokio::test]
async fn a_valid_strategist_plan_is_used_and_an_invalid_one_falls_back() {
    let (_d, store) = store();
    let (provider, crew) = crew(&store, PrivacyMode::ProviderMetadata).await;
    provider.answer(
        "Strategist",
        json!({
            "title": "EUR-free fundamentals", "summary": "One fundamental campaign.", "rationale": ["Under-covered."], "warnings": [],
            "campaigns": [{
                "name": "USA fundamentals", "objective": "Distinct fundamental alphas", "why": "0 submitted in this pyramid",
                "region": "usa", "delay": 1, "universe": "top3000", "categories": ["fundamental", "made-up"],
                "singleField": 0.5, "singleDataset": 0.5, "crossDataset": 0.0, "archetypes": ["sd-ratio", "nonexistent"],
                "sims": 90, "neutralization": "subindustry", "decay": 3, "maxTurnover": 0.4,
                "dataStrategy": "valueScore", "templates": 0.5, "grammar": 0.3, "mutation": 0.2
            }]
        }),
    );
    let (plan, planner) = crew.plan(&store, "USA fundamentals").await.unwrap();
    assert!(planner.contains("Strategist"), "{planner}");
    assert_eq!(plan.campaigns.len(), 1);
    let spec = &plan.campaigns[0].spec;
    assert_eq!(
        spec.categories,
        vec!["fundamental".to_string()],
        "unknown categories are dropped"
    );
    assert_eq!(
        spec.archetypes,
        vec!["sd-ratio".to_string()],
        "unknown archetypes are dropped"
    );
    assert_eq!(
        (
            spec.settings.neutralization.as_str(),
            spec.settings.decay,
            spec.budget.sims
        ),
        ("SUBINDUSTRY", 3, 90)
    );
    assert_eq!(spec.structures.len(), 2);
    assert_eq!(spec.generator.data, pw_auto::spec::DataStrategy::ValueScore);
    assert_eq!(spec.generator.sources.grammar, 0.3);
    let decisions = crew.take_decisions();
    assert_eq!(decisions[0]["role"], "strategist");
    assert_eq!(decisions[0]["promptVersion"], pw_auto::prompts::PROMPT_VERSION);

    // A plan for a scope that was never synced is not usable: the recommender's plan stands.
    provider.answer(
        "Strategist",
        json!({"title": "x", "summary": "x", "rationale": [], "warnings": [], "campaigns": [{
            "name": "Mars", "objective": "", "why": "", "region": "MARS", "delay": 1, "universe": "TOP1",
            "categories": [], "singleField": 1.0, "singleDataset": 0.0, "crossDataset": 0.0, "archetypes": [],
            "sims": 50, "neutralization": "MARKET", "decay": 0, "maxTurnover": 0.5,
            "dataStrategy": "balanced", "templates": 1.0, "grammar": 0.0, "mutation": 0.0}]}),
    );
    let (plan, planner) = crew.plan(&store, "").await.unwrap();
    assert_eq!(planner, "recommender");
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.contains("Strategist could not plan")),
        "{:?}",
        plan.warnings
    );
    assert!(crew.answered_by().starts_with("rules"));

    // Every call is in the transmission log.
    assert_eq!(store.ai_tokens_since(0).unwrap(), 300);
}

#[tokio::test]
async fn a_rate_limited_crew_rests_and_the_rules_answer_meanwhile() {
    let (_d, store) = store();
    let (provider, crew) = crew(&store, PrivacyMode::ProviderMetadata).await;
    provider.answer("Strategist", json!({"__rateLimited": true}));
    let (_, planner) = crew.plan(&store, "").await.unwrap();
    assert_eq!(planner, "recommender", "the rules stand in");
    let sent = provider.calls().len();
    assert!(sent > 0);
    // The provider would answer now, but the crew rests: nothing is sent, the rules answer.
    provider.answer(
        "Strategist",
        json!({"title": "x", "summary": "x", "rationale": [], "warnings": [], "campaigns": []}),
    );
    let (plan, planner) = crew.plan(&store, "").await.unwrap();
    assert_eq!(planner, "recommender");
    assert_eq!(provider.calls().len(), sent, "nothing sent while the crew rests");
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.contains("rules answer for the next")),
        "{:?}",
        plan.warnings
    );
}

#[tokio::test]
async fn the_privacy_mode_keeps_expressions_local() {
    let (_d, store) = store();
    let (provider, crew) = crew(&store, PrivacyMode::ProviderMetadata).await;
    let spec = CampaignSpec {
        use_ai: true,
        ..CampaignSpec::default()
    };
    let c = candidate("rank(operating_income / assets)", &["operating_income", "assets"]);
    let refinements = crew.refine(&spec, &c, &alpha()).await;
    assert!(!refinements.is_empty(), "the rules still refine");
    assert!(provider.calls().is_empty(), "nothing was sent");
    assert!(
        crew.answered_by().contains("privacy mode"),
        "{}",
        crew.answered_by()
    );
}

#[tokio::test]
async fn analyst_refinements_stay_on_the_menu() {
    let (_d, store) = store();
    let (provider, crew) = crew(&store, PrivacyMode::ProviderFull).await;
    provider.answer(
        "Analyst",
        json!({"diagnosis": "Turnover of 0.5 is high.", "refinements": [
            {"kind": "decay", "expression": "rank(ts_delta(operating_income / assets, 21))", "neutralization": null, "decay": 8, "reason": "turnover 0.5"},
            {"kind": "window", "expression": "rank(ts_delta(operating_income / assets, 252))", "neutralization": null, "decay": null, "reason": "jump"},
            {"kind": "window", "expression": "rank(ts_delta(operating_income / sales, 42))", "neutralization": null, "decay": null, "reason": "new field"}
        ]}),
    );
    let spec = CampaignSpec {
        use_ai: true,
        ..CampaignSpec::default()
    };
    let c = candidate(
        "rank(ts_delta(operating_income / assets, 21))",
        &["operating_income", "assets"],
    );
    let out = crew.refine(&spec, &c, &alpha()).await;
    assert!(out.len() <= spec.refine.max_per_survivor as usize);
    assert!(out.iter().any(|r| r.settings["decay"] == 8), "{out:?}");
    assert!(
        !out.iter()
            .any(|r| r.expression.contains("252") || r.expression.contains("sales")),
        "{out:?}"
    );
    assert!(
        out.iter().any(|r| r.reason.starts_with("plateau")),
        "plateau neighbours are kept"
    );
    let decisions = crew.take_decisions();
    assert!(
        decisions
            .iter()
            .any(|d| d["rejectedRefinements"].as_array().is_some_and(|a| a.len() == 2)),
        "{decisions:?}"
    );
}

#[tokio::test]
async fn descriptions_must_name_every_field_and_operator() {
    let (_d, store) = store();
    let (provider, crew) = crew(&store, PrivacyMode::ProviderMetadata).await;
    let c = candidate("rank(operating_income / assets)", &["operating_income", "assets"]);
    provider.answer(
        "Scribe",
        json!({"idea": "Profitable firms relative to their size tend to outperform peers over the following months.",
               "data": "operating_income measures operating profit; assets is total assets.",
               "operators": "rank turns the ratio into a cross-sectional percentile."}),
    );
    let text = crew.describe(&c, None).await;
    assert!(text.starts_with("Idea: Profitable firms"), "{text}");
    assert!(crew.answered_by().contains("Scribe"));
    provider.answer(
        "Scribe",
        json!({"idea": "Profitability.", "data": "operating income only", "operators": "rank"}),
    );
    let text = crew.describe(&c, None).await;
    assert!(
        crew.answered_by().contains("does not name"),
        "{}",
        crew.answered_by()
    );
    assert!(
        text.contains("operating_income") && text.contains("assets"),
        "the template answered: {text}"
    );
}

#[tokio::test]
async fn the_daily_cap_and_a_disabled_role_send_nothing() {
    let (_d, store) = store();
    let provider = Arc::new(Scripted::default());
    let settings = AiSettings {
        daily_tokens: 0,
        ..AiSettings::default()
    };
    let crew = AiCrew::connect(provider.clone(), store.clone(), settings)
        .await
        .unwrap();
    let (plan, planner) = crew.plan(&store, "").await.unwrap();
    assert_eq!(planner, "recommender");
    assert!(!plan.campaigns.is_empty());
    assert!(crew.answered_by().contains("daily cap"));
    assert!(provider.calls().is_empty());

    store
        .set_ai_role(&pw_store::knowledge::AiRole {
            role: "strategist".into(),
            enabled: false,
            provider: None,
            model: None,
            budget: None,
        })
        .unwrap();
    let crew = AiCrew::connect(provider.clone(), store.clone(), AiSettings::default())
        .await
        .unwrap();
    crew.plan(&store, "").await.unwrap();
    assert!(crew.answered_by().contains("turned off"));
    assert!(provider.calls().is_empty());
    // Off and local-only refuse a cloud provider outright.
    for privacy in [PrivacyMode::Off, PrivacyMode::LocalOnly] {
        let settings = AiSettings {
            privacy,
            ..AiSettings::default()
        };
        assert!(
            AiCrew::connect(provider.clone(), store.clone(), settings)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn the_team_principal_reviews_a_plan_and_the_strategist_revises_it_once() {
    let (_d, store) = store();
    let (provider, crew) = crew(&store, PrivacyMode::ProviderMetadata).await;
    let plan = |sims: u64| {
        json!({
            "title": "USA fundamentals", "summary": "One campaign.", "rationale": [], "warnings": [],
            "campaigns": [{
                "name": "USA fundamentals", "objective": "Fundamental alphas", "why": "0 submitted",
                "region": "USA", "delay": 1, "universe": "TOP3000", "categories": ["fundamental"],
                "singleField": 1.0, "singleDataset": 0.0, "crossDataset": 0.0, "archetypes": [],
                "sims": sims, "neutralization": "SUBINDUSTRY", "decay": 0, "maxTurnover": 0.5,
                "dataStrategy": "leastCrowded", "templates": 0.4, "grammar": 0.4, "mutation": 0.2
            }]
        })
    };
    provider.answer("Strategist", plan(400));
    provider.answer(
        "Team Principal",
        json!({"approve": false, "concerns": ["400 simulations is more than the 100 asked for"], "summary": "Too big."}),
    );
    let (out, planner) = crew.plan(&store, "USA fundamentals, 100 sims").await.unwrap();
    assert!(planner.contains("Strategist"), "{planner}");
    // The Strategist was asked twice (the plan, then the revision); the Principal once.
    let calls = provider.calls();
    assert_eq!(
        calls.iter().filter(|c| *c == "Strategist").count(),
        2,
        "{calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|c| *c == "Team Principal").count(),
        1,
        "{calls:?}"
    );
    assert!(
        out.rationale.iter().any(|r| r.contains("Team Principal")),
        "{:?}",
        out.rationale
    );
    assert!(
        out.estimated_sims <= 100,
        "the simulations asked for are a ceiling"
    );
    // The conversation is handed to the engine for the board.
    let said = crew.take_messages();
    let kinds: Vec<(&str, &str, &str)> = said
        .iter()
        .map(|m| (m.from_role.as_str(), m.to_role.as_str(), m.kind.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("strategist", "principal", "proposal"),
            ("principal", "strategist", "critique"),
            ("strategist", "principal", "answer")
        ]
    );
    assert!(said[1].body.contains("100 asked for"));
}

#[tokio::test]
async fn many_providers_each_role_routed_and_reviews_cross_checked() {
    use pw_auto::prompts::CrewRole;
    let (_d, store) = store();
    let a = Arc::new(Scripted::default());
    let b = Arc::new(Scripted::default());
    // Reviewing roles see expressions: only "with expressions" lets them use a remote provider.
    let settings = AiSettings {
        provider: "a".into(),
        privacy: PrivacyMode::ProviderFull,
        ..AiSettings::default()
    };
    let crew = AiCrew::connect_many(
        vec![
            ("a".into(), a.clone() as Arc<dyn Provider>),
            ("b".into(), b.clone() as Arc<dyn Provider>),
        ],
        store.clone(),
        settings.clone(),
    )
    .await
    .unwrap();
    assert_eq!(crew.name(), "a:test-model + b:test-model");
    assert_eq!(crew.route(CrewRole::Engineer).0.id, "a");
    assert_eq!(
        crew.route(CrewRole::Scrutineer).0.id,
        "b",
        "a second model reviews the first"
    );
    assert_eq!(crew.route(CrewRole::Principal).0.id, "b");
    assert_eq!(crew.route(CrewRole::Scribe).0.id, "a");

    // A provider set for a role wins; cross-review off keeps everything on the default.
    store
        .set_ai_role(&pw_store::knowledge::AiRole {
            role: "scribe".into(),
            enabled: true,
            provider: Some("b".into()),
            model: None,
            budget: None,
        })
        .unwrap();
    let crew = AiCrew::connect_many(
        vec![
            ("a".into(), a.clone() as Arc<dyn Provider>),
            ("b".into(), b.clone() as Arc<dyn Provider>),
        ],
        store.clone(),
        AiSettings {
            cross_review: false,
            ..settings.clone()
        },
    )
    .await
    .unwrap();
    assert_eq!(crew.route(CrewRole::Scribe).0.id, "b");
    assert_eq!(crew.route(CrewRole::Scrutineer).0.id, "a");
    // No general model: a general request goes where its role does.
    assert_eq!(crew.route_general(CrewRole::Analyst).0.id, "a");

    // A general model takes the requests that are not a crew role's job; the roles keep theirs.
    let crew = AiCrew::connect_many(
        vec![
            ("a".into(), a.clone() as Arc<dyn Provider>),
            ("b".into(), b.clone() as Arc<dyn Provider>),
        ],
        store.clone(),
        AiSettings {
            cross_review: false,
            general_provider: Some("b".into()),
            ..settings.clone()
        },
    )
    .await
    .unwrap();
    assert_eq!(crew.route_general(CrewRole::Analyst).0.id, "b");
    assert_eq!(crew.route_general(CrewRole::Principal).0.id, "b");
    assert_eq!(crew.route(CrewRole::Analyst).0.id, "a");

    // The Scrutineer's request goes to the second provider.
    let crew = AiCrew::connect_many(
        vec![
            ("a".into(), a.clone() as Arc<dyn Provider>),
            ("b".into(), b.clone() as Arc<dyn Provider>),
        ],
        store.clone(),
        AiSettings {
            privacy: PrivacyMode::ProviderFull,
            ..settings
        },
    )
    .await
    .unwrap();
    b.answer(
        "Scrutineer",
        json!({"verdicts": [{"index": 0, "approve": false, "defect": "duplicate", "reason": "no mechanism"}]}),
    );
    let spec = CampaignSpec {
        scope: pw_auto::spec::ScopeSpec {
            instrument_type: "EQUITY".into(),
            region: "USA".into(),
            delay: 1,
            universe: "TOP3000".into(),
        },
        ..CampaignSpec::default()
    };
    let p = pw_auto::generator::Proposal {
        arm: "g:cs-ts|pv".into(),
        archetype_id: "g:cs-ts".into(),
        archetype_version: 0,
        expression: "rank(ts_delta(close, 5))".into(),
        fields: vec!["close".into()],
        structure: pw_fx::Structure::SingleField,
        canonical_hash: "h".into(),
        family_hash: "f".into(),
        request_hash: "r".into(),
        rationale: "reversal".into(),
        origin: "generator".into(),
        parent_id: None,
    };
    let verdicts = crew.scrutinize(&spec, &[p]).await;
    assert!(!verdicts[0].approve && verdicts[0].reason.contains("no mechanism"));
    assert_eq!(b.calls(), ["Scrutineer"]);
    assert!(a.calls().is_empty());
}

#[tokio::test]
async fn charters_shape_every_agents_prompt_and_tools() {
    let (_d, store) = store();
    let mut engineer = pw_auto::charter::Charter::default_for(pw_auto::prompts::CrewRole::Engineer);
    engineer.goal = "Only analyst revision ideas.".into();
    engineer.tools = vec!["check_expression".into()];
    pw_auto::charter::save_charter(&store, "engineer", Some(&engineer)).unwrap();
    let mut bad = engineer.clone();
    bad.tools.push("submit".into());
    assert!(pw_auto::charter::save_charter(&store, "engineer", Some(&bad)).is_err());

    #[derive(Default)]
    struct Spy {
        seen: Mutex<Vec<ChatRequest>>,
    }
    #[async_trait]
    impl Provider for Spy {
        fn name(&self) -> &str {
            "spy"
        }
        fn is_local(&self) -> bool {
            false
        }
        async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
            Scripted::default().models().await
        }
        async fn chat(&self, r: &ChatRequest, _: &ModelInfo) -> Result<ChatResponse, AiError> {
            self.seen.lock().unwrap().push(r.clone());
            Ok(ChatResponse {
                parts: vec![Part::text(json!({"drafts": []}).to_string())],
                raw: None,
                stop: Stop::EndTurn,
                usage: Usage::default(),
                model: "test-model".into(),
            })
        }
    }
    let spy = Arc::new(Spy::default());
    let crew = AiCrew::connect(spy.clone(), store.clone(), AiSettings::default())
        .await
        .unwrap();
    let spec = CampaignSpec {
        scope: pw_auto::spec::ScopeSpec {
            instrument_type: "EQUITY".into(),
            region: "USA".into(),
            delay: 1,
            universe: "TOP3000".into(),
        },
        ..CampaignSpec::default()
    };
    store
        .post_message(&pw_store::crew::NewMessage {
            thread: "camp".into(),
            from_role: "you".into(),
            to_role: "engineer".into(),
            kind: "note".into(),
            body: "try estimate dispersion".into(),
            ..Default::default()
        })
        .unwrap();
    crew.propose("camp", &spec, &[], &["est_eps".into()], 2).await;
    let seen = spy.seen.lock().unwrap();
    let r = &seen[0];
    assert!(r.system.contains("Assignment: Only analyst revision ideas."));
    assert!(
        r.system.contains("submit an alpha"),
        "the hard limits are in every charter"
    );
    let tools: Vec<&str> = r.tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tools, ["check_expression"], "only the tools the charter allows");
    assert!(
        r.turns[0]
            .parts
            .iter()
            .any(|p| matches!(p, Part::Text { text } if text.contains("try estimate dispersion"))),
        "your note reaches the Engineer"
    );
}

#[tokio::test]
async fn questions_about_your_records_are_answered_from_cited_sources_only() {
    let (_dir, store) = store();
    let h = store
        .create_hypothesis(&pw_store::ledger::HypothesisDraft {
            title: "Volume bursts revert".into(),
            idea: "A sudden burst of trading gives back part of the move within five days".into(),
            ..Default::default()
        })
        .unwrap();
    store
        .add_note(Some(&h), None, "Weak in EUR; strong in USA with SUBINDUSTRY")
        .unwrap();
    let (provider, crew) = crew(&store, PrivacyMode::ProviderMetadata).await;

    // Without AI the matches speak for themselves.
    let plain = pw_auto::ask::ask(&store, &pw_auto::RuleCrew, "volume burst", true, 10)
        .await
        .unwrap();
    assert_eq!((plain.answer.as_deref(), plain.by.as_str()), (None, "search"));
    assert_eq!(plain.hits[0].r#ref, h);

    provider.answer(
        "Team Principal",
        json!({"summary": "You expect volume bursts to revert within five days [1].", "next": ""}),
    );
    let cited = pw_auto::ask::ask(&store, &crew, "volume burst", true, 10)
        .await
        .unwrap();
    assert_eq!(
        cited.answer.as_deref(),
        Some("You expect volume bursts to revert within five days [1].")
    );
    assert_ne!(cited.by, "search");

    // A source it was not given, or a number nobody wrote, and the answer is dropped.
    provider.answer(
        "Team Principal",
        json!({"summary": "It worked in Japan [7].", "next": ""}),
    );
    assert_eq!(
        pw_auto::ask::ask(&store, &crew, "volume burst", true, 10)
            .await
            .unwrap()
            .answer,
        None
    );
    provider.answer(
        "Team Principal",
        json!({"summary": "It made a Sharpe of 2.4 over 250 days [1].", "next": ""}),
    );
    assert_eq!(
        pw_auto::ask::ask(&store, &crew, "volume burst", true, 10)
            .await
            .unwrap()
            .answer,
        None
    );
    // Asked not to use AI, nothing is sent.
    let calls = provider.calls().len();
    pw_auto::ask::ask(&store, &crew, "volume burst", false, 10)
        .await
        .unwrap();
    assert_eq!(provider.calls().len(), calls);
}

#[tokio::test]
async fn the_engineer_translates_what_the_rules_cannot_and_its_code_is_checked() {
    let (_dir, store) = store();
    let (provider, full) = crew(&store, PrivacyMode::ProviderFull).await;
    let settings = pw_brain::Settings::usa_default();
    let good = "from brain.alphas import alpha\n\n@alpha\ndef t(data, store):\n    if len(data.close) < 2:\n        return np.full(data.close.shape[1], np.nan, dtype=np.float32)\n    x = data.close[-1] - np.nanmean(data.close[-1])\n    return x.astype(np.float32)\n";
    provider.answer(
        "Engineer",
        json!({"code": good, "notes": "groups demeaned across the universe"}),
    );
    // ts_triple_corr is beyond the rules and the kit: the Engineer writes it, and it passes the checks.
    let t = pw_auto::pylane::translate_for_bench(
        &store,
        &full,
        &pw_fx::NoCatalog,
        "ts_triple_corr(close, volume, returns, 10)",
        &settings,
        false,
    )
    .await;
    assert_eq!(t.code.as_deref(), Some(good), "{t:?}");
    assert_ne!(t.by.as_deref(), Some("rules"));
    assert!(t.report.as_ref().unwrap().is_simulatable());
    assert!(t.ai_notes.as_deref().unwrap().contains("demeaned"));
    // An Engineer's answer that fails the checks does not replace the rules' translation.
    provider.answer(
        "Engineer",
        json!({"code": good.replace("x.astype(np.float32)", "x"), "notes": ""}),
    );
    let r = pw_auto::pylane::translate_for_bench(
        &store,
        &full,
        &pw_fx::NoCatalog,
        "rank(close)",
        &settings,
        true,
    )
    .await;
    assert_eq!(r.by.as_deref(), Some("rules"), "{r:?}");
    assert!(r.report.as_ref().unwrap().is_simulatable());
    // A privacy mode that keeps expressions local never sends one to be translated.
    let (local, kept) = crew(&store, PrivacyMode::ProviderMetadata).await;
    local.answer("Engineer", json!({"code": good, "notes": ""}));
    let k = pw_auto::pylane::translate_for_bench(
        &store,
        &kept,
        &pw_fx::NoCatalog,
        "ts_triple_corr(close, volume, returns, 10)",
        &settings,
        true,
    )
    .await;
    assert!(
        k.code.is_none() && k.ai_error.as_deref().unwrap_or_default().contains("privacy"),
        "{k:?}"
    );
    assert!(local.calls.lock().unwrap().is_empty(), "nothing was sent");
}

#[tokio::test]
async fn a_busy_provider_hands_the_role_to_the_next_one_instead_of_the_rules() {
    let (_d, store) = store();
    // "a" has no script: every call to it fails as unavailable (busy), as a rate-limited one does
    // after its retries. "b" answers.
    let a = Arc::new(Scripted::default());
    let b = Arc::new(Scripted::default());
    let good = "from brain.alphas import alpha\n\n@alpha\ndef t(data, store):\n    return data.close[-1].astype(np.float32)\n";
    b.answer("Engineer", json!({"code": good, "notes": ""}));
    let settings = AiSettings {
        provider: "a".into(),
        privacy: PrivacyMode::ProviderFull,
        ..AiSettings::default()
    };
    let crew = AiCrew::connect_many(
        vec![
            ("a".into(), a.clone() as Arc<dyn Provider>),
            ("b".into(), b.clone() as Arc<dyn Provider>),
        ],
        store.clone(),
        settings,
    )
    .await
    .unwrap();
    let t = pw_auto::pylane::translate_for_bench(
        &store,
        &crew,
        &pw_fx::NoCatalog,
        "ts_triple_corr(close, volume, returns, 10)",
        &pw_brain::Settings::usa_default(),
        false,
    )
    .await;
    assert_eq!(t.code.as_deref(), Some(good), "{t:?}");
    assert!(
        !a.calls.lock().unwrap().is_empty(),
        "the busy one was asked first"
    );
    assert!(!b.calls.lock().unwrap().is_empty(), "then the next one");
    // With nobody able to answer, the reason says what to do.
    let lone = AiCrew::connect_many(
        vec![("a".into(), a.clone() as Arc<dyn Provider>)],
        store.clone(),
        AiSettings {
            provider: "a".into(),
            privacy: PrivacyMode::ProviderFull,
            ..AiSettings::default()
        },
    )
    .await
    .unwrap();
    let none = pw_auto::pylane::translate_for_bench(
        &store,
        &lone,
        &pw_fx::NoCatalog,
        "ts_triple_corr(close, volume, returns, 10)",
        &pw_brain::Settings::usa_default(),
        false,
    )
    .await;
    assert!(
        none.ai_error.as_deref().unwrap_or_default().contains("Remedy"),
        "{none:?}"
    );
}

/// SPC prompts: the Engineer writes one and runs it, each with its own instructions, and the run's
/// positions come back as the competition's JSON array.
#[tokio::test]
async fn the_engineer_writes_and_runs_spc_prompts() {
    let (_dir, store) = store();
    let (provider, crew) = crew(&store, PrivacyMode::ProviderMetadata).await;
    provider.answer(
        "Engineer, writing a prompt for the SPC competition",
        json!({
            "name": "Grid capex winners", "thesis": "Utilities raising grid capex outperform.",
            "region": "EMEA", "sector": "Utilities", "frequency": "Monthly", "weight": 0.4,
            "promptText": "Rank European utilities by announced grid capex growth. Output a JSON array."
        }),
    );
    provider.answer(
        "the model the SPC competition runs a consultant's prompt on",
        json!({"positions": [
            {"company_name":"SAP SE","ticker":"SAP","isin":"DE0007164600","mic":"XETR","confidence_score":0.5,"investment_horizon":30,"return_prediction":0.04}
        ]}),
    );
    provider.answer(
        "Engineer, classifying listed companies by GICS sector",
        json!({"sectors": [{"isin": "DE0007164600", "sector": "Information Technology"}]}),
    );
    let facts = pw_auto::spc_prompts::written_so_far(&store).unwrap();
    let d = crew.spc_write(&facts).await.unwrap();
    assert_eq!(d["name"], "Grid capex winners");
    // A requested search cannot silently become an ungrounded answer.
    assert!(!crew.spc_can_search());
    let prompt = d["promptText"].as_str().unwrap();
    assert!(crew.spc_run(prompt, true).await.unwrap_err().contains("does not support web search"));
    let run = crew
        .spc_run(prompt, false)
        .await
        .unwrap();
    assert!(!run.searched && run.searches == 0);
    let checked = pw_auto::spc_prompts::check_output(&run.text);
    assert!(checked.problems.is_empty(), "{:?}", checked.problems);
    assert_eq!(checked.positions[0].isin, "DE0007164600");
    assert!(checked.sectors.is_empty());
    assert!(
        !checked.json.contains("gics_sector"),
        "not part of what is submitted"
    );
    assert_eq!(
        pw_auto::spc_prompts::model_family(&run.provider, &run.model),
        "Claude",
        "an unknown family reads as the default"
    );
    let sectors = crew
        .spc_sectors(&json!([{"isin": "DE0007164600", "ticker": "SAP", "name": "SAP SE"}]))
        .await
        .unwrap();
    assert_eq!(
        sectors.get("DE0007164600").map(String::as_str),
        Some("Information Technology")
    );
    assert_eq!(provider.calls().len(), 3);
}

/// A provider whose largest model this key cannot use (a free key with no quota on it), like Gemini.
struct Picky {
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl Provider for Picky {
    fn name(&self) -> &str {
        "picky"
    }
    fn is_local(&self) -> bool {
        false
    }
    async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let m = |id: &str, out: u64| ModelInfo {
            id: id.into(),
            display_name: id.into(),
            created_at: None,
            max_input_tokens: None,
            max_tokens: Some(out),
            capabilities: json!({"structured_outputs": {"supported": true}}),
        };
        Ok(vec![
            m("gem-2.0-flash", 8_192),
            m("gem-2.5-flash", 65_536),
            m("gem-2.5-pro", 65_536),
        ])
    }
    async fn chat(&self, r: &ChatRequest, _: &ModelInfo) -> Result<ChatResponse, AiError> {
        self.asked.lock().unwrap().push(r.model.clone());
        if r.model == "gem-2.5-pro" {
            return Err(AiError::ModelUnavailable("its quota on this key is zero".into()));
        }
        Ok(ChatResponse {
            parts: vec![Part::text(
                json!({"sectors": [{"isin": "DE0007164600", "sector": "Information Technology"}]})
                    .to_string(),
            )],
            raw: None,
            stop: Stop::EndTurn,
            usage: Usage::default(),
            model: r.model.clone(),
        })
    }
}

#[tokio::test]
async fn a_model_the_key_cannot_use_is_skipped_for_the_next_one() {
    let (_d, store) = store();
    let p = Arc::new(Picky {
        asked: Mutex::new(Vec::new()),
    });
    let crew = AiCrew::connect(p.clone(), store.clone(), AiSettings::default())
        .await
        .unwrap();
    // Without dates, the larger output limit and the larger size come first.
    assert_eq!(crew.models().0.id, "gem-2.5-pro");
    let companies = json!([{"isin": "DE0007164600", "ticker": "SAP", "name": "SAP SE"}]);
    let sectors = crew.spc_sectors(&companies).await.unwrap();
    assert_eq!(sectors["DE0007164600"], "Information Technology");
    assert_eq!(*p.asked.lock().unwrap(), ["gem-2.5-pro", "gem-2.5-flash"]);
    // Remembered: the next request goes straight to the model that works.
    crew.spc_sectors(&companies).await.unwrap();
    assert_eq!(p.asked.lock().unwrap().last().unwrap(), "gem-2.5-flash");
    assert_eq!(p.asked.lock().unwrap().len(), 3);
}

/// A hosted provider's model list is remembered in the database: the next connection (another
/// process: the CLI, a research agent) does not ask again, and one that does not answer still
/// works from the list it gave before.
#[tokio::test]
async fn model_lists_are_shared_and_outlive_a_slow_provider() {
    #[derive(Default)]
    struct Lister {
        listed: Mutex<u32>,
        down: Mutex<bool>,
    }
    #[async_trait]
    impl Provider for Lister {
        fn name(&self) -> &str {
            "lister"
        }
        fn is_local(&self) -> bool {
            false
        }
        async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
            if *self.down.lock().unwrap() {
                return Err(AiError::Unavailable("timed out".into()));
            }
            *self.listed.lock().unwrap() += 1;
            let m = |id: &str| ModelInfo {
                id: id.into(),
                display_name: id.into(),
                created_at: Some("2026-01-01T00:00:00Z".into()),
                max_input_tokens: None,
                max_tokens: None,
                capabilities: json!({}),
            };
            Ok(vec![m("vendor/big-model-253b"), m("vendor/quick-flash")])
        }
        async fn chat(&self, _: &ChatRequest, _: &ModelInfo) -> Result<ChatResponse, AiError> {
            Err(AiError::Unavailable("not in this test".into()))
        }
    }
    let (_d, store) = store();
    let p = Arc::new(Lister::default());
    let settings = AiSettings {
        provider: "lister".into(),
        ..AiSettings::default()
    };
    let connect = || {
        AiCrew::connect_many(
            vec![("lister".into(), p.clone() as Arc<dyn Provider>)],
            store.clone(),
            settings.clone(),
        )
    };
    let crew = connect().await.unwrap();
    assert_eq!(*p.listed.lock().unwrap(), 1);
    // Quick work gets the quick model, not the big one.
    let (seat, model) = crew.route_general(pw_auto::prompts::CrewRole::Analyst);
    assert_eq!(
        (seat.deep.id.as_str(), model.id.as_str()),
        ("vendor/big-model-253b", "vendor/quick-flash")
    );
    let _again = connect().await.unwrap();
    assert_eq!(*p.listed.lock().unwrap(), 1, "the remembered list is used");
    // Forgotten (a new key) and the provider down: the crew still connects from what it said before.
    pw_auto::ai::forget_listed_models(&store, Some("lister"));
    *p.down.lock().unwrap() = true;
    assert!(connect().await.is_err(), "nothing remembered and no answer");
    *p.down.lock().unwrap() = false;
    connect().await.unwrap();
    assert_eq!(*p.listed.lock().unwrap(), 2);
    // A list older than six hours is asked for again; if the provider does not answer, the old one
    // still serves.
    let old = json!({"sig": "", "at": 0, "models": [{"id": "vendor/quick-flash", "displayName": "q", "createdAt": null, "maxInputTokens": null, "maxTokens": null}]});
    store.set_meta("ai.models.lister", &old.to_string()).unwrap();
    *p.down.lock().unwrap() = true;
    let crew = connect().await.unwrap();
    assert_eq!(
        crew.route_general(pw_auto::prompts::CrewRole::Analyst).1.id,
        "vendor/quick-flash"
    );
}

/// A provider with a tiny model that answers every draft request with an empty list, and a
/// quick one that writes; the deep one is never needed for a button.
struct Tiny {
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl Provider for Tiny {
    fn name(&self) -> &str {
        "tiny"
    }
    fn is_local(&self) -> bool {
        false
    }
    async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let m = |id: &str| ModelInfo {
            id: id.into(),
            display_name: id.into(),
            created_at: None,
            max_input_tokens: None,
            max_tokens: Some(8_192),
            capabilities: json!({"structured_outputs": {"supported": true}}),
        };
        Ok(vec![m("big-405b"), m("quick-lightning-30b"), m("tiny-bolt-e4b")])
    }
    async fn chat(&self, r: &ChatRequest, _: &ModelInfo) -> Result<ChatResponse, AiError> {
        self.asked.lock().unwrap().push(r.model.clone());
        let drafts = if r.model == "tiny-bolt-e4b" {
            json!([])
        } else {
            json!([{"expression": "rank(ts_delta(close, 5))", "rationale": "a week's move", "structure": "singleField"}])
        };
        Ok(ChatResponse {
            parts: vec![Part::text(json!({"drafts": drafts}).to_string())],
            raw: None,
            stop: Stop::EndTurn,
            usage: Usage::default(),
            model: r.model.clone(),
        })
    }
}

/// You chose a model too small for the task as the General model: it answers with no drafts, and
/// Pitwall asks its own quick pick once more instead of coming back empty.
#[tokio::test]
async fn a_chosen_model_that_writes_nothing_is_followed_by_the_quick_pick() {
    let (_d, store) = store();
    let p = Arc::new(Tiny {
        asked: Mutex::new(Vec::new()),
    });
    let settings = AiSettings {
        general_model: Some("tiny-bolt-e4b".into()),
        ..AiSettings::default()
    };
    let crew = AiCrew::connect(p.clone(), store.clone(), settings).await.unwrap();
    let drafts = crew
        .write(
            "alpha",
            &CampaignSpec::default(),
            "price reversal",
            &["close".into()],
            2,
        )
        .await
        .unwrap();
    assert_eq!(drafts.len(), 1, "{drafts:?}");
    assert_eq!(
        *p.asked.lock().unwrap(),
        ["tiny-bolt-e4b", "quick-lightning-30b"],
        "the quick pick, never the big model"
    );
}
