import { beforeEach, describe, expect, it, vi } from 'vitest';

const calls = vi.hoisted(() => ({ invoke: vi.fn(async () => undefined), issue: vi.fn(() => 'PW-reference') }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: calls.invoke, isTauri: () => true }));
vi.mock('../src/lib/issues', async (importOriginal) => ({
  ...await importOriginal<typeof import('../src/lib/issues')>(),
  recordIssue: calls.issue,
}));

describe('native notices', () => {
  beforeEach(() => vi.clearAllMocks());

  it('sends desktop action failures to the OS with a reference and preserves the full detail', async () => {
    const { default: toast } = await import('../src/lib/toast');
    const detail = 'connection refused, password=example';
    toast.error(detail);
    toast.error(detail);
    expect(calls.issue).toHaveBeenCalledWith(detail);
    expect(calls.invoke).toHaveBeenCalledExactlyOnceWith('native_notice', {
      title: 'The service did not respond',
      body: 'Open Problems in Pitwall · PW-reference',
    });
  });

  it('only records the details of background failures, which the backend already delivered', async () => {
    const { showNotice } = await import('../src/lib/notices');
    showNotice({ kind: 'ai-failed', title: 'AI failed', body: 'Quota exceeded', os: true });
    showNotice({ kind: 'synced', title: 'Sync finished', body: '', os: true });
    expect(calls.issue).toHaveBeenCalledExactlyOnceWith('Quota exceeded', 'AI failed');
    expect(calls.invoke).not.toHaveBeenCalled();
  });
});
