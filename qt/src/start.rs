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

use llm_panel_engine::platform;
use std::io::Write;
use std::sync::{Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// What has to be done as the program ends, whatever becomes of its window.
type Last = Box<dyn FnOnce() + Send>;
static LAST: Mutex<Option<Last>> = Mutex::new(None);
static DOING: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
/// The window is gone: nothing ends the program from here on but itself.
static GONE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// How long the window may take to be taken down once `last` is done. Usually some milliseconds, but it's
/// up to the graphics driver, and one that never comes back (seen with Windows' software renderer) would keep
/// the program, and its lock, for good.
const TAKE_DOWN: Duration = if cfg!(test) { Duration::from_millis(400) } else { Duration::from_secs(8) };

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
        let gone = GONE.0.lock().unwrap_or_else(|e| e.into_inner());
        let (gone, _) = GONE.1.wait_timeout_while(gone, TAKE_DOWN, |g| !*g).unwrap_or_else(|e| e.into_inner());
        if !*gone {
            // (nobody may read it any more, and `eprintln!` would panic then)
            let _ = writeln!(std::io::stderr(), "locallm-app: the window couldn't be taken down: ended without it");
            platform::proc::end_me(code);
        }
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
    *GONE.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
    GONE.1.notify_all();
    let doing = DOING.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(h) = doing {
        let _ = h.join();
    } else if let Some(last) = LAST.lock().unwrap_or_else(|e| e.into_inner()).take() {
        last();
    }
}

/// Ends the program. On Windows not by `ExitProcess`: that ends the other threads first and then waits for
/// what the graphics driver does as it's unloaded.
pub fn end(code: i32) -> ! {
    if platform::WINDOWS {
        let _ = std::io::stdout().flush();
        platform::proc::end_me(code)
    }
    std::process::exit(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved;
    use std::process::Command;
    use std::time::Instant;

    /// `f` in a process with a home of its own; how it ended is looked at by `ok` and what it printed.
    fn child(name: &str, f: impl FnOnce(), ok: impl FnOnce(bool, &str)) {
        if std::env::var("LLM_PANEL_QT_END_CHILD").is_ok_and(|n| n == name) {
            return f();
        }
        let home = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/qt-test/end").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let (fine, o, e) = crate::child_test::run(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &format!("start::tests::{name}"), "--nocapture"])
                .env("LLM_PANEL_QT_END_CHILD", name)
                .env("HOME", &home)
                .env("XDG_RUNTIME_DIR", &home),
        );
        ok(fine, &format!("{o}{e}"));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// What an artifact saves while its window is taken down is written too, and the clock doesn't end a
    /// program whose window is gone, however long the rest takes.
    #[test]
    fn a_save_that_comes_as_the_window_goes_is_kept() {
        child(
            "a_save_that_comes_as_the_window_goes_is_kept",
            || {
                let host = saved::open("chat", "page", "Page", true);
                let path = format!("/keep/{host}/{}", saved::turn(&host).unwrap());
                let file = llm_panel_engine::store::root().join("artifact-data").join(format!("{host}.json"));
                saved::take(&path, br#"{"items":[["n","one"]]}"#).unwrap();
                at_the_end(crate::save_artifacts);
                loop_ended(0);
                let t0 = Instant::now();
                while !std::fs::read_to_string(&file).is_ok_and(|t| t.contains("one")) {
                    assert!(t0.elapsed() < Duration::from_secs(5), "the first save is written");
                    std::thread::sleep(Duration::from_millis(2));
                }
                // (on its way as the loop ended)
                saved::take(&path, br#"{"items":[["n","last"]]}"#).unwrap();
                finish();
                crate::save_artifacts();
                assert!(std::fs::read_to_string(&file).unwrap().contains("last"));
                std::thread::sleep(TAKE_DOWN * 3);
                println!("STILL-HERE");
                end(0);
            },
            |fine, said| assert!(fine && said.contains("STILL-HERE"), "{said}"),
        );
    }

    /// A window that never goes: the program ends all the same, once the rest is done.
    #[test]
    fn a_window_that_never_goes_doesnt_keep_the_program() {
        child(
            "a_window_that_never_goes_doesnt_keep_the_program",
            || {
                at_the_end(|| println!("THE-REST-IS-DONE"));
                loop_ended(7);
                std::thread::sleep(Duration::from_secs(60));
                println!("STILL-HERE");
            },
            |fine, said| assert!(!fine && said.contains("THE-REST-IS-DONE") && said.contains("ended without it") && !said.contains("STILL-HERE"), "{said}"),
        );
    }
}
