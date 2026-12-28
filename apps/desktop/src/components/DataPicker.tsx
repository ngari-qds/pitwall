import { useEffect, useMemo, useRef, useState } from 'react';
import { Badge, Button, Checkbox, Input, NativeSelect, cn } from '@pitwall/ui';
import { api, errorMessage, type CatalogScope, type DataChoice, type DatasetCard, type FieldRules, type ScopeDataset, type ScopeField, type ScopeStatus } from '../ipc';
import { useRemembered } from '../lib/useRemembered';

export const ANY_DATA: DataChoice = { categories: [], datasets: [], fields: [], datasetGroups: false };

export const NO_RULES: FieldRules = { prefixes: [], excludePrefixes: [], contains: [], excludes: [], kinds: [], meanings: [], maxUsers: null, minAlphas: null, maxAlphas: null, minCoverage: null, minValueScore: null, underutilizedDatasets: false, underutilizedFields: false };

/** Pitwall's readings of what a field is (the same words the compiler's semantics use). */
export const MEANINGS = ['price', 'size or amount', 'ratio', 'score', 'count', 'change or return', 'yes/no flag', 'date or time', 'level'];

export const rulesEmpty = (r?: FieldRules | null) => !r || (Object.keys(NO_RULES) as (keyof FieldRules)[]).every((k) => (Array.isArray(r[k]) ? !(r[k] as string[]).length : r[k] == null || r[k] === false));

/** The rules in a few words. */
export function rulesSummary(r?: FieldRules | null): string {
  if (!r || rulesEmpty(r)) return '';
  const parts = [
    r.underutilizedDatasets ? 'BRAIN underutilized datasets' : null,
    r.underutilizedFields ? 'BRAIN underutilized fields' : null,
    r.prefixes.length ? `starting ${r.prefixes.join('/')}` : null,
    r.excludePrefixes.length ? `not starting ${r.excludePrefixes.join('/')}` : null,
    r.contains.length ? `with ${r.contains.join('/')}` : null,
    r.excludes.length ? `without ${r.excludes.join('/')}` : null,
    r.kinds.length ? r.kinds.join('/').toLowerCase() : null,
    r.meanings.length ? r.meanings.join('/') : null,
    r.maxUsers != null ? `≤ ${r.maxUsers} users` : null,
    r.minAlphas != null ? `≥ ${r.minAlphas} alphas` : null,
    r.maxAlphas != null ? `≤ ${r.maxAlphas} alphas` : null,
    r.minCoverage != null ? `coverage ≥ ${Math.round(r.minCoverage * 100)}%` : null,
    r.minValueScore != null ? `value ≥ ${r.minValueScore}` : null,
  ];
  return parts.filter(Boolean).join(', ');
}

/** Whether a field passes the rules (the same test the generator runs). */
export function rulesAllow(r: FieldRules, f: ScopeField): boolean {
  if ((r.underutilizedDatasets && f.datasetUnderutilized !== true) || (r.underutilizedFields && f.underutilized !== true)) return false;
  const low = (v: string[]) => v.map((x) => x.trim().toLowerCase()).filter(Boolean);
  const id = f.id.toLowerCase();
  const text = `${id} ${(f.description ?? '').toLowerCase()}`;
  const pre = low(r.prefixes);
  if (pre.length && !pre.some((p) => id.startsWith(p))) return false;
  if (low(r.excludePrefixes).some((p) => id.startsWith(p))) return false;
  const has = low(r.contains);
  if (has.length && !has.some((w) => text.includes(w))) return false;
  if (low(r.excludes).some((w) => text.includes(w))) return false;
  if (r.kinds.length && !r.kinds.some((k) => k.toUpperCase() === f.kind.toUpperCase())) return false;
  if (r.meanings.length && !r.meanings.includes(f.meaning)) return false;
  if (r.maxUsers != null && f.userCount != null && f.userCount > r.maxUsers) return false;
  if (r.minAlphas != null && (f.alphaCount ?? 0) < r.minAlphas) return false;
  if (r.maxAlphas != null && f.alphaCount != null && f.alphaCount > r.maxAlphas) return false;
  if (r.minCoverage != null && (f.coverage ?? 1) < r.minCoverage) return false;
  if (r.minValueScore != null && (f.valueScore == null || f.valueScore < r.minValueScore)) return false;
  return true;
}

/** One line describing a data choice. */
export function dataSummary(c: DataChoice): string {
  const rules = rulesSummary(c.rules);
  if (!c.categories.length && !c.datasets.length && !c.fields.length) return `${rules ? `fields ${rules}` : 'any data in the scope'}${c.datasetGroups ? ' · datasets’ own groups too' : ''}`;
  const parts = [
    c.categories.length ? c.categories.join(', ') : null,
    c.datasets.length ? `${c.datasets.length} dataset${c.datasets.length === 1 ? '' : 's'}` : null,
    c.fields.length ? `${c.fields.length} field${c.fields.length === 1 ? '' : 's'}` : null,
    rules ? `fields ${rules}` : null,
    c.datasetGroups ? 'datasets’ own groups too' : null,
  ];
  return parts.filter(Boolean).join(' · ');
}

const words = (text: string) => [...new Set(text.split(/[\s,]+/).map((x) => x.trim()).filter(Boolean))];
const optNum = (text: string, scale = 1): number | null => {
  const t = text.trim();
  if (!t) return null;
  const n = Number(t);
  return Number.isFinite(n) && n >= 0 ? n / scale : null;
};

/**
 * Fields picked by what they are: the start of their id (or not), words in their id or
 * description (or not), type, meaning, how many researchers and alphas use them, and coverage.
 * Kept as rules they hold in every scope the work goes to; `matching` (when the scope's fields are
 * known) counts the fields they keep now.
 */
export function FieldRulesEditor({ value, onChange, matching }: { value: FieldRules; onChange: (r: FieldRules) => void; matching?: { kept: number; of: number } | null }) {
  const set = (patch: Partial<FieldRules>) => onChange({ ...value, ...patch });
  const toggle = (list: string[], x: string) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x]);
  const chip = (on: boolean) => cn('ah-focus-ring border px-1.5 py-0.5 text-[11px]', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi');
  const text = (label: string, key: 'prefixes' | 'excludePrefixes' | 'contains' | 'excludes', placeholder: string) => (
    <label className="grid gap-0.5 text-[11px] text-lo">
      {label}
      <input
        key={value[key].join(',')}
        className="ah-focus-ring w-full border border-border bg-s1 px-2 py-1 font-data text-xs text-hi"
        defaultValue={value[key].join(', ')}
        placeholder={placeholder}
        onBlur={(e) => set({ [key]: words(e.target.value) } as Partial<FieldRules>)}
        onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
        aria-label={label}
      />
    </label>
  );
  const num = (label: string, key: 'maxUsers' | 'minAlphas' | 'maxAlphas' | 'minCoverage' | 'minValueScore', placeholder: string, scale = 1) => (
    <label className="grid gap-0.5 text-[11px] text-lo">
      {label}
      <input
        key={String(value[key])}
        className="ah-focus-ring w-full border border-border bg-s1 px-2 py-1 font-data text-xs text-hi"
        inputMode="decimal"
        defaultValue={value[key] == null ? '' : String(Math.round((value[key] as number) * scale * 100) / 100)}
        placeholder={placeholder}
        onBlur={(e) => {
          const n = optNum(e.target.value, scale);
          // Counts are whole numbers (BRAIN's); coverage is a share.
          set({ [key]: n == null ? null : key === 'minCoverage' ? Math.min(1, n) : key === 'minValueScore' ? n : Math.round(n) } as Partial<FieldRules>);
        }}
        onKeyDown={(e) => e.key === 'Enter' && (e.target as HTMLInputElement).blur()}
        aria-label={label}
      />
    </label>
  );
  return (
    <div className="grid gap-2">
      <div className="grid gap-2 sm:grid-cols-2">
        {text('Id starts with', 'prefixes', 'anl4_, fnd6_ (any of them)')}
        {text('Id does not start with', 'excludePrefixes', 'pv13_, news_')}
        {text('Id or description has', 'contains', 'eps, revision')}
        {text('Id or description has not', 'excludes', 'flag, date')}
      </div>
      <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Types">
        <span className="w-16 text-[10px] text-lo">type</span>
        {['MATRIX', 'VECTOR'].map((k) => (
          <button key={k} type="button" aria-pressed={value.kinds.includes(k)} className={chip(value.kinds.includes(k))} onClick={() => set({ kinds: toggle(value.kinds, k) })}>
            {k.toLowerCase()}
          </button>
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Meanings">
        <span className="w-16 text-[10px] text-lo">meaning</span>
        {MEANINGS.map((m) => (
          <button key={m} type="button" aria-pressed={value.meanings.includes(m)} className={chip(value.meanings.includes(m))} onClick={() => set({ meanings: toggle(value.meanings, m) })}>
            {m}
          </button>
        ))}
      </div>
      <div className="grid grid-cols-2 gap-2 sm:grid-cols-3 xl:grid-cols-5">
        {num('At most users', 'maxUsers', 'any')}
        {num('At least alphas', 'minAlphas', 'any')}
        {num('At most alphas', 'maxAlphas', 'any')}
        {num('Coverage at least %', 'minCoverage', 'any', 100)}
        {num('Dataset value at least', 'minValueScore', 'any')}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px]">
        <span className={cn(matching && matching.kept === 0 ? 'text-danger-ink' : 'text-lo')}>
          {rulesEmpty(value) ? 'No rule: every field the categories and datasets allow.' : matching ? `${matching.kept} of ${matching.of} fields here pass: ${rulesSummary(value)}` : rulesSummary(value)}
        </span>
        {!rulesEmpty(value) ? (
          <button type="button" className="underline" onClick={() => onChange(NO_RULES)}>
            clear the rules
          </button>
        ) : null}
      </div>
    </div>
  );
}

const pct = (v: number | null) => (v === null ? '—' : `${Math.round(v * 100)}%`);

/**
 * A sample of a dataset's data fields: the best covered first, taken in turn from each kind of
 * meaning (prices, amounts, scores…) so the sample is varied; less crowded first among equals.
 */
export function sampleFields(fields: ScopeField[], n: number): string[] {
  const data = fields.filter((f) => f.kind.toUpperCase() !== 'GROUP');
  if (n <= 0 || data.length <= n) return data.map((f) => f.id);
  const by = new Map<string, ScopeField[]>();
  for (const f of [...data].sort((a, b) => (b.coverage ?? 0) - (a.coverage ?? 0) || (a.userCount ?? 0) - (b.userCount ?? 0) || a.id.localeCompare(b.id))) {
    by.set(f.meaning, [...(by.get(f.meaning) ?? []), f]);
  }
  const queues = [...by.values()];
  const out: string[] = [];
  for (let i = 0; out.length < n; i++) {
    const q = queues[i % queues.length];
    const f = q.shift();
    if (f) out.push(f.id);
    if (queues.every((x) => !x.length)) break;
  }
  return out;
}

/**
 * The data a simulation may use, chosen in three narrowing steps: data categories, then datasets
 * of those categories, then (optionally) single fields of those datasets. Nothing chosen at a step
 * means everything at that step. Group fields other than the common ones (industry, subindustry,
 * sector, market, country…) are used only when you tick them in.
 */
export function DataPicker({ scope, value, onChange }: { scope: CatalogScope | null; value: DataChoice; onChange: (c: DataChoice) => void }) {
  const [datasets, setDatasets] = useState<ScopeDataset[] | null>(null);
  const [fields, setFields] = useState<ScopeField[] | null>(null);
  const [query, setQuery] = useState('');
  const [datasetQuery, setDatasetQuery] = useState('');
  const [datasetPage, setDatasetPage] = useState(0);
  const [fieldPage, setFieldPage] = useState(0);
  const selectedKinds = value.rules?.kinds ?? [];
  // Choosing a dataset ticks a sample of its fields (0: all of them, none ticked).
  const [perDataset, setPerDataset] = useRemembered('data.fieldsPerDataset', 20);
  const key = scope ? `${scope.instrumentType}|${scope.region}|${scope.delay}|${scope.universe}` : '';
  const latest = useRef({ key, value, onChange });
  const pendingSamples = useRef(new Map<string, symbol>());
  const sampledByDataset = useRef(new Map<string, string[]>());
  const loadedByDataset = useRef(new Map<string, ScopeField[]>());
  latest.current = { key, value, onChange };

  useEffect(() => {
    let current = true;
    setDatasets(null);
    setFields(null);
    setDatasetPage(0);
    setFieldPage(0);
    loadedByDataset.current.clear();
    if (!scope) return;
    api.scopeDatasets(scope).then((rows) => { if (current) setDatasets(rows); }, () => { if (current) setDatasets([]); });
    return () => { current = false; pendingSamples.current.clear(); sampledByDataset.current.clear(); };
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps

  const shownDatasets = useMemo(() => (datasets ?? []).filter((d) =>
    (!value.rules?.underutilizedDatasets || d.underutilized === true) &&
    (!value.categories.length || value.categories.includes(d.category ?? 'other'))), [datasets, value.categories, value.rules?.underutilizedDatasets]);
  const fieldSource = useMemo(() => {
    const chosen = new Set(value.datasets);
    return shownDatasets.filter((d) => !chosen.size || chosen.has(d.id)).map((d) => d.id);
  }, [shownDatasets, value.datasets]);
  const fieldKey = fieldSource.join(',');
  useEffect(() => {
    if (!scope || !datasets) return;
    if (!fieldSource.length) {
      setFields([]);
      return;
    }
    let current = true;
    setFieldPage(0);
    const missing = fieldSource.filter((id) => !loadedByDataset.current.has(id));
    const show = () => setFields(fieldSource.flatMap((id) => loadedByDataset.current.get(id) ?? []));
    if (!missing.length) {
      show();
      return;
    }
    api.scopeFields(scope, missing).then((rows) => {
      if (latest.current.key !== key) return;
      for (const id of missing) loadedByDataset.current.set(id, []);
      for (const field of rows) {
        if (field.datasetId != null) loadedByDataset.current.get(field.datasetId)?.push(field);
      }
      if (current) show();
    }, () => { if (current) show(); });
    return () => { current = false; };
  }, [key, fieldKey, datasets]); // eslint-disable-line react-hooks/exhaustive-deps

  /** A dataset in or out; in, a sample of its fields is ticked with it; out, its fields go too. */
  async function toggleDataset(id: string) {
    const previous = latest.current.value;
    const commit = (next: DataChoice) => {
      latest.current.value = next;
      latest.current.onChange(next);
    };
    if (previous.datasets.includes(id)) {
      pendingSamples.current.delete(id);
      const mine = new Set([...(sampledByDataset.current.get(id) ?? []), ...(loadedByDataset.current.get(id) ?? []).map((f) => f.id)]);
      sampledByDataset.current.delete(id);
      const keep = previous.datasets.filter((x) => x !== id);
      commit({ ...previous, datasets: keep, fields: keep.length ? previous.fields.filter((f) => !mine.has(f)) : [] });
      return;
    }
    // The first dataset picked: fields picked so far belonged to "any dataset" and are dropped.
    const kept = previous.datasets.length ? previous.fields : [];
    commit({ ...previous, datasets: [...previous.datasets, id], fields: kept });
    if (!scope || perDataset <= 0) return;
    const request = Symbol(id);
    pendingSamples.current.set(id, request);
    try {
      const own = loadedByDataset.current.get(id) ?? await api.scopeFields(scope, [id]);
      const next = latest.current;
      if (pendingSamples.current.get(id) !== request || next.key !== key || !next.value.datasets.includes(id)) return;
      loadedByDataset.current.set(id, own);
      const eligible = own.filter((field) => rulesAllow(next.value.rules ?? NO_RULES, field));
      const sample = sampleFields(eligible, perDataset);
      sampledByDataset.current.set(id, sample);
      commit({ ...next.value, fields: [...new Set([...next.value.fields, ...sample])] });
    } catch {
      // The dataset choice already succeeded. A field refresh or manual sample can be retried.
    } finally {
      if (pendingSamples.current.get(id) === request) pendingSamples.current.delete(id);
    }
  }

  if (!scope) return <p className="text-sm text-lo">Choose the scope first: the data depends on region, delay and universe.</p>;
  if (!datasets) return <p className="text-sm text-lo">Loading the scope’s datasets…</p>;
  if (!datasets.length) return <p className="text-sm text-md">No datasets stored for this scope yet. Sync its catalog on the Data screen first.</p>;

  const categories = [...new Set(datasets.map((d) => d.category ?? 'other'))].sort();
  const toggle = (list: string[], x: string) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x]);
  const allowedDatasets = new Set(fieldSource);
  const loadedFields = (fields ?? []).filter((field) => field.datasetId != null && allowedDatasets.has(field.datasetId));
  const dataFields = loadedFields.filter((f) => f.kind.toUpperCase() !== 'GROUP');
  const groupFields = loadedFields.filter((f) => f.kind.toUpperCase() === 'GROUP');
  const q = query.trim().toLowerCase();
  const shownFields = dataFields.filter((f) => rulesAllow(value.rules ?? NO_RULES, f) && (!q || f.id.toLowerCase().includes(q) || f.meaning.includes(q) || (f.description ?? '').toLowerCase().includes(q)));
  const ds = datasetQuery.trim().toLowerCase();
  const matchingDatasets = shownDatasets.filter((d) => !ds || `${d.id} ${d.name ?? ''}`.toLowerCase().includes(ds));
  const datasetsPage = Math.min(datasetPage, Math.max(0, Math.ceil(matchingDatasets.length / 6) - 1));
  const fieldsPage = Math.min(fieldPage, Math.max(0, Math.ceil(shownFields.length / 8) - 1));
  const meanings = dataFields.reduce<Record<string, number>>((m, f) => ({ ...m, [f.meaning]: (m[f.meaning] ?? 0) + 1 }), {});
  const passing = dataFields.filter((f) => rulesAllow(value.rules ?? NO_RULES, f)).length;

  return (
    <div className="grid min-w-0 gap-5">
      <section className="grid gap-2">
        <h3 className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">1 · Categories {value.categories.length ? '' : '(none picked: all)'}</h3>
        <div className="flex flex-wrap gap-1.5">
          {categories.map((c) => {
            const on = value.categories.includes(c);
            const n = datasets.filter((d) => (d.category ?? 'other') === c).length;
            return (
              <button
                key={c}
                type="button"
                aria-pressed={on}
                onClick={() => { setDatasetPage(0); onChange({ ...value, categories: toggle(value.categories, c), datasets: [], fields: [] }); }}
                className={cn('ah-focus-ring border px-2 py-1 text-xs', on ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}
              >
                {c} <span className="text-lo">{n}</span>
              </button>
            );
          })}
        </div>
        <Input value={datasetQuery} onChange={(event) => { setDatasetQuery(event.target.value); setDatasetPage(0); }}
          placeholder="Search datasets in this scope" aria-label="Search datasets in this scope" />
      </section>

      <section className="grid gap-2">
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
          <h3 className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">2 · Datasets {value.datasets.length ? `(${value.datasets.length} picked)` : '(none picked: all shown)'}</h3>
          <Checkbox className="min-h-0 gap-1.5 text-xs" label="Underutilized datasets" checked={value.rules?.underutilizedDatasets ?? false}
            onChange={(event) => {
              const checked = event.target.checked;
              onChange({ ...value, datasets: checked ? value.datasets.filter((id) => datasets.some((d) => d.id === id && d.underutilized === true)) : value.datasets,
                fields: checked ? value.fields.filter((id) => fields?.some((f) => f.id === id && f.datasetUnderutilized === true)) : value.fields,
                rules: { ...NO_RULES, ...value.rules, underutilizedDatasets: checked } });
            }} />
          <label className="flex items-center gap-1.5 text-[11px] text-lo" title="Picking a dataset ticks this many of its fields: the best covered, varied by meaning. 0: tick none and use them all.">
            Fields per dataset
            <Input type="number" min={0} max={500} value={perDataset} onChange={(e) => setPerDataset(Math.max(0, Math.min(500, Math.round(Number(e.target.value) || 0))))} className="h-7 w-16 py-0 text-xs" aria-label="Fields per dataset" />
          </label>
        </div>
        {value.datasets.some((d) => !datasets.some((x) => x.id === d)) ? (
          <p className="text-[11px] text-gold-ink">
            {value.datasets.filter((d) => !datasets.some((x) => x.id === d)).join(', ')} {value.datasets.filter((d) => !datasets.some((x) => x.id === d)).length === 1 ? 'is' : 'are'} not in this scope (chosen for another one).{' '}
            <button type="button" className="underline" onClick={() => onChange({ ...value, datasets: value.datasets.filter((d) => datasets.some((x) => x.id === d)), fields: value.fields.filter((f) => (fields ?? []).some((x) => x.id === f)) })}>
              Drop {value.datasets.filter((d) => !datasets.some((x) => x.id === d)).length === 1 ? 'it' : 'them'}
            </button>
          </p>
        ) : null}
        <ul className="grid gap-1">
          {matchingDatasets.slice(datasetsPage * 6, (datasetsPage + 1) * 6).map((d) => (
            <li key={d.id} className={cn('flex min-w-0 items-center gap-2 border px-2 py-1', value.datasets.includes(d.id) ? 'border-accent/50' : 'border-border')}>
              <Checkbox className="min-h-0" label="" aria-label={`Use ${d.id}`} checked={value.datasets.includes(d.id)} onChange={() => void toggleDataset(d.id)} />
              <span className="min-w-0 flex-1 truncate font-data text-xs text-hi" title={d.name ?? d.id}>
                {d.id}
                {d.name && d.name !== d.id ? <span className="font-body text-lo"> · {d.name}</span> : null}
              </span>
              <span className="shrink-0 font-data text-[10px] text-lo">
                {d.fieldCount ?? '?'} fields · cov {pct(d.coverage)} · {d.userCount ?? '?'} users{d.valueScore != null ? ` · value ${d.valueScore.toFixed(1)}` : ''}{d.pyramidMultiplier ? ` · ×${d.pyramidMultiplier}` : ''}
              </span>
            </li>
          ))}
        </ul>
        {!matchingDatasets.length ? <p className="text-xs text-lo">No datasets match this category and search.</p> : null}
        {value.rules?.underutilizedDatasets && !datasets.some((d) => d.underutilized != null) ? <p className="text-xs text-gold-ink">Sync this scope’s datasets from BRAIN to load its Underutilized labels.</p> : null}
        <PickerPages label="Datasets" page={datasetsPage} size={6} count={matchingDatasets.length} onPage={setDatasetPage} />
      </section>

      <section className="grid gap-2">
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
          <h3 className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">3 · Fields {value.fields.length ? `(${value.fields.length} picked)` : `(none picked: all ${dataFields.length})`}</h3>
          <span className="flex items-center gap-3">
            {value.datasets.length && perDataset > 0 && fields?.length ? (
              <button
                type="button"
                className="text-[11px] underline"
                onClick={() => onChange({ ...value, fields: value.datasets.flatMap((d) => sampleFields(dataFields.filter((f) => f.datasetId === d && rulesAllow(value.rules ?? NO_RULES, f)), perDataset)) })}
                title={`Tick ${perDataset} fields of each chosen dataset again`}
              >
                sample {perDataset} per dataset
              </button>
            ) : null}
            {value.fields.length ? (
              <button type="button" className="text-[11px] underline" onClick={() => onChange({ ...value, fields: [] })}>
                use all again
              </button>
            ) : null}
          </span>
        </div>
        {Object.keys(meanings).length ? (
          <p className="flex flex-wrap gap-1">
            {Object.entries(meanings).map(([m, n]) => (
              <Badge key={m} variant="neutral">
                {n} {m}
              </Badge>
            ))}
          </p>
        ) : null}
        <div className="grid grid-cols-[minmax(0,1fr)_8rem] gap-2">
          <Input className="text-xs" value={query} onChange={(e) => { setQuery(e.target.value); setFieldPage(0); }} placeholder="Field ID, meaning or description" aria-label="Filter fields" />
          <NativeSelect aria-label="Field type" value={selectedKinds.length === 1 ? selectedKinds[0] : ''} onChange={(e) => {
            setFieldPage(0);
            const rules = { ...(value.rules ?? NO_RULES), kinds: e.target.value ? [e.target.value] : [] };
            onChange({ ...value, rules: rulesEmpty(rules) ? undefined : rules });
          }}>
            <option value="">All types</option><option value="MATRIX">Matrix</option><option value="VECTOR">Vector</option>
          </NativeSelect>
        </div>
        <Checkbox className="min-h-0 gap-1.5 text-xs" label="Underutilized fields" checked={value.rules?.underutilizedFields ?? false}
          onChange={(event) => {
            const checked = event.target.checked;
            setFieldPage(0);
            onChange({ ...value, fields: checked ? value.fields.filter((id) => dataFields.some((f) => f.id === id && f.underutilized === true)) : value.fields,
              rules: { ...NO_RULES, ...value.rules, underutilizedFields: checked } });
          }} />
        {value.rules?.underutilizedFields && fields && !dataFields.some((f) => f.underutilized != null) ? <p className="text-xs text-gold-ink">Fetch fields for this exact scope from BRAIN to load its Underutilized labels.</p> : null}
        <ul className="grid gap-1">
          {fields === null ? <li className="text-xs text-lo">Loading fields…</li> : null}
          {shownFields.slice(fieldsPage * 8, (fieldsPage + 1) * 8).map((f) => (
            <li key={f.id} className={cn('flex min-w-0 items-center gap-2 border px-2 py-1', value.fields.includes(f.id) ? 'border-accent/50' : 'border-border')}>
              <Checkbox className="min-h-0" label="" aria-label={`Use ${f.id}`} checked={value.fields.includes(f.id)} onChange={() => onChange({ ...value, fields: toggle(value.fields, f.id) })} />
              <span className="min-w-0 flex-1 truncate font-data text-xs text-hi" title={f.description ?? f.id}>
                {f.id}
              </span>
              <Badge variant={f.meaning === 'date or time' ? 'gold' : 'neutral'}>{f.meaning}</Badge>
              {f.kind.toUpperCase() === 'VECTOR' ? <Badge variant="accent">vector → {f.reducer}</Badge> : null}
              <span className="shrink-0 font-data text-[10px] text-lo">{f.category ? `${f.category} · ` : ''}cov {pct(f.coverage)}{f.valueScore != null ? ` · value ${f.valueScore.toFixed(1)}` : ''}</span>
            </li>
          ))}
        </ul>
        <PickerPages label="Fields" page={fieldsPage} size={8} count={shownFields.length} onPage={setFieldPage} />
      </section>

      <section className="grid gap-2 border-t border-border pt-3">
        <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
          <h3 className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">4 · Or pick fields by rule {value.fields.length ? '(fields ticked above win)' : ''}</h3>
          {!rulesEmpty(value.rules) && dataFields.length ? (
            <span className="flex items-center gap-3">
              <button type="button" className="text-[11px] underline" title="Tick exactly the fields the rules keep here" onClick={() => onChange({ ...value, fields: dataFields.filter((f) => rulesAllow(value.rules ?? NO_RULES, f)).map((f) => f.id) })}>
                tick the {passing} that pass
              </button>
              {value.fields.length ? (
                <button type="button" className="text-[11px] underline" title="Untick the ticked fields the rules leave out" onClick={() => onChange({ ...value, fields: value.fields.filter((id) => { const f = dataFields.find((x) => x.id === id); return !f || rulesAllow(value.rules ?? NO_RULES, f); }) })}>
                  untick those that fail
                </button>
              ) : null}
            </span>
          ) : null}
        </div>
        <FieldRulesEditor value={value.rules ?? NO_RULES} onChange={(r) => onChange({ ...value, rules: rulesEmpty(r) ? undefined : r })} matching={fields ? { kept: passing, of: dataFields.length } : null} />
      </section>

      <section className="grid gap-1 border-t border-border pt-3">
        <Checkbox
          label={`Also use the datasets’ own group fields${groupFields.length ? ` (${groupFields.length}: ${groupFields.slice(0, 4).map((g) => g.id).join(', ')}${groupFields.length > 4 ? '…' : ''})` : ''}`}
          checked={value.datasetGroups}
          onChange={(e) => onChange({ ...value, datasetGroups: e.target.checked })}
        />
        <p className="text-[11px] text-lo">Off: only the common groups (industry, subindustry, sector, and market or country where BRAIN neutralizes by them).</p>
      </section>
    </div>
  );
}

function PickerPages({ label, page, size, count, onPage }: { label: string; page: number; size: number; count: number; onPage: (page: number) => void }) {
  if (count <= size) return null;
  return <div className="flex items-center justify-end gap-2 text-xs text-lo" aria-label={`${label} pages`}>
    <Button size="sm" variant="ghost" disabled={page === 0} onClick={() => onPage(page - 1)}>Previous</Button>
    <span>{page * size + 1}–{Math.min(count, (page + 1) * size)} of {count}</span>
    <Button size="sm" variant="ghost" disabled={(page + 1) * size >= count} onClick={() => onPage(page + 1)}>Next</Button>
  </div>;
}

/**
 * The same choice across every scope, for work that picks its own scopes (the autopilot):
 * categories, then datasets of those categories (each listed with the regions that offer it), and
 * optionally field ids. Nothing chosen at a step means everything at that step.
 */
export function AnyScopeDataPicker({ value, onChange, regions = [], onRegionsChange }: {
  value: DataChoice;
  onChange: (c: DataChoice) => void;
  regions?: string[];
  onRegionsChange?: (regions: string[]) => void;
}) {
  const [cards, setCards] = useState<DatasetCard[] | null>(null);
  const [query, setQuery] = useState('');
  const [browseId, setBrowseId] = useState<string | null>(null);
  useEffect(() => {
    api
      .datasetsOverview()
      .then(setCards)
      .catch(() => setCards([]));
  }, []);
  if (!cards) return <p className="text-sm text-lo">Loading the catalog…</p>;
  if (!cards.length) return <p className="text-sm text-md">No datasets stored yet. Sync the catalog on the Data screen first.</p>;
  const toggle = (list: string[], x: string) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x]);
  const availableRegions = [...new Set([...cards.flatMap((d) => d.regions), ...regions])].sort();
  const scoped = cards.filter((d) => value.rules?.underutilizedDatasets
    ? d.underutilizedRegions?.some((region) => !regions.length || regions.includes(region))
    : !regions.length || d.regions.some((region) => regions.includes(region)));
  const categories = [...new Set([...scoped.map((d) => d.category ?? 'other'), ...value.categories])].sort();
  const term = query.trim().toLowerCase();
  const shown = scoped.filter((d) =>
    (!value.categories.length || value.categories.includes(d.category ?? 'other')) &&
    (!term || `${d.id} ${d.name ?? ''}`.toLowerCase().includes(term)),
  );
  const outOfScope = value.datasets.filter((id) => !scoped.some((d) => d.id === id));
  return (
    <div className="grid min-w-0 gap-4">
      {onRegionsChange ? <fieldset className="flex flex-wrap gap-1.5">
        <legend className="mb-1 text-xs font-semibold text-md">Catalog regions</legend>
        <Button size="sm" variant={!regions.length ? 'accent' : 'outline'} aria-pressed={!regions.length} onClick={() => onRegionsChange([])}>All</Button>
        {availableRegions.map((region) => <Button key={region} size="sm" variant={regions.includes(region) ? 'accent' : 'outline'} aria-pressed={regions.includes(region)} onClick={() => onRegionsChange(toggle(regions, region))}>{region}</Button>)}
      </fieldset> : null}
      <section className="grid gap-2">
        <h3 className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">1 · Categories {value.categories.length ? '' : '(none picked: all)'}</h3>
        <div className="flex flex-wrap gap-1.5">
          {categories.map((c) => (
            <button key={c} type="button" aria-pressed={value.categories.includes(c)} onClick={() => onChange({ ...value, categories: toggle(value.categories, c), datasets: [], fields: [] })} className={cn('ah-focus-ring border px-2 py-1 text-xs', value.categories.includes(c) ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-md hover:border-border-hi')}>
              {c}
            </button>
          ))}
        </div>
      </section>
      <section className="grid gap-2">
        <h3 className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">2 · Datasets {value.datasets.length ? `(${value.datasets.length} picked)` : '(none picked: all shown)'}</h3>
        <Checkbox className="min-h-0 gap-1.5 text-xs" label="Underutilized datasets" checked={value.rules?.underutilizedDatasets ?? false}
          onChange={(event) => {
            const checked = event.target.checked;
            onChange({ ...value, datasets: checked ? value.datasets.filter((id) => cards.some((d) => d.id === id && d.underutilizedRegions?.some((region) => !regions.length || regions.includes(region)))) : value.datasets,
              rules: { ...NO_RULES, ...value.rules, underutilizedDatasets: checked } });
          }} />
        <Input value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Search matching datasets" aria-label="Search matching datasets" />
        {outOfScope.length ? <p className="text-xs text-gold-ink">{outOfScope.length} selected outside these regions. <button type="button" className="underline" onClick={() => onChange({ ...value, datasets: value.datasets.filter((id) => !outOfScope.includes(id)) })}>Clear those datasets</button></p> : null}
        {!shown.length ? <p className="text-xs text-lo">No cached datasets match these regions, categories, and search.</p> : null}
        <ul className="grid max-h-64 gap-1 overflow-y-auto pr-1">
          {shown.map((d) => (
            <li key={d.id} className={cn('flex min-w-0 items-center gap-2 border px-2 py-1', value.datasets.includes(d.id) ? 'border-accent/50' : 'border-border')}>
              <Checkbox className="min-h-0" label="" aria-label={`Use ${d.id}`} checked={value.datasets.includes(d.id)} onChange={() => onChange({ ...value, datasets: toggle(value.datasets, d.id) })} />
              <span className="min-w-0 flex-1 truncate font-data text-xs text-hi" title={d.name ?? d.id}>
                {d.id}
                {d.name && d.name !== d.id ? <span className="font-body text-lo"> · {d.name}</span> : null}
              </span>
              <span className="shrink-0 font-data text-[10px] text-lo">
                {d.fields} fields · {d.regions.join(' ')}
              </span>
              <Button size="sm" variant="ghost" aria-label={`Browse fields for ${d.id}`} aria-expanded={browseId === d.id}
                onClick={() => setBrowseId(browseId === d.id ? null : d.id)}>Fields</Button>
            </li>
          ))}
        </ul>
      </section>
      {browseId && shown.some((dataset) => dataset.id === browseId) ? <CatalogFieldBrowser key={browseId} dataset={browseId}
        regions={cards.find((d) => d.id === browseId)!.regions.filter((region) => !regions.length || regions.includes(region))}
        value={value} onChange={onChange} /> : null}
      <label className="grid gap-1">
        <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">3 · Only these field ids (optional)</span>
        <Input preserveDraft className="font-data text-xs" value={value.fields.join(', ')} onChange={(e) => onChange({ ...value, fields: e.target.value.split(',').map((x) => x.trim()).filter(Boolean) })} placeholder="empty: any field of the datasets" />
      </label>
      <Checkbox className="min-h-0 gap-1.5 text-xs" label="Underutilized fields in every scope" checked={value.rules?.underutilizedFields ?? false}
        onChange={(event) => onChange({ ...value, rules: { ...NO_RULES, ...value.rules, underutilizedFields: event.target.checked } })} />
      <section className="grid gap-2">
        <span className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">4 · Or fields by rule, in every scope</span>
        <FieldRulesEditor value={value.rules ?? NO_RULES} onChange={(r) => onChange({ ...value, rules: rulesEmpty(r) ? undefined : r })} />
      </section>
      <Checkbox label="Also use the datasets’ own group fields" checked={value.datasetGroups} onChange={(e) => onChange({ ...value, datasetGroups: e.target.checked })} />
    </div>
  );
}

function CatalogFieldBrowser({ dataset, regions, value, onChange }: {
  dataset: string; regions: string[]; value: DataChoice; onChange: (value: DataChoice) => void;
}) {
  const [scopes, setScopes] = useState<ScopeStatus[] | null>(null);
  const [scopeLabel, setScopeLabel] = useState('');
  const [loaded, setLoaded] = useState<{ label: string; fields: ScopeField[] } | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [revision, setRevision] = useState(0);
  const [problem, setProblem] = useState('');
  const [type, setType] = useState('');
  const [query, setQuery] = useState('');
  const [offset, setOffset] = useState(0);
  useEffect(() => {
    let current = true;
    api.dataOverview().then(
      (next) => { if (current) setScopes(next.scopes); },
      (error) => { if (current) setProblem(errorMessage(error)); },
    );
    return () => { current = false; };
  }, []);

  const matching = (scopes ?? []).filter((entry) => entry.datasets > 0 && regions.includes(entry.scope.region));
  const active = matching.find((entry) => entry.label === scopeLabel) ?? matching[0];
  useEffect(() => {
    if (!active) return;
    let current = true;
    setProblem('');
    api.scopeFields(active.scope, [dataset]).then(
      (fields) => { if (current) setLoaded({ label: active.label, fields }); },
      (error) => { if (current) setProblem(errorMessage(error)); },
    );
    return () => { current = false; };
  }, [active, dataset, revision]);

  async function refreshFields() {
    if (!active) return;
    setRefreshing(true);
    setProblem('');
    try {
      await api.refreshDataset(active.scope, dataset);
      setRevision((value) => value + 1);
    } catch (error) {
      setProblem(errorMessage(error));
    } finally {
      setRefreshing(false);
    }
  }

  const fields = loaded?.label === active?.label ? loaded?.fields : null;
  const term = query.trim().toLowerCase();
  const rows = (fields ?? []).filter((field) =>
    rulesAllow(value.rules ?? NO_RULES, field) &&
    (!type || field.kind.toUpperCase() === type) &&
    (!term || `${field.id} ${field.description ?? ''}`.toLowerCase().includes(term)),
  );
  const index = Math.min(offset, Math.max(0, Math.ceil(rows.length / 8) - 1));
  return <section className="grid gap-2 border border-border bg-s1 p-2">
    <h3 className="text-xs font-semibold text-hi">Cached fields · {dataset}</h3>
    {problem ? <p className="text-xs text-danger-ink" role="alert">{problem}</p> : null}
    {active ? <div className="flex gap-2">
      <div className="min-w-0 flex-1">
        <NativeSelect value={active.label} disabled={refreshing} onChange={(event) => { setScopeLabel(event.target.value); setOffset(0); }} aria-label="Field catalog scope">
          {matching.map((entry) => <option key={entry.label} value={entry.label}>{entry.scope.region} · D{entry.scope.delay} · {entry.scope.universe}</option>)}
        </NativeSelect>
      </div>
      <Button size="sm" variant="outline" loading={refreshing} onClick={() => void refreshFields()}>Refresh fields from BRAIN</Button>
    </div> : null}
    {fields ? <>
      <div className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_9rem]">
        <Input value={query} onChange={(event) => { setQuery(event.target.value); setOffset(0); }} placeholder="Find field by name or description" aria-label="Find field" />
        <NativeSelect value={type} onChange={(event) => { setType(event.target.value); setOffset(0); }} aria-label="Field type">
          <option value="">All types</option><option value="MATRIX">Matrix</option><option value="VECTOR">Vector</option>
        </NativeSelect>
      </div>
      {!rows.length ? <p className="text-xs text-lo">No cached fields match these filters.</p> : null}
      <div className="grid gap-1 sm:grid-cols-2">
        {rows.slice(index * 8, index * 8 + 8).map((field) => {
          const selected = value.fields.includes(field.id);
          return <Checkbox key={field.id} className="min-h-0 min-w-0 px-1 py-1" label={<span className="block min-w-0 break-all font-data text-xs" title={field.description ?? field.id}>{field.id} · {field.kind}</span>}
            checked={selected} onChange={() => onChange({
              ...value,
              datasets: !selected && value.datasets.length && !value.datasets.includes(dataset) ? [...value.datasets, dataset] : value.datasets,
              fields: selected ? value.fields.filter((id) => id !== field.id) : [...value.fields, field.id],
            })} />;
        })}
      </div>
      <PickerPages label="Fields" page={index} size={8} count={rows.length} onPage={setOffset} />
    </> : !problem ? <p className="text-xs text-lo">{scopes && !active ? 'Sync the catalog fields for one of the dataset’s regions.' : 'Loading cached fields…'}</p> : null}
  </section>;
}
