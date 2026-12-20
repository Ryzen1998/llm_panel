#!/usr/bin/env python3
"""One sheet with every mockup: design/directions/overview.png.

    python3 design/src/overview.py

Columns are the directions, rows the screens. It reads the @2x pictures that
render.sh made and scales them down, so the small pictures stay sharp.
"""
import pathlib
import subprocess

from PIL import Image, ImageDraw, ImageFont

OUT = pathlib.Path(__file__).resolve().parent.parent / "directions"
COLS = [("a", "A · Hearth", "warm and calm"), ("b", "B · Graphite", "dense and exact"), ("c", "C · Aurora", "soft and friendly")]
ROWS = [
    ("chat", "Chat, with an artifact open"),
    ("code", "Code, asking to run a command"),
    ("review", "Code, reviewing the changes"),
    ("sidebar", "Sidebar and model card"),
    ("settings", "Settings"),
]
CELL_W, CELL_H = 720, 450
GAP, PAD, HEAD, LABEL = 36, 44, 92, 34
BG, INK, DIM, EDGE = (14, 14, 16), (236, 236, 240), (140, 140, 150), (52, 52, 58)


def font(size: int, weight: str = "Regular") -> ImageFont.FreeTypeFont:
    """Inter if fontconfig can find it, else Pillow's built-in font."""
    try:
        path = subprocess.run(
            ["fc-match", "-f", "%{file}", "Inter Variable"], capture_output=True, text=True, check=True
        ).stdout.strip()
        f = ImageFont.truetype(path, size)
        try:
            f.set_variation_by_name(weight)
        except (OSError, ValueError):
            pass
        return f
    except (OSError, subprocess.CalledProcessError):
        return ImageFont.load_default(size)


def rounded(im: Image.Image, radius: int) -> Image.Image:
    mask = Image.new("L", im.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, im.size[0] - 1, im.size[1] - 1), radius, fill=255)
    im.putalpha(mask)
    return im


def main() -> None:
    width = PAD * 2 + CELL_W * len(COLS) + GAP * (len(COLS) - 1)
    height = PAD + HEAD + (LABEL + CELL_H + GAP) * len(ROWS) - GAP + PAD
    sheet = Image.new("RGB", (width, height), BG)
    draw = ImageDraw.Draw(sheet)
    big, small, label = font(30, "SemiBold"), font(19), font(18, "Medium")

    for c, (_, name, idea) in enumerate(COLS):
        x = PAD + c * (CELL_W + GAP)
        draw.text((x, PAD), name, font=big, fill=INK)
        draw.text((x, PAD + 42), idea, font=small, fill=DIM)

    for r, (screen, title) in enumerate(ROWS):
        y = PAD + HEAD + r * (LABEL + CELL_H + GAP)
        draw.text((PAD, y), title, font=label, fill=DIM)
        for c, (key, _, _) in enumerate(COLS):
            x = PAD + c * (CELL_W + GAP)
            src = OUT / key / f"{screen}@2x.png"
            if not src.exists():
                src = OUT / key / f"{screen}.png"
            shot = Image.open(src).convert("RGB").resize((CELL_W, CELL_H), Image.LANCZOS)
            sheet.paste(rounded(shot.convert("RGBA"), 10), (x, y + LABEL), rounded(shot.convert("RGBA"), 10))
            draw.rounded_rectangle((x, y + LABEL, x + CELL_W - 1, y + LABEL + CELL_H - 1), 10, outline=EDGE)

    out = OUT / "overview.png"
    sheet.save(out, optimize=True)
    print("wrote", out.relative_to(OUT.parent), f"{width}x{height}")


if __name__ == "__main__":
    main()
