# Pitwall Research Pilot

## Owner preview

Open the robot button in the top bar while signed in. The panel follows the active workspace, shows the current tab and visible controls, and recognizes a cached alpha in Alpha details and Alpha Repair. You can enter another cached ID from any workspace. Pitwall rules explain saved checks and suggest registered actions. Turn on the configured model when you want an AI answer, and opt in separately before sharing selected-alpha evidence.

Use **Actions** to refresh eligible BRAIN checks, open a public browser search, or run public web research with a configured search-capable provider. Use **Save bounded experiment** to choose a mounted data scope and a limit of 1–25 simulations. Review the draft, then confirm **Start**. Mission Control performs and persists the campaign, so it keeps running when the panel closes. Reopen the Pilot to recover the latest experiment and pause, resume, stop, or open its results. Web searches from the Pilot use only the public question you enter.

**Autonomous research** lets you approve one saved charter with a mounted scope, up to three rounds, and a total of up to 25 simulations. The Pilot proposes a control, sends the approved rounds through Mission Control, and uses observed scores, reliability and turnover to choose a distinct follow-up. It stops on a trusted shortlist, interruption or the charter limit. Each round keeps its own link to the real results. Pause and stop also reach the currently running experiment. An interrupted model or source request is recovered with local rules and the existing artifacts.

The Strategist and Analyst can advise on methods when AI is enabled for the charter. They receive the goal, scope, aggregate simulated results and optional public source excerpts. A method must be one of the supported deterministic paths. **Test specialist models** checks both roles using synthetic evidence without queueing simulations.

**Research browser** opens read-only public tabs with history, find and linked pages. A charter may read one explicitly supplied public page and one relevant same-origin link. The source trail is saved with the charter. The full interactive site can be reached through the system browser outside the Pilot.

The public release workflow locks the preview with the feature ID `research-pilot`. The owner build can enable it. The broader roadmap below covers future depth, including deeper per-component actions, more research methods and interactive browser sessions.

**Signed-in BRAIN browser** opens an isolated browser window for supported BRAIN pages. Sign in directly in that window if prompted. Its profile is separate from Pitwall’s API session and other browsers. Pilot can navigate to registered pages, focus, reload or close the window. Signing out of Pitwall closes the window.

**Research workflows** adds Ladder rung preview, queueing and ranked wrapping. SPC can audit the active portfolio, draft for underrepresented segments, generate a grounded sample and verify listings. China Lab can queue a matched-sign pair and recommend a checked follow-up from the cached measurements. Review queue costs before running any of these actions.

## What you would open

A control in the top bar opens a compact panel on any screen. You can ask a question, turn on contextual suggestions, or give the Pilot a budget and let it pursue a research goal while you work elsewhere. The same run stays open as you switch screens, and the panel can collapse into a status indicator. Mission Control remains where you manage campaigns. The Pilot can start and supervise authorized campaigns from wherever you are.

An alpha is a formula that produces a trading signal. A simulation tests what that signal would have done historically. A scope says which market, universe of stocks, and signal delay to use. A holdout is a period set aside to see whether a result survives data you did not use to choose it. A run is the saved record of the Pilot’s question, tests, findings, and decisions.

## What you can ask

- **On an alpha** — “Why did this fail two-year Sharpe?” The Pilot opens the exact saved check, compares the reported number with its limit, identifies missing history, and proposes a few different tests. It explains what could change the diagnosis.
- **On an error** — “Get this working.” It reads the structured problem and recent related activity, separates access, network, model, catalog and validation failures, and offers the next valid action. It can take reversible actions within the run’s permissions.
- **On a blank screen** — “Find something new to research.” It chooses a market and available data, writes an economic hypothesis, checks related experiments, and proposes a control and a test. In Autopilot it can run permitted experiments with no additional idea from you.
- **On a component** — Select the active field, table row, check, chart interval, job, or draft and ask “What is this, what changed, and what can I do next?” The response links to the exact evidence and actions the account has.
- **Across screens** — “Find a better use for tomorrow’s simulation budget.” It can compare eligible research across available areas, rank opportunities by expected information gained per simulation, and route each idea into the appropriate tool.

## How it knows what it can see and do

| Layer | What Pitwall supplies | What the Pilot can do |
| --- | --- | --- |
| Interface map | Stable IDs and plain-language descriptions for screens, tabs, forms, buttons, rows, dialogs, errors and charts. Each entry says what it displays, when it is enabled, and what clicking it does. | Explain any registered element, point to it, fill a form preview, and call its action through the same validation code as the button. |
| Current context | Active screen, selected entity, relevant filters, narrow data summaries, empty states and outstanding errors. | Interpret what you are looking at without sending the entire app or opening every record. |
| Action catalog | Typed commands with required inputs, preconditions, expected effects, account requirements, costs, and ways to verify the result. | Plan across tabs, run compatible actions, and check the outcome after each step. Hidden or unavailable actions are removed before planning. |
| Evidence | Scoped field catalogs, operator signatures and types, actual simulation metrics, result dates, experiment history, official checks and source records. | Separate observed facts from estimates, identify gaps, and use real IDs and observed capabilities. |
| Browser bridge | A dedicated research browser surface with explicit tab control, accessible page structure and a separate, permissioned account context where required. | Open, search and read permitted pages. Link findings to their source and date. Ask for sign-in or a sensitive action when required. |

List and describe actions from the same registry that checks them. Filter account entitlements on the backend before compiling the interface map, prompt, memory search, tool result, error hint, recommendation or usage example. Hidden feature names must be absent from a user's Pilot responses and suggestions. Reevaluate permissions at execution time and when switching accounts. Revoking a permission stops related actions and removes them from future context. Use an independent `research-pilot` feature ID with the existing lock mechanism. A locked build omits the top-bar entry, agent commands and background workers. Test both the owner and public configurations with a fake prompt that asks about missing features.

A researcher can inspect what context the agent received. Context is account-local by default, collected only while the Pilot is enabled, and scoped to semantic events such as changing a selected alpha or opening a problem. Exclude passwords, API keys, keystrokes, clipboard, and background desktop capture. Give the user controls to clear learned preferences, exclude surfaces, end a session and erase a run's retained context. When external research or a model needs private project data, show what will be shared and apply the user's provider and privacy settings.

## Modes and authority

| Mode | Behavior |
| --- | --- |
| Ask | Reads the current context and explains, compares or proposes. |
| Observe | While enabled, offers quiet suggestions as you work. Each identifies the evidence and why it matters. Dismissal and frequency are controllable. |
| Assist | Prepares actions such as drafts, plans and queue previews. You confirm execution. |
| Autopilot | Executes an authorized research contract that defines allowed actions and scopes, simulation and token budgets, schedule, and stopping rules. It may select its own hypotheses and iterate inside that contract. |
| Review | Shows a completed or interrupted run, proposed next actions and the audit trail. You can fork it with a new goal or tighter budget. |

Use native Pitwall commands for app operations so governor limits, permissions and validation continue to apply. Browser access is for permitted research and supported service workflows. Keep an explicit confirmation step for competition submission, Osmosis weight changes, publishing, permanent deletion, connecting services and sharing private artifacts externally. The confirmation shows actual identifiers, destinations and values. An action receipt records what changed. If the action times out or the app restarts, check the receipt and destination state before attempting it again.

## How it runs independently

1. **Observe** — Retrieve the user's goal, allowed scopes, quota, current state and relevant history. If there is no goal, score research gaps by evidence availability, data coverage, novelty, expected usefulness and cost. Start with one gap and state why.
2. **Form a thesis** — Name what might cause a predictable change, how long that effect should last, and what outcome would disprove it. Separate the motivation from the test formula.
3. **Design tests** — Choose a simple baseline, one controlled change at a time, and evaluation splits. Record which fields and operators are available. Use only compatible regions, delays and universes.
4. **Challenge the plan** — A reviewer checks look-ahead, data availability dates, survivorship, weak coverage, liquidity, sample size, shared exposures and repeated testing. A deterministic compiler checks every candidate before queueing.
5. **Run the smallest useful batch** — Save the plan, spend the minimum quota that can change the decision, and let the normal Queue execute. While waiting, independent evidence work can proceed when permitted. Job results link to the run.
6. **Judge** — Compare baseline and variant on aligned dates and settings. Show Sharpe, fitness, turnover, drawdown, correlation, coverage, data gaps and how many alternatives were tested. Distinguish simulated, observed and missing evidence. Reward improvement that survives the holdout and survives reasonable changes in costs and settings.
7. **Decide** — Promote, run one discriminating follow-up, reformulate, request help, or stop. Store the reason and avoid rerunning a completed test. Halt when the next tests are unlikely to change the decision, the budget ends, or requested evidence is unavailable.
8. **Learn** — Suggest a durable lesson with scope, support, counterexamples, and a review date. Store run facts automatically. Let the user approve durable preferences and allow corrections. Superseded observations remain traceable.

The supervisor owns the run. Specialists can work on hypothesis generation, source verification, data selection, expression design, backtest interpretation or portfolio decisions. Use one model call when one structured answer suffices. Assign parallel work only when it can finish independently and has separate budgets. Specialists exchange typed artifacts such as a list of source facts or validated expressions. The application resolves tool names, compiles expressions, checks model output and makes budget arithmetic deterministic. A checkpoint records the completed step, evidence references, money or quota spent, and pending work. Stop prevents new actions from starting. Changing the open screen leaves the run alone. Restart resumes at a safe checkpoint.

## Research workflows

| Workflow | How the Pilot would work | What proves it helped |
| --- | --- | --- |
| Invent and Templates | Start from economic mechanisms, data timing, dispersion, relative value and interactions. Select datasets per template placeholder. Use vector reducers according to operator signatures and keep a trace from each candidate to its mechanism. | Distinct compiled candidates, fair baseline, and a result that survives a holdout or explains why the hypothesis was dropped. |
| Ladder where entitled | Compare raw-field baselines, legal vector reductions and direct wrapping. Advance multiple diverse parents where useful, let the owner pin choices, and keep trust and data checks before ranking. Track fitness and turnover when Sharpe is close. | A transparent rung history with measurable lift or a justified stop within a fixed budget. |
| Decorrelation and Repair | Measure what is shared with the original and live pool. Identify time overlap, coverage and common exposures. Try a data-family change, residualization, a different timing mechanism or the smallest useful operator change. Diagnose failures with their actual BRAIN limit and measurement. | Lower measured correlation with retained quality or a passing BRAIN check after a controlled test. Missing P&L is shown as missing. |
| SPC where entitled | Generate diverse, executable prompts from eligible segments, gather cited listing identities and catalysts, and run repeated grounded execution on the exact requested model. Check the full active portfolio, payload schema and coverage before recommending weights. Preserve legacy records outside new-prompt validation comparisons. | Verified ticker, venue and ISIN evidence, complete valid payloads, and observed replay and coverage from BRAIN before recommending weight. |
| China Factor Lab where entitled | Discover the actual available CHN catalog and settings. Compare both signs independently under matching settings. Check sensitivity to universe changes, liquidity, turnover, concentration and trading frictions. | An auditable paired comparison and evidence from a separate period. No assumption that changing the sign flips performance. |
| SuperAlpha | Compile selection expressions and combination weights against the actual grammar and operators. Compare coverage, diversity, stability, turnover and selection capacity across candidate pools. | An eligible count, legal expressions, and an improvement versus a simple weighting baseline after testing. |
| Portfolio, Osmosis and AQP | Run a shadow allocation by valid scope. Separate observed out-of-sample evidence from a capped in-sample fallback, measure concentration and overlap, and use contest-specific eligibility and limits. | Proposed allocation totals and constraints reconcile exactly, with exclusions and weight changes explained before approval. |
| Data, Queue and Problems | Proactively diagnose gaps in mounted data, stalled jobs, missing results and inaccessible providers. Start authorized refreshes through the existing scheduler. Keep recoverable failures and next actions in one run. | Correct diagnosis and a verified state change without duplicate work or rate-limit pressure. |

## Token budgets and reliable output

Give every role a small typed answer contract and send only the relevant state, source excerpts or prior artifacts. Allow workflow-specific roles to generate in batches and checkpoint each validated batch, so a large count can resume without throwing away accepted entries. Keep exact-model tests on the same model. On interruption, retry with a larger permitted output allowance or a more compact request. Never accept partial JSON. Log provider stop reasons, total spend, result completeness, and the next available action. If limits or provider availability prevent completion, keep finished artifacts and report the actual remaining work. Mathematical generation and validation continue to work with provider use disabled.

## Build sequence and acceptance tests

1. **Make Pitwall legible.** Implement the account-filtered interface and action registry. Add automated coverage for interactive components, accessible labels, disabled reasons and deep links. Owner and public snapshots demonstrate that restricted names and actions cannot leak.
2. **Ship read-only Pilot.** Add the title-bar panel, shortcut, selection context and source links. Prove it can explain a clicked failed check using its actual evaluation and distinguish a current error from a stale one. Measure panel startup and UI responsiveness.
3. **Add governed assistance.** Connect drafts, filters, data selection, experiment previews and authorized queueing to existing commands. Test stale plans, duplicate clicks, account switching, approval revocation and unsigned results. Show a complete action receipt for every mutation.
4. **Add browser evidence.** Support open, find and structured page reads, with source attribution, access rules and separate authorization for service sessions. Treat page content as evidence. Test misleading page instructions and links, restricted origins, credentials isolation and failed sign-in.
5. **Run the first closed loop.** Start with Invent and Alpha Repair. Launch a fixed-budget run from an empty idea, enqueue controlled experiments, pause during a simulation, restart Pitwall, and verify the run continues exactly once and reads the real result.
6. **Expand to available research areas.** Add adapters for Ladder, SPC, China, SuperAlpha, portfolio, templates and catalog operations with area-specific acceptance tests. Instrument queue wait, method selection, fallback, result quality, and token spend. Pin reference runs so changes can be compared fairly.
7. **Add portfolio-wide opportunity selection.** Let the Pilot compare several competing ideas based on current quota, unresolved risks, evidence coverage and measured lift over the prior baseline. Keep the top few actionable recommendations and show why others were left behind.
8. **Release by capability.** Start with a locked owner preview. Before broader access, compare with manual research on the same scope and budget. Track valid candidates per simulation, held-out lift, false repair suggestions, duplicate actions, readiness completion, and cost. Expand permissions only when the evidence meets the release criteria.

The release target is repeatable, auditable research that performs at least as well as the manual workflow on a fixed quota and time budget. Evaluate that on held-out experiments before claiming better results.
