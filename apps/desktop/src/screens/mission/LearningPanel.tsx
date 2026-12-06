import { useEffect, useMemo, useState } from 'react';
import { Badge, Card, NativeSelect, Skeleton } from '@pitwall/ui';
import { TrendingDown, TrendingUp } from 'lucide-react';
import { api, errorMessage, type Learnings, type OperatorWin } from '../../ipc';
import { fmtInt } from '../../lib/format';
import { useRemembered } from '../../lib/useRemembered';
import { useScreenActive } from '../../lib/screenActive';

/** A metric's label and whether a win means it went up or down. */
const METRIC_LABEL: Record<string, string> = { sharpe: 'Sharpe', fitness: 'fitness', returns: 'returns', turnover: 'turnover (lower)', drawdown: 'drawdown (lower)' };
const rate = (w: OperatorWin) => (w.trials ? w.wins / w.trials : 0);

/**
 * What worked: the operator changes that improved an alpha, per region and data category, learned
 * from the research ledger (each simulated offspring against its parent). A record, not a guarantee
 * — where to start when you work a category or pyramid, and a dataset a model could be trained on.
 */
export function LearningPanel() {
  const screenActive = useScreenActive();
  const [region, setRegion] = useRemembered<string>('missions.learned.region', '');
  const [days, setDays] = useRemembered('missions.learned.days', 180);
  const [data, setData] = useState<Learnings | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!screenActive) return;
    let live = true;
    setData(null);
    api
      .learnings(region || null, days)
      .then((d) => live && (setData(d), setError(null)))
      .catch((e) => live && setError(errorMessage(e)));
    return () => {
      live = false;
    };
  }, [region, days, screenActive]);

  const byCategory = useMemo(() => {
    const m = new Map<string, OperatorWin[]>();
    for (const w of data?.wins ?? []) m.set(w.category, [...(m.get(w.category) ?? []), w]);
    return [...m.entries()].sort((a, b) => b[1].length - a[1].length);
  }, [data]);
  const harmsByCategory = useMemo(() => {
    const m = new Map<string, OperatorWin[]>();
    for (const w of data?.harms ?? []) m.set(w.category, [...(m.get(w.category) ?? []), w]);
    return [...m.entries()].sort((a, b) => b[1].length - a[1].length);
  }, [data]);
  const regions = useMemo(() => [...new Set((data?.wins ?? []).map((w) => w.region))].sort(), [data]);

  if (error) return <p className="p-3 text-sm text-danger-ink">{error}</p>;
  return (
    <div className="h-full overflow-y-auto pr-1">
      <Card className="p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="min-w-0">
            <h2 className="font-display text-lg font-bold uppercase tracking-wide text-hi">What worked</h2>
            <p className="text-[11px] text-lo">
              Operator changes that improved an alpha, by region and data category, from your research ledger. A record of what has helped — not a guarantee.
            </p>
          </div>
          <span className="flex items-center gap-2">
            <NativeSelect className="min-h-8 w-auto py-0 text-xs" value={region} onChange={(e) => setRegion(e.target.value)} aria-label="Region">
              <option value="">Every region</option>
              {regions.map((r) => (
                <option key={r} value={r}>
                  {r}
                </option>
              ))}
            </NativeSelect>
            <NativeSelect className="min-h-8 w-auto py-0 text-xs" value={days} onChange={(e) => setDays(Number(e.target.value))} aria-label="Window">
              <option value={90}>90 days</option>
              <option value={180}>180 days</option>
              <option value={365}>a year</option>
            </NativeSelect>
          </span>
        </div>

        {!data ? (
          <Skeleton className="mt-4 h-64" />
        ) : (
          <div className="mt-3 grid gap-3">
            <p className="text-[11px] text-lo">
              From {fmtInt(data.pairs)} offspring-and-parent pair(s){data.region ? ` in ${data.region}` : ''}. Each row: a change that improved a metric, how often it helped, and the average gain.
            </p>
            {byCategory.length === 0 ? (
              <p className="text-sm text-md">
                Nothing learned yet: breed from your alphas (Decorrelate or the Ladder) and, once the offspring are simulated, the changes that improved a metric show here.
              </p>
            ) : (
              byCategory.map(([category, wins]) => (
                <div key={category} className="grid gap-1.5">
                  <h3 className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">
                    {category} <span className="font-data normal-case tracking-normal text-mid">{wins.length}</span>
                  </h3>
                  <ul className="grid gap-1">
                    {wins
                      .slice()
                      .sort((a, b) => rate(b) - rate(a) || b.wins - a.wins)
                      .slice(0, 24)
                      .map((w, i) => (
                        <li key={`${w.fromOp}:${w.toOp}:${w.metric}:${i}`} className="flex flex-wrap items-center gap-2 border border-border px-2 py-1 text-xs">
                          <TrendingUp className="h-3.5 w-3.5 shrink-0 text-success-ink" aria-hidden="true" />
                          <span className="font-data text-hi">
                            {w.fromOp} <span className="text-lo">→</span> {w.toOp}
                          </span>
                          <Badge variant="neutral">{METRIC_LABEL[w.metric] ?? w.metric}</Badge>
                          <span className="font-data text-[11px] text-mid">
                            {w.wins}/{w.trials} ({Math.round(rate(w) * 100)}%)
                          </span>
                          <span className="font-data text-[11px] text-success-ink">+{w.avgGain.toFixed(2)} avg</span>
                          {region === '' ? <span className="ml-auto font-data text-[10px] text-lo">{w.region}</span> : null}
                        </li>
                      ))}
                  </ul>
                </div>
              ))
            )}
          </div>
        )}
      </Card>

      {data && harmsByCategory.length > 0 ? (
        <Card className="mt-3 p-4">
          <h2 className="font-display text-lg font-bold uppercase tracking-wide text-hi">What hurt</h2>
          <p className="text-[11px] text-lo">Operator changes that made a metric worse more often than better — what to avoid in this region and category. The record holds both sides of every modification.</p>
          <div className="mt-3 grid gap-3">
            {harmsByCategory.map(([category, harms]) => (
              <div key={category} className="grid gap-1.5">
                <h3 className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">
                  {category} <span className="font-data normal-case tracking-normal text-mid">{harms.length}</span>
                </h3>
                <ul className="grid gap-1">
                  {harms
                    .slice()
                    .sort((a, b) => rate(b) - rate(a) || b.wins - a.wins)
                    .slice(0, 24)
                    .map((w, i) => (
                      <li key={`${w.fromOp}:${w.toOp}:${w.metric}:${i}`} className="flex flex-wrap items-center gap-2 border border-border px-2 py-1 text-xs">
                        <TrendingDown className="h-3.5 w-3.5 shrink-0 text-danger-ink" aria-hidden="true" />
                        <span className="font-data text-hi">
                          {w.fromOp} <span className="text-lo">→</span> {w.toOp}
                        </span>
                        <Badge variant="neutral">{METRIC_LABEL[w.metric] ?? w.metric}</Badge>
                        <span className="font-data text-[11px] text-mid" title="How often it hurt the metric, out of how often it was tried">
                          {w.wins}/{w.trials} ({Math.round(rate(w) * 100)}%)
                        </span>
                        <span className="font-data text-[11px] text-danger-ink" title="Average size of the deterioration">−{w.avgGain.toFixed(2)} avg</span>
                        {region === '' ? <span className="ml-auto font-data text-[10px] text-lo">{w.region}</span> : null}
                      </li>
                    ))}
                </ul>
              </div>
            ))}
          </div>
        </Card>
      ) : null}
    </div>
  );
}
