import { useSyncExternalStore } from 'react';
import { api, errorMessage, type MusicControl, type MusicPlayer, type MusicStatus } from '../ipc';

/** What every music chip shows: one state, one poller, however many screens show a chip. */
export interface MusicState {
  status: MusicStatus | null;
  player: MusicPlayer | null;
  /** When `player` was read (its progress runs on from there while it plays). */
  at: number;
  error: { kind: string; message: string } | null;
  busy: string | null;
}

let state: MusicState = { status: null, player: null, at: 0, error: null, busy: null };
const listeners = new Set<() => void>();
let subscribers = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

function set(patch: Partial<MusicState>) {
  state = { ...state, ...patch };
  for (const l of listeners) l();
}

const errorOf = (e: unknown) => ({ kind: (e as { kind?: string })?.kind ?? 'music.error', message: errorMessage(e) });

/** Reads what plays now (when connected). */
export async function refreshPlayer() {
  if (!state.status?.connected) return;
  try {
    const player = await api.musicPlayer();
    set({ player, at: Date.now(), error: null });
  } catch (e) {
    const err = errorOf(e);
    set({ error: err });
    if (err.kind === 'music.notConnected') await loadStatus();
  }
}

/** Reads whether a Client ID is set and an account connected, then what plays. */
export async function loadStatus() {
  try {
    const status = await api.musicStatus();
    set({ status, ...(status.connected ? {} : { player: null }) });
    if (status.connected) await refreshPlayer();
  } catch (e) {
    set({ error: errorOf(e) });
  }
}

/** Every five seconds while the window shows, every thirty while it is hidden. */
function schedule() {
  clearTimeout(timer);
  if (!subscribers) return;
  const visible = typeof document === 'undefined' || document.visibilityState === 'visible';
  timer = setTimeout(async () => {
    await refreshPlayer();
    schedule();
  }, visible ? 5000 : 30000);
}

function subscribe(l: () => void) {
  listeners.add(l);
  subscribers += 1;
  if (subscribers === 1) void loadStatus().finally(schedule);
  return () => {
    listeners.delete(l);
    subscribers -= 1;
    if (!subscribers) clearTimeout(timer);
  };
}

export function useMusic(): MusicState {
  return useSyncExternalStore(subscribe, () => state);
}

/** Drives playback; what plays just after shows at once. */
export async function musicControl(control: MusicControl) {
  set({ busy: control.action });
  try {
    const player = await api.musicControl(control);
    set({ player, at: Date.now(), error: null });
  } catch (e) {
    set({ error: errorOf(e) });
  } finally {
    set({ busy: null });
  }
}

/** Sets or clears the Client ID; returns an error message, if any. */
export async function setClientId(id: string | null): Promise<string | null> {
  try {
    set({ status: await api.musicSetClientId(id), error: null });
    return null;
  } catch (e) {
    return errorMessage(e);
  }
}

/** Signs in to Spotify in the browser. */
export async function connectMusic() {
  set({ busy: 'connect', error: null });
  try {
    set({ status: await api.musicConnect() });
    await refreshPlayer();
  } catch (e) {
    set({ error: errorOf(e) });
  } finally {
    set({ busy: null });
  }
}

export async function disconnectMusic() {
  set({ status: await api.musicDisconnect(), player: null, error: null });
}

/** Where the track is now: read progress plus the time since, while it plays. */
export function progressNow(s: MusicState, now = Date.now()): number {
  const p = s.player;
  if (!p?.track) return 0;
  return Math.min(p.track.durationMs, p.progressMs + (p.playing ? now - s.at : 0));
}

export const fmtMs = (ms: number) => {
  const s = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
};

/** Whether something plays now (as last read). */
export const musicPlaying = () => !!state.player?.playing;
