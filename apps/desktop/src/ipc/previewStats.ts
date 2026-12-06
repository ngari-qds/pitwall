// Browser preview statistics: the same formulas as pw-quant, small enough for a stand-in.

/** Same deflated Sharpe as pw-quant: PSR against the expected best of `trials` unskilled tries. */
export function deflate(m: { n: number; sr: number; skew: number; kurtosis: number }, familyDaily: number[], trials: number) {
  const k = familyDaily.length;
  const mean = familyDaily.reduce((s, x) => s + x, 0) / k;
  const sd = k > 1 ? Math.sqrt(familyDaily.reduce((s, x) => s + (x - mean) ** 2, 0) / (k - 1)) : 0;
  const N = Math.max(trials, 1);
  const bench = N <= 1 ? 0 : sd * ((1 - 0.5772) * probit(1 - 1 / N) + 0.5772 * probit(1 - 1 / (N * Math.E)));
  const z = (b: number) => ((m.sr - b) * Math.sqrt(m.n - 1)) / Math.sqrt(Math.max(1e-12, 1 - m.skew * m.sr + ((m.kurtosis - 1) / 4) * m.sr * m.sr));
  return { bench, dsr: phi(z(bench)), psrZero: phi(z(0)) };
}

/** Standard normal CDF (Abramowitz–Stegun 7.1.26), accurate to about 1e-7: enough for a preview. */
export function phi(x: number): number {
  const t = 1 / (1 + 0.3275911 * Math.abs(x) / Math.SQRT2);
  const y = 1 - (((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t) * Math.exp(-(x * x) / 2);
  return x >= 0 ? (1 + y) / 2 : (1 - y) / 2;
}

/** Inverse normal CDF by bisection on `phi`. */
export function probit(p: number): number {
  let lo = -10;
  let hi = 10;
  for (let i = 0; i < 80; i++) {
    const mid = (lo + hi) / 2;
    if (phi(mid) < p) lo = mid;
    else hi = mid;
  }
  return (lo + hi) / 2;
}
