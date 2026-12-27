import { useEffect, useMemo, useState } from 'react';
import { Badge, Button, Card, Input, NativeSelect, cn } from '@pitwall/ui';
import { RefreshCw } from 'lucide-react';
import { api, errorMessage, type ApiLogPage, type ApiLogRow } from '../ipc';
import { fmtTime } from '../screens/mission/shared';

export function ApiLog({ mode = 'all' }: { mode?: 'all' | 'brain' | 'ai' }) {
  const [provider, setProvider] = useState('');
  const [failures, setFailures] = useState(false);
  const [search, setSearch] = useState('');
  const [revision, setRevision] = useState(0);
  const [page, setPage] = useState<ApiLogPage | null>(null);
  const [error, setError] = useState('');
  const [chosen, setChosen] = useState<ApiLogRow | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError('');
    setChosen(null);
    api.apiLog(provider || (mode === 'all' ? null : mode), failures, 300)
      .then((value) => { if (active) setPage(value); })
      .catch((e) => { if (active) setError(errorMessage(e)); })
      .finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [mode, provider, failures, revision]);

  const rows = useMemo(() => {
    const q = search.trim().toLowerCase();
    return (page?.rows ?? []).filter((row) => !q || [row.what, row.source, row.status, row.response]
      .some((value) => String(value ?? '').toLowerCase().includes(q)));
  }, [page, search]);
  const failed = rows.filter((row) => !row.ok).length;
  const providers = [...new Set(page?.sources ?? [])].filter((source) => source !== 'brain' && source !== 'ai');

  return <div className="grid min-w-0 gap-2">
    <Card flat className="flex flex-wrap items-center gap-2 p-2">
      <Input aria-label="Search activity" placeholder={mode === 'ai' ? 'Search models, features, responses' : 'Search endpoints, status, responses'} value={search} onChange={(e) => setSearch(e.target.value)} className="min-w-36 flex-1" />
      {mode !== 'brain' && providers.length ? <NativeSelect className="w-auto" value={provider} onChange={(e) => setProvider(e.target.value)} aria-label="Provider">
        <option value="">All providers</option>{providers.map((name) => <option key={name}>{name}</option>)}
      </NativeSelect> : null}
      <label className="flex items-center gap-1 text-xs text-md"><input type="checkbox" checked={failures} onChange={(e) => setFailures(e.target.checked)} /> Failures only</label>
      <Button size="sm" variant="outline" loading={loading} onClick={() => setRevision((n) => n + 1)}><RefreshCw className="h-3.5 w-3.5" /> Refresh</Button>
    </Card>
    <div className="flex flex-wrap gap-2 text-xs text-lo" role="status">
      <Badge variant="neutral">{rows.length} calls shown</Badge><Badge variant={failed ? 'danger' : 'neutral'}>{failed} failed</Badge>
      {mode === 'ai' ? <Badge variant="neutral">{rows.reduce((sum, row) => sum + (row.tokens ?? 0), 0).toLocaleString()} tokens</Badge> : null}
    </div>
    {error ? <p role="alert" className="text-xs text-danger-ink">{error}</p> : null}
    <div className="grid min-w-0 items-start gap-2">
      <Card flat padded={false} className="max-h-[45vh] overflow-auto">
        <table className="w-full table-fixed text-left text-xs">
          <thead className="sticky top-0 bg-s2 text-lo"><tr><th className="w-24 px-2 py-1.5">Time</th><th className="px-2 py-1.5">{mode === 'ai' ? 'Model / feature' : 'Endpoint'}</th><th className="w-16 px-2 py-1.5 text-right">Status</th><th className="w-20 px-2 py-1.5 text-right">Cost</th></tr></thead>
          <tbody>{rows.map((row, i) => <tr key={`${row.ts}-${i}`} className={cn('border-t border-border', chosen === row && 'bg-accent/10')}>
            <td className="px-2 py-1.5 font-data text-lo">{fmtTime(row.ts)}</td>
            <td className="px-2 py-1.5"><button type="button" onClick={() => setChosen(row)} aria-pressed={chosen === row} className="ah-focus-ring block max-w-full truncate text-left text-accent-ink" title={row.what}>{row.what}</button><span className="block truncate text-lo">{row.source}</span></td>
            <td className={cn('px-2 py-1.5 text-right font-data', row.ok ? 'text-success-ink' : 'text-danger-ink')}>{row.status ?? (row.ok ? 'OK' : 'Failed')}</td>
            <td className="px-2 py-1.5 text-right font-data text-lo">{row.latencyMs != null ? `${row.latencyMs} ms` : row.tokens != null ? `${row.tokens} tok` : '—'}</td>
          </tr>)}
          {!rows.length ? <tr><td colSpan={4} className="p-3 text-lo">{loading ? 'Loading activity…' : 'No calls match.'}</td></tr> : null}</tbody>
        </table>
      </Card>
      {chosen ? <Card flat className="min-w-0 p-2">
        <h3 className="mb-2 text-sm font-semibold text-hi">Call details</h3>
        <div className="grid gap-2">
          <p className="break-words font-data text-xs text-hi">{chosen.what}</p>
          {chosen.sent ? <div><h4 className="text-xs text-lo">Request excerpt</h4><pre className="max-h-36 overflow-auto whitespace-pre-wrap break-words bg-s2 p-2 text-xs">{chosen.sent}</pre></div> : null}
          <div><h4 className="text-xs text-lo">Response</h4><pre className="max-h-40 overflow-auto whitespace-pre-wrap break-words bg-s2 p-2 text-xs">{chosen.response ?? 'No response body stored.'}</pre></div>
        </div>
      </Card> : null}
    </div>
  </div>;
}
