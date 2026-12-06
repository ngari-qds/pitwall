import { useEffect, useRef, useState } from 'react';
import { Button, Input, NativeSelect, cn } from '@pitwall/ui';
import { Copy, Heart, ListMusic, Loader2, LogOut, Music, Pause, Play, Radio, Repeat, Repeat1, Search, Shuffle, SkipBack, SkipForward, Square, Volume2 } from 'lucide-react';
import { api, errorMessage, type MusicDevice, type MusicPlaylist, type MusicSearchResults } from '../ipc';
import { connectMusic, disconnectMusic, fmtMs, loadStatus, musicControl, progressNow, refreshPlayer, setClientId, useMusic } from '../lib/music';
import { current, fmtSeconds, fromStation, fromTrack, isSaved, next as nextLocal, playList, previous as previousLocal, seek as seekLocal, setVolume, stop as stopLocal, toggle as toggleLocal, toggleSaved, usePlayer, type Playable } from '../lib/player';
import { useRemembered } from '../lib/useRemembered';
import { copyText } from './AlphaActions';

const HINT: Record<string, string> = {
  'music.premium': 'Controlling playback needs Spotify Premium; what is playing still shows here.',
  'music.noDevice': 'No Spotify device is active: start Spotify on this computer or your phone, or pick a device below.',
  'music.port': 'Port 43827 is in use, so Spotify cannot come back to Pitwall: close what uses it and connect again.',
  'music.timeout': 'The sign-in did not finish within three minutes: connect again.',
};

/** Spotify's cover, or a note when there is none. */
function Art({ src, size, radio = false }: { src: string | null | undefined; size: number; radio?: boolean }) {
  const [broken, setBroken] = useState(false);
  const Icon = radio ? Radio : Music;
  return src && !broken ? (
    <img src={src} alt="" width={size} height={size} className="shrink-0 bg-s3 object-cover" style={{ width: size, height: size }} onError={() => setBroken(true)} />
  ) : (
    <span className="grid shrink-0 place-items-center bg-s3 text-lo" style={{ width: size, height: size }} aria-hidden="true">
      <Icon className="h-3.5 w-3.5" />
    </span>
  );
}

/** First-time setup: your Spotify app's Client ID, then the sign-in in the browser. */
function Setup() {
  const s = useMusic();
  const [id, setId] = useState(s.status?.clientId ?? '');
  const [err, setErr] = useState<string | null>(null);
  const redirect = s.status?.redirectUri ?? 'http://127.0.0.1:43827/callback';
  const saved = !!s.status?.clientId && s.status.clientId === id.trim();
  return (
    <div className="grid gap-3 text-xs">
      <p className="text-md">Spotify plays in its own app (this computer, your phone, a speaker); Pitwall shows it and drives it. Once, on Spotify’s side:</p>
      <ol className="grid list-decimal gap-1.5 pl-4 text-md">
        <li>
          Create an app at <span className="font-data text-hi">developer.spotify.com/dashboard</span> (any name), with <span className="text-hi">Web API</span> ticked.
        </li>
        <li>
          Add this Redirect URI:
          <span className="mt-1 flex items-center gap-1">
            <code className="min-w-0 flex-1 truncate border border-border bg-s2 px-1.5 py-0.5 font-data text-[11px] text-hi">{redirect}</code>
            <Button size="sm" variant="ghost" className="h-6 px-1.5" onClick={() => copyText(redirect, 'the redirect URI')} aria-label="Copy the redirect URI">
              <Copy className="h-3 w-3" aria-hidden="true" />
            </Button>
          </span>
        </li>
        <li>In the app’s User Management, add the email of your Spotify account.</li>
        <li>Paste its Client ID here. No client secret is needed.</li>
      </ol>
      <div className="flex gap-1.5">
        <Input className="h-8 flex-1 font-data text-[11px]" placeholder="Client ID (32 characters)" value={id} onChange={(e) => setId(e.target.value)} aria-label="Spotify Client ID" spellCheck={false} />
        <Button
          size="sm"
          variant="outline"
          disabled={!id.trim() || saved}
          onClick={async () => {
            setErr(await setClientId(id.trim()));
          }}
        >
          Save
        </Button>
      </div>
      {err ? <p className="text-danger-ink">{err}</p> : null}
      <Button size="sm" variant="accent" disabled={!s.status?.clientId} loading={s.busy === 'connect'} onClick={() => void connectMusic()}>
        <Music className="h-3.5 w-3.5" aria-hidden="true" /> {s.busy === 'connect' ? 'Finish in the browser…' : 'Connect Spotify'}
      </Button>
      {s.error && s.error.kind !== 'music.notConnected' ? <p className="text-danger-ink">{HINT[s.error.kind] ?? s.error.message}</p> : null}
      <p className="text-[11px] text-lo">The sign-in stays in your OS keychain. Controls need Spotify Premium; a free account shows what plays.</p>
    </div>
  );
}

/** Now playing, the controls, devices and your playlists. */
function Panel() {
  const s = useMusic();
  const [devices, setDevices] = useState<MusicDevice[] | null>(null);
  const [lists, setLists] = useState<MusicPlaylist[] | null>(null);
  const [, tick] = useState(0);
  const p = s.player;
  const t = p?.track ?? null;
  useEffect(() => {
    api.musicDevices().then(setDevices).catch(() => setDevices([]));
    api.musicPlaylists().then(setLists).catch(() => setLists([]));
  }, []);
  useEffect(() => {
    if (!p?.playing) return;
    const id = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(id);
  }, [p?.playing]);
  const now = progressNow(s);
  const active = p?.device?.id ?? devices?.find((d) => d.active)?.id ?? '';
  const RepeatIcon = p?.repeat === 'track' ? Repeat1 : Repeat;
  return (
    <div className="grid gap-3 text-xs">
      <div className="flex min-w-0 gap-3">
        <Art src={t?.art} size={56} />
        <span className="grid min-w-0 content-center gap-0.5">
          <span className="truncate text-sm font-semibold text-hi" title={t?.name}>{t?.name ?? 'Nothing playing'}</span>
          <span className="truncate text-md">{t ? t.artists.join(', ') : 'Pick a device or a playlist below'}</span>
          <span className="truncate text-[11px] text-lo">{[t?.album, p?.device?.name].filter(Boolean).join(' · ')}</span>
        </span>
      </div>
      {t ? (
        <div className="grid gap-1">
          <button
            type="button"
            className="ah-focus-ring relative h-1.5 w-full bg-s3"
            aria-label={`Position ${fmtMs(now)} of ${fmtMs(t.durationMs)}: click to seek`}
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              void musicControl({ action: 'seek', ms: Math.round(((e.clientX - r.left) / r.width) * t.durationMs) });
            }}
          >
            <span className="absolute inset-y-0 left-0 bg-accent-solid" style={{ width: `${t.durationMs ? (100 * now) / t.durationMs : 0}%` }} />
          </button>
          <span className="flex justify-between font-data text-[10px] text-lo"><span>{fmtMs(now)}</span><span>{fmtMs(t.durationMs)}</span></span>
        </div>
      ) : null}
      <div className="flex items-center justify-center gap-1">
        <Button size="sm" variant="ghost" className={cn('h-8 px-2', p?.shuffle && 'text-accent-ink')} aria-pressed={!!p?.shuffle} aria-label="Shuffle" onClick={() => void musicControl({ action: 'shuffle', on: !p?.shuffle })}>
          <Shuffle className="h-4 w-4" aria-hidden="true" />
        </Button>
        <Button size="sm" variant="ghost" className="h-8 px-2" aria-label="Previous" onClick={() => void musicControl({ action: 'previous' })}>
          <SkipBack className="h-4 w-4" aria-hidden="true" />
        </Button>
        <Button size="sm" variant="accent" className="h-9 w-9 rounded-full p-0" aria-label={p?.playing ? 'Pause' : 'Play'} loading={s.busy === 'play' || s.busy === 'pause'} onClick={() => void musicControl({ action: p?.playing ? 'pause' : 'play' })}>
          {p?.playing ? <Pause className="h-4 w-4" aria-hidden="true" /> : <Play className="h-4 w-4" aria-hidden="true" />}
        </Button>
        <Button size="sm" variant="ghost" className="h-8 px-2" aria-label="Next" onClick={() => void musicControl({ action: 'next' })}>
          <SkipForward className="h-4 w-4" aria-hidden="true" />
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className={cn('h-8 px-2', p?.repeat !== 'off' && p?.repeat && 'text-accent-ink')}
          aria-label={`Repeat: ${p?.repeat ?? 'off'}`}
          onClick={() => void musicControl({ action: 'repeat', mode: p?.repeat === 'off' ? 'context' : p?.repeat === 'context' ? 'track' : 'off' })}
        >
          <RepeatIcon className="h-4 w-4" aria-hidden="true" />
        </Button>
      </div>
      {p?.device && !p.device.fixedVolume ? (
        <label className="flex items-center gap-2 text-lo">
          <Volume2 className="h-3.5 w-3.5" aria-hidden="true" />
          <input type="range" min={0} max={100} defaultValue={p.device.volume ?? 50} key={p.device.id ?? 'v'} className="flex-1 accent-[rgb(var(--twc-accent-solid))]" aria-label="Volume" onMouseUp={(e) => void musicControl({ action: 'volume', percent: Number(e.currentTarget.value) })} onKeyUp={(e) => void musicControl({ action: 'volume', percent: Number(e.currentTarget.value) })} />
        </label>
      ) : null}
      <NativeSelect className="h-8 py-0 text-xs" value={active} onChange={(e) => e.target.value && void musicControl({ action: 'transfer', device: e.target.value })} aria-label="Play on">
        <option value="">{devices === null ? 'Looking for devices…' : devices.length ? 'Play on…' : 'No device: open Spotify somewhere'}</option>
        {(devices ?? []).filter((d) => d.id).map((d) => <option key={d.id!} value={d.id!}>{d.name} · {d.kind}{d.active ? ' (playing)' : ''}</option>)}
      </NativeSelect>
      {s.error ? <p className="text-danger-ink">{HINT[s.error.kind] ?? s.error.message}</p> : null}
      <SpotifySearch device={active || null} />
      {lists?.length ? (
        <div className="grid gap-1">
          <span className="flex items-center gap-1 text-[10px] font-semibold uppercase tracking-widest text-lo"><ListMusic className="h-3 w-3" aria-hidden="true" /> Your playlists</span>
          <ul className="max-h-36 overflow-y-auto border border-border">
            {lists.map((l) => (
              <li key={l.id}>
                <button type="button" className={cn('ah-focus-ring flex w-full items-center gap-2 px-2 py-1 text-left hover:bg-s2', p?.context === l.uri && 'text-accent-ink')} onClick={() => void musicControl({ action: 'playContext', uri: l.uri, device: active || null })}>
                  <Art src={l.image} size={24} />
                  <span className="min-w-0 flex-1 truncate">{l.name}</span>
                  <span className="font-data text-[10px] text-lo">{l.tracks}</span>
                </button>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      <div className="flex items-center gap-2 border-t border-border pt-2 text-[11px] text-lo">
        <span className="min-w-0 flex-1 truncate">{s.status?.user ? `Spotify · ${s.status.user}` : 'Spotify'}</span>
        <Button size="sm" variant="ghost" className="h-6 px-1.5 text-[11px]" onClick={() => void disconnectMusic()}>
          <LogOut className="h-3 w-3" aria-hidden="true" /> Disconnect
        </Button>
      </div>
    </div>
  );
}

/** Spotify search: tracks play from the one picked onwards; albums and playlists play whole. */
function SpotifySearch({ device }: { device: string | null }) {
  const [q, setQ] = useState('');
  const [found, setFound] = useState<MusicSearchResults | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  async function go(e?: React.FormEvent) {
    e?.preventDefault();
    if (!q.trim()) return setFound(null);
    setBusy(true);
    setErr(null);
    try {
      setFound(await api.musicSearch(q));
    } catch (x) {
      setErr(errorMessage(x));
    } finally {
      setBusy(false);
    }
  }
  const row = 'ah-focus-ring flex w-full items-center gap-2 px-2 py-1 text-left hover:bg-s2';
  return (
    <div className="grid gap-1.5">
      <form onSubmit={go} className="flex gap-1.5">
        <Input className="h-8 flex-1 text-xs" placeholder="Search Spotify: songs, albums, playlists" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Search Spotify" />
        <Button size="sm" variant="outline" type="submit" className="h-8 px-2" loading={busy} aria-label="Search">
          {!busy ? <Search className="h-3.5 w-3.5" aria-hidden="true" /> : null}
        </Button>
      </form>
      {err ? <p className="text-danger-ink">{err}</p> : null}
      {found ? (
        <ul className="max-h-48 overflow-y-auto border border-border">
          {found.tracks.map((t, i) => (
            <li key={`t${i}`}>
              <button type="button" className={row} onClick={() => void musicControl({ action: 'playTracks', uris: found.tracks.slice(i).flatMap((x) => (x.uri ? [x.uri] : [])), device })}>
                <Art src={t.art} size={24} />
                <span className="min-w-0 flex-1 truncate">
                  {t.name} <span className="text-lo">· {t.artists.join(', ')}</span>
                </span>
                <span className="font-data text-[10px] text-lo">{fmtMs(t.durationMs)}</span>
              </button>
            </li>
          ))}
          {[...found.albums.map((a) => ({ k: `a${a.uri}`, uri: a.uri, image: a.image, name: a.name, sub: `Album · ${a.artists.join(', ')}${a.year ? ` · ${a.year}` : ''}` })), ...found.playlists.map((l) => ({ k: `p${l.uri}`, uri: l.uri, image: l.image, name: l.name, sub: `Playlist · ${l.tracks} tracks` }))].map((x) => (
            <li key={x.k}>
              <button type="button" className={row} onClick={() => void musicControl({ action: 'playContext', uri: x.uri, device })}>
                <Art src={x.image} size={24} />
                <span className="min-w-0 flex-1 truncate">
                  {x.name} <span className="text-lo">· {x.sub}</span>
                </span>
              </button>
            </li>
          ))}
          {!found.tracks.length && !found.albums.length && !found.playlists.length ? <li className="px-2 py-2 text-lo">Nothing found.</li> : null}
        </ul>
      ) : null}
    </div>
  );
}

const TRACK_GENRES = ['Lo-Fi', 'Ambient', 'Electronic', 'Jazz', 'Classical', 'Hip-Hop/Rap'];
const RADIO_TAGS = ['lofi', 'ambient', 'jazz', 'classical', 'electronic', 'piano'];
type Source = 'tracks' | 'radio' | 'saved';

/** What plays inside Pitwall now: the controls, the position (or LIVE), volume, keep. */
function NowPlayingLocal() {
  const p = usePlayer();
  const cur = current(p);
  if (!cur) return null;
  const saved = isSaved(cur.key, p);
  return (
    <div className="grid gap-2 border border-border bg-s2 p-2">
      <div className="flex min-w-0 items-center gap-2.5">
        <Art src={cur.art} size={44} radio={cur.kind === 'station'} />
        <span className="grid min-w-0 flex-1 gap-0.5">
          <span className="truncate text-sm font-semibold text-hi" title={cur.title}>{cur.title}</span>
          <span className="truncate text-[11px] text-lo">{cur.subtitle}</span>
        </span>
        <button type="button" className={cn('ah-focus-ring grid h-7 w-7 shrink-0 place-items-center hover:bg-s3', saved ? 'text-danger-ink' : 'text-lo hover:text-hi')} aria-pressed={saved} aria-label={saved ? 'Remove from Saved' : 'Save'} onClick={() => toggleSaved(cur)}>
          <Heart className={cn('h-3.5 w-3.5', saved && 'fill-current')} aria-hidden="true" />
        </button>
      </div>
      {cur.kind === 'track' && cur.duration ? (
        <div className="grid gap-0.5">
          <button
            type="button"
            className="ah-focus-ring relative h-1.5 w-full bg-s3"
            aria-label={`Position ${fmtSeconds(p.position)} of ${fmtSeconds(cur.duration)}: click to seek`}
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              seekLocal(((e.clientX - r.left) / r.width) * (cur.duration ?? 0));
            }}
          >
            <span className="absolute inset-y-0 left-0 bg-accent-solid" style={{ width: `${Math.min(100, (100 * p.position) / cur.duration)}%` }} />
          </button>
          <span className="flex justify-between font-data text-[10px] text-lo"><span>{fmtSeconds(p.position)}</span><span>{fmtSeconds(cur.duration)}</span></span>
        </div>
      ) : (
        <span className="flex items-center gap-1.5 font-data text-[10px] uppercase tracking-widest text-lo">
          <span className={cn('h-1.5 w-1.5 rounded-full', p.playing ? 'bg-danger-solid' : 'bg-s3')} aria-hidden="true" /> Live radio {p.playing ? `· ${fmtSeconds(p.position)}` : ''}
        </span>
      )}
      <div className="flex items-center gap-1">
        <Button size="sm" variant="ghost" className="h-8 px-2" aria-label="Previous" onClick={() => void previousLocal()}>
          <SkipBack className="h-4 w-4" aria-hidden="true" />
        </Button>
        <Button size="sm" variant="accent" className="h-9 w-9 rounded-full p-0" aria-label={p.playing ? 'Pause' : 'Play'} onClick={() => void toggleLocal()}>
          {p.loading ? <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" /> : p.playing ? <Pause className="h-4 w-4" aria-hidden="true" /> : <Play className="h-4 w-4" aria-hidden="true" />}
        </Button>
        <Button size="sm" variant="ghost" className="h-8 px-2" aria-label="Next" onClick={() => void nextLocal()}>
          <SkipForward className="h-4 w-4" aria-hidden="true" />
        </Button>
        <Button size="sm" variant="ghost" className="h-8 px-2" aria-label="Stop" onClick={stopLocal}>
          <Square className="h-3.5 w-3.5" aria-hidden="true" />
        </Button>
        <label className="ml-1 flex min-w-0 flex-1 items-center gap-1.5 text-lo">
          <Volume2 className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
          <input type="range" min={0} max={100} value={Math.round(p.volume * 100)} className="min-w-0 flex-1 accent-[rgb(var(--twc-accent-solid))]" aria-label="Volume" onChange={(e) => setVolume(Number(e.target.value) / 100)} />
        </label>
      </div>
      {p.error ? <p className="text-danger-ink">{p.error}</p> : null}
    </div>
  );
}

/** Music that plays inside Pitwall: full tracks (Audius), live radio, and what you saved. */
function LocalPanel() {
  const p = usePlayer();
  const [source, setSource] = useRemembered<Source>('music.source', 'tracks');
  const [q, setQ] = useState('');
  const [pick, setPick] = useState<string | null>(source === 'radio' ? 'lofi' : 'Lo-Fi');
  const [items, setItems] = useState<Playable[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const cur = current(p);

  async function load(src: Source, words: string, chip: string | null) {
    if (src === 'saved') {
      setItems(null);
      return;
    }
    setBusy(true);
    setErr(null);
    try {
      const w = words.trim() || null;
      setItems(
        src === 'radio'
          ? (await api.musicStations({ name: w, tag: w ? null : chip, limit: 40 })).map(fromStation)
          : (await api.musicTracks({ query: w, genre: w ? null : chip, limit: 40 })).map(fromTrack),
      );
    } catch (x) {
      setErr(errorMessage(x));
      setItems([]);
    } finally {
      setBusy(false);
    }
  }
  useEffect(() => {
    void load(source, '', pick);
    // Only when the source changes; words and chips load on their own.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source]);

  const list = source === 'saved' ? p.saved : (items ?? []);
  const chips = source === 'radio' ? RADIO_TAGS : TRACK_GENRES;
  return (
    <div className="grid gap-2.5 text-xs">
      <NowPlayingLocal />
      <div className="grid grid-cols-3 border border-border" role="radiogroup" aria-label="What to play">
        {(
          [
            ['tracks', 'Tracks'],
            ['radio', 'Radio'],
            ['saved', `Saved${p.saved.length ? ` (${p.saved.length})` : ''}`],
          ] as const
        ).map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="radio"
            aria-checked={source === id}
            className={cn('ah-focus-ring h-7 text-[11px] font-semibold uppercase tracking-wider', source === id ? 'bg-accent/10 text-accent-ink' : 'text-lo hover:bg-s2 hover:text-hi')}
            onClick={() => {
              setSource(id);
              setQ('');
              setPick(id === 'radio' ? 'lofi' : id === 'tracks' ? 'Lo-Fi' : null);
            }}
          >
            {label}
          </button>
        ))}
      </div>
      {source !== 'saved' ? (
        <>
          <form
            className="flex gap-1.5"
            onSubmit={(e) => {
              e.preventDefault();
              void load(source, q, pick);
            }}
          >
            <Input className="h-8 flex-1 text-xs" placeholder={source === 'radio' ? 'Search stations by name' : 'Search tracks and artists'} value={q} onChange={(e) => setQ(e.target.value)} aria-label={source === 'radio' ? 'Search stations' : 'Search tracks'} />
            <Button size="sm" variant="outline" type="submit" className="h-8 px-2" loading={busy} aria-label="Search">
              {!busy ? <Search className="h-3.5 w-3.5" aria-hidden="true" /> : null}
            </Button>
          </form>
          <div className="flex flex-wrap gap-1">
            {chips.map((c) => (
              <button
                key={c}
                type="button"
                aria-pressed={pick === c && !q.trim()}
                className={cn('ah-focus-ring border px-1.5 py-0.5 text-[10px]', pick === c && !q.trim() ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}
                onClick={() => {
                  setQ('');
                  setPick(c);
                  void load(source, '', c);
                }}
              >
                {c}
              </button>
            ))}
          </div>
        </>
      ) : null}
      {err ? <p className="text-danger-ink">{err}</p> : null}
      <ul className="max-h-56 overflow-y-auto border border-border" aria-busy={busy}>
        {list.map((it, i) => (
          <li key={it.key}>
            <button type="button" className={cn('ah-focus-ring flex w-full items-center gap-2 px-2 py-1 text-left hover:bg-s2', cur?.key === it.key && 'bg-accent/5 text-accent-ink')} onClick={() => playList(list, i)}>
              <Art src={it.art} size={28} radio={it.kind === 'station'} />
              <span className="grid min-w-0 flex-1">
                <span className="truncate text-hi">{it.title}</span>
                <span className="truncate text-[10px] text-lo">{it.subtitle}</span>
              </span>
              <span className="shrink-0 font-data text-[10px] text-lo">{it.duration ? fmtSeconds(it.duration) : 'LIVE'}</span>
            </button>
          </li>
        ))}
        {!busy && !list.length ? <li className="px-2 py-2 text-lo">{source === 'saved' ? 'Nothing saved yet: press the heart on what plays.' : 'Nothing found.'}</li> : null}
        {busy && !list.length ? <li className="px-2 py-2 text-lo">Looking…</li> : null}
      </ul>
      <p className="text-[10px] leading-relaxed text-lo">Plays here, alongside anything else on this computer. Tracks from Audius, stations from Radio Browser; free, no account.</p>
    </div>
  );
}

/**
 * Music while you work, at the top right of every page: what plays inside Pitwall (tracks and
 * radio) or on Spotify, with play, pause and skip; search, stations, devices and setup in its
 * panel.
 */
export function MusicChip() {
  const s = useMusic();
  const local = usePlayer();
  const here = current(local);
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useRemembered<'here' | 'spotify'>('music.tab', 'here');
  const [, tick] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const p = s.player;
  const t = p?.track ?? null;
  useEffect(() => {
    if (!open) return;
    void loadStatus();
    const away = (e: MouseEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    document.addEventListener('mousedown', away);
    document.addEventListener('keydown', esc);
    return () => {
      document.removeEventListener('mousedown', away);
      document.removeEventListener('keydown', esc);
    };
  }, [open]);
  useEffect(() => {
    if (!p?.playing) return;
    const id = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(id);
  }, [p?.playing]);
  const connected = !!s.status?.connected;
  const now = progressNow(s);
  // The chip shows what plays inside Pitwall when something does, else Spotify.
  const showLocal = !!here && (local.playing || local.loading || !p?.playing);
  const title = showLocal ? `${here!.title} · ${here!.subtitle}` : t ? `${t.name} · ${t.artists.join(', ')}` : connected ? 'Spotify: nothing playing' : 'Music while you work';
  const ctl = 'ah-focus-ring grid h-8 w-7 place-items-center hover:bg-s2';
  return (
    <div ref={box} className="relative">
      <div className="relative flex h-8 items-center overflow-hidden border border-border bg-s1">
        <button type="button" className="ah-focus-ring flex h-full min-w-0 items-center gap-2 px-2 text-left hover:bg-s2" onClick={() => setOpen((o) => !o)} aria-expanded={open} aria-haspopup="dialog" title={title}>
          {showLocal ? <Art src={here!.art} size={20} radio={here!.kind === 'station'} /> : t ? <Art src={t.art} size={20} /> : <Music className={cn('h-3.5 w-3.5', connected ? 'text-accent-ink' : 'text-lo')} aria-hidden="true" />}
          <span className="max-w-[11rem] truncate text-[11px] text-hi">
            {showLocal ? (
              <>
                {here!.title}
                <span className="text-lo"> · {here!.kind === 'station' ? 'live' : here!.subtitle.split(' · ')[0]}</span>
              </>
            ) : t ? (
              <>
                {t.name}
                <span className="text-lo"> · {t.artists[0] ?? ''}</span>
              </>
            ) : connected ? (
              <span className="text-lo">Nothing playing</span>
            ) : (
              'Music'
            )}
          </span>
        </button>
        {showLocal ? (
          <span className="flex items-center border-l border-border">
            <button type="button" className={cn(ctl, 'text-md hover:text-hi')} aria-label="Previous" onClick={() => void previousLocal()}>
              <SkipBack className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            <button type="button" className={cn(ctl, 'text-hi')} aria-label={local.playing ? 'Pause' : 'Play'} onClick={() => void toggleLocal()}>
              {local.loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" /> : local.playing ? <Pause className="h-3.5 w-3.5" aria-hidden="true" /> : <Play className="h-3.5 w-3.5" aria-hidden="true" />}
            </button>
            <button type="button" className={cn(ctl, 'text-md hover:text-hi')} aria-label="Next" onClick={() => void nextLocal()}>
              <SkipForward className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </span>
        ) : connected && t ? (
          <span className="flex items-center border-l border-border">
            <button type="button" className={cn(ctl, 'text-md hover:text-hi')} aria-label="Previous" onClick={() => void musicControl({ action: 'previous' })}>
              <SkipBack className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
            <button type="button" className={cn(ctl, 'text-hi')} aria-label={p?.playing ? 'Pause' : 'Play'} onClick={() => void musicControl({ action: p?.playing ? 'pause' : 'play' })}>
              {p?.playing ? <Pause className="h-3.5 w-3.5" aria-hidden="true" /> : <Play className="h-3.5 w-3.5" aria-hidden="true" />}
            </button>
            <button type="button" className={cn(ctl, 'text-md hover:text-hi')} aria-label="Next" onClick={() => void musicControl({ action: 'next' })}>
              <SkipForward className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </span>
        ) : null}
        {showLocal && here!.duration ? (
          <span className="absolute bottom-0 left-0 h-0.5 bg-accent-solid" style={{ width: `${Math.min(100, (100 * local.position) / here!.duration)}%` }} aria-hidden="true" />
        ) : !showLocal && t ? (
          <span className="absolute bottom-0 left-0 h-0.5 bg-accent-solid" style={{ width: `${t.durationMs ? (100 * now) / t.durationMs : 0}%` }} aria-hidden="true" />
        ) : null}
      </div>
      {open ? (
        <div role="dialog" aria-label="Music" className="absolute right-0 top-full z-50 mt-2 flex max-h-[calc(100vh-5.5rem)] w-[360px] flex-col border border-border-hi bg-s1 shadow-elevated">
          <div className="grid shrink-0 grid-cols-2 border-b border-border" role="tablist" aria-label="Music source">
            {(
              [
                ['here', 'In Pitwall'],
                ['spotify', connected ? 'Spotify' : 'Spotify (connect)'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={tab === id}
                className={cn('ah-focus-ring h-9 border-b-2 text-[11px] font-semibold uppercase tracking-wider', tab === id ? 'border-accent text-hi' : 'border-transparent text-lo hover:text-hi')}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            ))}
          </div>
          <div className="min-h-0 overflow-y-auto p-3" role="tabpanel">
            {tab === 'here' ? <LocalPanel /> : connected ? <Panel /> : <Setup />}
          </div>
        </div>
      ) : null}
    </div>
  );
}

/** Keeps the shared player fresh when the window comes back into view. */
export function useMusicWake() {
  useEffect(() => {
    const on = () => document.visibilityState === 'visible' && void refreshPlayer();
    document.addEventListener('visibilitychange', on);
    return () => document.removeEventListener('visibilitychange', on);
  }, []);
}
