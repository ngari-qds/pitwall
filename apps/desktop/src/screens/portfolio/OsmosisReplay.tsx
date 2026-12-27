import { useState } from 'react';
import { Button, Callout } from '@pitwall/ui';
import { Drawer } from '../../components/Drawer';

type Book = Record<string, number>;
type Observation = { date: string; pnl: Record<string, number> };
type Replay = { scope: string; october: Book; november: Book; observations: Observation[] };
type Result = { regime: string; days: number; october: string; november: string; equal: string };

const average = (x: number[]) => x.reduce((a, b) => a + b, 0) / x.length;
const variance = (x: number[]) => {
  const center = average(x);
  return average(x.map((n) => (n - center) ** 2));
};

function review(raw: unknown): { scope: string; rows: Result[] } {
  const input = raw as Partial<Replay> | null;
  const weights = (book?: Book) => {
    if (!book || typeof book !== 'object') throw new Error('Provide both original books as alpha IDs mapped to points.');
    const entries = Object.entries(book);
    if (!entries.length || entries.some(([id, points]) => !id || !Number.isInteger(points) || points <= 0)
      || entries.reduce((sum, [, points]) => sum + points, 0) !== 100_000) throw new Error('Each original book must contain positive whole points totaling 100,000.');
    return entries;
  };
  if (!input || typeof input.scope !== 'string' || !input.scope.trim() || !Array.isArray(input.observations)) {
    throw new Error('The file needs a scope and dated observations.');
  }
  const october = weights(input.october);
  const november = weights(input.november);
  const ids = [...new Set([...october, ...november].map(([id]) => id))];
  if (input.observations.some((day) => !day || typeof day.date !== 'string' || !/^\d{4}-\d{2}-\d{2}$/.test(day.date) || !day.pnl || typeof day.pnl !== 'object')) throw new Error('Each observation needs an ISO date and a PnL object.');
  const dates = new Set(input.observations.map((day) => day.date));
  if (dates.size !== input.observations.length) throw new Error('Remove duplicate dates from the replay file.');
  const common = input.observations.filter((day) => ids.every((id) => Number.isFinite(day.pnl[id]))).sort((a, b) => a.date.localeCompare(b.date));
  if (common.length < 147) throw new Error('Replay needs at least 147 dates with observed PnL for every alpha in both books.');
  const report: { regime: 'Low' | 'High' | 'Middle'; reference: number; values: number[]; pnl: Observation['pnl'] }[] = [];
  const weighted = (pnl: Observation['pnl'], book: [string, number][]) => book.reduce((sum, [id, points]) => sum + pnl[id] * points / 100_000, 0);
  for (let i = 126; i < common.length; i++) {
    const averageVariance = (n: number) => average(ids.map((id) => variance(common.slice(i - n, i).map((day) => day.pnl[id]))));
    const long = averageVariance(126);
    if (!(long > 0)) continue;
    const ratio = averageVariance(20) / long;
    const pnl = common[i].pnl;
    report.push({
      regime: ratio < 0.8 ? 'Low' : ratio > 1.25 ? 'High' : 'Middle',
      reference: average(ids.map((id) => pnl[id])),
      values: [weighted(pnl, october), weighted(pnl, november), average(november.map(([id]) => pnl[id]))],
      pnl,
    });
  }
  function weightedCorrelation(days: typeof report, book: [string, number][]) {
    if (days.length < 2) return '—';
    const columns = book.map(([id, points]) => {
      const series = days.map((day) => day.pnl[id]);
      const mean = average(series);
      return { points, centered: series.map((pnl) => pnl - mean), sd: Math.sqrt(variance(series)) };
    });
    let total = 0;
    let mass = 0;
    for (const [i, a] of columns.entries()) {
      if (!(a.sd > 0)) continue;
      for (const b of columns.slice(i + 1)) {
        if (!(b.sd > 0)) continue;
        const pair = a.points * b.points;
        const cov = average(a.centered.map((value, t) => value * b.centered[t]));
        total += pair * cov / (a.sd * b.sd);
        mass += pair;
      }
    }
    return mass ? (total / mass).toFixed(3) : '—';
  }
  const rows: Result[] = ['Low', 'High', 'Middle'].flatMap((regime) => {
    const days = report.filter((row) => row.regime === regime);
    const volatility = (i: number) => days.length >= 2 ? Math.sqrt(variance(days.map((row) => row.values[i]))).toFixed(4) : '—';
    return [
      { regime: `${regime} volatility · daily PnL SD`, days: days.length, october: volatility(0), november: volatility(1), equal: volatility(2) },
      { regime: `${regime} volatility · pairwise correlation`, days: days.length, october: weightedCorrelation(days, october), november: weightedCorrelation(days, november), equal: weightedCorrelation(days, november.map(([id]) => [id, 1])) },
    ];
  });
  const tail = [...report].sort((a, b) => a.reference - b.reference).slice(0, Math.ceil(report.length * 0.05));
  const loss = (i: number) => tail.length ? average(tail.map((row) => row.values[i])).toFixed(4) : '—';
  rows.push({ regime: 'Worst 5% days · mean PnL', days: tail.length, october: loss(0), november: loss(1), equal: loss(2) });
  return { scope: input.scope, rows };
}

export function OsmosisReplay({ onClose }: { onClose: () => void }) {
  const [result, setResult] = useState<ReturnType<typeof review> | null>(null);
  const [error, setError] = useState('');
  function downloadFormat() {
    const sample = {
      scope: 'USA D1',
      october: { first_alpha: 100000 },
      november: { second_alpha: 100000 },
      observations: [{ date: '2023-01-03', pnl: { first_alpha: 0.2, second_alpha: -0.1 } }],
    };
    const url = URL.createObjectURL(new Blob([JSON.stringify(sample, null, 2)], { type: 'application/json' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = 'osmosis-replay-format.json';
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
  return <Drawer open title="Historical allocation replay" subtitle="Compare earlier and later portfolios on identical dates" wide onClose={onClose}>
    <div className="grid gap-3">
      <p className="text-sm text-md">Import the original point weights and dated daily PnL for one region-delay scope. The replay uses the same dates for all three allocations and labels regimes using prior observations.</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="outline" onClick={downloadFormat}>Download import format</Button>
        <input type="file" accept=".json,application/json" aria-label="Import historical Osmosis books" onChange={async (event) => {
          const file = event.currentTarget.files?.[0];
          if (!file) return;
          setError('');
          setResult(null);
          try {
            if (file.size > 25 * 1024 * 1024) throw new Error('Import one scope per file, up to 25 MB.');
            setResult(review(JSON.parse(await file.text())));
          } catch (problem) { setError(problem instanceof Error ? problem.message : String(problem)); }
        }} />
      </div>
      {error ? <Callout tone="danger">{error}</Callout> : null}
      {result ? <>
        <h3 className="text-sm font-semibold text-hi">{result.scope}</h3>
        <table className="w-full text-left text-xs"><thead><tr>{['Measure', 'Days', 'Earlier', 'Later', 'Equal-weight later'].map((label) => <th key={label} className="p-2">{label}</th>)}</tr></thead>
          <tbody>{result.rows.map((row) => <tr key={row.regime} className="border-t border-border">{[row.regime, row.days, row.october, row.november, row.equal].map((value, i) => <td key={i} className="p-2">{value}</td>)}</tr>)}</tbody>
        </table>
        <p className="text-xs text-lo">Worst dates are measured on the equal-weight union of the two imported rosters. Results retain the units of the uploaded PnL.</p>
      </> : null}
    </div>
  </Drawer>;
}
