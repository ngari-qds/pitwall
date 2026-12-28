/**
 * WCAG 2.2 contrast for every text pairing the components use, in both themes. Values are read from
 * tokens.css, so a token edit that breaks legibility fails here.
 */
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

const css = readFileSync(new URL('../src/styles/tokens.css', import.meta.url), 'utf8');

function block(selector: string): Record<string, string> {
  const start = css.indexOf(selector);
  if (start < 0) throw new Error(`missing ${selector}`);
  const open = css.indexOf('{', start);
  const close = css.indexOf('}', open);
  const vars: Record<string, string> = {};
  for (const m of css.slice(open + 1, close).matchAll(/--c-([\w-]+):\s*(#[0-9a-fA-F]{6})\s*;/g)) {
    vars[m[1]] = m[2];
  }
  return vars;
}

const day = block(':root {');
const night = { ...day, ...block(":root[data-theme='night'] {") };
// Every named palette: complete on its own, checked like Day and Night.
const named = [...css.matchAll(/:root\[data-theme='([a-z]+)'\] \{/g)].map((m) => m[1]).filter((n) => n !== 'night' && n !== 'day');

type Rgb = [number, number, number];
const rgb = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
const channel = (c: number) => {
  const s = c / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
};
const luminance = ([r, g, b]: Rgb) => 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
export function contrast(a: Rgb, b: Rgb): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}
/** `fg` at `alpha` over `bg`: the kit's 10%-fill chips. */
const over = (fg: Rgb, bg: Rgb, alpha: number): Rgb => fg.map((c, i) => Math.round(c * alpha + bg[i] * (1 - alpha))) as Rgb;

const TEXT = 4.5;
const UI = 3;

const statusInks = [
  ['accent-ink', 'accent'],
  ['fire-ink', 'fire'],
  ['gold-ink', 'gold'],
  ['success-ink', 'success'],
  ['danger-ink', 'danger'],
] as const;

const themes: [string, Record<string, string>][] = [['day', day], ['night', night], ...named.map((n) => [n, { ...day, ...block(`:root[data-theme='${n}'] {`) }] as [string, Record<string, string>])];

describe('named themes', () => {
  it('are there, each a whole palette', () => {
    expect(named).toEqual(['carbon', 'slate', 'paddock', 'monaco', 'ember', 'dune', 'glacier', 'graphite', 'mist', 'iris', 'linen']);
    for (const n of named) expect(Object.keys(block(`:root[data-theme='${n}'] {`)).length).toBeGreaterThanOrEqual(30);
  });
});

for (const [name, t] of themes) {
  const c = (k: string) => {
    if (!t[k]) throw new Error(`${name}: token --c-${k} is missing`);
    return rgb(t[k]);
  };
  describe(`${name} theme`, () => {
    for (const fg of ['text-hi', 'text-md', 'text-lo']) {
      for (const bg of ['base', 'surface-1', 'surface-2']) {
        it(`${fg} on ${bg}`, () => expect(contrast(c(fg), c(bg))).toBeGreaterThanOrEqual(TEXT));
      }
    }
    for (const [ink, bright] of statusInks) {
      for (const bg of ['surface-1', 'surface-2']) {
        it(`${ink} on ${bg}`, () => expect(contrast(c(ink), c(bg))).toBeGreaterThanOrEqual(TEXT));
      }
      it(`${ink} on its 10% chip`, () => {
        expect(contrast(c(ink), over(c(bright), c('surface-1'), 0.1))).toBeGreaterThanOrEqual(TEXT);
      });
    }
    for (const fill of ['accent-solid', 'accent-press', 'fire-solid', 'fire-press', 'danger-solid']) {
      it(`text-inv on ${fill}`, () => expect(contrast(c('text-inv'), c(fill))).toBeGreaterThanOrEqual(TEXT));
    }
    // WCAG 1.4.11: a chart line is a graphical object, so 3:1 against every surface it is drawn on,
    // including its own 10% area wash.
    for (const bg of ['surface-1', 'surface-2']) {
      it(`chart-1 line on ${bg}`, () => expect(contrast(c('chart-1'), c(bg))).toBeGreaterThanOrEqual(UI));
    }
    it('chart-1 line on its 10% area wash', () => {
      expect(contrast(c('chart-1'), over(c('chart-1'), c('surface-1'), 0.1))).toBeGreaterThanOrEqual(UI);
    });
    it('focus ring stands out from the page', () => {
      expect(contrast(c('accent-ink'), c('base'))).toBeGreaterThanOrEqual(UI);
      expect(contrast(c('accent-ink'), c('surface-1'))).toBeGreaterThanOrEqual(UI);
    });
  });
}

describe('the measurement itself', () => {
  it('matches known WCAG values', () => {
    expect(contrast(rgb('#000000'), rgb('#FFFFFF'))).toBeCloseTo(21, 5);
    expect(contrast(rgb('#1E9AFF'), rgb('#FFFFFF'))).toBeCloseTo(2.94, 1);
    expect(contrast(rgb('#777777'), rgb('#FFFFFF'))).toBeCloseTo(4.48, 1);
  });
});
