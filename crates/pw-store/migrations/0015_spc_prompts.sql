-- Schema v15: prompts for the SPC competition (an LLM turns a written thesis into a long/short
-- portfolio of global equities). Each prompt is kept with the last output its model gave, and that
-- output's instruments, so new prompts never repeat old ones and coverage can be counted.

CREATE TABLE spc_prompt (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    thesis        TEXT NOT NULL DEFAULT '',
    prompt_text   TEXT NOT NULL,
    region        TEXT,
    sector        TEXT,
    frequency     TEXT NOT NULL DEFAULT 'Weekly'
                  CHECK (frequency IN ('Daily', 'Weekly', 'Monthly', 'Quarterly')),
    weight        REAL NOT NULL DEFAULT 0.5 CHECK (weight >= 0 AND weight <= 1),
    fingerprint   TEXT NOT NULL,
    source        TEXT NOT NULL DEFAULT 'you',
    output_json   TEXT,
    problems_json TEXT NOT NULL DEFAULT '[]',
    model         TEXT,
    model_version TEXT,
    run_at        INTEGER,
    status        TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'tested', 'submitted')),
    submitted_at  INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    deleted_at    INTEGER
) STRICT;
CREATE UNIQUE INDEX spc_prompt_fingerprint ON spc_prompt (fingerprint) WHERE deleted_at IS NULL;

CREATE TABLE spc_instrument (
    prompt_id  TEXT NOT NULL REFERENCES spc_prompt (id) ON DELETE CASCADE,
    isin       TEXT NOT NULL,
    ticker     TEXT NOT NULL,
    mic        TEXT NOT NULL,
    company    TEXT NOT NULL,
    confidence REAL NOT NULL,
    horizon    INTEGER NOT NULL,
    ret        REAL NOT NULL,
    PRIMARY KEY (prompt_id, isin)
) STRICT;
CREATE INDEX spc_instrument_isin ON spc_instrument (isin);
