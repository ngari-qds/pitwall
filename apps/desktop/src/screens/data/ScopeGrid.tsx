import { useMemo, useState } from 'react';
import { Badge, Button, Card, Checkbox, Field, NativeSelect, Panel, cn } from '@pitwall/ui';
import { Database, Download, LineChart } from 'lucide-react';
import type { AccessRow, CatalogScope, DataOverview, ScopeStatus, SyncJob } from '../../ipc';
import { fmtAgo, fmtInt } from '../../lib/format';
import { JobButton } from './JobButton';

/**
 * Every scope this account may use (and any with stored data) as compact tiles, one collapsible
 * panel per region: what is stored and a button per sync, each showing its last task. Nothing here
 * is a fixed list: tiles come from the account's access.
 */
export function ScopeGrid({ data, busy, onRun }: { data: DataOverview; busy: boolean; onRun: (job: SyncJob) => void }) {
  const regions = useMemo(() => [...new Set(data.scopes.map((s) => s.scope.region))], [data.scopes]);
  const [region, setRegion] = useState('');
  const [delay, setDelay] = useState('');
  const [page, setPage] = useState(0);
  const [onlyMissing, setOnlyMissing] = useState(false);
  const [withFields, setWithFields] = useState(true);
  const accessOf = (s: CatalogScope) => data.access.find((a) => a.instrumentType === s.instrumentType && a.region === s.region && a.delay === s.delay);
  const catalog = (scopes: CatalogScope[]): SyncJob => ({ job: 'catalog', scopes, fields: withFields, mode: { kind: 'all' }, datasets: [] });
  const shown = data.scopes.filter((s) => (!region || s.scope.region === region) && (!delay || String(s.scope.delay) === delay) && (!onlyMissing || s.datasets === 0 || (withFields && s.fields === 0)));

  const currentPage = Math.min(page, Math.max(0, Math.ceil(shown.length / 8) - 1));
  const pageScopes = shown.slice(currentPage * 8, (currentPage + 1) * 8);

  if (!data.scopes.length) {
    return <p className="text-sm text-lo">Pitwall does not know yet what this account may use. Start with “What this account may use” on the Overview.</p>;
  }
  return (
    <div className="grid gap-4">
      <Card flat className="flex flex-wrap items-end gap-2 p-2">
        <Field label="Region" className="w-44">
          <NativeSelect value={region} onChange={(e) => { setRegion(e.target.value); setPage(0); }}>
            <option value="">Every region</option>
            {regions.map((r) => <option key={r}>{r}</option>)}
          </NativeSelect>
        </Field>
        <Field label="Delay" className="w-24"><NativeSelect value={delay} onChange={(e) => { setDelay(e.target.value); setPage(0); }}>
          <option value="">All</option>{[...new Set(data.scopes.map((s) => s.scope.delay))].sort().map((d) => <option key={d} value={d}>D{d}</option>)}
        </NativeSelect></Field>
        <Checkbox label="Only scopes missing data" checked={onlyMissing} onChange={(e) => setOnlyMissing(e.target.checked)} />
        <Checkbox label="Catalog with data fields" checked={withFields} onChange={(e) => setWithFields(e.target.checked)} />
        <div className="ml-auto flex items-center gap-2 text-xs text-lo">
          <Button size="sm" variant="ghost" disabled={!currentPage} onClick={() => setPage(currentPage - 1)}>Previous</Button>
          <span>{shown.length ? currentPage * 8 + 1 : 0}–{Math.min(shown.length, (currentPage + 1) * 8)} of {shown.length}</span>
          <Button size="sm" variant="ghost" disabled={(currentPage + 1) * 8 >= shown.length} onClick={() => setPage(currentPage + 1)}>Next</Button>
        </div>
      </Card>
      {regions
        .filter((r) => !region || r === region)
        .map((r) => {
          const all = data.scopes.filter((s) => s.scope.region === r);
          const tiles = pageScopes.filter((s) => s.scope.region === r);
          if (!tiles.length) return null;
          const missing = all.filter((s) => s.datasets === 0).length;
          const alphas = all.reduce((n, s) => n + s.alphas, 0);
          const pnl = all.reduce((n, s) => n + s.alphasWithPnl, 0);
          const accessible = all.filter((s) => accessOf(s.scope)).map((s) => s.scope);
          return (
            <Panel
              key={r}
              id={`data.region.${r}`}
              title={r}
              eyebrow={`${all.length} scope${all.length === 1 ? '' : 's'}`}
              summary={`${missing ? `${missing} without a catalog · ` : 'every catalog stored · '}${fmtInt(alphas)} alphas · ${fmtInt(pnl)} with PnL`}
              actions={
                <div className="flex flex-wrap gap-1">
                  <JobButton compact job={catalog(accessible)} tasks={data.jobs} onRun={onRun} icon={Database} disabled={busy || !accessible.length} hint={`Catalog of every ${r} scope`}>
                    Catalog
                  </JobButton>
                  <JobButton compact job={{ job: 'alphas', full: false, scope: { region: r }, set: 'submitted' }} tasks={data.jobs} onRun={onRun} icon={Download} disabled={busy} hint={`Submitted ${r} alphas, live ones with daily PnL`}>
                    Alphas
                  </JobButton>
                </div>
              }
            >
              <ul className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
                {tiles.map((s) => (
                  <ScopeTile key={s.label} s={s} access={accessOf(s.scope)} busy={busy} onRun={onRun} catalog={catalog} tasks={data.jobs} />
                ))}
              </ul>
            </Panel>
          );
        })}
    </div>
  );
}

function ScopeTile({ s, access, busy, onRun, catalog, tasks }: { s: ScopeStatus; access?: AccessRow; busy: boolean; onRun: (job: SyncJob) => void; catalog: (scopes: CatalogScope[]) => SyncJob; tasks: DataOverview['jobs'] }) {
  const synced = s.fieldsFetchedAt ?? s.datasetsFetchedAt;
  const slice = { instrumentType: s.scope.instrumentType, region: s.scope.region, delay: s.scope.delay, universe: s.scope.universe };
  return (
    <li className={cn('grid min-w-0 gap-2 border p-3', s.datasets === 0 ? 'border-gold/40 bg-gold/5' : 'border-border')}>
      <div className="flex min-w-0 items-center justify-between gap-2">
        <span className="truncate font-data text-xs text-hi" title={s.label}>
          D{s.scope.delay} · {s.scope.universe}
        </span>
        {!access ? <Badge variant="gold">not in your access</Badge> : <span className="text-[10px] uppercase tracking-widest text-lo">{s.scope.instrumentType}</span>}
      </div>
      <dl className="grid grid-cols-2 gap-x-3 gap-y-0.5 text-[11px]">
        <dt className="text-lo">Datasets</dt>
        <dd className="text-right font-data text-hi">{s.datasets ? fmtInt(s.datasets) : '—'}</dd>
        <dt className="text-lo">Fields</dt>
        <dd className="text-right font-data text-hi">{s.fields ? fmtInt(s.fields) : '—'}</dd>
        <dt className="text-lo">Your alphas</dt>
        <dd className="text-right font-data text-hi">{fmtInt(s.alphas)}{s.alphas ? <span className="text-lo"> · {fmtInt(s.alphasWithPnl)} PnL</span> : null}</dd>
        <dt className="text-lo">Catalog</dt>
        <dd className="text-right text-md">{synced ? fmtAgo(synced) : 'never'}</dd>
      </dl>
      {s.categories.length ? <p className="truncate text-[11px] text-lo" title={s.categories.join(', ')}>{s.categories.join(' · ')}</p> : null}
      <div className="-mx-1 flex flex-wrap gap-0.5 border-t border-border pt-1.5">
        <JobButton compact job={catalog([s.scope])} tasks={tasks} onRun={onRun} icon={Database} disabled={busy || !access} hint="This scope's catalog">
          Catalog
        </JobButton>
        <JobButton compact job={{ job: 'pnl', limit: null, alphaIds: [], scope: slice, refresh: false }} tasks={tasks} onRun={onRun} icon={LineChart} disabled={busy || s.alphas === 0} hint="Daily PnL for alphas in this scope that lack it">
          PnL
        </JobButton>
      </div>
    </li>
  );
}
