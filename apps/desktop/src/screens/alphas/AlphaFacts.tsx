import { useEffect, useState } from 'react';
import toast from '../../lib/toast';
import { Badge, Button, Input, NativeSelect, Textarea, cn } from '@pitwall/ui';
import { ExternalLink, Plus, RefreshCw, X } from 'lucide-react';
import { api, errorMessage, type AlphaRow, type CheckRow, type GateRecord, type PropertyEdit, type StoredSet } from '../../ipc';
import { fmtAgo } from '../../lib/format';

export const COLORS = ['RED', 'YELLOW', 'GREEN', 'BLUE', 'PURPLE'] as const;

/** A colour mark's swatch, in the theme's own colours (purple has no token, so a fixed hue). */
export function Swatch({ color, className }: { color: string | null | undefined; className?: string }) {
  if (!color) return null;
  const cls: Record<string, string> = { RED: 'bg-danger', YELLOW: 'bg-gold', GREEN: 'bg-success', BLUE: 'bg-accent' };
  return <span className={cn('inline-block h-2.5 w-2.5 shrink-0 rounded-full', cls[color] ?? '', className)} style={cls[color] ? undefined : { background: 'oklch(0.58 0.2 300)' }} title={color.toLowerCase()} aria-label={`${color.toLowerCase()} mark`} />;
}

const pct = (v: number | null | undefined) => (v == null ? '—' : `${(v * 100).toFixed(2)}%`);
const two = (v: number | null | undefined) => (v == null ? '—' : v.toFixed(2));
const day = (d: string | null | undefined) => (d ? d.slice(0, 10) : '—');

/** The in-sample summary on one line: BRAIN's own figures for the alpha. */
export function IsSummary({ row }: { row: AlphaRow }) {
  const m = row.is;
  const items: [string, string, string?][] = [
    ['Sharpe', two(m?.sharpe)],
    ['Fitness', two(m?.fitness)],
    ['Turnover', pct(m?.turnover)],
    ['Returns', pct(m?.returns)],
    ['Drawdown', pct(m?.drawdown)],
    ['Margin', m?.margin == null ? '—' : `${(m.margin * 10_000).toFixed(2)}‱`, 'per dollar traded, in basis points'],
    ['Long · short', m?.longCount == null ? '—' : `${Math.round(m.longCount)} · ${Math.round(m.shortCount ?? 0)}`],
    ['Created', day(row.dateCreated)],
    ['Submitted', day(row.dateSubmitted)],
  ];
  return (
    <dl className="grid grid-cols-3 gap-x-4 gap-y-2 border-y border-border py-3 sm:grid-cols-5 xl:grid-cols-9" aria-label="In-sample summary">
      {items.map(([k, v, hint]) => (
        <div key={k} className="min-w-0" title={hint}>
          <dt className="truncate font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{k}</dt>
          <dd className="truncate font-data text-sm text-hi">{v}</dd>
        </div>
      ))}
    </dl>
  );
}

const RESULT: Record<string, 'success' | 'danger' | 'gold' | 'neutral'> = { PASS: 'success', FAIL: 'danger', ERROR: 'danger', WARNING: 'gold', PENDING: 'neutral' };
const label = (name: string) => name.replaceAll('_', ' ').toLowerCase();

/**
 * BRAIN's checks for the alpha. Until BRAIN's submission check has answered, the checks shown are the
 * ones from the simulation result (labelled so). "Check submission" asks BRAIN to run its submission
 * check, including self and production correlation. Partial results appear while BRAIN is still
 * computing the remaining verdicts.
 */
export function Checks({ alphaId }: { alphaId: string }) {
  const [rows, setRows] = useState<CheckRow[] | null>(null);
  const [checkedAt, setCheckedAt] = useState<number | null>(null);
  const [running, setRunning] = useState(false);
  useEffect(() => {
    let live = true;
    api
      .alphaChecks(alphaId)
      .then((r) => live && setRows(r))
      .catch(() => live && setRows([]));
    api
      .submissionCheckedAt(alphaId)
      .then((t) => live && setCheckedAt(t))
      .catch(() => live && setCheckedAt(null));
    return () => {
      live = false;
    };
  }, [alphaId]);

  async function run() {
    setRunning(true);
    const id = `check-${alphaId}`;
    toast.loading('Requesting the latest submission checks from BRAIN', { id });
    try {
      let computing = false;
      try {
        await api.submissionFetch(alphaId, 'checks');
      } catch (error) {
        if (!(typeof error === 'object' && error && 'kind' in error && error.kind === 'pending')) throw error;
        computing = true;
      }
      const [r, lastChecked] = await Promise.all([api.alphaChecks(alphaId), api.submissionCheckedAt(alphaId)]);
      setRows(r);
      setCheckedAt(lastChecked);
      const failing = r.filter((c) => c.result === 'FAIL' || c.result === 'ERROR');
      const pending = r.filter((c) => c.result === 'PENDING');
      if (computing) toast(`BRAIN is still computing checks. ${r.length} latest rows are visible. Refresh shortly.`, { id, duration: 7000 });
      else if (failing.length) toast.error(`Submission check: ${failing.length} fail (${failing.map((c) => label(c.name)).join(', ')}). Not submitted.`, { id, duration: 10000 });
      else if (pending.length) toast(`Submission check: ${pending.length} still pending on BRAIN (${pending.map((c) => label(c.name)).join(', ')}). Check again shortly.`, { id, duration: 10000 });
      else if (r.length && r.every((check) => check.result === 'PASS')) toast.success('All returned submission checks passed.', { id, duration: 10000 });
      else toast('BRAIN returned no complete set of passing checks. Review the available results.', { id, duration: 7000 });
    } catch (e) {
      toast.error(errorMessage(e), { id, duration: 10000 });
    } finally {
      setRunning(false);
    }
  }

  const fetched = rows?.length ? Math.max(...rows.map((r) => r.fetchedAt)) : null;
  return (
    <section aria-label="Submission checks">
      <div className="flex items-center justify-between gap-2">
        <h4 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">BRAIN&apos;s checks</h4>
        <span className="flex items-center gap-1">
          <Button size="sm" variant="ghost" onClick={() => api.openInBrain(alphaId).catch((e) => toast.error(errorMessage(e)))} title="Open this alpha on BRAIN's website">
            <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" /> BRAIN
          </Button>
          <Button size="sm" variant={checkedAt ? 'ghost' : 'outline'} onClick={run} loading={running} title="Read BRAIN's available submission checks, including correlations.">
            {!running ? <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> : null} Check submission
          </Button>
        </span>
      </div>
      <p className={`mt-0.5 text-[10px] ${checkedAt ? 'text-success-ink' : 'text-gold-ink'}`}>
        {checkedAt ? `Submission check by BRAIN ${fmtAgo(checkedAt)}` : 'From the simulation result: not a submission check yet'}
      </p>
      {rows === null ? null : rows.length === 0 ? (
        <p className="mt-1 text-xs text-md">No checks stored for this alpha yet. Fetch asks BRAIN for them.</p>
      ) : (
        <ul className="mt-1 grid gap-0.5">
          {rows.map((c) => (
            <li key={c.name} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-2 text-xs">
              <span className="truncate text-md" title={c.name}>
                {label(c.name)}
                {c.value != null || c.limit != null ? <span className="ml-1 font-data text-lo">{c.value != null ? c.value.toFixed(3) : '—'}{c.limit != null ? ` / ${c.limit.toFixed(3)}` : ''}</span> : null}
              </span>
              <Badge variant={RESULT[c.result ?? ''] ?? 'neutral'}>{(c.result ?? '?').toLowerCase()}</Badge>
            </li>
          ))}
        </ul>
      )}
      {fetched && !checkedAt ? <p className="mt-1 text-[10px] text-lo">stored {fmtAgo(fetched)}</p> : null}
    </section>
  );
}

/** Name, colour, tags and description, set on BRAIN when saved. */
export function Properties({ row, onChanged }: { row: AlphaRow; onChanged: () => void }) {
  const [name, setName] = useState(row.name ?? '');
  const [color, setColor] = useState(row.color ?? '');
  const [description, setDescription] = useState(row.description ?? '');
  const [tags, setTags] = useState<string[]>(row.tags);
  const [tag, setTag] = useState('');
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    setName(row.name ?? '');
    setColor(row.color ?? '');
    setDescription(row.description ?? '');
    setTags(row.tags);
  }, [row]);
  const regular = row.kind !== 'SUPER';

  const edit: PropertyEdit = {};
  if (name.trim() !== (row.name ?? '')) edit.name = name;
  if (color !== (row.color ?? '')) edit.color = color || 'NONE';
  if (regular && description.trim() !== (row.description ?? '')) edit.description = description;
  const add = tags.filter((t) => !row.tags.includes(t));
  const remove = row.tags.filter((t) => !tags.includes(t));
  if (add.length) edit.addTags = add;
  if (remove.length) edit.removeTags = remove;
  const dirty = Object.keys(edit).length > 0;

  function addTag() {
    const t = tag.trim();
    if (t && !tags.includes(t)) setTags([...tags, t]);
    setTag('');
  }

  async function save() {
    setSaving(true);
    try {
      const r = await api.alphasEdit([row.alphaId], edit);
      if (r.changed) toast.success('Saved on BRAIN');
      else toast.error(r.outcomes[0]?.note ?? 'BRAIN refused the change');
      onChanged();
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <section aria-label="Properties" className="grid gap-2">
      <h4 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Properties on BRAIN</h4>
      <div className="grid grid-cols-[minmax(0,1fr)_7.5rem] gap-2">
        <Input aria-label="Name" placeholder="Name" value={name} onChange={(e) => setName(e.target.value)} />
        <NativeSelect aria-label="Colour" value={color} onChange={(e) => setColor(e.target.value)}>
          <option value="">No colour</option>
          {COLORS.map((c) => (
            <option key={c} value={c}>
              {c.toLowerCase()}
            </option>
          ))}
        </NativeSelect>
      </div>
      <div className="flex flex-wrap items-center gap-1">
        {tags.map((t) => (
          <span key={t} className="inline-flex items-center gap-1 border border-border px-1.5 py-0.5 font-data text-[11px] text-md">
            {t}
            <button type="button" className="ah-focus-ring text-lo hover:text-hi" onClick={() => setTags(tags.filter((x) => x !== t))} aria-label={`Remove tag ${t}`}>
              <X className="h-3 w-3" aria-hidden="true" />
            </button>
          </span>
        ))}
        <span className="inline-flex items-center gap-1">
          <Input aria-label="Add a tag" placeholder="add tag" value={tag} onChange={(e) => setTag(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && addTag()} className="h-7 w-28 py-0 text-xs" />
          <Button size="icon" variant="ghost" onClick={addTag} aria-label="Add tag" disabled={!tag.trim()}>
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </span>
      </div>
      {regular ? <Textarea aria-label="Description" placeholder="Description: Idea · Data · Operators" value={description} onChange={(e) => setDescription(e.target.value)} rows={3} className="text-xs" /> : <p className="text-[11px] text-lo">A SuperAlpha&apos;s description is set on BRAIN&apos;s site.</p>}
      {row.category ? <p className="text-[11px] text-lo">Category: {row.category}</p> : null}
      <div className="flex justify-end">
        <Button size="sm" variant="accent" onClick={save} loading={saving} disabled={!dirty}>
          Save on BRAIN
        </Button>
      </div>
    </section>
  );
}

/**
 * A SuperAlpha's anti-overfit check: BRAIN lists the alphas its selection picks, their daily PnL is
 * fetched where missing, and the combo is re-run with each counted only from its OS start. A
 * SuperAlpha whose re-run keeps less than half its Sharpe (or loses money) fitted history.
 */
export function OsRerun({ alphaId }: { alphaId: string }) {
  const [result, setResult] = useState<GateRecord | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => setResult(null), [alphaId]);

  async function run() {
    setBusy(true);
    try {
      setResult(await api.superOsRerun(alphaId));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const judged = result?.value != null;
  return (
    <section aria-label="Out-of-sample re-run" className="grid gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-md">Its components re-run counted only from their OS start. No simulation; a few API calls, plus daily PnL for components without it.</p>
        <Button size="sm" variant="outline" onClick={run} loading={busy}>
          {!busy ? <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> : null} {result ? 'Run again' : 'Run the check'}
        </Button>
      </div>
      {result ? (
        <div className="grid gap-1 border border-border px-3 py-2">
          <div className="flex flex-wrap items-center gap-2">
            {judged ? <Badge variant={result.passed ? 'success' : 'danger'}>{result.passed ? 'gain holds out of sample' : 'gain disappears out of sample'}</Badge> : <Badge variant="neutral">not judged</Badge>}
            {judged ? (
              <span className="font-data text-xs text-hi">
                keeps {Math.round((result.value ?? 0) * 100)}% · needs {Math.round((result.threshold ?? 0.5) * 100)}%
              </span>
            ) : null}
          </div>
          <p className="text-[11px] text-md">{result.detail}</p>
        </div>
      ) : null}
    </section>
  );
}

/** BRAIN's yearly statistics columns, in the order shown, when BRAIN serves them. */
const YEARLY_COLUMNS = ['year', 'sharpe', 'fitness', 'turnover', 'returns', 'drawdown', 'margin', 'longCount', 'shortCount', 'stage'];

function cell(v: number | string | null, type: string): string {
  if (v === null || v === undefined || v === '') return '—';
  if (typeof v === 'string') return v;
  switch (type) {
    case 'percent':
      return `${(v * 100).toFixed(1)}%`;
    case 'permyriad':
      return `${(v * 10_000).toFixed(1)}‱`;
    case 'decimal':
      return v.toFixed(2);
    case 'year':
    case 'integer':
      return String(Math.round(v));
    case 'amount':
      return Math.abs(v) >= 1e6 ? `${(v / 1e6).toFixed(1)}M` : Math.abs(v) >= 1e3 ? `${(v / 1e3).toFixed(0)}k` : v.toFixed(0);
    default:
      return String(v);
  }
}

/**
 * BRAIN's own statistics by year (its `yearly-stats` record set), fetched on request with the
 * daily turnover beside it: API calls only, never a simulation.
 */
export function YearlyStats({ alphaId }: { alphaId: string }) {
  const [set, setSet] = useState<StoredSet | null | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  const [version, setVersion] = useState(0);
  useEffect(() => {
    let live = true;
    setSet(undefined);
    api
      .alphaRecordset(alphaId, 'yearly-stats')
      .then((s) => live && setSet(s))
      .catch(() => live && setSet(null));
    return () => {
      live = false;
    };
  }, [alphaId, version]);

  async function fetchSets() {
    setBusy(true);
    try {
      const r = await api.syncPnl(null, [alphaId], ['yearly-stats', 'turnover']);
      if (r.setsStored['yearly-stats']) toast.success('Stored BRAIN\'s yearly statistics');
      else if (r.rateLimited) toast.error('BRAIN is rate-limiting requests. Try again in a minute.');
      else if (r.notReady) toast('BRAIN is still computing them. Try again shortly.');
      else toast.error('BRAIN has no yearly statistics for this alpha.');
      setVersion((v) => v + 1);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const t = set?.table;
  const cols = t ? (YEARLY_COLUMNS.map((n) => t.columns.findIndex((c) => c.name === n)).filter((i) => i >= 0).length >= 3 ? YEARLY_COLUMNS.map((n) => t.columns.findIndex((c) => c.name === n)).filter((i) => i >= 0) : t.columns.map((_, i) => i).slice(0, 8)) : [];
  return (
    <section aria-label="Yearly statistics from BRAIN" className="grid gap-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-md">{t ? `As BRAIN reports them, fetched ${fmtAgo(set?.fetchedAt ?? 0)}.` : 'BRAIN\'s own figures for each year, with the daily turnover: two API calls, never a simulation.'}</p>
        <Button size="sm" variant="outline" onClick={fetchSets} loading={busy}>
          {!busy ? <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" /> : null} {t ? 'Fetch again' : 'Fetch from BRAIN'}
        </Button>
      </div>
      {t && t.rows.length ? (
        <div className="max-h-56 overflow-y-auto">
          <table className="w-full table-fixed text-xs">
            <thead className="sticky top-0 bg-s1">
              <tr>
                {cols.map((i) => (
                  <th key={i} className="truncate px-1.5 py-1 text-right font-body text-[10px] font-semibold uppercase tracking-wider text-lo first:text-left" title={t.columns[i].title}>
                    {t.columns[i].title}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {t.rows.map((r, k) => (
                <tr key={k} className="border-t border-border">
                  {cols.map((i) => {
                    const v = r[i];
                    const negative = typeof v === 'number' && v < 0 && t.columns[i].name === 'sharpe';
                    return (
                      <td key={i} className={cn('truncate px-1.5 py-1 text-right font-data tabular-nums first:text-left', negative ? 'text-danger-ink' : 'text-hi')}>
                        {cell(v, t.columns[i].type)}
                      </td>
                    );
                  })}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
    </section>
  );
}
