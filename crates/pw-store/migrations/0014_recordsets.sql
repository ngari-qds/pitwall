-- Schema v14: BRAIN's record sets beyond daily PnL. A daily turnover series beside daily PnL (the
-- series table is rebuilt to allow it), and other record sets (yearly statistics first) kept as BRAIN
-- serves them: {"name", "title", "columns": [{"name", "title", "type"}], "rows": [[…], …]}.

CREATE TABLE alpha_series_v14 (
    id         INTEGER PRIMARY KEY,
    alpha_id   TEXT NOT NULL REFERENCES alpha (alpha_id) ON DELETE CASCADE,
    name       TEXT NOT NULL CHECK (name IN ('pnl', 'turnover')),
    first_day  INTEGER NOT NULL,
    last_day   INTEGER NOT NULL,
    points     INTEGER NOT NULL CHECK (points > 0),
    days       BLOB NOT NULL CHECK (length(days) = 4 * points),
    data       BLOB NOT NULL CHECK (length(data) = 8 * points),
    source     TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    UNIQUE (alpha_id, name)
) STRICT;
INSERT INTO alpha_series_v14 SELECT id, alpha_id, name, first_day, last_day, points, days, data, source, fetched_at
FROM alpha_series;
DROP TABLE alpha_series;
ALTER TABLE alpha_series_v14 RENAME TO alpha_series;

CREATE TABLE alpha_recordset (
    alpha_id   TEXT NOT NULL REFERENCES alpha (alpha_id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    body       TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    PRIMARY KEY (alpha_id, name)
) STRICT;
