import { useCallback, useEffect, useState } from 'react';
import type { AlphaKind, SimSettings } from '../ipc';

// The simulation context: the scope (region, delay, universe) and settings you research in. One
// per alpha type, shared by every place that simulates (the Regular alpha bench, Invent, the
// Template Studio; the SuperAlpha bench has its own), kept across screens and restarts, so
// choosing USA in one place is USA everywhere until you change it.

const key = (kind: AlphaKind) => `pw.context.${kind}`;

function read(kind: AlphaKind): SimSettings | null {
  try {
    const raw = window.localStorage.getItem(key(kind));
    return raw ? (JSON.parse(raw) as SimSettings) : null;
  } catch {
    return null;
  }
}

const current: Record<AlphaKind, SimSettings | null> = { REGULAR: null, SUPER: null };
const loaded: Record<AlphaKind, boolean> = { REGULAR: false, SUPER: false };
const listeners: Record<AlphaKind, Set<(s: SimSettings | null) => void>> = { REGULAR: new Set(), SUPER: new Set() };

function get(kind: AlphaKind): SimSettings | null {
  if (!loaded[kind]) {
    current[kind] = read(kind);
    loaded[kind] = true;
  }
  return current[kind];
}

/** Sets the context for an alpha type everywhere (and remembers it). */
export function setSimContext(kind: AlphaKind, s: SimSettings) {
  if (JSON.stringify(get(kind)) === JSON.stringify(s)) return;
  current[kind] = s;
  try {
    window.localStorage.setItem(key(kind), JSON.stringify(s));
  } catch {
    // Storage blocked: the context still holds for this run.
  }
  listeners[kind].forEach((f) => f(s));
}

/** Merges settings into the context (a mirrored alpha's scope and settings, a Setup Sheet). */
export function mergeSimContext(kind: AlphaKind, patch: Partial<SimSettings>) {
  setSimContext(kind, { ...(get(kind) ?? {}), ...patch } as SimSettings);
}

/** The shared simulation context for an alpha type, and a setter that changes it everywhere. */
export function useSimContext(kind: AlphaKind = 'REGULAR'): [SimSettings | null, (s: SimSettings) => void] {
  const [value, setValue] = useState<SimSettings | null>(() => get(kind));
  useEffect(() => {
    const set = listeners[kind];
    set.add(setValue);
    setValue(get(kind));
    return () => {
      set.delete(setValue);
    };
  }, [kind]);
  const change = useCallback((s: SimSettings) => setSimContext(kind, s), [kind]);
  return [value, change];
}
