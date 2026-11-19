#!/usr/bin/env python3
"""M1-style brightness stats: mean/median/p5/p95 (luminance) + mean saturation.
Usage: python3 measure_frames.py <img...> — prints one line per image.
For phone frames, measures the central 3D region only (avoids HUD/buttons).
"""
import sys
import numpy as np
from PIL import Image


def stats(path, crop=None):
    img = Image.open(path).convert("RGB")
    a = np.asarray(img).astype(np.float32)
    if crop:
        x0, y0, x1, y1 = crop
        a = a[y0:y1, x0:x1]
    lum = 0.2126 * a[..., 0] + 0.7152 * a[..., 1] + 0.0722 * a[..., 2]
    mx = a.max(axis=2)
    mn = a.min(axis=2)
    sat = np.where(mx > 0, (mx - mn) / mx, 0.0)
    return {
        "mean": float(lum.mean()),
        "p50": float(np.percentile(lum, 50)),
        "p5": float(np.percentile(lum, 5)),
        "p95": float(np.percentile(lum, 95)),
        "sat": float(sat.mean()),
        "r": float(a[..., 0].mean()),
        "g": float(a[..., 1].mean()),
        "b": float(a[..., 2].mean()),
    }


# Phone frames are 1280x720 with HUD chrome: compass top, bars bottom,
# joystick left, buttons right. Central crop avoids all of it.
PHONE_CROP = (280, 80, 880, 600)

for path in sys.argv[1:]:
    crop = PHONE_CROP if "v0415-video-frames" in path else None
    s = stats(path, crop)
    print(f"{path}: mean {s['mean']:.1f} p50 {s['p50']:.1f} p5 {s['p5']:.1f} "
          f"p95 {s['p95']:.1f} sat {s['sat']:.3f} RGB {s['r']:.1f}/{s['g']:.1f}/{s['b']:.1f}")
