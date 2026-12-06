//! The crew's message board and autopilots, for the desktop app.

use std::sync::Arc;

use pw_auto::autopilot::{self, AutopilotCharter, AutopilotStatus};
use pw_store::crew::{CrewMessage, NewMessage};
use serde::{Deserialize, Serialize};

use crate::core::{CmdResult, CommandError, Core};

fn invalid(m: impl Into<String>) -> CommandError {
    CommandError::new("invalid", m)
}

fn engine_error(e: pw_auto::EngineError) -> CommandError {
    match e {
        pw_auto::EngineError::Store(s) => s.into(),
        pw_auto::EngineError::Session(s) => s.into(),
        pw_auto::EngineError::Invalid(m) => invalid(m),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadView {
    pub thread: String,
    pub messages: i64,
    pub last_at: i64,
    /// What the thread is about: a mission's title, a campaign's or an autopilot's name.
    pub title: String,
    pub kind: &'static str,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteInput {
    pub thread: String,
    pub to: String,
    pub text: String,
}

impl Core {
    fn describe_thread(store: &pw_store::Store, thread: &str) -> (String, &'static str) {
        if thread == pw_store::crew::GLOBAL {
            return ("Everything (lessons, notes for every run)".into(), "global");
        }
        if let Ok(a) = store.autopilot(thread) {
            return (a.name, "autopilot");
        }
        if let Ok(m) = store.mission(thread) {
            let title = m
                .plan
                .get("title")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Mission")
                .to_string();
            return (title, "mission");
        }
        if let Ok(c) = store.campaign(thread) {
            return (c.name, "campaign");
        }
        (thread.to_string(), "other")
    }

    pub async fn crew_threads(&self) -> CmdResult<Vec<ThreadView>> {
        let (_, store) = self.gate().await?;
        Ok(store
            .threads(100)?
            .into_iter()
            .map(|(thread, messages, last_at)| {
                let (title, kind) = Self::describe_thread(&store, &thread);
                ThreadView {
                    thread,
                    messages,
                    last_at,
                    title,
                    kind,
                }
            })
            .collect())
    }

    pub async fn crew_messages(&self, thread: &str, limit: u32) -> CmdResult<Vec<CrewMessage>> {
        let (_, store) = self.gate().await?;
        Ok(store.messages(thread, limit.clamp(1, 500))?)
    }

    /// Your note to a role; it reaches the role in its next brief.
    pub async fn crew_note(&self, note: &NoteInput) -> CmdResult<Vec<CrewMessage>> {
        let (_, store) = self.gate().await?;
        let roles: Vec<&str> = pw_auto::prompts::CrewRole::ALL
            .iter()
            .map(|r| r.as_str())
            .collect();
        if note.to != "all" && !roles.contains(&note.to.as_str()) {
            return Err(invalid(format!("unknown role {}", note.to)));
        }
        if note.text.trim().is_empty() {
            return Err(invalid("the note is empty"));
        }
        store.post_message(&NewMessage {
            thread: note.thread.clone(),
            from_role: "you".into(),
            to_role: note.to.clone(),
            kind: "note".into(),
            body: note.text.trim().to_string(),
            ..NewMessage::default()
        })?;
        Ok(store.messages(&note.thread, 200)?)
    }

    pub async fn autopilots(&self, trash: bool) -> CmdResult<Vec<AutopilotStatus>> {
        let (_, store) = self.gate().await?;
        store
            .autopilots(trash)?
            .into_iter()
            .map(|a| autopilot::status(&store, &a.id).map_err(CommandError::from))
            .collect()
    }

    pub async fn autopilot_get(&self, id: &str) -> CmdResult<AutopilotStatus> {
        let (_, store) = self.gate().await?;
        Ok(autopilot::status(&store, id)?)
    }

    pub async fn autopilot_save(
        &self,
        id: Option<&str>,
        name: &str,
        charter: &AutopilotCharter,
    ) -> CmdResult<AutopilotStatus> {
        let (engine, store) = self.engine().await?;
        let id = match id {
            Some(id) => {
                engine.edit_autopilot(id, name, charter).map_err(engine_error)?;
                id.to_string()
            }
            None => engine.create_autopilot(name, charter).map_err(engine_error)?,
        };
        Ok(autopilot::status(&store, &id)?)
    }

    /// start, pause, resume, stop, delete or restore.
    pub async fn autopilot_action(self: &Arc<Self>, id: &str, action: &str) -> CmdResult<AutopilotStatus> {
        let (engine, store) = self.engine().await?;
        match action {
            "start" => {
                engine.start_autopilot(id).map_err(engine_error)?;
            }
            "pause" => engine.pause_autopilot(id).map_err(engine_error)?,
            "resume" => engine.resume_autopilot(id).map_err(engine_error)?,
            "stop" => engine
                .stop_autopilot(id, "stopped by you")
                .map_err(engine_error)?,
            "delete" => {
                let a = store.autopilot(id)?;
                if matches!(
                    a.status,
                    pw_store::campaigns::RunStatus::Running | pw_store::campaigns::RunStatus::Paused
                ) {
                    engine.stop_autopilot(id, "deleted").map_err(engine_error)?;
                }
                store.delete_autopilot(id)?;
            }
            "restore" => store.restore_autopilot(id)?,
            other => return Err(invalid(format!("unknown action {other}"))),
        }
        Ok(autopilot::status(&store, id)?)
    }
}
