import { useEffect, useState } from 'react';
import { Button, Card, Skeleton, cn } from '@pitwall/ui';
import { X } from 'lucide-react';
import { api, errorMessage, type Comparison } from '../../ipc';
import { Swatch } from './AlphaFacts';

const two = (v: number | null | undefined) => (v == null ? '—' : v.toFixed(2));
const pct = (v: number | null | undefined) => (v == null ? '—' : `${(v * 100).toFixed(1)}%`);

/**
 * Two to six alphas side by side, from the warehouse: BRAIN's in-sample figures, Sharpe by calendar
 * year from daily PnL, and the correlation of their daily PnL over the last four years they share
 * (0.7 and above marked: BRAIN refuses a submission that close to a submitted alpha).
 */
export function Compare({ ids, onClose, onOpen }: { ids: string[]; onClose: () => void; onOpen: (id: string) => void }) {
  const [c, setC] = useState<Comparison | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    api
      .alphasCompare(ids)
      .then((x) => live && setC(x))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [ids]);

  const rows: [string, (i: number) => string][] = c
    ? [
        ['Scope', (i) => [c.alphas[i].alpha.region, c.alphas[i].alpha.delay != null ? `D${c.alphas[i].alpha.delay}` : null, c.alphas[i].alpha.universe].filter(Boolean).join('·')],
        ['Neutralization', (i) => c.alphas[i].alpha.neutralization ?? '—'],
        ['Status', (i) => c.alphas[i].alpha.status ?? '—'],
        ['Sharpe', (i) => two(c.alphas[i].alpha.is?.sharpe)],
        ['Fitness', (i) => two(c.alphas[i].alpha.is?.fitness)],
        ['Turnover', (i) => pct(c.alphas[i].alpha.is?.turnover)],
        ['Returns', (i) => pct(c.alphas[i].alpha.is?.returns)],
        ['Drawdown', (i) => pct(c.alphas[i].alpha.is?.drawdown)],
        ['Margin', (i) => (c.alphas[i].alpha.is?.margin == null ? '—' : `${((c.alphas[i].alpha.is?.margin ?? 0) * 10_000).toFixed(2)}‱`)],
        ['Daily PnL', (i) => (c.alphas[i].pnlDays ? `${c.alphas[i].pnlDays} days` : 'not fetched')],
      ]
    : [];

  return (
    <Card className="grid gap-5 p-5">
      <div className="flex items-start justify-between gap-4">
        <div>
          <span className="mb-3 block h-px w-10 bg-accent" aria-hidden="true" />
          <h3 className="font-display text-2xl font-bold uppercase leading-none text-hi">Compare · {ids.length} alphas</h3>
          <p className="mt-1 text-xs text-md">From the warehouse: no request to BRAIN. Correlation and years need each alpha&apos;s daily PnL.</p>
        </div>
        <Button variant="ghost" size="icon" onClick={onClose} aria-label="Close the comparison">
          <X className="h-4 w-4" aria-hidden="true" />
        </Button>
      </div>
      {error ? <p className="text-sm text-danger-ink" role="alert">{error}</p> : null}
      {!c && !error ? <Skeleton className="h-64" /> : null}
      {c ? (
        <>
          <table className="w-full table-fixed border-collapse text-xs">
            <thead>
              <tr>
                <th className="w-32 border-b border-border px-2 py-1.5 text-left font-body text-[10px] font-semibold uppercase tracking-widest text-lo" />
                {c.alphas.map((a) => (
                  <th key={a.alpha.alphaId} className="border-b border-border px-2 py-1.5 text-right">
                    <button type="button" className="ah-focus-ring inline-flex max-w-full items-center gap-1.5 font-data text-xs text-hi hover:text-accent-ink" onClick={() => onOpen(a.alpha.alphaId)} title={a.alpha.name ?? `Open ${a.alpha.alphaId}`}>
                      <Swatch color={a.alpha.color} />
                      <span className="truncate">{a.alpha.alphaId}</span>
                    </button>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map(([k, f]) => (
                <tr key={k} className="border-b border-border/60">
                  <th className="px-2 py-1 text-left font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{k}</th>
                  {c.alphas.map((a, i) => (
                    <td key={a.alpha.alphaId} className="truncate px-2 py-1 text-right font-data text-hi">
                      {f(i)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>

          <div className="grid gap-5 lg:grid-cols-2">
            <section aria-label="Daily PnL correlation">
              <h4 className="mb-1 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Daily PnL correlation · last 4 years</h4>
              <table className="w-full table-fixed border-collapse text-xs">
                <tbody>
                  {c.alphas.map((a, i) => (
                    <tr key={a.alpha.alphaId}>
                      <th className="w-28 truncate px-1 py-1 text-left font-data text-[11px] font-normal text-md">{a.alpha.alphaId}</th>
                      {c.correlation[i].map((r, j) => {
                        const high = i !== j && r != null && Math.abs(r) >= 0.7;
                        return (
                          <td key={j} className={cn('border border-border px-1 py-1 text-center font-data', i === j ? 'text-lo' : high ? 'bg-danger/10 font-semibold text-danger-ink' : 'text-hi')} title={i === j ? undefined : `${a.alpha.alphaId} and ${c.alphas[j].alpha.alphaId}`}>
                            {i === j ? '·' : r == null ? '—' : r.toFixed(2)}
                          </td>
                        );
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </section>
            <section aria-label="Sharpe by year">
              <h4 className="mb-1 font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Sharpe by year · from daily PnL</h4>
              {c.years.length === 0 ? (
                <p className="text-xs text-md">No daily PnL among them yet: fetch it from the Alphas list (Sync PnL) or each alpha&apos;s page.</p>
              ) : (
                <div className="overflow-x-auto">
                  <table className="w-full border-collapse text-xs">
                    <thead>
                      <tr>
                        <th className="px-1 py-1" />
                        {c.years.map((y) => (
                          <th key={y} className="px-1 py-1 text-right font-data text-[10px] font-normal text-lo">
                            {y}
                          </th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {c.alphas.map((a) => (
                        <tr key={a.alpha.alphaId} className="border-t border-border/60">
                          <th className="truncate px-1 py-1 text-left font-data text-[11px] font-normal text-md">{a.alpha.alphaId}</th>
                          {c.years.map((y) => {
                            const s = a.years.find((x) => x.year === y)?.sharpe;
                            return (
                              <td key={y} className={cn('px-1 py-1 text-right font-data', s == null ? 'text-lo' : s < 0 ? 'text-danger-ink' : 'text-hi')}>
                                {s == null ? '—' : s.toFixed(2)}
                              </td>
                            );
                          })}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </section>
          </div>
        </>
      ) : null}
    </Card>
  );
}
