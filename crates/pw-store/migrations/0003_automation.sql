-- pitwall:foreign-keys-off
-- Long Run: automated research (docs/AUTOMATION.md, ADR-0014, ADR-0016).
--
-- The runner applies this migration with foreign-key enforcement off (the marker above), because
-- widening `trial.origin` means rebuilding `trial`, which other tables reference. It checks every
-- foreign key before committing.

-- ── trial: add the `auto` origin ─────────────────────────────────────────────────────────────────

CREATE TABLE trial_rebuilt (
    id              TEXT PRIMARY KEY,
    hypothesis_id   TEXT REFERENCES hypothesis (id),
    expression_id   TEXT NOT NULL REFERENCES expression (id),
    settings_json   TEXT NOT NULL,
    request_hash    TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('selection', 'diagnostic', 'probe', 'advisor', 'confirm')),
    origin          TEXT NOT NULL CHECK (origin IN ('human', 'ai', 'advisor', 'import', 'auto')),
    parent_trial_id TEXT REFERENCES trial (id),
    negation_of     TEXT REFERENCES trial (id),
    state           TEXT NOT NULL DEFAULT 'planned'
                    CHECK (state IN ('planned', 'queued', 'running', 'done', 'failed', 'cancelled')),
    simulation_id   TEXT,
    alpha_id        TEXT,
    error_json      TEXT,
    post_unseal     INTEGER NOT NULL DEFAULT 0 CHECK (post_unseal IN (0, 1)),
    capsule_json    TEXT NOT NULL DEFAULT '{}',
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;

INSERT INTO trial_rebuilt
SELECT id, hypothesis_id, expression_id, settings_json, request_hash, kind, origin, parent_trial_id,
       negation_of, state, simulation_id, alpha_id, error_json, post_unseal, capsule_json, created_at,
       updated_at
FROM trial;

DROP TABLE trial;
ALTER TABLE trial_rebuilt RENAME TO trial;

CREATE INDEX trial_by_hypothesis ON trial (hypothesis_id);
CREATE INDEX trial_by_expression ON trial (expression_id);
CREATE INDEX trial_by_alpha ON trial (alpha_id);
CREATE INDEX trial_by_request ON trial (request_hash);

CREATE TRIGGER trial_marks_post_unseal AFTER INSERT ON trial
WHEN new.hypothesis_id IS NOT NULL
BEGIN
    UPDATE trial SET post_unseal = 1
    WHERE id = new.id
      AND EXISTS (SELECT 1 FROM hypothesis h WHERE h.id = new.hypothesis_id AND h.unsealed_at IS NOT NULL);
END;

CREATE TRIGGER trial_kept BEFORE DELETE ON trial
BEGIN
    SELECT RAISE(ABORT, 'trials are the multiple-testing record and cannot be deleted');
END;

CREATE TRIGGER trial_identity_frozen BEFORE UPDATE ON trial
WHEN new.hypothesis_id IS NOT old.hypothesis_id
  OR new.expression_id IS NOT old.expression_id
  OR new.settings_json IS NOT old.settings_json
  OR new.request_hash IS NOT old.request_hash
  OR new.kind IS NOT old.kind
  OR new.origin IS NOT old.origin
  OR new.created_at IS NOT old.created_at
BEGIN
    SELECT RAISE(ABORT, 'what a trial tested cannot be changed after the fact');
END;

CREATE TRIGGER trial_post_unseal_sticks BEFORE UPDATE OF post_unseal ON trial
WHEN old.post_unseal = 1 AND new.post_unseal = 0
BEGIN
    SELECT RAISE(ABORT, 'a post-unseal trial stays marked');
END;

-- ── Tasks: every long operation, resumable ──────────────────────────────────────────────────────

CREATE TABLE task (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    title           TEXT NOT NULL,
    state           TEXT NOT NULL
                    CHECK (state IN ('queued', 'running', 'paused', 'waiting', 'done', 'failed', 'cancelled')),
    params_json     TEXT NOT NULL DEFAULT '{}',
    checkpoint_json TEXT NOT NULL DEFAULT '{}',
    progress_json   TEXT NOT NULL DEFAULT '{}',
    priority        INTEGER NOT NULL DEFAULT 0,
    attempts        INTEGER NOT NULL DEFAULT 0,
    -- A running task holds a lease; one whose lease expired was interrupted and is resumed.
    lease_owner     TEXT,
    lease_until     INTEGER,
    -- Why a `waiting` task waits: signIn, quota, rateLimit, schedule, dependency.
    wait_reason     TEXT,
    not_before      INTEGER NOT NULL DEFAULT 0,
    last_error      TEXT,
    parent_id       TEXT REFERENCES task (id) ON DELETE CASCADE,
    subject_id      TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    started_at      INTEGER,
    finished_at     INTEGER
) STRICT;
CREATE INDEX task_by_state ON task (state, priority DESC, created_at);
CREATE INDEX task_by_subject ON task (subject_id);

CREATE TABLE task_log (
    id      INTEGER PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES task (id) ON DELETE CASCADE,
    at      INTEGER NOT NULL,
    level   TEXT NOT NULL CHECK (level IN ('info', 'warn', 'error')),
    message TEXT NOT NULL
) STRICT;
CREATE INDEX task_log_by_task ON task_log (task_id, id);

-- ── Missions and campaigns ──────────────────────────────────────────────────────────────────────

-- What you asked for (or "recommend"), the plan made from it, and its campaigns.
CREATE TABLE mission (
    id          TEXT PRIMARY KEY,
    intent      TEXT NOT NULL,
    mode        TEXT NOT NULL CHECK (mode IN ('asked', 'recommended')),
    plan_json   TEXT NOT NULL,
    planner     TEXT NOT NULL,
    status      TEXT NOT NULL
                CHECK (status IN ('draft', 'running', 'paused', 'completed', 'stopped', 'failed', 'archived')),
    task_id     TEXT,
    deleted_at  INTEGER,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    started_at  INTEGER,
    finished_at INTEGER
) STRICT;

CREATE TABLE campaign (
    id            TEXT PRIMARY KEY,
    mission_id    TEXT REFERENCES mission (id) ON DELETE SET NULL,
    hypothesis_id TEXT REFERENCES hypothesis (id),
    name          TEXT NOT NULL,
    objective     TEXT NOT NULL DEFAULT '',
    kind          TEXT NOT NULL DEFAULT 'regular' CHECK (kind IN ('regular', 'superalpha')),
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
CREATE INDEX campaign_by_mission ON campaign (mission_id);

-- The pre-registration. A version never changes; a changed search space is a new version.
CREATE TABLE campaign_spec (
    campaign_id TEXT NOT NULL REFERENCES campaign (id) ON DELETE CASCADE,
    version     INTEGER NOT NULL,
    spec_json   TEXT NOT NULL,
    spec_hash   TEXT NOT NULL,
    reason      TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (campaign_id, version)
) STRICT;
CREATE TRIGGER campaign_spec_frozen BEFORE UPDATE ON campaign_spec
BEGIN
    SELECT RAISE(ABORT, 'a campaign spec version is frozen; create a new version instead');
END;

CREATE TABLE candidate (
    id                TEXT PRIMARY KEY,
    campaign_id       TEXT NOT NULL REFERENCES campaign (id) ON DELETE CASCADE,
    spec_version      INTEGER NOT NULL,
    wave              INTEGER NOT NULL,
    arm               TEXT NOT NULL,
    archetype_id      TEXT,
    archetype_version INTEGER,
    expression        TEXT NOT NULL,
    canonical_hash    TEXT,
    family_hash       TEXT,
    structure         TEXT CHECK (structure IN ('singleField', 'singleDataset', 'crossDataset', 'wide')),
    fields_json       TEXT NOT NULL DEFAULT '[]',
    settings_json     TEXT NOT NULL,
    request_hash      TEXT NOT NULL,
    rationale         TEXT NOT NULL DEFAULT '',
    origin            TEXT NOT NULL CHECK (origin IN ('generator', 'ai', 'refinement', 'human')),
    parent_id         TEXT REFERENCES candidate (id) ON DELETE SET NULL,
    stage             TEXT NOT NULL CHECK (stage IN ('proposed', 'queued', 'simulating', 'simulated', 'screened',
                          'local', 'robust', 'shortlisted', 'described', 'submitted', 'rejected', 'parked')),
    reject_gate       TEXT,
    trial_id          TEXT,
    alpha_id          TEXT,
    metrics_json      TEXT NOT NULL DEFAULT '{}',
    score             REAL,
    description       TEXT,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    UNIQUE (campaign_id, request_hash)
) STRICT;
CREATE INDEX candidate_by_stage ON candidate (campaign_id, stage);
CREATE INDEX candidate_by_alpha ON candidate (alpha_id);

-- The funnel trail: what each gate measured and decided. Append-only.
CREATE TABLE gate_record (
    id           INTEGER PRIMARY KEY,
    candidate_id TEXT NOT NULL REFERENCES candidate (id) ON DELETE CASCADE,
    gate         TEXT NOT NULL,
    class        TEXT NOT NULL CHECK (class IN ('free', 'local', 'budgeted', 'rationed', 'human')),
    value        REAL,
    threshold    REAL,
    passed       INTEGER NOT NULL CHECK (passed IN (0, 1)),
    detail       TEXT NOT NULL DEFAULT '',
    at           INTEGER NOT NULL
) STRICT;
CREATE INDEX gate_record_by_candidate ON gate_record (candidate_id, id);
CREATE TRIGGER gate_record_append_only BEFORE UPDATE ON gate_record
BEGIN
    SELECT RAISE(ABORT, 'the funnel trail is append-only');
END;

-- The lab notebook. System entries never change; your notes (editable = 1) can.
CREATE TABLE journal (
    id          INTEGER PRIMARY KEY,
    campaign_id TEXT REFERENCES campaign (id) ON DELETE CASCADE,
    mission_id  TEXT REFERENCES mission (id) ON DELETE CASCADE,
    at          INTEGER NOT NULL,
    kind        TEXT NOT NULL,
    actor       TEXT NOT NULL,
    message     TEXT NOT NULL,
    data_json   TEXT NOT NULL DEFAULT '{}',
    editable    INTEGER NOT NULL DEFAULT 0 CHECK (editable IN (0, 1))
) STRICT;
CREATE INDEX journal_by_campaign ON journal (campaign_id, id);
CREATE INDEX journal_by_mission ON journal (mission_id, id);
CREATE TRIGGER journal_system_frozen BEFORE UPDATE ON journal
WHEN old.editable = 0
BEGIN
    SELECT RAISE(ABORT, 'system journal entries cannot be edited');
END;

-- Bandit posteriors per campaign arm (archetype × data category).
CREATE TABLE bandit_arm (
    campaign_id TEXT NOT NULL REFERENCES campaign (id) ON DELETE CASCADE,
    arm         TEXT NOT NULL,
    alpha       REAL NOT NULL DEFAULT 1,
    beta        REAL NOT NULL DEFAULT 1,
    pulls       INTEGER NOT NULL DEFAULT 0,
    rewards     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (campaign_id, arm)
) STRICT;

-- Which campaign an automated trial came from. No foreign key to `campaign`: the label outlives a
-- purged campaign, because trials are never deleted.
CREATE TABLE trial_campaign (
    trial_id      TEXT PRIMARY KEY REFERENCES trial (id),
    campaign_id   TEXT NOT NULL,
    campaign_name TEXT NOT NULL,
    candidate_id  TEXT
) STRICT;

-- ── Knowledge ───────────────────────────────────────────────────────────────────────────────────

-- Idea templates with an economic rationale. Edits create a new version.
CREATE TABLE archetype (
    id              TEXT NOT NULL,
    version         INTEGER NOT NULL,
    name            TEXT NOT NULL,
    template        TEXT NOT NULL,
    slots_json      TEXT NOT NULL,
    rationale       TEXT NOT NULL,
    expected_sign   INTEGER CHECK (expected_sign IN (-1, 1)),
    horizon         TEXT CHECK (horizon IN ('fast', 'medium', 'slow')),
    structure       TEXT NOT NULL CHECK (structure IN ('singleField', 'singleDataset', 'crossDataset')),
    categories_json TEXT NOT NULL DEFAULT '[]',
    builtin         INTEGER NOT NULL DEFAULT 0 CHECK (builtin IN (0, 1)),
    enabled         INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    deleted_at      INTEGER,
    created_at      INTEGER NOT NULL,
    PRIMARY KEY (id, version)
) STRICT;

CREATE TABLE lesson (
    id            TEXT PRIMARY KEY,
    statement     TEXT NOT NULL,
    evidence_json TEXT NOT NULL DEFAULT '[]',
    scope_json    TEXT NOT NULL DEFAULT '{}',
    status        TEXT NOT NULL CHECK (status IN ('proposed', 'verified', 'retired')),
    source        TEXT NOT NULL CHECK (source IN ('librarian', 'miner', 'you')),
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;

-- ── Portfolio ───────────────────────────────────────────────────────────────────────────────────

CREATE TABLE osmosis_plan (
    id               TEXT PRIMARY KEY,
    lock_date        TEXT NOT NULL,
    method           TEXT NOT NULL,
    params_json      TEXT NOT NULL DEFAULT '{}',
    allocations_json TEXT NOT NULL,
    metrics_json     TEXT NOT NULL DEFAULT '{}',
    status           TEXT NOT NULL CHECK (status IN ('draft', 'applied', 'superseded')),
    applied_at       INTEGER,
    deleted_at       INTEGER,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
) STRICT;

-- Settings for the AI crew and providers (no secrets: keys live in the OS keychain).
CREATE TABLE ai_role (
    role       TEXT PRIMARY KEY,
    enabled    INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    provider   TEXT,
    model      TEXT,
    budget     INTEGER,
    updated_at INTEGER NOT NULL
) STRICT;
