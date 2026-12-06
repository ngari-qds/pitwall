import { useEffect, useState } from 'react';
import { api, errorMessage, type FxReport, type FxScope, type SimSettings } from '../../ipc';

/**
 * Checks an expression as you type (debounced), in its own scope: a regular alpha, or a SuperAlpha's
 * selection or combo. The settings' neutralization and NaN handling enable setting-aware lints.
 */
export function useFxCheck(source: string, scope: FxScope, settings: SimSettings | null) {
  const [report, setReport] = useState<FxReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const neutralization = settings?.neutralization ?? null;
  const nanOn = settings?.nanHandling === 'ON';
  useEffect(() => {
    if (!source.trim()) {
      setReport(null);
      setError(null);
      return;
    }
    const id = setTimeout(() => {
      api
        .fxCheck({ source, scope, neutralization, nanHandling: nanOn })
        .then((r) => {
          setReport(r);
          setError(null);
        })
        .catch((e) => setError(errorMessage(e)));
    }, 150);
    return () => clearTimeout(id);
  }, [source, scope, neutralization, nanOn]);
  return { report, error };
}

/** Inserts text at the cursor of a textarea (or at the end) and puts the cursor after it. */
export function insertAt(el: HTMLTextAreaElement | null, value: string, text: string, set: (v: string) => void) {
  const start = el?.selectionStart ?? value.length;
  const end = el?.selectionEnd ?? value.length;
  set(value.slice(0, start) + text + value.slice(end));
  requestAnimationFrame(() => {
    if (!el) return;
    el.focus();
    el.setSelectionRange(start + text.length, start + text.length);
  });
}
