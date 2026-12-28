import { Fragment, useCallback, useEffect, useState, type ReactNode } from 'react';
import { Badge, Button, Callout, Card, EmptyState, Field, Input, NativeSelect, Progress, StatTile, Tabs, cn } from '@pitwall/ui';
import { BookOpenText, Bot, Play, RotateCw, Square, Trash2 } from 'lucide-react';
import toast from '../../lib/toast';
import { api, errorMessage, type AgentRunStatus, type AgentRunsOverview, type AgentStage, type CoverageMap, type ResearchDetail, type ResearchRunView } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { openQueue, openSettings } from '../../lib/intent';
import { useScreenActive } from '../../lib/screenActive';
import { useSettingsForm } from '../../lib/useSettingsForm';
import { fmtTime } from './shared';

const PIPELINE: { stage: AgentStage; label: string }[] = [
  { stage: 'scout', label: 'Scout' },
  { stage: 'strategist', label: 'Strategist' },
  { stage: 'engineer', label: 'Engineer' },
  { stage: 'analyst', label: 'Analyst' },
  { stage: 'scribe', label: 'Scribe' },
];

const STATUS: Record<AgentRunStatus, { label: string; variant: 'accent' | 'gold' | 'success' | 'neutral' | 'danger' }> = {
  running: { label: 'Working', variant: 'accent' },
  waiting: { label: 'Waiting for simulations', variant: 'gold' },
  done: { label: 'Done', variant: 'success' },
  stopped: { label: 'Stopped', variant: 'neutral' },
  failed: { label: 'Stopped on an error', variant: 'danger' },
};

const live = (s: AgentRunStatus) => s === 'running' || s === 'waiting';

/** The research agents: start a run, watch the five agents work it, read the report. */
export function AgentsPanel() {
  const active = useScreenActive();
  const [data, setData] = useState<AgentRunsOverview | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const load = useCallback(() => {
    api
      .agentRuns()
      .then((d) => {
        setData(d);
        setSelected((s) => s ?? d.runs[0]?.id ?? null);
      })
      .catch(() => setData((d) => d));
  }, []);
  useEffect(() => {
    if (!active) return;
    load();
    const t = window.setInterval(load, 4000);
    return () => window.clearInterval(t);
  }, [active, load]);

  const runs = data?.runs ?? [];
  const current = runs.find((r) => r.id === selected) ?? null;
  return (
    <div className="grid items-start gap-6 xl:grid-cols-[20rem_minmax(0,1fr)]">
      <aside className="grid gap-3" aria-label="Research runs">
        <Button variant="fire" onClick={() => setCreating(true)}>
          <Play className="h-4 w-4" aria-hidden="true" /> New research run
        </Button>
        {runs.map((r) => (
          <button
            key={r.id}
            type="button"
            onClick={() => {
              setSelected(r.id);
              setCreating(false);
            }}
            className={cn('border p-4 text-left', r.id === selected && !creating ? 'border-accent bg-s1' : 'border-border hover:border-border-hi')}
          >
            <div className="flex items-center justify-between gap-2">
              <Badge variant={STATUS[r.status].variant}>{STATUS[r.status].label}</Badge>
              <span className="font-data text-[11px] text-lo">{fmtTime(r.createdAt)}</span>
            </div>
            <p className="mt-2 line-clamp-2 text-sm text-hi">{r.topic || 'Choosing a topic from your coverage gaps…'}</p>
            <Progress className="mt-3" value={r.budgetSims ? (r.simsUsed / r.budgetSims) * 100 : 0} />
            <p className="mt-1 text-[11px] text-md">
              {fmtInt(r.simsUsed)} of {fmtInt(r.budgetSims)} sims · {r.sources} source{r.sources === 1 ? '' : 's'}
              {r.promising ? ` · ${r.promising} promising` : ''}
            </p>
          </button>
        ))}
        {data && runs.length === 0 && !creating ? <p className="text-sm text-lo">No research runs yet.</p> : null}
        {data ? <AgentsCard data={data} onChanged={setData} /> : null}
      </aside>

      {creating ? (
        <NewRun
          onCancel={() => setCreating(false)}
          onStarted={(id) => {
            setCreating(false);
            setSelected(id);
            load();
          }}
          crew={data?.crew ?? ''}
        />
      ) : current ? (
        <RunDetail key={current.id} summary={current} active={active} onChanged={load} onDeleted={() => { setSelected(null); load(); }} />
      ) : (
        <EmptyState
          title="Research agents"
          body="Give a topic (or let the Scout pick one of your coverage gaps), a scope and a simulation budget. The Scout reads papers and pages online, the Strategist pre-registers hypotheses, the Engineer drafts and queues simulations within the budget, the Analyst judges the results and asks for another round, the Scribe writes the report. Each agent runs as its own process. Nothing is ever submitted."
        />
      )}
    </div>
  );
}

/** The five agents' processes and what they can use. */
function AgentsCard({ data, onChanged }: { data: AgentRunsOverview; onChanged: (d: AgentRunsOverview) => void }) {
  const [busy, setBusy] = useState(false);
  const rules = data.crew.startsWith('rules');
  return (
    <Card flat className="p-4">
      <div className="flex items-center justify-between gap-2">
        <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Agents</p>
        <Button
          size="sm"
          variant="ghost"
          loading={busy}
          title="Stop the agents' processes; they start again with the next run (they also pick up new AI providers within five minutes)"
          onClick={async () => {
            setBusy(true);
            try {
              onChanged(await api.agentsRestart());
            } catch (e) {
              toast.error(errorMessage(e));
            } finally {
              setBusy(false);
            }
          }}
        >
          <RotateCw className="h-3.5 w-3.5" aria-hidden="true" /> Restart
        </Button>
      </div>
      <ul className="mt-2 grid gap-1.5">
        {data.agents.map((a) => (
          <li key={a.stage} className="flex items-center justify-between gap-2 text-xs">
            <span className="flex items-center gap-2 text-hi">
              <span className={cn('h-2 w-2 rounded-full', a.running ? 'bg-success' : 'bg-s3 ring-1 ring-border')} aria-hidden="true" />
              {a.title}
            </span>
            <span className="font-data text-[11px] text-lo" title={a.running ? `Process ${a.pid}, seat: ${a.seat}` : `Uses the ${a.seat} seat`}>
              {a.running ? `pid ${a.pid}` : 'idle'}
            </span>
          </li>
        ))}
      </ul>
      <p className="mt-3 text-[11px] leading-relaxed text-md">
        Answering: <span className="text-hi">{data.crew || '…'}</span>
        <br />
        Pages that need a browser: {data.browser ? <span className="text-hi">{data.browser}</span> : 'no browser found, read as plain pages'}
        <br />
        PDFs: {data.pdf ? 'read with pdftotext' : 'install poppler (pdftotext) to read them; abstract pages are read either way'}
      </p>
      {rules ? (
        <Callout tone="gold" className="mt-3 text-xs">
          The agents need an AI provider.{' '}
          <button type="button" className="underline" onClick={() => openSettings('ai')}>
            Settings → AI &amp; crew
          </button>
        </Callout>
      ) : null}
      {data.agentError ? <Callout tone="danger" className="mt-3 text-xs">{data.agentError}</Callout> : null}
    </Card>
  );
}

function NewRun({ onCancel, onStarted, crew }: { onCancel: () => void; onStarted: (id: string) => void; crew: string }) {
  const [topic, setTopic] = useState('');
  const [region, setRegion] = useState<string | null>(null);
  const [delay, setDelay] = useState<number | null>(null);
  const [universe, setUniverse] = useState<string | null>(null);
  const [budget, setBudget] = useState(20);
  const [rounds, setRounds] = useState(2);
  const [category, setCategory] = useState('');
  const [shortlist, setShortlist] = useState(100);
  const [busy, setBusy] = useState(false);
  const [coverage, setCoverage] = useState<CoverageMap | null>(null);
  useEffect(() => {
    api.coverageMap(90).then(setCoverage).catch(() => setCoverage(null));
  }, []);
  const form = useSettingsForm({ region, delay, universe });
  const scope = form ? { instrumentType: form.instrumentType, region: form.region, delay: form.delay, universe: form.universe } : null;
  // The pyramid in this region and delay: each category with how filled it is.
  const cells = (coverage?.cells ?? []).filter((c) => c.region === form?.region && c.delay === form?.delay && c.offered);
  const stateLabel = (s: string) => (s === 'gap' ? 'a gap' : s);
  const problems = [
    !scope ? 'sync what this account may use first (Data → Access)' : null,
    budget < 1 || budget > 200 ? 'a budget of 1 to 200 simulations' : null,
    shortlist < 10 || shortlist > 300 ? 'the Scout weighs 10 to 300 fields' : null,
  ].filter(Boolean) as string[];
  const start = async () => {
    if (!scope) return;
    setBusy(true);
    try {
      const id = await api.agentRunStart({ topic, scope, budgetSims: budget, maxRounds: rounds, category, shortlist });
      toast.success('Research run started');
      onStarted(id);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Card className="p-6">
      <p className="font-display text-xl uppercase text-hi">New research run</p>
      <p className="mt-1 text-sm text-md">You give the direction and the data to fill. The Scout weighs that category's fields and picks the ones papers support; the Strategist pre-registers hypotheses on them, the Engineer drafts with only those fields, the Analyst judges against the kill criteria, and the Scribe reports. You review and decide; nothing is submitted.</p>
      <div className="mt-5 grid gap-4">
        <Field label="Direction" hint="What to look for, in your words; empty: the Scout follows the data">
          <Input value={topic} onChange={(e) => setTopic(e.target.value)} placeholder="e.g. analyst revision momentum, or short-term reversal and liquidity" />
        </Field>
        <div className="grid gap-4 sm:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
          <Field label="Data category to fill" hint="The Scout weighs this category's fields here, by coverage, history and crowding, then reads papers on the best">
            <NativeSelect value={category} onChange={(e) => setCategory(e.target.value)} aria-label="Data category to fill">
              <option value="">{topic.trim() ? 'Every category' : 'My gap with the most usable fields'}</option>
              {cells.map((c) => (
                <option key={c.category} value={c.category}>
                  {coverage?.labels[c.category] ?? c.category} · {stateLabel(c.state)} · {c.live} live{c.multiplier != null ? ` · ×${c.multiplier}` : ''}
                </option>
              ))}
            </NativeSelect>
          </Field>
          <Field label="Fields the Scout weighs" hint="Ranked before any paper is read">
            <Input type="number" min={10} max={300} value={shortlist} onChange={(e) => setShortlist(Number(e.target.value))} aria-label="Fields the Scout weighs" />
          </Field>
        </div>
        <div className="grid gap-4 sm:grid-cols-3">
          <Field label="Region">
            <NativeSelect value={form?.region ?? ''} onChange={(e) => setRegion(e.target.value)} disabled={!form}>
              {(form?.regions ?? []).map((r) => <option key={r} value={r}>{r}</option>)}
            </NativeSelect>
          </Field>
          <Field label="Delay">
            <NativeSelect value={form?.delay ?? ''} onChange={(e) => setDelay(Number(e.target.value))} disabled={!form}>
              {(form?.delays ?? []).map((d) => <option key={d} value={d}>{d}</option>)}
            </NativeSelect>
          </Field>
          <Field label="Universe">
            <NativeSelect value={form?.universe ?? ''} onChange={(e) => setUniverse(e.target.value)} disabled={!form}>
              {(form?.universes ?? []).map((u) => <option key={u} value={u}>{u}</option>)}
            </NativeSelect>
          </Field>
        </div>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="Simulation budget" hint="The most the run may spend, over every round">
            <Input type="number" min={1} max={200} value={budget} onChange={(e) => setBudget(Number(e.target.value))} />
          </Field>
          <Field label="Rounds" hint="Engineer → Analyst rounds; the Analyst may end sooner">
            <NativeSelect value={rounds} onChange={(e) => setRounds(Number(e.target.value))}>
              {[1, 2, 3, 4].map((n) => <option key={n} value={n}>{n}</option>)}
            </NativeSelect>
          </Field>
        </div>
      </div>
      {crew.startsWith('rules') ? <Callout tone="gold" className="mt-4">No AI provider is set up yet: the Scout will stop at once. Add one in Settings → AI &amp; crew.</Callout> : null}
      {problems.length ? <Callout tone="danger" className="mt-4">{problems.join(' · ')}</Callout> : null}
      <div className="mt-5 flex flex-wrap justify-end gap-2">
        <Button variant="ghost" onClick={onCancel}>Cancel</Button>
        <Button variant="fire" loading={busy} disabled={problems.length > 0} onClick={start}>
          <Play className="h-4 w-4" aria-hidden="true" /> Start
        </Button>
      </div>
    </Card>
  );
}

type DetailTab = 'report' | 'sims' | 'sources' | 'hypotheses' | 'log';

function RunDetail({ summary, active, onChanged, onDeleted }: { summary: ResearchRunView; active: boolean; onChanged: () => void; onDeleted: () => void }) {
  const [detail, setDetail] = useState<ResearchDetail | null>(null);
  const [tab, setTab] = useState<DetailTab>(summary.reportMd ? 'report' : 'log');
  const [busy, setBusy] = useState(false);
  const id = summary.id;
  const going = live(summary.status);
  const load = useCallback(() => {
    api.agentRun(id).then(setDetail).catch(() => setDetail((d) => d));
  }, [id]);
  useEffect(() => {
    load();
  }, [load, summary.updatedAt]);
  useEffect(() => {
    if (!active || !going) return;
    const t = window.setInterval(load, 4000);
    return () => window.clearInterval(t);
  }, [active, going, load]);
  useEffect(() => {
    if (summary.reportMd) setTab((t) => (t === 'log' ? 'report' : t));
  }, [summary.reportMd]);

  const act = async (what: 'stop' | 'delete') => {
    setBusy(true);
    try {
      if (what === 'stop') {
        await api.agentRunStop(id);
        onChanged();
      } else {
        await api.agentRunDelete(id);
        onDeleted();
      }
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const run = detail?.run ?? summary;
  const verdict = (trialId: string) => detail?.verdicts?.find((v) => v.trialId === trialId);
  const stageAt = PIPELINE.findIndex((p) => p.stage === run.stage);
  return (
    <div className="grid gap-5">
      <Card className="p-5">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <Badge variant={STATUS[run.status].variant}>{STATUS[run.status].label}</Badge>
              <Badge variant="neutral">{run.scope.region}·{run.scope.delay}·{run.scope.universe}</Badge>
            </div>
            <p className="mt-2 font-display text-2xl uppercase text-hi">{run.topic || 'Choosing a topic'}</p>
            {run.note ? <p className={cn('mt-1 text-sm', run.status === 'failed' ? 'text-danger-ink' : 'text-md')}>{run.note}</p> : null}
          </div>
          <div className="flex flex-wrap gap-2">
            {going ? (
              <Button variant="danger" loading={busy} onClick={() => act('stop')} title="Its agents stop; simulations it already queued still run">
                <Square className="h-4 w-4" aria-hidden="true" /> Stop
              </Button>
            ) : null}
            <Button variant="ghost" disabled={busy} onClick={() => act('delete')} title="Deletes the run's record; its hypotheses and simulations stay in the ledger">
              <Trash2 className="h-4 w-4" aria-hidden="true" /> Delete
            </Button>
          </div>
        </div>
        <ol className="mt-4 flex flex-wrap items-center gap-1.5" aria-label="Agents">
          {PIPELINE.map((p, i) => {
            const done = run.stage === 'done' || (stageAt >= 0 && i < stageAt);
            const now = p.stage === run.stage && going;
            return (
              <Fragment key={p.stage}>
                {i > 0 ? <span className="text-lo" aria-hidden="true">→</span> : null}
                <li
                  className={cn(
                    'flex items-center gap-1.5 border px-2.5 py-1 font-body text-[11px] font-semibold uppercase tracking-widest',
                    now ? 'border-accent bg-accent/10 text-accent-ink' : done ? 'border-success/30 text-success-ink' : 'border-border text-lo',
                  )}
                  aria-current={now ? 'step' : undefined}
                >
                  {now ? <Bot className="h-3.5 w-3.5" aria-hidden="true" /> : null}
                  {p.label}
                </li>
              </Fragment>
            );
          })}
        </ol>
        <div className="mt-4 grid grid-cols-2 gap-3 md:grid-cols-4">
          <StatTile label="Simulations" value={`${fmtInt(run.simsUsed)} / ${fmtInt(run.budgetSims)}`} hint={summary.trials ? `${summary.done} of ${summary.trials} done` : 'none yet'} />
          <StatTile label="Round" value={`${Math.min(run.round + 1, run.maxRounds)} / ${run.maxRounds}`} tone="accent" />
          <StatTile label="Sources" value={fmtInt(summary.sources)} hint="read by Pitwall itself" />
          <StatTile label="Promising" value={fmtInt(summary.promising)} tone={summary.promising ? 'success' : 'hi'} hint={summary.bestSharpe != null ? `best Sharpe ${summary.bestSharpe.toFixed(2)}` : undefined} />
        </div>
        <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-border pt-3 text-xs text-md">
          <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Its work</span>
          <Button size="sm" variant="ghost" onClick={() => openQueue('workbench')}>Simulations · Queue</Button>
          <Button size="sm" variant="ghost" onClick={() => window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'research' }))}>Hypotheses · Research</Button>
        </div>
      </Card>
      <Tabs<DetailTab>
        label="Research run"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: 'report', label: 'Report', icon: BookOpenText },
          { value: 'sims', label: 'Simulations', badge: <Badge variant="neutral">{detail?.trials.length ?? summary.trials}</Badge> },
          { value: 'sources', label: 'Sources', badge: <Badge variant="neutral">{detail?.sources.length ?? summary.sources}</Badge> },
          { value: 'hypotheses', label: 'Hypotheses', badge: <Badge variant="neutral">{detail?.hypotheses.length ?? 0}</Badge> },
          { value: 'log', label: 'Log' },
        ]}
      />
      {tab === 'report' ? (
        <Card className="p-6">
          {run.reportMd ? (
            <>
              <Markdown text={run.reportMd} />
              <div className="mt-4 border-t border-border pt-3">
                <Button size="sm" variant="outline" onClick={() => navigator.clipboard?.writeText(run.reportMd ?? '').then(() => toast.success('Copied'))}>Copy Markdown</Button>
              </div>
            </>
          ) : (
            <p className="text-sm text-lo">The Scribe writes the report when the Analyst is done.</p>
          )}
        </Card>
      ) : null}
      {tab === 'sims' ? (
        detail?.trials.length ? (
          <Card flat className="overflow-x-auto p-0">
            <table className="w-full text-left text-xs">
              <thead className="border-b border-border text-[10px] uppercase tracking-widest text-lo">
                <tr>
                  <th className="px-3 py-2 font-semibold">Expression</th>
                  <th className="px-3 py-2 font-semibold">State</th>
                  <th className="px-3 py-2 text-right font-semibold">Sharpe</th>
                  <th className="px-3 py-2 text-right font-semibold">Fitness</th>
                  <th className="px-3 py-2 text-right font-semibold">Turnover</th>
                  <th className="px-3 py-2 font-semibold">Analyst</th>
                </tr>
              </thead>
              <tbody>
                {detail.trials.map((t) => {
                  const v = verdict(t.trialId);
                  return (
                    <tr key={t.trialId} className="border-b border-border/60 align-top">
                      <td className="max-w-[26rem] px-3 py-2 font-data text-[11px] text-hi" title={t.error ?? undefined}>{t.expression}</td>
                      <td className="px-3 py-2 text-md">{t.state}</td>
                      <td className="px-3 py-2 text-right font-data">{t.sharpe != null ? t.sharpe.toFixed(2) : '–'}</td>
                      <td className="px-3 py-2 text-right font-data">{t.fitness != null ? t.fitness.toFixed(2) : '–'}</td>
                      <td className="px-3 py-2 text-right font-data">{t.turnover != null ? `${(t.turnover * 100).toFixed(1)}%` : '–'}</td>
                      <td className="px-3 py-2">
                        {v ? (
                          <span title={v.why}>
                            <Badge variant={v.verdict === 'promising' ? 'success' : v.verdict === 'weak' ? 'gold' : 'danger'}>{v.verdict}</Badge>
                          </span>
                        ) : (
                          <span className="text-lo">–</span>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </Card>
        ) : (
          <p className="text-sm text-lo">The Engineer queues simulations once hypotheses are pre-registered.</p>
        )
      ) : null}
      {tab === 'sources' && detail?.fields?.length ? (
        <div className="mb-3 border border-border p-3">
          <p className="text-[10px] font-semibold uppercase tracking-widest text-lo">
            Fields the Scout picked{detail.category ? ` · ${detail.category.label}` : ''}
          </p>
          <ul className="mt-2 grid gap-1" aria-label="Fields the Scout picked">
            {detail.fields.map((f) => (
              <li key={f.id} className="grid grid-cols-[minmax(0,12rem)_minmax(0,1fr)_auto] items-baseline gap-3 text-xs">
                <span className="truncate font-data text-hi" title={f.dataset ?? undefined}>{f.id}</span>
                <span className="min-w-0 truncate text-md" title={f.why ?? undefined}>{f.why ?? ''}</span>
                <span className="font-data text-[11px] text-lo">
                  {f.coverage != null ? `${Math.round(f.coverage * 100)}% cov` : ''}{f.history != null ? ` · ${Math.round(f.history * 100)}% hist` : ''} · {f.researchers ?? '?'} users
                </span>
              </li>
            ))}
          </ul>
          {detail.rejected?.length ? (
            <p className="mt-2 text-[11px] text-lo">
              Turned down: {detail.rejected.map((r) => `${r.id} (${r.why})`).join(' · ')}
            </p>
          ) : null}
        </div>
      ) : null}
      {tab === 'sources' ? (
        detail?.sources.length ? (
          <ul className="grid gap-2">
            {detail.sources.map((s) => (
              <li key={s.url} className="border border-border p-3">
                <a href={s.url} target="_blank" rel="noreferrer" className="text-sm text-accent-ink underline-offset-2 hover:underline">{s.title || s.url}</a>
                <p className="mt-0.5 truncate font-data text-[11px] text-lo">{s.url}</p>
                {s.mechanism ? <p className="mt-2 text-sm text-md">{s.mechanism}</p> : null}
                {s.quote ? <blockquote className="mt-2 border-l-2 border-accent/40 pl-3 text-xs italic text-md">“{s.quote}”</blockquote> : null}
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-sm text-lo">The Scout keeps only sources Pitwall could open itself.</p>
        )
      ) : null}
      {tab === 'hypotheses' ? (
        detail?.hypotheses.length ? (
          <ul className="grid gap-2">
            {detail.hypotheses.map((h) => (
              <li key={h.id} className="border border-border p-3">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-sm text-hi">{h.title}</span>
                  <Badge variant="neutral">{h.status}</Badge>
                  {h.judged ? <Badge variant={h.judged === 'supported' ? 'success' : h.judged === 'killed' ? 'danger' : 'gold'}>{h.judged}</Badge> : null}
                  {h.expectedSign ? <span className="font-data text-[11px] text-lo">sign {h.expectedSign > 0 ? '+' : '−'}</span> : null}
                </div>
                <p className="mt-1 text-sm text-md">{h.mechanism}</p>
                <p className="mt-1 text-xs text-lo">Kill criteria: {h.killCriteria}</p>
                {h.why ? <p className="mt-1 text-xs text-md">Analyst: {h.why}</p> : null}
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-sm text-lo">The Strategist pre-registers hypotheses (sealed, with kill criteria and a budget) before any simulation.</p>
        )
      ) : null}
      {tab === 'log' ? (
        <Card flat className="p-0">
          <ol className="divide-y divide-border/60">
            {(detail?.steps ?? []).map((s) => (
              <li key={s.id} className="grid grid-cols-[6rem_6.5rem_minmax(0,1fr)] gap-3 px-3 py-2 text-xs">
                <span className="font-data text-[11px] text-lo">{fmtTime(s.at)}</span>
                <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-md">{s.role}</span>
                <span className="break-words text-hi">{s.message}</span>
              </li>
            ))}
          </ol>
          {detail && detail.steps.length === 0 ? <p className="p-3 text-sm text-lo">Nothing yet.</p> : null}
        </Card>
      ) : null}
    </div>
  );
}

/** The report's Markdown, as the Scribe and Pitwall write it: headings, lists, quotes, tables,
 * code, links and bold. Rendered as elements, never as HTML. */
export function Markdown({ text }: { text: string }) {
  const lines = text.split('\n');
  const out: ReactNode[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.startsWith('|') && lines[i + 1]?.startsWith('|---')) {
      const cells = (l: string) => l.replace(/^\||\|$/g, '').split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, '|'));
      const head = cells(line);
      const rows: string[][] = [];
      i += 2;
      while (i < lines.length && lines[i].startsWith('|')) rows.push(cells(lines[i++]));
      out.push(
        <div key={`t${i}`} className="my-3 overflow-x-auto">
          <table className="w-full text-left text-xs">
            <thead className="border-b border-border text-[10px] uppercase tracking-widest text-lo">
              <tr>{head.map((h, k) => <th key={k} className="px-2 py-1.5 font-semibold">{inline(h)}</th>)}</tr>
            </thead>
            <tbody>
              {rows.map((r, k) => (
                <tr key={k} className="border-b border-border/60">{r.map((c, j) => <td key={j} className="px-2 py-1.5 text-md">{inline(c)}</td>)}</tr>
              ))}
            </tbody>
          </table>
        </div>,
      );
      continue;
    }
    const h = /^(#{1,4})\s+(.*)$/.exec(line);
    if (h) {
      const level = h[1].length;
      out.push(
        <p key={i} className={cn('text-hi', level === 1 ? 'mt-1 font-display text-2xl uppercase' : level === 2 ? 'mt-5 font-display text-lg uppercase' : 'mt-4 font-semibold')}>
          {inline(h[2])}
        </p>,
      );
    } else if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+|^\s{2,}\S/.test(lines[i])) {
        if (/^\s*[-*]\s+/.test(lines[i])) items.push(lines[i].replace(/^\s*[-*]\s+/, ''));
        else items[items.length - 1] += `\n${lines[i].trim()}`;
        i++;
      }
      out.push(
        <ul key={`l${i}`} className="my-2 grid list-disc gap-1 pl-5 text-sm text-md">
          {items.map((it, k) => (
            <li key={k}>
              {it.split('\n').map((part, j) =>
                part.startsWith('>') ? (
                  <blockquote key={j} className="mt-1 border-l-2 border-accent/40 pl-3 text-xs italic">{inline(part.replace(/^>\s?/, ''))}</blockquote>
                ) : (
                  <span key={j}>{inline(part.replace(/^-\s+/, ''))}</span>
                ),
              )}
            </li>
          ))}
        </ul>,
      );
      continue;
    } else if (line.startsWith('>')) {
      out.push(<blockquote key={i} className="my-2 border-l-2 border-accent/40 pl-3 text-sm italic text-md">{inline(line.replace(/^>\s?/, ''))}</blockquote>);
    } else if (line.trim()) {
      out.push(<p key={i} className="my-2 text-sm leading-relaxed text-md">{inline(line)}</p>);
    }
    i++;
  }
  return <div className="max-w-none">{out}</div>;
}

/** Inline Markdown: `code`, **bold** and [links](https://…). */
function inline(text: string): ReactNode[] {
  const parts: ReactNode[] = [];
  const re = /`([^`]+)`|\*\*([^*]+)\*\*|\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g;
  let last = 0;
  let m: RegExpExecArray | null;
  let k = 0;
  while ((m = re.exec(text))) {
    if (m.index > last) parts.push(text.slice(last, m.index));
    if (m[1] != null) parts.push(<code key={k++} className="font-data text-[11px] text-hi">{m[1]}</code>);
    else if (m[2] != null) parts.push(<strong key={k++} className="text-hi">{m[2]}</strong>);
    else parts.push(<a key={k++} href={m[4]} target="_blank" rel="noreferrer" className="text-accent-ink underline-offset-2 hover:underline">{m[3]}</a>);
    last = re.lastIndex;
  }
  if (last < text.length) parts.push(text.slice(last));
  return parts;
}
