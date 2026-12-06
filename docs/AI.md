# AI in Pitwall

## 1. Role

AI in Pitwall is a **critic, an explainer, a clerk and a librarian**. It is not an idea farm and it is
not a submitter.

- **Critic**: interrogates your hypothesis before you spend simulations on it.
- **Explainer**: turns statistics, failed checks and breakdowns into plain-language diagnoses with the
  numbers attached.
- **Clerk**: drafts descriptions, dossiers, translations and weekly reviews.
- **Librarian**: finds fields, papers and your own past notes that bear on the question.

Since 14 October 2026 AI also takes part in automated research. Long Run campaigns
([AUTOMATION.md](AUTOMATION.md)) use AI as a **proposer** (archetypes and instances with a rationale),
a **critic** of campaign specs, a **describer** and a **librarian** of lessons. External agents reach the
same governed tools through the MCP server. Whatever the AI proposes is linted, counted as a trial and
gated like everything else.

## 2. Features

| Feature | What the AI does | Grounding and guardrails | Phase |
| --- | --- | --- | --- |
| **Hypothesis interviewer / red team** | Asks the mechanism and counterparty questions; flags look-ahead risk, unit mismatches, crowding (alpha and user counts), and region pitfalls; proposes **at most three** minimal implementations of *your* idea. | Proposed expressions pass the `pw-fx` linter and catalog validation before you see them. Each one you accept becomes a trial with `origin = ai`. | 10 |
| **Paper → hypothesis cards** | Reads a PDF, extracts mechanism, variables, horizon, expected sign and universe; maps the variables to *your* field catalog; drafts a research plan with a simulation budget. | Page-level citations for every claim. Variables with no matching field are reported as "not on BRAIN" before you read further (BRAIN's own tip). | 10 |
| **Result explainer** | Built as **Explain this result** (Alphas → an alpha, Queue → Explain on a finished simulation, `pitwall alphas explain`). The rules always answer: each failing or warning BRAIN check in words with its numbers and what usually fixes it, Sharpe by year, the deflated Sharpe, the compiler's warnings. With a provider the Analyst adds a diagnosis and up to three rewrites (another expression, decay or neutralization), checking expressions with `check_expression` as it writes. | Every number in the diagnosis and in each rewrite's reason must appear in the facts it was given; a diagnosis that cites anything else is dropped and the reason shown. Each rewrite is pre-flighted like a simulation (compiles here, settings this account may use, never simulated before) and dropped otherwise. Nothing is simulated; a rewrite opens in the Workbench. | 5 |
| **Description writer** | Power Pool format (idea, data rationale, operator rationale, at least 100 characters); SuperAlpha selection and combo descriptions; names. | Built from the hypothesis card and the AST, so it describes what the code actually does. | 5 |
| **Rewrite & describe** | Built as **Rewrite & describe** (Alphas → an alpha). Pitwall splits the expression into one step per operator (`pw_fx::steps`); the Strategist names each step and writes the `HYPOTHESIS` / `IMPLEMENTATION` comment, the name (`<REGION>_D<delay>_<Title>`) and the description (Idea, Rationale for data used, Rationale for operators used), from the operators' definitions and the fields' and datasets' own descriptions. The rewrite is re-simulated with the original's settings; when its numbers match, the name and description are written on BRAIN. The submission check (where BRAIN computes correlations) and submitting are your clicks. | The AI never writes code: the rewrite is rendered by Pitwall and must have the original's canonical hash. Every draft is checked: valid, distinct step names that are not operators or fields; every field named in the data rationale and every operator in the operator rationale and the implementation; no operator or field the alpha does not use; no number that is not in the expression or its settings; at least 100 characters of description. A draft that fails is asked for once more with what to fix, then shown with the problems listed; nothing is simulated until it is clean. A rewrite whose Sharpe, fitness, turnover, returns, drawdown or margin differ from the original's is never described on BRAIN. Without AI the steps get plain names and you write the text. | 5 |
| **Dossier narrator** | Summarises probe results and field descriptions into a readable dossier page. | Batch API overnight at lower cost. | 6 |
| **Settings explainer** | Explains the Setup Sheet and conflicts between evidence layers. | Cannot change decisions or budgets. See [SETTINGS-ADVISOR.md](SETTINGS-ADVISOR.md). | 7 |
| **Fast Expression → Python translator** | Uses the five-part prompt BRAIN recommends (original expression, operator descriptions, field descriptions, Python alpha syntax, a worked example), assembled automatically from your catalog. | The output must pass the local Python pre-flight; the translated alpha is tagged with the original alpha ID. | 11 |
| **Ledger Q&A** | "What did I learn about short interest in EUR?" over your hypotheses, notes and results. | Built as **Ask your records**: local full-text retrieval (no embeddings yet) over hypotheses, decisions, notes, lessons, missions, campaigns, journals, crew messages and templates; the Team Principal answers from the eight best sources only, citing them as [n], and an answer citing anything else is dropped. Works without AI (the sources alone). | 10 |
| **Weekly review co-author** | Drafts the weekly journal entry from the week's ledger and KPIs. | You edit and sign it. | 10 |
| **Literature scout** (optional) | Finds papers related to a hypothesis. | Off by default; uses web search with an allowlist (for example SSRN, arXiv, NBER, journal sites). | 10 |
| **Prompt Lab assistant** | Helps iterate prompts for BRAIN's LLM-prompt competition; see [ROADMAP.md](ROADMAP.md) Phase 13. | Uses your own model keys; outputs are validated deterministically. | 13 |

What the AI never does:
- submit alphas;
- change budgets, rules or decision rules;
- run simulations outside a campaign or task you approved.

Inside a campaign it may propose as many candidates as the campaign's budget allows, and every one of
them is counted.

## 3. Architecture (`pw-ai`)

**State on 16 October 2026:** the provider layer (Claude, every OpenAI-compatible service, Ollama),
models listed at run time, privacy modes, the transmission log, schema validation, the seven Pit Crew
roles with charters, the crew's message board, cross-model review and the autopilot (§3a,
[AUTOMATION.md §9](AUTOMATION.md)) are built and tested; the Scribe is the description writer and the
Team Principal coordinates, reviews plans and explains Osmosis comparisons. The MCP server (§5) is
built. Settings live under Settings → AI & crew and `pitwall ai …`.

```
Feature (e.g. ResultExplainer)
   │ builds a request from: system prompt (frozen) + tool registry (frozen) + catalog digest (stable)
   │                        + task context (volatile, privacy-filtered)
   ▼
PrivacyFilter ── drops or redacts by mode; writes the transmission log
   ▼
Provider trait ── ClaudeProvider (raw HTTPS to the Messages API; no official Rust SDK exists)
               ├─ OpenAiProvider (any OpenAI-compatible Chat Completions service: OpenAI, Gemini,
               │                  DeepSeek, Mistral, Groq, xAI, Cerebras, aggregators such as OpenRouter, LM Studio, custom)
               └─ LocalProvider (Ollama) for "local only" mode
   (registry: presets → the providers you set up, each with its own key in the keychain)
   ▼
ToolRegistry ── typed tools backed by the core (shared with the MCP server)
   ▼
Validator ── schema check, catalog check (no unknown fields or operators), number check, fx lint
```

- **No model IDs in code or config files.** Pitwall lists the models available to your API key through
  the Models API at run time (including each model's context window and capabilities). You map two
  roles, **deep** (paper analysis, red team) and **fast** (drafting, Q&A), to models in Settings.
- Until you choose, the crew uses the first of the provider's models in this order: structured
  outputs, then the most capable Claude family, then the newest. A list without dates (Gemini,
  DeepSeek) is ordered by what the names and limits say instead: the larger output limit, a stable
  release before a preview, the higher version, then the larger size (pro before flash before lite).
- Gemini's models are listed through its own API, which says which ones generate content. Video,
  image, embedding, speech and live-audio models are left out. Chat still goes through its
  OpenAI-compatible endpoint. A model that takes neither JSON mode nor a system message (Gemma) gets
  the schema and the instructions in the prompt instead.
- **A model the key cannot use** (unknown to the service, a quota of zero, today's quota used up,
  no credit left) is not retried. The crew moves on to the provider's next model and remembers to
  skip that one, then tries the other providers. **Test** does the same and names the models it moved
  past.
- **Setting up is quick.** Model lists are remembered for ten minutes per address and key (fifteen
  seconds for a local runtime) within a process, and a hosted provider's for six hours in the
  database, shared by the app, the CLI and the research agents. Connecting lists every provider at
  once and gives each 45 seconds; one that does not answer is used from the list it gave before.
  Listing gives up after one short retry. Keys read from the keychain are reused for five minutes,
  and storing one forgets them. While the default provider has no key, the first provider given one
  becomes the default.
- Errors keep the provider's own words: a rejected key says why (Gemini answers a wrong key with a
  400, and puts its errors in an array), and a 429 waits as long as the body's `retryDelay` asks.
- Keys live in the OS keychain, one per provider id. AI calls run in the Rust core, never in the web
  view.

## 3a. Agents: a team with boundaries

Several agents are only better than one well-designed assistant when the *system around them* is
designed: clear tasks, usable outputs, sensible handoffs, checks, and a stopping point. Pitwall's
crew follows the patterns that hold up in practice (an orchestrator with specialist workers,
explicit briefs, deterministic checks before any model's judgement, least-privilege tools, a second
model reviewing the first, bounded loops, a human for anything consequential). The model reasons and
writes; the system keeps state, permissions, tool calls, budgets and coordination.

**The team.** The Team Principal coordinates. The Strategist plans (finds), the Engineer drafts
(writes), the Scrutineer and the Analyst evaluate and check, the Scribe and the Librarian write
things down. Each has a deterministic stand-in, so the system works without AI and an agent that
fails, refuses or answers out of bounds is replaced by its rules rather than trusted.

**The Engineer drafts by structure class.** Every brief says how many drafts of each class are
wanted (single field, single dataset, cross dataset), split by the campaign's structure mix (or by
the classes you tick in Invent), and lists the allowed fields as `id · dataset (category) · type ·
what it measures` so it can keep a single-dataset idea inside one dataset and choose operators by
meaning (a vector of events through `vec_count`, a date through `days_from_last_change`, `log` only
of prices and sizes). Each draft names its class; a draft that does not compile in the scope, is
not the class it claims, uses data outside the choice, or was simulated before is dropped before
it costs anything. A campaign asks for `aiDrafts` per wave (three by default, up to ten; the
Generator tab of each campaign); Invent asks for half of its ideas when "AI Engineer too" is on.

**Without a key.** Wherever AI would draft or decide (Invent, each campaign's Generator tab, the
autopilot's charter), Pitwall says so plainly: the rules do the work (templates, the operator
grammar and mutation draft every expression, the recommender plans, the checks are rule-based),
nothing AI-written is used, and "Add a key" opens Settings → AI & crew.

**Charters** (Settings → AI & crew → Charters, `pitwall ai charter <role>`). Each role is
given, in its frozen system prompt:

| Part | What it says |
| --- | --- |
| Assignment | what exactly the role must achieve |
| Instructions | what it may do, what is out of scope, the quality bar, what it must leave to you |
| Resources | only the tools the system authorises (a charter can narrow a role's tools, never widen them) |
| Handoffs and stop | who receives its work, and when it stops |
| Budget | tokens per run |

Hard limits are added to every charter and enforced in code whatever the text says: no agent can
submit, spend simulations outside a budget or the reserve kept for your own work, use regions or
settings the account may not, or invent identifiers. Every decision records the charter's version.

**Many providers.** You can set up several providers (Settings → AI & crew → Providers, `pitwall ai provider
add`) and give each role its own provider and model (Roles & routing, `pitwall ai role <role>
--provider <id> --model <id>`). With **cross-review** on, the Scrutineer and the Team Principal use a
different provider from the Engineer's and the Strategist's: a second model checks the first, which
catches errors a model repeats in its own review. The privacy mode applies per provider: a role that
sees expressions only uses a remote provider in "AI provider: with expressions" mode.

**The general model, and quick buttons.** What a button asks (Ask Pitwall, Explain, Write with AI,
Python drafts and translation, field profiles, an Osmosis plan's explanation) goes to the general
model: Settings → AI & crew → Roles & routing → *General model*, or `pitwall ai set
--general-provider <id> --general-model <id>` (`auto` resets either). Left unset, a button uses its
role's provider with that provider's **fast** model, so it answers in seconds, not minutes: the
model you chose as the provider's fast one, else a quick one Pitwall picks from the list (a name
that says flash, mini, haiku or lite, else a mid-size 7–72B model), never the largest. Campaigns
and missions keep each role's choice (deep roles on the deep model). A button's request is bounded:
at most three tool rounds (after the last one the model is told to answer with what it has), no
extended thinking, and 150 seconds; past that it stops and says which model was too slow. A
reasoning model (a name with reasoning, thinking, r1, qwq) is the fast pick only when nothing else
is quick, and a model the key cannot use is followed by the next quickest, never by the deep model.
NVIDIA's hosted models are told not to reason (`chat_template_kwargs.enable_thinking: false`). A
service whose gateway cannot serve a JSON-schema request (NVIDIA answers 502 after 30 seconds for
some models) gets one try, then the schema in the prompt for that model from then on. Measured on an
NVIDIA key: listing 0.4 s; Ask Pitwall 1.5 s, Explain 5.5 s, Write with AI (3 drafts) 2.8 s on
`nemotron-3.5-lightning-30b-a3b`; the same buttons took minutes on a reasoning or 1T model. Invent's AI Engineer is a button too (the quick model, few tool rounds, the time
limit); a campaign's Engineer keeps its role's model. When a model you chose (the General model,
or the Engineer's under Roles & routing) answers Write or Invent with no drafts, Pitwall asks its
own quick pick once more before giving up, and says which model answered empty. Every generation on the Workbench (Invent,
Write with AI, Python drafts and batches, template fills, Ladder rungs and judgements, SuperAlpha
counts) keeps running when you leave the screen, and what it made is inserted where it is used
whether or not the screen is open: Invent's ideas and a fill's instances listed and chosen, a rung's
expressions chosen, Python drafts and batches opened, SuperAlpha pairs in Selections, the first
Regular alpha draft in the editor (the rest under Write with AI). The bench opens on them when you
come back, and the same request is never started twice while one runs. SuperAlpha drafts go straight into the lab's Selections (their combos under
Combos & sweep), also when they land while you are elsewhere. When the AI writes no usable pair (a
model too small for the task answers with an empty list), Pitwall writes them from its selection
grammar instead (selections from BRAIN's selection fields placed where your alphas are, combos
from the ingredient grammar, each checked) and says why. Settings → AI & crew warns when the
General model you choose is under 7B parameters (an effective size like `e4b` included) or a
reasoning model; Pitwall never picks either for buttons by itself while something else is quick. The Engineer's `check_expression`
checks a SuperAlpha as its pair (`selection` and `combo`, or `selection: …` / `combo: …`), each
part in its own grammar.

**Model lists are shared.** A hosted provider's model list is kept in the database for six hours,
so the app, every CLI command and every research agent use it instead of asking again (NVIDIA's
catalog takes over ten seconds to list). A provider that does not answer within 45 seconds is used
from the list it gave before; a new key lists afresh.

**The API log.** Queue → API → *Log* (or `pitwall log --source brain|ai|<provider> [--failures]`)
lists every call newest first with what came back: BRAIN's endpoint, status, latency and its own
message for an error ("still processing" for a result BRAIN is preparing), and each AI provider's
feature, model and tokens with the start of what was sent and of the answer, or why the request
failed. BRAIN's are logged by endpoint, never with alpha ids or expressions. It all stays on this
computer.

**Aggregators: many vendors behind one key.** OpenRouter, Together, Fireworks, AI/ML API, Requesty,
Hugging Face Inference Providers, NVIDIA NIM, Vercel AI Gateway and a LiteLLM proxy are presets
marked as aggregators. With one of them, each role can run a different vendor's model under one
key (for example the Strategist on one lab's reasoning model, the Engineer on a fast coder, the
Scrutineer on a third vendor), and cross-review works on that single provider: a reviewer on the
same aggregator as the work it checks uses another vendor's model, read from the model id.

**Agents talk through the board** (the Crew room; `pitwall crew show <thread>`). Messages are typed
(brief, proposal, critique, answer, handoff, decision, lesson, note, stop), addressed from one role
to another, kept in threads per campaign, mission and autopilot, and append-only:

- the Strategist's plan goes to the Team Principal, who approves it or sends it back **once** with
  concerns; the revision is final (the stopping point);
- the Scrutineer's rejections go back to the Engineer, whose next brief includes them;
- the Analyst hands each survivor's diagnosis to the Engineer;
- the Librarian's lessons go to the Strategist;
- your notes to any role reach it in its next brief.

**Autopilot** ([AUTOMATION.md §9](AUTOMATION.md)): the Team Principal runs research within a charter
you set (goal, target, budgets, regions, data, methods, stop rules), one mission at a time; each
decision is checked against the charter before it is used, and an out-of-bounds one is refused and
the rules decide instead.

### Claude API capabilities we rely on

| Capability | Used for |
| --- | --- |
| Tool use with strict input schemas | The tool registry (search fields, get stats, lint, propose trial…), with guaranteed-valid arguments. |
| Structured outputs (JSON schema on the response) | Hypothesis cards, dossiers, descriptions, explanations with numeric claims. |
| Prompt caching (stable prefix: tools → system → catalog digest) | Your operator and field catalog can be large. Caching it makes repeated questions cheap and fast. We check the cache-read token counts to confirm hits. |
| PDF documents with citations | Paper analysis with page-level citations. |
| Files API | Upload a paper once and reuse it across questions. |
| Message Batches (asynchronous, about half the price) | Overnight dossier narratives and bulk description drafts. |
| Streaming | Long explanations and paper analyses render as they arrive. |
| Effort control with adaptive thinking | Low effort for drafting; high effort for the red team. |
| Token counting | Show cost before large requests; enforce budgets. |
| Web search / fetch (server tools, optional) | The literature scout, restricted to allowlisted domains. |
| Stop reasons, including refusals and length | Handled explicitly. A refused or truncated answer is shown as such, never silently dropped. |

## 3b. Research agents: reading, hypothesising, testing

A **research run** (Mission Control → Research agents, `pitwall research …`) is the crew working
like a small research team on one question, end to end, inside Pitwall
(`crates/pw-auto/src/agents.rs`, `crates/pw-auto/src/web.rs`). You give it the **direction** (in
your words) and the **data category to fill** (a pyramid cell of the scope: the form lists each
category with its state, live alphas and multiplier; `--category` in the CLI). Without a category
and a direction it fills your gap in the scope with the most usable fields; with a direction alone
it weighs every category.

| Agent (crew seat) | Does | Tools |
| --- | --- | --- |
| Scout (Librarian) | gets a **shortlist** of the category's fields (100 by default, `--shortlist`), ranked by Pitwall before anything is read on coverage, history (date coverage) and crowding (researchers and alphas), with bookkeeping fields left out; groups them into themes, reads papers on the most promising, and **picks 3 to 12 fields** with why and the source behind each, naming those it turned down and why | `search_papers` (arXiv, Semantic Scholar), `fetch_page`, `browse_page`; the provider's own web search where it has one |
| Strategist | pre-registers at most three hypotheses on the Scout's fields only, each with its weakest point | `search_fields`, `field_profiles`, `fetch_page` |
| Engineer | drafts expressions per hypothesis with only its fields (and groups), criticising each before answering, within the run's budget | `search_fields`, `field_profiles`, `check_expression` (the pre-flight) |
| Analyst | judges finished simulations against each hypothesis' kill criteria; asks for another round | `check_expression`, `search_fields`, `field_profiles` |
| Scribe | writes the report | none |

**The system around the agents** does what must not depend on a model:

- *The Scout is quick and bounded*: eight tool rounds and six minutes. Past that, or when it picks
  nothing from its shortlist, Pitwall's own top fields stand in and the log says so; a field it
  names outside the shortlist is left out. Without a paper behind the fields the run goes on, and
  says the Strategist works from what the data measure.
- *Each hand-off is held to the Scout's picks*: a hypothesis resting on no picked field is dropped
  before it is sealed, and a draft reading any other data field is dropped with the reason. The run
  shows the picked fields (coverage, history, users, why) and the rejected ones above its sources.

- *Sources are read by Pitwall.* A source the Scout cites is kept only if Pitwall opened it (in the
  step, or by fetching it afterwards); a quoted passage is kept only if it is on the page. Only
  `http(s)`; never this computer, a private network, or BRAIN's own website (Pitwall reaches BRAIN
  only through its API), whether named directly, through a redirect, or by a name that resolves
  there. Pages are capped in size and time; PDFs are read with `pdftotext` when it
  is installed; a page that builds itself with scripts is rendered with a headless Chromium already
  on the computer (Chrome's headless shell first, then Chrome, Chromium, Edge or Brave).
- *Hypotheses are sealed before any simulation*, each with kill criteria (filled in when the
  Strategist leaves them out) and its share of the run's budget; they appear in Research like any
  other.
- *Drafts are checked like every other draft*: moved to a form that suits their data (§ drafts that
  suit their data in [AUTOMATION.md](AUTOMATION.md)), compiled in the scope, deduplicated (an
  earlier result is reused at no cost), and queued only within the budget, filed under their
  hypothesis. The simulations run in the Race queue, like yours.
- *The Analyst's kill is recorded* as a decision on the hypothesis with the trials as evidence.
- *The report's facts are Pitwall's*: the Scribe writes the narrative, and Pitwall appends the
  hypotheses, the sources with their passages and every result with the Analyst's verdict. Without
  the Scribe the facts still make a report.
- *Nothing is submitted.* The report says what deserves review; you decide.

**Each agent is its own process.** The desktop app starts one per agent while a run needs them (its
own executable with `--agent <stage> --db <account database>`). A process claims its agent's
steps from the task engine with a lease and a heartbeat, so a step whose process dies is taken
over, and a run survives a restart of the app. The processes read your AI keys from the OS keychain
themselves (keys never pass through the app or the web view), reconnect to the crew every few
minutes so a provider you add is used, write their log to `logs/agent-<stage>.log` in the data
folder, and stop when the app closes. From a terminal, `pitwall research work` runs every agent and
sends the simulations; `--stage scout` (and so on) runs only some, one terminal per agent if you
like. Each step has its own token allowance; the daily token cap still holds.

**Behind a network that inspects TLS** (a corporate proxy), set `SSL_CERT_FILE` to the file with
its certificate authority: AI providers and the research agents' page reads trust it besides the
built-in roots. Verification stays on.

## 4. Where your data goes, and privacy modes

**Pitwall has no server.** There is no Pitwall cloud, account or telemetry endpoint, and nothing is
uploaded to Pitwall's makers or to anyone else. Your BRAIN data lives in the database on your computer
and only ever travels between your computer and BRAIN.

AI is the one exception you control. When an AI feature runs, its request goes over HTTPS **straight
from your computer to the AI provider that role uses** (one you set up: Anthropic, OpenAI, Gemini,
DeepSeek, Mistral, Groq, xAI, OpenRouter, Together or any OpenAI-compatible address), authenticated
with **your own API key** for that provider from your OS keychain, and is subject to the terms of
*your* account with that provider (including how long it keeps requests). A provider at an address on
your computer counts as local unless you mark it otherwise (do so for a local proxy that forwards to a
cloud service). With a local runtime such as Ollama, requests go to the model
on your computer and never leave it. Agents you connect through MCP (§5) see what your privacy mode
allows and send it on to their own provider.

The privacy mode decides what any request may contain. Every outgoing request is recorded in a local
**transmission log** you can open and inspect (`pitwall ai log`, or Settings → AI & crew).

| Mode (setting value) | What can leave your computer |
| --- | --- |
| **Off** (`off`) | Nothing. The rule crew does every job. |
| **This computer only** (`localOnly`) | Nothing. A model running on your computer handles every feature it can. |
| **AI provider: no expressions** (`providerMetadata`) | To your AI provider: text you write (requests, notes), catalog descriptions (fields, datasets, operators) and aggregate statistics. **No alpha expressions.** |
| **AI provider: with expressions** (`providerFull`) | To your AI provider: the above plus candidate expressions and summary PnL statistics. |

Never sent in any mode: credentials, session tokens, raw daily PnL series (only summaries), other
people's data. Earlier builds called the provider modes "Cloud: metadata" and "Cloud: full"; settings
saved under those names still load. "Cloud" only ever meant your chosen AI provider's API, never a
Pitwall service.

Default: **AI provider: no expressions** (see [ROADMAP.md](ROADMAP.md) → Decisions, D4). It is useful
enough to be worth having, and your alpha code stays on your computer unless you opt in.

## 5. MCP server (`pw-mcp`)

`pitwall mcp` serves Pitwall's governed tools to outside agents such as Claude Code or Claude Desktop
over stdio ([ADR-0010](adr/0010-ship-an-mcp-server.md)). Sign in first; the gate applies to every call.

| Tool group | Tools | Notes |
| --- | --- | --- |
| Read | `search_fields`, `check_expression`, `coverage`, `list_datasets`, `list_alphas`, `get_alpha`, `alpha_integrity`, `local_correlation`, `pnl_summary`, `list_lessons`, `list_missions`, `get_mission`, `get_campaign`, `osmosis_compare` | Code and expressions are withheld unless the privacy mode is *AI provider: with expressions*; daily PnL only as summary statistics. |
| Propose | `propose_mission(intent)`, `propose_candidate(campaignId, expression, rationale)`, `add_note` | A proposed mission is a draft you start; a proposed expression waits in the campaign journal until you approve it (Mission Control, or `pitwall campaign approve <entry>`), and is then simulated within the budget. |
| Never exposed | submit, start a mission, change budgets or rules, delete, export the database | By design. |

With the privacy mode *Off* or *Local only*, the server refuses agents. Every call is written to the
transmission log with the agent's name.

## 6. Cost control

- A monthly budget per feature and overall; requests stop at the cap with a clear message.
- A cost estimate before any request expected to cost more than a few cents (from token counting).
- Prompt caching for the stable prefix; batches for anything that can wait.
- A per-feature usage dashboard (tokens, cache hit rate, cost).

## 7. Evaluation (how we know AI features help)

| Feature | Golden set | Pass bar |
| --- | --- | --- |
| Result explainer | 50 results with known failure causes | ≥ 90% correct primary cause; 0 numbers that disagree with stored statistics |
| Paper → hypothesis | 20 papers annotated by hand | ≥ 85% of variables mapped correctly; every claim cited |
| Field search | 100 natural-language queries with expected fields | Expected field in top 5 ≥ 90% |
| Description writer | 30 alphas | 100% pass format checks; reviewer rating ≥ 4/5 |
| FE → Python | 40 expressions | 100% pass pre-flight; local-harness equivalence on synthetic data ≥ 95% |
| All | — | 0 hallucinated fields or operators reach the UI (enforced by the validator) |

Evaluations re-run whenever a prompt changes or you switch the model behind a role. Results are stored
locally. The deeper test is the personal-calibration view in
[RESEARCH-INTEGRITY.md](RESEARCH-INTEGRITY.md): over time, do AI-assisted hypotheses retain more of their
Sharpe out of sample?
