#!/usr/bin/env python3
"""Test only: pictures of the artifact apps' screens (qt/qml: InstallAppDialog, AppFrame, InstalledApps,
AppUpdateOffer, AppInstallButton, AppIcon), built from the Graphite kit, as design/src/qt_gallery.py
draws the kit. Needs PySide6 (the system's Qt).

    T=<test folder> python3 qt/kit/apps_gallery.py [SHOT ...]   # design-shots/artifact-apps/<shot>.png

Run it on the private headless display (qt/kit/up.sh: WAYLAND_DISPLAY=lp-qt, its XDG_RUNTIME_DIR
and bus), where Mesa draws the shadows in software; never on the user's screen. Each shot runs in a
process of its own, behind the GPU wall (nogpu.py), and fails on any QML warning.

The module it loads is put together in $T/apps-gallery from qt/qml, as the app has it. What is around the screens is a stand-in (qt/kit/apps/Gallery.qml).
"""
import os
import pathlib
import shutil
import subprocess
import sys

KIT = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(KIT))
import nogpu  # noqa: E402

REPO = KIT.parent.parent
NEW = ["AppIcon", "DialogPopup", "MenuPopup", "ArtifactBanner", "InstallAppDialog", "AppTitleBar", "AppFrame",
       "InstalledAppRow", "InstalledApps", "AppUpdateOffer", "AppInstallButton", "ResizeEdges"]
SHOTS = ["install", "install-states", "pane", "pane-states", "offer", "app", "app-menu", "app-banners", "app-remove",
         "app-about", "app-internet", "app-restart", "apps", "apps-menu", "apps-remove", "apps-empty", "icons"]
FONTS = [REPO / "assets" / "Inter-Regular.ttf", REPO / "assets" / "Inter-SemiBold.ttf",
         REPO / "assets" / "AdwaitaMono-Regular.ttf"]


def module(root: pathlib.Path):
    """The LlmPanel module: every file of qt/qml, as the app has it (the kit that was design/system/LlmPanel
    lives there now). Types that need the app's own objects (Backend and the like) are never made here."""
    mod = root / "LlmPanel"
    shutil.rmtree(mod, ignore_errors=True)
    mod.mkdir(parents=True)
    lines = ["module LlmPanel"]
    for f in sorted((REPO / "qt" / "qml").glob("*.qml")):
        shutil.copy(f, mod / f.name)
        singleton = "pragma Singleton" in f.read_text()
        lines.append(("singleton " if singleton else "") + f"{f.stem} 1.0 {f.name}")
    shutil.copy(REPO / "qt" / "qml" / "AppText.js", mod / "AppText.js")
    (mod / "qmldir").write_text("\n".join(lines) + "\n")


def one(shot: str, root: pathlib.Path, out: pathlib.Path) -> int:
    from PySide6.QtCore import QTimer, QUrl, qInstallMessageHandler
    from PySide6.QtGui import QFontDatabase, QGuiApplication, QImage, QSurfaceFormat
    from PySide6.QtQml import QQmlApplicationEngine
    from PySide6.QtQuick import QQuickWindow  # noqa: F401 (the root object is one: grabWindow)

    said = []
    qInstallMessageHandler(lambda kind, ctx, text: said.append(text))
    # 8 bits a channel: on the headless mutter, Mesa's EGL otherwise gives the window RGB565,
    # where the greys turn green and the shadows band
    fmt = QSurfaceFormat.defaultFormat()
    for size in (fmt.setRedBufferSize, fmt.setGreenBufferSize, fmt.setBlueBufferSize, fmt.setAlphaBufferSize):
        size(8)
    QSurfaceFormat.setDefaultFormat(fmt)
    app = QGuiApplication(sys.argv[:1])
    for font in FONTS:
        if QFontDatabase.addApplicationFont(str(font)) < 0:
            print(f"couldn't load {font}")
            return 1
    page = root / "page.png"
    if not page.exists():
        QImage(str(REPO / "design" / "screens" / "chat.png")).copy(822, 190, 618, 640).save(str(page))
    engine = QQmlApplicationEngine()
    engine.addImportPath(str(root))
    ctx = engine.rootContext()
    ctx.setContextProperty("shotName", shot)
    ctx.setContextProperty("screensUrl", QUrl.fromLocalFile(str(REPO / "design" / "screens")).toString())
    ctx.setContextProperty("pageUrl", QUrl.fromLocalFile(str(page)).toString())
    engine.load(QUrl.fromLocalFile(str(KIT / "apps" / "Gallery.qml")))
    if not engine.rootObjects():
        print(f"{shot}: Gallery.qml didn't load:\n  " + "\n  ".join(said))
        return 1
    win = engine.rootObjects()[0]
    result = []

    def finish():
        try:
            win.requestActivate()
            app.processEvents()
            image = win.grabWindow()
            image.save(str(out / f"{shot}.png"))
            warnings = [t for t in said if t.strip()]
            print(f"{shot}.png  {image.width()}x{image.height()}  active: {win.isActive()}"
                  + ("" if not warnings else "\n  QML said:\n    " + "\n    ".join(warnings)))
            result.append(1 if warnings else 0)
        finally:
            app.exit(result[0] if result else 1)

    QTimer.singleShot(900, finish)
    app.exec()
    return result[0] if result else 1


def main():
    T = pathlib.Path(os.environ.get("T", REPO / "target" / "qt-test")).resolve()
    root = T / "apps-gallery"
    out = REPO / "design-shots" / "artifact-apps"
    if len(sys.argv) > 2 and sys.argv[1] == "--one":
        sys.exit(one(sys.argv[2], root, out))
    root.mkdir(parents=True, exist_ok=True)
    out.mkdir(parents=True, exist_ok=True)
    module(root)
    failed = []
    for shot in sys.argv[1:] or SHOTS:
        env = dict(os.environ, **nogpu.env(str(T)), QT_QUICK_CONTROLS_STYLE="Basic",
                   QT_WAYLAND_DISABLE_WINDOWDECORATION="1")
        if subprocess.run(nogpu.wrap() + [sys.executable, __file__, "--one", shot], env=env).returncode:
            failed.append(shot)
    if failed:
        print("failed: " + " ".join(failed))
        sys.exit(1)


if __name__ == "__main__":
    main()
