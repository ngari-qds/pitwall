//! Durable tasks: every long operation (syncs, campaigns, missions, exports) is a row with a state,
//! a checkpoint, a lease and a log, so it can be paused, resumed after a crash, retried, cancelled
//! and deleted.
//!
//! ```text
//! queued ──claim──▶ running ──finish──▶ done
//!   ▲   ▲             │  │ └──fail──▶ failed ──retry──▶ queued
//!   │   └──resume──── paused ◀──pause──┘
//!   │                 │
//!   └──wake── waiting ◀── (sign-in, quota, rate limit, schedule)
//! any state but running ──cancel──▶ cancelled
//! ```
//!
//! A `running` task holds a lease that its runner renews. A process that dies leaves the lease to
//! expire, and [`Store::recover_tasks`] puts the task back in the queue, where it resumes from its
//! checkpoint. Runners must make every step idempotent or journaled (see docs/AUTOMATION.md §4).

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, Store, StoreError, from_json, new_id, now_ms, to_json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Queued,
    Running,
    Paused,
    Waiting,
    Done,
    Failed,
    Cancelled,
}

impl TaskState {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskState::Queued => "queued",
            TaskState::Running => "running",
            TaskState::Paused => "paused",
            TaskState::Waiting => "waiting",
            TaskState::Done => "done",
            TaskState::Failed => "failed",
            TaskState::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "queued" => TaskState::Queued,
            "running" => TaskState::Running,
            "paused" => TaskState::Paused,
            "waiting" => TaskState::Waiting,
            "done" => TaskState::Done,
            "failed" => TaskState::Failed,
            "cancelled" => TaskState::Cancelled,
            other => return Err(StoreError::Invalid(format!("unknown task state {other}"))),
        })
    }

    /// Finished one way or another.
    pub fn is_final(self) -> bool {
        matches!(self, TaskState::Done | TaskState::Failed | TaskState::Cancelled)
    }
}

/// Progress as a runner reports it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done: u64,
    pub total: Option<u64>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub state: TaskState,
    pub params: Value,
    pub checkpoint: Value,
    pub progress: Progress,
    pub priority: i64,
    pub attempts: u32,
    pub lease_owner: Option<String>,
    pub lease_until: Option<i64>,
    pub wait_reason: Option<String>,
    pub not_before: i64,
    pub last_error: Option<String>,
    pub parent_id: Option<String>,
    /// What the task works on, for example a campaign or mission id.
    pub subject_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskLogEntry {
    pub id: i64,
    pub at: i64,
    pub level: String,
    pub message: String,
}

/// What to create.
#[derive(Debug, Clone, Default)]
pub struct NewTask {
    pub kind: String,
    pub title: String,
    pub params: Value,
    pub priority: i64,
    pub parent_id: Option<String>,
    pub subject_id: Option<String>,
    pub not_before: i64,
}

#[derive(Debug, Clone, Default)]
pub struct TaskFilter {
    pub kind: Option<String>,
    pub states: Vec<TaskState>,
    pub subject_id: Option<String>,
    pub limit: Option<u32>,
}

const COLUMNS: &str = "id, kind, title, state, params_json, checkpoint_json, progress_json, priority, attempts,
    lease_owner, lease_until, wait_reason, not_before, last_error, parent_id, subject_id, created_at, updated_at,
    started_at, finished_at";

const ACTIVE_CAMPAIGN_TASK: &str = "(task.kind <> 'campaign' OR task.subject_id IS NULL OR EXISTS (
    SELECT 1 FROM campaign c LEFT JOIN mission m ON m.id = c.mission_id
    WHERE c.id = task.subject_id AND c.status <> 'stopped' AND c.deleted_at IS NULL
      AND (m.id IS NULL OR (m.status <> 'stopped' AND m.deleted_at IS NULL))))";

type RawTask = (Task, String, String, String, String);

fn row(r: &Row<'_>) -> rusqlite::Result<RawTask> {
    Ok((
        Task {
            id: r.get(0)?,
            kind: r.get(1)?,
            title: r.get(2)?,
            state: TaskState::Queued,
            params: Value::Null,
            checkpoint: Value::Null,
            progress: Progress::default(),
            priority: r.get(7)?,
            attempts: r.get(8)?,
            lease_owner: r.get(9)?,
            lease_until: r.get(10)?,
            wait_reason: r.get(11)?,
            not_before: r.get(12)?,
            last_error: r.get(13)?,
            parent_id: r.get(14)?,
            subject_id: r.get(15)?,
            created_at: r.get(16)?,
            updated_at: r.get(17)?,
            started_at: r.get(18)?,
            finished_at: r.get(19)?,
        },
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
    ))
}

fn finish((mut t, state, params, checkpoint, progress): RawTask) -> Result<Task> {
    t.state = TaskState::parse(&state)?;
    t.params = from_json(&params)?;
    t.checkpoint = from_json(&checkpoint)?;
    t.progress = from_json(&progress).unwrap_or_default();
    Ok(t)
}

impl Store {
    // ── Create and read ──────────────────────────────────────────────────────────────────────────

    pub fn create_task(&self, t: &NewTask) -> Result<String> {
        if t.kind.trim().is_empty() || t.title.trim().is_empty() {
            return Err(StoreError::Invalid("a task needs a kind and a title".into()));
        }
        let id = new_id();
        let now = now_ms();
        let params = if t.params.is_null() {
            Value::Object(Default::default())
        } else {
            t.params.clone()
        };
        self.conn().execute(
            "INSERT INTO task (id, kind, title, state, params_json, priority, parent_id, subject_id, not_before,
                created_at, updated_at)
             VALUES (?1, ?2, ?3, 'queued', ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
            params![
                id,
                t.kind,
                t.title,
                to_json(&params)?,
                t.priority,
                t.parent_id,
                t.subject_id,
                t.not_before,
                now
            ],
        )?;
        self.log_task(&id, "info", "created")?;
        Ok(id)
    }

    pub fn task(&self, id: &str) -> Result<Task> {
        let raw = self
            .read()
            .query_row(&format!("SELECT {COLUMNS} FROM task WHERE id = ?1"), [id], row)
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("task {id}")))?;
        finish(raw)
    }

    pub fn tasks(&self, filter: &TaskFilter) -> Result<Vec<Task>> {
        let mut sql = format!("SELECT {COLUMNS} FROM task WHERE 1 = 1");
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        if let Some(k) = &filter.kind {
            args.push(Box::new(k.clone()));
            sql.push_str(&format!(" AND kind = ?{}", args.len()));
        }
        if let Some(s) = &filter.subject_id {
            args.push(Box::new(s.clone()));
            sql.push_str(&format!(" AND subject_id = ?{}", args.len()));
        }
        if !filter.states.is_empty() {
            let list: Vec<String> = filter
                .states
                .iter()
                .map(|s| format!("'{}'", s.as_str()))
                .collect();
            sql.push_str(&format!(" AND state IN ({})", list.join(", ")));
        }
        sql.push_str(" ORDER BY created_at DESC, id DESC");
        if let Some(l) = filter.limit {
            sql.push_str(&format!(" LIMIT {l}"));
        }
        let conn = self.read();
        let mut stmt = conn.prepare(&sql)?;
        let raws = stmt
            .query_map(rusqlite::params_from_iter(args.iter().map(|b| b.as_ref())), row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        drop(conn);
        raws.into_iter().map(finish).collect()
    }

    pub fn task_log(&self, id: &str, limit: u32) -> Result<Vec<TaskLogEntry>> {
        let conn = self.read();
        let mut stmt = conn.prepare(
            "SELECT id, at, level, message FROM task_log WHERE task_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let mut rows = stmt
            .query_map(params![id, limit], |r| {
                Ok(TaskLogEntry {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    level: r.get(2)?,
                    message: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.reverse();
        Ok(rows)
    }

    pub fn log_task(&self, id: &str, level: &str, message: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO task_log (task_id, at, level, message) VALUES (?1, ?2, ?3, ?4)",
            params![id, now_ms(), level, message],
        )?;
        Ok(())
    }

    // ── Running ──────────────────────────────────────────────────────────────────────────────────

    /// Takes a queued task (of one of `kinds`, or any) that is due, and leases it to `owner`.
    pub fn claim_task(&self, owner: &str, kinds: &[&str], lease_ms: i64) -> Result<Option<Task>> {
        let now = now_ms();
        let kind_clause = if kinds.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = kinds
                .iter()
                .map(|k| format!("'{}'", k.replace('\'', "''")))
                .collect();
            format!(" AND kind IN ({})", list.join(", "))
        };
        self.tx(|tx| {
            let raw = tx
                .query_row(
                    &format!(
                        "SELECT {COLUMNS} FROM task WHERE state = 'queued' AND not_before <= ?1{kind_clause}
                         AND {ACTIVE_CAMPAIGN_TASK}
                         ORDER BY priority DESC, created_at, id LIMIT 1"
                    ),
                    [now],
                    row,
                )
                .optional()?;
            let Some(raw) = raw else { return Ok(None) };
            let mut task = finish(raw)?;
            tx.execute(
                "UPDATE task SET state = 'running', lease_owner = ?2, lease_until = ?3, attempts = attempts + 1,
                    wait_reason = NULL, started_at = COALESCE(started_at, ?4), updated_at = ?4
                 WHERE id = ?1",
                params![task.id, owner, now + lease_ms, now],
            )?;
            task.state = TaskState::Running;
            task.lease_owner = Some(owner.to_string());
            task.lease_until = Some(now + lease_ms);
            task.attempts += 1;
            Ok(Some(task))
        })
    }

    /// Takes one specific queued task (for example the campaign you just started), if it is due.
    pub fn claim_task_id(&self, id: &str, owner: &str, lease_ms: i64) -> Result<Option<Task>> {
        let now = now_ms();
        let n = self.conn().execute(
            &format!("UPDATE task SET state = 'running', lease_owner = ?2, lease_until = ?3, attempts = attempts + 1,
                wait_reason = NULL, started_at = COALESCE(started_at, ?4), updated_at = ?4
             WHERE id = ?1 AND state = 'queued' AND not_before <= ?4 AND {ACTIVE_CAMPAIGN_TASK}"),
            params![id, owner, now + lease_ms, now],
        )?;
        if n == 0 {
            return Ok(None);
        }
        self.task(id).map(Some)
    }

    /// Extends the lease and records progress and the checkpoint in one write. Fails when the task
    /// is no longer this owner's to run (paused, cancelled or taken over), which tells the runner to
    /// stop at once.
    pub fn heartbeat_task(
        &self,
        id: &str,
        owner: &str,
        lease_ms: i64,
        progress: Option<&Progress>,
        checkpoint: Option<&Value>,
    ) -> Result<()> {
        let now = now_ms();
        let progress = progress.map(to_json).transpose()?;
        let checkpoint = checkpoint.map(to_json).transpose()?;
        let n = self.conn().execute(
            &format!("UPDATE task SET lease_until = ?3, progress_json = COALESCE(?4, progress_json),
                checkpoint_json = COALESCE(?5, checkpoint_json), updated_at = ?6
             WHERE id = ?1 AND state = 'running' AND lease_owner = ?2 AND {ACTIVE_CAMPAIGN_TASK}"),
            params![id, owner, now + lease_ms, progress, checkpoint, now],
        )?;
        if n == 0 {
            return Err(StoreError::Refused(format!(
                "task {id} is no longer running here"
            )));
        }
        Ok(())
    }

    /// The runner finished its work.
    pub fn finish_task(&self, id: &str, owner: &str, message: &str) -> Result<()> {
        self.end_task(id, owner, "done", None)?;
        self.log_task(id, "info", message)
    }

    /// The runner failed; `retry_at` re-queues it (a transient error), `None` fails it for good.
    pub fn fail_task(&self, id: &str, owner: &str, error: &str, retry_at: Option<i64>) -> Result<()> {
        let now = now_ms();
        let n = match retry_at {
            Some(at) => self.conn().execute(
                "UPDATE task SET state = 'queued', lease_owner = NULL, lease_until = NULL, last_error = ?3,
                    not_before = ?4, updated_at = ?5
                 WHERE id = ?1 AND state = 'running' AND lease_owner = ?2",
                params![id, owner, error, at, now],
            )?,
            None => self.conn().execute(
                "UPDATE task SET state = 'failed', lease_owner = NULL, lease_until = NULL, last_error = ?3,
                    finished_at = ?4, updated_at = ?4
                 WHERE id = ?1 AND state = 'running' AND lease_owner = ?2",
                params![id, owner, error, now],
            )?,
        };
        if n == 0 {
            return Err(StoreError::Refused(format!(
                "task {id} is no longer running here"
            )));
        }
        self.log_task(id, "error", error)
    }

    /// The runner cannot continue until something outside it changes: sign-in, quota, a rate
    /// limit or a schedule window. `until` is when to look again.
    pub fn wait_task(&self, id: &str, owner: &str, reason: &str, until: i64) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE task SET state = 'waiting', wait_reason = ?3, not_before = ?4, lease_owner = NULL,
                lease_until = NULL, updated_at = ?5
             WHERE id = ?1 AND state = 'running' AND lease_owner = ?2",
            params![id, owner, reason, until, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::Refused(format!(
                "task {id} is no longer running here"
            )));
        }
        self.log_task(id, "info", &format!("waiting: {reason}"))
    }

    /// Puts due waiting tasks back in the queue, and those waiting for `reason` (for example
    /// `signIn` after a sign-in) whatever their time. Returns how many woke.
    pub fn wake_tasks(&self, reason: Option<&str>) -> Result<usize> {
        let now = now_ms();
        Ok(self.conn().execute(
            "UPDATE task SET state = 'queued', not_before = MIN(not_before, ?1), wait_reason = NULL, updated_at = ?1
             WHERE state = 'waiting' AND (not_before <= ?1 OR wait_reason = ?2)",
            params![now, reason],
        )?)
    }

    /// Puts due waiting tasks of these kinds back in the queue, leaving those held for sign-in.
    /// Returns how many woke.
    pub fn wake_due(&self, kinds: &[&str]) -> Result<usize> {
        if kinds.is_empty() {
            return Ok(0);
        }
        let now = now_ms();
        let marks = vec!["?"; kinds.len()].join(", ");
        let sql = format!(
            "UPDATE task SET state = 'queued', wait_reason = NULL, updated_at = ?1
             WHERE state = 'waiting' AND not_before <= ?1 AND wait_reason IS NOT 'signIn' AND kind IN ({marks})"
        );
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![&now];
        args.extend(kinds.iter().map(|k| k as &dyn rusqlite::ToSql));
        Ok(self.conn().execute(&sql, args.as_slice())?)
    }

    /// The session ended: every queued and running task waits for sign-in (a running one's runner
    /// stops at its next heartbeat; its checkpoint is kept). [`Self::wake_tasks`] with `signIn`
    /// queues them again. Returns how many were held.
    pub fn hold_tasks_for_sign_in(&self) -> Result<usize> {
        let now = now_ms();
        let ids: Vec<String> = {
            let conn = self.conn();
            let mut stmt = conn.prepare("SELECT id FROM task WHERE state IN ('queued', 'running')")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        for id in &ids {
            self.conn().execute(
                "UPDATE task SET state = 'waiting', wait_reason = 'signIn', lease_owner = NULL,
                    lease_until = NULL, updated_at = ?2
                 WHERE id = ?1 AND state IN ('queued', 'running')",
                params![id, now],
            )?;
            self.log_task(id, "info", "waiting: the BRAIN session ended")?;
        }
        Ok(ids.len())
    }

    /// When the next waiting or deferred task is due (`None` when none is timed).
    pub fn next_task_wakeup(&self) -> Result<Option<i64>> {
        Ok(self.read().query_row(
            "SELECT MIN(not_before) FROM task WHERE state IN ('waiting', 'queued') AND not_before < ?1",
            [i64::MAX],
            |r| r.get(0),
        )?)
    }

    /// Run at start-up: running tasks whose lease expired were interrupted; they go back to the
    /// queue and resume from their checkpoint. Returns their ids.
    pub fn recover_tasks(&self) -> Result<Vec<String>> {
        let now = now_ms();
        let ids: Vec<String> = {
            let conn = self.conn();
            let mut stmt = conn
                .prepare("SELECT id FROM task WHERE state = 'running' AND COALESCE(lease_until, 0) < ?1")?;
            stmt.query_map([now], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut recovered = Vec::new();
        for id in ids {
            let changed = self.conn().execute(
                &format!("UPDATE task SET state = 'queued', lease_owner = NULL, lease_until = NULL, updated_at = ?2
                 WHERE id = ?1 AND state = 'running' AND COALESCE(lease_until, 0) < ?2
                   AND {ACTIVE_CAMPAIGN_TASK}"),
                params![id, now],
            )?;
            if changed > 0 {
                self.log_task(&id, "warn", "interrupted; resuming from the last checkpoint")?;
                recovered.push(id);
            }
        }
        Ok(recovered)
    }

    // ── Control (the user's CRUD) ────────────────────────────────────────────────────────────────

    /// Pauses a queued, waiting or running task. A running task's runner notices at its next
    /// heartbeat and stops after its current step.
    pub fn pause_task(&self, id: &str) -> Result<()> {
        self.control(id, "paused", &["queued", "waiting", "running"], "paused")
    }

    pub fn resume_task(&self, id: &str) -> Result<()> {
        self.control(id, "queued", &["paused"], "resumed")
    }

    /// Requeues failed tasks and budget-capped PnL work while retaining their checkpoints.
    pub fn retry_task(&self, id: &str) -> Result<()> {
        let n = self.conn().execute(
            &format!("UPDATE task SET state = 'queued', attempts = 0, not_before = 0,
                    finished_at = NULL, lease_owner = NULL, lease_until = NULL, updated_at = ?2
             WHERE id = ?1 AND (state IN ('failed', 'cancelled') OR
                    (state = 'done' AND kind IN ('sync.pnl', 'sync.alphas')
                     AND json_array_length(checkpoint_json, '$.pnlPending') > 0))
               AND {ACTIVE_CAMPAIGN_TASK}"),
            params![id, now_ms()],
        )?;
        if n == 0 {
            let state = self.task(id)?.state;
            return Err(StoreError::Refused(format!("task {id} is {}; it cannot be retried", state.as_str())));
        }
        self.log_task(id, "info", "retried")
    }

    pub fn cancel_task(&self, id: &str) -> Result<()> {
        self.control(
            id,
            "cancelled",
            &["queued", "waiting", "paused", "running"],
            "cancelled",
        )
    }

    pub fn set_task_priority(&self, id: &str, priority: i64) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE task SET priority = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, priority, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(format!("task {id}")));
        }
        Ok(())
    }

    /// Edits a task's parameters. Only while it is not running.
    pub fn update_task_params(&self, id: &str, params: &Value) -> Result<()> {
        let n = self.conn().execute(
            "UPDATE task SET params_json = ?2, updated_at = ?3 WHERE id = ?1 AND state <> 'running'",
            params![id, to_json(params)?, now_ms()],
        )?;
        if n == 0 {
            return Err(StoreError::Refused(format!(
                "task {id} is running (or missing); pause it before editing"
            )));
        }
        self.log_task(id, "info", "parameters edited")
    }

    /// Deletes a task and its log (and its sub-tasks). A task that is running here and now cannot
    /// be deleted; pause it first. What it already did stays done.
    /// Deletes a task in one go: one still running is cancelled first (its runner stops at its
    /// next heartbeat, which finds the task gone).
    pub fn delete_task(&self, id: &str) -> Result<()> {
        let task = self.task(id)?;
        if matches!(
            task.state,
            TaskState::Running | TaskState::Queued | TaskState::Waiting | TaskState::Paused
        ) {
            let _ = self.cancel_task(id);
        }
        self.conn().execute("DELETE FROM task WHERE id = ?1", [id])?;
        Ok(())
    }

    fn end_task(&self, id: &str, owner: &str, state: &str, error: Option<&str>) -> Result<()> {
        let now = now_ms();
        let n = self.conn().execute(
            "UPDATE task SET state = ?3, lease_owner = NULL, lease_until = NULL, last_error = COALESCE(?4, last_error),
                finished_at = ?5, updated_at = ?5
             WHERE id = ?1 AND state = 'running' AND lease_owner = ?2",
            params![id, owner, state, error, now],
        )?;
        if n == 0 {
            return Err(StoreError::Refused(format!(
                "task {id} is no longer running here"
            )));
        }
        Ok(())
    }

    fn control(&self, id: &str, to: &str, from: &[&str], verb: &str) -> Result<()> {
        let now = now_ms();
        let list: Vec<String> = from.iter().map(|s| format!("'{s}'")).collect();
        let finished = if matches!(to, "cancelled") {
            ", finished_at = ?3"
        } else {
            ""
        };
        let n = self.conn().execute(
            &format!(
                "UPDATE task SET state = ?2, lease_owner = NULL, lease_until = NULL, updated_at = ?3{finished}
                 WHERE id = ?1 AND state IN ({}) AND (?2 <> 'queued' OR {ACTIVE_CAMPAIGN_TASK})",
                list.join(", ")
            ),
            params![id, to, now],
        )?;
        if n == 0 {
            let state = self.task(id)?.state;
            return Err(StoreError::Refused(format!(
                "task {id} is {}; it cannot be {verb}",
                state.as_str()
            )));
        }
        self.log_task(id, "info", verb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open_in_memory().unwrap()
    }

    fn new(kind: &str) -> NewTask {
        NewTask {
            kind: kind.into(),
            title: format!("{kind} task"),
            ..NewTask::default()
        }
    }

    #[test]
    fn a_task_runs_pauses_resumes_and_finishes() {
        let s = store();
        let id = s.create_task(&new("pnl_sync")).unwrap();
        let t = s.claim_task("me", &["pnl_sync"], 60_000).unwrap().unwrap();
        assert_eq!(
            (t.id.as_str(), t.state, t.attempts),
            (id.as_str(), TaskState::Running, 1)
        );
        assert!(
            s.claim_task("me", &[], 60_000).unwrap().is_none(),
            "one runner at a time"
        );

        let p = Progress {
            done: 3,
            total: Some(10),
            message: "3 of 10".into(),
        };
        s.heartbeat_task(
            &id,
            "me",
            60_000,
            Some(&p),
            Some(&serde_json::json!({"cursor": 3})),
        )
        .unwrap();
        s.pause_task(&id).unwrap();
        // The runner learns at its next heartbeat that it must stop.
        assert!(matches!(
            s.heartbeat_task(&id, "me", 60_000, None, None),
            Err(StoreError::Refused(_))
        ));
        s.resume_task(&id).unwrap();
        let t = s.claim_task("me", &[], 60_000).unwrap().unwrap();
        assert_eq!(t.checkpoint["cursor"], 3, "resumes from its checkpoint");
        assert_eq!(t.progress, p);
        s.finish_task(&id, "me", "all done").unwrap();
        assert_eq!(s.task(&id).unwrap().state, TaskState::Done);
        assert!(
            s.task_log(&id, 50)
                .unwrap()
                .iter()
                .any(|e| e.message == "all done")
        );
    }

    #[test]
    fn a_session_ending_holds_every_task_until_sign_in() {
        let s = store();
        let running = s.create_task(&new("sync")).unwrap();
        let queued = s.create_task(&new("sync")).unwrap();
        let paused = s.create_task(&new("sync")).unwrap();
        s.pause_task(&paused).unwrap();
        s.claim_task_id(&running, "me", 60_000).unwrap().unwrap();
        assert_eq!(s.hold_tasks_for_sign_in().unwrap(), 2);
        assert!(
            s.heartbeat_task(&running, "me", 60_000, None, None).is_err(),
            "the runner stops"
        );
        assert!(s.claim_task("me", &[], 60_000).unwrap().is_none(), "nothing runs");
        assert_eq!(
            s.task(&paused).unwrap().state,
            TaskState::Paused,
            "your pause stays"
        );
        assert_eq!(
            s.wake_due(&["campaign", "sync"]).unwrap(),
            0,
            "held for sign-in, whatever their kind"
        );
        assert_eq!(s.wake_tasks(Some("signIn")).unwrap(), 2);
        assert_eq!(s.task(&queued).unwrap().state, TaskState::Queued);
    }

    #[test]
    fn a_kinds_due_tasks_wake_and_no_others() {
        let s = store();
        let mine = s.create_task(&new("agent.analyst")).unwrap();
        let other = s.create_task(&new("campaign")).unwrap();
        for _ in 0..2 {
            let t = s.claim_task("me", &[], 60_000).unwrap().unwrap();
            s.wait_task(&t.id, "me", "simulations", 0).unwrap();
        }
        assert_eq!(s.wake_due(&[]).unwrap(), 0);
        assert_eq!(s.wake_due(&["agent.analyst"]).unwrap(), 1);
        assert_eq!(s.task(&mine).unwrap().state, TaskState::Queued);
        assert_eq!(
            s.task(&other).unwrap().state,
            TaskState::Waiting,
            "another kind's wait is not ours to end"
        );
    }

    #[test]
    fn an_interrupted_task_is_recovered_and_failures_can_be_retried() {
        let s = store();
        let id = s.create_task(&new("campaign")).unwrap();
        s.claim_task("dead-process", &[], -1).unwrap().unwrap(); // lease already expired
        assert_eq!(s.recover_tasks().unwrap(), vec![id.clone()]);
        assert_eq!(s.task(&id).unwrap().state, TaskState::Queued);

        s.claim_task("me", &[], 60_000).unwrap().unwrap();
        s.fail_task(&id, "me", "BRAIN said no", None).unwrap();
        assert_eq!(s.task(&id).unwrap().state, TaskState::Failed);
        s.retry_task(&id).unwrap();
        assert_eq!(s.task(&id).unwrap().state, TaskState::Queued);
    }

    #[test]
    fn waiting_tasks_wake_on_their_reason_and_crud_rules_hold() {
        let s = store();
        let id = s.create_task(&new("campaign")).unwrap();
        s.claim_task("me", &[], 60_000).unwrap().unwrap();
        s.wait_task(&id, "me", "signIn", i64::MAX).unwrap();
        assert_eq!(s.wake_tasks(Some("quota")).unwrap(), 0);
        assert_eq!(s.wake_tasks(Some("signIn")).unwrap(), 1);

        let t = s.claim_task("me", &[], 60_000).unwrap().unwrap();
        assert!(matches!(
            s.update_task_params(&t.id, &serde_json::json!({})),
            Err(StoreError::Refused(_))
        ));
        s.pause_task(&t.id).unwrap();
        s.update_task_params(&t.id, &serde_json::json!({"limit": 5}))
            .unwrap();
        assert_eq!(s.task(&t.id).unwrap().params["limit"], 5);
        s.delete_task(&t.id).unwrap();
        assert!(matches!(s.task(&t.id), Err(StoreError::NotFound(_))));
        assert!(s.task_log(&t.id, 10).unwrap().is_empty(), "its log went with it");
        assert!(matches!(s.resume_task("nope"), Err(StoreError::NotFound(_))));

        // A running task goes in one click too: its runner's next heartbeat finds it gone.
        s.create_task(&new("campaign")).unwrap();
        let running = s.claim_task("me", &[], 60_000).unwrap().unwrap();
        s.delete_task(&running.id).unwrap();
        assert!(matches!(s.task(&running.id), Err(StoreError::NotFound(_))));
        assert!(matches!(
            s.heartbeat_task(&running.id, "me", 60_000, None, None),
            Err(StoreError::Refused(_))
        ));
    }
}
