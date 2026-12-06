//! First run (roadmap 12.3): whether the welcome flow was finished for this account.

use serde::Serialize;

use crate::core::{CmdResult, Core};

const DONE_KEY: &str = "onboarding.done";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingState {
    /// The welcome flow was finished or skipped for this account.
    pub done: bool,
}

impl Core {
    pub async fn onboarding_state(&self) -> CmdResult<OnboardingState> {
        let (_, store) = self.gate().await?;
        Ok(OnboardingState {
            done: store.meta(DONE_KEY)?.is_some(),
        })
    }

    /// Finished or skipped: the welcome flow does not open again for this account.
    pub async fn onboarding_finish(&self) -> CmdResult<()> {
        let (_, store) = self.gate().await?;
        store.set_meta(DONE_KEY, &pw_store::now_ms().to_string())?;
        Ok(())
    }
}
