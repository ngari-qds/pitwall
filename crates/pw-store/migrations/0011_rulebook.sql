-- Your edits to the rulebook, newest last. A row with value_json 'null' returns the entry to the
-- shipped value. Kept as history: what the rulebook said when a decision was made can be traced.
CREATE TABLE rule_override (
    id         TEXT PRIMARY KEY,
    rule_id    TEXT NOT NULL,
    value_json TEXT NOT NULL,
    reason     TEXT NOT NULL DEFAULT '',
    at         INTEGER NOT NULL
) STRICT;
CREATE INDEX rule_override_by_rule ON rule_override (rule_id, at);
