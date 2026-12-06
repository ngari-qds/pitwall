-- "Ask your records": one full-text index over what you and the crew wrote (hypotheses, decisions,
-- notes, lessons, missions, campaigns, journals, crew messages, templates). It is derived data,
-- rebuilt from those tables whenever they change (see recall.rs), so it never disagrees with them.
CREATE VIRTUAL TABLE recall_fts USING fts5 (
    kind UNINDEXED,
    ref UNINDEXED,
    at UNINDEXED,
    title,
    body,
    tokenize = 'porter unicode61'
);
