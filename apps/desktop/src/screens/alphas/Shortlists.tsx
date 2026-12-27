import { useEffect, useRef, useState } from 'react';
import { Badge, Button, Callout, Card, Field, Input, NativeSelect } from '@pitwall/ui';
import { Download, RefreshCw } from 'lucide-react';
import { api, errorMessage, isCommandError, type AlphaRow, type ReviewRecord } from '../../ipc';
import { fmtAgo } from '../../lib/format';
import { openQueue } from '../../lib/intent';
import { useRemembered } from '../../lib/useRemembered';

type Shortlist = { id: string; name: string; createdAt: number; alphaIds: string[] };
type BatchProgress = { completed: number; total: number; failed: number; state: 'running' | 'stopping' | 'stopped' | 'done' };
const MAX_IDS = 1000;

function portable(value: unknown): { name: string; alphaIds: string[] } {
  if (!value || typeof value !== 'object' || !('version' in value) || value.version !== 1
    || !('name' in value) || typeof value.name !== 'string' || !value.name.trim()
    || !('alphaIds' in value) || !Array.isArray(value.alphaIds) || !value.alphaIds.length || value.alphaIds.length > MAX_IDS
    || value.alphaIds.some((id: unknown) => typeof id !== 'string' || !/^[A-Za-z0-9_-]{1,64}$/.test(id))) {
    throw new Error(`Choose a Pitwall shortlist JSON file with 1 to ${MAX_IDS} alpha IDs.`);
  }
  return { name: value.name.trim().slice(0, 80), alphaIds: [...new Set<string>(value.alphaIds)] };
}

export function Shortlists({ accountId, checked, onOpen, onSelect }: { accountId: string; checked: string[]; onOpen: (id: string) => void; onSelect: (ids: string[]) => void }) {
  const [lists, setLists] = useRemembered<Shortlist[]>(`alphas.shortlists.${accountId}`, []);
  const [maxCorr, setMaxCorr] = useRemembered(`alphas.shortlists.maxCorr.${accountId}`, '0.70');
  const [name, setName] = useState('');
  const [selected, setSelected] = useState('');
  const active = lists.find((list) => list.id === selected) ?? lists[0];
  const [rows, setRows] = useState<AlphaRow[] | null>(null);
  const [records, setRecords] = useState<Record<string, ReviewRecord>>({});
  const [pending, setPending] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [queuing, setQueuing] = useState(false);
  const [batch, setBatch] = useState<BatchProgress | null>(null);
  const [failures, setFailures] = useState<Record<string, string>>({});
  const batchController = useRef<AbortController | null>(null);
  useEffect(() => () => { batchController.current?.abort(); }, []);
  useEffect(() => {
    setRows(null);
    if (!active) return;
    let current = true;
    api.alphas({ ids: active.alphaIds, limit: active.alphaIds.length }).then((local) => {
      if (current) setRows(local);
    }).catch((e) => { if (current) setError(errorMessage(e)); });
    return () => { current = false; };
  }, [active]);

  function save(list: { name: string; alphaIds: string[] }) {
    const id = crypto.randomUUID();
    setLists((previous) => [{ ...list, id, createdAt: Date.now() }, ...previous]);
    setSelected(id);
    setName('');
    setError(null);
  }

  async function readFile(file: File) {
    try {
      if (file.size > 100_000) throw new Error('This shortlist file exceeds 100 KB.');
      save(portable(JSON.parse(await file.text())));
    } catch (e) { setError(errorMessage(e)); }
  }

  function download(list: Shortlist) {
    const blob = new Blob([JSON.stringify({ version: 1, name: list.name, alphaIds: list.alphaIds }, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = 'pitwall-shortlist.json';
    link.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  async function readCorrelation(id: string, refresh: boolean) {
    const review = refresh ? await api.submissionFetch(id, 'prod') : await api.submissionReview(id);
    setRecords((previous) => ({ ...previous, [id]: review.record }));
    setFailures((previous) => ({ ...previous, [id]: '' }));
  }

  async function check(id: string, refresh: boolean) {
    setPending(id);
    setError(null);
    try {
      await readCorrelation(id, refresh);
    } catch (e) { setFailures((previous) => ({ ...previous, [id]: errorMessage(e) })); }
    finally { setPending(null); }
  }

  async function checkBatch(ids: string[]) {
    if (!ids.length || batchController.current || pending) return;
    const controller = new AbortController();
    batchController.current = controller;
    let completed = 0;
    let failed = 0;
    setError(null);
    setBatch({ completed, failed, total: ids.length, state: 'running' });
    try {
      for (const id of ids) {
        if (controller.signal.aborted) break;
        setPending(id);
        try {
          await readCorrelation(id, false);
        } catch (e) {
          failed += 1;
          setFailures((previous) => ({ ...previous, [id]: errorMessage(e) }));
          if (isCommandError(e) && ['rateLimited', 'locked', 'network'].includes(e.kind)) {
            setError(errorMessage(e));
            controller.abort();
          }
        }
        completed += 1;
        setBatch({ completed, failed, total: ids.length, state: controller.signal.aborted ? 'stopping' : 'running' });
      }
    } finally {
      batchController.current = null;
      setBatch({ completed, failed, total: ids.length, state: controller.signal.aborted ? 'stopped' : 'done' });
      setPending(null);
    }
  }

  async function queueRefresh() {
    if (queuing || !checkableIds.length) return;
    setQueuing(true);
    setError(null);
    try {
      await api.syncQueue({ job: 'keeperCorrelations', alphaIds: [...checkableIds].sort() });
      openQueue('now');
    } catch (e) { setError(errorMessage(e)); }
    finally { setQueuing(false); }
  }

  const cutoff = maxCorr.trim() ? Number(maxCorr) : NaN;
  const validCutoff = Number.isFinite(cutoff) && cutoff >= 0 && cutoff <= 1;
  const rowById = new Map(rows?.map((row) => [row.alphaId, row]));
  const batchActive = batch?.state === 'running' || batch?.state === 'stopping';
  const checkableIds = active?.alphaIds.filter((id) => {
    const row = rowById.get(id);
    return row && row.status !== 'DECOMMISSIONED';
  }) ?? [];
  const keepers = active?.alphaIds.filter((id) => {
    const corr = records[id]?.prodCorrelation?.max;
    const status = rowById.get(id)?.status;
    return validCutoff && !failures[id] && corr != null && corr <= cutoff && status != null && status !== 'DECOMMISSIONED';
  }) ?? [];

  return (
    <div className="grid content-start gap-3">
      <Card className="flex flex-wrap items-end gap-2 p-3">
        <Field label="Snapshot name"><Input maxLength={80} value={name} onChange={(e) => setName(e.target.value)} /></Field>
        <Button size="sm" variant="accent" disabled={batchActive || !name.trim() || !checked.length || checked.length > MAX_IDS} onClick={() => save({ name: name.trim(), alphaIds: [...checked] })}>Save {checked.length} selected</Button>
        <Field label="Import shortlist"><Input type="file" disabled={batchActive} accept=".json,application/json" onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          if (file) void readFile(file);
          e.currentTarget.value = '';
        }} /></Field>
      </Card>
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {active ? <Card className="grid gap-2 p-3">
        <div className="flex flex-wrap items-end gap-2">
          <Field label="Snapshot"><NativeSelect disabled={batchActive} value={active.id} onChange={(e) => { setSelected(e.target.value); setBatch(null); }}>{lists.map((list) => <option key={list.id} value={list.id}>{list.name} · {new Date(list.createdAt).toLocaleDateString()}</option>)}</NativeSelect></Field>
          <Field label="Max production correlation"><Input type="number" min={0} max={1} step={0.01} value={maxCorr} onChange={(e) => setMaxCorr(e.target.value)} /></Field>
          <Button size="sm" variant="outline" onClick={() => download(active)}><Download className="h-3.5 w-3.5" aria-hidden="true" /> Export</Button>
          <Button size="sm" variant="ghost" onClick={() => onSelect(active.alphaIds)}>Open in warehouse</Button>
          <Button size="sm" variant="ghost" disabled={batchActive || !keepers.length} onClick={() => { save({ name: `${active.name.slice(0, 70)} keepers`, alphaIds: keepers }); setBatch(null); }}>Save {keepers.length} keepers</Button>
          <Button size="sm" variant="ghost" disabled={batchActive} onClick={() => { setLists(lists.filter((list) => list.id !== active.id)); setBatch(null); }}>Remove snapshot</Button>
        </div>
        <div className="flex flex-wrap items-center gap-2 border-t border-border pt-2">
          <Button size="sm" variant="outline" disabled={batchActive || pending !== null || !checkableIds.length} onClick={() => void checkBatch(checkableIds)}>Read saved correlations</Button>
          <Button size="sm" variant="outline" loading={queuing} disabled={queuing || batchActive || pending !== null || !checkableIds.length} onClick={() => void queueRefresh()}><RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> Queue refresh for {checkableIds.length}</Button>
          {batchActive ? <Button size="sm" variant="ghost" disabled={batch.state === 'stopping'} onClick={() => {
            batchController.current?.abort();
            setBatch({ ...batch, state: 'stopping' });
          }}>Stop after current alpha</Button> : null}
          {batch ? <span role="status" className="text-xs text-lo">{batch.completed} of {batch.total} checked · {batch.failed} unavailable · {batch.state}</span> : null}
        </div>
        {!validCutoff ? <p className="text-xs text-danger-ink">Enter a correlation cap from 0 to 1.</p> : null}
        <div className="max-h-[55vh] overflow-auto" aria-busy={!rows && !error}>
          <table className="w-full text-left text-xs">
            <thead className="sticky top-0 bg-s2"><tr>{['Alpha', 'Scope', 'Sharpe', 'Production correlation', 'Keeper'].map((label) => <th key={label} className="p-2">{label}</th>)}</tr></thead>
            <tbody>{active.alphaIds.map((id) => {
              const row = rowById.get(id);
              const record = records[id];
              const corr = record?.prodCorrelation?.max ?? null;
              return <tr key={id} className="border-t border-border">
                <td className="p-2 font-data"><button type="button" className="ah-focus-ring text-accent-ink" disabled={!row} onClick={() => onOpen(id)}>{id}</button></td>
                <td className="p-2">{row ? `${row.region ?? '—'} · D${row.delay ?? '—'} · ${row.status ?? 'Unknown'}` : rows ? 'Outside local mirror' : 'Loading'}</td>
                <td className="p-2 font-data">{row?.is?.sharpe?.toFixed(2) ?? '—'}</td>
                <td className="p-2"><div className="flex flex-wrap items-center gap-1">
                  <span className="font-data">{corr?.toFixed(3) ?? '—'}</span>
                  {record?.prodAt ? <span className="text-lo">{fmtAgo(record.prodAt)}</span> : null}
                  {row ? <><Button size="sm" variant="ghost" disabled={batchActive || pending !== null} onClick={() => void check(id, false)}>Read saved</Button><Button size="sm" variant="ghost" disabled={batchActive || pending !== null} loading={pending === id} onClick={() => void check(id, true)}><RefreshCw className="h-3 w-3" aria-hidden="true" /> BRAIN</Button></> : null}
                </div></td>
                <td className="p-2">{failures[id] ? <span className="text-danger-ink" title={failures[id]}>Check unavailable</span> : keepers.includes(id) ? <Badge variant="success">Pass</Badge> : corr == null ? 'Unmeasured' : 'Excluded'}</td>
              </tr>;
            })}</tbody>
          </table>
        </div>
      </Card> : <p className="text-sm text-lo">Select alphas in the warehouse to save a snapshot, or import a shortlist.</p>}
    </div>
  );
}
