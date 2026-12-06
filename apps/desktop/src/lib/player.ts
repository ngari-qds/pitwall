import { useSyncExternalStore } from 'react';
import { api, type FreeTrack, type RadioStation } from '../ipc';

/**
 * Music that plays inside Pitwall: one audio element for the whole app, outside React, so it keeps
 * playing across screens and while the panel is closed, and alongside whatever else plays on the
 * computer (Spotify included). Tracks come from Audius, live radio from Radio Browser.
 */
export interface Playable {
  /** `track:<id>` or `station:<id>`. */
  key: string;
  kind: 'track' | 'station';
  id: string;
  title: string;
  subtitle: string;
  art: string | null;
  url: string;
  /** Seconds; null for live radio. */
  duration: number | null;
  page: string | null;
}

export interface PlayerState {
  queue: Playable[];
  index: number;
  playing: boolean;
  loading: boolean;
  /** Seconds into the current track. */
  position: number;
  /** 0..1 */
  volume: number;
  error: string | null;
  saved: Playable[];
}

const VOLUME_KEY = 'pw:music:volume';
const SAVED_KEY = 'pw:music:saved';

function readStored<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}

function store(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Storage blocked: it is only forgotten.
  }
}

let state: PlayerState = {
  queue: [],
  index: -1,
  playing: false,
  loading: false,
  position: 0,
  volume: Math.min(1, Math.max(0, Number(readStored(VOLUME_KEY, 0.6)) || 0.6)),
  error: null,
  saved: readStored<Playable[]>(SAVED_KEY, []).filter((p) => p && typeof p.url === 'string'),
};
const listeners = new Set<() => void>();

function set(patch: Partial<PlayerState>) {
  state = { ...state, ...patch };
  for (const l of listeners) l();
}

export function usePlayer(): PlayerState {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
}

/** The state now, outside React. */
export const playerState = (): PlayerState => state;

export const current = (s: PlayerState = state): Playable | null => s.queue[s.index] ?? null;

export const fromTrack = (t: FreeTrack): Playable => ({
  key: `track:${t.id}`,
  kind: 'track',
  id: t.id,
  title: t.title,
  subtitle: [t.artist, t.genre].filter(Boolean).join(' · '),
  art: t.art,
  url: t.streamUrl,
  duration: t.durationS || null,
  page: t.pageUrl,
});

export const fromStation = (s: RadioStation): Playable => ({
  key: `station:${s.id}`,
  kind: 'station',
  id: s.id,
  title: s.name,
  subtitle: [s.tags.slice(0, 2).join(', '), s.country].filter(Boolean).join(' · ') || 'Live radio',
  art: s.favicon,
  url: s.url,
  duration: null,
  page: s.homepage,
});

// ── The audio element (or, for the preview's pretend streams, a clock) ───────────────────────────

let audio: HTMLAudioElement | null = null;
let fake: ReturnType<typeof setInterval> | undefined;

function element(): HTMLAudioElement {
  if (audio) return audio;
  const a = new Audio();
  a.preload = 'none';
  a.volume = state.volume;
  a.addEventListener('playing', () => set({ playing: true, loading: false, error: null }));
  a.addEventListener('pause', () => set({ playing: false, loading: false }));
  a.addEventListener('waiting', () => set({ loading: true }));
  a.addEventListener('timeupdate', () => {
    // A few times a second is plenty for a progress bar.
    if (Math.abs(a.currentTime - state.position) >= 0.5) set({ position: a.currentTime });
  });
  a.addEventListener('ended', () => void next(true));
  a.addEventListener('error', () => {
    if (!a.src) return;
    const cur = current();
    set({
      playing: false,
      loading: false,
      error: cur?.kind === 'station' ? 'This station is not answering right now; try another.' : 'This track could not be played; skipping it may help.',
    });
  });
  audio = a;
  return a;
}

const pretend = (url: string) => url.startsWith('preview:');

function stopFake() {
  clearInterval(fake);
  fake = undefined;
}

function startFake() {
  stopFake();
  set({ playing: true, loading: false, error: null });
  fake = setInterval(() => {
    const cur = current();
    if (!cur) return stopFake();
    const position = state.position + 1;
    if (cur.duration && position >= cur.duration) void next(true);
    else set({ position });
  }, 1000);
}

function mediaSession(item: Playable | null) {
  try {
    if (!('mediaSession' in navigator)) return;
    navigator.mediaSession.metadata = item
      ? new MediaMetadata({ title: item.title, artist: item.subtitle, album: 'Pitwall', artwork: item.art ? [{ src: item.art, sizes: '480x480' }] : [] })
      : null;
    navigator.mediaSession.setActionHandler('play', () => void toggle(true));
    navigator.mediaSession.setActionHandler('pause', () => void toggle(false));
    navigator.mediaSession.setActionHandler('nexttrack', () => void next());
    navigator.mediaSession.setActionHandler('previoustrack', () => void previous());
  } catch {
    // Not every web view has media keys.
  }
}

async function start(index: number) {
  const item = state.queue[index];
  if (!item) return;
  set({ index, position: 0, loading: true, error: null });
  mediaSession(item);
  if (item.kind === 'station') void api.musicStationPlayed(item.id).catch(() => {});
  if (pretend(item.url)) {
    audio?.pause();
    startFake();
    return;
  }
  stopFake();
  const a = element();
  a.src = item.url;
  try {
    await a.play();
  } catch (e) {
    // A newer start replaced this one: not an error.
    if ((e as { name?: string })?.name === 'AbortError') return;
    set({ playing: false, loading: false, error: 'This could not start playing; try another.' });
  }
}

/** Plays `items[index]`, with the rest of `items` after it. */
export function playList(items: Playable[], index: number) {
  set({ queue: items, index });
  void start(index);
}

/** Play or pause; `to` forces one. Live radio resumes live, not where it paused. */
export async function toggle(to?: boolean) {
  const cur = current();
  if (!cur) return;
  const play = to ?? !state.playing;
  if (pretend(cur.url)) {
    if (play) startFake();
    else {
      stopFake();
      set({ playing: false });
    }
    return;
  }
  const a = element();
  if (!play) {
    a.pause();
    return;
  }
  if (cur.kind === 'station' || !a.src) return start(state.index);
  try {
    await a.play();
  } catch {
    set({ error: 'This could not start playing; try another.' });
  }
}

/** The next in the list; at the end, radio stops and tracks start over. */
export async function next(ended = false) {
  if (!state.queue.length) return;
  const n = state.index + 1;
  if (n < state.queue.length) return start(n);
  if (ended && current()?.kind === 'station') return;
  return start(0);
}

/** Back to the start of the track, or (near its start) the one before. */
export async function previous() {
  if (!state.queue.length) return;
  if (current()?.kind === 'track' && state.position > 3) return seek(0);
  return start(Math.max(0, state.index - 1));
}

export function seek(seconds: number) {
  const cur = current();
  if (!cur || cur.kind !== 'track') return;
  if (!pretend(cur.url)) element().currentTime = seconds;
  set({ position: seconds });
}

export function setVolume(v: number) {
  const volume = Math.min(1, Math.max(0, v));
  if (audio) audio.volume = volume;
  set({ volume });
  store(VOLUME_KEY, volume);
}

/** Stops and empties the list. */
export function stop() {
  stopFake();
  if (audio) {
    audio.pause();
    audio.removeAttribute('src');
    audio.load();
  }
  mediaSession(null);
  set({ queue: [], index: -1, playing: false, loading: false, position: 0, error: null });
}

export const isSaved = (key: string, s: PlayerState = state) => s.saved.some((p) => p.key === key);

/** Keeps (or forgets) a station or track in Saved, on this computer. */
export function toggleSaved(item: Playable) {
  const saved = isSaved(item.key) ? state.saved.filter((p) => p.key !== item.key) : [item, ...state.saved].slice(0, 100);
  set({ saved });
  store(SAVED_KEY, saved);
}

export const fmtSeconds = (s: number) => {
  const t = Math.max(0, Math.floor(s));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const sec = String(t % 60).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
};
