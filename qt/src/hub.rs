//! The chat thread: the session (`session.rs`, the engine's core) runs here, never on the window's
//! thread. The QObjects send it `Msg`s; what the session sends out goes back to them on Qt's
//! thread (`CxxQtThread::queue`). It starts with the first QObject that needs it.
//!
//! Which server it talks to: the one the user's settings point at. Under test
//! (`LLM_PANEL_QT_FAKE`, in a fake home: `main.rs` checks) the profiles are replaced in memory by
//! the scripted server inside this process (`1`); a local model that Start runs as the scripted
//! model server on a port of its own, then that in-process one (`local`); or a local model that
//! can't start (`down`, port 9). Auto-start and idle unload are off, Start runs only the scripted
//! server (`fake_server::install_launchers`), and Stop signals only the process it started, so a
//! test never reaches a real model server.
use crate::app::qobject::Backend;
use crate::chats::qobject::ChatListModel;
use crate::fake_server;
use crate::markdown::Look;
use crate::messages::qobject::MessageModel;
use crate::session::{ARTIFACT_RULE, Act, ChatItem, Out, ServerAct, Session, ViewUpdate};
use crate::tools;
use cxx_qt::CxxQtThread;
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::store::{Attachment, ModelProfile, Settings};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

pub enum Msg {
    /// Something new for the session to take in (the engine's repaint).
    Wake,
    View(u64, CxxQtThread<MessageModel>),
    Gone(u64),
    List(CxxQtThread<ChatListModel>),
    Backend(CxxQtThread<Backend>),
    Look(Look),
    /// Shows a chat in a view; the update comes back on `reply` (the window waits for it).
    Open { view: u64, id: String, cmd: u64, reply: Sender<ViewUpdate> },
    /// The view's next update has all its rows (it missed one).
    Resync(u64),
    NewChat { view: u64, cmd: u64 },
    NewTempChat { view: u64, cmd: u64 },
    Send { view: u64, text: String, atts: Vec<Attachment>, edit: Option<usize>, cmd: u64 },
    Act { view: u64, cmd: u64, act: Act },
    Think(String),
    Setting(String, Value),
    /// Start, Stop, a profile or a context size for the model server.
    Server(ServerAct),
    /// The profiles (with their keys, for the editor) and the one in use.
    Profiles(Sender<(Vec<ModelProfile>, usize)>),
    /// New profiles and the one in use, made from `seen` (what the editor was shown,
    /// `vendors::for_window`), and what happens to each one's key; the answer says why not, if they
    /// weren't taken.
    SetProfiles { profiles: Vec<ModelProfile>, keys: Vec<llm_panel_engine::keys::Edit>, active: usize, seen: serde_json::Value, reply: Sender<Result<(), String>> },
    /// Setup finished: its profile becomes the one in use (keeping the user's own fields of a
    /// profile of its name), with its context size.
    SetupDone { profile: ModelProfile, ctx: u64, reply: Sender<Result<(), String>> },
    /// Glimmer's setup finished: it's in the list of models.
    GlimmerDone,
    /// The Code screen's agent works, or not any more (its local model isn't idle).
    /// The models picked for the Code screen's Plan and Build (profile ids).
    CodeModels(Option<String>, Option<String>),
    /// The Code screen's settings sent before this one are in: its `n`th lot (`Status::code_wrote`).
    CodeWrote(u64),
    /// The memory note's new text.
    SetMemory(String),
    /// Whether the window is in front.
    Active(bool),
    /// The Tools menu's content (`Session::tools`).
    Tools(Sender<Value>),
    /// Opens a tool of the Tools menu in a folder.
    OpenTool { tool: String, dir: String },
    /// What quitting would leave running (`Session::running`).
    Running(Sender<Value>),
    /// The key other devices use the model with; `true` makes a new one.
    ShareKey(bool, Sender<Result<String, String>>),
    Toast(String, bool),
    ListNow(Sender<(Vec<ChatItem>, Vec<String>)>),
    /// Message `msg` of the view's chat as the user copies it ("" if there is none).
    Text { view: u64, msg: usize, reply: Sender<String> },
    /// Message `msg`'s attachments, whole.
    Files { view: u64, msg: usize, reply: Sender<Vec<Attachment>> },
    /// The summary that stands for the view's chat's older messages.
    Summary { view: u64, reply: Sender<String> },
    /// The window closed: stop what's in flight, save, and say when done.
    Quit(Sender<()>),
}

pub struct Hub {
    tx: Sender<Msg>,
}

static HUB: OnceLock<Hub> = OnceLock::new();

pub fn hub() -> &'static Hub {
    HUB.get_or_init(Hub::start)
}

/// Sends a message if the chat thread is running (a QObject going away at exit).
pub fn post(m: Msg) {
    if let Some(h) = HUB.get() {
        h.send(m);
    }
}

/// The quit prompt's "Quit and stop them": quitting stops what runs (`Session::shutdown`).
static STOP_ALL: AtomicBool = AtomicBool::new(false);

pub fn stop_all_on_quit() {
    STOP_ALL.store(true, Ordering::Relaxed);
}

pub fn stopping_all() -> bool {
    STOP_ALL.load(Ordering::Relaxed)
}

/// Lets the session finish (an answer streaming is saved as far as it came), if it was started;
/// and stops what runs, if the quit prompt said to (the model is given the time to exit).
pub fn shutdown() {
    if let Some(h) = HUB.get() {
        let (tx, rx) = channel();
        h.send(Msg::Quit(tx));
        let _ = rx.recv_timeout(Duration::from_secs(if stopping_all() { 20 } else { 5 }));
    }
}

impl Hub {
    fn start() -> Hub {
        let (tx, rx) = channel();
        let wake = tx.clone();
        std::thread::Builder::new().name("chat".into()).spawn(move || run(rx, wake)).expect("the chat thread");
        Hub { tx }
    }

    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
    }

    /// Sends a message that carries a reply channel and waits for the answer, up to `wait`.
    pub fn ask<T>(&self, make: impl FnOnce(Sender<T>) -> Msg, wait: Duration) -> Option<T> {
        let (tx, rx) = channel();
        self.send(make(tx));
        rx.recv_timeout(wait).ok()
    }
}

/// Under test (`LLM_PANEL_QT_FAKE`): the app is a test window.
pub fn testing() -> bool {
    std::env::var_os("LLM_PANEL_QT_FAKE").is_some()
}

/// Under test with scripted models: not with `LLM_PANEL_QT_FAKE=own`, where setup's stand-in engines run as the
/// real ones would, in a network of their own (`main.rs`, qt/kit/setup-real.py).
pub fn scripted() -> bool {
    testing() && !own()
}

pub fn own() -> bool {
    std::env::var("LLM_PANEL_QT_FAKE").is_ok_and(|f| f == "own")
}

/// The settings the session starts with: the user's, or under test those of a test server.
fn settings() -> Settings {
    let mut s = Settings::load();
    let test = match std::env::var("LLM_PANEL_QT_FAKE").as_deref() {
        Ok("1") => vec![fake_server::profile()],
        Ok("local") => {
            let mut l = vec![fake_server::local_profile(), fake_server::profile()];
            // a home with a stand-in Glimmer (tests/glimmer/stand_in.py --make): on a port of its own
            // (a link leads to the real one: only to one that runs already, at the port named)
            let dir = llm_panel_engine::glimmer::folder();
            let real = std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_symlink());
            let port = crate::code_models::glimmer_port();
            if llm_panel_engine::glimmer::missing(&dir).is_empty() && let Some(port) = port.or_else(|| (!real).then(fake_server::free_port)) {
                l.insert(1, ModelProfile { port, ..llm_panel_engine::glimmer::profile() });
            }
            l
        }
        Ok("down") => vec![ModelProfile {
            name: "Stopped model (test)".into(),
            model: "stopped-test".into(),
            use_script: true,
            port: 9,
            ..Default::default()
        }],
        _ => return s,
    };
    // whatever a test starts, it is the scripted model server
    let exe = std::env::current_exe().map(|e| fake_server::shell_word(&e.to_string_lossy())).unwrap_or_default();
    if let Err(e) = fake_server::install_launchers(&exe, &std::env::current_exe().unwrap_or_default()) {
        eprintln!("locallm-app: couldn't write the test launchers: {e}");
    }
    if std::env::var_os("LLM_PANEL_QT_FAKE_TOOLS").is_some()
        && let Err(e) = fake_server::install_tool_stubs()
    {
        eprintln!("locallm-app: couldn't write the test tools: {e}");
    }
    s.profiles = test;
    // the scripted companies beside it (`tests/dsh/fake_vendors.py`)
    if crate::code_models::vendors_port().is_some() {
        use llm_panel_engine::vendor::Vendor;
        for (id, vendor, model, name) in [("claude", Vendor::Anthropic, "claude-opus-5-6", "Claude Opus 5.6"), ("gpt", Vendor::OpenAI, "gpt-6.1-terra", "GPT-6.1 Terra")] {
            let mut p = ModelProfile { id: id.into(), name: name.into(), is_remote: true, vendor, model: model.into(), api_key: "sk-test-secret-good".into(), ..Default::default() };
            crate::vendors::keep_here(&mut p);
            s.profiles.push(p);
        }
    }
    llm_panel_engine::keys::ensure_ids(&mut s.profiles);
    s.active_profile = 0;
    // (with them, the local model starts by itself, as it does unless the user says otherwise)
    s.auto_start = crate::code_models::vendors_port().is_some();
    s.idle_unload_mins = 0;
    s.notify_done = false;
    s
}

fn run(rx: Receiver<Msg>, wake: Sender<Msg>) {
    let repaint = Repaint::new(move || {
        let _ = wake.send(Msg::Wake);
    });
    let rule = cfg!(feature = "webengine").then(|| ARTIFACT_RULE.to_string());
    let mut s = Session::new(settings(), repaint, rule);
    s.set_agent_use(crate::code::agent_use());
    if testing() {
        s.own_server_only();
        s.share_under_test();
        s.set_launcher(tools::stand_in);
    }
    let mut qt = Qt::default();
    loop {
        let wait = if s.busy() { Duration::from_millis(15) } else { Duration::from_millis(250) };
        let first = match rx.recv_timeout(wait) {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut quit = None;
        for m in first.into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            if let Msg::Quit(done) = m {
                quit = Some(done);
                break;
            }
            qt.handle(&mut s, m);
        }
        if let Some(done) = quit {
            s.shutdown(stopping_all());
            qt.dispatch(&mut s);
            let _ = done.send(());
            return;
        }
        if llm_panel_engine::platform::signals::stop_requested() {
            // told to end from outside: the reply so far is saved first, there may be little time
            s.shutdown(false);
            qt.dispatch(&mut s);
            crate::start::ffi::leave();
            // (longer than the coding agent gets to end, for a window that no longer answers)
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(40));
                std::process::exit(143);
            });
            return;
        }
        s.tick();
        qt.dispatch(&mut s);
    }
}

/// The QObjects the session's output goes to.
#[derive(Default)]
struct Qt {
    views: HashMap<u64, CxxQtThread<MessageModel>>,
    list: Option<CxxQtThread<ChatListModel>>,
    backend: Option<CxxQtThread<Backend>>,
}

impl Qt {
    fn handle(&mut self, s: &mut Session, m: Msg) {
        match m {
            Msg::Wake | Msg::Quit(_) => {}
            Msg::View(id, t) => {
                self.views.insert(id, t);
                s.attach(id);
            }
            Msg::Gone(id) => {
                self.views.remove(&id);
                s.detach(id);
            }
            Msg::List(t) => {
                let (items, folders) = s.list();
                let _ = t.queue(move |m| m.set_items(items, folders));
                self.list = Some(t);
            }
            Msg::Backend(t) => {
                if let Some(st) = s.status() {
                    crate::code::status(&st, s.code_settings());
                    let _ = t.queue(move |b| b.set_status(st));
                }
                self.backend = Some(t);
            }
            Msg::Look(l) => s.set_look(l),
            Msg::Open { view, id, cmd, reply } => {
                s.open(view, &id, cmd);
                // the view's new rows are the answer; the rest goes out as usual
                let mut rest = Vec::new();
                let mut reply = Some(reply);
                for o in s.take_out() {
                    match o {
                        Out::View(v, u) if v == view && u.reset && reply.is_some() => {
                            if let Err(e) = reply.take().unwrap().send(u) {
                                rest.push(Out::View(v, e.0));
                            }
                        }
                        o => rest.push(o),
                    }
                }
                self.dispatch_outs(rest, s);
            }
            Msg::Resync(view) => s.resync(view),
            Msg::NewChat { view, cmd } => s.new_chat(view, cmd),
            Msg::NewTempChat { view, cmd } => s.new_temp_chat(view, cmd),
            Msg::Send { view, text, atts, edit, cmd } => s.send(view, text, atts, edit, cmd),
            Msg::Act { view, cmd, act } => s.act(view, cmd, act),
            Msg::Think(level) => s.set_think(&level),
            Msg::Setting(k, v) => s.set_setting(&k, v),
            Msg::Server(act) => s.server(act),
            Msg::Profiles(reply) => {
                let _ = reply.send(s.profiles());
            }
            Msg::CodeModels(plan, build) => s.set_code_models(plan, build),
            Msg::CodeWrote(n) => s.code_wrote = n,
            Msg::SetProfiles { profiles, keys, active, seen, reply } => {
                let _ = reply.send(s.edit_profiles(profiles, &keys, active, &seen));
            }
            Msg::SetupDone { profile, ctx, reply } => {
                let _ = reply.send(s.apply_setup(profile, ctx));
            }
            Msg::GlimmerDone => s.glimmer_installed(),
            Msg::SetMemory(text) => s.set_memory_text(text),
            Msg::Active(on) => s.set_active(on),
            Msg::Tools(reply) => {
                let _ = reply.send(s.tools());
            }
            Msg::OpenTool { tool, dir } => s.open_tool(&tool, &dir),
            Msg::Running(reply) => {
                let _ = reply.send(s.running());
            }
            Msg::ShareKey(new, reply) => {
                let _ = reply.send(s.share_key(new));
            }
            Msg::Toast(text, err) => self.dispatch_outs(vec![Out::Toast { text, err, stay: false }], s),
            Msg::ListNow(reply) => {
                let _ = reply.send(s.list());
            }
            Msg::Text { view, msg, reply } => {
                let _ = reply.send(s.message_text(view, msg).unwrap_or_default());
            }
            Msg::Files { view, msg, reply } => {
                let _ = reply.send(s.attachments(view, msg));
            }
            Msg::Summary { view, reply } => {
                let _ = reply.send(s.summary(view));
            }
        }
    }

    fn dispatch(&mut self, s: &mut Session) {
        let outs = s.take_out();
        self.dispatch_outs(outs, s);
    }

    fn dispatch_outs(&mut self, outs: Vec<Out>, s: &mut Session) {
        let mut gone = Vec::new();
        for o in outs {
            match o {
                Out::List(items, folders) => {
                    if let Some(t) = &self.list {
                        if t.queue(move |m| m.set_items(items, folders)).is_err() {
                            self.list = None;
                        }
                    }
                }
                Out::View(id, u) => {
                    if let Some(t) = self.views.get(&id) {
                        if t.queue(move |m| m.apply(u)).is_err() {
                            gone.push(id);
                        }
                    }
                }
                Out::Status(st) => {
                    crate::code::status(&st, s.code_settings());
                    if let Some(t) = &self.backend {
                        if t.queue(move |b| b.set_status(st)).is_err() {
                            self.backend = None;
                        }
                    }
                }
                Out::Toast { text, err, stay } => {
                    if let Some(t) = &self.backend {
                        let _ = t.queue(move |b| b.show_toast(text, err, stay));
                    }
                }
                Out::Rejected { view, text, atts, edit, reason } => {
                    if let Some(t) = self.views.get(&view) {
                        let _ = t.queue(move |m| m.rejected(text, atts, edit, reason));
                    }
                }
                Out::Fact { view, msg, fact } => {
                    if let Some(t) = self.views.get(&view) {
                        let _ = t.queue(move |m| m.fact(msg, fact));
                    }
                }
                Out::AskSwitch { id, from, to, why } => {
                    if let Some(t) = &self.backend {
                        let _ = t.queue(move |b| b.ask_switch(id, from, to, why));
                    }
                }
                Out::Found { query, hits } => {
                    if let Some(t) = &self.list {
                        let _ = t.queue(move |m| m.show_found(query, hits));
                    }
                }
                Out::Notify { title, body } => {
                    if testing() {
                        println!("notify: {title}");
                    } else {
                        llm_panel_engine::apps::notify_desktop(&title, &body);
                    }
                }
            }
        }
        for id in gone {
            self.views.remove(&id);
            s.detach(id);
        }
    }
}
