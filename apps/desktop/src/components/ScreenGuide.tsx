import { useEffect, useState } from 'react';
import { Button, cn } from '@pitwall/ui';
import { ChevronRight, Compass, Loader2, X } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type DataOverview, type SyncJob } from '../ipc';
import { useRemembered } from '../lib/useRemembered';
import { useScreenActive } from '../lib/screenActive';

/** What a screen needs before it is useful. */
export type Need = 'access' | 'catalog' | 'alphas' | 'pnl';

const NEED: Record<Need, { label: string; job: SyncJob; kind: string }> = {
  access: { label: 'what this account may use', job: { job: 'access' }, kind: 'access' },
  catalog: { label: 'a data catalog with fields', job: { job: 'catalog', scopes: [], fields: true, mode: { kind: 'missing' }, datasets: [] }, kind: 'catalog' },
  alphas: { label: 'your submitted alphas', job: { job: 'alphas', full: false, scope: {}, set: 'submitted' }, kind: 'alphas' },
  pnl: { label: 'the daily PnL of your live alphas', job: { job: 'pnl', limit: null, alphaIds: [], scope: { status: 'ACTIVE' }, refresh: false }, kind: 'pnl' },
};

// One read of the Data overview shared by every guide on screen, refreshed at most every 20 s.
let cached: { at: number; p: Promise<DataOverview> } | null = null;
function overview(force = false): Promise<DataOverview> {
  if (force || !cached || Date.now() - cached.at > 20_000) cached = { at: Date.now(), p: api.dataOverview() };
  return cached.p;
}

function missing(d: DataOverview, needs: Need[]): Need[] {
  return needs.filter((n) => {
    if (n === 'access') return !d.accessFetchedAt;
    if (n === 'catalog') return !d.scopes.some((s) => s.fields > 0);
    if (n === 'alphas') return !d.alphasSyncedUntil;
    return d.pnl.alphas > 0 && d.pnl.withSeries === 0;
  });
}

/**
 * Where a screen starts, on one line under its title: what to set up first (anything it needs that
 * is not there yet, with the sync that fetches it) and its steps in order. The steps can be folded
 * away (remembered per screen); what is missing always shows.
 */
export function ScreenGuide({ id, steps, needs = [], className }: { id: string; steps: string[]; needs?: Need[]; className?: string }) {
  const screenActive = useScreenActive();
  const [open, setOpen] = useRemembered(`guide.${id}`, false);
  const [gaps, setGaps] = useState<Need[]>([]);
  const [running, setRunning] = useState<Set<string>>(new Set());
  const key = needs.join(',');
  useEffect(() => {
    if (!screenActive) return;
    if (!needs.length) return;
    let live = true;
    const load = (force = false) =>
      overview(force)
        .then((d) => {
          if (!live) return;
          setGaps(missing(d, needs));
          setRunning(new Set(d.jobs.filter((j) => ['queued', 'running', 'waiting'].includes(j.state)).map((j) => JSON.stringify(j.params ?? ''))));
        })
        .catch(() => undefined);
    load();
    const t = setInterval(() => load(true), 8000);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [key, screenActive]); // eslint-disable-line react-hooks/exhaustive-deps

  async function fetchNeed(n: Need) {
    try {
      await api.syncQueue(NEED[n].job);
      toast(`Fetching ${NEED[n].label} in the background (Data → Jobs).`);
      overview(true);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  const busy = (n: Need) => [...running].some((p) => p.includes(`"job":"${NEED[n].kind}"`));

  if (!gaps.length && !open) {
    return (
      <button type="button" onClick={() => setOpen(true)} className={cn('ah-focus-ring inline-flex w-fit shrink-0 items-center gap-1 text-[11px] text-lo hover:text-hi', className)}>
        <Compass className="h-3.5 w-3.5" aria-hidden="true" /> Where to start
      </button>
    );
  }
  return (
    <div className={cn('flex min-w-0 shrink-0 flex-wrap items-center gap-x-2 gap-y-1 border-l-2 border-accent bg-accent/5 px-3 py-1.5 text-xs', className)} role="note" aria-label="Where to start">
      {gaps.map((n) => (
        <span key={n} className="inline-flex items-center gap-1.5 text-gold-ink">
          First: {NEED[n].label}
          {busy(n) ? (
            <span className="inline-flex items-center gap-1 text-lo">
              <Loader2 className="h-3 w-3 animate-spin" aria-hidden="true" /> fetching
            </span>
          ) : (
            <Button size="sm" variant="outline" className="min-h-6 px-2 py-0 text-[10px]" onClick={() => fetchNeed(n)}>
              Fetch
            </Button>
          )}
        </span>
      ))}
      {open ? (
        <>
          <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-accent-ink">Start here</span>
          {steps.map((s, i) => (
            <span key={s} className="inline-flex min-w-0 items-center gap-1 text-md">
              {i ? <ChevronRight className="h-3 w-3 shrink-0 text-lo" aria-hidden="true" /> : null}
              <span className="font-data text-[10px] text-accent-ink">{i + 1}</span> {s}
            </span>
          ))}
          <button type="button" onClick={() => setOpen(false)} className="ah-focus-ring ml-auto text-lo hover:text-hi" aria-label="Fold the steps away">
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </>
      ) : null}
    </div>
  );
}
