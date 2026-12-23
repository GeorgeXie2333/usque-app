#!/usr/bin/env python3
"""Generate Resources/AppIcon.png (1024x1024) for xtool's iconPath.

The PNG itself is not committed through the snapshot-push flow used for
this branch (UTF-8 only); run this once before building:
    python3 Resources/make-icon.py   # requires Pillow
Design: ember arc bezel + bolt on a dark warm gradient, matching the
upstream GUI palette (ember #FFA45C on ink).
"""
import math
import os

from PIL import Image, ImageDraw

S = 1024
img = Image.new("RGB", (S, S))
px = img.load()
top, bot = (20, 17, 15), (92, 34, 0)
for y in range(S):
    t = y / S
    c = tuple(int(top[i] + (bot[i] - top[i]) * t) for i in range(3))
    for x in range(S):
        px[x, y] = c
d = ImageDraw.Draw(img, "RGBA")
cx = cy = S / 2
r, w = 330, 86
d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=(255, 255, 255, 60), width=w)
d.arc([cx - r, cy - r, cx + r, cy + r], start=-90, end=210,
      fill=(255, 164, 92, 255), width=w)
for ang in (-90, 210):
    a = math.radians(ang)
    x, y = cx + r * math.cos(a), cy + r * math.sin(a)
    d.ellipse([x - w / 2, y - w / 2, x + w / 2, y + w / 2], fill=(255, 164, 92, 255))
d.polygon([(560, 300), (400, 560), (500, 560), (460, 730), (640, 450), (535, 450)],
          fill=(255, 255, 255, 255))
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "AppIcon.png")
img.save(out)
print("wrote", out)
