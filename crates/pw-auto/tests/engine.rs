#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The Long Run engine end to end against the mock BRAIN: plan a mission, edit it, start it,
//! interrupt it, resume it, and check that nothing was simulated twice and every candidate has a
//! funnel trail.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use pw_auto::{Engine, MissionPlan, RuleCrew, RunOutcome};
use pw_brain::BrainClient;
use pw_governor::{Governor, GovernorConfig};
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::MemoryStore;
use pw_session::{SessionConfig, SessionManager};
use pw_store::Store;
use pw_store::campaigns::{RunStatus, Stage};
use pw_store::catalog::{DatasetRow, FieldRow, ScopeKey};
use pw_store::tasks::TaskState;
use serde_json::json;

const EMAIL: &str = "researcher@example.com";
const PASSWORD: &str = "pw";

async fn rig() -> (MockBrain, tempfile::TempDir, Arc<SessionManager>, Arc<Store>) {
    let rig = empty_rig().await;
    // A new system has no templates; these tests run campaigns that use some.
    pw_auto::archetypes::add_examples(&rig.3).unwrap();
    rig
}

/// A new system: a catalog, but no templates and no operators fetched.
async fn empty_rig() -> (MockBrain, tempfile::TempDir, Arc<SessionManager>, Arc<Store>) {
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
    seed_catalog(&store);
    (mock, dir, session, store)
}

/// Marks fields as untouched (no users, no alphas): the only ones the Operator Ladder takes.
fn untouched(store: &Store, ids: &[&str]) {
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let rows: Vec<FieldRow> = ids
        .iter()
        .map(|id| {
            FieldRow::from_brain(&json!({
                "id": id, "description": format!("{id} for the test"), "dataset": {"id": "pv1"},
                "type": "MATRIX", "coverage": 0.95, "userCount": 0, "alphaCount": 0
            }))
            .unwrap()
        })
        .collect();
    store.upsert_fields(&usa, &rows).unwrap();
}

/// Three datasets in three categories, so every structure class has fields to work with.
fn seed_catalog(store: &Store) {
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let field = |id: &str, ds: &str, users: i64| {
        FieldRow::from_brain(&json!({
            "id": id, "description": format!("{id} for the test"), "dataset": {"id": ds},
            "type": "MATRIX", "coverage": 0.95, "userCount": users, "alphaCount": users * 10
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
                field("operating_income", "fnd6", 900),
                field("debt", "fnd6", 700),
                field("est_eps", "analyst4", 600),
                field("est_revisions", "analyst4", 300),
            ],
        )
        .unwrap();
    let dataset = |id: &str, cat: &str| {
        DatasetRow::from_brain(&json!({
            "id": id, "name": id, "category": {"id": cat}, "coverage": 0.95, "valueScore": 3.0,
            "userCount": 1_000, "alphaCount": 10_000, "fieldCount": 4
        }))
        .unwrap()
    };
    store
        .upsert_datasets(
            &usa,
            &[
                dataset("pv1", "pv"),
                dataset("fnd6", "fundamental"),
                dataset("analyst4", "analyst"),
            ],
        )
        .unwrap();
}

/// Pauses the campaign's task once it has spent `after` simulations.
fn pause_after(store: Arc<Store>, campaign_id: String, task_id: String, after: i64) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            if store.campaign(&campaign_id).unwrap().sims_used >= after {
                store.pause_task(&task_id).unwrap();
                return;
            }
        }
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mission_runs_pauses_resumes_and_finishes_within_its_budget() {
    let (mock, _dir, session, store) = rig().await;
    // The account's operators, so the grammar can compose beyond the templates.
    let mut requests = 0;
    assert!(
        pw_sync::catalog::sync_operators(&session, &store, None, &mut requests)
            .await
            .unwrap()
            > 10
    );
    let governor = Governor::new(GovernorConfig::default());
    let engine = Engine::new(store.clone(), session.clone(), governor, Arc::new(RuleCrew));

    // Plan from what we ask for; the plan is a draft we can edit.
    let mission = engine
        .plan_mission("USA fundamental single field and single dataset alphas")
        .await
        .unwrap();
    let draft = store.mission(&mission).unwrap();
    assert_eq!(draft.status, RunStatus::Draft);
    let mut plan = MissionPlan::from_value(&draft.plan).unwrap();
    assert!(!plan.campaigns.is_empty(), "{plan:?}");
    plan.campaigns.truncate(1);
    let spec = &mut plan.campaigns[0].spec;
    assert_eq!(spec.scope.region, "USA");
    assert!(spec.max_fields <= 2);
    spec.budget.sims = 24;
    spec.wave_size = 8;
    spec.stop.max_waves_without_progress = 100;
    spec.stop.shortlist_target = 1_000;
    engine.edit_mission_plan(&mission, &plan).unwrap();

    // Start: one campaign, one task.
    let tasks = engine.start_mission(&mission).unwrap();
    assert_eq!(tasks.len(), 1);
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    // Starting twice does not create a second campaign or task.
    assert_eq!(engine.start_mission(&mission).unwrap(), tasks);

    // Run until it is paused part-way.
    pause_after(store.clone(), campaign.id.clone(), tasks[0].clone(), 8);
    let stop = AtomicBool::new(false);
    let outcome = tokio::time::timeout(Duration::from_secs(60), engine.run_campaign(&campaign.id, &stop))
        .await
        .expect("the run stops when paused")
        .unwrap();
    assert_eq!(outcome, RunOutcome::Interrupted);
    assert_eq!(store.task(&tasks[0]).unwrap().state, TaskState::Paused);
    assert_eq!(store.mission(&mission).unwrap().status, RunStatus::Paused);
    let used_before = store.campaign(&campaign.id).unwrap().sims_used;
    assert!((8..24).contains(&used_before), "{used_before}");

    // A fresh engine (as after a restart) resumes from the checkpoint and finishes.
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    // A database from an older build can already have a paused task under a running mission.
    store.set_mission_status(&mission, RunStatus::Running, None).unwrap();
    engine.recover().unwrap();
    assert_eq!(store.mission(&mission).unwrap().status, RunStatus::Paused);
    engine.resume_mission(&mission).unwrap();
    assert_eq!(store.mission(&mission).unwrap().status, RunStatus::Running);
    let ran = tokio::time::timeout(Duration::from_secs(120), engine.run_queued(&stop))
        .await
        .expect("the campaign finishes")
        .unwrap();
    assert_eq!(ran, 1);
    stop.store(true, Ordering::Relaxed);

    let done = store.campaign(&campaign.id).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:?}", done.stop_reason);
    assert_eq!(store.mission(&mission).unwrap().status, RunStatus::Completed);
    assert!(done.sims_used <= 24, "{} simulations", done.sims_used);
    assert_eq!(store.task(&tasks[0]).unwrap().state, TaskState::Done);

    // Every simulation BRAIN saw belongs to exactly one candidate.
    let all = store.candidates(&campaign.id, &[], None).unwrap();
    let simulated: Vec<_> = all.iter().filter(|c| c.trial_id.is_some()).collect();
    assert_eq!(simulated.len() as i64, done.sims_used);
    assert_eq!(mock.simulations_started() as i64, done.sims_used);
    let hashes: HashSet<&str> = all.iter().map(|c| c.request_hash.as_str()).collect();
    assert_eq!(hashes.len(), all.len(), "no request twice");

    // Templates and the grammar both contributed; every generated candidate names its source.
    let sources: HashSet<&str> = all
        .iter()
        .map(|c| pw_auto::generator::source_of(&c.arm))
        .collect();
    assert!(
        sources.contains("template") && sources.contains("grammar"),
        "{sources:?}"
    );
    for c in all
        .iter()
        .filter(|c| pw_auto::generator::source_of(&c.arm) == "mutation")
    {
        assert!(c.parent_id.is_some(), "a mutation names what it changed");
    }
    // A repair changes a near miss the screen rejected, and says what failed (its own refinements
    // keep its arm but are refinements).
    for c in all
        .iter()
        .filter(|c| pw_auto::generator::source_of(&c.arm) == "repair" && c.origin == "generator")
    {
        let parent = all
            .iter()
            .find(|p| Some(&p.id) == c.parent_id.as_ref())
            .expect("its parent");
        assert_eq!(parent.stage, Stage::Rejected, "{}", c.rationale);
        assert!(
            c.rationale.starts_with("repair (") && c.rationale.contains("it failed"),
            "{}",
            c.rationale
        );
    }

    // Structure targets: at most two fields, never "wide".
    for c in &all {
        assert!(c.fields.len() <= 2, "{}", c.expression);
        assert_ne!(c.structure.as_deref(), Some("wide"));
    }

    // Nothing is left in flight, and every candidate has a trail explaining its stage.
    for c in &all {
        assert!(
            !matches!(
                c.stage,
                Stage::Proposed | Stage::Queued | Stage::Simulating | Stage::Simulated
            ),
            "{} left at {:?}",
            c.id,
            c.stage
        );
        let trail = store.gate_trail(&c.id).unwrap();
        assert!(!trail.is_empty(), "{} has no trail", c.id);
        if c.stage == Stage::Rejected {
            let gate = c.reject_gate.as_deref().unwrap();
            assert!(
                trail.iter().any(|g| g.gate == gate && !g.passed) || gate == "simulation",
                "{gate}: {trail:?}"
            );
        }
    }

    // Survivors carry a description in the Idea · Data · Operators format and a dossier.
    for c in all
        .iter()
        .filter(|c| matches!(c.stage, Stage::Described | Stage::Shortlisted))
    {
        if c.stage == Stage::Described {
            assert!(c.description.as_deref().unwrap().starts_with("Idea: "));
        }
        assert!(engine.dossier(&c.id).unwrap().contains("## Funnel trail"));
        // BRAIN's correlations are never asked for by the campaign; you check them when you review.
        let trail = store.gate_trail(&c.id).unwrap();
        assert!(
            !trail
                .iter()
                .any(|g| g.gate.starts_with("brain-") && g.gate.ends_with("-correlation")),
            "{trail:?}"
        );
    }

    // The journal tells the story: plan, start, waves, resume, finish, summary.
    let journal = store.journal_entries(Some(&campaign.id), None, 500).unwrap();
    let kinds: HashSet<&str> = journal.iter().map(|j| j.kind.as_str()).collect();
    for k in ["start", "wave", "pause", "resume", "stop"] {
        assert!(kinds.contains(k), "journal kinds: {kinds:?}");
    }
    assert!(
        journal.iter().any(|j| j.message.contains("Resumed")),
        "a resume is journaled"
    );
    let mission_row = store.mission(&mission).unwrap();
    assert_eq!(mission_row.status, RunStatus::Completed);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_with_nothing_to_draft_with_stops_and_says_why() {
    let (mock, _dir, session, store) = empty_rig().await;
    assert!(
        store.archetypes().unwrap().is_empty(),
        "a new system has no templates"
    );
    let engine = Engine::new(
        store.clone(),
        session,
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    assert!(
        store.archetypes().unwrap().is_empty(),
        "nor does starting the engine add any"
    );
    let mission = engine.plan_mission("").await.unwrap();
    let mut plan = MissionPlan::from_value(&store.mission(&mission).unwrap().plan).unwrap();
    plan.campaigns.truncate(1);
    plan.campaigns[0].spec.refine.enabled = false;
    engine.edit_mission_plan(&mission, &plan).unwrap();
    engine.start_mission(&mission).unwrap();
    let stop = AtomicBool::new(false);
    tokio::time::timeout(Duration::from_secs(60), engine.run_queued(&stop))
        .await
        .expect("it stops instead of waiting out its limits")
        .unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    assert_eq!(campaign.status, RunStatus::Completed);
    let reason = campaign.stop_reason.unwrap_or_default();
    assert!(reason.contains("nothing to draft with"), "{reason}");
    assert_eq!(mock.simulations_started(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_campaign_keeps_its_trials() {
    let (_mock, _dir, session, store) = rig().await;
    let engine = Engine::new(
        store.clone(),
        session,
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mission = engine.plan_mission("").await.unwrap();
    let mut plan = MissionPlan::from_value(&store.mission(&mission).unwrap().plan).unwrap();
    plan.campaigns.truncate(1);
    plan.campaigns[0].spec.budget.sims = 6;
    plan.campaigns[0].spec.wave_size = 6;
    plan.campaigns[0].spec.refine.enabled = false;
    engine.edit_mission_plan(&mission, &plan).unwrap();
    engine.start_mission(&mission).unwrap();
    let stop = AtomicBool::new(false);
    tokio::time::timeout(Duration::from_secs(60), engine.run_queued(&stop))
        .await
        .unwrap()
        .unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    let trials = store.campaign_trial_count(&campaign.id).unwrap();
    assert!(trials > 0);

    // Delete goes to the trash and can be restored; purging keeps the counted trials.
    store.delete_campaign(&campaign.id).unwrap();
    assert!(store.campaigns(Some(&mission), false).unwrap().is_empty());
    store.restore_campaign(&campaign.id).unwrap();
    store.delete_campaign(&campaign.id).unwrap();
    store.purge_campaign(&campaign.id).unwrap();
    assert_eq!(
        store.campaign_trial_count(&campaign.id).unwrap(),
        trials,
        "trials are never deleted"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_autopilot_runs_missions_within_its_charter_and_stops_at_a_clear_point() {
    use pw_auto::autopilot::{self, AutopilotCharter};
    let (mock, _dir, session, store) = rig().await;
    let mut requests = 0;
    pw_sync::catalog::sync_operators(&session, &store, None, &mut requests)
        .await
        .unwrap();
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let charter = AutopilotCharter {
        goal: "USA alphas, rules only".into(),
        target_shortlisted: 1_000,
        max_sims: 60,
        sims_per_mission: 20,
        max_missions: 2,
        stop_after_dry_missions: 5,
        regions: vec!["USA".into()],
        use_ai: false,
        ..AutopilotCharter::default()
    };
    // A charter outside sensible bounds is refused.
    assert!(
        engine
            .create_autopilot(
                "bad",
                &AutopilotCharter {
                    max_sims: 5,
                    ..charter.clone()
                }
            )
            .is_err()
    );
    let id = engine.create_autopilot("USA by rules", &charter).unwrap();
    engine.start_autopilot(&id).unwrap();
    let stop = AtomicBool::new(false);
    let end = tokio::time::timeout(Duration::from_secs(240), engine.run_autopilot(&id, &stop))
        .await
        .expect("the autopilot ends by itself")
        .unwrap();
    assert_eq!(end, RunStatus::Completed);
    let st = autopilot::status(&store, &id).unwrap();
    assert_eq!(st.missions.len(), 2, "{:?}", st.autopilot.stop_reason);
    assert!(
        st.autopilot
            .stop_reason
            .as_deref()
            .unwrap()
            .contains("missions done")
    );
    assert!(st.sims_used <= 60 && mock.simulations_started() as i64 == st.sims_used);
    // Data strategies rotate between missions; each mission is ordinary and finished.
    let strategies: HashSet<String> = st
        .missions
        .iter()
        .map(|m| {
            store.mission(&m.id).unwrap().plan["campaigns"][0]["spec"]["generator"]["data"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(strategies.len(), 2, "{strategies:?}");
    assert!(st.missions.iter().all(|m| m.status == RunStatus::Completed));
    // Each mission is filed under a hypothesis it wrote, so its trials count in Research.
    let hypotheses = store.hypotheses().unwrap();
    for m in &st.missions {
        for c in store.campaigns(Some(&m.id), false).unwrap() {
            let h = c.hypothesis_id.as_deref().expect("filed under a hypothesis");
            let h = hypotheses.iter().find(|x| x.id == h).unwrap();
            assert!(h.draft.title.starts_with("Autopilot: "), "{}", h.draft.title);
            assert!(h.draft.kill_criteria.contains("simulations"));
        }
    }
    // The board tells the story: your brief, the coordinator's briefs and reviews, the end.
    let board = store.messages(&id, 100).unwrap();
    let kinds: Vec<&str> = board.iter().map(|m| m.kind.as_str()).collect();
    assert_eq!(kinds.first(), Some(&"brief"));
    assert!(kinds.iter().filter(|k| **k == "brief").count() >= 3, "{kinds:?}");
    assert!(
        kinds.contains(&"handoff") && kinds.last() == Some(&"stop"),
        "{kinds:?}"
    );

    // Stopping an autopilot stops what it runs: nothing of its missions is left queued.
    let id2 = engine.create_autopilot("stopped early", &charter).unwrap();
    engine.start_autopilot(&id2).unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    let (s2, i2, f2) = (store.clone(), id2.clone(), flag.clone());
    tokio::spawn(async move {
        while s2.autopilot_missions(&i2).unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        f2.store(true, Ordering::Relaxed);
    });
    let _ = tokio::time::timeout(Duration::from_secs(60), engine.run_queued(&flag)).await;
    engine.stop_autopilot(&id2, "changed my mind").unwrap();
    let st = autopilot::status(&store, &id2).unwrap();
    assert_eq!(st.autopilot.status, RunStatus::Stopped);
    assert!(st.missions.iter().all(|m| m.status != RunStatus::Running));
    for m in &st.missions {
        for c in store.campaigns(Some(&m.id), false).unwrap() {
            assert!(
                matches!(c.status, RunStatus::Stopped | RunStatus::Completed),
                "{:?}",
                c.status
            );
        }
    }
    let counts = store.queue_counts().unwrap();
    assert_eq!(counts.sims_queued, 0, "{counts:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_superalpha_campaign_counts_selections_first_and_simulates_the_rest_as_superalphas() {
    let (mock, _dir, session, store) = rig().await;
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mut spec = pw_auto::CampaignSpec {
        kind: pw_auto::CampaignKind::SuperAlpha,
        ..pw_auto::CampaignSpec::default()
    };
    spec.scope.instrument_type = "EQUITY".into();
    spec.scope.region = "USA".into();
    spec.scope.universe = "TOP3000".into();
    spec.budget.sims = 5;
    spec.wave_size = 4;
    spec.stop.max_waves_without_progress = 100;
    spec.stop.shortlist_target = 1_000;
    spec.superalpha.combos = vec!["1".into()];
    // Nothing starts until you choose self or non-self.
    let unchosen = MissionPlan {
        title: "SuperAlphas".into(),
        campaigns: vec![pw_auto::PlannedCampaign {
            name: "USA SuperAlphas".into(),
            objective: "Combine my USA alphas".into(),
            why: String::new(),
            spec: spec.clone(),
        }],
        ..MissionPlan::default()
    };
    let refused = engine
        .mission_from_plan("SuperAlphas from my USA alphas", &unchosen)
        .and_then(|m| engine.start_mission(&m));
    assert!(refused.is_err());
    spec.superalpha.own = Some(true);
    let plan = MissionPlan {
        title: "SuperAlphas".into(),
        campaigns: vec![pw_auto::PlannedCampaign {
            name: "USA SuperAlphas".into(),
            objective: "Combine my USA alphas".into(),
            why: String::new(),
            spec,
        }],
        ..MissionPlan::default()
    };
    let mission = engine
        .mission_from_plan("SuperAlphas from my USA alphas", &plan)
        .unwrap();
    engine.start_mission(&mission).unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    assert_eq!(campaign.kind, "superalpha");
    let stop = AtomicBool::new(false);
    let outcome = tokio::time::timeout(Duration::from_secs(120), engine.run_campaign(&campaign.id, &stop))
        .await
        .expect("the campaign finishes")
        .unwrap();
    assert!(matches!(outcome, RunOutcome::Completed(_)), "{outcome:?}");

    let done = store.campaign(&campaign.id).unwrap();
    let all = store.candidates(&campaign.id, &[], None).unwrap();
    assert!(!all.is_empty());
    assert!(done.sims_used > 0 && done.sims_used <= 5, "{}", done.sims_used);
    assert_eq!(
        mock.simulations_started() as i64,
        done.sims_used,
        "only counted selections ran"
    );
    for c in &all {
        assert!(c.expression.starts_with("selection: (own"), "{}", c.expression);
        let trail = store.gate_trail(&c.id).unwrap();
        let size = trail
            .iter()
            .find(|g| g.gate == "selection-size")
            .expect("every selection was counted");
        if !size.passed {
            assert_eq!(c.reject_gate.as_deref(), Some("selection-size"));
            assert!(c.trial_id.is_none(), "a thin selection is not simulated");
        }
        assert!(
            !matches!(
                c.stage,
                Stage::Proposed | Stage::Queued | Stage::Simulating | Stage::Simulated
            ),
            "{} left at {:?}",
            c.id,
            c.stage
        );
    }
    // What ran went to BRAIN as SuperAlphas and is recorded as SuperAlpha trials.
    let ran: Vec<_> = all.iter().filter_map(|c| c.trial_id.as_deref()).collect();
    assert_eq!(ran.len() as i64, done.sims_used);
    for t in ran {
        let trial = store.trial(t).unwrap();
        assert!(
            trial.settings_json.contains("selectionLimit"),
            "{}",
            trial.settings_json
        );
    }
    let shortlisted: Vec<_> = all.iter().filter(|c| c.stage == Stage::Described).collect();
    for c in shortlisted {
        assert!(
            c.description
                .as_deref()
                .unwrap_or_default()
                .contains("SuperAlpha")
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn asking_for_superalphas_plans_them_where_your_live_alphas_are() {
    let (_mock, _dir, session, store) = rig().await;
    pw_sync::sync_alphas(&session, &store, pw_sync::AlphaSyncOptions::all(), &|_: &str| {})
        .await
        .unwrap();
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mission = engine
        .plan_mission("SuperAlphas from my USA alphas, 20 sims")
        .await
        .unwrap();
    let plan = MissionPlan::from_value(&store.mission(&mission).unwrap().plan).unwrap();
    assert!(
        !plan.campaigns.is_empty() || !plan.warnings.is_empty(),
        "{plan:?}"
    );
    for c in &plan.campaigns {
        assert_eq!(c.spec.kind, pw_auto::CampaignKind::SuperAlpha);
        assert_eq!(c.spec.scope.region, "USA");
        assert!(c.spec.budget.sims <= 20);
    }
    assert!(pw_auto::recommend::wants_superalphas("combine my alphas in EUR"));
    assert!(!pw_auto::recommend::wants_superalphas("USA fundamental alphas"));
    // Self or non-self comes from your words, or is left for you to choose.
    for c in &plan.campaigns {
        assert_eq!(c.spec.superalpha.own, None);
    }
    use pw_auto::recommend::own_from_intent;
    assert_eq!(own_from_intent("self SuperAlphas in USA"), Some(true));
    assert_eq!(own_from_intent("superalphas from my own alphas"), Some(true));
    assert_eq!(own_from_intent("Non-self superalphas"), Some(false));
    assert_eq!(own_from_intent("superalphas in USA"), None);
    let self_mission = engine
        .plan_mission("self SuperAlphas from my USA alphas, 20 sims")
        .await
        .unwrap();
    let self_plan = MissionPlan::from_value(&store.mission(&self_mission).unwrap().plan).unwrap();
    assert!(
        self_plan
            .campaigns
            .iter()
            .all(|c| c.spec.superalpha.own == Some(true))
    );

    // The autopilot does SuperAlphas only when asked, as self or non-self as chosen.
    let charter = pw_auto::autopilot::AutopilotCharter::default();
    assert!(!charter.superalphas && charter.super_own.is_none());
    let step = serde_json::json!({"action": "mission", "dataStrategy": "balanced", "intent": "SuperAlphas from my alphas in USA", "reason": "r"});
    assert!(pw_auto::autopilot::check_step(&step, &charter, 1_000).is_err());
    let asked = pw_auto::autopilot::AutopilotCharter {
        superalphas: true,
        super_own: Some(false),
        ..pw_auto::autopilot::AutopilotCharter::default()
    };
    let next = pw_auto::autopilot::check_step(&step, &asked, 1_000)
        .unwrap()
        .unwrap();
    assert_eq!(own_from_intent(&next.intent), Some(false), "{}", next.intent);

    // The autopilot's SuperAlpha turn goes where your live alphas are, within its regions.
    use pw_auto::autopilot::{AutopilotCharter, superalpha_region};
    let live = store
        .alphas(&pw_store::alphas::AlphaFilter {
            kind: Some("REGULAR".into()),
            status: Some("ACTIVE".into()),
            limit: Some(100_000),
            ..pw_store::alphas::AlphaFilter::default()
        })
        .unwrap();
    let usa = live.iter().filter(|a| a.region.as_deref() == Some("USA")).count() as u32;
    let any = superalpha_region(&store, &AutopilotCharter::default()).unwrap();
    if usa >= 10 {
        assert!(any.as_ref().is_some_and(|(_, n)| *n >= usa), "{any:?}");
    }
    let nowhere = AutopilotCharter {
        regions: vec!["NOWHERE".into()],
        ..AutopilotCharter::default()
    };
    assert_eq!(
        superalpha_region(&store, &nowhere).unwrap(),
        None,
        "only allowed regions"
    );
}

/// A campaign in USA TOP3000 · INDUSTRY that sweeps TOP1000 (catalog fetched), TOP500 (not) and
/// SUBINDUSTRY; returns its candidates and journal once it has finished.
async fn swept_campaign(
    every: bool,
) -> (
    Vec<pw_store::campaigns::Candidate>,
    Vec<pw_store::campaigns::JournalEntry>,
) {
    let (mock, _dir, session, store) = rig().await;
    // TOP1000's catalog is fetched (expressions can be checked there); TOP500's is not.
    let top1000 = ScopeKey::new("EQUITY", "USA", 1, "TOP1000");
    let field = |id: &str, ds: &str| {
        FieldRow::from_brain(&json!({
            "id": id, "description": id, "dataset": {"id": ds}, "type": "MATRIX", "coverage": 0.95,
            "userCount": 100, "alphaCount": 1000
        }))
        .unwrap()
    };
    store
        .upsert_fields(
            &top1000,
            &[
                field("close", "pv1"),
                field("volume", "pv1"),
                field("returns", "pv1"),
                field("assets", "fnd6"),
                field("sales", "fnd6"),
                field("operating_income", "fnd6"),
                field("debt", "fnd6"),
                field("est_eps", "analyst4"),
                field("est_revisions", "analyst4"),
            ],
        )
        .unwrap();
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mission = engine
        .plan_mission("USA fundamental single field alphas")
        .await
        .unwrap();
    let mut plan = MissionPlan::from_value(&store.mission(&mission).unwrap().plan).unwrap();
    plan.campaigns.truncate(1);
    let spec = &mut plan.campaigns[0].spec;
    spec.scope.universe = "TOP3000".into();
    spec.settings.neutralization = "INDUSTRY".into();
    spec.budget.sims = 30;
    spec.wave_size = 3;
    spec.refine.enabled = false;
    spec.stop.max_waves_without_progress = 100;
    spec.stop.shortlist_target = 1_000;
    spec.sweep = pw_auto::spec::SweepSpec {
        universes: vec!["TOP1000".into(), "TOP500".into()],
        neutralizations: vec!["SUBINDUSTRY".into()],
        every,
    };
    engine.edit_mission_plan(&mission, &plan).unwrap();
    engine.start_mission(&mission).unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    let stop = AtomicBool::new(false);
    tokio::time::timeout(Duration::from_secs(120), engine.run_campaign(&campaign.id, &stop))
        .await
        .expect("the campaign finishes")
        .unwrap();

    let all = store.candidates(&campaign.id, &[], None).unwrap();
    let journal = store.journal_entries(Some(&campaign.id), None, 500).unwrap();
    // Nothing went out twice, and everything simulated was a candidate.
    let done = store.campaign(&campaign.id).unwrap();
    assert!(done.sims_used <= 30);
    assert_eq!(mock.simulations_started() as i64, done.sims_used);
    let hashes: HashSet<&str> = all.iter().map(|c| c.request_hash.as_str()).collect();
    assert_eq!(hashes.len(), all.len(), "no request twice");
    (all, journal)
}

fn swept_settings(c: &pw_store::campaigns::Candidate) -> (String, String) {
    (
        c.settings["universe"].as_str().unwrap().to_string(),
        c.settings["neutralization"].as_str().unwrap().to_string(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_expression_is_tried_in_the_sweeps_other_settings() {
    let (all, journal) = swept_campaign(true).await;
    let swept: Vec<_> = all.iter().filter(|c| c.rationale.starts_with("sweep:")).collect();
    assert!(!swept.is_empty(), "the sweep made candidates");
    for c in &swept {
        let parent = all.iter().find(|p| Some(&p.id) == c.parent_id.as_ref()).unwrap();
        assert_eq!(c.expression, parent.expression, "the same expression");
        let (u, n) = swept_settings(c);
        assert!(
            u == "TOP3000" || u == "TOP1000",
            "never a universe whose catalog is not fetched: {u}"
        );
        assert!(n == "INDUSTRY" || n == "SUBINDUSTRY", "{n}");
        assert_ne!(
            (u.as_str(), n.as_str()),
            ("TOP3000", "INDUSTRY"),
            "the campaign's own setting is not repeated"
        );
    }
    let kinds: HashSet<(String, String)> = swept.iter().map(|c| swept_settings(c)).collect();
    assert_eq!(
        kinds.len(),
        3,
        "TOP1000·INDUSTRY, TOP3000·SUBINDUSTRY, TOP1000·SUBINDUSTRY: {kinds:?}"
    );
    // What was left out, and why, is in the journal.
    assert!(
        journal
            .iter()
            .any(|j| j.kind == "sweep" && j.message.contains("TOP500: its catalog is not fetched")),
        "{:?}",
        journal.iter().map(|j| &j.message).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn by_default_only_survivors_are_swept() {
    let (all, _) = swept_campaign(false).await;
    let swept: Vec<_> = all.iter().filter(|c| c.rationale.starts_with("sweep:")).collect();
    for c in &swept {
        assert_eq!(c.origin, "refinement");
        let parent = all.iter().find(|p| Some(&p.id) == c.parent_id.as_ref()).unwrap();
        assert!(
            matches!(
                parent.stage,
                Stage::Robust | Stage::Described | Stage::Shortlisted | Stage::Rejected
            ) && parent.reject_gate.as_deref() != Some("lint"),
            "only a candidate that passed the local gates is swept: {:?} {:?}",
            parent.stage,
            parent.reject_gate
        );
        assert_ne!(swept_settings(c).0, "TOP500");
    }
    assert!(!swept.is_empty(), "the survivors were swept");
    // Far fewer than one per setting per expression.
    let originals = all
        .iter()
        .filter(|c| !c.rationale.starts_with("sweep:") && c.origin != "refinement")
        .count();
    assert!(
        swept.len() < originals * 3,
        "{} swept of {originals}",
        swept.len()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_is_amended_as_a_new_version_with_its_reason() {
    let (_mock, _dir, session, store) = rig().await;
    let engine = Engine::new(
        store.clone(),
        session,
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mission = engine.plan_mission("").await.unwrap();
    let mut plan = MissionPlan::from_value(&store.mission(&mission).unwrap().plan).unwrap();
    plan.campaigns.truncate(1);
    plan.campaigns[0].spec.budget.sims = 6;
    plan.campaigns[0].spec.wave_size = 6;
    plan.campaigns[0].spec.refine.enabled = false;
    engine.edit_mission_plan(&mission, &plan).unwrap();
    engine.start_mission(&mission).unwrap();
    let id = store.campaigns(Some(&mission), false).unwrap().remove(0).id;
    let stop = AtomicBool::new(false);
    tokio::time::timeout(Duration::from_secs(60), engine.run_queued(&stop))
        .await
        .unwrap()
        .unwrap();
    let ran = store.campaign(&id).unwrap();
    assert!(ran.started_at.is_some());
    let mut spec = plan.campaigns[0].spec.clone();

    // Nothing changed: no new version, and no reason needed.
    assert_eq!(
        engine
            .amend_campaign(&id, &ran.name, &ran.objective, &spec, "")
            .unwrap(),
        1
    );
    // A change needs its reason.
    spec.budget.sims = 12;
    let err = engine
        .amend_campaign(&id, &ran.name, &ran.objective, &spec, " ")
        .unwrap_err();
    assert!(err.to_string().contains("say why"), "{err}");
    assert_eq!(
        engine
            .amend_campaign(&id, "Wider", "more simulations", &spec, "a wider search")
            .unwrap(),
        2
    );
    let c = store.campaign(&id).unwrap();
    assert_eq!((c.name.as_str(), c.spec_version), ("Wider", 2));
    assert_eq!(store.campaign_spec(&id).unwrap().spec["budget"]["sims"], 12);
    assert_eq!(
        store.campaign_spec_version(&id, 1).unwrap().spec["budget"]["sims"],
        6
    );
    let journal = store.journal_entries(Some(&id), None, 50).unwrap();
    assert!(journal.iter().any(|j| j.message.contains("a wider search")));

    // The kind stays; what the engine would refuse is refused; a running campaign is paused first.
    let mut other = spec.clone();
    other.kind = pw_auto::spec::CampaignKind::SuperAlpha;
    assert!(engine.amend_campaign(&id, "Wider", "", &other, "x").is_err());
    let mut broken = spec.clone();
    broken.budget.sims = 0;
    assert!(engine.amend_campaign(&id, "Wider", "", &broken, "x").is_err());
    store.set_campaign_status(&id, RunStatus::Running, None).unwrap();
    let err = engine.amend_campaign(&id, "Wider", "", &spec, "x").unwrap_err();
    assert!(err.to_string().contains("pause"), "{err}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spread_plan_gives_candidates_their_own_settings_in_turn() {
    let (mock, _dir, session, store) = rig().await;
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mission = engine
        .plan_mission("USA fundamental single field alphas")
        .await
        .unwrap();
    let mut plan = MissionPlan::from_value(&store.mission(&mission).unwrap().plan).unwrap();
    plan.campaigns.truncate(1);
    let spec = &mut plan.campaigns[0].spec;
    spec.settings.neutralization = "INDUSTRY".into();
    spec.budget.sims = 12;
    spec.wave_size = 4;
    spec.refine.enabled = false;
    spec.stop.max_waves_without_progress = 100;
    spec.stop.shortlist_target = 1_000;
    spec.settings_plan = pw_auto::allocate::SettingsPlan::Spread {
        universes: vec![],
        neutralizations: vec!["INDUSTRY".into(), "SUBINDUSTRY".into()],
        decays: vec![0, 4],
        truncations: vec![],
    };
    engine.edit_mission_plan(&mission, &plan).unwrap();
    engine.start_mission(&mission).unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    let stop = AtomicBool::new(false);
    tokio::time::timeout(Duration::from_secs(120), engine.run_campaign(&campaign.id, &stop))
        .await
        .expect("the campaign finishes")
        .unwrap();
    let all = store.candidates(&campaign.id, &[], None).unwrap();
    let kinds: HashSet<(String, i64)> = all
        .iter()
        .map(|c| {
            (
                c.settings["neutralization"].as_str().unwrap().to_string(),
                c.settings["decay"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(kinds.len(), 4, "every combination used: {kinds:?}");
    let hashes: HashSet<&str> = all.iter().map(|c| c.request_hash.as_str()).collect();
    assert_eq!(hashes.len(), all.len(), "no request twice");
    let done = store.campaign(&campaign.id).unwrap();
    assert_eq!(mock.simulations_started() as i64, done.sims_used);
    assert!(done.sims_used <= 12);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ladder_that_reaches_its_target_tries_it_in_other_settings() {
    let (_mock, _dir, session, store) = rig().await;
    untouched(&store, &["close", "volume", "returns"]);
    let mut requests = 0;
    pw_sync::catalog::sync_operators(&session, &store, None, &mut requests)
        .await
        .unwrap();
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mut spec = pw_auto::CampaignSpec {
        kind: pw_auto::CampaignKind::Ladder,
        fields: vec!["close".into()],
        ..pw_auto::CampaignSpec::default()
    };
    spec.scope.instrument_type = "EQUITY".into();
    spec.scope.region = "USA".into();
    spec.scope.universe = "TOP3000".into();
    spec.budget.sims = 300;
    spec.wave_size = 20;
    spec.use_ai = false;
    spec.refine.enabled = false;
    spec.stop.max_waves_without_progress = 1_000;
    spec.stop.shortlist_target = 1_000;
    spec.ladder.max_rungs = 0;
    // A target most results reach, as they are or negated.
    spec.ladder.target_sharpe = 0.3;
    spec.ladder.target_fitness = 0.1;
    spec.sweep.neutralizations = vec!["INDUSTRY".into(), "SECTOR".into()];
    // Nothing passes the funnel's local gates, so its own sweep of survivors never runs: what is
    // tried in other settings is the ladder's step after the target.
    spec.gates.min_sharpe = 99.0;
    let plan = MissionPlan {
        title: "Ladder".into(),
        campaigns: vec![pw_auto::PlannedCampaign {
            name: "close to a target, then other settings".into(),
            objective: "Reach the target, then try it elsewhere".into(),
            why: String::new(),
            spec,
        }],
        ..MissionPlan::default()
    };
    let mission = engine.mission_from_plan("Ladder sweep", &plan).unwrap();
    engine.start_mission(&mission).unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    let stop = AtomicBool::new(false);
    let outcome = tokio::time::timeout(Duration::from_secs(180), engine.run_campaign(&campaign.id, &stop))
        .await
        .expect("the ladder finishes")
        .unwrap();
    assert!(matches!(outcome, RunOutcome::Completed(_)), "{outcome:?}");
    let done = store.campaign(&campaign.id).unwrap();
    let reason = done.stop_reason.clone().unwrap_or_default();
    let all = store.candidates(&campaign.id, &[], None).unwrap();
    let swept: Vec<_> = all
        .iter()
        .filter(|c| c.rationale.starts_with("ladder sweep:"))
        .collect();
    assert!(reason.contains("target reached"), "{reason}");
    {
        assert!(
            !swept.is_empty(),
            "the result is tried in other settings: {reason}"
        );
        assert!(
            swept
                .iter()
                .all(|c| ["INDUSTRY", "SECTOR"].iter().any(|n| c.rationale.contains(n))),
            "{:?}",
            swept.iter().map(|c| c.rationale.as_str()).collect::<Vec<_>>()
        );
        assert!(
            reason.contains(" · ") && reason.contains("the best of the settings tried"),
            "the stop says where it is best: {reason}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_operator_ladder_runs_a_field_through_every_operator_then_wraps_the_best() {
    let (mock, _dir, session, store) = rig().await;
    untouched(&store, &["close", "volume", "returns"]);
    let mut requests = 0;
    pw_sync::catalog::sync_operators(&session, &store, None, &mut requests)
        .await
        .unwrap();
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mut spec = pw_auto::CampaignSpec {
        kind: pw_auto::CampaignKind::Ladder,
        // assets is crowded (2,000 researchers): the Ladder leaves it out.
        fields: vec!["close".into(), "assets".into()],
        ..pw_auto::CampaignSpec::default()
    };
    spec.scope.instrument_type = "EQUITY".into();
    spec.scope.region = "USA".into();
    spec.scope.universe = "TOP3000".into();
    spec.budget.sims = 200;
    spec.wave_size = 20;
    spec.use_ai = false;
    spec.refine.enabled = false;
    spec.stop.max_waves_without_progress = 1_000;
    spec.stop.shortlist_target = 1_000;
    spec.ladder.top_k = 2;
    spec.ladder.max_rungs = 1;
    spec.ladder.target_sharpe = 99.0;
    // Without fields, a ladder cannot start.
    let mut empty = spec.clone();
    empty.fields.clear();
    assert!(empty.problems().iter().any(|p| p.contains("fields")));
    let plan = MissionPlan {
        title: "Ladder".into(),
        campaigns: vec![pw_auto::PlannedCampaign {
            name: "close through every operator".into(),
            objective: "Run close through every operator, then wrap the best".into(),
            why: String::new(),
            spec,
        }],
        ..MissionPlan::default()
    };
    let mission = engine.mission_from_plan("Ladder on close", &plan).unwrap();
    engine.start_mission(&mission).unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    assert_eq!(campaign.kind, "ladder");
    let stop = AtomicBool::new(false);
    let outcome = tokio::time::timeout(Duration::from_secs(180), engine.run_campaign(&campaign.id, &stop))
        .await
        .expect("the ladder finishes")
        .unwrap();
    assert!(matches!(outcome, RunOutcome::Completed(_)), "{outcome:?}");
    let done = store.campaign(&campaign.id).unwrap();
    let reason = done.stop_reason.clone().unwrap_or_default();
    assert!(
        reason.contains("Operator Ladder") || reason.contains("budget"),
        "{reason}"
    );

    let all = store.candidates(&campaign.id, &[], None).unwrap();
    let rung = |c: &pw_store::campaigns::Candidate| pw_auto::ladder::rung_of(&c.arm);
    let zero: Vec<_> = all.iter().filter(|c| rung(c) == Some(0)).collect();
    let one: Vec<_> = all.iter().filter(|c| rung(c) == Some(1)).collect();
    // Rung 0: close through each operator in the forms its rule gives.
    assert!(zero.len() >= 10, "{}", zero.len());
    assert!(zero.iter().all(|c| c.expression.contains("close")));
    assert!(
        all.iter().all(|c| !c.expression.contains("assets")),
        "a crowded field is never used"
    );
    assert!(zero.iter().any(|c| c.expression.starts_with("ts_rank(close, ")));
    assert!(
        zero.iter()
            .any(|c| c.expression.starts_with("group_rank(close, subindustry"))
    );
    // Two inputs: the partner is a transformation of the same field, never another field.
    assert!(
        all.iter().all(|c| !c.expression.contains("volume")),
        "one field per alpha"
    );
    assert!(
        zero.iter()
            .any(|c| c.expression.starts_with("ts_corr(close, ts_delta(close, 1), ")),
        "{:?}",
        zero.iter().map(|c| c.expression.as_str()).collect::<Vec<_>>()
    );
    // Rung 1 wraps the best two of rung 0 (by fitness, then Sharpe) with every operator.
    assert!(!one.is_empty(), "rung 1 ran");
    let parents: HashSet<&str> = one.iter().filter_map(|c| c.parent_id.as_deref()).collect();
    assert!(parents.len() <= 2 && !parents.is_empty());
    for c in &one {
        let parent = all
            .iter()
            .find(|p| Some(p.id.as_str()) == c.parent_id.as_deref())
            .unwrap();
        assert_eq!(rung(parent), Some(0));
        assert!(
            c.expression.contains(parent.expression.as_str()),
            "{} wraps {}",
            c.expression,
            parent.expression
        );
    }
    // The journal names the rung, and why operators were left out.
    let journal = store.journal_entries(Some(&campaign.id), None, 500).unwrap();
    assert!(
        journal
            .iter()
            .any(|j| j.message.contains("Operator Ladder rung 0") && j.message.contains("left out")),
        "{:?}",
        journal.iter().map(|j| &j.message).collect::<Vec<_>>()
    );
    // Every simulation BRAIN ran belongs to one candidate; nothing twice.
    assert_eq!(mock.simulations_started() as i64, done.sims_used);
    let hashes: HashSet<&str> = all.iter().map(|c| c.request_hash.as_str()).collect();
    assert_eq!(hashes.len(), all.len());
}

/// Asked to keep climbing, a ladder that reaches its target wraps the best again instead of
/// stopping there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ladder_asked_to_keep_climbing_wraps_past_its_target() {
    let (_mock, _dir, session, store) = rig().await;
    untouched(&store, &["close", "volume", "returns"]);
    let mut requests = 0;
    pw_sync::catalog::sync_operators(&session, &store, None, &mut requests)
        .await
        .unwrap();
    let engine = Engine::new(
        store.clone(),
        session.clone(),
        Governor::new(GovernorConfig::default()),
        Arc::new(RuleCrew),
    );
    let mut spec = pw_auto::CampaignSpec {
        kind: pw_auto::CampaignKind::Ladder,
        fields: vec!["close".into()],
        ..pw_auto::CampaignSpec::default()
    };
    spec.scope.instrument_type = "EQUITY".into();
    spec.scope.region = "USA".into();
    spec.scope.universe = "TOP3000".into();
    spec.budget.sims = 200;
    spec.wave_size = 20;
    spec.use_ai = false;
    spec.refine.enabled = false;
    spec.stop.max_waves_without_progress = 1_000;
    spec.stop.shortlist_target = 1_000;
    spec.gates.min_sharpe = 99.0;
    spec.ladder.only = vec![
        "rank".into(),
        "ts_rank".into(),
        "ts_delta".into(),
        "zscore".into(),
    ];
    spec.ladder.top_k = 2;
    spec.ladder.max_rungs = 1;
    // A target most results reach: without keep_climbing the ladder would stop after rung 0.
    spec.ladder.target_sharpe = 0.3;
    spec.ladder.target_fitness = 0.1;
    spec.ladder.sweep_after = false;
    spec.ladder.keep_climbing = true;
    let plan = MissionPlan {
        title: "Ladder".into(),
        campaigns: vec![pw_auto::PlannedCampaign {
            name: "past the target".into(),
            objective: "Keep wrapping after the target".into(),
            why: String::new(),
            spec,
        }],
        ..MissionPlan::default()
    };
    let mission = engine.mission_from_plan("Ladder past the target", &plan).unwrap();
    engine.start_mission(&mission).unwrap();
    let campaign = store.campaigns(Some(&mission), false).unwrap().remove(0);
    let stop = AtomicBool::new(false);
    let outcome = tokio::time::timeout(Duration::from_secs(180), engine.run_campaign(&campaign.id, &stop))
        .await
        .expect("the ladder finishes")
        .unwrap();
    assert!(matches!(outcome, RunOutcome::Completed(_)), "{outcome:?}");
    let all = store.candidates(&campaign.id, &[], None).unwrap();
    assert!(
        all.iter().any(|c| pw_auto::ladder::rung_of(&c.arm) == Some(1)),
        "rung 1 ran although rung 0 reached the target: {:?}",
        store.campaign(&campaign.id).unwrap().stop_reason
    );
}
