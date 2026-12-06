//! Keeping the computer awake while research runs, so an overnight run is not cut short by the
//! system going to sleep: while simulations are queued or with BRAIN, or campaigns and syncs run,
//! a small helper the operating system provides asks it not to sleep (the screen may still turn
//! off). The helper ends as soon as the work does, and on its own if Pitwall quits.
//!
//! - Linux: `systemd-inhibit` (idle and sleep), around a `tail --pid` that ends with Pitwall.
//! - macOS: `caffeinate -i -w <pid>`.
//! - Windows: a hidden PowerShell that holds `SetThreadExecutionState(ES_SYSTEM_REQUIRED)` while
//!   Pitwall runs.

use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use pw_session::SessionState;
use pw_store::tasks::{TaskFilter, TaskState};

use crate::core::{CmdResult, Core};

pub(crate) const KEEP_AWAKE_KEY: &str = "app.keepAwake";

/// Starts the helper that keeps the system awake; `None` when this system has none.
fn spawn() -> Option<Child> {
    let pid = std::process::id().to_string();
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new("caffeinate");
        c.args(["-i", "-w", &pid]);
        c
    } else if cfg!(windows) {
        let script = format!(
            "$t = Add-Type -MemberDefinition '[DllImport(\"kernel32.dll\")] public static extern uint SetThreadExecutionState(uint f);' -Name P -Namespace PitwallAwake -PassThru; \
             while (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ $t::SetThreadExecutionState(0x80000001) | Out-Null; Start-Sleep -Seconds 30 }}"
        );
        let mut c = Command::new("powershell");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ]);
        no_window(&mut c);
        c
    } else {
        let mut c = Command::new("systemd-inhibit");
        c.args([
            "--what=idle:sleep",
            "--who=Pitwall",
            "--why=Simulations and research are running",
            "--mode=block",
            "tail",
            &format!("--pid={pid}"),
            "-f",
            "/dev/null",
        ]);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match cmd.spawn() {
        Ok(child) => Some(child),
        Err(e) => {
            tracing::warn!("could not keep the computer awake: {e}");
            None
        }
    }
}

#[cfg(windows)]
fn no_window(c: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    // CREATE_NO_WINDOW: no console flashes up.
    c.creation_flags(0x0800_0000);
}

#[cfg(not(windows))]
fn no_window(_: &mut Command) {}

impl Core {
    /// Whether the computer is kept awake while research runs (on unless you turned it off).
    pub async fn keep_awake_get(&self) -> CmdResult<bool> {
        let (_, store) = self.gate().await?;
        Ok(store.meta(KEEP_AWAKE_KEY)?.as_deref() != Some("off"))
    }

    pub async fn keep_awake_set(&self, on: bool) -> CmdResult<bool> {
        let (_, store) = self.gate().await?;
        store.set_meta(KEEP_AWAKE_KEY, if on { "on" } else { "off" })?;
        self.keep_awake.store(on, Ordering::Relaxed);
        Ok(on)
    }

    /// Holds the system awake while there is work (simulations queued or with BRAIN, campaigns or
    /// syncs running) and you are signed in, and lets it sleep again when there is none.
    pub async fn run_keep_awake(self: Arc<Self>) {
        let mut helper: Option<Child> = None;
        let mut unavailable = false;
        loop {
            let mut busy = false;
            if matches!(self.session().state(), SessionState::Active(_))
                && let Ok((_, store)) = self.gate().await
            {
                self.keep_awake.store(
                    store.meta(KEEP_AWAKE_KEY).ok().flatten().as_deref() != Some("off"),
                    Ordering::Relaxed,
                );
                let counts = store.queue_counts().ok();
                // Running work, or work due within ten minutes (a retry an hour away does not keep
                // the computer up).
                let soon = pw_store::now_ms() + 600_000;
                let running = store
                    .tasks(&TaskFilter {
                        states: vec![TaskState::Running, TaskState::Queued],
                        ..TaskFilter::default()
                    })
                    .map(|t| {
                        t.iter()
                            .any(|t| t.state == TaskState::Running || t.not_before <= soon)
                    })
                    .unwrap_or(false);
                busy = running || counts.is_some_and(|c| c.queued + c.sending + c.sent > 0);
            }
            let want = busy && self.keep_awake.load(Ordering::Relaxed);
            // A helper that ended by itself is started again while there is work.
            if let Some(c) = helper.as_mut()
                && c.try_wait().ok().flatten().is_some()
            {
                helper = None;
            }
            match (want, helper.is_some()) {
                (true, false) if !unavailable => {
                    helper = spawn();
                    if helper.is_none() {
                        unavailable = true;
                    } else {
                        tracing::info!("keeping the computer awake while research runs");
                    }
                }
                (false, true) => {
                    if let Some(mut c) = helper.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    tracing::info!("research finished; the computer may sleep again");
                }
                _ => {}
            }
            tokio::time::sleep(Duration::from_secs(20)).await;
        }
    }
}
