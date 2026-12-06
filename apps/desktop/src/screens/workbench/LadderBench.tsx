import { useEffect, useMemo, useState } from 'react';
import toast from 'react-hot-toast';
import { Badge, Button, Callout, Card, Checkbox, Input, NativeSelect, Tabs, Textarea, cn } from '@pitwall/ui';
import { ArrowUpRight, Dna, Layers, ListChecks, Play, Rocket, Scale, Search, Shuffle, TriangleAlert } from 'lucide-react';
import { api, errorMessage, type CatalogScope, type LadderEngineer, type LadderFieldRule, type LadderSpec, type ScopeField, type ManualRequest, type OperatorChoice, type OperatorStanding, type Rung, type TrialJudged } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { DEFAULT_LADDER } from '../../lib/ladderDefaults';
import { remember, runJob, useJob } from '../../lib/kept';
import { useSimContext } from '../../lib/simContext';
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
  { value: 'unused', label: 'Unused this quarter', hint: 'Operators no alpha you submitted this quarter uses (Genius counts distinct operators)' },
];

const DEFAULT_RULE: LadderFieldRule = { by: 'either', maxUsers: 0, maxAlphas: 0, minValueScore: null };
const DEFAULT_ENGINEER: LadderEngineer = { expression: '', fields: true, operators: true, lookbacks: true, mode: 'one', sameFamily: false, seed: 1, sample: null, onlyOps: [] };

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

/**
 * The Operator Ladder, by hand: fields through every operator the account has (rung 0), simulated
 * under one hypothesis, judged by fitness then Sharpe (results that cannot be trusted are left out),
 * and the best wrapped by every operator again, rung by rung. The same ladder runs by itself as a
 * campaign.
 */
export function LadderBench({ onOpenQueue, onOpenMissions }: { onOpenQueue?: () => void; onOpenMissions?: () => void }) {
  const [settings, setSettings] = useSimContext('REGULAR');
  const [fields, setFields] = useRemembered<string[]>('workbench.ladder.fields', []);
  // Rung 0 from fields, or bred from your own expression.
  const [source, setSource] = useRemembered<'fields' | 'expression'>('workbench.ladder.source', 'fields');
  const [engStored, setEng] = useRemembered<LadderEngineer>('workbench.ladder.engineer', DEFAULT_ENGINEER);
  const eng: LadderEngineer = { ...DEFAULT_ENGINEER, ...engStored };
  const setE = (patch: Partial<LadderEngineer>) => setEng({ ...eng, ...patch });
  const breeding = source === 'expression';
  const [spec, setSpec] = useRemembered<LadderSpec>('workbench.ladder.spec', DEFAULT_LADDER);
  const [windowsText, setWindowsText] = useRemembered('workbench.ladder.windows', '');
  const [rung] = useRemembered<Rung | null>('workbench.ladder.rung', null);
  const [chosen, setChosen] = useState<Set<number>>(new Set());
  const [rungTrials, setRungTrials] = useRemembered<string[]>('workbench.ladder.trials', []);
  // A rung built or judged while you were elsewhere is here when you come back.
  const [judged] = useRemembered<TrialJudged[] | null>('workbench.ladder.judged', null);
  const building = useJob('ladder.rung');
  const judging = useJob('ladder.judge');
  const [standing, setStanding] = useState<OperatorStanding | null>(null);
  const [tab, setTab] = useRemembered<'expressions' | 'left' | 'results'>('workbench.ladder.tab', 'expressions');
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
  // The operators written in the expression, to pick which ones to engineer.
  const exprOps = useMemo(() => [...new Set(eng.expression.match(/[a-z_][a-z0-9_]*(?=\s*\()/gi) ?? [])], [eng.expression]);

  useEffect(() => {
    api.operatorStanding().then(setStanding).catch(() => setStanding(null));
  }, []);
  useEffect(() => setChosen(new Set((rung?.items ?? []).map((_, i) => i))), [rung]);

  async function build(wrap: string[], number: number, bred: LadderEngineer = eng) {
    if (!settings) return;
    try {
      const engineer = breeding && !wrap.length ? bred : null;
      await runJob('ladder.rung', () => api.ladderRung({ settings, fields, wrap, spec: effective, rung: number, engineer }), (r) => {
        remember('workbench.ladder.rung', r);
        remember('workbench.ladder.judged', null);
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
    try {
      const requests: ManualRequest[] = items.map((i) => ({ expression: i.expression, settings, label: `ladder rung ${rung.rung}: ${i.operator}`, hypothesisId: hypothesis.effective, kind: 'REGULAR' }) as ManualRequest);
      const q = await api.simQueue(requests, false);
      const sent = q.filter((x) => x.trialId).map((x) => x.trialId as string);
      const refused = q.filter((x) => x.error);
      setRungTrials(sent);
      toast.success(`Rung ${rung.rung}: ${sent.length} queued${refused.length ? ` · ${refused.length} not sent: ${refused[0].error}` : ''}`, { id: 'ladder', duration: 8000 });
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
      const d = await api.missionPlan(`Operator Ladder on ${fields.join(', ')} in ${settings.region} ${settings.universe}`);
      const plan = { ...d.plan };
      const first = plan.campaigns[0];
      if (!first) throw new Error('the plan has no campaign to make a ladder of');
      plan.campaigns = [{ ...first, name: `Operator Ladder: ${fields.slice(0, 3).join(', ')}${fields.length > 3 ? '…' : ''}`, objective: 'Fields through every operator; the best wrapped again, rung by rung, until the target, the budget or a rung that improves nothing', spec: { ...first.spec, kind: 'ladder', fields, ladder: effective, scope: { instrumentType: settings.instrumentType, region: settings.region, delay: settings.delay, universe: settings.universe } } }];
      await api.missionSavePlan(d.mission.id, plan);
      toast.success('A ladder campaign is planned: review and start it in Missions', { id: 'ladder', duration: 8000 });
      onOpenMissions?.();
    } catch (e) {
      toast.error(errorMessage(e), { id: 'ladder' });
    } finally {
      setBusy(null);
    }
  }

  const ranked = (judged ?? []).filter((j) => j.rank != null);
  const best = ranked.slice(0, Math.max(1, effective.topK));
  // Shown trusted-and-highest-Sharpe first: a trusted, finished result outranks an untrusted or
  // still-running one, then by Sharpe descending, then fitness.
  const shown = useMemo(() => {
    const trusted = (j: TrialJudged) => !j.unreliable && j.state === 'done';
    return [...(judged ?? [])].sort(
      (a, b) =>
        Number(trusted(b)) - Number(trusted(a)) ||
        (b.sharpe ?? -Infinity) - (a.sharpe ?? -Infinity) ||
        (b.fitness ?? -Infinity) - (a.fitness ?? -Infinity),
    );
  }, [judged]);
  const target = (judged ?? []).find((j) => j.meetsTarget);
  const pending = (judged ?? []).filter((j) => j.state !== 'done' && j.state !== 'failed' && j.state !== 'cancelled').length;
  const set = (patch: Partial<LadderSpec>) => setSpec({ ...effective, ...patch });

  return (
    <div className="grid h-full min-h-0 grid-rows-[minmax(0,1fr)] gap-3 xl:grid-cols-[minmax(320px,2fr)_minmax(0,3fr)]">
      <Card className="flex min-h-0 min-w-0 flex-col gap-2 overflow-y-auto p-3">
        <div className="flex shrink-0 items-center gap-2">
          <span className="min-w-0">
            <span className="inline-flex border border-border" role="radiogroup" aria-label="Start from">
              {(['fields', 'expression'] as const).map((v) => (
                <button key={v} type="button" role="radio" aria-checked={source === v} onClick={() => setSource(v)} className={cn('ah-focus-ring h-7 px-2.5 text-[11px] font-semibold uppercase tracking-wider', source === v ? 'bg-accent-solid text-inv' : 'text-md hover:bg-s2')}>
                  {v === 'fields' ? 'From fields' : 'Your expression'}
                </button>
              ))}
            </span>
            <span className="mt-1 block truncate text-[11px] text-lo">{settings ? settingsSummary(settings) : 'Choose the scope'}</span>
          </span>
          <Button size="sm" variant="ghost" className="ml-auto shrink-0" onClick={() => setScopeOpen(true)}>Change scope</Button>
        </div>
        {breeding ? (
          <div className="grid shrink-0 gap-2 border border-border p-2">
            <Textarea className="min-h-[52px] font-data text-[11px]" rows={2} placeholder="Your expression, e.g. rank(ts_mean(fnd6_sales, 63))" value={eng.expression} onChange={(e) => setE({ expression: e.target.value })} aria-label="Your expression" spellCheck={false} />
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px]">
              <Checkbox checked={eng.fields} onChange={(e) => setE({ fields: e.target.checked })} label="Swap fields" title="Its data field(s) swapped for the fields you choose below, or every field your rule lets in, best suggested first" />
              <Checkbox checked={eng.operators} onChange={(e) => setE({ operators: e.target.checked })} label="Replace operators" title="Its operators replaced by others of the chosen set (below) that do the same kind of thing, keywords as each operator's rule says" />
              <Checkbox checked={eng.lookbacks} onChange={(e) => setE({ lookbacks: e.target.checked })} label="Lookbacks by cadence" title="A swapped-in field's lookbacks set by how often it changes: quarterly or sparse data gets longer windows (5 days on daily data becomes 63 on quarterly)" />
              <Checkbox checked={eng.sameFamily} onChange={(e) => setE({ sameFamily: e.target.checked })} label="Same family" title="Time series for time series, group for group…" />
            </div>
            {eng.operators && exprOps.length ? (
              <div className="flex flex-wrap items-center gap-1 text-[11px]" role="group" aria-label="Operators to engineer">
                <span className="mr-1 text-lo" title="Replace only the operators you pick; none picked: every operator in the expression">Engineer</span>
                {exprOps.map((op) => {
                  const on = (eng.onlyOps ?? []).includes(op);
                  return (
                    <button key={op} type="button" aria-pressed={on}
                      className={cn('ah-focus-ring h-6 border px-2 font-data', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}
                      onClick={() => setE({ onlyOps: on ? (eng.onlyOps ?? []).filter((x) => x !== op) : [...(eng.onlyOps ?? []), op] })}
                      title={on ? `${op} is engineered` : `engineer ${op} only`}>
                      {op}
                    </button>
                  );
                })}
                <span className="text-lo">· {(eng.onlyOps ?? []).length ? 'the rest left as written' : 'all operators'}</span>
              </div>
            ) : null}
            <div className="flex flex-wrap items-center gap-2 text-[11px] text-lo">
              <NativeSelect className="h-7 w-auto py-0 text-[11px]" value={eng.mode} onChange={(e) => setE({ mode: e.target.value as LadderEngineer['mode'] })} aria-label="How many changes each">
                <option value="one">One change each</option>
                <option value="all">Every change at once</option>
              </NativeSelect>
              <Button size="sm" variant="ghost" className="h-7 px-2" onClick={() => setE({ seed: eng.seed + 1 })} title="Another draw of operator replacements">
                <Shuffle className="h-3.5 w-3.5" aria-hidden="true" /> New draw
              </Button>
            </div>
          </div>
        ) : null}
        <div className="flex shrink-0 items-center gap-2">
          <Button size="sm" variant="outline" className="h-8 min-w-0 flex-1 justify-start" disabled={!scope} onClick={() => setFieldsOpen(true)} title="Choose the data fields the Ladder runs, and the single crowding rule that decides which qualify">
            <Search className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span className="truncate">{fields.length ? `${fields.length} field${fields.length === 1 ? '' : 's'} chosen` : breeding ? 'Choose fields to swap in (optional)' : 'Choose data fields'}</span>
          </Button>
          <span className="shrink-0 truncate text-[10px] text-lo" title={`The Ladder takes fields ${describeRule(rule)}`}>{describeRule(rule)}</span>
        </div>
        <div className="grid shrink-0 grid-cols-2 gap-2">
          <label className="col-span-2 grid gap-1">
            <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Operators</span>
            <NativeSelect value={effective.operators} onChange={(e) => set({ operators: e.target.value as OperatorChoice })} aria-label="Operators">
              {CHOICES.map((c) => <option key={c.value} value={c.value} title={c.hint}>{c.label}</option>)}
            </NativeSelect>
            <span className="text-[11px] text-lo">{CHOICES.find((c) => c.value === effective.operators)?.hint}{standing ? ` · ${standing.runnable} operators the ladder can run here, ${standing.audit.unused.length} unused in ${standing.audit.quarter}` : ''}</span>
          </label>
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
          {breeding ? (
            <Button size="sm" loading={building} disabled={!eng.expression.trim() || !settings || building || !(eng.fields || eng.operators)} onClick={() => build([], 0)}>
              <Dna className="h-3.5 w-3.5" aria-hidden="true" /> Breed rung 0
            </Button>
          ) : (
            <Button size="sm" loading={building} disabled={!fields.length || !settings || building} onClick={() => build([], 0)}>
              <Layers className="h-3.5 w-3.5" aria-hidden="true" /> Build rung 0
            </Button>
          )}
          <Button size="sm" variant="outline" loading={busy === 'campaign'} disabled={!fields.length || !settings || breeding} onClick={campaign} title={breeding ? 'A campaign starts from fields; breed and simulate rung 0 here, then wrap the best' : 'Plan an Operator Ladder campaign that runs every rung by itself; you review and start it in Missions'}>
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
            <Button size="sm" loading={busy === 'simulate'} disabled={!rung || !chosen.size} onClick={simulate}>
              <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate {chosen.size}
            </Button>
            <Button size="sm" variant="outline" loading={judging} disabled={!rungTrials.length || judging} onClick={judge} title="Judge this rung's simulations: trusted results ranked by fitness, then Sharpe">
              <Scale className="h-3.5 w-3.5" aria-hidden="true" /> Judge {rungTrials.length || ''}
            </Button>
            <Button size="sm" variant="outline" disabled={!best.length || !rung || building} loading={building && !!judged} onClick={() => build(best.map((b) => b.trialId), (rung?.rung ?? 0) + 1)} title={target ? `The target is reached; wrap the best ${best.length} again to test further` : `Every operator around the best ${best.length} of this rung`}>
              <ArrowUpRight className="h-3.5 w-3.5" aria-hidden="true" /> Wrap the best {best.length || ''}
            </Button>
            {onOpenQueue ? <Button size="sm" variant="ghost" onClick={onOpenQueue}>Queue</Button> : null}
          </span>
        </div>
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
          onChange={setTab}
          label="Rung"
          tabs={[
            { value: 'expressions', label: 'Expressions', icon: ListChecks, badge: rung ? <Badge variant="neutral">{rung.items.length}</Badge> : undefined },
            { value: 'left', label: 'Left out', icon: TriangleAlert, badge: rung?.skipped.length ? <Badge variant="neutral">{rung.skipped.length}</Badge> : undefined },
            { value: 'results', label: 'Results', icon: Scale, badge: judged ? <Badge variant="neutral">{ranked.length}</Badge> : undefined },
          ]}
        />
        <div className="min-h-0 flex-1 overflow-y-auto border border-border">
          {tab === 'expressions' ? (
            rung?.items.length ? (
              <ul aria-label="Rung expressions">
                <li className="flex items-center gap-2 border-b border-border bg-s2 px-2 py-1 text-[11px] text-lo">
                  <input type="checkbox" checked={chosen.size === rung.items.length} onChange={(e) => setChosen(new Set(e.target.checked ? rung.items.map((_, i) => i) : []))} aria-label="Choose all" />
                  {chosen.size} of {rung.items.length} chosen · each one simulation
                </li>
                {rung.items.map((it, i) => (
                  <li key={it.canonicalHash} className="border-b border-border last:border-b-0">
                    <label className="flex cursor-pointer items-start gap-2 px-2 py-1.5 hover:bg-s2">
                      <input type="checkbox" className="mt-0.5" checked={chosen.has(i)} onChange={() => setChosen((s) => { const n = new Set(s); if (n.has(i)) n.delete(i); else n.add(i); return n; })} />
                      <span className="min-w-0 flex-1">
                        <span className="block truncate font-data text-[11px] text-hi" title={it.expression}>{it.expression}</span>
                        <span className="block truncate text-[11px] text-lo">{it.operator}{it.category ? ` · ${it.category}` : ''}{it.window ? ` · ${it.window} days` : ''}{it.parent ? ' · wraps a result' : ` · on ${it.input}`}{it.note ? ` · ${it.note}` : ''}</span>
                      </span>
                    </label>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="p-3 text-xs text-lo">Choose fields and build rung 0: every operator the account may use, each on its own as BRAIN's signature lists it, with lookbacks turning through the field's cadence (5 to 252 days for daily data), partners only transformations of the same field. Calls that make no sense for the data are left out with the reason.</p>
            )
          ) : null}
          {tab === 'left' ? (
            rung?.skipped.length ? (
              <ul aria-label="Left out">
                {rung.skipped.map((s, i) => (
                  <li key={`${s.operator}-${s.input}-${i}`} className="border-b border-border px-2 py-1.5 text-[11px] last:border-b-0">
                    <span className="font-data text-hi">{s.operator}</span> <span className="text-lo">on {s.input}:</span> <span className="text-mid">{s.reason}</span>
                  </li>
                ))}
              </ul>
            ) : <p className="p-3 text-xs text-lo">Nothing was left out.</p>
          ) : null}
          {tab === 'results' ? (
            judged?.length ? (
              <table className="w-full table-fixed text-[11px]">
                <thead className="sticky top-0 bg-s2 text-left text-lo">
                  <tr>
                    <th className="w-8 px-2 py-1 font-normal">#</th>
                    <th className="px-2 py-1 font-normal">Expression</th>
                    <th className="w-16 px-2 py-1 text-right font-normal">Sharpe</th>
                    <th className="w-16 px-2 py-1 text-right font-normal">Fitness</th>
                    <th className="w-20 px-2 py-1 text-right font-normal">Turnover</th>
                    <th className="w-36 px-2 py-1 font-normal">Verdict</th>
                    <th className="w-40 px-2 py-1 font-normal"><span className="sr-only">Actions</span></th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map((j) => (
                    <tr key={j.trialId} className={cn('border-t border-border', j.rank != null && j.rank <= effective.topK && 'bg-accent/5')}>
                      <td className="px-2 py-1 font-data text-lo">{j.rank ?? '—'}</td>
                      <td className="truncate px-2 py-1 font-data text-hi" title={j.expression ?? ''}>{j.expression ?? j.trialId}</td>
                      <td className="px-2 py-1 text-right font-data">{fmt(j.sharpe)}</td>
                      <td className="px-2 py-1 text-right font-data">{fmt(j.fitness)}</td>
                      <td className="px-2 py-1 text-right font-data">{j.turnover == null ? '—' : `${Math.round(j.turnover * 100)}%`}</td>
                      <td className="truncate px-2 py-1 text-mid">
                        {j.unreliable ? <span className="text-danger" title={j.unreliable}>not trusted</span> : j.state !== 'done' ? <span className="text-lo">{j.state}</span> : j.reversed ? <span className="text-gold-ink" title={`Ranked as its negation: ${j.signedExpression ?? ''}`}>negative: negate it</span> : j.passes ? <span className="text-success">passes</span> : <span title={j.repair ?? ''}>fails {j.fails.join(', ')}</span>}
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
                          <AlphaActions alphaId={j.alphaId} expression={j.expression} passes={j.passes && !j.unreliable} submit={j.state === 'done'} turnover={j.turnover} returns={j.returns} drawdown={j.drawdown} />
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : <p className="p-3 text-xs text-lo">{rungTrials.length ? `${rungTrials.length} simulation(s) of this rung are in the Queue: judge them once their results are in.` : 'Simulate the rung, then judge it.'}</p>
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
              scope={scope}
              value={fields}
              onChange={setFields}
              kinds={['MATRIX', 'VECTOR']}
              remember="workbench.ladder.dataset"
              max={breeding ? 40 : Infinity}
              crowdFilter={false}
              note={breeding ? 'the fields to swap in; with none chosen, every field your rule lets in.' : 'the ladder runs data fields; groups are what group operators group by.'}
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
