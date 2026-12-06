import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, cn } from '@pitwall/ui';
import { RefreshCw } from 'lucide-react';
import { api, errorMessage, type ApiLogPage, type ApiLogRow } from '../ipc';
import { useRemembered } from '../lib/useRemembered';
import { fmtTime } from '../screens/mission/shared';

/**
 * Every call Pitwall made, newest first, with what came back: BRAIN's (endpoint, status, latency,
 * its message for an error or "still processing") and each AI provider's (feature and model,
 * tokens, the start of what was sent and of the answer, or why it failed). Filter by source, or
 * show only failures; a row opens to show the whole of what is kept.
 */
export function ApiLog() {
  const [source, setSource] = useRemembered<string>('queue.apilog.source', 'all');
  const [failures, setFailures] = useRemembered<boolean>('queue.apilog.failures', false);
  const [page, setPage] = useState<ApiLogPage | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(() => {
    setBusy(true);
    api
      .apiLog(source === 'all' ? null : source, failures, 300)
      .then((p) => {
        setPage(p);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)))
      .finally(() => setBusy(false));
  }, [source, failures]);
  useEffect(load, [load]);

  const sources = ['all', ...(page?.sources ?? ['brain']).flatMap((s) => (s === 'brain' ? ['brain', 'ai'] : [s]))];
  const label = (s: string) => (s === 'all' ? 'Everything' : s === 'brain' ? 'BRAIN' : s === 'ai' ? 'Every AI provider' : s);
  const key = (r: ApiLogRow, i: number) => `${r.ts}-${r.source}-${i}`;

  return (
    <div className="grid gap-3">
      <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Source">
        {sources.map((s) => (
          <Button key={s} size="sm" variant={source === s ? 'accent' : 'ghost'} onClick={() => setSource(s)}>
            {label(s)}
          </Button>
        ))}
        <label className="ml-2 flex items-center gap-1.5 text-xs text-md">
          <input type="checkbox" className="accent-accent" checked={failures} onChange={(e) => setFailures(e.target.checked)} /> Failures only
        </label>
        <Button size="sm" variant="ghost" className="ml-auto" loading={busy} onClick={load} aria-label="Refresh the log">
          {!busy ? <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> : null} Refresh
        </Button>
      </div>
      {error ? <p className="text-sm text-danger-ink" role="alert">{error}</p> : null}
      {page && page.rows.length === 0 ? <p className="text-sm text-lo">Nothing logged{failures ? ' that failed' : ''} for {label(source).toLowerCase()} yet.</p> : null}
      <ul className="grid gap-1" aria-label="API log">
        {(page?.rows ?? []).map((r, i) => {
          const k = key(r, i);
          const expanded = open === k;
          return (
            <li key={k} className={cn('border px-2 py-1.5 text-[11px]', r.ok ? 'border-border' : 'border-danger/40')}>
              <button type="button" className="ah-focus-ring grid w-full grid-cols-[6.5rem_6rem_minmax(0,1fr)_5rem_5rem] items-center gap-2 text-left" onClick={() => setOpen(expanded ? null : k)} aria-expanded={expanded}>
                <span className="font-data text-lo">{fmtTime(r.ts)}</span>
                <span className="truncate">
                  <Badge variant={r.kind === 'brain' ? 'accent' : 'gold'}>{r.source}</Badge>
                </span>
                <span className="min-w-0">
                  <span className="block truncate font-data text-hi" title={r.what}>{r.what}</span>
                  {r.response ? <span className={cn('block truncate', r.ok ? 'text-md' : 'text-danger-ink')} title={r.response}>{r.response}</span> : null}
                </span>
                <span className={cn('text-right font-data', r.ok ? 'text-success-ink' : 'text-danger-ink')}>{r.status ?? (r.ok ? 'ok' : 'failed')}</span>
                <span className="text-right font-data text-lo">{r.latencyMs != null ? `${r.latencyMs} ms` : r.tokens != null ? `${r.tokens} tok` : ''}</span>
              </button>
              {expanded ? (
                <div className="mt-2 grid gap-1.5 border-t border-border pt-2">
                  {r.sent ? (
                    <div>
                      <div className="text-[10px] uppercase tracking-widest text-lo">Sent (the start)</div>
                      <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-words bg-s2 p-2 font-data text-[11px] text-md">{r.sent}</pre>
                    </div>
                  ) : null}
                  <div>
                    <div className="text-[10px] uppercase tracking-widest text-lo">{r.kind === 'brain' ? 'BRAIN answered' : r.ok ? 'Answer (the start)' : 'Why it failed'}</div>
                    <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-words bg-s2 p-2 font-data text-[11px] text-md">{r.response ?? (r.kind === 'brain' ? `${r.status ?? 'no answer'}: a plain success (bodies are not kept: they hold your alphas)` : '—')}</pre>
                  </div>
                </div>
              ) : null}
            </li>
          );
        })}
      </ul>
      <p className="text-[11px] text-lo">BRAIN calls are logged by endpoint, never with alpha ids or expressions; errors keep BRAIN&apos;s own message. AI calls keep the start of what was sent and of the answer. The log stays on this computer.</p>
    </div>
  );
}
