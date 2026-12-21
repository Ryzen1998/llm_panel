"""What a gallery script needs: its gallery loaded in real Qt, its items found and pressed, its pictures taken.

A script gives `launch()` the gallery's file and a function that takes a Bench:

    python3 design/src/qt_settings.py             # with no screen: Qt's "offscreen" platform
    python3 design/src/qt_settings.py --display   # on the private display of qt/kit/up.sh, with OpenGL

The gallery is loaded with the app's own QML files (qt/qml) and fonts, and the run fails if any
QML file gives a warning.

With no screen Qt draws with its software renderer, which doesn't clip an icon (QtQuick.Shapes)
to a list's edge. --display draws as the app does (OpenGL, in software, inside the kit's GPU wall:
design/qt/README.md says how to start the display). The pictures in git are made with --display.
Needs PySide6 (Qt 6.9 or later).
"""
import os
import pathlib
import re
import subprocess
import sys
import traceback

from qt_gallery import DESIGN, FONTS, module

REPO = DESIGN.parent


class Bench:
    """A gallery's window, and what a script does with it."""

    def __init__(self, gallery: str, display: bool):
        from PySide6.QtCore import QUrl, qInstallMessageHandler
        from PySide6.QtGui import QFont, QFontDatabase, QGuiApplication, QSurfaceFormat
        from PySide6.QtQml import QQmlApplicationEngine
        from PySide6.QtQuick import QQuickWindow

        self.display = display
        self.said = []
        self.failed = []
        self.crops = []
        qInstallMessageHandler(lambda kind, ctx, text: self.said.append(text))
        # eight bits a channel: a Wayland window without decorations (see _on_display) asks for no
        # depth, and Mesa then gives it a 16-bit surface, which shifts every colour a little
        depth = QSurfaceFormat.defaultFormat()
        for channel in (depth.setRedBufferSize, depth.setGreenBufferSize, depth.setBlueBufferSize, depth.setAlphaBufferSize):
            channel(8)
        QSurfaceFormat.setDefaultFormat(depth)
        self.app = QGuiApplication(sys.argv[:1])
        for font in FONTS:
            if QFontDatabase.addApplicationFont(str(font)) < 0:
                raise SystemExit(f"couldn't load {font}")
        # text as the app sets it up (qt/cpp/app.cpp): the system's own rendering, in greyscale
        font = QFont("Inter")
        font.setPixelSize(13)
        font.setStyleStrategy(QFont.StyleStrategy.PreferAntialias | QFont.StyleStrategy.NoSubpixelAntialias)
        self.app.setFont(font)
        QQuickWindow.setTextRenderType(QQuickWindow.TextRenderType.NativeTextRendering)
        self.engine = QQmlApplicationEngine()
        self.engine.addImportPath(str(module()))
        self.engine.load(QUrl.fromLocalFile(str(DESIGN / "system" / gallery)))
        if not self.engine.rootObjects():
            raise SystemExit(f"{gallery} didn't load:\n  " + "\n  ".join(self.said))
        self.win = self.engine.rootObjects()[0]

    # ---- what the gallery holds

    def theme(self, name):
        return self.win.property("tokens").property(name)

    def all_named(self, name, under=None):
        """Everything called `name` under `under`: its QObject children, and the items drawn in it (a
        delegate's items are drawn in a list without being its QObject children)."""
        from PySide6.QtCore import QObject
        top = under or self.win
        found = list(top.findChildren(QObject, name))

        def walk(i):
            for c in i.childItems():
                if c.objectName() == name and c not in found:
                    found.append(c)
                walk(c)

        if hasattr(top, "childItems"):
            walk(top)
        elif hasattr(top, "contentItem"):
            walk(top.contentItem())
        return found

    def named(self, name, under=None):
        found = self.all_named(name, under)
        if not found:
            raise SystemExit(f"nothing is named {name}")
        return found[0]

    @staticmethod
    def kind(item):
        return re.sub(r"(_QMLTYPE_\d+)?(_QML_\d+)?$", "", item.metaObject().className())

    def inside(self, item, type_name):
        """Every item of a QML type under `item`, in drawing order."""
        out = []

        def walk(i):
            for c in i.childItems():
                if self.kind(c) == type_name:
                    out.append(c)
                walk(c)

        walk(item)
        return out

    @staticmethod
    def colour(c):
        return c.name(c.NameFormat.HexArgb)

    # ---- checks

    def check(self, what, got, want):
        ok = got == want
        print(f"  {'ok  ' if ok else 'FAIL'} {what}" + ("" if ok else f": got {got!r}, expected {want!r}"))
        if not ok:
            self.failed.append(what)

    # ---- the pointer and the keyboard

    def middle(self, item, dx=0.5, dy=0.5):
        from PySide6.QtCore import QPoint, QPointF
        p = item.mapToScene(QPointF(item.width() * dx, item.height() * dy))
        return QPoint(round(p.x()), round(p.y()))

    def move(self, item, dx=0.5, dy=0.5):
        from PySide6.QtTest import QTest
        QTest.mouseMove(self.win, self.middle(item, dx, dy))
        self.app.processEvents()

    def click(self, item, dx=0.5, dy=0.5):
        from PySide6.QtCore import Qt
        from PySide6.QtTest import QTest
        at = self.middle(item, dx, dy)
        QTest.mouseMove(self.win, at)
        QTest.mouseClick(self.win, Qt.MouseButton.LeftButton, Qt.KeyboardModifier.NoModifier, at)
        self.app.processEvents()

    def away(self):
        """The pointer where nothing is."""
        from PySide6.QtCore import QPoint
        from PySide6.QtTest import QTest
        QTest.mouseMove(self.win, QPoint(self.win.width() - 3, 8))
        self.app.processEvents()

    def key(self, key, modifier=None):
        from PySide6.QtCore import Qt
        from PySide6.QtTest import QTest
        QTest.keyClick(self.win, key, modifier or Qt.KeyboardModifier.NoModifier)
        self.app.processEvents()

    def type(self, text):
        """Types letters, digits, spaces and points as the keyboard would."""
        from PySide6.QtCore import Qt
        for ch in text:
            self.key(Qt.Key(ord(ch.upper())))

    def wait(self, ms):
        from PySide6.QtTest import QTest
        QTest.qWait(ms)
        self.app.processEvents()

    # ---- pictures

    def grab(self):
        """The window's picture, the same in every run: spinners held at one angle, a caret shown, colours settled."""
        def walk(i):
            if self.kind(i) == "Spinner":
                i.setProperty("running", False)
                for ring in i.childItems():
                    ring.setProperty("rotation", 40)
            elif i.property("cursorVisible") is True:
                # its blink starts over, lit
                i.setProperty("cursorVisible", False)
                i.setProperty("cursorVisible", True)
            for c in i.childItems():
                walk(c)

        walk(self.win.contentItem())
        self.wait(150)
        return self.win.grabWindow()

    def save(self, image, name):
        out = DESIGN / "system" / f"{name}.png"
        image.save(str(out))
        print(f"{out.relative_to(DESIGN)}  {image.width()}x{image.height()}")

    def crop(self, what, item, below=0, above=0, left=0, right=0):
        """The picture of one item and of the px around it that are asked for (a tip, a menu), with what it shows."""
        from PySide6.QtCore import QPointF, QRect
        image = self.grab()
        k = image.devicePixelRatio()
        at = item.mapToScene(QPointF(0, 0))
        self.crops.append((what, image.copy(QRect(round((at.x() - left) * k), round((at.y() - above) * k), round((item.width() + left + right) * k),
                                                  round((item.height() + above + below) * k)))))

    def stack(self, name):
        """The crops taken so far under one another, each under a line that says what it shows."""
        from PySide6.QtCore import QRect, Qt
        from PySide6.QtGui import QColor, QFont, QImage, QPainter
        pieces, self.crops = self.crops, []
        k = pieces[0][1].devicePixelRatio()
        gap, line = round(14 * k), round(20 * k)
        width = max(i.width() for _, i in pieces) + 2 * gap
        height = sum(i.height() + line for _, i in pieces) + gap * (len(pieces) + 1)
        sheet = QImage(width, height, QImage.Format.Format_RGB32)
        sheet.fill(QColor(self.colour(self.theme("bg0"))))
        p = QPainter(sheet)
        words = QFont(self.theme("monoFamily"))
        words.setPixelSize(round(self.theme("monoSizeCaps") * k))
        words.setCapitalization(QFont.Capitalization.AllUppercase)
        words.setLetterSpacing(QFont.SpacingType.AbsoluteSpacing, self.theme("capsTracking") * k)
        words.setStyleStrategy(QFont.StyleStrategy.PreferAntialias | QFont.StyleStrategy.NoSubpixelAntialias)
        p.setFont(words)
        p.setPen(QColor(self.colour(self.theme("textMuted"))))
        y = gap
        for what, i in pieces:
            p.drawText(QRect(gap, y, width - 2 * gap, line - round(6 * k)), int(Qt.AlignmentFlag.AlignLeft | Qt.AlignmentFlag.AlignVCenter), what)
            i.setDevicePixelRatio(1)
            p.drawImage(gap, y + line, i)
            y += i.height() + line + gap
        p.end()
        self.save(sheet, name)

    # ---- the run

    def ready(self):
        """Waits for the window to be drawn (and, on a display, to have the keyboard)."""
        from PySide6.QtTest import QTest
        self.win.requestActivate()
        for _ in range(40):
            self.app.processEvents()
            if self.win.isExposed() and (self.win.isActive() or not self.display):
                break
            QTest.qWait(50)
        api = self.win.rendererInterface().graphicsApi().name
        print(f"drawn by: {api}; window active: {self.win.isActive()}")
        self.wait(300)

    def done(self):
        warnings = [t for t in self.said if t.strip()]
        if warnings:
            print("Qt said:\n  " + "\n  ".join(warnings))
            self.failed.append("warnings")
        print("FAILED: " + ", ".join(self.failed) if self.failed else "all passed")
        self.app.exit(1 if self.failed else 0)


def _run(gallery: str, body, display: bool) -> int:
    from PySide6.QtCore import QTimer
    bench = Bench(gallery, display)

    def safely():
        try:
            bench.ready()
            body(bench)
            bench.done()
        except BaseException:
            traceback.print_exc()
            bench.app.exit(1)

    QTimer.singleShot(500, safely)
    return bench.app.exec()


def _on_display(script: pathlib.Path) -> int:
    """Run it on the private display that qt/kit/up.sh started, inside the kit's GPU wall."""
    test = REPO / "target" / "qt-test"
    session = dict(line.split("=", 1) for line in (test / "session.env").read_text().splitlines() if "=" in line)
    sys.path.insert(0, str(REPO / "qt" / "kit"))
    import nogpu
    env = {"PATH": "/usr/bin:/bin", "HOME": str(test / "home"), "XDG_RUNTIME_DIR": str(test / "run"), "LANG": "C.UTF-8",
           "DBUS_SESSION_BUS_ADDRESS": session["DBUS_SESSION_BUS_ADDRESS"], "WAYLAND_DISPLAY": "lp-qt",
           "QT_QPA_PLATFORM": "wayland", "QT_QUICK_CONTROLS_STYLE": "Basic", "QT_WAYLAND_DISABLE_WINDOWDECORATION": "1",
           **nogpu.env(str(test))}
    return subprocess.run(nogpu.wrap() + [sys.executable, str(script), "run", "display"], env=env).returncode


def launch(script: str, gallery: str, body):
    """A gallery script's main(): `body(bench)` presses and checks, and takes the pictures."""
    path = pathlib.Path(script).resolve()
    if sys.argv[1:2] == ["run"]:
        sys.exit(_run(gallery, body, sys.argv[2:3] == ["display"]))
    if sys.argv[1:2] == ["--display"]:
        sys.exit(_on_display(path))
    env = dict(os.environ, QT_QPA_PLATFORM="offscreen", QT_QUICK_CONTROLS_STYLE="Basic", QT_SCALE_FACTOR="1")
    env.pop("DISPLAY", None)
    env.pop("WAYLAND_DISPLAY", None)
    sys.exit(subprocess.run([sys.executable, str(path), "run"], env=env).returncode)
