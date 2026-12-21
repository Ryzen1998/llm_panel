#!/usr/bin/env python3
"""Cut the empty rows off the bottom of a sheet's picture.

    trim.py picture.png 40      # leave 40 px under the last row that isn't background

A sheet is rendered in a window taller than it needs, then cut here, so nobody has
to measure its height by hand. The background is the colour of the bottom-left pixel.
"""
import sys

from PIL import Image, ImageChops


def main() -> None:
    path, keep = sys.argv[1], int(sys.argv[2])
    im = Image.open(path).convert("RGB")
    bg = Image.new("RGB", im.size, im.getpixel((0, im.height - 1)))
    # a shadow fading out under the last part isn't content: ignore differences too faint to see
    diff = ImageChops.difference(im, bg).convert("L").point(lambda v: 255 if v > 6 else 0)
    box = diff.getbbox()
    if not box:
        return
    bottom = min(im.height, box[3] + keep)
    if bottom < im.height:
        im.crop((0, 0, im.width, bottom)).save(path)


if __name__ == "__main__":
    main()
