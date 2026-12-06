import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { cn } from '@pitwall/ui';
import type { Series } from '../ipc';
import { cumulative, fmtDay, fmtUsd, niceTicks, yearOf, yearly } from '../lib/series';

const HEIGHT = 260;
const M = { top: 14, right: 84, bottom: 28, left: 64 };

/**
 * Cumulative PnL of one alpha: a single 2px line over a 10% wash, hairline grid, the final value
 * labelled at the end, and a crosshair readout on hover or keyboard (arrows, Page Up/Down, Home/End).
 * A by-year table carries the same numbers without the chart.
 */
export function PnlChart({ series, dimmed = false }: { series: Series; dimmed?: boolean }) {
  const [view, setView] = useState<'chart' | 'table'>('chart');
  const first = series.days[0];
  const last = series.days[series.days.length - 1];
  return (
    <section aria-label="Cumulative PnL">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h4 className="font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Cumulative PnL</h4>
          <p className="mt-1 text-xs text-md">
            {series.days.length.toLocaleString('en-US')} trading days · {fmtDay(first)} – {fmtDay(last)}
          </p>
        </div>
        <div className="flex border border-border" role="group" aria-label="Show as">
          {(['chart', 'table'] as const).map((v) => (
            <button
              key={v}
              type="button"
              aria-pressed={view === v}
              onClick={() => setView(v)}
              className={cn('ah-focus-ring px-3 py-1 font-body text-[11px] font-semibold uppercase tracking-widest', view === v ? 'bg-s3 text-hi' : 'text-lo hover:text-hi')}
            >
              {v === 'chart' ? 'Chart' : 'By year'}
            </button>
          ))}
        </div>
      </div>
      <div className={cn('mt-3 transition-opacity', dimmed && 'opacity-50')}>{view === 'chart' ? <Plot series={series} /> : <YearTable series={series} />}</div>
    </section>
  );
}

function Plot({ series }: { series: Series }) {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(720);
  const [active, setActive] = useState<number | null>(null);
  const [announce, setAnnounce] = useState('');

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => setWidth(Math.max(320, Math.floor(entry.contentRect.width))));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => setActive(null), [series]);

  const n = series.days.length;
  const cum = useMemo(() => cumulative(series.values), [series]);
  const geom = useMemo(() => {
    const plotW = width - M.left - M.right;
    const plotH = HEIGHT - M.top - M.bottom;
    let lo = 0;
    let hi = 0;
    for (const v of cum) {
      lo = Math.min(lo, v);
      hi = Math.max(hi, v);
    }
    const ticks = niceTicks(lo, hi, 4);
    const [d0, d1] = [ticks[0], ticks[ticks.length - 1]];
    const x = (i: number) => M.left + (n <= 1 ? plotW / 2 : (i / (n - 1)) * plotW);
    const y = (v: number) => M.top + plotH - ((v - d0) / (d1 - d0 || 1)) * plotH;
    let line = '';
    for (let i = 0; i < n; i++) line += `${i ? 'L' : 'M'}${x(i).toFixed(1)},${y(cum[i]).toFixed(1)}`;
    const area = n ? `${line}L${x(n - 1).toFixed(1)},${y(0).toFixed(1)}L${x(0).toFixed(1)},${y(0).toFixed(1)}Z` : '';
    // A label at the first trading day of each year; one that would sit within 40px of the previous
    // label (or of the axis, for a series starting mid-year) is skipped.
    const years: { i: number; year: number }[] = [];
    let lastX = -Infinity;
    for (let i = 0; i < n; i++) {
      const yr = yearOf(series.days[i]);
      if (i > 0 && yr === yearOf(series.days[i - 1])) continue;
      if (x(i) - lastX >= 40 && (i > 0 || n === 1)) {
        years.push({ i, year: yr });
        lastX = x(i);
      } else if (i === 0) lastX = x(0) - 20;
    }
    return { plotW, plotH, ticks, x, y, line, area, years };
  }, [cum, n, series.days, width]);

  const final = cum[n - 1] ?? 0;
  const at = active == null ? null : Math.min(n - 1, Math.max(0, active));

  function pick(e: PointerEvent<SVGRectElement>) {
    const rect = e.currentTarget.getBoundingClientRect();
    const frac = (e.clientX - rect.left) / Math.max(1, rect.width);
    setActive(Math.round(frac * (n - 1)));
  }
  function readout(i: number) {
    return `${fmtDay(series.days[i])}: cumulative ${fmtUsd(cum[i], 2)}, that day ${fmtUsd(series.values[i], 1)}`;
  }
  function onKey(e: KeyboardEvent<HTMLDivElement>) {
    const step: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, PageUp: -21, PageDown: 21 };
    let next: number | null = null;
    if (e.key in step) next = (at ?? n - 1) + step[e.key];
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = n - 1;
    else if (e.key === 'Escape') {
      setActive(null);
      return;
    } else return;
    e.preventDefault();
    next = Math.min(n - 1, Math.max(0, next));
    setActive(next);
    setAnnounce(readout(next));
  }

  const tipLeft = at == null ? 0 : geom.x(at) + 14;
  const flip = at != null && tipLeft + 190 > width;

  return (
    <div
      ref={box}
      className="ah-focus-ring relative select-none"
      tabIndex={0}
      role="group"
      aria-roledescription="chart"
      aria-label={`Cumulative PnL from ${fmtDay(series.days[0])} to ${fmtDay(series.days[n - 1])}, ending at ${fmtUsd(final, 2)}. Use the arrow keys to read daily values.`}
      onKeyDown={onKey}
      onBlur={() => setActive(null)}
    >
      <svg width={width} height={HEIGHT} className="block font-data" aria-hidden="true">
        {geom.ticks.map((t) => (
          <g key={t}>
            <line x1={M.left} x2={M.left + geom.plotW} y1={Math.round(geom.y(t)) + 0.5} y2={Math.round(geom.y(t)) + 0.5} className={t === 0 ? 'stroke-border-hi' : 'stroke-border'} strokeWidth={1} />
            <text x={M.left - 10} y={geom.y(t)} dy="0.32em" textAnchor="end" className="fill-lo text-[10px] tabular-nums">
              {tickLabel(t, geom.ticks[1] - geom.ticks[0])}
            </text>
          </g>
        ))}
        {geom.years.map(({ i, year }) => (
          <text key={year} x={geom.x(i)} y={HEIGHT - 8} textAnchor="middle" className="fill-lo text-[10px] tabular-nums">
            {year}
          </text>
        ))}
        <path d={geom.area} className="fill-chart-1/10" />
        <path d={geom.line} fill="none" className="stroke-chart-1" strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />
        {n ? (
          <>
            <circle cx={geom.x(n - 1)} cy={geom.y(final)} r={4} className="fill-chart-1 stroke-s1" strokeWidth={2} />
            <text x={geom.x(n - 1) + 10} y={geom.y(final)} dy="0.32em" className="fill-hi text-[11px] font-semibold tabular-nums">
              {fmtUsd(final, 2)}
            </text>
          </>
        ) : null}
        {at != null ? (
          <>
            <line x1={Math.round(geom.x(at)) + 0.5} x2={Math.round(geom.x(at)) + 0.5} y1={M.top} y2={M.top + geom.plotH} className="stroke-lo" strokeWidth={1} />
            <circle cx={geom.x(at)} cy={geom.y(cum[at])} r={4} className="fill-chart-1 stroke-s1" strokeWidth={2} />
          </>
        ) : null}
        <rect
          x={M.left}
          y={M.top}
          width={geom.plotW}
          height={geom.plotH}
          fill="transparent"
          onPointerMove={pick}
          onPointerDown={pick}
          onPointerLeave={() => setActive(null)}
        />
      </svg>
      {at != null ? (
        <div
          className="pointer-events-none absolute top-2 z-10 min-w-[170px] border border-border-hi bg-s2 px-3 py-2 shadow-elevated"
          style={flip ? { right: width - geom.x(at) + 14 } : { left: tipLeft }}
        >
          <p className="font-data text-sm font-semibold text-hi">{fmtUsd(cum[at], 2)}</p>
          <p className="mt-0.5 flex items-center gap-1.5 text-[11px] text-lo">
            <span className="inline-block h-0.5 w-3 bg-chart-1" aria-hidden="true" />
            cumulative
          </p>
          <p className="mt-1.5 font-data text-xs text-md">
            {series.values[at] >= 0 ? '+' : ''}
            {fmtUsd(series.values[at], 1)} <span className="font-body text-[11px] text-lo">that day</span>
          </p>
          <p className="mt-1 text-[11px] text-lo">{fmtDay(series.days[at])}</p>
        </div>
      ) : null}
      <p className="sr-only" aria-live="polite">
        {announce}
      </p>
    </div>
  );
}

/** "$2M" on a $1M grid, "$1.5M" on a $500K grid, "$400K" below a million. */
function tickLabel(t: number, step: number): string {
  return fmtUsd(t, Math.abs(t) >= 1e6 && step < 1e6 ? 1 : 0);
}

function YearTable({ series }: { series: Series }) {
  const rows = useMemo(() => yearly(series), [series]);
  const total = rows.reduce((s, r) => s + r.pnl, 0);
  const head = 'border-b border-border px-3 py-2 font-body text-[11px] font-semibold uppercase tracking-widest text-lo';
  return (
    <div className="border border-border">
      <table className="w-full table-fixed border-collapse text-xs">
        <caption className="sr-only">PnL by calendar year</caption>
        <thead className="bg-s2">
          <tr>
            <th scope="col" className={cn(head, 'text-left')}>Year</th>
            <th scope="col" className={cn(head, 'text-right')}>Days</th>
            <th scope="col" className={cn(head, 'text-right')}>PnL</th>
            <th scope="col" className={cn(head, 'text-right')}>Sharpe</th>
            <th scope="col" className={cn(head, 'text-right')}>Max drawdown</th>
          </tr>
        </thead>
        <tbody className="font-data tabular-nums">
          {rows.map((r) => (
            <tr key={r.year} className="border-b border-border last:border-0">
              <th scope="row" className="px-3 py-1.5 text-left font-normal text-hi">{r.year}</th>
              <td className="px-3 py-1.5 text-right text-md">{r.days}</td>
              <td className={cn('px-3 py-1.5 text-right', r.pnl < 0 ? 'text-danger-ink' : 'text-hi')}>{fmtUsd(r.pnl, 2)}</td>
              <td className="px-3 py-1.5 text-right text-hi">{r.sharpe == null ? '—' : r.sharpe.toFixed(2)}</td>
              <td className="px-3 py-1.5 text-right text-md">{r.maxDrawdown ? fmtUsd(-r.maxDrawdown, 2) : '—'}</td>
            </tr>
          ))}
        </tbody>
        <tfoot className="bg-s2 font-data tabular-nums">
          <tr>
            <th scope="row" className="px-3 py-1.5 text-left font-body text-[11px] font-semibold uppercase tracking-widest text-lo">Total</th>
            <td className="px-3 py-1.5 text-right text-md">{series.days.length}</td>
            <td className="px-3 py-1.5 text-right text-hi">{fmtUsd(total, 2)}</td>
            <td colSpan={2} />
          </tr>
        </tfoot>
      </table>
    </div>
  );
}
