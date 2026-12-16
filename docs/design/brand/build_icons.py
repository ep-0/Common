"""Build the Common Book app icon PNGs and app.ico from app-icon.svg.

Usage (from any directory; needs Pillow >= 10 and Google Chrome):
    python build_icons.py                # renders app-icon.svg with headless Chrome
    python build_icons.py master.png     # reuse an existing 3840x3840 RGBA render

Sizes 32/64/128/256 are exact box-filter reductions of one 3840 px render (3840
is the LCM of every size, so each output pixel is the true area coverage).
Sizes 40/48 use the same drawing re-snapped to their own pixel grid (hinted_svg).
Sizes 16, 20 and 24 are hand-tuned bitmaps (GLYPHS below) on a full-bleed tile.
"""

import os
import subprocess
import sys
import tempfile

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
SVG = os.path.join(HERE, "app-icon.svg")
OUT_PNG = os.path.join(HERE, "png")
CHROME = r"C:\Program Files\Google\Chrome\Application\chrome.exe"
MASTER = 3840
BRAND = (0x5E, 0x5C, 0xE6)  # accent.brand in docs/design/studio-tokens.json
WHITE = (0xFF, 0xFF, 0xFF)
VECTOR_SIZES = (32, 64, 128, 256)   # master grid lands on whole pixels
HINTED_SIZES = (40, 48)             # re-snapped geometry, see hinted_svg()
ALL_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)

# Hand-tuned glyphs. Each char is the white glyph's coverage over the indigo tile:
#   '#' 1.0   '+' 0.6   '-' 0.35   '.' 0 (tile)
# Rows/cols are listed only for the glyph area; the tile itself is full-bleed with
# an anti-aliased corner radius (TILE_RADIUS) computed by supersampling.
GLYPHS = {
    # 16 px: 1 px page outlines, 2 px shared spine (keeps the glyph centred on an
    # even grid), a 2x1 notch at the top so the pages read as open, foot below.
    16: (3, 4, [
        "####..####",
        "#...##...#",
        "#...##...#",
        "#...##...#",
        "#...##...#",
        "#...##...#",
        "##########",
        "...-##-...",
    ]),
    # 20 px: same construction, one more column of page and a 2-row foot.
    20: (4, 5, [
        "#####..#####",
        "#....##....#",
        "#....##....#",
        "#....##....#",
        "#....##....#",
        "#....##....#",
        "#....##....#",
        "############",
        "....-##-....",
        ".....++.....",
    ]),
    # 24 px: 2 px strokes everywhere (spine = stems), notch 2x1, rounded inner
    # corners where the top edge curls into the spine, 2-row foot with fillets.
    24: (5, 6, [
        "+#####..#####+",
        "##############",
        "##...-##-...##",
        "##....##....##",
        "##....##....##",
        "##....##....##",
        "##....##....##",
        "##....##....##",
        "##############",
        "+############+",
        ".....-##-.....",
        "......++......",
    ]),
}
TILE_RADIUS = {16: 3.7, 20: 4.7, 24: 5.6}  # = 56/240 of the tile, as in the SVG
LEVEL = {"#": 1.0, "+": 0.6, "-": 0.35, ".": 0.0}


def hinted_svg(n):
    """The SVG geometry re-snapped to an n-px grid: even stroke width, every stem
    and bar edge on a whole pixel, glyph centred. Used where 256/n is not a
    multiple of 8 (40, 48), so the master's 8-unit grid would land mid-pixel."""
    k = n / 256
    w = 2 * round(8 * k)                 # 40 -> 2 px, 48 -> 4 px
    sx, sp = round(64 * k), n / 2        # outer stem centre, spine centre
    top, bar, foot = round(72 * k), round(160 * k), round(184 * k)
    r = 24 * k
    ins = round(8 * k)
    ex = n - sx
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {n} {n}">'
        f'<rect x="{ins}" y="{ins}" width="{n - 2 * ins}" height="{n - 2 * ins}" '
        f'rx="{56 * k}" fill="#5E5CE6"/>'
        f'<g fill="none" stroke="#FFFFFF" stroke-width="{w}" stroke-linecap="round" '
        f'stroke-linejoin="round">'
        f'<path d="M{sx} {top}H{sp - r}A{r} {r} 0 0 1 {sp} {top + r}V{foot}'
        f'A{r} {r} 0 0 0 {sp - r} {bar}H{sx}Z"/>'
        f'<path d="M{ex} {top}H{sp + r}A{r} {r} 0 0 0 {sp} {top + r}V{foot}'
        f'A{r} {r} 0 0 1 {sp + r} {bar}H{ex}Z"/></g></svg>'
    )


def render_master(path, svg=SVG):
    """Render an SVG file to a transparent MASTER x MASTER PNG with headless Chrome."""
    tmp = tempfile.mkdtemp(prefix="cb-icon-")
    html = os.path.join(tmp, "wrap.html")
    svg_url = "file:///" + svg.replace("\\", "/").replace(" ", "%20")
    with open(html, "w", encoding="utf-8") as f:
        f.write(
            "<!doctype html><html><head><style>html,body{margin:0;background:transparent}"
            f"img{{display:block;width:{MASTER}px;height:{MASTER}px}}</style></head>"
            f'<body><img src="{svg_url}"></body></html>'
        )
    subprocess.run(
        [
            CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars",
            "--force-device-scale-factor=1", "--default-background-color=00000000",
            f"--user-data-dir={os.path.join(tmp, 'profile')}",
            f"--window-size={MASTER},{MASTER}", f"--screenshot={path}",
            "file:///" + html.replace("\\", "/"),
        ],
        check=True,
        capture_output=True,
    )


def tile_alpha(size, radius, ss=16):
    """Coverage of a full-bleed rounded square, supersampled ss x ss per pixel."""
    alpha = Image.new("L", (size, size))
    px = alpha.load()
    for y in range(size):
        for x in range(size):
            hits = 0
            for sy in range(ss):
                for sx in range(ss):
                    fx = x + (sx + 0.5) / ss
                    fy = y + (sy + 0.5) / ss
                    cx = min(max(fx, radius), size - radius)
                    cy = min(max(fy, radius), size - radius)
                    if (fx - cx) ** 2 + (fy - cy) ** 2 <= radius * radius:
                        hits += 1
            px[x, y] = round(255 * hits / (ss * ss))
    return alpha


def hand_tuned(size):
    x0, y0, rows = GLYPHS[size]
    widths = {len(r) for r in rows}
    assert len(widths) == 1, f"ragged glyph rows at {size}px"
    w = widths.pop()
    # Symmetry and centring checks: the glyph box must be centred on the tile.
    assert all(r == r[::-1] for r in rows), f"{size}px glyph is not mirror-symmetric"
    assert 2 * x0 + w == size and 2 * y0 + len(rows) == size, f"{size}px glyph off-centre"
    alpha = tile_alpha(size, TILE_RADIUS[size])
    img = Image.new("RGBA", (size, size))
    a = alpha.load()
    px = img.load()
    for y in range(size):
        for x in range(size):
            c = 0.0
            if y0 <= y < y0 + len(rows) and x0 <= x < x0 + w:
                c = LEVEL[rows[y - y0][x - x0]]
            rgb = tuple(round(b + (wv - b) * c) for b, wv in zip(BRAND, WHITE))
            px[x, y] = rgb + (a[x, y],)
    return img


def main():
    os.makedirs(OUT_PNG, exist_ok=True)
    if len(sys.argv) > 1:
        master_path = sys.argv[1]
    else:
        master_path = os.path.join(tempfile.mkdtemp(prefix="cb-icon-"), "master.png")
        render_master(master_path)
    master = Image.open(master_path).convert("RGBA")
    assert master.size == (MASTER, MASTER), master.size
    assert master.getpixel((0, 0))[3] == 0, "master render is not transparent"
    pre = master.convert("RGBa")  # premultiplied, so edge pixels average correctly

    frames = {}
    for s in VECTOR_SIZES:
        frames[s] = pre.reduce(MASTER // s).convert("RGBA")
    for s in HINTED_SIZES:
        tmp = tempfile.mkdtemp(prefix="cb-icon-")
        svg_path = os.path.join(tmp, f"hinted-{s}.svg")
        with open(svg_path, "w", encoding="utf-8") as f:
            f.write(hinted_svg(s))
        png_path = os.path.join(tmp, f"hinted-{s}.png")
        render_master(png_path, svg_path)
        hinted = Image.open(png_path).convert("RGBa")
        frames[s] = hinted.reduce(MASTER // s).convert("RGBA")
    for s in GLYPHS:
        frames[s] = hand_tuned(s)
    for s in ALL_SIZES:
        frames[s].save(os.path.join(OUT_PNG, f"app-icon-{s}.png"), optimize=True)

    # Pillow writes the largest image and takes exact-size frames from append_images.
    ordered = [frames[s] for s in sorted(ALL_SIZES, reverse=True)]
    ordered[0].save(
        os.path.join(HERE, "app.ico"),
        format="ICO",
        sizes=[(s, s) for s in ALL_SIZES],
        append_images=ordered[1:],
    )


if __name__ == "__main__":
    main()
