import { ScreenJobs } from '../components/ScreenJobs';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useDestination } from '../lib/useDestination';
import { DataHealth } from './data/DataHealth';
import { Badge, Button, Callout, Card, Checkbox, ErrorState, PageHeader, Skeleton, Tabs, cn } from '@pitwall/ui';
import { ArrowLeftRight, Database, Gem, History, Layers, LayoutGrid, Rocket, Search, Sigma, Trophy } from 'lucide-react';
import { api, errorMessage, type DataOverview, type ScopeStatus, type SyncJob } from '../ipc';
import { fmtAgo, fmtInt } from '../lib/format';
import { openTask } from '../lib/jobs';
import { ActionPanel } from './data/ActionPanel';
import { FetchAlphas } from './data/FetchAlphas';
import { FieldSearch } from './data/FieldSearch';
import { ScopeGrid } from './data/ScopeGrid';
import { useRemembered } from '../lib/useRemembered';
import { take } from '../lib/intent';
import { Datasets } from './data/Datasets';
import { Operators } from './data/Operators';
import { UntappedFields } from './data/UntappedFields';
import { YourRecord } from './data/YourRecord';
import { Changes } from './data/Changes';
import { Transfer } from './data/Transfer';
import { ScreenGuide } from '../components/ScreenGuide';
import { useScreenActive } from '../lib/screenActive';

type Tab = 'overview' | 'datasets' | 'operators' | 'changes' | 'transfer' | 'scopes' | 'search' | 'untapped' | 'record' | 'health';

/**
 * The Data screen: what this account may use (as BRAIN reports it), how much of the catalog and of
 * your alphas is stored per scope, and every sync as a background job you can pause, resume or
 * cancel. A sync button whose job is already queued or running shows that job instead of adding
 * another. Nothing needs the command line.
 */
export function Data({ onOpenWorkbench, accountId = 'preview' }: { onOpenWorkbench?: () => void; accountId?: string } = {}) {
  const screenActive = useScreenActive();
  const [storedTab, setTab] = useRemembered<Tab>('data.tab', 'overview');
  const [destination] = useDestination('data');
  useEffect(() => { if (destination?.id === 'health') setTab('health'); }, [destination, setTab]);
  const tab = storedTab === ('jobs' as string) ? 'overview' : storedTab;
  useEffect(() => {
    const open = () => {
      const target = take<'overview' | 'scopes'>('data.open');
      if (target) setTab(target === ('jobs' as string) ? 'overview' : target);
    };
    open();
    window.addEventListener('pw:data-open', open);
    return () => window.removeEventListener('pw:data-open', open);
  }, [setTab]);
  // A field opened from elsewhere (the command palette): Search fields, with it searched.
  const [searched, setSearched] = useState<{ query: string; at: number } | null>(() => {
    const q = take<string>('data.search');
    return q ? { query: q, at: Date.now() } : null;
  });
  useEffect(() => {
    if (searched) setTab('search');
    const go = (e: Event) => {
      take<string>('data.search');
      setSearched({ query: (e as CustomEvent<string>).detail, at: Date.now() });
      setTab('search');
    };
    window.addEventListener('pw:data-search', go);
    return () => window.removeEventListener('pw:data-search', go);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const [data, setData] = useState<DataOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [fields, setFields] = useState(true);
  const [notice, setNotice] = useState<{ tone: 'success' | 'danger' | 'accent'; text: string } | null>(null);
  const [customize, setCustomize] = useState(false);
  const inFlight = useRef(false);
  const refreshQueued = useRef(false);

  const load = useCallback(async (afterMutation = false) => {
    if (inFlight.current) {
      if (afterMutation) refreshQueued.current = true;
      return;
    }
    inFlight.current = true;
    try {
      do {
        refreshQueued.current = false;
        try {
          setData(await api.dataOverview());
          setError(null);
        } catch (e) {
          setError(errorMessage(e));
        }
      } while (refreshQueued.current);
    } finally {
      inFlight.current = false;
    }
  }, []);

  const active = data?.jobs.some((t) => t.state === 'running' || t.state === 'queued') ?? false;
  useEffect(() => {
    if (!screenActive) return;
    load();
    const id = setInterval(load, active ? 1500 : 8000);
    return () => clearInterval(id);
  }, [load, active, screenActive]);

  const run = async (what: () => Promise<unknown>, done?: string) => {
    setBusy(true);
    try {
      await what();
      setNotice(done ? { tone: 'success', text: done } : null);
      void load(true);
    } catch (e) {
      setNotice({ tone: 'danger', text: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  const [jobRequest, setJobRequest] = useState(0);
  const showJobs = () => setJobRequest((n) => n + 1);

  /** Runs a sync, or shows the one already recorded for it. */
  const runJob = async (job: SyncJob) => {
    const existing = data ? openTask(data.jobs, job) : undefined;
    if (existing) {
      showJobs();
      return;
    }
    setBusy(true);
    try {
      await api.syncQueue(job);
      showJobs();
      setNotice(null);
      void load(true);
    } catch (e) {
      setNotice({ tone: 'danger', text: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  const accessible = data?.access.reduce((n, a) => n + a.universes.length, 0) ?? 0;
  const regions = [...new Set(data?.access.map((a) => a.region))];
  const missing = data?.scopes.filter((s) => s.datasets === 0).length ?? 0;
  const missingFields = data?.scopes.filter((s) => s.fields === 0).length ?? 0;
  const missingPnl = data ? Math.max(0, data.pnl.alphas - data.pnl.withSeries) : 0;
  const running = data?.jobs.filter((j) => j.state === 'running') ?? [];
  const needsOverview = tab === 'overview' || tab === 'scopes' || tab === 'search' || tab === 'transfer';

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader title="Data" subtitle="What this account may use, what is stored, and syncs that keep it current" actions={<ScreenJobs screen="data" openRequest={jobRequest} />} />
      <ScreenGuide id="data" steps={['Sync everything: access, catalogs, your alphas with their PnL', 'Browse scopes, datasets and fields', 'Jobs run in the background and resume after a restart']} />
      <Tabs<Tab>
        className="shrink-0"
        value={tab === 'record' ? 'untapped' : tab}
        onChange={setTab}
        tabs={[
          { value: 'overview', label: 'Overview', icon: LayoutGrid },
          { value: 'scopes', label: 'Scopes', icon: Database, badge: missing ? <Badge variant="gold">{missing}</Badge> : undefined },
          { value: 'health', label: 'Data Health', icon: History },
          { value: 'datasets', label: 'Datasets', icon: Layers },
          { value: 'search', label: 'Search', icon: Search },
          { value: 'untapped', label: 'Untapped', icon: Gem },
          { value: 'operators', label: 'Operators', icon: Sigma },
          { value: 'changes', label: 'Changes', icon: History },
          { value: 'transfer', label: 'Transfer', icon: ArrowLeftRight },
        ]}
      />

      {notice ? (
        <Callout tone={notice.tone} role="status" className="shrink-0">
          <span className="flex items-center justify-between gap-3">
            {notice.text}
            <button type="button" className="text-xs underline" onClick={() => setNotice(null)}>dismiss</button>
          </span>
        </Callout>
      ) : null}

      <div className="grid min-h-0 flex-1 content-start gap-4 overflow-y-auto pr-1">
      {needsOverview && !data ? error ? <ErrorState title="Could not load account data" body={error} onRetry={() => void load()} /> : <div role="status" aria-label="Loading account data" className="grid gap-2"><Skeleton className="h-24" /><Skeleton className="h-40" /></div> : null}
      {tab === 'search' && data ? (
        <FieldSearch key={searched?.at ?? 0} initialQuery={searched?.query ?? ''} scopes={data.scopes} onSyncFields={(s: ScopeStatus) => runJob({ job: 'catalog', scopes: [s.scope], fields: true, mode: { kind: 'all' }, datasets: [] })} />
      ) : null}
      {tab === 'scopes' && data ? <ScopeGrid data={data} busy={busy} onRun={runJob} /> : null}
      {tab === 'health' && data ? <DataHealth scopes={data.scopes} onSync={(s) => runJob({ job: 'catalog', scopes: [s.scope], fields: true, mode: { kind: 'all' }, datasets: [] })} /> : null}
      {tab === 'datasets' ? <Datasets /> : null}
      {tab === 'operators' ? <Operators /> : null}
      {tab === 'untapped' || tab === 'record' ? (
        <div className="flex min-h-0 flex-1 flex-col gap-2">
          <div className="flex shrink-0 border border-border self-start" role="radiogroup" aria-label="Untapped fields or your record">
            {(
              [
                ['untapped', 'Untapped fields', Gem],
                ['record', 'Your record', Trophy],
              ] as const
            ).map(([v, label, Icon]) => (
              <button key={v} type="button" role="radio" aria-checked={tab === v} onClick={() => setTab(v)} className={cn('ah-focus-ring inline-flex items-center gap-1.5 px-3 py-1 font-body text-[11px] font-semibold uppercase tracking-widest', tab === v ? 'bg-accent/10 text-accent-ink' : 'text-md hover:text-hi')}>
                <Icon className="h-3.5 w-3.5" aria-hidden="true" /> {label}
              </button>
            ))}
          </div>
          <div className="min-h-0 flex-1">{tab === 'record' ? <YourRecord /> : <UntappedFields onOpenWorkbench={onOpenWorkbench} />}</div>
        </div>
      ) : null}
      {tab === 'changes' ? <Changes /> : null}
      {tab === 'transfer' && data ? <Transfer scopes={data.scopes} accountId={accountId} /> : null}
      {tab === 'overview' && data ? (
        <>
          <Card className="p-5">
            <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_auto]">
              <div className="min-w-0">
                <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">This account</p>
                <p className="mt-1 text-sm text-md">
                  {data.accessFetchedAt
                    ? `May use ${regions.join(', ')} (${fmtInt(accessible)} scopes), as BRAIN reported ${fmtAgo(data.accessFetchedAt)}. Accounts differ; Pitwall shows only what yours offers.`
                    : 'Pitwall has not asked BRAIN yet what this account may use. Regions, delays, universes and neutralizations differ between accounts, so nothing is assumed.'}
                </p>
                <p className="mt-1 truncate text-xs text-lo">Runner: {running.length ? `${running[0].title}: ${running[0].progress.message || 'running'}` : data.runner.message || 'idle'}</p>
              </div>
              <div className="flex flex-wrap items-center gap-3">
                <Checkbox label="Include data fields" checked={fields} onChange={(e) => setFields(e.target.checked)} />
                <Button variant="accent" disabled={busy} onClick={() => run(() => api.syncEverything(fields), 'Queued: access, missing catalogs, submitted alphas with their PnL.')}>
                  <Rocket className="h-4 w-4" aria-hidden="true" /> Sync everything
                </Button>
              </div>
            </div>
            {/* The account at a glance: one row of figures. */}
            <dl className="mt-4 grid grid-cols-2 gap-x-6 gap-y-3 border-t border-border pt-3 md:grid-cols-4">
              {(
                [
                  ['Scopes you may use', data.accessFetchedAt ? fmtInt(accessible) : '—', missing ? `${missing} without a catalog` : data.scopes.length ? 'every one has a catalog' : '', !!missing],
                  ['Your alphas', fmtInt(data.alphas), data.alphasSyncedUntil ? `fetched ${fmtAgo(Date.parse(data.alphasSyncedUntil))}` : 'not fetched yet', false],
                  ['With daily PnL', `${fmtInt(data.pnl.withSeries)} / ${fmtInt(data.pnl.alphas)}`, 'live alphas with their PnL', !!data.pnl.alphas && data.pnl.withSeries < data.pnl.alphas],
                  ['Operators', data.operators ? fmtInt(data.operators) : '—', 'in the synced catalog', false],
                ] as [string, string, string, boolean][]
              ).map(([label, value, hint, warn]) => (
                <div key={label} className="grid min-w-0">
                  <dt className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{label}</dt>
                  <dd className={`m-0 font-data text-2xl leading-tight ${warn ? 'text-fire-ink' : 'text-hi'}`}>{value}</dd>
                  <dd className="m-0 truncate text-[11px] text-lo">{hint}</dd>
                </div>
              ))}
            </dl>
            {!data.accessFetchedAt ? (
              <Callout className="mt-4" title="First time here" tone="gold">
                “Sync everything” asks BRAIN what this account may use, downloads the catalog of every scope it offers, and fetches your submitted alphas with their daily PnL. Unsubmitted alphas are fetched only when you ask (below). It runs in the background and resumes after a restart.
              </Callout>
            ) : null}
          </Card>
          <Card className="grid gap-2 p-4">
            <h2 className="text-sm font-semibold text-hi">Research data readiness</h2>
            {!data.accessFetchedAt ? <p className="text-xs text-lo">Sync account access to identify the scopes Pitwall can use.</p> : <p className="text-xs text-lo">{fmtInt(data.scopes.length - missingFields)} of {fmtInt(data.scopes.length)} synced scopes have fields for local research.</p>}
            <p className="text-xs text-lo">{data.alphasSyncedUntil ? `${fmtInt(missingPnl)} mirrored alphas are missing daily PnL for correlation and portfolio analysis.` : 'Fetch submitted alphas and their daily PnL for portfolio analysis.'}</p>
            <div className="flex flex-wrap gap-2">
              {missingFields > 0 ? <Button size="sm" variant="outline" onClick={() => setTab('scopes')}>Find missing fields</Button> : null}
              {missingPnl > 0 ? <Button size="sm" variant="outline" disabled={busy} onClick={() => runJob({ job: 'pnl', limit: null, alphaIds: [], scope: {}, refresh: false })}>Fetch missing PnL</Button> : null}
              {data.jobs.length > 0 ? <Button size="sm" variant="ghost" onClick={showJobs}>Open sync jobs</Button> : null}
            </div>
          </Card>
          <ActionPanel data={data} busy={busy} onRun={runJob} onCustomize={() => setCustomize(true)} />
          <FetchAlphas data={data} busy={busy} onRun={runJob} open={customize} onOpenChange={setCustomize} />
        </>
      ) : null}
      </div>
    </div>
  );
}
