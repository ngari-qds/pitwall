// Browser preview of the robustness instruments and the research side of the submit checklist.
// Variants "finish" a few seconds after they are queued with made-up Sharpe ratios near the alpha's
// own, so the screens can be developed without BRAIN. The desktop app builds the variants from the
// parsed expression and the account's options, and runs them as linked diagnostic trials.

import type { Api, ChecklistItem, FreeCheck, Hypothesis, Instrument, InstrumentView, RobustVariant, Robustness, Series, SimSettings, Verdict } from './types';
import { WINDOWS } from '../screens/race/variants';
import { annualSharpe, yearly } from '../lib/series';

type RobustApi = Pick<Api, 'robustness' | 'robustnessRun'>;

/** What the preview knows about an alpha. */
export interface PreviewBase {
  expression: string;
  settings: SimSettings;
  sharpe: number | null;
  /** The Workbench trial that produced it, if any. */
  trialId: string | null;
  hypothesisId: string | null;
  description: string | null;
}

const INSTRUMENTS: Instrument[] = ['plateau', 'ablation', 'neutralization', 'universe', 'decay', 'truncation', 'rank', 'delay', 'region'];
const TITLE: Record<Instrument, string> = {
  plateau: 'Plateau',
  ablation: 'Ablation',
  neutralization: 'Neutralization ladder',
  universe: 'Universe ladder',
  rank: 'Rank test',
  delay: 'Delay transfer',
  region: 'Region transfer',
  decay: 'Decay ladder',
  truncation: 'Truncation ladder',
};
const WHY: Record<Instrument, string> = {
  plateau: 'Each window moved to its neighbours on the grid 5, 10, 21, 42, 63, 126, 252. A good idea sits on a plateau; a knife edge is a fitted number.',
  ablation: 'The expression with one part removed at a time. A part whose removal keeps the Sharpe carries nothing: fewer operators and fields are better.',
  neutralization: 'The same alpha under coarser and finer neutralization. Stable Sharpe across the ladder matters more than the best rung.',
  universe: "Smaller universes in the same region. BRAIN's sub-universe test asks for 0.75 × √(sub / universe) × Sharpe.",
  rank: 'rank(alpha) must keep a positive Sharpe: an alpha that only works on raw values is fragile.',
  delay: 'The other delay. A delay-0 alpha should keep some delay-1 performance.',
  region: "The idea in other regions you may use, with the same fields: BRAIN's strongest robustness signal.",
  decay: 'The same alpha with less and more decay. A real signal keeps its Sharpe as it is smoothed; one that needs an exact decay was tuned to it.',
  truncation: "Tighter and looser caps on any one stock's weight. If the Sharpe falls when no stock may weigh much, a few names carry it.",
};
const LADDER = ['MARKET', 'SECTOR', 'INDUSTRY', 'SUBINDUSTRY'];

function hash(s: string): number {
  let h = 2166136261;
  for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
  return h;
}

const universeSize = (u: string) => {
  const m = /^TOP\D*(\d+)/.exec(u);
  return m ? Number(m[1]) : null;
};

/** The first argument of the outermost call, and the call's name (`rank(ts_mean(x, 5))` → `ts_mean(x, 5)`). */
function unwrap(expr: string): { name: string; inner: string } | null {
  const m = /^\s*(-?)([a-z_][a-z0-9_]*)\((.*)\)\s*$/is.exec(expr);
  if (!m) return null;
  let depth = 0;
  const body = m[3];
  for (let i = 0; i < body.length; i++) {
    const c = body[i];
    if (c === '(') depth++;
    else if (c === ')') depth--;
    else if (c === ',' && depth === 0) return { name: m[2], inner: `${m[1]}${body.slice(0, i).trim()}` };
  }
  return { name: m[2], inner: `${m[1]}${body.trim()}` };
}

function plan(b: PreviewBase): Record<Instrument, { label: string; expression: string; settings: SimSettings; threshold: number | null }[]> {
  const out = Object.fromEntries(INSTRUMENTS.map((i) => [i, []])) as unknown as Record<Instrument, { label: string; expression: string; settings: SimSettings; threshold: number | null }[]>;
  const code = b.expression;
  const seen = new Set<string>();
  for (const m of code.matchAll(/\b\d+\b/g)) {
    const n = Number(m[0]);
    const i = WINDOWS.indexOf(n);
    if (i < 0 || seen.has(m[0])) continue;
    seen.add(m[0]);
    for (const j of [i - 1, i + 1]) {
      if (j < 0 || j >= WINDOWS.length) continue;
      out.plateau.push({ label: `window ${n} → ${WINDOWS[j]}`, expression: code.replace(new RegExp(`\\b${n}\\b`, 'g'), String(WINDOWS[j])), settings: b.settings, threshold: null });
    }
  }
  let cur = code;
  for (let k = 0; k < 3; k++) {
    const u = unwrap(cur);
    if (!u || !/[a-z_]/i.test(u.inner)) break;
    out.ablation.push({ label: `without ${u.name}()`, expression: code.replace(cur.trim(), u.inner), settings: b.settings, threshold: null });
    cur = u.inner;
  }
  if (!/^\s*rank\(/.test(code)) out.rank.push({ label: 'rank(alpha)', expression: `rank(${code.trim()})`, settings: b.settings, threshold: null });
  for (const n of LADDER) if (n !== b.settings.neutralization) out.neutralization.push({ label: `neutralization ${n}`, expression: code, settings: { ...b.settings, neutralization: n }, threshold: null });
  const size = universeSize(b.settings.universe);
  if (size)
    for (const u of ['TOP1000', 'TOP500', 'TOP200']) {
      const n = universeSize(u)!;
      if (n < size) out.universe.push({ label: `universe ${u}`, expression: code, settings: { ...b.settings, universe: u }, threshold: b.sharpe == null ? null : 0.75 * Math.sqrt(n / size) * b.sharpe });
    }
  const decay = Number(b.settings.decay ?? 0);
  for (const d of [...new Set([0, Math.floor(decay / 2), Math.max(4, decay * 2), decay + 10])].filter((d) => d !== decay).sort((x, y) => x - y).slice(0, 3)) out.decay.push({ label: `decay ${d}`, expression: code, settings: { ...b.settings, decay: d }, threshold: null });
  for (const t of [0.01, 0.03, 0.1]) if (Math.abs(t - Number(b.settings.truncation ?? 0.08)) > 1e-9) out.truncation.push({ label: `truncation ${t}`, expression: code, settings: { ...b.settings, truncation: t }, threshold: null });
  const other = b.settings.delay === 1 ? 0 : 1;
  out.delay.push({ label: `delay ${other} · ${b.settings.universe}`, expression: code, settings: { ...b.settings, delay: other }, threshold: null });
  for (const [r, u] of [['EUR', 'TOP2500'], ['ASI', 'MINVOL1M'], ['USA', 'TOP3000']] as const) {
    if (r !== b.settings.region && out.region.length < 2) out.region.push({ label: `${r} · D${b.settings.delay} · ${u}`, expression: code, settings: { ...b.settings, region: r, universe: u }, threshold: null });
  }
  return out;
}

/** A made-up Sharpe near the alpha's own, by instrument, stable per variant. */
function madeUp(i: Instrument, base: number, key: string, idx: number): number {
  const h = (hash(key) % 1000) / 1000;
  switch (i) {
    case 'plateau':
      return base * (0.72 + 0.3 * h);
    case 'ablation':
      return idx === 0 ? base * (0.96 + 0.06 * h) : base * (0.3 + 0.3 * h);
    case 'neutralization':
      return base * (0.6 + 0.45 * h);
    case 'universe':
      return base * (0.55 + 0.35 * h);
    case 'rank':
      return base * (0.7 + 0.25 * h);
    case 'delay':
      return base * (0.5 + 0.4 * h);
    case 'region':
      return base * (0.2 + 0.8 * h) - (h > 0.85 ? base : 0);
    case 'decay':
      return base * (0.65 + 0.4 * h);
    case 'truncation':
      return base * (0.45 + 0.6 * h);
  }
}

function verdict(i: Instrument, vs: RobustVariant[], base: number | null, notes: string[]): Verdict {
  if (!vs.length) return { state: 'skip', detail: notes[0] ?? 'nothing to vary' };
  const got = vs.filter((v) => v.state === 'done' && v.sharpe != null) as (RobustVariant & { sharpe: number })[];
  if (!got.length) {
    const running = vs.filter((v) => v.state === 'queued' || v.state === 'running').length;
    return { state: 'pending', detail: running ? `${running} running` : 'not run yet' };
  }
  if (!base) return { state: 'warn', detail: 'the alpha has no in-sample Sharpe to compare with' };
  const partial = got.length === vs.length ? '' : ' (so far)';
  switch (i) {
    case 'plateau': {
      const worst = got.reduce((a, b) => (b.sharpe < a.sharpe ? b : a));
      const score = worst.sharpe / base;
      const state = score >= 0.7 ? 'pass' : score >= 0.4 ? 'warn' : 'fail';
      return { state, detail: `plateau score ${score.toFixed(2)}${partial}: the worst neighbour (${worst.label}) keeps ${Math.round(score * 100)}% of the Sharpe${state === 'fail' ? '; a knife edge' : ''}` };
    }
    case 'ablation': {
      const dead = got.filter((v) => v.sharpe >= 0.95 * base).map((v) => v.label);
      return dead.length ? { state: 'warn', detail: `dead parts${partial}: ${dead.join('; ')}. A simpler alpha does as well.` } : { state: 'pass', detail: `every part carries Sharpe${partial}` };
    }
    case 'neutralization': {
      const all = [...got.map((v) => v.sharpe), base];
      const lo = Math.min(...all);
      const hi = Math.max(...all);
      const text = `Sharpe from ${lo.toFixed(2)} to ${hi.toFixed(2)} across the ladder${partial}`;
      return lo <= 0 ? { state: 'fail', detail: `${text}; the sign does not hold` } : lo < 0.5 * hi ? { state: 'warn', detail: `${text}; it depends on the rung` } : { state: 'pass', detail: text };
    }
    case 'universe': {
      const failing = got.filter((v) => v.threshold != null && v.sharpe < v.threshold);
      return failing.length ? { state: 'fail', detail: `below the sub-universe threshold: ${failing.map((v) => `${v.label} ${v.sharpe.toFixed(2)} < ${v.threshold!.toFixed(2)}`).join('; ')}` } : { state: 'pass', detail: `every smaller universe clears its threshold${partial}` };
    }
    case 'decay': {
      const all = [...got.map((v) => v.sharpe), base];
      const lo = Math.min(...all);
      const hi = Math.max(...all);
      const text = `Sharpe from ${lo.toFixed(2)} to ${hi.toFixed(2)} across decays${partial}`;
      return lo <= 0 ? { state: 'fail', detail: `${text}; the sign does not hold` } : lo < 0.6 * Math.abs(base) ? { state: 'warn', detail: `${text}; it needs its exact decay` } : { state: 'pass', detail: text };
    }
    case 'truncation': {
      const text = got.map((v) => `${v.label} ${v.sharpe.toFixed(2)}`).join(' · ');
      const tight = got.filter((v) => Number(v.settings.truncation) < 0.05).sort((a, b) => a.sharpe - b.sharpe)[0];
      if (tight && tight.sharpe < 0.5 * base) return { state: 'warn', detail: `${text}; under ${tight.label} it keeps ${Math.round((tight.sharpe / base) * 100)}%: a few names carry it` };
      return { state: 'pass', detail: `${text}${partial}` };
    }
    case 'rank':
      return got[0].sharpe > 0 ? { state: 'pass', detail: `rank(alpha) keeps Sharpe ${got[0].sharpe.toFixed(2)}` } : { state: 'fail', detail: `rank(alpha) loses it: Sharpe ${got[0].sharpe.toFixed(2)}` };
    default: {
      const text = got.map((v) => `${v.label} ${v.sharpe.toFixed(2)}`).join(' · ');
      if (got.some((v) => v.sharpe <= 0)) return { state: 'warn', detail: `${text}; it does not travel everywhere` };
      return got.every((v) => v.sharpe >= 0.5 * base) ? { state: 'pass', detail: `${text}${partial}` } : { state: 'warn', detail: `${text}; weaker away from home` };
    }
  }
}

export function previewRobust(
  gate: () => void,
  baseOf: (alphaId: string) => PreviewBase | null,
  pnlOf: (alphaId: string) => Series | undefined,
  ledgerFacts: (trialId: string, hypothesisId: string | null) => { hypothesis: Hypothesis; deflated: number | null; attempts: number } | null,
) {
  /** When each variant was queued, by alpha and request. */
  const runs = new Map<string, number>();
  const keyOf = (alphaId: string, i: Instrument, label: string) => `${alphaId}|${i}|${label}`;

  function view(alphaId: string): Robustness {
    const b = baseOf(alphaId);
    if (!b) throw { kind: 'notFound', message: `alpha ${alphaId} is not in the warehouse` };
    if (!b.expression) throw { kind: 'invalid', message: "robustness instruments vary a regular alpha's expression and settings; a SuperAlpha has none to vary" };
    const p = plan(b);
    const now = Date.now();
    const instruments: InstrumentView[] = INSTRUMENTS.map((i) => {
      const notes: string[] = [];
      if (i === 'rank' && !p.rank.length) notes.push('The alpha is ranked already; the test is its own result.');
      if (i === 'region') notes.push('Preview: the fields are not checked against other regions.');
      const variants: RobustVariant[] = p[i].map((v, idx) => {
        const key = keyOf(alphaId, i, v.label);
        const at = runs.get(key);
        const state = at == null ? null : now - at > 3000 ? 'done' : now - at > 600 ? 'running' : 'queued';
        const sharpe = state === 'done' && b.sharpe != null ? madeUp(i, b.sharpe, key, idx) : null;
        return {
          label: v.label,
          expression: v.expression,
          settings: v.settings,
          requestHash: key,
          threshold: v.threshold,
          state,
          alphaId: state === 'done' ? `PRVRB${(hash(key) % 100000).toString().padStart(5, '0')}` : null,
          sharpe,
          fitness: sharpe == null ? null : sharpe * 0.8,
          turnover: sharpe == null ? null : 0.1 + (hash(key) % 40) / 100,
        };
      });
      return { instrument: i, title: TITLE[i], why: WHY[i], cost: variants.filter((v) => v.state == null).length, variants, notes, verdict: verdict(i, variants, b.sharpe, notes) };
    });
    const free: FreeCheck[] = [{ key: 'retention', label: 'Risk and investability retention', verdict: { state: 'skip', detail: "Preview: BRAIN's risk-neutralised statistics are not simulated" } }];
    const s = pnlOf(alphaId);
    if (s && s.values.length >= 252) {
      const years = yearly(s).filter((y) => y.days >= 60 && y.sharpe != null);
      const last2 = annualSharpe(s.values.slice(-504));
      const full = annualSharpe(s.values);
      const text = `${years.map((y) => `${y.year} ${y.sharpe!.toFixed(2)}`).join(' · ')}${last2 != null ? ` · last two years ${last2.toFixed(2)}` : ''}`;
      const fading = last2 != null && full != null && last2 < 0.5 * full;
      free.push({ key: 'stability', label: 'Time stability', verdict: years.some((y) => y.sharpe! < 0) || fading ? { state: 'warn', detail: `${text}${fading ? '; fading recently' : ''}` } : { state: 'pass', detail: text } });
    } else free.push({ key: 'stability', label: 'Time stability', verdict: { state: 'skip', detail: "Fetch the alpha's daily PnL (Data screen) for yearly Sharpe" } });
    free.push(...previewFreeChecks(s, b.sharpe));
    return { alphaId, expression: b.expression, settings: b.settings, sharpe: b.sharpe, baseTrial: b.trialId, instruments, free, cost: instruments.reduce((n, i) => n + i.cost, 0) };
  }

  const api: RobustApi = {
    async robustness(alphaId) {
      gate();
      return view(alphaId);
    },
    async robustnessRun(alphaId, which) {
      gate();
      const r = view(alphaId);
      const now = Date.now();
      for (const i of r.instruments) if (which.includes(i.instrument)) for (const v of i.variants) if (v.state == null) runs.set(keyOf(alphaId, i.instrument, v.label), now);
      return view(alphaId);
    },
  };

  const item = (key: string, label: string, state: ChecklistItem['state'], detail: string, required = true): ChecklistItem => ({ key, step: null, label, state, detail, fetchedAt: null, required, waivable: true, waiver: null });

  /** The research items of the submit checklist, in the order the desktop app lists them. */
  function items(alphaId: string): { before: ChecklistItem[]; middle: ChecklistItem[]; tail: ChecklistItem[] } {
    const b = baseOf(alphaId);
    const f = b?.trialId ? ledgerFacts(b.trialId, b.hypothesisId) : null;
    const h = f?.hypothesis;
    const before: ChecklistItem[] = [
      !b?.trialId
        ? item('hypothesis', 'A hypothesis is attached', 'fail', 'not simulated through Pitwall, so no hypothesis records why it should work')
        : !h
          ? item('hypothesis', 'A hypothesis is attached', 'fail', 'simulated without a hypothesis; file its trial under one on the Research screen')
          : !h.sealedAt
            ? item('hypothesis', 'A hypothesis is attached', 'fail', `“${h.title}” was never sealed: the plan could still change after the results`)
            : item('hypothesis', 'A hypothesis is attached', 'pass', `“${h.title}”, sealed`),
      h?.testPeriod ? (h.unsealedAt ? item('holdout', 'The held-out period was looked at', 'pass', `${h.testPeriod.replace('..', ' to ')} looked at, on the record`) : item('holdout', 'The held-out period was looked at', 'fail', 'look at the held-out period (Research) and see that it agrees with the rest before submitting')) : item('holdout', 'The held-out period was looked at', 'skip', 'no held-out period was set', false),
    ];
    const after: ChecklistItem[] = [];
    const d = f?.deflated ?? (b?.sharpe != null ? Math.min(0.999, Math.max(0.05, (b.sharpe - 0.9) / 1.2)) : null);
    after.push(d == null ? item('deflated', 'Deflated Sharpe', 'pending', 'no in-sample Sharpe in the warehouse yet; fetch the alpha') : d >= 0.95 ? item('deflated', 'Deflated Sharpe', 'pass', `${Math.round(d * 100)}% against ${f ? "this hypothesis's search" : 'its expression family'}`) : item('deflated', 'Deflated Sharpe', 'fail', `${Math.round(d * 100)}% against ${f ? "this hypothesis's search" : 'its expression family'}; 95% is asked`));
    try {
      const r = view(alphaId);
      for (const [key, label, inst] of [['plateau', 'No knife-edge parameters', 'plateau'], ['ablation', 'No dead parts', 'ablation']] as const) {
        const v = r.instruments.find((i) => i.instrument === inst)!.verdict;
        const state = v.state === 'pending' ? 'pending' : key === 'ablation' && v.state === 'warn' ? 'fail' : v.state;
        after.push(item(key, label, state, v.state === 'pending' ? `${v.detail}; run it from the robustness panel` : v.detail));
      }
    } catch (e) {
      const why = (e as { message?: string }).message ?? 'not available';
      after.push(item('plateau', 'No knife-edge parameters', 'skip', why, false), item('ablation', 'No dead parts', 'skip', why, false));
    }
    const tail: ChecklistItem[] = [
      !b?.description ? item('description', 'A description is written', 'fail', 'no alpha description; write the idea, the data and the operators on BRAIN, then fetch the alpha again') : b.description.length < 100 ? item('description', 'A description is written', 'warn', 'the alpha description is under 100 characters (Power Pool asks for at least that)') : item('description', 'A description is written', 'pass', 'written'),
      item('bestVersion', 'This is the best version', 'skip', 'Preview: siblings are not compared', false),
    ];
    return { before, middle: after, tail };
  }

  return { api, items };
}

/** The free checks the desktop app runs from stored data, for the preview's synthetic PnL. */
function previewFreeChecks(s: Series | undefined, sharpe: number | null): FreeCheck[] {
  const out: FreeCheck[] = [];
  const skip = (key: string, label: string) => out.push({ key, label, verdict: { state: 'skip', detail: "Fetch the alpha's daily PnL (Data screen) for this check" } });
  if (s && s.values.length >= 252) {
    const v = s.values;
    const total = v.reduce((a, b) => a + b, 0);
    const best = [...v].sort((a, b) => b - a).slice(0, 10).reduce((a, b) => a + b, 0);
    const share = total > 0 ? best / total : Infinity;
    out.push({ key: 'concentration', label: 'PnL concentration', verdict: total <= 0 ? { state: 'fail', detail: 'the PnL does not add up to a gain' } : { state: share > 0.8 ? 'fail' : share > 0.4 ? 'warn' : 'pass', detail: `the best 10 of ${v.length} days make ${Math.round(share * 100)}% of the PnL` } });
    let cum = 0, peak = 0, run = 0, longest = 0;
    for (const x of v) {
      cum += x;
      if (cum >= peak) {
        peak = cum;
        run = 0;
      } else longest = Math.max(longest, ++run);
    }
    out.push({ key: 'underwater', label: 'Time under water', verdict: { state: longest > 504 ? 'fail' : longest > 252 ? 'warn' : 'pass', detail: `longest time below its previous high: ${longest} trading days (about ${(longest / 252).toFixed(1)} years)` } });
    const rolling: number[] = [];
    for (let end = 252; end <= v.length; end += 21) {
      const r = annualSharpe(v.slice(end - 252, end));
      if (r != null) rolling.push(r);
    }
    const pos = rolling.filter((x) => x > 0).length / Math.max(1, rolling.length);
    const worst = Math.min(...rolling);
    out.push({ key: 'rolling', label: 'Rolling one-year Sharpe', verdict: { state: pos < 0.6 ? 'fail' : pos < 0.85 || worst < -1 ? 'warn' : 'pass', detail: `positive in ${Math.round(pos * 100)}% of one-year windows; the worst ${worst.toFixed(2)}` } });
  } else {
    skip('concentration', 'PnL concentration');
    skip('underwater', 'Time under water');
    skip('rolling', 'Rolling one-year Sharpe');
  }
  out.push({ key: 'margin', label: 'Cost sensitivity', verdict: { state: 'skip', detail: 'Preview: BRAIN reported no margin for this alpha' } });
  out.push({ key: 'breadth', label: 'Breadth of positions', verdict: { state: 'skip', detail: 'Preview: BRAIN reported no long and short counts for this alpha' } });
  out.push({ key: 'correlation', label: 'Correlation with live alphas', verdict: s ? { state: 'pass', detail: 'strongest with a live alpha: 0.41 (preview)' } : { state: 'skip', detail: "Fetch the alpha's daily PnL (Data screen) to correlate it with your live alphas" } });
  out.push({ key: 'luck', label: 'Selection luck', verdict: sharpe == null ? { state: 'skip', detail: 'No family or in-sample Sharpe to judge selection luck by' } : { state: sharpe > 1.8 ? 'pass' : 'warn', detail: `deflated Sharpe ${Math.min(0.99, Math.max(0.05, (sharpe - 0.9) / 1.2)).toFixed(2)} against its family (preview)` } });
  return out;
}
