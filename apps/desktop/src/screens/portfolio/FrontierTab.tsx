import { useEffect, useMemo, useRef, useState } from 'react';
import { Callout, Card, Checkbox } from '@pitwall/ui';
import { api, errorMessage, type Frontier, type OsmosisScope } from '../../ipc';

const W_MIN = 320;
const H = 300;
const PAD = { l: 52, r: 16, t: 14, b: 36 };

/**
 * The efficient frontier of a scope's live alphas, from their daily PnL: long-only portfolios
 * (as Osmosis points can't be negative) from minimum risk to maximum PnL, the tangency portfolio
 * (the highest Sharpe on it), each alpha alone and the equal-weight book; and a greedy best n, the
 * alphas that, added one at a time, most raise an equal-weight book's Sharpe.
 */
export function FrontierTab({ scope }: { scope: OsmosisScope | null }) {
  const [f, setF] = useState<Frontier | null | undefined>(undefined);
  const [error, setError] = useState<string | null>(null);
  const [includeSuper, setIncludeSuper] = useState(false);
  const [hover, setHover] = useState<{ x: number; y: number; text: string } | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(640);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(Math.max(W_MIN, el.clientWidth)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => {
    if (!scope) return;
    setF(undefined);
    api.osmosisFrontier(scope.scope, includeSuper).then((x) => { setF(x); setError(null); }).catch((e) => setError(errorMessage(e)));
  }, [scope?.label, includeSuper]); // eslint-disable-line react-hooks/exhaustive-deps

  const geo = useMemo(() => {
    if (!f) return null;
    const pts = [...f.frontier, ...f.singles, ...(f.tangency ? [f.tangency] : []), ...(f.equalWeight ? [f.equalWeight] : [])];
    const maxV = Math.max(...pts.map((p) => p.vol)) * 1.08 || 1;
    const minR = Math.min(0, ...pts.map((p) => p.ret));
    const maxR = Math.max(...pts.map((p) => p.ret)) * 1.08 || 1;
    const x = (v: number) => PAD.l + (v / maxV) * (width - PAD.l - PAD.r);
    const y = (r: number) => PAD.t + (1 - (r - minR) / (maxR - minR || 1)) * (H - PAD.t - PAD.b);
    return { x, y, maxV, minR, maxR };
  }, [f, width]);

  const money = (v: number) => {
    const a = Math.abs(v);
    if (a >= 1e6) return `${(v / 1e6).toFixed(1)}M`;
    if (a >= 1e3) return `${(v / 1e3).toFixed(0)}k`;
    if (a >= 10 || a === 0) return v.toFixed(0);
    return v.toFixed(a >= 1 ? 1 : 3);
  };
  const ticks = (lo: number, hi: number) => Array.from({ length: 5 }, (_, i) => lo + ((hi - lo) * i) / 4);

  return (
    <div className="grid h-full min-h-0 grid-rows-[minmax(0,1fr)] gap-3 xl:grid-cols-[minmax(0,3fr)_minmax(260px,1fr)]">
      <Card className="flex min-h-0 flex-col gap-2 p-3">
        <div className="flex shrink-0 flex-wrap items-center gap-3">
          <span className="text-[11px] font-semibold uppercase tracking-widest text-hi">Efficient frontier{scope ? ` · ${scope.label}` : ''}</span>
          {f ? <span className="text-[11px] text-lo">{f.ids.length} alphas over {f.days} shared days</span> : null}
          <Checkbox className="ml-auto" checked={includeSuper} onChange={(e) => setIncludeSuper(e.target.checked)} label="Include SuperAlphas" />
        </div>
        {error ? <Callout tone="danger" className="text-xs">{error}</Callout> : null}
        {f === null ? <Callout tone="gold" className="text-xs">Too little shared daily PnL: the frontier needs at least two alphas sharing 60 days. Fetch this region's PnL on the Data screen.</Callout> : null}
        <div ref={box} className="relative min-h-0 flex-1">
          {f && geo ? (
            <>
              <svg width={width} height={H} role="img" aria-label="Efficient frontier: annualised PnL against its volatility" onPointerLeave={() => setHover(null)}>
                {ticks(geo.minR, geo.maxR).map((t) => (
                  <g key={`y${t}`}>
                    <line x1={PAD.l} x2={width - PAD.r} y1={geo.y(t)} y2={geo.y(t)} className="stroke-border" strokeWidth={1} />
                    <text x={PAD.l - 6} y={geo.y(t) + 3} textAnchor="end" className="fill-lo text-[10px]">{money(t)}</text>
                  </g>
                ))}
                {ticks(0, geo.maxV).map((t) => (
                  <text key={`x${t}`} x={geo.x(t)} y={H - PAD.b + 14} textAnchor="middle" className="fill-lo text-[10px]">{money(t)}</text>
                ))}
                <text x={(PAD.l + width - PAD.r) / 2} y={H - 4} textAnchor="middle" className="fill-lo text-[10px]">Volatility of annual PnL</text>
                <text x={12} y={(PAD.t + H - PAD.b) / 2} textAnchor="middle" transform={`rotate(-90 12 ${(PAD.t + H - PAD.b) / 2})`} className="fill-lo text-[10px]">Annual PnL</text>
                <path d={f.frontier.map((p, i) => `${i ? 'L' : 'M'}${geo.x(p.vol).toFixed(1)},${geo.y(p.ret).toFixed(1)}`).join('')} fill="none" className="stroke-chart-1" strokeWidth={2} />
                {f.singles.map((p, i) => (
                  <circle key={f.ids[i]} cx={geo.x(p.vol)} cy={geo.y(p.ret)} r={4.5} className="fill-lo stroke-s1" strokeWidth={2} onPointerEnter={() => setHover({ x: geo.x(p.vol), y: geo.y(p.ret), text: `${f.ids[i]} alone · Sharpe ${p.sharpe.toFixed(2)}` })} />
                ))}
                {f.equalWeight ? (
                  <rect x={geo.x(f.equalWeight.vol) - 5} y={geo.y(f.equalWeight.ret) - 5} width={10} height={10} className="fill-md stroke-s1" strokeWidth={2} onPointerEnter={() => setHover({ x: geo.x(f.equalWeight!.vol), y: geo.y(f.equalWeight!.ret), text: `Equal weight · Sharpe ${f.equalWeight!.sharpe.toFixed(2)}` })} />
                ) : null}
                {f.tangency ? (
                  <circle cx={geo.x(f.tangency.vol)} cy={geo.y(f.tangency.ret)} r={6.5} className="fill-gold stroke-s1" strokeWidth={2} onPointerEnter={() => setHover({ x: geo.x(f.tangency!.vol), y: geo.y(f.tangency!.ret), text: `Tangency (highest Sharpe) · ${f.tangency!.sharpe.toFixed(2)}` })} />
                ) : null}
              </svg>
              {hover ? (
                <div className="pointer-events-none absolute z-10 border border-border bg-s1 px-2 py-1 text-[11px] text-hi shadow" style={{ left: Math.min(width - 200, hover.x + 10), top: Math.max(0, hover.y - 30) }}>{hover.text}</div>
              ) : null}
              <div className="mt-1 flex flex-wrap gap-4 text-[11px] text-md" aria-label="Legend">
                <span className="inline-flex items-center gap-1.5"><span className="inline-block h-0.5 w-4 bg-chart-1" /> Frontier (long-only)</span>
                <span className="inline-flex items-center gap-1.5"><span className="inline-block h-2.5 w-2.5 rounded-full bg-gold" /> Tangency</span>
                <span className="inline-flex items-center gap-1.5"><span className="inline-block h-2.5 w-2.5 bg-md" /> Equal weight</span>
                <span className="inline-flex items-center gap-1.5"><span className="inline-block h-2 w-2 rounded-full bg-lo" /> Each alpha alone</span>
              </div>
            </>
          ) : f === undefined && !error ? <p className="text-xs text-lo">Working out the frontier…</p> : null}
        </div>
      </Card>
      <Card className="flex min-h-0 flex-col gap-2 p-3">
        <span className="text-[11px] font-semibold uppercase tracking-widest text-hi">Best n, added greedily</span>
        <p className="text-[11px] text-lo">Start from the best alpha alone; add whichever raises the equal-weight book's Sharpe most. Where the line stops rising is about how many the book needs.</p>
        <div className="min-h-0 flex-1 overflow-y-auto border border-border">
          <table className="w-full text-[11px]">
            <thead className="sticky top-0 bg-s2 text-left text-lo"><tr><th className="px-2 py-1 font-normal">n</th><th className="px-2 py-1 font-normal">Added</th><th className="px-2 py-1 text-right font-normal">Sharpe</th></tr></thead>
            <tbody>
              {(f?.bestN ?? []).map((b, i, all) => (
                <tr key={b.added} className="border-t border-border">
                  <td className="px-2 py-1 font-data text-lo">{b.n}</td>
                  <td className="max-w-0 truncate px-2 py-1 font-data text-hi">{b.added}</td>
                  <td className="px-2 py-1 text-right font-data">{b.sharpe.toFixed(2)}{i > 0 && b.sharpe < all[i - 1].sharpe ? <span className="text-lo"> ↓</span> : null}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {f?.tangency ? <p className="text-[11px] text-lo">Tangency weights: {f.ids.map((id, i) => ({ id, w: f.tangency!.weights[i] })).filter((x) => x.w > 0.005).sort((a, b) => b.w - a.w).slice(0, 6).map((x) => `${x.id} ${Math.round(x.w * 100)}%`).join(' · ')}</p> : null}
      </Card>
    </div>
  );
}
