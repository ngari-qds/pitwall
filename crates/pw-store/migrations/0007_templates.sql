-- Templates (archetypes) keep where they came from: built in, written by you, or learned by Pitwall
-- from a candidate that passed the local gates (`learned_from` names it).
ALTER TABLE archetype ADD COLUMN origin TEXT NOT NULL DEFAULT 'yours'
    CHECK (origin IN ('builtin', 'yours', 'learned'));
ALTER TABLE archetype ADD COLUMN learned_from TEXT;
UPDATE archetype SET origin = 'builtin' WHERE builtin = 1;

-- Templates filled in the Workbench: which simulation came from which template, and how it was
-- filled. Their results count in the template's statistics, like a campaign's candidates do.
CREATE TABLE template_use (
    trial_id          TEXT PRIMARY KEY,
    archetype_id      TEXT NOT NULL,
    archetype_version INTEGER NOT NULL,
    bindings_json     TEXT NOT NULL DEFAULT '{}',
    category          TEXT,
    created_at        INTEGER NOT NULL
) STRICT;
CREATE INDEX template_use_by_archetype ON template_use (archetype_id);
