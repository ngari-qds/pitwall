// Pure helpers over a daily series (days since 1970-01-01 UTC, daily PnL in USD). Shared by the PnL
// chart, its table view and the browser preview core.

import type { Series } from '../ipc/types';

export const DAY_MS = 86_400_000;

/** The calendar year of a day number. */
export const yearOf = (day: number) => new Date(day * DAY_MS).getUTCFullYear();

const dayFormat = new Intl.DateTimeFormat('en-GB', { timeZone: 'UTC', day: 'numeric', month: 'short', year: 'numeric' });
/** "12 Oct 2026". */
export const fmtDay = (day: number) => dayFormat.format(new Date(day * DAY_MS));

/** Running sum of daily PnL. */
export function cumulative(values: readonly number[]): number[] {
  const out = new Array<number>(values.length);
  let sum = 0;
  for (let i = 0; i < values.length; i++) {
    sum += values[i];
    out[i] = sum;
  }
  return out;
}

/** Annualised Sharpe of daily PnL (mean / sample sd × √252); null under two days or with no variation. */
export function annualSharpe(values: readonly number[]): number | null {
  const n = values.length;
  if (n < 2) return null;
  const mean = values.reduce((s, v) => s + v, 0) / n;
  const variance = values.reduce((s, v) => s + (v - mean) ** 2, 0) / (n - 1);
  return variance > 0 ? (mean / Math.sqrt(variance)) * Math.sqrt(252) : null;
}

/** Largest fall of cumulative PnL from a running peak, as a positive USD amount (0 if it never fell). */
export function maxDrawdown(values: readonly number[]): number {
  let sum = 0;
  let peak = 0;
  let worst = 0;
  for (const v of values) {
    sum += v;
    peak = Math.max(peak, sum);
    worst = Math.max(worst, peak - sum);
  }
  return worst;
}

export interface YearStats {
  year: number;
  days: number;
  pnl: number;
  sharpe: number | null;
  maxDrawdown: number;
}

/** One row per calendar year, oldest first. */
export function yearly(series: Series): YearStats[] {
  const rows: YearStats[] = [];
  let start = 0;
  for (let i = 1; i <= series.days.length; i++) {
    if (i === series.days.length || yearOf(series.days[i]) !== yearOf(series.days[start])) {
      const slice = series.values.slice(start, i);
      rows.push({
        year: yearOf(series.days[start]),
        days: slice.length,
        pnl: slice.reduce((s, v) => s + v, 0),
        sharpe: annualSharpe(slice),
        maxDrawdown: maxDrawdown(slice),
      });
      start = i;
    }
  }
  return rows;
}

/** Pearson correlation of two equally long arrays; null when either has no variation. */
export function pearson(a: readonly number[], b: readonly number[]): number | null {
  const n = Math.min(a.length, b.length);
  if (n < 2) return null;
  let ma = 0;
  let mb = 0;
  for (let i = 0; i < n; i++) {
    ma += a[i];
    mb += b[i];
  }
  ma /= n;
  mb /= n;
  let sab = 0;
  let saa = 0;
  let sbb = 0;
  for (let i = 0; i < n; i++) {
    const x = a[i] - ma;
    const y = b[i] - mb;
    sab += x * y;
    saa += x * x;
    sbb += y * y;
  }
  return saa > 0 && sbb > 0 ? sab / Math.sqrt(saa * sbb) : null;
}

/** "$1.24M", "−$310K", "$950". Proper minus sign; for axis ticks and labels. */
export function fmtUsd(v: number, digits?: number): string {
  const sign = v < 0 ? '−' : '';
  const a = Math.abs(v);
  if (a >= 1e9) return `${sign}$${(a / 1e9).toFixed(digits ?? 2)}B`;
  if (a >= 1e6) return `${sign}$${(a / 1e6).toFixed(digits ?? 2)}M`;
  if (a >= 1e3) return `${sign}$${(a / 1e3).toFixed(digits ?? 0)}K`;
  return `${sign}$${a.toFixed(0)}`;
}

/**
 * Round tick values that bracket [lo, hi]: the first is at or below `lo` and the last at or above `hi`,
 * so they double as the axis domain. Steps are 1, 2 or 5 × 10^k, chosen as d3 does for about `count` ticks.
 */
export function niceTicks(lo: number, hi: number, count = 5): number[] {
  if (!Number.isFinite(lo) || !Number.isFinite(hi)) return [];
  if (lo === hi) {
    lo -= 1;
    hi += 1;
  }
  const raw = (hi - lo) / Math.max(1, count);
  const power = Math.floor(Math.log10(raw));
  const error = raw / 10 ** power;
  const step = (error >= Math.sqrt(50) ? 10 : error >= Math.sqrt(10) ? 5 : error >= Math.SQRT2 ? 2 : 1) * 10 ** power;
  const ticks: number[] = [];
  for (let i = Math.floor(lo / step); i <= Math.ceil(hi / step); i++) {
    const t = Number((i * step).toPrecision(12));
    ticks.push(t === 0 ? 0 : t);
  }
  return ticks;
}
