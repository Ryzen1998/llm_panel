//! The chat engine for the window: the engine's own headless core (`core::Core`, the daemon's),
//! running in this process, with what a window needs on top of it. Each open chat is made into
//! rows (`rows.rs`), a streaming reply is rendered again at most every `TICK`, and the status the
//! window shows (the model and its server, speeds, Think, memory, artifacts) is kept up to date.
//! Replies get the Qt app's artifact rule while its Artifacts switch is on.
//!
//! There is no Qt in here: `hub.rs` runs a session on a thread of its own and hands what comes
//! `out` to the QObjects. So the window's thread never reads, saves or renders a chat, and the
//! tests drive a session directly (against the scripted server, in a home of their own).
use crate::markdown::Look;
use crate::markdown::Kind;
use crate::rows::{self, Colours, Row, RowKind};
use crate::tools::{self, Launcher, Tool};
use llm_panel_engine::agent_use::AgentUse;
use llm_panel_engine::api;
use llm_panel_engine::core::Core;
use llm_panel_engine::effort::Effort;
use llm_panel_engine::old_artifacts;
use llm_panel_engine::proto::{ChatMeta, Cmd, Ev, FoundChat, StateView};
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::server::{self, Status as Server};
use llm_panel_engine::store::{self, Attachment, Chat, ModelProfile, Settings};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How often a streaming reply is rendered again, at most.
pub const TICK: Duration = Duration::from_millis(33);

/// The least time from one update of something that streams to the next, when the last took the
/// window `us` µs: it has most of its time for the rest (a long table is laid out whole at each).
pub fn rest(us: u32) -> Duration {
    Duration::from_micros(us as u64 * 5).min(Duration::from_millis(500))
}

/// How long a streaming reply waits for the window to take in its last update before it goes on.
const GIVE_UP: Duration = Duration::from_secs(1);

/// How often the status moves while a reply streams (its time and speed), at most.
const STATUS_EVERY: Duration = Duration::from_millis(250);

/// The session's own client id with the core, for commands that aren't a view's (the chat list's,
/// the settings). Views have theirs, from 1.
pub const SELF: u64 = 0;

/// The rule for artifacts, in the system prompt while the Artifacts switch is on.
pub const ARTIFACT_RULE: &str = "Artifacts: for something the user will look at, run or keep (a web page, a small \
app or game, a chart, a diagram, an SVG image, a long document), write an artifact. LocalLM shows it as a card in the \
chat that opens in a pane beside it. Reply normally, without one, for explanations, short code snippets and conversation.

Write it on its own lines, like this:
<artifact id=\"pomodoro-timer\" type=\"html\" title=\"Pomodoro timer\">
<!DOCTYPE html>
<html>…the complete page, with its CSS and JavaScript…</html>
</artifact>

- type: html (a complete page), react (one component with a default export), svg, mermaid or markdown.
- It runs offline. Built in, by script tag from their usual CDN address or by import: React 18, Recharts, Lucide icons, \
Chart.js, ECharts, Plotly, D3, Mermaid, Leaflet; Tailwind, Bootstrap 5, Font Awesome 6, jQuery, Vue 3, Alpine; Three.js 0.159 \
with its add-ons, @react-three/fiber and drei, cannon-es, Pixi, Phaser, p5, Matter; anime.js, framer-motion, canvas-confetti, \
Tone, Howler; marked, markdown-it, react-markdown (remark-gfm), DOMPurify, highlight.js, KaTeX, EasyMDE; lodash, dayjs, \
date-fns, mathjs, PapaParse, xlsx, jsPDF, html2canvas, JSZip, qrcode, SortableJS. react artifacts can also import zustand, \
react-router-dom and shadcn's @/components/ui/*, and use Tailwind classes. Nothing else loads: no GSAP, fonts, images or \
data from the internet.
- To change an artifact, write the whole new version with the same id. Don't repeat its code outside the block.";

/// A row of the chat list: a saved chat, or a folder. The pinned chats,
/// then the folders, each followed by its chats unless it is folded, then the other chats by day.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatItem {
    /// "chat", or "folder" (`title` is its name).
    pub kind: &'static str,
    pub id: String,
    pub title: String,
    /// Its section: "Pinned", "Folders", or a day ("Today", "Yesterday", …).
    pub group: &'static str,
    /// Its file in the store.
    pub path: String,
    pub messages: usize,
    pub pinned: bool,
    /// Its folder, "" for none (a folder's row: its own name).
    pub folder: String,
    pub updated: f64,
    /// When it last changed, short: "14:02" today, "Sat" this week, "Nov 3" this year, "Nov 2024".
    pub when: String,
    /// A reply, a compaction or a send waiting for the model is on its way in it.
    pub live: bool,
    /// A folder's row: how many chats it has, and whether it is folded.
    pub count: usize,
    pub collapsed: bool,
}

/// What the window shows of the app as a whole: `Backend`'s properties. The names are the design's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// "ready", "loading", "stopping", "stopped" or "failed".
    pub server_state: String,
    /// What to do about a server that isn't ready, "" when it is.
    pub server_note: String,
    /// The profile's name ("Qwen4 35B Unbound"), its first word ("Qwen4"), and the model id the
    /// requests name ("qwen4-unbound").
    pub model_name: String,
    pub model_short: String,
    pub model_id: String,
    /// Where the server is: "127.0.0.1:8080".
    pub server_address: String,
    /// The context the server gives a chat, in tokens and as the card writes it ("128K").
    pub context_tokens: u64,
    pub context_size: String,
    /// GB, 0 when unknown.
    pub ram_used: f64,
    pub ram_total: f64,
    pub vram_used: f64,
    pub vram_total: f64,
    /// The size of the chat in front, in tokens.
    pub chat_tokens: u64,
    /// Think, and its level ("Off" while Think is off).
    pub thinking: bool,
    pub think_level: String,
    pub memory: bool,
    pub artifacts: bool,
    /// "74 tok/s": the last reply's speed, and the one streaming now ("~" when estimated).
    pub last_speed: String,
    pub live_speed: String,
    /// The status bar's right side: "generating 71 tok/s", "thinking 4 s", "last reply 74 tok/s"…
    pub activity: String,
    /// A reply, a compaction or a waiting send is in flight (in any chat).
    pub busy: bool,
    /// A message sent now can go out: the model is ready or loading, or a send starts it.
    pub can_send: bool,
    /// How long the reply streaming now has been thinking, in seconds (-1 when it isn't).
    pub think_secs: i64,
    /// Show thinking: a reply's reasoning shows while the model thinks.
    pub show_thinking: bool,
    /// The engine that serves the profile in use: "Basalt", "llama.cpp", "remote".
    pub engine: String,
    /// The profiles, for the model menu and Settings: JSON `[{name, remote, where, active, …}]`.
    pub profiles: String,
    /// The profile in use is an endpoint elsewhere: nothing here to start or stop.
    pub remote: bool,
    /// The context size picked for the local model, in tokens (the server's own may differ).
    pub context_choice: u64,
    /// The settings a window shows (not the profiles): JSON.
    pub settings: String,
    /// The model opened to the user's other devices (`share::ShareView`): JSON, never the key.
    pub share: String,
    /// The local model's server, whichever screen uses it (`proto::LocalView`): its profile's id
    /// ("" for none) and name, its state as `server_state` says it, and its context.
    pub local_id: String,
    pub local_name: String,
    pub local_state: String,
    pub local_ctx: u64,
    /// What the model waits for while it loads, or why it didn't start ("" when there's nothing more
    /// to say than its state).
    pub server_detail: String,
    /// The local model is Glimmer: its preset's key as picked, and the name of the one it runs with.
    pub glimmer: bool,
    pub preset: String,
    pub preset_now: String,
    /// The Code screen's last write to the settings that `settings` holds (`hub::Msg::CodeWrote`).
    pub code_wrote: u64,
}

fn state_name(s: Server) -> &'static str {
    match s {
        Server::Ready => "ready",
        Server::Loading => "loading",
        Server::Stopping => "stopping",
        Server::Stopped => "stopped",
        Server::Crashed => "failed",
    }
}

/// What the model card asks of the model server.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerAct {
    Start,
    Stop,
    /// Use the profile at this index.
    Profile(usize),
    /// This context size; picked while the local model runs, it stops and starts again with it.
    Context(u64),
    /// Glimmer's preset, by its key; picked while it runs, it stops and starts again with it.
    Preset(String),
    /// The answer to `Out::AskSwitch`.
    Switch(String),
}

/// What the model starts again with once it has stopped.
enum Reload {
    Context(u64),
    Preset { id: String, preset: String },
}

/// A view's chat as it changed, for its `MessageModel`.
pub struct ViewUpdate {
    /// Updates go out in this order; the window skips one older than an update it already took.
    pub seq: u64,
    /// The view's last command the session had taken in when it made this.
    pub cmd: u64,
    /// A different chat (or one opened again): all rows are new.
    pub reset: bool,
    /// The rows are in another look: the window's colours for code go too.
    pub relook: bool,
    pub chat_id: String,
    pub title: String,
    /// The chat's own instructions (its system prompt), "" for none.
    pub system: String,
    /// A temporary chat: not saved, listed or searched until it is kept (`Act::Save`).
    pub temporary: bool,
    pub messages: usize,
    pub chat_tokens: u64,
    /// The rows from `start` on are `rows`; those before stay as they are.
    pub start: usize,
    pub rows: Vec<Row>,
    /// Something is on its way for this chat: a reply, a send waiting for the model, a compaction.
    pub streaming: bool,
    pub compacting: bool,
    pub status: String,
    /// A message sent while something was on its way, waiting for it to end ("" for none).
    pub held: String,
    /// That something ended: "" or what went wrong.
    pub done: Option<String>,
    /// The window sets it once it has taken this update in; a streaming reply waits for it.
    pub ack: Arc<AtomicBool>,
    /// How long that took it (µs): the next one waits the longer for it ([`rest`]).
    pub cost: Arc<AtomicU32>,
}

pub enum Out {
    /// The chats, and the folders.
    List(Vec<ChatItem>, Vec<String>),
    View(u64, ViewUpdate),
    Status(Status),
    /// `stay`: until the person closes it.
    Toast { text: String, err: bool, stay: bool },
    /// A send that didn't reach the chat, given back to the view that sent it. `edit`: it was to
    /// take the place of this message of this chat.
    Rejected { view: u64, text: String, atts: Vec<Attachment>, edit: Option<(String, usize)>, reason: String },
    /// Remember this: the fact the model suggests for a message.
    Fact { view: u64, msg: usize, fact: String },
    Found { query: String, hits: Vec<FoundChat> },
    /// `from` is in use (`why`) and has to stop for `to`: the profile's id, for `ServerAct::Switch`.
    AskSwitch { id: String, from: String, to: String, why: String },
    /// A reply ended while the window wasn't in front, and the user asked to be told.
    Notify { title: String, body: String },
}

/// A view's command about its own chat.
pub enum Act {
    Stop,
    Retry(usize),
    /// A reply to the last message, the user's, when it has none.
    Reply,
    Branch(usize, usize),
    Compact,
    Remember(usize, String),
    Forget(usize, String),
    SuggestFact(usize),
    Instructions(String),
    GenTitle,
    Export(String, bool),
    /// Keeps the view's temporary chat: saved and listed from now on.
    Save,
    /// The held message back to the composer, unsent.
    Unhold,
    /// Folds a folder of the list, or unfolds it.
    ToggleFolder(String),
    /// Any other command, as it is (the list's, the settings', search).
    Core(Cmd),
}

/// A message sent while a reply (or a compaction, or a send waiting for the model) was on its way
/// in the same chat: it goes out when that ends well, else back to the composer.
struct Held {
    chat_id: String,
    text: String,
    atts: Vec<Attachment>,
    edit: Option<usize>,
}

impl Held {
    /// What the window shows of it.
    fn shown(&self) -> String {
        match (self.text.trim(), self.atts.len()) {
            ("", 1) => "1 attachment".into(),
            ("", n) => format!("{n} attachments"),
            (t, _) => t.to_string(),
        }
    }
}

/// What a view had on its way.
#[derive(Clone, Copy, PartialEq)]
enum Busy {
    Reply,
    Compact,
    Waiting,
}

/// The reply streaming now, for the status.
struct Live {
    chat_id: String,
    t0: Instant,
    thought: usize,
    answered: usize,
}

struct Fact {
    view: u64,
    msg: usize,
    rx: Receiver<Result<String, String>>,
}

/// What a view's last update said besides its rows.
#[derive(Clone, PartialEq)]
struct Meta {
    cmd: u64,
    chat_id: String,
    title: String,
    system: String,
    temporary: bool,
    messages: usize,
    chat_tokens: u64,
    streaming: bool,
    compacting: bool,
    status: String,
    held: String,
}

/// One window showing a chat.
struct View {
    chat: Option<Chat>,
    /// Each message's key and rows, as last sent.
    cache: Vec<(u64, Vec<Row>)>,
    colours: Colours,
    /// The chat the window has (`""` for none).
    shown_id: String,
    force_reset: bool,
    /// The look changed: every row is made again, in the place it has.
    relook: bool,
    seq: u64,
    cmd: u64,
    /// Pieces of a reply came that aren't rendered yet.
    dirty: bool,
    /// Send an update at the next flush.
    touched: bool,
    last_render: Option<Instant>,
    /// The window took in the last update.
    shown: Arc<AtomicBool>,
    /// ... and how long that took it (µs).
    cost: Arc<AtomicU32>,
    busy_since: Option<Instant>,
    busy: Busy,
    /// What the status line says when nothing is on its way ("" for the server's note), and
    /// whether it is an error.
    status: String,
    status_err: bool,
    /// A send of this view's was given back: the reason, for the end it makes.
    rejected: Option<String>,
    sent: Option<Meta>,
    held: Option<Held>,
    /// What becomes of the held message, decided when what it waited for ends: it goes out, or
    /// back to the composer with why.
    release: Option<Held>,
    give_back: Option<(Held, String)>,
}

impl View {
    fn new() -> Self {
        View {
            chat: None,
            cache: Vec::new(),
            colours: Colours::default(),
            shown_id: String::new(),
            force_reset: true,
            relook: false,
            seq: 0,
            cmd: 0,
            dirty: false,
            touched: true,
            last_render: None,
            shown: Arc::new(AtomicBool::new(true)),
            cost: Arc::default(),
            busy_since: None,
            busy: Busy::Waiting,
            status: String::new(),
            status_err: false,
            rejected: None,
            sent: None,
            held: None,
            release: None,
            give_back: None,
        }
    }
}

pub struct Session {
    core: Core,
    repaint: Repaint,
    profiles: Vec<ModelProfile>,
    /// Each profile's engine (`server::engine_name`), worked out when the profiles change.
    engines: Vec<String>,
    /// A context size picked while the model ran: once it has stopped, it starts with this.
    reload: Option<Reload>,
    /// Under test (`own_server_only`): no local profile may use the owner's server's port.
    test: bool,
    /// The window is in front (a reply that ends while it isn't may be told of).
    active: bool,
    /// The tools the Tools menu opened (their terminals), by the name quitting lists them by.
    opened: Vec<(String, Child)>,
    /// How a tool opens: in a terminal, or under test a stand-in.
    launcher: Launcher,
    has_rule: bool,
    look: Look,
    views: BTreeMap<u64, View>,
    list: Vec<ChatItem>,
    folders: Vec<String>,
    /// The chats as the core lists them, and the chats something is on its way in (for the list).
    chats: Vec<ChatMeta>,
    live_ids: Vec<String>,
    state: Option<StateView>,
    live: Option<Live>,
    last_speed: Option<f64>,
    sent: Option<Status>,
    /// `Status::code_wrote`.
    pub code_wrote: u64,
    status_at: Instant,
    /// The view in front (the last that opened, started or sent to a chat).
    focus: Option<u64>,
    facts: Vec<Fact>,
    out: Vec<Out>,
}

impl Session {
    /// The core with these settings; `repaint` is called when there is something new to take in
    /// (call `tick` then). `rule`: the artifact rule, for a window that can show artifacts.
    pub fn new(settings: Settings, repaint: Repaint, rule: Option<String>) -> Session {
        let profiles = settings.profiles.clone();
        let engines = profiles.iter().map(server::engine_name).collect();
        let has_rule = rule.is_some();
        let mut core = Core::with(settings, repaint.clone());
        core.set_artifacts_rule(rule);
        core.hello(SELF);
        let mut s = Session {
            core,
            repaint,
            profiles,
            engines,
            reload: None,
            test: false,
            active: true,
            opened: Vec::new(),
            launcher: tools::open_in_terminal,
            has_rule,
            look: Look::default(),
            views: BTreeMap::new(),
            list: Vec::new(),
            folders: Vec::new(),
            chats: Vec::new(),
            live_ids: Vec::new(),
            state: None,
            live: None,
            last_speed: None,
            code_wrote: 0,
            sent: None,
            status_at: Instant::now(),
            focus: None,
            facts: Vec::new(),
            out: Vec::new(),
        };
        s.absorb();
        s
    }

    pub fn take_out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    /// The chats as the list shows them now, and the folders.
    pub fn list(&self) -> (Vec<ChatItem>, Vec<String>) {
        (self.list.clone(), self.folders.clone())
    }

    /// The status as last sent.
    pub fn status(&self) -> Option<Status> {
        self.sent.clone()
    }

    /// Something is moving: call `tick` often (else a few times a second is enough).
    pub fn busy(&self) -> bool {
        self.core.streaming()
            || self.core.compacting_chat().is_some()
            || self.core.pending_chat().is_some()
            || !self.facts.is_empty()
            || self.views.values().any(|v| v.dirty)
    }

    pub fn attach(&mut self, view: u64) {
        self.views.insert(view, View::new());
        self.core.hello(view);
        self.focus.get_or_insert(view);
        self.absorb();
    }

    pub fn detach(&mut self, view: u64) {
        if self.views.remove(&view).is_some() {
            self.core.gone(view);
        }
        if self.focus == Some(view) {
            self.focus = self.views.keys().next().copied();
        }
        self.absorb();
    }

    pub fn set_look(&mut self, look: Look) {
        if look == self.look {
            return;
        }
        self.look = look;
        for v in self.views.values_mut() {
            if v.chat.is_some() {
                v.relook = true;
                v.touched = true;
            }
        }
        self.absorb();
    }

    /// Shows this chat in the view.
    pub fn open(&mut self, view: u64, chat_id: &str, cmd: u64) {
        self.give_back_held(view, "Not sent: you opened another chat");
        let Some(v) = self.views.get_mut(&view) else { return };
        v.cmd = cmd;
        v.status.clear();
        v.force_reset = true;
        v.touched = true;
        self.focus = Some(view);
        self.core.handle(view, Cmd::OpenChat { id: chat_id.to_string() });
        self.absorb();
    }

    /// A new, empty chat in the view (saved once it has a message).
    pub fn new_chat(&mut self, view: u64, cmd: u64) {
        self.give_back_held(view, "Not sent: you started a new chat");
        let Some(v) = self.views.get_mut(&view) else { return };
        v.cmd = cmd;
        v.status.clear();
        v.force_reset = true;
        v.touched = true;
        self.focus = Some(view);
        self.core.handle(view, Cmd::NewChat);
        self.absorb();
    }

    /// A temporary chat in the view: never saved unless kept (`Act::Save`); opening another chat
    /// or starting a new one drops it, and stops its reply.
    pub fn new_temp_chat(&mut self, view: u64, cmd: u64) {
        self.give_back_held(view, "Not sent: you started a temporary chat");
        let Some(v) = self.views.get_mut(&view) else { return };
        v.cmd = cmd;
        v.status.clear();
        v.force_reset = true;
        v.touched = true;
        self.focus = Some(view);
        self.core.handle(view, Cmd::NewTempChat);
        self.absorb();
    }

    /// Sends a message to the view's chat (starting one if it has none): `edit` sends it in place
    /// of that message instead, as a new version. While a reply (a compaction, a send waiting for
    /// the model) is on its way in that chat, the message is held and goes out when it ends.
    pub fn send(&mut self, view: u64, text: String, atts: Vec<Attachment>, edit: Option<usize>, cmd: u64) {
        let busy = self.busy_ids();
        let Some(v) = self.views.get_mut(&view) else { return };
        v.cmd = cmd;
        v.touched = true;
        self.focus = Some(view);
        if let Some(chat_id) = v.chat.as_ref().map(|c| c.id.clone()).filter(|id| busy.contains(id)) {
            if v.held.is_some() {
                let reason = "Not sent: a message is already waiting for this reply to end".to_string();
                let edit = edit.map(|i| (chat_id, i));
                self.out.push(Out::Rejected { view, text, atts, edit, reason });
            } else {
                v.held = Some(Held { chat_id, text, atts, edit });
            }
            self.absorb();
            return;
        }
        v.status.clear();
        v.status_err = false;
        self.focus = Some(view);
        if v.chat.is_none() {
            v.force_reset = true;
            self.core.handle(view, Cmd::NewChat);
            self.absorb();
        }
        let Some(id) = self.views.get(&view).and_then(|v| v.chat.as_ref()).map(|c| c.id.clone()) else { return };
        self.core.send_with(view, id, text, atts, edit);
        self.absorb();
    }

    /// The view's next update has all its rows (the window missed one).
    pub fn resync(&mut self, view: u64) {
        if let Some(v) = self.views.get_mut(&view) {
            v.force_reset = true;
            v.touched = true;
        }
        self.absorb();
    }

    /// A command of the view's about its chat, or (`Act::Core`) any other.
    pub fn act(&mut self, view: u64, cmd: u64, act: Act) {
        let chat = self.views.get(&view).and_then(|v| v.chat.as_ref()).map(|c| c.id.clone());
        if let Some(v) = self.views.get_mut(&view) {
            v.cmd = cmd;
            v.touched = true;
            // something new on its way: the last one's status goes
            if matches!(act, Act::Retry(_) | Act::Reply | Act::Compact) {
                v.status.clear();
                v.status_err = false;
            }
        }
        let c = match act {
            Act::Stop => Some(Cmd::Stop),
            Act::Retry(idx) => chat.map(|chat_id| Cmd::Retry { chat_id, idx }),
            Act::Reply => chat.map(|chat_id| Cmd::Reply { chat_id }),
            Act::Branch(idx, target) => chat.map(|chat_id| Cmd::SwitchBranch { chat_id, idx, target }),
            Act::Compact => chat.map(|chat_id| Cmd::Compact { chat_id }),
            Act::Remember(idx, fact) => chat.map(|chat_id| Cmd::Remember { chat_id, idx, fact }),
            Act::Forget(idx, fact) => chat.map(|chat_id| Cmd::Forget { chat_id, idx, fact }),
            Act::Instructions(text) => chat.map(|chat_id| Cmd::SetInstructions { chat_id, text }),
            Act::GenTitle => chat.map(|chat_id| Cmd::GenTitle { chat_id }),
            Act::Export(path, overwrite) => chat.map(|chat_id| Cmd::Export { chat_id, path, overwrite }),
            Act::Save => chat.map(|chat_id| Cmd::SaveChat { chat_id }),
            Act::SuggestFact(idx) => {
                self.suggest_fact(view, idx);
                None
            }
            Act::Unhold => {
                self.give_back_held(view, "");
                None
            }
            Act::ToggleFolder(name) => {
                let mut folded = self.collapsed();
                if folded.contains(&name) {
                    folded.retain(|f| *f != name);
                } else {
                    folded.push(name);
                }
                Some(Cmd::SetSetting { key: "collapsed_folders".into(), value: json!(folded) })
            }
            Act::Core(c) => Some(c),
        };
        let deleted = match &c {
            Some(Cmd::Delete { chat_id }) => Some(chat_id.clone()),
            _ => None,
        };
        #[cfg(feature = "webengine")]
        let kept = match &c {
            Some(Cmd::SaveChat { chat_id }) => Some(chat_id.clone()),
            _ => None,
        };
        if let Some(c) = c {
            self.core.handle(view, c);
        }
        // what a chat's artifacts saved goes with the chat, and is kept once a temporary one is
        #[cfg(feature = "webengine")]
        {
            let on_disk = |id: &str| store::chat_dir().join(format!("{id}.json")).exists();
            if let Some(id) = deleted.as_ref().filter(|id| !on_disk(id)) {
                crate::saved::chat_gone(id);
            }
            if let Some(id) = kept.filter(|id| on_disk(id)) {
                crate::saved::chat_kept(&id);
            }
        }
        // a view showing a chat that was deleted shows nothing
        if let Some(id) = deleted {
            for v in self.views.values_mut().filter(|v| v.chat.as_ref().is_some_and(|c| c.id == id)) {
                v.chat = None;
                v.force_reset = true;
                v.touched = true;
            }
        }
        self.absorb();
    }

    /// Think at this level ("Off", "Low", "High" or "Max"): Off turns Think off and keeps the level.
    pub fn set_think(&mut self, level: &str) {
        let Some(e) = Effort::parse(level) else { return };
        self.core.handle(SELF, Cmd::SetSetting { key: "thinking".into(), value: json!(e.thinks()) });
        if e.thinks() {
            self.core.handle(SELF, Cmd::SetSetting { key: "think_effort".into(), value: json!(e.key()) });
        }
        self.absorb();
    }

    pub fn set_setting(&mut self, key: &str, value: Value) {
        self.core.handle(SELF, Cmd::SetSetting { key: key.to_string(), value });
        self.absorb();
    }

    /// What the Code screen's models come from.
    pub fn code_settings(&self) -> store::Settings {
        self.core.code_settings()
    }

    pub fn set_code_models(&mut self, plan: Option<String>, build: Option<String>) {
        self.core.set_code_models(plan, build);
    }

    /// Under test: the model server is only ever stopped by the pid of the one this session
    /// started (`Core::own_server_only`).
    pub fn own_server_only(&mut self) {
        self.core.own_server_only();
        self.test = true;
    }

    /// The profiles, keys and all, and the one in use.
    pub fn profiles(&self) -> (Vec<ModelProfile>, usize) {
        (self.profiles.clone(), self.state.as_ref().map(|s| s.active_profile).unwrap_or(0))
    }

    /// New profiles and the one in use (Settings, Models). Refused while the local model runs and
    /// the one in use would change, and under test for a local profile on the owner's server's port.
    pub fn set_profiles(&mut self, profiles: Vec<ModelProfile>, active: usize) -> Result<(), String> {
        if self.test && !crate::hub::own() && profiles.iter().any(|p| !p.is_remote && p.port == server::PORT) {
            return Err(format!("Under test, no local profile may use port {}: it's the model server's", server::PORT));
        }
        self.core.set_profiles(profiles, active)?;
        self.profiles_changed();
        Ok(())
    }

    /// The core has other profiles: the window's own copy, which it shows and an edit of them saves.
    fn profiles_changed(&mut self) {
        // (with the ids and the shared keys the core gave them)
        self.profiles = self.core.profiles().0;
        self.engines = self.profiles.iter().map(server::engine_name).collect();
        // (a new key alone shows nowhere, but the Code screen's agent has to hear of it)
        self.sent = None;
        // (the state that names them, and the one in use, comes with the core's next look)
        self.core.tick();
        self.absorb();
    }

    /// The profile editor's save: refused if the profiles aren't the ones it was shown (`seen`) any
    /// more, since saving would drop or undo what changed. The window has no keys (`seen` is
    /// `vendors::for_window`'s): each profile keeps the one saved, or as `edits` says.
    pub fn edit_profiles(&mut self, mut profiles: Vec<ModelProfile>, edits: &[llm_panel_engine::keys::Edit], active: usize, seen: &Value) -> Result<(), String> {
        let (now, at) = self.profiles();
        if crate::vendors::for_window(&now, at) != *seen {
            return Err("The profiles have changed since this was opened, so nothing was saved. Close it and open it again.".into());
        }
        llm_panel_engine::keys::edited(&mut profiles, edits, &self.core.profiles().0)?;
        self.set_profiles(profiles, active)
    }

    /// Setup's finished profile becomes the one in use (`setup::place_setup_profile`), and the model gets setup's context size.
    pub fn apply_setup(&mut self, profile: ModelProfile, ctx: u64) -> Result<(), String> {
        let (mut profiles, _) = self.profiles();
        let active = llm_panel_engine::setup::place_setup_profile(&mut profiles, profile);
        self.set_profiles(profiles, active)?;
        self.core.handle(SELF, Cmd::SetCtx { ctx });
        self.absorb();
        Ok(())
    }

    /// Glimmer's setup is done (under test nothing is there, so the list stays as it is).
    pub fn glimmer_installed(&mut self) {
        self.core.glimmer_installed();
        self.profiles_changed();
    }

    /// The Code screen's word on whether its agent uses the model.
    pub fn set_agent_use(&mut self, agent: AgentUse) {
        self.core.agent = agent;
    }

    /// Whether the window is in front.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    /// How tools open (under test: `tools::stand_in`).
    pub fn set_launcher(&mut self, launcher: Launcher) {
        self.launcher = launcher;
    }

    /// The Tools menu: the model the tools are wired to, the tools offered here and whether each is
    /// installed, and the recent projects.
    pub fn tools(&self) -> Value {
        let list: Vec<Value> = Tool::ALL
            .into_iter()
            .filter(|t| t.offered())
            .map(|t| json!({"key": t.key(), "name": t.name(), "installed": t.program().is_some(), "perProject": t.per_project()}))
            .collect();
        let recent: Vec<Value> =
            self.core.recent_projects().into_iter().map(|p| json!({"label": crate::app::tilde(Path::new(&p)), "path": p})).collect();
        json!({"model": self.profile().name, "tools": list, "recent": recent})
    }

    /// The context the tools are told of: the model's, or the size it will start with.
    fn tool_ctx(&self) -> u64 {
        let Some(st) = &self.state else { return self.profile().default_ctx.max(1) };
        if st.n_ctx > 0 {
            st.n_ctx
        } else if !st.is_remote && st.ctx_sel > 0 {
            st.ctx_sel
        } else {
            self.profile().default_ctx.max(1)
        }
    }

    /// Opens `tool` in a terminal, in the folder `dir` (`~` is the home folder; Hermes Agent's
    /// screen opens in the home folder), wired to the model in use.
    pub fn open_tool(&mut self, key: &str, dir: &str) {
        let Some(tool) = Tool::from_key(key) else { return };
        let home = tools::home();
        let dir = match dir {
            _ if !tool.per_project() => home.to_string_lossy().into_owned(),
            "~" => home.to_string_lossy().into_owned(),
            d => d.strip_prefix("~/").or_else(|| d.strip_prefix("~\\").filter(|_| llm_panel_engine::platform::WINDOWS)).map(|r| home.join(r).to_string_lossy().into_owned()).unwrap_or_else(|| d.to_string()),
        };
        if !Path::new(&dir).is_dir() {
            self.out.push(Out::Toast { text: "That folder no longer exists".into(), err: true, stay: false });
            self.core.forget_project(&dir);
            return;
        }
        let dir = llm_panel_engine::platform::fs::canonicalize(Path::new(&dir)).map(|p| p.to_string_lossy().into_owned()).unwrap_or(dir);
        let launch = match tools::plan(tool, &dir, &self.profile(), self.tool_ctx()) {
            Ok(l) => l,
            Err(e) => {
                self.out.push(Out::Toast { text: e, err: true, stay: false });
                return;
            }
        };
        if let Some(w) = &launch.warning {
            self.out.push(Out::Toast { text: w.clone(), err: true, stay: false });
        }
        match (self.launcher)(&launch) {
            Ok(child) => self.opened.push((launch.label(), child)),
            Err(e) => {
                self.out.push(Out::Toast { text: e, err: true, stay: false });
                return;
            }
        }
        let name = if tool == Tool::Hermes { "Hermes Agent" } else { tool.name() };
        let ready = self.state.as_ref().is_some_and(|s| s.status == Server::Ready);
        let folder = Path::new(&dir).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = if !ready {
            format!("{name} opened — start the model before chatting there")
        } else if tool.per_project() {
            format!("{name} opened in {folder}")
        } else {
            format!("{name} opened")
        };
        self.out.push(Out::Toast { text, err: false, stay: false });
        if tool.per_project() {
            self.core.remember_project(&dir);
        }
    }

    /// What quitting would leave running (`tools::running`), and whether a reply is on its way.
    pub fn running(&mut self) -> Value {
        let local = self.state.as_ref().and_then(|s| s.local.as_ref()).filter(|l| l.status.running()).map(|l| l.name.clone());
        let items = tools::running(local.as_deref(), &mut self.opened, self.test);
        let live = self.state.as_ref().and_then(|s| s.live_chat.clone());
        let chat = live.as_deref().and_then(|id| self.chats.iter().find(|c| c.id == id)).map(|c| c.title.clone()).unwrap_or_default();
        json!({"items": items, "generating": live.is_some(), "replyChat": chat, "devices": self.core.share_active()})
    }

    /// The key other devices send (`Core::share_key`); `new` makes another.
    pub fn share_key(&self, new: bool) -> Result<String, String> {
        self.core.share_key(new)
    }

    /// Under test: the model opened on a loopback address in place of the Tailscale one, with the
    /// names from a file, and an idle "minute" of this length (`LLM_PANEL_QT_SHARE_ADDR`,
    /// `_SHARE_STATUS`, `_IDLE_MS`).
    pub fn share_under_test(&mut self) {
        let var = |n: &str| std::env::var(format!("LLM_PANEL_QT_{n}")).ok();
        self.core.share_stand_in(var("SHARE_ADDR").and_then(|a| a.parse().ok()), var("SHARE_STATUS").map(Into::into));
        if let Some(ms) = var("IDLE_MS").and_then(|v| v.parse().ok()) {
            self.core.idle_minute = Duration::from_millis(ms);
        }
    }

    /// The memory note, as typed (the core tidies it).
    pub fn set_memory_text(&mut self, text: String) {
        self.core.handle(SELF, Cmd::SetMemory { text });
        self.absorb();
    }

    pub fn server(&mut self, act: ServerAct) {
        match act {
            ServerAct::Start => self.core.handle(SELF, Cmd::StartModel),
            ServerAct::Stop => {
                self.reload = None;
                self.core.handle(SELF, Cmd::StopModel);
            }
            ServerAct::Profile(idx) => self.core.handle(SELF, Cmd::SelectProfile { idx }),
            ServerAct::Switch(id) => self.core.handle(SELF, Cmd::SwitchModel { id }),
            ServerAct::Preset(preset) => {
                let Some(st) = self.state.as_ref() else { return };
                let Some(l) = st.local.as_ref().filter(|_| st.preset.as_ref().is_some_and(|p| *p != preset)) else { return };
                let id = l.id.clone();
                if !matches!(l.status, Server::Ready | Server::Loading) {
                    self.core.handle(SELF, Cmd::SetPreset { id, preset });
                } else if self.core.agent.task() {
                    let text = "The coding agent is using the model. Change this when its task ends, or stop the task first.".into();
                    self.out.push(Out::Toast { text, err: true, stay: false });
                } else {
                    self.reload = Some(Reload::Preset { id, preset });
                    self.core.handle(SELF, Cmd::StopModel);
                }
            }
            ServerAct::Context(ctx) => {
                let st = self.state.as_ref();
                let up = st.and_then(|s| s.local.as_ref()).is_some_and(|l| matches!(l.status, Server::Ready | Server::Loading));
                if !up {
                    self.core.handle(SELF, Cmd::SetCtx { ctx });
                } else if st.is_some_and(|s| s.ctx_sel != ctx) && self.core.agent.task() {
                    // (the reload would end the task)
                    let text = "The coding agent is using the model. Change the context size when its task ends, or stop the task first.".into();
                    self.out.push(Out::Toast { text, err: true, stay: false });
                } else if st.is_some_and(|s| s.ctx_sel != ctx) {
                    self.reload = Some(Reload::Context(ctx));
                    self.core.handle(SELF, Cmd::StopModel);
                }
            }
        }
        self.absorb();
    }

    /// A reload waiting for the model to stop: now that it has, it starts with the new size.
    fn reload_now(&mut self) -> bool {
        let stopped = self.state.as_ref().and_then(|s| s.local.as_ref()).is_some_and(|l| matches!(l.status, Server::Stopped | Server::Crashed));
        let Some(r) = self.reload.take_if(|_| stopped) else { return false };
        self.core.handle(SELF, match r {
            Reload::Context(ctx) => Cmd::SetCtx { ctx },
            Reload::Preset { id, preset } => Cmd::SetPreset { id, preset },
        });
        self.core.handle(SELF, Cmd::StartModel);
        true
    }

    /// Message `msg` of the view's chat as the user would copy it: a reply as Markdown, its
    /// artifacts as code blocks; `None` if there is no such message.
    pub fn message_text(&self, view: u64, msg: usize) -> Option<String> {
        let m = self.views.get(&view)?.chat.as_ref()?.messages.get(msg)?;
        Some(if m.role == "user" { m.content.clone() } else { llm_panel_engine::old_artifacts::to_markdown(&m.content).into_owned() })
    }

    /// The attachments of message `msg` of the view's chat, pictures' data and all.
    pub fn attachments(&self, view: u64, msg: usize) -> Vec<Attachment> {
        let id = self.views.get(&view).and_then(|v| v.chat.as_ref()).map(|c| c.id.as_str());
        id.map(|id| self.core.attachments(id, msg)).unwrap_or_default()
    }

    /// The summary the model reads in place of the view's chat's older messages ("" for none).
    pub fn summary(&self, view: u64) -> String {
        let c = self.views.get(&view).and_then(|v| v.chat.as_ref()).and_then(|c| c.compact.as_ref());
        c.map(|c| c.summary.clone()).unwrap_or_default()
    }

    /// The chats something is on its way in: a reply, a send waiting for the model, a compaction.
    fn busy_ids(&self) -> Vec<String> {
        [self.core.live_chat(), self.core.pending_chat(), self.core.compacting_chat()].into_iter().flatten().map(String::from).collect()
    }

    /// The folders folded in the list (the settings').
    fn collapsed(&self) -> Vec<String> {
        let v = self.state.as_ref().and_then(|s| s.settings.get("collapsed_folders").cloned());
        v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    /// The view's held message goes back to its composer, unsent (`why`: what the window says).
    fn give_back_held(&mut self, view: u64, why: &str) {
        if let Some(h) = self.views.get_mut(&view).and_then(|v| v.held.take()) {
            self.out.push(Out::Rejected { view, text: h.text, atts: h.atts, edit: h.edit.map(|i| (h.chat_id, i)), reason: why.to_string() });
            if let Some(v) = self.views.get_mut(&view) {
                v.touched = true;
            }
        }
    }

    /// The list again, if what it shows has changed (the chats, the folders, what is folded,
    /// where something is on its way).
    fn relist(&mut self) {
        let items = items(&self.chats, &self.folders, &self.collapsed(), &self.live_ids);
        if items != self.list {
            self.list = items.clone();
            self.out.push(Out::List(items, self.folders.clone()));
        }
    }

    /// What was decided for held messages when what they waited for ended: send them, or give
    /// them back.
    fn release_held(&mut self) {
        let ids: Vec<u64> = self.views.iter().filter(|(_, v)| v.release.is_some() || v.give_back.is_some()).map(|(&id, _)| id).collect();
        let mut sent = false;
        for id in ids {
            let Some(v) = self.views.get_mut(&id) else { continue };
            let (back, go) = (v.give_back.take(), v.release.take());
            v.touched = true;
            if let Some((h, reason)) = back {
                self.out.push(Out::Rejected { view: id, text: h.text, atts: h.atts, edit: h.edit.map(|i| (h.chat_id, i)), reason });
            }
            if let Some(h) = go {
                v.status.clear();
                v.status_err = false;
                self.core.send_with(id, h.chat_id, h.text, h.atts, h.edit);
                sent = true;
            }
        }
        if sent {
            self.absorb_events();
            self.flush();
        }
    }

    /// Stops what is in flight and saves what there is (the window is closing). The model server
    /// is left as it is.
    /// The window closed: what's on its way stops and is saved as far as it came. `stop_all`
    /// (the quit prompt's "Quit and stop them"): the local model, the tools this window opened and
    /// the coding agents the panel launched stop too;
    /// under test only what this session started.
    pub fn shutdown(&mut self, stop_all: bool) {
        let stopped = if stop_all { self.running()["items"].as_array().cloned().unwrap_or_default() } else { Vec::new() };
        if stop_all {
            tools::stop_all(&mut self.opened, self.test);
        }
        self.core.shutdown(stop_all);
        // (the window is gone, so a toast wouldn't be seen)
        let unsaved = self.core.unsaved().join(", ");
        if !unsaved.is_empty() {
            self.out.push(Out::Notify { title: "A chat couldn't be saved".into(), body: format!("The last changes to these are lost: {unsaved}. Is the disk full?") });
        }
        if stop_all {
            // (the server's own watch kills it if it ignores the stop: it has the time to)
            self.core.wait_model_gone();
            if !stopped.is_empty() {
                let names: Vec<&str> = stopped.iter().filter_map(Value::as_str).collect();
                self.out.push(Out::Notify { title: "LocalLM closed".into(), body: format!("Gracefully stopped: {}", names.join(", ")) });
            }
        }
        self.absorb();
    }

    /// Takes in what came (pieces of a reply, server status, results) and sends what changed.
    pub fn tick(&mut self) {
        self.core.tick();
        self.absorb_events();
        let mut i = 0;
        while i < self.facts.len() {
            match self.facts[i].rx.try_recv() {
                Ok(r) => {
                    let f = self.facts.remove(i);
                    match r {
                        Ok(fact) => self.out.push(Out::Fact { view: f.view, msg: f.msg, fact }),
                        Err(e) if e == api::CANCELLED => {}
                        Err(e) => self.out.push(Out::Toast { text: format!("Couldn't suggest a fact: {e}"), err: true, stay: false }),
                    }
                }
                Err(TryRecvError::Empty) => i += 1,
                Err(TryRecvError::Disconnected) => {
                    self.facts.remove(i);
                }
            }
        }
        // a streaming reply: again once a `TICK` has passed and the window took in the last one
        // (or hasn't said so for a long while: then it never will)
        for v in self.views.values_mut() {
            let since = v.last_render.map(|t| t.elapsed());
            let shown = v.shown.load(Ordering::Acquire) || since.is_some_and(|t| t >= GIVE_UP);
            if v.dirty && shown && since.is_none_or(|t| t >= TICK.max(rest(v.cost.load(Ordering::Relaxed)))) {
                v.touched = true;
            }
        }
        self.flush();
        self.update_status();
    }

    fn absorb(&mut self) {
        self.absorb_events();
        self.flush();
        self.update_status();
    }

    fn absorb_events(&mut self) {
        for (to, ev) in self.core.take_out() {
            // answers to the session's own commands are for everyone
            let to = to.filter(|&c| c != SELF);
            match ev {
                Ev::State(st) => {
                    self.state = Some(st);
                    for v in self.views.values_mut() {
                        v.touched = true;
                    }
                    // (what is folded is a setting)
                    self.relist();
                }
                Ev::Chats { chats, folders } => {
                    // (every folder has a row: a change of folders changes the list)
                    self.chats = chats;
                    self.folders = folders;
                    self.relist();
                }
                Ev::Chat { chat } => self.on_chat(to, *chat),
                Ev::Delta { chat_id, reasoning, content } => self.on_delta(&chat_id, &reasoning, &content),
                // the chat itself comes next, to the same view
                Ev::Created { .. } => {}
                Ev::Toast { text, err } => {
                    if let Some(v) = to.and_then(|c| self.views.get_mut(&c)) {
                        v.status = text.clone();
                        v.status_err = err;
                        v.touched = true;
                    }
                    // the settings couldn't be read: the only word on it, so it waits to be closed
                    let stay = err && self.core.load_error() == Some(text.as_str());
                    self.out.push(Out::Toast { text, err, stay });
                }
                Ev::SendRejected { chat_id, text, attachments, edit, reason, .. } => {
                    // refused because the model isn't running: say what to do
                    let reason = match self.state.as_ref().map(|s| &s.status) {
                        Some(Server::Stopped | Server::Crashed) => Some(self.server_note()).filter(|n| !n.is_empty()).unwrap_or(reason),
                        _ => reason,
                    };
                    let view = to.unwrap_or(SELF);
                    if let Some(v) = self.views.get_mut(&view) {
                        v.status = reason.clone();
                        v.rejected = Some(reason.clone());
                        v.touched = true;
                    }
                    self.out.push(Out::Rejected { view, text, atts: attachments, edit: edit.map(|i| (chat_id, i)), reason });
                }
                Ev::NoChat { id } => {
                    if let Some(v) = to.and_then(|c| self.views.get_mut(&c)) {
                        if v.chat.as_ref().is_none_or(|c| c.id == id) {
                            v.chat = None;
                            v.force_reset = true;
                            v.status = "That chat no longer exists".into();
                            v.touched = true;
                        }
                    }
                }
                Ev::ExportExists { path, .. } => self.out.push(Out::Toast { text: format!("{path} already exists"), err: true, stay: false }),
                Ev::AskSwitch { id, from, to, why } => self.out.push(Out::AskSwitch { id, from, to, why }),
                Ev::Found { query, hits } => self.out.push(Out::Found { query, hits }),
                Ev::Log { .. } | Ev::Bye => {}
            }
        }
        if self.reload_now() {
            self.absorb_events();
        }
    }

    fn on_chat(&mut self, to: Option<u64>, chat: Chat) {
        // the reply that was streaming has ended: its speed is the last one; with the window
        // elsewhere, a notification says so (Tell me when a reply is done)
        if self.live.as_ref().is_some_and(|l| l.chat_id == chat.id) && self.core.live_chat() != Some(chat.id.as_str()) {
            let reply = chat.messages.last().filter(|m| m.role == "assistant");
            if let Some(t) = reply.and_then(|m| m.tps) {
                self.last_speed = Some(t);
            }
            let notify = self.state.as_ref().and_then(|s| s.settings.get("notify_done")).and_then(Value::as_bool).unwrap_or(false);
            if let Some(m) = reply.filter(|m| notify && !self.active && m.error.is_none()) {
                let body = old_artifacts::to_markdown(&m.content).chars().take(200).collect();
                self.out.push(Out::Notify { title: format!("Reply ready — {}", chat.title), body });
            }
        }
        for (&id, v) in self.views.iter_mut() {
            let mine = match to {
                // the answer to the view's own open or new chat
                Some(c) => c == id,
                None => v.chat.as_ref().is_some_and(|c| c.id == chat.id),
            };
            if mine {
                v.chat = Some(chat.clone());
                v.touched = true;
            }
        }
    }

    fn on_delta(&mut self, chat_id: &str, reasoning: &str, content: &str) {
        self.sync_live();
        if let Some(l) = self.live.as_mut().filter(|l| l.chat_id == chat_id) {
            l.thought += reasoning.chars().count();
            l.answered += content.chars().count();
        }
        for v in self.views.values_mut() {
            let Some(c) = v.chat.as_mut().filter(|c| c.id == chat_id) else { continue };
            if let Some(m) = c.messages.last_mut().filter(|m| m.role == "assistant") {
                m.reasoning.push_str(reasoning);
                m.content.push_str(content);
                v.dirty = true;
            }
        }
    }

    fn sync_live(&mut self) {
        match self.core.live_chat() {
            Some(id) if self.live.as_ref().is_none_or(|l| l.chat_id != id) => {
                self.live = Some(Live { chat_id: id.to_string(), t0: Instant::now(), thought: 0, answered: 0 })
            }
            None => self.live = None,
            _ => {}
        }
    }

    fn flush(&mut self) {
        self.sync_live();
        let busy = self.busy_ids();
        if busy != self.live_ids {
            self.live_ids = busy;
            self.relist();
        }
        let ids: Vec<u64> = self.views.iter().filter(|(_, v)| v.touched).map(|(&id, _)| id).collect();
        for id in ids {
            if let Some(u) = self.view_update(id) {
                self.out.push(Out::View(id, u));
            }
        }
        self.release_held();
    }

    fn view_update(&mut self, id: u64) -> Option<ViewUpdate> {
        let live = self.core.live_chat().map(String::from);
        let pending = self.core.pending_chat().map(String::from);
        let compacting = self.core.compacting_chat().map(String::from);
        let note = self.server_note();
        let look = self.look.clone();
        let v = self.views.get_mut(&id)?;
        v.touched = false;
        let chat_id = v.chat.as_ref().map(|c| c.id.clone()).unwrap_or_default();
        let is = |x: &Option<String>| !chat_id.is_empty() && x.as_deref() == Some(chat_id.as_str());
        let (replying, waiting, compact_now) = (is(&live), is(&pending), is(&compacting));
        let busy = replying || waiting || compact_now;

        // rows: only the messages that changed are made again
        let reset = std::mem::take(&mut v.force_reset) || v.shown_id != chat_id;
        if reset {
            v.cache.clear();
            v.colours.clear();
        }
        // (only what the rows are made with changed: the window keeps them, its place and what is
        // selected in them)
        let relook = std::mem::take(&mut v.relook) && !reset;
        if relook {
            v.colours.clear();
        }
        let empty = Vec::new();
        let msgs = v.chat.as_ref().map(|c| &c.messages).unwrap_or(&empty);
        let upto = v.chat.as_ref().and_then(|c| c.compact.as_ref()).map(|c| c.upto);
        let mut first_changed: Option<usize> = None;
        for (i, m) in msgs.iter().enumerate() {
            let streaming = replying && i + 1 == msgs.len() && m.role == "assistant";
            let compacted = upto.is_some_and(|u| u > 0 && u == i);
            let k = rows::key(m, i, streaming, compacted);
            if !relook && v.cache.get(i).is_some_and(|(ck, _)| *ck == k) {
                continue;
            }
            let rows = rows::rows_of(m, i, streaming, compacted, &look);
            // (its last update too: the colours are there, and the window needn't make them)
            let was_streaming = v.cache.get(i).is_some_and(|(_, old)| old.first().is_some_and(|r| r.streaming));
            if streaming || was_streaming {
                v.colours.fill(&rows, &look);
            }
            if !streaming && was_streaming {
                v.colours.clear();
            }
            if i < v.cache.len() {
                v.cache[i] = (k, rows);
            } else {
                v.cache.push((k, rows));
            }
            first_changed.get_or_insert(i);
        }
        if v.cache.len() > msgs.len() {
            v.cache.truncate(msgs.len());
            first_changed.get_or_insert(msgs.len());
        }
        // each artifact's version: its blocks with the same id along the chat (a new version
        // changes the cards of the ones before it)
        let places = v.cache.iter().enumerate().flat_map(|(mi, (_, rows))| {
            rows.iter().enumerate().filter(|(_, r)| r.kind == RowKind::Block(Kind::Artifact) && !r.block.id.is_empty()).map(move |(ri, r)| ((mi, ri), r.block.id.as_str()))
        });
        let mut numbered: Vec<(usize, usize, usize, usize)> = Vec::new();
        for versions in old_artifacts::index_by(places).into_values() {
            let n = versions.len();
            numbered.extend(versions.into_iter().enumerate().map(|(k, (mi, ri))| (mi, ri, k + 1, n)));
        }
        for (mi, ri, ver, of) in numbered {
            let r = &mut v.cache[mi].1[ri];
            if (r.art_version, r.art_versions) != (ver, of) {
                r.art_version = ver;
                r.art_versions = of;
                first_changed = Some(first_changed.map_or(mi, |f| f.min(mi)));
            }
        }
        let from = if reset { 0 } else { first_changed.unwrap_or(msgs.len()) };
        let start: usize = v.cache[..from].iter().map(|(_, r)| r.len()).sum();
        let rows: Vec<Row> = v.cache[from..].iter().flat_map(|(_, r)| r.iter().cloned()).collect();

        // the end of what was on its way
        let last = msgs.last();
        let mut done = None;
        if busy {
            v.busy_since.get_or_insert_with(Instant::now);
            v.busy = if compact_now {
                Busy::Compact
            } else if replying {
                Busy::Reply
            } else {
                Busy::Waiting
            };
            v.rejected = None;
        } else if let Some(t0) = v.busy_since.take() {
            let reply = last.filter(|m| m.role == "assistant");
            let err = reply.and_then(|m| m.error.clone());
            // why a held message doesn't go out ("" if it does)
            let not_sent: String;
            if let Some(why) = v.rejected.take() {
                v.status = why.clone();
                not_sent = format!("Not sent: {why}");
                done = Some(why);
            } else if v.busy == Busy::Compact {
                // its toast says how it went ("Conversation compacted", "Compact failed: …"); none: stopped
                if v.status.is_empty() {
                    v.status = "Stopped".into();
                }
                let well = !v.status_err && v.status != "Stopped";
                not_sent = if well { String::new() } else { "Not sent: the compaction didn't finish".into() };
                done = Some(if v.status_err { v.status.clone() } else { String::new() });
            } else {
                let stopped = reply.is_some_and(|m| m.stopped);
                v.status = match (&err, stopped) {
                    (Some(e), _) => e.clone(),
                    (None, true) => "Stopped".into(),
                    _ => format!("Done in {:.1} s", t0.elapsed().as_secs_f64()),
                };
                not_sent = match (&err, stopped) {
                    (Some(_), _) => "Not sent: the reply failed".into(),
                    (None, true) => "Not sent: you stopped the reply".into(),
                    _ => String::new(),
                };
                done = Some(err.unwrap_or_default());
            }
            if let Some(h) = v.held.take() {
                if not_sent.is_empty() && h.chat_id == chat_id {
                    v.release = Some(h);
                } else {
                    v.give_back = Some((h, if not_sent.is_empty() { "Not sent".into() } else { not_sent }));
                }
            }
        } else if let Some(why) = v.rejected.take() {
            // given back before it was on its way at all
            done = Some(why);
        }
        let status = if busy {
            if compact_now {
                "Compacting…".into()
            } else if waiting {
                if v.status.is_empty() { "Waiting for the model…".into() } else { v.status.clone() }
            } else if last.is_some_and(|m| m.content.is_empty() && !m.reasoning.is_empty()) {
                "Thinking…".into()
            } else {
                "Writing…".into()
            }
        } else if !v.status.is_empty() {
            v.status.clone()
        } else {
            note
        };

        let chat = v.chat.as_ref();
        let meta = Meta {
            cmd: v.cmd,
            title: chat.map(|c| c.title.clone()).unwrap_or_default(),
            system: chat.map(|c| c.system.clone()).unwrap_or_default(),
            temporary: chat.is_some_and(|c| c.temporary),
            messages: msgs.len(),
            chat_tokens: chat.map(|c| c.ctx_tokens).unwrap_or(0),
            chat_id,
            streaming: busy,
            compacting: compact_now,
            status,
            held: v.held.as_ref().map(Held::shown).unwrap_or_default(),
        };
        v.dirty = false;
        // nothing the window shows has changed (a server poll, a piece that renders the same)
        if !reset && rows.is_empty() && done.is_none() && v.sent.as_ref() == Some(&meta) {
            return None;
        }
        v.sent = Some(meta.clone());
        v.seq += 1;
        v.last_render = Some(Instant::now());
        v.shown_id = meta.chat_id.clone();
        v.shown.store(false, Ordering::Release);
        Some(ViewUpdate {
            seq: v.seq,
            cmd: meta.cmd,
            reset,
            relook,
            title: meta.title,
            system: meta.system,
            temporary: meta.temporary,
            messages: meta.messages,
            chat_tokens: meta.chat_tokens,
            chat_id: meta.chat_id,
            start,
            rows,
            streaming: meta.streaming,
            compacting: meta.compacting,
            status: meta.status,
            held: meta.held,
            done,
            ack: v.shown.clone(),
            cost: v.cost.clone(),
        })
    }

    fn suggest_fact(&mut self, view: u64, idx: usize) {
        let Some(m) = self.views.get(&view).and_then(|v| v.chat.as_ref()).and_then(|c| c.messages.get(idx)) else { return };
        let (text, from_user) = (m.content.clone(), m.role == "user");
        let rx = api::one_line_fact(self.profile(), text, from_user, Arc::new(AtomicBool::new(false)), self.repaint.clone());
        self.facts.push(Fact { view, msg: idx, rx });
    }

    fn profile(&self) -> ModelProfile {
        let i = self.state.as_ref().map(|s| s.active_profile).unwrap_or(0);
        self.profiles.get(i).or(self.profiles.first()).cloned().unwrap_or_default()
    }

    fn update_status(&mut self) {
        let st = self.make_status();
        if self.sent.as_ref() == Some(&st) {
            return;
        }
        // while a reply streams its time and speed change all the time: a few times a second
        let only_time = self.sent.as_ref().is_some_and(|s| {
            Status { activity: st.activity.clone(), live_speed: st.live_speed.clone(), think_secs: st.think_secs, ..s.clone() } == st
        });
        if only_time && self.status_at.elapsed() < STATUS_EVERY {
            return;
        }
        self.status_at = Instant::now();
        self.sent = Some(st.clone());
        self.out.push(Out::Status(st));
    }

    fn make_status(&self) -> Status {
        let Some(st) = &self.state else { return Status::default() };
        let set = &st.settings;
        let flag = |k: &str, d: bool| set.get(k).and_then(Value::as_bool).unwrap_or(d);
        let thinking = flag("thinking", false);
        let level = set.get("think_effort").cloned().map(Effort::from).unwrap_or_default();
        let profile = self.profile();
        let gb = |mib: u64| (mib as f64 / 1024.0 * 10.0).round() / 10.0;
        let (ram_used, ram_total) = st.ram.map(|(u, t)| (gb(u), gb(t))).unwrap_or_default();
        let (vram_used, vram_total) = st.vram.map(|(u, t)| (gb(u), gb(t))).unwrap_or_default();
        let chat_tokens = self.focus.and_then(|f| self.views.get(&f)).and_then(|v| v.chat.as_ref()).map(|c| c.ctx_tokens).unwrap_or(0);
        Status {
            server_state: state_name(st.status).into(),
            server_note: self.server_note(),
            model_name: st.profile.clone(),
            model_short: llm_panel_engine::glimmer::short_name(&st.profile).to_string(),
            model_id: profile.api_model_id().to_string(),
            server_address: address(&profile),
            context_tokens: st.n_ctx,
            // a local model that isn't up starts with the size picked for it
            context_size: if !st.is_remote && st.status != Server::Ready && st.ctx_sel > 0 {
                store::fmt_k(st.ctx_sel)
            } else if st.n_ctx > 0 {
                store::fmt_k(st.n_ctx)
            } else {
                String::new()
            },
            ram_used,
            ram_total,
            vram_used,
            vram_total,
            chat_tokens,
            thinking,
            think_level: match (Effort::effective(thinking, level), profile.facts()) {
                // (a company's model has its own levels: the nearest, and Off when it has none)
                (e, Some(m)) => m.level(e).unwrap_or(Effort::Off),
                (e, None) => e,
            }
            .name()
            .to_string(),
            memory: flag("memory", true),
            // (a window that can't show artifacts gives no rule: the model writes none)
            artifacts: self.has_rule && flag("artifacts", true),
            last_speed: self.last_speed.map(rows::speed).unwrap_or_default(),
            live_speed: self.live.as_ref().map(|l| self.live_speed(l)).unwrap_or_default(),
            activity: self.activity(),
            busy: st.live_chat.is_some() || st.compacting.is_some() || st.queued,
            can_send: match st.status {
                Server::Ready | Server::Loading => true,
                Server::Stopping => false,
                Server::Stopped | Server::Crashed => !st.is_remote && st.settings.get("auto_start").and_then(Value::as_bool).unwrap_or(true),
            },
            think_secs: self.live.as_ref().filter(|l| l.answered == 0 && l.thought > 0).map(|l| l.t0.elapsed().as_secs() as i64).unwrap_or(-1),
            show_thinking: flag("show_thinking", false),
            engine: self.engines.get(st.active_profile).cloned().unwrap_or_default(),
            profiles: self.profiles_json(st.active_profile),
            remote: st.is_remote,
            context_choice: st.ctx_sel,
            settings: st.settings.to_string(),
            share: serde_json::to_string(&st.share).unwrap_or_default(),
            local_id: st.local.as_ref().map(|l| l.id.clone()).unwrap_or_default(),
            local_name: st.local.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
            local_state: st.local.as_ref().map(|l| state_name(l.status)).unwrap_or_default().into(),
            local_ctx: st.local.as_ref().map(|l| l.n_ctx).unwrap_or_default(),
            server_detail: st.note.clone(),
            glimmer: st.preset.is_some(),
            preset: st.preset.clone().unwrap_or_default(),
            preset_now: st.preset_now.clone(),
            code_wrote: self.code_wrote,
        }
    }

    /// The profiles as the model menu and Settings list them (no API keys).
    fn profiles_json(&self, active: usize) -> String {
        let list: Vec<Value> = self
            .profiles
            .iter()
            .enumerate()
            .map(|(i, p)| {
                json!({
                    "id": p.id,
                    "name": p.name,
                    "remote": p.is_remote,
                    // the menu's hint: "local", or the host of an endpoint elsewhere
                    "where": p.company().map(|v| v.name().to_string()).unwrap_or_else(|| if p.is_remote { address(p).split(':').next().unwrap_or_default().to_string() } else { "local".into() }),
                    "address": address(p),
                    "url": if p.is_remote && p.company().is_none() { p.base_url.clone() } else { String::new() },
                    "company": p.company().map(|v| v.name()).unwrap_or_default(),
                    "noKey": p.company().is_some() && p.api_key.trim().is_empty(),
                    "levels": p.levels().iter().map(|l| l.key()).collect::<Vec<_>>(),
                    "glimmer": p.is_glimmer(),
                    "model": p.api_model_id(),
                    "file": if p.is_remote { String::new() } else { p.model.clone() },
                    "engine": self.engines.get(i).cloned().unwrap_or_default(),
                    "active": i == active,
                })
            })
            .collect();
        Value::Array(list).to_string()
    }

    /// The reply's speed as the server reports it, else an estimate from its length ("~").
    fn live_speed(&self, l: &Live) -> String {
        if let Some(t) = self.core.live_speed() {
            return rows::speed(t);
        }
        let secs = l.t0.elapsed().as_secs_f64();
        let chars = l.thought + l.answered;
        if secs < 0.5 || chars == 0 {
            return String::new();
        }
        format!("~{}", rows::speed(chars as f64 / 3.8 / secs))
    }

    fn activity(&self) -> String {
        if let Some(l) = &self.live {
            if l.answered == 0 && l.thought > 0 {
                return format!("thinking {} s", l.t0.elapsed().as_secs());
            }
            let speed = self.live_speed(l);
            return if speed.is_empty() { "generating".into() } else { format!("generating {speed}") };
        }
        if self.core.compacting_chat().is_some() {
            return "compacting the chat".into();
        }
        if self.core.pending_chat().is_some() {
            return "waiting for the model".into();
        }
        self.last_speed.map(|t| format!("last reply {}", rows::speed(t))).unwrap_or_default()
    }

    /// What to do about the model server while it isn't ready ("" when it is).
    fn server_note(&self) -> String {
        let Some(st) = &self.state else { return String::new() };
        let auto = st.settings.get("auto_start").and_then(Value::as_bool).unwrap_or(true);
        let (what, again) = match st.status {
            Server::Ready => return String::new(),
            Server::Loading if !st.note.is_empty() => return format!("The model is loading: {}.", st.note.trim_end_matches('.')),
            Server::Loading => return "The model is loading…".into(),
            Server::Stopping => return "The model server is stopping…".into(),
            // (its own words end with a full stop)
            Server::Crashed if !st.note.is_empty() => (st.note.trim_end_matches('.'), " again"),
            Server::Crashed => ("The model server stopped unexpectedly (Ctrl+L shows its log)", " again"),
            Server::Stopped => ("The model server isn't running", ""),
        };
        if auto && !st.is_remote {
            format!("{what}: sending a message starts it{again}.")
        } else {
            format!("{what}: press Start, under the chats.")
        }
    }
}

/// Where the profile's server is, "host:port".
fn address(p: &ModelProfile) -> String {
    if !p.is_remote {
        return format!("127.0.0.1:{}", p.port);
    }
    let base = p.address();
    let rest = base.split_once("://").map_or(base.as_str(), |(_, r)| r);
    rest.split('/').next().unwrap_or_default().to_string()
}

/// The list as the sidebar has it: the pinned chats; the folders, each with its chats (not the
/// pinned ones) unless it is folded; then the other chats by day. Newest first in each; chats with
/// no message yet are left out.
fn items(chats: &[ChatMeta], folders: &[String], collapsed: &[String], live: &[String]) -> Vec<ChatItem> {
    let now = chrono::Local::now();
    let dir = store::chat_dir();
    let mut chats: Vec<&ChatMeta> = chats.iter().filter(|c| c.messages > 0).collect();
    chats.sort_by(|a, b| b.updated.total_cmp(&a.updated));
    let item = |c: &ChatMeta, group: &'static str| ChatItem {
        kind: "chat",
        id: c.id.clone(),
        title: c.title.clone(),
        group,
        path: dir.join(format!("{}.json", c.id)).to_string_lossy().into_owned(),
        messages: c.messages,
        pinned: c.pinned,
        folder: c.folder.clone().unwrap_or_default(),
        updated: c.updated,
        when: short_time(now, c.updated),
        live: live.contains(&c.id),
        count: 0,
        collapsed: false,
    };
    let mut out: Vec<ChatItem> = chats.iter().filter(|c| c.pinned).map(|c| item(c, "Pinned")).collect();
    for f in folders {
        let inside: Vec<&&ChatMeta> = chats.iter().filter(|c| !c.pinned && c.folder.as_deref() == Some(f.as_str())).collect();
        let folded = collapsed.contains(f);
        out.push(ChatItem {
            kind: "folder",
            id: String::new(),
            title: f.clone(),
            group: "Folders",
            path: String::new(),
            messages: 0,
            pinned: false,
            folder: f.clone(),
            updated: 0.0,
            when: String::new(),
            live: inside.iter().any(|c| live.contains(&c.id)),
            count: inside.len(),
            collapsed: folded,
        });
        if !folded {
            out.extend(inside.into_iter().map(|c| item(c, "Folders")));
        }
    }
    let filed = |c: &ChatMeta| c.folder.as_ref().is_some_and(|f| folders.contains(f));
    out.extend(chats.iter().filter(|c| !c.pinned && !filed(c)).map(|c| item(c, day_group(now.date_naive(), c.updated))));
    out
}

/// A chat's time as the list shows it: "14:02" today, the day's name this week ("Sat"), "Nov 3"
/// this year, "Nov 2024" before.
pub fn short_time(now: chrono::DateTime<chrono::Local>, ts: f64) -> String {
    let Some(then) = chrono::DateTime::from_timestamp(ts as i64, 0).map(|d| d.with_timezone(&chrono::Local)) else { return String::new() };
    let days = (now.date_naive() - then.date_naive()).num_days();
    if days <= 0 {
        then.format("%H:%M").to_string()
    } else if days < 7 {
        then.format("%a").to_string()
    } else if then.format("%Y").to_string() == now.format("%Y").to_string() {
        then.format("%b %-d").to_string()
    } else {
        then.format("%b %Y").to_string()
    }
}

/// The sidebar's day groups.
pub fn day_group(today: chrono::NaiveDate, ts: f64) -> &'static str {
    let then = chrono::DateTime::from_timestamp(ts as i64, 0).map(|d| d.with_timezone(&chrono::Local));
    let Some(then) = then else { return "Older" };
    match (today - then.date_naive()).num_days() {
        ..=0 => "Today",
        1 => "Yesterday",
        2..=7 => "Previous 7 days",
        8..=30 => "Previous 30 days",
        _ => "Older",
    }
}

#[cfg(test)]
mod tests {
    //! Each test runs in a child process of its own (`isolated`), with a home and a runtime
    //! folder of its own: the store's folder is `$HOME/local-llm`, the scripted server keeps every
    //! request, and both are per process. The model is always the scripted server
    //! (`fake_server.rs`), with nothing started, stopped or unloaded by itself.
    use super::*;
    use crate::fake_server;
    use llm_panel_engine::daemon;
    use llm_panel_engine::store::Message;
    use std::path::PathBuf;
    use llm_panel_engine::platform;
    use std::process::Command;

    /// Runs `body` in a child process with its own HOME and XDG_RUNTIME_DIR; the parent checks it
    /// passed.
    fn isolated(name: &str, body: impl FnOnce()) {
        if std::env::var("LLM_PANEL_QT_CHILD").as_deref() == Ok(name) {
            body();
            return;
        }
        let home = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/qt-test/session").join(format!("{name}-{}", std::process::id()));
        // a short folder for sockets (their paths are limited to about 100 bytes)
        let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let run = base.join(format!("lp-t{}-{}", std::process::id(), fastrand::u32(..)));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&run).unwrap();
        let (ok, o, e) = crate::child_test::run(Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("session::tests::{name}"), "--nocapture", "--test-threads=1"])
            .env("LLM_PANEL_QT_CHILD", name)
            .env("HOME", &home)
            .env("XDG_RUNTIME_DIR", &run)
            .env_remove("LLM_PANEL_SOCK")
            .env_remove("LLM_PANEL_SHOT")
            .env_remove("LLM_PANEL_QT_FAKE_MS")
            .env("LLM_PANEL_QT_FAKE_LOAD_MS", "300"));
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&run);
        assert!(ok && o.contains("1 passed"), "{name} failed in its child process:\n{o}\n{e}");
    }

    /// A window: takes in a view's updates as `MessageModel` does, and checks none went missing.
    #[derive(Default)]
    struct Window {
        rows: Vec<Row>,
        seq: u64,
        streaming: bool,
        compacting: bool,
        status: String,
        title: String,
        messages: usize,
        chat_tokens: u64,
        /// Every `done`, in order.
        done: Vec<String>,
        /// The updates taken in while something was on its way: rows sent, and where they started.
        streamed: Vec<(usize, usize)>,
        saw_thinking: bool,
        statuses: Vec<String>,
        held: String,
    }

    impl Window {
        fn take(&mut self, u: ViewUpdate) {
            assert!(u.seq > self.seq, "updates come in order");
            assert!(u.reset || u.seq == self.seq + 1, "an update went missing");
            if u.reset {
                self.rows = u.rows;
            } else {
                assert!(u.start <= self.rows.len(), "an update starts past the rows the window has");
                if u.streaming {
                    self.streamed.push((u.start, u.rows.len()));
                }
                self.rows.truncate(u.start);
                self.rows.extend(u.rows);
            }
            self.saw_thinking |= self.rows.last().is_some_and(|r| r.head.thinking);
            self.seq = u.seq;
            self.streaming = u.streaming;
            self.compacting = u.compacting;
            self.title = u.title;
            self.messages = u.messages;
            self.chat_tokens = u.chat_tokens;
            if self.statuses.last() != Some(&u.status) {
                self.statuses.push(u.status.clone());
            }
            self.status = u.status;
            self.held = u.held;
            if let Some(d) = u.done {
                self.done.push(d);
            }
            u.ack.store(true, Ordering::Release);
        }
    }

    struct T {
        s: Session,
        w: BTreeMap<u64, Window>,
        status: Vec<Status>,
        other: Vec<Out>,
        cmd: u64,
    }

    /// The test's model: the scripted server, never started, stopped or unloaded.
    fn settings() -> Settings {
        let mut s = Settings::default();
        s.profiles = vec![fake_server::profile()];
        s.active_profile = 0;
        s.auto_start = false;
        s.idle_unload_mins = 0;
        s.notify_done = false;
        s.auto_title = false;
        s
    }

    impl T {
        fn new() -> T {
            T::with(settings())
        }

        fn with(s: Settings) -> T {
            let mut t = T { s: Session::new(s, Repaint::default(), Some(ARTIFACT_RULE.to_string())), w: BTreeMap::new(), status: vec![], other: vec![], cmd: 0 };
            t.s.attach(1);
            t.pump();
            t
        }

        fn pump(&mut self) {
            for o in self.s.take_out() {
                match o {
                    Out::View(id, u) => self.w.entry(id).or_default().take(u),
                    Out::Status(st) => self.status.push(st),
                    o => self.other.push(o),
                }
            }
        }

        fn until(&mut self, what: &str, f: impl Fn(&T) -> bool) {
            let t0 = Instant::now();
            loop {
                self.s.tick();
                self.pump();
                if f(self) {
                    return;
                }
                if t0.elapsed() > Duration::from_secs(20) {
                    let said: Vec<&String> = self.other.iter().filter_map(|o| if let Out::Toast { text, .. } = o { Some(text) } else { None }).collect();
                    let log = std::fs::read_to_string(server::log_file()).unwrap_or_default();
                    panic!("timed out waiting for {what}; the server: {:?}; said: {said:?}; its log: {log}", self.status.last().map(|s| &s.server_state));
                }
                std::thread::sleep(Duration::from_millis(3));
            }
        }

        fn cmd(&mut self) -> u64 {
            self.cmd += 1;
            self.cmd
        }

        fn win(&self) -> &Window {
            &self.w[&1]
        }

        fn send(&mut self, text: &str) {
            self.send_with(1, text, vec![]);
        }

        fn send_with(&mut self, view: u64, text: &str, atts: Vec<Attachment>) {
            let c = self.cmd();
            self.s.send(view, text.into(), atts, None, c);
            self.pump();
        }

        fn act(&mut self, act: Act) {
            let c = self.cmd();
            self.s.act(1, c, act);
            self.pump();
        }

        /// Waits for what is on its way in view 1 to end: its `done`.
        fn done(&mut self) -> String {
            let n = self.w.get(&1).map(|w| w.done.len()).unwrap_or(0);
            self.until("the end of the reply", |t| t.w.get(&1).is_some_and(|w| w.done.len() > n));
            self.win().done.last().unwrap().clone()
        }

        fn chat(&self) -> Chat {
            self.s.views[&1].chat.clone().expect("a chat in view 1")
        }

        /// The chat as saved.
        fn saved(&self) -> Chat {
            let id = self.chat().id;
            let s = std::fs::read_to_string(store::chat_dir().join(format!("{id}.json"))).expect("the chat is saved");
            serde_json::from_str(&s).unwrap()
        }

        fn last_status(&self) -> &Status {
            self.status.last().expect("a status")
        }

        /// The window shows the chat as a fresh render of it would.
        fn check_rows(&self) {
            let chat = self.chat();
            let upto = chat.compact.as_ref().map(|c| c.upto);
            let fresh: Vec<Row> = chat
                .messages
                .iter()
                .enumerate()
                .flat_map(|(i, m)| rows::rows_of(m, i, false, upto.is_some_and(|u| u > 0 && u == i), &Look::default()))
                .collect();
            let mut fresh = fresh;
            number(&mut fresh);
            let rows = &self.win().rows;
            assert_eq!(rows.len(), fresh.len(), "as many rows as a fresh render");
            for (i, (a, b)) in rows.iter().zip(&fresh).enumerate() {
                assert!(a.same(b), "row {i} is as a fresh render makes it");
            }
        }
    }

    /// Numbers the artifacts of a chat's rows, all at once, as the engine's index does.
    fn number(rows: &mut [Row]) {
        let ids: Vec<(usize, String)> = rows.iter().enumerate().filter(|(_, r)| r.kind == RowKind::Block(Kind::Artifact)).map(|(i, r)| (i, r.block.id.clone())).collect();
        for versions in old_artifacts::index_by(ids.iter().map(|(i, id)| (*i, id.as_str()))).into_values() {
            let n = versions.len();
            for (k, i) in versions.into_iter().enumerate() {
                (rows[i].art_version, rows[i].art_versions) = (k + 1, n);
            }
        }
    }

    /// The artifact rows of the window: (id, version, of).
    fn cards(t: &T) -> Vec<(String, usize, usize)> {
        t.win().rows.iter().filter(|r| r.kind == RowKind::Block(Kind::Artifact)).map(|r| (r.block.id.clone(), r.art_version, r.art_versions)).collect()
    }

    fn rejected(t: &T) -> Vec<(String, String)> {
        t.other.iter().filter_map(|o| if let Out::Rejected { view: 1, text, reason, .. } = o { Some((text.clone(), reason.clone())) } else { None }).collect()
    }

    /// The text of every message of a request, system prompt included.
    fn request_text(r: &Value) -> String {
        r["messages"].to_string()
    }

    const SHORT: &str = "Here is a short scripted reply, written in a few small pieces so it streams for a moment.";

    #[test]
    fn the_meter_has_an_estimate_while_the_first_reply_streams() {
        isolated("the_meter_has_an_estimate_while_the_first_reply_streams", || {
            let mut t = T::new();
            t.send(&format!("[[slow]] {}", "hello ".repeat(60)));
            t.until("the reply's place", |t| t.win().messages == 2);
            assert!(t.win().streaming);
            let guess = t.win().chat_tokens;
            // (what the app adds of its own, the artifacts' rule, counts too)
            assert!((100..1000).contains(&guess), "{guess}");
            t.done();
            assert_ne!(guess, t.saved().ctx_tokens, "a guess, not the server's count");
            // the server's own count takes its place
            assert!(t.saved().ctx_tokens >= 512);
            assert_eq!(t.win().chat_tokens, t.saved().ctx_tokens);
        });
    }

    #[test]
    fn a_reply_streams_into_the_view_and_is_saved() {
        isolated("a_reply_streams_into_the_view_and_is_saved", || {
            let mut t = T::new();
            assert_eq!(t.last_status().server_state, "ready");
            assert_eq!(t.last_status().server_note, "");
            t.send("[[short]] hello");
            assert!(t.win().streaming, "on its way from the send on");
            assert_eq!(t.done(), "");
            assert!(t.status.iter().any(|s| s.activity.starts_with("generating") && s.busy), "the status said it was generating");
            assert!(!t.win().streaming);
            assert!(t.win().status.starts_with("Done in "), "{}", t.win().status);
            // it came in pieces: first the message and the reply's place, then only the reply's row
            let streamed = &t.win().streamed;
            assert!(streamed.len() >= 3, "streamed in pieces: {streamed:?}");
            assert_eq!(streamed[0], (0, 2), "{streamed:?}");
            assert!(streamed[1..].iter().all(|&s| s == (1, 1)), "{streamed:?}");
            let c = t.saved();
            assert_eq!(c.messages.len(), 2);
            assert_eq!(c.messages[1].content, SHORT);
            assert!(c.messages[1].tps.is_some_and(|x| x > 1.0));
            assert!(c.ctx_tokens >= 512, "token count from the server's usage: {}", c.ctx_tokens);
            assert_eq!(t.win().chat_tokens, c.ctx_tokens);
            assert_eq!(t.win().messages, 2);
            t.check_rows();
            let st = t.last_status();
            assert!(st.last_speed.ends_with(" tok/s"), "{st:?}");
            assert_eq!(st.activity, format!("last reply {}", st.last_speed));
            assert_eq!(st.chat_tokens, c.ctx_tokens);
            assert!(!st.busy);
            // the list has it, titled by its first line
            assert!(t.other.iter().any(|o| matches!(o, Out::List(items, _) if items.len() == 1 && items[0].title == "[[short]] hello" && items[0].messages == 2)));
            // the request: the artifact rule in the system prompt (the switch is on by default)
            let reqs = fake_server::requests();
            assert_eq!(reqs.len(), 1);
            assert!(request_text(&reqs[0]).contains("Artifacts: for something the user will look at"));
            assert_eq!(reqs[0]["model"], "scripted");
        });
    }

    /// The chats folder's files.
    fn saved_files() -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(store::chat_dir()).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn a_temporary_chat_reaches_the_chats_folder_only_once_saved() {
        isolated("a_temporary_chat_reaches_the_chats_folder_only_once_saved", || {
            let mut t = T::new();
            let c = t.cmd();
            t.s.new_temp_chat(1, c);
            t.pump();
            assert!(t.chat().temporary);
            t.send("[[short]] the word is periwinkle");
            assert_eq!(t.done(), "");
            let id = t.chat().id;
            assert_eq!(t.chat().messages.len(), 2);
            assert!(t.chat().temporary);
            // not on disk, not in the list, not found
            assert_eq!(saved_files(), Vec::<String>::new(), "nothing in the chats folder");
            assert!(t.s.list().0.iter().all(|i| i.id != id), "not in the list");
            t.act(Act::Core(Cmd::Search { query: "periwinkle".into() }));
            assert!(t.other.iter().any(|o| matches!(o, Out::Found { query, hits } if query == "periwinkle" && hits.is_empty())), "not found");
            // Save: on disk, listed, found
            t.act(Act::Save);
            assert!(!t.chat().temporary);
            assert_eq!(saved_files(), vec![format!("{id}.json")]);
            assert_eq!(t.saved().messages.len(), 2);
            t.until("the list to have it", |t| t.s.list().0.iter().any(|i| i.id == id));
            t.other.clear();
            t.act(Act::Core(Cmd::Search { query: "periwinkle".into() }));
            assert!(t.other.iter().any(|o| matches!(o, Out::Found { hits, .. } if hits.iter().any(|h| h.id == id))), "found once saved");

            // another, left mid-reply: the reply stops and nothing is written
            let c = t.cmd();
            t.s.new_temp_chat(1, c);
            t.pump();
            let temp = t.chat().id;
            t.send("[[slow]] tell me a long story");
            t.until("some of the reply", |t| t.s.views[&1].chat.as_ref().is_some_and(|c| c.messages.last().is_some_and(|m| m.content.len() > 8)));
            let c = t.cmd();
            t.s.new_chat(1, c);
            t.pump();
            assert_ne!(t.chat().id, temp);
            assert!(!t.s.core.asked_for(&temp), "nothing of it stays in memory");
            assert!(t.s.core.live_chat().is_none(), "its reply stopped");
            t.until("the status to settle", |t| !t.last_status().busy);
            std::thread::sleep(Duration::from_millis(400));
            t.s.tick();
            assert_eq!(saved_files(), vec![format!("{id}.json")], "the left one was never written");
            assert!(t.s.list().0.iter().all(|i| i.id != temp));
            // the window closing drops one too
            let c = t.cmd();
            t.s.new_temp_chat(1, c);
            t.pump();
            t.send("[[short]] one more");
            assert_eq!(t.done(), "");
            t.s.detach(1);
            t.s.shutdown(false);
            assert_eq!(saved_files(), vec![format!("{id}.json")], "closing never writes it");
        });
    }

    fn attachment(name: &str, kind: &str, text: &str, data: &str) -> Attachment {
        Attachment { name: name.into(), kind: kind.into(), text: text.into(), data: data.into(), data_hash: 0 }
    }

    #[test]
    fn a_folder_renamed_or_deleted_keeps_its_chats() {
        isolated("a_folder_renamed_or_deleted_keeps_its_chats", || {
            let mut t = T::new();
            t.send("[[short]] in a folder");
            assert_eq!(t.done(), "");
            let id = t.chat().id;
            for name in ["Work", "Home"] {
                t.act(Act::Core(Cmd::NewFolder { name: name.into() }));
            }
            t.act(Act::Core(Cmd::MoveToFolder { chat_id: id.clone(), folder: Some("Work".into()) }));
            t.act(Act::ToggleFolder("Work".into()));
            assert_eq!(t.saved().folder.as_deref(), Some("Work"));
            // renamed: the chat goes with it, and it stays folded
            t.act(Act::Core(Cmd::RenameFolder { name: "Work".into(), to: " Projects ".into() }));
            assert_eq!(t.saved().folder.as_deref(), Some("Projects"));
            t.until("the list to have it", |t| t.s.list().1 == ["Projects", "Home"]);
            t.until("it to stay folded", |t| t.s.collapsed() == ["Projects"]);
            // not onto another folder's name, and not to nothing
            t.act(Act::Core(Cmd::RenameFolder { name: "Projects".into(), to: "Home".into() }));
            assert!(t.other.iter().any(|o| matches!(o, Out::Toast { text, err: true, .. } if text.contains("already a folder named Home"))));
            t.act(Act::Core(Cmd::RenameFolder { name: "Projects".into(), to: "  ".into() }));
            assert_eq!(t.saved().folder.as_deref(), Some("Projects"));
            // deleted: the chat is still there, on disk and in the list, out of the folder
            t.act(Act::Core(Cmd::DeleteFolder { name: "Projects".into() }));
            t.until("the folder to go", |t| t.s.list().1 == ["Home"]);
            assert_eq!(saved_files(), vec![format!("{id}.json")]);
            let c = t.saved();
            assert_eq!((c.folder, c.messages.len()), (None, 2));
            assert!(t.s.list().0.iter().any(|i| i.id == id), "still listed");
        });
    }

    #[test]
    fn a_message_edited_branches_and_one_without_a_reply_gets_one() {
        isolated("a_message_edited_branches_and_one_without_a_reply_gets_one", || {
            // a chat whose last message never got a reply, with a picture and a file on it
            let mut c = Chat { title: "Unanswered".into(), ..Default::default() };
            let atts = vec![attachment("notes.txt", "text", "the notes", ""), attachment("shot.jpg", "image", "", "QUJD")];
            c.messages.push(Message { role: "user".into(), content: "[[short]] see these".into(), attachments: atts, ..Default::default() });
            c.save().unwrap();
            let mut t = T::new();
            let n = t.cmd();
            t.s.open(1, &c.id, n);
            t.pump();
            // the window's copy has no picture data; asked for, it's whole
            assert!(t.chat().messages[0].attachments[1].data.is_empty());
            let whole = t.s.attachments(1, 0);
            assert_eq!((whole[0].text.as_str(), whole[1].data.as_str()), ("the notes", "QUJD"));
            assert!(t.s.attachments(1, 9).is_empty());
            t.act(Act::Reply);
            assert_eq!(t.done(), "");
            assert_eq!(t.saved().messages.len(), 2);
            // (answered now: nothing more to ask for)
            t.act(Act::Reply);
            assert!(t.s.core.live_chat().is_none());

            // edited: a new version with its attachments, the old one kept
            let n = t.cmd();
            t.s.send(1, "[[short]] edited".into(), whole, Some(0), n);
            t.pump();
            assert_eq!(t.done(), "");
            let c = t.saved();
            assert_eq!((c.messages.len(), c.messages[0].content.as_str()), (2, "[[short]] edited"));
            assert_eq!(c.messages[0].attachments[1].data, "QUJD");
            assert_eq!((c.messages[0].siblings.len(), c.messages[0].sibling_idx), (2, 1));
            t.act(Act::Branch(0, 0));
            assert_eq!(t.saved().messages[0].content, "[[short]] see these");

            // an edit that waits for a reply, given back, still knows which message it was for
            let id = t.chat().id;
            t.send("[[slow]] tell me");
            let n = t.cmd();
            t.s.send(1, "later".into(), vec![], Some(2), n);
            t.act(Act::Unhold);
            assert!(t.other.iter().any(|o| matches!(o, Out::Rejected { text, edit: Some((c, 2)), .. } if text == "later" && *c == id)));
            t.act(Act::Stop);
        });
    }

    /// A file taken off a message while it's edited doesn't go to the model; one left on does.
    #[test]
    fn an_edit_goes_with_the_attachments_left_on_it() {
        isolated("an_edit_goes_with_the_attachments_left_on_it", || {
            let mut c = Chat { title: "Private".into(), ..Default::default() };
            let atts = vec![attachment("salary.txt", "text", "PRIVATE-FILE-TEXT", ""), attachment("other.txt", "text", "THE-OTHER", "")];
            c.messages.push(Message { role: "user".into(), content: "[[short]] see this".into(), attachments: atts.clone(), ..Default::default() });
            c.save().unwrap();
            let mut t = T::new();
            let n = t.cmd();
            t.s.open(1, &c.id, n);
            t.pump();
            for left in [vec![atts[1].clone()], vec![]] {
                let names: Vec<String> = left.iter().map(|a| a.name.clone()).collect();
                let n = t.cmd();
                t.s.send(1, "[[short]] with what's left".into(), left, Some(0), n);
                t.pump();
                assert_eq!(t.done(), "");
                assert_eq!(t.saved().messages[0].attachments.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), names);
            }
        });
    }

    #[test]
    fn stop_keeps_what_came_and_says_stopped() {
        isolated("stop_keeps_what_came_and_says_stopped", || {
            let mut t = T::new();
            t.send("[[slow]] tell me");
            t.until("some of the reply", |t| t.s.views[&1].chat.as_ref().is_some_and(|c| c.messages.last().is_some_and(|m| m.content.len() > 8)));
            t.act(Act::Stop);
            assert_eq!(t.done(), "");
            let c = t.saved();
            let m = &c.messages[1];
            assert!(m.stopped && m.error.is_none());
            assert!(!m.content.is_empty() && m.content.len() < SHORT.len(), "{:?}", m.content);
            assert_eq!(t.win().status, "Stopped");
            assert!(t.win().rows.last().unwrap().head.stopped);
            t.check_rows();
        });
    }

    #[test]
    fn try_again_makes_a_new_version_and_versions_switch() {
        isolated("try_again_makes_a_new_version_and_versions_switch", || {
            let mut t = T::new();
            t.send("[[short]] one");
            t.done();
            t.act(Act::Retry(1));
            assert_eq!(t.done(), "");
            let c = t.saved();
            assert_eq!(c.messages.len(), 2);
            assert_eq!((c.messages[1].siblings.len(), c.messages[1].sibling_idx), (2, 1));
            let last = t.win().rows.last().unwrap();
            assert_eq!((last.head.versions, last.head.version), (2, 1));
            t.act(Act::Branch(1, 0));
            t.until("version 1 of 2", |t| t.win().rows.last().is_some_and(|r| r.head.version == 0));
            assert_eq!(t.saved().messages[1].sibling_idx, 0);
            t.check_rows();
            assert_eq!(fake_server::requests().len(), 2);
        });
    }

    #[test]
    fn errors_end_the_reply_with_what_went_wrong() {
        isolated("errors_end_the_reply_with_what_went_wrong", || {
            let mut t = T::new();
            t.send("[[error]] please");
            let e = t.done();
            assert_eq!(e, "HTTP 500: scripted failure");
            assert_eq!(t.win().status, e);
            assert_eq!(t.saved().messages[1].error.as_deref(), Some(e.as_str()));
            assert_eq!(t.win().rows.last().unwrap().head.error, e);
            // a connection lost halfway keeps what came
            t.send("[[drop]] again");
            let e = t.done();
            assert_eq!(e, "connection lost before the reply was finished");
            let m = t.saved().messages[3].clone();
            assert!(!m.content.is_empty() && m.content.len() < SHORT.len());
            assert_eq!(m.error.as_deref(), Some(e.as_str()));
            t.check_rows();
        });
    }

    /// What Start runs in a test's home: this test binary, as the scripted model server.
    fn install_test_launchers() {
        // (Windows: the built window's program stands in, since a test's own main can't)
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/release/locallm-app.exe");
        let exe = fake_server::shell_word(&std::env::current_exe().unwrap().to_string_lossy());
        fake_server::install_launchers(&format!("{exe} --exact session::tests::scripted_model_server --nocapture --test-threads=1 --"), &app).unwrap();
    }

    /// Not a test: the scripted model server, when a launcher runs this binary as one.
    #[test]
    fn scripted_model_server() {
        if std::env::var_os("LLM_PANEL_QT_SERVE").is_some() {
            std::process::exit(fake_server::serve_as_model());
        }
    }

    /// The pid the scripted model server gives in its log ("… pid 1234 …").
    fn logged_pid() -> u32 {
        let log = server::tail_log(50);
        let at = log.rfind("(pid ").expect("the scripted server's pid in its log") + 5;
        log[at..].split(')').next().unwrap().parse().unwrap()
    }

    fn running(pid: u32) -> bool {
        platform::proc::running(pid as i32)
    }

    #[test]
    fn start_and_stop_act_only_on_the_server_this_session_started() {
        isolated("start_and_stop_act_only_on_the_server_this_session_started", || {
            install_test_launchers();
            let mut s = settings();
            let prof = fake_server::local_profile();
            let port = prof.port;
            s.profiles = vec![prof];
            let mut t = T::with(s);
            t.s.own_server_only();
            t.until("stopped", |t| t.status.last().is_some_and(|s| s.server_state == "stopped"));
            assert_eq!((t.last_status().engine.as_str(), t.last_status().context_size.as_str()), ("Basalt", "128K"));
            assert!(!t.last_status().remote);

            // Start: the scripted server loads, then is ready with the context it was given
            t.s.server(ServerAct::Start);
            t.until("loading", |t| t.last_status().server_state == "loading");
            t.until("ready", |t| t.last_status().server_state == "ready");
            assert_eq!(t.last_status().context_tokens, 131072);
            let pid = logged_pid();
            assert!(running(pid));

            // another context size while it runs: it stops and starts again with it
            t.s.server(ServerAct::Context(65536));
            t.until("stopping", |t| t.last_status().server_state == "stopping");
            t.until("ready again", |t| t.last_status().server_state == "ready" && t.last_status().context_tokens == 65536);
            assert_eq!(t.last_status().context_choice, 65536);
            assert!(!running(pid), "the first server is gone");
            let pid = logged_pid();

            // Stop: the server this session started, by its pid
            t.s.server(ServerAct::Stop);
            t.until("stopped", |t| t.last_status().server_state == "stopped");
            assert!(!running(pid));

            // a context the server has no memory for: it doesn't start, and the log says why
            t.s.server(ServerAct::Context(262144));
            t.s.server(ServerAct::Start);
            t.until("failed", |t| t.last_status().server_state == "failed");
            assert!(server::tail_log(20).contains("not enough memory"));
            assert!(t.last_status().server_note.contains("Ctrl+L shows its log"), "{:?}", t.last_status());

            // a server this session didn't start, on the profile's port: Stop leaves it alone
            let mut other = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "session::tests::scripted_model_server", "--nocapture", "--test-threads=1", "--", "-m", "serve.server"])
                .args(["--port", &port.to_string(), "--ctx", "32768"])
                .env("LLM_PANEL_QT_SERVE", "1")
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            t.until("the other server, ready", |t| t.last_status().server_state == "ready" && t.last_status().context_tokens == 32768);
            t.s.server(ServerAct::Stop);
            let t0 = Instant::now();
            t.until("two polls", |_| t0.elapsed() > Duration::from_secs(4));
            assert!(other.try_wait().unwrap().is_none(), "a server this session didn't start is never signalled");
            assert_eq!(t.last_status().server_state, "ready");
            other.kill().unwrap();
            other.wait().unwrap();
            t.until("stopped", |t| t.last_status().server_state == "stopped");
        });
    }

    /// Chat on a company's model while the Code screen builds with the one here: that one starts,
    /// stops and shows on its own, by the pid this session started, and no setting costs a key.
    #[test]
    fn the_code_screens_local_model_runs_beside_a_profile_elsewhere() {
        isolated("the_code_screens_local_model_runs_beside_a_profile_elsewhere", || {
            install_test_launchers();
            let mut s = settings();
            let mut far = ModelProfile { id: "claude".into(), name: "Claude".into(), is_remote: true, vendor: llm_panel_engine::vendor::Vendor::Anthropic, model: "claude-opus-5-6".into(), api_key: "sk-test-kept".into(), ..Default::default() };
            crate::vendors::keep_here(&mut far);
            let mut here = fake_server::local_profile();
            here.id = "here".into();
            s.profiles = vec![here, far];
            let mut t = T::with(s);
            t.s.own_server_only();
            t.until("stopped", |t| t.status.last().is_some_and(|s| s.server_state == "stopped"));
            t.s.server(ServerAct::Start);
            t.until("ready", |t| t.last_status().server_state == "ready");
            let pid = logged_pid();
            // Chat can't move on while the model runs for nobody; once the Code screen has it, it can
            t.s.server(ServerAct::Profile(1));
            assert!(!t.last_status().remote);
            t.s.set_code_models(Some("claude".into()), Some("here".into()));
            t.s.server(ServerAct::Profile(1));
            t.until("elsewhere", |t| t.last_status().remote);
            assert_eq!((t.last_status().context_tokens, t.last_status().local_state.as_str()), (1_000_000, "ready"));
            assert!(running(pid), "the model that builds was stopped");
            // a setting changes: the keys stay
            t.s.set_setting("memory", json!(false));
            assert_eq!(t.s.code_settings().profiles[1].api_key, "sk-test-kept");
            // it stops, starts again and comes back to Chat with its own profile
            t.s.server(ServerAct::Stop);
            t.until("the local one stopped", |t| t.last_status().local_state == "stopped");
            assert!(!running(pid) && t.last_status().server_state == "ready");
            t.s.server(ServerAct::Start);
            t.until("the local one ready", |t| t.last_status().local_state == "ready");
            let pid = logged_pid();
            t.s.server(ServerAct::Profile(0));
            t.until("back", |t| !t.last_status().remote && t.last_status().server_state == "ready");
            assert!(running(pid));
            t.s.server(ServerAct::Stop);
            t.until("stopped", |t| t.last_status().server_state == "stopped");
            assert!(!running(pid));
        });
    }

    #[test]
    fn sending_starts_the_local_model_when_auto_start_is_on() {
        isolated("sending_starts_the_local_model_when_auto_start_is_on", || {
            install_test_launchers();
            let mut s = settings();
            s.profiles = vec![fake_server::local_profile()];
            s.auto_start = true;
            let mut t = T::with(s);
            t.s.own_server_only();
            t.until("stopped", |t| t.status.last().is_some_and(|s| s.server_state == "stopped"));
            assert!(t.last_status().can_send, "sending starts it");
            assert_eq!(t.last_status().server_note, "The model server isn't running: sending a message starts it.");
            t.send("[[short]] hello");
            t.until("loading", |t| t.last_status().server_state == "loading");
            assert_eq!(t.done(), "", "the message went out once the model was ready");
            assert_eq!(t.last_status().server_state, "ready");
            assert_eq!(t.chat().messages.len(), 2);
            t.s.server(ServerAct::Stop);
            t.until("stopped", |t| t.last_status().server_state == "stopped");
        });
    }

    /// Started with the switch on from last time, a session under test never turns to the real
    /// Tailscale: not before its stand-in is set, nor after. (Were it to, the engine refuses it in
    /// a test's home; what counts here is that it was never asked.)
    #[test]
    fn a_saved_share_never_looks_at_the_real_tailscale_under_test() {
        isolated("a_saved_share_never_looks_at_the_real_tailscale_under_test", || {
            use llm_panel_engine::share::real_looks;
            let mut s = settings();
            s.profiles = vec![fake_server::local_profile()];
            s.share = true;
            let mut s = Session::new(s, Repaint::default(), None);
            // (a slow start: what the constructor began has its time)
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(real_looks(), 0, "before the stand-in");
            s.own_server_only();
            s.share_under_test();
            let mut t = T { s, w: BTreeMap::new(), status: vec![], other: vec![], cmd: 0 };
            t.s.attach(1);
            let share = |t: &T| t.status.last().map(|s| serde_json::from_str::<Value>(&s.share).unwrap()).unwrap_or_default();
            t.until("its state", |t| share(t)["state"] == "no-tailscale");
            assert_eq!((share(&t)["url"].as_str(), share(&t)["name_url"].as_str()), (Some(""), Some("")));
            assert_eq!(real_looks(), 0);
        });
    }

    /// A device of the user's asks the model through LocalLM, or a program here asks it directly:
    /// the idle unload waits for both, and for the time after them.
    #[test]
    fn the_model_stays_while_another_device_or_program_uses_it() {
        isolated("the_model_stays_while_another_device_or_program_uses_it", || {
            use std::io::{Read, Write};
            install_test_launchers();
            let mut s = settings();
            s.profiles = vec![fake_server::local_profile()];
            let port = s.profiles[0].port;
            s.idle_unload_mins = 1;
            let mut t = T::with(s);
            t.s.own_server_only();
            t.s.core.share_stand_in(Some("127.0.0.6".parse().unwrap()), None);
            t.s.core.idle_minute = Duration::from_millis(900);
            let state = |t: &T| t.last_status().server_state.clone();
            let share = |t: &T| serde_json::from_str::<Value>(&t.last_status().share).unwrap();
            t.until("a status", |t| !t.status.is_empty());
            assert_eq!(share(&t)["state"], "off", "off by default");
            t.s.set_setting("share", json!(true));
            t.until("open", |t| share(t)["state"] == "on");
            assert_eq!(share(&t)["url"], format!("http://127.0.0.6:{port}/v1"));
            let key = t.s.share_key(false).unwrap();
            assert!(!t.last_status().share.contains(&key) && !t.last_status().settings.contains(&key));
            // (`at`: LocalLM's address for devices, or the model server's own)
            let ask = |at: &str, words: &str| {
                let (at, key, words) = (at.to_string(), key.clone(), words.to_string());
                std::thread::spawn(move || {
                    let mut s = std::net::TcpStream::connect((at.as_str(), port)).unwrap();
                    let body = json!({"stream": true, "messages": [{"role": "user", "content": words}]}).to_string();
                    s.write_all(format!("POST /v1/chat/completions HTTP/1.1\r\nAuthorization: Bearer {key}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
                    let mut got = String::new();
                    s.read_to_string(&mut got).unwrap();
                    got
                })
            };
            let serve = |t: &mut T, h: std::thread::JoinHandle<String>, stays: bool, why: &str| {
                let t0 = Instant::now();
                while !h.is_finished() {
                    t.s.tick();
                    t.pump();
                    assert!(!stays || state(t) == "ready", "{why}: {}", state(t));
                    assert!(t0.elapsed() < Duration::from_secs(20), "{why}: no answer");
                    std::thread::sleep(Duration::from_millis(5));
                }
                (h.join().unwrap(), t0.elapsed())
            };
            // a stopped model: not started unless the setting says so
            let (a, _) = serve(&mut t, ask("127.0.0.6", "[[short]]"), false, "stopped");
            assert!(a.starts_with("HTTP/1.1 503") && a.contains("isn't running"), "{a}");
            assert_eq!(state(&t), "stopped");
            t.s.set_setting("auto_start", json!(true));
            let (a, _) = serve(&mut t, ask("127.0.0.6", "[[short]]"), false, "started for it");
            assert!(a.starts_with("HTTP/1.1 200") && a.contains("[DONE]"), "{a}");
            t.until("ready", |t| state(t) == "ready");
            for (at, why) in [("127.0.0.6", "another device"), ("127.0.0.1", "a program here")] {
                let (a, took) = serve(&mut t, ask(at, "[[slow]]"), true, why);
                assert!(a.contains("[DONE]") && took > Duration::from_millis(1800), "{why}: longer than the idle time: {took:?}");
                let t0 = Instant::now();
                while t0.elapsed() < Duration::from_millis(500) {
                    t.s.tick();
                    t.pump();
                    assert_eq!(state(&t), "ready", "{why}: the time counts from the reply's end");
                    std::thread::sleep(Duration::from_millis(5));
                }
                t.until("unloaded once the time is up", |t| state(t) == "stopped");
                let (a, _) = serve(&mut t, ask("127.0.0.6", "[[short]]"), false, "started again");
                assert!(a.contains("[DONE]"), "{a}");
                t.until("ready", |t| state(t) == "ready");
            }
            // quitting says whose reply it would cut off
            let h = ask("127.0.0.6", "[[slow]]");
            t.until("in use", |t| share(t)["using"] == json!(["127.0.0.1"]) && !t.s.core.share_active().is_empty());
            assert_eq!(t.s.running()["devices"], json!(["127.0.0.1"]));
            // and Stop holds against a program that tries again by itself
            t.s.server(ServerAct::Stop);
            serve(&mut t, h, false, "stopped");
            t.until("stopped", |t| state(t) == "stopped");
            let (a, _) = serve(&mut t, ask("127.0.0.6", "[[short]]"), false, "just stopped");
            assert!(a.starts_with("HTTP/1.1 503"), "{a}");
            assert_eq!(state(&t), "stopped");
            assert!(store::Settings::load().share, "kept for the next start");
            let log = std::fs::read_to_string(server::log_file()).unwrap_or_default();
            assert!(!log.contains(&key));
        });
    }

    /// The idle unload waits for the Code screen's agent as it does for a chat, then goes on.
    #[test]
    fn the_model_stays_while_the_code_screens_agent_works() {
        isolated("the_model_stays_while_the_code_screens_agent_works", || {
            install_test_launchers();
            let mut s = settings();
            s.profiles = vec![fake_server::local_profile()];
            s.idle_unload_mins = 1;
            let mut t = T::with(s);
            t.s.own_server_only();
            let agent = AgentUse::default();
            t.s.set_agent_use(agent.clone());
            let state = |t: &T| t.last_status().server_state.clone();
            let stays = |t: &mut T, for_ms: u64, why: &str| {
                let t0 = Instant::now();
                while t0.elapsed() < Duration::from_millis(for_ms) {
                    t.s.tick();
                    t.pump();
                    assert_eq!(state(t), "ready", "{why}");
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            t.s.server(ServerAct::Start);
            t.until("ready", |t| t.status.last().is_some_and(|s| s.server_state == "ready"));
            // (an idle "minute" of 600 ms)
            t.s.core.idle_minute = Duration::from_millis(600);
            assert!(agent.begin());
            stays(&mut t, 1500, "the agent works");
            // another context size would stop the model under the task
            t.s.server(ServerAct::Context(65536));
            stays(&mut t, 100, "a context size picked during a task");
            assert!(t.other.iter().any(|o| matches!(o, Out::Toast { text, err: true, .. } if text.contains("coding agent is using the model"))));
            // a card waits for the user: the time counts from then
            agent.set(true, false);
            stays(&mut t, 350, "the time counts from the card");
            agent.set(true, true);
            stays(&mut t, 800, "answered: it works again");
            // the end: the model goes once the time is up, and a task coming now hears of it
            agent.set(false, false);
            stays(&mut t, 350, "the time counts from the task's end");
            t.until("unloaded", |t| state(t) != "ready");
            assert!(!agent.begin());
            t.until("stopped", |t| state(t) == "stopped");
            t.s.server(ServerAct::Start);
            t.until("ready again", |t| state(t) == "ready");
            assert!(agent.begin());
            t.s.server(ServerAct::Stop);
            t.until("stopped", |t| state(t) == "stopped");
        });
    }

    /// A tool that opens as `sleep` in a process group of its own, as a terminal is started.
    fn sleeper(_: &tools::Launch) -> Result<Child, String> {
        let mut c = if platform::WINDOWS { platform::command("ping") } else { Command::new("sleep") };
        platform::proc::spawn_group(if platform::WINDOWS { c.args(["-n", "31", "127.0.0.1"]) } else { c.arg("30") }).map_err(|e| e.to_string())
    }

    #[test]
    fn a_tool_opens_for_a_project_and_quitting_can_stop_it() {
        isolated("a_tool_opens_for_a_project_and_quitting_can_stop_it", || {
            fake_server::install_tool_stubs().unwrap();
            let mut t = T::new();
            t.s.own_server_only();
            t.s.set_launcher(sleeper);
            let toasts = |t: &T| -> Vec<String> { t.other.iter().filter_map(|o| if let Out::Toast { text, .. } = o { Some(text.clone()) } else { None }).collect() };
            let tools = t.s.tools();
            assert_eq!(tools["model"], "Scripted replies");
            let keys: Vec<&str> = tools["tools"].as_array().unwrap().iter().map(|t| t["key"].as_str().unwrap()).collect();
            // (Hermes is offered on Linux only)
            assert_eq!(keys, if platform::WINDOWS { vec!["opencode", "dsh", "aider"] } else { vec!["hermes", "opencode", "dsh", "aider"] });
            assert!(tools["tools"].as_array().unwrap().iter().all(|t| t["installed"] == true));
            assert_eq!(tools["recent"], json!([]));

            let proj = tools::home().join("proj");
            std::fs::create_dir_all(&proj).unwrap();
            t.s.open_tool("opencode", "~/proj");
            t.pump();
            assert!(toasts(&t).last().is_some_and(|m| m.starts_with("OpenCode opened")), "{:?}", toasts(&t));
            let recent = t.s.tools()["recent"].clone();
            assert_eq!(recent, json!([{"label": "~/proj", "path": platform::fs::canonicalize(&proj).unwrap().to_string_lossy()}]));
            assert_eq!(t.s.running(), json!({"items": ["OpenCode — proj"], "generating": false, "replyChat": "", "devices": []}));
            let pid = t.s.opened[0].1.id() as i32;

            // a project whose folder is gone: said, and dropped from the list
            let gone = tools::home().join("gone");
            std::fs::create_dir_all(&gone).unwrap();
            t.s.open_tool("aider", &gone.to_string_lossy());
            // (the menu gives back the path it was given)
            let recorded = t.s.tools()["recent"][0]["path"].as_str().unwrap().to_string();
            assert!(Path::new(&recorded).ends_with("gone"), "{recorded}");
            std::fs::remove_dir_all(&gone).unwrap();
            assert_eq!(t.s.tools()["recent"].as_array().unwrap().len(), 2);
            t.s.open_tool("aider", &recorded);
            t.pump();
            assert_eq!(toasts(&t).last().map(String::as_str), Some("That folder no longer exists"));
            assert_eq!(t.s.tools()["recent"].as_array().unwrap().len(), 1, "the gone folder is dropped");
            assert_eq!(t.s.running()["items"].as_array().unwrap().len(), 2, "the Aider opened before its folder went");

            // "Stop them and quit": each tool's group is signalled, and the desktop is told
            t.s.shutdown(true);
            t.pump();
            let ended = || !platform::proc::running(pid);
            let t0 = Instant::now();
            while !ended() {
                assert!(t0.elapsed() < Duration::from_secs(5), "OpenCode's stand-in was stopped");
                std::thread::sleep(Duration::from_millis(20));
            }
            let told: Vec<(String, String)> = t.other.iter().filter_map(|o| if let Out::Notify { title, body } = o { Some((title.clone(), body.clone())) } else { None }).collect();
            assert_eq!(told, [("LocalLM closed".to_string(), "Gracefully stopped: OpenCode — proj, Aider — gone".to_string())]);
        });
    }

    #[test]
    fn a_reply_that_ends_while_the_window_is_elsewhere_is_told_of() {
        isolated("a_reply_that_ends_while_the_window_is_elsewhere_is_told_of", || {
            let told = |t: &T| -> Vec<(String, String)> {
                t.other.iter().filter_map(|o| if let Out::Notify { title, body } = o { Some((title.clone(), body.clone())) } else { None }).collect()
            };
            let mut s = settings();
            s.notify_done = true;
            let mut t = T::with(s);
            // in front: nothing to tell
            t.send("[[short]] one");
            t.done();
            assert!(told(&t).is_empty(), "the window was in front");
            t.s.set_active(false);
            t.send("[[short]] two");
            t.done();
            let n = told(&t);
            assert_eq!(n.len(), 1, "{n:?}");
            assert_eq!(n[0].0, format!("Reply ready — {}", t.chat().title));
            assert!(!n[0].1.is_empty() && n[0].1.chars().count() <= 200, "the start of the reply: {:?}", n[0].1);
            // the setting off: nothing, wherever the window is
            t.s.set_setting("notify_done", Value::Bool(false));
            t.send("[[short]] three");
            t.done();
            assert_eq!(told(&t).len(), 1);
        });
    }

    #[test]
    fn the_profile_editor_never_drops_profiles_it_didnt_see() {
        isolated("the_profile_editor_never_drops_profiles_it_didnt_see", || {
            let mut t = T::new();
            t.s.own_server_only();
            let remote = |name: &str| ModelProfile { name: name.into(), ..fake_server::profile() };
            // the editor was shown nothing, or an older list
            let seen = t.s.profiles();
            let shown = |p: &[ModelProfile], at| crate::vendors::for_window(p, at);
            for old in [shown(&[], 0), shown(&seen.0, 1)] {
                assert!(t.s.edit_profiles(vec![remote("New")], &[], 0, &old).unwrap_err().contains("have changed"));
            }
            assert_eq!(t.s.profiles(), seen);
            // its own list, with one more: taken, and saved
            let mut more = seen.0.clone();
            more.push(remote("New"));
            t.s.edit_profiles(more.clone(), &[], seen.1, &shown(&seen.0, seen.1)).unwrap();
            let more = t.s.profiles().0; // (with the new one's id)
            assert_eq!(more.len(), seen.0.len() + 1);
            assert_eq!(t.s.profiles().0, more);
            assert_eq!(Settings::load().profiles, more);
            // the same dialog again would drop it
            assert!(t.s.edit_profiles(seen.0.clone(), &[], 0, &shown(&seen.0, seen.1)).is_err());
            assert_eq!(t.s.profiles().0, more);
        });
    }

    /// Glimmer set up while the window is open: its list has it at once, and saving the list keeps it.
    #[test]
    fn glimmer_joins_the_open_windows_list() {
        isolated("glimmer_joins_the_open_windows_list", || {
            let mut t = T::new();
            t.s.own_server_only();
            let before = t.s.profiles().0.len();
            let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/glimmer/stand_in.py");
            let made = platform::command("python3").args(["-B", script, "--make"]).arg(std::env::var("HOME").unwrap()).status().unwrap();
            assert!(made.success());
            t.s.glimmer_installed();
            let (now, at) = t.s.profiles();
            assert!(now.len() == before + 1 && now.iter().any(ModelProfile::is_glimmer));
            assert_eq!(now, Settings::load().profiles);
            t.until("Glimmer in the list", |t| t.status.last().is_some_and(|s| s.profiles.contains("Glimmer")));
            let shown = crate::vendors::for_window(&now, at);
            assert!(t.s.edit_profiles(vec![], &[], 0, &crate::vendors::for_window(&now[..before], at)).is_err());
            t.s.edit_profiles(now, &[], at, &shown).unwrap();
            assert!(Settings::load().profiles.iter().any(ModelProfile::is_glimmer));
        });
    }

    #[test]
    fn a_profile_on_the_model_servers_port_is_refused_under_test() {
        isolated("a_profile_on_the_model_servers_port_is_refused_under_test", || {
            let mut t = T::new();
            t.s.own_server_only();
            let (mut profiles, _) = t.s.profiles();
            profiles.push(ModelProfile { name: "Local".into(), use_script: false, ..Default::default() });
            let e = t.s.set_profiles(profiles.clone(), 0).unwrap_err();
            assert!(e.contains("port 8080"), "{e}");
            profiles[1].port = fake_server::free_port();
            t.s.set_profiles(profiles, 1).unwrap();
            t.until("the new profile in use", |t| t.status.last().is_some_and(|s| s.model_name == "Local" && s.engine == "llama.cpp"));
            let names: Vec<String> = serde_json::from_str::<Vec<Value>>(&t.last_status().profiles).unwrap().iter().map(|p| p["name"].as_str().unwrap().to_string()).collect();
            assert_eq!(names, ["Scripted replies", "Local"]);
        });
    }

    #[test]
    fn a_stopped_server_says_so_and_gives_the_message_back() {
        isolated("a_stopped_server_says_so_and_gives_the_message_back", || {
            // a local model on a port nothing serves, which this app may not start: Stopped
            let mut s = settings();
            s.profiles = vec![ModelProfile { name: "Stopped model".into(), model: "stopped-test".into(), port: 9, ..Default::default() }];
            let mut t = T::with(s);
            t.until("the server's state", |t| t.status.last().is_some_and(|s| s.server_state == "stopped"));
            let st = t.last_status().clone();
            assert_eq!(st.server_note, "The model server isn't running: press Start, under the chats.", "{st:?}");
            assert_eq!(st.server_address, "127.0.0.1:9");
            assert_eq!(st.model_name, "Stopped model");
            assert!(!st.can_send, "auto-start is off: Start is the way");
            assert_eq!(t.win().status, st.server_note, "an idle view shows the note");
            let file = Attachment { name: "notes.txt".into(), kind: "text".into(), text: "some notes".into(), ..Default::default() };
            // (refused at once: the answer comes with the send)
            t.send_with(1, "hello there", vec![file]);
            assert_eq!(t.win().done, [st.server_note.clone()], "the note, not the core's Start the model first");
            assert_eq!(t.win().status, st.server_note);
            assert!(!t.win().streaming);
            let back = t.other.iter().find_map(|o| match o {
                Out::Rejected { view, text, atts, reason, .. } => Some((*view, text.clone(), atts.len(), reason.clone())),
                _ => None,
            });
            assert_eq!(back, Some((1, "hello there".to_string(), 1, st.server_note.clone())));
            assert!(fake_server::requests().is_empty());
        });
    }

    #[test]
    fn thinking_shows_while_the_model_thinks() {
        isolated("thinking_shows_while_the_model_thinks", || {
            let mut t = T::new();
            t.send("[[think]] why");
            t.until("thinking", |t| t.win().saw_thinking || !t.win().done.is_empty());
            assert!(t.win().saw_thinking, "a row said it was thinking");
            assert!(t.win().statuses.iter().any(|s| s == "Thinking…"), "{:?}", t.win().statuses);
            assert_eq!(t.done(), "");
            let m = t.saved().messages[1].clone();
            assert!(m.reasoning.starts_with("The user wants a short answer."));
            assert!(m.think_secs.is_some());
            assert_eq!(m.content, SHORT);
            // the context: what the next message will send again, which leaves the thinking out
            let answer = fake_server::pieces_of(SHORT).len() as u64;
            assert_eq!(t.saved().ctx_tokens, 512 + answer, "the prompt and the answer's pieces");
            assert_eq!(t.win().chat_tokens, 512 + answer);
            let last = t.win().rows.last().unwrap();
            assert!(!last.head.thinking && last.head.think_secs.is_some() && !last.head.reasoning.is_empty());
            assert!(t.status.iter().any(|s| s.think_secs >= 0), "the status counted the thinking");
            assert_eq!((t.last_status().think_secs, t.last_status().can_send), (-1, true));
            t.send("[[short]] and then");
            assert_eq!(t.done(), "");
            let sent = fake_server::requests().last().unwrap()["messages"].to_string();
            assert!(sent.contains(SHORT) && !sent.contains("The user wants a short answer"), "{sent}");
        });
    }

    #[test]
    fn the_chips_change_the_settings_and_the_requests() {
        isolated("the_chips_change_the_settings_and_the_requests", || {
            let mut t = T::new();
            t.s.set_think("Low");
            t.until("Think on", |t| t.last_status().thinking);
            assert_eq!(t.last_status().think_level, "Low");
            let saved = Settings::load();
            assert!(saved.thinking && saved.think_effort == Effort::Low);
            t.s.set_think("Off");
            t.until("Think off", |t| !t.last_status().thinking);
            assert_eq!(t.last_status().think_level, "Off");
            assert_eq!(Settings::load().think_effort, Effort::Low, "Off keeps the level for later");
            // Artifacts off: no rule in the request
            t.s.set_setting("artifacts", json!(false));
            t.until("Artifacts off", |t| !t.last_status().artifacts);
            t.send("[[short]] a");
            t.done();
            t.s.set_setting("artifacts", json!(true));
            t.pump();
            t.send("[[short]] b");
            t.done();
            let reqs = fake_server::requests();
            assert!(!request_text(&reqs[0]).contains("Artifacts: for something"));
            assert!(request_text(&reqs[1]).contains("Artifacts: for something"));
            // memory: in the prompt while it's on
            let c = t.cmd();
            t.s.act(1, c, Act::Core(Cmd::SetMemory { text: "- Prefers short answers.".into() }));
            t.send("[[short]] c");
            t.done();
            t.s.set_setting("memory", json!(false));
            t.until("memory off", |t| !t.last_status().memory);
            t.send("[[short]] d");
            t.done();
            let reqs = fake_server::requests();
            assert!(request_text(&reqs[2]).contains("Prefers short answers."));
            assert!(!request_text(&reqs[3]).contains("Prefers short answers."));
        });
    }

    #[test]
    fn remember_this_suggests_saves_and_forgets_a_fact() {
        isolated("remember_this_suggests_saves_and_forgets_a_fact", || {
            let mut t = T::new();
            t.send("[[short]] I like tea");
            t.done();
            t.act(Act::SuggestFact(0));
            t.until("a fact", |t| t.other.iter().any(|o| matches!(o, Out::Fact { .. })));
            let fact = t.other.iter().find_map(|o| match o {
                Out::Fact { view: 1, msg: 0, fact } => Some(fact.clone()),
                _ => None,
            });
            assert_eq!(fact.as_deref(), Some("Likes scripted replies."));
            t.act(Act::Remember(0, "Likes tea.".into()));
            t.until("the fact on the message", |t| t.win().rows.first().is_some_and(|r| r.head.remembered.contains("Likes tea.")));
            assert!(llm_panel_engine::memory::read().unwrap().contains("Likes tea."));
            assert_eq!(t.saved().messages[0].remembered, vec!["Likes tea.".to_string()]);
            t.act(Act::Forget(0, "Likes tea.".into()));
            t.until("the fact gone", |t| t.win().rows.first().is_some_and(|r| r.head.remembered.is_empty()));
            assert!(!llm_panel_engine::memory::read().unwrap_or_default().contains("Likes tea."));
        });
    }

    #[test]
    fn compacting_summarizes_and_later_replies_get_the_summary() {
        isolated("compacting_summarizes_and_later_replies_get_the_summary", || {
            llm_panel_engine::memory::write("- Likes pears\n").unwrap();
            let mut t = T::new();
            t.send("[[short]] first question about apples");
            t.done();
            t.send("[[short]] second question");
            t.done();
            t.act(Act::Compact);
            assert!(t.win().streaming, "on its way from the command on");
            t.until("compacting", |t| t.win().compacting || !t.win().done.is_empty());
            assert_eq!(t.done(), "");
            assert!(!t.win().compacting);
            let c = t.saved();
            let cp = c.compact.clone().expect("a summary");
            assert_eq!((cp.upto, cp.summary.as_str()), (4, "- The user asked for scripted replies and got them."));
            assert!(t.other.iter().any(|o| matches!(o, Out::Toast { text, .. } if text == "Conversation compacted")));
            // the summary's request starts with all of the last reply's: the note and the rule too
            let reqs = fake_server::requests();
            let [.., reply, sum] = &reqs[..] else { panic!("two requests") };
            let (reply, sum) = (reply["messages"].as_array().unwrap(), sum["messages"].as_array().unwrap());
            assert_eq!(sum[..reply.len()], reply[..]);
            assert_eq!(sum.len(), reply.len() + 2, "the answer and the question for the summary");
            let system = reply[0]["content"].as_str().unwrap();
            assert!(system.contains("Likes pears") && system.contains("Artifacts: for something"), "{system}");
            t.send("[[short]] third");
            t.done();
            // the next request: the summary instead of the old messages
            let last = fake_server::requests().last().unwrap().clone();
            let text = request_text(&last);
            assert!(text.contains("- The user asked for scripted replies and got them.") && !text.contains("apples"), "{text}");
            // the first message after the summary says so
            assert!(t.win().rows.iter().any(|r| r.msg == 4 && r.head.compacted));
            t.check_rows();
        });
    }

    /// The same in a temporary chat, one with instructions of its own, and after a message was edited.
    #[test]
    fn a_temporary_or_edited_chats_summary_starts_with_its_last_replys_prompt() {
        isolated("a_temporary_or_edited_chats_summary_starts_with_its_last_replys_prompt", || {
            llm_panel_engine::memory::write("- Likes pears\n").unwrap();
            let mut t = T::new();
            let c = t.cmd();
            t.s.new_temp_chat(1, c);
            t.pump();
            let id = t.chat().id;
            t.act(Act::Instructions("Talk like a pirate.".into()));
            t.send("[[short]] first question about apples");
            assert_eq!(t.done(), "");
            t.send("[[short]] second question");
            assert_eq!(t.done(), "");
            let n = t.cmd();
            t.s.send(1, "[[short]] second question, edited".into(), vec![], Some(2), n);
            t.pump();
            assert_eq!(t.done(), "");
            assert!(t.s.core.asked_for(&id));
            t.act(Act::Compact);
            t.until("compacting", |t| t.win().compacting || !t.win().done.is_empty());
            assert_eq!(t.done(), "");
            assert!(t.chat().temporary && t.chat().compact.is_some());
            let reqs = fake_server::requests();
            let [.., reply, sum] = &reqs[..] else { panic!("two requests") };
            let (reply, sum) = (reply["messages"].as_array().unwrap(), sum["messages"].as_array().unwrap());
            assert_eq!(sum[..reply.len()], reply[..]);
            assert_eq!(sum.len(), reply.len() + 2, "the answer and the question for the summary");
            let system = reply[0]["content"].as_str().unwrap();
            assert!(system.contains("Likes pears") && system.contains("pirate") && system.contains("Artifacts: for something"), "{system}");
            assert!(request_text(reqs.last().unwrap()).contains("second question, edited"));
        });
    }

    /// The window colours a code row that comes without colours, on its own thread: a reply that
    /// just streamed never leaves it one, however it ended.
    #[test]
    fn a_finished_replys_code_comes_coloured() {
        isolated("a_finished_replys_code_comes_coloured", || {
            let mut t = T::new();
            let coloured = |t: &T, from: usize| {
                let code: Vec<&Row> = t.win().rows.iter().filter(|r| r.msg >= from && r.kind == RowKind::Block(Kind::Code)).collect();
                for r in &code {
                    let want = crate::markdown::tests::coloured_from_the_start(&r.block.code, &r.block.lang, &Look::default());
                    assert!(!r.streaming && r.code_html.borrow().as_deref() == Some(want.as_str()), "{}", r.block.code);
                }
                code.len()
            };
            t.send("hello");
            assert_eq!(t.done(), "");
            assert!(coloured(&t, 0) > 0, "the scripted reply has code");
            assert!(t.s.views[&1].colours.is_empty(), "nothing kept after it");
            // one stopped in its code
            t.send("hello again");
            t.until("some code", |t| t.win().rows.iter().any(|r| r.msg == 3 && r.kind == RowKind::Block(Kind::Code)));
            assert!(t.win().streaming);
            t.act(Act::Stop);
            t.done();
            assert!(coloured(&t, 2) > 0);
            // (the scripted server's third reply is an artifact, its fourth the first again)
            for from in [4, 6] {
                t.send("and again");
                assert_eq!(t.done(), "");
                assert_eq!(coloured(&t, from) > 0, from == 6);
            }
            t.check_rows();
        });
    }

    #[test]
    fn a_long_message_compacts_the_chat_first() {
        isolated("a_long_message_compacts_the_chat_first", || {
            let mut s = settings();
            s.compact_at = 50;
            s.profiles[0].default_ctx = 4096;
            let mut t = T::with(s);
            t.send("[[short]] a first short question");
            t.done();
            // about 2,700 tokens: past half of the scripted model's 4,096
            let long = format!("[[short]] {}", "word ".repeat(1600));
            t.send(&long);
            assert_eq!(t.done(), "");
            let c = t.saved();
            assert!(c.compact.is_some(), "compacted before the reply");
            assert_eq!(c.messages.len(), 4);
            assert_eq!(c.messages[3].content, SHORT);
            let reqs = fake_server::requests();
            assert!(reqs.iter().any(|r| r["stream"] == json!(false) && request_text(r).contains("Summarize our conversation")));
        });
    }

    /// The chat's size was with the messages an edit puts aside: an edit that makes it short again
    /// doesn't compact it.
    #[test]
    fn an_early_edit_in_a_full_chat_doesnt_compact_it() {
        isolated("an_early_edit_in_a_full_chat_doesnt_compact_it", || {
            let m = |role: &str, content: &str| Message { role: role.into(), content: content.into(), ..Default::default() };
            let msgs = vec![m("user", "one"), m("assistant", "1"), m("user", "two"), m("assistant", "2"), m("user", &"word ".repeat(3000)), m("assistant", "3")];
            let c = Chat { id: "full".into(), messages: msgs, ctx_tokens: 4000, ..Default::default() };
            c.save_keep_time().unwrap();
            let mut s = settings();
            s.compact_at = 50;
            s.profiles[0].default_ctx = 4096;
            let mut t = T::with(s);
            let n = t.cmd();
            t.s.open(1, &c.id, n);
            t.pump();
            let n = t.cmd();
            t.s.send(1, "[[short]] two, edited".into(), vec![], Some(2), n);
            assert_eq!(t.done(), "");
            let c = t.saved();
            assert!(c.compact.is_none() && c.messages.len() == 4, "{} messages", c.messages.len());
        });
    }

    /// A chat that can't be saved at the end either is told of: no toast would be seen.
    #[test]
    fn a_chat_lost_at_quit_is_told_of() {
        isolated("a_chat_lost_at_quit_is_told_of", || {
            let mut t = T::new();
            t.send("[[short]] hello");
            t.done();
            let shut = |mode| llm_panel_engine::platform::fs::set_mode(&store::chat_dir(), mode).unwrap();
            // (a folder's mode keeps nobody out on Windows: there a file takes the folder's place)
            let (dir, aside) = (store::chat_dir(), store::root().join("chats-aside"));
            if platform::WINDOWS {
                std::fs::rename(&dir, &aside).unwrap();
                std::fs::write(&dir, "").unwrap();
            } else {
                shut(0o500);
            }
            let chat_id = t.chat().id;
            t.act(Act::Core(Cmd::Rename { chat_id, title: "After".into() }));
            t.s.shutdown(false);
            t.pump();
            if !platform::WINDOWS {
                shut(0o700);
            }
            let told = t.other.iter().any(|o| matches!(o, Out::Notify { body, .. } if body.contains("After")));
            assert!(told);
        });
    }

    #[test]
    fn attachments_and_pasted_pictures_reach_the_model() {
        isolated("attachments_and_pasted_pictures_reach_the_model", || {
            let mut t = T::new();
            let f = PathBuf::from(std::env::var("HOME").unwrap()).join("plan.md");
            std::fs::write(&f, "# Plan\n\nShip the Qt app.").unwrap();
            let text = store::attachment_from_path(&f).unwrap();
            let pic = store::image_attachment_from_bytes(PNG_1X1, "pasted image.jpg".into()).unwrap();
            t.send_with(1, "[[short]] see these", vec![text, pic]);
            assert_eq!(t.done(), "");
            let req = fake_server::requests().pop().unwrap();
            let user = req["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "user").unwrap().clone();
            let parts = user["content"].as_array().expect("text and a picture");
            assert!(parts[0]["text"].as_str().unwrap().contains("<file name=\"plan.md\">\n# Plan\n\nShip the Qt app."));
            assert!(parts[1]["image_url"]["url"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));
            let saved = t.saved();
            assert_eq!(saved.messages[0].attachments.len(), 2);
            assert!(!saved.messages[0].attachments[1].data.is_empty(), "the picture is saved with the chat");
            let files = &t.win().rows[0].head.files;
            assert!(files.contains("\"plan.md\"") && files.contains("\"pasted image.jpg\"") && files.contains("\"image\""), "{files}");
        });
    }

    #[test]
    fn a_send_while_busy_comes_back_with_its_attachments() {
        isolated("a_send_while_busy_comes_back_with_its_attachments", || {
            let mut t = T::new();
            t.s.attach(2);
            t.send("[[slow]] long one");
            t.until("the reply", |t| t.win().streaming && t.s.core.live_chat().is_some());
            let file = Attachment { name: "a.txt".into(), kind: "text".into(), text: "x".into(), ..Default::default() };
            t.send_with(2, "meanwhile", vec![file]);
            t.until("view 2's answer", |t| t.w.get(&2).is_some_and(|w| !w.done.is_empty()));
            assert_eq!(t.w[&2].done[0], "Busy — wait for the current reply");
            assert!(t.other.iter().any(|o| matches!(o, Out::Rejected { view: 2, text, atts, .. } if text == "meanwhile" && atts.len() == 1)));
            assert!(t.win().streaming, "view 1's reply goes on");
            t.act(Act::Stop);
            t.done();
        });
    }

    #[test]
    fn a_message_sent_during_a_reply_waits_for_it_and_then_goes_out() {
        isolated("a_message_sent_during_a_reply_waits_for_it_and_then_goes_out", || {
            let mut t = T::new();
            t.send("[[slow]] first");
            t.until("the reply", |t| t.s.core.live_chat().is_some());
            t.send("[[short]] and then this");
            assert_eq!(t.win().held, "[[short]] and then this");
            assert!(rejected(&t).is_empty(), "held, not given back");
            // one at a time: another goes back to the composer
            t.send("and this too");
            assert!(rejected(&t).iter().any(|(text, why)| text == "and this too" && why.contains("already waiting")));
            // the first reply ends: the held one goes out by itself, and is answered
            t.until("both replies", |t| t.chat().messages.len() == 4 && !t.win().streaming);
            let m = &t.saved().messages;
            assert_eq!((m[2].role.as_str(), m[2].content.as_str()), ("user", "[[short]] and then this"));
            assert!(m[3].error.is_none() && !m[3].content.is_empty());
            assert_eq!(t.win().held, "");
            assert_eq!(t.win().done, ["", ""]);
            t.check_rows();
        });
    }

    #[test]
    fn a_held_message_comes_back_when_the_reply_stops_or_it_is_taken_back() {
        isolated("a_held_message_comes_back_when_the_reply_stops_or_it_is_taken_back", || {
            let mut t = T::new();
            t.send("[[slow]] first");
            t.until("the reply", |t| t.s.core.live_chat().is_some());
            let file = Attachment { name: "a.txt".into(), kind: "text".into(), text: "x".into(), ..Default::default() };
            t.send_with(1, "next", vec![file]);
            assert_eq!(t.win().held, "next");
            t.act(Act::Stop);
            t.done();
            t.until("the held one back", |t| !rejected(t).is_empty());
            assert_eq!(rejected(&t), [("next".to_string(), "Not sent: you stopped the reply".to_string())]);
            assert!(t.other.iter().any(|o| matches!(o, Out::Rejected { atts, .. } if atts.len() == 1)), "with its file");
            assert_eq!((t.chat().messages.len(), t.win().held.as_str()), (2, ""));
            // taken back by the user: no reason to show
            t.other.clear();
            t.send("[[slow]] again");
            t.until("the reply", |t| t.s.core.live_chat().is_some());
            t.send("later");
            t.act(Act::Unhold);
            assert_eq!(rejected(&t), [("later".to_string(), String::new())]);
            t.pump();
            assert_eq!(t.win().held, "");
            // opening another chat gives it back too
            t.other.clear();
            t.send("later again");
            let c = t.cmd();
            t.s.new_chat(1, c);
            t.pump();
            assert_eq!(rejected(&t), [("later again".to_string(), "Not sent: you started a new chat".to_string())]);
            t.act(Act::Stop);
            t.until("the end", |t| t.s.core.live_chat().is_none());
        });
    }

    #[test]
    fn the_list_has_the_pinned_chats_the_folders_and_the_days() {
        isolated("the_list_has_the_pinned_chats_the_folders_and_the_days", || {
            let day = 24.0 * 3600.0;
            let now = store::now();
            let chat = |title: &str, pinned: bool, folder: Option<&str>, ago: f64| {
                let mut c = Chat { title: title.into(), pinned, folder: folder.map(String::from), ..Default::default() };
                c.messages.push(Message::user("Hi".into(), vec![]));
                c.updated = now - ago;
                c.save_keep_time().unwrap();
                c
            };
            let pinned = chat("Pinned one", true, Some("Rust notes"), 5.0 * day);
            let older = chat("Older in a folder", false, Some("Rust notes"), 2.0 * day);
            let newer = chat("Newer in a folder", false, Some("Rust notes"), 60.0);
            let today = chat("Today's", false, None, 30.0);
            let week = chat("This week's", false, None, 3.0 * day);
            let mut s = settings();
            s.folders = vec!["Rust notes".into(), "Empty".into()];
            let mut t = T::with(s);
            let list = |t: &T| t.s.list().0.iter().map(|i| (i.kind, i.title.clone(), i.group)).collect::<Vec<_>>();
            let row = |k: &'static str, title: &str, g: &'static str| (k, title.to_string(), g);
            assert_eq!(
                list(&t),
                [
                    row("chat", "Pinned one", "Pinned"),
                    row("folder", "Rust notes", "Folders"),
                    row("chat", "Newer in a folder", "Folders"),
                    row("chat", "Older in a folder", "Folders"),
                    row("folder", "Empty", "Folders"),
                    row("chat", "Today's", "Today"),
                    row("chat", "This week's", "Previous 7 days"),
                ]
            );
            let items = t.s.list().0;
            assert_eq!((items[1].count, items[1].collapsed, items[4].count), (2, false, 0));
            let local = |ts: f64| chrono::DateTime::from_timestamp(ts as i64, 0).unwrap().with_timezone(&chrono::Local);
            assert_eq!(items[5].when, local(today.updated).format("%H:%M").to_string());
            assert_eq!(items[6].when, local(week.updated).format("%a").to_string());
            assert!(items.iter().all(|i| !i.live));
            // a folder folds, and stays folded (a setting)
            t.act(Act::ToggleFolder("Rust notes".into()));
            t.until("the folder folded", |t| t.s.list().0.len() == 5);
            assert_eq!(list(&t)[1..3], [row("folder", "Rust notes", "Folders"), row("folder", "Empty", "Folders")]);
            assert!(t.s.list().0[1].collapsed);
            assert_eq!(Settings::load().collapsed_folders, ["Rust notes"]);
            t.act(Act::ToggleFolder("Rust notes".into()));
            t.until("the folder open again", |t| t.s.list().0.len() == 7);
            // a chat with a reply on its way says so
            let c = t.cmd();
            t.s.open(1, &today.id, c);
            t.send("[[slow]] more");
            t.until("the reply", |t| t.s.core.live_chat().is_some());
            t.pump();
            assert!(t.s.list().0.iter().any(|i| i.id == today.id && i.live));
            t.act(Act::Stop);
            t.until("the end", |t| t.s.list().0.iter().all(|i| !i.live));
            let _ = (pinned, older, newer);
        });
    }

    #[test]
    fn an_artifact_is_numbered_along_the_chat_and_a_new_version_renumbers_it() {
        isolated("an_artifact_is_numbered_along_the_chat_and_a_new_version_renumbers_it", || {
            let art = |id: &str, body: &str| format!("Here.\n\n<artifact id=\"{id}\" type=\"html\" title=\"T\">\n<p>{body}</p>\n</artifact>");
            let mut c = Chat { title: "Arts".into(), ..Default::default() };
            c.messages.push(Message::user("Make it".into(), vec![]));
            c.messages.push(Message { role: "assistant".into(), content: art("pomodoro-timer", "1"), ..Default::default() });
            c.messages.push(Message::user("And a picture".into(), vec![]));
            c.messages.push(Message { role: "assistant".into(), content: format!("{}\n\n{}", art("other", "x"), art("pomodoro-timer", "2")), ..Default::default() });
            c.save().unwrap();
            let mut t = T::new();
            let c2 = t.cmd();
            t.s.open(1, &c.id, c2);
            t.pump();
            let card = |id: &str, v: usize, of: usize| (id.to_string(), v, of);
            assert_eq!(cards(&t), [card("pomodoro-timer", 1, 2), card("other", 1, 1), card("pomodoro-timer", 2, 2)]);
            t.check_rows();
            // a third version: the cards before it say "of 3" now
            t.send("[[artifact]] once more");
            assert_eq!(t.done(), "");
            assert_eq!(cards(&t), [card("pomodoro-timer", 1, 3), card("other", 1, 1), card("pomodoro-timer", 2, 3), card("pomodoro-timer", 3, 3)]);
            t.check_rows();
            // Copy: a reply as Markdown, its artifact as code
            let copied = t.s.message_text(1, 5).unwrap();
            assert!(copied.starts_with("Here it is") && copied.contains("```html\n<!DOCTYPE html>"), "{copied}");
            assert_eq!(t.s.message_text(1, 4).as_deref(), Some("[[artifact]] once more"));
            assert_eq!(t.s.message_text(1, 9), None);
        });
    }

    #[test]
    fn a_long_chat_streams_only_its_last_rows() {
        isolated("a_long_chat_streams_only_its_last_rows", || {
            // a saved chat of 400 messages
            let mut c = Chat { title: "Long".into(), ..Default::default() };
            for i in 0..200 {
                c.messages.push(Message::user(format!("Question {i}?"), vec![]));
                c.messages.push(Message { role: "assistant".into(), content: format!("Answer {i}.\n\n```rust\nlet x = {i};\n```\n\nThat's it."), ..Default::default() });
            }
            c.save().unwrap();
            let mut t = T::new();
            let c2 = t.cmd();
            t.s.open(1, &c.id, c2);
            t.pump();
            let rows = t.win().rows.len();
            assert!(rows >= 400 * 2, "all its rows: {rows}");
            t.check_rows();
            t.send("[[short]] one more");
            assert_eq!(t.done(), "");
            assert!(t.win().streamed.len() >= 3);
            let streamed = &t.win().streamed;
            assert_eq!(streamed[0], (rows, 2), "{streamed:?}");
            assert!(streamed[1..].iter().all(|&s| s == (rows + 1, 1)), "only the reply's row: {streamed:?}");
            t.check_rows();
        });
    }

    #[test]
    fn one_window_at_a_time_and_a_second_launch_raises_it() {
        isolated("one_window_at_a_time_and_a_second_launch_raises_it", || {
            // the runtime folder is this test's own (`isolated`): never the user's socket
            assert!(std::env::var_os("LLM_PANEL_SOCK").is_none());
            assert!(daemon::window_sock_path().starts_with(std::env::var("XDG_RUNTIME_DIR").unwrap()));
            let real = PathBuf::from(format!("/run/user/{}/llm-panel.sock", llm_panel_engine::platform::user::id()));
            assert_ne!(daemon::window_sock_path(), real);
            std::fs::create_dir_all(store::root()).unwrap();
            let daemon::WindowStart::Open(lock, Some(listener)) = daemon::start_window() else { panic!("the first window opens") };
            let (tx, rx) = std::sync::mpsc::channel();
            daemon::serve_raises(listener, move || {
                let _ = tx.send(());
            });
            assert!(matches!(daemon::start_window(), daemon::WindowStart::Raised), "a second launch raises the first");
            rx.recv_timeout(Duration::from_secs(5)).expect("the first window was asked to come forward");
            // without its socket, the lock still keeps a second window out
            if platform::WINDOWS {
                // (a pipe is there as long as its program: a second window that looks for another one)
                let other = store::root().join("elsewhere");
                std::fs::create_dir_all(&other).unwrap();
                // SAFETY: Windows, where the environment can be changed at any time
                unsafe { std::env::set_var("XDG_RUNTIME_DIR", &other) };
            } else {
                std::fs::remove_file(daemon::window_sock_path()).unwrap();
            }
            match daemon::start_window() {
                daemon::WindowStart::Refused(msg) => assert!(msg.starts_with("LocalLM is already open"), "{msg}"),
                _ => panic!("the lock keeps a second window out"),
            }
            drop(lock);
            assert!(matches!(daemon::start_window(), daemon::WindowStart::Open(..)), "free once the first has closed");
        });
    }

    /// A 1×1 PNG.
    const PNG_1X1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63,
        0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44,
        0xAE, 0x42, 0x60, 0x82,
    ];
}
