#![allow(clippy::unwrap_used, clippy::expect_used)]

use pw_brain::Alpha;
use pw_store::alphas::{AlphaFilter, AlphaOrder, CodeHashes, CorrelationMethod};
use pw_store::catalog::{DatasetRow, FieldRow, OperatorRow, ScopeKey};
use pw_store::ledger::{
    HypothesisDraft, HypothesisStatus, NewExpression, NewTrial, Origin, TrialKind, TrialState,
};
use pw_store::oplog::ApiCall;
use pw_store::{Store, StoreError, now_ms};
use serde_json::json;

fn store() -> (tempfile::TempDir, std::path::PathBuf, Store) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pitwall.db");
    let s = Store::open(&path).unwrap();
    (dir, path, s)
}

fn draft() -> HypothesisDraft {
    HypothesisDraft {
        title: "Post-earnings drift in small caps".into(),
        idea: "Prices under-react to earnings surprises".into(),
        mechanism: "Limited attention; slow institutional rebalancing".into(),
        counterparty: "Inattentive retail holders".into(),
        expected_sign: Some(1),
        scope: vec!["USA·1".into()],
        kill_criteria: "IS Sharpe < 1.0 after 30 sims, or sign flips across halves".into(),
        budget_sims: Some(40),
        ..HypothesisDraft::default()
    }
}

fn expr(hash: &str, family: &str) -> NewExpression {
    NewExpression {
        canonical_hash: hash.into(),
        family_hash: family.into(),
        canonical_text: format!("(rank {hash})"),
        source_text: format!("rank({hash})"),
        fields: vec!["close".into()],
        operators: vec!["rank".into()],
        operator_count: 1,
        field_count: 1,
        flags: json!({}),
        ..NewExpression::default()
    }
}

fn trial(hypothesis: Option<&str>, expression_id: &str, request: &str) -> NewTrial {
    NewTrial {
        hypothesis_id: hypothesis.map(str::to_string),
        expression_id: expression_id.into(),
        settings_json: r#"{"region":"USA"}"#.into(),
        request_hash: request.into(),
        kind: TrialKind::Selection,
        origin: Origin::Human,
        parent_trial_id: None,
        negation_of: None,
        capsule: json!({"app": "test"}),
    }
}

fn raw(path: &std::path::Path) -> rusqlite::Connection {
    let c = rusqlite::Connection::open(path).unwrap();
    c.pragma_update(None, "foreign_keys", "ON").unwrap();
    c
}

// ── Ledger ───────────────────────────────────────────────────────────────────────────────────────

#[test]
fn a_sealed_hypothesis_cannot_be_rewritten() {
    let (_d, path, s) = store();
    let id = s
        .create_hypothesis(&HypothesisDraft {
            title: "Draft".into(),
            ..HypothesisDraft::default()
        })
        .unwrap();
    let err = s.seal_hypothesis(&id, "ready").unwrap_err();
    assert!(matches!(err, StoreError::Invalid(m) if m.contains("mechanism") && m.contains("budget")));

    s.update_hypothesis(&id, &draft()).unwrap();
    s.seal_hypothesis(&id, "pre-registered").unwrap();
    let h = s.hypothesis(&id).unwrap();
    assert_eq!(h.status, HypothesisStatus::Active);
    assert!(h.sealed_at.is_some());

    let mut edited = draft();
    edited.kill_criteria = "never mind".into();
    assert!(matches!(
        s.update_hypothesis(&id, &edited),
        Err(StoreError::Refused(_))
    ));
    assert!(matches!(s.delete_hypothesis(&id), Err(StoreError::Refused(_))));

    // Not even raw SQL gets around it.
    let c = raw(&path);
    assert!(
        c.execute("UPDATE hypothesis SET budget_sims = 9999 WHERE id = ?1", [&id])
            .is_err()
    );
    assert!(c.execute("DELETE FROM hypothesis WHERE id = ?1", [&id]).is_err());
    assert_eq!(s.hypothesis(&id).unwrap().draft.budget_sims, Some(40));
}

#[test]
fn drafts_can_be_edited_and_deleted() {
    let (_d, _p, s) = store();
    let id = s.create_hypothesis(&draft()).unwrap();
    let mut d = draft();
    d.budget_sims = Some(25);
    s.update_hypothesis(&id, &d).unwrap();
    assert_eq!(s.hypothesis(&id).unwrap().draft.budget_sims, Some(25));
    assert_eq!(s.hypotheses().unwrap().len(), 1);
    s.delete_hypothesis(&id).unwrap();
    assert!(matches!(s.hypothesis(&id), Err(StoreError::NotFound(_))));
    assert!(
        s.create_hypothesis(&HypothesisDraft::default()).is_err(),
        "title is required"
    );
}

#[test]
fn trials_after_unsealing_are_marked_and_unsealing_happens_once() {
    let (_d, _p, s) = store();
    let h = s.create_hypothesis(&draft()).unwrap();
    assert!(matches!(
        s.unseal_hypothesis(&h, "peek"),
        Err(StoreError::Refused(_))
    ));
    s.seal_hypothesis(&h, "go").unwrap();
    let e = s.intern_expression(&expr("aaa", "fam")).unwrap();

    let before = s.record_trial(&trial(Some(&h), &e, "r1")).unwrap();
    s.unseal_hypothesis(&h, "looking at 2021–2023").unwrap();
    let after = s.record_trial(&trial(Some(&h), &e, "r2")).unwrap();
    assert!(!s.trial(&before).unwrap().post_unseal);
    assert!(s.trial(&after).unwrap().post_unseal);
    assert!(matches!(
        s.unseal_hypothesis(&h, "again"),
        Err(StoreError::Refused(_))
    ));
    assert_eq!(
        s.decisions(&h).unwrap().len(),
        2,
        "a refused unseal records nothing"
    );

    let kinds: Vec<String> = s.decisions(&h).unwrap().into_iter().map(|d| d.kind).collect();
    assert_eq!(kinds, ["seal", "unseal"]);
}

#[test]
fn unsealing_twice_is_refused_by_the_database_even_with_the_same_timestamp() {
    let (_d, path, s) = store();
    let h = s.create_hypothesis(&draft()).unwrap();
    s.seal_hypothesis(&h, "go").unwrap();
    s.unseal_hypothesis(&h, "look").unwrap();
    let c = raw(&path);
    assert!(
        c.execute(
            "UPDATE hypothesis SET unsealed_at = unsealed_at WHERE id = ?1",
            [&h]
        )
        .is_err()
    );
    assert!(
        c.execute("UPDATE hypothesis SET unsealed_at = NULL WHERE id = ?1", [&h])
            .is_err()
    );
    // Unrelated updates still work.
    s.set_hypothesis_status(&h, HypothesisStatus::Parked, "waiting for more data", &[])
        .unwrap();
}

#[test]
fn trials_and_decisions_are_permanent() {
    let (_d, path, s) = store();
    let h = s.create_hypothesis(&draft()).unwrap();
    s.seal_hypothesis(&h, "go").unwrap();
    let e = s.intern_expression(&expr("aaa", "fam")).unwrap();
    let t = s.record_trial(&trial(Some(&h), &e, "r1")).unwrap();
    s.set_hypothesis_status(
        &h,
        HypothesisStatus::Killed,
        "sign flipped across halves",
        std::slice::from_ref(&t),
    )
    .unwrap();
    assert_eq!(s.hypothesis(&h).unwrap().status, HypothesisStatus::Killed);
    assert!(
        s.set_hypothesis_status(&h, HypothesisStatus::Parked, "  ", &[])
            .is_err()
    );

    let c = raw(&path);
    assert!(c.execute("DELETE FROM trial WHERE id = ?1", [&t]).is_err());
    assert!(
        c.execute("UPDATE trial SET request_hash = 'other' WHERE id = ?1", [&t])
            .is_err()
    );
    assert!(
        c.execute("UPDATE decision SET rationale = 'rewritten'", [])
            .is_err()
    );
    assert!(c.execute("DELETE FROM decision", []).is_err());
    // Lifecycle fields may still move.
    s.set_trial_state(&t, TrialState::Done, Some("sim1"), Some("ALPHA1"), None)
        .unwrap();
    assert_eq!(s.trial(&t).unwrap().alpha_id.as_deref(), Some("ALPHA1"));
}

#[test]
fn expressions_are_interned_by_semantic_hash() {
    let (_d, _p, s) = store();
    let a = s.intern_expression(&expr("h1", "fam")).unwrap();
    let mut same = expr("h1", "fam");
    same.source_text = "rank( h1 )".into();
    assert_eq!(s.intern_expression(&same).unwrap(), a);
    assert_ne!(s.intern_expression(&expr("h2", "fam")).unwrap(), a);
}

#[test]
fn trial_counts_cover_hypotheses_and_families() {
    let (_d, _p, s) = store();
    let h = s.create_hypothesis(&draft()).unwrap();
    s.seal_hypothesis(&h, "go").unwrap();
    let e1 = s.intern_expression(&expr("h1", "famA")).unwrap();
    let e2 = s.intern_expression(&expr("h2", "famA")).unwrap();
    let e3 = s.intern_expression(&expr("h3", "famB")).unwrap();
    let ids: Vec<String> = [(&e1, "r1"), (&e2, "r2"), (&e3, "r3")]
        .into_iter()
        .map(|(e, r)| s.record_trial(&trial(Some(&h), e, r)).unwrap())
        .collect();
    let planned = s.record_trial(&trial(Some(&h), &e1, "r4")).unwrap();
    for id in &ids {
        s.enqueue("USA", std::slice::from_ref(id), &json!({}), 0).unwrap();
    }
    s.set_trial_state(&ids[0], TrialState::Done, None, Some("A1"), None)
        .unwrap();

    let hc = s.hypothesis_trial_counts(&h).unwrap();
    assert_eq!(
        (hc.total, hc.selection, hc.done),
        (3, 3, 1),
        "the planned trial never ran"
    );
    assert_eq!(s.family_trial_counts("famA").unwrap().total, 2);
    assert_eq!(s.family_trial_counts("famB").unwrap().total, 1);
    assert_eq!(s.trials_for_request("r1").unwrap().len(), 1);
    assert_eq!(s.trials_for_hypothesis(&h).unwrap().len(), 4);
    assert_eq!(s.trial(&planned).unwrap().state, "planned");
}

#[test]
fn notes_are_searchable() {
    let (_d, _p, s) = store();
    let n = s
        .add_note(
            None,
            Some("ALPHA1"),
            "Drift is stronger after **negative** surprises",
        )
        .unwrap();
    s.add_note(None, None, "Unrelated thought about liquidity")
        .unwrap();
    let hits = s.search_notes("negat surpris", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0, n);
    assert!(hits[0].1.contains('['));
    assert!(s.search_notes("\"; DROP TABLE note; --", 10).unwrap().is_empty());
}

// ── Queue journal ────────────────────────────────────────────────────────────────────────────────

fn queued_job(s: &Store) -> (String, String) {
    let e = s.intern_expression(&expr("h1", "fam")).unwrap();
    let t = s.record_trial(&trial(None, &e, "r1")).unwrap();
    let job = s
        .enqueue(
            "EQUITY|USA|1|FASTEXPR",
            std::slice::from_ref(&t),
            &json!({"type": "REGULAR"}),
            5,
        )
        .unwrap();
    (job, t)
}

#[test]
fn dispatch_reserves_scope_specific_slots_within_the_shared_account_cap() {
    let (_d, _p, store) = store();
    store.set_concurrency_limit(8).unwrap();
    let enqueue = |kind: &str, region: &str, key: &str, priority| {
        let expression = store.intern_expression(&expr(key, "fam")).unwrap();
        let trial = store.record_trial(&trial(None, &expression, key)).unwrap();
        store.enqueue(&format!("{kind}|EQUITY|{region}|1|FASTEXPR"), &[trial], &json!({}), priority).unwrap()
    };
    let take = || store.claim_next_for_dispatch(now_ms()).unwrap().map(|job| job.id);
    let finish = |job: &str| {
        store.mark_sent(job, "https://api.example/simulations/S1", now_ms()).unwrap();
        store.finish_job(job).unwrap();
    };

    let global = enqueue("Super", "GLB", "global", 100);
    let second_global = enqueue("Super", "GLB", "global2", 99);
    let usa = enqueue("Super", "USA", "super-usa", 98);
    let eur = enqueue("Super", "EUR", "super-eur", 97);
    let asi = enqueue("Super", "ASI", "super-asi", 96);
    assert_eq!(take(), Some(global.clone()));
    assert_eq!(take(), Some(usa.clone()));
    assert_eq!(take(), None, "one GLB can coexist with only one regional SuperAlpha");
    assert_eq!(store.concurrency().unwrap().global_super_in_flight, 1);

    finish(&global);
    assert_eq!(take(), Some(second_global.clone()));
    // With the next GLB finished, regional SuperAlphas can use three slots.
    finish(&second_global);
    assert_eq!(take(), Some(eur.clone()));
    let waiting_global = enqueue("Super", "GLB", "global3", 100);
    assert_eq!(take(), Some(asi));
    assert_eq!(take(), None, "GLB waits while at least two regional SuperAlphas run");
    assert_eq!(store.concurrency().unwrap().super_in_flight, 3);

    for index in 0..2 {
        let job = enqueue("Regular", "ALL", &format!("all{index}"), 50);
        assert_eq!(take(), Some(job));
    }
    let waiting_all = enqueue("Regular", "ALL", "all2", 50);
    for index in 0..3 {
        let job = enqueue("Regular", "USA", &format!("usa{index}"), 10);
        assert_eq!(take(), Some(job));
    }
    let waiting_regular = enqueue("Regular", "USA", "usa3", 10);
    assert_eq!(take(), None);
    let usage = store.concurrency().unwrap();
    assert_eq!((usage.in_flight, usage.super_in_flight, usage.agnostic_in_flight), (8, 3, 2));
    for job in [waiting_all, waiting_global, waiting_regular] {
        assert_eq!(store.job(&job).unwrap().state, "queued");
    }
}

#[test]
fn a_job_goes_through_its_lifecycle() {
    let (_d, _p, s) = store();
    let (job, t) = queued_job(&s);
    assert_eq!(s.trial(&t).unwrap().state, "queued");
    assert!(
        s.enqueue("x", std::slice::from_ref(&t), &json!({}), 0).is_err(),
        "already queued"
    );

    let now = now_ms();
    let claimed = s.claim_next(now).unwrap().unwrap();
    assert_eq!(
        (claimed.id.as_str(), claimed.state.as_str(), claimed.attempts),
        (job.as_str(), "sending", 1)
    );
    assert!(s.claim_next(now).unwrap().is_none());

    s.mark_sent(&job, "https://api.example/simulations/S1", now + 2_000)
        .unwrap();
    assert_eq!(s.trial(&t).unwrap().state, "running");
    // Polling again keeps when it was sent: how long it has been with BRAIN.
    let sent_at = s.job(&job).unwrap().updated_at;
    std::thread::sleep(std::time::Duration::from_millis(5));
    s.reschedule_poll(&job, now + 2_000).unwrap();
    assert_eq!(s.job(&job).unwrap().updated_at, sent_at);
    assert!(s.due_polls(now).unwrap().is_empty());
    assert_eq!(s.due_polls(now + 2_000).unwrap().len(), 1);
    assert_eq!(s.next_wakeup().unwrap(), Some(now + 2_000));

    // A sent simulation can neither be cancelled nor put back in the queue.
    assert!(matches!(s.cancel_job(&job), Err(StoreError::Refused(_))));
    assert!(matches!(
        s.fail_job(&job, "503", Some(now)),
        Err(StoreError::Refused(_))
    ));

    s.finish_job(&job).unwrap();
    assert_eq!(s.job(&job).unwrap().state, "done");
    assert_eq!(s.queue_counts().unwrap().done, 1);
}

#[test]
fn a_rejected_post_is_retried_later() {
    let (_d, _p, s) = store();
    let (job, t) = queued_job(&s);
    let now = now_ms();
    s.claim_next(now).unwrap().unwrap();
    s.fail_job(&job, "429 rate limited", Some(now + 60_000)).unwrap();
    assert_eq!(s.trial(&t).unwrap().state, "queued");
    assert!(s.claim_next(now).unwrap().is_none(), "backoff respected");
    let again = s.claim_next(now + 60_000).unwrap().unwrap();
    assert_eq!(again.attempts, 2);
    s.fail_job(&job, "validation error", None).unwrap();
    assert_eq!(s.trial(&t).unwrap().state, "failed");
}

#[test]
fn a_crash_mid_send_orphans_the_job_instead_of_resending() {
    let (_d, path, s) = store();
    let (job, _t) = queued_job(&s);
    let e2 = s.intern_expression(&expr("h2", "fam")).unwrap();
    let t2 = s.record_trial(&trial(None, &e2, "r2")).unwrap();
    let polling = s.enqueue("k", std::slice::from_ref(&t2), &json!({}), 0).unwrap();

    let now = now_ms();
    // Claim order follows priority: `job` (5) before `polling` (0).
    assert_eq!(s.claim_next(now).unwrap().unwrap().id, job);
    assert_eq!(s.claim_next(now).unwrap().unwrap().id, polling);
    s.mark_sent(&polling, "https://api.example/simulations/S2", now)
        .unwrap();
    drop(s); // crash while `job` was being sent

    let s = Store::open(&path).unwrap();
    // Right after the crash the send may still belong to a live process: left alone.
    assert!(s.recover().unwrap().orphaned.is_empty());
    assert!(s.claim_next(now).unwrap().is_none());
    // Once a send would have finished, it is an orphan.
    assert_eq!(
        s.orphan_stale_sends(now + pw_store::queue::SEND_TIMEOUT_MS + 1)
            .unwrap(),
        1
    );
    let rec = s.recover().unwrap();
    assert_eq!(
        rec.orphaned.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(),
        [job.as_str()]
    );
    assert_eq!(
        rec.resumed.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(),
        [polling.as_str()]
    );
    assert!(
        s.claim_next(now).unwrap().is_none(),
        "an orphan is never re-sent automatically"
    );

    // The reconciler found nothing at BRAIN, so it is safe to send again.
    s.requeue_orphan(&job).unwrap();
    assert_eq!(s.claim_next(now).unwrap().unwrap().id, job);
}

#[test]
fn a_reconciled_orphan_takes_the_alphas_found_and_is_never_resent() {
    let (_d, _p, s) = store();
    let e = s.intern_expression(&expr("h1", "fam")).unwrap();
    let e2 = s.intern_expression(&expr("h2", "fam")).unwrap();
    let t1 = s.record_trial(&trial(None, &e, "r1")).unwrap();
    let t2 = s.record_trial(&trial(None, &e2, "r2")).unwrap();
    let job = s.enqueue("k", &[t1.clone(), t2.clone()], &json!([]), 0).unwrap();
    let now = now_ms();
    s.claim_next(now).unwrap().unwrap();
    s.orphan_stale_sends(now + pw_store::queue::SEND_TIMEOUT_MS + 1)
        .unwrap();
    s.defer_orphan(&job, now + 60_000).unwrap();
    assert_eq!(s.job(&job).unwrap().not_before, now + 60_000);
    s.resolve_orphan(&job, &[(t1.clone(), Some("A1".into())), (t2.clone(), None)])
        .unwrap();
    assert_eq!(s.job(&job).unwrap().state, "done");
    let one = s.trial(&t1).unwrap();
    assert_eq!(
        (one.state.as_str(), one.alpha_id.as_deref()),
        ("done", Some("A1"))
    );
    assert_eq!(s.trial(&t2).unwrap().state, "failed");
    assert!(s.resolve_orphan(&job, &[]).is_err(), "only once");
    assert!(
        s.claim_next(now + 3_600_000).unwrap().is_none(),
        "nothing is resent"
    );
}

#[test]
fn queued_jobs_can_be_cancelled() {
    let (_d, _p, s) = store();
    let (job, t) = queued_job(&s);
    s.cancel_job(&job).unwrap();
    assert_eq!(s.trial(&t).unwrap().state, "cancelled");
    assert!(s.claim_next(now_ms()).unwrap().is_none());
}

#[test]
fn queued_simulations_are_cancelled_together_by_source_or_choice() {
    let (_d, _p, s) = store();
    let mut jobs = Vec::new();
    for (i, label) in ["", "invent · nesting", "invent · logic", "invent · arithmetic"]
        .iter()
        .enumerate()
    {
        let e = s.intern_expression(&expr(&format!("h{i}"), "fam")).unwrap();
        let mut nt = trial(None, &e, &format!("r{i}"));
        if !label.is_empty() {
            nt.capsule = json!({ "label": label });
        }
        let t = s.record_trial(&nt).unwrap();
        let job = s.enqueue("k", std::slice::from_ref(&t), &json!({}), 0).unwrap();
        jobs.push((job, t));
    }
    // The last invent simulation is with BRAIN already: it is left alone.
    let sent = s.claim_next(now_ms()).unwrap().unwrap();
    let sent_trial = jobs.iter().find(|(j, _)| *j == sent.id).unwrap().1.clone();
    let invent_queued = jobs.iter().skip(1).filter(|(j, _)| *j != sent.id).count();

    assert_eq!(s.cancel_queued(Some("invent"), &[]).unwrap(), invent_queued);
    assert_eq!(s.trial(&sent_trial).unwrap().state, "queued");
    let workbench = &jobs[0].1;
    if *workbench != sent_trial {
        assert_eq!(
            s.trial(workbench).unwrap().state,
            "queued",
            "another source stays"
        );
        assert_eq!(s.cancel_queued(None, std::slice::from_ref(workbench)).unwrap(), 1);
        assert_eq!(s.trial(workbench).unwrap().state, "cancelled");
    }
    assert_eq!(s.cancel_queued(None, &[]).unwrap(), 0, "nothing left to cancel");
}

// ── Alphas ───────────────────────────────────────────────────────────────────────────────────────

fn alpha(id: &str, code: &str, sharpe: f64, created: &str) -> Alpha {
    serde_json::from_value(json!({
        "id": id,
        "type": "REGULAR",
        "status": "UNSUBMITTED",
        "dateCreated": created,
        "tags": ["pead"],
        "settings": {
            "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000", "delay": 1, "decay": 4,
            "neutralization": "SUBINDUSTRY", "truncation": 0.08, "pasteurization": "ON",
            "unitHandling": "VERIFY", "nanHandling": "OFF", "language": "FASTEXPR", "visualization": false
        },
        "regular": {"code": code},
        "is": {"sharpe": sharpe, "fitness": sharpe * 0.8, "turnover": 0.21, "returns": 0.09,
               "checks": [{"name": "LOW_SHARPE", "result": "PASS", "limit": 1.25, "value": sharpe}]},
        "os": {"startDate": "2024-01-01"},
        "unknownFutureField": {"kept": true}
    }))
    .unwrap()
}

fn hashes(c: &str, f: &str) -> Option<CodeHashes> {
    Some(CodeHashes {
        canonical_hash: c.into(),
        family_hash: f.into(),
    })
}

#[test]
fn repair_inbox_hides_trust_failures_but_counts_the_saved_checks_on_visible_rows() {
    let (_dir, _path, store) = store();
    for (id, checks) in [
        ("repairable", json!([{"name": "LOW_SHARPE", "result": "FAIL"}, {"name": "CHECKING", "result": "PENDING"}])),
        ("untrusted", json!([{"name": "LOW_SHARPE", "result": "FAIL"}, {"name": "NOT_TRUSTED", "result": "FAIL"}])),
        ("pass", json!([{"name": "LOW_SHARPE", "result": "PASS"}])),
        ("weak", json!([{"name": "LOW_SHARPE", "result": "FAIL"}])),
        ("outlier", json!([{"name": "LOW_TURNOVER", "result": "FAIL"}])),
        ("flat", json!([{"name": "LOW_2Y_SHARPE", "result": "WARNING", "value": 0.0}])),
    ] {
        store.upsert_alpha(&alpha(id, "rank(close)", match id { "weak" => 0.5, "outlier" => 20.0, _ => 1.6 }, "2026-01-04T00:00:00Z"), None).unwrap();
        let checks: Vec<pw_brain::Check> = serde_json::from_value(checks).unwrap();
        store.put_checks(id, &checks).unwrap();
    }
    let default = store.repair_inbox().unwrap();
    assert_eq!(default.len(), 1);
    assert_eq!((&*default[0].0, default[0].1), ("repairable", 1));
    assert!(!store.repair_eligible("untrusted").unwrap());
    assert!(!store.repair_eligible("weak").unwrap());
    assert!(!store.repair_eligible("outlier").unwrap());
    assert!(!store.repair_eligible("flat").unwrap());
    assert_eq!(store.failed_check_counts(&["pass".into(), "untrusted".into()]).unwrap(), [("untrusted".into(), 2)]);
}

#[test]
fn alphas_mirror_brain_and_filter_in_sql() {
    let (_d, _p, s) = store();
    s.upsert_alphas(&[
        (
            alpha("A1", "rank(close)", 1.9, "2026-01-02T00:00:00Z"),
            hashes("c1", "famA"),
        ),
        (
            alpha("A2", "rank(ts_mean(close, 5))", 1.1, "2026-01-03T00:00:00Z"),
            hashes("c2", "famA"),
        ),
        (
            alpha("A3", "rank(fnd6_x)", 0.4, "2026-01-04T00:00:00Z"),
            hashes("c3", "famB"),
        ),
    ])
    .unwrap();
    assert_eq!(s.alpha_count().unwrap(), 3);

    let a1 = s.alpha("A1").unwrap();
    assert_eq!(
        a1.extra.get("unknownFutureField"),
        Some(&json!({"kept": true})),
        "raw JSON round-trips"
    );
    assert_eq!(a1.os_start_date(), Some("2024-01-01"));

    let newest = s.alphas(&AlphaFilter::default()).unwrap();
    assert_eq!(
        newest.iter().map(|a| a.alpha_id.as_str()).collect::<Vec<_>>(),
        ["A3", "A2", "A1"]
    );
    assert_eq!(newest[0].tags, ["pead"]);

    let good = s
        .alphas(&AlphaFilter {
            min_sharpe: Some(1.0),
            order: AlphaOrder::SharpeDesc,
            ..AlphaFilter::default()
        })
        .unwrap();
    assert_eq!(
        good.iter().map(|a| a.alpha_id.as_str()).collect::<Vec<_>>(),
        ["A1", "A2"]
    );
    assert!((good[0].is.unwrap().fitness.unwrap() - 1.52).abs() < 1e-12);

    let by_code = s
        .alphas(&AlphaFilter {
            code_contains: Some("fnd6_".into()),
            ..AlphaFilter::default()
        })
        .unwrap();
    assert_eq!(by_code.len(), 1, "`_` is matched literally");
    let usa = s
        .alphas(&AlphaFilter {
            region: Some("USA".into()),
            delay: Some(1),
            limit: Some(2),
            ..AlphaFilter::default()
        })
        .unwrap();
    assert_eq!(usa.len(), 2);
    // The count ignores the page: every match, and the next page continues after the first.
    let filter = AlphaFilter {
        region: Some("USA".into()),
        limit: Some(2),
        ..AlphaFilter::default()
    };
    assert_eq!(s.alphas_matching(&filter).unwrap(), 3);
    let next = s
        .alphas(&AlphaFilter {
            offset: Some(2),
            ..filter.clone()
        })
        .unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(
        s.alphas_matching(&AlphaFilter {
            min_sharpe: Some(1.0),
            ..AlphaFilter::default()
        })
        .unwrap(),
        2
    );

    let mut fam = s.family_is_sharpes("famA").unwrap();
    fam.sort_by(f64::total_cmp);
    assert_eq!(fam, [1.1, 1.9]);
    assert_eq!(s.alphas_with_canonical_hash("c3").unwrap(), ["A3"]);

    // A re-sync without hashes keeps the ones computed earlier.
    s.upsert_alpha(&alpha("A3", "rank(fnd6_x)", 0.5, "2026-01-04T00:00:00Z"), None)
        .unwrap();
    assert_eq!(s.alphas_with_canonical_hash("c3").unwrap(), ["A3"]);
}

#[test]
fn correlations_are_stored_once_per_pair() {
    let (_d, _p, s) = store();
    s.put_correlation("B", "A", CorrelationMethod::Local4y, 0.42, Some("2026-10-01"))
        .unwrap();
    s.put_correlation("A", "B", CorrelationMethod::Local4y, 0.45, Some("2026-10-02"))
        .unwrap();
    s.put_correlation("A", "C", CorrelationMethod::ApiSelf, -0.7, None)
        .unwrap();
    let of_a = s.correlations_of("A").unwrap();
    assert_eq!(
        of_a,
        [
            ("C".into(), "api_self".into(), -0.7),
            ("B".into(), "local_4y".into(), 0.45)
        ]
    );
    assert!(
        s.put_correlation("A", "A", CorrelationMethod::Local4y, 1.0, None)
            .is_err()
    );
    assert!(
        s.put_correlation("A", "D", CorrelationMethod::Local4y, 1.5, None)
            .is_err()
    );
}

// ── Catalog ──────────────────────────────────────────────────────────────────────────────────────

/// A field id typed VECTOR in one region's listing and MATRIX in another keeps each scope's type
/// (the last sync no longer decides for every scope), and a correction of the field or of its
/// whole dataset wins everywhere; a learned one never replaces yours.
#[test]
fn field_types_follow_each_scope_and_corrections_win() {
    let (_d, _p, s) = store();
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let glb = ScopeKey::new("EQUITY", "GLB", 1, "TOP3000");
    let row = |id: &str, kind: &str| {
        FieldRow::from_brain(
            &json!({"id": id, "dataset": {"id": "fundamental90"}, "type": kind, "coverage": 0.9}),
        )
        .unwrap()
    };
    s.upsert_fields(
        &usa,
        &[row("fnd90_sales", "MATRIX"), row("fnd90_assets", "MATRIX")],
    )
    .unwrap();
    s.upsert_fields(
        &glb,
        &[row("fnd90_sales", "VECTOR"), row("fnd90_assets", "VECTOR")],
    )
    .unwrap();
    let kind = |scope: &ScopeKey, id: &str| {
        s.field_pool(scope)
            .unwrap()
            .into_iter()
            .find(|f| f.id == id)
            .unwrap()
            .kind
    };
    assert_eq!(
        kind(&usa, "fnd90_sales"),
        "MATRIX",
        "USA's listing, not the last sync's"
    );
    assert_eq!(kind(&glb, "fnd90_sales"), "VECTOR");
    assert_eq!(s.fields_in_scope(&usa).unwrap()[0].1, "MATRIX");

    // The whole dataset treated as matrix, in every scope; a group field would keep its type.
    s.set_kind_correction("dataset:fundamental90", Some("matrix"), "you", None)
        .unwrap();
    assert_eq!(kind(&glb, "fnd90_sales"), "MATRIX");
    assert_eq!(kind(&glb, "fnd90_assets"), "MATRIX");
    // One field set back to vector: the field's own correction wins over its dataset's.
    s.set_kind_correction(
        "field:fnd90_assets",
        Some("VECTOR"),
        "you",
        Some("checked on BRAIN"),
    )
    .unwrap();
    assert_eq!(kind(&usa, "fnd90_assets"), "VECTOR");
    // A learned correction does not replace yours.
    s.set_kind_correction("field:fnd90_assets", Some("MATRIX"), "learned", None)
        .unwrap();
    assert_eq!(kind(&usa, "fnd90_assets"), "VECTOR");
    assert_eq!(s.kind_corrections().unwrap().len(), 2);
    let (dataset, listed) = s.listed_kinds("fnd90_sales").unwrap();
    assert_eq!(dataset.as_deref(), Some("fundamental90"));
    assert_eq!(listed.len(), 2);
    // Removed: each scope's listing again.
    s.set_kind_correction("dataset:fundamental90", None, "you", None)
        .unwrap();
    assert_eq!(kind(&glb, "fnd90_sales"), "VECTOR");
    assert!(
        s.set_kind_correction("fnd90_sales", Some("MATRIX"), "you", None)
            .is_err()
    );
    assert!(
        s.set_kind_correction("field:fnd90_sales", Some("GROUP"), "you", None)
            .is_err()
    );
}

#[test]
fn catalog_sync_and_field_search() {
    let (_d, _p, s) = store();
    let usa = ScopeKey::new("equity", "usa", 1, "top3000");
    let eur = ScopeKey::new("EQUITY", "EUR", 1, "TOP2500");

    let fields: Vec<FieldRow> = [
        json!({"id": "close", "description": "Daily close price", "dataset": {"id": "pv1"}, "type": "MATRIX",
               "coverage": 1.0, "userCount": 50000, "alphaCount": 900000}),
        json!({"id": "nws12_afterhsz_120_min", "description": "After-hours news sentiment, 120 minutes",
               "dataset": {"id": "news12"}, "type": "VECTOR", "coverage": 0.71}),
    ]
    .iter()
    .map(|v| FieldRow::from_brain(v).unwrap())
    .collect();
    s.upsert_fields(&usa, &fields).unwrap();
    s.upsert_fields(&eur, &fields[..1]).unwrap();
    s.upsert_datasets(
        &usa,
        &[DatasetRow::from_brain(
            &json!({"id": "news12", "name": "News Events", "category": {"id": "news"},
                                         "valueScore": 6.0, "fieldCount": 3}),
        )
        .unwrap()],
    )
    .unwrap();

    let hits = s.search_fields("afterhsz", None, 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].kind, "VECTOR");
    let hits = s.search_fields("sentiment news", Some(&usa), 10).unwrap();
    assert_eq!(hits[0].id, "nws12_afterhsz_120_min");
    assert_eq!(hits[0].coverage, Some(0.71));
    assert!(
        s.search_fields("sentiment", Some(&eur), 10).unwrap().is_empty(),
        "not available in EUR"
    );
    assert_eq!(s.fields_in_scope(&eur).unwrap().len(), 1);
    assert!(s.catalog_fetched_at("fields", &usa.label()).unwrap().is_some());

    let ops: Vec<OperatorRow> = [
        json!({"name": "rank", "category": "Cross Sectional", "scope": ["REGULAR"], "definition": "rank(x)"}),
        json!({"name": "ts_mean", "category": "Time Series", "scope": ["REGULAR"], "definition": "ts_mean(x, d)"}),
    ]
    .iter()
    .map(|v| OperatorRow::from_brain(v).unwrap())
    .collect();
    s.sync_operators(&ops).unwrap();
    s.sync_operators(&ops[..1]).unwrap();
    assert_eq!(s.operators(true).unwrap().len(), 1);
    let all = s.operators(false).unwrap();
    assert_eq!(all.len(), 2);
    assert!(!all.iter().find(|o| o.name == "ts_mean").unwrap().available);
    s.put_settings_options("EQUITY", "USA", 1, &["TOP3000".into()], &["SUBINDUSTRY".into()])
        .unwrap();
}

#[test]
fn every_operator_the_account_lists_is_used_until_brain_refuses_it_or_you_turn_it_off() {
    let (_d, _p, s) = store();
    let op = |name: &str, level: Option<&str>| {
        let mut v = json!({"name": name, "category": "Cross Sectional", "scope": ["REGULAR"], "definition": format!("{name}(x)")});
        if let Some(l) = level {
            v["level"] = json!(l);
        }
        OperatorRow::from_brain(&v).unwrap()
    };
    // No levels at all (an older catalog): everything BRAIN lists is used.
    s.sync_operators(&[op("rank", None), op("one_side", None)])
        .unwrap();
    assert_eq!(s.operators(true).unwrap().len(), 2);

    // Whatever BRAIN lists for this account is usable, whatever its level: the list is the
    // account's own.
    s.sync_operators(&[
        op("rank", Some("ALL")),
        op("one_side", None),
        op("tail", None),
        op("truncate", None),
    ])
    .unwrap();
    let used =
        |s: &Store| -> Vec<String> { s.operators(true).unwrap().into_iter().map(|o| o.name).collect() };
    assert_eq!(used(&s).len(), 4, "{:?}", used(&s));
    let access = |s: &Store, name: &str| {
        s.operators(false)
            .unwrap()
            .into_iter()
            .find(|o| o.name == name)
            .unwrap()
            .access
    };
    assert_eq!(access(&s, "one_side"), "open");

    // An alpha of yours uses tail: it works here.
    s.upsert_alphas(&[(
        alpha("A1", "tail(rank(close))", 1.5, "2026-01-02T00:00:00Z"),
        None,
    )])
    .unwrap();
    assert_eq!(access(&s, "tail"), "confirmed");
    assert!(used(&s).contains(&"tail".to_string()));

    // BRAIN refused one_side here; an old alpha does not bring it back, a simulation that works does.
    assert!(
        s.deny_operator(
            "one_side",
            "Attempted to use inaccessible or unknown operator \"one_side\""
        )
        .unwrap()
    );
    assert_eq!(access(&s, "one_side"), "denied");
    s.confirm_operators(&["one_side".into()], "an alpha of yours uses it", false)
        .unwrap();
    assert_eq!(access(&s, "one_side"), "denied");
    s.confirm_operators(&["one_side".into()], "a simulation with it worked", true)
        .unwrap();
    assert_eq!(access(&s, "one_side"), "confirmed");

    // Your choice wins either way, and Auto lets Pitwall decide again.
    s.set_operator_access("truncate", Some(true)).unwrap();
    assert_eq!(access(&s, "truncate"), "on");
    s.set_operator_access("rank", Some(false)).unwrap();
    assert!(!used(&s).contains(&"rank".to_string()));
    s.set_operator_access("rank", None).unwrap();
    // Auto: back to what the account shows (A1 uses rank).
    assert_eq!(access(&s, "rank"), "confirmed");
    assert!(s.set_operator_access("nope", Some(true)).is_err());

    // A re-sync keeps what was learned.
    s.sync_operators(&[
        op("rank", Some("ALL")),
        op("one_side", None),
        op("tail", None),
        op("truncate", None),
    ])
    .unwrap();
    assert_eq!(access(&s, "one_side"), "confirmed");
    assert_eq!(
        pw_store::catalog::calls_in("a = rank(x); one_side (a, side=\"long\")"),
        ["rank", "one_side"]
    );
}

// ── Operations log ───────────────────────────────────────────────────────────────────────────────

#[test]
fn api_calls_are_summarised_by_endpoint() {
    let (_d, _p, s) = store();
    let call = |status, latency_ms| ApiCall {
        ts: now_ms(),
        method: "GET".into(),
        path_template: "/alphas/{id}".into(),
        status,
        latency_ms,
        rl_day_remaining: None,
        rl_min_remaining: Some(50),
        rl_sec_remaining: None,
        detail: (status != Some(200)).then(|| "Rate limit exceeded".to_string()),
    };
    s.log_api_calls(&[call(Some(200), 100), call(Some(429), 300), call(None, 200)])
        .unwrap();
    // The API log: BRAIN's calls and every AI provider's, newest first, by source or failures only.
    s.log_ai_call(&pw_store::oplog::AiCall {
        provider: "anthropic".into(),
        model: "claude-x".into(),
        feature: "crew.analyst".into(),
        input_tokens: 10,
        output_tokens: 5,
        cache_read_tokens: 0,
        cost_estimate: None,
        privacy_mode: "providerMetadata".into(),
        payload_preview: Some("explain".into()),
        response_preview: Some("overloaded".into()),
        ok: false,
    })
    .unwrap();
    let all = s.api_log(None, false, 50).unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(all.iter().filter(|r| r.kind == "brain").count(), 3);
    let brain_failures = s.api_log(Some("brain"), true, 50).unwrap();
    assert_eq!(brain_failures.len(), 2, "the 429 and the call that got no answer");
    assert!(
        brain_failures
            .iter()
            .any(|r| r.response.as_deref() == Some("Rate limit exceeded"))
    );
    let ai = s.api_log(Some("anthropic"), false, 50).unwrap();
    assert_eq!(ai.len(), 1);
    assert!(!ai[0].ok && ai[0].response.as_deref() == Some("overloaded") && ai[0].tokens == Some(15));
    assert_eq!(s.api_log_sources().unwrap(), ["brain", "anthropic"]);
    let stats = s.api_stats_since(0).unwrap();
    assert_eq!(stats.len(), 1);
    assert_eq!(
        (stats[0].calls, stats[0].errors, stats[0].rate_limited),
        (3, 2, 1)
    );
    assert!((stats[0].mean_latency_ms - 200.0).abs() < 1e-9);
    assert_eq!(s.prune_api_log(now_ms() + 1).unwrap(), 3);
}

#[test]
fn integrity_deflates_by_the_family_search() {
    let (_d, _p, s) = store();
    // 17 variants of one structure with Sharpe 0.5 … 2.1, plus a lone alpha of another structure.
    let mut batch: Vec<_> = (0..17)
        .map(|i| {
            let sharpe = 0.5 + f64::from(i) / 10.0;
            (
                alpha(&format!("F{i:02}"), "rank(close)", sharpe, "2026-01-01T00:00:00Z"),
                hashes(&format!("c{i}"), "fam"),
            )
        })
        .collect();
    batch.push((
        alpha("LONE", "rank(volume)", 2.1, "2026-01-02T00:00:00Z"),
        hashes("lone", "other"),
    ));
    s.upsert_alphas(&batch).unwrap();

    let best = s
        .family_integrity("F16", pw_store::integrity::ASSUMED_IS_DAYS)
        .unwrap()
        .unwrap();
    assert_eq!((best.family_size, best.rank), (17, 1));
    assert!((best.luck_benchmark - 0.923_142_095_988_709_7).abs() < 1e-9);
    assert!((best.deflated - 0.995_591_331_473_959_2).abs() < 1e-9);
    assert!(best.psr_zero > best.deflated);

    let weak = s.family_integrity("F03", 1260).unwrap().unwrap();
    assert_eq!(weak.rank, 14);
    assert!(
        weak.deflated < 0.5,
        "a Sharpe of 0.8 is below what luck alone reaches in this family"
    );

    let lone = s.family_integrity("LONE", 1260).unwrap().unwrap();
    assert_eq!(lone.family_size, 1);
    assert_eq!(lone.luck_benchmark, 0.0);
    assert!(lone.assumptions.iter().any(|a| a.contains("only alpha")));

    assert!(matches!(
        s.family_integrity("NOPE", 1260),
        Err(StoreError::NotFound(_))
    ));
}

// ── Daily PnL: exact integrity and local correlation ─────────────────────────────────────────────

use pw_store::integrity::{CorrelationScope, Method};
use pw_store::series::Series;

/// A deterministic daily PnL series: noise around a drift, optionally mixed with another series.
fn pnl(seed: u64, drift: f64, days: usize) -> Vec<f64> {
    let mut state = seed | 1;
    (0..days)
        .map(|_| {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            let u = (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64;
            drift + (u - 0.5) * 100_000.0
        })
        .collect()
}

fn series(values: Vec<f64>, start: i32) -> Series {
    let days = (0..values.len() as i32).map(|i| start + i).collect();
    Series::new(days, values).unwrap()
}

#[test]
fn integrity_uses_daily_pnl_when_synced() {
    let (_d, _p, s) = store();
    let batch: Vec<_> = (0..6)
        .map(|i| {
            let sharpe = 1.0 + f64::from(i) / 5.0;
            (
                alpha(&format!("P{i}"), "rank(close)", sharpe, "2026-01-01T00:00:00Z"),
                hashes(&format!("pc{i}"), "pfam"),
            )
        })
        .collect();
    s.upsert_alphas(&batch).unwrap();

    // Before PnL: the approximation, labelled as such.
    let before = s.family_integrity("P5", 1260).unwrap().unwrap();
    assert_eq!(before.method, Method::AnnualisedSharpe);

    // P0..P3 get PnL; P1 is a near copy of P0, so the four count as fewer independent tries.
    let base = pnl(7, 4_000.0, 1500);
    s.put_series("P0", "pnl", &series(base.clone(), 16_000), "test")
        .unwrap();
    s.put_series(
        "P1",
        "pnl",
        &series(base.iter().map(|v| v * 1.01 + 3.0).collect(), 16_000),
        "test",
    )
    .unwrap();
    s.put_series("P2", "pnl", &series(pnl(11, 2_000.0, 1500), 16_000), "test")
        .unwrap();
    s.put_series("P3", "pnl", &series(pnl(13, 6_000.0, 1400), 16_100), "test")
        .unwrap();

    let exact = s.family_integrity("P0", 1260).unwrap().unwrap();
    assert_eq!(exact.method, Method::DailyPnl);
    assert_eq!(exact.observations, 1500);
    assert_eq!((exact.family_size, exact.family_with_pnl), (6, 4));
    // Two members without PnL count as independent; the four with PnL count as about three.
    assert!(
        exact.effective_trials > 4.5 && exact.effective_trials < 5.5,
        "{}",
        exact.effective_trials
    );
    assert!((0.0..=1.0).contains(&exact.deflated));
    assert!(exact.deflated <= exact.psr_zero);
    assert!(exact.skew.is_finite() && exact.kurtosis > 1.0);
    assert!(exact.assumptions.iter().any(|a| a.contains("1500 days")));
    assert!(
        exact
            .assumptions
            .iter()
            .any(|a| a.contains("2 family members without synced PnL"))
    );
}

#[test]
fn local_correlation_finds_near_duplicates_within_scope() {
    let (_d, _p, s) = store();
    let mut eur = alpha("EUR1", "rank(volume)", 1.5, "2026-01-03T00:00:00Z");
    if let Some(settings) = eur.settings.as_mut() {
        settings.region = "EUR".into();
    }
    let mut active = alpha("ACT1", "rank(returns)", 1.7, "2026-01-04T00:00:00Z");
    active.status = Some("ACTIVE".into());
    s.upsert_alphas(&[
        (
            alpha("ME", "rank(close)", 1.9, "2026-01-01T00:00:00Z"),
            hashes("me", "f1"),
        ),
        (
            alpha("TWIN", "rank(close * 2)", 1.8, "2026-01-02T00:00:00Z"),
            hashes("twin", "f1"),
        ),
        (
            alpha("OTHER", "rank(open)", 1.2, "2026-01-02T00:00:00Z"),
            hashes("other", "f2"),
        ),
        (eur, hashes("eur", "f3")),
        (active, hashes("act", "f4")),
    ])
    .unwrap();
    let base = pnl(21, 3_000.0, 1200);
    s.put_series("ME", "pnl", &series(base.clone(), 17_000), "test")
        .unwrap();
    // TWIN shares only the last 1,000 days and tracks ME closely there.
    s.put_series(
        "TWIN",
        "pnl",
        &series(base[200..].iter().map(|v| v + 50.0).collect(), 17_200),
        "test",
    )
    .unwrap();
    s.put_series("OTHER", "pnl", &series(pnl(22, 1_000.0, 1200), 17_000), "test")
        .unwrap();
    s.put_series("EUR1", "pnl", &series(base.clone(), 17_000), "test")
        .unwrap();
    s.put_series("ACT1", "pnl", &series(pnl(23, 1_000.0, 1200), 17_000), "test")
        .unwrap();

    let same_region = s
        .local_correlations("ME", CorrelationScope::SameRegion, 10)
        .unwrap()
        .unwrap();
    assert_eq!(same_region[0].alpha_id, "TWIN");
    assert!(same_region[0].rho > 0.999);
    assert_eq!(same_region[0].observations, 1000);
    assert!(
        same_region.iter().all(|c| c.alpha_id != "EUR1"),
        "another region is out of scope"
    );

    let all = s
        .local_correlations("ME", CorrelationScope::All, 10)
        .unwrap()
        .unwrap();
    assert!(all.iter().any(|c| c.alpha_id == "EUR1"));
    let submitted = s
        .local_correlations("ME", CorrelationScope::Submitted, 10)
        .unwrap()
        .unwrap();
    assert_eq!(
        submitted.iter().map(|c| c.alpha_id.as_str()).collect::<Vec<_>>(),
        ["ACT1"]
    );

    // Stored for later, strongest first: EUR1 (an exact copy, from the all-regions query), then TWIN.
    let stored: Vec<String> = s
        .correlations_of("ME")
        .unwrap()
        .into_iter()
        .map(|c| c.0)
        .collect();
    assert_eq!(&stored[..2], ["EUR1", "TWIN"]);
    // No PnL, no answer.
    assert!(
        s.local_correlations("NOPNL", CorrelationScope::All, 10)
            .unwrap()
            .is_none()
    );
}

#[test]
fn the_crew_board_and_autopilots() {
    use pw_store::campaigns::RunStatus;
    use pw_store::crew::NewMessage;
    let (_d, _p, s) = store();
    let post = |thread: &str, from: &str, to: &str, kind: &str, body: &str| {
        s.post_message(&NewMessage {
            thread: thread.into(),
            from_role: from.into(),
            to_role: to.into(),
            kind: kind.into(),
            body: body.into(),
            ..NewMessage::default()
        })
    };
    post("c1", "scrutineer", "engineer", "critique", "mixes units").unwrap();
    post("c1", "principal", "all", "brief", "find two-field fundamentals").unwrap();
    post("c2", "scrutineer", "engineer", "critique", "other campaign").unwrap();
    post("c1", "you", "engineer", "note", "try analyst revisions").unwrap();
    assert!(
        post("c1", "you", "engineer", "gossip", "x").is_err(),
        "kinds are fixed"
    );
    let to_engineer = s.messages_for(&["c1", "global"], "engineer", 10).unwrap();
    let bodies: Vec<&str> = to_engineer.iter().map(|m| m.body.as_str()).collect();
    assert_eq!(
        bodies,
        [
            "mixes units",
            "find two-field fundamentals",
            "try analyst revisions"
        ]
    );
    assert_eq!(
        s.messages_for(&["c1"], "engineer", 1).unwrap()[0].body,
        "try analyst revisions"
    );
    assert_eq!(s.messages("c1", 100).unwrap().len(), 3);
    assert_eq!(s.threads(10).unwrap()[0].0, "c1");

    let a = s
        .create_autopilot("Fill EUR pyramids", &json!({"goal": "two submittable alphas"}))
        .unwrap();
    assert_eq!(s.autopilot(&a).unwrap().status, RunStatus::Draft);
    s.set_autopilot_status(&a, RunStatus::Running, None).unwrap();
    assert!(s.autopilot(&a).unwrap().started_at.is_some());
    let m = s
        .create_mission("EUR fundamentals", "asked", &json!({}), "rules")
        .unwrap();
    s.attach_mission(&a, &m).unwrap();
    s.attach_mission(&a, &m).unwrap();
    assert_eq!(s.autopilot(&a).unwrap().missions, 1, "a mission counts once");
    assert_eq!(s.autopilot_missions(&a).unwrap(), vec![m.clone()]);
    assert_eq!(s.mission(&m).unwrap().autopilot_id.as_deref(), Some(a.as_str()));
    s.set_autopilot_status(&a, RunStatus::Completed, Some("target reached"))
        .unwrap();
    let done = s.autopilot(&a).unwrap();
    assert_eq!(
        (done.stop_reason.as_deref(), done.finished_at.is_some()),
        (Some("target reached"), true)
    );
    s.delete_autopilot(&a).unwrap();
    assert!(s.autopilots(false).unwrap().is_empty() && s.autopilots(true).unwrap().len() == 1);
}

// ── The research ledger's views ─────────────────────────────────────────────────────────────────

#[test]
fn a_hypothesis_view_counts_filed_trials_and_deflates_its_best_sharpe() {
    use pw_store::research::TrialScope;
    use pw_store::series::Series;

    let (_d, _p, s) = store();
    let h = s.create_hypothesis(&draft()).unwrap();
    // Six trials under the hypothesis, each with an alpha, a Sharpe and daily PnL.
    let mut alphas = Vec::new();
    for i in 0..6 {
        let e = s.intern_expression(&expr(&format!("h{i}"), "fam")).unwrap();
        let t = s.record_trial(&trial(Some(&h), &e, &format!("r{i}"))).unwrap();
        let id = format!("A{i}");
        s.upsert_alpha(
            &alpha(
                &id,
                &format!("rank(x{i})"),
                0.8 + i as f64 * 0.2,
                "2026-01-01T00:00:00Z",
            ),
            None,
        )
        .unwrap();
        s.set_trial_state(&t, TrialState::Done, Some("sim"), Some(&id), None)
            .unwrap();
        // Deterministic noise with a small drift that grows with i.
        let days: Vec<i32> = (0..600).collect();
        let values: Vec<f64> = days
            .iter()
            .map(|d| ((*d as f64 * (1.3 + i as f64)).sin() + 0.02 * (i as f64 + 1.0)) * 1000.0)
            .collect();
        s.put_series(&id, "pnl", &Series::new(days, values).unwrap(), "test")
            .unwrap();
        alphas.push(id);
    }
    // A Workbench run without a hypothesis waits in the inbox, then is filed once.
    let e = s.intern_expression(&expr("loose", "fam2")).unwrap();
    let loose = s.record_trial(&trial(None, &e, "loose")).unwrap();
    s.set_trial_state(&loose, TrialState::Done, None, None, None)
        .unwrap();
    let overview = s.ledger_overview().unwrap();
    assert_eq!(overview.unfiled, 1);
    assert_eq!(s.ledger_trials(&TrialScope::Unfiled, 10).unwrap()[0].id, loose);
    assert_eq!(
        s.file_trials(std::slice::from_ref(&loose), &h, "same idea")
            .unwrap(),
        1
    );
    assert!(
        s.file_trials(std::slice::from_ref(&loose), &h, "again").is_err(),
        "filed once"
    );
    let t0 = s.trials_for_hypothesis(&h).unwrap()[0].id.clone();
    assert!(
        s.file_trials(&[t0], &h, "x").is_err(),
        "a trial run under a hypothesis is not refiled"
    );
    assert_eq!(s.ledger_overview().unwrap().unfiled, 0);

    let v = s.hypothesis_view(&h).unwrap();
    assert_eq!(v.counts.total, 7);
    assert_eq!(v.trials.len(), 7);
    assert!(v.trials.iter().any(|t| t.filed && t.id == loose));
    assert_eq!(
        v.trials
            .iter()
            .find(|t| t.alpha_id.as_deref() == Some("A5"))
            .unwrap()
            .settings,
        "USA·D?·? · ? · decay ?"
    );
    let i = v.integrity.expect("integrity once trials have results");
    assert_eq!(i.alpha_id.as_deref(), Some("A5"));
    assert_eq!(i.method, pw_store::integrity::Method::DailyPnl);
    assert_eq!(i.with_results, 6);
    assert!(i.deflated <= i.psr_zero, "deflating never raises the probability");
    assert!(i.pbo.is_some_and(|p| (0.0..=1.0).contains(&p)), "{i:?}");
    assert!(v.missing_for_seal.is_empty());
    let card = &s.ledger_overview().unwrap().hypotheses[0];
    assert_eq!(
        (card.best_alpha.as_deref(), card.over_budget),
        (Some("A5"), false)
    );

    // Notes belong to the hypothesis.
    s.add_note(Some(&h), None, "Looks like a liquidity effect.")
        .unwrap();
    assert_eq!(
        s.hypothesis_view(&h).unwrap().notes[0].body,
        "Looks like a liquidity effect."
    );
}

// ── Data intelligence ───────────────────────────────────────────────────────────────────────────

#[test]
fn catalog_changes_feed_dataset_pages_and_the_decommission_watch() {
    let (_d, _p, s) = store();
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let field = |id: &str, ds: &str, cov: f64| {
        FieldRow::from_brain(
            &json!({"id": id, "dataset": {"id": ds}, "type": "MATRIX", "coverage": cov,
            "userCount": 10, "alphaCount": 20}),
        )
        .unwrap()
    };
    let dataset = |id: &str, cat: &str| {
        DatasetRow::from_brain(&json!({"id": id, "name": id, "category": {"id": cat}, "fieldCount": 3}))
            .unwrap()
    };
    let wait = || std::thread::sleep(std::time::Duration::from_millis(3));

    // The first listing is the baseline: nothing is "new" yet.
    s.upsert_datasets(&usa, &[dataset("opt9", "option"), dataset("old1", "other")])
        .unwrap();
    s.note_dataset_listing(&usa, &[], &["opt9".into(), "old1".into()], true)
        .unwrap();
    let t0 = now_ms();
    s.upsert_fields(
        &usa,
        &[
            field("iv_call_30", "opt9", 0.9),
            field("iv_call_60", "opt9", 0.8),
            field("iv_put_30", "opt9", 0.7),
        ],
    )
    .unwrap();
    s.note_field_listing(&usa, "opt9", t0).unwrap();
    assert!(s.catalog_changes(0, 100).unwrap().is_empty());

    // An alpha built on a field that is about to go, live; and one that is safe.
    let mut live = alpha(
        "LIVE1",
        "rank(iv_put_30 - iv_call_30)",
        1.5,
        "2026-01-01T00:00:00Z",
    );
    live.status = Some("ACTIVE".into());
    s.upsert_alpha(&live, None).unwrap();
    s.upsert_alpha(
        &alpha("SAFE1", "rank(iv_call_60)", 1.1, "2026-01-02T00:00:00Z"),
        None,
    )
    .unwrap();

    // The next fetch no longer lists iv_put_30 and adds iv_call_90; old1 is gone from the scope.
    wait();
    let t1 = now_ms();
    wait();
    s.upsert_fields(
        &usa,
        &[
            field("iv_call_30", "opt9", 0.9),
            field("iv_call_60", "opt9", 0.8),
            field("iv_call_90", "opt9", 0.6),
        ],
    )
    .unwrap();
    assert_eq!(s.note_field_listing(&usa, "opt9", t1).unwrap(), (1, 1));
    let before = s.dataset_ids(&usa).unwrap();
    s.upsert_datasets(&usa, &[dataset("opt9", "option")]).unwrap();
    s.note_dataset_listing(&usa, &before, &["opt9".into()], true)
        .unwrap();
    let kinds: Vec<(String, String)> = s
        .catalog_changes(0, 100)
        .unwrap()
        .into_iter()
        .map(|c| (c.kind, c.item_id))
        .collect();
    assert!(kinds.contains(&("field_removed".into(), "iv_put_30".into())));
    assert!(kinds.contains(&("field_added".into(), "iv_call_90".into())));
    assert!(kinds.contains(&("dataset_removed".into(), "old1".into())));
    assert_eq!(s.dataset_ids(&usa).unwrap(), ["opt9"]);
    assert!(s.field_in_scope("iv_put_30", &usa).unwrap().is_none());
    assert_eq!(
        s.field_in_scope("iv_call_90", &usa).unwrap().unwrap().coverage,
        Some(0.6)
    );

    let watch = s.decommission_watch().unwrap();
    assert_eq!(watch.at_risk.len(), 1);
    assert_eq!(watch.at_risk[0].alpha_id, "LIVE1");
    assert_eq!(watch.at_risk[0].fields, ["iv_put_30"]);
    assert_eq!(watch.at_risk[0].datasets, ["opt9"]);

    let page = s.dataset_page("opt9").unwrap();
    assert_eq!(page.category.as_deref(), Some("option"));
    assert_eq!(page.families.len(), 1);
    assert_eq!(
        page.families[0].members,
        ["iv_call_30", "iv_call_60", "iv_call_90"]
    );
    let call30 = page.fields.iter().find(|f| f.id == "iv_call_30").unwrap();
    assert_eq!(call30.usage.alphas, 1);
    assert_eq!(call30.usage.active, 1);
    assert_eq!(call30.coverage.get(&usa.label()), Some(&0.9));
    assert_eq!(page.used_by_me.alphas, 2);
    assert_eq!(page.pyramids.len(), 1);
    assert_eq!(page.pyramids[0].live, 1, "LIVE1 covers USA·1·option");
    assert!(page.changes.iter().any(|c| c.item_id == "iv_call_90"));

    let cards = s.datasets_overview().unwrap();
    let opt = cards.iter().find(|c| c.id == "opt9").unwrap();
    assert_eq!(opt.used_by_me, 2);
    assert_eq!(opt.new_fields, 1);
    assert_eq!(opt.regions, ["USA"]);
}

#[test]
fn a_transfer_study_finds_the_fields_two_scopes_share() {
    let (_d, _p, s) = store();
    let usa = ScopeKey::new("EQUITY", "USA", 1, "TOP3000");
    let eur = ScopeKey::new("EQUITY", "EUR", 1, "TOP2500");
    let f = |id: &str, ds: &str| {
        FieldRow::from_brain(&json!({"id": id, "dataset": {"id": ds}, "type": "MATRIX"})).unwrap()
    };
    s.upsert_fields(
        &usa,
        &[f("close", "pv1"), f("volume", "pv1"), f("est_eps", "analyst4")],
    )
    .unwrap();
    s.upsert_fields(
        &eur,
        &[f("close", "pv1"), f("volume", "pv1"), f("sales", "fundamental6")],
    )
    .unwrap();
    s.upsert_alpha(
        &alpha("MOVES", "rank(close / volume)", 1.4, "2026-01-01T00:00:00Z"),
        None,
    )
    .unwrap();
    s.upsert_alpha(
        &alpha("STAYS", "rank(est_eps)", 1.2, "2026-01-02T00:00:00Z"),
        None,
    )
    .unwrap();
    let t = s.transfer_study(&usa, &eur).unwrap();
    assert_eq!((t.both, t.only_from, t.only_to), (2, 1, 1));
    assert_eq!(t.datasets[0].dataset_id, "pv1");
    assert_eq!(t.datasets[0].shared, ["close", "volume"]);
    assert_eq!(t.portable_alphas, ["MOVES"]);
}

#[test]
fn osmosis_scopes_are_region_and_delay_with_every_universe_in_them() {
    let (_d, _p, s) = store();
    let live = |id: &str, universe: &str, region: &str| {
        let mut a = alpha(id, "rank(close)", 1.5, "2026-01-01T00:00:00Z");
        a.status = Some("ACTIVE".into());
        let mut st = a.settings.clone().unwrap();
        st.universe = universe.into();
        st.region = region.into();
        a.settings = Some(st);
        (a, None)
    };
    s.upsert_alphas(&[
        live("U1", "TOP3000", "USA"),
        live("U2", "TOP1000", "USA"),
        live("U3", "TOP500", "USA"),
        live("E1", "TOP2500", "EUR"),
    ])
    .unwrap();
    let scopes = s.osmosis_scopes("pnl").unwrap();
    assert_eq!(scopes.len(), 2, "{scopes:?}");
    let usa = &scopes[0];
    assert_eq!((usa.label.as_str(), usa.alphas), ("EQUITY·USA·1", 3));
    assert_eq!(usa.universes, ["TOP1000", "TOP3000", "TOP500"]);
    assert!(usa.scope.universe.is_empty());
    // The scope's alphas are every universe's.
    assert_eq!(s.osmosis_alphas(&usa.scope, "pnl").unwrap().len(), 3);
    // A plan saved with a universe still reads only that universe.
    let one = ScopeKey::new("EQUITY", "USA", 1, "TOP1000");
    assert_eq!(s.osmosis_alphas(&one, "pnl").unwrap().len(), 1);
}

#[test]
fn harvest_lists_only_promising_unsubmitted_alphas() {
    let (_d, _p, s) = store();
    // alpha()'s default status is UNSUBMITTED and its fitness is sharpe * 0.8.
    let hi = alpha("HI", "rank(close)", 1.8, "2026-01-01T00:00:00Z"); // sharpe 1.8, fitness 1.44
    let lo = alpha("LO", "rank(volume)", 1.2, "2026-01-02T00:00:00Z"); // sharpe 1.2, fitness 0.96
    s.upsert_alphas(&[(hi, None), (lo, None)]).unwrap();
    let got = s.harvested_alphas(1.58, 1.0, 50).unwrap();
    assert_eq!(
        got.iter().map(|r| r.alpha_id.as_str()).collect::<Vec<_>>(),
        ["HI"],
        "only the alpha above both thresholds is harvested"
    );
    // Not made by a local Pitwall simulation (no trial), so it is not marked as yours.
    assert!(!got[0].pitwall);
}

#[test]
fn clearing_reads_every_point_holder_including_decommissioned() {
    let (_d, _p, s) = store();
    let holder = |id: &str, status: &str| {
        let mut a = alpha(id, "rank(close)", 1.5, "2026-01-01T00:00:00Z");
        a.status = Some(status.into());
        (a, None)
    };
    s.upsert_alphas(&[holder("LIVE", "ACTIVE"), holder("GONE", "DECOMMISSIONED")])
        .unwrap();
    s.set_osmosis_points("LIVE", Some(1500)).unwrap();
    s.set_osmosis_points("GONE", Some(1500)).unwrap();
    let scope = ScopeKey::new("EQUITY", "USA", 1, "");
    // The allocation picker lists only the active alpha…
    assert_eq!(s.osmosis_alphas(&scope, "pnl").unwrap().len(), 1);
    // …but clearing must see both holders, or the decommissioned one keeps its share of the
    // scope's 100,000 points and the count reads low (the 70-vs-75 report).
    let mut holders = s.point_holders(&scope).unwrap();
    holders.sort();
    assert_eq!(
        holders,
        vec![("GONE".to_string(), 1500), ("LIVE".to_string(), 1500)]
    );
}

#[test]
fn ai_usage_sums_each_model_and_counts_rate_limits() {
    let s = Store::open_in_memory().unwrap();
    let call = |model: &str, ok: bool, why: &str, inp: i64, out: i64| pw_store::oplog::AiCall {
        provider: "gemini".into(),
        model: model.into(),
        feature: "crew.engineer".into(),
        input_tokens: inp,
        output_tokens: out,
        cache_read_tokens: 0,
        cost_estimate: None,
        privacy_mode: "providerMetadata".into(),
        payload_preview: None,
        response_preview: Some(why.into()),
        ok,
    };
    s.log_ai_call(&call("flash", true, "{}", 100, 40)).unwrap();
    s.log_ai_call(&call("flash", false, "HTTP 429: rate limit reached", 0, 0))
        .unwrap();
    s.log_ai_call(&call("flash", false, "daily quota exhausted", 0, 0))
        .unwrap();
    s.log_ai_call(&call("pro", false, "overloaded", 0, 0)).unwrap();
    let usage = s.ai_usage_since(0).unwrap();
    assert_eq!(usage.len(), 2);
    let flash = usage.iter().find(|u| u.model == "flash").unwrap();
    assert_eq!((flash.calls, flash.failures, flash.rate_limited), (3, 2, 2));
    assert_eq!((flash.input_tokens, flash.output_tokens), (100, 40));
    let pro = usage.iter().find(|u| u.model == "pro").unwrap();
    assert_eq!(
        (pro.calls, pro.failures, pro.rate_limited),
        (1, 1, 0),
        "overloaded is not a rate limit"
    );
    assert_eq!(usage[0].model, "flash", "the busiest first");
    assert!(s.ai_usage_since(i64::MAX).unwrap().is_empty());
}

#[test]
fn campaign_pace_reads_against_the_schema() {
    let s = Store::open_in_memory().unwrap();
    // No running campaign: an empty pace, and the query is valid against the real schema.
    assert!(s.campaign_pace(0, 0).unwrap().is_empty());
}

#[test]
fn day_counts_read_against_the_schema() {
    let s = Store::open_in_memory().unwrap();
    assert_eq!(
        s.day_counts(0).unwrap(),
        pw_store::campaigns::DayCounts::default()
    );
}
