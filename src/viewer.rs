//! The artifact viewer: LLM Panel's own window for artifacts (`artifact.rs`), never a browser.
//!
//! It is a separate program, `llm-panel-viewer` beside `llm-panel`, built on the system's web engine
//! (WebKitGTK 4.1 on Linux, WebView2 on Windows), so LLM Panel itself starts and works on a machine
//! without one: there, Open explains what's missing.
//!
//! The panel starts it on the first Open and keeps it for the next ones. It talks to it in JSON
//! lines over its stdin (`show`, `pending`, `shot`, `quit`) and reads JSON lines from its stdout
//! (`ready`, `closed`, `fatal`, `shot`). The viewer exits when its stdin closes, so it goes with
//! the panel; if the panel dies, `spawn_owned` makes the system end it too (PDEATHSIG on Linux, a
//! kill-on-close job on Windows).
use crate::artifact::{Artifact, State};
use crate::platform;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// The program's file name.
pub fn program_name() -> String {
    format!("llm-panel-viewer{}", std::env::consts::EXE_SUFFIX)
}

/// Where the viewer program is: `LLM_PANEL_VIEWER` (tests), else beside this program.
pub fn program() -> PathBuf {
    if let Some(p) = std::env::var_os("LLM_PANEL_VIEWER") {
        return PathBuf::from(p);
    }
    let dir = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).unwrap_or_default();
    dir.join(program_name())
}

/// One version of an artifact, as the viewer gets it.
fn version_json(a: &Artifact) -> Value {
    json!({"title": a.title, "kind": a.kind.key(), "source": a.source, "done": a.state == State::Done})
}

/// Tells one list of versions from another.
fn fingerprint(versions: &[Artifact]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for a in versions {
        (&a.title, a.kind.key(), &a.source, a.state == State::Done).hash(&mut h);
    }
    h.finish()
}

/// What happened to the viewer, for the panel to act on.
pub enum Notice {
    /// It couldn't start or show anything: the explanation for the user.
    Failed(String),
    /// The user closed its window.
    Closed,
    /// A screenshot (test hook) was written, or not.
    Shot(String, bool),
}

enum Event {
    Line(Value),
    /// stdout closed: the program has ended.
    Ended,
}

struct Running {
    child: Child,
    /// Lines for the writer thread, which owns the program's stdin.
    tx: Sender<String>,
    events: Receiver<Event>,
    stderr: Arc<Mutex<String>>,
    ready: bool,
}

/// The viewer window, from the panel's side.
pub struct Viewer {
    run: Option<Running>,
    repaint: egui::Context,
    /// The artifact the window shows (`<chat id>/<artifact id>`), and a fingerprint of the
    /// versions it was given, to see when there's a new one.
    pub shown: Option<(String, u64)>,
    /// A version being written for `shown`, already announced to the window.
    pub pending: Option<usize>,
}

impl Viewer {
    pub fn new(repaint: egui::Context) -> Self {
        Viewer { run: None, repaint, shown: None, pending: None }
    }

    /// The window is open (the program runs).
    pub fn is_open(&self) -> bool {
        self.run.is_some()
    }

    /// The end of what the program wrote to stderr (for tests).
    pub fn log_text(&self) -> String {
        self.run.as_ref().map(|r| r.stderr.lock().map(|t| t.clone()).unwrap_or_default()).unwrap_or_default()
    }

    /// Shows version `index` of an artifact (all its versions are given, oldest first) and, with
    /// `focus`, brings the window up: `token` is an activation token from the click that asked for
    /// it, which lets the window come to the front. Starts the program if needed; `Err` is the
    /// explanation for the user.
    pub fn show(&mut self, key: &str, versions: &[Artifact], index: usize, focus: bool, token: Option<&str>) -> Result<(), String> {
        if versions.is_empty() {
            return Ok(());
        }
        self.ensure_running(token)?;
        if focus {
            platform::desktop::allow_raise();
        }
        let index = index.min(versions.len() - 1);
        let msg = json!({
            "type": "show",
            "key": key,
            "index": index,
            "focus": focus,
            "token": token,
            "versions": versions.iter().map(version_json).collect::<Vec<_>>(),
        });
        self.send(msg);
        self.shown = Some((key.to_string(), fingerprint(versions)));
        self.pending = None;
        Ok(())
    }

    /// Keeps the window on the artifact it shows while a reply writes versions of it: `versions`
    /// are all of them now, oldest first, the last one being written when `writing`. A new finished
    /// version replaces the one shown (one that was cut off joins the list without being shown);
    /// one being written is announced, so the window can say so.
    pub fn follow(&mut self, versions: &[Artifact], writing: bool) {
        let Some((key, fp)) = self.shown.clone() else { return };
        let settled = if writing { &versions[..versions.len().saturating_sub(1)] } else { versions };
        if !settled.is_empty() && fingerprint(settled) != fp {
            let last = settled.len() - 1;
            let index = if settled[last].state != State::Done && last > 0 { last - 1 } else { last };
            let _ = self.show(&key, settled, index, false, None);
        }
        if writing {
            self.announce(versions.len());
        }
    }

    /// Tells the window that version `version` (1-based) of what it shows is being written.
    pub fn announce(&mut self, version: usize) {
        if self.pending == Some(version) || self.run.is_none() {
            return;
        }
        if let Some((key, _)) = &self.shown {
            let msg = json!({"type": "pending", "key": key, "version": version});
            self.send(msg);
            self.pending = Some(version);
        }
    }

    /// Test hook: a screenshot of the window's page to `path` (a `Notice::Shot` follows).
    pub fn screenshot(&mut self, path: &str) {
        self.send(json!({"type": "shot", "path": path}));
    }

    fn send(&mut self, msg: Value) {
        if let Some(r) = &self.run {
            let _ = r.tx.send(msg.to_string());
        }
    }

    fn ensure_running(&mut self, token: Option<&str>) -> Result<(), String> {
        if self.run.is_some() {
            return Ok(());
        }
        let path = program();
        if !path.is_file() {
            return Err(format!(
                "The artifact viewer isn't installed: {} is missing. It comes with LLM Panel, beside the llm-panel program.",
                path.display()
            ));
        }
        let mut cmd = platform::command(&path);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd.env("LLM_PANEL_VIEWER_DATA", crate::store::root().join("viewer"));
        // its first window comes up in front with the click's activation token (GTK reads it here)
        match token {
            Some(t) => cmd.env("XDG_ACTIVATION_TOKEN", t).env("DESKTOP_STARTUP_ID", t),
            None => cmd.env_remove("XDG_ACTIVATION_TOKEN").env_remove("DESKTOP_STARTUP_ID"),
        };
        let mut child = platform::proc::spawn_owned(&mut cmd).map_err(|e| format!("Couldn't start the artifact viewer ({}): {e}", path.display()))?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Couldn't start the artifact viewer: no pipes".into());
        };
        let (tx, lines) = channel::<String>();
        std::thread::spawn(move || {
            let mut stdin = stdin;
            for line in lines {
                if writeln!(stdin, "{line}").and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
            // dropping stdin closes it: the viewer exits
        });
        let (etx, events) = channel();
        let ctx = self.repaint.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    let _ = etx.send(Event::Line(v));
                    ctx.request_repaint();
                }
            }
            let _ = etx.send(Event::Ended);
            ctx.request_repaint();
        });
        let err_text = Arc::new(Mutex::new(String::new()));
        let err2 = err_text.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let mut stderr = stderr;
            while let Ok(n) = stderr.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut t = err2.lock().unwrap();
                // keep the last 16 KB: the start-up error is what matters
                t.push_str(&String::from_utf8_lossy(&buf[..n]));
                if t.len() > 16_384 {
                    let cut = t.len() - 16_384;
                    let cut = (cut..t.len()).find(|&i| t.is_char_boundary(i)).unwrap_or(t.len());
                    t.drain(..cut);
                }
            }
        });
        self.run = Some(Running { child, tx, events, stderr: err_text, ready: false });
        Ok(())
    }

    /// What happened since the last frame.
    pub fn poll(&mut self) -> Vec<Notice> {
        let mut out = Vec::new();
        let Some(run) = self.run.as_mut() else { return out };
        let mut ended = false;
        while let Ok(ev) = run.events.try_recv() {
            match ev {
                Event::Line(v) => match v["type"].as_str() {
                    Some("ready") => run.ready = true,
                    Some("fatal") => {
                        let what = v["message"].as_str().unwrap_or("").to_string();
                        out.push(Notice::Failed(if v["what"] == "webview-missing" { platform::desktop::webview_missing() } else { what }));
                    }
                    Some("closed") => {}
                    Some("shot") => out.push(Notice::Shot(v["path"].as_str().unwrap_or("").to_string(), v["ok"].as_bool().unwrap_or(false))),
                    _ => {}
                },
                Event::Ended => ended = true,
            }
        }
        if ended {
            let mut run = self.run.take().unwrap();
            let status = run.child.wait().ok();
            let err = run.stderr.lock().map(|s| s.clone()).unwrap_or_default();
            if !run.ready && !out.iter().any(|n| matches!(n, Notice::Failed(_))) {
                out.push(Notice::Failed(explain_failure(status.and_then(|s| s.code()), &err)));
            } else if run.ready {
                out.push(Notice::Closed);
            }
            self.shown = None;
            self.pending = None;
        }
        out
    }

    /// Closes the window (when the panel quits).
    pub fn close(&mut self) {
        if let Some(mut run) = self.run.take() {
            let _ = run.tx.send(json!({"type": "quit"}).to_string());
            drop(run.tx);
            // a moment to save its window size, then make sure it's gone
            let t0 = std::time::Instant::now();
            while t0.elapsed() < std::time::Duration::from_millis(400) {
                if run.child.try_wait().ok().flatten().is_some() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let _ = run.child.kill();
            let _ = run.child.wait();
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.close();
    }
}

/// The user's explanation for a viewer that ended before it showed its window.
fn explain_failure(code: Option<i32>, stderr: &str) -> String {
    let missing_engine = ["libwebkit2gtk", "libjavascriptcoregtk", "libsoup-3", "libgtk-3", "WebView2"].iter().any(|l| stderr.contains(l));
    if missing_engine {
        return platform::desktop::webview_missing();
    }
    let last = stderr.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("");
    let last: String = last.chars().take(300).collect();
    match (code, last.is_empty()) {
        (Some(c), false) => format!("The artifact viewer stopped (exit code {c}): {last}"),
        (Some(c), true) => format!("The artifact viewer stopped (exit code {c})."),
        (None, false) => format!("The artifact viewer stopped: {last}"),
        (None, true) => "The artifact viewer stopped.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_engine_is_explained() {
        let e = explain_failure(Some(127), "llm-panel-viewer: error while loading shared libraries: libwebkit2gtk-4.1.so.0: cannot open shared object file");
        assert_eq!(e, platform::desktop::webview_missing());
        let e = explain_failure(Some(1), "warning\nGtk-WARNING: cannot open display: :9\n");
        assert_eq!(e, "The artifact viewer stopped (exit code 1): Gtk-WARNING: cannot open display: :9");
        assert_eq!(explain_failure(None, ""), "The artifact viewer stopped.");
    }

    #[test]
    fn the_program_is_found_beside_this_one_or_where_the_test_says() {
        assert!(program().ends_with(program_name()) || std::env::var_os("LLM_PANEL_VIEWER").is_some());
    }
}
