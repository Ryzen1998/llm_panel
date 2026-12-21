#!/usr/bin/env python3
"""Build the mockup pages.

    python3 design/src/build.py                # every page
    python3 design/src/build.py screens/chat   # only pages whose name contains "screens/chat"

Pages are Jinja2 templates: design/src/<group>/<page>.j2. The groups are the
three first directions (a, b, c) and, for the chosen one (Graphite), screens
and components; g/ holds what those two share. Files whose name starts with
"_" are partials and are not built on their own. The built pages go to
design/.build/<group>/<page>.html (not in git); render.sh turns them into PNGs.

Icons are Lucide (ISC licence, see icons/LICENSE-lucide.txt). {{ icon("name") }}
inlines design/src/icons/name.svg. An icon that isn't there yet is taken from a
lucide-react package on this machine (LUCIDE_SRC), so the folder ends up holding
exactly the icons the mockups use.
"""
import os
import pathlib
import re
import sys

import jinja2
from markupsafe import Markup

import tokens as tk

SRC = pathlib.Path(__file__).resolve().parent
OUT = SRC.parent / ".build"
ICONS = SRC / "icons"
LUCIDE_SRC = pathlib.Path(
    os.environ.get(
        "LUCIDE_SRC",
        "/opt/antigravity-ide/resources/app/node_modules/lucide-react/dist/esm/icons",
    )
)

SVG_HEAD = (
    '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" '
    'fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" '
    'stroke-linejoin="round">'
)


def extract(name: str) -> str:
    """The inner markup of a Lucide icon, read from lucide-react's ESM file."""
    js = LUCIDE_SRC / f"{name}.js"
    if not js.exists():
        near = sorted(p.stem for p in LUCIDE_SRC.glob(f"*{name.split('-')[0]}*.js"))[:40]
        raise SystemExit(f"no Lucide icon named {name!r}; similar: {', '.join(near)}")
    text = js.read_text()
    start = text.index("__iconNode = [")
    body = text[start : text.index("];", start)]
    parts = []
    for tag, attrs in re.findall(r'\[\s*"(\w+)",\s*\{([^}]*)\}\s*\]', body):
        pairs = [(k, v) for k, v in re.findall(r'(\w+):\s*"([^"]*)"', attrs) if k != "key"]
        parts.append("<%s %s/>" % (tag, " ".join(f'{k}="{v}"' for k, v in pairs)))
    if not parts:
        raise SystemExit(f"couldn't read the shapes of Lucide icon {name!r}")
    return "".join(parts)


def inner(name: str) -> str:
    f = ICONS / f"{name}.svg"
    if not f.exists():
        f.write_text(SVG_HEAD + extract(name) + "</svg>\n")
    text = f.read_text().strip()
    return text[text.index(">") + 1 : text.rindex("</svg>")]


def icon(name: str, cls: str = "", size: int | None = None, sw: float | None = None) -> Markup:
    """An inline icon. `cls` adds classes, `size` a pixel size, `sw` a stroke width."""
    style = ""
    if size:
        style += f"width:{size}px;height:{size}px;"
    if sw:
        style += f"stroke-width:{sw};"
    attr = f' style="{style}"' if style else ""
    return Markup(
        f'<svg class="i {cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" '
        f'stroke-width="2" stroke-linecap="round" stroke-linejoin="round"{attr}>'
        f"{inner(name)}</svg>"
    )


def mid(text: str, room: int) -> str:
    """`text` cut in its middle to `room` characters, as Qt's Text.ElideMiddle cuts a label."""
    if len(text) <= room:
        return text
    keep = room - 1
    return text[: (keep + 1) // 2] + "…" + text[len(text) - keep // 2 :]


def token_helpers() -> dict:
    """What the foundations sheet needs to draw the tokens themselves, so it can't go stale."""
    groups = tk.load()
    index = {name: value for _, _, _, _, toks in groups for name, value, _ in toks}

    def raw(name: str):
        value = index[name]
        while isinstance(value, str) and value.startswith("="):
            value = index[value[1:]]
        return value

    def solid(name: str, under: str = "bg1") -> str:
        """The colour as it looks over `under`, as #rrggbb."""
        return tk.solid(index[name], index, under=tk.solid(index[under], index))

    def spec(name: str) -> str:
        """The value as the spec writes it: #6e8bff, or #6e8bff 13 %."""
        rgb, a = tk.split_color(raw(name))
        return f"#{rgb}" if a == 1.0 else f"#{rgb} {round(a * 1000) / 10:g} %"

    def lum(hex_: str) -> float:
        ch = [int(hex_[i : i + 2], 16) / 255 for i in (1, 3, 5)]
        lin = [c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4 for c in ch]
        return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]

    def contrast(fg: str, bg: str = "bg1") -> str:
        """WCAG contrast of token `fg` drawn on token `bg`."""
        under = solid(bg)
        a, b = sorted((lum(tk.solid(index[fg], index, under=under)), lum(under)), reverse=True)
        return f"{(a + 0.05) / (b + 0.05):.1f}"

    def group(key: str) -> list:
        for k, _, _, _, toks in groups:
            if k == key:
                return [{"name": n, "value": raw(n), "note": why, "alias": v[1:] if isinstance(v, str) and v.startswith("=") else ""}
                        for n, v, why in toks]
        raise SystemExit(f"no token group {key!r}")

    return {"tok": raw, "tok_solid": solid, "tok_spec": spec, "contrast": contrast, "tok_group": group}


def main() -> None:
    env = jinja2.Environment(
        loader=jinja2.FileSystemLoader(str(SRC)),
        autoescape=False,
        trim_blocks=True,
        lstrip_blocks=True,
    )
    env.globals["icon"] = icon
    env.filters["mid"] = mid
    env.globals.update(token_helpers())
    want = sys.argv[1:]
    built = 0
    for page in sorted(SRC.glob("*/*.j2")):
        rel = page.relative_to(SRC).as_posix()
        if page.name.startswith("_") or page.parent.name in ("shared", "icons", "g"):
            continue
        if want and not any(w in rel for w in want):
            continue
        html = env.get_template(rel).render(direction=page.parent.name, screen=page.stem)
        out = (OUT / rel).with_suffix(".html")
        out.parent.mkdir(parents=True, exist_ok=True)
        out.write_text(html)
        built += 1
        print("built", rel)
    if not built:
        raise SystemExit("nothing matched")


if __name__ == "__main__":
    main()
