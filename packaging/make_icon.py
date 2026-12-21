#!/usr/bin/env python3
"""Renders the Wavelet app icon (assets/icon-1024.png) with the standard library only.

Usage: python3 packaging/make_icon.py
"""
import math
import struct
import sys
import zlib
from pathlib import Path

S = 1024


def sd_round_rect(px, py, cx, cy, hw, hh, r):
    qx = abs(px - cx) - (hw - r)
    qy = abs(py - cy) - (hh - r)
    return math.hypot(max(qx, 0.0), max(qy, 0.0)) + min(max(qx, qy), 0.0) - r


def lerp(a, b, t):
    return a + (b - a) * t


def mix(c1, c2, t):
    return tuple(lerp(a, b, t) for a, b in zip(c1, c2))


def over(dst, src, a):
    return tuple(d * (1 - a) + s * a for d, s in zip(dst, src))


def cov(d):  # signed distance -> 1px anti-aliased coverage
    return max(0.0, min(1.0, 0.5 - d))


# macOS-style icon: rounded square with ~10% margin
M = 100
HALF = (S - 2 * M) / 2
CENTER = S / 2
RADIUS = 0.225 * (S - 2 * M)

BG_TOP = (36, 30, 84)
BG_BOT = (14, 14, 32)
GLOW = (124, 92, 255)

# symmetric waveform, heights as a fraction of the available half-height
HEIGHTS = [0.16, 0.30, 0.46, 0.66, 0.90, 0.58, 0.78, 0.40, 0.24, 0.12]
n = len(HEIGHTS)
BAR_W = 38
GAP = 22
total = n * BAR_W + (n - 1) * GAP
x0 = CENTER - total / 2
MAXH = 300
bars = []
for i, h in enumerate(HEIGHTS):
    cx = x0 + BAR_W / 2 + i * (BAR_W + GAP)
    bars.append((cx, h * MAXH))
CY = CENTER + 6

rows = []
for y in range(S):
    row = bytearray()
    for x in range(S):
        px, py = x + 0.5, y + 0.5
        d = sd_round_rect(px, py, CENTER, CENTER, HALF, HALF, RADIUS)
        a = cov(d)
        if a <= 0.0:
            row += b"\x00\x00\x00\x00"
            continue
        t = (py - M) / (S - 2 * M)
        col = mix(BG_TOP, BG_BOT, t)
        # soft violet glow behind the wave
        g = max(0.0, 1.0 - math.hypot(px - CENTER, py - CY) / 420.0)
        col = over(col, GLOW, 0.30 * g * g)
        # wave bars (rounded capsules) with a vertical lavender -> white gradient
        for cx, hh in bars:
            bd = sd_round_rect(px, py, cx, CY, BAR_W / 2, hh, BAR_W / 2)
            ba = cov(bd)
            if ba > 0.0:
                u = (py - (CY - hh)) / (2 * hh)
                bc = mix((255, 255, 255), (168, 150, 255), max(0.0, min(1.0, u)))
                col = over(col, bc, ba)
        # thin inner highlight on the top edge of the tile
        edge = cov(abs(d + 2.0) - 1.0)
        col = over(col, (255, 255, 255), 0.10 * edge * (1.0 - t))
        row += bytes((int(col[0]), int(col[1]), int(col[2]), int(a * 255)))
    rows.append(bytes(row))


def png(rows, w, h):
    raw = b"".join(b"\x00" + r for r in rows)

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


out = Path(__file__).resolve().parent.parent / "assets" / "icon-1024.png"
out.parent.mkdir(exist_ok=True)
out.write_bytes(png(rows, S, S))
print("wrote", out, file=sys.stderr)
