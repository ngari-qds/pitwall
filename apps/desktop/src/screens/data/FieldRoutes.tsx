import { useEffect, useState } from 'react';
import { Button, Card, Field, Input, NativeSelect } from '@pitwall/ui';
import toast from '../../lib/toast';
import { api, errorMessage, type CatalogScope, type FieldMatrix, type FieldSet, type ScopeStatus } from '../../ipc';
import { sendToLadder } from '../../lib/workbenchDraft';

const label = (scope: CatalogScope) => [scope.instrumentType, scope.region, scope.delay, scope.universe].join('·');
const percent = (value: number | null) => value == null ? '—' : `${Math.round(value * 100)}%`;

export function FieldRoutes({ scopes }: { scopes: ScopeStatus[] }) {
  const [markets, setMarkets] = useState(scopes.slice(0, 2).map((s) => s.label));
  const [minimum, setMinimum] = useState(0);
  const [coverage, setCoverage] = useState(0);
  const [query, setQuery] = useState('');
  const [offset, setOffset] = useState(0);
  const [result, setResult] = useState<FieldMatrix | null>(null);
  const [failure, setFailure] = useState('');
  const [selected, setSelected] = useState<string[]>([]);
  const [sets, setSets] = useState<FieldSet[]>([]);
  const [name, setName] = useState('');
  const [target, setTarget] = useState('');
  const [busy, setBusy] = useState(false);
  const compared = markets.flatMap((value) => scopes.filter((s) => s.label === value));
  const destination = compared.find((s) => s.label === target) ?? compared[0];
  const scopeKey = compared.map((s) => s.label).join('|');

  useEffect(() => {
    let active = true;
    api.fieldSets().then((saved) => { if (active) setSets(saved); })
      .catch((error) => { if (active) toast.error(errorMessage(error)); });
    return () => { active = false; };
  }, []);

  useEffect(() => {
    setResult(null);
    setFailure('');
    if (!compared.length) return;
    let active = true;
    const timer = window.setTimeout(() => {
      api.fieldMatrix(compared.map((s) => s.scope), minimum || compared.length, query, coverage / 100, offset)
        .then((page) => { if (active) setResult(page); })
        .catch((error) => { if (active) setFailure(errorMessage(error)); });
    }, 180);
    return () => { active = false; window.clearTimeout(timer); };
  }, [scopeKey, minimum, query, coverage, offset]); // eslint-disable-line react-hooks/exhaustive-deps

  function toggleMarket(value: string, checked: boolean) {
    setMarkets((old) => checked ? [...old, value] : old.filter((s) => s !== value));
    setMinimum(0);
    setOffset(0);
  }

  async function save() {
    setBusy(true);
    try {
      const title = name.trim();
      setSets(await api.fieldSets([title, { name: title, scopes: compared.map((s) => s.scope), fields: selected }]));
      toast.success(`Saved ${title}`);
    } catch (error) {
      toast.error(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  async function remove(saved: FieldSet) {
    setBusy(true);
    try {
      setSets(await api.fieldSets([saved.name, null]));
      if (name === saved.name) setName('');
    } catch (error) {
      toast.error(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  function restore(saved: FieldSet) {
    setName(saved.name);
    setSelected(saved.fields);
    setMarkets(saved.scopes.map(label));
    setMinimum(0);
    setCoverage(0);
    setQuery('');
    setOffset(0);
  }

  async function openLadder() {
    if (!destination) return;
    setBusy(true);
    try {
      const present = new Set((await api.scopeFields(destination.scope, [])).map((f) => f.id));
      const available = selected.filter((id) => present.has(id));
      if (!available.length) {
        toast.error('None of the selected fields are in the destination catalog.');
        return;
      }
      if (available.length !== selected.length) {
        toast.error(`${selected.length - available.length} selected fields are missing from the destination. Choose a different scope or remove them from the selection.`);
        return;
      }
      sendToLadder(available, { ...destination.scope });
      window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'workbench' }));
    } catch (error) {
      toast.error(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  if (!scopes.length) return null;
  return (
    <Card className="grid min-w-0 gap-3 p-5">
      <h3 className="font-display text-sm font-bold uppercase tracking-wide text-hi">Field routes</h3>
      <div className="flex max-h-28 flex-wrap gap-x-4 gap-y-1 overflow-y-auto">
        {scopes.map((s) => <label key={s.label} className="flex items-center gap-2 text-xs text-hi">
          <input type="checkbox" checked={markets.includes(s.label)} disabled={!markets.includes(s.label) && compared.length === 8}
            onChange={(e) => toggleMarket(s.label, e.target.checked)} />
          <span title={s.fieldsFetchedAt ? `Synced ${new Date(s.fieldsFetchedAt).toLocaleString()}` : 'Catalog sync time unavailable'}>{s.label}</span>
        </label>)}
      </div>
      <div className="grid gap-2 md:grid-cols-3">
        <Field label="Search fields or datasets"><Input value={query} onChange={(e) => { setQuery(e.target.value); setOffset(0); }} /></Field>
        <Field label="Matching scopes"><NativeSelect value={minimum} disabled={!compared.length} onChange={(e) => { setMinimum(Number(e.target.value)); setOffset(0); }}>
          <option value={0}>All selected scopes</option>
          {compared.slice(1).map((s, i) => <option key={s.label} value={i + 1}>At least {i + 1}</option>)}
        </NativeSelect></Field>
        <Field label="Minimum coverage"><NativeSelect value={coverage} onChange={(e) => { setCoverage(Number(e.target.value)); setOffset(0); }}>
          <option value={0}>Any coverage</option>
          {[25, 50, 75, 90].map((value) => <option key={value} value={value}>{value}%</option>)}
        </NativeSelect></Field>
      </div>
      {failure ? <p role="alert" className="text-xs text-danger-ink">{failure}</p> : null}
      {!compared.length ? <p className="text-xs text-lo">Choose up to eight synced scopes.</p> : null}
      {compared.length && !result && !failure ? <p role="status" className="text-xs text-lo">Reading synced fields…</p> : null}
      {result ? <>
        <div className="max-h-96 overflow-auto">
          <table className="w-full text-left text-xs">
            <thead className="sticky top-0 bg-s2 text-hi"><tr><th className="p-2">Field</th>
              {compared.map((s) => <th key={s.label} className="whitespace-nowrap p-2">{s.label}</th>)}
            </tr></thead>
            <tbody>{result.rows.map((row) => <tr key={row.id} className="border-t border-border">
              <th scope="row" className="p-2 font-data font-normal text-hi"><label className="flex items-start gap-2">
                <input type="checkbox" checked={selected.includes(row.id)} disabled={selected.length === 500 && !selected.includes(row.id)}
                  onChange={(e) => setSelected((old) => e.target.checked ? [...old, row.id] : old.filter((id) => id !== row.id))} />
                {row.id}
              </label></th>
              {row.markets.map((cell, i) => <td key={compared[i].label} className="p-2 text-md">
                {cell ? <><div>{cell.datasetId ?? '—'} · {cell.kind}</div>
                  <div className="whitespace-nowrap text-lo">{percent(cell.coverage)} coverage · {percent(cell.dateCoverage)} history</div>
                  <div className="whitespace-nowrap text-lo">{cell.userCount ?? '—'} researchers · {cell.alphaCount ?? '—'} alphas · value {cell.valueScore ?? '—'}</div></> : '—'}
              </td>)}
            </tr>)}</tbody>
          </table>
        </div>
        <div className="flex flex-wrap items-center gap-2 text-xs text-lo">
          <span>{result.total ? `${offset + 1}–${offset + result.rows.length} of ${result.total}` : 'No matching fields'}</span>
          <Button size="sm" variant="ghost" disabled={!offset} onClick={() => setOffset(offset - 60)}>Previous</Button>
          <Button size="sm" variant="ghost" disabled={offset + 60 >= result.total} onClick={() => setOffset(offset + 60)}>Next</Button>
        </div>
      </> : null}
      <div className="flex flex-wrap items-center gap-2 border-t border-border pt-3">
        <span className="text-xs text-hi">{selected.length} selected</span>
        <Button size="sm" variant="ghost" disabled={!selected.length} onClick={() => setSelected([])}>Clear</Button>
        <Button size="sm" variant="ghost" disabled={!selected.length} onClick={() => {
          navigator.clipboard.writeText(selected.join(', ')).then(() => toast.success('Field IDs copied'))
            .catch(() => toast.error('Could not copy field IDs'));
        }}>Copy IDs</Button>
        <Input aria-label="Field set name" className="max-w-52" value={name} maxLength={100} placeholder="Name this field set" onChange={(e) => setName(e.target.value)} />
        <Button size="sm" variant="outline" disabled={busy || !selected.length || !name.trim() || !compared.length} onClick={() => void save()}>
          {sets.some((set) => set.name.toLowerCase() === name.trim().toLowerCase()) ? 'Update set' : 'Save set'}
        </Button>
        <NativeSelect aria-label="Ladder scope" className="max-w-48" value={destination?.label ?? ''} onChange={(e) => setTarget(e.target.value)}>
          {!destination ? <option value="">Choose a scope</option> : null}
          {compared.map((s) => <option key={s.label} value={s.label}>{s.label}</option>)}
        </NativeSelect>
        <Button size="sm" variant="accent" disabled={busy || !destination || !selected.length} onClick={() => void openLadder()}>Open in Ladder</Button>
      </div>
      {selected.length ? <div className="flex max-h-24 flex-wrap gap-1 overflow-auto">
        {selected.map((id) => <button key={id} type="button" title={`Remove ${id}`}
          className="ah-focus-ring border border-border px-1.5 py-1 font-data text-xs text-hi"
          onClick={() => setSelected((old) => old.filter((field) => field !== id))}>{id} ×</button>)}
      </div> : null}
      {sets.length ? <ul className="flex flex-wrap gap-2">
        {sets.map((set) => <li key={set.name} className="flex items-center">
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => restore(set)}>Load {set.name} ({set.fields.length})</Button>
          {set.name === name ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => void remove(set)}>Delete saved set</Button> : null}
        </li>)}
      </ul> : null}
    </Card>
  );
}
