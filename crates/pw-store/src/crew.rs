//! The crew's message board and autopilots.
//!
//! Agents hand work to each other through the board: a brief from the coordinator, a proposal, a
//! critique sent back, a handoff, a decision, a lesson. Your own notes go on it too, addressed to a
//! role, and reach that role in its next brief. Messages are append-only and grouped in threads (a
//! campaign, a mission, an autopilot, or `global`).

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::campaigns::RunStatus;
use crate::{Result, Store, StoreError, new_id, now_ms};

pub const GLOBAL: &str = "global";

const KINDS: &[&str] = &[
    "brief", "proposal", "critique", "question", "answer", "handoff", "decision", "lesson", "note", "stop",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMessage {
    pub id: i64,
    pub thread: String,
    pub from_role: String,
    /// A role, `all`, or `you`.
    pub to_role: String,
    pub kind: String,
    pub body: String,
    pub data: Value,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub created_at: i64,
}

/// A message to post.
#[derive(Debug, Clone, Default)]
pub struct NewMessage {
    pub thread: String,
    pub from_role: String,
    pub to_role: String,
    pub kind: String,
    pub body: String,
    pub data: Value,
    pub provider: Option<String>,
    pub model: Option<String>,
}

fn message_row(r: &Row<'_>) -> rusqlite::Result<CrewMessage> {
    let data: String = r.get(6)?;
    Ok(CrewMessage {
        id: r.get(0)?,
        thread: r.get(1)?,
        from_role: r.get(2)?,
        to_role: r.get(3)?,
        kind: r.get(4)?,
        body: r.get(5)?,
        data: serde_json::from_str(&data).unwrap_or(Value::Null),
        provider: r.get(7)?,
        model: r.get(8)?,
        created_at: r.get(9)?,
    })
}

const MESSAGE_COLUMNS: &str =
    "id, thread, from_role, to_role, kind, body, data_json, provider, model, created_at";

/// What an autopilot is: its charter (goal, boundaries, budgets, stop rules) is kept as JSON and
/// read by the automation layer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Autopilot {
    pub id: String,
    pub name: String,
    pub charter: Value,
    pub status: RunStatus,
    pub task_id: Option<String>,
    pub stop_reason: Option<String>,
    pub missions: i64,
    pub deleted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}

const AUTOPILOT_COLUMNS: &str = "id, name, charter_json, status, task_id, stop_reason, missions, deleted_at, created_at, updated_at, started_at, finished_at";

fn autopilot_row(r: &Row<'_>) -> rusqlite::Result<(Autopilot, String, String)> {
    Ok((
        Autopilot {
            id: r.get(0)?,
            name: r.get(1)?,
            charter: Value::Null,
            status: RunStatus::Draft,
            task_id: r.get(4)?,
            stop_reason: r.get(5)?,
            missions: r.get(6)?,
            deleted_at: r.get(7)?,
            created_at: r.get(8)?,
            updated_at: r.get(9)?,
            started_at: r.get(10)?,
            finished_at: r.get(11)?,
        },
        r.get(2)?,
        r.get(3)?,
    ))
}

fn autopilot_finish((mut a, charter, status): (Autopilot, String, String)) -> Result<Autopilot> {
    a.charter = serde_json::from_str(&charter)?;
    a.status = RunStatus::parse(&status)?;
    Ok(a)
}

impl Store {
    // ── The board ────────────────────────────────────────────────────────────────────────────────

    pub fn post_message(&self, m: &NewMessage) -> Result<i64> {
        if !KINDS.contains(&m.kind.as_str()) {
            return Err(StoreError::Invalid(format!("unknown message kind {}", m.kind)));
        }
        if m.thread.trim().is_empty() || m.body.trim().is_empty() {
            return Err(StoreError::Invalid("a message needs a thread and a body".into()));
        }
        let data = if m.data.is_null() {
            "{}".to_string()
        } else {
            m.data.to_string()
        };
        let conn = self.conn();
        conn.execute(
            "INSERT INTO crew_message (thread, from_role, to_role, kind, body, data_json, provider, model, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                m.thread,
                m.from_role,
                m.to_role,
                m.kind,
                m.body,
                data,
                m.provider,
                m.model,
                now_ms()
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// A thread's messages, oldest first (the last `limit`).
    pub fn messages(&self, thread: &str, limit: u32) -> Result<Vec<CrewMessage>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {MESSAGE_COLUMNS} FROM (
                SELECT * FROM crew_message WHERE thread = ?1 ORDER BY id DESC LIMIT ?2
             ) ORDER BY id"
        ))?;
        let rows = stmt
            .query_map(params![thread, limit], message_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Messages addressed to `role` (or to everyone) in these threads, newest last, at most `limit`.
    pub fn messages_for(&self, threads: &[&str], role: &str, limit: u32) -> Result<Vec<CrewMessage>> {
        if threads.is_empty() {
            return Ok(Vec::new());
        }
        let marks: Vec<String> = (0..threads.len()).map(|i| format!("?{}", i + 3)).collect();
        let sql = format!(
            "SELECT {MESSAGE_COLUMNS} FROM (
                SELECT * FROM crew_message WHERE (to_role = ?1 OR to_role = 'all') AND thread IN ({})
                ORDER BY id DESC LIMIT ?2
             ) ORDER BY id",
            marks.join(", ")
        );
        let conn = self.read();
        let mut stmt = conn.prepare(&sql)?;
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&role, &limit];
        for t in threads {
            values.push(t);
        }
        let rows = stmt
            .query_map(values.as_slice(), message_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Threads with messages, most recently active first: (thread, messages, last at).
    pub fn threads(&self, limit: u32) -> Result<Vec<(String, i64, i64)>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT thread, COUNT(*), MAX(created_at) FROM crew_message GROUP BY thread ORDER BY MAX(id) DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    // ── Autopilots ───────────────────────────────────────────────────────────────────────────────

    pub fn create_autopilot(&self, name: &str, charter: &Value) -> Result<String> {
        if name.trim().is_empty() {
            return Err(StoreError::Invalid("an autopilot needs a name".into()));
        }
        let id = new_id();
        let now = now_ms();
        self.conn().execute(
            "INSERT INTO autopilot (id, name, charter_json, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, 'draft', ?4, ?4)",
            params![id, name.trim(), charter.to_string(), now],
        )?;
        Ok(id)
    }

    pub fn autopilot(&self, id: &str) -> Result<Autopilot> {
        let raw = self
            .read()
            .query_row(
                &format!("SELECT {AUTOPILOT_COLUMNS} FROM autopilot WHERE id = ?1"),
                [id],
                autopilot_row,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("autopilot {id}")))?;
        autopilot_finish(raw)
    }

    /// Autopilots, newest first; `trash` lists deleted ones instead.
    pub fn autopilots(&self, trash: bool) -> Result<Vec<Autopilot>> {
        let conn = self.read();
        let mut stmt = conn.prepare(&format!(
            "SELECT {AUTOPILOT_COLUMNS} FROM autopilot WHERE (deleted_at IS NOT NULL) = ?1 ORDER BY created_at DESC, id DESC"
        ))?;
        let raws = stmt
            .query_map([trash], autopilot_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        drop(conn);
        raws.into_iter().map(autopilot_finish).collect()
    }

    pub fn update_autopilot(&self, id: &str, name: &str, charter: &Value) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE autopilot SET name = ?2, charter_json = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, name.trim(), charter.to_string(), now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("autopilot {id}")));
        }
        Ok(())
    }

    pub fn set_autopilot_status(&self, id: &str, status: RunStatus, stop_reason: Option<&str>) -> Result<()> {
        let now = now_ms();
        let finished = matches!(
            status,
            RunStatus::Completed | RunStatus::Stopped | RunStatus::Failed
        );
        let n = self.conn().execute(
            "UPDATE autopilot SET status = ?2, stop_reason = COALESCE(?3, stop_reason), updated_at = ?4,
                started_at = CASE WHEN ?2 = 'running' THEN COALESCE(started_at, ?4) ELSE started_at END,
                finished_at = CASE WHEN ?5 THEN ?4 ELSE NULL END
             WHERE id = ?1",
            params![id, status.as_str(), stop_reason, now, finished],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("autopilot {id}")));
        }
        Ok(())
    }

    pub fn set_autopilot_task(&self, id: &str, task_id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE autopilot SET task_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, task_id, now_ms()],
        )?;
        Ok(())
    }

    /// Links a mission to the autopilot that started it, and counts it.
    pub fn attach_mission(&self, autopilot_id: &str, mission_id: &str) -> Result<()> {
        self.tx(|tx| {
            let n = tx.execute(
                "UPDATE mission SET autopilot_id = ?2 WHERE id = ?1 AND autopilot_id IS NULL",
                params![mission_id, autopilot_id],
            )?;
            if n == 1 {
                tx.execute(
                    "UPDATE autopilot SET missions = missions + 1, updated_at = ?2 WHERE id = ?1",
                    params![autopilot_id, now_ms()],
                )?;
            }
            Ok(())
        })
    }

    /// The missions an autopilot started, oldest first.
    pub fn autopilot_missions(&self, autopilot_id: &str) -> Result<Vec<String>> {
        let conn = self.read();
        let mut stmt =
            conn.prepare("SELECT id FROM mission WHERE autopilot_id = ?1 ORDER BY created_at, id")?;
        let rows = stmt
            .query_map([autopilot_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(rows)
    }

    /// Moves an autopilot to the trash (its missions stay, unlinked when purged).
    pub fn delete_autopilot(&self, id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE autopilot SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL",
            params![id, now_ms()],
        )?;
        Ok(())
    }

    pub fn restore_autopilot(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("UPDATE autopilot SET deleted_at = NULL WHERE id = ?1", [id])?;
        Ok(())
    }
}
