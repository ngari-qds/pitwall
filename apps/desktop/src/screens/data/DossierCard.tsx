import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Callout, Skeleton, cn } from '@pitwall/ui';
import { FlaskConical } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type Dossier } from '../../ipc';
import { useScreenActive } from '../../lib/screenActive';

const pct = (v: number | null) => (v == null ? '—' : `${Math.round(v * 100)}%`);

/**
 * A field's dossier in one scope: what the catalog says for free, and what the probes measured
 * (how often it changes), with the backfill and window advice that follows. The quick dossier is
 * two simulations; probes already run are never paid for again.
 */
export function DossierCard({ field, scope, onClose }: { field: string; scope: string; onClose?: () => void }) {
  const screenActive = useScreenActive();
  const [d, setD] = useState<Dossier | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(() => {
    api
      .fieldDossier(field, scope)
      .then((x) => {
        setD(x);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, [field, scope]);
  useEffect(load, [load]);
  const running = !!d?.probes.some((p) => p.state === 'queued' || p.state === 'running' || p.state === 'sent');
  useEffect(() => {
    if (!screenActive) return;
    if (!running) return;
    const id = setInterval(load, 2000);
    return () => clearInterval(id);
  }, [running, load, screenActive]);

  async function probe(full: boolean) {
    setBusy(true);
    try {
      setD(await api.fieldProbe(field, scope, full));
      toast.success('Probes queued; they run with your other simulations');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  if (error) return <Callout tone="gold">{error}</Callout>;
  if (!d) return <Skeleton className="h-32" />;
  return (
    <div className="grid gap-3 border border-border bg-s1 p-4">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <p className="break-all font-data text-sm text-hi">{d.field}</p>
          <p className="text-xs text-md">{d.description ?? 'No description'}</p>
          <p className="mt-1 font-data text-[10px] text-lo">
            {d.kind} · {d.scope.replace('EQUITY·', '')} · coverage {pct(d.coverage)} · {d.userCount ?? '—'} users · {d.alphaCount ?? '—'} alphas
          </p>
        </div>
        <div className="flex flex-wrap gap-1">
          {d.frequency ? <Badge variant="accent">updates {d.frequency}</Badge> : <Badge variant="neutral">not measured</Badge>}
          {onClose ? (
            <Button size="sm" variant="ghost" onClick={onClose}>
              Close
            </Button>
          ) : null}
        </div>
      </div>
      {d.probes.length ? (
        <ul className="grid gap-1.5">
          {d.probes.map((p) => (
            <li key={p.probe} className="grid grid-cols-[minmax(0,10rem)_minmax(0,1fr)_3.5rem] items-center gap-2 text-xs" title={p.expression}>
              <span className="truncate text-md">{p.name}</span>
              <span className="block h-1.5 bg-s2" aria-hidden="true">
                <span className={cn('block h-full', p.share == null ? 'bg-transparent' : p.share >= 0.8 ? 'bg-success' : p.share >= 0.25 ? 'bg-gold' : 'bg-danger')} style={{ width: `${Math.round((p.share ?? 0) * 100)}%` }} />
              </span>
              <span className="text-right font-data text-lo">{p.share != null ? pct(p.share) : (p.state ?? 'not run')}</span>
            </li>
          ))}
        </ul>
      ) : null}
      {d.frequency ? (
        <p className="text-xs text-md">
          Backfill <span className="text-hi">{d.backfill}</span>; change windows <span className="text-hi">{d.windows}</span>. Shorter windows mostly see a value that has not changed.
        </p>
      ) : null}
      {d.family ? (
        <p className="break-words text-[11px] text-lo">
          Family of {d.family.members.length}: {d.family.members.join(', ')}. One measured member usually speaks for the rest.
        </p>
      ) : null}
      {d.notes.map((n) => (
        <p key={n} className="text-[11px] text-lo">
          {n}
        </p>
      ))}
      {d.kind !== 'GROUP' ? (
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="accent" loading={busy} disabled={!d.quickCost || running} onClick={() => probe(false)}>
            <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" /> Quick dossier ({d.quickCost} sims)
          </Button>
          <Button size="sm" variant="outline" disabled={busy || !d.fullCost || running} onClick={() => probe(true)}>
            Full dossier ({d.fullCost} sims)
          </Button>
          {running ? <span className="self-center text-xs text-lo">running…</span> : null}
        </div>
      ) : null}
    </div>
  );
}
