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

    extern "Rust" {
        /// The event loop of [`run`] or [`run_app`] ended; the window hasn't been taken down yet.
        fn loop_ended(code: i32);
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

use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Duration;

/// What has to be done as the program ends, whatever becomes of its window.
type Last = Box<dyn FnOnce() + Send>;
static LAST: Mutex<Option<Last>> = Mutex::new(None);
static DOING: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// How long the window may take to be taken down once `last` is done. Usually some milliseconds, but it's
/// up to the graphics driver, and one that never comes back (seen with Windows' software renderer) would keep
/// the program, and its lock, for good.
const TAKE_DOWN: Duration = Duration::from_secs(8);

/// Before the event loop starts: `last` runs beside the taking down of the window as soon as the loop ends.
pub fn at_the_end(last: impl FnOnce() + Send + 'static) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(last));
}

fn loop_ended(code: i32) {
    let Some(last) = LAST.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let (done, doing) = std::sync::mpsc::channel();
    let h = std::thread::Builder::new().name("last".into()).spawn(move || {
        last();
        let _ = done.send(());
    });
    // (a thread of its own: `last` that panicked counts as done too)
    std::thread::spawn(move || {
        let _ = doing.recv();
        std::thread::sleep(TAKE_DOWN);
        eprintln!("locallm-app: the window couldn't be taken down: ended without it");
        llm_panel_engine::platform::proc::end_me(code);
    });
    *DOING.lock().unwrap_or_else(|e| e.into_inner()) = h.ok();
    // under test, a graphics driver that never comes back
    if std::env::var_os("LLM_PANEL_QT_FAKE").is_some() && std::env::var_os("LLM_PANEL_QT_STUCK").is_some() {
        println!("quit: the window is stuck");
        std::thread::sleep(Duration::from_secs(600));
    }
}

/// After the window is gone: waits until what [`at_the_end`] was given is done (or does it, if no loop ever ran).
pub fn finish() {
    let doing = DOING.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(h) = doing {
        let _ = h.join();
    } else if let Some(last) = LAST.lock().unwrap_or_else(|e| e.into_inner()).take() {
        last();
    }
}
