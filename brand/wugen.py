#!/usr/bin/env python3
"""Draw the Wugen mark: brand/ (SVG, PNG), the game's window icon and the
Android launcher icon. Needs Pillow.

    python3 brand/wugen.py
"""
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
PAPER, INK, RED = "#f7f5ef", "#181816", "#e0201e"
# X paper, r red; a hit on the last stroke, like the title's red shadow
MARK = [
    "XX.....XX",
    "XX.....XX",
    "XX..X..XX",
    "XX..X..XX",
    "XX.XXX.XX",
    "XXXX.XXXX",
    "XXX...XXX",
    "XX.....rr",
]
W, H = len(MARK[0]), len(MARK)


def cells():
    for y, row in enumerate(MARK):
        for x, c in enumerate(row):
            if c != ".":
                yield x, y, RED if c == "r" else None


def png(size, cell, background=INK, letter=PAPER):
    im = Image.new("RGBA", (size, size), background or (0, 0, 0, 0))
    ox, oy = (size - W * cell) // 2, (size - H * cell) // 2
    for x, y, c in cells():
        x0, y0 = ox + x * cell, oy + y * cell
        im.paste(c or letter, (x0, y0, x0 + cell, y0 + cell))
    return im


def svg(background, letter):
    s = f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 13 13" shape-rendering="crispEdges">'
    if background:
        s += f'<rect width="13" height="13" fill="{background}"/>'
    for x, y, c in cells():
        s += f'<rect x="{x + 2}" y="{y + 2.5}" width="1" height="1" fill="{c or letter}"/>'
    return s + "</svg>\n"


def vector(letter, red):
    """Adaptive icon layer: 108 dp, the launcher may cut all but the middle 66."""
    cell = 6
    ox, oy = (108 - W * cell) // 2, (108 - H * cell) // 2
    paths = {letter: "", red: ""}
    for x, y, c in cells():
        paths[red if c else letter] += f"M{ox + x * cell},{oy + y * cell}h{cell}v{cell}h-{cell}z"
    body = "".join(
        f'\n    <path android:fillColor="{c}" android:pathData="{d}" />' for c, d in paths.items() if d)
    return ('<?xml version="1.0" encoding="utf-8"?>\n'
            '<!-- made by brand/wugen.py -->\n'
            '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
            '    android:width="108dp" android:height="108dp"\n'
            f'    android:viewportWidth="108" android:viewportHeight="108">{body}\n</vector>\n')


def main():
    out = ROOT / "brand"
    (out / "wugen.svg").write_text(svg(INK, PAPER))
    (out / "wugen-claro.svg").write_text(svg(None, INK))
    (out / "wugen-escuro.svg").write_text(svg(None, PAPER))
    png(1024, 78).save(out / "wugen-1024.png")
    png(512, 39).save(out / "wugen-512.png")
    png(128, 10).save(ROOT / "motif/brand/icon.webp", lossless=True)
    png(512, 39).save(ROOT / "motif/brand/icon_source.webp", lossless=True)
    png(256, 20).save(ROOT / "motif/brand/rugen.png")
    png(64, 5).save(ROOT / "motif/brand/rugen.ico", sizes=[(64, 64), (48, 48), (32, 32), (16, 16)])
    res = ROOT / "android/app/src/main/res"
    (res / "drawable").mkdir(exist_ok=True)
    (res / "drawable/ic_mark.xml").write_text(vector(PAPER, RED))
    # themed icons: the launcher picks the colour, so only the shape counts
    (res / "drawable/ic_mono.xml").write_text(vector("#ffffff", "#ffffff"))
    (res / "mipmap-anydpi-v26").mkdir(exist_ok=True)
    (res / "mipmap-anydpi-v26/ic_launcher.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
        '    <background android:drawable="@color/ink" />\n'
        '    <foreground android:drawable="@drawable/ic_mark" />\n'
        '    <monochrome android:drawable="@drawable/ic_mono" />\n'
        '</adaptive-icon>\n')
    (res / "values/colors.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n<resources>\n'
        f'    <color name="ink">{INK}</color>\n</resources>\n')
    png(192, 14).save(res / "mipmap-xxxhdpi/ic_launcher.png")


main()
