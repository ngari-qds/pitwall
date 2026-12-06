-- Alphas Pitwall simulated carry its tag on BRAIN (pitwall_<handle>). One row per alpha tagged, or
-- tried: a failure is tried again later, a few times.
CREATE TABLE alpha_tag (
    alpha_id  TEXT PRIMARY KEY,
    tag       TEXT NOT NULL,
    state     TEXT NOT NULL CHECK (state IN ('done', 'failed')),
    attempts  INTEGER NOT NULL DEFAULT 1,
    error     TEXT,
    at        INTEGER NOT NULL
) STRICT;
