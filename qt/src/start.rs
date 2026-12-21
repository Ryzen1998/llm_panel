//! The C++ side (`cpp/`): the start (Qt, the QML engine and the event loop) and the desktop
//! (raising the window, the clipboard).

#[cxx::bridge(namespace = "lp")]
pub mod ffi {
    unsafe extern "C++" {
        include!("llm-panel-qt/cpp/app.h");
        /// Starts Qt, loads `LlmPanel/Main.qml` and runs until the window closes; the exit code.
        fn run() -> i32;

        include!("llm-panel-qt/cpp/desktop.h");
        /// Brings the window to the front (from any thread).
        fn raise_window();
        /// The picture on the clipboard as PNG bytes, empty if none. Qt's thread only.
        fn clipboard_image_png() -> Vec<u8>;
        /// The local files on the clipboard, one path a line. Qt's thread only.
        fn clipboard_files() -> String;
        /// Opens a local folder (or file) with the desktop's app for it. Qt's thread only.
        fn open_local(path: &str) -> bool;
        /// The version of Qt the app runs on ("6.12.1").
        fn qt_version() -> String;
    }
}
