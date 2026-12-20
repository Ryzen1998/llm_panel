#!/usr/bin/env python3
"""Make PNGs smaller without changing a pixel: drop an alpha channel that is
fully opaque, and let Pillow pick the best compression.

    python3 design/src/squeeze.py picture.png [more.png …]
"""
import sys

from PIL import Image


def squeeze(path: str) -> None:
    im = Image.open(path)
    im.load()
    if im.mode == "RGBA" and im.getchannel("A").getextrema() == (255, 255):
        im = im.convert("RGB")
    im.save(path, "PNG", optimize=True)


if __name__ == "__main__":
    for p in sys.argv[1:]:
        squeeze(p)
