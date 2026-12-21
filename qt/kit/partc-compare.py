#!/usr/bin/env python3
"""Part C's compare sheets (after running qt/kit/partc-server.txt, partc-settings.txt and
partc-tools.txt with SHOTS at design-shots/qt-foundation), the design on the left and Qt on the right, into
design-shots/qt-foundation/compare/partc/ (git-ignored): each Settings page, the model card (ready
and failed, the two states the design draws, at 2x), the quit prompt, and the server log (which
the design doesn't draw: next to the kit's dialog as the design draws it)."""
import importlib.util, pathlib
from PIL import Image, ImageDraw

WT = pathlib.Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("qt_compare", WT / "design/src/qt_compare.py")
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
m.SHOTS = WT / "design-shots/qt-foundation/partc"
m.OUT = WT / "design-shots/qt-foundation/compare/partc"
m.OUT.mkdir(parents=True, exist_ok=True)

PAGES = [
    ("settings-general", "settings-general", "settings-general", "Settings, General"),
    ("settings-chat", "settings-chat", "settings-chat", "Settings, Chat"),
    ("settings-model", "settings-model", "settings-model", "Settings, Model"),
    ("settings-memory", "settings-memory", "memory-added", "Settings, Memory (one fact in the test home)"),
    ("settings-shortcuts", "settings-shortcuts", "settings-shortcuts", "Settings, Shortcuts"),
    ("settings-about", "settings-about", "settings-about", "Settings, About"),
    ("settings-code", "settings-code", "settings-code", "Code agent: a stand-in in this build"),
    ("quit", "quit-running", "quit-prompt", "the quit prompt (egui's three choices in Qt)"),
]


def crop_pair(name, screen, dbox, shot, sbox, what, left=None, scale=2):
    d = Image.open(m.SCREENS / f"{screen}.png").convert("RGB").crop(dbox)
    a = Image.open(m.SHOTS / f"{shot}.png").convert("RGB").crop(sbox)
    d = d.resize((d.width * scale, d.height * scale), Image.LANCZOS)
    a = a.resize((a.width * scale, a.height * scale), Image.LANCZOS)
    w = max(d.width + m.GAP + a.width, 900)
    sheet = Image.new("RGB", (w, m.BAND + max(d.height, a.height)), m.BG)
    draw = ImageDraw.Draw(sheet)
    m.label(draw, 12, 9, "Design", left or f"design/screens/{screen}.png  ·  {what}")
    m.label(draw, d.width + m.GAP + 12, 9, "Qt", f"partc/{shot}.png")
    sheet.paste(d, (0, m.BAND))
    sheet.paste(a, (d.width + m.GAP, m.BAND))
    sheet.save(m.OUT / f"{name}.png", optimize=True)
    return sheet.size


for p in PAGES:
    try:
        print(p[0], "%dx%d" % m.pair(*p))
    except Exception as e:
        print(p[0], "FAILED", e)

# the model card: the design's 252 px sidebar foot; the app's window has a 1 px edge
CARD_D, CARD_Q = (0, 770, 252, 900), (1, 771, 253, 901)
for name, screen, shot, what in [("card-ready", "chat", "card-ready", "the model card, ready"),
                                 ("card-failed", "chat-error", "card-failed", "the model card, didn't start")]:
    try:
        print(name, "%dx%d" % crop_pair(name, screen, CARD_D, shot, CARD_Q, what))
    except Exception as e:
        print(name, "FAILED", e)

# the quit prompt's dialog, at 2x
try:
    print("quit-dialog", "%dx%d" % crop_pair("quit-dialog", "quit-running", (480, 322, 960, 580), "quit-prompt", (481, 309, 961, 593),
                                             "the quit prompt (the design's two choices; Qt has egui's three)"))
except Exception as e:
    print("quit-dialog", "FAILED", e)

# the server log: the design draws none; the kit's dialog as quit-running draws it, beside the log
for name, shot in [("log", "log"), ("log-failed", "log-failed")]:
    try:
        print(name, "%dx%d" % crop_pair(name, "quit-running", (480, 322, 960, 580), shot, (341, 171, 1102, 732), "",
                                        left="no picture of the log: the kit's dialog as design/screens/quit-running.png draws it", scale=1))
    except Exception as e:
        print(name, "FAILED", e)
