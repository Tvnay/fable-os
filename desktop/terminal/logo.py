#!/usr/bin/env python3
"""Draws logo.txt, the trident for fastfetch, from the logo itself. Every character is four pixels."""
import subprocess
from pathlib import Path

here = Path(__file__).parent
cols, rows = 24, 20
OVER = 8  # finer drawing that is averaged, so edges fall where they belong
w, h = cols * 2 * OVER, rows * 2 * OVER
svg = (here / "../../boot/src/logo.svg").read_text().replace('viewBox="60 60 480 480"', 'viewBox="170 80 260 440" preserveAspectRatio="none"')
png = subprocess.run(["rsvg-convert", "-w", str(w), "-h", str(h)], input=svg.encode(), capture_output=True, check=True).stdout
px = subprocess.run(["ffmpeg", "-v", "error", "-i", "-", "-vf", "alphaextract", "-f", "rawvideo", "-pix_fmt", "gray", "-"], input=png, capture_output=True, check=True).stdout


def full(x, y):
    return sum(sum(px[(y * OVER + i) * w + x * OVER:][:OVER]) for i in range(OVER)) > OVER * OVER * 255 * 0.5


BLOCKS = " ▘▝▀▖▌▞▛▗▚▐▜▄▙▟█"
for r in range(rows):
    line = "".join(BLOCKS[sum(full(c * 2 + i % 2, r * 2 + i // 2) << i for i in range(4))] for c in range(cols))
    print(f"${1 + r * 5 // rows}{line}")
