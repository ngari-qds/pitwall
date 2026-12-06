import { describe, expect, it } from 'vitest';
import type { ScopeField } from '../../ipc';
import { suggestFields } from './PythonBench';

const f = (id: string, over: Partial<ScopeField> = {}): ScopeField => ({ id, kind: 'MATRIX', description: null, datasetId: 'd', category: 'c', coverage: 0.8, userCount: 0, alphaCount: 0, meaning: 'level', reducer: null, notSignal: null, ...over });

describe('suggestFields', () => {
  it('puts untouched, well-covered data first and leaves bookkeeping out', () => {
    const got = suggestFields([
      f('d_seq_id', { notSignal: 'an id, a sequence number or an update flag', coverage: 1 }),
      f('d_report_date', { meaning: 'date or time', coverage: 1 }),
      f('d_half', { userCount: 3, coverage: 0.99 }),
      f('d_thin', { coverage: 0.4 }),
      f('d_best', { coverage: 0.93 }),
    ]).map((x) => x.id);
    expect(got).toEqual(['d_best', 'd_thin', 'd_half']);
  });
});
