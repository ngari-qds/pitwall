import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect } from '@pitwall/ui';
import { api, errorMessage, inTauri, type AlphaRow } from '../../ipc';

export type RepairInboxRow = [alphaId: string, failed: number, checkedAt: number];
export function useRepairInbox(include: boolean, refresh: number, active: boolean) {
  const [rows, setRows] = useState<RepairInboxRow[]>([]);
  const [error, setError] = useState('');
  const [loading, setLoading] = useState(false);
  useEffect(() => {
    if (!active || !inTauri) return;
    let live = true;
    setError('');
    setLoading(true);
    void invoke<RepairInboxRow[]>('research_repair_inbox', { includeUntrusted: include })
      .then((next) => { if (live) setRows(next); }, (cause) => { if (live) setError(errorMessage(cause)); })
      .finally(() => { if (live) setLoading(false); });
    return () => { live = false; };
  }, [include, refresh, active]);
  return { rows, error, loading };
}

export function RepairInbox({ onOpen }: { onOpen: (id: string) => void }) {
  const [id, setId] = useState('');
  const [include, setInclude] = useState(false);
  const [revision, refresh] = useState(0);
  const { rows, error, loading } = useRepairInbox(include, revision, true);
  const [metadata, setMetadata] = useState<AlphaRow[]>([]);
  const [region, setRegion] = useState('');
  const [universe, setUniverse] = useState('');
  const [delay, setDelay] = useState('');
  const [diverse, setDiverse] = useState(false);
  useEffect(() => {
    let live = true;
    setMetadata([]);
    if (rows.length) void api.alphas({ ids: rows.map(([id]) => id), limit: rows.length }).then((found) => { if (live) setMetadata(found); }).catch(() => undefined);
    return () => { live = false; };
  }, [rows]);
  const byId = new Map(metadata.map((row) => [row.alphaId, row]));
  const visible = rows.filter(([id]) => {
    const alpha = byId.get(id);
    return (!region || region === alpha?.region) && (!universe || universe === alpha?.universe) && (!delay || delay === String(alpha?.delay));
  });
  if (diverse) {
    const groups = new Map<string, RepairInboxRow[]>();
    for (const row of visible) {
      const alpha = byId.get(row[0]);
      const scope = `${alpha?.region}/${alpha?.delay}/${alpha?.universe}`;
      groups.set(scope, [...(groups.get(scope) ?? []), row]);
    }
    const batches = [...groups.values()];
    visible.splice(0, visible.length, ...Array.from({ length: Math.max(0, ...batches.map((batch) => batch.length)) }, (_, i) => batches.flatMap((batch) => batch[i] ? [batch[i]] : [])).flat());
  }
  return <div className="grid gap-2">
    <Card flat className="grid gap-2 p-3">
      <h2 className="font-semibold">Alpha Repair</h2>
      <form className="grid items-end gap-2 sm:grid-cols-[1fr_auto_auto]" onSubmit={(e) => { e.preventDefault(); if (id.trim()) onOpen(id.trim()); }}>
        <Field label="Alpha ID"><Input value={id} onChange={(e) => setId(e.target.value)} /></Field>
        <Button type="submit" variant="accent" disabled={!id.trim()}>Inspect checks</Button>
        <Button type="button" variant="outline" loading={loading} onClick={() => refresh(revision + 1)}>Refresh inbox</Button>
      </form>
      <div className="grid gap-2 sm:grid-cols-3">
        <Field label="Region"><NativeSelect value={region} onChange={(e) => setRegion(e.target.value)}><option value="">All</option>{[...new Set(metadata.flatMap((a) => a.region ? [a.region] : []))].sort().map((value) => <option key={value}>{value}</option>)}</NativeSelect></Field>
        <Field label="Universe"><NativeSelect value={universe} onChange={(e) => setUniverse(e.target.value)}><option value="">All</option>{[...new Set(metadata.flatMap((a) => a.universe ? [a.universe] : []))].sort().map((value) => <option key={value}>{value}</option>)}</NativeSelect></Field>
        <Field label="Delay"><NativeSelect value={delay} onChange={(e) => setDelay(e.target.value)}><option value="">All</option><option value="0">D0</option><option value="1">D1</option></NativeSelect></Field>
      </div>
      <div className="flex flex-wrap gap-2"><Checkbox label="Alternate scopes for diversity" checked={diverse} onChange={(e) => setDiverse(e.target.checked)} /><Checkbox label="Include flagged trust issues" checked={include} onChange={(e) => setInclude(e.target.checked)} /></div>
      <p className="text-xs text-md">Cached unsubmitted or high-potential runs with BRAIN failures and warnings. Negative CHN runs go to China Factor Lab.</p>
    </Card>
    {error ? <Callout tone="danger">{error}</Callout> : null}
    <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">{visible.map(([alpha, failed, date]) => <Card key={alpha} flat className="flex items-center justify-between gap-2 p-2 text-xs">
      <div className="grid min-w-0 gap-1"><strong>{alpha}</strong><span className="truncate text-md">{byId.get(alpha) ? `${byId.get(alpha)?.region} D${byId.get(alpha)?.delay} · ${byId.get(alpha)?.universe}` : new Date(date < 1e12 ? date * 1000 : date).toLocaleString()}</span></div>
      <Badge variant="gold">{failed} issues</Badge><Button size="sm" variant="outline" onClick={() => onOpen(alpha)}>Repair</Button>
    </Card>)}</div>
    {loading ? <p role="status" className="text-sm text-md">Reading saved BRAIN failures…</p> : null}
    {!rows.length && !error && !loading ? <p className="text-sm text-md">No saved failures in this view. Enter an alpha ID to inspect or refresh its checks.</p> : null}
  </div>;
}
