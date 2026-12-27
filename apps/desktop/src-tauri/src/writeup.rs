//! The write-up of a passing alpha (rewrite with named steps, description, re-simulation, the name
//! and description written on BRAIN, the submission check). Submitting stays your click.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pw_auto::writeup::{self, Draft, WriteupView};

use crate::core::{CmdResult, CommandError, Core};

/// How often a running write-up is moved on, and for how long at most.
const TICK: Duration = if cfg!(test) {
    Duration::from_millis(200)
} else {
    Duration::from_secs(15)
};
const MAX_WAIT: Duration = Duration::from_secs(4 * 3600);

fn invalid(m: impl Into<String>) -> CommandError {
    CommandError::new("invalid", m)
}

/// Alphas whose write-up is being moved on right now (one mover each).
fn moving() -> &'static Mutex<HashSet<String>> {
    static MOVING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    MOVING.get_or_init(|| Mutex::new(HashSet::new()))
}

impl Core {
    async fn writeup_catalog(&self) -> CmdResult<(Arc<pw_store::Store>, Option<Arc<pw_fx::MemoryCatalog>>)> {
        let (_, store) = self.gate().await?;
        let catalog = self.compiler_catalog(&store).await?;
        Ok((store, catalog))
    }

    /// The write-up of an alpha as it stands (state `none` when none was started).
    pub async fn writeup_view(&self, alpha_id: &str) -> CmdResult<WriteupView> {
        let (store, catalog) = self.writeup_catalog().await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        writeup::view(&store, cat, alpha_id.trim()).map_err(invalid)
    }

    /// The AI writes the draft (names, comment, description), checked against the alpha.
    pub async fn writeup_write(&self, alpha_id: &str) -> CmdResult<WriteupView> {
        let (store, catalog) = self.writeup_catalog().await?;
        let cat: &(dyn pw_fx::Catalog + Sync) = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        let (crew, _label) = pw_auto::connect_crew(store.clone(), &self.keys()).await;
        let out = writeup::write(&store, cat, crew.as_ref(), alpha_id.trim()).await;
        if out.as_ref().is_ok_and(|view| view.from_ai) {
            self.notify("ai", "Alpha write-up ready", format!("Review the checked draft for {alpha_id} in Alphas."));
        }
        self.flush_calls().await;
        out.map_err(invalid)
    }

    /// Saves your edits to the draft.
    pub async fn writeup_save(&self, alpha_id: &str, draft: Draft) -> CmdResult<WriteupView> {
        let (store, catalog) = self.writeup_catalog().await?;
        let cat: &dyn pw_fx::Catalog = match &catalog {
            Some(c) => c.as_ref(),
            None => &pw_fx::NoCatalog,
        };
        writeup::save(&store, cat, alpha_id.trim(), &draft).map_err(invalid)
    }

    /// Queues the rewritten code and moves the write-up on in the background until it is ready.
    pub async fn writeup_queue(self: &Arc<Self>, alpha_id: &str) -> CmdResult<WriteupView> {
        let id = alpha_id.trim().to_string();
        let view = {
            let (store, catalog) = self.writeup_catalog().await?;
            let cat: &dyn pw_fx::Catalog = match &catalog {
                Some(c) => c.as_ref(),
                None => &pw_fx::NoCatalog,
            };
            writeup::queue(&store, cat, &id).map_err(invalid)?
        };
        self.writeup_follow(id);
        Ok(view)
    }

    /// Moves the write-up on now (also started again by opening it after a restart).
    pub async fn writeup_advance(self: &Arc<Self>, alpha_id: &str) -> CmdResult<WriteupView> {
        let id = alpha_id.trim().to_string();
        let view = self.writeup_view(&id).await?;
        if matches!(view.state.as_str(), "queued" | "described") {
            self.writeup_follow(id);
        }
        Ok(view)
    }

    /// Follows one write-up in the background: every few seconds it is moved on, until it is
    /// ready, failed or no longer waiting.
    fn writeup_follow(self: &Arc<Self>, alpha_id: String) {
        {
            let Ok(mut m) = moving().lock() else { return };
            if !m.insert(alpha_id.clone()) {
                return;
            }
        }
        let core = self.clone();
        tauri::async_runtime::spawn(async move {
            let started = std::time::Instant::now();
            loop {
                let state = match core.gate().await {
                    Ok((_, store)) => {
                        let r =
                            writeup::advance(core.session(), &store, Some(core.governor()), &alpha_id).await;
                        core.flush_calls().await;
                        if let Err(e) = r {
                            tracing::warn!("write-up of {alpha_id}: {e}");
                        }
                        store.writeup(&alpha_id).ok().flatten().map(|w| w.state)
                    }
                    Err(_) => Some("queued".to_string()),
                };
                match state.as_deref() {
                    Some("ready") => {
                        core.notify(
                            "writeup",
                            "Write-up ready",
                            format!("{alpha_id}: the rewrite is the same alpha and is described on BRAIN. Run its submission check when you are ready."),
                        );
                        break;
                    }
                    Some("mismatch") | Some("failed") => {
                        core.notify(
                            "writeup",
                            "Write-up stopped",
                            format!("{alpha_id}: open the alpha's write-up to see why."),
                        );
                        break;
                    }
                    Some("queued") | Some("described") if started.elapsed() < MAX_WAIT => {}
                    _ => break,
                }
                tokio::time::sleep(TICK).await;
            }
            if let Ok(mut m) = moving().lock() {
                m.remove(&alpha_id);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::collections::BTreeMap;

    use super::*;
    use pw_auto::race::ManualRequest;
    use pw_brain::Settings;
    use pw_mock_brain::{MockBrain, MockConfig};
    use pw_session::SessionConfig;
    use pw_session::secrets::MemoryStore;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn rewrite_resimulate_describe_and_check_a_passing_alpha() {
        let mock = MockBrain::start(MockConfig {
            email: "r@example.com".into(),
            password: "pw".into(),
            ..MockConfig::default()
        })
        .await
        .unwrap();
        let home = tempfile::tempdir().unwrap();
        let core = Arc::new(
            Core::new(
                home.path().to_path_buf(),
                &mock.base_url(),
                Arc::new(MemoryStore::default()),
                SessionConfig::default(),
            )
            .unwrap(),
        );
        core.session().restore().await;
        core.sign_in("r@example.com", "pw", true).await.unwrap();
        let runner = tokio::spawn(core.clone().run_queue());

        let expression = "-ts_mean(rank(returns), 21)";
        core.sim_queue(
            vec![ManualRequest {
                expression: expression.into(),
                settings: Settings::usa_default(),
                label: None,
                hypothesis_id: None,
                kind: Default::default(),
                selection: None,
                combo: None,
            }],
            false,
        )
        .await
        .unwrap();
        let mut original = None;
        for _ in 0..300 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let o = core.queue_overview(false).await.unwrap();
            if let Some(t) = o.trials.iter().find(|t| t.state == "done") {
                original = t.alpha_id.clone();
                break;
            }
        }
        let original = original.expect("the original simulated");

        // Without an AI the steps get plain names and the text is yours to write.
        let v = core.writeup_write(&original).await.unwrap();
        assert_eq!(v.state, "drafted");
        assert!(!v.from_ai);
        assert_eq!(v.steps.len(), 2);
        assert_eq!(v.steps[1].code, "ts_mean(step1, 21)");
        assert_eq!(v.result_line, "-step2");
        assert!(
            v.problems.iter().any(|p| p.contains("Idea is empty")),
            "{:?}",
            v.problems
        );
        assert!(
            core.writeup_queue(&original).await.is_err(),
            "a draft with problems is not simulated"
        );

        let draft = Draft {
            names: BTreeMap::from([
                (v.steps[0].key.clone(), "return_rank".to_string()),
                (v.steps[1].key.clone(), "smoothed_rank".to_string()),
            ]),
            title: "ReturnRankReversal".into(),
            hypothesis: "Stocks that ranked highest on recent returns tend to give some of it back.".into(),
            implementation: "rank orders returns across stocks each day, ts_mean averages that rank over 21 days, and the sign shorts recent winners.".into(),
            idea: "Recent cross-sectional winners mean-revert, so a stock's average return rank predicts weaker forward returns.".into(),
            data_rationale: "I use returns because daily returns are the most direct record of which stocks have recently outperformed their peers.".into(),
            operator_rationale: "I use rank to compare stocks on the same scale each day and ts_mean over 21 days to keep a steady month-long view instead of one noisy day. The negative sign shorts the names that ranked highest.".into(),
        };
        let v = core.writeup_save(&original, draft).await.unwrap();
        assert!(v.problems.is_empty(), "{:?}", v.problems);
        assert_eq!(v.name, "USA_D1_ReturnRankReversal");
        let code = v.code.clone().unwrap();
        assert!(code.ends_with("return_rank = rank(returns, rate=2);\nsmoothed_rank = ts_mean(return_rank, 21);\n-smoothed_rank"), "{code}");

        let v = core.writeup_queue(&original).await.unwrap();
        assert_eq!(v.state, "queued");
        let mut last = v;
        for _ in 0..300 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            last = core.writeup_view(&original).await.unwrap();
            if matches!(last.state.as_str(), "ready" | "mismatch" | "failed") {
                break;
            }
        }
        assert_eq!(last.state, "ready", "{last:?}");
        assert!(last.comparison.iter().all(|r| r.same), "{:?}", last.comparison);
        let new_id = last.new_alpha_id.clone().unwrap();
        assert_ne!(new_id, original);
        let (_, store) = core.gate().await.unwrap();
        let a = store.alpha(&new_id).unwrap();
        assert_eq!(a.name.as_deref(), Some("USA_D1_ReturnRankReversal"));
        let description = a.regular.as_ref().and_then(|c| c.description.clone()).unwrap();
        assert!(
            description.starts_with("Idea: Recent cross-sectional winners"),
            "{description}"
        );
        assert!(description.contains("Rationale for operators used: I use rank"));
        assert!(a.regular.unwrap().code.unwrap().starts_with("/*\nHYPOTHESIS: "));
        // Neither the submission check nor any correlation was asked of BRAIN; nothing was submitted.
        let record = store.review_record(&new_id).unwrap();
        assert!(record.checks_at.is_none() && record.self_at.is_none() && record.prod_at.is_none());
        assert_ne!(a.status.as_deref(), Some("ACTIVE"));
        runner.abort();
    }
}
