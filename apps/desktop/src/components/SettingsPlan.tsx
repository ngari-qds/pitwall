import { useState } from 'react';
import { Button, NativeSelect, cn } from '@pitwall/ui';
import { Settings2 } from 'lucide-react';
import type { SettingsPlan, SimSettings } from '../ipc';
import { Drawer } from './Drawer';
import { SweepPicker, sweepSettings, type SweepChoice } from './Sweep';
import { choicesOf, useSettingsForm } from '../lib/useSettingsForm';
import { useRemembered } from '../lib/useRemembered';

export const SAME: SettingsPlan = { mode: 'same' };

/** A remembered settings plan for one place (`invent`, `templates`). */
export function useSettingsPlan(key: string): [SettingsPlan, (p: SettingsPlan) => void] {
  return useRemembered<SettingsPlan>(`settingsplan.${key}`, SAME);
}

const numbers = (text: string, integer: boolean) =>
  [...new Set(text.split(/[\s,]+/).map((x) => Number(x)).filter((x) => Number.isFinite(x) && x >= 0 && (!integer || Number.isInteger(x))))];

/**
 * How many alphas get their settings: the same for all (the settings above), each the Setup
 * Sheet's for the dataset it uses (its neutralization prior, decay, truncation…), or spread across
 * universes, neutralizations, decays and truncations you choose, each alpha one combination in
 * turn, so one batch covers several settings without multiplying its cost.
 */
export function SettingsPlanPicker({ base, value, onChange, className }: { base: Pick<SimSettings, 'instrumentType' | 'region' | 'delay' | 'universe' | 'neutralization' | 'decay' | 'truncation'>; value: SettingsPlan; onChange: (p: SettingsPlan) => void; className?: string }) {
  const form = useSettingsForm({ instrumentType: base.instrumentType, region: base.region, delay: base.delay, universe: base.universe });
  const universes = form?.universes ?? [];
  const neutralizations = choicesOf(form, 'neutralization');
  const spread = value.mode === 'spread' ? value : { mode: 'spread' as const, universes: [], neutralizations: [], decays: [], truncations: [] };
  const toggle = (list: string[], x: string) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x]);
  const chip = (on: boolean) => cn('ah-focus-ring border px-1.5 py-0.5 font-data text-[11px]', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi');
  return (
    <div className={cn('grid gap-1.5', className)}>
      <label className="flex flex-wrap items-center gap-2 text-[11px] text-lo">
        <span className="font-body text-[10px] font-semibold uppercase tracking-widest">Settings per alpha</span>
        <NativeSelect
          className="min-h-7 w-auto py-0 text-xs"
          value={value.mode}
          onChange={(e) => onChange(e.target.value === 'spread' ? spread : e.target.value === 'advised' ? { mode: 'advised' } : SAME)}
          aria-label="Settings per alpha"
        >
          <option value="same">the same for all</option>
          <option value="advised">each its own, from the Setup Sheet</option>
          <option value="spread">spread across settings I choose</option>
        </NativeSelect>
        <span>
          {value.mode === 'same'
            ? `${base.universe} · ${base.neutralization} · decay ${base.decay}`
            : value.mode === 'advised'
              ? 'neutralization, decay and truncation chosen for the data each alpha uses'
              : 'each alpha one combination, in turn: no extra simulations'}
        </span>
      </label>
      {value.mode === 'spread' ? (
        <div className="grid gap-1">
          {universes.length > 1 ? (
            <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Universes to spread across">
              <span className="w-24 text-[10px] text-lo">universes</span>
              {universes.map((u) => (
                <button key={u} type="button" aria-pressed={spread.universes.includes(u)} className={chip(spread.universes.includes(u))} onClick={() => onChange({ ...spread, universes: toggle(spread.universes, u) })}>
                  {u}
                </button>
              ))}
            </div>
          ) : null}
          {neutralizations.length > 1 ? (
            <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Neutralizations to spread across">
              <span className="w-24 text-[10px] text-lo">neutralizations</span>
              {neutralizations.map((n) => (
                <button key={n} type="button" aria-pressed={spread.neutralizations.includes(n)} className={chip(spread.neutralizations.includes(n))} onClick={() => onChange({ ...spread, neutralizations: toggle(spread.neutralizations, n) })}>
                  {n.toLowerCase()}
                </button>
              ))}
            </div>
          ) : null}
          <div className="flex flex-wrap items-center gap-3 text-[11px] text-lo">
            <label className="flex items-center gap-1">
              decays
              <input
                className="ah-focus-ring w-28 border border-border bg-s1 px-1.5 py-0.5 font-data text-[11px] text-hi"
                defaultValue={spread.decays.join(', ')}
                placeholder={String(base.decay)}
                onBlur={(e) => onChange({ ...spread, decays: numbers(e.target.value, true).filter((d) => d <= 512) })}
                aria-label="Decays to spread across"
              />
            </label>
            <label className="flex items-center gap-1">
              truncations
              <input
                className="ah-focus-ring w-28 border border-border bg-s1 px-1.5 py-0.5 font-data text-[11px] text-hi"
                defaultValue={spread.truncations.join(', ')}
                placeholder={String(base.truncation)}
                onBlur={(e) => onChange({ ...spread, truncations: numbers(e.target.value, false).filter((t) => t > 0 && t <= 1) })}
                aria-label="Truncations to spread across"
              />
            </label>
          </div>
        </div>
      ) : null}
    </div>
  );
}

/** The plan in a few words. */
export function planSummary(base: Pick<SimSettings, 'universe' | 'neutralization' | 'decay'>, plan: SettingsPlan): string {
  if (plan.mode === 'same') return `${base.universe} · ${base.neutralization.toLowerCase()} · decay ${base.decay}`;
  if (plan.mode === 'advised') return 'each its own, from the Setup Sheet';
  const n = Math.max(1, plan.universes.length) * Math.max(1, plan.neutralizations.length) * Math.max(1, plan.decays.length) * Math.max(1, plan.truncations.length);
  return `spread over ${n} setting${n === 1 ? '' : 's'}, in turn`;
}

/**
 * One line, kept beside the Simulate button: how alphas get their settings and where else they
 * are tried, with the choices in a drawer so a long list never pushes the button off screen.
 */
export function AlphaSettingsBar({ base, plan, onPlan, sweep, onSweep, className }: { base: SimSettings; plan: SettingsPlan; onPlan: (p: SettingsPlan) => void; sweep: SweepChoice; onSweep: (s: SweepChoice) => void; className?: string }) {
  const [open, setOpen] = useState(false);
  const extra = sweepSettings(base, sweep).length - 1;
  return (
    <div className={cn('flex min-w-0 flex-wrap items-center gap-2 text-[11px] text-lo', className)}>
      <span className="font-body text-[10px] font-semibold uppercase tracking-widest">Settings</span>
      <span className="min-w-0 truncate text-md">{planSummary(base, plan)}</span>
      <span>{extra > 0 ? `· also in ${extra} other setting${extra === 1 ? '' : 's'}` : '· no other settings'}</span>
      <Button size="sm" variant="ghost" onClick={() => setOpen(true)} aria-label="Change the settings per alpha and where else they are tried">
        <Settings2 className="h-3.5 w-3.5" aria-hidden="true" /> Change
      </Button>
      <Drawer open={open} title="Settings for these alphas" subtitle={`${base.region} D${base.delay} · ${base.universe}`} onClose={() => setOpen(false)}>
        <div className="grid gap-4">
          <SettingsPlanPicker base={base} value={plan} onChange={onPlan} />
          <SweepPicker base={base} value={sweep} onChange={onSweep} />
        </div>
      </Drawer>
    </div>
  );
}
