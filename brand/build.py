#!/usr/bin/env python3
"""Generates every basa brand asset as pure 2D vector geometry (no raster sources).

The mark is the Basalt Plinth (Balanced Monument): three horizontal architectural slabs on a matte
basalt tile (#121517) — a heavy top capstone and a slim middle beam in warm bone (#F3F1EB), resting
on a heavy foundation slab in mineral sage (#4F9A75). All three slabs share a crisp 45-degree
top-left chamfer, counter-balanced by a 45-degree bottom-right cut on the foundation base.

Outputs:
  brand/mark.svg, brand/mark-flat.svg          the tile with the mark (standard, small-size flat)
  brand/wordmark-light.svg, wordmark-dark.svg  tile + "basa" in Inter SemiBold, text as paths
  brand/favicon.svg, favicon-32.png            small-size flat variant
  brand/apple-touch-icon.png                   180 px, opaque, full bleed (iOS rounds it)
  brand/icon-mac.png                           1024 px macOS master (824 px tile, standard shadow)
  brand/banner.svg, banner.png                 README banner, 1600 x 500
  brand/social-preview.svg, social-preview.png GitHub social preview, 1280 x 640
  brand/AppIcon.appiconset/*                   macOS and iOS icons

Run: python3 brand/build.py
"""
import json
import math
import subprocess
import tempfile
from pathlib import Path

from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "brand"
ICONSET = ROOT / "brand/AppIcon.appiconset"
FONT_PATH = ROOT / "resources/Fonts/Inter-SemiBold.ttf"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"

TILE = 824
FLAT_MAX = 32  # macOS icon sizes up to this many pixels use the slightly bolder flat framing

# Brand palette (P1: Basalt & Mineral Sage)
BASALT = "#121517"
BASALT_DEEP = "#0D1012"
INK = "#15181A"
BONE = "#F3F1EB"
SAGE = "#4F9A75"


def squircle(size=TILE, radius=185):
    """Apple's continuous-curvature rounded square, approximated with cubic handles."""
    s, r, k = size, radius, radius * 0.448
    return (
        f"M{r},0H{s - r}C{s - k},0 {s},{k} {s},{r}"
        f"V{s - r}C{s},{s - k} {s - k},{s} {s - r},{s}"
        f"H{r}C{k},{s} 0,{s - k} 0,{s - r}"
        f"V{r}C0,{k} {k},0 {r},0Z"
    )


def rounded_polygon(pts, radii):
    """Exact SVG path for a closed polygon with per-vertex circular fillets."""
    n = len(pts)
    if isinstance(radii, (int, float)):
        radii = [radii] * n
    cmds, segments = [], []
    for i in range(n):
        p_prev, p_curr, p_next = pts[(i - 1) % n], pts[i], pts[(i + 1) % n]
        r = radii[i]
        v1 = (p_prev[0] - p_curr[0], p_prev[1] - p_curr[1])
        v2 = (p_next[0] - p_curr[0], p_next[1] - p_curr[1])
        l1, l2 = math.hypot(*v1), math.hypot(*v2)
        if r <= 0 or l1 == 0 or l2 == 0:
            segments.append((p_curr,))
            continue
        u1, u2 = (v1[0] / l1, v1[1] / l1), (v2[0] / l2, v2[1] / l2)
        angle = math.acos(max(-1.0, min(1.0, u1[0] * u2[0] + u1[1] * u2[1])))
        t = min(r / math.tan(angle / 2.0), min(l1, l2) * 0.45)
        r = t * math.tan(angle / 2.0)
        a = (p_curr[0] + u1[0] * t, p_curr[1] + u1[1] * t)
        b = (p_curr[0] + u2[0] * t, p_curr[1] + u2[1] * t)
        sweep = 0 if (u1[0] * u2[1] - u1[1] * u2[0]) > 0 else 1
        segments.append((a, b, r, sweep))
    for i, seg in enumerate(segments):
        if len(seg) == 1:
            p = seg[0]
            cmds.append(f"{'M' if i == 0 else 'L'}{p[0]:.3f},{p[1]:.3f}")
        else:
            a, b, r, sweep = seg
            cmds.append(f"{'M' if i == 0 else 'L'}{a[0]:.3f},{a[1]:.3f}")
            cmds.append(f"A{r:.3f},{r:.3f} 0 0 {sweep} {b[0]:.3f},{b[1]:.3f}")
    cmds.append("Z")
    return "".join(cmds)


def plinth_paths():
    """Basalt Plinth (V5 Balanced Monument) in a normalized 100x100 coordinate box.

    Vertical rhythm: 26u capstone + 7u gap + 16u middle beam + 7u gap + 26u sage foundation (82u total).
    Horizontal span: x=16..84 (68u). All diagonal cuts are exact 45 degrees.
    """
    top = rounded_polygon(
        [(36, 9), (84, 9), (84, 35), (16, 35), (16, 29)],
        [0, 1.5, 1, 1, 0],
    )
    mid = rounded_polygon(
        [(29, 42), (84, 42), (84, 58), (16, 58), (16, 55)],
        [0, 1.5, 1, 1, 0],
    )
    base = rounded_polygon(
        [(34, 65), (84, 65), (84, 73), (66, 91), (16, 91), (16, 83)],
        [0, 1, 0, 0, 1, 0],
    )
    return [(top, BONE), (mid, BONE), (base, SAGE)]


def tile(kind, shape, bleed=False):
    """The icon artwork in an 824 px square: flat basalt tile clipped to `shape`, with the plinth mark."""
    pad = 11.0 if kind == "flat" else 14.0
    scale = (TILE * (100.0 - 2.0 * pad) / 100.0) / 100.0
    offset = TILE * pad / 100.0
    slabs = "".join(f'<path d="{d}" fill="{fill}"/>' for d, fill in plinth_paths())
    clip = f'<clipPath id="shape"><path d="{shape}"/></clipPath>'
    rim = (
        ""
        if (bleed or kind == "flat")
        else f'<path d="{shape}" fill="none" stroke="#ffffff" stroke-opacity=".12" stroke-width="6" clip-path="url(#shape)"/>'
    )
    return (
        f"<defs>{clip}</defs>"
        f'<g clip-path="url(#shape)">'
        f'<path d="{shape}" fill="{BASALT}"/>'
        f'<g transform="translate({offset:.2f} {offset:.2f}) scale({scale:.5f})">{slabs}</g>'
        f"</g>{rim}"
    )


def svg(view, body, w=None, h=None):
    size = f' width="{w}" height="{h}"' if w else ""
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}"{size}>{body}</svg>\n'


def mark_svg(kind):
    return svg(f"0 0 {TILE} {TILE}", tile(kind, squircle()), 512, 512)


def favicon():
    return svg(f"0 0 {TILE} {TILE}", tile("flat", squircle()), 64, 64)


def full_bleed(kind, px):
    """Opaque square artwork for iOS, which applies its own rounding."""
    scale = px / TILE
    return svg(
        f"0 0 {px} {px}",
        f'<g transform="scale({scale:.5f})">{tile(kind, f"M0 0H{TILE}V{TILE}H0Z", bleed=True)}</g>',
        px,
        px,
    )


def icon_mac(kind):
    """Apple's macOS grid: the tile centred on a 1024 px canvas with the standard soft shadow."""
    shadow = (
        '<filter id="drop" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="14"/></filter>'
        f'<path d="{squircle()}" transform="translate(100 112)" fill="#000" fill-opacity=".35" filter="url(#drop)"/>'
    )
    return svg("0 0 1024 1024", f'{shadow}<g transform="translate(100 100)">{tile(kind, squircle())}</g>', 1024, 1024)


def lettering(font, text, ascender, x, ascender_centre):
    """Path data of `text` from x, sized so the "b" ascender is `ascender` px tall and centred on `ascender_centre`;
    returns (d, end x)."""
    glyphs, cmap = font.getGlyphSet(), font.getBestCmap()
    bounds = BoundsPen(glyphs)
    glyphs[cmap[ord("b")]].draw(bounds)
    scale = ascender / bounds.bounds[3]
    size = scale * font["head"].unitsPerEm
    baseline = ascender_centre + ascender / 2
    tracking = -size * 0.032
    paths = []
    for ch in text:
        pen = SVGPathPen(glyphs)
        glyphs[cmap[ord(ch)]].draw(TransformPen(pen, (scale, 0, 0, -scale, x, baseline)))
        paths.append(pen.getCommands())
        x += glyphs[cmap[ord(ch)]].width * scale + tracking
    return " ".join(paths), x - tracking


def wordmark(font, fill):
    h = 120
    d, end = lettering(font, "basa", h * 0.56, h * 1.24, h / 2)
    body = f'<g transform="scale({h / TILE:.5f})">{tile("detail", squircle())}</g><path d="{d}" fill="{fill}"/>'
    return svg(f"0 0 {end:.1f} {h}", body, f"{end * 2:.0f}", f"{h * 2}")


def grid_pattern(w, h, step=64):
    """Subtle architectural orthogonal grid for banner and social preview backgrounds."""
    lines = []
    for x in range(step, w, step):
        lines.append(f"M{x},0V{h}")
    for y in range(step, h, step):
        lines.append(f"M0,{y}H{w}")
    return "".join(lines)


def banner(font, w=1600, h=500):
    size, gap = 260, 72
    _, end = lettering(font, "basa", size * 0.56, 0, 0)
    x0 = (w - (size + gap + end)) / 2
    d, _ = lettering(font, "basa", size * 0.56, x0 + size + gap, h / 2)
    place = f'translate({x0:.1f} {(h - size) / 2:.1f}) scale({size / TILE:.5f})'
    defs = (
        f'<radialGradient id="fade" cx=".5" cy=".5" r=".65">'
        f'<stop offset="0" stop-color="#fff" stop-opacity="1"/>'
        f'<stop offset="1" stop-color="#fff" stop-opacity="0"/>'
        f"</radialGradient>"
        f'<mask id="gridmask"><rect width="{w}" height="{h}" fill="url(#fade)"/></mask>'
        f'<linearGradient id="accent-line" x1="0" y1="0" x2="1" y2="0">'
        f'<stop offset="0" stop-color="{SAGE}" stop-opacity="0"/>'
        f'<stop offset=".5" stop-color="{SAGE}" stop-opacity=".65"/>'
        f'<stop offset="1" stop-color="{SAGE}" stop-opacity="0"/>'
        f"</linearGradient>"
    )
    body = (
        f"<defs>{defs}</defs>"
        f'<rect width="{w}" height="{h}" fill="{BASALT_DEEP}"/>'
        f'<path d="{grid_pattern(w, h, 64)}" fill="none" stroke="#ffffff" stroke-opacity=".045" stroke-width="1" mask="url(#gridmask)"/>'
        f'<rect x="0" y="{h - 4}" width="{w}" height="4" fill="url(#accent-line)"/>'
        f'<g transform="{place}">{tile("detail", squircle())}</g>'
        f'<path d="{d}" fill="{BONE}"/>'
    )
    return svg(f"0 0 {w} {h}", body, w, h)


def rasterize(svg_path, png_path, w, h=None):
    h = h or w
    with tempfile.TemporaryDirectory() as tmp:
        page = Path(tmp) / "page.html"
        page.write_text(
            f'<html><body style="margin:0"><img src="{svg_path.as_uri()}" '
            f'style="width:{w}px;height:{h}px;display:block"></body></html>'
        )
        raw = Path(tmp) / "raw.png"
        subprocess.run(
            [
                CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars",
                "--default-background-color=00000000", f"--window-size={w},{h}",
                f"--screenshot={raw}", page.as_uri(),
            ],
            check=True,
            capture_output=True,
            timeout=60,
        )
        Image.open(raw).crop((0, 0, w, h)).save(png_path)


def render(svg_text, png_path, w, h=None):
    """Rasterizes SVG text through a scratch file in the cache directory."""
    scratch = BRAND / ".cache/scratch.svg"
    scratch.parent.mkdir(parents=True, exist_ok=True)
    scratch.write_text(svg_text)
    rasterize(scratch, png_path, w, h)
    return Image.open(png_path)


def main():
    font = TTFont(FONT_PATH)
    files = {
        "mark.svg": mark_svg("detail"),
        "mark-flat.svg": mark_svg("flat"),
        "favicon.svg": favicon(),
        "wordmark-light.svg": wordmark(font, INK),
        "wordmark-dark.svg": wordmark(font, BONE),
        "banner.svg": banner(font),
        "social-preview.svg": banner(font, 1280, 640),
    }
    for name, text in files.items():
        (BRAND / name).write_text(text)
    rasterize(BRAND / "banner.svg", BRAND / "banner.png", 1600, 500)
    rasterize(BRAND / "social-preview.svg", BRAND / "social-preview.png", 1280, 640)
    cache = BRAND / ".cache"
    rasterize(BRAND / "favicon.svg", cache / "favicon-256.png", 256)
    Image.open(cache / "favicon-256.png").resize((32, 32), Image.LANCZOS).save(BRAND / "favicon-32.png")

    render(full_bleed("detail", 1024), cache / "ios-1024.png", 1024)
    Image.open(cache / "ios-1024.png").convert("RGB").save(ICONSET / "ios-1024.png")
    render(full_bleed("detail", 180), cache / "touch-180.png", 180)
    Image.open(cache / "touch-180.png").convert("RGB").save(BRAND / "apple-touch-icon.png")

    masters = {kind: render(icon_mac(kind), cache / f"mac-{kind}.png", 1024).copy() for kind in ("detail", "flat")}
    masters["detail"].save(BRAND / "icon-mac.png")
    ICONSET.mkdir(parents=True, exist_ok=True)
    images = [{"filename": "ios-1024.png", "idiom": "universal", "platform": "ios", "size": "1024x1024"}]
    for pt in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            px, name = pt * scale, f"mac-{pt}@{scale}x.png"
            masters["flat" if px <= FLAT_MAX else "detail"].resize((px, px), Image.LANCZOS).save(ICONSET / name)
            images.append({"filename": name, "idiom": "mac", "scale": f"{scale}x", "size": f"{pt}x{pt}"})
    info = {"author": "xcode", "version": 1}
    (ICONSET / "Contents.json").write_text(json.dumps({"images": images, "info": info}, indent=2) + "\n")
    (ICONSET.parent / "Contents.json").write_text(json.dumps({"info": info}, indent=2) + "\n")


if __name__ == "__main__":
    main()
