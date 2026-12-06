-- Schema v19: research runs by Pitwall's agents. A run starts from a topic (or a gap in your
-- coverage), the Scout reads sources online, the Strategist writes hypotheses, the Engineer drafts
-- and queues simulations within the run's budget, the Analyst reads the results (and asks for
-- refinements), the Scribe writes the report. Agents never submit: the report says what to review.
CREATE TABLE research_run (
    id          TEXT PRIMARY KEY,
    topic       TEXT NOT NULL,
    scope_json  TEXT NOT NULL,
    status      TEXT NOT NULL CHECK (status IN ('running', 'waiting', 'done', 'stopped', 'failed')),
    stage       TEXT NOT NULL,
    round       INTEGER NOT NULL DEFAULT 0,
    max_rounds  INTEGER NOT NULL DEFAULT 2,
    budget_sims INTEGER NOT NULL,
    sims_used   INTEGER NOT NULL DEFAULT 0,
    note        TEXT,
    report_md   TEXT,
    -- What the agents hand each other: the Scout's summary, the Analyst's verdicts and notes.
    memory_json TEXT NOT NULL DEFAULT '{}',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE research_source (
    id         INTEGER PRIMARY KEY,
    run_id     TEXT NOT NULL REFERENCES research_run (id) ON DELETE CASCADE,
    url        TEXT NOT NULL,
    title      TEXT,
    quote      TEXT,
    mechanism  TEXT,
    fetched_at INTEGER NOT NULL,
    UNIQUE (run_id, url)
) STRICT;

CREATE TABLE research_step (
    id        INTEGER PRIMARY KEY,
    run_id    TEXT NOT NULL REFERENCES research_run (id) ON DELETE CASCADE,
    role      TEXT NOT NULL,
    at        INTEGER NOT NULL,
    message   TEXT NOT NULL,
    data_json TEXT
) STRICT;
CREATE INDEX research_step_by_run ON research_step (run_id, id);

-- What a run made: its hypotheses and its simulations (trials).
CREATE TABLE research_link (
    run_id TEXT NOT NULL REFERENCES research_run (id) ON DELETE CASCADE,
    kind   TEXT NOT NULL CHECK (kind IN ('hypothesis', 'trial')),
    ref    TEXT NOT NULL,
    PRIMARY KEY (run_id, kind, ref)
) STRICT;
