//! Research agents in the desktop app (see `pw_auto::agents`). Each agent (Scout, Strategist,
//! Engineer, Analyst, Scribe) runs as its own process: this executable started with
//! `--agent <stage> --db <the account's database>`. A process claims its agent's steps from the
//! task engine with a lease and a heartbeat, so a process that dies loses nothing: the app starts
//! another, and the step is taken over. The processes read your AI keys from the OS keychain
//! themselves (they never pass through the app or the web view) and stop when the app closes.
//! Simulations they queue run in the app's Race queue, like any other; nothing is submitted.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pw_auto::agents::{self, Agents, Stage, StartRequest};
use pw_auto::web::{self, Web};
use pw_session::secrets::SecretStore;
use pw_store::Store;
use pw_store::agents::{ResearchRun, ResearchSource, ResearchStep, ResearchTrial};
use serde::Serialize;
use serde_json::Value;

use crate::core::{CmdResult, CommandError, Core};

fn invalid(m: impl Into<String>) -> CommandError {
    CommandError::new("invalid", m)
}

/// The agent processes this app started.
#[derive(Default)]
pub struct Procs {
    inner: std::sync::Mutex<ProcState>,
}

#[derive(Default)]
struct ProcState {
    /// The database they work on (the signed-in account's).
    db: Option<PathBuf>,
    running: HashMap<Stage, Proc>,
    /// Starts per agent, so one that keeps dying is not restarted in a tight loop.
    starts: HashMap<Stage, (u32, i64)>,
    last_error: Option<String>,
    /// Checks in a row that found no run to work on.
    idle: u32,
}

struct Proc {
    child: Child,
    started_at: i64,
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether this app starts agent processes: not in tests, not when `PITWALL_AGENTS=off`.
fn may_spawn() -> bool {
    !cfg!(test) && std::env::var("PITWALL_AGENTS").map_or(true, |v| v != "off")
}

impl Procs {
    /// Starts every agent that is not running for `db` (restarting one at most once a minute).
    fn ensure(&self, db: &Path, home: &Path) {
        if !may_spawn() {
            return;
        }
        let Ok(mut st) = self.inner.lock() else { return };
        st.idle = 0;
        if st.db.as_deref() != Some(db) {
            st.running.clear();
            st.starts.clear();
            st.db = Some(db.to_path_buf());
        }
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                st.last_error = Some(format!("cannot find this app's executable: {e}"));
                return;
            }
        };
        let logs = home.join("logs");
        let _ = std::fs::create_dir_all(&logs);
        let now = pw_store::now_ms();
        for stage in Stage::ALL {
            if let Some(p) = st.running.get_mut(&stage) {
                match p.child.try_wait() {
                    Ok(None) => continue,
                    Ok(Some(code)) => {
                        tracing::warn!("the research {} stopped ({code})", stage.title());
                        st.last_error = Some(format!(
                            "the {} stopped ({code}); see {}",
                            stage.title(),
                            logs.join(format!("agent-{}.log", stage.as_str())).display()
                        ));
                    }
                    Err(_) => continue,
                }
                st.running.remove(&stage);
            }
            let (n, at) = st.starts.get(&stage).copied().unwrap_or((0, 0));
            if n > 0 && now - at < 60_000 {
                continue;
            }
            let log = std::fs::File::create(logs.join(format!("agent-{}.log", stage.as_str())));
            let mut cmd = Command::new(&exe);
            cmd.arg("--agent")
                .arg(stage.as_str())
                .arg("--db")
                .arg(db)
                // Their end of this pipe closes when the app does: they stop then.
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(log.map(Stdio::from).unwrap_or_else(|_| Stdio::null()));
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // No console window per agent.
                cmd.creation_flags(0x0800_0000);
            }
            match cmd.spawn() {
                Ok(child) => {
                    st.running.insert(
                        stage,
                        Proc {
                            child,
                            started_at: now,
                        },
                    );
                    st.starts.insert(stage, (n + 1, now));
                }
                Err(e) => {
                    st.last_error = Some(format!("could not start the {}: {e}", stage.title()));
                    st.starts.insert(stage, (n + 1, now));
                }
            }
        }
    }

    /// Stops every agent process.
    fn stop_all(&self) {
        if let Ok(mut st) = self.inner.lock() {
            st.running.clear();
            st.starts.clear();
        }
    }

    /// A check found no run to work on: after a few in a row the processes stop (they start again
    /// with the next run).
    fn idle(&self) {
        if let Ok(mut st) = self.inner.lock() {
            st.idle += 1;
            if st.idle >= 3 && !st.running.is_empty() {
                st.running.clear();
                st.starts.clear();
            }
        }
    }

    fn view(&self) -> (Vec<AgentView>, Option<String>) {
        let Ok(mut st) = self.inner.lock() else {
            return (Vec::new(), None);
        };
        let views = Stage::ALL
            .iter()
            .map(|s| {
                let (pid, since, running) = match st.running.get_mut(s) {
                    Some(p) => (
                        Some(p.child.id()),
                        Some(p.started_at),
                        matches!(p.child.try_wait(), Ok(None)),
                    ),
                    None => (None, None, false),
                };
                AgentView {
                    stage: *s,
                    title: s.title(),
                    seat: s.seat().as_str(),
                    running,
                    pid,
                    since,
                }
            })
            .collect();
        (views, st.last_error.clone())
    }
}

/// One agent process.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentView {
    pub stage: Stage,
    pub title: &'static str,
    /// The crew seat whose provider and model it uses.
    pub seat: &'static str,
    pub running: bool,
    pub pid: Option<u32>,
    pub since: Option<i64>,
}

/// A run in the list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchRunView {
    #[serde(flatten)]
    pub run: ResearchRun,
    pub sources: usize,
    pub trials: usize,
    pub done: usize,
    pub promising: usize,
    pub best_sharpe: Option<f64>,
}

/// The research agents' screen.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRunsOverview {
    pub agents: Vec<AgentView>,
    /// Why an agent is not running, when one could not start or stopped.
    pub agent_error: Option<String>,
    /// The browser the Scout renders pages with (its file name), if one is installed.
    pub browser: Option<String>,
    /// Whether PDFs can be read (`pdftotext` is installed).
    pub pdf: bool,
    /// Who answers for the agents (the crew's providers), or `rules` when no AI is set up.
    pub crew: String,
    pub runs: Vec<ResearchRunView>,
}

/// One run in full.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResearchDetail {
    pub run: ResearchRun,
    pub sources: Vec<ResearchSource>,
    pub steps: Vec<ResearchStep>,
    pub trials: Vec<ResearchTrial>,
    pub hypotheses: Vec<HypothesisLine>,
    /// The Analyst's latest verdicts: `[{trialId, verdict, why}]`.
    pub verdicts: Value,
    /// The fields the Scout picked for the run, each with its coverage, history, crowding and why;
    /// and those it turned down: `[{id, why}]`.
    pub fields: Value,
    pub rejected: Value,
    /// The data category it fills: `{id, label}` (null: every category).
    pub category: Value,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HypothesisLine {
    pub id: String,
    pub title: String,
    pub mechanism: String,
    pub kill_criteria: String,
    pub expected_sign: Option<i8>,
    pub status: String,
    /// The Analyst's word: `supported`, `unclear` or `killed`.
    pub judged: Option<String>,
    pub why: Option<String>,
}

fn verdict_of<'a>(verdicts: &'a Value, trial: &str) -> Option<&'a str> {
    verdicts
        .as_array()?
        .iter()
        .find(|v| v["trialId"].as_str() == Some(trial))?["verdict"]
        .as_str()
}

fn run_view(store: &Store, run: ResearchRun) -> CmdResult<ResearchRunView> {
    let trials = store.research_trials(&run.id)?;
    let memory = store.research_memory(&run.id)?;
    Ok(ResearchRunView {
        sources: store.research_sources(&run.id)?.len(),
        done: trials.iter().filter(|t| t.state == "done").count(),
        promising: trials
            .iter()
            .filter(|t| verdict_of(&memory["verdicts"], &t.trial_id) == Some("promising"))
            .count(),
        best_sharpe: trials.iter().filter_map(|t| t.sharpe).reduce(f64::max),
        trials: trials.len(),
        run,
    })
}

impl Core {
    fn agents_db(&self, user_id: &str) -> PathBuf {
        pw_store::paths::account_db(self.home(), user_id)
    }

    /// Starts the agent processes when a run needs them, stops them when none has for a while.
    pub(crate) fn tend_agents(&self, user_id: &str, store: &Store) {
        let live = store
            .research_runs()
            .map(|r| {
                r.iter()
                    .any(|r| matches!(r.status.as_str(), "running" | "waiting"))
            })
            .unwrap_or(false);
        if live {
            self.agent_procs().ensure(&self.agents_db(user_id), self.home());
        } else {
            self.agent_procs().idle();
        }
    }

    /// Keeps the agent processes in step with the runs while the app is open.
    pub async fn keep_agents(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            if !matches!(self.session().state(), pw_session::SessionState::Active(_)) {
                continue;
            }
            if let Ok((cap, store)) = self.gate().await {
                self.tend_agents(cap.user_id(), &store);
            }
        }
    }

    pub async fn agent_runs(&self) -> CmdResult<AgentRunsOverview> {
        let (cap, store) = self.gate().await?;
        self.tend_agents(cap.user_id(), &store);
        let runs = store
            .research_runs()?
            .into_iter()
            .map(|r| run_view(&store, r))
            .collect::<CmdResult<Vec<_>>>()?;
        let (agents, agent_error) = self.agent_procs().view();
        let crew = self.research().label();
        Ok(AgentRunsOverview {
            agents,
            agent_error,
            browser: web::find_browser().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())),
            pdf: web::has_pdftotext(),
            crew,
            runs,
        })
    }

    pub async fn agent_run(&self, id: &str) -> CmdResult<ResearchDetail> {
        let (_, store) = self.gate().await?;
        let run = store.research_run(id)?;
        let memory = store.research_memory(id)?;
        let judged: HashMap<String, (String, String)> = memory["judged"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|h| {
                Some((
                    h["hypothesisId"].as_str()?.to_string(),
                    (
                        h["status"].as_str().unwrap_or("").to_string(),
                        h["why"].as_str().unwrap_or("").to_string(),
                    ),
                ))
            })
            .collect();
        let hypotheses = store
            .research_links(id, "hypothesis")?
            .into_iter()
            .filter_map(|h| store.hypothesis(&h).ok())
            .map(|h| HypothesisLine {
                judged: judged.get(&h.id).map(|j| j.0.clone()),
                why: judged.get(&h.id).map(|j| j.1.clone()),
                id: h.id,
                title: h.draft.title,
                mechanism: h.draft.mechanism,
                kill_criteria: h.draft.kill_criteria,
                expected_sign: h.draft.expected_sign,
                status: h.status.as_str().to_string(),
            })
            .collect();
        Ok(ResearchDetail {
            sources: store.research_sources(id)?,
            steps: store.research_steps(id, 200)?,
            trials: store.research_trials(id)?,
            hypotheses,
            verdicts: memory["verdicts"].clone(),
            fields: memory["fields"].clone(),
            rejected: memory["rejected"].clone(),
            category: memory["category"].clone(),
            run,
        })
    }

    pub async fn agent_run_start(&self, req: StartRequest) -> CmdResult<String> {
        let (cap, store) = self.gate().await?;
        if pw_auto::methods::disabled(&store).contains("ai.direction") {
            return Err(CommandError::new(
                "invalid",
                "AI direction is turned off (Settings → Methods): turn it on to let the research agents choose a direction",
            ));
        }
        // Connected now, so the overview says who answers.
        self.ensure_crew(cap.user_id(), &store, false).await;
        let id = agents::start(&store, &req).map_err(invalid)?;
        self.tend_agents(cap.user_id(), &store);
        Ok(id)
    }

    pub async fn agent_run_stop(&self, id: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        agents::stop(&store, id).map_err(invalid)
    }

    pub async fn agent_run_delete(&self, id: &str) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        agents::delete(&store, id).map_err(invalid)
    }

    /// Restarts the agent processes (after you change AI providers, they also pick it up within
    /// five minutes by themselves).
    pub async fn agents_restart(&self) -> CmdResult<AgentRunsOverview> {
        self.agent_procs().stop_all();
        self.agent_runs().await
    }
}

// ── The agent process ────────────────────────────────────────────────────────────────────────

/// `--agent <stage[,stage]> --db <path>`: this process is a research agent.
pub fn agent_mode() -> Option<(Vec<Stage>, PathBuf)> {
    let args: Vec<String> = std::env::args().collect();
    let at = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let stages: Vec<Stage> = at("--agent")?.split(',').filter_map(Stage::parse).collect();
    let db = PathBuf::from(at("--db")?);
    (!stages.is_empty()).then_some((stages, db))
}

/// Runs research agents until the app that started this process closes.
pub fn run_agent(stages: Vec<Stage>, db: PathBuf) -> i32 {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("cannot start: {e}");
            return 1;
        }
    };
    rt.block_on(async move {
        let store = match Store::open(&db) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                eprintln!("cannot open {}: {e}", db.display());
                return 1;
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        {
            // The app's end of stdin closes when it exits, however it exits.
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 64];
                let mut input = std::io::stdin();
                loop {
                    match input.read(&mut buf) {
                        Ok(0) | Err(_) => {
                            stop.store(true, Ordering::Relaxed);
                            break;
                        }
                        Ok(_) => {}
                    }
                }
            });
        }
        let secrets: Arc<dyn SecretStore> = Arc::new(pw_session::secrets::KeychainStore);
        let keys = move |id: &str| secrets.get(pw_ai::KEYCHAIN_SERVICE, id).ok().flatten();
        let names: Vec<&str> = stages.iter().map(|s| s.as_str()).collect();
        let owner = format!("agent-{}-{}", names.join("+"), std::process::id());
        eprintln!("research agent {} started", names.join(", "));
        while !stop.load(Ordering::Relaxed) {
            // The crew again every few minutes, so a provider you set up meanwhile is used.
            let (crew, who) = pw_auto::connect_crew(store.clone(), &keys).await;
            eprintln!("crew: {who}");
            let agents = Agents::new(store.clone(), crew, Web::new());
            let until = Instant::now() + Duration::from_secs(300);
            while !stop.load(Ordering::Relaxed) && Instant::now() < until {
                match agents.work_one(&owner, &stages).await {
                    Ok(true) => {}
                    Ok(false) => tokio::time::sleep(Duration::from_secs(2)).await,
                    Err(e) => {
                        eprintln!("{e}");
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                }
            }
        }
        eprintln!("research agent {} stopped: the app closed", names.join(", "));
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_are_not_started_from_tests() {
        assert!(!may_spawn());
        let p = Procs::default();
        p.ensure(Path::new("/nowhere/pitwall.db"), Path::new("/nowhere"));
        let (views, err) = p.view();
        assert_eq!(views.len(), 5);
        assert!(views.iter().all(|v| !v.running && v.pid.is_none()));
        assert!(err.is_none());
    }
}
