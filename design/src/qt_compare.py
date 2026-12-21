#!/usr/bin/env python3
"""The design's pictures next to the Qt app's own screenshots.

    python3 design/src/qt_compare.py

Reads design/screens/*.png and design/qt/shots/*.png (taken by design/qt/run.sh with states.txt,
twin.txt, sizes.txt and zoom.txt) and writes design/qt/compare/*.png: one sheet per pair, the design on the left, and
states.png, every state the app has today on one sheet.

A twin screenshot is 1442 x 902: the window is 2 px larger than the design's picture so that its
1 px edge can be cut off and the contents line up pixel for pixel.
"""
import pathlib
from PIL import Image, ImageDraw, ImageFont

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCREENS = ROOT / "design" / "screens"
SHOTS = ROOT / "design" / "qt" / "shots"
OUT = ROOT / "design" / "qt" / "compare"

BG = (12, 13, 15)
INK = (232, 233, 236)
DIM = (123, 128, 138)
BAND = 34
GAP = 16

# name, the design's screen, the app's screenshot, what the pair shows
PAIRS = [
    ("chat", "chat", "t02-chat", "a chat with an artifact open beside it"),
    ("empty", "chat-empty", "t01-empty", "a new chat"),
    ("narrow", "window-narrow", "t07-narrow", "1000 x 700: the sidebar as a rail, the pane at half"),
    ("notices", "chat-artifact-notices", "t03-notices", "the pane's link row and problem line"),
    ("error", "chat-error", "t06-error", "a reply that was cut off"),
    ("streaming", "chat-streaming", "05b-artifact-writing", "a reply that is writing an artifact (not the same chat)"),
]

# the states the app has today, for the one-sheet overview
STATES = [
    ("01-empty", "new chat"), ("02-long-chat", "a long chat"), ("03-streaming", "streaming"),
    ("05-stopped", "stopped"), ("05b-artifact-writing", "an artifact being written"), ("06-artifact-cards", "artifact rows"),
    ("07-artifact-html", "page"), ("08-artifact-react", "app"), ("09-artifact-mermaid", "diagram"),
    ("10-artifact-markdown", "document"), ("11-artifact-svg", "picture"), ("12-artifact-code", "an artifact's code"),
    ("13-maximised", "maximised, 1920 x 1080"), ("14-narrow", "1000 x 700"), ("15-narrow-artifact", "1000 x 700 with the pane"),
    ("s02-min-pane", "760 x 520, the smallest, with the pane"), ("t04-prose-top", "headings and lists"), ("t05-prose-end", "a table, a quote, code"),
    ("z090-chat", "text size 0.9"), ("z125-chat", "text size 1.25"), ("z125-min", "text size 1.25 in its smallest window, 950 x 650"),
]


def font(size, strong=False):
    return ImageFont.truetype(str(ROOT / "assets" / ("Inter-SemiBold.ttf" if strong else "Inter-Regular.ttf")), size)


def label(draw, x, y, head, rest):
    draw.text((x, y), head, font=font(13, True), fill=INK)
    draw.text((x + draw.textlength(head, font=font(13, True)) + 10, y), rest, font=font(13), fill=DIM)


def app_shot(name, like=None):
    im = Image.open(SHOTS / f"{name}.png").convert("RGB")
    if like is not None and im.size == (like.width + 2, like.height + 2):
        im = im.crop((1, 1, im.width - 1, im.height - 1))
    return im


def pair(name, screen, shot, what):
    d = Image.open(SCREENS / f"{screen}.png").convert("RGB")
    a = app_shot(shot, d)
    sheet = Image.new("RGB", (d.width + GAP + a.width, BAND + max(d.height, a.height)), BG)
    draw = ImageDraw.Draw(sheet)
    label(draw, 12, 9, "Design", f"design/screens/{screen}.png  ·  {what}")
    label(draw, d.width + GAP + 12, 9, "Qt", f"llm-panel-qt, design/qt/shots/{shot}.png")
    sheet.paste(d, (0, BAND))
    sheet.paste(a, (d.width + GAP, BAND))
    sheet.save(OUT / f"{name}.png", optimize=True)
    return sheet.size


def states():
    cols, w, h = 3, 960, 600
    rows = (len(STATES) + cols - 1) // cols
    sheet = Image.new("RGB", (cols * w + (cols + 1) * GAP, rows * (h + BAND) + GAP), BG)
    draw = ImageDraw.Draw(sheet)
    for i, (name, what) in enumerate(STATES):
        im = app_shot(name)
        scale = min(w / im.width, h / im.height, 1.0)
        if scale < 1.0:
            im = im.resize((round(im.width * scale), round(im.height * scale)), Image.LANCZOS)
        x = GAP + (i % cols) * (w + GAP)
        y = (i // cols) * (h + BAND)
        label(draw, x, y + 10, what, f"{name}.png")
        sheet.paste(im, (x, y + BAND))
    sheet.save(OUT / "states.png", optimize=True)
    return sheet.size


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    for p in PAIRS:
        print(f"compare/{p[0]}.png", "%dx%d" % pair(*p))
    print("compare/states.png", "%dx%d" % states())
