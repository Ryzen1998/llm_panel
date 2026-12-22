#pragma once
// The desktop, for the Rust side: raising the window when the app is opened again, and what the
// clipboard holds when the user pastes into the composer.
#include "rust/cxx.h"
#include <cstdint>

namespace lp {
// Brings the window to the front (from any thread: it runs on Qt's).
void raise_window();
void leave();
// The picture on the clipboard as PNG bytes, empty if there is none. Qt's thread only.
rust::Vec<std::uint8_t> clipboard_image_png();
// The local files on the clipboard (copied in a file manager), one path a line. Qt's thread only.
rust::String clipboard_files();
// Opens a local folder (or file) with the desktop's app for it: a folder in the file manager.
bool open_local(rust::Str path);
// The version of Qt the app runs on ("6.12.1").
rust::String qt_version();
}
