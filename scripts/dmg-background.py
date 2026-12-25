#!/usr/bin/env python3
"""Draws the picture behind the icons in the disk image's window (packaging/dmg/background.svg): the
app header's dot pattern on the light theme's surface, and an arrow from Track to Applications made of
the same dots. scripts/build-dmg-background.sh renders it into the two PNGs.

Always light, in dark mode too: over a picture Finder keeps the icons' names black.
The window's size and the icons' places are in scripts/dmg-dsstore.py; keep the two together.
"""
import math
import sys

# Points. The window shows about 400 of the height, depending on the macOS version's title bar.
W, H = 640, 410
MIDDLE = 184  # the icons' centres (ICONS in dmg-dsstore.py), and so the arrow
# Palette::light() (ui/theme.rs): text, accent.
TEXT, ACCENT = "#1f2328", "#0f7f74"
ANGLE = 2  # the header pattern's tilt (ui/header_dots.rs)
STEPS = 16  # shades each colour is drawn in


def shade(seed, i, j):
    """A number in [0, 1) for grid cell (i, j), as in ui/header_dots.rs (splitmix64)."""
    mask = (1 << 64) - 1
    z = seed ^ ((((i & 0xFFFFFFFF) << 32 | (j & 0xFFFFFFFF)) * 0x9E3779B97F4A7C15) & mask)
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & mask
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & mask
    z ^= z >> 31
    return (z >> 40) / (1 << 24)


def smooth(a, b, x):
    """0 at a, 1 at b, eased between."""
    t = max(0.0, min(1.0, (x - a) / (b - a)))
    return t * t * (3 - 2 * t)


def cells(spacing):
    """(i, j, x, y, x on the page, y on the page) of the pattern's grid over the picture. x and y are
    before the tilt (svg() tilts the whole pattern at once); (0, 0) is midway between the icons."""
    sin, cos = math.sin(math.radians(ANGLE)), math.cos(math.radians(ANGLE))
    n = math.ceil(math.hypot(W, H) / spacing)
    for j in range(-n, n + 1):
        for i in range(-n, n + 1):
            x, y = i * spacing, j * spacing
            px, py = W / 2 + x * cos - y * sin, MIDDLE + x * sin + y * cos
            if -spacing < px < W + spacing and -spacing < py < H + spacing:
                yield i, j, x, y, px, py


def paths(dots, side, colour, strongest):
    """The dots [(x, y, alpha)] as one path for each of a few shades, as the app paints them."""
    shades = {}
    for x, y, alpha in dots:
        step = math.ceil(alpha / strongest * STEPS)
        shades.setdefault(step, []).append(f"M{x - side / 2:g} {y - side / 2:g}h{side}v{side}h-{side}z")
    out = []
    for step, squares in sorted(shades.items()):
        alpha = (step - 0.5) / STEPS * strongest
        out.append(f'<path fill="{colour}" fill-opacity="{alpha:.3f}" d="' + "".join(squares) + '"/>\n')
    return "".join(out)


def pattern():
    """Grey dots of random depth at the top and bottom, clear of the icons and their names, fainter
    toward the left."""
    dots = []
    for i, j, x, y, px, py in cells(5):
        edge = smooth(110, 20, py) + 0.75 * smooth(300, H, py)
        alpha = shade(11, i, j) ** 2.2 * 0.17 * edge * (0.25 + 0.75 * px / W)
        if alpha >= 0.006:
            dots.append((x, y, alpha))
    return paths(dots, 3, TEXT, 0.17)


def arrow():
    """Dots in the key colour that gather toward Applications."""
    tail, tip, head = -8, 8, 4
    dots = []
    for i, j, x, y, _, _ in cells(7):
        from_tip = tip - i
        in_head = 0 <= from_tip <= head and abs(j) <= from_tip
        in_shaft = tail <= i <= tip - head and abs(j) <= 1
        if not (in_head or in_shaft):
            continue
        t = (i - tail) / (tip - tail)
        depth = shade(5, i, j)
        grain = 0.55 + 0.45 * depth if t < 0.8 else 0.8 + 0.2 * depth
        dots.append((x, y, (0.10 + 0.90 * smooth(-0.05, 0.7, t)) * grain))
    return paths(dots, 5, ACCENT, 1.0)


def svg():
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}">
<defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#eef0f1"/></linearGradient></defs>
<rect width="{W}" height="{H}" fill="url(#bg)"/>
<g transform="translate({W / 2:g} {MIDDLE}) rotate({ANGLE})">
{pattern()}{arrow()}</g>
</svg>
'''


if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else "packaging/dmg/background.svg"
    with open(out, "w") as f:
        f.write(svg())
