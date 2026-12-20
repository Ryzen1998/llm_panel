#!/usr/bin/env python3
"""Build the mockup pages.

    python3 design/src/build.py            # every page
    python3 design/src/build.py a/chat     # only pages whose name contains "a/chat"

Pages are Jinja2 templates: design/src/<direction>/<screen>.j2. Files whose
name starts with "_" are partials and are not built on their own. The built
pages go to design/.build/<direction>/<screen>.html (not in git); render.sh
turns them into PNGs.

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


def main() -> None:
    env = jinja2.Environment(
        loader=jinja2.FileSystemLoader(str(SRC)),
        autoescape=False,
        trim_blocks=True,
        lstrip_blocks=True,
    )
    env.globals["icon"] = icon
    want = sys.argv[1:]
    built = 0
    for page in sorted(SRC.glob("*/*.j2")):
        rel = page.relative_to(SRC).as_posix()
        if page.name.startswith("_") or page.parent.name in ("shared", "icons"):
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
