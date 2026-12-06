import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, Input, KeyValue, Panel, StepNav, Stepper, Textarea, cn, useStep, type Step } from '@pitwall/ui';
import { Bot, Layers, ListChecks, Play, Plus, Search, Sparkles, X } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type AlphaRow, type Ensemble, type ManualTrial, type SelectionCount, type SimSettings, type SuperExpansion, type SuperVocabulary, type WrittenDraft } from '../../ipc';
import { useCrew } from '../../components/AiNotice';
import { useRemembered } from '../../lib/useRemembered';
import { choicesOf, useSettingsForm } from '../../lib/useSettingsForm';
import { DRAFT_KEYS } from '../../lib/workbenchDraft';
import { WRITE_DONE, lastWrite, markPlaced, startWrite } from '../../lib/aiWrites';
import { remember, runJob, useJob } from '../../lib/kept';
import { SettingsPanel, settingsSummary } from '../race/SettingsPanel';
import { SubmitReview } from '../race/SubmitReview';
import { insertAt } from './useFxCheck';
import { useScreenActive } from '../../lib/screenActive';
import { useSimContext } from '../../lib/simContext';
import { AlphaActions } from '../../components/AlphaActions';

type StepId = 'scope' | 'selections' | 'count' | 'combos' | 'run';
const STEPS: StepId[] = ['scope', 'selections', 'count', 'combos', 'run'];

interface VarRow {
  name: string;
  values: string;
  paired: boolean;
}

const VAR = /\{([A-Za-z0-9_]+)\}/g;
const lines = (text: string) => text.split('\n').map((l) => l.trim()).filter(Boolean);
const list = (text: string) => text.split(',').map((v) => v.trim()).filter(Boolean);

/** The parts of a SuperAlpha trial's text (`selection: …` and `combo: …` lines). */
function parts(t: ManualTrial): { selection: string; combo: string } {
  const sel = /^selection: (.*)$/m.exec(t.expression)?.[1] ?? t.expression;
  const combo = /^combo: (.*)$/m.exec(t.expression)?.[1] ?? '';
  return { selection: sel, combo };
}

/** A selection's `&&` parts, dropping blanks and any existing `own`. */
const andParts = (selection: string) => selection.split('&&').map((p) => p.trim()).filter((p) => p && p !== 'own');

/**
 * A selection made self (`own && …`, only your own alphas) or non-self (no `own`), mirroring the
 * backend `with_own`. A non-self rewrite of a bare `own` leaves nothing, so that line is dropped.
 */
function withOwn(selection: string, own: boolean): string {
  const rest = andParts(selection);
  if (own) return rest.length ? `own && ${rest.join(' && ')}` : 'own';
  return rest.join(' && ');
}

/** Every template line made self or non-self; emptied lines (a bare `own` turned non-self) drop out. */
const applyOwn = (templates: string, own: boolean) => lines(templates).map((l) => withOwn(l, own)).filter(Boolean).join('\n');

/** Whether the templates are all self (every line keeps `own`), all non-self (none does), or mixed. */
function ownMode(templates: string): 'self' | 'nonself' | 'mixed' {
  const ls = lines(templates);
  if (!ls.length) return 'mixed';
  const withOwnCount = ls.filter((l) => l.split('&&').some((p) => p.trim() === 'own')).length;
  if (withOwnCount === ls.length) return 'self';
  if (withOwnCount === 0) return 'nonself';
  return 'mixed';
}

/**
 * The SuperAlpha lab, step by step the way ACE Studio runs SuperAlphas: the scope and SuperAlpha
 * settings; selections written from your alphas' properties (templates with `{variables}` expand
 * into many); BRAIN's count of the alphas each one picks (no simulation spent; thin ones are left
 * out); the combos and what to sweep; then the run, one simulation per SuperAlpha, at most three
 * at once, with the results as they land.
 */
export function SuperBench({ onOpenQueue }: { onOpenQueue?: () => void }) {
  const [step, setStep] = useStep('workbench.super', STEPS);
  // The scope and settings you research in, shared with the other benches and remembered.
  const [settings, setSettings] = useSimContext('SUPER');
  const [templates, setTemplates] = useRemembered('workbench.super.templates', 'own && category == "{category}"');
  const [vars, setVars] = useRemembered<VarRow[]>('workbench.super.vars', [{ name: 'category', values: 'PRICE_MOMENTUM, PRICE_REVERSION, FUNDAMENTAL', paired: false }]);
  const [combos, setCombos] = useRemembered('workbench.super.combos', '1');
  // What the templates expand to, BRAIN's counts and what you keep: kept across leaving the lab,
  // and a count that lands while you are elsewhere is here when you come back.
  const [expansion, setExpansion] = useRemembered<SuperExpansion | null>('workbench.super.expansion', null);
  const [counts, setCounts] = useRemembered<SelectionCount[] | null>('workbench.super.counts', null);
  const [kept, setKept] = useRemembered<string[]>('workbench.super.kept', []);
  const [universes, setUniverses] = useState<string[]>([]);
  const [neutralizations, setNeutralizations] = useState<string[]>([]);
  const [label, setLabel] = useRemembered('workbench.super.label', '');
  const [vocab, setVocab] = useState<SuperVocabulary | null>(null);

  useEffect(() => {
    api.superVocabulary().then(setVocab).catch(() => setVocab(null));
  }, []);

  // Another screen (an alpha's page, the SuperAlpha list) can open a SuperAlpha here.
  const takeDraft = useCallback(() => {
    try {
      const s = window.localStorage.getItem(`pw.${DRAFT_KEYS.selection}`);
      const c = window.localStorage.getItem(`pw.${DRAFT_KEYS.combo}`);
      if (s === null) return;
      setTemplates(JSON.parse(s) as string);
      if (c !== null) setCombos(JSON.parse(c) as string);
      window.localStorage.removeItem(`pw.${DRAFT_KEYS.selection}`);
      window.localStorage.removeItem(`pw.${DRAFT_KEYS.combo}`);
      setExpansion(null);
      setCounts(null);
      setStep('selections');
    } catch {
      // Nothing to take.
    }
  }, [setTemplates, setCombos, setStep]);
  useEffect(() => {
    takeDraft();
    window.addEventListener('pw:workbench-draft', takeDraft);
    return () => window.removeEventListener('pw:workbench-draft', takeDraft);
  }, [takeDraft]);

  // What the AI Engineer wrote goes straight into the selections (and its combos under Combos &
  // sweep), also when it landed while you were elsewhere.
  const placeWritten = useCallback(
    (ds: WrittenDraft[]) => {
      const pairs = ds.filter((d) => d.selection && d.combo).map((d) => [d.selection as string, d.combo as string] as const);
      if (!pairs.length) return 0;
      setTemplates((t) => {
        const have = lines(t);
        const add = pairs.map(([s]) => s).filter((s, i, all) => !have.includes(s) && all.indexOf(s) === i);
        return add.length ? [t.trimEnd(), ...add].filter(Boolean).join('\n') : t;
      });
      setCombos((c) => {
        const have = lines(c);
        const add = pairs.map(([, k]) => k).filter((k, i, all) => !have.includes(k) && all.indexOf(k) === i);
        if (!add.length) return c;
        const base = c.trim() && c.trim() !== '1' ? [c.trimEnd()] : [];
        return [...base, ...add].join('\n');
      });
      setExpansion(null);
      setCounts(null);
      return pairs.length;
    },
    [setTemplates, setCombos],
  );
  const takeWritten = useCallback(() => {
    const w = lastWrite('superalpha');
    if (!w || w.placed || !w.drafts.length) return;
    const n = placeWritten(w.drafts);
    markPlaced('superalpha');
    if (n) {
      setStep('selections');
      toast.success(`${n} SuperAlpha draft(s) from the AI Engineer added to Selections; their combos are under Combos & sweep`, { id: 'aiwrite-superalpha' });
    }
  }, [placeWritten, setStep]);
  useEffect(() => {
    takeWritten();
    const onDone = (e: Event) => {
      if ((e as CustomEvent<string>).detail === 'superalpha') takeWritten();
    };
    window.addEventListener(WRITE_DONE, onDone);
    return () => window.removeEventListener(WRITE_DONE, onDone);
  }, [takeWritten]);

  const selections = useMemo(() => (expansion ? expansion.selections.filter((s) => s.ok).map((s) => s.expression) : []), [expansion]);
  const chosen = counts ? selections.filter((s) => kept.includes(s)) : selections;
  const comboList = lines(combos).length ? lines(combos) : ['1'];
  const sweepU = universes.length ? universes : settings ? [settings.universe] : [];
  const sweepN = neutralizations.length ? neutralizations : settings ? [String(settings.neutralization)] : [];
  const cost = chosen.length * comboList.length * Math.max(1, sweepU.length) * Math.max(1, sweepN.length);

  const steps: Step[] = [
    { id: 'scope', title: 'Scope', summary: settings ? `${settings.region} · D${settings.delay} · limit ${String(settings.selectionLimit ?? '—')}` : 'choose the scope', done: !!settings },
    { id: 'selections', title: 'Selections', summary: expansion ? `${selections.length} compile${expansion.selections.length > selections.length ? ` · ${expansion.selections.length - selections.length} don't` : ''}` : `${lines(templates).length} template(s)`, done: selections.length > 0, disabled: !settings },
    { id: 'count', title: 'Count', summary: counts ? `${counts.filter((c) => c.usable).length} usable of ${counts.length}` : 'ask BRAIN (optional)', done: !!counts, disabled: !selections.length },
    { id: 'combos', title: 'Combos & sweep', summary: `${comboList.length} combo(s) × ${sweepU.length} universe(s) × ${sweepN.length} neutralization(s)`, done: cost > 0, disabled: !selections.length },
    { id: 'run', title: 'Run', summary: cost ? `${cost} SuperAlpha(s)` : 'nothing to run yet', disabled: !selections.length },
  ];

  return (
    <Stepper fill steps={steps} current={step} onChange={(id) => setStep(id as StepId)}>
      {step === 'scope' ? <ScopeStep settings={settings} onSettings={setSettings} onNext={() => setStep('selections')} /> : null}
      {step === 'selections' ? (
        <SelectionsStep
          vocab={vocab}
          templates={templates}
          onTemplates={(t) => {
            setTemplates(t);
            setExpansion(null);
            setCounts(null);
          }}
          vars={vars}
          onVars={(v) => {
            setVars(v);
            setExpansion(null);
            setCounts(null);
          }}
          expansion={expansion}
          onExpansion={(e) => {
            setExpansion(e);
            setCounts(null);
          }}
          onLoad={(a) => {
            setTemplates(a.selection ?? '');
            setCombos(a.combo ?? '1');
            setExpansion(null);
            setCounts(null);
          }}
          onEnsemble={(selection, combo) => {
            setTemplates(selection);
            setCombos(combo);
            setExpansion(null);
            setCounts(null);
          }}
          settings={settings}
          onBack={() => setStep('scope')}
          onNext={() => setStep('count')}
        />
      ) : null}
      {step === 'count' && settings ? (
        <CountStep
          settings={settings}
          selections={selections}
          counts={counts}
          kept={kept}
          min={vocab?.minComponents ?? 10}
          onKept={setKept}
          onSkip={() => {
            setCounts(null);
            setStep('combos');
          }}
          onBack={() => setStep('selections')}
          onNext={() => setStep('combos')}
        />
      ) : null}
      {step === 'combos' && settings ? (
        <CombosStep
          vocab={vocab}
          settings={settings}
          combos={combos}
          onCombos={setCombos}
          universes={sweepU}
          onUniverses={setUniverses}
          neutralizations={sweepN}
          onNeutralizations={setNeutralizations}
          onBack={() => setStep('count')}
          onNext={() => setStep('run')}
        />
      ) : null}
      {step === 'run' && settings ? (
        <RunStep
          settings={settings}
          selections={chosen}
          combos={comboList}
          universes={sweepU}
          neutralizations={sweepN}
          cost={cost}
          label={label}
          onLabel={setLabel}
          onBack={() => setStep('combos')}
          onOpenQueue={onOpenQueue}
        />
      ) : null}
      {step !== 'scope' && !settings ? <Callout tone="gold">Choose the scope first: the selection counts and the SuperAlpha settings depend on it.</Callout> : null}
    </Stepper>
  );
}

// ── Step 1: scope and settings ───────────────────────────────────────────────────────────────

function ScopeStep({ settings, onSettings, onNext }: { settings: SimSettings | null; onSettings: (s: SimSettings) => void; onNext: () => void }) {
  return (
    <div className="grid gap-4">
      <div className="grid min-w-0 gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <Card className="min-w-0 p-5">
          <p className="mb-3 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">SuperAlpha settings · {settingsSummary(settings)}</p>
          <SettingsPanel value={settings} onChange={onSettings} alphaType="SUPER" />
        </Card>
        <div className="grid min-w-0 content-start gap-4">
          <Pool settings={settings} />
          <Card className="min-w-0 p-5">
            <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">How a SuperAlpha works</p>
            <ol className="grid list-decimal gap-1.5 pl-5 text-xs leading-relaxed text-md">
              <li><span className="text-hi">Selection</span> picks your alphas by their properties (category, turnover, correlation…), best first, up to the selection limit.</li>
              <li><span className="text-hi">Combo</span> weights the picked alphas, for example by their recent returns.</li>
              <li>Each SuperAlpha is one simulation of its own; BRAIN runs at most three at once.</li>
            </ol>
          </Card>
        </div>
      </div>
      <StepNav onNext={onNext} nextDisabled={!settings} nextLabel="Write selections" hint={settings ? undefined : 'Sync access on the Data screen to choose a scope'} />
    </div>
  );
}

/** The alphas a selection chooses from: your submitted alphas in the settings' region and delay. */
function Pool({ settings }: { settings: SimSettings | null }) {
  const [rows, setRows] = useState<AlphaRow[] | null>(null);
  const region = settings?.region ?? null;
  const delay = settings?.delay ?? null;
  useEffect(() => {
    if (!region) return;
    api.alphas({ kind: 'REGULAR', region, delay, status: 'ACTIVE', order: 'sharpeDesc', limit: 2000 }).then(setRows).catch(() => setRows([]));
  }, [region, delay]);
  const sharpe = (rows ?? []).map((r) => r.is?.sharpe).filter((v): v is number => v != null);
  const median = sharpe.length ? [...sharpe].sort((a, b) => a - b)[Math.floor(sharpe.length / 2)] : null;
  const limit = typeof settings?.selectionLimit === 'number' ? settings.selectionLimit : null;
  return (
    <Card className="min-w-0 p-5">
      <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Alpha pool · what selections choose from</p>
      {rows && rows.length === 0 ? (
        <p className="text-sm text-md">No submitted alphas in {region} · D{delay} in your warehouse. Fetch your submitted alphas on the Data screen; a SuperAlpha combines them.</p>
      ) : (
        <KeyValue
          items={[
            { label: 'Submitted alphas', value: `${rows?.length ?? '…'}` },
            { label: 'Selection limit', value: limit == null ? '—' : `${limit}${rows && limit > rows.length ? ` (more than the ${rows.length} you have)` : ''}`, tone: rows && limit != null && limit > rows.length ? 'gold' : 'hi' },
            { label: 'Median Sharpe', value: median == null ? '—' : median.toFixed(2) },
          ]}
        />
      )}
    </Card>
  );
}

// ── Step 2: selections ────────────────────────────────────────────────────────────────────────

/**
 * The "Generate" control shared by the Selections and Combos steps. With no AI provider connected it
 * writes a fresh batch from your account's record (the rules) on a single click — the only engine
 * there is. With a provider connected it asks first, every click, whether this batch is written by
 * AI or from your record: you choose, the system never silently decides or falls back. A request in
 * flight shows a spinner and a second start is blocked.
 */
function GenerateControl({ settings, onRules, onAi }: { settings: SimSettings | null; onRules: () => Promise<void>; onAi: () => Promise<void> }) {
  const { crew } = useCrew();
  const hasProvider = !!crew && !crew.toLowerCase().startsWith('rules');
  const [busy, setBusy] = useState(false);
  const [choosing, setChoosing] = useState(false);

  async function run(which: 'rules' | 'ai') {
    setChoosing(false);
    setBusy(true);
    try {
      await (which === 'ai' ? onAi() : onRules());
    } catch {
      // onRules / onAi surface their own errors.
    } finally {
      setBusy(false);
    }
  }

  if (!settings) return null;
  if (!hasProvider) {
    return (
      <Button size="sm" variant="outline" className="h-7 px-2 text-[11px]" loading={busy} onClick={() => void run('rules')} title="Write a fresh batch from your account's record and vocabulary — no AI needed">
        <Sparkles className="h-3.5 w-3.5" aria-hidden="true" /> Generate
      </Button>
    );
  }
  if (choosing) {
    return (
      <span className="inline-flex items-center gap-1" role="group" aria-label="Write this batch with AI or from your record">
        <Button size="sm" variant="accent" className="h-7 px-2 text-[11px]" loading={busy} onClick={() => void run('ai')} title={crew ?? undefined}>
          <Bot className="h-3.5 w-3.5" aria-hidden="true" /> Use AI
        </Button>
        <Button size="sm" variant="outline" className="h-7 px-2 text-[11px]" loading={busy} onClick={() => void run('rules')} title="Write from your account's record — no AI">
          From record
        </Button>
        <Button size="sm" variant="ghost" className="h-7 px-2 text-[11px]" disabled={busy} onClick={() => setChoosing(false)}>
          Cancel
        </Button>
      </span>
    );
  }
  return (
    <Button size="sm" variant="outline" className="h-7 px-2 text-[11px]" loading={busy} onClick={() => setChoosing(true)} title="Generate a fresh batch — you'll choose AI or your account's record">
      <Sparkles className="h-3.5 w-3.5" aria-hidden="true" /> Generate
    </Button>
  );
}

function SelectionsStep({
  vocab,
  templates,
  onTemplates,
  vars,
  onVars,
  expansion,
  onExpansion,
  onLoad,
  onEnsemble,
  settings,
  onBack,
  onNext,
}: {
  settings: SimSettings | null;
  vocab: SuperVocabulary | null;
  templates: string;
  onTemplates: (t: string) => void;
  vars: VarRow[];
  onVars: (v: VarRow[]) => void;
  expansion: SuperExpansion | null;
  onExpansion: (e: SuperExpansion) => void;
  onLoad: (a: AlphaRow) => void;
  onEnsemble: (selection: string, combo: string) => void;
  onBack: () => void;
  onNext: () => void;
}) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const [busy, setBusy] = useState(false);
  const [filter, setFilter] = useState('');

  // Write fresh selections from your account's record and vocabulary — no AI. Appends to the box.
  async function generate() {
    if (!settings) return;
    try {
      const r = await api.superSuggest(settings, ownMode(templates) !== 'nonself', 10);
      if (!r.selections.length) {
        toast.error('No fresh selections to write here — your record may be thin in this scope, or the vocabulary is exhausted');
        return;
      }
      onTemplates(templates.trim() ? `${templates.trimEnd()}\n${r.selections.join('\n')}` : r.selections.join('\n'));
      toast.success(`${r.selections.length} selection(s) written from your record`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  // The AI Engineer writes selection+combo pairs; the parent's WRITE_DONE listener lands them (the
  // selection here, its combo under Combos & sweep), even if you move on while it runs.
  async function aiGenerate() {
    if (!settings) return;
    await startWrite('superalpha', { kind: 'superalpha', settings, idea: '', count: 10, own: ownMode(templates) !== 'nonself' }, 'added to Selections — their combos under Combos & sweep');
  }
  const used = useMemo(() => [...new Set([...templates.matchAll(VAR)].map((m) => m[1]))], [templates]);
  // Every {variable} the templates use gets a row; values for a known property are offered.
  useEffect(() => {
    const missing = used.filter((u) => !vars.some((v) => v.name === u));
    if (missing.length) onVars([...vars, ...missing.map((name) => ({ name, values: '', paired: false }))]);
  }, [used]); // eslint-disable-line react-hooks/exhaustive-deps

  async function expand() {
    setBusy(true);
    try {
      const variables = Object.fromEntries(vars.filter((v) => used.includes(v.name)).map((v) => [v.name, list(v.values)]));
      const paired = vars.filter((v) => v.paired && used.includes(v.name)).map((v) => v.name);
      const e = await api.superExpand(lines(templates), variables, paired.length > 1 ? [paired] : []);
      onExpansion(e);
      if (e.error) toast.error(e.error);
      return e;
    } catch (err) {
      toast.error(errorMessage(err));
      return null;
    } finally {
      setBusy(false);
    }
  }

  const attrs = (vocab?.attributes ?? []).filter((a) => !filter || a.name.includes(filter.toLowerCase()) || a.help.toLowerCase().includes(filter.toLowerCase()));
  const ok = expansion?.selections.filter((s) => s.ok).length ?? 0;
  const ownState = ownMode(templates);
  return (
    <div className="grid gap-4">
      <div className="grid min-w-0 gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <div className="grid min-w-0 content-start gap-4">
          <Card className="min-w-0 p-5">
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
              <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Selections · one per line · {'{name}'} takes values below</p>
              <span className="flex flex-wrap items-center gap-1">
                <span className="inline-flex overflow-hidden rounded border border-border" role="radiogroup" aria-label="Self or non-self SuperAlphas">
                  {([['self', 'Self', 'Only your own alphas: every selection keeps `own`'], ['nonself', 'Non-self', "No `own` condition: other people's alphas too"]] as const).map(([v, text, title]) => (
                    <button
                      key={v}
                      type="button"
                      role="radio"
                      aria-checked={ownState === v}
                      title={title}
                      onClick={() => onTemplates(applyOwn(templates, v === 'self'))}
                      className={cn('px-2 py-1 font-body text-[11px] font-semibold uppercase tracking-widest', ownState === v ? 'bg-accent/15 text-accent-ink' : 'text-lo hover:text-hi')}
                    >
                      {text}
                    </button>
                  ))}
                </span>
                {(vocab?.selectionExamples ?? []).slice(0, 3).map((e) => (
                  <button key={e} type="button" title={`Add: ${e}`} onClick={() => onTemplates(templates.trim() ? `${templates.trimEnd()}\n${e}` : e)} className="ah-focus-ring inline-flex max-w-[16rem] items-center gap-1 border border-border px-2 py-1 font-data text-[11px] text-md hover:border-border-hi hover:text-hi">
                    <Plus className="h-3 w-3 shrink-0 text-accent-ink" aria-hidden="true" />
                    <span className="truncate">{e}</span>
                  </button>
                ))}
                <GenerateControl settings={settings} onRules={generate} onAi={aiGenerate} />
              </span>
            </div>
            <Textarea ref={ref} rows={5} className="font-data text-xs" value={templates} onChange={(e) => onTemplates(e.target.value)} spellCheck={false} aria-label="Selection templates" placeholder={'own && category == "{category}"\nown && turnover < 0.3 && self_correlation <= 0.6'} />
            {used.length ? (
              <div className="mt-3 grid gap-2">
                {vars
                  .filter((v) => used.includes(v.name))
                  .map((v) => {
                    const known = vocab?.attributes.find((a) => a.name === v.name || (v.name === 'datacategory' && a.name === 'datacategories'));
                    const set = (patch: Partial<VarRow>) => onVars(vars.map((x) => (x.name === v.name ? { ...x, ...patch } : x)));
                    return (
                      <div key={v.name} className="grid min-w-0 grid-cols-[7rem_minmax(0,1fr)_auto] items-center gap-2">
                        <span className="truncate font-data text-xs text-accent-ink">{`{${v.name}}`}</span>
                        <Input className="h-9 min-w-0 text-xs" value={v.values} onChange={(e) => set({ values: e.target.value })} placeholder="values, comma-separated" aria-label={`Values for ${v.name}`} />
                        <span className="flex items-center gap-1">
                          {known?.values.length ? (
                            <Button size="sm" variant="ghost" title={`Every ${known.name} value`} onClick={() => set({ values: known.values.filter((x) => x !== 'NONE').join(', ') })}>
                              all
                            </Button>
                          ) : null}
                          {used.length > 1 ? <Checkbox label="pair" checked={v.paired} onChange={(e) => set({ paired: e.target.checked })} title="Paired variables advance together instead of in every combination" /> : null}
                        </span>
                      </div>
                    );
                  })}
              </div>
            ) : null}
          </Card>
          {expansion ? (
            <Card className="min-w-0 p-5">
              <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">
                {expansion.selections.length} selection(s) · {ok} compile{expansion.truncated ? ' · stopped at 500' : ''}
              </p>
              <ul className="grid max-h-56 gap-1 overflow-y-auto pr-1">
                {expansion.selections.map((s) => (
                  <li key={s.expression} className="flex min-w-0 items-start gap-2 text-xs">
                    <Badge variant={s.ok ? 'success' : 'danger'}>{s.ok ? 'ok' : 'error'}</Badge>
                    <span className="min-w-0 flex-1 break-all font-data text-hi">{s.expression}</span>
                    <AlphaActions expression={s.expression} submit={false} open={false} />
                    {s.error ? <span className="min-w-0 basis-full pl-10 text-danger-ink">{s.error}</span> : null}
                  </li>
                ))}
              </ul>
            </Card>
          ) : null}
        </div>
        <div className="grid min-w-0 content-start gap-4">
          <Card className="min-w-0 p-5">
            <div className="mb-2 flex items-center justify-between gap-2">
              <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Alpha properties · click to insert</p>
              <span className="relative">
                <Search className="pointer-events-none absolute left-2 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-lo" aria-hidden="true" />
                <Input className="h-8 w-36 pl-7 text-xs" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="filter" aria-label="Filter properties" />
              </span>
            </div>
            <ul className="grid max-h-72 gap-0.5 overflow-y-auto pr-1">
              {attrs.map((a) => (
                <li key={a.name}>
                  <button type="button" className="ah-focus-ring flex w-full min-w-0 items-start gap-2 border border-transparent px-2 py-1 text-left hover:border-border" title={a.values.length ? `Values: ${a.values.join(', ')}` : a.help} onClick={() => insertAt(ref.current, templates, a.name === 'own' ? 'own && ' : ` && ${a.example}`, onTemplates)}>
                    <Plus className="mt-0.5 h-3 w-3 shrink-0 text-accent-ink" aria-hidden="true" />
                    <span className="grid min-w-0">
                      <span className="truncate font-data text-xs text-hi">{a.example}</span>
                      <span className="truncate text-[11px] text-lo">
                        {a.help} · {a.kind}
                      </span>
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </Card>
          <BuildEnsemble settings={settings} onUse={onEnsemble} />
          <YourSuperAlphas onLoad={onLoad} />
        </div>
      </div>
      <StepNav
        onBack={onBack}
        hint={expansion && !ok ? 'No selection compiles yet' : 'Expanding is free; nothing is sent to BRAIN'}
        onNext={() => {
          // The first press shows what the templates expand to; the next one moves on.
          if (!expansion) void expand();
          else if (ok) onNext();
        }}
        nextDisabled={busy || !lines(templates).length || (!!expansion && !ok)}
        nextLabel={expansion ? 'Count them' : 'Expand and check'}
      >
        {expansion ? (
          <Button size="sm" variant="outline" onClick={expand} loading={busy}>
            <ListChecks className="h-3.5 w-3.5" aria-hidden="true" /> Expand again
          </Button>
        ) : null}
      </StepNav>
    </div>
  );
}

/**
 * Your least-correlated set with the best combined Sharpe in the scope's region and delay, chosen
 * from your alphas' daily PnL. Using it tags the members on BRAIN (so the selection picks exactly
 * them) and writes the selection and a diversification combo.
 */
function BuildEnsemble({ settings, onUse }: { settings: SimSettings | null; onUse: (selection: string, combo: string) => void }) {
  const [size, setSize] = useRemembered('workbench.super.ensembleSize', 12);
  const [maxCorr, setMaxCorr] = useRemembered('workbench.super.ensembleCorr', 0.6);
  const [ens, setEns] = useState<Ensemble | null>(null);
  const [busy, setBusy] = useState<'build' | 'use' | null>(null);
  const region = settings?.region ?? null;
  const delay = settings?.delay ?? 1;

  async function build() {
    if (!region) return;
    setBusy('build');
    try {
      const e = await api.ensembleBuild(region, delay, size, maxCorr);
      setEns(e);
      if (!e.members.length) toast.error(e.considered ? 'No set fits the correlation cap: raise it' : `No alphas with daily PnL in ${region} · D${delay}: fetch PnL on the Data screen`);
    } catch (err) {
      toast.error(errorMessage(err));
    } finally {
      setBusy(null);
    }
  }
  async function use() {
    if (!ens?.members.length) return;
    setBusy('use');
    try {
      const r = await api.alphasEdit(ens.members.map((m) => m.alphaId), { addTags: [ens.tag] });
      if (r.failed) toast.error(`${r.failed} member(s) could not be tagged; the selection picks only the ${r.changed} tagged`);
      else toast.success(`${r.changed} member(s) tagged ${ens.tag}; selection and combo written`);
      onUse(ens.selection, ens.combo);
    } catch (err) {
      toast.error(errorMessage(err));
    } finally {
      setBusy(null);
    }
  }
  const gain = ens && ens.bestSingleSharpe > 0 ? ens.combinedSharpe / ens.bestSingleSharpe : null;
  return (
    <Panel id="workbench.super.ensemble" defaultOpen={false} title="Build from your best uncorrelated set" summary={ens ? `${ens.members.length} member(s) · combined Sharpe ${ens.combinedSharpe.toFixed(2)}` : region ? `${region} · D${delay}` : 'choose the scope'}>
      <p className="mb-2 text-xs text-md">Picks your alphas whose daily PnL combines best, never two correlating above the cap.</p>
      <div className="flex flex-wrap items-end gap-2">
        <label className="grid gap-1 text-[11px] text-lo">
          Members (at most)
          <Input type="number" min={2} max={60} className="h-8 w-20 text-xs" value={size} onChange={(e) => setSize(Math.max(2, Math.min(60, Number(e.target.value) || 2)))} />
        </label>
        <label className="grid gap-1 text-[11px] text-lo">
          Max correlation
          <Input type="number" min={0.05} max={0.95} step={0.05} className="h-8 w-20 text-xs" value={maxCorr} onChange={(e) => setMaxCorr(Math.max(0.05, Math.min(0.95, Number(e.target.value) || 0.6)))} />
        </label>
        <Button size="sm" variant="outline" onClick={build} loading={busy === 'build'} disabled={!region || !!busy}>
          <Layers className="h-3.5 w-3.5" aria-hidden="true" /> Find the set
        </Button>
      </div>
      {ens?.members.length ? (
        <div className="mt-3 grid gap-2">
          <p className="font-data text-[11px] text-md">
            Combined {ens.combinedSharpe.toFixed(2)} vs best single {ens.bestSingleSharpe.toFixed(2)}
            {gain ? ` (${gain >= 1 ? '+' : ''}${Math.round((gain - 1) * 100)}%)` : ''} · from {ens.considered} with PnL
          </p>
          <ul className="grid max-h-48 gap-0.5 overflow-y-auto pr-1">
            {ens.members.map((m) => (
              <li key={m.alphaId} className="grid grid-cols-[minmax(0,1fr)_auto_auto_auto] gap-2 font-data text-[11px]">
                <span className="truncate text-hi">{m.alphaId}</span>
                <span className="text-lo" title="Its own Sharpe">S {m.sharpe.toFixed(2)}</span>
                <span className="text-lo" title="Its highest correlation with an earlier member">ρ {m.maxCorr.toFixed(2)}</span>
                <span className="text-md" title="The combination's Sharpe once it joined">→ {m.combinedAfter.toFixed(2)}</span>
              </li>
            ))}
          </ul>
          <Button size="sm" onClick={use} loading={busy === 'use'} disabled={!!busy} title={`Adds the tag ${ens.tag} to the members on BRAIN, then writes the selection and combo`}>
            Tag on BRAIN and use
          </Button>
        </div>
      ) : null}
    </Panel>
  );
}

/** Your SuperAlphas from the warehouse, to start from one. */
function YourSuperAlphas({ onLoad }: { onLoad: (a: AlphaRow) => void }) {
  const [rows, setRows] = useState<AlphaRow[] | null>(null);
  useEffect(() => {
    api.alphas({ kind: 'SUPER', order: 'sharpeDesc', limit: 12 }).then(setRows).catch(() => setRows([]));
  }, []);
  return (
    <Panel id="workbench.super.mine" defaultOpen={false} title="Start from one of yours" summary={rows ? `${rows.length} SuperAlpha(s) in your warehouse` : '…'}>
      {rows && rows.length === 0 ? <p className="text-sm text-md">None fetched yet.</p> : null}
      <ul className="grid max-h-60 gap-2 overflow-y-auto pr-1">
        {(rows ?? []).map((a) => (
          <li key={a.alphaId} className="border border-border p-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="flex min-w-0 items-center gap-2">
                <Layers className="h-4 w-4 shrink-0 text-gold-ink" aria-hidden="true" />
                <span className="font-data text-xs text-hi">{a.alphaId}</span>
                <span className="font-data text-[11px] text-lo">Sharpe {a.is?.sharpe?.toFixed(2) ?? '—'}</span>
              </span>
              <Button size="sm" variant="outline" onClick={() => onLoad(a)}>
                Load
              </Button>
            </div>
            <p className="mt-1 truncate font-data text-[11px] text-md" title={a.selection ?? ''}>
              {a.selection ?? '—'}
            </p>
          </li>
        ))}
      </ul>
    </Panel>
  );
}

// ── Step 3: counts ────────────────────────────────────────────────────────────────────────────

function CountStep({
  settings,
  selections,
  counts,
  kept,
  min,
  onKept,
  onSkip,
  onBack,
  onNext,
}: {
  settings: SimSettings;
  selections: string[];
  counts: SelectionCount[] | null;
  kept: string[];
  min: number;
  onKept: (k: string[]) => void;
  onSkip: () => void;
  onBack: () => void;
  onNext: () => void;
}) {
  const busy = useJob('super.count');
  async function count() {
    toast.loading(`BRAIN is counting ${selections.length} selection(s): at most 40 s each, 3 minutes in all`, { id: 'super-count' });
    try {
      await runJob('super.count', () => api.superCount(settings, selections), (c) => {
        remember('workbench.super.counts', c);
        remember('workbench.super.kept', c.filter((x) => x.usable).map((x) => x.selection));
        const missing = c.filter((x) => x.count == null);
        if (missing.length === c.length && c.length) toast.error(`BRAIN counted none: ${missing[0].message}`, { id: 'super-count', duration: 10000 });
        else if (missing.length) toast(`${c.length - missing.length} counted; ${missing.length} not: ${missing[0].message}`, { id: 'super-count', duration: 8000 });
        else toast.success(`${c.length} counted, the usable ones kept (Workbench → SuperAlpha → Count)`, { id: 'super-count' });
      });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'super-count' });
    }
  }
  const rows = counts ? [...counts].sort((a, b) => (b.count ?? -1) - (a.count ?? -1)) : null;
  const max = Math.max(1, ...(counts ?? []).map((c) => c.count ?? 0));
  return (
    <div className="grid gap-4">
      <Card className="min-w-0 p-5">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <p className="text-xs text-md">
            BRAIN counts how many of your alphas in {settings.region} · D{settings.delay} each selection picks ({String(settings.selectionHandling ?? 'POSITIVE').toLowerCase()}, limit {String(settings.selectionLimit ?? '—')}). Under {min} makes a thin SuperAlpha. Counting spends no simulations.
          </p>
          <Button size="sm" variant={counts ? 'outline' : 'accent'} loading={busy} onClick={count} disabled={!selections.length}>
            <Sparkles className="h-3.5 w-3.5" aria-hidden="true" /> {counts ? 'Count again' : `Ask BRAIN (${Math.min(selections.length, 60)})`}
          </Button>
        </div>
        {rows ? (
          <ul className="grid max-h-[46vh] gap-1 overflow-y-auto pr-1">
            {rows.map((c) => {
              const on = kept.includes(c.selection);
              return (
                <li key={c.selection} className={cn('grid min-w-0 grid-cols-[auto_minmax(0,1fr)_8rem] items-center gap-3 border border-transparent px-2 py-1', on && 'border-border bg-s2')}>
                  <input type="checkbox" className="h-4 w-4 accent-accent" checked={on} aria-label={`Keep ${c.selection}`} onChange={(e) => onKept(e.target.checked ? [...kept, c.selection] : kept.filter((k) => k !== c.selection))} />
                  <span className="grid min-w-0">
                    <span className="truncate font-data text-xs text-hi" title={c.selection}>
                      {c.selection}
                    </span>
                    {c.message ? <span className="truncate text-[11px] text-gold-ink">{c.message}</span> : null}
                  </span>
                  <span className="flex items-center gap-2">
                    <span className="h-1.5 flex-1 bg-s3">
                      <span className={cn('block h-full', c.usable ? 'bg-success' : 'bg-gold')} style={{ width: `${((c.count ?? 0) / max) * 100}%` }} />
                    </span>
                    <span className={cn('w-8 text-right font-data text-xs', c.usable ? 'text-success-ink' : 'text-gold-ink')}>{c.count ?? '?'}</span>
                  </span>
                </li>
              );
            })}
          </ul>
        ) : (
          <p className="text-sm text-lo">{selections.length} selection(s) ready to count.</p>
        )}
      </Card>
      <StepNav onBack={onBack} onNext={onNext} nextDisabled={!!counts && !kept.length} nextLabel={counts ? `Use ${kept.length} selection(s)` : 'Next'} hint={counts && !kept.length ? 'Keep at least one selection' : undefined}>
        {!counts ? (
          <Button size="sm" variant="ghost" onClick={onSkip}>
            Skip counting
          </Button>
        ) : null}
      </StepNav>
    </div>
  );
}

// ── Step 4: combos and sweep ─────────────────────────────────────────────────────────────────

function Chips({ all, chosen, onChange, label }: { all: string[]; chosen: string[]; onChange: (v: string[]) => void; label: string }) {
  return (
    <div className="grid gap-1.5">
      <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">{label}</p>
      <div className="flex flex-wrap gap-1.5">
        {all.map((v) => {
          const on = chosen.includes(v);
          return (
            <button key={v} type="button" aria-pressed={on} onClick={() => onChange(on ? chosen.filter((x) => x !== v) : [...chosen, v])} className={cn('ah-focus-ring border px-2 py-1 font-data text-[11px] transition-colors', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}>
              {v}
            </button>
          );
        })}
      </div>
    </div>
  );
}

function CombosStep({
  vocab,
  settings,
  combos,
  onCombos,
  universes,
  onUniverses,
  neutralizations,
  onNeutralizations,
  onBack,
  onNext,
}: {
  vocab: SuperVocabulary | null;
  settings: SimSettings;
  combos: string;
  onCombos: (c: string) => void;
  universes: string[];
  onUniverses: (u: string[]) => void;
  neutralizations: string[];
  onNeutralizations: (n: string[]) => void;
  onBack: () => void;
  onNext: () => void;
}) {
  const ref = useRef<HTMLTextAreaElement>(null);
  // Write fresh combo expressions from BRAIN's recommended forms — no AI. Appends to the box.
  async function generate() {
    try {
      const r = await api.superSuggest(settings, true, 10);
      if (!r.combos.length) {
        toast.error('No fresh combos to write right now — the vocabulary may be exhausted for your account');
        return;
      }
      onCombos(combos.trim() ? `${combos.trimEnd()}\n${r.combos.join('\n')}` : r.combos.join('\n'));
      toast.success(`${r.combos.length} combo(s) written`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }
  // The AI Engineer writes selection+combo pairs; the parent lands each combo here (and its
  // selection under Selections) through its WRITE_DONE listener, even while you move on.
  async function aiGenerate() {
    await startWrite('superalpha', { kind: 'superalpha', settings, idea: '', count: 10, own: true }, 'combos added under Combos & sweep — their selections under Selections');
  }
  const form = useSettingsForm({ alphaType: 'SUPER', instrumentType: settings.instrumentType, region: settings.region, delay: settings.delay, universe: settings.universe });
  const allU = form?.universes.length ? form.universes : [settings.universe];
  const allN = choicesOf(form, 'neutralization');
  return (
    <div className="grid gap-4">
      <div className="grid min-w-0 gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <Card className="min-w-0 p-5">
          <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
            <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Combos · one per line · `1` weights the picked alphas equally</p>
            <GenerateControl settings={settings} onRules={generate} onAi={aiGenerate} />
          </div>
          <Textarea ref={ref} rows={5} className="font-data text-xs" value={combos} onChange={(e) => onCombos(e.target.value)} spellCheck={false} aria-label="Combo expressions" />
          <div className="mt-3 grid gap-2">
            <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Examples</p>
            <ul className="grid gap-1">
              {(vocab?.comboExamples ?? []).map((c) => (
                <li key={c}>
                  <button type="button" className="ah-focus-ring flex w-full min-w-0 items-start gap-2 border border-transparent px-2 py-1 text-left hover:border-border" onClick={() => onCombos(lines(combos).includes(c) ? combos : `${combos.trimEnd()}\n${c}`.trim())}>
                    <Plus className="mt-0.5 h-3 w-3 shrink-0 text-accent-ink" aria-hidden="true" />
                    <span className="truncate font-data text-xs text-hi" title={c}>
                      {c}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
            <p className="text-[11px] text-lo">
              Statistics a combo can weight by (<span className="font-data">stats = generate_stats(alpha); stats.…</span>):{' '}
              {(vocab?.stats ?? []).map((s) => (
                <button key={s} type="button" className="ah-focus-ring mr-1 font-data text-accent-ink hover:underline" onClick={() => insertAt(ref.current, combos, `stats.${s}`, onCombos)}>
                  {s}
                </button>
              ))}
            </p>
          </div>
        </Card>
        <Card className="grid min-w-0 content-start gap-4 p-5">
          <Chips label="Universes to sweep" all={allU} chosen={universes} onChange={onUniverses} />
          {allN.length ? <Chips label="Neutralizations to sweep" all={allN} chosen={neutralizations} onChange={onNeutralizations} /> : null}
          <p className="text-[11px] text-lo">Each choice multiplies the run: every selection is simulated with every combo in every universe and neutralization chosen here. The other settings are the scope step's.</p>
        </Card>
      </div>
      <StepNav onBack={onBack} onNext={onNext} nextLabel="Review the run" />
    </div>
  );
}

// ── Step 5: run and results ──────────────────────────────────────────────────────────────────

const PASS = { sharpe: 1.25, fitness: 1, turnover: 0.7 };

function RunStep({
  settings,
  selections,
  combos,
  universes,
  neutralizations,
  cost,
  label,
  onLabel,
  onBack,
  onOpenQueue,
}: {
  settings: SimSettings;
  selections: string[];
  combos: string[];
  universes: string[];
  neutralizations: string[];
  cost: number;
  label: string;
  onLabel: (l: string) => void;
  onBack: () => void;
  onOpenQueue?: () => void;
}) {
  const screenActive = useScreenActive();
  const [busy, setBusy] = useState(false);
  const [trials, setTrials] = useState<ManualTrial[]>([]);
  const [reviewing, setReviewing] = useState<string | null>(null);
  const load = useCallback(() => {
    if (!label) return;
    api
      .queueOverview()
      .then((q) => setTrials(q.trials.filter((t) => t.kind === 'SUPER' && t.label === label)))
      .catch(() => undefined);
  }, [label]);
  useEffect(load, [load]);
  const live = trials.some((t) => t.state === 'queued' || t.state === 'running');
  useEffect(() => {
    if (!screenActive) return;
    if (!live) return;
    const id = setInterval(load, 2500);
    return () => clearInterval(id);
  }, [live, load, screenActive]);

  async function run() {
    const name = label.trim() || `SuperAlpha lab ${new Date().toISOString().slice(0, 16).replace('T', ' ')}`;
    onLabel(name);
    setBusy(true);
    try {
      const q = await api.superQueue(selections, combos, { universes, neutralizations }, settings, name);
      const sent = q.filter((x) => x.jobId).length;
      const reused = q.filter((x) => x.reused).length;
      const bad = q.filter((x) => x.error);
      toast.success(`Queued ${sent} SuperAlpha(s)${reused ? `; ${reused} reused from earlier runs` : ''}${bad.length ? `; ${bad.length} not queued` : ''}`);
      if (bad.length) toast.error(bad[0].error ?? 'not queued');
      setTimeout(load, 300);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const passed = (t: ManualTrial) => (t.sharpe ?? -9) >= PASS.sharpe && (t.fitness ?? -9) >= PASS.fitness && (t.turnover ?? 9) < PASS.turnover;
  const sorted = [...trials].sort((a, b) => Number(passed(b)) - Number(passed(a)) || (b.fitness ?? -9) - (a.fitness ?? -9));
  return (
    <div className="grid gap-4">
      {reviewing ? <SubmitReview alphaId={reviewing} onClose={() => setReviewing(null)} onSubmitted={load} /> : null}
      <Card className="min-w-0 p-5">
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div className="grid min-w-0 gap-1">
            <p className="font-data text-sm text-hi">
              {selections.length} selection(s) × {combos.length} combo(s) × {universes.length} universe(s) × {neutralizations.length} neutralization(s) = {cost} SuperAlpha(s)
            </p>
            <p className="text-[11px] text-lo">
              {settings.region} · D{settings.delay} · one simulation each, never batched · at most 3 with BRAIN at once · repeats are reused, not re-simulated
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Input className="h-9 w-56 text-xs" value={label} onChange={(e) => onLabel(e.target.value)} placeholder="Name this run (optional)" aria-label="Run name" />
            <Button variant="accent" loading={busy} disabled={!cost || cost > 200} onClick={run}>
              <Play className="h-4 w-4" aria-hidden="true" /> Simulate {cost}
            </Button>
          </div>
        </div>
        {cost > 200 ? <p className="mt-2 text-xs text-gold-ink">At most 200 at once: keep fewer selections, combos or sweep values.</p> : null}
      </Card>
      <Card className="min-w-0 p-5">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">
            Results{label ? ` · ${label}` : ''} · {trials.filter((t) => t.state === 'done').length}/{trials.length} done · {trials.filter(passed).length} pass Sharpe ≥ {PASS.sharpe}, fitness ≥ {PASS.fitness}, turnover &lt; {PASS.turnover}
          </p>
          {onOpenQueue ? (
            <Button size="sm" variant="ghost" onClick={onOpenQueue}>
              Open the queue
            </Button>
          ) : null}
        </div>
        {sorted.length === 0 ? (
          <p className="text-sm text-lo">Nothing run under this name yet.</p>
        ) : (
          <div className="max-h-[40vh] overflow-y-auto border border-border">
            <table className="w-full table-fixed border-collapse text-xs">
              <thead className="sticky top-0 bg-s2">
                <tr>
                  <th className="px-3 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Selection → combo</th>
                  <th className="hidden w-44 px-2 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo lg:table-cell">Universe · neutr.</th>
                  <th className="w-20 px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Sharpe</th>
                  <th className="w-20 px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Fitness</th>
                  <th className="hidden w-20 px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo md:table-cell">Turnover</th>
                  <th className="w-40 px-2 py-2" />
                </tr>
              </thead>
              <tbody>
                {sorted.map((t) => {
                  const p = parts(t);
                  const s = t.settings as Record<string, unknown>;
                  return (
                    <tr key={t.id} className="border-t border-border">
                      <td className="px-3 py-1.5">
                        <span className="block truncate font-data text-hi" title={p.selection}>
                          {p.selection}
                        </span>
                        <span className="block truncate font-data text-[11px] text-lo" title={p.combo}>
                          → {p.combo}
                        </span>
                      </td>
                      <td className="hidden truncate px-2 py-1.5 font-data text-[11px] text-md lg:table-cell">
                        {String(s.universe)} · {String(s.neutralization)}
                      </td>
                      <td className="px-2 py-1.5 text-right font-data text-hi">{t.sharpe?.toFixed(2) ?? '—'}</td>
                      <td className="px-2 py-1.5 text-right font-data text-md">{t.fitness?.toFixed(2) ?? '—'}</td>
                      <td className="hidden px-2 py-1.5 text-right font-data text-md md:table-cell">{t.turnover != null ? `${(t.turnover * 100).toFixed(0)}%` : '—'}</td>
                      <td className="px-2 py-1.5 text-right">
                        {t.alphaId ? (
                          <span className="flex items-center justify-end gap-1">
                            {passed(t) ? <Badge variant="success">pass</Badge> : null}
                            <Button size="sm" variant="ghost" onClick={() => setReviewing(t.alphaId)}>
                              Review
                            </Button>
                          </span>
                        ) : (
                          <Badge variant={t.state === 'failed' ? 'danger' : 'neutral'} title={t.error ? JSON.stringify(t.error) : undefined}>
                            {t.state === 'failed' ? (
                              <>
                                <X className="h-3 w-3" aria-hidden="true" /> failed
                              </>
                            ) : (
                              t.state
                            )}
                          </Badge>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </Card>
      <StepNav onBack={onBack} hint={live ? 'Running; results land here as they finish' : undefined} />
    </div>
  );
}
