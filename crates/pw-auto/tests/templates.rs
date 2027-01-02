#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The Template Studio against the mock BRAIN: the library and its record, filling a template by
//! hand or by a data strategy, running instances (they count for the template), saving any
//! expression as a template, a campaign of chosen templates, and templates learned from survivors.

use std::collections::BTreeMap;
use std::sync::Arc;

use pw_auto::driver;
use pw_auto::spec::DataStrategy;
use pw_auto::templates::{self, Fill, FillRequest, RunInstance, RunRequest, TemplateCampaign, TemplateDraft};
use pw_brain::{BrainClient, Settings};
use pw_governor::{Governor, GovernorConfig};
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::campaigns::{NewCandidate, Stage};
use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
use serde_json::json;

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
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let field = |id: &str, ds: &str, users: i64| {
        FieldRow::from_brain(&json!({
            "id": id, "description": id, "dataset": {"id": ds}, "type": "MATRIX", "coverage": 0.95,
            "userCount": users, "alphaCount": users * 10
        }))
        .unwrap()
    };
    store
        .upsert_fields(
            &usa,
            &[
                field("close", "pv1", 50_000),
                field("volume", "pv1", 40_000),
                field("returns", "pv1", 45_000),
                field("assets", "fnd6", 2_000),
                field("sales", "fnd6", 1_500),
                field("debt", "fnd6", 700),
            ],
        )
        .unwrap();
    let dataset = |id: &str, cat: &str, score: f64| {
        DatasetRow::from_brain(&json!({
            "id": id, "name": id, "category": {"id": cat}, "coverage": 0.95, "valueScore": score,
            "userCount": 1_000, "alphaCount": 10_000, "fieldCount": 3
        }))
        .unwrap()
    };
    store
        .upsert_datasets(
            &usa,
            &[dataset("pv1", "pv", 1.0), dataset("fnd6", "fundamental", 5.0)],
        )
        .unwrap();
    // A new system has no templates; these tests fill the examples.
    pw_auto::archetypes::add_examples(&store).unwrap();
    (mock, dir, session, store)
}

fn usa() -> Settings {
    let mut s = Settings::usa_default();
    s.neutralization = "SUBINDUSTRY".into();
    s
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn templates_are_filled_run_saved_and_learned() {
    let (_mock, _dir, session, store) = rig().await;
    let catalog = pw_auto::catalog::compiler_catalog(&store)
        .unwrap()
        .unwrap_or_default();
    let governor = Governor::new(GovernorConfig::default());

    // The built-in library, nothing tried yet.
    let lib = templates::library(&store).unwrap();
    let reversal = lib.iter().find(|t| t.template.id == "sf-reversal").unwrap();
    assert_eq!(reversal.template.origin, "builtin");
    assert_eq!(reversal.stats.tries, 0);
    assert!(
        (reversal.promise - 0.1).abs() < 1e-9,
        "an untried template scores the usual rate"
    );
    assert_eq!(
        reversal.slots.iter().map(|s| s.kind.as_str()).collect::<Vec<_>>(),
        ["field", "window"]
    );

    // By hand: two fields × the template's three windows.
    let mut values = BTreeMap::new();
    values.insert("f1".to_string(), vec!["close".to_string(), "assets".to_string()]);
    let by_hand = templates::fill(
        &store,
        &catalog,
        &FillRequest {
            template_id: "sf-reversal".into(),
            settings: usa(),
            fill: Fill::Manual { values },
            count: 20,
            seed: Some(1),
        },
    )
    .unwrap();
    assert_eq!(by_hand.len(), 6);
    assert!(
        by_hand
            .iter()
            .all(|i| i.preflight.simulatable && i.preflight.cost == 1),
        "{by_hand:?}"
    );
    assert_eq!(by_hand[0].bindings["f1"], "close");
    assert!(
        by_hand
            .iter()
            .any(|i| i.category.as_deref() == Some("fundamental"))
    );
    // A field slot left empty is refused.
    assert!(
        templates::fill(
            &store,
            &catalog,
            &FillRequest {
                template_id: "sf-reversal".into(),
                settings: usa(),
                fill: Fill::Manual {
                    values: BTreeMap::new()
                },
                count: 5,
                seed: None,
            },
        )
        .is_err()
    );

    // Chosen for you by value score: the fundamental dataset scores higher.
    let auto = templates::fill(
        &store,
        &catalog,
        &FillRequest {
            template_id: "sd-ratio".into(),
            settings: usa(),
            fill: Fill::Auto {
                slot_data: Default::default(),
                strategy: DataStrategy::ValueScore,
                categories: vec![],
                datasets: vec![],
                fields: vec![],
                dataset_groups: false,
                rules: Default::default(),
            },
            count: 4,
            seed: Some(7),
        },
    )
    .unwrap();
    assert!(!auto.is_empty());
    assert!(
        auto.iter()
            .all(|i| i.fields.len() == 2 && i.bindings.contains_key("f2")),
        "{auto:?}"
    );

    let slot_data = BTreeMap::from([
        (
            "f1".into(),
            templates::SlotData {
                datasets: vec!["fnd6".into()],
                ..Default::default()
            },
        ),
        (
            "f2".into(),
            templates::SlotData {
                fields: vec!["sales".into()],
                ..Default::default()
            },
        ),
    ]);
    let slotted = templates::fill(
        &store,
        &catalog,
        &FillRequest {
            template_id: "sd-ratio".into(),
            settings: usa(),
            fill: Fill::Auto {
                slot_data,
                strategy: DataStrategy::Balanced,
                categories: vec![],
                datasets: vec![],
                fields: vec![],
                dataset_groups: false,
                rules: Default::default(),
            },
            count: 3,
            seed: Some(7),
        },
    )
    .unwrap();
    assert!(!slotted.is_empty());
    assert!(
        slotted
            .iter()
            .all(|i| ["assets", "debt"].contains(&i.bindings["f1"].as_str()) && i.bindings["f2"] == "sales")
    );

    // Running two instances: they are Workbench simulations that count for the template.
    let queued = templates::run(
        &store,
        &catalog,
        &RunRequest {
            template_id: "sf-reversal".into(),
            settings: usa(),
            instances: by_hand[..2]
                .iter()
                .map(|i| RunInstance {
                    expression: i.expression.clone(),
                    bindings: i.bindings.clone(),
                    category: i.category.clone(),
                })
                .collect(),
            label: None,
            again: false,
        },
    )
    .unwrap();
    assert_eq!(queued.iter().filter(|q| q.trial_id.is_some()).count(), 2);
    for _ in 0..200 {
        driver::step(&session, &store, &governor).await.unwrap();
        let c = store.queue_counts().unwrap();
        if c.queued + c.sending + c.sent == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    let lib = templates::library(&store).unwrap();
    let reversal = lib.iter().find(|t| t.template.id == "sf-reversal").unwrap();
    assert_eq!((reversal.stats.tries, reversal.stats.simulated), (2, 2));
    assert!(reversal.stats.best_sharpe.is_some());
    // The two runs filled the template with a price field and a fundamental one.
    let mut cats: Vec<&str> = reversal
        .stats
        .by_category
        .iter()
        .map(|c| c.category.as_str())
        .collect();
    cats.sort_unstable();
    assert_eq!(cats, ["fundamental", "pv"]);
    // Both alphas carry Pitwall's tag on BRAIN once the queue has had a step to tag them.
    driver::step(&session, &store, &governor).await.unwrap();
    let tags = store.tag_state().unwrap();
    assert_eq!((tags.tagged, tags.pending), (2, 0), "{tags:?}");
    let alpha_id = store.manual_trials(5).unwrap()[0].alpha_id.clone().unwrap();
    let on_brain = session
        .run(|c| {
            let id = alpha_id.clone();
            async move { c.get_alpha(&id).await }
        })
        .await
        .unwrap();
    let pw_brain::Fetch::Ready(a) = on_brain else {
        panic!("alpha not ready")
    };
    assert_eq!(a.tags, std::slice::from_ref(&tags.tag));
    assert_eq!(
        store.manual_trials(5).unwrap()[0].label.as_deref(),
        Some("template · Short-term reversal")
    );

    // Any expression becomes your template.
    let t = templates::templatize("rank(ts_delta(close, 21) / ts_mean(assets, 63))", &catalog).unwrap();
    assert_eq!(t.template, "rank(ts_delta({f1}, {w}) / ts_mean({f2}, {w2}))");
    assert_eq!(t.structure, "crossDataset");
    let mine = templates::save(
        &store,
        &TemplateDraft {
            name: "Momentum per unit of assets".into(),
            template: t.template.clone(),
            rationale: "Price momentum scaled by balance-sheet size favours efficient growers.".into(),
            structure: Some(t.structure.clone()),
            ..TemplateDraft::default()
        },
    )
    .unwrap();
    assert_eq!(
        (mine.origin.as_str(), mine.id.as_str()),
        ("yours", "you-momentum-per-unit-of-assets")
    );
    assert!(
        templates::save(
            &store,
            &TemplateDraft {
                name: "x".into(),
                template: "rank(close)".into(),
                ..TemplateDraft::default()
            }
        )
        .is_err()
    );

    // A campaign restricted to chosen templates.
    let plan = templates::campaign_plan(
        &store,
        &TemplateCampaign {
            template_ids: vec!["sf-reversal".into(), mine.id.clone()],
            settings: usa(),
            strategy: DataStrategy::LeastCrowded,
            categories: vec![],
            datasets: vec![],
            sims: 40,
            use_ai: false,
        },
    )
    .unwrap();
    let spec = &plan.campaigns[0].spec;
    assert_eq!(spec.archetypes, vec!["sf-reversal".to_string(), mine.id.clone()]);
    assert_eq!(
        (spec.generator.sources.templates, spec.generator.sources.grammar),
        (1.0, 0.0)
    );
    assert_eq!(spec.structures.len(), 2);

    // A grammar candidate that passed the local gates becomes a learned template, once.
    let campaign = store
        .create_campaign(
            "learning",
            "test",
            "regular",
            None,
            None,
            &serde_json::to_value(spec).unwrap(),
            1,
        )
        .unwrap();
    let (cand, _) = store
        .add_candidate(&NewCandidate {
            campaign_id: campaign.clone(),
            spec_version: 1,
            wave: 1,
            arm: "g:cs_ts|pv".into(),
            expression: "-rank(ts_std_dev(volume, 42))".into(),
            structure: Some("singleField".into()),
            settings: json!({}),
            request_hash: "r1".into(),
            rationale: "Quiet stocks are under-owned.".into(),
            origin: "generator".into(),
            ..NewCandidate::default()
        })
        .unwrap();
    store.set_candidate_stage(&cand, Stage::Local, None).unwrap();
    let learned = templates::learn(&store, &catalog, &campaign).unwrap();
    assert_eq!(learned.len(), 1);
    let a = store.archetype(&learned[0], None).unwrap();
    assert_eq!(
        (a.origin.as_str(), a.learned_from.as_deref()),
        ("learned", Some(cand.as_str()))
    );
    assert_eq!(a.template, "-rank(ts_std_dev({f1}, {w}))");
    assert!(
        templates::learn(&store, &catalog, &campaign).unwrap().is_empty(),
        "learned once"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_category_with_one_dataset_and_vector_fields_still_fills_a_cross_dataset_template() {
    let (_mock, _dir, _session, store) = rig().await;
    let usa_scope = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    // "model": one dataset, and two of its three fields are VECTOR (several values a day).
    let field = |id: &str, kind: &str| {
        FieldRow::from_brain(&json!({
            "id": id, "description": id, "dataset": {"id": "model77"}, "type": kind, "coverage": 0.9,
            "userCount": 100, "alphaCount": 1000
        }))
        .unwrap()
    };
    store
        .upsert_fields(
            &usa_scope,
            &[
                field("mdl_score", "MATRIX"),
                field("mdl_vec_a", "VECTOR"),
                field("mdl_vec_b", "VECTOR"),
            ],
        )
        .unwrap();
    store
        .upsert_datasets(
            &usa_scope,
            &[DatasetRow::from_brain(&json!({
                "id": "model77", "name": "model77", "category": {"id": "model"}, "coverage": 0.9,
                "valueScore": 2.0, "userCount": 100, "alphaCount": 1000, "fieldCount": 3
            }))
            .unwrap()],
        )
        .unwrap();
    let catalog = pw_auto::catalog::compiler_catalog(&store)
        .unwrap()
        .unwrap_or_default();
    let cross = templates::library(&store)
        .unwrap()
        .into_iter()
        .find(|t| {
            t.template.structure == "crossDataset"
                && t.slots.iter().filter(|s| s.kind == "field").count() == 2
        })
        .expect("a cross-dataset template");
    let filled = templates::fill(
        &store,
        &catalog,
        &FillRequest {
            template_id: cross.template.id.clone(),
            settings: usa(),
            fill: Fill::Auto {
                slot_data: Default::default(),
                strategy: DataStrategy::Balanced,
                categories: vec!["model".into()],
                datasets: vec![],
                fields: vec![],
                dataset_groups: false,
                rules: Default::default(),
            },
            count: 4,
            seed: Some(7),
        },
    )
    .unwrap();
    assert_eq!(filled.len(), 4, "{filled:?}");
    assert!(
        filled
            .iter()
            .all(|i| i.fields.iter().all(|f| f.starts_with("mdl_"))),
        "{filled:?}"
    );
    assert!(filled.iter().all(|i| i.preflight.simulatable), "{filled:?}");
    // VECTOR fields go in with a reducer; the instance still names the field itself.
    assert!(
        filled.iter().any(|i| i.expression.contains("vec_avg(mdl_vec_")),
        "{filled:?}"
    );

    // By hand, a VECTOR field is wrapped too.
    let mut values = BTreeMap::new();
    values.insert("f1".to_string(), vec!["mdl_vec_a".to_string()]);
    let by_hand = templates::fill(
        &store,
        &catalog,
        &FillRequest {
            template_id: "sf-reversal".into(),
            settings: usa(),
            fill: Fill::Manual { values },
            count: 2,
            seed: None,
        },
    )
    .unwrap();
    assert!(
        by_hand
            .iter()
            .all(|i| i.expression.contains("vec_avg(mdl_vec_a)")),
        "{by_hand:?}"
    );
    assert!(by_hand.iter().all(|i| i.fields == vec!["mdl_vec_a".to_string()]));
}

#[test]
fn a_field_only_template_exposes_each_vector_reducer_and_filtered_paths() {
    let store = Store::open_in_memory().unwrap();
    let scope = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    store.upsert_fields(&scope, &[FieldRow::from_brain(&json!({
        "id":"news_vector", "description":"Numeric news scores", "dataset":{"id":"news1"}, "type":"VECTOR"
    })).unwrap()]).unwrap();
    let operators = [("vec_avg", "vec_avg(x)"), ("vec_sum", "vec_sum(x)"), ("vec_filter", "vec_filter(x, value=nan)")];
    let rows = operators.map(|(name, definition)| pw_store::catalog::OperatorRow::from_brain(&json!({
        "name": name, "definition": definition, "category": "Vector", "scope": ["REGULAR"]
    })).unwrap());
    store.sync_operators(&rows).unwrap();
    let catalog = pw_auto::catalog::compiler_catalog(&store).unwrap().unwrap();
    let template = templates::save(&store, &TemplateDraft { id: None, name: "Vector field".into(),
        template: "{f1}".into(), rationale: "Compare vector reducers".into(), structure: None,
        categories: Vec::new(), horizon: None, windows: Vec::new(),
    }).unwrap();
    let results = templates::fill(&store, &catalog, &FillRequest {
        template_id: template.id, settings: usa(), fill: Fill::Manual {
            values: BTreeMap::from([("f1".into(), vec!["news_vector".into()])]),
        }, count: 1, seed: None,
    }).unwrap();
    for operator in ["vec_avg", "vec_sum"] {
        assert!(results.iter().any(|row| row.preflight.simulatable && row.expression.starts_with(&format!("{operator}(news_vector"))), "{results:?}");
        assert!(results.iter().any(|row| row.preflight.simulatable && row.expression.starts_with(&format!("{operator}(vec_filter("))), "{results:?}");
    }
    let explicit = templates::save(&store, &TemplateDraft { id: None, name: "Filter vector then sum".into(),
        template: "vec_sum(vec_filter({f1}, value=nan))".into(), rationale: "Aggregate available scores".into(),
        structure: None, categories: Vec::new(), horizon: None, windows: Vec::new(),
    }).unwrap();
    let results = templates::fill(&store, &catalog, &FillRequest {
        template_id: explicit.id, settings: usa(), fill: Fill::Manual {
            values: BTreeMap::from([("f1".into(), vec!["news_vector".into()])]),
        }, count: 1, seed: None,
    }).unwrap();
    assert!(results.iter().any(|row| row.preflight.simulatable && row.expression.starts_with("vec_sum(vec_filter(news_vector")), "{results:?}");
}

#[tokio::test]
async fn the_workbench_invents_ideas_with_logic_and_arithmetic() {
    let (_mock, _dir, session, store) = rig().await;
    pw_sync::catalog::sync_operators(&session, &store, None, &mut 0)
        .await
        .unwrap();
    let catalog = pw_auto::catalog::compiler_catalog(&store).unwrap().unwrap();
    let mut settings = Settings::usa_default();
    settings.universe = "TOP3000".into();
    let req = |kinds: &[&str], seed: i64| pw_auto::invent::InventRequest {
        settings: settings.clone(),
        count: 12,
        strategy: DataStrategy::Balanced,
        categories: Vec::new(),
        datasets: Vec::new(),
        fields: Vec::new(),
        dataset_groups: false,
        rules: Default::default(),
        structures: Vec::new(),
        kinds: kinds.iter().map(|k| k.to_string()).collect(),
        templates: false,
        ai: false,
        ai_count: None,
        theme: None,
        seed,
    };
    let ideas = pw_auto::invent::invent(&store, &catalog, &req(&[], 1)).unwrap();
    assert!(ideas.len() >= 6, "{ideas:#?}");
    // A theme bounds every idea: the lean preset keeps to five operators.
    let lean = pw_auto::invent::invent(
        &store,
        &catalog,
        &pw_auto::invent::InventRequest {
            theme: Some("lean".into()),
            ..req(&[], 2)
        },
    )
    .unwrap();
    assert!(!lean.is_empty());
    for idea in &lean {
        let ops = pw_fx::check(&idea.expression, &catalog, &pw_fx::CheckOptions::default())
            .analysis
            .unwrap()
            .operator_count;
        assert!(ops <= 5, "{}: {ops} operators", idea.expression);
    }
    for idea in &ideas {
        assert!(
            idea.preflight.simulatable,
            "{}: {:?}",
            idea.expression, idea.preflight
        );
        assert!(idea.preflight.duplicate.is_none());
        assert!(!idea.rationale.is_empty());
    }
    let kinds: std::collections::BTreeSet<&str> = ideas.iter().map(|i| i.kind.as_str()).collect();
    assert!(kinds.len() >= 2, "several kinds of idea: {kinds:?}");
    // Only one kind when asked.
    let arithmetic = pw_auto::invent::invent(&store, &catalog, &req(&["arithmetic"], 2)).unwrap();
    assert!(!arithmetic.is_empty());
    assert!(
        arithmetic.iter().all(|i| i.kind == "arithmetic"),
        "{arithmetic:#?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_engineers_ideas_are_checked_like_every_other_idea() {
    let (_mock, _dir, session, store) = rig().await;
    pw_sync::catalog::sync_operators(&session, &store, None, &mut 0)
        .await
        .unwrap();
    let catalog = pw_auto::catalog::compiler_catalog(&store).unwrap().unwrap();
    let mut settings = Settings::usa_default();
    settings.universe = "TOP3000".into();
    let req = pw_auto::invent::InventRequest {
        settings,
        count: 6,
        strategy: DataStrategy::Balanced,
        categories: Vec::new(),
        datasets: Vec::new(),
        fields: Vec::new(),
        dataset_groups: false,
        rules: Default::default(),
        structures: vec!["singleField".into()],
        kinds: Vec::new(),
        templates: false,
        ai: true,
        ai_count: Some(4),
        theme: None,
        seed: 3,
    };
    let draft = |e: &str, s: &str| pw_auto::crew::Draft {
        expression: e.into(),
        rationale: "who is on the other side".into(),
        structure: Some(s.into()),
    };
    let drafts = [
        // One field, as claimed: kept.
        draft("rank(ts_delta(sales, 21))", "singleField"),
        // Two fields claimed as one: dropped.
        draft("rank(sales / assets)", "singleField"),
        // Not a single-field idea, which is all that was asked for: dropped.
        draft("rank(sales / assets)", "singleDataset"),
        // A field this scope does not have: dropped.
        draft("rank(ts_delta(no_such_field, 21))", "singleField"),
        // Does not compile: dropped.
        draft("rank(ts_delta(sales, -3))", "singleField"),
        // Already offered: dropped.
        draft("rank(ts_mean(assets, 63))", "singleField"),
    ];
    let (kept, dropped) = pw_auto::invent::ideas_from_drafts(
        &store,
        &catalog,
        &req,
        &drafts,
        &["rank(ts_mean(assets, 63))".to_string()],
    )
    .unwrap();
    assert_eq!(
        kept.iter().map(|i| i.expression.as_str()).collect::<Vec<_>>(),
        vec!["rank(ts_delta(sales, 63), rate=2)"],
        "keywords written out with their defaults; a quarterly field's change over a quarter, not 21 days"
    );
    assert_eq!(dropped, 5);
    let idea = &kept[0];
    assert_eq!((idea.kind.as_str(), idea.source.as_str()), ("ai", "singleField"));
    assert!(idea.preflight.simulatable && idea.preflight.duplicate.is_none());
    assert_eq!(idea.fields, vec!["sales".to_string()]);

    // Without a provider, the rules' ideas stand alone and the answer says so.
    let out =
        pw_auto::invent::invent_with_crew(&store, &catalog, &pw_auto::RuleCrew, "rules (no API key)", &req)
            .await
            .unwrap();
    assert_eq!((out.ai_ideas, out.ai_dropped), (0, 0));
    assert!(out.crew.starts_with("rules"));
    assert!(!out.ideas.is_empty() && out.ideas.iter().all(|i| i.kind != "ai"));
}

#[tokio::test]
async fn invent_keeps_to_field_rules_by_prefix_and_type() {
    let (_mock, _dir, session, store) = rig().await;
    pw_sync::catalog::sync_operators(&session, &store, None, &mut 0)
        .await
        .unwrap();
    let catalog = pw_auto::catalog::compiler_catalog(&store).unwrap().unwrap();
    let mut settings = Settings::usa_default();
    settings.universe = "TOP3000".into();
    let req = |rules: pw_auto::fieldrules::FieldRules| pw_auto::invent::InventRequest {
        settings: settings.clone(),
        count: 10,
        strategy: DataStrategy::Balanced,
        categories: Vec::new(),
        datasets: Vec::new(),
        fields: Vec::new(),
        dataset_groups: false,
        rules,
        structures: Vec::new(),
        kinds: Vec::new(),
        templates: false,
        ai: false,
        ai_count: None,
        theme: None,
        seed: 3,
    };
    let any = pw_auto::invent::invent(&store, &catalog, &req(Default::default())).unwrap();
    let used: Vec<String> = any.iter().flat_map(|i| i.fields.clone()).collect();
    assert!(!used.is_empty());
    // The prefix of the first field used: only fields starting with it, then none of them.
    let prefix: String = used[0].chars().take(3).collect();
    let only = pw_auto::invent::invent(
        &store,
        &catalog,
        &req(pw_auto::fieldrules::FieldRules {
            prefixes: vec![prefix.clone()],
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(!only.is_empty(), "something starts with {prefix}");
    for i in &only {
        assert!(
            i.fields.iter().all(|f| f.starts_with(&prefix)),
            "{}: {:?} all start with {prefix}",
            i.expression,
            i.fields
        );
    }
    let without = pw_auto::invent::invent(
        &store,
        &catalog,
        &req(pw_auto::fieldrules::FieldRules {
            exclude_prefixes: vec![prefix.clone()],
            ..Default::default()
        }),
    )
    .unwrap();
    for i in &without {
        assert!(
            !i.fields.iter().any(|f| f.starts_with(&prefix)),
            "{}: {:?} none starts with {prefix}",
            i.expression,
            i.fields
        );
    }
}

/// An Engineer that only records what it was given.
struct Recording(std::sync::Mutex<Vec<usize>>);

#[async_trait::async_trait]
impl pw_auto::Crew for Recording {
    fn name(&self) -> String {
        "Engineer · test".into()
    }
    async fn plan(&self, store: &Store, intent: &str) -> pw_store::Result<(pw_auto::MissionPlan, String)> {
        pw_auto::RuleCrew.plan(store, intent).await
    }
    async fn propose(
        &self,
        _thread: &str,
        _spec: &pw_auto::spec::CampaignSpec,
        archetypes: &[pw_store::knowledge::Archetype],
        _fields: &[String],
        _n: usize,
    ) -> Vec<pw_auto::crew::Draft> {
        self.0.lock().unwrap().push(archetypes.len());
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn templates_and_ai_switched_off_are_not_used_to_invent() {
    let (_mock, _dir, session, store) = rig().await;
    pw_sync::catalog::sync_operators(&session, &store, None, &mut 0)
        .await
        .unwrap();
    let catalog = pw_auto::catalog::compiler_catalog(&store).unwrap().unwrap();
    let mut settings = Settings::usa_default();
    settings.universe = "TOP3000".into();
    let req = |templates: bool, ai: bool| pw_auto::invent::InventRequest {
        settings: settings.clone(),
        count: 8,
        strategy: DataStrategy::Balanced,
        categories: Vec::new(),
        datasets: Vec::new(),
        fields: Vec::new(),
        dataset_groups: false,
        rules: Default::default(),
        structures: Vec::new(),
        kinds: Vec::new(),
        templates,
        ai,
        ai_count: Some(4),
        theme: None,
        seed: 11,
    };
    let crew = Recording(std::sync::Mutex::new(Vec::new()));
    // Templates off, AI on: the Engineer is asked, and is shown no templates; no idea is a template's.
    let out =
        pw_auto::invent::invent_with_crew(&store, &catalog, &crew, "Engineer · test", &req(false, true))
            .await
            .unwrap();
    assert_eq!(*crew.0.lock().unwrap(), vec![0], "asked once, with no templates");
    assert!(
        out.ideas.iter().all(|i| i.kind != "template"),
        "{:?}",
        out.ideas.iter().map(|i| &i.kind).collect::<Vec<_>>()
    );
    // AI off: the Engineer is not asked at all.
    pw_auto::invent::invent_with_crew(&store, &catalog, &crew, "Engineer · test", &req(true, false))
        .await
        .unwrap();
    assert_eq!(crew.0.lock().unwrap().len(), 1, "not asked again");
    let large = pw_auto::invent::InventRequest { count: 100, seed: 49, ..req(false, true) };
    let filled = pw_auto::invent::invent_with_crew(&store, &catalog, &crew, "Engineer · test", &large).await.unwrap();
    assert_eq!(filled.ideas.len(), 100, "{:?}", filled.notes);
    assert!(filled.ideas.iter().all(|idea| idea.preflight.simulatable));
}

/// "Pitwall chooses" with data you picked: one dataset for a template that wants two, fields picked
/// one by one, and names typed in another letter case all fill, from what you chose only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn data_you_choose_fills_any_template_from_that_data_only() {
    let (_mock, _dir, _session, store) = rig().await;
    let catalog = pw_auto::catalog::compiler_catalog(&store)
        .unwrap()
        .unwrap_or_default();
    let cross = templates::library(&store)
        .unwrap()
        .into_iter()
        .find(|t| {
            t.template.structure == "crossDataset"
                && t.slots.iter().filter(|s| s.kind == "field").count() == 2
        })
        .expect("a cross-dataset template");
    let fill = |categories: &[&str], datasets: &[&str], fields: &[&str]| {
        templates::fill(
            &store,
            &catalog,
            &FillRequest {
                template_id: cross.template.id.clone(),
                settings: usa(),
                fill: Fill::Auto {
                    slot_data: Default::default(),
                    strategy: DataStrategy::Balanced,
                    categories: categories.iter().map(|c| c.to_string()).collect(),
                    datasets: datasets.iter().map(|d| d.to_string()).collect(),
                    fields: fields.iter().map(|f| f.to_string()).collect(),
                    dataset_groups: false,
                    rules: Default::default(),
                },
                count: 3,
                seed: Some(11),
            },
        )
    };
    let fnd6 = ["assets", "sales", "debt"];

    // One dataset, named in capitals, for a two-dataset template.
    let one = fill(&[], &["FND6"], &[]).expect("one dataset fills a cross-dataset template");
    assert!(!one.is_empty());
    assert!(
        one.iter()
            .all(|i| i.fields.iter().all(|f| fnd6.contains(&f.as_str()))),
        "{one:?}"
    );
    // A category written as you like it.
    let cat = fill(&["Fundamental"], &[], &[]).expect("a category in another case fills");
    assert!(
        cat.iter()
            .all(|i| i.fields.iter().all(|f| fnd6.contains(&f.as_str()))),
        "{cat:?}"
    );
    // Fields you picked one by one, and only those.
    let picked = fill(&[], &[], &["ASSETS", "debt"]).expect("picked fields fill");
    assert!(!picked.is_empty());
    assert!(
        picked
            .iter()
            .all(|i| i.fields.iter().all(|f| f == "assets" || f == "debt")),
        "{picked:?}"
    );
    assert!(picked.iter().all(|i| i.preflight.simulatable), "{picked:?}");
    // Data Pitwall has no fields for says so, and what to do.
    let none = fill(&[], &["nosuch9"], &[]).unwrap_err().to_string();
    assert!(none.contains("choose other datasets or fields"), "{none}");
}
