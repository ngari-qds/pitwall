-- Race Control (roadmap Phase 4): the submit flow's record per alpha.
--
-- Each step of the flow (BRAIN's checks, self-correlation, production correlation, merged
-- performance) is stored with when it was fetched, so the review survives a restart and the Submit
-- button can require a fresh, complete review. Submission itself is recorded too.
CREATE TABLE submission_review (
    alpha_id      TEXT PRIMARY KEY,
    checks_json   TEXT,
    checks_at     INTEGER,
    self_json     TEXT,
    self_at       INTEGER,
    prod_json     TEXT,
    prod_at       INTEGER,
    merged_json   TEXT,
    merged_at     INTEGER,
    submitted_at  INTEGER,
    submit_result TEXT,
    updated_at    INTEGER NOT NULL
) STRICT;

CREATE INDEX trial_by_origin ON trial (origin, created_at);
