#!/usr/bin/env python3
"""One sheet with every Step 2 screen: design/screens/overview.png.

    python3 design/src/contact.py

Reads the @2x pictures when render.sh has made them (the small pictures stay
sharp), else the 1x ones.
"""
import pathlib

from PIL import Image, ImageDraw

from overview import font, rounded

SCREENS = pathlib.Path(__file__).resolve().parent.parent / "screens"
GROUPS = [
    ("Chat", ["chat", "chat-empty", "chat-thinking", "chat-streaming", "chat-versions", "chat-artifact-notices",
              "chat-attachments", "chat-remember", "chat-think", "chat-palette", "chat-compare", "chat-error"]),
    ("Code", ["code-empty", "code-install", "code-mcp", "code-ask", "code-mode-menu", "code-review",
              "code-review-reject", "code-turbo", "code-turbo-asks", "code-plan-question", "code-plan", "code-error"]),
    ("What the agent left running", ["code-running", "chat-running", "quit-running", "code-running-narrow"]),
    ("Quitting", ["quit-both", "quit-agent", "quit-many", "quit-reply", "quit-last-time"]),
    ("MCP servers", ["mcp", "mcp-machine", "mcp-catalog", "mcp-install", "mcp-edit", "mcp-paste"]),
    ("Settings", ["settings-general", "settings-chat", "settings-model", "settings-code", "settings-code-limits", "settings-memory",
                  "settings-shortcuts", "settings-about"]),
    ("First run, and a narrow window", ["setup", "setup-progress", "setup-error", "setup-nogpu", "setup-done",
                                        "window-narrow"]),
]
COLS = 4
CELL_W, CELL_H = 576, 360
GAP, PAD, TITLE, LABEL = 28, 40, 54, 30
BG, INK, DIM, EDGE = (12, 13, 15), (232, 233, 236), (123, 128, 138), (43, 46, 53)


def main() -> None:
    rows = sum(-(-len(names) // COLS) for _, names in GROUPS)
    width = PAD * 2 + CELL_W * COLS + GAP * (COLS - 1)
    height = PAD + len(GROUPS) * TITLE + rows * (CELL_H + LABEL + GAP) + PAD
    sheet = Image.new("RGB", (width, height), BG)
    draw = ImageDraw.Draw(sheet)
    big, label = font(24, "SemiBold"), font(15)
    y = PAD
    for title, names in GROUPS:
        draw.text((PAD, y + 6), title, font=big, fill=INK)
        y += TITLE
        for i, name in enumerate(names):
            x = PAD + (i % COLS) * (CELL_W + GAP)
            if i and i % COLS == 0:
                y += CELL_H + LABEL + GAP
            src = SCREENS / f"{name}@2x.png"
            if not src.exists():
                src = SCREENS / f"{name}.png"
            im = Image.open(src).convert("RGB")
            scale = min(CELL_W / im.width, CELL_H / im.height)
            im = im.resize((round(im.width * scale), round(im.height * scale)), Image.LANCZOS)
            draw.rectangle((x - 1, y - 1, x + im.width, y + im.height), outline=EDGE)
            sheet.paste(im, (x, y))
            draw.text((x, y + CELL_H + 7), name, font=label, fill=DIM)
        y += CELL_H + LABEL + GAP
    out = SCREENS / "overview.png"
    sheet.save(out, optimize=True)
    print(f"{out.name}  {sheet.width}x{sheet.height}  {out.stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
