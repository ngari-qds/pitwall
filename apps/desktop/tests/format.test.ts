import { describe, expect, it } from 'vitest';
import { fmtAgo, fmtDuration, fmtInt, shortHash } from '../src/lib/format';

describe('format', () => {
  it('formats durations like a pit board', () => {
    expect(fmtDuration(4 * 3600)).toBe('4h 00m');
    expect(fmtDuration(3 * 3600 + 12 * 60 + 59)).toBe('3h 12m');
    expect(fmtDuration(45 * 60)).toBe('45m');
    expect(fmtDuration(30)).toBe('under a minute');
    expect(fmtDuration(0)).toBe('expired');
    expect(fmtDuration(-5)).toBe('expired');
  });

  it('says how long ago', () => {
    const now = 1_800_000_000_000;
    expect(fmtAgo(now - 10_000, now)).toBe('just now');
    expect(fmtAgo(now - 12 * 60_000, now)).toBe('12 min ago');
    expect(fmtAgo(now - 3 * 3_600_000, now)).toBe('3 h ago');
    expect(fmtAgo(now - 3 * 86_400_000, now)).toBe('3 days ago');
    expect(fmtAgo(now + 60_000, now)).toBe('just now');
  });

  it('formats counts and hashes', () => {
    expect(fmtInt(2413)).toBe('2,413');
    expect(shortHash('f9f719bfde7bf0b92f39e9')).toBe('f9f719bfde7b…');
    expect(shortHash('abc')).toBe('abc');
  });
});
