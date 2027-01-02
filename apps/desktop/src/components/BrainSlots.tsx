import { cn } from '@pitwall/ui';
import { createContext, useContext, type ReactNode } from 'react';
import type { Concurrency } from '../ipc';
import { useConcurrency } from './Concurrency';

const BrainSlotContext = createContext<Concurrency | null>(null);

export function BrainSlotProvider({ enabled, children }: { enabled: boolean; children: ReactNode }) {
  const { c } = useConcurrency(enabled);
  return <BrainSlotContext.Provider value={c}>{children}</BrainSlotContext.Provider>;
}

export function useBrainSlots() {
  return useContext(BrainSlotContext);
}

function breakdown(c: Concurrency) {
  const regionalSuper = Math.max(0, c.superInFlight - c.globalSuperInFlight);
  const regionalLimit = c.globalSuperInFlight > 0
    ? Math.min(c.regionalSuperWithGlobalLimit, Math.max(0, c.superLimit - c.globalSuperInFlight))
    : c.superLimit;
  return {
    regular: `${Math.max(0, c.inFlight - c.superInFlight)}/${c.accountLimit}`,
    all: `${c.agnosticInFlight}/${c.agnosticLimit}`,
    regionalSuper: `${regionalSuper}/${regionalLimit}`,
    globalSuper: `${c.globalSuperInFlight}/${c.globalSuperLimit}`,
    globalWaiting: regionalSuper > c.regionalSuperWithGlobalLimit,
  };
}

export function brainSlotsTitle(c: Concurrency) {
  const slots = breakdown(c);
  return [
    `Pitwall tracks ${c.inFlight} in use · current queue cap ${c.effective} · shared BRAIN account cap ${c.accountLimit}.`,
    `Regular ${slots.regular}, including ALL ${slots.all} (BRAIN caps ALL at 2).`,
    `SuperAlpha other regions ${slots.regionalSuper} · GLB ${slots.globalSuper}.`,
    'Up to 3 regional SuperAlphas without GLB. A GLB SuperAlpha can run with one other SuperAlpha.',
    slots.globalWaiting ? 'GLB waits until at most one other SuperAlpha is running.' : null,
    c.effective < c.limit ? `Pitwall temporarily lowered the cap from ${c.limit} after BRAIN reported its slots were full.` : null,
    c.brainPausedSecs ? `Sending is paused by BRAIN for about ${c.brainPausedSecs}s.` : null,
    'All requests share the account cap with the BRAIN website. Each batch uses one slot.',
  ].filter(Boolean).join('\n');
}

export function BrainSlots({ concurrency: c, compact = false }: { concurrency: Concurrency; compact?: boolean }) {
  const slots = breakdown(c);
  const label = brainSlotsTitle(c);
  if (compact) return <div role="img" aria-label={label} className="flex shrink-0 gap-2 border-l border-white/10 px-3">
    <span className="flex gap-0.5" aria-hidden="true">
      {Array.from({ length: 8 }, (_, i) => <span key={i} className={cn('h-2.5 w-3 border border-emerald-400/45', i < Math.max(0, c.inFlight - c.superInFlight) && 'bg-emerald-400')} />)}
    </span>
    <span className="flex gap-0.5" aria-hidden="true">
      {Array.from({ length: 3 }, (_, i) => <span key={i} className={cn('h-2.5 w-3 border border-violet-400/45', i < c.superInFlight && 'bg-violet-400')} />)}
    </span>
  </div>;
  return <div className={cn('min-w-0', compact ? 'flex shrink-0 items-center gap-2 border-l border-white/10 px-3 text-white/75' : 'grid gap-1.5 text-[11px] text-md')} title={label} aria-label={label} role="img">
    <div className="flex flex-wrap items-center gap-2" aria-hidden="true">
      <span className="whitespace-nowrap font-data text-[11px]">BRAIN {c.inFlight}/{c.effective} in use</span>
      <span className="flex gap-0.5">
        {Array.from({ length: c.accountLimit }, (_, index) => <span key={index} className={cn('h-2.5 w-3 border',
          index < c.inFlight ? 'border-success bg-success'
            : index < c.effective ? compact ? 'border-white/35' : 'border-accent/60'
              : index < c.limit ? 'border-dashed border-gold' : compact ? 'border-white/10 bg-white/5' : 'border-border')} />)}
      </span>
    </div>
    {compact ? null : <div className="flex flex-wrap gap-x-3 gap-y-1" aria-hidden="true">
      <span>Regular <b className="font-data text-hi">{slots.regular}</b> · ALL <b className="font-data text-hi">{slots.all}</b></span>
      <span>SuperAlpha <b className="font-data text-hi">{slots.regionalSuper}</b> other · GLB <b className="font-data text-hi">{slots.globalSuper}</b></span>
    </div>}
  </div>;
}
