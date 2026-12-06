import { useEffect, useState } from 'react';
import { REMEMBER_EVENT } from './kept';

/**
 * State that survives leaving the screen and restarting the app (a draft, a chosen tab). Stored in
 * this browser profile only; when storage is blocked it still works and just forgets. A value
 * stored with `remember` (from a job that landed while the screen was closed, say) shows at once.
 */
export function useRemembered<T>(key: string, initial: T): [T, (v: T | ((prev: T) => T)) => void] {
  const storageKey = `pw.${key}`;
  const [value, setValue] = useState<T>(() => {
    try {
      const raw = window.localStorage.getItem(storageKey);
      return raw === null ? initial : (JSON.parse(raw) as T);
    } catch {
      return initial;
    }
  });
  // A value stored from elsewhere (a generation that landed, another screen) shows here at once.
  useEffect(() => {
    const on = (e: Event) => {
      const d = (e as CustomEvent<{ key: string; value: unknown }>).detail;
      if (d?.key === key) setValue(d.value as T);
    };
    window.addEventListener(REMEMBER_EVENT, on);
    return () => window.removeEventListener(REMEMBER_EVENT, on);
  }, [key]);
  useEffect(() => {
    const id = setTimeout(() => {
      try {
        window.localStorage.setItem(storageKey, JSON.stringify(value));
      } catch {
        // Private windows and blocked storage.
      }
    }, 200);
    return () => clearTimeout(id);
  }, [storageKey, value]);
  return [value, setValue];
}
