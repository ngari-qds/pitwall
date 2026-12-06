//! Runs the mock BRAIN on localhost for manual testing of the desktop app and the CLI:
//!
//! ```text
//! cargo run -p pw-mock-brain --example serve            # listens on http://127.0.0.1:8787
//! PITWALL_BRAIN_URL=http://127.0.0.1:8787 PITWALL_HOME=/tmp/pitwall-mock pnpm --filter @pitwall/desktop tauri dev
//! ```
//!
//! Sign in with `researcher@example.com` / `mock-password`. Set `MOCK_BIOMETRIC=1` to require the
//! biometric check (approved automatically 10 seconds after it is requested), `MOCK_ALPHAS=<n>`
//! to give the account `n` existing alphas to sync, and `MOCK_PORT` to listen elsewhere (0 picks a
//! free port). Keep a separate `PITWALL_HOME` for the mock so it never mixes with your real data.

use std::time::Duration;

use pw_mock_brain::{MockBrain, MockConfig};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let biometric = std::env::var("MOCK_BIOMETRIC").is_ok_and(|v| v == "1");
    let existing_alphas = std::env::var("MOCK_ALPHAS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let port: u16 = std::env::var("MOCK_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8787);
    let addr = format!("127.0.0.1:{port}");
    let mock = MockBrain::start_on(
        &addr,
        MockConfig {
            email: "researcher@example.com".into(),
            password: "mock-password".into(),
            require_biometric: biometric,
            existing_alphas,
            ..MockConfig::default()
        },
    )
    .await
    .map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            std::io::Error::new(
                e.kind(),
                format!("{addr} is in use (another mock still running?); pick another with MOCK_PORT=<port>"),
            )
        } else {
            e
        }
    })?;
    println!("{}", mock.base_url());
    loop {
        tokio::time::sleep(Duration::from_secs(10)).await;
        if biometric {
            mock.approve_biometric();
        }
    }
}
