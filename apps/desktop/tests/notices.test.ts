import { beforeEach, describe, expect, it, vi } from 'vitest';

const calls: { text: string; id?: string }[] = [];
vi.mock('react-hot-toast', () => {
  const toast = (text: string, opts?: { id?: string }) => {
    calls.push({ text, id: opts?.id });
    return opts?.id ?? 'x';
  };
  toast.dismiss = () => undefined;
  return { default: toast, useToasterStore: () => ({ toasts: [] }) };
});

// A potential-alpha notice goes to the animated banner, not a toast; capture those here.
const potential = vi.hoisted(() => [] as { kind: string; title: string }[]);
vi.mock('../src/components/PotentialAlpha', () => ({
  emitPotentialAlpha: (n: { kind: string; title: string }) => potential.push(n),
}));

describe('notices', () => {
  beforeEach(() => {
    calls.length = 0;
    potential.length = 0;
  });

  it('keeps AI and potential alpha notices OS-only and groups other notices', async () => {
    const { showNotice, summariseAway } = await import('../src/lib/notices');
    const ai = { kind: 'ai', title: 'The AI Engineer could not answer', body: 'the rate limit was reached.', os: false };
    showNotice(ai);
    // Potential-alpha (alpha result) notices: delivered only as OS notifications, never in-window —
    // no animated banner and no toast.
    showNotice({ kind: 'batch', title: 'Potential alpha · Sharpe 1.4', body: '', os: false });
    showNotice({ kind: 'batch', title: 'Potential alpha · Sharpe 1.9', body: '', os: false });
    expect(potential).toHaveLength(0);
    expect(calls).toHaveLength(0);
    const sync = { kind: 'synced', title: 'Data synced', body: '', os: false };
    for (let i = 0; i < 12; i++) showNotice(sync);
    const ids = new Set(calls.map((c) => c.id));
    expect(ids.size).toBe(1);
    expect(calls.at(-1)?.text).toContain('(×12)');

    // In the background: nothing shows until the window is back, then one summary.
    calls.length = 0;
    const doc = { visibilityState: 'hidden' };
    (globalThis as unknown as { document: typeof doc }).document = doc;
    showNotice(ai);
    for (let i = 0; i < 5; i++) showNotice(sync);
    expect(calls).toHaveLength(0);
    doc.visibilityState = 'visible';
    summariseAway();
    expect(calls).toHaveLength(1);
    expect(calls[0].text).toContain('5 notices');
    delete (globalThis as { document?: unknown }).document;
  });
});
