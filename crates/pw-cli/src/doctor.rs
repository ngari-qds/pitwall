//! `pitwall doctor`: checks everything Pitwall needs on this machine, without signing in.

use pw_brain::{BrainClient, ProbeMethod};
use pw_session::SessionState;
use pw_store::{Store, paths};
use serde::Serialize;
use serde_json::json;

use crate::{EXIT_FAILURE, Env, Outcome, session_for};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize)]
struct Check {
    name: &'static str,
    level: Level,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<String>,
}

fn check(name: &'static str, level: Level, detail: impl Into<String>, fix: Option<&str>) -> Check {
    Check {
        name,
        level,
        detail: detail.into(),
        fix: fix.map(str::to_string),
    }
}

const KEYCHAIN_FIX_LINUX: &str = "Pitwall keeps your session in the Secret Service. Make sure GNOME Keyring (or \
KWallet) is running with an unlocked default collection (`cat ~/.local/share/keyrings/default` should name it); \
see docs/INSTALL.md, \"The keychain on Linux\". Without it you can still sign in, but only for the current run.";

/// GNOME Keyring writes a collection with an empty password in a plain-text format; an encrypted one
/// starts with this magic.
const GNOME_KEYRING_ENCRYPTED_MAGIC: &[u8] = b"GnomeKeyring\n\r\0\n";

/// Says whether GNOME Keyring's default collection is stored without encryption (it has no
/// password, which is how several distributions set it up). `None` when there is no GNOME Keyring
/// default here.
fn keyring_at_rest(keyrings: &std::path::Path) -> Option<Check> {
    let alias = std::fs::read_to_string(keyrings.join("default")).ok()?;
    let name = alias.trim();
    if name.is_empty() || name.contains(['/', '\\']) {
        return None;
    }
    let file = keyrings.join(format!("{name}.keyring"));
    let mut head = [0u8; 16];
    let read = std::io::Read::read(&mut std::fs::File::open(&file).ok()?, &mut head).ok()?;
    Some(if head[..read].starts_with(GNOME_KEYRING_ENCRYPTED_MAGIC) {
        check(
            "keyring at rest",
            Level::Ok,
            format!("\"{name}\" is encrypted with its password"),
            None,
        )
    } else {
        check(
            "keyring at rest",
            Level::Warn,
            format!(
                "\"{name}\" has no password, so secrets in it (your session token too) are stored unencrypted in {}; \
only your user can read the file, and disk encryption protects it when the machine is off",
                file.display()
            ),
            Some(
                "Optional: give the keyring a password in Seahorse (\"Passwords and Keys\": right-click the \
keyring, Change Password). You will then unlock it once per login.",
            ),
        )
    })
}

pub async fn doctor(env: &Env) -> Result<Outcome, Outcome> {
    let mut checks = vec![check(
        "pitwall",
        Level::Ok,
        format!(
            "version {} on {} {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        None,
    )];

    // Data folder.
    let probe_file = env.home.join(".doctor-write-test");
    let writable = std::fs::create_dir_all(&env.home)
        .and_then(|()| std::fs::write(&probe_file, b"ok"))
        .and_then(|()| std::fs::remove_file(&probe_file));
    checks.push(match writable {
        Ok(()) => check("data folder", Level::Ok, env.home.display().to_string(), None),
        Err(e) => check(
            "data folder",
            Level::Fail,
            format!("{}: {e}", env.home.display()),
            Some("Pick a writable folder with --home or PITWALL_HOME."),
        ),
    });
    if let Some(service) = pw_store::backup::synced_folder(&env.home) {
        checks.push(check(
            "data folder sync",
            Level::Warn,
            format!("the data folder is inside {service}, which can copy the database half-written"),
            Some("Move the data folder out of synced folders and point PITWALL_HOME at it; copy backups (`pitwall backup create`) into the synced folder instead."),
        ));
    }

    // D-Bus session bus (where the Secret Service lives on Linux).
    if cfg!(target_os = "linux") {
        checks.push(match std::env::var("DBUS_SESSION_BUS_ADDRESS") {
            Ok(v) if !v.is_empty() => check("D-Bus session", Level::Ok, "available", None),
            _ => check(
                "D-Bus session",
                Level::Warn,
                "DBUS_SESSION_BUS_ADDRESS is not set",
                Some("Run Pitwall from your desktop session, or wrap it in `dbus-run-session -- …` for testing."),
            ),
        });
    }

    // OS credential store: a full write / read / delete round trip.
    const SERVICE: &str = "pitwall.doctor";
    const ACCOUNT: &str = "round-trip";
    let token = format!("doctor-{}", pw_store::now_ms());
    let round_trip = env
        .secrets
        .set(SERVICE, ACCOUNT, &token)
        .and_then(|()| env.secrets.get(SERVICE, ACCOUNT))
        .and_then(|got| {
            env.secrets.delete(SERVICE, ACCOUNT)?;
            Ok(got)
        });
    checks.push(match round_trip {
        Ok(Some(got)) if got == token => check(
            "OS keychain",
            Level::Ok,
            "stored, read back and removed a test secret",
            None,
        ),
        Ok(other) => check(
            "OS keychain",
            Level::Fail,
            format!(
                "wrote a test secret but read back {}",
                if other.is_some() {
                    "something else"
                } else {
                    "nothing"
                }
            ),
            Some(KEYCHAIN_FIX_LINUX),
        ),
        Err(e) => check(
            "OS keychain",
            Level::Fail,
            e.to_string(),
            Some(if cfg!(target_os = "linux") {
                KEYCHAIN_FIX_LINUX
            } else {
                "Check that the OS keychain is unlocked and that Pitwall may use it."
            }),
        ),
    });

    if cfg!(target_os = "linux") {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share")));
        if let Some(c) = data_home.and_then(|d| keyring_at_rest(&d.join("keyrings"))) {
            checks.push(c);
        }
    }

    // Network: any HTTP answer from BRAIN means DNS, TLS and any proxy work.
    let reach = match BrainClient::new(&env.brain_url) {
        Ok(client) => {
            client
                .probe("/authentication", ProbeMethod::Get, "/authentication", false, &[])
                .await
        }
        Err(e) => Err(e),
    };
    checks.push(match reach {
        Ok(r) if r.status < 500 => check(
            "BRAIN reachable",
            Level::Ok,
            format!("{} answered HTTP {}", env.brain_url, r.status),
            None,
        ),
        Ok(r) => check(
            "BRAIN reachable",
            Level::Warn,
            format!("{} answered HTTP {}", env.brain_url, r.status),
            Some("BRAIN may be under maintenance; try again later."),
        ),
        Err(e) => check(
            "BRAIN reachable",
            Level::Fail,
            format!("{}: {e}", env.brain_url),
            Some("Check the network, VPN or proxy. Pitwall honours HTTPS_PROXY."),
        ),
    });

    // Session and account database (no network while a stored token is valid).
    match session_for(env) {
        Ok((session, _, _)) => match session.restore().await {
            SessionState::Active(a) => {
                let left = a
                    .expires_at
                    .saturating_sub(u64::try_from(pw_store::now_ms() / 1000).unwrap_or(0));
                checks.push(check(
                    "session",
                    if a.persistent { Level::Ok } else { Level::Warn },
                    format!(
                        "signed in as {} ({}), token valid {} min, {}, {}",
                        pw_session::mask_email(&a.email),
                        a.user_id,
                        left / 60,
                        if a.renewable {
                            "renews itself"
                        } else {
                            "does not renew"
                        },
                        if a.persistent {
                            "survives restarts"
                        } else {
                            "this run only"
                        }
                    ),
                    (!a.persistent).then_some(KEYCHAIN_FIX_LINUX),
                ));
                checks.push(match Store::open(paths::account_db(&env.home, &a.user_id)) {
                    Ok(store) => {
                        let problems = store.integrity_check().unwrap_or_else(|e| vec![e.to_string()]);
                        let alphas = store.alpha_count().unwrap_or(-1);
                        let catalog = store.catalog_stats().ok();
                        if problems.is_empty() {
                            check(
                                "database",
                                Level::Ok,
                                format!(
                                    "schema v{}, {} alphas, {} fields, {} operators",
                                    store.schema_version().unwrap_or(0),
                                    alphas,
                                    catalog.map_or(0, |c| c.fields),
                                    catalog.map_or(0, |c| c.operators)
                                ),
                                None,
                            )
                        } else {
                            check(
                                "database",
                                Level::Fail,
                                problems.join("; "),
                                Some("Restore from a backup, or move the file aside and run `pitwall alphas sync`."),
                            )
                        }
                    }
                    Err(e) => check("database", Level::Fail, e.to_string(), None),
                });
            }
            SessionState::Locked { reason, .. } => checks.push(check(
                "session",
                Level::Warn,
                format!("locked: {reason:?}"),
                Some("Run `pitwall login`."),
            )),
            _ => checks.push(check(
                "session",
                Level::Warn,
                "not signed in",
                Some("Run `pitwall login`."),
            )),
        },
        Err(e) => checks.push(check("session", Level::Fail, format!("{e:#}"), None)),
    }

    let failed = checks.iter().any(|c| c.level == Level::Fail);
    let human = checks
        .iter()
        .map(|c| {
            let mark = match c.level {
                Level::Ok => "✓",
                Level::Warn => "!",
                Level::Fail => "✗",
            };
            let mut line = format!("{mark} {:<16} {}", c.name, c.detail);
            if let Some(fix) = &c.fix {
                line.push_str(&format!("\n    → {fix}"));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Outcome {
        human,
        json: json!({ "checks": checks }),
        code: if failed { EXIT_FAILURE } else { 0 },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passwordless_keyring_is_reported_as_stored_unencrypted() {
        let dir = tempfile::tempdir().unwrap();
        assert!(keyring_at_rest(dir.path()).is_none(), "no GNOME Keyring here");

        std::fs::write(dir.path().join("default"), "Default_keyring\n").unwrap();
        std::fs::write(
            dir.path().join("Default_keyring.keyring"),
            "[keyring]\ndisplay-name=Default keyring\nlock-on-idle=false\n",
        )
        .unwrap();
        let plain = keyring_at_rest(dir.path()).unwrap();
        assert_eq!(plain.level, Level::Warn);
        assert!(plain.detail.contains("unencrypted"));

        let mut encrypted = GNOME_KEYRING_ENCRYPTED_MAGIC.to_vec();
        encrypted.extend_from_slice(&[0, 0, 0, 0, 1, 2, 3]);
        std::fs::write(dir.path().join("Default_keyring.keyring"), encrypted).unwrap();
        assert_eq!(keyring_at_rest(dir.path()).unwrap().level, Level::Ok);

        std::fs::write(dir.path().join("default"), "../escape\n").unwrap();
        assert!(keyring_at_rest(dir.path()).is_none());
    }
}
