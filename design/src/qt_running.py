#!/usr/bin/env python3
"""Load the Running list's QML in real Qt, press its buttons and take its pictures.

    python3 design/src/qt_running.py             # with no screen: Qt's "offscreen" platform
    python3 design/src/qt_running.py --display   # on the private display of qt/kit/up.sh, with OpenGL

It opens design/system/RunningGallery.qml with the app's own QML files (qt/qml) and fonts,
and fails if any QML file gives a warning. The lists read design/system/RunningStandIn.qml, the stand-in
for the engine's list of processes, so a press on Stop does what the engine would.

Pictures, in design/system/:
    running.png          every piece, at rest
    running-states.png   what a still picture can't show, top to bottom: the pointer on Stop, on an
                         address (with its tip), on a command that didn't fit (the tip has all of
                         it), on the time; the keyboard on an address and on Stop; a row stopping
    running-quit.png     the quit prompt with two running, and the one that names four of seven

With no screen Qt draws with its software renderer, which doesn't clip an icon (QtQuick.Shapes)
to a list's edge: the icons of a row scrolled out of a list show through. --display draws as the
app does (OpenGL, in software, inside the kit's GPU wall: design/qt/README.md says how to start
the display). The pictures in git are made with --display. Needs PySide6 (Qt 6.9 or later).
"""
import os
import pathlib
import re
import subprocess
import sys
import time
import traceback

from qt_gallery import DESIGN, FONTS, module

REPO = DESIGN.parent


def run(display: bool) -> int:
    from PySide6.QtCore import QObject, QPoint, QPointF, QRect, QTimer, Qt, QUrl, qInstallMessageHandler
    from PySide6.QtGui import QColor, QFont, QFontDatabase, QGuiApplication, QImage, QPainter, QSurfaceFormat
    from PySide6.QtQml import QQmlApplicationEngine
    from PySide6.QtQuick import QQuickItem, QQuickWindow
    from PySide6.QtTest import QTest

    said = []
    qInstallMessageHandler(lambda kind, ctx, text: said.append(text))
    # eight bits a channel: on the display the window has no decorations and asks for no depth, and
    # Mesa then gives it a 16-bit surface, which shifts every colour a little (as qt_bench.py)
    depth = QSurfaceFormat.defaultFormat()
    for channel in (depth.setRedBufferSize, depth.setGreenBufferSize, depth.setBlueBufferSize, depth.setAlphaBufferSize):
        channel(8)
    QSurfaceFormat.setDefaultFormat(depth)
    app = QGuiApplication(sys.argv[:1])
    for font in FONTS:
        if QFontDatabase.addApplicationFont(str(font)) < 0:
            print(f"couldn't load {font}")
            return 1
    # text as the app sets it up (qt/cpp/app.cpp): the system's own rendering, in greyscale
    font = QFont("Inter")
    font.setPixelSize(13)
    font.setStyleStrategy(QFont.StyleStrategy.PreferAntialias | QFont.StyleStrategy.NoSubpixelAntialias)
    app.setFont(font)
    QQuickWindow.setTextRenderType(QQuickWindow.TextRenderType.NativeTextRendering)
    engine = QQmlApplicationEngine()
    engine.addImportPath(str(module()))
    engine.load(QUrl.fromLocalFile(str(DESIGN / "system" / "RunningGallery.qml")))
    if not engine.rootObjects():
        print("RunningGallery.qml didn't load:\n  " + "\n  ".join(said))
        return 1
    win = engine.rootObjects()[0]
    failed = []
    crops = []

    def theme(name):
        return win.property("tokens").property(name)

    def check(what, got, want):
        ok = got == want
        print(f"  {'ok  ' if ok else 'FAIL'} {what}" + ("" if ok else f": got {got!r}, expected {want!r}"))
        if not ok:
            failed.append(what)

    def colour(c):
        return c.name(c.NameFormat.HexArgb)

    def named(name):
        found = win.findChild(QObject, name)
        if found is None:
            raise SystemExit(f"nothing is named {name}")
        return found

    def kind(item):
        return re.sub(r"(_QMLTYPE_\d+)?(_QML_\d+)?$", "", item.metaObject().className())

    def inside(item, type_name):
        """Every item of a QML type under `item`, in drawing order."""
        out = []

        def walk(i):
            for c in i.childItems():
                if kind(c) == type_name:
                    out.append(c)
                walk(c)

        walk(item)
        return out

    def rows(item):
        return {r.property("key"): r for r in inside(item, "RunningRow")}

    def middle(item, dx=0.5, dy=0.5):
        p = item.mapToScene(QPointF(item.width() * dx, item.height() * dy))
        return QPoint(round(p.x()), round(p.y()))

    def move(item, dx=0.5, dy=0.5):
        QTest.mouseMove(win, middle(item, dx, dy))
        app.processEvents()

    def click(item):
        at = middle(item)
        QTest.mouseMove(win, at)
        QTest.mouseClick(win, Qt.MouseButton.LeftButton, Qt.KeyboardModifier.NoModifier, at)
        app.processEvents()

    def away():
        QTest.mouseMove(win, QPoint(win.width() - 3, 60))
        app.processEvents()

    def wait(ms):
        QTest.qWait(ms)
        app.processEvents()

    def grab():
        """The window's picture, the same in every run: spinners held at one angle, colours settled."""
        for spinner in inside(win.contentItem(), "Spinner"):
            spinner.setProperty("running", False)
            for ring in spinner.childItems():
                ring.setProperty("rotation", 40)
        wait(150)
        return win.grabWindow()

    def save(image, name):
        out = DESIGN / "system" / f"{name}.png"
        image.save(str(out))
        print(f"{out.relative_to(DESIGN)}  {image.width()}x{image.height()}")

    def crop(what, item, below=0):
        """The picture of one item, with `below` px under it (a tip), and what it shows."""
        image = grab()
        k = image.devicePixelRatio()
        at = item.mapToScene(QPointF(0, 0))
        crops.append((what, image.copy(QRect(round(at.x() * k), round(at.y() * k), round(item.width() * k),
                                             round((item.height() + below) * k)))))

    def stack(pieces, name):
        """The crops under one another, each under a line that says what it shows."""
        k = pieces[0][1].devicePixelRatio()
        gap, line = round(14 * k), round(20 * k)
        width = max(i.width() for _, i in pieces) + 2 * gap
        height = sum(i.height() + line for _, i in pieces) + gap * (len(pieces) + 1)
        sheet = QImage(width, height, QImage.Format.Format_RGB32)
        sheet.fill(QColor(colour(theme("bg0"))))
        p = QPainter(sheet)
        words = QFont(theme("monoFamily"))
        words.setPixelSize(round(theme("monoSizeCaps") * k))
        words.setCapitalization(QFont.Capitalization.AllUppercase)
        words.setLetterSpacing(QFont.SpacingType.AbsoluteSpacing, theme("capsTracking") * k)
        words.setStyleStrategy(QFont.StyleStrategy.PreferAntialias | QFont.StyleStrategy.NoSubpixelAntialias)
        p.setFont(words)
        p.setPen(QColor(colour(theme("textMuted"))))
        y = gap
        for what, i in pieces:
            p.drawText(QRect(gap, y, width - 2 * gap, line - round(6 * k)), int(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter), what)
            i.setDevicePixelRatio(1)
            p.drawImage(gap, y + line, i)
            y += i.height() + line + gap
        p.end()
        save(sheet, name)

    def counts(watch):
        return {k: watch.property(k) for k in ("running", "stopping", "ended", "failed", "leftover")}

    def says(row):
        """What a row's small words say, left to right, the time last."""
        return [t.property("text") for t in inside(row, "Meta") if t.isVisible()]

    def finish():
        win.requestActivate()
        for _ in range(40):
            app.processEvents()
            if win.isExposed() and (win.isActive() or not display):
                break
            QTest.qWait(50)
        api = win.rendererInterface().graphicsApi().name
        print(f"drawn by: {api}; window active: {win.isActive()}")
        wait(300)
        save(grab(), "running")

        code, crash = named("codePane"), named("crashPane")
        code_watch, crash_watch, two_watch, many_watch = (named(n) for n in ("codeWatch", "crashWatch", "twoWatch", "manyWatch"))

        print("how a length of time is written")
        check("the clock, with the engine's own examples (42s, 3m 05s, 2h 07m, 3d 04h)", list(win.property("spans").toVariant()),
              ["0s", "8s", "42s", "59s", "1m 00s", "3m 05s", "12m 04s", "59m 59s", "1h 00m", "2h 03m", "2h 07m", "23h 59m", "1d 00h", "3d 04h"])
        check("started today", win.property("startedToday"), "15:34")
        check("started on another day", win.property("startedBefore"), "20 Dec, 15:46")

        print("what the lists count")
        check("the Code screen's rows", counts(code_watch), {"running": 5, "stopping": 1, "ended": 1, "failed": 0, "leftover": 0})
        check("after a crash", counts(crash_watch), {"running": 3, "stopping": 0, "ended": 1, "failed": 1, "leftover": 2})
        check("one failed, nothing running", counts(named("onlyFailedWatch")),
              {"running": 0, "stopping": 0, "ended": 1, "failed": 1, "leftover": 0})
        check("one ended with no exit code known: ended, not failed", counts(named("unknownWatch")),
              {"running": 0, "stopping": 0, "ended": 1, "failed": 0, "leftover": 0})
        check("the quit prompt names four of seven", len(many_watch.property("firstAlive").toVariant()), 4)

        print("sizes")
        code_rows = rows(code)
        site = code_rows["p6"]
        stop = inside(site, "RunningStop")[0]
        check("a row is 44 px", site.height(), 44.0 * theme("zoom"))
        check("Stop is 22 px", stop.height(), float(theme("controlSm")))
        check("the popover is 440 px", named("twoPop").property("width"), 440.0 * theme("zoom"))
        many_list = inside(named("manyPop").property("contentItem"), "RunningList")[0]
        check("seven rows: six show", (many_list.height(), many_list.property("contentHeight")), (264.0, 308.0))
        long_row = code_rows["p5"]
        name = [t for t in inside(long_row, "QQuickText") if t.property("text") == long_row.property("label")][0]
        check("a long command is cut in its middle", name.property("truncated"), True)

        print("what a row says")
        every_row = rows(win.contentItem())
        check("a command, with its project folder's name", says(code_rows["p1"]), ["background · fieldnotes", "2h 03m"])
        check("a terminal", says(code_rows["p2"]), ["terminal · tollbooth", "41m 12s"])
        check("it ended well: its code, and how long it ran", (says(code_rows["p4"]), code_rows["p4"].property("bad")), (["exited 0", "background · tollbooth", "38s"], False))
        check("a folder written with a slash at its end, stopped by you", says(every_row["s1"]), ["stopped", "background · tollbooth", "25m 40s"])
        check("a Windows folder, never started", (says(every_row["s2"]), every_row["s2"].property("bad")), (["failed", "background · tollbooth", "0s"], True))
        unknown = every_row["s6"]
        check("no exit code known: exited, with no number, and not in red",
              (says(unknown), unknown.property("bad"), colour([t for t in inside(unknown, "Meta") if t.property("text") == "exited"][0].property("color"))),
              (["exited", "process · tollbooth", "11m 40s"], False, colour(theme("textMuted"))))
        unknown.setProperty("exitCode", None)
        wait(30)
        check("the same with no exit code given at all", (says(unknown), unknown.property("bad")), (["exited", "process · tollbooth", "11m 40s"], False))
        unknown.setProperty("exitCode", 3)
        wait(30)
        check("and with one: its number, in red", (says(unknown), unknown.property("bad")), (["exited 3", "process · tollbooth", "11m 40s"], True))
        unknown.setProperty("exitCode", -1)
        unknown.setProperty("project", "")
        wait(30)
        check("no project: the kind alone", says(unknown), ["exited", "process", "11m 40s"])
        unknown.setProperty("project", "/home/you/code/tollbooth")
        wait(30)

        print("addresses")
        places = {p.property("address"): p for p in inside(win.contentItem(), "Place")}
        check("an address opens as http", places["localhost:5173"].property("url"), "http://localhost:5173")
        check("every interface opens as localhost", places["0.0.0.0:6006"].property("url"), "http://localhost:6006")
        every = inside(win.contentItem(), "Place")
        check("a written-out address keeps its path, and is written short",
              [p.property("address") for p in every if p.property("url") == "http://localhost:6007/"], ["localhost:6007"])
        socket = [p for p in every if p.property("address") == "ws://localhost:1234"][0]
        win.setProperty("opened", "nothing asked")
        click(socket)
        check("an address that is no web page is no link, and a click asks for nothing",
              (socket.property("link"), socket.property("url"), win.property("opened")), (False, "", "nothing asked"))
        away()
        quit_rows = inside(named("quit").property("contentItem"), "Place")
        check("the quit prompt's address is not a link", [p.property("link") for p in quit_rows], [False])

        print("the pointer")
        check("Stop at rest", (colour(stop.property("fill")), colour(stop.property("square"))),
              (colour(theme("bg3")), colour(theme("textDim"))))
        move(stop)
        check("Stop under the pointer: its square is red",
              (stop.property("hovered"), colour(stop.property("fill")), colour(stop.property("edge")), colour(stop.property("square"))),
              (True, colour(theme("bg4")), colour(theme("lineHover")), colour(theme("bad"))))
        crop("The pointer on Stop: its square turns red", site)
        link = inside(site, "Place")[0]
        move(link)
        wait(800)
        check("the address under the pointer", (link.property("hovered"), colour(link.property("ink"))), (True, colour(theme("accentHover"))))
        crop("On an address: underlined, and the tip says what a click does", site, 36)
        move(name, 0.3)
        wait(800)
        crop("On a command that didn't fit: the tip has all of it", long_row, 36)
        times = [t for t in inside(site, "Meta") if re.fullmatch(r"\d+[smhd]( \d\d[smh])?", t.property("text"))]
        move(times[0])
        wait(800)
        crop("On the time: when it started", site, 36)
        away()

        click(inside(code_rows["p1"], "Place")[0])
        check("a click on an address asks for its page", win.property("opened"), "http://localhost:3000")
        click(stop)
        check("a click on Stop: stopping, and Stop can't be pressed again", (site.property("status"), stop.property("enabled")), ("stopping", False))
        check("it still counts as running", counts(code_watch)["running"] + counts(code_watch)["stopping"], 6)
        away()
        wait(100)
        crops_stopping = len(crops)
        crop("After a click on Stop: stopping, and Stop can't be pressed again", site)
        wait(1500)
        check("then it leaves the list", ("p6" in rows(code), counts(code_watch)), (False, {"running": 4, "stopping": 1, "ended": 1, "failed": 0, "leftover": 0}))
        cross = [b for b in inside(code_rows["p4"], "IconButton") if b.isVisible()][0]
        click(cross)
        wait(50)
        check("the cross takes an ended row off the list", ("p4" in rows(code), counts(code_watch)["ended"]), (False, 0))

        note = [t.property("text") for t in inside(crash, "QQuickText") if "shut down cleanly" in t.property("text")]
        check("after a crash the note is the engine's sentence",
              note, ["LLM Panel didn't shut down cleanly last time, so 2 processes it had started are still running."])
        crash_buttons = {b.property("text"): b for b in inside(crash, "PushButton") if b.isVisible()}
        click(crash_buttons["Clear ended"])
        wait(50)
        check("Clear ended", counts(crash_watch), {"running": 3, "stopping": 0, "ended": 0, "failed": 0, "leftover": 2})
        click(crash_buttons["Stop them"])
        wait(50)
        check("Stop them stops what was left from last time", counts(crash_watch), {"running": 1, "stopping": 2, "ended": 0, "failed": 0, "leftover": 2})
        wait(1500)
        check("and the note goes with them", (counts(crash_watch)["leftover"], "Stop them" in {b.property("text") for b in inside(crash, "PushButton") if b.isVisible()}), (0, False))

        print("the keyboard")
        tests = rows(code)["p7"]
        tests_stop = inside(tests, "RunningStop")[0]
        zsh_stop = inside(rows(code)["p2"], "RunningStop")[0]
        if win.isActive():
            fieldnotes = inside(rows(code)["p1"], "Place")[0]
            fieldnotes.forceActiveFocus(Qt.FocusReason.TabFocusReason)
            app.processEvents()
            check("Tab reaches an address", fieldnotes.property("visualFocus"), True)
            crop("The keyboard on an address", rows(code)["p1"])
            QTest.keyClick(win, Qt.Key.Key_Tab)
            app.processEvents()
            first_stop = inside(rows(code)["p1"], "RunningStop")[0]
            check("then that row's Stop", (first_stop.property("visualFocus"), colour(first_stop.property("edge"))), (True, colour(theme("accent"))))
            crop("The keyboard on Stop", rows(code)["p1"])
            QTest.keyClick(win, Qt.Key.Key_Tab)
            app.processEvents()
            check("then the next row's", zsh_stop.property("visualFocus"), True)
            QTest.keyClick(win, Qt.Key.Key_Space)
            app.processEvents()
            check("Space presses Stop", rows(code)["p2"].property("status"), "stopping")
            tests_stop.forceActiveFocus(Qt.FocusReason.TabFocusReason)
            QTest.keyClick(win, Qt.Key.Key_Return)
            app.processEvents()
            check("Enter presses Stop", tests.property("status"), "stopping")
            win.setProperty("opened", "")
            fieldnotes.forceActiveFocus(Qt.FocusReason.TabFocusReason)
            QTest.keyClick(win, Qt.Key.Key_Return)
            app.processEvents()
            check("Enter opens an address", win.property("opened"), "http://localhost:3000")
        else:
            print("  skip: this platform didn't make the window active")
        crops.insert(len(crops), crops.pop(crops_stopping))
        stack(crops, "running-states")

        print("the quit prompt")
        quit_shots = []

        def dialog(what, popup):
            """The picture of an open prompt, with some of the dimmed window around it."""
            box, image, m = popup.property("background"), grab(), 28
            k = image.devicePixelRatio()
            at = box.mapToScene(QPointF(0, 0))
            quit_shots.append((what, image.copy(QRect(round((at.x() - m) * k), round((at.y() - m) * k),
                                                      round((box.width() + 2 * m) * k), round((box.height() + 2 * m) * k)))))

        def buttons(popup):
            return {b.property("text"): b for b in inside(popup.property("contentItem"), "PushButton")}

        def sentence(popup):
            """The prompt's line about what runs, without its markup."""
            lines = [re.sub(r"<[^>]+>", "", t.property("text")) for t in inside(popup.property("contentItem"), "QQuickText")]
            return [line for line in lines if "quitting stops" in line and "running" in line]

        quit_two = named("quit")
        quit_two.open()
        wait(300)
        check("it says how many, in the engine's words", sentence(quit_two), ["2 processes are running; quitting stops them."])
        check("it says what the button does", sorted(buttons(quit_two)), ["Keep running", "Quit and stop them"])
        check("it is 460 px wide", quit_two.property("width"), 460.0 * theme("zoom"))
        dialog("Two running", quit_two)
        if win.isActive():
            check("Keep running has the keyboard", buttons(quit_two)["Keep running"].property("activeFocus"), True)
            QTest.keyClick(win, Qt.Key.Key_Return)
            wait(250)
            check("Enter keeps everything running", (quit_two.property("visible"), counts(two_watch)["running"]), (False, 2))
            quit_two.open()
            wait(250)
            QTest.keyClick(win, Qt.Key.Key_Escape)
            wait(250)
            check("so does Esc", quit_two.property("visible"), False)
        else:
            quit_two.close()
            wait(250)
        quit_many = named("quitMany")
        quit_many.open()
        wait(300)
        dialog("Seven running in the middle of a task: four are named", quit_many)
        click(buttons(quit_many)["Quit and stop them"])
        wait(250)
        check("the red button asks to quit", (win.property("quits"), quit_many.property("visible")), (1, False))
        stack(quit_shots, "running-quit")

        print("the status bar's item and its popover")
        two_pop, two_chip = named("twoPop"), inside(named("twoBar"), "RunningChip")[0]
        check("the item shows while two run", (two_chip.isVisible(), two_chip.property("open")), (True, True))
        bar = named("twoBar")
        gap = bar.mapToScene(QPointF(0, 0)).y() - (two_pop.property("background").mapToScene(QPointF(0, 0)).y() + two_pop.property("height"))
        check("the popover sits 4 px above the status bar", gap, 4.0 * theme("zoom"))
        stop_all = [b for b in inside(two_pop.property("contentItem"), "RunningStop") if b.property("text") == "Stop all"][0]
        click(stop_all)
        check("Stop all", counts(two_watch), {"running": 0, "stopping": 2, "ended": 0, "failed": 0, "leftover": 0})
        wait(1600)
        check("nothing is left; the popover stays open and its item with it",
              (counts(two_watch), two_pop.property("visible"), two_chip.isVisible()),
              ({"running": 0, "stopping": 0, "ended": 0, "failed": 0, "leftover": 0}, True, True))
        quit_two.open()
        wait(300)
        check("with nothing left the prompt's button says Quit", sorted(buttons(quit_two)), ["Keep running", "Quit"])
        quit_two.close()
        wait(250)
        many_pop, many_chip = named("manyPop"), inside(named("manyBar"), "RunningChip")[0]
        click(many_chip)
        wait(250)
        check("a click on the item closes its popover", many_pop.property("visible"), False)
        click(many_chip)
        wait(250)
        check("and opens it again", many_pop.property("visible"), True)
        away()

        print("the clock")
        live = named("liveWatch")
        before = live.property("now")
        wait(2200)
        # a tick lands with a frame, so two ticks can be a few ms under 2 s apart
        moved, behind = live.property("now") - before, time.time() * 1000 - live.property("now")
        check(f"it ticks while something runs (moved {moved:.0f} ms in 2200 ms, {behind:.0f} ms behind)",
              1500 <= moved <= 3500 and behind < 1500, True)

        warnings = [t for t in said if t.strip()]
        if warnings:
            print("Qt said:\n  " + "\n  ".join(warnings))
            failed.append("warnings")
        print("FAILED: " + ", ".join(failed) if failed else "all passed")
        app.exit(1 if failed else 0)

    def safely():
        try:
            finish()
        except BaseException:
            traceback.print_exc()
            app.exit(1)

    QTimer.singleShot(500, safely)
    return app.exec()


def on_display() -> int:
    """Run it on the private display that qt/kit/up.sh started, inside the kit's GPU wall."""
    test = REPO / "target" / "qt-test"
    session = dict(line.split("=", 1) for line in (test / "session.env").read_text().splitlines() if "=" in line)
    sys.path.insert(0, str(REPO / "qt" / "kit"))
    import nogpu
    env = {"PATH": "/usr/bin:/bin", "HOME": str(test / "home"), "XDG_RUNTIME_DIR": str(test / "run"), "LANG": "C.UTF-8",
           "DBUS_SESSION_BUS_ADDRESS": session["DBUS_SESSION_BUS_ADDRESS"], "WAYLAND_DISPLAY": "lp-qt",
           "QT_QPA_PLATFORM": "wayland", "QT_QUICK_CONTROLS_STYLE": "Basic", "QT_WAYLAND_DISABLE_WINDOWDECORATION": "1",
           **nogpu.env(str(test))}
    return subprocess.run(nogpu.wrap() + [sys.executable, str(pathlib.Path(__file__).resolve()), "run", "display"], env=env).returncode


def main():
    if sys.argv[1:2] == ["run"]:
        sys.exit(run(sys.argv[2:3] == ["display"]))
    if sys.argv[1:2] == ["--display"]:
        sys.exit(on_display())
    env = dict(os.environ, QT_QPA_PLATFORM="offscreen", QT_QUICK_CONTROLS_STYLE="Basic", QT_SCALE_FACTOR="1")
    env.pop("DISPLAY", None)
    env.pop("WAYLAND_DISPLAY", None)
    sys.exit(subprocess.run([sys.executable, __file__, "run"], env=env).returncode)


if __name__ == "__main__":
    main()
