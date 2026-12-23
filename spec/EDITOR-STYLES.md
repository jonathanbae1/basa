# Editor styles

## How to implement

Values of every token are in section 1 (light, dark, and per accent); a token is declared once, in `tokens.css`, on `:root` (light), `:root[data-theme="dark"]`, and `:root[data-accent="<name>"]` (with the dark pair under both attributes). `:root[data-colorful="false"]` switches the colorful roles off (1.3). Component files contain no literal colour, radius, shadow, z-index, duration or font stack: they use the tokens; spacing and sizes that are not tokens are literals from the tables. Selectors come from `hooks.json`; a hook that no source emits is not styled. No `!important` except the reduced-motion rule (2).

**Token names (complete list).**

- Surfaces and text, themed: `--surface-page`, `--surface-raised`, `--surface-control`, `--surface-code`, `--hover`, `--press`, `--text`, `--text-2`, `--text-3`, `--line`, `--line-strong`, `--on-fill`, `--danger`, `--focus-ring` (the accent itself: 3:1 against the page for a ring), `--selection` (equals `--accent-select`).
- Callout tones, themed alike: `--tone-note`, `--tone-tip`, `--tone-warning`, `--tone-danger` (base colours; fill alpha 0.08/0.08/0.09/0.07, border alpha 0.22 are literals).
- Accent, per accent and theme: `--accent` and `--accent-soft` (**interfaces**: script reads them, and the 8 `--accent` values equal the native shells'), `--accent-ink`, `--accent-mix`, `--accent-quiet` (the "soft" column of 1.2), `--accent-wash`, `--accent-select`, `--accent-line`.
- Colour names, themed, for each `<n>` in `gray brown orange yellow green blue purple pink red`: `--c-<n>-text`, `--c-<n>-mark`, `--c-<n>-chip`, `--c-<n>-chip-text`, `--c-<n>-column` (45 tokens, values in the table of 1.3).
- Type: `--font-sans`, `--font-serif`, `--font-mono`; `--fs-ui`, `--fs-ui-sm`, `--fs-ui-xs`; `--fs-page`, `--lh-page`; `--fs-title`, `--lh-title`, `--tracking-title`; `--fs-h1` through `--fs-h6`, `--lh-heading`, `--weight-heading`, `--tracking-heading`. Sizes and per-page variants are in 1.4.
- Space: `--sp-2`, `--sp-4`, `--sp-6`, `--sp-8`, `--sp-10`, `--sp-12`, `--sp-14`, `--sp-16`, `--sp-20`, `--sp-24`, `--sp-40`, `--sp-56` (the number is the pixels).
- Radius: `--r-2`, `--r-3`, `--r-4`, `--r-5`, `--r-6`, `--r-7`, `--r-8`, `--r-10`, `--r-pill` (999px; the 50% of dots stays a literal).
- Shadow: `--shadow-popover`, `--shadow-card`, `--shadow-ring`.
- Layers: `--z-raised` (1), `--z-sticky` (2), `--z-title` (3), `--z-rail` (5), `--z-find` (20), `--z-selectbox` (40), `--z-dropcursor` (50), `--z-float` (60).
- Motion: `--ease` (`cubic-bezier(0.333333, 1, 0.666667, 1)`), `--ease-pop` (checkbox), `--dur-1` through `--dur-5` (120, 140, 160, 200, 240 ms), `--dur-pop` (220 ms).
- Written by script, not declared in CSS: `--columns` (column count on `div.columns`).

**Files** (replace the old stylesheets; `main.tsx` imports them in this order, after the font and KaTeX imports):

| file | owner group | contents |
|---|---|---|
| `tokens.css` | tokens | every token above, `html`/`body`/root rules, `::selection`, focus rules, scrollbars, reduced motion, `article.page` font/width classes (2, 2.1, 1.x) |
| `frame.css` | page frame | 3.1–3.5 |
| `blocks.css` | blocks | block rows of 3.6, 3.7–3.11, the selection and drag parts of 3.13 |
| `marks.css` | inline marks | inline rows of 3.6 (`strong em s u code mark a sup`, `span.text-*`, `mark.bg-*`), 3.12, colorful off |
| `overlays.css` | overlays and menus | 3.14, 3.15 and the shared controls (`.button`, `.icon-button`, `.link-button`, `.text-input`, `.chip` base is in database) |
| `database.css` | database views | 3.16–3.21 (also the property rows of 3.3, which reuse 3.21) |
| `touch.css` | touch | the `(pointer: coarse)` and narrow-window rules of 2 and 2.1, the touch rows of 3.13 (`block-ghost`, `block-drop-line`, `is-dragging`) |
| `print.css` | print | the `@media print` rule set of 2 |

**Style groups and reference sections:**

| group | contract sections | screenshots | measurements to check against |
|---|---|---|---|
| tokens | 1, 2, 2.1 | any of them, both themes | `tokens.json`, `pseudo.json` |
| page frame | 2.1, 3.1–3.5 | `blocks-heading-page`, `blocks-columns-toc`, `row`, `emoji` | `outlines.json` frame-*, `variants.json` `width-*`, `reading-mode` |
| blocks | 3.6 (blocks), 3.7–3.11, 3.13 | `blocks-callout-tones`, `blocks-details-open`, `blocks-details-marks`, `blocks-e2-bid-code`, `blocks-e2-bid-rule`, `blocks-e2-e2-image-title`, `blocks-e2-e2-video`, `blocks-mixed-tasks`, `blocks-notion-blocks`, `blocks-ordinary-quote`, `blocks-remote-image`, `blocks-table-plain`, `blocks-wiki-callout-math`, `block-handle` | `elements-*.json` blocks-* shots, `states.json` |
| inline marks | 3.6 (marks), 3.12, 1.3, 1.2 | `blocks-details-marks`, `blocks-wiki-callout-math`, `blocks-e2-e2-link-title`, `blocks-e2-e2-footnote`, `blocks-ordinary-quote` | `variants.json` `colorful-off`, `accent-*` |
| overlays/menus | 3.14, 3.15 | `slash`, `find`, `emoji`, `property-select`, `block-handle`, `date-menu` | `states.json`, `outlines.json` menus |
| database views | 3.16–3.21, 3.3, 1.3 | `database-table`, `-board`, `-list`, `-gallery`, `-calendar`, `-chart`, `-timeline`, `row`, `property-select` | `elements-*.json` db-* shots |
| touch | 2 (Touch), 2.1, 3.13 | none exist | `variants.json` `viewport-390`, `viewport-390-touch`, `viewport-900` |
| print | 2 (Print) | none exist | `variants.json` `print:light` |


The tables describe the editor's styles and layout. [`editor-styles/hooks.json`](editor-styles/hooks.json) lists the classes, attributes and states the DOM can carry.

**How to read the tables.** `selector` is the element as the DOM carries it (tag, classes, state attributes). `size` is the box measured in the scene (fluid widths are the 1400 px values). Layout shorthand: `ai`/`jc` align-items/justify-content, `ov` overflow, `z` z-index, `minw`/`maxw`/`minh`/`maxh`, `grow`/`shrink`/`basis`, `tf` transform, `va` vertical-align, `tl` table-layout, `cols` grid columns, insets as `t: r: b: l:`. Box: `p` padding, `m` margin (top right bottom left), `b`/`bt`/`br`/`bb`/`bl` borders, `r` radius. Text: `weight size/line-height colour`, then family only where it differs from the inherited one (`Inter` is the default), `ls` letter-spacing, `td` text-decoration, `ta`, `ws` white-space, `to` text-overflow, `cur` cursor. Paint: `bg`, `bgi` background-image, `sh` box-shadow, `op` opacity, `ol` outline, `us` user-select, `pe` pointer-events; motion `tr property duration easing`. A colour written as a token name (`text`, `line`, `accent-wash`…) is the light value of that token; the **dark** column gives only what differs in the dark theme (`fg` is the text colour). Colours that came out of `color-mix` are written the way the browser resolved them, `color(srgb r g b / a)`, with channels 0–1. Rows that differ only in their position or width are merged.

**Current layout.** The tables of captured measurements below record the original design; sections 1 and 2 take precedence. The UI base is 14 px and sans page text is 17 px. The dark theme sets `color-scheme: dark`. The body paints the page; the page scrolls inside `.page-scroll`, not the window. There are nine colour names (`COLORS` of the core: gray brown orange yellow green blue purple pink red).

## 1. Tokens

Names are this contract's own. A stylesheet may spell them as custom properties on `:root` (light) and `:root[data-theme="dark"]`. **Only `--accent` and `--accent-soft` are interfaces**: script reads `--accent-soft` (`PageEditor.tsx:438`, the glow of a block a link opened at) and passes `var(--accent)` to the drop cursor (`extensions.ts:148`), and `--columns` is written inline on `div.columns` by script (`Structure.ts:127`, the column count).

### 1.1 Colour

| token | light | dark | used for |
|---|---|---|---|
| `surface-page` | #f4f2ec | #121517 | body, scroller, table grips |
| `surface-raised` | #fff | #202529 | popovers, menus, TOC panel, pickers |
| `surface-control` | #fff | #191d20 | `.button`, `.text-input` fields |
| `surface-code` | #ebe8e0 | #191d20 | code, table headers and starter choices |
| `hover / press` | rgba(21, 24, 26, 0.05) / rgba(21, 24, 26, 0.086) | rgba(243, 241, 235, 0.055) / rgba(243, 241, 235, 0.09) | hover and selected-row fills of buttons, tabs, rows, menu items, progress tracks |
| `text` | #15181a | #f3f1eb | body text and headings |
| `text-2` | #555c63 | #9ca4ac | labels, icons, table headers, quote text |
| `text-3` | #60676e | #858d95 | placeholders, muted counts, hints |
| `line` | #e0ded9 | #282b2c | table cells, panels, separators, toolbar dividers |
| `line-strong` | #cccbc6 | #3f4141 | control borders, scrollbar thumb colour, frozen-column edge |
| `on-fill` | #fff | #121517 | text and ticks on an accent fill; coloured chips have their own `c-<name>-chip-text` |
| `danger` | #b04420 | #e6734e | destructive menu items, error text, today line of the timeline (light value in both themes) |
| `tone-note / tip / warning / danger` | wash rgba(79, 122, 168, 0.08) / rgba(77, 138, 92, 0.08) / rgba(183, 121, 31, 0.09) / rgba(179, 38, 30, 0.07), border 0.22 alpha of the same rgb | unchanged (translucent) | callout fills and borders (see 3.7) |
| `focus ring (fields)` | border accent, `0 0 0 3px` accent-wash | border accent (dark), ring rgba(79, 154, 117, 0.15) | text inputs, selects; buttons use `ol` rules in the tables |
| `selection` | rgba(58, 126, 93, 0.18) | rgba(79, 154, 117, 0.28) | `::selection` on every element, text colour kept |

Success and warning have no UI colour of their own: the callout tones above and the yellow/green chips carry them. Facts: `tokens.json`, `elements-*.json`.

### 1.2 The nine accents

`html[data-accent]` takes `sage ember ocean aqua violet forest rose amber graphite` (default `sage`). The element tables in section 3, and the mix and quiet columns of every accent but `sage`, were measured with the earlier neutrals and the default `violet`: read their colours through the tokens in 1.1. The first two columns are **copied into the desktop shell** and measured here as `--accent`; they must keep exactly these values. Every accent-coloured value in the editor is one of the derived roles below (all measured, light then dark).

<!-- generated:begin accents -->
| accent | `--accent` light | dark | `--accent-ink` (links, h1) light | dark | `--accent-mix` (h3) light | dark | `--accent-quiet` (page-kind icon) light | dark |
|---|---|---|---|---|---|---|---|---|
| sage | #3a7e5d | #4f9a75 | rgb(49, 107, 78) | rgb(94, 175, 134) | color(srgb 0.159 0.322 0.245) | color(srgb 0.544 0.764 0.644) | color(srgb 0.295 0.454 0.395) | color(srgb 0.405 0.581 0.515) |
| ember | #c0582f | #e27d50 | rgb(163, 69, 31) | rgb(239, 150, 112) | color(srgb 0.481 0.223 0.121) | color(srgb 0.933 0.689 0.585) | color(srgb 0.661 0.436 0.357) | color(srgb 0.730 0.513 0.416) |
| ocean | #1e88d8 | #4aa8f0 | rgb(23, 105, 173) | rgb(124, 192, 245) | color(srgb 0.097 0.322 0.511) | color(srgb 0.618 0.804 0.950) | color(srgb 0.311 0.540 0.721) | color(srgb 0.403 0.605 0.761) |
| aqua | #0a9bc4 | #2ec4e8 | rgb(8, 125, 158) | rgb(109, 214, 239) | color(srgb 0.056 0.377 0.470) | color(srgb 0.576 0.865 0.933) | color(srgb 0.268 0.581 0.678) | color(srgb 0.342 0.666 0.743) |
| violet | #6b5cf0 | #9d90ff | rgb(85, 70, 214) | rgb(182, 172, 255) | color(srgb 0.267 0.226 0.623) | color(srgb 0.777 0.749 0.977) | color(srgb 0.477 0.445 0.773) | color(srgb 0.582 0.554 0.793) |
| forest | #2f8f5b | #4fbf82 | rgb(35, 115, 71) | rgb(125, 212, 163) | color(srgb 0.130 0.349 0.231) | color(srgb 0.620 0.859 0.725) | color(srgb 0.348 0.555 0.452) | color(srgb 0.413 0.655 0.523) |
| rose | #d63f6e | #f06a94 | rgb(179, 47, 88) | rgb(245, 149, 180) | color(srgb 0.525 0.163 0.278) | color(srgb 0.950 0.686 0.771) | color(srgb 0.708 0.382 0.493) | color(srgb 0.761 0.472 0.562) |
| amber | #c97a0a | #f0a830 | rgb(166, 99, 6) | rgb(245, 192, 96) | color(srgb 0.489 0.305 0.052) | color(srgb 0.950 0.804 0.541) | color(srgb 0.680 0.510 0.277) | color(srgb 0.761 0.605 0.347) |
| graphite | #4b5563 | #b4bcc8 | rgb(55, 65, 81) | rgb(209, 214, 222) | color(srgb 0.185 0.212 0.258) | color(srgb 0.851 0.865 0.887) | color(srgb 0.408 0.430 0.469) | color(srgb 0.631 0.649 0.674) |

Check: the `--accent` read from the page in every accent variant equals the native table above (tokens.json).
<!-- generated:end accents -->


Alpha roles are the accent rgb with a fixed alpha: **soft** `--accent-soft` = accent at 0x1c ≈ 0.11 (light) / 0x26 ≈ 0.15 (dark); **wash** 0.11 / 0.15 (today cells, page-link and event fills, banner, active icon button); **select** 0.18 / 0.28 (`::selection`, block selection); **line** 0.35 / 0.45 (outlines of links, quote bar, timeline bars, suggestion icon, block-select box). Solid uses: checked boxes, progress fill, switch on, active tab underline-free fills, caret (`caret-color` on the editor is the accent in light, the soft mix in dark), drop cursor (2 px, `var(--accent)`), `h2::before` bar.

### 1.3 The nine colour names

Written by the core as `<span style="color:#hex">` and `<mark style="background:#hex">` and shown as `span.text-<c>[data-color]` / `mark.bg-<c>[data-color]`; chips (`span.chip.color-<c>`), board columns (`section.db-column.color-<c>`), chart swatches and tag chips (8 colours, never gray) use the same names. Measured:

<!-- generated:begin colour-names -->
| name | text light | text dark | highlight light | highlight dark | chip light | chip dark | chip text | board column light | board column dark |
|---|---|---|---|---|---|---|---|---|---|
| gray | rgb(94, 90, 82) | rgb(201, 195, 184) | rgba(120, 116, 108, 0.16) | rgba(200, 195, 185, 0.14) | rgb(142, 142, 147) | rgb(110, 110, 115) | rgb(255, 255, 255) | color(srgb 0.960118 0.960118 0.961882) | color(srgb 0.128039 0.128039 0.129804) |
| brown | rgb(122, 82, 50) | rgb(217, 179, 148) | rgba(150, 100, 60, 0.16) | rgba(190, 140, 100, 0.18) | rgb(162, 114, 79) | rgb(140, 97, 66) | rgb(255, 255, 255) | color(srgb 0.967176 0.950235 0.937882) | color(srgb 0.138627 0.123451 0.11251) |
| orange | rgb(163, 82, 28) | rgb(240, 169, 113) | rgba(214, 120, 40, 0.16) | rgba(230, 140, 70, 0.18) | rgb(242, 113, 28) | rgb(221, 106, 28) | rgb(255, 255, 255) | color(srgb 0.995412 0.949882 0.919882) | color(srgb 0.167216 0.126627 0.099098) |
| yellow | rgb(135, 98, 20) | rgb(233, 203, 109) | rgba(214, 170, 40, 0.22) | rgba(230, 190, 70, 0.18) | rgb(245, 184, 0) | rgb(217, 163, 0) | rgb(43, 33, 0) | color(srgb 0.996471 0.974941 0.91) | color(srgb 0.165804 0.146745 0.0892157) |
| green | rgb(58, 110, 71) | rgb(147, 207, 159) | rgba(77, 138, 92, 0.16) | rgba(110, 180, 125, 0.18) | rgb(34, 165, 101) | rgb(31, 146, 89) | rgb(255, 255, 255) | color(srgb 0.922 0.968235 0.945647) | color(srgb 0.100157 0.140745 0.120627) |
| blue | rgb(59, 98, 140) | rgb(156, 193, 234) | rgba(79, 122, 168, 0.16) | rgba(110, 160, 215, 0.18) | rgb(47, 128, 237) | rgb(42, 114, 212) | rgb(255, 255, 255) | color(srgb 0.926588 0.955176 0.993647) | color(srgb 0.104039 0.129451 0.164039) |
| purple | rgb(103, 70, 140) | rgb(198, 168, 236) | rgba(130, 94, 170, 0.16) | rgba(170, 135, 215, 0.2) | rgb(139, 92, 246) | rgb(124, 79, 240) | rgb(255, 255, 255) | color(srgb 0.959059 0.942471 0.996824) | color(srgb 0.13298 0.117098 0.173922) |
| pink | rgb(154, 58, 108) | rgb(239, 163, 201) | rgba(196, 84, 140, 0.15) | rgba(225, 120, 175, 0.18) | rgb(230, 74, 152) | rgb(209, 63, 136) | rgb(255, 255, 255) | color(srgb 0.991176 0.936118 0.963647) | color(srgb 0.16298 0.111451 0.137216) |
| red | rgb(163, 48, 42) | rgb(243, 154, 144) | rgba(179, 38, 30, 0.13) | rgba(240, 122, 110, 0.18) | rgb(235, 77, 77) | rgb(214, 69, 69) | rgb(255, 255, 255) | color(srgb 0.992941 0.937176 0.937176) | color(srgb 0.164745 0.113569 0.113569) |
<!-- generated:end colour-names -->


Database chips use a 15% tint of their category colour over the page with dark or light text mixed from the same colour and the page ink. **Colorful off** (`html[data-colorful="false"]`): h1 and h3, page-kind icons, the quote bar and list markers go neutral. Tag chips use `accent-wash` and `accent-ink`. Headings align with the text; there is no extra marker before h2. A divider is a single `line-strong` rule.

### 1.4 Type

Use **Inter Variable** with **Pretendard** for Hangul in the UI and sans pages, **JetBrains Mono Variable** with **D2Coding** for code and mono pages, and **Libron** with **RIDI Batang** for serif pages. The page choice applies to titles and headings too. Inline and fenced code always use the mono stack.

| role | size / line-height / weight / tracking | where |
|---|---|---|
| ui base | 14 / 20.3 / 400 | body, view, buttons inherit |
| ui small (buttons, table header) | 13 / 18.85–21 / 500 | `.button.small`, `th` |
| ui tiny label | 12 / 17.4 / 400–550 | section labels, kbd, calc |
| page text | 17 / 1.65 / 400 | `.tiptap` (sans). Serif 18 / 1.74; mono 14.5 / 1.79 |
| h1 | 1.8em / 1.32 / 710 / −0.018em | text with 16% accent ink |
| h2 | 1.42em / 1.32 / 660 / −0.018em | text |
| h3 | 1.18em / 1.32 / 660 / −0.018em | text with 16% accent ink |
| h4–6 | 1.04, 0.96, 0.9em / 1.32 / 660 / −0.018em | text; text-2 for h6 |
| page title | 38 / 1.18 / 710 / −0.032em | database titles cap at 32; compact and touch sizes below |
| table text | 0.9em / 1.5 / 400, th 600 | tabular figures; 1em on touch |
| strong | 650 | page text |
| code | inline 0.82em (minimum 13.5 px); block 13.5 / 1.6 | mono |

Heading sizes scale with page text, including the corresponding toggle summaries. Serif and mono pages use neutral tracking. Titles, headings, paragraphs, list items and table cells use `word-break: keep-all` and `overflow-wrap: anywhere` so Korean words wrap at spaces unless a single word would overflow.

### 1.5 Space, radius, shadow, layers, motion

**Spacing** (typical measured paddings, margins, gaps; not a closed scale): 2 · 4 · 6 · 8 · 10 · 12 · 14 · 16 · 20 · 24 · 40 · 56 px; text blocks use `em` margins (see 1.4). **Radius**: 2 (mark, heading bar) · 3 (links, image handles) · 4 (icon buttons, inputs rows, chips) · 5 (property rows) · 6 (buttons, code blocks) · 7 (suggestion rows) · 8 (popovers, cover, cards) · 10 (TOC panel, page icon) · 999 (progress) · 50% (dots). **Shadows**: popover `0 1px 2px rgba(30,25,20,.06), 0 10px 28px rgba(30,25,20,.10)` light, `0 1px 2px rgba(0,0,0,.3), 0 12px 32px rgba(0,0,0,.4)` dark; card `0 1px 1px rgba(0,0,0,.03)`; focus ring `0 0 0 3px accent-wash`; segmented active `0 1px 2px rgba(0,0,0,.08)`; switch thumb `0 1px 2px rgba(0,0,0,.25)`. **z-index**: 1 (code language select, toc, resize handles) · 2 (table grips, frozen columns) · 3 (timeline titles) · 5 (toc rail) · 20 (find bar) · 40 (block-select box) · 50 (drop cursor) · 60 (every floating layer).

**Motion**: use `--ease` for state changes, with `--dur-2` for hover controls and the outline panel, `--dur-3` for switches, and `--dur-4` and `--dur-5` for progress and completion. The checkbox uses `--dur-pop` with `--ease-pop`. Durations stay within 120–240 ms; reduced motion makes transitions and animations effectively instant (2).

## 2. Global rules

- **Root and body.** `html` has no background and selects `color-scheme: dark` in dark mode; `body` paints `surface-page`, colour `text`, 14 px/20.3 Inter with Pretendard for Korean, margin 0. `div#root > div.view` fills the window as a flex container; `div.page-scroll` is the only scroller (`overflow-y: auto`, `overflow-x: hidden`, `min-width/height: 0`). `scroll-behavior` is auto.
- **Selection.** `::selection` background `accent-select`, colour unchanged, on every element including inputs.
- **Spaces on the editor root.** The root (`div.ProseMirror.tiptap`) declares `white-space: pre-wrap` itself. Headless
  Chromium measures `break-spaces` there, set by Tiptap's injected style, which overrides it. In the Mac app that injected
  rule cannot be relied on: with the root left at `normal`, WebKit saves a space typed after a link at the end of a
  paragraph as U+00A0, and with `pre-wrap` it saves U+0020. ProseMirror requires a preserving `white-space` on the editable.
- **Caret.** The insertion point uses `--accent`. In Settings → Editor → Text cursor, Blink stops after 10 seconds
  of inactivity and leaves the cursor visible. Smooth blink fades instead of switching on and off. Glide controls
  short moves on the same line (80 ms by default, 0 ms for instant). Reduced motion keeps the cursor solid and
  moves it instantly. Composition and ambiguous line wraps use the native caret.
- **Focus.** Mouse focus draws no ring on buttons; `:focus-visible` (keyboard) draws `outline: 2px solid` accent at 0.5 alpha (rgba(107, 92, 240, 0.5) light) with `outline-offset: 1px` on buttons, tool buttons, links and rows (the state tables of 3 repeat it); fields draw the 3 px wash ring plus an accent border on `:focus`. The editor root has `outline: none` and `border-radius 4px`.
- **Placeholder.** Fields: `::placeholder` `text-3`. Editor: the empty current block shows `::before { content: attr(data-placeholder) }` in `text-3` (`p.is-editor-empty.is-empty` on an empty page, `h1…h6.is-empty`, `summary.is-empty`), float left, height 0, pointer-events none.
- **Scrollbars.** `scrollbar-width: thin; scrollbar-color: line-strong transparent` (dark `rgb(60,60,60)`) on scrollers; no `::-webkit-scrollbar` rules (`pseudo.json`).
- **Cursor.** `pointer` on buttons, `col-resize` on resize handles, `grab` on draggable headers and cards, `text` in editable text, default elsewhere (per row in the tables).
- **Embedded libraries.** KaTeX stylesheet is imported from the package and stays; highlight.js has no stylesheet: token colours are in 3.9. Lucide icons are `svg.lucide` strokes in `currentColor`, 1.75 stroke, sized 14–16.
- **Print** (`@media print`, 816 px wide page): `.view` becomes `display: block` with the page background, `.page-scroll` loses its overflow and fixed height, `article.page` loses its margin, padding and max-width and fills the sheet, the cover keeps 8 px radius, text and editor boxes take the sheet width (`variants.json` `print:light`). Floating controls (handles, grips, toc rail) are not hidden by any rule that was observable: decide in the rewrite.
- **Reduced motion.** All `transition-duration`/`animation-duration` become 1e-06 s (`variants.json` `reduced-motion:light`).
- **RTL.** No `dir` is emitted, no logical properties were observed; `direction: ltr` throughout. Not supported today.
- **Touch** (no class switches it): `(pointer: coarse)` is read by script and by the stylesheet. In the 390×844 touch pass the scrollbar takes no width (page 390 vs 379 wide), property actions stay visible and tapping a cover opens its picker on devices without hover, the block handle is placed by a tap (`blockTouch.ts`), the formatting toolbar sits **below** the selection (offset 32, no flip), table grips follow the caret cell, menus stay open while the keyboard resizes the window. Native bar above the keyboard is not DOM. See `variants.json` `viewport-390-touch:light` (diff against `viewport-390`).

### 2.1 Page width, font and reading mode

`article.page` classes `font-*` and `width-*` (+ `page-database` for databases). At 1400 px: comfortable content 720 px (article `max-width 832`, padding `56px 56px 315px 56px`, centred), wide 1080 px, full 1165 px (window minus gutters). At 900 px the article side margins shrink to 28.5 px and the editor `min-height` is 40 vh (360 at 900 high); at 390 px padding is `8px 20px 253px 44px`, page title `clamp(28px, 8vw, 32px)` with margin 12 0 18, property grid `110px 1fr 26px`, cover 28 vh. Reading mode and read-only pages set the editor `contenteditable=false` and disable/readonly the title, properties and database controls (`reading-mode:light`: add-property and row actions disappear, value cells grow into the action column); there is no class.

## 3. Components

### 3.1 Page shell and cover

Structure: `div.view > div.page-scroll > [div.page-cover] + article.page`, and `div.toc` as a sibling of the scroller. The cover is a full-width band 28 vh high with gradient `cover-gradient-1…12` or an image (`cover-image`, background-image set inline); `div.page-cover-actions` (Change/Remove buttons) sits bottom-right and fades in on hover or focus, while `(hover: none)` hides that group and shows `button.page-cover-tap` across the band. A tap opens the picker, where Remove is a separate action.

<!-- generated:begin 3.1 -->
```
div.view
  div.page-scroll
    div.cover-gradient-3.page-cover
      div.page-cover-actions
    article.font-sans.page.width-comfortable
      div.page-icon-row
      h1.page-title-heading
      section.row-props
      div.editor-host
      section.linked-from
  div.toc
    button.toc-rail[aria-expanded=false]
      span.is-current.level-1.toc-dash
      span.level-2.toc-dash
      span.level-3.toc-dash
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `div.view` | 1400×900 | flex relative t:0px r:0px b:0px l:0px column |  | 400 13.5px/19.58 text |  |  | fg text |
| `div.page-scroll` | 1400×900 | grow:1 basis:0% ov:hidden/auto minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `div.cover-gradient-3.page-cover` | 1389×252 | relative t:0px r:0px b:0px l:0px |  | 400 13.5px/19.58 text | bgi linear-gradient(135deg, rgb(132, 250, 176), rgb(143, 211, 244)) |  | fg text; filter saturate(0.85) brightness(0.8) |
| `div.page-cover-actions` | 138.2×26 | absolute t:214px r:24px b:12px l:1226.84px |  | 400 13.5px/19.58 text | tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text |
| `article.font-sans.page.width-comfortable` | 832×1191.6 | maxw:832px | p 40px 56px 315px 56px; m 0px 278.5px 0px 278.5px | 400 13.5px/19.58 text |  |  | fg text |
| `div.cover-picker.floating-layer.panel-popover.popover[role=dialog]` | 320×205 | flex fixed t:246px r:106.77px b:449px l:973.23px column gap:8px ov:auto z:60 minw:240px maxw:520px maxh:560px | p 10px; b 1px solid line; r 8px | 400 13.5px/19.58 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `div.cover-grid` | 298×144 | grid gap:6px cols:70px 70px 70px 70px minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `button.cover-choice.cover-gradient-1` | 70×44 | minw:auto minh:auto | r 6px | 400 13.5px/19.58 text ta:center cur:pointer | bgi linear-gradient(135deg, rgb(255, 211, 165), rgb(253, 101, 133)) |  | fg text; filter saturate(0.85) brightness(0.8) |
| `button.cover-choice.cover-gradient-2` | 70×44 | minw:auto minh:auto | r 6px | 400 13.5px/19.58 text ta:center cur:pointer | bgi linear-gradient(135deg, rgb(161, 196, 253), rgb(194, 233, 251)) |  | fg text; filter saturate(0.85) brightness(0.8) |
| `button.cover-choice.cover-gradient-3.is-active` | 70×44 | minw:auto minh:auto | r 6px | 400 13.5px/19.58 text ta:center cur:pointer | bgi linear-gradient(135deg, rgb(132, 250, 176), rgb(143, 211, 244)); ol 2px solid accent off 2px |  | fg text; olc accent; filter saturate(0.85) brightness(0.8) |
| `button.cover-choice.cover-gradient-4` | 70×44 | minw:auto minh:auto | r 6px | 400 13.5px/19.58 text ta:center cur:pointer | bgi linear-gradient(135deg, rgb(207, 217, 223), rgb(226, 235, 240)) |  | fg text; filter saturate(0.85) brightness(0.8) |
| `button.cover-choice.cover-gradient-5` | 70×44 | minw:auto minh:auto | r 6px | 400 13.5px/19.58 text ta:center cur:pointer | bgi linear-gradient(135deg, rgb(161, 140, 209), rgb(251, 194, 235)) |  | fg text; filter saturate(0.85) brightness(0.8) |

| element | state | changes (light) | dark |
|---|---|---|---|
| `div.cover-gradient-3.page-cover` | hover | — |  |
| `button.button.small` | hover | background-color hover | bg hover |
| `button.button.small` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.button.small` | active | background-color hover | bg hover |
| `button.cover-choice.cover-gradient-1` | hover | — |  |
| `button.cover-choice.cover-gradient-1` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |

<!-- generated:end 3.1 -->

### 3.2 Page header (icon, title, add-icon)

`div.page-icon-row` holds the 64 px emoji button or the hover-revealed `div.page-header-actions` (Add icon / Add cover, grey, fade in on hover); the title is an auto-sizing `textarea.page-title` in `h1.page-title-heading` (a hidden mirror copies its metrics).

<!-- generated:begin 3.2 -->
| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `div.page-icon-row` | 720×80 | flex ai:flex-end | m 28px 0px 0px 0px | 400 13.5px/19.58 text |  |  | fg text |
| `button.page-icon` | 80×80 | grid ai:center cols:80px minw:auto minh:auto | m 0px 0px 0px -8px; r 10px | 400 64px/64 text Apple Color Emoji ta:center cur:pointer |  |  | fg text |
| `h1.page-title-heading` | 720×48 |  |  | 400 13.5px/19.58 text |  |  | fg text |
| `textarea.page-title` | 720×48 | ov:hidden | m 24px 0px 18px 0px | 600 40px/47.2 text ls -0.8px ws:pre-wrap cur:text |  |  | fg text |
| `div.page-header-actions` | 728×28 | flex gap:2px | m 18px 0px -6px -8px | 400 13.5px/19.58 text | op 0; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text |
| `div.page-header-actions` | 728×28 | flex gap:2px | m 18px 0px -6px -8px | 400 13.5px/19.58 text | tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  |  |
| `button.add-icon` | 88.5×28 | flex ai:center gap:6px minw:auto minh:auto | p 3px 8px 3px 8px; r 4px | 400 12.5px/18.13 text-3 ta:center cur:pointer |  |  | fg text-3 |
| `button.page-icon[disabled]` | 80×80 | grid ai:center cols:80px minw:auto minh:auto | m 0px 0px 0px -8px; r 10px | 400 64px/64 text Apple Color Emoji ta:center cur:default | op 0.45 |  | fg text |
| `textarea.page-title[readonly]` | 720×48 | ov:hidden | m 24px 0px 18px 0px | 600 40px/47.2 text ls -0.8px ws:pre-wrap cur:text |  |  | fg text |
| `span.tree-icon` | 20×15 | grid ai:center cols:20px shrink:0 minw:auto minh:auto |  | 400 15px/21.75 text-3 |  |  | fg text-3 |

| element | state | changes (light) | dark |
|---|---|---|---|
| `textarea.page-title` | hover | — |  |
| `textarea.page-title` | focus | border-radius 4px; outline-offset 1px |  |
| `button.page-icon` | hover | background-position ∅; background-color hover | bg hover |
| `button.page-icon` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.add-icon` | hover | background-position ∅; color text-2; background-color hover | color text-2; caret-color text-2; bg hover |
| `button.add-icon` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |

<!-- generated:end 3.2 -->

### 3.3 Row properties panel

`section.row-props`: rows are grids `150px 1fr 26px` (name button, value, hover actions). Values reuse the property value components of 3.17. "Add a property" is `button.link-button.row-prop-add`; a new one shows `div.row-prop-new` with `input.row-prop-name-input`. Nested values show as `code.prop-yaml`, link lists as `span.prop-select.prop-links`.

<!-- generated:begin 3.3 -->
```
section.row-props
  div.row-prop
    button.row-prop-button.row-prop-name  "Status"
    span.row-prop-value
      button.prop-select
        span.chip.color-brown  "Planned"  ×17
  button.link-button.row-prop-add  "Add a property"
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `section.row-props` | 720×108.6 | flex column gap:2px | p 0px 0px 12px 0px; m -4px 0px 20px 0px; bb 1px solid line | 400 13.5px/19.58 text |  |  | fg text; bc text text line text |
| `div.is-extra.row-prop` | 720×34 | grid ai:center cols:150px 544px 26px minw:auto minh:34px | r 5px | 400 13.5px/19.58 text |  |  | fg text |
| `div.is-extra.row-prop` | 720×34 | grid ai:center cols:150px 570px 0px minw:auto minh:34px | r 5px | 400 13.5px/19.58 text |  |  |  |
| `button.row-prop-button.row-prop-name` | 150×28 | ov:hidden minw:auto minh:auto | p 0px 8px 0px 8px; r 4px | 400 13.5px/19.58 text-2 ta:left ws:nowrap to:ellipsis cur:pointer |  |  | fg text-2 |
| `span.row-prop-value` | 544×32 | minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `span.row-prop-actions` | 26×22 | flex gap:2px minw:auto minh:auto | p 0px 4px 0px 0px | 400 13.5px/19.58 text | op 0; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text |
| `button.link-button.row-prop-add` | 112.9×19.6 | flex ai:center gap:4px minw:auto minh:auto | m 4px 0px 0px 0px | 400 13.5px/19.58 accent-ink td underline accent-line off 2px ta:center cur:pointer |  |  | fg accent-ink; tdc accent-line |
| `div.row-prop` | 720×34 | grid ai:center cols:150px 570px minw:auto minh:34px | r 5px | 400 13.5px/19.58 text |  |  | fg text |
| `span.row-prop-name` | 150×19.6 | ov:hidden minw:auto minh:auto | p 0px 8px 0px 8px | 400 13.5px/19.58 text-2 ws:nowrap to:ellipsis |  |  | fg text-2 |
| `code.prop-yaml` | 544×62 |  | p 6px 8px 6px 8px | 400 11.5px/16.68 text-2 JetBrains Mono Variable ws:pre-wrap |  |  | fg text-2 |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.link-button.row-prop-add` | hover | — |  |
| `button.link-button.row-prop-add` | focus-visible | border-radius 4px; outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.row-prop-button.row-prop-name` | hover | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.row-prop-button.row-prop-name` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.prop-select` | hover | background-position ∅; background-color hover | bg hover |
| `button.prop-select` | focus-visible | border-radius 4px; outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `input.prop-checkbox` | hover | border-color accent | bc accent |
| `input.prop-checkbox` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.button.prop-button.small` | hover | background-color hover | bg hover |
| `button.button.prop-button.small` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.button.prop-button.small` | active | background-color hover | bg hover |

<!-- generated:end 3.3 -->

### 3.4 Template strip, banner, repeat bar, linked-from

The page tools (`.page-tools`, `.page-tools-trigger`) group actions on narrow touch surfaces.
Below backlinks, `.unlinked-mentions` offers matching snippets and a Link action. It is separate from
the backlinks already present in `section.linked-from`.

A display block (`.rich-block`) shows a `.rich-card` or its source. The `.rich-actions` controls
switch views or open an editor. Chart data, stats, comparisons and timelines use a `.rich-grid`
inside `.rich-grid-scroll`; status and source cards use `.rich-form`. On touch screens the edit
button stays clear of the first line of the card. A widget (`.rich-card.rich-widget`) draws native controls
(`.rich-control`, `.rich-check`, `.rich-slider`, `.rich-press`, `.rich-tab`) that stay in place while its data changes.

The strip appears under the title of a fresh empty page; the banner under the title of a database template; the repeat bar on pages under Templates. The backlinks and unlinked mentions sections follow the editor body when present.

<!-- generated:begin 3.4 -->
```
section.template-strip
  div.template-strip-label  "Start with a template"
  div.template-strip-choices
    button.template-strip-choice
      span.emoji-text  "📅"
      span  "Weekly"  ×5
    button.template-strip-browse.template-strip-choice
      span  "Browse templates…"
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `section.linked-from` | 720×106.1 |  | p 18px 0px 0px 0px; m 48px 0px 0px 0px; bt 1px solid line | 400 13.5px/19.58 text |  |  | fg text; bc line text text text |
| `button.linked-from-row` | 720×30.8 | flex ai:center gap:8px | p 6px 4px 6px 4px; r 6px | 400 13px/18.85 text ta:left cur:pointer |  |  | fg text |
| `span.linked-from-icon` | 16×13 | flex shrink:0 minw:auto minh:auto |  | 400 13px/18.85 text |  |  | fg text |
| `span.linked-from-title` | 75.2×18.8 | shrink:0 minw:auto minh:auto |  | 400 13px/18.85 text |  |  | fg text |
| `span.linked-from-context` | 207×18.8 | ov:hidden minh:auto |  | 400 13px/18.85 text-3 ws:nowrap to:ellipsis |  |  | fg text-3 |
| `section.template-strip` | 720×46.3 |  | m 4px 0px 12px 0px | 400 13.5px/19.58 text |  |  | fg text |
| `div.template-strip-label` | 720×18.1 |  | m 0px 0px 4px 0px | 400 12.5px/18.13 text-3 |  |  | fg text-3 |
| `div.template-strip-choices` | 720×24.1 | flex wrap gap:2px 4px |  | 400 13.5px/19.58 text |  |  | fg text |
| `button.template-strip-choice` | 79.2×24.1 | flex ai:center gap:6px minw:auto minh:auto | p 3px 8px 3px 8px; r 4px | 400 12.5px/18.13 text-2 ta:center cur:pointer |  |  | fg text-2 |
| `button.template-strip-browse.template-strip-choice` | 152.1×24.1 | flex ai:center gap:6px minw:auto minh:auto | p 3px 8px 3px 8px; r 4px | 400 12.5px/18.13 text-3 ta:center cur:pointer |  |  | fg text-3 |
| `div.banner.template-banner[role=note]` | 720×59.1 | flex ai:flex-start gap:10px maxw:832px | p 10px 14px 10px 14px; m 0px 0px 16px 0px; r 6px | 400 13.5px/19.58 text | bg accent-wash |  | fg text; bg accent-wash |
| `div.repeat-bar` | 720×30 | flex wrap ai:center gap:8px | m 4px 0px 12px 0px | 400 12.5px/18.13 text-2 |  |  | fg text-2 |
| `div.floating-layer.panel-popover.popover.repeat-picker[role=dialog]` | 300×386 | flex fixed t:279.13px r:453.14px b:234.88px l:646.86px column gap:8px ov:auto z:60 minw:240px maxw:520px maxh:560px | p 10px; b 1px solid line; r 8px | 400 13.5px/19.58 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `ul.move-list[role=listbox]` | 278×320 | ov:auto minw:auto minh:auto maxh:320px list:none | m 8px 0px 0px 0px | 400 13.5px/19.58 text |  |  | fg text |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.template-strip-choice` | hover | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.template-strip-choice` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.template-strip-choice` | active | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.template-strip-browse.template-strip-choice` | hover | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.linked-from-row` | hover | background-position ∅; background-color hover | bg hover |
| `button.linked-from-row` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.link-button` | hover | — |  |
| `button.link-button` | focus-visible | border-radius 4px; outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.move-target` | hover | background-position ∅; background-color hover | bg hover |

<!-- generated:end 3.4 -->

### 3.5 Table of contents panel

`div.toc` is fixed at the window's right edge; closed it is a rail of dashes (`toc-dash`, one per heading, widths by `level-1…6`, the current one `is-current`, more than 24 headings = `is-dense`), hover or focus opens `nav.toc-panel` (animation `toc-in`, 0.12 s) listing `button.toc-item` indented 16 px per level.

<!-- generated:begin 3.5 -->
```
div.toc
  nav.toc-panel[role=navigation]
    ul
      li
        button.is-current.toc-item[aria-current=location]  ×3
  button.toc-rail[aria-expanded=true]
    span.is-current.level-1.toc-dash
    span.level-2.toc-dash
    span.level-3.toc-dash
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `div.toc` | 38×62 | absolute t:450px r:24px b:388px l:1338px z:5 |  | 400 12.5px/normal text |  |  | fg text |
| `button.toc-rail[aria-expanded=false]` | 38×62 | flex relative t:0px r:0px b:0px l:0px column ai:flex-start gap:14px ov:auto maxh:720px | p 14px 10px 14px 10px; r 6px | 400 12.5px/normal text ta:center cur:pointer |  |  | fg text |
| `span.is-current.level-1.toc-dash` | 18×2 | shrink:0 minw:auto minh:auto | r 1px | 400 12.5px/normal text | bg text; tr background-color 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text; bg text |
| `span.level-2.toc-dash` | 14×2 | shrink:0 minw:auto minh:auto | m 0px 0px 0px 4px; r 1px | 400 12.5px/normal text | bg line-strong; tr background-color 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text; bg line-strong |
| `span.level-3.toc-dash` | 10×2 | shrink:0 minw:auto minh:auto | m 0px 0px 0px 8px; r 1px | 400 12.5px/normal text | bg line-strong; tr background-color 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text; bg line-strong |
| `nav.toc-panel[role=navigation]` | 240×110.7 | absolute t:31px r:0px b:-79.66px l:-202px ov:auto z:1 maxh:520px | p 6px; b 1px solid line; r 10px | 400 12.5px/normal text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px; anim toc-in 0.12s undefined cubic-bezier(0.2, 0, 0, 1) |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `span.toc-label` | 206×18.2 | flow-root ov:hidden |  | 550 13.5px/18.23 accent |  |  | fg accent |
| `button.toc-rail[aria-expanded=true]` | 38×62 | flex relative t:0px r:0px b:0px l:0px column ai:flex-start gap:14px ov:auto maxh:720px | p 14px 10px 14px 10px; r 6px | 400 12.5px/normal text ta:center cur:pointer |  |  | fg text |
| `nav.toc` | 319×31 | flex absolute t:2201.67px r:24px b:2150.69px l:376.95px column gap:1px z:5 | p 8px 0px 8px 0px; m 10px 0px 10px 0px | 400 12.5px/normal text | us:none |  | fg text |
| `nav.ProseMirror-selectednode.toc` | 47.5×48.2 | flex absolute t:180px r:24px b:111.78px l:648.55px column gap:1px z:5 | p 8px 0px 8px 0px; m 10px 0px 10px 0px; r 2px | 400 12.5px/normal text | ol 2px solid accent-line off 2px; us:none |  | fg text; olc accent-line |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.toc-item` | hover | — |  |
| `button.toc-item` | focus-visible | background-color ∅; background-position 0px 0px; outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset -2px; color text-2 | bg ∅; outline-color rgba(157, 144, 255, 0.6); color text-2; caret-color text-2 |

<!-- generated:end 3.5 -->

### 3.6 Text blocks and marks

Elements inside `.tiptap.prose` carry no classes. Headings, paragraphs, lists, quotes, rules, inline marks, task lists (`ul[data-type=taskList] > li[data-checked]` with `label > input` and `div`; `data-state` on the extra task states `/ -`; `data-checklist="true"` on the list of a checklist; a to-do's due date is a `button.due-chip` widget at the end of its first line, with the marker text it is drawn from in a hidden `span.due-marker`), footnote refs (`sup[data-e2-footnote-ref]`), block ids (no visible styling), colours and highlights (`span.text-<c>`, `mark.bg-<c>`).

<!-- generated:begin 3.6 -->
```
div.ProseMirror.prose.tiptap[role=textbox]
  h1  "Heading one"
  h2  "Heading two"
  h3  "Heading three"
  h4  "Heading four"
  h5  "Heading five"
  h6  "Heading six"
  p  "A paragraph with , , , , , a"
    strong  "bold"
    em  "italic"
    s  "strike"
    u  "underline"
    code  "inline code"
    a  "web link"
    mark  "a highlight"
    sup  "1"  ×5
  ul
    li
      p  "bullet one"
      ul
        li  ×2
  ol
    li
      p  "ordered one"
      ol
        li  ×2
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `h1` | 720×35.2 |  | m 0px 0px 13.76px 0px | 700 27.52px/35.23 accent-ink ls -0.55px |  |  | fg accent-ink |
| `h1` | 720×35.2 |  | m 27.52px 0px 13.76px 0px | 700 27.52px/35.23 accent-ink ls -0.55px |  |  |  |
| `p` | 720×26.9 |  |  | 400 16px/26.88 text |  |  | fg text |
| `p` | 692.8×26.9 |  |  | 400 16px/26.88 text | bgi linear-gradient(rgba(0, 0, 0, 0) calc(50% - 0.5px), line-strong calc(50% - 0.5px), line-strong calc(50% + 0.5p; tr background-size, color 0.28s, 0.2s cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.2, 0, 0, 1) d0s, 0s |  | fg text; bgi linear-gradient(rgba(0, 0, 0, 0) calc(50% - 0.5px), line-strong calc(50% - 0.5px), line-strong calc(50% + 0.5px), rgba(0, 0, 0, 0) calc(50% + 0.5px)) |
| `p` | 193×26.9 | maxw:100% |  | 400 16px/26.88 text-3 | bgi linear-gradient(rgba(0, 0, 0, 0) calc(50% - 0.5px), line-strong calc(50% - 0.5px), line-strong calc(50% + 0.5p; tr background-size, color 0.28s, 0.2s cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.2, 0, 0, 1) d0s, 0s |  | fg text-3; bgi linear-gradient(rgba(0, 0, 0, 0) calc(50% - 0.5px), line-strong calc(50% - 0.5px), line-strong calc(50% + 0.5px), rgba(0, 0, 0, 0) calc(50% + 0.5px)) |
| `p` | 701×26.9 |  | m 6.4px 0px 0px 0px | 400 16px/26.88 text-2 |  |  | fg text-2 |
| `p` | 158.8×21.6 |  |  | 600 14.4px/21.6 text |  |  | fg text |
| `p` | 720×26.9 |  | m 8.8px 0px 0px 0px | 400 16px/26.88 text |  |  |  |
| `h2` | 720×27.9 |  | m 21.76px 0px 10.88px 0px | 700 21.76px/27.85 text ls -0.44px |  | ::before{content ""; display:inline-block; bg accent; m 0px 9.79px 0px 0px; r 2px; va -1.09px} | fg text; before:bg accent |
| `h2` | 720×17.4 |  | m 0px 0px 8px 0px | 600 12px/17.4 text-3 |  |  | fg text-3 |
| `h3` | 720×23.1 |  | m 18.08px 0px 9.04px 0px | 700 18.08px/23.14 color(srgb 0.27 0.23 0.62) ls -0.36px |  |  | fg 0.78 0.75 0.98) |
| `h3` | 113.4×21 | minw:auto minh:auto | m 0px 929.05px 0px 0px | 600 14.5px/21.03 text |  |  | fg text |
| `h4` | 720×20.5 |  | m 16px 0px 8px 0px | 700 16px/20.48 text ls -0.32px |  |  | fg text |
| `ul` | 226×96.7 | list:none |  | 400 12.5px/normal text |  |  | fg text |
| `ul` | 720×117.1 |  | p 0px 0px 0px 23.2px; m 8.8px 0px 0px 0px | 400 16px/26.88 text |  |  | fg text |
| `ul` | 696.8×56.9 | list:circle | p 0px 0px 0px 23.2px; m 3.2px 0px 0px 0px | 400 16px/26.88 text |  |  |  |
| `ul` | 673.6×26.9 | list:square | p 0px 0px 0px 23.2px; m 3.2px 0px 0px 0px | 400 16px/26.88 text |  |  |  |
| `ul` | 720×26.9 |  | p 0px 0px 0px 23.2px | 400 16px/26.88 text |  |  |  |
| `li` | 226×32.2 | list-item |  | 400 12.5px/normal text |  |  | fg text |
| `li` | 226×32.2 | list-item | p 0px 0px 0px 16px | 400 12.5px/normal text |  |  |  |
| `li` | 226×32.2 | list-item | p 0px 0px 0px 32px | 400 12.5px/normal text |  |  |  |
| `li` | 696.8×26.9 | list-item | m 3.2px 0px 0px 0px | 400 16px/26.88 text |  |  | fg text |
| `li` | 328.2×30 | flex ai:center gap:8px minw:auto minh:30px |  | 400 13.5px/19.58 text |  |  | fg text |
| `p.is-editor-empty.is-empty` | 720×26.9 |  |  | 400 16px/26.88 text |  | ::before{content "Start writing, or press / for blocks"; display:block; color text-3} | fg text; before:color text-3 |
| `strong` | 133.9×16 |  |  | 700 13.5px/19.58 text |  |  | fg text |
| `strong` | 34.1×20 |  |  | 650 16px/26.88 text |  |  | fg text |
| `strong` | 30.7×17 |  |  | 650 14.4px/21.6 text |  |  | fg text |
| `ul[data-type=taskList]` | 720×27.2 | list:none | p 0px 0px 0px 1.6px; m 8.8px 0px 0px 0px | 400 16px/26.88 text |  |  | fg text |
| `ul[data-type=taskList]` | 720×114.8 | list:none | p 0px 0px 0px 1.6px | 400 16px/26.88 text |  |  |  |
| `ul[data-type=taskList]` | 692.8×27.2 |  | p 0px 0px 0px 1.6px | 400 16px/26.88 text |  |  |  |
| `li[data-checked=false]` | 718.4×27.2 | flex ai:flex-start gap:9.6px |  | 400 16px/26.88 text |  |  | fg text |
| `li[data-checked=false]` | 718.4×54.1 | flex ai:flex-start gap:9.6px | m 3.2px 0px 0px 0px | 400 16px/26.88 text |  |  |  |
| `label` | 16×27.2 | flex ai:center shrink:0 minw:auto minh:auto |  | 400 16px/26.88 text cur:default | us:none |  | fg text |
| `input` | 16×16 | grid ai:center cols:14px minw:auto minh:auto | b 1px solid line-strong; r 4px | 400 16px/26.88 text cur:pointer | bg rgb(255, 255, 255); tr background, border-color, transform 0.16s, 0.16s, 0.42s cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.34, 1.56, 0.64, 1) d0s, 0s, 0s | ::after{content ""; display:block; bb 2px solid rgb(255, 255, 255); bl 2px solid rgb(255, 255, 255); tf matrix(0.71, -0.71, 0.71, 0.71, 0, -1)} | fg text; bc line-strong; bg rgb(35, 35, 35); after:bc text | text | rgb(255, 255, 255) | rgb(255, 255, 255) |
| `input` | 16×16 | grid ai:center cols:14px minw:auto minh:auto | b 1px solid accent; r 4px | 400 16px/26.88 text cur:pointer | bg accent; tr background, border-color, transform 0.16s, 0.16s, 0.42s cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.34, 1.56, 0.64, 1) d0s, 0s, 0s | ::after{content ""; display:block; bb 2px solid rgb(255, 255, 255); bl 2px solid rgb(255, 255, 255); tf matrix(0.71, -0.71, 0.71, 0.71, 0, -1)} | fg text; bc accent; bg accent; after:bc text | text | rgb(255, 255, 255) | rgb(255, 255, 255) |
| `input` | 96×16 | grid ai:center minw:auto minh:auto | b 1px solid line-strong; r 4px | 400 12.5px/18.13 text-2 cur:pointer | bg rgb(255, 255, 255); tr background, border-color 0.1s, 0.1s cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.2, 0, 0, 1) d0s, 0s |  | fg text-2; bc line-strong; bg rgb(35, 35, 35) |

<!-- generated:end 3.6 -->

### 3.7 Callout

`div.callout[data-tone=note|tip|warning|danger]` > `button.callout-icon` + `div.callout-main` > `div.callout-header` (`input.callout-title`, `button.callout-fold` when foldable) + `div.callout-body`. `is-folded` hides the body; `no-icon` hides the icon. Tone fill and border are 0.08 / 0.22 alpha of a base colour per tone (1.1).

<!-- generated:begin 3.7 -->
| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `div.callout[data-tone=note]` | 720×85.8 | grid gap:0 10px cols:22px 656px | p 14px 16px 14px 14px; b 1px solid color(srgb 0.31 0.48 0.66 / 0.22); r 10px | 400 16px/26.88 text | bg rgba(79, 122, 168, 0.08) |  | fg text |
| `div.callout[data-tone=note]` | 720×85.8 | grid gap:0 10px cols:22px 656px | p 14px 16px 14px 14px; m 8.8px 0px 0px 0px; b 1px solid color(srgb 0.31 0.48 0.66 / 0.22); r 10px | 400 16px/26.88 text | bg rgba(79, 122, 168, 0.08) |  |  |
| `button.callout-icon` | 26×26.9 | grid ai:center cols:26px minw:auto minh:auto | m 0px 0px 0px -2px; r 4px | 400 16px/26.88 text ta:center cur:pointer |  |  | fg text |
| `div.callout-main` | 656×55.8 | minh:auto |  | 400 16px/26.88 text |  |  | fg text |
| `div.callout-header` | 656×26.9 | flex ai:center gap:6px | m 0px 0px 2px 0px | 400 16px/26.88 text |  |  | fg text |
| `input.callout-title` | 656×26.9 | grow:1 basis:0% ov:clip minh:auto |  | 600 16px/26.88 text cur:text |  |  | fg text |
| `div.callout-body` | 656×26.9 |  |  | 400 16px/26.88 text |  |  | fg text |
| `div.callout[data-tone=tip]` | 720×85.8 | grid gap:0 10px cols:22px 656px | p 14px 16px 14px 14px; m 8.8px 0px 0px 0px; b 1px solid color(srgb 0.3 0.54 0.36 / 0.22); r 10px | 400 16px/26.88 text | bg rgba(77, 138, 92, 0.08) |  | fg text |
| `div.callout[data-tone=tip]` | 720×56.9 | grid gap:0 10px cols:22px 656px | p 14px 16px 14px 14px; b 1px solid color(srgb 0.3 0.54 0.36 / 0.22); r 10px | 400 16px/26.88 text | bg rgba(77, 138, 92, 0.08) |  |  |
| `div.callout[data-tone=warning]` | 720×85.8 | grid gap:0 10px cols:22px 656px | p 14px 16px 14px 14px; m 8.8px 0px 0px 0px; b 1px solid color(srgb 0.72 0.47 0.12 / 0.22); r 10px | 400 16px/26.88 text | bg rgba(183, 121, 31, 0.09) |  | fg text |
| `div.callout[data-tone=warning]` | 720×56.9 | grid gap:0 10px cols:22px 656px | p 14px 16px 14px 14px; b 1px solid color(srgb 0.72 0.47 0.12 / 0.22); r 10px | 400 16px/26.88 text | bg rgba(183, 121, 31, 0.09) |  |  |
| `div.callout[data-tone=danger]` | 720×85.8 | grid gap:0 10px cols:22px 656px | p 14px 16px 14px 14px; m 8.8px 0px 0px 0px; b 1px solid color(srgb 0.7 0.15 0.12 / 0.22); r 10px | 400 16px/26.88 text | bg rgba(179, 38, 30, 0.07) |  | fg text |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.callout-fold` | hover | background-position ∅; color ∅; background-color hover; before:border-color text | color ∅; bg hover; before:bc text |
| `button.callout-fold` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |

<!-- generated:end 3.7 -->

### 3.8 Toggle, columns, table of contents block

Unlike the floating outline rail, the table of contents stays where it was inserted. Long headings wrap within the text column and the next block starts below the last entry. This takes precedence over the absolute positions recorded for `nav.toc` in the outline snapshot.

`div.toggle[data-type=details]` > `button` (chevron) + `div` > `summary` (`data-level` for toggle headings) + `div[data-type=detailsContent]`; open toggles carry `is-open`. `div.columns` (flex, `--columns`) > `div.column` (+ `span.columns-resize-handle`). `nav.toc` block lists `a.toc-item.toc-1…3` or `p.toc-empty`.

<!-- generated:begin 3.8 -->
```
div.ProseMirror.prose.tiptap[role=textbox]
  div.callout[data-tone=note]
    button.callout-icon
      span.emoji-text  "📝"
    div.callout-main
      div.callout-header
      div.callout-body
  div.callout[data-tone=tip]
    button.callout-icon
      span.emoji-text  "💡"
    div.callout-main
      div.callout-header
      div.callout-body
  div.callout[data-tone=warning]
    button.callout-icon
      span.emoji-text  "⚠️"
    div.callout-main
      div.callout-header
      div.callout-body
  div.callout[data-tone=danger]
    button.callout-icon
      span.emoji-text  "🔥"
    div.callout-main
      div.callout-header
      div.callout-body
  div.callout.is-folded[data-tone=note]
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `button.is-current.toc-item[aria-current=location]` | 226×32.2 |  | p 7px 10px 7px 10px; r 4px | 550 13.5px/18.23 accent ta:left cur:pointer |  |  | fg accent |
| `button.toc-item` | 210×32.2 |  | p 7px 10px 7px 10px; r 4px | 400 13.5px/18.23 text ta:left cur:pointer | bg hover |  | fg text; bg rgba(255, 255, 255, 0.06) |
| `button.toc-item` | 194×32.2 |  | p 7px 10px 7px 10px; r 4px | 400 13.5px/18.23 text-2 ta:left cur:pointer |  |  | fg text-2 |
| `div.toggle[data-type=details]` | 720×27.2 | flex ai:flex-start gap:4px | m 8.8px 0px 0px 0px | 400 16px/26.88 text |  |  | fg text |
| `div.toggle[data-type=details]` | 720×27.9 | flex ai:flex-start gap:4px | m 16px 0px 0px 0px | 400 16px/26.88 text |  |  |  |
| `div.toggle[data-type=details]` | 720×27.2 | flex ai:flex-start gap:4px |  | 400 16px/26.88 text |  |  |  |
| `div.is-open.toggle[data-type=details][open]` | 720×58.5 | flex ai:flex-start gap:4px | m 8.8px 0px 0px 0px | 400 16px/26.88 text |  |  | fg text |
| `div.is-open.toggle[data-type=details][open]` | 720×58.5 | flex ai:flex-start gap:4px |  | 400 16px/26.88 text |  |  |  |
| `div.columns` | 720×62.5 | flex gap:28px cols:repeat(2, minmax(0px, 1fr)) | m 8px 0px 8px 0px | 400 16px/26.88 text |  |  | fg text |
| `div.column` | 461.3×62.5 | relative t:0px r:0px b:0px l:0px grow:2 basis:0px minh:auto | r 4px | 400 16px/26.88 text | ol 1px dashed rgba(0, 0, 0, 0) off 6px; tr outline-color 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text |
| `div.column` | 230.7×62.5 | relative t:0px r:0px b:0px l:0px grow:1 basis:0px minh:auto | r 4px | 400 16px/26.88 text | ol 1px dashed rgba(0, 0, 0, 0) off 6px; tr outline-color 0.12s cubic-bezier(0.2, 0, 0, 1) |  |  |
| `div.column` | 461.3×62.5 | relative t:0px r:0px b:0px l:0px grow:2 basis:0px minh:auto | r 4px | 400 16px/26.88 text | ol 1px dashed line off 6px; tr outline-color 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text; olc line |
| `div.column` | 230.7×62.5 | relative t:0px r:0px b:0px l:0px grow:1 basis:0px minh:auto | r 4px | 400 16px/26.88 text | ol 1px dashed line off 6px; tr outline-color 0.12s cubic-bezier(0.2, 0, 0, 1) |  |  |

| element | state | changes (light) | dark |
|---|---|---|---|
| `summary` | hover | — |  |
| `span.ProseMirror-widget.columns-resize-handle` | hover | — |  |
| `a.toc-1.toc-item` | hover | background-position ∅; text-decoration-color accent; background-color hover | text-decoration-color accent; bg hover |
| `a.toc-1.toc-item` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset -2px | outline-color rgba(157, 144, 255, 0.6) |

<!-- generated:end 3.8 -->

### 3.9 Code, math and diagrams

`div.code-block` > `select.code-language` (top right, z 1) + `button.code-toggle` (mermaid only) + `div.code-split` > `pre > code[.language-x]` + `div.mermaid-diagram`. Block math `div.tiptap-mathematics-render[data-type=block-math]`; KaTeX supplies the rest. Highlight.js scopes are coloured through `span.hljs-*`; measured (light): keyword rgb(155, 63, 166), string rgb(55, 116, 60), number rgb(163, 82, 28), comment rgb(107, 103, 95) italic, function title rgb(47, 98, 160), params rgb(136, 97, 20) (see `elements-*.json` keys `span.hljs-*`; dark values in the dark file). Mermaid theme variables are set in TS (`Extras.ts configureMermaid`) and stay there.

<!-- generated:begin 3.9 -->
| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `div.code-block` | 720×94.8 | relative t:0px r:0px b:0px l:0px | m 8.8px 0px 0px 0px | 400 16px/26.88 text |  |  | fg text |
| `div.code-block` | 720×51.6 | relative t:0px r:0px b:0px l:0px |  | 400 16px/26.88 text |  |  |  |
| `select.code-language` | 100×20 | absolute t:6px r:8px b:68.78px l:612px ai:center z:1 | p 1px 2px 1px 2px; b 1px solid rgba(0, 0, 0, 0); r 4px | 400 11.5px/normal text-3 cur:default | op 0; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text-3 |
| `select.code-language` | 100×20 | absolute t:6px r:8px b:239px l:612px ai:center z:1 | p 1px 2px 1px 2px; b 1px solid line; r 4px | 400 11.5px/normal text-3 cur:default | bg rgb(255, 255, 255); tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text-3; bc line; bg rgb(35, 35, 35) |
| `div.code-split` | 720×94.8 |  |  | 400 16px/26.88 text |  |  | fg text |
| `div.code-split` | 720×265 | grid ai:stretch gap:12px cols:354px 354px |  | 400 16px/26.88 text |  |  |  |
| `div.code-block.hide-code.is-mermaid` | 720×263 | relative t:0px r:0px b:0px l:0px | m 8.8px 0px 0px 0px | 400 16px/26.88 text |  |  | fg text |
| `div.code-block.hide-code.is-mermaid` | 720×53 | relative t:0px r:0px b:0px l:0px |  | 400 16px/26.88 text |  |  |  |
| `button.code-toggle` | 85.9×25.3 | absolute t:8px r:8px b:229.69px l:626.06px z:1 | p 2px 8px 2px 8px; b 1px solid line; r 4px | 400 11.5px/19.32 text-2 ta:center cur:pointer | bg rgb(255, 255, 255); op 0; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text-2; bc line; bg rgb(35, 35, 35) |
| `button.code-toggle` | 73.5×25.3 | absolute t:8px r:150px b:231.69px l:496.47px z:1 | p 2px 8px 2px 8px; b 1px solid line; r 4px | 400 11.5px/19.32 text-2 ta:center cur:pointer | bg rgb(255, 255, 255); tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  |  |

| element | state | changes (light) | dark |
|---|---|---|---|
| `select.code-language` | hover | border-color line; background-position ∅; opacity ∅; background-color rgb(255, 255, 255) | bc line; bg rgb(35, 35, 35) |
| `select.code-language` | focus-visible | border-color line; background-position ∅; opacity ∅; background-color rgb(255, 255, 255); outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | bc line; bg rgb(35, 35, 35); outline-color rgba(157, 144, 255, 0.6) |

| highlight.js class | light | dark | other |
|---|---|---|---|
| `span.hljs-comment` | rgb(107, 103, 95) | rgb(138, 133, 123) | italic  |
| `span.hljs-keyword` | rgb(155, 63, 166) | rgb(212, 154, 224) |   |
| `span.hljs-number` | rgb(163, 82, 28) | rgb(240, 169, 113) |   |
| `span.function_.hljs-title` | rgb(47, 98, 160) | rgb(143, 184, 234) |   |
| `span.hljs-params` | rgb(136, 97, 20) | rgb(233, 203, 109) |   |
| `span.hljs-string` | rgb(55, 116, 60) | rgb(155, 207, 143) |   |
| `span.hljs-string.hljs-subst` | rgb(55, 116, 60) | rgb(155, 207, 143) |   |

<!-- generated:end 3.9 -->

### 3.10 Tables and table controls

`div.tableWrapper` (scrolls sideways) > `table` > `tbody` (first row `th`, `header-column` makes first cells `th`); `td.selectedCell` for cell selections, `div.column-resize-handle` and `.resize-cursor` while resizing. Controls are four buttons appended beside the editor (not inside the table): `button.table-grip.table-grip-row|column` (drag-handle dots) and `button.table-add.table-add-row|column` (plus), `is-visible` while the pointer or caret is in a cell, hide delay 150 ms; they open the row/column menu (3.17).

<!-- generated:begin 3.10 -->
| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `button.table-grip.table-grip-row` | 12×22 | grid absolute t:360px r:708px b:-22px l:0px ai:center cols:10px z:2 | b 1px solid line-strong; r 4px | 400 13.5px/19.58 text-3 ta:center cur:pointer | bg rgb(255, 255, 255); op 0; pe:none; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text-3; bc line-strong; bg rgb(25, 25, 25) |
| `button.table-grip.table-grip-column` | 22×12 | grid absolute t:360px r:698px b:-12px l:0px ai:center cols:20px z:2 | b 1px solid line-strong; r 4px | 400 13.5px/19.58 text-3 ta:center cur:pointer | bg rgb(255, 255, 255); op 0; pe:none; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text-3; bc line-strong; bg rgb(25, 25, 25) |
| `button.table-add.table-add-column` | 14×10 | grid absolute t:360px r:706px b:-10px l:0px ai:center cols:14px z:2 | r 4px | 400 13.5px/19.58 text-3 ta:center cur:pointer | op 0; pe:none; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text-3 |
| `button.table-add.table-add-row` | 10×14 | grid absolute t:360px r:710px b:-14px l:0px ai:center cols:10px z:2 | r 4px | 400 13.5px/19.58 text-3 ta:center cur:pointer | op 0; pe:none; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text-3 |
| `div.tableWrapper` | 720×104.8 | ov:auto | m 16px 0px 16px 0px | 400 16px/26.88 text |  |  | fg text |
| `table` | 720×104.8 | table minw:100px tl:fixed |  | 400 14.4px/21.6 text |  |  | fg text |
| `table` | 720×104.8 | table minw:75px tl:fixed |  | 400 14.4px/21.6 text |  |  |  |
| `table` | 720×70.2 | table minw:50px tl:fixed |  | 400 14.4px/21.6 text |  |  |  |
| `th` | 179.8×34.6 | table-cell relative t:0px r:0px b:0px l:0px minw:80px va:top | p 6px 10px 6px 10px; b 1px solid line-strong | 600 14.4px/21.6 text ta:left | bg hover |  | fg text; bc line-strong; bg rgba(255, 255, 255, 0.06) |
| `th` | 239.7×34.6 | table-cell sticky l:0px z:1 minw:80px va:top | p 6px 10px 6px 10px; b 1px solid line-strong | 600 14.4px/21.6 text ta:left | bg rgb(255, 255, 255); bgi linear-gradient(hover, hover), none |  | fg text; bc line-strong; bg rgb(25, 25, 25); bgi linear-gradient(rgba(255, 255, 255, 0.06), rgba(255, 255, 255, 0.06)), none |
| `th` | 180×32.5 | table-cell relative t:0px r:0px b:0px l:0px minh:32px va:middle | p 0px 8px 0px 8px; br 1px solid line; bb 1px solid line | 500 12.5px/18.13 text-2 ta:left to:ellipsis |  |  | fg text-2; bc text-2 line line text-2 |
| `th` | 180×32.5 | table-cell relative t:0px r:0px b:0px l:0px minh:32px va:middle | p 0px 8px 0px 8px; bb 1px solid line | 500 12.5px/18.13 text-2 ta:left to:ellipsis |  |  |  |
| `th` | 176.5×33.5 | table-cell relative t:0px r:0px b:0px l:0px minw:80px minh:32px va:middle | p 0px 8px 0px 8px; br 1px solid line; bb 1px solid line | 500 12.5px/21 text-2 ta:left to:ellipsis |  |  |  |
| `td` | 179.8×34.6 | table-cell relative t:0px r:0px b:0px l:0px minw:80px va:top | p 6px 10px 6px 10px; b 1px solid line-strong | 400 14.4px/21.6 text ta:left |  |  | fg text; bc line-strong |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.is-visible.table-grip.table-grip-row` | hover | background-color hover; color text-2 | bg hover; color text-2; caret-color text-2 |
| `button.is-visible.table-grip.table-grip-row` | focus-visible | background-color hover; color text-2; outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | bg hover; color text-2; caret-color text-2; outline-color rgba(157, 144, 255, 0.6) |
| `button.is-visible.table-add.table-add-column` | hover | background-position ∅; opacity ∅; color accent; background-color hover | color accent; caret-color accent; bg hover |

<!-- generated:end 3.10 -->

### 3.11 Images, media and files

`figure.image-block` > `span.image-frame` (> `img`, `span.image-resize.is-left|is-right`) with states `is-loading`, `is-missing`, remote `div.image-remote` (+ Load button), YouTube `figure.media-youtube` > `div.youtube-card` (thumbnail, bar). Captions: `figure[data-align] > figure.image-block + figcaption`. Files: `div.file-block[.is-compact]` (`file-name`, `file-meta`, `file-save`, `file-open`), players `div.media-block.media-audio|video|pdf|html` (+ `is-missing is-unsynced`, `div.file-unsynced`), `iframe` for pdf/html.

<!-- generated:begin 3.11 -->
| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `figure.image-block` | 720×74.9 | minh:48px | m 14.4px 0px 14.4px 0px; r 6px | 400 16px/26.88 text ta:center | us:none |  | fg text |
| `figure.image-block` | 640×74.9 | minh:48px | m 14.4px 0px 14.4px 0px; r 6px | 400 16px/26.88 text | us:none |  |  |
| `div.image-remote` | 720×48 | flex ai:center gap:10px | p 10px 12px 10px 12px; b 1px dashed line-strong; r 6px | 400 12.5px/normal text-2 |  |  | fg text-2; bc line-strong |
| `span.image-frame` | 320×26.9 | inline-block relative t:0px r:0px b:0px l:0px maxw:100% va:top |  | 400 16px/26.88 text |  |  | fg text |
| `span.image-resize.is-left` | 6×10.8 | absolute t:13.44px r:306px b:2.69px l:8px tf:matrix(1, 0, 0, 1, 0, -5.38) | b 1px solid rgba(255, 255, 255, 0.8); r 3px | 400 16px/26.88 text cur:ew-resize | bg rgba(0, 0, 0, 0.55); op 0; tr opacity 0.12s |  | fg text |
| `span.image-resize.is-left` | 6×2 | absolute t:0px r:-14px b:-2px l:8px tf:matrix(1, 0, 0, 1, 0, -1) | b 1px solid rgba(255, 255, 255, 0.8); r 3px | 400 16px/26.88 text cur:ew-resize | bg rgba(0, 0, 0, 0.55); op 0; tr opacity 0.12s |  |  |
| `span.image-resize.is-left` | 6×10.8 | absolute t:13.44px r:34.88px b:2.69px l:8px tf:matrix(1, 0, 0, 1, 0, -5.38) | b 1px solid rgba(255, 255, 255, 0.8); r 3px | 400 16px/26.88 text cur:ew-resize | bg rgba(0, 0, 0, 0.55); tr opacity 0.12s |  |  |
| `span.image-resize.is-right` | 6×10.8 | absolute t:13.44px r:8px b:2.69px l:306px tf:matrix(1, 0, 0, 1, 0, -5.38) | b 1px solid rgba(255, 255, 255, 0.8); r 3px | 400 16px/26.88 text cur:ew-resize | bg rgba(0, 0, 0, 0.55); op 0; tr opacity 0.12s |  | fg text |
| `span.image-resize.is-right` | 6×2 | absolute t:0px r:8px b:-2px l:-14px tf:matrix(1, 0, 0, 1, 0, -1) | b 1px solid rgba(255, 255, 255, 0.8); r 3px | 400 16px/26.88 text cur:ew-resize | bg rgba(0, 0, 0, 0.55); op 0; tr opacity 0.12s |  |  |
| `span.image-resize.is-right` | 6×10.8 | absolute t:13.44px r:8px b:2.69px l:34.88px tf:matrix(1, 0, 0, 1, 0, -5.38) | b 1px solid rgba(255, 255, 255, 0.8); r 3px | 400 16px/26.88 text cur:ew-resize | bg rgba(0, 0, 0, 0.55); tr opacity 0.12s |  |  |
| `div.media-block.media-html` | 720×269.5 | ov:hidden | m 8px 0px 8px 0px; b 1px solid line; r 6px | 400 16px/26.88 text | bg rgb(255, 255, 255); us:none |  | fg text; bc line; bg rgb(35, 35, 35) |
| `div.media-block.media-pdf` | 720×607 | ov:hidden | m 8px 0px 8px 0px; b 1px solid line; r 6px | 400 16px/26.88 text | bg rgb(255, 255, 255); us:none |  | fg text; bc line; bg rgb(35, 35, 35) |
| `div.file-block.is-compact` | 718×45 | flex ai:center gap:10px | p 10px 12px 10px 12px | 400 14.5px/24.36 text | bg rgb(255, 255, 255) | ::before{content ""; display:block; r 2px | 6px | 2px | 2px; b 1px solid text-3} | fg text; bg rgb(35, 35, 35); before:bc text-3 |
| `div.file-block.is-compact` | 718×46 | flex ai:center gap:10px | p 10px 12px 10px 12px; bb 1px solid line | 400 14.5px/24.36 text | bg rgb(255, 255, 255) | ::before{content ""; display:block; r 2px | 6px | 2px | 2px; b 1px solid text-3} | fg text; bc text text line text; bg rgb(35, 35, 35); before:bc text-3 |
| `span.file-name` | 530.3×24.4 | grow:1 basis:0% ov:hidden minh:auto |  | 400 14.5px/24.36 text ws:nowrap to:ellipsis |  |  | fg text |
| `span.file-meta` | 35.6×21 | minw:auto minh:auto |  | 400 12.5px/21 text-3 |  |  | fg text-3 |
| `button.file-save` | 84×25 | minw:auto minh:auto | p 2px 6px 2px 6px; r 4px | 400 12.5px/21 accent-ink ta:center cur:pointer |  |  | fg accent-ink |
| `div.media-audio.media-block` | 720×101 | ov:hidden | m 8px 0px 8px 0px; b 1px solid line; r 6px | 400 16px/26.88 text | bg rgb(255, 255, 255); us:none |  | fg text; bc line; bg rgb(35, 35, 35) |

| element | state | changes (light) | dark |
|---|---|---|---|
| `span.image-resize.is-left` | hover | — |  |
| `button.button.small` | hover | background-color hover | bg hover |
| `button.button.small` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.file-save` | hover | background-position ∅; background-color accent-wash | bg accent-wash |
| `button.file-save` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `div.youtube-card` | hover | — |  |

<!-- generated:end 3.11 -->

### 3.12 Page links, tags, dates, raw blocks, buttons

`a.page-link` (inline pill with `span.page-link-icon`; `is-unresolved` dashed, `is-embed` block `span.page-embed` > `span.page-embed-body`, `is-live`), `span.tag-chip.tag-<c>` (pill, 8 colours), `button.date-mention` (`is-past`, `is-today`), `div.raw-block` + label, `span.html-inline`, `div.button-block` (`button-block-run`, `button-block-edit`, warning) and its editor `div.button-editor`.

<!-- generated:begin 3.12 -->
| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `a.page-link` | 124.3×20 |  | p 0px 3.52px 0px 3.52px; r 3px | 500 16px/26.88 accent-ink cur:pointer | bg accent-wash |  | fg accent-ink; bg accent-wash |
| `span.emoji-text.page-link-icon` | 20×26 | va:-2.4px | m 0px 4px 0px 0px | 500 16px/16 accent-ink Apple Color Emoji |  |  | fg accent-ink |
| `a.is-unresolved.page-link` | 109.2×21 |  | p 0px 3.52px 0px 3.52px; bb 1px dashed accent-line | 500 16px/26.88 text-2 cur:pointer |  |  | fg text-2; bc text-2 text-2 accent-line text-2 |
| `span.tag-chip.tag-orange` | 60.4×20 |  | p 0px 6.4px 0px 6.4px; r 999px | 400 16px/26.88 rgb(255, 255, 255) cur:text | bg rgb(242, 113, 28) |  | bg rgb(221, 106, 28) |
| `button.date-mention.is-past` | 65.3×28.9 | inline-block | p 1px 4px 1px 4px; r 4px | 500 16px/26.88 text-2 ta:center cur:pointer |  |  | fg text-2 |
| `button.date-mention.is-today` | 70×28.9 | inline-block | p 1px 4px 1px 4px; r 4px | 500 16px/26.88 accent-ink ta:center cur:pointer | bg accent-wash |  | fg accent-ink; bg accent-wash |
| `button.date-mention` | 77.7×28.9 | inline-block | p 1px 4px 1px 4px; r 4px | 500 16px/26.88 accent-ink ta:center cur:pointer |  |  | fg accent-ink |
| `div.button-block` | 720×32 | flex wrap ai:center gap:6px | m 4px 0px 4px 0px | 400 16px/26.88 text | us:none |  | fg text |
| `button.button.button-block-run` | 103.2×32 | flex ai:center jc:center gap:6px ov:hidden minw:auto maxw:100% minh:auto | p 0px 12px 0px 12px; b 1px solid line-strong; r 6px | 500 16px/26.88 text ta:center ws:nowrap to:ellipsis cur:pointer | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `button.button.button-block-edit.small` | 42.7×26 | flex ai:center jc:center gap:6px minw:auto minh:auto | p 0px 9px 0px 9px; b 1px solid line-strong; r 6px | 500 12.5px/21 text-2 ta:center ws:nowrap cur:pointer | bg rgb(255, 255, 255) |  | fg text-2; bc line-strong; bg rgb(35, 35, 35) |
| `div.raw-block` | 720×51.6 | relative t:0px r:0px b:0px l:0px | m 8.8px 0px 0px 0px; b 1px dashed line-strong; r 6px | 400 16px/26.88 text | us:none |  | fg text; bc line-strong |
| `span.raw-block-label` | 93.3×14 | absolute t:-9px r:614.67px b:44.59px l:10px | p 0px 6px 0px 6px | 400 11.5px/normal text-3 | bg rgb(255, 255, 255) |  | fg text-3; bg rgb(25, 25, 25) |
| `span.page-embed` | 720×40.9 |  | p 10px 14px 4px 14px; m 6.4px 0px 6.4px 0px; bl 3px solid accent-line; r 0px 6px 6px 0px | 400 16px/26.88 text | bg hover |  | fg text; bc text text text accent-line; bg rgba(255, 255, 255, 0.06) |
| `a.is-embed.page-link` | 152.2×20 |  | p 0px 3.52px 0px 3.52px; r 3px | 500 16px/26.88 accent-ink cur:pointer | bg accent-wash | ::before{content "↳ "} | fg accent-ink; bg accent-wash |
| `a.is-embed.is-unresolved.page-link` | 79.8×21 |  | p 0px 3.52px 0px 3.52px; bb 1px dashed accent-line | 500 16px/26.88 text-2 cur:pointer |  | ::before{content "↳ "} | fg text-2; bc text-2 text-2 accent-line text-2 |
| `div.ProseMirror-selectednode.raw-block` | 720×51.6 | relative t:0px r:0px b:0px l:0px | b 1px dashed line-strong; r 6px | 400 16px/26.88 text | ol 2px solid accent-line off 2px; us:none |  | fg text; bc line-strong; olc accent-line |
| `span.html-inline` | 48×18 |  |  | 400 16px/26.88 text monospace | op 0.7 |  | fg text |
| `div.button-editor` | 340.5×171.8 | minw:auto minh:auto |  | 400 16px/26.88 text |  |  | fg text |

| element | state | changes (light) | dark |
|---|---|---|---|
| `a.page-link` | hover | background-color accent-line | bg accent-line |
| `span.tag-chip.tag-orange` | hover | — |  |
| `button.date-mention.is-past` | hover | background-position ∅; background-color accent-wash | bg accent-wash |
| `button.button.button-block-run` | hover | background-color hover | bg hover |
| `button.button.button-block-run` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.button.button-block-run` | active | background-color hover | bg hover |

<!-- generated:end 3.12 -->

### 3.13 Block handle, block selection, drag

`button.block-handle` (draggable, `is-visible` beside the hovered block; on touch placed by a tap, `is-dragging`), `div.block-select-box` (margin drag) with `is-block-selected` on picked blocks, `.ProseMirror-selectednode`, gap cursor `div.ProseMirror-gapcursor`, drop cursor `div.prosemirror-dropcursor-block`, touch `div.block-ghost` and `div.block-drop-line`.

<!-- generated:begin 3.13 -->
| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `button.block-handle` | 22×22 | grid absolute t:360px r:732px b:-22px l:-34px ai:center cols:22px | r 4px | 400 13.5px/19.58 text-3 ta:center cur:grab | op 0; pe:none; us:none; tr opacity 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text-3 |
| `nav.ProseMirror-selectednode.toc` | 47.5×48.2 | flex absolute t:180px r:24px b:111.78px l:648.55px column gap:1px z:5 | p 8px 0px 8px 0px; m 10px 0px 10px 0px; r 2px | 400 12.5px/normal text | ol 2px solid accent-line off 2px; us:none |  | fg text; olc accent-line |
| `figure.ProseMirror-selectednode.image-block` | 720×74.9 | minh:48px | m 14.4px 0px 14.4px 0px; r 6px | 400 16px/26.88 text ta:center | ol 2px solid accent-line off 2px; us:none |  | fg text; olc accent-line |
| `div.ProseMirror-selectednode.tiptap-mathematics-render.tiptap-mathematics-render--editable[data-type=block-math]` | 720×68.2 | ov:auto minh:25.6px | p 6px 0px 6px 0px; r 4px | 400 16px/26.88 text ta:center cur:pointer | ol 2px solid accent-line off 2px; us:none |  | fg text; olc accent-line |
| `div.ProseMirror-selectednode.raw-block` | 720×51.6 | relative t:0px r:0px b:0px l:0px | b 1px dashed line-strong; r 6px | 400 16px/26.88 text | ol 2px solid accent-line off 2px; us:none |  | fg text; bc line-strong; olc accent-line |
| `h1.is-block-selected` | 720×35.2 |  | m 0px 0px 13.76px 0px; r 4px | 700 27.52px/35.23 accent-ink ls -0.55px | bg accent-select |  | fg accent-ink; bg accent-select |
| `h2.is-block-selected` | 720×27.9 |  | m 21.76px 0px 10.88px 0px; r 4px | 700 21.76px/27.85 text ls -0.44px | bg accent-select | ::before{content ""; display:inline-block; bg accent; m 0px 9.79px 0px 0px; r 2px; va -1.09px} | fg text; bg accent-select; before:bg accent |
| `h3.is-block-selected` | 720×23.1 |  | m 18.08px 0px 9.04px 0px; r 4px | 700 18.08px/23.14 color(srgb 0.27 0.23 0.62) ls -0.36px | bg accent-select |  | fg 0.78 0.75 0.98); bg accent-select |
| `h4.is-block-selected` | 720×20.5 |  | m 16px 0px 8px 0px; r 4px | 700 16px/20.48 text ls -0.32px | bg accent-select |  | fg text; bg accent-select |
| `h5.is-block-selected` | 720×18.8 |  | m 14.72px 0px 7.36px 0px; r 4px | 700 14.72px/18.84 text ls -0.29px | bg accent-select |  | fg text; bg accent-select |
| `h6.is-block-selected` | 720×17.4 |  | m 13.6px 0px 6.8px 0px; r 4px | 700 13.6px/17.41 text-2 ls -0.27px | bg accent-select |  | fg text-2; bg accent-select |
| `p.is-block-selected` | 720×57.1 |  | r 4px | 400 16px/26.88 text | bg accent-select |  | fg text; bg accent-select |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.block-handle.is-visible` | hover | background-position ∅; color text-2; background-color hover | color text-2; caret-color text-2; bg hover |
| `button.block-handle.is-visible` | active | background-position ∅; color text-2; cursor grabbing; background-color hover | color text-2; caret-color text-2; bg hover |

<!-- generated:end 3.13 -->

### 3.14 Menus, popovers, selects

Every floating layer is `div.floating-layer.popover` (z 60, `surface-raised`, `line` border, radius 8, shadow of 1.5). `div.menu` rows are `button.menu-item[role=menuitem]` (`menu-icon`, `menu-label`, `menu-trail`, `menu-shortcut`, `menu-check`, `menu-chevron`; `is-danger`, `is-active`), plus `menu-separator`, `menu-section`, `menu-footer`, `menu-empty`, `menu-search-row > input.menu-search`. `Popover` panels add `panel-popover` and a caller class (`cover-picker`, `emoji-picker`, `db-panel`, `relation-picker`, `reminder-time`). `Select`: `button.select-button` opens `div.select-popover` (`select-body`, `select-search`, `ul.select-options > button.select-option`, `select-empty`, `select-footer`).

<!-- generated:begin 3.14 -->
```
div.floating-layer.menu.popover[role=menu]
  div.menu-search-row
    input.menu-search
  div.menu-section  "Text"
  button.menu-item[role=menuitem][aria-expanded=false]
    span.menu-icon
    span.menu-label  "Turn into"
  div.menu-separator[role=separator]
  button.menu-item[role=menuitem]
    span.menu-icon
    span.menu-label  "Copy link to block"
    kbd.menu-shortcut  "⌘⌃L"  ×4
  button.is-danger.menu-item[role=menuitem]
    span.menu-icon
    span.menu-label  "Delete"
    kbd.menu-shortcut  "⌫"
  div.menu-separator[role=separator]
  div.menu-footer
    div  "22 words, 131 characters"
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `button.button.small` | 66.4×26 | inline-flex ai:center jc:center gap:6px | p 0px 9px 0px 9px; b 1px solid line-strong; r 6px | 500 12.5px/18.13 text ta:center ws:nowrap cur:pointer | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `button.button.small` | 101×26 | flex ai:center jc:center gap:6px minw:auto minh:auto | p 0px 9px 0px 9px; b 1px solid line-strong; r 6px | 500 12.5px/18.13 text ta:center ws:nowrap cur:pointer | bg rgb(255, 255, 255) |  |  |
| `button.button.small` | 89.3×26 | flex ai:center jc:center gap:6px minw:auto minh:auto | p 0px 9px 0px 9px; b 1px solid line-strong; r 6px | 500 12.5px/normal text ws:nowrap cur:pointer | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `button.button.small` | 87×26 | inline-flex ai:center jc:center gap:6px | p 0px 9px 0px 9px; b 1px solid line-strong; r 6px | 500 12.5px/21 text ta:center ws:nowrap cur:pointer | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `button.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer |  |  | fg text-2 |
| `button.icon-button.tiny` | 22×22 | inline-grid ai:center cols:22px shrink:0 | r 4px | 500 12.5px/18.13 text-2 ta:center cur:pointer |  |  | fg text-2 |
| `button.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/22.68 text-2 ta:center cur:pointer |  |  |  |
| `button.link-button.row-prop-add` | 112.9×19.6 | flex ai:center gap:4px minw:auto minh:auto | m 4px 0px 0px 0px | 400 13.5px/19.58 accent-ink td underline accent-line off 2px ta:center cur:pointer |  |  | fg accent-ink; tdc accent-line |
| `span.is-current.level-1.toc-dash` | 18×2 | shrink:0 minw:auto minh:auto | r 1px | 400 12.5px/normal text | bg text; tr background-color 0.12s cubic-bezier(0.2, 0, 0, 1) |  | fg text; bg text |
| `button.is-current.toc-item[aria-current=location]` | 226×32.2 |  | p 7px 10px 7px 10px; r 4px | 550 13.5px/18.23 accent ta:left cur:pointer |  |  | fg accent |
| `div.cover-picker.floating-layer.panel-popover.popover[role=dialog]` | 320×205 | flex fixed t:246px r:106.77px b:449px l:973.23px column gap:8px ov:auto z:60 minw:240px maxw:520px maxh:560px | p 10px; b 1px solid line; r 8px | 400 13.5px/19.58 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `button.cover-choice.cover-gradient-3.is-active` | 70×44 | minw:auto minh:auto | r 6px | 400 13.5px/19.58 text ta:center cur:pointer | bgi linear-gradient(135deg, rgb(132, 250, 176), rgb(143, 211, 244)); ol 2px solid accent off 2px |  | fg text; olc accent; filter saturate(0.85) brightness(0.8) |
| `div.popover-actions` | 298×31 | flex wrap gap:6px minw:auto minh:auto | p 4px 0px 0px 0px; bt 1px solid line | 400 13.5px/19.58 text |  |  | fg text; bc line text text text |
| `div.emoji-picker.floating-layer.panel-popover.popover[role=dialog]` | 420×471 | flex fixed t:406px r:653.5px b:23px l:326.5px column gap:8px ov:auto z:60 minw:240px maxw:520px maxh:560px | p 10px; b 1px solid line; r 8px | 400 13.5px/19.58 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; top 340.33px; bottom 8.02px; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `button.is-active[role=tab][aria-selected=true]` | 32×30 | minw:32px minh:auto | p 0px 6px 0px 6px; r 6px | 400 12.5px/18.13 text-2 Apple Color Emoji ta:center cur:pointer | bg press |  | fg text-2; bg press |
| `button.is-active[role=tab][aria-selected=true]` | 33×30 | minw:32px minh:auto | p 0px 6px 0px 6px; r 6px | 400 17px/24.65 text-2 Apple Color Emoji ta:center cur:pointer | bg press |  | fg text-2; bg press |
| `button.link-button` | 54.3×19.6 | inline-block |  | 700 13.5px/19.58 accent-ink td underline accent-line off 2px ta:center cur:pointer |  |  | fg accent-ink; tdc accent-line |
| `button.link-button` | 432×19.6 | minw:auto minh:auto |  | 400 13.5px/19.58 accent-ink td underline accent-line off 2px ta:center cur:pointer |  |  | fg accent-ink; tdc accent-line |
| `span.muted.small` | 384.8×15 |  |  | 400 12.5px/18.13 text-2 |  |  | fg text-2 |
| `span.muted.small` | 36.9×18.1 | minw:auto minh:auto |  | 400 12.5px/18.13 text-2 |  |  |  |
| `span.muted.small` | 570×18.1 | minw:auto minh:auto | p 0px 8px 0px 8px | 400 12.5px/18.13 text-2 |  |  |  |
| `button.select-button[aria-expanded=false]` | 150×30 | flex ai:center jc:space-between gap:10px minw:150px maxw:280px minh:auto | p 0px 8px 0px 10px; b 1px solid line-strong; r 6px | 400 12.5px/18.13 text ta:left cur:pointer | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `button.select-button[aria-expanded=false]` | 498×30 | flex ai:center jc:space-between gap:10px minw:200px minh:auto | p 0px 8px 0px 10px; b 1px solid line-strong; r 6px | 400 12.5px/18.13 text ta:left cur:pointer | bg rgb(255, 255, 255) |  |  |
| `button.select-button[aria-expanded=false]` | 108×30 | flex ai:center jc:space-between gap:10px shrink:0 maxw:280px minh:auto | p 0px 8px 0px 10px; b 1px solid line-strong; r 6px | 400 12.5px/18.13 text ta:left cur:pointer | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `button.select-button[aria-expanded=false]` | 200×30 | flex ai:center jc:space-between gap:10px minw:200px maxw:280px minh:auto | p 0px 8px 0px 10px; b 1px solid line-strong; r 6px | 400 12.5px/18.13 text ta:left cur:pointer | bg rgb(255, 255, 255) |  |  |
| `span.muted` | 124.4×18.1 | minw:auto minh:auto |  | 400 12.5px/18.13 text-2 |  |  | fg text-2 |
| `button.button.prop-button.small` | 55.4×26 | inline-flex ai:center jc:center gap:6px ov:hidden maxw:100% | p 0px 9px 0px 9px; m 4px 6px 4px 6px; b 1px solid line-strong; r 6px | 500 12.5px/18.13 text ta:center ws:nowrap to:ellipsis cur:pointer | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.menu-item` | hover (not reached) | — |  |
| `button.menu-item` | focus-visible (not reached) | — |  |
| `button.is-danger.menu-item` | hover | background-position ∅; background-color hover | bg hover |
| `button.select-option` | hover | background-position ∅; background-color hover | bg hover |

<!-- generated:end 3.14 -->

### 3.15 Suggestion menu, toolbar, find bar, paste menu, emoji picker

`div.suggestion-menu` (slash, emoji, page link; `suggestion-section`, `suggestion-item[aria-selected]` with icon/title/description/hint, `suggestion-footer` with `kbd`s, `suggestion-empty`); `div.toolbar.popover[role=toolbar]` (`tool-button`, `toolbar-divider`, `color-panel` with `color-row > color-dot.text-<c>|bg-<c>`, `link-form` with `link-input` (`is-invalid`) and `link-apply`; `link-popover` with `link-preview`); `div.find-bar` (`find-row`, `find-input`, `find-count`, icon buttons; `span.find-match[.is-current]` in the text); `div.paste-menu`; `div.emoji-picker` (`emoji-top`, `emoji-groups`, `emoji-grid`, `emoji-choice`, `emoji-section`).

<!-- generated:begin 3.15 -->
```
div.popover.suggestion-menu[role=listbox]
  div.suggestion-list
    div
      div.suggestion-section  "Basic blocks"
      button.suggestion-item[role=option][aria-selected=true]
        span.suggestion-icon
        span.suggestion-text
          span.suggestion-title  "Text"
          span.suggestion-description  "Plain paragraph"  ×40
  div.suggestion-footer
    span  "to choose"
      kbd  "↑"  ×2  ×3
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `span.emoji-text` | 64×64 | minw:auto minh:auto |  | 400 64px/64 text |  |  | fg text |
| `span.emoji-text` | 16×13 | minw:auto minh:auto |  | 400 13px/13 text Apple Color Emoji |  |  | fg text |
| `span.emoji-text` | 21×27 |  |  | 400 17px/17 text-2 Apple Color Emoji |  |  | fg text-2 |
| `span.emoji-text` | 14×14 | minw:auto minh:auto |  | 400 13px/14 text-2 Apple Color Emoji |  |  | fg text-2 |
| `span.emoji-text` | 20×16 | minw:auto minh:auto |  | 400 16px/16 text Apple Color Emoji |  |  | fg text |
| `span.emoji-text` | 17×13.5 | minw:auto minh:auto |  | 400 13.5px/13.5 accent Apple Color Emoji |  |  | fg accent |
| `span.emoji-text` | 19×15 | minw:auto minh:auto |  | 400 15px/15 text-3 Apple Color Emoji |  |  | fg text-3 |
| `span.emoji-text` | 16×12.5 | minw:auto minh:auto |  | 400 12.5px/12.5 text Apple Color Emoji |  |  | fg text |
| `div.emoji-picker.floating-layer.panel-popover.popover[role=dialog]` | 420×471 | flex fixed t:406px r:653.5px b:23px l:326.5px column gap:8px ov:auto z:60 minw:240px maxw:520px maxh:560px | p 10px; b 1px solid line; r 8px | 400 13.5px/19.58 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; top 340.33px; bottom 8.02px; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `div.emoji-top` | 398×36 | flex gap:6px minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `input.text-input` | 324×36 | grow:1 basis:0% ov:clip minw:auto minh:auto | p 0px 12px 0px 12px; b 1px solid accent; r 6px | 400 13.5px/19.58 text cur:text | bg rgb(255, 255, 255); sh accent-wash 0px 0px 0px 3px |  | fg text; bc accent; bg rgb(35, 35, 35); sh accent-wash 0px 0px 0px 3px |
| `input.text-input` | 324×36 | grow:1 basis:0% ov:clip minw:auto minh:auto | p 0px 12px 0px 12px; b 1px solid line-strong; r 6px | 400 13.5px/19.58 text cur:text | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `div.emoji-groups[role=tablist]` | 398×37 | flex gap:2px ov:auto minw:auto minh:auto | p 0px 0px 6px 0px; m 10px 0px 4px 0px; bb 1px solid line | 400 13.5px/19.58 text |  |  | fg text; bc text text line text |
| `div.emoji-all.emoji-grid` | 398×340 | grid gap:2px cols:38px 38px 38px 38px… ov:auto minw:auto minh:auto maxh:340px | m 6px 0px 0px 0px | 400 13.5px/19.58 text |  |  | fg text |
| `button.emoji-choice` | 38×38 | grid ai:center cols:38px minw:auto minh:auto ar:1 / 1 | r 6px | 400 24px/24 text Apple Color Emoji ta:center cur:pointer |  |  | fg text |
| `input.small.text-input` | 278×28 | ov:clip minw:auto minh:auto | p 0px 8px 0px 8px; b 1px solid accent; r 6px | 400 12.5px/18.13 text cur:text | bg rgb(255, 255, 255); sh accent-wash 0px 0px 0px 3px |  | fg text; bc accent; bg rgb(35, 35, 35); sh accent-wash 0px 0px 0px 3px |
| `input.small.text-input` | 136×28 | grow:1 basis:0% ov:clip minh:auto | p 0px 8px 0px 8px; b 1px solid line-strong; r 6px | 400 12.5px/18.13 text cur:text | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `input.small.text-input` | 238×28 | ov:clip minw:auto minh:auto | p 0px 8px 0px 8px; b 1px solid line-strong; r 6px | 400 12.5px/18.13 text cur:text | bg rgb(255, 255, 255) |  |  |
| `span.emoji-text.page-link-icon` | 20×26 | va:-2.4px | m 0px 4px 0px 0px | 500 16px/16 accent-ink Apple Color Emoji |  |  | fg accent-ink |
| `div.link-popover.popover.toolbar` | 184×36 | flex ai:center gap:1px | p 3px; b 1px solid line; r 8px | 400 12.5px/18.13 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `button.link-preview` | 52×28 | ov:hidden minw:auto maxw:240px minh:auto | p 0px 8px 0px 8px | 400 12.5px/18.13 accent-ink ta:center ws:nowrap to:ellipsis cur:pointer |  |  | fg accent-ink |
| `button.tool-button` | 30×28 | grid ai:center cols:30px minw:auto minh:auto | r 5px | 400 12.5px/18.13 text-2 ta:center cur:pointer |  |  | fg text-2 |
| `button.tool-button` | 30×28 | grid ai:center cols:30px minw:auto minh:auto | r 5px | 400 12.5px/18.13 text ta:center cur:pointer | bg hover |  | fg text; bg rgba(255, 255, 255, 0.06) |
| `span.find-match` | 41.6×20 |  | r 2px | 400 16px/26.88 text | bg rgba(214, 160, 40, 0.28) |  | fg text; bg rgba(230, 180, 60, 0.3) |
| `span.find-match.is-current` | 41.6×20 |  | r 2px | 400 16px/26.88 text | bg accent-line; ol 1px solid accent off 0 |  | fg text; bg accent-line; olc accent |
| `div.find-bar.popover[role=search]` | 420×42 | flex absolute t:52px r:20px b:806px l:960px column gap:6px z:20 | p 6px; b 1px solid line; r 8px | 400 13.5px/19.58 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `div.find-row` | 406×28 | flex ai:center gap:4px minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `input.find-input` | 198×28 | grow:1 basis:0% ov:clip minh:auto | p 0px 8px 0px 8px; b 1px solid accent; r 5px | 400 13.5px/19.58 text cur:text | bg rgb(255, 255, 255) |  | fg text; bc accent; bg rgb(25, 25, 25) |
| `input.find-input` | 198×28 | grow:1 basis:0% ov:clip minh:auto | p 0px 8px 0px 8px; b 1px solid line; r 5px | 400 13.5px/19.58 text cur:text | bg rgb(255, 255, 255) |  | fg text; bc line; bg rgb(25, 25, 25) |
| `span.find-count` | 64×18.1 | minw:64px minh:auto |  | 400 12.5px/18.13 text-3 ta:right fvn:tabular-nums |  |  | fg text-3 |
| `div.popover.toolbar[role=toolbar]` | 519×36 | flex ai:center gap:1px | p 3px; b 1px solid line; r 8px | 400 12.5px/18.13 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `button.is-active.tool-button[aria-pressed=true]` | 30×28 | grid ai:center cols:30px minw:auto minh:auto | r 5px | 400 12.5px/18.13 accent-ink ta:center cur:pointer | bg accent-wash |  | fg accent-ink; bg accent-wash |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.suggestion-item` | hover (not reached) | — |  |
| `button.tool-button` | hover | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.tool-button` | active | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.tool-button` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.color-dot.text-red` | hover | border-color line-strong | bc line-strong |
| `button.color-dot.text-red` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.link-preview` | hover | text-decoration-line underline; text-decoration-color accent-ink | text-decoration-color accent-ink |
| `button.link-preview` | focus-visible | border-radius 4px; outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.icon-button.small` | hover | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.icon-button.small` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.emoji-choice` | hover | background-position ∅; background-color press | bg press |
| `button.emoji-choice` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |

<!-- generated:end 3.15 -->

### 3.16 Database shell, tabs, toolbar, new row

At 640 px and below, the view tabs and tools occupy separate rows. The active view label can shrink before
the overflow and add controls. The tabs and tool buttons are at least 44 px tall.

`section.database` > `div.db-bar` (`div.db-tabs[role=tablist]` with `button.db-tab[.is-active]`, overflow button "N more…", add button, and the hidden measuring `div.db-tabs-ruler`; `div.db-tools` with `button.text-tool` and `db-tool-count`) + the view + `span.db-new-split` (`db-new-row` + `db-new-caret`) + `p.db-count`. Also `db-description`, `db-suggest` (column suggestion), `db-hint`. Linked and inline databases wrap this in `div.inline-database`.

**Live databases embedded in prose (native screenflow follow-up).** For `![[Job Search]]` on Welcome, the database title, controls, chart and timeline stay aligned to the prose. Only the horizontal table and board scrollers extend to the page scroller width (exclude a classic scrollbar). In a 1000 px WebKit viewport the text starts at x=140, the board spans x=0..1000 and its first 260 px column starts at x=52, showing part of Offer. In 1400 px the corresponding x positions are 340, 0 and 252. In a 390 px narrow viewport the text starts at 44, the board at 12, and the first column at 28; the trailing inset is 32. Chromium with an 11 px gutter uses a 989 px board at a 1000 px viewport. Standalone databases do not receive this breakout.

The active database mount replaces its fallback link visually: the direct link and the separator immediately preceding the live embed make no line boxes. Retain the trailing caret separator and break. In a synthetic `p("Before embed"), p(embed), p("After embed")` fixture, WebKit's live header starts 16 px after the preceding paragraph ends. The host paragraph and following paragraph have zero block margins; the database count has no extra top margin. Embedded table headers are transparent, with auto table layout and an 80 px minimum cell width, unlike a prose table's header fill or a standalone database's fixed layout. The fixture's embedded table body cells measure 13.5 px / 22.68 px line height, headers 12.5 px / 21 px. At narrow widths the embed’s tab strip and tools use separate rows, not a squeezed single row. An unresolved embed must keep its navigable fallback, and ordinary prose tables must not be restyled.

<!-- generated:begin 3.16 -->
```
div.db-bar
  div.db-tabs[role=tablist]
    button.db-tab.is-active[role=tab][aria-selected=true]
      span.db-tab-label  "Table"
    button.db-tab[role=tab][aria-selected=false]
      span.db-tab-label  "Grouped"  ×7
    button.db-tab[aria-expanded=false]  "3 more…"
    button.icon-button.small
    div.db-tabs-ruler
      span.db-tab.is-active
      span.db-tab  ×11
      span.icon-button.small
  div.db-tools
    button.text-tool  "Filter"
      span.db-tool-count  ×4
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `div.db-bar` | 1165×35 | flex ai:center jc:space-between gap:8px | p 0px 0px 6px 0px; m 0px 0px 10px 0px; bb 1px solid line | 400 13.5px/19.58 text |  |  | fg text; bc text text line text |
| `div.db-tabs[role=tablist]` | 813.8×34 | flex relative t:0px r:0px b:0px l:0px ai:center gap:2px grow:1 ov:hidden minh:auto | p 3px 0px 3px 0px; m -3px 0px -3px 0px | 400 13.5px/19.58 text |  |  | fg text |
| `button.db-tab.is-active[role=tab][aria-selected=true]` | 75.2×28 | flex ai:center gap:6px minh:auto | p 0px 10px 0px 10px; r 5px | 500 13.5px/19.58 text ta:center ws:nowrap cur:pointer | bg press |  | fg text; bg press |
| `span.db-tab-label` | 35.2×19.6 | ov:hidden minh:auto |  | 500 13.5px/19.58 text to:ellipsis |  |  | fg text |
| `div.db-tabs-ruler` | 176.8×28 | flex absolute t:0px r:637px b:6px l:0px gap:2px vis:hidden |  | 400 13.5px/19.58 text | pe:none |  | fg text |
| `span.db-tab.is-active` | 75.2×28 | flex ai:center gap:6px minw:auto minh:auto | p 0px 10px 0px 10px; r 5px | 500 13.5px/19.58 text ws:nowrap | bg press |  | fg text; bg press |
| `span.db-tab` | 73.6×28 | flex ai:center gap:6px minw:auto minh:auto | p 0px 10px 0px 10px; r 5px | 400 13.5px/19.58 text-2 ws:nowrap |  |  | fg text-2 |
| `span.db-tab` | 77.8×28 | flex ai:center gap:6px minw:auto minh:auto | p 0px 10px 0px 10px; r 5px | 400 13.5px/22.68 text-2 ws:nowrap |  |  | fg text-2 |
| `div.db-tools` | 343.2×28 | flex ai:center gap:2px shrink:0 minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `button.text-tool` | 77.5×28 | flex ai:center gap:5px minw:auto minh:auto | p 0px 8px 0px 8px; r 5px | 400 13.5px/19.58 text-2 ta:center ws:nowrap cur:pointer |  |  | fg text-2 |
| `button.text-tool` | 77.5×28 | flex ai:center gap:5px minw:auto minh:auto | p 0px 8px 0px 8px; r 5px | 400 13.5px/22.68 text-2 ta:center ws:nowrap cur:pointer |  |  | fg text-2 |
| `span.db-tool-label` | 54.1×19.6 | grid cols:54.08px minw:auto minh:auto |  | 400 13.5px/19.58 text-2 |  |  | fg text-2 |
| `span.db-tool-label` | 54.1×22.7 | grid cols:54.08px minw:auto minh:auto |  | 400 13.5px/22.68 text-2 |  |  | fg text-2 |
| `span.db-tool-spacer` | 39.3×19.6 | minw:auto minh:auto vis:hidden |  | 400 13.5px/19.58 text-2 |  | ::before{content "Group"} | fg text-2 |
| `span.db-tool-spacer` | 29.5×19.6 | minw:auto minh:auto vis:hidden |  | 400 13.5px/19.58 text-2 |  | ::before{content "Date"} |  |
| `span.db-tool-spacer` | 35.1×19.6 | minw:auto minh:auto vis:hidden |  | 400 13.5px/19.58 text-2 |  | ::before{content "Chart"} |  |
| `span.db-tool-spacer` | 54.1×19.6 | minw:auto minh:auto vis:hidden |  | 400 13.5px/19.58 text-2 |  | ::before{content "Timeline"} |  |
| `span.db-tool-spacer` | 42.8×19.6 | minw:auto minh:auto vis:hidden |  | 400 13.5px/19.58 text-2 |  | ::before{content "Layout"} |  |
| `span.db-tool-spacer` | 39.3×19.6 | minw:auto minh:auto |  | 400 13.5px/19.58 text-2 |  | ::before{content "Group"} |  |
| `span.db-tool-spacer` | 29.5×19.6 | minw:auto minh:auto |  | 400 13.5px/19.58 text-2 |  | ::before{content "Date"} |  |
| `span.db-tool-spacer` | 35.1×19.6 | minw:auto minh:auto |  | 400 13.5px/19.58 text-2 |  | ::before{content "Chart"} |  |
| `div.db-table-wrap` | 1165×519.6 | relative t:0px r:0px b:0px l:0px ov:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `div.db-table-wrap` | 1389×531.7 | relative t:0px r:0px b:0px l:0px ov:auto | p 0px 334.5px 0px 246.5px; m 0px -334.5px 0px -334.5px | 400 13.5px/22.68 text |  |  |  |
| `table.db-table.is-filled` | 3356×484 | table minw:100% tl:fixed |  | 400 13.5px/19.58 text |  |  | fg text |

| element | state | changes (light) | dark |
|---|---|---|---|
| `span.db-tab` | focus-visible (not reached) | — |  |
| `button.text-tool` | hover | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.text-tool` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.text-tool` | active | background-position ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `button.db-new-row` | hover | background-position ∅; color text-2; background-color hover | color text-2; caret-color text-2; bg hover |
| `button.db-new-row` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |

<!-- generated:end 3.16 -->

### 3.17 Database table

Table `.db-table` (fixed layout when columns are sized) in `.db-table-wrap` (scrolls); first column frozen (`is-frozen`, `is-frozen-last` adds the 1 px right edge); header `th > button.db-header` + `span.db-resize` (7 px hit area, `::after` line); title cell `div.db-title` (`db-fold`, icon, `input.db-title-input`, `db-open`; indent via inline padding); footer `tr.db-calc-row > td > button.db-calc[.has-calc|.is-error]`; sub-items fold, cycles `db-cyclic`; drag `db-col-drop`, `th.is-dragging`.

<!-- generated:begin 3.17 -->
```
section.database
  div.db-bar
    div.db-tabs[role=tablist]
      button.db-tab.is-active[role=tab][aria-selected=true]
        span.db-tab-label  "Table"
      button.icon-button.small
      div.db-tabs-ruler
        span.db-tab.is-active
        span.db-tab  "1 more…"
        span.icon-button.small
    div.db-tools
      button.text-tool  "Filter"
        span.db-tool-count  ×4
  div.db-table-wrap
    table.db-table.is-filled
      colgroup
        col  ×19
      thead
        tr
      tbody
        tr  ×12
      tfoot
        tr.db-calc-row
    span.db-new-split
      button.db-new-row  "New"
      button.db-new-caret
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `table.db-table.is-filled` | 3356×484 | table minw:100% tl:fixed |  | 400 13.5px/19.58 text |  |  | fg text |
| `table.db-table.is-filled` | 3356×493.1 | table minw:100% |  | 400 13.5px/22.68 text |  |  |  |
| `th.db-col-title.is-frozen.is-frozen-last` | 260×32.5 | table-cell sticky l:0px z:2 minh:32px va:middle | p 0px 8px 0px 8px; br 1px solid line; bb 1px solid line | 500 12.5px/18.13 text-2 ta:left to:ellipsis | bg rgb(255, 255, 255); sh line-strong 1px 0px 0px 0px |  | fg text-2; bc text-2 line line text-2; bg rgb(25, 25, 25); sh line-strong 1px 0px 0px 0px |
| `th.db-col-title.is-frozen.is-frozen-last` | 277.5×33.5 | table-cell sticky l:0px z:2 minw:80px minh:32px va:middle | p 0px 8px 0px 8px; br 1px solid line; bb 1px solid line | 500 12.5px/21 text-2 ta:left to:ellipsis | sh line-strong 1px 0px 0px 0px |  |  |
| `span.db-resize[role=separator]` | 7×32 | absolute t:0px r:-3px b:0px l:255.5px z:1 |  | 500 12.5px/18.13 text-2 cur:col-resize |  | ::after{content ""; display:block; position:absolute; t:6px r:3px b:6px l:3px} | fg text-2 |
| `span.db-resize[role=separator]` | 7×33 | absolute t:0px r:-3px b:0px l:273px z:1 |  | 500 12.5px/21 text-2 cur:col-resize |  | ::after{content ""; display:block; position:absolute; t:6px r:3px b:6px l:3px} |  |
| `button.db-header` | 163×32 | inline-block minh:32px | p 6px 0px 6px 0px | 500 12.5px/18.13 text-2 cur:grab | us:none |  | fg text-2 |
| `button.db-header` | 163×32 | inline-block minh:32px | p 6px 0px 6px 0px | 500 12.5px/18.13 text cur:grab | op 0.5; us:none |  | fg text |
| `th.db-col-add` | 36×32.5 | table-cell relative t:0px r:0px b:0px l:0px minw:36px minh:32px va:middle | p 0px 8px 0px 8px; bb 1px solid line | 500 12.5px/18.13 text-2 ta:left to:ellipsis |  |  | fg text-2; bc text-2 text-2 line text-2 |
| `th.db-col-add` | 80×33.5 | table-cell relative t:0px r:0px b:0px l:0px minw:36px minh:32px va:middle | p 0px 8px 0px 8px; bb 1px solid line | 500 12.5px/21 text-2 ta:left to:ellipsis |  |  |  |
| `td.db-col-title.is-frozen.is-frozen-last` | 260×35 | table-cell sticky l:0px ov:hidden z:2 va:middle | br 1px solid line; bb 1px solid line | 400 13.5px/19.58 text ta:left to:ellipsis | bg rgb(255, 255, 255); sh line-strong 1px 0px 0px 0px |  | fg text; bc text line line text; bg rgb(25, 25, 25); sh line-strong 1px 0px 0px 0px |
| `td.db-col-title.is-frozen.is-frozen-last` | 277.5×35.7 | table-cell sticky l:0px ov:hidden z:2 minw:80px va:middle | br 1px solid line; bb 1px solid line | 400 13.5px/22.68 text ta:left to:ellipsis | sh line-strong 1px 0px 0px 0px |  |  |
| `div.db-title` | 259.5×31.6 | flex ai:center gap:6px | p 0px 6px 0px 8px | 400 13.5px/19.58 text |  |  | fg text |
| `div.db-title` | 259.5×31.6 | flex ai:center gap:6px | p 0px 6px 0px 28px | 400 13.5px/19.58 text |  |  |  |
| `button.db-fold.icon-button.tiny[aria-expanded=true]` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer |  |  | fg text-2 |
| `button.db-fold.icon-button.tiny[aria-expanded=true]` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/22.68 text-2 ta:center cur:pointer |  |  |  |
| `input.db-title-input` | 163.5×31.6 | grow:1 basis:0% ov:clip minh:auto | p 6px 0px 6px 0px | 500 13.5px/19.58 text cur:text |  |  | fg text |
| `button.db-open.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  | fg text-2 |
| `button.db-open.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/22.68 text-2 ta:center cur:pointer | op 0 |  |  |
| `span.db-fold-space` | 18×18 | shrink:0 minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.db-header` | hover | color text | color text; caret-color text |
| `button.db-header` | focus-visible | border-radius 4px; outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `span.db-resize` | hover | after:right 2px; after:background-position ∅; after:background-color accent | after:bg accent |
| `button.db-calc` | hover | background-position ∅; opacity ∅; color ∅; background-color hover | color ∅; caret-color ∅; bg hover |
| `tr` | hover | — |  |
| `input.db-title-input` | hover | — |  |
| `input.db-title-input` | focus | border-radius 4px; outline-offset 1px |  |

<!-- generated:end 3.17 -->

### 3.18 Board, list, gallery, calendar

**Scrolling** (table and board): `div.db-scroll-row` above the view holds `div.db-scroll-hint` (the left and right arrow buttons, shown only while a scroller overflows) and, on a board, the `db-hidden-groups` button that opens the hidden groups in a popover; each scroller sits in a `div.db-scroll-frame` that draws the edge shades. **Board**: `div.db-board` (optionally `db-board-lanes > div.db-lane`) of `section.db-column.color-<c>` (`db-column-head` with grip, dot, chip, count, `db-column-collapse`, hide; `div.db-column-body` with the cards, `db-show-more` and `db-new-row`; `is-over`, `is-dragging`, `is-drop-before|after`), cards `button.db-card` (`db-card-title`, `db-card-icon`, `db-card-props`). **List**: `ul.db-list.link-list > li > button.link-row`. **Gallery**: `div.db-gallery` of `db-card` with `db-cover`. **Calendar**: `div.db-calendar` > `header.db-calendar-head` + `div.db-calendar-grid[role=grid]` (`db-weekday`, `db-day[.is-outside|.is-today|.is-over]`, `db-day-number`, `db-event`, `db-day-add`).

<!-- generated:begin 3.18 -->
```
section.database
  div.db-bar
    div.db-tabs[role=tablist]
      button.db-tab.is-active[role=tab][aria-selected=true]
        span.db-tab-label  "Board"
      button.icon-button.small
      div.db-tabs-ruler
        span.db-tab.is-active
        span.db-tab  "1 more…"
        span.icon-button.small
    div.db-tools
      button.text-tool  "Filter"
        span.db-tool-count  ×4
  div.db-board
    section.color-gray.db-column
      header.db-column-head
        button.db-column-grip.icon-button.tiny
        span.db-column-dot
        span.chip.color-gray  "Backlog"
        span.db-column-count.muted.small  "2"
        button.db-column-hide.icon-button.tiny
      div
        button.db-card  ×2
      button.db-new-row  "New"
    section.color-brown.db-column
      header.db-column-head
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `button.date-mention.is-today` | 70×28.9 | inline-block | p 1px 4px 1px 4px; r 4px | 500 16px/26.88 accent-ink ta:center cur:pointer | bg accent-wash |  | fg accent-ink; bg accent-wash |
| `div.db-board` | 1165×329 | flex ai:flex-start gap:12px ov:auto | p 0px 0px 8px 0px | 400 13.5px/19.58 text |  |  | fg text |
| `div.db-board` | 1165×329 | flex ai:flex-start gap:12px ov:auto minw:auto minh:auto | p 0px 0px 8px 0px | 400 13.5px/19.58 text |  |  |  |
| `section.color-gray.db-column` | 260×276.8 | flex column gap:6px shrink:0 basis:260px minw:auto minh:80px | p 8px; r 10px | 400 13.5px/19.58 text | bg color(srgb 0.96 0.96 0.96) |  | fg text; bg color(srgb 0.13 0.13 0.13) |
| `header.db-column-head` | 244×28 | flex ai:center gap:6px minw:auto minh:auto | p 2px 2px 4px 2px | 400 13.5px/19.58 text |  |  | fg text |
| `button.db-column-grip.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/19.58 text-2 ta:center cur:grab |  |  | fg text-2 |
| `button.db-column-grip.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/19.58 text ta:center cur:grab | bg press |  | fg text; bg press |
| `span.db-column-dot` | 8×8 | shrink:0 minw:auto minh:auto | r 50% | 400 13.5px/19.58 text | bg rgb(142, 142, 147) |  | fg text; bg rgb(110, 110, 115) |
| `span.db-column-dot` | 8×8 | shrink:0 minw:auto minh:auto | r 50% | 400 13.5px/19.58 text | bg rgb(162, 114, 79) |  | fg text; bg rgb(140, 97, 66) |
| `span.db-column-dot` | 8×8 | shrink:0 minw:auto minh:auto | r 50% | 400 13.5px/19.58 text | bg rgb(242, 113, 28) |  | fg text; bg rgb(221, 106, 28) |
| `span.db-column-dot` | 8×8 | shrink:0 minw:auto minh:auto | r 50% | 400 13.5px/19.58 text | bg rgb(245, 184, 0) |  | fg text; bg rgb(217, 163, 0) |
| `span.db-column-dot` | 8×8 | shrink:0 minw:auto minh:auto | r 50% | 400 13.5px/19.58 text | bg rgb(34, 165, 101) |  | fg text; bg rgb(31, 146, 89) |
| `span.db-column-dot` | 8×8 | shrink:0 minw:auto minh:auto | r 50% | 400 13.5px/19.58 text | bg rgb(47, 128, 237) |  | fg text; bg rgb(42, 114, 212) |
| `span.db-column-dot` | 8×8 | shrink:0 minw:auto minh:auto | r 50% | 400 13.5px/19.58 text | bg rgb(139, 92, 246) |  | fg text; bg rgb(124, 79, 240) |
| `span.db-column-dot` | 8×8 | shrink:0 minw:auto minh:auto | r 50% | 400 13.5px/19.58 text | bg rgb(230, 74, 152) |  | fg text; bg rgb(209, 63, 136) |
| `span.db-column-count.muted.small` | 7.6×18.1 | minw:auto minh:auto | m 0px 0px 0px 46.2px | 400 12.5px/18.13 text-2 |  |  | fg text-2 |
| `span.db-column-count.muted.small` | 7.6×18.1 | minw:auto minh:auto | m 0px 0px 0px 46px | 400 12.5px/18.13 text-2 |  |  |  |
| `span.db-column-count.muted.small` | 7.6×18.1 | minw:auto minh:auto | m 0px 0px 0px 36.55px | 400 12.5px/18.13 text-2 |  |  |  |
| `span.db-column-count.muted.small` | 5.1×18.1 | minw:auto minh:auto | m 0px 0px 0px 50.03px | 400 12.5px/18.13 text-2 |  |  |  |
| `span.db-column-count.muted.small` | 5.1×18.1 | minw:auto minh:auto | m 0px 0px 0px 55.73px | 400 12.5px/18.13 text-2 |  |  |  |
| `span.db-column-count.muted.small` | 5.1×18.1 | minw:auto minh:auto | m 0px 0px 0px 47.5px | 400 12.5px/18.13 text-2 |  |  |  |
| `span.db-column-count.muted.small` | 5.1×18.1 | minw:auto minh:auto | m 0px 0px 0px 49.25px | 400 12.5px/18.13 text-2 |  |  |  |
| `span.db-column-count.muted.small` | 5.1×18.1 | minw:auto minh:auto | m 0px 0px 0px 58.61px | 400 12.5px/18.13 text-2 |  |  |  |
| `button.db-column-hide.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | m 0px 0px 0px 46.2px; r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  | fg text-2 |
| `button.db-column-hide.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | m 0px 0px 0px 46px; r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  |  |
| `button.db-column-hide.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | m 0px 0px 0px 36.55px; r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  |  |
| `button.db-column-hide.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | m 0px 0px 0px 50.02px; r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  |  |
| `button.db-column-hide.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | m 0px 0px 0px 55.73px; r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  |  |
| `button.db-column-hide.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | m 0px 0px 0px 47.5px; r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  |  |
| `button.db-column-hide.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | m 0px 0px 0px 49.25px; r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  |  |
| `button.db-column-hide.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | m 0px 0px 0px 58.59px; r 4px | 400 13.5px/19.58 text-2 ta:center cur:pointer | op 0 |  |  |
| `button.db-card` | 244×89.6 | flex column gap:6px | p 10px 12px 10px 12px; b 1px solid line; r 6px | 400 13.5px/19.58 text ta:left cur:pointer | bg rgb(255, 255, 255); sh rgba(0, 0, 0, 0.03) 0px 1px 1px 0px |  | fg text; bc line; bg rgb(35, 35, 35) |
| `button.db-card` | 223.4×251 | flex column gap:6px minw:auto minh:auto | p 10px 12px 10px 12px; b 1px solid line; r 6px | 400 13.5px/19.58 text ta:left cur:pointer | bg rgb(255, 255, 255); sh rgba(0, 0, 0, 0.03) 0px 1px 1px 0px |  |  |
| `button.db-card` | 244×89.6 | flex column gap:6px | p 10px 12px 10px 12px; b 1px solid line-strong; r 6px | 400 13.5px/19.58 text ta:left cur:pointer | bg rgb(255, 255, 255); sh rgba(0, 0, 0, 0.03) 0px 1px 1px 0px |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `span.db-card-title` | 218×19.6 | minw:auto minh:auto |  | 500 13.5px/19.58 text |  |  | fg text |
| `span.db-card-icon.emoji-text` | 17×22 |  | m 0px 6px 0px 0px | 500 13.5px/13.5 text Apple Color Emoji |  |  | fg text |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.db-card` | hover | border-color line-strong | bc line-strong |
| `button.db-card` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `header.db-column-head` | hover | — |  |
| `button.db-event` | hover | — |  |
| `button.db-event` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `div.db-day` | hover | — |  |
| `button.link-row` | hover | background-position ∅; background-color hover | bg hover |
| `button.link-row` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |

<!-- generated:end 3.18 -->

### 3.19 Chart and timeline

**Chart**: `div.db-chart > div.db-chart-graphic[role=group] > div.chart-plot[role=img]` (the SVG chart of the shared renderer, drawn by ECharts; its legend, axes and tooltip are drawn inside it), `ul.chart-points` (a button for each point, for a keyboard and a screen reader, visually hidden), `button.chart-play`, or for a cloud `ul.chart-cloud > li > .chart-word`; messages `db-chart-error`, `db-chart-empty`, `db-hint`; clicking a point opens `db-chart-rows` (a point of one row opens that row). **Timeline**: `div.db-timeline[data-zoom]` > `div.db-tl-scroll > div.db-tl-canvas` (`db-tl-titles` sticky left, `db-tl-plane` with axis groups/ticks, `db-tl-rows`, `db-tl-line`, `db-tl-today` 2 px danger line, `db-tl-bar[.is-movable|.is-dragging]` with `db-tl-handle.is-start|is-end`, dependency arrows `db-tl-arrow(s)`, `db-tl-nodate`, `db-tl-wide`).

<!-- generated:begin 3.19 -->
```
section.database
  div.db-bar
    div.db-tabs[role=tablist]
      button.db-tab.is-active[role=tab][aria-selected=true]
        span.db-tab-label  "Timeline"
      button.icon-button.small
      div.db-tabs-ruler
        span.db-tab.is-active
        span.db-tab  "1 more…"
        span.icon-button.small
    div.db-tools
      button.text-tool  "Filter"
        span.db-tool-count  ×4
  div.db-timeline[data-zoom=week]
    div.db-tl-scroll
      div.db-tl-canvas
        div.db-tl-titles
        div.db-tl-plane
  span.db-new-split
    button.db-new-row  "New"
    button.db-new-caret
  p.db-count.muted.small  "12 rows"
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `div.db-chart` | 1165×294 | relative t:0px r:0px b:0px l:0px ov:auto | p 8px 0px 8px 0px | 400 13.5px/19.58 text |  |  | fg text |
| `div.db-chart-donut` | 1165×220 | flex ai:center gap:24px |  | 400 13.5px/19.58 text |  |  | fg text |
| `ul.db-chart-legend` | 100.2×211.1 | flex column gap:6px minw:auto minh:auto list:none |  | 400 12.5px/18.13 text |  |  | fg text |
| `span.db-chart-swatch` | 10×10 | minw:auto minh:auto | r 3px | 400 12.5px/18.13 text | bg rgb(142, 142, 147) |  | fg text; bg rgb(110, 110, 115) |
| `span.db-chart-swatch` | 10×10 | minw:auto minh:auto | r 3px | 400 12.5px/18.13 text | bg rgb(162, 114, 79) |  | fg text; bg rgb(140, 97, 66) |
| `span.db-chart-swatch` | 10×10 | minw:auto minh:auto | r 3px | 400 12.5px/18.13 text | bg rgb(242, 113, 28) |  | fg text; bg rgb(221, 106, 28) |
| `span.db-chart-swatch` | 10×10 | minw:auto minh:auto | r 3px | 400 12.5px/18.13 text | bg rgb(245, 184, 0) |  | fg text; bg rgb(217, 163, 0) |
| `span.db-chart-swatch` | 10×10 | minw:auto minh:auto | r 3px | 400 12.5px/18.13 text | bg rgb(34, 165, 101) |  | fg text; bg rgb(31, 146, 89) |
| `span.db-chart-swatch` | 10×10 | minw:auto minh:auto | r 3px | 400 12.5px/18.13 text | bg rgb(47, 128, 237) |  | fg text; bg rgb(42, 114, 212) |
| `span.db-chart-swatch` | 10×10 | minw:auto minh:auto | r 3px | 400 12.5px/18.13 text | bg rgb(139, 92, 246) |  | fg text; bg rgb(124, 79, 240) |
| `span.db-chart-swatch` | 10×10 | minw:auto minh:auto | r 3px | 400 12.5px/18.13 text | bg rgb(230, 74, 152) |  | fg text; bg rgb(209, 63, 136) |
| `div.db-timeline[data-zoom=week]` | 1165×482 | flex column gap:12px |  | 400 13.5px/19.58 text |  |  | fg text |
| `div.db-tl-scroll` | 1165×482 | ov:auto minw:auto minh:auto maxh:630px | b 1px solid line; r 10px | 400 13.5px/19.58 text |  |  | fg text; bc line |
| `div.db-tl-canvas` | 1163×480 | flex minw:100% |  | 400 13.5px/19.58 text |  |  | fg text |
| `div.db-tl-titles` | 220×480 | sticky l:0px shrink:0 z:3 minw:auto minh:auto | br 1px solid line | 400 13.5px/19.58 text | bg rgb(255, 255, 255) |  | fg text; bc text line text text; bg rgb(25, 25, 25) |
| `div.db-tl-corner` | 219×48 |  | bb 1px solid line | 400 13.5px/19.58 text |  |  | fg text; bc text text line text |
| `div.db-tl-title` | 219×36 | flex ai:center gap:6px | p 0px 10px 0px 10px; bb 1px solid line | 400 13.5px/19.58 text |  |  | fg text; bc text text line text |
| `button.db-tl-title-link` | 73.2×19.6 | ov:hidden minh:auto |  | 400 13.5px/19.58 text ta:left ws:nowrap to:ellipsis cur:pointer |  |  | fg text |
| `div.db-tl-plane` | 756×480 | relative t:0px r:0px b:0px l:0px shrink:0 minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `div.db-tl-axis` | 756×48 | sticky t:0px z:2 | bb 1px solid line | 400 13.5px/19.58 text | bg rgb(255, 255, 255) |  | fg text; bc text text line text; bg rgb(25, 25, 25) |
| `div.db-tl-groups` | 756×23.5 | relative t:0px r:0px b:0px l:0px |  | 400 13.5px/19.58 text |  |  | fg text |
| `span.db-tl-group` | 558×23.5 | flex absolute t:0px r:648px b:0px l:-450px ai:center ov:hidden | p 0px 6px 0px 6px; bl 1px solid line | 500 11.5px/16.68 text ws:nowrap |  |  | fg text; bc text text text line |
| `div.db-tl-ticks` | 756×23.5 | relative t:0px r:0px b:0px l:0px |  | 400 13.5px/19.58 text |  |  | fg text |
| `span.db-tl-tick` | 126×23.5 | flex absolute t:0px r:630px b:0px l:0px ai:center ov:hidden | p 0px 6px 0px 6px; bl 1px solid line | 400 11.5px/16.68 text-2 ws:nowrap |  |  | fg text-2; bc text-2 text-2 text-2 line |
| `div.db-tl-rows` | 756×432 | relative t:0px r:0px b:0px l:0px |  | 400 13.5px/19.58 text |  |  | fg text |
| `span.db-tl-line` | 1×432 | absolute t:0px r:755px b:0px l:0px |  | 400 13.5px/19.58 text | bg line |  | fg text; bg line |
| `span.db-tl-today[data-today=2026-11-12]` | 2×432 | absolute t:0px r:440px b:0px l:315px z:1 | m 0px 0px 0px -1px | 400 13.5px/19.58 text | bg danger |  | fg text; bg danger |
| `div.db-tl-bar.is-movable[role=button]` | 90×24 | flex absolute t:6px r:522px b:402px l:144px ai:center ov:hidden z:1 minw:6px | p 0px 8px 0px 8px; b 1px solid accent-line; r 6px | 400 12.5px/18.13 text cur:grab | bg color(srgb 0.87 0.86 0.99) |  | fg text; bc accent-line; bg color(srgb 0.21 0.2 0.3) |
| `span.db-tl-handle.is-start[role=presentation]` | 8×22 | absolute t:0px r:80px b:0px l:0px |  | 400 12.5px/18.13 text cur:ew-resize |  |  | fg text |
| `span.db-tl-bar-label` | 67.8×18.1 | ov:hidden minw:auto minh:auto |  | 400 12.5px/18.13 text ws:nowrap to:ellipsis | pe:none |  | fg text |
| `span.db-tl-handle.is-end[role=presentation]` | 8×22 | absolute t:0px r:0px b:0px l:80px |  | 400 12.5px/18.13 text cur:ew-resize |  |  | fg text |
| `div.db-tl-bar.is-dragging.is-movable[role=button]` | 90×24 | flex absolute t:6px r:270px b:402px l:396px ai:center ov:hidden z:2 minw:6px | p 0px 8px 0px 8px; b 1px solid accent-line; r 6px | 400 12.5px/18.13 text cur:grabbing | bg color(srgb 0.87 0.86 0.99); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc accent-line; bg color(srgb 0.21 0.2 0.3); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `p.db-chart-error.db-hint[role=alert]` | 1165×67.6 |  | p 24px 0px 24px 0px | 400 13.5px/19.58 danger |  |  | fg danger |

| element | state | changes (light) | dark |
|---|---|---|---|
| `rect.db-chart-bar` | hover | opacity 0.8 |  |
| `div.db-tl-bar.is-movable` | hover | — |  |

<!-- generated:end 3.19 -->

### 3.20 Database panels and property settings

`div.db-panel.popover`: filter rules (`db-rule` with selects and values), sort, layout (`switch.is-on` with `switch-thumb`, `segmented` radiogroup, `field`/`field-inline` labels), properties list (`db-prop-list > li` with `db-prop-grip`, drag `is-dragging`/`is-drop-before`), property settings (name, type select, options list with colour selects, formula `textarea.db-formula[.is-invalid]` + `p.db-formula-error`, button editor `div.db-button-editor`).

<!-- generated:begin 3.20 -->
```
div.db-panel.floating-layer.panel-popover.popover[role=dialog]
  label.field
    span  "Name"
    input.small.text-input
  div.field
    span  "Type"
    button.select-button[aria-expanded=false]
      span  "Select"
  label.field
    span  "Description"
    textarea.small.text-input
  ul.db-prop-list
    li
      input.small.text-input
      button.select-button[aria-expanded=false]
        span  "Grey"
      button.icon-button.tiny
  div.popover-actions
    button.button.small  "Sort ascending"
    button.button.small[disabled]  "Move left"
    button.button.small  "Move right"
    button.button.danger.small  "Delete"
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `label.field` | 218×52.1 | flex column gap:6px minh:auto |  | 400 12.5px/18.13 text-2 cur:default |  |  | fg text-2 |
| `div.db-panel.floating-layer.panel-popover.popover[role=dialog]` | 454×211.7 | flex fixed t:366.44px r:12.72px b:321.88px l:933.28px column gap:8px ov:auto z:60 minw:240px maxw:520px maxh:560px | p 10px; b 1px solid line; r 8px | 400 13.5px/19.58 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `div.field` | 432×54.1 | flex column gap:6px minh:auto |  | 400 12.5px/18.13 text-2 |  |  | fg text-2 |
| `div.segmented[role=radiogroup]` | 432×30 | flex gap:2px minw:auto minh:auto | p 2px; r 7px | 400 12.5px/18.13 text-2 | bg hover |  | fg text-2; bg rgba(255, 255, 255, 0.06) |
| `div.db-rule` | 432×28 | flex ai:center gap:6px minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `div.field-inline` | 218×20 | flex ai:center gap:8px minw:auto minh:auto | m 8px 0px 0px 0px | 400 12.5px/18.13 text-2 |  |  | fg text-2 |
| `button.switch[role=switch][aria-checked=false]` | 36×20 | relative t:0px r:0px b:0px l:0px shrink:0 minw:auto minh:auto | r 999px | 400 12.5px/18.13 text-2 ta:center cur:pointer | bg line-strong; tr background 0.15s cubic-bezier(0.2, 0, 0, 1) |  | fg text-2; bg line-strong |
| `span.switch-thumb` | 16×16 | absolute t:2px r:18px b:2px l:2px | r 50% | 400 12.5px/18.13 text-2 | bg rgb(255, 255, 255); sh rgba(0, 0, 0, 0.25) 0px 1px 2px 0px; tr transform 0.15s cubic-bezier(0.2, 0, 0, 1) |  | fg text-2 |
| `span.switch-thumb` | 16×16 | absolute t:2px r:18px b:2px l:2px tf:matrix(1, 0, 0, 1, 16, 0) | r 50% | 400 12.5px/18.13 text-2 | bg rgb(255, 255, 255); sh rgba(0, 0, 0, 0.25) 0px 1px 2px 0px; tr transform 0.15s cubic-bezier(0.2, 0, 0, 1) |  |  |
| `p.db-panel-heading` | 328.2×16.7 | minw:auto minh:auto | m 10px 0px 2px 0px | 500 11.5px/16.68 text-3 ls 0.23px |  |  | fg text-3 |
| `p.db-panel-heading` | 1149×16.7 |  | m 10px 0px 2px 0px | 500 11.5px/16.68 text-3 ls 0.23px |  |  |  |
| `ul.db-prop-list` | 328.2×542 | flex column gap:2px minw:auto minh:auto list:none |  | 400 13.5px/19.58 text |  |  | fg text |
| `ul.db-prop-list` | 1149×62 | flex column gap:2px list:none |  | 400 13.5px/19.58 text |  |  |  |
| `button.db-prop-grip.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/19.58 text-2 ta:center cur:grab |  |  | fg text-2 |
| `button.db-prop-grip.icon-button.tiny` | 22×22 | grid ai:center cols:22px shrink:0 minw:auto minh:auto | r 4px | 400 13.5px/19.58 text ta:center cur:grab | bg press |  | fg text; bg press |
| `span.db-prop-name` | 223.4×19.6 | grow:1 basis:0% minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `form.db-rule` | 328.2×28 | flex ai:center gap:6px minw:auto minh:auto |  | 400 13.5px/19.58 text |  |  | fg text |
| `label.field-inline` | 498×28 | flex ai:center gap:8px minw:auto minh:auto | m 8px 0px 0px 0px | 400 12.5px/18.13 text-2 cur:default |  |  | fg text-2 |
| `textarea.db-formula.small.text-input[aria-invalid=false]` | 498×56.4 | ov:auto minw:auto minh:auto | p 0px 8px 0px 8px; b 1px solid line-strong; r 6px | 400 12.5px/18.13 text-2 JetBrains Mono Variable ws:pre-wrap cur:text | bg rgb(255, 255, 255) |  | fg text-2; bc line-strong; bg rgb(35, 35, 35) |
| `div.db-panel.floating-layer.panel-popover.popover.relation-picker[role=dialog]` | 240×148.4 | flex fixed t:484.44px r:555.5px b:267.19px l:604.5px column gap:8px ov:auto z:60 minw:240px maxw:520px maxh:560px | p 10px; b 1px solid line; r 8px | 400 13.5px/19.58 text | bg rgb(255, 255, 255); sh rgba(30, 25, 20, 0.06) 0px 1px 2px 0px, rgba(30, 25, 20, 0.1) 0px 10px 28px 0px |  | fg text; bc line; bg rgb(40, 40, 40); sh rgba(0, 0, 0, 0.3) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 12px 32px 0px |
| `button.is-on.switch[role=switch][aria-checked=true]` | 36×20 | relative t:0px r:0px b:0px l:0px shrink:0 minw:auto minh:auto | r 999px | 400 12.5px/18.13 text-2 ta:center cur:pointer | bg accent; tr background 0.15s cubic-bezier(0.2, 0, 0, 1) |  | fg text-2; bg accent |

| element | state | changes (light) | dark |
|---|---|---|---|
| `button.icon-button.tiny` | hover | background-position ∅; color ∅; background-color press | color ∅; caret-color ∅; bg press |
| `button.icon-button.tiny` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.link-button` | hover | — |  |
| `button.link-button` | focus-visible | border-radius 4px; outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |
| `button.icon-button.tiny` | hover | background-position ∅; color ∅; background-color press | color ∅; caret-color ∅; bg press |
| `button.icon-button.tiny` | focus-visible | outline-width 2px; outline-style solid; outline-color rgba(107, 92, 240, 0.5); outline-offset 1px | outline-color rgba(157, 144, 255, 0.6) |

<!-- generated:end 3.20 -->

### 3.21 Property values, chips, option pickers

`span.chip.color-<c>` (pill 4 px, 12.5 px/19.4 500); `button.prop-select` (clickable cell wrapper), `prop-text`, `prop-empty`, `prop-url`, `prop-date-text`, `input.prop-checkbox` (accent checkbox, pop transition), progress `span.prop-progress > prop-progress-track + prop-progress-fill + prop-progress-label`, computed `prop-computed`, `prop-error`, relation `span.relation-chip[.is-missing|.is-ambiguous]`, button `button.button.prop-button`; pickers `div.option-picker` / `relation-picker` with `ul.option-list > li > button.option-row` (`option-check`, `is-on`).

<!-- generated:begin 3.21 -->
```
div.floating-layer.option-picker.panel-popover.popover[role=dialog]
  input.small.text-input
  ul.option-list[role=listbox]
    li
      button.option-row[role=option][aria-selected=false]
        span.chip.color-gray  "Backlog"  ×10
```

| selector | size | layout | box | text | paint · motion | pseudo | dark |
|---|---|---|---|---|---|---|---|
| `input.prop-input` | 544×32 | inline-block ov:clip | p 0px 8px 0px 8px | 400 13.5px/19.58 text cur:text |  |  | fg text |
| `input.prop-input` | 179×32 | inline-block ov:clip | p 0px 8px 0px 8px; r 4px | 400 13.5px/19.58 text cur:text | bg rgb(255, 255, 255); ol 2px solid rgba(107, 92, 240, 0.5) off -2px |  | fg text; bg rgb(35, 35, 35); olc rgba(157, 144, 255, 0.6) |
| `button.prop-select` | 570×32 | flex wrap ai:center gap:4px minh:32px | p 4px 8px 4px 8px | 400 13.5px/19.58 text ta:left cur:pointer |  |  | fg text |
| `button.prop-select` | 179×32 | flex wrap ai:center gap:4px minh:32px | p 4px 8px 4px 8px | 400 13.5px/19.58 text cur:pointer |  |  |  |
| `span.prop-empty` | 40.5×19.6 | minw:auto minh:auto |  | 400 13.5px/19.58 rgba(0, 0, 0, 0) |  |  |  |
| `span.prop-empty` | 40.5×22.7 | minw:auto minh:auto |  | 400 13.5px/22.68 rgba(0, 0, 0, 0) |  |  |  |
| `input.prop-input` | 570×32 | inline-block ov:clip | p 0px 8px 0px 8px | 400 13.5px/19.58 text cur:default |  |  | fg text |
| `input.prop-input` | 179×32 | inline-block ov:clip | p 0px 8px 0px 8px; r 4px | 400 13.5px/19.58 text cur:default | bg rgb(255, 255, 255); ol 2px solid rgba(107, 92, 240, 0.5) off -2px |  | fg text; bg rgb(35, 35, 35); olc rgba(157, 144, 255, 0.6) |
| `input.prop-input` | 72×32 | shrink:0 ov:clip minw:auto minh:auto | p 0px 8px 0px 8px | 400 13.5px/19.58 text cur:text |  |  |  |
| `span.prop-progress-edit` | 570×32 | flex ai:center |  | 400 13.5px/19.58 text |  |  | fg text |
| `input.prop-checkbox` | 16×16 | grid ai:center | b 1px solid line-strong; r 4px | 400 13.5px/19.58 text cur:pointer | bg rgb(255, 255, 255); accent accent; tr background, border-color 0.1s, 0.1s cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.2, 0, 0, 1) d0s, 0s |  | fg text; bc line-strong; bg rgb(35, 35, 35); accent-color accent |
| `input.prop-checkbox` | 16×16 | grid ai:center cols:14px | b 1px solid accent; r 4px | 400 13.5px/19.58 text cur:pointer | bg accent; accent accent; tr background, border-color 0.1s, 0.1s cubic-bezier(0.2, 0, 0, 1), cubic-bezier(0.2, 0, 0, 1) d0s, 0s | ::after{content ""; display:block; bb 2px solid rgb(255, 255, 255); bl 2px solid rgb(255, 255, 255); tf matrix(0.71, -0.71, 0.71, 0.71, 0, -1)} | fg text; bc accent; bg accent; accent-color accent; after:bc text | text | rgb(255, 255, 255) | rgb(255, 255, 255); after:accent-color accent |
| `span.prop-url` | 570×32 | flex ai:center |  | 400 13.5px/19.58 text |  |  | fg text |
| `input.prop-input[type=url]` | 570×32 | ov:clip minw:auto minh:auto | p 0px 8px 0px 8px | 400 13.5px/19.58 text cur:text |  |  | fg text |
| `input.prop-input[type=url]` | 157×32 | ov:clip minw:auto minh:auto | p 0px 8px 0px 8px; r 4px | 400 13.5px/19.58 text cur:text | bg rgb(255, 255, 255); ol 2px solid rgba(107, 92, 240, 0.5) off -2px |  | fg text; bg rgb(35, 35, 35); olc rgba(157, 144, 255, 0.6) |
| `span.prop-computed` | 23.9×34 | inline-flex ai:center minh:34px | p 0px 8px 0px 8px | 400 13.5px/19.58 text-2 |  |  | fg text-2 |
| `span.prop-computed` | 21.1×34 | inline-flex ai:center minh:34px | p 0px 8px 0px 8px | 400 13.5px/22.68 text-2 |  |  |  |
| `span.prop-text` | 7.9×18.1 | minw:auto minh:auto |  | 400 12.5px/18.13 text-2 |  |  | fg text-2 |
| `span.prop-text` | 5.1×21 | minw:auto minh:auto |  | 400 12.5px/21 text-2 |  |  | fg text-2; border-collapse ∅; border-spacing ∅ |
| `button.button.prop-button.small` | 55.4×26 | inline-flex ai:center jc:center gap:6px ov:hidden maxw:100% | p 0px 9px 0px 9px; m 4px 6px 4px 6px; b 1px solid line-strong; r 6px | 500 12.5px/18.13 text ta:center ws:nowrap to:ellipsis cur:pointer | bg rgb(255, 255, 255) |  | fg text; bc line-strong; bg rgb(35, 35, 35) |
| `button.button.prop-button.small` | 55.4×26 | inline-flex ai:center jc:center gap:6px ov:hidden maxw:100% | p 0px 9px 0px 9px; b 1px solid line-strong; r 6px | 500 12.5px/21 text ta:center ws:nowrap to:ellipsis cur:pointer | bg rgb(255, 255, 255) |  |  |
| `span.chip.color-brown` | 64.4×21.4 | flex ai:center ov:hidden minw:auto maxw:100% minh:auto | p 1px 8px 1px 8px; r 5px | 500 12.5px/19.38 rgb(255, 255, 255) ws:nowrap to:ellipsis | bg rgb(162, 114, 79) |  | bg rgb(140, 97, 66) |
| `span.chip.color-green` | 71.9×21.4 | flex ai:center ov:hidden minw:auto maxw:100% minh:auto | p 1px 8px 1px 8px; r 5px | 500 12.5px/19.38 rgb(255, 255, 255) ws:nowrap to:ellipsis | bg rgb(34, 165, 101) |  | bg rgb(31, 146, 89) |
| `button.prop-date-text` | 570×34 | inline-block minh:34px | p 0px 8px 0px 8px | 400 13.5px/19.58 text ta:left cur:pointer |  |  | fg text |
| `button.prop-date-text` | 179×34 | inline-block minh:34px | p 0px 8px 0px 8px | 400 13.5px/19.58 text cur:pointer |  |  |  |
| `span.prop-progress` | 498×16.7 | flex ai:center gap:8px minw:80px minh:auto | p 0px 8px 0px 8px | 400 13.5px/19.58 text |  |  | fg text |

<!-- generated:end 3.21 -->

## 4. Variants measured

Each is a diff against the baseline in `variants.json` (key `<id>:light|dark`), with the changed elements, values and boxes. Summary of what changes:

- **Accents** (7 × 2 themes): only the roles of 1.2 change; no layout box changes.
- **Colorful off** (2 themes): 1.3.
- **Fonts** (`font-serif`, `font-mono`; the Korean line renders in RIDI Batang under serif): base size, line-height, heading scale, title weight, letter-spacing (1.4); boxes of all text blocks follow.
- **Widths** (`width-wide`, `width-full`): `.tiptap` and everything in it 1080 / 1165 px, TOC panel position, no other rule.
- **Reading mode**: 2.1.
- **Viewport 900 / 390 / touch 390 / print / reduced motion**: 2 and 2.1.
- **iPhone formatting toolbar:** Keep all 16 format buttons reachable within the viewport, wrapping rather than shrinking their 44 × 44 pt hit targets. The block handle also measures 44 × 44 pt. Desktop geometry is unchanged.

## 5. Not reached

<!-- generated:begin not-reached -->
Coverage of `hooks.json`: classes 369/378, values of computed classes 141/149, attributes 72/75, library classes 23/24. Not observed, and what the sources say they are for:

- `.block-drop-line` (block-touch-drag): touch drag line: created by src/touch/blockTouch.ts only after a 500 ms press on the handle with a finger; the headless touch pass did not lift the block in the full run (a separate probe did, see unreached.json)
- `.block-ghost` (block-touch-drag): touch drag ghost: same as block-drop-line
- `.db-progress` (database-cards): card task progress reads state.docs, which host/mirror.ts always sets to {}: no source path fills it, so Basa never draws it
- `.db-progress-bar` (database-cards): same as db-progress
- `.db-progress-label` (database-cards): same as db-progress
- `.emoji-img` (emoji): Emoji.tsx draws an img only when the virtual emoji module lists an image; vite.config.ts ships none, so the span.emoji-text path is always taken
- `.is-dense` (toc-panel): toc-rail gets it above 24 headings; the closed rail of such a page was not snapshotted in the full run
- `.select-empty` (select): shown when a Select search matches nothing; the typing step timed out in the run
- `.select-footer` (select): Select renders it only when a caller passes `footer`; no caller does
- `checked`: JSX property of a checkbox, not a DOM attribute: the state is the :checked pseudo-class
- `data-hidden-prop-id`: attribute of the hidden-properties list of the properties panel, shown only when properties are hidden in a view that lists them in the panel; not snapshotted
- `data-meta`: carried by the callout node parse/render for a callout metadata string; no fixture produced one
- `prosemirror-dropcursor-inline`: drawn when selected text is dragged inside a paragraph; headless Chromium would not start a native text drag
- `.icon-kind-daily` (value of `icon-kind-{kind}`): icon of a page without an emoji: only the plain page kind appeared in the tables snapshotted
- `.icon-kind-journal` (value of `icon-kind-{kind}`): icon of a page without an emoji: only the plain page kind appeared in the tables snapshotted
- `.icon-kind-database` (value of `icon-kind-{kind}`): icon of a page without an emoji: only the plain page kind appeared in the tables snapshotted
- `.icon-kind-canvas` (value of `icon-kind-{kind}`): icon of a page without an emoji: only the plain page kind appeared in the tables snapshotted
- `.icon-kind-templates` (value of `icon-kind-{kind}`): icon of a page without an emoji: only the plain page kind appeared in the tables snapshotted
- `.level-4` (value of `level-{heading.level}`): TableOfContents panel items for headings of level 4 to 6 were not in the page snapshotted open
- `.level-5` (value of `level-{heading.level}`): same as level-4
- `.level-6` (value of `level-{heading.level}`): same as level-4
<!-- generated:end not-reached -->

- States with no DOM at all: native dialogs (icon pick for callouts, formula editor, confirm), the toast, the iPhone format bar, `spellcheck` underlines, the native `<select>` list of code languages and date inputs (platform widgets), the system edit menu on touch.
- `.view[aria-busy]` (shell before the first page) was seen only in the first harness frame; its look is the empty `div.view` on `surface-page`.
- Measurement noise: the page title textarea measures 48 px high after fonts settle and 50 px in a cold first frame; the pass warms every font first.
- Quirks worth a decision, not copied blindly: board column fills and callout tones carry fixed alphas in both themes; `scrollbar-width: thin` is on every element; `Grey` is the label of the colour `gray` in menus.

## 6. Evidence index

`meta.json` (run, fonts table `@F<n>` for long stacks), `tokens.json` (root reads per theme/accent/variant), `elements-light.json` (every element key × distinct style, with `refs` to scenes), `elements-dark.json` (diff of each light entry + extras), `states.json` (hover, focus, focus-visible, active diffs; `matches` says whether the pseudo-class was really applied), `outlines.json` (DOM trees), `pseudo.json` (`::selection`, placeholder, scrollbar), `variants.json`, `unreached.json`, `hooks-seen.json`.
