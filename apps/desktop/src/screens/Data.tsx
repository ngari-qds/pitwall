import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, ErrorState, PageHeader, Skeleton, Tabs, cn } from '@pitwall/ui';
import { Activity, ArrowLeftRight, Database, Gem, History, Layers, LayoutGrid, Rocket, Search, Sigma, Trophy, X } from 'lucide-react';
import { api, errorMessage, type DataOverview, type ScopeStatus, type SyncJob, type TaskAction } from '../ipc';
import { fmtAgo, fmtInt } from '../lib/format';
import { openTask } from '../lib/jobs';
import { ActionPanel } from './data/ActionPanel';
import { FetchAlphas } from './data/FetchAlphas';
import { FieldSearch } from './data/FieldSearch';
import { JobRow, Jobs } from './data/Jobs';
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

type Tab = 'overview' | 'datasets' | 'operators' | 'changes' | 'transfer' | 'scopes' | 'jobs' | 'search' | 'untapped' | 'record';

/**
 * The Data screen: what this account may use (as BRAIN reports it), how much of the catalog and of
 * your alphas is stored per scope, and every sync as a background job you can pause, resume or
 * cancel. A sync button whose job is already queued or running shows that job instead of adding
 * another. Nothing needs the command line.
 */
export function Data({ onOpenWorkbench }: { onOpenWorkbench?: () => void } = {}) {
  const screenActive = useScreenActive();
  const [tab, setTab] = useRemembered<Tab>('data.tab', 'overview');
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
  const [flash, setFlash] = useState<{ id: string; at: number } | null>(null);
  const [customize, setCustomize] = useState(false);

  const load = useCallback(() => {
    api
      .dataOverview()
      .then((d) => {
        setData(d);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, []);

  const active = data?.jobs.some((t) => t.state === 'running' || t.state === 'queued') ?? false;
  useEffect(() => {
    if (!screenActive) return;
    load();
    const id = setInterval(load, active ? 1500 : 8000);
    return () => clearInterval(id);
  }, [load, active, screenActive]);

  // A flashed job keeps its highlight for a moment, then stays shown until dismissed.
  const [pulse, setPulse] = useState(false);
  useEffect(() => {
    if (!flash) return;
    setPulse(true);
    const id = setTimeout(() => setPulse(false), 2400);
    return () => clearTimeout(id);
  }, [flash]);

  const run = async (what: () => Promise<unknown>, done?: string) => {
    setBusy(true);
    try {
      await what();
      setNotice(done ? { tone: 'success', text: done } : null);
      load();
    } catch (e) {
      setNotice({ tone: 'danger', text: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  /** Runs a sync, or shows the one already recorded for it. */
  const runJob = async (job: SyncJob) => {
    const existing = data ? openTask(data.jobs, job) : undefined;
    if (existing) {
      setFlash({ id: existing.id, at: Date.now() });
      setNotice({ tone: 'accent', text: `Already ${existing.state === 'paused' ? 'paused' : existing.state}: showing it instead of queuing it again.` });
      return;
    }
    setBusy(true);
    try {
      const id = await api.syncQueue(job);
      setFlash({ id, at: Date.now() });
      setNotice(null);
      load();
    } catch (e) {
      setNotice({ tone: 'danger', text: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };
  const taskAction = (id: string, a: TaskAction) => run(() => api.taskAction(id, a));

  if (error && !data) return <ErrorState title="Could not load the data overview" body={error} onRetry={load} />;
  if (!data) return <Skeleton className="h-96" />;

  const accessible = data.access.reduce((n, a) => n + a.universes.length, 0);
  const regions = [...new Set(data.access.map((a) => a.region))];
  const missing = data.scopes.filter((s) => s.datasets === 0).length;
  const flashed = flash ? data.jobs.find((t) => t.id === flash.id) : undefined;
  const running = data.jobs.filter((j) => j.state === 'running');

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader title="Data" subtitle="What this account may use, what is stored, and syncs that keep it current" />
      <ScreenGuide id="data" steps={['Sync everything: access, catalogs, your alphas with their PnL', 'Browse scopes, datasets and fields', 'Jobs run in the background and resume after a restart']} />
      <Tabs<Tab>
        className="shrink-0"
        value={tab === 'record' ? 'untapped' : tab}
        onChange={setTab}
        tabs={[
          { value: 'overview', label: 'Overview', icon: LayoutGrid },
          { value: 'scopes', label: 'Scopes', icon: Database, badge: missing ? <Badge variant="gold">{missing}</Badge> : undefined },
          { value: 'datasets', label: 'Datasets', icon: Layers },
          { value: 'search', label: 'Search', icon: Search },
          { value: 'untapped', label: 'Untapped', icon: Gem },
          { value: 'operators', label: 'Operators', icon: Sigma },
          { value: 'changes', label: 'Changes', icon: History },
          { value: 'jobs', label: 'Jobs', icon: Activity, badge: active ? <Badge variant="accent">running</Badge> : data.jobs.some((j) => j.state === 'failed') ? <Badge variant="danger">failed</Badge> : undefined },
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

      {flashed && tab !== 'jobs' ? (
        <Card className="shrink-0 p-4">
          <div className="mb-2 flex items-center justify-between gap-2">
            <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">This job</span>
            <span className="flex items-center gap-1">
              <Button size="sm" variant="ghost" onClick={() => setTab('jobs')}>All jobs</Button>
              <Button size="icon" variant="ghost" onClick={() => setFlash(null)} aria-label="Hide this job"><X className="h-4 w-4" aria-hidden="true" /></Button>
            </span>
          </div>
          <JobRow task={flashed} busy={busy} onAction={taskAction} flash={pulse} />
        </Card>
      ) : null}

      <div className="grid min-h-0 flex-1 content-start gap-4 overflow-y-auto pr-1">
      {tab === 'search' ? (
        <FieldSearch key={searched?.at ?? 0} initialQuery={searched?.query ?? ''} scopes={data.scopes} onSyncFields={(s: ScopeStatus) => runJob({ job: 'catalog', scopes: [s.scope], fields: true, mode: { kind: 'all' }, datasets: [] })} />
      ) : null}
      {tab === 'jobs' ? <Jobs jobs={data.jobs} busy={busy} onAction={taskAction} flashId={pulse ? flash?.id : null} /> : null}
      {tab === 'scopes' ? <ScopeGrid data={data} busy={busy} onRun={runJob} /> : null}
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
      {tab === 'transfer' ? <Transfer scopes={data.scopes} /> : null}
      {tab === 'overview' ? (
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
          <ActionPanel data={data} busy={busy} onRun={runJob} onCustomize={() => setCustomize(true)} />
          <FetchAlphas data={data} busy={busy} onRun={runJob} open={customize} onOpenChange={setCustomize} />
        </>
      ) : null}
      </div>
    </div>
  );
}
