-- Schema v2: daily series per alpha (daily PnL first), one row per alpha and series.
-- Days are stored as little-endian i32 day numbers (days since 1970-01-01) and values as
-- little-endian f64, so a 10-year series is about 30 KB and loads without parsing.

CREATE TABLE alpha_series (
    id         INTEGER PRIMARY KEY,
    alpha_id   TEXT NOT NULL REFERENCES alpha (alpha_id) ON DELETE CASCADE,
    name       TEXT NOT NULL CHECK (name IN ('pnl')),
    first_day  INTEGER NOT NULL,
    last_day   INTEGER NOT NULL,
    points     INTEGER NOT NULL CHECK (points > 0),
    days       BLOB NOT NULL CHECK (length(days) = 4 * points),
    data       BLOB NOT NULL CHECK (length(data) = 8 * points),
    source     TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    UNIQUE (alpha_id, name)
) STRICT;
