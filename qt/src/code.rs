//! The Code screen (design/screens/code*.png): a coding agent at work in a project folder, on
//! DeepSeek Harness. The screen's state and rules are the engine's (`code_state.rs`); the agent is `dsh::Dsh` behind `agent::Engine`, with the same
//! `watch::Engine` the Running list reads (`running.rs`).
//!
//! A thread of its own (the Code thread) owns the state. The QObjects send it [`Msg`]s; it answers
//! through `CxxQtThread::queue`: the transcript's rows to [`CodeItems`] (only those that changed),
//! everything else as one JSON (`Code.state`), the processes to `ProcessListModel`.
//!
//! Lifecycle: opening the screen starts the agent's engine (and with it dsh); leaving it, the engine
//! goes once no task runs, and dsh stops when nothing it started still runs. Coming back puts the
//! session shown back on.
use crate::code_rows::{self as rows, List, Op, Row};
use crate::hub;
use crate::markdown::{self, Look};
use crate::rows::Colours;
use crate::running::qobject::ProcessListModel;
use crate::session::{ServerAct, Status as Shown, rest};
use cxx_qt::{CxxQtThread, CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};
use llm_panel_engine::review::Doubt;
use llm_panel_engine::agent_use::AgentUse;
use llm_panel_engine::agent::{self, AlwaysRule, ApprovalMode, DownReason, PermissionDecision, QuestionKind};
use llm_panel_engine::code_state::{self as cs, Act, CodeState, Env, Item, Kind, Out};
use llm_panel_engine::dsh::{self, backend::Dsh, gate::Gate, mcp::Mcp, watch};
use llm_panel_engine::effort::Effort;
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::server::Status;
use llm_panel_engine::store::{self, ModelProfile, Settings};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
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
        // What the screen shows but the transcript, the changes, Review and the composer's
        // pictures: JSON (see `state_json`).
        #[qproperty(QString, state, READ, NOTIFY)]
        // Review's files, with the open ones' diffs: JSON (see `Reviewed`).
        #[qproperty(QString, review, READ, NOTIFY)]
        // The pictures in the composer: a JSON array of data URLs.
        #[qproperty(QString, pics, READ, NOTIFY)]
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
        /// Fills this list from now on: "transcript", or "changes" (the Changes tab's).
        #[qinvokable]
        fn show(self: Pin<&mut CodeItems>, list: &QString);
        /// The colours and fonts of the words' rich text (`Prose.look`), before `show`.
        #[qinvokable]
        fn set_look(self: Pin<&mut CodeItems>, json: &QString);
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
        /// The composer's words are now `now`, where they were `was`.
        #[qsignal]
        fn words(self: Pin<&mut Code>, was: QString, now: QString);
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
    /// The MCP page saved something.
    Servers,
    /// The chat thread's status: the model, its server, Think and memory.
    Status(Box<Shown>, Box<Settings>),
    Code(CxxQtThread<qobject::Code>),
    /// A list of the window's: the transcript, or (true) the changes.
    Items(bool, CxxQtThread<qobject::CodeItems>),
    Procs(CxxQtThread<ProcessListModel>),
    Look(Look),
    Open,
    Left,
    Act(String, Value),
    Input(String),
    Files(Vec<PathBuf>),
    Pasted(Vec<u8>),
    /// The Running list's buttons.
    Running(RunAct),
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
/// for a server the running dsh was given; `None` when dsh isn't running or doesn't have it (or not
/// yet, as it is now: the list changed a moment ago).
pub fn dsh_probe(origin: &llm_panel_engine::mcp::Origin) -> Option<llm_panel_engine::mcp::Checked> {
    let mcp = MCP.get().filter(|m| !m.settling())?;
    let name = mcp.servers().into_iter().find(|(_, g)| &g.origin == origin && !g.stopped).map(|(n, _)| n)?;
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

/// Has the Code thread look again now (the terminal's shell started, ended or got busy).
pub fn nudge() {
    if let Some(h) = HUB.get() {
        let _ = h.tx.send(Msg::Wake);
    }
}

/// The MCP page changed the user's list or an answer: the Code screen and its agent take it in.
pub fn servers_changed() {
    if let Some(h) = HUB.get() {
        let _ = h.tx.send(Msg::Servers);
    }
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

/// The program for LocalLM's own MCP server (`<program> code-mcp`): the `locallm` command beside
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
            cfg.agents = llm_panel_engine::memory::for_prompt(&store::Settings::load());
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
    let mut setup = if hub::scripted() { test_config(home.clone()) } else { watch::Setup::for_panel(repaint.clone()) };
    setup.repaint = repaint;
    if let Some(g) = gate.clone() {
        setup = setup.with_patch(move || g.patch());
    }
    let setup = setup.with_mcp(mcp.clone());
    let watch = WATCH.get_or_init(|| Arc::new(watch::Engine::new(setup))).clone();
    Agent { watch, gate, mcp, gate_err }
}

/// What the screen's composer remembers between frames on its own.
#[derive(Default)]
struct View {
    /// The project's git branch, for which project, and when it was read.
    branch: Option<String>,
    branch_of: Option<String>,
    branch_at: Option<Instant>,
    code: Option<CxxQtThread<qobject::Code>>,
    items: Option<CxxQtThread<qobject::CodeItems>>,
    changes: Option<CxxQtThread<qobject::CodeItems>>,
    procs: Option<CxxQtThread<ProcessListModel>>,
    /// What the window's lists were last made from.
    transcript: List,
    changed: List,
    state: String,
    /// What the window's `review` and `pics` were last made from.
    reviewed: Option<Reviewed>,
    pics: Vec<cs::Pic>,
    /// When the turn started, on the clock (its `Instant`, and that in ms since 1970).
    turn: Option<(Instant, u64)>,
    /// The project's guessed Run command, and when it was looked for.
    guess: Option<(String, Instant, String)>,
    pace: Pace,
    /// [`pressing`] as the window last had it.
    pressing: (bool, bool, bool),
    /// For `with_blocks`: the window's look, once it said it, and the growing message's colours.
    look: Option<Look>,
    colours: (usize, Colours),
    /// The composer's text as the window last had it, and as this thread last told it.
    input_seen: String,
    procs_seq: u64,
    shown: Option<Shown>,
    settings: Settings,
    /// What the agent's models come from (`crate::code_models`).
    models: Settings,
    /// How many times this thread has written settings: a status from before the last one doesn't
    /// have it, so what it says of them is old.
    wrote: u64,
    /// When dsh was last asked to start again with other models.
    renewed: Option<Instant>,
    open: bool,
    term: crate::terminal::Shown,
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
        Box::new(move || match &gate {
            _ if let Some(script) = crate::code_script::wanted() => Box::new(script),
            Some(g) => Box::new(Dsh::new(watch.clone(), g.clone(), rules.clone(), mcp.clone())),
            None => Box::new(NoGate(gate_err.clone().unwrap_or_default())),
        })
    };
    let settings = Settings::load();
    let mut st = CodeState::new(repaint, starter, settings.code_projects.clone(), &settings.code_modes, &settings.code_run);
    st.think = Effort::effective(settings.code_think, settings.code_effort);
    let (shown, models) = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone().unzip();
    let mut v = View { settings, shown, models: models.unwrap_or_default(), ..View::default() };
    let mut wake_at: Option<Instant> = None;
    loop {
        let most = if crate::terminal::lively() { 100 } else if st.running { 500 } else { 1000 };
        let wait = match wake_at {
            Some(at) => at.saturating_duration_since(Instant::now()).min(Duration::from_millis(most)),
            None => Duration::from_millis(most),
        };
        let first = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let env = env(&v, &st);
        // what the user did, or another part of the app said, shows at once; what the agent streams
        // is joined into one update a frame
        let mut now = false;
        for m in first.into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            if let Msg::Quit { done } = m {
                crate::terminal::shutdown();
                st.shutdown();
                watch.quit(Duration::from_secs(20));
                // (nothing of the agent's writes any more: what its task changed can be listed)
                st.end_review(Duration::from_secs(4));
                let _ = done.send(());
                return;
            }
            now |= !matches!(m, Msg::Wake);
            handle(&mut st, &mut v, &watch, &env, m);
            words(&st, &mut v);
        }
        if v.open && (v.branch_of != st.project || v.branch_at.is_none_or(|t| t.elapsed() > Duration::from_secs(2))) {
            v.branch = st.project.as_deref().and_then(|p| git_branch(std::path::Path::new(p)));
            v.branch_of = st.project.clone();
            v.branch_at = Some(Instant::now());
        }
        v.term = crate::terminal::sync(st.project.as_deref(), st.run_command());
        st.term = cs::TermInfo { activity: v.term.activity, busy: v.term.busy };
        let env = env_now(&v, &st);
        note(&st, &v, &watch);
        crate::code_models::sync(&mut st, &v.models, v.shown.as_ref(), &watch.view());
        if v.open && crate::code_models::stale(&st, &v.models, v.shown.as_ref(), &watch.view()) && v.renewed.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
            v.renewed = Some(Instant::now());
            // (the session shown comes back with the next engine)
            if watch.stop_idle() {
                park(&mut st);
                st.start_engine();
            }
        }
        if v.open || st.waits.is_some() {
            st.ensure_engine(&env);
        } else if st.engine.is_some() && st.quiet() && st.waiting().is_none() && st.open_question().is_none() {
            park(&mut st);
        }
        st.pump(&env);
        if st.waits.is_some() {
            submit(&mut st, &v, &watch, &env, None);
        }
        words(&st, &mut v);
        if st.engine.is_none() {
            let now = watch.view();
            st.commands_ended(&now.rows, matches!(now.dsh, watch::DshState::Ready | watch::DshState::Starting));
        }
        if debug() {
            eprintln!("[code] items {} waiting {:?} running {} session {:?}", st.items.len(), st.waiting(), st.running, st.session);
        }
        // the next time the state wants a look (taken, so an old one never spins the loop)
        wake_at = st.take_wake().or(wake_at.filter(|t| *t > Instant::now()));
        outs(&mut st, &mut v);
        match v.pace.wait().filter(|_| !now && v.pressing == pressing(&st)) {
            Some(at) => wake_at = Some(wake_at.map_or(at, |t| t.min(at))),
            None => {
                publish(&mut st, &mut v, &env);
                procs(&watch, &mut v);
            }
        }
        // (at each pass, also when the update is held back)
        let (task, works) = uses_model(st.running, st.compacting, st.waiting().is_some() || st.open_question().is_some(), watch.view().tasks);
        // (a company's model at work isn't the local one's: it may be unloaded meanwhile)
        let local = st.concerns_local() || watch.view().tasks > usize::from(st.running);
        agent_use().set(task && local, (works && local) || st.models.building.is_some());
    }
}

/// The core's word on the model and this thread's on the agent, kept together (`AgentUse`).
pub fn agent_use() -> AgentUse {
    static USE: OnceLock<AgentUse> = OnceLock::new();
    USE.get_or_init(AgentUse::default).clone()
}

/// Whether a task is on its way, and whether the model works for it. A card that waits for the user
/// isn't work, unless a subagent's session runs beside the one that asks.
fn uses_model(running: bool, compacting: bool, card: bool, tasks: usize) -> (bool, bool) {
    let task = running || compacting || tasks > 0;
    (task, task && (!card || compacting || tasks > 1))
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
    Env {
        status,
        n_ctx: sh.map(|s| s.context_tokens).unwrap_or(0),
        model_name: sh.map(|s| s.model_name.clone()).unwrap_or_default(),
        model_id: sh.map(|s| s.model_id.clone()).unwrap_or_default(),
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
        st.parked = true;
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
        Msg::Servers => st.servers_changed(),
        Msg::Status(s, models) => {
            // (sent before the chat thread heard of what the user did here last: that stands)
            let old = s.code_wrote < v.wrote;
            let picks = (v.models.code_plan_model.take(), v.models.code_build_model.take());
            v.models = *models;
            if old {
                (v.models.code_plan_model, v.models.code_build_model) = picks;
            }
            if let Ok(f) = serde_json::from_str::<Value>(&s.settings) {
                if let Some(b) = f["memory"].as_bool() {
                    v.settings.memory = b;
                }
                if let Some(b) = f["auto_start"].as_bool() {
                    v.settings.auto_start = b;
                }
                // Settings › Code agent changes these too: the screen takes them as they are saved
                if !old {
                    if let Some(b) = f["code_think"].as_bool() {
                        v.settings.code_think = b;
                    }
                    if let Some(e) = f["code_effort"].as_str().and_then(Effort::parse) {
                        v.settings.code_effort = e;
                    }
                    if let (Ok(m), Ok(p)) = (serde_json::from_value::<BTreeMap<String, String>>(f["code_modes"].clone()), serde_json::from_value::<Vec<String>>(f["code_projects"].clone())) {
                        st.take_modes(p, m.iter().map(|(p, k)| (p.clone(), ApprovalMode::from_key(k))).collect());
                    }
                    if let Ok(r) = serde_json::from_value::<BTreeMap<String, String>>(f["code_run"].clone()) {
                        st.run_cmds = r;
                    }
                }
            }
            v.shown = Some(*s);
        }
        Msg::Code(t) => {
            v.state.clear();
            v.reviewed = None;
            v.pics.clear();
            v.input_seen.clear();
            v.code = Some(t);
        }
        Msg::Items(changes, t) => {
            let _ = t.queue(|m| m.empty());
            if changes {
                v.changed.forget();
                v.changes = Some(t);
            } else {
                v.transcript.forget();
                v.items = Some(t);
            }
        }
        Msg::Look(look) => {
            v.look = Some(look.clone());
            v.colours = Default::default();
            // (after the rows sent before, which may have come with their blocks made)
            for list in [&v.items, &v.changes].into_iter().flatten() {
                let look = look.clone();
                let _ = list.queue(move |m| m.look_again(look));
            }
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
            st.typed(text);
        }
        Msg::Files(paths) => st.dropped(paths),
        Msg::Pasted(png) => {
            let tx = st.pic_tx();
            std::thread::spawn(move || {
                tx.send(cs::PicIn::made(store::image_attachment_from_bytes(&png, "pasted image.jpg".into())));
            });
            st.focus_input = true;
        }
        Msg::Running(a) => match a {
            RunAct::Stop(id) => watch.stop(&id),
            RunAct::StopAll => watch.stop_all(),
            RunAct::Dismiss(id) => watch.dismiss(&id),
            RunAct::ClearEnded => watch.clear_ended(),
            RunAct::StopLeftover => watch.stop_leftover(),
        },
        Msg::Act(name, args) if matches!(name.as_str(), "send" | "answer" | "keepPlanning") => {
            // (the words are the composer's, which this thread has: `Msg::Input`)
            let i = args["i"].as_u64().unwrap_or(0) as usize;
            let to = match name.as_str() {
                "answer" => Some((i, QuestionKind::Ask)),
                "keepPlanning" => Some((i, QuestionKind::Plan)),
                _ => None,
            };
            submit(st, v, watch, env, to);
        }
        Msg::Act(name, _) if name == "unsend" => st.unsend(),
        Msg::Act(name, args) => {
            if let Some(a) = act_of(st, &name, &args) {
                // the model went for idleness as this was sent (this thread hears of it a moment
                // later): it starts again as it does for a chat, and the words stay in the composer
                if starts_local(st, &a, env) && !agent_use().begin() {
                    let then = if matches!(a, Act::Build(_)) { "approve the plan" } else { "compact again" };
                    if v.settings.auto_start {
                        st.act(Act::StartModel, env);
                        return say(v, format!("The model had just unloaded, so it's starting again. Once it's ready, {then}."), false);
                    }
                    return say(v, format!("The model has just unloaded after being idle. Start it, then {then}."), true);
                }
                st.act(a, env);
            }
        }
    }
}

/// Enter in the composer: the engine takes the words or says why not; until it has them they stay
/// where they are. Called again while the message waits for something (`CodeState::waits`).
fn submit(st: &mut CodeState, v: &View, watch: &watch::Engine, env: &Env, to: Option<(usize, QuestionKind)>) {
    st.models.auto_start = v.settings.auto_start;
    let goes = to.is_none() && st.held_up(env).is_none();
    // (the model may have gone for idleness this moment: this thread hears of it a little later)
    let gone = goes && starts_local(st, &Act::Send, env) && !agent_use().begin();
    if goes && !gone {
        note(st, v, watch);
    }
    if let cs::Sent::Kept(why) = st.submit(env, to, gone) {
        say(v, why, true);
    }
}

/// Tells the window that the engine changed the composer's words (sent, given back, a picture's
/// path). At once and each time: the window may hold words typed since, which it keeps.
fn words(st: &CodeState, v: &mut View) {
    if st.input == v.input_seen {
        return;
    }
    if let Some(t) = &v.code {
        let (was, now) = (v.input_seen.clone(), st.input.clone());
        let _ = t.queue(move |c| c.words(QString::from(was.as_str()), QString::from(now.as_str())));
    }
    v.input_seen = st.input.clone();
}

/// Gives dsh the memory note as it is now, for the next task: a fact edited or removed, or memory
/// turned off, counts from there. A task under way keeps what it began with.
fn note(st: &CodeState, v: &View, watch: &watch::Engine) {
    if st.running || st.compacting || watch.view().tasks > 0 {
        return;
    }
    let s = Settings { memory: v.shown.as_ref().map_or(v.settings.memory, |s| s.memory), ..Default::default() };
    if let Err(e) = watch.set_note(llm_panel_engine::memory::for_prompt(&s).as_deref()) {
        eprintln!("locallm: the memory note for the coding agent: {e}");
    }
}

/// Whether the act sets the model on this computer to work, and it looks ready.
fn starts_local(st: &CodeState, a: &Act, env: &Env) -> bool {
    let mode = match a {
        Act::Send | Act::Compact => st.mode(),
        Act::Build(_) => st.build_mode(),
        _ => return false,
    };
    match (st.models.of(mode), &st.models.local) {
        (Some(m), local) => m.ours && local.as_ref().is_some_and(|l| l.id == m.id && l.status == Status::Ready),
        (None, _) => !env.remote && env.status == Status::Ready,
    }
}

/// The git branch the project is on (a detached one: the commit's first seven), read from the
/// repository's own HEAD: no git is run. The project may be a folder inside the repository.
fn git_branch(project: &std::path::Path) -> Option<String> {
    let small = |p: std::path::PathBuf| std::fs::metadata(&p).ok().filter(|m| m.is_file() && m.len() < 4096).and_then(|_| std::fs::read_to_string(&p).ok());
    let dot = project.ancestors().map(|d| d.join(".git")).find(|g| g.exists())?;
    // a worktree's or a submodule's .git is a file that names the real one
    let dir = match small(dot.clone()) {
        Some(f) => dot.parent()?.join(f.trim().strip_prefix("gitdir:")?.trim()),
        None => dot,
    };
    let head = small(dir.join("HEAD"))?;
    let head = head.trim();
    match head.strip_prefix("ref:") {
        Some(r) => Some(r.trim().trim_start_matches("refs/heads/").to_string()),
        None => (head.len() >= 7 && head.is_ascii()).then(|| head[..7].to_string()),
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
        "buildIn" => Act::BuildIn(mode_of(&s("mode"))?),
        "build" => Act::Build(i()),
        "unpic" => Act::Unpic(i()),
        "openPic" => Act::OpenPic(i(), a["n"].as_u64().unwrap_or(0) as usize),
        "runCommand" => {
            st.save_run_command(&s("command"));
            return None;
        }
        "termRun" => {
            crate::terminal::run(&s("command"));
            return None;
        }
        "termStop" => {
            crate::terminal::interrupt();
            return None;
        }
        "termRestart" => {
            crate::terminal::restart();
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
    let wrote = std::cell::Cell::new(false);
    let setting = |k: &str, val: Value| {
        wrote.set(true);
        hub::post(hub::Msg::Setting(k.into(), val))
    };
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
                wrote.set(true);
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
    if wrote.get() {
        v.wrote += 1;
        hub::post(hub::Msg::CodeWrote(v.wrote));
    }
}

fn say(v: &View, text: String, bad: bool) {
    if let Some(t) = &v.code {
        let _ = t.queue(move |c| c.toast(QString::from(text.as_str()), bad));
    }
}

/// How often the window is sent updates: once a frame at most, and not before it has taken the last
/// one (a window busy laying out a long answer gets the words since in one go).
#[derive(Default)]
struct Pace {
    last: Option<Instant>,
    /// IDLE, SENT (an update the window hasn't taken yet), or AWAITED (and this thread wants to
    /// hear when it has).
    sent: Arc<AtomicU8>,
    /// How long the window took over it (µs).
    cost: Arc<AtomicU32>,
}

const IDLE: u8 = 0;
const SENT: u8 = 1;
const AWAITED: u8 = 2;
/// A frame at 60 Hz.
const FRAME: Duration = Duration::from_millis(16);
/// A window that takes nothing for this long is sent more all the same.
const TAKES: Duration = Duration::from_secs(1);

impl Pace {
    /// When to look again, if an update may not go yet.
    fn wait(&self) -> Option<Instant> {
        let last = self.last?;
        // (an update is held back only for a moment: past it, `None` whatever the window does)
        let taken = self.sent.compare_exchange(SENT, AWAITED, Ordering::AcqRel, Ordering::Acquire) == Err(IDLE);
        let at = last + if taken { FRAME.max(rest(self.cost.load(Ordering::Relaxed))) } else { TAKES };
        (Instant::now() < at).then_some(at)
    }

    /// An update is about to go to the window: its clock starts when the window gets to it.
    fn goes(&self, code: Option<&CxxQtThread<qobject::Code>>) -> Arc<Mutex<Option<Instant>>> {
        let begun = Arc::new(Mutex::new(None));
        if let Some(code) = code {
            let b = begun.clone();
            let _ = code.queue(move |_| *b.lock().unwrap() = Some(Instant::now()));
        }
        begun
    }

    /// An update went to the window: `code` says when it's taken.
    fn went(&mut self, code: Option<&CxxQtThread<qobject::Code>>, begun: Arc<Mutex<Option<Instant>>>) {
        self.last = Some(Instant::now());
        let Some(code) = code else { return };
        self.sent.store(SENT, Ordering::Release);
        let (sent, cost) = (self.sent.clone(), self.cost.clone());
        let _ = code.queue(move |_| {
            let us = begun.lock().unwrap().map_or(0, |t| t.elapsed().as_micros().min(u32::MAX as u128) as u32);
            cost.store(us, Ordering::Relaxed);
            if sent.swap(IDLE, Ordering::AcqRel) == AWAITED {
                send(Msg::Wake);
            }
        });
    }
}

/// Review's files as the window has them. The window's JSON is made from this and nothing else, so
/// comparing it with the state (no text is made or copied for that) says whether the window's is old.
struct Reviewed {
    rows: Vec<(llm_panel_engine::review::ChangeKind, String, bool, Option<Arc<cs::Diff>>, bool, bool, bool, Option<Doubt>)>,
    collapsed: bool,
    confirm: Option<String>,
    /// What the user is asked about it, and the line over the list (made from the rows).
    question: Option<String>,
    banner: String,
    idle: bool,
    term_used: bool,
}

impl Reviewed {
    fn of(st: &CodeState) -> Reviewed {
        let r = &st.review;
        Reviewed {
            rows: r.rows.iter().map(|r| (r.change.kind, r.change.path.clone(), r.change.can_reject, r.diff.clone(), r.open, r.all, r.yours, r.change.doubt)).collect(),
            collapsed: r.collapsed,
            confirm: r.confirm_reject.clone(),
            question: r.question(),
            banner: r.banner(),
            idle: st.review_idle(),
            term_used: r.term_used,
        }
    }

    fn is(&self, st: &CodeState) -> bool {
        let r = &st.review;
        let same_diff = |a: &Option<Arc<cs::Diff>>, b: &Option<Arc<cs::Diff>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        (self.collapsed, &self.confirm, self.idle, self.term_used) == (r.collapsed, &r.confirm_reject, st.review_idle(), r.term_used)
            && self.rows.len() == r.rows.len()
            && self.rows.iter().zip(&r.rows).all(|((kind, path, can, diff, open, all, yours, doubt), r)| {
                (kind, path, *can, *open, *all, *yours, *doubt) == (&r.change.kind, &r.change.path, r.change.can_reject, r.open, r.all, r.yours, r.change.doubt) && same_diff(diff, &r.diff)
            })
    }

    fn json(&self) -> Value {
        use llm_panel_engine::review::ChangeKind;
        let rows: Vec<Value> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, (kind, path, can_reject, diff, open, all, yours, doubt))| {
                json!({
                    "i": i, "path": path,
                    "kind": match kind { ChangeKind::Added => "added", ChangeKind::Modified => "modified", ChangeKind::Deleted => "deleted" },
                    "added": diff.as_ref().map(|d| d.added).unwrap_or(0),
                    "removed": diff.as_ref().map(|d| d.removed).unwrap_or(0),
                    "canReject": can_reject, "yours": yours, "tag": doubt.map(Doubt::tag), "open": open,
                    "diff": if *open { diff.as_ref().map(|d| rows::diff_value(d, *all)) } else { None },
                    "binary": diff.is_none(),
                })
            })
            .collect();
        json!({"rows": rows, "collapsed": self.collapsed, "confirm": self.confirm, "question": self.question, "banner": self.banner, "idle": self.idle, "termUsed": self.term_used})
    }
}

/// Sends what changed to the window.
/// What the user waits for shows at once: the agent's start and end, a card.
fn pressing(st: &CodeState) -> (bool, bool, bool) {
    (st.running, st.waiting().is_some(), st.open_question().is_some())
}

fn publish(st: &mut CodeState, v: &mut View, env: &Env) {
    let mut went = false;
    let mut begun = None;
    v.pressing = pressing(st);
    let (items, changes) = (v.items.clone(), v.changes.clone());
    for (list, to, mut ops) in [
        (0, items, v.transcript.transcript(&st.items, st.project.as_deref(), st.running)),
        (1, changes, v.changed.changes(&st.items, st.project.as_deref())),
    ] {
        if ops.is_empty() {
            continue;
        }
        if list == 0 {
            with_blocks(&mut ops, v);
        }
        if debug() {
            eprintln!("[code] list {list}: {} changes", ops.len());
        }
        if let Some(t) = to {
            begun.get_or_insert_with(|| v.pace.goes(v.code.as_ref()));
            let _ = t.queue(move |m| m.update(ops));
            went = true;
        }
    }
    if st.turn_t0 != v.turn.map(|(t, _)| t) {
        v.turn = st.turn_t0.map(|t| (t, now_ms().saturating_sub(t.elapsed().as_millis() as u64)));
    }
    if let Some(dir) = &st.project
        && !v.guess.as_ref().is_some_and(|(d, at, _)| d == dir && at.elapsed() < Duration::from_secs(1))
    {
        v.guess = Some((dir.clone(), Instant::now(), cs::guess_run_command(std::path::Path::new(dir))));
    }
    if !v.reviewed.as_ref().is_some_and(|r| r.is(st)) {
        let r = Reviewed::of(st);
        if let Some(t) = &v.code {
            let s = r.json().to_string();
            let _ = t.queue(move |c| c.set_review(QString::from(s.as_str())));
            went = true;
        }
        v.reviewed = Some(r);
    }
    if st.pics != v.pics {
        v.pics = st.pics.clone();
        if let Some(t) = &v.code {
            let s = rows::pics_json(&v.pics);
            let _ = t.queue(move |c| c.set_pics(QString::from(s.as_str())));
            went = true;
        }
    }
    // (last: what it says of the lists above is in the window by then)
    let state = state_json(st, v, env).to_string();
    if state != v.state {
        if let Some(t) = &v.code {
            let s = state.clone();
            let _ = t.queue(move |c| c.set_state(QString::from(s.as_str())));
            went = true;
        }
        v.state = state;
    }
    if went {
        v.pace.went(v.code.as_ref(), begun.unwrap_or_default());
    }
    st.focus_input = false;
    st.scroll_bottom = false;
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn procs(watch: &watch::Engine, v: &mut View) {
    let view = watch.view();
    if view.seq == v.procs_seq {
        return;
    }
    v.procs_seq = view.seq;
    let counts = view.counts();
    {
        // (an app the agent opened on the desktop stays when LocalLM quits)
        let live = || view.rows.iter().filter(|r| r.status.live() && !r.desktop_app());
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

/// The card docked above the composer: an approval, a question, a plan.
fn card_json(st: &CodeState) -> Value {
    if let Some(i) = st.waiting() {
        if let Some(Item::Step(s)) = st.items.get(i) {
            let args = &s.input;
            let command = args["command"].as_str().or_else(|| args["cmd"].as_str()).unwrap_or("");
            let what = match s.kind() {
                Kind::Run => "run a command",
                Kind::Edit | Kind::Patch => "edit a file",
                Kind::Write => "write a file",
                Kind::Mcp => "use an MCP tool",
                Kind::Web if cs::is_web_search(s) => "search the web",
                Kind::Web => "open a web page",
                _ if s.name.contains("screenshot") => "take a screenshot",
                _ => "use a tool",
            };
            let always = if s.reason.is_some() {
                None
            } else {
                llm_panel_engine::dsh::policy::rule_for(&s.name, &s.input, st.project.as_deref().map(std::path::Path::new), None).map(|r| match r {
                    AlwaysRule::Edits => "Covers edits in this project, in this session.".to_string(),
                    AlwaysRule::Command { .. } => "Covers this exact command, in the project's folder.".into(),
                    AlwaysRule::McpTool { tool } => format!("Covers {tool}, in this session."),
                })
            };
            let (_, label, target) = cs::step_label(s, st.project.as_deref());
            // a search's words (one alone is in the line over it), a page's whole address
            let web = (s.kind() == Kind::Web).then(|| match cs::web_queries(s) {
                q if q.len() > 1 => q.join("\n"),
                q if q.is_empty() => args["url"].as_str().unwrap_or_default().to_string(),
                _ => String::new(),
            });
            let several = web.as_ref().is_some_and(|w| !w.is_empty());
            return json!({
                "kind": "approval", "i": i, "what": what,
                "description": s.description,
                "command": command,
                "label": if several && cs::is_web_search(s) { "Search the web for".to_string() } else if several { "Open the page".into() } else { label },
                "target": if several { String::new() } else { target },
                "reason": s.reason,
                "always": always,
                "diff": s.diff.as_ref().map(|d| rows::diff_value(d, false)),
                "input": if let Some(web) = web { web } else if command.is_empty() && s.diff.is_none() { serde_json::to_string_pretty(args).unwrap_or_default() } else { String::new() },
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
    // the changes of this session's steps, summed (the Changes tab's list is a model of its own)
    let (n, added, removed) = rows::changed(&st.items).fold((0, 0, 0), |(n, a, r), (_, _, d)| (n + 1, a + d.added, r + d.removed));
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
        "branch": v.branch,
        "projects": st.projects.iter().map(|p| json!({"dir": p, "name": name(p), "short": short(p), "detail": st.project_detail(p)})).collect::<Vec<_>>(),
        "sessions": sessions,
        "session": st.session,
        "title": st.title,
        "running": st.running,
        "stopping": st.stopping,
        "compacting": st.compacting,
        // the session's subagents at work, also after its turn: how many, and since when (ms since 1970)
        "helpers": st.helpers.len(),
        "helpersAt": st.helpers.iter().map(|h| h.since_ms).min().unwrap_or(0),
        "helpersStopping": st.helpers_stopping,
        // the older messages are being summed up, by hand or by itself, since then (ms since 1970)
        "summingAt": st.summing.unwrap_or(0),
        "phase": st.phase,
        // when the turn started, in ms since 1970 (the composer counts from it)
        "turnAt": v.turn.map(|(_, at)| at),
        "ctxUsed": st.ctx_used.unwrap_or(0),
        "ctxAbout": st.ctx_about,
        "budget": st.budget.or(st.models.of(st.mode()).map(|m| m.context)).or(Some(env.n_ctx)).unwrap_or(0),
        "mode": mode_key(st.mode()),
        // every command asks, whatever the mode
        "commandsAsk": llm_panel_engine::dsh::policy::COMMANDS_ASK,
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
        // the message in the composer waits for this ("" when none does)
        "reviewEnds": st.review_ends,
        "waits": st.waits.as_ref().map_or("", |w| w.why),
        "focus": st.focus_input,
        "scrollEnd": st.scroll_bottom,
        "picsOnWay": st.pics_on_way,
        "takesPictures": st.takes_pictures(),
        "canSend": st.can_send(env),
        "modelOk": st.model_ok(env),
        "loading": st.loading(),
        "canUndo": st.undo.is_some(),
        "canRewind": st.items.iter().any(|it| matches!(it, Item::User { .. })) && !st.running && st.helpers.is_empty(),
        "canCompact": st.session.is_some() && !st.running && !st.compacting,
        "changes": {"n": n, "added": added, "removed": removed},
        "runCommand": st.run_command(),
        "runGuess": st.project.as_ref().and(v.guess.as_ref()).map(|(_, _, c)| c.as_str()).unwrap_or_default(),
        "term": term_json(v),
        "modelName": st.models.of(st.mode()).map_or(env.model_name.clone(), |m| m.name.clone()),
        "modelShort": llm_panel_engine::glimmer::short_name(st.models.of(st.mode()).map_or(&env.model_name, |m| &m.name)),
        "modelReady": env.status == Status::Ready || env.remote,
        "visible": st.visible,
    })
}

/// The pane's Terminal, beside what its item draws.
fn term_json(v: &View) -> Value {
    let t = &v.term;
    let mut j = json!({"shell": t.shell, "place": t.place, "busy": t.busy, "ended": t.ended, "failed": t.failed});
    if hub::testing() {
        j["screen"] = json!(crate::terminal::screen());
        j["activity"] = json!(t.activity);
    }
    j
}

// ======================================================================= the QObjects

#[derive(Default)]
pub struct CodeRust {
    state: QString,
    review: QString,
    pics: QString,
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

    fn set_review(mut self: Pin<&mut Self>, s: QString) {
        self.as_mut().rust_mut().review = s;
        self.as_mut().review_changed();
    }

    fn set_pics(mut self: Pin<&mut Self>, s: QString) {
        self.as_mut().rust_mut().pics = s;
        self.as_mut().pics_changed();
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
        let mut q = QUIT.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| json!({"note": "", "processes": [], "servers": []}));
        // the user's own command in the terminal: it ends too
        if let (Some(row), Some(list)) = (crate::terminal::quit_row(), q["processes"].as_array_mut()) {
            list.push(row);
        }
        QString::from(q.to_string().as_str())
    }
}

#[derive(Default)]
pub struct CodeItemsRust {
    count: i32,
    rows: Vec<Row>,
    look: Look,
    /// The colours of the code in the row asked for last: a message that streams code gets only
    /// its new lines coloured.
    colours: RefCell<(usize, Colours)>,
}

const KIND: i32 = 256;
const ROW: i32 = 257;
const TEXT: i32 = 258;
const PICS: i32 = 259;
const DIFF: i32 = 260;
const BLOCKS: i32 = 261;

impl qobject::CodeItems {
    fn show(self: Pin<&mut Self>, list: &QString) {
        send(Msg::Items(list.to_string() == "changes", self.qt_thread()));
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(r) = usize::try_from(index.row()).ok().and_then(|r| self.rows.get(r)) else { return QVariant::default() };
        let text = |s: &str| QVariant::from(&QString::from(s));
        match role {
            KIND => text(r.kind),
            ROW => text(&r.row),
            TEXT => text(&r.text),
            PICS => text(&r.pics_json()),
            DIFF => text(&r.diff_json()),
            BLOCKS => text(&self.blocks(index.row() as usize, r)),
            _ => QVariant::default(),
        }
    }

    /// A message's words as the blocks `MessageBody` draws ("" for any other row): made when a row
    /// on the screen asks, and kept until its words change.
    fn blocks(&self, i: usize, r: &Row) -> String {
        if !matches!(r.kind, "user" | "text") || r.text.is_empty() {
            return String::new();
        }
        r.blocks.borrow_mut().get_or_insert_with(|| blocks_of(i, r, &mut self.colours.borrow_mut(), &self.look)).clone()
    }

    fn set_look(mut self: Pin<&mut Self>, json: &QString) {
        let look = Look::from_json(&json.to_string());
        if look != self.look {
            self.as_mut().rust_mut().look = look.clone();
            send(Msg::Look(look));
        }
    }

    /// Every message's blocks are made again in this look, as each is on the screen.
    fn look_again(mut self: Pin<&mut Self>, look: Look) {
        {
            let mut m = self.as_mut().rust_mut();
            m.look = look;
            m.colours.take();
        }
        for r in &self.rows {
            r.blocks.take();
        }
        if self.rows.is_empty() {
            return;
        }
        let mut roles = cxx_qt_lib::QList::<i32>::default();
        roles.append(BLOCKS);
        let root = QModelIndex::default();
        let (first, last) = (self.index(0, 0, &root), self.index(self.rows.len() as i32 - 1, 0, &root));
        self.as_mut().data_changed(&first, &last, &roles);
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut h = QHash::<QHashPair_i32_QByteArray>::default();
        for (role, name) in [(KIND, "kind"), (ROW, "row"), (TEXT, "text"), (PICS, "pics"), (DIFF, "diff"), (BLOCKS, "blocks")] {
            h.insert(role, QByteArray::from(name));
        }
        h
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rows.len() as i32
    }

    fn empty(mut self: Pin<&mut Self>) {
        self.as_mut().begin_reset_model();
        self.as_mut().rust_mut().rows = Vec::new();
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

    fn insert(mut self: Pin<&mut Self>, at: usize, rows: Vec<Row>) {
        self.as_mut().begin_insert_rows(&QModelIndex::default(), at as i32, (at + rows.len()) as i32 - 1);
        self.as_mut().rust_mut().rows.splice(at..at, rows);
        self.as_mut().end_insert_rows();
    }

    fn take(mut self: Pin<&mut Self>, at: usize, n: usize) {
        self.as_mut().begin_remove_rows(&QModelIndex::default(), at as i32, (at + n) as i32 - 1);
        self.as_mut().rust_mut().rows.drain(at..at + n);
        self.as_mut().end_remove_rows();
    }

    /// The row at `i` is `row` now: only the parts that differ are said to have changed.
    fn set(mut self: Pin<&mut Self>, i: usize, row: Row) {
        let differs = self.rows[i].differs(&row);
        self.as_mut().rust_mut().rows[i] = row;
        let mut roles = cxx_qt_lib::QList::<i32>::default();
        for (role, _) in [(ROW, differs.row), (TEXT, differs.text), (BLOCKS, differs.text), (PICS, differs.pics), (DIFF, differs.diff)].into_iter().filter(|(_, d)| *d) {
            roles.append(role);
        }
        if differs.any() {
            let at = self.index(i as i32, 0, &QModelIndex::default());
            self.as_mut().data_changed(&at, &at, &roles);
        }
    }

    /// Rows whose kind is the same change in place, the rest come and go, so the list keeps where
    /// it was.
    fn update(mut self: Pin<&mut Self>, ops: Vec<Op>) {
        for op in ops {
            match op {
                // another kind of row: the delegate must be made again
                Op::Set(i, row) if self.rows[i].kind != row.kind => {
                    self.as_mut().take(i, 1);
                    self.as_mut().insert(i, vec![row]);
                }
                Op::Set(i, row) => self.as_mut().set(i, row),
                Op::Short(i, short) => {
                    let row = Row { row: short, ..self.rows[i].clone() };
                    self.as_mut().set(i, row);
                }
                Op::Insert(at, rows) => self.as_mut().insert(at, rows),
                Op::Remove(at, n) => self.as_mut().take(at, n),
            }
        }
        self.as_mut().set_count_now();
    }
}

/// A message's words (row `i`) as the blocks `MessageBody` draws. `kept`: the colours of the row
/// this was asked for last, so a message that grows gets only its new lines coloured.
fn blocks_of(i: usize, r: &Row, kept: &mut (usize, Colours), look: &Look) -> String {
    if kept.0 != i {
        *kept = (i, Colours::default());
    }
    let mine = r.kind == "user";
    let blocks = if mine { markdown::user_blocks(&r.text, look) } else { markdown::prose_blocks(&r.text, r.growing, look) };
    let mut n = 0;
    markdown::blocks_json(&blocks, mine, |b| {
        n += 1;
        kept.1.of(n - 1, b, look)
    })
}

/// The message that grows goes to the window with its blocks made, so the window doesn't stop to
/// colour code. Others' are made when they're shown (`CodeItems::blocks`): most never are.
fn with_blocks(ops: &mut [Op], v: &mut View) {
    let Some(look) = &v.look else { return };
    let mut grown = ops.iter_mut().filter_map(|op| match op {
        Op::Set(i, row) if row.kind == "text" && !row.text.is_empty() => Some((*i, row)),
        _ => None,
    });
    if let (Some((i, row)), None) = (grown.next(), grown.next()) {
        let made = blocks_of(i, row, &mut v.colours, look);
        row.blocks = RefCell::new(Some(made));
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use llm_panel_engine::code_state::{Pic, Step, StepState};

    pub fn state() -> CodeState {
        let starter: cs::Starter = Box::new(|| Box::new(NoGate(String::new())));
        CodeState::new(Repaint::default(), starter, vec![], &Default::default(), &Default::default())
    }

    pub fn env() -> Env {
        env_now(&View::default(), &state())
    }

    /// A session of `rows` rows: a message (the first `pics` with a picture), a file written, words.
    pub fn long(rows: usize, open: bool, pics: usize) -> CodeState {
        let mut st = state();
        st.session = Some("s".into());
        for i in 0..rows / 3 {
            let pics = if i < pics { vec![Pic { mime: "image/jpeg".into(), data: "A".repeat(300_000).into(), key: i as u64, size: [1280, 800] }] } else { vec![] };
            st.items.push(Item::User { text: format!("Please change file {i}"), pics, steer: false, queued: false, by: None });
            let new: String = (0..60).map(|k| format!("let value_{k} = compute({i}, {k}); // a line of the file\n")).collect();
            let mut s = Step::new(format!("c{i}"), "write".into());
            s.input = json!({"file_path": format!("src/file_{i}.rs"), "content": new});
            s.settle_input(None);
            (s.state, s.output, s.secs, s.open) = (StepState::Done, "ok\n".repeat(200), Some(1.5), open);
            st.items.push(Item::Step(Box::new(s)));
            st.items.push(Item::Text { text: "Done: the file now has the new lines. ".repeat(8), id: None });
        }
        st
    }

    fn word(st: &mut CodeState) {
        st.on_event(agent::Ev::TextDelta { session_id: "s".into(), text: "word ".into(), message_id: None });
    }

    /// The branch from HEAD alone: in the repository, in a folder of it, in a worktree, detached.
    #[test]
    fn the_git_branch_is_read_from_head() {
        let dir = std::env::temp_dir().join(format!("lp-branch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let put = |p: &str, t: &str| {
            let p = dir.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        };
        put("repo/.git/HEAD", "ref: refs/heads/claude/polish\n");
        put("repo/src/a", "");
        put("repo/.git/worktrees/w/HEAD", "0123456789abcdef0123456789abcdef01234567\n");
        put("w/.git", "gitdir: ../repo/.git/worktrees/w\n");
        put("bad/.git/HEAD", "x");
        let at = |p: &str| git_branch(&dir.join(p));
        assert_eq!(at("repo").as_deref(), Some("claude/polish"));
        assert_eq!(at("repo/src").as_deref(), Some("claude/polish"));
        assert_eq!(at("w").as_deref(), Some("0123456"));
        assert_eq!(at("bad"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the window is told beside its lists is as long for a long session as for a short one,
    /// and a streamed word doesn't change it.
    #[test]
    fn the_screens_state_doesnt_grow_with_the_session() {
        let said = |rows: usize, pics: usize| {
            let mut st = long(rows, true, pics);
            let mut v = View::default();
            let env = env_now(&v, &st);
            publish(&mut st, &mut v, &env);
            // (the one-time asks, like scrolling to the end, are over)
            publish(&mut st, &mut v, &env);
            let was = v.state.clone();
            word(&mut st);
            publish(&mut st, &mut v, &env);
            assert_eq!(v.state, was);
            was.len()
        };
        let short = said(30, 0);
        let long = said(1200, 20);
        // (the counts of the changes have more digits)
        assert!(long < short + 20 && long < 4000, "{short} bytes at 30 rows, {long} at 1,200");
    }

    /// Review's files are sent again when anything the window shows of them changes, and only then.
    #[test]
    fn reviews_files_are_sent_when_they_change() {
        use llm_panel_engine::review::{Change, ChangeKind, Content};
        let mut st = state();
        let row = |p: &str| cs::Row::new(Change { path: p.into(), kind: ChangeKind::Modified, before: Content::Text("a\n".into()), after: Content::Text("b\n".repeat(200)), can_reject: true, doubt: None, mark: None, by: None });
        let mut seen = Reviewed::of(&st);
        let steps: [(&str, fn(&mut CodeState)); 9] = [
            ("opened", |st| st.review.rows[0].open = true),
            ("all of it", |st| st.review.rows[0].all = true),
            ("the user's", |st| st.review.rows[0].yours = true),
            ("why it may be", |st| st.review.rows[0].change.doubt = Some(Doubt::Aside)),
            ("folded", |st| st.review.collapsed = !st.review.collapsed),
            ("asks", |st| st.review.confirm_reject = Some("a".into())),
            ("the terminal", |st| st.review.term_used = true),
            ("another diff", |st| st.review.rows[0].diff = Some(Arc::new(cs::unified("a\n", "c\n", true)))),
            ("gone", |st| drop(st.review.rows.remove(0))),
        ];
        st.review.rows = vec![row("a"), row("b")];
        assert!(!seen.is(&st));
        seen = Reviewed::of(&st);
        for (what, change) in steps {
            assert!(seen.is(&st), "before {what}");
            let was = seen.json();
            change(&mut st);
            assert!(!seen.is(&st), "{what}");
            seen = Reviewed::of(&st);
            assert_ne!(seen.json(), was, "{what}");
        }
    }

    /// The window isn't sent a second update before it took the first, but for no longer than a
    /// second, and nothing waits when the last one is long past.
    #[test]
    fn updates_wait_for_the_window() {
        let mut p = Pace::default();
        assert!(p.wait().is_none());
        p.last = Some(Instant::now());
        assert!(p.wait().is_some_and(|at| at <= Instant::now() + FRAME), "taken: the next frame");
        p.sent.store(SENT, Ordering::Release);
        assert!(p.wait().is_some_and(|at| at > Instant::now() + FRAME));
        assert_eq!(p.sent.load(Ordering::Acquire), AWAITED, "the window's answer wakes this thread");
        assert!(p.wait().is_some(), "still");
        // one that took the window long gives it time for the rest
        p.sent.store(IDLE, Ordering::Release);
        p.last = Some(Instant::now());
        p.cost.store(40_000, Ordering::Relaxed);
        assert!(p.wait().is_some_and(|at| at > Instant::now() + Duration::from_millis(150) && at <= Instant::now() + Duration::from_millis(200)));
        p.cost.store(10_000_000, Ordering::Relaxed);
        assert!(p.wait().is_some_and(|at| at <= Instant::now() + Duration::from_millis(500)), "never long");
        p.last = Some(Instant::now() - TAKES);
        assert!(p.wait().is_none());
    }

    /// By hand, what one wake costs for each streamed word:
    /// `cargo test --release -p llm-panel-qt code::tests::time -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn time_a_streamed_word() {
        for (rows, open, pics) in [(30, false, 0), (300, false, 0), (300, true, 0), (1200, false, 0), (1200, true, 0), (300, false, 1), (300, false, 5)] {
            let mut st = long(rows, open, pics);
            let mut v = View::default();
            let env = env_now(&v, &st);
            let t = Instant::now();
            publish(&mut st, &mut v, &env);
            let opened = t.elapsed().as_secs_f64() * 1e3;
            let was = v.transcript.made;
            let mut us: Vec<f64> = (0..401)
                .map(|_| {
                    word(&mut st);
                    let t = Instant::now();
                    publish(&mut st, &mut v, &env);
                    t.elapsed().as_secs_f64() * 1e6
                })
                .collect();
            us.sort_by(f64::total_cmp);
            println!(
                "{rows:5} rows, steps {}, {pics} pictures: {:.0} us per streamed word (min {:.0}, 95% {:.0}), {:.1} rows made, state {} bytes; opened in {opened:.1} ms",
                if open { "open  " } else { "closed" },
                us[200], us[0], us[380],
                (v.transcript.made.rows - was.rows) as f64 / 401.0,
                v.state.len()
            );
        }
    }

    #[test]
    fn what_counts_as_the_agent_using_the_model() {
        // (running, compacting, a card waits, sessions with a turn) → (a task, the model works)
        assert_eq!(uses_model(false, false, false, 0), (false, false), "an open screen alone");
        assert_eq!(uses_model(true, false, false, 0), (true, true), "sent, dsh hasn't said so yet");
        assert_eq!(uses_model(false, false, false, 1), (true, true), "a turn or a subagent the screen isn't showing");
        assert_eq!(uses_model(false, true, false, 0), (true, true));
        assert_eq!(uses_model(true, false, true, 1), (true, false), "it waits for the user");
        assert_eq!(uses_model(true, false, true, 2), (true, true), "a subagent goes on beside the card");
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
