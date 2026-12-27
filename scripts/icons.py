"""Draws every icon in src-tauri/icons: a voice scratched into soot, with the stylus
still glowing. Needs Pillow. Run it from anywhere: python scripts/icons.py"""
import math
from pathlib import Path
from PIL import Image, ImageDraw

ICONS = Path(__file__).parent.parent / "src-tauri" / "icons"
SOOT, SCRATCH, LAMP = (17, 17, 16), (235, 231, 220), (242, 162, 60)
OVER = 8  # drawn this much larger, then scaled down

# The line swells and fades like a spoken word. Small sizes get fewer, bolder swings.
WORD = [(.13, .50), (.185, .475), (.25, .57), (.325, .33), (.41, .72), (.495, .25), (.575, .66), (.645, .42), (.71, .535), (.77, .49), (.86, .50)]
SHORT = [(.14, .50), (.30, .27), (.50, .75), (.68, .38), (.83, .50)]


def height(points, x):
    for (x0, y0), (x1, y1) in zip(points, points[1:]):
        if x0 <= x <= x1:
            return y0 + (y1 - y0) * (0.5 - 0.5 * math.cos(math.pi * (x - x0) / (x1 - x0)))
    return points[-1][1]


def draw(size, ink=SCRATCH, tip=LAMP, tile=True, margin=0.0, points=None, stroke=None):
    small = size * (1 - 2 * margin) <= 40
    points = points or (SHORT if small else WORD)
    stroke = stroke or (.10 if small else .054 if size <= 64 else .043)
    image = Image.new("RGBA", (size * OVER, size * OVER), (*(SOOT if tile else ink), 0))
    pen, edge, inner = ImageDraw.Draw(image), size * OVER * margin, size * OVER * (1 - 2 * margin)
    if tile:
        pen.rounded_rectangle((edge, edge, edge + inner - 1, edge + inner - 1), .23 * inner, fill=SOOT)

    def dot(x, y, r, color):
        pen.ellipse([edge + v * inner for v in (x - r, y - r, x + r, y + r)], fill=color)

    first, last = points[0][0], points[-1][0]
    steps = int(inner * 3)
    for i in range(steps + 1):
        x = first + (last - first) * i / steps
        dot(x, height(points, x), stroke / 2, ink)
    if tip:
        dot(*points[-1], .12 if small else .066 if size <= 64 else .058, tip)
    return image.resize((size, size), Image.LANCZOS)


def installer(width, height):
    """Seven lines of a voice, drawn as in ui/trace.js, the last one still being written."""
    image = Image.new("RGBA", (width * OVER, height * OVER), SOOT)
    pen = ImageDraw.Draw(image)
    for line in range(7):
        points = []
        for i in range(int((width - 36) * 4 * (.62 if line == 6 else 1))):
            x, word = 18 + i / 4, i / 88 + line * 2.3
            a = (x + line * 57) / 9 * 2 * math.pi
            swing = (math.sin(a) + .45 * math.sin(a * 1.87 + 1.1) + .25 * math.sin(a * .41 + .4)) / 1.7
            loud = max(.03, math.sin(word) ** 2 * (.6 + .4 * math.sin(word * .37 + line)))
            points.append((x * OVER, (height * (line + 1) / 8 + loud * 14 * swing) * OVER))
        light = .4 + .6 * line / 6
        pen.line(points, tuple(round(s + (c - s) * light) for c, s in zip(SCRATCH, SOOT)), round(1.2 * OVER), "curve")
    (x, y), r = points[-1], 3.2 * OVER
    pen.ellipse((x - r, y - r, x + r, y + r), LAMP)
    return image.resize((width, height), Image.LANCZOS)


def save(name, image):
    image.save(ICONS / name, optimize=True)


if __name__ == "__main__":
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    draw(256).save(ICONS / "icon.ico", sizes=[(s, s) for s in sizes], append_images=[draw(s) for s in sizes[:-1]])
    # Apple leaves a margin around the tile.
    apple = [16, 32, 64, 128, 256, 512, 1024]
    draw(1024, margin=.098).save(ICONS / "icon.icns", append_images=[draw(s, margin=.098) for s in apple[:-1]])
    for name, size in {"32x32.png": 32, "128x128.png": 128, "128x128@2x.png": 256, "icon.png": 512}.items():
        save(name, draw(size))
    # The Windows installer: a page of scratched soot beside its text, and the tile on its header.
    installer(164, 314).convert("RGB").save(ICONS / "installer-side.bmp")
    header = Image.new("RGB", (150, 57), "white")
    header.paste(tile := draw(41), (101, 8), tile)
    header.save(ICONS / "installer-top.bmp")
    # In the tray the amber is kept for when the microphone is on.
    save("tray.png", draw(32, tip=None))
    save("tray-live.png", draw(32, ink=LAMP))
    wide = [((x - .14) / .69 * .88 + .06, (y - .5) * 1.5 + .5) for x, y in SHORT]
    save("tray-mac.png", draw(44, ink=(0, 0, 0), tip=None, tile=False, points=wide, stroke=.095))
    save("tray-mac-live.png", draw(44, ink=LAMP, tip=None, tile=False, points=wide, stroke=.095))
