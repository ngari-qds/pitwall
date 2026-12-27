// Browser preview of the strategy tools: a made-up pool of 24 alphas in five families, its
// correlation clusters, pyramids with this quarter's counts, the Genius figures, and combos.
// The desktop app computes all of this from your synced alphas and their daily PnL.

import type { AlphaControl, ControlSignal, ControlStatus, WeekPoint, CoverageCell, Api, ComboLab, ComboResult, PoolAlpha, PoolMap, StrategyOverview } from './types';
import { previewAccountFetchedAt } from './previewData';

type StrategyApi = Pick<Api, 'strategyPoolMap' | 'strategyOverview' | 'strategyComboLab' | 'coverageMap' | 'freeFields' | 'learnings' | 'processControl'>;

const FAMILIES: { cats: string[]; size: number; rho: number }[] = [
  { cats: ['pv'], size: 7, rho: 0.72 },
  { cats: ['fundamental'], size: 5, rho: 0.58 },
  { cats: ['analyst'], size: 4, rho: 0.55 },
  { cats: ['pv', 'news'], size: 2, rho: 0.35 },
  { cats: ['model'], size: 1, rho: 1 },
  { cats: ['sentiment'], size: 1, rho: 1 },
  { cats: ['fundamental', 'analyst'], size: 1, rho: 1 },
  { cats: ['option'], size: 1, rho: 1 },
  { cats: ['risk'], size: 2, rho: 0.2 },
];

const noise = (i: number, j: number) => {
  const x = Math.sin((i + 1) * 12.9898 + (j + 1) * 78.233) * 43758.5453;
  return x - Math.floor(x) - 0.5;
};

function pool(): { alphas: PoolAlpha[]; family: number[] } {
  const alphas: PoolAlpha[] = [];
  const family: number[] = [];
  let k = 0;
  FAMILIES.forEach((f, fi) => {
    for (let m = 0; m < f.size; m++) {
      alphas.push({ alphaId: `A${String(1000 + k * 37).padStart(4, '0')}`, region: 'USA', delay: 1, universe: k % 3 ? 'TOP3000' : 'TOP1000', sharpe: Number((2.1 - k * 0.045).toFixed(2)), categories: f.cats, cluster: 0 });
      family.push(fi);
      k += 1;
    }
  });
  return { alphas, family };
}

function poolMap(threshold: number): PoolMap {
  const { alphas, family } = pool();
  const n = alphas.length;
  const rho = (i: number, j: number) => (i === j ? 1 : family[i] === family[j] ? FAMILIES[family[i]].rho + 0.08 * noise(i, j) : 0.12 + 0.18 * noise(Math.min(i, j), Math.max(i, j)));
  // Families whose correlation clears the threshold form clusters; the rest stand alone.
  const groups: number[][] = [];
  FAMILIES.forEach((f, fi) => {
    const members = family.map((x, i) => (x === fi ? i : -1)).filter((i) => i >= 0);
    if (f.rho >= threshold) groups.push(members);
    else members.forEach((m) => groups.push([m]));
  });
  groups.sort((a, b) => b.length - a.length);
  const order = groups.flat();
  groups.forEach((g, ci) => g.forEach((i) => (alphas[i].cluster = ci)));
  const matrix = order.flatMap((i) => order.map((j) => Number(rho(Math.min(i, j), Math.max(i, j)).toFixed(3))));
  const clusters = groups.map((g) => {
    const cats = new Map<string, number>();
    g.forEach((i) => alphas[i].categories.forEach((c) => cats.set(c, (cats.get(c) ?? 0) + 1)));
    const pairs = g.flatMap((i, x) => g.slice(x + 1).map((j) => rho(Math.min(i, j), Math.max(i, j))));
    return {
      members: g.map((i) => alphas[i].alphaId),
      meanCorrelation: pairs.length ? Number((pairs.reduce((a, b) => a + b, 0) / pairs.length).toFixed(3)) : 1,
      categories: [...cats.entries()].sort((a, b) => b[1] - a[1]).slice(0, 3) as [string, number][],
      crowded: g.length >= 3,
    };
  });
  const crowded = clusters.filter((c) => c.crowded).reduce((a, c) => a + c.members.length, 0);
  return {
    alphas: order.map((i) => alphas[i]),
    matrix,
    clusters,
    threshold,
    withoutPnl: ['A1999', 'A2036'],
    leftOut: 0,
    meanAbsCorrelation: 0.27,
    crowdedShare: crowded / n,
  };
}

const CATEGORIES = ['analyst', 'fundamental', 'model', 'news', 'option', 'pv', 'risk', 'sentiment'];
const ROWS: [string, number][] = [
  ['USA', 1],
  ['USA', 0],
  ['EUR', 1],
  ['ASI', 1],
];

// BRAIN's multipliers in the preview account (by region · delay · category).
const MULTIPLIER: Record<string, number> = { USA1pv: 1.0, USA1fundamental: 1.1, USA1analyst: 1.3, USA1news: 1.4, USA1model: 1.5, USA1sentiment: 1.6, USA1option: 1.8, USA1risk: 1.7, USA0pv: 1.2, USA0fundamental: 1.6, EUR1pv: 1.2, EUR1fundamental: 1.3, EUR1analyst: 1.6, EUR1model: 1.8, ASI1pv: 1.4, ASI1fundamental: 1.7 };
const LABELS: Record<string, string> = { analyst: 'Analyst', fundamental: 'Fundamental', model: 'Model', news: 'News', option: 'Option', pv: 'Price Volume', risk: 'Risk', sentiment: 'Sentiment' };

function overview(): StrategyOverview {
  const fetchedAt = previewAccountFetchedAt();
  const live: Record<string, number> = { 'USA1pv': 9, 'USA1fundamental': 6, 'USA1analyst': 5, 'USA1news': 2, 'USA1model': 1, 'USA1sentiment': 1, 'USA1option': 1, 'USA1risk': 2, 'EUR1pv': 3, 'EUR1fundamental': 1, 'ASI1pv': 1 };
  // BRAIN's own count once fetched; before that, what the fetched alphas show.
  const quarter: Record<string, number> = fetchedAt
    ? { 'USA1pv': 5, 'USA1fundamental': 3, 'USA1analyst': 3, 'USA1news': 2, 'USA1model': 1, 'EUR1pv': 3, 'EUR1fundamental': 2, 'ASI1pv': 1, 'USA0pv': 1 }
    : { 'USA1pv': 4, 'USA1fundamental': 3, 'USA1analyst': 2, 'USA1news': 1, 'EUR1pv': 2, 'ASI1pv': 1 };
  const keys = fetchedAt ? Object.keys(MULTIPLIER) : ROWS.flatMap(([r, d]) => CATEGORIES.filter((c) => !(r === 'ASI' && c === 'option')).map((c) => `${r}${d}${c}`));
  const split = (k: string) => {
    const m = /^([A-Z]+)(\d)(.+)$/.exec(k)!;
    return { region: m[1], delay: Number(m[2]), category: m[3] };
  };
  const cells = keys.map((k) => ({ ...split(k), live: live[k] ?? 0, thisQuarter: quarter[k] ?? 0, offered: true, multiplier: fetchedAt ? MULTIPLIER[k] : null }));
  const rows = [...new Map(cells.map((c) => [`${c.region}${c.delay}`, [c.region, c.delay] as [string, number]])).values()];
  const categories = [...new Set(cells.map((c) => c.category))].sort();
  return {
    grid: { quarter: '2026Q4', rows, categories, labels: fetchedAt ? LABELS : {}, cells, source: fetchedAt ? 'brain' : 'alphas', fetchedAt },
    genius: {
      quarter: '2026Q4',
      signals: fetchedAt ? 21 : 13,
      signalsFromBrain: !!fetchedAt,
      pyramids: cells.filter((c) => c.thisQuarter > 0).length,
      pyramidsFromBrain: !!fetchedAt,
      avgOperators: 56 / 13,
      avgFields: 24 / 13,
      operatorsSum: 56,
      operatorsOver: 13,
      fieldsSum: 24,
      counted: 13,
      operatorsFromBrain: 13,
      regularSubmissions: 13,
      totalOperators: 21,
      totalFields: 17,
      streak: fetchedAt ? 214 : null,
      streakAtLeast: false,
      longestStreak: fetchedAt ? 214 : null,
      simulationsToday: fetchedAt ? 612 : null,
      geniusLevel: fetchedAt ? 'EXPERT' : null,
      live: 32,
      fetchedAt,
    },
    threshold: 3,
    complete: cells.filter((c) => c.thisQuarter >= 3).length,
    started: cells.filter((c) => c.thisQuarter > 0 && c.thisQuarter < 3).length,
    gaps: cells
      .filter((c) => c.offered && c.live === 0 && c.thisQuarter === 0)
      .sort((a, b) => (b.multiplier ?? 0) - (a.multiplier ?? 0) || (a.region === 'USA' ? 1 : 0) - (b.region === 'USA' ? 1 : 0))
      .slice(0, 20)
      .map(({ region, delay, category, multiplier }) => ({ region, delay, category, multiplier })),
  };
}

function comboLab(category: string | null | undefined, top: number, osOnly: boolean, window: number): ComboLab {
  const { alphas } = pool();
  const members = alphas.filter((a) => !category || a.categories.includes(category)).slice(0, Math.max(2, top));
  const best = Math.max(...members.map((m) => m.sharpe ?? 0));
  const spread = new Set(members.map((m) => m.categories[0])).size;
  const lift = Math.min(0.9, 0.12 * spread) * (osOnly ? 0.8 : 1);
  const w = (f: (i: number) => number) => {
    const raw = members.map((_, i) => f(i));
    const s = raw.reduce((a, b) => a + b, 0);
    return members.map((m, i) => [m.alphaId, raw[i] / s] as [string, number]);
  };
  const raw: ComboResult[] = [
    { method: 'correlationPenalised', label: 'Correlation-penalised', weights: w((i) => (members[i].sharpe ?? 1) / (1 + (members[i].categories[0] === 'pv' ? 0.7 : 0.2))), sharpe: best + lift + 0.18, drawdown: 0.041, days: window, bestSingle: best },
    { method: 'hrp', label: 'Hierarchical risk parity', weights: w((i) => 1 / (1 + (i % 4))), sharpe: best + lift + 0.11, drawdown: 0.036, days: window, bestSingle: best },
    { method: 'irWeighted', label: 'Sharpe-weighted', weights: w((i) => members[i].sharpe ?? 1), sharpe: best + lift + 0.04, drawdown: 0.047, days: window, bestSingle: best },
    { method: 'equalWeight', label: 'Equal weight', weights: w(() => 1), sharpe: best + lift, drawdown: 0.052, days: window, bestSingle: best },
  ];
  const combos = raw.map((c) => ({ ...c, sharpe: Number(c.sharpe.toFixed(2)) }));
  return { members: members.map((m) => ({ alphaId: m.alphaId, sharpe: m.sharpe, categories: m.categories })), missingPnl: [], combos, window, osOnly };
}

export function previewStrategy(gate: () => void): StrategyApi {
  return {
    async strategyPoolMap(options) {
      gate();
      return poolMap(options?.threshold ?? 0.5);
    },
    async strategyOverview() {
      gate();
      return overview();
    },
    async coverageMap(days) {
      gate();
      const o = overview();
      const window = days ?? 90;
      // Research in the window, as the preview's simulations would place it.
      const sims: Record<string, number> = { USA1pv: 410, USA1fundamental: 260, USA1analyst: 140, USA1news: 35, USA1model: 12, USA1sentiment: 8, EUR1pv: 90, EUR1fundamental: 22, ASI1pv: 6 };
      const scale = Math.min(1, window / 90);
      const cells = o.grid.cells.map((c) => {
        const simulated = Math.round((sims[`${c.region}${c.delay}${c.category}`] ?? 0) * scale);
        const good = Math.round(simulated * 0.04);
        const state: CoverageCell['state'] = c.thisQuarter >= 3 ? 'active' : c.offered && c.thisQuarter === 0 && simulated < 20 ? 'gap' : simulated || c.live || c.thisQuarter ? 'worked' : 'quiet';
        return { region: c.region, delay: c.delay, category: c.category, simulated, good, live: c.live, thisQuarter: c.thisQuarter, multiplier: c.multiplier, offered: c.offered, state };
      });
      const total = cells.reduce((n, c) => n + c.simulated, 0);
      return { quarter: o.grid.quarter, days: window, rows: o.grid.rows, categories: o.grid.categories, labels: o.grid.labels, cells, simulations: Math.round(total * 1.1), placed: total };
    },
    async freeFields(scope) {
      gate();
      return {
        scope: `${scope.instrumentType}·${scope.region}·${scope.delay}`,
        total: 3,
        byDataset: [
          { dataset: 'analyst4', name: 'Analyst estimates', fields: [
            { id: 'anl4_eps_rev', kind: 'MATRIX', coverage: 0.88, valueScore: 1.4 },
            { id: 'anl4_target', kind: 'MATRIX', coverage: 0.72, valueScore: 1.4 },
          ] },
          { dataset: 'news12', name: 'News volume', fields: [
            { id: 'nws12_buzz', kind: 'MATRIX', coverage: 0.61, valueScore: 0.9 },
          ] },
        ],
        pv1Support: ['open', 'close', 'high', 'low', 'volume', 'vwap', 'returns'],
      };
    },
    async learnings(region, days) {
      gate();
      const wins = [
        { region: region ?? 'USA', category: 'analyst', fromOp: 'ts_mean', toOp: 'ts_rank', metric: 'sharpe', wins: 7, trials: 9, avgGain: 0.21 },
        { region: region ?? 'USA', category: 'pv', fromOp: 'rank', toOp: 'zscore', metric: 'fitness', wins: 5, trials: 8, avgGain: 0.13 },
        { region: region ?? 'USA', category: 'fundamental', fromOp: '(added)', toOp: 'ts_mean', metric: 'turnover', wins: 4, trials: 6, avgGain: 0.08 },
      ];
      const harms = [
        { region: region ?? 'USA', category: 'pv', fromOp: 'ts_rank', toOp: 'ts_zscore', metric: 'sharpe', wins: 5, trials: 7, avgGain: 0.17 },
        { region: region ?? 'USA', category: 'sentiment', fromOp: '(added)', toOp: 'winsorize', metric: 'returns', wins: 4, trials: 5, avgGain: 0.06 },
      ];
      return { region: region ?? null, days: days ?? 180, pairs: 46, wins, harms };
    },
    async processControl(alphaId) {
      gate();
      const all = previewControl();
      return { alphas: alphaId ? all.filter((a) => a.alphaId === alphaId) : all, withoutPnl: [] };
    },
    async strategyComboLab(req) {
      gate();
      await new Promise((r) => setTimeout(r, 300));
      return comboLab(req.category, req.top ?? 20, !!req.osOnly, req.window ?? 504);
    },
  };
}

/** The preview's live alphas on control charts: one steady, one drifting, one that lost its edge. */
function previewControl(): AlphaControl[] {
  const base = 20_000;
  const make = (id: string, region: string, shift: number, wobble: number): AlphaControl => {
    const points: WeekPoint[] = [];
    const mu = 500;
    const sd = 900;
    let z = mu;
    let c = 0;
    for (let w = 0; w < 104; w++) {
      const n = Math.sin(w * 1.7 + id.length) * 0.9 + Math.sin(w * 0.37 + 2) * 0.6 + Math.sin(w * 2.9) * 0.4;
      const os = w >= 70;
      const pnl = mu + sd * n * (os ? wobble : 1) - (os ? shift * sd * Math.min(1, (w - 70) / 8) : 0);
      let ewma = null;
      let ewmaLcl = null;
      let cusum = null;
      if (os) {
        const i = w - 69;
        z = 0.2 * pnl + 0.8 * z;
        c = Math.max(0, c + (mu - 0.5 * sd) - pnl);
        ewma = z;
        ewmaLcl = mu - 3 * sd * Math.sqrt((0.2 / 1.8) * (1 - 0.8 ** (2 * i)));
        cusum = c;
      }
      points.push({ week: base + w * 7, pnl, days: 5, baseline: !os, ewma, ewmaLcl, cusum });
    }
    const last = points[points.length - 1];
    const signals: ControlSignal[] = [];
    if ((last.cusum ?? 0) > 4 * sd) signals.push({ rule: 'cusum', week: points.find((p) => (p.cusum ?? 0) > 4 * sd)?.week ?? last.week, current: true, message: 'The lower CUSUM crossed its limit: a sustained fall of about one standard deviation a week.' });
    if ((last.ewma ?? mu) < (last.ewmaLcl ?? -Infinity)) signals.push({ rule: 'ewma', week: last.week - 21, current: true, message: 'The EWMA of weekly PnL is below its lower limit: a drift down from the in-sample level.' });
    if (wobble > 1.5) signals.push({ rule: 'volatility', week: last.week - 14, current: true, message: 'A week rose above the upper 3σ limit: the spread has changed, even if the mean has not.' });
    const status: ControlStatus = signals.some((s) => s.rule === 'cusum' || s.rule === 'ewma') ? 'outOfControl' : signals.length ? 'watch' : 'inControl';
    return { alphaId: id, region, delay: 1, universe: 'TOP3000', name: null, dateSubmitted: new Date((base + 70 * 7) * 86_400_000).toISOString().slice(0, 10), chart: { status, points, center: mu, sigma: sd, cusumLimit: 4 * sd, signals, isSharpe: 2.1, osSharpe: shift > 0.5 ? 0.3 : wobble > 1.5 ? 1.1 : 1.9, baselineWeeks: 70, osWeeks: 34 } };
  };
  return [make('PRVDECAY01', 'USA', 1.2, 1), make('PRVWIDE002', 'EUR', 0, 1.9), make('PRVSTEADY3', 'USA', 0, 1)];
}
