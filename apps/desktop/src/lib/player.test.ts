import { afterEach, describe, expect, it, vi } from 'vitest';

// Storage, as the app has it (the tests run without a browser).
const kept = new Map<string, string>();
vi.stubGlobal('localStorage', { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => kept.set(k, v), removeItem: (k: string) => kept.delete(k) });
vi.useFakeTimers();

const player = await import('./player');
const { current, fmtSeconds, fromStation, fromTrack, isSaved, next, playList, playerState, previous, seek, stop, toggle, toggleSaved } = player;

const track = (i: number, durationS: number) =>
  fromTrack({ id: `t${i}`, title: `Track ${i}`, artist: 'Artist', art: null, durationS, genre: 'Lo-Fi', mood: null, plays: 1, streamUrl: `preview:track:${i}`, pageUrl: null });
const station = fromStation({ id: 's1', name: 'Jazz FM', url: 'preview:station:1', homepage: null, favicon: null, tags: ['jazz', 'smooth', 'late'], country: 'France', codec: 'MP3', bitrate: 128, listeners: 9 });

describe('the in-app player', () => {
  afterEach(() => stop());

  it('reads tracks and stations as playable items', () => {
    const t = track(1, 125);
    expect(t).toMatchObject({ key: 'track:t1', kind: 'track', subtitle: 'Artist · Lo-Fi', duration: 125 });
    expect(station).toMatchObject({ key: 'station:s1', kind: 'station', subtitle: 'jazz, smooth · France', duration: null });
    expect([fmtSeconds(5), fmtSeconds(125), fmtSeconds(3725)]).toEqual(['0:05', '2:05', '1:02:05']);
  });

  it('plays a list on, wraps tracks around, and steps back', async () => {
    const list = [track(1, 2), track(2, 3)];
    playList(list, 0);
    expect(current()?.id).toBe('t1');
    await vi.advanceTimersByTimeAsync(2000);
    expect(current()?.id).toBe('t2');
    await vi.advanceTimersByTimeAsync(3000);
    expect(current()?.id).toBe('t1');
    await next();
    await vi.advanceTimersByTimeAsync(1000);
    await previous();
    // Near the start of a track, previous goes to the one before.
    expect(current()?.id).toBe('t1');
    await toggle(false);
    expect(playerState().playing).toBe(false);
    const at = current()?.id;
    await vi.advanceTimersByTimeAsync(5000);
    expect(current()?.id).toBe(at);
  });

  it('keeps live radio live: no seeking, and saved items persist', () => {
    playList([station], 0);
    expect(playerState().playing).toBe(true);
    seek(30);
    expect(playerState().position).toBe(0);
    toggleSaved(station);
    expect(isSaved('station:s1')).toBe(true);
    expect(JSON.parse(kept.get('pw:music:saved') ?? '[]')[0].key).toBe('station:s1');
    toggleSaved(station);
    expect(isSaved('station:s1')).toBe(false);
  });
});
