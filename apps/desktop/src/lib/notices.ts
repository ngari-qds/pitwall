import { useEffect } from 'react';
import toast, { useToasterStore } from 'react-hot-toast';
import type { Notice } from '../ipc';

/** At most this many toasts show at once; older ones make room. */
export const MAX_TOASTS = 3;
/** The same notice again within this time updates its toast instead of adding one. */
const REPEAT_MS = 10 * 60_000;

const seen = new Map<string, { count: number; at: number }>();
let away: Notice[] = [];
const KIND_LABEL: Record<string, string> = { batch: 'potential alphas', failed: 'simulations failed', ai: 'AI crew could not answer', synced: 'syncs finished' };

/** Kinds whose titles carry changing numbers: one toast per kind, updated as more arrive. */
const BY_KIND = new Set(['batch', 'failed', 'ai', 'synced']);
/** Kinds that replace each other in one toast (a pause, then its end). */
const SHARED: Record<string, string> = { paused: 'brain-rate', resumed: 'brain-rate' };
const keyOf = (n: Notice) => (SHARED[n.kind] ? `notice:${SHARED[n.kind]}` : BY_KIND.has(n.kind) ? `notice:${n.kind}` : `notice:${n.kind}:${n.title}`);
const textOf = (n: Notice) => `${n.title}${n.body ? ` · ${n.body}` : ''}`;
const hidden = () => typeof document !== 'undefined' && document.visibilityState === 'hidden';

/**
 * A notice from background work, shown without stacking: the same notice again updates its one
 * toast (with how many times it came), and notices that arrive while the window is in the
 * background are summed up in one toast when you come back instead of all appearing at once.
 */
export function showNotice(n: Notice) {
  // Alpha results (potential alphas) surface ONLY as OS notifications now — never an in-app toast or
  // card. The backend already raises the OS notification when OS notifications are on, so there is
  // nothing to show in-window.
  if (n.kind === 'batch') return;
  if (hidden()) {
    away.push(n);
    return;
  }
  const key = keyOf(n);
  const now = Date.now();
  const prev = seen.get(key);
  // A pause and its end replace each other; they are not counted as repeats.
  const count = !SHARED[n.kind] && prev && now - prev.at < REPEAT_MS ? prev.count + 1 : 1;
  seen.set(key, { count, at: now });
  toast(count > 1 ? `${textOf(n)} (×${count})` : textOf(n), { id: key, duration: n.kind === 'ai' || n.kind === 'digest' ? 12000 : 6000 });
}

/** What came while the window was in the background, as one toast. */
export function summariseAway() {
  if (!away.length) return;
  const byTitle = new Map<string, number>();
  for (const n of away) {
    const t = BY_KIND.has(n.kind) ? KIND_LABEL[n.kind] ?? n.title : n.title;
    byTitle.set(t, (byTitle.get(t) ?? 0) + 1);
  }
  const parts = [...byTitle.entries()].slice(0, 4).map(([t, c]) => (c > 1 ? `${t} (×${c})` : t));
  const more = byTitle.size > 4 ? ` and ${byTitle.size - 4} more` : '';
  const total = away.length;
  away = [];
  toast(`While Pitwall was in the background (${total} notice${total === 1 ? '' : 's'}): ${parts.join(' · ')}${more}`, { id: 'notice:away', duration: 12_000 });
}

/** Keeps the toasts on screen to [`MAX_TOASTS`], newest first, and sums up background notices. */
export function useToastLimit() {
  const { toasts } = useToasterStore();
  useEffect(() => {
    toasts
      .filter((t) => t.visible)
      .slice(MAX_TOASTS)
      .forEach((t) => toast.dismiss(t.id));
  }, [toasts]);
  useEffect(() => {
    const onVisible = () => {
      if (!hidden()) summariseAway();
    };
    document.addEventListener('visibilitychange', onVisible);
    window.addEventListener('focus', onVisible);
    return () => {
      document.removeEventListener('visibilitychange', onVisible);
      window.removeEventListener('focus', onVisible);
    };
  }, []);
}

/** Mounted once next to the Toaster. */
export function ToastLimit() {
  useToastLimit();
  return null;
}
