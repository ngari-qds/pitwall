-- Agents talking to each other, and research that runs itself within boundaries.

-- The crew's message board: briefs, proposals, critiques, handoffs, decisions and your notes, in
-- threads (a campaign, a mission, an autopilot, or 'global'). Append-only.
CREATE TABLE crew_message (
    id         INTEGER PRIMARY KEY,
    thread     TEXT NOT NULL,
    from_role  TEXT NOT NULL,
    to_role    TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('brief', 'proposal', 'critique', 'question', 'answer', 'handoff',
                                             'decision', 'lesson', 'note', 'stop')),
    body       TEXT NOT NULL,
    data_json  TEXT NOT NULL DEFAULT '{}',
    provider   TEXT,
    model      TEXT,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX crew_message_by_thread ON crew_message (thread, id);
CREATE INDEX crew_message_to ON crew_message (thread, to_role, id);

-- Autonomous research: a charter (goal, boundaries, budgets, stop rules), missions it started, and
-- why it stopped.
CREATE TABLE autopilot (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    charter_json TEXT NOT NULL,
    status       TEXT NOT NULL CHECK (status IN ('draft', 'running', 'paused', 'completed', 'stopped', 'failed')),
    task_id      TEXT,
    stop_reason  TEXT,
    missions     INTEGER NOT NULL DEFAULT 0,
    deleted_at   INTEGER,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    started_at   INTEGER,
    finished_at  INTEGER
) STRICT;

ALTER TABLE mission ADD COLUMN autopilot_id TEXT REFERENCES autopilot (id) ON DELETE SET NULL;
CREATE INDEX mission_by_autopilot ON mission (autopilot_id);
