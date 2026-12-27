// Browser preview of Osmosis: fourteen synthetic submitted alphas and simplified versions of each
// method, so the screen can be developed without BRAIN. The desktop app runs the Rust allocator
// (pw-quant::osmosis) on your real daily PnL.

import type { Api, CatalogScope, OsmosisAlpha, OsmosisAllocation, OsmosisApplyReport, OsmosisFold, OsmosisMethod, OsmosisMethodResult, OsmosisOptions, OsmosisPlan, OsmosisView } from './types';

type OsmosisApi = Pick<Api, 'osmosisScopes' | 'osmosisAlphas' | 'osmosisCompare' | 'osmosisShadow' | 'osmosisSavePlan' | 'osmosisPlans' | 'osmosisApply' | 'osmosisClear' | 'osmosisDeletePlan'>;

// Osmosis allocates per region and delay: the scope has no universe.
const SCOPE: CatalogScope = { instrumentType: 'EQUITY', region: 'USA', delay: 1, universe: '' };
const N = 14;
const DAYS = 504;

function rng(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function normal(next: () => number) {
  const u = Math.max(next(), 1e-12);
  return Math.sqrt(-2 * Math.log(u)) * Math.cos(2 * Math.PI * next());
}

const IDS = Array.from({ length: N }, (_, i) => `PRVOS${String(i).padStart(3, '0')}`);
// Live alphas the allocator leaves out: two regular ones whose daily PnL was never fetched, and
// two SuperAlphas (allocated only when you include them).
const NO_PNL = ['PRVOS014', 'PRVOS015'];
const SUPERS = ['PRVSA000', 'PRVSA001'];
const TURNOVER = IDS.map((_, i) => 0.05 + (i % 5) * 0.06);
const PNL: number[][] = (() => {
  const market = rng(7);
  const common = Array.from({ length: DAYS }, () => normal(market));
  return IDS.map((_, i) => {
    const r = rng(100 + i);
    const drift = 0.04 + (i % 7) * 0.025 - (i === 3 ? 0.12 : 0);
    const vol = 1 + (i % 4) * 0.5;
    const beta = i % 3 === 0 ? 0.6 : 0.15;
    return Array.from({ length: DAYS }, (_, d) => vol * (drift + beta * common[d] + Math.sqrt(1 - beta * beta) * normal(r)) * 1000);
  });
})();

let points = new Map<string, number>(IDS.slice(0, 12).map((id) => [id, 0]));
{
  const each = Math.floor(100_000 / 12);
  IDS.slice(0, 12).forEach((id, i) => points.set(id, i === 0 ? 100_000 - each * 11 : each));
}
const plans: OsmosisPlan[] = [];
let planSeq = 1;

const mean = (x: number[]) => x.reduce((s, v) => s + v, 0) / Math.max(1, x.length);
const sd = (x: number[]) => {
  const m = mean(x);
  return Math.sqrt(x.reduce((s, v) => s + (v - m) ** 2, 0) / Math.max(1, x.length - 1));
};
const sharpe = (x: number[]) => (sd(x) > 0 ? (mean(x) / sd(x)) * Math.sqrt(252) : 0);

function book(w: number[], from: number, to: number) {
  return Array.from({ length: to - from }, (_, k) => w.reduce((s, wi, i) => s + wi * PNL[i][from + k], 0));
}

function cap(w: number[], max: number) {
  let x = w.map((v) => Math.max(0, v));
  for (let k = 0; k < 20; k++) {
    const s = x.reduce((a, b) => a + b, 0) || 1;
    x = x.map((v) => v / s);
    const over = x.filter((v) => v > max).length;
    if (!over) break;
    x = x.map((v) => Math.min(v, max));
  }
  const s = x.reduce((a, b) => a + b, 0) || 1;
  return x.map((v) => v / s);
}

function toPoints(w: number[], total: number) {
  const spare = total - w.length;
  const exact = w.map((v) => v * spare);
  const floor = exact.map(Math.floor);
  let left = spare - floor.reduce((a, b) => a + b, 0);
  const order = exact.map((v, i) => [v - Math.floor(v), i] as const).sort((a, b) => b[0] - a[0]);
  for (const [, i] of order) {
    if (left <= 0) break;
    floor[i]++;
    left--;
  }
  return floor.map((v) => v + 1);
}

const label = (m: OsmosisMethod): string =>
  m.kind === 'optimised2y'
    ? `optimised on ${m.window} days with a ${m.test}-day test period`
    : m.kind === 'blend'
      ? `blend of ${m.methods.map(label).join(', ')}`
      : ({ equalWeight: 'equal weight', equalRisk: 'equal risk', hrp: 'hierarchical risk parity (Ledoit–Wolf)', maxSharpe: 'max combined Sharpe', osBased: 'out-of-sample based', turnoverBuckets: 'turnover buckets' } as const)[m.kind];

function weights(m: OsmosisMethod, o: OsmosisOptions): { w: number[]; d: Partial<OsmosisAllocation['diagnostics']> } {
  const vol = PNL.map((p) => sd(p) || 1);
  const eqRisk = cap(vol.map((v) => 1 / v), o.constraints.maxWeight);
  switch (m.kind) {
    case 'equalWeight':
      return { w: cap(IDS.map(() => 1), o.constraints.maxWeight), d: {} };
    case 'equalRisk':
      return { w: eqRisk, d: {} };
    case 'hrp':
      return { w: cap(vol.map((v, i) => (1 / v) * (i % 3 === 0 ? 0.7 : 1.1)), o.constraints.maxWeight), d: {} };
    case 'maxSharpe':
      return { w: cap(PNL.map((p, i) => Math.max(sharpe(p), 0) / vol[i]), o.constraints.maxWeight), d: {} };
    case 'optimised2y': {
      // Walked forward like the desktop: the latest test period first, each fitted on the days before it.
      const fitLen = Math.max(20, m.window - m.test);
      const fitted = (from: number, to: number) => cap(PNL.map((p, i) => Math.max(sharpe(p.slice(from, to)), 0) / vol[i]), o.constraints.maxWeight);
      const folds: OsmosisFold[] = [];
      for (let k = 0; k < (m.folds ?? 4); k++) {
        const end = DAYS - k * m.test;
        const start = end - m.test;
        const from = Math.max(0, start - fitLen);
        if (start <= 0 || (k > 0 && start - from < Math.max(60, fitLen / 2))) break;
        const wk = fitted(from, start);
        folds.push({ from: 20_000 + start, to: 20_000 + end - 1, fitDays: start - from, testSharpe: sharpe(book(wk, start, end)), baselineSharpe: sharpe(book(eqRisk, start, end)) });
      }
      const fitEnd = DAYS - m.test;
      const w = fitted(Math.max(0, fitEnd - fitLen), fitEnd);
      const latest = folds[0];
      const wins = folds.filter((f) => f.testSharpe >= f.baselineSharpe).length;
      const avg = (f: (x: OsmosisFold) => number) => folds.reduce((a, x) => a + f(x), 0) / Math.max(1, folds.length);
      const accepted = latest.testSharpe >= latest.baselineSharpe && 2 * wins >= folds.length && avg((f) => f.testSharpe) >= avg((f) => f.baselineSharpe);
      const walked = folds.length > 1 ? ` Walked forward over ${folds.length} test periods: ahead of equal risk in ${wins}.` : '';
      return { w: accepted ? w : eqRisk, d: { fitSharpe: sharpe(book(w, 0, fitEnd)), testSharpe: latest.testSharpe, baselineTestSharpe: latest.baselineSharpe, accepted, folds, notes: [accepted ? `Optimised weights kept.${walked}` : `Did not beat equal risk out of sample; equal risk used.${walked}`] } };
    }
    case 'osBased':
      return { w: cap(PNL.map((p, i) => Math.max(sharpe(p.slice(DAYS - 252)), 0) / vol[i]), o.constraints.maxWeight), d: { notes: ['OS period: the last 252 days (preview)'] } };
    case 'turnoverBuckets': {
      const bucket = TURNOVER.map((t) => (t < 0.1 ? 0 : t < 0.2 ? 1 : 2));
      const inBucket = [0, 1, 2].map((b) => bucket.filter((x) => x === b).length);
      return { w: cap(vol.map((v, i) => 1 / v / Math.max(1, inBucket[bucket[i]])), o.constraints.maxWeight), d: {} };
    }
    case 'blend': {
      const parts = m.methods.map((x) => weights(x, o).w);
      return { w: cap(IDS.map((_, i) => mean(parts.map((p) => p[i]))), o.constraints.maxWeight), d: {} };
    }
  }
}

/** Pearson correlation of two daily-PnL series over their shared length. */
function corr(a: number[], b: number[]): number {
  const n = Math.min(a.length, b.length);
  if (n < 2) return 0;
  let ma = 0;
  let mb = 0;
  for (let i = 0; i < n; i++) {
    ma += a[i];
    mb += b[i];
  }
  ma /= n;
  mb /= n;
  let ca = 0;
  let cb = 0;
  let cab = 0;
  for (let i = 0; i < n; i++) {
    const da = a[i] - ma;
    const db = b[i] - mb;
    ca += da * da;
    cb += db * db;
    cab += da * db;
  }
  const d = Math.sqrt(ca * cb);
  return d > 0 ? cab / d : 0;
}

/** Mean absolute pairwise correlation of the allocated alphas (lower is more diverse). */
function innerCorrelationOf(order: number[]): number | null {
  if (order.length < 2) return null;
  let sum = 0;
  let pairs = 0;
  for (let a = 0; a < order.length; a++) {
    for (let b = a + 1; b < order.length; b++) {
      sum += Math.abs(corr(PNL[order[a]], PNL[order[b]]));
      pairs++;
    }
  }
  return pairs > 0 ? sum / pairs : null;
}

function compare(o: OsmosisOptions): OsmosisView {
  const total = o.constraints.totalPoints;
  const results: OsmosisMethodResult[] = o.methods.map((m) => {
    const { w: all, d } = weights(m, o);
    // At most maxAlphas: the ones the method weights most, weighted again among themselves.
    const k = o.constraints.maxAlphas ? Math.max(o.constraints.maxAlphas, o.constraints.minAlphas) : N;
    const kept = new Set(all.map((v, i) => [v, i] as const).sort((a, b) => b[0] - a[0]).slice(0, k).map(([, i]) => i));
    const w = k < N ? cap(all.map((v, i) => (kept.has(i) ? v : 0)), Math.max(o.constraints.maxWeight, 1 / k)) : all;
    const order = [...kept].sort((a, b) => a - b);
    const ptsKept = toPoints(order.map((i) => w[i]), total);
    const pts = IDS.map((_, i) => (kept.has(i) ? ptsKept[order.indexOf(i)] : 0));
    const excluded: [string, string][] = IDS.filter((_, i) => !kept.has(i)).map((id) => [id, `not among the ${k} the method weights most`]);
    const moved = IDS.reduce((s, id, i) => s + Math.abs((points.get(id) ?? 0) - pts[i]), 0) / (2 * total);
    return {
      method: m,
      label: label(m),
      error: null,
      recentSharpe: sharpe(book(w, DAYS - 126, DAYS)),
      moved,
      innerCorrelation: innerCorrelationOf(order.filter((i) => pts[i] > 0)),
      allocation: {
        method: m,
        weights: IDS.map((id, i) => [id, w[i]] as [string, number]).filter((_, i) => kept.has(i)),
        points: IDS.map((id, i) => [id, pts[i]] as [string, number]).filter((_, i) => kept.has(i)),
        diagnostics: { sharpe: sharpe(book(w, 0, DAYS)), fitSharpe: null, testSharpe: null, baselineTestSharpe: null, accepted: null, excluded, notes: k < N ? [`${k} of ${N} alphas allocated, as you asked`] : [], ...d },
      },
    };
  });
  const opt = results.findIndex((r) => r.method.kind === 'optimised2y');
  const od = opt >= 0 ? results[opt].allocation?.diagnostics : undefined;
  let recommended: number | null = null;
  const why: string[] = [];
  if (od?.accepted) {
    recommended = opt;
    why.push(`The two-year optimised weights kept a Sharpe of ${od.testSharpe?.toFixed(2)} on the six-month test period they were not fitted on, against ${od.baselineTestSharpe?.toFixed(2)} for equal risk.`);
  } else {
    if (od) why.push(`The two-year optimised weights reached ${od.testSharpe?.toFixed(2)} on the test period, not better than equal risk's ${od.baselineTestSharpe?.toFixed(2)}, so they are not trusted.`);
    const robust = results.map((r, i) => [r, i] as const).filter(([r]) => ['hrp', 'equalRisk', 'blend', 'osBased'].includes(r.method.kind));
    // Sharpes within 0.05 are a tie; the more diverse book (lower inner correlation) then wins.
    const TIE = 0.05;
    const best = robust.sort((a, b) => {
      const bucket = Math.round((b[0].recentSharpe ?? -Infinity) / TIE) - Math.round((a[0].recentSharpe ?? -Infinity) / TIE);
      return bucket !== 0 ? bucket : (a[0].innerCorrelation ?? 1) - (b[0].innerCorrelation ?? 1);
    })[0];
    if (best) {
      recommended = best[1];
      const top = best[0].recentSharpe ?? 0;
      const tieBroken = robust.some(([r, i]) => i !== best[1] && Math.abs((r.recentSharpe ?? -Infinity) - top) <= TIE);
      why.push(`${best[0].label} has the best Sharpe over the last six months among the methods that do not fit to past returns (${top.toFixed(2)}).`);
      if (best[0].innerCorrelation != null) {
        why.push(
          tieBroken
            ? `Its chosen alphas are the least alike of the close methods — a mean pairwise correlation of ${best[0].innerCorrelation.toFixed(2)} (lower is more diverse) — so it was preferred on a near-tie of Sharpe.`
            : `Its chosen alphas have a mean pairwise correlation of ${best[0].innerCorrelation.toFixed(2)} (lower is more diverse).`,
        );
      }
    }
  }
  why.push('Preview data: fourteen synthetic alphas. In the desktop app the allocator uses your synced daily PnL.');
  const now = new Date();
  const sunday = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate() + ((7 - now.getUTCDay()) % 7)));
  return {
    comparison: {
      scope: SCOPE,
      label: 'EQUITY·USA·1',
      alphas: liveAlphas(),
      missingPnl: [...NO_PNL, ...(o.includeSuper ? SUPERS : [])],
      results,
      recommended,
      why,
      currentTotal: [...points.values()].reduce((a, b) => a + b, 0),
      nextLock: `${sunday.toISOString().slice(0, 10)} 23:59 ET`,
    },
    explanation: null,
    explainedBy: null,
  };
}

export const DEFAULT_OSMOSIS_OPTIONS: OsmosisOptions = {
  constraints: { totalPoints: 100_000, minAlphas: 10, maxWeight: 0.3, minWeight: 0, window: 504, minInvestability: 0.4, uniqueBelow: 0.3, pruneDrawdownCorr: 0.9 },
  methods: [
    { kind: 'optimised2y', window: 504, test: 126, folds: 4 },
    { kind: 'osBased', minDays: 63 },
    { kind: 'hrp' },
    { kind: 'equalRisk' },
    { kind: 'equalWeight' },
    { kind: 'maxSharpe' },
    { kind: 'turnoverBuckets' },
    { kind: 'blend', methods: [{ kind: 'optimised2y', window: 504, test: 126, folds: 4 }, { kind: 'hrp' }, { kind: 'equalRisk' }] },
  ],
  maxChange: 0.5,
};

function liveAlphas(): OsmosisAlpha[] {
  return [
    ...IDS.map((id, i): OsmosisAlpha => ({ alphaId: id, osStart: '2025-06-01', sharpe: sharpe(PNL[i]), turnover: TURNOVER[i], investabilityRatio: 0.8, currentPoints: points.get(id) ?? null, hasPnl: true, kind: 'REGULAR' })),
    ...NO_PNL.map((id): OsmosisAlpha => ({ alphaId: id, osStart: '2026-09-14', sharpe: 1.6, turnover: 0.2, investabilityRatio: null, currentPoints: null, hasPnl: false, kind: 'REGULAR' })),
    ...SUPERS.map((id): OsmosisAlpha => ({ alphaId: id, osStart: '2026-07-01', sharpe: 2.3, turnover: 0.1, investabilityRatio: null, currentPoints: null, hasPnl: false, kind: 'SUPER' })),
  ];
}

export function previewOsmosis(gate: () => void): OsmosisApi {
  const reviewed = new Map<string, string>();
  return {
    async osmosisScopes() {
      gate();
      const n = N + NO_PNL.length + SUPERS.length;
      return [{ scope: SCOPE, label: 'EQUITY·USA·1', universes: ['TOP1000', 'TOP3000'], alphas: n, withPnl: N, currentPoints: [...points.values()].reduce((a, b) => a + b, 0), regular: N + NO_PNL.length, regularWithPnl: N, supers: SUPERS.length, superWithPnl: 0 }];
    },
    async osmosisAlphas() {
      gate();
      return liveAlphas();
    },
    async osmosisCompare(_scope, options, explain) {
      gate();
      await new Promise((r) => setTimeout(r, 400));
      const view = compare(options ?? DEFAULT_OSMOSIS_OPTIONS);
      if (explain) {
        view.explainedBy = 'rules (no API key; add one in Settings → AI & crew)';
      }
      return view;
    },
    async osmosisShadow() { return null; },
    async osmosisSavePlan(_scope, index, options) {
      gate();
      const o = options ?? DEFAULT_OSMOSIS_OPTIONS;
      const v = compare(o);
      const r = v.comparison.results[index];
      if (!r?.allocation) throw { kind: 'invalid', message: 'that method could not allocate' };
      const id = `OSP${planSeq++}`;
      plans.unshift({
        id,
        lockDate: v.comparison.nextLock,
        method: r.label,
        params: { scope: SCOPE, method: r.method, options: o },
        allocations: r.allocation.points.map(([alphaId, p]) => ({ alphaId, points: p, previous: points.get(alphaId) ?? 0 })),
        metrics: { sharpe: r.allocation.diagnostics.sharpe, testSharpe: r.allocation.diagnostics.testSharpe, recentSharpe: r.recentSharpe, moved: r.moved ?? 0, why: v.comparison.why },
        status: 'draft',
        appliedAt: null,
        createdAt: Date.now(),
        updatedAt: Date.now(),
      });
      return id;
    },
    async osmosisPlans() {
      gate();
      return plans;
    },
    async osmosisApply(planId, dryRun): Promise<OsmosisApplyReport> {
      gate();
      const p = plans.find((x) => x.id === planId);
      if (!p) throw { kind: 'store', message: 'no such plan' };
      const holding = [...points.entries()].filter(([, v]) => v > 0).sort(([a], [b]) => a.localeCompare(b));
      const changes = p.allocations.filter((a) => (points.get(a.alphaId) ?? 0) !== a.points).map((a) => [a.alphaId, points.get(a.alphaId) ?? 0, a.points] as [string, number, number]);
      const others = holding.filter(([id]) => !p.allocations.some((a) => a.alphaId === id));
      const total = p.allocations.reduce((n, a) => n + a.points, 0);
      const report: OsmosisApplyReport = { dryRun, refreshed: true, holding, changes, unchanged: p.allocations.length - changes.length, othersHolding: others, cleared: 0, set: 0, patched: 0, failed: [], substituted: [], totalAfter: total };
      report.changes.push(...others.map(([id, before]): [string, number, number] => [id, before, 0]));
      const footprint = JSON.stringify(holding);
      if (dryRun) {
        if (p.status === 'draft') {
          reviewed.set(planId, footprint);
          p.review = { completedWrites: 0, interruptedWrite: false, verified: false };
        }
        return report;
      }
      if (p.status !== 'draft') throw { kind: 'invalid', message: 'Only an open draft can be applied.' };
      if (reviewed.get(planId) !== footprint) throw { kind: 'invalid', message: 'Review the current points before applying this plan.' };
      await new Promise((r) => setTimeout(r, 600));
      const next = new Map<string, number>();
      for (const a of p.allocations) next.set(a.alphaId, a.points);
      points = next;
      report.cleared = others.length;
      report.set = changes.length - others.length;
      report.patched = report.cleared + report.set;
      report.verified = true;
      report.completedWrites = report.patched;
      for (const x of plans) if (x.status === 'applied') x.status = 'superseded';
      p.status = 'applied';
      p.appliedAt = Date.now();
      p.review = { completedWrites: report.patched, interruptedWrite: false, verified: true };
      return report;
    },
    async osmosisClear(_scope, dryRun): Promise<OsmosisApplyReport> {
      gate();
      const holding = [...points.entries()].filter(([, v]) => v > 0);
      const report: OsmosisApplyReport = { dryRun, refreshed: true, holding, changes: [], unchanged: 0, othersHolding: holding, cleared: 0, set: 0, patched: 0, failed: [], substituted: [], totalAfter: 0 };
      if (dryRun) return report;
      await new Promise((r) => setTimeout(r, 500));
      points = new Map();
      report.cleared = holding.length;
      report.patched = holding.length;
      for (const x of plans) if (x.status === 'applied') x.status = 'superseded';
      return report;
    },
    async osmosisDeletePlan(planId) {
      gate();
      const i = plans.findIndex((x) => x.id === planId && x.status !== 'applied');
      if (i < 0) throw { kind: 'store', message: 'the applied plan stays on record; apply another one first' };
      plans.splice(i, 1);
    },
  };
}
