import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { WriteRequest, Written } from '../ipc';

// A window with storage and events, as the app has (the tests run without a browser).
const store = new Map<string, string>();
const events: string[] = [];
vi.stubGlobal('window', {
  localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v), removeItem: (k: string) => store.delete(k) },
  dispatchEvent: (e: CustomEvent<string>) => events.push(e.detail),
});
vi.stubGlobal('CustomEvent', class<T> { detail: T; constructor(_t: string, o: { detail: T }) { this.detail = o.detail; } });

let answer: (w: Written) => void = () => {};
const asked = vi.fn((_r: WriteRequest) => new Promise<Written>((res) => (answer = res)));
vi.mock('../ipc', () => ({ api: { aiWrite: (r: WriteRequest) => asked(r) }, errorMessage: String }));
vi.mock('react-hot-toast', () => ({ default: { success: vi.fn(), error: vi.fn() } }));

const { lastWrite, markPlaced, pendingWrite, startWrite } = await import('./aiWrites');
const req = { kind: 'superalpha', settings: {}, idea: '' } as unknown as WriteRequest;
const draft = { expression: '', selection: 'own && turnover < 0.3', combo: '1', rationale: '', preflight: {} } as unknown as Written['drafts'][number];

describe('AI writes outlive the screen that asked', () => {
  beforeEach(() => {
    store.clear();
    events.length = 0;
    asked.mockClear();
  });

  it('keeps the drafts until the bench places them, and never asks twice at once', async () => {
    const a = startWrite('superalpha', req, 'in Selections');
    const b = startWrite('superalpha', req, 'in Selections');
    expect(b).toBe(a);
    expect(asked).toHaveBeenCalledTimes(1);
    expect(pendingWrite('superalpha')).toBe(a);
    answer({ drafts: [draft], dropped: 1, crew: 'ai', error: null });
    await a;
    expect(pendingWrite('superalpha')).toBeNull();
    expect(events).toEqual(['superalpha']);
    const w = lastWrite('superalpha');
    expect(w?.drafts).toHaveLength(1);
    expect(w?.placed).toBe(false);
    expect(w?.note).toContain('1 of its drafts');
    markPlaced('superalpha');
    expect(lastWrite('superalpha')?.placed).toBe(true);
  });
});
