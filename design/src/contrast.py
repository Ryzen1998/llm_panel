#!/usr/bin/env python3
"""Whether every theme can be read: WCAG contrast of each colour on each surface it is used on, and
how far green, amber and red stay apart for people with red-green colour blindness.

    python3 design/src/contrast.py            the failures and a summary, one line a theme
    python3 design/src/contrast.py --quiet    only what fails
    python3 design/src/contrast.py --table    as a Markdown table, the lowest of each row

Fails (exit 1) when a theme misses a target. Graphite is as the user chose it: where it is under a
target it is listed, and only a value lower than today's (GRAPHITE below) fails.
"""
import sys

import tokens as tk

# What stands on what: (what it is, colours, surfaces, the least contrast). A surface "a+b" is b laid over a.
WORDS = 4.5
SHAPE = 3.0
SURFACES = ["bg0", "bg1", "bg2", "bg3", "bg4"]
PAIRS = [
    ("Titles, labels", ["text"], SURFACES + ["inset", "field", "tipFill", "toastFill", "bg0+selectTint", "bg2+pressTint", "toastFill+badSoft"], WORDS),
    ("A message's words", ["textProse"], ["bg1", "bg2"], WORDS),
    ("Selected text", ["text", "textProse", "textCode"], ["bg1+selection", "bg2+selection", "inset+selection"], WORDS),
    ("Secondary words", ["textDim"], SURFACES + ["bg0+hoverTint", "inset"], WORDS),
    ("Small grey words", ["textMuted"], SURFACES + ["inset", "field", "bg0+selectTint", "bg2+hoverTint", "bg2+warnWash"], WORDS),
    ("Line numbers, a check box's outline", ["textFaint"], ["bg0", "bg1", "bg2", "inset"], SHAPE),
    ("Code", ["textCode", "synText", "synKeyword", "synFunction", "synType", "synNumber", "synString", "synComment"], ["inset"], WORDS),
    ("Links", ["link"], ["bg1", "bg2", "inset"], WORDS),
    ("Accent words and marks", ["accent"], ["bg0", "bg1", "bg2", "inset", "bg1+accentSoft", "bg2+accentSoft"], WORDS),
    ("On the main button", ["textOnAccent"], ["accent", "accentHover", "accentPressed"], WORDS),
    ("On the red button", ["textOnBad"], ["bad", "badHover", "badPressed"], WORDS),
    ("The tick on green", ["textOnOk"], ["ok"], SHAPE),
    ("The close button's cross", ["closeInk"], ["closeHover", "closePressed"], SHAPE),
    ("Green words", ["ok"], ["bg0", "bg1", "bg2", "inset", "inset+okSoft", "bg2+okSoft"], WORDS),
    ("Amber words", ["warn"], ["bg0", "bg1", "bg2", "inset", "bg2+warnSoft", "bg1+warnWash", "bg0+warnSoft"], WORDS),
    ("Red words", ["bad"], ["bg0", "bg1", "bg2", "inset", "inset+badSoft", "bg2+badSoft", "bg1+badWash"], WORDS),
    ("A diff's @@ line", ["textMuted"], ["inset+hunk", "bg2"], WORDS),
    ("A mode's icon", ["modeAsk", "modeReview", "modeTurbo", "modePlan"], ["bg0", "bg2"], SHAPE),
    ("Focus rings", ["focusRing"], ["bg0", "bg1", "bg2"], SHAPE),
    ("The red button's focus ring", ["badRing"], ["bg1", "bg2"], SHAPE),
    ("A focused field, an open card", ["accentLine"], ["bg1", "bg2"], SHAPE),
    ("A card that needs you", ["warnLine"], ["bg1", "bg2"], SHAPE),
    ("A switch that is on", ["knobOn"], ["accent"], SHAPE),
    ("A slider's handle", ["handle"], ["bg1", "bg2"], SHAPE),
    ("Terminal colours 1-7, 9-15", ["termRed", "termGreen", "termYellow", "termBlue", "termMagenta", "termCyan", "termWhite", "termBrightRed", "termBrightGreen",
        "termBrightYellow", "termBrightBlue", "termBrightMagenta", "termBrightCyan", "termBrightWhite"], ["inset"], WORDS),
    ("Terminal colour 8", ["termBrightBlack"], ["inset"], SHAPE),
    ("Black on the terminal's colours", ["termBlack"], ["termGreen", "termYellow", "termCyan", "termWhite", "termBrightWhite"], SHAPE),
]
# Graphite's own values under a target, as the user has it: row -> the lowest today
GRAPHITE = {
    "Line numbers, a check box's outline": 2.86,
    "Focus rings": 2.15,
    "The red button's focus ring": 2.14,
    "A focused field, an open card": 2.62,
}


def rgba(name, index):
    rgb, a = tk.split_color(tk.resolve(name, index))
    return [int(rgb[i : i + 2], 16) / 255 for i in (0, 2, 4)], a


def over(name, base, index):
    c, a = rgba(name, index)
    return [x * a + y * (1 - a) for x, y in zip(c, base)]


def surface(spec, index):
    first, *rest = spec.split("+")
    c = rgba(first, index)[0]
    for name in rest:
        c = over(name, c, index)
    return c


def linear(c):
    return [x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in c]


def luminance(c):
    r, g, b = linear(c)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contrast(a, b):
    x, y = sorted((luminance(a), luminance(b)), reverse=True)
    return (x + 0.05) / (y + 0.05)


def oklab(lin):
    r, g, b = lin
    l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b) ** (1 / 3)
    m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b) ** (1 / 3)
    s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b) ** (1 / 3)
    return (0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8057747560 * s)


# Machado, Oliveira and Fernandes 2009, severity 1
BLIND = {
    "protan": ((0.152286, 1.052583, -0.204868), (0.114503, 0.786281, 0.099216), (-0.003882, -0.048116, 1.051998)),
    "deutan": ((0.367322, 0.860646, -0.227968), (0.280085, 0.672501, 0.047413), (-0.011820, 0.042940, 0.968881)),
}


def apart(index):
    """The least distance (OKLab, x100) between green, amber and red, for each kind of colour blindness."""
    out = {}
    for kind, m in BLIND.items():
        seen = []
        for name in ("ok", "warn", "bad"):
            lin = linear(rgba(name, index)[0])
            seen.append(oklab([min(1, max(0, sum(k * x for k, x in zip(row, lin)))) for row in m]))
        d = [(sum((x - y) ** 2 for x, y in zip(seen[i], seen[j])) ** 0.5 * 100, p) for i, j, p in ((0, 1, "green/amber"), (0, 2, "green/red"), (1, 2, "amber/red"))]
        out[kind] = min(d)
    return out


def check(theme):
    """[(row, least wanted, lowest found, where)]"""
    index = theme["index"]
    rows = []
    for title, fgs, bgs, least in PAIRS:
        found = []
        for fg in fgs:
            for bg in bgs:
                base = surface(bg, index)
                found.append((contrast(over(fg, base, index), base), f"{fg} on {bg}"))
        rows.append((title, least, *min(found)))
    return rows


def main():
    groups = tk.load()
    index = {n: v for *_, tokens in groups for n, v, _ in tokens}
    themes, _ = tk.load_themes(groups, index)
    if len(sys.argv) > 2 and sys.argv[1] == "--only":
        themes = [t for t in themes if t["key"] in sys.argv[2:]]
    table = {t["key"]: check(t) for t in themes}
    bad = 0
    base = apart(index)
    for t in themes:
        misses = [r for r in table[t["key"]] if r[2] < r[1] - 0.005]
        for title, least, got, where in misses:
            known = t["key"] == "graphite" and got >= GRAPHITE.get(title, 99) - 0.01
            bad += not known
            if known and "--quiet" in sys.argv:
                continue
            print(f"{'as it is' if known else 'FAIL    '} {t['key']:9} {title}: {got:.2f}, wanted {least} ({where})")
        near = apart(t["index"])
        for kind, (d, pair) in near.items():
            if d < base[kind][0] - 0.05:
                bad += 1
                print(f"FAIL     {t['key']:9} {kind}: {pair} {d:.1f} apart, Graphite {base[kind][0]:.1f}")
        if "--quiet" in sys.argv:
            continue
        print(f"{t['key']:9} {len(table[t['key']]) - len(misses)} of {len(PAIRS)} rows reach their target; colour blindness: "
              + ", ".join(f"{k} {d:.1f} ({p})" for k, (d, p) in near.items()))
    if "--table" in sys.argv:
        print("\n| What | wanted | " + " | ".join(t["name"] for t in themes) + " |\n|---|---" + "|---" * len(themes) + "|")
        for i, (title, *_, least) in enumerate(PAIRS):
            print(f"| {title} | {least} | " + " | ".join(f"{table[t['key']][i][2]:.1f}" for t in themes) + " |")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
