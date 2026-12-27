import { useCallback, useEffect, useMemo, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, NativeSelect, Panel, SectionHeading, Skeleton, StepNav, Stepper, Textarea, ToggleRow, cn, useStep, type Step } from '@pitwall/ui';
import { ListOrdered, PenLine, Play, Plus, Rocket, Sparkles, Trash2, Wand2 } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type CatalogScope, type DataChoice, type DataStrategy, type SimSettings, type TemplateInstance, type TemplateView } from '../../ipc';
import { ANY_DATA, DataPicker, dataSummary, rulesEmpty } from '../../components/DataPicker';
import { Drawer } from '../../components/Drawer';
import { FieldSetPicker } from '../../components/FieldSetPicker';
import { useRemembered } from '../../lib/useRemembered';
import { recall, remember, runJob, useJob, useLanded } from '../../lib/kept';
import { openQueue } from '../../lib/intent';
import { STRATEGIES } from '../../lib/strategies';
import { SettingsPanel, settingsSummary } from '../race/SettingsPanel';
import { NewTemplate } from './NewTemplate';
import { ORIGIN_LABEL, ORIGIN_TONE, STRUCTURE_SHORT, TemplateLibrary, TemplateText } from './TemplateLibrary';
import { sweepSettings, useSweep } from '../../components/Sweep';
import { AlphaSettingsBar, useSettingsPlan } from '../../components/SettingsPlan';
import { useSimContext } from '../../lib/simContext';

type StudioStep = 'template' | 'fill' | 'instances' | 'campaign';

/**
 * Templates, worked with directly: pick one from the library (yours, or learned from survivors;
 * a new system has none), choose the data the usual way and let Pitwall fill the slots from it by a
 * strategy, check every instance
 * like a Workbench simulation, then simulate the ones you want or run the templates as a campaign.
 * Every run updates the template's record, so the library keeps learning what works where.
 */
export function TemplateStudio({ onEdit, onOpenMissions, focus }: { onOpenQueue?: () => void; onEdit: (expression: string) => void; onOpenMissions?: () => void; focus?: string | null }) {
  const [lib, setLib] = useState<TemplateView[] | null>(null);
  const [selectedId, setSelectedId] = useRemembered<string | null>('workbench.template', null);
  const [picked, setPicked] = useState<string[]>([]);
  // The scope and settings you research in, shared with the other benches and remembered.
  const [settings, setSettings] = useSimContext('REGULAR');
  const [strategy, setStrategy] = useRemembered<DataStrategy>('workbench.template.strategy', 'balanced');
  const [data, setData] = useRemembered<DataChoice>('workbench.template.data', ANY_DATA);
  const [picking, setPicking] = useState<string | null>(null);
  const [slotChoices, setSlotChoices] = useRemembered<Record<string, Record<string, DataChoice>>>('workbench.template.slotData', {});
  const slotData = selectedId ? (slotChoices[selectedId] ?? {}) : {};
  const [count, setCount] = useState(10);
  // The last fill, kept with its template: it lands here even when you were elsewhere.
  const [fill] = useRemembered<{ templateId: string; instances: TemplateInstance[] } | null>('workbench.template.fill', null);
  const filling = useJob('template.fill');
  const [chosen, setChosen] = useState<Set<number>>(new Set());
  const [busy, setBusy] = useState<string | null>(null);
  const [sweep, setSweep] = useSweep('templates');
  const [plan, setPlan] = useSettingsPlan('templates');
  const [step, setStep] = useStep('workbench.template', ['template', 'fill', 'instances', 'campaign']);
  // Writing a new template (shown in place of the chosen one).
  const [creating, setCreating] = useState(false);

  const load = useCallback(() => {
    api
      .templateLibrary()
      .then((l) => {
        setLib(l);
        setSelectedId((cur) => (cur && l.some((t) => t.template.id === cur) ? cur : (l[0]?.template.id ?? null)));
      })
      .catch((e) => toast.error(errorMessage(e)));
  }, [setSelectedId]);
  useEffect(load, [load]);
  useEffect(() => {
    if (focus) setSelectedId(focus);
  }, [focus, setSelectedId]);

  const selected = lib?.find((t) => t.template.id === selectedId) ?? null;
  const fieldSlots = selected?.slots.filter((slot) => slot.kind === 'field') ?? [];
  const separateSlots = fieldSlots.some((slot) => slot.name === 'f1') && fieldSlots.some((slot) => slot.name === 'f2');
  const instances = fill && fill.templateId === selectedId ? fill.instances : null;
  const scope: CatalogScope | null = settings ? { instrumentType: settings.instrumentType, region: settings.region, delay: settings.delay, universe: settings.universe } : null;

  // New, compiling instances are chosen; repeats and broken ones are not. Another template has
  // its own fill (or none yet).
  const freshChosen = (list: TemplateInstance[] | null) => new Set((list ?? []).map((i, n) => (i.preflight.simulatable && !i.preflight.duplicate && !i.preflight.nearSubmitted ? n : -1)).filter((n) => n >= 0));
  useEffect(() => {
    setChosen(freshChosen(instances));
  }, [selectedId]); // eslint-disable-line react-hooks/exhaustive-deps
  useLanded('template.fill', () => {
    const f = recall<{ templateId: string; instances: TemplateInstance[] }>('workbench.template.fill');
    if (!f) return;
    setSelectedId(f.templateId);
    setChosen(freshChosen(f.instances));
    if (f.instances.length) setStep('instances');
  });

  async function makeInstances(): Promise<boolean> {
    if (!selected || !settings) return false;
    const templateId = selected.template.id;
    try {
      const out = await runJob('template.fill', () => api.templateFill({
        templateId: selected.template.id,
        settings,
        // Pitwall fills every slot from the data you chose (any of it when you chose none).
        fill: { mode: 'auto', strategy, categories: data.categories, datasets: data.datasets, fields: data.fields, datasetGroups: data.datasetGroups, rules: data.rules,
          slotData: Object.fromEntries(Object.entries(separateSlots ? slotData : {}).filter(([, choice]) =>
            choice.categories.length || choice.datasets.length || choice.fields?.length || !rulesEmpty(choice.rules))
            .map(([name, choice]) => [name, { categories: choice.categories, datasets: choice.datasets, fields: choice.fields, rules: choice.rules }])),
        },
        count,
        seed: Date.now() % 1_000_000,
      }), (made) => {
        remember('workbench.template.fill', { templateId, instances: made });
        if (!made.length) toast('No instance could be made from this data; choose other datasets or fields.');
        else toast.success(`${made.length} instance(s) in Workbench → Templates`, { id: 'template-fill' });
      });
      return out.length > 0;
    } catch (e) {
      toast.error(errorMessage(e));
      return false;
    }
  }

  async function simulate() {
    if (!selected || !settings || !instances) return;
    const list = instances.filter((_, n) => chosen.has(n));
    if (!list.length) return;
    setBusy('run');
    try {
      // Each instance its settings by the plan, grouped so one request carries every instance that
      // shares them, then in every setting chosen under "Also try in".
      const bases = plan.mode === 'same' ? list.map(() => settings) : await api.settingsAllocate(settings, list.map((i) => i.expression), plan);
      const groups = new Map<string, { base: SimSettings; items: TemplateInstance[] }>();
      list.forEach((i, n) => {
        const base = bases[n] ?? settings;
        const key = JSON.stringify(base);
        const g = groups.get(key) ?? { base, items: [] };
        g.items.push(i);
        groups.set(key, g);
      });
      const q = [];
      for (const g of groups.values()) {
        for (const s of sweepSettings(g.base, sweep)) {
          q.push(
            ...(await api.templateRun({
              templateId: selected.template.id,
              settings: s,
              instances: g.items.map((i) => ({ expression: i.expression, bindings: i.bindings, category: i.category })),
            })),
          );
        }
      }
      const queued = q.filter((x) => x.trialId).length;
      const reused = q.filter((x) => x.reused).length;
      const failed = q.filter((x) => x.error);
      toast.success(`${queued} queued${reused ? `, ${reused} reused an earlier result` : ''}${failed.length ? `, ${failed.length} not sent` : ''}. Results count for “${selected.template.name}”; follow them in Queue.`);
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  if (lib === null) return <Skeleton className="h-96" />;
  // A new system has no templates: you write the first one, or campaigns learn them for you.
  const writing = creating || !lib.length;

  const campaignIds = picked.length ? picked : selected ? [selected.template.id] : [];

  // Instances live only in this visit: coming back to them without any shows the fill.
  const shown: StudioStep = step === 'instances' && !instances ? 'fill' : (step as StudioStep);
  const steps: Step[] = [
    { id: 'template', title: 'Template', summary: writing ? 'writing a new one' : (selected?.template.name ?? 'pick one'), done: !!selected && !writing },
    { id: 'fill', title: 'Fill', summary: settings ? `${settingsSummary(settings)} · ${dataSummary(data)}` : 'settings and data', disabled: !selected, done: !!instances },
    { id: 'instances', title: 'Instances', summary: instances ? `${instances.length} made · ${chosen.size} chosen` : 'check, then simulate', disabled: !instances },
    { id: 'campaign', title: 'Or a campaign', summary: `${campaignIds.length} template(s)`, disabled: !campaignIds.length },
  ];

  return (
    <div className="grid h-full min-h-0 gap-4 xl:grid-cols-[20rem_minmax(0,1fr)]">
      <Card className="flex min-h-0 flex-col p-4">
        <div className="flex shrink-0 items-start justify-between gap-2">
          <SectionHeading as="h3" title="Library" eyebrow="Most promising first" className="[&_h3]:text-xl [&_.ah-accent-rule]:mb-3" />
          <Button
            size="sm"
            variant={writing ? 'accent' : 'outline'}
            onClick={() => {
              setCreating(true);
              setStep('template');
            }}
            title="Write a template directly: one field, one dataset or two datasets"
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" /> New
          </Button>
        </div>
        <div className="mt-3 min-h-0 flex-1">
          {!lib.length ? <p className="text-xs leading-relaxed text-md">No templates yet. Write one with <b>New</b>, or run campaigns: Pitwall learns a template from each alpha that survives.</p> : null}
          <TemplateLibrary lib={lib} selected={writing ? null : selectedId} onSelect={(id) => { setCreating(false); setSelectedId(id); setStep('template'); }} picked={picked} onPick={(id, on) => setPicked((p) => (on ? [...p, id] : p.filter((x) => x !== id)))} />
        </div>
      </Card>

      <Stepper fill steps={steps} current={shown} onChange={(id) => setStep(id as StudioStep)}>
        <div className="flex h-full min-h-0 flex-col gap-3">
          {shown === 'template' ? (
            <>
              <div className="min-h-0 flex-1 overflow-y-auto pr-1">
                {writing ? (
                  <NewTemplate
                    onClose={() => setCreating(false)}
                    onSaved={(id) => {
                      setCreating(false);
                      setSelectedId(id);
                      load();
                    }}
                  />
                ) : selected ? (
                  <TemplateCard t={selected} onChanged={load} onEdit={onEdit} />
                ) : null}
              </div>
              <StepNav onNext={() => setStep('fill')} nextDisabled={!selected || writing} hint={writing ? 'Save the template, then fill it' : 'Next: the settings and the data to fill it with'} />
            </>
          ) : null}

          {shown === 'fill' && selected ? (
            <>
              <div className="grid min-h-0 flex-1 content-start gap-3 overflow-y-auto pr-1">
                <Panel id="workbench.template.settings" title="Settings" eyebrow="The scope says where the data comes from" summary={settingsSummary(settings)}>
                  <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
                </Panel>
                <Card className="p-4">
                  <div className="grid gap-4">
                    <div className="flex min-w-0 flex-wrap items-center gap-2 border border-border px-3 py-2">
                      <span className="min-w-0 flex-1 text-xs text-hi">Data: {dataSummary(data)}</span>
                      <Button size="sm" variant="outline" onClick={() => setPicking('all')}>
                        Choose data
                      </Button>
                    </div>
                    <p className="text-[11px] text-lo">Choose categories, datasets or single fields the usual way; Pitwall fills every slot of the template from them (any data in this scope when you choose none), keeping the template's structure wherever the data allows.</p>
                    {separateSlots ? fieldSlots.map((slot) => (
                      <div key={slot.name} className="flex items-center gap-2 border border-border px-3 py-2">
                        <span className="flex-1 text-xs">{slot.name} · {slotData[slot.name] ? dataSummary(slotData[slot.name]) : 'Any matching data'}</span>
                        <Button size="sm" variant="outline" onClick={() => setPicking(slot.name)}>Browse fields for {slot.name}</Button>
                      </div>
                    )) : null}
                    <Drawer open={picking !== null} title={picking === 'all' ? 'Data for this template' : `Data for ${picking}`} subtitle={settingsSummary(settings)} onClose={() => setPicking(null)}>
                      {scope && picking ? <div className="mb-3"><FieldSetPicker scope={scope} key={`${scope.region}|${scope.delay}|${scope.universe}|${picking}`} onLoad={(fields) => {
                        const choice = { ...ANY_DATA, fields };
                        if (picking === 'all') setData(choice);
                        else setSlotChoices((current) => ({ ...current, [selected.template.id]: { ...current[selected.template.id], [picking]: choice } }));
                      }} /></div> : null}
                      <DataPicker key={picking} scope={scope} value={picking && picking !== 'all' ? slotData[picking] ?? ANY_DATA : data} onChange={(choice) => {
                        if (!picking || picking === 'all') setData(choice);
                        else setSlotChoices((current) => ({ ...current, [selected.template.id]: { ...current[selected.template.id], [picking]: choice } }));
                      }} />
                    </Drawer>
                    <div className="grid gap-4 md:grid-cols-[minmax(0,1fr)_8rem]">
                      <Field label="Data strategy" hint={STRATEGIES.find((s) => s.value === strategy)?.hint}>
                        <NativeSelect value={strategy} onChange={(e) => setStrategy(e.target.value as DataStrategy)}>
                          {STRATEGIES.map((s) => <option key={s.value} value={s.value}>{s.label}</option>)}
                        </NativeSelect>
                      </Field>
                      <Field label="Instances">
                        <Input type="number" min={1} max={10000} value={count} onChange={(e) => setCount(Math.max(1, Math.min(10000, Number(e.target.value) || 1)))} />
                      </Field>
                    </div>
                  </div>
                </Card>
              </div>
              <StepNav onBack={() => setStep('template')} hint={!settings ? 'Settings load from your account first.' : undefined}>
                <Button size="sm" variant="accent" loading={filling} disabled={!settings || filling} onClick={() => void makeInstances()}>
                  <Wand2 className="h-4 w-4" aria-hidden="true" /> Make instances
                </Button>
              </StepNav>
            </>
          ) : null}

          {shown === 'instances' && instances ? (
            <>
              <div className="min-h-0 flex-1 overflow-y-auto pr-1">
                <div className="mb-2 flex items-center justify-between gap-2">
                  <p className="text-xs text-md">Checked like Workbench simulations; repeats are not chosen.</p>
                  <Button size="sm" variant="ghost" onClick={() => openQueue('templates')}><ListOrdered className="h-4 w-4" aria-hidden="true" /> Queue</Button>
                </div>
            {instances.length === 0 ? <p className="mt-3 text-sm text-md">Nothing could be made; widen the choices.</p> : null}
            <ul className="mt-3 grid gap-2">
              {instances.map((i, n) => {
                const pf = i.preflight;
                const first = pf.parts[0]?.firstError;
                return (
                  <li key={i.expression} className={cn('grid gap-1.5 border p-3', chosen.has(n) ? 'border-accent/50' : 'border-border')}>
                    <div className="flex items-start gap-3">
                      <Checkbox
                        label=""
                        aria-label={`Choose ${i.expression}`}
                        checked={chosen.has(n)}
                        disabled={!pf.simulatable}
                        onChange={(e) =>
                          setChosen((c) => {
                            const next = new Set(c);
                            if (e.target.checked) next.add(n);
                            else next.delete(n);
                            return next;
                          })
                        }
                      />
                      <div className="grid min-w-0 flex-1 gap-1">
                        <code className="break-all font-data text-xs text-hi">{i.expression}</code>
                        <div className="flex flex-wrap items-center gap-1.5">
                          <Badge variant={pf.simulatable ? 'success' : 'danger'}>{pf.simulatable ? 'compiles' : 'does not compile'}</Badge>
                          {pf.duplicate ? <Badge variant="gold">simulated before</Badge> : null}
                      {pf.nearSubmitted ? <Badge variant="gold" title={pf.nearSubmitted.why}>near a submitted alpha</Badge> : null}
                          {i.category ? <Badge variant="neutral">{i.category}</Badge> : null}
                          {pf.familyTrials ? <span className="font-data text-[10px] text-lo">{pf.familyTrials} tries in its family</span> : null}
                          <span className="font-data text-[10px] text-lo">{Object.entries(i.bindings).map(([k, v]) => `${k}=${v}`).join(' · ')}</span>
                        </div>
                        {!pf.simulatable && first ? <p className="break-words text-xs text-danger-ink">{first}</p> : null}
                      </div>
                      <Button size="sm" variant="ghost" onClick={() => onEdit(i.expression)} title="Open in the editor">
                        <PenLine className="h-3.5 w-3.5" aria-hidden="true" />
                      </Button>
                    </div>
                  </li>
                );
              })}
            </ul>
              </div>
              {settings ? <AlphaSettingsBar className="shrink-0 border-t border-border pt-2" base={settings} plan={plan} onPlan={setPlan} sweep={sweep} onSweep={setSweep} /> : null}
              <StepNav onBack={() => setStep('fill')} hint={`costs ${instances.filter((x, n) => chosen.has(n) && !x.preflight.duplicate).length * (settings ? sweepSettings(settings, sweep).length : 1)} simulation(s)`}>
                <Button size="sm" variant="ghost" onClick={() => setChosen(new Set(instances.map((x, n) => (x.preflight.simulatable && !x.preflight.duplicate && !x.preflight.nearSubmitted ? n : -1)).filter((n) => n >= 0)))}>
                  New ones
                </Button>
                <Button size="sm" variant="ghost" onClick={() => setChosen(new Set())}>None</Button>
                <Button size="sm" variant="fire" loading={busy === 'run'} disabled={!chosen.size} onClick={simulate}>
                  <Play className="h-4 w-4" aria-hidden="true" /> Simulate {chosen.size ? chosen.size * (settings ? sweepSettings(settings, sweep).length : 1) : ''}
                </Button>
              </StepNav>
            </>
          ) : null}

          {shown === 'campaign' ? (
            <>
              <div className="min-h-0 flex-1 overflow-y-auto pr-1">
                <CampaignPanel ids={campaignIds} lib={lib} settings={settings} strategy={strategy} categories={data.categories} onOpenMissions={onOpenMissions} />
              </div>
              <StepNav onBack={() => setStep(instances ? 'instances' : 'fill')} />
            </>
          ) : null}
        </div>
      </Stepper>
    </div>
  );
}

/** The chosen template: its text, why it should work, its record and where it works. */
function TemplateCard({ t, onChanged, onEdit }: { t: TemplateView; onChanged: () => void; onEdit: (e: string) => void }) {
  const a = t.template;
  const s = t.stats;
  const origin = a.origin ?? 'builtin';
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(a.name);
  const [text, setText] = useState(a.template);
  const [why, setWhy] = useState(a.rationale);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    setName(origin === 'builtin' ? `${a.name} (mine)` : a.name);
    setText(a.template);
    setWhy(a.rationale);
    setEditing(false);
  }, [a.id, a.version]); // eslint-disable-line react-hooks/exhaustive-deps

  const example = useMemo(() => {
    const b: Record<string, string> = { f1: 'close', f2: 'volume', w: t.slots.find((x) => x.name === 'w')?.choices[0] ?? '21', w2: '63', g: 'industry', g2: 'sector' };
    return a.template.replace(/\{([a-z0-9_]+)\}/gi, (m, k: string) => b[k] ?? m);
  }, [a.template, t.slots]);

  async function save() {
    setBusy(true);
    try {
      const saved = await api.templateSave({ id: origin === 'builtin' ? null : a.id, name, template: text, rationale: why, structure: null });
      toast.success(origin === 'builtin' ? `Saved “${saved.name}” as your template` : `Saved version ${saved.version}`);
      setEditing(false);
      onChanged();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card className="p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <span className="mb-3 block h-px w-10 bg-accent" aria-hidden="true" />
          <h3 className="font-display text-2xl font-bold uppercase leading-none text-hi">{a.name}</h3>
          <p className="mt-2 flex flex-wrap items-center gap-2">
            <Badge variant={ORIGIN_TONE[origin]}>{ORIGIN_LABEL[origin]}</Badge>
            <Badge variant="neutral">{STRUCTURE_SHORT[a.structure] ?? a.structure}</Badge>
            {a.horizon ? <Badge variant="neutral">{a.horizon}</Badge> : null}
            <span className="font-data text-[10px] text-lo">{a.id} · v{a.version}</span>
          </p>
        </div>
        <div className="flex flex-wrap gap-1">
          <Button size="sm" variant="ghost" onClick={() => onEdit(example)} title="Open an example instance in the editor">
            <PenLine className="h-3.5 w-3.5" aria-hidden="true" /> Example
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setEditing((v) => !v)}>
            {origin === 'builtin' ? 'Save a copy' : 'Edit'}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            aria-label="Delete this template"
            onClick={() =>
              api
                .templateDelete(a.id)
                .then((deleted) => {
                  toast.success(deleted ? 'Deleted: its results stay in your records' : 'Already deleted');
                  onChanged();
                })
                .catch((e) => toast.error(errorMessage(e)))
            }
          >
            <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      </div>
      <div className="mt-4 border border-border bg-s2 p-3">
        <TemplateText text={a.template} />
      </div>
      <p className="mt-3 text-sm leading-relaxed text-md">{a.rationale}</p>
      {a.learnedFrom ? <p className="mt-1 text-xs text-gold-ink">Learned from candidate {a.learnedFrom}.</p> : null}
      <div className="mt-4 grid grid-cols-2 gap-3 md:grid-cols-4">
        <Mini label="Tries" value={`${s.tries}`} />
        <Mini label="Hits" value={`${s.hits}`} tone={s.hits ? 'text-success-ink' : 'text-hi'} />
        <Mini label="Promise" value={`${Math.round(t.promise * 100)}%`} />
        <Mini label="Best Sharpe" value={s.bestSharpe == null ? '—' : s.bestSharpe.toFixed(2)} />
      </div>
      {s.byCategory.length ? (
        <div className="mt-4 grid gap-1.5">
          <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Where it works</p>
          {s.byCategory.slice(0, 6).map((c) => (
            <div key={c.category} className="grid grid-cols-[minmax(0,9rem)_minmax(0,1fr)_7rem] items-center gap-3 text-xs">
              <span className="truncate text-hi" title={c.category}>{c.category}</span>
              <span className="block h-1.5 bg-s2" aria-hidden="true">
                <span className="block h-full bg-success" style={{ width: `${c.tries ? Math.round((c.hits / c.tries) * 100) : 0}%` }} />
              </span>
              <span className="text-right font-data text-[11px] text-md">{c.hits}/{c.tries}{c.bestSharpe != null ? ` · ${c.bestSharpe.toFixed(2)}` : ''}</span>
            </div>
          ))}
        </div>
      ) : (
        <p className="mt-4 text-xs text-lo">Not tried yet: fill it below; every run is recorded here.</p>
      )}
      <ToggleRow
        className="mt-4"
        label="Campaigns may use it"
        checked={a.enabled}
        onChange={(e) => api.archetypeEnable(a.id, e.target.checked).then(onChanged).catch((err) => toast.error(errorMessage(err)))}
      />
      {editing ? (
        <div className="mt-4 grid gap-3 border-t border-border pt-4">
          <Field label="Name">
            <Input value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="Template" hint="{f1} {f2} data fields · {w} {w2} windows · {g} a grouping">
            <Textarea className="font-data" rows={3} value={text} onChange={(e) => setText(e.target.value)} />
          </Field>
          <Field label="Why it should work">
            <Textarea rows={3} value={why} onChange={(e) => setWhy(e.target.value)} />
          </Field>
          <div className="flex gap-2">
            <Button variant="accent" loading={busy} onClick={save}>Save</Button>
            <Button variant="ghost" onClick={() => setEditing(false)}>Cancel</Button>
          </div>
        </div>
      ) : null}
    </Card>
  );
}

function Mini({ label, value, tone = 'text-hi' }: { label: string; value: string; tone?: string }) {
  return (
    <div className="border border-border p-2">
      <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{label}</p>
      <p className={cn('mt-0.5 font-data text-lg', tone)}>{value}</p>
    </div>
  );
}

/** The ticked templates (or the one shown) as a campaign: the bandit learns which fits which data. */
function CampaignPanel({ ids, lib, settings, strategy, categories, onOpenMissions }: { ids: string[]; lib: TemplateView[]; settings: SimSettings | null; strategy: DataStrategy; categories: string[]; onOpenMissions?: () => void }) {
  const [sims, setSims] = useState(60);
  const [useAi, setUseAi] = useState(false);
  const [busy, setBusy] = useState(false);
  const [started, setStarted] = useState<string | null>(null);
  const names = ids.map((id) => lib.find((t) => t.template.id === id)?.template.name ?? id);
  async function start() {
    if (!settings) return;
    setBusy(true);
    try {
      const id = await api.templateCampaign({ templateIds: ids, settings, strategy, categories, datasets: [], sims, useAi });
      setStarted(id);
      toast.success('Campaign started; it runs in the background.');
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Panel id="workbench.template.campaign" defaultOpen={false} title="Run as a campaign" eyebrow="Tick templates in the library to run several" summary={`${ids.length} template(s) · ${STRATEGIES.find((s) => s.value === strategy)?.label ?? strategy} · ${sims} simulations`}>
      <div className="grid gap-4">
        <p className="text-sm text-md">
          {names.length ? names.join(', ') : 'No template chosen'} in {settings ? `${settings.region} · D${settings.delay} · ${settings.universe}` : 'the scope above'}. Pitwall fills only these templates with data chosen by {STRATEGIES.find((s) => s.value === strategy)?.label.toLowerCase() ?? strategy}
          {categories.length ? ` from ${categories.join(', ')}` : ''}, learns which template suits which data as results arrive, and each result updates the templates' records.
        </p>
        <div className="flex flex-wrap items-end gap-4">
          <Field label="Simulations" className="w-36">
            <Input type="number" min={10} value={sims} onChange={(e) => setSims(Math.max(10, Number(e.target.value) || 10))} />
          </Field>
          <Checkbox label={<span className="inline-flex items-center gap-1"><Sparkles className="h-3.5 w-3.5" aria-hidden="true" /> Let the AI crew review candidates</span>} checked={useAi} onChange={(e) => setUseAi(e.target.checked)} />
          <Button variant="fire" loading={busy} disabled={!ids.length || !settings} onClick={start}>
            <Rocket className="h-4 w-4" aria-hidden="true" /> Start campaign
          </Button>
        </div>
        {started ? (
          <Callout tone="success">
            <span className="flex flex-wrap items-center justify-between gap-3">
              Mission {started} is running.
              {onOpenMissions ? <Button size="sm" variant="outline" onClick={onOpenMissions}>Open Mission Control</Button> : null}
            </span>
          </Callout>
        ) : null}
      </div>
    </Panel>
  );
}
