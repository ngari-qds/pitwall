import { useSyncExternalStore } from 'react';

/**
 * The page background behind every screen (and the sign-in card): soft shapes drawn from the
 * theme's own colours, so each one suits every theme, light or dark.
 */
export type BackdropChoice = 'glow' | 'aurora' | 'grid' | 'waves' | 'plain';

export const BACKDROPS: { id: BackdropChoice; label: string; hint: string }[] = [
  { id: 'glow', label: 'Glow', hint: 'Soft colour drifting over a dot grid (the default)' },
  { id: 'aurora', label: 'Aurora', hint: 'Wide bands of colour, slowly turning' },
  { id: 'grid', label: 'Blueprint', hint: 'A drafting grid with a lit corner' },
  { id: 'waves', label: 'Waves', hint: 'Lines flowing along the bottom, like PnL curves' },
  { id: 'plain', label: 'Plain', hint: 'The theme’s page colour only' },
];

const KEY = 'pitwall.backdrop';
const STILL_KEY = 'pitwall.backdrop.still';
const KNOWN = new Set<string>(BACKDROPS.map((b) => b.id));

export interface BackdropState {
  choice: BackdropChoice;
  /** Keep it still even when the OS allows motion. */
  still: boolean;
}

function read(): BackdropState {
  try {
    const v = localStorage.getItem(KEY);
    return { choice: v && KNOWN.has(v) ? (v as BackdropChoice) : 'glow', still: localStorage.getItem(STILL_KEY) === 'on' };
  } catch {
    return { choice: 'glow', still: false };
  }
}

let state = read();
const listeners = new Set<() => void>();

function set(next: BackdropState) {
  state = next;
  try {
    localStorage.setItem(KEY, next.choice);
    localStorage.setItem(STILL_KEY, next.still ? 'on' : 'off');
  } catch {
    // Not persisted; it still applies for this run.
  }
  for (const l of listeners) l();
}

export const loadBackdrop = (): BackdropState => state;
export const applyBackdrop = (choice: BackdropChoice) => set({ ...state, choice });
export const setBackdropStill = (still: boolean) => set({ ...state, still });

export function useBackdrop(): BackdropState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
}
