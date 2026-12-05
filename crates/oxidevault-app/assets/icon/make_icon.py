#!/usr/bin/env python3
"""Draw the OxideVault app icon as a 1024x1024 PNG, using only the Python standard library.

A rounded-square tile in the brand primary (#A9441A, see docs/specs/00-blueprint/blueprint.md)
with a vault dial ring and a keyhole in the page colour. scripts/make-dev-app.sh scales it with
`sips` and packs the sizes with `iconutil`.

Usage: make_icon.py OUTPUT.png
"""
import struct
import sys
import zlib

SIZE = 1024
PRIMARY = (0xA9, 0x44, 0x1A)
MARK = (0xFB, 0xF9, 0xF6)

# The tile follows the macOS icon grid: 824 px square in a 1024 px canvas, corner radius ~185.
TILE_HALF = 412.0
TILE_RADIUS = 185.0
CENTRE = SIZE / 2


def tile_distance(x, y):
    """Signed distance to the rounded square (negative inside)."""
    qx = abs(x - CENTRE) - (TILE_HALF - TILE_RADIUS)
    qy = abs(y - CENTRE) - (TILE_HALF - TILE_RADIUS)
    outside = (max(qx, 0.0) ** 2 + max(qy, 0.0) ** 2) ** 0.5
    return outside + min(max(qx, qy), 0.0) - TILE_RADIUS


def ring_distance(x, y):
    """Signed distance to the dial ring (radius 270, 30 px thick) around the centre."""
    return abs(((x - CENTRE) ** 2 + (y - CENTRE) ** 2) ** 0.5 - 270.0) - 15.0


KEY_CENTRE_Y = 460.0
KEY_RADIUS = 92.0
# The keyhole's stem: a trapezoid from y=520 (half-width 40) to y=690 (half-width 76).
STEM = ((CENTRE - 40, 520.0), (CENTRE + 40, 520.0), (CENTRE + 76, 690.0), (CENTRE - 76, 690.0))


def stem_distance(x, y):
    """Distance to the convex stem: the largest signed distance to its four edges."""
    best = -1e9
    for i in range(4):
        (x1, y1), (x2, y2) = STEM[i], STEM[(i + 1) % 4]
        ex, ey = x2 - x1, y2 - y1
        length = (ex * ex + ey * ey) ** 0.5
        # Points are listed clockwise on screen, so the outward normal is (ey, -ex).
        d = ((x - x1) * ey - (y - y1) * ex) / length
        best = max(best, d)
    return best


def keyhole_distance(x, y):
    circle = ((x - CENTRE) ** 2 + (y - KEY_CENTRE_Y) ** 2) ** 0.5 - KEY_RADIUS
    return min(circle, stem_distance(x, y))


def coverage(distance):
    """Anti-aliased coverage of a shape from its signed distance at a pixel centre."""
    return min(1.0, max(0.0, 0.5 - distance))


def pixel(px, py):
    x, y = px + 0.5, py + 0.5
    tile = coverage(tile_distance(x, y))
    if tile == 0.0:
        return (0, 0, 0, 0)
    mark = max(coverage(ring_distance(x, y)), coverage(keyhole_distance(x, y)))
    colour = [round(PRIMARY[i] * (1 - mark) + MARK[i] * mark) for i in range(3)]
    return (*colour, round(255 * tile))


def png(width, height, rows):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    raw = b"".join(b"\x00" + bytes(row) for row in rows)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: make_icon.py OUTPUT.png")
    rows = []
    for py in range(SIZE):
        row = bytearray()
        for px in range(SIZE):
            row.extend(pixel(px, py))
        rows.append(row)
    with open(sys.argv[1], "wb") as out:
        out.write(png(SIZE, SIZE, rows))


main()
