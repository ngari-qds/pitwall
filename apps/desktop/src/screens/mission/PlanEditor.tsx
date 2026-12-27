import { useEffect, useMemo, useState } from 'react';
import { Badge, Button, Card, Field, Input, NativeSelect, Tabs, Textarea, ToggleRow, cn } from '@pitwall/ui';
import { Flame, Save, Trash2 } from 'lucide-react';
import type { CampaignKind, CampaignSpec, DataStrategy, GeneratorSpec, MissionDetail, MissionPlan, PlannedCampaign, StructureClass, SuperCampaignSpec } from '../../ipc';
import { DEFAULT_LADDER } from '../../lib/ladderDefaults';
import { isEnabled } from '../../lib/features';
import { LadderCampaignFields } from './LadderCampaignFields';
import { fmtInt } from '../../lib/format';
import { STRUCTURE_LABEL } from './shared';
import { choicesOf, useSettingsForm } from '../../lib/useSettingsForm';
import { STRATEGIES } from '../../lib/strategies';
import { SHARED_GRAMMAR_METHODS, SHARED_RESEARCH_TEMPLATES } from '../../lib/sharedResearchMethods';
import { ConcurrencyChip } from '../../components/Concurrency';
import { ThemeSelect } from '../../components/ThemeSelect';
import { DataPicker, dataSummary } from '../../components/DataPicker';
import { Drawer } from '../../components/Drawer';
import { SweepPicker } from '../../components/Sweep';
import { SAME, SettingsPlanPicker } from '../../components/SettingsPlan';
import { AiNotice, useCrew } from '../../components/AiNotice';
import { SelfChoice } from './AutopilotPanel';

const CLASSES: StructureClass[] = ['singleField', 'singleDataset', 'crossDataset'];

function retotal(plan: MissionPlan): MissionPlan {
  const sims = plan.campaigns.reduce((s, c) => s + c.spec.budget.sims, 0);
  const hours = Math.max(0, ...plan.campaigns.map((c) => Math.min((c.spec.budget.sims / Math.max(1, c.spec.budget.simsPerDay)) * 24, c.spec.budget.wallHours)));
  return { ...plan, estimatedSims: sims, estimatedHours: hours };
}

const SUPER_DEFAULT: SuperCampaignSpec = { own: null, selections: [], variables: {}, combos: [], minComponents: 10, selectionLimit: 100, selectionHandling: 'POSITIVE' };

/** What the engine would refuse, checked as you type. */
export function problems(spec: CampaignSpec): string[] {
  const p: string[] = [];
  if (!spec.scope.region || !spec.scope.universe) p.push('choose a region and universe');
  if (spec.kind === 'ladder') {
    if (!spec.fields?.length) p.push('an Operator Ladder starts from one or more fields (Ladder tab)');
    if (spec.budget.sims <= 0) p.push('the simulation budget is zero');
    if ((spec.ladder?.topK ?? 1) < 1) p.push('the ladder must wrap at least one result per rung');
    return p;
  }
  if (spec.kind === 'superAlpha') {
    const s = spec.superalpha ?? SUPER_DEFAULT;
    if (s.own === null || s.own === undefined) p.push('choose self or non-self SuperAlphas (Selections & combos)');
    if (spec.budget.sims <= 0) p.push('the simulation budget is zero');
    if (s.minComponents < 1) p.push('a selection must pick at least one alpha');
    if (s.selectionLimit < 1) p.push('the selection limit must be at least one');
    return p;
  }
  if (!spec.structures.some((s) => s.share > 0)) p.push('choose at least one structure class');
  if (spec.maxFields < 1 || spec.maxFields > 2) p.push('multi-field alphas use at most two fields');
  if (spec.budget.sims <= 0) p.push('the simulation budget is zero');
  if (spec.waveSize < 1 || spec.waveSize > 500) p.push('a wave holds between 1 and 500 candidates');
  if (spec.structures.some((s) => s.structure === 'crossDataset' && s.share > 0) && spec.categories.length > 2)
    p.push('cross-dataset alphas use at most two data categories; list at most two');
  const m = spec.generator.sources;
  if (m.templates + m.grammar + m.mutation <= 0) p.push('the generator needs at least one source (templates, grammar or mutation)');
  return p;
}

/** A draft mission's plan: every field editable, then Start. */
/** The grammar's kinds of idea, as campaigns can choose them. */
const IDEA_KINDS: [string, string, string][] = [
  ['nesting', 'Nesting', 'cross-sectional of time-series, within groups, pairs'],
  ['arithmetic', 'Arithmetic', 'crossovers, spreads, ratios, products, blends of two ideas'],
  ['transform', 'Transforms', 'abs, log of positive data, hump, neutralized against another field'],
  ['logic', 'Logic & conditions', 'if_else, &&, trade_when entered on an event'],
  ...SHARED_GRAMMAR_METHODS.map(({ id, label, hint }): [string, string, string] => [id, label, hint]),
];

export function PlanEditor({ detail, busy, onSave, onStart, onDiscard }: { detail: MissionDetail; busy: boolean; onSave: (p: MissionPlan) => Promise<void>; onStart: (p: MissionPlan, dirty: boolean) => void; onDiscard: () => void }) {
  const [plan, setPlan] = useState<MissionPlan>(detail.plan);
  const [dirty, setDirty] = useState(false);
  const [open, setOpen] = useState(0);
  // Reset only when the stored plan changes (polling returns new objects with the same plan).
  const version = `${detail.mission.id}:${detail.mission.updatedAt}`;
  useEffect(() => {
    setPlan(detail.plan);
    setDirty(false);
  }, [version]); // eslint-disable-line react-hooks/exhaustive-deps

  const issues = useMemo(() => plan.campaigns.flatMap((c) => problems(c.spec).map((p) => `${c.name}: ${p}`)), [plan]);

  function update(i: number, f: (c: PlannedCampaign) => PlannedCampaign) {
    setPlan((p) => retotal({ ...p, campaigns: p.campaigns.map((c, j) => (j === i ? f(structuredClone(c)) : c)) }));
    setDirty(true);
  }

  function remove(i: number) {
    setPlan((p) => retotal({ ...p, campaigns: p.campaigns.filter((_, j) => j !== i) }));
    setDirty(true);
  }

  const current = Math.min(open, Math.max(0, plan.campaigns.length - 1));
  const c = plan.campaigns[current];

  // One campaign at a time, the actions in the header: the plan fits the window without scrolling.
  return (
    <div className="grid gap-3">
      <Card className="p-4">
        <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-accent-ink">
          Draft · planned by {detail.mission.planner} · {detail.mission.mode === 'recommended' ? 'recommended' : 'from your request'}
          {detail.mission.intent ? <span className="normal-case tracking-normal text-lo"> · you asked: “{detail.mission.intent}”</span> : null}
        </p>
        <div className="mt-1.5 flex flex-wrap items-center gap-3">
          <Input
            className="min-w-0 flex-1 basis-64 font-display text-lg uppercase"
            value={plan.title}
            onChange={(e) => {
              setPlan({ ...plan, title: e.target.value });
              setDirty(true);
            }}
            aria-label="Mission title"
          />
          <span className="grid text-right leading-tight">
            <span className="font-data text-xl text-hi">{fmtInt(plan.estimatedSims)}</span>
            <span className="font-body text-[9px] font-semibold uppercase tracking-widest text-lo">sims at most · ≈ {plan.estimatedHours.toFixed(1)} h</span>
          </span>
          <Button size="sm" variant="danger" disabled={busy} onClick={onDiscard}><Trash2 className="h-4 w-4" aria-hidden="true" /> Move to Trash</Button>
          <Button size="sm" variant="outline" disabled={!dirty || busy || issues.length > 0} onClick={() => onSave(plan).then(() => setDirty(false))}>
            <Save className="h-4 w-4" aria-hidden="true" /> Save
          </Button>
          <ConcurrencyChip />
          <Button variant="fire" loading={busy} disabled={issues.length > 0 || plan.campaigns.length === 0} onClick={() => onStart(plan, dirty)}>
            <Flame className="h-5 w-5" aria-hidden="true" /> Start mission
          </Button>
        </div>
        <details className="mt-2 text-xs text-md">
          <summary className="ah-focus-ring cursor-pointer select-none">
            {plan.summary}
            {plan.rationale.length ? <span className="text-lo"> · why ({plan.rationale.length})</span> : null}
            <span className="text-lo"> · starts as resumable tasks; nothing is submitted</span>
          </summary>
          <ul className="mt-1.5 grid gap-1 text-sm">
            {plan.rationale.map((r) => (
              <li key={r} className="flex gap-2"><span className="text-accent-ink">·</span>{r}</li>
            ))}
          </ul>
        </details>
        {plan.warnings.map((w) => (
          <p key={w} className="mt-2 border-l-2 border-gold bg-gold/10 px-2 py-1 text-xs text-gold-ink">{w}</p>
        ))}
        {issues.length ? <p className="mt-2 text-xs text-danger-ink">Fix before starting: {issues.join(' · ')}</p> : null}
      </Card>

      {plan.campaigns.length > 1 ? (
        <div className="flex min-w-0 flex-wrap gap-1" role="tablist" aria-label="Campaigns">
          {plan.campaigns.map((x, i) => {
            const bad = problems(x.spec).length > 0;
            return (
              <button
                key={i}
                type="button"
                role="tab"
                aria-selected={i === current}
                onClick={() => setOpen(i)}
                className={cn('ah-focus-ring flex min-w-0 max-w-[22rem] items-center gap-2 border px-3 py-1.5 text-left text-xs', i === current ? 'border-accent bg-accent/5 text-hi' : 'border-border text-md hover:border-border-hi')}
              >
                <span className="font-data text-lo">{String(i + 1).padStart(2, '0')}</span>
                <span className="min-w-0 flex-1 truncate">{x.name || 'Campaign'}</span>
                {x.spec.kind === 'superAlpha' ? <Badge>super</Badge> : null}
                {x.spec.kind === 'ladder' ? <Badge>ladder</Badge> : null}
                <span className={cn('h-2 w-2 shrink-0 rounded-full', bad ? 'bg-danger' : 'bg-success')} aria-label={bad ? 'needs fixing' : 'ready'} />
              </button>
            );
          })}
        </div>
      ) : null}

      {c ? (
        <CampaignEditor key={`${detail.mission.id}.${current}`} index={current} campaign={c} onChange={(f) => update(current, f)} onRemove={plan.campaigns.length > 1 ? () => remove(current) : undefined} issues={problems(c.spec)} />
      ) : null}
    </div>
  );
}

type EditorTab = 'scope' | 'data' | 'generator' | 'sweep' | 'superalpha' | 'ladder' | 'gates' | 'crew';


const list = (v: string) => v.split(',').map((s) => s.trim()).filter(Boolean);
const lines = (v: string) => v.split('\n').map((s) => s.trim()).filter(Boolean);
/** `name = a, b` per line. */
const parseVariables = (v: string): Record<string, string[]> =>
  Object.fromEntries(
    lines(v)
      .map((l) => l.split('='))
      .filter((p) => p.length === 2 && p[0].trim())
      .map(([k, vals]) => [k.trim(), list(vals)]),
  );
const showVariables = (v: Record<string, string[]>) =>
  Object.entries(v)
    .map(([k, vals]) => `${k} = ${vals.join(', ')}`)
    .join('\n');

/** One campaign's every setting, in tabs. `kindLocked`: a campaign that has run keeps its kind. */
export function CampaignEditor({ index, campaign: c, onChange, onRemove, issues, kindLocked }: { index: number; campaign: PlannedCampaign; onChange: (f: (c: PlannedCampaign) => PlannedCampaign) => void; onRemove?: () => void; issues: string[]; kindLocked?: boolean }) {
  const [tab, setTab] = useState<EditorTab>('scope');
  const [picking, setPicking] = useState(false);
  const share = (k: StructureClass) => Math.round((c.spec.structures.find((s) => s.structure === k)?.share ?? 0) * 100);
  function setShare(k: StructureClass, pct: number) {
    onChange((x) => {
      const others = x.spec.structures.filter((s) => s.structure !== k);
      const next = pct > 0 ? [...others, { structure: k, share: pct / 100 }] : others;
      const total = next.reduce((s, v) => s + v.share, 0) || 1;
      x.spec.structures = next.map((s) => ({ ...s, share: s.share / total })).sort((a, b) => CLASSES.indexOf(a.structure) - CLASSES.indexOf(b.structure));
      return x;
    });
  }
  const gen = c.spec.generator;
  const mixTotal = gen.sources.templates + gen.sources.grammar + gen.sources.mutation || 1;
  const mix = (k: keyof GeneratorSpec['sources']) => Math.round((gen.sources[k] / mixTotal) * 100);
  function setMix(k: keyof GeneratorSpec['sources'], pct: number) {
    onChange((x) => {
      x.spec.generator.sources = { ...x.spec.generator.sources, [k]: Math.max(0, pct) / 100 };
      return x;
    });
  }
  const num = (v: string, fallback: number) => (Number.isFinite(Number(v)) && v !== '' ? Number(v) : fallback);
  // Scope and neutralization choices come from what this account may use.
  const scope = c.spec.scope;
  const form = useSettingsForm({ instrumentType: scope.instrumentType || null, region: scope.region || null, delay: scope.delay, universe: scope.universe || null });
  const offered = choicesOf(form, 'neutralization');
  const crew = useCrew();
  useEffect(() => {
    if (!form) return;
    const n = c.spec.settings.neutralization;
    const snap = form.instrumentType !== scope.instrumentType || form.region !== scope.region || form.delay !== scope.delay || form.universe !== scope.universe || (offered.length > 0 && !offered.includes(n));
    if (!snap) return;
    onChange((x) => {
      x.spec.scope = { instrumentType: form.instrumentType, region: form.region, delay: form.delay, universe: form.universe };
      if (offered.length && !offered.includes(x.spec.settings.neutralization)) {
        const real = offered.filter((o) => o !== 'NONE');
        x.spec.settings.neutralization = real.length ? real[Math.floor((real.length - 1) / 2)] : offered[0];
      }
      return x;
    });
  }, [form]); // eslint-disable-line react-hooks/exhaustive-deps
  const options = (list: string[] | undefined, current: string) => (list?.length ? list : current ? [current] : []);
  const strategy = STRATEGIES.find((s) => s.value === gen.data) ?? STRATEGIES[0];
  const isSuper = c.spec.kind === 'superAlpha';
  // When the Ladder is locked out of this build its bench is absent, so a campaign that was saved as
  // a ladder (an older build, a shared plan) is shown and edited as a regular one — no Ladder tab
  // leading to a blank panel, no settings for an engine that is not here.
  const isLadder = c.spec.kind === 'ladder' && isEnabled('ladder');
  const sup = c.spec.superalpha ?? SUPER_DEFAULT;
  const handlings = choicesOf(form, 'selectionHandling');
  function setKind(kind: CampaignKind) {
    onChange((x) => {
      x.spec.kind = kind;
      if (kind === 'ladder') x.spec.ladder = x.spec.ladder ?? { ...DEFAULT_LADDER };
      if (kind === 'superAlpha') {
        x.spec.superalpha = x.spec.superalpha ?? { ...SUPER_DEFAULT };
        x.spec.waveSize = Math.min(x.spec.waveSize, 6);
        x.spec.refine = { ...x.spec.refine, enabled: false };
      }
      return x;
    });
    setTab('scope');
  }
  function setSuper(f: (s: SuperCampaignSpec) => SuperCampaignSpec) {
    onChange((x) => ((x.spec.superalpha = f({ ...(x.spec.superalpha ?? SUPER_DEFAULT) })), x));
  }
  return (
    <Card className="p-4">
      <div className="flex flex-wrap items-center gap-3">
        <span className="font-data text-xs text-lo">{String(index + 1).padStart(2, '0')}</span>
        <Input className="min-h-9 w-72 max-w-full py-1 text-sm" value={c.name} onChange={(e) => onChange((x) => ({ ...x, name: e.target.value }))} aria-label="Campaign name" />
        <span className="min-w-0 flex-1 truncate text-xs text-md" title={c.why ? `Why: ${c.why}` : undefined}>
          {isSuper ? 'SuperAlphas · ' : isLadder ? 'Operator Ladder · ' : ''}
          {scope.region}·{scope.delay}·{scope.universe} · {fmtInt(c.spec.budget.sims)} simulations · {c.objective}
        </span>
        {issues.length ? <Badge variant="danger">{issues.length} to fix</Badge> : <Badge variant="success">ready</Badge>}
        {onRemove ? <Button size="sm" variant="ghost" onClick={onRemove} aria-label="Remove this campaign"><Trash2 className="h-4 w-4" aria-hidden="true" /></Button> : null}
      </div>
      {issues.length ? <p className="mt-2 text-xs text-danger-ink">{issues.join(' · ')}</p> : null}

      <Tabs<EditorTab>
        className="mt-3"
        label="Campaign settings"
        value={tab}
        onChange={setTab}
        tabs={
          isLadder
            ? [
                { value: 'scope', label: 'Scope' },
                { value: 'ladder', label: 'Ladder' },
                { value: 'gates', label: 'Gates' },
                { value: 'crew', label: 'Crew & limits' },
              ]
            : isSuper
            ? [
                { value: 'scope', label: 'Scope' },
                { value: 'superalpha', label: 'Selections & combos' },
                { value: 'gates', label: 'Gates' },
                { value: 'crew', label: 'Crew & limits' },
              ]
            : [
                { value: 'scope', label: 'Scope' },
                { value: 'data', label: 'Data' },
                { value: 'generator', label: 'Generator' },
                { value: 'sweep', label: c.spec.sweep && (c.spec.sweep.universes.length || c.spec.sweep.neutralizations.length) ? `Sweep · ${(1 + c.spec.sweep.universes.length) * (1 + c.spec.sweep.neutralizations.length) - 1}` : c.spec.settingsPlan && c.spec.settingsPlan.mode !== 'same' ? `Settings · ${c.spec.settingsPlan.mode}` : 'Settings & sweep' },
                { value: 'gates', label: 'Gates' },
                { value: 'crew', label: 'Crew & limits' },
              ]
        }
      />

      {/* Long tabs scroll inside the card; the page itself never scrolls. */}
      <div className="max-h-[calc(100vh-30rem)] min-h-[14rem] overflow-y-auto pr-1">
      {tab === 'scope' ? (
        <div className="mt-4 grid gap-4 md:grid-cols-2 xl:grid-cols-4">
          <Field label="Searches for" hint={kindLocked ? 'Kept as it started: plan a new campaign for the other kind' : isSuper ? 'Combinations of your alphas in this scope' : isLadder ? 'Fields through every operator, the best wrapped again' : 'New alphas from data fields'}>
            <NativeSelect value={c.spec.kind ?? 'regular'} disabled={kindLocked} onChange={(e) => setKind(e.target.value as CampaignKind)}>
              <option value="regular">Regular alphas</option>
              <option value="superAlpha">SuperAlphas</option>
              {isEnabled('ladder') || c.spec.kind === 'ladder' ? <option value="ladder">Operator Ladder</option> : null}
            </NativeSelect>
          </Field>
          <Field label="Region" hint={form === null ? 'Sync what this account may use (Data screen) to see every option' : undefined}>
            <NativeSelect value={scope.region} onChange={(e) => onChange((x) => ((x.spec.scope = { ...x.spec.scope, region: e.target.value }), x))}>
              {options(form?.regions, scope.region).map((r) => <option key={r}>{r}</option>)}
            </NativeSelect>
          </Field>
          <Field label="Delay">
            <NativeSelect value={scope.delay} onChange={(e) => onChange((x) => ((x.spec.scope = { ...x.spec.scope, delay: Number(e.target.value) }), x))}>
              {(form?.delays.length ? form.delays : [scope.delay]).map((d) => <option key={d} value={d}>{d}</option>)}
            </NativeSelect>
          </Field>
          <Field label="Universe">
            <NativeSelect value={scope.universe} onChange={(e) => onChange((x) => ((x.spec.scope = { ...x.spec.scope, universe: e.target.value }), x))}>
              {options(form?.universes, scope.universe).map((u) => <option key={u}>{u}</option>)}
            </NativeSelect>
          </Field>
          {form && form.instrumentTypes.length > 1 ? (
            <Field label="Instrument type">
              <NativeSelect value={scope.instrumentType} onChange={(e) => onChange((x) => ((x.spec.scope = { ...x.spec.scope, instrumentType: e.target.value }), x))}>
                {form.instrumentTypes.map((t) => <option key={t}>{t}</option>)}
              </NativeSelect>
            </Field>
          ) : null}
          <Field label="Neutralization">
            <NativeSelect value={c.spec.settings.neutralization} onChange={(e) => onChange((x) => ((x.spec.settings.neutralization = e.target.value), x))}>
              {options(offered, c.spec.settings.neutralization).map((n) => <option key={n} value={n}>{n}</option>)}
            </NativeSelect>
          </Field>
          <Field label="Decay" hint="0–20">
            <Input type="number" min={0} max={20} value={c.spec.settings.decay} onChange={(e) => onChange((x) => ((x.spec.settings.decay = Math.min(20, Math.max(0, Math.round(num(e.target.value, 0))))), x))} />
          </Field>
          <Field label="Simulation budget">
            <Input type="number" min={1} value={c.spec.budget.sims} onChange={(e) => onChange((x) => ((x.spec.budget.sims = Math.max(0, Math.round(num(e.target.value, 0)))), x))} />
          </Field>
          <Field label="Per day" hint="On top of the reserve kept for your own work">
            <Input type="number" min={1} value={c.spec.budget.simsPerDay} onChange={(e) => onChange((x) => ((x.spec.budget.simsPerDay = Math.max(1, Math.round(num(e.target.value, 1)))), x))} />
          </Field>
        </div>
      ) : null}

      {tab === 'data' ? (
        <div className="mt-4 grid gap-4">
          <div className="flex min-w-0 flex-wrap items-center gap-3 border border-border px-3 py-2">
            <span className="min-w-0 flex-1 text-sm text-hi">
              <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Data · </span>
              {dataSummary({ categories: c.spec.categories, datasets: c.spec.datasets, fields: c.spec.fields ?? [], datasetGroups: c.spec.generator.datasetGroups ?? false, rules: c.spec.fieldRules })}
            </span>
            <Button size="sm" variant="outline" onClick={() => setPicking(true)}>
              Choose categories, datasets, fields
            </Button>
          </div>
          <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-4">
            <Field label="Min coverage %">
              <Input type="number" min={0} max={100} value={Math.round(c.spec.minCoverage * 100)} onChange={(e) => onChange((x) => ((x.spec.minCoverage = Math.min(1, Math.max(0, num(e.target.value, 60) / 100))), x))} />
            </Field>
            <Field label="Max data fields" hint="Multi-field alphas target at most two">
              <NativeSelect value={c.spec.maxFields} onChange={(e) => onChange((x) => ((x.spec.maxFields = Number(e.target.value)), x))}>
                <option value={1}>1</option>
                <option value={2}>2</option>
              </NativeSelect>
            </Field>
            {CLASSES.map((k) => (
              <Field key={k} label={`${STRUCTURE_LABEL[k]} %`} hint={k === 'crossDataset' ? 'at most two categories; 0 = none' : k === 'singleField' ? 'one data field; 0 = none' : 'two fields, one dataset; 0 = none'}>
                <Input type="number" min={0} max={100} value={share(k)} onChange={(e) => setShare(k, Math.min(100, Math.max(0, num(e.target.value, 0))))} />
              </Field>
            ))}
            <ThemeSelect
              value={c.spec.theme?.id ?? null}
              onChange={(_, theme) =>
                onChange((x) => {
                  x.spec.theme = theme;
                  // One dataset leaves no room for cross-dataset alphas.
                  if (theme?.singleDataset) {
                    const kept = x.spec.structures.filter((s) => s.structure !== 'crossDataset' && s.share > 0);
                    const total = kept.reduce((n, s) => n + s.share, 0);
                    x.spec.structures = total > 0 ? kept.map((s) => ({ ...s, share: s.share / total })) : [{ structure: 'singleField', share: 1 }];
                  }
                  return x;
                })
              }
            />
            <div className="flex items-end">
              <ToggleRow label="Prefer less crowded fields" checked={c.spec.preferUncrowded} onChange={(e) => onChange((x) => ((x.spec.preferUncrowded = e.target.checked), x))} />
            </div>
          </div>
          <Drawer open={picking} title="Data for this campaign" subtitle={`${c.spec.scope.region} · D${c.spec.scope.delay} · ${c.spec.scope.universe}`} onClose={() => setPicking(false)}>
            <DataPicker
              scope={c.spec.scope.region ? c.spec.scope : null}
              value={{ categories: c.spec.categories, datasets: c.spec.datasets, fields: c.spec.fields ?? [], datasetGroups: c.spec.generator.datasetGroups ?? false, rules: c.spec.fieldRules }}
              onChange={(d) =>
                onChange((x) => {
                  x.spec.categories = d.categories;
                  x.spec.datasets = d.datasets;
                  x.spec.fields = d.fields;
                  x.spec.generator.datasetGroups = d.datasetGroups;
                  x.spec.fieldRules = d.rules;
                  return x;
                })
              }
            />
          </Drawer>
        </div>
      ) : null}

      {tab === 'generator' ? (
        <div className="mt-4 grid gap-4">
          {c.spec.useAi ? <AiNotice what="The AI Engineer's drafts" /> : null}
          <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-4">
            <Field label="AI drafts per wave" hint={c.spec.useAi ? (crew.ai ? `Written by ${crew.crew}, split across the structure mix, each checked before it is simulated` : 'No provider: none are written') : 'The crew is off for this campaign (Crew & limits)'}>
              <Input type="number" min={0} max={50} disabled={!c.spec.useAi} value={gen.aiDrafts ?? 3} onChange={(e) => onChange((x) => ((x.spec.generator = { ...x.spec.generator, aiDrafts: Math.min(50, Math.max(0, Math.round(num(e.target.value, 3)))) }), x))} />
            </Field>
            <Field label="Templates %" hint={mix('templates') > 0 ? 'Archetypes: ideas with a rationale' : 'Off: templates are not used at all, not even shown to the AI'}>
              <Input type="number" min={0} max={100} value={mix('templates')} onChange={(e) => setMix('templates', num(e.target.value, 0))} />
            </Field>
            <Field label="Grammar %" hint="New compositions of your account's operators">
              <Input type="number" min={0} max={100} value={mix('grammar')} onChange={(e) => setMix('grammar', num(e.target.value, 0))} />
            </Field>
            <Field label="Mutation %" hint="Changes to the best results so far">
              <Input type="number" min={0} max={100} value={mix('mutation')} onChange={(e) => setMix('mutation', num(e.target.value, 0))} />
            </Field>
            <Field label="Choose data by" hint={strategy.hint}>
              <NativeSelect value={gen.data} onChange={(e) => onChange((x) => ((x.spec.generator.data = e.target.value as DataStrategy), x))}>
                {STRATEGIES.map((s) => <option key={s.value} value={s.value}>{s.label}</option>)}
              </NativeSelect>
            </Field>
            <Field label="Per family, per wave" hint="Same operators, any fields and windows">
              <Input type="number" min={1} max={50} value={gen.maxPerFamilyPerWave} onChange={(e) => onChange((x) => ((x.spec.generator.maxPerFamilyPerWave = Math.max(1, Math.round(num(e.target.value, 2)))), x))} />
            </Field>
            <Field label="Per family, whole campaign" hint="Every extra try lowers the family's deflated Sharpe">
              <Input type="number" min={1} value={gen.maxPerFamily} onChange={(e) => onChange((x) => ((x.spec.generator.maxPerFamily = Math.max(1, Math.round(num(e.target.value, 12)))), x))} />
            </Field>
            <Field label="Never use operators" hint="Comma-separated">
              <Input preserveDraft value={gen.excludeOperators.join(', ')} onChange={(e) => onChange((x) => ((x.spec.generator.excludeOperators = list(e.target.value)), x))} />
            </Field>
            <Field label="Candidates per wave" hint="BRAIN batches up to ten">
              <Input type="number" min={1} max={500} value={c.spec.waveSize} onChange={(e) => onChange((x) => ((x.spec.waveSize = Math.max(1, Math.round(num(e.target.value, 10)))), x))} />
            </Field>
          </div>
          <fieldset className="grid gap-1.5">
            <legend className="mb-1 font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Grammar ideas {gen.shapes?.length ? '' : '(none picked: all kinds)'}</legend>
            <div className="flex flex-wrap gap-1.5">
              {IDEA_KINDS.map(([k, label, hint]) => {
                const on = gen.shapes?.includes(k) ?? false;
                return (
                  <button
                    key={k}
                    type="button"
                    aria-pressed={on}
                    title={hint}
                    onClick={() => onChange((x) => ((x.spec.generator.shapes = on ? (x.spec.generator.shapes ?? []).filter((y) => y !== k) : [...(x.spec.generator.shapes ?? []), k]), x))}
                    className={cn('ah-focus-ring border px-2 py-1 text-xs', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}
                  >
                    {label}
                  </button>
                );
              })}
            </div>
          </fieldset>
          <fieldset className="flex flex-wrap gap-3">
            <legend className="text-xs font-semibold text-md">Template focus</legend>
            {SHARED_RESEARCH_TEMPLATES.map((template) => <label key={template.id} className="flex items-center gap-1.5 text-xs text-md">
              <input type="checkbox" checked={c.spec.archetypes.includes(template.id)} onChange={(event) => {
                const checked = event.target.checked;
                onChange((x) => {
                  x.spec.archetypes = checked ? [...x.spec.archetypes, template.id] : x.spec.archetypes.filter((id) => id !== template.id);
                  return x;
                });
              }} />
              {template.label}
            </label>)}
          </fieldset>
          <p className="text-xs leading-relaxed text-lo">
            The bandit learns which templates, grammar shapes and mutations pay in which data categories, and moves the mix toward them. A wave holds only a few candidates of one family, so it explores operators instead of repeating one.
            {c.spec.useAi ? ' With the Pit Crew on, the Engineer adds its own ideas and the Scrutineer reviews every candidate before a simulation is spent.' : ''}
          </p>
        </div>
      ) : null}

      {tab === 'ladder' && isLadder ? <LadderCampaignFields c={c} onChange={onChange} /> : null}
      {tab === 'superalpha' && isSuper ? (
        <div className="mt-3 grid gap-3">
          <SelfChoice value={sup.own ?? null} onChange={(v) => setSuper((s) => ({ ...s, own: v }))} />
          <div className="grid gap-3 lg:grid-cols-3">
            <Field label="Selections" hint="One per line; empty: new ones written each wave">
              <Textarea rows={3} className="font-data text-xs" value={sup.selections.join('\n')} onChange={(e) => setSuper((s) => ({ ...s, selections: lines(e.target.value) }))} placeholder={'own && turnover < {t}\nown && in(datacategories, "{d}")'} />
            </Field>
            <Field label="Variables" hint="name = value, value">
              <Textarea rows={3} className="font-data text-xs" value={showVariables(sup.variables)} onChange={(e) => setSuper((s) => ({ ...s, variables: parseVariables(e.target.value) }))} placeholder={'t = 0.15, 0.3\nd = pv, fundamental'} />
            </Field>
            <Field label="Combos" hint="One per line; empty: new ones written each wave">
              <Textarea rows={3} className="font-data text-xs" value={sup.combos.join('\n')} onChange={(e) => setSuper((s) => ({ ...s, combos: lines(e.target.value) }))} placeholder="1" />
            </Field>
          </div>
          <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
            <Field label="Least alphas selected">
              <Input type="number" min={1} value={sup.minComponents} onChange={(e) => setSuper((s) => ({ ...s, minComponents: Math.max(1, Math.round(num(e.target.value, 10))) }))} />
            </Field>
            <Field label="Selection limit">
              <Input type="number" min={1} value={sup.selectionLimit} onChange={(e) => setSuper((s) => ({ ...s, selectionLimit: Math.max(1, Math.round(num(e.target.value, 100))) }))} />
            </Field>
            <Field label="Selection handling">
              <NativeSelect value={sup.selectionHandling} onChange={(e) => setSuper((s) => ({ ...s, selectionHandling: e.target.value }))}>
                {options(handlings, sup.selectionHandling).map((h) => <option key={h} value={h}>{h}</option>)}
              </NativeSelect>
            </Field>
            <Field label="Candidates per wave">
              <Input type="number" min={1} max={500} value={c.spec.waveSize} onChange={(e) => onChange((x) => ((x.spec.waveSize = Math.max(1, Math.round(num(e.target.value, 6)))), x))} />
            </Field>
          </div>
          <p className="text-[11px] leading-relaxed text-lo">
            With the lists empty, each wave writes new selections and combos, never ones tried before. Each selection × combo is a candidate, chosen by the bandit. BRAIN counts what each selection picks first (no simulation); too few alphas and it is rejected. BRAIN runs three SuperAlphas at once. A SuperAlpha is compared with your submitted SuperAlphas, not with the alphas it combines.
          </p>
        </div>
      ) : null}

      {tab === 'gates' ? (
        <div className="mt-4 grid gap-4 md:grid-cols-2 xl:grid-cols-4">
          <ToggleRow className="md:col-span-2" label="Reject results that cannot be trusted: a 2-year Sharpe of 0 (the data stopped), or a Sharpe of 5+ (3+ with under 1% drawdown)" checked={c.spec.gates.reliability !== false} onChange={(e) => onChange((x) => ((x.spec.gates.reliability = e.target.checked), x))} />
          {!isSuper ? <ToggleRow className="md:col-span-2" label="Repair near misses: one repair chosen by what failed (reverse, smooth, windows, rank, neutralization); which works is learned" checked={c.spec.refine.repairs !== false} onChange={(e) => onChange((x) => ((x.spec.refine = { ...x.spec.refine, repairs: e.target.checked }), x))} /> : null}
          <Field label="Min Sharpe">
            <Input type="number" step={0.05} value={c.spec.gates.minSharpe} onChange={(e) => onChange((x) => ((x.spec.gates.minSharpe = num(e.target.value, x.spec.gates.minSharpe)), x))} />
          </Field>
          <Field label="Min fitness">
            <Input type="number" step={0.05} value={c.spec.gates.minFitness} onChange={(e) => onChange((x) => ((x.spec.gates.minFitness = num(e.target.value, x.spec.gates.minFitness)), x))} />
          </Field>
          <Field label="Max turnover %">
            <Input type="number" min={1} max={70} value={Math.round(c.spec.gates.maxTurnover * 100)} onChange={(e) => onChange((x) => ((x.spec.gates.maxTurnover = Math.min(0.7, Math.max(0.01, num(e.target.value, 70) / 100))), x))} />
          </Field>
          <Field label="Max self-correlation">
            <Input type="number" step={0.05} min={0.1} max={0.9} value={c.spec.gates.maxSelfCorrelation} onChange={(e) => onChange((x) => ((x.spec.gates.maxSelfCorrelation = num(e.target.value, 0.7)), x))} />
          </Field>
          <Field label="Min deflated Sharpe" hint="Probability the family's best is real">
            <Input type="number" step={0.01} min={0} max={1} value={c.spec.gates.minDeflated} onChange={(e) => onChange((x) => ((x.spec.gates.minDeflated = Math.min(1, Math.max(0, num(e.target.value, 0.95)))), x))} />
          </Field>
          <Field label="Holdout keeps %" hint="The last two years are held out and must keep this share of the earlier Sharpe; empty: not gated">
            <Input
              type="number"
              min={0}
              max={100}
              value={c.spec.gates.minHoldoutRatio == null ? '' : Math.round(c.spec.gates.minHoldoutRatio * 100)}
              onChange={(e) => onChange((x) => ((x.spec.gates.minHoldoutRatio = e.target.value === '' ? null : Math.min(1, Math.max(0, num(e.target.value, 50) / 100))), x))}
            />
          </Field>
          <Field label="Years positive %" hint="Stability: share of years with a positive Sharpe; empty: not gated">
            <Input
              type="number"
              min={0}
              max={100}
              value={c.spec.gates.minPositiveYears == null ? '' : Math.round(c.spec.gates.minPositiveYears * 100)}
              onChange={(e) => onChange((x) => ((x.spec.gates.minPositiveYears = e.target.value === '' ? null : Math.min(1, Math.max(0, num(e.target.value, 60) / 100))), x))}
            />
          </Field>
          <Field label="Worst year's Sharpe" hint="No year below this; empty: not gated">
            <Input type="number" step={0.1} value={c.spec.gates.minYearSharpe ?? ''} onChange={(e) => onChange((x) => ((x.spec.gates.minYearSharpe = e.target.value === '' ? null : num(e.target.value, 0)), x))} />
          </Field>
          <Field label="Family burn" hint="Leave a family after this many failures with none passing; empty: never">
            <Input type="number" min={1} value={c.spec.gates.familyBurn ?? ''} onChange={(e) => onChange((x) => ((x.spec.gates.familyBurn = e.target.value === '' ? null : Math.max(1, Math.round(num(e.target.value, 6)))), x))} />
          </Field>
          <Field label="Sub-universe" hint="BRAIN's sub-universe check as a gate of its own">
            <NativeSelect value={c.spec.gates.subUniverse === false ? 'off' : 'on'} onChange={(e) => onChange((x) => ((x.spec.gates.subUniverse = e.target.value === 'on'), x))}>
              <option value="on">Gated</option>
              <option value="off">Not gated</option>
            </NativeSelect>
          </Field>
          <Field label="Shortlist target" hint="Stop after this many">
            <Input type="number" min={1} value={c.spec.stop.shortlistTarget} onChange={(e) => onChange((x) => ((x.spec.stop.shortlistTarget = Math.max(1, Math.round(num(e.target.value, 5)))), x))} />
          </Field>
          <Field label="Waves without progress" hint="Stop after this many in a row">
            <Input type="number" min={1} value={c.spec.stop.maxWavesWithoutProgress} onChange={(e) => onChange((x) => ((x.spec.stop.maxWavesWithoutProgress = Math.max(1, Math.round(num(e.target.value, 15)))), x))} />
          </Field>
        </div>
      ) : null}

      {tab === 'sweep' && !isSuper ? (
        <div className="mt-4 grid gap-3">
          <p className="max-w-3xl text-xs text-md">
            Each candidate gets its settings by the plan below: the campaign's own, the Setup Sheet's for the data it uses, or one of the settings you spread across, in turn (no extra simulations). After an expression is generated, it can also be simulated in other universes of {scope.region} D{scope.delay} and with other neutralizations. Pitwall's planner chose what is ticked; change it as you like. Universes whose catalog is not fetched cannot be chosen: their expressions could not be checked before they are sent.
          </p>
          <SettingsPlanPicker
            base={{ instrumentType: scope.instrumentType, region: scope.region, delay: scope.delay, universe: scope.universe, neutralization: c.spec.settings.neutralization, decay: c.spec.settings.decay, truncation: c.spec.settings.truncation }}
            value={c.spec.settingsPlan ?? SAME}
            onChange={(p) => onChange((x) => ((x.spec.settingsPlan = p), x))}
          />
          <SweepPicker
            base={{ instrumentType: scope.instrumentType, region: scope.region, delay: scope.delay, universe: scope.universe, neutralization: c.spec.settings.neutralization }}
            value={{ universes: c.spec.sweep?.universes ?? [], neutralizations: c.spec.sweep?.neutralizations ?? [] }}
            onChange={(v) => onChange((x) => ((x.spec.sweep = { universes: v.universes, neutralizations: v.neutralizations, every: x.spec.sweep?.every ?? false }), x))}
          />
          <div className="grid gap-1.5 sm:grid-cols-2" role="radiogroup" aria-label="Which expressions are swept">
            {(
              [
                [false, 'Survivors only', 'Only expressions that pass the local gates are tried in the other settings: far fewer simulations.'],
                [true, 'Every expression', 'Every generated expression is tried in every setting: each one costs that many simulations.'],
              ] as const
            ).map(([every, title, body]) => (
              <button
                key={title}
                type="button"
                role="radio"
                aria-checked={(c.spec.sweep?.every ?? false) === every}
                onClick={() => onChange((x) => ((x.spec.sweep = { universes: x.spec.sweep?.universes ?? [], neutralizations: x.spec.sweep?.neutralizations ?? [], every }), x))}
                className={cn('ah-focus-ring grid gap-0.5 border p-2.5 text-left', (c.spec.sweep?.every ?? false) === every ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
              >
                <span className="text-sm text-hi">{title}</span>
                <span className="text-[11px] text-lo">{body}</span>
              </button>
            ))}
          </div>
        </div>
      ) : null}

      {tab === 'crew' ? (
        <div className="mt-4 grid gap-3 md:grid-cols-3">
          <ToggleRow label="Pit Crew AI (Engineer, Scrutineer, Analyst)" checked={c.spec.useAi} onChange={(e) => onChange((x) => ((x.spec.useAi = e.target.checked), x))} />
          <ToggleRow label="Refine survivors (plateau check)" checked={c.spec.refine.enabled} onChange={(e) => onChange((x) => ((x.spec.refine.enabled = e.target.checked), x))} />
          <Field label="AI tokens for the campaign" hint="0 = no AI">
            <Input type="number" min={0} step={10000} value={c.spec.budget.aiTokens} onChange={(e) => onChange((x) => ((x.spec.budget.aiTokens = Math.max(0, Math.round(num(e.target.value, 0)))), x))} />
          </Field>
          <Field label="Wall-clock limit (hours)">
            <Input type="number" min={1} value={c.spec.budget.wallHours} onChange={(e) => onChange((x) => ((x.spec.budget.wallHours = Math.max(1, num(e.target.value, 72))), x))} />
          </Field>
        </div>
      ) : null}
      </div>
    </Card>
  );
}
