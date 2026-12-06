# Local data model

Two stores per BRAIN account (see [ARCHITECTURE.md](ARCHITECTURE.md) → Storage layout):

- **`pitwall.db` (SQLite, WAL; SQLCipher encryption is ROADMAP 1.4 and not yet enabled)**: the system of record. Small transactional writes, full-text
  search (FTS5), vector search (`sqlite-vec`).
- **`analytics.duckdb` + Parquet**: wide numeric data (daily PnL, record sets) and the SQL console.

IDs are ULIDs (sortable, generated offline, monotonic within a millisecond) unless BRAIN supplies one.
Times are Unix milliseconds. Migrations are forward-only (`crates/pw-store/migrations/`), versioned by
SQLite's `user_version`; a database from a newer build is refused rather than opened.

**Status.** Schema v1 (`0001_init.sql`) implements sections 1–3, 5 and the notes table from 7. Tables marked
*(later)* arrive with the migration of the phase that needs them. Schema v20
(`0020_learning_and_snapshots.sql`) widens `campaign.kind` to `ladder` (the Operator Ladder) and adds
`arm_credit` (later outcomes of a campaign's alphas credited back to the bandit arm that made them,
once per change) and `genius_snapshot` (the Genius figures kept once a day).

**Enforced by the database, not just the app** (triggers; see `RESEARCH-INTEGRITY.md`):

- a sealed hypothesis's pre-registration cannot change, it cannot be deleted, and it is unsealed at most once;
- trials are never deleted, and what a trial tested (expression, settings, request, kind, origin) is frozen;
- a trial recorded after its hypothesis was unsealed is marked `post_unseal`, and the mark sticks;
- decisions are append-only.

## 1. Account and catalog

| Table | Key columns | Notes |
| --- | --- | --- |
| `meta` | `schema_version`, `app_version` | Migration bookkeeping. |
| `account` | `user_id` PK, `email`, `permissions_json`, `genius_level`, `last_auth_at`, `last_biometric_at` | No secrets. |
| `catalog_snapshot` | `id`, `kind` (settings / operators / datasets / fields), `scope_key` (region·delay·universe), `fetched_at`, `payload_hash` | Lets us diff "what changed since last week". |
| `operator` | `name`, `scope`, `category`, `definition`, `description`, `first_seen`, `last_seen`, `available` | `available` reflects your current access level. |
| `dataset` | `id` PK, `name`, `category`, `subcategory`, `description`, `first_seen`, `last_seen` | The concept, stored once (the split ACE Studio uses). |
| `dataset_availability` | `dataset_id`, `instrument_type`, `region`, `delay`, `universe`, `coverage`, `value_score`, `user_count`, `alpha_count`, `field_count`, `themes_json`, `pyramid_multiplier`, `fetched_at` | One row per scope; unique on (dataset, instrument, region, delay, universe). |
| `datafield` | `id` PK, `dataset_id`, `type` (MATRIX / VECTOR / GROUP), `description`, `first_seen`, `last_seen` | The concept. FTS5 over `id` + `description`; embedding in `datafield_vec`. |
| `datafield_availability` | `field_id`, `instrument_type`, `region`, `delay`, `universe`, `coverage`, `date_coverage`, `user_count`, `alpha_count`, `fetched_at` | Per-scope metrics. Exact intersections across regions or delays (Transfer Studies) are a join on this table. |
| `catalog_plan` *(later)* | `id`, `scope_json`, `mode` (missing / stale / all), `request_ceiling`, `requests_used`, `state`, `cursor_json` | Resumable, persisted catalog syncs. |
| `datafield_vec` *(later)* | `field_key`, `embedding` | Local embedding model; powers "find fields for my idea". |
| `settings_options` | `instrument_type`, `region`, `delay`, `universes_json`, `neutralizations_json`, `fetched_at` | From `OPTIONS /simulations`. |

## 2. Research ledger

| Table | Key columns | Notes |
| --- | --- | --- |
| `hypothesis` | `id`, `title`, `idea`, `mechanism`, `counterparty`, `data_rationale`, `expected_sign`, `horizon_class` (fast / medium / slow), `expected_turnover_band`, `scope` (regions·delays), `kill_criteria`, `budget_sims`, `test_period`, `sealed_at`, `unsealed_at`, `status` (draft / active / parked / killed / graduated), `source_paper_id` | Written **before** the first simulation. |
| `expression` | `id`, `canonical_hash`, `family_hash`, `canonical_text`, `source_text`, `fields_json`, `operators_json`, `datasets_json`, `categories_json`, `operator_count`, `field_count`, `max_lookback`, `flags_json` (atom, power_pool_eligible, pyramids…) | Deduplicated by `canonical_hash`. |
| `trial` | `id`, `hypothesis_id`, `expression_id`, `settings_json`, `request_hash`, `kind` (selection / diagnostic / probe / advisor / confirm), `origin` (human / ai / advisor / import), `parent_trial_id`, `negation_of`, `state` (planned / queued / running / done / failed / cancelled), `simulation_id`, `alpha_id`, `error_json`, `post_unseal`, `capsule_json` (app, rulebook and catalog-snapshot versions) | One row per simulation attempt; the unit of multiple-testing accounting. A negation is its own trial. |
| `trial_tag` | `trial_id`, `tag` | Free tagging. |
| `decision` | `id`, `hypothesis_id`, `kind` (seal / unseal / activate / park / kill / graduate / pick_variant), `rationale`, `trial_ids_json`, `at` | Immutable audit of research decisions. |

## 3. BRAIN alphas and results

| Table | Key columns | Notes |
| --- | --- | --- |
| `alpha` | `alpha_id` PK, `type` (REGULAR / SUPER), `instrument_type`, `region`, `delay`, `universe`, `neutralization`, `language`, `settings_json`, `code`, `selection`, `combo`, `canonical_hash`, `family_hash`, `status`, `date_created`, `date_submitted`, `os_start_date`, `name`, `color`, `category`, `tags_json`, `raw_json`, `synced_at` | Mirrors BRAIN. Includes alphas simulated outside the app, so trial counts stay honest. |
| `alpha_metric` | `alpha_id`, `period` (is / train / test / os / rn / ic), `sharpe`, `fitness`, `turnover`, `returns`, `drawdown`, `margin`, `long_count`, `short_count`, `pnl`, `as_of` | Denormalised for instant filtering. `rn` = risk-neutralised, `ic` = investability-constrained. |
| `alpha_check` | `alpha_id`, `name`, `result`, `limit_value`, `value`, `date`, `fetched_at` | From `/check`. |
| `alpha_recordset` | `alpha_id`, `name` (`yearly-stats`…), `body` (JSON: `name`, `title`, `columns` [`name`, `title`, `type`], `rows`), `fetched_at`; primary key (`alpha_id`, `name`) | Implemented (migration 0014). BRAIN's record sets other than daily series, kept as BRAIN serves them, so columns BRAIN adds are kept without a migration. Replaces the planned `yearly_stat` table. |
| `alpha_series` | `alpha_id`, `name` (`pnl`, `turnover`), `first_day`, `last_day`, `points`, `days` (BLOB, i32 LE), `data` (BLOB, f64 LE), `source` (`daily-pnl` / `pnl-differenced` / `turnover`), `fetched_at`; unique (`alpha_id`, `name`) | Implemented (migration 0002; `turnover` allowed since migration 0014). One row per alpha and series; the schema checks both blobs agree on the point count. See [ADR-0013](adr/0013-daily-pnl-as-sqlite-blobs.md). |
| `correlation` | `alpha_a`, `alpha_b`, `method` (local_4y / api_self), `value`, `window_end`, `computed_at` | Local estimates and API confirmations side by side. `local_4y` is written by the local correlation (date-aligned, last 1,008 shared days). |
| `prod_corr` *(later)* | `alpha_id`, `bins_json`, `max`, `min`, `fetched_at` | Histogram only; no other people's alphas are stored. |
| `before_after` *(later)* | `alpha_id`, `scope` (self / team / competition), `stats_json`, `fetched_at` | Merged-performance impact. |

Parquet (queried through DuckDB; from Phase 2.3, as an analytics cache materialised from `alpha_series`):

| Dataset | Columns | Partitioning |
| --- | --- | --- |
| `pnl/` | `alpha_id`, `date`, `pnl`, `cum_pnl` | `region`, `delay` |
| `recordsets/` | `alpha_id`, `recordset`, `date` (nullable), `key`, `value` | `recordset` |

Sizing: 10,000 alphas × 2,520 days ≈ 25 M rows ≈ 200 MB raw, roughly 60–100 MB as zstd Parquet.

## 4. Data intelligence and advisor

| Table | Key columns | Notes |
| --- | --- | --- |
| `probe_result` *(later)* | `field_id`, `region`, `delay`, `universe`, `probe` (coverage / nonzero / freq_N / bound_X / median_X / dist_X_Y), `long_count`, `short_count`, `alpha_id`, `as_of` | Results of the six documented field probes. |
| `dossier` *(later)* | `field_id`, `region`, `delay`, `universe`, `update_freq_class`, `coverage_by_universe_json`, `bounds_json`, `distribution_json`, `narrative_md`, `version` | One page per field. |
| `advisor_run` *(later)* | `id`, `dataset_id`, `region`, `delay`, `design_json`, `trial_ids_json`, `recommendation_json`, `confidence`, `decision_rule`, `created_at` | Pre-registered design, then the result. |
| `rule_override` *(later)* | `rule_id`, `value_json`, `reason`, `at` | Your edits to the rulebook. |

## 5. Orchestration and operations

| Table | Key columns | Notes |
| --- | --- | --- |
| `queue_job` | `id`, `batch_key`, `trial_ids_json`, `request_json`, `priority`, `state` (queued / sending / sent / done / failed / cancelled / orphaned), `location_url`, `attempts`, `not_before`, `last_error`, `updated_at` | The crash-safe journal. A write happens before every network side effect. A job interrupted mid-send becomes `orphaned` and is reconciled against BRAIN, never re-sent blindly. A sent job can't be re-queued or cancelled. |
| `api_call_log` | `ts`, `method`, `path_template`, `status`, `latency_ms`, `rl_day_remaining`, `rl_min_remaining`, `rl_sec_remaining` | API citizenship dashboard. |
| `ai_call_log` | `ts`, `provider`, `model`, `feature`, `input_tokens`, `output_tokens`, `cache_read_tokens`, `cost_estimate`, `privacy_mode`, `payload_preview` | Transmission log you can inspect. |

## 6. Portfolio

| Table | Key columns | Notes |
| --- | --- | --- |
| `osmosis_plan` *(later)* | `id`, `lock_date` (Sunday 23:59 EST), `scope` (region·delay), `method`, `allocations_json`, `applied_at`, `validation_json` | At least 3 scopes; each scope exactly 100,000 points over at least 10 alphas. |
| `superalpha_draft` *(later)* | `id`, `selection`, `combo`, `settings_json`, `selection_count`, `local_eval_json`, `alpha_id` | Workbench state. |
| `genius_snapshot` *(later)* | `quarter`, `signals`, `pyramids_json`, `combined_perf_json`, `tiebreakers_json`, `as_of` | Progress tracking. |

## 7. Knowledge

| Table | Key columns | Notes |
| --- | --- | --- |
| `note` | `id`, `hypothesis_id`, `alpha_id`, `body_md`, `created_at`, `updated_at` | FTS5. |
| `paper` *(later)* | `id`, `title`, `authors`, `year`, `doi`, `file_hash`, `extracted_json` | PDFs stored content-addressed. |
| `journal` *(later)* | `id`, `week`, `body_md`, `metrics_snapshot_json` | Weekly review ritual. |
