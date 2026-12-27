// Browser preview of data care: a made-up data folder with a week of daily backups. Backing up
// adds one to the list; restoring adds the snapshot taken just before; exports report a made-up
// file. Nothing is stored.

import type { Api, BackupInfo, BackupKind, BackupPolicy, CleanupPolicy, CleanupReport, DataCare, ExportKind, TagState } from './types';

type CareApi = Pick<Api, 'dataCare' | 'backupNow' | 'backupPolicySet' | 'backupDelete' | 'cleanupGet' | 'cleanupSet' | 'cleanupNow' | 'deleteLocalSimulations' | 'keepAwakeGet' | 'keepAwakeSet' | 'backupRestore' | 'exportData' | 'revealFile' | 'tagState' | 'tagSet' | 'dataMove' | 'appRestart'>;

const DAY = 86_400_000;
const FOLDER = '/home/you/.local/share/pitwall';
const DB = `${FOLDER}/accounts/YOU123/pitwall.db`;

function stamp(ms: number) {
  return new Date(ms).toISOString().slice(0, 19).replace(/[-:]/g, '').replace('T', '-');
}

function backup(at: number, kind: BackupKind, bytes: number): BackupInfo {
  const tag = kind === 'beforeRestore' ? 'before-restore' : kind;
  const name = `pitwall-${stamp(at)}-${tag}.db`;
  return { name, path: `${FOLDER}/accounts/YOU123/backups/${name}`, kind, bytes, createdAt: at, schemaVersion: 11 };
}

export function previewCare(gate: () => void): CareApi {
  const now = Date.now();
  const backups: BackupInfo[] = [backup(now - 3 * DAY - 5 * 3_600_000, 'manual', 61_800_000)];
  for (let d = 6; d >= 0; d--) backups.push(backup(now - d * DAY - 2 * 3_600_000, 'auto', 63_400_000 + (6 - d) * 410_000));
  const sorted = () => [...backups].sort((a, b) => b.createdAt - a.createdAt);
  let policy: BackupPolicy = { every: 'week', keep: 2 };
  let awake = true;
  let cleanup: CleanupPolicy = { enabled: true, minSharpe: 1, olderThanDays: 3 };
  let unpromising = 184;
  let localSimulations = 280;
  let lastCleanup: CleanupReport | null = { alphas: 96, removed: [['daily PnL and other series', 96], ['submission checks', 812], ['API call log', 4120]], at: now - 9 * 3_600_000 };
  const prune = () => {
    const autos = sorted().filter((b) => b.kind === 'auto').slice(policy.keep);
    for (const b of autos) backups.splice(backups.indexOf(b), 1);
  };
  const tags: TagState = { tag: 'pitwall_kavo', tags: ['pitwall_kavo'], mode: 'handle', handle: 'kavo', custom: [], enabled: true, tagged: 214, pending: 3, failed: 0 };
  const refresh = () => {
    tags.tags = tags.mode === 'plain' ? ['pitwall'] : tags.mode === 'custom' ? [...tags.custom] : [`pitwall_${tags.handle}`];
    tags.tag = tags.tags[0];
  };
  return {
    async tagState(): Promise<TagState> {
      gate();
      return { ...tags };
    },
    async tagSet(handle, enabled, mode, custom): Promise<TagState> {
      gate();
      if (handle !== null) {
        const h = handle.trim().toLowerCase().replace(/^pitwall_/, '');
        if (!/^[a-z0-9_]{2,12}$/.test(h)) throw { kind: 'invalid', message: 'a handle is 2 to 12 lowercase letters, digits or _' };
        tags.handle = h;
      }
      if (custom) {
        const list = custom.map((t) => t.trim()).filter(Boolean);
        if (list.length > 5 || list.some((t) => !/^[A-Za-z0-9_-]{1,40}$/.test(t))) throw { kind: 'invalid', message: 'up to 5 tags, each 1 to 40 letters, digits, _ or -' };
        tags.custom = [...new Set(list)];
      }
      if (mode) {
        if (mode === 'custom' && !tags.custom.length) throw { kind: 'invalid', message: 'give at least one tag of your own' };
        tags.mode = mode;
      }
      if (enabled !== null) tags.enabled = enabled;
      refresh();
      return { ...tags, tags: [...tags.tags], custom: [...tags.custom] };
    },
    async dataCare(): Promise<DataCare> {
      gate();
      return {
        account: 'PREVIEW01',
        folder: FOLDER,
        database: DB,
        databaseBytes: 68_200_000,
        synced: null,
        backupsFolder: `${FOLDER}/accounts/YOU123/backups`,
        backups: sorted(),
        keepAuto: policy.keep,
        policy,
        backupsBytes: backups.reduce((n, b) => n + b.bytes, 0),
        inFlight: 3,
        tasksRunning: 1,
      };
    },
    async backupPolicySet(p) {
      gate();
      policy = { every: p.every, keep: Math.min(10, Math.max(1, Math.round(p.keep))) };
      prune();
      return policy;
    },
    async keepAwakeGet() {
      gate();
      return awake;
    },
    async keepAwakeSet(on) {
      gate();
      awake = on;
      return awake;
    },
    async cleanupGet() {
      gate();
      return { policy: cleanup, last: lastCleanup, unpromising, localSimulations };
    },
    async cleanupSet(p) {
      gate();
      cleanup = { ...p };
      unpromising = Math.min(localSimulations, Math.round(184 * p.minSharpe * (3 / Math.max(1, p.olderThanDays))));
      return { policy: cleanup, last: lastCleanup, unpromising, localSimulations };
    },
    async cleanupNow() {
      gate();
      lastCleanup = { alphas: unpromising, removed: [['daily PnL and other series', unpromising]], at: Date.now() };
      unpromising = 0;
      return lastCleanup;
    },
    async deleteLocalSimulations() {
      gate();
      const deleted = localSimulations;
      localSimulations = 0;
      unpromising = 0;
      return deleted;
    },
    async backupDelete(name) {
      gate();
      const i = backups.findIndex((b) => b.name === name);
      if (i < 0) throw { kind: 'store', message: `backup ${name} not found` };
      backups.splice(i, 1);
    },
    async backupNow() {
      gate();
      const b = backup(Date.now(), 'manual', 64_100_000);
      backups.push(b);
      return b;
    },
    async exportData(what, format) {
      gate();
      const rows: Record<ExportKind, number> = { alphas: 1240, trials: 3812, hypotheses: 9, decisions: 31, pnl: 412_806 };
      return { what, path: `${FOLDER}/exports/pitwall-${what}-${stamp(Date.now())}.${format}`, rows: rows[what] };
    },
    async revealFile() {
      gate();
    },
    async dataMove(to) {
      gate();
      const target = to.trim();
      if (!target.startsWith('/') && !/^[A-Za-z]:[\\/]/.test(target)) throw { kind: 'invalid', message: 'the new data folder must be a full path' };
      if (target.startsWith(FOLDER)) throw { kind: 'invalid', message: 'the new data folder cannot be inside the current one, or hold it' };
      await new Promise((r) => setTimeout(r, 900));
      return { from: FOLDER, to: target, databases: 1, files: 11, bytes: 68_200_000 + backups.reduce((n, b) => n + b.bytes, 0), pointer: `${FOLDER}/location.txt`, synced: /dropbox|onedrive|icloud|google drive/i.test(target) ? 'a synced folder' : null };
    },
    async appRestart() {
      window.location.reload();
    },
    async backupRestore(name) {
      gate();
      if (!backups.some((b) => b.name === name)) throw { kind: 'store', message: `backup ${name} not found` };
      const b = backup(Date.now(), 'beforeRestore', 64_300_000);
      backups.push(b);
      return b;
    },
  };
}
