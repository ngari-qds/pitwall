import { describe, expect, it } from 'vitest';
import { previewWriteup, splitExpression } from './previewWriteup';
import type { AlphaRow } from './types';

describe('the preview write-up', () => {
  it('splits nested calls into steps, innermost first', () => {
    const s = splitExpression('-ts_max(vec_range(oth416_topic_14), 90)');
    expect(s.steps.map((x) => x.code)).toEqual(['vec_range(oth416_topic_14)', 'ts_max(step1, 90)']);
    expect(s.resultLine).toBe('-step2');
    expect(s.fields).toEqual(['oth416_topic_14']);
    expect(splitExpression('rank(close) - rank(close)').steps).toHaveLength(1);
  });

  it('drafts, refuses a draft with gaps, and queues a complete one', async () => {
    const alpha = { alphaId: 'ABC1', region: 'USA', delay: 1, code: '-ts_max(vec_range(oth416_topic_14), 90)', is: null } as unknown as AlphaRow;
    const api = previewWriteup(() => undefined, () => [alpha]);
    expect((await api.writeupView('ABC1')).state).toBe('none');
    const v = await api.writeupWrite('ABC1');
    expect(v.state).toBe('drafted');
    expect(v.problems).toEqual([]);
    expect(v.code).toContain('/*\nHYPOTHESIS: ');
    expect(v.name.startsWith('USA_D1_')).toBe(true);
    const broken = await api.writeupSave('ABC1', { ...v.draft, idea: '' });
    expect(broken.problems).toContain('Idea is empty');
    await expect(api.writeupQueue('ABC1')).rejects.toThrow(/fix the draft first/);
    await api.writeupSave('ABC1', v.draft);
    expect((await api.writeupQueue('ABC1')).state).toBe('queued');
  });
});
