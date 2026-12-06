import { useEffect, useState } from 'react';
import { Field, NativeSelect } from '@pitwall/ui';
import { api, type ThemePreset, type ThemeSpec } from '../ipc';

let cached: ThemePreset[] | null = null;

/** The theme presets, fetched once. */
export function useThemes(): ThemePreset[] {
  const [themes, setThemes] = useState<ThemePreset[]>(cached ?? []);
  useEffect(() => {
    if (cached) return;
    let live = true;
    api
      .campaignThemes()
      .then((t) => {
        cached = t;
        if (live) setThemes(t);
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, []);
  return themes;
}

/**
 * A theme every candidate keeps within (Power Pool, one dataset, lean), or none. `value` is the
 * preset id; the chosen preset's own limits come back with it.
 */
export function ThemeSelect({ value, onChange, className }: { value: string | null | undefined; onChange: (id: string | null, theme: ThemeSpec | null) => void; className?: string }) {
  const themes = useThemes();
  const picked = themes.find((t) => t.id === value);
  return (
    <Field label="Theme" hint={picked?.description ?? 'No theme: only the structure mix and data bound the candidates'} className={className}>
      <NativeSelect
        value={value ?? ''}
        onChange={(e) => {
          const t = themes.find((x) => x.id === e.target.value);
          onChange(t ? t.id : null, t ? t.theme : null);
        }}
        aria-label="Theme"
      >
        <option value="">None</option>
        {themes.map((t) => (
          <option key={t.id} value={t.id}>
            {t.label}
          </option>
        ))}
      </NativeSelect>
    </Field>
  );
}
