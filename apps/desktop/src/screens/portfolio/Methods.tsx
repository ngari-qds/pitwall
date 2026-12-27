import { useMemo } from 'react';
import { Badge, cn } from '@pitwall/ui';
import type { OsmosisFold, OsmosisMethodResult } from '../../ipc';
import { fmtInt } from '../../lib/format';

export const num = (x: number | null | undefined, d = 2) => (x == null || !Number.isFinite(x) ? '—' : x.toFixed(d));
export const pct = (x: number | null | undefined) => (x == null ? '—' : `${Math.round(x * 100)}%`);

/** Every method as a compact card: its numbers at a glance, the main and the recommended one marked. */
export function MethodCards({ results, recommended, selected, onSelect }: { results: OsmosisMethodResult[]; recommended: number | null; selected: number | null; onSelect: (i: number) => void }) {
  return (
    <ul className="grid gap-2 md:grid-cols-2" role="radiogroup" aria-label="Methods">
      {results.map((r, i) => {
        const d = r.allocation?.diagnostics;
        const november = r.label.startsWith('Pitwall Allocation Review');
        const stats: [string, string, string][] = [
          ['Two years', num(d?.sharpe), 'Annualised Sharpe of the weighted book over the two-year window'],
          ['Recent', num(r.recentSharpe), 'Over the last six months'],
          ['Test', num(d?.testSharpe), 'The optimised weights on the held-out test period'],
          [november ? 'Allocation review baseline' : 'Equal risk', num(d?.baselineTestSharpe), 'Baseline Sharpe on the same test period'],
          ['Moves', pct(r.moved), 'Share of points that would move this week'],
          ['Alphas', r.allocation ? `${r.allocation.points.length}` : '—', 'Alphas holding points'],
          ['Inner ρ', num(r.innerCorrelation), 'Mean pairwise correlation of the chosen alphas — lower is a more diverse book'],
        ];
        return (
          <li key={i}>
            <button
              type="button"
              role="radio"
              aria-checked={selected === i}
              onClick={() => onSelect(i)}
              className={cn('ah-focus-ring grid w-full gap-2 border p-3 text-left', selected === i ? 'border-accent bg-accent/5' : 'border-border hover:border-border-hi')}
            >
              <span className="flex flex-wrap items-center gap-2">
                <span className="text-sm text-hi">{r.label}</span>
                {r.method.kind === 'optimised2y' ? <Badge variant="accent">main</Badge> : null}
                {i === recommended ? <Badge variant="success">recommended</Badge> : null}
                {d?.accepted === false ? <Badge variant="gold">not trusted</Badge> : null}
              </span>
              {d?.folds && d.folds.length > 1 ? <WalkForward folds={d.folds} /> : null}
              {r.error ? (
                <span className="text-xs text-danger-ink">{r.error}</span>
              ) : (
                <span className="grid grid-cols-3 gap-x-3 gap-y-1">
                  {stats.map(([label, value, title]) => (
                    <span key={label} className="grid" title={title}>
                      <span className="font-body text-[10px] uppercase tracking-widest text-lo">{label}</span>
                      <span className="font-data text-xs text-hi">{value}</span>
                    </span>
                  ))}
                </span>
              )}
            </button>
          </li>
        );
      })}
    </ul>
  );
}

const month = (day: number) => new Date(day * 86_400_000).toISOString().slice(0, 7);

/** The optimiser's walk-forward: each six-month test period, its Sharpe against equal risk's. */
function WalkForward({ folds }: { folds: OsmosisFold[] }) {
  const wins = folds.filter((f) => f.testSharpe >= f.baselineSharpe).length;
  return (
    <span className="grid gap-1" title="Weights fitted only on the days before each test period, judged on it; equal risk fitted on the same days">
      <span className="font-body text-[10px] uppercase tracking-widest text-lo">
        Walk-forward · ahead in {wins} of {folds.length}
      </span>
      <span className="flex flex-wrap gap-1">
        {[...folds].reverse().map((f) => {
          const ahead = f.testSharpe >= f.baselineSharpe;
          return (
            <span key={f.from} className={cn('border px-1.5 py-0.5 font-data text-[10px]', ahead ? 'border-success/40 text-success-ink' : 'border-border text-lo')} title={`${month(f.from)} to ${month(f.to)}: ${num(f.testSharpe)} vs equal risk ${num(f.baselineSharpe)} (fitted on ${fmtInt(f.fitDays)} days)`}>
              {month(f.from)} {num(f.testSharpe)}/{num(f.baselineSharpe)}
            </span>
          );
        })}
      </span>
    </span>
  );
}

/** One hue for the new points; a thin marker shows what each alpha holds now. */
export function AllocationBars({ r, current }: { r: OsmosisMethodResult; current: Map<string, number> }) {
  const rows = useMemo(() => [...(r.allocation?.points ?? [])].sort((a, b) => b[1] - a[1]), [r]);
  const top = Math.max(1, ...rows.map(([, p]) => p), ...[...current.values()]);
  return (
    <div className="grid gap-1.5" role="table" aria-label="Allocation">
      {rows.map(([id, p]) => {
        const now = current.get(id) ?? 0;
        return (
          <div key={id} className="grid grid-cols-[6.5rem_minmax(0,1fr)_6.5rem] items-center gap-3 sm:grid-cols-[8rem_minmax(0,1fr)_9rem]" role="row">
            <span className="truncate font-data text-xs text-hi" role="rowheader" title={id}>{id}</span>
            <div className="relative h-2.5 bg-s2" role="cell" aria-hidden="true">
              <div className="h-full bg-accent" style={{ width: `${(p / top) * 100}%` }} />
              {now ? <div className="absolute -top-1 h-[18px] w-0.5 bg-hi" style={{ left: `calc(${(now / top) * 100}% - 1px)` }} title={`now ${fmtInt(now)}`} /> : null}
            </div>
            <span className="truncate text-right font-data text-xs text-md" role="cell">
              {fmtInt(p)} <span className="text-lo">{now ? `(now ${fmtInt(now)})` : '(new)'}</span>
            </span>
          </div>
        );
      })}
    </div>
  );
}

export function ContributionTable({ result }: { result: OsmosisMethodResult }) {
  const evidence = result.contribution;
  return <div className="grid gap-1">
    <h3 className="text-sm text-hi">Out-of-sample contribution</h3>
    {!evidence?.rows.length ? <p className="text-xs text-lo">Requires two allocated alphas with known out-of-sample start dates and at least 63 shared daily observations.</p> : <>
      <p className="text-xs text-lo">{evidence.commonOsDays} shared out-of-sample days. The deltas compare this allocation with removing each alpha and redistributing its points proportionally. Positive Sharpe and negative drawdown deltas are favorable.</p>
      <div className="overflow-x-auto"><table className="w-full text-left text-xs">
        <thead><tr>{['Alpha', 'Sharpe Δ', 'Drawdown Δ', 'Concentration Δ', '63-day wins'].map((label) => <th key={label} scope="col" className="p-1">{label}</th>)}</tr></thead>
        <tbody>{evidence.rows.map((row) => <tr key={row.alphaId} className="border-t border-border font-data">
          <th scope="row" className="p-1 font-normal">{row.alphaId}</th><td className="p-1">{num(row.sharpeDelta)}</td><td className="p-1">{num(row.drawdownDelta)}</td><td className="p-1">{num(row.concentrationDelta, 3)}</td><td className="p-1">{row.positiveWindows}/{row.windows}</td>
        </tr>)}</tbody>
      </table></div>
    </>}
  </div>;
}
