# AutoHub design language

A description of the AutoHub web UI. Every value below is taken from the AutoHub site's source; the
`autohub-ui` package implements all of it for React (see README.md for usage).

## 1. Character in one paragraph

Motorsport-catalogue sharp. White, flat surfaces separated by 1px grey hairlines instead of shadows;
corners are almost square (2px); headings are tall, condensed, uppercase and heavy; every small label is
uppercase with wide letter-spacing; numbers (prices, counters, stats) are set in a monospace font so they
read like instrument readouts. Colour is used sparingly and with intent: one electric blue for anything
interactive or selected, one hot orange reserved for the highest-intent action on a screen, and tinted
"10% fill, 30% border" chips for status. Nothing is rounded, glossy or gradient-heavy; depth comes from
borders, not drop shadows.

## 2. Colour

| Token | Hex | Use |
| --- | --- | --- |
| base / s1 | `#FFFFFF` | App background, cards, panels, inputs |
| s2 | `#F4F6F8` | Hover fills, table header and stripes, progress tracks, muted panels |
| s3 | `#E8ECF1` | Pressed fills, scrollbar thumbs, skeleton highlight |
| border | `#D9DEE5` | Every hairline: cards, inputs, dividers, table grid |
| border-hi | `#AEBBCD` | Hovered borders, outline buttons, elevated popovers |
| accent | `#1E9AFF` | Primary action, links, focus, selected state, active tab, key numbers |
| accent-dim | `#1478CC` | Accent hover / pressed |
| fire | `#FF6000` | The one high-intent CTA per screen ("Book a viewing"), urgent counts |
| fire-dim | `#CC4D00` | Fire hover |
| gold | `#FFBA00` | Featured, pending, warnings |
| success | `#00D68F` | Verified, live, approved |
| danger | `#FF3D5A` | Errors, destructive actions, damage |
| text-hi | `#111820` | Headings, values, input text |
| text-md | `#2C3440` | Body copy (the default text colour) |
| text-lo | `#69727D` | Labels, captions, meta, placeholders |
| text-inv | `#FFFFFF` | Text on accent/fire fills and dark chrome |
| chrome | `#070A0E` (86% opaque) | Top header bar |
| ink | `#07111F` | Hero / sign-in side panels |
| whatsapp | `#25D366` | WhatsApp actions only |

**Tint rule.** Status colours are never used as solid backgrounds except the accent and fire buttons.
Chips, info panels, the danger button and the WhatsApp button use the colour at **10% opacity as fill**,
**30% as border** and **100% as text** (`bg-accent/10 border-accent/30 text-accent` in Tailwind terms). Selected
list rows use accent at 10% fill with accent text.

**Selection** (text highlight) is solid accent with white text.

## 3. Typography

Three families, all free on Google Fonts (SIL OFL):

| Family | Weights | Role |
| --- | --- | --- |
| **Barlow Condensed** | 600, 700, 800 | Display: page titles, section headings, card titles, large buttons |
| **Barlow** | 400, 500, 600 | Body text, labels, buttons, navigation |
| **JetBrains Mono** | 400, 500 | Data: prices, counters, stats, IDs, timestamps, photo counters |

| Role | Font | Size | Weight | Case | Tracking |
| --- | --- | --- | --- | --- | --- |
| Page title | Barlow Condensed | 36px | 800 | UPPER | 0.025em, line-height 1.0 |
| Section heading | Barlow Condensed | 36px | 700 | UPPER | normal |
| Card / panel title | Barlow Condensed | 24px | 700 | UPPER | normal |
| Compact title | Barlow Condensed | 18px | 700 | UPPER | 0.025em |
| Eyebrow (label above content) | Barlow | 12px | 600 | UPPER | **0.1em** (widest) |
| Form field label | Barlow | 12px | 600 | UPPER | 0.05em |
| Nav item / tab | Barlow | 12px | 600 | UPPER | 0.1em |
| Button | Barlow | 14px (sm 12px) | 600 | UPPER | 0.1em |
| Large button | Barlow Condensed | 16px | 600 | UPPER | 0.1em |
| Badge / chip | Barlow | 10px | 600 | UPPER | 0.1em |
| Body | Barlow | 14px (16px for lead text) | 400 | Sentence | normal, line-height 1.6 |
| Price / big stat | JetBrains Mono | 24px | 400 | as is | normal |
| Small data | JetBrains Mono | 12px | 400 | as is | normal |

Uppercase + wide tracking is the signature: anything that labels something is uppercase and tracked;
anything you read as prose is sentence case. Header navigation is the one exception (white, sentence
case, 14px semibold).

## 4. Shape, spacing, size

- **Radius:** 2px for buttons, inputs, badges, menus; 4px for cards; nothing rounder (avatars and hotspot
  dots are the only circles).
- **Borders:** always 1px. Emphasis lines are 2px: active sidebar item (left edge), active tab (bottom
  edge), focus ring.
- **Grid:** 4px base. Typical gaps: 8 (tight), 12, 16 (default), 20-24 (between cards), 32-40 (page
  gutters). Card padding 16-20px. Max content width 1760px.
- **Control heights:** 44px default (buttons and inputs), 36px small, 48px large, icon buttons 44x44.
  Inputs: 12px horizontal padding. Buttons: 16px horizontal padding (12 small, 24 large).
- **Accent rule:** every major section heading sits under a **40 x 1px accent line** with 24px of space
  below it. This tiny blue line is the brand's main ornament.

## 5. Depth

Flat by default; borders do the work.

| Level | Spec | Where |
| --- | --- | --- |
| Card | 1px border + `0 1px 3px rgba(7,17,31,.08)` | Listing cards, stat tiles |
| Elevated | 1px border-hi + `0 18px 48px rgba(7,17,31,.14)` | Menus, popovers, hovered cards, floating panels |
| Accent glow | 1px accent + `0 0 20px rgba(30,154,255,.18)` | Hover on featured/interactive cards |
| Fire glow | 1px fire + `0 0 20px rgba(255,96,0,.15)` | Hover on CTA cards |


## 6. Components

**Buttons** (uppercase, tracked, 2px radius, 44px tall)

| Variant | Rest | Hover |
| --- | --- | --- |
| accent (primary) | accent fill, white text | accent-dim fill |
| fire (top CTA) | fire fill, white text | fire-dim fill |
| outline (secondary) | transparent, border-hi border, text-hi | accent border and text |
| surface (default) | white, border, text-hi | s2 fill, border-hi |
| ghost (tertiary) | transparent, text-md | s2 fill, text-hi |
| danger | 10% danger fill, 30% border, danger text | solid danger, white text |
| whatsapp | 10% green fill, 30% border, green text | solid green, white text |

Disabled = 45% opacity. Loading = spinner icon before the label, button disabled.
Use **one fire button per screen**; accent for the normal primary; outline/surface for everything else.

**Badges / chips:** 10px uppercase tracked text, 2px radius, 2x8px padding, tinted per the tint rule.
Variants: neutral (s2 fill, border, text-md), accent, fire, gold, success, danger.

**Inputs:** 44px, white, 1px border, 2px radius, text-hi 14px; placeholder text-lo. Hover = border-hi,
focus = accent border (web adds a faint 30% accent ring), error = danger border with a danger message
under it. Labels sit **above** the input, 8px gap, in the uppercase field-label style.
Checkboxes are 16px squares (2px radius) that fill accent with a white tick.

**Cards:** white, 1px border, 4px radius, 16-20px padding, card shadow. Title in display style, meta in
text-lo, price in mono accent, a 1px divider before the action row.

**Stat tile:** card with an eyebrow caption on top and a 24px mono value under it; colour the value accent
(normal highlight) or fire (needs attention).

**Callout / info panel:** accent at 10% fill with a 20% accent border, eyebrow title in accent.

**Tabs:** text-only, uppercase tracked 12px; 2px bottom border transparent at rest, accent when
hovered/selected (text turns accent too). A 1px border line runs under the whole tab row.

**Sidebar navigation (dashboard):** 240px wide white column with a right hairline, 12px padding.
Items: 12px uppercase tracked, icon + label, 12x16px padding, text-md. Hover: s2 fill, text-hi.
Active: **2px accent left edge**, accent 10% fill, accent text.

**Header bar:** 64px (56px on small screens), near-black at 86% opacity with background blur, 1px white
10% bottom line. Brand left; white 14px semibold nav links centred with a **1px accent underline** that
grows from the centre on hover/active; icon actions right.

**Tables:** white, 1px border grid; header row s2 with text-lo uppercase labels; selected row accent 10%.

**Media overlays:** captions on photos use a 70% black chip with white mono text
("1/24 photos"); floating controls are 36px squares in 60% black with a 20% white border that turn
accent on hover and solid accent when active.

**Empty state:** bordered white panel, accent icon 48px, display title, one line of body text, one button.

**Skeleton:** s2 bar with an s3 highlight sweeping across every 1.6s, 4px radius.

**Scrollbars:** 10px, square, void track, s3 thumb with a 2px gap, border-hi on hover.

## 7. Motion

Quick and mechanical: 200ms for colour/border changes, 300ms ease-out for elevation and underline
growth. No bounces except the wishlist heart. Header hides on scroll down and returns on scroll up.

## 8. Where each rule lives in autohub-ui

| Rule | Implementation |
| --- | --- |
| Colours, fonts, radii, shadows | CSS variables in `tokens.css`; Tailwind names in `tailwind-preset.cjs` |
| Uppercase + tracking roles | Built into each component's classes (`uppercase tracking-widest` etc.) |
| Tint rule (10% fill / 30% border) | `Badge`, `Callout`, `Button` danger/whatsapp, using Tailwind opacity modifiers (`bg-accent/10`) |
| Accent rule | `AccentRule`, used by `SectionHeading` |
| Depth | `shadow-card`, `shadow-elevated`, `shadow-accent`, `shadow-fire`; `Card glow` |
| Focus | `.ah-focus-ring`: 2px accent ring with a 2px offset, keyboard focus only |
| Skeleton | `.ah-skeleton` shimmer |
