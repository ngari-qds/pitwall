import { useEffect, useRef, useState } from 'react';

/**
 * Generation that outlives the screen that asked for it. A job keeps running when you move to
 * another screen; what it makes is written where the screen keeps it (`remember`, the store
 * `useRemembered` reads), so it is there, inserted and chosen, whether the screen was open when it
 * landed or is opened later. One job of a name runs at a time: asking again while it runs waits
 * for the same one.
 */

export const REMEMBER_EVENT = 'pw:remember';
export const JOB_EVENT = 'pw:job';

/** Stores a value as `useRemembered(key)` keeps it and tells every open screen showing it. */
export function remember<T>(key: string, value: T): void {
  try {
    window.localStorage.setItem(`pw.${key}`, JSON.stringify(value));
  } catch {
    // Private windows and blocked storage: open screens still hear of it below.
  }
  window.dispatchEvent(new CustomEvent(REMEMBER_EVENT, { detail: { key, value } }));
}

/** A value `remember` (or `useRemembered`) stored, or null. */
export function recall<T>(key: string): T | null {
  try {
    const raw = window.localStorage.getItem(`pw.${key}`);
    return raw === null ? null : (JSON.parse(raw) as T);
  } catch {
    return null;
  }
}

const running = new Map<string, Promise<unknown>>();
const tell = (name: string) => window.dispatchEvent(new CustomEvent(JOB_EVENT, { detail: name }));

/**
 * Runs `start` as the job `name`; `land` stores what it made (with `remember`) whether or not the
 * screen is open, and the screen's `useLanded(name, …)` then shows it. Errors reach the caller.
 */
export function runJob<T>(name: string, start: () => Promise<T>, land: (out: T) => void): Promise<T> {
  const already = running.get(name);
  if (already) return already as Promise<T>;
  const p = start()
    .then((out) => {
      land(out);
      remember(`landed.${name}`, true);
      return out;
    })
    .finally(() => {
      running.delete(name);
      tell(name);
    });
  running.set(name, p);
  tell(name);
  return p;
}

/** Whether the job is running now (also after leaving the screen and coming back). */
export function useJob(name: string): boolean {
  const [busy, setBusy] = useState(() => running.has(name));
  useEffect(() => {
    const on = (e: Event) => {
      if ((e as CustomEvent<string>).detail === name) setBusy(running.has(name));
    };
    window.addEventListener(JOB_EVENT, on);
    setBusy(running.has(name));
    return () => window.removeEventListener(JOB_EVENT, on);
  }, [name]);
  return busy;
}

/**
 * Calls `onLanded` once for each result of the job that the screen has not taken yet: when it
 * lands while the screen is open, or when the screen opens after it landed. The screen then
 * chooses, selects and moves to what came (the results themselves are already stored).
 */
export function useLanded(name: string, onLanded: () => void): void {
  const handler = useRef(onLanded);
  handler.current = onLanded;
  useEffect(() => {
    const take = () => {
      if (recall<boolean>(`landed.${name}`)) {
        remember(`landed.${name}`, false);
        handler.current();
      }
    };
    const on = (e: Event) => {
      if ((e as CustomEvent<{ key: string }>).detail?.key === `landed.${name}`) take();
    };
    window.addEventListener(REMEMBER_EVENT, on);
    take();
    return () => window.removeEventListener(REMEMBER_EVENT, on);
  }, [name]);
}
