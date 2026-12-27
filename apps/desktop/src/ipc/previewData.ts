// Browser preview of the Data screen: a made-up account whose access differs by region (as real
// accounts' does), and sync jobs that progress over a few seconds. The desktop app reads access from
// BRAIN (OPTIONS /simulations) and runs the real jobs.

import type { AccessRow, AlphaFetchFilter, Api, CatalogScope, DataOverview, FormQuery, ScopeStatus, SettingSpec, SettingsForm, SyncJob, Task } from './types';
import { tasks } from './previewResearch';
import { sameJob } from '../lib/jobs';

type DataApi = Pick<Api, 'dataOverview' | 'syncQueue' | 'syncEverything' | 'settingsForm'>;

/** What the preview account may use. Another account would see something else. */
const ACCOUNT: Omit<AccessRow, 'fetchedAt'>[] = [
  { instrumentType: 'EQUITY', region: 'USA', delay: 1, universes: ['TOP3000', 'TOP1000', 'TOP500', 'TOP200'], neutralizations: ['NONE', 'MARKET', 'SECTOR', 'INDUSTRY', 'SUBINDUSTRY', 'STATISTICAL', 'CROWDING', 'FAST', 'SLOW', 'SLOW_AND_FAST'] },
  { instrumentType: 'EQUITY', region: 'USA', delay: 0, universes: ['TOP3000', 'TOP1000'], neutralizations: ['NONE', 'MARKET', 'SECTOR', 'INDUSTRY', 'SUBINDUSTRY'] },
  { instrumentType: 'EQUITY', region: 'EUR', delay: 1, universes: ['TOP2500', 'TOP1200'], neutralizations: ['NONE', 'MARKET', 'SECTOR', 'INDUSTRY', 'SUBINDUSTRY', 'COUNTRY'] },
  { instrumentType: 'EQUITY', region: 'ASI', delay: 1, universes: ['MINVOL1M'], neutralizations: ['NONE', 'MARKET', 'SECTOR', 'INDUSTRY', 'COUNTRY'] },
];

const CATEGORIES: Record<string, string[]> = {
  USA: ['pv', 'fundamental', 'analyst', 'news', 'sentiment', 'model', 'option'],
  EUR: ['pv', 'fundamental', 'analyst', 'model'],
  ASI: ['pv', 'fundamental'],
};

let access: AccessRow[] = [];
let accessAt: number | null = null;
const scopes = new Map<string, ScopeStatus>();
let alphas = 0;
let withPnl = 0;
let syncedUntil: string | null = null;
let accountAt: number | null = null;

/** When the preview fetched the account's own figures (pyramid counts, streak), if it has. */
export function previewAccountFetchedAt(): number | null {
  return accountAt;
}

/** When the Data screen last fetched alphas (the preview's Alphas list follows it). */
export function previewAlphasFetchedAt(): string | null {
  return syncedUntil;
}
let seq = 0;
const SYNC_KINDS: Record<SyncJob['job'], string> = { access: 'sync.access', account: 'sync.account', catalog: 'sync.catalog', alphas: 'sync.alphas', pnl: 'sync.pnl', keeperCorrelations: 'sync.keeper-correlations' };

const label = (s: CatalogScope) => `${s.instrumentType}·${s.region}·${s.delay}·${s.universe}`;

function accessibleScopes(): CatalogScope[] {
  return access.flatMap((a) => a.universes.map((u) => ({ instrumentType: a.instrumentType, region: a.region, delay: a.delay, universe: u })));
}

function title(job: SyncJob): string {
  switch (job.job) {
    case 'access':
      return 'Sync what this account may use';
    case 'account':
      return 'Fetch your pyramid counts, streak and submissions from BRAIN';
    case 'catalog': {
      const what = job.fields ? 'datasets and fields' : 'datasets';
      const where = job.scopes.length === 0 ? 'every accessible scope' : job.scopes.length === 1 ? label(job.scopes[0]) : `${job.scopes.length} scopes`;
      const mode = job.mode.kind === 'missing' ? ', missing only' : job.mode.kind === 'stale' ? `, older than ${job.mode.days} days` : '';
      return `Sync catalog ${what}: ${where}${mode}`;
    }
    case 'alphas': {
      const set = job.set ?? 'submitted';
      const f = filterLabel(job.filter);
      return `Fetch ${set} alphas: ${sliceLabel(job.scope)}${f ? ` (${f})` : ''}${set === 'submitted' && !job.skipPnl ? ', with daily PnL' : ''}${job.full ? ' (full)' : ''}`;
    }
    case 'keeperCorrelations':
      return `Refresh production correlation · ${job.alphaIds.length} shortlist alphas`;
    case 'pnl':
      return `Sync daily PnL: ${sliceLabel(job.scope)}${job.refresh ? ' (refresh)' : job.staleDays ? `, older than ${job.staleDays} days` : ''}`;
  }
}

function filterLabel(f: AlphaFetchFilter | undefined): string {
  if (!f) return '';
  const day = (d: string) => d.slice(0, 10);
  return [
    f.createdFrom && f.createdBefore ? `created ${day(f.createdFrom)} to ${day(f.createdBefore)}` : f.createdFrom ? `created since ${day(f.createdFrom)}` : f.createdBefore ? `created before ${day(f.createdBefore)}` : null,
    f.kind === 'SUPER' ? 'SuperAlphas only' : f.kind === 'REGULAR' ? 'regular only' : null,
    f.minSharpe != null ? `Sharpe ≥ ${f.minSharpe}` : null,
    f.minFitness != null ? `fitness ≥ ${f.minFitness}` : null,
  ]
    .filter(Boolean)
    .join(', ');
}

function sliceLabel(s: { instrumentType?: string | null; region?: string | null; delay?: number | null; universe?: string | null; status?: string | null }) {
  const parts = [s.instrumentType, s.region, s.delay == null ? null : `D${s.delay}`, s.universe, s.status].filter(Boolean);
  return parts.length ? parts.join('/').toUpperCase() : 'all alphas';
}

/** Jobs advance with time: a few seconds each, one at a time, highest priority first. */
function tick() {
  const now = Date.now();
  const mine = [...tasks.values()].filter((t) => t.kind.startsWith('sync.'));
  let running = mine.find((t) => t.state === 'running');
  if (!running) {
    const next = mine.filter((t) => t.state === 'queued').sort((a, b) => b.priority - a.priority || a.createdAt - b.createdAt)[0];
    if (!next) return;
    next.state = 'running';
    next.startedAt = now;
    next.updatedAt = now;
    running = next;
  }
  const job = running.params as SyncJob;
  const elapsed = now - (running.startedAt ?? now);
  const need = job.job === 'access' || job.job === 'account' ? 1200 : job.job === 'catalog' ? 4000 : 2500;
  running.progress = { done: Math.min(elapsed, need), total: need, message: progressMessage(job, elapsed / need) };
  running.updatedAt = now;
  if (elapsed < need) return;
  running.progress = { done: 1, total: 1, message: finish(job) };
  running.state = 'done';
  running.finishedAt = now;
  tick();
}

function progressMessage(job: SyncJob, f: number): string {
  if (job.job === 'catalog') {
    const all = job.scopes.length ? job.scopes : accessibleScopes();
    const i = Math.min(all.length - 1, Math.floor(f * all.length));
    return all.length ? `Datasets in ${label(all[i])} (${i + 1}/${all.length})…` : 'Fetching what this account may use…';
  }
  if (job.job === 'pnl') return `PnL ${Math.ceil(f * Math.max(1, alphas - withPnl))}/${Math.max(1, alphas - withPnl)}…`;
  if (job.job === 'alphas') return f < 0.7 ? `Fetching your ${job.set ?? 'submitted'} alphas… ${Math.round(f * 120)} found` : (job.set ?? 'submitted') === 'submitted' && !job.skipPnl ? 'Daily PnL for live alphas…' : `Fetching your ${job.set ?? 'submitted'} alphas… ${Math.round(f * 120)} found`;
  if (job.job === 'account') return f < 0.5 ? 'Step 1 of 4 · pyramid counts this quarter' : 'Step 3 of 4 · daily simulations, last 400 days';
  return 'Reading the settings BRAIN offers this account…';
}

function finish(job: SyncJob): string {
  const now = Date.now();
  switch (job.job) {
    case 'access':
      access = ACCOUNT.map((a) => ({ ...a, fetchedAt: now }));
      accessAt = now;
      for (const s of accessibleScopes()) if (!scopes.has(label(s))) scopes.set(label(s), empty(s));
      return `This account may use ${access.length} region/delay combinations (${accessibleScopes().length} scopes): ${[...new Set(access.map((a) => a.region))].join(', ')}.`;
    case 'account':
      accountAt = now;
      return '2026Q4: 9 pyramids with alphas this quarter, 4 with 3 or more; streak 214 days.';
    case 'catalog': {
      if (!access.length) finish({ job: 'access' });
      const targets = job.scopes.length ? job.scopes : accessibleScopes();
      let synced = 0;
      for (const s of targets) {
        const st = scopes.get(label(s)) ?? empty(s);
        if (job.mode.kind === 'missing' && st.datasets > 0 && (!job.fields || st.fields > 0)) continue;
        const cats = CATEGORIES[s.region] ?? ['pv'];
        st.categories = cats;
        st.datasets = cats.length * 3;
        st.datasetsFetchedAt = now;
        if (job.fields) {
          st.fields = cats.length * 140 + (s.universe.length % 7) * 11;
          st.fieldsFetchedAt = now;
        }
        scopes.set(label(s), st);
        synced++;
      }
      return `Synced ${synced} scope(s); ${targets.length - synced} already current.`;
    }
    case 'alphas': {
      const before = alphas;
      const set = job.set ?? 'submitted';
      // The preview account: 24 submitted alphas, 216 unsubmitted.
      alphas = Math.max(alphas, set === 'submitted' ? 24 : job.scope.region ? alphas + 40 : 240);
      if (set === 'submitted' && !job.skipPnl) withPnl = Math.max(withPnl, 20);
      for (const st of scopes.values()) {
        if (job.scope.region && st.scope.region !== job.scope.region.toUpperCase()) continue;
        st.alphas = st.scope.universe.startsWith('TOP3') || st.scope.universe === 'TOP2500' || st.scope.universe === 'MINVOL1M' ? (st.scope.delay === 1 ? 60 : 12) : 4;
      }
      syncedUntil = job.scope.region ? syncedUntil : new Date(now).toISOString();
      return `Fetched ${alphas - before} ${set} alphas (${sliceLabel(job.scope)}); ${alphas} in the warehouse.${set === 'submitted' && !job.skipPnl ? ' Daily PnL stored for 20 live alphas.' : ''}`;
    }
    case 'keeperCorrelations':
      return `Preview checked ${job.alphaIds.length} shortlist alphas.`;
    case 'pnl': {
      const n = alphas - withPnl;
      withPnl = alphas;
      for (const st of scopes.values()) st.alphasWithPnl = st.alphas;
      return `Stored daily PnL for ${n} alphas; ${withPnl} of ${alphas} alphas now have PnL.`;
    }
  }
}

function empty(scope: CatalogScope): ScopeStatus {
  return { scope, label: label(scope), datasets: 0, fields: 0, categories: [], datasetsFetchedAt: null, fieldsFetchedAt: null, alphas: 0, alphasWithPnl: 0 };
}

function queue(job: SyncJob): string {
  const kind = SYNC_KINDS[job.job];
  const open = [...tasks.values()].find((t) => t.kind === kind && ['queued', 'running', 'waiting', 'paused'].includes(t.state) && sameJob(t.params, job));
  if (open) return open.id;
  const id = `SYNC${Date.now().toString(36)}${(seq++).toString(36)}`.toUpperCase();
  const now = Date.now();
  const priority = { access: 30, account: 28, alphas: 25, catalog: 20, pnl: 10, keeperCorrelations: 15 }[job.job];
  const task: Task = { id, kind, title: title(job), state: 'queued', params: job, checkpoint: {}, progress: { done: 0, total: null, message: '' }, priority, attempts: 0, leaseOwner: null, leaseUntil: null, waitReason: null, notBefore: 0, lastError: null, parentId: null, subjectId: null, createdAt: now, updatedAt: now, startedAt: null, finishedAt: null };
  tasks.set(id, task);
  return id;
}

const fixed = (values: string[]): SettingSpec['choices'] => values.map((v) => ({ value: v, label: v }));

export function previewData(gate: () => void): DataApi {
  return {
    async dataOverview(): Promise<DataOverview> {
      gate();
      tick();
      const jobs = [...tasks.values()].filter((t) => t.kind.startsWith('sync.')).sort((a, b) => b.updatedAt - a.updatedAt);
      const running = jobs.some((t) => t.state === 'running');
      return {
        access,
        accessFetchedAt: accessAt,
        scopes: [...scopes.values()],
        alphas,
        statuses: alphas ? ['UNSUBMITTED', 'ACTIVE'] : [],
        pnl: { withSeries: withPnl, alphas },
        operators: access.length ? 112 : 0,
        alphasSyncedUntil: syncedUntil,
        jobs,
        runner: { running, message: running ? 'syncing' : jobs.length ? 'idle' : 'idle', updatedAt: Date.now() },
      };
    },
    async syncQueue(job) {
      gate();
      if (job.job === 'catalog' && access.length) {
        const ok = new Set(accessibleScopes().map(label));
        const bad = job.scopes.find((s) => !ok.has(label(s)));
        if (bad) throw { kind: 'invalid', message: `this account may not use ${label(bad)}` };
      }
      return queue(job);
    },
    async syncEverything(fields) {
      gate();
      return [
        queue({ job: 'access' }),
        queue({ job: 'account' }),
        queue({ job: 'catalog', scopes: [], fields, mode: { kind: 'missing' }, datasets: [] }),
        queue({ job: 'alphas', full: false, scope: {}, set: 'submitted' }),
        queue({ job: 'pnl', limit: null, alphaIds: [], scope: {}, refresh: false }),
      ];
    },
    async settingsForm(q: FormQuery): Promise<SettingsForm | null> {
      gate();
      if (!access.length) return null;
      const pick = (offered: string[], asked?: string | null) => offered.find((o) => o.toUpperCase() === asked?.toUpperCase()) ?? offered[0];
      const instrumentTypes = [...new Set(access.map((a) => a.instrumentType))];
      const it = pick(instrumentTypes, q.instrumentType);
      const regions = [...new Set(access.filter((a) => a.instrumentType === it).map((a) => a.region))];
      const region = pick(regions, q.region);
      const rows = access.filter((a) => a.instrumentType === it && a.region === region);
      const delays = rows.map((a) => a.delay);
      const delay = q.delay != null && delays.includes(q.delay) ? q.delay : delays[0];
      const row = rows.find((a) => a.delay === delay) ?? rows[0];
      const universe = pick(row.universes, q.universe);
      const alphaType = q.alphaType === 'SUPER' ? 'SUPER' : 'REGULAR';
      const superOnly: SettingsForm['fields'] =
        alphaType === 'SUPER'
          ? [
              { name: 'selectionHandling', label: 'Selection handling', kind: 'choice', choices: fixed(['POSITIVE', 'NON_ZERO', 'NON_NAN']), extra: {} },
              { name: 'selectionLimit', label: 'Selection limit', kind: 'integer', choices: [], extra: { minValue: 10, maxValue: 1000 } },
            ]
          : [];
      return {
        alphaType,
        alphaTypes: ['REGULAR', 'SUPER'],
        instrumentType: it,
        region,
        delay,
        universe,
        instrumentTypes,
        regions,
        delays,
        universes: row.universes,
        fields: [
          { name: 'neutralization', label: 'Neutralization', kind: 'choice', choices: fixed(row.neutralizations), extra: {} },
          { name: 'decay', label: 'Decay', kind: 'integer', choices: [], extra: { minValue: 0, maxValue: 512 } },
          { name: 'truncation', label: 'Truncation', kind: 'float', choices: [], extra: { minValue: 0, maxValue: 1 } },
          { name: 'pasteurization', label: 'Pasteurization', kind: 'choice', choices: fixed(['ON', 'OFF']), extra: {} },
          { name: 'nanHandling', label: 'NaN handling', kind: 'choice', choices: fixed(['ON', 'OFF']), extra: {} },
          { name: 'unitHandling', label: 'Unit handling', kind: 'choice', choices: fixed(['VERIFY']), extra: {} },
          ...superOnly,
        ],
      };
    },
  };
}
