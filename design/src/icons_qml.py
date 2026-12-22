#!/usr/bin/env python3
"""Turn the icons the mockups use into path data for Qt.

    python3 design/src/icons_qml.py

Reads design/src/icons/*.svg (Lucide, ISC licence) and writes
qt/qml/Icons.qml: a singleton holding each icon as one SVG path
string in Lucide's 24-unit box. Icon.qml draws it with QtQuick.Shapes, so the app
needs no SVG plugin and no image files, and an icon takes any colour and size.

Circles, rectangles, lines and polylines become path commands; every icon is
stroked only (none of the ones in use has a filled part).
"""
import pathlib
import re
import xml.etree.ElementTree as ET

DESIGN = pathlib.Path(__file__).resolve().parent.parent
ICONS = DESIGN / "src" / "icons"
OUT = DESIGN.parent / "qt" / "qml" / "Icons.qml"

# drawn by hand for LLM Panel, not from Lucide
OWN = {
    "mark": "M4.4 6.4 10 12 4.4 17.6 M13.2 18h6.4",
    # a disc half dark, half light: the themes
    "theme": "M12 2.5a9.5 9.5 0 1 0 0 19 9.5 9.5 0 1 0 0-19 M12 7a5 5 0 0 1 0 10z",
}


def n(v: float) -> str:
    s = f"{v:.3f}".rstrip("0").rstrip(".")
    return "0" if s in ("", "-0") else s


def f(el, name, default=0.0):
    return float(el.get(name, default))


NUM = r"[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?"


def absolute_start(d: str) -> str:
    """A path that opens with a relative "m" starts from 0,0 on its own, but from the end of the
    one before it once the icon's paths are joined: make that first move absolute."""
    m = re.match(rf"m\s*({NUM})[\s,]*({NUM})[\s,]*", d)
    if not m:
        return d
    rest = d[m.end():]
    more = "l" if re.match(NUM, rest) else ""      # the pairs after a relative move are relative lines
    return f"M{m.group(1)} {m.group(2)}{more}{rest}"


def to_path(el) -> str:
    tag = el.tag.rsplit("}", 1)[-1]
    if el.get("fill") not in (None, "none"):
        raise SystemExit(f"a filled <{tag}>: Icon.qml only strokes")
    if tag == "path":
        return absolute_start(el.get("d").strip())
    if tag == "line":
        return f"M{n(f(el, 'x1'))} {n(f(el, 'y1'))}L{n(f(el, 'x2'))} {n(f(el, 'y2'))}"
    if tag in ("polyline", "polygon"):
        pts = re.findall(r"-?\d*\.?\d+", el.get("points"))
        pairs = [f"{pts[i]} {pts[i + 1]}" for i in range(0, len(pts), 2)]
        return "M" + "L".join(pairs) + ("z" if tag == "polygon" else "")
    if tag in ("circle", "ellipse"):
        cx, cy = f(el, "cx"), f(el, "cy")
        rx = f(el, "r") if tag == "circle" else f(el, "rx")
        ry = f(el, "r") if tag == "circle" else f(el, "ry")
        return (f"M{n(cx - rx)} {n(cy)}a{n(rx)} {n(ry)} 0 1 0 {n(2 * rx)} 0"
                f"a{n(rx)} {n(ry)} 0 1 0 {n(-2 * rx)} 0z")
    if tag == "rect":
        x, y, w, h = f(el, "x"), f(el, "y"), f(el, "width"), f(el, "height")
        rx = f(el, "rx", el.get("ry", 0))
        ry = f(el, "ry", rx)
        if rx == 0 and ry == 0:
            return f"M{n(x)} {n(y)}h{n(w)}v{n(h)}h{n(-w)}z"
        a = f"a{n(rx)} {n(ry)} 0 0 1"
        return (f"M{n(x + rx)} {n(y)}h{n(w - 2 * rx)}{a} {n(rx)} {n(ry)}v{n(h - 2 * ry)}{a} {n(-rx)} {n(ry)}"
                f"h{n(-(w - 2 * rx))}{a} {n(-rx)} {n(-ry)}v{n(-(h - 2 * ry))}{a} {n(rx)} {n(-ry)}z")
    raise SystemExit(f"don't know how to draw <{tag}>")


def main():
    icons = dict(OWN)
    for svg in sorted(ICONS.glob("*.svg")):
        root = ET.parse(svg).getroot()
        icons[svg.stem] = " ".join(to_path(el) for el in root)
    out = [
        "pragma Singleton",
        "import QtQuick",
        "",
        "// The icons, each as one SVG path in a 24-unit box, stroked by Icon.qml. Lucide (ISC licence,",
        "// design/src/icons/LICENSE-lucide.txt); \"mark\" is LLM Panel's own.",
        "// GENERATED from design/src/icons/*.svg by design/src/icons_qml.py. Add an icon there, then run it again.",
        "QtObject {",
        "    readonly property var paths: ({",
    ]
    names = sorted(icons)
    for i, name in enumerate(names):
        out.append(f'            "{name}": "{icons[name]}"' + ("," if i < len(names) - 1 else ""))
    out += [
        "        })",
        "",
        "    // An unknown name draws nothing and says so, so a typo is found the first time the screen is opened.",
        "    function path(name: string): string {",
        '        if (name === "")',
        '            return "";',
        "        const d = paths[name];",
        "        if (d === undefined) {",
        '            console.warn("Icons: no icon named", name);',
        '            return "";',
        "        }",
        "        return d;",
        "    }",
        "}",
        "",
    ]
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text("\n".join(out))
    print(f"{len(names)} icons -> {OUT.relative_to(DESIGN.parent)}")


if __name__ == "__main__":
    main()
