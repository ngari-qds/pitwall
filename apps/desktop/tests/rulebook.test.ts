import { describe, expect, it } from 'vitest';
import { viewFromWire } from '../src/ipc/rulebook';

describe('the rulebook from the core', () => {
  it('reads the TOML names the core sends, and tolerates missing lists', () => {
    const v = viewFromWire({
      book: {
        version: '2026.10.1',
        threshold: [{ id: 'sharpe.d1', check: 'LOW_SHARPE', op: '>=', value: 1.25, source: 'BRAIN' }],
        rule: [{ id: 'r', setting: 'neutralization', text: 't', source: 's' }],
        prior: [{ category: 'pv', neutralization: ['MARKET'], reason: 'r', source: 's' }],
        note: [{ regions: ['CHN'], text: 'n', source: 's' }],
        ladder: { fail: 0.5, lowTurnoverFactor: 1, lowTurnoverBelow: 0, source: 's' },
      },
      edits: [],
      skipped: [],
      stale: [],
    });
    expect(v.book.thresholds).toHaveLength(1);
    expect(v.book.thresholds[0].regions).toEqual([]);
    expect(v.book.rules[0].regions).toEqual([]);
    expect(v.book.priors[0].neutralization).toEqual(['MARKET']);
    expect(v.book.settings).toEqual([]);
    expect(v.book.notes).toHaveLength(1);
    expect(v.book.ladder?.pass).toEqual([]);
    // The screens' own spelling is accepted too (the preview uses it).
    expect(viewFromWire({ book: { version: 'x', thresholds: [] } }).book.thresholds).toEqual([]);
    expect(viewFromWire(null).book.version).toBe('?');
  });
});
