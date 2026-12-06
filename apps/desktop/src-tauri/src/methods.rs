//! The methods you turned off (Settings → Methods): campaigns, Autopilot and Invent never draft
//! or rework with them. Judging and learning methods always run, so they cannot be turned off.

use crate::care::blocking;
use crate::core::{CmdResult, Core};

impl Core {
    /// The ids of the methods turned off, sorted.
    pub async fn methods_disabled(&self) -> CmdResult<Vec<String>> {
        let (_, store) = self.gate().await?;
        let off = blocking(move || Ok(pw_auto::methods::disabled(&store))).await?;
        let mut list: Vec<String> = off.into_iter().collect();
        list.sort();
        Ok(list)
    }

    /// Turns a method on or off; returns the ids now off.
    pub async fn method_set_enabled(&self, id: String, on: bool) -> CmdResult<Vec<String>> {
        let (_, store) = self.gate().await?;
        blocking(move || pw_auto::methods::set_enabled(&store, &id, on)).await
    }
}

impl Core {
    /// Today's campaign budget: the daily total you set (if any) and each running campaign's share.
    pub async fn budget_plan(&self) -> CmdResult<pw_auto::budget::Plan> {
        let (_, store) = self.gate().await?;
        blocking(move || pw_auto::budget::plan(&store)).await
    }

    /// Sets the simulations a day campaigns may use (`None` or 0: no daily limit beyond BRAIN's
    /// quota); returns today's plan.
    pub async fn budget_set_daily(&self, daily: Option<u32>) -> CmdResult<pw_auto::budget::Plan> {
        let (_, store) = self.gate().await?;
        blocking(move || {
            pw_auto::budget::set_daily(&store, daily)?;
            pw_auto::budget::plan(&store)
        })
        .await
    }
}

impl Core {
    /// A campaign candidate's story: what stopped it, the repairs tried, the next one worth trying.
    pub async fn candidate_timeline(&self, id: String) -> CmdResult<pw_auto::timeline::Timeline> {
        let (_, store) = self.gate().await?;
        blocking(move || pw_auto::timeline::timeline(&store, &id)).await
    }
}

impl Core {
    /// Your least-correlated set with the best combined Sharpe in a region and delay, written as a
    /// SuperAlpha (a tag for its members, the selection that picks them, a diversification combo).
    pub async fn ensemble_build(
        &self,
        region: String,
        delay: i64,
        size: usize,
        max_corr: f64,
    ) -> CmdResult<pw_auto::ensemble::Ensemble> {
        let (_, store) = self.gate().await?;
        blocking(move || pw_auto::ensemble::build(&store, &region, delay, size, max_corr)).await
    }
}

impl Core {
    fn quota_left(&self) -> pw_auto::digest::QuotaLeft {
        let q = self.governor().quota();
        pw_auto::digest::QuotaLeft {
            remaining: q.remaining,
            limit: q.limit,
        }
    }

    pub async fn digest_settings(&self) -> CmdResult<pw_auto::digest::DigestSettings> {
        let (_, store) = self.gate().await?;
        blocking(move || Ok(pw_auto::digest::settings(&store))).await
    }

    pub async fn digest_set(
        &self,
        settings: pw_auto::digest::DigestSettings,
    ) -> CmdResult<pw_auto::digest::DigestSettings> {
        let (_, store) = self.gate().await?;
        blocking(move || pw_auto::digest::set_settings(&store, settings)).await
    }

    /// Today's digest, sent now as a notice (whatever the hour), and returned.
    pub async fn digest_now(&self) -> CmdResult<pw_auto::digest::Digest> {
        let (_, store) = self.gate().await?;
        let quota = self.quota_left();
        let d = blocking(move || pw_auto::digest::compose(&store, pw_store::now_ms(), quota)).await?;
        self.notify("digest", d.title.clone(), d.body.clone());
        Ok(d)
    }

    /// Sends the daily digest once a day at your hour, while signed in.
    pub async fn run_digest(self: std::sync::Arc<Self>) {
        tokio::time::sleep(std::time::Duration::from_secs(90)).await;
        loop {
            if matches!(self.session().state(), pw_session::SessionState::Active(_))
                && let Ok((_, store)) = self.gate().await
            {
                let quota = self.quota_left();
                let r = blocking(move || {
                    if !pw_auto::digest::due(&store) {
                        return Ok(None);
                    }
                    let d = pw_auto::digest::compose(&store, pw_store::now_ms(), quota)?;
                    pw_auto::digest::mark_sent(&store)?;
                    Ok(Some(d))
                })
                .await;
                match r {
                    Ok(Some(d)) => self.notify("digest", d.title, d.body),
                    Ok(None) => {}
                    Err(e) => tracing::warn!("the daily digest failed: {}", e.message),
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
        }
    }
}

/// Where a settings export was written.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsExported {
    pub path: String,
    pub templates: usize,
    pub settings: usize,
}

impl Core {
    /// Writes your templates, rulebook edits and settings (with the window's part) to a new file in
    /// the exports folder. Never secrets.
    pub async fn settings_export(&self, ui: serde_json::Value) -> CmdResult<SettingsExported> {
        let (_, store) = self.gate().await?;
        let dir = self.exports_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| crate::core::CommandError::new("internal", format!("{}: {e}", dir.display())))?;
        let path = dir.join(format!(
            "pitwall-settings-{}.json",
            pw_store::backup::stamp(pw_store::now_ms())
        ));
        let target = path.clone();
        let (templates, settings) = blocking(move || {
            let b = pw_auto::bundle::export(&store, ui)?;
            let text =
                serde_json::to_string_pretty(&b).map_err(|e| pw_store::StoreError::Invalid(e.to_string()))?;
            std::fs::write(&target, text)
                .map_err(|e| pw_store::StoreError::Invalid(format!("{}: {e}", target.display())))?;
            Ok((b.templates.len(), b.settings.len()))
        })
        .await?;
        Ok(SettingsExported {
            path: path.display().to_string(),
            templates,
            settings,
        })
    }

    /// Applies a settings export (the file's text).
    pub async fn settings_import(&self, text: String) -> CmdResult<pw_auto::bundle::ImportReport> {
        let (_, store) = self.gate().await?;
        let bundle: pw_auto::bundle::Bundle = serde_json::from_str(&text).map_err(|e| {
            crate::core::CommandError::new("invalid", format!("not a Pitwall settings export: {e}"))
        })?;
        let report =
            blocking(move || pw_auto::bundle::import(&store, &bundle).map_err(pw_store::StoreError::Invalid))
                .await?;
        // Settings read into memory pick up the imported values.
        self.forget_catalog().await;
        self.notifications_get().await.ok();
        Ok(report)
    }
}
