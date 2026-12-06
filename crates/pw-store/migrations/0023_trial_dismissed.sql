-- Results you have cleared from the Queue's view. The trial ledger is append-only (a research
-- record is never deleted or changed), so dismissing a no-potential result records its id here
-- rather than removing the trial; the Queue's lists simply leave dismissed trials out. Removing the
-- row (were it ever wanted) brings the result back. The foreign key ties a dismissal to a real
-- trial and clears with it, if the trial is ever rebuilt.
CREATE TABLE trial_dismissed (
    trial_id TEXT PRIMARY KEY REFERENCES trial(id) ON DELETE CASCADE,
    at       INTEGER NOT NULL
) STRICT;
