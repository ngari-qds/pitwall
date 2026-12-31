import { describe, expect, it } from 'vitest';
import { isEnabled, isLocked, lockedFeatures } from './features';

describe('feature locking', () => {
  it('locks the China lab by default and leaves ordinary features enabled', () => {
    expect(isLocked('ladder')).toBe(false);
    expect(isEnabled('ladder')).toBe(true);
    expect(isLocked('LADDER')).toBe(false);
    expect(isLocked('china-lab')).toBe(true);
    expect(lockedFeatures()).toEqual(['china-lab']);
  });
});
