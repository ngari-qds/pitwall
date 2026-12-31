//! Owner tools: the licences you issued, revoking them (or a whole account), publishing the signed
//! revocation list every copy reads, and the copies that reported in. Present only in owner builds
//! (`PITWALL_LOCK` without `owner`) on the machine that holds the licence signing key.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use pw_license::License;
use serde::{Deserialize, Serialize};

use crate::core::{CmdResult, CommandError, Core};

/// The releases repo the revocation list is published to (the one apps read from).
fn releases_repo() -> String {
    std::env::var("PITWALL_RELEASES_REPO").unwrap_or_else(|_| "sigmarift/pitwall-releases".into())
}

const SECRET_SERVICE: &str = "pitwall.owner";
const SECRET_CHECKIN: &str = "checkin-token";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn register_path(home: &Path) -> PathBuf {
    home.join("license-register.json")
}

fn err(e: impl std::fmt::Display) -> CommandError {
    CommandError::new("internal", e.to_string())
}

/// A licence you issued.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssuedEntry {
    pub id: String,
    pub user: String,
    pub name: String,
    pub issued: u64,
    pub expires: Option<u64>,
    pub license: String,
    #[serde(default)]
    pub revoked: Option<Revocation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Revocation {
    pub at: u64,
    pub reason: String,
}

/// A whole account revoked (every licence issued to it up to then, including ones from before
/// licences had ids).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRevocation {
    pub user: String,
    pub at: u64,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Register {
    #[serde(default)]
    pub licences: Vec<IssuedEntry>,
    #[serde(default)]
    pub accounts: Vec<AccountRevocation>,
    /// When the revocation list was last published, and whether it matched the register then.
    #[serde(default)]
    pub published_at: Option<u64>,
    #[serde(default)]
    pub unpublished: bool,
}

fn read_register(home: &Path) -> Register {
    std::fs::read_to_string(register_path(home))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_register(home: &Path, r: &Register) -> CmdResult<()> {
    let text = serde_json::to_string_pretty(r).map_err(err)?;
    let path = register_path(home);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| CommandError::new("store", format!("could not save the licence register: {e}")))
}

/// Records a licence just issued.
pub(crate) fn remember_issued(home: &Path, license: &License, text: &str) -> CmdResult<()> {
    let mut r = read_register(home);
    r.licences.push(IssuedEntry {
        id: license.id.clone().unwrap_or_default(),
        user: license.user.clone(),
        name: license.name.clone(),
        issued: license.issued,
        expires: license.expires,
        license: text.to_string(),
        revoked: None,
    });
    write_register(home, &r)
}

/// The revocation list the register stands for.
fn control_of(r: &Register, issued: u64) -> pw_license::Control {
    let mut revoked: Vec<pw_license::Revoked> = r
        .licences
        .iter()
        .filter_map(|l| {
            l.revoked.as_ref().map(|v| pw_license::Revoked {
                license: Some(l.id.clone()),
                user: None,
                reason: v.reason.clone(),
                at: v.at,
            })
        })
        .collect();
    revoked.extend(r.accounts.iter().map(|a| pw_license::Revoked {
        license: None,
        user: Some(a.user.clone()),
        reason: a.reason.clone(),
        at: a.at,
    }));
    pw_license::Control {
        v: 1,
        issued,
        revoked,
    }
}

/// The owner view: the register and whether its revocations are published.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerView {
    pub register: Register,
    /// Where apps read the list from.
    pub repo: String,
    /// Set after a publish attempt that failed: why, and how to publish by hand.
    pub publish_error: Option<String>,
}

/// One copy that reported in.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckinRow {
    pub user: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub license_id: Option<String>,
    #[serde(default)]
    pub install: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
    #[serde(default)]
    pub first_seen: Option<u64>,
    #[serde(default)]
    pub last_seen: Option<u64>,
    #[serde(default)]
    pub expires: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckinConfig {
    pub url: Option<String>,
    pub has_token: bool,
}

impl Core {
    pub(crate) fn owner_home(&self) -> CmdResult<&Path> {
        if pw_auto::features::is_locked("owner") {
            return Err(CommandError::new(
                "locked",
                "owner tools are not part of this build",
            ));
        }
        if !crate::license::signing_key_path(self.home()).exists() {
            return Err(CommandError::new(
                "invalid",
                "this machine has no licence signing key (make one with `pitwall license keygen`)",
            ));
        }
        Ok(self.home())
    }

    pub fn owner_view(&self) -> CmdResult<OwnerView> {
        let home = self.owner_home()?;
        Ok(OwnerView {
            register: read_register(home),
            repo: releases_repo(),
            publish_error: None,
        })
    }

    /// Revokes one licence (by its id) and publishes the list.
    pub async fn owner_revoke_license(&self, id: String, reason: String) -> CmdResult<OwnerView> {
        let home = self.owner_home()?.to_path_buf();
        let mut r = read_register(&home);
        let entry = r
            .licences
            .iter_mut()
            .find(|l| l.id == id)
            .ok_or_else(|| CommandError::new("invalid", format!("no licence {id} in the register")))?;
        entry.revoked = Some(Revocation {
            at: now(),
            reason: reason.trim().to_string(),
        });
        r.unpublished = true;
        write_register(&home, &r)?;
        self.owner_publish().await
    }

    /// Lifts a licence's revocation and publishes the list.
    pub async fn owner_restore_license(&self, id: String) -> CmdResult<OwnerView> {
        let home = self.owner_home()?.to_path_buf();
        let mut r = read_register(&home);
        for l in r.licences.iter_mut().filter(|l| l.id == id) {
            l.revoked = None;
        }
        r.unpublished = true;
        write_register(&home, &r)?;
        self.owner_publish().await
    }

    /// Revokes every licence issued to an account so far (also ones issued before licences had
    /// ids) and publishes the list. A licence issued to it later works.
    pub async fn owner_revoke_account(&self, user: String, reason: String) -> CmdResult<OwnerView> {
        let home = self.owner_home()?.to_path_buf();
        let user = user.trim().to_string();
        if user.is_empty() {
            return Err(CommandError::new("invalid", "the BRAIN user id is required"));
        }
        let mut r = read_register(&home);
        r.accounts.retain(|a| !a.user.eq_ignore_ascii_case(&user));
        r.accounts.push(AccountRevocation {
            user,
            at: now(),
            reason: reason.trim().to_string(),
        });
        r.unpublished = true;
        write_register(&home, &r)?;
        self.owner_publish().await
    }

    pub async fn owner_restore_account(&self, user: String) -> CmdResult<OwnerView> {
        let home = self.owner_home()?.to_path_buf();
        let mut r = read_register(&home);
        r.accounts.retain(|a| !a.user.eq_ignore_ascii_case(user.trim()));
        r.unpublished = true;
        write_register(&home, &r)?;
        self.owner_publish().await
    }

    /// Signs the register's revocations and publishes them to the releases repo (with the GitHub
    /// CLI, signed in as you). Also kept as `control.txt` in the data folder to publish by hand.
    pub async fn owner_publish(&self) -> CmdResult<OwnerView> {
        let home = self.owner_home()?.to_path_buf();
        let private = std::fs::read_to_string(crate::license::signing_key_path(&home)).map_err(err)?;
        let mut r = read_register(&home);
        let control = control_of(&r, now());
        let text = pw_license::sign_control(private.trim(), &control).map_err(err)?;
        let local = home.join("control.txt");
        std::fs::write(&local, format!("{text}\n")).map_err(err)?;
        let repo = releases_repo();
        let content = base64::engine::general_purpose::STANDARD.encode(format!("{text}\n"));
        let outcome = tokio::task::spawn_blocking(move || publish_with_gh(&repo, &content))
            .await
            .map_err(err)?;
        let publish_error = match outcome {
            Ok(()) => {
                r.published_at = Some(now());
                r.unpublished = false;
                write_register(&home, &r)?;
                None
            }
            Err(e) => Some(format!(
                "{e}. The signed list is at {}: upload it as control.txt at the root of {} (or install the GitHub CLI, sign in with `gh auth login`, and press Publish again).",
                local.display(),
                releases_repo()
            )),
        };
        Ok(OwnerView {
            register: r,
            repo: releases_repo(),
            publish_error,
        })
    }

    pub fn owner_checkin_config(&self) -> CmdResult<CheckinConfig> {
        let home = self.owner_home()?;
        let url = std::fs::read_to_string(home.join("owner-checkin-url"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let has_token = self
            .secrets()
            .get(SECRET_SERVICE, SECRET_CHECKIN)
            .ok()
            .flatten()
            .is_some();
        Ok(CheckinConfig { url, has_token })
    }

    /// Saves where your check-in service is and its owner token (kept in the OS keychain).
    pub fn owner_set_checkin(&self, url: Option<String>, token: Option<String>) -> CmdResult<CheckinConfig> {
        let home = self.owner_home()?;
        match url
            .map(|u| u.trim().trim_end_matches('/').to_string())
            .filter(|u| !u.is_empty())
        {
            Some(u) if !u.starts_with("https://") => {
                return Err(CommandError::new(
                    "invalid",
                    "the check-in URL must start with https://",
                ));
            }
            Some(u) => std::fs::write(home.join("owner-checkin-url"), u).map_err(err)?,
            None => {
                let _ = std::fs::remove_file(home.join("owner-checkin-url"));
            }
        }
        if let Some(t) = token.map(|t| t.trim().to_string()) {
            if t.is_empty() {
                self.secrets()
                    .delete(SECRET_SERVICE, SECRET_CHECKIN)
                    .map_err(err)?;
            } else {
                self.secrets()
                    .set(SECRET_SERVICE, SECRET_CHECKIN, &t)
                    .map_err(err)?;
            }
        }
        self.owner_checkin_config()
    }

    /// The copies that reported in, newest first.
    pub async fn owner_users(&self) -> CmdResult<Vec<CheckinRow>> {
        let cfg = self.owner_checkin_config()?;
        let url = cfg
            .url
            .ok_or_else(|| CommandError::new("invalid", "set your check-in service's URL first"))?;
        let token = self
            .secrets()
            .get(SECRET_SERVICE, SECRET_CHECKIN)
            .map_err(err)?
            .ok_or_else(|| CommandError::new("invalid", "set your check-in service's owner token first"))?;
        let resp = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(err)?
            .get(format!("{url}/list"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| {
                CommandError::new("network", format!("could not reach the check-in service: {e}"))
            })?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(CommandError::new(
                "invalid",
                "the check-in service refused the owner token",
            ));
        }
        if !resp.status().is_success() {
            return Err(CommandError::new(
                "network",
                format!("the check-in service answered {}", resp.status()),
            ));
        }
        let mut rows: Vec<CheckinRow> = resp.json().await.map_err(err)?;
        rows.sort_by_key(|r| std::cmp::Reverse(r.last_seen));
        Ok(rows)
    }
}

/// Writes `control.txt` at the root of the releases repo through the GitHub CLI.
fn publish_with_gh(repo: &str, content_b64: &str) -> Result<(), String> {
    let path = format!("repos/{repo}/contents/control.txt");
    let sha = std::process::Command::new("gh")
        .args(["api", &path, "--jq", ".sha"])
        .output()
        .map_err(|e| format!("the GitHub CLI (gh) could not run: {e}"))?;
    let sha = String::from_utf8_lossy(&sha.stdout).trim().to_string();
    let mut args = vec![
        "api".to_string(),
        "-X".into(),
        "PUT".into(),
        path,
        "-f".into(),
        "message=Update revocations".into(),
        "-f".into(),
        format!("content={content_b64}"),
    ];
    if !sha.is_empty() && !sha.contains(' ') {
        args.push("-f".into());
        args.push(format!("sha={sha}"));
    }
    let out = std::process::Command::new("gh")
        .args(&args)
        .output()
        .map_err(|e| format!("the GitHub CLI (gh) could not run: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "publishing failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_register_becomes_a_signed_list_apps_accept() {
        let (private, public) = pw_license::keygen().unwrap();
        let key = pw_license::public_key(&public).unwrap();
        let home = tempfile::tempdir().unwrap();
        let lic = License {
            v: 1,
            user: "AB12345".into(),
            name: "Jane".into(),
            issued: 100,
            expires: None,
            id: Some("abc".into()),
        };
        let text = pw_license::issue(&private, &lic).unwrap();
        remember_issued(home.path(), &lic, &text).unwrap();
        let mut r = read_register(home.path());
        assert_eq!(r.licences.len(), 1);
        r.licences[0].revoked = Some(Revocation {
            at: 200,
            reason: "shared".into(),
        });
        r.accounts.push(AccountRevocation {
            user: "ZZ999".into(),
            at: 300,
            reason: String::new(),
        });
        let signed = pw_license::sign_control(&private, &control_of(&r, 400)).unwrap();
        let control = pw_license::read_control(&key, &signed).unwrap();
        assert_eq!(control.revocation_of(&lic).unwrap().reason, "shared");
        let old = License {
            user: "zz999".into(),
            id: None,
            ..lic.clone()
        };
        assert!(
            control.revocation_of(&old).is_some(),
            "an account revocation covers id-less licences"
        );
    }
}
