import { useEffect, useRef, useState } from 'react';
import { Button, Input, NativeSelect, ToggleRow, cn } from '@pitwall/ui';
import { Gauge, X } from 'lucide-react';
import toast from '../lib/toast';
import { api, errorMessage, type Concurrency, type ConcurrencySettings } from '../ipc';
import { useScreenActive } from '../lib/screenActive';

/** Tells every open concurrency view that the settings changed. */
const CHANGED = 'pw:concurrency';

export function useConcurrency(enabled = true) {
  const screenActive = useScreenActive();
  const [c, setC] = useState<Concurrency | null>(null);
  useEffect(() => {
    if (!enabled) {
      setC(null);
      return;
    }
    if (!screenActive) return;
    let current = true;
    const load = () => {
      api.concurrencyGet().then((next) => { if (current) setC(next); }, () => { if (current) setC(null); });
    };
    load();
    const id = setInterval(load, 5000);
    window.addEventListener(CHANGED, load);
    return () => {
      current = false;
      clearInterval(id);
      window.removeEventListener(CHANGED, load);
    };
  }, [enabled, screenActive]);
  const save = async (next: ConcurrencySettings) => {
    try {
      setC(await api.concurrencySet(next));
      window.dispatchEvent(new CustomEvent(CHANGED));
    } catch (e) {
      toast.error(errorMessage(e));
    }
  };
  return { c: enabled ? c : null, save };
}

const settingsOf = (c: Concurrency): ConcurrencySettings => ({ limit: c.limit, superLimit: c.superLimit, agnosticLimit: c.agnosticLimit, lanes: c.lanes, agentsTune: c.agentsTune, batchSize: c.batchSize, noticeSharpe: c.noticeSharpe });

/**
 * The one concurrency setting every way of simulating uses: the Workbench, Invent, templates,
 * SuperAlphas, campaigns and the autopilot. BRAIN runs 8 simulations at once for your account in
 * all, the website and the API together; SuperAlphas at most 3 and region-agnostic alphas at most 2.
 */
export function ConcurrencyEditor({ compact = false }: { compact?: boolean }) {
  const { c, save } = useConcurrency();
  if (!c) return <p className="text-xs text-lo">Loading…</p>;
  const set = (patch: Partial<ConcurrencySettings>) => void save({ ...settingsOf(c), ...patch });
  const row = (label: string, hint: string, value: number, max: number, onChange: (n: number) => void) => (
    <label className="grid min-w-0 grid-cols-[minmax(0,1fr)_4.5rem] items-center gap-3">
      <span className="grid min-w-0">
        <span className="text-sm text-hi">{label}</span>
        {compact ? null : <span className="text-[11px] leading-snug text-lo">{hint}</span>}
      </span>
      <NativeSelect className="min-h-9 py-1 text-sm" value={value} onChange={(e) => onChange(Number(e.target.value))} aria-label={label}>
        {Array.from({ length: max }, (_, i) => i + 1).map((n) => (
          <option key={n} value={n}>
            {n}
          </option>
        ))}
      </NativeSelect>
    </label>
  );
  const cut = c.observedUntil && c.effective < c.limit;
  return (
    <div className="grid min-w-0 gap-3">
      {row('Requests with BRAIN at once', 'Each one batch (a multi-simulation) or a single simulation. BRAIN gives your account 8 in all, shared with the website: leave some free if you use it at the same time.', c.limit, 8, (n) => set({ limit: n }))}
      {row('Simulations per batch', 'Everything queued (the Workbench, Invent, templates, campaigns) goes in batches of this many with the same settings, one multi-simulation each; BRAIN takes at most 10.', c.batchSize, 10, (n) => set({ batchSize: n }))}
      <label className="grid min-w-0 grid-cols-[minmax(0,1fr)_4.5rem] items-center gap-3">
        <span className="grid min-w-0">
          <span className="text-sm text-hi">Announce a batch above |Sharpe|</span>
          {compact ? null : <span className="text-[11px] leading-snug text-lo">One notice when a batch finishes, with its best Sharpe, only if an alpha in it beats this either way (a negative one is worth flipping).</span>}
        </span>
        <Input
          key={c.noticeSharpe}
          className="min-h-9 py-1 text-sm"
          inputMode="decimal"
          defaultValue={String(c.noticeSharpe)}
          aria-label="Announce a batch above this absolute Sharpe"
          onBlur={(e) => {
            const n = Number(e.target.value);
            if (Number.isFinite(n) && n >= 0 && n <= 10 && n !== c.noticeSharpe) set({ noticeSharpe: n });
          }}
        />
      </label>
      {row('SuperAlphas at once', 'Up to 3 without GLB. One GLB SuperAlpha can run alongside one SuperAlpha from another region.', c.superLimit, Math.min(3, c.limit), (n) => set({ superLimit: n }))}
      {row('Region-agnostic alphas at once', 'Region ALL: BRAIN runs at most 2.', c.agnosticLimit, Math.min(2, c.limit), (n) => set({ agnosticLimit: n }))}
      {row('Campaigns simulating at once', 'With 1, campaigns take turns: the next starts when one has nothing left with BRAIN.', c.lanes, 4, (n) => set({ lanes: n }))}
      <ToggleRow label="Let the agents tune it (never above these)" checked={c.agentsTune} onChange={(e) => set({ agentsTune: e.target.checked })} />
      <p className={cn('text-[11px] leading-snug', cut ? 'text-gold-ink' : 'text-lo')}>
        Now: {c.inFlight} of {c.effective} with BRAIN{c.superInFlight ? ` (${c.superInFlight} SuperAlpha)` : ''}.
        {cut ? ` BRAIN said its slots were full, so the queue keeps to ${c.effective} until ${new Date(c.observedUntil ?? 0).toLocaleTimeString()}; nothing fails meanwhile, it waits.` : ' A send BRAIN refuses for lack of a slot waits and goes again; it never fails.'}
      </p>
    </div>
  );
}

/** One line before anything is simulated: how many go to BRAIN at once, with a way to change it. */
export function ConcurrencyChip({ className }: { className?: string }) {
  const { c } = useConcurrency();
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener('mousedown', close);
    return () => window.removeEventListener('mousedown', close);
  }, [open]);
  return (
    <div ref={box} className={cn('relative inline-flex min-w-0', className)}>
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="ah-focus-ring inline-flex min-w-0 items-center gap-1.5 border border-border px-2 py-1 text-[11px] text-md hover:border-border-hi"
        title="Concurrency: one setting for every way of simulating"
      >
        <Gauge className={cn('h-3.5 w-3.5 shrink-0', c?.brainPausedSecs ? 'text-gold-ink' : 'text-accent-ink')} aria-hidden="true" />
        {c?.brainPausedSecs ? (
          <span className="truncate text-gold-ink" title="BRAIN answered 429: every BRAIN request waits as long as it recommended, then carries on by itself">
            BRAIN asked to wait · {c.brainPausedSecs >= 120 ? `${Math.ceil(c.brainPausedSecs / 60)} min` : `${c.brainPausedSecs} s`}
          </span>
        ) : (
          <span className="truncate">{c ? `${c.effective} at once · ${c.batchSize} per batch · ${c.lanes === 1 ? 'campaigns take turns' : `${c.lanes} campaigns at once`}` : 'concurrency…'}</span>
        )}
      </button>
      {open ? (
        <div className="absolute right-0 top-full z-40 mt-1 w-[22rem] max-w-[90vw] border border-border bg-s1 p-4 shadow-card" role="dialog" aria-label="Concurrency">
          <div className="mb-3 flex items-center justify-between">
            <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Concurrency, for everything</span>
            <Button size="sm" variant="ghost" onClick={() => setOpen(false)} aria-label="Close">
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>
          <ConcurrencyEditor compact />
        </div>
      ) : null}
    </div>
  );
}
