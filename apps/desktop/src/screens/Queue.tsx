import { useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { Badge, Button, Callout, Checkbox, ErrorState, NativeSelect, PageHeaderExtra, Skeleton, StatTile, Tabs, cn } from '@pitwall/ui';
import { Activity, ArrowLeft, Bot, FlaskConical, Layers, LayoutTemplate, ListOrdered, PlugZap, RotateCcw, ShieldCheck, Sparkles, Square, Trash2, X, type LucideIcon } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type ManualTrial, type QueueOverview, type SimSource } from '../ipc';
import { fmtDuration, fmtInt } from '../lib/format';
import { useRemembered } from '../lib/useRemembered';
import { ConcurrencyChip } from '../components/Concurrency';
import { BudgetChip } from '../components/BudgetPanel';
import { PopOutButton } from '../components/FloatingView';
import { fmtTime } from './mission/shared';
import { SubmitReview } from './race/SubmitReview';
import { TrialRow } from './race/TrialRow';
import { ScreenGuide } from '../components/ScreenGuide';
import { useScreenActive } from '../lib/screenActive';
import { ApiLog } from '../components/ApiLog';

const JOB_TONE: Record<string, 'success' | 'danger' | 'gold' | 'accent' | 'neutral'> = {
  queued: 'gold',
  sending: 'accent',
  sent: 'accent',
  orphaned: 'danger',
  done: 'success',
  failed: 'danger',
  cancelled: 'neutral',
};

type Tab = 'now' | SimSource | 'jobs' | 'api';

/** Each place that simulates has its own tab: what it sent, with results. */
const SOURCES: { value: SimSource; label: string; icon: LucideIcon; from: string }[] = [
  { value: 'workbench', label: 'Workbench', icon: FlaskConical, from: 'what you simulate from the Workbench' },
  { value: 'invent', label: 'Invent', icon: Sparkles, from: 'ideas you sent from Invent' },
  { value: 'templates', label: 'Templates', icon: LayoutTemplate, from: 'template instances you simulated' },
  { value: 'superalpha', label: 'SuperAlphas', icon: Layers, from: 'SuperAlphas from the Workbench and the lab' },
  { value: 'campaign', label: 'Campaigns', icon: Bot, from: 'what missions, campaigns and the autopilot simulate' },
  { value: 'checks', label: 'Checks', icon: ShieldCheck, from: 'robustness checks and settings experiments' },
];

/**
 * Race Control. The overview shows only what is waiting or with BRAIN now, whatever started it;
 * each place that simulates (the Workbench, Invent, templates, SuperAlphas, campaigns, checks) has
 * its own tab with its recent results. Lists scroll inside their panel; the page does not.
 */
export function Queue() {
  const screenActive = useScreenActive();
  // What the app shows at the top right of every page (the music chip).
  const headerExtra = useContext(PageHeaderExtra);
  const [data, setData] = useState<QueueOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [reviewing, setReviewing] = useState<string | null>(null);
  const [confirmAbandon, setConfirmAbandon] = useState<string | null>(null);
  const [confirmStopAll, setConfirmStopAll] = useState(false);
  const [tab, setTab] = useRemembered<Tab>('queue.tab', 'now');

  const load = useCallback(() => {
    api
      .queueOverview()
      .then((d) => {
        setData(d);
        setError(null);
      })
      .catch((e) => setError(errorMessage(e)));
  }, []);
  const busy = data ? data.counts.simsQueued + data.counts.simsRunning > 0 : false;
  useEffect(() => {
    if (!screenActive) return;
    load();
    const id = setInterval(load, busy ? 1500 : 8000);
    return () => clearInterval(id);
  }, [load, busy, screenActive]);
  // Another screen may open a tab here (for example "follow it in Queue → Workbench").
  useEffect(() => {
    const go = (e: Event) => setTab((e as CustomEvent<Tab>).detail);
    window.addEventListener('pw:queue-tab', go);
    return () => window.removeEventListener('pw:queue-tab', go);
  }, [setTab]);

  /** Stops running simulations (the jobs named, or all): cancelled on BRAIN where it allows it, and new sends wait two minutes. */
  const stopRunning = (jobIds: string[]) =>
    api
      .queueStopRunning(jobIds)
      .then((r) => {
        setConfirmAbandon(null);
        setConfirmStopAll(false);
        setNotice(
          r.stopped
            ? `Stopped ${fmtInt(r.stopped)} running job${r.stopped === 1 ? '' : 's'}${r.cancelledOnBrain === r.stopped ? '; BRAIN cancelled them' : r.cancelledOnBrain ? `; BRAIN cancelled ${fmtInt(r.cancelledOnBrain)}, the others may still finish there` : '; BRAIN may still finish them (their results are not read)'}. New simulations wait two minutes so BRAIN frees the slots.`
            : 'Nothing was running.',
        );
        load();
      })
      .catch((e) => setNotice(errorMessage(e)));

  const cancel = (jobId: string | null, trialId: string | null, abandon = false) =>
    abandon && jobId
      ? stopRunning([jobId])
      : api
          .queueCancel(jobId, trialId, abandon)
          .then(() => {
            setConfirmAbandon(null);
            setNotice('Cancelled before it reached BRAIN; no simulation was spent.');
            load();
          })
          .catch((e) => setNotice(errorMessage(e)));

  /** Many at once: the ticked ones, or every waiting one from a source (or from everywhere but campaigns). */
  const cancelMany = (source: SimSource | null, trialIds: string[]) =>
    api
      .queueCancelMany(source, trialIds)
      .then((n) => {
        setNotice(n ? `Cancelled ${fmtInt(n)} simulation${n === 1 ? '' : 's'} before ${n === 1 ? 'it' : 'they'} reached BRAIN; nothing was spent.` : 'Nothing was waiting to cancel (what is with BRAIN already finishes).');
        load();
      })
      .catch((e) => setNotice(errorMessage(e)));

  const retry = (jobIds?: string[]) =>
    api
      .queueRetry(jobIds)
      .then((r) => {
        const parts = [r.reread ? `${r.reread} result(s) BRAIN already has will be read again (no new simulations)` : '', r.resent ? `${r.resent} refused simulation(s) will be sent again with fixed settings` : ''].filter(Boolean);
        setNotice(r.jobs ? `${parts.join('; ')}.` : 'Nothing failed to retry.');
        load();
      })
      .catch((e) => setNotice(errorMessage(e)));

  const health = useMemo(
    () =>
      (data?.api ?? []).reduce(
        (a, e) => ({ calls: a.calls + e.calls, errors: a.errors + e.errors, limited: a.limited + e.rateLimited, latency: a.latency + e.meanLatencyMs * e.calls }),
        { calls: 0, errors: 0, limited: 0, latency: 0 },
      ),
    [data],
  );

  if (error && !data) return <ErrorState title="Could not load the queue" body={error} onRetry={load} />;
  if (!data) return <Skeleton className="h-96" />;

  const q = data.quota;
  const used = q.limit !== null && q.remaining !== null ? q.limit - q.remaining : null;
  const count = (s: SimSource) => data.sources.find((x) => x.source === s);
  const failedJobs = data.jobs.filter((j) => j.state === 'failed' || j.state === 'orphaned').length;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex min-w-0 flex-wrap items-end justify-between gap-3">
        <div className="min-w-0">
          <h1 className="font-display text-3xl font-extrabold uppercase leading-none text-hi">Queue</h1>
          <p className="mt-1 truncate font-body text-[11px] uppercase tracking-widest text-lo">What is waiting and with BRAIN · each source's results in its own tab · the quota</p>
        </div>
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <span className="text-[11px] text-lo">Runner: {data.runner.message || 'idle'}</span>
          <ConcurrencyChip />
          <BudgetChip />
          <PopOutButton id="queue" title="Queue" />
          {headerExtra}
        </div>
      </div>
      <ScreenGuide id="queue" steps={['Now: everything waiting or with BRAIN, whatever started it', 'Each place that simulates has its own tab of results', 'How many run at once is one setting (Settings → Simulation)']} />
      {notice ? (
        <Callout tone="accent">
          <span className="flex items-center justify-between gap-3">
            {notice}
            <button type="button" className="text-xs underline" onClick={() => setNotice(null)}>
              dismiss
            </button>
          </span>
        </Callout>
      ) : null}

      <div className="grid grid-cols-2 gap-2 md:grid-cols-5">
        <StatTile label="Waiting" value={fmtInt(data.counts.simsQueued)} hint={data.counts.simsHeld ? `${fmtInt(data.counts.simsHeld)} held by paused campaigns` : 'simulations not sent yet'} tone={data.counts.simsQueued ? 'fire' : 'hi'} />
        <StatTile label="With BRAIN" value={fmtInt(data.counts.simsRunning)} hint={`${data.concurrency.inFlight} of ${data.concurrency.effective} requests at once`} tone="accent" />
        <StatTile label="Jobs done" value={fmtInt(data.counts.done)} />
        <StatTile label="Jobs failed" value={fmtInt(data.counts.failed)} tone={data.counts.failed ? 'danger' : 'hi'} />
        <StatTile
          label="Quota left"
          value={q.remaining === null ? '—' : fmtInt(q.remaining)}
          hint={q.limit !== null ? `of ${fmtInt(q.limit)}${q.resetsInSecs ? ` · resets in ${fmtDuration(q.resetsInSecs)}` : ''}${used !== null && q.reserveFloor ? ` · ${fmtInt(q.reserveFloor)} kept for you` : ''}` : 'reported with the first simulation'}
          tone={q.remaining !== null && q.reserveFloor !== null && q.remaining <= q.reserveFloor ? 'fire' : 'hi'}
        />
      </div>

      {data.counts.simsRunning || data.sendsHeldUntil ? (
        <div className="flex shrink-0 flex-wrap items-center gap-2 text-xs">
          {data.sendsHeldUntil ? <SendHold until={data.sendsHeldUntil} onRelease={() => api.queueReleaseSends().then(load).catch((e) => setNotice(errorMessage(e)))} /> : null}
          {data.counts.simsRunning ? (
            confirmStopAll ? (
              <span className="ml-auto flex flex-wrap items-center gap-2">
                <span className="text-gold-ink">Stop all {fmtInt(data.counts.simsRunning)} running? They are already charged; BRAIN is asked to cancel them.</span>
                <Button size="sm" variant="danger" onClick={() => stopRunning([])}>
                  <Square className="h-3.5 w-3.5" aria-hidden="true" /> Stop them
                </Button>
                <Button size="sm" variant="ghost" onClick={() => setConfirmStopAll(false)}>Keep running</Button>
              </span>
            ) : (
              <Button className="ml-auto" size="sm" variant="outline" onClick={() => setConfirmStopAll(true)} title="Stop what BRAIN is running now; new simulations then wait two minutes">
                <Square className="h-3.5 w-3.5" aria-hidden="true" /> Stop running ({fmtInt(data.counts.simsRunning)})
              </Button>
            )
          ) : null}
        </div>
      ) : null}

      <Tabs<Tab>
        label="Queue"
        value={tab}
        onChange={(t) => {
          setReviewing(null);
          setTab(t);
        }}
        tabs={[
          { value: 'now', label: 'Now', icon: Activity, badge: <Badge variant={data.active.length ? 'accent' : 'neutral'}>{data.active.length}</Badge> },
          ...SOURCES.map((s) => {
            const c = count(s.value);
            return { value: s.value as Tab, label: s.label, icon: s.icon, badge: c ? <Badge variant={c.active ? 'accent' : c.failed ? 'danger' : 'neutral'}>{c.active || c.done + c.failed}</Badge> : undefined };
          }),
          { value: 'jobs', label: 'Jobs', icon: ListOrdered, badge: failedJobs ? <Badge variant="danger">{failedJobs}</Badge> : undefined },
          { value: 'api', label: 'API', icon: PlugZap, badge: health.errors || health.limited ? <Badge variant="gold">{health.errors + health.limited}</Badge> : undefined },
        ]}
      />

      <section className="min-h-0 flex-1 overflow-y-auto border border-border bg-s1 p-4" aria-label="Queue contents">
        {reviewing ? (
          <div className="grid gap-3">
            <Button size="sm" variant="ghost" className="justify-self-start" onClick={() => setReviewing(null)}>
              <ArrowLeft className="h-4 w-4" aria-hidden="true" /> Back to the list
            </Button>
            <SubmitReview alphaId={reviewing} onClose={() => setReviewing(null)} onSubmitted={load} />
          </div>
        ) : tab === 'now' ? (
          <NowList trials={data.active} onCancel={(id) => cancel(null, id)} onCancelMany={cancelMany} />
        ) : tab === 'jobs' ? (
          <JobsList data={data} confirmAbandon={confirmAbandon} setConfirmAbandon={setConfirmAbandon} cancel={cancel} retry={retry} />
        ) : tab === 'api' ? (
          <ApiTab data={data} health={health} />
        ) : (
          <SourceList key={tab} source={tab} onReview={setReviewing} onCancel={(id) => cancel(null, id)} onCancelAll={() => cancelMany(tab, [])} refreshKey={data.counts.done + data.counts.failed + data.counts.simsQueued} />
        )}
      </section>
    </div>
  );
}

export const SOURCE_LABEL: Record<SimSource, string> = { workbench: 'Workbench', invent: 'Invent', templates: 'Template', superalpha: 'SuperAlpha', campaign: 'Campaign', checks: 'Check', import: 'Imported' };

/** Everything waiting or with BRAIN now, whatever started it; waiting ones can be ticked and cancelled together. */
function NowList({ trials, onCancel, onCancelMany }: { trials: ManualTrial[]; onCancel: (trialId: string) => void; onCancelMany: (source: SimSource | null, trialIds: string[]) => void }) {
  const [ticked, setTicked] = useState<Set<string>>(new Set());
  const [confirm, setConfirm] = useState(false);
  if (!trials.length) return <p className="text-sm text-md">Nothing is waiting or with BRAIN. Results stay in each source's tab: Workbench, Invent, Templates, SuperAlphas, Campaigns, Checks.</p>;
  const running = trials.filter((t) => t.state === 'running');
  const waiting = trials.filter((t) => t.state !== 'running');
  // Campaigns' simulations are paused or stopped with their campaign (Mission Control).
  const cancellable = waiting.filter((t) => t.state === 'queued' && (t.source ?? 'workbench') !== 'campaign');
  const tickedNow = cancellable.filter((t) => ticked.has(t.id)).map((t) => t.id);
  const toggle = (id: string, on: boolean) =>
    setTicked((x) => {
      const next = new Set(x);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  const block = (title: string, list: ManualTrial[], actions?: ReactNode) =>
    list.length ? (
      <div className="grid gap-1.5">
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
          <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">
            {title} · {list.length}
          </p>
          {actions}
        </div>
        <ul className="grid gap-1.5">
          {list.map((t) => {
            const canCancel = t.state === 'queued' && (t.source ?? 'workbench') !== 'campaign';
            return (
              <li key={t.id} className={cn('flex min-w-0 items-center gap-2 border px-3 py-1.5', ticked.has(t.id) && canCancel ? 'border-danger/50' : 'border-border')}>
                {canCancel ? <Checkbox className="min-h-0" label="" aria-label={`Tick ${t.expression}`} checked={ticked.has(t.id)} onChange={(e) => toggle(t.id, e.target.checked)} /> : null}
                <Badge variant={t.state === 'running' ? 'accent' : 'gold'}>{t.state === 'running' ? 'with BRAIN' : 'waiting'}</Badge>
                <Badge variant="neutral">{SOURCE_LABEL[t.source ?? 'workbench']}</Badge>
                <code className="min-w-0 flex-1 truncate font-data text-xs text-hi" title={t.expression}>
                  {t.kind === 'SUPER' ? t.expression.replace('\n', ' · ') : t.expression}
                </code>
                <span className="hidden shrink-0 font-data text-[10px] text-lo md:inline">
                  {t.campaign ?? t.label ?? ''} {t.settings?.region ? `· ${t.settings.region} D${t.settings.delay} ${t.settings.universe}` : ''}
                </span>
                {canCancel ? (
                  <Button size="sm" variant="ghost" onClick={() => onCancel(t.id)} aria-label="Cancel this simulation">
                    <X className="h-3.5 w-3.5" aria-hidden="true" />
                  </Button>
                ) : null}
              </li>
            );
          })}
        </ul>
      </div>
    ) : null;
  const actions = cancellable.length ? (
    <span className="flex flex-wrap items-center gap-1.5">
      <Button size="sm" variant="ghost" onClick={() => setTicked(tickedNow.length === cancellable.length ? new Set() : new Set(cancellable.map((t) => t.id)))}>
        {tickedNow.length === cancellable.length ? 'Tick none' : 'Tick all'}
      </Button>
      {tickedNow.length ? (
        <Button
          size="sm"
          variant="outline"
          onClick={() => {
            onCancelMany(null, tickedNow);
            setTicked(new Set());
          }}
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" /> Cancel {tickedNow.length} ticked
        </Button>
      ) : null}
      {confirm ? (
        <span className="flex items-center gap-1">
          <span className="text-[11px] text-gold-ink">Cancel all {cancellable.length} waiting?</span>
          <Button
            size="sm"
            variant="danger"
            onClick={() => {
              onCancelMany(null, []);
              setConfirm(false);
              setTicked(new Set());
            }}
          >
            Cancel them
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>
            Keep
          </Button>
        </span>
      ) : (
        <Button size="sm" variant="outline" onClick={() => setConfirm(true)} title="Every waiting simulation except campaigns' (pause or stop those in Mission Control); nothing with BRAIN is touched">
          <X className="h-3.5 w-3.5" aria-hidden="true" /> Cancel all waiting
        </Button>
      )}
    </span>
  ) : null;
  return (
    <div className="grid gap-4">
      {block('Waiting for a slot', waiting, actions)}
      {block('With BRAIN', running)}
    </div>
  );
}

/** One source's recent simulations, with their results. */
/** A finished result with no potential: terminal, under the bars (Sharpe ≥ 1.25, fitness ≥ 1,
 * turnover 1–70%, a drawdown below its returns), and not a live alpha. */
function hasNoPotential(t: ManualTrial): boolean {
  if (['planned', 'queued', 'running'].includes(t.state) || t.status === 'ACTIVE') return false;
  const passes = t.sharpe != null && t.sharpe >= 1.25 && t.fitness != null && t.fitness >= 1 && t.turnover != null && t.turnover >= 0.01 && t.turnover <= 0.7 && t.returns != null && t.drawdown != null && Math.abs(t.drawdown) < t.returns;
  return !passes;
}

function SourceList({ source, onReview, onCancel, onCancelAll, refreshKey }: { source: SimSource; onReview: (alphaId: string) => void; onCancel: (trialId: string) => void; onCancelAll: () => void; refreshKey: number }) {
  const [trials, setTrials] = useState<ManualTrial[] | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [filter, setFilter] = useRemembered(`queue.filter.${source}`, '');
  const reload = useCallback(() => {
    api.queueTrials(source, 300).then(setTrials).catch(() => setTrials([]));
  }, [source]);
  useEffect(reload, [reload, refreshKey]);
  const clearNoPotential = async () => {
    setClearing(true);
    try {
      const n = await api.queueDismissNoPotential(source);
      setConfirmClear(false);
      reload();
      toast.success(n ? `Cleared ${fmtInt(n)} result(s) with no potential from view (the ledger keeps them).` : 'Nothing with no potential to clear here.');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setClearing(false);
    }
  };
  const meta = SOURCES.find((s) => s.value === source);
  if (!trials) return <Skeleton className="h-40" />;
  const noPotential = trials.filter(hasNoPotential).length;
  const shown = trials.filter((t) => !filter || t.state === filter || (filter === 'unsubmitted' && t.state === 'done' && t.status !== 'ACTIVE') || (filter === 'active' && (t.state === 'queued' || t.state === 'running')));
  const waiting = source === 'campaign' ? 0 : trials.filter((t) => t.state === 'queued').length;
  return (
    <div className="grid gap-3">
      <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
        <p className="min-w-0 text-xs text-md">
          {meta?.from ?? 'Simulations'}: {trials.length} recent, newest first. Results also go to the ledger and count toward each family.
        </p>
        {waiting ? (
          confirm ? (
            <span className="flex items-center gap-1">
              <span className="text-[11px] text-gold-ink">Cancel all {waiting} waiting from here?</span>
              <Button
                size="sm"
                variant="danger"
                onClick={() => {
                  onCancelAll();
                  setConfirm(false);
                }}
              >
                Cancel them
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setConfirm(false)}>
                Keep
              </Button>
            </span>
          ) : (
            <Button size="sm" variant="outline" onClick={() => setConfirm(true)} title="Nothing with BRAIN is touched">
              <X className="h-3.5 w-3.5" aria-hidden="true" /> Cancel {waiting} waiting
            </Button>
          )
        ) : null}
        {noPotential ? (
          confirmClear ? (
            <span className="flex items-center gap-1">
              <span className="text-[11px] text-gold-ink">Clear {noPotential} with no potential from view?</span>
              <Button size="sm" variant="danger" loading={clearing} onClick={clearNoPotential}>Clear them</Button>
              <Button size="sm" variant="ghost" onClick={() => setConfirmClear(false)}>Keep</Button>
            </span>
          ) : (
            <Button size="sm" variant="outline" onClick={() => setConfirmClear(true)} title="Removes from this view every finished result that showed no potential (under the bars, not a live alpha), whatever its status. The research ledger keeps them; this only tidies the list.">
              <Trash2 className="h-3.5 w-3.5" aria-hidden="true" /> Clear {noPotential} with no potential
            </Button>
          )
        ) : null}
        <NativeSelect className="min-h-8 w-auto py-0.5 text-xs" value={filter} onChange={(e) => setFilter(e.target.value)} aria-label="Show">
          <option value="">All</option>
          <option value="active">Waiting or with BRAIN</option>
          <option value="done">Done</option>
          <option value="unsubmitted">Done, not submitted</option>
          <option value="failed">Failed</option>
          <option value="cancelled">Cancelled</option>
        </NativeSelect>
      </div>
      {shown.length === 0 ? (
        <p className="text-sm text-lo">{trials.length ? 'Nothing matches.' : 'Nothing simulated from here yet.'}</p>
      ) : (
        <ul className="grid gap-2">
          {shown.map((t) => (
            <TrialRow key={t.id} trial={t} onReview={t.alphaId ? () => onReview(t.alphaId as string) : undefined} onCancel={source !== 'campaign' ? () => onCancel(t.id) : undefined} />
          ))}
        </ul>
      )}
    </div>
  );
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

/** The API tab: health (rates, errors, latency by endpoint) or the log of every call and its answer. */
function ApiTab({ data, health }: { data: QueueOverview; health: { calls: number; errors: number; limited: number; latency: number } }) {
  const [view, setView] = useRemembered<'health' | 'log'>('queue.api.view', 'health');
  return (
    <div className="grid gap-3">
      <div className="flex gap-1" role="group" aria-label="API view">
        <Button size="sm" variant={view === 'health' ? 'accent' : 'ghost'} onClick={() => setView('health')}>Health</Button>
        <Button size="sm" variant={view === 'log' ? 'accent' : 'ghost'} onClick={() => setView('log')}>Log: BRAIN and AI responses</Button>
      </div>
      {view === 'health' ? <ApiHealth data={data} health={health} /> : <ApiLog />}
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
