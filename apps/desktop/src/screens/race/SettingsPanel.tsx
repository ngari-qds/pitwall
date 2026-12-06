import { useEffect } from 'react';
import { Checkbox, Field, Input, NativeSelect } from '@pitwall/ui';
import type { AlphaKind, SettingSpec, SettingsForm, SimSettings } from '../../ipc';
import { useSettingsForm } from '../../lib/useSettingsForm';

const SCOPE = new Set(['instrumentType', 'region', 'delay', 'universe']);
/** Set by Pitwall, not chosen: the Workbench writes Fast Expressions, so they go out as FASTEXPR. */
const FIXED = new Set(['language']);
/** Settings only a SuperAlpha takes; a regular alpha's settings drop them. */
const SUPER_ONLY = ['selectionHandling', 'selectionLimit', 'componentActivation'];

/** One line that says what the settings are, for a closed settings panel. */
export function settingsSummary(s: SimSettings | null): string {
  if (!s) return 'not chosen yet';
  const parts = [`${s.region} · D${s.delay} · ${s.universe}`, s.neutralization, `decay ${String(s.decay)}`, `truncation ${String(s.truncation)}`];
  if (s.selectionLimit != null) parts.push(`selection limit ${String(s.selectionLimit)}`);
  if (s.selectionHandling) parts.push(`selection ${String(s.selectionHandling).toLowerCase()}`);
  return parts.join(' · ');
}

/** A sensible starting value for a setting BRAIN describes, never one it does not offer. */
function initial(f: SettingSpec): unknown {
  const values = f.choices.map((c) => c.value);
  const def = f.extra.default ?? f.extra.defaultValue;
  if (values.length) {
    if (def !== undefined && values.some((v) => String(v) === String(def))) return def;
    const text = values.map(String);
    if (f.name === 'neutralization') {
      const real = text.filter((v) => v !== 'NONE');
      return real.length ? real[Math.floor((real.length - 1) / 2)] : values[0];
    }
    if (f.name === 'pasteurization' && text.includes('ON')) return 'ON';
    if (f.name === 'nanHandling' && text.includes('OFF')) return 'OFF';
    return values[0];
  }
  if (def !== undefined) return def;
  if (f.kind === 'boolean') return false;
  if (f.kind === 'integer' || f.kind === 'float' || f.kind === 'number') {
    if (f.name === 'truncation') return 0.08;
    return typeof f.extra.minValue === 'number' ? Math.max(0, f.extra.minValue) : 0;
  }
  return undefined;
}

/** Fits settings to the account's form: the resolved scope, offered choices, values in range. */
export function snap(form: SettingsForm, prev: SimSettings | null): SimSettings {
  const s: Record<string, unknown> = { ...(prev ?? {}), instrumentType: form.instrumentType, region: form.region, delay: form.delay, universe: form.universe };
  if (form.alphaType !== 'SUPER') for (const k of SUPER_ONLY) delete s[k];
  for (const f of form.fields) {
    if (SCOPE.has(f.name) || FIXED.has(f.name)) continue;
    const cur = s[f.name];
    if (f.choices.length) {
      if (!f.choices.some((c) => String(c.value) === String(cur))) s[f.name] = initial(f);
    } else if (cur === undefined || cur === null || cur === '') {
      const v = initial(f);
      if (v !== undefined) s[f.name] = v;
    }
  }
  // Fields every simulation carries even if a form leaves them out.
  s.decay ??= 0;
  s.truncation ??= 0.08;
  // BRAIN refuses a Fast Expression sent as PYTHON (NaN handling OFF and unit handling VERIFY
  // are not allowed there), so the language is never taken from the first choice offered.
  s.language = 'FASTEXPR';
  s.visualization ??= false;
  s.pasteurization ??= 'ON';
  s.unitHandling ??= 'VERIFY';
  s.nanHandling ??= 'OFF';
  s.neutralization ??= 'NONE';
  return s as SimSettings;
}

const sameScope = (form: SettingsForm, s: SimSettings | null) => !!s && form.instrumentType === s.instrumentType && form.region === s.region && form.delay === s.delay && form.universe === s.universe;

/**
 * Simulation settings, generated from what BRAIN describes for this account and scope: the scope
 * selects list only what the account may use, and every other setting shows BRAIN's choices and
 * bounds. Changing the region re-reads the form.
 */
export function SettingsPanel({ value, onChange, alphaType = 'REGULAR' }: { value: SimSettings | null; onChange: (s: SimSettings) => void; alphaType?: AlphaKind }) {
  const form = useSettingsForm({ alphaType, instrumentType: value?.instrumentType ?? null, region: value?.region ?? null, delay: value?.delay ?? null, universe: value?.universe ?? null });

  useEffect(() => {
    if (!form) return;
    const next = snap(form, value);
    if (!sameScope(form, value) || JSON.stringify(next) !== JSON.stringify(value)) onChange(next);
  }, [form]); // eslint-disable-line react-hooks/exhaustive-deps

  if (form === undefined) return <p className="text-xs text-lo">Reading this account's settings…</p>;
  if (form === null || !value) {
    return <p className="text-xs text-lo">Sync what this account may use (Data screen) to simulate: regions, universes, neutralizations and every other setting come from your account.</p>;
  }
  if (!form.alphaTypes.includes(alphaType)) {
    return <p className="text-xs text-gold-ink">BRAIN does not offer {alphaType === 'SUPER' ? 'SuperAlphas' : 'regular alphas'} to this account (or access has not been synced since it was). Sync access on the Data screen.</p>;
  }
  const set = (patch: Partial<SimSettings>) => onChange({ ...value, ...patch });
  const scope = (patch: Partial<SimSettings>) => onChange({ ...value, ...patch });
  const others = form.fields.filter((f) => !SCOPE.has(f.name) && !FIXED.has(f.name) && !SUPER_ONLY.includes(f.name));
  const selection = form.fields.filter((f) => SUPER_ONLY.includes(f.name));

  return (
    <div className="grid gap-4">
      <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
        {form.instrumentTypes.length > 1 ? (
          <Field label="Instrument type">
            <NativeSelect value={value.instrumentType} onChange={(e) => scope({ instrumentType: e.target.value })}>
              {form.instrumentTypes.map((t) => <option key={t}>{t}</option>)}
            </NativeSelect>
          </Field>
        ) : null}
        <Field label="Region">
          <NativeSelect value={value.region} onChange={(e) => scope({ region: e.target.value })}>
            {form.regions.map((r) => <option key={r}>{r}</option>)}
          </NativeSelect>
        </Field>
        <Field label="Delay">
          <NativeSelect value={value.delay} onChange={(e) => scope({ delay: Number(e.target.value) })}>
            {form.delays.map((d) => <option key={d} value={d}>{d}</option>)}
          </NativeSelect>
        </Field>
        <Field label="Universe">
          <NativeSelect value={value.universe} onChange={(e) => scope({ universe: e.target.value })}>
            {form.universes.map((u) => <option key={u}>{u}</option>)}
          </NativeSelect>
        </Field>
      </div>
      {value.region === 'ALL' && alphaType !== 'SUPER' ? (
        <p className="text-[11px] text-md">Region ALL simulates as a region-agnostic alpha (BRAIN type REGION_AGNOSTIC).</p>
      ) : null}
      <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
        {others.map((f) => (
          <SettingInput key={f.name} spec={f} value={value[f.name]} onChange={(v) => set({ [f.name]: v } as Partial<SimSettings>)} />
        ))}
      </div>
      {selection.length ? (
        <fieldset className="grid gap-3 border border-border p-3">
          <legend className="px-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">SuperAlpha selection</legend>
          <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
            {selection.map((f) => (
              <SettingInput key={f.name} spec={f} value={value[f.name]} onChange={(v) => set({ [f.name]: v } as Partial<SimSettings>)} />
            ))}
          </div>
        </fieldset>
      ) : null}
    </div>
  );
}

function SettingInput({ spec, value, onChange }: { spec: SettingSpec; value: unknown; onChange: (v: unknown) => void }) {
  const min = typeof spec.extra.minValue === 'number' ? spec.extra.minValue : undefined;
  const max = typeof spec.extra.maxValue === 'number' ? spec.extra.maxValue : undefined;
  if (spec.choices.length) {
    return (
      <Field label={spec.label}>
        <NativeSelect value={String(value ?? '')} onChange={(e) => onChange(spec.choices.find((c) => String(c.value) === e.target.value)?.value ?? e.target.value)}>
          {spec.choices.map((c) => <option key={String(c.value)} value={String(c.value)}>{c.label || String(c.value)}</option>)}
        </NativeSelect>
      </Field>
    );
  }
  if (spec.kind === 'boolean') {
    return (
      <div className="flex items-end pb-2">
        <Checkbox label={spec.label} checked={Boolean(value)} onChange={(e) => onChange(e.target.checked)} />
      </div>
    );
  }
  if (spec.kind === 'integer' || spec.kind === 'float' || spec.kind === 'number') {
    const hint = min !== undefined || max !== undefined ? `${min ?? '…'} to ${max ?? '…'}` : undefined;
    return (
      <Field label={spec.label} hint={hint}>
        <Input
          type="number"
          min={min}
          max={max}
          step={spec.kind === 'integer' ? 1 : 0.01}
          value={typeof value === 'number' ? value : ''}
          onChange={(e) => {
            const n = Number(e.target.value);
            if (e.target.value !== '' && Number.isFinite(n)) onChange(spec.kind === 'integer' ? Math.round(n) : n);
          }}
        />
      </Field>
    );
  }
  return (
    <Field label={spec.label}>
      <Input value={typeof value === 'string' ? value : ''} onChange={(e) => onChange(e.target.value || null)} />
    </Field>
  );
}
