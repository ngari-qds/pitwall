import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Badge, Button, Card, Field, Input, NativeSelect } from '@pitwall/ui';
import { api, errorMessage, inTauri, type DecommissionWatch, type Dossier, type ScopeStatus } from '../../ipc';
import { openAlpha, openField } from '../../lib/intent';

export function DataHealth({ scopes, onSync }: { scopes: ScopeStatus[]; onSync: (scope: ScopeStatus) => void }) {
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState('all');
  const [field, setField] = useState('');
  const [scopeLabel, setScopeLabel] = useState('');
  const [dossier, setDossier] = useState<Dossier>();
  const [watch, setWatch] = useState<DecommissionWatch>();
  const [dependencies, setDependencies] = useState<{ templates: string[]; campaigns: [string, string][] }>();
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => { let live = true; void api.decommissionWatch().then((next) => { if (live) setWatch(next); }).catch(() => undefined); return () => { live = false; }; }, []);
  const selected = scopes.find((scope) => scope.label === scopeLabel) ?? scopes[0];
  async function inspect() {
    if (!selected || !field.trim()) return;
    setBusy(true); setDossier(undefined); setDependencies(undefined); setError('');
    try {
      const results = await Promise.allSettled([
        api.fieldDossier(field.trim(), selected.label),
        inTauri ? invoke<NonNullable<typeof dependencies>>('research_dependencies', { field: field.trim(), scope: selected.scope }) : Promise.resolve(undefined),
      ]);
      if (results[0].status === 'fulfilled') setDossier(results[0].value); else setError(errorMessage(results[0].reason));
      if (results[1].status === 'fulfilled') setDependencies(results[1].value);
    }
    catch (cause) { setError(errorMessage(cause)); }
    finally { setBusy(false); }
  }
  const age = (stamp: number | null) => stamp == null ? null : Math.max(0, Math.floor((Date.now() - (stamp < 1e12 ? stamp * 1000 : stamp)) / 86_400_000));
  const rows = scopes.map((scope) => ({ scope, age: age(scope.fieldsFetchedAt), missing: Math.max(0, scope.alphas - scope.alphasWithPnl) }));
  const matching = rows.filter(({ scope, age: days, missing }) => scope.label.toLowerCase().includes(query.trim().toLowerCase()) && (filter === 'all' || (filter === 'pnl' ? missing > 0 : days === null || days >= 30)));
  return <div className="min-h-0 flex-1 overflow-y-auto">
    <div className="mb-2 grid gap-2 xl:grid-cols-2">
      <Card flat className="grid content-start gap-2 p-3 text-xs">
        <h3 className="text-sm font-semibold">Field coverage and timing</h3>
        <form className="grid items-end gap-2 sm:grid-cols-[1fr_1fr_auto]" onSubmit={(event) => { event.preventDefault(); void inspect(); }}>
          <Field label="Field ID"><Input value={field} onChange={(e) => setField(e.target.value)} /></Field>
          <Field label="Scope"><NativeSelect value={selected?.label ?? ''} onChange={(e) => setScopeLabel(e.target.value)}>{scopes.map((scope) => <option key={scope.label}>{scope.label}</option>)}</NativeSelect></Field>
          <Button size="sm" type="submit" variant="outline" disabled={!selected || !field.trim()} loading={busy}>Inspect</Button>
        </form>
        {error ? <p role="alert" className="text-danger-ink">{error}</p> : null}
        {dossier ? <><p>{dossier.field} · {dossier.scope} · coverage {dossier.coverage == null ? 'unknown' : `${(dossier.coverage * 100).toFixed(1)}%`} · date coverage {dossier.dateCoverage == null ? 'unknown' : `${(dossier.dateCoverage * 100).toFixed(1)}%`}</p><p className="text-md">{dossier.frequency ?? 'Update frequency unknown'} · {dossier.backfill ?? 'Backfill behavior unknown'}</p><Button size="sm" variant="ghost" className="justify-self-start" onClick={() => openField(dossier.field)}>Open field search</Button></> : null}
        {dependencies ? <details><summary className="cursor-pointer">Explicit dependencies · {dependencies.templates.length} templates · {dependencies.campaigns.length} campaigns</summary>
          {dependencies.templates.map((name, i) => <p key={`${name}-${i}`}>Template · {name}</p>)}
          {dependencies.campaigns.map(([mission, campaign], i) => <p key={`${mission}-${campaign}-${i}`}>{mission ? `${mission} · ` : ''}{campaign}</p>)}
          <p className="text-md">Includes direct template field references and scoped campaign field or dataset selections.</p>
        </details> : null}
      </Card>
      <Card flat className="grid content-start gap-2 p-3 text-xs">
        <h3 className="text-sm font-semibold">Alpha dependencies at risk</h3>
        <p className="text-md">{watch ? `${watch.atRisk.length} cached alphas reference affected fields or datasets.` : 'Dependency evidence unavailable.'}</p>
        {watch?.atRisk.slice(0, 5).map((alpha) => <button key={alpha.alphaId} type="button" className="truncate text-left text-accent-ink" onClick={() => openAlpha(alpha.alphaId)}>{alpha.alphaId} · {[...alpha.fields, ...alpha.datasets].join(', ')}</button>)}
      </Card>
    </div>
    <Card flat className="mb-2 grid items-end gap-2 p-3 sm:grid-cols-2">
      <Field label="Search scoped catalogs"><Input value={query} onChange={(e) => setQuery(e.target.value)} /></Field>
      <Field label="Evidence gaps"><NativeSelect value={filter} onChange={(e) => setFilter(e.target.value)}><option value="all">All scopes</option><option value="catalog">Missing or 30+ day field catalog</option><option value="pnl">Missing P&L</option></NativeSelect></Field>
    </Card>
    <div className="grid items-start gap-2 md:grid-cols-2 2xl:grid-cols-3">
      {matching.map(({ scope, age: days, missing }) => <Card key={scope.label} flat className="grid gap-2 p-3 text-xs">
        <div className="flex items-center justify-between gap-2"><h3 className="text-sm font-semibold">{scope.label}</h3><Badge variant={days == null || days >= 30 ? 'gold' : 'neutral'}>{days == null ? 'Fields not synced' : `${days}d old`}</Badge></div>
        <p className="text-md">{scope.fields.toLocaleString()} cached fields · {scope.datasets} datasets</p>
        <p>{scope.alphasWithPnl.toLocaleString()} with P&L · {missing.toLocaleString()} missing</p>
        <Button size="sm" variant="outline" className="justify-self-start" onClick={() => onSync(scope)}>Sync catalog</Button>
      </Card>)}
    </div>
    {!matching.length ? <p className="p-3 text-sm text-md">No cached scopes match this filter.</p> : null}
  </div>;
}
