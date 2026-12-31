import { useEffect, useMemo, useState } from 'react';
import { Badge, Button, Callout, Card, Checkbox, NativeSelect, Skeleton, cn } from '@pitwall/ui';
import { api, errorMessage, type PoolMap } from '../../ipc';
import { divergingColor, divergingStops } from '../../lib/chartColors';
import { Drawer } from '../../components/Drawer';
import { ExperimentEvidence } from '../../components/ExperimentEvidence';

const THRESHOLDS = [0.3, 0.4, 0.5, 0.6, 0.7, 0.8];

/**
 * The pool map: your live alphas in one region and delay, clustered by the correlation of their
 * daily PnL. The heatmap puts correlated alphas next to each other, so a crowded corner (several
 * alphas that move together: one idea counted several times) shows as a red block on the diagonal.
 */
export function PoolMapTab({ region, delay }: { region: string; delay: number }) {
  const [map, setMap] = useState<PoolMap | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [threshold, setThreshold] = useState(0.5);
  const [all, setAll] = useState(false);
  const [hover, setHover] = useState<{ i: number; j: number; x: number; y: number } | null>(null);
  const [focus, setFocus] = useState<number | null>(null);
  const [pair, setPair] = useState<{ original: string; candidate: string } | null>(null);

  useEffect(() => {
    setMap(null);
    let live = true;
    api
      .strategyPoolMap({ region, delay, threshold, includeUnsubmitted: all })
      .then((m) => {
        if (!live) return;
        setMap(m);
        setError(null);
      })
      .catch((e) => { if (live) setError(errorMessage(e)); });
    return () => { live = false; };
  }, [region, delay, threshold, all]);

  const n = map?.alphas.length ?? 0;
  const cell = Math.max(6, Math.min(26, Math.floor(480 / Math.max(1, n))));
  const side = cell * n;
  // Contiguous runs of each cluster along the heatmap order, for the outlines on the diagonal.
  const blocks = useMemo(() => {
    if (!map) return [];
    const out: { cluster: number; start: number; end: number }[] = [];
    map.alphas.forEach((a, i) => {
      const last = out[out.length - 1];
      if (last && last.cluster === a.cluster) last.end = i;
      else out.push({ cluster: a.cluster, start: i, end: i });
    });
    return out.filter((b) => b.end > b.start);
  }, [map]);
  const stops = divergingStops();

  if (error) return <Callout tone="gold">{error}</Callout>;
  if (!map) return <Skeleton className="h-96" />;
  if (n < 2) {
    return (
      <Callout tone="accent" title="Not enough alphas with daily PnL here">
        The map needs two or more of your alphas in {region} · D{delay} with daily PnL. Fetch your submitted alphas (with PnL) on the Data screen.
        {map.withoutPnl.length ? ` ${map.withoutPnl.length} alpha(s) here have no PnL yet.` : ''}
      </Callout>
    );
  }
  const crowded = map.clusters.filter((c) => c.crowded);
  const a = hover ? map.alphas[hover.i] : null;
  const b = hover ? map.alphas[hover.j] : null;
  const rho = hover ? map.matrix[hover.i * n + hover.j] : null;

  return (
    <div className="grid gap-4">
      <div className="grid min-w-0 gap-4 xl:grid-cols-[auto_minmax(0,1fr)]">
        <Card className="min-w-0 overflow-x-auto p-4">
          <div className="mb-2 flex flex-wrap items-center gap-3">
            <label className="flex items-center gap-2 text-xs text-md">
              Cluster at ρ ≥
              <NativeSelect className="min-h-8 w-20 py-0.5 text-xs" value={threshold} onChange={(e) => setThreshold(Number(e.target.value))} aria-label="Clustering threshold">
                {THRESHOLDS.map((t) => (
                  <option key={t} value={t}>
                    {t.toFixed(1)}
                  </option>
                ))}
              </NativeSelect>
            </label>
            <Checkbox className="min-h-8 text-xs" label="Unsubmitted too" checked={all} onChange={(e) => setAll(e.target.checked)} />
          </div>
          <div className="relative" style={{ width: side, height: side }} onMouseLeave={() => setHover(null)}>
            <svg width={side} height={side} role="img" aria-label={`Correlation heatmap of ${n} alphas in ${region} delay ${delay}`}>
              {map.alphas.map((_, i) =>
                map.alphas.map((__, j) => {
                  const v = map.matrix[i * n + j];
                  const dim = focus != null && map.alphas[i].cluster !== focus && map.alphas[j].cluster !== focus;
                  return (
                    <rect
                      key={`${i}-${j}`}
                      x={j * cell}
                      y={i * cell}
                      width={cell}
                      height={cell}
                      fill={v == null ? 'transparent' : divergingColor(v)}
                      opacity={dim ? 0.35 : 1}
                      onMouseEnter={() => setHover({ i, j, x: j * cell, y: i * cell })}
                      onClick={() => { if (i !== j) setPair({ original: map.alphas[i].alphaId, candidate: map.alphas[j].alphaId }); }}
                    />
                  );
                }),
              )}
              {blocks.map((bl) => (
                <rect
                  key={`b${bl.start}`}
                  x={bl.start * cell + 0.75}
                  y={bl.start * cell + 0.75}
                  width={(bl.end - bl.start + 1) * cell - 1.5}
                  height={(bl.end - bl.start + 1) * cell - 1.5}
                  fill="none"
                  className="stroke-[rgb(var(--twc-hi))]"
                  strokeWidth={map.clusters[bl.cluster]?.crowded ? 2 : 1}
                  strokeDasharray={map.clusters[bl.cluster]?.crowded ? undefined : '3 2'}
                  pointerEvents="none"
                />
              ))}
              {hover ? <rect x={hover.x} y={hover.y} width={cell} height={cell} fill="none" className="stroke-[rgb(var(--twc-hi))]" strokeWidth={2} pointerEvents="none" /> : null}
            </svg>
            {hover && a && b ? (
              <div
                className="pointer-events-none absolute z-10 min-w-40 border border-border bg-s1 px-2.5 py-1.5 text-[11px] shadow-card"
                style={{ left: Math.min(hover.x + cell + 8, side - 150), top: Math.max(0, hover.y - 8) }}
                role="tooltip"
              >
                <p className="font-data text-hi">
                  {a.alphaId} × {b.alphaId}
                </p>
                <p className="text-md">ρ {rho == null ? 'too few shared days' : rho.toFixed(2)}</p>
                <p className="text-lo">{[...new Set([...a.categories, ...b.categories])].join(', ') || 'categories unknown'}</p>
              </div>
            ) : null}
          </div>
          <div className="mt-3 grid gap-1" style={{ width: Math.max(side, 220) }}>
            <div className="h-2" style={{ background: `linear-gradient(to right, ${stops.join(', ')})` }} aria-hidden="true" />
            <div className="flex justify-between text-[10px] text-lo">
              <span>−1 opposite</span>
              <span>0 unrelated</span>
              <span>+1 move together</span>
            </div>
          </div>
        </Card>
        <div className="grid min-w-0 content-start gap-4">
        <Card className="min-w-0 p-4">
          <dl className="grid grid-cols-2 gap-x-4 gap-y-2 text-xs">
            {[
              ['Alphas mapped', String(n), map.withoutPnl.length ? `${map.withoutPnl.length} without daily PnL` : map.leftOut ? `${map.leftOut} beyond the limit` : 'all with daily PnL'],
              ['Mean |ρ|', map.meanAbsCorrelation == null ? '—' : map.meanAbsCorrelation.toFixed(2), 'lower is a more diverse pool'],
              ['Clusters', String(map.clusters.filter((c) => c.members.length > 1).length), `average ρ ≥ ${map.threshold}`],
              ['In crowded corners', `${Math.round(map.crowdedShare * 100)}%`, `${crowded.length} cluster(s) of three or more`],
            ].map(([label, value, hint]) => (
              <div key={label} className="grid min-w-0">
                <dt className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">{label}</dt>
                <dd className={cn('m-0 font-data text-xl', label === 'In crowded corners' && map.crowdedShare > 0.4 ? 'text-fire-ink' : 'text-hi')}>{value}</dd>
                <dd className="m-0 truncate text-[11px] text-lo">{hint}</dd>
              </div>
            ))}
          </dl>
        </Card>
        <Card className="min-w-0 p-4">
          <h3 className="mb-2 text-sm font-semibold">Signal Families</h3>
          <ul className="grid max-h-[38vh] gap-1.5 overflow-y-auto pr-1">
            {map.clusters.map((c, i) =>
              c.members.length > 1 ? (
                <li key={i}>
                  <button
                    type="button"
                    onMouseEnter={() => setFocus(i)}
                    onMouseLeave={() => setFocus(null)}
                    onFocus={() => setFocus(i)}
                    onBlur={() => setFocus(null)}
                    className={cn('ah-focus-ring grid w-full min-w-0 gap-1 border p-2 text-left', c.crowded ? 'border-fire/40' : 'border-border')}
                  >
                    <span className="flex flex-wrap items-center gap-2">
                      <span className="text-sm text-hi">
                        {c.members.length} alphas · mean ρ {c.meanCorrelation.toFixed(2)}
                      </span>
                      {c.crowded ? <Badge variant="fire">crowded</Badge> : null}
                    </span>
                    <span className="truncate text-[11px] text-md">{c.categories.map(([cat, k]) => `${cat} ${k}`).join(' · ') || 'categories unknown'}</span>
                    <span className="truncate font-data text-[10px] text-lo" title={c.members.join(' ')}>
                      {c.members.join(' ')}
                    </span>
                  </button>
                  <Button size="sm" variant="ghost" onClick={() => setPair({ original: c.members[0], candidate: c.members[1] })}>Compare first two</Button>
                </li>
              ) : null,
            )}
          </ul>
          <p className="mt-2 text-[11px] text-lo">
            {map.clusters.filter((c) => c.members.length === 1).length} alpha(s) stand alone: they add what the clusters do not. A crowded cluster is one idea counted several times; the next alpha is worth more elsewhere.
          </p>
        </Card>
        </div>
      </div>
      {pair ? <Drawer open title="Signal family evidence" onClose={() => setPair(null)}><ExperimentEvidence original={pair.original} candidate={pair.candidate} /></Drawer> : null}
    </div>
  );
}
