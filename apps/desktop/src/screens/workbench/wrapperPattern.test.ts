import { describe, expect, it } from 'vitest';
import { wrapperPattern } from './PythonBench';

describe('wrapperPattern', () => {
  it('turns a one-input operator usage into a compose pattern', () => {
    expect(wrapperPattern('rank(x)')).toBe('rank(_)');
    expect(wrapperPattern('abs(x)')).toBe('abs(_)');
  });

  it('fills a window placeholder with a default', () => {
    expect(wrapperPattern('ts_rank(x, d)')).toBe('ts_rank(_, 20)');
    expect(wrapperPattern('ts_mean(x, days)')).toBe('ts_mean(_, 20)');
  });

  it('keeps a keyword argument with its own default', () => {
    expect(wrapperPattern('ts_decay_linear(x, d, dense=false)')).toBe('ts_decay_linear(_, 20, dense=false)');
  });

  it('rejects operators that take a second data input or cannot be written one-input', () => {
    expect(wrapperPattern('divide(x, y)')).toBeNull();
    expect(wrapperPattern('not an operator')).toBeNull();
    expect(wrapperPattern('constant()')).toBeNull();
  });
});
