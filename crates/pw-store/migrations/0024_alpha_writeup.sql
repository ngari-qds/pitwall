-- The rewrite and write-up of a passing alpha: its steps named, the HYPOTHESIS / IMPLEMENTATION
-- comment, the name and the description (Idea, Rationale for data used, Rationale for operators
-- used), then the re-simulation of the rewritten code, the comparison that proves it is the same
-- alpha, and the description written on BRAIN. One row per original alpha; editing it again
-- replaces the draft.
CREATE TABLE alpha_writeup (
    alpha_id      TEXT PRIMARY KEY,
    -- drafted, queued, failed, mismatch, described, ready
    state         TEXT NOT NULL,
    draft         TEXT NOT NULL,
    from_ai       INTEGER NOT NULL DEFAULT 0,
    note          TEXT,
    code          TEXT,
    trial_id      TEXT,
    new_alpha_id  TEXT,
    detail        TEXT,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
) STRICT;
