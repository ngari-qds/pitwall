import { ScreenJobs } from '../../components/ScreenJobs';
import { useEffect, useMemo, useState } from 'react';
import toast from '../../lib/toast';
import { Badge, Button, Callout, Card, Input, NativeSelect, Tabs, cn } from '@pitwall/ui';
import { ArrowUpRight, Layers, ListChecks, Play, Rocket, Scale, Search, TriangleAlert } from 'lucide-react';
import { api, errorMessage, type CatalogScope, type LadderFieldRule, type LadderSpec, type ScopeField, type ManualRequest, type OperatorChoice, type OperatorStanding, type Rung, type TrialJudged } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { DEFAULT_LADDER } from '../../lib/ladderDefaults';
import { remember, runJob, useJob } from '../../lib/kept';
import { useSimContext } from '../../lib/simContext';
import { fmtAgo } from '../../lib/format';
import { Drawer } from '../../components/Drawer';
import { SettingsPanel, settingsSummary } from '../race/SettingsPanel';
import { HypothesisPicker, useHypothesisChoice } from '../race/HypothesisPicker';
import { MatrixFieldPicker } from './PythonBench';
import { AlphaActions } from '../../components/AlphaActions';
import { SweepPicker, sweepSettings, useSweep } from '../../components/Sweep';

const CHOICES: { value: OperatorChoice; label: string; hint: string }[] = [
  { value: 'all', label: 'Every operator', hint: 'Every operator this account uses, in every form its rule gives' },
  { value: 'best', label: 'Your best', hint: 'Ranked by the average fitness of your alphas that use them (20 or more alphas)' },
  { value: 'usual', label: 'Your usual', hint: 'Your most-used outer and inner operators, nested' },
  { value: 'unused', label: 'Unused this quarter', hint: 'Use runnable operators absent from this quarter’s submissions' },
];

const DEFAULT_RULE: LadderFieldRule = { by: 'either', maxUsers: 0, maxAlphas: 0, minValueScore: null };

/** Whether a field qualifies under the Ladder's field rule (the same test the app applies). */
export function fitsRule(f: ScopeField, r: LadderFieldRule): boolean {
  const users = f.userCount != null && f.userCount <= r.maxUsers;
  const alphas = f.alphaCount != null && f.alphaCount <= r.maxAlphas;
  const crowd = r.by === 'users' ? users : r.by === 'alphas' ? alphas : r.by === 'both' ? users && alphas : users || alphas;
  return crowd && (r.minValueScore == null || (f.valueScore != null && f.valueScore >= r.minValueScore));
}

function describeRule(r: LadderFieldRule): string {
  const crowd = r.by === 'users' ? `used by at most ${r.maxUsers} researcher(s)` : r.by === 'alphas' ? `in at most ${r.maxAlphas} alpha(s)` : r.by === 'both' ? `used by at most ${r.maxUsers} researcher(s) and in at most ${r.maxAlphas} alpha(s)` : `used by at most ${r.maxUsers} researcher(s) or in at most ${r.maxAlphas} alpha(s)`;
  return r.minValueScore != null ? `${crowd}, dataset value ${r.minValueScore} or more` : crowd;
}

const fmt = (v: number | null | undefined, d = 2) => (v == null || !Number.isFinite(v) ? '—' : v.toFixed(d));
const rankingTurnover = (j: TrialJudged) => j.turnover != null && Number.isFinite(j.turnover) && j.turnover >= 0 ? j.turnover : Infinity;
const rankingFitness = (j: TrialJudged) => j.fitness == null ? null : j.reversed ? -j.fitness : j.fitness;

/**
 * The Operator Ladder, by hand: fields through every operator the account has (rung 0), simulated
 * under one hypothesis. Trusted results rank by absolute Sharpe, and the highest rows can be
 * wrapped by every operator again. The same ladder can run as a campaign.
 */
export function LadderBench({ onOpenQueue, onOpenMissions }: { onOpenQueue?: () => void; onOpenMissions?: () => void }) {
  const [settings, setSettings] = useSimContext('REGULAR');
  const [fields, setFields] = useRemembered<string[]>('workbench.ladder.fields', []);
  // Rung 0 from fields or an existing expression.
  const [spec, setSpec] = useRemembered<LadderSpec>('workbench.ladder.spec', DEFAULT_LADDER);
  const [windowsText, setWindowsText] = useRemembered('workbench.ladder.windows', '');
  const [rung] = useRemembered<Rung | null>('workbench.ladder.rung', null);
  const [baseline, setBaseline] = useRemembered('workbench.ladder.baseline', false);
  const [chosen, setChosen] = useState<Set<number>>(new Set());
  const [rungTrials, setRungTrials] = useRemembered<string[]>('workbench.ladder.trials', []);
  // A rung built or judged while you were elsewhere is here when you come back.
  const [judged] = useRemembered<TrialJudged[] | null>('workbench.ladder.judged', null);
  const [parentIds, setParentIds] = useRemembered<string[]>('workbench.ladder.parents', []);
  const building = useJob('ladder.rung');
  const judging = useJob('ladder.judge');
  const [standing, setStanding] = useState<OperatorStanding | null>(null);
  const [refreshingAudit, setRefreshingAudit] = useState(false);
  const [tab, setTab] = useRemembered<'expressions' | 'left' | 'results'>('workbench.ladder.tab', 'expressions');
  const [page, setPage] = useState(0);
  const [busy, setBusy] = useState<string | null>(null);
  const [scopeOpen, setScopeOpen] = useState(false);
  const [fieldsOpen, setFieldsOpen] = useState(false);
  const [sweepOpen, setSweepOpen] = useState(false);
  const [sweep, setSweep] = useSweep('ladder');
  const hypothesis = useHypothesisChoice();
  const scope: CatalogScope | null = settings ? { instrumentType: settings.instrumentType, region: settings.region, delay: settings.delay, universe: settings.universe } : null;
  const windows = useMemo(() => windowsText.split(/[\s,]+/).map(Number).filter((n) => Number.isInteger(n) && n > 0 && n <= 512), [windowsText]);
  const effective: LadderSpec = { ...DEFAULT_LADDER, ...spec, windows };
  const rule: LadderFieldRule = { ...DEFAULT_RULE, ...(spec.fieldRule ?? {}) };
  const setRule = (patch: Partial<LadderFieldRule>) => setSpec({ ...effective, fieldRule: { ...rule, ...patch } });

  useEffect(() => {
    api.operatorStanding().then(setStanding).catch(() => setStanding(null));
  }, []);
  useEffect(() => {
    setChosen(new Set((rung?.items ?? []).map((_, i) => i)));
    setPage(0);
  }, [rung]);

  async function refreshAudit() {
    setRefreshingAudit(true);
    try {
      await api.refreshQuarterOperators();
      setStanding(await api.operatorStanding());
    } catch (e) {
      toast.error(errorMessage(e), { id: 'quarter-operators' });
    } finally {
      setRefreshingAudit(false);
    }
  }

  async function build(wrap: string[], number: number) {
    if (!settings) return;
    try {
      await runJob('ladder.rung', () => api.ladderRung({ settings, fields, wrap, spec: effective, rung: number, baseline }), (r) => {
        remember('workbench.ladder.rung', r);
        remember('workbench.ladder.judged', null);
        remember('workbench.ladder.parents', []);
        // The new rung's own simulations are judged next, not the previous rung's.
        remember('workbench.ladder.trials', []);
        remember('workbench.ladder.tab', 'expressions');
        if (!r.items.length) toast.error(r.notes[0] ?? 'Nothing to simulate in this rung: see what was left out', { id: 'ladder' });
        else toast.success(`Rung ${r.rung}: ${r.items.length} expression(s) in Workbench → Ladder, all chosen`, { id: 'ladder' });
      });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'ladder' });
    }
  }

  async function simulate() {
    if (!settings || !rung) return;
    const items = rung.items.filter((_, i) => chosen.has(i));
    if (!items.length) return;
    setBusy('simulate');
    const trials = new Set(rungTrials);
    try {
      const requests: ManualRequest[] = items.map((i) => ({ expression: i.expression, settings, label: `Ladder rung ${rung.rung} · ${rung.rung ? "Wrap" : "Seed"} · ${fields.length === 1 ? fields[0] : `${fields.length} fields`} · ${i.operator}`, hypothesisId: hypothesis.effective, kind: 'REGULAR' }) as ManualRequest);
      let queued = 0;
      let refused = 0;
      let reason: string | null = null;
      for (let from = 0; from < requests.length; from += 10_000) {
        const batch = await api.simQueue(requests.slice(from, from + 10_000), false);
        for (const result of batch) {
          if (result.trialId) { trials.add(result.trialId); queued++; }
          if (result.error) { refused++; reason ??= result.error; }
        }
        setRungTrials([...trials]);
      }
      toast.success(`Rung ${rung.rung}: ${queued} queued${refused ? ` · ${refused} not sent · ${reason}` : ''}`, { id: 'ladder', duration: 8000 });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'ladder' });
    } finally {
      setBusy(null);
    }
  }

  /** Queues expressions as this rung's simulations (each in `settingsList`), added to what Judge reads. */
  async function queue(expressions: { expression: string; label: string }[], settingsList = settings ? [settings] : []) {
    if (!settingsList.length || !expressions.length) return;
    setBusy('extra');
    try {
      const requests: ManualRequest[] = expressions.flatMap((e) => settingsList.map((st) => ({ expression: e.expression, settings: st, label: e.label + (settingsList.length > 1 ? `: ${st.universe} · ${st.neutralization}` : ''), hypothesisId: hypothesis.effective, kind: 'REGULAR' }) as ManualRequest));
      const q = await api.simQueue(requests, false);
      const sent = q.filter((x) => x.trialId).map((x) => x.trialId as string);
      const refused = q.filter((x) => x.error);
      setRungTrials((t) => [...t, ...sent.filter((id) => !t.includes(id))]);
      toast.success(`${sent.length} queued${refused.length ? ` · ${refused.length} not sent: ${refused[0].error}` : ''}: judge again once they finish`, { id: 'ladder', duration: 8000 });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'ladder' });
    } finally {
      setBusy(null);
    }
  }

  async function judge() {
    if (!rungTrials.length) return;
    try {
      await runJob('ladder.judge', () => api.ladderJudge(rungTrials, effective), (j) => {
        remember('workbench.ladder.judged', j);
        remember('workbench.ladder.tab', 'results');
      });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'ladder' });
    }
  }

  async function campaign() {
    if (!settings || !fields.length) return;
    setBusy('campaign');
    try {
      const d = await api.missionPlan(`Operator Ladder in ${settings.region} ${settings.universe}`);
      const plan = { ...d.plan };
      const first = plan.campaigns[0];
      if (!first) throw new Error('the plan has no campaign to make a ladder of');
      plan.campaigns = [{ ...first, name: `Operator Ladder · ${fields.length < 3 ? fields.join(', ') : `${fields.length} fields`}`, objective: 'Test fields across eligible operators and wrap the strongest results in later rungs.', spec: { ...first.spec, kind: 'ladder', fields, ladder: { ...effective, baseline }, scope: { instrumentType: settings.instrumentType, region: settings.region, delay: settings.delay, universe: settings.universe } } }];
      await api.missionSavePlan(d.mission.id, plan);
      toast.success('A ladder campaign is planned: review and start it in Missions', { id: 'ladder', duration: 8000 });
      onOpenMissions?.();
    } catch (e) {
      toast.error(errorMessage(e), { id: 'ladder' });
    } finally {
      setBusy(null);
    }
  }

  const shown = useMemo(() => {
    const sorted = (judged ?? []).filter((j): j is TrialJudged & { sharpe: number } =>
      j.state === 'done' && !j.unreliable && j.sharpe != null && Number.isFinite(j.sharpe),
    ).sort((a, b) => Math.abs(b.sharpe) - Math.abs(a.sharpe) || a.trialId.localeCompare(b.trialId));
    const ranked: typeof sorted = [];
    for (let start = 0; start < sorted.length;) {
      let end = start + 1;
      while (end < sorted.length && Math.abs(sorted[start].sharpe) - Math.abs(sorted[end].sharpe) <= 0.100_000_001) end++;
      ranked.push(...sorted.slice(start, end).sort((a, b) =>
        (rankingFitness(b) ?? -Infinity) - (rankingFitness(a) ?? -Infinity) ||
        rankingTurnover(a) - rankingTurnover(b) || Math.abs(b.sharpe) - Math.abs(a.sharpe) || a.trialId.localeCompare(b.trialId),
      ));
      start = end;
    }
    return ranked;
  }, [judged]);
  const best = shown.slice(0, Math.max(1, effective.topK));
  const pickedIds = useMemo(() => new Set(parentIds), [parentIds]);
  const picked = parentIds.length ? shown.filter((row) => pickedIds.has(row.trialId)) : [];
  const parents = picked.length ? picked : best;
  const parentCount = parents.length;
  const nextParentIds = new Set(parents.map((row) => row.trialId));
  const pageSize = 60;
  const rowCount = tab === 'results' ? shown.length : tab === 'left' ? (rung?.skipped.length ?? 0) : (rung?.items.length ?? 0);
  const pageCount = Math.max(1, Math.ceil(rowCount / pageSize));
  const activePage = Math.min(page, pageCount - 1);
  const from = activePage * pageSize;
  const to = from + pageSize;
  const target = shown.find((j) => j.meetsTarget);
  const pending = (judged ?? []).filter((j) => j.state !== 'done' && j.state !== 'failed' && j.state !== 'cancelled').length;
  const set = (patch: Partial<LadderSpec>) => setSpec({ ...effective, ...patch });

  return (
    <div className="grid h-full min-h-0 grid-rows-[minmax(0,1fr)] gap-3 xl:grid-cols-[minmax(320px,2fr)_minmax(0,3fr)]">
      <Card className="flex min-h-0 min-w-0 flex-col gap-2 overflow-y-auto p-3">
        <div className="flex shrink-0 items-center gap-2">
          <span className="min-w-0">
            <span className="mt-1 block truncate text-[11px] text-lo">{settings ? settingsSummary(settings) : 'Choose the scope'}</span>
          </span>
          <Button size="sm" variant="ghost" className="ml-auto shrink-0" onClick={() => setScopeOpen(true)}>Change scope</Button>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <Button size="sm" variant="outline" className="h-8 min-w-0 flex-1 justify-start" disabled={!scope} onClick={() => setFieldsOpen(true)} title="Choose the data fields the Ladder runs, and the single crowding rule that decides which qualify">
            <Search className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span className="truncate">{fields.length ? `${fields.length} field${fields.length === 1 ? '' : 's'} chosen` : 'Choose data fields'}</span>
          </Button>
          <span className="shrink-0 truncate text-[10px] text-lo" title={`The Ladder takes fields ${describeRule(rule)}`}>{describeRule(rule)}</span>
        </div>
        <div className="grid shrink-0 grid-cols-2 gap-2">
          <label className="col-span-2 grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Operators</span>
            <NativeSelect value={effective.operators} onChange={(e) => set({ operators: e.target.value as OperatorChoice })} aria-label="Operators">
              {CHOICES.map((c) => <option key={c.value} value={c.value} title={c.hint}>{c.label}</option>)}
            </NativeSelect>
            <span className="text-[11px] text-lo">{CHOICES.find((c) => c.value === effective.operators)?.hint}</span>
          </label>
          {effective.operators === 'unused' ? <div className="col-span-2 flex flex-wrap items-center gap-2">
            <Button size="sm" variant="outline" loading={refreshingAudit} disabled={refreshingAudit} onClick={refreshAudit}>Refresh quarter operators</Button>
            <span className="text-[11px] text-lo" role="status">{refreshingAudit ? 'Reading submitted alphas from BRAIN…' : standing?.audit.complete
              ? `${standing.unusedRunnable} runnable unused operators in ${standing.audit.quarter} · checked ${standing.audit.syncedAt ? fmtAgo(standing.audit.syncedAt) : 'just now'}`
              : standing?.audit.unreadableAlphas ? `${standing.audit.unreadableAlphas} alpha(s) could not be audited. Unused operators are unverified.`
              : 'Refresh the quarter before generating with unused operators.'}</span>
          </div> : null}
          <label className="grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Windows (days)</span>
            <Input className="h-8 text-xs" placeholder="by cadence" value={windowsText} onChange={(e) => setWindowsText(e.target.value)} aria-label="Windows" />
          </label>
          <label className="grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Grouping</span>
            <NativeSelect value={effective.group} onChange={(e) => set({ group: e.target.value })} aria-label="Grouping">
              {['subindustry', 'industry', 'sector', 'market'].map((g) => <option key={g} value={g}>{g}</option>)}
            </NativeSelect>
          </label>
          <label className="grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Wrap the best</span>
            <Input type="number" min={1} max={10} className="h-8 text-xs" value={effective.topK} onChange={(e) => set({ topK: Math.max(1, Math.min(10, Number(e.target.value) || 1)) })} aria-label="Wrap the best" />
          </label>
          <label className="grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Target Sharpe · fitness</span>
            <span className="flex gap-1">
              <Input type="number" step={0.05} className="h-8 text-xs" value={effective.targetSharpe} onChange={(e) => set({ targetSharpe: Number(e.target.value) || 0 })} aria-label="Target Sharpe" />
              <Input type="number" step={0.05} className="h-8 text-xs" value={effective.targetFitness} onChange={(e) => set({ targetFitness: Number(e.target.value) || 0 })} aria-label="Target fitness" />
            </span>
          </label>
        </div>
        <div className="shrink-0 [&>div]:mt-1">
          <HypothesisPicker choice={hypothesis} budget={null} />
        </div>
        <div className="flex shrink-0 flex-wrap gap-2">
            <NativeSelect className="w-auto" aria-label="Ladder starting method" value={baseline ? 'baseline' : 'wrap'} onChange={(e) => setBaseline(e.target.value === 'baseline')}>
              <option value="wrap">Wrap immediately</option>
              <option value="baseline">Simulate fields first</option>
            </NativeSelect>
            <Button size="sm" loading={building} disabled={!fields.length || !settings || building} onClick={() => build([], 0)}>
              <Layers className="h-3.5 w-3.5" aria-hidden="true" /> {baseline ? 'Build baseline rung' : 'Build rung 0'}
            </Button>
          <Button size="sm" variant="outline" loading={busy === 'campaign'} disabled={!fields.length || !settings} onClick={campaign} title="Plan an Operator Ladder campaign. Review it in Missions.">
            <Rocket className="h-3.5 w-3.5" aria-hidden="true" /> Run as a campaign
          </Button>
        </div>
      </Card>

      <Card className="flex min-h-0 min-w-0 flex-col gap-2 p-3">
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-hi">{rung ? `Rung ${rung.rung}` : 'No rung yet'}</span>
          {rung ? <Badge variant="neutral">{rung.items.length} to simulate</Badge> : null}
          {rung && rung.skipped.length ? <Badge variant="neutral">{rung.skipped.length} left out</Badge> : null}
          <span className="ml-auto flex flex-wrap gap-2">
            <ScreenJobs screen="ladder" label="Rung jobs" />
            <Button size="sm" loading={busy === 'simulate'} disabled={!rung || !chosen.size} onClick={simulate}>
              <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate {chosen.size}
            </Button>
            <Button size="sm" variant="outline" loading={judging} disabled={!rungTrials.length || judging} onClick={judge} title="Judge by absolute Sharpe, then higher sign-adjusted fitness and lower turnover within each Sharpe band">
              <Scale className="h-3.5 w-3.5" aria-hidden="true" /> Judge {rungTrials.length || ''}
            </Button>
            <Button size="sm" variant="outline" disabled={!parentCount || !rung || building || judging} loading={building && !!judged} onClick={() => rung && build(parents.map((parent) => parent.trialId), rung.rung + 1)}>
              <ArrowUpRight className="h-3.5 w-3.5" aria-hidden="true" /> {picked.length ? 'Wrap selected' : 'Wrap the best'} {parentCount || ''}
            </Button>
            {onOpenQueue ? <Button size="sm" variant="ghost" onClick={onOpenQueue}>Queue</Button> : null}
          </span>
        </div>
        {parentCount ? <div className="flex shrink-0 flex-wrap items-start gap-2 text-xs text-md">
          <details className="min-w-0 flex-1">
            <summary className="cursor-pointer">Next rung parents · {picked.length ? 'manual selection' : 'ranked results'}</summary>
            <ol className="ml-5 max-h-28 list-decimal overflow-y-auto">{parents.map((parent) => <li key={parent.trialId}><code className="break-all">{parent.signedExpression ?? parent.expression}</code></li>)}</ol>
          </details>
          {picked.length ? <Button size="sm" variant="ghost" disabled={building} onClick={() => setParentIds([])}>Use ranked results</Button> : null}
        </div> : null}
        {rung?.notes.length ? <Callout tone="accent" className="shrink-0 text-xs">{rung.notes.join(' · ')}</Callout> : null}
        {target && target.reversed ? (
          <Callout tone="gold" className="shrink-0 text-xs">
            Target reached negated: <span className="font-data">{target.expression}</span> (Sharpe {fmt(target.sharpe)}, fitness {fmt(target.fitness)}) passes as <span className="font-data">{target.signedExpression}</span>. Simulate the negation to have the alpha itself.{' '}
            <Button size="sm" variant="accent" loading={busy === 'extra'} onClick={() => target.signedExpression && queue([{ expression: target.signedExpression, label: `ladder rung ${rung?.rung ?? 0}: negation` }])}>
              Simulate the negation
            </Button>
          </Callout>
        ) : target ? (
          <Callout tone="success" className="shrink-0 text-xs">
            Target reached: <span className="font-data">{target.expression}</span> (Sharpe {fmt(target.sharpe)}, fitness {fmt(target.fitness)}). Move it forward: try it in other neutralizations and universes, then submit (the review runs BRAIN's checks, correlations and robustness first).{' '}
            <Button size="sm" variant="outline" onClick={() => setSweepOpen(true)}>
              <Layers className="h-3.5 w-3.5" aria-hidden="true" /> Other settings
            </Button>{' '}
            <AlphaActions alphaId={target.alphaId} expression={target.expression} passes={target.passes} />
          </Callout>
        ) : null}
        <Tabs<'expressions' | 'left' | 'results'>
          className="shrink-0"
          value={tab}
          onChange={(next) => { setTab(next); setPage(0); }}
          label="Rung"
          tabs={[
            { value: 'expressions', label: 'Expressions', icon: ListChecks, badge: rung ? <Badge variant="neutral">{rung.items.length}</Badge> : undefined },
            { value: 'left', label: 'Left out', icon: TriangleAlert, badge: rung?.skipped.length ? <Badge variant="neutral">{rung.skipped.length}</Badge> : undefined },
            { value: 'results', label: 'Results', icon: Scale, badge: judged ? <Badge variant="neutral">{shown.length}</Badge> : undefined },
          ]}
        />
        {pageCount > 1 ? <div className="flex shrink-0 items-center justify-end gap-2 text-xs text-md" aria-label="Rung pages">
          <Button size="sm" variant="ghost" disabled={activePage === 0} onClick={() => setPage(activePage - 1)}>Previous</Button>
          <span>{from + 1}–{Math.min(to, rowCount)} of {rowCount}</span>
          <Button size="sm" variant="ghost" disabled={activePage + 1 === pageCount} onClick={() => setPage(activePage + 1)}>Next</Button>
        </div> : null}
        <div className="min-h-0 flex-1 overflow-y-auto border border-border">
          {tab === 'expressions' ? (
            rung?.items.length ? (
              <ul aria-label="Rung expressions">
                <li className="flex items-center gap-2 border-b border-border bg-s2 px-2 py-1 text-[11px] text-lo">
                  <input type="checkbox" checked={chosen.size === rung.items.length} onChange={(e) => setChosen(new Set(e.target.checked ? rung.items.map((_, i) => i) : []))} aria-label="Choose all" />
                  {chosen.size} of {rung.items.length} chosen · each one simulation
                </li>
                {rung.items.slice(from, to).map((it, row) => {
                  const i = from + row;
                  return (
                  <li key={it.canonicalHash} className="border-b border-border last:border-b-0">
                    <label className="flex cursor-pointer items-start gap-2 px-2 py-1.5 hover:bg-s2">
                      <input type="checkbox" className="mt-0.5" checked={chosen.has(i)} onChange={() => setChosen((s) => { const n = new Set(s); if (n.has(i)) n.delete(i); else n.add(i); return n; })} />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate font-data text-[11px] text-hi" title={it.expression}>{it.expression}</span>
                        <span className="block truncate text-[11px] text-lo">{it.operator}{it.category ? ` · ${it.category}` : ''}{it.window ? ` · ${it.window} days` : ''}{it.parent ? ' · wraps a result' : ` · on ${it.input}`}{it.note ? ` · ${it.note}` : ''}</span>
                      </span>
                    </label>
                  </li>
                  );
                })}
              </ul>
            ) : (
              <p className="p-3 text-xs text-lo">Choose fields and build rung 0: every operator the account may use, each on its own as BRAIN's signature lists it, with lookbacks turning through the field's cadence (5 to 252 days for daily data), partners only transformations of the same field. Calls that make no sense for the data are left out with the reason.</p>
            )
          ) : null}
          {tab === 'left' ? (
            rung?.skipped.length ? (
              <ul aria-label="Left out">
                {rung.skipped.slice(from, to).map((s, i) => (
                  <li key={`${s.operator}-${s.input}-${i}`} className="border-b border-border px-2 py-1.5 text-[11px] last:border-b-0">
                    <span className="font-data text-hi">{s.operator}</span> <span className="text-lo">on {s.input}:</span> <span className="text-mid">{s.reason}</span>
                  </li>
                ))}
              </ul>
            ) : <p className="p-3 text-xs text-lo">Nothing was left out.</p>
          ) : null}
          {tab === 'results' ? (
            shown.length ? (
              <table className="w-full table-fixed text-[11px]">
                <thead className="sticky top-0 bg-s2 text-left text-lo">
                  <tr>
                    <th className="w-8 px-2 py-1 font-normal">#</th>
                    <th className="px-2 py-1 font-normal">Expression</th>
                    <th className="w-12 px-1 py-1 text-center font-normal" title="Choose which results to wrap in the next rung">Wrap</th>
                    <th className="w-16 px-2 py-1 text-right font-normal" aria-sort="descending" title="Absolute Sharpe. Negative results are ranked as their negation.">Sharpe</th>
                    <th className="w-16 px-2 py-1 text-right font-normal" title="Fitness with the sign applied for negated results">Fitness</th>
                    <th className="w-20 px-2 py-1 text-right font-normal">Turnover</th>
                    <th className="w-36 px-2 py-1 font-normal">Verdict</th>
                    <th className="w-40 px-2 py-1 font-normal"><span className="sr-only">Actions</span></th>
                  </tr>
                </thead>
                <tbody>
                  {shown.slice(from, to).map((j, index) => (
                    <tr key={j.trialId} className={cn('border-t border-border', nextParentIds.has(j.trialId) && 'bg-accent/5')}>
                      <td className="px-2 py-1 font-data text-lo">{from + index + 1}</td>
                      <td className="truncate px-2 py-1 font-data text-hi" title={j.expression ?? ''}>{j.expression ?? j.trialId}</td>
                      <td className="px-1 py-1 text-center">
                        <input type="checkbox" checked={pickedIds.has(j.trialId)} disabled={building || judging}
                          aria-label={`Wrap result ${from + index + 1}: ${j.expression ?? j.trialId}`}
                          onChange={(event) => {
                            const checked = event.target.checked;
                            setParentIds((ids) => checked ? [...ids, j.trialId] : ids.filter((id) => id !== j.trialId));
                          }} />
                      </td>
                      <td className="px-2 py-1 text-right font-data" title={j.reversed ? `As simulated: ${fmt(j.sharpe)}` : undefined}>{fmt(Math.abs(j.sharpe))}</td>
                      <td className="px-2 py-1 text-right font-data" title={j.reversed ? `As simulated: ${fmt(j.fitness)}` : undefined}>{fmt(rankingFitness(j))}</td>
                      <td className="px-2 py-1 text-right font-data">{j.turnover == null ? '—' : `${Math.round(j.turnover * 100)}%`}</td>
                      <td className="truncate px-2 py-1 text-mid">
                        {j.reversed ? <span className="text-gold-ink" title={j.signedExpression ?? undefined}>Ranked as negation</span> : j.passes ? <span className="text-success">passes</span> : <span title={j.repair ?? ''}>fails {j.fails.join(', ')}</span>}
                      </td>
                      <td className="px-1 py-0.5 text-right">
                        {j.reversed && j.signedExpression ? (
                          <span className="inline-flex items-center gap-0.5">
                            <AlphaActions expression={j.signedExpression} submit={false} open={false} />
                            <Button size="sm" variant="ghost" className="h-6 px-1.5 text-[11px]" disabled={busy !== null} onClick={() => queue([{ expression: j.signedExpression as string, label: `ladder rung ${rung?.rung ?? 0}: negation` }])} title="Simulate its negation, which is what passes">
                              Negate
                            </Button>
                          </span>
                        ) : (
                          <AlphaActions alphaId={j.alphaId} expression={j.expression} passes={j.passes} turnover={j.turnover} returns={j.returns} drawdown={j.drawdown} />
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : <p className="p-3 text-xs text-lo">{judged ? 'No trusted results with a Sharpe for this rung.' : rungTrials.length ? `${rungTrials.length} simulation(s) of this rung are in the Queue: judge them once their results are in.` : 'Simulate the rung, then judge it.'}</p>
          ) : null}
        </div>
        {judged && pending ? <p className="shrink-0 text-[11px] text-lo">{pending} still simulating: judge again once they finish.</p> : null}
      </Card>
      <Drawer open={scopeOpen} title="Scope" subtitle="Where the fields come from, and the settings every rung simulates in" onClose={() => setScopeOpen(false)}>
        <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
      </Drawer>
      <Drawer open={fieldsOpen && !!scope} title="Data fields" subtitle="The fields the Ladder runs, with one crowding rule that decides which qualify — sample as many as you like" onClose={() => setFieldsOpen(false)}>
        {scope ? (
          <div className="grid min-w-0 gap-3">
            <div className="flex flex-wrap items-center gap-1.5 text-[11px] text-md" role="group" aria-label="Which fields the Ladder takes">
              <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Fields used by</span>
              <NativeSelect className="h-7 w-auto py-0 text-[11px]" value={rule.by} onChange={(e) => setRule({ by: e.target.value as LadderFieldRule['by'] })} aria-label="Judge crowding by">
                <option value="either">users or alphas</option>
                <option value="users">users</option>
                <option value="alphas">alphas</option>
                <option value="both">users and alphas</option>
              </NativeSelect>
              {rule.by !== 'alphas' ? (
                <label className="flex items-center gap-1">
                  users ≤ <Input className="h-7 w-16 px-1 text-[11px]" type="number" min={0} value={rule.maxUsers} onChange={(e) => setRule({ maxUsers: Math.max(0, Math.round(Number(e.target.value) || 0)) })} aria-label="Most researchers" />
                </label>
              ) : null}
              {rule.by !== 'users' ? (
                <label className="flex items-center gap-1">
                  alphas ≤ <Input className="h-7 w-20 px-1 text-[11px]" type="number" min={0} value={rule.maxAlphas} onChange={(e) => setRule({ maxAlphas: Math.max(0, Math.round(Number(e.target.value) || 0)) })} aria-label="Most alphas" />
                </label>
              ) : null}
              <label className="flex items-center gap-1">
                value ≥ <Input className="h-7 w-16 px-1 text-[11px]" type="number" step={0.1} value={rule.minValueScore ?? ''} placeholder="any" onChange={(e) => setRule({ minValueScore: e.target.value === '' ? null : Number(e.target.value) })} aria-label="Least dataset value score" />
              </label>
            </div>
            <MatrixFieldPicker
              allowSample
              max={Infinity}
              selectAll
              scope={scope}
              value={fields}
              onChange={setFields}
              kinds={['MATRIX', 'VECTOR']}
              remember="workbench.ladder.dataset"
              crowdFilter={false}
              note="Choose the data fields the Ladder starts from."
              only={{ test: (f) => fitsRule(f, rule), hidden: `outside your rule are hidden: the Ladder takes fields ${describeRule(rule)}, and pairs each only with transformations of itself` }}
              suggest
              valueFilter={false}
            />
          </div>
        ) : null}
      </Drawer>
      <Drawer
        open={sweepOpen && !!target && !!settings}
        title="Other settings"
        subtitle="The result that reached the target, in other neutralizations and universes of the region"
        onClose={() => setSweepOpen(false)}
        footer={
          settings && target ? (
            <Button
              variant="accent"
              loading={busy === 'extra'}
              disabled={sweepSettings(settings, sweep).length < 2}
              onClick={() => {
                void queue([{ expression: target.expression ?? '', label: `ladder sweep` }], sweepSettings(settings, sweep).slice(1));
                setSweepOpen(false);
              }}
            >
              Simulate in {Math.max(0, sweepSettings(settings, sweep).length - 1)} other setting(s)
            </Button>
          ) : null
        }
      >
        {settings ? <SweepPicker base={settings} value={sweep} onChange={setSweep} /> : null}
        <p className="mt-3 text-xs text-lo">Each setting is one simulation, judged with the rung: Judge again once they finish, and submit the best from its row.</p>
      </Drawer>
    </div>
  );
}
