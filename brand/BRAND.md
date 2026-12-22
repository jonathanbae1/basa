# Basa Brand Guidelines

This document defines Basa's visual identity and the design rules that govern the desktop app, editor, CLI, documentation, and web surfaces.

---

## 1. The Mark — Basalt Plinth

The Basa mark is a three-tier architectural monolith on a `100 × 100` unit grid:

- **Top capstone (`26u`):** `45°` top-left chamfer (`20u` cut), warm bone on dark or basalt ink on light.
- **Middle beam (`16u`):** `45°` top-left chamfer (`13u` cut), matching the top capstone.
- **Foundation base (`26u`):** `45°` top-left chamfer (`18u` cut) counter-balanced by a `45°` bottom-right chamfer (`18u` cut), in **Mineral Sage**.
- **Channels:** uniform `7u` horizontal negative-space gaps between tiers; optical bounding box `68u × 82u` (`x: 16..84`, `y: 9..91`).

### Construction & Usage Rules
- **Pure 2D only:** never add 3D extrusion, bevel lighting, drop shadows on the slabs, glossy sheen, or gradients.
- **App icon tile:** flat Basalt `#121517` squircle with `14%` inner padding (`11%` for `≤ 32px` flat icons) and a `1px`-equivalent `#FFFFFF` hairline rim at `12%` opacity.
- **Clearspace:** maintain at least `25%` of the mark's width on all sides.
- **Minimum sizes:** `16 × 16 px` for favicons and menu-bar glyphs (use `brand/mark-flat.svg` or `brand/favicon.svg`); `20 × 20 px` for inline UI lockups.
- **1-color usage:** render all three slabs in a single flat ink (`#15181A` on light, `#F3F1EB` on dark) when color is unavailable (CLI, monochrome menu bar, print).

---

## 2. Color System — Basalt & Mineral Sage

Neutrals carry **95%** of the interface. Mineral Sage is reserved for primary actions, active navigation/selection states, focus rings, and live sync indicators — never decorative backgrounds.

### Core Brand Tokens

| Token | Light Mode | Dark Mode | Role |
|---|---|---|---|
| `bg.canvas` | `#F4F2EC` | `#121517` | Primary app canvas / document surface |
| `bg.surface` | `#EBE8E0` | `#191D20` | Sidebar, secondary panels, subtle cards |
| `bg.elevated` | `#FFFFFF` | `#202529` | Popovers, command palette, menus |
| `border.subtle` | `rgba(21, 24, 26, 0.09)` | `rgba(243, 241, 235, 0.10)` | Panel dividers, card outlines, hairline rims |
| `border.strong` | `rgba(21, 24, 26, 0.18)` | `rgba(243, 241, 235, 0.20)` | Focused inputs, active table headers |
| `fg.primary` | `#15181A` | `#F3F1EB` | Headings, body copy, primary icons |
| `fg.secondary` | `#555C63` | `#9CA4AC` | Metadata, timestamps, secondary labels |
| `fg.muted` | `#838B92` | `#697178` | Placeholders, disabled controls |
| `accent.primary` | `#3A7E5D` | `#4F9A75` | Primary buttons, active indicators, live sync, links |
| `accent.hover` | `#316B4E` | `#5EAF86` | Hover state for primary accent |
| `accent.subtle` | `rgba(58, 126, 93, 0.12)` | `rgba(79, 154, 117, 0.16)` | Active sidebar row tint, inline tags, selection |

### Semantic Status Tokens
- **Success / Synced:** Mineral Sage (`#3A7E5D` light / `#4F9A75` dark)
- **Warning / Conflict:** Ochre (`#B87D20` light / `#D89D3C` dark)
- **Danger / Destructive:** Terracotta (`#C44D25` light / `#E0643C` dark)

---

## 3. Typography

- **Wordmark:** lowercase `basa` set in **Inter SemiBold**, `-0.032em` tracking, optically centered to the mark's vertical midpoint (`brand/wordmark-light.svg`, `brand/wordmark-dark.svg`).
- **UI & Headings:** `Inter` (`Regular`, `Medium`, `SemiBold`, `Bold`), tight heading tracking (`-0.02em` to `-0.03em`).
- **Code, Paths, Frontmatter & Metadata:** `JetBrains Mono` (`Regular`), tabular numerals (`font-variant-numeric: tabular-nums`) for database counts, dates, and sync status.
- **Korean & CJK:** `Pretendard` for UI, `RIDIBatang` optional for editorial reading mode, `D2Coding` for monospace fallback.

---

## 4. UI Geometry & Surface Language

The mark's architectural precision directly sets the UI rules:

- **Corner radii:** crisp and restrained — `4px` for small controls/tags/inputs, `6px` for sidebar rows and buttons, `8px` for cards and popovers, `10px` for modals. Avoid pill-heavy or overly bubbly containers.
- **Elevation:** prefer `1px` hairline borders (`border.subtle`) and tonal surface shifts (`bg.canvas` vs `bg.surface`) over heavy drop shadows. Reserve soft shadows strictly for floating popovers and command palettes.
- **Spacing:** `4px` base grid (`8 / 12 / 16 / 24 / 32px`). Generous breathing room around writing surfaces; compact, aligned density in sidebars and database tables.
- **Motion:** fast, linear-to-crisp ease-out (`120–160ms`), zero bounce or spring overshoot.

### Pixel artwork

basa.fyi and the apps share one kind of artwork: a grid of cells, each a solid square pixel or one of the characters `· : - = + #`.

- **Where:** the recording waveform, the player of an audio file in a page, the welcome screen, empty screens (Meetings, Inbox, History, Trash, Tags, Graph), the Mac installer window, and the site's hero and footer. Never behind text, in lists, or as a background of a working screen.
- **Colors:** `fg.primary` and `accent.primary` for solid pixels, `fg.secondary` at reduced opacity for the characters around them.
- **Motion:** it moves only with something real, such as sound, a pointer or scrolling. It is still otherwise, and with reduced motion.

---

## 5. Assets

All vector and raster assets are generated deterministically from `brand/build.py`:

```bash
python3 brand/build.py
```

| File | Purpose |
|---|---|
| `brand/mark.svg`, `brand/mark-flat.svg` | Standard and small-size (`≤ 32px`) vector tiles |
| `brand/wordmark-light.svg`, `brand/wordmark-dark.svg` | Horizontal lockups for light and dark surfaces |
| `brand/favicon.svg`, `brand/favicon-32.png` | Web favicons |
| `brand/icon-mac.png`, `brand/apple-touch-icon.png` | macOS master (`1024px`) and iOS touch icon (`180px`) |
| `brand/banner.png`, `brand/social-preview.png` | README banner (`1600×500`) and GitHub social card (`1280×640`) |
| `brand/AppIcon.appiconset/` | macOS and iOS app icon bundle |
