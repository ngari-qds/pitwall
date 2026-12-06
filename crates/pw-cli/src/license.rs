//! `pitwall license …`: make the signing key, issue licences to the people you allow, check one.
//!
//! The private key never leaves the file you keep it in. The desktop app is built with the public
//! key (`PITWALL_LICENSE_PUBKEY`) and asks every signed-in BRAIN account for a licence.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::{Env, LicenseCommand, Outcome, failure};

type Res = Result<Outcome, Outcome>;

fn err(e: impl std::fmt::Display) -> Outcome {
    failure(anyhow::anyhow!("{e}"))
}

fn key_path(env: &Env, key: Option<&PathBuf>) -> PathBuf {
    key.cloned()
        .unwrap_or_else(|| env.home.join("license-signing.key"))
}

fn read_key(path: &Path) -> Result<String, Outcome> {
    std::fs::read_to_string(path).map_err(|e| {
        err(format!(
            "cannot read the signing key at {}: {e} (make one with `pitwall license keygen`)",
            path.display()
        ))
    })
}

/// Writes a file only you can read (on Unix).
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    std::io::Write::write_all(&mut opts.open(path)?, text.as_bytes())
}

fn date(secs: u64) -> String {
    i64::try_from(secs)
        .ok()
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map_or_else(|| "never".into(), |t| t.format("%Y-%m-%d").to_string())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn run(env: &Env, cmd: &LicenseCommand) -> Res {
    match cmd {
        LicenseCommand::Keygen { out } => {
            let path = key_path(env, out.as_ref());
            if path.exists() {
                return Err(err(format!(
                    "{} already exists; keep using it (licences made with it stay valid) or pass --out for a new one",
                    path.display()
                )));
            }
            let (private, public) = pw_license::keygen().map_err(err)?;
            write_private(&path, &format!("{private}\n"))
                .map_err(|e| err(format!("cannot write {}: {e}", path.display())))?;
            Ok(Outcome::ok(
                format!(
                    "Signing key written to {} (only you can read it; back it up, never share it).\n\n\
                     Public key:\n  {public}\n\n\
                     Build the app with it, so it asks every account for a licence:\n  \
                     PITWALL_LICENSE_PUBKEY={public} pnpm tauri build\n\
                     (in GitHub Actions: a repository variable PITWALL_LICENSE_PUBKEY)",
                    path.display()
                ),
                json!({"keyFile": path.display().to_string(), "publicKey": public}),
            ))
        }
        LicenseCommand::Pubkey { key } => {
            let public = pw_license::public_key_of(&read_key(&key_path(env, key.as_ref()))?).map_err(err)?;
            Ok(Outcome::ok(public.clone(), json!({"publicKey": public})))
        }
        LicenseCommand::Issue {
            user,
            name,
            days,
            never,
            key,
        } => {
            let private = read_key(&key_path(env, key.as_ref()))?;
            let issued = now();
            let expires = if *never {
                None
            } else {
                Some(issued + u64::from(days.unwrap_or(365)) * 86_400)
            };
            let license = pw_license::License {
                v: 1,
                user: user.trim().to_string(),
                name: name.trim().to_string(),
                issued,
                expires,
                id: Some(pw_license::new_id().map_err(err)?),
            };
            let text = pw_license::issue(&private, &license).map_err(err)?;
            Ok(Outcome::ok(
                format!(
                    "Licence for {} ({}), {}:\n\n{text}\n\nSend them this text; they paste it into Pitwall after signing in.",
                    license.name,
                    license.user,
                    expires.map_or_else(|| "never expires".into(), |e| format!("valid until {}", date(e)))
                ),
                json!({"license": text, "user": license.user, "name": license.name, "expires": expires}),
            ))
        }
        LicenseCommand::Verify {
            text,
            file,
            user,
            pubkey,
            key,
        } => {
            let text = match (text, file) {
                (Some(t), _) => t.clone(),
                (None, Some(f)) => std::fs::read_to_string(f)
                    .map_err(|e| err(format!("cannot read {}: {e}", f.display())))?,
                (None, None) => (env.stdin)().map_err(err)?,
            };
            let public = match pubkey {
                Some(p) => p.clone(),
                None => pw_license::public_key_of(&read_key(&key_path(env, key.as_ref()))?).map_err(err)?,
            };
            let public = pw_license::public_key(&public).map_err(err)?;
            let license = match user {
                Some(u) => pw_license::verify(&public, &text, u, now()),
                None => pw_license::read(&public, &text),
            }
            .map_err(err)?;
            let left = license.expires.map(|e| e.saturating_sub(now()) / 86_400);
            Ok(Outcome::ok(
                format!(
                    "Good licence: {} ({}), issued {}, expires {}{}",
                    license.name,
                    license.user,
                    date(license.issued),
                    license.expires.map_or_else(|| "never".into(), date),
                    left.map_or_else(String::new, |d| format!(" ({d} days left)"))
                ),
                serde_json::to_value(&license).map_err(err)?,
            ))
        }
    }
}
