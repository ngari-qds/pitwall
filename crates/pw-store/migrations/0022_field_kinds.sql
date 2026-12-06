-- A field's type as each scope's listing gives it: the same field id can be a VECTOR in one region
-- and a MATRIX in another, and one global type let the last scope synced decide for every scope.
ALTER TABLE datafield_availability ADD COLUMN type TEXT;

-- Corrections of a field's (or a whole dataset's) type, by you or learned from BRAIN's refusals:
-- `target` is `field:<id>` or `dataset:<id>`; `kind` is MATRIX or VECTOR. A correction wins over
-- what the listings say, in every scope; a dataset's applies to its matrix and vector fields only.
CREATE TABLE field_kind (
    target  TEXT PRIMARY KEY,
    kind    TEXT NOT NULL CHECK (kind IN ('MATRIX', 'VECTOR')),
    source  TEXT NOT NULL DEFAULT 'you' CHECK (source IN ('you', 'learned')),
    reason  TEXT,
    at      INTEGER NOT NULL
) STRICT;
