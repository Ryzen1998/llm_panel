#!/usr/bin/env python3
"""Test only: looks at the files pane-zoom.txt had the pane save (HOME/out-*): their size, whether the
background is there or clear, whether words were drawn, and that an SVG holds nothing that runs or loads.

usage: pane-files.py HOME   (needs Pillow; the SVGs are drawn by rsvg-convert if it's installed)
"""
import os, re, shutil, subprocess, sys
import xml.etree.ElementTree as ET
from PIL import Image

home, bad = sys.argv[1], []


def check(ok, what):
    print("ok  " if ok else "BAD ", what)
    if not ok:
        bad.append(what)


for name, clear in [("svg", False), ("svg-clear", True), ("seq", False), ("seq-clear", True)]:
    im = Image.open(os.path.join(home, f"out-{name}.png")).convert("RGBA")
    corner = im.getpixel((im.size[0] - 2, im.size[1] - 2))
    check(max(im.size) >= 2048, f"{name}.png is {im.size[0]} x {im.size[1]}")
    check((corner[3] == 0) == clear, f"{name}.png's corner is {corner}")
    check(len(im.resize((200, 200)).convert("RGB").getcolors(40000)) > 20, f"{name}.png has a picture in it")
# light words on a dark page (a dark theme), drawn in a page of this look: black on black is a lost style
def contrast(path):
    im = Image.open(path).convert("L")
    back = im.getpixel((im.size[0] - 2, im.size[1] - 2))
    return sum(n for n, v in im.getcolors(1 << 16) if abs(v - back) > 90) / (im.size[0] * im.size[1])


drawn = contrast(os.path.join(home, "out-seq.png"))
check(drawn > 0.004, f"seq.png's words stand out {drawn:.4f}")
for name in ("svg", "seq", "state"):
    path = os.path.join(home, f"out-{name}.svg")
    text = open(path).read()
    ET.fromstring(text)
    out = [w for w in re.findall(r"""<script|\son\w+=|@import|javascript:|<iframe|srcdoc|\\72|127\.0\.0\.1|<(?:set|animate)\b|(?:href|src)="(?!#|data:image)[^"]*"|url\(["']?(?!#|["']?#)[^)]*\)""", text, re.I)]
    check(out == [], f"{name}.svg holds nothing that runs or loads {out[:3]}")
    check(len(re.findall(r"<text", text)) >= 1, f"{name}.svg has its words as text ({len(re.findall('<text', text))})")
    if shutil.which("rsvg-convert"):
        r = subprocess.run(["rsvg-convert", "-w", "1200", path, "-o", os.path.join(home, f"seen-{name}.png")], capture_output=True, text=True)
        check(r.returncode == 0, f"{name}.svg opens in another program {r.stderr.strip()[:200]}")
        if name != "svg":
            seen = contrast(os.path.join(home, f"seen-{name}.png"))
            check(seen > 0.004, f"{name}.svg's words stand out there too {seen:.4f}")
            check("var(" not in text and "color-mix(" not in text, f"{name}.svg names no colour only a browser knows")
sys.exit("wrong: %s" % bad if bad else 0)
