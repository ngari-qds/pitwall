-- Schema v18: corrections to what Pitwall reads a field to be (its kind and how often it changes),
-- by you or by the AI Engineer. The rules read the rest from the field's id, description, type,
-- dataset category and coverage.
CREATE TABLE field_profile (
    field_id   TEXT PRIMARY KEY,
    kind       TEXT,
    cadence    TEXT,
    source     TEXT NOT NULL CHECK (source IN ('you', 'ai')),
    note       TEXT,
    updated_at INTEGER NOT NULL
) STRICT;
