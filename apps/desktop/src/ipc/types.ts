// The contract between the UI and the Rust core. Mirrors the serde types in src-tauri/src/dto.rs and
// pw-session; field names are camelCase on both sides.

export type LockReason =
  | { kind: 'expired' }
  | { kind: 'passwordRejected' }
  | { kind: 'captchaRequired' }
  | { kind: 'unreachable'; detail: string }
  /** The session ended (in use or while closed) and BRAIN wants a biometric check: it starts when you click Verify. */
  | { kind: 'biometricRequired' };

export interface ActiveSession {
  email: string;
  userId: string;
  /** Unix seconds. */
  expiresAt: number;
  permissions: string[];
  renewable: boolean;
  /** False when the OS has no usable credential store: the session then lasts for this run only. */
  persistent: boolean;
}

export type SessionState =
  | { state: 'restoring' }
  | { state: 'signedOut'; email: string | null }
  | { state: 'authenticating'; email: string }
  | { state: 'biometricRequired'; email: string; url: string }
  | ({ state: 'active' } & ActiveSession)
  | { state: 'locked'; email: string; reason: LockReason };

export type ErrorKind = 'locked' | 'invalidCredentials' | 'deviceBound' | 'captcha' | 'network' | 'store' | 'invalid' | 'internal';

export interface CommandError {
  kind: ErrorKind;
  message: string;
}

export interface QueueCounts {
  /** Jobs per state; a job is one request to BRAIN of up to ten simulations. */
  queued: number;
  sending: number;
  sent: number;
  orphaned: number;
  done: number;
  failed: number;
  cancelled: number;
  /** Simulations waiting to be sent (paused campaigns' are counted as held instead). */
  simsQueued: number;
  simsHeld: number;
  /** Simulations BRAIN is running for you right now. */
  simsRunning: number;
}

export interface HomeSummary {
  alphas: number;
  hypotheses: { total: number; active: number };
  queue: QueueCounts;
  /** Simulations left today as last reported by BRAIN, or null before the first simulation. */
  /** `limit` and `reserve` are known once BRAIN has reported a daily limit in this run. */
  quota: { remaining: number; reportedAt: number; limit: number | null; reserve: number | null } | null;
  catalog: { operators: number; fields: number; lastSync: number | null };
  /** RFC 3339 high-water mark of the last alpha sync, or null before the first. */
  alphasSyncedUntil: string | null;
  /** How many mirrored alphas have daily PnL synced. */
  pnl: { withSeries: number; alphas: number };
}

export interface Metrics {
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns: number | null;
  drawdown: number | null;
  margin: number | null;
  longCount: number | null;
  shortCount: number | null;
  pnl: number | null;
}

/** BRAIN's alpha types: a regular alpha is one expression; a SuperAlpha combines your alphas with a selection and a combo expression. */
export type AlphaKind = 'REGULAR' | 'SUPER';

export interface AlphaRow {
  alphaId: string;
  /** `REGULAR` or `SUPER` (null: BRAIN did not say, which means regular). */
  kind: string | null;
  region: string | null;
  delay: number | null;
  universe: string | null;
  neutralization: string | null;
  code: string | null;
  /** A SuperAlpha's parts (its `code` is empty). */
  selection: string | null;
  combo: string | null;
  status: string | null;
  dateCreated: string | null;
  dateSubmitted: string | null;
  name: string | null;
  /** BRAIN's colour mark (RED, YELLOW, GREEN, BLUE, PURPLE) and category, as set on the alpha. */
  color: string | null;
  category: string | null;
  /** A regular alpha's description on BRAIN. */
  description: string | null;
  tags: string[];
  familyHash: string | null;
  is: Metrics | null;
  /** BRAIN's own operator count for a regular alpha, as received. */
  operatorCount?: number | null;
}

/** One submission check as BRAIN last reported it for an alpha. */
export interface CheckRow {
  name: string;
  result: string | null;
  limit: number | null;
  value: number | null;
  date: string | null;
  fetchedAt: number;
}

/** Properties to set on BRAIN. Omitted: unchanged; an empty name, colour or description clears it. Tags are added and removed; others stay. */
export interface PropertyEdit {
  name?: string | null;
  color?: string | null;
  description?: string | null;
  addTags?: string[];
  removeTags?: string[];
}

export interface EditReport {
  changed: number;
  failed: number;
  outcomes: { alphaId: string; ok: boolean; note: string | null }[];
}

export interface Comparison {
  alphas: { alpha: AlphaRow; pnlDays: number; years: { year: number; sharpe: number | null; pnl: number }[] }[];
  /** Daily PnL correlation over the last four years shared; null where a pair lacks PnL. */
  correlation: (number | null)[][];
  years: number[];
}

export interface TagCount {
  tag: string;
  alphas: number;
}

export type AlphaOrder = 'newest' | 'oldest' | 'sharpeDesc' | 'fitnessDesc';

export interface ScreenedAlpha {
  alpha: AlphaRow;
  datasets: string[];
  newDatasets: number;
  recentDatasetUses: number;
  historyYears: number;
  passingChecks: number;
  totalChecks: number;
}

export interface UnsubmittedScreenResult {
  rows: ScreenedAlpha[];
  missingPnl: string[];
  rejectedHistory: number;
}

export interface RepairPlan {
  action?: 'china' | 'negate' | 'repair' | 'unverified' | 'ineligible';
  signControl?: { expression: string; settings: SimSettings } | null;
  failures: { check: CheckRow; diagnosis: string; fieldResearch: boolean;
    variants: { name: string; why: string; expression: string; settings: SimSettings }[] }[];
  inlineExpression: string | null;
  settings: SimSettings | null;
  history: { years: number; observations: number; problem: string | null };
}

export interface AlphaFilter {
  kind?: AlphaKind | null;
  region?: string | null;
  delay?: number | null;
  universe?: string | null;
  status?: string | null;
  familyHash?: string | null;
  minSharpe?: number | null;
  minFitness?: number | null;
  codeContains?: string | null;
  tag?: string | null;
  /** RED, YELLOW, GREEN, BLUE, PURPLE, or NONE for alphas without one. */
  color?: string | null;
  nameContains?: string | null;
  submittedFrom?: string | null;
  submittedThrough?: string | null;
  createdFrom?: string | null;
  createdBefore?: string | null;
  ids?: string[] | null;
  order?: AlphaOrder;
  limit?: number | null;
  offset?: number | null;
}

/** How much of an alpha's Sharpe survives the family search (deflated Sharpe ratio). */
/** `dailyPnl` once the alpha's daily PnL is synced; `annualisedSharpe` (normal returns assumed) before. */
export type IntegrityMethod = 'dailyPnl' | 'annualisedSharpe';

export interface FamilyIntegrity {
  alphaId: string;
  familyHash: string;
  method: IntegrityMethod;
  familySize: number;
  /** Family members whose daily PnL is synced (they enter the effective-trials estimate). */
  familyWithPnl: number;
  rank: number;
  sharpe: number;
  familyBest: number;
  luckBenchmark: number;
  deflated: number;
  psrZero: number;
  observations: number;
  effectiveTrials: number;
  /** Of daily returns; 0 under `annualisedSharpe`. */
  skew: number;
  /** Pearson (not excess) kurtosis of daily returns; 3 under `annualisedSharpe`. */
  kurtosis: number;
  assumptions: string[];
}

/** A daily series: `days` are days since 1970-01-01 (UTC), strictly increasing; `values` are daily PnL in USD. */
export interface Series {
  days: number[];
  values: number[];
}

export type CorrelationScope = 'sameRegion' | 'submitted' | 'all';

export interface Correlated {
  alphaId: string;
  /** Pearson correlation of daily PnL over the last 1,008 shared days. */
  rho: number;
  observations: number;
  sharpe: number | null;
  status: string | null;
}

export interface PnlSyncReport {
  requested: number;
  stored: number;
  /** BRAIN was still computing the record set after waiting; the next run retries. */
  notReady: number;
  /** BRAIN has no PnL for these (e.g. a failed simulation). */
  unavailable: number;
  failed: number;
  /** The run stopped early on HTTP 429; the next run resumes. */
  rateLimited: boolean;
  requests: number;
  withPnl: number;
  alphas: number;
  /** Other record sets stored, by name. */
  setsStored: Record<string, number>;
  /** The run stopped at its API call budget; `left` were not fetched. */
  budgetReached: boolean;
  left: number;
}

/** One of BRAIN's record sets as stored: its columns and rows as BRAIN served them. */
export interface RecordTable {
  name: string;
  title: string;
  columns: { name: string; title: string; type: string }[];
  rows: (number | string | null)[][];
}

export interface StoredSet {
  table: RecordTable;
  fetchedAt: number;
}

export interface AlphaSyncReport {
  listed: number;
  stored: number;
  hashed: number;
  unreadable: number;
  windows: number;
  pages: number;
  from: string;
  until: string;
  total: number;
}

export type FxScope = 'regular' | 'selection' | 'combo';
export type Severity = 'info' | 'warning' | 'error';

export interface FxDiagnostic {
  code: string;
  severity: Severity;
  message: string;
  help: string | null;
  start: number;
  end: number;
  line: number;
  column: number;
  fix: { title: string; replacement: string; start: number; end: number } | null;
}

export interface FxReport {
  simulatable: boolean;
  diagnostics: FxDiagnostic[];
  canonical: { hash: string; familyHash: string; text: string } | null;
  formatted: string | null;
  analysis: {
    operatorCount: number;
    uniqueFields: number;
    fields: { name: string; kind: string; dataset: string | null }[];
    datasets: string[];
    categories: string[];
    maxLookback: number | null;
    powerPoolStructure: boolean;
    singleDataset: boolean | null;
    /** Research structure class (grouping fields excluded). */
    structure: 'singleField' | 'singleDataset' | 'crossDataset' | 'wide' | null;
  } | null;
  /** Earlier alphas in the local mirror with the same semantic hash. */
  duplicates: string[];
}

export interface FxCheckArgs {
  source: string;
  scope: FxScope;
  neutralization: string | null;
  nanHandling: boolean | null;
}

export interface CatalogScope {
  instrumentType: string;
  region: string;
  delay: number;
  universe: string;
}

/** An operator this account may use, with the expression scopes it works in. */
export interface OperatorRow {
  name: string;
  /** `REGULAR`, `SELECTION`, `COMBO`… (empty: BRAIN did not say). */
  scopes: string[];
  category: string | null;
  definition: string | null;
  description: string | null;
  level: string | null;
  available: boolean;
}

/** One of the account's operators, as the compiler reads its definition. */
export interface OperatorRef {
  name: string;
  scopes: string[];
  category: string | null;
  definition: string | null;
  description: string | null;
  /** Parameters a call must give (a placeholder default such as `nth = k` counts). */
  required: string[];
  /** Parameters with a real default a call may leave out. */
  optional: string[];
  /** Parameters given by name only. */
  byName: string[];
  variadic: boolean;
  /** Parameters BRAIN said are required (or by name) in this account's simulations. */
  learned: string[];
  /** BRAIN's level for it (`ALL`: open to every account). */
  level: string | null;
  /**
   * Whether this account uses it: `open` (BRAIN lists it for this account), `confirmed` (an alpha
   * of yours or a simulation that worked uses it), `on` (you turned it on), `denied` (BRAIN refused
   * it here), `off` (you turned it off), `gone` (BRAIN no longer lists it).
   */
  access: 'open' | 'confirmed' | 'on' | 'denied' | 'off' | 'gone';
  usable: boolean;
  accessNote: string | null;
  /** How Pitwall uses it: what it does, and the forms the Ladder and the generators write it in. */
  how: string | null;
  forms: string[];
}

/** An operator of the bundled reference catalog that this account's list does not include. */
export interface ReferenceOnly {
  name: string;
  category: string;
  scopes: string[];
  definition: string;
  description: string;
  documentation: string | null;
}

/** How BRAIN wants an operator's keyword values written here: quoted or bare. */
export interface LearnedQuoting {
  operator: string;
  param: string;
  quoted: boolean;
  message: string;
  at: number;
}

/** What BRAIN said about a parameter in a failed simulation. */
export interface LearnedParam {
  operator: string;
  param: string;
  byName: boolean;
  message: string;
  at: number;
}

/** A keyword value BRAIN refused before. */
export interface LearnedRefusal {
  operator: string;
  keyword: string;
  value: string;
  message: string;
  at: number;
}

export interface OperatorReference {
  operators: OperatorRef[];
  /** Operators of the bundled reference that BRAIN's list for this account does not include. */
  notListed: ReferenceOnly[];
  learned: LearnedParam[];
  refusals: LearnedRefusal[];
  quoting: LearnedQuoting[];
}

export interface FieldHit {
  id: string;
  datasetId: string | null;
  kind: string;
  description: string | null;
  coverage: number | null;
  userCount: number | null;
  alphaCount: number | null;
}

/** Who may use this copy of Pitwall: a licence the owner issued for the signed-in BRAIN account. */
/** A freshly issued licence: the text to send to the person, and who it is for. */
export interface IssuedLicense {
  license: string;
  user: string;
  name: string;
  expires: number | null;
  id?: string | null;
}

/** A licence you issued, in the owner's register. */
export interface IssuedEntry {
  id: string;
  user: string;
  name: string;
  issued: number;
  expires: number | null;
  license: string;
  revoked: { at: number; reason: string } | null;
}

/** The owner's licences and revocations, and whether the revocation list is published. */
export interface OwnerView {
  register: {
    licences: IssuedEntry[];
    accounts: { user: string; at: number; reason: string }[];
    publishedAt: number | null;
    unpublished: boolean;
  };
  /** The releases repo apps read the revocation list from. */
  repo: string;
  /** Why the last publish failed, and how to publish by hand. */
  publishError: string | null;
}

/** One copy of Pitwall that reported in to your check-in service. */
export interface CheckinRow {
  user: string;
  name: string | null;
  licenseId: string | null;
  install: string | null;
  version: string | null;
  os: string | null;
  arch: string | null;
  firstSeen: number | null;
  lastSeen: number | null;
  expires: number | null;
}

export interface CheckinConfig {
  url: string | null;
  hasToken: boolean;
}

/** What pressing Uninstall did. */
export interface UninstallOutcome {
  started: boolean;
  message: string;
}

export interface LicenseStatus {
  state: 'notRequired' | 'signedOut' | 'valid' | 'missing' | 'invalid' | 'expired' | 'wrongAccount' | 'revoked' | 'unchecked' | 'unverified';
  /** The signed-in BRAIN user id: what you send to get a licence. */
  userId: string | null;
  name: string | null;
  licensedUser: string | null;
  /** Unix seconds; null when it never expires. */
  expires: number | null;
  message: string | null;
  /** The licence's own id. */
  licenseId?: string | null;
  /** Whether this copy reports its use (account, app version, system) to its owner. */
  reports?: boolean;
}

/** One method of the research kernel (rules or AI), for the Methods panel. */
export interface ResearchMethod {
  id: string;
  name: string;
  summary: string;
  detail: string;
  /** 'rules' (deterministic) or 'ai' (needs a provider). */
  kind: 'rules' | 'ai';
  /** 'generate', 'rework', 'judge' or 'learn'. */
  stage: 'generate' | 'rework' | 'judge' | 'learn';
  /** Whether it may be turned off (generating and reworking methods); judging and learning always run. */
  toggleable: boolean;
}

export interface AppInfo {
  version: string;
  home: string;
  preview: boolean;
}

// ── Mission Control ─────────────────────────────────────────────────────────────────────────────

export type RunStatus = 'draft' | 'running' | 'paused' | 'completed' | 'stopped' | 'failed' | 'archived';
export type StageName =
  | 'proposed'
  | 'queued'
  | 'simulating'
  | 'simulated'
  | 'screened'
  | 'local'
  | 'robust'
  | 'shortlisted'
  | 'described'
  | 'submitted'
  | 'rejected'
  | 'parked';
export type StructureClass = 'singleField' | 'singleDataset' | 'crossDataset' | 'wide';
export type TaskStateName = 'queued' | 'running' | 'paused' | 'waiting' | 'done' | 'failed' | 'cancelled';

export type CampaignKind = 'regular' | 'superAlpha' | 'ladder';

/** What a SuperAlpha campaign tries; empty lists are written from your alphas when it runs. */
export interface SuperCampaignSpec {
  /** Self SuperAlphas (`true`: every selection keeps `own`, only your alphas) or non-self
   * (`false`); `null` until you choose, and a campaign does not start before you do. */
  own?: boolean | null;
  selections: string[];
  variables: Record<string, string[]>;
  combos: string[];
  minComponents: number;
  selectionLimit: number;
  selectionHandling: string;
}

/** How many alphas get their settings: the same for all, each the Setup Sheet's for its data, or spread across chosen settings in turn. */
export type SettingsPlan =
  | { mode: 'same' }
  | { mode: 'advised' }
  | { mode: 'spread'; universes: string[]; neutralizations: string[]; decays: number[]; truncations: number[] };

export interface CampaignSpec {
  /** Regular alphas from data (the default), SuperAlphas from your alphas, or an Operator Ladder. */
  kind?: CampaignKind;
  superalpha?: SuperCampaignSpec;
  /** What an Operator Ladder runs with (its fields are `fields`). */
  ladder?: LadderSpec;
  scope: { instrumentType: string; region: string; delay: number; universe: string };
  settings: { neutralization: string; decay: number; truncation: number; pasteurization: string; nanHandling: string; unitHandling: string; testPeriod: string | null };
  structures: { structure: StructureClass; share: number }[];
  maxFields: number;
  categories: string[];
  datasets: string[];
  /** Only these fields (empty: any of the datasets'). */
  fields?: string[];
  archetypes: string[];
  minCoverage: number;
  preferUncrowded: boolean;
  budget: { sims: number; simsPerDay: number; aiTokens: number; wallHours: number };
  waveSize: number;
  gates: {
    minSharpe: number;
    minFitness: number;
    minTurnover: number;
    maxTurnover: number;
    minMarginBps: number | null;
    brainChecks: boolean;
    minDeflated: number;
    maxSelfCorrelation: number;
    minRecentSharpe: number | null;
    /** Holdout: the last two years must keep this share of the earlier Sharpe (null: not gated). */
    minHoldoutRatio?: number | null;
    /** Stability by year: share of calendar years with a positive Sharpe (null: not gated). */
    minPositiveYears?: number | null;
    /** No year's Sharpe below this (null: not gated). */
    minYearSharpe?: number | null;
    /** BRAIN's sub-universe check as a gate of its own. */
    subUniverse?: boolean;
    /** Stop simulating an expression family after this many failures with none passing (null: never). */
    familyBurn?: number | null;
    /** Reject results that cannot be trusted: a 2-year Sharpe of 0, or a too-straight PnL. */
    reliability?: boolean;
  };
  stop: { shortlistTarget: number; maxWavesWithoutProgress: number };
  /** `repairs`: a near miss gets one repair chosen by what failed (learned per kind of failure). */
  refine: { enabled: boolean; maxPerSurvivor: number; repairs?: boolean };
  /** Other universes and neutralizations expressions are tried in (survivors only unless `every`). */
  sweep?: SweepSpec;
  generator: GeneratorSpec;
  useAi: boolean;
  hoursUtc: number[];
  /** A theme's limits on every candidate (Power Pool, one dataset, lean); null: none. */
  theme?: ThemeSpec | null;
  /** How candidates get their settings. */
  settingsPlan?: SettingsPlan;
  /** Fields by what they are (prefix, words, type, meaning, crowding, coverage). */
  fieldRules?: FieldRules;
}

/** A time-boxed theme's limits on every candidate. */
export interface ThemeSpec {
  id: string;
  /** At most this many operators, as BRAIN counts them. */
  maxOperators: number | null;
  singleCategory: boolean;
  singleDataset: boolean;
}

export interface ThemePreset {
  id: string;
  label: string;
  description: string;
  theme: ThemeSpec;
}

/** Settings an expression is tried in besides the campaign's own: other universes of the same
 * region and delay (only those whose catalog is fetched) and other neutralizations (only offered
 * ones). Survivors only, unless `every`. */
export interface SweepSpec {
  universes: string[];
  neutralizations: string[];
  every: boolean;
}

/** How fields are preferred: by BRAIN's value score, crowding, coverage, pyramid multiplier… */
export type DataStrategy = 'balanced' | 'valueScore' | 'leastCrowded' | 'coverage' | 'pyramidMultiplier' | 'uniform' | 'untapped';

export interface GeneratorSpec {
  /** Where candidates come from; shares are normalised. */
  sources: { templates: number; grammar: number; mutation: number };
  data: DataStrategy;
  maxPerFamilyPerWave: number;
  maxPerFamily: number;
  excludeOperators: string[];
  /** Kinds of grammar idea (`nesting`, `arithmetic`, `transform`, `logic`) or shape ids; empty: all. */
  shapes?: string[];
  /** Also the datasets' own group fields (not only the common ones). */
  datasetGroups?: boolean;
  /** Expressions the AI Engineer drafts per wave, split across the structures (AI campaigns only). */
  aiDrafts?: number;
}

export interface PlannedCampaign {
  name: string;
  objective: string;
  why: string;
  spec: CampaignSpec;
}

export interface MissionPlan {
  title: string;
  summary: string;
  rationale: string[];
  campaigns: PlannedCampaign[];
  estimatedSims: number;
  estimatedHours: number;
  warnings: string[];
}

export interface Mission {
  id: string;
  intent: string;
  /** `asked` (you said what you want) or `recommended` (Pitwall chose). */
  mode: string;
  plan: MissionPlan;
  planner: string;
  status: RunStatus;
  taskId: string | null;
  deletedAt: number | null;
  createdAt: number;
  updatedAt: number;
  startedAt: number | null;
  finishedAt: number | null;
  /** The autopilot that started it, if one did. */
  autopilotId?: string | null;
}

export interface MissionCard {
  id: string;
  title: string;
  intent: string;
  mode: string;
  status: RunStatus;
  planner: string;
  createdAt: number;
  campaigns: number;
  simsUsed: number;
  simsBudget: number;
  shortlisted: number;
}

export interface RunnerStatus {
  running: boolean;
  message: string;
  updatedAt: number;
}

export interface ResearchOverview {
  crew: string;
  runner: RunnerStatus;
  missions: MissionCard[];
  trash: MissionCard[];
  tasks: { queued: number; running: number; waiting: number; paused: number; failed: number };
  review: number;
  aiTokens24h: number;
}

export interface Campaign {
  id: string;
  missionId: string | null;
  hypothesisId: string | null;
  name: string;
  objective: string;
  kind: string;
  status: RunStatus;
  specVersion: number;
  seed: number;
  taskId: string | null;
  simsUsed: number;
  waves: number;
  stopReason: string | null;
  deletedAt: number | null;
  createdAt: number;
  updatedAt: number;
  startedAt: number | null;
  finishedAt: number | null;
}

export interface Progress {
  done: number;
  total: number | null;
  message: string;
}

export interface Task {
  id: string;
  kind: string;
  title: string;
  state: TaskStateName;
  params: unknown;
  checkpoint: unknown;
  progress: Progress;
  priority: number;
  attempts: number;
  leaseOwner: string | null;
  leaseUntil: number | null;
  waitReason: string | null;
  notBefore: number;
  lastError: string | null;
  parentId: string | null;
  subjectId: string | null;
  createdAt: number;
  updatedAt: number;
  startedAt: number | null;
  finishedAt: number | null;
}

export interface TaskLogEntry {
  id: number;
  at: number;
  level: string;
  message: string;
}

export interface CampaignCard {
  campaign: Campaign;
  funnel: Record<string, number>;
  rejections: [string, number][];
  budget: number;
  task: Task | null;
}

export interface JournalEntry {
  id: number;
  campaignId: string | null;
  missionId: string | null;
  at: number;
  kind: string;
  actor: string;
  message: string;
  data: unknown;
  editable: boolean;
}

export interface MissionDetail {
  mission: Mission;
  plan: MissionPlan;
  campaigns: CampaignCard[];
  journal: JournalEntry[];
}

export interface Candidate {
  id: string;
  campaignId: string;
  specVersion: number;
  wave: number;
  arm: string;
  archetypeId: string | null;
  archetypeVersion: number | null;
  expression: string;
  canonicalHash: string | null;
  familyHash: string | null;
  structure: StructureClass | null;
  fields: string[];
  settings: unknown;
  requestHash: string;
  rationale: string;
  origin: string;
  parentId: string | null;
  stage: StageName;
  rejectGate: string | null;
  trialId: string | null;
  alphaId: string | null;
  metrics: unknown;
  score: number | null;
  description: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface Arm {
  arm: string;
  alpha: number;
  beta: number;
  pulls: number;
  rewards: number;
}

export interface CampaignDetail {
  card: CampaignCard;
  spec: CampaignSpec;
  candidates: Candidate[];
  journal: JournalEntry[];
  arms: Arm[];
}

export interface ReviewItem {
  candidate: Candidate;
  campaignName: string;
  missionId: string | null;
}

export interface Lesson {
  id: string;
  statement: string;
  evidence: unknown;
  scope: unknown;
  status: 'proposed' | 'verified' | 'retired';
  source: string;
  createdAt: number;
  updatedAt: number;
}

/** Where a template came from: built in, written by you, or learned from a candidate that passed. */
export type TemplateOrigin = 'builtin' | 'yours' | 'learned';

export interface Archetype {
  id: string;
  version: number;
  name: string;
  /** `{f1}`, `{f2}` data fields; `{w}`, `{w2}` windows; `{g}` a grouping. */
  template: string;
  slots?: Record<string, unknown>;
  rationale: string;
  expectedSign: number | null;
  horizon: string | null;
  structure: StructureClass;
  categories: string[];
  builtin: boolean;
  enabled: boolean;
  origin?: TemplateOrigin;
  /** The candidate a learned template came from. */
  learnedFrom?: string | null;
}

// ── Template Studio ──────────────────────────────────────────────────────────────────────────────

export interface TemplateSlot {
  name: string;
  kind: 'field' | 'window' | 'group';
  /** Windows or groups the template suggests; fields come from the catalog. */
  choices: string[];
}

export interface CategoryStats {
  category: string;
  tries: number;
  hits: number;
  bestSharpe: number | null;
}

/** A template's record: candidates in campaigns and your Workbench runs together. */
export interface TemplateStats {
  archetypeId: string;
  tries: number;
  simulated: number;
  /** Candidates that passed the local gates; your runs with Sharpe ≥ 1.25 and fitness ≥ 1. */
  hits: number;
  bestSharpe: number | null;
  meanSharpe: number | null;
  lastUsed: number | null;
  byCategory: CategoryStats[];
}

export interface TemplateView {
  template: Archetype;
  slots: TemplateSlot[];
  stats: TemplateStats;
  /** Its hit rate shrunk toward the whole library's (worth ten tries): a new template scores the library's rate. */
  promise: number;
}

export type TemplateFill =
  | { mode: 'manual'; values: Record<string, string[]> }
  | { mode: 'auto'; strategy: DataStrategy; categories: string[]; datasets: string[]; fields?: string[]; datasetGroups?: boolean; rules?: FieldRules; slotData?: Record<string, Pick<DataChoice, 'categories' | 'datasets' | 'fields' | 'rules'> & { kinds?: string[] }> };

export interface TemplateFillRequest {
  templateId: string;
  settings: SimSettings;
  fill: TemplateFill;
  count: number;
  seed?: number | null;
}

/** One filled template, checked like a Workbench simulation. */
export interface TemplateInstance {
  expression: string;
  bindings: Record<string, string>;
  fields: string[];
  category: string | null;
  preflight: Preflight;
}

/** What kind of idea Invent drafts: nesting operators, arithmetic between signals, element-wise
 * transforms, or logic and conditions; `template` when it came from the library. */
export type IdeaKind = 'nesting' | 'arithmetic' | 'transform' | 'logic' | 'template' | 'ai';

/** A dataset in a scope, for choosing the data a simulation may use. */
export interface ScopeDataset {
  underutilized?: boolean | null;
  id: string;
  name: string | null;
  category: string | null;
  coverage: number | null;
  valueScore: number | null;
  userCount: number | null;
  alphaCount: number | null;
  fieldCount: number | null;
  pyramidMultiplier: number | null;
}

/** A field in a scope, with what it measures and, for a VECTOR field, the reducer Pitwall gives it. */
export interface ScopeField {
  underutilized?: boolean | null;
  datasetUnderutilized?: boolean | null;
  id: string;
  kind: string;
  description: string | null;
  datasetId: string | null;
  category: string | null;
  coverage: number | null;
  userCount: number | null;
  alphaCount: number | null;
  /** BRAIN's value score of the field's dataset in this scope (BRAIN scores datasets, not fields). */
  valueScore?: number | null;
  meaning: string;
  reducer: string | null;
  /** Why it is bookkeeping (an id, a timestamp, an update flag…) rather than data, when it is. */
  notSignal?: string | null;
}

/** Fields picked by what they are, in any scope (each empty or null: no limit). */
export interface FieldRules {
  underutilizedDatasets?: boolean;
  underutilizedFields?: boolean;
  /** Only ids starting with one of these. */
  prefixes: string[];
  /** No id starting with one of these. */
  excludePrefixes: string[];
  /** Only fields whose id or description has one of these words. */
  contains: string[];
  /** No field whose id or description has one of these words. */
  excludes: string[];
  /** `MATRIX`, `VECTOR`. */
  kinds: string[];
  /** Pitwall's reading of what the field is: `price`, `size or amount`, `ratio`, `score`, `count`… */
  meanings: string[];
  maxUsers: number | null;
  minAlphas: number | null;
  maxAlphas: number | null;
  /** 0 to 1. */
  minCoverage: number | null;
  /** The least value score of the field's dataset (BRAIN scores datasets, not fields). */
  minValueScore?: number | null;
}

/** The data a simulation may use: categories, then datasets, then fields (each empty: any). */
export interface DataChoice {
  categories: string[];
  datasets: string[];
  fields: string[];
  /** Also the datasets' own group fields (not only industry, subindustry, sector, market…). */
  datasetGroups: boolean;
  /** Fields by what they are, on top of the categories and datasets (ignored when fields are picked one by one). */
  rules?: FieldRules;
}

/** The tag every alpha Pitwall simulates gets on BRAIN. */
export type TagMode = 'handle' | 'plain' | 'custom';

export interface TagState {
  /** The first tag new alphas get (`pitwall_<handle>`, `pitwall`, or your first own tag). */
  tag: string;
  /** Every tag new alphas get. */
  tags: string[];
  mode: TagMode;
  handle: string;
  /** Your own tags (kept when another mode is chosen). */
  custom: string[];
  enabled: boolean;
  tagged: number;
  pending: number;
  failed: number;
}

export interface InventRequest {
  settings: SimSettings;
  count: number;
  strategy: DataStrategy;
  categories: string[];
  datasets: string[];
  fields: string[];
  datasetGroups: boolean;
  rules?: FieldRules;
  /** `singleField`, `singleDataset`, `crossDataset`; empty: all three. */
  structures: string[];
  /** Kinds (or grammar shape ids) to use; empty: all. */
  kinds: string[];
  /** Also fill templates from the library. */
  templates: boolean;
  /** Also ask the AI Engineer, split across the structures (when a provider is connected). */
  ai?: boolean;
  /** How many of the ideas the Engineer drafts (default: half of `count`). */
  aiCount?: number | null;
  /** A theme preset id (`power-pool`, `single-dataset`, `lean`) every idea keeps within. */
  theme?: string | null;
  seed: number;
}

/** Ideas, and who drafted the AI ones (or why there are none). */
export interface Invented {
  ideas: Idea[];
  /** `rules (…why)` when no provider drafted; otherwise the crew that did. */
  crew: string;
  aiIdeas: number;
  /** Drafts the Engineer wrote that were dropped (did not compile here, wrong structure or data, seen before). */
  aiDropped: number;
  /** Why nothing could be drafted, when that is known. */
  notes?: string[];
  /** The AI Engineer was asked and could not answer (the rules drafted instead), and why. */
  aiError?: string | null;
}

/** "Write with AI": what to write, for which scope, from which idea. */
export interface WriteRequest {
  superGoal?: 'combo' | 'atom' | 'powerPool' | 'both';
  kind: 'alpha' | 'superalpha';
  settings: SimSettings;
  idea: string;
  count?: number;
  structures?: StructureClass[];
  categories?: string[];
  datasets?: string[];
  fields?: string[];
  /** SuperAlphas: self (`own` in every selection) or non-self; null leaves them as written. */
  own?: boolean | null;
}

export interface WrittenDraft {
  expression: string;
  selection: string | null;
  combo: string | null;
  rationale: string;
  preflight: Preflight;
}

export interface Written {
  drafts: WrittenDraft[];
  dropped: number;
  crew: string;
  /** Why nothing could be written (no provider, a failure). */
  error: string | null;
}

/** One thing a result's numbers say: a failing or warning check, Sharpe by year, integrity, a lint. */
export interface ExplainFinding {
  /** The check's name (`LOW_SHARPE`…) or the measure (`statistics`, `yearly`, `integrity`, `lint`). */
  topic: string;
  level: 'fail' | 'warn' | 'ok';
  text: string;
  /** What usually helps; empty when nothing needs fixing. */
  remedy: string;
}

/** A rewrite the Analyst proposed that passed the checks. */
export interface ExplainRewrite {
  expression: string;
  settings: SimSettings;
  change: string;
  why: string;
  preflight: Preflight;
}

export interface Explanation {
  alphaId: string;
  expression: string;
  settings: SimSettings | null;
  findings: ExplainFinding[];
  /** The Analyst's diagnosis; null without AI or when it cited numbers it was not given. */
  diagnosis: string | null;
  rewrites: ExplainRewrite[];
  /** Rewrites dropped by the checks. */
  dropped: number;
  crew: string;
  /** Why there is no AI diagnosis, when there is none. */
  error: string | null;
}

export type CoverageState = 'active' | 'gap' | 'worked' | 'quiet';

export interface CoverageCell {
  region: string;
  delay: number;
  category: string;
  /** Simulations in the window whose expression uses this category. */
  simulated: number;
  /** Of those, results with Sharpe ≥ 1.25 and fitness ≥ 1. */
  good: number;
  live: number;
  thisQuarter: number;
  multiplier: number | null;
  offered: boolean;
  state: CoverageState;
}

export interface CoverageMap {
  quarter: string;
  days: number;
  rows: [string, number][];
  categories: string[];
  labels: Record<string, string>;
  cells: CoverageCell[];
  simulations: number;
  placed: number;
}

/** A data field no alpha has used (free to simulate: BRAIN does not count it against the daily limit). */
export interface FreeField {
  id: string;
  kind: string;
  coverage: number | null;
  valueScore: number | null;
}

export interface FreeDataset {
  dataset: string;
  name: string | null;
  fields: FreeField[];
}

/** Where free (uncounted) simulations are in a scope. */
export interface FreeFieldReport {
  scope: string;
  /** Free fields in all. */
  total: number;
  /** By dataset, the most free fields first. */
  byDataset: FreeDataset[];
  /** The PV1 price-and-volume fields BRAIN allows beside unused ones. */
  pv1Support: string[];
}

/** One operator change that has improved a metric, in a region and data category. */
export interface OperatorWin {
  region: string;
  category: string;
  /** The operator replaced (`(added)` when the change only added one). */
  fromOp: string;
  /** The operator brought in. */
  toOp: string;
  metric: string;
  /** How often the change improved the metric, out of how often it was tried. */
  wins: number;
  trials: number;
  /** Average improvement over the wins. */
  avgGain: number;
}

/** What the research ledger has taught about operator changes in a region (or all regions). */
export interface Learnings {
  region: string | null;
  days: number;
  /** Offspring-parent pairs read. */
  pairs: number;
  /** The changes that have helped, best win rate first. */
  wins: OperatorWin[];
  /** The changes that have hurt more often than they helped, worst first — what to avoid. For a harm, `wins` counts how often it hurt and `avgGain` is the average size of that harm. */
  harms: OperatorWin[];
}

export interface Idea {
  expression: string;
  rationale: string;
  kind: IdeaKind;
  /** The grammar shape or template it came from. */
  source: string;
  fields: string[];
  operators: string[];
  preflight: Preflight;
}

export interface TemplateRunRequest {
  templateId: string;
  settings: SimSettings;
  instances: { expression: string; bindings: Record<string, string>; category: string | null }[];
  label?: string | null;
  again?: boolean;
}

/** An expression as a template: fields, windows and groups became slots. */
export interface Templatized {
  template: string;
  structure: StructureClass;
  bindings: Record<string, string>;
  slots: Record<string, unknown>;
  categories: string[];
}

export interface TemplateDraft {
  /** Set to save a new version of one of your templates. */
  id?: string | null;
  name: string;
  template: string;
  rationale: string;
  structure?: StructureClass | null;
  categories?: string[];
  horizon?: string | null;
  windows?: number[];
}

/** A template being written, checked before it is saved. */
export interface TemplateCheck {
  problems: string[];
  /** The template with sample values in its slots. */
  example: string;
  fields: number;
  structure: string;
}

export interface TemplateCampaignRequest {
  templateIds: string[];
  settings: SimSettings;
  strategy: DataStrategy;
  categories: string[];
  datasets: string[];
  sims: number;
  useAi: boolean;
}

export type PrivacyMode = 'off' | 'localOnly' | 'providerMetadata' | 'providerFull';

/** One line of the API log: a BRAIN call or an AI provider's. */
export interface ApiLogRow {
  ts: number;
  /** `brain`, or the AI provider's id. */
  source: string;
  kind: 'brain' | 'ai';
  /** The endpoint, or the AI feature and model. */
  what: string;
  status: number | null;
  ok: boolean;
  latencyMs: number | null;
  tokens: number | null;
  sent: string | null;
  response: string | null;
}

export interface ApiLogPage {
  rows: ApiLogRow[];
  sources: string[];
}

export interface AiSettings {
  /** The default provider's id: `anthropic`, `local`, or one you set up. */
  provider: string;
  privacy: PrivacyMode;
  deepModel: string | null;
  fastModel: string | null;
  dailyTokens: number;
  localUrl: string | null;
  /** Providers you set up besides the built-in Claude and Ollama ones. */
  providers: ProviderConfig[];
  /** A second model reviews the first when more than one provider is connected. */
  crossReview: boolean;
  /**
   * The general model: provider and model for requests that are not a crew role's job (Ask
   * Pitwall, explanations, field profiles, Python translation). Both null: the role answers.
   */
  generalProvider: string | null;
  generalModel: string | null;
}

export type ProviderApi = 'anthropic' | 'openAi' | 'ollama';

/** A service Pitwall can talk to. */
export interface Preset {
  id: string;
  label: string;
  api: ProviderApi;
  base: string;
  needsKey: boolean;
  jsonSchema: boolean;
  local: boolean;
  maxTokensField: string;
  note: string;
  /** Serves many vendors' models behind one key: each crew role can use a different vendor's model. */
  aggregator: boolean;
}

/** A provider you set up from a preset; its key lives in the OS credential store under its id. */
export interface ProviderConfig {
  id: string;
  preset: string;
  baseUrl: string | null;
  jsonSchema: boolean | null;
  local: boolean | null;
  enabled: boolean;
  /** The deep model chosen for this provider; null: Pitwall picks the newest most capable. */
  deepModel?: string | null;
  /** The fast model chosen for this provider; null: the deep one. */
  fastModel?: string | null;
}

export interface ProviderView {
  config: ProviderConfig;
  label: string;
  base: string;
  local: boolean;
  needsKey: boolean;
  keyStored: boolean;
  default: boolean;
  builtin: boolean;
}

/** An agent's charter: assignment, instructions (allowed, out of scope, quality bar) and resources. */
export interface Charter {
  role: string;
  goal: string;
  allowed: string[];
  outOfScope: string[];
  qualityBar: string[];
  tools: string[];
  handsOffTo: string[];
  stopWhen: string;
  askBefore: string[];
  budgetTokens: number;
}

export interface RoleView {
  role: string;
  label: string;
  enabled: boolean;
  /** The provider set for the role; null: the default, or the cross-review choice. */
  provider: string | null;
  model: string | null;
  budget: number | null;
  defaultBudget: number;
  sendsExpressions: boolean;
  tier: 'deep' | 'fast';
  /** Where its requests go as things stand (set, cross-review, or the default provider). */
  routeProvider: string;
  /** The model there: the role's own, else the provider's deep or fast choice; null: Pitwall picks. */
  routeModel: string | null;
  /** Why, in words. */
  routeNote: string;
}

export interface AiOverview {
  settings: AiSettings;
  /** Whether the default provider's key is stored. */
  keyStored: boolean;
  crew: string;
  tokens24h: number;
  roles: RoleView[];
  providers: ProviderView[];
  presets: Preset[];
  charters: Record<string, Charter>;
}

export type MessageKind = 'brief' | 'proposal' | 'critique' | 'question' | 'answer' | 'handoff' | 'decision' | 'lesson' | 'note' | 'stop';

/** One message on the crew's board. */
export interface CrewMessage {
  id: number;
  thread: string;
  fromRole: string;
  toRole: string;
  kind: MessageKind;
  body: string;
  data: unknown;
  provider: string | null;
  model: string | null;
  createdAt: number;
}

export interface ThreadView {
  thread: string;
  messages: number;
  lastAt: number;
  title: string;
  kind: 'global' | 'autopilot' | 'mission' | 'campaign' | 'other';
}

export interface AutopilotCharter {
  goal: string;
  targetShortlisted: number;
  maxSims: number;
  simsPerMission: number;
  simsPerDay: number;
  maxMissions: number;
  maxHours: number;
  maxAiTokens: number;
  stopAfterDryMissions: number;
  regions: string[];
  categories: string[];
  /** Datasets it may use (empty: any of the categories'). */
  datasets?: string[];
  /** Fields it may use (empty: any of the datasets'). */
  fields?: string[];
  datasetGroups?: boolean;
  /** Fields by what they are, in every scope it chooses. */
  fieldRules?: FieldRules;
  dataStrategies: DataStrategy[];
  sources: GeneratorSpec['sources'] | null;
  structures: { structure: StructureClass; share: number }[];
  useAi: boolean;
  /** Other universes and neutralizations to try survivors in (null: the agents choose). */
  sweep?: SweepSpec | null;
  /** SuperAlpha missions, only when you ask for them (off by default): every third mission. */
  superalphas?: boolean;
  /** With SuperAlphas on: self (`true`, every selection keeps `own`) or non-self (`false`). Until
   * you choose, no SuperAlpha mission starts. */
  superOwn?: boolean | null;
  /** Each mission is filed under a research hypothesis it writes (a draft in Research). */
  hypotheses?: boolean;
}

export interface Autopilot {
  id: string;
  name: string;
  charter: AutopilotCharter;
  status: RunStatus;
  taskId: string | null;
  stopReason: string | null;
  missions: number;
  deletedAt: number | null;
  createdAt: number;
  updatedAt: number;
  startedAt: number | null;
  finishedAt: number | null;
}

export interface AutopilotStatus {
  autopilot: Autopilot;
  charter: AutopilotCharter;
  simsUsed: number;
  shortlisted: number;
  missions: { id: string; title: string; intent: string; status: RunStatus; sims: number; shortlisted: number }[];
  runningMissions: number;
  task: Task | null;
}

export type AutopilotAction = 'start' | 'pause' | 'resume' | 'stop' | 'delete' | 'restore';

/** What testing a provider and model found. */
export interface ModelProbe {
  provider: string;
  local: boolean;
  model: string | null;
  modelsListed: number;
  listMs: number;
  answerMs: number | null;
  /** The model answered with the JSON asked for. */
  ok: boolean;
  /** The model declares structured outputs. */
  structured: boolean;
  reply: string;
  error: string | null;
  hint: string | null;
  /** Models tried first that this key cannot use, each with why (the crew skips them too). */
  skipped: string[];
}

export interface ModelInfo {
  id: string;
  displayName: string;
  createdAt: string | null;
  maxInputTokens: number | null;
  maxTokens: number | null;
  capabilities: unknown;
}

export interface AiCallRow {
  id: number;
  ts: number;
  provider: string;
  model: string;
  feature: string;
  inputTokens: number;
  outputTokens: number;
  cacheReadTokens: number;
  costEstimate: number | null;
  privacyMode: string;
  payloadPreview: string | null;
  /** The start of what came back, or why the request failed. */
  responsePreview: string | null;
  ok: boolean;
}

/** What one provider's model used over a window (the usage meter). */
export interface AiUsage {
  provider: string;
  model: string;
  calls: number;
  failures: number;
  /** Failures that read as a rate limit or quota. */
  rateLimited: number;
  inputTokens: number;
  outputTokens: number;
  lastTs: number;
}

/** AI usage over the last 24 hours and the last 7 days. */
export interface AiUsageView {
  day: AiUsage[];
  week: AiUsage[];
}

export type MissionAction = 'pause' | 'resume' | 'stop' | 'delete' | 'restore' | 'purge';
export type TaskAction = 'pause' | 'resume' | 'retry' | 'cancel' | 'delete' | 'priority';

// ── Osmosis ──────────────────────────────────────────────────────────────────────────────────────

export type OsmosisMethod =
  | { kind: 'equalWeight' }
  | { kind: 'equalRisk' }
  | { kind: 'hrp' }
  | { kind: 'maxSharpe' }
  /** Fitted on `window − test` days, judged on the last `test`, and walked forward over up to `folds` earlier test periods. */
  | { kind: 'optimised2y'; window: number; test: number; folds?: number }
  | { kind: 'osBased'; minDays: number }
  | { kind: 'turnoverBuckets' }
  | { kind: 'blend'; methods: OsmosisMethod[] };

export interface OsmosisConstraints {
  totalPoints: number;
  minAlphas: number;
  maxWeight: number;
  minWeight: number;
  window: number;
  minInvestability: number;
  uniqueBelow: number;
  pruneDrawdownCorr: number | null;
  /** At most this many alphas get points: the ones the method weights most (never fewer than
   * `minAlphas`). Unset: every alpha that passes the filters. */
  maxAlphas?: number | null;
}

export interface OsmosisOptions {
  constraints: OsmosisConstraints;
  novemberReview?: boolean;
  methods: OsmosisMethod[];
  maxChange: number;
  /** Allocate to the scope's SuperAlphas too (off: regular alphas only). */
  includeSuper?: boolean;
  /** Tiered pick: only this many alphas get points (out-of-sample quality first). */
  pick?: number | null;
  /** Correlation cap: no two alphas' daily PnL correlate more than this. */
  maxCorrelation?: number | null;
}

/** Osmosis allocates per region and delay: `scope.universe` is empty and `universes` lists the
 * universes its alphas are in. */
export interface OsmosisScope {
  scope: CatalogScope;
  label: string;
  universes: string[];
  alphas: number;
  withPnl: number;
  currentPoints: number;
  /** Live regular alphas (the allocation), and how many have daily PnL. */
  regular: number;
  regularWithPnl: number;
  /** Live SuperAlphas (allocated only when you include them), and how many have daily PnL. */
  supers: number;
  superWithPnl: number;
}

export interface OsmosisAlpha {
  alphaId: string;
  osStart: string | null;
  sharpe: number | null;
  turnover: number | null;
  investabilityRatio: number | null;
  currentPoints: number | null;
  hasPnl: boolean;
  kind: 'REGULAR' | 'SUPER';
}

export interface OsmosisDiagnostics {
  sharpe: number;
  fitSharpe: number | null;
  testSharpe: number | null;
  baselineTestSharpe: number | null;
  accepted: boolean | null;
  /** The optimiser's walk-forward test periods, the latest first. */
  folds?: OsmosisFold[];
  excluded: [string, string][];
  notes: string[];
}

/** One walk-forward test period: weights fitted on the days before it, judged on it against equal risk. */
export interface OsmosisFold {
  /** First and last day of the test period (days since 1970-01-01). */
  from: number;
  to: number;
  fitDays: number;
  testSharpe: number;
  baselineSharpe: number;
}

export interface OsmosisAllocation {
  method: OsmosisMethod;
  weights: [string, number][];
  points: [string, number][];
  diagnostics: OsmosisDiagnostics;
}

export interface OsmosisMethodResult {
  method: OsmosisMethod;
  label: string;
  allocation: OsmosisAllocation | null;
  error: string | null;
  recentSharpe: number | null;
  moved: number | null;
  /** Mean absolute pairwise correlation of the allocated alphas' daily PnL (lower is more diverse); null with fewer than two or too little history. */
  innerCorrelation: number | null;
  contribution?: {
    commonOsDays: number;
    rows: { alphaId: string; sharpeDelta: number; drawdownDelta: number; concentrationDelta: number; positiveWindows: number; windows: number }[];
  } | null;
}

export interface OsmosisComparison {
  novemberScreen?: { screened: number; eligible: number; eligibleMissingPnl: number; weak: number; missingMetrics: number; provisionalSelected?: string[]; isOnly?: boolean } | null;
  scope: CatalogScope;
  label: string;
  alphas: OsmosisAlpha[];
  missingPnl: string[];
  results: OsmosisMethodResult[];
  recommended: number | null;
  why: string[];
  currentTotal: number;
  currentInnerCorrelation?: number | null;
  currentRecentSharpe?: number | null;
  nextLock: string;
}

export interface OsmosisView {
  comparison: OsmosisComparison;
  explanation: string | null;
  explainedBy: string | null;
}

export interface ShadowAllocation {
  book: { startedAt: number; baseline: [string, number][]; challenger: [string, number][] };
  sharedDays: number;
  missingPnl: number;
  baselineSharpe: number | null;
  challengerSharpe: number | null;
  baselineDrawdown: number;
  challengerDrawdown: number;
  eligibleForReview: boolean;
}

export interface OsmosisPlan {
  id: string;
  lockDate: string;
  method: string;
  params: { scope?: CatalogScope; method?: OsmosisMethod; options?: OsmosisOptions };
  allocations: { alphaId: string; points: number; previous: number }[];
  metrics: { sharpe?: number; testSharpe?: number | null; recentSharpe?: number | null; moved?: number; limitedBy?: number | null; why?: string[] };
  status: 'draft' | 'applied' | 'superseded';
  review?: { completedWrites: number; interruptedWrite: boolean; verified: boolean } | null;
  appliedAt: number | null;
  createdAt: number;
  updatedAt: number;
}

/** The reviewed point differences and the result of applying and verifying them. */
export interface OsmosisApplyReport {
  verified?: boolean;
  completedWrites?: number;
  dryRun: boolean;
  /** Whether the scope's points were re-read from BRAIN before calculating the diff. */
  refreshed: boolean;
  /** Every alpha holding points at the time of review. */
  holding: [string, number][];
  /** [alpha, points now, points in the plan] for every alpha whose points change. */
  changes: [string, number, number][];
  unchanged: number;
  /** Alphas outside the plan holding points: cleared and left at None. */
  othersHolding: [string, number][];
  cleared: number;
  set: number;
  patched: number;
  failed: [string, string][];
  /** Reserved for older reports. */
  substituted: [string, string, number][];
  /** Points the scope holds afterwards (in a dry run: would hold). */
  totalAfter: number;
}

/** Everything the UI can ask of the core. */

// ── Data: what the account may use, and sync jobs ────────────────────────────────────────────────

/** One instrument type, region and delay the account may use, as BRAIN reports it. */
export interface AccessRow {
  instrumentType: string;
  region: string;
  delay: number;
  universes: string[];
  neutralizations: string[];
  fetchedAt: number;
}

/** How much of the catalog and of your alphas is stored for one scope. */
export interface ScopeStatus {
  scope: CatalogScope;
  label: string;
  datasets: number;
  fields: number;
  categories: string[];
  datasetsFetchedAt: number | null;
  fieldsFetchedAt: number | null;
  alphas: number;
  alphasWithPnl: number;
}

export interface DataOverview {
  access: AccessRow[];
  accessFetchedAt: number | null;
  scopes: ScopeStatus[];
  alphas: number;
  /** Statuses your mirrored alphas have, most common first. */
  statuses: string[];
  pnl: { withSeries: number; alphas: number };
  operators: number;
  alphasSyncedUntil: string | null;
  jobs: Task[];
  runner: RunnerStatus;
}

/** A slice of your alphas; every part optional (empty: all alphas). */
export interface AlphaScope {
  instrumentType?: string | null;
  region?: string | null;
  delay?: number | null;
  universe?: string | null;
  status?: string | null;
}

export type CatalogMode = { kind: 'all' } | { kind: 'missing' } | { kind: 'stale'; days: number };

/**
 * Which alphas a fetch lists: `submitted` (the default: live and decommissioned, over their whole
 * history; the live ones also get daily PnL, as Portfolio needs them), `unsubmitted` (only when
 * asked, usually filtered) or `all`.
 */
export type AlphaSet = 'submitted' | 'unsubmitted' | 'all';

/** Filters on top of the set and slice: dates and type are asked of BRAIN; a minimum Sharpe or fitness keeps weaker alphas out of the warehouse. */
export interface AlphaFetchFilter {
  /** RFC 3339. */
  createdFrom?: string | null;
  createdBefore?: string | null;
  kind?: AlphaKind | null;
  minSharpe?: number | null;
  minFitness?: number | null;
}

export type SyncJob =
  | { job: 'access' }
  /** Your account's own figures from BRAIN: pyramid counts and multipliers, daily simulations (the streak) and submissions, your Genius level. */
  | { job: 'account' }
  | { job: 'keeperCorrelations'; alphaIds: string[] }
  | { job: 'catalog'; scopes: CatalogScope[]; fields: boolean; mode: CatalogMode; datasets: string[]; /** Fetch every universe separately instead of sharing a dataset's fields across universes. */ exact?: boolean }
  | { job: 'alphas'; full: boolean; scope: AlphaScope; set?: AlphaSet; filter?: AlphaFetchFilter; /** Do not fetch daily PnL for live submitted alphas. */ skipPnl?: boolean }
  | {
      job: 'pnl';
      limit: number | null;
      alphaIds: string[];
      scope: AlphaScope;
      refresh: boolean;
      /** Also refetch PnL fetched more than this many days ago. */
      staleDays?: number | null;
      /** BRAIN's other record sets for the same alphas (and those lacking them): `yearly-stats`, `turnover`. */
      sets?: string[];
      /** Stop after this many API calls; the rest waits for the next run. */
      maxRequests?: number | null;
    };

export interface Choice {
  value: string | number | boolean;
  label: string;
}

/** One simulation setting as BRAIN describes it for a scope. */
export interface SettingSpec {
  name: string;
  label: string;
  kind: string;
  choices: Choice[];
  extra: Record<string, unknown>;
}

/** A settings form built from the account's own options. */
export interface SettingsForm {
  /** The alpha type the form is for, and the types this account is offered: each has its own settings. */
  alphaType: AlphaKind;
  alphaTypes: AlphaKind[];
  /** The scope the form is for: the asked parts where offered, else the first offered choice. */
  instrumentType: string;
  region: string;
  delay: number;
  universe: string;
  instrumentTypes: string[];
  regions: string[];
  delays: number[];
  universes: string[];
  fields: SettingSpec[];
}

export interface FormQuery {
  /** `REGULAR` (default) or `SUPER`. */
  alphaType?: AlphaKind | null;
  instrumentType?: string | null;
  region?: string | null;
  delay?: number | null;
  universe?: string | null;
}


// ── Race Control: simulate, queue, submit ────────────────────────────────────────────────────────

/** BRAIN simulation settings, as sent. Values come from the account's settings form. */
export interface SimSettings {
  instrumentType: string;
  region: string;
  universe: string;
  delay: number;
  decay: number;
  neutralization: string;
  truncation: number;
  pasteurization: string;
  unitHandling: string;
  nanHandling: string;
  language: string;
  visualization: boolean;
  testPeriod?: string | null;
  [extra: string]: unknown;
}

/** One finding of the Python checks. */
export interface PyDiagnostic {
  code: string;
  severity: 'error' | 'warning';
  message: string;
  /** 1-based. */
  line: number;
  fix: string | null;
}

/** A Python alpha checked against BRAIN's documented rules. */
export interface PyReport {
  diagnostics: PyDiagnostic[];
  function: string | null;
  /** Data fields it reads, in order of first use. */
  fields: string[];
  lines: number;
}

export interface HarnessOptions {
  lookback: number;
  days: number;
  instruments: number;
  timeoutSecs: number;
  /** Empty: PITWALL_PYTHON, then python3, then python. */
  python: string;
}

/** Pitwall's own Python environment, with NumPy, in its data folder. */
export interface PythonSetup {
  python: string;
  pythonVersion: string;
  numpy: string;
}

export interface HarnessReport {
  ok: boolean;
  python: string | null;
  numpy: string | null;
  daysRun: number;
  meanMs: number | null;
  maxMs: number | null;
  nanShare: number | null;
  error: { kind: string; message: string; day: number | null; line: number | null } | null;
  warnings: string[];
}

/** What the rules made of a Fast Expression on the way to Python. */
export interface RulesTranslation {
  code: string | null;
  lookback: number;
  fields: string[];
  unsupported: string[];
  notes: string[];
}

export type ControlStatus = 'inControl' | 'watch' | 'outOfControl' | 'tooNew' | 'noBaseline';

/** One week on a control chart (`week`: its Monday, days since 1970-01-01). */
export interface WeekPoint {
  week: number;
  pnl: number;
  days: number;
  baseline: boolean;
  ewma: number | null;
  ewmaLcl: number | null;
  cusum: number | null;
}

export interface ControlSignal {
  /** `3sigma`, `2of3`, `run`, `ewma`, `cusum`, `volatility`. */
  rule: string;
  week: number;
  current: boolean;
  message: string;
}

export interface ControlChart {
  status: ControlStatus;
  points: WeekPoint[];
  center: number | null;
  sigma: number | null;
  cusumLimit: number | null;
  signals: ControlSignal[];
  isSharpe: number | null;
  osSharpe: number | null;
  baselineWeeks: number;
  osWeeks: number;
}

export interface AlphaControl {
  alphaId: string;
  region: string | null;
  delay: number | null;
  universe: string | null;
  name: string | null;
  dateSubmitted: string | null;
  chart: ControlChart;
}

/** Process control across your live alphas, most urgent first. */
export interface ControlWatch {
  alphas: AlphaControl[];
  withoutPnl: string[];
}

/** A Fast Expression written as a Python alpha, checked against BRAIN's Python rules. */
export interface PyTranslation {
  code: string | null;
  /** `rules` or the crew that wrote it. */
  by: string | null;
  lookback: number;
  report: PyReport | null;
  rules: RulesTranslation;
  aiNotes: string | null;
  aiError: string | null;
}

/** A field (or a whole dataset) treated as another type than the listings say. */
export interface KindCorrection {
  /** `field:<id>` or `dataset:<id>`. */
  target: string;
  kind: 'MATRIX' | 'VECTOR';
  /** `you`, or `learned` from BRAIN's refusals. */
  source: 'you' | 'learned';
  reason: string | null;
  at: number;
}

/** What an alpha is reworked for: a lower correlation, a lower turnover, or a drawdown below its returns. */
export type ReworkGoal = 'correlation' | 'turnover' | 'drawdown';

/** An alpha to lower the correlation (or turnover, or drawdown) of. */
export interface DecorrelateOriginal {
  alphaId: string;
  expression: string;
  settings: SimSettings | null;
  status: string | null;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns?: number | null;
  drawdown?: number | null;
  /** Its strongest correlation with a live alpha (local daily PnL), when known. */
  maxLiveRho: number | null;
  maxLiveWith: string | null;
}

/** The same idea with its signal distributed differently. */
export interface DecorrelateVariant {
  expression: string;
  /** `history`, `smooth`, `group`, `shape`, `tails`, `factor`, `condition`, `horizon`, `wrap`; for turnover `smooth`, `hold`, `target`; for drawdown `clip`, `bound`, `smooth`; `settings` for the alpha as it is with other settings. */
  kind: string;
  change: string;
  why: string;
  /** Settings of its own, for a variant that changes the settings rather than the code. */
  settings?: SimSettings;
  /** How it was made: `rewrite`, `wrap`, `settings` or `genetic`. */
  method: 'rewrite' | 'wrap' | 'settings' | 'genetic' | 'field';
}

/** An operator that can take a site's place. */
export interface GeneticReplacement {
  operator: string;
  category: string | null;
  /** Same family as the operator it replaces (time series for time series…). */
  sameFamily: boolean;
  /** Takes one more input, paired with a transformation of the same input. */
  moreInputs: boolean;
}

/** One operator call in an alpha, parents before children. */
export interface GeneticSite {
  index: number;
  operator: string;
  category: string | null;
  inputs: number;
  lookback: number | null;
  group: string | null;
  keywords: string[];
  /** `1 input · lookback 21`. */
  shape: string;
  text: string;
  replacements: GeneticReplacement[];
}

/** What an alpha is made of: the data it reads (the only data any variant may read) and its operator calls. */
export interface Anatomy {
  fields: string[];
  sites: GeneticSite[];
}

/** What genetic engineering breeds: chosen sites (none: all) replaced one at a time or all at once. */
export interface GeneticSpec {
  sites: number[];
  choices: { site: number; operator: string }[];
  mode: 'one' | 'all';
  sameFamily: boolean;
  moreInputs: boolean;
  count: number;
  seed: number;
  /** Only these operators may come in; empty or missing: any the account uses. */
  only?: string[];
  /** Replace only these operators of the expression (by name); empty or missing: every one. */
  replaceOps?: string[];
  /** Datafields to carry the structure onto: each swapped in for a field of the same kind the
   * alpha reads, one offspring per field. Empty or missing: the data is left as written. */
  swapFields?: string[];
}

export interface DecorrelatePlan {
  original: DecorrelateOriginal;
  variants: DecorrelateVariant[];
  anatomy: Anatomy;
  replacementKinds?: ('MATRIX' | 'VECTOR')[];
  /** The field the rewrites pair the alpha with. */
  field: string | null;
}

/** One simulated variant, compared with the original and with your live alphas. */
export interface DecorrelateRow {
  trialId: string;
  alphaId: string | null;
  expression: string;
  state: string;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns?: number | null;
  drawdown?: number | null;
  /** It passes the other bars (Sharpe 1.25, fitness 1, turnover 1–70%, drawdown below returns). */
  passesBars?: boolean;
  /** BRAIN's checks were run on it. */
  checked?: boolean;
  /** The checks BRAIN failed it on, and those it warned about or has not decided. */
  failedChecks?: string[];
  openChecks?: string[];
  rhoOriginal: number | null;
  pnlDependence?: { observations: number; spearman: number | null; recentPearson: number | null; jointLossRate: number } | null;
  overlap?: {
    reference: string;
    sharedFields: string[];
    sharedDatasets: string[];
    pnl: { observations: number; spearman: number | null; recentPearson: number | null; jointLossRate: number; expectedJointLossRate: number } | null;
    directions: string[];
  } | null;
  maxLiveRho: number | null;
  maxLiveWith: string | null;
  needsPnl: boolean;
}

export interface DecorrelateComparison {
  original: DecorrelateOriginal;
  /** Least correlated with your live alphas first. */
  rows: DecorrelateRow[];
  missingPnl: string[];
  /** The daily-PnL fetch queued, when one was. */
  job: string | null;
}

/** A research batch of Python alphas (the operator kit's research loop). */
export interface PyBatchRequest {
  settings: SimSettings | null;
  /** Matrix fields to fill the ideas' placeholders with. */
  fields?: string[];
  /** reversion, momentum, volume, volatility, value, quality, growth, analyst, sentiment, model, ml, explore. */
  directions?: string[];
  /** Your own ideas: X, Y, Z are filled from the fields; real field names work too. */
  expressions?: string[];
  composeStarts?: string[];
  composeLayers?: string[][];
  /** Trials whose best results become the next round. */
  refineTrials?: string[];
  /** How many new alphas (at most 500). */
  count?: number;
  prep?: 'minimal' | 'auto' | 'robust';
  /** Split-adjust per-share fields (reads adjfactor). Off by default: only your fields and named groups. */
  splitAdjust?: boolean;
  /** Operators (BRAIN names) or categories never to use. */
  blocked?: string[];
  neutralizations?: string[];
  decays?: number[];
}

export interface PyBatchItem {
  /** The Fast Expression it was compiled from, fields filled in. */
  expression: string;
  code: string;
  lookback: number;
  fields: string[];
  operators: string[];
  why: string;
  /** `direction:momentum`, `yours`, `compose`, `refine`, `variant`. */
  origin: string;
  /** Python settings with its lookback. */
  settings: SimSettings;
  report: PyReport;
  warnings: string[];
}

export interface PyBatch {
  items: PyBatchItem[];
  notes: string[];
}

export interface PyDirection {
  name: string;
  about: string;
  decay: number;
  neutralization: string;
  /** [expression, why]. */
  ideas: [string, string][];
}

export interface PyKit {
  directions: PyDirection[];
  /** [name, category, usage, what it does]. */
  operators: [string, string, string, string][];
}

/** A Python alpha drafted on the bench, checked against BRAIN's rules. */
export interface PyBenchDraft {
  name: string;
  idea: string;
  code: string;
  fields: string[];
  /** Days of history it reads: the lookback to set in BRAIN. */
  lookback: number;
  /** `rules` or the crew that wrote it. */
  by: string;
  report: PyReport;
}

/** Small samples of Python alphas drafted from matrix fields. */
export interface PyGeneration {
  drafts: PyBenchDraft[];
  /** The matrix fields drafted from. */
  fields: string[];
  /** Fields left out, with why. */
  skipped: string[];
  aiError: string | null;
}

export interface ManualRequest {
  /** The regular alpha's expression (empty for a SuperAlpha). */
  expression: string;
  settings: SimSettings;
  label?: string | null;
  hypothesisId?: string | null;
  /** `REGULAR` when left out. A SuperAlpha needs both `selection` and `combo`. */
  kind?: AlphaKind;
  selection?: string | null;
  combo?: string | null;
}

/** One expression of a request, checked in its own scope. */
export interface PartCheck {
  part: 'regular' | 'selection' | 'combo' | 'python';
  simulatable: boolean;
  errors: number;
  warnings: number;
  firstError: string | null;
}

export type Duplicate = { kind: 'trial'; trialId: string; state: string; alphaId: string | null } | { kind: 'mirrored'; alphaId: string };

export interface Preflight {
  kind: AlphaKind;
  parts: PartCheck[];
  simulatable: boolean;
  errors: number;
  warnings: number;
  canonicalHash: string | null;
  familyHash: string | null;
  requestHash: string | null;
  structure: StructureClass | null;
  settingsProblems: string[];
  duplicate: Duplicate | null;
  /** A submitted alpha this nearly copies (same expression, other numbers; same region and delay). */
  nearSubmitted?: { alphaId: string; likeness: number; why: string } | null;
  familyTrials: number;
  cost: number;
  /** The hypothesis the simulation is filed under, with its budget. */
  hypothesis: HypothesisBudget | null;
  /** What goes to BRAIN when it differs from what was written: every keyword parameter written out (one per part). */
  sentAs?: string[];
  /** Where an operator does not suit the data it gets (a flag regressed, a 5-day change of a quarterly figure). */
  meaning?: MeaningFinding[];
  /** The nearest form that makes sense, when Pitwall can write one. */
  sensible?: string | null;
}

export interface MeaningFinding {
  operator: string;
  field: string;
  problem: string;
  level: 'wrong' | 'poor';
  fix: string | null;
}

export type FieldKindOfData = 'category' | 'timestamp' | 'flag' | 'count' | 'change' | 'price' | 'size' | 'ratio' | 'score' | 'level';
export type FieldCadence = 'daily' | 'slow' | 'event';

/** What Pitwall reads a field to be, so operators and windows suit it. */
export interface FieldProfileView {
  id: string;
  description: string | null;
  fieldType: string;
  kind: FieldKindOfData;
  cadence: FieldCadence;
  /** `rules`, `ai` (the Engineer read it) or `you`. */
  source: 'rules' | 'ai' | 'you';
  summary: string;
}

export interface FieldsClassified {
  fields: number;
  changed: number;
  by: string;
}

// ── Research agents: Scout, Strategist, Engineer, Analyst, Scribe ──────────────────────────────

export type AgentStage = 'scout' | 'strategist' | 'engineer' | 'analyst' | 'scribe';

/** One agent's process (each agent runs as its own). */
export interface AgentView {
  stage: AgentStage;
  title: string;
  /** The crew seat whose provider and model it uses. */
  seat: string;
  running: boolean;
  pid: number | null;
  since: number | null;
}

export type AgentRunStatus = 'running' | 'waiting' | 'done' | 'stopped' | 'failed';

export interface ResearchRun {
  id: string;
  /** Empty while the Scout chooses one from your coverage gaps. */
  topic: string;
  scope: CatalogScope;
  status: AgentRunStatus;
  /** Whose turn it is (`done` at the end). */
  stage: AgentStage | 'done';
  round: number;
  maxRounds: number;
  budgetSims: number;
  simsUsed: number;
  note: string | null;
  reportMd: string | null;
  createdAt: number;
  updatedAt: number;
}

export interface ResearchRunView extends ResearchRun {
  sources: number;
  trials: number;
  done: number;
  promising: number;
  bestSharpe: number | null;
}

export interface AgentRunsOverview {
  agents: AgentView[];
  /** Why an agent is not running, when one could not start or stopped. */
  agentError: string | null;
  /** The browser the Scout renders pages with, if one is installed. */
  browser: string | null;
  /** Whether PDFs can be read (pdftotext is installed). */
  pdf: boolean;
  /** Who answers for the agents, or `rules` when no AI provider is set up. */
  crew: string;
  runs: ResearchRunView[];
}

export interface ResearchSource {
  url: string;
  title: string | null;
  /** A passage from the page, checked against it by Pitwall. */
  quote: string | null;
  mechanism: string | null;
  fetchedAt: number;
}

export interface ResearchStep {
  id: number;
  /** `pitwall` or an agent's stage. */
  role: string;
  at: number;
  message: string;
  data: unknown;
}

export interface ResearchTrial {
  trialId: string;
  hypothesisId: string | null;
  expression: string;
  state: 'planned' | 'queued' | 'running' | 'done' | 'failed' | 'cancelled';
  alphaId: string | null;
  error: string | null;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns: number | null;
  drawdown: number | null;
  createdAt: number;
}

export interface ResearchHypothesisLine {
  id: string;
  title: string;
  mechanism: string;
  killCriteria: string;
  expectedSign: number | null;
  status: string;
  /** The Analyst's word: supported, unclear or killed. */
  judged: string | null;
  why: string | null;
}

export interface ResearchDetail {
  run: ResearchRun;
  sources: ResearchSource[];
  steps: ResearchStep[];
  trials: ResearchTrial[];
  hypotheses: ResearchHypothesisLine[];
  verdicts: { trialId: string; verdict: 'promising' | 'weak' | 'failed'; why: string }[] | null;
  /** The fields the Scout picked for the run (null before it has). */
  fields?: ResearchField[] | null;
  /** The fields it turned down, and why. */
  rejected?: { id: string; why: string }[] | null;
  /** The data category the run fills (null: every category). */
  category?: { id: string; label: string } | null;
}

export interface ResearchField {
  id: string;
  dataset: string | null;
  category: string | null;
  coverage: number | null;
  history: number | null;
  researchers: number | null;
  alphas: number | null;
  why: string | null;
  source: string | null;
}

export interface AgentRunStart {
  /** The direction; empty with no category: the Scout fills your gap with the most usable fields. */
  topic: string;
  scope: CatalogScope;
  budgetSims: number;
  maxRounds: number;
  /** The data category (pyramid) to fill, by id; empty: every category (with a topic) or a gap. */
  category?: string;
  /** How many of the category's fields the Scout weighs (10 to 300; 100 by default). */
  shortlist?: number;
}

export interface Queued {
  expression: string;
  trialId: string | null;
  jobId: string | null;
  reused: Duplicate | null;
  error: string | null;
}

export interface JobView {
  id: string;
  state: string;
  simulations: number;
  manual: boolean;
  priority: number;
  attempts: number;
  notBefore: number;
  lastError: string | null;
  createdAt: number;
  batch: string;
}

export interface ExperimentSummary {
  id: string;
  title: string;
  attempts: number;
  done: number;
  failed: number;
  uniqueRequests: number;
  families: number;
  bestIsSharpe: number | null;
  updatedAt: number;
}

export interface AlphaFamilyScore {
  exampleTrial: string;
  expression: string;
  scope: string;
  attempts: number;
  uniqueRequests: number;
  completed: number;
  osSamples: number;
  positiveOs: number;
  medianOsSharpe: number | null;
}

export interface ExperimentTrial {
  id: string;
  alphaId: string | null;
  expression: string;
  settings: Partial<SimSettings>;
  fields: string[];
  origin: string;
  state: string;
  hypothesis: string | null;
  isSharpe: number | null;
  parentTrialId?: string | null;
  specVersion?: number | null;
  stage?: string | null;
  rejectGate?: string | null;
  osSharpe: number | null;
  fitness: number | null;
  error: { message?: string } | null;
  updatedAt: number;
}

export interface ExperimentView {
  feedback?: string | null;
  summary: ExperimentSummary;
  trials: ExperimentTrial[];
}

export interface ManualTrial {
  id: string;
  kind: AlphaKind;
  /** The expression, or a SuperAlpha's `selection: …` and `combo: …` lines. */
  expression: string;
  canonicalHash: string;
  settings: SimSettings;
  state: string;
  alphaId: string | null;
  error: { message?: string } | null;
  label: string | null;
  createdAt: number;
  updatedAt: number;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns: number | null;
  drawdown: number | null;
  margin: number | null;
  status: string | null;
  /** Where it came from (the Queue's tabs). */
  source?: SimSource;
  /** The campaign that ran it. */
  campaign?: string | null;
  campaignId?: string | null;
  experimentId?: string | null;
  processPaused?: boolean;
  /** The hypothesis it is filed under. */
  hypothesis?: string | null;
}

/** Where a simulation came from. */
export type SimSource = 'workbench' | 'invent' | 'templates' | 'superalpha' | 'campaign' | 'checks' | 'import';

export interface SourceCount {
  source: SimSource;
  /** Waiting or with BRAIN now. */
  active: number;
  done: number;
  failed: number;
}

export interface QueueOverview {
  counts: QueueCounts;
  jobs: JobView[];
  trials: ManualTrial[];
  quota: { limit: number | null; remaining: number | null; reserved: number; resetsInSecs: number | null; reserveFloor: number | null; pausedSecs?: number | null; rateLimits?: number };
  runner: RunnerStatus;
  /** Calls to BRAIN in the last hour, per endpoint. */
  api: EndpointStats[];
  /** Requests with BRAIN now, against the limits. */
  concurrency: Concurrency;
  /** Every simulation waiting or with BRAIN now, whatever started it. */
  active: ManualTrial[];
  processes: SimulationProcess[];
  /** Simulations by where they came from. */
  sources: SourceCount[];
  /** New simulations wait until then (ms) after running ones were stopped. */
  sendsHeldUntil?: number | null;
}

export interface SimulationProcess {
  createdAt?: number;
  id: string;
  source: SimSource;
  experimentId?: string | null;
  campaignId?: string | null;
  campaign?: string | null;
  label?: string | null;
  scope?: string | null;
  updatedAt?: number;
  processStopped?: boolean;
  processPaused: boolean;
  waiting: number;
  running: number;
  done: number;
  failed: number;
  cancelled: number;
}

/** An SPC prompt as kept (the competition: a thesis an LLM turns into a long/short equity portfolio). */
export interface SpcPrompt {
  id: string;
  name: string;
  thesis: string;
  promptText: string;
  region: string | null;
  sector: string | null;
  frequency: string;
  weight: number;
  source: string;
  outputJson: string | null;
  problems: string[];
  model: string | null;
  modelVersion: string | null;
  runAt: number | null;
  status: 'draft' | 'tested' | 'submitted';
  submittedAt: number | null;
  createdAt: number;
  updatedAt: number;
}

export interface SpcPosition {
  company_name: string;
  ticker: string;
  isin: string;
  mic: string;
  confidence_score: number;
  investment_horizon: number;
  return_prediction: number;
}

export interface SpcChecked {
  positions: SpcPosition[];
  /** The output as it should be pasted: a JSON array. */
  json: string;
  problems: string[];
  warnings: string[];
  regions: Record<string, number>;
  /** Each position's GICS sector by ISIN, where the output gave one (not part of what is submitted). */
  sectors: Record<string, string>;
}

/** An instrument of a prompt's last passing output, with its sector and listing check. */
export interface SpcInstrument {
  isin: string;
  ticker: string;
  mic: string;
  company: string;
  confidence: number;
  horizon: number;
  ret: number;
  sector: string | null;
  /** `listed` (on the exchange named), `otherExchange`, `notFound`, `unchecked`; null before a check. */
  listing: string | null;
  listingDetail: string | null;
}

export interface SpcView {
  prompt: SpcPrompt;
  check: SpcChecked | null;
  overlap: number;
  suggestedWeight: number | null;
  suggestedFrequency: string | null;
  segments: string[];
  chars: number;
  statesFormat: boolean;
  instruments: SpcInstrument[];
  /** Right after a run: whether it searched the web, and how many searches. */
  lastRun: { searched: boolean; searches: number } | null;
  /** Right after a run or a check: the share of names the previous output held on the same side. */
  stability?: number | null;
  /** Right after the Engineer wrote it: what the reviewer pass changed. */
  reviewed?: string[] | null;
  design?: { constraints: Record<string, unknown>[]; feasibility: string } | null;
}

export interface SpcRunRecord {
  id: string;
  createdAt: number;
  provider: string | null;
  modelVersion: string | null;
  searched: boolean | null;
  searches: number | null;
  problems: string[];
  currentPrompt: boolean;
}

export interface SpcCoverage {
  prompts: number;
  active: number;
  tested: number;
  submitted: number;
  instruments: number;
  segments: [string, number][];
  mostShared: [string, number] | null;
  overLimit: [string, number][];
  today: number;
  short: string[];
}

export interface ResearchModel {
  provider: string;
  model: string;
  canSearch: boolean;
  isDefault: boolean;
}

export interface PublicResearch {
  provider: string;
  model: string;
  searches: number;
  report: { summary: string; gaps: string; sources: { url: string; title: string; finding: string }[] };
}

export interface PublicPage {
  url: string;
  title: string;
  text: string;
  links: string[];
  via: string;
}

export type CommunityKind = 'question' | 'tip' | 'idea' | 'discussion' | 'feedback';
export interface CommunityChart {
  original: [number, number, number];
  variant: [number, number, number];
}
export interface CommunityDraft {
  id: string;
  kind: CommunityKind;
  title: string;
  body: string;
  updatedAt: number;
  chart?: CommunityChart | null;
  chartBrief?: string | null;
  publishedAt?: number | null;
}
export type CommunityEdit =
  | { type: 'save'; id: string | null; kind: CommunityKind; title: string; body: string; evidence?: string; chart?: CommunityChart | null; chartBrief?: string | null }
  | { type: 'delete' | 'markPublished'; id: string };

export interface SpcOverview {
  prompts: SpcView[];
  coverage: SpcCoverage;
  crew: string;
  regions: string[];
  sectors: string[];
  frequencies: string[];
  models: string[];
  /** Whether the AI Engineer's provider can search the web for a run. */
  canSearch: boolean;
  executionModels: ResearchModel[];
  /** Whether an OpenFIGI API key is kept (faster listing checks). */
  openfigiKey: boolean;
}

export interface SpcRemoteCoverage {
  reviewed: number;
  activeSubmissions: number;
  usableSamples: number;
  legacySamples: number;
  legacyActive: number;
  missingSamples: number;
  unrecognizedSamples: number;
  uniqueInstruments: number;
  unclassifiedInstruments: number;
  segments: Record<string, number>;
}

export interface SpcPromptDraft {
  id?: string | null;
  name: string;
  thesis: string;
  promptText: string;
  region: string | null;
  sector: string | null;
  frequency: string;
  weight: number;
  source?: string;
}

/** What a full reset removed: rows by table, and the files (backups, exports) deleted. */
export interface ResetReport {
  database: { tables: [string, number][]; rows: number; at: number };
  files: number;
  bytes: number;
}

/** What stopping running simulations did. */
export interface StopReport {
  stopped: number;
  /** Of those, the ones BRAIN confirmed it cancelled. */
  cancelledOnBrain: number;
  holdUntil: number | null;
}

/** Requests Pitwall tracks, with the shared account cap and the scope-specific queue limits. */
export interface Concurrency {
  accountLimit: number;
  /** Your setting: requests at once (1–8, default 4). */
  limit: number;
  /** What the queue keeps to now: less than the setting for a while after BRAIN said its slots were full. */
  effective: number;
  superLimit: number;
  globalSuperLimit: number;
  regionalSuperWithGlobalLimit: number;
  agnosticLimit: number;
  inFlight: number;
  superInFlight: number;
  globalSuperInFlight: number;
  agnosticInFlight: number;
  /** Campaigns that simulate at once; the others wait their turn. */
  lanes: number;
  /** The agents may tune the setting within BRAIN's limits. */
  agentsTune: boolean;
  /** When the lower cap after a refusal ends (ms). */
  observedUntil: number | null;
  /** Simulations sent together as one batch (one BRAIN multi-simulation), 1–10. */
  batchSize: number;
  /** A finished batch is announced only when an alpha in it beats this absolute Sharpe. */
  noticeSharpe: number;
  /** Every BRAIN request waits this long still: BRAIN answered 429 and asked to come back later. */
  brainPausedSecs?: number | null;
}

export interface ConcurrencySettings {
  limit: number;
  superLimit: number;
  agnosticLimit: number;
  lanes: number;
  agentsTune: boolean;
  /** Missing keeps the current one. */
  batchSize?: number;
  noticeSharpe?: number;
}

export interface EndpointStats {
  method: string;
  pathTemplate: string;
  calls: number;
  errors: number;
  rateLimited: number;
  meanLatencyMs: number;
}

export type ReviewStep = 'checks' | 'selfCorrelation' | 'prodCorrelation' | 'merged';

/** A checklist item accepted as it is, with the reason; kept for good. */
export interface Waiver {
  id: string;
  alphaId: string;
  item: string;
  reason: string;
  at: number;
}

export interface ChecklistItem {
  /** `hypothesis`, `holdout`, `checks`, `deflated`, `plateau`, `ablation`, `selfCorrelation`, `prodCorrelation`, `merged`, `description`, `bestVersion`. */
  key: string;
  /** The BRAIN step that fetches it; null for what Pitwall works out itself. */
  step: ReviewStep | null;
  label: string;
  state: 'pass' | 'fail' | 'warn' | 'pending' | 'skip';
  detail: string;
  fetchedAt: number | null;
  required: boolean;
  /** Whether a written reason may accept it as it is (BRAIN's own checks cannot be waived). */
  waivable: boolean;
  waiver: Waiver | null;
}

// ── Robustness instruments ───────────────────────────────────────────────────────────────────────

export type Instrument = 'plateau' | 'ablation' | 'neutralization' | 'universe' | 'decay' | 'truncation' | 'rank' | 'delay' | 'region';

export interface Verdict {
  state: 'pass' | 'warn' | 'fail' | 'pending' | 'skip';
  detail: string;
}

export interface RobustVariant {
  label: string;
  expression: string;
  settings: SimSettings;
  requestHash: string;
  /** The Sharpe to beat (the sub-universe threshold), when the instrument has one. */
  threshold: number | null;
  /** `queued`, `running`, `done`, `failed`, or null when it has not run. */
  state: string | null;
  alphaId: string | null;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
}

export interface InstrumentView {
  instrument: Instrument;
  title: string;
  why: string;
  /** Simulations still needed (results that exist cost nothing). */
  cost: number;
  variants: RobustVariant[];
  notes: string[];
  verdict: Verdict;
}

export interface FreeCheck {
  key: string;
  label: string;
  verdict: Verdict;
}

export interface Robustness {
  alphaId: string;
  expression: string;
  settings: SimSettings;
  sharpe: number | null;
  baseTrial: string | null;
  instruments: InstrumentView[];
  free: FreeCheck[];
  /** Simulations to complete every instrument. */
  cost: number;
}

export interface ReviewRecord {
  alphaId: string;
  checks: { name: string; result?: string | null; limit?: unknown; value?: unknown }[] | null;
  checksAt: number | null;
  selfCorrelation: { max: number | null; min: number | null } | null;
  selfAt: number | null;
  prodCorrelation: { max: number | null; min: number | null } | null;
  prodAt: number | null;
  merged: Record<string, unknown> | null;
  mergedAt: number | null;
  submittedAt: number | null;
  submitResult: string | null;
}

export interface Review {
  alphaId: string;
  record: ReviewRecord;
  checklist: ChecklistItem[];
  ready: boolean;
  blockers: string[];
  status: string | null;
}

export type SubmitOutcome = { outcome: 'submitted' } | { outcome: 'pending' } | { outcome: 'refused'; message: string };

export interface Notice {
  kind: string;
  title: string;
  body: string;
  os: boolean;
  /** The alpha it is about, when it is about one. */
  alphaId?: string;
}

// ── Research ledger: hypotheses, their trials, decisions and integrity ─────────────────────────

export type Horizon = 'fast' | 'medium' | 'slow';
export type HypothesisStatus = 'draft' | 'active' | 'parked' | 'killed' | 'graduated';

/** The pre-registration: what you believe and how you will judge it, written before simulating. */
export interface HypothesisDraft {
  title: string;
  idea: string;
  /** Why the effect should exist. */
  mechanism: string;
  /** Who is on the other side of the trade, and why they keep losing. */
  counterparty: string;
  dataRationale: string;
  /** +1 or -1. */
  expectedSign: number | null;
  horizonClass: Horizon | null;
  expectedTurnoverBand: string | null;
  /** Region·delay scopes, for example `USA·1`. */
  scope: string[];
  killCriteria: string;
  /** The number of simulations this idea may spend. */
  budgetSims: number | null;
  /** Held-out period, for example `2021-01-01..2023-01-01`. */
  testPeriod: string | null;
}

export interface Hypothesis extends HypothesisDraft {
  id: string;
  status: HypothesisStatus;
  sealedAt: number | null;
  unsealedAt: number | null;
  createdAt: number;
  updatedAt: number;
}

/** Multiple-testing accounting: every attempt that reached BRAIN counts. */
export interface TrialCounts {
  total: number;
  selection: number;
  done: number;
  /** Attempts made after the held-out period was looked at. */
  postUnseal: number;
}

/** `seal`, `unseal`, `activate`, `park`, `kill`, `graduate` or `pick_variant`; never edited. */
export interface Decision {
  id: string;
  hypothesisId: string;
  kind: string;
  rationale: string;
  trialIds: string[];
  at: number;
}

/** One trial in the ledger, with the settings in one line and its result. */
export interface LedgerTrial {
  id: string;
  kind: string;
  origin: string;
  state: string;
  createdAt: number;
  postUnseal: boolean;
  /** Filed under the hypothesis afterwards, rather than run under it. */
  filed: boolean;
  expression: string;
  familyHash: string;
  settings: string;
  alphaId: string | null;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns: number | null;
  label: string | null;
  parentTrialId: string | null;
}

/** How much of a hypothesis's best Sharpe survives the search that found it. */
export interface HypothesisIntegrity {
  bestTrial: string;
  alphaId: string | null;
  expression: string;
  sharpe: number;
  method: IntegrityMethod;
  withResults: number;
  attempts: number;
  luckBenchmark: number;
  deflated: number;
  psrZero: number;
  effectiveTrials: number;
  /** Probability of backtest overfitting (CSCV), once at least four trials have daily PnL. */
  pbo: number | null;
  pboSplits: number | null;
  probabilityOfLoss: number | null;
  assumptions: string[];
}

export interface LedgerNote {
  id: string;
  body: string;
  createdAt: number;
  updatedAt: number;
}

/** What you (or the AI) write for an alpha's write-up: a name per step (keyed by the step's `key`), the title and five texts. */
export interface WriteupDraft {
  names: Record<string, string>;
  /** CamelCase; the alpha's name is the prefix (`USA_D1_`) plus this. */
  title: string;
  hypothesis: string;
  implementation: string;
  idea: string;
  dataRationale: string;
  operatorRationale: string;
}

/** One step of the split expression: one operator, earlier steps shown as `stepN`. */
export interface WriteupStep {
  key: string;
  label: string;
  operator: string;
  code: string;
  full: string;
}

export interface WriteupMetric {
  metric: string;
  original: number | null;
  rewritten: number | null;
  same: boolean;
}

export type WriteupState = 'none' | 'drafted' | 'queued' | 'failed' | 'mismatch' | 'described' | 'ready';

/** An alpha's write-up: the rewrite with named steps, its description, the re-simulation that proves it is the same alpha, and where it stands. */
export interface WriteupView {
  alphaId: string;
  state: WriteupState;
  draft: WriteupDraft;
  fromAi: boolean;
  note: string | null;
  steps: WriteupStep[];
  resultLine: string;
  expression: string;
  /** What must be fixed before the rewrite can be simulated (empty: ready). */
  problems: string[];
  code: string | null;
  namePrefix: string;
  name: string;
  description: string;
  trialId: string | null;
  newAlphaId: string | null;
  comparison: WriteupMetric[];
  message: string | null;
}

/** The result of writing a hypothesis for a potential alpha: the new hypothesis, whether AI wrote it, why not when not, and how many trials were filed under it. */
export interface Hypothesized {
  view: HypothesisView;
  fromAi: boolean;
  note: string | null;
  filed: number;
}

export interface HypothesisView {
  hypothesis: Hypothesis;
  counts: TrialCounts;
  /** What must be written before it can be sealed. */
  missingForSeal: string[];
  overBudget: boolean;
  trials: LedgerTrial[];
  decisions: Decision[];
  notes: LedgerNote[];
  integrity: HypothesisIntegrity | null;
}

export interface HypothesisCard {
  hypothesis: Hypothesis;
  counts: TrialCounts;
  bestSharpe: number | null;
  bestAlpha: string | null;
  overBudget: boolean;
}

export interface LedgerOverview {
  hypotheses: HypothesisCard[];
  /** Trials run without a hypothesis that could still be filed under one. */
  unfiled: number;
}

/** Where a simulation's hypothesis stands, in the pre-flight. */
export interface HypothesisBudget {
  id: string;
  title: string;
  status: HypothesisStatus;
  sealed: boolean;
  unsealed: boolean;
  /** Trials that reached BRAIN so far. */
  used: number;
  budget: number | null;
  /** Why it takes no new trials (parked, killed, graduated), if so. */
  refused: string | null;
}

// ── Data intelligence: datasets, changes, dossiers, decommission watch ──────────────────────────

export interface CatalogChange {
  id: string;
  kind: 'field_added' | 'field_removed' | 'dataset_added' | 'dataset_removed';
  itemId: string;
  datasetId: string | null;
  scope: string;
  at: number;
}

/** Fields that differ only in their numbers; trying or probing one first usually says enough. */
export interface FieldFamily {
  stem: string;
  members: string[];
}

export interface Usage {
  alphas: number;
  /** Of them, live (status ACTIVE). */
  active: number;
}

export interface DatasetScope {
  scope: string;
  region: string;
  delay: number;
  universe: string;
  coverage: number | null;
  valueScore: number | null;
  userCount: number | null;
  alphaCount: number | null;
  fieldCount: number | null;
  fieldsFetched: number;
  pyramidMultiplier: number | null;
  themes: unknown[];
  fetchedAt: number;
}

export interface DatasetCard {
  underutilizedRegions?: string[];
  id: string;
  name: string | null;
  category: string | null;
  subcategory: string | null;
  scopes: number;
  regions: string[];
  fields: number;
  bestCoverage: number | null;
  valueScore: number | null;
  userCount: number | null;
  alphaCount: number | null;
  pyramidMultiplier: number | null;
  usedByMe: number;
  newFields: number;
}

export interface DatasetField {
  underutilizedScopes?: string[];
  id: string;
  kind: string;
  description: string | null;
  /** Coverage per scope label. */
  coverage: Record<string, number>;
  userCount: number | null;
  alphaCount: number | null;
  usage: Usage;
  family: string;
  firstSeen: number;
}

/** A region and delay where the dataset is offered, and your live alphas in its category there. */
export interface Pyramid {
  region: string;
  delay: number;
  category: string;
  live: number;
}

export interface DatasetPage {
  id: string;
  name: string | null;
  category: string | null;
  subcategory: string | null;
  description: string | null;
  firstSeen: number;
  scopes: DatasetScope[];
  fields: DatasetField[];
  families: FieldFamily[];
  pyramids: Pyramid[];
  changes: CatalogChange[];
  usedByMe: Usage;
}

export interface AlphaAtRisk {
  alphaId: string;
  status: string | null;
  scope: string;
  code: string;
  fields: string[];
  datasets: string[];
  sharpe: number | null;
}

export interface DecommissionWatch {
  atRisk: AlphaAtRisk[];
  decommissioned: number;
  removals: number;
}

export type Probe = 'freq5' | 'freq22' | 'freq66' | 'nonZero';

export interface ProbeResult {
  probe: Probe;
  name: string;
  expression: string;
  requestHash: string;
  state: string | null;
  alphaId: string | null;
  longCount: number | null;
  /** The long count against the instruments the field covers. */
  share: number | null;
}

/** A field's dossier in one scope: metadata (free) and probes (a few simulations). */
export interface Dossier {
  field: string;
  dataset: string | null;
  kind: string;
  description: string | null;
  scope: string;
  coverage: number | null;
  dateCoverage: number | null;
  userCount: number | null;
  alphaCount: number | null;
  family: FieldFamily | null;
  borrowedFrom: string | null;
  probes: ProbeResult[];
  quickCost: number;
  fullCost: number;
  frequency: string | null;
  backfill: string | null;
  windows: string | null;
  notes: string[];
}

export interface DatasetProbePlan {
  dataset: string;
  scope: string;
  fields: string[];
  represented: number;
  cost: number;
}

// ── Rulebook, Setup Sheet, transfer studies ─────────────────────────────────────────────────────

export type RuleOp = '>=' | '>' | '<=' | '<';

export interface Threshold {
  id: string;
  /** BRAIN's check name, for example LOW_SHARPE. */
  check: string;
  op: RuleOp;
  value: number;
  regions: string[];
  delay: number | null;
  consultant: boolean | null;
  source: string;
  note: string | null;
}

export interface BookRule {
  id: string;
  regions: string[];
  setting: string;
  require: unknown;
  text: string;
  source: string;
}

export interface CategoryPrior {
  category: string;
  neutralization: string[];
  reason: string;
  source: string;
}

export interface SettingPrior {
  setting: string;
  value: unknown;
  low: number | null;
  high: number | null;
  reason: string;
  source: string;
}

export interface RegionNote {
  regions: string[];
  text: string;
  source: string;
}

export interface Rulebook {
  version: string;
  thresholds: Threshold[];
  rules: BookRule[];
  priors: CategoryPrior[];
  settings: SettingPrior[];
  notes: RegionNote[];
  ladder: { fail: number; pass: [number, number][]; lowTurnoverFactor: number; lowTurnoverBelow: number; source: string; note: string | null } | null;
}

export interface RuleEdit {
  id: string;
  ruleId: string;
  /** null returns the entry to the shipped value. */
  value: unknown;
  reason: string;
  at: number;
}

/** A rulebook entry BRAIN's own check contradicts. */
export interface StaleView {
  id: string;
  check: string;
  rulebook: number;
  brain: number;
  region: string;
  delay: number;
  alphas: number;
  latest: number;
}

export interface RulebookView {
  book: Rulebook;
  edits: RuleEdit[];
  skipped: string[];
  stale: StaleView[];
}

export type Basis = 'RULE' | 'PRIOR' | 'DATA' | 'YOURS' | 'TESTED';

export interface SheetRow {
  setting: string;
  label: string;
  value: string;
  /** What to put in the settings form, when it is a setting. */
  apply: unknown;
  basis: Basis[];
  reason: string;
  confidence: 'high' | 'medium' | 'low';
  alternatives: string[];
}

export interface ExperimentCell {
  signal: 'level' | 'change';
  neutralization: string;
  expression: string;
  requestHash: string;
  state: string | null;
  alphaId: string | null;
  sharpe: number | null;
}

export interface ExperimentDecision {
  choice: string;
  moved: boolean;
  reason: string;
  standardError: number;
  errorBasis: string;
}

export interface Experiment {
  field: string;
  universe: string;
  rule: string;
  neutralizations: string[];
  prior: string | null;
  cells: ExperimentCell[];
  cost: number;
  decision: ExperimentDecision | null;
}

export interface SetupSheet {
  dataset: string;
  name: string | null;
  category: string | null;
  scope: string;
  rows: SheetRow[];
  dontTune: string[];
  rules: string[];
  notes: string[];
  yours: string[];
  experiment: Experiment | null;
  frequency: string | null;
}

export interface AdvisorReport {
  matching: number;
  other: number;
  matchingRetention: number | null;
  otherRetention: number | null;
  note: string;
}

export interface TransferDataset {
  datasetId: string;
  both: number;
  onlyFrom: number;
  onlyTo: number;
  shared: string[];
}

export type FieldMatrixCell = Pick<ScopeField, 'kind' | 'datasetId' | 'coverage' | 'userCount' | 'alphaCount' | 'valueScore'> & {
  dateCoverage: number | null;
};

export interface FieldMatrix {
  rows: { id: string; markets: (FieldMatrixCell | null)[] }[];
  total: number;
}

export interface FieldSet {
  name: string;
  scopes: CatalogScope[];
  fields: string[];
}

export interface TransferStudy {
  from: string;
  to: string;
  both: number;
  onlyFrom: number;
  onlyTo: number;
  datasets: TransferDataset[];
  portableAlphas: string[];
}

// ── Research tools: Operator Ladder, Your record, Untapped Fields, Power Pool, frontier, Genius ──

/** Which operators a ladder rung uses. */
export type OperatorChoice = 'all' | 'best' | 'usual' | 'unused';

export interface LadderSpec {
  baseline?: boolean;
  operators: OperatorChoice;
  /** Only these operators (empty: as `operators` says). */
  only: string[];
  /** Windows for operators that take days; empty: one that suits each input's cadence. */
  windows: number[];
  group: string;
  /** How many of a rung's best are wrapped in the next. */
  topK: number;
  maxRungs: number;
  targetSharpe: number;
  targetFitness: number;
  /** Once the target is reached, try the result in other settings (a campaign does this itself). */
  sweepAfter: boolean;
  /** Keep wrapping the best after one reaches the target (the target is noted, not an end). */
  keepClimbing?: boolean;
  /** Which fields rung 0 takes. */
  fieldRule?: LadderFieldRule;
}

/** Which fields the Ladder takes: how crowded, judged on researchers, alphas, both or either, and
 * how valued (the dataset's value score). Unknown counts never qualify. */
export interface LadderFieldRule {
  by: 'users' | 'alphas' | 'both' | 'either';
  maxUsers: number;
  maxAlphas: number;
  minValueScore: number | null;
}

export interface RungRequest {
  baseline?: boolean;
  settings: SimSettings;
  fields: string[];
  /** Trials whose expressions every operator wraps; empty: start from the fields. */
  wrap: string[];
  spec: LadderSpec;
  rung: number;
  /** Rung 0 bred from your own expression instead of built from fields (`fields` are then the ones to swap in; none: every field the rule lets in). */
}

/** Genetic engineering of your own expression as the Ladder's rung 0: no more expressions than the chosen operators number. */

export interface RungItem {
  expression: string;
  operator: string;
  category: string | null;
  input: string;
  window: number | null;
  parent: string | null;
  canonicalHash: string;
  familyHash: string;
  structure: string | null;
  fields: string[];
  note: string | null;
}

export interface LadderSkipped {
  operator: string;
  input: string;
  reason: string;
}

export interface Rung {
  rung: number;
  items: RungItem[];
  skipped: LadderSkipped[];
  operators: string[];
  notes: string[];
}

export interface TrialJudged {
  selfCorrelation?: number | null;
  trialId: string;
  state: string;
  expression: string | null;
  alphaId: string | null;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns?: number | null;
  drawdown?: number | null;
  passes: boolean;
  /** Why it cannot be trusted (left out of the ranking). */
  unreliable: string | null;
  fails: string[];
  /** The kind of failure and the repairs to try. */
  repair: string | null;
  /** 1 = best among trusted results. */
  rank: number | null;
  meetsTarget: boolean;
  /** A strongly negative result: its negation is what counts (ranked by absolute metrics). */
  reversed: boolean;
  /** The expression that counts (the negation, for a reversed result). */
  signedExpression: string | null;
}

export interface OperatorScore {
  name: string;
  category: string | null;
  alphas: number;
  submitted: number;
  sharpe: number;
  fitness: number;
  ranked: boolean;
}

export interface OperatorUse {
  name: string;
  count: number;
}

export interface AuditedOperator {
  name: string;
  category: string | null;
  regular: number;
  selection: number;
  combo: number;
  scopes: string[];
}

export interface OperatorAudit {
  quarter: string;
  since: string;
  alphas: number;
  unreadableAlphas: number;
  syncedAt: number | null;
  complete: boolean;
  used: AuditedOperator[];
  unused: AuditedOperator[];
}

export interface OperatorStanding {
  best: OperatorScore[];
  primary: OperatorUse[];
  secondary: OperatorUse[];
  /** Operators a ladder can run here. */
  runnable: number;
  unusedRunnable: number;
  audit: OperatorAudit;
}

export interface OperatorSubmission {
  alphaId: string;
  date: string;
  parts: ('Regular' | 'Selection' | 'Combo')[];
}

export interface RecordRequest {
  kind?: 'REGULAR' | 'SUPER';
  region?: string | null;
  delay?: number | null;
  universe?: string | null;
  since?: string | null;
  submittedFrom?: string | null;
  submittedThrough?: string | null;
  submittedOnly: boolean;
}

export interface RecordStat {
  value: string;
  n: number;
  sharpe: number | null;
  fitness: number | null;
  osSharpe: number | null;
  nOs: number;
  score: number;
  sampleIds?: string[];
}

export interface MarketRecord {
  market: string;
  instrumentType: string;
  region: string;
  delay: number;
  universe: string;
  alphas: number;
  withOs: number;
  prior: number;
  neutralization: RecordStat[];
  decay: RecordStat[];
  truncation: RecordStat[];
  datasets: RecordStat[];
  categories: RecordStat[];
  outerOperators: RecordStat[];
  operators: RecordStat[];
  fields: RecordStat[];
  crowding: RecordStat[];
  coverage: RecordStat[];
  fieldCount: RecordStat[];
  fieldType: RecordStat[];
}

export interface YourRecord {
  markets: MarketRecord[];
  alphas: number;
  leftOut: number;
  notes: string[];
}

export interface FinderRequest {
  instrumentType: string;
  region: string;
  delay: number;
  universe: string;
  maxUsers: number | null;
  virginOnly: boolean;
  minCoverage: number;
  minHistory: number;
  kinds: string[];
  datasets: string[];
  categories: string[];
  /** The least value score of the field's dataset (null: any). */
  minValueScore?: number | null;
  count: number;
  stratify: boolean;
}

export interface FoundField {
  id: string;
  kind: string;
  datasetId: string | null;
  category: string | null;
  description: string | null;
  coverage: number | null;
  history: number | null;
  users: number | null;
  alphas: number | null;
  /** BRAIN's value score of its dataset in this scope. */
  valueScore?: number | null;
  expected: number;
  why: string[];
  /** Other regions (same delay) that list it. */
  regions: string[];
}

export interface FoundFields {
  scope: string;
  fields: FoundField[];
  considered: number;
  eligible: number;
  leftOut: Record<string, number>;
  recordAlphas: number;
  notes: string[];
}

export interface PowerPoolMarks {
  region: string;
  delay: number | null;
  maxTurnover: number;
  minReturns: number;
  maxDrawdown: number;
  minSharpe: number;
  minFitness: number;
  turnoverToReturnsLow: number;
  turnoverToReturnsHigh: number;
  maxProdCorrelation: number;
  maxPairwise: number;
  singleField: boolean;
  includeSubmitted: boolean;
  count: number;
  ordering?: 'strongestFirst' | 'lowestAverage' | 'lowestWorstPair';
  requireOverlap?: boolean;
}

export interface PowerPoolCandidate {
  alphaId: string;
  name: string | null;
  code: string | null;
  universe: string | null;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns: number | null;
  drawdown: number | null;
  prodCorrelation: number | null;
  submitted: boolean;
  fails: string | null;
  maxCorrelation: number | null;
  comparedWith?: string | null;
  sharedDays?: number | null;
  picked: boolean;
}

export interface PowerPoolPicked {
  picked: PowerPoolCandidate[];
  correlated: PowerPoolCandidate[];
  missed: PowerPoolCandidate[];
  notes: string[];
}

/** One PowerPoolSelected-tagged alpha, evaluated: metrics, inner correlation, and keep/remove. */
export interface PowerPoolTagged {
  alphaId: string;
  name: string | null;
  code: string | null;
  universe: string | null;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns: number | null;
  drawdown: number | null;
  prodCorrelation: number | null;
  submitted: boolean;
  /** Highest absolute daily-PnL correlation with another kept tagged alpha. */
  innerCorrelation: number | null;
  /** `keep` or `remove` (take the tag off). */
  recommend: 'keep' | 'remove';
  reason: string;
}

/** The review of a region's PowerPoolSelected alphas: keep/remove and the ≥25 target. */
export interface PowerPoolReview {
  region: string;
  alphas: PowerPoolTagged[];
  keep: number;
  remove: number;
  target: number;
  shortBy: number;
  meanInnerCorrelation: number | null;
  notes: string[];
}

export interface FrontierPortfolio {
  weights: number[];
  ret: number;
  vol: number;
  sharpe: number;
}

export interface Frontier {
  ids: string[];
  days: number;
  frontier: FrontierPortfolio[];
  tangency: FrontierPortfolio | null;
  equalWeight: FrontierPortfolio | null;
  singles: FrontierPortfolio[];
  bestN: { n: number; added: string; sharpe: number }[];
}

export interface GeniusSnapshot {
  day: string;
  stats: Record<string, unknown>;
  /** Figure → change since the previous snapshot. */
  change: Record<string, number>;
}

/** How much data a harvested alpha reads. */
export type HarvestShape = 'atom' | 'singleField' | 'multi';

/** What to do with a harvested alpha next. */
export type HarvestAction =
  | { kind: 'fillPyramid'; category: string; have: number; target: number }
  | { kind: 'decorrelate'; reason: string }
  | { kind: 'engineer'; reason: string }
  | { kind: 'submit' };

/** A promising unsubmitted alpha, its payload understood and an action recommended. */
export interface HarvestItem {
  alphaId: string;
  expression: string;
  region: string;
  universe: string;
  delay: number;
  neutralization: string | null;
  sharpe: number | null;
  fitness: number | null;
  turnover: number | null;
  returns: number | null;
  /** A local Pitwall simulation made it (it is one of yours). */
  pitwall: boolean;
  shape: HarvestShape;
  fields: string[];
  datasets: string[];
  /** The data categories (pyramids) its fields belong to. */
  categories: string[];
  action: HarvestAction;
  pyramidHave: number;
  pyramidTarget: number;
  /** The most correlation with your book, once the live check has run. */
  selfCorrelation: number | null;
}

/** One of your winners carried to another region where every field it reads exists. */
export interface TransferCandidate {
  alphaId: string;
  expression: string;
  from: string;
  to: string;
  sourceSharpe: number | null;
  /** Your past success rate moving from the source region to this one (0 to 1). */
  rate: number;
  /** Past moves the rate is made of. */
  tried: number;
  settings: SimSettings;
}

/** One running campaign's part of today's simulation budget. */
export interface BudgetShare {
  campaignId: string;
  name: string;
  /** Its recent pass rate, smoothed (0 to 1). */
  rate: number;
  allowed: number;
  sentToday: number;
}

/** Today's campaign budget: the daily total (null: none set) and each running campaign's share. */
export interface BudgetPlan {
  daily: number | null;
  sentToday: number;
  shares: BudgetShare[];
}

/** A campaign candidate's story: what stopped it, the repairs tried, and the next worth trying. */
export interface CandidateTimeline {
  candidateId: string;
  expression: string;
  stage: string;
  rejectGate: string | null;
  /** What failed, in words, from the result's own checks. */
  failure: string | null;
  gates: GateRecord[];
  tried: { candidateId: string; expression: string; stage: string; rejectGate: string | null; why: string }[];
  next: { action: string; expression: string; settings: SimSettings; why: string } | null;
  /** Why there is no next repair, when there is none. */
  noNext: string | null;
}

/** A settings export written to the exports folder. */
export interface SettingsExported {
  path: string;
  templates: number;
  settings: number;
}

export interface SettingsImportReport {
  templatesAdded: number;
  templatesKnown: number;
  templatesRefused: string[];
  rules: number;
  settings: number;
  /** The window's part, for the window to apply. */
  ui: Record<string, string> | null;
}

/** The daily digest: when it is sent (local hour) and whether at all. */
export interface DigestSettings {
  enabled: boolean;
  hour: number;
}

export interface Digest {
  counts: { sent: number; done: number; failed: number; ready: number; runningCampaigns: number };
  quota: { remaining: number | null; limit: number | null };
  title: string;
  body: string;
}

/** Your least-correlated set with the best combined Sharpe, written as a SuperAlpha. */
export interface Ensemble {
  members: { alphaId: string; sharpe: number; maxCorr: number; combinedAfter: number }[];
  combinedSharpe: number;
  bestSingleSharpe: number;
  considered: number;
  /** The tag to put on the members (on BRAIN) so the selection picks exactly them. */
  tag: string;
  selection: string;
  combo: string;
}

export interface BrainCompetition {
  id: string;
  name: string;
  startDate: string | null;
  endDate: string | null;
  status: string | null;
  scoring: string | null;
  submissions: boolean | null;
  teamBased: boolean | null;
}

export interface AqpPlan {
  eventId: string;
  allocated: number;
  bookSize: number;
  bookMissingHistory: number;
  unlabeledOs: number;
  missingCandidateHistory: number;
  candidates: { alphaId: string; name: string | null; sharpe: number; sample: 'OS' | 'IS'; maxOverlap: number | null; alignedDays: number; holdoutGain: number; earlierGain: number; turnover: number | null; datasets: string[] }[];
}

export interface SpcRemote {
  count: number;
  results: { id: string; name: string; modelFamily: string; status: string; weight: number | string; updateFrequency: string; prompt?: string; sampleOutput?: string; legacySample?: boolean }[];
  form: { modelFamily: { choices: { label: string; items: { label: string; value: string }[] }[] } };
}

export interface Api {
  aqpPlan(eventId: string): Promise<AqpPlan>;
  aqpAllocate(eventId: string, alphaId: string, confirm: boolean): Promise<void>;
  spcRemote(offset: number): Promise<SpcRemote>;
  spcSubmitLive(id: string, confirm: boolean): Promise<unknown>;
  spcWeightLive(id: string, weight: number, confirm: boolean): Promise<void>;

  activeCompetitions(): Promise<BrainCompetition[]>;
  competitionSubmit(competitionId: string, alphaId: string, confirm: boolean): Promise<{ outcome: SubmitOutcome; review: Review }>;
  appInfo(): Promise<AppInfo>;
  /** The research kernel's method catalogue (rules and AI): what the system can do, for the Methods panel. */
  researchMethods(): Promise<ResearchMethod[]>;
  /** Your winners worth carrying to other regions (every field listed there), best first. */
  transferPlan(limit: number): Promise<TransferCandidate[]>;
  /** Today's campaign budget and each running campaign's share. */
  budgetPlan(): Promise<BudgetPlan>;
  /** Sets the simulations a day campaigns may use (null or 0: no daily limit). */
  budgetSetDaily(daily: number | null): Promise<BudgetPlan>;
  /** The ids of the research methods turned off (campaigns, Autopilot and Invent skip them). */
  methodsDisabled(): Promise<string[]>;
  /** Turns a research method on or off; returns the ids now off. */
  methodSetEnabled(id: string, on: boolean): Promise<string[]>;
  sessionState(): Promise<SessionState>;
  onSessionState(listener: (s: SessionState) => void): Promise<() => void>;
  signIn(email: string, password: string, remember: boolean): Promise<SessionState>;
  openBiometric(): Promise<void>;
  /** After a session ended: asks BRAIN for a fresh biometric link and opens it (you clicked). */
  requestBiometric(): Promise<SessionState>;
  completeBiometric(): Promise<SessionState>;
  cancelBiometric(): Promise<void>;
  signOut(forget: boolean): Promise<SessionState>;
  /** The licence check for the signed-in account (`notRequired` in builds that check none). */
  licenseStatus(): Promise<LicenseStatus>;
  /** Checks a pasted licence against the signed-in account; kept only if it is good. */
  licenseInstall(text: string): Promise<LicenseStatus>;
  /** Whether this machine holds the signing key, so it can issue licences (the owner's machine). */
  licenseCanIssue(): Promise<boolean>;
  /** Issues a licence for a BRAIN account, signed with this machine's key (`days` null = never). */
  licenseIssue(user: string, name: string, days: number | null): Promise<IssuedLicense>;
  /** Reads the owner's revocation list again, then the licence status. */
  licenseRefresh(): Promise<LicenseStatus>;
  /** Starts removing Pitwall (Windows runs its uninstaller; elsewhere it says how). */
  appUninstall(): Promise<UninstallOutcome>;
  /** Owner tools (owner builds on the machine with the signing key). */
  ownerView(): Promise<OwnerView>;
  ownerRevokeLicense(id: string, reason: string): Promise<OwnerView>;
  ownerRestoreLicense(id: string): Promise<OwnerView>;
  ownerRevokeAccount(user: string, reason: string): Promise<OwnerView>;
  ownerRestoreAccount(user: string): Promise<OwnerView>;
  ownerPublish(): Promise<OwnerView>;
  ownerCheckinConfig(): Promise<CheckinConfig>;
  ownerSetCheckin(url: string | null, token: string | null): Promise<CheckinConfig>;
  ownerUsers(): Promise<CheckinRow[]>;
  homeSummary(): Promise<HomeSummary>;
  fxCheck(args: FxCheckArgs): Promise<FxReport>;
  catalogSearch(query: string, scope: CatalogScope | null, limit: number, kind?: string): Promise<FieldHit[]>;
  /** Operators for one expression scope (`REGULAR`, `SELECTION`, `COMBO`), or all. */
  catalogOperators(scope: string | null): Promise<OperatorRow[]>;
  /** The account's operators with their parameters, and what BRAIN's refusals taught. */
  operatorReference(): Promise<OperatorReference>;
  /** Forget what BRAIN's refusals taught. */
  operatorForgetLearned(): Promise<void>;
  /** Use an operator (`true`: your account has it), never (`false`), or let Pitwall decide (`null`). */
  operatorAccess(name: string, choice: boolean | null): Promise<OperatorReference>;
  /** The Template Studio. */
  templateLibrary(): Promise<TemplateView[]>;
  templateFill(request: TemplateFillRequest): Promise<TemplateInstance[]>;
  templateRun(request: TemplateRunRequest): Promise<Queued[]>;
  templateTemplatize(expression: string): Promise<Templatized>;
  /** Checks a template being written: an example, and what would stop it from saving. */
  templateCheck(draft: TemplateDraft): Promise<TemplateCheck>;
  templateSave(draft: TemplateDraft): Promise<Archetype>;
  /** `false` when the template was in use and was switched off instead. */
  templateDelete(id: string): Promise<boolean>;
  /** SPC prompts with their checks and what they cover together. */
  spcOverview(): Promise<SpcOverview>;
  /** The AI Engineer writes a new prompt unlike the kept ones. */
  spcGenerate(guidance: string, region: string | null, sector: string | null): Promise<SpcView>;
  spcDesign(thesis: string, region: string | null, sector: string | null): Promise<SpcView>;
  spcSetSector(id: string, isin: string, sector: string): Promise<SpcView>;
  spcRemoteCoverage(): Promise<SpcRemoteCoverage>;
  spcSave(draft: SpcPromptDraft): Promise<SpcView>;
  /** Runs a prompt with the AI Engineer (searching the web when `search` and its provider can) and checks the output as the competition does. */
  spcRun(id: string, search: boolean, selected?: [provider: string, model: string]): Promise<SpcView>;
  spcRunHistory(id: string): Promise<SpcRunRecord[]>;
  publicResearch(question: string, selected: [provider: string, model: string], urls: string[], search: boolean): Promise<PublicResearch>;
  readPublicPage(url: string): Promise<PublicPage>;
  researchModels(): Promise<ResearchModel[]>;
  communityDrafts(edit?: CommunityEdit): Promise<CommunityDraft[]>;
  openCommunity(): Promise<void>;
  /** Looks each instrument up on OpenFIGI: listed on the exchange named, elsewhere, or no such ISIN. */
  spcVerify(id: string): Promise<SpcView>;
  /** Drops the positions a listing check found no such ISIN for. */
  spcDropUnlisted(id: string): Promise<SpcView>;
  /** Keeps (or with null forgets) an OpenFIGI API key in the OS keychain. */
  spcSetOpenfigiKey(key: string | null): Promise<void>;
  /** Checks an output got elsewhere and keeps it. */
  spcCheck(id: string, output: string, model: string | null, modelVersion: string | null): Promise<SpcView>;
  spcMark(id: string, submitted: boolean): Promise<SpcView>;
  spcDelete(id: string): Promise<void>;
  /** Creates and starts a mission of the chosen templates; returns its id. */
  templateCampaign(request: TemplateCampaignRequest): Promise<string>;
  tagState(): Promise<TagState>;
  /** The datasets a scope offers. */
  scopeDatasets(scope: CatalogScope): Promise<ScopeDataset[]>;
  /** Re-reads one dataset's fields from BRAIN for a scope — only that dataset — so its fields and
   * each field's user and alpha counts are current. Resolves with how many fields it saw. */
  refreshDataset(scope: CatalogScope, dataset: string): Promise<number>;
  /** The fields of some datasets in a scope (all of them when none are named). */
  scopeFields(scope: CatalogScope, datasets: string[]): Promise<ScopeField[]>;
  /** Every correction of a field's or a dataset's type: yours, and the ones learned from BRAIN's refusals. */
  fieldKinds(): Promise<KindCorrection[]>;
  /** Treats a field (`field:<id>`) or a whole dataset (`dataset:<id>`) as MATRIX or VECTOR in every scope; `null`: as each scope's listing says. */
  setFieldKind(target: string, kind: 'MATRIX' | 'VECTOR' | null): Promise<void>;
  tagSet(handle: string | null, enabled: boolean | null, mode?: TagMode | null, custom?: string[] | null): Promise<TagState>;
  /** Fresh expressions for a scope from the operator grammar (no AI, no simulation). */
  workbenchInvent(request: InventRequest): Promise<Invented>;
  /** The AI Engineer writes from your idea (checked before it is shown). */
  aiWrite(request: WriteRequest): Promise<Written>;
  /** Why a simulated alpha came out as it did: the rules' reading of its checks, and the AI Analyst's diagnosis and checked rewrites. */
  alphaExplain(alphaId: string): Promise<Explanation>;
  syncAlphas(full: boolean): Promise<AlphaSyncReport>;
  alphas(filter: AlphaFilter): Promise<AlphaRow[]>;
  /** How many alphas the filter matches (its page aside). */
  screenUnsubmitted(filter: AlphaFilter & { maxTurnover?: number }, historyYears: number, needsRepair: boolean): Promise<UnsubmittedScreenResult>;
  repairPlan(alphaId: string): Promise<RepairPlan>;
  alphasMatching(filter: AlphaFilter): Promise<number>;
  alphaIntegrity(alphaId: string): Promise<FamilyIntegrity | null>;
  /** The submission checks BRAIN last reported for an alpha (from its listing or a check run). */
  alphaChecks(alphaId: string): Promise<CheckRow[]>;
  /** When BRAIN's submission check last answered (null: the checks come from the simulation result). */
  submissionCheckedAt(alphaId: string): Promise<number | null>;
  /** Opens the alpha's page on BRAIN's website. */
  openInBrain(alphaId: string): Promise<void>;
  /** Sets properties on BRAIN for one alpha or many, then in the warehouse. */
  alphasEdit(ids: string[], edit: PropertyEdit): Promise<EditReport>;
  /** Two to six alphas side by side, from the warehouse. */
  alphasCompare(ids: string[]): Promise<Comparison>;
  alphaTags(): Promise<TagCount[]>;
  /** Every alpha the filter lists, written as CSV to the exports folder. */
  alphasExport(filter: AlphaFilter): Promise<Exported>;
  /** Downloads daily PnL for alphas that lack it (at most `limit`), or for exactly `alphaIds`. API calls only, never simulations. */
  /** Daily PnL for alphas missing it (or `alphaIds`), with BRAIN's other `sets` (`yearly-stats`, `turnover`) if asked. */
  syncPnl(limit: number | null, alphaIds: string[], sets?: string[]): Promise<PnlSyncReport>;
  /** One of BRAIN's record sets for an alpha, if fetched (`yearly-stats`). */
  alphaRecordset(alphaId: string, name: string): Promise<StoredSet | null>;
  alphaPnl(alphaId: string): Promise<Series | null>;
  /** Null until this alpha's daily PnL is synced. */
  alphaCorrelations(alphaId: string, scope: CorrelationScope, top: number): Promise<Correlated[] | null>;

  // Mission Control
  researchOverview(): Promise<ResearchOverview>;
  /** Plans a mission from what you want; an empty intent asks Pitwall to recommend one. */
  missionPlan(intent: string): Promise<MissionDetail>;
  quotaExperiment(goal: string, scope: CatalogScope, budget: number): Promise<MissionDetail>;
  researchMode(mode?: 'rules' | 'ai'): Promise<'rules' | 'ai'>;
  missionDetail(id: string): Promise<MissionDetail>;
  missionSavePlan(id: string, plan: MissionPlan): Promise<MissionDetail>;
  missionStart(id: string): Promise<MissionDetail>;
  missionAction(id: string, action: MissionAction): Promise<void>;
  campaignDetail(id: string): Promise<CampaignDetail>;
  /** Your templates, rulebook edits and settings (plus `ui`, what the window remembers) to a file. */
  settingsExport(ui: Record<string, string>): Promise<SettingsExported>;
  /** Applies a settings export (the file's text). */
  settingsImport(text: string): Promise<SettingsImportReport>;
  /** The daily digest's settings. */
  digestSettings(): Promise<DigestSettings>;
  digestSet(settings: DigestSettings): Promise<DigestSettings>;
  /** Today's digest, sent now as a notice. */
  digestNow(): Promise<Digest>;
  /** Your best uncorrelated set of alphas in a region and delay, written as a SuperAlpha. */
  ensembleBuild(region: string, delay: number, size: number, maxCorr: number): Promise<Ensemble>;
  /** Why a campaign candidate failed, the repairs tried since, and the next one worth trying. */
  candidateTimeline(id: string): Promise<CandidateTimeline>;
  /** Amends a campaign that is not running: name, objective, and its spec as a new version kept
   * with the reason (a draft that never ran is simply replaced). */
  campaignAmend(id: string, name: string, objective: string, spec: CampaignSpec, reason: string): Promise<CampaignDetail>;
  /** The theme presets a campaign or Invent can keep within. */
  campaignThemes(): Promise<ThemePreset[]>;
  /** Writes the campaign's report (Markdown: spec versions, funnel, best candidates, journal) to the exports folder. */
  campaignReport(id: string): Promise<{ what: string; path: string; rows: number }>;
  campaignAction(id: string, action: MissionAction): Promise<void>;
  reviewQueue(): Promise<ReviewItem[]>;
  candidateReview(id: string, decision: 'park' | 'shortlist'): Promise<void>;
  candidateDossier(id: string): Promise<string>;
  journalNote(missionId: string | null, campaignId: string | null, text: string): Promise<number>;
  /** Approve (it becomes a candidate) or reject an outside agent's proposal. */
  proposalDecide(journalId: number, approve: boolean, reason: string): Promise<void>;
  journalEdit(id: number, text: string): Promise<void>;
  journalDelete(id: number): Promise<void>;
  tasks(states: TaskStateName[]): Promise<Task[]>;
  taskView(id: string): Promise<{ task: Task; log: TaskLogEntry[] }>;
  taskAction(id: string, action: TaskAction, priority?: number): Promise<void>;
  lessons(status: Lesson['status'] | null): Promise<Lesson[]>;
  lessonAdd(text: string): Promise<string>;
  lessonUpdate(id: string, statement: string | null, status: Lesson['status'] | null): Promise<void>;
  lessonDelete(id: string): Promise<void>;
  archetypes(): Promise<Archetype[]>;
  archetypeEnable(id: string, enabled: boolean): Promise<void>;
  aiOverview(): Promise<AiOverview>;
  aiSave(settings: AiSettings): Promise<AiOverview>;
  /** Stores the key in the OS credential store; null removes it. The key never comes back. */
  /** Stores (or with null removes) a provider's key; the default provider when none is named. */
  aiSetKey(provider: string | null, key: string | null): Promise<AiOverview>;
  aiModels(provider?: string | null): Promise<ModelInfo[]>;
  /** Tests a provider and one of its models: listed, answers a tiny question in JSON, how fast, and what to try when not. */
  aiTest(provider?: string | null, model?: string | null): Promise<ModelProbe>;
  aiSaveRole(role: { role: string; enabled: boolean; provider?: string | null; model: string | null; budget: number | null }): Promise<AiOverview>;
  /** Saves your version of a role's charter (null restores the default). */
  aiCharterSave(role: string, charter: Charter | null): Promise<AiOverview>;
  crewThreads(): Promise<ThreadView[]>;
  crewMessages(thread: string, limit: number): Promise<CrewMessage[]>;
  crewNote(note: { thread: string; to: string; text: string }): Promise<CrewMessage[]>;
  autopilots(trash: boolean): Promise<AutopilotStatus[]>;
  /** Research agents: their processes and runs. */
  agentRuns(): Promise<AgentRunsOverview>;
  agentRun(id: string): Promise<ResearchDetail>;
  /** Starts a run (checked against the account's scopes); the agents' processes start with it. */
  agentRunStart(req: AgentRunStart): Promise<string>;
  /** Stops a run; simulations it already queued still run. */
  agentRunStop(id: string): Promise<void>;
  /** Deletes a run's record; its hypotheses and simulations stay in the ledger. */
  agentRunDelete(id: string): Promise<void>;
  /** Restarts the agents' processes (for example after changing AI providers). */
  agentsRestart(): Promise<AgentRunsOverview>;
  autopilotGet(id: string): Promise<AutopilotStatus>;
  autopilotSave(id: string | null, name: string, charter: AutopilotCharter): Promise<AutopilotStatus>;
  autopilotAction(id: string, action: AutopilotAction): Promise<AutopilotStatus>;
  aiLog(limit: number): Promise<AiCallRow[]>;
  /** AI usage per provider and model, last day and last week (free keys run out quietly otherwise). */
  aiUsage(): Promise<AiUsageView>;
  /** Every call, BRAIN's and each AI provider's, newest first: one source (`brain`, `ai` or a provider id) or all. */
  apiLog(source: string | null, failuresOnly: boolean, limit: number): Promise<ApiLogPage>;

  // Osmosis
  osmosisScopes(): Promise<OsmosisScope[]>;
  /** Every live alpha of a scope, regular ones first, with its type, PnL and points. */
  osmosisAlphas(scope: CatalogScope): Promise<OsmosisAlpha[]>;
  osmosisCompare(scope: CatalogScope, options: OsmosisOptions | null, explain: boolean): Promise<OsmosisView>;
  osmosisShadow(scope: CatalogScope, challenger?: [string, number][]): Promise<ShadowAllocation | null>;
  osmosisSavePlan(scope: CatalogScope, index: number, options: OsmosisOptions | null): Promise<string>;
  osmosisPlans(): Promise<OsmosisPlan[]>;
  osmosisApply(planId: string, dryRun: boolean): Promise<OsmosisApplyReport>;
  /** Sets every alpha holding points in the scope to None (step one before a new allocation). */
  osmosisClear(scope: CatalogScope, dryRun: boolean): Promise<OsmosisApplyReport>;
  osmosisDeletePlan(planId: string): Promise<void>;
  // Data: access, coverage and sync jobs (run in the background; control them as tasks).
  dataOverview(): Promise<DataOverview>;
  syncQueue(job: SyncJob): Promise<string>;
  syncEverything(fields: boolean): Promise<string[]>;
  settingsForm(query: FormQuery): Promise<SettingsForm | null>;
  // Race Control: simulate from the Workbench, the queue, the submit flow.
  /** The research ledger. */
  ledgerOverview(): Promise<LedgerOverview>;
  ledgerHypothesis(id: string): Promise<HypothesisView>;
  ledgerCreate(draft: HypothesisDraft): Promise<HypothesisView>;
  /** A draft named for today, for a quick idea. */
  ledgerScratch(): Promise<HypothesisView>;
  ledgerUpdate(id: string, draft: HypothesisDraft): Promise<HypothesisView>;
  ledgerSeal(id: string, rationale: string): Promise<HypothesisView>;
  /** Records that the held-out period was looked at; every later trial is marked. */
  ledgerUnseal(id: string, rationale: string): Promise<HypothesisView>;
  ledgerDecide(id: string, status: Exclude<HypothesisStatus, 'draft'>, rationale: string, trialIds: string[]): Promise<HypothesisView>;
  /** Only a hypothesis with no trials and no decisions can be deleted. */
  ledgerDelete(id: string): Promise<void>;
  ledgerNote(id: string, body: string): Promise<HypothesisView>;
  ledgerUnfiled(limit: number): Promise<LedgerTrial[]>;
  experiments(): Promise<ExperimentSummary[]>;
  alphaFamilyScores(): Promise<AlphaFamilyScore[]>;
  experiment(reference: string): Promise<ExperimentView | null>;
  experimentFeedback(id: string, feedback: string): Promise<void>;
  /** Files trials that ran without a hypothesis under one; it cannot be undone. */
  ledgerFile(trialIds: string[], hypothesisId: string, reason: string): Promise<number>;
  /** Write the hypothesis a potential alpha's expression implies (AI when connected, else a structural starter), create it, and file the given trials under it for re-simulation. */
  ledgerHypothesize(expression: string, numbers?: unknown, trialIds?: string[]): Promise<Hypothesized>;
  /** An alpha's write-up as it stands (state `none` when not started). */
  writeupView(alphaId: string): Promise<WriteupView>;
  /** The AI names the steps and writes the comment and description; checked against the alpha. Without AI, plain names for you to complete. */
  writeupWrite(alphaId: string): Promise<WriteupView>;
  /** Saves your edits to the draft. */
  writeupSave(alphaId: string, draft: WriteupDraft): Promise<WriteupView>;
  /** Re-simulates the rewritten code with the original's settings; once it matches, the name and description go on BRAIN. Never runs the submission check, asks for correlations or submits. */
  writeupQueue(alphaId: string): Promise<WriteupView>;
  /** Moves a running write-up on (and follows it in the background). */
  writeupAdvance(alphaId: string): Promise<WriteupView>;
  /** Robustness instruments for an alpha, with what each costs and has found. */
  robustness(alphaId: string): Promise<Robustness>;
  /** Queues the chosen instruments' variants that have no result yet, as linked diagnostics. */
  robustnessRun(alphaId: string, instruments: Instrument[]): Promise<Robustness>;
  /** Accepts a checklist item as it is, with a written reason that is kept for good. */
  submissionWaive(alphaId: string, item: string, reason: string): Promise<Review>;
  /** Data intelligence. */
  datasetsOverview(): Promise<DatasetCard[]>;
  datasetPage(id: string): Promise<DatasetPage>;
  /** Each field of a dataset as the generator reads it: kind and how often it changes. */
  fieldProfiles(datasetId: string): Promise<FieldProfileView[]>;
  /** Your correction of a field's kind and cadence (both null: back to Pitwall's reading). */
  fieldProfileSet(fieldId: string, kind: FieldKindOfData | null, cadence: FieldCadence | null): Promise<void>;
  /** The AI Engineer reads a dataset's fields (metadata only); your corrections are kept. */
  fieldProfilesClassify(datasetId: string): Promise<FieldsClassified>;
  catalogChanges(days: number): Promise<CatalogChange[]>;
  decommissionWatch(): Promise<DecommissionWatch>;
  fieldDossier(field: string, scope: string): Promise<Dossier>;
  /** Queues the probes a field's quick (or full) dossier still lacks. */
  fieldProbe(field: string, scope: string, full: boolean): Promise<Dossier>;
  datasetProbePlan(dataset: string, scope: string): Promise<DatasetProbePlan>;
  /** Queues the quick dossier of one field per family; returns how many simulations. */
  datasetProbe(dataset: string, scope: string): Promise<number>;
  /** The rulebook in force, your edits, and the entries BRAIN contradicts. */
  rulebookView(): Promise<RulebookView>;
  /** Edits one entry (a threshold id, `setting:NAME` or `prior:CATEGORY`); null resets it. */
  ruleEdit(id: string, value: unknown, reason: string): Promise<RulebookView>;
  rulebookExport(): Promise<string>;
  setupSheet(dataset: string, scope: string): Promise<SetupSheet>;
  /** Queues the experiment's cells that have no result yet. */
  advisorRun(dataset: string, scope: string): Promise<SetupSheet>;
  advisorReport(): Promise<AdvisorReport>;
  transferStudy(from: string, to: string): Promise<TransferStudy>;
  fieldMatrix(scopes: CatalogScope[], minimum: number, query: string, coverage: number, offset: number): Promise<FieldMatrix>;
  fieldSets(edit?: [name: string, set: FieldSet | null]): Promise<FieldSet[]>;
  /** Settings for each expression by a plan (the same, the Setup Sheet's for its data, or spread in turn). */
  settingsAllocate(base: SimSettings, expressions: string[], plan: SettingsPlan): Promise<SimSettings[]>;
  simPreflight(request: ManualRequest): Promise<Preflight>;
  /** A Python alpha checked line by line against BRAIN's rules, in its scope. */
  pyCheck(source: string, settings: SimSettings): Promise<PyReport>;
  /** A Fast Expression as a Python alpha: by the rules, or the AI Engineer when they cannot (or `ai` asks). */
  pyTranslate(expression: string, settings: SimSettings, ai: boolean): Promise<PyTranslation>;
  /** Promising alphas to lower the correlation of: your unsubmitted regular alphas, best first. */
  decorrelateCandidates(limit: number): Promise<DecorrelateOriginal[]>;
  /** An alpha and its variants (other distributions of the same idea), checked in its scope. */
  /** An alpha and its variants; an alpha not stored here is fetched from BRAIN by its id, and
   * `refresh` fetches it again even when it is. */
  decorrelatePlan(alphaId: string, refresh?: boolean, goal?: ReworkGoal, field?: string | null): Promise<DecorrelatePlan>;
  /** Genetic engineering: the alpha's operators replaced as asked, each offspring checked in its scope and reading only its own data. */
  decorrelateGenetic(alphaId: string, goal: ReworkGoal, spec: GeneticSpec): Promise<DecorrelateVariant[]>;
  /** Replace the original data fields with compatible choices in the alpha's scope. */
  decorrelateFieldSwaps(alphaId: string, fields: string[]): Promise<DecorrelateVariant[]>;
  /** The simulated variants compared; `fetch` queues a daily-PnL fetch for those without it. */
  decorrelateCompare(alphaId: string, fetch: boolean, goal?: ReworkGoal): Promise<DecorrelateComparison>;
  /** BRAIN's checks run on every variant that passes the other bars and has not been checked; the comparison again. */
  decorrelateChecks(alphaId: string, goal?: ReworkGoal): Promise<DecorrelateComparison & { checked: number }>;
  /** Small samples of Python alphas from matrix fields: by the rules, and by the AI Engineer when `ai` asks. Nothing is simulated. */
  pyGenerate(fields: string[], settings: SimSettings, count: number, seed: number, ai: boolean): Promise<PyGeneration>;
  /** A research batch compiled with the operator kit and checked, ready to simulate (one each). */
  pyBatch(req: PyBatchRequest): Promise<PyBatch>;
  /** The operator kit: its research directions and operators. */
  pyKit(): Promise<PyKit>;
  /** One Operator Ladder rung: fields (rung 0) or trials to wrap, through every chosen operator. */
  ladderRung(req: RungRequest): Promise<Rung>;
  /** A ladder's simulated trials, judged (trusted ones ranked by fitness, then Sharpe). */
  ladderJudge(trialIds: string[], spec: LadderSpec): Promise<TrialJudged[]>;
  /** Your best and usual operators, and the quarter's operator audit. */
  operatorStanding(): Promise<OperatorStanding>;
  operatorQuarter(quarter: string): Promise<OperatorAudit>;
  operatorSubmissions(quarter: string, operator: string): Promise<OperatorSubmission[]>;
  refreshQuarterOperators(): Promise<void>;
  /** What did best for you in each market, from your submitted alphas. */
  yourRecord(req: RecordRequest): Promise<YourRecord>;
  /** Fetches the promising unsubmitted alphas (above the thresholds) and recommends an action for each. */
  harvest(minSharpe: number, minFitness: number, limit: number): Promise<HarvestItem[]>;
  /** Checks one harvested alpha's self-correlation with your book (one at a time), with its updated action. */
  harvestCorrelation(alphaId: string, minSharpe: number, minFitness: number): Promise<HarvestItem>;
  /** Fields few researchers use with good coverage and history, ranked by your record. */
  untappedFields(req: FinderRequest): Promise<FoundFields>;
  /** Alphas clearing the Power Pool marks, least correlated with each other first. */
  powerPool(marks: PowerPoolMarks): Promise<PowerPoolPicked>;
  /** Review the PowerPoolSelected-tagged alphas of a region: which to keep, which to untag, the ≥25 target. */
  powerPoolReview(marks: PowerPoolMarks): Promise<PowerPoolReview>;
  /** The efficient frontier of an Osmosis scope's alphas; null with too little shared PnL. */
  osmosisFrontier(scope: CatalogScope, includeSuper: boolean): Promise<Frontier | null>;
  /** Kept daily Genius snapshots, newest first, with what moved. */
  geniusHistory(limit: number): Promise<GeniusSnapshot[]>;
  /** Runs a Python alpha on synthetic data with your own Python and NumPy; nothing is sent. */
  pyHarness(source: string, options: HarnessOptions): Promise<HarnessReport>;
  /** Makes Pitwall's own Python environment with NumPy (from the system's Python; NumPy from PyPI). */
  pySetup(): Promise<PythonSetup>;
  simQueue(requests: ManualRequest[], allowRepeat: boolean): Promise<Queued[]>;
  queueOverview(compact?: boolean): Promise<QueueOverview>;
  /** Cancels before BRAIN has it; `abandon` also stops following one BRAIN is running (already charged). */
  queueCancel(jobId: string | null, trialId: string | null, abandon?: boolean): Promise<void>;
  /** Cancels many simulations not yet sent: the listed ones, or every one from a source, or every one except the campaigns'. Returns how many. */
  queueCancelMany(source: SimSource | null, trialIds: string[]): Promise<number>;
  queuePauseProcess(experimentId: string, paused: boolean): Promise<void>;
  queueStopProcess(experimentId: string): Promise<void>;
  queueDismissProcess(id: string): Promise<void>;
  queueCancelProcessWaiting(experimentId: string): Promise<number>;
  /** Clears everything fetched from BRAIN for this account (your research stays; a backup is taken first). Type RESET to confirm. */
  /** Starts the account over: every record, backup and export removed; you stay signed in. `forgetAi` also removes the AI providers and their keys. */
  dataReset(confirm: string, forgetAi: boolean): Promise<ResetReport>;
  /** Stops running simulations (the jobs named, or all): cancelled on BRAIN where it allows it; new sends then wait two minutes. */
  queueStopRunning(jobIds: string[]): Promise<StopReport>;
  /** Sends again at once instead of waiting after stopping. */
  queueReleaseSends(): Promise<void>;
  /** Failed jobs (all, or the ones named) go again: results BRAIN has are re-read for free, refused requests are re-sent. */
  queueRetry(jobIds?: string[]): Promise<RetryReport>;
  queueSetConcurrency(limit: number): Promise<Concurrency>;
  /** The recent simulations from one source, newest first. */
  queueProcessResults(id: string, offset: number, limit: number): Promise<ManualTrial[]>;
  queueTrials(source: SimSource | null, limit?: number): Promise<ManualTrial[]>;
  /** Clears from the Queue's view every finished result that showed no potential — of one source, or of all (null). The ledger is untouched; results with potential and live alphas are kept. Resolves with how many were cleared. */
  queueDismissNoPotential(source: SimSource | null): Promise<number>;
  /** How many finished no-potential results a cleanup would clear for a source (or all). */
  queueNoPotentialCount(source: SimSource | null): Promise<number>;
  /** Brings back every result a cleanup cleared from the Queue's view. Resolves with how many. */
  queueRestoreDismissed(): Promise<number>;
  /** The concurrency settings every way of simulating uses, and what is with BRAIN now. */
  concurrencyGet(): Promise<Concurrency>;
  concurrencySet(settings: ConcurrencySettings): Promise<Concurrency>;
  /** Your alphas clustered by the correlation of their daily PnL, in heatmap order. */
  strategyPoolMap(options?: PoolMapOptions): Promise<PoolMap>;
  /** Pyramids, this quarter's Genius figures and the untouched pyramids. */
  strategyOverview(): Promise<StrategyOverview>;
  /** Where your research has gone, per pyramid, over the last `days` days (default 90). */
  coverageMap(days?: number): Promise<CoverageMap>;
  /** A scope's fields no alpha has used (free to simulate — uncounted against the daily limit), grouped by dataset, with the PV1 support fields allowed beside them. */
  freeFields(scope: CatalogScope): Promise<FreeFieldReport>;
  /** What worked: operator changes that improved an alpha in a region (null: all regions), by data category, learned from the research ledger over the last `days` days (default 180). */
  learnings(region: string | null, days?: number): Promise<Learnings>;
  /** Each live alpha's weekly PnL since submission against its in-sample weeks (or one alpha's). */
  processControl(alphaId?: string | null): Promise<ControlWatch>;
  /** Your submitted alphas combined by every SuperAlpha-like weighting on their daily PnL. */
  strategyComboLab(request: ComboRequest): Promise<ComboLab>;
  /** The data folder, its size, whether a sync service copies it, and the backups kept. */
  dataCare(): Promise<DataCare>;
  /** A consistent copy of the account database, kept in the backups folder. */
  backupNow(): Promise<BackupInfo>;
  /** Sets the automatic-backup policy; older automatic backups beyond it are removed. */
  backupPolicySet(policy: BackupPolicy): Promise<BackupPolicy>;
  /** Deletes one backup. */
  backupDelete(name: string): Promise<void>;
  /** Whether the computer is kept awake while simulations and research run. */
  keepAwakeGet(): Promise<boolean>;
  keepAwakeSet(on: boolean): Promise<boolean>;
  /** The daily clean-up of unpromising results and old logs. */
  cleanupGet(): Promise<CleanupView>;
  cleanupSet(policy: CleanupPolicy): Promise<CleanupView>;
  cleanupNow(): Promise<CleanupReport>;
  deleteLocalSimulations(): Promise<number>;
  /** Replaces the records with a backup's; returns the snapshot taken just before, to undo it. */
  backupRestore(name: string): Promise<BackupInfo>;
  /** One kind of record written to a new file in the exports folder. */
  exportData(what: ExportKind, format: ExportFormat, filter?: ExportFilter): Promise<Exported>;
  /** Shows an export or a backup in the file manager. */
  revealFile(path: string): Promise<void>;
  /** Copies the data folder to an empty or new folder (databases as consistent snapshots) and uses it from the next start; the old copy stays. Refused while work is in flight. */
  dataMove(to: string): Promise<MoveReport>;
  /** Removes the signed-in account's data from this computer for good (records, backups, remembered sign-in) once `confirm` repeats its id, and signs out. BRAIN is not touched. */
  accountWipe(confirm: string): Promise<Wiped>;
  /** Starts the app again (after the data folder moved). */
  appRestart(): Promise<void>;
  /** The places in your records that answer a question; with `ai`, also the crew's cited answer. */
  askRecords(question: string, ai?: boolean): Promise<RecordAnswer>;
  /** Whether this account finished the welcome flow. */
  onboardingState(): Promise<OnboardingState>;
  onboardingFinish(): Promise<void>;
  /** The properties a SuperAlpha selection can test and the statistics a combo can weight by. */
  superVocabulary(): Promise<SuperVocabulary>;
  /** Selection templates expanded over their `{variables}`, each checked in the selection scope. */
  superExpand(templates: string[], variables: Record<string, string[]>, paired?: string[][]): Promise<SuperExpansion>;
  /** How many of your alphas each selection picks, as BRAIN counts them (no simulation spent). */
  superCount(settings: SimSettings, selections: string[]): Promise<SelectionCount[]>;
  /** Fresh selection templates and combo expressions generated without AI (random, non-repeating). */
  superSuggest(settings: SimSettings, own: boolean, count: number, pool?: 'atom' | 'powerPool' | 'both', combosOnly?: boolean): Promise<SuperSuggested>;
  /** The anti-overfit check of a SuperAlpha: its components re-run counted only from their OS start. */
  superOsRerun(alphaId: string): Promise<GateRecord>;
  /** Queues every selection × combo × universe × neutralization as a SuperAlpha (at most 200). */
  superQueue(selections: string[], combos: string[], sweep: SuperSweep, settings: SimSettings, label?: string | null): Promise<Queued[]>;
  submissionReview(alphaId: string): Promise<Review>;
  submissionFetch(alphaId: string, step: 'checks' | 'self' | 'prod' | 'merged'): Promise<Review>;
  submissionSubmit(alphaId: string, confirm: boolean): Promise<{ outcome: SubmitOutcome; review: Review }>;
  /** Notices from background work: simulations done, quota low, sign-in needed, syncs done. */
  onNotice(listener: (n: Notice) => void): Promise<() => void>;
  notificationsGet(): Promise<boolean>;
  notificationsSet(enabled: boolean): Promise<boolean>;
}

export function isCommandError(e: unknown): e is CommandError {
  return typeof e === 'object' && e !== null && 'kind' in e && 'message' in e;
}

export function errorMessage(e: unknown): string {
  if (isCommandError(e)) return e.message;
  if (e instanceof Error) return e.message;
  return String(e);
}

/** What retrying failed jobs did. */
export interface RetryReport {
  jobs: number;
  /** Simulations BRAIN ran whose results are read again (no new simulation). */
  reread: number;
  /** Simulations BRAIN refused, sent again. */
  resent: number;
}

/** One property a SuperAlpha selection can test. */
export interface SelectionAttribute {
  name: string;
  kind: 'enum' | 'numeric' | 'string' | 'list' | 'flag';
  values: string[];
  example: string;
  help: string;
}

/** Generated SuperAlpha parts: selection templates and combo expressions, written without AI. */
export interface SuperSuggested {
  selections: string[];
  combos: string[];
}

export interface SuperVocabulary {
  attributes: SelectionAttribute[];
  /** Members of `generate_stats(alpha)` a combo can weight by. */
  stats: string[];
  selectionExamples: string[];
  comboExamples: string[];
  /** A selection under this many alphas is thin. */
  minComponents: number;
  maxConcurrent: number;
}

export interface ExpandedSelection {
  expression: string;
  ok: boolean;
  error: string | null;
}

export interface SuperExpansion {
  selections: ExpandedSelection[];
  truncated: boolean;
  error: string | null;
}

export interface SelectionCount {
  selection: string;
  count: number | null;
  message: string;
  usable: boolean;
}

export interface SuperSweep {
  universes: string[];
  neutralizations: string[];
}

/** One gate of the quality funnel: what it measured, the threshold and the verdict. */
export interface GateRecord {
  gate: string;
  /** `free`, `local`, `budgeted`, `rationed` or `human`. */
  class: string;
  value: number | null;
  threshold: number | null;
  passed: boolean;
  detail: string;
  at: number;
}

export interface PoolMapOptions {
  region?: string | null;
  delay?: number | null;
  threshold?: number | null;
  limit?: number | null;
  includeUnsubmitted?: boolean;
}

export interface PoolAlpha {
  alphaId: string;
  region: string;
  delay: number;
  universe: string | null;
  sharpe: number | null;
  categories: string[];
  /** Index into `PoolMap.clusters`. */
  cluster: number;
}

export interface PoolCluster {
  members: string[];
  meanCorrelation: number;
  /** The data categories its members use most, with how many use each. */
  categories: [string, number][];
  crowded: boolean;
}

export interface PoolMap {
  /** In heatmap order: correlated alphas adjacent. */
  alphas: PoolAlpha[];
  /** Row-major correlations in the same order. */
  matrix: (number | null)[];
  clusters: PoolCluster[];
  threshold: number;
  withoutPnl: string[];
  leftOut: number;
  meanAbsCorrelation: number | null;
  crowdedShare: number;
}

export interface PyramidCell {
  region: string;
  delay: number;
  category: string;
  /** Live alphas among those fetched. */
  live: number;
  /** Alphas submitted this quarter: BRAIN's own count when fetched (grid.source 'brain'). */
  thisQuarter: number;
  offered: boolean;
  /** BRAIN's current multiplier, when fetched. */
  multiplier: number | null;
}

export interface PyramidGrid {
  quarter: string;
  rows: [string, number][];
  categories: string[];
  /** Category names as BRAIN gives them, by id. */
  labels: Record<string, string>;
  cells: PyramidCell[];
  /** 'brain': the quarter's counts are BRAIN's own; 'alphas': counted from your fetched alphas. */
  source: 'brain' | 'alphas';
  /** When BRAIN's account figures were fetched (ms), if ever. */
  fetchedAt: number | null;
}

/** Each figure is BRAIN's own or counted from the alphas fetched from it; null means not fetched. */
export interface GeniusStats {
  quarter: string;
  signals: number;
  signalsFromBrain: boolean;
  pyramids: number;
  pyramidsFromBrain: boolean;
  avgOperators: number | null;
  avgFields: number | null;
  /** Operators summed over `operatorsOver` alphas with BRAIN or locally computed counts. */
  operatorsSum: number | null;
  operatorsOver: number;
  fieldsSum: number | null;
  /** Alphas averaged, and how many carried BRAIN's own operator count. */
  counted: number;
  operatorsFromBrain: number;
  regularSubmissions: number;
  totalOperators: number;
  totalFields: number;
  /** Days in a row with a simulation, from BRAIN's daily records. */
  streak: number | null;
  /** The streak reaches the oldest record fetched: at least this long. */
  streakAtLeast: boolean;
  longestStreak: number | null;
  simulationsToday: number | null;
  geniusLevel: string | null;
  live: number;
  fetchedAt: number | null;
}

export interface StrategyOverview {
  grid: PyramidGrid;
  genius: GeniusStats;
  /** Alphas a pyramid needs in a quarter to count. */
  threshold: number;
  complete: number;
  started: number;
  /** Untouched pyramids: the highest multiplier first (when fetched), then the least covered regions. */
  gaps: { region: string; delay: number; category: string; multiplier?: number | null }[];
}

export interface ComboRequest {
  region: string;
  delay: number;
  category?: string | null;
  alphaIds?: string[];
  top?: number | null;
  window?: number | null;
  osOnly?: boolean;
}

export interface ComboResult {
  method: 'equalWeight' | 'irWeighted' | 'correlationPenalised' | 'hrp';
  label: string;
  weights: [string, number][];
  sharpe: number;
  /** Largest fall from a peak, as a share of the total absolute daily PnL. */
  drawdown: number;
  days: number;
  bestSingle: number;
}

export interface ComboLab {
  members: { alphaId: string; sharpe: number | null; categories: string[] }[];
  missingPnl: string[];
  combos: ComboResult[];
  window: number;
  osOnly: boolean;
}

// ── Data care ───────────────────────────────────────────────────────────────────────────────────

export type BackupKind = 'manual' | 'auto' | 'beforeRestore' | 'safety';

/** The daily clean-up of unpromising results (unsubmitted, weak, older than a few days). */
export interface CleanupPolicy {
  enabled: boolean;
  /** An unsubmitted alpha with |in-sample Sharpe| below this is unpromising. */
  minSharpe: number;
  olderThanDays: number;
}

export interface CleanupReport {
  alphas: number;
  removed: [string, number][];
  at: number;
}

export interface CleanupView {
  policy: CleanupPolicy;
  last: CleanupReport | null;
  /** Alphas the policy calls unpromising now. */
  unpromising: number;
  localSimulations: number;
}

/** How often an automatic backup is written, and how many are kept (1 to 10). */
export interface BackupPolicy {
  every: 'off' | 'day' | 'week';
  keep: number;
}

export interface BackupInfo {
  name: string;
  path: string;
  kind: BackupKind;
  bytes: number;
  createdAt: number;
  /** The database schema version inside. */
  schemaVersion: number | null;
}

export interface MoveReport {
  from: string;
  to: string;
  databases: number;
  files: number;
  bytes: number;
  /** Where the pointer to the new folder was written (the default data folder), if one was needed. */
  pointer: string | null;
  /** The sync service the new folder sits in, if any. */
  synced: string | null;
}

export interface Wiped {
  account: string;
  bytes: number;
}

export interface DataCare {
  /** The signed-in account, whose records these are. */
  account: string;
  folder: string;
  database: string;
  databaseBytes: number;
  /** The sync service the data folder sits in (OneDrive, Dropbox, iCloud Drive…), if any. */
  synced: string | null;
  backupsFolder: string;
  /** Newest first. */
  backups: BackupInfo[];
  keepAuto: number;
  policy: BackupPolicy;
  /** What all the backups take on disk. */
  backupsBytes: number;
  /** Simulations in flight and tasks running now: a restore cuts them short. */
  inFlight: number;
  tasksRunning: number;
}

export type ExportKind = 'alphas' | 'trials' | 'hypotheses' | 'decisions' | 'pnl';
export type ExportFormat = 'csv' | 'json' | 'jsonl';

export interface ExportFilter {
  region?: string | null;
  delay?: number | null;
  status?: string | null;
  hypothesisId?: string | null;
  alphaIds?: string[];
}

export interface Exported {
  what: ExportKind;
  path: string;
  rows: number;
}

// ── Welcome ─────────────────────────────────────────────────────────────────────────────────────

export interface OnboardingState {
  done: boolean;
}

// ── Ask your records ────────────────────────────────────────────────────────────────────────────

export type RecallKind = 'hypothesis' | 'decision' | 'note' | 'lesson' | 'mission' | 'campaign' | 'journal' | 'crew' | 'template' | 'alpha' | 'trial';

export interface RecallHit {
  kind: RecallKind;
  /** What to open: a hypothesis, mission, campaign, crew thread, template or alpha id (a simulation's alpha, or its own id while it has none). */
  ref: string;
  at: number;
  title: string;
  /** The matching passage, matched words in [ ]. */
  snippet: string;
  text: string;
}

export interface RecordAnswer {
  question: string;
  /** Best first; an answer's [n] is hits[n - 1]. */
  hits: RecallHit[];
  answer: string | null;
  /** "search", or the provider and model that answered. */
  by: string;
}
