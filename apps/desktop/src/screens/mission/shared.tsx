import { useEffect, type ReactNode } from 'react';
import { Badge, Card, cn } from '@pitwall/ui';
import { X } from 'lucide-react';
import type { RunStatus, StructureClass, TaskStateName } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { useScreenActive } from '../../lib/screenActive';

export const STRUCTURE_LABEL: Record<StructureClass, string> = {
  singleField: 'Single field',
  singleDataset: 'Single dataset',
  crossDataset: 'Cross-dataset',
  wide: 'Wide',
};

const STATUS_VARIANT: Record<RunStatus | TaskStateName, 'accent' | 'fire' | 'gold' | 'success' | 'danger' | 'neutral'> = {
  draft: 'neutral',
  running: 'accent',
  paused: 'gold',
  completed: 'success',
  stopped: 'neutral',
  failed: 'danger',
  archived: 'neutral',
  queued: 'neutral',
  waiting: 'gold',
  done: 'success',
  cancelled: 'neutral',
};

export function StatusBadge({ status }: { status: RunStatus | TaskStateName }) {
  return <Badge variant={STATUS_VARIANT[status]}>{status}</Badge>;
}

const time = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
export const fmtTime = (ms: number) => time.format(ms);

/** The funnel's main stages as one-hue bars, widths relative to everything simulated. */
const FUNNEL: { key: string; label: string; also?: string[] }[] = [
  { key: 'simulated', label: 'Simulated', also: ['screened', 'local', 'robust', 'shortlisted', 'described', 'submitted', 'parked'] },
  { key: 'screened', label: 'Passed free gates', also: ['local', 'robust', 'shortlisted', 'described', 'submitted', 'parked'] },
  { key: 'local', label: 'Passed local gates', also: ['robust', 'shortlisted', 'described', 'submitted', 'parked'] },
  { key: 'robust', label: 'Robust', also: ['shortlisted', 'described', 'submitted', 'parked'] },
  { key: 'shortlisted', label: 'Shortlisted', also: ['described', 'submitted', 'parked'] },
];

export function funnelCounts(funnel: Record<string, number>, rejections: [string, number][]) {
  const at = (k: string) => funnel[k] ?? 0;
  // Rejections after simulation still count as simulated.
  const rejectedAfter = rejections.filter(([g]) => !['lint', 'duplicate', 'structure', 'scrutineer', 'settings', 'budget', 'stopped'].includes(g)).reduce((s, [, n]) => s + n, 0);
  return FUNNEL.map((f) => ({ ...f, n: at(f.key) + (f.also ?? []).reduce((s, k) => s + at(k), 0) + (f.key === 'simulated' ? rejectedAfter : 0) }));
}

export function FunnelBars({ funnel, rejections, className }: { funnel: Record<string, number>; rejections: [string, number][]; className?: string }) {
  const rows = funnelCounts(funnel, rejections);
  const top = Math.max(1, rows[0].n);
  return (
    <div className={cn('grid gap-1.5', className)} role="table" aria-label="Quality funnel">
      {rows.map((r) => (
        <div key={r.key} className="grid grid-cols-[9.5rem_1fr_3.5rem] items-center gap-3" role="row">
          <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo" role="rowheader">{r.label}</span>
          <div className="h-2 bg-s2" role="cell" aria-hidden="true">
            <div className="h-full bg-accent" style={{ width: `${(r.n / top) * 100}%`, minWidth: r.n ? 2 : 0 }} />
          </div>
          <span className="text-right font-data text-xs text-hi" role="cell">{fmtInt(r.n)}</span>
        </div>
      ))}
    </div>
  );
}

/** A plain modal: Escape or the close button dismisses it. */
export function Dialog({ title, onClose, children, wide }: { title: ReactNode; onClose: () => void; children: ReactNode; wide?: boolean }) {
  const screenActive = useScreenActive();
  useEffect(() => {
    // A dialog left open on a hidden screen does not take the Escape key.
    if (!screenActive) return;
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose, screenActive]);
  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center overflow-y-auto bg-black/60 p-4 pt-[8vh]" role="dialog" aria-modal="true" onClick={onClose}>
      <Card className={cn('w-full p-6', wide ? 'max-w-4xl' : 'max-w-2xl')} onClick={(e) => e.stopPropagation()}>
        <div className="mb-4 flex items-start justify-between gap-4">
          <h3 className="font-display text-xl uppercase tracking-wide text-hi">{title}</h3>
          <button type="button" className="text-lo hover:text-hi" onClick={onClose} aria-label="Close">
            <X className="h-5 w-5" aria-hidden="true" />
          </button>
        </div>
        {children}
      </Card>
    </div>
  );
}

/** Who answered, shortened for chips: `rules (…)` or `Role · provider:model`. */
export function actorLabel(actor: string) {
  if (actor.startsWith('rules')) return 'rules';
  return actor.length > 40 ? `${actor.slice(0, 40)}…` : actor;
}
