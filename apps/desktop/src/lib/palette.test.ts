import { describe, expect, it } from 'vitest';
import { looksLikeAlphaId, score } from './palette';

describe('command palette matching', () => {
  it('needs every word, and ranks word starts above the middle of a word', () => {
    expect(score('back', 'Back up now')).toBeGreaterThan(score('ack', 'Back up now'));
    expect(score('settings rule', 'Settings · Rulebook')).toBeGreaterThan(0);
    expect(score('settings xyz', 'Settings · Rulebook')).toBe(0);
  });

  it('takes alpha ids for alpha ids, not for words', () => {
    expect(looksLikeAlphaId('A1b2C3d')).toBe(true);
    expect(looksLikeAlphaId('rulebook')).toBe(false);
    expect(looksLikeAlphaId('12345678')).toBe(false);
    expect(looksLikeAlphaId('ab1')).toBe(false);
  });
});
