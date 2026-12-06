import type { HarnessOptions, HarnessReport, PyBatch, PyBatchItem, PyBatchRequest, PyBenchDraft, PyDiagnostic, PyDirection, PyGeneration, PyKit, PyReport, PyTranslation, SimSettings } from './types';

/** Why a Python alpha is not sent: the queue's own words. */

const GROUPS = new Set(['market', 'sector', 'industry', 'subindustry', 'exchange', 'country', 'currency']);

/** `data=["a", "b"]` (or `store=[…]`) from a decorator line; null when it lists none. */
function declared(line: string, key: 'data' | 'store'): string[] | null {
  const m = new RegExp(`\\b${key}\\s*=\\s*\\[([^\\]]*)\\]`).exec(line);
  if (!m) return null;
  return [...m[1].matchAll(/["']([^"']+)["']/g)].map((x) => x[1]);
}

/**
 * The browser preview's stand-in for the Python checks: the same rules, in BRAIN's form, read
 * line by line (the desktop app runs the full checks in Rust and the harness with your own Python).
 */
export function pyCheckLocal(source: string): PyReport {
  const lines = source.split('\n');
  const d: PyDiagnostic[] = [];
  const add = (code: string, severity: 'error' | 'warning', line: number, message: string, fix: string | null = null) => d.push({ code, severity, message, line, fix });
  const decorated = lines.map((l, i) => [l.trim(), i + 1] as const).filter(([l]) => l.startsWith('@alpha'));
  if (!decorated.length) add('PY0001', 'error', 1, 'No function is decorated with `@alpha`: BRAIN runs the one that is.', '@alpha(data=["close"], store=[]) above `def my_alpha(data, store):`');
  if (decorated.length > 1) add('PY0001', 'error', decorated[1][1], `${decorated.length} functions are decorated with \`@alpha\`; BRAIN runs exactly one.`);
  if (!lines.some((l) => /^from\s+brain\.alphas\s+import\s+alpha\b/.test(l.trim()))) add('PY0012', 'error', 1, '`alpha` is used but never imported.', 'from brain.alphas import alpha');
  const dataList = decorated.length ? declared(decorated[0][0], 'data') : null;
  const storeList = decorated.length ? declared(decorated[0][0], 'store') : null;
  if (decorated.length && !dataList) add('PY0053', 'warning', decorated[0][1], 'The decorator lists no data: BRAIN loads the fields named in `@alpha(data=[...])`.', '@alpha(data=["close"], store=[])');
  let fn: string | null = null;
  let defIndent = -1;
  const fields: string[] = [];
  const stores = new Set<string>();
  let masked = false;
  const floatNames = new Set<string>();
  lines.forEach((raw, i) => {
    const l = raw.replace(/#.*$/, '');
    const n = i + 1;
    const indent = raw.length - raw.trimStart().length;
    if (fn && l.trim() && indent <= defIndent && !/^\s*(def|@)/.test(l)) defIndent = -2;
    const imp = /^\s*(?:import\s+([\w.]+)|from\s+([\w.]+)\s+import)/.exec(l);
    if (imp) {
      const m = imp[1] ?? imp[2];
      if (m !== 'brain.alphas' && m !== 'numpy' && !m.startsWith('numpy.')) add('PY0003', 'error', n, `\`${m}\` cannot be imported in the alpha cell: BRAIN allows \`brain.alphas\` and NumPy.`, 'remove the import');
    }
    const def = /^\s*def\s+(\w+)\s*\(([^)]*)\)/.exec(l);
    if (def && !fn && lines.slice(0, i).some((x) => x.trim().startsWith('@alpha'))) {
      fn = def[1];
      defIndent = indent;
      const params = def[2].split(',').map((x) => x.trim()).filter(Boolean);
      if (params.join(',') !== 'data,store') add('PY0002', 'error', n, `The alpha takes \`(${params.join(', ')})\`; BRAIN calls it with \`(data, store)\`.`, 'def my_alpha(data, store):');
    }
    for (const m of l.matchAll(/\bdata\.(\w+)|\bdata\[['"](\w+)['"]\]/g)) {
      const f = m[1] ?? m[2];
      if (f === 'universe') {
        if (/~\s*data\.universe/.test(l) && /=\s*np\.nan/.test(l)) masked = true;
        continue;
      }
      if (!fields.includes(f)) fields.push(f);
    }
    for (const m of l.matchAll(/\bstore\.(\w+)/g)) if (m[1] !== 'extend') stores.add(m[1]);
    for (const m of l.matchAll(/\bdata\.(\w+)\[\s*-\s*(\d+)\s*\]/g)) {
      if (Number(m[2]) >= 2 && !/shape\[0\]|len\(/.test(source)) add('PY0057', 'warning', n, `\`data.${m[1]}[-${m[2]}]\` needs ${m[2]} days of history: the lookback setting must be at least ${m[2]}.`, 'set the lookback to at least N, or guard: if data.FIELD.shape[0] < N: …');
    }
    if (/\bdata\.\w+(\[[^\]]*\])+\s*[-+*/]?=(?!=)/.test(l) || /\bdata\.\w+\s*[-+*/]=/.test(l)) add('PY0006', 'error', n, 'Data arrays are read-only: changing one fails on BRAIN.', 'copy first: x = data.FIELD.copy()');
    const ext = /\bstore\.extend\((.*)\)/.exec(l);
    if (ext && ext[1].split(',').some((a) => !/^\s*(\w+\s*=\s*)?np\.(float|int|uint)\d+\(/.test(a))) add('PY0004', 'error', n, '`store.extend` values must be NumPy scalars (np.float32(…)).', 'np.float32(…)');
    const assigned = /^\s*(\w+)\s*=(?!=)(.*)$/.exec(l);
    if (assigned) {
      if (/float32/.test(assigned[2])) floatNames.add(assigned[1]);
      else floatNames.delete(assigned[1]);
    }
    const ret = /^\s*return\s+(.*)$/.exec(l);
    if (ret && defIndent >= 0 && indent > defIndent && !/float32/.test(ret[1]) && !floatNames.has(ret[1].trim())) add('PY0008', 'error', n, 'The returned vector is not made float32 ("Alpha vector is not float32").', 'return x.astype(np.float32)');
  });
  if (dataList) {
    for (const f of fields) if (!dataList.includes(f) && !GROUPS.has(f)) add('PY0013', 'error', lines.findIndex((l) => l.includes(`data.${f}`)) + 1, `\`data.${f}\` is read but not listed in \`@alpha(data=[...])\`: BRAIN loads only the fields listed.`, `@alpha(data=[${[...dataList, f].map((x) => `"${x}"`).join(', ')}], store=[])`);
    for (const f of dataList) if (!fields.includes(f)) add('PY0055', 'warning', decorated[0][1], `\`${f}\` is listed in the decorator but never read.`);
  }
  if (storeList) for (const s of stores) if (!storeList.includes(s)) add('PY0056', 'warning', decorated[0][1], `\`store.${s}\` is used but not listed in \`@alpha(store=[...])\`.`);
  if (fn && !masked) add('PY0054', 'warning', decorated[0]?.[1] ?? 1, 'Instruments outside the universe are not set to NaN.', 'alpha_values[~data.universe[-1].astype(bool)] = np.nan');
  d.sort((a, b) => a.line - b.line);
  return { diagnostics: d, function: fn, fields, lines: lines.length };
}

export async function pyHarnessLocal(source: string, options: HarnessOptions): Promise<HarnessReport> {
  const r = pyCheckLocal(source);
  const first = r.diagnostics.find((x) => x.severity === 'error');
  if (first) return { ok: false, python: null, numpy: null, daysRun: 0, meanMs: null, maxMs: null, nanShare: null, error: { kind: 'exception', message: `${first.code}: ${first.message}`, day: null, line: first.line }, warnings: [] };
  return { ok: true, python: 'preview', numpy: 'preview', daysRun: options.days, meanMs: 0.4, maxMs: 1.1, nanShare: 0.03, error: null, warnings: ['Preview: nothing ran. The desktop app runs the alpha with your own Python and NumPy.'] };
}

const RANK = `def cross_sectional_rank(values: npt.NDArray[np.float32]) -> npt.NDArray[np.float32]:
    """Today's rank across instruments, from 0 to 1; NaN stays NaN."""
    ranked = np.full_like(values, np.nan, dtype=np.float32)
    valid = ~np.isnan(values)
    count = int(np.sum(valid))
    if count > 1:
        order = np.argsort(values[valid])
        ranks = np.empty(count, dtype=np.float32)
        ranks[order] = np.arange(count, dtype=np.float32) / np.float32(count - 1.0)
        ranked[valid] = ranks
    elif count == 1:
        ranked[valid] = np.float32(0.5)
    return ranked.astype(np.float32)
`;

const CHANGE = `def time_gap_change(
    current_values: npt.NDArray[np.float32],
    past_values: npt.NDArray[np.float32],
) -> npt.NDArray[np.float32]:
    """The change between two days, NaN where either is missing."""
    output = np.full_like(current_values, np.nan, dtype=np.float32)
    valid = ~np.isnan(current_values) & ~np.isnan(past_values)
    output[valid] = current_values[valid] - past_values[valid]
    return output.astype(np.float32)
`;

function cell(name: string, idea: string, fields: string[], helpers: string[], need: number, body: string): string {
  const first = fields[0];
  return `from brain.alphas import alpha\nimport numpy as np\nimport numpy.typing as npt\n\n\nLOOKBACK_DAYS = ${need}\n\n\n${helpers.join('\n\n')}\n\n@alpha(data=[${fields.map((f) => `"${f}"`).join(', ')}], store=[])\ndef ${name}(data, store) -> npt.NDArray[np.float32]:\n    # ${idea}\n    if data.${first}.shape[0] < LOOKBACK_DAYS:\n        return np.full(data.${first}.shape[1], np.nan, dtype=np.float32)\n\n${body}\n    alpha_values[~data.universe[-1].astype(bool)] = np.nan\n\n    return alpha_values.astype(np.float32)\n`;
}

/** The preview's drafts: a few of the desktop app's shapes, in BRAIN's form. */
export function pyGenerateLocal(fields: string[], count: number, seed: number, ai: boolean): PyGeneration {
  const chosen = [...new Set(fields.map((f) => f.trim()).filter((f) => /^[A-Za-z_]\w*$/.test(f)))];
  const skipped = fields.filter((f) => f.trim() && !/^[A-Za-z_]\w*$/.test(f.trim())).map((f) => `${f}: not a field name Python can read`);
  if (!chosen.length) return { drafts: [], fields: [], skipped, aiError: 'choose at least one matrix field to draft from' };
  const out: PyBenchDraft[] = [];
  const short = (f: string) => f.toLowerCase().replace(/[^a-z0-9]+/g, '_').slice(0, 24);
  const gaps = [1, 5, 10, 20];
  for (let k = 0; out.length < Math.min(12, Math.max(1, count)) && k < 60; k++) {
    const i = (seed + k) >>> 0;
    const a = chosen[i % chosen.length];
    const b = chosen[(i + 1) % chosen.length];
    const g = gaps[(i >> 1) % gaps.length];
    const shape = (i * 7 + seed) % 4;
    let d: Omit<PyBenchDraft, 'report' | 'by'>;
    if (shape === 0) {
      const name = `level_rank_${short(a)}`;
      const idea = `Instruments ranked by today's ${a}.`;
      d = { name, idea, fields: [a], lookback: 1, code: cell(name, idea, [a], [RANK], 1, `    signal = data.${a}[-1].astype(np.float32)\n    alpha_values = cross_sectional_rank(signal)\n`) };
    } else if (shape === 1 || (shape === 3 && a === b)) {
      const name = `change_rank_${short(a)}_${g}d`;
      const idea = `Instruments ranked by how much ${a} rose over ${g} ${g === 1 ? 'day' : 'days'}.`;
      d = { name, idea, fields: [a], lookback: g + 1, code: cell(name, idea, [a], [CHANGE, RANK], g + 1, `    signal = data.${a}\n    change = time_gap_change(signal[-1].astype(np.float32), signal[-${g + 1}].astype(np.float32))\n    alpha_values = cross_sectional_rank(change)\n`) };
    } else if (shape === 2) {
      const name = `reversal_${short(a)}_${g}d`;
      const idea = `Bets against the ${g}-day move in ${a}: what rose most is sold.`;
      d = { name, idea, fields: [a], lookback: g + 1, code: cell(name, idea, [a], [CHANGE, RANK], g + 1, `    signal = data.${a}\n    change = time_gap_change(signal[-1].astype(np.float32), signal[-${g + 1}].astype(np.float32))\n    alpha_values = cross_sectional_rank(-change)\n`) };
    } else {
      const name = `spread_rank_${short(a)}_${short(b)}`;
      const idea = `Ranked ${a} less ranked ${b}: high on the first, low on the second.`;
      d = { name, idea, fields: [a, b], lookback: 1, code: cell(name, idea, [a, b], [RANK], 1, `    first = cross_sectional_rank(data.${a}[-1].astype(np.float32))\n    second = cross_sectional_rank(data.${b}[-1].astype(np.float32))\n    alpha_values = (first - second).astype(np.float32)\n`) };
    }
    if (!out.some((o) => o.name === d.name)) out.push({ ...d, by: 'rules', report: pyCheckLocal(d.code) });
  }
  return { drafts: out, fields: chosen, skipped, aiError: ai ? 'Preview: no AI here; the rules drafted these. The desktop app asks the AI Engineer for half of them.' : null };
}

/** The preview's translation: the shape of the desktop app's, for a plain `rank(-ts_delta(f, d))`. */
export function pyTranslateLocal(expression: string): PyTranslation {
  const m = /^\s*rank\(\s*-\s*ts_delta\(\s*(\w+)\s*,\s*(\d+)\s*\)\s*\)\s*$/.exec(expression);
  if (!m) {
    const ops = [...new Set(expression.match(/[a-z_]+(?=\()/g) ?? [])];
    return { code: null, by: null, lookback: 1, report: null, rules: { code: null, lookback: 1, fields: [], unsupported: ops.length ? ops : ['the expression'], notes: [] }, aiNotes: null, aiError: 'Preview: only rank(-ts_delta(field, days)) translates here; the desktop app translates the common operators and asks the AI Engineer for the rest.' };
  }
  const [, f, d] = m;
  const n = Number(d);
  const code = `from brain.alphas import alpha\nimport numpy as np\n\n\n@alpha(data=["${f}"], store=[])\ndef translated(data, store):\n    # Translated by Pitwall's rules from the Fast Expression:\n    #   ${expression.trim()}\n    if data.${f}.shape[0] <= ${n}:\n        return np.full(data.${f}.shape[1], np.nan, dtype=np.float32)\n    move = data.${f}[-1] - data.${f}[-${n + 1}]\n    alpha_values = ((-move).argsort().argsort() / max(1, data.${f}.shape[1] - 1)).astype(np.float32)\n    alpha_values[~data.universe[-1].astype(bool)] = np.nan\n    return alpha_values.astype(np.float32)\n`;
  return { code, by: 'rules', lookback: n + 1, report: pyCheckLocal(code), rules: { code, lookback: n + 1, fields: [f], unsupported: [], notes: [] }, aiNotes: null, aiError: null };
}

/** The lookback a Python alpha's code states (`# lookback: N`, `LOOKBACK_DAYS = N`). */
export function statedLookback(code: string): number | null {
  const m = /^\s*(?:# lookback:\s*|LOOKBACK_DAYS\s*=\s*)(\d+)/m.exec(code);
  return m ? Number(m[1]) : null;
}

const KIT_DIRECTIONS: PyDirection[] = [
  { name: 'reversion', about: 'Short-term overreaction that tends to reverse.', decay: 3, neutralization: 'MARKET', ideas: [['-rank(ts_delta(X, 5))', '5-day move reverses'], ['-ts_zscore(X, 20)', 'stretched against its own month'], ['-rank(X / ts_mean(X, 20) - 1)', 'distance from the 20-day mean']] },
  { name: 'momentum', about: 'Medium-term trends that persist.', decay: 2, neutralization: 'MARKET', ideas: [['rank(ts_sum(returns, 120) - ts_sum(returns, 20))', '6-month momentum skipping the last month'], ['ts_rank(X, 120)', 'near its 6-month high']] },
  { name: 'volume', about: 'Price and volume together, and liquidity.', decay: 4, neutralization: 'MARKET', ideas: [['-ts_corr(rank(X), rank(Y), 10)', 'price-volume divergence']] },
  { name: 'volatility', about: 'The low-risk anomaly and volatility regimes.', decay: 4, neutralization: 'MARKET', ideas: [['-rank(ts_std_dev(returns, 20))', 'low volatility does better']] },
  { name: 'value', about: 'Cheap against expensive: fundamentals scaled by size.', decay: 0, neutralization: 'SECTOR', ideas: [['rank(X / cap)', 'fundamental yield']] },
  { name: 'quality', about: 'Profitability, efficiency, balance-sheet strength.', decay: 0, neutralization: 'SECTOR', ideas: [['rank(X / Y)', 'a fundamental ratio']] },
  { name: 'growth', about: 'Improving fundamentals.', decay: 0, neutralization: 'SECTOR', ideas: [['rank(ts_delta(X, 63) / abs(ts_delay(X, 63)))', 'quarterly growth']] },
  { name: 'analyst', about: "Estimate revisions and analysts' sentiment.", decay: 2, neutralization: 'SECTOR', ideas: [['rank(ts_delta(X, 22) / abs(ts_delay(X, 22)))', 'monthly revision']] },
  { name: 'sentiment', about: 'News, social and event data.', decay: 4, neutralization: 'MARKET', ideas: [['rank(ts_mean(X, 5))', 'recent tone']] },
  { name: 'model', about: 'Vendor model scores and risk factors.', decay: 2, neutralization: 'MARKET', ideas: [['ts_rank(X, 60)', 'the score against its own history']] },
  { name: 'ml', about: 'Clustering, PCA and Fourier denoising (ideas only Python can express).', decay: 3, neutralization: 'MARKET', ideas: [['cluster_neutralize(-ts_mean(returns, 5), returns, d=60, k=20, refresh=20)', 'reversal against correlation peers']] },
  { name: 'explore', about: 'A first look at any dataset.', decay: 2, neutralization: 'MARKET', ideas: [['rank(X)', 'level'], ['ts_rank(X, 60)', 'against its own history'], ['-rank(ts_delta(X, 5))', 'recent change reverses']] },
];

export function pyKitLocal(): PyKit {
  return {
    directions: KIT_DIRECTIONS,
    operators: [
      ['ts_mean', 'time-series', 'ts_mean(x, d=20)', 'Mean over d days.'],
      ['ts_rank', 'time-series', 'ts_rank(x, d=20, constant=0.0)', 'Where today sits in the last d days, 0..1.'],
      ['rank', 'cross-sectional', 'rank(x)', 'Cross-sectional rank 0..1, ties averaged.'],
      ['group_neutralize', 'group', 'group_neutralize(x, group)', 'x minus its group mean.'],
      ['hump', 'stateful', 'hump(x, hump=0.01)', "Hold yesterday's value unless the change exceeds hump × sum(|x|)."],
    ],
  };
}

/** A batch in the preview: each idea filled with the fields, as code the desktop app compiles. */
export function pyBatchLocal(req: PyBatchRequest): PyBatch {
  if (!req.settings) throw { code: 'invalid', message: 'choose the scope the alphas run in' };
  const ideas: { expr: string; why: string; origin: string; neutralization?: string; decay?: number }[] = [];
  for (const d of req.directions ?? []) {
    const dir = KIT_DIRECTIONS.find((x) => x.name === d);
    dir?.ideas.forEach(([expr, why]) => ideas.push({ expr, why, origin: `direction:${d}`, neutralization: dir.neutralization, decay: dir.decay }));
  }
  (req.expressions ?? []).filter((e) => e.trim()).forEach((e) => ideas.push({ expr: e.trim(), why: 'your idea', origin: 'yours' }));
  if (req.refineTrials?.length) ideas.push({ expr: '-(rank(ts_delta(close, 5)))', why: 'flipped: Sharpe was -1.40', origin: 'refine' });
  if (!ideas.length) throw { code: 'invalid', message: 'choose at least one direction, idea, grid or result to refine' };
  const fields = req.fields?.length ? req.fields : ['close', 'volume'];
  const items: PyBatchItem[] = [];
  const want = Math.max(1, Math.min(500, req.count ?? 20));
  for (let k = 0; items.length < want && k < want * 4; k++) {
    const idea = ideas[k % ideas.length];
    const f = fields[Math.floor(k / ideas.length) % fields.length];
    const g = fields[(Math.floor(k / ideas.length) + 1) % fields.length];
    const expression = idea.expr.replace(/\bX\b/g, f).replace(/\bY\b/g, g);
    if (items.some((i) => i.expression === expression)) continue;
    const lookback = Math.max(5, ...[...expression.matchAll(/,\s*(\d+)\)/g)].map((m) => Number(m[1])));
    const code = `# expression: ${idea.expr}\n# resolved:   ${expression}\n# lookback:   ${lookback}\n# (preview: the desktop app compiles this with the operator kit)\nfrom brain.alphas import alpha\nimport numpy as np\n\n\n@alpha(data=[${[...new Set([f, g])].map((x) => `"${x}"`).join(', ')}], store=[])\ndef a_preview_${items.length + 1}(data, store):\n    v = -data.${f}[-1].copy()\n    v[~data.universe[-1].astype(bool)] = np.nan\n    return v.astype(np.float32)\n`;
    const settings = { ...req.settings, language: 'PYTHON', neutralization: req.neutralizations?.[items.length % (req.neutralizations.length || 1)] ?? idea.neutralization ?? req.settings.neutralization, decay: req.decays?.[items.length % (req.decays.length || 1)] ?? idea.decay ?? req.settings.decay, lookback } as SimSettings;
    items.push({ expression, code, lookback, fields: [...new Set([f, g])].filter((x) => code.includes(x)), operators: [...new Set([...expression.matchAll(/([a-z_]+)\(/g)].map((m) => m[1]))], why: idea.why, origin: idea.origin, settings, report: pyCheckLocal(code), warnings: [] });
  }
  return { items, notes: items.length < want ? [`${items.length} of ${want} made: the ideas and fields ran out`] : [] };
}
