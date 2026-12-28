CREATE TABLE generated_draft (
    kind TEXT NOT NULL,
    identity TEXT NOT NULL,
    PRIMARY KEY (kind, identity)
) WITHOUT ROWID, STRICT;
