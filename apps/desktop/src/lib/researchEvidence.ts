import type { Series } from '../ipc/types';

type Pair = readonly [number, number];
const mean = (xs: readonly number[]) => xs.reduce((sum, x) => sum + x, 0) / xs.length;

export function matched(series: Series[], from = -Infinity, to = Infinity) {
  const lookup = series.slice(1).map((s) => new Map(s.days.map((day, i) => [day, s.values[i]])));
  const days: number[] = [];
  const rows: number[][] = [];
  if (!series.length) return { days, rows };
  series[0].days.forEach((day, i) => {
    if (day < from || day > to) return;
    const row = [series[0].values[i], ...lookup.map((s) => s.get(day) ?? NaN)];
    if (row.every(Number.isFinite)) { days.push(day); rows.push(row); }
  });
  return { days, rows };
}

function correlation(pairs: Pair[], decay = 1) {
  if (pairs.length < 8) return null;
  let n = 0, x = 0, y = 0;
  const weights = pairs.map((_, i) => decay ** (pairs.length - 1 - i));
  pairs.forEach(([a, b], i) => { n += weights[i]; x += weights[i] * a; y += weights[i] * b; });
  let xx = 0, yy = 0, xy = 0;
  pairs.forEach(([a, b], i) => {
    const u = a - x / n, v = b - y / n;
    xx += weights[i] * u * u; yy += weights[i] * v * v; xy += weights[i] * u * v;
  });
  return xx > 0 && yy > 0 ? Math.max(-1, Math.min(1, xy / Math.sqrt(xx * yy))) : null;
}

function distanceCorrelation(pairs: Pair[]) {
  const n = pairs.length;
  if (n < 20) return null;
  const centered = (axis: 0 | 1) => {
    const matrix = pairs.map((a) => pairs.map((b) => Math.abs(a[axis] - b[axis])));
    const centers = matrix.map(mean);
    const center = mean(centers);
    return matrix.flatMap((row, i) => row.map((d, j) => d - centers[i] - centers[j] + center));
  };
  const a = centered(0), b = centered(1);
  let xx = 0, yy = 0, xy = 0;
  a.forEach((x, i) => { xx += x * x; yy += b[i] * b[i]; xy += x * b[i]; });
  return xx && yy ? Math.sqrt(Math.max(0, Math.min(1, xy / Math.sqrt(xx * yy)))) : null;
}

function pairedInterval(pairs: Pair[]) {
  if (pairs.length < 60) return null;
  const block = Math.min(20, Math.max(5, Math.round(Math.cbrt(pairs.length))));
  let state = 341721;
  const draws = Array.from({ length: 400 }, () => {
    let sum = 0;
    for (let i = 0; i < pairs.length; i += block) {
      state = (Math.imul(1664525, state) + 1013904223) >>> 0;
      const start = state % (pairs.length - block + 1);
      for (let j = 0; j < Math.min(block, pairs.length - i); j++) sum += pairs[start + j][1] - pairs[start + j][0];
    }
    return sum / pairs.length;
  }).sort((a, b) => a - b);
  return { low: draws[10], high: draws[389], block };
}

export function stats(values: number[]) {
  const avg = values.length ? mean(values) : 0;
  const variance = values.length > 1 ? values.reduce((sum, x) => sum + (x - avg) ** 2, 0) / (values.length - 1) : 0;
  let sum = 0, peak = 0, drawdown = 0;
  values.forEach((value) => { sum += value; peak = Math.max(peak, sum); drawdown = Math.max(drawdown, peak - sum); });
  return { sum, sharpe: variance ? avg / Math.sqrt(variance) * Math.sqrt(252) : null, drawdown, observations: values.length };
}

export function evaluate(series: Series[], from?: number, to?: number, comparableUnits = false) {
  const common = matched(series, from, to);
  const pairs: Pair[] = common.rows.flatMap((row) => row.length > 1 ? [[row[0], row[1]] as const] : []);
  const jointLoss = pairs.length ? pairs.filter(([a, b]) => a < 0 && b < 0).length / pairs.length : null;
  const lag = [-5, -2, -1, 0, 1, 2, 5].map((offset) => {
    const shifted = pairs.flatMap(([x], i) => {
      const j = i + offset;
      // Do not bridge a long data gap with a lead–lag observation.
      return pairs[j] && Math.abs(common.days[i] - common.days[j]) <= Math.abs(offset) * 4
        ? [[x, pairs[j][1]] as const] : [];
    });
    return { offset, rho: correlation(shifted), n: shifted.length };
  });
  const stress: Pair[] = [], calm: Pair[] = [];
  for (let i = 40; i < pairs.length; i++) {
    const historical = pairs.slice(i - 40, i).map(([a]) => Math.abs(a));
    const recent = mean(historical.slice(-5));
    (recent > mean(historical) ? stress : calm).push(pairs[i]);
  }
  const yearly = Object.values(common.rows.reduce<Record<number, { year: number; rows: number[][] }>>((groups, row, i) => {
    const year = new Date(common.days[i] * 86_400_000).getUTCFullYear();
    (groups[year] ??= { year, rows: [] }).rows.push(row);
    return groups;
  }, {})).map(({ year, rows }) => ({ year, original: stats(rows.map((row) => row[0])), candidate: rows[0].length > 1 ? stats(rows.map((row) => row[1])) : null }));
  let sumA = 0, sumB = 0;
  const stride = Math.max(1, Math.ceil(common.rows.length / 320));
  const curve = common.rows.flatMap(([a, b], i) => {
    sumA += a; sumB += b ?? 0;
    return i % stride === 0 || i === common.rows.length - 1 ? [{ day: common.days[i], original: sumA, candidate: b == null ? null : sumB }] : [];
  });
  return {
    start: common.days[0], end: common.days.at(-1), n: common.days.length,
    jointLoss, lag, yearly, curve, downside: correlation(pairs.filter(([a]) => a < 0)),
    stress: correlation(stress), stressN: stress.length, calm: correlation(calm), calmN: calm.length,
    downsideN: pairs.filter(([a]) => a < 0).length,
    exponential: correlation(pairs, 2 ** (-1 / 63)), distance: distanceCorrelation(pairs.slice(-256)),
    interval: comparableUnits ? pairedInterval(pairs) : null,
    metrics: series.map((_, i) => stats(common.rows.map((row) => row[i]))),
  };
}

const dot = (a: number[], b: number[]) => a.reduce((sum, x, i) => sum + x * b[i], 0);

function weightedRegression(x: number[][], y: number[], weights: number[]) {
  const columns = x[0].length;
  const matrix = Array.from({ length: columns }, () => Array(columns + 1).fill(0) as number[]);
  x.forEach((row, i) => row.forEach((a, j) => {
    row.forEach((b, k) => { matrix[j][k] += weights[i] * a * b; });
    matrix[j][columns] += weights[i] * a * y[i];
  }));
  for (let col = 0; col < columns; col++) {
    let pivot = col;
    for (let i = col + 1; i < columns; i++) if (Math.abs(matrix[i][col]) > Math.abs(matrix[pivot][col])) pivot = i;
    if (Math.abs(matrix[pivot][col]) < 1e-8) return null;
    [matrix[col], matrix[pivot]] = [matrix[pivot], matrix[col]];
    const divisor = matrix[col][col];
    matrix[col] = matrix[col].map((v) => v / divisor);
    matrix.forEach((row, i) => { if (i !== col) matrix[i] = row.map((v, j) => v - row[col] * matrix[col][j]); });
  }
  return matrix.map((row) => row[columns]);
}

function leadingComponent(x: number[][]) {
  const covariance = x[0].map((_, a) => x[0].map((__, b) => mean(x.map((r) => r[a] * r[b]))));
  const candidates = covariance.map((_, axis) => {
    let direction: number[] = covariance.map((__, i) => i === axis ? 1 : 0);
    for (let iter = 0; iter < 12; iter++) {
      const value = covariance.map((row) => dot(row, direction));
      const width = Math.sqrt(dot(value, value));
      if (!width) break;
      direction = value.map((v) => v / width);
    }
    const lead = direction.reduce((i, v, j) => Math.abs(v) > Math.abs(direction[i]) ? j : i, 0);
    return { direction: direction.map((value) => direction[lead] < 0 ? -value : value), variance: dot(direction, covariance.map((r) => dot(r, direction))) };
  });
  return candidates.sort((a, b) => b.variance - a.variance)[0].direction;
}

// Fit strictly historical windows and keep coefficients fixed for each next evaluation block.
export function factorResiduals(series: Series[], from?: number, to?: number) {
  const { days, rows } = matched(series);
  if (series.length < 2) return null;
  const residuals: number[][] = [];
  for (let start = 126; start < rows.length; start += 21) {
    const training = rows.slice(start - 126, start);
    const means = training[0].slice(1).map((_, j) => mean(training.map((r) => r[j + 1])));
    const widths = means.map((center, j) => Math.sqrt(mean(training.map((r) => (r[j + 1] - center) ** 2))));
    if (widths.some((v) => !v)) continue;
    const standard = (row: number[]) => means.map((center, j) => (row[j + 1] - center) / widths[j]);
    const x = training.map(standard);
    const design = x.map((r) => [1, ...r]);
    const y = training.map((r) => r[0]);
    const weights = training.map(() => 1);
    const primary = weightedRegression(design, y, weights);
    if (!primary) continue;
    let robust = primary;
    for (let i = 0; i < 3; i++) {
      const abs = design.map((r, j) => Math.abs(y[j] - dot(r, robust)));
      const width = 2 * [...abs].sort((a, b) => a - b)[Math.floor(abs.length / 2)];
      if (!width) break;
      robust = weightedRegression(design, y, abs.map((e) => e ? Math.min(1, width / e) : 1)) ?? robust;
    }
    const component = leadingComponent(x);
    const pca = weightedRegression(x.map((row) => [1, dot(row, component)]), y, weights);
    for (let i = start; i < Math.min(start + 21, rows.length); i++) {
      if (days[i] < (from ?? -Infinity) || days[i] > (to ?? Infinity)) continue;
      const [alpha] = rows[i];
      const values = standard(rows[i]);
      const input = [1, ...values];
      const pc = dot(values, component);
      residuals.push([alpha, values[0], alpha - dot(input, primary), alpha - dot(input, robust), primary[1] / widths[0], pc, pca ? alpha - dot([1, pc], pca) : NaN]);
    }
  }
  if (residuals.length < 20) return null;
  const pcRows = residuals.filter((r) => Number.isFinite(r[6]));
  return {
    n: residuals.length,
    beta: mean(residuals.map((r) => r[4])),
    before: correlation(residuals.map((r) => [r[0], r[1]])),
    residualRho: correlation(residuals.map((r) => [r[2], r[1]])),
    robustRho: correlation(residuals.map((r) => [r[3], r[1]])),
    pcaBefore: correlation(pcRows.map((r) => [r[0], r[5]])),
    pcaAfter: correlation(pcRows.map((r) => [r[6], r[5]])),
  };
}

// Compare replacing the original with the candidate in an equal-weight reference book.
// The fixed 25% diagonal shrinkage is a sensitivity setting, not a fitted covariance estimator.
export function shadowComparison(series: Series[], from?: number, to?: number) {
  const { days, rows } = matched(series, from, to);
  if (series.length < 3 || rows.length < 60) return null;
  const included = (arm: number) => [arm, ...series.slice(2).map((_, i) => i + 2)];
  const risk = (sample: number[][], members: number[], weights: number[]) => {
    const portfolio = sample.map((r) => dot(members.map((i) => r[i]), weights));
    const variance = (xs: number[]) => { const avg = mean(xs); return mean(xs.map((x) => (x - avg) ** 2)); };
    const diagonal = members.reduce((total, member, i) => total + variance(sample.map((r) => r[member])) * weights[i] ** 2, 0);
    return { ...stats(portfolio), volatility: Math.sqrt(252 * (0.75 * variance(portfolio) + 0.25 * diagonal)), standaloneWeight: weights[0] };
  };
  const equal = included(0).map(() => 1 / (series.length - 1));
  const reference = rows.map((row) => mean(row.slice(2)));
  const originalRho = correlation(rows.map((row, i) => [row[0], reference[i]]));
  const replacementRho = correlation(rows.map((row, i) => [row[1], reference[i]]));
  const preparation = matched(series, undefined, days[0] - 1).rows.slice(-126);
  const capped = (arm: number) => {
    if (preparation.length < 60) return null;
    const members = included(arm);
    const families = members.map((_, i) => i);
    members.forEach((a, i) => members.slice(0, i).forEach((b, j) => {
      if ((correlation(preparation.map((r) => [r[a], r[b]])) ?? -1) >= 0.5) {
        const merged = families[i], target = families[j];
        families.forEach((value, k) => { if (value === merged) families[k] = target; });
      }
    }));
    const groups = [...new Set(families)];
    if (groups.length < 2) return null;
    const weights = families.map((family) => 1 / (groups.length * families.filter((other) => family === other).length));
    return { ...risk(rows, members, weights), clusters: groups.length };
  };
  return { n: rows.length, originalRho, replacementRho, original: risk(rows, included(0), equal), replacement: risk(rows, included(1), equal), cappedOriginal: capped(0), cappedReplacement: capped(1) };
}
