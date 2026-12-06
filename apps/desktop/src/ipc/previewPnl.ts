// Synthetic daily PnL for the browser preview: deterministic, with the structure real alphas have.
// Each alpha's daily return mixes a family factor, a data-field factor, a factor shared only by
// identical code (so true near-duplicates correlate around 0.8) and fat-tailed noise.

import type { AlphaRow, Series } from './types';
import { DAY_MS } from '../lib/series';

const BOOK = 20_000_000;
const DAILY_VOL = 0.009; // of book: about 14% a year
const DAYS = 2520;

/** Mulberry32: small, fast, good enough for illustration. */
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

function hash(text: string): number {
  let h = 2166136261;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 16777619);
  return h >>> 0;
}

/** Standard normal draws (Box–Muller). */
function normals(seed: string, n: number): Float64Array {
  const next = rng(hash(seed));
  const out = new Float64Array(n);
  for (let i = 0; i < n; i += 2) {
    const u = Math.max(next(), 1e-12);
    const v = next();
    const r = Math.sqrt(-2 * Math.log(u));
    out[i] = r * Math.cos(2 * Math.PI * v);
    if (i + 1 < n) out[i + 1] = r * Math.sin(2 * Math.PI * v);
  }
  return out;
}

/** The last `DAYS` weekdays up to 30 Sep 2026, as day numbers. */
const TRADING_DAYS: number[] = (() => {
  const days: number[] = [];
  for (let d = Date.UTC(2026, 8, 30) / DAY_MS; days.length < DAYS; d--) {
    const weekday = new Date(d * DAY_MS).getUTCDay();
    if (weekday !== 0 && weekday !== 6) days.push(d);
  }
  return days.reverse();
})();

const factors = new Map<string, Float64Array>();
const factor = (key: string) => {
  let f = factors.get(key);
  if (!f) {
    f = normals(key, DAYS);
    factors.set(key, f);
  }
  return f;
};

// Loadings: family 0.35, field 0.30, identical code 0.80; the rest is the alpha's own noise.
const [A, B, C] = [0.35, 0.3, 0.8];
const D = Math.sqrt(Math.max(0, 1 - A * A - B * B - C * C));
// About 2% of days are shocks, skewed to the downside (fat tails, negative skew, as in real books):
// 1.5% of days the own-noise term is 2.8× larger and the day is a loss, 0.5% it is 2.2× larger.
const [P_DOWN, K_DOWN, P_UP, K_UP] = [0.015, 2.8, 0.005, 2.2];
const VAR_DOWN = A * A + B * B + C * C + (D * K_DOWN) ** 2;
const VAR_UP = A * A + B * B + C * C + (D * K_UP) ** 2;
// The shocks' mean and spread, so the drift can be set for the intended Sharpe.
const SHOCK_MEAN = -P_DOWN * Math.sqrt(VAR_DOWN) * Math.sqrt(2 / Math.PI);
const SHOCK_SD = Math.sqrt((1 - P_DOWN - P_UP) + P_DOWN * VAR_DOWN + P_UP * VAR_UP - SHOCK_MEAN ** 2);

/** A plausible daily PnL for `alpha`; its expected annualised Sharpe equals the listed IS Sharpe. */
export function syntheticPnl(alpha: AlphaRow): Series {
  const fam = factor(`family:${alpha.familyHash ?? alpha.alphaId}`);
  const field = factor(`field:${/\((\w+),/.exec(alpha.code ?? '')?.[1] ?? alpha.alphaId}`);
  const code = factor(`code:${alpha.code ?? alpha.alphaId}`);
  const own = normals(`own:${alpha.alphaId}`, DAYS);
  const shock = rng(hash(`shock:${alpha.alphaId}`));
  const sharpe = alpha.is?.sharpe ?? 0.5;
  const sigma = (BOOK * DAILY_VOL) / SHOCK_SD;
  const drift = (sharpe / Math.sqrt(252)) * SHOCK_SD - SHOCK_MEAN;
  const values = new Array<number>(DAYS);
  for (let t = 0; t < DAYS; t++) {
    const s = shock();
    const k = s < P_DOWN ? K_DOWN : s < P_DOWN + P_UP ? K_UP : 1;
    const z = A * fam[t] + B * field[t] + C * code[t] + D * own[t] * k;
    values[t] = Math.round(sigma * (drift + (s < P_DOWN ? -Math.abs(z) : z)));
  }
  return { days: TRADING_DAYS, values };
}
