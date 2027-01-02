use crate::core::{CmdResult, CommandError, Core};
use serde::Serialize;
use std::sync::Arc;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};

const WINDOW_PREFIX: &str = "pilot-brain-";

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new("invalid", message)
}

fn allowed(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && matches!(
            url.host_str(),
            Some("platform.worldquantbrain.com" | "support.worldquantbrain.com")
        )
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
}

fn destination(id: &str) -> CmdResult<reqwest::Url> {
    let url = match id {
        "simulate" => "https://platform.worldquantbrain.com/simulate",
        "alphas" => "https://platform.worldquantbrain.com/alphas",
        "data" => "https://platform.worldquantbrain.com/data",
        "competitions" => "https://platform.worldquantbrain.com/competition",
        "spc" => "https://platform.worldquantbrain.com/competition/spc/submissions",
        "support" => "https://support.worldquantbrain.com/hc/en-us",
        _ => return Err(invalid("Choose a registered BRAIN destination.")),
    };
    reqwest::Url::parse(url).map_err(|error| invalid(error.to_string()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowserStatus {
    open: bool,
}

pub(crate) fn close_signed_browsers(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(WINDOW_PREFIX) {
            let _ = window.close();
        }
    }
}

#[tauri::command]
pub(crate) async fn pilot_signed_browser(
    core: State<'_, Arc<Core>>,
    app: AppHandle,
    action: String,
    target: Option<String>,
) -> CmdResult<BrowserStatus> {
    crate::require_feature("research-pilot")?;
    let (cap, _) = core.gate().await?;
    let account = cap.user_id();
    if account.is_empty() || account.len() > 32 || !account.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(invalid("The BRAIN account could not be identified."));
    }
    let label = format!("{WINDOW_PREFIX}{account}");
    let window = app.get_webview_window(&label);
    match action.as_str() {
        "status" => {
            return Ok(BrowserStatus {
                open: window.is_some(),
            });
        }
        "close" => {
            if let Some(window) = window {
                window.close().map_err(|e| invalid(e.to_string()))?;
            }
            return Ok(BrowserStatus { open: false });
        }
        "focus" | "reload" => {
            let window = window.ok_or_else(|| invalid("Open the signed-in browser first."))?;
            if action == "reload" {
                window.reload().map_err(|e| invalid(e.to_string()))?;
            }
            window.set_focus().map_err(|e| invalid(e.to_string()))?;
        }
        "open" => {
            let url = destination(target.as_deref().unwrap_or("simulate"))?;
            if let Some(window) = window {
                window.navigate(url).map_err(|e| invalid(e.to_string()))?;
                window.set_focus().map_err(|e| invalid(e.to_string()))?;
            } else {
                let path = app
                    .path()
                    .app_local_data_dir()
                    .map_err(|e| invalid(e.to_string()))?
                    .join("pilot-browser-profiles")
                    .join(account);
                std::fs::create_dir_all(&path).map_err(|e| invalid(e.to_string()))?;
                // The window label is outside the application's Tauri capability scopes.
                // No scripts, credentials, or IPC are passed to the remote site.
                WebviewWindowBuilder::new(&app, label, WebviewUrl::External(url))
                    .title("Research Pilot — BRAIN browser")
                    .inner_size(1220.0, 850.0)
                    .data_directory(path)
                    .devtools(false)
                    .on_navigation(allowed)
                    .on_new_window(|_, _| NewWindowResponse::Deny)
                    .build()
                    .map_err(|e| invalid(e.to_string()))?;
            }
        }
        _ => return Err(invalid("Unknown signed-in browser action.")),
    }
    Ok(BrowserStatus { open: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_brain_hosts_over_https_can_navigate() {
        assert!(allowed(&destination("spc").unwrap()));
        for url in [
            "http://platform.worldquantbrain.com",
            "https://platform.worldquantbrain.com.example.org",
            "https://user@platform.worldquantbrain.com",
            "https://platform.worldquantbrain.com:8443",
            "https://127.0.0.1",
            "http://tauri.localhost",
        ] {
            assert!(!allowed(&reqwest::Url::parse(url).unwrap()), "{url}");
        }
    }
}
