#!/usr/bin/env python3
"""Load the QML kit in real Qt, with no screen, check it and take its picture.

    python3 design/src/qt_gallery.py          # design/system/gallery.png and gallery@2x.png

It opens design/system/Gallery.qml on Qt's "offscreen" platform (no window appears
anywhere), with the app's own QML files (qt/qml) and fonts, and fails if any QML file gives a warning.
Then it does what a picture can't show: it moves a pointer onto a button, presses it,
gives it the keyboard, flips a switch, and compares what the controls report with
the tokens. Needs PySide6 (Qt 6.7 or later).
"""
import os
import pathlib
import shutil
import subprocess
import sys

DESIGN = pathlib.Path(__file__).resolve().parent.parent
REPO = DESIGN.parent
QML = REPO / "qt" / "qml"
STANDIN = DESIGN / "system" / "standin"
FONTS = [REPO / "assets" / "Inter-Regular.ttf", REPO / "assets" / "Inter-SemiBold.ttf",
         REPO / "assets" / "AdwaitaMono-Regular.ttf"]


def module() -> pathlib.Path:
    """The app's QML files as a module that Qt can import outside the app.

    The app compiles qt/qml into its binary; here the same files are linked into
    design/.build/qml/LlmPanel beside a qmldir written from them, with design/system/standin's
    stand-ins for the types the binary registers itself.
    """
    root = DESIGN / ".build" / "qml"
    mod = root / "LlmPanel"
    shutil.rmtree(mod, ignore_errors=True)
    mod.mkdir(parents=True)
    lines = ["module LlmPanel"]
    for f in sorted(QML.glob("*.qml")):
        (mod / f.name).symlink_to(f)
        single = f.read_text().lstrip().startswith("pragma Singleton")
        lines.append(f"{'singleton ' if single else ''}{f.stem} 1.0 {f.name}")
    # stand-ins for what only the app's binary registers (its MessageModel, its Backend singleton),
    # so the kit's wired pieces load here too: design/system/standin, never one qt/qml has itself
    for f in sorted(STANDIN.glob("*.qml")):
        if (mod / f.name).exists():
            continue
        (mod / f.name).symlink_to(f)
        single = f.read_text().lstrip().startswith("pragma Singleton")
        lines.append(f"{'singleton ' if single else ''}{f.stem} 1.0 {f.name}")
    (mod / "qmldir").write_text("\n".join(lines) + "\n")
    return root


def run(scale: int) -> int:
    from PySide6.QtCore import QPoint, QTimer, Qt, QUrl, qInstallMessageHandler
    from PySide6.QtGui import QFontDatabase, QGuiApplication
    from PySide6.QtQml import QQmlApplicationEngine
    from PySide6.QtQuick import QQuickItem
    from PySide6.QtTest import QTest

    said = []
    qInstallMessageHandler(lambda kind, ctx, text: said.append(text))
    app = QGuiApplication(sys.argv[:1])
    for font in FONTS:
        if QFontDatabase.addApplicationFont(str(font)) < 0:
            print(f"couldn't load {font}")
            return 1
    engine = QQmlApplicationEngine()
    engine.addImportPath(str(module()))
    engine.load(QUrl.fromLocalFile(str(DESIGN / "system" / "Gallery.qml")))
    if not engine.rootObjects():
        print("Gallery.qml didn't load:\n  " + "\n  ".join(said))
        return 1
    win = engine.rootObjects()[0]
    failed = []

    def theme(name):
        return win.property("tokens").property(name)

    def check(what, got, want):
        ok = got == want
        print(f"  {'ok  ' if ok else 'FAIL'} {what}" + ("" if ok else f": got {got}, expected {want}"))
        if not ok:
            failed.append(what)

    def name_of(colour):
        return colour.name(colour.NameFormat.HexArgb)

    def centre(item):
        p = item.mapToScene(item.boundingRect().center())
        return QPoint(round(p.x()), round(p.y()))

    def finish():
        win.requestActivate()
        app.processEvents()
        out = DESIGN / "system" / ("gallery.png" if scale == 1 else f"gallery@{scale}x.png")
        focused = win.findChild(QQuickItem, "focused")
        focused.forceActiveFocus(Qt.FocusReason.MouseFocusReason)
        app.processEvents()
        image = win.grabWindow()
        image.save(str(out))
        print(f"{out.relative_to(DESIGN)}  {image.width()}x{image.height()}  "
              f"window active: {win.isActive()}")
        if scale == 1:
            probe = win.findChild(QQuickItem, "probe")
            at = centre(probe)
            check("button at rest", name_of(probe.property("fill")), name_of(theme("bg3")))
            QTest.mouseMove(win, at)
            app.processEvents()
            check("button under the pointer: hovered", probe.property("hovered"), True)
            check("button under the pointer: fill is bg4", name_of(probe.property("fill")), name_of(theme("bg4")))
            check("button under the pointer: outline is lineHover", name_of(probe.property("edge")), name_of(theme("lineHover")))
            QTest.mousePress(win, Qt.MouseButton.LeftButton, Qt.KeyboardModifier.NoModifier, at)
            app.processEvents()
            check("button pressed: fill is bg5", name_of(probe.property("fill")), name_of(theme("bg5")))
            QTest.mouseRelease(win, Qt.MouseButton.LeftButton, Qt.KeyboardModifier.NoModifier, at)
            QTest.mouseMove(win, QPoint(2, win.height() - 2))
            app.processEvents()
            check("button left alone again", name_of(probe.property("fill")), name_of(theme("bg3")))
            # the keyboard arrives as a user's would: Tab away, Shift+Tab back
            probe.forceActiveFocus()
            QTest.keyClick(win, Qt.Key.Key_Tab)
            QTest.keyClick(win, Qt.Key.Key_Backtab, Qt.KeyboardModifier.ShiftModifier)
            app.processEvents()
            if win.isActive():
                check("button with the keyboard: visualFocus", probe.property("visualFocus"), True)
                check("button with the keyboard: outline is accent", name_of(probe.property("edge")), name_of(theme("accent")))
            else:
                print("  skip keyboard focus: this platform didn't make the window active")
            toggle = win.findChild(QQuickItem, "toggle")
            was = toggle.property("checked")
            QTest.mouseClick(win, Qt.MouseButton.LeftButton, Qt.KeyboardModifier.NoModifier, centre(toggle))
            app.processEvents()
            check("a click flips the switch", toggle.property("checked"), not was)
            check("font: Inter", QFontDatabase.hasFamily(theme("fontFamily")), True)
            check("font: Adwaita Mono", QFontDatabase.hasFamily(theme("monoFamily")), True)
        warnings = [t for t in said if t.strip()]
        if warnings:
            print("Qt said:\n  " + "\n  ".join(warnings))
            failed.append("warnings")
        app.exit(1 if failed else 0)

    QTimer.singleShot(500, finish)
    return app.exec()


def main():
    if len(sys.argv) > 1:
        sys.exit(run(int(sys.argv[1])))
    for scale in (1, 2):
        env = dict(os.environ, QT_QPA_PLATFORM="offscreen", QT_QUICK_CONTROLS_STYLE="Basic",
                   QT_SCALE_FACTOR=str(scale), QT_ENABLE_HIGHDPI_SCALING="1")
        env.pop("DISPLAY", None)
        env.pop("WAYLAND_DISPLAY", None)
        code = subprocess.run([sys.executable, __file__, str(scale)], env=env).returncode
        if code:
            sys.exit(code)


if __name__ == "__main__":
    main()
