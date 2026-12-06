-- A trial simulated without a hypothesis (an import, a quick run) can be filed under one later. The
-- trial itself never changes; the filing is its own append-only record, and a trial is filed once.
CREATE TABLE trial_filing (
    trial_id      TEXT PRIMARY KEY REFERENCES trial (id),
    hypothesis_id TEXT NOT NULL REFERENCES hypothesis (id),
    reason        TEXT NOT NULL DEFAULT '',
    filed_at      INTEGER NOT NULL
) STRICT;
CREATE INDEX trial_filing_by_hypothesis ON trial_filing (hypothesis_id);

CREATE TRIGGER trial_filing_only_unfiled BEFORE INSERT ON trial_filing
WHEN EXISTS (SELECT 1 FROM trial t WHERE t.id = new.trial_id AND t.hypothesis_id IS NOT NULL)
BEGIN
    SELECT RAISE(ABORT, 'this trial already belongs to a hypothesis');
END;
CREATE TRIGGER trial_filing_frozen BEFORE UPDATE ON trial_filing
BEGIN
    SELECT RAISE(ABORT, 'a filing cannot be changed');
END;
CREATE TRIGGER trial_filing_kept BEFORE DELETE ON trial_filing
BEGIN
    SELECT RAISE(ABORT, 'a filing is part of the research record');
END;
