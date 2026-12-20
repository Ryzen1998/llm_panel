//! The mouse wheel scrolls an artifact at the first turn, in the viewer as it runs.
//!
//! By hand, on a private display only: a headless mutter with its own D-Bus session, whose
//! RemoteDesktop API gives the virtual pointer this test turns the wheel with. Never on the user's
//! session, where that pointer would be theirs; the test refuses a bus or runtime folder under
//! `/run/user/`.
//!
//! ```text
//! env -i PATH=/usr/bin:/bin HOME=<scratch> XDG_RUNTIME_DIR=<short private folder> dbus-run-session -- \
//!   sh -c 'mutter --headless --wayland --no-x11 --virtual-monitor 1440x900 --wayland-display lp-wheel & sleep 2;
//!          WAYLAND_DISPLAY=lp-wheel LIBGL_ALWAYS_SOFTWARE=1 <this test program> --ignored --nocapture'
//! ```
//!
//! It shows a long Markdown document, then a long HTML page in the same window: static pages,
//! which nothing lays out again once they've loaded. Over each it turns the wheel once (three
//! notches) and compares screenshots of the page taken before and after. The screen must be at
//! least 1000x720. `LLM_PANEL_VIEWER=<program>` runs it on another build of the viewer.
#![cfg(target_os = "linux")]

use gio::prelude::*;
use glib::{Variant, VariantTy};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const RD: &str = "org.gnome.Mutter.RemoteDesktop";

/// A virtual pointer and keyboard on the private display.
struct Input {
    bus: gio::DBusConnection,
    session: String,
}

impl Input {
    fn new() -> Input {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).expect("a session bus");
        let reply = bus
            .call_sync(Some(RD), "/org/gnome/Mutter/RemoteDesktop", RD, "CreateSession", None, VariantTy::new("(o)").ok(), gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE)
            .expect("Mutter's RemoteDesktop on this bus: run this on a private headless mutter");
        let session = reply.child_value(0).str().unwrap_or_default().to_string();
        let input = Input { bus, session };
        input.call("Start", None);
        input
    }

    fn call(&self, method: &str, args: Option<Variant>) {
        let iface = format!("{RD}.Session");
        if let Err(e) = self.bus.call_sync(Some(RD), &self.session, &iface, method, args.as_ref(), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE) {
            panic!("{method}: {e}");
        }
    }

    /// Presses and lets go of a key. Mutter makes its keyboard on the first key, and without one no
    /// window gets the focus.
    fn tap(&self, keysym: u32) {
        for down in [true, false] {
            self.call("NotifyKeyboardKeysym", Some((keysym, down).to_variant()));
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// Puts the pointer at (x, y), from the screen's top-left corner.
    fn point(&self, x: f64, y: f64) {
        self.call("NotifyPointerMotionRelative", Some((-10000.0f64, -10000.0f64).to_variant()));
        self.call("NotifyPointerMotionRelative", Some((x, y).to_variant()));
    }

    /// Moves the pointer a little and back, as a hand on the mouse does.
    fn nudge(&self) {
        for d in [3.0f64, -3.0] {
            self.call("NotifyPointerMotionRelative", Some((d, d).to_variant()));
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// The size of the screen (its first monitor's current mode).
    fn screen(&self) -> (f64, f64) {
        let dc = "org.gnome.Mutter.DisplayConfig";
        let state = self
            .bus
            .call_sync(Some(dc), "/org/gnome/Mutter/DisplayConfig", dc, "GetCurrentState", None, None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE)
            .expect("mutter's DisplayConfig");
        let monitors = state.child_value(1);
        for m in 0..monitors.n_children() {
            let modes = monitors.child_value(m).child_value(1);
            for i in 0..modes.n_children() {
                let mode = modes.child_value(i);
                // its properties, a{sv}: is-current, is-preferred, …
                let props = mode.child_value(6);
                let current = (0..props.n_children())
                    .map(|p| props.child_value(p))
                    .find(|entry| entry.child_value(0).str() == Some("is-current"))
                    .and_then(|entry| entry.child_value(1).as_variant())
                    .and_then(|v| v.get::<bool>())
                    .unwrap_or(false);
                if current {
                    let side = |n| mode.child_value(n).get::<i32>().unwrap_or(0) as f64;
                    return (side(1), side(2));
                }
            }
        }
        panic!("no screen in mutter's DisplayConfig");
    }

    /// Turns the wheel down by `notches`, as a mouse wheel does (discrete steps).
    fn wheel(&self, notches: u32) {
        for _ in 0..notches {
            self.call("NotifyPointerAxisDiscrete", Some((0u32, 1i32).to_variant()));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        let iface = format!("{RD}.Session");
        let _ = self.bus.call_sync(Some(RD), &self.session, &iface, "Stop", None, None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE);
    }
}

/// The viewer program, driven as LLM Panel drives it.
struct Viewer {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Value>,
}

impl Viewer {
    /// This build of the viewer, or the program `LLM_PANEL_VIEWER` names (as in LLM Panel).
    fn start(data: &Path) -> Viewer {
        let program = std::env::var_os("LLM_PANEL_VIEWER").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_llm-panel-viewer")));
        let mut child = Command::new(program)
            .env("LLM_PANEL_VIEWER_DATA", data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the viewer starts");
        let stdin = child.stdin.take().expect("its stdin");
        let stdout = child.stdout.take().expect("its stdout");
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        let mut viewer = Viewer { child, stdin, lines };
        viewer.wait_for("ready");
        viewer
    }

    fn send(&mut self, v: Value) {
        writeln!(self.stdin, "{v}").and_then(|_| self.stdin.flush()).expect("the viewer reads its stdin");
    }

    fn wait_for(&mut self, kind: &str) -> Value {
        let end = Instant::now() + Duration::from_secs(20);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match self.lines.recv_timeout(left) {
                Ok(v) if v["type"] == kind => return v,
                Ok(v) if v["type"] == "fatal" => panic!("the viewer can't run: {v}"),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        panic!("no `{kind}` from the viewer");
    }

    /// A screenshot of the window's page.
    fn shot(&mut self, path: &Path) -> Picture {
        let _ = std::fs::remove_file(path);
        self.send(json!({"type": "shot", "path": path}));
        let v = self.wait_for("shot");
        assert_eq!(v["ok"], true, "screenshot {}", path.display());
        Picture::read(path)
    }

    /// A screenshot once the page has stopped changing.
    fn settled(&mut self, path: &Path) -> Picture {
        std::thread::sleep(Duration::from_millis(1500));
        let mut last = self.shot(path);
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(300));
            let now = self.shot(path);
            if now.same_page(&last) {
                return now;
            }
            last = now;
        }
        panic!("the page kept changing");
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, "{}", json!({"type": "quit"}));
        let _ = self.stdin.flush();
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Picture {
    width: usize,
    height: usize,
    line: usize,
    bytes_per_pixel: usize,
    data: Vec<u8>,
}

impl Picture {
    fn read(path: &Path) -> Picture {
        let bytes = std::fs::read(path).expect("the screenshot");
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().expect("a PNG");
        let mut data = vec![0; reader.output_buffer_size().expect("its size")];
        let info = reader.next_frame(&mut data).expect("its pixels");
        data.truncate(info.buffer_size());
        Picture {
            width: info.width as usize,
            height: info.height as usize,
            line: info.line_size,
            bytes_per_pixel: info.line_size / info.width.max(1) as usize,
            data,
        }
    }

    /// The same page content, leaving out the right edge, where an overlay scrollbar fades in and out.
    fn same_page(&self, other: &Picture) -> bool {
        if (self.width, self.height, self.line) != (other.width, other.height, other.line) {
            return false;
        }
        let row = self.width.saturating_sub(24) * self.bytes_per_pixel;
        (0..self.height).all(|y| self.data[y * self.line..][..row] == other.data[y * other.line..][..row])
    }
}

/// A long static Markdown document and a long static HTML page.
fn artifacts() -> Vec<(&'static str, String)> {
    let mut doc = String::from("# A long document\n\n");
    for i in 1..=80 {
        doc.push_str(&format!("## Part {i}\n\nParagraph {i}. The wheel should scroll this from the first turn. Lorem ipsum dolor sit amet.\n\n"));
    }
    let rows: String = (1..=300).map(|i| format!("<div style=\"height: 40px; border-bottom: 1px solid #ccc\">Row {i}</div>\n")).collect();
    let page = format!("<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Rows</title></head>\n<body style=\"margin: 0; padding: 20px; font: 16px sans-serif\">\n<h1>A long page</h1>\n{rows}</body></html>\n");
    vec![("markdown", doc), ("html", page)]
}

#[test]
#[ignore = "by hand, on a private headless mutter: see the top of this file"]
fn the_wheel_scrolls_an_artifact_at_the_first_turn() {
    for var in ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"] {
        let value = std::env::var(var).unwrap_or_default();
        assert!(!value.is_empty() && !value.contains("/run/user/"), "{var}={value}: run this on a private display with its own bus and runtime folder");
    }
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("viewer-wheel");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder for the test");
    // a window smaller than the screen, which the compositor leaves at that size, in the middle
    // (one it maximizes moves under the pointer, and GTK keeps the pointer where it was)
    std::fs::write(dir.join("window.json"), r#"{"width": 900, "height": 640}"#).expect("window.json");

    let input = Input::new();
    input.tap(0xffe1); // Shift
    let (width, height) = input.screen();
    assert!(width >= 1000.0 && height >= 720.0, "a screen of at least 1000x720 ({width}x{height})");
    // the middle of the screen: the page, under the window's bar
    input.point(width / 2.0, height / 2.0);
    let mut viewer = Viewer::start(&dir);

    let mut stuck = Vec::new();
    for (n, (kind, source)) in artifacts().into_iter().enumerate() {
        viewer.send(json!({
            "type": "show", "key": format!("c/{n}"), "index": 0, "focus": true, "token": null,
            "versions": [{"title": format!("Long {kind}"), "kind": kind, "source": source, "done": true}],
        }));
        let before = viewer.settled(&dir.join(format!("{kind}-before.png")));
        input.nudge();
        input.wheel(3);
        std::thread::sleep(Duration::from_millis(800));
        let after = viewer.shot(&dir.join(format!("{kind}-after.png")));
        let scrolled = !after.same_page(&before);
        println!("{kind}: {}", if scrolled { "scrolled" } else { "didn't scroll" });
        if !scrolled {
            stuck.push(kind);
        }
    }
    assert!(stuck.is_empty(), "the first turn of the wheel didn't scroll: {stuck:?} (screenshots in {})", dir.display());
}
