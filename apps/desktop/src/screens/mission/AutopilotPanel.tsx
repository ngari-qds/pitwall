import { useCallback, useEffect, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, EmptyState, Field, Input, Progress, StatTile, Tabs, Textarea, ToggleRow, cn } from '@pitwall/ui';
import { Pause, Play, Plus, Square, Trash2 } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type AutopilotAction, type AutopilotCharter, type AutopilotStatus, type DataStrategy } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { CrewRoom } from './CrewRoom';
import { StatusBadge, fmtTime } from './shared';
import { ConcurrencyChip } from '../../components/Concurrency';
import { AnyScopeDataPicker } from '../../components/DataPicker';
import { AiNotice, useCrew } from '../../components/AiNotice';
import { useScreenActive } from '../../lib/screenActive';
import { openMissions, openQueue } from '../../lib/intent';

const METHODS: { value: DataStrategy; label: string }[] = [
  { value: 'balanced', label: 'Balanced' },
  { value: 'valueScore', label: 'Value score' },
  { value: 'leastCrowded', label: 'Least crowded' },
  { value: 'pyramidMultiplier', label: 'Pyramid multiplier' },
  { value: 'coverage', label: 'Coverage' },
  { value: 'uniform', label: 'Uniform' },
];

export const DEFAULT_CHARTER: AutopilotCharter = {
  goal: 'Distinct, submittable alphas in the pyramids this account covers least',
  targetShortlisted: 5,
  maxSims: 1000,
  simsPerMission: 200,
  simsPerDay: 1000,
  maxMissions: 8,
  maxHours: 168,
  maxAiTokens: 400_000,
  stopAfterDryMissions: 3,
  regions: [],
  categories: [],
  dataStrategies: [],
  sources: null,
  structures: [],
  useAi: true,
  superalphas: false,
  superOwn: null,
  hypotheses: true,
};

/** What the engine would refuse, checked as you type. */
function problems(c: AutopilotCharter): string[] {
  const p: string[] = [];
  if (!c.goal.trim()) p.push('the goal is empty');
  if (c.targetShortlisted < 1) p.push('the target must be at least one shortlisted candidate');
  if (c.maxSims < 20 || c.simsPerMission < 20) p.push('budgets below 20 simulations cannot fund a mission');
  if (c.simsPerMission > c.maxSims) p.push('a mission cannot have more simulations than the whole autopilot');
  if (c.maxMissions < 1 || c.maxHours <= 0 || c.simsPerDay < 1) p.push('missions, hours and simulations per day must be above zero');
  if (c.stopAfterDryMissions < 1) p.push('stop after at least one mission without progress');
  if (c.superalphas && (c.superOwn === null || c.superOwn === undefined)) p.push('choose self or non-self SuperAlphas');
  return p;
}

/** Self SuperAlphas (only your alphas: every selection keeps `own`) or non-self; nothing until chosen. */
export function SelfChoice({ value, onChange }: { value: boolean | null; onChange: (v: boolean) => void }) {
  const opt = (v: boolean, label: string, hint: string) => (
    <button
      type="button"
      role="radio"
      aria-checked={value === v}
      onClick={() => onChange(v)}
      className={cn('ah-focus-ring grid gap-0.5 border px-2.5 py-1.5 text-left', value === v ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
    >
      <span className="text-xs font-semibold text-hi">{label}</span>
      <span className="text-[10px] leading-snug text-md">{hint}</span>
    </button>
  );
  return (
    <div className="grid gap-1">
      <div className="grid grid-cols-2 gap-1.5" role="radiogroup" aria-label="Self or non-self SuperAlphas">
        {opt(true, 'Self', 'only your alphas: every selection has `own &&`')}
        {opt(false, 'Non-self', 'no `own` condition in the selections')}
      </div>
      {value === null ? <p className="text-[11px] text-danger-ink">Choose one: no SuperAlpha research starts until you do.</p> : null}
    </div>
  );
}

const list = (v: string) => v.split(',').map((s) => s.trim()).filter(Boolean);
const num = (v: string, fallback: number) => (v !== '' && Number.isFinite(Number(v)) ? Number(v) : fallback);

type CharterTab = 'goal' | 'budgets' | 'bounds' | 'methods';

/** The autopilot's charter: goal and stopping point, budgets, boundaries and methods. */
function CharterEditor({ value, onChange }: { value: AutopilotCharter; onChange: (c: AutopilotCharter) => void }) {
  const [tab, setTab] = useState<CharterTab>('goal');
  const c = value;
  const set = (patch: Partial<AutopilotCharter>) => onChange({ ...c, ...patch });
  const mix = c.sources;
  const crew = useCrew();
  // AI on means AI: without a provider the switch is off (the engine refuses AI on without one).
  useEffect(() => {
    if (crew.crew !== null && !crew.ai && c.useAi) onChange({ ...c, useAi: false });
  }, [crew.crew, crew.ai]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div className="grid gap-4">
      <Tabs<CharterTab>
        label="Charter"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: 'goal', label: 'Goal & stop' },
          { value: 'budgets', label: 'Budgets' },
          { value: 'bounds', label: 'Boundaries' },
          { value: 'methods', label: 'Methods' },
        ]}
      />
      {tab === 'goal' ? (
        <div className="grid gap-4 md:grid-cols-3">
          <Field label="Goal" className="md:col-span-3">
            <Textarea rows={2} value={c.goal} onChange={(e) => set({ goal: e.target.value })} />
          </Field>
          <Field label="Stop at this many shortlisted">
            <Input type="number" min={1} value={c.targetShortlisted} onChange={(e) => set({ targetShortlisted: Math.max(1, Math.round(num(e.target.value, 5))) })} />
          </Field>
          <Field label="Missions without progress" hint="Stop after this many in a row">
            <Input type="number" min={1} value={c.stopAfterDryMissions} onChange={(e) => set({ stopAfterDryMissions: Math.max(1, Math.round(num(e.target.value, 3))) })} />
          </Field>
          <Field label="Hours at most">
            <Input type="number" min={1} value={c.maxHours} onChange={(e) => set({ maxHours: Math.max(1, num(e.target.value, 168)) })} />
          </Field>
        </div>
      ) : null}
      {tab === 'budgets' ? (
        <div className="grid gap-4 md:grid-cols-3">
          <Field label="Simulations in total">
            <Input type="number" min={20} value={c.maxSims} onChange={(e) => set({ maxSims: Math.max(0, Math.round(num(e.target.value, 1000))) })} />
          </Field>
          <Field label="Per mission">
            <Input type="number" min={20} value={c.simsPerMission} onChange={(e) => set({ simsPerMission: Math.max(0, Math.round(num(e.target.value, 200))) })} />
          </Field>
          <Field label="Per campaign and day" hint="On top of the reserve kept for your own work">
            <Input type="number" min={1} value={c.simsPerDay} onChange={(e) => set({ simsPerDay: Math.max(1, Math.round(num(e.target.value, 1000))) })} />
          </Field>
          <Field label="Missions at most">
            <Input type="number" min={1} value={c.maxMissions} onChange={(e) => set({ maxMissions: Math.max(1, Math.round(num(e.target.value, 8))) })} />
          </Field>
          <Field label="AI tokens at most" hint="0 keeps it on the rules">
            <Input type="number" min={0} step={10000} value={c.maxAiTokens} onChange={(e) => set({ maxAiTokens: Math.max(0, Math.round(num(e.target.value, 0))) })} />
          </Field>
          <div className="flex items-end">
            <ToggleRow label="AI crew plans, coordinates and drafts" checked={c.useAi && crew.ai} disabled={!crew.ai} onChange={(e) => set({ useAi: e.target.checked })} />
          </div>
          <p className="text-[11px] text-lo md:col-span-full">
            {c.useAi && crew.ai
              ? `On: ${crew.crew} plans every mission, chooses each next step and drafts expressions in every campaign (each checked like any other); when its tokens are spent the autopilot stops, it never carries on quietly without AI.`
              : 'Off: the rules plan and choose, and every run drafts new expressions from your operators (never one simulated before), each checked for keywords, types, arguments and what the data means before it is sent.'}
          </p>
          {c.useAi || !crew.ai ? <AiNotice className="md:col-span-full" what="Planning, coordinating and drafting expressions" always /> : null}
        </div>
      ) : null}
      {tab === 'bounds' ? (
        <div className="grid gap-4 md:grid-cols-2">
          <Field label="Regions" hint="Comma-separated; empty: any the account may use">
            <Input preserveDraft value={c.regions.join(', ')} onChange={(e) => set({ regions: [...new Set(list(e.target.value).map((r) => r.toUpperCase()))] })} placeholder="EUR, ASI" />
          </Field>
          <div className="md:col-span-2 border border-border p-3">
            <p className="mb-2 text-xs text-md">
              The data it may use. Nothing picked: the autopilot chooses from your portfolio, going for pyramids one submission from active and those untouched this quarter, never one already active.
            </p>
            <AnyScopeDataPicker
              regions={c.regions}
              onRegionsChange={(regions) => set({ regions })}
              value={{ categories: c.categories, datasets: c.datasets ?? [], fields: c.fields ?? [], datasetGroups: c.datasetGroups ?? false, rules: c.fieldRules }}
              onChange={(d) => set({ categories: d.categories, datasets: d.datasets, fields: d.fields, datasetGroups: d.datasetGroups, fieldRules: d.rules })}
            />
          </div>
          <Callout tone="accent" className="md:col-span-2">The coordinator may only start missions inside these boundaries; a decision outside them is refused and the rules decide instead. Nothing is ever submitted.</Callout>
        </div>
      ) : null}
      {tab === 'methods' ? (
        <div className="grid gap-4">
          <fieldset className="flex flex-wrap gap-4">
            <legend className="mb-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Choose data by (tried in turn; none ticked: all)</legend>
            {METHODS.map((m) => (
              <Checkbox key={m.value} label={m.label} checked={c.dataStrategies.includes(m.value)} onChange={(e) => set({ dataStrategies: e.target.checked ? [...c.dataStrategies, m.value] : c.dataStrategies.filter((x) => x !== m.value) })} />
            ))}
          </fieldset>
          <ToggleRow label="Fix the generator's sources (otherwise the default mix, or the coordinator's choice)" checked={!!mix} onChange={(e) => set({ sources: e.target.checked ? { templates: 0.4, grammar: 0.35, mutation: 0.25 } : null })} />
          {mix ? (
            <div className="grid gap-4 md:grid-cols-3">
              {(['templates', 'grammar', 'mutation'] as const).map((k) => (
                <Field key={k} label={`${k[0].toUpperCase()}${k.slice(1)} %`}>
                  <Input type="number" min={0} max={100} value={Math.round(mix[k] * 100)} onChange={(e) => set({ sources: { ...mix, [k]: Math.max(0, num(e.target.value, 0)) / 100 } })} />
                </Field>
              ))}
            </div>
          ) : null}
          <div className="grid gap-2 md:grid-cols-2">
            <div className="grid gap-1.5">
              <ToggleRow label="SuperAlphas too: every third mission combines your live alphas (where you have ten or more)" checked={c.superalphas ?? false} onChange={(e) => set({ superalphas: e.target.checked })} />
              {c.superalphas ? (
                <SelfChoice value={c.superOwn ?? null} onChange={(v) => set({ superOwn: v })} />
              ) : null}
            </div>
            <ToggleRow label="File each mission under a research hypothesis it writes (counted in Research)" checked={c.hypotheses ?? true} onChange={(e) => set({ hypotheses: e.target.checked })} />
          </div>
          <fieldset className="grid gap-2 border border-border p-3">
            <legend className="px-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Try expressions in other settings</legend>
            <div className="flex flex-wrap gap-1.5" role="radiogroup" aria-label="Sweep">
              {(
                [
                  ['agents', 'The agents choose', 'two other neutralizations and one other universe with a fetched catalog, survivors only'],
                  ['none', 'None', 'only each campaign’s own settings'],
                  ['these', 'These', 'the neutralizations and universes below'],
                ] as const
              ).map(([v, title, hint]) => {
                const mode = c.sweep == null ? 'agents' : c.sweep.universes.length || c.sweep.neutralizations.length ? 'these' : 'none';
                return (
                  <button
                    key={v}
                    type="button"
                    role="radio"
                    aria-checked={mode === v}
                    title={hint}
                    onClick={() => set({ sweep: v === 'agents' ? null : v === 'none' ? { universes: [], neutralizations: [], every: false } : { universes: c.sweep?.universes ?? [], neutralizations: c.sweep?.neutralizations.length ? c.sweep.neutralizations : ['SUBINDUSTRY'], every: c.sweep?.every ?? false } })}
                    className={cn('ah-focus-ring border px-2.5 py-1 text-xs', mode === v ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}
                  >
                    {title}
                  </button>
                );
              })}
            </div>
            {c.sweep && (c.sweep.universes.length || c.sweep.neutralizations.length) ? (
              <div className="grid gap-3 md:grid-cols-2">
                <div className="grid gap-1">
                  <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Neutralizations</p>
                  <div className="flex flex-wrap gap-1">
                    {SWEEP_NEUTRALIZATIONS.map((n) => {
                      const on = c.sweep?.neutralizations.includes(n) ?? false;
                      return (
                        <button key={n} type="button" aria-pressed={on} onClick={() => c.sweep && set({ sweep: { ...c.sweep, neutralizations: on ? c.sweep.neutralizations.filter((x) => x !== n) : [...c.sweep.neutralizations, n] } })} className={cn('ah-focus-ring border px-1.5 py-0.5 font-data text-[11px]', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}>
                          {n}
                        </button>
                      );
                    })}
                  </div>
                </div>
                <Field label="Universes" hint="Comma-separated; only those offered in a campaign's region, with a fetched catalog, are used">
                  <Input preserveDraft value={c.sweep.universes.join(', ')} onChange={(e) => c.sweep && set({ sweep: { ...c.sweep, universes: list(e.target.value).map((u) => u.toUpperCase()) } })} placeholder="TOP1000, TOP500" />
                </Field>
                <ToggleRow className="md:col-span-2" label="Every expression, not only survivors (costs one simulation per setting each)" checked={c.sweep.every} onChange={(e) => c.sweep && set({ sweep: { ...c.sweep, every: e.target.checked } })} />
              </div>
            ) : null}
          </fieldset>
        </div>
      ) : null}
    </div>
  );
}

/** Neutralizations a charter may sweep; each campaign uses only those its region offers. */
const SWEEP_NEUTRALIZATIONS = ['SUBINDUSTRY', 'INDUSTRY', 'SECTOR', 'MARKET', 'COUNTRY', 'STATISTICAL', 'CROWDING', 'NONE'];

type DetailTab = 'missions' | 'room' | 'charter';

/**
 * Autopilot: research that runs itself within a charter. The Team Principal (or the rules) picks
 * each next mission inside the boundaries and stops at a clear point.
 */
export function AutopilotPanel({ onOpenMission }: { onOpenMission?: (id: string) => void }) {
  const screenActive = useScreenActive();
  const [list, setList] = useState<AutopilotStatus[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [name, setName] = useState('');
  const [draft, setDraft] = useState<AutopilotCharter>(DEFAULT_CHARTER);
  const [edit, setEdit] = useState<AutopilotCharter | null>(null);
  const [tab, setTab] = useState<DetailTab>('missions');
  const [busy, setBusy] = useState(false);

  const load = useCallback(() => {
    api.autopilots(false).then((l) => {
      setList(l);
      setSelected((s) => s ?? l[0]?.autopilot.id ?? null);
    }).catch((e) => toast.error(errorMessage(e)));
  }, []);
  const live = list.some((a) => a.autopilot.status === 'running');
  useEffect(() => {
    if (!screenActive) return;
    load();
    const id = setInterval(load, live ? 2000 : 8000);
    return () => clearInterval(id);
  }, [load, live, screenActive]);

  const current = list.find((a) => a.autopilot.id === selected) ?? null;
  useEffect(() => setEdit(null), [selected]);

  async function act(id: string, action: AutopilotAction) {
    setBusy(true);
    try {
      await api.autopilotAction(id, action);
      toast.success(action === 'stop' ? 'Stopped, with its missions; their unsent simulations were cancelled' : `${action[0].toUpperCase()}${action.slice(1)}ed`.replace('Stoped', 'Stopped'));
      if (action === 'delete') setSelected(null);
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function create(start: boolean) {
    setBusy(true);
    try {
      const st = await api.autopilotSave(null, name.trim() || 'Autopilot', draft);
      if (start) await api.autopilotAction(st.autopilot.id, 'start');
      setCreating(false);
      setName('');
      setDraft(DEFAULT_CHARTER);
      setSelected(st.autopilot.id);
      toast.success(start ? 'Started: it plans and runs one mission at a time' : 'Saved as a draft');
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  async function saveCharter() {
    if (!current || !edit) return;
    setBusy(true);
    try {
      await api.autopilotSave(current.autopilot.id, current.autopilot.name, edit);
      toast.success('Saved; it applies from the next step');
      setEdit(null);
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const draftProblems = problems(draft);
  return (
    <div className="grid items-start gap-6 xl:grid-cols-[20rem_minmax(0,1fr)]">
      <aside className="grid gap-3" aria-label="Autopilots">
        <Button variant="fire" onClick={() => setCreating(true)}><Plus className="h-4 w-4" aria-hidden="true" /> New autopilot</Button>
        {list.map((a) => (
          <button key={a.autopilot.id} type="button" onClick={() => { setSelected(a.autopilot.id); setCreating(false); }} className={`border p-4 text-left ${a.autopilot.id === selected && !creating ? 'border-accent bg-s1' : 'border-border hover:border-border-hi'}`}>
            <div className="flex items-center justify-between gap-2">
              <StatusBadge status={a.autopilot.status} />
              <span className="font-data text-[11px] text-lo">{fmtTime(a.autopilot.createdAt)}</span>
            </div>
            <p className="mt-2 truncate text-sm text-hi">{a.autopilot.name}</p>
            <Progress className="mt-3" value={a.charter.maxSims ? (a.simsUsed / a.charter.maxSims) * 100 : 0} />
            <p className="mt-1 text-[11px] text-md">{fmtInt(a.shortlisted)} of {fmtInt(a.charter.targetShortlisted)} shortlisted · {a.missions.length} mission(s)</p>
          </button>
        ))}
        {list.length === 0 && !creating ? <p className="text-sm text-lo">No autopilots yet.</p> : null}
      </aside>

      {creating ? (
        <Card className="p-6">
          <div className="flex flex-wrap items-end justify-between gap-3">
            <Field label="Name" className="min-w-[16rem] flex-1">
              <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="e.g. Fill the EUR pyramids" />
            </Field>
            <div className="flex gap-2">
              <Button variant="ghost" onClick={() => setCreating(false)}>Cancel</Button>
              <Button variant="outline" loading={busy} disabled={draftProblems.length > 0} onClick={() => create(false)}>Save draft</Button>
              <ConcurrencyChip />
              <Button variant="fire" loading={busy} disabled={draftProblems.length > 0} onClick={() => create(true)}><Play className="h-4 w-4" aria-hidden="true" /> Start</Button>
            </div>
          </div>
          <div className="mt-5">
            <CharterEditor value={draft} onChange={setDraft} />
          </div>
          {draftProblems.length ? <Callout tone="danger" className="mt-4">{draftProblems.join(' · ')}</Callout> : null}
        </Card>
      ) : current ? (
        <div className="grid gap-5">
          <Card className="p-5">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <StatusBadge status={current.autopilot.status} />
                  {current.charter.useAi ? <Badge variant="accent">AI coordinator</Badge> : <Badge variant="neutral">rules</Badge>}
                </div>
                <p className="mt-2 font-display text-2xl uppercase text-hi">{current.autopilot.name}</p>
                <p className="mt-1 text-sm text-md">{current.charter.goal}</p>
                {current.autopilot.stopReason ? <p className="mt-1 text-xs text-gold-ink">Ended: {current.autopilot.stopReason}</p> : null}
              </div>
              <div className="flex flex-wrap gap-2">
                {current.autopilot.status === 'draft' ? <Button variant="fire" loading={busy} onClick={() => act(current.autopilot.id, 'start')}><Play className="h-4 w-4" aria-hidden="true" /> Start</Button> : null}
                {current.autopilot.status === 'running' ? <Button variant="outline" loading={busy} onClick={() => act(current.autopilot.id, 'pause')}><Pause className="h-4 w-4" aria-hidden="true" /> Pause</Button> : null}
                {current.autopilot.status === 'paused' ? <Button variant="accent" loading={busy} onClick={() => act(current.autopilot.id, 'resume')}><Play className="h-4 w-4" aria-hidden="true" /> Resume</Button> : null}
                {['running', 'paused'].includes(current.autopilot.status) ? <Button variant="danger" loading={busy} onClick={() => act(current.autopilot.id, 'stop')}><Square className="h-4 w-4" aria-hidden="true" /> Stop</Button> : null}
                <Button variant="ghost" disabled={busy} onClick={() => act(current.autopilot.id, 'delete')} title="Stops it if it is going, then deletes it"><Trash2 className="h-4 w-4" aria-hidden="true" /> Delete</Button>
              </div>
            </div>
            <div className="mt-4 grid grid-cols-2 gap-3 md:grid-cols-4">
              <StatTile label="Shortlisted" value={`${fmtInt(current.shortlisted)} / ${fmtInt(current.charter.targetShortlisted)}`} tone={current.shortlisted ? 'success' : 'hi'} />
              <StatTile label="Simulations" value={fmtInt(current.simsUsed)} hint={`of ${fmtInt(current.charter.maxSims)}`} />
              <StatTile label="Missions" value={`${current.missions.length} / ${current.charter.maxMissions}`} hint={current.runningMissions ? `${current.runningMissions} running` : 'none running'} tone="accent" />
              <StatTile label="Methods" value={current.charter.dataStrategies.length || 'all'} hint={current.charter.regions.length ? current.charter.regions.join(', ') : 'any region'} />
            </div>
            {/* Its work lives on the other screens; each is one click away. */}
            <div className="mt-3 flex flex-wrap items-center gap-2 border-t border-border pt-3 text-xs text-md">
              <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Its work</span>
              <Button size="sm" variant="ghost" onClick={() => onOpenMission && current.missions[0] && onOpenMission(current.missions[current.missions.length - 1].id)} disabled={!current.missions.length}>Missions</Button>
              <Button size="sm" variant="ghost" onClick={() => openQueue('campaign')}>Simulations · Queue</Button>
              <Button size="sm" variant="ghost" onClick={() => openMissions('review')}>Shortlist · Review</Button>
              {current.charter.hypotheses ?? true ? <Button size="sm" variant="ghost" onClick={() => window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'research' }))}>Hypotheses · Research</Button> : null}
              <Button size="sm" variant="ghost" onClick={() => window.dispatchEvent(new CustomEvent('pw:navigate', { detail: 'portfolio' }))}>Pyramids · Portfolio</Button>
            </div>
          </Card>
          <Tabs<DetailTab>
            label="Autopilot"
            value={tab}
            onChange={setTab}
            tabs={[
              { value: 'missions', label: 'Missions', badge: <Badge variant="neutral">{current.missions.length}</Badge> },
              { value: 'room', label: 'Crew room' },
              { value: 'charter', label: 'Charter' },
            ]}
          />
          {tab === 'missions' ? (
            current.missions.length ? (
              <ul className="grid gap-2">
                {current.missions.map((m) => (
                  <li key={m.id} className="flex flex-wrap items-center justify-between gap-3 border border-border p-3">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2"><StatusBadge status={m.status} /><span className="truncate text-sm text-hi">{m.title}</span></div>
                      <p className="mt-1 text-[11px] text-lo">{m.intent || 'recommended'} · {fmtInt(m.sims)} sims · {fmtInt(m.shortlisted)} shortlisted</p>
                    </div>
                    {onOpenMission ? <Button size="sm" variant="ghost" onClick={() => onOpenMission(m.id)}>Open</Button> : null}
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-sm text-lo">{current.autopilot.status === 'draft' ? 'Start it to plan the first mission.' : 'Planning the first mission…'}</p>
            )
          ) : null}
          {tab === 'room' ? (
            <Card className="p-5">
              <CrewRoom thread={current.autopilot.id} />
            </Card>
          ) : null}
          {tab === 'charter' ? (
            <Card className="p-6">
              <CharterEditor value={edit ?? current.charter} onChange={setEdit} />
              <div className="mt-4 flex flex-wrap items-center gap-2">
                <Button variant="accent" loading={busy} disabled={!edit || problems(edit).length > 0} onClick={saveCharter}>Save charter</Button>
                {edit ? <Button variant="ghost" onClick={() => setEdit(null)}>Discard changes</Button> : null}
                {edit && problems(edit).length ? <span className="text-xs text-danger-ink">{problems(edit).join(' · ')}</span> : null}
              </div>
            </Card>
          ) : null}
        </div>
      ) : (
        <EmptyState title="Autopilot" body="Give it a goal, boundaries (regions, data, methods) and budgets. It plans and runs one mission at a time, reviews each, and stops at a clear point: the goal met, the budget spent, or missions that stop finding anything. Nothing is ever submitted." />
      )}
    </div>
  );
}
