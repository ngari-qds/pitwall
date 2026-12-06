import type { Api, FreeTrack, MusicDevice, MusicPlayer, MusicPlaylist, MusicStatus, MusicTrack, RadioStation } from './types';

type MusicApi = Pick<
  Api,
  'musicStatus' | 'musicSetClientId' | 'musicConnect' | 'musicDisconnect' | 'musicPlayer' | 'musicDevices' | 'musicPlaylists' | 'musicControl' | 'musicSearch' | 'musicStations' | 'musicStationPlayed' | 'musicTracks'
>;

/** Pretend stations and tracks: `preview:` streams, which the player keeps time for without sound. */
const STATIONS: RadioStation[] = [
  ['Paddock Lo-Fi', 'lofi,chill,study', 'Germany', 'MP3', 128, 18200],
  ['Deep Focus Radio', 'ambient,focus,instrumental', 'Netherlands', 'AAC', 96, 9100],
  ['Night Jazz', 'jazz,smooth jazz', 'France', 'MP3', 192, 14400],
  ['Classical Hours', 'classical,piano', 'Austria', 'OGG', 160, 7600],
  ['Groove Desk', 'electronic,house,deep house', 'United Kingdom', 'MP3', 128, 5200],
  ['Rain on Glass', 'ambient,nature,sleep', 'Canada', 'AAC+', 64, 3900],
  ['Synthwave Pitlane', 'synthwave,electronic,retro', 'United States', 'MP3', 128, 6100],
  ['Beats & Bars', 'hip-hop,lofi hip hop,beats', 'United States', 'MP3', 128, 11800],
].map(([name, tags, country, codec, bitrate, listeners], i) => ({
  id: `preview-station-${i}`,
  name: name as string,
  url: `preview:station:${i}`,
  homepage: null,
  favicon: null,
  tags: (tags as string).split(','),
  country: country as string,
  codec: codec as string,
  bitrate: bitrate as number,
  listeners: listeners as number,
}));

const FREE_TRACKS: FreeTrack[] = [
  ['Tick Data', 'Quiet Signals', 'Lo-Fi', 'Peaceful', 172],
  ['Overnight Batch', 'Quiet Signals', 'Lo-Fi', 'Easygoing', 205],
  ['Cross-Section', 'Neutral Desk', 'Ambient', 'Calm', 246],
  ['Low Turnover', 'Neutral Desk', 'Ambient', 'Calm', 312],
  ['Alpha Decay', 'Residual Club', 'Electronic', 'Energizing', 228],
  ['Sharpe Edges', 'Residual Club', 'Electronic', 'Upbeat', 197],
  ['Blue Notes in Q3', 'The Fundamentals', 'Jazz', 'Sophisticated', 263],
  ['Rank & File', 'Beat Neutral', 'Hip-Hop/Rap', 'Cool', 151],
  ['Prelude in Z-Score', 'Ensemble Winsor', 'Classical', 'Tender', 289],
  ['Drawdown Waltz', 'Ensemble Winsor', 'Classical', 'Melancholy', 221],
].map(([title, artist, genre, mood, durationS], i) => ({
  id: `pv${i}`,
  title: title as string,
  artist: artist as string,
  art: null,
  durationS: durationS as number,
  genre: genre as string,
  mood: mood as string,
  plays: 1200 * (10 - i),
  streamUrl: `preview:track:${i}`,
  pageUrl: null,
}));

const TRACKS: MusicTrack[] = [
  { name: 'Low Latency', artists: ['Paddock Sessions'], album: 'Night Shift', art: null, uri: 'spotify:track:preview1', url: null, durationMs: 214000 },
  { name: 'Mean Reversion', artists: ['The Residuals'], album: 'Out of Sample', art: null, uri: 'spotify:track:preview2', url: null, durationMs: 188000 },
  { name: 'Slow Decay', artists: ['Linear Weights', 'Sector Neutral'], album: 'Turnover', art: null, uri: 'spotify:track:preview3', url: null, durationMs: 241000 },
];

/** The preview's stand-in for Spotify: a player that keeps time, on two pretend devices. */
export function previewMusic(gate: () => void): MusicApi {
  let clientId: string | null = null;
  let connected = false;
  let at = 0;
  let playing = false;
  let started = Date.now();
  let offset = 0;
  let volume = 45;
  let shuffle = false;
  let repeat: MusicPlayer['repeat'] = 'off';
  const devices: MusicDevice[] = [
    { id: 'preview-laptop', name: 'This computer', kind: 'Computer', active: true, volume, fixedVolume: false },
    { id: 'preview-phone', name: 'Phone', kind: 'Smartphone', active: false, volume: 70, fixedVolume: false },
  ];
  const playlists: MusicPlaylist[] = [
    { id: 'p1', name: 'Deep work', uri: 'spotify:playlist:p1', tracks: 64, image: null, owner: 'You' },
    { id: 'p2', name: 'Lo-fi for research', uri: 'spotify:playlist:p2', tracks: 120, image: null, owner: 'You' },
    { id: 'p3', name: 'Race day', uri: 'spotify:playlist:p3', tracks: 38, image: null, owner: 'You' },
  ];
  const status = (): MusicStatus => ({ clientId, connected, user: connected ? 'Preview listener' : null, redirectUri: 'http://127.0.0.1:43827/callback' });
  const progress = () => {
    const t = TRACKS[at];
    let p = offset + (playing ? Date.now() - started : 0);
    while (p >= t.durationMs) {
      p -= t.durationMs;
      at = (at + 1) % TRACKS.length;
    }
    return p;
  };
  const state = (): MusicPlayer => ({ playing, progressMs: progress(), track: TRACKS[at], device: { ...devices.find((d) => d.active)!, volume }, shuffle, repeat, context: 'spotify:playlist:p1' });
  const need = () => {
    if (!connected) throw { kind: 'music.notConnected', message: 'not connected to Spotify' };
  };
  return {
    async musicStatus() {
      return status();
    },
    async musicSetClientId(id) {
      gate();
      if (id && !/^[0-9a-fA-F]{32}$/.test(id.trim())) throw { kind: 'invalid', message: 'a Client ID is the 32 letters and digits on your Spotify app’s page' };
      if (id?.trim() !== clientId) connected = false;
      clientId = id?.trim() || null;
      return status();
    },
    async musicConnect() {
      if (!clientId) throw { kind: 'music.clientId', message: 'add your Spotify app’s Client ID first' };
      await new Promise((r) => setTimeout(r, 400));
      connected = true;
      return status();
    },
    async musicDisconnect() {
      connected = false;
      playing = false;
      return status();
    },
    async musicPlayer() {
      need();
      return state();
    },
    async musicDevices() {
      need();
      return devices.map((d) => ({ ...d }));
    },
    async musicPlaylists() {
      need();
      return playlists;
    },
    async musicControl(c) {
      need();
      const p = progress();
      switch (c.action) {
        case 'play':
          started = Date.now();
          offset = p;
          playing = true;
          break;
        case 'pause':
          offset = p;
          playing = false;
          break;
        case 'next':
          at = (at + 1) % TRACKS.length;
          offset = 0;
          started = Date.now();
          break;
        case 'previous':
          if (p < 3000) at = (at + TRACKS.length - 1) % TRACKS.length;
          offset = 0;
          started = Date.now();
          break;
        case 'volume':
          volume = Math.max(0, Math.min(100, c.percent));
          break;
        case 'shuffle':
          shuffle = c.on;
          break;
        case 'repeat':
          repeat = c.mode;
          break;
        case 'seek':
          offset = c.ms;
          started = Date.now();
          break;
        case 'transfer':
          for (const d of devices) d.active = d.id === c.device;
          playing = true;
          started = Date.now();
          offset = p;
          break;
        case 'playContext':
        case 'playTracks':
          at = 0;
          offset = 0;
          started = Date.now();
          playing = true;
          break;
      }
      return state();
    },
    async musicSearch(query) {
      need();
      const q = query.trim().toLowerCase();
      if (!q) return { tracks: [], albums: [], playlists: [] };
      const hit = (x: string) => x.toLowerCase().includes(q);
      return {
        tracks: TRACKS.filter((t) => hit(t.name) || t.artists.some(hit) || hit(t.album ?? '')).concat(q.length > 2 ? TRACKS.slice(0, 1) : []).slice(0, 10),
        albums: [{ name: `${query.trim()} (Deluxe)`, artists: ['The Residuals'], uri: 'spotify:album:preview', image: null, year: '2024' }],
        playlists: playlists.filter((l) => hit(l.name)).concat([{ id: 'ps', name: `${query.trim()} mix`, uri: 'spotify:playlist:ps', tracks: 50, image: null, owner: 'Spotify' }]),
      };
    },
    async musicStations(query) {
      await new Promise((r) => setTimeout(r, 200));
      const name = query.name?.trim().toLowerCase();
      const tag = query.tag?.trim().toLowerCase();
      return STATIONS.filter((st) => (!name || st.name.toLowerCase().includes(name)) && (!tag || st.tags.some((t) => t.includes(tag)))).slice(0, query.limit ?? 30);
    },
    async musicStationPlayed() {},
    async musicTracks(query) {
      await new Promise((r) => setTimeout(r, 200));
      const q = query.query?.trim().toLowerCase();
      return FREE_TRACKS.filter((t) => (q ? `${t.title} ${t.artist} ${t.genre}`.toLowerCase().includes(q) : !query.genre || t.genre === query.genre)).slice(0, query.limit ?? 30);
    },
  };
}
