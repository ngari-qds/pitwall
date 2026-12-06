import { beforeEach, describe, expect, it, vi } from 'vitest';

// A window with storage and events, as the app has (the tests run without a browser).
const store = new Map<string, string>();
const heard: { type: string; detail: unknown }[] = [];
vi.stubGlobal('window', {
  localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v), removeItem: (k: string) => store.delete(k) },
  dispatchEvent: (e: { type: string; detail: unknown }) => heard.push({ type: e.type, detail: e.detail }),
});
vi.stubGlobal('CustomEvent', class<T> { type: string; detail: T; constructor(t: string, o: { detail: T }) { this.type = t; this.detail = o.detail; } });

const { recall, remember, runJob } = await import('./kept');

describe('generation that outlives its screen', () => {
  beforeEach(() => {
    store.clear();
    heard.length = 0;
  });

  it('stores what landed where the screen reads it, and marks it as not taken yet', async () => {
    let answer: (v: string[]) => void = () => {};
    const start = vi.fn(() => new Promise<string[]>((res) => (answer = res)));
    const land = (ideas: string[]) => remember('workbench.invent.ideas', ideas);
    const a = runJob('invent', start, land);
    const b = runJob('invent', start, land);
    expect(b).toBe(a);
    expect(start).toHaveBeenCalledTimes(1);
    // Nobody is on the screen: the result still lands in its store.
    answer(['rank(close)', 'zscore(volume)']);
    await a;
    expect(recall<string[]>('workbench.invent.ideas')).toEqual(['rank(close)', 'zscore(volume)']);
    expect(recall<boolean>('landed.invent')).toBe(true);
    expect(heard.some((e) => e.type === 'pw:remember' && (e.detail as { key: string }).key === 'workbench.invent.ideas')).toBe(true);
    expect(heard.filter((e) => e.type === 'pw:job').length).toBe(2);
  });

  it('a failure lands nothing and reaches the caller', async () => {
    const land = vi.fn();
    await expect(runJob('python.drafts', () => Promise.reject(new Error('busy')), land)).rejects.toThrow('busy');
    expect(land).not.toHaveBeenCalled();
    expect(recall('landed.python.drafts')).toBeNull();
  });
});
