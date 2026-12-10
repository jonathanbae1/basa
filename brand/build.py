#!/usr/bin/env python3
"""Generates every basa brand asset, as vector geometry only (no image model, no raster sources).

The mark is three hexagonal cells seen from above, in a triangle cluster, on an obsidian tile: a
violet glass cell on top (the note you are in) and two basalt cells below (a knowledge *base*;
basalt is the stone obsidian is the glassy form of). The detailed variant takes its depth from
lighting like Apple's current app icons do: a top-lit tile, bevelled slabs with a rim light, soft
cast shadows, and a translucent-looking glass cell with an inner gradient, a sheen and a glow on
the tile. The flat variant keeps only the silhouette and flat fills so it survives at 16 and 32 px.

Outputs:
  brand/mark.svg, brand/mark-flat.svg          the tile with the mark (detailed, flat)
  brand/wordmark-light.svg, wordmark-dark.svg  tile + "basa" in Outfit SemiBold, text as paths
  brand/favicon.svg, favicon-32.png            flat variant
  brand/apple-touch-icon.png                   180 px, opaque, full bleed (iOS rounds it)
  brand/icon-mac.png                           1024 px macOS master (824 px tile, standard shadow)
  brand/banner.svg, banner.png                 README banner, 1600 x 500
  brand/social-preview.svg, social-preview.png the banner's design at GitHub's social preview size, 1280 x 640
  apple/Shared/Assets.xcassets/AppIcon.appiconset   macOS 16@1x..512@2x (flat up to 64 px), ios-1024

Needs Python 3 with fontTools and Pillow, and Google Chrome (headless) to rasterize SVG.
Outfit is downloaded from Google Fonts (SIL Open Font License) into brand/.cache/.
Run: python3 brand/build.py
"""
import json
import math
import re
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
ICONSET = ROOT / "apple/Shared/Assets.xcassets/AppIcon.appiconset"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
FONT_CSS = "https://fonts.googleapis.com/css2?family=Outfit:wght@600"
S3 = math.sqrt(3)
INK, PAPER = "#1b1830", "#ece9ff"
TILE = 824  # Apple's macOS tile on the 1024 px grid
FLAT_MAX = 64  # icon slots up to this many pixels use the flat variant

# Cluster geometry per variant: cell apothem, gap between cells, corner cut.
GEOMETRY = {"detail": (150, 28, 40), "flat": (154, 32, 42)}


def squircle(size=TILE, n=5.0, steps=360):
    """Superellipse outline, the continuous-corner shape of Apple's icons."""
    h, pts = size / 2, []
    for i in range(steps):
        c, s = math.cos(2 * math.pi * i / steps), math.sin(2 * math.pi * i / steps)
        pts.append(f"{h + h * math.copysign(abs(c) ** (2 / n), c):.1f},{h + h * math.copysign(abs(s) ** (2 / n), s):.1f}")
    return "M" + "L".join(pts) + "Z"


def hexagon(cx, cy, r):
    """Pointy-top hexagon vertices."""
    return [(cx + r * math.cos(math.radians(-90 + 60 * k)), cy + r * math.sin(math.radians(-90 + 60 * k))) for k in range(6)]


def rounded(pts, cut):
    """Closed path through `pts` with each corner replaced by a quadratic curve `cut` px from the vertex."""
    out = []
    for i, p in enumerate(pts):
        def toward(q):
            length = math.hypot(q[0] - p[0], q[1] - p[1])
            return p[0] + (q[0] - p[0]) * cut / length, p[1] + (q[1] - p[1]) * cut / length
        s, e = toward(pts[i - 1]), toward(pts[(i + 1) % len(pts)])
        out.append(f"{'M' if i == 0 else 'L'}{s[0]:.1f},{s[1]:.1f}Q{p[0]:.1f},{p[1]:.1f} {e[0]:.1f},{e[1]:.1f}")
    return "".join(out) + "Z"


def cluster(kind):
    """Cell circumradius, corner cut and centres (top, bottom left, bottom right) centred on the tile."""
    a, gap, cut = GEOMETRY[kind]
    r, d = a * 2 / S3, 2 * a + gap
    raw = [(0, -d / S3), (-d / 2, d / (2 * S3)), (d / 2, d / (2 * S3))]
    dy = TILE / 2 - (raw[0][1] - r + raw[1][1] + r) / 2
    return r, cut, [(TILE / 2 + x, y + dy) for x, y in raw]


def stops(items):
    return "".join(f'<stop offset="{o}" stop-color="{c}"' + (f' stop-opacity="{a}"' if a < 1 else "") + "/>" for o, c, a in items)


def linear(ident, items, horizontal=False):
    return f'<linearGradient id="{ident}" x1="0" y1="0" x2="{int(horizontal)}" y2="{int(not horizontal)}">{stops(items)}</linearGradient>'


def radial(ident, cy, r, items):
    return f'<radialGradient id="{ident}" cx=".5" cy="{cy}" r="{r}">{stops(items)}</radialGradient>'


def blur(ident, dev):
    return f'<filter id="{ident}" x="-40%" y="-40%" width="180%" height="180%"><feGaussianBlur stdDeviation="{dev}"/></filter>'


DETAIL_DEFS = "".join([
    linear("tile", [(0, "#2e2b4d", 1), (.5, "#16142a", 1), (1, "#09080f", 1)]),
    radial("tile-sheen", 0, .7, [(0, "#9d90ff", .24), (1, "#9d90ff", 0)]),
    linear("tile-rim", [(0, "#fff", .5), (.3, "#fff", .08), (.7, "#fff", 0), (1, "#9d90ff", .2)]),
    linear("bs-body", [(0, "#58547f", 1), (1, "#1e1d35", 1)]),
    linear("bs-top", [(0, "#68639a", 1), (.55, "#44406a", 1), (1, "#2c2a47", 1)]),
    linear("bs-rim", [(0, "#fff", .45), (.4, "#fff", .06), (.8, "#fff", .02), (1, "#b6acff", .28)]),
    linear("plate-rim", [(0, "#fff", .4), (.5, "#fff", .03), (1, "#000", .4)]),
    radial("sheen", 0, .8, [(0, "#c9c2ff", .2), (1, "#fff", 0)]),
    linear("glass-body", [(0, "#b7adff", 1), (.5, "#6b5cf0", 1), (1, "#3e30b8", 1)]),
    linear("glass-top", [(0, "#5242d8", 1), (.55, "#6b5cf0", 1), (1, "#a79bff", 1)]),
    linear("glass-rim", [(0, "#fff", .9), (.35, "#fff", .15), (.75, "#fff", .05), (1, "#fff", .45)]),
    linear("glass-hi", [(0, "#fff", .7), (.8, "#fff", .08), (1, "#fff", 0)]),
    radial("glass-caustic", 1, .7, [(0, "#d5cfff", .55), (1, "#d5cfff", 0)]),
    blur("blur-xl", 38), blur("blur-lg", 16), blur("blur-sm", 5), blur("blur-glint", 3),
])

FLAT_DEFS = "".join([
    linear("tile", [(0, "#26234a", 1), (1, "#110f22", 1)]),
    linear("glass", [(0, "#8f83ff", 1), (1, "#6b5cf0", 1)]),
])


def cell_detail(i, c, r, cut, glass):
    """One bevelled cell: cast shadows, slab, rim light, raised plateau and (glass) sheen."""
    outer, inner = rounded(hexagon(*c, r), cut), rounded(hexagon(*c, r * .8), cut * .8)
    cx, cy = c
    out = []
    if glass:
        out.append(f'<path d="{outer}" transform="translate(0 30)" fill="#6b5cf0" fill-opacity=".6" filter="url(#blur-xl)"/>')
    out.append(f'<path d="{outer}" transform="translate(0 22)" fill="#04030c" fill-opacity=".7" filter="url(#blur-lg)"/>')
    out.append(f'<path d="{outer}" transform="translate(0 7)" fill="#04030c" fill-opacity=".6" filter="url(#blur-sm)"/>')
    out.append(f'<clipPath id="out{i}"><path d="{outer}"/></clipPath><clipPath id="in{i}"><path d="{inner}"/></clipPath>')
    out.append(f'<path d="{outer}" fill="url(#{"glass-body" if glass else "bs-body"})"/>')
    out.append(f'<path d="{outer}" fill="none" stroke="url(#{"glass-rim" if glass else "bs-rim"})" stroke-width="8" clip-path="url(#out{i})"/>')
    out.append(f'<path d="{inner}" fill="url(#{"glass-top" if glass else "bs-top"})"/>')
    if glass:
        out.append(f'<path d="{inner}" fill="url(#glass-caustic)"/>')
        sheen = (f"M{cx - r},{cy - r}H{cx + r}V{cy - .05 * r}Q{cx},{cy + .3 * r} {cx - r},{cy - .05 * r}Z")
        out.append(f'<path d="{sheen}" fill="url(#glass-hi)" clip-path="url(#in{i})"/>')
        out.append(f'<ellipse cx="{cx - .32 * r:.1f}" cy="{cy - .56 * r:.1f}" rx="{.3 * r:.1f}" ry="{.07 * r:.1f}" '
                   f'transform="rotate(-28 {cx - .32 * r:.1f} {cy - .56 * r:.1f})" fill="#fff" fill-opacity=".6" filter="url(#blur-glint)"/>')
    else:
        out.append(f'<path d="{inner}" fill="url(#sheen)"/>')
    out.append(f'<path d="{inner}" fill="none" stroke="url(#plate-rim)" stroke-width="3" clip-path="url(#in{i})"/>')
    return "".join(out)


def tile(kind, shape, bleed=False):
    """The icon artwork in a 824 px square: obsidian tile clipped to `shape`, with the cell cluster."""
    r, cut, centres = cluster(kind)
    clip = f'<clipPath id="shape"><path d="{shape}"/></clipPath>'
    if kind == "flat":
        cells = [f'<path d="{rounded(hexagon(*c, r), cut)}" fill="{fill}"/>'
                 for c, fill in zip(centres, ("url(#glass)", "#6a65a3", "#6a65a3"))]
        return (f"<defs>{FLAT_DEFS}{clip}</defs><g clip-path=\"url(#shape)\"><path d=\"{shape}\" fill=\"url(#tile)\"/>"
                + "".join(cells) + "</g>")
    cells = "".join(cell_detail(i, c, r, cut, i == 0) for i, c in enumerate(centres))
    rim = "" if bleed else f'<path d="{shape}" fill="none" stroke="url(#tile-rim)" stroke-width="6" clip-path="url(#shape)"/>'
    return (f"<defs>{DETAIL_DEFS}{clip}</defs><g clip-path=\"url(#shape)\"><path d=\"{shape}\" fill=\"url(#tile)\"/>"
            f'<path d="{shape}" fill="url(#tile-sheen)"/>{cells}</g>{rim}')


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
    return svg(f"0 0 {px} {px}", f'<g transform="scale({scale:.5f})">{tile(kind, f"M0 0H{TILE}V{TILE}H0Z", bleed=True)}</g>', px, px)


def icon_mac(kind):
    """Apple's macOS grid: the tile centred on a 1024 px canvas with the standard soft shadow."""
    shadow = (f'<filter id="drop" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="14"/></filter>'
              f'<path d="{squircle()}" transform="translate(100 112)" fill="#000" fill-opacity=".38" filter="url(#drop)"/>')
    return svg("0 0 1024 1024", f'{shadow}<g transform="translate(100 100)">{tile(kind, squircle())}</g>', 1024, 1024)


def outfit():
    path = BRAND / ".cache/Outfit-SemiBold.ttf"
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        css = subprocess.run(["curl", "-fsS", "-A", "Mozilla/4.0", FONT_CSS], check=True, capture_output=True, text=True)
        url = re.search(r"https://[^)]+\.ttf", css.stdout)[0]
        subprocess.run(["curl", "-fsS", "-o", str(path), url], check=True)
    return TTFont(path)


def lettering(font, text, ascender, x, ascender_centre):
    """Path data of `text` from x, sized so the "b" ascender is `ascender` px tall and centred on `ascender_centre`;
    returns (d, end x)."""
    glyphs, cmap = font.getGlyphSet(), font.getBestCmap()
    bounds = BoundsPen(glyphs)
    glyphs[cmap[ord("b")]].draw(bounds)
    scale = ascender / bounds.bounds[3]
    size = scale * font["head"].unitsPerEm
    baseline = ascender_centre + ascender / 2
    paths = []
    for ch in text:
        pen = SVGPathPen(glyphs)
        glyphs[cmap[ord(ch)]].draw(TransformPen(pen, (scale, 0, 0, -scale, x, baseline)))
        paths.append(pen.getCommands())
        x += glyphs[cmap[ord(ch)]].width * scale - size * 0.01
    return " ".join(paths), x + size * 0.01


def wordmark(font, fill):
    h = 120
    d, end = lettering(font, "basa", h * 0.5, h * 1.2, h / 2)
    body = f'<g transform="scale({h / TILE:.5f})">{tile("detail", squircle())}</g><path d="{d}" fill="{fill}"/>'
    return svg(f"0 0 {end:.1f} {h}", body, f"{end * 2:.0f}", f"{h * 2}")


def hex_pattern(width, height, r):
    """Outline of a pointy-top hexagon grid covering the canvas, as one path."""
    w, out = S3 * r, []
    for row in range(int(height / (r * 1.5)) + 2):
        for col in range(int(width / w) + 2):
            pts = hexagon(w * col + (w / 2 if row % 2 else 0), r * 1.5 * row, r)
            out.append("M" + "L".join(f"{x:.1f},{y:.1f}" for x, y in pts) + "Z")
    return "".join(out)


def banner(font, w=1600, h=500):
    size, gap = 300, 80
    _, end = lettering(font, "basa", size * 0.5, 0, 0)
    x0 = (w - (size + gap + end)) / 2
    d, _ = lettering(font, "basa", size * 0.5, x0 + size + gap, h / 2)
    place = f'translate({x0:.1f} {(h - size) / 2:.1f}) scale({size / TILE:.5f})'
    defs = (
        linear("bg", [(0, "#0e0d19", 1), (.55, "#1c1740", 1), (1, "#30278a", 1)], horizontal=True)
        + radial("glow", .5, .5, [(0, "#6b5cf0", .55), (1, "#6b5cf0", 0)])
        + radial("fade", .5, .6, [(0, "#000", 1), (1, "#fff", 1)])
        + f'<mask id="edges"><rect width="{w}" height="{h}" fill="url(#fade)"/></mask>'
        + '<filter id="drop" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="16"/></filter>'
    )
    body = (
        f"<defs>{defs}</defs>"
        f'<rect width="{w}" height="{h}" fill="url(#bg)"/>'
        f'<ellipse cx="{x0 + size / 2:.0f}" cy="{h / 2 + 20}" rx="360" ry="260" fill="url(#glow)"/>'
        f'<path d="{hex_pattern(w, h, 46)}" fill="none" stroke="#b6acff" stroke-opacity=".12" stroke-width="1.5" mask="url(#edges)"/>'
        f'<path d="{squircle()}" transform="{place} translate(0 60)" fill="#000" fill-opacity=".5" filter="url(#drop)"/>'
        f'<g transform="{place}">{tile("detail", squircle())}</g>'
        f'<path d="{d}" fill="{PAPER}"/>'
    )
    return svg(f"0 0 {w} {h}", body, w, h)


def rasterize(svg_path, png_path, w, h=None):
    h = h or w
    with tempfile.TemporaryDirectory() as tmp:
        page = Path(tmp) / "page.html"
        page.write_text(f'<html><body style="margin:0"><img src="{svg_path.as_uri()}" '
                        f'style="width:{w}px;height:{h}px;display:block"></body></html>')
        raw = Path(tmp) / "raw.png"
        subprocess.run([CHROME, "--headless", "--disable-gpu", "--hide-scrollbars",
                        "--default-background-color=00000000", f"--window-size={w},{h}",
                        f"--screenshot={raw}", page.as_uri()], check=True, capture_output=True, timeout=60)
        Image.open(raw).crop((0, 0, w, h)).save(png_path)


def render(svg_text, png_path, w, h=None):
    """Rasterizes SVG text through a scratch file in the cache directory."""
    scratch = BRAND / ".cache/scratch.svg"
    scratch.write_text(svg_text)
    rasterize(scratch, png_path, w, h)
    return Image.open(png_path)


def main():
    font = outfit()
    files = {
        "mark.svg": mark_svg("detail"), "mark-flat.svg": mark_svg("flat"), "favicon.svg": favicon(),
        "wordmark-light.svg": wordmark(font, INK), "wordmark-dark.svg": wordmark(font, PAPER),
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
