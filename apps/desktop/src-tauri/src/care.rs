//! Data care (roadmap 12.4): backups you can restore, a daily automatic backup, and a warning when
//! the data folder sits in a folder a sync service copies (a live database copied half-written
//! can be corrupted).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use pw_session::SessionState;
use pw_store::backup::{self, BackupInfo, BackupKind};
use pw_store::export::{ExportFilter, ExportFormat, ExportKind};
use pw_store::{Store, paths};
use serde::Serialize;

use crate::core::{CmdResult, CommandError, Core};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataCare {
    /// The signed-in account, whose records these are.
    pub account: String,
    pub folder: String,
    pub database: String,
    /// The database with its write-ahead log.
    pub database_bytes: u64,
    /// The sync service the data folder sits in, if any.
    pub synced: Option<&'static str>,
    pub backups_folder: String,
    pub backups: Vec<BackupInfo>,
    pub keep_auto: usize,
    /// How often an automatic backup is written and how many are kept.
    pub policy: backup::BackupPolicy,
    /// What all the backups take on disk.
    pub backups_bytes: u64,
    /// Work a restore would cut short: simulations in flight and tasks running now.
    pub in_flight: u32,
    pub tasks_running: usize,
}

fn file_bytes(p: &std::path::Path) -> u64 {
    std::fs::metadata(p).map_or(0, |m| m.len())
}

pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> pw_store::Result<T> + Send + 'static,
) -> CmdResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| CommandError::new("internal", e.to_string()))?
        .map_err(CommandError::from)
}

impl Core {
    /// The tag Pitwall puts on the alphas it simulates, and how many carry it.
    pub async fn tag_state(&self) -> CmdResult<pw_store::tags::TagState> {
        let (_, store) = self.gate().await?;
        blocking(move || store.tag_state()).await
    }

    /// Chooses the tag's handle, how alphas are tagged (`handle`, `plain` or `custom` with your own
    /// tags) and whether they are.
    pub async fn tag_set(
        &self,
        handle: Option<String>,
        enabled: Option<bool>,
        mode: Option<String>,
        custom: Option<Vec<String>>,
    ) -> CmdResult<pw_store::tags::TagState> {
        let (_, store) = self.gate().await?;
        blocking(move || {
            if let Some(h) = handle {
                store.set_tag_handle(&h)?;
            }
            if mode.is_some() || custom.is_some() {
                let mode = mode.unwrap_or(store.tag_mode()?);
                store.set_tag_mode(&mode, custom.as_deref())?;
            }
            if let Some(on) = enabled {
                store.set_tagging_enabled(on)?;
            }
            store.tag_state()
        })
        .await
    }

    async fn account_store(&self) -> CmdResult<(Arc<Store>, PathBuf)> {
        let (cap, store) = self.gate().await?;
        Ok((store, paths::account_db(self.home(), cap.user_id())))
    }

    pub async fn data_care(&self) -> CmdResult<DataCare> {
        let (cap, store) = self.gate().await?;
        let db = paths::account_db(self.home(), cap.user_id());
        let counts = store.queue_counts()?;
        let tasks_running = store
            .tasks(&pw_store::tasks::TaskFilter {
                states: vec![pw_store::tasks::TaskState::Running],
                ..Default::default()
            })?
            .len();
        let wal = PathBuf::from(format!("{}-wal", db.display()));
        Ok(DataCare {
            account: cap.user_id().to_string(),
            folder: self.home().display().to_string(),
            database: db.display().to_string(),
            database_bytes: file_bytes(&db) + file_bytes(&wal),
            synced: backup::synced_folder(self.home()),
            backups_folder: backup::backups_dir(&db).display().to_string(),
            backups_bytes: backup::list(&db)?.iter().map(|b| b.bytes).sum(),
            backups: backup::list(&db)?,
            keep_auto: store.backup_policy()?.keep,
            policy: store.backup_policy()?,
            in_flight: counts.sending + counts.sent,
            tasks_running,
        })
    }

    /// The daily clean-up: its policy, its last report, and how many alphas it would thin now.
    pub async fn cleanup_get(&self) -> CmdResult<CleanupView> {
        let (store, _) = self.account_store().await?;
        blocking(move || {
            let policy = store.cleanup_policy()?;
            Ok(CleanupView {
                unpromising: store.unpromising_count(&policy)?,
                local_simulations: store.local_simulation_count()?,
                last: store.last_cleanup()?,
                policy,
            })
        })
        .await
    }

    pub async fn cleanup_set(&self, policy: pw_store::cleanup::CleanupPolicy) -> CmdResult<CleanupView> {
        let (store, _) = self.account_store().await?;
        blocking(move || store.set_cleanup_policy(policy).map(|_| ())).await?;
        self.cleanup_get().await
    }

    /// Runs the clean-up now with the policy as set.
    pub async fn cleanup_now(&self) -> CmdResult<pw_store::cleanup::CleanupReport> {
        let (store, _) = self.account_store().await?;
        blocking(move || {
            let policy = store.cleanup_policy()?;
            store.clean_unpromising(&policy)
        })
        .await
    }

    pub async fn delete_local_simulations(&self) -> CmdResult<u64> {
        let (store, _) = self.account_store().await?;
        blocking(move || store.delete_local_simulations()).await
    }

    /// Sets how often automatic backups are written and how many are kept (older ones go now).
    pub async fn backup_policy_set(&self, policy: backup::BackupPolicy) -> CmdResult<backup::BackupPolicy> {
        let (store, db) = self.account_store().await?;
        blocking(move || store.set_backup_policy(&db, policy)).await
    }

    /// Deletes one backup.
    pub async fn backup_delete(&self, name: String) -> CmdResult<()> {
        let (_, db) = self.account_store().await?;
        blocking(move || backup::delete(&db, &name)).await
    }

    pub async fn backup_now(&self) -> CmdResult<BackupInfo> {
        let (store, db) = self.account_store().await?;
        blocking(move || store.backup(&db, BackupKind::Manual)).await
    }

    /// Restores a backup by name and returns the snapshot taken just before (to undo it).
    pub async fn backup_restore(&self, name: String) -> CmdResult<BackupInfo> {
        let (store, db) = self.account_store().await?;
        let chosen = backup::find(&db, &name)?;
        let undo = blocking(move || store.restore_from(&db, &chosen.path)).await?;
        self.forget_catalog().await;
        self.notifications_get().await.ok();
        Ok(undo)
    }

    /// Says when BRAIN asked Pitwall to slow down (a 429): every BRAIN request then waits as long
    /// as BRAIN recommended (doubling if it happens again soon), and resumes on its own.
    pub async fn run_rate_watch(self: Arc<Self>) {
        let mut was_paused = false;
        loop {
            let q = self.governor().quota();
            match q.paused_secs {
                Some(secs) if !was_paused => {
                    was_paused = true;
                    let again = if q.rate_limits > 1 {
                        format!(
                            " BRAIN has asked {} times in a row, so the wait doubled.",
                            q.rate_limits
                        )
                    } else {
                        String::new()
                    };
                    self.notify(
                        "paused",
                        "BRAIN asked Pitwall to slow down",
                        format!(
                            "Every BRAIN request (simulations, fetches, checks) waits {} as BRAIN recommended, then carries on by itself.{again}",
                            if secs >= 120 { format!("{} min", secs.div_ceil(60)) } else { format!("{secs} s") }
                        ),
                    );
                }
                Some(_) => {}
                None if was_paused => {
                    was_paused = false;
                    self.notify(
                        "resumed",
                        "Requests to BRAIN resumed",
                        "The wait BRAIN asked for is over.",
                    );
                }
                None => {}
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }

    /// The automatic backup your policy asks for: checked shortly after sign-in, then every few
    /// minutes (old backups the policy no longer keeps are removed at each check).
    pub async fn run_backups(self: Arc<Self>) {
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            if matches!(self.session().state(), SessionState::Active(_))
                && let Ok((store, db)) = self.account_store().await
            {
                let cleaner = store.clone();
                match blocking(move || store.auto_backup_if_due(&db)).await {
                    Ok(Some(b)) => tracing::info!("automatic backup written: {}", b.name),
                    Ok(None) => {}
                    Err(e) => tracing::warn!("the automatic backup failed: {}", e.message),
                }
                // The daily clean-up of unpromising results and old logs.
                match blocking(move || cleaner.cleanup_if_due()).await {
                    Ok(Some(r)) if r.alphas > 0 => self.notify(
                        "cleanup",
                        "Daily clean-up",
                        format!(
                            "Removed the daily PnL, record sets and checks of {} unpromising alpha(s); their trials stay, so nothing is simulated twice.",
                            r.alphas
                        ),
                    ),
                    Ok(_) => {}
                    Err(e) => tracing::warn!("the daily clean-up failed: {}", e.message),
                }
            }
            tokio::time::sleep(Duration::from_secs(600)).await;
        }
    }
}

/// The daily clean-up as the Data & backups panel shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupView {
    pub policy: pw_store::cleanup::CleanupPolicy,
    pub last: Option<pw_store::cleanup::CleanupReport>,
    /// Alphas the policy calls unpromising now.
    pub unpromising: u64,
    pub local_simulations: u64,
}

/// What removing an account's data did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wiped {
    pub account: String,
    pub bytes: u64,
}

impl Core {
    /// Refuses while work is in flight: a copy or a wipe would cut it short.
    async fn nothing_running(&self, store: &Store) -> CmdResult<()> {
        let counts = store.queue_counts()?;
        let running = store
            .tasks(&pw_store::tasks::TaskFilter {
                states: vec![pw_store::tasks::TaskState::Running],
                ..Default::default()
            })?
            .len();
        if counts.sending + counts.sent > 0 || running > 0 {
            return Err(CommandError::new(
                "invalid",
                format!(
                    "{} simulation(s) with BRAIN and {running} task(s) running: let them finish or stop them first",
                    counts.sending + counts.sent
                ),
            ));
        }
        Ok(())
    }

    /// Copies the data folder to `to` (databases as consistent snapshots) and points the default
    /// folder at it for the next start; the old copy stays. Refused while work is in flight.
    pub async fn data_move(&self, to: String) -> CmdResult<pw_store::relocate::MoveReport> {
        let (store, _) = self.account_store().await?;
        self.nothing_running(&store).await?;
        self.flush_calls().await;
        let from = self.home().to_path_buf();
        let target = PathBuf::from(to.trim());
        let env_home = std::env::var_os("PITWALL_HOME").is_some();
        blocking(move || {
            let mut r = pw_store::relocate::copy_home(&from, &target)?;
            if !env_home && let Some(default) = paths::default_home() {
                r.pointer = pw_store::relocate::point(&default, &target)?.map(|p| p.display().to_string());
            }
            Ok(r)
        })
        .await
    }

    /// Removes the signed-in account's data from this computer for good (database, backups,
    /// remembered sign-in and password) after `confirm` repeats its id, and signs out. Alphas on
    /// BRAIN are not touched.
    pub async fn account_wipe(&self, confirm: String) -> CmdResult<Wiped> {
        let (cap, store) = self.gate().await?;
        let account = cap.user_id().to_string();
        if confirm.trim() != account {
            return Err(CommandError::new(
                "invalid",
                format!("type the account id ({account}) to confirm"),
            ));
        }
        self.nothing_running(&store).await?;
        drop(store);
        self.sign_out(true).await?;
        let home = self.home().to_path_buf();
        let who = account.clone();
        let bytes = blocking(move || pw_store::relocate::remove_account_data(&home, &who)).await?;
        Ok(Wiped { account, bytes })
    }
}

impl Core {
    /// Starts this account over as on a new system, after you type RESET: every task and queued
    /// simulation stopped, every record removed (alphas, research, campaigns, templates, the
    /// catalog, settings), and every backup and export deleted. Nothing is backed up first: it
    /// cannot be undone. You stay signed in. AI providers and their keys stay unless `forget_ai`.
    pub async fn data_reset(
        &self,
        confirm: String,
        forget_ai: bool,
    ) -> CmdResult<pw_store::reset::FullReset> {
        if confirm.trim() != "RESET" {
            return Err(CommandError::new("invalid", "type RESET to confirm"));
        }
        let (store, db) = self.account_store().await?;
        // The AI providers' keys go only when asked; their settings go with them.
        let providers: Vec<String> = if forget_ai {
            pw_auto::AiSettings::load(&store)
                .map(|s| s.provider_configs().into_iter().map(|c| c.id).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        self.flush_calls().await;
        let home = self.home().to_path_buf();
        let keep: &'static [&'static str] = if forget_ai { &[] } else { &["ai."] };
        let r = blocking(move || pw_store::reset::reset_everything(&store, &db, &home, keep)).await?;
        for p in &providers {
            let _ = self.secrets().delete(pw_ai::KEYCHAIN_SERVICE, p);
        }
        self.forget_keys();
        // Caches built from what was just removed.
        *self.catalog.lock().await = None;
        if forget_ai {
            let _ = self.reconnect().await;
        }
        self.notify(
            "synced",
            "Pitwall was reset",
            "Everything for this account was removed. Start from the Data screen when you are ready.",
        );
        Ok(r)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exported {
    pub what: &'static str,
    pub path: String,
    pub rows: usize,
}

impl Core {
    /// Where exports are written: `exports/` in the data folder.
    pub(crate) fn exports_dir(&self) -> PathBuf {
        self.home().join("exports")
    }

    /// Writes one kind of record to a new file in the exports folder.
    pub async fn export_data(
        &self,
        what: ExportKind,
        format: ExportFormat,
        filter: ExportFilter,
    ) -> CmdResult<Exported> {
        let (_, store) = self.gate().await?;
        let dir = self.exports_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| CommandError::new("internal", format!("{}: {e}", dir.display())))?;
        let stamp = backup::stamp(pw_store::now_ms());
        let path = dir.join(format!(
            "pitwall-{}-{stamp}.{}",
            what.as_str(),
            format.extension()
        ));
        let target = path.clone();
        let rows = blocking(move || {
            let table = store.export_table(what, &filter)?;
            let file = std::fs::File::create(&target)
                .map_err(|e| pw_store::StoreError::Invalid(format!("{}: {e}", target.display())))?;
            table
                .write(format, &mut std::io::BufWriter::new(file))
                .map_err(|e| pw_store::StoreError::Invalid(e.to_string()))
        })
        .await?;
        Ok(Exported {
            what: what.as_str(),
            path: path.display().to_string(),
            rows,
        })
    }

    /// A path the window may reveal: a file in the exports or backups folders, nothing else.
    pub(crate) async fn revealable(&self, path: &str) -> CmdResult<PathBuf> {
        let (_, db) = self.account_store().await?;
        let wanted =
            std::fs::canonicalize(path).map_err(|e| CommandError::new("invalid", format!("{path}: {e}")))?;
        let allowed = [self.exports_dir(), backup::backups_dir(&db)];
        if allowed
            .iter()
            .filter_map(|d| std::fs::canonicalize(d).ok())
            .any(|d| wanted.starts_with(d))
        {
            Ok(wanted)
        } else {
            Err(CommandError::new(
                "invalid",
                "only exports and backups can be shown",
            ))
        }
    }
}
