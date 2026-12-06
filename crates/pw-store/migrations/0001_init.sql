-- Pitwall schema v1. Forward-only: never edit a released migration; add a new one.
-- Times are Unix milliseconds (INTEGER) unless the column holds a date string from BRAIN.
-- IDs are ULIDs unless BRAIN supplies one.

CREATE TABLE meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

-- ── Account ──────────────────────────────────────────────────────────────────────────────────────

CREATE TABLE account (
    user_id           TEXT PRIMARY KEY,
    email             TEXT NOT NULL,
    permissions_json  TEXT NOT NULL DEFAULT '[]',
    genius_level      TEXT,
    last_auth_at      INTEGER,
    last_biometric_at INTEGER,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
) STRICT;

-- ── Catalog ──────────────────────────────────────────────────────────────────────────────────────

CREATE TABLE catalog_snapshot (
    id           TEXT PRIMARY KEY,
    kind         TEXT NOT NULL CHECK (kind IN ('settings', 'operators', 'datasets', 'fields')),
    scope_key    TEXT NOT NULL,
    fetched_at   INTEGER NOT NULL,
    payload_hash TEXT NOT NULL,
    item_count   INTEGER NOT NULL
) STRICT;
CREATE INDEX catalog_snapshot_by_scope ON catalog_snapshot (kind, scope_key, fetched_at);

CREATE TABLE operator (
    name        TEXT PRIMARY KEY,
    scopes_json TEXT NOT NULL DEFAULT '[]',
    category    TEXT,
    definition  TEXT,
    description TEXT,
    level       TEXT,
    available   INTEGER NOT NULL DEFAULT 1 CHECK (available IN (0, 1)),
    first_seen  INTEGER NOT NULL,
    last_seen   INTEGER NOT NULL
) STRICT;

CREATE TABLE dataset (
    id          TEXT PRIMARY KEY,
    name        TEXT,
    category    TEXT,
    subcategory TEXT,
    description TEXT,
    first_seen  INTEGER NOT NULL,
    last_seen   INTEGER NOT NULL
) STRICT;

CREATE TABLE dataset_availability (
    dataset_id         TEXT NOT NULL,
    instrument_type    TEXT NOT NULL,
    region             TEXT NOT NULL,
    delay              INTEGER NOT NULL,
    universe           TEXT NOT NULL,
    coverage           REAL,
    value_score        REAL,
    user_count         INTEGER,
    alpha_count        INTEGER,
    field_count        INTEGER,
    themes_json        TEXT,
    pyramid_multiplier REAL,
    fetched_at         INTEGER NOT NULL,
    PRIMARY KEY (dataset_id, instrument_type, region, delay, universe)
) STRICT, WITHOUT ROWID;

-- The concept, stored once. Per-scope metrics live in datafield_availability.
CREATE TABLE datafield (
    id          TEXT PRIMARY KEY,
    dataset_id  TEXT,
    type        TEXT NOT NULL,
    description TEXT,
    first_seen  INTEGER NOT NULL,
    last_seen   INTEGER NOT NULL
) STRICT;
CREATE INDEX datafield_by_dataset ON datafield (dataset_id);

CREATE TABLE datafield_availability (
    field_id        TEXT NOT NULL,
    instrument_type TEXT NOT NULL,
    region          TEXT NOT NULL,
    delay           INTEGER NOT NULL,
    universe        TEXT NOT NULL,
    coverage        REAL,
    date_coverage   REAL,
    user_count      INTEGER,
    alpha_count     INTEGER,
    fetched_at      INTEGER NOT NULL,
    PRIMARY KEY (field_id, instrument_type, region, delay, universe)
) STRICT, WITHOUT ROWID;
CREATE INDEX datafield_availability_by_scope ON datafield_availability (region, delay, universe);

-- Full-text search over field ids and descriptions. The default tokenizer splits on `_`, so
-- `fnd6_newa2v1300_rdipa` is findable by `rdipa`.
CREATE VIRTUAL TABLE datafield_fts USING fts5 (
    id, description,
    content = 'datafield', content_rowid = 'rowid',
    prefix = '2 3'
);
CREATE TRIGGER datafield_fts_insert AFTER INSERT ON datafield BEGIN
    INSERT INTO datafield_fts (rowid, id, description) VALUES (new.rowid, new.id, new.description);
END;
CREATE TRIGGER datafield_fts_delete AFTER DELETE ON datafield BEGIN
    INSERT INTO datafield_fts (datafield_fts, rowid, id, description)
    VALUES ('delete', old.rowid, old.id, old.description);
END;
CREATE TRIGGER datafield_fts_update AFTER UPDATE OF id, description ON datafield BEGIN
    INSERT INTO datafield_fts (datafield_fts, rowid, id, description)
    VALUES ('delete', old.rowid, old.id, old.description);
    INSERT INTO datafield_fts (rowid, id, description) VALUES (new.rowid, new.id, new.description);
END;

CREATE TABLE settings_options (
    instrument_type      TEXT NOT NULL,
    region               TEXT NOT NULL,
    delay                INTEGER NOT NULL,
    universes_json       TEXT NOT NULL,
    neutralizations_json TEXT NOT NULL,
    fetched_at           INTEGER NOT NULL,
    PRIMARY KEY (instrument_type, region, delay)
) STRICT, WITHOUT ROWID;

-- ── Research ledger ──────────────────────────────────────────────────────────────────────────────

-- Written before the first simulation. Sealing freezes the pre-registration; unsealing marks the
-- moment the held-out period was looked at. Both are enforced here, not only in the app.
CREATE TABLE hypothesis (
    id                     TEXT PRIMARY KEY,
    title                  TEXT NOT NULL,
    idea                   TEXT NOT NULL DEFAULT '',
    mechanism              TEXT NOT NULL DEFAULT '',
    counterparty           TEXT NOT NULL DEFAULT '',
    data_rationale         TEXT NOT NULL DEFAULT '',
    expected_sign          INTEGER CHECK (expected_sign IN (-1, 1)),
    horizon_class          TEXT CHECK (horizon_class IN ('fast', 'medium', 'slow')),
    expected_turnover_band TEXT,
    scope_json             TEXT NOT NULL DEFAULT '[]',
    kill_criteria          TEXT NOT NULL DEFAULT '',
    budget_sims            INTEGER CHECK (budget_sims > 0),
    test_period            TEXT,
    sealed_at              INTEGER,
    unsealed_at            INTEGER,
    status                 TEXT NOT NULL DEFAULT 'draft'
                           CHECK (status IN ('draft', 'active', 'parked', 'killed', 'graduated')),
    source_paper_id        TEXT,
    created_at             INTEGER NOT NULL,
    updated_at             INTEGER NOT NULL,
    CHECK (unsealed_at IS NULL OR sealed_at IS NOT NULL)
) STRICT;

CREATE TRIGGER hypothesis_sealed_is_frozen BEFORE UPDATE ON hypothesis
WHEN old.sealed_at IS NOT NULL AND (
       new.title IS NOT old.title
    OR new.idea IS NOT old.idea
    OR new.mechanism IS NOT old.mechanism
    OR new.counterparty IS NOT old.counterparty
    OR new.data_rationale IS NOT old.data_rationale
    OR new.expected_sign IS NOT old.expected_sign
    OR new.horizon_class IS NOT old.horizon_class
    OR new.expected_turnover_band IS NOT old.expected_turnover_band
    OR new.scope_json IS NOT old.scope_json
    OR new.kill_criteria IS NOT old.kill_criteria
    OR new.budget_sims IS NOT old.budget_sims
    OR new.test_period IS NOT old.test_period
    OR new.sealed_at IS NOT old.sealed_at
    OR new.created_at IS NOT old.created_at)
BEGIN
    SELECT RAISE(ABORT, 'hypothesis is sealed: its pre-registration cannot change');
END;

-- Fires whenever unsealed_at is assigned again, even to the same value: two unseals within one
-- millisecond must not slip through as "no change".
CREATE TRIGGER hypothesis_unsealed_once BEFORE UPDATE OF unsealed_at ON hypothesis
WHEN old.unsealed_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'a hypothesis can be unsealed only once');
END;

CREATE TRIGGER hypothesis_sealed_kept BEFORE DELETE ON hypothesis
WHEN old.sealed_at IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'sealed hypotheses are part of the research record and cannot be deleted');
END;

-- One row per distinct expression, deduplicated by its semantic hash.
CREATE TABLE expression (
    id              TEXT PRIMARY KEY,
    canonical_hash  TEXT NOT NULL UNIQUE,
    family_hash     TEXT NOT NULL,
    canonical_text  TEXT NOT NULL,
    source_text     TEXT NOT NULL,
    language        TEXT NOT NULL DEFAULT 'FASTEXPR',
    fields_json     TEXT NOT NULL DEFAULT '[]',
    operators_json  TEXT NOT NULL DEFAULT '[]',
    datasets_json   TEXT NOT NULL DEFAULT '[]',
    categories_json TEXT NOT NULL DEFAULT '[]',
    operator_count  INTEGER NOT NULL DEFAULT 0,
    field_count     INTEGER NOT NULL DEFAULT 0,
    max_lookback    INTEGER,
    flags_json      TEXT NOT NULL DEFAULT '{}',
    created_at      INTEGER NOT NULL
) STRICT;
CREATE INDEX expression_by_family ON expression (family_hash);

-- One row per simulation attempt: the unit of multiple-testing accounting. Never deleted.
CREATE TABLE trial (
    id              TEXT PRIMARY KEY,
    hypothesis_id   TEXT REFERENCES hypothesis (id),
    expression_id   TEXT NOT NULL REFERENCES expression (id),
    settings_json   TEXT NOT NULL,
    request_hash    TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('selection', 'diagnostic', 'probe', 'advisor', 'confirm')),
    origin          TEXT NOT NULL CHECK (origin IN ('human', 'ai', 'advisor', 'import')),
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
CREATE INDEX trial_by_hypothesis ON trial (hypothesis_id);
CREATE INDEX trial_by_expression ON trial (expression_id);
CREATE INDEX trial_by_alpha ON trial (alpha_id);
CREATE INDEX trial_by_request ON trial (request_hash);

-- A trial run after its hypothesis was unsealed is marked, whatever the app says.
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

CREATE TABLE trial_tag (
    trial_id TEXT NOT NULL REFERENCES trial (id),
    tag      TEXT NOT NULL,
    PRIMARY KEY (trial_id, tag)
) STRICT, WITHOUT ROWID;

-- Append-only audit of research decisions.
CREATE TABLE decision (
    id             TEXT PRIMARY KEY,
    hypothesis_id  TEXT NOT NULL REFERENCES hypothesis (id),
    kind           TEXT NOT NULL
                   CHECK (kind IN ('seal', 'unseal', 'activate', 'park', 'kill', 'graduate', 'pick_variant')),
    rationale      TEXT NOT NULL,
    trial_ids_json TEXT NOT NULL DEFAULT '[]',
    at             INTEGER NOT NULL
) STRICT;
CREATE INDEX decision_by_hypothesis ON decision (hypothesis_id, at);
CREATE TRIGGER decision_no_update BEFORE UPDATE ON decision
BEGIN
    SELECT RAISE(ABORT, 'decisions are an append-only log');
END;
CREATE TRIGGER decision_no_delete BEFORE DELETE ON decision
BEGIN
    SELECT RAISE(ABORT, 'decisions are an append-only log');
END;

-- ── BRAIN alphas ─────────────────────────────────────────────────────────────────────────────────

-- Mirrors BRAIN, including alphas simulated outside Pitwall, so trial counts stay honest.
CREATE TABLE alpha (
    alpha_id        TEXT PRIMARY KEY,
    type            TEXT,
    instrument_type TEXT,
    region          TEXT,
    delay           INTEGER,
    universe        TEXT,
    neutralization  TEXT,
    language        TEXT,
    settings_json   TEXT,
    code            TEXT,
    selection       TEXT,
    combo           TEXT,
    canonical_hash  TEXT,
    family_hash     TEXT,
    status          TEXT,
    date_created    TEXT,
    date_submitted  TEXT,
    os_start_date   TEXT,
    name            TEXT,
    color           TEXT,
    category        TEXT,
    tags_json       TEXT NOT NULL DEFAULT '[]',
    raw_json        TEXT NOT NULL,
    synced_at       INTEGER NOT NULL
) STRICT;
CREATE INDEX alpha_by_scope ON alpha (region, delay, universe);
CREATE INDEX alpha_by_created ON alpha (date_created);
CREATE INDEX alpha_by_family ON alpha (family_hash);
CREATE INDEX alpha_by_canonical ON alpha (canonical_hash);
CREATE INDEX alpha_by_status ON alpha (status);

-- `period`: is / train / test / os / rn (risk-neutralised) / ic (investability-constrained).
CREATE TABLE alpha_metric (
    alpha_id    TEXT NOT NULL REFERENCES alpha (alpha_id) ON DELETE CASCADE,
    period      TEXT NOT NULL CHECK (period IN ('is', 'train', 'test', 'os', 'rn', 'ic')),
    sharpe      REAL,
    fitness     REAL,
    turnover    REAL,
    returns     REAL,
    drawdown    REAL,
    margin      REAL,
    long_count  REAL,
    short_count REAL,
    pnl         REAL,
    as_of       INTEGER NOT NULL,
    PRIMARY KEY (alpha_id, period)
) STRICT, WITHOUT ROWID;

CREATE TABLE alpha_check (
    alpha_id    TEXT NOT NULL REFERENCES alpha (alpha_id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    result      TEXT,
    limit_value REAL,
    value       REAL,
    date        TEXT,
    fetched_at  INTEGER NOT NULL,
    PRIMARY KEY (alpha_id, name)
) STRICT, WITHOUT ROWID;

CREATE TABLE yearly_stat (
    alpha_id    TEXT NOT NULL REFERENCES alpha (alpha_id) ON DELETE CASCADE,
    year        INTEGER NOT NULL,
    sharpe      REAL,
    turnover    REAL,
    fitness     REAL,
    returns     REAL,
    drawdown    REAL,
    margin      REAL,
    long_count  REAL,
    short_count REAL,
    PRIMARY KEY (alpha_id, year)
) STRICT, WITHOUT ROWID;

-- Pairs are stored once, with alpha_a < alpha_b.
CREATE TABLE correlation (
    alpha_a     TEXT NOT NULL,
    alpha_b     TEXT NOT NULL,
    method      TEXT NOT NULL CHECK (method IN ('local_4y', 'api_self')),
    value       REAL NOT NULL,
    window_end  TEXT,
    computed_at INTEGER NOT NULL,
    PRIMARY KEY (alpha_a, alpha_b, method),
    CHECK (alpha_a < alpha_b)
) STRICT, WITHOUT ROWID;

-- ── Operations ───────────────────────────────────────────────────────────────────────────────────

-- The crash-safe simulation journal. A row changes state before every network side effect, so a
-- crash can never silently re-send (and re-charge) a simulation.
CREATE TABLE queue_job (
    id             TEXT PRIMARY KEY,
    batch_key      TEXT NOT NULL,
    trial_ids_json TEXT NOT NULL,
    request_json   TEXT NOT NULL,
    priority       INTEGER NOT NULL DEFAULT 0,
    state          TEXT NOT NULL
                   CHECK (state IN ('queued', 'sending', 'sent', 'done', 'failed', 'cancelled', 'orphaned')),
    location_url   TEXT,
    attempts       INTEGER NOT NULL DEFAULT 0,
    not_before     INTEGER NOT NULL DEFAULT 0,
    last_error     TEXT,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    CHECK (state <> 'sent' OR location_url IS NOT NULL)
) STRICT;
CREATE INDEX queue_job_ready ON queue_job (state, priority DESC, created_at);

CREATE TABLE api_call_log (
    id               INTEGER PRIMARY KEY,
    ts               INTEGER NOT NULL,
    method           TEXT NOT NULL,
    path_template    TEXT NOT NULL,
    status           INTEGER,
    latency_ms       INTEGER NOT NULL,
    rl_day_remaining INTEGER,
    rl_min_remaining INTEGER,
    rl_sec_remaining INTEGER
) STRICT;
CREATE INDEX api_call_log_by_ts ON api_call_log (ts);

CREATE TABLE ai_call_log (
    id                INTEGER PRIMARY KEY,
    ts                INTEGER NOT NULL,
    provider          TEXT NOT NULL,
    model             TEXT NOT NULL,
    feature           TEXT NOT NULL,
    input_tokens      INTEGER NOT NULL DEFAULT 0,
    output_tokens     INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens INTEGER NOT NULL DEFAULT 0,
    cost_estimate     REAL,
    privacy_mode      TEXT NOT NULL,
    payload_preview   TEXT
) STRICT;
CREATE INDEX ai_call_log_by_ts ON ai_call_log (ts);

-- ── Knowledge ────────────────────────────────────────────────────────────────────────────────────

CREATE TABLE note (
    id            TEXT PRIMARY KEY,
    hypothesis_id TEXT REFERENCES hypothesis (id),
    alpha_id      TEXT,
    body_md       TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;
CREATE INDEX note_by_hypothesis ON note (hypothesis_id);
CREATE INDEX note_by_alpha ON note (alpha_id);

CREATE VIRTUAL TABLE note_fts USING fts5 (body_md, content = 'note', content_rowid = 'rowid');
CREATE TRIGGER note_fts_insert AFTER INSERT ON note BEGIN
    INSERT INTO note_fts (rowid, body_md) VALUES (new.rowid, new.body_md);
END;
CREATE TRIGGER note_fts_delete AFTER DELETE ON note BEGIN
    INSERT INTO note_fts (note_fts, rowid, body_md) VALUES ('delete', old.rowid, old.body_md);
END;
CREATE TRIGGER note_fts_update AFTER UPDATE OF body_md ON note BEGIN
    INSERT INTO note_fts (note_fts, rowid, body_md) VALUES ('delete', old.rowid, old.body_md);
    INSERT INTO note_fts (rowid, body_md) VALUES (new.rowid, new.body_md);
END;
