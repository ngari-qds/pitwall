import { useEffect, useState } from 'react';
import { cn } from '@pitwall/ui';
import { api, type SimSettings } from '../ipc';
import { choicesOf, useSettingsForm } from '../lib/useSettingsForm';
import { useRemembered } from '../lib/useRemembered';

/** Other settings to try expressions in besides the chosen ones. */
export interface SweepChoice {
  universes: string[];
  neutralizations: string[];
}

export const NO_SWEEP: SweepChoice = { universes: [], neutralizations: [] };

/** A sweep remembered per place (`key`), so it survives leaving the screen. */
export function useSweep(key: string): [SweepChoice, (s: SweepChoice) => void] {
  return useRemembered<SweepChoice>(`sweep.${key}`, NO_SWEEP);
}

const same = (a: string, b: string) => a.toUpperCase() === b.toUpperCase();

/** The settings to simulate with: the chosen ones first, then every other universe × neutralization. */
export function sweepSettings(base: SimSettings, sweep: SweepChoice): SimSettings[] {
  const universes = [base.universe, ...sweep.universes.filter((u) => !same(u, base.universe))];
  const neutralizations = [base.neutralization, ...sweep.neutralizations.filter((n) => !same(n, base.neutralization))];
  const out: SimSettings[] = [];
  for (const universe of universes) for (const neutralization of neutralizations) out.push({ ...base, universe, neutralization });
  return out;
}

/** Universes whose catalog is fetched (an expression can be checked there before it is sent). */
function useCatalogued(region: string, delay: number, instrumentType: string): Set<string> | null {
  const [set, setSet] = useState<Set<string> | null>(null);
  useEffect(() => {
    let live = true;
    api
      .dataOverview()
      .then((d) => live && setSet(new Set(d.scopes.filter((s) => s.fields > 0 && s.scope.region === region && s.scope.delay === delay && s.scope.instrumentType === instrumentType).map((s) => s.scope.universe.toUpperCase()))))
      .catch(() => live && setSet(null));
    return () => {
      live = false;
    };
  }, [region, delay, instrumentType]);
  return set;
}

/**
 * "Also try in": other universes of the same region and delay, and other neutralizations, each
 * expression is simulated in besides the chosen settings. Only what this account is offered; a
 * universe whose catalog is not fetched cannot be chosen (its expressions could not be checked
 * before they are sent).
 */
export function SweepPicker({ base, value, onChange, className }: { base: Pick<SimSettings, 'instrumentType' | 'region' | 'delay' | 'universe' | 'neutralization'>; value: SweepChoice; onChange: (s: SweepChoice) => void; className?: string }) {
  const form = useSettingsForm({ instrumentType: base.instrumentType, region: base.region, delay: base.delay, universe: base.universe });
  const catalogued = useCatalogued(base.region, base.delay, base.instrumentType);
  const universes = (form?.universes ?? []).filter((u) => !same(u, base.universe));
  const neutralizations = choicesOf(form, 'neutralization').filter((n) => !same(n, base.neutralization));
  const toggle = (list: string[], x: string) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x]);
  // A remembered choice keeps only what this scope offers (another region has other universes).
  useEffect(() => {
    if (!form) return;
    const u = value.universes.filter((x) => universes.includes(x) && (catalogued == null || catalogued.has(x.toUpperCase())));
    const nz = value.neutralizations.filter((x) => neutralizations.includes(x));
    if (u.length !== value.universes.length || nz.length !== value.neutralizations.length) onChange({ universes: u, neutralizations: nz });
  }, [form, catalogued]); // eslint-disable-line react-hooks/exhaustive-deps
  const n = (1 + value.universes.filter((u) => !same(u, base.universe)).length) * (1 + value.neutralizations.filter((x) => !same(x, base.neutralization)).length);
  const chip = (on: boolean, disabled = false) =>
    cn('ah-focus-ring border px-1.5 py-0.5 font-data text-[11px] transition-colors', disabled ? 'cursor-not-allowed border-dashed border-border text-lo opacity-60' : on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi');
  if (!universes.length && !neutralizations.length) return null;
  return (
    <div className={cn('grid gap-1.5', className)}>
      <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">
        Also try in {n > 1 ? <span className="text-accent-ink">· × {n} settings</span> : <span className="normal-case tracking-normal">· {base.universe} · {base.neutralization} only</span>}
      </p>
      <div className="flex flex-wrap items-center gap-1">
        {universes.map((u) => {
          const missing = catalogued != null && !catalogued.has(u.toUpperCase());
          const on = value.universes.includes(u) && !missing;
          return (
            <button
              key={u}
              type="button"
              aria-pressed={on}
              disabled={missing}
              title={missing ? `${u}'s catalog is not fetched: fetch it on the Data screen to try expressions there` : `Also simulate in ${u}`}
              onClick={() => onChange({ ...value, universes: toggle(value.universes, u) })}
              className={chip(on, missing)}
            >
              {u}
            </button>
          );
        })}
        {universes.length && neutralizations.length ? <span className="mx-1 h-4 w-px bg-border" aria-hidden="true" /> : null}
        {neutralizations.map((x) => (
          <button key={x} type="button" aria-pressed={value.neutralizations.includes(x)} title={`Also simulate with ${x} neutralization`} onClick={() => onChange({ ...value, neutralizations: toggle(value.neutralizations, x) })} className={chip(value.neutralizations.includes(x))}>
            {x}
          </button>
        ))}
      </div>
    </div>
  );
}
