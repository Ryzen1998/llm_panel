What LocalLM for Windows is made of
===================================

LocalLM's own code is under the MIT licence: LICENSE, in the folder above this one.
Its source: https://github.com/Ryzen1998/llm_panel

Qt 6.12.1
  The files Qt6*.dll and QtWebEngineProcess.exe, and the folders with Qt's plugins, QML modules and
  resources. Copyright The Qt Company Ltd. and other contributors. Used under the GNU Lesser General
  Public License, version 3: LGPL-3.0.txt, which adds to GPL-3.0.txt.
  They are Qt's own files from download.qt.io, unchanged. They lie beside LocalLM's programs as
  libraries of their own, so you can put your own build of Qt in their place.
  Their source: https://download.qt.io/official_releases/qt/6.12/6.12.1/single/
  Qt holds parts by others, each under its own licence, and Qt WebEngine holds Chromium and its parts:
    https://doc.qt.io/qt-6/licenses-used-in-qt.html
    https://doc.qt.io/qt-6/qtwebengine-licensing.html
  Qt's own lists of them are in the folder qt.

The Microsoft C++ runtime
  msvcp140*.dll, vcruntime140*.dll, concrt140.dll, vccorlib140.dll: Microsoft's, given along as the
  terms of Visual Studio allow.

Fonts and icons, inside the program
  Inter, Adwaita Mono, JetBrains Mono: SIL Open Font License 1.1 (Inter-OFL.txt, AdwaitaMono-OFL.txt,
  JetBrainsMono-OFL.txt). Phosphor's icons: MIT (Phosphor-LICENSE). Lucide's icons: ISC
  (LICENSE-lucide.txt).

Libraries for artifacts, inside the program
  Their texts are in the folder artifact-libraries. p5.js is under the LGPL 2.1 and is its project's
  own build, unchanged; its source: https://github.com/processing/p5.js, tag v1.11.13.

The Rust libraries in LocalLM's programs are named, each with its version, in Cargo.lock in LocalLM's
source; most are under MIT or Apache 2.0, and their texts come with them on https://crates.io.
