import type { AlphaRow, Anatomy, Api, DecorrelateOriginal, DecorrelateRow, DecorrelateVariant, GeneticSite, GeneticSpec, ReworkGoal, SimSettings } from './types';

type DecorrelateApi = Pick<Api, 'decorrelateCandidates' | 'decorrelatePlan' | 'decorrelateCompare' | 'decorrelateChecks' | 'decorrelateGenetic' | 'decorrelateFieldSwaps'>;

/** The label the variants of an alpha are queued under, as in the desktop app. */
export const decorrelateLabel = (alphaId: string, goal: ReworkGoal = 'correlation') => (goal === 'correlation' ? `decorrelate · ${alphaId}` : `${goal} · ${alphaId}`);

/** Whether a result passes the bars other than BRAIN's checks, as the desktop app reads them. */
export const passesBars = (r: { sharpe: number | null; fitness: number | null; turnover: number | null; returns?: number | null; drawdown?: number | null }) =>
  (r.sharpe ?? 0) >= 1.25 && (r.fitness ?? 0) >= 1 && r.turnover != null && r.turnover >= 0.01 && r.turnover <= 0.7 && r.returns != null && r.drawdown != null && Math.abs(r.drawdown) < r.returns;

const GROUPS = new Set(['subindustry', 'industry', 'sector', 'market', 'country', 'exchange', 'currency']);
const WORDS = new Set(['nan', 'inf', 'true', 'false', 'long', 'short', 'gaussian', 'uniform', 'cauchy']);

/** The data fields an expression reads, as the desktop app reads them (not a call, a keyword's value, an assigned name or a grouping). */
export function previewFields(expression: string): string[] {
  const assigned = new Set([...expression.matchAll(/(?:^|;)\s*([A-Za-z_]\w*)\s*=(?!=)/g)].map((m) => m[1]));
  const out: string[] = [];
  for (const m of expression.replace(/\b[A-Za-z_]\w*\s*=\s*[A-Za-z_]\w*/g, ' ').matchAll(/\b([A-Za-z_]\w*)\b(?!\s*\()/g)) {
    const id = m[1];
    if (!assigned.has(id) && !GROUPS.has(id) && !WORDS.has(id.toLowerCase()) && !/^\d/.test(id) && !out.includes(id)) out.push(id);
  }
  return out;
}

const hash = (s: string) => {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619) >>> 0;
  return h / 4294967295;
};

/** The final expression of a program and what comes before it. */
function splitFinal(src: string): [string, string] {
  const parts = src.split(';');
  const last = parts.pop() ?? '';
  return [parts.length ? `${parts.join(';')};` : '', last.trim()];
}

/** The preview's stand-in for a goal's wraps and settings (the desktop app takes the account's operators). */
export function previewGoalVariants(expression: string, goal: ReworkGoal, settings: SimSettings): DecorrelateVariant[] {
  const [head, f] = splitFinal(expression);
  if (!f) return [];
  const tvr = 'the same signal, traded less: positions change only as fast as the wrap lets them';
  const dd = 'the same signal, with its worst days weighing less: losses are cut before they compound';
  const wrap = (v: Omit<DecorrelateVariant, 'method'>): DecorrelateVariant => ({ ...v, method: 'wrap' });
  const out: DecorrelateVariant[] =
    goal === 'turnover'
      ? [
          // ts_decay_linear is blacklisted from alpha creation; ts_mean carries the smooth wrap.
          ...[5, 10, 20].map((d) => wrap({ kind: 'smooth', expression: `ts_mean(${f}, ${d})`, change: `wrapped in ts_mean: its average over ${d} days`, why: tvr })),
          wrap({ kind: 'hold', expression: `hump(${f}, hump=0.01)`, change: 'wrapped in hump: changes only past a threshold', why: tvr }),
          wrap({ kind: 'hold', expression: `hump(${f}, hump=0.05)`, change: 'wrapped in hump: changes only past a threshold', why: tvr }),
          wrap({ kind: 'target', expression: `ts_target_tvr_decay(${f}, lambda_min=0, lambda_max=1, target_tvr=0.1)`, change: 'wrapped in ts_target_tvr_decay: decayed to a target turnover', why: tvr }),
        ]
      : goal === 'drawdown'
        ? [
            wrap({ kind: 'clip', expression: `winsorize(${f}, std=3)`, change: 'wrapped in winsorize: tails clipped', why: dd }),
            wrap({ kind: 'clip', expression: `truncate(${f}, maxPercent=0.05)`, change: 'wrapped in truncate: no position over 5%', why: dd }),
            wrap({ kind: 'bound', expression: `tanh(${f})`, change: 'wrapped in tanh: squashed', why: dd }),
            // ts_decay_linear is blacklisted from alpha creation; ts_mean carries the smooth wrap.
            ...[5, 10, 20].map((d) => wrap({ kind: 'smooth', expression: `ts_mean(${f}, ${d})`, change: `wrapped in ts_mean: its average over ${d} days`, why: dd })),
          ]
        : [];
  const mapped = out.map((v) => ({ ...v, expression: `${head}${head ? ' ' : ''}${v.expression}` }));
  return [...mapped, ...previewSettings(expression, goal, settings)];
}

/** The alpha as it is, with settings that serve the goal. */
function previewSettings(expression: string, goal: ReworkGoal, settings: SimSettings): DecorrelateVariant[] {
  const s = (change: string, why: string, next: SimSettings): DecorrelateVariant => ({ kind: 'settings', method: 'settings', expression, change, why, settings: next });
  if (goal === 'turnover') return [Math.max(1, settings.decay) * 2, settings.decay + 10].map((decay) => s(`decay ${settings.decay} → ${decay}`, 'BRAIN averages the positions over more days, so they change less from day to day', { ...settings, decay }));
  if (goal === 'drawdown')
    return [
      s(`truncation ${settings.truncation} → ${settings.truncation / 2}`, 'no stock weighs as much, so one stock’s bad day costs less', { ...settings, truncation: settings.truncation / 2 }),
      s(`neutralization ${settings.neutralization} → INDUSTRY`, 'bets within finer groups, so a move of a whole sector or industry costs less', { ...settings, neutralization: 'INDUSTRY' }),
    ];
  return ['MARKET', 'SECTOR', 'INDUSTRY']
    .filter((n) => n !== settings.neutralization)
    .map((n) => s(`neutralization ${settings.neutralization} → ${n}`, 'the same code against other peers: what moves with the market, sector or industry is taken out differently', { ...settings, neutralization: n }));
}

/** The preview's stand-in for the rewrites (the desktop app checks each in the alpha's scope). Only the alpha's own field. */
export function previewVariants(expression: string, field?: string | null): DecorrelateVariant[] {
  const [head, f] = splitFinal(expression);
  if (!f || (f.match(/\(/g) ?? []).length !== (f.match(/\)/g) ?? []).length) return [];
  const x = field && previewFields(expression).includes(field) ? field : previewFields(expression)[0];
  const inner = /^rank\((.*)\)$/.exec(f)?.[1];
  const r = (v: Omit<DecorrelateVariant, 'method'>): DecorrelateVariant => ({ ...v, method: 'rewrite' });
  const out: DecorrelateVariant[] = [
    r({ kind: 'history', expression: `ts_rank(${f}, 63, constant=0)`, change: 'ranked against its own last 63 days', why: 'it compares each stock with itself over time instead of with other stocks today' }),
    r({ kind: 'history', expression: `ts_zscore(${f}, 126)`, change: 'z-scored against its own last 126 days', why: 'a time-series view of the same signal' }),
    r({ kind: 'smooth', expression: `ts_mean(${f}, 10)`, change: 'averaged over 10 days', why: 'it trades the trend of the signal: lower turnover and other days’ PnL' }),
    r({ kind: 'group', expression: `group_neutralize(${f}, subindustry)`, change: 'neutralized within subindustry', why: 'it bets on stocks against their peers only' }),
    r({ kind: 'group', expression: `group_rank(${f}, industry)`, change: 'ranked within industry', why: 'industry-wide moves no longer drive it' }),
    r({ kind: 'shape', expression: inner ? `zscore(${inner})` : `rank(${f}, rate=2)`, change: inner ? 'z-scored instead of ranked' : 'ranked', why: 'other weights at the extremes' }),
    r({ kind: 'shape', expression: `signed_power(zscore(${f}), 2)`, change: 'extremes stretched', why: 'concentrates on the strongest names' }),
    r({ kind: 'shape', expression: `winsorize(${f}, std=3)`, change: 'clipped at 3 standard deviations', why: 'a few extreme days stop dominating its PnL' }),
  ];
  if (x) {
    out.push(r({ kind: 'factor', expression: `vector_neut(${f}, ts_mean(${x}, 63))`, change: `the slow trend of ${x} taken out (vector_neut)`, why: 'much of what correlates alphas on the same data is its common part; taking it out leaves what is particular to this idea' }));
    out.push(r({ kind: 'factor', expression: `regression_neut(${f}, rank(${x}))`, change: `the plain level of ${x} taken out (regression_neut)`, why: 'what every alpha on this field shares is its level; taking it out leaves this idea' }));
    out.push(r({ kind: 'condition', expression: `trade_when(ts_std_dev(${x}, 5) > ts_std_dev(${x}, 63), ${f}, -1)`, change: `traded only while ${x} moves more than usual`, why: 'it changes positions on fewer, more eventful days, so its daily PnL follows other days' }));
  }
  const w = /,\s*(\d+)\s*\)/.exec(f)?.[1];
  if (w) out.push(r({ kind: 'horizon', expression: f.replace(new RegExp(`,\\s*${w}\\s*\\)`), `, ${Number(w) * 2})`), change: `${w}-day window made ${Number(w) * 2} days`, why: 'the same mechanism over another horizon' }));
  // The whole alpha through every one-input operator (the desktop app takes the account's list).
  const why = 'the same signal through another operator: how it is spread across stocks and days changes, and so does what it correlates with';
  const wraps: [string, string, string][] = [
    ['ts_rank', `ts_rank(${f}, 5, constant=0)`, 'its rank over time over 5 days'],
    ['sigmoid', `sigmoid(${f})`, 'squashed'],
    ['ts_backfill', `ts_backfill(${f}, 21, k=1)`, 'gaps filled from its past over 21 days'],
    ['ts_std_dev', `ts_std_dev(${f}, 63)`, 'its volatility over 63 days'],
    ['one_side', `one_side(${f}, side=long)`, 'the long side only'],
    ['one_side', `one_side(${f}, side=short)`, 'the short side only'],
    ['ts_entropy', `ts_entropy(${f}, 126)`, 'how disordered it has been over 126 days'],
    ['tanh', `tanh(${f})`, 'squashed'],
    ['ts_ir', `ts_ir(${f}, 252)`, 'its information ratio over 252 days'],
    ['inverse', `inverse(${f})`, 'the reciprocal'],
  ];
  for (const [op, e, how] of wraps) out.push({ kind: 'wrap', method: 'wrap', expression: e, change: `wrapped in ${op}: ${how}`, why });
  return out.map((v) => ({ ...v, expression: `${head}${head ? ' ' : ''}${v.expression}` }));
}

/** Families the preview knows, for its stand-in of genetic engineering. */
const FAMILY: Record<string, string[]> = {
  // ts_decay_linear is blacklisted from alpha creation, so it is never offered as a replacement.
  'Time Series': ['ts_mean', 'ts_median', 'ts_rank', 'ts_zscore', 'ts_delta', 'ts_std_dev', 'ts_sum', 'ts_av_diff', 'ts_ir', 'ts_skewness', 'ts_scale'],
  'Cross Sectional': ['rank', 'zscore', 'scale', 'normalize', 'winsorize', 'quantile', 'truncate'],
  Group: ['group_rank', 'group_zscore', 'group_neutralize', 'group_scale', 'group_normalize'],
  Arithmetic: ['abs', 'sign', 's_log_1p', 'signed_power'],
};
const familyOf = (op: string) => Object.entries(FAMILY).find(([, ops]) => ops.includes(op))?.[0] ?? null;

/** The preview's reading of an expression: its calls, parents before children, and their shapes. */
export function previewAnatomy(expression: string): Anatomy {
  const sites: GeneticSite[] = [];
  const re = /([A-Za-z_]\w*)\s*\(/g;
  for (const m of expression.matchAll(re)) {
    const op = m[1];
    // The call's own arguments, to the matching bracket.
    let depth = 0;
    let end = m.index! + m[0].length;
    for (let i = end; i < expression.length; i++) {
      if (expression[i] === '(') depth++;
      if (expression[i] === ')') {
        if (depth === 0) { end = i; break; }
        depth--;
      }
    }
    const inner = expression.slice(m.index! + m[0].length, end);
    const parts: string[] = [];
    let d = 0, cur = '';
    for (const ch of inner) {
      if (ch === '(') d++;
      if (ch === ')') d--;
      if (ch === ',' && d === 0) { parts.push(cur.trim()); cur = ''; } else cur += ch;
    }
    if (cur.trim()) parts.push(cur.trim());
    const keywords = parts.filter((p) => /^[A-Za-z_]\w*\s*=/.test(p));
    const positional = parts.filter((p) => !/^[A-Za-z_]\w*\s*=/.test(p));
    const lookback = positional.find((p) => /^\d+$/.test(p));
    const group = positional.find((p) => GROUPS.has(p)) ?? null;
    const inputs = positional.filter((p) => !/^\d+(\.\d+)?$/.test(p) && !GROUPS.has(p)).length;
    const family = familyOf(op);
    const shape = [`${inputs} input${inputs === 1 ? '' : 's'}`, ...(lookback ? [`lookback ${lookback}`] : []), ...(group ? [`group ${group}`] : []), ...keywords].join(' · ');
    const replacements = Object.entries(FAMILY).flatMap(([cat, ops]) => ops.filter((o) => o !== op).map((o) => ({ operator: o, category: cat, sameFamily: cat === family, moreInputs: false })));
    replacements.sort((a, b) => Number(b.sameFamily) - Number(a.sameFamily) || a.operator.localeCompare(b.operator));
    const text = `${op}(${inner})`;
    sites.push({ index: sites.length, operator: op, category: family, inputs, lookback: lookback ? Number(lookback) : null, group, keywords, shape, text: text.length > 60 ? `${text.slice(0, 59)}…` : text, replacements: inputs === 1 ? replacements : [] });
  }
  return { fields: previewFields(expression), sites };
}

/** The preview's stand-in for breeding: each chosen site's operator swapped by name. */
export function previewGenetic(expression: string, spec: GeneticSpec): DecorrelateVariant[] {
  const a = previewAnatomy(expression);
  const chosen = a.sites.filter((s) => (!spec.sites.length || spec.sites.includes(s.index)) && s.replacements.length);
  const options = (s: GeneticSite) => {
    const pick = spec.choices.find((c) => c.site === s.index)?.operator;
    return s.replacements.filter((r) => (pick ? r.operator === pick : !spec.sameFamily || r.sameFamily)).map((r) => r.operator);
  };
  const swap = (e: string, s: GeneticSite, to: string) => {
    const timeSeries = familyOf(to) === 'Time Series';
    const group = familyOf(to) === 'Group';
    const match = [...expression.matchAll(/\b[A-Za-z_]\w*\s*\(/g)][s.index];
    if (!match) return e;
    const at = match.index;
    const argStart = at + match[0].length;
    let depth = 0, end = argStart;
    for (let i = argStart; i < e.length; i++) {
      if (e[i] === '(') depth++;
      if (e[i] === ')') { if (depth === 0) { end = i; break; } depth--; }
    }
    const args = e.slice(argStart, end);
    let d = 0, first = '';
    for (const ch of args) { if (ch === '(') d++; if (ch === ')') d--; if (ch === ',' && d === 0) break; first += ch; }
    const x = first.trim();
    const call = timeSeries ? `${to}(${x}, ${s.lookback ?? 21})` : group ? `${to}(${x}, ${s.group ?? 'subindustry'})` : `${to}(${x})`;
    return `${e.slice(0, at)}${call}${e.slice(end + 1)}`;
  };
  const why = 'the same data and structure carried by other operators: another mechanism, other days’ PnL';
  const out: DecorrelateVariant[] = [];
  const seen = new Set<string>([expression]);
  const keep = (e: string, change: string) => {
    if (!seen.has(e) && out.length < spec.count) { seen.add(e); out.push({ kind: 'genetic', method: 'genetic', expression: e, change, why }); }
  };
  if (spec.mode === 'one') {
    for (let i = 0; out.length < spec.count && i < 40; i++) for (const s of chosen) { const o = options(s)[i]; if (o) keep(swap(expression, s, o), `${s.operator} → ${o}`); }
  } else {
    for (let k = 0; out.length < spec.count && k < spec.count * 4; k++) {
      let e = expression;
      const changes: string[] = [];
      for (const s of [...chosen].reverse()) {
        const ops = options(s);
        if (!ops.length) continue;
        const o = ops[Math.floor(hash(`${spec.seed}:${k}:${s.index}`) * ops.length)];
        e = swap(e, s, o);
        changes.unshift(`${s.operator} → ${o}`);
      }
      keep(e, changes.join('; '));
    }
  }
  return [...out, ...previewFieldSwaps(expression, spec.swapFields ?? [], seen)];
}

function previewFieldSwaps(expression: string, fields: string[], seen = new Set([expression])): DecorrelateVariant[] {
  const own = previewFields(expression);
  const out: DecorrelateVariant[] = [];
  for (const from of own) {
    for (const field of fields) {
      const to = field.trim();
      if (!/^[a-z_]\w*$/i.test(to) || own.includes(to)) continue;
      const code = expression.replace(new RegExp(`\\b${from}\\b`, 'g'), to);
      if (seen.has(code)) continue;
      seen.add(code);
      out.push({ kind: 'field', method: 'field', expression: code, change: `${from} → ${to}`,
        why: 'Evaluate the same structure using another field' });
    }
  }
  return out;
}

export function previewDecorrelate(gate: () => void, alphas: () => AlphaRow[], race: Pick<Api, 'queueTrials'>): DecorrelateApi {
  // Alphas "fetched from BRAIN" by id (the desktop app asks BRAIN; the preview makes one up).
  const fromBrain = new Map<string, AlphaRow>();
  const original = (id: string): DecorrelateOriginal => {
    let a = alphas().find((x) => x.alphaId === id) ?? fromBrain.get(id);
    if (!a) {
      if (!/^[A-Za-z0-9]{5,12}$/.test(id)) throw { kind: 'invalid', message: `BRAIN did not give alpha ${id}: not found (it is not among the alphas stored here either)` };
      const h = hash(id);
      a = { ...alphas()[0], alphaId: id, code: h > 0.5 ? 'group_rank(ts_zscore(est_revisions, 63), subindustry)' : '-rank(ts_mean(returns, 5))', status: 'UNSUBMITTED', is: { ...(alphas()[0]?.is ?? {}), sharpe: 1.2 + h, fitness: 0.9 + h / 2, turnover: 0.2 + h / 3 } } as AlphaRow;
      fromBrain.set(id, a);
    }
    return { returns: a.is?.returns ?? null, drawdown: a.is?.drawdown ?? null, alphaId: a.alphaId, expression: a.code ?? '', settings: ({ instrumentType: 'EQUITY', region: a.region ?? 'USA', delay: a.delay ?? 1, universe: a.universe ?? 'TOP3000', neutralization: a.neutralization ?? 'SUBINDUSTRY', decay: 4, truncation: 0.08, pasteurization: 'ON', unitHandling: 'VERIFY', nanHandling: 'OFF', language: 'FASTEXPR', visualization: false } as unknown as SimSettings), status: a.status ?? null, sharpe: a.is?.sharpe ?? null, fitness: a.is?.fitness ?? null, turnover: a.is?.turnover ?? null, maxLiveRho: 0.55 + hash(id) * 0.3, maxLiveWith: alphas().find((x) => x.status === 'ACTIVE')?.alphaId ?? null };
  };
  const fetched = new Set<string>();
  const checked = new Set<string>();
  return {
    async decorrelateCandidates(limit) {
      gate();
      return alphas()
        .filter((a) => (a.kind ?? 'REGULAR') === 'REGULAR' && a.status === 'UNSUBMITTED' && (a.is?.sharpe ?? 0) >= 1 && a.code)
        .sort((a, b) => (b.is?.sharpe ?? 0) - (a.is?.sharpe ?? 0))
        .slice(0, limit)
        .map((a) => ({ ...original(a.alphaId), maxLiveRho: null, maxLiveWith: null }));
    },
    async decorrelatePlan(alphaId, _refresh, goal = 'correlation', field = null) {
      gate();
      // The desktop app fetches an alpha it does not store from BRAIN; the preview makes one up.
      const o = original(alphaId.trim());
      const anatomy = previewAnatomy(o.expression);
      const own = field && anatomy.fields.includes(field) ? field : anatomy.fields[0] ?? null;
      const variants = goal === 'correlation' ? [...previewVariants(o.expression, own), ...(o.settings ? previewSettings(o.expression, goal, o.settings) : [])] : o.settings ? previewGoalVariants(o.expression, goal, o.settings) : [];
      return { original: o, variants, anatomy, field: own };
    },
    async decorrelateGenetic(alphaId, _goal, spec) {
      gate();
      return previewGenetic(original(alphaId.trim()).expression, spec);
    },
    async decorrelateFieldSwaps(alphaId, fields) {
      gate();
      return previewFieldSwaps(original(alphaId.trim()).expression, fields);
    },
    async decorrelateCompare(alphaId, fetch, goal = 'correlation') {
      gate();
      const o = original(alphaId.trim());
      const label = decorrelateLabel(o.alphaId, goal);
      const trials = (await race.queueTrials(null, 500)).filter((t) => t.label === label);
      if (fetch) for (const t of trials) if (t.alphaId) fetched.add(t.alphaId);
      const rows: DecorrelateRow[] = trials.map((t) => {
        const have = !!t.alphaId && fetched.has(t.alphaId);
        const h = hash(t.expression);
        const row = { trialId: t.id, alphaId: t.alphaId, expression: t.expression, state: t.state, sharpe: t.sharpe, fitness: t.fitness, turnover: t.turnover, returns: t.returns, drawdown: t.drawdown, rhoOriginal: have ? 0.2 + h * 0.6 : null, maxLiveRho: have ? 0.15 + h * 0.55 : null, maxLiveWith: have ? o.maxLiveWith : null, needsPnl: !!t.alphaId && !have };
        const isChecked = !!t.alphaId && checked.has(t.alphaId);
        return { ...row, passesBars: passesBars(row), checked: isChecked, failedChecks: isChecked && h > 0.55 ? ['SELF_CORRELATION'] : [], openChecks: isChecked ? ['PROD_CORRELATION'] : [] };
      });
      const base = Math.abs(o.sharpe ?? 0);
      const key = (r: DecorrelateRow) =>
        goal === 'turnover' ? (r.turnover == null ? 99 : Math.abs(r.sharpe ?? 0) >= 0.8 * base ? r.turnover : 10 + r.turnover) : goal === 'drawdown' ? (r.drawdown != null && r.returns ? Math.abs(r.drawdown) / r.returns : 99) : (r.maxLiveRho ?? 9);
      rows.sort((a, b) => key(a) - key(b));
      const missing = rows.filter((r) => r.needsPnl && r.alphaId).map((r) => r.alphaId as string);
      return { original: o, rows, missingPnl: missing, job: fetch && missing.length ? 'TASK-preview-pnl' : null };
    },
    async decorrelateChecks(alphaId, goal = 'correlation') {
      gate();
      const before = await this.decorrelateCompare(alphaId, false, goal);
      let n = 0;
      for (const r of before.rows) if (r.passesBars && !r.checked && r.alphaId) { checked.add(r.alphaId); n++; }
      return { ...(await this.decorrelateCompare(alphaId, false, goal)), checked: n };
    },
  };
}
