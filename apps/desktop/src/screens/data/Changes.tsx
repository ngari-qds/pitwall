import { useEffect, useMemo, useState } from 'react';
import { Badge, Button, Card, Panel, Skeleton, cn } from '@pitwall/ui';
import { PenLine, ShieldAlert } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type CatalogChange, type DecommissionWatch } from '../../ipc';
import { sendToWorkbench } from '../../lib/workbenchDraft';
import { useRemembered } from '../../lib/useRemembered';
import { fmtTime } from '../mission/shared';
import { CHANGE_LABEL, CHANGE_TONE } from './Datasets';

const DAYS = [7, 30, 90] as const;

/**
 * What changed in the catalog, and what it puts at risk: your alphas built on a field or dataset BRAIN
 * no longer lists in their region and delay (live ones first), then every addition and removal seen
 * by the catalog fetches.
 */
export function Changes() {
  const [days, setDays] = useRemembered<number>('data.changes.days', 7);
  const [changes, setChanges] = useState<CatalogChange[] | null>(null);
  const [watch, setWatch] = useState<DecommissionWatch | null>(null);
  const [kind, setKind] = useState<'' | CatalogChange['kind']>('');
  useEffect(() => {
    api.catalogChanges(days).then(setChanges).catch((e) => toast.error(errorMessage(e)));
  }, [days]);
  useEffect(() => {
    api.decommissionWatch().then(setWatch).catch((e) => toast.error(errorMessage(e)));
  }, []);
  const counts = useMemo(() => {
    const c: Record<string, number> = {};
    for (const x of changes ?? []) c[x.kind] = (c[x.kind] ?? 0) + 1;
    return c;
  }, [changes]);
  const shown = (changes ?? []).filter((c) => !kind || c.kind === kind);
  const live = watch?.atRisk.filter((a) => a.status === 'ACTIVE').length ?? 0;

  return (
    <div className="grid gap-6">
      <Card className="p-5">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <h2 className="flex items-center gap-2 font-display text-2xl font-bold uppercase tracking-wide text-hi">
              <ShieldAlert className="h-5 w-5 text-danger-ink" aria-hidden="true" /> Decommission watch
            </h2>
            <p className="mt-1 text-xs text-lo">Alphas whose code uses a field or dataset no longer listed in their region and delay</p>
          </div>
          {watch ? (
            <div className="flex flex-wrap gap-1">
              <Badge variant={live ? 'danger' : 'success'}>{live} live at risk</Badge>
              <Badge variant="neutral">{watch.atRisk.length - live} unsubmitted at risk</Badge>
              <Badge variant="neutral">{watch.decommissioned} already decommissioned</Badge>
            </div>
          ) : null}
        </div>
        {!watch ? <Skeleton className="mt-4 h-24" /> : null}
        {watch && watch.atRisk.length === 0 ? <p className="mt-4 text-sm text-md">{watch.removals ? 'None of your alphas uses what was removed.' : 'No removal has been seen in the catalog yet; each catalog fetch checks.'}</p> : null}
        {watch?.atRisk.length ? (
          <ul className="mt-4 grid gap-2 lg:grid-cols-2">
            {watch.atRisk.map((a) => (
              <li key={a.alphaId} className={cn('grid gap-1.5 border p-3', a.status === 'ACTIVE' ? 'border-danger/40' : 'border-border')}>
                <span className="flex flex-wrap items-center justify-between gap-2">
                  <span className="font-data text-sm text-hi">{a.alphaId}</span>
                  <span className="flex gap-1">
                    <Badge variant={a.status === 'ACTIVE' ? 'danger' : 'neutral'}>{a.status ?? '?'}</Badge>
                    {a.sharpe != null ? <Badge variant="neutral">Sharpe {a.sharpe.toFixed(2)}</Badge> : null}
                  </span>
                </span>
                <code className="block break-all font-data text-xs text-md">{a.code}</code>
                <span className="text-xs text-danger-ink">
                  No longer listed in {a.scope.replace('EQUITY·', '')}: {a.fields.join(', ')}
                  {a.datasets.length ? ` (${a.datasets.join(', ')})` : ''}
                </span>
                <span>
                  <Button size="sm" variant="ghost" onClick={() => {
                      // Rebuilt where it lived (its scope reads EQUITY·region·delay·universe).
                      const [instrumentType, region, delay, universe] = a.scope.split('·');
                      sendToWorkbench({ expression: a.code, settings: { instrumentType, region, delay: delay ? Number(delay) : undefined, universe } });
                      window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'workbench' }));
                    }} title="Open its code in the Workbench to rebuild it on fields that are still listed">
                    <PenLine className="h-3.5 w-3.5" aria-hidden="true" /> Rebuild in the Workbench
                  </Button>
                </span>
              </li>
            ))}
          </ul>
        ) : null}
      </Card>

      <Panel
        id="data.changes"
        title="Catalog changes"
        summary={changes ? `${changes.length} in the last ${days} days` : 'loading'}
        actions={
          <div className="flex gap-1" role="radiogroup" aria-label="Period">
            {DAYS.map((d) => (
              <button key={d} type="button" role="radio" aria-checked={days === d} onClick={() => setDays(d)} className={cn('ah-focus-ring border px-2 py-1 font-body text-[10px] font-semibold uppercase tracking-widest', days === d ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-lo hover:border-border-hi')}>
                {d} days
              </button>
            ))}
          </div>
        }
      >
        <div className="flex flex-wrap gap-1" role="radiogroup" aria-label="Kind of change">
          {(['', 'field_added', 'field_removed', 'dataset_added', 'dataset_removed'] as const).map((k) => (
            <button key={k || 'all'} type="button" role="radio" aria-checked={kind === k} onClick={() => setKind(k)} className={cn('ah-focus-ring border px-2 py-1 font-body text-[10px] font-semibold uppercase tracking-widest', kind === k ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-lo hover:border-border-hi')}>
              {k ? CHANGE_LABEL[k] : 'All'} {k ? (counts[k] ?? 0) : (changes?.length ?? 0)}
            </button>
          ))}
        </div>
        {!changes ? <Skeleton className="mt-3 h-24" /> : null}
        {changes && shown.length === 0 ? <p className="mt-3 text-sm text-lo">Nothing changed in this period. Changes are seen when the catalog is fetched again.</p> : null}
        {shown.length ? (
          <ul className="mt-3 grid max-h-[50vh] gap-1.5 overflow-y-auto pr-1">
            {shown.map((c) => (
              <li key={c.id} className="flex flex-wrap items-center gap-2 text-xs">
                <Badge variant={CHANGE_TONE[c.kind]}>{CHANGE_LABEL[c.kind]}</Badge>
                <span className="break-all font-data text-hi">{c.itemId}</span>
                {c.datasetId && c.datasetId !== c.itemId ? <span className="font-data text-lo">{c.datasetId}</span> : null}
                <span className="text-lo">
                  {c.scope.replace('EQUITY·', '')} · {fmtTime(c.at)}
                </span>
              </li>
            ))}
          </ul>
        ) : null}
      </Panel>
    </div>
  );
}
