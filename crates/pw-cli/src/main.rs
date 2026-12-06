use std::io::{Read, Write};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use pw_cli::{Cli, Env, Terminal};
use pw_session::SessionConfig;
use pw_session::secrets::SecretStore;

#[cfg(feature = "os-keychain")]
fn secret_store() -> Arc<dyn SecretStore> {
    Arc::new(pw_session::secrets::KeychainStore)
}

#[cfg(not(feature = "os-keychain"))]
fn secret_store() -> Arc<dyn SecretStore> {
    // Without a credential store nothing can be remembered between runs.
    Arc::new(pw_session::secrets::MemoryStore::default())
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("PITWALL_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    let Some(home) = pw_store::relocate::resolve_home(cli.home.clone()) else {
        eprintln!("error: cannot find a data directory; set PITWALL_HOME or pass --home");
        return ExitCode::FAILURE;
    };
    let env = Env {
        home,
        brain_url: std::env::var("PITWALL_BRAIN_URL")
            .unwrap_or_else(|_| pw_brain::DEFAULT_BASE_URL.to_string()),
        secrets: secret_store(),
        prompt: Arc::new(Terminal),
        session: SessionConfig {
            // One BRAIN account per device: keep a copy of the binding outside the data folder too.
            device_binding_files: pw_session::device::default_config_dir()
                .map(|d| vec![d.join(pw_session::device::BINDING_FILE)])
                .unwrap_or_default(),
            ..SessionConfig::default()
        },
        stdin: Box::new(|| {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s)?;
            Ok(s)
        }),
    };
    let outcome = pw_cli::run(&cli, &env).await;
    // A reader that stops early (`pitwall export pnl | head`) closes the pipe; that is not an
    // error worth a panic, so write errors are ignored.
    if cli.json && !outcome.json.is_null() {
        let json = serde_json::to_string_pretty(&outcome.json).unwrap_or_default();
        let _ = writeln!(std::io::stdout().lock(), "{json}");
    } else if outcome.code == 0 {
        if !outcome.human.is_empty() {
            let _ = writeln!(std::io::stdout().lock(), "{}", outcome.human);
        }
    } else {
        let _ = writeln!(std::io::stderr().lock(), "{}", outcome.human);
    }
    ExitCode::from(outcome.code)
}
