#!/usr/bin/env python3
"""Load the coding agent's settings in real Qt, use them as a person would and take their pictures.

    python3 design/src/qt_settings.py             # with no screen: Qt's "offscreen" platform
    python3 design/src/qt_settings.py --display   # on the private display of qt/kit/up.sh, with OpenGL

It opens design/system/SettingsGallery.qml with the app's own QML files (qt/qml) and fonts, and
fails if any QML file gives a warning. Both pages read design/system/AgentSettingsStandIn.qml, the stand-in for
the engine's settings, so a change does what the engine would do with it.

Pictures, in design/system/:
    settings.png          the Limits tab at rest: as the screen has it, and narrow with three models
    settings-states.png   what a still picture can't show, top to bottom: the pointer on Reset (with
                          its tip), a number selected, one that doesn't fit, the model's menu open,
                          the last model agents may choose, a model no longer offered, subagents
                          off, a change on its way, one the agent refused, the agent out of reach
    settings-tab.png      the tab's own states: changed elsewhere, reading, couldn't be read,
                          read-only, a part the agent isn't running

Two more go to design/.build/ for a look, not into git: settings-find.png (a search) and
settings-zoom.png (the largest text size).

The pictures in git are made with --display (qt_bench.py says why).
"""
from qt_bench import DESIGN, launch

BUILD = DESIGN / ".build"

KEYS = ["maxParallelToolCalls", "maxDepth", "maxActiveSubagents", "defaultModel", "enabled", "allowedModels", "timeoutMs", "maxOutputBytes"]
QWEN = '{"provider":"llamacpp","model":"qwen4-unbound"}'
CODER = '{"provider":"llamacpp","model":"qwen4-9b-coder"}'
DEVSTRAL = '{"provider":"llamacpp","model":"devstral-24b"}'
WEB = "Web pages are fetched directly from this computer. Web searches go through LocalLM, to the service set up under General."
NEED = "Choose at least one model below first."


def body(b):
    from PySide6.QtCore import Qt

    check, inside, named, click, key, wait = b.check, b.inside, b.named, b.click, b.key, b.wait
    page_a, page_b = named("pageA"), named("pageB")
    stand_a, stand_b = named("standInA"), named("standInB")
    z = b.theme("zoom")
    bad = b.colour(b.theme("bad"))

    def rows(page):
        return {r.objectName(): r for r in inside(page, "AgentSettingRow") if r.isVisible()}

    def asked(stand):
        return list(stand.property("asked").toVariant())

    def last(stand):
        said = asked(stand)
        return said[-1] if said else ""

    def field(row):
        return inside(row, "AgentSettingNumber")[0]

    def switch(row):
        return inside(row, "Toggle")[0]

    def choice(row):
        return inside(row, "AgentSettingChoice")[0]

    def models(row):
        """The lines of the models list: (name, id, note, on, can be pressed)."""
        out = []
        for flip in inside(inside(row, "AgentSettingModels")[0], "Toggle"):
            words = [t.property("text") for t in flip.parentItem().childItems()[1].childItems() if t.isVisible()]
            out.append((words[0], words[1], words[2] if len(words) > 2 else "", flip.property("checked"), flip.isEnabled()))
        return out

    def flips(row):
        return inside(inside(row, "AgentSettingModels")[0], "Toggle")

    def edge(item):
        return b.colour(item.property("edge"))

    def enter(item, text):
        """Types `text` over what a field holds, then Enter."""
        click(item)
        wait(30)
        # a click on a field that has the keyboard only places the caret
        key(Qt.Key.Key_A, Qt.KeyboardModifier.ControlModifier)
        b.type(text)
        key(Qt.Key.Key_Return)
        wait(30)

    def scene(stand, name, **more):
        """A stand-in's scene from the start, with what it answers."""
        for k, v in {"takes": 0, "stale": False, "down": False, "refuses": "", "phase": "ready", "failure": "", "writable": True, "conflict": False, **more}.items():
            stand.setProperty(k, v)
        stand.setProperty("scene", "")
        stand.setProperty("scene", name)
        wait(60)

    def marks(page):
        return {k: (r.property("standard") if r.property("changed") else "") for k, r in rows(page).items()}

    def words(row):
        """What a row says before its control, left to right: its texts that show."""
        return [t.property("text") for t in inside(row.childItems()[2], "QQuickText") if t.isVisible()]

    def overlaps(page):
        """The rows whose name and hint run under what stands at their right."""
        out = []
        for k, r in rows(page).items():
            dot, said, before, slot = r.childItems()[:4]
            edge = r.width() if r.property("stacked") and not r.property("led") else before.x() if r.property("led") else slot.x()
            if said.width() < 160 * b.theme("zoom") - 0.5 or said.x() + said.width() > edge + 0.5 or any(t.property("truncated") for t in inside(said, "QQuickText")):
                out.append(k)
        return out

    def where():
        """What has the keyboard: its setting, and what it is."""
        item = b.win.activeFocusItem()
        row = item
        while row is not None and b.kind(row) != "AgentSettingRow":
            row = row.parentItem()
        return (row.objectName() if row else "", "Reset" if item.objectName() == "reset" else b.kind(item))

    b.save(b.grab(), "settings")

    print("how a number is written and read")
    check("what the agent stores, as a field shows it", list(b.win.property("written").toVariant()),
          ["60 s", "120 s", "1.5 s", "64 KB", "500 KB", "2 MB", "1.5 MB", "1234.567 KB", "999.999 KB", "10", ""])
    check("what is typed, as the agent stores it", list(b.win.property("reads").toVariant()),
          [2000000, 128000, 500000, 3000000, 640000, 1500000, 64000, 512, "no", 90000, 90000, 45000, "no", "no", 7, -1, "no", "no", "no"])
    seconds = "Whole seconds, from 1 to 600."
    check("why a number isn't taken", list(b.win.property("refusals").toVariant()),
          [seconds, seconds, seconds, "", "", "", "Whole seconds, from 2 to 600.", "Whole seconds, from 2 to 600.", "A whole number, 1 or more.", "",
           "A whole number, 0 or more.", "", "A whole number from 1 to 32.", "A whole number.", "A whole number up to 32.",
           "A size, like 64 KB or 2 MB.", "A size, like 64 KB or 2 MB.", "", "At most 1 MB."])
    check("the sentence for a limit nobody could guess", list(b.win.property("ceilings").toVariant()),
          ["At most 600 s.", "At most 600 s.", "At most 32.", "At most 1 MB.", "", ""])

    print("the tab at rest")
    a = rows(page_a)
    check("the five sections", [h.property("text") for h in inside(page_a, "Head") if h.isVisible()], ["Agent loop", "Subagents", "Subagent models", "Commands", "Web"])
    check("the eight settings, in the engine's order", list(a), KEYS)
    check("the numbers", {k: field(a[k]).property("text") for k in KEYS if inside(a[k], "AgentSettingNumber")},
          {"maxParallelToolCalls": "10", "maxDepth": "2", "maxActiveSubagents": "8", "timeoutMs": "120 s", "maxOutputBytes": "64 KB"})
    check("two aren't at their default, and say what it is", {k: v for k, v in marks(page_a).items() if v}, {"maxDepth": "1", "timeoutMs": "60 s"})
    check("Reset shows only on those", [k for k in KEYS if named("reset", a[k]).isVisible()], ["maxDepth", "timeoutMs"])
    check("Reset's tip names the default", named("reset", a["timeoutMs"]).property("text"), "Reset to 60 s")
    check("only the time limit has a limit to say", {k: r.property("limit") for k, r in a.items() if r.property("limit")}, {"timeoutMs": "At most 600 s."})
    check("the subagents' model is the agent's", choice(a["defaultModel"]).property("text"), "Same as the agent")
    check("agents can't be let choose yet: the switch is off and can't be pressed", (switch(a["enabled"]).property("checked"), switch(a["enabled"]).isEnabled()), (False, False))
    check("and the row says what it needs", a["enabled"].property("need"), NEED)
    check("the one model the agent offers, off", models(a["allowedModels"]), [("Qwen4 35B Unbound", "qwen4-unbound", "", False, True)])
    check("the Web section is one line", named("web", page_a).property("text"), WEB)
    check("a number's field is 72 x 24", (field(a["maxDepth"]).width(), field(a["maxDepth"]).height()), (72.0 * z, 24.0 * z))
    check("a row with a one-line hint is 50 px and its line", a["defaultModel"].height(), 51.0 * z)
    check("both pages fit the window", max(named("stageA").height(), named("stageB").height()) + 40 <= b.win.height(), True)
    narrow = rows(page_b)
    check("narrow: the field keeps its size", field(narrow["timeoutMs"]).width(), 72.0 * z)
    check("narrow: the hint wraps, so the row is taller", narrow["timeoutMs"].height() > a["timeoutMs"].height(), True)
    check("narrow: the control stays at the right edge", field(narrow["timeoutMs"]).mapToItem(page_b, 0, 0).x() + field(narrow["timeoutMs"]).width(), page_b.width())

    print("the pointer on Reset")
    reset = named("reset", a["maxDepth"])
    b.move(reset)
    wait(800)
    b.crop("The pointer on Reset: its tip names the default", a["maxDepth"], below=a["maxActiveSubagents"].height(), left=20)
    b.away()

    print("typing a number")
    calls = field(a["maxParallelToolCalls"])
    click(calls)
    wait(30)
    check("a click gives it the keyboard", calls.property("activeFocus"), True)
    check("and selects all of it", calls.property("selectedText"), "10")
    b.crop("A click selects the number", a["maxParallelToolCalls"], left=20)
    b.type("4")
    key(Qt.Key.Key_Return)
    wait(30)
    check("Enter asks for it", asked(stand_a), ["save maxParallelToolCalls 4"])
    check("the field shows it", calls.property("text"), "4")
    check("the row says it isn't the default", marks(page_a)["maxParallelToolCalls"], "10")
    check("the field keeps the keyboard, the number selected", (calls.property("activeFocus"), calls.property("selectedText")), (True, "4"))
    b.type("4")
    key(Qt.Key.Key_Return)
    check("the same number again asks for nothing", len(asked(stand_a)), 1)
    b.type("10")
    key(Qt.Key.Key_Return)
    wait(30)
    check("the default, typed, is a reset", last(stand_a), "reset maxParallelToolCalls")
    check("and the mark goes", marks(page_a)["maxParallelToolCalls"], "")
    b.type("99")
    key(Qt.Key.Key_Escape)
    check("Esc puts back what was there", (calls.property("text"), len(asked(stand_a))), ("10", 2))
    b.type("7")
    key(Qt.Key.Key_Tab)
    wait(30)
    check("leaving the field asks for it too", last(stand_a), "save maxParallelToolCalls 7")
    check("and the keyboard has moved on", calls.property("activeFocus"), False)
    click(named("reset", a["maxParallelToolCalls"]))
    wait(30)
    check("Reset asks for the default", last(stand_a), "reset maxParallelToolCalls")
    check("and the field shows it", (calls.property("text"), named("reset", a["maxParallelToolCalls"]).isVisible()), ("10", False))

    print("a number that doesn't fit")
    time = field(a["timeoutMs"])
    before = len(asked(stand_a))
    enter(time, "900")
    check("900 s: nothing is asked", len(asked(stand_a)), before)
    check("the row says what fits", a["timeoutMs"].property("problem"), seconds)
    check("the field turns red and keeps what was typed", (edge(time), time.property("text")), (bad, "900"))
    b.crop("A number that doesn't fit: nothing is sent, the row says what fits", a["timeoutMs"], left=20)
    key(Qt.Key.Key_Tab)
    wait(30)
    check("leaving it doesn't send it either", (len(asked(stand_a)), time.property("text"), a["timeoutMs"].property("problem")), (before, "900", seconds))
    click(time)
    key(Qt.Key.Key_Escape)
    check("Esc puts the value back and takes the red away", (time.property("text"), a["timeoutMs"].property("problem"), edge(time) == bad), ("120 s", "", False))
    enter(time, "90")
    check("90 is 90 s: asked in ms", (last(stand_a), time.property("text")), ("save timeoutMs 90000", "90 s"))
    wide = field(a["maxActiveSubagents"])
    enter(wide, "0")
    check("subagents at once, 0: a whole number, 1 or more", (a["maxActiveSubagents"].property("problem"), last(stand_a)), ("A whole number, 1 or more.", "save timeoutMs 90000"))
    key(Qt.Key.Key_Escape)
    size = field(a["maxOutputBytes"])
    enter(size, "2 mb")
    check("a size takes its unit: 2 mb", (last(stand_a), size.property("text")), ("save maxOutputBytes 2000000", "2 MB"))
    enter(size, "3")
    check("without one it keeps the unit shown", (last(stand_a), size.property("text")), ("save maxOutputBytes 3000000", "3 MB"))
    enter(size, "lots")
    check("not a size: the row says how one is written", a["maxOutputBytes"].property("problem"), "A size, like 64 KB or 2 MB.")
    key(Qt.Key.Key_Escape)
    enter(size, "64 kb")
    check("the default, typed, is a reset", (last(stand_a), marks(page_a)["maxOutputBytes"]), ("reset maxOutputBytes", ""))
    click(named("reset", a["timeoutMs"]))
    wait(30)
    check("Reset puts the time limit back", (last(stand_a), time.property("text"), marks(page_a)["timeoutMs"]), ("reset timeoutMs", "60 s", ""))
    b.away()

    print("the subagents' model")
    scene(stand_b, "choosing")
    n = rows(page_b)
    pick = choice(n["defaultModel"])
    menu = named("menu", pick)
    check("a chosen model shows by its name, and isn't the default", (pick.property("text"), marks(page_b)["defaultModel"]), ("Qwen4 9B Coder", "same as the agent"))
    click(pick)
    wait(250)
    options = b.all_named("option", menu.property("contentItem"))
    check("a click opens its menu", menu.property("visible"), True)
    check("the agent's own first, then every model offered", [o.parentItem().property("modelData")["text"] for o in options],
          ["Same as the agent", "Qwen4 35B Unbound", "Qwen4 9B Coder", "Devstral 24B"])
    check("the keyboard is on the chosen one", menu.property("at"), 2)
    b.crop("The model's menu, open: the agent's own, then the models it offers", n["defaultModel"], below=128, left=20)
    key(Qt.Key.Key_Down)
    key(Qt.Key.Key_Return)
    wait(250)
    check("Down and Enter choose the next", last(stand_b), "save defaultModel " + DEVSTRAL)
    check("and close the menu", (menu.property("visible"), pick.property("text")), (False, "Devstral 24B"))
    pick.forceActiveFocus(Qt.FocusReason.TabFocusReason)
    key(Qt.Key.Key_Space)
    wait(250)
    check("Space opens it", menu.property("visible"), True)
    key(Qt.Key.Key_Escape)
    wait(250)
    check("Esc closes it and asks for nothing", (menu.property("visible"), last(stand_b)), (False, "save defaultModel " + DEVSTRAL))
    click(pick)
    wait(250)
    click(b.all_named("option", menu.property("contentItem"))[0])
    wait(250)
    check("the agent's own model is the default: a reset", (last(stand_b), pick.property("text"), marks(page_b)["defaultModel"]), ("reset defaultModel", "Same as the agent", ""))
    b.away()

    print("the models agents may choose")
    check("three offered, two on, and agents choose", (models(n["allowedModels"]), switch(n["enabled"]).property("checked")),
          ([("Qwen4 35B Unbound", "qwen4-unbound", "", True, True), ("Qwen4 9B Coder", "qwen4-9b-coder", "", True, True), ("Devstral 24B", "devstral-24b", "", False, True)], True))
    check("the list can't be reset to none while agents choose", named("reset", n["allowedModels"]).isEnabled(), False)
    click(flips(n["allowedModels"])[1])
    wait(60)
    check("one switched off: the list is asked for as a whole", last(stand_b), "save allowedModels [" + QWEN + "]")
    check("the one that is left stays on, and says so", models(n["allowedModels"])[0], ("Qwen4 35B Unbound", "qwen4-unbound", "at least one", True, False))
    b.crop("Agents choose, and one model is left: it stays on", n["allowedModels"], left=20)
    before = len(asked(stand_b))
    click(flips(n["allowedModels"])[0])
    check("pressing it asks for nothing", len(asked(stand_b)), before)
    click(switch(n["enabled"]))
    wait(60)
    check("the switch off is its default: a reset", (last(stand_b), switch(n["enabled"]).property("checked")), ("reset enabled", False))
    check("then the last model can go, and the list can be reset", (models(n["allowedModels"])[0][4], named("reset", n["allowedModels"]).isEnabled()), (True, True))
    click(named("reset", n["allowedModels"]))
    wait(60)
    check("Reset empties the list", (last(stand_b), [m[3] for m in models(n["allowedModels"])], marks(page_b)["allowedModels"]), ("reset allowedModels", [False, False, False], ""))
    check("with none chosen the switch can't be turned on", (switch(n["enabled"]).isEnabled(), n["enabled"].property("need")), (False, NEED))
    first = flips(n["allowedModels"])[0]
    first.forceActiveFocus(Qt.FocusReason.TabFocusReason)
    key(Qt.Key.Key_Space)
    wait(60)
    check("Space turns a model on", last(stand_b), "save allowedModels [" + QWEN + "]")
    check("and its switch keeps the keyboard", flips(n["allowedModels"])[0].property("activeFocus"), True)
    check("now agents can be let choose", (switch(n["enabled"]).isEnabled(), n["enabled"].property("need")), (True, ""))
    click(switch(n["enabled"]))
    wait(60)
    check("the switch asks for itself", (last(stand_b), switch(n["enabled"]).property("checked"), marks(page_b)["enabled"]), ("save enabled true", True, "off"))
    b.away()

    print("a model no longer offered")
    scene(stand_b, "gone")
    n = rows(page_b)
    check("it stays in the list, by the engine's name for it, and says so", models(n["allowedModels"])[3], ("qwen3-coder", "llamacpp", "not offered now", True, True))
    check("the dropdown shows it too", choice(n["defaultModel"]).property("text"), "qwen3-coder")
    b.crop("A model that is on but no longer offered", n["allowedModels"], left=20)
    click(flips(n["allowedModels"])[3])
    wait(60)
    check("switched off, it leaves the list", (last(stand_b), [m[0] for m in models(n["allowedModels"])]),
          ("save allowedModels [" + QWEN + "]", ["Qwen4 35B Unbound", "Qwen4 9B Coder", "Devstral 24B"]))
    b.away()

    print("subagents off")
    scene(stand_b, "nosubagents")
    n = rows(page_b)
    check("depth 0 says so beside the field", n["maxDepth"].property("aside"), "subagents off")
    check("what only matters with subagents is dimmed", [k for k in KEYS if n[k].property("idle")], ["maxActiveSubagents", "defaultModel", "enabled", "allowedModels"])
    b.crop("Depth 0: subagents are off, and what only matters with them is dimmed", n["maxDepth"], below=n["maxActiveSubagents"].height() + n["defaultModel"].height() + 51, left=20)
    enter(field(n["maxActiveSubagents"]), "4")
    check("a dimmed setting still works", last(stand_b), "save maxActiveSubagents 4")
    enter(field(n["maxDepth"]), "1")
    check("depth 1 again: nothing is dimmed", (last(stand_b), n["maxDepth"].property("aside"), [k for k in KEYS if n[k].property("idle")]), ("reset maxDepth", "", []))
    b.away()

    print("a change on its way")
    scene(stand_b, "defaults", takes=700)
    n = rows(page_b)
    calls = field(n["maxParallelToolCalls"])
    enter(calls, "12")
    check("the row is busy, and the field shows what was asked for", (n["maxParallelToolCalls"].property("busy"), calls.property("text"), marks(page_b)["maxParallelToolCalls"]), (True, "12", "10"))
    check("meanwhile the field takes no typing", calls.property("readOnly"), True)
    b.crop("A change on its way to the agent", n["maxParallelToolCalls"], left=20)
    wait(900)
    check("then it has landed: the field shows what the agent has", (n["maxParallelToolCalls"].property("busy"), calls.property("text"), calls.property("readOnly")), (False, "12", False))
    stand_b.setProperty("refuses", "maxDepth")
    depth = field(n["maxDepth"])
    enter(depth, "3")
    check("a change the agent will refuse shows while it is on its way", depth.property("text"), "3")
    wait(900)
    refusal = "The agent refused this: Config field \u201cmaxDepth\u201d is not volatile."
    check("refused: the value goes back and the row says why, in the agent's words", (depth.property("text"), n["maxDepth"].property("problem"), marks(page_b)["maxDepth"]), ("1", refusal, ""))
    b.away()
    b.crop("The agent refused a change", n["maxDepth"], left=20)
    stand_b.setProperty("refuses", "")
    stand_b.setProperty("down", True)
    size = field(n["maxOutputBytes"])
    enter(size, "128")
    wait(900)
    unreachable = "Not saved: the agent couldn't be reached (connection refused)."
    check("out of reach: the same, with what went wrong", (size.property("text"), n["maxOutputBytes"].property("problem")), ("64 KB", unreachable))
    b.away()
    b.crop("The agent couldn't be reached", n["maxOutputBytes"], left=20)
    stand_b.setProperty("down", False)
    stand_b.setProperty("takes", 0)
    enter(size, "128")
    check("the next change that lands clears it", (size.property("text"), n["maxOutputBytes"].property("problem")), ("128 KB", ""))
    enter(depth, "2")
    check("an answer at once works the same", (depth.property("text"), n["maxDepth"].property("problem"), marks(page_b)["maxDepth"]), ("2", "", "1"))
    b.away()

    print("a row too narrow for its default")
    stage_b = named("stageB")
    stage_b.setProperty("width", 456)
    scene(stand_b, "choosing")
    n = rows(page_b)
    check("the page is 400 wide", page_b.width(), 400.0)
    check("the model's row leaves its default to Reset's tip", (n["defaultModel"].property("tight"), words(n["defaultModel"]), named("reset", n["defaultModel"]).isVisible(), named("reset", n["defaultModel"]).property("text")),
          (True, [], True, "Reset to same as the agent"))
    check("it still has its dot", n["defaultModel"].childItems()[0].isVisible(), True)
    check("the switch's row has room, and keeps it", (n["enabled"].property("tight"), words(n["enabled"])), (False, ["default off"]))
    check("the words keep 160 px in every row, and nothing is cut", overlaps(page_b), [])
    b.move(named("reset", n["defaultModel"]))
    wait(800)
    b.crop("400 wide: no room for the default, so Reset's tip has it", n["defaultModel"], below=n["enabled"].height(), left=20)
    b.away()
    stage_b.setProperty("width", 576)
    wait(60)
    check("at 520 the default is written out again", (rows(page_b)["defaultModel"].property("tight"), words(rows(page_b)["defaultModel"])), (False, ["default same as the agent"]))
    b.stack("settings-states")

    print("changed elsewhere")
    scene(stand_b, "defaults", stale=True)
    n = rows(page_b)
    note = named("conflict", page_b)
    check("no note while nothing happened", note.isVisible(), False)
    calls = field(n["maxParallelToolCalls"])
    enter(calls, "5")
    check("the change wasn't saved: the settings were read again", (last(stand_b), calls.property("text"), n["maxParallelToolCalls"].property("problem")), ("save maxParallelToolCalls 5", "10", ""))
    check("and a note at the top says so", (note.isVisible(), note.property("text")),
          (True, "These settings changed elsewhere, so they were read again. Your last change wasn't saved: make it again if you still want it."))
    b.away()
    b.crop("Changed elsewhere: read again, and a note says so", note, below=n["maxParallelToolCalls"].height() + 51, left=20)
    click(named("conflictClose", page_b))
    wait(30)
    check("its cross closes it", note.isVisible(), False)
    stand_b.setProperty("stale", True)
    enter(calls, "5")
    check("again", note.isVisible(), True)
    enter(calls, "6")
    check("the next change takes the note away, and lands", (note.isVisible(), calls.property("text"), last(stand_b)), (False, "6", "save maxParallelToolCalls 6"))
    b.away()

    print("the tab's states")
    scene(stand_b, "defaults", phase="reading")
    check("reading: no rows yet", (len(rows(page_b)), [t.property("text") for t in inside(page_b, "QQuickText") if t.isVisible()]), (0, ["Reading the agent's settings\u2026"]))
    b.crop("Reading", page_b, left=20)
    scene(stand_b, "defaults", phase="failed", failure="dsh didn't start: node: command not found")
    failed = named("failed", page_b)
    check("couldn't be read: what went wrong", (failed.isVisible(), failed.property("text"), named("detail", failed).property("text"), len(rows(page_b))),
          (True, "The agent's settings couldn't be read.", "dsh didn't start: node: command not found", 0))
    b.crop("Couldn't be read", page_b, left=20)
    click(named("retry", page_b))
    wait(60)
    check("Try again asks to read them again", (last(stand_b), len(rows(page_b)), failed.isVisible()), ("retry", 8, False))
    scene(stand_b, "page", writable=False)
    n = rows(page_b)
    lock = named("readOnly", page_b)
    check("read-only: a note says so", (lock.isVisible(), lock.property("text")), (True, "The agent's profile is read-only, so these can't be changed here."))
    controls = [field(n[k]) for k in KEYS if inside(n[k], "AgentSettingNumber")] + [switch(n["enabled"]), choice(n["defaultModel"])] + flips(n["allowedModels"])
    check("and nothing can be pressed", ([c.isEnabled() for c in controls], [named("reset", n[k]).isEnabled() for k in ("maxDepth", "timeoutMs")]), ([False] * 8, [False, False]))
    check("the values still show", (field(n["timeoutMs"]).property("text"), marks(page_b)["timeoutMs"]), ("120 s", "60 s"))
    b.crop("Read-only", lock, below=51 + n["maxParallelToolCalls"].height() + 51 + n["maxDepth"].height(), left=20)
    scene(stand_b, "unserved")
    n = rows(page_b)
    part = [x for x in inside(page_b, "Note") if x.isVisible()]
    check("a part the agent isn't running: a note under its heading", [x.property("text") for x in part], ["The agent isn't running this part, so these can't be changed."])
    check("its settings can't be changed and show no value", [(field(n[k]).isEnabled(), field(n[k]).property("text")) for k in ("timeoutMs", "maxOutputBytes")], [(False, ""), (False, "")])
    check("the others can", [field(n[k]).isEnabled() for k in ("maxParallelToolCalls", "maxDepth", "maxActiveSubagents")], [True, True, True])
    b.crop("A part the agent isn't running", part[0], above=51, below=n["timeoutMs"].height() + n["maxOutputBytes"].height(), left=20)
    b.stack("settings-tab")

    print("no models to offer")
    scene(stand_b, "nomodels")
    n = rows(page_b)
    check("the list says so", [t.property("text") for t in inside(inside(n["allowedModels"], "AgentSettingModels")[0], "QQuickText") if t.isVisible()], ["The agent has no models to offer now."])
    check("the dropdown has the agent's own only", len(choice(n["defaultModel"]).property("options").toVariant()), 1)
    scene(stand_b, "choosing")

    print("the keyboard's way down the page")
    scene(stand_a, "page")
    a = rows(page_a)
    field(a["maxParallelToolCalls"]).forceActiveFocus(Qt.FocusReason.TabFocusReason)
    way = [where()]
    for _ in range(8):
        key(Qt.Key.Key_Tab)
        way.append(where())
    check("Tab goes down the page; in a row, Reset comes before its control; a switch that can't be pressed is passed", way,
          [("maxParallelToolCalls", "AgentSettingNumber"), ("maxDepth", "Reset"), ("maxDepth", "AgentSettingNumber"), ("maxActiveSubagents", "AgentSettingNumber"),
           ("defaultModel", "AgentSettingChoice"), ("allowedModels", "Toggle"), ("timeoutMs", "Reset"), ("timeoutMs", "AgentSettingNumber"), ("maxOutputBytes", "AgentSettingNumber")])
    check("and nothing was asked on the way", asked(stand_a), [])
    key(Qt.Key.Key_Backtab)
    key(Qt.Key.Key_Backtab)
    key(Qt.Key.Key_Space)
    wait(60)
    check("Shift+Tab goes back; Space presses Reset", (last(stand_a), marks(page_a)["timeoutMs"]), ("reset timeoutMs", ""))
    check("Reset has gone, and its field has the keyboard", where(), ("timeoutMs", "AgentSettingNumber"))
    key(Qt.Key.Key_Space)
    wait(60)
    check("so Space asks for nothing more", len(asked(stand_a)), 1)
    key(Qt.Key.Key_Escape)
    scene(stand_b, "defaults", stale=True)
    n = rows(page_b)
    enter(field(n["maxParallelToolCalls"]), "5")
    cross = named("conflictClose", page_b)
    cross.forceActiveFocus(Qt.FocusReason.TabFocusReason)
    key(Qt.Key.Key_Space)
    wait(60)
    check("the note's cross, pressed by the keyboard: the note goes and the first control has the keyboard", (named("conflict", page_b).isVisible(), where()), (False, ("maxParallelToolCalls", "AgentSettingNumber")))
    scene(stand_b, "choosing")
    b.away()

    print("Settings' search")
    scene(stand_a, "page")

    def found(words_):
        page_a.setProperty("find", words_)
        wait(60)
        web = [w for w in b.all_named("web", page_a) if w.isVisible()]
        return ([h.property("text") for h in inside(page_a, "Head") if h.isVisible()], list(rows(page_a)), [w.property("text") for w in web] == [WEB], page_a.property("shown"))

    check("subagent: the two sections with it in their heading, whole", found("subagent"),
          (["Subagents", "Subagent models"], ["maxDepth", "maxActiveSubagents", "defaultModel", "enabled", "allowedModels"], False, True))
    check("a heading keeps its room over the first one found", [round(h.height()) for h in inside(page_a, "Head") if h.isVisible()], [51, 51])
    check("time: three settings, each under its heading", found("time"),
          (["Agent loop", "Subagents", "Commands"], ["maxParallelToolCalls", "maxActiveSubagents", "timeoutMs"], False, True))
    b.grab().save(str(BUILD / "settings-find.png"))
    check("kept per: one setting", found("kept per"), (["Commands"], ["maxOutputBytes"], False, True))
    check("capitals and spaces around the words don't matter", found("  Kept PER "), (["Commands"], ["maxOutputBytes"], False, True))
    check("web: the Web section's line", found("web"), (["Web"], [], True, True))
    check("deepseek: the line's own words find it", found("deepseek"), (["Web"], [], True, True))
    check("nothing here has the words: nothing shows, and the page says so", (found("temperature"), round(page_a.height())), (([], [], False, False), 0))
    enter(field(rows(page_a)["timeoutMs"]) if found("time limit")[1] == ["timeoutMs"] else field(rows(page_a)["maxDepth"]), "90")
    check("a setting found by the search works as ever", (last(stand_a), field(rows(page_a)["timeoutMs"]).property("text")), ("save timeoutMs 90000", "90 s"))
    check("no words: the whole page again", (found(""), round(page_a.height())),
          ((["Agent loop", "Subagents", "Subagent models", "Commands", "Web"], KEYS, True, True), 839))
    scene(stand_a, "page", writable=False)
    check("read-only, and found: its note stays over what is found", (found("time limit")[1], named("readOnly", page_a).isVisible()), (["timeoutMs"], True))
    check("read-only, and not found: no note, no room", (found("temperature")[3], named("readOnly", page_a).isVisible(), round(page_a.height())), (False, False, 0))
    scene(stand_a, "page", phase="failed", failure="dsh didn't start")
    check("not read, with words in the search: nothing to show", (page_a.property("shown"), named("failed", page_a).isVisible(), round(page_a.height())), (False, False, 0))
    page_a.setProperty("find", "")
    wait(60)
    check("not read, no words: the note is back", (page_a.property("shown"), named("failed", page_a).isVisible()), (True, True))
    scene(stand_a, "page")
    b.away()

    print("the largest text size")
    tokens = b.win.property("tokens")
    tokens.setProperty("zoom", 1.25)
    scene(stand_a, "page")
    scene(stand_b, "choosing")
    wait(200)
    for name, page in (("704", page_a), ("520", page_b)):
        r = rows(page)
        check(name + ": a field grows with the text", (field(r["timeoutMs"]).width(), field(r["timeoutMs"]).height()), (90.0, 30.0))
        check(name + ": every control still ends at the page's right edge",
              [round(c.mapToItem(page, 0, 0).x() + c.width()) for c in [field(r[k]) for k in KEYS if inside(r[k], "AgentSettingNumber")] + [switch(r["enabled"]), choice(r["defaultModel"])]],
              [round(page.width())] * 7)
        check(name + ": the words keep their room in every row, and nothing is cut", overlaps(page), [])
    check("520 at this size: the model's default goes to Reset's tip", rows(page_b)["defaultModel"].property("tight"), True)
    b.grab().save(str(BUILD / "settings-zoom.png"))
    tokens.setProperty("zoom", 1.0)
    scene(stand_a, "page")
    scene(stand_b, "choosing")
    wait(100)
    check("back at the default size, the page is as it was", (page_a.height(), overlaps(page_a), overlaps(page_b)), (839.0, [], []))


if __name__ == "__main__":
    launch(__file__, "SettingsGallery.qml", body)
