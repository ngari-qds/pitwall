import { useEffect, useState } from 'react';
import { api, type SessionState } from '../ipc';

/** The live session state, pushed by the core on every change. */
export function useSession(): SessionState {
  const [state, setState] = useState<SessionState>({ state: 'restoring' });
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    // A listener of its own each time: under StrictMode the effect runs twice, and a store that keeps
    // listeners in a set would otherwise drop the second subscription with the first.
    api.onSessionState((s) => setState(s)).then((u) => {
      if (cancelled) u();
      else unlisten = u;
    });
    api.sessionState().then((s) => !cancelled && setState(s));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
  return state;
}

/** Re-renders every `ms`, for countdowns. */
export function useNow(ms = 30_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(id);
  }, [ms]);
  return now;
}
