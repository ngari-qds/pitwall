// Browser preview of the research ledger: hypotheses with their pre-registration, sealing, the
// held-out period, decisions and notes, filing loose trials, and a deflated Sharpe per hypothesis.
// Trials come from the preview Workbench (and a few seeded ones); every number is made up. The
// desktop app keeps the ledger in SQLite with triggers that refuse edits to sealed records.

import type { Api, Decision, Hypothesis, HypothesisBudget, HypothesisCard, HypothesisDraft, HypothesisIntegrity, HypothesisView, LedgerNote, LedgerTrial, ManualTrial, TrialCounts } from './types';
import { deflate } from './previewStats';
import { EMPTY_DRAFT, missingForSeal } from '../lib/hypothesis';

type LedgerApi = Pick<
  Api,
  'ledgerOverview' | 'ledgerHypothesis' | 'ledgerCreate' | 'ledgerScratch' | 'ledgerUpdate' | 'ledgerSeal' | 'ledgerUnseal' | 'ledgerDecide' | 'ledgerDelete' | 'ledgerNote' | 'ledgerUnfiled' | 'ledgerFile' | 'ledgerHypothesize' | 'experiments' | 'experiment' | 'experimentFeedback' | 'alphaFamilyScores'
>;

/** A Workbench trial as the preview race keeps it. */
export type RaceTrial = ManualTrial & { jobId?: string; hypothesisId?: string | null };

const DAY = 86_400_000;
function previewSummary(id: string, group: LedgerTrial[]) {
  const known = group.flatMap((t) => t.sharpe == null ? [] : [t.sharpe]);
  return { id, title: group[0].label ?? group[0].expression, attempts: group.length,
    done: group.filter((t) => t.state === 'done').length, failed: group.filter((t) => t.state === 'failed').length,
    uniqueRequests: new Set(group.map((t) => JSON.stringify([t.expression, t.settings]))).size,
    families: 1, bestIsSharpe: known.length ? Math.max(...known) : null, updatedAt: Math.max(...group.map((t) => t.createdAt)) };
}
let seq = 0;
const id = (p: string) => `${p}${Date.now().toString(36)}${(seq++).toString(36)}`.toUpperCase();

const now0 = Date.now();
const hypotheses = new Map<string, Hypothesis>();
const decisions: Decision[] = [];
const notes = new Map<string, LedgerNote[]>();
/** Trials filed under a hypothesis after they ran. */
const filings = new Map<string, { hypothesisId: string; reason: string }>();
/** Seeded history so the screen has something to show; a hypothesis id of `null` is unfiled. */
const seeded: (LedgerTrial & { hypothesisId: string | null })[] = [];

function seed() {
  const revisions: Hypothesis = {
    ...EMPTY_DRAFT,
    id: 'HYP-REVISIONS',
    title: 'Analyst revisions lead price',
    idea: 'Net upward EPS revisions predict returns over the next few weeks, more so in small caps.',
    mechanism: 'Analysts update slowly and in herds; prices adjust to the first revisions with a lag.',
    counterparty: 'Investors anchored on the last earnings print.',
    dataRationale: 'Consensus revisions are daily and broad in USA TOP3000.',
    expectedSign: 1,
    horizonClass: 'medium',
    expectedTurnoverBand: '10–30%',
    scope: ['USA·1'],
    killCriteria: 'Best deflated Sharpe under 0.5 after the budget, or the sign flips in the held-out years.',
    budgetSims: 40,
    testPeriod: '2022-01-01..2024-01-01',
    status: 'active',
    sealedAt: now0 - 9 * DAY,
    unsealedAt: null,
    createdAt: now0 - 10 * DAY,
    updatedAt: now0 - 9 * DAY,
  };
  const buzz: Hypothesis = {
    ...EMPTY_DRAFT,
    id: 'HYP-BUZZ',
    title: 'Social buzz fades',
    idea: 'Stocks with sudden social-media buzz underperform over the following week.',
    mechanism: 'Retail attention spikes push prices above value; the spike reverses as attention moves on.',
    counterparty: 'Late retail buyers chasing attention.',
    expectedSign: -1,
    horizonClass: 'fast',
    scope: ['USA·1'],
    killCriteria: 'No version with turnover under 60% and Sharpe above 1.25.',
    budgetSims: 15,
    status: 'parked',
    sealedAt: now0 - 20 * DAY,
    unsealedAt: now0 - 6 * DAY,
    createdAt: now0 - 21 * DAY,
    updatedAt: now0 - 5 * DAY,
  };
  const draft: Hypothesis = {
    ...EMPTY_DRAFT,
    id: 'HYP-QUALITY',
    title: 'Quality at a reasonable price',
    idea: 'High operating income to assets, cheap on sales.',
    scope: ['USA·1', 'EUR·1'],
    status: 'draft',
    sealedAt: null,
    unsealedAt: null,
    createdAt: now0 - DAY,
    updatedAt: now0 - DAY,
  };
  for (const h of [revisions, buzz, draft]) hypotheses.set(h.id, h);
  decisions.push(
    { id: 'DEC-1', hypothesisId: revisions.id, kind: 'seal', rationale: 'Written before any simulation; held-out 2022–2023.', trialIds: [], at: revisions.sealedAt! },
    { id: 'DEC-2', hypothesisId: buzz.id, kind: 'seal', rationale: 'Pre-registered.', trialIds: [], at: buzz.sealedAt! },
    { id: 'DEC-3', hypothesisId: buzz.id, kind: 'unseal', rationale: 'Checked the held-out years after 12 tries; turnover was the problem.', trialIds: [], at: buzz.unsealedAt! },
    { id: 'DEC-4', hypothesisId: buzz.id, kind: 'park', rationale: 'Turnover stays above 70% in every version; revisit with a slower smoother.', trialIds: [], at: now0 - 5 * DAY },
  );
  notes.set(revisions.id, [{ id: 'NOTE-1', body: 'Small caps carry most of it; TOP1000 is much weaker.', createdAt: now0 - 3 * DAY, updatedAt: now0 - 3 * DAY }]);
  const rows: [string | null, string, number | null, number][] = [
    [revisions.id, 'rank(ts_mean(est_revisions, 20))', 1.41, 8],
    [revisions.id, 'rank(ts_mean(est_revisions, 10))', 1.18, 8],
    [revisions.id, 'group_neutralize(rank(ts_mean(est_revisions, 20)), industry)', 1.62, 7],
    [revisions.id, 'rank(ts_delta(est_eps, 20))', 0.84, 6],
    [revisions.id, 'rank(ts_mean(est_revisions, 40))', 1.27, 5],
    [revisions.id, 'rank(ts_mean(est_revisions, 20)) * rank(-returns)', null, 4],
    [buzz.id, '-rank(ts_delta(snt_buzz, 5))', 1.05, 15],
    [buzz.id, '-rank(ts_mean(ts_delta(snt_buzz, 5), 3))', 1.21, 14],
    [buzz.id, '-group_rank(ts_delta(snt_buzz, 3), industry)', 0.92, 4],
    [null, 'rank(sales / assets)', 0.77, 2],
    [null, 'rank(operating_income / assets)', 1.09, 2],
    [null, '-rank(debt / assets)', 0.58, 1],
  ];
  rows.forEach(([hid, expression, sharpe, daysAgo], i) => {
    const h = hid ? hypotheses.get(hid) : null;
    const createdAt = now0 - daysAgo * DAY - i * 60_000;
    seeded.push({
      hypothesisId: hid,
      id: `TRSEED${String(i).padStart(2, '0')}`,
      kind: 'selection',
      origin: 'human',
      state: sharpe == null ? 'failed' : 'done',
      createdAt,
      postUnseal: !!h?.unsealedAt && createdAt >= h.unsealedAt,
      filed: false,
      expression,
      familyHash: expression.replace(/\d+/g, 'N'),
      settings: 'USA·D1·TOP3000 · SUBINDUSTRY · decay 4',
      alphaId: sharpe == null ? null : `PRVSEED${String(i).padStart(3, '0')}`,
      sharpe,
      fitness: sharpe == null ? null : sharpe * 0.8,
      turnover: sharpe == null ? null : 0.12 + (i % 5) * 0.11,
      returns: sharpe == null ? null : 0.04 + (i % 4) * 0.01,
      label: null,
      parentTrialId: null,
    });
  });
}
seed();

function fromRace(t: RaceTrial): LedgerTrial {
  const hid = t.hypothesisId ?? filings.get(t.id)?.hypothesisId ?? null;
  const h = hid ? hypotheses.get(hid) : null;
  const s = t.settings;
  return {
    id: t.id,
    kind: 'selection',
    origin: 'human',
    state: t.state,
    createdAt: t.createdAt,
    postUnseal: !!h?.unsealedAt && t.createdAt >= h.unsealedAt,
    filed: filings.has(t.id),
    expression: t.expression,
    familyHash: t.expression.replace(/\d+/g, 'N'),
    settings: `${s.region}·D${s.delay}·${s.universe} · ${s.neutralization} · decay ${s.decay}`,
    alphaId: t.alphaId,
    sharpe: t.sharpe,
    fitness: t.fitness,
    turnover: t.turnover,
    returns: t.returns,
    label: t.label,
    parentTrialId: null,
  };
}

export function previewLedger(gate: () => void, raceTrials: () => RaceTrial[]) {
  const all = () => [
    ...raceTrials().map((t) => ({ ...fromRace(t), hypothesisId: t.hypothesisId ?? filings.get(t.id)?.hypothesisId ?? null })),
    ...seeded.map((t) => ({ ...t, filed: filings.has(t.id), hypothesisId: t.hypothesisId ?? filings.get(t.id)?.hypothesisId ?? null })),
  ];
  const trialsOf = (hid: string) =>
    all()
      .filter((t) => t.hypothesisId === hid)
      .sort((a, b) => b.createdAt - a.createdAt)
      .map(({ hypothesisId: _, ...t }) => t);
  /** Cancelled before sending and planned trials never reached BRAIN; everything else counts. */
  const counts = (hid: string): TrialCounts => {
    const ts = trialsOf(hid).filter((t) => t.state !== 'cancelled' && t.state !== 'queued' && t.state !== 'planned');
    return { total: ts.length, selection: ts.filter((t) => t.kind === 'selection').length, done: ts.filter((t) => t.state === 'done').length, postUnseal: ts.filter((t) => t.postUnseal).length };
  };
  const get = (hid: string) => {
    const h = hypotheses.get(hid);
    if (!h) throw { kind: 'notFound', message: `hypothesis ${hid}` };
    return h;
  };
  const overBudget = (h: Hypothesis) => h.budgetSims != null && counts(h.id).total > h.budgetSims;

  function integrity(h: Hypothesis): HypothesisIntegrity | null {
    const ts = trialsOf(h.id);
    const done = ts.filter((t) => t.sharpe != null);
    if (!done.length) return null;
    const best = done.reduce((a, b) => ((b.sharpe ?? 0) > (a.sharpe ?? 0) ? b : a));
    const attempts = Math.max(counts(h.id).total, done.length);
    const n = 1260;
    const d = deflate({ n, sr: best.sharpe! / Math.sqrt(252), skew: 0, kurtosis: 3 }, done.map((t) => t.sharpe! / Math.sqrt(252)), attempts);
    // A made-up PBO that grows with the search, only to show the screen.
    const pbo = done.length >= 4 ? Math.min(0.95, 0.08 + 0.025 * attempts + (1 - d.dsr) * 0.3) : null;
    return {
      bestTrial: best.id,
      alphaId: best.alphaId,
      expression: best.expression,
      sharpe: best.sharpe!,
      method: 'annualisedSharpe',
      withResults: done.length,
      attempts,
      luckBenchmark: d.bench * Math.sqrt(252),
      deflated: d.dsr,
      psrZero: d.psrZero,
      effectiveTrials: attempts,
      pbo,
      pboSplits: pbo == null ? null : 252,
      probabilityOfLoss: pbo == null ? null : Math.max(0, pbo - 0.1),
      assumptions: [
        'Preview: every number here is made up. The desktop app uses the trials’ daily PnL where it is synced.',
        `All ${attempts} attempts that reached BRAIN count as independent tries (strict).`,
        ...(pbo == null ? ['The probability of overfitting needs daily PnL for at least four trials.'] : []),
      ],
    };
  }

  function view(hid: string): HypothesisView {
    const h = get(hid);
    return {
      hypothesis: { ...h, scope: [...h.scope] },
      counts: counts(hid),
      missingForSeal: missingForSeal(h),
      overBudget: overBudget(h),
      trials: trialsOf(hid),
      decisions: decisions.filter((d) => d.hypothesisId === hid),
      notes: [...(notes.get(hid) ?? [])].reverse(),
      integrity: integrity(h),
    };
  }

  function decide(hid: string, kind: string, rationale: string, trialIds: string[] = []) {
    decisions.push({ id: id('DEC'), hypothesisId: hid, kind, rationale, trialIds, at: Date.now() });
  }

  function validate(d: HypothesisDraft) {
    if (!d.title.trim()) throw { kind: 'invalid', message: 'a hypothesis needs a title' };
    if (d.expectedSign != null && d.expectedSign !== 1 && d.expectedSign !== -1) throw { kind: 'invalid', message: 'expected sign must be +1 or -1' };
    if (d.budgetSims === 0) throw { kind: 'invalid', message: 'a simulation budget must be positive' };
  }

  function create(d: HypothesisDraft): HypothesisView {
    validate(d);
    const at = Date.now();
    const h: Hypothesis = { ...EMPTY_DRAFT, ...d, title: d.title.trim(), id: id('HYP'), status: 'draft', sealedAt: null, unsealedAt: null, createdAt: at, updatedAt: at };
    hypotheses.set(h.id, h);
    return view(h.id);
  }

  const api: LedgerApi = {
    async ledgerOverview() {
      gate();
      const cards: HypothesisCard[] = [...hypotheses.values()]
        .sort((a, b) => b.updatedAt - a.updatedAt)
        .map((h) => {
          const done = trialsOf(h.id).filter((t) => t.sharpe != null);
          const best = done.length ? done.reduce((a, b) => ((b.sharpe ?? 0) > (a.sharpe ?? 0) ? b : a)) : null;
          return { hypothesis: { ...h }, counts: counts(h.id), bestSharpe: best?.sharpe ?? null, bestAlpha: best?.alphaId ?? null, overBudget: overBudget(h) };
        });
      return { hypotheses: cards, unfiled: all().filter((t) => !t.hypothesisId && t.state !== 'planned').length };
    },
    async ledgerHypothesis(hid) {
      gate();
      return view(hid);
    },
    async ledgerCreate(d) {
      gate();
      return create(d);
    },
    async ledgerScratch() {
      gate();
      const today = new Date().toISOString().slice(0, 10);
      return create({ ...EMPTY_DRAFT, title: `Scratch · ${today}`, idea: 'Quick exploration; write the idea down when it becomes one.' });
    },
    async ledgerUpdate(hid, d) {
      gate();
      const h = get(hid);
      if (h.sealedAt) throw { kind: 'refused', message: 'a sealed hypothesis cannot be edited; add a note instead' };
      validate(d);
      hypotheses.set(hid, { ...h, ...d, title: d.title.trim(), scope: [...d.scope], updatedAt: Date.now() });
      return view(hid);
    },
    async ledgerSeal(hid, rationale) {
      gate();
      const h = get(hid);
      if (h.sealedAt) throw { kind: 'refused', message: 'hypothesis is already sealed' };
      const missing = missingForSeal(h);
      if (missing.length) throw { kind: 'invalid', message: `cannot seal yet; missing: ${missing.join(', ')}` };
      const at = Date.now();
      hypotheses.set(hid, { ...h, sealedAt: at, status: 'active', updatedAt: at });
      decide(hid, 'seal', rationale);
      return view(hid);
    },
    async ledgerUnseal(hid, rationale) {
      gate();
      const h = get(hid);
      if (!rationale.trim()) throw { kind: 'invalid', message: 'say why you are looking at the held-out period' };
      if (!h.sealedAt) throw { kind: 'refused', message: 'seal the hypothesis before unsealing it' };
      if (h.unsealedAt) throw { kind: 'refused', message: 'the held-out period was already looked at; that stays on record' };
      const at = Date.now();
      hypotheses.set(hid, { ...h, unsealedAt: at, updatedAt: at });
      decide(hid, 'unseal', rationale);
      return view(hid);
    },
    async ledgerDecide(hid, status, rationale, trialIds) {
      gate();
      const h = get(hid);
      if (!rationale.trim()) throw { kind: 'invalid', message: 'a decision needs a rationale' };
      if (!h.sealedAt) throw { kind: 'refused', message: 'only a sealed hypothesis changes status' };
      hypotheses.set(hid, { ...h, status, updatedAt: Date.now() });
      decide(hid, { active: 'activate', parked: 'park', killed: 'kill', graduated: 'graduate' }[status], rationale, trialIds);
      return view(hid);
    },
    async ledgerDelete(hid) {
      gate();
      get(hid);
      if (trialsOf(hid).length || decisions.some((d) => d.hypothesisId === hid)) throw { kind: 'refused', message: 'a hypothesis with trials or decisions stays on record; park or kill it instead' };
      hypotheses.delete(hid);
      notes.delete(hid);
    },
    async ledgerNote(hid, body) {
      gate();
      get(hid);
      if (!body.trim()) throw { kind: 'invalid', message: 'the note is empty' };
      const at = Date.now();
      notes.set(hid, [...(notes.get(hid) ?? []), { id: id('NOTE'), body: body.trim(), createdAt: at, updatedAt: at }]);
      return view(hid);
    },
    async ledgerUnfiled(limit) {
      gate();
      return all()
        .filter((t) => !t.hypothesisId && t.state !== 'planned')
        .sort((a, b) => b.createdAt - a.createdAt)
        .slice(0, limit)
        .map(({ hypothesisId: _, ...t }) => t);
    },
    async experiments() {
      gate();
      const families = new Map<string, LedgerTrial[]>();
      for (const t of all().filter((trial) => !trial.hypothesisId)) {
        const key = `family:${t.familyHash}`;
        const group = families.get(key) ?? [];
        group.push(t);
        families.set(key, group);
      }
      return [...families].map(([key, group]) => previewSummary(key, group)).sort((a, b) => b.attempts - a.attempts).slice(0, 60);
    },
    async alphaFamilyScores() { return []; },
    async experimentFeedback(id, feedback) {
      gate();
      globalThis.localStorage?.setItem(`pw.preview.experimentFeedback.${id}`, feedback);
    },
    async experiment(reference) {
      gate();
      const trials = all();
      const lead = trials.find((t) => t.id === reference || t.alphaId === reference || `family:${t.familyHash}` === reference);
      if (!lead) return null;
      const settings = new Map(raceTrials().map((t) => [t.id, t.settings]));
      const seededSettings = { region: 'USA', delay: 1, universe: 'TOP3000', neutralization: 'SUBINDUSTRY', decay: 4 };
      const group = trials.filter((t) => t.familyHash === lead.familyHash)
        .sort((a, b) => Number(b.id === lead.id) - Number(a.id === lead.id) || b.createdAt - a.createdAt);
      const summary = previewSummary(`family:${lead.familyHash}`, group);
      return { summary, feedback: globalThis.localStorage?.getItem(`pw.preview.experimentFeedback.${summary.id}`) ?? null, trials: group.map((t) => ({
        id: t.id, alphaId: t.alphaId, expression: t.expression, settings: settings.get(t.id) ?? seededSettings, fields: [],
        state: t.state, origin: t.origin, hypothesis: t.hypothesisId ? hypotheses.get(t.hypothesisId)?.title ?? null : null,
        isSharpe: t.sharpe, osSharpe: null, fitness: t.fitness, error: null, updatedAt: t.createdAt,
      })) };
    },
    async ledgerFile(trialIds, hid, reason) {
      gate();
      get(hid);
      const loose = new Set(all().filter((t) => !t.hypothesisId).map((t) => t.id));
      const already = trialIds.filter((t) => !loose.has(t));
      if (already.length) throw { kind: 'refused', message: `already filed or run under a hypothesis: ${already.join(', ')}` };
      for (const t of trialIds) filings.set(t, { hypothesisId: hid, reason });
      return trialIds.length;
    },
    async ledgerHypothesize(expression, _numbers, trialIds) {
      gate();
      // Preview: no AI provider, so a structural starter read off the expression.
      const op = /^-?\s*(\w+)\(/.exec(expression)?.[1] ?? 'signal';
      const field = /\b(close|volume|returns|cap|vwap|open|[a-z]\w*_\w+)\b/.exec(expression)?.[1] ?? 'its data';
      const negated = expression.trim().startsWith('-');
      const v = create({ ...EMPTY_DRAFT, title: `${op} of ${field}`, idea: `A signal built from ${field} through ${op}. It was promising in simulation; write why it should work before spending more on it.`, dataRationale: `Reads ${field}.`, expectedSign: negated ? -1 : 1 });
      const ids = trialIds ?? [];
      const loose = new Set(all().filter((t) => !t.hypothesisId).map((t) => t.id));
      let filed = 0;
      for (const t of ids) if (loose.has(t)) { filings.set(t, { hypothesisId: v.hypothesis.id, reason: 'filed under the hypothesis written for this potential alpha' }); filed++; }
      return { view: v, fromAi: false, note: 'preview: no AI provider is connected, so a structural starter', filed };
    },
  };

  /** The pre-flight's view of a hypothesis: its budget, and whether it takes new trials. */
  function budget(hid: string): HypothesisBudget {
    const h = get(hid);
    const refused = h.status === 'parked' || h.status === 'killed' || h.status === 'graduated' ? `“${h.title}” is ${h.status}; it takes no new trials` : null;
    return { id: h.id, title: h.title, status: h.status, sealed: !!h.sealedAt, unsealed: !!h.unsealedAt, used: counts(hid).total, budget: h.budgetSims, refused };
  }

  /** What the submit checklist needs about the hypothesis a trial counts toward. */
  function facts(trialId: string, runUnder: string | null): { hypothesis: Hypothesis; deflated: number | null; attempts: number } | null {
    const hid = runUnder ?? filings.get(trialId)?.hypothesisId ?? null;
    const h = hid ? hypotheses.get(hid) : undefined;
    if (!h) return null;
    const g = integrity(h);
    return { hypothesis: { ...h }, deflated: g?.deflated ?? null, attempts: g?.attempts ?? 0 };
  }

  return { api, budget, facts };
}
