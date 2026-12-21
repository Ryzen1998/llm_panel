#!/usr/bin/env python3
"""Test only: compare sheets for artifact apps, the gallery's picture (the screens as phase 1 drew
them, design-shots/artifact-apps/) beside the real app's (apps_drive.py, design-shots/artifact-apps-2/).

    python3 qt/kit/apps/compare.py     # design-shots/artifact-apps-2/compare-<name>.png

Draws offscreen: no display needed.
"""
import os
import pathlib
import sys

os.environ["QT_QPA_PLATFORM"] = "offscreen"
from PySide6.QtCore import Qt  # noqa: E402
from PySide6.QtGui import QColor, QFont, QGuiApplication, QImage, QPainter  # noqa: E402

REPO = pathlib.Path(__file__).resolve().parents[3]
GALLERY = REPO / "design-shots" / "artifact-apps"
REAL = REPO / "design-shots" / "artifact-apps-2"
PAIRS = [("install", "install", "install-dialog"), ("pane", "pane", "pane-install"), ("offer", "offer", "offer"),
         ("app", "app", "app"), ("app-menu", "app-menu", "app-menu"), ("app-about", "app-about", "app-about"),
         ("app-remove", "app-remove", "app-remove"), ("app-restart", "app-restart", "app-restart"),
         ("app-banner", "app-banners", "app-blocked-local"), ("apps", "apps", "settings-apps"),
         ("apps-empty", "apps-empty", "settings-apps-empty")]
H = 720


def main():
    app = QGuiApplication(sys.argv[:1])  # noqa: F841
    made = 0
    for name, left, right in PAIRS:
        a, b = QImage(str(GALLERY / f"{left}.png")), QImage(str(REAL / f"{right}.png"))
        if a.isNull() or b.isNull():
            print(f"{name}: a picture is missing")
            continue
        a = a.scaledToHeight(H, Qt.SmoothTransformation)
        b = b.scaledToHeight(H, Qt.SmoothTransformation)
        sheet = QImage(a.width() + b.width() + 72, H + 64, QImage.Format_RGB32)
        sheet.fill(QColor("#0b0d12"))
        p = QPainter(sheet)
        p.setRenderHint(QPainter.Antialiasing)
        p.setPen(QColor("#c8d2eb"))
        p.setFont(QFont("Inter", 14))
        p.drawText(24, 34, f"design (gallery): {left}")
        p.drawText(a.width() + 48, 34, f"the app: {right}")
        p.drawImage(24, 48, a)
        p.drawImage(a.width() + 48, 48, b)
        p.end()
        sheet.save(str(REAL / f"compare-{name}.png"))
        made += 1
    print(f"{made} sheets in {REAL}")


if __name__ == "__main__":
    main()
