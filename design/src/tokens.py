#!/usr/bin/env python3
"""Turn design/system/tokens.toml into everything that reads the tokens.

    python3 design/src/tokens.py

Writes
    qt/qml/Theme.qml                 the app's QML singleton
    design/system/TOKENS.md          the values as tables
    qt/src/graphite.tmTheme          the code colours for syntect (the app reads it at build time)
    design/src/g/tokens.css          CSS variables with the same names, for the mockups

The token file's own header explains its format.
"""
import pathlib
import tomllib

DESIGN = pathlib.Path(__file__).resolve().parent.parent
SRC = DESIGN / "system" / "tokens.toml"
GENERATED = "GENERATED from design/system/tokens.toml by design/src/tokens.py. Change the tokens there, then run it again."


def load():
    """[(group key, title, note, px, [(name, value, note)])], in file order."""
    groups = []
    for key, table in tomllib.loads(SRC.read_text()).items():
        tokens = [(k, v[0], v[1]) for k, v in table.items() if isinstance(v, list)]
        groups.append((key, table.get("title", key), table.get("note", ""), bool(table.get("px")), tokens))
    return groups


def kind(value, index):
    """color | int | real | enum | string, following aliases."""
    if isinstance(value, str) and value.startswith("="):
        return kind(index[value[1:]], index)
    if isinstance(value, str) and value.startswith("#"):
        return "color"
    if isinstance(value, str) and value.startswith("Easing."):
        return "enum"
    if isinstance(value, bool):
        raise SystemExit("booleans aren't tokens")
    if isinstance(value, int):
        return "int"
    if isinstance(value, float):
        return "real"
    return "string"


def split_color(value):
    """'#rrggbb@0.13' -> ('rrggbb', 0.13)."""
    rgb, _, alpha = value[1:].partition("@")
    if len(rgb) != 6:
        raise SystemExit(f"colour {value!r} isn't #rrggbb")
    return rgb.lower(), float(alpha) if alpha else 1.0


def qml_color(value):
    rgb, a = split_color(value)
    return f'"#{rgb}"' if a == 1.0 else f'"#{round(a * 255):02x}{rgb}"'


def css_color(value):
    rgb, a = split_color(value)
    if a == 1.0:
        return f"#{rgb}"
    r, g, b = (int(rgb[i : i + 2], 16) for i in (0, 2, 4))
    return f"rgba({r},{g},{b},{a:g})"


def solid(value, index, under="#111214"):
    """A colour as opaque #rrggbb: an alias resolved, opacity laid over `under`."""
    while value.startswith("="):
        value = index[value[1:]]
    rgb, a = split_color(value)
    if a == 1.0:
        return f"#{rgb}"
    base = split_color(under)[0]
    mix = [round(int(rgb[i : i + 2], 16) * a + int(base[i : i + 2], 16) * (1 - a)) for i in (0, 2, 4)]
    return "#%02x%02x%02x" % tuple(mix)


def num(v):
    return f"{v:g}"


def write_qml(groups, index):
    out = [
        "pragma Singleton",
        "import QtQuick",
        "",
        "// LLM Panel's design tokens: Graphite (dark). Every colour, font and size the screens use.",
        f"// {GENERATED}",
        "QtObject {",
        "    // The user's text size (Settings > General). Every size below follows it: 1.0 is the design size.",
        "    property real zoom: 1.0",
        "",
        "    // A colour at another opacity, for the rare one-off: Theme.tint(Theme.warn, 0.2).",
        "    function tint(c: color, a: real): color {",
        "        return Qt.rgba(c.r, c.g, c.b, a);",
        "    }",
    ]
    for _, title, note, px, tokens in groups:
        out += ["", f"    // {title}" + (f": {note}" if note else "")]
        for name, value, why in tokens:
            k = kind(value, index)
            if isinstance(value, str) and value.startswith("="):
                expr = value[1:]
            elif k == "color":
                expr = qml_color(value)
            elif k == "enum":
                k, expr = "int", value
            elif k == "string":
                expr = f'"{value}"'
            elif px and k == "int":
                expr = f"Math.round({value} * zoom)"
            elif px:
                expr = f"{num(value)} * zoom"
            else:
                expr = num(value)
            line = f"    readonly property {k} {name}: {expr}"
            out.append(line + (f" // {why}" if why else ""))
    out += ["}", ""]
    (DESIGN.parent / "qt" / "qml" / "Theme.qml").write_text("\n".join(out))


def write_css(groups, index):
    out = [f"/* {GENERATED} */", ":root{"]
    for _, title, _, px, tokens in groups:
        out.append(f"  /* {title} */")
        row = []
        for name, value, _ in tokens:
            k = kind(value, index)
            if isinstance(value, str) and value.startswith("="):
                v = f"var(--{value[1:]})"
            elif k == "color":
                v = css_color(value)
            elif k == "enum":
                continue
            elif k == "string":
                v = f'"{value}"'
            elif px:
                v = f"{num(value)}px"
            else:
                v = num(value)
            row.append(f"--{name}:{v};")
        out.append("  " + " ".join(row))
    out += ["}", ""]
    (DESIGN / "src" / "g" / "tokens.css").write_text("\n".join(out))


def write_md(groups, index):
    out = [
        "# Graphite tokens",
        "",
        f"{GENERATED}",
        "",
        "`Theme.qml` holds the same names. Sizes are in pixels at `Theme.zoom` 1.0.",
    ]
    for _, title, note, px, tokens in groups:
        out += ["", f"## {title}", ""]
        if note:
            out += [note, ""]
        out += ["| Token | Value | For |", "|---|---|---|"]
        for name, value, why in tokens:
            if isinstance(value, str) and value.startswith("="):
                shown = f"= `{value[1:]}`"
            elif kind(value, index) == "color":
                rgb, a = split_color(value)
                shown = f"`#{rgb}`" + ("" if a == 1.0 else f" at {round(a * 1000) / 10:g} %")
            elif isinstance(value, str):
                shown = f"`{value}`"
            else:
                shown = f"{num(value)}" + (" px" if px else "")
            out.append(f"| `{name}` | {shown} | {why} |")
    out.append("")
    (DESIGN / "system" / "TOKENS.md").write_text("\n".join(out))


def write_tmtheme(index):
    c = lambda name: solid(index[name], index, under=solid(index["inset"], index))
    rules = [
        ("Comment", "comment, punctuation.definition.comment", c("synComment"), ""),
        ("String", "string, punctuation.definition.string, markup.inline.raw, markup.raw", c("synString"), ""),
        ("Number, boolean", "constant.numeric, constant.language, constant.character", c("synNumber"), ""),
        ("Keyword", "keyword, storage, storage.type, storage.modifier, variable.language, entity.name.tag", c("synKeyword"), ""),
        ("Function", "entity.name.function, support.function, meta.function-call entity.name, variable.function", c("synFunction"), ""),
        (
            "Type",
            "entity.name.type, entity.name.class, entity.name.struct, entity.name.enum, entity.name.trait, entity.name.namespace, "
            "support.type, support.class, entity.other.inherited-class, entity.other.attribute-name, constant.other, support.constant",
            c("synType"),
            "",
        ),
        ("Operator, punctuation", "keyword.operator, punctuation", c("synText"), ""),
        ("Heading", "markup.heading, entity.name.section", c("text"), "bold"),
        ("Bold", "markup.bold", c("text"), "bold"),
        ("Italic", "markup.italic", c("synText"), "italic"),
        ("Link", "markup.underline.link, string.other.link", c("accent"), ""),
        ("Inserted", "markup.inserted", c("ok"), ""),
        ("Deleted", "markup.deleted", c("bad"), ""),
        ("Changed", "markup.changed", c("warn"), ""),
        ("Invalid", "invalid", c("bad"), ""),
    ]

    def entry(name, scope, fg, style):
        style_xml = f"<key>fontStyle</key><string>{style}</string>" if style else ""
        return (
            f"<dict><key>name</key><string>{name}</string><key>scope</key><string>{scope}</string>"
            f"<key>settings</key><dict><key>foreground</key><string>{fg}</string>{style_xml}</dict></dict>"
        )

    head = (
        "<dict><key>settings</key><dict>"
        f"<key>background</key><string>{c('inset')}</string>"
        f"<key>foreground</key><string>{c('synText')}</string>"
        f"<key>caret</key><string>{c('accent')}</string>"
        f"<key>selection</key><string>{c('selection')}</string>"
        f"<key>lineHighlight</key><string>{c('bg2')}</string>"
        f"<key>gutterForeground</key><string>{c('textFaint')}</string>"
        "</dict></dict>"
    )
    body = "\n    ".join([head] + [entry(*r) for r in rules])
    (DESIGN.parent / "qt" / "src" / "graphite.tmTheme").write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
        f"<!-- {GENERATED} -->\n"
        '<plist version="1.0">\n<dict>\n'
        "  <key>name</key><string>Graphite</string>\n"
        "  <key>author</key><string>LLM Panel</string>\n"
        "  <key>settings</key>\n  <array>\n    "
        f"{body}\n  </array>\n"
        "  <key>uuid</key><string>6e8bff00-4c50-4772-6170-686974650001</string>\n"
        "  <key>colorSpaceName</key><string>sRGB</string>\n"
        "</dict>\n</plist>\n"
    )


def main():
    groups = load()
    index = {}
    for _, _, _, _, tokens in groups:
        for name, value, _ in tokens:
            if name in index:
                raise SystemExit(f"token {name!r} is defined twice")
            index[name] = value
    for name, value in index.items():
        if isinstance(value, str) and value.startswith("=") and value[1:] not in index:
            raise SystemExit(f"{name} points at {value[1:]!r}, which isn't a token")
    write_qml(groups, index)
    write_css(groups, index)
    write_md(groups, index)
    write_tmtheme(index)
    print(f"{len(index)} tokens -> ../qt/qml/Theme.qml, ../qt/src/graphite.tmTheme, system/TOKENS.md, src/g/tokens.css")


if __name__ == "__main__":
    main()
