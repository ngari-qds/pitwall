//! `login`, `logout`, `status`, `whoami`, `quota`.

use pw_session::{SessionError, SessionState};
use pw_store::Store;
use serde_json::json;

use crate::{Env, LoginArgs, Outcome, failure, paths, session_for, signed_in, signed_out};

/// How many times to ask "done yet?" before giving up on a biometric check.
const BIOMETRIC_ATTEMPTS: usize = 10;

pub async fn login(env: &Env, args: &LoginArgs) -> Result<Outcome, Outcome> {
    let (session, _, _) = session_for(env).map_err(failure)?;
    let restored = session.restore().await;
    let remembered = match &restored {
        SessionState::SignedOut { email } => email.clone(),
        SessionState::Locked { email, .. }
        | SessionState::BiometricRequired { email, .. }
        | SessionState::Authenticating { email } => Some(email.clone()),
        SessionState::Active(a) => Some(a.email.clone()),
        SessionState::Restoring => None,
    };
    let email = match (&args.email, remembered) {
        (Some(e), _) => e.trim().to_string(),
        (None, Some(e)) if matches!(restored, SessionState::Active(_)) => {
            return Ok(Outcome::ok(
                format!("Already signed in as {e}."),
                json!({ "state": restored }),
            ));
        }
        (None, Some(e)) => e,
        (None, None) => env.prompt.line("BRAIN email: ").map_err(|e| failure(e.into()))?,
    };
    if email.is_empty() {
        return Err(failure(anyhow::anyhow!("an email address is required")));
    }
    let password = if args.password_stdin {
        let raw = (env.stdin)().map_err(|e| failure(e.into()))?;
        raw.lines().next().unwrap_or_default().to_string()
    } else {
        env.prompt
            .password(&format!("Password for {}: ", pw_session::mask_email(&email)))
            .map_err(|e| failure(e.into()))?
    };

    let mut state = match session.sign_in(&email, &password, !args.no_remember).await {
        Ok(s) => s,
        Err(SessionError::InvalidCredentials) => {
            return Err(failure(anyhow::anyhow!("email or password is incorrect")));
        }
        Err(e) => return Err(failure(e.into())),
    };
    let mut asked = 0;
    while let SessionState::BiometricRequired { url, .. } = &state {
        if asked == BIOMETRIC_ATTEMPTS || !env.prompt.biometric(url).map_err(|e| failure(e.into()))? {
            session.cancel_biometric();
            return Err(failure(anyhow::anyhow!(
                "biometric check not completed; nothing was saved"
            )));
        }
        asked += 1;
        state = session
            .complete_biometric()
            .await
            .map_err(|e| failure(e.into()))?;
    }
    match &state {
        SessionState::Active(a) => {
            let renew = if a.renewable {
                "The session renews itself; the password is in the OS credential store."
            } else {
                "The session ends when this token expires; the password was not stored."
            };
            Ok(Outcome::ok(
                format!(
                    "Signed in as {} ({}). {renew}",
                    pw_session::mask_email(&a.email),
                    a.user_id
                ),
                json!({ "state": state.clone().masked() }),
            ))
        }
        other => Err(signed_out(other)),
    }
}

pub async fn logout(env: &Env, forget: bool) -> Result<Outcome, Outcome> {
    let (session, _, _) = session_for(env).map_err(failure)?;
    session.restore().await;
    session.sign_out(forget).await.map_err(|e| failure(e.into()))?;
    Ok(Outcome::ok(
        "Signed out.",
        json!({ "state": session.state().masked() }),
    ))
}

pub async fn status(env: &Env) -> Result<Outcome, Outcome> {
    let (session, _, _) = session_for(env).map_err(failure)?;
    let state = session.restore().await;
    let SessionState::Active(active) = &state else {
        let mut o = signed_out(&state);
        o.json = json!({ "state": state.clone().masked(), "home": env.home });
        return Err(o);
    };
    let store = Store::open(paths::account_db(&env.home, &active.user_id)).map_err(|e| failure(e.into()))?;
    let alphas = store.alpha_count().map_err(|e| failure(e.into()))?;
    let queue = store.queue_counts().map_err(|e| failure(e.into()))?;
    let schema = store.schema_version().map_err(|e| failure(e.into()))?;
    let minutes_left = active.expires_at.saturating_sub(now_secs()) / 60;
    let human = format!(
        "Signed in as {} ({})\nToken valid for {}h{:02}m{}\nAlphas mirrored: {alphas}\nQueue: {} queued, {} with BRAIN, {} to reconcile\nData: {}",
        pw_session::mask_email(&active.email),
        active.user_id,
        minutes_left / 60,
        minutes_left % 60,
        if active.renewable {
            ", renews automatically"
        } else {
            ""
        },
        queue.queued,
        queue.sent + queue.sending,
        queue.orphaned,
        env.home.display(),
    );
    Ok(Outcome::ok(
        human,
        json!({ "state": state.clone().masked(), "alphas": alphas, "queue": queue, "schemaVersion": schema, "home": env.home }),
    ))
}

pub async fn whoami(env: &Env) -> Result<Outcome, Outcome> {
    let ctx = signed_in(env).await?;
    let info = ctx.session.run(|c| async move { c.auth_status().await }).await;
    ctx.flush_calls();
    match info {
        Ok(Some(info)) => Ok(Outcome::ok(
            format!(
                "{} — token valid for {} more minutes\nPermissions: {}",
                info.user_id,
                info.expires_in / 60,
                info.permissions.join(", ")
            ),
            json!({ "userId": info.user_id, "expiresIn": info.expires_in, "permissions": info.permissions }),
        )),
        Ok(None) => Err(signed_out(&ctx.session.state())),
        Err(SessionError::Locked(state)) => Err(signed_out(&state)),
        Err(e) => Err(failure(e.into())),
    }
}

pub async fn quota(env: &Env) -> Result<Outcome, Outcome> {
    let ctx = signed_in(env).await?;
    let last = ctx.store.last_reported_quota().map_err(|e| failure(e.into()))?;
    Ok(match last {
        Some((remaining, at_ms)) => Outcome::ok(
            format!(
                "{remaining} simulations left today, as BRAIN reported {} minutes ago.",
                (pw_store::now_ms() - at_ms).max(0) / 60_000
            ),
            json!({ "remaining": remaining, "reportedAt": at_ms }),
        ),
        None => Outcome::ok(
            "Unknown: BRAIN reports the daily quota on simulation requests, and none has been made yet.",
            json!({ "remaining": null }),
        ),
    })
}

fn now_secs() -> u64 {
    u64::try_from(pw_store::now_ms() / 1000).unwrap_or(0)
}
