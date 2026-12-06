#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use clap::Parser;
use pw_cli::{Cli, EXIT_FAILURE, EXIT_SIGNED_OUT, Env, Outcome, Prompt};
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::SessionConfig;
use pw_session::secrets::MemoryStore;

const EMAIL: &str = "researcher@example.com";
const PASSWORD: &str = "correct horse battery staple";

/// A terminal that answers from a script and can approve the mock's biometric check.
struct Scripted {
    password: String,
    mock: Option<Arc<MockBrain>>,
    asked: Mutex<Vec<String>>,
}

impl Prompt for Scripted {
    fn line(&self, q: &str) -> std::io::Result<String> {
        self.asked.lock().unwrap().push(q.to_string());
        Ok(EMAIL.into())
    }
    fn password(&self, q: &str) -> std::io::Result<String> {
        self.asked.lock().unwrap().push(q.to_string());
        Ok(self.password.clone())
    }
    fn biometric(&self, url: &str) -> std::io::Result<bool> {
        self.asked.lock().unwrap().push(format!("biometric {url}"));
        if let Some(m) = &self.mock {
            m.approve_biometric();
        }
        Ok(true)
    }
    fn progress(&self, _: &str) {}
}

struct Rig {
    mock: Arc<MockBrain>,
    home: tempfile::TempDir,
    secrets: Arc<MemoryStore>,
}

impl Rig {
    async fn new(require_biometric: bool) -> Self {
        Self::with_alphas(require_biometric, 40).await
    }

    async fn with_alphas(require_biometric: bool, existing_alphas: usize) -> Self {
        let mock = MockBrain::start(MockConfig {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            require_biometric,
            existing_alphas,
            ..MockConfig::default()
        })
        .await
        .unwrap();
        Self {
            mock: Arc::new(mock),
            home: tempfile::tempdir().unwrap(),
            secrets: Arc::new(MemoryStore::default()),
        }
    }

    async fn run_with(&self, args: &[&str], stdin: &str, password: &str) -> Outcome {
        let mut argv = vec!["pitwall"];
        argv.extend_from_slice(args);
        let cli = Cli::try_parse_from(argv).unwrap();
        let stdin = stdin.to_string();
        let env = Env {
            home: self.home.path().to_path_buf(),
            brain_url: self.mock.base_url(),
            secrets: self.secrets.clone(),
            prompt: Arc::new(Scripted {
                password: password.into(),
                mock: Some(self.mock.clone()),
                asked: Mutex::new(Vec::new()),
            }),
            session: SessionConfig::default(),
            stdin: Box::new(move || Ok(stdin.clone())),
        };
        pw_cli::run(&cli, &env).await
    }

    async fn run(&self, args: &[&str]) -> Outcome {
        self.run_with(args, "", PASSWORD).await
    }

    fn sign_ins(&self) -> usize {
        self.mock
            .calls()
            .iter()
            .filter(|c| c.as_str() == "POST /authentication")
            .count()
    }
}

#[tokio::test]
async fn signed_out_commands_are_refused_without_touching_brain() {
    let rig = Rig::new(false).await;
    for cmd in [
        &["status"][..],
        &["whoami"],
        &["quota"],
        &["catalog", "search", "close"],
    ] {
        let out = rig.run(cmd).await;
        assert_eq!(out.code, EXIT_SIGNED_OUT, "{cmd:?}: {}", out.human);
        assert!(out.human.contains("pitwall login"));
    }
    assert!(rig.mock.calls().is_empty());
}

#[tokio::test]
async fn login_once_then_every_command_reuses_the_session() {
    let rig = Rig::new(false).await;
    let out = rig
        .run_with(
            &["login", "--email", EMAIL, "--password-stdin"],
            &format!("{PASSWORD}\n"),
            "",
        )
        .await;
    assert_eq!(out.code, 0, "{}", out.human);
    assert!(out.human.contains("MOCK0001"));

    let status = rig.run(&["status"]).await;
    assert_eq!(status.code, 0, "{}", status.human);
    assert!(status.human.contains("renews automatically"));
    assert_eq!(status.json["state"]["state"], "active");

    let who = rig.run(&["whoami"]).await;
    assert_eq!(who.code, 0, "{}", who.human);
    assert_eq!(who.json["userId"], "MOCK0001");

    let again = rig.run(&["login"]).await;
    assert!(again.human.contains("Already signed in"));
    assert_eq!(rig.sign_ins(), 1, "one sign-in serves every later command");

    let quota = rig.run(&["quota"]).await;
    assert_eq!(quota.code, 0);
    assert!(quota.json["remaining"].is_null());

    let out = rig.run(&["logout"]).await;
    assert_eq!(out.code, 0);
    assert_eq!(rig.run(&["status"]).await.code, EXIT_SIGNED_OUT);
}

#[tokio::test]
async fn a_wrong_password_fails_cleanly() {
    let rig = Rig::new(false).await;
    let out = rig.run_with(&["login", "--email", EMAIL], "", "wrong").await;
    assert_eq!(out.code, EXIT_FAILURE);
    assert!(out.human.contains("incorrect"));
    assert_eq!(rig.run(&["status"]).await.code, EXIT_SIGNED_OUT);
}

#[tokio::test]
async fn login_walks_through_the_biometric_check() {
    let rig = Rig::new(true).await;
    let out = rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(out.code, 0, "{}", out.human);
    assert_eq!(rig.run(&["status"]).await.code, 0);
}

#[tokio::test]
async fn catalog_sync_then_offline_search() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    let out = rig
        .run(&[
            "catalog",
            "sync",
            "--fields",
            "--region",
            "usa",
            "--delay",
            "1",
            "--universe",
            "TOP3000",
        ])
        .await;
    assert_eq!(out.code, 0, "{}", out.human);
    assert_eq!(out.json["datasets"], 2);
    assert!(out.json["fields"].as_u64().unwrap() >= 5);
    // A scope this account may not use is refused, naming the ones it may.
    let refused = rig.run(&["catalog", "sync", "--region", "JPN"]).await;
    assert_eq!(refused.code, EXIT_FAILURE);
    assert!(refused.human.contains("EUR"), "{}", refused.human);
    // No flags: every scope the account may use; --missing skips the one already stored.
    let rest = rig.run(&["catalog", "sync", "--fields", "--missing"]).await;
    assert_eq!(rest.code, 0, "{}", rest.human);
    assert_eq!(rest.json["scopesSkipped"].as_array().unwrap().len(), 1);
    assert!(rest.json["scopesSynced"].as_array().unwrap().len() > 5);
    let status = rig.run(&["catalog", "status"]).await;
    assert!(
        status.human.contains("EQUITY/EUR/D1/TOP2500") || status.human.contains("EUR"),
        "{}",
        status.human
    );
    let calls_after_sync = rig.mock.calls().len();

    let hits = rig.run(&["catalog", "search", "afterhsz"]).await;
    assert_eq!(hits.code, 0);
    assert_eq!(hits.json["hits"][0]["id"], "nws12_afterhsz_120_min");
    let none = rig
        .run(&["catalog", "search", "afterhsz", "--region", "EUR"])
        .await;
    assert!(none.json["hits"].as_array().unwrap().is_empty());
    assert_eq!(rig.mock.calls().len(), calls_after_sync, "search is local");

    // Data intelligence: datasets, one dataset's page, changes and the watch are local.
    let datasets = rig.run(&["catalog", "datasets"]).await;
    assert_eq!(datasets.code, 0, "{}", datasets.human);
    let first = datasets.json["datasets"][0]["id"].as_str().unwrap().to_string();
    let page = rig.run(&["catalog", "dataset", &first]).await;
    assert_eq!(page.code, 0, "{}", page.human);
    assert!(!page.json["dataset"]["scopes"].as_array().unwrap().is_empty());
    assert_eq!(rig.run(&["catalog", "dataset", "nope"]).await.code, EXIT_FAILURE);
    let changes = rig.run(&["catalog", "changes"]).await;
    assert_eq!(changes.code, 0, "{}", changes.human);
    let watch = rig.run(&["catalog", "watch"]).await;
    assert_eq!(watch.code, 0, "{}", watch.human);
    assert!(watch.human.contains("alpha(s) at risk"), "{}", watch.human);
    assert_eq!(rig.mock.calls().len(), calls_after_sync, "all local");

    // A field's dossier: the quick probes cost two simulations, and are never queued twice.
    let dossier = rig
        .run(&[
            "catalog",
            "dossier",
            "close",
            "--region",
            "USA",
            "--universe",
            "TOP3000",
        ])
        .await;
    assert_eq!(dossier.code, 0, "{}", dossier.human);
    assert_eq!(dossier.json["dossier"]["quickCost"], 2, "{}", dossier.human);
    let run = rig
        .run(&[
            "catalog",
            "dossier",
            "close",
            "--region",
            "USA",
            "--universe",
            "TOP3000",
            "--run",
            "quick",
        ])
        .await;
    assert!(run.human.starts_with("Queued 2"), "{}", run.human);
    assert_eq!(run.json["dossier"]["quickCost"], 0);
    let again = rig
        .run(&[
            "catalog",
            "dossier",
            "close",
            "--region",
            "USA",
            "--universe",
            "TOP3000",
            "--run",
            "quick",
        ])
        .await;
    assert!(again.human.starts_with("Queued 0"), "{}", again.human);
    let plan = rig
        .run(&[
            "catalog",
            "probe",
            "pv1",
            "--region",
            "USA",
            "--universe",
            "TOP3000",
        ])
        .await;
    assert_eq!(plan.code, 0, "{}", plan.human);
    assert!(plan.json["plan"]["cost"].as_u64().is_some());

    // The rulebook and the Setup Sheet.
    let book = rig.run(&["rulebook", "show"]).await;
    assert_eq!(book.code, 0, "{}", book.human);
    assert!(book.human.contains("LOW_SHARPE"), "{}", book.human);
    let stale = rig.run(&["rulebook", "stale"]).await;
    assert_eq!(stale.code, 0, "{}", stale.human);
    let edit = rig
        .run(&["rulebook", "edit", "sharpe.d1", "1.3", "--reason", "checking"])
        .await;
    assert_eq!(edit.code, 0, "{}", edit.human);
    assert_eq!(
        rig.run(&["rulebook", "edit", "nope", "1"]).await.code,
        EXIT_FAILURE
    );
    assert_eq!(rig.run(&["rulebook", "reset", "sharpe.d1"]).await.code, 0);
    let export = rig.run(&["rulebook", "export"]).await;
    assert!(export.human.contains("version ="), "{}", export.human);
    let sheet = rig
        .run(&["advisor", "pv1", "--region", "USA", "--universe", "TOP3000"])
        .await;
    assert_eq!(sheet.code, 0, "{}", sheet.human);
    assert!(sheet.human.contains("Setup Sheet"), "{}", sheet.human);
    assert!(sheet.json["sheet"]["experiment"]["cost"].as_u64().unwrap() > 0);
    let transfer = rig
        .run(&[
            "catalog",
            "transfer",
            "--from",
            "USA/1/TOP3000",
            "--to",
            "EUR/1/TOP2500",
        ])
        .await;
    assert_eq!(transfer.code, 0, "{}", transfer.human);
    assert_eq!(
        rig.run(&["catalog", "transfer", "--from", "USA", "--to", "EUR/1/TOP2500"])
            .await
            .code,
        EXIT_FAILURE
    );

    // Every BRAIN call was logged by endpoint template, never by concrete URL.
    let db = pw_store::Store::open(pw_cli::paths::account_db(rig.home.path(), "MOCK0001")).unwrap();
    let stats = db.api_stats_since(0).unwrap();
    let templates: Vec<&str> = stats.iter().map(|s| s.path_template.as_str()).collect();
    assert!(templates.contains(&"/data-fields"), "{templates:?}");
    assert!(templates.contains(&"/operators"), "{templates:?}");
    assert!(templates.iter().all(|t| !t.contains('?')));
}

#[tokio::test]
async fn fx_tools_work_offline_and_signed_out() {
    let rig = Rig::new(false).await;
    let good = rig
        .run_with(&["fx", "lint"], "rank(-ts_mean(close, 20))", "")
        .await;
    assert_eq!(good.code, 0, "{}", good.human);
    assert!(good.human.contains("ready to simulate"));

    let bad = rig
        .run_with(
            &["fx", "lint", "--neutralization", "none"],
            "rank(ts_mean(close, 37)",
            "",
        )
        .await;
    assert_eq!(bad.code, EXIT_FAILURE);
    assert!(bad.human.contains("<stdin>:1:"), "{}", bad.human);
    assert!(
        bad.json["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "FX0001")
    );

    let a = rig
        .run_with(&["fx", "hash"], "rank(close) + rank(volume)", "")
        .await;
    let b = rig
        .run_with(&["fx", "hash"], "rank(volume)+rank( close )", "")
        .await;
    assert_eq!(
        a.json["hash"], b.json["hash"],
        "cosmetic differences share a hash"
    );

    let fmt = rig.run_with(&["fx", "fmt"], "rank(  close )", "").await;
    assert_eq!(fmt.human, "rank(close)");
    assert_eq!(
        rig.run_with(&["fx", "fmt", "--check"], "rank(  close )", "")
            .await
            .code,
        EXIT_FAILURE
    );
    assert_eq!(
        rig.run_with(&["fx", "fmt", "--check"], "rank(close)\n", "")
            .await
            .code,
        0
    );
    assert!(rig.mock.calls().is_empty());
}

#[tokio::test]
async fn alphas_sync_then_offline_filtering() {
    let rig = Rig::new(false).await;
    assert_eq!(rig.run(&["alphas", "list"]).await.code, EXIT_SIGNED_OUT);
    rig.run(&["login", "--email", EMAIL]).await;

    let out = rig.run(&["alphas", "sync", "--set", "all"]).await;
    assert_eq!(out.code, 0, "{}", out.human);
    assert_eq!(out.json["alphas"]["stored"], 40);
    assert_eq!(out.json["alphas"]["hashed"], 40);
    let calls = rig.mock.calls().len();

    let best = rig
        .run(&["alphas", "list", "--sort", "sharpe", "--limit", "3"])
        .await;
    assert_eq!(best.code, 0);
    let ids: Vec<&str> = best.json["alphas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["alphaId"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 3);
    assert!(best.human.starts_with("ID"));

    let delta = rig
        .run(&["alphas", "list", "--code", "ts_delta", "--limit", "100"])
        .await;
    assert_eq!(delta.json["alphas"].as_array().unwrap().len(), 20);
    let active = rig
        .run(&["alphas", "list", "--status", "active", "--limit", "100"])
        .await;
    assert_eq!(active.json["alphas"].as_array().unwrap().len(), 4);
    assert_eq!(rig.mock.calls().len(), calls, "listing is local");

    let status = rig.run(&["status"]).await;
    assert_eq!(status.json["alphas"], 40);

    let best_id = ids[0];
    let integ = rig.run(&["alphas", "integrity", best_id]).await;
    assert_eq!(integ.code, 0, "{}", integ.human);
    assert_eq!(integ.json["rank"], 1);
    assert_eq!(integ.json["familySize"], 20);
    assert!(integ.json["deflated"].as_f64().unwrap() <= integ.json["psrZero"].as_f64().unwrap());
    assert!(integ.human.contains("Luck benchmark"));
    assert_eq!(rig.run(&["alphas", "integrity", "NOPE"]).await.code, EXIT_FAILURE);
}

#[tokio::test]
async fn doctor_diagnoses_without_signing_in() {
    let rig = Rig::new(false).await;
    let out = rig.run(&["doctor"]).await;
    assert_eq!(out.code, 0, "{}", out.human);
    let checks = out.json["checks"].as_array().unwrap();
    let level = |name: &str| {
        checks
            .iter()
            .find(|c| c["name"] == name)
            .map(|c| c["level"].clone())
    };
    assert_eq!(level("OS keychain"), Some(serde_json::json!("ok")));
    assert_eq!(level("BRAIN reachable"), Some(serde_json::json!("ok")));
    assert_eq!(
        level("session"),
        Some(serde_json::json!("warn")),
        "not signed in yet"
    );
    assert!(
        rig.mock.calls().iter().all(|c| c != "POST /authentication"),
        "doctor never signs in"
    );

    rig.run(&["login", "--email", EMAIL]).await;
    let out = rig.run(&["doctor"]).await;
    let checks = out.json["checks"].as_array().unwrap();
    assert!(
        checks
            .iter()
            .any(|c| c["name"] == "database" && c["level"] == "ok"),
        "{}",
        out.human
    );
}

#[tokio::test]
async fn probe_writes_a_shareable_report() {
    let rig = Rig::new(false).await;
    assert_eq!(rig.run(&["probe"]).await.code, EXIT_SIGNED_OUT);
    rig.run(&["login", "--email", EMAIL]).await;
    let out = rig.run(&["probe"]).await;
    assert_eq!(out.code, 0, "{}", out.human);

    let path = rig.home.path().join("probe-report.json");
    let text = std::fs::read_to_string(&path).unwrap();
    for secret in [EMAIL, PASSWORD, "EXIST000", "rank(", "ts_mean"] {
        assert!(!text.contains(secret), "the report must not contain {secret:?}");
    }
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let steps = report["steps"].as_array().unwrap();
    let find = |q: &str| {
        steps
            .iter()
            .find(|s| s["question"].as_str().unwrap_or("").contains(q))
            .unwrap()
    };
    assert_eq!(find("count and row shape")["facts"]["count"], 40);
    assert_eq!(
        find("past the offset ceiling")["status"],
        400,
        "the mock enforces the ceiling"
    );
    let pnl = steps
        .iter()
        .find(|s| s["request"] == "GET /alphas/{id}/recordsets/daily-pnl")
        .unwrap();
    assert_eq!(pnl["status"], 200);
    assert_eq!(pnl["facts"]["rows"], 2520);
    assert!(
        steps
            .iter()
            .all(|s| s["request"].as_str().unwrap().contains("GET")
                || s["request"].as_str().unwrap().contains("OPTIONS"))
    );
    assert!(
        !rig.mock
            .calls()
            .iter()
            .any(|c| c.starts_with("POST /simulations") || c.starts_with("PATCH"))
    );
}

#[tokio::test]
async fn pnl_sync_then_exact_integrity_and_correlation() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    rig.run(&["alphas", "sync", "--set", "all"]).await;
    let first = rig.run(&["alphas", "list", "--limit", "1"]).await;
    let id = first.json["alphas"][0]["alphaId"].as_str().unwrap().to_string();

    assert_eq!(
        rig.run(&["alphas", "correlated", &id]).await.code,
        EXIT_FAILURE,
        "needs PnL first"
    );
    let pnl = rig.run(&["alphas", "pnl"]).await;
    assert_eq!(pnl.code, 0, "{}", pnl.human);
    assert_eq!(pnl.json["stored"], 40);
    assert_eq!(pnl.json["withPnl"], 40);

    let integ = rig.run(&["alphas", "integrity", &id]).await;
    assert_eq!(integ.json["method"], "dailyPnl", "{}", integ.human);
    assert_eq!(integ.json["observations"], 2520);
    assert!(integ.human.contains("from daily PnL"));

    let corr = rig.run(&["alphas", "correlated", &id, "--top", "5"]).await;
    assert_eq!(corr.code, 0, "{}", corr.human);
    assert_eq!(corr.json["correlated"].as_array().unwrap().len(), 5);
    let submitted = rig
        .run(&["alphas", "correlated", &id, "--scope", "submitted"])
        .await;
    assert!(
        submitted.json["correlated"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["status"] == "ACTIVE")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mission_from_words_to_a_finished_run() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(rig.run(&["catalog", "sync", "--fields"]).await.code, 0);

    // Without a key the rule crew plans; the plan is a draft.
    let ai = rig.run(&["ai", "status"]).await;
    assert!(
        ai.json["crew"].as_str().unwrap().starts_with("rules"),
        "{}",
        ai.human
    );
    let planned = rig
        .run(&[
            "mission", "plan", "USA", "price", "volume", "single", "field", "alphas",
        ])
        .await;
    assert_eq!(planned.code, 0, "{}", planned.human);
    let id = planned.json["mission"]["id"].as_str().unwrap().to_string();
    assert_eq!(planned.json["mission"]["status"], "draft");

    // Edit the plan: a small budget.
    let mut plan = planned.json["mission"]["plan"].clone();
    for c in plan["campaigns"].as_array_mut().unwrap() {
        c["spec"]["budget"]["sims"] = serde_json::json!(6);
        c["spec"]["waveSize"] = serde_json::json!(6);
        c["spec"]["refine"]["enabled"] = serde_json::json!(false);
    }
    let file = rig.home.path().join("plan.json");
    std::fs::write(&file, plan.to_string()).unwrap();
    let edited = rig.run(&["mission", "edit", &id, file.to_str().unwrap()]).await;
    assert_eq!(edited.code, 0, "{}", edited.human);

    let started = rig.run(&["mission", "start", &id, "--run"]).await;
    assert_eq!(started.code, 0, "{}", started.human);
    let shown = rig.run(&["mission", "show", &id]).await;
    assert_eq!(shown.json["mission"]["status"], "completed", "{}", shown.human);
    let campaigns = shown.json["campaigns"].as_array().unwrap();
    assert!(campaigns.iter().all(|c| c["simsUsed"].as_i64().unwrap() <= 6));
    let cid = campaigns[0]["id"].as_str().unwrap();
    let detail = rig.run(&["campaign", "show", cid]).await;
    assert!(detail.human.contains("Funnel:"), "{}", detail.human);
    let report = rig.run(&["campaign", "report", cid]).await;
    assert!(report.human.starts_with("# Campaign report:"), "{}", report.human);
    assert!(report.human.contains("## Spec versions"));

    // A spec is amended from a file as `campaign spec` prints it, with its reason.
    let spec = rig.run(&["campaign", "spec", cid]).await;
    assert_eq!(spec.json["version"], 1, "{}", spec.human);
    let mut edited = spec.json["spec"].clone();
    edited["budget"]["sims"] = serde_json::json!(8);
    let file = rig.home.path().join("amended.json");
    std::fs::write(&file, edited.to_string()).unwrap();
    let path = file.to_str().unwrap();
    let refused = rig.run(&["campaign", "amend", cid, "--spec", path]).await;
    assert_ne!(refused.code, 0, "a change needs its reason");
    let amended = rig
        .run(&["campaign", "amend", cid, "--spec", path, "--reason", "two more"])
        .await;
    assert_eq!(amended.json["specVersion"], 2, "{}", amended.human);
    let tasks = rig.run(&["task", "list", "--state", "done"]).await;
    assert_eq!(tasks.json.as_array().unwrap().len(), campaigns.len());
    let log = rig.run(&["ai", "log"]).await;
    assert!(
        log.json.as_array().unwrap().is_empty(),
        "nothing was sent to an AI provider"
    );

    // Deleting goes to the trash; purging keeps the counted trials.
    assert_eq!(rig.run(&["mission", "delete", &id]).await.code, 0);
    let trash = rig.run(&["mission", "list", "--trash"]).await;
    assert_eq!(trash.json.as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn osmosis_compare_plan_dry_run_and_apply() {
    let rig = Rig::with_alphas(false, 150).await;
    rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(rig.run(&["alphas", "sync"]).await.code, 0);
    let scopes = rig.run(&["osmosis", "scopes"]).await;
    assert_eq!(scopes.json[0]["alphas"], 15, "{}", scopes.human);
    assert_eq!(rig.run(&["alphas", "pnl"]).await.code, 0);

    let cmp = rig.run(&["osmosis", "compare"]).await;
    assert_eq!(cmp.code, 0, "{}", cmp.human);
    assert!(
        cmp.human
            .contains("optimised on 504 days with a 126-day test period"),
        "{}",
        cmp.human
    );
    assert!(cmp.json["comparison"]["recommended"].is_number());

    let plan = rig.run(&["osmosis", "plan", "--method", "hrp"]).await;
    assert_eq!(plan.code, 0, "{}", plan.human);
    let id = plan.json["plan"].as_str().unwrap().to_string();
    let dry = rig.run(&["osmosis", "apply", &id, "--dry-run"]).await;
    assert!(dry.json["dryRun"].as_bool().unwrap() && dry.json["patched"] == 0);
    let patches_before: Vec<String> = rig
        .mock
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("PATCH"))
        .collect();
    assert!(
        patches_before.is_empty(),
        "a dry run sends nothing: {patches_before:?}"
    );
    let applied = rig.run(&["osmosis", "apply", &id]).await;
    assert_eq!(applied.code, 0, "{}", applied.human);
    assert_eq!(
        applied.json["patched"],
        dry.json["changes"].as_array().unwrap().len()
    );
    let plans = rig.run(&["osmosis", "plans"]).await;
    assert_eq!(plans.json[0]["status"], "applied");
    // The applied plan stays on record; a draft can be deleted.
    assert_eq!(rig.run(&["osmosis", "delete", &id]).await.code, EXIT_FAILURE);
    let draft = rig.run(&["osmosis", "plan"]).await;
    assert!(
        draft.human.contains("optimised on 504 days"),
        "the main method by default: {}",
        draft.human
    );
    let draft_id = draft.json["plan"].as_str().unwrap().to_string();
    assert_eq!(rig.run(&["osmosis", "delete", &draft_id]).await.code, 0);

    // Step by step: clear the scope first, then allocate to as many alphas as asked.
    let holders = rig.run(&["osmosis", "clear", "--dry-run"]).await;
    assert_eq!(holders.code, 0, "{}", holders.human);
    let held = holders.json["holding"].as_array().unwrap().len();
    assert!(held >= 10, "{}", holders.human);
    let cleared = rig.run(&["osmosis", "clear"]).await;
    assert_eq!(cleared.json["cleared"], held, "{}", cleared.human);
    assert_eq!(cleared.json["totalAfter"], 0, "{}", cleared.human);
    let some = rig
        .run(&["osmosis", "plan", "--method", "equalRisk", "--alphas", "11"])
        .await;
    assert_eq!(some.code, 0, "{}", some.human);
    let some_id = some.json["plan"].as_str().unwrap().to_string();
    let dry = rig.run(&["osmosis", "apply", &some_id, "--dry-run"]).await;
    assert_eq!(dry.json["holding"].as_array().unwrap().len(), 0, "{}", dry.human);
    assert_eq!(dry.json["changes"].as_array().unwrap().len(), 11, "{}", dry.human);

    // The pool as a whole: the map places every live alpha with PnL, the lab combines them.
    let map = rig.run(&["pool", "map"]).await;
    assert_eq!(map.code, 0, "{}", map.human);
    let n = map.json["alphas"].as_array().unwrap().len();
    assert_eq!(n, 15, "{}", map.human);
    assert_eq!(map.json["matrix"].as_array().unwrap().len(), n * n);
    let pyramids = rig.run(&["pool", "pyramids"]).await;
    assert_eq!(pyramids.code, 0, "{}", pyramids.human);
    assert!(
        pyramids.json["genius"]["live"].as_u64().unwrap() >= 15,
        "{}",
        pyramids.human
    );
    let combo = rig
        .run(&["pool", "combo", "--region", "USA", "--delay", "1", "--top", "8"])
        .await;
    assert_eq!(combo.code, 0, "{}", combo.human);
    assert_eq!(
        combo.json["combos"].as_array().unwrap().len(),
        4,
        "{}",
        combo.human
    );
    assert!(
        combo.human.contains("Hierarchical risk parity"),
        "{}",
        combo.human
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_jobs_from_the_command_line() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    let access = rig.run(&["sync", "access"]).await;
    assert_eq!(access.code, 0, "{}", access.human);
    assert!(access.human.contains("USA"), "{}", access.human);

    let queued = rig.run(&["sync", "alphas", "--region", "USA", "--queue"]).await;
    assert_eq!(queued.code, 0, "{}", queued.human);
    assert_eq!(queued.json["queued"], true);
    let jobs = rig.run(&["sync", "jobs"]).await;
    assert!(
        jobs.human.contains("Fetch submitted alphas: USA"),
        "{}",
        jobs.human
    );
    let ran = rig.run(&["sync", "run"]).await;
    assert_eq!(ran.code, 0, "{}", ran.human);
    assert_eq!(ran.json["ran"], 1);

    let all = rig.run(&["sync", "all"]).await;
    assert_eq!(all.code, 0, "{}", all.human);
    let jobs = rig.run(&["sync", "jobs"]).await;
    assert!(
        jobs.json.as_array().unwrap().iter().all(|t| t["state"] == "done"),
        "{}",
        jobs.human
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simulate_queue_and_submit_from_the_command_line() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    // Settings come from the account: nothing works before access is known.
    let early = rig.run_with(&["simulate", "--dry-run"], "rank(close)", "").await;
    assert_eq!(early.code, EXIT_FAILURE, "{}", early.human);
    assert!(early.human.contains("sync access"), "{}", early.human);
    assert_eq!(rig.run(&["sync", "access"]).await.code, 0);

    let dry = rig
        .run_with(
            &[
                "simulate",
                "--dry-run",
                "--region",
                "EUR",
                "--set",
                "neutralization=COUNTRY",
            ],
            "rank(ts_mean(returns, 21))",
            "",
        )
        .await;
    assert_eq!(dry.code, 0, "{}", dry.human);
    assert_eq!(dry.json["settings"]["region"], "EUR");
    assert_eq!(dry.json["preflight"]["cost"], 1, "{}", dry.human);
    let refused = rig
        .run_with(&["simulate", "--region", "JPN"], "rank(close)", "")
        .await;
    assert_eq!(refused.code, EXIT_FAILURE);

    let run = rig
        .run_with(
            &["simulate", "--wait", "--variants", "--label", "cli"],
            "rank(ts_mean(returns, 21))",
            "",
        )
        .await;
    assert_eq!(run.code, 0, "{}", run.human);
    let trials = run.json["trials"].as_array().unwrap();
    assert_eq!(trials.len(), 3, "the expression and two plateau variants");
    assert!(trials.iter().all(|t| t["state"] == "done"), "{}", run.human);
    // The same request again costs nothing.
    let again = rig
        .run_with(&["simulate"], "rank( ts_mean(returns,21) )", "")
        .await;
    assert!(again.json["queued"][0]["reused"].is_object(), "{}", again.human);

    let queue = rig.run(&["queue"]).await;
    assert_eq!(queue.code, 0);
    assert_eq!(queue.json["trials"].as_array().unwrap().len(), 3);
    // Watching until the queue is empty returns at once when nothing is left to send.
    let watched = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        rig.run(&["queue", "--watch", "--until-empty"]),
    )
    .await
    .expect("an empty queue ends the watch");
    assert_eq!(watched.code, 0, "{}", watched.human);
    assert!(
        watched.human.contains("Nothing queued or with BRAIN"),
        "{}",
        watched.human
    );

    // Submit: a review first; --yes only submits a complete, clean review.
    let alpha = trials[0]["alphaId"].as_str().unwrap().to_string();
    let review = rig.run(&["submit", &alpha]).await;
    assert!(review.human.contains("Not ready"), "{}", review.human);
    let premature = rig.run(&["submit", &alpha, "--yes"]).await;
    assert_eq!(premature.code, EXIT_FAILURE, "{}", premature.human);
    let fetched = rig.run(&["submit", &alpha, "--fetch"]).await;
    assert_eq!(fetched.code, 0, "{}", fetched.human);
    let checklist = fetched.json["review"]["checklist"].as_array().unwrap();
    assert_eq!(checklist.len(), 12, "with the drawdown below the returns");
    assert!(
        fetched.human.contains("A hypothesis is attached"),
        "{}",
        fetched.human
    );
    // A waiver needs item=reason, and BRAIN's own checks cannot be waived.
    assert_eq!(
        rig.run(&["submit", &alpha, "--waive", "deflated"]).await.code,
        EXIT_FAILURE
    );
    assert_eq!(
        rig.run(&["submit", &alpha, "--waive", "checks=trust me"])
            .await
            .code,
        EXIT_FAILURE
    );
    let waived = rig
        .run(&[
            "submit",
            &alpha,
            "--waive",
            "hypothesis=quick check from the command line",
        ])
        .await;
    assert_eq!(waived.code, 0, "{}", waived.human);
    assert!(
        waived
            .human
            .contains("(waived: quick check from the command line)"),
        "{}",
        waived.human
    );

    // Robustness: what each instrument costs, then run the plateau and the rank test.
    let rb = rig.run(&["robustness", &alpha]).await;
    assert_eq!(rb.code, 0, "{}", rb.human);
    assert!(rb.human.contains("Plateau (costs"), "{}", rb.human);
    let plateau = &rb.json["robustness"]["instruments"][0];
    assert_eq!(plateau["instrument"], "plateau");
    let variants = plateau["variants"].as_array().unwrap();
    assert!(
        variants.iter().any(|v| v["state"] == "done"),
        "a neighbour ran already as a plateau variant above: {}",
        rb.human
    );
    assert!(plateau["cost"].as_u64().unwrap() < variants.len() as u64);
    let run = rig.run(&["robustness", &alpha, "--run", "ablation"]).await;
    assert_eq!(run.code, 0, "{}", run.human);
    assert!(run.human.starts_with("Queued"), "{}", run.human);
    assert_eq!(
        rig.run(&["robustness", &alpha, "--run", "nonsense"]).await.code,
        EXIT_FAILURE
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn providers_an_autopilot_and_the_crew_board_from_the_command_line() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(rig.run(&["catalog", "sync", "--fields"]).await.code, 0);

    // Providers: presets listed, one added, routed to a role, removed.
    let list = rig.run(&["ai", "provider", "list"]).await;
    assert_eq!(list.code, 0, "{}", list.human);
    assert!(list.json["presets"].as_array().unwrap().len() >= 10);
    let added = rig
        .run(&["ai", "provider", "add", "oa", "--preset", "openai"])
        .await;
    assert_eq!(added.code, 0, "{}", added.human);
    assert!(
        added.human.contains("pitwall ai key --provider oa"),
        "{}",
        added.human
    );
    assert_eq!(
        rig.run(&["ai", "provider", "add", "bad id", "--preset", "openai"])
            .await
            .code,
        1
    );
    let routed = rig.run(&["ai", "role", "scrutineer", "--provider", "oa"]).await;
    assert_eq!(routed.json["provider"], "oa", "{}", routed.human);
    assert_eq!(
        rig.run(&["ai", "role", "scrutineer", "--provider", "nope"])
            .await
            .code,
        1
    );
    let status = rig.run(&["ai", "status"]).await;
    assert!(status.human.contains("oa (openai)"), "{}", status.human);
    let charter = rig.run(&["ai", "charter", "engineer"]).await;
    assert!(charter.human.contains("Assignment:"), "{}", charter.human);
    assert_eq!(rig.run(&["ai", "provider", "remove", "oa"]).await.code, 0);

    // An autopilot by the rules: two small missions, then it stops by itself.
    let file = rig.home.path().join("autopilot.json");
    std::fs::write(
        &file,
        serde_json::json!({
            "goal": "USA alphas", "targetShortlisted": 1000, "maxSims": 40, "simsPerMission": 20,
            "maxMissions": 2, "stopAfterDryMissions": 5, "regions": ["USA"], "useAi": false
        })
        .to_string(),
    )
    .unwrap();
    let made = rig
        .run(&["autopilot", "new", "usa", "--file", file.to_str().unwrap()])
        .await;
    assert_eq!(made.code, 0, "{}", made.human);
    let id = made.json["autopilot"]["id"].as_str().unwrap().to_string();
    let ran = rig.run(&["autopilot", "start", &id, "--run"]).await;
    assert_eq!(ran.code, 0, "{}", ran.human);
    assert_eq!(ran.json["autopilot"]["status"], "completed", "{}", ran.human);
    assert_eq!(ran.json["missions"].as_array().unwrap().len(), 2);
    assert!(ran.json["simsUsed"].as_i64().unwrap() <= 40);

    // Its conversation is on the board; a note reaches a role.
    let board = rig.run(&["crew", "show", &id]).await;
    assert!(board.json.as_array().unwrap().len() >= 4, "{}", board.human);
    assert!(board.human.contains("principal"), "{}", board.human);
    let note = rig
        .run(&[
            "crew",
            "note",
            &id,
            "--to",
            "strategist",
            "prefer",
            "analyst",
            "data",
        ])
        .await;
    assert_eq!(note.code, 0, "{}", note.human);
    assert_eq!(
        rig.run(&["crew", "note", &id, "--to", "intern", "x"]).await.code,
        1
    );
    assert!(rig.run(&["crew", "threads"]).await.human.contains(&id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn templates_from_the_command_line() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(rig.run(&["catalog", "sync", "--fields"]).await.code, 0);

    // A new system has no templates.
    let list = rig.run(&["template", "list"]).await;
    assert_eq!(list.code, 0, "{}", list.human);
    assert!(list.json.as_array().unwrap().is_empty(), "{}", list.human);
    assert!(list.human.contains("No templates yet"), "{}", list.human);

    // Any expression becomes yours.
    let reversal = rig
        .run(&[
            "template",
            "save",
            "--name",
            "Short-term reversal",
            // `=` keeps an expression that starts with a minus from reading as a flag.
            "--expression=-rank(ts_delta(close, 5))",
            "--rationale",
            "Short moves partly revert.",
        ])
        .await;
    assert_eq!(reversal.code, 0, "{}", reversal.human);
    assert_eq!(reversal.json["template"], "-rank(ts_delta({f1}, {w}))");
    assert_eq!(reversal.json["origin"], "yours");
    let id = reversal.json["id"].as_str().unwrap().to_string();
    let list = rig.run(&["template", "list"]).await;
    assert!(
        list.human.contains(&id) && list.human.contains("yours"),
        "{}",
        list.human
    );

    // By hand, then simulated: the runs count for the template.
    let filled = rig
        .run(&[
            "template", "fill", &id, "--value", "f1=close", "--value", "w=5", "--value", "w=21", "--region",
            "USA", "--run",
        ])
        .await;
    assert_eq!(filled.code, 0, "{}", filled.human);
    assert_eq!(
        filled.json["instances"].as_array().unwrap().len(),
        2,
        "{}",
        filled.human
    );
    assert!(
        filled.human.contains("Queued 2 simulation(s)"),
        "{}",
        filled.human
    );
    let bad = rig
        .run(&[
            "template",
            "fill",
            &id,
            "--strategy",
            "loudest",
            "--region",
            "USA",
        ])
        .await;
    assert_ne!(bad.code, 0);

    // Windows become slots of their own.
    let saved = rig
        .run(&[
            "template",
            "save",
            "--name",
            "Two-window momentum",
            "--expression",
            "rank(ts_mean(close, 5) - ts_mean(close, 63))",
            "--rationale",
            "Short trend over long.",
        ])
        .await;
    assert_eq!(saved.code, 0, "{}", saved.human);
    assert_eq!(
        saved.json["template"],
        "rank(ts_mean({f1}, {w}) - ts_mean({f1}, {w2}))"
    );
    assert_eq!(saved.json["origin"], "yours");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hypotheses_from_the_command_line() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(rig.run(&["sync", "access"]).await.code, 0);

    let new = rig
        .run(&[
            "hypothesis",
            "new",
            "--title",
            "Volume reversal",
            "--mechanism",
            "Liquidity providers are paid",
            "--sign",
            "+",
            "--kill",
            "IS Sharpe below 1 after 10 sims",
            "--budget",
            "10",
        ])
        .await;
    assert_eq!(new.code, 0, "{}", new.human);
    let id = new.json["hypothesis"]["id"].as_str().unwrap().to_string();
    let sealed = rig.run(&["hypothesis", "seal", &id]).await;
    assert_eq!(sealed.json["hypothesis"]["status"], "active", "{}", sealed.human);
    assert_ne!(
        rig.run(&["hypothesis", "edit", &id, "--title", "changed"])
            .await
            .code,
        0,
        "sealed is frozen"
    );

    // A simulation filed under it counts against its budget.
    let run = rig
        .run_with(
            &["simulate", "--wait", "--hypothesis", &id],
            "-rank(ts_delta(volume, 5))",
            "",
        )
        .await;
    assert_eq!(run.code, 0, "{}", run.human);
    let shown = rig.run(&["hypothesis", "show", &id]).await;
    assert_eq!(shown.json["counts"]["total"], 1, "{}", shown.human);
    assert!(shown.json["integrity"]["sharpe"].is_number(), "{}", shown.human);

    // A parked hypothesis takes no new trials.
    let parked = rig
        .run(&[
            "hypothesis",
            "decide",
            &id,
            "park",
            "--why",
            "waiting for new data",
        ])
        .await;
    assert_eq!(parked.json["hypothesis"]["status"], "parked", "{}", parked.human);
    let refused = rig
        .run_with(
            &["simulate", "--hypothesis", &id],
            "-rank(ts_delta(volume, 10))",
            "",
        )
        .await;
    assert_ne!(refused.code, 0, "{}", refused.human);
    assert!(refused.human.contains("parked"), "{}", refused.human);

    // A quick run without a hypothesis waits in the inbox until filed.
    rig.run_with(&["simulate", "--wait"], "rank(close)", "").await;
    let unfiled = rig.run(&["hypothesis", "unfiled"]).await;
    let trial = unfiled.json[0]["id"].as_str().unwrap().to_string();
    let filed = rig
        .run(&["hypothesis", "file", &id, &trial, "--why", "same idea"])
        .await;
    assert_eq!(filed.json["filed"], 1, "{}", filed.human);
    assert!(
        rig.run(&["hypothesis", "list"])
            .await
            .human
            .contains("0 trial(s) wait")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_superalpha_lab_from_the_command_line() {
    let rig = Rig::new(false).await;
    rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(rig.run(&["sync", "access"]).await.code, 0);
    let vocab = rig.run(&["super", "vocab"]).await;
    assert!(vocab.human.contains("self_correlation"), "{}", vocab.human);

    let template = [
        "--selection",
        "own && category == \"{c}\"",
        "--var",
        "c=VOLUME,ANALYST,FUNDAMENTAL",
    ];
    let expanded = rig.run(&[&["super", "expand"][..], &template[..]].concat()).await;
    assert_eq!(expanded.code, 0, "{}", expanded.human);
    assert_eq!(expanded.json["selections"].as_array().unwrap().len(), 3);

    // BRAIN counts the alphas each selection picks; nothing is simulated.
    let counted = rig
        .run(&[&["super", "count", "--region", "USA"][..], &template[..]].concat())
        .await;
    assert_eq!(counted.code, 0, "{}", counted.human);
    let counts = counted.json["counts"].as_array().unwrap();
    assert_eq!(counts.len(), 3);
    assert!(counts.iter().all(|c| c["count"].is_u64()), "{}", counted.human);

    let plan = rig
        .run(
            &[
                &[
                    "super",
                    "run",
                    "--dry-run",
                    "--region",
                    "USA",
                    "--combo",
                    "1",
                    "--universes",
                    "TOP3000,TOP1000",
                ][..],
                &template[..],
            ]
            .concat(),
        )
        .await;
    assert_eq!(plan.code, 0, "{}", plan.human);
    assert_eq!(plan.json["requests"].as_array().unwrap().len(), 6);
    let run = rig
        .run(&[&["super", "run", "--region", "USA"][..], &template[..]].concat())
        .await;
    assert_eq!(run.code, 0, "{}", run.human);
    assert!(run.human.contains("Queued 3"), "{}", run.human);
}

#[tokio::test]
async fn backups_from_the_command_line() {
    let rig = Rig::new(false).await;
    assert_eq!(rig.run(&["backup", "list"]).await.code, EXIT_SIGNED_OUT);
    rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(rig.run(&["sync", "access"]).await.code, 0);

    let made = rig.run(&["backup", "create"]).await;
    assert_eq!(made.code, 0, "{}", made.human);
    let name = made.json["name"].as_str().unwrap().to_string();
    let listed = rig.run(&["backup", "list"]).await;
    assert_eq!(
        listed.json["backups"].as_array().unwrap().len(),
        1,
        "{}",
        listed.human
    );

    // Without --yes nothing changes; with it, the state before is kept for undo.
    let dry = rig.run(&["backup", "restore", &name]).await;
    assert_eq!(dry.json["restored"], false);
    let done = rig.run(&["backup", "restore", &name, "--yes"]).await;
    assert_eq!(done.code, 0, "{}", done.human);
    assert_eq!(done.json["undo"]["kind"], "beforeRestore");
    assert_eq!(
        rig.run(&["backup", "list"]).await.json["backups"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_ne!(
        rig.run(&["backup", "restore", "../pitwall.db", "--yes"])
            .await
            .code,
        0
    );
}

#[tokio::test]
async fn the_alpha_tag_from_the_command_line() {
    let rig = Rig::new(false).await;
    assert_eq!(rig.run(&["tag"]).await.code, EXIT_SIGNED_OUT);
    rig.run(&["login", "--email", EMAIL]).await;
    let shown = rig.run(&["tag"]).await;
    assert_eq!(shown.code, 0, "{}", shown.human);
    assert!(shown.json["tag"].as_str().unwrap().starts_with("pitwall_"));
    let chosen = rig.run(&["tag", "--handle", "desk1", "--off"]).await;
    assert_eq!(chosen.json["tag"], "pitwall_desk1");
    assert_eq!(chosen.json["enabled"], false);
    assert!(chosen.human.contains("in(tags, \"pitwall_desk1\")"));
    assert_ne!(rig.run(&["tag", "--handle", "No Spaces"]).await.code, 0);
}

#[tokio::test]
async fn exports_and_shell_completions() {
    let rig = Rig::new(false).await;
    let bash = rig.run(&["completions", "bash"]).await;
    assert_eq!(bash.code, 0);
    assert!(
        bash.human.contains("pitwall") && bash.human.contains("export"),
        "{}",
        &bash.human[..200.min(bash.human.len())]
    );
    assert_eq!(rig.run(&["export", "alphas"]).await.code, EXIT_SIGNED_OUT);
    rig.run(&["login", "--email", EMAIL]).await;
    assert_eq!(rig.run(&["alphas", "sync", "--set", "all"]).await.code, 0);

    let csv = rig.run(&["export", "alphas", "--status", "ACTIVE"]).await;
    assert_eq!(csv.code, 0, "{}", csv.human);
    let lines: Vec<&str> = csv.human.lines().collect();
    assert!(lines[0].starts_with("alpha_id,type,name,region"), "{}", lines[0]);
    assert_eq!(lines.len(), 5, "a header and the four active alphas");
    assert_eq!(csv.json["rows"].as_array().unwrap().len(), 4);

    let path = rig.home.path().join("alphas.jsonl");
    let file = rig
        .run(&[
            "export",
            "alphas",
            "--format",
            "jsonl",
            "--out",
            path.to_str().unwrap(),
        ])
        .await;
    assert_eq!(file.json["rows"], 40, "{}", file.human);
    let first: serde_json::Value =
        serde_json::from_str(std::fs::read_to_string(&path).unwrap().lines().next().unwrap()).unwrap();
    assert!(
        first["alpha_id"].is_string() && first["tags"].is_array(),
        "{first}"
    );

    assert_eq!(
        rig.run(&["export", "hypotheses", "--format", "json"]).await.code,
        0
    );
    assert_ne!(rig.run(&["export", "everything"]).await.code, 0);
    assert_ne!(rig.run(&["export", "trials", "--format", "xlsx"]).await.code, 0);
}

#[tokio::test]
async fn python_alphas_are_checked_and_run_offline_and_signed_out() {
    let rig = Rig::new(false).await;
    let good = "from brain.alphas import alpha\nimport numpy as np\n\n\n@alpha(data=[\"close\"], store=[])\ndef rev(data, store):\n    if data.close.shape[0] < 6:\n        return np.full(data.close.shape[1], np.nan, dtype=np.float32)\n    a = -(data.close[-1] / data.close[-6] - 1)\n    a[~data.universe[-1].astype(bool)] = np.nan\n    return a.astype(np.float32)\n";
    let ok = rig.run_with(&["py", "check"], good, "").await;
    assert_eq!(ok.code, 0, "{}", ok.human);
    assert!(ok.human.contains("follows BRAIN's rules"), "{}", ok.human);
    let bad = rig
        .run_with(
            &["py", "check"],
            &good.replace("return a.astype(np.float32)", "return a"),
            "",
        )
        .await;
    assert_eq!(bad.code, EXIT_FAILURE);
    assert!(bad.human.contains("PY0008"), "{}", bad.human);
    let t = rig
        .run_with(&["py", "translate"], "rank(-ts_delta(close, 5))", "")
        .await;
    assert_eq!(t.code, 0, "{}", t.human);
    assert!(
        t.human.contains("@alpha") && t.human.contains("lookback 6"),
        "{}",
        t.human
    );
    let g = rig
        .run_with(
            &["py", "translate"],
            "ts_triple_corr(close, volume, returns, 10)",
            "",
        )
        .await;
    assert_eq!(g.code, EXIT_FAILURE);
    assert!(g.human.contains("ts_triple_corr"), "{}", g.human);
    let drafts = rig
        .run_with(&["py", "generate", "close", "volume", "-n", "3"], "", "")
        .await;
    assert_eq!(drafts.code, 0, "{}", drafts.human);
    assert!(
        drafts.human.matches("@alpha(data=[").count() == 3 && drafts.human.contains("does not simulate"),
        "{}",
        drafts.human
    );
    let ran = rig
        .run_with(&["py", "run", "--days", "12", "--lookback", "8"], good, "")
        .await;
    // Without Python and NumPy here the run says so; with them it runs every day.
    if ran.code == 0 {
        assert!(ran.human.contains("Ran 12 days"), "{}", ran.human);
    } else {
        assert!(
            ran.human.starts_with("python") || ran.human.starts_with("numpy"),
            "{}",
            ran.human
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn research_runs_start_from_the_terminal_and_say_what_they_need() {
    let rig = Rig::new(false).await;
    rig.run_with(
        &["login", "--email", EMAIL, "--password-stdin"],
        &format!("{PASSWORD}\n"),
        "",
    )
    .await;
    assert_eq!(rig.run(&["sync", "access"]).await.code, 0);
    let refused = rig
        .run(&[
            "research",
            "start",
            "reversal",
            "--region",
            "MARS",
            "--universe",
            "TOP3000",
        ])
        .await;
    assert_eq!(refused.code, 1, "{}", refused.human);
    let made = rig
        .run(&[
            "research",
            "start",
            "short-term",
            "reversal",
            "--region",
            "usa",
            "--universe",
            "top3000",
            "--budget",
            "5",
        ])
        .await;
    assert_eq!(made.code, 0, "{}", made.human);
    let id = made.json["id"].as_str().unwrap().to_string();
    let listed = rig.run(&["research", "list"]).await;
    assert!(listed.human.contains("short-term reversal"), "{}", listed.human);

    // No AI provider is set up: the Scout says so, and the run ends there.
    let worked = rig.run(&["research", "work"]).await;
    assert_eq!(worked.code, 0, "{}", worked.human);
    let shown = rig.run(&["research", "show", &id]).await;
    assert_eq!(shown.json["run"]["status"], "failed", "{}", shown.human);
    assert!(shown.human.contains("AI provider"), "{}", shown.human);
    assert_eq!(
        rig.run(&["research", "report", &id]).await.code,
        1,
        "no report yet"
    );
    assert_eq!(
        rig.run(&["research", "work", "--stage", "pilot"]).await.code,
        1,
        "not an agent"
    );
    assert_eq!(rig.run(&["research", "delete", &id]).await.code, 0);
    assert!(
        rig.run(&["research", "list"])
            .await
            .json
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ladder_finder_record_and_power_pool_run_from_the_terminal() {
    let rig = Rig::new(false).await;
    rig.run_with(
        &["login", "--email", EMAIL, "--password-stdin"],
        &format!("{PASSWORD}\n"),
        "",
    )
    .await;
    let all = rig.run(&["sync", "all"]).await;
    assert_eq!(all.code, 0, "{}", all.human);
    assert_eq!(rig.run(&["catalog", "sync", "--fields"]).await.code, 0);
    // Rung 0: close through every operator the account lists, each as its signature reads.
    let rung = rig
        .run(&[
            "ladder",
            "rung",
            "--field",
            "close",
            "--region",
            "USA",
            "--universe",
            "TOP3000",
        ])
        .await;
    assert_eq!(rung.code, 0, "{}", rung.human);
    assert!(
        rung.human.contains("Rung 0:") && rung.human.contains("ts_rank(close, "),
        "{}",
        rung.human
    );
    // Two-input operators pair the field with a transformation of itself.
    assert!(
        rung.human.contains("ts_corr(close, ts_delta(close, 1), "),
        "{}",
        rung.human
    );
    assert!(rung.json["items"].as_array().is_some_and(|a| a.len() >= 10));
    let bad = rig
        .run(&["ladder", "rung", "--field", "close", "--operators", "most"])
        .await;
    assert_eq!(bad.code, EXIT_FAILURE, "{}", bad.human);
    // Simulated and judged, with the command for the next rung.
    let sim = rig
        .run(&[
            "ladder",
            "rung",
            "--field",
            "close",
            "--only",
            "rank",
            "--only",
            "ts_rank",
            "--only",
            "ts_delta",
            "--simulate",
        ])
        .await;
    assert_eq!(sim.code, 0, "{}", sim.human);
    // Rung 0 is one simple form per operator (rank's other forms come at later rungs): rank,
    // ts_rank and ts_delta.
    assert!(
        sim.json["judged"].as_array().is_some_and(|a| a.len() == 3),
        "{}",
        sim.human
    );
    assert!(
        sim.human.contains("Next rung: pitwall ladder rung --rung 1") || sim.human.contains("Target reached"),
        "{}",
        sim.human
    );
    // Every call and what came back: BRAIN's, here, from the rungs simulated above.
    let log = rig.run(&["log", "--source", "brain", "--limit", "2000"]).await;
    assert_eq!(log.code, 0, "{}", log.human);
    assert!(
        log.human.contains("brain") && log.human.contains("/simulations"),
        "{}",
        log.human
    );
    let ops = rig.run(&["ladder", "operators"]).await;
    assert_eq!(ops.code, 0, "{}", ops.human);
    assert!(
        ops.human.contains("operators the ladder can run") && ops.human.contains("audit"),
        "{}",
        ops.human
    );
    let found = rig
        .run(&[
            "fields",
            "untapped",
            "--max-users",
            "100000",
            "--min-history",
            "0",
        ])
        .await;
    assert_eq!(found.code, 0, "{}", found.human);
    assert!(
        found.json["considered"].as_u64().is_some_and(|n| n > 0),
        "{}",
        found.human
    );
    let record = rig.run(&["fields", "record", "--all"]).await;
    assert_eq!(record.code, 0, "{}", record.human);
    let pp = rig.run(&["powerpool"]).await;
    assert_eq!(pp.code, 0, "{}", pp.human);
    assert!(pp.human.contains("picked"), "{}", pp.human);
    let genius = rig.run(&["pool", "genius"]).await;
    assert_eq!(genius.code, 0, "{}", genius.human);
}
