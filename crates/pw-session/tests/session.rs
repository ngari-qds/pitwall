#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use pw_brain::BrainClient;
use pw_mock_brain::{MockBrain, MockConfig};
use pw_session::secrets::{MemoryStore, SERVICE_PASSWORD, SERVICE_TOKEN, SecretStore};
use pw_session::{Clock, LockReason, SessionConfig, SessionError, SessionManager, SessionState};

const EMAIL: &str = "researcher@example.com";
const PASSWORD: &str = "correct horse battery staple";

#[derive(Debug)]
struct ManualClock(AtomicU64);

impl ManualClock {
    fn new() -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(1_800_000_000)))
    }
    fn advance(&self, secs: u64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Rig {
    mock: MockBrain,
    store: Arc<MemoryStore>,
    dir: tempfile::TempDir,
    clock: Arc<ManualClock>,
}

impl Rig {
    async fn new(cfg: MockConfig) -> Self {
        Self {
            mock: MockBrain::start(cfg).await.unwrap(),
            store: Arc::new(MemoryStore::default()),
            dir: tempfile::tempdir().unwrap(),
            clock: ManualClock::new(),
        }
    }

    async fn default() -> Self {
        Self::new(MockConfig {
            email: EMAIL.into(),
            password: PASSWORD.into(),
            ..MockConfig::default()
        })
        .await
    }

    /// A fresh manager over the same store and directory, as after an app restart.
    fn manager(&self) -> Arc<SessionManager> {
        let client = BrainClient::new(&self.mock.base_url()).unwrap();
        let cfg = SessionConfig {
            clock: self.clock.clone(),
            ..SessionConfig::default()
        };
        SessionManager::new(client, self.store.clone(), self.dir.path(), cfg)
    }

    fn sign_ins(&self) -> usize {
        self.mock
            .calls()
            .iter()
            .filter(|c| c.as_str() == "POST /authentication")
            .count()
    }
}

fn is_active(s: &SessionState) -> bool {
    matches!(s, SessionState::Active(_))
}

#[tokio::test]
async fn first_start_is_signed_out_and_gated() {
    let rig = Rig::default().await;
    let m = rig.manager();
    assert_eq!(m.restore().await, SessionState::SignedOut { email: None });
    assert!(m.capability().is_none());
    assert!(matches!(m.ensure_active().await, Err(SessionError::Locked(_))));
    let gated = m.run(|c| async move { c.operators().await }).await;
    assert!(matches!(gated, Err(SessionError::Locked(_))));
    assert!(
        rig.mock.calls().is_empty(),
        "a signed-out app must not talk to BRAIN"
    );
}

#[tokio::test]
async fn sign_in_stores_secrets_in_the_store_not_on_disk() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.restore().await;
    let state = m.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    let SessionState::Active(active) = state else {
        panic!("expected active, got {state:?}")
    };
    assert_eq!(active.user_id, "MOCK0001");
    assert!(active.renewable);
    assert!(active.persistent);
    assert_eq!(
        rig.store.get(SERVICE_PASSWORD, EMAIL).unwrap().as_deref(),
        Some(PASSWORD)
    );
    assert!(rig.store.get(SERVICE_TOKEN, EMAIL).unwrap().is_some());

    let on_disk = std::fs::read_to_string(rig.dir.path().join("profile.json")).unwrap();
    assert!(on_disk.contains(EMAIL));
    assert!(
        !on_disk.contains(PASSWORD),
        "the password must never be written to a file"
    );
    for entry in std::fs::read_dir(rig.dir.path()).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            ["profile.json", "session.lock", "device-binding.json"].contains(&name.as_str()),
            "unexpected file {name}"
        );
        let text = std::fs::read_to_string(rig.dir.path().join(&name)).unwrap_or_default();
        assert!(!text.contains(PASSWORD), "{name} must not contain the password");
    }
}

#[tokio::test]
async fn restart_restores_without_signing_in_again() {
    let rig = Rig::default().await;
    rig.manager().sign_in(EMAIL, PASSWORD, false).await.unwrap();
    assert_eq!(rig.sign_ins(), 1);

    let restarted = rig.manager();
    assert!(is_active(&restarted.restore().await));
    assert_eq!(rig.sign_ins(), 1, "a valid stored token must be reused");
    let ops = restarted
        .run(|c| async move { c.operators().await })
        .await
        .unwrap();
    assert!(!ops.is_empty());
}

#[tokio::test]
async fn rejected_token_renews_silently_once() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    rig.mock.expire_tokens();

    let ops = m.run(|c| async move { c.operators().await }).await.unwrap();
    assert!(!ops.is_empty());
    assert_eq!(rig.sign_ins(), 2);
    assert!(is_active(&m.state()));
}

#[tokio::test]
async fn concurrent_401s_share_one_renewal() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    rig.mock.expire_tokens();

    let tasks: Vec<_> = (0..10)
        .map(|_| {
            let m = m.clone();
            tokio::spawn(async move { m.run(|c| async move { c.operators().await }).await })
        })
        .collect();
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert_eq!(rig.sign_ins(), 2, "ten failed requests, one renewal");
}

#[tokio::test]
async fn clock_expiry_renews_before_use() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    rig.clock.advance(14_400 - 20 * 60); // 20 minutes left, under the 30-minute threshold

    let cap = m.ensure_active().await.unwrap();
    assert_eq!(rig.sign_ins(), 2);
    assert!(cap.expires_at() > rig.clock.now() + 3 * 3600);
    // Comfortably valid now: no more sign-ins.
    m.ensure_active().await.unwrap();
    assert_eq!(rig.sign_ins(), 2);
}

#[tokio::test]
async fn without_remember_the_session_locks_when_it_expires() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.sign_in(EMAIL, PASSWORD, false).await.unwrap();
    assert!(rig.store.get(SERVICE_PASSWORD, EMAIL).unwrap().is_none());

    rig.clock.advance(14_400 - 20 * 60);
    m.ensure_active()
        .await
        .expect("still usable for a while without renewing");
    assert_eq!(rig.sign_ins(), 1);

    rig.clock.advance(20 * 60);
    let err = m.ensure_active().await.unwrap_err();
    assert!(matches!(
        err,
        SessionError::Locked(SessionState::Locked {
            reason: LockReason::Expired,
            ..
        })
    ));
    assert_eq!(rig.sign_ins(), 1);

    // Restarting after expiry shows the lock screen with the email filled in.
    let restarted = rig.manager();
    assert_eq!(
        restarted.restore().await,
        SessionState::Locked {
            email: EMAIL.into(),
            reason: LockReason::Expired
        }
    );
}

#[tokio::test]
async fn restart_after_expiry_renews_with_a_remembered_password() {
    let rig = Rig::default().await;
    rig.manager().sign_in(EMAIL, PASSWORD, true).await.unwrap();
    rig.clock.advance(5 * 3600);
    let restarted = rig.manager();
    assert!(is_active(&restarted.restore().await));
    assert_eq!(rig.sign_ins(), 2);
}

#[tokio::test]
async fn wrong_password_is_reported_and_not_stored() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.restore().await;
    let err = m.sign_in(EMAIL, "hunter2", true).await.unwrap_err();
    assert!(matches!(err, SessionError::InvalidCredentials));
    assert_eq!(m.state(), SessionState::SignedOut { email: None });
    assert!(rig.store.get(SERVICE_PASSWORD, EMAIL).unwrap().is_none());
}

#[tokio::test]
async fn a_remembered_password_rejected_on_renewal_is_forgotten_and_not_retried() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    // The password changed on the website.
    rig.store.set(SERVICE_PASSWORD, EMAIL, "stale").unwrap();
    rig.mock.expire_tokens();

    let err = m.run(|c| async move { c.operators().await }).await.unwrap_err();
    assert!(matches!(
        err,
        SessionError::Locked(SessionState::Locked {
            reason: LockReason::PasswordRejected,
            ..
        })
    ));
    assert!(rig.store.get(SERVICE_PASSWORD, EMAIL).unwrap().is_none());
    let attempts = rig.sign_ins();
    for _ in 0..3 {
        assert!(m.ensure_active().await.is_err());
    }
    assert_eq!(
        rig.sign_ins(),
        attempts,
        "a locked session must not keep guessing"
    );

    // Typing the right password unlocks it.
    assert!(is_active(&m.sign_in(EMAIL, PASSWORD, true).await.unwrap()));
}

#[tokio::test]
async fn biometric_sign_in() {
    let rig = Rig::new(MockConfig {
        email: EMAIL.into(),
        password: PASSWORD.into(),
        require_biometric: true,
        ..MockConfig::default()
    })
    .await;
    let m = rig.manager();
    m.restore().await;
    let SessionState::BiometricRequired { url, .. } = m.sign_in(EMAIL, PASSWORD, true).await.unwrap() else {
        panic!("expected a biometric challenge")
    };
    assert!(url.contains("persona"));
    assert!(m.capability().is_none());

    // Not done in the browser yet.
    assert!(matches!(
        m.complete_biometric().await.unwrap(),
        SessionState::BiometricRequired { .. }
    ));

    rig.mock.approve_biometric();
    assert!(is_active(&m.complete_biometric().await.unwrap()));
    let profile = std::fs::read_to_string(rig.dir.path().join("profile.json")).unwrap();
    assert!(profile.contains("lastBiometricAt"));
    assert!(m.capability().is_some());
}

#[tokio::test]
async fn a_session_ending_in_use_locks_and_waits_for_you_to_ask_for_the_check() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    rig.mock.require_biometric_again();
    rig.mock.expire_tokens();

    // The renewal meets a biometric check: locked, nothing opened.
    let err = m.run(|c| async move { c.operators().await }).await.unwrap_err();
    assert!(matches!(err, SessionError::Locked(_)));
    assert!(matches!(
        m.state(),
        SessionState::Locked {
            reason: LockReason::BiometricRequired,
            ..
        }
    ));
    let before = rig.sign_ins();
    // Background work does not start another check.
    assert!(m.ensure_active().await.is_err());
    assert_eq!(rig.sign_ins(), before);

    // You ask: BRAIN is asked for a fresh link, never one fetched in the background.
    let SessionState::BiometricRequired { url, .. } = m.request_biometric().await.unwrap() else {
        panic!("expected the biometric check")
    };
    assert!(url.contains("persona"));
    assert_eq!(rig.sign_ins(), before + 1);
    rig.mock.approve_biometric();
    assert!(is_active(&m.complete_biometric().await.unwrap()));
}

#[tokio::test]
async fn at_start_up_an_expired_session_locks_and_waits_for_you_to_ask_for_the_check() {
    let rig = Rig::default().await;
    rig.manager().sign_in(EMAIL, PASSWORD, true).await.unwrap();
    rig.mock.require_biometric_again();
    rig.mock.expire_tokens();
    rig.clock.advance(5 * 3600);
    let restarted = rig.manager();
    restarted.restore().await;
    assert!(
        matches!(
            restarted.state(),
            SessionState::Locked {
                reason: LockReason::BiometricRequired,
                ..
            }
        ),
        "{:?}",
        restarted.state()
    );
    // Nothing starts until you click; then the check is there.
    assert!(restarted.ensure_active().await.is_err());
    assert!(matches!(
        restarted.request_biometric().await.unwrap(),
        SessionState::BiometricRequired { .. }
    ));
}

#[tokio::test]
async fn sign_out_removes_secrets_and_keeps_the_email() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    m.sign_out(false).await.unwrap();
    assert_eq!(
        m.state(),
        SessionState::SignedOut {
            email: Some(EMAIL.into())
        }
    );
    assert!(rig.store.get(SERVICE_PASSWORD, EMAIL).unwrap().is_none());
    assert!(rig.store.get(SERVICE_TOKEN, EMAIL).unwrap().is_none());

    // A restart must not sign back in.
    let restarted = rig.manager();
    assert!(!is_active(&restarted.restore().await));
    assert_eq!(rig.sign_ins(), 1);

    restarted.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    restarted.sign_out(true).await.unwrap();
    assert_eq!(restarted.state(), SessionState::SignedOut { email: None });
    assert!(!rig.dir.path().join("profile.json").exists());
}

#[tokio::test]
async fn two_processes_renew_once() {
    let rig = Rig::default().await;
    let desktop = rig.manager();
    desktop.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    let cli = rig.manager();
    assert!(is_active(&cli.restore().await));
    rig.mock.expire_tokens();

    let (a, b) = tokio::join!(
        desktop.run(|c| async move { c.operators().await }),
        cli.run(|c| async move { c.operators().await }),
    );
    a.unwrap();
    b.unwrap();
    assert_eq!(
        rig.sign_ins(),
        2,
        "the second process must adopt the first one's token"
    );
}

#[tokio::test]
async fn an_unreachable_brain_keeps_a_valid_token_and_locks_an_expired_one() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.sign_in(EMAIL, PASSWORD, true).await.unwrap();

    rig.clock.advance(14_400 - 20 * 60);
    rig.mock.fail_next(503, 1);
    m.ensure_active()
        .await
        .expect("a still-valid token keeps working while BRAIN is down");

    rig.clock.advance(20 * 60);
    rig.mock.fail_next(503, 1);
    assert!(matches!(m.ensure_active().await, Err(SessionError::Brain(_))));
    assert!(matches!(
        m.state(),
        SessionState::Locked {
            reason: LockReason::Unreachable(_),
            ..
        }
    ));

    // Back online: the next use renews.
    tokio::time::sleep(Duration::from_millis(1)).await;
    m.ensure_active().await.unwrap();
    assert!(is_active(&m.state()));
}

#[tokio::test]
async fn state_changes_are_broadcast() {
    let rig = Rig::default().await;
    let m = rig.manager();
    let mut rx = m.subscribe();
    m.restore().await;
    m.sign_in(EMAIL, PASSWORD, true).await.unwrap();
    rx.changed().await.unwrap();
    assert!(is_active(&rx.borrow_and_update()));
    let json = serde_json::to_value(m.state()).unwrap();
    assert_eq!(json["state"], "active");
    assert_eq!(json["userId"], "MOCK0001");
}

/// A credential store that refuses every write, like Linux without a Secret Service.
#[derive(Debug, Default)]
struct NoKeychain;

impl SecretStore for NoKeychain {
    fn get(&self, _: &str, _: &str) -> Result<Option<String>, pw_session::secrets::StoreError> {
        Ok(None)
    }
    fn set(&self, _: &str, _: &str, _: &str) -> Result<(), pw_session::secrets::StoreError> {
        Err(pw_session::secrets::StoreError(
            "no Secret Service on this system".into(),
        ))
    }
    fn delete(&self, _: &str, _: &str) -> Result<(), pw_session::secrets::StoreError> {
        Ok(())
    }
}

#[tokio::test]
async fn without_a_credential_store_the_session_lives_in_memory() {
    let rig = Rig::default().await;
    let client = BrainClient::new(&rig.mock.base_url()).unwrap();
    let cfg = SessionConfig {
        clock: rig.clock.clone(),
        ..SessionConfig::default()
    };
    let m = SessionManager::new(client, Arc::new(NoKeychain), rig.dir.path(), cfg);
    m.restore().await;
    let SessionState::Active(active) = m.sign_in(EMAIL, PASSWORD, true).await.unwrap() else {
        panic!("signing in must not fail because secrets cannot be stored")
    };
    assert!(!active.persistent);
    assert!(
        !active.renewable,
        "a password that could not be stored cannot renew the session"
    );
    m.run(|c| async move { c.operators().await }).await.unwrap();
}

#[tokio::test]
async fn a_device_belongs_to_the_first_account_that_signs_in() {
    let rig = Rig::default().await;
    let m = rig.manager();
    m.restore().await;
    assert!(m.device_owner().is_none());
    assert!(is_active(&m.sign_in(EMAIL, PASSWORD, true).await.unwrap()));
    assert_eq!(m.device_owner().as_deref(), Some("re•••r@e•••.com"));

    // Signing out, even forgetting the email, does not free the device.
    m.sign_out(true).await.unwrap();
    let before = rig.sign_ins();
    let refused = m.sign_in("someone.else@example.com", "anything", true).await;
    assert!(
        matches!(refused, Err(SessionError::DeviceBound { .. })),
        "{refused:?}"
    );
    // Refused before anything was sent to BRAIN.
    assert_eq!(rig.sign_ins(), before);
    assert!(matches!(m.state(), SessionState::SignedOut { .. }));

    // The owner can always sign back in, after a restart too. (The device check ignores letter
    // case; the mock BRAIN does not, so only spacing varies here.)
    let again = rig.manager();
    again.restore().await;
    assert!(is_active(
        &again
            .sign_in(&format!(" {EMAIL} "), PASSWORD, true)
            .await
            .unwrap()
    ));
    assert!(matches!(
        rig.manager()
            .sign_in("someone.else@example.com", "anything", false)
            .await,
        Err(SessionError::DeviceBound { .. })
    ));
}
