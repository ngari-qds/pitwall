// Browser preview of data intelligence: a small made-up catalog with datasets, fields, families,
// a week of changes, a decommission watch, and field dossiers whose probes "finish" a few seconds
// after they are queued. The desktop app reads all of it from the local warehouse and BRAIN.

import type { FieldCadence, FieldKindOfData, Api, CatalogChange, DatasetCard, DatasetField, DatasetPage, DatasetScope, Dossier, FieldFamily, Probe, ProbeResult, Usage } from './types';

/** Your (and the AI's) corrections of field profiles in the preview. */
const profileOverrides = new Map<string, { kind?: FieldKindOfData; cadence?: FieldCadence; source: 'you' | 'ai' }>();

type IntelApi = Pick<Api, 'datasetsOverview' | 'datasetPage' | 'fieldProfiles' | 'fieldProfileSet' | 'fieldProfilesClassify' | 'catalogChanges' | 'decommissionWatch' | 'fieldDossier' | 'fieldProbe' | 'datasetProbePlan' | 'datasetProbe'>;

const DAY = 86_400_000;
const now0 = Date.now();

export interface Ds {
  id: string;
  name: string;
  category: string;
  subcategory: string;
  description: string;
  scopes: { scope: string; coverage: number; valueScore: number; userCount: number; alphaCount: number; multiplier: number }[];
  fields: { id: string; kind: string; description: string; coverage: number; users: number; alphas: number; ageDays?: number }[];
}

const USA = 'EQUITY·USA·1·TOP3000';
const USA1K = 'EQUITY·USA·1·TOP1000';
const EUR = 'EQUITY·EUR·1·TOP2500';
const f = (id: string, kind: string, description: string, coverage: number, users: number, alphas: number, ageDays?: number) => ({ id, kind, description, coverage, users, alphas, ageDays });

export const PREVIEW_DATASETS: Ds[] = [
  {
    id: 'pv1',
    name: 'Price Volume Data for Equity',
    category: 'pv',
    subcategory: 'pv-price-volume',
    description: 'Daily prices, returns, volume and liquidity for every instrument.',
    scopes: [
      { scope: USA, coverage: 1, valueScore: 1.2, userCount: 51234, alphaCount: 912345, multiplier: 1 },
      { scope: USA1K, coverage: 1, valueScore: 1.2, userCount: 40211, alphaCount: 611020, multiplier: 1 },
      { scope: EUR, coverage: 1, valueScore: 1.3, userCount: 30111, alphaCount: 400233, multiplier: 1.1 },
    ],
    fields: [
      f('close', 'MATRIX', 'Daily close price', 1, 51234, 912345),
      f('returns', 'MATRIX', 'Daily returns', 1, 48102, 801233),
      f('volume', 'MATRIX', 'Daily traded volume', 1, 40211, 611020),
      f('vwap', 'MATRIX', 'Volume-weighted average price', 1, 22011, 300112),
      f('adv20', 'MATRIX', 'Average daily volume over 20 days', 1, 18011, 210000),
      f('adv60', 'MATRIX', 'Average daily volume over 60 days', 1, 9011, 90000),
      f('adv120', 'MATRIX', 'Average daily volume over 120 days', 1, 4011, 40000),
      f('industry', 'GROUP', 'Industry classification', 1, 30111, 400233),
    ],
  },
  {
    id: 'fundamental6',
    name: 'Company Fundamental Data for Equity',
    category: 'fundamental',
    subcategory: 'fundamental-fundamental-data',
    description: 'Quarterly and annual statements: assets, sales, debt, income.',
    scopes: [
      { scope: USA, coverage: 0.9, valueScore: 2.1, userCount: 2100, alphaCount: 30111, multiplier: 1.2 },
      { scope: EUR, coverage: 0.78, valueScore: 2.6, userCount: 900, alphaCount: 9100, multiplier: 1.4 },
    ],
    fields: [
      f('assets', 'MATRIX', 'Total assets', 0.92, 2100, 30111),
      f('sales', 'MATRIX', 'Net sales', 0.9, 1500, 22011),
      f('debt', 'MATRIX', 'Total debt', 0.85, 700, 9012),
      f('operating_income', 'MATRIX', 'Operating income', 0.88, 900, 12000),
      f('fnd6_q1_capex', 'MATRIX', 'Capital expenditure, latest quarter', 0.71, 120, 800),
      f('fnd6_q2_capex', 'MATRIX', 'Capital expenditure, previous quarter', 0.7, 80, 500),
      f('fnd6_q3_capex', 'MATRIX', 'Capital expenditure, two quarters back', 0.69, 40, 200),
    ],
  },
  {
    id: 'analyst4',
    name: 'Analyst Estimate Data for Equity',
    category: 'analyst',
    subcategory: 'analyst-analyst-estimates',
    description: 'Consensus estimates and their revisions.',
    scopes: [{ scope: USA, coverage: 0.8, valueScore: 3.1, userCount: 600, alphaCount: 7100, multiplier: 1.5 }],
    fields: [
      f('est_eps', 'MATRIX', 'Consensus EPS estimate', 0.8, 600, 7100),
      f('est_revisions', 'MATRIX', 'Net EPS estimate revisions', 0.74, 300, 2200),
      f('est_eps_fy1', 'MATRIX', 'EPS estimate, fiscal year 1', 0.78, 220, 1400),
      f('est_eps_fy2', 'MATRIX', 'EPS estimate, fiscal year 2', 0.7, 110, 600),
    ],
  },
  {
    id: 'news12',
    name: 'US News Data',
    category: 'news',
    subcategory: 'news-news',
    description: 'Sentiment and counts of news around market hours.',
    scopes: [{ scope: USA, coverage: 0.71, valueScore: 4.2, userCount: 902, alphaCount: 4011, multiplier: 1.8 }],
    fields: [
      f('nws12_afterhsz_120_min', 'VECTOR', 'After-hours news sentiment, 120 minutes', 0.71, 902, 4011),
      f('nws12_afterhsz_60_min', 'VECTOR', 'After-hours news sentiment, 60 minutes', 0.69, 410, 1800),
      f('nws12_afterhsz_30_min', 'VECTOR', 'After-hours news sentiment, 30 minutes', 0.66, 150, 600),
      f('nws12_prez_sentiment', 'VECTOR', 'Pre-market news sentiment', 0.62, 210, 900),
    ],
  },
  {
    id: 'option9',
    name: 'Options Analytics',
    category: 'option',
    subcategory: 'option-implied-volatility',
    description: 'Implied volatility at several maturities, calls and puts.',
    scopes: [
      { scope: USA, coverage: 0.64, valueScore: 4.8, userCount: 180, alphaCount: 900, multiplier: 2.0 },
      { scope: EUR, coverage: 0.41, valueScore: 5.6, userCount: 40, alphaCount: 120, multiplier: 2.4 },
    ],
    fields: [
      f('iv_call_30', 'MATRIX', 'Implied volatility, 30-day call', 0.64, 120, 600),
      f('iv_call_60', 'MATRIX', 'Implied volatility, 60-day call', 0.62, 60, 200),
      f('iv_call_90', 'MATRIX', 'Implied volatility, 90-day call', 0.6, 4, 9, 2),
      f('iv_put_30', 'MATRIX', 'Implied volatility, 30-day put', 0.63, 90, 300),
      f('iv_put_60', 'MATRIX', 'Implied volatility, 60-day put', 0.61, 30, 80),
    ],
  },
];

const CHANGES: CatalogChange[] = [
  { id: 'C1', kind: 'field_added', itemId: 'iv_call_90', datasetId: 'option9', scope: USA, at: now0 - 2 * DAY },
  { id: 'C2', kind: 'field_removed', itemId: 'iv_put_90', datasetId: 'option9', scope: USA, at: now0 - 3 * DAY },
  { id: 'C3', kind: 'dataset_added', itemId: 'option9', datasetId: 'option9', scope: EUR, at: now0 - 5 * DAY },
  { id: 'C4', kind: 'field_removed', itemId: 'snt_social_volume', datasetId: 'sentiment1', scope: USA, at: now0 - 6 * DAY },
  { id: 'C5', kind: 'dataset_removed', itemId: 'sentiment1', datasetId: 'sentiment1', scope: EUR, at: now0 - 20 * DAY },
];

function familyStem(id: string): string {
  return id.replace(/\d+/g, '#');
}

export function families(ids: string[]): FieldFamily[] {
  const by = new Map<string, string[]>();
  for (const id of ids) by.set(familyStem(id), [...(by.get(familyStem(id)) ?? []), id]);
  return [...by.entries()]
    .filter(([, m]) => m.length > 1)
    .map(([stem, m]) => ({ stem, members: [...m].sort() }))
    .sort((a, b) => b.members.length - a.members.length || a.stem.localeCompare(b.stem));
}

function hash(s: string): number {
  let h = 2166136261;
  for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
  return h;
}

const identifiers = (code: string) => new Set(code.replace(/\/\*[\s\S]*?\*\//g, ' ').match(/[A-Za-z_][A-Za-z0-9_]*/g) ?? []);

const PROBES: { probe: Probe; name: string; expr: (x: string) => string }[] = [
  { probe: 'freq5', name: 'changed within 5 days', expr: (x) => `ts_std_dev(${x}, 5) != 0 ? 1 : 0` },
  { probe: 'freq22', name: 'changed within 22 days', expr: (x) => `ts_std_dev(${x}, 22) != 0 ? 1 : 0` },
  { probe: 'freq66', name: 'changed within 66 days', expr: (x) => `ts_std_dev(${x}, 66) != 0 ? 1 : 0` },
  { probe: 'nonZero', name: 'not zero', expr: (x) => `${x} != 0 ? 1 : 0` },
];
const QUICK: Probe[] = ['freq22', 'freq66'];
const ALL: Probe[] = ['freq5', 'freq22', 'freq66', 'nonZero'];

/** How often a made-up field updates, by its dataset. */
function truth(field: string, dataset: string): Record<Probe, number> {
  const h = (hash(field) % 100) / 1000;
  if (dataset === 'fundamental6') return { freq5: 0.05 + h, freq22: 0.25 + h, freq66: 0.92, nonZero: 0.97 };
  if (dataset === 'analyst4') return { freq5: 0.3 + h, freq22: 0.86, freq66: 0.99, nonZero: 0.95 };
  if (dataset === 'news12') return { freq5: 0.62 + h, freq22: 0.9, freq66: 0.99, nonZero: 0.6 };
  return { freq5: 0.99, freq22: 1, freq66: 1, nonZero: 0.99 };
}

export function previewIntel(gate: () => void, alphaCodes: () => { code: string; status: string | null; region: string; delay: number }[]) {
  const runs = new Map<string, number>();

  const fieldUsage = (): Map<string, Usage> => {
    const out = new Map<string, Usage>();
    for (const a of alphaCodes()) for (const id of identifiers(a.code)) {
      const u = out.get(id) ?? { alphas: 0, active: 0 };
      u.alphas += 1;
      u.active += a.status === 'ACTIVE' ? 1 : 0;
      out.set(id, u);
    }
    return out;
  };

  const dsOf = (id: string) => {
    const d = PREVIEW_DATASETS.find((x) => x.id === id);
    if (!d) throw { kind: 'notFound', message: `dataset ${id}` };
    return d;
  };

  const scopeRow = (d: Ds, s: Ds['scopes'][number]): DatasetScope => {
    const [, region, delay, universe] = s.scope.split('·');
    return { scope: s.scope, region, delay: Number(delay), universe, coverage: s.coverage, valueScore: s.valueScore, userCount: s.userCount, alphaCount: s.alphaCount, fieldCount: d.fields.length, fieldsFetched: d.fields.length, pyramidMultiplier: s.multiplier, themes: [], fetchedAt: now0 - DAY };
  };

  function dossier(field: string, scope: string): Dossier {
    const d = PREVIEW_DATASETS.find((x) => x.fields.some((y) => y.id === field) && x.scopes.some((s) => s.scope === scope));
    const meta = d?.fields.find((y) => y.id === field);
    if (!d || !meta) throw { kind: 'invalid', message: `${field} is not listed in ${scope}; fetch that scope's fields first (Data screen)` };
    const fam = families(d.fields.map((x) => x.id)).find((x) => x.stem === familyStem(field)) ?? null;
    if (meta.kind === 'GROUP') return { field, dataset: d.id, kind: meta.kind, description: meta.description, scope, coverage: meta.coverage, dateCoverage: 0.98, userCount: meta.users, alphaCount: meta.alphas, family: fam, borrowedFrom: null, probes: [], quickCost: 0, fullCost: 0, frequency: null, backfill: null, windows: null, notes: ['Group fields are not probed: their values are labels, not measurements.'] };
    const x = meta.kind === 'VECTOR' ? `vec_avg(${field})` : field;
    const t = truth(field, d.id);
    const covered = meta.coverage * 3000;
    const now = Date.now();
    const probes: ProbeResult[] = PROBES.map((p) => {
      const at = runs.get(`${field}|${scope}|${p.probe}`);
      const state = at == null ? null : now - at > 3000 ? 'done' : now - at > 600 ? 'running' : 'queued';
      const long = state === 'done' ? Math.round(t[p.probe] * covered) : null;
      return { probe: p.probe, name: p.name, expression: p.expr(x), requestHash: `${field}|${p.probe}`, state, alphaId: state === 'done' ? `PRVPRB${hash(field + p.probe) % 10000}` : null, longCount: long, share: long == null ? null : Math.min(1, long / covered) };
    });
    const sh = (p: Probe) => probes.find((r) => r.probe === p)?.share ?? null;
    const s22 = sh('freq22');
    const s66 = sh('freq66');
    const s5 = sh('freq5');
    let cls: [string, string, string] | null = null;
    if (s22 != null && s66 != null) cls = s22 >= 0.8 ? (s5 == null ? ['daily or weekly', 'up to 20 days', '5–63'] : s5 >= 0.8 ? ['daily', 'none, or up to 5 days', '5–21'] : ['weekly', '10–20 days', '21–63']) : s66 >= 0.8 ? ['monthly', '22–66 days', '63–126'] : s66 >= 0.25 ? ['quarterly', '66–126 days', '252'] : ['rare', '126 days or more', '252 or more'];
    const missing = (set: Probe[]) => set.filter((p) => probes.find((r) => r.probe === p)?.state == null).length;
    const notes = ['Preview: every number here is made up.'];
    return { field, dataset: d.id, kind: meta.kind, description: meta.description, scope, coverage: meta.coverage, dateCoverage: 0.98, userCount: meta.users, alphaCount: meta.alphas, family: fam, borrowedFrom: null, probes, quickCost: missing(QUICK), fullCost: missing(ALL), frequency: cls?.[0] ?? null, backfill: cls?.[1] ?? null, windows: cls?.[2] ?? null, notes };
  }

  function probePlan(dataset: string, scope: string) {
    const d = dsOf(dataset);
    const ids = d.fields.filter((x) => x.kind !== 'GROUP').map((x) => x.id);
    const fams = families(ids);
    let represented = 0;
    const fields: string[] = [];
    for (const id of ids) {
      const fam = fams.find((x) => x.members.includes(id));
      if (fam && fam.members[0] !== id) represented++;
      else fields.push(id);
    }
    const cost = fields.reduce((n, id) => n + QUICK.filter((p) => !runs.has(`${id}|${scope}|${p}`)).length, 0);
    return { dataset, scope, fields, represented, cost };
  }

  const api: IntelApi = {
    async datasetsOverview() {
      gate();
      return PREVIEW_DATASETS.map((d): DatasetCard => ({
        id: d.id,
        name: d.name,
        category: d.category,
        subcategory: d.subcategory,
        scopes: d.scopes.length,
        regions: [...new Set(d.scopes.map((s) => s.scope.split('·')[1]))].sort(),
        fields: d.fields.length,
        bestCoverage: Math.max(...d.scopes.map((s) => s.coverage)),
        valueScore: Math.max(...d.scopes.map((s) => s.valueScore)),
        userCount: Math.max(...d.scopes.map((s) => s.userCount)),
        alphaCount: Math.max(...d.scopes.map((s) => s.alphaCount)),
        pyramidMultiplier: Math.max(...d.scopes.map((s) => s.multiplier)),
        usedByMe: alphaCodes().filter((a) => [...identifiers(a.code)].some((i) => d.fields.some((x) => x.id === i))).length,
        newFields: d.fields.filter((x) => x.ageDays != null && x.ageDays <= 7).length,
      }));
    },
    async fieldProfiles(id) {
      gate();
      const d = dsOf(id);
      return d.fields.map((x) => {
        const text = `${x.id} ${x.description}`.toLowerCase();
        const guess: FieldKindOfData = /flag|1 if|whether/.test(text) ? 'flag' : /date|time/.test(text) ? 'timestamp' : /return|change|growth|surprise|revision/.test(text) ? 'change' : /ratio|margin|yield/.test(text) ? 'ratio' : /score|rating|sentiment|rank/.test(text) ? 'score' : /price|close|open|vwap/.test(text) ? 'price' : /volume|cap|assets|sales|revenue/.test(text) ? 'size' : /number of|count/.test(text) ? 'count' : 'level';
        const cat = (d.category ?? '').toLowerCase();
        const cadence: FieldCadence = cat.includes('fundamental') ? 'slow' : x.kind === 'VECTOR' || /news|sentiment|social/.test(cat) ? 'event' : 'daily';
        const own = profileOverrides.get(x.id);
        const kind = own?.kind ?? guess;
        const cad = own?.cadence ?? cadence;
        return { id: x.id, description: x.description, fieldType: x.kind, kind, cadence: cad, source: own?.source ?? 'rules', summary: `${kind} · ${cad}` };
      });
    },
    async fieldProfileSet(fieldId, kind, cadence) {
      gate();
      if (!kind && !cadence) profileOverrides.delete(fieldId);
      else profileOverrides.set(fieldId, { kind: kind ?? undefined, cadence: cadence ?? undefined, source: 'you' });
    },
    async fieldProfilesClassify(id) {
      gate();
      await new Promise((r) => setTimeout(r, 600));
      const d = dsOf(id);
      let changed = 0;
      for (const x of d.fields) {
        if (profileOverrides.get(x.id)?.source === 'you') continue;
        if (/estimate|forecast/.test(x.description.toLowerCase())) {
          profileOverrides.set(x.id, { kind: 'level', cadence: 'daily', source: 'ai' });
          changed++;
        }
      }
      return { fields: d.fields.length, changed, by: 'Engineer · preview-model' };
    },
    async datasetPage(id) {
      gate();
      const d = dsOf(id);
      const usage = fieldUsage();
      const fields: DatasetField[] = d.fields.map((x) => ({
        id: x.id,
        kind: x.kind,
        description: x.description,
        coverage: Object.fromEntries(d.scopes.map((s) => [s.scope, Math.max(0.05, Math.min(1, x.coverage * (s.coverage / d.scopes[0].coverage)))])),
        userCount: x.users,
        alphaCount: x.alphas,
        usage: usage.get(x.id) ?? { alphas: 0, active: 0 },
        family: familyStem(x.id),
        firstSeen: now0 - (x.ageDays ?? 90) * DAY,
      }));
      const mine = alphaCodes().filter((a) => [...identifiers(a.code)].some((i) => d.fields.some((x) => x.id === i)));
      const seen = new Set<string>();
      const pyramids = d.scopes
        .map((s) => s.scope.split('·'))
        .filter(([, r, dl]) => !seen.has(`${r}${dl}`) && !!seen.add(`${r}${dl}`))
        .map(([, region, delay]) => ({ region, delay: Number(delay), category: d.category, live: mine.filter((a) => a.status === 'ACTIVE' && a.region === region && a.delay === Number(delay)).length }));
      const page: DatasetPage = {
        id: d.id,
        name: d.name,
        category: d.category,
        subcategory: d.subcategory,
        description: d.description,
        firstSeen: now0 - 90 * DAY,
        scopes: d.scopes.map((s) => scopeRow(d, s)),
        fields,
        families: families(d.fields.map((x) => x.id)),
        pyramids,
        changes: CHANGES.filter((c) => c.datasetId === d.id),
        usedByMe: { alphas: mine.length, active: mine.filter((a) => a.status === 'ACTIVE').length },
      };
      return page;
    },
    async catalogChanges(days) {
      gate();
      return CHANGES.filter((c) => c.at >= Date.now() - days * DAY);
    },
    async decommissionWatch() {
      gate();
      return {
        atRisk: [
          { alphaId: 'PRVW0001', status: 'ACTIVE', scope: USA, code: 'rank(ts_delta(snt_social_volume, 5))', fields: ['snt_social_volume'], datasets: ['sentiment1'], sharpe: 1.48 },
          { alphaId: 'PRVW0002', status: 'UNSUBMITTED', scope: USA, code: '-rank(iv_put_90 - iv_call_30)', fields: ['iv_put_90'], datasets: ['option9'], sharpe: 1.12 },
        ],
        decommissioned: 1,
        removals: CHANGES.filter((c) => c.kind.endsWith('removed')).length,
      };
    },
    async fieldDossier(field, scope) {
      gate();
      return dossier(field, scope);
    },
    async fieldProbe(field, scope, full) {
      gate();
      const d = dossier(field, scope);
      if (d.kind === 'GROUP') throw { kind: 'invalid', message: `${field} is a group field; group fields are not probed` };
      for (const p of full ? ALL : QUICK) if (!runs.has(`${field}|${scope}|${p}`)) runs.set(`${field}|${scope}|${p}`, Date.now());
      return dossier(field, scope);
    },
    async datasetProbePlan(dataset, scope) {
      gate();
      return probePlan(dataset, scope);
    },
    async datasetProbe(dataset, scope) {
      gate();
      const plan = probePlan(dataset, scope);
      let n = 0;
      for (const id of plan.fields) for (const p of QUICK) if (!runs.has(`${id}|${scope}|${p}`)) {
        runs.set(`${id}|${scope}|${p}`, Date.now());
        n++;
      }
      return n;
    },
  };
  return api;
}
