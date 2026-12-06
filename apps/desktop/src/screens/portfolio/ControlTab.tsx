import { useEffect, useMemo, useRef, useState } from 'react';
import { Badge, Callout, Card, EmptyState, Skeleton, cn } from '@pitwall/ui';
import { AlertOctagon, CheckCircle2, Clock, Eye, MinusCircle } from 'lucide-react';
import { api, errorMessage, type AlphaControl, type ControlStatus, type ControlWatch, type WeekPoint } from '../../ipc';
import { fmtDay, fmtUsd, niceTicks } from '../../lib/series';
import { openAlpha } from '../../lib/intent';
import { AlphaActions } from '../../components/AlphaActions';

const STATUS: Record<ControlStatus, { label: string; tone: 'danger' | 'gold' | 'success' | 'neutral'; icon: typeof CheckCircle2; hint: string }> = {
  outOfControl: { label: 'out of control', tone: 'danger', icon: AlertOctagon, hint: 'its EWMA or CUSUM says it has moved down from its in-sample level, or a week broke the 3σ limit lately' },
  watch: { label: 'watch', tone: 'gold', icon: Eye, hint: 'two of three weeks beyond 2σ, eight weeks below the centre, or a volatility flag lately' },
  inControl: { label: 'in control', tone: 'success', icon: CheckCircle2, hint: 'every week since submission within what its in-sample weeks predict' },
  tooNew: { label: 'too new', tone: 'neutral', icon: Clock, hint: 'fewer than four weeks out of sample' },
  noBaseline: { label: 'no baseline', tone: 'neutral', icon: MinusCircle, hint: 'fewer than 26 in-sample weeks of daily PnL, or not submitted' },
};

const RULE: Record<string, string> = { '3sigma': '3σ', '2of3': '2 of 3 beyond 2σ', run: '8 below centre', ewma: 'EWMA', cusum: 'CUSUM', volatility: 'volatility' };

export function StatusBadge({ status }: { status: ControlStatus }) {
  const s = STATUS[status];
  const Icon = s.icon;
  return (
    <Badge variant={s.tone} title={s.hint}>
      <Icon className="mr-1 inline h-3 w-3" aria-hidden="true" />
      {s.label}
    </Badge>
  );
}

const sharpe = (v: number | null) => (v == null ? '—' : v.toFixed(2));

/**
 * Process control: is each live alpha still the process it was in sample? Its weekly PnL since
 * submission is charted against its in-sample weeks (centre line and 2σ/3σ limits), with an EWMA
 * for slow drift and a lower CUSUM for a sustained fall; most urgent first.
 */
export function ControlTab({ version = 0 }: { version?: number }) {
  const [w, setW] = useState<ControlWatch | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  useEffect(() => {
    api
      .processControl(null)
      .then((x) => {
        setW(x);
        setError(null);
        setPicked((p) => (p && x.alphas.some((a) => a.alphaId === p) ? p : (x.alphas[0]?.alphaId ?? null)));
      })
      .catch((e) => setError(errorMessage(e)));
  }, [version]);

  if (error) return <Callout tone="gold">{error}</Callout>;
  if (!w) return <Skeleton className="h-96" />;
  if (!w.alphas.length) return <EmptyState title="Nothing to chart yet" body={w.withoutPnl.length ? `${w.withoutPnl.length} live alpha(s) have no daily PnL stored: fetch it on the Data screen (Alphas → daily PnL).` : 'No live submitted alpha is stored: fetch your submitted alphas on the Data screen.'} />;
  const count = (s: ControlStatus) => w.alphas.filter((a) => a.chart.status === s).length;
  const a = w.alphas.find((x) => x.alphaId === picked) ?? w.alphas[0];

  return (
    <div className="grid h-full min-h-0 gap-3 xl:grid-cols-[19rem_minmax(0,1fr)]">
      <Card className="flex min-h-0 min-w-0 flex-col p-3">
        <div className="mb-2 flex shrink-0 flex-wrap gap-1.5 text-[11px]">
          {(['outOfControl', 'watch', 'inControl', 'tooNew', 'noBaseline'] as ControlStatus[]).map((s) =>
            count(s) ? (
              <span key={s} className="flex items-center gap-1">
                <StatusBadge status={s} /> <span className="font-data text-lo">{count(s)}</span>
              </span>
            ) : null,
          )}
        </div>
        <ul className="grid min-h-0 flex-1 content-start gap-1 overflow-y-auto pr-1" aria-label="Live alphas">
          {w.alphas.map((x) => (
            <li key={x.alphaId}>
              <button type="button" onClick={() => setPicked(x.alphaId)} aria-pressed={x.alphaId === a.alphaId} className={cn('ah-focus-ring grid w-full gap-0.5 border px-2 py-1.5 text-left', x.alphaId === a.alphaId ? 'border-accent' : 'border-border hover:border-border-hi')}>
                <span className="flex items-center justify-between gap-2">
                  <span className="truncate font-data text-xs text-hi">{x.alphaId}</span>
                  <StatusBadge status={x.chart.status} />
                </span>
                <span className="font-data text-[10px] text-lo">
                  {x.region}·D{x.delay} · Sharpe {sharpe(x.chart.isSharpe)} IS → {sharpe(x.chart.osSharpe)} OS · {x.chart.osWeeks} wk
                </span>
              </button>
            </li>
          ))}
        </ul>
        {w.withoutPnl.length ? <p className="mt-2 shrink-0 text-[11px] text-lo">{w.withoutPnl.length} live alpha(s) without daily PnL are not charted.</p> : null}
      </Card>
      <Card className="flex min-h-0 min-w-0 flex-col gap-2 overflow-y-auto p-4">
        <Detail a={a} />
      </Card>
    </div>
  );
}

function Detail({ a }: { a: AlphaControl }) {
  const [view, setView] = useState<'chart' | 'table'>('chart');
  const c = a.chart;
  return (
    <>
      <div className="flex shrink-0 flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <button type="button" className="font-data text-lg text-hi underline-offset-2 hover:underline" onClick={() => openAlpha(a.alphaId)}>
            {a.alphaId}
          </button>
          <AlphaActions alphaId={a.alphaId} open={false} submit={false} />
          <p className="text-xs text-md">
            {a.region}·D{a.delay} {a.universe} · submitted {a.dateSubmitted?.slice(0, 10) ?? '—'} · {c.baselineWeeks} in-sample and {c.osWeeks} out-of-sample weeks · Sharpe {sharpe(c.isSharpe)} → {sharpe(c.osSharpe)}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <StatusBadge status={c.status} />
          <div className="flex border border-border" role="group" aria-label="Show as">
            {(['chart', 'table'] as const).map((v) => (
              <button key={v} type="button" aria-pressed={view === v} onClick={() => setView(v)} className={cn('ah-focus-ring px-2.5 py-0.5 font-body text-[10px] font-semibold uppercase tracking-widest', view === v ? 'bg-s3 text-hi' : 'text-lo hover:text-hi')}>
                {v === 'chart' ? 'Chart' : 'Weeks'}
              </button>
            ))}
          </div>
        </div>
      </div>
      {c.signals.length ? (
        <ul className="grid shrink-0 gap-1 text-xs">
          {c.signals.map((s) => (
            <li key={s.rule} className={cn('flex flex-wrap items-baseline gap-2', s.current ? 'text-hi' : 'text-lo')}>
              <Badge variant={s.current ? (s.rule === 'volatility' || s.rule === 'run' || s.rule === '2of3' ? 'gold' : 'danger') : 'neutral'}>{RULE[s.rule] ?? s.rule}</Badge>
              <span>
                {s.message} Since the week of {fmtDay(s.week)}
                {s.current ? '' : ' (not current)'}.
              </span>
            </li>
          ))}
        </ul>
      ) : c.center != null ? (
        <p className="shrink-0 text-xs text-md">No rule fired: every week since submission is within what its in-sample weeks predict.</p>
      ) : (
        <p className="shrink-0 text-xs text-md">{STATUS[c.status].hint}.</p>
      )}
      {view === 'chart' ? <Chart a={a} /> : <WeekTable points={c.points} />}
    </>
  );
}

const M = { top: 10, right: 72, bottom: 22, left: 64 };

function Chart({ a }: { a: AlphaControl }) {
  const c = a.chart;
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(720);
  const [hover, setHover] = useState<number | null>(null);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => setWidth(Math.max(320, Math.floor(e.contentRect.width))));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  // The last two years of weeks keep the chart readable.
  const pts = c.points.slice(-104);
  const mu = c.center ?? 0;
  const sd = c.sigma ?? 0;
  const lo = Math.min(...pts.map((p) => Math.min(p.pnl, p.ewmaLcl ?? p.pnl)), mu - 3.3 * sd);
  const hi = Math.max(...pts.map((p) => p.pnl), mu + 3.3 * sd);
  const ticks = niceTicks(lo, hi, 4);
  const y0 = ticks[0] ?? lo;
  const y1 = ticks[ticks.length - 1] ?? hi;
  const H = 176;
  const iw = width - M.left - M.right;
  const ih = H - M.top - M.bottom;
  const x = (i: number) => M.left + (pts.length <= 1 ? 0 : (i / (pts.length - 1)) * iw);
  const y = (v: number) => M.top + ih - ((v - y0) / (y1 - y0 || 1)) * ih;
  const firstOs = pts.findIndex((p) => !p.baseline);
  const path = (get: (p: WeekPoint) => number | null) =>
    pts
      .map((p, i) => [i, get(p)] as const)
      .filter(([, v]) => v != null)
      .map(([i, v], k) => `${k ? 'L' : 'M'}${x(i).toFixed(1)},${y(v as number).toFixed(1)}`)
      .join('');
  const limit = (v: number, label: string, dash: string, tone: string) => (
    <g key={label}>
      <line x1={M.left} x2={M.left + iw} y1={y(v)} y2={y(v)} className={tone} strokeWidth={1} strokeDasharray={dash} />
      <text x={M.left + iw + 6} y={y(v) + 3} className="fill-lo font-data" fontSize={9}>
        {label}
      </text>
    </g>
  );
  // CUSUM strip below.
  const cus = pts.map((p) => p.cusum ?? 0);
  const cmax = Math.max(c.cusumLimit ?? 1, ...cus) * 1.1;
  const CH = 56;
  const cy = (v: number) => 6 + (CH - 18) - (v / (cmax || 1)) * (CH - 18);
  const h = hover != null ? pts[hover] : null;
  return (
    <div ref={box} className="grid gap-1" onPointerLeave={() => setHover(null)}>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[10px] text-lo" aria-label="Legend">
        <span className="flex items-center gap-1"><span className="inline-block h-0.5 w-4 bg-md" /> weekly PnL (in sample grey)</span>
        <span className="flex items-center gap-1"><span className="inline-block h-0.5 w-4 bg-chart-1" /> EWMA · dashed: its lower limit</span>
        <span className="flex items-center gap-1"><span className="inline-block w-4 border-t border-dashed border-lo" /> centre, ±2σ, ±3σ of the in-sample weeks</span>
        <span className="flex items-center gap-1"><span className="inline-block h-2 w-2 rounded-full bg-danger" /> beyond 3σ</span>
      </div>
      {c.center == null ? (
        <p className="text-xs text-lo">No in-sample baseline to draw limits from.</p>
      ) : (
        <svg width={width} height={H} role="img" aria-label={`Weekly PnL of ${a.alphaId} with control limits`} onPointerMove={(e) => {
          const r = (e.currentTarget as SVGSVGElement).getBoundingClientRect();
          const i = Math.round(((e.clientX - r.left - M.left) / (iw || 1)) * (pts.length - 1));
          setHover(i >= 0 && i < pts.length ? i : null);
        }}>
          {ticks.map((t) => (
            <g key={t}>
              <line x1={M.left} x2={M.left + iw} y1={y(t)} y2={y(t)} className="stroke-border" strokeWidth={0.5} />
              <text x={M.left - 6} y={y(t) + 3} textAnchor="end" className="fill-lo font-data" fontSize={9}>
                {fmtUsd(t)}
              </text>
            </g>
          ))}
          {firstOs > 0 ? (
            <g>
              <line x1={x(firstOs)} x2={x(firstOs)} y1={M.top} y2={M.top + ih} className="stroke-lo" strokeWidth={1} />
              <text x={x(firstOs) + 4} y={M.top + 9} className="fill-lo" fontSize={9}>submitted</text>
            </g>
          ) : null}
          {limit(mu, 'centre', '', 'stroke-lo')}
          {limit(mu + 2 * sd, '+2σ', '3 3', 'stroke-border-hi')}
          {limit(mu - 2 * sd, '−2σ', '3 3', 'stroke-border-hi')}
          {limit(mu + 3 * sd, '+3σ', '6 3', 'stroke-lo')}
          {limit(mu - 3 * sd, '−3σ', '6 3', 'stroke-lo')}
          <path d={path((p) => (p.baseline ? p.pnl : null))} fill="none" className="stroke-border-hi" strokeWidth={1.5} />
          <path d={path((p) => (!p.baseline || pts.indexOf(p) === firstOs - 1 ? p.pnl : null))} fill="none" className="stroke-md" strokeWidth={1.5} />
          <path d={path((p) => p.ewma)} fill="none" className="stroke-chart-1" strokeWidth={2} />
          <path d={path((p) => p.ewmaLcl)} fill="none" className="stroke-chart-1" strokeWidth={1} strokeDasharray="4 3" />
          {pts.map((p, i) =>
            !p.baseline && Math.abs(p.pnl - mu) > 3 * sd ? <circle key={p.week} cx={x(i)} cy={y(p.pnl)} r={4} className="fill-danger stroke-s1" strokeWidth={2} /> : null,
          )}
          {h ? <line x1={x(hover as number)} x2={x(hover as number)} y1={M.top} y2={M.top + ih} className="stroke-hi" strokeWidth={0.5} /> : null}
        </svg>
      )}
      {h ? (
        <p className="font-data text-[11px] text-md" aria-live="polite">
          Week of {fmtDay(h.week)}: {fmtUsd(h.pnl)} over {h.days} day(s){h.baseline ? ' · in sample' : ''}
          {h.ewma != null ? ` · EWMA ${fmtUsd(h.ewma)} (limit ${fmtUsd(h.ewmaLcl ?? 0)})` : ''}
          {h.cusum != null ? ` · CUSUM ${fmtUsd(h.cusum)}` : ''}
        </p>
      ) : (
        <p className="text-[11px] text-lo">Point at a week to read it.</p>
      )}
      {c.cusumLimit != null && c.osWeeks ? (
        <div>
          <p className="font-body text-[10px] font-semibold uppercase tracking-widest text-lo">Lower CUSUM · alarm above {fmtUsd(c.cusumLimit)}</p>
          <svg width={width} height={CH} role="img" aria-label="Lower CUSUM of weekly PnL">
            <line x1={M.left} x2={M.left + iw} y1={cy(c.cusumLimit)} y2={cy(c.cusumLimit)} className="stroke-danger" strokeWidth={1} strokeDasharray="4 3" />
            <text x={M.left + iw + 6} y={cy(c.cusumLimit) + 3} className="fill-lo font-data" fontSize={9}>h</text>
            <line x1={M.left} x2={M.left + iw} y1={cy(0)} y2={cy(0)} className="stroke-border" strokeWidth={0.5} />
            <path d={pts.map((p, i) => (p.cusum == null ? '' : `${pts.slice(0, i).some((q) => q.cusum != null) ? 'L' : 'M'}${x(i).toFixed(1)},${cy(p.cusum).toFixed(1)}`)).join('')} fill="none" className="stroke-md" strokeWidth={1.5} />
          </svg>
        </div>
      ) : null}
    </div>
  );
}

function WeekTable({ points }: { points: WeekPoint[] }) {
  const rows = useMemo(() => [...points].reverse().slice(0, 60), [points]);
  return (
    <table className="w-full text-left text-xs">
      <thead className="text-[10px] uppercase tracking-widest text-lo">
        <tr>
          <th className="py-1">Week of</th>
          <th className="py-1 text-right">PnL</th>
          <th className="py-1 text-right">EWMA</th>
          <th className="py-1 text-right">CUSUM</th>
          <th className="py-1">Part</th>
        </tr>
      </thead>
      <tbody className="font-data">
        {rows.map((p) => (
          <tr key={p.week} className="border-t border-border">
            <td className="py-0.5">{fmtDay(p.week)}</td>
            <td className="py-0.5 text-right">{fmtUsd(p.pnl)}</td>
            <td className="py-0.5 text-right">{p.ewma != null ? fmtUsd(p.ewma) : '—'}</td>
            <td className="py-0.5 text-right">{p.cusum != null ? fmtUsd(p.cusum) : '—'}</td>
            <td className="py-0.5 text-lo">{p.baseline ? 'in sample' : 'out of sample'}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
