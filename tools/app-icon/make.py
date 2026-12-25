"""Draws the app's icon in every size Windows and macOS show it in, and writes packaging/assets/Fakt-utils.ico
and Fakt-utils.icns.

    python tools/app-icon/make.py [preview.png]        (needs Pillow)

Each size is drawn for itself, with the edges of the sheet and its two lines on whole pixels: a large
picture made smaller has them blurred. The shape is that of `Logo` in crates/fakt-slint/ui/theme.slint.
In the .ico, 256 and 128 are the pictures Linux uses, as they are. On a Mac the sheet has room around it, as the
other programs' icons there.
"""
import io, struct, sys
from pathlib import Path
from PIL import Image, ImageDraw

ASSETS = Path(__file__).resolve().parents[2] / 'packaging/assets'
# In the title and the lists, on the taskbar and between windows, at 100 to 300 percent.
SIZES = sorted({round(base * scale / 100) for base in (16, 24, 32) for scale in (100, 125, 150, 175, 200, 225, 250, 300)} | {64})
BLUE, GOLD = (0x2e, 0x5e, 0x89, 255), (0xf7, 0xc1, 0x4a, 255)
FINE = 16


def drawn(size):
    s = size / 256
    whole = lambda v: int(v * s + 0.5)
    left, top, bottom = whole(22.6), whole(1), size
    right = size - left
    big = Image.new('RGBA', (size * FINE, size * FINE), BLUE[:3] + (0,))
    draw = ImageDraw.Draw(big)
    at = lambda *points: [(x * FINE, y * FINE) for x, y in points]

    # The sheet, without its upper right corner. The mask keeps the fold inside the sheet.
    sheet = Image.new('L', big.size, 0)
    mask = ImageDraw.Draw(sheet)
    mask.rounded_rectangle([left * FINE, top * FINE, right * FINE - 1, bottom * FINE - 1], 30 * s * FINE, 255)
    fold = max(whole(59), 4)
    mask.polygon(at((right - fold, top), (right, top), (right, top + fold)), 0)
    big.paste(BLUE, (0, 0), sheet)
    corner = Image.new('L', big.size, 0)
    r = 34 * s
    ImageDraw.Draw(corner).rounded_rectangle([(right - fold) * FINE, (top - r) * FINE, (right + r) * FINE, (top + fold) * FINE - 1], r * FINE, 255)
    gold = Image.new('RGBA', big.size, GOLD)
    both = Image.composite(corner, Image.new('L', big.size, 0), sheet)
    big.paste(gold, (0, 0), both)

    # The two brackets, alike on both sides of the middle.
    wide = max(17 * s, 1.7)
    middle, tip = size / 2, whole(125.5) + (0.5 if size < 40 else 0)
    tall = 48.5 * s
    for side in (-1, 1):
        points = [(middle + side * x * s, tip + y * tall) for x, y in ((25.5, -1), (70, 0), (25.5, 1))]
        draw.line(at(*points), GOLD, round(wide * FINE), 'curve')
        for x, y in at(*points):
            half = wide * FINE / 2
            draw.ellipse([x - half, y - half, x + half, y + half], GOLD)

    # The two lines: whole pixels, and as strong as the brackets.
    high = max(whole(6), 1)
    from_x, first = whole(50), whole(211)
    second = first + high + max(whole(12), 1)
    for y, to in ((first, 128), (second, 93)):
        if y + high >= size:
            continue  # No room under the first in the smallest.
        draw.rectangle([from_x * FINE, y * FINE, whole(to) * FINE - 1, (y + high) * FINE - 1], GOLD)

    # Premultiplied, so that no edge takes the color of what is not there.
    small = big.convert('RGBa').resize((size, size), Image.BOX)
    return small.convert('RGBA')


def on_mac(size):
    """The sheet on a square of `size`, nine tenths as high."""
    inner = round(size * 0.9 / 2) * 2
    picture = Image.new('RGBA', (size, size), BLUE[:3] + (0,))
    picture.paste(drawn(inner), ((size - inner) // 2, (size - inner) // 2))
    return picture


def png_of(picture):
    png = io.BytesIO()
    picture.save(png, 'PNG', optimize=True)
    return png.getvalue()


def write_icns():
    # The names Apple gave them: 16, 32, 128, 256 and 512, each also for a screen with twice the pixels.
    kinds = {b'icp4': 16, b'icp5': 32, b'ic07': 128, b'ic08': 256, b'ic09': 512, b'ic11': 32, b'ic12': 64, b'ic13': 256, b'ic14': 512, b'ic10': 1024}
    pictures = {size: png_of(on_mac(size)) for size in set(kinds.values())}
    body = b''.join(kind + struct.pack('>I', 8 + len(pictures[size])) + pictures[size] for kind, size in kinds.items())
    (ASSETS / 'Fakt-utils.icns').write_bytes(b'icns' + struct.pack('>I', 8 + len(body)) + body)


def main():
    write_icns()
    pictures = {size: drawn(size) for size in SIZES} | {size: Image.open(ASSETS / f'{size}x{size}.png').convert('RGBA') for size in (128, 256)}
    head, body, at = struct.pack('<HHH', 0, 1, len(pictures)), b'', 6 + 16 * len(pictures)
    for size, picture in sorted(pictures.items()):
        png = png_of(picture)
        head += struct.pack('<BBBBHHII', size % 256, size % 256, 0, 0, 1, 32, len(png), at + len(body))
        body += png
    (ASSETS / 'Fakt-utils.ico').write_bytes(head + body)
    print(len(head + body), 'bytes:', *sorted(pictures))
    if len(sys.argv) > 1:
        sheet = Image.new('RGB', (1640, 560), (243, 234, 214))
        x = y = 8
        for size in (16, 20, 24, 30, 32, 36, 48, 60, 64):
            large = pictures[size].resize((size * (256 // size),) * 2, Image.NEAREST)
            if x + large.width > 1640:
                x, y = 8, y + 272
            sheet.paste(large, (x, y), large)
            x += large.width + 12
        sheet.save(sys.argv[1])


main()
