import { useEffect, useState } from 'react';
import { api, type FormQuery, type SettingsForm } from '../ipc';

/**
 * The account's settings form for a scope, from what BRAIN offers it (OPTIONS /simulations).
 * `undefined` while loading, `null` when access has not been synced yet.
 */
export function useSettingsForm(query: FormQuery): SettingsForm | null | undefined {
  const [form, setForm] = useState<SettingsForm | null | undefined>(undefined);
  const key = JSON.stringify(query);
  useEffect(() => {
    let live = true;
    api
      .settingsForm(JSON.parse(key) as FormQuery)
      .then((f) => live && setForm(f))
      .catch(() => live && setForm(null));
    return () => {
      live = false;
    };
  }, [key]);
  return form;
}

/** The choices BRAIN offers for one setting in this form, as text. */
export function choicesOf(form: SettingsForm | null | undefined, setting: string): string[] {
  return form?.fields.find((f) => f.name === setting)?.choices.map((c) => String(c.value)) ?? [];
}
