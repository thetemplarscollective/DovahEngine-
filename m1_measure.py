#!/usr/bin/env python3
"""Measure a render: whole-frame luminance stats + saturation, and
(optionally) a pixel diff vs a second render.

Usage:
  python3 m1_measure.py <png> [<before-png>]
Prints: mean / p5 / p50 / p95 luminance, mean saturation, and (with
a second png) the pixel diff: raw (>0 LSB) and thresholded (>3 LSB)
counts + mean abs diff.

Targets (vanilla references, measured 2026-11-17):
  inn:  mean ~35, p5 <10, p95 ~90-130, sat ~0.65
  ext:  sat ~0.3, p5 ~15, p95 ~200
"""
import sys

from PIL import Image
import numpy as np


def stats(path):
    img = np.asarray(Image.open(path).convert("RGB"), dtype=np.float64)
    r, g, b = img[..., 0], img[..., 1], img[..., 2]
    lum = 0.2126 * r + 0.7152 * g + 0.0722 * b
    mx = img.max(axis=2)
    mn = img.min(axis=2)
    sat = np.where(mx > 0, (mx - mn) / mx, 0.0)
    return {
        "mean": float(lum.mean()),
        "p5": float(np.percentile(lum, 5)),
        "p50": float(np.percentile(lum, 50)),
        "p95": float(np.percentile(lum, 95)),
        "sat": float(sat.mean()),
        "lt30": float((lum < 30).mean() * 100),
        "gt200": float((lum > 200).mean() * 100),
    }


def diff(a_path, b_path):
    a = np.asarray(Image.open(a_path).convert("RGB"), dtype=np.int16)
    b = np.asarray(Image.open(b_path).convert("RGB"), dtype=np.int16)
    if a.shape != b.shape:
        return f"shape mismatch: {a.shape} vs {b.shape}"
    d = np.abs(a - b).max(axis=2)
    total = d.size
    return (
        f"raw>0: {(d > 0).sum()} ({(d > 0).mean() * 100:.2f}%), "
        f">3LSB: {(d > 3).sum()} ({(d > 3).mean() * 100:.2f}%), "
        f"mean abs: {d.mean():.2f}, max: {d.max()}"
    )


def main():
    for path in sys.argv[1:2]:
        s = stats(path)
        print(
            f"{path}: mean={s['mean']:.1f} p5={s['p5']:.1f} p50={s['p50']:.1f} "
            f"p95={s['p95']:.1f} sat={s['sat']:.3f} <30={s['lt30']:.1f}% >200={s['gt200']:.1f}%"
        )
    if len(sys.argv) >= 3:
        print(f"diff {sys.argv[1]} vs {sys.argv[2]}: {diff(sys.argv[1], sys.argv[2])}")


if __name__ == "__main__":
    main()
