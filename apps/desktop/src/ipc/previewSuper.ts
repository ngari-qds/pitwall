// Browser preview of the SuperAlpha lab: the same vocabulary and template expansion as the app,
// made-up counts (stable per selection), and the grid queued through the preview queue.

import type { Api, FxReport, GateRecord, Queued, SelectionCount, SimSettings, SuperExpansion, SuperVocabulary } from './types';

type SuperApi = Pick<Api, 'superVocabulary' | 'superExpand' | 'superCount' | 'superSuggest' | 'superOsRerun' | 'superQueue'>;

const ENUMS: Record<string, string[]> = {
  category: ['PRICE_REVERSION', 'PRICE_MOMENTUM', 'VOLUME', 'FUNDAMENTAL', 'ANALYST', 'PRICE_VOLUME', 'RELATION', 'SENTIMENT', 'NONE'],
  color: ['GREEN', 'BLUE', 'PURPLE', 'YELLOW', 'RED', 'NONE'],
  datacategories: ['analyst', 'broker', 'earnings', 'fundamental', 'imbalance', 'insiders', 'institutions', 'macro', 'model', 'news', 'option', 'other', 'pv', 'risk', 'sentiment', 'shortinterest', 'socialmedia'],
  neutralization: ['NONE', 'MARKET', 'SECTOR', 'INDUSTRY', 'SUBINDUSTRY'],
  classifications: ['POWER_POOL', 'ATOM'],
};

const ATTRS: [string, SuperVocabulary['attributes'][number]['kind'], string, string][] = [
  ['own', 'flag', 'own', 'Only your own alphas; put it first (`own && …`)'],
  ['category', 'enum', 'category == "PRICE_MOMENTUM"', "The alpha's category"],
  ['color', 'enum', 'color == "GREEN"', 'The color you gave the alpha'],
  ['datacategories', 'list', 'in(datacategories, "fundamental")', 'Data categories the alpha uses'],
  ['dataset', 'list', 'in(datasets, "fundamental6")', 'Datasets the alpha uses'],
  ['datafields', 'list', 'in(datafields, "returns")', 'Data fields the alpha uses'],
  ['tags', 'list', 'in(tags, "pitwall")', 'Your tags on the alpha'],
  ['classifications', 'list', 'in(classifications, "POWER_POOL")', "BRAIN's classifications"],
  ['neutralization', 'enum', 'neutralization == "SUBINDUSTRY"', "The alpha's neutralization"],
  ['decay', 'numeric', 'decay <= 4', "The alpha's decay"],
  ['truncation', 'numeric', 'truncation <= 0.08', "The alpha's truncation"],
  ['turnover', 'numeric', 'turnover < 0.3', 'In-sample turnover'],
  ['self_correlation', 'numeric', 'self_correlation <= 0.6', 'Highest correlation with your other alphas'],
  ['prod_correlation', 'numeric', 'prod_correlation <= 0.7', 'Highest correlation with production alphas'],
  ['operator_count', 'numeric', 'operator_count < 10', 'Operators in the expression'],
  ['datafield_count', 'numeric', 'datafield_count <= 3', 'Data fields in the expression'],
  ['dataset_count', 'numeric', 'dataset_count <= 2', 'Datasets in the expression'],
  ['long_count', 'numeric', 'long_count > 600', 'Average instruments held long'],
  ['short_count', 'numeric', 'short_count > 600', 'Average instruments held short'],
  ['universe_size', 'numeric', 'universe_size(universe) >= 2000', "Size of the alpha's universe"],
  ['os_start_date', 'string', 'os_start_date > "2022-01-01"', 'When out-of-sample began'],
  ['favorite', 'flag', 'not(favorite)', 'Alphas you marked favorite'],
];

export const PREVIEW_VOCABULARY: SuperVocabulary = {
  attributes: ATTRS.map(([name, kind, example, help]) => ({ name, kind, values: ENUMS[name] ?? [], example, help })),
  stats: ['returns', 'turnover', 'drawdown', 'trade_pnl', 'trade_value', 'trade_shares', 'hold_pnl', 'hold_value', 'hold_shares', 'long_count', 'long_value', 'short_count', 'short_value'],
  selectionExamples: ['own && category == "{category}"', 'own && turnover < {turnover} && self_correlation <= 0.6', 'own && in(datacategories, "{datacategory}")', 'own && color == "GREEN"', 'own && operator_count < 8 && long_count > 500'],
  comboExamples: ['1', 'stats = generate_stats(alpha); ts_mean(stats.returns, 250) / ts_std_dev(stats.returns, 250)', 'stats = generate_stats(alpha); ts_mean(stats.returns, 120)', 'stats = generate_stats(alpha); -ts_std_dev(stats.returns, 60)'],
  minComponents: 10,
  maxConcurrent: 3,
};

const VAR = /\{([A-Za-z0-9_]+)\}/g;

/** The app's expansion: every combination, paired variables in step, duplicates dropped, capped. */
export function expandTemplates(templates: string[], variables: Record<string, string[]>, paired: string[][] = [], cap = 500): { expressions: string[]; truncated: boolean; error: string | null } {
  const list = templates.map((t) => t.trim()).filter(Boolean);
  if (!list.length) return { expressions: [], truncated: false, error: 'Add at least one selection first.' };
  const out: string[] = [];
  const seen = new Set<string>();
  for (const t of list) {
    const used = [...new Set([...t.matchAll(VAR)].map((m) => m[1]))].sort();
    const missing = used.find((u) => !variables[u]?.length);
    if (missing) return { expressions: out, truncated: false, error: `\`${t}\` uses {${missing}} but no values were given for it.` };
    const axes: Record<string, string>[][] = [];
    const grouped = new Set<string>();
    for (const g0 of paired) {
      const g = g0.filter((v) => used.includes(v));
      if (g.length < 2) continue;
      const n = Math.min(...g.map((v) => variables[v].length));
      axes.push(Array.from({ length: n }, (_, i) => Object.fromEntries(g.map((v) => [v, variables[v][i]]))));
      g.forEach((v) => grouped.add(v));
    }
    for (const v of used.filter((u) => !grouped.has(u))) axes.push(variables[v].map((x) => ({ [v]: x })));
    const idx = axes.map(() => 0);
    // Walk the product like an odometer.
    walk: for (;;) {
      const values: Record<string, string> = Object.assign({}, ...axes.map((a, i) => a[idx[i]]));
      const e = t.replace(VAR, (m, k: string) => values[k] ?? m);
      if (!seen.has(e)) {
        seen.add(e);
        out.push(e);
        if (out.length >= cap) return { expressions: out, truncated: true, error: null };
      }
      for (let k = axes.length - 1; k >= 0; k -= 1) {
        idx[k] += 1;
        if (idx[k] < axes[k].length) continue walk;
        idx[k] = 0;
      }
      break;
    }
  }
  return { expressions: out, truncated: false, error: null };
}

const hash = (s: string) => [...s].reduce((h, c) => (Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0), 2166136261);

export function previewSuper(gate: () => void, check: (source: string) => FxReport, simQueue: Api['simQueue']): SuperApi {
  return {
    async superVocabulary() {
      return PREVIEW_VOCABULARY;
    },
    async superExpand(templates, variables, paired): Promise<SuperExpansion> {
      gate();
      const e = expandTemplates(templates, variables, paired ?? []);
      return {
        selections: e.expressions.map((expression) => {
          const r = check(expression);
          return { expression, ok: r.simulatable, error: r.diagnostics.find((d) => d.severity === 'error')?.message ?? null };
        }),
        truncated: e.truncated,
        error: e.error,
      };
    },
    async superCount(settings: SimSettings, selections: string[]): Promise<SelectionCount[]> {
      gate();
      await new Promise((r) => setTimeout(r, 400));
      const limit = typeof settings.selectionLimit === 'number' ? settings.selectionLimit : 1000;
      return selections
        .map((s) => s.trim())
        .filter(Boolean)
        .slice(0, 60)
        .map((selection) => {
          const count = Math.min(limit, hash(`${settings.region}${settings.delay}${selection}`) % 60);
          return { selection, count, message: '', usable: count >= 10 };
        });
    },
    async superSuggest(settings: SimSettings, own: boolean, count: number, pool?: 'atom' | 'powerPool' | 'both', combosOnly?: boolean): Promise<{ selections: string[]; combos: string[] }> {
      gate();
      await new Promise((r) => setTimeout(r, 500));
      const n = Math.max(1, Math.min(count, 60));
      if (combosOnly) {
        const combos = [63, 126, 252, 378, 504].slice(0, n).map((w) =>
          `s = generate_stats(alpha); c = self_corr(s.returns, ${w}); p = if_else(c == 1, nan, c); (0.001 + max(1 - reduce_max(p), 0)) * sigmoid(ts_ir(s.returns, ${w})) / (1 + ts_std_dev(s.returns, 126))`);
        return { selections: [], combos };
      }
      if (pool) {
        const atom = 'in(classifications, "ATOM")';
        const power = 'in(classifications, "POWER_POOL")';
        const condition = pool === 'atom' ? atom : pool === 'powerPool' ? power : `(${atom} || ${power})`;
        const selections = Array.from({ length: n }, (_, i) => `(${own ? 'own' : '!own'} && ${condition} && turnover < ${(0.15 + 0.03 * i).toFixed(2)}) * (1 - self_correlation)`);
        return { selections, combos: [] };
      }
      const pre = own ? 'own && ' : '';
      const fields = ['sharpe', 'fitness', 'returns', 'margin', 'drawdown', 'turnover', 'self_corr'];
      const selections = Array.from({ length: n }, (_, i) => `(${pre}${fields[(hash(`${settings.region}${i}`)) % fields.length]} > 0.${5 + (i % 4)}) * rank(fitness)`);
      const combos = Array.from({ length: n }, (_, i) => `sigmoid(ts_mean(s.returns, ${[63, 126, 252][i % 3]})) / (1 + ts_std_dev(s.returns, ${[126, 252, 378][i % 3]}))`);
      return { selections: [...new Set(selections)], combos: [...new Set(combos)] };
    },
    async superOsRerun(alphaId: string): Promise<GateRecord> {
      gate();
      await new Promise((r) => setTimeout(r, 700));
      const n = 12 + (hash(alphaId) % 30);
      const full = 1.6 + (hash(`${alphaId}f`) % 80) / 100;
      const retention = 0.25 + (hash(`${alphaId}r`) % 70) / 100;
      const os = full * retention;
      return {
        gate: 'os-rerun',
        class: 'local',
        value: retention,
        threshold: 0.5,
        passed: retention >= 0.5 && os > 0,
        detail: `${n} of ${n} listed component(s) with daily PnL: equal-weight Sharpe ${full.toFixed(2)} over 1260 days, ${os.toFixed(2)} counting each only from its OS start (${180 + (hash(alphaId) % 300)} days)`,
        at: Date.now(),
      };
    },
    async superQueue(selections, combos, sweep, settings, label): Promise<Queued[]> {
      gate();
      const keep = (v: string[], d: string) => (v.map((x) => x.trim()).filter(Boolean).length ? v.map((x) => x.trim()).filter(Boolean) : [d]);
      const grid = [];
      for (const selection of selections.map((s) => s.trim()).filter(Boolean))
        for (const combo of keep(combos, '1'))
          for (const universe of keep(sweep.universes, settings.universe))
            for (const neutralization of keep(sweep.neutralizations, String(settings.neutralization)))
              grid.push({ kind: 'SUPER' as const, expression: '', selection, combo, label: label ?? null, settings: { ...settings, universe, neutralization } });
      if (!grid.length) throw { kind: 'invalid', message: 'add at least one selection' };
      if (grid.length > 200) throw { kind: 'invalid', message: `${grid.length} SuperAlphas is more than 200 at once; narrow the selections, combos or sweep` };
      return simQueue(grid, false);
    },
  };
}
