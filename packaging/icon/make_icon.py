#!/usr/bin/env python3
"""Draw the Mixtape app icon (a cassette tape) and write icon.png, icon.ico and icon.icns.

Needs only numpy (plus macOS's iconutil for the .icns). Shapes are signed distance fields, so
each size is drawn directly with antialiased edges, not scaled down from a big image.

    python3 packaging/icon/make_icon.py
"""

import os
import struct
import subprocess
import tempfile
import zlib

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))


def hexc(s, a=1.0):
    s = s.lstrip("#")
    return np.array([int(s[i : i + 2], 16) / 255 for i in (0, 2, 4)] + [a])


class Canvas:
    """Drawing in a 1024-unit square, rendered at `size` pixels."""

    def __init__(self, size):
        self.size = size
        self.k = size / 1024
        c = (np.arange(size) + 0.5) / self.k
        self.x, self.y = np.meshgrid(c, c)
        self.img = np.zeros((size, size, 4))  # premultiplied RGBA

    def fill(self, d, colour, opacity=1.0, blur=0.0):
        """Composite `colour` where signed distance `d` (in units) is negative. `blur` (units)
        feathers the edge, for shadows."""
        if blur > 0:
            t = np.clip(0.5 - d / blur, 0, 1)
            cov = t * t * (3 - 2 * t) * opacity
        else:
            cov = np.clip(0.5 - d * self.k, 0, 1) * opacity
        col = colour if colour.ndim == 3 else colour[None, None, :]
        a = (cov * col[..., 3])[..., None]
        src = np.concatenate([col[..., :3] * a, a], axis=-1)
        self.img = src + self.img * (1 - a)

    # Signed distance functions.
    def rrect(self, x0, y0, x1, y1, r):
        cx, cy, hx, hy = (x0 + x1) / 2, (y0 + y1) / 2, (x1 - x0) / 2 - r, (y1 - y0) / 2 - r
        qx, qy = np.abs(self.x - cx) - hx, np.abs(self.y - cy) - hy
        return np.hypot(np.maximum(qx, 0), np.maximum(qy, 0)) + np.minimum(np.maximum(qx, qy), 0) - r

    def circle(self, cx, cy, r):
        return np.hypot(self.x - cx, self.y - cy) - r

    def convex(self, pts):
        """Convex polygon, points clockwise on screen."""
        d = np.full(self.x.shape, -np.inf)
        n = len(pts)
        for i in range(n):
            (ax, ay), (bx, by) = pts[i], pts[(i + 1) % n]
            nx, ny = by - ay, ax - bx
            ln = np.hypot(nx, ny)
            d = np.maximum(d, ((self.x - ax) * nx + (self.y - ay) * ny) / ln)
        return d

    def vgrad(self, top, bottom, y0, y1):
        t = np.clip((self.y - y0) / (y1 - y0), 0, 1)[..., None]
        return top * (1 - t) + bottom * t

    def hgrad(self, left, right, x0, x1):
        t = np.clip((self.x - x0) / (x1 - x0), 0, 1)[..., None]
        return left * (1 - t) + right * t

    def rgba8(self):
        a = self.img[..., 3:]
        rgb = np.where(a > 0, self.img[..., :3] / np.maximum(a, 1e-9), 0)
        out = np.concatenate([rgb, a], axis=-1)
        return (np.clip(out, 0, 1) * 255 + 0.5).astype(np.uint8)


def draw(size):
    c = Canvas(size)
    # Body, inside macOS's icon grid (824-unit squircle area), with a soft drop shadow.
    x0, y0, x1, y1 = 92, 212, 932, 812
    shadow = c.rrect(x0 + 6, y0 + 22, x1 - 6, y1 + 18, 70)
    c.fill(shadow, hexc("#000000", 0.45), blur=40)
    body = c.rrect(x0, y0, x1, y1, 70)
    c.fill(body, c.vgrad(hexc("#3b3b44"), hexc("#22222a"), y0, y1))
    c.fill(np.abs(body + 3) - 3, hexc("#ffffff", 0.10))  # top-light rim

    # Corner screws.
    for sx, sy in [(140, 260), (884, 260), (140, 764), (884, 764)]:
        c.fill(c.circle(sx, sy, 15), hexc("#8a8a94"))
        c.fill(c.rrect(sx - 10, sy - 2.5, sx + 10, sy + 2.5, 2), hexc("#4a4a52"))

    # Label: cream, with a warm stripe (orange to pink, the app's track colours) behind the window.
    lx0, ly0, lx1, ly1 = 182, 252, 842, 622
    label = c.rrect(lx0, ly0, lx1, ly1, 34)
    c.fill(label, hexc("#f4ead5"))
    stripe = np.maximum(label, c.rrect(lx0 - 10, 352, lx1 + 10, 552, 0))
    c.fill(stripe, c.hgrad(hexc("#ff9a3c"), hexc("#ec5f9a"), lx0, lx1))
    # Writing lines on the label's top band.
    for ly in (292, 322):
        c.fill(c.rrect(232, ly - 2.5, 792, ly + 2.5, 2.5), hexc("#c9bba0"))

    # Tape window.
    wx0, wy0, wx1, wy1 = 322, 392, 702, 512
    win = c.rrect(wx0, wy0, wx1, wy1, 60)
    c.fill(win + 6, hexc("#f4ead5", 0.9))
    c.fill(win, hexc("#17171c"))
    # Tape wound on the reels (more on the left), seen through the window.
    for cx, r in [(412, 86), (612, 62)]:
        tape = np.maximum(c.circle(cx, 452, r), win + 4)
        c.fill(tape, hexc("#5a3b2a"))
        c.fill(np.maximum(np.abs(c.circle(cx, 452, r - 14)) - 1.5, win + 4), hexc("#6e4a35"))
    # Reels: white hubs with six teeth.
    for cx in (412, 612):
        c.fill(c.circle(cx, 452, 38), hexc("#f2f2f2"))
        c.fill(c.circle(cx, 452, 22), hexc("#17171c"))
        for i in range(6):
            a = i * np.pi / 3
            tx, ty = cx + 22 * np.cos(a), 452 + 22 * np.sin(a)
            c.fill(c.circle(tx, ty, 7), hexc("#f2f2f2"))

    # Bottom tape guide: a trapezoid with the head openings.
    tpts = [(302, 812), (352, 672), (672, 672), (722, 812)]
    trap = np.maximum(c.convex(tpts), body)
    c.fill(trap, c.vgrad(hexc("#4a4a55"), hexc("#34343d"), 672, 812))
    c.fill(np.abs(trap + 2) - 2, hexc("#ffffff", 0.08))
    for hx in (432, 592):
        c.fill(c.circle(hx, 742, 16), hexc("#15151a"))
    c.fill(c.rrect(482, 720, 542, 764, 8), hexc("#15151a"))
    return c.rgba8()


def png(img):
    h, w, _ = img.shape
    raw = b"".join(b"\x00" + img[y].tobytes() for y in range(h))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def ico(sizes):
    """ICO with PNG-compressed entries (Windows Vista and later)."""
    images = [png(draw(s)) for s in sizes]
    out = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    for s, data in zip(sizes, images):
        out += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return out + b"".join(images)


def main():
    with open(os.path.join(HERE, "icon.png"), "wb") as f:
        f.write(png(draw(1024)))
    with open(os.path.join(HERE, "icon.ico"), "wb") as f:
        f.write(ico([16, 24, 32, 48, 64, 128, 256]))
    with tempfile.TemporaryDirectory() as tmp:
        iconset = os.path.join(tmp, "icon.iconset")
        os.mkdir(iconset)
        for s in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                name = f"icon_{s}x{s}{'@2x' if scale == 2 else ''}.png"
                with open(os.path.join(iconset, name), "wb") as f:
                    f.write(png(draw(s * scale)))
        subprocess.run(
            ["iconutil", "-c", "icns", iconset, "-o", os.path.join(HERE, "icon.icns")], check=True
        )


if __name__ == "__main__":
    main()
