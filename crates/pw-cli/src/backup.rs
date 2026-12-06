//! `pitwall backup …`: backups of your account's database, as in Settings → Data & backups.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use pw_session::SessionState;
use pw_store::backup::{self, BackupInfo, BackupKind};
use pw_store::{Store, paths};
use serde_json::json;

use crate::{BackupCommand, DataCommand, Env, Outcome, failure, signed_in, signed_out};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{} kB", (bytes / 1000).max(1))
    }
}

fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map_or_else(|| "?".into(), |t| t.format("%Y-%m-%d %H:%M UTC").to_string())
}

fn kind(k: BackupKind) -> &'static str {
    match k {
        BackupKind::Manual => "yours",
        BackupKind::Auto => "daily",
        BackupKind::BeforeRestore => "before a restore",
        BackupKind::Safety => "before a reset",
    }
}

/// The signed-in account's database and its path.
async fn account(env: &Env) -> Result<(Arc<Store>, PathBuf), Outcome> {
    let ctx = signed_in(env).await?;
    match ctx.session.state() {
        SessionState::Active(a) => Ok((ctx.store.clone(), paths::account_db(&env.home, &a.user_id))),
        state => Err(signed_out(&state)),
    }
}

fn line(b: &BackupInfo) -> String {
    format!(
        "{}  {:<16}  {:>9}  {}",
        when(b.created_at),
        kind(b.kind),
        size(b.bytes),
        b.name
    )
}

pub async fn run(env: &Env, c: &BackupCommand) -> Res {
    let (store, db) = account(env).await?;
    match c {
        BackupCommand::Create => {
            let b = store.backup(&db, BackupKind::Manual).map_err(err)?;
            Ok(Outcome::ok(
                format!("Backed up to {} ({}).", b.path.display(), size(b.bytes)),
                json!(b),
            ))
        }
        BackupCommand::List => {
            let all = backup::list(&db).map_err(err)?;
            let mut out = String::new();
            if let Some(service) = backup::synced_folder(&env.home) {
                let _ = writeln!(
                    out,
                    "warning: the data folder is inside {service}; move it out and set PITWALL_HOME (see `pitwall doctor`)."
                );
            }
            if all.is_empty() {
                let _ = write!(
                    out,
                    "No backups yet in {}. Take one with `pitwall backup create`.",
                    backup::backups_dir(&db).display()
                );
            } else {
                let _ = writeln!(
                    out,
                    "{} backup(s) in {}:",
                    all.len(),
                    backup::backups_dir(&db).display()
                );
                for b in &all {
                    let _ = writeln!(out, "  {}", line(b));
                }
                let _ = write!(out, "Restore one with `pitwall backup restore <name> --yes`.");
            }
            Ok(Outcome::ok(
                out,
                json!({ "backups": all, "synced": backup::synced_folder(&env.home), "keepAuto": store.backup_policy().map(|p| p.keep).unwrap_or(backup::KEEP_AUTO) }),
            ))
        }
        BackupCommand::Restore { name, yes } => {
            let chosen = backup::find(&db, name).map_err(err)?;
            if !yes {
                return Ok(Outcome::ok(
                    format!(
                        "Would restore {} (taken {}): your records go back to then, and anything recorded since is replaced. The current state is backed up first. Run again with --yes to restore.",
                        chosen.name,
                        when(chosen.created_at)
                    ),
                    json!({ "restored": false, "backup": chosen }),
                ));
            }
            let undo = store.restore_from(&db, &chosen.path).map_err(err)?;
            Ok(Outcome::ok(
                format!(
                    "Restored {}. The state before is kept as {}: restore it to undo.",
                    chosen.name, undo.name
                ),
                json!({ "restored": true, "backup": chosen, "undo": undo }),
            ))
        }
    }
}

/// `pitwall data move|wipe`.
pub async fn data(env: &Env, c: &DataCommand) -> Res {
    use pw_store::relocate;
    match c {
        DataCommand::Move { to, yes } => {
            relocate::check_target(&env.home, to).map_err(err)?;
            if !yes {
                return Ok(Outcome::ok(
                    format!(
                        "Would copy {} ({}) to {} and use it from the next start; the old copy stays. Stop the app first, then run again with --yes.",
                        env.home.display(),
                        size(relocate::folder_bytes(&env.home)),
                        to.display()
                    ),
                    json!({ "moved": false, "from": env.home, "to": to }),
                ));
            }
            let mut r = relocate::copy_home(&env.home, to).map_err(err)?;
            let mut out = format!(
                "Copied {} database(s) and {} file(s) ({}) to {}.",
                r.databases,
                r.files,
                size(r.bytes),
                to.display()
            );
            if std::env::var_os("PITWALL_HOME").is_some() {
                let _ = write!(
                    out,
                    "\nPITWALL_HOME is set: point it at {} to use the new folder.",
                    to.display()
                );
            } else if let Some(default) = paths::default_home() {
                r.pointer = relocate::point(&default, to)
                    .map_err(err)?
                    .map(|p| p.display().to_string());
                let _ = write!(
                    out,
                    "\nThe app and the CLI use it from the next start. The old copy is still in {}; remove it when you are satisfied.",
                    env.home.display()
                );
            }
            if let Some(service) = r.synced {
                let _ = write!(
                    out,
                    "\nwarning: the new folder is inside {service}; a live database copied half-written can be corrupted."
                );
            }
            Ok(Outcome::ok(out, json!(r)))
        }
        DataCommand::Reset { confirm, forget_ai } => {
            let ctx = signed_in(env).await?;
            if confirm.as_deref().map(str::trim) != Some("RESET") {
                return Ok(Outcome::ok(
                    "This starts the account over as on a new system: every record (alphas, research, campaigns, templates, the catalog, settings), every backup and every export is removed, and it cannot be undone. You stay signed in; AI providers stay unless --forget-ai. Run again with --confirm RESET.",
                    json!({ "reset": false }),
                ));
            }
            let db = match ctx.session.state() {
                SessionState::Active(a) => paths::account_db(&env.home, &a.user_id),
                state => return Err(signed_out(&state)),
            };
            let providers: Vec<String> = if *forget_ai {
                pw_auto::AiSettings::load(&ctx.store)
                    .map(|s| s.provider_configs().into_iter().map(|c| c.id).collect())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let keep: &[&str] = if *forget_ai { &[] } else { &["ai."] };
            let r = pw_store::reset::reset_everything(&ctx.store, &db, &env.home, keep).map_err(err)?;
            for p in &providers {
                let _ = env.secrets.delete(pw_ai::KEYCHAIN_SERVICE, p);
            }
            Ok(Outcome::ok(
                format!(
                    "Reset: {} record(s) removed from {} table(s), and {} file(s) ({} bytes) of backups and exports deleted. You are still signed in. Start again with `pitwall sync everything`.",
                    r.database.rows,
                    r.database.tables.len(),
                    r.files,
                    r.bytes
                ),
                json!({ "reset": true, "report": r }),
            ))
        }
        DataCommand::Wipe { confirm } => {
            let ctx = signed_in(env).await?;
            let user = match ctx.session.state() {
                SessionState::Active(a) => a.user_id.clone(),
                state => return Err(signed_out(&state)),
            };
            if confirm.as_deref().map(str::trim) != Some(user.as_str()) {
                return Ok(Outcome::ok(
                    format!(
                        "This removes everything kept on this computer for {user} (its research records, backups, remembered sign-in and password) and cannot be undone; your alphas on BRAIN stay. Run again with --confirm {user}."
                    ),
                    json!({ "wiped": false, "account": user }),
                ));
            }
            ctx.session.sign_out(true).await.map_err(err)?;
            drop(ctx);
            let bytes = pw_store::relocate::remove_account_data(&env.home, &user).map_err(err)?;
            Ok(Outcome::ok(
                format!(
                    "Removed {user}'s data from this computer ({}) and signed out.",
                    size(bytes)
                ),
                json!({ "wiped": true, "account": user, "bytes": bytes }),
            ))
        }
    }
}
