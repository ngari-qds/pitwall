-- What changed in the catalog between fetches: fields and datasets that appeared, and those BRAIN no
-- longer lists in a scope (a decommission risk for alphas built on them). Written by the catalog
-- sync, read by the Data screen's Changes tab and the decommission watch.
CREATE TABLE catalog_change (
    id         TEXT PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('field_added', 'field_removed', 'dataset_added', 'dataset_removed')),
    item_id    TEXT NOT NULL,
    dataset_id TEXT,
    scope_key  TEXT NOT NULL,
    at         INTEGER NOT NULL
) STRICT;
CREATE INDEX catalog_change_by_time ON catalog_change (at);
CREATE INDEX catalog_change_by_item ON catalog_change (item_id);
