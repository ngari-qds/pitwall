import { useCallback, useEffect, useRef, useState } from 'react';
import { Badge, Button, Callout, Card, ErrorState, Input, NativeSelect, PageHeader, Skeleton, StatTile, cn } from '@pitwall/ui';
import { Bot, PlugZap, ListOrdered, RotateCcw, Square, Trash2, X } from 'lucide-react';
import { api, errorMessage, type QueueOverview, type SimSource, type SimulationProcess, type Task, type TaskAction } from '../ipc';
import { fmtInt } from '../lib/format';
import { openAlpha, take } from '../lib/intent';
import { ConcurrencyChip } from '../components/Concurrency';
import { BudgetChip } from '../components/BudgetPanel';
import { PopOutButton } from '../components/FloatingView';
import { Drawer } from '../components/Drawer';
import { fmtTime } from './mission/shared';
import { useScreenActive } from '../lib/screenActive';
import { ApiLog } from '../components/ApiLog';
import { QueueJobResults, titleCaseJob } from './queue/JobResults';
import { JobRow } from './data/Jobs';

const JOB_TONE: Record<string, 'success' | 'danger' | 'gold' | 'accent' | 'neutral'> = {
  queued: 'gold', sending: 'accent', sent: 'accent', orphaned: 'danger', done: 'success', failed: 'danger', cancelled: 'neutral',
};

export const SOURCE_LABEL: Record<SimSource, string> = { workbench: 'Workbench', invent: 'Invent', templates: 'Templates', superalpha: 'SuperAlpha', campaign: 'Campaign', checks: 'Checks', import: 'Imported' };

export function processTitle(process: SimulationProcess): string {
  if (process.campaign) return titleCaseJob(process.campaign);
  const label = process.label?.trim() ?? '';
  const ladder = /^(ladder rung \d+)/i.exec(label);
  if (ladder) return titleCaseJob(label.includes(' · ') ? label.split(' · ').slice(0, 3).join(' · ') : ladder[1]);
  if (/^(decorrelate|drawdown|turnover) ·/i.test(label)) return titleCaseJob(label);
  return SOURCE_LABEL[process.source];
}

type Workspace = 'api' | 'ai' | 'requests';
const destination = (name: string | null): Workspace | null => name === 'api' || name === 'ai' ? name : name === 'jobs' || name === 'requests' ? 'requests' : null;
const LIVE = new Set(['queued', 'running', 'paused', 'waiting']);

type JobScope = { instrumentType?: string; region?: string; delay?: number; universe?: string; status?: string };
function scopeLabel(scope?: JobScope) {
  return scope ? [
    scope.instrumentType && scope.instrumentType !== 'EQUITY' ? scope.instrumentType : null,
    scope.region, scope.delay == null ? null : `D${scope.delay}`, scope.universe, scope.status,
  ].filter(Boolean).join(' · ') : '';
}

function taskLocation(task: Task): { workspace: string; scope: string } {
  const params = task.params as { job?: string; scopes?: JobScope[]; scope?: JobScope; alphaIds?: string[] } | null;
  switch (params?.job ?? task.kind.replace(/^sync\./, '')) {
    case 'catalog': {
      const scopes = params?.scopes ?? [];
      const labels = [...new Set(scopes.map(scopeLabel).filter(Boolean))].sort();
      return { workspace: 'Data', scope: labels.length ? labels.join(' / ') : 'All catalog scopes' };
    }
    case 'access': return { workspace: 'Data', scope: 'Account access' };
    case 'alphas': return { workspace: 'Alphas', scope: scopeLabel(params?.scope) || 'All alpha scopes' };
    case 'pnl': return { workspace: 'Alphas', scope: params?.alphaIds?.length ? 'Selected alphas' : scopeLabel(params?.scope) || 'All alpha scopes' };
    case 'keeperCorrelations': return { workspace: 'Alphas', scope: 'Production correlation' };
    case 'account': return { workspace: 'Portfolio', scope: 'Account record' };
    default: return { workspace: task.kind === 'campaign' ? 'Mission Control' : 'Background jobs', scope: titleCaseJob(task.kind.replace(/[._-]/g, ' ')) };
  }
}

export function Queue() {
  const active = useScreenActive();
  const [data, setData] = useState<QueueOverview | null>(null);
  const [tasks, setTasks] = useState<Task[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState('');
  const [busy, setBusy] = useState(false);
  const [view, setView] = useState<Workspace | null>(() => destination(take<string>('queue.tab')));
  const [question, setQuestion] = useState<string | null>(null);
  const [result, setResult] = useState<{ id: string; title: string; task: boolean } | null>(null);
  const [selectedJob, setSelectedJob] = useState<string | null>(null);
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState('');
  const [limit, setLimit] = useState(60);
  const [openGroup, setOpenGroup] = useState<{ workspace: string; scope: string } | null>(null);
  const [selectedCards, setSelectedCards] = useState<string[]>([]);
  const refreshing = useRef(false);
  const load = useCallback(async () => {
    if (refreshing.current) return;
    refreshing.current = true;
    try {
      const [next, jobs] = await Promise.all([api.queueOverview(true), api.tasks([])]);
      setData(next);
      setTasks(jobs);
      setError(null);
    } catch (e) { setError(errorMessage(e)); }
    finally { refreshing.current = false; }
  }, []);

  const running = Boolean(data?.counts.simsRunning || data?.counts.simsQueued || tasks.some((task) => task.state === 'running' || task.state === 'queued'));
  useEffect(() => {
    if (!active) return;
    void load();
    const id = window.setInterval(load, running ? 2000 : 9000);
    return () => window.clearInterval(id);
  }, [active, load, running]);
  useEffect(() => {
    const open = (event: Event) => {
      take('queue.tab');
      setView(destination((event as CustomEvent<string>).detail));
    };
    window.addEventListener('pw:queue-tab', open);
    return () => window.removeEventListener('pw:queue-tab', open);
  }, []);

  async function act(action: () => Promise<unknown>, message = '') {
    if (busy) return;
    setBusy(true);
    try {
      await action();
      setNotice(message);
      await load();
    } catch (e) { setNotice(errorMessage(e)); }
    finally { setQuestion(null); setBusy(false); }
  }

  function toggle(process: SimulationProcess) {
    const { campaignId, experimentId, processPaused } = process;
    if (campaignId) void act(() => api.campaignAction(campaignId, processPaused ? 'resume' : 'pause'));
    else if (experimentId) void act(() => api.queuePauseProcess(experimentId, !processPaused));
  }

  if (!data) return error ? <ErrorState title="Could not load Queue" body={error} onRetry={load} /> : <Skeleton className="h-72" />;
  const health = data.api.reduce((sum, item) => ({
    calls: sum.calls + item.calls, errors: sum.errors + item.errors, limited: sum.limited + item.rateLimited,
    latency: sum.latency + item.meanLatencyMs * item.calls,
  }), { calls: 0, errors: 0, limited: 0, latency: 0 });
  const q = search.trim().toLowerCase();
  const cards = [
    ...data.processes.map((process) => ({
      key: process.id, title: processTitle(process), process, task: null,
      workspace: /^(ladder|decorrelate|drawdown|turnover)\b/i.test(process.label ?? '')
        ? titleCaseJob(process.label!.split(/\s/)[0]) : SOURCE_LABEL[process.source],
      scope: process.scope ?? 'Scope unavailable',
      active: !!(process.waiting || process.running), failed: process.failed > 0,
    })),
    ...tasks.filter((task) => task.kind !== 'campaign' || !data.processes.some((p) => p.campaignId && p.campaignId === task.subjectId && (p.running || p.waiting))).map((task) => ({
      key: task.id, title: titleCaseJob(task.title), process: null, task, ...taskLocation(task),
      active: LIVE.has(task.state), failed: task.state === 'failed',
    })),
  ].filter((card) => (!q || [card.title, card.key, card.workspace, card.scope, card.process?.label].some((value) => value?.toLowerCase().includes(q))) &&
    (!filter || (filter === 'active' && card.active) || (filter === 'finished' && !card.active) || (filter === 'failed' && card.failed)))
    .sort((a, b) => {
      const state = (card: typeof a) => card.task?.state === 'paused' || card.process?.processPaused && card.active ? 2
        : !card.active ? 3
        : (card.task?.startedAt || card.task?.state === 'running' || card.process?.running || card.process?.done || card.process?.failed) ? 0 : 1;
      return state(a) - state(b)
        || (b.process?.createdAt ?? b.task?.createdAt ?? 0) - (a.process?.createdAt ?? a.task?.createdAt ?? 0)
        || a.key.localeCompare(b.key);
    });
  const groups = new Map<string, Map<string, typeof cards>>();
  for (const card of cards) {
    const scopes = groups.get(card.workspace) ?? new Map<string, typeof cards>();
    const members = scopes.get(card.scope) ?? [];
    members.push(card);
    scopes.set(card.scope, members);
    groups.set(card.workspace, scopes);
  }
  const selected = cards.filter((card) => !card.active && selectedCards.includes(card.key));
  const selectable = (key: string, title: string) => <input type="checkbox" className="h-3.5 w-3.5 shrink-0 accent-accent" aria-label={`Select ${title} for deletion`} checked={selectedCards.includes(key)} onChange={() => setSelectedCards((keys) => keys.includes(key) ? keys.filter((id) => id !== key) : [...keys, key])} />;

  async function removeSelected() {
    const outcomes = await Promise.allSettled(selected.map((card) => card.task ? api.taskAction(card.key, 'delete') : api.queueDismissProcess(card.key)));
    const deleted = new Set(selected.filter((_, index) => outcomes[index].status === 'fulfilled').map((card) => card.key));
    setSelectedCards((keys) => keys.filter((key) => !deleted.has(key)));
    if (deleted.size < selected.length) throw new Error(`Deleted ${deleted.size} of ${selected.length} jobs. Check that the others are settled.`);
  }

  function renderCard({ key, title, process, task, active: working }: typeof cards[number]) {
    return task ? (
          <Card flat key={key} className="p-2">{!working ? <div className="flex justify-end">{selectable(key, title)}</div> : null}<JobRow task={task} onResults={() => setResult({ id: key, title, task: true })} busy={busy} onAction={(id, action: TaskAction) => void act(() => api.taskAction(id, action))} /></Card>
        ) : process ? <Card flat key={key} className="min-w-0 p-2">
          <div className="flex items-center gap-2">
            {!working ? selectable(key, title) : null}
            <h3 className="min-w-0 flex-1 truncate text-sm font-semibold text-hi" title={title}>{title}</h3>
            <Badge variant={process.failed ? 'danger' : process.processPaused && working ? 'gold' : working ? 'accent' : 'neutral'}>{process.processStopped ? 'Stopped' : process.processPaused && working ? 'Paused' : process.running ? 'Running' : process.waiting ? 'Waiting' : process.failed ? 'Failed' : process.done ? 'Finished' : 'Cancelled'}</Badge>
            {!working ? <Button size="icon" className="h-7 w-7" variant="ghost" disabled={busy} title="Delete job" aria-label={`Delete ${title}`} onClick={() => void act(() => api.queueDismissProcess(key), 'Job deleted. Research records are kept.')}><Trash2 className="h-3.5 w-3.5" /></Button> : null}
          </div>
          {process.scope ? <p className="truncate text-[11px] text-lo">{process.scope}{process.updatedAt ? ` · ${fmtTime(process.updatedAt)}` : ''}</p> : null}
          <p className="mt-1 text-xs text-lo">{process.waiting} waiting · {process.running} with BRAIN · {process.done} finished{process.failed ? ` · ${process.failed} failed` : ''}{process.cancelled ? ` · ${process.cancelled} cancelled` : ''}</p>
          <div className="mt-2 flex flex-wrap gap-1">
            <Button size="sm" variant="outline" onClick={() => setResult({ id: key, title, task: false })}>Results</Button>
            {(process.campaignId && working) || (process.experimentId && process.waiting > 0) ? <Button size="sm" variant="outline" disabled={busy} onClick={() => toggle(process)}>{process.processPaused ? 'Resume' : 'Pause'}</Button> : null}
            {(process.campaignId && working) || (process.experimentId && working && !process.processStopped) ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => {
              if (question !== `stop:${key}`) { setQuestion(`stop:${key}`); return; }
              if (process.campaignId) void act(() => api.campaignAction(process.campaignId!, 'stop'));
              else if (process.experimentId) void act(() => api.queueStopProcess(process.experimentId!));
            }}>{question === `stop:${key}` ? 'Confirm stop' : 'Stop'}</Button> : null}
            {!process.campaignId && process.experimentId && process.waiting ? <Button size="sm" variant="ghost" disabled={busy} onClick={() => {
              if (question === `cancel:${key}`) void act(() => api.queueCancelProcessWaiting(process.experimentId!));
              else setQuestion(`cancel:${key}`);
            }}>{question === `cancel:${key}` ? 'Confirm cancel' : 'Cancel waiting'}</Button> : null}

            {question?.endsWith(`:${key}`) ? <Button size="sm" variant="ghost" onClick={() => setQuestion(null)}>Keep</Button> : null}
          </div>
        </Card> : null;
  }

  const visibleCount = [...groups.values()].reduce((n, scopes) => n + scopes.size, 0);
  let scopesShown = 0;
  return <div className="flex h-full min-h-0 flex-col gap-2">
    <PageHeader title="Queue" subtitle={data.runner.message || 'Idle'} actions={<>
      <ConcurrencyChip /><BudgetChip /><PopOutButton id="queue" title="Queue" />
    </>} />
    <Card className="flex shrink-0 flex-wrap items-center gap-2 px-3 py-2 text-xs">
      <span><strong>{fmtInt(data.counts.simsQueued)}</strong> waiting</span>
      <span><strong>{fmtInt(data.counts.simsRunning)}</strong> with BRAIN</span>
      <span><strong>{fmtInt(data.counts.simsHeld)}</strong> held</span>
      <span><strong>{fmtInt(data.counts.done)}</strong> finished</span>
      <span><strong>{fmtInt(data.counts.failed)}</strong> failed</span>
      <div className="ml-auto flex flex-wrap gap-1">
        <Button size="sm" variant="outline" onClick={() => setView('requests')}><ListOrdered className="h-3.5 w-3.5" /> Requests</Button>
        <Button size="sm" variant="outline" onClick={() => setView('api')}><PlugZap className="h-3.5 w-3.5" /> API log</Button>
        <Button size="sm" variant="outline" onClick={() => setView('ai')}><Bot className="h-3.5 w-3.5" /> AI log</Button>
      </div>
    </Card>
    <div className="flex shrink-0 flex-wrap items-center gap-2">
      <Input className="min-w-40 max-w-sm" placeholder="Find a job" aria-label="Find a job" value={search} onChange={(e) => { setSearch(e.target.value); setLimit(60); }} />
      <NativeSelect className="w-auto" aria-label="Job status" value={filter} onChange={(e) => { setFilter(e.target.value); setLimit(60); }}>
        <option value="">All jobs</option><option value="active">Active or paused</option><option value="finished">Finished</option><option value="failed">Failed</option>
      </NativeSelect>
      {selected.length ? <>
        <Button size="sm" variant="outline" disabled={busy} title="Delete selected jobs" aria-label="Delete selected jobs" onClick={() => {
          if (question === 'bulk') void act(removeSelected, 'Selected jobs deleted.');
          else setQuestion('bulk');
        }}><Trash2 className="h-3.5 w-3.5" />{question === 'bulk' ? `Confirm ${selected.length}` : selected.length}</Button>
        <Button size="sm" variant="ghost" onClick={() => { setSelectedCards([]); setQuestion(null); }}>Clear selection</Button>
      </> : null}
      {data.sendsHeldUntil ? <SendHold until={data.sendsHeldUntil} onRelease={() => void act(() => api.queueReleaseSends())} /> : null}
    </div>
    {notice || error ? <Callout className="shrink-0 p-2" tone={error ? 'danger' : 'accent'}>{error ?? notice} <button type="button" className="underline" onClick={() => { setNotice(''); setError(null); }}>Dismiss</button></Callout> : null}
    <div className="min-h-0 flex-1 overflow-auto p-0.5">
      {!cards.length ? <Card className="p-3 text-sm text-lo">No jobs match.</Card> : null}
      <div className="grid gap-2">
        {[...groups].map(([workspace, scopes]) => {
          const shown = [...scopes].slice(0, Math.max(0, limit - scopesShown));
          scopesShown += shown.length;
          if (!shown.length) return null;
          return <Card key={workspace} flat className="grid gap-2 p-2">
            <h3 className="px-1 text-sm font-semibold text-hi">{workspace}</h3>
            <div className="grid auto-rows-min gap-2 lg:grid-cols-2 2xl:grid-cols-3">
              {shown.map(([scope, members]) => {
                const settled = members.filter((member) => !member.active).map((member) => member.key);
                return <Card flat key={scope} className="grid gap-1 p-2">
                  <div className="flex items-center gap-2">
                    <h4 className="min-w-0 flex-1 truncate text-xs font-semibold text-hi" title={scope}>{scope}</h4>
                    {settled.length ? <Button size="icon" className="h-7 w-7" variant="ghost" title="Select finished jobs in this scope" aria-label={`Select finished jobs for ${workspace} · ${scope}`} onClick={() => setSelectedCards((keys) => [...new Set([...keys, ...settled])])}><ListOrdered className="h-3.5 w-3.5" /></Button> : null}
                    <Button size="sm" variant="outline" onClick={() => setOpenGroup({ workspace, scope })}>Jobs</Button>
                  </div>
                  <p className="text-xs text-lo">{members.length} jobs · {members.length - settled.length} active or paused · {settled.length} settled</p>
                  <p className="truncate text-xs text-md" title={members[0].title}>{members[0].title}</p>
                </Card>;
              })}
            </div>
          </Card>;
        })}
      </div>
      {visibleCount > limit ? <Button className="mt-2" size="sm" variant="outline" onClick={() => setLimit((n) => n + 60)}>Show more jobs ({visibleCount - limit})</Button> : null}
    </div>
    {openGroup && !result ? <Drawer open wide title={`${openGroup.workspace} · ${openGroup.scope}`} onClose={() => setOpenGroup(null)}>
      <div className="grid min-w-0 gap-2">{(groups.get(openGroup.workspace)?.get(openGroup.scope) ?? []).map(renderCard)}</div>
    </Drawer> : null}
    {result ? <Drawer open title={result.title} subtitle="Job results" wide onClose={() => setResult(null)}>
      <QueueJobResults key={result.id} target={result} process={data.processes.find((p) => p.id === result.id)}
        task={tasks.find((t) => t.id === result.id)} onAlpha={(id) => { setResult(null); openAlpha(id); }} />
    </Drawer> : null}
    <Drawer open={view !== null} title={view === 'ai' ? 'AI activity' : view === 'api' ? 'BRAIN API activity' : 'BRAIN requests'} onClose={() => { setView(null); setSelectedJob(null); }}>
      {view === 'requests' ? <JobsList data={data} confirmAbandon={selectedJob} setConfirmAbandon={setSelectedJob}
        cancel={(id, _trial, abandon) => void act(() => abandon && id ? api.queueStopRunning([id]) : api.queueCancel(id, null, false))}
        retry={(ids) => void act(() => api.queueRetry(ids))} /> : null}
      {view === 'api' ? <div className="grid gap-3"><ApiHealth data={data} health={health} /><ApiLog mode="brain" /></div> : null}
      {view === 'ai' ? <ApiLog mode="ai" /> : null}
    </Drawer>
  </div>;
}

function JobsList({
  data,
  confirmAbandon,
  setConfirmAbandon,
  cancel,
  retry,
}: {
  data: QueueOverview;
  confirmAbandon: string | null;
  setConfirmAbandon: (id: string | null) => void;
  cancel: (jobId: string | null, trialId: string | null, abandon?: boolean) => void;
  retry: (jobIds?: string[]) => void;
}) {
  return (
    <div className="grid gap-3">
      <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-md">Each job is one request to BRAIN: one simulation, or a multi-simulation of up to ten sharing settings. A batch BRAIN refuses as a whole is split, so one bad expression never takes the others with it.</p>
        {data.counts.failed ? (
          <Button size="sm" variant="outline" onClick={() => retry()} title="Results BRAIN already has are read again at no cost; refused requests are sent again">
            <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" /> Retry {data.counts.failed} failed
          </Button>
        ) : null}
      </div>
      {data.jobs.length === 0 ? (
        <p className="text-sm text-lo">No jobs yet.</p>
      ) : (
        <ul className="grid gap-2">
          {data.jobs.map((j) => {
            const note = j.lastError ?? (j.notBefore > Date.now() ? `next look ${fmtTime(j.notBefore)}` : '');
            return (
              <li key={j.id} className="border border-border p-3">
                <div className="flex flex-wrap items-start justify-between gap-2">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <Badge variant={JOB_TONE[j.state] ?? 'neutral'}>{j.state}</Badge>
                      <span className="text-xs text-hi">
                        {j.simulations} simulation{j.simulations === 1 ? '' : 's'}
                      </span>
                      <span className="text-xs text-md">from {j.manual ? 'you' : 'a campaign'}</span>
                      <span className="font-data text-[11px] text-lo">{fmtTime(j.createdAt)}</span>
                    </div>
                    <p className="mt-1 break-all font-data text-[11px] text-md">{j.batch}</p>
                    {note ? <p className={cn('mt-1 break-words text-xs', j.lastError ? 'text-danger-ink' : 'text-md')}>{note}</p> : null}
                  </div>
                  <div className="flex flex-wrap items-center justify-end gap-1">
                    {j.state === 'failed' ? (
                      <Button size="sm" variant="ghost" onClick={() => retry([j.id])} aria-label="Retry this job">
                        <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" /> Retry
                      </Button>
                    ) : null}
                    {j.state === 'queued' ? (
                      <Button size="sm" variant="ghost" onClick={() => cancel(j.id, null)} aria-label="Cancel this job">
                        <X className="h-3.5 w-3.5" aria-hidden="true" /> Cancel
                      </Button>
                    ) : null}
                    {j.state === 'sent' || j.state === 'sending' || j.state === 'orphaned' ? (
                      confirmAbandon === j.id ? (
                        <span className="flex flex-wrap items-center justify-end gap-1">
                          <span className="text-[11px] text-gold-ink">Already charged; stop it?</span>
                          <Button size="sm" variant="danger" onClick={() => cancel(j.id, null, true)}>
                            Stop it
                          </Button>
                          <Button size="sm" variant="ghost" onClick={() => setConfirmAbandon(null)}>
                            Keep
                          </Button>
                        </span>
                      ) : (
                        <Button size="sm" variant="ghost" onClick={() => setConfirmAbandon(j.id)} aria-label="Stop this running job">
                          <Square className="h-3.5 w-3.5" aria-hidden="true" /> Stop
                        </Button>
                      )
                    ) : null}
                  </div>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

function ApiHealth({ data, health }: { data: QueueOverview; health: { calls: number; errors: number; limited: number; latency: number } }) {
  return (
    <div className="grid gap-3">
      <p className="text-xs text-md">Every call to BRAIN in the last hour, from this app and the command line.</p>
      <div className="grid grid-cols-2 gap-2 md:grid-cols-4">
        <StatTile label="Calls" value={fmtInt(health.calls)} />
        <StatTile label="Errors" value={fmtInt(health.errors)} tone={health.errors ? 'danger' : 'hi'} hint={health.calls ? `${((health.errors / health.calls) * 100).toFixed(1)}% of calls` : undefined} />
        <StatTile label="Rate limited" value={fmtInt(health.limited)} tone={health.limited ? 'fire' : 'hi'} hint="answered with 429; Pitwall waits as BRAIN asks" />
        <StatTile label="Mean latency" value={health.calls ? `${Math.round(health.latency / health.calls)} ms` : '—'} />
      </div>
      {data.api.length === 0 ? (
        <p className="text-sm text-lo">No calls to BRAIN in the last hour.</p>
      ) : (
        <div className="border border-border">
          <table className="w-full table-fixed border-collapse text-sm">
            <thead className="bg-s2">
              <tr>
                {['Endpoint', 'Calls', 'Errors', '429s', 'Latency'].map((h, i) => (
                  <th key={h} className={cn('border-b border-border px-3 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo', i ? 'w-20 sm:w-24' : '')}>
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {data.api.map((e) => (
                <tr key={`${e.method} ${e.pathTemplate}`} className="border-b border-border last:border-0">
                  <td className="break-all px-3 py-2 font-data text-xs text-hi">
                    {e.method} {e.pathTemplate}
                  </td>
                  <td className="px-3 py-2 font-data text-xs text-md">{fmtInt(e.calls)}</td>
                  <td className={cn('px-3 py-2 font-data text-xs', e.errors ? 'text-danger-ink' : 'text-md')}>{fmtInt(e.errors)}</td>
                  <td className={cn('px-3 py-2 font-data text-xs', e.rateLimited ? 'text-gold-ink' : 'text-md')}>{fmtInt(e.rateLimited)}</td>
                  <td className="px-3 py-2 font-data text-xs text-md">{Math.round(e.meanLatencyMs)} ms</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

/** New sends wait after running simulations were stopped: a countdown, and the choice not to wait. */
function SendHold({ until, onRelease }: { until: number; onRelease: () => void }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);
  const left = Math.max(0, Math.ceil((until - now) / 1000));
  if (!left) return null;
  return (
    <span className="flex flex-wrap items-center gap-2 border border-gold/50 px-2 py-1 text-gold-ink">
      New simulations wait {Math.floor(left / 60)}:{String(left % 60).padStart(2, '0')} so BRAIN frees the stopped slots
      <button type="button" className="underline underline-offset-2" onClick={onRelease}>
        Send now
      </button>
    </span>
  );
}
