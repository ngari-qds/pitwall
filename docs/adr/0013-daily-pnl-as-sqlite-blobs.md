# ADR-0013: Daily PnL as one SQLite row per alpha, not Parquet (for now)

**Status:** Accepted · **Date:** 2026-10-14

## Context

ADR-0004 planned daily PnL as Parquet files queried through DuckDB. Phase 2 needed PnL for three
jobs: the PnL chart, the exact deflated Sharpe (the alpha's own skew and kurtosis, and the
correlations of its family), and local self-correlation over four years. Each of them reads whole
series of a few alphas, or the last 1,008 days of every alpha. None of them is a SQL aggregation
across alphas.

## Decision

Store each alpha's daily PnL as a single `alpha_series` row (migration 0002). The row holds the days
as little-endian `i32`s (days since 1970-01-01) and the values as little-endian `f64`s. The schema
checks that both blobs agree on the point count, and the code checks that days strictly increase and
values are finite. Re-syncing an alpha replaces its row in one statement.

## Consequences

- No second storage engine, and nothing to keep consistent between SQLite and files. Backups, the
  integrity check and account separation (one database per BRAIN account) cover PnL automatically.
- Size: 12 bytes per day, about 30 KB per alpha over ten years, so 10,000 alphas take roughly
  300 MB. That is acceptable. If it stops being acceptable, compression can be added inside the blob
  format without a schema change.
- Correlation streams rows instead of loading every series at once. 4-year correlation against
  10,000 alphas costs about 10 M multiply-adds, which takes milliseconds.
- Cross-alpha SQL analytics (Phase 2.3) can still materialise Parquet from these rows when it
  arrives. ADR-0004's DuckDB layer becomes an analytics cache instead of the system of record for PnL.

## Alternatives considered

- **Parquet per alpha, or partitioned Parquet**: a second engine and a second consistency story,
  with no query that needs it yet.
- **One row per day** (25 M rows for 10,000 alphas): a large index for no gain, because no query
  filters by individual days.
