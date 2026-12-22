"""Test only: the pairs of pictures the themes-live scenarios take (live-X.png after the theme changed under
it, fresh-X.png opened in that theme) must be the same, but for the memory meters, the times and the caret.

usage: themes-same.py FOLDER"""
import glob, sys
from PIL import Image, ImageChops

bad = 0
for fresh in sorted(glob.glob(sys.argv[1] + "/fresh-*.png")):
    a, b = (Image.open(f).convert("RGB") for f in (fresh, fresh.replace("/fresh-", "/live-")))
    w, h = a.size
    d = ImageChops.difference(a, b)
    d.paste((0, 0, 0), (0, 0, 253, h))  # the sidebar: times, meters
    d.paste((0, 0, 0), (0, h - 24, w, h))  # the status bar: "done in 3.0 s"
    n = sum(d.convert("L").point(lambda v: 255 if v else 0).histogram()[1:])
    print(f"{fresh.rsplit('/', 1)[-1]}: {n} pixels differ {d.getbbox() or ''}")
    bad += n > 60  # (a caret)
sys.exit(1 if bad else 0)
