-- A pre-submission checklist item that is not green can be waived, with a written reason. Waivers
-- are part of the research record: they are never edited or deleted, and a later one for the same
-- item stands beside the earlier ones.
CREATE TABLE submission_waiver (
    id       TEXT PRIMARY KEY,
    alpha_id TEXT NOT NULL,
    item     TEXT NOT NULL,
    reason   TEXT NOT NULL CHECK (length(trim(reason)) > 0),
    at       INTEGER NOT NULL
) STRICT;
CREATE INDEX submission_waiver_by_alpha ON submission_waiver (alpha_id, item);

CREATE TRIGGER submission_waiver_frozen BEFORE UPDATE ON submission_waiver
BEGIN
    SELECT RAISE(ABORT, 'a waiver cannot be changed');
END;
CREATE TRIGGER submission_waiver_kept BEFORE DELETE ON submission_waiver
BEGIN
    SELECT RAISE(ABORT, 'a waiver is part of the research record');
END;
