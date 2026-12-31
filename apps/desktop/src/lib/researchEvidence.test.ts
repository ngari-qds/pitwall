import { describe, expect, it } from 'vitest';
import { evaluate, factorResiduals, matched, shadowComparison } from './researchEvidence';

describe('research evidence', () => {
  it('aligns actual dates without filling gaps and requires additive units for paired deltas', () => {
    const a = { days: [1, 2, 4], values: [7, 3, 2] }, b = { days: [2, 3, 4], values: [2, 9, 1] };
    expect(matched([a, b])).toEqual({ days: [2, 4], rows: [[3, 2], [2, 1]] });
    const days = Array.from({ length: 100 }, (_, i) => i);
    const source = { days, values: days.map((i) => Math.sin(i)) };
    const gain = { days, values: source.values.map((x) => x + 1) };
    expect(evaluate([source, gain]).interval).toBeNull();
    const measured = evaluate([source, gain], undefined, undefined, true);
    expect(measured.interval?.low).toBeCloseTo(1);
    expect(measured.interval?.high).toBeCloseTo(1);
    expect(measured.lag.find((x) => x.offset === 0)?.rho).toBeCloseTo(1);
  });

  it('scores strictly forward factor residuals and caps a shadow portfolio using prior dates', () => {
    const days = Array.from({ length: 300 }, (_, i) => i);
    const x = { days, values: days.map((i) => Math.sin(i * 0.9)) };
    const z = { days, values: days.map((i) => Math.cos(i * 0.32)) };
    const book = { days, values: x.values.map((value, i) => 2 * value + z.values[i]) };
    const result = factorResiduals([book, x, z], 150);
    expect(result?.beta).toBeCloseTo(2);
    expect(result?.n).toBe(150);
    expect(shadowComparison([book, x, z], 150)?.cappedReplacement?.standaloneWeight).toBe(0.5);
    expect(shadowComparison([book, x, z])?.cappedReplacement).toBeNull();
  });
});
