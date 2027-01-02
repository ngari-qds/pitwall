// Browser preview: an in-memory stand-in for the Rust core, so the UI can be developed and tested
// with `pnpm dev` in any browser. It never talks to BRAIN. The app shows a "Preview" badge while it is
// in use. Sign in with any email and the password `preview`; an email containing "bio" walks through
// the biometric flow.

import type { AlphaRow, Api, Correlated, ExplainFinding, ExplainRewrite, Explanation, FieldHit, FxDiagnostic, FxReport, HomeSummary, LearnedParam, OperatorRef, OperatorReference, OperatorRow, Series, SessionState, SimSettings } from './types';
import { syntheticPnl } from './previewPnl';
import { previewResearch } from './previewResearch';
import { previewOsmosis } from './previewOsmosis';
import { previewAlphasFetchedAt, previewData } from './previewData';
import { previewQueueCounts, previewRace, previewTrials } from './previewRace';
import { previewSuper } from './previewSuper';
import { previewStrategy } from './previewStrategy';
import { previewCare } from './previewCare';
import { previewOnboarding } from './previewOnboarding';
import { previewAsk } from './previewAsk';
import { previewLedger } from './previewLedger';
import { previewRobust, type PreviewBase } from './previewRobust';
import { previewIntel } from './previewIntel';
import { previewAgentRuns } from './previewAgentRuns';
import { previewAdvisor } from './previewAdvisor';
import { previewWriteup } from './previewWriteup';
import { previewTemplates } from './previewTemplates';
import { previewSpc } from './previewSpc';
import { previewDecorrelate } from './previewDecorrelate';
import { previewTools } from './previewTools';
import { previewLicense } from './previewLicense';
import { pearson } from '../lib/series';
import { maskEmail } from '../lib/mask';
import { deflate } from './previewStats';

const listeners = new Set<(s: SessionState) => void>();
let state: SessionState = { state: 'signedOut', email: null };
let biometricApproved = false;
/** The address signed in with; the window only ever sees it masked, as in the desktop app. */
let remembered: string | null = null;

function set(next: SessionState) {
  state = 'email' in next && next.email ? ({ ...next, email: maskEmail(next.email) } as SessionState) : next;
  for (const l of listeners) l(state);
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
/** Alphas whose yearly statistics the preview has "fetched". */
const previewYearly = new Set<string>();

// The preview's stand-in for a session ending while in use (BRAIN asks for a biometric check).
if (typeof window !== 'undefined') {
  (window as unknown as { __pitwallEndSession?: () => void }).__pitwallEndSession = () => {
    if (state.state === 'active') set({ state: 'locked', email: state.email, reason: { kind: 'biometricRequired' } });
  };
}

function activate(email: string): SessionState {
  return {
    state: 'active',
    email,
    userId: 'PREVIEW01',
    expiresAt: Math.floor(Date.now() / 1000) + 4 * 3600,
    permissions: ['CONSULTANT', 'MULTI_SIMULATION'],
    renewable: true,
    persistent: true,
  };
}

const FIELDS: FieldHit[] = [
  { id: 'close', datasetId: 'pv1', kind: 'MATRIX', description: 'Daily close price', coverage: 1, userCount: 51234, alphaCount: 912345 },
  { id: 'returns', datasetId: 'pv1', kind: 'MATRIX', description: 'Daily returns', coverage: 1, userCount: 48102, alphaCount: 801233 },
  { id: 'volume', datasetId: 'pv1', kind: 'MATRIX', description: 'Daily traded volume', coverage: 1, userCount: 40211, alphaCount: 611020 },
  { id: 'industry', datasetId: 'pv1', kind: 'GROUP', description: 'Industry classification', coverage: 1, userCount: 30111, alphaCount: 400233 },
  { id: 'nws12_afterhsz_120_min', datasetId: 'news12', kind: 'VECTOR', description: 'After-hours news sentiment, 120 minutes', coverage: 0.71, userCount: 902, alphaCount: 4011 },
  { id: 'fnd6_newa2v1300_rdipa', datasetId: 'fundamental6', kind: 'MATRIX', description: 'R&D in-process acquisition write-off', coverage: 0.38, userCount: 211, alphaCount: 980 },
  { id: 'assets', datasetId: 'fundamental6', kind: 'MATRIX', description: 'Total assets', coverage: 0.92, userCount: 2100, alphaCount: 30111 },
  { id: 'sales', datasetId: 'fundamental6', kind: 'MATRIX', description: 'Net sales', coverage: 0.9, userCount: 1500, alphaCount: 22011 },
  { id: 'debt', datasetId: 'fundamental6', kind: 'MATRIX', description: 'Total debt', coverage: 0.85, userCount: 700, alphaCount: 9012 },
  { id: 'operating_income', datasetId: 'fundamental6', kind: 'MATRIX', description: 'Operating income', coverage: 0.88, userCount: 900, alphaCount: 12000 },
  { id: 'est_eps', datasetId: 'analyst4', kind: 'MATRIX', description: 'Consensus EPS estimate', coverage: 0.8, userCount: 600, alphaCount: 7100 },
  { id: 'est_revisions', datasetId: 'analyst4', kind: 'MATRIX', description: 'Net EPS estimate revisions', coverage: 0.74, userCount: 300, alphaCount: 2200 },
  { id: 'snt_buzz', datasetId: 'sentiment1', kind: 'MATRIX', description: 'Social media buzz', coverage: 0.66, userCount: 420, alphaCount: 3900 },
];

const op = (name: string, scopes: string[], category: string, definition: string, description: string): OperatorRow => ({ name, scopes, category, definition, description, level: 'ALL', available: true });
/** What the preview's failed simulations taught (a stand-in). */
const previewLearned: LearnedParam[] = [
  { operator: 'vec_choose', param: 'nth', byName: false, message: 'Parameter "nth" is required for reducer_choose.', at: Date.now() - 3_600_000 },
];

/** The preview's operators as the compiler reads them: a placeholder default (`nth = k`) is required. */
/** Your choices in the preview: use an operator, never, or let Pitwall decide. */
const previewAccess = new Map<string, boolean>();

function previewOperatorReference(): OperatorReference {
  const defs: [string, string, string[], string][] = [
    ['rank', 'Cross Sectional', ['REGULAR', 'COMBO'], 'rank(x, rate=2)'],
    ['ts_mean', 'Time Series', ['REGULAR', 'COMBO'], 'ts_mean(x, d)'],
    ['ts_backfill', 'Time Series', ['REGULAR', 'COMBO'], 'ts_backfill(x,lookback = d, k=1)'],
    ['ts_decay_exp_window', 'Time Series', ['REGULAR', 'COMBO'], 'ts_decay_exp_window(x, d, factor = f)'],
    ['group_neutralize', 'Group', ['REGULAR', 'COMBO'], 'group_neutralize(x, group)'],
    ['vec_avg', 'Vector', ['REGULAR', 'COMBO'], 'vec_avg(x)'],
    ['vec_choose', 'Vector', ['REGULAR', 'COMBO'], 'vec_choose(x,nth=k)'],
    ['reduce_choose', 'Reduce', ['COMBO'], 'reduce_choose(input, nth, ignoreNan=true)'],
    ['generate_stats', 'Special', ['COMBO'], 'generate_stats(alpha)'],
    ['in', 'Special', ['SELECTION'], 'in'],
    ['one_side', 'Cross Sectional', ['REGULAR', 'COMBO'], 'one_side(x , side = long )'],
    ['ts_target_tvr_decay', 'Time Series', ['REGULAR'], 'ts_target_tvr_decay(x, lambda_min=0, lambda_max=1, target_tvr=0.1)'],
  ];
  // As BRAIN lists them for this account: everything listed is usable unless BRAIN refused it or you
  // turned it off.
  const refused = new Set(['ts_target_tvr_decay']);
  const forms: Record<string, [string, string[]]> = {
    rank: ['the cross-sectional rank', ['rank({x})', 'rank({x}, rate=0)']],
    ts_mean: ['its average', ['ts_mean({x}, {d})']],
    ts_delta: ['its change', ['ts_delta({x}, {d})']],
    group_neutralize: ['neutral within its group', ['group_neutralize({x}, {g})']],
    if_else: ['long above its mean, short below', ['if_else({x} > ts_mean({x}, {d}), rank({x}), -rank({x}))']],
    one_side: ['the long side only, or the short', ['one_side(zscore({x}), side=long)', 'one_side(zscore({x}), side=short)']],
    ts_target_tvr_decay: ['decayed to a target turnover', ['ts_target_tvr_decay({x}, lambda_min=0, lambda_max=1, target_tvr=0.1)']],
    vec_choose: ['the first value', ['vec_choose({x}, nth=0)']],
  };
  const operators: OperatorRef[] = defs.map(([name, category, scopes, definition]) => {
    const inner = definition.includes('(') ? definition.slice(definition.indexOf('(') + 1, definition.lastIndexOf(')')) : '';
    const params = inner ? inner.split(',').map((p) => p.trim()) : [];
    const required: string[] = [];
    const optional: string[] = [];
    for (const p of params) {
      const [n, d] = p.split('=').map((t) => t.trim());
      if (d === undefined || /^[a-z]$/i.test(d)) required.push(n);
      else optional.push(n);
    }
    const level = name === 'vec_choose' ? null : 'ALL';
    const choice = previewAccess.get(name);
    const access: OperatorRef['access'] = choice === true ? 'on' : choice === false ? 'off' : refused.has(name) ? 'denied' : name === 'vec_choose' ? 'confirmed' : 'open';
    const accessNote =
      access === 'confirmed' ? 'an alpha of yours uses it' : access === 'denied' ? 'BRAIN refused it in this account (a simulation said it is not available)' : access === 'off' ? 'you turned it off' : null;
    const rule = forms[name];
    return { name, category, scopes, definition, description: null, required, optional, byName: optional, variadic: false, learned: previewLearned.filter((l) => l.operator === name).map((l) => l.param), level, access, usable: ['open', 'confirmed', 'on'].includes(access), accessNote, how: rule?.[0] ?? null, forms: rule?.[1] ?? [] };
  });
  const notListed = [
    { name: 'ts_poly_regression', category: 'Time Series', scopes: ['REGULAR'], definition: 'ts_poly_regression(y, x, d, k = 1)', description: 'Returns y - Ey, where Ey = x + x^2 + … + x^k over d days.', documentation: null },
    { name: 'group_multi_regression', category: 'Group', scopes: ['REGULAR'], definition: 'group_multi_regression(y, x1, x2, …, group, days = d)', description: 'Residual of y regressed on the x series within each group.', documentation: null },
    { name: 'vec_ir', category: 'Vector', scopes: ['REGULAR'], definition: 'vec_ir(x)', description: 'Information ratio of a vector field: mean over standard deviation.', documentation: null },
  ];
  return { operators, notListed, learned: [...previewLearned], refusals: [], quoting: [] };
}

const PREVIEW_OPERATORS: OperatorRow[] = [
  op('rank', ['REGULAR', 'SELECTION', 'COMBO'], 'Cross Sectional', 'rank(x, rate=2)', 'Ranks the input among all instruments (or alphas), from 0 to 1.'),
  op('ts_mean', ['REGULAR', 'SELECTION', 'COMBO'], 'Time Series', 'ts_mean(x, d)', 'Average of x over the past d days.'),
  op('ts_delta', ['REGULAR'], 'Time Series', 'ts_delta(x, d)', 'x today minus x d days ago.'),
  op('group_neutralize', ['REGULAR'], 'Group', 'group_neutralize(x, group)', 'Subtracts the group mean.'),
  op('if_else', ['REGULAR', 'SELECTION', 'COMBO'], 'Logical', 'if_else(cond, a, b)', 'a where the condition holds, else b.'),
  op('generate_stats', ['COMBO'], 'Special', 'generate_stats(alpha)', "The selected alphas' statistics, for weighting them."),
  op('combo_a', ['COMBO'], 'Special', 'combo_a(alpha, nlength = 250, mode = "algo1")', 'Weights the selected alphas by their recent performance.'),
  op('self_corr', ['SELECTION'], 'Alpha property', 'self_corr', "An alpha's highest correlation with your other alphas."),
  op('prod_corr', ['SELECTION'], 'Alpha property', 'prod_corr', "An alpha's correlation with production alphas."),
  op('turnover', ['SELECTION'], 'Alpha property', 'turnover', "An alpha's turnover."),
];

/** Sixty plausible alphas from two expression families, created one hour apart. */
const PREVIEW_ALPHAS: AlphaRow[] = Array.from({ length: 60 }, (_, i) => {
  const field = ['close', 'volume', 'returns'][i % 3];
  const window = [5, 10, 20, 40, 60][i % 5];
  const sharpe = 0.5 + (i % 17) / 10;
  return {
    alphaId: `PRV${String(i).padStart(5, '0')}`,
    kind: 'REGULAR',
    region: i % 4 === 3 ? 'EUR' : 'USA',
    delay: 1,
    universe: i % 4 === 3 ? 'TOP2500' : 'TOP3000',
    neutralization: 'INDUSTRY',
    code: i % 2 === 0 ? `rank(ts_mean(${field}, ${window}))` : `-rank(ts_delta(${field}, ${window}))`,
    selection: null,
    combo: null,
    status: i % 10 === 0 ? 'ACTIVE' : 'UNSUBMITTED',
    dateCreated: new Date(Date.UTC(2026, 8, 1) + i * 3_600_000).toISOString(),
    dateSubmitted: i % 10 === 0 ? new Date(Date.UTC(2026, 9, 2) + i * 3_600_000).toISOString() : null,
    name: null,
    color: i % 10 === 0 ? 'GREEN' : null,
    category: null,
    description: null,
    tags: i % 10 === 0 ? ['pitwall_prv'] : [],
    familyHash: i % 2 === 0 ? 'family-mean' : 'family-delta',
    is: { sharpe, fitness: sharpe * 0.8, turnover: 0.12 + (i % 7) / 50, returns: 0.05 + (i % 5) / 100, drawdown: 0.04, margin: 0.0006, longCount: 1500, shortCount: 1480, pnl: 1e6 * sharpe },
  };
});
// Three SuperAlphas: their code is empty; selection and combo are the parts.
PREVIEW_ALPHAS.push(
  ...[
    ['rank(-self_corr)', 'combo_a(alpha, nlength = 250, mode = "algo1")', 'ACTIVE', 2.1],
    ['rank(turnover) < 0.5', 'generate_stats(alpha)', 'UNSUBMITTED', 1.4],
    ['rank(-prod_corr)', 'combo_a(alpha)', 'UNSUBMITTED', 1.7],
  ].map(([selection, combo, status, sharpe], i): AlphaRow => ({
    alphaId: `SPR${String(i).padStart(5, '0')}`,
    kind: 'SUPER',
    region: 'USA',
    delay: 1,
    universe: 'TOP3000',
    neutralization: 'INDUSTRY',
    code: null,
    selection: selection as string,
    combo: combo as string,
    status: status as string,
    dateCreated: new Date(Date.UTC(2026, 8, 4) + i * 3_600_000).toISOString(),
    dateSubmitted: status === 'ACTIVE' ? new Date(Date.UTC(2026, 9, 5)).toISOString() : null,
    name: null,
    color: null,
    category: null,
    description: null,
    tags: [],
    familyHash: `super-${i}`,
    is: { sharpe: sharpe as number, fitness: (sharpe as number) * 0.9, turnover: 0.09, returns: 0.07, drawdown: 0.03, margin: 0.0008, longCount: 1600, shortCount: 1590, pnl: 2e6 },
  })),
);
let previewSynced: string | null = null;
const previewPnl = new Map<string, Series>();

/** Skewness and Pearson kurtosis (3 for a normal distribution) of daily PnL, and its daily Sharpe. */
function moments(values: readonly number[]) {
  const n = values.length;
  const mean = values.reduce((s, v) => s + v, 0) / n;
  let m2 = 0;
  let m3 = 0;
  let m4 = 0;
  for (const v of values) {
    const d = v - mean;
    m2 += d * d;
    m3 += d * d * d;
    m4 += d * d * d * d;
  }
  m2 /= n;
  m3 /= n;
  m4 /= n;
  return { n, sr: mean / Math.sqrt(m2), skew: m3 / m2 ** 1.5, kurtosis: m4 / (m2 * m2) };
}

const CORRELATION_DAYS = 1008;
const recent = (s: Series) => s.values.slice(-CORRELATION_DAYS);

/** A deliberately small checker: balanced brackets and a couple of lints. The desktop app runs the real compiler. */
function previewCheck(source: string): FxReport {
  const diagnostics: FxDiagnostic[] = [];
  const lineCol = (offset: number) => {
    const before = source.slice(0, offset);
    const line = before.split('\n').length;
    return { line, column: offset - before.lastIndexOf('\n') };
  };
  const push = (d: Omit<FxDiagnostic, 'line' | 'column' | 'help' | 'fix'> & Partial<Pick<FxDiagnostic, 'fix' | 'help'>>) =>
    diagnostics.push({ help: null, fix: null, ...d, ...lineCol(d.start) });
  let depth = 0;
  for (let i = 0; i < source.length; i++) {
    if (source[i] === '(') depth++;
    if (source[i] === ')') depth--;
    if (depth < 0) {
      push({ code: 'FX0001', severity: 'error', message: 'unexpected `)`', start: i, end: i + 1 });
      depth = 0;
    }
  }
  if (depth > 0) push({ code: 'FX0001', severity: 'error', message: 'expected `)` before the end of the expression', start: source.length, end: source.length });
  if (!source.trim()) push({ code: 'FX0002', severity: 'error', message: 'the expression is empty', start: 0, end: 0 });
  for (const m of source.matchAll(/ts_\w+\([^,()]+,\s*(\d+)/g)) {
    const n = Number(m[1]);
    if (![5, 10, 20, 21, 22, 40, 60, 63, 120, 126, 250, 252, 504].includes(n)) {
      const start = (m.index ?? 0) + m[0].lastIndexOf(m[1]);
      push({ code: 'FX0101', severity: 'info', message: `window ${n} is not a conventional lookback`, start, end: start + m[1].length });
    }
  }
  const ok = !diagnostics.some((d) => d.severity === 'error');
  const fields = [...new Set(FIELDS.map((f) => f.id).filter((f) => new RegExp(`\\b${f}\\b`).test(source)))];
  const operators = source.match(/\b[a-z_]+(?=\()/g) ?? [];
  return {
    simulatable: ok,
    diagnostics,
    canonical: ok ? { hash: 'preview-' + source.replace(/\s+/g, '').length.toString(16).padStart(8, '0'), familyHash: 'preview', text: source.replace(/\s+/g, '') } : null,
    formatted: ok ? source.trim() : null,
    analysis: ok
      ? {
          operatorCount: operators.length,
          uniqueFields: fields.filter((f) => f !== 'industry').length,
          fields: fields.map((f) => ({ name: f, kind: FIELDS.find((x) => x.id === f)?.kind ?? 'UNKNOWN', dataset: FIELDS.find((x) => x.id === f)?.datasetId ?? null })),
          datasets: [...new Set(fields.map((f) => FIELDS.find((x) => x.id === f)?.datasetId).filter(Boolean) as string[])],
          categories: [],
          maxLookback: null,
          powerPoolStructure: operators.length <= 8 && fields.length <= 3,
          singleDataset: null,
          structure: null,
        }
      : null,
    duplicates: [],
  };
}

function gate() {
  if (state.state !== 'active') throw { kind: 'locked', message: 'Not signed in to BRAIN.' };
}

const ledger = previewLedger(gate, previewTrials);

/** An alpha as the robustness preview sees it: a Workbench result, or one of the synced alphas. */
function previewBase(alphaId: string): PreviewBase | null {
  const t = previewTrials().find((x) => x.alphaId === alphaId);
  if (t) return { expression: t.kind === 'SUPER' ? '' : t.expression, settings: t.settings, sharpe: t.sharpe, trialId: t.id, hypothesisId: t.hypothesisId ?? null, description: null };
  const i = PREVIEW_ALPHAS.findIndex((x) => x.alphaId === alphaId);
  if (i < 0) return null;
  const a = PREVIEW_ALPHAS[i];
  return {
    expression: a.code ?? '',
    settings: { instrumentType: 'EQUITY', region: a.region ?? 'USA', universe: a.universe ?? 'TOP3000', delay: a.delay ?? 1, decay: 4, neutralization: a.neutralization ?? 'INDUSTRY', truncation: 0.08, pasteurization: 'ON', unitHandling: 'VERIFY', nanHandling: 'OFF', language: 'FASTEXPR', visualization: false },
    sharpe: a.is?.sharpe ?? null,
    trialId: null,
    hypothesisId: null,
    description: i % 3 === 0 ? 'Idea: prices overreact to short bursts of activity and revert. Data: daily price and volume. Operators: a time-series mean, ranked across the universe.' : null,
  };
}
const robust = previewRobust(gate, previewBase, (id) => previewPnl.get(id), ledger.facts);
const race = previewRace(gate, previewCheck, ledger.budget, robust.items);
const superLab = previewSuper(gate, previewCheck, race.simQueue);
const strategy = previewStrategy(gate);
const care = previewCare(gate);
const onboarding = previewOnboarding(gate);
const ask = previewAsk(gate, async () => (await ledger.api.ledgerOverview()).hypotheses);

/** Methods turned off in the browser preview (kept for the session only). */
const previewMethodsOff = new Set<string>();
let previewBudget: number | null = null;

export const previewApi: Api = {
  async aqpPlan(eventId) { gate(); return { eventId, allocated: 0, candidates: [], bookSize: 0, bookMissingHistory: 0, unlabeledOs: 0, missingCandidateHistory: 0 }; },
  async aqpAllocate() { throw { kind: 'invalid', message: 'AQP tagging requires BRAIN' }; },
  async spcRemote() { gate(); return { count: 0, results: [], form: { modelFamily: { choices: [] } } }; },
  async spcSubmitLive() { throw { kind: 'invalid', message: 'SPC submission requires BRAIN' }; },
  async spcWeightLive() { throw { kind: 'invalid', message: 'SPC weighting requires BRAIN' }; },
  async activeCompetitions() {
    gate();
    const day = 86_400_000;
    return [{
      id: 'PREVIEW-COMPETITION', name: 'Alpha Research Competition',
      startDate: new Date(Date.now() - day).toISOString(), endDate: new Date(Date.now() + 14 * day).toISOString(),
      status: 'ACCEPTED', scoring: 'PERFORMANCE', submissions: false, teamBased: false,
    }];
  },
  async competitionSubmit(competitionId, alphaId, confirm) {
    gate();
    if (competitionId !== 'PREVIEW-COMPETITION') throw { kind: 'invalid', message: 'Unknown competition' };
    return race.submissionSubmit(alphaId, confirm);
  },
  async appInfo() {
    return { version: '0.1.0', home: '(browser preview: nothing is stored)', preview: true };
  },
  async researchMethods() {
    return [
      { id: 'gen.grammar.nesting', name: 'Nesting', summary: 'Operators wrapped inside one another', detail: 'The operator grammar nests transforms, each parameter by its rule.', kind: 'rules' as const, stage: 'generate' as const, toggleable: true },
      { id: 'gen.ladder', name: 'Operator Ladder', summary: 'Fields through every operator, rung by rung', detail: 'Rung 0 runs fields through every operator; the best are wrapped again.', kind: 'rules' as const, stage: 'generate' as const, toggleable: true },
      { id: 'rework.genetic', name: 'Genetic operator swaps', summary: 'Operators replaced by ones that fit', detail: 'Replaces one operator or all with others of the same shape.', kind: 'rules' as const, stage: 'rework' as const, toggleable: true },
      { id: 'judge.gates', name: 'Quality gates', summary: 'Sharpe, fitness, turnover, drawdown bars', detail: "Every candidate is held to BRAIN's bars.", kind: 'rules' as const, stage: 'judge' as const, toggleable: false },
      { id: 'learn.record', name: 'Learning kernel', summary: 'What helped and what hurt, per region', detail: 'Each offspring is compared with its parent and recorded.', kind: 'rules' as const, stage: 'learn' as const, toggleable: false },
      { id: 'ai.draft', name: 'AI drafting', summary: 'The crew writes candidates', detail: 'With a provider and AI mode on, the crew drafts alongside the rules.', kind: 'ai' as const, stage: 'generate' as const, toggleable: true },
    ];
  },
  async settingsExport() {
    return { path: '/home/you/.pitwall/exports/pitwall-settings-preview.json', templates: 3, settings: 6 };
  },
  async settingsImport() {
    return { templatesAdded: 2, templatesKnown: 1, templatesRefused: [], rules: 1, settings: 6, ui: null };
  },
  async digestSettings() {
    return { enabled: true, hour: 18 };
  },
  async digestSet(s: { enabled: boolean; hour: number }) {
    return s;
  },
  async digestNow() {
    return {
      counts: { sent: 42, done: 39, failed: 3, ready: 2, runningCampaigns: 1 },
      quota: { remaining: 180, limit: 300 },
      title: 'Daily digest · 2 ready to submit',
      body: '42 simulation(s) sent, 39 with a result, 3 failed. 2 unsubmitted alpha(s) pass BRAIN\'s checks: ready to submit. 1 campaign(s) running. Quota: 180 of 300 left today.',
    };
  },
  async ensembleBuild() {
    return { members: [], combinedSharpe: 0, bestSingleSharpe: 0, considered: 0, tag: 'pw-ens-preview', selection: 'own && in(tags, "pw-ens-preview")', combo: '1' };
  },
  async transferPlan() {
    return [];
  },
  async budgetPlan() {
    return { daily: previewBudget, sentToday: 0, shares: [] };
  },
  async budgetSetDaily(daily: number | null) {
    previewBudget = daily && daily > 0 ? daily : null;
    return { daily: previewBudget, sentToday: 0, shares: [] };
  },
  async methodsDisabled() {
    return [...previewMethodsOff].sort();
  },
  async methodSetEnabled(id: string, on: boolean) {
    if (on) previewMethodsOff.delete(id);
    else previewMethodsOff.add(id);
    return [...previewMethodsOff].sort();
  },
  async sessionState() {
    return state;
  },
  async onSessionState(listener) {
    listeners.add(listener);
    return () => listeners.delete(listener);
  },
  async signIn(typed, password) {
    // The remembered account comes back masked: it means the address remembered.
    const email = remembered && typed.trim() === maskEmail(remembered) ? remembered : typed.trim();
    const before = state;
    set({ state: 'authenticating', email });
    await wait(500);
    if (password !== 'preview') {
      set(before);
      throw { kind: 'invalidCredentials', message: 'Email or password is incorrect. (Preview: the password is "preview".)' };
    }
    remembered = email;
    if (email.includes('bio')) {
      biometricApproved = false;
      set({ state: 'biometricRequired', email, url: 'https://platform.worldquantbrain.com/persona?inquiry=preview' });
    } else {
      set(activate(email));
    }
    return state;
  },
  async openBiometric() {
    // In the preview, "opening the browser" completes the check.
    biometricApproved = true;
  },
  async requestBiometric() {
    if (state.state === 'locked' && state.reason.kind === 'biometricRequired') {
      // In the preview, "opening the browser" completes the check.
      biometricApproved = true;
      set({ state: 'biometricRequired', email: state.email, url: 'https://platform.worldquantbrain.com/persona?inquiry=preview' });
    }
    return state;
  },
  async completeBiometric() {
    await wait(300);
    if (state.state === 'biometricRequired' && biometricApproved) set(activate(state.email));
    return state;
  },
  async cancelBiometric() {
    if (state.state === 'biometricRequired') set({ state: 'signedOut', email: state.email });
  },
  async dataReset(confirm) {
    gate();
    if (confirm.trim() !== 'RESET') throw { kind: 'invalid', message: 'type RESET to confirm' };
    await wait(500);
    const n = PREVIEW_ALPHAS.length;
    PREVIEW_ALPHAS.length = 0;
    return { database: { tables: [['alpha', n], ['datafield', 11], ['dataset', 5]], rows: n + 16, at: Date.now() }, files: 2, bytes: 4_096_000 };
  },
  async accountWipe(confirm) {
    gate();
    if (state.state !== 'active') throw { kind: 'locked', message: 'sign in first' };
    if (confirm.trim() !== state.userId) throw { kind: 'invalid', message: `type the account id (${state.userId}) to confirm` };
    await wait(600);
    const account = state.userId;
    set({ state: 'signedOut', email: null });
    return { account, bytes: 131_500_000 };
  },
  async signOut(forget) {
    const email = state.state === 'active' ? state.email : null;
    if (forget) remembered = null;
    set({ state: 'signedOut', email: forget ? null : email });
    return state;
  },
  async homeSummary(): Promise<HomeSummary> {
    gate();
    await wait(150);
    return {
      alphas: previewSynced ? PREVIEW_ALPHAS.length : 0,
      hypotheses: { total: 9, active: 3 },
      queue: previewQueueCounts(),
      quota: { remaining: 2413, reportedAt: Date.now() - 12 * 60_000, limit: 5000, reserve: 500 },
      catalog: { operators: 117, fields: 38211, lastSync: Date.now() - 3 * 86_400_000 },
      alphasSyncedUntil: previewSynced,
      pnl: { withSeries: previewPnl.size, alphas: previewSynced ? PREVIEW_ALPHAS.length : 0 },
    };
  },
  async fxCheck(args) {
    gate();
    return previewCheck(args.source);
  },
  async syncAlphas() {
    gate();
    await wait(700);
    previewSynced = new Date().toISOString();
    return { listed: PREVIEW_ALPHAS.length, stored: PREVIEW_ALPHAS.length, hashed: PREVIEW_ALPHAS.length, unreadable: 0, windows: 1, pages: 1, from: '2015-01-01T00:00:00Z', until: previewSynced, total: PREVIEW_ALPHAS.length };
  },
  async alphas(filter) {
    gate();
    previewSynced ??= previewAlphasFetchedAt();
    if (!previewSynced) return [];
    let rows = PREVIEW_ALPHAS.filter(
      (a) =>
        (!filter.kind || (a.kind ?? 'REGULAR') === filter.kind) &&
        (!filter.region || a.region === filter.region) &&
        (filter.delay == null || a.delay === filter.delay) &&
        (!filter.universe || a.universe === filter.universe) &&
        (filter.minFitness == null || (a.is?.fitness ?? -Infinity) >= filter.minFitness) &&
        (!filter.submittedFrom || !!a.dateSubmitted && a.dateSubmitted.slice(0, 10) >= filter.submittedFrom) &&
        (!filter.submittedThrough || !!a.dateSubmitted && a.dateSubmitted.slice(0, 10) <= filter.submittedThrough) &&
        (!filter.status || a.status === filter.status) &&
        (filter.minSharpe == null || (a.is?.sharpe ?? -Infinity) >= filter.minSharpe) &&
        (!filter.codeContains || [a.code, a.selection, a.combo].some((c) => (c ?? '').includes(filter.codeContains ?? ''))) &&
        (!filter.tag || a.tags.includes(filter.tag)) &&
        (!filter.color || (a.color ?? 'NONE') === filter.color) &&
        (!filter.nameContains || (a.name ?? '').toLowerCase().includes(filter.nameContains.toLowerCase())) &&
        (!filter.ids || filter.ids.includes(a.alphaId)),
    );
    const key = (a: AlphaRow) => (filter.order === 'fitnessDesc' ? a.is?.fitness : filter.order === 'sharpeDesc' ? a.is?.sharpe : Date.parse(a.dateCreated ?? '')) ?? 0;
    rows = [...rows].sort((a, b) => (filter.order === 'oldest' ? key(a) - key(b) : key(b) - key(a)));
    const from = filter.offset ?? 0;
    return rows.slice(from, from + (filter.limit ?? 500));
  },
  async screenUnsubmitted(filter) {
    const rows = await previewApi.alphas({ ...filter, status: 'UNSUBMITTED', kind: 'REGULAR' });
    return { rows: [], missingPnl: rows.map((alpha) => alpha.alphaId), rejectedHistory: 0 };
  },
  async repairPlan() {
    return { failures: [], inlineExpression: null, settings: null,
      history: { years: 0, observations: 0, problem: 'Daily PnL is unavailable in the preview.' } };
  },
  async alphasMatching(filter) {
    return (await previewApi.alphas({ ...filter, limit: 1_000_000, offset: 0 })).length;
  },
  async submissionCheckedAt() {
    return null;
  },
  async openInBrain(alphaId) {
    window.open(`https://platform.worldquantbrain.com/alpha/${alphaId}`, '_blank', 'noopener');
  },
  async alphaChecks(alphaId) {
    gate();
    const a = PREVIEW_ALPHAS.find((x) => x.alphaId === alphaId);
    if (!a?.is) return [];
    const at = Date.now() - 3_600_000;
    const s = a.is.sharpe ?? 0;
    const row = (name: string, result: string, limit: number | null, value: number | null) => ({ name, result, limit, value, date: null, fetchedAt: at });
    return [
      row('LOW_SHARPE', s >= 1.25 ? 'PASS' : 'FAIL', 1.25, s),
      row('LOW_FITNESS', (a.is.fitness ?? 0) >= 1 ? 'PASS' : 'FAIL', 1, a.is.fitness),
      row('HIGH_TURNOVER', (a.is.turnover ?? 0) <= 0.7 ? 'PASS' : 'FAIL', 0.7, a.is.turnover),
      row('LOW_SUB_UNIVERSE_SHARPE', 'PASS', 0.62 * s, 0.8 * s),
      row('SELF_CORRELATION', 'PENDING', 0.7, null),
    ].sort((x, y) => ['FAIL', 'PENDING', 'PASS'].indexOf(x.result) - ['FAIL', 'PENDING', 'PASS'].indexOf(y.result));
  },
  async alphasEdit(ids, edit) {
    gate();
    await wait(300);
    const colors = ['RED', 'YELLOW', 'GREEN', 'BLUE', 'PURPLE'];
    if (edit.color && !['', 'NONE', ...colors].includes(edit.color.toUpperCase())) throw { kind: 'invalid', message: `colour ${edit.color} is not one of ${colors.join(', ')}` };
    const outcomes = ids.map((id) => {
      const a = PREVIEW_ALPHAS.find((x) => x.alphaId === id);
      if (!a) return { alphaId: id, ok: false, note: 'not in the warehouse; fetch it first' };
      if (edit.name != null) a.name = edit.name.trim() || null;
      if (edit.color != null) a.color = !edit.color.trim() || edit.color.toUpperCase() === 'NONE' ? null : edit.color.toUpperCase();
      const remove = (edit.removeTags ?? []).map((t) => t.trim());
      a.tags = a.tags.filter((t) => !remove.includes(t));
      for (const t of (edit.addTags ?? []).map((x) => x.trim()).filter(Boolean)) if (!a.tags.includes(t)) a.tags.push(t);
      const superNote = edit.description != null && a.kind === 'SUPER' ? "a SuperAlpha's description is set on BRAIN's site" : null;
      if (edit.description != null && a.kind !== 'SUPER') a.description = edit.description.trim() || null;
      return { alphaId: id, ok: true, note: superNote };
    });
    return { changed: outcomes.filter((o) => o.ok).length, failed: outcomes.filter((o) => !o.ok).length, outcomes };
  },
  async alphasCompare(ids) {
    gate();
    if (ids.length < 2 || ids.length > 6) throw { kind: 'invalid', message: `compare two to 6 alphas (${ids.length} given)` };
    const rows = ids.map((id) => {
      const a = PREVIEW_ALPHAS.find((x) => x.alphaId === id);
      if (!a) throw { kind: 'notFound', message: `alpha ${id} not found` };
      return a;
    });
    const yearOf = (d: number) => new Date(d * 86_400_000).getUTCFullYear();
    const alphas = rows.map((alpha) => {
      const s = previewPnl.get(alpha.alphaId);
      const by = new Map<number, number[]>();
      s?.days.forEach((d, i) => by.set(yearOf(d), [...(by.get(yearOf(d)) ?? []), s.values[i]]));
      const years = [...by.entries()].map(([year, v]) => {
        const mean = v.reduce((x, y) => x + y, 0) / v.length;
        const sd = Math.sqrt(v.reduce((x, y) => x + (y - mean) ** 2, 0) / Math.max(1, v.length - 1));
        return { year, sharpe: v.length >= 20 && sd > 0 ? (mean / sd) * Math.sqrt(252) : null, pnl: v.reduce((x, y) => x + y, 0) };
      });
      return { alpha, pnlDays: s?.days.length ?? 0, years };
    });
    const correlation = rows.map((a, i) =>
      rows.map((b, j) => {
        const x = previewPnl.get(a.alphaId);
        const y = previewPnl.get(b.alphaId);
        if (!x || !y) return null;
        return i === j ? 1 : pearson(recent(x), recent(y));
      }),
    );
    return { alphas, correlation, years: [...new Set(alphas.flatMap((a) => a.years.map((y) => y.year)))].sort() };
  },
  async alphaTags() {
    gate();
    const n = new Map<string, number>();
    for (const a of PREVIEW_ALPHAS) for (const t of a.tags) n.set(t, (n.get(t) ?? 0) + 1);
    return [...n.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([tag, alphas]) => ({ tag, alphas }));
  },
  async alphasExport(filter) {
    const rows = await previewApi.alphas({ ...filter, limit: 50_000 });
    return { what: 'alphas', path: `~/Pitwall/exports/pitwall-alphas-list-${new Date().toISOString().slice(0, 10)}.csv`, rows: rows.length };
  },
  async alphaIntegrity(alphaId) {
    gate();
    const a = PREVIEW_ALPHAS.find((x) => x.alphaId === alphaId);
    if (!a?.is?.sharpe || !a.familyHash) return null;
    const members = PREVIEW_ALPHAS.filter((x) => x.familyHash === a.familyHash);
    const family = members.map((x) => x.is?.sharpe ?? 0);
    const N = members.length;
    const base = {
      alphaId,
      familyHash: a.familyHash,
      familySize: N,
      rank: 1 + family.filter((x) => x > (a.is?.sharpe ?? 0)).length,
      sharpe: a.is.sharpe,
      familyBest: Math.max(...family),
    };
    const own = previewPnl.get(alphaId);
    if (!own) {
      // Same formula as pw-quant before PnL is synced: normal returns over 1,260 days.
      const m = { n: 1260, sr: a.is.sharpe / Math.sqrt(252), skew: 0, kurtosis: 3 };
      const d = deflate(m, family.map((x) => x / Math.sqrt(252)), N);
      return {
        ...base,
        method: 'annualisedSharpe' as const,
        familyWithPnl: members.filter((x) => previewPnl.has(x.alphaId)).length,
        luckBenchmark: d.bench * Math.sqrt(252),
        deflated: d.dsr,
        psrZero: d.psrZero,
        observations: m.n,
        effectiveTrials: N,
        skew: 0,
        kurtosis: 3,
        assumptions: [
          'Daily returns are treated as normal over 1260 trading days, because this alpha\'s daily PnL is not synced yet. Sync its PnL for the exact value.',
          `All ${N} alphas in the family count as independent tries (strict).`,
          'Preview data. In the desktop app these figures come from your synced alphas.',
        ],
      };
    }
    const m = moments(own.values);
    const synced = members.flatMap((x) => {
      const s = previewPnl.get(x.alphaId);
      return s ? [s] : [];
    });
    const familyDaily = members.map((x) => {
      const s = previewPnl.get(x.alphaId);
      return s ? moments(s.values).sr : (x.is?.sharpe ?? 0) / Math.sqrt(252);
    });
    // Participation ratio of the correlation matrix: k² / Σρ², plus members without PnL as independent tries.
    const tails = synced.map(recent);
    let sumSq = 0;
    for (let i = 0; i < tails.length; i++) {
      for (let j = 0; j < tails.length; j++) sumSq += i === j ? 1 : (pearson(tails[i], tails[j]) ?? 0) ** 2;
    }
    const effective = Math.max(1, (tails.length ? tails.length ** 2 / sumSq : 0) + (N - synced.length));
    const d = deflate(m, familyDaily, effective);
    return {
      ...base,
      method: 'dailyPnl' as const,
      familyWithPnl: synced.length,
      luckBenchmark: d.bench * Math.sqrt(252),
      deflated: d.dsr,
      psrZero: d.psrZero,
      observations: m.n,
      effectiveTrials: effective,
      skew: m.skew,
      kurtosis: m.kurtosis,
      assumptions: [
        `Uses this alpha's ${m.n} days of daily PnL: skewness ${m.skew.toFixed(2)}, kurtosis ${m.kurtosis.toFixed(2)} (a normal distribution has 0 and 3).`,
        `Effective number of independent tries: ${effective.toFixed(1)} out of ${N} family members, from the correlations of daily PnL over the last ${CORRELATION_DAYS} shared days.`,
        'Preview data. In the desktop app these figures come from your synced alphas.',
      ],
    };
  },
  async syncPnl(limit, alphaIds, sets) {
    gate();
    if (!previewSynced) return { requested: 0, stored: 0, notReady: 0, unavailable: 0, failed: 0, rateLimited: false, requests: 0, withPnl: 0, alphas: 0, setsStored: {}, budgetReached: false, left: 0 };
    await wait(900);
    const targets = alphaIds.length
      ? PREVIEW_ALPHAS.filter((a) => alphaIds.includes(a.alphaId))
      : [...PREVIEW_ALPHAS].reverse().filter((a) => !previewPnl.has(a.alphaId)).slice(0, limit ?? Infinity);
    for (const a of targets) previewPnl.set(a.alphaId, syntheticPnl(a));
    const setsStored: Record<string, number> = {};
    for (const set of sets ?? []) {
      if (set !== 'yearly-stats' && set !== 'turnover') continue;
      setsStored[set] = targets.length;
      if (set === 'yearly-stats') for (const a of targets) previewYearly.add(a.alphaId);
    }
    const extra = Object.values(setsStored).reduce((n, x) => n + x, 0);
    return { requested: targets.length + extra, stored: targets.length, notReady: 0, unavailable: 0, failed: 0, rateLimited: false, requests: targets.length + extra, withPnl: previewPnl.size, alphas: PREVIEW_ALPHAS.length, setsStored, budgetReached: false, left: 0 };
  },
  async alphaRecordset(alphaId, name) {
    gate();
    await wait(120);
    const series = previewPnl.get(alphaId);
    if (name !== 'yearly-stats' || !previewYearly.has(alphaId) || !series) return null;
    const years = new Map<number, number[]>();
    series.days.forEach((d, i) => {
      const y = new Date(d * 86_400_000).getUTCFullYear();
      years.set(y, [...(years.get(y) ?? []), series.values[i]]);
    });
    const rows = [...years.entries()].map(([year, v]) => {
      const mean = v.reduce((a, b) => a + b, 0) / v.length;
      const sd = Math.sqrt(v.reduce((a, b) => a + (b - mean) ** 2, 0) / Math.max(1, v.length - 1));
      const sharpe = sd > 0 ? (mean / sd) * Math.sqrt(252) : 0;
      return [year, v.reduce((a, b) => a + b, 0), 20_000_000, 1500, 1480, 0.12, sharpe, 0.06, 0.03, 0.0005, sharpe * 0.8, 'IS'];
    });
    const col = (name: string, title: string, type: string) => ({ name, title, type });
    return {
      table: {
        name: 'yearly-stats',
        title: 'Yearly Stats',
        columns: [col('year', 'Year', 'year'), col('pnl', 'PnL', 'amount'), col('bookSize', 'Book Size', 'amount'), col('longCount', 'Long Count', 'integer'), col('shortCount', 'Short Count', 'integer'), col('turnover', 'Turnover', 'percent'), col('sharpe', 'Sharpe', 'decimal'), col('returns', 'Returns', 'percent'), col('drawdown', 'Drawdown', 'percent'), col('margin', 'Margin', 'permyriad'), col('fitness', 'Fitness', 'decimal'), col('stage', 'Stage', 'string')],
        rows,
      },
      fetchedAt: Date.now(),
    };
  },
  async alphaPnl(alphaId) {
    gate();
    await wait(120);
    return previewPnl.get(alphaId) ?? null;
  },
  async alphaCorrelations(alphaId, scope, top) {
    gate();
    const own = previewPnl.get(alphaId);
    const a = PREVIEW_ALPHAS.find((x) => x.alphaId === alphaId);
    if (!own || !a) return null;
    const mine = recent(own);
    const rows: Correlated[] = [];
    for (const b of PREVIEW_ALPHAS) {
      const s = previewPnl.get(b.alphaId);
      if (!s || b.alphaId === alphaId) continue;
      if (scope === 'sameRegion' && b.region !== a.region) continue;
      if (scope === 'submitted' && b.status !== 'ACTIVE') continue;
      const rho = pearson(mine, recent(s));
      if (rho != null) rows.push({ alphaId: b.alphaId, rho, observations: mine.length, sharpe: b.is?.sharpe ?? null, status: b.status });
    }
    return rows.sort((x, y) => Math.abs(y.rho) - Math.abs(x.rho)).slice(0, Math.max(1, Math.min(top, 100)));
  },
  async catalogSearch(query, _scope, limit, kind) {
    gate();
    const terms = query.toLowerCase().split(/\W+/).filter(Boolean);
    return FIELDS.filter((f) => (!kind || f.kind === kind) && terms.every((t) => `${f.id} ${f.description}`.toLowerCase().includes(t))).slice(0, limit);
  },
  async catalogOperators(scope) {
    gate();
    return PREVIEW_OPERATORS.filter((o) => !scope || o.scopes.includes(scope.toUpperCase()));
  },
  async operatorReference() {
    gate();
    return previewOperatorReference();
  },
  async operatorForgetLearned() {
    gate();
    previewLearned.splice(0);
  },
  async operatorAccess(name, choice) {
    gate();
    if (choice === null) previewAccess.delete(name);
    else previewAccess.set(name, choice);
    return previewOperatorReference();
  },
  async alphaExplain(alphaId): Promise<Explanation> {
    gate();
    const base = previewBase(alphaId);
    if (!base || !base.expression) throw { kind: 'invalid', message: base ? 'only a regular alpha can be explained; a SuperAlpha has the out-of-sample re-run' : `${alphaId} is not in your alphas; fetch it first` };
    await wait(600);
    const s = base.sharpe ?? 0;
    const checks = (await previewApi.alphaChecks(alphaId)).filter((c) => c.result === 'FAIL' || c.result === 'WARNING');
    const words: Record<string, [string, string]> = {
      LOW_SHARPE: ['In-sample Sharpe below the floor', 'The signal is weak or noisy: rank or zscore it cross-sectionally, smooth it over a window (ts_mean, ts_decay_exp_window), neutralize by the group its data compares within (industry, subindustry), or pair it with a complementary field from the same dataset. If every year is negative, test the negated signal.'],
      LOW_FITNESS: ['Fitness below the floor', 'Fitness grows with Sharpe and returns and falls with turnover: lower the turnover (more decay, longer windows) or lift returns (less truncation, trade only when the signal is strong with trade_when).'],
      HIGH_TURNOVER: ['Turnover above the ceiling', 'The positions change too often: add decay, lengthen the windows, smooth with ts_mean or ts_decay_exp_window, or hold positions until the signal moves with hump or trade_when.'],
    };
    const findings: ExplainFinding[] = checks.map((c) => {
      const [what, remedy] = words[c.name] ?? ['A BRAIN check', "See the check's description on BRAIN's site."];
      return { topic: c.name, level: c.result === 'FAIL' ? 'fail' : 'warn', text: `${what}: ${c.value == null ? 'as BRAIN reported it' : `${c.value.toFixed(3)} against the limit ${(c.limit ?? 0).toFixed(3)}`}`, remedy };
    });
    if (!findings.some((f) => f.level === 'fail')) findings.push({ topic: 'statistics', level: 'ok', text: `Every check BRAIN reported passes: Sharpe ${s.toFixed(2)}`, remedy: '' });
    findings.push({ topic: 'integrity', level: s < 1.4 ? 'warn' : 'ok', text: `Deflated Sharpe ${(Math.min(0.99, s / 2)).toFixed(3)} over 3.0 effective tries in a family of 30`, remedy: s < 1.4 ? 'Luck alone could explain a result this good after this many tries: file it under a hypothesis and stop varying the same idea.' : '' });
    const crew = (await previewApi.aiOverview()).crew;
    if (crew.toLowerCase().startsWith('rules')) {
      return { alphaId, expression: base.expression, settings: base.settings, findings, diagnosis: null, rewrites: [], dropped: 0, crew, error: 'no AI provider is connected (Settings → AI & crew); the rules\' reading stands' };
    }
    const smooth = `rank(ts_mean(${base.expression.replace(/^-?rank\((.*)\)$/, '$1')}, 10))`;
    const rewrites: ExplainRewrite[] = [];
    for (const [expression, settings, change, why] of [
      [smooth, base.settings, 'smoothed over 10 days before ranking', `addresses turnover and the Sharpe of ${s.toFixed(2)}`],
      [base.expression, { ...base.settings, decay: 8, neutralization: 'SUBINDUSTRY' }, 'decay 8, neutralized by subindustry', 'compares each stock with closer peers and trades less'],
    ] as [string, SimSettings, string, string][]) {
      const preflight = await race.simPreflight({ expression, settings });
      if (preflight.simulatable && !preflight.duplicate) rewrites.push({ expression, settings, change, why, preflight });
    }
    return {
      alphaId,
      expression: base.expression,
      settings: base.settings,
      findings,
      diagnosis: `A Sharpe of ${s.toFixed(2)} from a single ${base.expression.includes('ts_delta') ? 'change' : 'average'} of one field: the signal is real but thin, and ${checks.length ? `${checks.length} check(s) fail` : 'it passes the checks'}. The likely cause is noise in a raw price or volume series traded daily; smoothing it and comparing within closer peers should keep the idea and lift the Sharpe.`,
      rewrites,
      dropped: 0,
      crew: `Analyst · ${crew}`,
      error: null,
    };
  },
  ...previewResearch(gate),
  ...previewOsmosis(gate),
  ...previewData(gate),
  ...race,
  ...superLab,
  ...strategy,
  ...care,
  ...onboarding,
  ...ask,
  ...ledger.api,
  ...robust.api,
  ...previewAdvisor(gate),
  async researchModels() { return []; },
  async publicResearch() { throw { kind: 'ai', message: 'Public research needs a configured provider in the desktop app.' }; },
  async readPublicPage() { throw { kind: 'web', message: 'Public page retrieval is available in the desktop app.' }; },
  async communityDrafts(edit) {
    gate();
    const key = 'pw.preview.communityDrafts';
    const drafts = JSON.parse(localStorage.getItem(key) ?? '[]') as Awaited<ReturnType<Api['communityDrafts']>>;
    if (!edit) return drafts;
    if (edit.type === 'markPublished') {
      const next = drafts.map((draft) => draft.id === edit.id ? { ...draft, publishedAt: draft.publishedAt ?? Date.now() } : draft);
      localStorage.setItem(key, JSON.stringify(next));
      return next;
    }
    const next = drafts.filter((draft) => draft.id !== edit.id);
    if (edit.type === 'save') next.unshift({ id: edit.id ?? crypto.randomUUID(), kind: edit.kind, title: edit.title, body: edit.body, updatedAt: Date.now() });
    localStorage.setItem(key, JSON.stringify(next));
    return next;
  },
  async openCommunity() { window.open('https://support.worldquantbrain.com/hc/en-us/community/topics', '_blank', 'noopener,noreferrer'); },
  ...previewAgentRuns(gate),
  ...previewIntel(gate, () => PREVIEW_ALPHAS.filter((a) => a.code).map((a) => ({ code: a.code ?? '', status: a.status ?? null, region: a.region ?? 'USA', delay: a.delay ?? 1 }))),
  ...previewTemplates(gate, race),
  ...previewSpc(gate),
  async spcRunHistory() { gate(); return []; },
  ...previewDecorrelate(gate, () => PREVIEW_ALPHAS, race),
  ...previewTools(gate, () => PREVIEW_ALPHAS, previewTrials),
  ...previewWriteup(gate, () => PREVIEW_ALPHAS),
  ...previewLicense(),
};
