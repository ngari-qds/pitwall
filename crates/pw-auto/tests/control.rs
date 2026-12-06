#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Pausing, resuming and cancelling a campaign from a task list reaches its queued simulations:
//! nothing of a paused campaign is sent, a resumed one continues, a cancelled one spends nothing more.

use pw_auto::engine::{CAMPAIGN_TASK, control_task};
use pw_store::campaigns::{NewCandidate, RunStatus, Stage};
use pw_store::ledger::{NewExpression, NewTrial, Origin, TrialKind};
use pw_store::tasks::{NewTask, TaskState};
use pw_store::{Store, now_ms};
use serde_json::json;

fn setup() -> (Store, String, String, String) {
    let store = Store::open_in_memory().unwrap();
    let campaign = store
        .create_campaign("Test", "objective", "regular", None, None, &json!({}), 1)
        .unwrap();
    let task = store
        .create_task(&NewTask {
            kind: CAMPAIGN_TASK.into(),
            title: "Campaign: Test".into(),
            subject_id: Some(campaign.clone()),
            ..NewTask::default()
        })
        .unwrap();
    store.set_campaign_task(&campaign, &task).unwrap();
    store
        .set_campaign_status(&campaign, RunStatus::Running, None)
        .unwrap();
    let mut trials = Vec::new();
    for i in 0..3 {
        let e = store
            .intern_expression(&NewExpression {
                canonical_hash: format!("h{i}"),
                family_hash: "f".into(),
                canonical_text: format!("(rank x{i})"),
                source_text: format!("rank(x{i})"),
                ..NewExpression::default()
            })
            .unwrap();
        let t = store
            .record_trial(&NewTrial {
                hypothesis_id: None,
                expression_id: e,
                settings_json: "{}".into(),
                request_hash: format!("r{i}"),
                kind: TrialKind::Selection,
                origin: Origin::Auto,
                parent_trial_id: None,
                negation_of: None,
                capsule: json!({}),
            })
            .unwrap();
        let (cand, _) = store
            .add_candidate(&NewCandidate {
                campaign_id: campaign.clone(),
                spec_version: 1,
                wave: 1,
                arm: "a".into(),
                expression: format!("rank(x{i})"),
                request_hash: format!("r{i}"),
                rationale: String::new(),
                origin: "generator".into(),
                ..NewCandidate::default()
            })
            .unwrap();
        store.set_candidate_stage(&cand, Stage::Queued, None).unwrap();
        store.label_trial(&t, &campaign, "Test", Some(&cand)).unwrap();
        trials.push(t);
    }
    let job = store.enqueue("k", &trials, &json!([]), 0).unwrap();
    (store, campaign, task, job)
}

#[test]
fn a_paused_campaign_sends_nothing_and_a_cancelled_one_spends_nothing() {
    let (store, campaign, task, job) = setup();
    assert_eq!(store.queue_counts().unwrap().sims_queued, 3);

    control_task(&store, &task, "pause", None).unwrap();
    assert_eq!(store.task(&task).unwrap().state, TaskState::Paused);
    assert_eq!(store.campaign(&campaign).unwrap().status, RunStatus::Paused);
    let c = store.queue_counts().unwrap();
    assert_eq!((c.sims_queued, c.sims_held), (0, 3), "held, not waiting");
    assert!(
        store.claim_next(now_ms() + 86_400_000).unwrap().is_none(),
        "nothing of a paused campaign is sent"
    );

    control_task(&store, &task, "resume", None).unwrap();
    assert_eq!(store.campaign(&campaign).unwrap().status, RunStatus::Running);
    assert_eq!(store.queue_counts().unwrap().sims_queued, 3);

    control_task(&store, &task, "cancel", None).unwrap();
    assert_eq!(store.job(&job).unwrap().state, "cancelled");
    let c = store.queue_counts().unwrap();
    assert_eq!(
        (c.sims_queued, c.sims_held, c.sims_running),
        (0, 0, 0),
        "zero, not a stale number"
    );
    assert_eq!(store.campaign(&campaign).unwrap().status, RunStatus::Stopped);
    assert!(
        store
            .candidates(&campaign, &[Stage::Queued], None)
            .unwrap()
            .is_empty(),
        "candidates closed"
    );
    assert!(store.claim_next(now_ms() + 86_400_000).unwrap().is_none());
}

#[test]
fn stop_following_a_running_job_frees_the_count() {
    let (store, _campaign, _task, job) = setup();
    let now = now_ms();
    store.claim_next(now).unwrap().unwrap();
    store
        .mark_sent(&job, "https://api.example/simulations/S1", now)
        .unwrap();
    assert_eq!(store.queue_counts().unwrap().sims_running, 3);
    assert!(
        store.cancel_job(&job).is_err(),
        "a plain cancel cannot reach a running job"
    );
    store.abandon_job(&job).unwrap();
    assert_eq!(store.queue_counts().unwrap().sims_running, 0);
    assert!(store.abandon_job(&job).is_err());
}
