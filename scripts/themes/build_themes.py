#!/usr/bin/env python3
"""Builds the bundled colour themes (apple/Resources/Themes/*.json) from the palettes of their projects, checks the contrast
rule of docs/themes.md on every one, and writes the list of colours it had to change into docs/themes.md.

    python3 scripts/themes/build_themes.py          # writes the theme files and the adjustment table
    python3 scripts/themes/build_themes.py --check  # writes nothing; exits 1 when a file or the table is out of date

Each theme below names the colours its project publishes (for Catppuccin: base, mantle, text, ...). The roles of a theme
(page, sidebar, text, accent, ...) pick from them; the named colours (gray ... red) are the colours of tags, chips and
callouts. Every other token is derived here, so a theme file is complete and a host only has to apply it. A colour that
fails the contrast rule keeps its hue and saturation and moves in lightness (lighter on a dark theme, darker on a light
one) until it passes; the table records before and after.
"""
import colorsys
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "apple", "Resources", "Themes")
DOC = os.path.join(ROOT, "docs", "themes.md")

TARGET = 4.5  # body and secondary text, the links and the named text colours, the text on a chip or an accent fill
TARGET_QUIET = 3.0  # tertiary text: placeholders, hints, disabled labels
NAMES = ["gray", "brown", "orange", "yellow", "green", "blue", "purple", "pink", "red"]

# every variable of editor/src/app/styles/tokens.css that a theme sets, in the order a file lists them
TOKENS = (
    ["surface-page", "surface-raised", "surface-control", "surface-code", "hover", "press", "text", "text-2", "text-3", "line",
     "line-strong", "on-fill", "danger", "tone-note", "tone-tip", "tone-warning", "tone-danger", "accent", "accent-ink"]
    + [f"c-{n}-{part}" for n in NAMES for part in ("text", "mark", "chip", "chip-text")]
    + ["hl-comment", "hl-keyword", "hl-string", "hl-function", "hl-params", "find-match", "shadow-popover"]
)


# --- colour arithmetic ------------------------------------------------------------------------------------------------

def rgb(h):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def hexed(c):
    return "#" + "".join(f"{max(0, min(255, round(v))):02x}" for v in c)


def mix(a, b, t):
    """`a` moved toward `b` by the share `t`."""
    ca, cb = rgb(a), rgb(b)
    return hexed(tuple(x + (y - x) * t for x, y in zip(ca, cb)))


def alpha(h, a):
    return hexed(rgb(h)) + f"{round(a * 255):02x}"


def luminance(h):
    def channel(v):
        v /= 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    r, g, b = (channel(v) for v in rgb(h))
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast(a, b):
    la, lb = luminance(a), luminance(b)
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)


def worst(fg, backgrounds):
    return min(contrast(fg, b) for b in backgrounds)


def shifted(color, enough, lighter):
    """`color` with its hue and saturation, moved in lightness by 0.25% steps until `enough(candidate)`; the extreme when none is."""
    h, l, s = colorsys.rgb_to_hls(*(v / 255 for v in rgb(color)))
    for step in range(1, 401):
        lightness = l + (step if lighter else -step) * 0.0025
        if not 0 <= lightness <= 1:
            break
        candidate = hexed(tuple(v * 255 for v in colorsys.hls_to_rgb(h, lightness, s)))
        if enough(candidate):
            return candidate
    return "#ffffff" if lighter else "#000000"


# --- the themes --------------------------------------------------------------------------------------------------------

CATPPUCCIN = dict(name="Catppuccin", url="https://github.com/catppuccin/catppuccin", license="MIT", copyright="Copyright (c) 2021 Catppuccin")
NORD = dict(name="Nord", url="https://github.com/nordtheme/nord", license="MIT", copyright="Copyright (c) 2016-present Sven Greb")
ROSE_PINE = dict(name="Rosé Pine", url="https://github.com/rose-pine/rose-pine-theme", license="MIT", copyright="Copyright (c) 2023 Rosé Pine")
GRUVBOX = dict(name="Gruvbox", url="https://github.com/gruvbox-community/gruvbox", license="MIT", copyright="Copyright (c) 2018 Pavel Pertsev")
TOKYO_NIGHT = dict(name="Tokyo Night", url="https://github.com/tokyo-night/tokyo-night-vscode-theme", license="MIT", copyright="Copyright (c) 2018-present Enkia")
DRACULA = dict(name="Dracula", url="https://github.com/dracula/dracula-theme", license="MIT", copyright="Copyright (c) 2023 Dracula Theme")
SOLARIZED = dict(name="Solarized", url="https://github.com/altercation/solarized", license="MIT", copyright="Copyright (c) 2011 Ethan Schoonover")


def catppuccin(id, name, dark, p):
    """One flavour. `p` is the published palette; the roles follow the project's own style guide (base for the page,
    mantle for the sidebar and code, surface0 for raised parts)."""
    if dark:
        surfaces = dict(page=p["base"], sidebar=p["mantle"], raised=p["surface0"], control=p["surface0"], code=p["mantle"],
                        line=p["surface0"], line_strong=p["surface1"], text2=p["subtext1"], text3=p["overlay1"])
    else:
        surfaces = dict(page=p["base"], sidebar=p["mantle"], raised=mix(p["base"], "#ffffff", 0.55), control=mix(p["base"], "#ffffff", 0.55),
                        code=p["mantle"], line=p["crust"], line_strong=p["surface0"], text2=p["subtext1"], text3=p["overlay2"])
    return dict(id=id, name=name, dark=dark, origin=CATPPUCCIN, text=p["text"], accent=p["mauve"], danger=p["red"], **surfaces,
                colors=dict(gray=p["overlay1"], orange=p["peach"], yellow=p["yellow"], green=p["green"], blue=p["blue"],
                            purple=p["mauve"], pink=p["pink"], red=p["red"]),
                hl=dict(comment=p["overlay2"], keyword=p["mauve"], string=p["green"], function=p["blue"], params=p["peach"]))


LATTE = dict(rosewater="#dc8a78", flamingo="#dd7878", pink="#ea76cb", mauve="#8839ef", red="#d20f39", maroon="#e64553", peach="#fe640b",
             yellow="#df8e1d", green="#40a02b", teal="#179299", sky="#04a5e5", sapphire="#209fb5", blue="#1e66f5", lavender="#7287fd",
             text="#4c4f69", subtext1="#5c5f77", subtext0="#6c6f85", overlay2="#7c7f93", overlay1="#8c8fa1", overlay0="#9ca0b0",
             surface2="#acb0be", surface1="#bcc0cc", surface0="#ccd0da", base="#eff1f5", mantle="#e6e9ef", crust="#dce0e8")
FRAPPE = dict(rosewater="#f2d5cf", flamingo="#eebebe", pink="#f4b8e4", mauve="#ca9ee6", red="#e78284", maroon="#ea999c", peach="#ef9f76",
              yellow="#e5c890", green="#a6d189", teal="#81c8be", sky="#99d1db", sapphire="#85c1dc", blue="#8caaee", lavender="#babbf1",
              text="#c6d0f5", subtext1="#b5bfe2", subtext0="#a5adce", overlay2="#949cbb", overlay1="#838ba7", overlay0="#737994",
              surface2="#626880", surface1="#51576d", surface0="#414559", base="#303446", mantle="#292c3c", crust="#232634")
MACCHIATO = dict(rosewater="#f4dbd6", flamingo="#f0c6c6", pink="#f5bde6", mauve="#c6a0f6", red="#ed8796", maroon="#ee99a0", peach="#f5a97f",
                 yellow="#eed49f", green="#a6da95", teal="#8bd5ca", sky="#91d7e3", sapphire="#7dc4e4", blue="#8aadf4", lavender="#b7bdf8",
                 text="#cad3f5", subtext1="#b8c0e0", subtext0="#a5adcb", overlay2="#939ab7", overlay1="#8087a2", overlay0="#6e738d",
                 surface2="#5b6078", surface1="#494d64", surface0="#363a4f", base="#24273a", mantle="#1e2030", crust="#181926")
MOCHA = dict(rosewater="#f5e0dc", flamingo="#f2cdcd", pink="#f5c2e7", mauve="#cba6f7", red="#f38ba8", maroon="#eba0ac", peach="#fab387",
             yellow="#f9e2af", green="#a6e3a1", teal="#94e2d5", sky="#89dceb", sapphire="#74c7ec", blue="#89b4fa", lavender="#b4befe",
             text="#cdd6f4", subtext1="#bac2de", subtext0="#a6adc8", overlay2="#9399b2", overlay1="#7f849c", overlay0="#6c7086",
             surface2="#585b70", surface1="#45475a", surface0="#313244", base="#1e1e2e", mantle="#181825", crust="#11111b")


def nord():
    n = dict(n0="#2e3440", n1="#3b4252", n2="#434c5e", n3="#4c566a", n4="#d8dee9", n5="#e5e9f0", n6="#eceff4", frost1="#8fbcbb", frost2="#88c0d0",
             frost3="#81a1c1", frost4="#5e81ac", red="#bf616a", orange="#d08770", yellow="#ebcb8b", green="#a3be8c", purple="#b48ead")
    return dict(id="nord", name="Nord", dark=True, origin=NORD, page=n["n0"], sidebar=mix(n["n0"], "#000000", 0.14), raised=n["n1"], control=n["n1"],
                code=mix(n["n0"], "#000000", 0.14), line=n["n1"], line_strong=n["n2"], text=n["n5"], text2=n["n4"], text3=mix(n["n4"], n["n0"], 0.45),
                accent=n["frost2"], danger=n["red"],
                colors=dict(gray=n["n3"], orange=n["orange"], yellow=n["yellow"], green=n["green"], blue=n["frost3"], purple=n["purple"],
                            pink=mix(n["purple"], n["red"], 0.5), red=n["red"]),
                hl=dict(comment=mix(n["n4"], n["n0"], 0.45), keyword=n["frost3"], string=n["green"], function=n["frost2"], params=n["yellow"]))


def rose_pine(id, name, dark, p):
    """`p` is the published palette of one variant (palette.json of rose-pine/palette)."""
    if dark:
        surfaces = dict(sidebar=p["surface"], raised=p["overlay"], control=p["surface"], code=p["surface"], line=p["highlightMed"],
                        line_strong=p["highlightHigh"])
    else:
        surfaces = dict(sidebar=p["overlay"], raised=p["surface"], control=p["surface"], code=p["highlightLow"], line=p["highlightMed"],
                        line_strong=p["highlightHigh"])
    return dict(id=id, name=name, dark=dark, origin=ROSE_PINE, page=p["base"], text=p["text"], text2=p["subtle"], text3=p["muted"],
                accent=p["iris"], danger=p["love"], **surfaces,
                colors=dict(gray=p["muted"], orange=mix(p["gold"], p["love"], 0.5), yellow=p["gold"], green=p["foam"], blue=p["pine"],
                            purple=p["iris"], pink=p["rose"], red=p["love"]),
                hl=dict(comment=p["subtle"], keyword=p["pine"], string=p["gold"], function=p["iris"], params=p["rose"]))


ROSE_PINE_MAIN = dict(base="#191724", surface="#1f1d2e", overlay="#26233a", muted="#6e6a86", subtle="#908caa", text="#e0def4", love="#eb6f92",
                      gold="#f6c177", rose="#ebbcba", pine="#31748f", foam="#9ccfd8", iris="#c4a7e7", highlightMed="#403d52", highlightHigh="#524f67",
                      highlightLow="#21202e")
ROSE_PINE_MOON = dict(base="#232136", surface="#2a273f", overlay="#393552", muted="#6e6a86", subtle="#908caa", text="#e0def4", love="#eb6f92",
                      gold="#f6c177", rose="#ea9a97", pine="#3e8fb0", foam="#9ccfd8", iris="#c4a7e7", highlightMed="#44415a", highlightHigh="#56526e",
                      highlightLow="#2a283e")
ROSE_PINE_DAWN = dict(base="#faf4ed", surface="#fffaf3", overlay="#f2e9e1", muted="#9893a5", subtle="#797593", text="#464261", love="#b4637a",
                      gold="#ea9d34", rose="#d7827e", pine="#286983", foam="#56949f", iris="#907aa9", highlightMed="#dfdad9", highlightHigh="#cecacd",
                      highlightLow="#f4ede8")


def gruvbox_dark():
    g = dict(bg0_h="#1d2021", bg0="#282828", bg0_s="#32302f", bg1="#3c3836", bg2="#504945", bg3="#665c54", fg1="#ebdbb2", fg3="#bdae93", fg4="#a89984",
             gray="#928374", red="#fb4934", green="#b8bb26", yellow="#fabd2f", blue="#83a598", purple="#d3869b", aqua="#8ec07c", orange="#fe8019")
    return dict(id="gruvbox-dark", name="Gruvbox Dark", dark=True, origin=GRUVBOX, page=g["bg0"], sidebar=g["bg0_h"], raised=g["bg1"], control=g["bg1"],
                code=g["bg0_s"], line=g["bg2"], line_strong=g["bg3"], text=g["fg1"], text2=g["fg3"], text3=g["gray"], accent=g["orange"], danger=g["red"],
                colors=dict(gray=g["gray"], orange=g["orange"], yellow=g["yellow"], green=g["green"], blue=g["blue"], purple=mix(g["blue"], g["purple"], 0.5),
                            pink=g["purple"], red=g["red"]),
                hl=dict(comment=g["gray"], keyword=g["red"], string=g["green"], function=g["yellow"], params=g["aqua"]))


def gruvbox_light():
    g = dict(bg0_h="#f9f5d7", bg0="#fbf1c7", bg0_s="#f2e5bc", bg1="#ebdbb2", bg2="#d5c4a1", bg3="#bdae93", fg1="#3c3836", fg3="#665c54", fg4="#7c6f64",
             gray="#928374", red="#9d0006", green="#79740e", yellow="#b57614", blue="#076678", purple="#8f3f71", aqua="#427b58", orange="#af3a03")
    return dict(id="gruvbox-light", name="Gruvbox Light", dark=False, origin=GRUVBOX, page=g["bg0"], sidebar=g["bg1"], raised=g["bg0_h"], control=g["bg0_h"],
                code=g["bg0_s"], line=g["bg2"], line_strong=g["bg3"], text=g["fg1"], text2=g["fg3"], text3=g["fg4"], accent=g["orange"], danger=g["red"],
                colors=dict(gray=g["fg4"], orange=g["orange"], yellow=g["yellow"], green=g["green"], blue=g["blue"], purple=mix(g["blue"], g["purple"], 0.5),
                            pink=g["purple"], red=g["red"]),
                hl=dict(comment=g["gray"], keyword=g["red"], string=g["green"], function=g["yellow"], params=g["aqua"]))


def tokyo_night(id, name, dark, v):
    return dict(id=id, name=name, dark=dark, origin=TOKYO_NIGHT, page=v["page"], sidebar=v["sidebar"], raised=v["raised"], control=v["control"],
                code=v["code"], line=v["line"], line_strong=v["line_strong"], text=v["text"], text2=v["text2"], text3=v["text3"], accent=v["blue"],
                danger=v["red"],
                colors=dict(gray=v["comment"], orange=v["orange"], yellow=v["yellow"], green=v["green"], blue=v["blue"], purple=v["purple"],
                            pink=mix(v["magenta"], v["red"], 0.5), red=v["red"]),
                hl=dict(comment=v["comment"], keyword=v["magenta"], string=v["green"], function=v["blue"], params=v["orange"]))


def dracula():
    d = dict(bg="#282a36", dark="#21222c", line="#44475a", fg="#f8f8f2", comment="#6272a4", cyan="#8be9fd", green="#50fa7b", orange="#ffb86c",
             pink="#ff79c6", purple="#bd93f9", red="#ff5555", yellow="#f1fa8c")
    return dict(id="dracula", name="Dracula", dark=True, origin=DRACULA, page=d["bg"], sidebar=d["dark"], raised=mix(d["bg"], d["line"], 0.6),
                control=mix(d["bg"], d["line"], 0.6), code=d["dark"], line=d["line"], line_strong=mix(d["line"], d["comment"], 0.5), text=d["fg"],
                text2=mix(d["fg"], d["bg"], 0.3), text3=d["comment"], accent=d["purple"], danger=d["red"],
                colors=dict(gray=d["comment"], orange=d["orange"], yellow=d["yellow"], green=d["green"], blue=d["cyan"], purple=d["purple"], pink=d["pink"],
                            red=d["red"]),
                hl=dict(comment=d["comment"], keyword=d["pink"], string=d["yellow"], function=d["green"], params=d["orange"]))


def alucard():
    d = dict(bg="#fffbeb", line="#6c664b", fg="#1f1f1f", cyan="#036a96", green="#14710a", orange="#a34d14", pink="#a3144d", purple="#644ac9",
             red="#cb3a2a", yellow="#846e15")
    return dict(id="dracula-alucard", name="Dracula Alucard", dark=False, origin=DRACULA, page=d["bg"], sidebar=mix(d["bg"], d["line"], 0.07),
                raised=mix(d["bg"], "#ffffff", 0.6), control=mix(d["bg"], "#ffffff", 0.6), code=mix(d["bg"], d["line"], 0.07),
                line=mix(d["bg"], d["line"], 0.18), line_strong=mix(d["bg"], d["line"], 0.34), text=d["fg"], text2=d["line"],
                text3=mix(d["line"], d["bg"], 0.35), accent=d["purple"], danger=d["red"],
                colors=dict(gray=d["line"], orange=d["orange"], yellow=d["yellow"], green=d["green"], blue=d["cyan"], purple=d["purple"], pink=d["pink"],
                            red=d["red"]),
                hl=dict(comment=d["line"], keyword=d["pink"], string=d["yellow"], function=d["green"], params=d["orange"]))


def solarized(id, name, dark):
    s = dict(base03="#002b36", base02="#073642", base01="#586e75", base00="#657b83", base0="#839496", base1="#93a1a1", base2="#eee8d5", base3="#fdf6e3",
             yellow="#b58900", orange="#cb4b16", red="#dc322f", magenta="#d33682", violet="#6c71c4", blue="#268bd2", cyan="#2aa198", green="#859900")
    colors = dict(orange=s["orange"], yellow=s["yellow"], green=s["green"], blue=s["blue"], purple=s["violet"], pink=s["magenta"], red=s["red"])
    hl = dict(keyword=s["green"], string=s["cyan"], function=s["blue"], params=s["orange"])
    if dark:
        return dict(id=id, name=name, dark=True, origin=SOLARIZED, page=s["base03"], sidebar=mix(s["base03"], "#000000", 0.2), raised=s["base02"],
                    control=s["base02"], code=s["base02"], line=mix(s["base02"], s["base01"], 0.3), line_strong=mix(s["base02"], s["base01"], 0.65),
                    text=s["base0"], text2=s["base00"], text3=s["base01"], accent=s["blue"], danger=s["red"],
                    colors=dict(gray=s["base01"], **colors), hl=dict(comment=s["base01"], **hl))
    return dict(id=id, name=name, dark=False, origin=SOLARIZED, page=s["base3"], sidebar=s["base2"], raised=mix(s["base3"], "#ffffff", 0.5),
                control=mix(s["base3"], "#ffffff", 0.5), code=s["base2"], line=mix(s["base2"], s["base1"], 0.25), line_strong=mix(s["base2"], s["base1"], 0.6),
                text=s["base00"], text2=s["base1"], text3=s["base1"], accent=s["blue"], danger=s["red"],
                colors=dict(gray=s["base1"], **colors), hl=dict(comment=s["base1"], **hl))


THEMES = [
    catppuccin("catppuccin-latte", "Catppuccin Latte", False, LATTE),
    catppuccin("catppuccin-frappe", "Catppuccin Frappé", True, FRAPPE),
    catppuccin("catppuccin-macchiato", "Catppuccin Macchiato", True, MACCHIATO),
    catppuccin("catppuccin-mocha", "Catppuccin Mocha", True, MOCHA),
    nord(),
    rose_pine("rose-pine", "Rosé Pine", True, ROSE_PINE_MAIN),
    rose_pine("rose-pine-moon", "Rosé Pine Moon", True, ROSE_PINE_MOON),
    rose_pine("rose-pine-dawn", "Rosé Pine Dawn", False, ROSE_PINE_DAWN),
    gruvbox_light(),
    gruvbox_dark(),
    tokyo_night("tokyo-night", "Tokyo Night", True, dict(
        page="#1a1b26", sidebar="#16161e", raised="#292e42", control="#1f2335", code="#16161e", line="#292e42", line_strong="#3b4261",
        text="#c0caf5", text2="#a9b1d6", text3="#787c99", comment="#565f89", blue="#7aa2f7", red="#f7768e", orange="#ff9e64", yellow="#e0af68",
        green="#9ece6a", purple="#9d7cd8", magenta="#bb9af7")),
    tokyo_night("tokyo-night-storm", "Tokyo Night Storm", True, dict(
        page="#24283b", sidebar="#1f2335", raised="#2c324a", control="#1f2335", code="#1f2335", line="#2f3549", line_strong="#414868",
        text="#c0caf5", text2="#a9b1d6", text3="#8089b3", comment="#565f89", blue="#7aa2f7", red="#f7768e", orange="#ff9e64", yellow="#e0af68",
        green="#9ece6a", purple="#9d7cd8", magenta="#bb9af7")),
    tokyo_night("tokyo-night-light", "Tokyo Night Light", False, dict(
        page="#e6e7ed", sidebar="#d6d8df", raised="#f2f3f6", control="#f2f3f6", code="#dcdee3", line="#c1c2c7", line_strong="#a8aab5",
        text="#343b58", text2="#4e5579", text3="#707280", comment="#707280", blue="#2959aa", red="#8c4351", orange="#965027", yellow="#8f5e15",
        green="#385f0d", purple="#5a3e8e", magenta="#65359d")),
    dracula(),
    alucard(),
    solarized("solarized-light", "Solarized Light", False),
    solarized("solarized-dark", "Solarized Dark", True),
]


# --- building a theme file ---------------------------------------------------------------------------------------------

def build(theme, notes):
    """The theme as a file's content; `notes` gets a row for every colour that moved to pass the rule. A row is
    (theme, token, before, after, ratio before, ratio after, derived), `derived` for the colours this script makes from a
    named colour (the text of a tag, a chip's fill, the colours of code) and not for a colour of the palette itself."""
    dark = theme["dark"]
    page = theme["page"]
    surfaces = [page, theme["raised"], theme["control"], theme["code"], theme["sidebar"]]
    lighter = dark  # ink moves away from its surface: lighter on a dark theme, darker on a light one

    def fix(token, color, backgrounds, target, derived=False):
        before = worst(color, backgrounds)
        if before >= target:
            return color
        moved = shifted(color, lambda c: worst(c, backgrounds) >= target, lighter)
        notes.append((theme["name"], token, color, moved, before, worst(moved, backgrounds), derived))
        return moved

    def fill(token, color, ink):
        """A fill the ink is set on: it moves away from the ink until the ink reads on it."""
        before = contrast(ink, color)
        if before >= TARGET:
            return color
        moved = shifted(color, lambda c: contrast(ink, c) >= TARGET, luminance(ink) < 0.5)
        notes.append((theme["name"], token, color, moved, before, contrast(ink, moved), True))
        return moved

    t = {}
    t["surface-page"], t["surface-raised"], t["surface-control"], t["surface-code"] = page, theme["raised"], theme["control"], theme["code"]
    text = fix("text", theme["text"], surfaces, TARGET)
    t["text"] = text
    t["text-2"] = fix("text-2", theme["text2"], surfaces, TARGET)
    t["text-3"] = fix("text-3", theme["text3"], surfaces, TARGET_QUIET)
    t["hover"], t["press"] = alpha(text, 0.06), alpha(text, 0.10)
    t["line"], t["line-strong"] = theme["line"], theme["line_strong"]

    # the text on an accent fill: the page colour or black on a dark theme, white or the page colour on a light one; the fill
    # moves only when none of them reads on it
    candidates = [page, "#000000", "#ffffff"] if dark else ["#ffffff", page, "#000000"]
    on_fill = next((c for c in candidates if contrast(c, theme["accent"]) >= TARGET), candidates[0])
    t["on-fill"] = on_fill
    accent = fill("accent (the fill under the text on it)", theme["accent"], on_fill)
    t["accent"] = accent
    t["accent-ink"] = fix("accent-ink", accent, [page], TARGET)
    t["danger"] = fix("danger", theme["danger"], [page], TARGET)

    base = dict(theme["colors"])
    # brown has no hue of its own in most palettes: the orange, quieted toward the gray
    base["brown"] = mix(base["orange"], base["gray"], 0.45)
    dark_ink, light_ink = (page, text) if dark else (text, "#ffffff")
    for name in NAMES:
        chip = base[name]
        ink = dark_ink if contrast(dark_ink, chip) >= contrast(light_ink, chip) else light_ink
        t[f"c-{name}-chip"] = fill(f"c-{name}-chip", chip, ink)
        t[f"c-{name}-chip-text"] = ink
        t[f"c-{name}-text"] = fix(f"c-{name}-text", base[name], [page], TARGET, derived=True)
        t[f"c-{name}-mark"] = alpha(base[name], 0.18 if dark else 0.16)
    t["tone-note"], t["tone-tip"], t["tone-warning"], t["tone-danger"] = base["blue"], base["green"], base["orange"], base["red"]

    for scope, color in theme["hl"].items():
        t[f"hl-{scope}"] = fix(f"hl-{scope}", color, [theme["code"]], TARGET, derived=True)
    t["find-match"] = alpha(base["yellow"], 0.3 if dark else 0.28)
    t["shadow-popover"] = ("0 1px 2px rgba(0, 0, 0, 0.3), 0 12px 32px rgba(0, 0, 0, 0.4)" if dark
                           else "0 1px 2px rgba(30, 25, 20, 0.06), 0 10px 28px rgba(30, 25, 20, 0.1)")
    assert set(t) == set(TOKENS), set(t) ^ set(TOKENS)
    return {
        "format": 1,
        "id": theme["id"],
        "name": theme["name"],
        "appearance": "dark" if dark else "light",
        "origin": theme["origin"],
        "shell": {"sidebar": theme["sidebar"]},
        "tokens": {k: t[k] for k in TOKENS},
    }


def table(notes):
    """Two tables: the colours of the palettes that moved, one row each, and the derived colours, one row per theme."""
    palette = ["| Theme | Token | Before | After | Contrast before | Contrast after |", "|---|---|---|---|---|---|"]
    for theme, token, before, after, ratio_before, ratio_after, derived in notes:
        if not derived:
            palette.append(f"| {theme} | `{token}` | `{before}` | `{after}` | {ratio_before:.2f}:1 | {ratio_after:.2f}:1 |")
    derived_rows = ["| Theme | Derived colours that moved (contrast before to after) |", "|---|---|"]
    names = []
    for note in notes:
        if note[0] not in names:
            names.append(note[0])
    for name in names:
        moved = [f"`{token}` {b:.2f} to {a:.2f}" for theme, token, _, _, b, a, derived in notes if theme == name and derived]
        if moved:
            derived_rows.append(f"| {name} | " + ", ".join(moved) + " |")
    return "\n".join(palette) + "\n\n" + "\n".join(derived_rows)


def main():
    check = "--check" in sys.argv
    notes = []
    files = {}
    for theme in THEMES:
        files[os.path.join(OUT, theme["id"] + ".json")] = json.dumps(build(theme, notes), indent=2, ensure_ascii=False) + "\n"
    with open(DOC, encoding="utf-8") as f:
        doc = f.read()
    marker = re.compile(r"(<!-- adjustments:start -->\n).*?(\n<!-- adjustments:end -->)", re.S)
    if not marker.search(doc):
        sys.exit("docs/themes.md has no adjustments markers")
    new_doc = marker.sub(lambda m: m.group(1) + table(notes) + m.group(2), doc)
    stale = [path for path, content in files.items() if not os.path.exists(path) or open(path, encoding="utf-8").read() != content]
    if new_doc != doc:
        stale.append(DOC)
    if check:
        if stale:
            print("out of date:", *stale, sep="\n  ")
            return 1
        print(f"{len(files)} themes and the adjustment table are up to date")
        return 0
    os.makedirs(OUT, exist_ok=True)
    for path, content in files.items():
        with open(path, "w", encoding="utf-8") as f:
            f.write(content)
    with open(DOC, "w", encoding="utf-8") as f:
        f.write(new_doc)
    print(f"wrote {len(files)} themes and {len(notes)} adjustments")
    return 0


if __name__ == "__main__":
    sys.exit(main())
