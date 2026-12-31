// Browser preview of Race Control: Workbench simulations that finish after a few seconds with
// made-up statistics, the queue, and the submit review. The desktop app sends real simulations
// through the crash-safe queue and asks BRAIN for every review step.

import { pyBatchLocal, pyCheckLocal, pyGenerateLocal, pyHarnessLocal, pyKitLocal, pyTranslateLocal, statedLookback } from './previewPython';
import type { Api, ChecklistItem, SettingsPlan, Concurrency, Duplicate, FxReport, HypothesisBudget, JobView, ManualRequest, ManualTrial, Notice, PartCheck, Preflight, QueueCounts, QueueOverview, Review, ReviewRecord, SimSettings, SimSource, Waiver } from './types';

type RaceApi = Pick<
  Api,
  'settingsAllocate' | 'pyCheck' | 'pyHarness' | 'pySetup' | 'pyTranslate' | 'pyGenerate' | 'pyBatch' | 'pyKit' | 'simPreflight' | 'simQueue' | 'queueOverview' | 'queueCancel' | 'queueCancelMany' | 'queuePauseProcess' | 'queueStopProcess' | 'queueCancelProcessWaiting' | 'queueDismissProcess' | 'queueStopRunning' | 'queueReleaseSends' | 'queueRetry' | 'queueSetConcurrency' | 'concurrencyGet' | 'concurrencySet' | 'queueTrials' | 'queueProcessResults' | 'queueNoPotentialCount' | 'queueDismissNoPotential' | 'queueRestoreDismissed' | 'submissionReview' | 'submissionFetch' | 'submissionSubmit' | 'submissionWaive' | 'onNotice' | 'notificationsGet' | 'notificationsSet'
>;

/** The research items of the checklist, worked out by the preview's robustness and ledger. */
export type ResearchItems = (alphaId: string) => { before: ChecklistItem[]; middle: ChecklistItem[]; tail: ChecklistItem[] };

const WAIVABLE = ['hypothesis', 'holdout', 'deflated', 'plateau', 'ablation', 'selfCorrelation', 'prodCorrelation', 'merged', 'description', 'bestVersion'];
const waivers: Waiver[] = [];

const stoppedProcesses = new Set<string>();
const dismissedProcesses = new Set<string>();
const trials: (ManualTrial & { jobId?: string; hypothesisId?: string | null })[] = [];
/** Results cleared from the Queue's view (ids). */
const dismissed = new Set<string>();
/** A finished result with no potential: terminal, under the bars, and not a live alpha. */
const noPotential = (t: ManualTrial) =>
  !['planned', 'queued', 'running'].includes(t.state) &&
  t.status !== 'ACTIVE' &&
  !(t.sharpe != null && t.sharpe >= 1.25 && t.fitness != null && t.fitness >= 1 && t.turnover != null && t.turnover >= 0.01 && t.turnover <= 0.7 && t.returns != null && t.drawdown != null && Math.abs(t.drawdown) < t.returns);
/** After running simulations were stopped, new ones wait until then (ms). */
let sendHoldUntil = 0;

/** Every Workbench trial, newest first, for the preview ledger. */
export const previewTrials = () => trials;
const jobs: (JobView & { kind: 'REGULAR' | 'SUPER'; region: string })[] = [];
const reviews = new Map<string, ReviewRecord>();
const listeners = new Set<(n: Notice) => void>();
let osNotifications = true;
let seq = 0;
let quotaRemaining = 2413;
let concurrencyLimit = 4;
let concurrencyRest = { superLimit: 3, agnosticLimit: 2, lanes: 1, agentsTune: false, batchSize: 10, noticeSharpe: 1.58 };

const concurrencyNow = (): Concurrency => {
  const running = jobs.filter((j) => j.state === 'sent' || j.state === 'sending');
  return {
    accountLimit: 8,
    limit: concurrencyLimit,
    effective: concurrencyLimit,
    superLimit: Math.min(concurrencyRest.superLimit, concurrencyLimit),
    globalSuperLimit: 1,
    regionalSuperWithGlobalLimit: 1,
    agnosticLimit: Math.min(concurrencyRest.agnosticLimit, concurrencyLimit),
    inFlight: running.length,
    superInFlight: running.filter((j) => j.kind === 'SUPER').length,
    globalSuperInFlight: running.filter((j) => j.kind === 'SUPER' && j.region === 'GLB').length,
    agnosticInFlight: running.filter((j) => j.kind === 'REGULAR' && j.region === 'ALL').length,
    lanes: concurrencyRest.lanes,
    agentsTune: concurrencyRest.agentsTune,
    observedUntil: null,
    batchSize: concurrencyRest.batchSize,
    noticeSharpe: concurrencyRest.noticeSharpe,
  };
};

const id = (p: string) => `${p}${Date.now().toString(36)}${(seq++).toString(36)}`.toUpperCase();

function hash(s: string): number {
  let h = 2166136261;
  for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
  return h;
}

/** A request written in Python (asked for as PYTHON). */
const isPython = (req: ManualRequest) => (req.kind ?? 'REGULAR') === 'REGULAR' && String(req.settings.language).toUpperCase() === 'PYTHON' && /@alpha|^\s*def\s|brain\.alphas/m.test(req.expression);
const hash32 = (s: string) => {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619) >>> 0;
  return h.toString(16);
};

/** The preview's stand-in for writing keywords out: a few common operators' defaults. */
const PREVIEW_KEYWORDS: Record<string, string[]> = { rank: ['rate=2'], ts_decay_linear: ['dense=false'], ts_rank: ['constant=0'], winsorize: ['std=4'], ts_regression: ['lag=0', 'rettype=0'] };
export function withKeywordsLocal(text: string): string {
  const inserts: [number, string][] = [];
  for (const m of text.matchAll(/\b([a-z_]+)\(/g)) {
    const kws = PREVIEW_KEYWORDS[m[1]];
    if (!kws) continue;
    let depth = 0;
    let end = -1;
    for (let i = (m.index ?? 0) + m[0].length - 1; i < text.length; i++) {
      if (text[i] === '(') depth++;
      else if (text[i] === ')' && --depth === 0) {
        end = i;
        break;
      }
    }
    if (end < 0) continue;
    const inner = text.slice((m.index ?? 0) + m[0].length, end);
    const missing = kws.filter((k) => !new RegExp(`\\b${k.split('=')[0]}\\s*=`).test(inner));
    if (missing.length) inserts.push([end, `, ${missing.join(', ')}`]);
  }
  let out = text;
  for (const [at, t] of inserts.sort((a, b) => b[0] - a[0])) out = out.slice(0, at) + t + out.slice(at);
  return out;
}

/** Whitespace-insensitive stand-in for the canonical hash. */
const canonical = (expression: string) => withKeywordsLocal(expression).replace(/\s+/g, '');
const settingsKey = (s: SimSettings) => `${s.region}|${s.delay}|${s.universe}|${s.neutralization}|${s.decay}|${s.truncation}`;

function emit(n: Omit<Notice, 'os'>) {
  for (const l of listeners) l({ ...n, os: osNotifications });
}

/** Simulations finish about three seconds after they are queued. */
function tick() {
  const now = Date.now();
  for (const t of trials) {
    if (t.state === 'queued' && !t.processPaused && now - t.createdAt > 600) t.state = 'running';
    if (t.state === 'running' && now - t.createdAt > 3000) {
      const h = hash(canonical(t.expression) + settingsKey(t.settings));
      t.state = 'done';
      t.alphaId = `PRVSIM${(h % 100000).toString().padStart(5, '0')}`;
      t.sharpe = 0.6 + (h % 230) / 100;
      t.turnover = 0.05 + ((h >> 8) % 45) / 100;
      t.returns = 0.03 + ((h >> 16) % 14) / 100;
      t.fitness = t.sharpe * Math.sqrt(t.returns / Math.max(t.turnover, 0.125));
      t.drawdown = 0.02 + ((h >> 24) % 9) / 100;
      t.margin = 0.0004 + (h % 7) / 10000;
      t.status = 'UNSUBMITTED';
      t.updatedAt = now;
      quotaRemaining = Math.max(0, quotaRemaining - 1);
    }
  }
  for (const j of jobs) {
    const mine = trials.filter((t) => t.state !== 'cancelled' && j.id === (t as ManualTrial & { jobId?: string }).jobId);
    if (j.state === 'cancelled') continue;
    if (mine.length && mine.every((t) => t.state === 'done')) {
      if (j.state !== 'done') {
        // One notice per finished batch, only when an alpha in it beats the threshold either way.
        const best = mine.filter((trial) => trial.sharpe != null && trial.fitness != null &&
          Math.abs(trial.sharpe) < 5 && !(Math.abs(trial.sharpe) >= 3 && trial.drawdown != null && Math.abs(trial.drawdown) < 0.01))
          .sort((a, b) => Math.abs(b.sharpe!) - Math.abs(a.sharpe!))[0];
        if (best?.sharpe != null && best.fitness != null && Math.abs(best.sharpe) >= concurrencyRest.noticeSharpe) {
          emit({ kind: 'batch', title: `Potential alpha · Sharpe ${best.sharpe.toFixed(2)} · Fitness ${best.fitness.toFixed(2)}`, body: `${best.alphaId} · Open Alphas to review it.` });
        }
      }
      j.state = 'done';
    } else if (mine.some((t) => t.state === 'running')) j.state = 'sent';
  }
}

/** What the preview queue holds right now: zero when nothing waits or runs. */
export function previewQueueCounts(): QueueCounts {
  tick();
  const count = (st: string) => jobs.filter((j) => j.state === st).length;
  return {
    queued: count('queued'),
    sending: 0,
    sent: count('sent'),
    orphaned: 0,
    done: count('done'),
    failed: count('failed'),
    cancelled: count('cancelled'),
    simsQueued: trials.filter((t) => t.state === 'queued' && !t.processPaused).length,
    simsHeld: trials.filter((t) => t.state === 'queued' && t.processPaused).length,
    simsRunning: trials.filter((t) => t.state === 'running').length,
  };
}

/** What a request is, as one text: a SuperAlpha's two parts, or the regular expression. */
export function requestText(req: ManualRequest): string {
  return req.kind === 'SUPER' ? `selection: ${(req.selection ?? '').trim()}\ncombo: ${(req.combo ?? '').trim()}` : req.expression;
}

function duplicateOf(req: ManualRequest): Duplicate | null {
  const text = requestText(req);
  const t = trials.find((x) => x.state !== 'cancelled' && x.state !== 'failed' && canonical(x.expression) === canonical(text) && settingsKey(x.settings) === settingsKey(req.settings));
  return t ? { kind: 'trial', trialId: t.id, state: t.state, alphaId: t.alphaId } : null;
}

function review(alphaId: string, research: ResearchItems): Review {
  const r = reviews.get(alphaId) ?? { alphaId, checks: null, checksAt: null, selfCorrelation: null, selfAt: null, prodCorrelation: null, prodAt: null, merged: null, mergedAt: null, submittedAt: null, submitResult: null };
  const trial = trials.find((t) => t.alphaId === alphaId);
  const checks = r.checks;
  const failing = checks?.filter((c) => c.result === 'FAIL').map((c) => c.name) ?? [];
  const corr = (v: { max: number | null } | null, what: string, required: boolean) =>
    v ? (v.max !== null && v.max >= 0.7 ? { state: 'fail' as const, detail: `highest ${what} ${v.max.toFixed(2)} (limit 0.7)` } : { state: 'pass' as const, detail: `highest ${what} ${(v.max ?? 0).toFixed(2)}` }) : required ? { state: 'pending' as const, detail: 'not fetched yet' } : { state: 'skip' as const, detail: 'optional' };
  const fetched = (key: string, step: ChecklistItem['step'], label: string, required: boolean, fetchedAt: number | null, rest: Pick<ChecklistItem, 'state' | 'detail'>): ChecklistItem => ({ key, step, label, required, fetchedAt, waivable: WAIVABLE.includes(key), waiver: null, ...rest });
  const res = research(alphaId);
  const checklist: ChecklistItem[] = [
    ...res.before,
    fetched('checks', 'checks', "BRAIN's submission checks", true, r.checksAt, checks ? (failing.length ? { state: 'fail', detail: `failing: ${failing.join(', ')}` } : { state: 'pass', detail: `${checks.length} checks passed` }) : { state: 'pending', detail: 'not fetched yet' }),
    ...res.middle,
    fetched('selfCorrelation', 'selfCorrelation', 'Self-correlation', true, r.selfAt, corr(r.selfCorrelation, 'self-correlation', true)),
    fetched('prodCorrelation', 'prodCorrelation', 'Production correlation', true, r.prodAt, corr(r.prodCorrelation, 'production correlation', true)),
    fetched('merged', 'merged', 'Merged performance reviewed', true, r.mergedAt, r.merged ? { state: 'pass', detail: 'fetched; compare before and after' } : { state: 'pending', detail: 'not fetched yet' }),
    ...res.tail,
  ];
  for (const c of checklist) if (c.waivable) c.waiver = [...waivers].reverse().find((w) => w.alphaId === alphaId && w.item === c.key) ?? null;
  const blockers = checklist.filter((c) => c.required && (c.state === 'fail' || c.state === 'pending') && !c.waiver).map((c) => `${c.label}: ${c.detail}`);
  const status = trial?.status ?? null;
  return { alphaId, record: r, checklist, ready: blockers.length === 0 && !r.submittedAt && status !== 'ACTIVE', blockers, status };
}

export function previewRace(gate: () => void, check: (source: string) => FxReport, hypothesis: (id: string) => HypothesisBudget, research: ResearchItems): RaceApi {
  return {
    async settingsAllocate(base: SimSettings, expressions: string[], plan: SettingsPlan): Promise<SimSettings[]> {
      gate();
      if (plan.mode === 'same') return expressions.map(() => ({ ...base }));
      if (plan.mode === 'advised') {
        // The preview's Setup Sheet: industry for price data, subindustry for the rest, more decay for fast data.
        return expressions.map((e) => (/\b(close|open|vwap|volume|returns)\b/.test(e) ? { ...base, neutralization: 'INDUSTRY', decay: 4 } : { ...base, neutralization: 'SUBINDUSTRY', decay: 0 }));
      }
      const pick = <T,>(v: T[], d: T) => (v.length ? v : [d]);
      const combos: SimSettings[] = [];
      for (const universe of pick(plan.universes, base.universe))
        for (const neutralization of pick(plan.neutralizations, String(base.neutralization)))
          for (const decay of pick(plan.decays, Number(base.decay)))
            for (const truncation of pick(plan.truncations, Number(base.truncation))) combos.push({ ...base, universe, neutralization, decay, truncation });
      return expressions.map((_, i) => combos[i % combos.length]);
    },
    async pyCheck(source) {
      gate();
      return pyCheckLocal(source);
    },
    async pySetup() {
      gate();
      await new Promise((r) => setTimeout(r, 800));
      return { python: '~/.local/share/pitwall/python/bin/python', pythonVersion: '3.13.1', numpy: '2.3.4' };
    },
    async pyHarness(source, options) {
      gate();
      return pyHarnessLocal(source, options);
    },
    async pyTranslate(expression) {
      gate();
      return pyTranslateLocal(expression);
    },
    async pyGenerate(fields, _settings, count, seed, ai) {
      gate();
      return pyGenerateLocal(fields, count, seed, ai);
    },
    async pyBatch(req) {
      gate();
      return pyBatchLocal(req);
    },
    async pyKit() {
      return pyKitLocal();
    },
    async simPreflight(req): Promise<Preflight> {
      gate();
      const kind = req.kind ?? 'REGULAR';
      if (isPython(req)) {
        const r = pyCheckLocal(req.expression);
        const errs = r.diagnostics.filter((d) => d.severity === 'error');
        const first = errs[0];
        const simulatable = !errs.length && !!req.expression.trim();
        const hash = `py-${canonical(req.expression).length.toString(16)}-${hash32(canonical(req.expression))}`;
        const lookback = (req.settings as { lookback?: number }).lookback ?? statedLookback(req.expression);
        const settingsProblems = [
          ...(req.settings.region === 'GLB' ? ['BRAIN does not run Python alphas in GLB'] : []),
          ...(lookback ? [] : ['set the lookback: the days of history the Python alpha reads']),
        ];
        const duplicate = simulatable ? duplicateOf(req) : null;
        return { kind, parts: [{ part: 'python', simulatable, errors: errs.length, warnings: r.diagnostics.length - errs.length, firstError: first ? `python: ${first.code}: line ${first.line}: ${first.message}` : null }], simulatable, errors: errs.length, warnings: r.diagnostics.length - errs.length, canonicalHash: hash, familyHash: hash, requestHash: `${hash}:${settingsKey(req.settings)}`, structure: null, settingsProblems, duplicate, familyTrials: 0, cost: simulatable && !settingsProblems.length && !duplicate ? 1 : 0, hypothesis: req.hypothesisId ? hypothesis(req.hypothesisId) : null };
      }
      const sources: [PartCheck['part'], string][] = kind === 'SUPER' ? [['selection', req.selection ?? ''], ['combo', req.combo ?? '']] : [['regular', req.expression]];
      const parts: PartCheck[] = sources.map(([part, src]) => {
        const r = check(src);
        const first = r.diagnostics.find((d) => d.severity === 'error');
        return {
          part,
          simulatable: !!src.trim() && r.simulatable,
          errors: r.diagnostics.filter((d) => d.severity === 'error').length,
          warnings: r.diagnostics.filter((d) => d.severity === 'warning').length,
          firstError: !src.trim() ? `the ${part} expression is empty` : first ? `${part}: ${first.code}: ${first.message}` : null,
        };
      });
      const report = check(requestText(req));
      const simulatable = parts.every((p) => p.simulatable);
      const errors = parts.reduce((n, p) => n + p.errors, 0);
      const settingsProblems = req.settings.region && req.settings.universe ? [] : ['choose a region and universe'];
      if (kind === 'SUPER' && req.settings.selectionLimit == null) settingsProblems.push('a SuperAlpha needs a selection limit');
      const h = req.hypothesisId ? hypothesis(req.hypothesisId) : null;
      if (h?.refused) settingsProblems.push(h.refused);
      const duplicate = simulatable ? duplicateOf(req) : null;
      return {
        kind,
        parts,
        simulatable,
        errors,
        warnings: parts.reduce((n, p) => n + p.warnings, 0),
        canonicalHash: report.canonical?.hash ?? null,
        familyHash: report.canonical?.familyHash ?? null,
        requestHash: report.canonical ? `${report.canonical.hash}:${settingsKey(req.settings)}` : null,
        structure: report.analysis?.structure ?? null,
        settingsProblems,
        duplicate,
        familyTrials: trials.filter((t) => report.canonical && check(t.expression).canonical?.familyHash === report.canonical.familyHash).length,
        cost: simulatable && !settingsProblems.length && !duplicate ? 1 : 0,
        hypothesis: h,
        sentAs: (kind === 'SUPER' ? [req.selection ?? '', req.combo ?? ''] : [req.expression]).filter((t) => t.trim() && withKeywordsLocal(t) !== t).map(withKeywordsLocal),
        ...(kind === 'SUPER' ? {} : meaningOf(req.expression)),
      };
    },
    async simQueue(requests, allowRepeat) {
      gate();
      if (!requests.length || requests.length > 10_000) throw { kind: 'invalid', message: 'queue between 1 and 10,000 simulations at a time' };
      for (const r of requests) {
        const why = r.hypothesisId ? hypothesis(r.hypothesisId).refused : null;
        if (why) throw { kind: 'refused', message: why };
      }
      // In batches of the size you chose, one job each (settings shared within a batch).
      const batches = new Map<string, { id: string; n: number; settings: SimSettings }>();
      const jobFor = (req: ManualRequest) => {
        const key = req.kind === 'SUPER' || isPython(req) ? `S${seq}` : settingsKey(req.settings);
        let b = batches.get(key);
        if (!b || b.n >= concurrencyRest.batchSize) {
          b = { id: id('JOB'), n: 0, settings: req.settings };
          batches.set(key, b);
          jobs.unshift({ id: b.id, state: 'queued', simulations: 0, manual: true, priority: 100, attempts: 0, notBefore: 0, lastError: null, createdAt: Date.now(), batch: `${req.settings.instrumentType} · ${req.settings.region} · ${req.settings.delay} · FASTEXPR`, kind: req.kind ?? 'REGULAR', region: req.settings.region });
        }
        b.n += 1;
        const job = jobs.find((j) => j.id === b.id);
        if (job) job.simulations = b.n;
        return b.id;
      };
      const experimentId = id('EXP');
      const out = requests.map((req) => {
        const text = isPython(req) ? requestText(req) : withKeywordsLocal(requestText(req));
        if (isPython(req) && req.settings.region === 'GLB') return { expression: text, trialId: null, jobId: null, reused: null, error: 'BRAIN does not run Python alphas in GLB' };
        const ok = isPython(req)
          ? !pyCheckLocal(req.expression).diagnostics.some((d) => d.severity === 'error')
          : req.kind === 'SUPER' ? [req.selection, req.combo].every((p) => !!p?.trim() && check(p).simulatable) : check(req.expression).simulatable;
        if (!ok) return { expression: text, trialId: null, jobId: null, reused: null, error: 'the expression does not compile; see the pre-flight' };
        const dup = duplicateOf(req);
        if (dup && !allowRepeat) return { expression: text, trialId: null, jobId: null, reused: dup, error: null };
        const jobId = jobFor(req);
        const now = Date.now();
        const label = req.label ?? null;
        const source: SimSource = req.kind === 'SUPER' ? 'superalpha' : label?.startsWith('invent ·') ? 'invent' : label?.startsWith('template ·') ? 'templates' : label?.startsWith('robustness') ? 'checks' : 'workbench';
        const t: ManualTrial & { jobId: string; hypothesisId: string | null } = { id: id('TR'), jobId, hypothesisId: req.hypothesisId ?? null, kind: req.kind ?? 'REGULAR', expression: text, canonicalHash: canonical(text), settings: req.settings, state: 'queued', alphaId: null, error: null, label, createdAt: now, updatedAt: now, sharpe: null, fitness: null, turnover: null, returns: null, drawdown: null, margin: null, status: null, source, campaign: null, hypothesis: null, experimentId };
        trials.unshift(t);
        return { expression: text, trialId: t.id, jobId, reused: null, error: null };
      });
      return out;
    },
    async queueOverview(compact): Promise<QueueOverview> {
      gate();
      const counts = previewQueueCounts();
      const running = counts.simsQueued + counts.simsRunning > 0;
      const active = trials.filter((t) => t.state === 'queued' || t.state === 'running' || t.state === 'planned');
      const processes = new Map<string, QueueOverview['processes'][number]>();
      for (const trial of trials) {
        const id = trial.experimentId ?? trial.source ?? 'workbench';
        if (dismissedProcesses.has(id)) continue;
        const process = processes.get(id) ?? {
          id, source: trial.source ?? 'workbench', experimentId: trial.experimentId,
          processStopped: stoppedProcesses.has(trial.experimentId ?? ''),
          label: trial.label, scope: `${trial.settings.region} D${trial.settings.delay} · ${trial.settings.universe}`, updatedAt: trial.updatedAt, processPaused: Boolean(trial.processPaused), waiting: 0, running: 0, done: 0, failed: 0, cancelled: 0,
        };
        if (trial.state === 'running') process.running += 1;
        else if (trial.state === 'done') process.done += 1;
        else if (trial.state === 'failed') process.failed += 1;
        else if (trial.state === 'cancelled') process.cancelled += 1;
        else process.waiting += 1;
        processes.set(id, process);
      }
      return {
        counts,
        jobs,
        trials: compact ? [] : trials,
        quota: { limit: 5000, remaining: quotaRemaining, reserved: counts.simsQueued, resetsInSecs: 6 * 3600, reserveFloor: 500 },
        runner: { running, message: running ? `${counts.simsQueued} queued · ${counts.simsRunning} running` : 'idle', updatedAt: Date.now() },
        api: [
          { method: 'POST', pathTemplate: '/simulations', calls: jobs.filter((j) => j.state !== 'queued' && j.state !== 'cancelled').length, errors: 0, rateLimited: 0, meanLatencyMs: 310 },
          { method: 'GET', pathTemplate: '/simulations/{id}', calls: jobs.length * 4, errors: 0, rateLimited: jobs.length ? 1 : 0, meanLatencyMs: 120 },
          { method: 'GET', pathTemplate: '/users/self/alphas', calls: 3, errors: 0, rateLimited: 0, meanLatencyMs: 540 },
        ].filter((e) => e.calls > 0),
        concurrency: concurrencyNow(),
        active: compact ? [] : active,
        processes: [...processes.values()],
        sources: (['workbench', 'invent', 'templates', 'superalpha', 'checks'] as SimSource[])
          .map((source) => {
            const of = trials.filter((t) => (t.source ?? 'workbench') === source);
            return { source, active: of.filter((t) => t.state === 'queued' || t.state === 'running').length, done: of.filter((t) => t.state === 'done').length, failed: of.filter((t) => t.state === 'failed').length };
          })
          .filter((x) => x.active + x.done + x.failed > 0),
        sendsHeldUntil: sendHoldUntil > Date.now() ? sendHoldUntil : null,
      };
    },
    async queueProcessResults(id, offset, limit) {
      gate();
      if (dismissedProcesses.has(id)) return [];
      return trials.filter((t) => (t.experimentId ?? t.source ?? 'workbench') === id)
        .sort((a, b) => Number(b.state === 'done') - Number(a.state === 'done') || b.createdAt - a.createdAt || a.id.localeCompare(b.id))
        .slice(offset, offset + limit);
    },
    async queueTrials(source, limit) {
      gate();
      return trials.filter((t) => !dismissed.has(t.id) && (!source || (t.source ?? 'workbench') === source)).slice(0, limit ?? 200);
    },
    async queueNoPotentialCount(source) {
      gate();
      return trials.filter((t) => noPotential(t) && !dismissed.has(t.id) && (!source || (t.source ?? 'workbench') === source)).length;
    },
    async queueDismissNoPotential(source) {
      gate();
      let n = 0;
      for (const t of trials) if (noPotential(t) && !dismissed.has(t.id) && (!source || (t.source ?? 'workbench') === source)) { dismissed.add(t.id); n += 1; }
      return n;
    },
    async queueRestoreDismissed() {
      gate();
      const n = dismissed.size;
      dismissed.clear();
      return n;
    },
    async queueSetConcurrency(limit) {
      gate();
      if (!Number.isInteger(limit) || limit < 1 || limit > 8) throw { kind: 'invalid', message: 'concurrency is between 1 and 8 requests at once' };
      concurrencyLimit = limit;
      return concurrencyNow();
    },
    async concurrencyGet() {
      gate();
      return concurrencyNow();
    },
    async concurrencySet(c) {
      gate();
      const bad = (n: number, max: number) => !Number.isInteger(n) || n < 1 || n > max;
      if (bad(c.limit, 8) || bad(c.superLimit, 3) || bad(c.agnosticLimit, 2) || bad(c.lanes, 4)) throw { kind: 'invalid', message: 'requests 1–8, SuperAlphas 1–3, region-agnostic 1–2, campaigns 1–4' };
      concurrencyLimit = c.limit;
      if (c.batchSize !== undefined && bad(c.batchSize, 10)) throw { kind: 'invalid', message: 'simulations per batch is between 1 and 10' };
      if (c.noticeSharpe !== undefined && !(c.noticeSharpe >= 0 && c.noticeSharpe <= 10)) throw { kind: 'invalid', message: 'the Sharpe to announce a batch is between 0 and 10' };
      concurrencyRest = { superLimit: c.superLimit, agnosticLimit: c.agnosticLimit, lanes: c.lanes, agentsTune: c.agentsTune, batchSize: c.batchSize ?? concurrencyRest.batchSize, noticeSharpe: c.noticeSharpe ?? concurrencyRest.noticeSharpe };
      return concurrencyNow();
    },
    async queueCancel(jobId, trialId, abandon) {
      gate();
      const t = trialId ? (trials.find((x) => x.id === trialId) as (ManualTrial & { jobId?: string }) | undefined) : undefined;
      const jid = jobId ?? t?.jobId;
      const job = jobs.find((j) => j.id === jid);
      if (!job || (job.state !== 'queued' && !(abandon && job.state === 'sent'))) throw { kind: 'store', message: 'only a simulation that has not been sent to BRAIN can be cancelled' };
      job.state = 'cancelled';
      for (const x of trials as (ManualTrial & { jobId?: string })[]) if (x.jobId === jid && (x.state === 'queued' || x.state === 'running')) x.state = 'cancelled';
    },
    async queueStopRunning(jobIds) {
      gate();
      const now = Date.now();
      let stopped = 0;
      for (const j of jobs) {
        if ((j.state === 'sent' || j.state === 'sending') && (!jobIds.length || jobIds.includes(j.id))) {
          j.state = 'cancelled';
          j.lastError = 'stopped by you; BRAIN cancelled it';
          stopped += 1;
          for (const t of trials) if (t.jobId === j.id && t.state !== 'done') t.state = 'cancelled';
        }
      }
      if (stopped) sendHoldUntil = now + 120_000;
      return { stopped, cancelledOnBrain: stopped, holdUntil: stopped ? sendHoldUntil : null };
    },
    async queueReleaseSends() {
      gate();
      sendHoldUntil = 0;
    },
    async queuePauseProcess(experimentId, paused) {
      gate();
      if (!paused) stoppedProcesses.delete(experimentId);
      for (const trial of trials) {
        if (trial.experimentId === experimentId) trial.processPaused = paused;
      }
    },
    async queueStopProcess(experimentId) {
      gate();
      stoppedProcesses.add(experimentId);
      const running = new Set<string>();
      for (const trial of trials) {
        if (trial.experimentId !== experimentId) continue;
        trial.processPaused = true;
        if (trial.state === 'running' && trial.jobId) {
          trial.state = 'cancelled';
          running.add(trial.jobId);
        }
      }
      for (const job of jobs) {
        if (running.has(job.id)) job.state = 'cancelled';
      }
    },
    async queueDismissProcess(id) { gate(); dismissedProcesses.add(id); },
    async queueCancelProcessWaiting(experimentId) {
      gate();
      const pending = new Set(trials.filter((t) => t.experimentId === experimentId && t.state === 'queued').map((t) => t.jobId));
      for (const job of jobs) if (pending.has(job.id) && job.state === 'queued') job.state = 'cancelled';
      let count = 0;
      for (const t of trials) {
        if (t.experimentId === experimentId && t.state === 'queued') {
          t.state = 'cancelled';
          count += 1;
        }
      }
      return count;
    },
    async queueCancelMany(source, trialIds) {
      gate();
      const all = trials as (ManualTrial & { jobId?: string })[];
      const wanted = new Set(
        trialIds.length ? trialIds : all.filter((t) => t.state === 'queued' && (source ? (t.source ?? 'workbench') === source : (t.source ?? 'workbench') !== 'campaign')).map((t) => t.id),
      );
      let n = 0;
      for (const job of jobs) {
        if (job.state !== 'queued') continue;
        const mine = all.filter((x) => x.jobId === job.id);
        if (!mine.some((x) => wanted.has(x.id))) continue;
        job.state = 'cancelled';
        for (const x of mine) if (x.state === 'queued') (x.state = 'cancelled'), n++;
      }
      return n;
    },
    async queueRetry(jobIds) {
      gate();
      const out = { jobs: 0, reread: 0, resent: 0 };
      for (const job of jobs) {
        if (job.state !== 'failed' || (jobIds?.length && !jobIds.includes(job.id))) continue;
        out.jobs += 1;
        const sent = job.lastError?.startsWith('unexpected response') ?? false;
        if (sent) out.reread += job.simulations;
        else out.resent += job.simulations;
        job.state = sent ? 'sent' : 'queued';
        job.lastError = null;
        for (const x of trials as (ManualTrial & { jobId?: string })[]) if (x.jobId === job.id && x.state === 'failed') x.state = sent ? 'running' : 'queued';
      }
      return out;
    },
    async submissionReview(alphaId) {
      gate();
      return review(alphaId, research);
    },
    async submissionFetch(alphaId, step) {
      gate();
      const t = trials.find((x) => x.alphaId === alphaId);
      const h = hash(alphaId);
      const r = reviews.get(alphaId) ?? review(alphaId, research).record;
      const now = Date.now();
      if (step === 'checks') {
        const sharpe = t?.sharpe ?? 1;
        const fitness = t?.fitness ?? 1;
        const turnover = t?.turnover ?? 0.2;
        r.checks = [
          { name: 'LOW_SHARPE', result: sharpe >= 1.25 ? 'PASS' : 'FAIL', limit: 1.25, value: sharpe },
          { name: 'LOW_FITNESS', result: fitness >= 1 ? 'PASS' : 'FAIL', limit: 1, value: fitness },
          { name: 'HIGH_TURNOVER', result: turnover < 0.7 ? 'PASS' : 'FAIL', limit: 0.7, value: turnover },
          { name: 'CONCENTRATED_WEIGHT', result: 'PASS', limit: 0.1, value: 0.04 },
        ];
        r.checksAt = now;
      } else if (step === 'self') {
        r.selfCorrelation = { max: 0.25 + (h % 50) / 100, min: -0.3 };
        r.selfAt = now;
      } else if (step === 'prod') {
        r.prodCorrelation = { max: 0.2 + ((h >> 8) % 45) / 100, min: -0.2 };
        r.prodAt = now;
      } else {
        const s = t?.sharpe ?? 1;
        r.merged = { stats: { before: { sharpe: 2.1, fitness: 1.6, returns: 0.081, drawdown: 0.043 }, after: { sharpe: 2.1 + s / 40, fitness: 1.63, returns: 0.083, drawdown: 0.042 } } };
        r.mergedAt = now;
      }
      reviews.set(alphaId, r);
      return review(alphaId, research);
    },
    async submissionSubmit(alphaId, confirm) {
      gate();
      if (!confirm) throw { kind: 'invalid', message: 'submitting needs your explicit confirmation' };
      const current = review(alphaId, research);
      if (!current.ready) throw { kind: 'invalid', message: current.blockers.length ? `finish the review first: ${current.blockers.join('; ')}` : 'this alpha is already submitted' };
      const r = reviews.get(alphaId)!;
      r.submittedAt = Date.now();
      r.submitResult = 'submitted';
      const t = trials.find((x) => x.alphaId === alphaId);
      if (t) t.status = 'ACTIVE';
      emit({ kind: 'submitted', title: 'Alpha submitted', body: `${alphaId} is now with BRAIN.` });
      return { outcome: { outcome: 'submitted' }, review: review(alphaId, research) };
    },
    async submissionWaive(alphaId, item, reason) {
      gate();
      if (!WAIVABLE.includes(item)) throw { kind: 'invalid', message: item === 'checks' ? "BRAIN's own checks cannot be waived; BRAIN decides them" : `there is no checklist item called ${item}` };
      if (!reason.trim()) throw { kind: 'invalid', message: 'a waiver needs a written reason' };
      waivers.push({ id: id('WAIVE'), alphaId, item, reason: reason.trim(), at: Date.now() });
      return review(alphaId, research);
    },
    async onNotice(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    async notificationsGet() {
      gate();
      return osNotifications;
    },
    async notificationsSet(enabled) {
      gate();
      osNotifications = enabled;
      return enabled;
    },
  };
}

/** Quarterly fundamentals in the preview: a time-series window shorter than a quarter mostly sees
 * the same figure, so the pre-flight suggests 63 days (the desktop app reads every field). */
const PREVIEW_SLOW = ['sales', 'assets', 'debt', 'revenue', 'eps', 'ebitda', 'cashflow', 'liabilities', 'equity', 'operating_income'];

function meaningOf(expression: string): Pick<Preflight, 'meaning' | 'sensible'> {
  const meaning: NonNullable<Preflight['meaning']> = [];
  const sensible = expression.replace(/\b(ts_[a-z_]+)\(\s*([a-z0-9_]+)\s*,\s*(\d+)/g, (all, op: string, field: string, window: string) => {
    if (!PREVIEW_SLOW.includes(field) || Number(window) >= 63) return all;
    meaning.push({ operator: op, field, problem: `${field} changes about once a quarter: over ${window} days ${op} mostly sees the same figure`, level: 'poor', fix: 'a window of 63 days (a quarter)' });
    return `${op}(${field}, 63`;
  });
  return meaning.length ? { meaning, sensible } : { meaning: [], sensible: null };
}
