import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import toast from '../../lib/toast';
import { Badge, Button, Callout, Card, Checkbox, Input, NativeSelect, cn } from '@pitwall/ui';
import { Dna, GitCompareArrows, PencilLine, Play, RefreshCw, Search, ShieldCheck, Shuffle } from 'lucide-react';
import { api, errorMessage, type CatalogScope, type DecorrelateComparison, type DecorrelateOriginal, type DecorrelatePlan, type DecorrelateVariant, type GeneticSpec, type ManualRequest, type ReworkGoal, type SimSettings } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { sendToWorkbench } from '../../lib/workbenchDraft';
import { AlphaActions } from '../../components/AlphaActions';
import { MatrixFieldPicker } from './PythonBench';
import { FieldSetPicker } from '../../components/FieldSetPicker';
import { Drawer } from '../../components/Drawer';
import { ExperimentEvidence } from '../../components/ExperimentEvidence';

type Method = DecorrelateVariant['method'] | 'ratios' | 'exposures' | 'timing';

function methodFor(v: DecorrelateVariant): Method {
  if (v.method !== 'rewrite') return v.method;
  if (v.kind === 'arithmetic') return 'ratios';
  if (v.kind === 'group' || v.kind === 'factor') return 'exposures';
  if (v.kind === 'condition' || v.kind === 'horizon' || v.kind === 'smooth') return 'timing';
  return 'rewrite';
}

const KIND_TITLE: Record<string, string> = {
  history: 'Against its own history',
  smooth: 'Smoother',
  group: 'Within groups',
  shape: 'Another shape across stocks',
  tails: 'Tails tamed',
  factor: 'Its data’s common part taken out',
  condition: 'Traded on eventful days only',
  horizon: 'Another horizon',
  wrap: 'Wrapped by every operator (one input, or one input and a lookback)',
  hold: 'Held until it moves enough',
  target: 'Decayed to a target turnover',
  clip: 'Extremes clipped, weights capped',
  bound: 'Bounded across stocks',
  settings: 'The alpha as it is, with other settings',
  arithmetic: 'Ratios and historical comparisons',
  genetic: 'Operators replaced',
  field: 'Carried onto other data',
};

const METHODS: { value: Method; label: string; title: string }[] = [
  { value: 'rewrite', label: 'Rewrite', title: 'The signal distributed differently: against its own history, within groups, another shape, its data’s common part taken out, another horizon' },
  { value: 'ratios', label: 'Ratios', title: 'Bounded spreads, changes and scale comparisons' },
  { value: 'exposures', label: 'Exposures', title: 'Peer groups and shared factor exposures' },
  { value: 'timing', label: 'Timing', title: 'Lookbacks, smoothing and event filters' },
  { value: 'wrap', label: 'Wrap', title: 'The whole alpha inside another operator (for turnover and drawdown, only the operators that cut them)' },
  { value: 'settings', label: 'Settings', title: 'The alpha as it is, simulated with other settings' },
  { value: 'field', label: 'Field swaps', title: 'The same expression using your replacement fields' },
  { value: 'genetic', label: 'Genetic', title: 'Replace operators with others that fit the expression' },
];

const GOALS: { value: ReworkGoal; label: string }[] = [
  { value: 'correlation', label: 'Correlation' },
  { value: 'turnover', label: 'Turnover' },
  { value: 'drawdown', label: 'Drawdown' },
];

/** What picks a variant: its code, and its settings when it changes them. */
function variantKey(variant: DecorrelateVariant, base?: SimSettings | null) {
  const settings = Object.entries(variant.settings ?? base ?? {}).sort(([a], [b]) => a.localeCompare(b));
  return JSON.stringify([variant.expression.trim(), settings]);
}
const ddOk = (returns?: number | null, drawdown?: number | null) => (returns == null || drawdown == null ? null : Math.abs(drawdown) < returns);
const num = (v: number | null | undefined, d = 2) => (v == null || !Number.isFinite(v) ? '—' : v.toFixed(d));
const pct = (v: number | null | undefined) => (v == null ? '—' : `${(v * 100).toFixed(0)}%`);
const labelFor = (id: string, goal: ReworkGoal) => (goal === 'correlation' ? `decorrelate · ${id}` : `${goal} · ${id}`);

/** A small segmented control. */
function Segmented<T extends string>({ value, options, onChange, label }: { value: T; options: { value: T; label: string; title?: string; count?: number }[]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="inline-flex border border-border" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          title={o.title}
          onClick={() => onChange(o.value)}
          className={cn('ah-focus-ring h-7 px-2.5 text-[11px] font-semibold uppercase tracking-wider', value === o.value ? 'bg-accent-solid text-inv' : 'text-md hover:bg-s2')}
        >
          {o.label}
          {o.count != null ? <span className={cn('ml-1 font-data', value === o.value ? 'opacity-80' : 'text-lo')}>{o.count}</span> : null}
        </button>
      ))}
    </div>
  );
}

/**
 * Generate expression and settings variants, simulate the ones you select, then compare their
 * correlation, turnover, drawdown and BRAIN checks with the original alpha.
 */
export function DecorrelateBench({ onOpenQueue }: { onOpenQueue?: () => void }) {
  const [evidence, setEvidence] = useState<{ original: string; candidate: string } | null>(null);
  const [showIncomplete, setShowIncomplete] = useState(false);
  const [alphaId, setAlphaId] = useRemembered('workbench.decorrelate.alpha', '');
  const [goal, setGoal] = useRemembered<ReworkGoal>('workbench.decorrelate.goal', 'correlation');
  const [method, setMethod] = useRemembered<Method>('workbench.decorrelate.method', 'rewrite');
  const [tab, setTab] = useRemembered<'variants' | 'compare'>('workbench.decorrelate.tab', 'variants');
  const [typed, setTyped] = useState(alphaId);
  useEffect(() => setTyped(alphaId), [alphaId]);
  const [candidates, setCandidates] = useState<DecorrelateOriginal[]>([]);
  const [field, setField] = useState<string | null>(null);
  const [plan, setPlan] = useState<DecorrelatePlan | null>(null);
  const [generated, setGenerated] = useState<DecorrelateVariant[]>([]);
  const generation = useRef(0);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [cmp, setCmp] = useState<DecorrelateComparison | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Genetic engineering: which operators, replaced by what, how.
  const [spec, setSpec] = useRemembered<GeneticSpec>('workbench.decorrelate.genetic', { sites: [], choices: [], mode: 'one', sameFamily: false, moreInputs: false, count: 30, seed: 1 });
  const [swapFields, setSwapFields] = useRemembered<string[]>('workbench.decorrelate.swapFields', spec.swapFields ?? []);
  const [browse, setBrowse] = useState(false);

  useEffect(() => {
    api.decorrelateCandidates(40).then(setCandidates).catch(() => setCandidates([]));
  }, []);

  // Any alpha id: one not stored here is fetched from BRAIN first; `refresh` fetches it again.
  const load = useCallback(
    (refresh: boolean, withField: string | null) => {
      if (!alphaId) return;
      setError(null);
      setBusy(refresh ? 'refresh' : 'open');
      api
        .decorrelatePlan(alphaId, refresh, goal, withField)
        .then((p) => {
          setPlan(p);
          setField(p.field);
          const first = p.variants.filter((v) => v.method === (goal === 'correlation' ? 'rewrite' : 'wrap')).filter((v) => goal !== 'correlation' || ['history', 'smooth', 'group', 'factor'].includes(v.kind));
          setPicked(new Set(first.slice(0, goal === 'correlation' ? 6 : 8).map((variant) => variantKey(variant, p.original.settings))));
          if (refresh) toast.success(`${alphaId}: its latest code, settings and status from BRAIN`);
        })
        .catch((e) => setError(errorMessage(e)))
        .finally(() => setBusy(null));
      api.decorrelateCompare(alphaId, false, goal).then(setCmp).catch(() => undefined);
    },
    [alphaId, goal],
  );
  useEffect(() => {
    generation.current += 1;
    setPlan(null);
    setGenerated([]);
    setCmp(null);
    setBrowse(false);
    if (alphaId) load(false, null);
    else setBusy(null);
  }, [alphaId, load]);

  const keyOf = useCallback((variant: DecorrelateVariant) => variantKey(variant, plan?.original.settings), [plan?.original.settings]);
  const all = useMemo(() => {
    const seen = new Set<string>();
    return [...(plan?.variants ?? []), ...generated].filter((variant) => {
      const key = keyOf(variant);
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
  }, [plan, generated, keyOf]);
  const selectedVariants = all.filter((variant) => picked.has(keyOf(variant)));
  const counts = useMemo(() => {
    const c: Record<Method, number> = { rewrite: 0, wrap: 0, settings: 0, genetic: 0, field: 0, ratios: 0, exposures: 0, timing: 0 };
    for (const v of all) c[methodFor(v)] += 1;
    return c;
  }, [all]);
  const groups = useMemo(() => {
    const m = new Map<string, DecorrelateVariant[]>();
    for (const v of all.filter((x) => methodFor(x) === method)) m.set(v.kind, [...(m.get(v.kind) ?? []), v]);
    return [...m.entries()];
  }, [all, method]);
  const anatomy = plan?.anatomy ?? null;
  // The alpha's own scope, so the field picker lists data from the same region and delay.
  const s = plan?.original.settings;
  const scope: CatalogScope | null = s ? { instrumentType: s.instrumentType, region: s.region, delay: s.delay, universe: s.universe } : null;
  const ownFields = anatomy?.fields ?? [];
  const replacementKinds = plan?.replacementKinds?.length ? plan.replacementKinds : ['MATRIX', 'VECTOR'];

  async function generate(kind: 'field' | 'genetic') {
    if (!alphaId || busy || (kind === 'field' && !swapFields.length)) return;
    const request = ++generation.current;
    setBusy(kind);
    setError(null);
    try {
      const variants = kind === 'field'
        ? await api.decorrelateFieldSwaps(alphaId, swapFields)
        : await api.decorrelateGenetic(alphaId, goal, { ...spec, swapFields: [] });
      if (request !== generation.current) return;
      const replaced = new Set(generated.filter((v) => v.method === kind).map(keyOf));
      setGenerated((current) => [...current.filter((v) => v.method !== kind), ...variants]);
      setPicked((current) => new Set([...Array.from(current).filter((key) => !replaced.has(key)), ...variants.slice(0, 8).map(keyOf)]));
      if (!variants.length) setError(kind === 'field'
        ? 'No compatible field swaps compiled. Choose matrix replacements for matrix inputs and vector replacements for vector inputs in the alpha’s scope.'
        : 'No operator replacements compiled. Try allowing other families, pairs, or operators.');
    } catch (e) {
      if (request === generation.current) setError(errorMessage(e));
    } finally {
      if (request === generation.current) setBusy(null);
    }
  }

  async function simulate() {
    if (!plan?.original.settings || !selectedVariants.length || busy) return;
    setBusy('simulate');
    try {
      const reqs: ManualRequest[] = selectedVariants.map((variant) => ({
        expression: variant.expression,
        settings: variant.settings ?? plan.original.settings!,
        label: labelFor(plan.original.alphaId, goal),
      }));
      const out = await api.simQueue(reqs, false);
      const queued = out.filter((q) => q.trialId).length;
      const reused = out.filter((q) => q.reused).length;
      const failed = out.filter((q) => q.error);
      toast.success(`${queued} queued${reused ? `, ${reused} simulated before` : ''}${failed.length ? `, ${failed.length} not sent` : ''}`);
      if (failed.length) setError(failed.map((f) => f.error).join('; '));
      setCmp(await api.decorrelateCompare(plan.original.alphaId, false, goal));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function compare(fetch: boolean) {
    if (!alphaId) return;
    setBusy(fetch ? 'fetch' : 'compare');
    try {
      const c = await api.decorrelateCompare(alphaId, fetch, goal);
      setCmp(c);
      if (fetch && c.job) toast.success('Daily PnL is being fetched (Data → Sync jobs); press Refresh when it is done');
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  // BRAIN's own checks on every variant that passes the other bars, to see what it fails.
  async function runChecks() {
    if (!alphaId) return;
    setBusy('checks');
    try {
      const c = await api.decorrelateChecks(alphaId, goal);
      setCmp(c);
      toast.success(c.checked ? `BRAIN checked ${c.checked} variant${c.checked === 1 ? '' : 's'}` : 'Nothing new to check: every variant that passes is checked already');
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  const o = plan?.original ?? cmp?.original ?? null;
  const kept = (r: DecorrelateComparison['rows'][number]) => Math.abs(r.sharpe ?? 0) >= 0.8 * Math.abs(o?.sharpe ?? 0);
  const better = (r: DecorrelateComparison['rows'][number]) =>
    goal === 'turnover'
      ? r.turnover != null && o?.turnover != null && r.turnover < o.turnover && kept(r) && ddOk(r.returns, r.drawdown) !== false
      : goal === 'drawdown'
        ? ddOk(r.returns, r.drawdown) === true && kept(r)
        : r.maxLiveRho != null && o?.maxLiveRho != null && Math.abs(r.maxLiveRho) < Math.abs(o.maxLiveRho) && kept(r);
  const uncheckedPassing = cmp?.rows.filter((r) => r.passesBars && !r.checked && r.alphaId).length ?? 0;
  const toggle = (k: string) =>
    setPicked((p) => {
      const n = new Set(p);
      if (n.has(k)) n.delete(k);
      else n.add(k);
      return n;
    });
  const replaceable = anatomy?.sites.filter((s) => s.replacements.length) ?? [];
  const siteOn = (i: number) => !spec.sites.length || spec.sites.includes(i);
  const choiceOf = (i: number) => spec.choices.find((c) => c.site === i)?.operator ?? '';

  return (
    <div className="grid h-full min-h-0 grid-rows-[auto_minmax(0,1fr)] gap-3">
      {/* The alpha: id, promising ones, its figures, its code and the data it reads. */}
      <Card className="grid min-w-0 gap-2 p-3">
        <div className="flex flex-wrap items-center gap-2">
          <form
            className="flex gap-1.5"
            onSubmit={(e) => {
              e.preventDefault();
              if (typed.trim()) setAlphaId(typed.trim());
            }}
          >
            <Input className="h-8 w-40 font-data text-xs" placeholder="Any alpha id" value={typed} onChange={(e) => setTyped(e.target.value)} aria-label="Alpha id" title="An alpha stored here, or any alpha id on BRAIN: it is fetched with its code and settings" />
            <Button size="sm" variant="outline" type="submit" disabled={!typed.trim()} loading={busy === 'open'}>
              <Search className="h-3.5 w-3.5" aria-hidden="true" /> Open
            </Button>
          </form>
          <NativeSelect className="h-8 w-56 py-0 text-xs" value="" onChange={(e) => e.target.value && setAlphaId(e.target.value)} aria-label="Promising alphas" title="Your unsubmitted alphas, best Sharpe first">
            <option value="">{candidates.length ? `Promising (${candidates.length})` : 'No promising alphas yet'}</option>
            {candidates.map((c) => (
              <option key={c.alphaId} value={c.alphaId}>
                {c.alphaId} · S {num(c.sharpe)} · F {num(c.fitness)}
              </option>
            ))}
          </NativeSelect>
          {alphaId ? (
            <Button size="sm" variant="ghost" className="h-8 px-2" loading={busy === 'refresh'} disabled={!!busy} onClick={() => load(true, field)} title="Fetch this alpha again from BRAIN: its latest code, settings and status" aria-label="Refresh from BRAIN">
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          ) : null}
          {o ? (
            <span className="ml-auto flex flex-wrap items-center gap-1.5">
              <Badge variant="neutral">S {num(o.sharpe)}</Badge>
              <Badge variant="neutral">F {num(o.fitness)}</Badge>
              <Badge variant={o.turnover != null && o.turnover > 0.3 ? 'gold' : 'neutral'}>TO {pct(o.turnover)}</Badge>
              {o.returns != null && o.drawdown != null ? <Badge variant={ddOk(o.returns, o.drawdown) ? 'neutral' : 'danger'} title="Returns, and the drawdown that must stay below them">R {pct(o.returns)} · DD {pct(Math.abs(o.drawdown))}</Badge> : null}
              <Badge variant={o.maxLiveRho != null && Math.abs(o.maxLiveRho) > 0.7 ? 'danger' : 'neutral'} title={o.maxLiveWith ? `Strongest correlation with a live alpha: ${o.maxLiveWith}` : 'Needs its daily PnL'}>corr live {o.maxLiveRho != null ? num(o.maxLiveRho) : '?'}</Badge>
            </span>
          ) : null}
        </div>
        {o?.expression ? (
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <code className="min-w-0 flex-1 truncate font-data text-[11px] text-hi" title={o.expression}>{o.expression}</code>
            {anatomy?.fields.length ? (
              <span className="flex shrink-0 items-center gap-1 text-[11px] text-lo" title="The original alpha's fields. Rewrites that need a partner use the field chosen here.">
                Reads
                {anatomy.fields.map((f) => (
                  <button
                    key={f}
                    type="button"
                    disabled={!!busy}
                    onClick={() => f !== field && load(false, f)}
                    aria-pressed={f === field}
                    className={cn('ah-focus-ring border px-1.5 font-data text-[10px]', f === field ? 'border-accent text-accent-ink' : 'border-border text-mid hover:border-accent')}
                  >
                    {f}
                  </button>
                ))}
              </span>
            ) : null}
          </div>
        ) : null}
        {alphaId ? (
          <div className="flex flex-wrap items-center gap-2 border-t border-border pt-2">
            <Segmented<Method> label="Method" value={method} onChange={(next) => { setMethod(next); setTab('variants'); }} options={METHODS.map((m) => ({ ...m, count: counts[m.value] || undefined }))} />
            <span className="ml-2 text-[10px] font-semibold uppercase tracking-widest text-lo">Lower its</span>
            <NativeSelect className="h-7 w-32 py-0 text-xs" value={goal} onChange={(e) => setGoal(e.target.value as ReworkGoal)} aria-label="Lower its">
              {GOALS.map((g) => <option key={g.value} value={g.value}>{g.label}</option>)}
            </NativeSelect>
            <span className="ml-auto">
              <Segmented<'variants' | 'compare'> label="View" value={tab} onChange={setTab} options={[{ value: 'variants', label: 'Variants', count: all.length || undefined }, { value: 'compare', label: 'Compare', count: cmp?.rows.length || undefined }]} />
            </span>
          </div>
        ) : null}
        {error ? <Callout tone="danger" className="p-2 text-xs">{error}</Callout> : null}
      </Card>

      <Card className="flex min-h-0 min-w-0 flex-col p-0">
        {!alphaId ? (
          <div className="grid h-full place-items-center p-6 text-center text-sm text-lo">Open an alpha by its ID or pick one above to write variants.</div>
        ) : tab === 'variants' ? (
          <>
            {method === 'field' && plan ? (
              <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border px-3 py-2">
                <Button size="sm" variant="outline" disabled={!scope || !!busy} onClick={() => setBrowse(true)} title={scope ? undefined : 'Refresh the alpha from BRAIN to load its scope'}>
                  <Search className="h-3.5 w-3.5" aria-hidden="true" /> Browse fields
                </Button>
                <span className="min-w-0 flex-1 truncate font-data text-[11px] text-mid" title={swapFields.length < 3 ? swapFields.join(', ') : undefined}>
                  {swapFields.length ? `${swapFields.length} replacement field(s) chosen` : 'Choose replacement fields'}
                </span>
                <Button size="sm" variant="accent" loading={busy === 'field'} disabled={!swapFields.length || !scope || !!busy} onClick={() => void generate('field')}>
                  Generate swaps
                </Button>
              </div>
            ) : null}
            {method === 'genetic' && anatomy ? (
              <div className="grid shrink-0 gap-2 border-b border-border px-3 py-2">
                <div className="flex flex-wrap items-center gap-1.5" aria-label="Operators in this alpha">
                  <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Replace</span>
                  {anatomy.sites.length ? null : <span className="text-[11px] text-lo">No operator to replace.</span>}
                  {anatomy.sites.map((s) => (
                    <span key={s.index} className={cn('inline-flex items-center gap-1 border px-1.5 py-0.5', siteOn(s.index) && s.replacements.length ? 'border-accent/60 bg-accent/5' : 'border-border opacity-70')} title={`${s.text}\n${s.shape}${s.replacements.length ? '' : '\nNothing in the account fits its shape'}`}>
                      <input
                        type="checkbox"
                        aria-label={`Replace ${s.operator} at call ${s.index + 1}`}
                        disabled={!s.replacements.length}
                        checked={siteOn(s.index) && s.replacements.length > 0}
                        onChange={() =>
                          setSpec((x) => {
                            const on = replaceable.filter((t) => !x.sites.length || x.sites.includes(t.index)).map((t) => t.index);
                            const next = on.includes(s.index) ? on.filter((i) => i !== s.index) : [...on, s.index];
                            return { ...x, sites: next.length === replaceable.length ? [] : next.length ? next : [s.index] };
                          })
                        }
                      />
                      <span className="font-data text-[11px] text-hi">{s.operator}{anatomy.sites.some((site) => site.index !== s.index && site.operator === s.operator) ? ` #${s.index + 1}` : ""}</span>
                      <select
                        aria-label={`Replacement for ${s.operator}`}
                        className="ah-focus-ring h-6 max-w-[9rem] border border-border bg-s1 px-1 text-[10px] text-hi"
                        value={choiceOf(s.index)}
                        disabled={!s.replacements.length}
                        onChange={(e) => setSpec((x) => ({ ...x, choices: [...x.choices.filter((c) => c.site !== s.index), ...(e.target.value ? [{ site: s.index, operator: e.target.value }] : [])] }))}
                      >
                        <option value="">any that fits</option>
                        {s.replacements.filter((r) => !r.moreInputs || spec.moreInputs).map((r) => (
                          <option key={r.operator} value={r.operator}>{r.sameFamily ? '' : '· '}{r.operator}</option>
                        ))}
                      </select>
                    </span>
                  ))}
                </div>
                <div className="flex flex-wrap items-center gap-3 text-[11px]">
                  <Segmented<'one' | 'all'> label="How" value={spec.mode} onChange={(m) => setSpec((x) => ({ ...x, mode: m }))} options={[{ value: 'one', label: 'One at a time', title: 'Each chosen operator replaced on its own' }, { value: 'all', label: 'All at once', title: 'Every chosen operator replaced in each offspring' }]} />
                  <Checkbox checked={spec.sameFamily} onChange={(e) => setSpec((x) => ({ ...x, sameFamily: e.target.checked }))} label="Same family only" title="Time series for time series, group for group…" />
                  <Checkbox checked={spec.moreInputs} onChange={(e) => setSpec((x) => ({ ...x, moreInputs: e.target.checked }))} label="Pairs too" title="Operators of two inputs, paired with a transformation of the same input (never another field)" />
                  <label className="flex items-center gap-1 text-lo">
                    up to <Input className="h-7 w-14 px-1 text-[11px]" type="number" min={1} max={200} value={spec.count} onChange={(e) => setSpec((x) => ({ ...x, count: Math.min(200, Math.max(1, Math.round(Number(e.target.value) || 1))) }))} aria-label="Most offspring" />
                  </label>
                  <Button size="sm" variant="ghost" className="h-7 px-2" onClick={() => setSpec((x) => ({ ...x, seed: x.seed + 1 }))} title="Another draw of replacements">
                    <Shuffle className="h-3.5 w-3.5" aria-hidden="true" /> New draw
                  </Button>
                  <Button size="sm" variant="accent" className="ml-auto h-7" loading={busy === 'genetic'} onClick={() => void generate('genetic')} disabled={!replaceable.length || !!busy} title="Write variants with operator replacements checked in the alpha’s scope">
                    <Dna className="h-3.5 w-3.5" aria-hidden="true" /> Breed
                  </Button>
                </div>
              </div>
            ) : null}
            <div className="min-h-0 flex-1 overflow-y-auto">
              {!plan && busy ? <p className="p-3 text-xs text-lo">{busy === 'open' ? 'Fetching the alpha if needed, then writing variants…' : 'Fetching it again from BRAIN…'}</p> : null}
              {plan && !groups.length ? (
                <p className="p-3 text-xs text-md">
                  {method === 'field' ? 'Choose fields, then generate swaps.' : method === 'genetic' ? 'Choose operators to replace, then select Breed.' : method === 'settings' ? 'No other settings serve this goal here.' : 'No variant compiles in this alpha’s scope with its own data: its expression could not be read, or the account lacks the operators.'}
                </p>
              ) : null}
              {groups.map(([kind, vs]) => {
                const allOn = vs.every((v) => picked.has(keyOf(v)));
                return (
                  <section key={kind}>
                    <div className="sticky top-0 z-[1] flex items-center gap-2 border-b border-border bg-s1 px-3 py-1">
                      <h4 className="text-[10px] font-semibold uppercase tracking-widest text-lo">
                        {KIND_TITLE[kind] ?? kind} <span className="font-data normal-case tracking-normal">{vs.length}</span>
                      </h4>
                      <button
                        type="button"
                        className="ah-focus-ring ml-auto text-[10px] font-semibold uppercase tracking-widest text-accent-ink hover:underline"
                        onClick={() =>
                          setPicked((p) => {
                            const next = new Set(p);
                            for (const v of vs) {
                              if (allOn) next.delete(keyOf(v));
                              else next.add(keyOf(v));
                            }
                            return next;
                          })
                        }
                      >
                        {allOn ? 'None' : 'All'}
                      </button>
                    </div>
                    <ul>
                      {vs.map((v) => (
                        <li key={keyOf(v)} className={cn('flex items-center gap-2 border-b border-border/60 px-3 py-1.5', picked.has(keyOf(v)) && 'bg-accent/5')}>
                          <input type="checkbox" aria-label={`Simulate: ${v.change}`} checked={picked.has(keyOf(v))} onChange={() => toggle(keyOf(v))} />
                          <span className="w-56 shrink-0 truncate text-[11px] text-hi" title={`${v.change}\n${v.why}`}>{v.change}</span>
                          <code className="min-w-0 flex-1 truncate font-data text-[11px] text-md" title={v.expression}>{v.expression}</code>
                          <button type="button" className="ah-focus-ring shrink-0 p-0.5 text-lo hover:text-hi" title="Open it in the Regular alpha bench" aria-label="Open it in the Regular alpha bench" onClick={() => sendToWorkbench({ expression: v.expression, settings: v.settings })}>
                            <PencilLine className="h-3.5 w-3.5" aria-hidden="true" />
                          </button>
                        </li>
                      ))}
                    </ul>
                  </section>
                );
              })}
            </div>

          </>
        ) : (
          <>
            <div className="min-h-0 flex-1 overflow-auto">
              <table className="w-full table-fixed text-left text-xs">
                <thead className="sticky top-0 z-[1] bg-s1 text-[10px] uppercase tracking-widest text-lo">
                  <tr>
                    <th className="px-3 py-1.5 font-semibold">Variant</th>
                    <th className="w-16 px-2 py-1.5 font-semibold">State</th>
                    <th className="w-14 px-2 py-1.5 font-semibold">Sharpe</th>
                    <th className="w-14 px-2 py-1.5 font-semibold">Fitness</th>
                    <th className="w-14 px-2 py-1.5 font-semibold" title="Turnover">Turn.</th>
                    <th className="w-24 px-2 py-1.5 font-semibold" title="Returns, and the drawdown that must stay below them">Ret · DD</th>
                    {goal === 'correlation' ? (
                      <>
                        <th className="w-16 px-2 py-1.5 font-semibold" title="Correlation of daily PnL with the original">Corr orig</th>
                        <th className="w-16 px-2 py-1.5 font-semibold" title="Strongest correlation with a live alpha">Corr live</th>
                      </>
                    ) : null}
                    <th className="w-36 px-2 py-1.5 font-semibold" title="BRAIN's own checks, run on the variants that pass the other bars">BRAIN checks</th>
                  </tr>
                </thead>
                <tbody>
                  {!cmp?.rows.some((row) => showIncomplete || row.alphaId) ? (
                    <tr><td colSpan={goal === 'correlation' ? 9 : 7} className="px-3 py-4 text-lo">No completed results. Include pending and failed runs to see the full history.</td></tr>
                  ) : null}
                  {cmp?.rows.filter((r) => showIncomplete || r.alphaId).map((r) => (
                    <tr key={r.trialId} className={cn('border-t border-border', better(r) && 'bg-success/10')}>
                      <td className="px-3 py-1.5">
                        <span className="grid min-w-0 gap-0.5">
                          <span className="block min-w-0 truncate font-data text-[11px] text-hi" title={r.expression}>{r.expression}</span>
                          <div className="flex min-w-0 flex-wrap items-center gap-x-2">
                            <AlphaActions alphaId={r.alphaId} expression={r.expression} passes={better(r) && !!r.passesBars && r.checked === true && !r.failedChecks?.length} submit={r.state === 'done'} turnover={r.turnover} returns={r.returns} drawdown={r.drawdown} />
                            {r.alphaId && o?.alphaId ? <Button className="shrink-0" size="sm" variant="outline" onClick={() => setEvidence({ original: o.alphaId, candidate: r.alphaId! })}>Compare P&L</Button> : null}
                          </div>
                        </span>
                      </td>
                      <td className="px-2 py-1.5 text-md">{r.state}</td>
                      <td className="px-2 py-1.5 font-data">{num(r.sharpe)}</td>
                      <td className="px-2 py-1.5 font-data">{num(r.fitness)}</td>
                      <td className="px-2 py-1.5 font-data">{pct(r.turnover)}</td>
                      <td className={cn('px-2 py-1.5 font-data', ddOk(r.returns, r.drawdown) === false && 'text-danger-ink')} title={ddOk(r.returns, r.drawdown) === false ? 'The drawdown is not below the returns' : undefined}>{r.returns == null ? '—' : `${pct(r.returns)} · ${pct(r.drawdown == null ? null : Math.abs(r.drawdown))}`}</td>
                      {goal === 'correlation' ? (
                        <>
                          <td className="px-2 py-1.5 font-data">
                            {r.needsPnl ? <span className="text-gold-ink" title="Its daily PnL is not stored yet">PnL?</span> : num(r.rhoOriginal)}
                            {r.pnlDependence ? <details className="mt-0.5 min-w-max text-[10px] text-lo">
                              <summary className="cursor-pointer">PnL detail</summary>
                              <span className="block">Rank {num(r.pnlDependence.spearman)}</span>
                              <span className="block">63d {num(r.pnlDependence.recentPearson)}</span>
                              <span className="block">Joint losses {pct(r.pnlDependence.jointLossRate)}</span>
                              <span className="block">{r.pnlDependence.observations} shared days</span>
                            </details> : null}
                          </td>
                          <td className="px-2 py-1.5 font-data" title={r.maxLiveWith ?? undefined}>
                            {r.needsPnl ? '—' : num(r.maxLiveRho)}
                            {r.overlap ? <details className="mt-0.5 min-w-32 max-w-72 whitespace-normal font-sans text-[11px] text-lo">
                              <summary className="cursor-pointer text-accent-ink">Explain overlap</summary>
                              <div className="grid gap-1 py-1">
                                <p>Reference {r.overlap.reference}</p>
                                <p className="break-words">Shared fields {r.overlap.sharedFields.join(', ') || 'none found in the catalog'}</p>
                                <p className="break-words">Shared datasets {r.overlap.sharedDatasets.join(', ') || 'none found in the catalog'}</p>
                                {r.overlap.pnl ? <p>{r.overlap.pnl.observations} shared days · joint losses {pct(r.overlap.pnl.jointLossRate)} · independence baseline {pct(r.overlap.pnl.expectedJointLossRate)} · 63d Pearson {num(r.overlap.pnl.recentPearson)}</p> : <p>Paired PnL evidence unavailable.</p>}
                                <ul className="list-disc pl-4">{r.overlap.directions.map((line) => <li key={line}>{line}</li>)}</ul>
                                <div className="flex flex-wrap gap-1">
                                  {r.overlap.sharedDatasets.length || r.overlap.sharedFields.length ? <Button size="sm" variant="outline" onClick={() => { setMethod('field'); setTab('variants'); }}>Field swaps</Button> : null}
                                  <Button size="sm" variant="outline" onClick={() => { setMethod('exposures'); setTab('variants'); }}>Exposure variants</Button>
                                </div>
                              </div>
                            </details> : null}
                          </td>
                        </>
                      ) : null}
                      <td className="px-2 py-1.5 text-[11px]">
                        {r.state !== 'done' ? (
                          <span className="text-lo">—</span>
                        ) : !r.passesBars ? (
                          <span className="text-lo" title="Checked once it passes Sharpe 1.25, fitness 1, turnover 1–70% and a drawdown below its returns">fails the bars</span>
                        ) : !r.checked ? (
                          <span className="text-gold-ink">not run yet</span>
                        ) : r.failedChecks?.length ? (
                          <span className="text-danger-ink" title={[...(r.failedChecks ?? []), ...(r.openChecks ?? []).map((c) => `${c} (open)`)].join('\n')}>fails {r.failedChecks.join(', ')}</span>
                        ) : (
                          <span className="text-success-ink" title={(r.openChecks ?? []).length ? `Open: ${(r.openChecks ?? []).join(', ')}` : undefined}>passes{(r.openChecks ?? []).length ? ` · ${(r.openChecks ?? []).length} open` : ''}</span>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            <div className="flex shrink-0 flex-wrap items-center gap-2 border-t border-border px-3 py-2">
              <Checkbox label="Include pending and failed" checked={showIncomplete} onChange={(e) => setShowIncomplete(e.target.checked)} />
              <span className="min-w-0 flex-1 truncate text-[11px] text-lo" title="Green rows beat the original at 80% of its Sharpe or more">{goal === 'turnover' ? 'Green: trades less, drawdown below returns.' : goal === 'drawdown' ? 'Green: drawdown below returns.' : 'Green: less correlated with your live alphas.'}</span>
              <Button size="sm" variant={uncheckedPassing ? 'accent' : 'ghost'} loading={busy === 'checks'} disabled={!uncheckedPassing} onClick={runChecks} title="Run BRAIN's own checks on every variant that passes the other bars, to see which checks each fails">
                <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" /> BRAIN checks ({uncheckedPassing})
              </Button>
              <Button size="sm" variant="ghost" loading={busy === 'compare'} onClick={() => compare(false)}>
                <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> Refresh
              </Button>
              {goal === 'correlation' ? (
                <Button size="sm" variant="outline" loading={busy === 'fetch'} disabled={!cmp?.missingPnl.length} onClick={() => compare(true)}>
                  <GitCompareArrows className="h-3.5 w-3.5" aria-hidden="true" /> Daily PnL ({cmp?.missingPnl.length ?? 0})
                </Button>
              ) : null}
            </div>
          </>
        )}
        {plan ? (
            <div className="flex shrink-0 flex-wrap items-center gap-2 border-t border-border px-3 py-2">
              <span className="min-w-0 flex-1 truncate text-[11px] text-lo" title="Each with the original’s settings (or its own), labelled for the comparison; repeats are not sent again">{o?.settings ? `${picked.size} picked across methods · the original’s settings unless a variant has its own` : 'The original’s settings are not stored: refresh it from BRAIN.'}</span>
              <Button size="sm" variant="outline" onClick={() => setPicked(new Set(all.map(keyOf)))} disabled={!all.length || selectedVariants.length === all.length || !!busy}>Select all methods</Button>
              <Button size="sm" variant="ghost" onClick={() => setPicked(new Set())} disabled={!picked.size}>Clear</Button>
              {onOpenQueue ? <Button size="sm" variant="ghost" onClick={onOpenQueue}>Queue</Button> : null}
              <Button size="sm" variant="fire" loading={busy === 'simulate'} disabled={!selectedVariants.length || !o?.settings || !!busy} onClick={simulate}>
                <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate {selectedVariants.length}
              </Button>
            </div>
        ) : null}
      </Card>

      {evidence ? <Drawer open title="Compare alpha performance" onClose={() => setEvidence(null)}>
        <ExperimentEvidence compact original={evidence.original} candidate={evidence.candidate} />
      </Drawer> : null}
      <Drawer
        open={browse && method === 'field' && tab === 'variants' && !!scope}
        title="Replacement fields"
        subtitle="Pick fields from the original alpha’s scope or enter their IDs."
        onClose={() => setBrowse(false)}
        footer={<Button size="sm" onClick={() => setBrowse(false)}>Done</Button>}
      >
        {scope ? (
          <div className="grid gap-3">
          <FieldSetPicker scope={scope} key={`${scope.region}|${scope.delay}|${scope.universe}`}
            eligible={(field) => replacementKinds.includes(field.kind.toUpperCase()) && !ownFields.includes(field.id)}
            onLoad={(fields) => setSwapFields((current) => [...new Set([...current, ...fields])])} />
          <MatrixFieldPicker
            scope={scope}
            value={swapFields}
            onChange={setSwapFields}
            kinds={replacementKinds}
            remember="workbench.decorrelate.carry"
            max={Infinity}
            note="The alpha's structure is carried onto a field of the same kind it reads (matrix for matrix, vector for vector)."
            only={{ test: (f) => !ownFields.includes(f.id), hidden: 'already read by this alpha' }}
            allowSample
          />
          </div>
        ) : null}
      </Drawer>
    </div>
  );
}
