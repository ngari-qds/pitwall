import { describe, expect, it } from 'vitest';
import { isEnabled, isLocked, lockedFeatures } from './features';

describe('feature locking', () => {
  it('locks nothing when the build sets no flavour', () => {
    // In the test runner __PITWALL_LOCKED__ is not defined, so every feature is present.
    expect(isLocked('ladder')).toBe(false);
    expect(isEnabled('ladder')).toBe(true);
    expect(isLocked('LADDER')).toBe(false);
    expect(lockedFeatures()).toEqual([]);
  });
});
