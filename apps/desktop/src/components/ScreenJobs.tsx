import { useCallback, useEffect, useRef, useState } from 'react';
import { Badge, Button, Card } from '@pitwall/ui';
import { ListOrdered } from 'lucide-react';
import { api, errorMessage, type SimulationProcess, type Task } from '../ipc';
import { openAlpha, openWorkspace } from '../lib/intent';
import { useScreenActive } from '../lib/screenActive';
import { JobRow } from '../screens/data/Jobs';
import { fmtTime } from '../screens/mission/shared';
import { QueueJobResults, titleCaseJob } from '../screens/queue/JobResults';
import { Drawer } from './Drawer';
import { SimulationJobActions, simulationJobStatus } from './SimulationJobActions';

export type JobScreen = 'alpha' | 'invent' | 'ladder' | 'templates' | 'super' | 'python' | 'decorrelate' | 'china-lab' | 'repair' | 'data' | 'alphas' | 'portfolio' | 'home';

const LABEL_ORIGINS: [RegExp, JobScreen][] = [
  [/^(?:ladder rung \d+\b|pilot ladder ·)/i, 'ladder'],
  [/^(?:decorrelate|turnover|drawdown) ·/i, 'decorrelate'],
  [/^python(?::| alpha\b)/i, 'python'],
  [/^china lab ·/i, 'china-lab'],
  [/^repair(?: sign control)? ·/i, 'repair'],
  [/^first simulation$/i, 'home'],
  [/^transfer \S+ →/i, 'data'],
];

export function processOnScreen(process: SimulationProcess, screen: JobScreen): boolean {
  if (process.campaignId) return false;
  const named = LABEL_ORIGINS.find(([pattern]) => pattern.test(process.label?.trim() ?? ''))?.[1];
  if (named) return named === screen;
  switch (process.source) {
    case 'invent': return screen === 'invent';
    case 'templates': return screen === 'templates';
    case 'superalpha': return screen === 'super';
    case 'import': return screen === 'data';
    case 'checks': return screen === 'alphas';
    case 'workbench': return screen === 'alpha';
    default: return false;
  }
}

function taskOnScreen(task: Task, screen: JobScreen): boolean {
  const data = task.kind === 'sync.access' || task.kind === 'sync.catalog';
  const alphas = ['sync.alphas', 'sync.pnl', 'sync.keeper-correlations'].includes(task.kind);
  const portfolio = task.kind === 'sync.account';
  if (screen === 'data') return data || task.kind === 'sync.pnl' || task.kind === 'sync.alphas';
  if (screen === 'alphas') return alphas;
  if (screen === 'portfolio') return portfolio || task.kind === 'sync.pnl' || task.kind === 'sync.alphas';
  if (screen === 'home') return data || alphas || portfolio;
  return false;
}

const activeTask = (task: Task) => ['queued', 'waiting', 'running', 'paused'].includes(task.state);
const activeProcess = (process: SimulationProcess) => !process.processStopped && Boolean(process.waiting || process.running);

/** Read and control the same persistent jobs as Queue, while staying in the originating screen. */
export function ScreenJobs({ screen, label = 'Jobs', openRequest }: { screen: JobScreen; label?: string; openRequest?: number }) {
  const active = useScreenActive();
  const [open, setOpen] = useState(false);
  const [data, setData] = useState<{ processes: SimulationProcess[]; tasks: Task[] } | null>(null);
  const [target, setTarget] = useState<{ id: string; task: boolean; title: string } | null>(null);
  const [error, setError] = useState('');
  const [actionError, setActionError] = useState('');
  const [busy, setBusy] = useState(false);
  const [limit, setLimit] = useState(20);
  const request = useRef(0);
  useEffect(() => {
    if (!openRequest) return;
    setActionError('');
    setTarget(null);
    setOpen(true);
  }, [openRequest]);
  const refresh = useCallback(async () => {
    const revision = ++request.current;
    try {
      const [queue, tasks] = await Promise.all([
        api.queueOverview(true),
        ['data', 'alphas', 'portfolio', 'home'].includes(screen) ? api.tasks([]) : Promise.resolve([]),
      ]);
      if (revision !== request.current) return;
      setData({ processes: queue.processes.filter((p) => processOnScreen(p, screen)), tasks: tasks.filter((t) => taskOnScreen(t, screen)) });
      setError('');
    } catch (e) {
      if (revision === request.current) setError(errorMessage(e));
    }
  }, [screen]);

  useEffect(() => {
    if (!open || !active || busy) return;
    let live = true;
    let timer: number | undefined;
    async function poll() {
      await refresh();
      if (live) timer = window.setTimeout(poll, 3000);
    }
    void poll();
    return () => {
      live = false;
      if (timer !== undefined) window.clearTimeout(timer);
      request.current++;
    };
  }, [open, active, busy, refresh]);

  async function act(action: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true);
    setActionError('');
    try { await action(); }
    catch (e) { setActionError(errorMessage(e)); }
    finally { setBusy(false); }
  }

  const rows = [
    ...(data?.processes.map((process) => ({
      id: process.id, title: titleCaseJob(process.label || label), process, task: undefined,
      active: activeProcess(process), createdAt: process.createdAt ?? 0,
    })) ?? []),
    ...(data?.tasks.map((task) => ({
      id: task.id, title: titleCaseJob(task.title), process: undefined, task,
      active: activeTask(task), createdAt: task.createdAt,
    })) ?? []),
  ].sort((a, b) => Number(b.active) - Number(a.active) || b.createdAt - a.createdAt || a.id.localeCompare(b.id));
  const selected = target ? rows.find((r) => r.id === target.id && Boolean(r.task) === target.task) : undefined;

  return <>
    <Button size="sm" variant="outline" onClick={() => { setTarget(null); setActionError(''); setOpen(true); }}><ListOrdered className="h-3.5 w-3.5" /> {label}</Button>
    <Drawer open={open} title={target?.title ?? label} onClose={() => setOpen(false)}>
      {actionError || error ? <p role="alert" className="mb-2 text-xs text-danger-ink">{actionError || error}</p> : null}
      {target ? <>
        <Button size="sm" variant="outline" className="mb-2" onClick={() => setTarget(null)}>Back to jobs</Button>
        {selected ? <QueueJobResults key={target.id} target={target} process={selected.process} task={selected.task}
          onAlpha={(id) => { setOpen(false); openAlpha(id); }} onRepair={(id) => { setOpen(false); openWorkspace('repair', id); }} /> : <p className="text-xs text-lo">This job is no longer listed.</p>}
      </> : <div className="grid gap-2">
        {!rows.length ? <p className="text-sm text-lo">{data ? 'No jobs for this screen.' : error ? '' : 'Loading jobs…'}</p> : null}
        {rows.slice(0, limit).map(({ id, title, process, task, createdAt }) =>
          <Card flat key={id} className="min-w-0 p-3">
            {task ? <JobRow task={task} busy={busy} onAction={(key, action) => void act(() => api.taskAction(key, action))}
              onResults={() => setTarget({ id, title, task: true })} /> : process ? <>
              <div className="flex items-start justify-between gap-2">
                <h3 className="min-w-0 break-words text-sm font-semibold" title={title}>{title}</h3>
                <Badge variant={process.processStopped ? 'neutral' : activeProcess(process) ? 'accent' : 'neutral'}>{simulationJobStatus(process)}</Badge>
              </div>
              <p className="text-xs text-lo">{[process.scope, createdAt ? fmtTime(createdAt) : null].filter(Boolean).join(' · ')}</p>
              <p className="text-xs text-lo">{process.waiting} waiting · {process.running} with BRAIN · {process.done} finished{process.failed ? ` · ${process.failed} failed` : ''}</p>
              <div className="mt-2 flex flex-wrap gap-1">
                <Button size="sm" variant="outline" onClick={() => setTarget({ id, title, task: false })}>Results</Button>
                <SimulationJobActions process={process} busy={busy} onAction={act} />
              </div>
            </> : null}
          </Card>
        )}
        {limit < rows.length ? <Button size="sm" variant="outline" onClick={() => setLimit((n) => n + 20)}>Show more jobs</Button> : null}
      </div>}
    </Drawer>
  </>;
}
