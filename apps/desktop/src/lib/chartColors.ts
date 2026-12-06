import { themeIsDark } from './theme';
// Chart colours by the job they do (the dataviz method): a diverging blue ↔ red with a neutral
// gray midpoint for correlation, and an ordinal blue ramp for counts toward a threshold. Mixing
// happens in OKLab so equal steps in the data look like equal steps on screen. Each theme has its
// own steps: the night ones are chosen for the dark surface, not flipped.

type Rgb = [number, number, number];

const hex = (h: string): Rgb => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255) as Rgb;
const lin = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const gam = (c: number) => (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);

function toOklab([r, g, b]: Rgb): Rgb {
  const [R, G, B] = [lin(r), lin(g), lin(b)];
  const l = Math.cbrt(0.4122214708 * R + 0.5363325363 * G + 0.0514459929 * B);
  const m = Math.cbrt(0.2119034982 * R + 0.6806995451 * G + 0.1073969566 * B);
  const s = Math.cbrt(0.0883024619 * R + 0.2817188376 * G + 0.6299787005 * B);
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s];
}

function fromOklab([L, a, b]: Rgb): string {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const rgb = [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
  return `#${rgb.map((c) => Math.round(Math.min(1, Math.max(0, gam(c))) * 255).toString(16).padStart(2, '0')).join('')}`;
}

function mix(a: string, b: string, t: number): string {
  const x = toOklab(hex(a));
  const y = toOklab(hex(b));
  return fromOklab([0, 1, 2].map((i) => x[i] + (y[i] - x[i]) * t) as Rgb);
}

/** Whether the night theme is showing (chosen, or the system's when none is chosen). */
export function isNight(): boolean {
  const t = document.documentElement.getAttribute('data-theme');
  const dark = themeIsDark(t);
  if (t && dark !== null) return dark;
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-color-scheme: dark)').matches;
}

const DIVERGING = {
  day: { neg: '#256abf', mid: '#f0efec', pos: '#e34948' },
  night: { neg: '#5598e7', mid: '#383835', pos: '#e66767' },
};

/** A correlation from −1 (blue) through 0 (gray) to +1 (red). */
export function divergingColor(rho: number, night = isNight()): string {
  const p = night ? DIVERGING.night : DIVERGING.day;
  const t = Math.min(1, Math.abs(rho));
  return mix(p.mid, rho < 0 ? p.neg : p.pos, t);
}

/** Stops for a legend bar from −1 to +1. */
export function divergingStops(night = isNight()): string[] {
  return [-1, -0.5, 0, 0.5, 1].map((r) => divergingColor(r, night));
}

/** Ordinal blue for counts toward a threshold: 0 is empty, then three steps; text on each. */
export function ordinalStep(count: number, threshold: number, night = isNight()): { fill: string | null; ink: 'hi' | 'inv' } {
  if (count <= 0) return { fill: null, ink: 'hi' };
  const steps = night ? ['#184f95', '#2a78d6', '#86b6ef'] : ['#86b6ef', '#3987e5', '#1c5cab'];
  const i = Math.min(steps.length - 1, Math.floor(((count - 1) * steps.length) / Math.max(1, threshold)));
  const dark = night ? i < 2 : i > 0;
  return { fill: steps[i], ink: dark ? 'inv' : 'hi' };
}
