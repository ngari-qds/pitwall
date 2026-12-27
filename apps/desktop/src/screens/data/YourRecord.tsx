import { useEffect, useState } from 'react';
import { Button, Callout, Card, Checkbox, Field, Input, NativeSelect, cn } from '@pitwall/ui';
import { api, errorMessage, type MarketRecord, type RecordStat, type YourRecord as Record } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';
import { openAlpha } from '../../lib/intent';

const GROUPS: { key: keyof MarketRecord; label: string }[] = [
  { key: 'neutralization', label: 'Neutralization' },
  { key: 'decay', label: 'Decay' },
  { key: 'truncation', label: 'Truncation' },
  { key: 'datasets', label: 'Datasets' },
  { key: 'categories', label: 'Data categories' },
  { key: 'outerOperators', label: 'Outer operator' },
  { key: 'operators', label: 'All parsed operators' },
  { key: 'fields', label: 'Individual data fields' },
  { key: 'crowding', label: 'Researchers on its fields (fewest)' },
  { key: 'coverage', label: 'Coverage of its fields (lowest)' },
  { key: 'fieldCount', label: 'Data fields' },
  { key: 'fieldType', label: 'Field types' },
];

const fmt = (v: number | null) => (v == null ? '—' : v.toFixed(2));

function StatTable({ label, rows }: { label: string; rows: RecordStat[] }) {
  const [expanded, setExpanded] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  if (!rows.length) return null;
  const top = rows[0]?.score ?? 0;
  const detail = rows.find((r) => r.value === selected);
  return (
    <Card padded={false} className="min-w-0 overflow-hidden">
      <div className="flex items-center justify-between gap-2 border-b border-border bg-s2 px-2 py-1 text-xs font-semibold text-hi">
        {label}
        {rows.length > 6 ? <button type="button" className="ah-focus-ring text-xs font-normal text-accent-ink" onClick={() => setExpanded(!expanded)} aria-expanded={expanded}>{expanded ? 'Show six' : `Show ${rows.length}`}</button> : null}
      </div>
      <table className="w-full table-fixed text-[11px]">
        <thead className="text-left text-lo">
          <tr>
            <th className="px-2 py-0.5 font-normal" />
            <th className="w-9 px-1 py-0.5 text-right font-normal">n</th>
            <th className="w-14 px-1 py-0.5 text-right font-normal">Fitness</th>
            <th className="w-20 px-1 py-0.5 text-right font-normal">OS Sharpe</th>
            <th className="w-12 px-2 py-0.5 text-right font-normal">Score</th>
          </tr>
        </thead>
        <tbody>
          {rows.slice(0, expanded ? rows.length : 6).map((r) => (
            <tr key={r.value} className={cn('border-t border-border', r.score === top && 'bg-accent/5')}>
              <td className="truncate px-2 py-0.5 font-data text-hi" title={r.value}>{r.sampleIds?.length ? <button type="button" className="ah-focus-ring max-w-full truncate text-left text-accent-ink" aria-expanded={selected === r.value} onClick={() => setSelected(selected === r.value ? null : r.value)}>{r.value}</button> : r.value}</td>
              <td className="px-1 py-0.5 text-right font-data text-lo">{r.n}</td>
              <td className="px-1 py-0.5 text-right font-data">{fmt(r.fitness)}</td>
              <td className="px-1 py-0.5 text-right font-data" title={r.nOs ? `${r.nOs} alpha(s) with an out-of-sample Sharpe` : 'no out-of-sample Sharpe yet'}>{r.nOs ? `${fmt(r.osSharpe)} (${r.nOs})` : '—'}</td>
              <td className="px-2 py-0.5 text-right font-data">{r.score.toFixed(2)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {detail?.sampleIds?.length ? <div className="flex flex-wrap items-center gap-1 border-t border-border p-2">
        <span className="text-xs text-lo">{detail.sampleIds.length} of {detail.n} · mean IS Sharpe {fmt(detail.sharpe)}</span>
        {detail.sampleIds.map((id) => <Button key={id} size="sm" variant="ghost" className="min-h-6 px-1.5 font-data normal-case" onClick={() => openAlpha(id)}>{id}</Button>)}
      </div> : null}
    </Card>
  );
}

/**
 * Your record: in each market, which settings, datasets, categories, structures, crowding and
 * coverage did best for you, from your submitted alphas, every number with its n. Scores pull small
 * groups toward the market's average and count out-of-sample Sharpe in once two alphas have one.
 * The Untapped Fields finder and the `untapped` data strategy rank fields with it.
 */
export function YourRecord() {
  const [kind, setKind] = useRemembered<'REGULAR' | 'SUPER'>('data.record.kind', 'REGULAR');
  const [submittedOnly, setSubmittedOnly] = useRemembered('data.record.submitted', true);
  const [market, setMarket] = useRemembered('data.record.market', '');
  const [dates, setDates] = useRemembered('data.record.dates', { from: '', through: '' });
  const [record, setRecord] = useState<Record | null>(null);
  const [error, setError] = useState<string | null>(null);
  const invalidDates = Boolean(dates.from && dates.through && dates.from > dates.through);
  useEffect(() => {
    if (invalidDates) return;
    let active = true;
    setRecord(null);
    setError(null);
    api.yourRecord({ kind, submittedOnly, submittedFrom: dates.from || null, submittedThrough: dates.through || null }).then((r) => {
      if (active) setRecord(r);
    }).catch((e) => { if (active) setError(errorMessage(e)); });
    return () => { active = false; };
  }, [kind, submittedOnly, dates.from, dates.through, invalidDates]);
  const m = record?.markets.find((x) => x.market === market) ?? record?.markets[0];
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <Card className="flex shrink-0 flex-wrap items-end gap-3 p-3">
        <Field label="Alpha type"><NativeSelect value={kind} onChange={(e) => setKind(e.target.value as 'REGULAR' | 'SUPER')}>
          <option value="REGULAR">Regular alphas</option><option value="SUPER">SuperAlphas</option>
        </NativeSelect></Field>
        <label className="grid gap-1">
          <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Market</span>
          <NativeSelect value={m?.market ?? ''} onChange={(e) => setMarket(e.target.value)} aria-label="Market" disabled={!record?.markets.length}>
            {(record?.markets ?? []).map((x) => <option key={x.market} value={x.market}>{x.market} · {x.alphas} alphas</option>)}
          </NativeSelect>
        </label>
        <Field label="Submitted from"><Input type="date" value={dates.from} max={dates.through || undefined} onChange={(e) => setDates({ ...dates, from: e.target.value })} /></Field>
        <Field label="Submitted through"><Input type="date" value={dates.through} min={dates.from || undefined} onChange={(e) => setDates({ ...dates, through: e.target.value })} /></Field>
        <Checkbox checked={submittedOnly || Boolean(dates.from || dates.through)} disabled={Boolean(dates.from || dates.through)} onChange={(e) => setSubmittedOnly(e.target.checked)} label="Submitted alphas only" />
        {m ? <span className="text-[11px] text-lo">{m.alphas} alpha(s), {m.withOs} with an out-of-sample Sharpe · the market's average fitness {m.prior.toFixed(2)}</span> : null}
      </Card>
      {invalidDates ? <Callout tone="danger" className="shrink-0 text-xs">Choose an end date on or after the start date.</Callout> : null}
      {error ? <Callout tone="danger" className="shrink-0 text-xs">{error}</Callout> : null}
      {record?.notes.map((n) => <Callout key={n} tone="gold" className="shrink-0 text-xs">{n}</Callout>)}
      {m && !invalidDates ? (
        <div className="grid min-h-0 flex-1 auto-rows-min gap-3 overflow-y-auto md:grid-cols-2 xl:grid-cols-3">
          {GROUPS.map((g) => <StatTable key={`${m.market}:${g.key}`} label={g.label} rows={m[g.key] as RecordStat[]} />)}
        </div>
      ) : !error && !record ? <p className="text-xs text-lo">Reading your alphas…</p> : null}
    </div>
  );
}
