use crate::core::{CmdResult, CommandError, Core};
use serde::Serialize;
use std::sync::Arc;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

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
        "community" => "https://support.worldquantbrain.com/hc/en-us/community/topics",
        "support" => "https://support.worldquantbrain.com/hc/en-us",
        _ => return Err(invalid("Choose a registered BRAIN destination.")),
    };
    reqwest::Url::parse(url).map_err(|error| invalid(error.to_string()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowserTab {
    id: String,
    title: String,
    kind: &'static str,
    public_url: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowserStatus {
    tabs: Vec<BrowserTab>,
}

pub(crate) fn close_signed_browsers(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(WINDOW_PREFIX) {
            let _ = window.close();
        }
    }
}

fn research_url(input: &str) -> CmdResult<reqwest::Url> {
    let url = pw_auto::web::Web::new().allowed(input).map_err(invalid)?;
    if url.scheme() != "https" || url.port_or_known_default() != Some(443) {
        return Err(invalid("Use a public HTTPS research URL."));
    }
    Ok(url)
}

#[tauri::command]
pub(crate) async fn pilot_signed_browser(
    core: State<'_, Arc<Core>>,
    app: AppHandle,
    action: String,
    target: Option<String>,
    tab_id: Option<String>,
) -> CmdResult<BrowserStatus> {
    crate::require_feature("research-pilot")?;
    let (cap, _) = core.gate().await?;
    let account = cap.user_id();
    if account.is_empty() || account.len() > 32 || !account.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(invalid("The BRAIN account could not be identified."));
    }
    let prefix = format!("{WINDOW_PREFIX}{account}-");
    match action.as_str() {
        "status" => {}
        "external" => {
            let url = destination(target.as_deref().unwrap_or("simulate"))?;
            app.opener()
                .open_url(url.as_str(), None::<&str>)
                .map_err(|e| invalid(e.to_string()))?;
        }
        "close" | "focus" | "reload" => {
            let id = tab_id
                .as_deref()
                .filter(|id| id.starts_with(&prefix))
                .ok_or_else(|| invalid("Choose a browser tab for this account."))?;
            let window = app
                .get_webview_window(id)
                .ok_or_else(|| invalid("This browser tab has closed."))?;
            if action == "close" {
                window.destroy().map_err(|e| invalid(e.to_string()))?;
            } else {
                if action == "reload" {
                    window.reload().map_err(|e| invalid(e.to_string()))?;
                }
                window.set_focus().map_err(|e| invalid(e.to_string()))?;
            }
        }
        "open" | "research" => {
            if app
                .webview_windows()
                .keys()
                .filter(|label| label.starts_with(&prefix))
                .count()
                >= 12
            {
                return Err(invalid("Close a Pilot browser tab before opening another."));
            }
            let brain = action == "open";
            let url = if brain {
                destination(target.as_deref().unwrap_or("simulate"))?
            } else {
                research_url(target.as_deref().unwrap_or_default())?
            };
            let origin = url.origin();
            let label = format!(
                "{prefix}{}-{}",
                if brain { "brain" } else { "research" },
                pw_store::new_id()
            );
            let path = app
                .path()
                .app_local_data_dir()
                .map_err(|e| invalid(e.to_string()))?
                .join(if brain {
                    "pilot-browser-profiles"
                } else {
                    "pilot-research-profiles"
                })
                .join(account);
            std::fs::create_dir_all(&path).map_err(|e| invalid(e.to_string()))?;
            // Remote windows have no Tauri permissions, injected script, or access to Pitwall storage.
            // Research navigation stays on the explicitly opened origin. New origins get their own tab.
            WebviewWindowBuilder::new(&app, label.as_str(), WebviewUrl::External(url))
                .title(format!(
                    "Research Pilot — {}",
                    if brain {
                        target.as_deref().unwrap_or("simulate")
                    } else {
                        "Research"
                    }
                ))
                .inner_size(1220.0, 850.0)
                .data_directory(path)
                .devtools(false)
                .on_navigation(move |next| {
                    if brain {
                        allowed(next)
                    } else {
                        next.origin() == origin && next.username().is_empty() && next.password().is_none()
                    }
                })
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()
                .map_err(|e| invalid(e.to_string()))?;
        }
        _ => return Err(invalid("Unknown signed-in browser action.")),
    }
    let mut tabs: Vec<_> = app
        .webview_windows()
        .into_iter()
        .filter_map(|(id, window)| {
            let slot = id.strip_prefix(&prefix)?;
            let brain = slot.starts_with("brain-");
            let url = window.url().ok();
            let title = if brain {
                url.as_ref()
                    .map(|page| page.path().to_string())
                    .filter(|part| part != "/")
                    .unwrap_or_else(|| "BRAIN".into())
            } else {
                url.as_ref()
                    .and_then(|page| page.host_str())
                    .unwrap_or("Research")
                    .to_owned()
            };
            Some(BrowserTab {
                id,
                title,
                kind: if brain { "brain" } else { "research" },
                public_url: if brain {
                    None
                } else {
                    url.map(|mut url| {
                        url.set_query(None);
                        url.set_fragment(None);
                        url.to_string()
                    })
                },
            })
        })
        .collect();
    tabs.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(BrowserStatus { tabs })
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

    #[test]
    fn public_tabs_keep_brain_and_local_addresses_out_of_the_research_profile() {
        assert!(research_url("https://arxiv.org/abs/2301.00001").is_ok());
        for url in [
            "http://arxiv.org/",
            "https://platform.worldquantbrain.com/",
            "https://127.0.0.1/",
            "https://arxiv.org:8080/",
            "https://alice@arxiv.org/",
        ] {
            assert!(research_url(url).is_err(), "{url}");
        }
    }
}
