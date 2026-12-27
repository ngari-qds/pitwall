// Browser preview of the Template Studio: a small library with a made-up record, fills that pick
// fields from a preview catalog, runs that go through the preview queue and count for the
// template, and templates saved or learned in memory. The desktop app does all of this in the core.

import type { Invented, InventRequest, Written, WrittenDraft, Api, Archetype, KindCorrection, DataStrategy, Idea, IdeaKind, StructureClass, TemplateInstance, TemplateSlot, TemplateStats, TemplateView, Templatized } from './types';

type TemplatesApi = Pick<Api, 'templateLibrary' | 'templateFill' | 'templateRun' | 'templateTemplatize' | 'templateCheck' | 'templateSave' | 'templateDelete' | 'templateCampaign' | 'workbenchInvent' | 'aiWrite' | 'scopeDatasets' | 'refreshDataset' | 'scopeFields' | 'fieldKinds' | 'setFieldKind'>;
type RaceApi = Pick<Api, 'simPreflight' | 'simQueue' | 'queueOverview'>;

/** The preview account's data, with what each strategy looks at. */
export const PREVIEW_POOL: { id: string; dataset: string; category: string; valueScore: number; users: number; coverage: number; kind?: 'MATRIX' | 'VECTOR' }[] = [
  { id: 'close', dataset: 'pv1', category: 'pv', valueScore: 1, users: 51234, coverage: 1 },
  { id: 'volume', dataset: 'pv1', category: 'pv', valueScore: 1, users: 40211, coverage: 1 },
  { id: 'returns', dataset: 'pv1', category: 'pv', valueScore: 1, users: 48102, coverage: 1 },
  { id: 'assets', dataset: 'fundamental6', category: 'fundamental', valueScore: 4, users: 2100, coverage: 0.92 },
  { id: 'sales', dataset: 'fundamental6', category: 'fundamental', valueScore: 4, users: 1500, coverage: 0.9 },
  { id: 'debt', dataset: 'fundamental6', category: 'fundamental', valueScore: 4, users: 700, coverage: 0.85 },
  { id: 'operating_income', dataset: 'fundamental6', category: 'fundamental', valueScore: 4, users: 900, coverage: 0.88 },
  { id: 'est_eps', dataset: 'analyst4', category: 'analyst', valueScore: 3, users: 600, coverage: 0.8 },
  { id: 'est_revisions', dataset: 'analyst4', category: 'analyst', valueScore: 3, users: 300, coverage: 0.74 },
  { id: 'snt_buzz', dataset: 'sentiment1', category: 'sentiment', valueScore: 2, users: 420, coverage: 0.66 },
  { id: 'mdl_quality', dataset: 'model77', category: 'model', valueScore: 3, users: 310, coverage: 0.81 },
  { id: 'mdl_risk_vec', dataset: 'model77', category: 'model', valueScore: 3, users: 120, coverage: 0.77, kind: 'VECTOR' },
  // No one uses these yet: the only kind the Operator Ladder takes.
  { id: 'mdl_margin_drift', dataset: 'model77', category: 'model', valueScore: 3, users: 0, coverage: 0.72 },
  { id: 'snt_late_mentions', dataset: 'sentiment1', category: 'sentiment', valueScore: 2, users: 0, coverage: 0.63 },
];
const GROUPS = ['industry', 'subindustry', 'sector'];

/** The preview grammar: one shape per line, `a` and `b` the fields, `w`/`v` windows, `g` a group. */
const SHAPES: { id: string; kind: Exclude<IdeaKind, 'template'>; fields: 1 | 2; text: string; why: string }[] = [
  { id: 'cs-ts', kind: 'nesting', fields: 1, text: 'rank(ts_delta(a, w))', why: 'A change of one quantity over a lookback, ranked across the universe.' },
  { id: 'group-cs-ts', kind: 'nesting', fields: 1, text: 'group_rank(zscore(ts_mean(a, w)), g)', why: 'A cross-sectional signal kept neutral within peer groups.' },
  { id: 'crossover', kind: 'arithmetic', fields: 1, text: 'rank(ts_mean(a, 5) - ts_mean(a, v))', why: 'A short-term average against a long-term one: momentum or reversal in one quantity.' },
  { id: 'spread', kind: 'arithmetic', fields: 2, text: 'rank(ts_zscore(a, w)) - rank(ts_zscore(b, w))', why: 'Two related quantities pulling apart: one has moved and the other has not yet.' },
  { id: 'blend', kind: 'arithmetic', fields: 2, text: 'rank(ts_rank(a, w)) + rank(ts_mean(b, v))', why: 'Two independent ideas added together: diversification inside one alpha.' },
  { id: 'unary-ts', kind: 'transform', fields: 1, text: 'rank(abs(ts_delta(a, w)))', why: 'The size of a quantity’s change, whichever its direction.' },
  { id: 'wrapped', kind: 'transform', fields: 1, text: 'hump(rank(ts_zscore(a, w)))', why: 'A ranked signal reshaped after the fact: small changes ignored, so it trades less.' },
  { id: 'neutralized', kind: 'transform', fields: 2, text: 'regression_neut(zscore(ts_delta(a, w)), zscore(b))', why: 'A signal with the part a second quantity already explains removed.' },
  { id: 'gated', kind: 'logic', fields: 2, text: 'if_else(rank(b) > 0.5, rank(ts_delta(a, w)), nan)', why: 'A signal traded only where a second quantity is high.' },
  { id: 'confirmed', kind: 'logic', fields: 2, text: 'if_else(rank(b) > 0.3 && b > ts_mean(b, 21), zscore(ts_mean(a, w)), nan)', why: 'Traded only where a second quantity is both high and rising.' },
  { id: 'event', kind: 'logic', fields: 2, text: 'trade_when(rank(ts_delta(b, 5)) > 0.8, rank(ts_zscore(a, w)), rank(ts_delta(b, 5)) < 0.2)', why: 'Entered when a second quantity jumps, held until the jump reverses.' },
];

// Pitwall itself ships no templates: a new system's library is empty, and every template is one
// you wrote or Pitwall learned from your results. This browser preview shows a library as it
// looks after some use, so its sample templates are "yours" (and one learned), never built in.
const make = (id: string, name: string, structure: StructureClass, template: string, rationale: string, windows: number[], origin: Archetype['origin'] = 'yours'): Archetype => ({
  id,
  version: 1,
  name,
  template,
  slots: { w: { type: 'window', grid: windows } },
  rationale,
  expectedSign: 1,
  horizon: windows[0] && windows[0] <= 10 ? 'fast' : 'medium',
  structure,
  categories: [],
  builtin: origin === 'builtin',
  enabled: true,
  origin,
  learnedFrom: origin === 'learned' ? 'CND-PREVIEW' : null,
});

const library: Archetype[] = [
  make('sf-reversal', 'Short-term reversal', 'singleField', '-rank(ts_delta({f1}, {w}))', 'Short-term moves overshoot as liquidity-demanding traders push them; liquidity providers are paid when they partly revert.', [5, 10, 21]),
  make('sf-drift', 'Slow information drift', 'singleField', 'rank(ts_delta({f1}, {w}))', 'Investors underreact to gradual changes in slow-moving information, so changes tend to continue.', [21, 42, 63]),
  make('sf-own-history', 'Extreme versus own history', 'singleField', '-ts_zscore({f1}, {w})', 'A value far from its own history is more likely temporary than permanent.', [63, 126, 252]),
  make('sf-peer-relative', 'Relative to peers', 'singleField', 'group_rank({f1}, {g})', 'Comparing a company with its peers removes common shocks.', []),
  make('sd-ratio', 'Ratio of related quantities', 'singleDataset', 'rank({f1} / {f2})', 'Scaling one quantity by a related one makes companies comparable and reveals efficiency.', []),
  make('sd-divergence', 'Divergence of two related measures', 'singleDataset', 'rank(ts_delta({f1}, {w}) - ts_delta({f2}, {w}))', 'When two measures usually move together, one pulling ahead is news not yet priced.', [21, 63]),
  make('cd-confirmed', 'Signal confirmed by a second source', 'crossDataset', 'rank({f1}) * rank(ts_mean({f2}, {w}))', 'Independent sources that agree carry more information than either alone.', [21, 63]),
  make('cd-conditioned-reversal', 'Reversal conditioned on a second source', 'crossDataset', '-rank(ts_delta({f1}, {w})) * rank({f2})', 'Reversal is stronger where a slower source says the move was not justified.', [5, 10, 21]),
  make('learned-rank-ts-std-dev', 'Learned: rank · ts_std_dev', 'singleField', '-rank(ts_std_dev({f1}, {w}))', 'Quiet stocks are under-owned. Learned from a candidate that passed the local gates with Sharpe 1.62.', [21, 42, 63], 'learned'),
];

/** A made-up campaign record, so the preview shows what a used library looks like. */
const seeded: Record<string, [string, number, number, number][]> = {
  'sf-reversal': [['pv', 18, 3, 1.64], ['sentiment', 6, 1, 1.31]],
  'sd-ratio': [['fundamental', 22, 4, 1.82], ['analyst', 8, 0, 0.94]],
  'cd-confirmed': [['fundamental+analyst', 9, 2, 1.47]],
  'sf-own-history': [['fundamental', 7, 0, 0.88]],
  'learned-rank-ts-std-dev': [['pv', 3, 1, 1.62]],
};

const uses = new Map<string, { templateId: string; category: string | null }>();

export function slotNames(template: string): string[] {
  const out: string[] = [];
  for (const m of template.matchAll(/\{([a-z0-9_]+)\}/gi)) if (!out.includes(m[1])) out.push(m[1]);
  return out;
}

const kindOf = (name: string): TemplateSlot['kind'] => (name.startsWith('w') ? 'window' : name.startsWith('g') ? 'group' : 'field');

function slotsOf(a: Archetype): TemplateSlot[] {
  const grid = ((a.slots?.w as { grid?: number[] } | undefined)?.grid ?? []).map(String);
  return slotNames(a.template).map((name) => {
    const kind = kindOf(name);
    return { name, kind, choices: kind === 'window' ? (grid.length ? grid : ['5', '10', '21', '42', '63', '126', '252']) : kind === 'group' ? GROUPS : [] };
  });
}

const render = (template: string, b: Record<string, string>) => template.replace(/\{([a-z0-9_]+)\}/gi, (m, k: string) => b[k] ?? m);

function pick<T>(xs: T[], i: number): T {
  return xs[i % xs.length];
}

function ranked(strategy: DataStrategy) {
  const pool = [...PREVIEW_POOL];
  switch (strategy) {
    case 'valueScore':
    case 'pyramidMultiplier':
      return pool.sort((a, b) => b.valueScore - a.valueScore || a.users - b.users);
    case 'leastCrowded':
      return pool.sort((a, b) => a.users - b.users);
    case 'coverage':
      return pool.sort((a, b) => b.coverage - a.coverage);
    case 'uniform':
      return pool.sort((a, b) => (a.id.length * 7) % 5 - (b.id.length * 7) % 5);
    default:
      return pool.sort((a, b) => b.coverage * 1000 - b.users / 100 - (a.coverage * 1000 - a.users / 100));
  }
}

export function previewTemplates(gate: () => void, race: RaceApi): TemplatesApi {
  // Fields and datasets treated as another type than the listing says.
  const kindFixes = new Map<string, KindCorrection>();
  async function stats(): Promise<Map<string, TemplateStats>> {
    const out = new Map<string, TemplateStats>();
    const get = (id: string) => {
      let s = out.get(id);
      if (!s) {
        s = { archetypeId: id, tries: 0, simulated: 0, hits: 0, bestSharpe: null, meanSharpe: null, lastUsed: null, byCategory: [] };
        out.set(id, s);
      }
      return s;
    };
    const add = (id: string, category: string | null, tries: number, hits: number, sharpe: number | null, at: number) => {
      const s = get(id);
      s.tries += tries;
      s.hits += hits;
      if (sharpe != null) {
        s.meanSharpe = ((s.meanSharpe ?? 0) * s.simulated + sharpe * tries) / (s.simulated + tries);
        s.simulated += tries;
        s.bestSharpe = Math.max(s.bestSharpe ?? -Infinity, sharpe);
      }
      s.lastUsed = Math.max(s.lastUsed ?? 0, at);
      if (category) {
        const c = s.byCategory.find((x) => x.category === category) ?? { category, tries: 0, hits: 0, bestSharpe: null };
        if (!s.byCategory.includes(c)) s.byCategory.push(c);
        c.tries += tries;
        c.hits += hits;
        if (sharpe != null) c.bestSharpe = Math.max(c.bestSharpe ?? -Infinity, sharpe);
      }
    };
    for (const [id, rows] of Object.entries(seeded)) {
      for (const [cat, tries, hits, best] of rows) {
        // The mean is lower than the best; the best is what the record shows per category.
        add(id, cat, tries, hits, best * 0.7, Date.now() - 86_400_000 * 3);
        const s = get(id);
        s.bestSharpe = Math.max(s.bestSharpe ?? 0, best);
        const c = s.byCategory.find((x) => x.category === cat);
        if (c) c.bestSharpe = best;
      }
    }
    const trials = (await race.queueOverview()).trials;
    for (const [trialId, u] of uses) {
      const t = trials.find((x) => x.id === trialId);
      if (!t) continue;
      const hit = t.sharpe != null && t.sharpe >= 1.25 && (t.fitness ?? 0) >= 1 ? 1 : 0;
      add(u.templateId, u.category, 1, hit, t.sharpe, t.createdAt);
    }
    for (const s of out.values()) s.byCategory.sort((a, b) => b.hits - a.hits || (b.bestSharpe ?? 0) - (a.bestSharpe ?? 0));
    return out;
  }

  /** The grammar's ideas, roughly as the generator drafts them. */
  async function inventIdeas(req: InventRequest): Promise<Idea[]> {
    const shapes = SHAPES.filter((x) => (!req.kinds.length || req.kinds.includes(x.kind) || req.kinds.includes(x.id)) && (!req.structures?.length || req.structures.includes(x.fields === 1 ? 'singleField' : 'singleDataset') || (x.fields === 2 && req.structures.includes('crossDataset'))));
    const r = req.fields?.length ? undefined : req.rules;
    const low = (v: string[] | undefined) => (v ?? []).map((x) => x.toLowerCase());
    const byRules = (f: (typeof PREVIEW_POOL)[number]) =>
      !r ||
      ((!r.prefixes.length || low(r.prefixes).some((p) => f.id.startsWith(p))) &&
        !low(r.excludePrefixes).some((p) => f.id.startsWith(p)) &&
        (!r.contains.length || low(r.contains).some((w) => f.id.includes(w))) &&
        !low(r.excludes).some((w) => f.id.includes(w)) &&
        (!r.kinds.length || r.kinds.includes(f.kind ?? 'MATRIX')) &&
        (r.maxUsers == null || f.users <= r.maxUsers) &&
        (r.minCoverage == null || f.coverage >= r.minCoverage));
    const pool = ranked(req.strategy).filter((f) => f.kind !== 'VECTOR' && (!req.categories.length || req.categories.includes(f.category)) && (!req.datasets?.length || req.datasets.includes(f.dataset)) && (!req.fields?.length || req.fields.includes(f.id)) && byRules(f));
    if (!pool.length || !shapes.length) return [];
    const windows = [5, 10, 21, 63, 126, 252];
    const out: Idea[] = [];
    const seen = new Set<string>();
    for (let k = 0; out.length < Math.min(40, req.count) && k < req.count * 8; k++) {
      const n = req.seed + k * 7;
      const shape = shapes[n % shapes.length];
      const a = pool[(n * 3) % pool.length];
      const others = pool.filter((f) => f.id !== a.id);
      const b = others[(n * 5) % Math.max(1, others.length)];
      if (shape.fields === 2 && !b) continue;
      const expression = shape.text
        .replace(/\ba\b/g, a.id)
        .replace(/\bb\b/g, b?.id ?? a.id)
        .replace(/\bw\b/g, String(windows[n % windows.length]))
        .replace(/\bv\b/g, String(windows[(n + 3) % windows.length]))
        .replace(/\bg\b/g, GROUPS[n % GROUPS.length]);
      if (seen.has(expression)) continue;
      seen.add(expression);
      const preflight = await race.simPreflight({ expression, settings: req.settings });
      if (preflight.duplicate) continue;
      const fields = shape.fields === 2 && b ? [a.id, b.id] : [a.id];
      const operators = [...new Set(expression.match(/[a-z_]+(?=\()/g) ?? [])];
      out.push({ expression, rationale: shape.why, kind: shape.kind, source: shape.id, fields, operators, preflight });
    }
    return out;
  }

  return {
    async templateLibrary(): Promise<TemplateView[]> {
      gate();
      const s = await stats();
      // Each template's hit rate, shrunk toward the library's with the weight of ten tries.
      const all = [...s.values()].reduce((n, x) => ({ hits: n.hits + x.hits, tries: n.tries + x.tries }), { hits: 0, tries: 0 });
      const base = all.tries >= 20 ? Math.min(0.9, Math.max(0.01, all.hits / all.tries)) : 0.1;
      return library
        .map((a) => {
          const st = s.get(a.id) ?? { archetypeId: a.id, tries: 0, simulated: 0, hits: 0, bestSharpe: null, meanSharpe: null, lastUsed: null, byCategory: [] };
          return { template: a, slots: slotsOf(a), stats: st, promise: (st.hits + 10 * base) / (st.tries + 10) };
        })
        .sort((a, b) => b.promise - a.promise || b.stats.tries - a.stats.tries || a.template.name.localeCompare(b.template.name));
    },
    async templateFill(req): Promise<TemplateInstance[]> {
      gate();
      const a = library.find((x) => x.id === req.templateId);
      if (!a) throw { kind: 'store', message: `no template ${req.templateId}` };
      const slots = slotsOf(a);
      const count = Math.max(1, Math.min(60, req.count));
      const drafts: Record<string, string>[] = [];
      if (req.fill.mode === 'manual') {
        const values = req.fill.values;
        const axes = slots.map((s) => {
          const chosen = (values[s.name] ?? []).map((v) => v.trim()).filter(Boolean);
          if (!chosen.length && s.kind === 'field') throw { kind: 'invalid', message: `choose at least one field for {${s.name}}` };
          return [s.name, chosen.length ? chosen : s.choices] as const;
        });
        const total = axes.reduce((n, [, v]) => n * Math.max(1, v.length), 1);
        const take = Math.min(total, count);
        for (let k = 0; k < take; k++) {
          let index = take === total ? k : Math.floor((k * total) / take);
          const b: Record<string, string> = {};
          for (const [name, vals] of axes) {
            b[name] = vals[index % vals.length];
            index = Math.floor(index / vals.length);
          }
          if (b.f1 && b.f1 === b.f2) continue;
          drafts.push(b);
        }
      } else {
        // The data you chose, as in the app: categories, datasets and single fields, in any case.
        const lower = (xs: string[] | undefined) => (xs ?? []).map((x) => x.toLowerCase());
        const [cats, sets, picked] = [lower(req.fill.categories), lower(req.fill.datasets), lower(req.fill.fields)];
        const pool = ranked(req.fill.strategy).filter(
          (f) => (!cats.length || cats.includes(f.category.toLowerCase())) && (!sets.length || sets.includes(f.dataset.toLowerCase())) && (!picked.length || picked.includes(f.id.toLowerCase())),
        );
        if (!pool.length) throw { kind: 'invalid', message: "none of the data you chose has fields Pitwall can use in this scope: choose other datasets or fields, or fetch this scope's fields on the Data screen" };
        const settings = req.fill.slotData;
        const slotPool = (name: string) => {
          const slot = settings?.[name];
          if (!slot) return pool;
          const [cats, sets, fields] = [lower(slot.categories), lower(slot.datasets), lower(slot.fields)];
          return pool.filter((f) => (!cats.length || cats.includes(f.category.toLowerCase()))
            && (!sets.length || sets.includes(f.dataset.toLowerCase()))
            && (!fields.length || fields.includes(f.id.toLowerCase())));
        };
        const first = slotPool('f1');
        const secondPool = slotPool('f2');
        for (let k = 0; first.length && drafts.length < count && k < count * 4; k++) {
          const f1 = pick(first, Math.floor(k / 2));
          const partner =
            a.structure === 'singleDataset'
              ? secondPool.filter((f) => f.dataset === f1.dataset && f.id !== f1.id)
              : a.structure === 'crossDataset'
                ? secondPool.filter((f) => f.dataset !== f1.dataset)
                : [];
          // When the data cannot give the template's relation (one dataset in the category), any
          // other field asked for will do, as in the app.
          const anyOther = secondPool.filter((f) => f.id !== f1.id);
          const second = partner.length ? partner : anyOther;
          if (a.structure !== 'singleField' && !second.length) continue;
          const b: Record<string, string> = { f1: f1.id };
          if (a.structure !== 'singleField') b.f2 = pick(second, k).id;
          for (const s of slots.filter((x) => x.kind !== 'field')) b[s.name] = pick(s.choices, k + 1);
          if (!drafts.some((d) => render(a.template, d) === render(a.template, b))) drafts.push(b);
        }
      }
      if (!drafts.length) throw { kind: 'invalid', message: 'no instance compiles with these choices; pick other fields or another template' };
      // VECTOR fields go in with a reducer, so they can be used like any other field.
      const operand = (v: string) => (PREVIEW_POOL.find((f) => f.id === v)?.kind === 'VECTOR' ? `vec_avg(${v})` : v);
      return Promise.all(
        drafts.map(async (bindings) => {
          const expression = render(a.template, Object.fromEntries(Object.entries(bindings).map(([k, v]) => [k, operand(v)])));
          const fields = slots.filter((s) => s.kind === 'field').map((s) => bindings[s.name]);
          const category = PREVIEW_POOL.find((f) => f.id === fields[0])?.category ?? null;
          return { expression, bindings, fields, category, preflight: await race.simPreflight({ expression, settings: req.settings }) };
        }),
      );
    },
    async scopeDatasets() {
      gate();
      const ids = [...new Set(PREVIEW_POOL.map((f) => f.dataset))];
      return ids.map((id) => {
        const fs = PREVIEW_POOL.filter((f) => f.dataset === id);
        return { id, name: id, category: fs[0].category, coverage: Math.max(...fs.map((f) => f.coverage)), valueScore: fs[0].valueScore, userCount: fs.reduce((n, f) => n + f.users, 0), alphaCount: fs.reduce((n, f) => n + f.users * 3, 0), fieldCount: fs.length, pyramidMultiplier: fs[0].category === 'pv' ? 1 : 1.4 };
      });
    },
    async refreshDataset(_scope, dataset) {
      gate();
      await new Promise((r) => setTimeout(r, 400));
      return PREVIEW_POOL.filter((f) => f.dataset === dataset).length;
    },
    async scopeFields(_scope, datasets) {
      gate();
      const meaning = (id: string) => (/close|open|vwap/.test(id) ? 'price' : /volume|assets|sales|debt|income/.test(id) ? 'size or amount' : /returns|revision|eps/.test(id) ? 'change or return' : /quality|buzz|risk/.test(id) ? 'score' : 'level');
      // A correction of the field, else of its dataset (matrix and vector fields only), wins.
      const kindOf = (f: (typeof PREVIEW_POOL)[number]) => {
        const listed = f.kind ?? 'MATRIX';
        return kindFixes.get(`field:${f.id}`)?.kind ?? (listed === 'MATRIX' || listed === 'VECTOR' ? kindFixes.get(`dataset:${f.dataset}`)?.kind : undefined) ?? listed;
      };
      return PREVIEW_POOL.filter((f) => !datasets.length || datasets.includes(f.dataset)).map((f) => ({ id: f.id, kind: kindOf(f), description: null, datasetId: f.dataset, category: f.category, coverage: f.coverage, userCount: f.users, alphaCount: f.users * 3, valueScore: f.valueScore ?? null, meaning: meaning(f.id), reducer: kindOf(f) === 'VECTOR' ? 'vec_avg' : null, notSignal: /_flag|_id$|_seq|timestamp/.test(f.id) ? 'an id, a sequence number or an update flag' : null }));
    },
    async fieldKinds() {
      gate();
      return [...kindFixes.values()].sort((a, b) => b.at - a.at);
    },
    async setFieldKind(target, kind) {
      gate();
      if (!/^(field|dataset):.+/.test(target)) throw { kind: 'invalid', message: `a type correction is for field:<id> or dataset:<id>, not ${target}` };
      if (kind) kindFixes.set(target, { target, kind, source: 'you', reason: null, at: Date.now() });
      else kindFixes.delete(target);
    },
    async workbenchInvent(req): Promise<Invented> {
      gate();
      const ideas = await inventIdeas(req);
      const missing = req.datasets?.filter((d) => !PREVIEW_POOL.some((f) => f.dataset === d)) ?? [];
      const notes = ideas.length ? [] : missing.length ? [`Not in this scope: ${missing.join(', ')} (chosen for another scope? choose the data again).`] : ['Every idea these choices allow was simulated before or failed the checks: add structures, kinds of idea or data.'];
      return { ideas, crew: 'rules (preview: no AI provider is connected here)', aiIdeas: 0, aiDropped: 0, notes };
    },
    async aiWrite(req): Promise<Written> {
      gate();
      // No idea written: the Engineer decides (the desktop app briefs it from your live alphas).
      const idea = req.idea.trim() || 'the Engineer’s own choice, from your live alphas';
      // The preview has no AI: a few drafts in the Engineer's manner, checked like the real ones.
      const n = Math.min(12, Math.max(1, req.count ?? 4));
      const regular = ['rank(ts_delta(est_revisions, 21))', '-ts_rank(ts_mean(returns, 5), 63)', 'group_rank(ts_zscore(est_eps, 63), subindustry)', 'rank(ts_mean(sales, 21) / ts_mean(assets, 63))'];
      const supers: [string, string][] = [
        ['own && turnover < 0.2 && self_correlation <= 0.5', 'stats = generate_stats(alpha); ts_mean(stats.returns, 250) / ts_std_dev(stats.returns, 250)'],
        ['own && in(datacategories, "analyst") && operator_count < 8', 'stats = generate_stats(alpha); -ts_std_dev(stats.returns, 120)'],
        ['own && long_count > 500 && decay <= 4', 'stats = generate_stats(alpha); ts_ir(stats.returns, 500)'],
      ];
      const drafts: WrittenDraft[] = [];
      if (req.kind === 'superalpha') {
        for (const [sel, combo] of supers.slice(0, n)) {
          const selection = req.own === false ? sel.replace(/^own && /, '') : sel;
          const preflight = await race.simPreflight({ expression: '', settings: req.settings, kind: 'SUPER', selection, combo });
          drafts.push({ expression: '', selection, combo, rationale: `For ${req.idea.trim() ? `“${idea}”` : idea}: ${selection.split('&&').length} conditions, weighted by its own statistics.`, preflight });
        }
      } else {
        for (const expression of regular.slice(0, n)) {
          const preflight = await race.simPreflight({ expression, settings: req.settings });
          drafts.push({ expression, selection: null, combo: null, rationale: `For ${req.idea.trim() ? `“${idea}”` : idea}: a ${expression.includes('/') ? 'ratio' : 'change'} ranked across the universe.`, preflight });
        }
      }
      return { drafts, dropped: 0, crew: 'Engineer · preview', error: null };
    },
    async templateRun(req) {
      gate();
      const a = library.find((x) => x.id === req.templateId);
      if (!a) throw { kind: 'store', message: `no template ${req.templateId}` };
      const label = req.label?.trim() || `template · ${a.name}`;
      const queued = await race.simQueue(
        req.instances.map((i) => ({ expression: i.expression, settings: req.settings, label })),
        req.again ?? false,
      );
      queued.forEach((q, i) => {
        if (q.trialId) uses.set(q.trialId, { templateId: a.id, category: req.instances[i].category });
      });
      return queued;
    },
    async templateTemplatize(expression): Promise<Templatized> {
      gate();
      const known = new Map(PREVIEW_POOL.map((f) => [f.id, f]));
      const bindings: Record<string, string> = {};
      const slotOf = new Map<string, string>();
      let fields = 0;
      let template = expression.replace(/\b[a-z][a-z0-9_]*\b(?!\s*\()/gi, (word) => {
        if (GROUPS.includes(word)) {
          bindings.g = word;
          return '{g}';
        }
        if (!known.has(word)) return word;
        let slot = slotOf.get(word);
        if (!slot) {
          fields += 1;
          slot = `f${fields}`;
          slotOf.set(word, slot);
          bindings[slot] = word;
        }
        return `{${slot}}`;
      });
      if (!fields) throw { kind: 'invalid', message: 'a template needs at least one data field to fill' };
      if (fields > 2) throw { kind: 'invalid', message: `a template takes at most two data fields; this expression uses ${fields}` };
      const windows: string[] = [];
      template = template.replace(/(ts_\w+\([^()]*?,\s*)(\d+)(\s*\))/g, (_m, pre: string, n: string, post: string) => {
        let i = windows.indexOf(n);
        if (i < 0 && windows.length < 2) i = windows.push(n) - 1;
        if (i < 0) return `${pre}${n}${post}`;
        const slot = i === 0 ? 'w' : 'w2';
        bindings[slot] = n;
        return `${pre}{${slot}}${post}`;
      });
      const ds = [...slotOf.keys()].map((f) => known.get(f)?.dataset);
      const structure: StructureClass = fields === 1 ? 'singleField' : ds[0] === ds[1] ? 'singleDataset' : 'crossDataset';
      const categories = [...new Set([...slotOf.keys()].map((f) => known.get(f)?.category).filter(Boolean) as string[])];
      return { template: template.trim(), structure, bindings, slots: {}, categories };
    },
    async templateCheck(draft) {
      gate();
      const names = slotNames(draft.template);
      const fields = names.filter((n) => kindOf(n) === 'field').length;
      const problems: string[] = [];
      if (!fields) problems.push('a template needs a data field slot, {f1}');
      if (fields > 2) problems.push('a template takes at most two data fields, {f1} and {f2}');
      const bad = names.find((n) => !['f1', 'f2', 'w', 'w2', 'g', 'g2'].includes(n));
      if (bad) problems.push(`unknown slot {${bad}}: use {f1}, {f2}, {w}, {w2}, {g} or {g2}`);
      const structure = draft.structure ?? (fields === 1 ? 'singleField' : 'singleDataset');
      if (fields >= 1 && fields <= 2 && (structure === 'singleField') !== (fields === 1)) {
        problems.push(structure === 'singleField' ? `a one-field template uses {f1} only; this one has ${fields} field slots` : `a ${structure === 'singleDataset' ? 'one-dataset' : 'two-dataset'} template uses two fields, {f1} and {f2}; this one has ${fields}`);
      }
      let depth = 0;
      for (const c of draft.template) {
        if (c === '(') depth++;
        if (c === ')') depth--;
        if (depth < 0) break;
      }
      if (depth !== 0) problems.push('the template does not compile once its slots are filled');
      if (!draft.name.trim()) problems.push('give the template a name');
      const sample: Record<string, string> = { f1: 'close', f2: 'volume', w: '21', w2: '63', g: 'industry', g2: 'sector' };
      return { problems, example: draft.template.trim().replace(/\{([a-z0-9_]+)\}/gi, (m, k: string) => sample[k] ?? m), fields, structure };
    },
    async templateSave(draft) {
      gate();
      const names = slotNames(draft.template);
      const fields = names.filter((n) => kindOf(n) === 'field').length;
      if (!fields) throw { kind: 'invalid', message: 'a template needs a data field slot, {f1}' };
      if (fields > 2) throw { kind: 'invalid', message: 'a template takes at most two data fields, {f1} and {f2}' };
      if (!draft.name.trim()) throw { kind: 'invalid', message: 'give the template a name' };
      const id = draft.id ?? `you-${draft.name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 40)}`;
      const existing = library.findIndex((x) => x.id === id);
      const a = make(id, draft.name.trim(), draft.structure ?? (fields === 1 ? 'singleField' : 'singleDataset'), draft.template.trim(), draft.rationale.trim() || 'Your template.', draft.windows?.length ? draft.windows : [5, 10, 21, 42, 63, 126, 252], 'yours');
      if (existing >= 0) {
        a.version = library[existing].version + 1;
        library[existing] = a;
      } else library.push(a);
      return a;
    },
    async templateDelete(id) {
      gate();
      const i = library.findIndex((x) => x.id === id);
      if (i < 0) throw { kind: 'store', message: `no template ${id}` };
      // One click: to the trash, used or not (as in the app); results that used it stay.
      library.splice(i, 1);
      return true;
    },
    async templateCampaign(req) {
      gate();
      if (!req.templateIds.length) throw { kind: 'invalid', message: 'choose at least one template' };
      if (req.sims < 10) throw { kind: 'invalid', message: 'give the campaign at least 10 simulations' };
      return `MIS${Date.now().toString(36).toUpperCase()}`;
    },
  };
}
