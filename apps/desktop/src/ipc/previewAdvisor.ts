// Browser preview of the rulebook, the Setup Sheet and transfer studies. The book here is a short
// excerpt of the one the desktop app ships (TOML, with sources); the experiment's cells "finish" a
// few seconds after they are queued with made-up Sharpe ratios.

import type { Api, Basis, Experiment, ExperimentCell, ExperimentDecision, FieldMatrix, FieldSet, RuleEdit, Rulebook, RulebookView, SetupSheet, SheetRow, StaleView, TransferStudy } from './types';
import { PREVIEW_DATASETS } from './previewIntel';

type AdvisorApi = Pick<Api, 'rulebookView' | 'ruleEdit' | 'rulebookExport' | 'setupSheet' | 'advisorRun' | 'advisorReport' | 'transferStudy' | 'fieldMatrix' | 'fieldSets'>;

const SHIPPED: Rulebook = {
  version: '2026.10.1',
  thresholds: [
    { id: 'sharpe.d1', check: 'LOW_SHARPE', op: '>=', value: 1.25, regions: [], delay: 1, consultant: null, source: 'BRAIN: In-sample tests', note: 'Regular users, delay 1.' },
    { id: 'sharpe.d0', check: 'LOW_SHARPE', op: '>=', value: 2.0, regions: [], delay: 0, consultant: null, source: 'BRAIN: In-sample tests', note: 'Regular users, delay 0.' },
    { id: 'sharpe.d1.consultant', check: 'LOW_SHARPE', op: '>=', value: 1.58, regions: [], delay: 1, consultant: true, source: 'BRAIN: Consultant Submission Tests', note: 'Written as 1.58 in one place and 1.59 in the IS-ladder table.' },
    { id: 'fitness.d1', check: 'LOW_FITNESS', op: '>=', value: 1.0, regions: [], delay: 1, consultant: null, source: 'BRAIN: In-sample tests', note: null },
    { id: 'turnover.max', check: 'HIGH_TURNOVER', op: '<', value: 0.7, regions: [], delay: null, consultant: null, source: 'BRAIN: In-sample tests', note: null },
    { id: 'turnover.min', check: 'LOW_TURNOVER', op: '>', value: 0.01, regions: [], delay: null, consultant: null, source: 'BRAIN: In-sample tests', note: null },
    { id: 'turnover.ind', check: 'HIGH_TURNOVER', op: '<=', value: 0.4, regions: ['IND'], delay: null, consultant: null, source: 'BRAIN: India region', note: 'India caps turnover at 40%.' },
    { id: 'weight.max', check: 'CONCENTRATED_WEIGHT', op: '<=', value: 0.1, regions: [], delay: null, consultant: null, source: 'BRAIN: In-sample tests', note: null },
    { id: 'self_correlation.max', check: 'SELF_CORRELATION', op: '<', value: 0.7, regions: [], delay: null, consultant: null, source: 'BRAIN: Self-correlation', note: 'Or a Sharpe at least 10% above every alpha it correlates with.' },
  ],
  rules: [
    { id: 'max_trade.asia', regions: ['ASI', 'JPN', 'HKG', 'KOR', 'TWN'], setting: 'maxTrade', require: 'ON', text: 'Max Trade must be on in this region.', source: 'BRAIN: Asia regions' },
    { id: 'glb.d1_only', regions: ['GLB'], setting: 'delay', require: 1, text: 'GLB runs at delay 1 only.', source: 'BRAIN: Global region' },
    { id: 'vector.reducer', regions: [], setting: 'code', require: null, text: 'Vector fields go through a vec_* reducer: vec_count for intensity, vec_avg for tone.', source: 'BRAIN: Vector data fields' },
  ],
  priors: [
    { category: 'fundamental', neutralization: ['INDUSTRY'], reason: 'Accounting numbers compare best within an industry.', source: 'BRAIN: Neutralization' },
    { category: 'analyst', neutralization: ['INDUSTRY'], reason: 'Analysts cover industries; their revisions move together within one.', source: 'BRAIN: Neutralization' },
    { category: 'news', neutralization: ['SUBINDUSTRY', 'INDUSTRY'], reason: 'News is specific; compare within the closest peers.', source: 'BRAIN: Neutralization' },
    { category: 'option', neutralization: ['SECTOR', 'MARKET'], reason: 'Option surfaces are priced sector by sector.', source: 'BRAIN: Option datasets' },
    { category: 'pv', neutralization: ['MARKET', 'SECTOR'], reason: 'Price and volume signals are broad; industry or subindustry often hurt.', source: 'BRAIN: Neutralization' },
  ],
  settings: [
    { setting: 'truncation', value: 0.08, low: 0.05, high: 0.1, reason: 'The recommended range is 0.05 to 0.10.', source: 'BRAIN: Simulation settings' },
    { setting: 'nanHandling', value: 'OFF', low: null, high: null, reason: 'Avoids ambiguous zeros with ts_zscore and ts_rank.', source: 'BRAIN: Simulation settings' },
    { setting: 'pasteurization', value: 'ON', low: null, high: null, reason: 'The default; switch it off only with deliberate pasteurize() use.', source: 'BRAIN: Simulation settings' },
    { setting: 'unitHandling', value: 'VERIFY', low: null, high: null, reason: 'Flags arithmetic across incompatible units.', source: 'BRAIN: Simulation settings' },
  ],
  notes: [
    { regions: ['EUR', 'ASI', 'GLB', 'AMR'], text: 'Multi-country region: neutralize by country first, then group_cartesian_product(country, industry) in code.', source: 'BRAIN: Multi-country regions' },
    { regions: ['KOR', 'HKG'], text: 'Keep turnover below 30%.', source: 'BRAIN: Asia regions' },
  ],
  ladder: { fail: 0, pass: [], lowTurnoverFactor: 1, lowTurnoverBelow: 0, source: 'BRAIN: IS ladder', note: "Not set by default: BRAIN's ladder table differs by user type." },
};

/** What BRAIN's checks reported in the preview: the 1.59 the docs also mention. */
const OBSERVED = [{ region: 'USA', delay: 1, check: 'LOW_SHARPE', limit: 1.59, alphas: 12, latest: Date.now() - 3_600_000 }];

const LADDER = ['MARKET', 'SECTOR', 'INDUSTRY', 'SUBINDUSTRY'];

function hash(s: string): number {
  let h = 2166136261;
  for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
  return h;
}

export function previewAdvisor(gate: () => void) {
  const edits: RuleEdit[] = [];
  const runs = new Map<string, number>();
  let seq = 0;

  function book(): { book: Rulebook; inForce: RuleEdit[] } {
    const b: Rulebook = JSON.parse(JSON.stringify(SHIPPED));
    const latest = new Map<string, RuleEdit>();
    for (const e of edits) latest.set(e.ruleId, e);
    const inForce = [...latest.values()].filter((e) => e.value !== null);
    for (const e of inForce) apply(b, e.ruleId, e.value);
    return { book: b, inForce };
  }

  function apply(b: Rulebook, id: string, value: unknown) {
    if (id.startsWith('setting:')) {
      const s = b.settings.find((x) => x.setting === id.slice(8));
      if (!s) throw { kind: 'invalid', message: `no rule ${id}` };
      s.value = value;
    } else if (id.startsWith('prior:')) {
      if (!Array.isArray(value)) throw { kind: 'invalid', message: `${id}: give a list of neutralizations` };
      const p = b.priors.find((x) => x.category === id.slice(6));
      if (p) p.neutralization = value as string[];
      else b.priors.push({ category: id.slice(6), neutralization: value as string[], reason: 'Your own prior.', source: 'You' });
    } else {
      const t = b.thresholds.find((x) => x.id === id);
      if (!t) throw { kind: 'invalid', message: `no rule ${id}` };
      if (typeof value !== 'number' || !Number.isFinite(value)) throw { kind: 'invalid', message: `${id}: give a number` };
      t.value = value;
    }
  }

  function view(): RulebookView {
    const { book: b, inForce } = book();
    const stale: StaleView[] = [];
    for (const o of OBSERVED) {
      const candidates = b.thresholds.filter((t) => t.check === o.check && (!t.regions.length || t.regions.includes(o.region)) && (t.delay == null || t.delay === o.delay) && (t.consultant == null || t.consultant));
      const t = candidates.sort((x, y) => Number(y.consultant != null) - Number(x.consultant != null) + (Number(y.regions.length > 0) - Number(x.regions.length > 0)) * 2)[0];
      if (t && Math.abs(t.value - o.limit) > 1e-6) stale.push({ id: t.id, check: t.check, rulebook: t.value, brain: o.limit, region: o.region, delay: o.delay, alphas: o.alphas, latest: o.latest });
    }
    return { book: b, edits: inForce, skipped: [], stale };
  }

  function sheet(dataset: string, scope: string): SetupSheet {
    const d = PREVIEW_DATASETS.find((x) => x.id === dataset);
    if (!d) throw { kind: 'notFound', message: `dataset ${dataset}` };
    const [, region, , universe] = scope.split('·');
    const b = book().book;
    const prior = b.priors.find((p) => p.category === d.category);
    const multi = ['EUR', 'ASI', 'GLB', 'AMR'].includes(region);
    const rows: SheetRow[] = [];
    const cov = d.scopes.find((s) => s.scope === scope)?.coverage ?? null;
    rows.push({ setting: 'universe', label: 'Universe', value: `${universe}${universe === 'TOP3000' ? ' (verify on TOP1000)' : ''}`, apply: universe, basis: cov != null ? ['PRIOR', 'DATA'] : ['PRIOR'], confidence: cov != null ? 'medium' : 'low', reason: cov != null ? `Coverage is ${Math.round(cov * 100)}% in ${universe}, the largest universe offered with at least 70%.` : `${universe} is the largest universe offered here.`, alternatives: ['TOP1000', 'TOP500'] });

    const rungs = [...(prior?.neutralization ?? [])];
    for (const n of LADDER) if (rungs.length < 4 && !rungs.includes(n)) rungs.push(n);
    const cells: ExperimentCell[] = [];
    const now = Date.now();
    for (const n of rungs)
      for (const signal of ['level', 'change'] as const) {
        const key = `${dataset}|${scope}|${n}|${signal}`;
        const at = runs.get(key);
        const state = at == null ? null : now - at > 3000 ? 'done' : now - at > 600 ? 'running' : 'queued';
        const base = n === rungs[0] ? 1.1 : 0.7 + (hash(key) % 50) / 100;
        cells.push({ signal, neutralization: n, expression: signal === 'level' ? `rank(ts_backfill(${d.fields[0].id}, 5))` : `ts_zscore(ts_backfill(${d.fields[0].id}, 5), 21)`, requestHash: key, state, alphaId: state === 'done' ? `PRVADV${hash(key) % 10000}` : null, sharpe: state === 'done' ? base * (signal === 'level' ? 1 : 0.85) : null });
      }
    let decision: ExperimentDecision | null = null;
    if (cells.every((c) => c.sharpe != null)) {
      const score = (n: string) => Math.min(...cells.filter((c) => c.neutralization === n).map((c) => Math.abs(c.sharpe!)));
      const best = rungs.reduce((a, x) => (score(x) > score(a) ? x : a));
      const se = Math.sqrt((2 * (1 - 0.8)) / 5);
      const moved = best !== rungs[0] && ['level', 'change'].every((sg) => Math.abs(cells.find((c) => c.neutralization === best && c.signal === sg)!.sharpe!) - Math.abs(cells.find((c) => c.neutralization === rungs[0] && c.signal === sg)!.sharpe!) > se);
      decision = moved
        ? { choice: best, moved, reason: `${best} beat the prior ${rungs[0]} by more than one standard error (${se.toFixed(2)}) on both base signals.`, standardError: se, errorBasis: 'assumed: five years of daily PnL, correlation 0.8 between rungs' }
        : { choice: rungs[0], moved, reason: best === rungs[0] ? `${rungs[0]}, the prior, also scored best (${score(rungs[0]).toFixed(2)} on its weaker signal).` : `${best} scored ${score(best).toFixed(2)} against ${score(rungs[0]).toFixed(2)}: within one standard error, keep the prior.`, standardError: se, errorBasis: 'assumed: five years of daily PnL, correlation 0.8 between rungs' };
    }
    const experiment: Experiment = { field: d.fields[0].id, universe, rule: 'Score each neutralization by its weaker signal; leave the prior only if the winner beats it by more than one standard error on both signals.', neutralizations: rungs, prior: rungs[0] ?? null, cells, cost: cells.filter((c) => c.state == null).length, decision };
    const neutral = multi ? 'COUNTRY' : decision?.moved ? decision.choice : (rungs[0] ?? 'INDUSTRY');
    const nBasis: Basis[] = multi ? ['PRIOR'] : decision?.moved ? ['TESTED'] : decision ? ['PRIOR', 'TESTED'] : ['PRIOR'];
    rows.push({ setting: 'neutralization', label: 'Neutralization', value: neutral, apply: neutral, basis: nBasis, confidence: nBasis.length > 1 || nBasis[0] === 'TESTED' ? 'medium' : 'low', reason: multi ? 'Multi-country region: neutralize by country, then group_cartesian_product(country, industry) in code.' : decision ? decision.reason : (prior?.reason ?? 'No documented prior for this category; the experiment can decide.'), alternatives: rungs.filter((r) => r !== neutral) });
    const fast = ['pv', 'news', 'option', 'sentiment'].includes(d.category);
    rows.push({ setting: 'decay', label: 'Decay', value: fast ? '2–8' : '0–2', apply: fast ? 4 : 0, basis: ['PRIOR'], confidence: 'low', reason: fast ? 'Fast data trades a lot; a small decay smooths turnover.' : 'Slow data barely trades; decay adds lag for no gain.', alternatives: [] });
    for (const s of b.settings) rows.push({ setting: s.setting, label: s.setting === 'truncation' ? 'Truncation' : s.setting === 'nanHandling' ? 'NaN handling' : s.setting === 'pasteurization' ? 'Pasteurization' : 'Unit handling', value: String(s.value), apply: s.value, basis: ['PRIOR'], confidence: 'low', reason: s.reason, alternatives: [] });
    const freq = d.category === 'fundamental' ? 'quarterly' : d.category === 'analyst' ? 'monthly' : 'daily';
    const [bf, w] = freq === 'quarterly' ? [90, 252] : freq === 'monthly' ? [44, 126] : [5, 21];
    rows.push({ setting: 'backfill', label: 'Backfill', value: `ts_backfill(x, ${bf})`, apply: null, basis: ['PRIOR'], confidence: 'low', reason: `Assumed ${freq} for ${d.category} data; a quick dossier (2 simulations) measures it.`, alternatives: [] });
    rows.push({ setting: 'windows', label: 'Change windows', value: `${w} or longer`, apply: null, basis: ['PRIOR'], confidence: 'low', reason: `Windows shorter than the update interval mostly measure a value that has not changed (${freq}).`, alternatives: [] });
    const rules = b.rules.filter((r) => !r.regions.length || r.regions.includes(region)).filter((r) => r.id !== 'vector.reducer' || d.fields.some((f) => f.kind === 'VECTOR'));
    for (const r of rules) if (r.require != null) rows.push({ setting: r.setting, label: r.setting === 'maxTrade' ? 'Max Trade' : 'Delay', value: String(r.require), apply: r.require, basis: ['RULE'], confidence: 'high', reason: r.text, alternatives: [] });
    return {
      dataset,
      name: d.name,
      category: d.category,
      scope,
      rows,
      dontTune: ['decay (set it for turnover, not for Sharpe)', 'truncation (anything in 0.05–0.1 is fine)', ...(decision && !decision.moved ? ['neutralization (the tested rungs do not differ beyond noise)'] : [])],
      rules: rules.map((r) => `${r.text} (${r.source})`),
      notes: b.notes.filter((n) => n.regions.includes(region)).map((n) => n.text),
      yours: [`No alpha of yours in ${d.category} has out-of-sample data yet (preview).`],
      experiment,
      frequency: null,
    };
  }

  const api: AdvisorApi = {
    async rulebookView() {
      gate();
      return view();
    },
    async ruleEdit(id, value, reason) {
      gate();
      if (value !== null) apply(book().book, id, value);
      edits.push({ id: `EDIT${seq++}`, ruleId: id, value, reason: reason.trim(), at: Date.now() });
      return view();
    },
    async rulebookExport() {
      gate();
      const b = book().book;
      return [`version = "${b.version}"`, '', ...b.thresholds.map((t) => `[[threshold]]\nid = "${t.id}"\ncheck = "${t.check}"\nop = "${t.op}"\nvalue = ${t.value}\nsource = "${t.source}"\n`)].join('\n');
    },
    async setupSheet(dataset, scope) {
      gate();
      return sheet(dataset, scope);
    },
    async advisorRun(dataset, scope) {
      gate();
      const s = sheet(dataset, scope);
      for (const c of s.experiment?.cells ?? []) if (c.state == null) runs.set(c.requestHash, Date.now());
      return sheet(dataset, scope);
    },
    async advisorReport() {
      gate();
      return { matching: 4, other: 2, matchingRetention: 0.71, otherRetention: 0.48, note: '6 alpha(s) with out-of-sample data so far; the comparison means little below 10.' };
    },
    async fieldMatrix(scopes, minimum, query, coverage, offset) {
      gate();
      const rows = new Map<string, FieldMatrix['rows'][number]['markets']>();
      const needle = query.trim().toLowerCase();
      scopes.forEach((scope, index) => {
        const label = [scope.instrumentType, scope.region, scope.delay, scope.universe].join('·');
        for (const d of PREVIEW_DATASETS) {
          const market = d.scopes.find((s) => s.scope === label);
          if (!market) continue;
          for (const f of d.fields) {
            if (f.coverage < coverage || ![f.id, d.id, f.description].some((s) => s?.toLowerCase().includes(needle))) continue;
            const cells = rows.get(f.id) ?? Array(scopes.length).fill(null);
            cells[index] = { ...f, datasetId: d.id, dateCoverage: null, valueScore: market.valueScore };
            rows.set(f.id, cells);
          }
        }
      });
      const matched = [...rows].filter(([, cells]) => cells.filter(Boolean).length >= minimum)
        .sort(([a], [b]) => a.localeCompare(b));
      return { total: matched.length, rows: matched.slice(offset, offset + 60).map(([id, markets]) => ({ id, markets })) };
    },
    async fieldSets(edit) {
      gate();
      const key = 'pw.preview.fieldSets';
      const stored = JSON.parse(localStorage.getItem(key) ?? '[]') as FieldSet[];
      if (!edit) return stored;
      const [name, set] = edit;
      const next = stored.filter((saved) => saved.name.toLowerCase() !== name.toLowerCase());
      if (set) next.push(set);
      next.sort((a, b) => a.name.localeCompare(b.name));
      localStorage.setItem(key, JSON.stringify(next));
      return next;
    },
    async transferStudy(from, to): Promise<TransferStudy> {
      gate();
      const fieldsIn = (scope: string) => new Map(PREVIEW_DATASETS.filter((d) => d.scopes.some((s) => s.scope === scope)).flatMap((d) => d.fields.map((f) => [f.id, d.id] as const)));
      const a = fieldsIn(from);
      const b = fieldsIn(to);
      const per = new Map<string, { datasetId: string; both: number; onlyFrom: number; onlyTo: number; shared: string[] }>();
      const get = (d: string) => per.get(d) ?? per.set(d, { datasetId: d, both: 0, onlyFrom: 0, onlyTo: 0, shared: [] }).get(d)!;
      for (const [id, d] of a) {
        const t = get(d);
        if (b.has(id)) {
          t.both++;
          t.shared.push(id);
        } else t.onlyFrom++;
      }
      for (const [id, d] of b) if (!a.has(id)) get(d).onlyTo++;
      const datasets = [...per.values()].sort((x, y) => y.both - x.both);
      return { from, to, both: datasets.reduce((n, d) => n + d.both, 0), onlyFrom: datasets.reduce((n, d) => n + d.onlyFrom, 0), onlyTo: datasets.reduce((n, d) => n + d.onlyTo, 0), datasets, portableAlphas: datasets.some((d) => d.datasetId === 'pv1' && d.both) ? ['PRV00000', 'PRV00002'] : [] };
    },
  };
  return api;
}
