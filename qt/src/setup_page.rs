//! `Setup`: the first-run wizard (design/screens/setup*.png), the egui app's (`setup_ui.rs`) on
//! the engine's install (`setup::run_setup`): Basalt, CUDA 13's cuBLAS, the model and OpenCode
//! into `~/local-llm`, with no administrator rights. The window shows it on a first run (the
//! engine's `needs_setup`) and from Settings › Setup wizard…
//!
//! The install reports steps, progress and log lines; here they become the design's four rows,
//! each waiting, running (with its progress), done (with its time) or failed (with why).
//!
//! Under test (`LLM_PANEL_QT_FAKE`) nothing is downloaded or installed, ever: a scripted install
//! (`fake_run`) sends the same events, and the graphics card is made up too
//! (`LLM_PANEL_QT_FAKE_SETUP`: `ok`, `fail` (the model's download stops at 41 %) or `nogpu`).
use crate::hub::{Msg, hub};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::setup::{self, SetupEvent};
use llm_panel_engine::store::{self, ModelProfile};
use llm_panel_engine::{platform, server};
use serde_json::{Value, json};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        // The window opens on the wizard: nothing is set up yet (under test: when
        // LLM_PANEL_QT_FAKE_SETUP says so).
        #[qproperty(bool, first_run, READ, CONSTANT)]
        // What the page shows: JSON (see `SetupRust::view`).
        #[qproperty(QString, view, READ, NOTIFY)]
        type Setup = super::SetupRust;
    }

    impl cxx_qt::Threading for Setup {}
    impl cxx_qt::Initialize for Setup {}

    #[auto_cxx_name]
    extern "RustQt" {
        /// Looks at the machine again: the graphics card, RAM, what's installed, the disk.
        #[qinvokable]
        fn look(self: Pin<&mut Setup>);
        /// Starts the install, with OpenCode or not, for this context size.
        #[qinvokable]
        fn begin(self: Pin<&mut Setup>, opencode: bool, ctx: i32);
        /// Stops the install (what's downloaded is kept).
        #[qinvokable]
        fn cancel(self: &Setup);
        /// After a finished install: the model profile it made becomes the one in use, with its
        /// context size; false if the settings didn't take it (the toast says why).
        #[qinvokable]
        fn apply(self: Pin<&mut Setup>) -> bool;
        /// The context sizes the wizard offers: JSON `[{tokens, label, hint}]`.
        #[qinvokable]
        fn context_choices(self: &Setup) -> QString;
        /// Something to tell the user for a moment.
        #[qsignal]
        fn said(self: Pin<&mut Setup>, text: QString, bad: bool);
    }
}


/// The design's four rows: Basalt, cuBLAS, the model, OpenCode.
const ROWS: [(&str, &str); 4] = [
    ("basalt", "Basalt inference engine"),
    ("cublas", "CUDA 13 cuBLAS"),
    ("model", "Qwen4 35B-A3B Unbound (NVFP4)"),
    ("opencode", "OpenCode coding agent"),
];

/// What each row needs on disk, roughly (GB): the engine's environment, the libraries, the model,
/// OpenCode.
const NEEDS_GB: [f64; 4] = [1.0, 0.6, server::MODEL_FILE_BYTES as f64 / 1e9, 0.15];

#[derive(Clone, Default)]
struct Row {
    /// "todo", "already", "waiting", "running", "done", "failed", "off"
    state: String,
    detail: String,
    /// The model's download, 0–1 (-1: no bar).
    frac: f64,
    started: Option<Instant>,
    secs: Option<u64>,
}

#[derive(Default)]
struct Machine {
    gpu: Option<(String, u64, String)>,
    blackwell: bool,
    ram_gb: u64,
    have: [bool; 4],
    free: Option<u64>,
    /// How much of the model's download is here already (bytes).
    part: u64,
    ctx: u64,
}

/// The disk space the rest of an install needs, in GB: what isn't there yet (`have`), less the part
/// of the model that is.
fn room_needed(have: [bool; 4], opencode: bool, part: u64) -> f64 {
    let all: f64 = (0..4).filter(|&i| !have[i] && (i != 3 || opencode)).map(|i| NEEDS_GB[i]).sum();
    if have[2] { all } else { (all - part as f64 / 1e9).max(0.0) }
}

/// What to ask before an install that won't fit on the disk ("" when it does, or nobody knows).
fn too_full(need: f64, free: Option<u64>) -> String {
    match free.map(|f| f as f64 / 1e9) {
        Some(free) if free < need => format!(
            "Setup needs about {need:.0} GB, and this disk has {free:.0} GB free. The download would stop when the disk is full. What's downloaded is kept, so you can also make room first and carry on later."
        ),
        _ => String::new(),
    }
}

pub struct SetupRust {
    first_run: bool,
    view: QString,
    machine: Option<Machine>,
    /// "start", "running", "error", "done"
    phase: String,
    rows: [Row; 4],
    /// The row the install is on.
    at: usize,
    opencode: bool,
    log: Vec<String>,
    error: String,
    /// The model's download had come this far when it stopped (bytes).
    saved: u64,
    finished: Option<(ModelProfile, u64)>,
    began: Option<Instant>,
    took: Option<u64>,
    used: Option<u64>,
    cancel: Arc<AtomicBool>,
}

impl Default for SetupRust {
    fn default() -> Self {
        Self {
            first_run: first_run(),
            view: QString::from("{}"),
            machine: None,
            phase: "start".into(),
            rows: Default::default(),
            at: 0,
            opencode: true,
            log: vec![],
            error: String::new(),
            saved: 0,
            finished: None,
            began: None,
            took: None,
            used: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

fn testing() -> bool {
    std::env::var_os("LLM_PANEL_QT_FAKE").is_some()
}

/// Under test, what the scripted install does: "ok", "fail" or "nogpu" ("" when unset).
fn fake_setup() -> String {
    std::env::var("LLM_PANEL_QT_FAKE_SETUP").unwrap_or_default()
}

fn first_run() -> bool {
    if testing() { !fake_setup().is_empty() } else { setup::needs_setup() }
}

impl cxx_qt::Initialize for qobject::Setup {
    fn initialize(self: Pin<&mut Self>) {
        // nvidia-smi only when the wizard is shown: the page looks again whenever it opens
        if self.first_run {
            self.look();
        }
    }
}

impl qobject::Setup {
    fn look(self: Pin<&mut Self>) {
        if self.phase == "running" {
            return;
        }
        let qt = self.qt_thread();
        // (nvidia-smi takes a moment: not on the window's thread)
        let _ = std::thread::Builder::new().name("setup-look".into()).spawn(move || {
            let m = if testing() { fake_machine() } else { real_machine() };
            let _ = qt.queue(move |mut o| {
                let mut r = o.as_mut().rust_mut();
                r.rows = Default::default();
                for (i, row) in r.rows.iter_mut().enumerate() {
                    row.state = if m.have[i] { "already".into() } else { "todo".into() };
                    row.frac = -1.0;
                }
                r.machine = Some(m);
                r.phase = "start".into();
                r.error.clear();
                r.log.clear();
                o.publish();
            });
        });
    }

    fn begin(mut self: Pin<&mut Self>, opencode: bool, ctx: i32) {
        let Some(m) = &self.machine else { return };
        if self.phase == "running" || !m.blackwell {
            return;
        }
        let ctx = u64::try_from(ctx).ok().filter(|c| *c >= 4096).unwrap_or(m.ctx);
        let ram_gb = m.ram_gb;
        let have = m.have;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut r = self.as_mut().rust_mut();
            r.cancel = cancel.clone();
            r.phase = "running".into();
            r.opencode = opencode;
            r.error.clear();
            r.log.clear();
            r.saved = 0;
            r.finished = None;
            r.began = Some(Instant::now());
            r.took = None;
            r.used = None;
            if let Some(m) = r.machine.as_mut() {
                m.ctx = ctx;
            }
            for (i, row) in r.rows.iter_mut().enumerate() {
                *row = Row { frac: -1.0, ..Row::default() };
                row.state = if have[i] && (i != 3 || opencode) { "already".into() } else if i == 3 && !opencode { "off".into() } else { "waiting".into() };
            }
            r.at = 0;
        }
        self.as_mut().go_to(0);
        let (tx, rx) = channel::<SetupEvent>();
        let qt = self.qt_thread();
        // the events, one call each on the window's thread
        let _ = std::thread::Builder::new().name("setup-events".into()).spawn(move || {
            while let Ok(ev) = rx.recv() {
                if qt.queue(move |o| o.event(ev)).is_err() {
                    break;
                }
            }
        });
        let _ = std::thread::Builder::new().name("setup".into()).spawn(move || {
            let res = if testing() {
                fake_run(&tx, &cancel, opencode, ctx)
            } else {
                // (LocalLM's programs go into ~/local-llm/bin first, with the launcher: from a
                // bundle, the wizard is the install)
                setup::run_setup(&tx, &cancel, &Repaint::default(), opencode, ctx, ram_gb, true)
            };
            let _ = tx.send(SetupEvent::Done(res));
        });
        self.publish();
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The install is on row `i` now: the rows before it that ran are done.
    fn go_to(mut self: Pin<&mut Self>, i: usize) {
        let mut r = self.as_mut().rust_mut();
        let i = i.min(3);
        for j in 0..i {
            finish_row(&mut r.rows[j]);
        }
        r.at = i;
        let row = &mut r.rows[i];
        if row.state == "waiting" {
            row.state = "running".into();
            row.started = Some(Instant::now());
            row.detail.clear();
        }
    }

    fn event(mut self: Pin<&mut Self>, ev: SetupEvent) {
        if testing() {
            match &ev {
                SetupEvent::Step(s) => println!("setup: step {s}"),
                SetupEvent::Log(l) => println!("setup: log {l}"),
                SetupEvent::Done(Ok(_)) => println!("setup: done"),
                SetupEvent::Done(Err(e)) => println!("setup: failed {e}"),
                SetupEvent::Progress(..) => {}
            }
        }
        match ev {
            SetupEvent::Step(s) => {
                if let Some(i) = row_of_step(&s) {
                    self.as_mut().go_to(i);
                }
            }
            SetupEvent::Progress(p, d) => {
                let mut r = self.as_mut().rust_mut();
                let at = r.at;
                // the model's part of the whole is 0.14–0.92 (`setup::download_model`)
                if at == 2 && r.rows[2].state == "running" {
                    r.rows[2].frac = ((p as f64 - 0.14) / 0.78).clamp(0.0, 1.0);
                    if let Some(got) = saved_of(&d) {
                        r.saved = got;
                    }
                }
                if r.rows[at].state == "running" {
                    r.rows[at].detail = d;
                }
            }
            SetupEvent::Log(l) => {
                let mut r = self.as_mut().rust_mut();
                r.log.push(l);
                if r.log.len() > 80 {
                    r.log.remove(0);
                }
            }
            SetupEvent::Done(Ok(pair)) => {
                let mut r = self.as_mut().rust_mut();
                for row in r.rows.iter_mut() {
                    finish_row(row);
                }
                r.phase = "done".into();
                r.finished = Some(pair);
                r.took = r.began.map(|t| t.elapsed().as_secs());
                // (the scripted install puts nothing there: it says what the real one would)
                r.used = Some(if testing() { 36_400_000_000 } else { folder_size(&store::root()) });
            }
            SetupEvent::Done(Err(e)) => {
                let mut r = self.as_mut().rust_mut();
                let at = r.at;
                let row = &mut r.rows[at];
                if row.state == "running" {
                    row.state = "failed".into();
                    row.secs = row.started.map(|t| t.elapsed().as_secs());
                }
                r.phase = "error".into();
                r.error = e;
                // Try again looks at the room there is now
                let saved = r.saved;
                if let Some(m) = r.machine.as_mut() {
                    m.part = m.part.max(saved);
                    m.free = free();
                }
            }
        }
        self.publish();
    }

    fn apply(mut self: Pin<&mut Self>) -> bool {
        let Some((mut profile, ctx)) = self.finished.clone() else { return false };
        if testing() {
            // under test no local profile may use the model server's port
            profile.port = 39117;
        }
        let r = hub().ask(|reply| Msg::SetupDone { profile, ctx, reply }, Duration::from_secs(5));
        match r {
            Some(Ok(())) => {
                self.as_mut().said(QString::from("Setup is done: the model is ready to start."), false);
                true
            }
            Some(Err(e)) => {
                self.as_mut().said(QString::from(e.as_str()), true);
                false
            }
            None => false,
        }
    }

    fn context_choices(&self) -> QString {
        let list: Vec<Value> = CTX
            .iter()
            .map(|&(tokens, label, hint)| json!({"tokens": tokens, "label": format!("{label} tokens"), "hint": hint}))
            .collect();
        QString::from(Value::Array(list).to_string().as_str())
    }

    fn publish(mut self: Pin<&mut Self>) {
        let v = QString::from(self.view_json().to_string().as_str());
        if self.view != v {
            self.as_mut().rust_mut().view = v;
            self.as_mut().view_changed();
        }
    }

    /// `{phase, gpu: {name, tag, line, ok}, rows: [{key, title, state, detail, right, frac}],
    /// opencode, ctx, ctxLabel, foot, error, log, home}`
    fn view_json(&self) -> Value {
        let Some(m) = &self.machine else { return json!({"phase": "looking"}) };
        let gpu = match &m.gpu {
            Some((name, mib, _)) if m.blackwell => json!({
                "ok": true,
                "name": name,
                "tag": "RTX 50-series · Blackwell",
                "line": format!("{} GB of video memory. The model uses about 12 GB of it, and about 7 GB of RAM.", (*mib as f64 / 1024.0).round()),
            }),
            other => json!({
                "ok": false,
                "name": "No NVIDIA Blackwell GPU detected",
                "tag": "Unsupported GPU",
                "line": format!("The engine needs an RTX 50-series card. Found: {}.", match other {
                    Some((name, _, _)) => name.clone(),
                    None => "no NVIDIA card".into(),
                }),
            }),
        };
        let running = self.phase == "running";
        let rows: Vec<Value> = ROWS
            .iter()
            .enumerate()
            .map(|(i, (key, title))| {
                let row = &self.rows[i];
                let state = if row.state.is_empty() { "todo" } else { row.state.as_str() };
                let detail = match state {
                    "off" => "Left out: you can set it up later from Settings.".into(),
                    "todo" if i == 3 => "Optional. Wired to this model; your other providers stay as they are.".to_string(),
                    "todo" => ["The latest Linux x64 release, with its own Python environment.", "Self-contained libraries, kept inside the data folder.", "The model: uncensored, reads pictures, DFlash 2.", ""][i].to_string(),
                    "already" => "Already installed.".into(),
                    "waiting" => format!("Waiting for {}.", ["", "Basalt", "cuBLAS", "the model"][i.min(3)]),
                    "running" if row.detail.is_empty() => "Starting…".into(),
                    "running" => row.detail.clone(),
                    "done" => ["Installed, with its Python environment.", "Installed.", "Downloaded and checked.", "Installed and wired to this model."][i].into(),
                    "failed" => self.error.clone(),
                    _ => String::new(),
                };
                let size = if i == 2 { format!("{:.1} GiB", server::MODEL_FILE_BYTES as f64 / (1u64 << 30) as f64) } else { String::new() };
                let right = match state {
                    "running" | "failed" if row.frac >= 0.0 => format!("{:.0} %", row.frac * 100.0),
                    "done" if self.phase == "done" && i == 2 => format!("{size} · {}", took(row.secs.unwrap_or(0))),
                    "done" if self.phase == "done" => took(row.secs.unwrap_or(0)),
                    "done" => format!("done · {}", took(row.secs.unwrap_or(0))),
                    "todo" if i == 2 && m.blackwell => format!("{size} · resumable"),
                    "todo" if i == 2 => size,
                    _ => String::new(),
                };
                json!({"key": key, "title": title, "state": state, "detail": detail, "right": right, "frac": if running || state == "failed" { row.frac } else { -1.0 }})
            })
            .collect();
        let have = std::array::from_fn(|i| m.have[i] || self.rows[i].state == "done");
        let need = room_needed(have, self.opencode, m.part);
        let full = if matches!(self.phase.as_str(), "start" | "error") { too_full(need, m.free) } else { String::new() };
        let gb = |b: u64| b as f64 / 1e9;
        let foot = match self.phase.as_str() {
            "start" if need < 0.05 => format!("everything is here{}", m.free.map(|f| format!(" · {:.0} GB free on this disk", gb(f))).unwrap_or_default()),
            "start" => format!("needs {need:.0} GB{}", m.free.map(|f| format!(" · {:.0} GB free on this disk", gb(f))).unwrap_or_default()),
            "running" => "Downloads are kept: you can stop now and carry on any time.".into(),
            "error" if self.saved > 0 && self.rows[2].state == "failed" => format!("Nothing is lost: it carries on from {:.1} GiB.", self.saved as f64 / (1u64 << 30) as f64),
            "error" => "Nothing is lost: setup carries on from where it stopped.".into(),
            "done" => {
                let used = self.used.unwrap_or(0);
                let size = if used >= 1_000_000_000 { format!("{:.1} GB", gb(used)) } else { format!("{:.0} MB", used as f64 / 1e6) };
                format!("{size} in {} · took {}", crate::app::tilde(&store::root()), took_long(self.took.unwrap_or(0)))
            }
            _ => String::new(),
        };
        let ctx_label = CTX.iter().find(|c| c.0 == m.ctx).map(|c| format!("{} tokens", c.1)).unwrap_or_else(|| store::fmt_k(m.ctx));
        json!({
            "phase": self.phase,
            "gpu": gpu,
            "rows": rows,
            "opencode": self.opencode,
            "windows": platform::WINDOWS,
            "ctx": m.ctx,
            "ctxLabel": ctx_label,
            "foot": foot,
            "full": full,
            "error": self.error,
            "log": self.log.iter().rev().take(5).rev().cloned().collect::<Vec<_>>(),
            "home": crate::app::tilde(&store::root()),
        })
    }
}

/// The wizard's context sizes (the egui app's): tokens, label, who it's for.
const CTX: [(u64, &str, &str); 5] = [
    (32768, "32K", "under 12 GB of video memory"),
    (65536, "64K", "RTX 5070, 12 GB"),
    (131072, "128K", "RTX 5070 Ti, 16 GB and up"),
    (196608, "192K", "long sessions"),
    (262144, "256K", "the most"),
];

/// A row the install has gone past: done if it ran; one it never ran was there already.
fn finish_row(row: &mut Row) {
    match row.state.as_str() {
        "running" => {
            row.state = "done".into();
            row.secs = Some(row.started.map(|t| t.elapsed().as_secs()).unwrap_or(0));
            row.detail.clear();
            row.frac = -1.0;
        }
        "waiting" => row.state = "already".into(),
        _ => {}
    }
}

/// The row a step of the install is on: "2/5 · Installing Basalt engine…" → Basalt.
fn row_of_step(step: &str) -> Option<usize> {
    let n: usize = step.split('/').next()?.trim().parse().ok()?;
    Some(match n {
        1 | 2 => 0,
        3 => 1,
        4 => 2,
        _ => 3,
    })
}

/// The bytes a download's progress line says are saved: "Downloading · 13.2 of 32.0 GiB · …".
fn saved_of(detail: &str) -> Option<u64> {
    let rest = detail.split("Downloading · ").nth(1)?;
    let gib: f64 = rest.split(' ').next()?.parse().ok()?;
    Some((gib * (1u64 << 30) as f64) as u64)
}

/// "48 s", "19 min"
fn took(secs: u64) -> String {
    if secs < 120 { format!("{secs} s") } else { format!("{} min", (secs + 30) / 60) }
}

/// "21 minutes", "1 hour 5 minutes", "40 seconds"
fn took_long(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s} seconds"),
        s if s < 3600 => {
            let m = (s + 30) / 60;
            if m == 1 { "1 minute".into() } else { format!("{m} minutes") }
        }
        s => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

/// The bytes in a folder and under it (links not followed).
fn folder_size(dir: &std::path::Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file() {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

/// The room left on the data folder's disk (under test, `LLM_PANEL_QT_FAKE_SETUP_FREE` GB).
fn free() -> Option<u64> {
    let fake = std::env::var("LLM_PANEL_QT_FAKE_SETUP_FREE").ok().filter(|_| testing());
    match fake.and_then(|s| s.parse::<u64>().ok()) {
        Some(gb) => Some(gb * 1_000_000_000),
        None => platform::sys::disk_free(&store::root()),
    }
}

fn real_machine() -> Machine {
    // the engine's own look (`SetupWizard::new`): the card, RAM, what's there, the context size
    let w = setup::SetupWizard::new();
    Machine {
        blackwell: w.blackwell_ok,
        gpu: w.gpu,
        ram_gb: w.ram_gb,
        have: [w.has_basalt, w.has_cublas, w.has_model, w.has_opencode],
        free: free(),
        part: std::fs::metadata(store::root().join("models").join(format!("{}.part", server::MODEL_FILE))).map_or(0, |m| m.len()),
        ctx: w.ctx_size,
    }
}

/// Under test: a made-up card (an RTX 5070 Ti, or for `nogpu` an RTX 4070, which Basalt can't
/// use) and nothing installed. Nothing on the machine is asked but the disk's free space.
fn fake_machine() -> Machine {
    let gpu = if fake_setup() == "nogpu" { ("NVIDIA GeForce RTX 4070".to_string(), 12282, "8.9".to_string()) } else { ("NVIDIA GeForce RTX 5070 Ti".to_string(), 16303, "12.0".to_string()) };
    Machine {
        blackwell: setup::is_blackwell(&gpu.2, &gpu.0),
        gpu: Some(gpu),
        ram_gb: 64,
        have: [false; 4],
        free: free(),
        part: 0,
        ctx: 262144,
    }
}

/// Under test: the install, scripted. It sends what `run_setup` sends, in its order and with its
/// words, and touches nothing: no download, no install, no file. `fail` stops the model's
/// download at 41 %, as a lost connection would.
fn fake_run(tx: &Sender<SetupEvent>, cancel: &AtomicBool, opencode: bool, ctx: u64) -> Result<(ModelProfile, u64), String> {
    let fail = fake_setup() == "fail";
    let speed: f64 = std::env::var("LLM_PANEL_QT_FAKE_SETUP_SPEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let send = |ev: SetupEvent| {
        let _ = tx.send(ev);
    };
    let pause = |ms: u64| -> Result<(), String> {
        let end = Instant::now() + Duration::from_millis((ms as f64 / speed.max(0.01)) as u64);
        while Instant::now() < end {
            if cancel.load(Ordering::Relaxed) {
                return Err(setup::CANCELLED.into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    };
    send(SetupEvent::Log("Found uv: ~/.local/bin/uv (test: made up)".into()));
    send(SetupEvent::Step("2/5 · Installing Basalt engine…".into()));
    send(SetupEvent::Progress(0.06, "Fetching latest Basalt Linux x64 release…".into()));
    send(SetupEvent::Log("Fetching latest Basalt Linux x64 release…".into()));
    pause(900)?;
    send(SetupEvent::Log("Checksum verified.".into()));
    send(SetupEvent::Progress(0.08, "Syncing Basalt Python environment (uv sync)…".into()));
    send(SetupEvent::Log("Syncing Basalt Python environment (uv sync)…".into()));
    pause(1100)?;
    send(SetupEvent::Step("3/5 · Fetching CUDA 13 cuBLAS libraries…".into()));
    send(SetupEvent::Progress(0.11, "Downloading nvidia-cublas (CUDA 13) wheel…".into()));
    send(SetupEvent::Log("Downloading nvidia-cublas (CUDA 13) wheel…".into()));
    pause(1200)?;
    send(SetupEvent::Step("4/5 · Downloading Qwen4 35B-A3B Unbound (NVFP4)…".into()));
    send(SetupEvent::Log(format!("Downloading {} (~32.0 GiB, resumable)…", server::MODEL_FILE)));
    let total = server::MODEL_FILE_BYTES;
    // 28 MB/s, made up; 2 % a tick
    for pct in 0..=100u64 {
        let cur = total / 100 * pct;
        send(SetupEvent::Progress(0.14 + pct as f32 / 100.0 * 0.78, setup::download_detail(cur, total, 28.0)));
        if fail && pct == 41 {
            pause(400)?;
            return Err(format!("The download stopped: the connection was lost. {:.1} of {:.1} GiB are saved.", cur as f64 / (1u64 << 30) as f64, total as f64 / (1u64 << 30) as f64));
        }
        pause(if (38..=44).contains(&pct) { 450 } else { 60 })?;
    }
    send(SetupEvent::Step("5/5 · Configuring Basalt & OpenCode…".into()));
    send(SetupEvent::Progress(0.94, "Writing Basalt launcher and config…".into()));
    send(SetupEvent::Log(format!("Configured Basalt (ctx={ctx}, kv=int8, ple-io=ram, ram-cap=20GiB, vision=dynamic).")));
    if opencode {
        send(SetupEvent::Progress(0.96, "Installing OpenCode coding agent…".into()));
        send(SetupEvent::Log("Installing OpenCode…".into()));
        pause(900)?;
        send(SetupEvent::Log("OpenCode installed.".into()));
    }
    send(SetupEvent::Progress(1.0, "Setup complete! Ready to chat.".into()));
    let profile = ModelProfile {
        name: "Qwen4 35B Unbound".into(),
        is_remote: false,
        model: server::MODEL_FILE.into(),
        use_script: true,
        port: server::PORT,
        default_ctx: ctx,
        ..ModelProfile::default()
    };
    Ok((profile, ctx))
}

#[cfg(test)]
mod tests {
    use super::{room_needed, row_of_step, saved_of, too_full, took, took_long};

    #[test]
    fn an_install_that_wont_fit_on_the_disk_is_asked_about_first() {
        let all = room_needed([false; 4], true, 0);
        assert_eq!(format!("{all:.0}"), "36");
        assert!(too_full(all, Some(16_000_000_000)).starts_with("Setup needs about 36 GB, and this disk has 16 GB free."));
        assert_eq!(too_full(all, Some(40_000_000_000)), "");
        assert_eq!(too_full(all, None), "", "a disk that doesn't say isn't asked about");
        // most of the model is here already: what's left fits
        assert_eq!(too_full(room_needed([false; 4], true, 30_000_000_000), Some(16_000_000_000)), "");
        // the model is there: only the small parts are missing, whatever a stray part file holds
        assert!(room_needed([false, false, true, false], true, 30_000_000_000) > 1.0);
        assert_eq!(room_needed([true; 4], true, 0), 0.0);
    }

    #[test]
    fn the_installs_steps_land_on_the_designs_rows() {
        assert_eq!(row_of_step("1/5 · Installing uv Python manager…"), Some(0));
        assert_eq!(row_of_step("2/5 · Repairing Basalt engine…"), Some(0));
        assert_eq!(row_of_step("3/5 · Fetching CUDA 13 cuBLAS libraries…"), Some(1));
        assert_eq!(row_of_step("4/5 · Downloading Qwen4 35B-A3B Unbound (NVFP4)…"), Some(2));
        assert_eq!(row_of_step("5/5 · Configuring Basalt & OpenCode…"), Some(3));
        assert_eq!(row_of_step("Starting setup…"), None);
    }

    #[test]
    fn times_and_sizes_read_as_the_design_writes_them() {
        assert_eq!((took(48), took(21), took(19 * 60 + 10)), ("48 s".into(), "21 s".into(), "19 min".into()));
        assert_eq!(took_long(21 * 60), "21 minutes");
        assert_eq!(saved_of("Downloading · 13.2 of 32.0 GiB · 28 MB/s · about 11 minutes left"), Some((13.2 * (1u64 << 30) as f64) as u64));
        assert_eq!(saved_of("Fetching…"), None);
    }
}
