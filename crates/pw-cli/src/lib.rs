//! The `pitwall` command line.
//!
//! It shares the desktop app's session (OS credential store plus `session/profile.json`) and its
//! account database, so signing in once in either is enough. Everything that touches BRAIN or the
//! account database requires an active session. The `fx` tools are the exception: they read only the
//! text you give them, so they work offline and signed out (handy in a pre-commit hook).

mod account;
mod advisor;
mod agents;
mod alphas;
mod backup;
mod catalog;
mod doctor;
mod export;
mod fx;
mod ledger;
mod license;
mod osmosis;
mod pool;
mod probe;
mod py;
mod race;
mod research;
mod runs;
mod superalpha;
mod sync;
mod templates;
mod tools;

pub use pw_store::paths;

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;

use clap::{Args, Parser, Subcommand};
use pw_brain::{BrainClient, Observer, Observers};
use pw_governor::{Governor, GovernorConfig};
use pw_session::secrets::SecretStore;
use pw_session::{SessionConfig, SessionManager, SessionState};
use pw_store::Store;
use pw_store::catalog::ScopeKey;
use pw_store::oplog::ApiCallBuffer;
use serde_json::Value;

#[derive(Debug, Parser)]
#[command(
    name = "pitwall",
    version,
    about = "Pitwall: research tools for WorldQuant BRAIN"
)]
pub struct Cli {
    /// Machine-readable JSON output.
    #[arg(long, global = true)]
    pub json: bool,
    /// Data directory (default: $PITWALL_HOME, else where `pitwall data move` put it, else the OS
    /// app-data directory).
    #[arg(long, global = true, env = "PITWALL_HOME")]
    pub home: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Sign in to BRAIN. The session is shared with the desktop app.
    Login(LoginArgs),
    /// Sign out and remove the stored session.
    Logout {
        /// Also forget the email address.
        #[arg(long)]
        forget: bool,
    },
    /// Session and local database status (no network).
    Status,
    /// Ask BRAIN who you are signed in as.
    Whoami,
    /// Simulations left today, as last reported by BRAIN.
    Quota,
    /// Check this machine: data folder, OS keychain, network to BRAIN, session and database.
    Doctor,
    /// Read-only API discovery: writes a shareable report (no token, email, code or alpha IDs).
    Probe {
        /// Where to write the report (default: probe-report.json in the data folder).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Your alphas: mirror them locally, then filter offline.
    #[command(subcommand)]
    Alphas(AlphasCommand),
    /// Operators, datasets and data fields.
    #[command(subcommand)]
    Catalog(CatalogCommand),
    /// Keep the local database in step with BRAIN: access, catalog, alphas and PnL, as resumable
    /// jobs (the same ones the desktop app's Data screen runs).
    #[command(subcommand)]
    Sync(SyncCommand),
    /// Fast Expression tools. Offline; no sign-in needed.
    #[command(subcommand)]
    Fx(FxCommand),
    /// Python alphas: drafted from matrix fields or compiled from Fast Expressions with the operator
    /// kit, BRAIN's rules checked, a run on synthetic data with your own Python and NumPy, and
    /// research batches simulated one each (`py research`).
    #[command(subcommand)]
    Py(PyCommand),
    /// Missions: say what you want (or let Pitwall recommend), review the plan, start it.
    #[command(subcommand)]
    Mission(MissionCommand),
    /// Campaigns: the funnel, candidates, dossiers and journal of each run.
    #[command(subcommand)]
    Campaign(CampaignCommand),
    /// Long-running work: list, pause, resume, retry, cancel or delete.
    #[command(subcommand)]
    Task(TaskCommand),
    /// Run queued campaigns in the foreground until they finish or wait (Ctrl-C pauses safely).
    Run,
    /// Templates (archetypes): the library with its record, filling one with data you or Pitwall
    /// choose, running the instances, and saving any expression as a template.
    #[command(subcommand, visible_alias = "template")]
    Archetype(ArchetypeCommand),
    /// What campaigns taught: proposed, verified and retired lessons.
    #[command(subcommand)]
    Lesson(LessonCommand),
    /// The research ledger: hypotheses written before simulating, sealed, decided, with their trials
    /// and how much of their best Sharpe survives the search.
    #[command(subcommand)]
    Hypothesis(HypothesisCommand),
    /// The rulebook: BRAIN's thresholds, region rules and settings priors with their sources, your
    /// edits, and the entries BRAIN's own checks contradict.
    #[command(subcommand)]
    Rulebook(RulebookCommand),
    /// The settings advisor: a Setup Sheet for a dataset in a scope, every recommendation with its
    /// basis. `--run` queues its experiment (at most 8 simulations, once).
    Advisor {
        dataset: String,
        #[command(flatten)]
        scope: ScopeArgs,
        #[arg(long)]
        run: bool,
    },
    /// AI settings, providers, models, keys, role routing, charters and the transmission log.
    #[command(subcommand)]
    Ai(AiCommand),
    /// The crew's message board: what the agents told each other, and your notes to them.
    #[command(subcommand)]
    Crew(CrewCommand),
    /// Research that runs itself within a charter you set: one mission after another until the
    /// goal, a budget or a stop rule ends it. Nothing is ever submitted.
    #[command(subcommand)]
    Autopilot(AutopilotCommand),
    /// Research agents: a Scout reads papers and pages online, a Strategist pre-registers
    /// hypotheses, an Engineer drafts and queues simulations within the run's budget, an Analyst
    /// judges them, a Scribe writes the report. Nothing is ever submitted.
    #[command(subcommand)]
    Research(ResearchCommand),
    /// Osmosis allocation: compare every method, keep plans, apply with a dry run first.
    #[command(subcommand)]
    Osmosis(OsmosisCommand),
    /// The Operator Ladder: fields through every operator the account has (rung 0), judged by
    /// fitness then Sharpe, and the best wrapped by every operator again, rung by rung.
    #[cfg(not(locked_ladder))]
    #[command(subcommand)]
    Ladder(LadderCommand),
    /// Fields worth researching: the untapped ones (few researchers, good coverage and history,
    /// ranked by your record), and your record itself, per market.
    #[command(subcommand)]
    Fields(FieldsCommand),
    /// The Power Pool picker: your alphas that clear its marks, least correlated with each other
    /// first. Nothing is submitted.
    Powerpool(PowerPoolArgs),
    /// Serve Pitwall's governed tools to an AI agent over MCP (stdio). Sign in first.
    Mcp,
    /// Simulate an expression with settings from your account's own options (see `pitwall sync access`).
    Simulate(SimulateArgs),
    /// Your pool as a whole: clusters of correlated alphas, pyramids and the Genius figures, and
    /// the combo lab (your alphas combined by SuperAlpha-like weightings on their daily PnL).
    #[command(subcommand)]
    Pool(PoolCommand),
    /// Ask your records: the hypotheses, decisions, notes, lessons, missions, campaigns, journals,
    /// crew messages and templates that match, best first. With --ai the Team Principal also
    /// answers, citing them (only when your AI settings allow it).
    Ask {
        /// Words or a question.
        #[arg(required = true, num_args = 1..)]
        question: Vec<String>,
        #[arg(long)]
        ai: bool,
        #[arg(long, default_value_t = 10)]
        limit: u32,
    },
    /// Your records as CSV, JSON or JSON lines: alphas with metrics, trials with results,
    /// hypotheses, decisions, daily PnL. To standard output, or a file with --out.
    Export(ExportArgs),
    /// A completion script for your shell, e.g. `pitwall completions bash > ~/.local/share/bash-completion/completions/pitwall`.
    Completions { shell: clap_complete::Shell },
    /// The tag every alpha Pitwall simulates gets on BRAIN (`pitwall_<handle>`): show it, choose
    /// the handle, or turn tagging off and on.
    Tag {
        /// Use this handle from now on (2 to 12 lowercase letters, digits or _).
        #[arg(long)]
        handle: Option<String>,
        /// Stop tagging new alphas.
        #[arg(long, conflicts_with = "on")]
        off: bool,
        /// Tag new alphas again.
        #[arg(long)]
        on: bool,
        /// Tag with plain `pitwall`.
        #[arg(long, conflicts_with_all = ["custom", "handle_tag"])]
        plain: bool,
        /// Tag with `pitwall_<handle>` (the default).
        #[arg(long = "handle-tag")]
        handle_tag: bool,
        /// Tag with your own tags (comma-separated, up to five).
        #[arg(long, value_delimiter = ',')]
        custom: Vec<String>,
    },
    /// Backups of your account's database: take one (safe while the app runs), list them, restore
    /// one (the current state is backed up first, so a restore can be undone).
    #[command(subcommand)]
    Backup(BackupCommand),
    /// Licences: who may use the desktop app. Make your signing key once, then issue a licence
    /// to each BRAIN account you allow. No sign-in needed.
    #[command(subcommand)]
    License(LicenseCommand),
    /// The data folder: move it, or remove an account's data for good.
    #[command(subcommand)]
    Data(DataCommand),
    /// The SuperAlpha lab, as ACE Studio runs it: expand selection templates, ask BRAIN how many of
    /// your alphas each selection picks, and simulate selections × combos × universes ×
    /// neutralizations (one at a time, at most three at once).
    #[command(subcommand)]
    Super(SuperCommand),
    /// Every call Pitwall made and what came back: BRAIN's (endpoint, status, its message for an
    /// error) and each AI provider's (feature, model, tokens, the start of the answer or why it
    /// failed), newest first.
    Log {
        /// `brain`, `ai` (every AI provider) or a provider's id; all when left out.
        #[arg(long)]
        source: Option<String>,
        /// Only calls that failed.
        #[arg(long)]
        failures: bool,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Your simulations and the campaigns': queued, with BRAIN, done; cancel what is not sent yet.
    Queue {
        /// Cancel this job (only before it reaches BRAIN).
        #[arg(long)]
        cancel: Option<String>,
        /// Cancel every simulation not yet sent (all but campaigns', which are paused or stopped
        /// with their campaign), or only those from `--source`.
        #[arg(long, conflicts_with = "cancel")]
        cancel_all: bool,
        /// With `--cancel-all`: workbench, invent, templates, superalpha, campaign or checks.
        #[arg(long, requires = "cancel_all")]
        source: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
        /// How many requests may be with BRAIN at once, 1 to 8 (default 4). One setting for
        /// everything: the Workbench, campaigns and the autopilot. BRAIN gives your account 8 in
        /// all, shared with the website.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=8))]
        concurrency: Option<u32>,
        /// SuperAlphas at once, 1 to 3.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=3))]
        super_limit: Option<u32>,
        /// Region-agnostic alphas at once, 1 to 2.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=2))]
        agnostic_limit: Option<u32>,
        /// Campaigns simulating at once, 1 to 4 (with 1 they take turns).
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=4))]
        lanes: Option<u32>,
        /// Let the autopilot tune the concurrency setting (true or false).
        #[arg(long)]
        agents_tune: Option<bool>,
        /// Simulations per batch, 1 to 10 (one BRAIN multi-simulation; each batch takes one of
        /// the requests at once).
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=10))]
        batch_size: Option<u32>,
        /// Announce a finished batch only when an alpha in it has an absolute Sharpe above this
        /// (1.25 unless changed).
        #[arg(long)]
        notice_sharpe: Option<f64>,
        /// Give failed jobs another go: results BRAIN already has are read again at no cost;
        /// requests BRAIN refused are sent again with fitted settings.
        #[arg(long)]
        retry: bool,
        /// Follow the queue: shown again every few seconds until Ctrl-C (watching changes nothing).
        #[arg(long)]
        watch: bool,
        /// Seconds between views with `--watch`.
        #[arg(long, default_value_t = 2, requires = "watch")]
        every: u64,
        /// With `--watch`: stop once nothing is queued or with BRAIN.
        #[arg(long, requires = "watch")]
        until_empty: bool,
    },
    /// The submit review for an alpha (checks, self- and production correlation, merged
    /// performance); `--yes` then submits it.
    Submit {
        alpha_id: String,
        /// Fetch every review step from BRAIN first.
        #[arg(long)]
        fetch: bool,
        /// Submit when the review is complete and clean. Nothing is ever submitted without it.
        #[arg(long)]
        yes: bool,
        /// Accept a checklist item as it is: `item=reason` (for example `deflated=the family is
        /// one idea tried three ways`). Kept for good. BRAIN's own checks cannot be waived.
        #[arg(long = "waive", value_name = "ITEM=REASON")]
        waive: Vec<String>,
    },
    /// Robustness instruments for an alpha: plateau, ablation, neutralization, universe, decay and
    /// truncation ladders, the rank test, delay and region transfer, with what each costs, and the
    /// free checks from stored data (stability, PnL concentration, time under water, rolling
    /// Sharpe, costs, breadth, live correlation, selection luck). `--run` queues the instruments.
    Robustness {
        alpha_id: String,
        /// Instruments to run (`plateau`, `ablation`, `neutralization`, `universe`, `decay`,
        /// `truncation`, `rank`, `delay`, `region`, or `all`). Results that exist are reused at no cost.
        #[arg(long, value_delimiter = ',')]
        run: Vec<String>,
    },
}

#[derive(Debug, Clone, Args)]
pub struct SimulateArgs {
    /// File with the expression; `-` or nothing reads standard input. Not read for a SuperAlpha.
    pub file: Option<PathBuf>,
    /// Simulate a SuperAlpha with this selection expression (needs `--combo`); SuperAlpha settings
    /// such as `selectionLimit` come from what BRAIN offers the account for that type.
    #[arg(long, requires = "combo")]
    pub selection: Option<String>,
    /// The SuperAlpha combo expression (needs `--selection`).
    #[arg(long, requires = "selection")]
    pub combo: Option<String>,
    #[command(flatten)]
    pub scope: ScopeArgs,
    /// Any other setting as name=value, for example `neutralization=SECTOR` or `decay=4`.
    /// Repeatable; names and values are those BRAIN offers this account.
    #[arg(long = "set", value_name = "NAME=VALUE")]
    pub set: Vec<String>,
    #[arg(long)]
    pub label: Option<String>,
    /// Also simulate plateau variants (each window moved to its neighbours).
    #[arg(long)]
    pub variants: bool,
    /// Spend a simulation even if the same request was simulated before.
    #[arg(long)]
    pub again: bool,
    /// File the simulation under this hypothesis (its trials and budget).
    #[arg(long)]
    pub hypothesis: Option<String>,
    /// Only check: print the pre-flight and exit.
    #[arg(long)]
    pub dry_run: bool,
    /// Wait for the results here (otherwise the desktop app or `pitwall queue` follows them).
    #[arg(long)]
    pub wait: bool,
}

#[derive(Debug, Clone, Args)]
pub struct OsmosisArgs {
    #[command(flatten)]
    pub scope: ScopeArgs,
    /// Largest share of the scope's points that may move this week.
    #[arg(long, default_value_t = 0.5)]
    pub max_change: f64,
    /// Largest share one alpha may get.
    #[arg(long, default_value_t = 0.3)]
    pub max_weight: f64,
    /// Do not prune alphas that draw down together.
    #[arg(long)]
    pub no_prune: bool,
    /// Allocate to the scope's SuperAlphas too (by default regular alphas only).
    #[arg(long)]
    pub include_super: bool,
    /// At most this many alphas get points (the ones the method weights most; never fewer than
    /// ten). Default: every alpha that passes the filters.
    #[arg(long, value_name = "N")]
    pub alphas: Option<usize>,
    /// The tiered pick: only this many alphas get points, out-of-sample quality first, then
    /// in-sample, then the rest.
    #[arg(long, value_name = "N")]
    pub pick: Option<usize>,
    /// The correlation cap: no two alphas whose daily PnL correlates more than this.
    #[arg(long, value_name = "RHO")]
    pub max_correlation: Option<f64>,
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    /// alphas, trials, hypotheses, decisions or pnl.
    pub what: String,
    /// csv, json or jsonl.
    #[arg(long, default_value = "csv")]
    pub format: String,
    /// Write to this file instead of standard output.
    #[arg(long)]
    pub out: Option<PathBuf>,
    #[arg(long)]
    pub region: Option<String>,
    #[arg(long)]
    pub delay: Option<i64>,
    /// Alpha status (ACTIVE, UNSUBMITTED, DECOMMISSIONED…).
    #[arg(long)]
    pub status: Option<String>,
    /// Trials and decisions of this hypothesis.
    #[arg(long)]
    pub hypothesis: Option<String>,
    /// PnL of these alphas only (repeatable).
    #[arg(long = "alpha")]
    pub alphas: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum LicenseCommand {
    /// Make your signing key (once) and print the public key the app is built with.
    Keygen {
        /// Where to write the private key (default: license-signing.key in the data folder).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Print the public key of your signing key.
    Pubkey {
        #[arg(long)]
        key: Option<PathBuf>,
    },
    /// Issue a licence to one BRAIN account (the user id the app shows before it has a licence).
    Issue {
        /// Their BRAIN user id.
        #[arg(long)]
        user: String,
        /// Who it is for, for your records.
        #[arg(long)]
        name: String,
        /// Days until it expires (default 365).
        #[arg(long, conflicts_with = "never")]
        days: Option<u32>,
        /// Never expires.
        #[arg(long)]
        never: bool,
        /// Your signing key (default: license-signing.key in the data folder).
        #[arg(long)]
        key: Option<PathBuf>,
    },
    /// Check a licence: its signature, and with --user, the account and the date.
    Verify {
        /// The licence text (else --file, else standard input).
        text: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        user: Option<String>,
        /// The public key to check against (default: the one of your signing key).
        #[arg(long)]
        pubkey: Option<String>,
        #[arg(long)]
        key: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum BackupCommand {
    /// A consistent copy of the account database, kept in its `backups` folder.
    Create,
    /// The backups kept, newest first.
    List,
    /// Replace the records with a backup's (a name from `pitwall backup list`). Without --yes it
    /// only says what would happen.
    Restore {
        name: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum DataCommand {
    /// Copy the data folder to an empty or new folder (databases as consistent snapshots) and use
    /// it from the next start; the old copy stays until you remove it. Stop the app first. Without
    /// --yes it only says what would happen.
    Move {
        to: PathBuf,
        #[arg(long)]
        yes: bool,
    },
    /// Remove the signed-in account's data from this computer for good: its database, backups,
    /// remembered sign-in and password. Your alphas on BRAIN are not touched. Needs the account id
    /// typed after --confirm.
    Wipe {
        #[arg(long)]
        confirm: Option<String>,
    },
    /// Start the signed-in account over as on a new system: every task stopped, every record
    /// removed (alphas, research, campaigns, templates, the catalog, settings) and every backup
    /// and export deleted. It cannot be undone. You stay signed in; AI providers and their keys
    /// stay unless `--forget-ai`. Needs `--confirm RESET`.
    Reset {
        #[arg(long)]
        confirm: Option<String>,
        /// Also remove the AI providers' settings and their keys from the OS keychain.
        #[arg(long)]
        forget_ai: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum PoolCommand {
    /// Your alphas clustered by the correlation of their daily PnL; crowded corners named.
    Map {
        #[arg(long)]
        region: Option<String>,
        #[arg(long)]
        delay: Option<u8>,
        /// Alphas whose average correlation is at least this join one cluster.
        #[arg(long, default_value_t = 0.5)]
        threshold: f64,
        /// The best this many alphas by Sharpe.
        #[arg(long, default_value_t = 60)]
        limit: usize,
        /// Unsubmitted alphas too.
        #[arg(long)]
        all: bool,
    },
    /// Pyramids (region × delay × data category), this quarter's Genius figures and the pyramids
    /// you may use but have not touched.
    Pyramids,
    /// The Genius figures kept once a day, newest first, with what moved.
    Genius {
        #[arg(long, default_value_t = 14)]
        days: u32,
    },
    /// Process control: each live alpha's weekly PnL since submission charted against its
    /// in-sample weeks (3σ, 2 of 3 beyond 2σ, eight below the centre, EWMA, CUSUM), most urgent
    /// first. Needs daily PnL (`pitwall sync pnl`).
    Control {
        /// Only this alpha, with its signals and recent weeks.
        alpha: Option<String>,
    },
    /// Where your research has gone: simulations and good results per pyramid over the last days,
    /// beside live alphas and this quarter's; gaps (open, little research) and active pyramids.
    Coverage {
        #[arg(long, default_value_t = 90)]
        days: u32,
    },
    /// Combine your submitted alphas in a region and delay by every weighting on their daily PnL.
    Combo {
        #[arg(long)]
        region: String,
        #[arg(long)]
        delay: u8,
        /// Only alphas using this data category.
        #[arg(long)]
        category: Option<String>,
        /// These alphas (repeatable); otherwise the best --top by Sharpe.
        #[arg(long = "alpha")]
        alphas: Vec<String>,
        #[arg(long, default_value_t = 20)]
        top: usize,
        /// Trading days to combine over.
        #[arg(long, default_value_t = 504)]
        window: usize,
        /// Each alpha counts only from its out-of-sample start, as a SuperAlpha component does.
        #[arg(long)]
        os_only: bool,
    },
}

#[derive(Debug, Clone, Args)]
pub struct SelectionArgs {
    /// Selection expressions or templates (`{name}` takes values from --var). Repeatable.
    #[arg(long = "selection", required = true)]
    pub selections: Vec<String>,
    /// Values for a template variable: `name=v1,v2,v3`. Repeatable.
    #[arg(long = "var", value_name = "NAME=V1,V2")]
    pub vars: Vec<String>,
    /// Variables that advance together instead of in every combination: `lo,hi`. Repeatable.
    #[arg(long = "pair", value_name = "A,B")]
    pub pairs: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum SuperCommand {
    /// The alpha properties a selection can test and the statistics a combo can weight by.
    Vocab,
    /// Expand selection templates and check each selection compiles.
    Expand {
        #[command(flatten)]
        selections: SelectionArgs,
    },
    /// Ask BRAIN how many of your alphas each selection picks (no simulation spent).
    Count {
        #[command(flatten)]
        selections: SelectionArgs,
        #[command(flatten)]
        scope: ScopeArgs,
        /// Any other SuperAlpha setting as name=value (for example selectionLimit=50).
        #[arg(long = "set", value_name = "NAME=VALUE")]
        set: Vec<String>,
    },
    /// The anti-overfit check of a SuperAlpha you have: its components (as BRAIN lists them) re-run
    /// with each counted only from its OS start; no simulation spent.
    OsRerun {
        /// The SuperAlpha's id.
        alpha: String,
    },
    /// Queue every selection × combo × universe × neutralization as a SuperAlpha.
    Run {
        #[command(flatten)]
        selections: SelectionArgs,
        /// Combo expressions (default `1`). Repeatable.
        #[arg(long = "combo")]
        combos: Vec<String>,
        /// Universes to sweep, comma-separated (default: the settings' universe).
        #[arg(long, value_delimiter = ',')]
        universes: Vec<String>,
        /// Neutralizations to sweep, comma-separated (default: the settings').
        #[arg(long, value_delimiter = ',')]
        neutralizations: Vec<String>,
        #[command(flatten)]
        scope: ScopeArgs,
        #[arg(long = "set", value_name = "NAME=VALUE")]
        set: Vec<String>,
        /// Keep only selections BRAIN counts at least 10 alphas for (asks BRAIN first).
        #[arg(long)]
        usable_only: bool,
        #[arg(long)]
        label: Option<String>,
        /// Show the plan and its cost without queueing.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum OsmosisCommand {
    /// Scopes with submitted alphas, and how many have daily PnL.
    Scopes,
    /// The efficient frontier of a scope's alphas from their daily PnL: long-only portfolios from
    /// minimum risk to maximum PnL, the tangency (highest Sharpe) and a greedy best n.
    Frontier {
        #[command(flatten)]
        scope: ScopeArgs,
        /// SuperAlphas too.
        #[arg(long)]
        include_super: bool,
    },
    /// Every method side by side on one scope, with a recommendation.
    Compare {
        #[command(flatten)]
        args: OsmosisArgs,
        /// Ask the Team Principal (AI) to explain the comparison.
        #[arg(long)]
        explain: bool,
    },
    /// Save one method's allocation as a plan (default: the two-year optimiser, the main method;
    /// the recommended one if it cannot allocate).
    Plan {
        #[command(flatten)]
        args: OsmosisArgs,
        /// optimised2y, osBased, hrp, equalRisk, equalWeight, maxSharpe, turnoverBuckets or blend.
        #[arg(long)]
        method: Option<String>,
    },
    /// Saved plans, newest first.
    Plans,
    /// Set the plan's points on BRAIN the way Osmosis works: the scope's points are re-read, every
    /// alpha holding points is set to None first, then the plan's points are set. Run with
    /// --dry-run first to see what would change.
    Apply {
        plan: String,
        /// Only show what would change.
        #[arg(long)]
        dry_run: bool,
    },
    /// Clear a scope before a new allocation: every alpha holding points in it is set to None on
    /// BRAIN (re-read first). Run with --dry-run first to see who holds what.
    Clear {
        #[command(flatten)]
        scope: ScopeArgs,
        /// Only show who holds points.
        #[arg(long)]
        dry_run: bool,
    },
    /// Delete a plan.
    Delete { plan: String },
}

#[derive(Debug, Subcommand)]
pub enum MissionCommand {
    /// Plan a mission from what you want; with no words, Pitwall recommends one.
    Plan {
        intent: Vec<String>,
    },
    /// Missions, newest first.
    List {
        /// Show the trash instead.
        #[arg(long)]
        trash: bool,
    },
    /// A mission's plan, status and campaigns.
    Show {
        id: String,
    },
    /// Replace a draft mission's plan with an edited JSON file (`-` reads standard input).
    Edit {
        id: String,
        file: PathBuf,
    },
    /// Start the mission's campaigns.
    Start {
        id: String,
        /// Then run them in the foreground.
        #[arg(long)]
        run: bool,
    },
    Pause {
        id: String,
    },
    Resume {
        id: String,
    },
    Stop {
        id: String,
    },
    /// Move to the trash (restorable).
    Delete {
        id: String,
    },
    Restore {
        id: String,
    },
    /// Delete for good. Counted trials are kept.
    Purge {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum CampaignCommand {
    /// The theme presets a campaign can keep within (its spec's `theme`), with their limits.
    Themes,
    List {
        #[arg(long)]
        mission: Option<String>,
        #[arg(long)]
        trash: bool,
    },
    /// Funnel, rejections by gate and the latest journal entries.
    Show {
        id: String,
    },
    /// Candidates, optionally at one stage (proposed, queued, …, shortlisted, described, rejected).
    Candidates {
        id: String,
        #[arg(long)]
        stage: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// A candidate's dossier in Markdown: description, funnel trail and metrics.
    Dossier {
        candidate: String,
    },
    /// The campaign's spec as JSON (the version in force, or `--version N`); every version with
    /// its reason under `--json`.
    Spec {
        id: String,
        #[arg(long)]
        version: Option<i64>,
    },
    /// Amend a campaign that is not running: a new spec version from a JSON file (as `campaign
    /// spec` prints it), kept with the reason; the campaign carries on with it when it runs again.
    Amend {
        id: String,
        /// The amended spec, as JSON (`-` reads standard input).
        #[arg(long)]
        spec: Option<PathBuf>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        objective: Option<String>,
        /// Why it changes (kept in the journal with the new version).
        #[arg(long)]
        reason: Option<String>,
    },
    /// The campaign's report in Markdown: spec versions with their reasons, budget, funnel,
    /// rejections by gate, what was tried, the best candidates and the journal.
    Report {
        id: String,
        /// Write it to this file instead of printing it.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// The campaign's journal.
    Journal {
        id: String,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Add your own note to the journal.
    Note {
        id: String,
        text: Vec<String>,
    },
    /// Approve an outside agent's proposal (its journal entry number): it is then simulated within the budget.
    Approve {
        entry: i64,
    },
    /// Reject an outside agent's proposal.
    Reject {
        entry: i64,
        reason: Vec<String>,
    },
    Pause {
        id: String,
    },
    Resume {
        id: String,
    },
    Stop {
        id: String,
    },
    Delete {
        id: String,
    },
    Restore {
        id: String,
    },
    Purge {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    List {
        /// Only these states (queued, running, waiting, paused, done, failed, cancelled).
        #[arg(long = "state")]
        states: Vec<String>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// A task with its log.
    Show {
        id: String,
    },
    Pause {
        id: String,
    },
    Resume {
        id: String,
    },
    Retry {
        id: String,
    },
    Cancel {
        id: String,
    },
    Delete {
        id: String,
    },
    Priority {
        id: String,
        priority: i64,
    },
}

#[derive(Debug, Subcommand)]
pub enum ArchetypeCommand {
    List,
    Show {
        id: String,
    },
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
    /// Delete (an archetype already used by a campaign is disabled instead).
    Delete {
        id: String,
    },
    /// Fill a template and check every instance. Give values per slot (`--value f1=close`,
    /// repeatable: several values make combinations) or let Pitwall choose the fields by a strategy.
    Fill {
        id: String,
        /// A slot's value as SLOT=VALUE, for example f1=close or w=21. Repeatable.
        #[arg(long = "value", value_name = "SLOT=VALUE")]
        values: Vec<String>,
        /// How Pitwall chooses fields when you give none: balanced, value-score, least-crowded,
        /// coverage, pyramid-multiplier or uniform.
        #[arg(long, default_value = "balanced")]
        strategy: String,
        /// Only fields of these data categories (repeatable).
        #[arg(long = "category")]
        categories: Vec<String>,
        /// How many instances to make (at most 60).
        #[arg(long, default_value_t = 10)]
        count: usize,
        #[command(flatten)]
        scope: ScopeArgs,
        /// Any other setting as name=value. Repeatable.
        #[arg(long = "set", value_name = "NAME=VALUE")]
        set: Vec<String>,
        /// Simulate the new instances that compile (repeats are left out); results count for
        /// the template.
        #[arg(long)]
        run: bool,
    },
    /// Save a template as yours: from an expression (its fields, windows and groupings become
    /// slots) or from a template text with {f1}, {f2}, {w}, {w2} and {g}.
    Save {
        #[arg(long)]
        name: String,
        #[arg(long, conflicts_with = "template", required_unless_present = "template")]
        expression: Option<String>,
        #[arg(long)]
        template: Option<String>,
        /// What it is: one field ({f1}), one dataset or two datasets ({f1} and {f2}). Worked out
        /// from the slots when left out.
        #[arg(long, value_enum)]
        structure: Option<TemplateStructure>,
        /// Why it should work.
        #[arg(long, default_value = "")]
        rationale: String,
    },
}

/// A template's structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum TemplateStructure {
    /// One data field, {f1}.
    SingleField,
    /// Two fields, {f1} and {f2}, from one dataset.
    SingleDataset,
    /// Two fields, {f1} and {f2}, from two datasets.
    CrossDataset,
}

impl TemplateStructure {
    pub fn name(self) -> &'static str {
        match self {
            Self::SingleField => "singleField",
            Self::SingleDataset => "singleDataset",
            Self::CrossDataset => "crossDataset",
        }
    }
}

/// A hypothesis's pre-registration. Every part can be given later, until it is sealed.
#[derive(Debug, Clone, Default, Args)]
pub struct HypothesisArgs {
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long)]
    pub idea: Option<String>,
    /// Why the effect should exist.
    #[arg(long)]
    pub mechanism: Option<String>,
    /// Who is on the other side of the trade, and why they keep losing.
    #[arg(long)]
    pub counterparty: Option<String>,
    /// Why this data shows it.
    #[arg(long)]
    pub data: Option<String>,
    /// The sign you expect: + or -.
    #[arg(long, allow_hyphen_values = true)]
    pub sign: Option<String>,
    /// fast, medium or slow.
    #[arg(long)]
    pub horizon: Option<String>,
    /// For example 5-20%.
    #[arg(long)]
    pub turnover: Option<String>,
    /// Region·delay scopes, for example USA·1. Repeatable.
    #[arg(long = "scope")]
    pub scope: Vec<String>,
    /// When you will stop, for example "IS Sharpe < 1 after 30 simulations".
    #[arg(long)]
    pub kill: Option<String>,
    /// Simulations this idea may spend.
    #[arg(long)]
    pub budget: Option<u32>,
    /// Held-out period, for example 2021-01-01..2023-01-01.
    #[arg(long)]
    pub test_period: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum HypothesisCommand {
    /// Every hypothesis with its trials, budget and best result, and the unfiled count.
    List,
    /// Write a new hypothesis (a draft until sealed).
    New(HypothesisArgs),
    /// A hypothesis with its trials, decisions, notes and integrity.
    Show { id: String },
    /// Change a draft (refused once sealed).
    Edit {
        id: String,
        #[command(flatten)]
        args: HypothesisArgs,
    },
    /// Freeze the pre-registration and make it active.
    Seal {
        id: String,
        #[arg(long, default_value = "")]
        why: String,
    },
    /// Record that the held-out period has been looked at; every later trial is marked.
    Unseal {
        id: String,
        #[arg(long)]
        why: String,
    },
    /// activate, park, kill or graduate, with the reason on record.
    Decide {
        id: String,
        decision: String,
        #[arg(long)]
        why: String,
        /// Trials the decision rests on. Repeatable.
        #[arg(long = "trial")]
        trials: Vec<String>,
    },
    /// Add a note.
    Note { id: String, text: String },
    /// Your trials run without a hypothesis and not filed yet.
    Unfiled {
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// File trials run without a hypothesis under one (once each, permanently).
    File {
        id: String,
        trials: Vec<String>,
        #[arg(long, default_value = "")]
        why: String,
    },
    /// Delete a draft (sealed hypotheses are kept forever).
    Delete { id: String },
}

#[derive(Debug, Subcommand)]
pub enum LessonCommand {
    List {
        /// proposed, verified or retired.
        #[arg(long)]
        status: Option<String>,
    },
    /// Write your own lesson (verified).
    Add {
        text: Vec<String>,
    },
    Verify {
        id: String,
    },
    Retire {
        id: String,
    },
    Edit {
        id: String,
        text: Vec<String>,
    },
    Delete {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum AiCommand {
    /// Settings, providers, keys and which crew a mission would use.
    Status,
    /// The models a provider offers (the default provider unless you name one).
    /// Test a provider and a model: are models listed, does it answer a tiny question in JSON,
    /// and how long each takes, with what to try when it does not work.
    Test {
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
    },
    Models {
        #[arg(long)]
        provider: Option<String>,
    },
    /// Change settings.
    Set {
        /// The default provider's id (see `pitwall ai provider list`).
        #[arg(long)]
        provider: Option<String>,
        /// off, local (a model on this computer), provider-metadata (your AI provider, no
        /// expressions) or provider-full (your AI provider, with expressions).
        #[arg(long)]
        privacy: Option<String>,
        /// Model ID for planning and critique (`auto` to let Pitwall pick).
        #[arg(long)]
        deep: Option<String>,
        /// Model ID for writing (`auto` to let Pitwall pick).
        #[arg(long)]
        fast: Option<String>,
        #[arg(long)]
        daily_tokens: Option<u64>,
        #[arg(long)]
        local_url: Option<String>,
        /// A second model reviews the first when more than one provider is connected.
        #[arg(long)]
        cross_review: Option<bool>,
        /// The general model's provider, for requests that are not a crew role's job (Ask,
        /// explanations, field profiles, Python translation); `auto` for the role that answers.
        #[arg(long)]
        general_provider: Option<String>,
        /// The general model's ID (`auto` for the provider's own deep or fast model).
        #[arg(long)]
        general_model: Option<String>,
    },
    /// Store a provider's API key in the OS credential store (asked for, hidden).
    Key {
        /// The provider's id (default: anthropic).
        #[arg(long, default_value = "anthropic")]
        provider: String,
        /// Remove the stored key instead.
        #[arg(long)]
        delete: bool,
        /// Read the key from standard input instead of asking.
        #[arg(long)]
        stdin: bool,
    },
    /// Set up providers: OpenAI, Gemini, DeepSeek, Mistral, Groq, xAI, Cerebras; aggregators that
    /// serve many vendors' models behind one key (OpenRouter, Together, Fireworks, AI/ML API,
    /// Requesty, Hugging Face, NVIDIA NIM, Vercel AI Gateway, a LiteLLM proxy); LM Studio, Ollama
    /// or any OpenAI-compatible service.
    #[command(subcommand)]
    Provider(ProviderCommand),
    /// Turn one crew role on or off, or set its provider, model or token budget.
    Role {
        /// strategist, engineer, scrutineer, analyst, scribe, librarian or principal.
        role: String,
        #[arg(long)]
        enabled: Option<bool>,
        /// A provider id (`auto` for the default, or the cross-review choice).
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        budget: Option<i64>,
    },
    /// A role's charter: its assignment, what it may do, what is out of scope, its quality bar,
    /// tools, handoffs and stopping point. With a file, replaces it; with --reset, restores it.
    Charter {
        role: String,
        /// A JSON charter (`-` reads standard input).
        file: Option<PathBuf>,
        #[arg(long)]
        reset: bool,
    },
    /// The transmission log: every AI request, what it contained and its tokens.
    Log {
        #[arg(long, default_value_t = 30)]
        limit: u32,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProviderCommand {
    /// Every preset and every provider you set up, with whether its key is stored.
    List,
    /// Set up a provider from a preset.
    Add {
        /// Your name for it (letters, digits, - and _); also its keychain entry.
        id: String,
        /// anthropic, openai, gemini, deepseek, mistral, groq, xai, openrouter, together,
        /// ollama, lmstudio or custom.
        #[arg(long)]
        preset: String,
        /// Another address than the preset's.
        #[arg(long)]
        url: Option<String>,
        /// Say whether it runs on this computer (a local proxy to a cloud service does not).
        #[arg(long)]
        local: Option<bool>,
        /// Say whether it constrains answers to a JSON schema.
        #[arg(long)]
        json_schema: Option<bool>,
    },
    /// Turn a provider on or off.
    Enable {
        id: String,
        #[arg(long)]
        on: bool,
    },
    /// Remove a provider you set up (and its stored key).
    Remove { id: String },
}

#[derive(Debug, Subcommand)]
pub enum CrewCommand {
    /// Threads with messages, most recent first.
    Threads,
    /// A thread's messages (a campaign, mission or autopilot id, or `global`).
    Show {
        thread: String,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Leave a note for a role; it reaches that role in its next brief.
    Note {
        thread: String,
        /// strategist, engineer, scrutineer, analyst, scribe, librarian, principal or all.
        #[arg(long)]
        to: String,
        text: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum ResearchCommand {
    /// Start a run on a direction (the topic) and a data category to fill. The Scout weighs the
    /// category's fields, ranked by coverage, history and crowding, reads papers on the best, and
    /// picks those the run works on. Without a topic or category it fills your gap in the scope
    /// with the most usable fields.
    Start {
        topic: Vec<String>,
        /// The data category (pyramid) to fill, by id: fundamental, analyst, pv, news…
        #[arg(long, default_value = "")]
        category: String,
        /// How many of the category's fields the Scout weighs (10 to 300).
        #[arg(long, default_value_t = 100)]
        shortlist: u32,
        #[arg(long, default_value = "EQUITY")]
        instrument: String,
        #[arg(long)]
        region: String,
        #[arg(long, default_value_t = 1)]
        delay: u8,
        #[arg(long)]
        universe: String,
        /// The most simulations the run may spend (1 to 200).
        #[arg(long, default_value_t = 20)]
        budget: u32,
        /// Engineer → Analyst rounds (1 to 4).
        #[arg(long, default_value_t = 2)]
        rounds: u32,
        /// Work it here in the foreground (agents and simulations) until it ends.
        #[arg(long)]
        run: bool,
    },
    /// Runs, newest first.
    List,
    /// Its sources, simulations and latest steps.
    Show { id: String },
    /// Its report (Markdown), to standard output or a file.
    Report {
        id: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Stop it (simulations it already queued still run).
    Stop { id: String },
    /// Delete it (its hypotheses and simulations stay in the ledger).
    Delete { id: String },
    /// Work the agents' steps here: every agent and the simulations until no run is left, or only
    /// `--stage` agents (one terminal per agent, if you like) until Ctrl-C.
    Work {
        #[arg(long, value_delimiter = ',')]
        stage: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum AutopilotCommand {
    /// Create one from a JSON charter (`-` reads standard input; omitted: the default charter).
    New {
        name: String,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Autopilots, newest first.
    List {
        #[arg(long)]
        trash: bool,
    },
    /// Its charter, progress and missions.
    Show {
        id: String,
    },
    /// Replace its charter with an edited JSON file (applies from its next step).
    Edit {
        id: String,
        file: PathBuf,
    },
    /// Start it; with --run, run it and its missions in the foreground until it ends.
    Start {
        id: String,
        #[arg(long)]
        run: bool,
    },
    Pause {
        id: String,
    },
    Resume {
        id: String,
    },
    /// Stop it and the missions it is running (their unsent simulations are cancelled).
    Stop {
        id: String,
    },
    /// Move to the trash (its missions stay).
    Delete {
        id: String,
    },
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    #[arg(long)]
    pub email: Option<String>,
    /// Read the password from the first line of standard input.
    #[arg(long)]
    pub password_stdin: bool,
    /// Do not keep the password in the OS credential store. The session then ends when the token
    /// expires (at most four hours).
    #[arg(long)]
    pub no_remember: bool,
}

/// A scope by instrument type, region, delay and universe. Every part is optional: what is left
/// out is filled from what this account may use (or holds), never from a built-in default.
#[derive(Debug, Clone, Default, Args)]
pub struct ScopeArgs {
    /// Instrument type, for example EQUITY.
    #[arg(long)]
    pub instrument: Option<String>,
    /// Region, for example USA.
    #[arg(long)]
    pub region: Option<String>,
    #[arg(long)]
    pub delay: Option<u8>,
    /// Universe, for example TOP3000.
    #[arg(long)]
    pub universe: Option<String>,
}

impl ScopeArgs {
    pub fn is_empty(&self) -> bool {
        self.instrument.is_none() && self.region.is_none() && self.delay.is_none() && self.universe.is_none()
    }

    pub fn matches(&self, s: &ScopeKey) -> bool {
        let eq =
            |want: &Option<String>, have: &str| want.as_ref().is_none_or(|w| w.eq_ignore_ascii_case(have));
        eq(&self.instrument, &s.instrument_type)
            && eq(&self.region, &s.region)
            && self.delay.is_none_or(|d| d == s.delay)
            // A scope without a universe (Osmosis: region and delay) holds every universe.
            && (s.universe.is_empty() || eq(&self.universe, &s.universe))
    }

    /// The scope these flags pick among `choices` (the first match; choices come ordered by
    /// relevance), or an error listing the choices.
    pub fn pick(&self, choices: &[ScopeKey], what: &str) -> Result<ScopeKey, Outcome> {
        if let Some(s) = choices.iter().find(|s| self.matches(s)) {
            return Ok(s.clone());
        }
        let listed: Vec<String> = choices.iter().take(12).map(ScopeKey::label).collect();
        Err(failure(anyhow::anyhow!(
            "no {what} matches {}{}",
            self.describe(),
            if listed.is_empty() {
                String::new()
            } else {
                format!("; choose one of: {}", listed.join(", "))
            }
        )))
    }

    pub fn describe(&self) -> String {
        if self.is_empty() {
            return "any scope".into();
        }
        [
            self.instrument.clone(),
            self.region.clone(),
            self.delay.map(|d| format!("D{d}")),
            self.universe.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("/")
    }

    /// The same filter as a slice of alphas.
    pub fn alpha_scope(&self, status: Option<&String>) -> pw_store::alphas::AlphaScope {
        pw_store::alphas::AlphaScope {
            instrument_type: self.instrument.clone(),
            region: self.region.clone(),
            delay: self.delay,
            universe: self.universe.clone(),
            status: status.cloned(),
        }
        .normalized()
    }
}

#[derive(Debug, Subcommand)]
pub enum AlphasCommand {
    /// Fetch your alphas, visible and hidden. By default your submitted alphas (live ones fully,
    /// with daily PnL, as Portfolio needs them); unsubmitted or all alphas with `--set`, optionally
    /// filtered. For the whole account or a slice by region, delay, universe or status.
    Sync {
        /// Re-list every alpha (in the slice), refreshing status changes on old ones.
        #[arg(long)]
        full: bool,
        #[command(flatten)]
        scope: ScopeArgs,
        /// Only this status, for example ACTIVE or DECOMMISSIONED.
        #[arg(long)]
        status: Option<String>,
        #[command(flatten)]
        fetch: AlphaFetchArgs,
    },
    /// Filter the local mirror. No network.
    List {
        /// Only this alpha type: REGULAR or SUPER.
        #[arg(long = "type", value_name = "TYPE")]
        kind: Option<String>,
        #[arg(long)]
        region: Option<String>,
        #[arg(long)]
        delay: Option<i64>,
        #[arg(long)]
        universe: Option<String>,
        /// For example UNSUBMITTED or ACTIVE.
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        min_sharpe: Option<f64>,
        #[arg(long)]
        min_fitness: Option<f64>,
        /// Text the code must contain.
        #[arg(long)]
        code: Option<String>,
        /// Only alphas carrying this tag.
        #[arg(long)]
        tag: Option<String>,
        /// Only alphas with this colour (RED, YELLOW, GREEN, BLUE, PURPLE, or NONE).
        #[arg(long)]
        color: Option<String>,
        /// Sort order.
        #[arg(long, value_enum, default_value_t = AlphaSort::Newest)]
        sort: AlphaSort,
        #[arg(long, default_value_t = 30)]
        limit: u32,
    },
    /// Set properties on BRAIN for one alpha or many: name, colour, description, tags added or
    /// removed. An empty value clears it. Other tags stay.
    Edit {
        /// The alphas to change.
        #[arg(required = true)]
        ids: Vec<String>,
        #[arg(long)]
        name: Option<String>,
        /// RED, YELLOW, GREEN, BLUE, PURPLE, or NONE to clear.
        #[arg(long)]
        color: Option<String>,
        /// A regular alpha's description.
        #[arg(long)]
        description: Option<String>,
        /// Repeatable.
        #[arg(long = "add-tag")]
        add_tags: Vec<String>,
        /// Repeatable.
        #[arg(long = "remove-tag")]
        remove_tags: Vec<String>,
    },
    /// Two to six alphas side by side: their figures, Sharpe by year and the correlation of their
    /// daily PnL. No network.
    Compare {
        #[arg(required = true, num_args = 2..=6)]
        ids: Vec<String>,
    },
    /// Download daily PnL for alphas that lack it (newest first). Costs API calls, never simulations.
    Pnl {
        /// At most this many alphas in this run.
        #[arg(long)]
        limit: Option<u32>,
        /// Only these alphas (refetched even if they already have PnL). Repeatable.
        #[arg(long = "id")]
        ids: Vec<String>,
        #[command(flatten)]
        scope: ScopeArgs,
        /// Only alphas with this status, for example ACTIVE.
        #[arg(long)]
        status: Option<String>,
        /// Refetch alphas that already have PnL too.
        #[arg(long)]
        refresh: bool,
        /// BRAIN's other record sets for the same alphas (and those lacking them):
        /// yearly-stats, turnover. Comma-separated.
        #[arg(long, value_delimiter = ',')]
        sets: Vec<String>,
        /// Stop after this many API calls; the rest waits for the next run.
        #[arg(long)]
        max_requests: Option<u32>,
    },
    /// BRAIN's statistics for each year of an alpha (its yearly-stats record set), fetched first
    /// if missing or with --fetch.
    Yearly {
        alpha_id: String,
        #[arg(long)]
        fetch: bool,
    },
    /// Your alphas whose daily PnL most closely tracks this one (local self-correlation, last 4 years).
    Correlated {
        alpha_id: String,
        #[arg(long, value_enum, default_value_t = CorrScope::SameRegion)]
        scope: CorrScope,
        #[arg(long, default_value_t = 10)]
        top: usize,
    },
    /// Why a simulated alpha came out as it did: each failing check in words with what usually
    /// fixes it, Sharpe by year and the deflated Sharpe; with an AI provider, the Analyst's
    /// diagnosis and rewrites (each checked like a simulation). Spends no simulation.
    Explain { alpha_id: String },
    /// How much of an alpha's Sharpe survives the search that produced it (deflated Sharpe ratio).
    Integrity {
        alpha_id: String,
        /// In-sample length in trading days to assume until daily PnL is synced.
        #[arg(long, default_value_t = pw_store::integrity::ASSUMED_IS_DAYS)]
        days: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum CorrScope {
    /// Alphas in the same region.
    SameRegion,
    /// Only submitted (ACTIVE) alphas, like BRAIN's self-correlation check.
    Submitted,
    /// Every alpha with daily PnL.
    All,
}

/// Which alphas a fetch lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum FetchSet {
    /// Submitted alphas (live and decommissioned); live ones also get daily PnL.
    #[default]
    Submitted,
    /// Alphas you have not submitted.
    Unsubmitted,
    /// Every alpha.
    All,
}

/// What an alpha fetch covers beyond the slice.
#[derive(Debug, Clone, Default, Args)]
pub struct AlphaFetchArgs {
    /// Which alphas to fetch.
    #[arg(long, value_enum, default_value_t = FetchSet::Submitted)]
    pub set: FetchSet,
    /// Only alphas created on or after this day (YYYY-MM-DD).
    #[arg(long, value_name = "DAY")]
    pub since: Option<String>,
    /// Only alphas created before this day (YYYY-MM-DD).
    #[arg(long, value_name = "DAY")]
    pub before: Option<String>,
    /// Only REGULAR alphas or only SUPER alphas.
    #[arg(long = "type", value_name = "TYPE")]
    pub kind: Option<String>,
    /// Keep only alphas with at least this in-sample Sharpe.
    #[arg(long)]
    pub min_sharpe: Option<f64>,
    /// Keep only alphas with at least this in-sample fitness.
    #[arg(long)]
    pub min_fitness: Option<f64>,
    /// Do not fetch daily PnL for live submitted alphas.
    #[arg(long)]
    pub no_pnl: bool,
}

impl AlphaFetchArgs {
    /// The fetch options for a slice.
    pub fn options(
        &self,
        full: bool,
        scope: pw_store::alphas::AlphaScope,
    ) -> Result<pw_sync::AlphaSyncOptions, Outcome> {
        let day =
            |s: &Option<String>, what: &str| -> Result<Option<chrono::DateTime<chrono::Utc>>, Outcome> {
                s.as_deref()
                    .map(|d| {
                        chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d")
                            .ok()
                            .and_then(|d| d.and_hms_opt(0, 0, 0))
                            .map(|t| t.and_utc())
                            .ok_or_else(|| {
                                failure(anyhow::anyhow!("--{what} takes a day as YYYY-MM-DD, not {d:?}"))
                            })
                    })
                    .transpose()
            };
        let kind = match self.kind.as_deref().map(str::to_ascii_uppercase).as_deref() {
            None => None,
            Some("REGULAR") => Some(pw_brain::SimulationKind::Regular),
            Some("SUPER") => Some(pw_brain::SimulationKind::Super),
            Some(other) => {
                return Err(failure(anyhow::anyhow!(
                    "--type is REGULAR or SUPER, not {other}"
                )));
            }
        };
        Ok(pw_sync::AlphaSyncOptions {
            full,
            scope,
            set: match self.set {
                FetchSet::Submitted => pw_sync::AlphaSet::Submitted,
                FetchSet::Unsubmitted => pw_sync::AlphaSet::Unsubmitted,
                FetchSet::All => pw_sync::AlphaSet::All,
            },
            filter: pw_sync::AlphaFetchFilter {
                created_from: day(&self.since, "since")?,
                created_before: day(&self.before, "before")?,
                kind,
                min_sharpe: self.min_sharpe,
                min_fitness: self.min_fitness,
            },
            // Server-side bounds on the query (the filter above is the client-side post-fetch check).
            min_sharpe: self.min_sharpe,
            min_fitness: self.min_fitness,
            skip_pnl: self.no_pnl,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum AlphaSort {
    Newest,
    Oldest,
    Sharpe,
    Fitness,
}

#[derive(Debug, Subcommand)]
pub enum CatalogCommand {
    /// Download operators and datasets (and, with --fields, data fields) for every scope this
    /// account may use, or the scopes the flags select (`--region EUR` syncs every EUR scope).
    Sync {
        #[command(flatten)]
        scope: ScopeArgs,
        #[command(flatten)]
        how: CatalogHow,
    },
    /// What this account may use and how much of the catalog is stored per scope. No network.
    Status,
    /// Full-text search over downloaded data fields (every scope, or the ones the flags select).
    Search {
        query: String,
        #[command(flatten)]
        scope: ScopeArgs,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Every dataset with its reach, crowding, new fields and your use of it. No network.
    Datasets,
    /// One dataset: scopes, fields grouped into families, coverage, the pyramids it adds for you.
    Dataset { id: String },
    /// What changed in the catalog: fields and datasets added or no longer listed.
    Changes {
        #[arg(long, default_value_t = 7)]
        days: u32,
    },
    /// Your alphas built on fields or datasets BRAIN no longer lists.
    Watch,
    /// A field's dossier (coverage, update frequency, backfill and window advice). `--run quick`
    /// (2 simulations) or `--run full` (4) queues the probes it still lacks.
    Dossier {
        field: String,
        #[command(flatten)]
        scope: ScopeArgs,
        #[arg(long, value_parser = ["quick", "full"])]
        run: Option<String>,
    },
    /// The fields two scopes share, per dataset, and your alphas that could move as they are
    /// (scopes as REGION/DELAY/UNIVERSE, for example USA/1/TOP3000).
    Transfer {
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
    },
    /// The quick dossier of one field per family of a dataset: its cost, and with --yes, queued.
    Probe {
        dataset: String,
        #[command(flatten)]
        scope: ScopeArgs,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Clone, Subcommand)]
pub enum RulebookCommand {
    /// Every entry in force, with its source.
    Show,
    /// Entries BRAIN's own checks contradict for your account.
    Stale,
    /// Change an entry: a threshold id, `setting:NAME` or `prior:CATEGORY`; VALUE is JSON
    /// (`1.3`, `"OFF"`, `["MARKET"]`).
    Edit {
        id: String,
        value: String,
        #[arg(long, default_value = "")]
        reason: String,
    },
    /// Return an entry to the shipped value.
    Reset {
        id: String,
        #[arg(long, default_value = "")]
        reason: String,
    },
    /// The rulebook in force, as TOML.
    Export,
}

#[derive(Debug, Clone, Default, Args)]
pub struct CatalogHow {
    /// Also download data fields.
    #[arg(long)]
    pub fields: bool,
    /// Limit field download to these datasets (repeatable). Default: every dataset in scope.
    #[arg(long = "dataset")]
    pub datasets: Vec<String>,
    /// Only scopes with nothing stored yet.
    #[arg(long, conflicts_with = "stale")]
    pub missing: bool,
    /// Only scopes not refreshed within this many days.
    #[arg(long)]
    pub stale: Option<u32>,
    /// Fetch each universe's fields separately (slower). By default a dataset's fields are
    /// fetched once per region and delay and shared with the other universes listing it.
    #[arg(long)]
    pub exact: bool,
}

#[derive(Debug, Subcommand)]
pub enum SyncCommand {
    /// What this account may use: regions, delays, universes and neutralizations.
    Access {
        #[command(flatten)]
        run: SyncRun,
    },
    /// Your account's own figures from BRAIN: pyramid counts and multipliers this quarter, daily
    /// simulations (the streak) and submissions, your Genius level.
    Account {
        #[command(flatten)]
        run: SyncRun,
    },
    /// The catalog of every accessible scope (or the scopes the flags select).
    Catalog {
        #[command(flatten)]
        scope: ScopeArgs,
        #[command(flatten)]
        how: CatalogHow,
        #[command(flatten)]
        run: SyncRun,
    },
    /// Your alphas: submitted ones by default (live ones with daily PnL), or unsubmitted or all
    /// with `--set`; a slice by region, delay, universe or status, and filters.
    Alphas {
        #[command(flatten)]
        scope: ScopeArgs,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        full: bool,
        #[command(flatten)]
        fetch: AlphaFetchArgs,
        #[command(flatten)]
        run: SyncRun,
    },
    /// Daily PnL for alphas missing it (or, with --refresh, every alpha in the slice).
    Pnl {
        #[command(flatten)]
        scope: ScopeArgs,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long)]
        refresh: bool,
        /// BRAIN's other record sets too: yearly-stats, turnover. Comma-separated.
        #[arg(long, value_delimiter = ',')]
        sets: Vec<String>,
        /// Stop after this many API calls; the rest waits for the next run.
        #[arg(long)]
        max_requests: Option<u32>,
        #[command(flatten)]
        run: SyncRun,
    },
    /// Everything: access, the catalog of scopes missing it, new alphas, missing PnL.
    All {
        /// Include data fields in the catalog sync.
        #[arg(long)]
        fields: bool,
        #[command(flatten)]
        run: SyncRun,
    },
    /// Recent and unfinished sync jobs. No network.
    Jobs {
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Run queued sync jobs in the foreground until none is due (Ctrl-C stops safely).
    Run,
}

#[derive(Debug, Clone, Default, Args)]
pub struct SyncRun {
    /// Only queue the job; the desktop app or `pitwall sync run` runs it.
    #[arg(long)]
    pub queue: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum FxScope {
    Regular,
    Selection,
    Combo,
}

#[derive(Debug, Subcommand)]
pub enum FxCommand {
    /// Check an expression for errors and research-hygiene problems.
    Lint {
        /// File to read; `-` or nothing reads standard input.
        file: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = FxScope::Regular)]
        scope: FxScope,
        /// The simulation's neutralization, enabling setting-aware lints.
        #[arg(long)]
        neutralization: Option<String>,
        /// The simulation's NaN handling.
        #[arg(long)]
        nan_handling: Option<OnOff>,
    },
    /// Print the expression in canonical layout.
    Fmt {
        file: Option<PathBuf>,
        /// Exit with status 1 if the input is not already formatted.
        #[arg(long)]
        check: bool,
    },
    /// Print the semantic hash, the family hash and the canonical form.
    Hash { file: Option<PathBuf> },
}

// Parsed once per run: the variants' sizes do not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Subcommand)]
pub enum LadderCommand {
    /// One rung: the fields (rung 0) or simulated trials to wrap, through every chosen operator;
    /// what was left out and why. With --simulate it is queued, simulated and judged.
    Rung {
        /// Fields to start from (rung 0); with --breed, the fields to swap in (none: every field
        /// the field rule lets in).
        #[arg(long = "field", value_name = "FIELD")]
        fields: Vec<String>,
        /// Rung 0 bred from this expression: its fields swapped, its operators replaced from the
        /// chosen set and its lookbacks set by each field's cadence; no more expressions than the
        /// chosen operators number.
        #[arg(long, value_name = "EXPRESSION")]
        breed: Option<String>,
        /// With --breed: every change at once instead of one change each.
        #[arg(long)]
        all_at_once: bool,
        /// With --breed: keep its fields (only its operators change).
        #[arg(long)]
        keep_fields: bool,
        /// With --breed: keep its operators (only its fields change).
        #[arg(long)]
        keep_operators: bool,
        /// With --breed: keep its lookbacks as written when a field is swapped.
        #[arg(long)]
        keep_lookbacks: bool,
        /// With --breed: how many to breed, drawn at random from a wider pool (20, 40, 80…; at
        /// most 500). Default: as many as the chosen operators.
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..=500))]
        sample: Option<u32>,
        /// Trials whose expressions every operator wraps (a later rung).
        #[arg(long = "wrap", value_name = "TRIAL")]
        wrap: Vec<String>,
        /// all, best, usual or unused (this quarter).
        #[arg(long, default_value = "all")]
        operators: String,
        /// Only these operators.
        #[arg(long = "only", value_name = "OPERATOR")]
        only: Vec<String>,
        /// Windows in days (default: one that suits each input's cadence).
        #[arg(long = "window", value_name = "DAYS")]
        windows: Vec<u32>,
        #[arg(long, default_value = "subindustry")]
        group: String,
        /// Its number (one more than the rung its trials came from).
        #[arg(long, default_value_t = 0)]
        rung: u32,
        #[arg(long, default_value = "USA")]
        region: String,
        #[arg(long, default_value_t = 1)]
        delay: u8,
        #[arg(long, default_value = "TOP3000")]
        universe: String,
        /// File the trials under this hypothesis.
        #[arg(long)]
        hypothesis: Option<String>,
        /// Queue the rung, simulate it and judge it.
        #[arg(long)]
        simulate: bool,
        /// How many of the best the next rung wraps (for the command it prints).
        #[arg(long, default_value_t = 3)]
        top: usize,
        /// Which fields rung 0 takes, judged on: users, alphas, both or either.
        #[arg(long, default_value = "either")]
        crowding_by: String,
        /// The most researchers using a field.
        #[arg(long, default_value_t = 0)]
        max_users: i64,
        /// The most alphas using a field.
        #[arg(long, default_value_t = 0)]
        max_alphas: i64,
        /// The least value score of a field's dataset.
        #[arg(long)]
        min_value_score: Option<f64>,
    },
    /// Simulated trials judged as the ladder judges them: trusted ones ranked by fitness, then
    /// Sharpe, with what failed and the repair to try.
    Judge {
        #[arg(required = true)]
        trials: Vec<String>,
    },
    /// Your best operators (average fitness of your alphas using them), your usual structure, and
    /// the quarter's audit (used and unused operators).
    Operators,
}

#[derive(Debug, Subcommand)]
pub enum FieldsCommand {
    /// Fields few researchers use whose coverage and history are good, ranked by your record,
    /// spread over datasets, with the other regions that list each.
    Untapped {
        #[arg(long, default_value = "USA")]
        region: String,
        #[arg(long, default_value_t = 1)]
        delay: u8,
        #[arg(long, default_value = "TOP3000")]
        universe: String,
        /// At most this many researchers use it.
        #[arg(long, default_value_t = 10)]
        max_users: i64,
        /// Only fields no alpha uses.
        #[arg(long)]
        virgin: bool,
        #[arg(long, default_value_t = 0.7)]
        min_coverage: f64,
        #[arg(long, default_value_t = 0.8)]
        min_history: f64,
        /// The least value score of a field's dataset.
        #[arg(long)]
        min_value_score: Option<f64>,
        /// Matrix fields only.
        #[arg(long)]
        matrix_only: bool,
        #[arg(long, short = 'n', default_value_t = 30)]
        count: usize,
        /// The best overall instead of spread over datasets.
        #[arg(long)]
        no_spread: bool,
    },
    /// Treat a field, or a whole dataset, as matrix or vector in every scope when BRAIN's listing
    /// has its type wrong (`listed` removes the correction); with no target, every correction.
    Kind {
        /// A field id, or `dataset:<id>` for every matrix and vector field of a dataset.
        target: Option<String>,
        /// `matrix`, `vector` or `listed`.
        kind: Option<String>,
    },
    /// What did best for you per market: settings, datasets, categories, outer operators,
    /// crowding and coverage bands, each with its n.
    Record {
        #[arg(long)]
        region: Option<String>,
        /// Every regular alpha, not only submitted ones.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Args, Debug)]
pub struct PowerPoolArgs {
    #[arg(long)]
    pub region: Option<String>,
    #[arg(long)]
    pub delay: Option<u8>,
    #[arg(long, default_value_t = 0.2)]
    pub max_turnover: f64,
    #[arg(long, default_value_t = 0.08)]
    pub min_returns: f64,
    #[arg(long, default_value_t = 0.05)]
    pub max_drawdown: f64,
    #[arg(long, default_value_t = 1.25)]
    pub min_sharpe: f64,
    #[arg(long, default_value_t = 1.0)]
    pub min_fitness: f64,
    #[arg(long, default_value_t = 0.5)]
    pub max_prod_correlation: f64,
    #[arg(long, default_value_t = 0.3)]
    pub max_pairwise: f64,
    /// Only alphas reading one data field.
    #[arg(long)]
    pub single_field: bool,
    /// Only unsubmitted alphas (submitted, active ones are included by default; decommissioned
    /// ones never are).
    #[arg(long)]
    pub unsubmitted_only: bool,
    #[arg(long, short = 'n', default_value_t = 20)]
    pub count: usize,
}

#[derive(Debug, Subcommand)]
pub enum PyCommand {
    /// Draft small samples of Python alphas in BRAIN's form from the matrix fields you name, each
    /// checked. Pitwall's rules draft offline; with `--ai` (signed in, AI connected) the Engineer
    /// drafts half of them.
    Generate {
        /// Matrix fields to draft from (e.g. close volume).
        #[arg(required = true)]
        fields: Vec<String>,
        /// How many drafts (at most 12).
        #[arg(long, short = 'n', default_value_t = 4)]
        count: usize,
        /// Vary the drafts.
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Ask the AI Engineer to draft some too.
        #[arg(long)]
        ai: bool,
    },
    /// Check a Python alpha against BRAIN's documented rules (one @alpha(data=[...], store=[...])
    /// of (data, store), only brain.alphas and NumPy imported, read-only data, declared fields,
    /// NumPy scalars for store.extend, the universe masked, a float32 return).
    Check {
        /// File to read; `-` or nothing reads standard input.
        file: Option<PathBuf>,
    },
    /// Write a Fast Expression as a Python alpha. Pitwall's rules translate the common operators
    /// offline; with `--ai` (signed in, AI connected) the Engineer translates what they cannot.
    Translate {
        /// File with the Fast Expression; `-` or nothing reads standard input.
        file: Option<PathBuf>,
        /// Ask the AI Engineer too (it takes over when the rules cannot translate).
        #[arg(long)]
        ai: bool,
    },
    /// Research batches with the operator kit: directions, your ideas (`X`, `Y` filled from the
    /// fields), or the next round from simulated results; each compiled to a Python alpha, checked,
    /// never one simulated before. With --simulate they are simulated (one each) and the results
    /// shown; `--refine <trial ids>` then makes the next round from the best of them. Signed in.
    Research {
        /// Matrix fields to fill the ideas with (commas or spaces).
        #[arg(long, value_delimiter = ',', num_args = 1..)]
        fields: Vec<String>,
        /// reversion, momentum, volume, volatility, value, quality, growth, analyst, sentiment,
        /// model, ml, explore (see `pitwall py ops`).
        #[arg(long = "direction", value_delimiter = ',')]
        directions: Vec<String>,
        /// An idea of your own, e.g. "-rank(ts_delta(X, 5))" (repeatable).
        #[arg(long = "idea")]
        ideas: Vec<String>,
        /// Trials whose best results become the next round.
        #[arg(long, value_delimiter = ',')]
        refine: Vec<String>,
        #[arg(long, default_value = "USA")]
        region: String,
        #[arg(long, default_value_t = 1)]
        delay: u8,
        #[arg(long, default_value = "TOP3000")]
        universe: String,
        /// How many new alphas (at most 500).
        #[arg(long, short = 'n', default_value_t = 20)]
        count: usize,
        /// Neutralizations to spread across the alphas.
        #[arg(long, value_delimiter = ',')]
        neutralization: Vec<String>,
        /// Decays to spread across the alphas.
        #[arg(long, value_delimiter = ',')]
        decay: Vec<u32>,
        /// Simulate them now and wait for the results.
        #[arg(long)]
        simulate: bool,
        /// Write each alpha's code to this folder as a .py file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// The operator kit: its operators (filter by a word or a category) and research directions.
    Ops { filter: Option<String> },
    /// Run a Python alpha on synthetic data the way BRAIN calls it; nothing is sent.
    Run {
        file: Option<PathBuf>,
        /// Days of history the alpha sees (BRAIN's lookback setting).
        #[arg(long, default_value_t = 20)]
        lookback: u32,
        /// Days to call it for.
        #[arg(long, default_value_t = 40)]
        days: u32,
        /// Instruments at the start (the universe grows by a fifth half-way).
        #[arg(long, default_value_t = 50)]
        instruments: u32,
        /// The Python to use (default: PITWALL_PYTHON, then python3, then python).
        #[arg(long)]
        python: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum OnOff {
    On,
    Off,
}

/// Interaction with the person at the terminal, replaceable in tests.
pub trait Prompt: Send + Sync {
    fn line(&self, question: &str) -> std::io::Result<String>;
    fn password(&self, question: &str) -> std::io::Result<String>;
    /// Shows the biometric URL and waits until the person says they finished. `false` aborts.
    fn biometric(&self, url: &str) -> std::io::Result<bool>;
    /// Progress for long operations. Never part of the command's output.
    fn progress(&self, message: &str);
}

/// Tries to open a web link in the default browser; `false` if that was not possible. Only
/// `https://` links (and plain `http://` to this machine, for the mock) are opened, and
/// `PITWALL_NO_BROWSER=1` turns it off.
fn open_in_browser(url: &str) -> bool {
    let local = ["http://127.0.0.1", "http://localhost"]
        .iter()
        .any(|p| url.starts_with(p));
    if !(url.starts_with("https://") || local)
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
        || std::env::var_os("PITWALL_NO_BROWSER").is_some_and(|v| v == "1")
    {
        return false;
    }
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        std::process::Command::new("xdg-open")
    };
    command
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|mut child| {
            // Reap the opener when it exits so it does not linger as a zombie.
            std::thread::spawn(move || child.wait());
        })
        .is_ok()
}

/// The real terminal.
#[derive(Debug, Default)]
pub struct Terminal;

impl Prompt for Terminal {
    fn line(&self, question: &str) -> std::io::Result<String> {
        eprint!("{question}");
        std::io::stderr().flush()?;
        let mut s = String::new();
        std::io::stdin().lock().read_line(&mut s)?;
        Ok(s.trim().to_string())
    }
    fn password(&self, question: &str) -> std::io::Result<String> {
        rpassword::prompt_password(question)
    }
    fn biometric(&self, url: &str) -> std::io::Result<bool> {
        eprintln!("BRAIN asks for a biometric check. Open this link and complete it:\n\n  {url}\n");
        if open_in_browser(url) {
            eprintln!("(Opened it in your browser.)");
        }
        let answer = self.line("Press Enter when done (or type q to cancel): ")?;
        Ok(!answer.eq_ignore_ascii_case("q"))
    }
    fn progress(&self, message: &str) {
        eprintln!("{message}");
    }
}

/// Everything a command needs from the outside world.
pub struct Env {
    pub home: PathBuf,
    pub brain_url: String,
    pub secrets: Arc<dyn SecretStore>,
    pub prompt: Arc<dyn Prompt>,
    pub session: SessionConfig,
    /// Standard input, for `--password-stdin` and `fx` input.
    pub stdin: Box<dyn Fn() -> std::io::Result<String> + Send + Sync>,
}

/// What a command produced: text for people, JSON for programs, and an exit status.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub human: String,
    pub json: Value,
    pub code: u8,
}

impl Outcome {
    fn ok(human: impl Into<String>, json: Value) -> Self {
        Self {
            human: human.into(),
            json,
            code: 0,
        }
    }
}

pub const EXIT_FAILURE: u8 = 1;
pub const EXIT_SIGNED_OUT: u8 = 3;

/// A signed-in context: client, session, governor, call log and the account database.
pub(crate) struct Ctx {
    pub session: Arc<SessionManager>,
    pub governor: Arc<Governor>,
    pub calls: Arc<ApiCallBuffer>,
    pub store: Arc<Store>,
}

impl Ctx {
    pub fn flush_calls(&self) {
        if let Err(e) = self.calls.flush(&self.store) {
            tracing::warn!("could not write the API call log: {e}");
        }
    }
}

pub(crate) fn session_for(
    env: &Env,
) -> anyhow::Result<(Arc<SessionManager>, Arc<Governor>, Arc<ApiCallBuffer>)> {
    let governor = Governor::new(GovernorConfig::default());
    let calls = Arc::new(ApiCallBuffer::default());
    let observer: Arc<dyn Observer> = Arc::new(Observers(vec![governor.clone(), calls.clone()]));
    let client = BrainClient::with_observer(&env.brain_url, Some(observer))?;
    let session = SessionManager::new(
        client,
        env.secrets.clone(),
        paths::session_dir(&env.home),
        env.session.clone(),
    );
    Ok((session, governor, calls))
}

/// Restores the session and opens the account database, or explains how to sign in.
pub(crate) async fn signed_in(env: &Env) -> Result<Ctx, Outcome> {
    let (session, governor, calls) = session_for(env).map_err(failure)?;
    match session.restore().await {
        SessionState::Active(active) => {
            let store = Arc::new(
                Store::open(paths::account_db(&env.home, &active.user_id)).map_err(|e| failure(e.into()))?,
            );
            Ok(Ctx {
                session,
                governor,
                calls,
                store,
            })
        }
        state => Err(signed_out(&state)),
    }
}

async fn tag(
    env: &Env,
    handle: Option<&str>,
    off: bool,
    on: bool,
    mode: Option<&str>,
    custom: &[String],
) -> Result<Outcome, Outcome> {
    let ctx = signed_in(env).await?;
    let store = &ctx.store;
    let fail = |e: pw_store::StoreError| failure(anyhow::anyhow!("{e}"));
    if let Some(h) = handle {
        store.set_tag_handle(h).map_err(fail)?;
    }
    if let Some(m) = mode {
        store
            .set_tag_mode(m, (!custom.is_empty()).then_some(custom))
            .map_err(fail)?;
    }
    if off || on {
        store.set_tagging_enabled(on).map_err(fail)?;
    }
    let s = store.tag_state().map_err(fail)?;
    let human = format!(
        "{}{}\n{} tagged on BRAIN · {} waiting for the queue · {} could not be tagged\nIn a SuperAlpha selection: in(tags, \"{}\")",
        s.tags.join(", "),
        if s.enabled { "" } else { "  (tagging is off)" },
        s.tagged,
        s.pending,
        s.failed,
        s.tag
    );
    Ok(Outcome::ok(human, serde_json::to_value(&s).unwrap_or_default()))
}

pub(crate) fn signed_out(state: &SessionState) -> Outcome {
    let why = match state {
        SessionState::Locked { reason, .. } => format!("The BRAIN session is locked ({reason:?})."),
        SessionState::BiometricRequired { .. } => "BRAIN is waiting for a biometric check.".into(),
        _ => "Not signed in to BRAIN.".into(),
    };
    Outcome {
        human: format!("{why} Run `pitwall login`."),
        json: serde_json::json!({ "error": "signed_out", "state": state.clone().masked() }),
        code: EXIT_SIGNED_OUT,
    }
}

pub(crate) fn failure(e: anyhow::Error) -> Outcome {
    Outcome {
        human: format!("error: {e:#}"),
        json: serde_json::json!({ "error": format!("{e:#}") }),
        code: EXIT_FAILURE,
    }
}

/// Runs one command.
pub async fn run(cli: &Cli, env: &Env) -> Outcome {
    let result = match &cli.command {
        Command::Login(args) => account::login(env, args).await,
        Command::Logout { forget } => account::logout(env, *forget).await,
        Command::Status => account::status(env).await,
        Command::Whoami => account::whoami(env).await,
        Command::Quota => account::quota(env).await,
        Command::Doctor => doctor::doctor(env).await,
        Command::Probe { out } => probe::probe(env, out.as_ref()).await,
        Command::Alphas(c) => alphas::run(env, c).await,
        Command::Catalog(c) => catalog::run(env, c).await,
        Command::Sync(c) => sync::run(env, c).await,
        Command::Fx(c) => fx::run(env, c),
        Command::Py(c) => py::run_cmd(env, c).await,
        Command::Mission(c) => research::mission(env, c).await,
        Command::Campaign(c) => research::campaign(env, c).await,
        Command::Task(c) => research::task(env, c).await,
        Command::Run => research::run_queued(env).await,
        Command::Archetype(c) => research::archetype(env, c).await,
        Command::Lesson(c) => research::lesson(env, c).await,
        Command::Hypothesis(c) => ledger::run(env, c).await,
        Command::Rulebook(c) => advisor::rulebook(env, c).await,
        Command::Advisor { dataset, scope, run } => advisor::sheet(env, dataset, scope, *run).await,
        Command::Ai(c) => research::ai(env, c).await,
        Command::Crew(c) => agents::crew(env, c).await,
        Command::Autopilot(c) => agents::autopilot(env, c).await,
        Command::Research(c) => runs::run(env, c).await,
        Command::Osmosis(c) => osmosis::run(env, c).await,
        #[cfg(not(locked_ladder))]
        Command::Ladder(c) => tools::ladder(env, c).await,
        Command::Fields(c) => tools::fields(env, c).await,
        Command::Powerpool(a) => tools::powerpool(env, a).await,
        Command::Super(c) => superalpha::run(env, c).await,
        Command::Pool(c) => pool::run(env, c).await,
        Command::Backup(c) => backup::run(env, c).await,
        Command::License(c) => license::run(env, c),
        Command::Data(c) => backup::data(env, c).await,
        Command::Export(a) => export::run(env, a).await,
        Command::Tag {
            handle,
            off,
            on,
            plain,
            handle_tag,
            custom,
        } => {
            let mode = if *plain {
                Some("plain")
            } else if !custom.is_empty() {
                Some("custom")
            } else if *handle_tag {
                Some("handle")
            } else {
                None
            };
            tag(env, handle.as_deref(), *off, *on, mode, custom).await
        }
        Command::Ask { question, ai, limit } => research::ask(env, &question.join(" "), *ai, *limit).await,
        Command::Log {
            source,
            failures,
            limit,
        } => research::api_log(env, source.as_deref(), *failures, *limit).await,
        Command::Completions { shell } => Ok(completions(*shell)),
        Command::Mcp => research::mcp(env).await,
        Command::Simulate(a) => race::simulate(env, a).await,
        Command::Queue {
            cancel,
            cancel_all,
            source,
            limit,
            concurrency,
            super_limit,
            agnostic_limit,
            lanes,
            agents_tune,
            batch_size,
            notice_sharpe,
            retry,
            watch,
            every,
            until_empty,
        } => {
            let change = race::ConcurrencyChange {
                limit: *concurrency,
                super_limit: *super_limit,
                agnostic_limit: *agnostic_limit,
                lanes: *lanes,
                agents_tune: *agents_tune,
                batch_size: *batch_size,
                notice_sharpe: *notice_sharpe,
            };
            if *watch {
                race::queue_watch(env, *limit, *every, *until_empty).await
            } else if *cancel_all {
                race::queue_cancel_all(env, source.as_deref()).await
            } else {
                race::queue(env, cancel.as_deref(), *limit, change, *retry).await
            }
        }
        Command::Submit {
            alpha_id,
            fetch,
            yes,
            waive,
        } => race::submit(env, alpha_id, *fetch, *yes, waive).await,
        Command::Robustness { alpha_id, run } => race::robustness(env, alpha_id, run).await,
    };
    result.unwrap_or_else(|o| o)
}

fn completions(shell: clap_complete::Shell) -> Outcome {
    use clap::CommandFactory as _;
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "pitwall", &mut script);
    let script = String::from_utf8_lossy(&script).trim_end().to_string();
    Outcome::ok(
        script.clone(),
        serde_json::json!({ "shell": shell.to_string(), "script": script }),
    )
}

/// Reads a command's text input from a file, or standard input for `-` or nothing.
pub(crate) fn read_input(env: &Env, file: Option<&PathBuf>) -> anyhow::Result<String> {
    match file {
        Some(p) if p.as_os_str() != "-" => {
            std::fs::read_to_string(p).map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))
        }
        _ => Ok((env.stdin)()?),
    }
}
