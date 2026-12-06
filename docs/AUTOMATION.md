# Automation: Long Run

> Codename **Long Run**, after the race-pace runs teams do in practice. Long Run is the layer that lets
> Pitwall search for alphas by itself, for hours or days, and still produce research you can trust.

## 0. What changed and why

The first plan put research quality ahead of automation, and left automated candidate generation out
entirely, citing BRAIN's conduct guidance at the time ("do not use automation as a source of alpha
ideas"). You corrected that on 14 October 2026. Automation is now a core research area. WorldQuant
encourages it today, and AI is not going away. So Pitwall automates the whole loop:
- choosing data;
- generating candidates;
- simulating them;
- refining them;
- filtering them;
- describing them;
- monitoring the book.

**What does not change** is the bar for quality. Automation makes searching cheap, and cheap searching
is exactly what produces false discoveries. So Long Run is built around one rule: **the more it
searches, the more it has to prove.** Every automated simulation is counted, deflated against, written
down and explained.

The rules that still apply whatever the guidance on automation is now (see
[LIMITATIONS.md](LIMITATIONS.md)): low-intensity API use (P1), no scraping (P2), no sharing of alpha
code (P3), and no noise or IS tricks to beat tests (P6). *Please keep the exact wording of BRAIN's
current guidance on automation to hand. The policy note in LIMITATIONS.md records your decision, and
should quote the current text once you have it.*

## 1. Principles

1. **Count everything.** Every simulation an automated run sends is a trial in the ledger
   (`origin = auto`). The deflated Sharpe of anything it finds is computed against its whole family,
   including every sibling the search tried. A search can't make noise look significant by trying
   more, because trying more raises the bar.
2. **Pre-register.** A campaign declares its search space, budgets, quality gates and stop rules
   before it starts. Changing the search space or the gates later creates a new spec *version*, which
   is journaled. Reports show results per version, so the goalposts never move silently.
3. **Cheap before expensive.** Checks run in order of cost: free (lint, dedup, the checks that come
   with a simulation), then local (PnL, deflated Sharpe, self-correlation), then budgeted extra
   simulations, then you. BRAIN's self and production correlation are never asked for
   automatically: they are slow and rate-limited, so they run only when you ask (an alpha's review
   or Check submission).
4. **Every candidate carries its reason.** Candidates come from *archetypes* (an idea template plus
   its economic rationale), grammar shapes (each with what it tests) or mutations (naming the result
   they change and why). That reason travels with every expression, into the dossier and the
   description.
5. **Durable by construction.** Every unit of work is a database row, and every step is idempotent or
   journaled. Quitting, crashing, rebooting, signing out, hitting a rate limit or running out of quota
   only pauses the work; it never loses it or repeats it.
6. **Everything is yours to manage.** Campaigns, tasks, candidates, archetypes, lessons and notes all
   support create, read, update and delete, with clear rules about what a delete removes (section 4).
7. **You hold the submit button.** Automation fills a review queue with documented, gated candidates.
   Submission stays a deliberate act, as it is in the pipeline you shared.
8. **Good citizen.** Everything goes through the governor: pacing, a daily reserve kept for your manual
   work, schedule windows (for example nights only) and a kill switch.

## 2. The loop

```
                 ┌──────────── lessons, coverage and bandit posteriors steer the next wave ────────────┐
                 ▼                                                                                      │
 1 Explore ─▶ 2 Generate ─▶ 3 Simulate ─▶ 4 Refine ─▶ 5 Quality funnel ─▶ 6 Describe ─▶ review ─▶ 7 Monitor
   catalog,     archetype ×    governed       neighbours,    free → local →         Idea · Data ·    you      book,
   crowding     data bandit    queue, dedup   neutralizations budgeted               Operators        submit   OS retention
```

| Stage | What happens | Cost | In Pitwall today | New in Long Run |
| --- | --- | --- | --- | --- |
| 1 Explore | Refresh the catalog per scope. Rank datasets and fields by coverage and crowding (user and alpha counts), and by what you have already covered. | API calls | Catalog sync with user and alpha counts, local search | Scheduled refresh, catalog diffs, coverage map (section 7) |
| 2 Generate | A multi-armed bandit picks arms from templates (archetype × data category), the operator grammar (shape × data category) and mutations of the best results; fields are chosen by the campaign's data strategy, and families are capped per wave and per campaign. | Free | `pw-fx` parsing, canonical and family hashes | Archetypes, grammar, mutation, the bandit, waves |
| 3 Simulate | Batches go through the crash-safe queue. Nothing is simulated twice: identical requests are caught by fingerprint, against the ledger and the alpha mirror. | Simulations | Queue journal, governor, fingerprints | The simulation driver (roadmap 4.2's missing orchestrator) |
| 4 Refine | For survivors only: neighbouring windows on the canonical grid (plateau, not peak), the neutralization ladder, decay, sign flips with an economic reason, and blends of independent survivors; and the campaign's **sweep**: the same expression in other universes of the region (with a fetched catalog) and other offered neutralizations. With `sweep.every` the sweep happens at generation instead, for every expression. | Budgeted simulations | Ledger lineage (`parent_trial_id`, `negation_of`) | Refinement policies |
| 5 Funnel | Gates in cost order, each writing a record of the value it measured, the threshold and the verdict. | Free → local → budgeted | Checks, daily PnL, deflated Sharpe, local self-correlation | The gate engine and its funnel trail |
| 6 Describe | A dossier and an Idea · Data · Operators description built from the archetype's rationale and the AST. AI polishing comes later. | Free | — | Dossiers, descriptions, campaign reports |
| 7 Monitor | Book diversification, after-cost quality (margin), IS → OS retention and family burn feed back as lessons and bandit priors. | Local | Correlations, PnL | Lessons, monitor views |

## 3. The objects

| Object | What it is | Key states |
| --- | --- | --- |
| **Task** | Any long-running operation: alpha sync, PnL sync, catalog sync, a campaign run, a report export. One list shows them all. | `queued → running ⇄ paused → done / failed / cancelled` |
| **Campaign** | A pre-registered automated search with a spec (versioned), budgets, gates, stop rules and a schedule. | `draft → running ⇄ paused → completed / stopped / failed`, plus `archived` |
| **Candidate** | One expression with its settings inside a campaign, moving through the funnel. | `proposed → queued → simulated → screened → local → robust → shortlisted → described`, or `rejected` with the gate that rejected it |
| **Archetype** | An idea template with typed slots (`{field}`, `{window}`, `{group}`), its economic rationale, expected sign and horizon. Built-in ones ship, and you can write your own. | `enabled / disabled`, versioned |
| **Lesson** | A verified statement with evidence ("in EUR, analyst revisions reverse within 20 days: 14 of 18 shortlisted…") used as context and as bandit priors. | `proposed → verified → retired` |
| **Journal** | The lab notebook of a campaign: every start, wave, gate summary, amendment, pause, crash recovery and stop. System entries are immutable; your notes can be edited. | append-only |

## 4. Resuming and CRUD, precisely

### What survives what

| Event | What happens |
| --- | --- |
| App quit, crash, reboot | On the next start, tasks whose lease expired are resumed from their checkpoint. Simulations caught mid-send are reconciled with BRAIN, never re-sent blindly (the queue journal). Simulations already with BRAIN resume polling. |
| Session locked or signed out | Tasks pause with the reason "waiting for sign-in" and resume by themselves after you sign in. |
| Rate limit (429) or maintenance | Back off as `Retry-After` says. The circuit breaker opens after repeated failures. The task waits; it does not fail. |
| Quota exhausted or reserve reached | The task waits until the daily reset or stops, as its stop rules say. |
| Disk full or database error | The task pauses with the error and resumes when you resume it. |

Every step is one of three kinds:
- a **pure read** (safe to repeat);
- **journaled** (simulations: the state changes before the request);
- **deterministic** (a campaign wave is generated from the campaign's seed and the wave number, and
  candidates are unique per campaign and request fingerprint, so regenerating a wave after a crash
  produces the same candidates and inserts none twice).

### Create, read, update, delete

| Object | Create | Read | Update | Delete |
| --- | --- | --- | --- | --- |
| Task | Started by any long operation, or by you. | List, filter by kind and state, progress, log, checkpoint. | Pause, resume, retry a failed task, change priority. A paused task's parameters can be edited (budget, limit). | Allowed in any state but `running` (pause first): removes the task and its log. What it already did stays done (synced alphas stay synced). |
| Campaign | From a template, a copy of another campaign, or scratch. | Spec and versions, live funnel, candidates, journal, budget use, report. | **Draft:** anything. **Started:** budgets, schedule and stop rules as journaled amendments; search space or gates only by pausing and creating a new spec version. | **Draft:** deleted outright. **Started:** to the trash, restorable for 30 days, then purged. A purge removes the campaign, its candidates, tasks, journal and your notes on it. **Trials are never deleted:** they are BRAIN facts, the alpha mirror re-imports them anyway, and deleting them would understate the search. They keep a label naming the deleted campaign. |
| Candidate | By the generator, by refinement, or by you (pin an expression into a campaign). | Funnel trail, metrics, PnL, correlations, dossier. | Reject, park, restore, re-run a gate, edit the description. | Removes it from the campaign; its trial stays in the ledger. |
| Archetype | New, or copy and edit. | Template, slots, rationale, and its track record across campaigns. | Edits create a new version, so campaigns keep the version they ran with. | Allowed when no campaign uses it; otherwise it is disabled instead. |
| Lesson | Proposed by the engine or the AI from evidence, or written by you. | With its evidence links. | Edit, verify, retire. | Allowed; the evidence it pointed to is untouched. |
| Journal note | You add one. | Inline in the journal. | Your notes: yes. System entries: never. | Your notes: yes. System entries go only with the campaign. |

## 5. The generator

Three sources feed every wave, mixed by the campaign's **source mix** (templates 40 %, grammar 35 %,
mutation 25 % by default; editable per campaign under Generator):

- **Templates (archetypes).** A small library of idea templates, each with an economic rationale:
  - short-term reversal;
  - post-event drift;
  - a fundamental ratio against its own history;
  - analyst revision momentum;
  - group-relative value;
  - volume-confirmed moves;
  - and so on.

  An archetype's slots are typed: a matrix field from a category, a peer group, a window from the
  canonical grid `5, 10, 21, 42, 63, 126, 252`. You can add your own archetypes.
- **Grammar.** Templates repeat the operators their authors chose. The grammar reaches the rest of
  what *your account* offers: each operator BRAIN lists is given a role from its category and
  signature (`op(x, d)` time series, `op(x, y, d)` pair, `op(x)` cross-sectional, `op(x, group)`
  group, vector reducers), and a **shape** says how roles nest, for example
  `cs(ts(a, w))`, `group(cs(ts(a, w)), g)`, `cs(ts_short(a) − ts_long(a))`,
  `cs(ts(a, w)) − cs(ts(b, w))`, `cs(pair(a, b, w))`. Bookkeeping operators (counts, back-fills,
  lags) are never used, and you can exclude any operator. Within a wave, operators already used are
  drawn less (weight `1/(1+uses)²`), so a wave spreads over the vocabulary. Nothing names an operator
  the account does not list; with no operator catalog synced the grammar stays off.
- **Mutation.** One change to one of the campaign's best results so far (by `|0.6·fitness +
  0.4·Sharpe|`, at least half the Sharpe gate): another field from the same dataset, another operator
  of the same role, another peer group or a group operator around it, a smoother when it trades more
  than 25 % a day, and the **opposite sign** for results that are reliably wrong. Windows are left to
  the refinement step, which checks for a plateau.
- **Peer groups** are industry, subindustry and sector everywhere; the scope's own group fields; and
  market, country, exchange or currency where BRAIN offers neutralizing by them (in a one-country
  region they would be one group). They are known before any catalog sync.
- **Choosing data.** Each field must have coverage at or above the campaign's threshold (vector
  fields join when the account offers a vector reducer). The **data strategy** decides which of
  those are preferred, and through them which categories the bandit leans toward:

  | Strategy | Prefers |
  |---|---|
  | Balanced (default) | covered fields; less crowded first when "prefer less crowded" is on |
  | Value score | fields from datasets BRAIN scores highly for the scope |
  | Least crowded | fields few researchers and alphas use |
  | Coverage | the best-covered fields |
  | Pyramid multiplier | datasets whose pyramids pay more because few alphas use them |
  | Uniform | every usable field equally |

  You can also restrict a campaign to chosen categories or datasets. Asking in words works too:
  "EUR fundamental alphas by value score, templates only" sets both.
- **Diversity.** At most two candidates of one **expression family** (the same operators, any fields
  and windows) per wave, and at most twelve per family over the campaign: every extra try lowers the
  family's deflated Sharpe, so the search moves on instead of tuning one idea. Both limits are
  editable.
- **The bandit.** Thompson sampling over arms with Beta posteriors: *archetype × data category*,
  *grammar shape × data category*, and *mutation kind*. The draw is scaled between 0.5 and 1 by how
  the data strategy rates the arm's categories, so the strategy steers and the results decide. The
  reward is **reaching the local gates**: passing the free checks *and* staying under the
  self-correlation limit against your submitted alphas. The reward is deliberately not IS Sharpe:
  rewarding Sharpe teaches the search to overfit, while rewarding survival teaches it what generalises
  and diversifies.
- **Waves.** Each wave is sized to the remaining budget and BRAIN's multi-simulation batch of up to
  ten. It is generated deterministically from the campaign seed, so it can be reproduced. Every
  candidate passes the compiler against your catalog and must have the structure class it was drafted
  for; nothing is proposed twice in any campaign.
- **AI proposer** (with the AI provider, see [AI.md](AI.md)): proposes new archetypes or instances
  with a rationale. They pass the `pw-fx` linter and catalog validation, and count as `origin = ai`
  trials.

### Drafts that suit their data

An expression can compile and still mean nothing: a 21-day change of a quarterly figure is zero most
days, a regression on a 0/1 flag fits noise, the log of a value that can be negative is undefined.
Pitwall drafts by what the data is, not only by what the operators accept
(`crates/pw-auto/src/profiles.rs`).

- **Field profiles.** Each field is read as a *kind* (category, date, flag, count, change, price,
  size, ratio, score, level), a *cadence* (daily; slow, such as quarterly fundamentals; event) and a
  *unit* (money, shares, none), and whether it is sparse. Rules read the id, the description, the
  type and the dataset's category; the AI Engineer can read a whole dataset (Data → Datasets → Read
  with AI: ids and descriptions only, 50 a batch); you can correct any field in the "Reads as"
  column. Your reading beats the AI's, which beats the rules'.
- **Operator profiles** come from each operator the account lists, from its definition and
  category: time series, pair, regression, smoother, change, dispersion, order, needs a positive
  input, group, vector. Nothing is hard-coded per account.
- **Fit.** An operator given some inputs and a window is *good*, *poor* (drawn rarely) or *wrong*
  (never drafted): a flag is never regressed, correlated or dispersed; a category is only a group;
  `log` is kept for positive quantities; a window shorter than the field's cadence is poor.
- **Windows follow cadence**: daily fields 3 to 252 days, slow ones 63 to 504, event data 5 to 63.
- **Recipes.** Each data category has shapes that suit it (price and volume: reversal, momentum
  and price-volume pairs; fundamentals: ratios, levels against peers, long changes; analyst data:
  revisions, surprises and the spread of estimates; news and sentiment: events, decayed and gated;
  options: implied against realised, skew and term spreads), which set the bandit's priors; the
  results still decide.
- **Repair.** Every draft, from any source (the grammar, templates, mutation, the AI Engineer,
  Invent's AI ideas, the research agents), is checked and moved to the nearest form that makes
  sense: a window raised to the cadence's shortest, a flag's dispersion made its mean, `log` made
  `s_log_1p`. The change is written into the draft's rationale ("Adjusted to suit the data: …"). A
  draft still wrong is dropped; a template you fill by hand is kept and shown with its findings.
  The Workbench's pre-flight shows the same findings with the suggested form and **Use this**.
- **Learning.** Finished simulations teach which operators work on which kinds of data in this
  account: each (operator, kind) pair gets a factor from their in-sample Sharpe, shrunk toward
  neutral until there are enough of them, and the grammar draws by it.

### The Template Studio and a library that learns

Templates are worked with directly, in the Workbench's **Templates** bench and with
`pitwall template …`, not only through campaigns:

- **The library** starts empty: Pitwall ships no templates. It holds **yours** (written with **New**
  or saved from any expression) and **learned** ones (from candidates that pass the local gates);
  built-ins an older version added are retired once, unless you used them. Each template carries its
  record: its candidates in campaigns (reaching the local gates is a hit) and its Workbench runs (Sharpe
  ≥ 1.25 and fitness ≥ 1 is a hit) together, per data category, so it shows where it works. Templates
  are ranked by their hit rate shrunk toward the whole library's with the weight of ten tries: a new
  template starts at the library's rate, one with a long record stands on its own.
- **Filling.** One step: choose data the usual way (categories, datasets, single fields or field
  rules, in any letter case; none means any data in the scope) and Pitwall fills every slot from it by
  a data strategy, exactly as a campaign would, keeping the template's structure wherever the data
  allows (a two-dataset template given one dataset fills both slots from it). Data with no usable
  fields in the scope says so and what to do. Every instance is checked like a Workbench simulation
  (compiles, repeats earlier work, its family's trial count); repeats are not chosen. Filling slot by
  slot stays available from the command line (`pitwall template fill <id> --value f1=close`).
- **Running.** The chosen instances are Workbench simulations labelled with the template; each result
  is recorded against it (`template_use`). Ticked templates can run as a **campaign** restricted to
  them, whose bandit learns which template suits which data category.
- **Saving.** Any expression becomes a template: its data fields become `{f1}`/`{f2}`, the windows of
  its time-series operators `{w}`/`{w2}` (with the canonical neighbours as the grid), its groupings
  `{g}`. A template takes at most two data fields and must compile once filled.
- **Learning.** When a grammar, mutation or AI candidate passes the local gates, the engine turns it
  back into a template (once, and only if the library does not already hold the same text), records
  it in the journal and tells the crew. A structure that held up on one dataset is then tried on
  others, by you or by the next campaign.

## 6. The quality funnel

| Gate | Class | Default rule (editable per campaign; rulebook values cite their source) |
| --- | --- | --- |
| Lint and parse | free | No `pw-fx` errors; warnings recorded |
| Duplicate | free | The request fingerprint was never simulated, by the ledger or the alpha mirror |
| Family burn | free | Skip or deprioritise when a sibling in the same family is already submitted |
| Simulation checks | free | BRAIN's own checks on the result (Sharpe, fitness, turnover band, weight concentration, sub-universe) |
| Margin | free | Profit per dollar traded above the campaign floor (after-cost quality generalises best) |
| Drawdown | free | Always on, in every campaign, the Ladder (`DRAWDOWN_ABOVE_RETURNS` among what fails) and the submission review (required, never waived): the in-sample drawdown below the in-sample returns |
| Reliability | free | Not a result that only looks good: a 2-year Sharpe of 0 (the data stopped updating) or a Sharpe of 5+ (3+ with under 1% drawdown: stale or look-ahead data) is rejected |
| Integrity | local | Deflated Sharpe against the campaign's family, using its effective number of trials, at or above 0.95 |
| Self-correlation | local | Below 0.7 (prefer below 0.5) against your submitted alphas, on daily PnL |
| Stability | local | Recent two-year Sharpe and yearly consistency from daily PnL |
| Robustness | budgeted | Plateau over neighbouring windows, the neutralization ladder; a few simulations per survivor, capped per campaign |
| Review | human | You read the dossier and decide: submit, park or reject |

Every gate writes `(gate, value, threshold, verdict, at)` to the candidate's **funnel trail**. A
campaign report is the funnel counts plus the trail of every survivor.

**What the bandit learns from** (`pw_auto::judge`). Each screened result is graded, not just passed
or failed: strength `0.6·|fitness| + 0.4·|Sharpe|` (each up to 3), +1.5 passing every check, +1
passing only reversed, +0.3 one failing check, −0.5 turnover over 70%, −0.3 concentrated weight; a
refused simulation −0.5 and an unreliable result −1. The grade is a fractional success for the arm's
Beta posterior. Later outcomes are credited back to the arm that made the alpha, each change once:
+2 submitted, −1 a production correlation over 0.7, +0.5 at or under 0.5, −0.5 a self-correlation
over 0.7 (`arm_credit`).

**Repairs.** A near miss the screen rejects (it passes reversed, fails at most two checks, or is at
least half as strong as the bar) gets one repair chosen by what failed: the wrong sign is reversed;
turnover is smoothed or given longer windows; concentrated weight is ranked or neutralized
differently; an alpha too slow gets shorter windows or loses its smoothing; a weak one another
neutralization or other windows. A drawdown at or above the returns is never let stand: every repair
that cuts it is queued at once (smoothed, neutralized by a finer group, its extremes clipped with
`winsorize(x, std=3)`, the truncation halved), not only the one the bandit likes best. The repair is
a candidate of its own whose arm (`r:kind:action`) learns which repair works for which failure.

**Breeding your own expression** (Workbench → Ladder → *Your expression*). Instead of fields, rung
0 can start from an expression you write. Its data field is swapped for others, systematically:
the fields you choose in the picker, else every field your field rule lets in, in the order the
Ladder suggests them (untouched first, then value score, then coverage), never a group, a
bookkeeping field or one of another type. With *Lookbacks by cadence*, a swapped-in field's
lookbacks move to its own windows at the same place in the set (daily 5 → quarterly 63, daily 21 →
quarterly 252, sparse event data in between), so sparse data gets windows it can fill; the data
check still moves anything that would not suit the data either way, and says so. Its operators are
replaced by genetic engineering (below), only by operators of the chosen set (every operator, your
best, your usual, unused this quarter). *One change each* makes each expression differ from yours in
one gene, field and operator expressions in turn; *every change at once* swaps the field and
replaces the operators together. **Which operators** are engineered is yours to choose, as in the
Decorrelate bench: the operators written in your expression appear as chips (*Engineer*), and
picking some replaces only those, the rest left as written (none picked: every operator in it);
`Engineer.only_ops` carries the names, `GeneticSpec.replace_ops` applies them. A bred rung has **no
more expressions than the chosen set has operators**, the same cost as a rung built from fields. A
bred rung is simulated, judged and wrapped like any rung (`ladder::engineered_rung`,
`RungRequest.engineer`). The Ladder's field picker also has a **Sample** button that picks any
number of eligible data fields at random, for a quick rung 0 over many fields. (From the command
line a sample size of bred expressions is still available: `pitwall ladder rung --breed … --sample
N`, `Engineer.sample`.)

**Shuffled order, everywhere.** Nothing is simulated operator after operator. Every rung (rung 0,
bred or from fields, and every rung that wraps the best) is put in a shuffled order when it is
built; each operator's first form still comes before any second one, and the order is seeded by the
rung and its expressions, so a campaign that plans the rung again gets the same order. Whatever runs
first, or alone when a budget or a campaign's pace cuts a rung short, is a fair sample of every
operator. Every batch of simulations is also shuffled as it goes into BRAIN multi-simulations, from
the Workbench (Ladder, Decorrelate, templates, sweeps) and from campaigns alike
(`race::queue_linked`, the engine's queueing, `Rng::shuffle`).

**Reworking an alpha** (Workbench → Decorrelate, `decorrelate_plan` with a goal). Any alpha (stored
here or fetched from BRAIN by its id) can be reworked for a lower **correlation** (its signal
distributed differently, and wrapped by every one-input operator), a lower **turnover** (wrapped by
what makes it trade less: `ts_decay_linear`, `ts_mean`, `ts_decay_exp_window`, `ts_weighted_decay`,
`ts_median` over 5, 10 and 20 days, `hump`, `hump_decay`, `jump_decay`, `ts_target_tvr_decay`,
`ts_target_tvr_hump`; and a longer decay) or a **drawdown** below its returns (`winsorize`,
`truncate`, `rank`, `tanh`, `sigmoid`, smoothing; a lower truncation and a finer neutralization).
Nothing is wrapped twice by the same operator. **Every variant reads only the alpha's own data
field(s)**: read from the expression (or the one you choose where it reads several), never
`returns`, `volume`, a size or any other field; a factor taken out is its own field's level, slow
trend or swings, a condition is its own field moving more than usual, and a guard drops any
variant that would read anything else (groupings such as `subindustry` are classifications, not
data). **Genetic engineering** (`pw_auto::genetic`) replaces the alpha's operators instead of
wrapping it: each call is read for its shape (data inputs, lookback, grouping, keywords, from
BRAIN's signature), and only an operator that does the same kind of thing to a signal (the
grammar's roles: time series, cross-sectional, group, element-wise, reshaping, pairs, vector
reducers) may take its place; flags, NaN tests, counts, rounding and operators that need values
only you can give never do, a vector reducer only replaces another, and `log`/`sqrt` only each
other. The replacement is written in one of its usage rule's forms, so its keywords are what BRAIN
wants, with the site's lookback and grouping carried over and any partner a form needs made from
the same input. You choose which operators to replace (each can be fixed to one replacement),
one at a time or all at once, the same family only or any, pairs or not, how many, and another
draw; the goal leans the draw (what cuts turnover for turnover, what bounds losses for drawdown).
Every offspring is completed and compiled in the alpha's scope like any other variant. Each goal files its simulations under its own label
(`turnover · <id>`), and its comparison sorts by what it is for: least correlated with your live
alphas; lowest turnover that keeps 80% of the Sharpe; smallest drawdown for its returns. Variants
that pass the other bars (Sharpe 1.25, fitness 1, turnover 1–70%, drawdown below returns) get
**BRAIN's own checks** with one click (*BRAIN checks*), and each row says which checks it fails or
which are still open. Wherever a result is listed (the Ladder, the Queue, campaign candidates, the
review queue, Decorrelate, an alpha's page), a turnover of 30% or more offers **Cut turnover** and a
drawdown not below the returns **Cut drawdown**: both open this bench on the alpha with that goal.

**Field types.** A field's type (matrix, vector, group) is kept as each scope's listing gives it:
the same id can be a vector in one region and a matrix in another, and one global type used to let
the last scope synced decide for all (vector operators on matrix data). Compile checks read the
scope's type too. When BRAIN's listing itself has a type wrong, a field or a whole dataset can be
treated as matrix or vector in every scope: the M/V button by each field in the Ladder's picker, the
dataset's *Types as listed / All matrix / All vector* choice, or `pitwall fields kind <field |
dataset:<id>> matrix|vector|listed`. BRAIN's refusals teach it too: a vector operator refused a field
it was given as it is makes the field a matrix (another operator refused event data makes it a
vector), and two fields of a dataset refused the same way correct the whole dataset. A learned
correction never replaces yours.

**The Operator Ladder** (campaign kind `ladder`, and the Workbench's Ladder bench) uses only fields
no one uses yet: a field with a user or alpha count of 0 (as BRAIN reports them in the catalog).
A crowded field, or one whose counts are not known, is left out with the reason, and the Workbench's
field picker lists only untouched fields with their counts; choosing a dataset suggests the fields
that suit it best (data rather than bookkeeping, untouched by both counts first, then the best
covered). A Ladder alpha reads **one field only**: no second field or dataset, not even as a
partner. An operator of two or three inputs pairs the field with transformations of itself (its
change `ts_delta(x, 1)`, its average `ts_mean(x, d)`, the size of its moves where a volume series
is asked for); a logical operator keeps the field where a condition on its own transformations
holds (`x * (x > ts_mean(x, d))`). Each operator runs **on its own**: no `rank` around it, no scaling
to deciles; later rungs wrap the best. Lookbacks turn through the field's cadence (daily data 5,
10, 21, 63, 126, 252 days; slow data 63 to 504; event data 21 to 252), one per operator, rotating
with the operator and the rung, so a rung tries every horizon instead of 21 days everywhere;
windows you type are all used. Everywhere else (the generator, templates, the AI) any field may be
used, and the same rules pair a field with other series. Rung 0 runs the
campaign's fields through every operator the account has (or your best, your usual structure
nested, or the ones unused this quarter), each written as its usage rule says
(`crates/pw-auto/src/oprules.rs`, one rule for each of BRAIN's 167 regular operators): every form of
it, with partners for operators of two or three inputs, the grouping for group operators, and the
settings each form means (`quantile` with each driver, `one_side` on each side, `ts_moment` with
k = 2, 3, 4); threshold operators (`clamp`, `tail`, `left_tail`…) take the z-score, because their
limits mean something only on a common scale. An operator without a rule is built from BRAIN's own signature. Forms
that do not suit the data (a log of a change, a vector operator on a plain field) are left out with
the reason, and a rung lists every operator's first form before any second one, so a budget that
ends mid-rung still covers every operator. The generator draws on the same rules: its `wrap`
mutation puts a good result inside an operator it does not use yet, in one of that operator's forms.
A rung is judged by fitness, then Sharpe, by absolute value (a strongly negative result counts as its negation, which is what the next rung wraps and what is simulated before the target is called reached), trusted results only; the best `top_k` are wrapped by every
operator again in the next rung. It stops at the target (passes BRAIN's checks with the target
Sharpe and fitness), the budget, the last rung, or a rung that improves nothing; with *Keep wrapping
after the target* the target is noted and the best are wrapped again, and on the Workbench and in
`pitwall ladder` the next rung is always offered, target reached or not. Once the target is
reached, the result is tried in other settings first (the campaign's sweep, or two other
neutralizations and another universe of the region, moving a finished alpha across them), and the
stop names the setting where it is best; the Workbench's Ladder offers the same with *Other
settings*. Every rung's trials
belong to the campaign, so the deflated Sharpe counts the whole ladder.

## 7. Breadth: pyramids, themes and super alphas

- **Coverage map.** Region × delay × data category, counting distinct submitted alphas. The planner
  suggests under-covered buckets, because the platform rewards putting a few distinct alphas into
  each bucket over stacking near-copies into one.
- **Themes.** Presets for time-boxed themes, kept in the campaign spec (`theme`) and checked on
  every compiled candidate before it can be simulated: **Power Pool** (at most 8 operators as the
  compiler counts them, every field from one data category), **One dataset** (every field from one
  dataset; cross-dataset alphas leave the mix) and **Lean** (at most 5 operators). Invent takes the
  same presets.
- **Super alphas.** Campaigns of the kind `superalpha` search selection and combo expressions over
  your pool. They include the **anti-overfit check**: the result is re-run with components
  contributing only out of sample, and the candidate is rejected if the gain disappears. BRAIN
  lists the alphas a selection picks; their equal-weight combo on daily PnL is compared with the
  same combo counting each alpha only from its OS start (a day counts once one of them is out of
  sample, its weight shared among those that are). The candidate passes when the second keeps at
  least half the first's Sharpe and stays positive, with 60 days or more out of sample. When BRAIN
  lists no components, a self SuperAlpha's own PnL is split at the median OS start of your alphas in
  its region and delay; a non-self one is not judged (its components are other people's alphas).
- **Time limits, and failing with the reason.** BRAIN counts each SuperAlpha selection (no
  simulation spent) within 40 seconds, and a list within 3 minutes; what is not counted in time is
  answered with why, never waited on. A SuperAlpha campaign whose selections BRAIN counts none of
  three waves in a row stops with BRAIN's own message (each failed wave is in the journal). Every
  simulation, in a campaign or not, is failed with a clear message once BRAIN has had it for an
  hour (two for a SuperAlpha) without finishing, instead of being polled forever. BRAIN requests
  time out after 90 seconds and AI requests after 10 minutes; each failure, with BRAIN's or the
  provider's message, is in the API log.

## 8. Documentation it produces

- **Candidate dossier** (Markdown):
  - the Idea · Data · Operators description;
  - the archetype and its rationale;
  - the exact expression and settings;
  - the funnel trail with numbers;
  - the deflated Sharpe with its assumptions;
  - the PnL summary and the nearest correlated alphas.
- **Campaign report**:
  - the pre-registration, and every amendment and version;
  - budget use and yield (shortlisted per 1,000 simulations);
  - the funnel counts by gate;
  - bandit posteriors per arm;
  - the survivors' dossiers;
  - the lessons proposed.
- **Journal**: what ran, when, why it paused and what it decided.
- **Lessons**: a memory of verified findings, with evidence links, so the next campaign starts from
  what is known instead of rediscovering it.

## 9. AI agents: the Pit Crew

Pitwall has its own agent design. The deterministic engine is the chassis: it schedules, simulates,
counts and gates. The agents are a crew with bounded jobs. Every agent:
- has one role, a frozen system prompt, an allowed subset of Pitwall's governed tools, a JSON output
  schema and a token budget;
- has a **deterministic fallback**, so everything works with no AI key, offline or when a provider
  fails;
- produces outputs that are validated against the schema, the catalog (no unknown fields or
  operators), the `pw-fx` linter and the stored numbers before they are used;
- is logged in the AI transmission log, and its decisions are journaled with reasons.

No agent submits, raises a budget beyond the approved plan, or deletes anything.

Each agent works to a **charter** (assignment; what it may do, what is out of scope, its quality bar
and what it leaves to you; its tools; whom it hands work to; when it stops; its budget), which you can
edit. Each role can use its own provider and model, and with cross-review the reviewing roles use a
different model from the work they check. Agents hand work to each other through the **crew's
message board**: plans go to the Team Principal for review (one revision at most), the Scrutineer's
critiques go back to the Engineer, the Analyst hands diagnoses on, the Librarian's lessons reach the
Strategist, and your notes reach whichever role you address. See [AI.md §3a](AI.md).

| Agent | Job | Tools it may use | Fallback without AI |
| --- | --- | --- | --- |
| **Strategist** | Turns what you ask for ("low-turnover fundamental alphas in EUR, at most two fields"), or nothing at all ("recommend"), into a **mission plan**: campaigns with regions, structure mix, data categories, archetypes, budgets, gates, expected cost, and why. | coverage map, pool diversity, lessons, catalog crowding, quota | The recommender: scores under-covered pyramids × less-crowded datasets × verified lessons |
| **Engineer** | Writes candidate expressions for a slot: an idea, the allowed fields (at most two), the structure class and the operator catalog, each with a rationale. | catalog search, `fx` check, dedup | The archetype slot filler |
| **Scrutineer** | Reviews candidates before they cost a simulation: look-ahead, unit mismatches, redundancy against your pool, the campaign's structure rules. It vetoes only for one of those named defects; a doubt about the idea is noted and the simulation decides. | `fx` check, correlations, lessons | `pw-fx` checks plus rule checks (a negative window, too many fields) |
| **Analyst** | Reads results and diagnoses failed checks. It picks refinements from a fixed menu: a neutralization rung, decay, a neighbouring window, a sign flip with a reason, or a blend with an independent survivor. | results, checks, PnL, yearly stats | A rule table from failed checks to refinements |
| **Scribe** | Writes the dossier and the Idea · Data · Operators description of every shortlisted candidate. | dossier data | Templates |
| **Librarian** | Proposes lessons from campaign evidence, and retrieves them for the other agents. | journal, funnel statistics | A statistical miner over arm posteriors and gate failure rates |
| **Team Principal** | Portfolio level. It compares the Osmosis allocation methods and explains the recommended one and suggests the next mission. | allocator, correlations, coverage | The deterministic allocator and rules |

### One button: missions

1. Open **Mission Control**. Type what you want, or press **Recommend**.
2. The Strategist returns a plan card: campaigns, structure mix, budgets in simulations, API calls and
   AI tokens, the expected duration, and the reasoning. You can edit any field.
3. Press **Start**, the screen's fire button. The mission's campaigns run as resumable tasks. The crew
   works at its stages, and the journal shows each decision with its reason.
4. The review queue fills with dossiers. The Team Principal summarises the mission, and you decide
   what to submit.

External agents (for example Claude Code) can drive the same tools through the MCP server
([ADR-0010](adr/0010-ship-an-mcp-server.md)), within the same budgets, ledger and journal.

### Autopilot: research that runs itself, within boundaries

An **autopilot** (Mission Control → Autopilot, `pitwall autopilot …`) is a resumable task with a
charter:

| Charter part | Meaning |
| --- | --- |
| Goal and target | what to achieve, and how many shortlisted candidates end it |
| Budgets | simulations in total, per mission and per campaign-day; AI tokens; missions; hours |
| Boundaries | regions and data categories it may use (empty: any the account may use) |
| Methods | the data strategies it may use, tried in turn, and optionally fixed generator sources |
| Stop rules | the target, the budget, the mission and hour limits, and N missions in a row without a new shortlisted candidate |

Each step it reviews the missions it started (posting what each found), applies the stop rules, and,
when nothing is running, decides the next mission: the **Team Principal** chooses what to ask for,
which data strategy and sources to use and how many simulations, with a reason that must cite the
numbers it was given; without AI, the rules rotate the allowed regions and data strategies over the
least-covered pyramids. A decision outside the charter (a region it may not use, a method not
allowed, more simulations than are left) is refused and the rules decide instead. The plan is then
fitted to the charter, started as an ordinary mission, and linked to the autopilot. Pausing or
stopping an autopilot pauses or stops its missions (their unsent simulations are cancelled, never
charged). Nothing is ever submitted.

### Structure targets

Every mission and campaign carries a **structure mix**, and generation and gates enforce it:
- **single field**: one data field;
- **single dataset**: several fields from one dataset;
- **cross-dataset**: several datasets, at most two data categories.

Multi-field alphas target **at most two fields**. Grouping fields (`industry`, `sector`, …) never count.
`pw-fx` classifies every expression (`Structure`), and the `structure` gate rejects anything outside
the campaign's mix.

## 10. Build order

See [ROADMAP.md](ROADMAP.md), Phase L, and [ADR-0016](adr/0016-the-pit-crew-agents-with-deterministic-fallbacks.md). In order, with the state on 15 October 2026:
1. ✅ the task engine (resume and CRUD for all long work);
2. ✅ the simulation driver;
3. ✅ campaigns, candidates and the journal;
4. ✅ archetypes and the generator;
5. ◐ the funnel (stability by year, sub-universe and family burn still to come);
6. ◐ dossiers and reports (report export still to come);
7. ◐ the coverage map and planner (the recommender uses coverage; the map screen is still to come);
8. ○ super alpha campaigns;
9. ✅ the Pit Crew with every role and its fallback, charters, many providers with cross-review, the
   crew's message board, and the autopilot;
10. ◐ schedules (hour windows and daily caps work; notifications and webhooks are still to come).

## 11. Using it

- **Desktop:** Mission Control (Ctrl+2). Describe what you want or press *Recommend for me*; edit the
  plan; press **Start mission**. The runner works through queued campaigns while the app is open and
  signed in, and resumes after a restart. Tabs, in order of use: Missions, Autopilot, Review
  (shortlisted alphas with dossiers), Tasks, Crew room, Lessons & archetypes. The AI crew is set
  up in Settings → AI & crew.
- **CLI:** `pitwall mission plan "<what you want>"` (or no words to get a recommendation), `mission
  show/edit/start --run/pause/resume/stop/delete/restore/purge`, `pitwall run`, `campaign
  show/candidates/dossier/journal/note`, `task list/show/pause/resume/retry/cancel/delete/priority`,
  `archetype …`, `lesson …`, `ai …`. Walkthrough against the mock: [DEVELOPMENT.md §3.1](DEVELOPMENT.md).
- **Portfolio:** Osmosis allocation over submitted alphas is on the Portfolio screen (Ctrl+5) and
  under `pitwall osmosis …`.
