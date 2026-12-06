import { useMemo } from 'react';
import { cn } from '@pitwall/ui';
import { useBackdrop, type BackdropChoice } from '../lib/backdrop';

/**
 * A smooth wave (a sine drawn with curves) from one width left of the box to its right edge, so
 * sliding it by one width either way loops without a seam. The width must be a whole number of
 * periods (two half periods).
 */
function wave(y: number, amplitude: number, halfPeriod: number, width: number): string {
  const n = Math.ceil((width * 2 + halfPeriod * 4) / halfPeriod);
  const k = halfPeriod * (2 / 3);
  let d = `M ${-(width + halfPeriod * 2)} ${y} c ${k / 2} ${-amplitude} ${k} ${-amplitude} ${halfPeriod} 0`;
  for (let i = 1; i < n; i++) d += ` s ${k} ${i % 2 ? amplitude : -amplitude} ${halfPeriod} 0`;
  return d;
}

function Waves() {
  const W = 1600;
  const H = 600;
  const lines = useMemo(
    () =>
      [
        { y: 0.62, a: 26, hp: 200, c: 'accent', o: 0.22, t: '90s' },
        { y: 0.7, a: 38, hp: 400, c: 'success', o: 0.16, t: '130s' },
        { y: 0.76, a: 18, hp: 160, c: 'accent', o: 0.14, t: '75s' },
        { y: 0.82, a: 44, hp: 800 / 3, c: 'gold', o: 0.14, t: '150s' },
        { y: 0.88, a: 22, hp: 800, c: 'accent', o: 0.12, t: '110s' },
        { y: 0.94, a: 30, hp: 400 / 3, c: 'success', o: 0.1, t: '95s' },
      ].map((l) => ({ ...l, d: wave(l.y * H, l.a, l.hp, W) })),
    [],
  );
  return (
    <svg className="pw-bg-waves absolute inset-x-0 bottom-0 h-[70%] w-full" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="xMidYMax slice">
      {lines.map((l, i) => (
        <g key={i} className="pw-bg-wave" style={{ animationDuration: l.t, animationDirection: i % 2 ? 'reverse' : 'normal' }}>
          <path d={l.d} fill="none" strokeWidth={1.4} vectorEffect="non-scaling-stroke" style={{ stroke: `rgb(var(--twc-${l.c}) / ${l.o})` }} />
        </g>
      ))}
    </svg>
  );
}

/**
 * The background behind the app's pages: `choice` (else your setting), drawn in the current
 * theme's colours. Still under reduced motion, when you ask for it to be, or with `still`.
 */
export function Backdrop({ choice, still, className }: { choice?: BackdropChoice; still?: boolean; className?: string }) {
  const setting = useBackdrop();
  const which = choice ?? setting.choice;
  const quiet = still ?? setting.still;
  if (which === 'plain') return null;
  return (
    <div className={cn('pointer-events-none absolute inset-0 overflow-hidden', quiet && 'pw-bg-still', className)} aria-hidden="true">
      {which === 'glow' ? (
        <>
          <div className="pw-bg-glow" />
          <div className="pw-bg-dots" />
        </>
      ) : null}
      {which === 'aurora' ? (
        <>
          <div className="pw-bg-aurora" />
          <div className="pw-bg-aurora pw-bg-aurora-2" />
          <div className="pw-bg-sheen" />
        </>
      ) : null}
      {which === 'grid' ? (
        <>
          <div className="pw-bg-corner" />
          <div className="pw-bg-grid" />
        </>
      ) : null}
      {which === 'waves' ? (
        <>
          <div className="pw-bg-corner pw-bg-corner-soft" />
          <Waves />
        </>
      ) : null}
    </div>
  );
}
