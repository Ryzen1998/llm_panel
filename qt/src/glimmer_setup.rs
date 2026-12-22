//! `GlimmerSetup`: the setup wizard's second page, Muse Glimmer 1.5 30B with its own engine, on the
//! engine's install (`setup::glimmer`). It says what the install needs of this computer before
//! anything is fetched, then shows its five parts as they're done.
//!
//! Under test (`LLM_PANEL_QT_FAKE`) nothing is looked at, downloaded or built: the computer is made up
//! and the install is a script (`LLM_PANEL_QT_FAKE_GLIMMER`: `ok`, `needs` (parts of the system are
//! missing), `installed`, `foreign` (somebody else's folder, not whole), `full` (no room), `fail` (the
//! model's download stops at 41 %)).
use crate::hub::{Msg, hub};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use llm_panel_engine::glimmer as engine;
use llm_panel_engine::setup::glimmer::{self as setup, Event, Machine, ROWS, Source, State};
use llm_panel_engine::setup::{CANCELLED, download_detail};
use llm_panel_engine::{platform, store};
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
        // Whether this system has it at all.
        #[qproperty(bool, offered, READ, CONSTANT)]
        // What the page shows: JSON (see `GlimmerSetupRust::view_json`).
        #[qproperty(QString, view, READ, NOTIFY)]
        type GlimmerSetup = super::GlimmerSetupRust;
    }

    impl cxx_qt::Threading for GlimmerSetup {}

    #[auto_cxx_name]
    extern "RustQt" {
        /// Looks at the folder and this computer again.
        #[qinvokable]
        fn look(self: Pin<&mut GlimmerSetup>);
        /// Starts the install, or carries on.
        #[qinvokable]
        fn begin(self: Pin<&mut GlimmerSetup>);
        /// Stops it (what's downloaded is kept).
        #[qinvokable]
        fn cancel(self: &GlimmerSetup);
    }
}

#[derive(Clone, Default)]
struct Row {
    /// "todo", "waiting", "running", "done", "failed"
    state: &'static str,
    detail: String,
    frac: f64,
    started: Option<Instant>,
    secs: u64,
}

struct Seen {
    state: State,
    machine: Machine,
    room: u64,
}

pub struct GlimmerSetupRust {
    offered: bool,
    view: QString,
    seen: Option<Seen>,
    /// "looking", "start", "running", "error", "done"
    phase: &'static str,
    rows: [Row; 5],
    at: usize,
    log: Vec<String>,
    error: String,
    cancel: Arc<AtomicBool>,
}

impl Default for GlimmerSetupRust {
    fn default() -> Self {
        Self { offered: !platform::WINDOWS, view: QString::from("{}"), seen: None, phase: "looking", rows: Default::default(), at: 0, log: vec![], error: String::new(), cancel: Default::default() }
    }
}

fn testing() -> bool {
    std::env::var_os("LLM_PANEL_QT_FAKE").is_some()
}

fn fake() -> String {
    std::env::var("LLM_PANEL_QT_FAKE_GLIMMER").unwrap_or_default()
}

fn look_now() -> Seen {
    if testing() {
        return fake_seen(&fake());
    }
    let dir = engine::folder();
    let state = setup::state(&dir);
    // (nvidia-smi and nvcc only when there's something to install)
    let machine = if state == State::Installed { Machine::default() } else { Machine::look() };
    Seen { room: setup::room_needed(&Source::real(), &dir), state, machine }
}

impl qobject::GlimmerSetup {
    fn look(mut self: Pin<&mut Self>) {
        if self.phase == "running" {
            return;
        }
        self.as_mut().rust_mut().phase = "looking";
        self.as_mut().publish();
        let qt = self.qt_thread();
        let _ = std::thread::Builder::new().name("glimmer-look".into()).spawn(move || {
            let seen = look_now();
            let _ = qt.queue(move |mut o| {
                if o.phase == "running" {
                    return;
                }
                let mut r = o.as_mut().rust_mut();
                r.seen = Some(seen);
                r.rows = std::array::from_fn(|_| Row { state: "todo", frac: -1.0, ..Row::default() });
                r.phase = "start";
                r.error.clear();
                r.log.clear();
                o.publish();
            });
        });
    }

    fn begin(mut self: Pin<&mut Self>) {
        let Some(s) = &self.seen else { return };
        if self.phase == "running" || !matches!(s.state, State::Absent | State::Begun) {
            return;
        }
        let plan = match setup::plan(&s.machine) {
            Ok(p) => p,
            Err(e) => {
                let mut r = self.as_mut().rust_mut();
                r.error = e;
                r.phase = "error";
                self.publish();
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut r = self.as_mut().rust_mut();
            r.cancel = cancel.clone();
            r.phase = "running";
            r.error.clear();
            r.log.clear();
            r.rows = std::array::from_fn(|_| Row { state: "waiting", frac: -1.0, ..Row::default() });
            r.at = 0;
        }
        let (tx, rx) = channel::<Event>();
        let qt = self.qt_thread();
        let _ = std::thread::Builder::new().name("glimmer-events".into()).spawn(move || {
            while let Ok(ev) = rx.recv() {
                if qt.queue(move |o| o.event(ev)).is_err() {
                    break;
                }
            }
        });
        let _ = std::thread::Builder::new().name("glimmer-setup".into()).spawn(move || {
            let r = if testing() { fake_run(&tx, &cancel) } else { setup::run(&Source::real(), &plan, &engine::folder(), &tx, &cancel) };
            let _ = tx.send(Event::Done(r));
        });
        self.publish();
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn event(mut self: Pin<&mut Self>, ev: Event) {
        {
            let mut r = self.as_mut().rust_mut();
            let at = r.at;
            match ev {
                Event::Row(i) => {
                    for row in r.rows.iter_mut().take(i) {
                        finish(row);
                    }
                    r.at = i.min(ROWS.len() - 1);
                    let row = &mut r.rows[i.min(ROWS.len() - 1)];
                    row.state = "running";
                    row.started = Some(Instant::now());
                }
                Event::Progress(f, d) => {
                    r.rows[at].frac = f;
                    r.rows[at].detail = d;
                }
                Event::Log(l) => {
                    r.log.push(l);
                    if r.log.len() > 80 {
                        r.log.remove(0);
                    }
                }
                Event::Done(Ok(())) => {
                    r.rows.iter_mut().for_each(finish);
                    r.phase = "done";
                    if let Some(s) = r.seen.as_mut() {
                        s.state = State::Installed;
                    }
                }
                Event::Done(Err(e)) => {
                    if r.rows[at].state == "running" {
                        r.rows[at].state = "failed";
                    }
                    r.phase = "error";
                    r.error = e;
                }
            }
        }
        if self.phase == "done" {
            hub().send(Msg::GlimmerDone);
        }
        self.publish();
    }

    fn publish(mut self: Pin<&mut Self>) {
        let v = QString::from(self.view_json().to_string().as_str());
        if self.view != v {
            self.as_mut().rust_mut().view = v;
            self.as_mut().view_changed();
        }
    }
}

fn finish(row: &mut Row) {
    if row.state != "done" {
        row.secs = row.started.map_or(0, |t| t.elapsed().as_secs());
        row.state = "done";
        row.frac = -1.0;
    }
}

/// What each part is, before it runs.
const WHAT: [&str; 5] = [
    "From its GitHub repository, at a fixed version.",
    "PyTorch and what the engine uses, in a folder of its own.",
    "Compiled on this computer. This takes a while.",
    "From Hugging Face, checked file by file.",
    "Three times the speed when there's room for it on the card.",
];

impl GlimmerSetupRust {
    /// `{phase, state: "installed"|"absent"|"begun"|"foreign", rows: [{key, title, state, detail, right,
    /// frac}], needs: [{key, name, state, detail, fix, link}], can, full, foot, error, foreign, log, home,
    /// engine, model, drafter}`
    fn view_json(&self) -> Value {
        let Some(s) = self.seen.as_ref().filter(|_| self.phase != "looking") else { return json!({"phase": "looking"}) };
        let gb = |b: u64| b as f64 / 1e9;
        let size = |b: u64| if b >= 1_000_000_000 { format!("{:.1} GB", gb(b)) } else if b > 0 { format!("{:.0} MB", b as f64 / 1e6) } else { String::new() };
        let sizes = setup::sizes(&Source::real());
        let rows: Vec<Value> = ROWS
            .iter()
            .enumerate()
            .map(|(i, (key, title))| {
                let row = &self.rows[i];
                let detail = match row.state {
                    "running" if row.detail.is_empty() => "Starting…",
                    "running" => &row.detail,
                    "waiting" => "Waiting.",
                    "done" => "Done.",
                    "failed" if self.error == CANCELLED => "Stopped.",
                    "failed" => "This didn't work.",
                    _ => WHAT[i],
                };
                let right = match row.state {
                    "running" | "failed" if row.frac >= 0.0 => format!("{:.0} %", row.frac * 100.0),
                    "running" | "failed" => String::new(),
                    "done" if row.secs >= 120 => format!("{} min", (row.secs + 30) / 60),
                    "done" if row.secs > 0 => format!("{} s", row.secs),
                    "done" => String::new(),
                    _ => size(sizes[i]),
                };
                json!({"key": key, "title": title, "state": row.state, "detail": detail, "right": right, "frac": if matches!(row.state, "running" | "failed") { row.frac } else { -1.0 }})
            })
            .collect();
        let needs = if s.state == State::Installed { vec![] } else { setup::needs(&s.machine) };
        let full = setup::no_room(s.room, s.machine.free).unwrap_or_default();
        let can = full.is_empty() && needs.iter().all(|n| n.state != "missing");
        let foot = match self.phase {
            "start" => format!("needs {:.0} GB{}", gb(s.room).ceil(), s.machine.free.map(|f| format!(" · {:.0} GB free on this disk", gb(f).floor())).unwrap_or_default()),
            "running" => "You can stop now and carry on any time.".into(),
            "error" => "What's here is kept: it carries on from where it stopped.".into(),
            _ => String::new(),
        };
        let (state, foreign) = match &s.state {
            State::Installed => ("installed", String::new()),
            State::Absent => ("absent", String::new()),
            State::Begun => ("begun", String::new()),
            State::Foreign(l) => ("foreign", setup::foreign_words(l)),
        };
        json!({
            "phase": self.phase,
            "state": state,
            "rows": rows,
            "needs": needs.iter().map(|n| json!({"key": n.key, "name": n.name, "state": n.state, "detail": n.detail, "fix": n.fix, "link": n.link})).collect::<Vec<_>>(),
            "can": can,
            "full": full,
            "foot": foot,
            "error": self.error,
            "foreign": foreign,
            "log": self.log.iter().rev().take(5).rev().collect::<Vec<_>>(),
            "home": format!("{}/{}", crate::app::tilde(&store::root()), engine::FOLDER),
            "engine": setup::ENGINE_URL,
            "model": setup::MODEL_URL,
            "drafter": setup::DRAFTER_URL,
        })
    }
}

/// Under test: a made-up computer.
fn fake_seen(how: &str) -> Seen {
    let whole = Machine {
        gpu: Some(("NVIDIA GeForce RTX 5070 Ti".into(), 16303, "12.0".into())),
        cuda: Some(("/opt/cuda".into(), (13, 5))),
        compiler: true,
        git: true,
        curl: true,
        uv: true,
        ffmpeg: true,
        distro: "arch".into(),
        free: Some(if how == "full" { 11_000_000_000 } else { 412_000_000_000 }),
    };
    let machine = if how == "needs" { Machine { cuda: None, compiler: false, uv: false, ffmpeg: false, ..whole } } else { whole };
    let state = match how {
        "installed" => State::Installed,
        "foreign" => State::Foreign(vec!["the built engine", "the drafter"]),
        _ => State::Absent,
    };
    Seen { state, machine, room: setup::room_needed(&Source::real(), std::path::Path::new("/nonexistent")) }
}

/// Under test: what the install sends, and nothing else.
fn fake_run(tx: &Sender<Event>, cancel: &AtomicBool) -> Result<(), String> {
    let speed: f64 = std::env::var("LLM_PANEL_QT_FAKE_SETUP_SPEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let pause = |ms: u64| {
        let end = Instant::now() + Duration::from_millis((ms as f64 / speed.max(0.01)) as u64);
        while Instant::now() < end {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.to_string());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    };
    let send = |e| {
        let _ = tx.send(e);
    };
    let src = Source::real();
    send(Event::Row(0));
    send(Event::Log(format!("Fetching the engine: {} at {}", setup::ENGINE_URL, &setup::ENGINE_COMMIT[..10])));
    pause(400)?;
    send(Event::Row(1));
    send(Event::Progress(-1.0, "Installing PyTorch, about 4 GB · 2 min 10 s".into()));
    send(Event::Log("Downloading torch (1.7GiB)".into()));
    pause(400)?;
    send(Event::Row(2));
    for i in 1..=8u32 {
        send(Event::Log(format!("[{i}/8] Building CXX object part{i}.o")));
        send(Event::Progress(f64::from(i) / 8.0, format!("Building · {} min 4 s", i + 1)));
        pause(150)?;
    }
    for (row, files) in [(3, &src.model_files), (4, &src.drafter_files)] {
        send(Event::Row(row));
        let total: u64 = files.iter().map(|f| f.bytes).sum();
        for pct in 0..=100u64 {
            send(Event::Progress(pct as f64 / 100.0, download_detail(total / 100 * pct, total, 28.0)));
            if row == 3 && pct == 41 && fake() == "fail" {
                pause(300)?;
                return Err("The download failed (exit status: 56): curl: (56) Recv failure: Connection reset by peer. What's here is kept: try again to carry on.".into());
            }
            pause(40)?;
        }
    }
    Ok(())
}
