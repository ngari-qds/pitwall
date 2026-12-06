import { useEffect, useState } from 'react';
import { Callout, Card, Checkbox, NativeSelect, cn } from '@pitwall/ui';
import { api, errorMessage, type MarketRecord, type RecordStat, type YourRecord as Record } from '../../ipc';
import { useRemembered } from '../../lib/useRemembered';

const GROUPS: { key: keyof MarketRecord; label: string }[] = [
  { key: 'neutralization', label: 'Neutralization' },
  { key: 'decay', label: 'Decay' },
  { key: 'truncation', label: 'Truncation' },
  { key: 'datasets', label: 'Datasets' },
  { key: 'categories', label: 'Data categories' },
  { key: 'outerOperators', label: 'Outer operator' },
  { key: 'crowding', label: 'Researchers on its fields (fewest)' },
  { key: 'coverage', label: 'Coverage of its fields (lowest)' },
  { key: 'fieldCount', label: 'Data fields' },
  { key: 'fieldType', label: 'Field types' },
];

const fmt = (v: number | null) => (v == null ? '—' : v.toFixed(2));

function StatTable({ label, rows }: { label: string; rows: RecordStat[] }) {
  if (!rows.length) return null;
  const top = rows[0]?.score ?? 0;
  return (
    <div className="min-w-0 border border-border">
      <div className="border-b border-border bg-s2 px-2 py-1 text-[10px] font-semibold uppercase tracking-widest text-lo">{label}</div>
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
          {rows.slice(0, 6).map((r) => (
            <tr key={r.value} className={cn('border-t border-border', r.score === top && 'bg-accent/5')}>
              <td className="truncate px-2 py-0.5 font-data text-hi" title={r.value}>{r.value}</td>
              <td className="px-1 py-0.5 text-right font-data text-lo">{r.n}</td>
              <td className="px-1 py-0.5 text-right font-data">{fmt(r.fitness)}</td>
              <td className="px-1 py-0.5 text-right font-data" title={r.nOs ? `${r.nOs} alpha(s) with an out-of-sample Sharpe` : 'no out-of-sample Sharpe yet'}>{r.nOs ? `${fmt(r.osSharpe)} (${r.nOs})` : '—'}</td>
              <td className="px-2 py-0.5 text-right font-data">{r.score.toFixed(2)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/**
 * Your record: in each market, which settings, datasets, categories, structures, crowding and
 * coverage did best for you, from your submitted alphas, every number with its n. Scores pull small
 * groups toward the market's average and count out-of-sample Sharpe in once two alphas have one.
 * The Untapped Fields finder and the `untapped` data strategy rank fields with it.
 */
export function YourRecord() {
  const [submittedOnly, setSubmittedOnly] = useRemembered('data.record.submitted', true);
  const [market, setMarket] = useRemembered('data.record.market', '');
  const [record, setRecord] = useState<Record | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setRecord(null);
    api.yourRecord({ submittedOnly }).then((r) => { setRecord(r); setError(null); }).catch((e) => setError(errorMessage(e)));
  }, [submittedOnly]);
  const m = record?.markets.find((x) => x.market === market) ?? record?.markets[0];
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <Card className="flex shrink-0 flex-wrap items-end gap-3 p-3">
        <label className="grid gap-1">
          <span className="text-[10px] font-semibold uppercase tracking-widest text-lo">Market</span>
          <NativeSelect value={m?.market ?? ''} onChange={(e) => setMarket(e.target.value)} aria-label="Market" disabled={!record?.markets.length}>
            {(record?.markets ?? []).map((x) => <option key={x.market} value={x.market}>{x.market} · {x.alphas} alphas</option>)}
          </NativeSelect>
        </label>
        <Checkbox checked={submittedOnly} onChange={(e) => setSubmittedOnly(e.target.checked)} label="Submitted alphas only" />
        {m ? <span className="text-[11px] text-lo">{m.alphas} alpha(s), {m.withOs} with an out-of-sample Sharpe · the market's average fitness {m.prior.toFixed(2)}</span> : null}
      </Card>
      {error ? <Callout tone="danger" className="shrink-0 text-xs">{error}</Callout> : null}
      {record?.notes.map((n) => <Callout key={n} tone="gold" className="shrink-0 text-xs">{n}</Callout>)}
      {m ? (
        <div className="grid min-h-0 flex-1 auto-rows-min gap-3 overflow-y-auto md:grid-cols-2 xl:grid-cols-3">
          {GROUPS.map((g) => <StatTable key={g.key} label={g.label} rows={m[g.key] as RecordStat[]} />)}
        </div>
      ) : !error && !record ? <p className="text-xs text-lo">Reading your alphas…</p> : null}
    </div>
  );
}
