import { useEffect, useMemo, useRef, useState } from 'react';
import toast from '../../lib/toast';
import { Badge, Button, Callout, Card, Checkbox, Field, Input, StepNav, Stepper, Textarea, cn, useStep, type Step } from '@pitwall/ui';
import { Copy, FlaskConical, Layers, Maximize2, Minimize2, PencilLine, Play, RefreshCw, Repeat, Sparkles, X } from 'lucide-react';
import { api, errorMessage, type CatalogScope, type HarnessReport, type KindCorrection, type ManualRequest, type PyBatch, type PyBenchDraft, type PyGeneration, type PyKit, type PyReport, type ScopeDataset, type ScopeField, type SimSettings } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { recall, remember, runJob, useJob, useLanded } from '../../lib/kept';
import { useSimContext } from '../../lib/simContext';
import { useCrew } from '../../components/AiNotice';
import { Drawer } from '../../components/Drawer';
import { SettingsPanel, settingsSummary } from '../race/SettingsPanel';
import { TranslatePanel } from '../../components/TranslatePanel';

/**
 * A kit operator's usage (`rank(x)`, `ts_rank(x, d)`) turned into a one-input compose pattern
 * (`rank(_)`, `ts_rank(_, 20)`), where `_` is the field it wraps. Operators that take a second
 * data input, or that cannot be written this way, return null and are not offered as a one-click
 * wrapper.
 */
export function wrapperPattern(usage: string): string | null {
  const m = usage.trim().match(/^([a-z_][a-z0-9_]*)\((.*)\)$/i);
  if (!m) return null;
  const [, name, argstr] = m;
  const args = argstr.split(',').map((a) => a.trim()).filter(Boolean);
  if (!args.length) return null;
  const rest: (string | null)[] = args.slice(1).map((a) => {
    if (/^(d|days?|period|window|n|lookback)$/i.test(a)) return '20';
    if (a.includes('=')) return a; // a keyword argument with its own default
    return null; // a second data input, or something we cannot fill
  });
  if (rest.some((r) => r === null)) return null;
  return `${name}(${['_', ...rest].join(', ')})`;
}

export const PY_SAMPLE = `from brain.alphas import alpha
import numpy as np
import numpy.typing as npt


def cross_sectional_rank(values: npt.NDArray[np.float32]) -> npt.NDArray[np.float32]:
    """Today's rank across instruments, from 0 to 1; NaN stays NaN."""
    ranked = np.full_like(values, np.nan, dtype=np.float32)
    valid = ~np.isnan(values)
    count = int(np.sum(valid))
    if count > 1:
        order = np.argsort(values[valid])
        ranks = np.empty(count, dtype=np.float32)
        ranks[order] = np.arange(count, dtype=np.float32) / np.float32(count - 1.0)
        ranked[valid] = ranks
    return ranked.astype(np.float32)


@alpha(data=["close"], store=[])
def short_term_reversal(data, store) -> npt.NDArray[np.float32]:
    # Five-day reversal: sell what rose, buy what fell.
    if data.close.shape[0] < 6:
        return np.full(data.close.shape[1], np.nan, dtype=np.float32)
    move = data.close[-1] / data.close[-6] - 1
    alpha_values = cross_sectional_rank(-move.astype(np.float32))
    alpha_values[~data.universe[-1].astype(bool)] = np.nan
    return alpha_values.astype(np.float32)
`;

/** Settings a Python alpha is checked in: PYTHON, NaN handling on, units left to the code. */
export function pythonSettings(s: SimSettings | null, lookback: number): SimSettings | null {
  if (!s) return null;
  return { ...s, language: 'PYTHON', nanHandling: s.nanHandling === 'OFF' ? 'ON' : s.nanHandling, unitHandling: s.unitHandling === 'VERIFY' ? '' : s.unitHandling, lookback };
}

const MAX_FIELDS = 12;
const MAX_DRAFTS = 12;

/** Code shown whole: every line, never wrapped, scrolling sideways for long ones. */
function CodeView({ code, className }: { code: string; className?: string }) {
  const lines = code.replace(/\n$/, '').split('\n');
  const width = String(lines.length).length;
  return (
    <pre className={cn('min-h-0 overflow-auto whitespace-pre bg-s2 py-2 font-data text-[11.5px] leading-5 text-hi', className)} tabIndex={0} aria-label="Python code">
      {lines.map((l, i) => (
        <div key={i} className="flex">
          <span className="sticky left-0 shrink-0 select-none bg-s2 pl-2 pr-3 text-right text-lo" style={{ width: `${width + 2.5}ch` }}>
            {i + 1}
          </span>
          <span className="pr-4">{l || ' '}</span>
        </div>
      ))}
    </pre>
  );
}

function copy(code: string) {
  navigator.clipboard
    ?.writeText(code)
    .then(() => toast.success("Copied: paste it into BRAIN's Python editor"))
    .catch(() => toast.error('Copying was blocked; select the code and copy it by hand'));
}

/**
 * Fields of the scope's datasets (of the given kinds), ticked one by one; any field name can be
 * typed too. Python alphas read matrix and group fields; the Operator Ladder takes matrix and vector
 * fields.
 */
/**
 * The fields of a dataset that suit a ladder best: data rather than bookkeeping (ids, timestamps,
 * flags, group labels), no one using it by either count before only one count, then the best
 * covered, then a level or amount before a score or a date.
 */
export function suggestFields(fields: ScopeField[]): ScopeField[] {
  const usable = fields.filter((f) => !f.notSignal && f.meaning !== 'group' && f.meaning !== 'date or time' && f.meaning !== 'yes/no flag');
  const untouched = (f: ScopeField) => (f.userCount === 0 ? 1 : 0) + (f.alphaCount === 0 ? 1 : 0);
  return [...usable].sort((a, b) => untouched(b) - untouched(a) || (b.valueScore ?? 0) - (a.valueScore ?? 0) || (b.coverage ?? 0) - (a.coverage ?? 0) || a.id.localeCompare(b.id));
}

export function MatrixFieldPicker({ scope, value, onChange, kinds = ['MATRIX', 'GROUP'], remember = 'workbench.python.dataset', max = MAX_FIELDS, note = 'Python alphas read matrix and group fields, not vector fields.', only, suggest = false, valueFilter = true, crowdFilter = true, natural = false, allowSample = false, selectAll = false }: { scope: CatalogScope | null; value: string[]; onChange: (f: string[]) => void; kinds?: string[]; remember?: string; max?: number; note?: string; only?: { test: (f: ScopeField) => boolean; hidden: string }; suggest?: boolean; valueFilter?: boolean; /** Offer "users ≤" / "alphas ≤" filters so crowded fields can be excluded. */ crowdFilter?: boolean; /** Its own height (in a panel that scrolls), the list bounded, instead of filling its parent. */ natural?: boolean; /** Offer a "Sample N" button that picks N eligible fields at random. */ allowSample?: boolean; selectAll?: boolean }) {
  const MAX_FIELDS = max;
  // A non-finite max (Infinity) means no cap: the Ladder, for one, takes as many fields as you sample.
  const unbounded = !Number.isFinite(MAX_FIELDS);
  // The least dataset value score shown (empty: any).
  const [minValue, setMinValue] = useRemembered<string>(`${remember}.minValue`, '');
  // The most users / alphas a field may already have (empty: any) — so crowded fields can be left out.
  const [maxUsers, setMaxUsers] = useRemembered<string>(`${remember}.maxUsers`, '');
  const [maxAlphas, setMaxAlphas] = useRemembered<string>(`${remember}.maxAlphas`, '');
  const [sampledIds, setSampledIds] = useRemembered<string[]>(`${remember}.sampledIds`, []);
  const [underutilizedDatasets, setUnderutilizedDatasets] = useState(false);
  const [underutilizedFields, setUnderutilizedFields] = useState(false);
  const [category, setCategory] = useState('');
  const [kindFilter, setKindFilter] = useState('');
  const [fieldPage, setFieldPage] = useState(0);
  const [sampleN, setSampleN] = useRemembered<string>(`${remember}.sampleN`, '20');
  const [catalog, setCatalog] = useState<{ key: string; datasets: ScopeDataset[] } | null>(null);
  const [dataset, setDataset] = useRemembered<string>(remember, '');
  const [fields, setFields] = useState<ScopeField[] | null>(null);
  const [query, setQuery] = useState('');
  const [typed, setTyped] = useState('');
  const key = scope ? `${scope.instrumentType}|${scope.region}|${scope.delay}|${scope.universe}` : '';
  const datasets = catalog?.key === key ? catalog.datasets : null;
  const eligibleDatasets = useMemo(() => (datasets ?? []).filter((row) =>
    (!underutilizedDatasets || row.underutilized === true) &&
    (!category || (row.category ?? 'other') === category)), [underutilizedDatasets, datasets, category]);
  const selectedDataset = eligibleDatasets.some((row) => row.id === dataset) ? dataset : '';
  // Matrix and vector both offered (the Ladder): each field's type can be corrected here, and a
  // whole dataset's, when BRAIN's listing has it wrong.
  const typed2 = kinds.includes('MATRIX') && kinds.includes('VECTOR');
  const [corrections, setCorrections] = useState<KindCorrection[]>([]);
  const [corrected, setCorrected] = useState(0);
  const [refreshing, setRefreshing] = useState(false);
  // Re-sync the chosen dataset's fields from BRAIN (every dataset when none is chosen), so fields with
  // no users or alphas yet surface with fresh counts, then reload the list.
  async function refresh() {
    if (!scope || !datasets?.length) return;
    const ids = selectedDataset ? [selectedDataset] : eligibleDatasets.map((d) => d.id);
    if (!ids.length) return;
    setRefreshing(true);
    try {
      const counts = await Promise.all(ids.map((id) => api.refreshDataset(scope, id)));
      const total = counts.reduce((a, b) => a + b, 0);
      setCorrected((n) => n + 1);
      toast.success(`${total} field${total === 1 ? '' : 's'} synced from ${ids.length === 1 ? ids[0] : `${ids.length} datasets`}`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setRefreshing(false);
    }
  }
  useEffect(() => {
    if (!scope) return;
    let active = true;
    api.scopeDatasets(scope).then((rows) => { if (active) setCatalog({ key, datasets: rows }); })
      .catch(() => { if (active) setCatalog({ key, datasets: [] }); });
    return () => { active = false; };
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!scope || !datasets?.length) return setFields(datasets ? [] : null);
    let active = true;
    const ids = selectedDataset ? [selectedDataset] : underutilizedDatasets || category ? eligibleDatasets.map((d) => d.id) : [];
    if ((underutilizedDatasets || category) && !ids.length) return setFields([]);
    setFields(null);
    api.scopeFields(scope, ids).then((rows) => { if (active) setFields(rows); })
      .catch(() => { if (active) setFields([]); });
    return () => { active = false; };
  }, [key, selectedDataset, datasets, corrected, eligibleDatasets, underutilizedDatasets, category]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (typed2) api.fieldKinds().then(setCorrections).catch(() => setCorrections([]));
  }, [typed2, corrected]);
  const correction = (target: string) => corrections.find((c) => c.target === target);
  async function setKind(target: string, kind: 'MATRIX' | 'VECTOR' | null, what: string) {
    try {
      await api.setFieldKind(target, kind);
      setCorrected((n) => n + 1);
      toast.success(kind ? `${what}: treated as ${kind.toLowerCase()} from now on, in every scope` : `${what}: as each scope's listing says again`);
    } catch (e) {
      toast.error(errorMessage(e));
    }
  }

  const least = !valueFilter || minValue.trim() === '' ? null : Number(minValue);
  const valued = (f: ScopeField) => least == null || !Number.isFinite(least) || (f.valueScore != null && f.valueScore >= least);
  const capUsers = !crowdFilter || maxUsers.trim() === '' ? null : Number(maxUsers);
  const capAlphas = !crowdFilter || maxAlphas.trim() === '' ? null : Number(maxAlphas);
  // A field passes the crowding filter when it has no more than the chosen number of users / alphas
  // (a missing count is treated as 0, so unknown fields are never hidden by it).
  const uncrowded = (f: ScopeField) =>
    (capUsers == null || !Number.isFinite(capUsers) || (f.userCount ?? 0) <= capUsers) &&
    (capAlphas == null || !Number.isFinite(capAlphas) || (f.alphaCount ?? 0) <= capAlphas);
  const availableFields = (fields ?? []).filter((f) => !underutilizedFields || f.underutilized === true);
  const ofKind = availableFields.filter((f) => kinds.includes(f.kind.toUpperCase()));
  const passing = only ? ofKind.filter(only.test) : ofKind;
  const valuedList = passing.filter(valued);
  const matrix = valuedList.filter(uncrowded);
  const others = availableFields.length - ofKind.length;
  const excluded = ofKind.length - passing.length;
  const belowValue = passing.length - valuedList.length;
  const tooCrowded = valuedList.length - matrix.length;
  const q = query.trim().toLowerCase();
  const matches = q ? matrix.filter((f) => f.id.toLowerCase().includes(q) || (f.description ?? '').toLowerCase().includes(q)) : matrix;
  const sampled = new Set(allowSample ? sampledIds : []);
  const selected = new Set(value);
  const manualFields = value.filter((id) => !sampled.has(id));
  const sampleCount = value.length - manualFields.length;
  const displayedSelection = sampleCount < 3 ? value : manualFields;
  const typedMatches = kindFilter && kinds.includes(kindFilter) ? matches.filter((field) => field.kind.toUpperCase() === kindFilter) : matches;
  const visible = typedMatches.filter((field) => sampleCount < 3 || !sampled.has(field.id) || !selected.has(field.id));
  const pageSize = 18;
  const page = Math.min(fieldPage, Math.max(0, Math.ceil(visible.length / pageSize) - 1));
  const shown = visible.slice(page * pageSize, (page + 1) * pageSize);
  // With a dataset chosen: the fields that suit it best (data, not bookkeeping; untouched by
  // both counts first, then the best covered).
  const suggested = suggest && !allowSample && dataset ? suggestFields(matrix).filter((f) => !value.includes(f.id)).slice(0, 3) : [];
  const toggle = (id: string) => onChange(value.includes(id) ? value.filter((x) => x !== id) : value.length >= MAX_FIELDS ? value : [...value, id]);
  const addTyped = () => {
    const names = typed.split(/[\s,]+/).map((x) => x.trim()).filter((x) => /^[A-Za-z_]\w*$/.test(x));
    setSampledIds((old) => old.filter((id) => !names.includes(id)));
    onChange([...new Set([...value, ...names])].slice(0, MAX_FIELDS));
    setTyped('');
  };
  return (
    <div className={cn('flex min-w-0 flex-col gap-2', natural ? 'shrink-0' : 'min-h-0 flex-1')}>
      <div className="flex flex-wrap items-center gap-1.5">
        {displayedSelection.length ? displayedSelection.slice(0, 12).map((f) => (
          <button key={f} type="button" className="ah-focus-ring inline-flex items-center gap-1 border border-border bg-s2 px-2 py-0.5 font-data text-[11px] text-hi" onClick={() => toggle(f)} title="Remove">
            {f} <X className="h-3 w-3" aria-hidden="true" />
          </button>
        )) : value.length ? <Button size="sm" variant="ghost" onClick={() => onChange([])}>Clear selection</Button> : <span className="text-xs text-lo">No fields chosen yet.</span>}
        {displayedSelection.length > 12 ? <span className="text-xs text-lo">+{displayedSelection.length - 12} selected</span> : null}
        {sampleCount ? <span className="text-xs text-lo">{sampleCount} sampled <button type="button" className="underline" onClick={() => { setSampledIds([]); onChange(manualFields); }}>Clear sample</button></span> : null}
        <span className="ml-auto font-data text-[11px] text-lo">{value.length}{unbounded ? ' chosen' : `/${MAX_FIELDS}`}</span>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        <select aria-label="Dataset category" className="h-8 border border-border bg-s1 px-2 text-xs text-hi" value={category} onChange={(event) => { setCategory(event.target.value); setFieldPage(0); }}>
          <option value="">All categories</option>
          {[...new Set((datasets ?? []).map((row) => row.category ?? 'other'))].sort().map((value) => <option key={value}>{value}</option>)}
        </select>
        <Checkbox className="min-h-0 gap-1.5 text-xs" label="Underutilized datasets" checked={underutilizedDatasets} onChange={(event) => { setUnderutilizedDatasets(event.target.checked); setFieldPage(0); }} />
        <Checkbox className="min-h-0 gap-1.5 text-xs" label="Underutilized fields" checked={underutilizedFields} onChange={(event) => { setUnderutilizedFields(event.target.checked); setFieldPage(0); }} />
      </div>
      {underutilizedDatasets && datasets && !datasets.some((row) => row.underutilized != null) ? <p className="text-xs text-gold-ink">Sync this scope’s datasets in Data to load BRAIN’s Underutilized labels.</p> : null}
      {underutilizedFields && fields?.length && !fields.some((row) => row.underutilized != null) ? <p className="text-xs text-gold-ink">Refresh the dataset’s fields to load labels for this exact scope.</p> : null}
      <div className="grid min-w-0 gap-2">
        <div className="flex min-w-0 gap-1">
          <select aria-label="Dataset" className="ah-focus-ring h-8 min-w-0 flex-1 border border-border bg-s1 px-2 text-xs text-hi" value={selectedDataset} onChange={(e) => { setDataset(e.target.value); setFieldPage(0); }} disabled={!datasets?.length}>
            <option value="">{eligibleDatasets.length ? `Matching datasets (${eligibleDatasets.length})` : 'No matching datasets'}</option>
            {eligibleDatasets.map((d) => <option key={d.id} value={d.id}>{d.id}{d.name ? ` · ${d.name}` : ''}{d.category ? ` · ${d.category}` : ''}{d.valueScore != null ? ` · value ${d.valueScore.toFixed(1)}` : ''}</option>)}
          </select>
          <Button size="sm" variant="ghost" className="h-8 shrink-0 px-2" disabled={!scope || !datasets?.length || refreshing} loading={refreshing} onClick={refresh} title="Re-sync this dataset's fields from BRAIN (every dataset when none is chosen), so fields with no users or alphas yet appear with fresh counts" aria-label="Refresh dataset fields from BRAIN">
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
        <div className="flex min-w-0 flex-wrap gap-2">
          <Input className="h-8 min-w-0 flex-1 basis-40 text-xs" placeholder="Search fields" value={query} onChange={(e) => { setQuery(e.target.value); setFieldPage(0); }} aria-label="Search fields" />
          {kinds.length > 1 ? <select aria-label="Field type" value={kindFilter} onChange={(e) => { setKindFilter(e.target.value); setFieldPage(0); }} className="h-8 rounded border border-border bg-s1 px-1 text-xs">
            <option value="">All types</option>
            {kinds.map((kind) => <option key={kind} value={kind}>{kind === 'MATRIX' ? 'Matrix' : kind === 'VECTOR' ? 'Vector' : 'Group'}</option>)}
          </select> : null}
          {valueFilter ? <Input className="h-8 w-24 text-xs" type="number" step={0.1} placeholder="value ≥" value={minValue} onChange={(e) => setMinValue(e.target.value)} aria-label="Least dataset value score" title="Only fields whose dataset's value score is at least this" /> : null}
          {crowdFilter ? <Input className="h-8 w-20 text-xs" type="number" min={0} placeholder="users ≤" value={maxUsers} onChange={(e) => setMaxUsers(e.target.value.replace(/[^0-9]/g, ''))} aria-label="Most users a field may already have" title="Only fields no more than this many researchers already use (empty: any)" /> : null}
          {crowdFilter ? <Input className="h-8 w-20 text-xs" type="number" min={0} placeholder="alphas ≤" value={maxAlphas} onChange={(e) => setMaxAlphas(e.target.value.replace(/[^0-9]/g, ''))} aria-label="Most alphas a field may already be in" title="Only fields in no more than this many alphas already (empty: any)" /> : null}
          {crowdFilter ? (
            <Button size="sm" variant={maxUsers === '0' && maxAlphas === '0' ? 'accent' : 'outline'} className="h-8 shrink-0 px-2 text-xs" onClick={() => { const on = maxUsers === '0' && maxAlphas === '0'; setMaxUsers(on ? '' : '0'); setMaxAlphas(on ? '' : '0'); }} title="Untouched fields only: no researcher and no alpha uses them yet (0 users and 0 alphas). These cost no simulations against your quota. Click again to clear.">
              0/0
            </Button>
          ) : null}
          {selectAll ? <Button size="sm" variant="outline" disabled={!typedMatches.length} className="h-8 shrink-0 px-2 text-xs" onClick={() => {
            const manual = new Set(manualFields);
            const added = [...new Set(typedMatches.map((field) => field.id))].filter((id) => !manual.has(id));
            setSampledIds(added);
            onChange([...manual, ...added]);
          }}>Select all matching</Button> : null}
          {allowSample ? (
            <span className="inline-flex min-w-0 max-w-full shrink-0 flex-wrap items-center gap-1" title={`Pick this many eligible fields at random (${typedMatches.length} eligible here)`}>
              <Button size="sm" variant="outline" className="h-8 shrink-0 px-2 text-xs" disabled={typedMatches.length === 0 || manualFields.length >= MAX_FIELDS} onClick={() => {
                const manual = new Set(manualFields);
                const pool = [...new Set(typedMatches.map((f) => f.id).filter((id) => !manual.has(id)))];
                if (!pool.length) return;
                const n = Math.max(1, Math.min(Number(sampleN) || 10, MAX_FIELDS - manualFields.length, pool.length));
                for (let i = 0; i < n; i++) {
                  const j = i + Math.floor(Math.random() * (pool.length - i));
                  [pool[i], pool[j]] = [pool[j], pool[i]];
                }
                const next = pool.slice(0, n);
                setSampledIds(next);
                onChange([...manualFields, ...next]);
              }}>Sample</Button>
              <Input className="h-8 !w-16 min-w-0 max-w-full shrink-0 text-xs" type="number" min={1} max={unbounded ? undefined : MAX_FIELDS} value={sampleN} onChange={(e) => setSampleN(e.target.value.replace(/[^0-9]/g, ''))} aria-label="How many fields to sample" />
            </span>
          ) : null}
        </div>
      </div>
      {typed2 && dataset ? (
        <label className="flex shrink-0 items-center gap-2 text-[11px] text-lo" title="When BRAIN's listing has a dataset's type wrong (vector operators on matrix data, or the other way): treat all its matrix and vector fields as one type, in every scope. A field's own M/V button wins.">
          {dataset}'s fields:
          <select
            aria-label="Treat the dataset's fields as"
            className="ah-focus-ring h-7 border border-border bg-s1 px-1 text-[11px] text-hi"
            value={correction(`dataset:${dataset}`)?.kind ?? ''}
            onChange={(e) => setKind(`dataset:${dataset}`, (e.target.value || null) as 'MATRIX' | 'VECTOR' | null, dataset)}
          >
            <option value="">types as listed</option>
            <option value="MATRIX">all matrix</option>
            <option value="VECTOR">all vector</option>
          </select>
          {correction(`dataset:${dataset}`)?.source === 'learned' ? <span className="text-gold-ink" title={correction(`dataset:${dataset}`)?.reason ?? ''}>learned from BRAIN</span> : null}
        </label>
      ) : null}
      {suggested.length ? (
        <div className="flex shrink-0 flex-wrap items-center gap-1.5 border border-accent/40 bg-accent/5 px-2 py-1.5" aria-label="Suggested fields">
          <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Suggested</span>
          {suggested.map((f, i) => (
            <Button key={f.id} size="sm" variant={i === 0 ? 'accent' : 'outline'} className="h-6 px-2 font-data text-[11px]" disabled={value.length >= MAX_FIELDS} onClick={() => toggle(f.id)} title={`${f.meaning}${f.coverage != null ? ` · ${Math.round(f.coverage * 100)}% coverage` : ''} · ${f.userCount ?? '?'} users, ${f.alphaCount ?? '?'} alphas${f.description ? ` · ${f.description}` : ''}`}>
              + {f.id}
            </Button>
          ))}
          <span className="text-[11px] text-lo">{suggested[0].meaning}{suggested[0].coverage != null ? `, ${Math.round(suggested[0].coverage * 100)}% covered` : ''}</span>
        </div>
      ) : null}
      <ul className={cn('overflow-y-auto border border-border', allowSample ? 'shrink-0' : natural ? 'h-56 shrink-0' : 'min-h-[96px] flex-1')} aria-label="Fields">
        {fields === null ? <li className="p-3 text-xs text-lo">Loading the scope’s fields…</li> : null}
        {fields && !shown.length ? <li className="p-3 text-xs text-lo">{matrix.length ? 'No browsable fields match this filter.' : only && excluded ? `No field here qualifies: ${excluded} ${only.hidden}. Try another dataset or scope.` : 'No such fields stored for this scope: sync its catalog on the Data screen, or type field names below.'}</li> : null}
        {shown.map((f) => (
          <li key={f.id} className="border-b border-border last:border-b-0">
            <label className="flex cursor-pointer items-start gap-2 px-2 py-1.5 hover:bg-s2">
              <input type="checkbox" className="mt-0.5" checked={value.includes(f.id)} disabled={!value.includes(f.id) && value.length >= MAX_FIELDS} onChange={() => toggle(f.id)} />
              <span className="min-w-0">
                <span className="block truncate font-data text-[11px] text-hi" title={f.id}>{f.id}</span>
                {f.description ? <span className="block truncate text-[11px] text-lo" title={f.description}>{f.description}</span> : null}
                <span className="block truncate text-[10px] text-lo">
                  {f.category ?? 'no category'}{f.datasetId ? ` · ${f.datasetId}` : ''}{f.valueScore != null ? ` · value ${f.valueScore.toFixed(1)}` : ''}
                </span>
              </span>
              <span className="ml-auto shrink-0 text-right font-data text-[10px] text-lo">
                {f.coverage != null ? `${Math.round(f.coverage * 100)}%` : ''}
                {only ? <span className="block">{f.userCount ?? '?'} users · {f.alphaCount ?? '?'} alphas</span> : null}
              </span>
              {typed2 && (f.kind === 'MATRIX' || f.kind === 'VECTOR') ? (
                <button
                  type="button"
                  className={cn('ah-focus-ring shrink-0 border px-1.5 font-data text-[10px]', f.kind === 'VECTOR' ? 'border-accent text-accent-ink' : 'border-border text-mid', correction(`field:${f.id}`) || correction(`dataset:${f.datasetId ?? ''}`) ? 'underline decoration-dotted' : '')}
                  title={`${f.kind === 'VECTOR' ? 'Vector' : 'Matrix'}${correction(`field:${f.id}`) ? ` (corrected${correction(`field:${f.id}`)?.source === 'learned' ? ' from BRAIN’s refusal' : ' by you'})` : correction(`dataset:${f.datasetId ?? ''}`) ? ' (its dataset is corrected)' : ' as the listing says'}: click to treat it as ${f.kind === 'VECTOR' ? 'a matrix' : 'a vector'}${correction(`field:${f.id}`) ? '; right-click: as listed again' : ''}`}
                  aria-label={`${f.id} is ${f.kind.toLowerCase()}: switch`}
                  onClick={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    setKind(`field:${f.id}`, f.kind === 'VECTOR' ? 'MATRIX' : 'VECTOR', f.id);
                  }}
                  onContextMenu={(e) => {
                    if (!correction(`field:${f.id}`)) return;
                    e.preventDefault();
                    setKind(`field:${f.id}`, null, f.id);
                  }}
                >
                  {f.kind === 'VECTOR' ? 'V' : 'M'}
                </button>
              ) : null}
            </label>
          </li>
        ))}
      </ul>
      {visible.length > pageSize ? <div className="flex items-center justify-end gap-2 text-xs text-lo">
        <Button size="sm" variant="ghost" disabled={!page} onClick={() => setFieldPage(page - 1)}>Previous</Button>
        <span>{page * pageSize + 1}–{Math.min((page + 1) * pageSize, visible.length)} of {visible.length}</span>
        <Button size="sm" variant="ghost" disabled={(page + 1) * pageSize >= visible.length} onClick={() => setFieldPage(page + 1)}>Next</Button>
      </div> : null}
      <div className="flex gap-2">
        <Input className="h-8 flex-1 font-data text-xs" placeholder="Or type names: close, volume, returns" value={typed} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && addTyped()} aria-label="Type field names" />
        <Button size="sm" variant="outline" onClick={addTyped} disabled={!typed.trim()}>Add</Button>
      </div>
      {others > 0 ? <p className="shrink-0 text-[11px] text-lo">{others} other field(s) hidden: {note}</p> : null}
      {only && excluded > 0 ? <p className="shrink-0 text-[11px] text-lo">{excluded} field(s) {only.hidden}.</p> : null}
      {belowValue > 0 ? <p className="shrink-0 text-[11px] text-lo">{belowValue} field(s) hidden: their dataset's value score is under {minValue}.</p> : null}
      {tooCrowded > 0 ? <p className="shrink-0 text-[11px] text-lo">{tooCrowded} field(s) hidden: more than {maxUsers.trim() ? `${maxUsers} users` : ''}{maxUsers.trim() && maxAlphas.trim() ? ' or ' : ''}{maxAlphas.trim() ? `${maxAlphas} alphas` : ''} already use them.</p> : null}
    </div>
  );
}

/**
 * Python alphas: choose matrix and group fields, draft a small sample in BRAIN's form (the rules,
 * and the AI Engineer when asked) or a research batch with the operator kit, then read, edit,
 * check, run each one locally on synthetic data and simulate it, one simulation each.
 */
export function PythonBench(_props: { onOpenQueue?: () => void }) {
  const [source, setSource] = useRemembered('workbench.python.source', PY_SAMPLE);
  const [lookback, setLookback] = useRemembered('workbench.python.lookback', 20);
  const [fields, setFields] = useRemembered<string[]>('workbench.python.fields', []);
  const [count, setCount] = useRemembered('workbench.python.count', 4);
  const [askAi, setAskAi] = useRemembered('workbench.python.ai', false);
  const [generation] = useRemembered<PyGeneration | null>('workbench.python.generation', null);
  const [picked, setPicked] = useState(0);
  const [settings, setSettings] = useSimContext('REGULAR');
  const py = useMemo(() => pythonSettings(settings, lookback), [settings, lookback]);
  const scope: CatalogScope | null = settings ? { instrumentType: settings.instrumentType, region: settings.region, delay: settings.delay, universe: settings.universe } : null;
  const crew = useCrew();
  // Drafts and batches keep coming when you leave: they land here, opened, either way.
  const drafting = useJob('python.drafts');
  const [draftError, setDraftError] = useState<string | null>(null);
  const [report, setReport] = useState<PyReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [run, setRun] = useState<HarnessReport | null>(null);
  const [running, setRunning] = useState(false);
  const [wide, setWide] = useState(false);
  const [scopeOpen, setScopeOpen] = useState(false);
  const editor = useRef<HTMLTextAreaElement>(null);
  const [step, setStep] = useStep('workbench.python', ['fields', 'drafts', 'batch', 'edit']);
  // Research batches (the operator kit): directions or your ideas, filled with the fields.
  const [kit, setKit] = useState<PyKit | null>(null);
  const [directions, setDirections] = useRemembered<string[]>('workbench.python.directions', ['reversion']);
  // Operators to apply to the fields directly (the manual path: just choose the operators).
  const [ops, setOps] = useRemembered<string[]>('workbench.python.ops', []);
  const [ideasText, setIdeasText] = useRemembered('workbench.python.ideas', '');
  const [batchCount, setBatchCount] = useRemembered('workbench.python.batchCount', 20);
  const [neutralText, setNeutralText] = useRemembered('workbench.python.neutralizations', '');
  // Off: an alpha reads only the fields you chose and the groups you name. On: per-share prices and
  // share counts are split-adjusted, which also reads BRAIN's adjfactor field.
  const [splitAdjust, setSplitAdjust] = useRemembered('workbench.python.splitAdjust', false);
  const [batch] = useRemembered<PyBatch | null>('workbench.python.batch', null);
  // Kit operators that can be applied to a field in one click (their one-input compose pattern).
  const wrappers = useMemo(
    () =>
      (kit?.operators ?? [])
        .map(([name, , usage]) => ({ name, pattern: wrapperPattern(usage) }))
        .filter((w): w is { name: string; pattern: string } => w.pattern !== null),
    [kit],
  );
  const [chosen, setChosen] = useState<Set<number>>(new Set());
  const [shown, setShown] = useState(0);
  const batching = useJob('python.batch');
  const [sending, setSending] = useState(false);
  const [lastTrials, setLastTrials] = useRemembered<string[]>('workbench.python.lastTrials', []);
  useEffect(() => {
    api.pyKit().then(setKit).catch(() => setKit(null));
  }, []);

  useEffect(() => {
    if (!py) return;
    const id = setTimeout(() => {
      api
        .pyCheck(source, py)
        .then((r) => {
          setReport(r);
          setError(null);
        })
        .catch((e) => setError(errorMessage(e)));
    }, 250);
    return () => clearTimeout(id);
  }, [source, py]);
  // A changed alpha has not been run yet.
  useEffect(() => setRun(null), [source]);

  const errors = report?.diagnostics.filter((d) => d.severity === 'error') ?? [];
  const ready = !!report && errors.length === 0;
  const drafts = generation?.drafts ?? [];
  const current: PyBenchDraft | undefined = drafts[Math.min(picked, drafts.length - 1)];
  const goTo = (line: number) => {
    const el = editor.current;
    if (!el) return;
    const at = source.split('\n').slice(0, line - 1).join('\n').length + (line > 1 ? 1 : 0);
    el.focus();
    el.setSelectionRange(at, at);
  };

  useLanded('python.drafts', () => {
    const g = recall<PyGeneration>('workbench.python.generation');
    setPicked(0);
    if (g?.drafts.length) setStep('drafts');
    else setDraftError(g?.aiError ?? 'Nothing could be drafted from these fields.');
  });
  async function draft() {
    if (!settings || !fields.length) return;
    const useAi = askAi && crew.ai;
    setDraftError(null);
    try {
      await runJob('python.drafts', () => api.pyGenerate(fields, settings, count, Math.floor(Math.random() * 1_000_000), useAi), (g) => {
        remember('workbench.python.generation', g);
        if (useAi) return;
        if (g.drafts.length) toast.success(`${g.drafts.length} Python draft(s) in Workbench → Python alpha`, { id: 'py-drafts' });
        else toast.error(g.aiError ?? 'Nothing could be drafted from these fields.', { id: 'py-drafts' });
      });
    } catch (e) {
      setDraftError(errorMessage(e));
      toast.error(errorMessage(e), { id: 'py-drafts' });
    }
  }

  function edit(d: PyBenchDraft) {
    setSource(d.code);
    setLookback(Math.max(1, d.lookback));
    setStep('edit');
  }

  const [settingUp, setSettingUp] = useState(false);
  async function setUpNumpy() {
    setSettingUp(true);
    try {
      const done = await api.pySetup();
      toast.success(`Python ${done.pythonVersion} with NumPy ${done.numpy} is set up for Pitwall; running the alpha`, { id: 'py-setup' });
      await runLocally();
    } catch (e) {
      toast.error(errorMessage(e), { id: 'py-setup', duration: 12_000 });
    } finally {
      setSettingUp(false);
    }
  }

  async function runLocally() {
    setRunning(true);
    try {
      setRun(await api.pyHarness(source, { lookback, days: Math.max(30, lookback * 2), instruments: 50, timeoutSecs: 60, python: '' }));
    } catch (e) {
      setRun({ ok: false, python: null, numpy: null, daysRun: 0, meanMs: null, maxMs: null, nanShare: null, error: { kind: 'exception', message: errorMessage(e), day: null, line: null }, warnings: [] });
    } finally {
      setRunning(false);
    }
  }

  useLanded('python.batch', () => {
    const b = recall<PyBatch>('workbench.python.batch');
    setChosen(new Set((b?.items ?? []).map((_, i) => i)));
    setShown(0);
    if (b?.items.length) setStep('batch');
  });
  async function makeBatch(refine: boolean) {
    if (!settings) return;
    try {
      // Operators chosen directly become a compose layer over the fields: rank(close), ts_rank(close, 20)…
      const chosenPatterns = refine ? [] : wrappers.filter((w) => ops.includes(w.name)).map((w) => w.pattern);
      await runJob('python.batch', () => api.pyBatch({
        settings: py,
        fields,
        directions: refine ? [] : directions,
        expressions: refine ? [] : ideasText.split('\n').map((l) => l.trim()).filter((l) => l && !l.startsWith('#')),
        composeStarts: chosenPatterns.length ? fields : [],
        composeLayers: chosenPatterns.length ? [chosenPatterns] : [],
        refineTrials: refine ? lastTrials : [],
        count: batchCount,
        neutralizations: neutralText.split(/[\s,]+/).map((x) => x.trim().toUpperCase()).filter(Boolean),
        splitAdjust,
      }), (b) => {
        remember('workbench.python.batch', b);
        if (b.items.length) toast.success(`A batch of ${b.items.length} in Workbench → Python alpha, all chosen`, { id: 'py-batch' });
        else toast.error(b.notes[0] ?? 'Nothing could be made from these', { id: 'py-batch' });
      });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'py-batch' });
    }
  }

  async function simulate(requests: ManualRequest[]) {
    setSending(true);
    try {
      const q = await api.simQueue(requests, false);
      const sent = q.filter((x) => x.trialId).map((x) => x.trialId as string);
      const refused = q.filter((x) => x.error);
      setLastTrials(sent);
      toast.success(`${sent.length} Python alpha${sent.length === 1 ? '' : 's'} queued, one simulation each${refused.length ? ` · ${refused.length} not sent: ${refused[0].error}` : ''}`, { id: 'py-sim', duration: 8000 });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'py-sim' });
    } finally {
      setSending(false);
    }
  }

  const batchItems = batch?.items ?? [];
  const shownItem = batchItems[Math.min(shown, batchItems.length - 1)];

  const steps: Step[] = [
    { id: 'fields', title: 'Fields', summary: fields.length ? `${fields.length} field(s) · ${settings ? settingsSummary(settings) : 'scope?'}` : 'choose matrix or group fields', done: fields.length > 0 },
    { id: 'drafts', title: 'Drafts', summary: drafts.length ? `${drafts.length} drafted · each follows BRAIN's rules` : 'draft a small sample', done: drafts.length > 0 },
    { id: 'batch', title: 'Research batch', summary: batchItems.length ? `${batchItems.length} compiled · ${chosen.size} chosen` : 'directions or your ideas, compiled', done: batchItems.length > 0 },
    { id: 'edit', title: 'Check & copy', summary: !report ? 'checking…' : ready ? `passes BRAIN's rules${run?.ok ? ' · ran locally' : ''}` : `${errors.length} error(s) to fix` },
  ];

  return (
    <>
      <Stepper fill steps={steps} current={step} onChange={setStep}>
        {step === 'fields' ? (
          <div className="flex h-full min-h-0 flex-col gap-3">
            <div className="grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)] gap-4 xl:grid-cols-[minmax(0,3fr)_minmax(320px,2fr)]">
              <Card className="flex min-h-0 min-w-0 flex-col gap-2 p-3">
                <div className="flex shrink-0 items-center gap-2">
                  <span className="min-w-0">
                    <span className="block font-body text-[11px] font-semibold uppercase tracking-widest text-hi">Fields to draft from</span>
                    <span className="block truncate text-[11px] text-lo">{settings ? `Catalog of ${settingsSummary(settings)}` : 'Choose the scope'}</span>
                  </span>
                  <Button size="sm" variant="ghost" className="ml-auto shrink-0" onClick={() => setScopeOpen(true)}>Change scope</Button>
                </div>
                <MatrixFieldPicker scope={scope} value={fields} onChange={setFields} />
              </Card>
              <Card className="flex min-h-0 min-w-0 flex-col gap-2.5 overflow-y-auto p-3">
                <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-hi">Draft a small sample</span>
                <div className="flex items-end gap-2">
                  <Field label="How many" className="w-24 shrink-0">
                    <Input type="number" min={1} max={MAX_DRAFTS} value={count} onChange={(e) => setCount(Math.max(1, Math.min(MAX_DRAFTS, Math.round(Number(e.target.value) || 1))))} />
                  </Field>
                  <Button variant="accent" className="flex-1" loading={drafting} disabled={!settings || !fields.length} onClick={draft} title={fields.length ? undefined : 'Choose at least one matrix field'}>
                    <Sparkles className="h-4 w-4" aria-hidden="true" /> Draft {count} Python alpha{count === 1 ? '' : 's'}
                  </Button>
                </div>
                <Checkbox className="min-h-0" label="Ask the AI Engineer to draft half of them" checked={askAi && crew.ai} disabled={!crew.ai} title={crew.ai ? 'It sends the field names and their descriptions to your AI provider' : 'No AI provider is connected: the rules draft alone'} onChange={(e) => setAskAi(e.target.checked)} />
                {draftError ? <Callout tone="danger">{draftError}</Callout> : null}
                <p className="text-[11px] text-lo">At most {MAX_DRAFTS}, each checked against BRAIN's rules. The rules draft ranked levels and changes, reversals, slow-against-fast changes, days since a peak, z-scores, how steadily a field rose, volatility-scaled changes and, for two fields, spreads and ratio changes, in BRAIN's form: fields listed in <code className="font-data">@alpha(data=[…])</code>, NaN kept, universe masked, float32 returned.</p>
                <p className="border-l-2 border-accent/50 pl-2 text-[11px] text-md">Python alphas simulate in the Queue, one simulation each (BRAIN does not multi-simulate them), never in GLB.</p>
                <div className="mt-1 shrink-0 border-t border-border pt-2.5">
                  <span className="flex items-center gap-2 font-body text-[11px] font-semibold uppercase tracking-widest text-hi"><Layers className="h-3.5 w-3.5" aria-hidden="true" /> Research batch · operator kit</span>
                  <p className="mt-1 text-[11px] text-lo">Ideas filled with the fields above, compiled with 102 operators (each field cleaned, split-adjusted and forward-filled by its kind), checked, never one simulated before.</p>
                  <div className="mt-2 flex flex-wrap gap-1.5" role="group" aria-label="Directions">
                    {(kit?.directions ?? []).map((d) => {
                      const on = directions.includes(d.name);
                      return (
                        <button key={d.name} type="button" title={`${d.about} (${d.ideas.length} ideas; usually decay ${d.decay}, ${d.neutralization})`} aria-pressed={on}
                          onClick={() => setDirections(on ? directions.filter((x) => x !== d.name) : [...directions, d.name])}
                          className={cn('ah-focus-ring border px-2 py-0.5 font-data text-[11px]', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}>
                          {d.name}
                        </button>
                      );
                    })}
                  </div>
                  <p className="mt-2.5 text-[11px] font-semibold uppercase tracking-widest text-hi">Or just choose operators to apply to the fields</p>
                  <div className="mt-1 flex flex-wrap gap-1.5" role="group" aria-label="Operators">
                    {wrappers.map((w) => {
                      const on = ops.includes(w.name);
                      return (
                        <button key={w.name} type="button" title={w.pattern.replace('_', 'field')} aria-pressed={on}
                          onClick={() => setOps(on ? ops.filter((x) => x !== w.name) : [...ops, w.name])}
                          className={cn('ah-focus-ring border px-2 py-0.5 font-data text-[11px]', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}>
                          {w.name}
                        </button>
                      );
                    })}
                  </div>
                  {ops.length ? <p className="mt-1 text-[11px] text-lo">Each operator wraps every field: {wrappers.filter((w) => ops.includes(w.name)).map((w) => w.pattern.replace('_', fields[0] || 'field')).slice(0, 3).join(', ')}{ops.length > 3 ? '…' : ''}</p> : null}
                  <Field label="Your ideas" hint="One per line; X, Y, Z are filled from the fields" className="mt-2">
                    <Textarea rows={2} spellCheck={false} className="min-h-0 font-data text-[11px]" value={ideasText} onChange={(e) => setIdeasText(e.target.value)} placeholder="-rank(ts_delta(X, 5))" />
                  </Field>
                  <div className="mt-2 flex items-end gap-2">
                    <Field label="How many" className="w-24 shrink-0">
                      <Input type="number" min={1} max={500} value={batchCount} onChange={(e) => setBatchCount(Math.max(1, Math.min(500, Math.round(Number(e.target.value) || 1))))} />
                    </Field>
                    <Field label="Neutralizations" hint="Spread across them; empty: each idea's usual" className="min-w-0 flex-1">
                      <Input value={neutralText} onChange={(e) => setNeutralText(e.target.value)} placeholder="MARKET, SECTOR" />
                    </Field>
                  </div>
                  <Checkbox
                    className="min-h-8 text-xs"
                    label="Split-adjust per-share fields (also reads adjfactor)"
                    checked={splitAdjust}
                    onChange={(e) => setSplitAdjust(e.target.checked)}
                    title="Off: each alpha reads only the fields you chose and the groups you name. On: prices and per-share figures (and share counts, the inverse way) are adjusted for splits inside the lookback, which adds BRAIN's adjfactor field to the alpha."
                  />
                  <Button variant="accent" className="mt-2 w-full" loading={batching} disabled={!settings || (!directions.length && !ideasText.trim() && !ops.length) || (!!ops.length && !fields.length)} onClick={() => makeBatch(false)}>
                    <Layers className="h-4 w-4" aria-hidden="true" /> Make {batchCount} Python alpha{batchCount === 1 ? '' : 's'}
                  </Button>
                </div>
              </Card>
            </div>
            <StepNav onNext={() => setStep('drafts')} nextDisabled={!drafts.length} nextLabel="Drafts" />
          </div>
        ) : null}
        {step === 'drafts' ? (
          <div className="flex h-full min-h-0 flex-col gap-3">
            {generation?.aiError || generation?.skipped.length ? (
              <div className="grid shrink-0 gap-1 text-xs">
                {generation.aiError ? <p className="text-gold-ink">{generation.aiError}</p> : null}
                {generation.skipped.map((s) => <p key={s} className="text-lo">Left out {s}</p>)}
              </div>
            ) : null}
            <div className={cn('grid min-h-0 flex-1 gap-4', wide ? 'grid-cols-1' : 'xl:grid-cols-[minmax(260px,1fr)_minmax(0,2.4fr)]')}>
              {!wide ? (
                <ul className="grid min-h-0 content-start gap-1.5 overflow-y-auto pr-1" aria-label="Drafts">
                  {drafts.map((d, i) => (
                    <li key={d.name}>
                      <button type="button" onClick={() => setPicked(i)} className={cn('ah-focus-ring grid w-full gap-0.5 border px-3 py-2 text-left', i === picked ? 'border-chart-1 bg-s2' : 'border-border hover:bg-s2')}>
                        <span className="flex items-center gap-2">
                          <span className="min-w-0 truncate font-data text-[11px] text-hi">{d.name}</span>
                          <Badge variant={d.report.diagnostics.length ? 'gold' : 'success'} className="ml-auto shrink-0">{d.report.diagnostics.length ? `${d.report.diagnostics.length} note(s)` : 'clean'}</Badge>
                        </span>
                        <span className="text-xs text-md">{d.idea}</span>
                        <span className="font-data text-[10px] text-lo">by {d.by === 'rules' ? 'rules' : `Engineer (${d.by})`} · lookback {d.lookback} · {d.fields.join(', ')}</span>
                      </button>
                    </li>
                  ))}
                </ul>
              ) : null}
              {current ? (
                <Card className="flex min-h-0 min-w-0 flex-col p-0">
                  <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border px-3 py-2">
                    <span className="min-w-0 truncate font-data text-xs text-hi">{current.name}</span>
                    <span className="text-[11px] text-lo">lookback {current.lookback} · {current.code.split('\n').length} lines</span>
                    <div className="ml-auto flex gap-1.5">
                      <Button size="sm" variant="ghost" onClick={() => setWide(!wide)} title={wide ? 'Show the list' : 'Widen the code'}>
                        {wide ? <Minimize2 className="h-3.5 w-3.5" aria-hidden="true" /> : <Maximize2 className="h-3.5 w-3.5" aria-hidden="true" />}
                      </Button>
                      <Button size="sm" variant="outline" onClick={() => copy(current.code)}>
                        <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy
                      </Button>
                      <Button size="sm" variant="accent" onClick={() => edit(current)}>
                        <PencilLine className="h-3.5 w-3.5" aria-hidden="true" /> Check, run, edit
                      </Button>
                    </div>
                  </div>
                  {current.report.diagnostics.length ? (
                    <ul className="shrink-0 border-b border-border px-3 py-1.5 text-[11px]">
                      {current.report.diagnostics.map((d, i) => <li key={`${d.code}${i}`} className={d.severity === 'error' ? 'text-danger-ink' : 'text-gold-ink'}>{d.code} · line {d.line}: {d.message}</li>)}
                    </ul>
                  ) : null}
                  <CodeView code={current.code} className="flex-1" />
                </Card>
              ) : (
                <Card className="p-5 text-sm text-lo">Draft a sample from the fields first.</Card>
              )}
            </div>
            <StepNav onBack={() => setStep('fields')} onNext={() => current && edit(current)} nextDisabled={!current} nextLabel="Check & copy" />
          </div>
        ) : null}
        {step === 'batch' ? (
          <div className="flex h-full min-h-0 flex-col gap-3">
            {batch?.notes.length ? <div className="grid shrink-0 gap-1 text-xs">{batch.notes.map((n) => <p key={n} className="text-gold-ink">{n}</p>)}</div> : null}
            <div className="grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)] gap-4 xl:grid-cols-[minmax(300px,1fr)_minmax(0,2fr)]">
              <div className="flex min-h-0 flex-col gap-2">
                <div className="flex shrink-0 flex-wrap items-center gap-2">
                  <Checkbox className="min-h-0" label={`${chosen.size} of ${batchItems.length}`} checked={chosen.size === batchItems.length && batchItems.length > 0} onChange={(e) => setChosen(e.target.checked ? new Set(batchItems.map((_, i) => i)) : new Set())} />
                  <Button size="sm" variant="fire" className="ml-auto" loading={sending} disabled={!chosen.size}
                    onClick={() => simulate(batchItems.filter((_, i) => chosen.has(i)).map((it) => ({ expression: it.code, settings: it.settings, label: `Python: ${it.why}` })))}>
                    <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate {chosen.size}
                  </Button>
                  <Button size="sm" variant="outline" loading={batching} disabled={!lastTrials.length} onClick={() => makeBatch(true)} title={lastTrials.length ? 'From the best of the last simulated batch, once its results are in: flip what was reliably wrong, slow down what traded too much, make it neutral within size buckets, halve and double its windows' : 'Simulate a batch first'}>
                    <Repeat className="h-3.5 w-3.5" aria-hidden="true" /> Next round
                  </Button>
                </div>
                <ul className="grid min-h-0 content-start gap-1.5 overflow-y-auto pr-1" aria-label="Batch">
                  {batchItems.map((it, i) => (
                    <li key={`${it.expression}${i}`} className={cn('flex items-start gap-2 border px-2 py-1.5', i === shown ? 'border-chart-1 bg-s2' : 'border-border')}>
                      <input type="checkbox" className="mt-1" aria-label={`Choose ${it.expression}`} checked={chosen.has(i)} onChange={(e) => { const n = new Set(chosen); if (e.target.checked) n.add(i); else n.delete(i); setChosen(n); }} />
                      <button type="button" className="ah-focus-ring grid min-w-0 flex-1 gap-0.5 text-left" onClick={() => setShown(i)}>
                        <span className="truncate font-data text-[11px] text-hi" title={it.expression}>{it.expression}</span>
                        <span className="truncate text-[11px] text-md">{it.why}</span>
                        <span className="font-data text-[10px] text-lo">{it.origin} · lookback {it.lookback} · {it.settings.neutralization} · decay {it.settings.decay}</span>
                      </button>
                    </li>
                  ))}
                </ul>
              </div>
              {shownItem ? (
                <Card className="flex min-h-0 min-w-0 flex-col p-0">
                  <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border px-3 py-2">
                    <span className="min-w-0 truncate font-data text-xs text-hi">{shownItem.operators.join(' · ')}</span>
                    <span className="text-[11px] text-lo">lookback {shownItem.lookback} · {shownItem.code.split('\n').length} lines</span>
                    <div className="ml-auto flex gap-1.5">
                      <Button size="sm" variant="outline" onClick={() => copy(shownItem.code)}><Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy</Button>
                      <Button size="sm" variant="accent" onClick={() => { setSource(shownItem.code); setLookback(shownItem.lookback); setStep('edit'); }}><PencilLine className="h-3.5 w-3.5" aria-hidden="true" /> Check, run, edit</Button>
                    </div>
                  </div>
                  {shownItem.warnings.length ? <ul className="shrink-0 border-b border-border px-3 py-1.5 text-[11px] text-gold-ink">{shownItem.warnings.map((w) => <li key={w}>{w}</li>)}</ul> : null}
                  <CodeView code={shownItem.code} className="flex-1" />
                </Card>
              ) : (
                <Card className="p-5 text-sm text-lo">Make a batch on the Fields step: directions or your own ideas, filled with the fields.</Card>
              )}
            </div>
            <StepNav onBack={() => setStep('fields')} onNext={() => shownItem && (setSource(shownItem.code), setLookback(shownItem.lookback), setStep('edit'))} nextDisabled={!shownItem} nextLabel="Check & copy" />
          </div>
        ) : null}
        {step === 'edit' ? (
          <div className="flex h-full min-h-0 flex-col gap-3">
            <div className={cn('grid min-h-0 flex-1 gap-4', wide ? 'grid-cols-1' : 'xl:grid-cols-[minmax(0,3fr)_minmax(320px,2fr)]')}>
              <Card className="flex min-h-0 min-w-0 flex-col p-0">
                <div className="flex shrink-0 items-center gap-2 border-b border-border px-3 py-2">
                  {report?.function ? <span className="min-w-0 truncate font-data text-xs text-hi">{report.function}</span> : <span className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Python alpha</span>}
                  {report ? <Badge variant={ready ? 'success' : 'danger'}>{ready ? 'passes' : `${errors.length} error(s)`}</Badge> : null}
                  <div className="ml-auto flex shrink-0 gap-1.5">
                    <Button size="sm" variant="ghost" onClick={() => setWide(!wide)} title={wide ? 'Show the checks beside it' : 'Widen the editor'}>
                      {wide ? <Minimize2 className="h-3.5 w-3.5" aria-hidden="true" /> : <Maximize2 className="h-3.5 w-3.5" aria-hidden="true" />}
                    </Button>
                    <Button size="sm" variant="outline" disabled={!source.trim()} onClick={() => copy(source)} title={ready ? 'Copy it for BRAIN' : 'It has errors: BRAIN would refuse it'}>
                      <Copy className="h-3.5 w-3.5" aria-hidden="true" /> Copy
                    </Button>
                    <Button size="sm" variant="fire" loading={sending} disabled={!ready || !py} onClick={() => py && simulate([{ expression: source, settings: py, label: report?.function ? `Python: ${report.function}` : 'Python alpha' }])} title={ready ? `One simulation, lookback ${lookback}` : 'Fix the errors first'}>
                      <Play className="h-3.5 w-3.5" aria-hidden="true" /> Simulate
                    </Button>
                  </div>
                </div>
                <Textarea
                  ref={editor}
                  aria-label="Python alpha"
                  spellCheck={false}
                  wrap="off"
                  className="min-h-0 flex-1 resize-none overflow-auto whitespace-pre border-0 font-data text-[11.5px] leading-5"
                  value={source}
                  onChange={(e) => setSource(e.target.value)}
                  onKeyDown={(e) => {
                    // Tab indents with four spaces, as Python wants.
                    if (e.key !== 'Tab') return;
                    e.preventDefault();
                    const el = e.currentTarget;
                    const { selectionStart: a, selectionEnd: b } = el;
                    setSource(`${source.slice(0, a)}    ${source.slice(b)}`);
                    requestAnimationFrame(() => el.setSelectionRange(a + 4, a + 4));
                  }}
                />
              </Card>
              {!wide ? (
                <aside className="grid min-h-0 min-w-0 content-start gap-3 overflow-y-auto pr-1" aria-label="Pre-flight">
                  <Card className="p-3">
                    <p className="mb-2 font-body text-[11px] font-semibold uppercase tracking-widest text-hi">Checks · BRAIN's rules for Python alphas</p>
                    {error ? <Callout tone="danger">{error}</Callout> : null}
                    {report && !report.diagnostics.length ? <p className="text-xs text-md">Every rule BRAIN documents for Python alphas holds. Run it locally to see it work on synthetic data.</p> : null}
                    <ul className="grid gap-1.5">
                      {report?.diagnostics.map((d, i) => (
                        <li key={`${d.code}${d.line}${i}`}>
                          <button type="button" onClick={() => goTo(d.line)} className={cn('ah-focus-ring grid w-full gap-0.5 border px-2 py-1.5 text-left', d.severity === 'error' ? 'border-danger/50' : 'border-gold/50')}>
                            <span className="flex items-center gap-2 text-[11px]">
                              <Badge variant={d.severity === 'error' ? 'danger' : 'gold'}>{d.code}</Badge>
                              <span className="font-data text-lo">line {d.line}</span>
                            </span>
                            <span className="text-xs text-hi">{d.message}</span>
                            {d.fix ? <span className="font-data text-[11px] text-md">{d.fix}</span> : null}
                          </button>
                        </li>
                      ))}
                    </ul>
                    {report?.fields.length ? <p className="mt-2 text-[11px] text-lo">Reads {report.fields.join(', ')}</p> : null}
                  </Card>
                  <Card className="p-3">
                    <div className="mb-2 flex items-center justify-between gap-2">
                      <span className="min-w-0">
                        <span className="block font-body text-[11px] font-semibold uppercase tracking-widest text-hi">Run locally</span>
                        <span className="block text-[11px] text-lo">Your Python and NumPy, synthetic data; nothing is sent</span>
                      </span>
                      <Button size="sm" variant="outline" loading={running} disabled={!report || errors.length > 0} onClick={runLocally} title={errors.length ? 'Fix the errors first' : undefined}>
                        <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" /> Run
                      </Button>
                    </div>
                    <Field label="Lookback (days)" hint="Set the same in BRAIN: the history the alpha sees each day">
                      <Input type="number" min={1} max={512} value={lookback} onChange={(e) => setLookback(Math.max(1, Math.min(512, Math.round(Number(e.target.value) || 1))))} />
                    </Field>
                    {run ? (
                      <div className="mt-2 grid gap-1.5 text-xs">
                        <p className="flex flex-wrap items-center gap-2">
                          <Badge variant={run.ok ? 'success' : 'danger'}>{run.ok ? `ran ${run.daysRun} days` : run.error?.kind ?? 'failed'}</Badge>
                          {run.python ? <span className="font-data text-[11px] text-lo">Python {run.python}{run.numpy ? ` · NumPy ${run.numpy}` : ''}</span> : null}
                          {run.meanMs != null ? <span className="font-data text-[11px] text-lo">{run.meanMs.toFixed(2)} ms a day (at most {run.maxMs?.toFixed(2)})</span> : null}
                        </p>
                        {run.error ? (
                          <button type="button" className="text-left text-danger-ink underline-offset-2 hover:underline" disabled={!run.error.line} onClick={() => run.error?.line && goTo(run.error.line)}>
                            {run.error.day != null ? `Day ${run.error.day + 1}: ` : ''}
                            {run.error.message}
                            {run.error.line ? ` (line ${run.error.line})` : ''}
                          </button>
                        ) : null}
                        {run.error && (run.error.kind === 'numpy' || run.error.kind === 'python') ? (
                          <span className="flex flex-wrap items-center gap-2">
                            <Button size="sm" variant="accent" loading={settingUp} onClick={setUpNumpy} title="Makes a Python environment for Pitwall in its data folder and installs NumPy there; your system's Python is not changed">
                              Set up NumPy for Pitwall
                            </Button>
                            <span className="text-[11px] text-lo">Needs Python 3 on this computer; NumPy is downloaded once from PyPI.</span>
                          </span>
                        ) : null}
                        {run.warnings.map((w) => <p key={w} className="text-gold-ink">{w}</p>)}
                      </div>
                    ) : null}
                  </Card>
                  <Card className="p-3">
                    <p className="font-body text-[11px] font-semibold uppercase tracking-widest text-hi">From a Fast Expression</p>
                    <p className="mb-2 text-[11px] text-lo">The operator kit compiles 102 operators (statements, stateful ones, field preparation); the AI Engineer for the rest</p>
                    <TranslatePanel
                      editable
                      useLabel="Put it in the editor"
                      settings={settings}
                      onUse={(code, lb) => {
                        setSource(code);
                        setLookback(lb);
                      }}
                    />
                  </Card>
                  <p className="px-1 text-[11px] text-lo">In BRAIN: language Python, NaN handling on, lookback {lookback}{py ? `, ${settingsSummary(py)}` : ''}. BRAIN does not run Python alphas in GLB.</p>
                </aside>
              ) : null}
            </div>
            <StepNav onBack={() => setStep(batchItems.length ? 'batch' : drafts.length ? 'drafts' : 'fields')} />
          </div>
        ) : null}
      </Stepper>
      {!scopeOpen ? (
        <div hidden>
          <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
        </div>
      ) : null}
      <Drawer open={scopeOpen} title="Scope" subtitle="Where the fields come from: region, delay and universe" onClose={() => setScopeOpen(false)}>
        <SettingsPanel value={settings} onChange={setSettings} alphaType="REGULAR" />
      </Drawer>
    </>
  );
}
