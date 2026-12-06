import { useMemo } from 'react';

/** A small seeded random source, so the curves are the same on every visit. */
function rng(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** A cumulative PnL path: a random walk that drifts up, scaled into the band `top..bottom`. */
function curve(seed: number, x0: number, x1: number, top: number, bottom: number, drift: number, vol: number): { d: string; end: [number, number] } {
  const r = rng(seed);
  const n = 90;
  const ys: number[] = [0];
  for (let i = 1; i < n; i++) ys.push(ys[i - 1] + drift + (r() - 0.5) * vol);
  const lo = Math.min(...ys);
  const hi = Math.max(...ys);
  const pts = ys.map((y, i) => [x0 + (i / (n - 1)) * (x1 - x0), bottom - ((y - lo) / (hi - lo || 1)) * (bottom - top)] as [number, number]);
  return { d: pts.map(([x, y], i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`).join(' '), end: pts[pts.length - 1] };
}

/**
 * The login screen's left panel art: PnL curves drawing themselves over a faint grid, then
 * fading and drawing again. Still (fully drawn) when the OS asks for reduced motion.
 */
export function GateCurves() {
  // Sliced (not stretched) into the panel, so the end dots stay round; the curves keep clear of
  // the edges a tall, narrow panel crops away.
  const W = 600;
  const H = 700;
  const curves = useMemo(
    () => [
      { ...curve(7, -20, W - 110, H * 0.34, H * 0.86, 0.9, 6), color: 'rgb(var(--twc-accent))', delay: '0s', width: 1.6 },
      { ...curve(21, -20, W - 140, H * 0.46, H * 0.9, 0.6, 7), color: 'rgb(var(--twc-success))', delay: '1.6s', width: 1.2 },
      { ...curve(42, -20, W - 125, H * 0.52, H * 0.88, 0.75, 5), color: 'rgb(var(--twc-gold))', delay: '3.2s', width: 1.2 },
    ],
    [],
  );
  return (
    <svg className="pw-gate-curves pointer-events-none absolute inset-0 h-full w-full" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="xMidYMax slice" aria-hidden="true">
      <defs>
        <pattern id="pw-gate-grid" width="40" height="40" patternUnits="userSpaceOnUse">
          <path d="M40 0H0V40" fill="none" stroke="rgba(255,255,255,0.05)" strokeWidth="1" />
        </pattern>
        <linearGradient id="pw-gate-fade" x1="0" x2="1" y1="0" y2="0">
          <stop offset="0" stopColor="rgba(7,17,31,0.55)" />
          <stop offset="0.75" stopColor="rgba(7,17,31,0)" />
        </linearGradient>
      </defs>
      <rect width={W} height={H} fill="url(#pw-gate-grid)" />
      {curves.map((c, i) => (
        <g key={i} className="pw-gate-curve" style={{ animationDelay: c.delay }}>
          <path d={c.d} pathLength={1} fill="none" style={{ stroke: c.color }} strokeWidth={c.width} strokeLinejoin="round" strokeLinecap="round" opacity={0.4} />
          <circle className="pw-gate-dot" cx={c.end[0]} cy={c.end[1]} r={3.5} style={{ fill: c.color, animationDelay: c.delay }} />
        </g>
      ))}
      <rect width={W} height={H} fill="url(#pw-gate-fade)" />
    </svg>
  );
}
