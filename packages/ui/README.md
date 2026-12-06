# @pitwall/ui

The `autohub-ui` design system (v1.0.0), vendored as source so Pitwall can extend it. `DESIGN.md` is the
kit's own description of the language and still applies. What changed, and why:

| Change | Why |
| --- | --- |
| **Ink tokens** for text and icons: `accent-ink`, `fire-ink`, `gold-ink`, `success-ink`, `danger-ink` | The bright brand colours read at 1.6–3.5:1 as text on white, below WCAG AA (4.5:1). Components now use the ink variants for text; the bright colours stay for fills, rules, borders and chart strokes. |
| **Solid tokens** for fills that carry white text: `accent-solid`, `accent-press`, `fire-solid`, `fire-press`, `danger-solid` | White on `#1E9AFF` is 2.9:1. Buttons now use the kit's own hover shade (`#1478CC`) at rest and a deeper pressed shade. |
| **Night theme** (`<html data-theme="night">`, or the OS preference when the attribute is absent) | A workstation is used for hours, often in the evening. Derived from the kit's `ink` and `chrome`. |
| `text-lo` `#69727D` → `#5F6873` | `#69727D` sits at 4.5:1 on the grey `s2` panels: legal by a hair. |
| Focus ring uses `accent-ink` | Non-text contrast (3:1) against white. |
| **Self-hosted fonts** (`fonts.css`, via `@fontsource`) instead of Google Fonts | Works offline and under a strict Content-Security-Policy. |
| `Kbd`, `KeyValue`, `MetricDelta` | Small workstation pieces in the same language. |

`tests/contrast.test.ts` reads `src/styles/tokens.css` and checks every text pairing the components use
(body text on every surface, each ink on its surfaces and inside its 10% chip, white on every solid fill,
the focus ring) in **both** themes. A token edit that hurts legibility fails CI.

## Use

```css
/* app stylesheet: imports first, then Tailwind */
@import '@pitwall/ui/fonts.css';
@import '@pitwall/ui/tokens.css';
@import '@pitwall/ui/base.css';
@import '@pitwall/ui/components.css';
@tailwind base;
@tailwind components;
@tailwind utilities;
```

```js
// tailwind.config.cjs
module.exports = {
  presets: [require('@pitwall/ui/tailwind-preset')],
  content: ['./src/**/*.{ts,tsx}', '../../packages/ui/src/**/*.{ts,tsx}'],
};
```

Ownership and licence of the vendored kit are open item 0.7 in `docs/ROADMAP.md`.
