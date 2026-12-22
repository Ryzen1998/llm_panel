//! The C++ side (`cpp/`): the start (Qt, the QML engine and the event loop) and the desktop
//! (raising the window, the clipboard).

#[cxx::bridge(namespace = "lp")]
pub mod ffi {
    /// An installed app's window (`--app <id>`, `app_window.rs`).
    struct AppStart {
        /// `llm-panel-app-<id>`: the application's name, its desktop file, its Wayland app id and
        /// X11 class, and its web profile's storage name.
        desktop_id: String,
        /// The name the user gave it: the window's title.
        name: String,
        /// Where its web profile keeps what its pages save (`apps/<id>/web`).
        storage: String,
        /// Its icon's folder (`apps/<id>/icon`, `<n>.png`).
        icon_dir: String,
    }

    unsafe extern "C++" {
        include!("llm-panel-qt/cpp/app.h");
        /// Starts Qt, loads `LlmPanel/Main.qml` and runs until the window closes; the exit code.
        fn run() -> i32;
        /// Starts Qt for one installed app, loads `LlmPanel/AppMain.qml` and runs until its window
        /// closes; the exit code. Never the chat, the model or the main window's lock.
        fn run_app(app: &AppStart) -> i32;

        include!("llm-panel-qt/cpp/desktop.h");
        /// Brings the window to the front (from any thread).
        fn raise_window();
        /// Ends the event loop, with no quit prompt (from any thread).
        fn leave();
        /// The picture on the clipboard as PNG bytes, empty if none. Qt's thread only.
        fn clipboard_image_png() -> Vec<u8>;
        /// The local files on the clipboard, one path a line. Qt's thread only.
        fn clipboard_files() -> String;
        /// Opens a local folder (or file) with the desktop's app for it. Qt's thread only.
        fn open_local(path: &str) -> bool;
        /// The version of Qt the app runs on ("6.12.1").
        fn qt_version() -> String;

        include!("llm-panel-qt/cpp/richtext.h");
        /// Tests: shows one document each of `texts` (apart by NUL) and compares it with one given
        /// the text whole: how they differ, "" if they don't. `grown`: how often it only grew,
        /// `recoloured`: how often only its colours changed.
        #[allow(dead_code)]
        fn compare_grown(texts: &str, grown: &mut i32, recoloured: &mut i32) -> String;

        include!("llm-panel-qt/cpp/aim.h");
        /// Tests: which word a double click takes at each row of pixels of `items` (see there).
        #[allow(dead_code)]
        fn rows_picked(items: &str, zoom: f64, with: bool) -> String;
        /// Tests: what a selection leaves behind once it's cleared (see there).
        #[allow(dead_code)]
        fn marks_left(items: &str) -> String;
    }
}
