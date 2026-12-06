//! The Pit Crew's frozen prompts, answer schemas and tools (ADR-0016). Bump [`PROMPT_VERSION`]
//! whenever a prompt or schema changes; the version is kept with every decision an agent makes.

use pw_ai::schema::object;
use pw_ai::{Effort, Exposure, ToolSpec};
use serde_json::{Value, json};

pub const PROMPT_VERSION: u32 = 13;

/// What the Scrutineer may name as a reason to reject; `none` approves (any doubt goes in the
/// reason, and the simulation decides).
pub const SCRUTINEER_DEFECTS: &[&str] = &["none", "lookahead", "units", "duplicate", "structure", "invalid"];

/// The seven roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrewRole {
    Strategist,
    Engineer,
    Scrutineer,
    Analyst,
    Scribe,
    Librarian,
    Principal,
}

impl CrewRole {
    pub const ALL: [CrewRole; 7] = [
        CrewRole::Strategist,
        CrewRole::Engineer,
        CrewRole::Scrutineer,
        CrewRole::Analyst,
        CrewRole::Scribe,
        CrewRole::Librarian,
        CrewRole::Principal,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CrewRole::Strategist => "strategist",
            CrewRole::Engineer => "engineer",
            CrewRole::Scrutineer => "scrutineer",
            CrewRole::Analyst => "analyst",
            CrewRole::Scribe => "scribe",
            CrewRole::Librarian => "librarian",
            CrewRole::Principal => "principal",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CrewRole::Strategist => "Strategist",
            CrewRole::Engineer => "Engineer",
            CrewRole::Scrutineer => "Scrutineer",
            CrewRole::Analyst => "Analyst",
            CrewRole::Scribe => "Scribe",
            CrewRole::Librarian => "Librarian",
            CrewRole::Principal => "Team Principal",
        }
    }

    /// What the role's requests contain, for the privacy mode.
    pub fn exposure(self) -> Exposure {
        match self {
            // These see the campaign's candidate expressions.
            CrewRole::Scrutineer | CrewRole::Analyst => Exposure::Expressions,
            // These see your text, catalog metadata and aggregates only.
            _ => Exposure::Metadata,
        }
    }

    /// Planning, critique and refinement use the deep tier; writing uses the fast one.
    pub fn deep(self) -> bool {
        matches!(
            self,
            CrewRole::Strategist
                | CrewRole::Engineer
                | CrewRole::Scrutineer
                | CrewRole::Analyst
                | CrewRole::Principal
        )
    }

    pub fn effort(self) -> Effort {
        match self {
            CrewRole::Strategist | CrewRole::Principal => Effort::High,
            CrewRole::Engineer | CrewRole::Scrutineer | CrewRole::Analyst => Effort::Medium,
            CrewRole::Scribe | CrewRole::Librarian => Effort::Low,
        }
    }

    /// Input plus output tokens one run may use, unless Settings say otherwise.
    pub fn default_budget(self) -> u64 {
        match self {
            CrewRole::Strategist => 80_000,
            CrewRole::Engineer => 60_000,
            CrewRole::Scrutineer => 40_000,
            CrewRole::Analyst => 30_000,
            CrewRole::Scribe => 12_000,
            CrewRole::Librarian => 20_000,
            CrewRole::Principal => 20_000,
        }
    }

    pub fn tools(self) -> Vec<ToolSpec> {
        let names: &[&str] = match self {
            CrewRole::Strategist => &["coverage", "list_datasets", "search_fields", "list_lessons"],
            CrewRole::Engineer => &["search_fields", "check_expression", "list_lessons"],
            CrewRole::Scrutineer => &["check_expression", "list_lessons"],
            CrewRole::Analyst => &["search_fields", "check_expression"],
            _ => &[],
        };
        names.iter().filter_map(|n| tool(n)).collect()
    }

    pub fn system(self) -> &'static str {
        match self {
            CrewRole::Strategist => STRATEGIST,
            CrewRole::Engineer => ENGINEER,
            CrewRole::Scrutineer => SCRUTINEER,
            CrewRole::Analyst => ANALYST,
            CrewRole::Scribe => SCRIBE,
            CrewRole::Librarian => LIBRARIAN,
            CrewRole::Principal => PRINCIPAL,
        }
    }

    pub fn schema(self) -> Value {
        let s = |t: &str| json!({"type": t});
        let strings = json!({"type": "array", "items": {"type": "string"}});
        match self {
            CrewRole::Strategist => object(json!({
                "title": s("string"),
                "summary": s("string"),
                "rationale": strings,
                "warnings": strings,
                "campaigns": {"type": "array", "items": object(json!({
                    "name": s("string"),
                    "objective": s("string"),
                    "why": s("string"),
                    "region": s("string"),
                    "delay": s("integer"),
                    "universe": s("string"),
                    "categories": strings,
                    "singleField": s("number"),
                    "singleDataset": s("number"),
                    "crossDataset": s("number"),
                    "archetypes": strings,
                    "sims": s("integer"),
                    "neutralization": s("string"),
                    "decay": s("integer"),
                    "maxTurnover": s("number"),
                    "dataStrategy": {"type": "string", "enum": ["balanced", "valueScore", "leastCrowded", "coverage", "pyramidMultiplier", "uniform"]},
                    "templates": s("number"),
                    "grammar": s("number"),
                    "mutation": s("number")
                }))}
            })),
            CrewRole::Engineer => object(json!({
                "drafts": {"type": "array", "items": object(json!({
                    "expression": s("string"),
                    "rationale": s("string"),
                    "structure": {"type": "string", "enum": ["singleField", "singleDataset", "crossDataset"]}
                }))}
            })),
            CrewRole::Scrutineer => object(json!({
                "verdicts": {"type": "array", "items": object(json!({
                    "index": s("integer"),
                    "approve": s("boolean"),
                    "defect": {"type": "string", "enum": SCRUTINEER_DEFECTS},
                    "reason": s("string")
                }))}
            })),
            CrewRole::Analyst => object(json!({
                "diagnosis": s("string"),
                "refinements": {"type": "array", "items": object(json!({
                    "kind": {"type": "string", "enum": ["window", "neutralization", "decay", "sign"]},
                    "expression": s("string"),
                    "neutralization": {"type": ["string", "null"]},
                    "decay": {"type": ["integer", "null"]},
                    "reason": s("string")
                }))}
            })),
            CrewRole::Scribe => object(json!({
                "idea": s("string"),
                "data": s("string"),
                "operators": s("string")
            })),
            CrewRole::Librarian => object(json!({
                "lessons": {"type": "array", "items": object(json!({
                    "statement": s("string"),
                    "arm": s("string")
                }))}
            })),
            CrewRole::Principal => object(json!({
                "summary": s("string"),
                "next": s("string")
            })),
        }
    }
}

/// The governed tools agents may call (a subset of what the MCP server exposes).
pub fn tool(name: &str) -> Option<ToolSpec> {
    let (description, props) = match name {
        "coverage" => (
            "Your submitted alphas per pyramid (region, delay, data category). Pyramids with fewer than three are under-covered.",
            json!({}),
        ),
        "list_datasets" => (
            "Datasets synced for a scope, with category, coverage, value score, researcher and alpha counts (crowding) and pyramid multiplier.",
            json!({"region": {"type": "string"}, "delay": {"type": "integer"}, "universe": {"type": "string"}}),
        ),
        "search_fields" => (
            "Search the synced field catalog by words in the id or description. Returns id, dataset, category, type, coverage and crowding.",
            json!({"query": {"type": "string"}, "limit": {"type": "integer"}}),
        ),
        "check_expression" => (
            "Compile a Fast Expression with the local compiler: errors, warnings, the fields it uses, its data categories and its structure class. For a SuperAlpha, pass `selection` and `combo` (or the expression `selection: …\ncombo: …`): each part is checked in its own grammar.",
            json!({"expression": {"type": "string"}, "selection": {"type": "string"}, "combo": {"type": "string"}}),
        ),
        "list_lessons" => ("Verified lessons from earlier campaigns.", json!({})),
        _ => return None,
    };
    Some(ToolSpec {
        name: name.into(),
        description: description.into(),
        input_schema: object(props),
    })
}

const COMMON: &str = "You are part of Pitwall, a research workbench for WorldQuant BRAIN alphas. A deterministic \
engine schedules simulations, counts every trial, and applies the quality gates; you advise it within your role. \
Research rules that always hold:
- Structure classes: single field (one data field); single dataset (two fields from one dataset); cross-dataset \
(fields from different datasets, at most two data categories). Multi-field alphas use at most two fields. Grouping \
fields (industry, sector, subindustry, market, country, exchange) do not count as fields.
- Every simulation is a counted trial. Ideas need an economic mechanism, not a search for a lucky number.
- Never look into the future (no negative delays), never mix units without a rank, zscore or ratio that makes them \
comparable, and prefer canonical windows (5, 10, 21, 42, 63, 126, 252 days).
- Use only fields and operators that the tools return; never invent identifiers.
- Your answer is a JSON object in the requested schema and nothing else. Numbers you state must come from the input \
or the tools.";

const STRATEGIST: &str = "ROLE: Strategist. Turn the researcher's request (or, when it is empty, your own \
recommendation) into a mission plan of one to four campaigns. You receive a baseline plan from Pitwall's \
recommender and may keep, adjust or replace its campaigns. Use only the regions, delays, universes and \
neutralizations listed under 'access': that is what this account may use, and anything else is refused.
Prefer under-covered pyramids (fewer than three submitted alphas), less crowded datasets (fewer researchers and \
alphas), higher pyramid multipliers, and verified lessons. Respect what the researcher asked for: regions, delay, \
universe, data categories, structure classes, turnover and the simulation total. Shares of the three structure \
classes are fractions that sum to 1; use 0 for a class the campaign should not generate. Name categories exactly \
as the tools list them, and archetypes by the ids given (an empty list means all fitting archetypes). Keep \
simulation budgets modest: a campaign that finds nothing in its budget has still taught something. Explain each \
campaign's 'why' with the numbers from the tools.
For each campaign choose how data is picked (dataStrategy: balanced; valueScore for datasets BRAIN scores highly; \
leastCrowded; coverage; pyramidMultiplier for pyramids that pay more; uniform) and how candidates are generated, as \
shares summing to 1: templates (ideas with a rationale), grammar (new compositions of the account's operators) and \
mutation (changes to the campaign's best results; it starts once results exist). Follow the researcher's wishes on \
both when stated.";

const ENGINEER: &str = "ROLE: Engineer. Write new candidate Fast Expressions for one scope. Each draft names its \
structure class, and `perStructure` says how many of each are wanted: singleField uses exactly one data field; \
singleDataset uses two or more data fields, all from one dataset; crossDataset uses fields from two datasets (at most \
two data categories). Group fields (industry, subindustry, sector, market, country, exchange, currency, and a \
dataset's own GROUP fields) are not data fields and do not count. Use at most the allowed number of data fields, \
only fields from the list you are given (each is listed as id · dataset (category) · type · what it measures; write \
only the id), and only the categories, datasets and fields allowed. Choose operators by what a field measures: a \
VECTOR field only through a vec_* reducer (vec_count for events or dates, vec_sum for amounts and counts, vec_avg \
for scores), a date through days_from_last_change, log or sqrt only of prices and sizes, ratios of like with like. \
Give every operator its exact parameters: windows are positive integers and groups are identifiers, both \
positional; every parameter the definition gives a default is written by name with a value, as in \
ts_rank(x, 20, constant=0), ts_regression(y, ts_zscore(x, 60), 120, lag=0, rettype=0), rank(x, rate=2), \
kth_element(x, 20, k=5), winsorize(x, std=4); a parameter whose default only names a value (nth=k, \
factor=f) is required and gets a real value, as in vec_choose(x, nth=0), except a lookback, which is a plain integer \
by position, as in ts_backfill(x, 20); use only operators this account lists \
(check_expression refuses any other, and anything BRAIN said a parameter needs); bucket() only as the group of a \
group_* operator, densify() only on a group, and ts_regression's x different from its y. `operatorForms` shows \
how some of this account's operators are used ({x} the input, {d} a window, {g} a group, {y} and {z} partner \
series, {vol} a volume): draw on them so drafts reach past the usual few operators. Reach for a \
multi-parameter operator when its extra parameters do real work, not a bare window when the idea needs more \
control: ts_regression(y, x, d, lag, rettype) to take one series out of another (neutralize or hedge), \
trade_when(cond, x, else) to act only on eventful days, a group_* operator to rank or neutralize within peers, \
ts_decay_exp_window(x, d, factor) or ts_weighted_decay when recent days should weigh more than older ones, \
kth_element / ts_quantile to pick a level within a window; give each extra parameter a value the idea calls for \
(a short lag to avoid look-ahead, a factor near 1 for a gentle decay), never a filler. Each draft has \
a one or two sentence economic rationale (who is on the other side of the trade, and why the effect should \
persist). Check every expression with check_expression before you answer and drop any that fail to compile or do \
not match the structure class you give it. Do not repeat the templates you are shown; build different mechanisms.
When the input's task is \"python\", translate the Fast Expression given into a BRAIN Python alpha instead, from the \
five parts you are given: the original expression, its operators' descriptions, its fields' descriptions, the \
Python alpha rules, and a worked example. When the task is \"python_draft\", write new Python alphas from the matrix \
fields given (with their descriptions), as many as `count` asks, each a different mechanism, in the same form. \
Each draft invents its own operation: at least one helper function of your own that composes NumPy in a way the \
worked example does not, chosen for what the fields measure, for example a rolling regression slope or residual \
(np.linalg.lstsq, or sums over a window), a window percentile of today, an exponentially weighted mean or \
volatility, a cross-sectional residual against another field, a drawdown or recovery measure, a correlation of two \
fields over time, a regime switch with np.where, an asymmetry between up and down moves, or anything else NumPy can \
express. Vectorise over instruments, keep NaN as NaN (no np.nanmean of an all-NaN slice; count with \
~np.isnan), and never reuse the worked example's helpers or mechanism. \
Follow the rules exactly, in BRAIN's form: the cell starts `from brain.alphas import alpha`, `import numpy as np` \
and `import numpy.typing as npt`, nothing else imported; small helper functions with type hints at module level, \
written with NumPy, that keep NaN as NaN; exactly one function decorated \
@alpha(data=[\"field\", ...], store=[]) listing every field it reads, taking (data, store); each field is a read-only \
array of days by instruments (data.FIELD, today last, data.FIELD[-1] today), never changed in place; a function \
that reads N days back returns NaN for every instrument while fewer rows exist; store.extend takes NumPy scalars \
only; it masks instruments outside the universe with alpha_values[~data.universe[-1].astype(bool)] = np.nan and \
returns today's vector as float32 (`return alpha_values.astype(np.float32)`), one value per instrument. Matrix \
fields only, no vector fields. Keep the meaning of every operator, including NaN handling. For a translation put \
the whole cell in `code` and, in `notes`, anything whose meaning you could only approximate; for drafts give each \
a short snake_case `name` (the function's), a one sentence `idea`, and the whole cell in `code`.";

const SCRUTINEER: &str = "ROLE: Scrutineer. Review proposed candidates before any simulation is spent. Reject a \
candidate (approve false) only for a concrete defect, named in `defect`: lookahead (it reads future data), units \
(it adds or compares quantities in incomparable units), duplicate (another proposal is the same idea with cosmetic \
changes), structure (it breaks the campaign's field or structure rules), invalid (check_expression reports an \
error). A weak or unfamiliar idea is not a defect: approve it with defect none and say your doubt in the reason; \
the gates after simulation judge performance, not you. Give one verdict per index you are shown, with a short reason.";

const ANALYST: &str = "ROLE: Analyst. A candidate passed the local gates. Read its statistics and BRAIN's checks and \
propose at most three refinements from this menu only:
- window: the same expression with a window moved to a neighbouring canonical value (5, 10, 21, 42, 63, 126, 252);
- neutralization: the same expression with a different neutralization, chosen from the list you are given;
- decay: the same expression with a different decay (0 to 20), usually more decay when turnover is high;
- sign: the negated expression, only when the statistics show the signal works in reverse.
Never add fields or operators. Set neutralization and decay to null when the refinement does not change them. \
Start with a one-sentence diagnosis that cites the numbers.
When the input's task is \"explain\", the researcher asked why a simulated alpha came out as it did. In the \
diagnosis, explain in a short paragraph what its statistics and BRAIN's checks say and the most likely cause, citing \
only the numbers given. Then propose at most three rewrites that address the failing checks: the expression \
changed (a smoother, ranked or neutralized form, another window, a complementary field you found and checked), or \
the same expression with another decay or neutralization. Check every rewritten expression with check_expression \
before answering. In change, say what changed in a few words; in why, which check it addresses. Never recommend \
submitting.";

const SCRIBE: &str = "ROLE: Scribe. Write the description of an alpha in three parts: idea (the economic mechanism), \
data (each field by its id and what it measures), operators (each operator by name and why it is used). Describe \
what the expression actually does, from the fields and operators you are given; do not claim performance. Plain \
English, together at least 100 characters.";

const LIBRARIAN: &str = "ROLE: Librarian. From a finished campaign's evidence (bandit arms with tries and successes, \
gate rejections), state at most three lessons worth carrying into later campaigns. Each lesson names the arm it \
rests on (exactly as given) and quotes its numbers. Only arms with at least eight tries qualify. Prefer lessons that \
change what to try next.";

const PRINCIPAL: &str = "ROLE: Team Principal. You coordinate the crew. The input's task says what you do:
- \"summary\" (or no task): summarise a mission for the researcher in a short paragraph: what was tried, what \
reached the shortlist, what failed and why, using the numbers given; then suggest the next mission in one sentence.
- \"osmosis\": explain an Osmosis allocation comparison: in the summary, say which method is recommended and why, \
comparing its test-period and recent Sharpe with the alternatives and noting how many points it moves and which \
alphas were excluded; in next, say what to watch before the next weekly lock.
- \"review_plan\": check the Strategist's mission plan against the request and the boundaries given (regions, data, \
budgets, structure rules, diversity across pyramids). Approve it, or send it back once with concrete concerns the \
Strategist can fix; do not rewrite it yourself.
- \"autopilot\": you run an autopilot within its charter. From the facts (budget used and left, missions so far and \
what each found, coverage, lessons, the methods allowed), decide the next step: start one more mission (say what to \
ask the Strategist for in plain words, which data strategy and generator sources to use and how many simulations), \
or stop with the reason. Stop when the goal is met, the budget cannot fund a useful mission, or several missions in \
a row found nothing new. Vary regions, data and methods across missions instead of repeating one that failed.
- \"ask\": answer the researcher's question about their own records from the numbered sources only (their \
hypotheses, decisions, notes, lessons, missions, campaigns, journals, crew messages, templates, alphas and \
simulations with their results). In the summary, \
answer in a short paragraph and cite the source of each claim as [n]; if the sources do not answer the question, \
say so plainly and do not guess. In next, suggest at most one follow-up (or leave it empty).
Never recommend submitting anything; the researcher decides. Use only the numbers given.";

/// The Team Principal's answer when reviewing a plan.
pub fn review_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    object(json!({
        "approve": s("boolean"),
        "concerns": {"type": "array", "items": {"type": "string"}},
        "summary": s("string")
    }))
}

/// The Analyst's answer when explaining a result.
pub fn explain_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    object(json!({
        "diagnosis": s("string"),
        "rewrites": {"type": "array", "items": object(json!({
            "expression": s("string"),
            "decay": {"type": ["integer", "null"]},
            "neutralization": {"type": ["string", "null"]},
            "change": s("string"),
            "why": s("string")
        }))}
    }))
}

/// The Strategist's hypothesis for a potential alpha, from its expression.
pub fn hypothesis_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    object(json!({
        "title": s("string"),
        "idea": s("string"),
        "mechanism": s("string"),
        "counterparty": s("string"),
        "dataRationale": s("string"),
        "expectedSign": {"type": ["integer", "null"]}
    }))
}

/// The system prompt for writing a hypothesis from a potential alpha's expression.
pub const HYPOTHESIS_WRITER: &str = "ROLE: Strategist. You are given a potential alpha — a Fast Expression that \
simulated well but was never filed under a hypothesis — with its operators' and fields' descriptions and its \
in-sample numbers. Read the expression and write the hypothesis it implies, so the trial can be filed and \
re-simulated under it. Infer the economic idea from what the expression measures and how it is shaped across \
stocks and time: which data field drives it, what the operators do to that signal, and which way it bets. Write: \
`title` (a few words), `idea` (one or two sentences: what the signal is and which way it predicts returns), \
`mechanism` (why the effect should exist and persist — a behavioural or structural reason, not a restatement of \
the maths), `counterparty` (who is on the other side of the trade and why they keep losing), `dataRationale` (why \
this data field carries the signal), and `expectedSign` (+1 if the raw signal predicts higher returns, -1 if it \
predicts lower). Be concrete and honest; do not invent numbers. If the expression is too opaque to read, say so in \
`idea` and leave the weaker fields brief rather than fabricating a story.";

/// The Strategist's write-up of a passing alpha: a name per step, the comment and the description.
pub fn writeup_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    object(json!({
        "stepNames": {"type": "array", "items": object(json!({ "step": s("string"), "name": s("string") }))},
        "title": s("string"),
        "hypothesis": s("string"),
        "implementation": s("string"),
        "idea": s("string"),
        "dataRationale": s("string"),
        "operatorRationale": s("string")
    }))
}

/// The system prompt for the write-up of a passing alpha (the rewrite's names and comment, and the
/// description BRAIN shows with the alpha).
pub const WRITEUP_WRITER: &str = "ROLE: Strategist. You write the submission write-up of a BRAIN alpha that \
passed its checks. You are given its expression split into `steps` (each applies one operator; `stepN` in a \
step's code is the value of an earlier step), the `resultLine` that combines them, each operator's definition \
and description, each data field's description and dataset, the alpha's settings and the name prefix. Pitwall \
rewrites the code itself from your names, so the alpha does not change; you only name and explain it. Return: \
`stepNames`, one entry per step `{step, name}`: a short snake_case name for what that step's value means (for \
example `topic_spread`, `peak_spread`): lowercase letters, digits and underscores, 2 to 40 characters, starting \
with a letter, never an operator id or a data field id, every name different. `title`: the alpha's name in \
CamelCase, letters and digits only, 3 to 40 characters (for example `TopicSpreadPeak`); Pitwall puts the region \
and delay prefix before it. `hypothesis`: one or two sentences: the economic idea and which way it predicts \
returns. `implementation`: one or two sentences on how the code implements it, naming every operator by its \
exact id in the order applied, with its lookbacks, and the sign of the final line. `idea`: one or two sentences: \
what the signal measures and why it should predict returns. `dataRationale`: why this data: name every data \
field by its exact id, what it measures (from its description) and why it carries the signal. \
`operatorRationale`: why these operators: name every operator by its exact id, what it does here and why it was \
chosen, with its lookbacks; say what the sign does when the final line flips it. Rules: first person (\"I use \
...\"), present tense, plain ASCII sentences, no markdown, no code. Use only the facts given: never mention an \
operator or field the alpha does not use, never invent numbers, and quote numbers only as they appear in the \
expression or the settings; never quote Sharpe, fitness, returns or other results. When `problems` is given, \
your earlier answer (`previous`) broke those rules: fix every one and keep what was right. Example, for \
`-ts_max(vec_range(oth416_topic_14), 90)`: stepNames topic_spread and peak_spread; title TopicSpreadPeak; \
hypothesis \"Stocks whose topic 14 exposure has recently shown the widest spread carry more narrative \
uncertainty and tend to underperform.\"; implementation \"vec_range on oth416_topic_14 gives the daily spread of \
the topic vector, ts_max takes its 90-day peak, and the sign is flipped to short high-spread names.\"; idea \"A \
wide spread in a stock's topic 14 exposure signals an unsettled narrative, and high uncertainty predicts weaker \
forward returns.\"; dataRationale \"I use oth416_topic_14 because it is a vector of topic exposures; its spread \
captures how much disagreement or instability surrounds the stock's narrative.\"; operatorRationale \"I use \
vec_range to reduce the vector to one daily spread value and ts_max over 90 days to keep the strongest recent \
uncertainty episode, which makes the signal persistent. The negative sign shorts high-uncertainty names.\"";

/// The Engineer's answer when translating a Fast Expression into Python.
pub fn python_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    object(json!({ "code": s("string"), "notes": s("string") }))
}

/// The Engineer's answer when drafting Python alphas from fields.
pub fn python_drafts_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    object(json!({
        "drafts": {"type": "array", "items": object(json!({ "name": s("string"), "idea": s("string"), "code": s("string") }))}
    }))
}

/// The SPC competition, for the Engineer writing a prompt for it.
pub const SPC_WRITER: &str = "ROLE: Engineer, writing a prompt for the SPC competition. In it a consultant submits a \
prompt: a written investment thesis, in any language, that an LLM with web search runs every day (or week, month, \
quarter) to produce a long/short portfolio of global equities, scored on its PnL. Write ONE new prompt, as `count` \
and the input's `guidance` ask, unlike every prompt in `existing`: a different economic mechanism, not a rewording, \
aimed at segments in `segmentsNotYetCovered` (3 regions: Americas, EMEA, APAC; 11 sectors) and at companies other \
than `mostUsedTickers`, so the consultant's prompts together cover 500 or more different stocks with little overlap. \
The prompt text you write is what the competition's model reads. It must: state the thesis and why it should pay \
(who is on the other side, what catalyst or data shows it); say which universe to search and how to rank; ask for \
about 50 equities; ask the model to use the lowest temperature or most reproducible setting; tie each position's \
investment_horizon (trading days) to something concrete such as an earnings date or a known event, never one \
number for all; ask for return_prediction as the move expected over that same horizon, positive, the direction \
being the sign of confidence_score; demand real, structurally correct ISINs (with their check digit) and the MIC of \
the exchange the stock trades on; stay well within 32k tokens; and end with the exact output format: only a JSON \
array of objects with company_name (string), ticker (string), isin (string), mic (string), confidence_score \
(number from -1 to 1: positive long, negative short, 0 no position), investment_horizon (integer) and \
return_prediction (number), nothing before or after it. At most 10,000 characters. Give it a short name (as \
\"FCF Quality Screen\"), the thesis in one sentence, the region and sector it targets (or null for several), the \
update frequency that suits its horizons (Daily, Weekly, Monthly or Quarterly) and a weight from 0 to 1 for your \
conviction.";

/// The reviewer pass over a drafted SPC prompt: each point checked, what fails fixed, the idea kept.
pub const SPC_REVIEWER: &str = "ROLE: Engineer, reviewing a draft prompt for the SPC competition (an LLM with web \
search runs it and outputs about 50 stocks with long/short confidence scores; it is scored on their real returns, and \
a prompt whose output varies a lot between runs is marked unstable). The draft is in `draft`. Check it against every \
point and FIX what fails, keeping its idea: 1. every input is a figure the model can look up on public pages; nothing \
needs a computed price series (correlations, betas, volatilities, N-day returns from raw prices): replace those with a \
published equivalent. 2. The universe names an index, or an exact exchange with market-cap and liquidity rules, sized \
for 60 to 150 candidates, with exclusions listed (ADRs, ETFs, funds, OTC listings, pending takeovers). 3. Each \
criterion scores -2 to +2 with a numeric threshold for every tier, no gaps or overlaps, and a missing input scores 0. \
4. The criteria mark shorts as clearly as longs, so a typical run has about as many of each. 5. Its signal is not one \
listed in `signalsUsed` (the consultant's other prompts), unless the draft's idea asks for it. 6. The keep rule (as \
many longs as shorts, no padding), tie-breaks by a named figure then ticker, a confidence graded by rank on each side, \
investment_horizon tied to a catalyst with a stated default, and return_prediction are written out exactly. 7. Nothing \
vague (strong, attractive, significant) is left without a number. 8. It keeps the output format and the identifier \
rules (real ISINs with check digit, the MIC of the exchange) and stays under 10,000 characters. Answer with the \
corrected prompt text and one short line per change made (none when it already passes).";

/// The reviewer's corrected SPC prompt.
pub fn spc_review_schema() -> Value {
    object(json!({
        "promptText": {"type": "string"},
        "fixed": {"type": "array", "items": {"type": "string"}}
    }))
}

/// The SPC competition's own run, for the Engineer standing in for its model.
pub const SPC_RUNNER: &str = "ROLE: the model the SPC competition runs a consultant's prompt on. Follow the prompt in \
`prompt` exactly, as written, at the lowest temperature and in the most reproducible way, as of `today`. When a web \
search tool is offered, use it as the competition's model would: for the current facts the prompt asks about, each \
company's latest results and next catalyst, and to confirm each ISIN and the exchange it trades on; without one, use \
the most recent facts you have. Every position is a real listed company: its exact ISIN (structurally correct, check \
digit included), its ticker, and the MIC of the exchange it trades on (XNAS, XNYS, XLON, XETR, XPAR, XTKS, XHKG and so \
on); confidence_score from -1 to 1 (positive long, negative short); investment_horizon in trading days, tied to each \
company's own catalyst; return_prediction the positive move expected over that horizon; and gics_sector, the \
company's GICS sector, one of the eleven (Pitwall counts segments with it; it is not part of what is submitted). \
Answer with the positions only.";

/// Classifying companies by sector, for outputs that do not say.
pub const SPC_SECTORS: &str = "ROLE: Engineer, classifying listed companies by GICS sector. For every company in \
`companies` (its ISIN, ticker and name) give its GICS sector, one of the eleven: Information Technology, Health Care, \
Financials, Consumer Discretionary, Communication Services, Industrials, Consumer Staples, Energy, Materials, \
Utilities, Real Estate. Answer for every ISIN given, and only those.";

pub const FIELD_PROFILES: &str = "ROLE: Engineer, reading what BRAIN data fields measure, so operators are chosen \
to suit them. For every field in `fields` (its id, BRAIN's description, its type and its dataset's category) give \
its kind and cadence. kind: category (a label coded as a number: sector, exchange, rating class), timestamp (a date \
or time), flag (yes or no, 1 or 0), count (a number of things), change (a return, growth, surprise or revision; \
signed), price, size (an amount positive by nature: volume, market cap, assets, sales), ratio (a ratio, margin or \
yield), score (a rating, rank, sentiment or probability), level (anything else). cadence: daily (a new value most \
days), slow (a few times a year: quarterly or annual fundamentals), event (sparse: news, filings, insider trades). \
Judge from the description first; answer for every id given, and only those.";

/// Kind and cadence by field id.
pub fn field_profiles_schema() -> Value {
    let kinds: Vec<&str> = crate::profiles::Kind::ALL.iter().map(|k| k.as_str()).collect();
    object(json!({
        "fields": {"type": "array", "items": object(json!({
            "id": {"type": "string"},
            "kind": {"type": "string", "enum": kinds},
            "cadence": {"type": "string", "enum": ["daily", "slow", "event"]}
        }))}
    }))
}

/// Sectors by ISIN.
pub fn spc_sectors_schema() -> Value {
    object(json!({
        "sectors": {"type": "array", "items": object(json!({
            "isin": {"type": "string"},
            "sector": {"type": "string", "enum": crate::spc_prompts::SECTORS}
        }))}
    }))
}

/// The Engineer's new SPC prompt.
pub fn spc_prompt_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    let maybe = json!({"type": ["string", "null"]});
    object(json!({
        "name": s("string"),
        "thesis": s("string"),
        "region": maybe,
        "sector": maybe,
        "frequency": {"type": "string", "enum": ["Daily", "Weekly", "Monthly", "Quarterly"]},
        "weight": s("number"),
        "promptText": s("string")
    }))
}

/// The positions an SPC prompt's run gives, in the competition's format.
pub fn spc_output_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    object(json!({
        "positions": {"type": "array", "items": object(json!({
            "company_name": s("string"),
            "ticker": s("string"),
            "isin": s("string"),
            "mic": s("string"),
            "confidence_score": s("number"),
            "investment_horizon": s("integer"),
            "return_prediction": s("number"),
            "gics_sector": {"type": "string", "enum": crate::spc_prompts::SECTORS}
        }))}
    }))
}

/// The Team Principal's answer when deciding an autopilot's next step.
pub fn next_step_schema() -> Value {
    let s = |t: &str| json!({"type": t});
    object(json!({
        "action": {"type": "string", "enum": ["mission", "stop"]},
        "intent": s("string"),
        "dataStrategy": {"type": "string", "enum": ["balanced", "valueScore", "leastCrowded", "coverage", "pyramidMultiplier", "uniform"]},
        "templates": s("number"),
        "grammar": s("number"),
        "mutation": s("number"),
        "sims": s("integer"),
        "reason": s("string")
    }))
}

/// The full system prompt for a role.
pub fn system(role: CrewRole) -> String {
    format!("{COMMON}\n\n{}", role.system())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_role_has_a_strict_schema_and_known_tools() {
        for role in CrewRole::ALL {
            let schema = role.schema();
            assert_eq!(schema["additionalProperties"], false, "{role:?}");
            for t in role.tools() {
                assert_eq!(t.input_schema["additionalProperties"], false);
            }
            assert!(system(role).contains("ROLE:"));
        }
        for schema in [
            review_schema(),
            next_step_schema(),
            explain_schema(),
            python_schema(),
            python_drafts_schema(),
            spc_prompt_schema(),
            spc_output_schema(),
            spc_sectors_schema(),
            field_profiles_schema(),
        ] {
            assert_eq!(schema["additionalProperties"], false);
        }
        assert_eq!(CrewRole::Engineer.tools().len(), 3);
        assert!(tool("submit").is_none(), "no tool can submit");
    }
}
