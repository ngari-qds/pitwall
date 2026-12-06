import { describe, expect, it } from 'vitest';
import { annualSharpe, cumulative, fmtDay, fmtUsd, maxDrawdown, niceTicks, pearson, yearly } from '../src/lib/series';
import { syntheticPnl } from '../src/ipc/previewPnl';
import type { AlphaRow } from '../src/ipc/types';

const day = (y: number, m: number, d: number) => Date.UTC(y, m - 1, d) / 86_400_000;

describe('series helpers', () => {
  it('accumulates, measures drawdown and Sharpe', () => {
    expect(cumulative([1, -2, 3])).toEqual([1, -1, 2]);
    expect(maxDrawdown([5, -2, -4, 1, 10])).toBe(6);
    expect(maxDrawdown([1, 2, 3])).toBe(0);
    expect(annualSharpe([1, 1, 1])).toBeNull();
    expect(annualSharpe([1, 3])).toBeCloseTo((2 / Math.SQRT2) * Math.sqrt(252), 9);
  });

  it('splits by calendar year', () => {
    const rows = yearly({ days: [day(2024, 12, 30), day(2024, 12, 31), day(2025, 1, 2)], values: [100, -50, 25] });
    expect(rows.map((r) => [r.year, r.days, r.pnl])).toEqual([
      [2024, 2, 50],
      [2025, 1, 25],
    ]);
    expect(rows[0].maxDrawdown).toBe(50);
    expect(rows[1].sharpe).toBeNull();
  });

  it('formats days and dollars', () => {
    expect(fmtDay(20738)).toBe('12 Oct 2026');
    expect(fmtUsd(1_240_000)).toBe('$1.24M');
    expect(fmtUsd(-310_400)).toBe('−$310K');
    expect(fmtUsd(950)).toBe('$950');
    expect(fmtUsd(2_000_000, 0)).toBe('$2M');
  });

  it('picks round ticks', () => {
    expect(niceTicks(0, 10, 5)).toEqual([0, 2, 4, 6, 8, 10]);
    // The ticks bracket the data, so they serve as the axis domain.
    expect(niceTicks(-1.3e6, 4.1e6, 5)).toEqual([-2e6, -1e6, 0, 1e6, 2e6, 3e6, 4e6, 5e6]);
    expect(niceTicks(0.1, 0.7, 3)).toEqual([0, 0.2, 0.4, 0.6, 0.8]);
    expect(niceTicks(3, 3)).toEqual([2, 2.5, 3, 3.5, 4]);
  });

  it('correlates', () => {
    expect(pearson([1, 2, 3], [2, 4, 6])).toBeCloseTo(1, 12);
    expect(pearson([1, 2, 3], [3, 2, 1])).toBeCloseTo(-1, 12);
    expect(pearson([1, 1, 1], [1, 2, 3])).toBeNull();
  });
});

describe('synthetic preview PnL', () => {
  const alpha = (id: string, code: string, family: string, sharpe: number): AlphaRow => ({
    alphaId: id,
    kind: 'REGULAR',
    region: 'USA',
    delay: 1,
    universe: 'TOP3000',
    neutralization: 'INDUSTRY',
    code,
    selection: null,
    combo: null,
    status: 'UNSUBMITTED',
    dateCreated: null,
    dateSubmitted: null,
    color: null,
    category: null,
    description: null,
    name: null,
    tags: [],
    familyHash: family,
    is: { sharpe, fitness: null, turnover: null, returns: null, drawdown: null, margin: null, longCount: null, shortCount: null, pnl: null },
  });

  it('is deterministic, weekday-only, and has the structure real alphas have', () => {
    const a = syntheticPnl(alpha('A', 'rank(ts_mean(close, 10))', 'mean', 1.5));
    expect(syntheticPnl(alpha('A', 'rank(ts_mean(close, 10))', 'mean', 1.5))).toEqual(a);
    expect(a.days).toHaveLength(2520);
    expect(a.days.every((d) => ![0, 6].includes(new Date(d * 86_400_000).getUTCDay()))).toBe(true);
    // The realised Sharpe of one 10-year path is within about 2 standard errors (0.32) of the target.
    expect(Math.abs((annualSharpe(a.values) ?? 0) - 1.5)).toBeLessThan(0.7);

    const twin = syntheticPnl(alpha('B', 'rank(ts_mean(close, 10))', 'mean', 1.5));
    const cousin = syntheticPnl(alpha('C', 'rank(ts_mean(volume, 20))', 'mean', 1.5));
    const stranger = syntheticPnl(alpha('D', '-rank(ts_delta(returns, 5))', 'delta', 1.5));
    expect(pearson(a.values, twin.values)).toBeGreaterThan(0.7);
    expect(pearson(a.values, cousin.values)).toBeLessThan(0.3);
    expect(Math.abs(pearson(a.values, stranger.values) ?? 1)).toBeLessThan(0.2);
  });
});
