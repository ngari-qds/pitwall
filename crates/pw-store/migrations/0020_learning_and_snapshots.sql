-- pitwall:foreign-keys-off
-- Schema v20. The runner applies this with foreign-key enforcement off (the marker above): widening
-- `campaign.kind` means rebuilding `campaign`, which other tables reference. Every foreign key is
-- checked before it commits.
--
-- 1. `campaign.kind` takes `ladder`: the Operator Ladder (fields through every operator, the best
--    wrapped again, rung by rung).
-- 2. What happened after a campaign's alpha was simulated, credited back to the bandit arm that made
--    it (submitted +2; production correlation over 0.7 -1, at most 0.5 +0.5; self correlation over
--    0.7 -0.5).
-- 3. Daily snapshots of the Genius figures, to compare dates.

CREATE TABLE campaign_rebuilt (
    id            TEXT PRIMARY KEY,
    mission_id    TEXT REFERENCES mission (id) ON DELETE SET NULL,
    hypothesis_id TEXT REFERENCES hypothesis (id),
    name          TEXT NOT NULL,
    objective     TEXT NOT NULL DEFAULT '',
    kind          TEXT NOT NULL DEFAULT 'regular' CHECK (kind IN ('regular', 'superalpha', 'ladder')),
    status        TEXT NOT NULL
                  CHECK (status IN ('draft', 'running', 'paused', 'completed', 'stopped', 'failed', 'archived')),
    spec_version  INTEGER NOT NULL DEFAULT 1,
    seed          INTEGER NOT NULL,
    task_id       TEXT,
    sims_used     INTEGER NOT NULL DEFAULT 0,
    waves         INTEGER NOT NULL DEFAULT 0,
    stop_reason   TEXT,
    deleted_at    INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    started_at    INTEGER,
    finished_at   INTEGER
) STRICT;
INSERT INTO campaign_rebuilt (id, mission_id, hypothesis_id, name, objective, kind, status, spec_version,
    seed, task_id, sims_used, waves, stop_reason, deleted_at, created_at, updated_at, started_at, finished_at)
SELECT id, mission_id, hypothesis_id, name, objective, kind, status, spec_version,
    seed, task_id, sims_used, waves, stop_reason, deleted_at, created_at, updated_at, started_at, finished_at
FROM campaign;
DROP TABLE campaign;
ALTER TABLE campaign_rebuilt RENAME TO campaign;
CREATE INDEX campaign_by_mission ON campaign (mission_id);

CREATE TABLE arm_credit (
    candidate_id TEXT PRIMARY KEY REFERENCES candidate (id) ON DELETE CASCADE,
    campaign_id  TEXT NOT NULL,
    arm          TEXT NOT NULL,
    -- The outcomes credited so far (submitted, production and self correlation).
    later_json   TEXT NOT NULL,
    reward       REAL NOT NULL,
    credited_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE genius_snapshot (
    day        TEXT PRIMARY KEY,
    stats_json TEXT NOT NULL,
    taken_at   INTEGER NOT NULL
) STRICT;
