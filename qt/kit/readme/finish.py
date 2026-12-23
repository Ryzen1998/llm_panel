#!/usr/bin/env python3
"""Test only: makes the README's pictures (assets/readme/*.webp) from the ones the scenarios here took.

usage: finish.py RAW-FOLDER OUT-FOLDER

The address for other devices: a test window opens the model on loopback only, on a port of its own, so the picture
would show that. The two address lines are written anew, in the app's font, with a stand-in address of the kind
Tailscale gives and the model's usual port.
"""
import os, sys
from PIL import Image, ImageDraw, ImageFont

RAW, OUT = sys.argv[1:3]
HERE = os.path.dirname(os.path.abspath(__file__))
MONO = os.path.join(HERE, "..", "..", "..", "assets", "AdwaitaMono-Regular.ttf")


def shot(name):
    return Image.open(os.path.join(RAW, name + ".png")).convert("RGB")


def save(im, name, quality=90):
    path = os.path.join(OUT, name + ".webp")
    im.save(path, lossless=True, quality=100, method=6)
    if os.path.getsize(path) > 380_000:
        im.save(path, quality=quality, method=6)
    print(name, im.size, os.path.getsize(path) // 1000, "KB")


def ink(im, box):
    """Where the words in BOX are, and their colour (the one farthest from the ground)."""
    part = im.crop(box)
    ground = max(part.getcolors(part.width * part.height))[1]
    far = lambda c: sum(abs(a - b) for a, b in zip(c, ground))
    xs, ys, best = [], [], ground
    for y in range(part.height):
        for x in range(part.width):
            c = part.getpixel((x, y))
            if far(c) > 40:
                xs.append(x); ys.append(y)
                best = max(best, c, key=far)
    return (box[0] + min(xs), box[1] + min(ys), box[0] + max(xs) + 1, box[1] + max(ys) + 1), ground, best


def rewrite(im, box, old_length, words):
    """Writes WORDS where the line in BOX is: the same font, size (from the line's width), place and colour."""
    at, ground, colour = ink(im, box)
    size = 20.0
    while ImageFont.truetype(MONO, size).getlength("0" * old_length) < at[2] - at[0]:
        size += 0.25
    font = ImageFont.truetype(MONO, size)
    d = ImageDraw.Draw(im)
    d.rectangle((at[0] - 2, at[1] - 2, at[2] + 2, at[3] + 2), fill=ground)
    left, top, _, _ = d.textbbox((0, 0), words, font=font)
    d.text((at[0] - left, at[1] - top), words, font=font, fill=colour)


def share():
    im = shot("share-graphite")
    # (the places at 1200x760, scale 2, scrolled as share.txt does)
    for y, old, words in ((347, 25, "http://100.64.0.1:8080/v1"), (449, 35, "http://desk.example.ts.net:8080/v1")):
        rewrite(im, (960, y - 20, 1900, y + 20), old, words)
    # (up to the row of the model's file, which is the scripted one)
    return im.crop((506, 74, 2400, 786))


def themes():
    a, b = shot("theme-graphite"), shot("theme-chalk")
    gap = 40
    out = Image.new("RGBA", (a.width + gap + b.width, a.height), (0, 0, 0, 0))
    out.paste(a, (0, 0))
    out.paste(b, (a.width + gap, 0))
    return out


os.makedirs(OUT, exist_ok=True)
save(shot("chat-graphite"), "chat")
save(shot("code-graphite"), "code")
# (the session alone: the scripted context in its bar is another than the card's)
save(shot("plan-graphite").crop((506, 146, 2160, 1508)), "plan")
save(share(), "devices")
save(themes(), "themes")
# (the page without the empty room around it)
save(shot("wizard-graphite").crop((300, 160, 1700, 1520)), "wizard")
