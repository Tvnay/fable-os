#!/usr/bin/env python3
"""Draws the wallpapers of the other themes: the waves of Fable's own wallpaper in new colours. Needs Pillow and numpy."""
import numpy as np
from PIL import Image

# From the darkest to the brightest part of the picture.
THEMES = {
    "ocean": ["#071a33", "#0f4c81", "#2f95c4", "#9fdcea", "#f2fbfd"],
    "forest": ["#0c1f1a", "#1f5240", "#5b9468", "#bcd9a0", "#fafbea"],
    "sunset": ["#2a1038", "#8c2f55", "#e2664a", "#fbb765", "#fff3d6"],
    "rose": ["#2b1230", "#7d2f5f", "#d6668c", "#f6b9c3", "#fff3f2"],
    "graphite": ["#101216", "#343943", "#6d7480", "#b6bcc6", "#f4f5f7"],
}
src = Image.open("FableOS/contents/images/2560x1440.png").convert("RGB")
grey = np.asarray(src.convert("L"), dtype=float)
low, high = np.percentile(grey, [0.5, 99.5])
at = np.clip((grey - low) / (high - low), 0, 1)
for name, colours in THEMES.items():
    stops = np.array([[int(c[i:i + 2], 16) for i in (1, 3, 5)] for c in colours])
    out = np.stack([np.interp(at, np.linspace(0, 1, len(stops)), stops[:, i]) for i in range(3)], -1)
    # A little noise hides the steps between nearly equal colours.
    out += np.random.default_rng(1).uniform(-0.7, 0.7, out.shape[:2])[..., None]
    Image.fromarray(out.clip(0, 255).astype("uint8")).save(f"FableOS/themes/{name}.jpg", quality=92, subsampling=0)
