#!/usr/bin/env python3
"""Load the quit prompt in real Qt, answer it as a person would and take its pictures.

    python3 design/src/qt_quit.py             # with no screen: Qt's "offscreen" platform
    python3 design/src/qt_quit.py --display   # on the private display of qt/kit/up.sh, with OpenGL

It opens design/system/QuitGallery.qml with the app's own QML files (qt/qml) and fonts, and fails
if any QML file gives a warning. The gallery puts the prompt over the design's picture of the
screen it opens on.

Pictures (the ones in git are made with --display; qt_bench.py says why):
    design/screens/quit-both.png       the normal case: what stops either way, and what can stay
    design/screens/quit-agent.png      only what can't be left: no "Leave them and quit"
    design/screens/quit-many.png       many rows: four named in each group, then "and N more"
    design/screens/quit-reply.png      Chat, with a reply on its way and the model
    design/screens/quit-last-time.png  rows from last time, after a crash
    design/system/quit.png             every state of the prompt, cut out, with the keyboard's
"""
import re

from qt_bench import DESIGN, launch

SCREENS = {"both": "quit-both", "agent": "quit-agent", "many": "quit-many", "reply": "quit-reply", "lasttime": "quit-last-time"}


def body(b):
    from PySide6.QtCore import Q_ARG, QMetaObject, QPointF, QRect, Qt

    check, named, click, key = b.check, b.named, b.click, b.key
    win = b.win
    prompt = named("prompt")

    # held for the whole run: a wrapper Python lets go of may take the item with it
    held = {"content": prompt.property("contentItem"), "background": prompt.property("background")}

    def content():
        return held["content"]

    def part(name):
        return named(name, content())

    def shown(name):
        return part(name).isVisible()

    def lead():
        return re.sub(r"<[^>]+>", "", part("lead").property("text")) if shown("lead") else ""

    def buttons():
        return [part(n).property("text") for n in ("cancel", "leave", "stop") if shown(n)]

    def texts(under):
        out = []

        def walk(i):
            if i.inherits("QQuickText") and i.isVisible() and i.property("text"):
                out.append(i.property("text"))
            for c in i.childItems():
                walk(c)

        walk(under)
        return out

    def answers():
        return list(win.property("answers").toVariant() or [])

    def show(scene):
        b.away()
        win.setProperty("answers", [])
        QMetaObject.invokeMethod(win, "openScene", Q_ARG("QVariant", scene))
        b.wait(250)
        if b.display:
            check(f"{scene}: Cancel has the keyboard, with its ring", (part("cancel").property("activeFocus"), part("cancel").property("visualFocus")), (True, True))

    def crop(what):
        """The prompt and 16 px around it."""
        image = b.grab()
        k = image.devicePixelRatio()
        item = held["background"]
        at = item.mapToScene(QPointF(0, 0))
        m = 16
        b.crops.append((what, image.copy(QRect(round((at.x() - m) * k), round((at.y() - m) * k),
                                               round((item.width() + 2 * m) * k), round((item.height() + 2 * m) * k)))))

    z = b.theme("zoom")

    # ---- the normal case
    print("the normal case")
    show("both")
    check("it is 460 px wide", prompt.property("width"), 460.0 * z)
    check("both groups have their label", (shown("stopsLabel"), shown("keepsLabel")), (True, True))
    check("with two groups there is no first sentence", lead(), "")
    check("three choices", buttons(), ["Cancel", "Leave them and quit", "Stop them and quit"])
    words = texts(part("stopsWell"))
    check("what stops: the task, two processes, the servers",
          [w for w in words if w in ("Add try_take_n to the bucket", "npm run dev --prefix site", "2 MCP servers", "github · fetch")],
          ["Add try_take_n to the bucket", "npm run dev --prefix site", "2 MCP servers", "github · fetch"])
    check("a process names its address and time", [w for w in words if w in ("localhost:5173", "12m 04s")], ["localhost:5173", "12m 04s"])
    check("what can stay: the model and a tool", [w for w in texts(part("keepsWell")) if w in ("Qwen4 35B Unbound", "OpenCode")], ["Qwen4 35B Unbound", "OpenCode"])
    check("in the quit prompt an address is not a link", [p.property("link") for p in b.inside(part("stopsWell"), "Place")], [False])
    b.save(b.grab(), "../screens/" + SCREENS["both"])
    crop("Both groups: three choices; Cancel has the keyboard")
    if b.display:
        check("Cancel has the keyboard", part("cancel").property("activeFocus"), True)
    key(Qt.Key.Key_Return)
    check("Enter on Cancel answers cancel and closes", (answers(), prompt.property("visible")), (["cancel"], False))
    show("both")
    key(Qt.Key.Key_Escape)
    check("Esc answers cancel", (answers(), prompt.property("visible")), (["cancel"], False))
    show("both")
    click(part("cancel"))
    check("Cancel answers once", answers(), ["cancel"])
    show("both")
    click(part("leave"))
    check("Leave answers leave", (answers(), prompt.property("visible")), (["leave"], False))
    show("both")
    click(part("stop"))
    check("Stop answers stop", (answers(), prompt.property("visible")), (["stop"], False))
    show("both")
    xs = [i for i in b.inside(content(), "IconButton") if i.isVisible()]
    click(xs[0])
    check("the cross answers cancel", answers(), ["cancel"])
    show("both")
    if b.display:
        key(Qt.Key.Key_Tab)
        check("Tab goes to Leave", part("leave").property("activeFocus"), True)
        key(Qt.Key.Key_Return)
        check("Enter there leaves", answers(), ["leave"])

    # ---- only what can't be left
    print("only what can't be left")
    show("agent")
    check("no Leave: it would do what Stop does", buttons(), ["Cancel", "Stop them and quit"])
    check("one group: no labels", (shown("stopsLabel"), shown("keepsLabel"), shown("keepsWell")), (False, False, False))
    check("the engine's sentence", lead(), "2 processes are running; quitting stops them.")
    b.save(b.grab(), "../screens/" + SCREENS["agent"])
    crop("Only what can't be left: two choices")
    click(part("stop"))
    check("Stop answers stop", answers(), ["stop"])

    # ---- many rows
    print("many rows")
    show("many")
    words = texts(part("stopsWell"))
    check("four processes named, then how many more", [w for w in words if w.startswith("and ")], ["and 3 more"])
    check("six programs: four named, then how many more", [w for w in texts(part("keepsWell")) if w.startswith("and ")], ["and 2 more"])
    check("three servers in one row", [w for w in words if "MCP" in w], ["3 MCP servers"])
    check("it fits the window, without scrolling", (named("prompt").property("height") <= win.height() - 64, part("stopsWell").isVisible()), (True, True))
    b.save(b.grab(), "../screens/" + SCREENS["many"])
    crop("Many rows: four named in each group")
    small = win.height()
    win.setHeight(520)
    b.wait(200)
    flick = [f for f in b.inside(content(), "QQuickFlickable")][0]
    check("in a 520 px window the list scrolls inside the prompt",
          (flick.property("interactive"), prompt.property("height") <= 520 - 64 + 1), (True, True))
    crop("Many rows in a 520 px window: the rows scroll, the buttons stay")
    win.setHeight(small)
    b.wait(200)
    key(Qt.Key.Key_Escape)

    # ---- a reply on its way
    print("a reply on its way")
    show("reply")
    check("Chat: the reply stops, the model can stay", [w for w in texts(part("stopsWell")) if w.startswith("Reply") or w.startswith("being")],
          ["Reply in “Pomodoro timer for deep work”", "being written · what has come so far is kept"])
    check("its buttons", buttons(), ["Cancel", "Leave it and quit", "Stop them and quit"])
    b.save(b.grab(), "../screens/" + SCREENS["reply"])
    crop("A reply on its way, and the model")
    key(Qt.Key.Key_Escape)

    # ---- from last time
    print("from last time")
    show("lasttime")
    tags = [t.property("text") for t in b.inside(part("stopsWell"), "Tag") if t.isVisible()]
    check("two rows say they are from last time", tags, ["From last time", "From last time"])
    check("they stop either way", (shown("stopsLabel"), buttons()), (True, ["Cancel", "Leave it and quit", "Stop them and quit"]))
    b.save(b.grab(), "../screens/" + SCREENS["lasttime"])
    crop("Rows from last time stop with the rest")
    key(Qt.Key.Key_Escape)

    # ---- each group alone, one thing, the foundation's input
    print("the other states")
    show("replyonly")
    check("a reply alone", (lead(), buttons()), ("A reply is on its way: quitting stops it and keeps what has come so far.", ["Cancel", "Stop it and quit"]))
    crop("A reply alone")
    key(Qt.Key.Key_Escape)
    show("keepsonly")
    check("what can stay, alone", (lead(), buttons()), ("2 programs LLM Panel started are running: stop them, or leave them running?", ["Cancel", "Leave them and quit", "Stop them and quit"]))
    crop("Only what can keep running")
    key(Qt.Key.Key_Escape)
    show("one")
    check("one process", (lead(), buttons()), ("1 process is running; quitting stops it.", ["Cancel", "Stop it and quit"]))
    crop("One process")
    key(Qt.Key.Key_Escape)
    show("plain")
    check("the foundation's {items, generating} still works", ([w for w in texts(part("keepsWell")) if "—" in w or "Local" in w], buttons()),
          (["Local model (Qwen4 35B Unbound)", "OpenCode — fieldnotes"], ["Cancel", "Leave them and quit", "Stop them and quit"]))
    crop("Names only (the foundation's Backend.running())")
    key(Qt.Key.Key_Escape)
    show("nothing")
    check("nothing left by the time it opens", (lead(), buttons()), ("Nothing is running any more.", ["Cancel", "Quit"]))
    click(part("stop"))
    check("Quit answers stop", answers(), ["stop"])

    b.stack("quit")


if __name__ == "__main__":
    launch(__file__, "QuitGallery.qml", body)
