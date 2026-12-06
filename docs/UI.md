# UI: the design system applied to a research workstation

Pitwall uses your `autohub-ui` design language unchanged in spirit: white flat surfaces, 1px hairlines,
near-square corners, condensed uppercase headings, wide-tracked labels, **monospace numbers that read
like instrument readouts**, one electric-blue accent and one orange call to action per screen. A research
workstation needs more than a marketplace does, so this page defines how the language extends:
data-dense screens, a dark theme, charts, tables and an editor.

## 1. Rules carried over from the kit

| Kit rule | How it shows up in Pitwall |
| --- | --- |
| One **fire** button per screen | The single highest-intent action: **Submit** on a result, **New hypothesis** on Research, **Apply allocation** on Osmosis. Everything else is accent, outline, surface or ghost. |
| Accent = interactive, selected, key numbers | Selected rows, active tabs, focus rings, primary actions, links. |
| Tint rule (10% fill, 30% border, 100% text) | Status chips: PASS = success, FAIL = danger, PENDING / WARNING = gold, INFO = accent, NEUTRAL = neutral. Basis chips on the Setup Sheet (RULE, PRIOR, DATA, YOURS, TESTED). |
| Monospace for data | Every Sharpe, fitness, turnover, count, ID, timestamp and quota. Right-aligned in tables. |
| Accent rule over section headings | Every section on every screen. |
| 2px radius controls, 4px cards, 1px borders, 2px emphasis edges | Unchanged. |
| Motion: 200 ms colour, 300 ms elevation | Unchanged. No animation on data updates beyond a 200 ms value flash. |

**A useful coincidence:** BRAIN draws the train period in blue and the test period in orange. The kit's
accent (`#1E9AFF`) and fire (`#FF6000`) map onto that directly, so the charts match what BRAIN users
already know.

## 2. Accessibility fix (implemented)

Measured against WCAG AA (4.5:1 for normal text, 3:1 for large text and UI parts):

| Pairing in the kit | Contrast | AA for normal text |
| --- | --- | --- |
| White text on accent `#1E9AFF` (primary button) | ≈ 2.9:1 | Fails |
| White text on fire `#FF6000` (CTA button) | ≈ 3.0:1 | Fails |
| Accent `#1E9AFF` text on white (tabs, nav, links) | ≈ 2.9:1 | Fails |
| Success `#00D68F` / gold `#FFBA00` text on white (chips) | < 2:1 | Fails |
| Danger `#FF3D5A` text on white | ≈ 3.5:1 | Fails |

The bright brand colours stay for non-text uses (fills behind dark text, rules, chart strokes, borders,
icons). Text uses **ink** variants and fills that carry white text use **solid** variants. The values
below are the ones `packages/ui/tests/contrast.test.ts` verifies in CI for both themes, on every surface
and inside the 10%-tint chips. The first proposal (`accent-ink #1478CC`, `fire-ink #CC4D00`,
`danger-ink #D61F3C`) failed that test on grey panels and in chips and was darkened.

| Token | Day | Night | Use |
| --- | --- | --- | --- |
| `accent-ink` | `#0F6AB5` | `#5CB6FF` | Links, active tabs and nav, key numbers, focus ring |
| `fire-ink` | `#B34400` | `#FF8A47` | Fire-toned text |
| `gold-ink` | `#8A6000` | `#FFC933` | Warnings, pending |
| `success-ink` | `#007A52` | `#2EE6A6` | Pass, verified |
| `danger-ink` | `#C81A36` | `#FF7A8C` | Errors, fail |
| `accent-solid` / `accent-press` | `#1478CC` / `#0F5FA3` | same | Primary buttons (white text) |
| `fire-solid` / `fire-press` | `#C24A00` / `#A33E00` | same | The one CTA per screen |
| `danger-solid` | `#D61F3C` | same | Destructive button hover |
| `text-lo` | `#5F6873` (was `#69727D`) | `#8794A5` | Labels, captions |

Known remaining gap: hairline borders (`#D9DEE5`, 1.3:1) are below the 3:1 non-text guideline for input
boundaries. They are the kit's signature look; inputs keep visible labels and a strong focus state. Revisit
in the Phase 12 accessibility pass.

## 3. Themes

- **Day**: the kit as designed, plus the ink variants above.
- **Night**: derived from the kit's existing `ink` (`#07111F`) and `chrome` colours. Implemented and
  verified by the contrast tests:

| Token | Day | Night |
| --- | --- | --- |
| void / page | `#FFFFFF` | `#07111F` |
| base / s1 (cards) | `#FFFFFF` | `#0B1624` |
| s2 (hover, table header) | `#F4F6F8` | `#111E30` |
| s3 (pressed, skeleton) | `#E8ECF1` | `#18283D` |
| border | `#D9DEE5` | `#22344B` |
| border-hi | `#AEBBCD` | `#33496A` |
| text-hi | `#111820` | `#E9EEF4` |
| text-md | `#2C3440` | `#C2CCD8` |
| text-lo | `#69727D` | `#8794A5` |
| accent | `#1E9AFF` (ink text `#0F6AB5`) | `#1E9AFF` (ink text `#5CB6FF`) |
| fire | `#FF6000` | `#FF6000` (dark ink text on fire fills) |
| danger | `#FF3D5A` (ink `#C81A36`) | `#FF5C73` (ink `#FF7A8C`) |

The theme follows the OS by default and can be overridden in Settings. Tokens stay CSS variables, as in
the kit's `tokens.css`, so both themes share every component.

**More palettes.** Beside Day, Night and following the system (still the default), six whole
palettes: **Carbon** (near black, for OLED screens), **Paddock** (deep green, emerald accent),
**Monaco** (navy, gold), **Ember** (warm charcoal, orange) — dark — and **Dune** (warm sand, teal)
and **Glacier** (cool light, indigo) — light. Each sets every token, `data-theme="<name>"` on the
root; charts take a dark theme's steps from Night's. `packages/ui/tests/contrast.test.ts` checks
every theme the same way as Day and Night (text on every surface, inks on their chips, white on
solid fills, chart lines). Settings → Appearance shows them as swatches; the command palette lists
each (`Theme: Monaco`…).

**Backgrounds.** Behind every page and the sign-in card sits a background drawn from the current
theme's own colour tokens (accent, success, gold, text), so each one suits every theme, light or
dark: *Glow* (soft colour drifting over a dot grid, the default and the sign-in look), *Aurora* (wide
bands of colour slowly turning), *Blueprint* (a drafting grid with a lit corner), *Waves* (lines
flowing along the bottom like PnL curves) and *Plain*. Pick one in Settings → Appearance (shown as
it looks in your theme) or from the command palette (`Background: Waves`…). Movement is slow and
transform-only, so it costs little; it stops when the OS asks for reduced motion or when you tick
*Keep it still*. Cards stay opaque, so text never sits on the pattern. Code:
`components/Backdrop.tsx`, `lib/backdrop.ts`, the `pw-bg-*` rules in the kit's `components.css`.

**Music while you work.** The top right of every page (beside the page's own actions, through the
kit's `PageHeaderExtra` slot) holds a mini-player: what plays, with previous, play/pause and next.
Its panel has two tabs.

*In Pitwall* plays music in the app itself, alongside whatever else plays on the computer (Spotify,
a browser tab, a video call), with no account and no key: full tracks from **Audius** (search by
words, or what trends this week in Lo-Fi, Ambient, Electronic, Jazz, Classical or Hip-Hop) and live
**internet radio** from the Radio Browser directory (search by name, or a tag: lofi, ambient, jazz,
classical, electronic, piano). Only `https` streams a web view plays are listed (MP3, AAC, Ogg/Opus;
no HLS), and a dead station says so instead of hanging. One audio element serves the whole app, so
music keeps playing across pages and with the panel closed; tracks play on through the list, with
seek, volume (remembered) and stop, and the OS media keys work where the web view supports them.
The heart keeps a station or track under *Saved* on this computer. Directory lookups go through the
core (`crates/pw-music/src/free.rs`, tested against a stand-in for both directories); the window
plays the streams, which is why the CSP allows `https` images and audio and nothing else remote.

*Spotify* is a remote for the Spotify app you already run (Spotify Connect), not a player inside
Pitwall: the web view cannot play Spotify's protected audio everywhere. Its panel has seek, shuffle,
repeat, volume, the device to play on, your playlists and a **search** (songs play from the one you
pick onwards; albums and playlists play whole). Setup, once: create an app at
developer.spotify.com/dashboard with Web API ticked, add the redirect URI
`http://127.0.0.1:43827/callback`, add your Spotify account's email under User Management, and paste
the app's **Client ID** in the panel (no client secret: the sign-in is PKCE). The sign-in opens in
your browser and returns to a one-off listener on that port; the refresh token is kept in the OS
keychain (`pitwall.spotify`), never in files or the web view. Reading what plays works on any
account; controls need Spotify Premium, and the panel says so. The command palette has *Music: play
or pause*, *next* and *previous*. One poller serves every page (every 5 s while the window shows, 30 s
while hidden). Code: `crates/pw-music` (tested against stand-ins), the desktop's `music.rs`,
`components/MusicChip.tsx`, `lib/music.ts` (Spotify) and `lib/player.ts` (in-app).

## 4. Application shell

```
┌ Rail (chrome, 224px; 64px collapsed) ┬ Content (max 1760px, the full window height) ─────────────┐
│ PITWALL                     PREVIEW  │ PageHeader (one line)                                        │
│ ◷ Pit Wall                        1  │ Tabs · Stepper (1 Write ─ 2 Settings ─ 3 Simulate)            │
│ RUN       ◇ Mission Control       2  │ The current step only; Back / Next at its foot               │
│ RESEARCH  ⚗ Workbench · ▤ Research · ≡ Queue · ◫ Alphas (3–6)                                       │
│ PORTFOLIO ◔ Portfolio             7  │                                                              │
│ ACCOUNT   ⛁ Data · ⚙ Settings (8–9)  │                                                              │
│ ▮▮▮▯ 2,413 sims left · ● 3:12 · ⇤    │                                                              │
└──────────────────────────────────────┴──────────────────────────────────────────────────────────────┘
```

Navigation is a **rail on the left**, not a top bar ([ADR-0017](adr/0017-a-navigation-rail-and-step-flows.md)):
nine destinations no longer fit a header below 1280 px, and on a laptop the scarce dimension is
height. The rail spends width instead, groups screens by what you do there, keeps the quota and
the session at its foot, and collapses to icons (remembered). `Ctrl+1`…`Ctrl+9` still jump.

Screens are laid out to need **no page scrolling** at 1280 × 800 and above: long work is split into
**steps** (the `Stepper` in the kit: a numbered header where any open step is one click back, the
current step sliding in from the side it comes from, Back / Next at its foot, the step remembered),
lists scroll inside their card, and hints live in placeholders and labels rather than extra lines.
The SuperAlpha lab (Scope → Selections → Count → Combos & sweep → Run), the regular-alpha bench
(Write → Settings → Simulate) and a hypothesis's plan (The idea → How it will be judged) are step
flows; Settings is a list of sections with one open at a time.

- **QuotaMeter**: simulations left today (mono), a thin bar, gold when below the reserve, danger at
  zero, and a countdown to reset.
- **SessionPill**: time left on the token and time to the next biometric check. Gold at 15 minutes.
  Click to re-authenticate early.
- **Command palette** (`Ctrl/Cmd+K`, or the search box at the top of the rail): any screen or settings section, a hypothesis by title, a data field from the synced catalog (by id or description words; it opens in Data → Search fields), an alpha by id, and the common actions (back up, export, sync access, catalog or alphas, retry failed simulations, theme, sign out), found by typing a few letters; a question (or a few words) can be asked of your records, and the answer shows in the palette with its sources, each opening where it lives, and, if you let the crew answer, a short cited answer on top. Arrow keys move, Enter runs, Escape goes back or closes. Not yet: catalog fields.
- **Long lists scroll inside their panel**, never the page: the Alphas table keeps its header row and its count footer in view, and an opened alpha takes the list's place (Close returns to the list where you left it).
- **Nothing is lost by switching screens.** A screen stays as you left it once visited: text you typed and did not save, the step you were on, ideas, comparisons and results. Its live figures pause while it is hidden and are read again the moment it shows. Choices that should outlast a restart (tabs, data choices, sweeps, drafts) are also remembered on this machine.
- **Start here.** Under each screen's title, one line: anything the screen needs that is not there yet (account access, a catalog, your alphas, their daily PnL) with a Fetch button that queues the sync, then the screen's steps in order. The steps fold away (remembered per screen); what is missing always shows. Configuration lives in Settings, in the order you set Pitwall up (Session, Simulation, AI & crew, …).
- **The whole screen, no page scroll.** Every screen, tab and step fits 1280 × 650 (a 1080p screen at 150% scaling) without the page scrolling; what is long scrolls inside its own panel, and step flows keep Back and Next in view. The window opens maximized. A window smaller than about 85% of the screen in either direction is covered by a "Maximize Pitwall" notice (with a Maximize button) and takes no input until it is maximized or made full screen; work in progress keeps running. On a tiling desktop (Hyprland, Sway, i3) a window that fills its workspace counts as maximized. On short screens the navigation rail tightens its spacing so all nine screens stay in view.

## 5. Screens

| # | Screen | Purpose | Key content | Fire CTA |
| --- | --- | --- | --- | --- |
| 1 | **Sign in / Locked** | The gate | Email, password, "remember me"; Locked state with "Complete biometric check" and a live queue-paused notice | — (accent "Sign in") |
| 2 | **Pit Wall (home)** | Today at a glance, on one screen | Six figures, each opening its place: sims left today, BRAIN slots in use (against your setting), queued, candidates to review, alphas mirrored, hypotheses. **Start here**: the numbered setup steps (account access, catalog, your alphas, an AI provider) with a fix for each, and the button that syncs what is missing and starts the autopilot. **Now**: the slots in use, what is with BRAIN by source, the latest results with Sharpe and fitness. **This quarter**: pyramids active, one away and started, and the Genius figures | Start: sync, then research |
| 3 | **Research** | The ledger | Hypothesis list (status, trials, budget used, best deflated Sharpe). Hypothesis detail: card, trial table with lineage, DSR / PBO panel, plateau and ablation views, sealed / unsealed state, notes, papers | New hypothesis |
| 4 | **Workbench** | Write and simulate | A bench per alpha type (regular alpha; SuperAlpha with its selection and combo, each checked in its own scope and with the SuperAlpha settings), **Invent** (new expressions drafted from your own operators: nesting, arithmetic, transforms, logic and conditions, on the data you choose, for the structure classes you tick; with "AI Engineer too" and a provider connected, half are drafted by the Engineer for the same classes and data; each checked and never simulated before; choose which to simulate, in other universes and neutralizations too) and the **Template Studio** (the library with each template's record, empty on a new system; fill from the data you choose by a data strategy; simulate instances or run templates as a campaign) and **SPC prompts** (prompts for the SPC competition written by the AI Engineer so they never repeat, run with web search like the competition and checked as it validates them, each company's sector and listing checked, each field laid out to copy for manual submission). Split view: CodeMirror editor with inline lints and hovers; **Setup Sheet** (settings with basis chips and reasons); **Pre-flight** panel (classification: ATOM, Power Pool 6/8 operators and 2/3 fields, pyramids; dedupe status; budget left; cost of this action); result stream below | — (accent "Simulate", `Cmd+Enter`) |
| 5 | **Result** | Decide | PnL chart (train accent / test fire, masked while sealed); IS summary table; checks with **distance-to-pass** bars; IS-ladder chart with thresholds; cap / sector / industry breakdowns; RN and IC retention; local vs API correlations; integrity panel (DSR, effective N, paired tests vs siblings); description editor with AI draft; pre-submission checklist | **Submit** |
| 6 | **Alphas** | The warehouse | Filters (type, region, status, minimum Sharpe, code, tag, colour) remembered, and saved as named views; a virtualised table of up to 50,000 rows (loaded 2,000 at a time as it scrolls) that never scrolls sideways; tick rows to compare two to six side by side (figures, Sharpe by year, PnL correlation) or edit them together on BRAIN (colour, tags added or removed, name, description); export the filtered or ticked alphas as CSV. An opened alpha shows its in-sample summary, PnL, integrity, robustness (a SuperAlpha: the out-of-sample re-run of its components), most correlated, BRAIN's checks and its properties, editable | Fetch submitted (accent) |
| 7 | **Data** | Catalog and dossiers | Datasets and fields with coverage per universe, crowding (alpha and user counts), value score, multiplier, themes; natural-language field search; dossier pages; "unexplored by me" lens | Build dossier (accent) |
| 8 | **Portfolio** | Pool-level decisions | **Refresh** (top right) fetches BRAIN's pyramid counts, multipliers and simulation streak and your submitted alphas (every region, or one region × delay), then reads every tab again. Tabs in order of use: **Pyramids & Genius** first (BRAIN's pyramids with its counts and multipliers, each marked Active, One away or Started for this quarter, a switch to your live alphas per pyramid instead, where to aim next with the highest multiplier first, and the Genius figures to two decimals from fetched data only: a figure not fetched shows a dash); **Osmosis** in four steps (the scope and how many of its alphas should hold points; the method, with the two-year optimiser as the main one and every other selectable; clear the scope's points; save, dry-run and apply); Plans; Pool map; Combo lab | Apply on BRAIN |
| 9 | **Queue** | Race control | Running / queued / done, by batch; quota timeline; rate-limit headroom; API health; pause and resume; cancel one, the ticked ones, or every waiting one (from a source, or from everywhere but campaigns, which are paused with their campaign) in one action | — |
| 10 | **Journal** | Reflection | Weekly review, KPIs, notes search, papers library | — |
| 11 | **Settings** | Control | Account and session, budgets and reserve, rulebook editor, AI providers and privacy, theme, data location, backup and export, API dashboard | — |

Layout rules that hold on every screen: tables never scroll sideways (fixed layouts, columns that
hide on narrow windows, long expressions wrap); long lists live in tabs or collapsible panels that
remember whether they were open; a sync or job button that is already running shows its task instead
of starting a twin.

## 6. Charts (uPlot, canvas)

- PnL: cumulative line; train in accent, test in fire, a test segment masked behind a "Sealed" overlay
  until unsealed; drawdown shaded in danger at 10%; hover shows mono values.
- IS ladder: bars for the 2-, 3-, …, 10-year Sharpe, with fail and pass thresholds from the rulebook as
  gold and success lines.
- Breakdowns: horizontal bars for cap buckets, sectors and industries; diverging around zero.
- Correlation map: canvas or WebGL heatmap (thousands of alphas), single-hue for |ρ| and diverging for
  signed ρ, with cluster boundaries in border-hi.
- Comparison overlays: at most five series; other series in neutral greys.
- Axes use the data font (JetBrains Mono, 11 px); titles use the eyebrow style.

## 7. Tables

TanStack Table + Virtual. Header on s2 with text-lo uppercase eyebrow labels; 36 px compact or 44 px
comfortable rows; numbers right-aligned in mono; selected row accent at 10%; sticky ID column; keyboard
navigation (`J` / `K`, `Enter` to open, `Space` to select).

## 8. Components to add (same language as the kit)

| Component | Notes |
| --- | --- |
| `DataTable` | Virtualised, sortable, column presets, keyboard navigation. |
| `Chart` (`LineChart`, `BarChart`, `LadderChart`) | uPlot wrappers using the theme tokens. |
| `Heatmap` | Canvas / WebGL for large matrices. |
| `CodeEditor` | CodeMirror 6 with the Fast Expression language package and WASM diagnostics; themed. |
| `CommandPalette` | `Cmd+K`, fuzzy search across entities and actions. |
| `SplitPane` | Resizable, persisted. |
| `Dialog`, `Drawer`, `Popover`, `Menu`, `Tooltip` | Elevated depth level from the kit (border-hi + soft shadow). |
| `KeyValue`, `MetricDelta`, `CheckRow` | Stats grids; a value with a delta; a test row with a distance-to-pass bar. |
| `QuotaMeter`, `SessionPill`, `BasisChip`, `Sparkline`, `Stepper` (checklist), `ExpressionDiff`, `TagInput` | Workstation-specific pieces. |

## 9. Interaction

- Keyboard first: `Cmd+K` palette; `Cmd+Enter` simulate; `Cmd+Shift+Enter` add to queue; `/` focus
  search; `G` then `A` / `R` / `D` / `P` / `Q` to switch screens.
- Every destructive or quota-spending action states its cost before it happens ("This runs 8
  simulations; 2,413 left today").
- Toasts use the kit's `toastOptions` with react-hot-toast; long operations show progress in the Queue
  screen, not in toasts.
- Loading uses `Skeleton`; empty uses `EmptyState` with one action; errors use `ErrorState` with retry.
