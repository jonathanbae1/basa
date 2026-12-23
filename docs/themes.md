# Colour themes

A colour theme is a full palette for the editor and the Mac shell: one JSON file that sets the colours of the page, its text,
tags, code and callouts, and of the window around it (background, sidebar, text, secondary text, accent, selection and
separators). It sits beside the choices Settings > Appearance already had: Appearance (System, Light, Dark) and Accent color.
**Default** is no theme; it keeps those choices exactly as they were.

A theme is an app setting. It is chosen once for the Mac, not per workspace, and nothing of it is written to a workspace, a page or a
database. A theme sets the appearance it was made for (`light` or `dark`): while one is chosen, Settings shows Appearance and Accent
color as set by the theme.

## How a theme reaches the editor

The editor's preferences are kept per workspace (`basa.preferences.<vault>`), but the theme is one for every workspace. The shell therefore
does not put it in that object. It adds `colorTheme` to the *host status* of the editor's preferences, beside `notificationsAllowed`
and `deviceId`: the reply to `preferences` `get`, and every `preferencesChanged` (spec/BRIDGE.md). Choosing a theme sends every open
page a `preferencesChanged`, so the editors switch at once and no page reloads. The editor sets the theme's `appearance` as
`data-theme` on the root element and every token as a custom property `--<name>` on it. Inline properties beat the rules of
`tokens.css`, so the file stays the one place where the default look is declared and a theme only replaces its values. A theme that
is replaced, or `null`, takes all of its properties away.

The desktop shell reads the same file: the window and the page are `surface-page`, text is
`text`, `text-2` and `text-3`, the accent is `accent`, the selection is the accent at the strength `--accent-select` has (18% on a
light theme, 28% on a dark one), separators are `line`, the sidebar is `shell.sidebar`. The shell also takes the appearance from the
theme, so system controls, scroll bars and menus match.

## The file

```json
{
  "format": 1,
  "id": "my-theme",
  "name": "My Theme",
  "appearance": "dark",
  "origin": {
    "name": "My Palette",
    "url": "https://example.org/my-palette",
    "license": "MIT",
    "copyright": "Copyright (c) 2026 Me"
  },
  "shell": { "sidebar": "#181825" },
  "tokens": {
    "surface-page": "#1e1e2e",
    "...": "every token of the table below"
  }
}
```

| Field | Required | Meaning |
|---|---|---|
| `format` | yes | `1`. A file with another number is refused. |
| `id` | yes | Lowercase letters, digits and hyphens, at most 64. A bundled file is named `<id>.json`. An imported theme cannot take the id of a bundled one; the same id imported again replaces the earlier import. |
| `name` | yes | What Settings shows. |
| `appearance` | yes | `light` or `dark`: the appearance the theme was made for. It decides `data-theme` and so the percentages of the accent mixes in `tokens.css`. |
| `origin` | for a theme that ships with Basa | `name`, `url`, `license` and `copyright`, all text. The licence is listed in `NOTICE`. Optional on a theme you write for yourself. |
| `shell.sidebar` | yes | Desktop sidebar background. |
| `shell.toolbar` | no | Window toolbar background. Defaults to the page colour. |
| `shell.panel` | no | Desktop panels and Home cards. Defaults to the sidebar colour. |
| `shell.sidebar-selection` | no | Selected navigation row, with `text` for the label. |
| `shell.primary-action` | no | Home creation buttons, with `on-fill` text. |
| `shell.secondary-action` | no | Home meeting button and pending note badge, with `text`. |
| `shell.chart-current`, `shell.chart-recent`, `shell.chart-upcoming` | no | Today and previous days in the activity chart, and upcoming tasks in Task balance. |
| `tokens` | yes | Exactly the tokens below: none missing, none unknown. |

Every colour is `#rgb`, `#rrggbb` or `#rrggbbaa` (the last for the washes that are see-through on purpose). `shadow-popover` is the one
value that is not a colour: a CSS `box-shadow`, with letters, digits, spaces, commas, parentheses, `.` and `%` only.

### Tokens

Each token is the variable of the same name in `editor/src/app/styles/tokens.css`, without the `--`. A test (`colorTheme.test.ts`)
checks that a file sets only variables that file declares, and that it sets every one the dark theme replaces; `ThemeTests` checks
that every bundled file has exactly this list. The variables that follow from these (`--accent-soft`, `--accent-select`,
`--accent-line`, `--focus-ring`, the board column fills `--c-*-column`) are mixed from them in CSS, so they follow a theme without
being part of it.

| Token | What it colours |
|---|---|
| `surface-page` | The page and the window |
| `surface-raised` | Menus, popovers, the floating bars |
| `surface-control` | Inputs and buttons |
| `surface-code` | Code blocks, inline code |
| `hover`, `press` | A hovered and a pressed row or button; alpha colours of the text colour |
| `text`, `text-2`, `text-3` | Body text; secondary text (properties, dates, captions); tertiary text (placeholders, hints) |
| `line`, `line-strong` | Hairlines and stronger borders |
| `on-fill` | Text and ticks on an accent fill |
| `danger` | Error text and destructive actions |
| `tone-note`, `tone-tip`, `tone-warning`, `tone-danger` | The four callouts |
| `accent`, `accent-ink` | The accent (fills, caret, focus) and its readable form (links, headings) |
| `c-<name>-text`, `-mark`, `-chip`, `-chip-text` | For each of `gray brown orange yellow green blue purple pink red`: coloured text, a text highlight (alpha), the fill of a tag or select option, and the text on that fill |
| `hl-comment`, `hl-keyword`, `hl-string`, `hl-function`, `hl-params` | Code highlighting |
| `find-match` | A find match in the text (alpha) |
| `shadow-popover` | The shadow of menus and popovers |

## The contrast rule

Text must be readable on every theme. Ratios are WCAG 2 contrast ratios of opaque colours (`(L1 + 0.05) / (L2 + 0.05)`).

| Text | On | At least |
|---|---|---|
| `text`, `text-2` | `surface-page`, `surface-raised`, `surface-control`, `surface-code` and `shell.sidebar` | 4.5:1 |
| `text-3` | the same five | 3:1 (placeholders and hints) |
| `accent-ink`, `danger`, `c-<name>-text` | `surface-page` | 4.5:1 |
| `hl-*` | `surface-code` | 4.5:1 |
| `on-fill` | `accent` | 4.5:1 |
| `c-<name>-chip-text` | `c-<name>-chip` | 4.5:1 |

A theme that ships with Basa passes all of it: `ThemeTests.testEveryBundledFileParsesCoversEveryTokenAndPassesTheContrastRule`
measures every pair. An imported theme that falls short is still imported, and Settings says where it falls short. A bundled
theme is made from the project's published palette; a colour that fails moves in lightness only (lighter on a dark theme, darker on a
light one), keeping its hue and saturation, in steps of 0.25%, until it passes. The colours that moved are in the tables at the end.

## Contributing a theme

1. Copy a bundled file from `resources/Themes/` to `<your-id>.json` and change `id`, `name`, `appearance`, `origin`, `shell`
   and every token. Start from a theme of the same appearance.
2. A palette from a project goes in `scripts/themes/build_themes.py` instead of being written by hand: add its published colours and
   the roles (page, sidebar, text, accent and the nine named colours), run `python3 scripts/themes/build_themes.py`, and the script
   writes the file, derives the tokens a palette does not publish (brown, the washes, chip text, code colours), moves the colours
   that fail the contrast rule and rewrites the tables below. `--check` exits 1 when a file or a table is out of date.
3. A palette from a project needs a licence that lets Basa use its colours: add its name, licence and copyright line to `NOTICE`
   and say where you read the licence in the pull request. Do not add a theme whose licence forbids redistribution or has none.
4. Run `cd editor && npx vitest run src/host/colorTheme.test.ts` to check the bundled themes.
5. Open a pull request with a screenshot of a page and of Home in the theme.

To use a theme of your own without a pull request, import it in Settings > Appearance > Import a theme. It is kept in the app's
settings on that Mac and never in a workspace.

## What ships

The **Seasons** group contains two original Basa light themes. **Banana Smoothie** pairs butter-yellow navigation and cream paper with olive
charts and raspberry buttons. **Seoul Blossom** has a pink sidebar and toolbar, peach paper, and mint, rose and
apricot charts. Select either in **Settings → Appearance → Color theme**. Choose **Default** to return to your previous colours.

Every licence below was read from the project's own repository; all seven allow this use, so none was left out. The text of the MIT
License and each copyright line are in `NOTICE`.

| Themes | Project | Licence |
|---|---|---|
| Catppuccin Latte, Frappé, Macchiato, Mocha | catppuccin/catppuccin | MIT |
| Nord | nordtheme/nord | MIT |
| Rosé Pine, Moon, Dawn | rose-pine/rose-pine-theme | MIT |
| Gruvbox Light, Dark | morhetz/gruvbox (MIT/X11 in its README; the licence file is in gruvbox-community/gruvbox) | MIT |
| Tokyo Night, Storm, Light | tokyo-night/tokyo-night-vscode-theme | MIT |
| Dracula, Dracula Alucard | dracula/dracula-theme | MIT |
| Solarized Light, Dark | altercation/solarized | MIT |

## Colours that were adjusted

Generated by `scripts/themes/build_themes.py`; do not edit by hand. The first table lists every colour of a project's palette (or the
text and accent roles chosen from it) that moved, with the contrast before and after, measured on the worst of the surfaces it is read
on. The second lists the colours the script derives from a named colour (the text of a tag, the fill of a chip, the colours of code),
which move the same way, with the ratios on the page or the code background.

<!-- adjustments:start -->
| Theme | Token | Before | After | Contrast before | Contrast after |
|---|---|---|---|---|---|
| Catppuccin Frappé | `text-3` | `#838ba7` | `#8991ab` | 2.80:1 | 3.02:1 |
| Nord | `danger` | `#bf616a` | `#cf888f` | 3.05:1 | 4.50:1 |
| Rosé Pine | `text-3` | `#6e6a86` | `#706c88` | 2.94:1 | 3.03:1 |
| Rosé Pine Moon | `text-2` | `#908caa` | `#a29fb8` | 3.61:1 | 4.54:1 |
| Rosé Pine Moon | `text-3` | `#6e6a86` | `#837f9a` | 2.25:1 | 3.03:1 |
| Rosé Pine Dawn | `text-2` | `#797593` | `#6a6683` | 3.67:1 | 4.56:1 |
| Rosé Pine Dawn | `text-3` | `#9893a5` | `#898498` | 2.48:1 | 3.01:1 |
| Rosé Pine Dawn | `accent-ink` | `#907aa9` | `#7f659b` | 3.47:1 | 4.54:1 |
| Rosé Pine Dawn | `danger` | `#b4637a` | `#ad546e` | 3.84:1 | 4.50:1 |
| Gruvbox Dark | `danger` | `#fb4934` | `#fb533f` | 4.29:1 | 4.50:1 |
| Dracula | `text-3` | `#6272a4` | `#7785b0` | 2.34:1 | 3.03:1 |
| Dracula Alucard | `text-3` | `#9f9a83` | `#918b71` | 2.50:1 | 3.02:1 |
| Solarized Light | `text` | `#657b83` | `#586b72` | 3.64:1 | 4.56:1 |
| Solarized Light | `text-2` | `#93a1a1` | `#5d6b6b` | 2.18:1 | 4.53:1 |
| Solarized Light | `text-3` | `#93a1a1` | `#768888` | 2.18:1 | 3.03:1 |
| Solarized Light | `accent-ink` | `#268bd2` | `#2076b3` | 3.41:1 | 4.52:1 |
| Solarized Light | `danger` | `#dc322f` | `#da2825` | 4.29:1 | 4.52:1 |
| Solarized Dark | `text` | `#839496` | `#8b9b9d` | 4.11:1 | 4.50:1 |
| Solarized Dark | `text-2` | `#657b83` | `#879ca3` | 2.92:1 | 4.53:1 |
| Solarized Dark | `text-3` | `#586e75` | `#657e86` | 2.42:1 | 3.02:1 |
| Solarized Dark | `accent-ink` | `#268bd2` | `#2f93d9` | 4.08:1 | 4.50:1 |
| Solarized Dark | `danger` | `#dc322f` | `#e56562` | 3.25:1 | 4.55:1 |

| Theme | Derived colours that moved (contrast before to after) |
|---|---|
| Catppuccin Latte | `c-gray-chip` 3.20 to 4.53, `c-gray-text` 2.83 to 4.51, `c-brown-chip` 3.34 to 4.51, `c-brown-text` 2.95 to 4.52, `c-orange-chip` 2.98 to 4.51, `c-orange-text` 2.64 to 4.57, `c-yellow-chip` 3.05 to 4.51, `c-yellow-text` 2.31 to 4.56, `c-green-chip` 3.34 to 4.52, `c-green-text` 2.96 to 4.54, `c-blue-text` 4.34 to 4.52, `c-pink-chip` 3.02 to 4.54, `c-pink-text` 2.34 to 4.50, `hl-comment` 3.25 to 4.52, `hl-keyword` 4.45 to 4.52, `hl-string` 2.75 to 4.50, `hl-function` 4.04 to 4.52, `hl-params` 2.45 to 4.52 |
| Catppuccin Frappé | `c-gray-chip` 3.65 to 4.51, `c-gray-text` 3.65 to 4.51 |
| Catppuccin Macchiato | `c-gray-chip` 4.14 to 4.53, `c-gray-text` 4.14 to 4.53 |
| Catppuccin Mocha | `c-gray-chip` 4.44 to 4.56, `c-gray-text` 4.44 to 4.56 |
| Nord | `c-gray-text` 1.69 to 4.53, `c-brown-chip` 3.55 to 4.53, `c-brown-text` 2.89 to 4.54, `c-orange-chip` 4.39 to 4.52, `c-orange-text` 4.39 to 4.52, `c-purple-chip` 4.41 to 4.52, `c-purple-text` 4.41 to 4.52, `c-pink-chip` 3.66 to 4.51, `c-pink-text` 3.66 to 4.51, `c-red-chip` 3.36 to 4.52, `c-red-text` 3.05 to 4.50, `hl-comment` 4.41 to 4.53 |
| Rosé Pine | `c-gray-chip` 3.91 to 4.55, `c-gray-text` 3.42 to 4.52, `c-blue-chip` 3.96 to 4.55, `c-blue-text` 3.38 to 4.54, `hl-keyword` 3.16 to 4.51 |
| Rosé Pine Moon | `c-gray-chip` 3.91 to 4.55, `c-gray-text` 3.03 to 4.51, `c-blue-chip` 4.29 to 4.51, `c-blue-text` 4.29 to 4.51, `hl-comment` 4.46 to 4.52, `hl-keyword` 3.94 to 4.52 |
| Rosé Pine Dawn | `c-gray-chip` 3.19 to 4.52, `c-gray-text` 2.73 to 4.53, `c-brown-chip` 3.10 to 4.52, `c-brown-text` 2.81 to 4.51, `c-orange-chip` 3.11 to 4.52, `c-orange-text` 2.80 to 4.50, `c-yellow-chip` 4.24 to 4.50, `c-yellow-text` 2.05 to 4.55, `c-green-chip` 3.42 to 4.54, `c-green-text` 3.14 to 4.51, `c-purple-chip` 3.79 to 4.53, `c-purple-text` 3.47 to 4.54, `c-pink-chip` 3.34 to 4.51, `c-pink-text` 2.60 to 4.53, `c-red-chip` 4.19 to 4.51, `c-red-text` 3.84 to 4.50, `hl-comment` 3.79 to 4.51, `hl-string` 1.93 to 4.53, `hl-function` 3.27 to 4.56, `hl-params` 2.45 to 4.52 |
| Gruvbox Light | `c-gray-text` 4.29 to 4.54, `c-yellow-chip` 3.77 to 4.54, `c-yellow-text` 3.33 to 4.50, `c-green-text` 4.29 to 4.55, `hl-comment` 2.92 to 4.51, `hl-string` 3.87 to 4.53, `hl-function` 3.00 to 4.55, `hl-params` 3.97 to 4.54 |
| Gruvbox Dark | `c-gray-chip` 4.02 to 4.51, `c-gray-text` 4.02 to 4.51, `c-red-chip` 4.29 to 4.50, `c-red-text` 4.29 to 4.50, `hl-comment` 3.58 to 4.55, `hl-keyword` 3.82 to 4.51 |
| Tokyo Night | `c-gray-chip` 3.83 to 4.56, `c-gray-text` 2.76 to 4.55, `hl-comment` 2.91 to 4.54 |
| Tokyo Night Storm | `c-gray-chip` 3.83 to 4.56, `c-gray-text` 2.35 to 4.53, `c-brown-chip` 4.42 to 4.51, `c-brown-text` 4.42 to 4.51, `c-purple-chip` 4.38 to 4.52, `c-purple-text` 4.38 to 4.52, `hl-comment` 2.51 to 4.55 |
| Tokyo Night Light | `c-gray-text` 3.86 to 4.54, `hl-comment` 3.54 to 4.57, `hl-params` 4.49 to 4.55 |
| Dracula | `c-gray-chip` 4.41 to 4.54, `c-gray-text` 3.03 to 4.50, `hl-comment` 3.36 to 4.51 |
| Dracula Alucard | `hl-string` 4.39 to 4.52 |
| Solarized Light | `c-gray-chip` 2.67 to 4.55, `c-gray-text` 2.48 to 4.52, `c-brown-chip` 3.87 to 4.52, `c-brown-text` 3.58 to 4.56, `c-orange-text` 4.27 to 4.54, `c-yellow-chip` 3.21 to 4.53, `c-yellow-text` 2.98 to 4.51, `c-green-chip` 3.20 to 4.52, `c-green-text` 2.97 to 4.55, `c-blue-chip` 3.68 to 4.56, `c-blue-text` 3.41 to 4.52, `c-purple-chip` 4.38 to 4.55, `c-purple-text` 4.06 to 4.56, `c-pink-text` 4.21 to 4.51, `c-red-text` 4.29 to 4.52, `hl-comment` 2.18 to 4.53, `hl-keyword` 2.62 to 4.54, `hl-string` 2.58 to 4.60, `hl-function` 3.00 to 4.53, `hl-params` 3.76 to 4.51 |
| Solarized Dark | `c-gray-chip` 2.79 to 4.56, `c-gray-text` 2.79 to 4.56, `c-brown-chip` 2.78 to 4.51, `c-brown-text` 2.78 to 4.51, `c-orange-chip` 3.26 to 4.53, `c-orange-text` 3.26 to 4.53, `c-blue-chip` 4.08 to 4.50, `c-blue-text` 4.08 to 4.50, `c-purple-chip` 3.43 to 4.51, `c-purple-text` 3.43 to 4.51, `c-pink-chip` 3.30 to 4.51, `c-pink-text` 3.30 to 4.51, `c-red-chip` 3.25 to 4.55, `c-red-text` 3.25 to 4.55, `hl-comment` 2.42 to 4.51, `hl-keyword` 4.06 to 4.52, `hl-string` 4.12 to 4.51, `hl-function` 3.53 to 4.51, `hl-params` 2.82 to 4.53 |
<!-- adjustments:end -->
