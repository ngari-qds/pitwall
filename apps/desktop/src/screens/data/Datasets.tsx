import { Fragment, useCallback, useEffect, useMemo, useState } from 'react';
import { Badge, Button, Card, Checkbox, EmptyState, Input, NativeSelect, Skeleton, Tabs, cn } from '@pitwall/ui';
import { FlaskConical, GitBranch, History, ListTree, RefreshCw, Search, Wand2 } from 'lucide-react';
import toast from 'react-hot-toast';
import { api, errorMessage, type CatalogChange, type CatalogScope, type DatasetCard, type DatasetPage, type DatasetProbePlan, type FieldCadence, type FieldKindOfData, type FieldProfileView, type FreeFieldReport } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { useRemembered } from '../../lib/useRemembered';
import { DossierCard } from './DossierCard';
import { SetupSheetCard } from './SetupSheetCard';
import { fmtTime } from '../mission/shared';

type Sort = 'crowding' | 'value' | 'coverage' | 'mine' | 'new';
type View = 'fields' | 'families' | 'sheet' | 'changes';

const SORTS: { value: Sort; label: string }[] = [
  { value: 'crowding', label: 'Least crowded first' },
  { value: 'value', label: 'Highest value score' },
  { value: 'coverage', label: 'Best coverage' },
  { value: 'mine', label: 'Most used by you' },
  { value: 'new', label: 'New fields first' },
];

const pct = (v: number | null | undefined) => (v == null ? '—' : `${Math.round(v * 100)}%`);
const short = (scope: string) => scope.replace(/^EQUITY·/, '');

export const CHANGE_LABEL: Record<CatalogChange['kind'], string> = {
  field_added: 'field added',
  field_removed: 'field no longer listed',
  dataset_added: 'dataset added',
  dataset_removed: 'dataset no longer listed',
};
export const CHANGE_TONE: Record<CatalogChange['kind'], 'success' | 'danger' | 'accent' | 'gold'> = {
  field_added: 'success',
  field_removed: 'danger',
  dataset_added: 'accent',
  dataset_removed: 'gold',
};

function DatasetList({ cards, selected, onSelect }: { cards: DatasetCard[]; selected: string | null; onSelect: (id: string) => void }) {
  const [query, setQuery] = useState('');
  const [underutilized, setUnderutilized] = useState(false);
  const [datasetPage, setDatasetPage] = useState(0);
  const [category, setCategory] = useRemembered<string>('data.datasets.category', '');
  const [sort, setSort] = useRemembered<Sort>('data.datasets.sort', 'crowding');
  const [minValue, setMinValue] = useRemembered<string>('data.datasets.minValue', '');
  const least = minValue.trim() === '' ? null : Number(minValue);
  const categories = useMemo(() => [...new Set(cards.map((c) => c.category ?? 'other'))].sort(), [cards]);
  const q = query.trim().toLowerCase();
  const shown = cards
    .filter((c) => !underutilized || Boolean(c.underutilizedRegions?.length))
    .filter((c) => (!category || (c.category ?? 'other') === category) && (!q || `${c.id} ${c.name ?? ''} ${c.subcategory ?? ''}`.toLowerCase().includes(q)))
    .filter((c) => least == null || !Number.isFinite(least) || (c.valueScore != null && c.valueScore >= least))
    .sort((a, b) => {
      switch (sort) {
        case 'crowding':
          return (a.userCount ?? Infinity) - (b.userCount ?? Infinity);
        case 'value':
          return (b.valueScore ?? -1) - (a.valueScore ?? -1);
        case 'coverage':
          return (b.bestCoverage ?? -1) - (a.bestCoverage ?? -1);
        case 'mine':
          return b.usedByMe - a.usedByMe;
        case 'new':
          return b.newFields - a.newFields;
      }
    });
  const page = Math.min(datasetPage, Math.max(0, Math.ceil(shown.length / 6) - 1));
  return (
    <div className="grid gap-2">
      <div className="relative">
        <Search className="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-lo" aria-hidden="true" />
        <Input className="pl-9" value={query} onChange={(e) => { setQuery(e.target.value); setDatasetPage(0); }} placeholder="Search datasets" aria-label="Search datasets" />
      </div>
      <Checkbox className="min-h-0 text-xs" label="Underutilized datasets" checked={underutilized} onChange={(event) => { setUnderutilized(event.target.checked); setDatasetPage(0); }} />
      <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)_5rem] gap-2">
        <NativeSelect value={category} onChange={(e) => { setCategory(e.target.value); setDatasetPage(0); }} aria-label="Category">
          <option value="">Every category</option>
          {categories.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </NativeSelect>
        <NativeSelect value={sort} onChange={(e) => setSort(e.target.value as Sort)} aria-label="Order">
          {SORTS.map((s) => (
            <option key={s.value} value={s.value}>
              {s.label}
            </option>
          ))}
        </NativeSelect>
        <Input type="number" step={0.1} value={minValue} onChange={(e) => setMinValue(e.target.value)} placeholder="value ≥" aria-label="Value score at least" title="Only datasets whose value score is at least this" />
      </div>
      <ul className="grid gap-1">
        {shown.slice(page * 6, (page + 1) * 6).map((c) => (
          <li key={c.id}>
            <button type="button" onClick={() => onSelect(c.id)} className={cn('ah-focus-ring grid w-full gap-1 border p-3 text-left', selected === c.id ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}>
              <span className="flex items-start justify-between gap-2">
                <span className="min-w-0">
                  <span className="block break-words text-sm text-hi">{c.name ?? c.id}</span>
                  <span className="block font-data text-[10px] text-lo">{c.id}</span>
                </span>
                <span className="flex shrink-0 flex-wrap justify-end gap-1">
                  <Badge variant="neutral">{c.category ?? 'other'}</Badge>
                  {c.underutilizedRegions?.length ? <Badge variant="accent">Underutilized</Badge> : null}
                  {c.newFields ? <Badge variant="gold">{c.newFields} new</Badge> : null}
                </span>
              </span>
              <span className="font-data text-[10px] text-lo">
                {c.regions.join(' ')} · {fmtInt(c.fields)} fields · coverage {pct(c.bestCoverage)} · {c.userCount != null ? `${fmtInt(c.userCount)} users` : 'users —'}
                {c.valueScore != null ? ` · value ${c.valueScore.toFixed(1)}` : ''}
              </span>
              {c.usedByMe ? <span className="text-[11px] text-accent-ink">{c.usedByMe} of your alphas use it</span> : <span className="text-[11px] text-lo">never used by you</span>}
            </button>
          </li>
        ))}
        {shown.length === 0 ? <li className="text-sm text-lo">No dataset matches.</li> : null}
      </ul>
      {shown.length > 6 ? <Pages page={page} size={6} total={shown.length} onPage={setDatasetPage} /> : null}
    </div>
  );
}

function Pages({ page, size, total, onPage }: { page: number; size: number; total: number; onPage: (page: number) => void }) {
  return <div className="flex flex-wrap items-center justify-end gap-2 text-xs text-lo">
    <Button size="sm" variant="ghost" disabled={!page} onClick={() => onPage(page - 1)}>Previous</Button>
    <span>{page * size + 1}–{Math.min(total, (page + 1) * size)} of {total}</span>
    <Button size="sm" variant="ghost" disabled={(page + 1) * size >= total} onClick={() => onPage(page + 1)}>Next</Button>
  </div>;
}

const KINDS: FieldKindOfData[] = ['change', 'price', 'size', 'ratio', 'score', 'count', 'flag', 'level', 'timestamp', 'category'];
const CADENCES: FieldCadence[] = ['daily', 'slow', 'event'];

/** What the generator reads a field to be: a short label, and your choice of kind and cadence
 * when you change it. */
function ReadsAs({ p, onSet }: { p: FieldProfileView | undefined; onSet: (kind: FieldKindOfData | null, cadence: FieldCadence | null) => void }) {
  const [editing, setEditing] = useState(false);
  if (!p) return <span className="text-[11px] text-lo">—</span>;
  const who = p.source === 'you' ? 'Your choice' : p.source === 'ai' ? 'Read by the AI Engineer' : "Read from the field's id and description";
  if (!editing) {
    return (
      <button type="button" className="ah-focus-ring group grid text-left" title={`${who}. Change it`} aria-label={`${p.id} reads as ${p.kind}, ${p.cadence}. Change it`} onClick={() => setEditing(true)}>
        <span className="font-data text-[11px] text-hi underline-offset-2 group-hover:underline">{p.kind}</span>
        <span className="font-data text-[10px] text-lo">
          {p.cadence}
          {p.source !== 'rules' ? <span className="text-accent-ink"> · {p.source === 'you' ? 'yours' : 'AI'}</span> : null}
        </span>
      </button>
    );
  }
  return (
    <span className="grid gap-0.5" title={who}>
      <NativeSelect aria-label={`Kind of ${p.id}`} className="min-h-7 py-0 text-[11px]" value={p.kind} onChange={(e) => onSet(e.target.value as FieldKindOfData, p.cadence)}>
        {KINDS.map((k) => <option key={k} value={k}>{k}</option>)}
      </NativeSelect>
      <NativeSelect aria-label={`Cadence of ${p.id}`} className="min-h-7 py-0 text-[11px]" value={p.cadence} onChange={(e) => onSet(p.kind, e.target.value as FieldCadence)}>
        {CADENCES.map((c) => <option key={c} value={c}>{c}</option>)}
      </NativeSelect>
      <span className="flex items-center justify-between gap-1 text-[10px]">
        <button type="button" className="ah-focus-ring text-lo underline-offset-2 hover:underline" onClick={() => setEditing(false)}>
          Done
        </button>
        {p.source !== 'rules' ? (
          <button type="button" className="ah-focus-ring text-lo underline-offset-2 hover:underline" onClick={() => { onSet(null, null); setEditing(false); }} title="Back to Pitwall's own reading">
            Reset
          </button>
        ) : null}
      </span>
    </span>
  );
}

function FieldsTable({ page, scope }: { page: DatasetPage; scope: string }) {
  const [query, setQuery] = useState('');
  const [underutilized, setUnderutilized] = useState(false);
  const [fieldPage, setFieldPage] = useState(0);
  const [fieldType, setFieldType] = useState('');
  const [mine, setMine] = useState<'all' | 'mine' | 'unused'>('all');
  const [open, setOpen] = useState<string | null>(null);
  const [profiles, setProfiles] = useState<Map<string, FieldProfileView>>(new Map());
  const [reading, setReading] = useState(false);
  const loadProfiles = useCallback(() => {
    api.fieldProfiles(page.id).then((ps) => setProfiles(new Map(ps.map((p) => [p.id, p])))).catch(() => undefined);
  }, [page.id]);
  useEffect(loadProfiles, [loadProfiles]);
  const setProfile = async (id: string, kind: FieldKindOfData | null, cadence: FieldCadence | null) => {
    try {
      await api.fieldProfileSet(id, kind, cadence);
      loadProfiles();
      toast.success(kind ? `${id} reads as ${kind} · ${cadence}: drafts follow it` : `${id}: back to Pitwall's reading`, { id: 'field-profile' });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'field-profile' });
    }
  };
  const readWithAi = async () => {
    setReading(true);
    try {
      const r = await api.fieldProfilesClassify(page.id);
      loadProfiles();
      toast.success(`The Engineer read ${r.fields} field(s); ${r.changed} read differently than the rules did`, { id: 'field-profile' });
    } catch (e) {
      toast.error(errorMessage(e), { id: 'field-profile' });
    } finally {
      setReading(false);
    }
  };
  const q = query.trim().toLowerCase();
  const rows = page.fields.filter((f) => (!underutilized || f.underutilizedScopes?.includes(scope)) && (!fieldType || f.kind.toUpperCase() === fieldType) && (!q || `${f.id} ${f.description ?? ''}`.toLowerCase().includes(q)) && (mine === 'all' || (mine === 'mine' ? f.usage.alphas > 0 : f.usage.alphas === 0)));
  const shownPage = Math.min(fieldPage, Math.max(0, Math.ceil(rows.length / 12) - 1));
  return (
    <div className="grid gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <Input className="min-w-0 flex-1 basis-48" value={query} onChange={(e) => { setQuery(e.target.value); setFieldPage(0); }} placeholder="Filter fields" aria-label="Filter fields" />
        <NativeSelect className="w-auto" aria-label="Field type" value={fieldType} onChange={(e) => { setFieldType(e.target.value); setFieldPage(0); }}>
          <option value="">All types</option><option value="MATRIX">Matrix</option><option value="VECTOR">Vector</option><option value="GROUP">Group</option>
        </NativeSelect>
        <Checkbox className="min-h-0 text-xs" label="Underutilized fields" checked={underutilized} onChange={(event) => { setUnderutilized(event.target.checked); setFieldPage(0); }} />
        <div className="flex gap-1" role="radiogroup" aria-label="Your use">
          {(['all', 'mine', 'unused'] as const).map((m) => (
            <button key={m} type="button" role="radio" aria-checked={mine === m} onClick={() => { setMine(m); setFieldPage(0); }} className={cn('ah-focus-ring border px-2 py-1 font-body text-[10px] font-semibold uppercase tracking-widest', mine === m ? 'border-accent bg-accent/10 text-accent-ink' : 'border-border text-lo hover:border-border-hi')}>
              {m === 'all' ? 'All' : m === 'mine' ? 'Used by you' : 'Never used by you'}
            </button>
          ))}
        </div>
        <Button size="sm" variant="outline" loading={reading} onClick={readWithAi} title="The AI Engineer reads what each field measures and how often it changes, from its id and description (catalog metadata only). Your own choices stay.">
          <Wand2 className="h-3.5 w-3.5" aria-hidden="true" /> Read with AI
        </Button>
      </div>
      <p className="text-[11px] text-lo">
        &quot;Reads as&quot; is what drafting goes by: a flag is never correlated or regressed, a slow (quarterly) figure gets lookbacks of 63 days or more, a category code is only a group, and log is kept for positive quantities. Change it where it is wrong.
      </p>
      <div className="border border-border">
        <table className="w-full table-fixed border-collapse text-sm">
          <thead className="bg-s2">
            <tr>
              <th className="border-b border-border px-3 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Field</th>
              <th className="w-28 border-b border-border px-2 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Reads as</th>
              <th className="w-24 border-b border-border px-2 py-2 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Coverage</th>
              <th className="hidden w-20 border-b border-border px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo 2xl:table-cell">Users</th>
              <th className="w-16 border-b border-border px-2 py-2 text-right font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Yours</th>
              <th className="w-20 border-b border-border px-2 py-2" />
            </tr>
          </thead>
          <tbody>
            {rows.slice(shownPage * 12, (shownPage + 1) * 12).map((f) => {
              const cov = f.coverage[scope] ?? null;
              return (
                <Fragment key={f.id}>
                  <tr className="border-b border-border align-top last:border-0">
                    <td className="px-3 py-2">
                      <span className="block break-all font-data text-xs text-hi">{f.id}</span>
                      {f.description ? <span className="block break-words text-[11px] text-lo">{f.description}</span> : null}
                      <span className="font-data text-[10px] text-lo">{f.kind}</span>
                      {f.underutilizedScopes?.includes(scope) ? <Badge className="ml-1" variant="accent">Underutilized</Badge> : null}
                    </td>
                    <td className="px-2 py-2">
                      <ReadsAs p={profiles.get(f.id)} onSet={(k, c) => setProfile(f.id, k, c)} />
                    </td>
                    <td className="px-2 py-2">
                      <span className="flex items-center gap-2">
                        <span className="block h-1 flex-1 bg-s2" aria-hidden="true">
                          <span className={cn('block h-full', cov == null ? '' : cov >= 0.8 ? 'bg-success' : cov >= 0.5 ? 'bg-gold' : 'bg-danger')} style={{ width: `${Math.round((cov ?? 0) * 100)}%` }} />
                        </span>
                        <span className="font-data text-[10px] text-lo">{pct(cov)}</span>
                      </span>
                    </td>
                    <td className="hidden px-2 py-2 text-right font-data text-xs text-md 2xl:table-cell">{f.userCount != null ? fmtInt(f.userCount) : '—'}</td>
                    <td className="px-2 py-2 text-right font-data text-xs">{f.usage.alphas ? <span className="text-accent-ink">{f.usage.alphas}</span> : <span className="text-lo">0</span>}</td>
                    <td className="px-2 py-2 text-right">
                      <Button size="sm" variant="ghost" aria-expanded={open === f.id} onClick={() => setOpen(open === f.id ? null : f.id)}>
                        Dossier
                      </Button>
                    </td>
                  </tr>
                  {open === f.id ? (
                    <tr className="border-b border-border">
                      <td colSpan={6} className="p-2">
                        <DossierCard field={f.id} scope={scope} onClose={() => setOpen(null)} />
                      </td>
                    </tr>
                  ) : null}
                </Fragment>
              );
            })}
            {rows.length === 0 ? (
              <tr>
                <td colSpan={6} className="px-3 py-4 text-sm text-lo">
                  No field matches.
                </td>
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>
      {rows.length > 12 ? <Pages page={shownPage} size={12} total={rows.length} onPage={setFieldPage} /> : null}
    </div>
  );
}

function Families({ page, scope }: { page: DatasetPage; scope: string }) {
  const [plan, setPlan] = useState<DatasetProbePlan | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(() => {
    api.datasetProbePlan(page.id, scope).then(setPlan).catch(() => setPlan(null));
  }, [page.id, scope]);
  useEffect(load, [load]);
  async function probe() {
    setBusy(true);
    try {
      const n = await api.datasetProbe(page.id, scope);
      toast.success(n ? `${n} probe simulation${n === 1 ? '' : 's'} queued` : 'Every field here is measured already');
      load();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="grid gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2 border border-border p-3">
        <p className="text-xs text-md">
          {plan ? `Quick dossiers for ${plan.fields.length} field(s): one per family (${plan.represented} represented by a sibling) and every field without one. ${plan.cost} simulation(s) in ${short(scope)}.` : 'Working out the cost…'}
        </p>
        <Button size="sm" variant="accent" loading={busy} disabled={!plan?.cost} onClick={probe}>
          <FlaskConical className="h-3.5 w-3.5" aria-hidden="true" /> Probe the dataset ({plan?.cost ?? 0})
        </Button>
      </div>
      {page.families.length ? (
        <ul className="grid gap-2 md:grid-cols-2">
          {page.families.map((f) => (
            <li key={f.stem} className="grid gap-1.5 border border-border p-3">
              <span className="flex items-center justify-between gap-2">
                <span className="break-all font-data text-xs text-hi">{f.stem}</span>
                <Badge variant="neutral">{f.members.length}</Badge>
              </span>
              <span className="flex flex-wrap gap-1">
                {f.members.map((m, i) => (
                  <span key={m} className={cn('border px-1.5 py-0.5 font-data text-[10px]', i === 0 ? 'border-accent text-accent-ink' : 'border-border text-md')} title={i === 0 ? 'Probed for the family' : undefined}>
                    {m}
                  </span>
                ))}
              </span>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-lo">No families here: every field's name is its own.</p>
      )}
    </div>
  );
}

/** Where free (uncounted) simulations are in a scope: fields no alpha has used (BRAIN does not count
 * a simulation that reads only these against the daily limit), plus the PV1 support fields allowed
 * beside them. A way to research without spending the daily 5,000-simulation budget. */
function FreeSimulations({ scope }: { scope: CatalogScope }) {
  const [r, setR] = useState<FreeFieldReport | null>(null);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    let live = true;
    setR(null);
    api.freeFields(scope).then((x) => live && setR(x)).catch(() => live && setR(null));
    return () => { live = false; };
  }, [scope.instrumentType, scope.region, scope.delay, scope.universe]);
  if (!r || !r.total) return null;
  return (
    <div className="mt-3 border border-success/40 bg-success/5 p-3">
      <button type="button" className="ah-focus-ring flex w-full items-center justify-between gap-2 text-left" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
        <span className="flex items-center gap-2">
          <FlaskConical className="h-4 w-4 text-success-ink" aria-hidden="true" />
          <span className="text-sm font-semibold text-hi">{fmtInt(r.total)} field(s) here no alpha has used — free to simulate</span>
        </span>
        <span className="font-data text-[11px] text-lo">{open ? 'hide' : 'show'}</span>
      </button>
      <p className="mt-1 text-[11px] text-md">
        BRAIN does not count a simulation that reads only unused fields against your daily limit. Build from these (the PV1 price/volume fields are allowed beside them) to research the gaps in {short(r.scope)} without spending your budget.
      </p>
      {open ? (
        <div className="mt-2 grid gap-2">
          {r.byDataset.map((d) => (
            <div key={d.dataset} className="grid gap-1">
              <span className="font-data text-[11px] text-hi">{d.name ?? d.dataset} <span className="text-lo">· {d.fields.length}</span></span>
              <span className="flex flex-wrap gap-1">
                {d.fields.slice(0, 24).map((f) => (
                  <span key={f.id} className="border border-border px-1.5 py-0.5 font-data text-[10px] text-mid" title={`${f.kind}${f.coverage != null ? ` · coverage ${pct(f.coverage)}` : ''}`}>{f.id}</span>
                ))}
                {d.fields.length > 24 ? <span className="px-1 py-0.5 text-[10px] text-lo">+{d.fields.length - 24} more</span> : null}
              </span>
            </div>
          ))}
          {r.pv1Support.length ? <p className="text-[10px] text-lo">PV1 support (always allowed): <span className="font-data">{r.pv1Support.join(', ')}</span></p> : null}
        </div>
      ) : null}
    </div>
  );
}

function DatasetView({ id }: { id: string }) {
  const [page, setPage] = useState<DatasetPage | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [scope, setScope] = useRemembered<string>('data.datasets.scope', '');
  const [view, setView] = useRemembered<View>('data.datasets.view', 'fields');
  const [refreshing, setRefreshing] = useState(false);
  const load = useCallback((keepPage: boolean) => {
    let live = true;
    if (!keepPage) setPage(null);
    api
      .datasetPage(id)
      .then((p) => live && setPage(p))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [id]);
  useEffect(() => load(false), [load]);
  if (error) return <EmptyState title="Not available" body={error} />;
  if (!page) return <Skeleton className="h-96" />;
  const chosen = page.scopes.find((s) => s.scope === scope) ?? page.scopes[0];
  // Re-read just this dataset's fields (and each field's user and alpha counts) for the chosen scope
  // from BRAIN, then reload the page in place. The instrument type comes from the scope label.
  const refresh = async () => {
    if (!chosen) return;
    setRefreshing(true);
    try {
      const n = await api.refreshDataset(
        { instrumentType: chosen.scope.split('·')[0] || 'EQUITY', region: chosen.region, delay: chosen.delay, universe: chosen.universe },
        page.id,
      );
      toast.success(`${page.id} in ${short(chosen.scope)}: ${fmtInt(n)} field(s) re-read from BRAIN, counts updated`);
      load(true);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setRefreshing(false);
    }
  };
  return (
    <Card className="p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="break-words font-display text-2xl font-bold uppercase tracking-wide text-hi">{page.name ?? page.id}</h2>
          <p className="font-data text-[11px] text-lo">
            {page.id} · {page.category ?? 'other'}
            {page.subcategory ? ` · ${page.subcategory}` : ''}
          </p>
          {page.description ? <p className="mt-1 max-w-3xl text-sm text-md">{page.description}</p> : null}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant={page.usedByMe.alphas ? 'accent' : 'neutral'}>{page.usedByMe.alphas ? `${page.usedByMe.alphas} of your alphas · ${page.usedByMe.active} live` : 'never used by you'}</Badge>
          {chosen ? (
            <Button size="sm" variant="outline" loading={refreshing} onClick={refresh} title={`Re-read this dataset's fields for ${short(chosen.scope)} from BRAIN — only this dataset — so its fields and each field's user and alpha counts are current. No simulation.`}>
              <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> Refresh fields
            </Button>
          ) : null}
        </div>
      </div>

      {page.scopes.length ? (
        <div className="mt-4 grid gap-2 sm:grid-cols-2 xl:grid-cols-3" role="radiogroup" aria-label="Scope">
          {page.scopes.map((s) => (
            <button key={s.scope} type="button" role="radio" aria-checked={chosen?.scope === s.scope} onClick={() => setScope(s.scope)} className={cn('ah-focus-ring grid gap-1 border p-2.5 text-left', chosen?.scope === s.scope ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}>
              <span className="font-data text-xs text-hi">{short(s.scope)}</span>
              <span className="font-data text-[10px] text-lo">
                coverage {pct(s.coverage)} · {s.fieldsFetched}/{s.fieldCount ?? '?'} fields{s.valueScore != null ? ` · value ${s.valueScore.toFixed(1)}` : ''}
                {s.pyramidMultiplier != null ? ` · ×${s.pyramidMultiplier.toFixed(1)}` : ''}
              </span>
            </button>
          ))}
        </div>
      ) : null}

      {chosen ? <FreeSimulations scope={{ instrumentType: chosen.scope.split('·')[0] || 'EQUITY', region: chosen.region, delay: chosen.delay, universe: chosen.universe }} /> : null}

      {page.pyramids.length ? (
        <div className="mt-3 flex flex-wrap gap-2">
          {page.pyramids.map((p) => (
            <span key={`${p.region}${p.delay}`} className={cn('border px-2 py-1 font-data text-[11px]', p.live ? 'border-border text-md' : 'border-accent/40 bg-accent/5 text-accent-ink')} title="BRAIN counts pyramids as region × delay × data category">
              {p.region}·D{p.delay}·{p.category}: {p.live ? `${p.live} live` : 'a new pyramid for you'}
            </span>
          ))}
        </div>
      ) : null}

      <Tabs<View>
        className="mt-4"
        value={view}
        onChange={setView}
        label="Dataset"
        tabs={[
          { value: 'fields', label: 'Fields', icon: ListTree, badge: <Badge variant="neutral">{page.fields.length}</Badge> },
          { value: 'families', label: 'Families', icon: GitBranch, badge: page.families.length ? <Badge variant="neutral">{page.families.length}</Badge> : undefined },
          { value: 'sheet', label: 'Setup Sheet', icon: Wand2 },
          { value: 'changes', label: 'Changes', icon: History, badge: page.changes.length ? <Badge variant="gold">{page.changes.length}</Badge> : undefined },
        ]}
      />
      <div className="mt-4">
        {view === 'fields' && chosen ? <FieldsTable page={page} scope={chosen.scope} /> : null}
        {view === 'families' && chosen ? <Families page={page} scope={chosen.scope} /> : null}
        {view === 'sheet' && chosen ? <SetupSheetCard key={chosen.scope} dataset={page.id} scope={chosen.scope} /> : null}
        {view === 'changes' ? (
          page.changes.length ? (
            <ul className="grid gap-1.5">
              {page.changes.map((c) => (
                <li key={c.id} className="flex flex-wrap items-center gap-2 text-xs">
                  <Badge variant={CHANGE_TONE[c.kind]}>{CHANGE_LABEL[c.kind]}</Badge>
                  <span className="break-all font-data text-hi">{c.itemId}</span>
                  <span className="text-lo">
                    {short(c.scope)} · {fmtTime(c.at)}
                  </span>
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-sm text-lo">No change seen since it was first fetched.</p>
          )
        ) : null}
      </div>
    </Card>
  );
}

/**
 * Datasets: every dataset this account was offered, least crowded first, with your use of it. Open
 * one for its scopes, the pyramids it would add for you, its fields (coverage per universe, who
 * uses them, a dossier from probes) and its families of near-identical fields.
 */
export function Datasets() {
  const [cards, setCards] = useState<DatasetCard[] | null>(null);
  const [selected, setSelected] = useRemembered<string | null>('data.datasets.selected', null);
  useEffect(() => {
    api
      .datasetsOverview()
      .then((c) => {
        setCards(c);
        setSelected((cur) => (cur && c.some((x) => x.id === cur) ? cur : (c[0]?.id ?? null)));
      })
      .catch((e) => toast.error(errorMessage(e)));
  }, [setSelected]);
  if (!cards) return <Skeleton className="h-96" />;
  if (!cards.length) return <EmptyState title="No datasets yet" body="Fetch the catalog on the Overview tab; datasets and their fields appear here, with no simulation." />;
  return (
    <div className="grid items-start gap-6 xl:grid-cols-[24rem_minmax(0,1fr)]">
      <Card className="p-4">
        <DatasetList cards={cards} selected={selected} onSelect={setSelected} />
      </Card>
      <div className="min-w-0">{selected ? <DatasetView id={selected} /> : null}</div>
    </div>
  );
}
