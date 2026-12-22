#!/usr/bin/env python3
"""Draws the Christmas start screen's street as two SVG files for the window (ChristmasStreet).

christmas-street.txt is the Java app's own art: one shape a line, layer S (the street, 1440 x 420) or W
(the gold snowflakes at the sides, 260 x 380). Run it after copying a newer christmas-street.txt:
    python3 gen.py   (writes ../ui/christmas/street.svg, bulbs.svg and dust.svg)
A shape with a twinkle delay gets class "tw" and its delay, so the window can make it glow.
"""
import math
import os
from xml.sax.saxutils import quoteattr

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "ui", "christmas")


def colour(hex_):
    rgb = hex_[:7]
    alpha = int(hex_[7:9], 16) / 255 if len(hex_) >= 9 else None
    return rgb, alpha


def paint(text, defs, prefix):
    """(value, opacity or None); a gradient goes into defs."""
    if text == "-":
        return "none", None
    if text.startswith("#"):
        return colour(text)
    f = text.split("|")
    proportional = f[1] == "1"
    stops = []
    for stop in f[-1].split(","):
        offset, c = stop.split(":", 1)
        rgb, a = colour(c)
        stops.append(f'<stop offset="{offset}" stop-color="{rgb}"' + (f' stop-opacity="{a:.3f}"' if a is not None else "") + "/>")
    v = [float(x) for x in f[2:-1]]
    gid = f"{prefix}{len(defs)}"
    units = "objectBoundingBox" if proportional else "userSpaceOnUse"
    if f[0] == "L":
        defs.append(f'<linearGradient id="{gid}" gradientUnits="{units}" x1="{v[0]}" y1="{v[1]}" x2="{v[2]}" y2="{v[3]}">{"".join(stops)}</linearGradient>')
    else:
        cx, cy, r, fx, fy = v
        # JavaFX keeps the focus inside the circle (at most 0.99 of the radius).
        d = math.hypot(fx - cx, fy - cy)
        if r > 0 and d > 0.99 * r:
            k = 0.99 * r / d
            fx, fy = cx + (fx - cx) * k, cy + (fy - cy) * k
        defs.append(f'<radialGradient id="{gid}" gradientUnits="{units}" cx="{cx}" cy="{cy}" r="{r}" fx="{fx}" fy="{fy}">{"".join(stops)}</radialGradient>')
    return f"url(#{gid})", None


def build(layer, width, height, twinkling=None):
    """The shapes of one layer; with twinkling True only the twinkling bulbs, with False all the others."""
    defs, shapes = [], []
    for line in open(os.path.join(HERE, "christmas-street.txt"), encoding="utf-8"):
        line = line.rstrip("\n")
        if not line.strip() or line.startswith("#"):
            continue
        f = line.split("\t")
        if f[0] != layer:
            continue
        path, fill, stroke, sw, dashes, cap, join, opacity, rule, twinkle = f[1:11]
        if twinkling is not None and (twinkle != "-") != twinkling:
            continue
        fv, fa = paint(fill, defs, f"{layer.lower()}g")
        sv, sa = paint(stroke, defs, f"{layer.lower()}g")
        a = [f"d={quoteattr(path)}", f'fill="{fv}"']
        if fa is not None:
            a.append(f'fill-opacity="{fa:.3f}"')
        if fill != "-" and rule == "evenodd":
            a.append('fill-rule="evenodd"')
        if stroke != "-":
            a += [f'stroke="{sv}"', f'stroke-width="{sw}"', 'stroke-miterlimit="4"']
            if sa is not None:
                a.append(f'stroke-opacity="{sa:.3f}"')
            if cap != "butt":
                a.append(f'stroke-linecap="{cap}"')
            if join != "miter":
                a.append(f'stroke-linejoin="{join}"')
            if dashes != "-":
                a.append(f'stroke-dasharray="{dashes}"')
        if opacity != "1":
            a.append(f'opacity="{opacity}"')
        if twinkle != "-":
            # glint(time + delay) in a 3.6 s cycle: a negative CSS delay starts each bulb at its own point.
            start = (float(twinkle) % 3.6 + 3.6) % 3.6
            a.append(f'class="tw" style="--o:{opacity};animation-delay:-{start:.2f}s"')
        shapes.append(f"<path {' '.join(a)}/>")
    # The street's sleigh and stars rise above its box: the picture keeps 120 units of sky above it, and its
    # bottom stays the box's bottom.
    top = 120 if layer == "S" else 0
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 {-top} {width} {height + top}" overflow="visible">'
            + (f"<defs>{''.join(defs)}</defs>" if defs else "") + "".join(shapes) + "</svg>\n")


def main():
    os.makedirs(OUT, exist_ok=True)
    # The street is drawn once as a picture; only the bulbs that twinkle are a layer of their own above it,
    # so a glow repaints a few small shapes and not the whole street.
    open(os.path.join(OUT, "street.svg"), "w", encoding="utf-8").write(build("S", 1440, 420, False))
    open(os.path.join(OUT, "bulbs.svg"), "w", encoding="utf-8").write(build("S", 1440, 420, True))
    open(os.path.join(OUT, "dust.svg"), "w", encoding="utf-8").write(build("W", 260, 380))


if __name__ == "__main__":
    main()
