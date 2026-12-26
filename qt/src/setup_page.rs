//! `Setup`: the setup page, on the engine's setup as one (`setup::all`): which models, the coding agent and
//! OpenCode, what's missing for them on this computer, and the install with one progress. The window shows
//! it at the first run (`all::first_page`) and from Settings › Setup wizard…; the Code screen installs the
//! agent alone through it (`install_agent`).
//!
//! Under test (`LLM_PANEL_QT_FAKE`) nothing is looked at, downloaded or installed: the computer and the install
//! are made up. `LLM_PANEL_QT_FAKE_SETUP` holds words with commas between: `ok`; `fail` (Qwen4's download stops at
//! 41 %); `nogpu`, `small` (12 GB), `old` (RTX 4090); `needs` (CUDA, a compiler, Node.js; there once HOME/fixed is),
//! `oldnode`, `ubuntu`, `gentoo`; `foreign` (somebody else's Glimmer); `qwen`, `glimmer`, `agent` (here already);
//! `_SPEED`; `_FREE` (GB). Only `LLM_PANEL_QT_FAKE=own` runs the real one, on the tests' sources and in a
//! network of its own (`main.rs`).
use crate::hub::{Msg, hub};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use llm_panel_engine::setup::all::{self, Choice, Ev, Look, Part, Sources};
use llm_panel_engine::setup::{self, CANCELLED, agent, glimmer};
use llm_panel_engine::store::{self, ModelProfile};
use llm_panel_engine::server;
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
        // The window opens on the page (under test: when LLM_PANEL_QT_FAKE_SETUP says something).
        #[qproperty(bool, first_run, READ, CONSTANT)]
        // What the page shows: JSON (see `SetupRust::view_json`).
        #[qproperty(QString, view, READ, NOTIFY)]
        type Setup = super::SetupRust;
    }

    impl cxx_qt::Threading for Setup {}

    #[auto_cxx_name]
    extern "RustQt" {
        /// The page opens: from the start, unless an install runs. `also`: a part to tick ("glimmer"), or "".
        #[qinvokable]
        fn open(self: Pin<&mut Setup>, also: &QString);
        /// Looks at this computer again; what's ticked stays.
        #[qinvokable]
        fn look(self: Pin<&mut Setup>);
        /// Ticks a part, or not.
        #[qinvokable]
        fn choose(self: Pin<&mut Setup>, part: &QString, on: bool);
        /// Qwen4's context size.
        #[qinvokable]
        fn set_context(self: Pin<&mut Setup>, tokens: i32);
        /// Starts the install, or carries on.
        #[qinvokable]
        fn begin(self: Pin<&mut Setup>);
        /// The coding agent alone (the Code screen).
        #[qinvokable]
        fn install_agent(self: Pin<&mut Setup>);
        /// Stops the install (what's downloaded is kept).
        #[qinvokable]
        fn cancel(self: &Setup);
        /// The first run ends without an install: LocalLM still gets its place in the app menu.
        #[qinvokable]
        fn skip(self: Pin<&mut Setup>);
        /// The context sizes on offer: JSON `[{tokens, label, hint}]`.
        #[qinvokable]
        fn context_choices(self: &Setup) -> QString;
        /// Something to tell the user for a moment.
        #[qsignal]
        fn said(self: Pin<&mut Setup>, text: QString, bad: bool);
    }
}

#[derive(Clone, Default)]
struct Row {
    /// "", "waiting", "running", "done", "stopped", "failed"
    state: &'static str,
    detail: String,
    frac: f64,
    started: Option<Instant>,
    secs: u64,
}

pub struct SetupRust {
    first_run: bool,
    view: QString,
    seen: Option<Look>,
    choice: Choice,
    /// To tick once the computer was looked at.
    also: Option<Part>,
    /// "start", "running", "error", "done"
    phase: &'static str,
    /// In the order of `Part::ALL`.
    rows: [Row; 5],
    /// What the install that runs, or ran last, is for.
    doing: Choice,
    log: Vec<String>,
    cancel: Arc<AtomicBool>,
}

impl Default for SetupRust {
    fn default() -> Self {
        Self {
            first_run: if real() { all::first_page() } else { !fake("") },
            view: QString::from("{}"),
            seen: None,
            choice: Choice::default(),
            also: None,
            phase: "start",
            rows: Default::default(),
            doing: Choice::default(),
            log: vec![],
            cancel: Default::default(),
        }
    }
}

/// The computer is really looked at, and the install is the real one.
fn real() -> bool {
    std::env::var("LLM_PANEL_QT_FAKE").map_or(true, |f| f == "own")
}

/// Under test: whether the made-up computer is of this kind ("": nothing was said).
fn fake(word: &str) -> bool {
    std::env::var("LLM_PANEL_QT_FAKE_SETUP").unwrap_or_default().split(',').any(|w| w == word)
}

fn sources() -> Result<Sources, String> {
    if real() { Sources::here() } else { Ok(Sources::real()) }
}

fn part(key: &str) -> Option<Part> {
    Part::ALL.into_iter().find(|p| p.key() == key)
}

fn at(p: Part) -> usize {
    Part::ALL.iter().position(|x| *x == p).unwrap_or(0)
}

impl qobject::Setup {
    fn open(mut self: Pin<&mut Self>, also: &QString) {
        if self.phase != "running" {
            let mut r = self.as_mut().rust_mut();
            r.also = part(&also.to_string());
            r.seen = None;
            r.choice = Choice::default();
            r.phase = "start";
            r.rows = Default::default();
            r.log.clear();
            self.as_mut().publish();
        }
        self.look();
    }

    fn look(self: Pin<&mut Self>) {
        self.look_then(|_| {});
    }

    fn look_then(self: Pin<&mut Self>, then: impl FnOnce(Pin<&mut Self>) + Send + 'static) {
        if self.phase == "running" {
            return;
        }
        let qt = self.qt_thread();
        // (nvidia-smi, nvcc and node take a moment: not on the window's thread)
        let _ = std::thread::Builder::new().name("setup-look".into()).spawn(move || {
            let seen = match sources() {
                Ok(src) if real() => Ok(Look::now(&src)),
                Ok(_) => Ok(fake_look()),
                Err(e) => Err(e),
            };
            let _ = qt.queue(move |mut o| {
                if o.phase == "running" {
                    return;
                }
                let mut seen = match seen {
                    Ok(l) => l,
                    Err(e) => return o.said(QString::from(e.as_str()), true),
                };
                let mut r = o.as_mut().rust_mut();
                match &r.seen {
                    None => {
                        r.choice = seen.first_choice();
                        if let Some(p) = r.also.take() {
                            r.choice.set(p, true);
                        }
                    }
                    // (a made-up install leaves nothing to find)
                    Some(was) if !real() => seen.here = was.here,
                    _ => {}
                }
                r.seen = Some(seen);
                o.as_mut().publish();
                then(o);
            });
        });
    }

    fn choose(mut self: Pin<&mut Self>, key: &QString, on: bool) {
        if self.phase == "running" {
            return;
        }
        if let Some(p) = part(&key.to_string()) {
            self.as_mut().rust_mut().choice.set(p, on);
            self.publish();
        }
    }

    fn set_context(mut self: Pin<&mut Self>, tokens: i32) {
        if let Some(n) = u64::try_from(tokens).ok().filter(|n| *n >= 4096) {
            self.as_mut().rust_mut().choice.ctx = n;
            self.publish();
        }
    }

    fn begin(self: Pin<&mut Self>) {
        let Some(l) = &self.seen else { return };
        let c = l.possible(&self.choice);
        if !l.blocked(&c) {
            self.start(c, Choice::default());
        }
    }

    fn install_agent(self: Pin<&mut Self>) {
        // (looked at first: Node.js may have come since)
        self.look_then(|o| {
            let Some(l) = &o.seen else { return };
            let c = l.possible(&Choice { agent: true, ..Choice::default() });
            if !l.blocked(&c) {
                let rest = l.unfinished.clone().unwrap_or_default();
                o.start(c, rest);
            }
        });
    }

    fn start(mut self: Pin<&mut Self>, c: Choice, rest: Choice) {
        if self.phase == "running" {
            return;
        }
        let src = match sources() {
            Ok(s) => s,
            Err(e) => return self.said(QString::from(e.as_str()), true),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut r = self.as_mut().rust_mut();
            r.cancel = cancel.clone();
            r.phase = "running";
            r.log.clear();
            r.rows = std::array::from_fn(|i| Row { state: if c.has(Part::ALL[i]) { "waiting" } else { "" }, ..Row::default() });
            r.doing = c.clone();
        }
        let (tx, rx) = channel::<Ev>();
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
            if real() {
                all::run(&c, &rest, &src, &tx, &cancel);
            } else {
                fake_run(&c, &tx, &cancel);
            }
        });
        self.publish();
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn skip(self: Pin<&mut Self>) {
        if !real() {
            return;
        }
        let qt = self.qt_thread();
        let _ = std::thread::Builder::new().name("setup-self".into()).spawn(move || {
            if setup::install_self_once() {
                let _ = qt.queue(|o| o.said(QString::from("LocalLM is in your app menu now. Settings › Setup wizard installs a model later."), false));
            }
        });
    }

    fn event(mut self: Pin<&mut Self>, ev: Ev) {
        let testing = std::env::var_os("LLM_PANEL_QT_FAKE").is_some();
        let mut r = self.as_mut().rust_mut();
        match ev {
            Ev::Began(p) => {
                let row = &mut r.rows[at(p)];
                row.state = "running";
                row.started = Some(Instant::now());
            }
            Ev::At(p, f, d) => {
                let row = &mut r.rows[at(p)];
                row.frac = f.clamp(0.0, 1.0);
                row.detail = d;
            }
            Ev::Log(l) => {
                if testing {
                    println!("setup: log {l}");
                }
                r.log.push(l);
                if r.log.len() > 80 {
                    r.log.remove(0);
                }
            }
            Ev::Ended(p, res) => {
                if testing {
                    println!("setup: ended {} {res:?}", p.key());
                }
                let row = &mut r.rows[at(p)];
                row.secs = row.started.map_or(0, |t| t.elapsed().as_secs());
                match res {
                    Ok(()) => {
                        row.state = "done";
                        r.choice.set(p, false);
                        if let Some(l) = r.seen.as_mut() {
                            l.here[at(p)] = true;
                        }
                    }
                    Err(e) if e == CANCELLED => {
                        row.state = "stopped";
                        row.detail = "Stopped. What's here is kept.".into();
                    }
                    Err(e) => {
                        row.state = "failed";
                        row.detail = e;
                    }
                }
            }
            Ev::Qwen(mut profile, ctx) => {
                if !real() {
                    // under test no local profile may use the model server's port
                    profile.port = 39117;
                }
                // (at once: LocalLM may be closed while the rest is installed)
                let (reply, answer) = channel();
                hub().send(Msg::SetupDone { profile, ctx, reply });
                let qt = self.qt_thread();
                let _ = std::thread::Builder::new().name("setup-profile".into()).spawn(move || {
                    if let Ok(Err(e)) = answer.recv_timeout(Duration::from_secs(10)) {
                        let _ = qt.queue(move |o| o.said(QString::from(e.as_str()), true));
                    }
                });
            }
            Ev::Glimmer => hub().send(Msg::GlimmerDone),
            Ev::Finished => {
                let fine = r.rows.iter().all(|w| matches!(w.state, "" | "done"));
                r.phase = if fine { "done" } else { "error" };
                for row in r.rows.iter_mut().filter(|w| w.state == "waiting") {
                    row.state = "";
                }
                // the room there is now, and what may have come meanwhile
                self.as_mut().look();
            }
        }
        self.publish();
    }

    fn context_choices(&self) -> QString {
        let list: Vec<Value> = CTX.iter().map(|&(tokens, label, hint)| json!({"tokens": tokens, "label": format!("{label} tokens"), "hint": hint})).collect();
        QString::from(Value::Array(list).to_string().as_str())
    }

    fn publish(mut self: Pin<&mut Self>) {
        let v = QString::from(self.view_json().to_string().as_str());
        if self.view != v {
            self.as_mut().rust_mut().view = v;
            self.as_mut().view_changed();
        }
    }
}

/// Qwen4's context sizes: tokens, label, who it's for.
const CTX: [(u64, &str, &str); 5] = [
    (32768, "32K", "under 12 GB of video memory"),
    (65536, "64K", "RTX 5070, 12 GB"),
    (131072, "128K", "RTX 5070 Ti, 16 GB and up"),
    (196608, "192K", "long sessions"),
    (262144, "256K", "the most"),
];

impl SetupRust {
    /// `{phase, card, parts: [{key, title, state, on, can, detail, right}], needs: [{name, detail, fix, link, page}], command,
    /// blocked, empty, foot, full, frac, log, home, ctx, ctxLabel, models (one is here), possible (one can be had),
    /// terms, engine, model, agent: {here, node (what's missing: detail, fix, link), state, detail, frac}}`
    fn view_json(&self) -> Value {
        let Some(l) = &self.seen else { return json!({"phase": "looking"}) };
        let gb = |b: u64| b as f64 / 1e9;
        let c = l.possible(if self.phase == "running" { &self.doing } else { &self.choice });
        let parts: Vec<Value> = Part::ALL
            .into_iter()
            .zip(&self.rows)
            // (its own programs are copied in a blink: only worth a row when that fails)
            .filter(|(p, row)| *p != Part::Own || row.state == "failed")
            // (what wasn't chosen would look as if it still waited)
            .filter(|(p, row)| self.phase != "running" && self.phase != "done" || !row.state.is_empty() || l.has(*p))
            .map(|(p, row)| {
                let refused = l.refused(p);
                let state = match row.state {
                    "" if l.has(p) => "already",
                    "" if !refused.is_empty() => "refused",
                    "" => "todo",
                    s => s,
                };
                let detail = match state {
                    "running" if row.detail.is_empty() => "Starting…",
                    "running" | "stopped" | "failed" => &row.detail,
                    "waiting" => "Waiting for its turn.",
                    "refused" => &refused,
                    _ => p.what(),
                };
                let right = match state {
                    "running" => format!("{:.0} %", row.frac * 100.0),
                    "done" => took(row.secs),
                    "already" => "installed".into(),
                    "todo" | "stopped" => size(p.size()),
                    _ => String::new(),
                };
                json!({"key": p.key(), "title": p.name(), "state": state, "on": c.has(p), "can": matches!(state, "todo" | "stopped") || state == "failed" && p != Part::Own, "detail": detail, "right": right})
            })
            .collect();
        let need = |n: &glimmer::Need| json!({"name": n.name, "detail": n.detail, "fix": n.fix, "link": n.link, "page": match n.link { "" => "", agent::NODE_URL => "Node.js's page", glimmer::GIT_URL => "Git's page", glimmer::BUILD_TOOLS_URL => "Microsoft's installer", _ => "NVIDIA's page" }});
        let asks = self.phase != "running" && self.phase != "done";
        let missing = if asks { l.missing(&c) } else { vec![] };
        let room = l.room_for(&c);
        let full = if asks { glimmer::no_room(room, l.machine.free).unwrap_or_default() } else { String::new() };
        let free = l.machine.free.map(|f| format!(" · {:.0} GB free on this disk", gb(f).floor())).unwrap_or_default();
        let foot = match self.phase {
            "running" => "You can stop, or close LocalLM, and carry on any time.".into(),
            "done" => String::new(),
            _ if c.is_empty() => "nothing chosen".into(),
            _ => format!("needs {:.0} GB{free}", gb(room).ceil()),
        };
        let card = l.machine.gpu.as_ref().map_or("No NVIDIA card found".into(), |(n, mib, _)| format!("{n} · {:.0} GB", *mib as f64 / 1024.0));
        let ctx = self.choice.ctx;
        let node = l.node.need(&l.machine.distro);
        let own = &self.rows[at(Part::Agent)];
        let possible = [Part::Qwen, Part::Glimmer].iter().any(|p| l.has(*p) || l.refused(*p).is_empty());
        json!({
            "phase": self.phase,
            "card": format!("{card} · {} GB of memory", l.ram_gb),
            "parts": parts,
            "needs": missing.iter().map(need).collect::<Vec<_>>(),
            "command": l.command(&c),
            "blocked": l.blocked(&c),
            "empty": c.is_empty(),
            "foot": foot,
            "full": full,
            "frac": self.whole(),
            "log": self.log.iter().rev().take(4).rev().collect::<Vec<_>>(),
            "home": crate::app::tilde(&store::root()),
            "ctx": ctx,
            "ctxLabel": CTX.iter().find(|c| c.0 == ctx).map(|c| format!("{} tokens", c.1)).unwrap_or_else(|| store::fmt_k(ctx)),
            "models": l.has(Part::Qwen) || l.has(Part::Glimmer),
            "possible": possible,
            "terms": asks && c.glimmer,
            "engine": glimmer::ENGINE_URL,
            "model": glimmer::MODEL_URL,
            "agent": {
                "here": l.has(Part::Agent),
                "refused": l.refused(Part::Agent),
                "node": if node.state == "missing" { need(&node) } else { Value::Null },
                "state": own.state,
                "detail": own.detail,
                "frac": own.frac,
            },
        })
    }

    /// How far the whole install is, each part counting by its size.
    fn whole(&self) -> f64 {
        let (mut all, mut done) = (0.0, 0.0);
        for (p, row) in Part::ALL.into_iter().zip(&self.rows).filter(|(p, _)| self.doing.has(*p)) {
            let w = p.size().max(1) as f64;
            all += w;
            done += w * match row.state {
                "done" | "failed" | "stopped" => 1.0,
                "running" => row.frac,
                _ => 0.0,
            };
        }
        if all > 0.0 { done / all } else { 0.0 }
    }
}

fn size(b: u64) -> String {
    if b >= 10_000_000_000 {
        format!("{:.0} GB", b as f64 / 1e9)
    } else {
        format!("{:.1} GB", b as f64 / 1e9)
    }
}

/// "48 s", "19 min"
fn took(secs: u64) -> String {
    if secs < 120 { format!("{secs} s") } else { format!("{} min", (secs + 30) / 60) }
}

/// Under test: a made-up computer. Nothing on this one is asked.
fn fake_look() -> Look {
    let gpu = |n: &str, mib, cap: &str| Some((format!("NVIDIA GeForce {n}"), mib, cap.to_string()));
    let needs = fake("needs") && !std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join("fixed").exists();
    let machine = glimmer::Machine {
        gpu: if fake("nogpu") {
            None
        } else if fake("small") {
            gpu("RTX 5070", 12227, "12.0")
        } else if fake("old") {
            gpu("RTX 4090", 24564, "8.9")
        } else {
            gpu("RTX 5070 Ti", 16303, "12.0")
        },
        cuda: (!needs).then(|| ("/opt/cuda".into(), if fake("old") { (12, 8) } else { (13, 5) })),
        compiler: !needs,
        git: true,
        curl: true,
        uv: true,
        ffmpeg: true,
        distro: if fake("ubuntu") { "ubuntu debian" } else if fake("gentoo") { "gentoo" } else { "arch" }.into(),
        free: Some(std::env::var("LLM_PANEL_QT_FAKE_SETUP_FREE").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(412) * 1_000_000_000),
    };
    let node = if needs { agent::Node::Missing } else if fake("oldnode") { agent::Node::Old("22.4.0".into()) } else { agent::Node::Ok("26.15.0".into()) };
    let mut l = Look::made_up(machine, node);
    l.here = [false, fake("qwen"), fake("glimmer"), fake("agent"), false];
    if fake("foreign") {
        l.glimmer = glimmer::State::Foreign(vec!["the built engine", "the drafter"]);
    }
    l
}

/// Under test: what the install sends, and nothing else.
fn fake_run(c: &Choice, tx: &Sender<Ev>, cancel: &AtomicBool) {
    let speed: f64 = std::env::var("LLM_PANEL_QT_FAKE_SETUP_SPEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let send = |e| {
        let _ = tx.send(e);
    };
    let pause = |ms: u64| {
        let end = Instant::now() + Duration::from_millis((ms as f64 / speed.max(0.01)) as u64);
        while Instant::now() < end && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if cancel.load(Ordering::Relaxed) { Err(CANCELLED.to_string()) } else { Ok(()) }
    };
    let download = |p: Part, from: f64, to: f64, total: u64, stop: Option<u64>| {
        for pct in 0..=100u64 {
            send(Ev::At(p, from + (to - from) * pct as f64 / 100.0, setup::download_detail(total / 100 * pct, total, 28.0)));
            if stop == Some(pct) {
                pause(300)?;
                return Err("Model download failed (exit status: 56): curl: (56) Recv failure: Connection reset by peer".to_string());
            }
            pause(40)?;
        }
        Ok(())
    };
    for p in Part::ALL.into_iter().filter(|p| c.has(*p)) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        send(Ev::Began(p));
        let r = (|| match p {
            Part::Own => {
                send(Ev::Log("LocalLM is in the app menu.".into()));
                Ok(())
            }
            Part::Qwen => {
                for (f, l) in [(0.06, "Fetching latest Basalt Linux x64 release…"), (0.09, "Running uv sync --locked…"), (0.11, "Downloading nvidia-cublas (CUDA 13) wheel…")] {
                    send(Ev::Log(l.into()));
                    send(Ev::At(p, f, l.into()));
                    pause(500)?;
                }
                download(p, 0.14, 0.92, server::MODEL_FILE_BYTES, fake("fail").then_some(41))?;
                let profile = ModelProfile { name: server::MODEL_NAME.into(), model: server::MODEL_FILE.into(), use_script: true, port: server::PORT, default_ctx: c.ctx, ..ModelProfile::default() };
                send(Ev::Qwen(profile, c.ctx));
                Ok(())
            }
            Part::Glimmer => {
                send(Ev::Log(format!("Fetching the engine: {} at {}", glimmer::ENGINE_URL, &glimmer::ENGINE_COMMIT[..10])));
                pause(300)?;
                send(Ev::At(p, 0.05, "Installing PyTorch, about 4 GB · 2 min 10 s".into()));
                pause(500)?;
                for i in 1..=8u32 {
                    send(Ev::Log(format!("[{i}/8] Building CXX object part{i}.o")));
                    send(Ev::At(p, 0.2 + f64::from(i) * 0.015, format!("Building · {} min 4 s", i + 1)));
                    pause(150)?;
                }
                download(p, 0.32, 1.0, glimmer::sizes(&glimmer::Source::real())[3], None)?;
                send(Ev::Glimmer);
                Ok(())
            }
            Part::Agent | Part::OpenCode => {
                for i in (0..=667u32).step_by(35) {
                    send(Ev::At(p, f64::from(i) / 667.0, format!("Downloading · {i} of 667 packages")));
                    pause(60)?;
                }
                Ok(())
            }
        })();
        send(Ev::Ended(p, r));
    }
    send(Ev::Finished);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_is_counted_by_size() {
        let mut s = SetupRust { doing: Choice { qwen: true, agent: true, ..Choice::default() }, ..Default::default() };
        assert_eq!(s.whole(), 0.0);
        s.rows[at(Part::Qwen)] = Row { state: "running", frac: 0.5, ..Row::default() };
        let half = s.whole();
        assert!(half > 0.47 && half < 0.5, "{half}");
        s.rows[at(Part::Qwen)].state = "done";
        s.rows[at(Part::Own)].state = "done";
        assert!(s.whole() > 0.95 && s.whole() < 1.0);
        s.rows[at(Part::Agent)].state = "done";
        assert_eq!(s.whole(), 1.0);
    }

    #[test]
    fn times_and_sizes_read_well() {
        assert_eq!((took(48), took(19 * 60 + 10)), ("48 s".into(), "19 min".into()));
        assert_eq!((size(860_000_000), size(35_984_000_000)), ("0.9 GB".into(), "36 GB".into()));
    }
}
