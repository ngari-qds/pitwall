import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Callout, Card, ErrorState, PageHeader, SkeletonBox, cn } from '@pitwall/ui';
import { ArrowRight, Rocket } from 'lucide-react';
import { api, type ActiveSession, type HomeSummary, type ManualTrial, type OnboardingState, type QueueOverview, type ResearchOverview, type StrategyOverview } from '../ipc';
import { fmtAgo, fmtInt } from '../lib/format';
import { openAlpha, openData, openMissions, openQueue, openSettings } from '../lib/intent';
import { useNow } from '../lib/useSession';
import type { Screen } from '../components/AppBar';
import { SOURCE_LABEL, processTitle } from './Queue';
import { pyramidStatus } from './portfolio/PyramidsTab';
import { StartPanel } from './home/StartPanel';
import { Welcome } from './home/Welcome';
import { useScreenActive } from '../lib/screenActive';

const today = new Intl.DateTimeFormat('en-GB', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
const two = (x: number | null | undefined) => (x == null || !Number.isFinite(x) ? '—' : x.toFixed(2));

/**
 * Pit Wall: the day at a glance, on one screen. Where to start (what Pitwall needs, and the button
 * that gets the autopilot going), what is with BRAIN now and the latest results, and this
 * quarter's pyramids and Genius figures. Every figure opens the place that holds its detail.
 */
export function Home({ session, summary, error, onRetry, onNavigate }: { session: ActiveSession; summary: HomeSummary | undefined; error: string | null; onRetry: () => void; onNavigate: (s: Screen) => void }) {
  const now = useNow();
  const [onboarding, setOnboarding] = useState<OnboardingState | null>(null);
  useEffect(() => {
    api
      .onboardingState()
      .then(setOnboarding)
      .catch(() => setOnboarding({ done: true }));
  }, []);
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader
        title="Pit Wall"
        subtitle={today.format(now)}
        actions={
          <>
            <Button variant="outline" onClick={() => onNavigate('missions')}>
              <Rocket className="h-4 w-4" aria-hidden="true" /> Mission Control
            </Button>
            <Button variant="accent" onClick={() => onNavigate('workbench')}>
              Workbench <ArrowRight className="h-4 w-4" aria-hidden="true" />
            </Button>
          </>
        }
      />
      {error ? <ErrorState title="Could not read the local database" body={error} onRetry={onRetry} /> : null}
      {!session.persistent ? (
        <Callout tone="gold" title="No credential store" className="shrink-0">
          This system has no usable OS keychain (on Linux, a Secret Service such as GNOME Keyring or KWallet), so the session cannot be kept after Pitwall closes. Nothing was written to disk.
        </Callout>
      ) : null}
      {onboarding && !onboarding.done ? (
        <div className="min-h-0 flex-1 overflow-y-auto">
          <Welcome
            onNavigate={onNavigate}
            onDone={() => {
              setOnboarding({ done: true });
              onRetry();
            }}
          />
        </div>
      ) : (
        <Dashboard summary={summary} now={now} onNavigate={onNavigate} />
      )}
    </div>
  );
}

function Tile({ label, value, hint, tone = 'hi', onClick }: { label: string; value: string; hint: string; tone?: 'hi' | 'accent' | 'danger' | 'success'; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className="ah-focus-ring min-w-0 border border-border bg-s1 px-3 py-2 text-left shadow-card transition-colors hover:border-border-hi" title={hint}>
      <p className="truncate font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{label}</p>
      <p className={cn('font-data text-xl leading-tight', { hi: 'text-hi', accent: 'text-accent-ink', danger: 'text-danger-ink', success: 'text-success-ink' }[tone])}>{value}</p>
      <p className="truncate text-[11px] text-lo">{hint}</p>
    </button>
  );
}

function Dashboard({ summary, now, onNavigate }: { summary: HomeSummary | undefined; now: number; onNavigate: (s: Screen) => void }) {
  const screenActive = useScreenActive();
  const [queue, setQueue] = useState<QueueOverview | null>(null);
  const [recent, setRecent] = useState<ManualTrial[]>([]);
  const [research, setResearch] = useState<ResearchOverview | null>(null);
  const [strategy, setStrategy] = useState<StrategyOverview | null>(null);

  const loadQueue = useCallback(() => {
    api.queueOverview(true).then(setQueue).catch(() => undefined);
    api
      .queueTrials(null, 30)
      .then((t) => setRecent(t.filter((x) => x.state === 'done' || x.state === 'failed').slice(0, 8)))
      .catch(() => undefined);
  }, []);
  const queueBusy = queue?.processes.some((process) => process.running > 0 || (process.waiting > 0 && !process.processPaused)) ?? false;
  useEffect(() => {
    if (!screenActive) return;
    loadQueue();
    const id = setInterval(loadQueue, queueBusy ? 4000 : 15000);
    return () => clearInterval(id);
  }, [loadQueue, queueBusy, screenActive]);
  useEffect(() => {
    if (!screenActive) return;
    const load = () => api.researchOverview().then(setResearch).catch(() => undefined);
    load();
    const id = setInterval(load, 15000);
    return () => clearInterval(id);
  }, [screenActive]);
  useEffect(() => {
    api.strategyOverview().then(setStrategy).catch(() => undefined);
  }, []);

  const c = queue?.concurrency;
  return (
    <>
      <section className="grid shrink-0 grid-cols-3 gap-2 lg:grid-cols-6" aria-label="Today at a glance">
        {summary ? (
          <>
            <Tile
              label="Sims left today"
              value={summary.quota ? fmtInt(summary.quota.remaining) : '—'}
              tone="accent"
              hint={summary.quota ? `${summary.quota.limit ? `of ${fmtInt(summary.quota.limit)} · ` : ''}reported ${fmtAgo(summary.quota.reportedAt, now)}` : 'known after the first simulation'}
              onClick={() => openQueue('api')}
            />
            <Tile
              label="BRAIN slots"
              value={c ? `${c.inFlight}/${c.effective}` : '—'}
              tone={c && c.effective < c.limit ? 'danger' : 'hi'}
              hint={c ? (c.effective < c.limit ? `held below ${c.limit} after BRAIN said full` : `your setting ${c.limit} of 8 · ${c.lanes} campaign(s) at once`) : 'requests with BRAIN now'}
              onClick={() => openSettings('simulation')}
            />
            <Tile
              label="Queued"
              value={fmtInt(summary.queue.simsQueued)}
              tone={summary.queue.orphaned ? 'danger' : 'hi'}
              hint={summary.queue.orphaned ? `${summary.queue.orphaned} interrupted send(s) being checked` : summary.queue.simsHeld ? `${fmtInt(summary.queue.simsHeld)} held by paused campaigns` : summary.queue.simsRunning ? `${fmtInt(summary.queue.simsRunning)} running at BRAIN` : 'nothing waiting'}
              onClick={() => openQueue('now')}
            />
            <Tile label="To review" value={research ? fmtInt(research.review) : '—'} tone={research?.review ? 'success' : 'hi'} hint="shortlisted candidates waiting for you" onClick={() => openMissions('review')} />
            <Tile
              label="Alphas mirrored"
              value={fmtInt(summary.alphas)}
              hint={summary.alphasSyncedUntil ? `${fmtInt(summary.pnl.withSeries)} with daily PnL · synced ${fmtAgo(Date.parse(summary.alphasSyncedUntil), now)}` : 'not synced yet'}
              onClick={() => onNavigate('alphas')}
            />
            <Tile label="Hypotheses" value={fmtInt(summary.hypotheses.active)} hint={`active of ${fmtInt(summary.hypotheses.total)}`} onClick={() => onNavigate('research')} />
          </>
        ) : (
          Array.from({ length: 6 }, (_, i) => <SkeletonBox key={i} className="h-[68px]" />)
        )}
      </section>
      {summary ? <section aria-label="Research readiness" className="grid shrink-0 grid-cols-2 gap-2 lg:grid-cols-4">
        <Tile label="Catalog" value={fmtInt(summary.catalog.fields)} hint={`${fmtInt(summary.catalog.operators)} operators · ${summary.catalog.lastSync ? fmtAgo(summary.catalog.lastSync, now) : 'sync needed'}`} onClick={() => openData('scopes')} />
        <Tile label="Missing daily PnL" value={fmtInt(Math.max(0, summary.pnl.alphas - summary.pnl.withSeries))} hint={`of ${fmtInt(summary.pnl.alphas)} mirrored alphas`} onClick={() => openData('overview')} />
        <Tile label="Settled jobs" value={queue ? fmtInt(queue.processes.filter((p) => !p.running && !p.waiting).length) : '—'} hint="Completed, failed and stopped jobs" onClick={() => openQueue('now')} />
        <Tile label="Simulation failures" value={fmtInt(summary.queue.failed)} tone={summary.queue.failed ? 'danger' : 'hi'} hint={`${fmtInt(summary.queue.done)} completed requests`} onClick={() => openQueue('requests')} />
      </section> : null}
      {summary ? <section className="flex shrink-0 flex-wrap items-center gap-2 border border-border p-2" aria-label="Next decisions">
        <span className="px-1 text-xs font-semibold text-hi">Next decisions</span>
        {!summary.alphasSyncedUntil ? <Button size="sm" variant="outline" onClick={() => openData('overview')}>Sync research data</Button> : null}
        {summary.pnl.withSeries < summary.pnl.alphas ? <Button size="sm" variant="outline" onClick={() => openData('overview')}>Review {fmtInt(summary.pnl.alphas - summary.pnl.withSeries)} missing PnL series</Button> : null}
        {summary.queue.orphaned ? <Button size="sm" variant="outline" onClick={() => openQueue('now')}>Inspect interrupted simulations</Button> : null}
        {research?.review ? <Button size="sm" variant="outline" onClick={() => openMissions('review')}>Review {fmtInt(research.review)} candidates</Button> : null}
        <Button size="sm" variant="ghost" onClick={() => openMissions('missions')}>Plan an experiment</Button>
      </section> : null}
      <div className="grid min-h-0 flex-1 gap-3 overflow-y-auto lg:grid-cols-3 lg:overflow-visible">
        <StartPanel onNavigate={onNavigate} />
        <NowCard queue={queue} recent={recent} />
        <QuarterCard strategy={strategy} onNavigate={onNavigate} />
      </div>
    </>
  );
}

function CardTitle({ title, eyebrow, action }: { title: string; eyebrow: string; action?: React.ReactNode }) {
  return (
    <div className="mb-2 flex shrink-0 items-start justify-between gap-2">
      <div className="min-w-0">
        <h3 className="font-display text-xl font-bold uppercase leading-none text-hi">{title}</h3>
        <p className="mt-1 truncate text-[11px] text-lo">{eyebrow}</p>
      </div>
      {action}
    </div>
  );
}

function Slots({ used, cap, limit }: { used: number; cap: number; limit: number }) {
  return (
    <span className="flex gap-0.5" aria-label={`${used} of ${cap} requests with BRAIN`}>
      {Array.from({ length: 8 }, (_, i) => (
        <span key={i} className={cn('h-2.5 w-4', i < used ? 'bg-accent' : i < cap ? 'border border-accent/60' : i < limit ? 'border border-dashed border-gold' : 'border border-border')} />
      ))}
    </span>
  );
}

/** What is with BRAIN now, by where it came from, and the latest results. */
function NowCard({ queue, recent }: { queue: QueueOverview | null; recent: ManualTrial[] }) {
  const c = queue?.concurrency;
  const activeProcesses = (queue?.processes ?? []).filter((process) => process.running || process.waiting);
  const sources = (queue?.sources ?? []).filter((s) => s.active > 0);
  return (
    <Card className="flex min-h-0 min-w-0 flex-col p-4">
      <CardTitle
        title="Now"
        eyebrow="With BRAIN and waiting, whatever started it"
        action={
          <Button size="sm" variant="ghost" onClick={() => openQueue('now')}>
            Queue <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        }
      />
      <div className="mb-2 flex shrink-0 flex-wrap items-center gap-2 text-[11px] text-md">
        {c ? <Slots used={c.inFlight} cap={c.effective} limit={c.limit} /> : null}
        {c ? (
          <span>
            {c.inFlight} of {c.effective} slot(s) in use{c.superInFlight ? ` · ${c.superInFlight} super` : ''}
            {c.agnosticInFlight ? ` · ${c.agnosticInFlight} region-agnostic` : ''}
          </span>
        ) : null}
      </div>
      {sources.length ? (
        <div className="mb-2 flex shrink-0 flex-wrap gap-1">
          {sources.map((s) => (
            <button key={s.source} type="button" onClick={() => openQueue(s.source)} className="ah-focus-ring">
              <Badge variant="accent">
                {SOURCE_LABEL[s.source]} · {s.active}
              </Badge>
            </button>
          ))}
        </div>
      ) : null}
      <div className="min-h-0 flex-1 overflow-y-auto">
        {activeProcesses.length ? (
          <ul className="grid gap-1">
            {activeProcesses.slice(0, 6).map((t) => (
              <li key={t.id} className="flex min-w-0 items-center gap-2 text-xs">
                <Badge variant={t.processPaused ? 'gold' : t.running ? 'accent' : 'neutral'}>{t.processPaused ? 'Paused' : t.running ? 'Running' : 'Waiting'}</Badge>
                <span className="flex-1 truncate font-data text-md">{processTitle(t)}</span>
                <span className="text-lo">{t.waiting} waiting · {t.running} with BRAIN</span>
              </li>
            ))}
            {activeProcesses.length > 6 ? <li className="text-[11px] text-lo">{activeProcesses.length - 6} more processes in the Queue</li> : null}
          </ul>
        ) : (
          <p className="text-xs text-lo">Nothing with BRAIN now.</p>
        )}
        <p className="mb-1 mt-3 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Latest results</p>
        {recent.length ? (
          <ul className="grid gap-0.5">
            {recent.map((t) => (
              <li key={t.id}>
                <button type="button" disabled={!t.alphaId} onClick={() => t.alphaId && openAlpha(t.alphaId)} className="ah-focus-ring grid w-full grid-cols-[minmax(0,1fr)_3.2rem_3.2rem] items-center gap-2 text-left text-xs enabled:hover:bg-s2">
                  <span className="truncate font-data text-md" title={t.expression}>
                    {t.state === 'failed' ? <span className="text-danger-ink">failed · </span> : null}
                    {t.expression}
                  </span>
                  <span className={cn('text-right font-data', (t.sharpe ?? 0) >= 1.25 ? 'text-success-ink' : 'text-md')} title="Sharpe">{two(t.sharpe)}</span>
                  <span className={cn('text-right font-data', (t.fitness ?? 0) >= 1 ? 'text-success-ink' : 'text-md')} title="Fitness">{two(t.fitness)}</span>
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-xs text-lo">No results yet.</p>
        )}
      </div>
    </Card>
  );
}

/** This quarter: pyramids by state and the Genius figures. */
function QuarterCard({ strategy, onNavigate }: { strategy: StrategyOverview | null; onNavigate: (s: Screen) => void }) {
  const cells = strategy?.grid.cells ?? [];
  const t = strategy?.threshold ?? 3;
  const of = (s: string) => cells.filter((c) => pyramidStatus(c.thisQuarter, t) === s);
  const active = of('active');
  const oneAway = of('oneAway');
  const started = of('started');
  const g = strategy?.genius;
  return (
    <Card className="flex min-h-0 min-w-0 flex-col p-4">
      <CardTitle
        title="This quarter"
        eyebrow={g ? `${g.quarter} · pyramids and Genius` : 'pyramids and Genius'}
        action={
          <Button size="sm" variant="ghost" onClick={() => onNavigate('portfolio')}>
            Portfolio <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        }
      />
      <div className="grid shrink-0 grid-cols-3 gap-2 text-center">
        {(
          [
            ['Active', active.length, 'text-success-ink'],
            ['One away', oneAway.length, 'text-accent-ink'],
            ['Started', started.length, 'text-hi'],
          ] as const
        ).map(([label, n, tone]) => (
          <div key={label} className="border border-border py-1.5">
            <p className={cn('font-data text-lg leading-tight', tone)}>{n}</p>
            <p className="text-[10px] uppercase tracking-widest text-lo">{label}</p>
          </div>
        ))}
      </div>
      <div className="mt-2 min-h-0 flex-1 overflow-y-auto text-xs">
        {oneAway.length ? (
          <p className="text-md">
            <span className="text-lo">One alpha from active: </span>
            {oneAway.map((c) => `${c.region}·D${c.delay} ${c.category}`).join(', ')}
          </p>
        ) : null}
        {active.length ? (
          <p className="mt-1 text-md">
            <span className="text-lo">Active (left alone): </span>
            {active.map((c) => `${c.region}·D${c.delay} ${strategy?.grid.labels[c.category] ?? c.category}`).join(', ')}
          </p>
        ) : null}
        {strategy ? <p className="mt-1 text-lo">{strategy.gaps.length} pyramid(s) you may use are untouched.</p> : null}
        {g ? (
          <dl className="mt-3 grid grid-cols-2 gap-x-3 gap-y-1">
            {(
              [
                ['Signals', String(g.signals)],
                ['Pyramids touched', String(g.pyramids)],
                ['Operators / alpha', two(g.avgOperators)],
                ['Fields / alpha', two(g.avgFields)],
                ['Distinct operators', String(g.totalOperators)],
                ['Distinct fields', String(g.totalFields)],
                ['Streak', g.streak == null ? '— (Portfolio → Refresh)' : `${g.streakAtLeast ? '≥ ' : ''}${g.streak} d`],
                ['Live alphas', String(g.live)],
              ] as const
            ).map(([k, v]) => (
              <div key={k} className="flex justify-between gap-2 border-b border-border/60 py-0.5">
                <dt className="truncate text-lo">{k}</dt>
                <dd className="font-data text-hi">{v}</dd>
              </div>
            ))}
          </dl>
        ) : null}
      </div>
    </Card>
  );
}
