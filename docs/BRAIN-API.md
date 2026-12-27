# BRAIN API contract (as Pitwall uses it)

This is the client contract for `pw-brain`. It is compiled from the BRAIN API documentation page and
from the official ACE library (`ace_lib.py`). Every endpoint has a status:

- **D**: documented on the BRAIN API page.
- **A**: used by the official ACE library, but not on the API page. Stable in practice, but undocumented.
- **O**: observed in ACE Studio 2.4.9's working code (see [ACE-STUDIO-COMPARISON.md](ACE-STUDIO-COMPARISON.md)).
  Usable now; confirmed in the Phase 0 spike.
- **V**: needed, but appears in none of these sources. Must be verified in the Phase 0 spike before we depend on it.

Base URL: `https://api.worldquantbrain.com` (ACE allows an override through `BRAIN_API_URL`; we do the
same for the mock server).

## 1. Endpoints

| Method | Path | Purpose | Status |
| --- | --- | --- | --- |
| POST | `/authentication` | Sign in with Basic auth. Body `{expiry: 1..14400}`. `201` + cookie `t=<JWT>`. | D |
| GET | `/authentication` | Session state: `user.id`, `token.expiry` (seconds left), `permissions[]`. `204` if signed out. | D |
| DELETE | `/authentication` | Sign out. | D |
| POST | `/authentication/persona?inquiry=…` | Complete biometrics after the browser step; repeat until `201`. | D, A |
| OPTIONS | `/simulations` | Settings schema with allowed choices per instrument type and region (universes, delays, neutralizations…). | D, A |
| POST | `/simulations` | One simulation (object) or a multi-simulation (array of 2–10). `201` + `Location`. Needs the `MULTI_SIMULATION` permission for arrays. | D |
| GET | `/simulations/{id}` | Progress (`Retry-After`, `progress`) or result (`status`, `alpha`, `children`, `message`, error `location`). | D |
| DELETE | `/simulations/{id}` (the progress location) | Cancel a simulation still waiting or running (final status `CANCELLED`). Pitwall treats 404/405/409 as "nothing to cancel" and stops following the job either way, then holds new sends for two minutes. | V |
| GET | `/simulations/super-selection` | Preview of a SuperAlpha selection: count and message, and up to `limit` of the alphas it picks under `results` (read for the anti-overfit re-run). | A |
| GET | `/alphas/{id}` | Alpha detail: settings, code, IS / train / test stats, checks, `os.startDate`, properties. | D |
| PATCH | `/alphas/{id}` | Properties: `name`, `color`, `category`, `tags`, `osmosisPoints`, `regular/selection/combo.description`. | A |
| GET | `/alphas/{id}/recordsets` | List available record sets. | D |
| GET | `/alphas/{id}/recordsets/{name}` | `pnl`, `daily-pnl`, `yearly-stats`, `sharpe`, `turnover`, `coverage`, `*-by-industry/sector/capitalization`, `average-value-by-*`. | D, A |
| GET | `/alphas/{id}/check` | Submission checks: `is.checks[]` with name, result, limit, value, date. | A |
| GET | `/alphas/{id}/correlations/self` | Self-correlation records with `max` / `min`. | A |
| GET | `/alphas/{id}/correlations/prod` | Production-correlation histogram (consultants, rate-limited). | A |
| POST | `/alphas/{id}/submit` | Submit; then poll with `GET` while `Retry-After` is present. | A |
| GET | `/users/self/alphas/{id}/before-and-after-performance` | Merged-performance impact. Also `/teams/{id}/…` and `/competitions/{id}/…`. | A |
| GET | `/users/{id}/activities/diversity?grouping=region,delay,dataCategory` | Alpha counts per region × delay × data category (pyramids). | D |
| GET | `/data-sets?instrumentType&region&delay&universe[&theme&underutilized=true]` | Datasets with coverage, value score, user and alpha counts, field count, category, and BRAIN's `underutilized` flag. | A, O |
| GET | `/data-fields?instrumentType&region&delay&universe[&dataset.id&search&limit&offset&underutilized=true]` | Field type (MATRIX / VECTOR / GROUP), coverage, description, counts, and BRAIN's `underutilized` flag. Use the exact scope when filtering by the flag. | A, O |
| GET | `/operators` | Operator catalog: name, category, `scope[]` (REGULAR / SELECTION / COMBO), definition, description. | A |
| GET | `/users/self/alphas?limit=50&offset&order=-dateCreated&hidden&status&type&dateCreated>=…&dateCreated<…` | List your own alphas. Send `Accept: application/json;version=4.0`. Practical ~1,000-offset ceiling: bisect the date window when `count > 900`. | O |
| GET | `/users/self/alphas/summary` | Counts of your alphas by status. | O |
| GET | `/users/self/activities/{simulations,submissions}[?date>=YYYY-MM-DD]` | Daily activity: `{type: "DAILY", yesterday/current/previous/ytd/total: {value}, records: {records: [[date, count], …]}}`, from the day after `date>`. Pitwall reads the simulation streak from it (asking further back while the run reaches the oldest day returned) and the quarter's submissions. | O |
| GET | `/users/self/activities/pyramid-alphas?startDate&endDate` | `{pyramids: [{region, delay, category: {id, name}, alphaCount}]}`: your alphas per pyramid over the period. Pitwall asks for the current quarter; a pyramid counts with 3 or more. | O |
| GET | `/users/self/activities/pyramid-multipliers` | `{pyramids: [{region, delay, category: {id, name}, multiplier}]}`: every pyramid open to you and its multiplier. | O |
| GET | `/competitions?limit&offset&endDate!<{utc}` | List current and upcoming events with account membership and entry settings. | O |
| GET | `/competitions/{id}` | Read dates, membership, scoring type and submission mode for one event. | O |
| GET | `/users/self/competitions` | List events attached to the signed-in account. | O |
| GET | `/users/self` | Account record; Pitwall reads only `geniusLevel` and keeps nothing personal. | O |
| GET | `/users/self/activities/{operators,data-fields,data-sets}` | Usage counts; returns 403 / 404 on some accounts, so availability is probed once and remembered. | O |

## 2. Behaviours the client must implement

### Asynchronous resources

- `POST /simulations` → `201 Created` + `Location: /simulations/<id>`.
- Poll `GET Location`. **While a `Retry-After` header is present, wait exactly that many seconds.** When it
  is absent, the body is final.
- Final simulation status is one of `WAITING`, `SIMULATING`, `CANCELLED`, `COMPLETE`, `WARNING`, `ERROR`,
  `TIMEOUT`, `FAIL`. `COMPLETE` and `WARNING` carry `alpha`; a multi-simulation parent carries `children`.
- `ERROR` may include `location {property, line, start, end}`. We map this to an editor diagnostic on the
  exact span.
- The same `Retry-After` pattern applies to `/alphas/{id}`, record sets, correlations, `/check` and
  `/submit`.

### Rate and quota headers

| Header | Where seen | Use |
| --- | --- | --- |
| `X-Ratelimit-Limit`, `X-Ratelimit-Remaining`, `X-Ratelimit-Reset` | `POST /simulations` | Daily simulation quota; seconds until reset (resets on EST days). |
| `x-ratelimit-limit-minute`, `x-ratelimit-remaining-minute`, `x-ratelimit-limit-second`, `x-ratelimit-remaining-second` | Catalog calls (ACE parses them) | Per-minute and per-second token buckets in the governor. |

### Multi-simulation rules

- 2–10 children per request. All children share simulation type, instrument type, region, delay and
  language.
- Consultants: up to 8 concurrent multi-simulations. Regular users: about 3 concurrent simulations.
  SuperAlphas are simulated singly.
- "The simulation requires more resources than are available": reduce the batch size and retry.
- Every child counts against the daily quota.

### Record set encoding

```json
{ "schema": { "name": "pnl", "title": "PnL",
              "properties": [ {"name": "date", "title": "Date", "type": "date"},
                              {"name": "pnl",  "title": "PnL",  "type": "amount"} ] },
  "records": [ ["2016-02-01", 0.0], ["2016-02-02", 1234.5] ] }
```

Property types: `string`, `integer`, `decimal`, `amount`, `percent`, `permyriad`, `date`, `time`,
`datetime`, `year`. We decode straight into Arrow arrays (no intermediate JSON objects) and keep the
type so the UI formats amounts (1.2K / 1.2M), percentages and basis points (‱) correctly.

### Errors

| Case | Signal | Client action |
| --- | --- | --- |
| Validation | `400` with a field → messages map | Show inline on the Setup Sheet; never retry automatically. |
| Unauthenticated | `401` | Single-flight refresh, then replay once. |
| Biometrics | `401`, `WWW-Authenticate: persona`, `Location` | Session goes to `BiometricRequired`. |
| Captcha | `401` with a `recaptcha` field | Session goes to `CaptchaRequired`: direct the user to the website. |
| Rate limited | `429` with `Retry-After` (observed up to 3,600 s on evidence endpoints) | Governor defers the item and keeps other work moving; it never blocks a worker for an hour. |
| Server errors | `5xx`, timeouts | Exponential backoff with jitter (max 3), then circuit-breaker open for the endpoint family. |
| Quota exhausted | Daily remaining = 0 | Queue pauses until reset; the UI shows a countdown. |

## 3. Simulation payload (FASTEXPR)

```json
{
  "type": "REGULAR",
  "settings": {
    "instrumentType": "EQUITY", "region": "USA", "universe": "TOP3000",
    "delay": 1, "decay": 0, "neutralization": "INDUSTRY", "truncation": 0.08,
    "pasteurization": "ON", "unitHandling": "VERIFY", "nanHandling": "OFF",
    "maxTrade": "OFF", "testPeriod": "P2Y", "language": "FASTEXPR",
    "visualization": false, "simulationMode": "FULL"
  },
  "regular": "rank(-returns)"
}
```

- SuperAlpha: `"type": "SUPER"`, `selection`, `combo`, plus `selectionHandling` (`POSITIVE` / `NON_ZERO` /
  `NON_NAN`) and `selectionLimit` (minimum 10).
- Neutralization values seen in the docs: `NONE`, `MARKET`, `SECTOR`, `INDUSTRY`, `SUBINDUSTRY`, `COUNTRY`,
  `EXCHANGE`, `SLOW`, `FAST`, `SLOW_AND_FAST`, `CROWDING`, `REVERSION_AND_MOMENTUM`, `STATISTICAL`. The
  authoritative list per region comes from `OPTIONS /simulations`.
- Python alphas: `language: "PYTHON"`, with `lookback` (the days of history the alpha reads),
  `maxPosition` and `maxTrade`; one simulation each (no multi-simulation), never in GLB, and BRAIN
  refuses `unitHandling: VERIFY` and `nanHandling: OFF` for them. Pitwall sends them this way;
  verified against the mock only so far (status **V** against live BRAIN).
- Region-agnostic alphas use special universes `SMALL` / `MEDIUM` / `LARGE`, D1 only (exact payload
  shape to be verified, **V**).
- Alpha properties: category ∈ `PRICE_REVERSION`, `PRICE_MOMENTUM`, `VOLUME`, `FUNDAMENTAL`, `ANALYST`,
  `PRICE_VOLUME`, `RELATION`, `SENTIMENT`; color ∈ `RED`, `YELLOW`, `GREEN`, `BLUE`, `PURPLE`;
  `osmosisPoints` is an integer from 1 to 100,000.

## 4. API citizenship rules (enforced by `pw-governor`)

1. Honour `Retry-After` exactly. Never poll faster than told.
2. A global token bucket sized from the per-minute and per-second headers, with a safety margin.
3. A `429` whose body says `CONCURRENT_SIMULATION_LIMIT_EXCEEDED` means every simulation slot of the
   account is busy (the website and the API share 8; SuperAlphas 3; region-agnostic alphas 2):
   nothing is wrong with the request. Pitwall puts it back in the queue, keeps to the slots it had
   for a while, and never fails it for this.
4. Concurrency comes from permissions, defaulting **below** the maximum (for example 2 of 8
   multi-simulations). The user may raise it up to the platform maximum, never above.
5. A daily quota reserve (default 10%) that automated work cannot touch, kept for your own manual work.
6. Deduplicate before sending. Identical work is never re-sent.
7. Catalogs sync on demand and at most weekly in the background, scoped to the regions you use. No bulk
   crawling.
8. API only, never HTML. An honest `User-Agent: Pitwall/<version>`.
9. Circuit breaker on repeated 5xx; the app backs off instead of retrying in a tight loop.
10. Nothing is submitted without an explicit human click.
11. Every call is logged locally (endpoint template, status, latency, rate headroom) for the API
    dashboard.

## 5. Verify account-specific routes

Install and start JupyterLab from the repository root with `python -m pip install jupyterlab` and
`python -m jupyterlab docs/BRAIN-ROUTES.ipynb`. The notebook inventories this contract and can
verify selected read-only routes under your own session. It includes a browser workflow for recording
the routes you can access through BRAIN's normal interface.

### Account verification on 15 December 2026

| Request | Result |
| --- | --- |
| `GET /competitions?limit=25&offset=0&endDate!<{utc}` | 200. Two active performance events, `CAC2026` and `AQP202612`. |
| `GET /users/self/competitions` | 200. Both active events reported accepted membership. |
| `GET /competitions/{id}` | 200 for both events. Individual entry, `scoring: PERFORMANCE`, `submissions: false`. |
| `OPTIONS /competitions/{id}/submissions` and `GET /competitions/{id}/submissions` | 405 and 403 respectively for both active events. |
| `OPTIONS /alphas/{id}/submit` | 200. BRAIN advertises GET and POST on the ordinary Alpha submission resource. |
| `GET /users/self` | 200. Genius level is available. |
| `GET /users/self/activities/pyramid-alphas` and `GET /users/self/activities/pyramid-multipliers` | 200 for both Genius pyramid reads. |
| `GET` and `OPTIONS /competitions/spc/submissions` | 200. SPC has a separate prompt submission contract. |
| Community | The support site returned 403 for the topics page and 401 for its topics API without a support-site session. Private Community access remains unverified. |

The ordinary Alpha competition submission flow follows the deployed BRAIN frontend. AQP has a separate monthly tag workflow described below. Pitwall checks the live event window and membership, then requires a passing
`MATCHES_COMPETITION` entry for the selected event before using `POST /alphas/{id}/submit`.
BRAIN assigns competition credit independently. Verification used read-only calls and the deployed
frontend contract. No live Alpha was submitted while validating the integration.
## Monthly AQP and SPC

- The authenticated `tag=AQP202611` Alpha query returned three historical selections, all tagged active USA regular Alphas at inspection. `tag=AQP202612` returned no allocations. The monthly planner uses the active event's ID as the tag, reads the live slot count, preserves unrelated tags, and excludes Alphas with a prior AQP tag. Confirm each reviewed allocation from Portfolio → Competitions. Ranking prefers OS Sharpe, halves the IS fallback, and discounts overlap in daily PnL. The AQP help-center rules require a support-site login; the tag convention is verified from account history, and the ranking is Pitwall's heuristic.
- SPC supports reading the account's prompts and live form via `GET` and `OPTIONS /competitions/spc/submissions`. The frontend calls `POST /competitions/spc/submissions` with the prompt and exact sample string and uses `PATCH /competitions/spc/submissions/{id}` for independent weights. Pitwall requires explicit confirmation and validates the live model ID, frequency, field limits and weight precision. The separate BRAIN evaluator determines final validity and stability.
