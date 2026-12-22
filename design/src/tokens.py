#!/usr/bin/env python3
"""Turn design/system/tokens.toml and design/system/themes/*.toml into everything that reads them.

    python3 design/src/tokens.py            write the files
    python3 design/src/tokens.py --check    write nothing; fail if a file isn't what would be written

Writes
    qt/qml/Theme.qml                 the app's QML singleton: every token, every theme's colours
    qt/src/themes.rs                 the same colours for the Rust side (terminal, pages)
    qt/src/themes/<theme>.tmTheme    each theme's code colours for syntect
    design/system/TOKENS.md          the values as tables
    design/src/g/tokens.css          Graphite as CSS variables with the same names, for the mockups

tokens.toml's own header explains its format. It fails when a theme lacks a colour or has one
nobody knows; design/src/contrast.py says whether the colours can be read.
"""
import pathlib
import sys
import tomllib

DESIGN = pathlib.Path(__file__).resolve().parent.parent
QT = DESIGN.parent / "qt"
SRC = DESIGN / "system" / "tokens.toml"
THEMES = DESIGN / "system" / "themes"
# in the order the picker shows them
ORDER = ["graphite", "umber", "onyx", "chalk", "vellum", "fog"]
GENERATED = "GENERATED from design/system/tokens.toml and themes/ by design/src/tokens.py. Change them there, then run it again."
# what would be written: path -> text
OUT = {}


def load():
    """[(group key, title, note, px, [(name, value, note)])], in file order."""
    groups = []
    for key, table in tomllib.loads(SRC.read_text()).items():
        tokens = [(k, v[0], v[1]) for k, v in table.items() if isinstance(v, list)]
        groups.append((key, table.get("title", key), table.get("note", ""), bool(table.get("px")), tokens))
    return groups


def resolve(name, index):
    """A token's own value, through its aliases."""
    value = index[name]
    while isinstance(value, str) and value.startswith("="):
        value = index[value[1:]]
    return value


def load_themes(groups, index):
    """[{key, name, dark, about, index}] in ORDER, Graphite first. Every theme's index has every token."""
    fixed = {k for k, t in tomllib.loads(SRC.read_text()).items() if t.get("fixed")}
    needed, may = set(), set()
    for key, _, _, _, tokens in groups:
        for name, value, _ in tokens:
            if key in fixed or key == "compat":
                continue
            if kind(value, index) == "color":
                (may if value.startswith("=") else needed).add(name)
            elif key == "shadow":
                may.add(name)
    found = {p.stem for p in THEMES.glob("*.toml")}
    if found != set(ORDER[1:]):
        raise SystemExit(f"themes/ has {sorted(found)}, ORDER in tokens.py {ORDER[1:]}")
    themes = [{"key": "graphite", "name": "Graphite", "dark": True, "about": "Cool and dense, like a code editor", "index": index}]
    changed = set(needed)
    for key in ORDER[1:]:
        t = tomllib.loads((THEMES / f"{key}.toml").read_text())
        about = {k: t.pop(k) for k in ("name", "dark", "about")}
        if missing := sorted(needed - t.keys()):
            raise SystemExit(f"themes/{key}.toml lacks {', '.join(missing)}")
        if extra := sorted(t.keys() - needed - may):
            raise SystemExit(f"themes/{key}.toml has {', '.join(extra)}, which no theme may set")
        for name, value in t.items():
            if kind(value, {**index, **t}) != kind(index[name], index):
                raise SystemExit(f"themes/{key}.toml: {name} isn't a {kind(index[name], index)}")
            if isinstance(value, str) and value.startswith("#"):
                split_color(value)
        changed |= t.keys()
        themes.append({"key": key, **about, "index": {**index, **t}})
    return themes, [n for _, _, _, _, tokens in groups for n, _, _ in tokens if n in changed]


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


def write_qml(groups, index, themes, changed):
    out = [
        "pragma Singleton",
        "import QtQuick",
        "",
        "// LocalLM's design tokens: every colour, font and size the screens use, and every theme's colours.",
        "// The values below are Graphite's; `apply` puts another theme's in their place.",
        f"// {GENERATED}",
        "QtObject {",
        "    // The user's text size (Settings > General). Every size below follows it: 1.0 is the design size.",
        "    property real zoom: 1.0",
        "",
        "    // A colour at another opacity, for the rare one-off: Theme.tint(Theme.warn, 0.2).",
        "    function tint(c: color, a: real): color {",
        "        return Qt.rgba(c.r, c.g, c.b, a);",
        "    }",
        "",
        "    // The theme on show. It changes after the colours have, so whatever puts many of them together",
        "    // (Prose's sheets) waits for it instead of being made again at each colour.",
        '    property string key: "graphite"',
        "    property bool dark: true",
        "",
        "    // The themes there are, as Settings shows them.",
        "    readonly property var list: [",
        *(f'        {{"key": "{t["key"]}", "name": "{t["name"]}", "dark": {str(t["dark"]).lower()}, "about": "{t["about"]}"}}' + ("," if t is not themes[-1] else "") for t in themes),
        "    ]",
        "",
        "    // The theme the settings ask for: one's name, or \"system\", which goes with the desktop",
        "    // (`dark`: whether it's dark now). A name nobody knows is Graphite.",
        "    function asked(settings: var, dark: bool): string {",
        '        const to = settings.theme !== "system" ? settings.theme : dark ? settings.theme_dark : settings.theme_light;',
        '        return palettes[to] !== undefined ? to : "graphite";',
        "    }",
        "",
        "    function apply(to: string) {",
        "        if (to === key || palettes[to] === undefined)",
        "            return;",
        "        const p = palettes[to];",
        "        for (const name in p)",
        "            this[name] = p[name];",
        "        dark = list.find(t => t.key === to).dark;",
        "        key = to;",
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
            line = f"    {'' if name in changed else 'readonly '}property {k} {name}: {expr}"
            out.append(line + (f" // {why}" if why else ""))
    out += ["", "    // Each theme's values of what differs between them", "    readonly property var palettes: ({"]
    for t in themes:
        out.append(f'            "{t["key"]}": {{')
        for name in changed:
            v = resolve(name, t["index"])
            out.append(f'                "{name}": {qml_color(v) if isinstance(v, str) else v}' + ("," if name != changed[-1] else ""))
        out.append("            }" + ("," if t is not themes[-1] else ""))
    out += ["        })", "}", ""]
    OUT[QT / "qml" / "Theme.qml"] = "\n".join(out)


def write_rust(themes):
    """Every colour of every theme, opaque ones as "#rrggbb", the others as rgba()."""
    names = [n for n in themes[0]["index"] if kind(themes[0]["index"][n], themes[0]["index"]) == "color"]
    out = [
        f"//! {GENERATED}",
        "",
        "pub struct Theme {",
        "    pub key: &'static str,",
        "    pub dark: bool,",
        "    /// The code colours, for syntect.",
        "    pub syntax: &'static str,",
        "    /// (token, CSS colour), sorted by the token.",
        "    pub colours: &'static [(&'static str, &'static str)],",
        "}",
        "",
        f"pub static THEMES: [Theme; {len(themes)}] = [",
    ]
    for t in themes:
        out += [
            "    Theme {",
            f'        key: "{t["key"]}",',
            f"        dark: {str(t['dark']).lower()},",
            f'        syntax: include_str!("themes/{t["key"]}.tmTheme"),',
            "        colours: &[",
            *(f'            ("{n}", "{css_color(resolve(n, t["index"]))}"),' for n in sorted(names)),
            "        ],",
            "    },",
        ]
    out += ["];", ""]
    OUT[QT / "src" / "themes.rs"] = "\n".join(out)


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
    OUT[DESIGN / "src" / "g" / "tokens.css"] = "\n".join(out)


def write_md(groups, index, themes, changed):
    out = [
        "# Tokens",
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
    out += ["", "## The themes", "", "What each theme has in place of Graphite's values above.", ""]
    out += ["| Token | " + " | ".join(t["name"] for t in themes) + " |", "|---" * (len(themes) + 1) + "|"]
    for name in changed:
        cells = []
        for t in themes:
            v = resolve(name, t["index"])
            rgb, a = split_color(v) if isinstance(v, str) else (None, 1)
            cells.append(f"{v} px" if rgb is None else f"`#{rgb}`" + ("" if a == 1.0 else f" {round(a * 100):g} %"))
        out.append(f"| `{name}` | " + " | ".join(cells) + " |")
    out.append("")
    OUT[DESIGN / "system" / "TOKENS.md"] = "\n".join(out)


def write_tmtheme(theme, at):
    index = theme["index"]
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
        ("Link", "markup.underline.link, string.other.link", c("link"), ""),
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
    OUT[QT / "src" / "themes" / f"{theme['key']}.tmTheme"] = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n'
        f"<!-- {GENERATED} -->\n"
        '<plist version="1.0">\n<dict>\n'
        f"  <key>name</key><string>{theme['name']}</string>\n"
        "  <key>author</key><string>LocalLM</string>\n"
        "  <key>settings</key>\n  <array>\n    "
        f"{body}\n  </array>\n"
        f"  <key>uuid</key><string>6e8bff00-4c50-4772-6170-68697465{at + 1:04d}</string>\n"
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
    themes, changed = load_themes(groups, index)
    write_qml(groups, index, themes, changed)
    write_rust(themes)
    write_css(groups, index)
    write_md(groups, index, themes, changed)
    for at, theme in enumerate(themes):
        write_tmtheme(theme, at)
    if "--check" in sys.argv[1:]:
        stale = [str(p.relative_to(DESIGN.parent)) for p, text in OUT.items() if not p.exists() or p.read_text() != text]
        if stale:
            raise SystemExit("out of date (run python3 design/src/tokens.py): " + ", ".join(stale))
        return
    for path, text in OUT.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    print(f"{len(index)} tokens, {len(themes)} themes ({len(changed)} values each) -> " + ", ".join(str(p.relative_to(DESIGN.parent)) for p in OUT))


if __name__ == "__main__":
    main()
