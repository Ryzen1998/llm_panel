//! The Code screen (design/screens/code*.png): a coding agent at work in a project folder, on
//! DeepSeek Harness. The screen's state and rules are the engine's (`code_state.rs`, shared with
//! the egui app's Code screen); the agent is `dsh::Dsh` behind `agent::Engine`, with the same
//! `watch::Engine` the Running list reads (`running.rs`).
//!
//! A thread of its own (the Code thread) owns the state. The QObjects send it [`Msg`]s; it answers
//! through `CxxQtThread::queue`: the transcript's rows to [`CodeItems`] (only those that changed),
//! everything else as one JSON (`Code.state`), the processes to `ProcessListModel`.
//!
//! Lifecycle: opening the screen starts the agent's engine (and with it dsh); leaving it, the engine
//! goes once no task runs, and dsh stops when nothing it started still runs. Coming back puts the
//! session shown back on.
use crate::hub;
use crate::running::qobject::ProcessListModel;
use crate::session::{ServerAct, Status as Shown};
use cxx_qt::{CxxQtThread, CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};
use llm_panel_engine::agent::{self, AlwaysRule, ApprovalMode, DownReason, PermissionDecision, QuestionKind};
use llm_panel_engine::code_state::{self as cs, Act, CodeState, Env, Item, Kind, Out, Step, StepState};
use llm_panel_engine::dsh::{self, backend::Dsh, gate::Gate, mcp::Mcp, watch};
use llm_panel_engine::effort::Effort;
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::server::Status;
use llm_panel_engine::store::{self, ModelProfile, Settings};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        // Everything the screen shows but the transcript: JSON (see `state_json`).
        #[qproperty(QString, state, READ, NOTIFY)]
        type Code = super::CodeRust;

        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(i32, count, READ, NOTIFY)]
        type CodeItems = super::CodeItemsRust;
    }

    impl cxx_qt::Threading for Code {}
    impl cxx_qt::Initialize for Code {}
    impl cxx_qt::Threading for CodeItems {}
    impl cxx_qt::Initialize for CodeItems {}

    #[auto_cxx_name]
    extern "RustQt" {
        /// The screen is shown: the agent's engine starts (and with it DeepSeek Harness).
        #[qinvokable]
        fn open(self: Pin<&mut Code>);
        /// The screen was left: the engine goes once no task runs.
        #[qinvokable]
        fn left(self: Pin<&mut Code>);
        /// Something the user did: `name` and its arguments as JSON (see `act_of`).
        #[qinvokable]
        fn act(self: Pin<&mut Code>, name: &QString, args: &QString);
        /// What the composer holds now.
        #[qinvokable]
        fn set_input(self: Pin<&mut Code>, text: &QString);
        /// Ctrl+V in the composer: a copied picture or copied files go in as pictures (other files
        /// as their paths); false when the clipboard has neither (then the text pastes as usual).
        #[qinvokable]
        fn paste(self: Pin<&mut Code>) -> bool;
        /// Files picked with the paperclip or dropped: `file://` URLs, one per line.
        #[qinvokable]
        fn attach(self: Pin<&mut Code>, urls: &QString);
        /// For the quit prompt: JSON `{note, names}`: the Running list's line and what it would stop.
        #[qinvokable]
        fn quit_info(self: &Code) -> QString;
        /// Something to tell the user for a moment.
        #[qsignal]
        fn toast(self: Pin<&mut Code>, text: QString, bad: bool);
        /// Show this picture big (a data URL).
        #[qsignal]
        fn picture(self: Pin<&mut Code>, src: QString);
        /// Open the memory note (Settings › Memory).
        #[qsignal]
        fn memory_asked(self: Pin<&mut Code>);
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[inherit]
        fn begin_reset_model(self: Pin<&mut CodeItems>);
        #[inherit]
        fn end_reset_model(self: Pin<&mut CodeItems>);
        #[inherit]
        fn begin_insert_rows(self: Pin<&mut CodeItems>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        fn end_insert_rows(self: Pin<&mut CodeItems>);
        #[inherit]
        fn begin_remove_rows(self: Pin<&mut CodeItems>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        fn end_remove_rows(self: Pin<&mut CodeItems>);
        #[inherit]
        fn index(self: &CodeItems, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
        #[inherit]
        #[qsignal]
        fn data_changed(self: Pin<&mut CodeItems>, top_left: &QModelIndex, bottom_right: &QModelIndex, roles: &QList_i32);
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &CodeItems, index: &QModelIndex, role: i32) -> QVariant;
        #[qinvokable]
        #[cxx_override]
        fn role_names(self: &CodeItems) -> QHash_i32_QByteArray;
        #[qinvokable]
        #[cxx_override]
        fn row_count(self: &CodeItems, parent: &QModelIndex) -> i32;
    }
}

// ======================================================================= the Code thread

pub enum Msg {
    Wake,
    /// The chat thread's status: the model, its server, Think and memory.
    Status(Box<Shown>, Box<Settings>),
    Code(CxxQtThread<qobject::Code>),
    Items(CxxQtThread<qobject::CodeItems>),
    Procs(CxxQtThread<ProcessListModel>),
    Open,
    Left,
    Act(String, Value),
    Input(String),
    Files(Vec<PathBuf>),
    Pasted(Vec<u8>),
    /// The Running list's buttons.
    Running(RunAct),
    /// The pane's Terminal: run a command in the project, or stop the one running.
    TermRun(String),
    TermStop,
    /// Stops what runs (`stop`) or leaves it, then answers.
    Quit { done: Sender<()> },
}

pub enum RunAct {
    Stop(String),
    StopAll,
    Dismiss(String),
    ClearEnded,
    StopLeftover,
}

struct Hub {
    tx: Sender<Msg>,
}

static HUB: OnceLock<Hub> = OnceLock::new();
/// The Running list's engine: lives as long as the program (quitting without "Stop them" leaves
/// what runs running, as "from last time" rows at the next start).
static WATCH: OnceLock<Arc<watch::Engine>> = OnceLock::new();

/// The servers the Code screen's dsh is given.
static MCP: OnceLock<Arc<Mcp>> = OnceLock::new();

/// A client of the Code screen's dsh while it runs (Settings › Code agent › Limits).
pub fn dsh_client() -> Option<dsh::client::Client> {
    WATCH.get().and_then(|w| w.client())
}

/// The MCP page's Check through dsh (its mcp-manager's `probe`: connect, list the tools, close),
/// for a server the running dsh was given; `None` when dsh isn't running or doesn't have it.
pub fn dsh_probe(origin: &llm_panel_engine::mcp::Origin) -> Option<llm_panel_engine::mcp::Checked> {
    let name = MCP.get()?.servers().into_iter().find(|(_, g)| &g.origin == origin && !g.stopped).map(|(n, _)| n)?;
    let client = dsh_client()?;
    let failed = |m: String| llm_panel_engine::mcp::Checked { ok: false, server: None, tools: vec![], message: m };
    let r = client.call("mcpManager/probe", json!({"name": name}), Duration::from_secs(60)).and_then(dsh::client::inner);
    Some(match r {
        Err(e) => failed(format!("DeepSeek Harness couldn't check it: {e}")),
        Ok(v) if v["ok"] == true => llm_panel_engine::mcp::Checked {
            ok: true,
            server: v["serverInfo"]["name"].as_str().map(|n| match v["serverInfo"]["version"].as_str() {
                Some(ver) if !ver.is_empty() => format!("{n} {ver}"),
                _ => n.to_string(),
            }),
            tools: v["toolNames"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect()).unwrap_or_default(),
            message: String::new(),
        },
        Ok(v) => failed(match v["stage"].as_str() {
            Some(stage) => format!("{} (at {stage})", v["message"].as_str().unwrap_or("It didn't answer.")),
            None => v["message"].as_str().unwrap_or("It didn't answer.").to_string(),
        }),
    })
}
/// The quit prompt's line and names, kept current by the Code thread.
/// What the quit prompt lists of the agent's (`quit_info`): its live processes with the Running
/// list's roles (MCP servers' rows left out), the MCP servers' names, and the engine's note.
static QUIT: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);

pub fn send(m: Msg) {
    HUB.get_or_init(|| {
        let (tx, rx) = channel();
        let wake = tx.clone();
        std::thread::Builder::new().name("code".into()).spawn(move || run(rx, wake)).expect("the Code thread");
        Hub { tx }
    })
    .tx
    .send(m)
    .ok();
}

/// The chat thread's last status, for the Code thread when it starts.
static LAST: std::sync::Mutex<Option<(Shown, Settings)>> = std::sync::Mutex::new(None);

/// Called by the chat thread when its status changes.
/// `models`: what the agent's models come from (`Core::code_settings`), API keys and all: only this
/// program's own memory holds it.
pub fn status(st: &Shown, models: Settings) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((st.clone(), models.clone()));
    if let Some(h) = HUB.get() {
        let _ = h.tx.send(Msg::Status(Box::new(st.clone()), Box::new(models)));
    }
}

/// The models' settings the chat thread last told, for a start of dsh.
fn models_settings() -> Option<Settings> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, s)| s.clone())
}

/// At exit, whatever the quit prompt's answer: stops the agent and everything it started (its
/// processes, terminals and MCP servers end with it), waiting up to 20 s.
pub fn shutdown() {
    if let Some(h) = HUB.get() {
        let (tx, rx) = channel();
        if h.tx.send(Msg::Quit { done: tx }).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(25));
        }
    }
}

/// The program for LocalLM's own MCP server (`<program> jcode-mcp`): the `locallm` command beside
/// this program (no Qt, so it starts in a few milliseconds), else this program, which runs it too.
fn program() -> PathBuf {
    llm_panel_engine::programs::beside_me(llm_panel_engine::programs::COMMAND)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from(llm_panel_engine::programs::APP))
}

/// Under test (`LLM_PANEL_QT_FAKE`), the Code screen's dsh: the program `LLM_PANEL_DSH_PROGRAM`
/// (none: not installed), the scripted model of `tests/dsh/fake_llm.py` on `LLM_PANEL_QT_CODE_LLM`'s
/// port as a remote profile, and dsh's own HTTP through `LLM_PANEL_DSH_TEST_PROXY` (a dead port).
fn test_config(home: PathBuf) -> watch::Setup {
    let base = watch::Setup::for_panel(Repaint::default());
    let state_file = base.state_file.clone();
    watch::Setup {
        config: Box::new(move || {
            let port = std::env::var("LLM_PANEL_QT_CODE_LLM").ok().and_then(|p| p.parse::<u16>().ok()).unwrap_or(9);
            if port == 8080 {
                return Err("refusing: the test's model may not be on 127.0.0.1:8080".into());
            }
            let prof = ModelProfile { name: "Scripted coder".into(), is_remote: true, base_url: format!("http://127.0.0.1:{port}/v1"), model: "qwen4-unbound".into(), ..Default::default() };
            let mut cfg = match models_settings().filter(|_| crate::code_models::choice()) {
                Some(s) => {
                    let s = crate::code_models::as_given(&s);
                    dsh::run::Config::for_profiles(&llm_panel_engine::code_models::usable(&s), s.ctx)
                }
                None => dsh::run::Config::for_profile(&prof, 32768),
            };
            cfg.program = std::env::var_os("LLM_PANEL_DSH_PROGRAM").map(PathBuf::from).unwrap_or_else(dsh::program);
            if let Ok(proxy) = std::env::var("LLM_PANEL_DSH_TEST_PROXY") {
                for k in ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy", "ALL_PROXY"] {
                    cfg.env.push((k.to_string(), proxy.clone().into()));
                }
                for k in ["NO_PROXY", "no_proxy"] {
                    cfg.env.push((k.to_string(), "127.0.0.1,localhost,::1".into()));
                }
            }
            cfg.agents = None;
            Ok(cfg)
        }),
        home,
        state_file,
        repaint: Repaint::default(),
        mcp: None,
    }
}

struct Agent {
    watch: Arc<watch::Engine>,
    gate: Option<Arc<Gate>>,
    mcp: Arc<Mcp>,
    gate_err: Option<String>,
}

fn make_agent(repaint: Repaint) -> Agent {
    let home = dsh::code_home();
    let _ = std::fs::create_dir_all(&home);
    let _ = llm_panel_engine::platform::fs::set_mode(&home, 0o700);
    let (gate, gate_err) = match Gate::new(&home) {
        Ok(g) => (Some(g), None),
        Err(e) => (None, Some(e)),
    };
    let panel = gate.as_ref().map(|g| dsh::mcp::Panel { program: program(), socket: g.panel_address() });
    let mcp = Arc::new(Mcp::new(&home, panel));
    let _ = MCP.set(mcp.clone());
    let mut setup = if hub::testing() { test_config(home.clone()) } else { watch::Setup::for_panel(repaint.clone()) };
    setup.repaint = repaint;
    if let Some(g) = gate.clone() {
        setup = setup.with_patch(move || g.patch());
    }
    let setup = setup.with_mcp(mcp.clone());
    let watch = WATCH.get_or_init(|| Arc::new(watch::Engine::new(setup))).clone();
    Agent { watch, gate, mcp, gate_err }
}

/// What the screen's composer remembers between frames on its own (the egui view's part).
#[derive(Default)]
struct View {
    code: Option<CxxQtThread<qobject::Code>>,
    items: Option<CxxQtThread<qobject::CodeItems>>,
    procs: Option<CxxQtThread<ProcessListModel>>,
    rows: Vec<String>,
    state: String,
    /// The composer's text as the window last had it, and as this thread last told it.
    input_seen: String,
    input_seq: u64,
    procs_seq: u64,
    shown: Option<Shown>,
    settings: Settings,
    /// What the agent's models come from (`crate::code_models`).
    models: Settings,
    /// The chat thread was told that the local model works for the agent.
    busy: bool,
    /// When dsh was last asked to start again with other models.
    renewed: Option<Instant>,
    open: bool,
    console: Console,
}

fn run(rx: Receiver<Msg>, wake: Sender<Msg>) {
    let repaint = Repaint::new(move || {
        let _ = wake.send(Msg::Wake);
    });
    let agent = make_agent(repaint.clone());
    let (watch, gate, mcp, gate_err) = (agent.watch.clone(), agent.gate.clone(), agent.mcp.clone(), agent.gate_err.clone());
    let rules = dsh::code_home().join("approvals.json");
    let starter: cs::Starter = {
        let (watch, gate, mcp) = (watch.clone(), gate.clone(), mcp.clone());
        Box::new(move |_opts| match &gate {
            Some(g) => Box::new(Dsh::new(watch.clone(), g.clone(), rules.clone(), mcp.clone())),
            None => Box::new(NoGate(gate_err.clone().unwrap_or_default())),
        })
    };
    let settings = Settings::load();
    let mut st = CodeState::new(repaint, starter, settings.code_projects.clone(), &settings.code_modes, &settings.code_run);
    st.remote_ok = true;
    st.think = Effort::effective(settings.code_think, settings.code_effort);
    let (shown, models) = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone().unzip();
    let mut v = View { settings, shown, models: models.unwrap_or_default(), ..View::default() };
    let mut wake_at: Option<Instant> = None;
    loop {
        let wait = match wake_at {
            Some(at) => at.saturating_duration_since(Instant::now()).min(Duration::from_millis(1000)),
            None if st.running => Duration::from_millis(500),
            None => Duration::from_millis(1000),
        };
        let first = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let env = env(&v, &st);
        for m in first.into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            if let Msg::Quit { done } = m {
                v.console.stop();
                st.shutdown();
                watch.quit(Duration::from_secs(20));
                let _ = done.send(());
                return;
            }
            handle(&mut st, &mut v, &watch, &env, m);
        }
        v.console.poll();
        if v.console.dir.is_some() && v.console.dir != st.project {
            v.console.stop();
            v.console.dir = None;
        }
        st.term = cs::TermInfo { activity: v.console.activity, busy: v.console.running() };
        let env = env_now(&v, &st);
        crate::code_models::sync(&mut st, &v.models, v.shown.as_ref(), &watch.view());
        if v.open && crate::code_models::stale(&st, &v.models, v.shown.as_ref(), &watch.view()) && v.renewed.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            v.renewed = Some(Instant::now());
            // (the session shown comes back with the next engine)
            if watch.stop_idle() {
                park(&mut st);
                st.start_engine();
            }
        }
        if v.open {
            st.ensure_engine(&env);
        } else if st.engine.is_some() && !st.running && st.waiting().is_none() && st.open_question().is_none() && st.install.is_none() {
            park(&mut st);
        }
        st.pump(&env);
        if debug() {
            eprintln!("[code] items {} waiting {:?} running {} session {:?}", st.items.len(), st.waiting(), st.running, st.session);
        }
        // the next time the state wants a look (taken, so an old one never spins the loop)
        wake_at = st.take_wake().or(wake_at.filter(|t| *t > Instant::now()));
        outs(&mut st, &mut v);
        publish(&mut st, &mut v, &env);
        procs(&watch, &mut v);
        if st.uses_local() != v.busy {
            v.busy = !v.busy;
            hub::post(hub::Msg::CodeBusy(v.busy));
        }
    }
}

fn debug() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LLM_PANEL_DSH_LOG").is_ok_and(|v| !v.is_empty() && v != "0"))
}

fn env(v: &View, st: &CodeState) -> Env {
    env_now(v, st)
}

fn env_now(v: &View, _st: &CodeState) -> Env {
    let sh = v.shown.as_ref();
    let status = match sh.map(|s| s.server_state.as_str()) {
        Some("ready") => Status::Ready,
        Some("loading") => Status::Loading,
        Some("stopping") => Status::Stopping,
        Some("failed") => Status::Crashed,
        _ => Status::Stopped,
    };
    let port = sh.and_then(|s| s.server_address.rsplit(':').next().and_then(|p| p.parse().ok())).unwrap_or(8080);
    Env {
        status,
        n_ctx: sh.map(|s| s.context_tokens).unwrap_or(0),
        model_name: sh.map(|s| s.model_name.clone()).unwrap_or_default(),
        model_id: sh.map(|s| s.model_id.clone()).unwrap_or_default(),
        sizes: (0.0, 0.0, 0.0),
        sidebar_open: true,
        port,
        remote: sh.is_some_and(|s| s.remote),
        think: Effort::effective(v.settings.code_think, v.settings.code_effort),
        memory: sh.map(|s| s.memory).unwrap_or(v.settings.memory),
    }
}

/// The screen was left and nothing runs: the engine goes (the agent's sessions close, and dsh
/// stops once nothing it started runs); the session shown comes back with the screen.
fn park(st: &mut CodeState) {
    if let Some(sid) = st.session.take() {
        st.reattach = Some(sid);
    }
    st.engine = None;
    st.server = None;
    st.down = None;
    st.want_engine = false;
    st.effort = None;
    st.hist.clear();
}

fn handle(st: &mut CodeState, v: &mut View, watch: &Arc<watch::Engine>, env: &Env, m: Msg) {
    match m {
        Msg::Wake | Msg::Quit { .. } => {}
        Msg::Status(s, models) => {
            v.models = *models;
            if let Ok(f) = serde_json::from_str::<Value>(&s.settings) {
                if let Some(b) = f["code_think"].as_bool() {
                    v.settings.code_think = b;
                }
                if let Some(e) = f["code_effort"].as_str().and_then(Effort::parse) {
                    v.settings.code_effort = e;
                }
                if let Some(b) = f["memory"].as_bool() {
                    v.settings.memory = b;
                }
                // Settings › Code agent changes these too: the screen takes them as they are saved
                if let Ok(m) = serde_json::from_value::<BTreeMap<String, String>>(f["code_modes"].clone()) {
                    let modes: BTreeMap<String, ApprovalMode> =
                        m.iter().map(|(p, k)| (p.clone(), ApprovalMode::from_key(k))).filter(|(_, m)| *m != ApprovalMode::Ask).collect();
                    if modes != st.modes {
                        st.modes = modes;
                    }
                }
                if let Ok(r) = serde_json::from_value::<BTreeMap<String, String>>(f["code_run"].clone()) {
                    st.run_cmds = r;
                }
                if let Ok(p) = serde_json::from_value::<Vec<String>>(f["code_projects"].clone()) {
                    st.projects = p;
                }
            }
            v.shown = Some(*s);
        }
        Msg::Code(t) => {
            v.state.clear();
            v.code = Some(t);
        }
        Msg::Items(t) => {
            v.rows.clear();
            let _ = t.queue(|m| m.reset(Vec::new()));
            v.items = Some(t);
        }
        Msg::Procs(t) => {
            v.procs_seq = u64::MAX;
            v.procs = Some(t);
        }
        Msg::Open => {
            v.open = true;
            st.visible = true;
            watch.open();
            if st.engine.is_none() && st.reattach.is_some() {
                st.start_engine();
            }
        }
        Msg::Left => {
            v.open = false;
            st.visible = false;
        }
        Msg::Input(text) => {
            v.input_seen = text.clone();
            st.input = text;
        }
        Msg::Files(paths) => st.dropped(paths),
        Msg::Pasted(png) => {
            let tx = st.pic_tx();
            std::thread::spawn(move || {
                tx.send(cs::PicIn::made(store::image_attachment_from_bytes(&png, "pasted image.jpg".into())));
            });
            st.focus_input = true;
        }
        Msg::TermRun(cmd) => {
            if let Some(dir) = st.project.clone() {
                v.console.run(&cmd, &dir, st.repaint.clone());
            }
        }
        Msg::TermStop => v.console.stop(),
        Msg::Running(a) => match a {
            RunAct::Stop(id) => watch.stop(&id),
            RunAct::StopAll => watch.stop_all(),
            RunAct::Dismiss(id) => watch.dismiss(&id),
            RunAct::ClearEnded => watch.clear_ended(),
            RunAct::StopLeftover => watch.stop_leftover(),
        },
        Msg::Act(name, args) => {
            if let Some(a) = act_of(st, &name, &args) {
                st.act(a, env);
            }
        }
    }
}

/// A named act from the window, with its arguments.
fn act_of(st: &mut CodeState, name: &str, a: &Value) -> Option<Act> {
    let i = || a["i"].as_u64().unwrap_or(0) as usize;
    let s = |k: &str| a[k].as_str().unwrap_or_default().to_string();
    let files = || a["files"].as_array().map(|v| v.iter().filter_map(|f| f.as_str().map(String::from)).collect()).unwrap_or_default();
    Some(match name {
        "toggle" => Act::Toggle(i()),
        "showAll" => Act::ShowAll(i()),
        "thought" => Act::ToggleThought(i()),
        "allow" => Act::Answer(i(), PermissionDecision::Allow),
        "always" => Act::Answer(i(), PermissionDecision::AllowAlways),
        "deny" => Act::Answer(i(), PermissionDecision::Deny),
        "prompt" => Act::Prompt(s("text")),
        "openProject" => Act::OpenProject(s("dir")),
        "closeProject" => Act::CloseProject,
        "resume" => Act::Resume(s("id")),
        "newSession" => Act::NewSession,
        "compact" => Act::Compact,
        "rewind" => Act::Rewind,
        "undoRewind" => Act::UndoRewind,
        "startModel" => Act::StartModel,
        "retry" => Act::Retry,
        "send" => {
            st.input = s("text");
            Act::Send
        }
        "stop" => Act::Stop,
        "think" => Act::Think(Effort::parse(&s("level")).unwrap_or_default()),
        "revoke" => Act::Revoke(serde_json::from_value::<AlwaysRule>(a["rule"].clone()).ok()?),
        "mode" => Act::Mode(mode_of(&s("mode"))?),
        "model" => {
            st.pick_model(&s("part"), a["id"].as_str().filter(|s| !s.is_empty()).map(String::from));
            return None;
        }
        "planKey" => {
            if st.plan_key_ok() {
                st.toggle_plan();
            }
            return None;
        }
        "accept" => Act::Accept(files()),
        "reject" => Act::Reject(files()),
        "acceptAll" => Act::Accept(st.accept_all_files()),
        "rejectAll" => Act::Reject(st.reject_all_files()),
        "rejectAsk" => Act::RejectAsk(s("file")),
        "rejectCancel" => Act::RejectCancel,
        "reviewToggle" => Act::ReviewToggle(i()),
        "reviewAll" => Act::ReviewShowAll(i()),
        "reviewCollapse" => Act::ReviewCollapse,
        "mcpAllow" => Act::McpAnswer(true),
        "mcpDeny" => Act::McpAnswer(false),
        "mcpRefresh" => Act::CloseMcp,
        "memory" => Act::ToggleMemory,
        "editMemory" => Act::EditMemory,
        "choose" => Act::Choose(i(), a["n"].as_u64().unwrap_or(0) as usize),
        "answer" => {
            let text = s("text");
            st.answer_question(i(), &text);
            return None;
        }
        "buildIn" => Act::BuildIn(mode_of(&s("mode"))?),
        "build" => Act::Build(i()),
        "keepPlanning" => {
            st.input = s("text");
            Act::KeepPlanning(i())
        }
        "unpic" => Act::Unpic(i()),
        "openPic" => Act::OpenPic(i(), a["n"].as_u64().unwrap_or(0) as usize),
        "runCommand" => {
            st.save_run_command(&s("command"));
            return None;
        }
        "termRun" => {
            let cmd = s("command");
            send(Msg::TermRun(cmd));
            return None;
        }
        "termStop" => {
            send(Msg::TermStop);
            return None;
        }
        "systemTerminal" => {
            if let Some(dir) = st.project.clone() {
                if let Err(e) = llm_panel_engine::platform::term::open_system_terminal(std::path::Path::new(&dir)) {
                    st.out.push(Out::ToastErr(e));
                }
            }
            return None;
        }
        _ => return None,
    })
}

fn mode_of(s: &str) -> Option<ApprovalMode> {
    Some(match s {
        "ask" => ApprovalMode::Ask,
        "review" => ApprovalMode::Review,
        "turbo" => ApprovalMode::Turbo,
        "plan" => ApprovalMode::Plan,
        _ => return None,
    })
}

fn mode_key(m: ApprovalMode) -> &'static str {
    match m {
        ApprovalMode::Ask => "ask",
        ApprovalMode::Review => "review",
        ApprovalMode::Turbo => "turbo",
        ApprovalMode::Plan => "plan",
    }
}

/// What the state asks of the rest of the app.
fn outs(st: &mut CodeState, v: &mut View) {
    let setting = |k: &str, val: Value| hub::post(hub::Msg::Setting(k.into(), val));
    for o in st.take_out() {
        match o {
            Out::StartModel => hub::post(hub::Msg::Server(ServerAct::Start)),
            Out::Toast(t) => say(v, t, false),
            Out::ToastErr(t) => say(v, t, true),
            Out::Projects(p) => {
                v.settings.code_projects = p.clone();
                setting("code_projects", json!(p));
            }
            Out::ShowSidebar => {}
            Out::Think(e) => {
                e.pick(&mut v.settings.code_think, &mut v.settings.code_effort);
                setting("code_think", json!(v.settings.code_think));
                setting("code_effort", json!(v.settings.code_effort.key()));
            }
            Out::Models(plan, build) => {
                (v.models.code_plan_model, v.models.code_build_model) = (plan.clone(), build.clone());
                hub::post(hub::Msg::CodeModels(plan, build));
            }
            Out::Modes(m) => setting("code_modes", json!(m)),
            Out::ToggleMemory => {
                let on = v.shown.as_ref().map(|s| s.memory).unwrap_or(v.settings.memory);
                setting("memory", json!(!on));
            }
            Out::OpenMemory => {
                if let Some(t) = &v.code {
                    let _ = t.queue(|c| c.memory_asked());
                }
            }
            Out::RunCommands(m) => setting("code_run", json!(m)),
            Out::OpenImage(_, data) => {
                if let Some(t) = &v.code {
                    let src = format!("data:image/jpeg;base64,{data}");
                    let _ = t.queue(move |c| c.picture(QString::from(src.as_str())));
                }
            }
        }
    }
}

fn say(v: &View, text: String, bad: bool) {
    if let Some(t) = &v.code {
        let _ = t.queue(move |c| c.toast(QString::from(text.as_str()), bad));
    }
}

/// Sends what changed to the window.
fn publish(st: &mut CodeState, v: &mut View, env: &Env) {
    // the transcript: only the rows that changed
    let project = st.project.clone();
    // the agent's name heads its first item after each message of yours
    let mut need_head = false;
    // the model that wrote it, as the rows before it say (`Item::Model`)
    // (before the first such row in a session opened again, nobody noted who wrote them)
    let noted = st.items.iter().any(|it| matches!(it, Item::Model { .. })) || st.models.plan.is_some() || st.models.build.is_some();
    let mut who = if noted && !st.items.is_empty() { "Agent".to_string() } else { String::new() };
    let rows: Vec<String> = st
        .items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let mut r = row_json(i, it, project.as_deref());
            match it {
                Item::User { .. } => need_head = true,
                Item::Model { name, .. } => {
                    who = name.clone();
                    need_head = true;
                }
                Item::Thinking { .. } | Item::Text { .. } | Item::Step(_) => {
                    if std::mem::take(&mut need_head) {
                        r["head"] = json!(true);
                        r["who"] = json!(who);
                    }
                }
                _ => {}
            }
            r.to_string()
        })
        .collect();
    if rows != v.rows {
        if let Some(t) = &v.items {
            let keep = rows.iter().zip(&v.rows).take_while(|(a, b)| a == b).count();
            let tail: Vec<(usize, String)> = rows.iter().enumerate().skip(keep).map(|(i, r)| (i, r.clone())).collect();
            let n = rows.len();
            let _ = t.queue(move |m| m.update(keep, tail, n));
        }
        v.rows = rows;
    }
    // the composer's text, when the state changed it (Rewind, a picture's path, a send)
    if st.input != v.input_seen {
        v.input_seen = st.input.clone();
        v.input_seq += 1;
    }
    let state = state_json(st, v, env).to_string();
    if state != v.state {
        if let Some(t) = &v.code {
            let s = state.clone();
            let _ = t.queue(move |c| c.set_state(QString::from(s.as_str())));
        }
        v.state = state;
    }
    st.focus_input = false;
    st.blur_input = false;
    st.scroll_bottom = false;
    st.scroll_to_item = None;
}

fn procs(watch: &watch::Engine, v: &mut View) {
    let view = watch.view();
    if view.seq == v.procs_seq {
        return;
    }
    v.procs_seq = view.seq;
    let counts = view.counts();
    {
        let live = || view.rows.iter().filter(|r| r.status.live());
        let processes: Vec<Value> = live().filter(|r| r.mcp_server().is_none()).map(crate::running::row_json).collect();
        let mut servers: Vec<&str> = live().filter_map(|r| r.mcp_server()).collect();
        servers.dedup();
        *QUIT.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(json!({"note": view.quit_note().unwrap_or_default(), "processes": processes, "servers": servers}));
    }
    if let Some(t) = &v.procs {
        let rows = view.rows.clone();
        let extra = json!({
            "dsh": match &view.dsh { watch::DshState::Off => "off".to_string(), watch::DshState::Starting => "starting".into(), watch::DshState::Ready => "ready".into(), watch::DshState::Failed(w) => format!("failed: {w}") },
            "quitNote": view.quit_note().unwrap_or_default(),
            "leftoverNote": view.leftover_note().unwrap_or_default(),
            "stopAll": view.stop_all_shown(),
            "clearEnded": view.clear_ended_shown(),
            "servers": counts.servers,
            "failed": counts.failed,
            "taskRunning": view.task_running,
        })
        .to_string();
        let _ = t.queue(move |m| m.set_rows(rows, extra));
    }
}

fn secs_label(s: f64) -> String {
    if s < 10.0 {
        format!("{s:.1} s")
    } else if s < 60.0 {
        format!("{} s", s.round() as u64)
    } else {
        let s = s.round() as u64;
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn verb(s: &Step) -> &'static str {
    if cs::panel_kind(s).is_some() {
        return if cs::panel_kind(s) == Some(QuestionKind::Plan) { "plan" } else { "ask" };
    }
    match s.kind() {
        Kind::Read => "read",
        Kind::Edit => "edit",
        Kind::Write => {
            if s.diff.as_ref().is_some_and(|d| d.created) {
                "create"
            } else {
                "write"
            }
        }
        Kind::Patch => "patch",
        Kind::Run => "run",
        Kind::Search => "find",
        Kind::Todo => "plan",
        Kind::Web => "web",
        Kind::Mcp => "mcp",
        Kind::Other => {
            if s.name.contains("screenshot") {
                "shot"
            } else {
                "tool"
            }
        }
    }
}

fn diff_json(d: &cs::Diff, all: bool) -> Value {
    let cap = if all { usize::MAX } else { 80 };
    let lines: Vec<Value> = d
        .lines
        .iter()
        .take(cap)
        .map(|l| {
            json!({
                "k": match l.kind { cs::DKind::Hunk => "h", cs::DKind::Ctx => "c", cs::DKind::Add => "a", cs::DKind::Del => "d" },
                "o": l.old.map(|n| n as i64).unwrap_or(-1),
                "n": l.new.map(|n| n as i64).unwrap_or(-1),
                "t": l.text,
            })
        })
        .collect();
    json!({"lines": lines, "added": d.added, "removed": d.removed, "created": d.created, "more": d.lines.len().saturating_sub(lines.len())})
}

/// One transcript item, as the window draws it.
fn row_json(i: usize, it: &Item, project: Option<&str>) -> Value {
    match it {
        Item::User { text, pics, steer, queued } => json!({
            "i": i, "kind": "user", "text": text, "steer": steer, "queued": queued,
            "pics": pics.iter().map(|p| format!("data:{};base64,{}", p.mime, p.data)).collect::<Vec<_>>(),
        }),
        Item::Thinking { text, secs, live, t0, open } => json!({
            "i": i, "kind": "think", "text": text, "live": live, "open": open,
            "secs": secs.unwrap_or_else(|| t0.elapsed().as_secs_f64()).round() as u64,
        }),
        Item::Text { text, .. } => json!({"i": i, "kind": "text", "text": text}),
        Item::Note { icon, text, tone } => json!({"i": i, "kind": "note", "icon": icon.key(), "text": text, "tone": tone.key()}),
        Item::Model { name, goes_to } => json!({"i": i, "kind": "model", "name": name, "goesTo": goes_to}),
        Item::End { secs, ok, steps } => json!({
            "i": i, "kind": "end", "ok": ok,
            "text": format!("{} in {}{}", if *ok { "Done" } else { "Stopped" }, secs_label(*secs), if *steps > 0 { format!(" · {steps} step{}", if *steps == 1 { "" } else { "s" }) } else { String::new() }),
        }),
        Item::Step(s) => step_json(i, s, project),
    }
}

fn step_json(i: usize, s: &Step, project: Option<&str>) -> Value {
    let (_, label, target) = cs::step_label(s, project);
    let mut right = String::new();
    let mut tone = "";
    match s.state {
        StepState::Waiting => {
            right = "needs your OK".into();
            tone = "warn";
        }
        StepState::Denied => {
            right = if s.decision == Some(PermissionDecision::Deny) {
                "denied".into()
            } else if s.refused_in_plan() {
                "refused · Plan mode".into()
            } else {
                "not run".into()
            };
            tone = "faint";
        }
        StepState::Stopped => {
            right = if s.unfinished { "not finished".into() } else { "stopped".into() };
            tone = "faint";
        }
        StepState::Failed if s.kind() == Kind::Todo => tone = "faint",
        StepState::Failed => {
            let e = s.error.as_deref().unwrap_or("failed");
            right = e.strip_prefix("exit status: ").map(|c| format!("exit {c}")).unwrap_or_else(|| e.lines().next().unwrap_or("").chars().take(40).collect());
            tone = "err";
        }
        StepState::Running | StepState::Preparing => {
            right = s.t0.map(|t| secs_label(t.elapsed().as_secs_f64())).unwrap_or_default();
        }
        StepState::Done => {
            let mut parts = Vec::new();
            match s.kind() {
                Kind::Read => {
                    let n = s.output.lines().count();
                    if n > 0 {
                        parts.push(format!("{n} line{}", if n == 1 { "" } else { "s" }));
                    }
                }
                Kind::Todo => {
                    if let Some(t) = s.todos.as_ref().filter(|t| !t.is_empty()) {
                        let done = t.iter().filter(|x| matches!(x.status.as_str(), "completed" | "done")).count();
                        parts.push(format!("{done} of {} done", t.len()));
                    }
                }
                Kind::Run => {
                    if s.background.is_none() {
                        parts.push("exit 0".into());
                    }
                }
                _ => {}
            }
            if let Some(secs) = s.secs.filter(|v| *v >= 1.0) {
                parts.push(secs_label(secs));
            }
            right = parts.join(" · ");
        }
    }
    let ask = s.ask.as_ref().map(|a| json!({"kind": if a.kind == QuestionKind::Plan { "plan" } else { "question" }, "text": a.text, "options": a.options}));
    let quiet = matches!(s.state, StepState::Denied | StepState::Stopped);
    let diff = s.diff.as_ref().filter(|_| !quiet);
    json!({
        "i": i, "kind": "step",
        "verb": verb(s),
        "label": label,
        "target": target,
        "state": format!("{:?}", s.state).to_lowercase(),
        "right": right,
        "tone": tone,
        "open": s.open,
        "all": s.all,
        "details": cs::has_details(s) && s.state != StepState::Waiting,
        "added": diff.map(|d| d.added).unwrap_or(0),
        "removed": diff.map(|d| d.removed).unwrap_or(0),
        "diff": if s.open { s.diff.as_ref().map(|d| diff_json(d, s.all)) } else { None },
        "output": if s.open { s.output.chars().take(if s.all { 200_000 } else { 4000 }).collect::<String>() } else { String::new() },
        "dropped": s.dropped,
        "error": s.error,
        "todos": s.todos.as_ref().map(|t| t.iter().map(|x| json!({"text": x.content, "status": x.status})).collect::<Vec<_>>()),
        "bgRow": s.background.as_ref().map(|b| b.row_id.clone()).unwrap_or_default(),
        "bgText": s.background.as_ref().map(|b| b.text.clone()).unwrap_or_default(),
        "bgStatus": s.background.as_ref().map(|b| b.status.clone()).unwrap_or_default(),
        "reply": s.reply,
        "ask": ask,
    })
}

/// The card docked above the composer: an approval, a question, a plan.
fn card_json(st: &CodeState) -> Value {
    if let Some(i) = st.waiting() {
        if let Some(Item::Step(s)) = st.items.get(i) {
            let args = cs::call_args(s);
            let command = args["command"].as_str().or_else(|| args["cmd"].as_str()).unwrap_or("");
            let what = match s.kind() {
                Kind::Run => "run a command",
                Kind::Edit | Kind::Patch => "edit a file",
                Kind::Write => "write a file",
                Kind::Mcp => "use an MCP tool",
                _ if s.name.contains("screenshot") => "take a screenshot",
                _ => "use a tool",
            };
            let always = if s.reason.is_some() {
                None
            } else {
                AlwaysRule::for_call(&s.name, &s.input).map(|r| match r {
                    AlwaysRule::Edits => "Covers edits in this project, in this session.".to_string(),
                    AlwaysRule::Command { .. } => "Covers this exact command.".into(),
                    AlwaysRule::McpTool { tool } => format!("Covers {tool}, in this session."),
                })
            };
            let (_, label, target) = cs::step_label(s, st.project.as_deref());
            return json!({
                "kind": "approval", "i": i, "what": what,
                "description": s.description,
                "command": command,
                "label": label, "target": target,
                "reason": s.reason,
                "always": always,
                "diff": s.diff.as_ref().map(|d| diff_json(d, false)),
                "input": if command.is_empty() && s.diff.is_none() { serde_json::to_string_pretty(args).unwrap_or_default() } else { String::new() },
            });
        }
    }
    if let Some((i, kind)) = st.open_question() {
        if let Some(Item::Step(s)) = st.items.get(i) {
            if let Some(a) = &s.ask {
                return json!({
                    "kind": if kind == QuestionKind::Plan { "plan" } else { "question" },
                    "i": i, "text": a.text, "options": a.options,
                    "build": mode_key(st.build_mode()),
                    "with": crate::code_models::build_json(st),
                });
            }
        }
    }
    Value::Null
}

fn ago(at: Option<u64>) -> String {
    let Some(t) = at else { return String::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let d = now.saturating_sub(t);
    match d {
        0..60 => "now".into(),
        60..3600 => format!("{}m", d / 60),
        3600..86400 => format!("{}h", d / 3600),
        86400..604800 => format!("{}d", d / 86400),
        _ => format!("{}w", d / 604800),
    }
}

fn state_json(st: &CodeState, v: &View, env: &Env) -> Value {
    let name = |p: &str| std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string());
    let home = std::env::var("HOME").unwrap_or_default();
    let short = |p: &str| p.strip_prefix(&home).map(|r| format!("~{r}")).unwrap_or_else(|| p.to_string());
    let sessions: Vec<Value> = st
        .sessions_here()
        .iter()
        .map(|s| json!({"id": s.session_id, "title": s.title.clone().unwrap_or_else(|| "New session".into()), "when": ago(s.updated_at_ms.map(|ms| (ms / 1000).max(0) as u64)), "live": st.session.as_deref() == Some(s.session_id.as_str()) && st.running}))
        .collect();
    let review: Vec<Value> = st
        .review
        .rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            json!({
                "i": i, "path": r.change.path,
                "kind": match r.change.kind { llm_panel_engine::review::ChangeKind::Added => "added", llm_panel_engine::review::ChangeKind::Modified => "modified", llm_panel_engine::review::ChangeKind::Deleted => "deleted" },
                "added": r.diff.as_ref().map(|d| d.added).unwrap_or(0),
                "removed": r.diff.as_ref().map(|d| d.removed).unwrap_or(0),
                "canReject": r.change.can_reject, "yours": r.yours, "open": r.open,
                "diff": if r.open { r.diff.as_ref().map(|d| diff_json(d, r.all)) } else { None },
                "binary": r.diff.is_none(),
            })
        })
        .collect();
    // in Ask and Turbo, the changes of this session's steps: the Changes tab
    let mut changes: Vec<Value> = Vec::new();
    for it in st.items.iter().rev() {
        if let Item::Step(s) = it {
            if let (Some(d), StepState::Done) = (&s.diff, s.state) {
                let (_, _, target) = cs::step_label(s, st.project.as_deref());
                changes.push(json!({"path": target, "added": d.added, "removed": d.removed, "created": d.created, "diff": diff_json(d, false)}));
            }
        }
    }
    let down = st.down.as_ref().map(|(r, why)| {
        json!({
            "reason": match r { DownReason::NotInstalled => "notInstalled", DownReason::Unreachable => "unreachable", DownReason::Exited => "exited" },
            "text": why,
        })
    });
    let mcp_ask = st.mcp_ask.as_ref().map(|a| {
        json!({
            "dir": a.dir, "changed": a.changed,
            "servers": a.servers.iter().map(|p| json!({"name": p.server.name, "target": p.server.target(), "file": p.file})).collect::<Vec<_>>(),
        })
    });
    let rules: Vec<Value> = st
        .rules
        .iter()
        .map(|r| {
            json!({
                "rule": serde_json::to_value(r).unwrap_or(Value::Null),
                "text": match r { AlwaysRule::Edits => "Edits in this project".to_string(), AlwaysRule::Command { command } => command.clone(), AlwaysRule::McpTool { tool } => tool.clone() },
            })
        })
        .collect();
    let mcp_tools = st.session.as_ref().and_then(|s| st.mcp.ready.get(s)).map(|(n, _)| *n).unwrap_or(0);
    json!({
        "project": st.project,
        "projectName": st.project.as_deref().map(name),
        "projectShort": st.project.as_deref().map(short),
        "projects": st.projects.iter().map(|p| json!({"dir": p, "name": name(p), "short": short(p), "detail": st.project_detail(p)})).collect::<Vec<_>>(),
        "sessions": sessions,
        "session": st.session,
        "title": st.title,
        "running": st.running,
        "stopping": st.stopping,
        "compacting": st.compacting,
        "phase": st.phase,
        "since": st.turn_t0.map(|t| t.elapsed().as_secs()).unwrap_or(0),
        "ctxUsed": st.ctx_used.unwrap_or(0),
        "budget": st.budget.or(st.models.of(st.mode()).map(|m| m.context)).or(Some(env.n_ctx)).unwrap_or(0),
        "mode": mode_key(st.mode()),
        "buildMode": mode_key(st.build_mode()),
        "think": env.think.key(),
        "models": crate::code_models::json(st, env.think),
        "memory": env.memory,
        "rules": rules,
        "mcpOn": [st.mcp_on.0, st.mcp_on.1],
        "mcpTools": mcp_tools,
        "mcpBroken": st.mcp_broken,
        "mcpAsk": mcp_ask,
        "server": st.server,
        "engine": if st.engine.is_some() { "dsh" } else { "" },
        "down": down,
        "card": card_json(st),
        "input": st.input,
        "inputSeq": v.input_seq,
        "focus": st.focus_input,
        "scrollEnd": st.scroll_bottom,
        "pics": st.pics.iter().map(|p| format!("data:{};base64,{}", p.mime, p.data)).collect::<Vec<_>>(),
        "picsOnWay": st.pics_on_way,
        "takesPictures": st.takes_pictures(),
        "canSend": st.can_send(env),
        "modelOk": st.model_ok(env),
        "loading": st.loading(),
        "canUndo": st.undo.is_some(),
        "canRewind": st.items.iter().any(|it| matches!(it, Item::User { .. })) && !st.running,
        "canCompact": st.session.is_some() && !st.running && !st.compacting,
        "review": {"rows": review, "collapsed": st.review.collapsed, "confirm": st.review.confirm_reject, "idle": st.review_idle(), "termUsed": st.review.term_used},
        "changes": changes,
        "runCommand": st.run_command(),
        "runGuess": st.project.as_deref().map(|d| cs::guess_run_command(std::path::Path::new(d))).unwrap_or_default(),
        "term": v.console.json(),
        "modelName": st.models.of(st.mode()).map_or(env.model_name.clone(), |m| m.name.clone()),
        "modelReady": env.status == Status::Ready || env.remote,
        "visible": st.visible,
    })
}

// ======================================================================= the QObjects

#[derive(Default)]
pub struct CodeRust {
    state: QString,
}

impl cxx_qt::Initialize for qobject::Code {
    fn initialize(self: Pin<&mut Self>) {
        send(Msg::Code(self.qt_thread()));
    }
}

fn files_of(urls: &str) -> Vec<PathBuf> {
    urls.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let p = l.trim().strip_prefix("file://").unwrap_or(l.trim());
            PathBuf::from(percent_decode(p))
        })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl qobject::Code {
    pub fn set_state(mut self: Pin<&mut Self>, s: QString) {
        self.as_mut().rust_mut().state = s;
        self.as_mut().state_changed();
    }

    fn open(self: Pin<&mut Self>) {
        send(Msg::Open);
    }

    fn left(self: Pin<&mut Self>) {
        send(Msg::Left);
    }

    fn act(self: Pin<&mut Self>, name: &QString, args: &QString) {
        let args: Value = serde_json::from_str(&args.to_string()).unwrap_or(Value::Null);
        send(Msg::Act(name.to_string(), args));
    }

    fn set_input(self: Pin<&mut Self>, text: &QString) {
        send(Msg::Input(text.to_string()));
    }

    fn paste(self: Pin<&mut Self>) -> bool {
        let png = crate::start::ffi::clipboard_image_png();
        if !png.is_empty() {
            send(Msg::Pasted(png));
            return true;
        }
        let files: Vec<PathBuf> = crate::start::ffi::clipboard_files().lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect();
        if files.is_empty() {
            return false;
        }
        send(Msg::Files(files));
        true
    }

    fn attach(self: Pin<&mut Self>, urls: &QString) {
        let files = files_of(&urls.to_string());
        if !files.is_empty() {
            send(Msg::Files(files));
        }
    }

    fn quit_info(&self) -> QString {
        let q = QUIT.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| json!({"note": "", "processes": [], "servers": []}));
        QString::from(q.to_string().as_str())
    }
}

#[derive(Default)]
pub struct CodeItemsRust {
    count: i32,
    rows: Vec<(String, String)>,
}

const KIND: i32 = 256;
const ROW: i32 = 257;

impl cxx_qt::Initialize for qobject::CodeItems {
    fn initialize(self: Pin<&mut Self>) {
        send(Msg::Items(self.qt_thread()));
    }
}

fn kind_of_row(row: &str) -> String {
    serde_json::from_str::<Value>(row).ok().and_then(|v| v["kind"].as_str().map(String::from)).unwrap_or_default()
}

impl qobject::CodeItems {
    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some((kind, row)) = usize::try_from(index.row()).ok().and_then(|r| self.rows.get(r)) else { return QVariant::default() };
        match role {
            KIND => QVariant::from(&QString::from(kind.as_str())),
            ROW => QVariant::from(&QString::from(row.as_str())),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut h = QHash::<QHashPair_i32_QByteArray>::default();
        h.insert(KIND, QByteArray::from("kind"));
        h.insert(ROW, QByteArray::from("row"));
        h
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rows.len() as i32
    }

    fn reset(mut self: Pin<&mut Self>, rows: Vec<String>) {
        self.as_mut().begin_reset_model();
        self.as_mut().rust_mut().rows = rows.into_iter().map(|r| (kind_of_row(&r), r)).collect();
        self.as_mut().end_reset_model();
        self.as_mut().set_count_now();
    }

    fn set_count_now(mut self: Pin<&mut Self>) {
        let n = self.rows.len() as i32;
        if self.count != n {
            self.as_mut().rust_mut().count = n;
            self.as_mut().count_changed();
        }
    }

    /// Rows `keep..` are `tail` now, and there are `n`: rows whose kind is the same change in
    /// place, the rest come and go, so the list keeps where it was.
    fn update(mut self: Pin<&mut Self>, keep: usize, tail: Vec<(usize, String)>, n: usize) {
        let root = QModelIndex::default();
        let old = self.rows.len();
        if n < old {
            self.as_mut().begin_remove_rows(&root, n as i32, old as i32 - 1);
            self.as_mut().rust_mut().rows.truncate(n);
            self.as_mut().end_remove_rows();
        }
        for (i, row) in tail {
            let kind = kind_of_row(&row);
            if i < self.rows.len() {
                if self.rows[i].0 != kind {
                    // another kind of row: the delegate must be made again
                    self.as_mut().begin_remove_rows(&root, i as i32, i as i32);
                    self.as_mut().rust_mut().rows.remove(i);
                    self.as_mut().end_remove_rows();
                    self.as_mut().begin_insert_rows(&root, i as i32, i as i32);
                    self.as_mut().rust_mut().rows.insert(i, (kind, row));
                    self.as_mut().end_insert_rows();
                } else {
                    self.as_mut().rust_mut().rows[i] = (kind, row);
                    let at = self.index(i as i32, 0, &root);
                    self.as_mut().data_changed(&at, &at, &cxx_qt_lib::QList::<i32>::default());
                }
            } else {
                let at = self.rows.len() as i32;
                self.as_mut().begin_insert_rows(&root, at, at);
                self.as_mut().rust_mut().rows.push((kind, row));
                self.as_mut().end_insert_rows();
            }
        }
        let _ = keep;
        self.as_mut().set_count_now();
    }
}

/// The agent when the gate couldn't open: nothing runs, the screen says why.
struct NoGate(String);

impl agent::Backend for NoGate {
    fn name(&self) -> &'static str {
        "dsh"
    }

    fn run(self: Box<Self>, link: agent::Link) {
        link.emit(agent::Ev::EngineDown { reason: DownReason::Unreachable, message: format!("LocalLM couldn't open the coding agent's gate ({}), so the coding agent wasn't started.", self.0) });
    }
}

// ======================================================================= the pane's Terminal

/// What's kept of a command's output.
const CONSOLE_CAP: usize = 256 * 1024;
/// What the window is sent of it.
const CONSOLE_SHOWN: usize = 48 * 1024;

/// The pane's Terminal: the project's Run command (or another), in the user's shell, in the
/// project folder, in a process group of its own; what it prints, colours taken out. It isn't a
/// terminal emulator: a command that wants one (an editor, a pager) doesn't work in it.
#[derive(Default)]
struct Console {
    child: Option<std::process::Child>,
    out: Arc<std::sync::Mutex<String>>,
    cmd: String,
    dir: Option<String>,
    exit: Option<String>,
    started: Option<Instant>,
    /// Grows at each command run (Review mode's rule for files changed from the terminal).
    activity: u64,
}

impl Console {
    fn running(&self) -> bool {
        self.child.is_some()
    }

    fn run(&mut self, cmd: &str, dir: &str, repaint: Repaint) {
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            return;
        }
        self.stop();
        let shell = llm_panel_engine::platform::term::user_shell();
        let mut c = llm_panel_engine::platform::command(&shell);
        c.arg("-c").arg(format!("exec 2>&1; {cmd}")).current_dir(dir).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped());
        // what LLM Panel's dsh marks its own processes with stays out
        c.env_remove(dsh::run::MARK_ENV);
        self.out.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.cmd = cmd.clone();
        self.dir = Some(dir.to_string());
        self.exit = None;
        self.activity += 1;
        match llm_panel_engine::platform::proc::spawn_group(&mut c) {
            Ok(mut child) => {
                if let Some(mut so) = child.stdout.take() {
                    let out = self.out.clone();
                    std::thread::spawn(move || {
                        use std::io::Read;
                        let mut buf = [0u8; 8192];
                        loop {
                            match so.read(&mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    let text = strip_ansi(&String::from_utf8_lossy(&buf[..n]));
                                    let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
                                    o.push_str(&text);
                                    if o.len() > CONSOLE_CAP {
                                        let cut = o.ceil_char_boundary(o.len() - CONSOLE_CAP / 2);
                                        o.replace_range(..cut, "");
                                    }
                                    drop(o);
                                    repaint.request_repaint();
                                }
                            }
                        }
                        repaint.request_repaint();
                    });
                }
                self.started = Some(Instant::now());
                self.child = Some(child);
            }
            Err(e) => self.exit = Some(format!("couldn't start: {e}")),
        }
    }

    fn poll(&mut self) {
        if let Some(c) = self.child.as_mut() {
            if let Ok(Some(status)) = c.try_wait() {
                let secs = self.started.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
                self.exit = Some(match status.code() {
                    Some(0) => format!("exited after {}", secs_label(secs)),
                    Some(n) => format!("exited with code {n} after {}", secs_label(secs)),
                    None => format!("stopped after {}", secs_label(secs)),
                });
                self.child = None;
                self.activity += 1;
            }
        }
    }

    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let pid = c.id() as i32;
            llm_panel_engine::platform::proc::signal_group(pid, llm_panel_engine::platform::Sig::Term);
            let end = Instant::now() + Duration::from_secs(2);
            while Instant::now() < end {
                if let Ok(Some(_)) = c.try_wait() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            llm_panel_engine::platform::proc::signal_group(pid, llm_panel_engine::platform::Sig::Kill);
            let _ = c.wait();
            self.exit = Some("stopped".into());
            self.activity += 1;
        }
    }

    fn json(&self) -> Value {
        let o = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let from = o.ceil_char_boundary(o.len().saturating_sub(CONSOLE_SHOWN));
        json!({"running": self.running(), "cmd": self.cmd, "text": &o[from..], "exit": self.exit, "cut": from > 0})
    }
}

/// A command's output without its colours and cursor moves (CSI and OSC sequences).
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\u{1b}' => match it.peek() {
                Some('[') => {
                    it.next();
                    while let Some(&n) = it.peek() {
                        it.next();
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    it.next();
                    while let Some(n) = it.next() {
                        if n == '\u{7}' {
                            break;
                        }
                        if n == '\u{1b}' {
                            it.next();
                            break;
                        }
                    }
                }
                _ => {
                    it.next();
                }
            },
            '\r' => {
                if it.peek() != Some(&'\n') {
                    // a line drawn over itself: keep the last drawing
                    if let Some(p) = out.rfind('\n') {
                        out.truncate(p + 1);
                    } else {
                        out.clear();
                    }
                }
            }
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_redraws_leave_the_output() {
        assert_eq!(strip_ansi("\u{1b}[1;32mok\u{1b}[0m done\n"), "ok done\n");
        assert_eq!(strip_ansi("\u{1b}]0;title\u{7}hi"), "hi");
        assert_eq!(strip_ansi("10%\r50%\r100%\n"), "100%\n");
    }

    #[test]
    fn dropped_file_urls_become_paths() {
        assert_eq!(files_of("file:///home/a/My%20Pic.png\n\nfile:///tmp/x"), vec![PathBuf::from("/home/a/My Pic.png"), PathBuf::from("/tmp/x")]);
    }

    #[test]
    fn a_session_line_says_how_long_ago() {
        assert_eq!(ago(None), "");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert_eq!(ago(Some(now - 3 * 86400)), "3d");
        assert_eq!(ago(Some(now - 120)), "2m");
    }
}
