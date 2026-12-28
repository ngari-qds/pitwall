import { useCallback, useEffect, useRef, useState } from 'react';
import { Badge, Button, Callout, Skeleton, cn } from '@pitwall/ui';
import { ChevronDown, FlaskConical, Play } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type Instrument, type InstrumentView, type Robustness, type Verdict } from '../../ipc';
import { useScreenActive } from '../../lib/screenActive';

export const VERDICT_TONE: Record<Verdict['state'], 'success' | 'gold' | 'danger' | 'neutral' | 'accent'> = {
  pass: 'success',
  warn: 'gold',
  fail: 'danger',
  pending: 'accent',
  skip: 'neutral',
};

const running = (r: Robustness | null) => !!r?.instruments.some((i) => i.variants.some((v) => v.state === 'queued' || v.state === 'running' || v.state === 'sent'));

function InstrumentCard({ view, picked, onPick }: { view: InstrumentView; picked: boolean; onPick: (on: boolean) => void }) {
  const [open, setOpen] = useState(false);
  const v = view.verdict;
  return (
    <li className={cn('grid content-start gap-2 border p-3', picked ? 'border-accent bg-accent/5' : 'border-border')}>
      <div className="flex items-start justify-between gap-2">
        <label className={cn('flex min-w-0 items-center gap-2', view.cost ? 'cursor-pointer' : 'cursor-default')} title={view.why}>
          <input type="checkbox" className="ah-focus-ring h-4 w-4 accent-accent" checked={picked} disabled={!view.cost} onChange={(e) => onPick(e.target.checked)} aria-label={`Run ${view.title}`} />
          <span className="text-sm text-hi">{view.title}</span>
        </label>
        <span className="flex shrink-0 gap-1">
          <Badge variant={VERDICT_TONE[v.state]}>{v.state}</Badge>
          {view.cost ? <Badge variant="neutral">{view.cost} sim{view.cost === 1 ? '' : 's'}</Badge> : null}
        </span>
      </div>
      <p className="break-words text-xs text-md">{v.detail}</p>
      {view.variants.length || view.notes.length ? (
        <button type="button" className="ah-focus-ring flex items-center gap-1 justify-self-start font-body text-[10px] font-semibold uppercase tracking-widest text-lo hover:text-hi" aria-expanded={open} onClick={() => setOpen(!open)}>
          <ChevronDown className={cn('h-3 w-3 transition-transform', open && 'rotate-180')} aria-hidden="true" />
          {view.variants.length} variant{view.variants.length === 1 ? '' : 's'}
        </button>
      ) : null}
      {open ? (
        <ul className="grid gap-1 border-t border-border pt-2">
          {view.variants.map((x) => (
            <li key={x.requestHash} className="flex items-baseline justify-between gap-2 text-xs">
              <span className="min-w-0 break-words text-md" title={x.expression}>
                {x.label}
              </span>
              <span className={cn('shrink-0 font-data', x.threshold != null && x.sharpe != null && x.sharpe < x.threshold ? 'text-danger-ink' : 'text-hi')}>
                {x.sharpe != null ? x.sharpe.toFixed(2) : (x.state ?? 'not run')}
                {x.threshold != null ? <span className="text-lo"> / {x.threshold.toFixed(2)}</span> : null}
              </span>
            </li>
          ))}
          {view.notes.map((n) => (
            <li key={n} className="text-[11px] text-lo">
              {n}
            </li>
          ))}
        </ul>
      ) : null}
    </li>
  );
}

/**
 * The robustness instruments for one alpha, each with what it costs before anything runs and what
 * it found. Tick the ones to run, or run everything; results that exist cost nothing. Variants run
 * as diagnostic trials, so they never count against the alpha's deflated Sharpe.
 */
export function RobustnessPanel({ alphaId, onChanged }: { alphaId: string; onChanged?: () => void }) {
  const screenActive = useScreenActive();
  const [r, setR] = useState<Robustness | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<Instrument[]>([]);
  const [busy, setBusy] = useState(false);

  const load = useCallback(() => {
    api
      .robustness(alphaId)
      .then((x) => {
        setR(x);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, [alphaId]);
  useEffect(load, [load]);
  const live = running(r);
  const was = useRef(false);
  useEffect(() => {
    if (!screenActive) return;
    // When the last variant finishes, whatever depends on the results (the checklist) reloads.
    if (was.current && !live) onChanged?.();
    was.current = live;
    if (!live) return;
    const id = setInterval(load, 2000);
    return () => clearInterval(id);
  }, [live, load, screenActive]); // eslint-disable-line react-hooks/exhaustive-deps

  async function run(which: Instrument[]) {
    setBusy(true);
    try {
      const next = await api.robustnessRun(alphaId, which);
      setR(next);
      setPicked([]);
      const n = (r?.cost ?? 0) - next.cost;
      toast.success(n > 0 ? `${n} diagnostic simulation${n === 1 ? '' : 's'} queued` : 'Nothing new to run');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  if (error) return <Callout tone="gold">{error}</Callout>;
  if (!r) return <Skeleton className="h-40" />;
  const pickedCost = r.instruments.filter((i) => picked.includes(i.instrument)).reduce((n, i) => n + i.cost, 0);
  return (
    <div className="grid gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-md">
          {r.cost ? `${r.cost} simulation${r.cost === 1 ? '' : 's'} complete every instrument` : 'Every instrument has run'}
          {r.sharpe != null ? ` · base Sharpe ${r.sharpe.toFixed(2)}` : ''}
          {live ? ' · running…' : ''}
        </p>
        <div className="flex flex-wrap gap-2">
          {picked.length ? (
            <Button size="sm" variant="accent" loading={busy} onClick={() => run(picked)}>
              <Play className="h-3.5 w-3.5" aria-hidden="true" /> Run {picked.length} ({pickedCost} sims)
            </Button>
          ) : null}
          <Button size="sm" variant="outline" loading={busy && !picked.length} disabled={!r.cost} onClick={() => run(r.instruments.map((i) => i.instrument))}>
            <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" /> Run all ({r.cost})
          </Button>
        </div>
      </div>
      <div className="grid gap-1.5">
        <p className="flex flex-wrap items-center gap-2 text-xs text-md">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-hi">Free checks</span>
          <span className="text-lo">from what is stored, before any simulation is spent:</span>
          {(['pass', 'warn', 'fail', 'skip'] as const).map((k) => {
            const n = r.free.filter((f) => f.verdict.state === k).length;
            return n ? <Badge key={k} variant={VERDICT_TONE[k]}>{n} {k}</Badge> : null;
          })}
        </p>
        <ul className="grid gap-1.5 sm:grid-cols-2 2xl:grid-cols-3">
          {r.free.map((f) => (
            <li key={f.key} className="grid gap-0.5 border border-dashed border-border px-2.5 py-2">
              <span className="flex items-center justify-between gap-2">
                <span className="text-xs text-hi">{f.label}</span>
                <Badge variant={VERDICT_TONE[f.verdict.state]}>{f.verdict.state}</Badge>
              </span>
              <span className="break-words text-[11px] text-md">{f.verdict.detail}</span>
            </li>
          ))}
        </ul>
      </div>
      <ul className="grid gap-2 sm:grid-cols-2 2xl:grid-cols-3">
        {r.instruments.map((i) => (
          <InstrumentCard key={i.instrument} view={i} picked={picked.includes(i.instrument)} onPick={(on) => setPicked((p) => (on ? [...p, i.instrument] : p.filter((x) => x !== i.instrument)))} />
        ))}
      </ul>
    </div>
  );
}
