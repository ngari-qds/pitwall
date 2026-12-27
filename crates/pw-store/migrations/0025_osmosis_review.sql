CREATE TABLE osmosis_review (
    plan_id TEXT PRIMARY KEY REFERENCES osmosis_plan(id),
    progress_json TEXT NOT NULL
) STRICT;

CREATE TABLE osmosis_scope_lease (
    scope TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;
