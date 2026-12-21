//! The Code screen: pick a project folder, give the coding agent a task, watch each step, and
//! approve edits and commands. This file only keeps state and draws; the agent loop runs in an
//! engine (`agent.rs`) that takes [`Cmd`]s and reports back with [`Ev`]s, drained once per frame.
use crate::agent::{self, AlwaysRule, ApprovalMode, Cmd, DownReason, Engine, Ev, HistoryMessage, HistoryTool, PermissionDecision, QuestionKind, SessionInfo, StopReason, TodoItem};
use crate::effort::Effort;
use crate::effort_ui;
use crate::plan;
use crate::shot::Phase;
use crate::review;
use crate::md::Md;
use crate::server::Status;
use crate::store::fmt_k;
use crate::theme::{self, icon};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, KeyboardShortcut, Label, Layout, Margin, Modifiers, RichText,
    Sense, Stroke, StrokeKind, Ui, vec2,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use crate::mcp;
use crate::mcp_page::{self, McpPage, PageOut};
use crate::terminal::{TermOut, TerminalPanel};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

const COLUMN: f32 = 760.0;
/// Most of a tool's output kept in memory; the middle of a longer one is dropped.
const OUTPUT_CAP: usize = 512 * 1024;
const OUTPUT_HEAD: usize = 64 * 1024;
/// Files bigger than this aren't read to build a diff.
const DIFF_FILE_CAP: u64 = 2 * 1024 * 1024;
const MAX_PROJECTS: usize = 12;

/// Icons this screen adds to the shared set (Phosphor, regular weight).
pub mod ic {
    pub const OPEN_OUT: &str = "\u{E5DE}"; // arrow-square-out
    pub const CHAT: &str = "\u{E16E}"; // chat-circle-text
    pub const CODE: &str = "\u{E1BC}"; // code
    pub const WRITE: &str = "\u{E236}"; // file-plus
    pub const PATCH: &str = "\u{E27C}"; // git-diff
    pub const TODO: &str = "\u{EADC}"; // list-checks
    pub const WEB: &str = "\u{E288}"; // globe
    pub const TOOL: &str = "\u{E5D4}"; // wrench
    pub const OK: &str = "\u{E184}"; // check-circle
    pub const ASK: &str = "\u{E412}"; // shield-warning
    pub const DENIED: &str = "\u{E3DE}"; // prohibit
    pub const REWIND: &str = "\u{E08A}"; // arrow-u-up-left
    pub const UNDO: &str = "\u{E038}"; // arrow-counter-clockwise
    pub const HISTORY: &str = "\u{E1A0}"; // clock-counter-clockwise
    pub const FOLDER_PLUS: &str = "\u{E258}"; // folder-plus
    pub const STEER: &str = "\u{E046}"; // arrow-elbow-down-right
    pub const PLUG: &str = "\u{E946}"; // plug
    pub const BUG: &str = "\u{E5F4}"; // bug
    pub const TODO_OPEN: &str = "\u{E18A}"; // circle
    pub const TODO_DROPPED: &str = "\u{E602}"; // circle-dashed
    pub const DOWNLOAD: &str = "\u{E20C}"; // download-simple
    pub const ALLOWED: &str = "\u{E40C}"; // shield-check
    pub const ASK_MODE: &str = "\u{E40A}"; // shield
    pub const REVIEW: &str = "\u{E220}"; // eye
    pub const TURBO: &str = "\u{E2DE}"; // lightning
    pub const DELETED: &str = "\u{E234}"; // file-minus
    pub const PLAN: &str = "\u{E31A}"; // map-trifold
    pub const QUESTION: &str = "\u{E3E8}"; // question
    pub const BUILD: &str = "\u{E80E}"; // hammer
    pub const CAMERA: &str = "\u{E10E}"; // camera
}

/// What the screen needs from the rest of the app, each frame.
pub struct Env {
    pub status: Status,
    pub n_ctx: u64,
    /// The active profile's display name and the id it sends to the server.
    pub model_name: String,
    pub model_id: String,
    /// (reading size, interface size, small size)
    pub sizes: (f32, f32, f32),
    pub sidebar_open: bool,
    /// The local model server's port (the agent talks to it directly).
    pub port: u16,
    /// The active model profile is a remote server; the agent only runs on the local model.
    pub remote: bool,
    /// How hard the agent reasons before it acts (Off while Think is off).
    pub think: Effort,
    /// Memory on: new sessions get the memory note in their prompt (the Chat setting).
    pub memory: bool,
}

/// Requests from the screen to the app.
pub enum Out {
    StartModel,
    Toast(String),
    ToastErr(String),
    /// The recent-projects list changed: save it.
    Projects(Vec<String>),
    ShowSidebar,
    /// The user picked a Think level: save it.
    Think(Effort),
    /// The approval modes changed (project folder → mode): save them.
    Modes(BTreeMap<String, String>),
    /// Turn memory on or off (the Chat setting).
    ToggleMemory,
    /// Open the memory note.
    OpenMemory,
    /// The terminal's Run commands changed (project folder → command): save them.
    RunCommands(BTreeMap<String, String>),
    /// Show this picture big (its key and base64 JPEG, as Chat's pictures).
    OpenImage(u64, String),
}

// ======================================================================= pictures

/// A picture for the agent, in the composer or the transcript: a JPEG at most 1280 px a side, made
/// by `store::image_attachment` (or one a resumed session sent before).
#[derive(Clone, Debug, PartialEq)]
pub struct Pic {
    /// MIME type and plain base64, as jcode takes them.
    pub mime: String,
    pub data: String,
    /// Its small copy's key (the same as Chat's for the same picture).
    key: u64,
    /// Width and height in pixels, from the file's header; 0 if it couldn't be read.
    size: [u32; 2],
}

impl Pic {
    pub fn new(mime: impl Into<String>, data: String) -> Pic {
        use base64::Engine as _;
        let key = crate::store::hash_str(&data);
        let size = base64::engine::general_purpose::STANDARD
            .decode(&data)
            .ok()
            .and_then(|b| image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?.into_dimensions().ok())
            .map_or([0, 0], |(w, h)| [w, h]);
        Pic { mime: mime.into(), data, key, size }
    }

    /// From a pasted, dropped or picked picture.
    fn of(a: crate::store::Attachment) -> Pic {
        Pic::new("image/jpeg", a.data)
    }

    fn image(&self) -> agent::Image {
        (self.mime.clone(), self.data.clone())
    }
}

/// What jcode gets as the text of a message that is only pictures: jcode keeps no transcript row,
/// and so no place for the pictures, for a message without text. The transcript leaves it out.
fn pictures_only(n: usize) -> String {
    if n == 1 { "See the attached picture.".into() } else { "See the attached pictures.".into() }
}

/// The text the user typed with `n` pictures: the message's text without [`pictures_only`].
fn typed_with_pics(text: &str, n: usize) -> &str {
    if n > 0 && text.trim() == pictures_only(n) { "" } else { text }
}

/// What a worker thread (pasting, dropping, the paperclip) hands the composer.
pub enum PicIn {
    /// A picture for the next message.
    Pic(Pic),
    /// A file that isn't a picture: its path goes into the message, for the agent to read.
    Path(PathBuf),
    Err(String),
    /// Done (sent by [`PicTx`] when dropped).
    Done,
}

impl PicIn {
    /// A picture made by `store::image_attachment` or `store::attachment_from_path`, or why it couldn't be.
    pub fn made(r: Result<crate::store::Attachment, String>) -> PicIn {
        match r {
            Ok(a) => PicIn::Pic(Pic::of(a)),
            Err(e) => PicIn::Err(e),
        }
    }
}

/// A worker's way into the composer. Dropped, it says the worker is done, even if the worker
/// panicked, so the composer never waits for it forever.
pub struct PicTx(Sender<PicIn>, egui::Context);

impl PicTx {
    pub fn send(&self, p: PicIn) {
        let _ = self.0.send(p);
        self.1.request_repaint();
    }

    /// One with nobody's composer at the other end, for tests.
    #[cfg(test)]
    pub fn for_test() -> (PicTx, Receiver<PicIn>) {
        let (tx, rx) = channel();
        (PicTx(tx, egui::Context::default()), rx)
    }
}

impl Drop for PicTx {
    fn drop(&mut self) {
        let _ = self.0.send(PicIn::Done);
        self.1.request_repaint();
    }
}

/// Files as they go into the composer, on a worker thread: pictures attached, other files as their
/// paths.
pub fn pics_from_files(paths: Vec<PathBuf>, tx: PicTx) {
    for p in paths {
        tx.send(if crate::store::is_image_path(&p) { PicIn::made(crate::store::attachment_from_path(&p)) } else { PicIn::Path(p) });
    }
}

// ======================================================================= transcript model

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StepState {
    /// The call's input is still streaming in.
    Preparing,
    /// Waiting for the user's yes.
    Waiting,
    Running,
    Done,
    Failed,
    Denied,
    /// Cut short by Stop.
    Stopped,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DKind {
    Hunk,
    Ctx,
    Add,
    Del,
}

struct DLine {
    kind: DKind,
    old: Option<u32>,
    new: Option<u32>,
    text: String,
}

struct Diff {
    lines: Vec<DLine>,
    added: usize,
    removed: usize,
    /// The file didn't exist.
    created: bool,
    /// Line numbers are the file's (false: diffed from the edit's text alone).
    exact: bool,
}

struct Step {
    call_id: String,
    name: String,
    /// Input JSON as it streams in.
    raw: String,
    input: Value,
    state: StepState,
    output: String,
    /// Bytes dropped from the middle of a very long output.
    dropped: usize,
    error: Option<String>,
    t0: Option<Instant>,
    secs: Option<f64>,
    open: bool,
    /// Show the whole output or diff instead of a preview.
    all: bool,
    diff: Option<Diff>,
    /// The permission request waiting on this step.
    request: Option<String>,
    description: String,
    /// Why the call asks although the mode lets calls run (it can only be allowed once).
    reason: Option<String>,
    decision: Option<PermissionDecision>,
    /// For a plan update: the plan it left.
    todos: Option<Vec<TodoItem>>,
    /// It never got a result: the session was stopped or closed while it ran.
    unfinished: bool,
    /// The question or plan this call (one of LLM Panel's own tools) waits on the user for.
    ask: Option<Ask>,
    /// What the user's answer told the agent, until the call's result says it.
    reply: Option<String>,
}

/// A question or plan put to the user through LLM Panel's own tools, while it waits.
#[derive(Clone, Debug, PartialEq)]
struct Ask {
    request_id: String,
    kind: QuestionKind,
    /// The question, or the plan (Markdown).
    text: String,
    options: Vec<String>,
}

impl Step {
    fn new(call_id: String, name: String) -> Self {
        Step {
            call_id,
            name,
            raw: String::new(),
            input: Value::Null,
            state: StepState::Preparing,
            output: String::new(),
            dropped: 0,
            error: None,
            t0: None,
            secs: None,
            open: false,
            all: false,
            diff: None,
            request: None,
            description: String::new(),
            reason: None,
            decision: None,
            todos: None,
            unfinished: false,
            ask: None,
            reply: None,
        }
    }

    /// Parses the streamed input once it's complete (and builds the diff for edits).
    fn settle_input(&mut self, project: Option<&str>) {
        if self.input.is_null() && !self.raw.trim().is_empty() {
            self.input = serde_json::from_str(&self.raw).unwrap_or_else(|_| Value::String(self.raw.clone()));
        }
        if self.diff.is_none() {
            self.diff = diff_for(&self.name, &self.input, project);
        }
    }

    fn push_output(&mut self, s: &str) {
        self.output.push_str(&clean_output(s));
        if self.output.len() > OUTPUT_CAP {
            let cut_from = self.output.floor_char_boundary(OUTPUT_HEAD);
            let cut_to = self.output.floor_char_boundary(self.output.len() - (OUTPUT_CAP - OUTPUT_HEAD) / 2);
            if cut_to > cut_from {
                self.dropped += cut_to - cut_from;
                self.output.replace_range(cut_from..cut_to, "");
            }
        }
    }

    /// A call that started and never got a result.
    fn mark_unfinished(&mut self) {
        self.state = StepState::Stopped;
        self.unfinished = true;
        // (it started: worded as run, not as refused)
        self.t0.get_or_insert_with(Instant::now);
    }

    fn finished(&self) -> bool {
        matches!(self.state, StepState::Done | StepState::Failed | StepState::Denied | StepState::Stopped)
    }

    fn kind(&self) -> Kind {
        kind_of(&self.name)
    }
}

/// How a tool is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Read,
    Edit,
    Write,
    Patch,
    Run,
    Search,
    Todo,
    Web,
    /// A tool of an MCP server, or jcode's `mcp` tool.
    Mcp,
    Other,
}

fn kind_of(name: &str) -> Kind {
    if name.starts_with("mcp__") {
        return Kind::Mcp;
    }
    match name {
        "read" | "read_file" | "view" => Kind::Read,
        "edit" | "multiedit" | "str_replace" | "str_replace_editor" => Kind::Edit,
        "write" | "create" | "write_file" => Kind::Write,
        "apply_patch" | "patch" => Kind::Patch,
        "bash" | "shell" | "run" | "exec" => Kind::Run,
        "agentgrep" | "grep" | "glob" | "ls" | "find" | "search" => Kind::Search,
        "todo" | "todowrite" | "plan" => Kind::Todo,
        "webfetch" | "websearch" | "fetch" => Kind::Web,
        "mcp" | "mcp_call" | "mcp_search" => Kind::Mcp,
        _ => Kind::Other,
    }
}

enum Item {
    User { text: String, pics: Vec<Pic>, steer: bool, queued: bool },
    Thinking { text: String, secs: Option<f64>, live: bool, t0: Instant, open: bool },
    Text { text: String, id: Option<String> },
    Step(Box<Step>),
    Note { icon: &'static str, text: String, color: Color32 },
    End { secs: f64, ok: bool, steps: usize },
}

/// What a `history` reply is for (one per `get_history` sent, in order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hist {
    /// Rebuild the transcript from it.
    Rebuild,
    /// Find the last user turn, rewind before it, then rebuild.
    Rewind,
    /// Only count the messages (Compact needs more than 10), and notice a compaction.
    Count,
    /// See whether the compaction asked for has finished.
    Compaction,
}

/// What "Undo rewind" goes back to.
#[derive(Clone, Debug, PartialEq)]
enum Undo {
    /// jcode's own undo: the session gets back what the rewind removed.
    Rewind,
    /// This session, as its first turn's rewind left it: jcode can't take back a session's first
    /// message, so that rewind started a new session instead. Going back is resuming it.
    Resume(String),
}

/// A rewind jcode hasn't answered yet: what it put in the composer, and what Undo rewind did before
/// it, to put back if jcode refuses it.
struct Rewinding {
    words: String,
    pics: Vec<Pic>,
    undo: Option<Undo>,
}

/// What the screen says when a first turn's rewind starts a new session.
const FIRST_TURN_REWOUND: &str = "Rewound to the start. Your next message opens a new session.";

/// A compaction jcode accepted and is still doing (it gives no word when it's done: the screen
/// rereads the history until jcode's note about it changes).
struct Compaction {
    /// jcode's compaction note before it started.
    mark: Option<String>,
    t0: Instant,
    next: Instant,
}

/// The `context` request for a resumed session: jcode refuses it while it's still busy with the
/// attach, so it's sent a moment later and retried a few times.
struct CtxQuery {
    at: Instant,
    tries: u32,
    sent: bool,
}

/// How often, and for how long, the screen looks for the end of a compaction.
const COMPACT_POLL: Duration = Duration::from_millis(1500);
const CTX_QUERY_WAIT: Duration = Duration::from_millis(400);
/// How long a send waits for a transcript on its way (it would wipe what's sent meanwhile).
const LOAD_WAIT: Duration = Duration::from_secs(5);
/// A call failing the same way this many times in a row stops the turn: the agent is stuck (jcode's
/// plan tool can keep a model retrying the same mistake a thousand times).
const STUCK_AFTER: u32 = 3;
const CTX_QUERY_TRIES: u32 = 6;
const COMPACT_WAIT: Duration = Duration::from_secs(120);

/// The download of the coding agent, running on its own thread.
struct Install {
    rx: Receiver<InstallMsg>,
    cancel: Arc<AtomicBool>,
    frac: f32,
    line: String,
}

enum InstallMsg {
    Progress(f32, String),
    Done(Result<(), String>),
}

/// jcode refuses to compact a session of this many messages or fewer.
const COMPACT_MIN: usize = 10;

/// Clicks collected while drawing, applied after.
enum A {
    Toggle(usize),
    ShowAll(usize),
    ToggleThought(usize),
    /// The answer to the approval card of this step.
    Answer(usize, PermissionDecision),
    Prompt(String),
    OpenFolder,
    OpenProject(String),
    CloseProject,
    Resume(String),
    NewSession,
    Compact,
    Rewind,
    UndoRewind,
    StartModel,
    Retry,
    Send,
    Stop,
    Think(Effort),
    Install,
    CancelInstall,
    /// Ask again before what this rule allows.
    Revoke(AlwaysRule),
    Mode(ApprovalMode),
    /// Keep these changed files as they are.
    Accept(Vec<String>),
    /// Put these files back as they were.
    Reject(Vec<String>),
    /// Reject this file once the user says yes: it changed while they used the terminal.
    RejectAsk(String),
    RejectCancel,
    /// Show or hide the diff of this review row.
    ReviewToggle(usize),
    ReviewShowAll(usize),
    ReviewCollapse,
    /// Open the MCP page.
    OpenMcp,
    CloseMcp,
    /// The answer to the project's own MCP servers: allow them, or not.
    McpAnswer(bool),
    ToggleMemory,
    EditMemory,
    /// Show or hide the terminal.
    ToggleTerminal,
    /// Open the project in the system's terminal app.
    SystemTerminal,
    /// The answer to the question of this step: its n-th option.
    Choose(usize, usize),
    /// The mode the plan card builds in.
    BuildIn(ApprovalMode),
    /// Approve the plan of this step and build it.
    Build(usize),
    /// Send the plan of this step back, with the composer's text as what to change.
    KeepPlanning(usize),
    /// Pick pictures to attach (the paperclip).
    Attach,
    /// Take this picture out of the composer.
    Unpic(usize),
    /// Show the n-th picture of this transcript item big.
    OpenPic(usize, usize),
}

pub struct CodeScreen {
    ctx: egui::Context,
    engine: Option<Engine>,
    /// e.g. `jcode/0.55.1` or `mock/1`, once the engine said hello.
    server: Option<String>,
    down: Option<(DownReason, String)>,
    pub projects: Vec<String>,
    project: Option<String>,
    sessions: Vec<SessionInfo>,
    session: Option<String>,
    title: Option<String>,
    model: Option<String>,
    items: Vec<Item>,
    running: bool,
    turn_t0: Option<Instant>,
    turn_steps: usize,
    /// The turn's latest failed call, as [`failure_key`] says, and how many times in a row it failed.
    stuck: Option<(String, u32)>,
    compacting: bool,
    phase: String,
    ctx_used: Option<u64>,
    /// The session was compacted since `ctx_used` was measured: its new size is known after the
    /// next reply.
    ctx_stale: bool,
    budget: Option<u64>,
    /// The session's "Always allow" rules.
    rules: Vec<AlwaysRule>,
    /// Open the rules list (screenshot hook).
    show_rules: bool,
    /// Tool calls of the resumed session that never finished (from jcode's `context`).
    unfinished: Vec<HistoryTool>,
    ctx_query: Option<CtxQuery>,
    compaction: Option<Compaction>,
    /// jcode's note about the session's last compaction, as of the last history reply.
    compact_mark: Option<String>,
    input: String,
    /// Pictures waiting in the composer: they go with the next message.
    pics: Vec<Pic>,
    /// Where pictures made on worker threads (pasted, dropped, picked) arrive.
    pics_tx: Sender<PicIn>,
    pics_rx: Receiver<PicIn>,
    /// Workers still making pictures.
    pics_on_way: usize,
    /// Send what's in the composer once the pictures on their way are in.
    send_after_pics: bool,
    /// The paperclip's file dialog.
    pick_rx: Option<Receiver<Vec<PathBuf>>>,
    /// Small copies of the pictures on screen, by key (none if a picture couldn't be read). Dropped
    /// with the session.
    thumbs: HashMap<u64, Option<egui::TextureHandle>>,
    focus_input: bool,
    blur_input: bool,
    scroll_bottom: bool,
    hist: VecDeque<Hist>,
    /// When the last transcript (resume, rewind, undo) was asked for.
    loading: Option<Instant>,
    /// Messages in the session, as of the last history reply.
    msg_count: usize,
    /// The Think level (from the app, each frame).
    think: Effort,
    /// The reasoning effort a session is known to have: (session, jcode's value). Known only once
    /// this screen has given the session its level: before that, jcode's reports can be another
    /// session's (resuming, it can report the level of the session it had before).
    effort: Option<(String, String)>,
    /// The model server's context size, shared with the engine.
    n_ctx: Arc<AtomicU64>,
    port: u16,
    install: Option<Install>,
    install_error: Option<String>,
    /// The session's plan as last reported (replies can overtake a history rebuild).
    todos: Option<Vec<TodoItem>>,
    /// The screen asked for the engine; it starts once the model's context size is known.
    want_engine: bool,
    created: Instant,
    /// Stop was asked for and the turn hasn't ended yet.
    stopping: bool,
    /// The model was up at the last frame (a task stops when it goes away).
    model_up: bool,
    /// A message waiting for `create_session` to answer, with its pictures.
    queued_send: Option<(String, Vec<agent::Image>)>,
    /// That message as the user sent it: what Stop gives back.
    unsent: Option<Held>,
    /// After Try again: the session to put back on once the new engine is up.
    reattach: Option<String>,
    /// Offers "Undo rewind" after a rewind, until the next message.
    undo: Option<Undo>,
    rewinding: Option<Rewinding>,
    folder_rx: Option<Receiver<Option<PathBuf>>>,
    out: Vec<Out>,
    acts: Vec<A>,
    /// The screen is on show this frame (set by the app).
    pub visible: bool,
    /// When the screenshot hook's `WAIT` step started.
    test_wait: Option<Instant>,
    /// Scroll the transcript so this item is at the top.
    scroll_to_item: Option<usize>,
    /// Each project's approval mode, by folder (Ask when not set).
    modes: BTreeMap<String, ApprovalMode>,
    /// Review mode for the open project: its snapshot and the changes waiting for the user.
    review: Review,
    /// A message held back while Review mode takes its snapshot.
    held: Option<Held>,
    /// Messages held so far (numbers the next).
    held_seq: u64,
    /// Open the mode menu (screenshot hook).
    show_mode_menu: bool,
    /// Open the "…" menu (screenshot hook).
    show_menu: bool,
    /// Memory is on (from the app, each frame), shared with the engine.
    memory_on: Arc<AtomicBool>,
    /// The installed jcode can leave a project's own MCP files alone (once it has started).
    jcode_switch: Option<bool>,
    /// The open session's MCP servers, as jcode reported them.
    mcp: McpLive,
    /// The MCP page, when open (in place of the conversation).
    mcp_page: Option<Box<McpPage>>,
    /// The open project's own MCP servers that wait for the user's answer.
    mcp_ask: Option<McpAsk>,
    /// MCP servers on for the open project: the user's, and the project's own.
    mcp_on: (usize, usize),
    /// `~/local-llm/mcp.json` couldn't be read (none of its servers are given).
    mcp_broken: bool,
    /// The user's shell in the project folder, under the composer.
    term: TerminalPanel,
    term_open: bool,
    /// The terminal's Run command per project folder.
    run_cmds: BTreeMap<String, String>,
    /// The mode each project was in before Plan mode (where Shift+Tab goes back to, and what an
    /// approved plan builds in unless the user picks another).
    plan_from: BTreeMap<String, ApprovalMode>,
    /// The mode picked on the plan card.
    build_pick: Option<ApprovalMode>,
    /// An approved plan waiting for Review mode's snapshot before the agent hears of it.
    pending_build: Option<PendingBuild>,
    /// A screenshot the test hook asked for mid-run (`CODE:SHOT:<png>`).
    shot: Option<Shot>,
}

/// A test-hook screenshot: asked for at the next frame, done once the file is written.
struct Shot {
    path: String,
    asked: bool,
    done: Arc<AtomicBool>,
}

/// An approved plan that builds in Review mode, while the snapshot is taken.
struct PendingBuild {
    call_id: String,
    /// The plan card, put back if the snapshot fails.
    ask: Ask,
    /// What the agent is told once the snapshot is there.
    reply: String,
}

/// The card that asks about a project's own MCP servers.
struct McpAsk {
    dir: String,
    servers: Vec<mcp::ProjectServer>,
    /// Some were allowed before and have changed since.
    changed: bool,
}

/// What jcode said about each session's MCP servers.
#[derive(Default)]
struct McpLive {
    /// (tools, servers that failed to start), once they have started.
    ready: HashMap<String, (usize, Vec<String>)>,
    /// The MCP tools the model is offered.
    tools: HashMap<String, Vec<agent::ToolInfo>>,
}

/// Said in the transcript when MCP servers didn't start.
fn mcp_failed_note(failed: &[String]) -> String {
    match failed {
        [one] => format!("The MCP server {one} didn't start, so its tools aren't available in this session. Check it on the MCP page."),
        _ => format!("The MCP servers {} didn't start, so their tools aren't available in this session. Check them on the MCP page.", failed.join(", ")),
    }
}

/// A message waiting for Review mode's snapshot before it goes to the agent.
struct Held {
    /// Numbers its snapshot job: a snapshot taken for a message since stopped isn't this one's.
    id: u64,
    /// What the agent gets (the user's text, and the note about rejected files).
    content: String,
    /// What the user typed, and the pictures sent with it: put back if the snapshot fails.
    text: String,
    pics: Vec<Pic>,
    rejected: Vec<String>,
    /// Where its items start in the transcript.
    at: usize,
}

/// Review mode, for the open project. The store does its file work on a thread, one job at a
/// time; the screen keeps the list of changes it last reported.
#[derive(Default)]
struct Review {
    project: Option<String>,
    store: Arc<Mutex<Option<review::Store>>>,
    rows: Vec<Row>,
    jobs: VecDeque<Job>,
    running: Option<(Job, Receiver<JobDone>)>,
    /// The turn in flight is reviewed when it ends.
    armed: bool,
    /// When the last reviewed turn ended.
    last_end: Option<Instant>,
    /// Where the transcript of the task in flight begins.
    turn_from: usize,
    /// The files the agent named in edit, write and patch calls during the tasks in the list,
    /// relative to the project.
    agent_files: BTreeSet<String>,
    /// The terminal was used during a task in the list (Enter, a paste, Run, or a command
    /// running when it began or ended): files the agent didn't name may hold the user's changes.
    term_used: bool,
    /// The terminal's activity count when the task in flight began.
    term_mark: Option<u64>,
    /// The file whose Reject waits for the user's yes.
    confirm_reject: Option<String>,
    /// Files the user put back, for the agent's next message in this session.
    rejected: Vec<String>,
    collapsed: bool,
}

/// A changed file in the review list.
struct Row {
    change: review::Change,
    /// `None` for binary files and files too big to show.
    diff: Option<Diff>,
    open: bool,
    all: bool,
    /// Changed while the user used the terminal, and not by an edit of the agent's: it may hold
    /// the user's own changes.
    yours: bool,
}

impl Row {
    fn new(change: review::Change) -> Row {
        use review::Content::{Missing, Text};
        let diff = match (&change.before, &change.after) {
            (Text(a), Text(b)) => Some(unified(a, b, true)),
            (Missing, Text(b)) => Some(Diff { created: true, ..unified("", b, true) }),
            (Text(a), Missing) => Some(unified(a, "", true)),
            _ => None,
        };
        Row { change, diff, open: false, all: false, yours: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Job {
    /// The project was opened: list what waits for review, and finish a task the panel didn't
    /// see end.
    Load,
    Prepare(Then),
    Finish,
    /// List the changes again (files may have changed since).
    List,
    Accept(Vec<String>),
    Reject(Vec<String>),
    /// A snapshot no task follows.
    Disarm,
}

/// What waits for a snapshot.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    /// The held message with this number.
    Send(u64),
    /// Telling the gate (the mode changed to Review during a task; it was this mode before).
    Mode(ApprovalMode),
    /// Nothing: a turn started without a message (a late steer).
    Nothing,
    /// The approved plan, built in Review mode.
    Build,
}

struct JobDone {
    result: Result<(), String>,
    /// The files it accepted or rejected.
    done: Vec<String>,
    rows: Vec<Row>,
}

/// Runs a store job (on a worker thread).
fn run_job(store: &Mutex<Option<review::Store>>, project: &str, job: &Job) -> JobDone {
    let mut g = store.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        // only Review mode makes a store
        let opened = match job {
            Job::Load | Job::List | Job::Disarm => review::Store::existing(Path::new(project)),
            _ => review::Store::open(Path::new(project)).map(Some),
        };
        match opened {
            Ok(Some(st)) => *g = Some(st),
            Ok(None) => return JobDone { result: Ok(()), done: vec![], rows: vec![] },
            Err(e) => return JobDone { result: Err(e), done: vec![], rows: vec![] },
        }
    }
    let Some(st) = g.as_mut() else { return JobDone { result: Ok(()), done: vec![], rows: vec![] } };
    let mut done = vec![];
    let result = match job {
        Job::Load if st.active() => st.finish(),
        Job::Load | Job::List => Ok(()),
        Job::Prepare(_) => st.prepare(),
        Job::Finish => st.finish(),
        Job::Disarm => st.disarm(),
        Job::Accept(files) | Job::Reject(files) => {
            let mut first = Ok(());
            for f in files {
                let r = if matches!(job, Job::Accept(_)) { st.accept(f) } else { st.reject(f) };
                match r {
                    Ok(()) => done.push(f.clone()),
                    Err(e) if first.is_ok() => first = Err(e),
                    Err(_) => {}
                }
            }
            first
        }
    };
    JobDone { result, done, rows: st.changes().into_iter().map(Row::new).collect() }
}

/// What the agent is told with its next message about files the user put back.
const REJECTED_TAG: &str = "\n\n[LLM Panel: the user rejected your changes to ";

fn rejected_note(files: &[String]) -> String {
    format!("{REJECTED_TAG}{}. Those files are back as they were before you changed them, and files you created are gone.]", files.join(", "))
}

/// What the user typed, from a message as jcode keeps it: without LLM Panel's notes (Plan mode,
/// rejected files).
fn typed_part(content: &str) -> &str {
    let content = plan::strip_note(content).unwrap_or(content);
    content.split_once(REJECTED_TAG).map_or(content, |(text, _)| text)
}

/// `a`, `a and b`, `a, b and 2 more`.
fn file_list(files: &[String]) -> String {
    match files {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

fn told_rejected(files: &[String]) -> String {
    format!("Told the agent you rejected its changes to {}.", file_list(files))
}

/// The mode's name and its line in the menu.
fn mode_text(m: ApprovalMode) -> (&'static str, &'static str) {
    match m {
        ApprovalMode::Ask => ("Ask", "Asks before every edit and command."),
        ApprovalMode::Review => ("Review", "Commands and edits run without asking. Afterwards, accept or reject each changed file. Only changes inside the project can be rejected."),
        ApprovalMode::Turbo => ("Turbo", "Nothing asks, except sudo, git push, and deleting or editing outside the project."),
        ApprovalMode::Plan => ("Plan", "Read-only. The agent looks around, asks you questions and proposes a plan. Nothing changes until you approve it."),
    }
}

fn mode_look(m: ApprovalMode) -> (&'static str, Option<Color32>) {
    match m {
        ApprovalMode::Ask => (ic::ASK_MODE, None),
        ApprovalMode::Review => (ic::REVIEW, Some(theme::LILAC)),
        ApprovalMode::Turbo => (ic::TURBO, Some(theme::WARN)),
        // (green: read-only, nothing changes)
        ApprovalMode::Plan => (ic::PLAN, Some(theme::OK)),
    }
}

impl CodeScreen {
    pub fn new(ctx: egui::Context, projects: Vec<String>, modes: &BTreeMap<String, String>, runs: &BTreeMap<String, String>) -> Self {
        let term = TerminalPanel::new(ctx.clone());
        let (pics_tx, pics_rx) = channel();
        CodeScreen {
            ctx,
            engine: None,
            server: None,
            down: None,
            projects,
            project: None,
            sessions: vec![],
            session: None,
            title: None,
            model: None,
            items: vec![],
            running: false,
            turn_t0: None,
            turn_steps: 0,
            stuck: None,
            compacting: false,
            phase: String::new(),
            ctx_used: None,
            ctx_stale: false,
            budget: None,
            rules: vec![],
            show_rules: false,
            unfinished: vec![],
            ctx_query: None,
            compaction: None,
            compact_mark: None,
            input: String::new(),
            pics: vec![],
            pics_tx,
            pics_rx,
            pics_on_way: 0,
            send_after_pics: false,
            pick_rx: None,
            thumbs: HashMap::new(),
            focus_input: true,
            blur_input: false,
            scroll_bottom: true,
            hist: VecDeque::new(),
            loading: None,
            msg_count: 0,
            think: Effort::default(),
            effort: None,
            n_ctx: Arc::new(AtomicU64::new(0)),
            port: crate::server::PORT,
            install: None,
            install_error: None,
            todos: None,
            want_engine: false,
            created: Instant::now(),
            stopping: false,
            model_up: false,
            queued_send: None,
            unsent: None,
            reattach: None,
            undo: None,
            rewinding: None,
            folder_rx: None,
            out: vec![],
            acts: vec![],
            visible: false,
            test_wait: None,
            scroll_to_item: None,
            modes: modes.iter().map(|(p, m)| (p.clone(), ApprovalMode::from_key(m))).filter(|(_, m)| *m != ApprovalMode::Ask).collect(),
            review: Review::default(),
            held: None,
            held_seq: 0,
            show_mode_menu: false,
            show_menu: false,
            memory_on: Arc::new(AtomicBool::new(false)),
            jcode_switch: None,
            mcp: McpLive::default(),
            mcp_page: None,
            mcp_ask: None,
            mcp_on: (0, 0),
            mcp_broken: false,
            term,
            term_open: false,
            run_cmds: runs.clone(),
            plan_from: BTreeMap::new(),
            build_pick: None,
            pending_build: None,
            shot: None,
        }
    }

    pub fn take_out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    /// A turn is running.
    pub fn busy(&self) -> bool {
        self.running
    }

    /// The scripted demo engine is the one running.
    fn is_mock(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.name == "mock")
    }

    fn send_cmd(&self, cmd: Cmd) {
        if let Some(e) = &self.engine {
            e.send(cmd);
        }
    }

    /// Starts the engine the first time the screen is shown: once the model server is up (so jcode
    /// gets its real context size), or soon after if it isn't running or loading.
    pub fn ensure_engine(&mut self, env: &Env) {
        self.sync_env(env);
        self.want_engine = true;
        let settled = env.status == Status::Ready || (env.status != Status::Loading && self.created.elapsed() > Duration::from_secs(2));
        if self.engine.is_none() && (settled || self.is_mock_wanted()) {
            self.start_engine();
        }
    }

    fn is_mock_wanted(&self) -> bool {
        std::env::var("LLM_PANEL_CODE_MOCK").is_ok_and(|v| !v.is_empty())
    }

    fn start_engine(&mut self) {
        let demo = std::env::var_os("LLM_PANEL_CODE_DEMO").map(PathBuf::from);
        let opts = agent::EngineOpts { n_ctx: self.n_ctx.clone(), port: self.port, memory: self.memory_on.clone() };
        self.engine = Some(Engine::start(agent::backend(demo, opts), crate::waker(&self.ctx)));
    }

    fn sync_env(&mut self, env: &Env) {
        self.think = env.think;
        self.memory_on.store(env.memory, Ordering::Relaxed);
        self.port = env.port;
        if env.n_ctx > 0 {
            self.n_ctx.store(env.n_ctx, Ordering::Relaxed);
        }
    }

    /// The model stopped (from the sidebar, or it crashed) while the agent works: stop the task
    /// instead of leaving jcode retrying against a server that's gone.
    fn watch_model(&mut self, env: &Env) {
        let up = self.model_ok(env);
        if self.model_up && !up && self.running && !self.stopping {
            self.cancel();
            self.note(icon::STOP, "The model stopped, so the agent stopped too. Start the model, then send a message to carry on.", theme::FAINT);
            self.scroll_bottom = true;
        }
        self.model_up = up;
    }

    fn restart_engine(&mut self) {
        // the session shown goes back on once the new engine is up
        if let Some(sid) = self.session.take() {
            self.reattach = Some(sid);
        }
        self.engine = None;
        self.server = None;
        self.down = None;
        self.running = false;
        self.effort = None;
        self.hist.clear();
        self.start_engine();
    }

    /// Stops the engine (and with it jcode and anything it runs), refusing any tool call still
    /// waiting for approval. Called when the app quits.
    pub fn shutdown(&mut self) {
        if let Some(i) = self.install.take() {
            i.cancel.store(true, Ordering::Relaxed);
        }
        self.want_engine = false;
        self.engine = None;
        self.term.shutdown();
    }

    /// The terminal panel is open.
    pub fn terminal_open(&self) -> bool {
        self.term_open
    }

    /// The terminal has the keyboard: the app's shortcuts leave keys to it.
    pub fn terminal_has_focus(&self) -> bool {
        self.term_open && self.term.has_focus()
    }

    /// Ctrl+` and the top bar's button: opens the terminal with the keyboard in it, or closes it.
    pub fn toggle_terminal(&mut self) {
        self.term_open = !self.term_open;
        if self.term_open {
            self.term.focus();
        } else {
            self.focus_input = true;
        }
    }

    /// The terminal (the app gives it a resizable panel under the composer).
    pub fn terminal_ui(&mut self, ui: &mut Ui, env: &Env) {
        for out in self.term.show(ui, env.sizes) {
            match out {
                TermOut::Hide => {
                    self.term_open = false;
                    self.focus_input = true;
                }
                TermOut::SaveRunCommand(cmd) => {
                    if let Some(p) = self.project.clone() {
                        if cmd.trim().is_empty() {
                            self.run_cmds.remove(&p);
                        } else {
                            self.run_cmds.insert(p, cmd.trim().to_string());
                        }
                        self.out.push(Out::RunCommands(self.run_cmds.clone()));
                    }
                }
                TermOut::Toast(t) => self.out.push(Out::Toast(t)),
                TermOut::ToastErr(t) => self.out.push(Out::ToastErr(t)),
            }
        }
    }

    fn start_install(&mut self) {
        if self.install.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (stop, ctx, port) = (cancel.clone(), self.ctx.clone(), self.port);
        let _ = std::thread::Builder::new().name("jcode-install".into()).spawn(move || {
            let paths = crate::jcode::Paths::new();
            let (ptx, pctx) = (tx.clone(), ctx.clone());
            let r = crate::jcode::install(&paths, port, &stop, &mut |f, line| {
                let _ = ptx.send(InstallMsg::Progress(f, line));
                pctx.request_repaint();
            });
            let _ = tx.send(InstallMsg::Done(r));
            ctx.request_repaint();
        });
        self.install = Some(Install { rx, cancel, frac: 0.0, line: "Starting the download…".into() });
        self.install_error = None;
    }

    fn pump_install(&mut self) {
        let Some(inst) = self.install.as_mut() else { return };
        let mut done = None;
        while let Ok(m) = inst.rx.try_recv() {
            match m {
                InstallMsg::Progress(f, line) => {
                    inst.frac = f;
                    inst.line = line;
                }
                InstallMsg::Done(r) => done = Some(r),
            }
        }
        match done {
            Some(Ok(())) => {
                self.install = None;
                self.out.push(Out::Toast(format!("jcode {} is installed", crate::jcode::VERSION)));
                self.restart_engine();
            }
            Some(Err(e)) => {
                self.install = None;
                self.install_error = Some(e);
            }
            None => {}
        }
    }

    // ------------------------------------------------------------ projects & sessions
    /// True (and says so) when a task is running, so the session can't be switched away from.
    fn refuse_while_busy(&mut self) -> bool {
        if self.running {
            self.out.push(Out::Toast("A task is running. Stop it first (Esc).".into()));
        }
        self.running
    }

    pub fn open_project(&mut self, dir: String) {
        if self.project.as_deref() == Some(dir.as_str()) || self.refuse_while_busy() {
            return;
        }
        self.leave_session();
        self.projects.retain(|p| p != &dir);
        self.projects.insert(0, dir.clone());
        self.projects.truncate(MAX_PROJECTS);
        self.out.push(Out::Projects(self.projects.clone()));
        self.project = Some(dir.clone());
        self.term.set_project(Some(&dir));
        self.term.set_run_command(self.run_cmds.get(&dir).cloned());
        self.review = Review { project: Some(dir), ..Review::default() };
        self.queue_job(Job::Load);
        self.send_cmd(Cmd::ListSessions { limit: Some(200) });
        self.focus_input = true;
        self.mcp_page = None;
        self.refresh_mcp();
    }

    /// Reads the MCP settings again: the counts in the top bar, and the card when the project's own
    /// servers wait for an answer.
    fn refresh_mcp(&mut self) {
        let user = mcp::load_user();
        self.mcp_broken = user.is_err();
        let mine = user.as_ref().map(|l| l.on().count()).unwrap_or(0);
        let Some(dir) = self.project.clone() else {
            self.mcp_on = (mine, 0);
            self.mcp_ask = None;
            return;
        };
        let (answers, _) = mcp::load_answers();
        let state = mcp::ProjectState::load(Path::new(&dir), &answers);
        self.mcp_on = (mine, state.on().len());
        let asking: Vec<mcp::ProjectServer> = state.asking().into_iter().cloned().collect();
        self.mcp_ask = (!asking.is_empty()).then(|| McpAsk { changed: state.rows.iter().any(|(_, st)| *st == mcp::Standing::Changed), dir, servers: asking });
    }

    /// Saves the answer for the project's servers on the card.
    fn answer_mcp(&mut self, allow: bool) {
        let Some(ask) = self.mcp_ask.take() else { return };
        let (mut answers, _) = mcp::load_answers();
        for ps in &ask.servers {
            answers.set(Path::new(&ask.dir), ps, allow);
        }
        match mcp::save_answers(&answers) {
            Ok(()) => {
                let names: Vec<&str> = ask.servers.iter().map(|p| p.server.name.as_str()).collect();
                let t = if allow {
                    format!("Allowed {} for this project. They start with the next session.", names.join(", "))
                } else {
                    format!("{} won't start. You can allow {} later on the MCP page.", names.join(", "), if names.len() == 1 { "it" } else { "them" })
                };
                self.out.push(Out::Toast(t));
            }
            Err(e) => self.out.push(Out::ToastErr(format!("Your answer couldn't be saved: {e}"))),
        }
        self.refresh_mcp();
    }

    /// The MCP page is open (it takes the conversation's place).
    pub fn page_open(&self) -> bool {
        self.mcp_page.is_some()
    }

    fn open_mcp(&mut self) {
        self.mcp_page = Some(Box::new(McpPage::open(&self.ctx, self.project.as_deref(), self.jcode_switch)));
    }

    /// The MCP page, in place of the conversation and the composer.
    pub fn mcp_page_ui(&mut self, ui: &mut Ui, env: &Env) {
        let Some(page) = self.mcp_page.as_mut() else { return };
        page.set_switch(self.jcode_switch);
        let sid = self.session.clone().unwrap_or_default();
        let none = vec![];
        let live = mcp_page::Live { session: self.session.is_some(), tools: self.mcp.tools.get(&sid).unwrap_or(&none), ready: self.mcp.ready.get(&sid) };
        let outs = page.ui(ui, env.sizes, &live);
        for o in outs {
            match o {
                PageOut::Close => {
                    self.mcp_page = None;
                    self.refresh_mcp();
                    self.focus_input = true;
                }
                PageOut::Changed => self.refresh_mcp(),
            }
        }
    }

    fn close_project(&mut self) {
        if self.refuse_while_busy() {
            return;
        }
        self.leave_session();
        self.project = None;
        self.term.set_project(None);
        self.term.set_run_command(None);
        self.review = Review::default();
    }

    /// Stops what runs in the current session and clears the transcript.
    fn leave_session(&mut self) {
        if let Some(sid) = self.session.take() {
            if self.running {
                self.send_cmd(Cmd::Cancel { session_id: sid.clone() });
            }
            self.send_cmd(Cmd::DetachSession { session_id: sid });
        }
        self.items.clear();
        self.running = false;
        self.compacting = false;
        self.title = None;
        // the next session's level is never assumed: its first message carries the Think level
        self.effort = None;
        self.ctx_used = None;
        self.ctx_stale = false;
        self.rules.clear();
        self.unfinished.clear();
        self.ctx_query = None;
        self.compaction = None;
        self.compact_mark = None;
        self.queued_send = None;
        self.unsent = None;
        self.reattach = None;
        // (the composer keeps its text and pictures)
        self.thumbs.clear();
        self.undo = None;
        self.rewinding = None;
        self.hist.clear();
        self.msg_count = 0;
        self.todos = None;
        self.stopping = false;
        // the note about rejected files is for the session that made them
        self.review.rejected.clear();
    }

    /// A fresh session, created on the first message.
    pub fn new_session(&mut self) {
        if self.refuse_while_busy() {
            return;
        }
        self.leave_session();
        self.focus_input = true;
    }

    fn resume(&mut self, id: String) {
        if self.session.as_deref() == Some(id.as_str()) || self.refuse_while_busy() {
            return;
        }
        self.refresh_mcp();
        if self.mcp_ask.is_some() {
            self.out.push(Out::Toast("Answer about this project's MCP servers first.".into()));
            return;
        }
        self.leave_session();
        self.title = self.sessions.iter().find(|s| s.session_id == id).and_then(|s| s.title.clone());
        self.session = Some(id.clone());
        self.send_cmd(Cmd::AttachSession { session_id: id.clone() });
        self.get_history(&id, Hist::Rebuild);
        self.send_cmd(Cmd::GetTodoState { session_id: id });
        // its context size and unfinished tool calls (jcode's history has neither)
        self.ctx_query = Some(CtxQuery { at: Instant::now() + CTX_QUERY_WAIT, tries: 0, sent: false });
    }

    fn get_history(&mut self, sid: &str, why: Hist) {
        if matches!(why, Hist::Rebuild | Hist::Rewind) {
            self.loading = Some(Instant::now());
        }
        self.hist.push_back(why);
        self.send_cmd(Cmd::GetHistory { session_id: sid.to_string() });
    }

    /// Before a message: give the session the reasoning effort the Think level asks for. A change
    /// in the middle of a session makes the server reread it once (a KV-cache miss).
    fn sync_effort(&mut self, sid: &str) {
        let want = self.think.api();
        let known = self.effort.as_ref().filter(|(s, _)| s == sid).map(|(_, e)| e.as_str());
        if known != Some(want) {
            self.send_cmd(Cmd::SetReasoningEffort { session_id: sid.to_string(), effort: want.to_string() });
            self.effort = Some((sid.to_string(), want.to_string()));
        }
    }

    fn project_sessions(&self) -> Vec<SessionInfo> {
        let Some(p) = &self.project else { return vec![] };
        let mut v: Vec<SessionInfo> = self.sessions.iter().filter(|s| s.working_dir.as_deref().is_some_and(|d| same_dir(d, p))).cloned().collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.updated_at_ms));
        v
    }

    pub fn pick_folder(&mut self) {
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let start = self
            .project
            .as_ref()
            .and_then(|p| Path::new(p).parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()));
        std::thread::spawn(move || {
            let d = rfd::FileDialog::new().set_title("Choose a project folder").set_directory(start).pick_folder();
            let _ = tx.send(d);
            ctx.request_repaint();
        });
        self.folder_rx = Some(rx);
    }

    // ------------------------------------------------------------ pictures
    /// The composer takes pictures now: a project is open and the agent is there.
    pub fn takes_pictures(&self) -> bool {
        self.project.is_some() && self.server.is_some()
    }

    /// A worker's way into the composer (see [`PicTx`]).
    pub fn pic_tx(&mut self) -> PicTx {
        self.pics_on_way += 1;
        PicTx(self.pics_tx.clone(), self.ctx.clone())
    }

    /// Files for the composer, on a worker thread: pictures are attached (scaling a big one takes a
    /// while), other files go into the message as their paths.
    pub fn add_files(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let tx = self.pic_tx();
        std::thread::spawn(move || pics_from_files(paths, tx));
    }

    /// Files dropped on the window: a folder opens as the project; with a project open, files go
    /// into the composer.
    pub fn dropped(&mut self, paths: Vec<PathBuf>) {
        if let Some(d) = paths.iter().find(|p| p.is_dir()) {
            self.open_project(d.to_string_lossy().into_owned());
        } else if self.takes_pictures() {
            self.add_files(paths);
            self.focus_input = true;
        } else {
            self.out.push(Out::ToastErr("Drop a folder to open it as the project".into()));
        }
    }

    /// The paperclip: pictures to attach, picked in a file dialog.
    fn pick_pictures(&mut self) {
        if self.pick_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let start = self.project.clone().unwrap_or_else(home);
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new()
                .set_title("Attach pictures")
                .set_directory(start)
                .add_filter("Pictures", &crate::store::IMAGE_EXTS)
                .pick_files()
                .unwrap_or_default();
            let _ = tx.send(files);
            ctx.request_repaint();
        });
        self.pick_rx = Some(rx);
    }

    /// Pictures are being made for the composer.
    pub fn making_pictures(&self) -> bool {
        self.pics_on_way > 0
    }

    /// What the composer holds, for the screenshot hook: its text, and each picture (type, size, base64 bytes).
    pub fn composer_summary(&self) -> (String, Vec<String>) {
        let pics = self.pics.iter().map(|p| format!("{} {}x{} ({} base64 bytes)", p.mime, p.size[0], p.size[1], p.data.len())).collect();
        (self.input.clone(), pics)
    }

    /// The screenshot hook's `PASTE:` steps on this screen's composer (`REPORT` is the app's): `READY` (the window and the
    /// composer have focus; says so on stderr, for a driver to press the keys), `WAIT[:n]` (n pictures, none on its way),
    /// `TEXT:<s>`, `SEND`. False while it waits.
    pub fn paste_step(&mut self, step: &str, arg: &str, ctx: &egui::Context, env: &Env) -> bool {
        match step {
            "READY" => {
                // (asking for focus every frame keeps an X11 window from ever getting it)
                if !ctx.memory(|m| m.has_focus(composer_id())) {
                    self.focus_input = true;
                    return false;
                }
                if !ctx.input(|i| i.focused) {
                    return false;
                }
                eprintln!("PASTE:READY {arg}");
            }
            "WAIT" => {
                let done = self.pics_on_way == 0 && self.pics.len() >= arg.parse().unwrap_or(1);
                if done {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
                    eprintln!("PASTE:WAIT done at {now:.3}");
                }
                return done;
            }
            "TEXT" => return self.input.contains(arg),
            "SEND" => {
                if !self.can_send(env) || self.running {
                    return false;
                }
                self.send(env);
            }
            _ => {}
        }
        true
    }

    /// Takes in the pictures that are ready, and sends a message that waited for them.
    fn pump_pics(&mut self, env: &Env) {
        if let Some(rx) = &self.pick_rx {
            match rx.try_recv() {
                Ok(files) => {
                    self.pick_rx = None;
                    self.add_files(files);
                    self.focus_input = true;
                }
                Err(TryRecvError::Disconnected) => self.pick_rx = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        while let Ok(got) = self.pics_rx.try_recv() {
            match got {
                PicIn::Pic(p) => self.pics.push(p),
                PicIn::Path(p) => {
                    let line = p.to_string_lossy();
                    if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
                        self.input.push('\n');
                    }
                    self.input.push_str(&line);
                    self.input.push('\n');
                }
                PicIn::Err(e) => self.out.push(Out::ToastErr(e)),
                PicIn::Done => self.pics_on_way = self.pics_on_way.saturating_sub(1),
            }
        }
        if self.pics_on_way == 0 && std::mem::take(&mut self.send_after_pics) {
            self.send(env);
        }
    }

    // ------------------------------------------------------------ actions
    /// The model is up, or not needed: the demo engine runs without it unless
    /// `LLM_PANEL_CODE_MOCK=model`.
    fn model_ok(&self, env: &Env) -> bool {
        let needs = !self.is_mock() || std::env::var("LLM_PANEL_CODE_MOCK").as_deref() == Ok("model");
        !needs || (env.status == Status::Ready && !env.remote)
    }

    fn can_send(&self, env: &Env) -> bool {
        self.server.is_some() && self.project.is_some() && self.model_ok(env) && !self.compacting && !self.loading() && self.mcp_ask.is_none()
    }

    /// A transcript is on its way: it replaces the screen's, so what's sent now would vanish.
    fn loading(&self) -> bool {
        self.loading.is_some_and(|t| t.elapsed() < LOAD_WAIT) && self.hist.iter().any(|h| matches!(h, Hist::Rebuild | Hist::Rewind))
    }

    pub fn send(&mut self, env: &Env) {
        let text = self.input.trim().to_string();
        // a question or a plan waits: what's typed answers it (an answer is text: pictures stay for
        // the next message)
        let question = self.open_question();
        let nothing = text.is_empty() && (self.pics.is_empty() || question.is_some());
        // (while the session is still being created there's nothing to steer yet: keep the text)
        if nothing || !self.can_send(env) || (self.running && self.session.is_none()) || self.held.is_some() {
            return;
        }
        // a picture still on its way goes with the message: it's sent once it's in
        if self.pics_on_way > 0 && question.is_none() {
            self.send_after_pics = true;
            return;
        }
        self.input.clear();
        self.scroll_bottom = true;
        if let Some((i, kind)) = question {
            match kind {
                QuestionKind::Ask => self.answer_question(i, &text),
                QuestionKind::Plan => self.keep_planning(i, &text),
            }
            return;
        }
        let pics = std::mem::take(&mut self.pics);
        let said = if text.is_empty() { pictures_only(pics.len()) } else { text.clone() };
        if self.running {
            if let Some(sid) = &self.session {
                let images = pics.iter().map(Pic::image).collect();
                self.send_cmd(Cmd::SoftInterrupt { session_id: sid.clone(), content: said, images, urgent: false });
                self.items.push(Item::User { text, pics, steer: true, queued: true });
            }
            return;
        }
        let at = self.items.len();
        self.items.push(Item::User { text: text.clone(), pics: pics.clone(), steer: false, queued: false });
        // the agent hears which of its changes the user put back
        let rejected = std::mem::take(&mut self.review.rejected);
        let mut content = said;
        if !rejected.is_empty() {
            content.push_str(&rejected_note(&rejected));
            self.note(ic::UNDO, told_rejected(&rejected), theme::FAINT);
        }
        // in Plan mode the agent hears, with each task, that it only reads and plans
        if self.mode() == ApprovalMode::Plan {
            content = plan::with_note(&content);
        }
        // (jcode now closes the unfinished calls; the rows stay as they are)
        self.unfinished.clear();
        self.ctx_query = None;
        self.running = true;
        self.turn_t0 = Some(Instant::now());
        self.turn_steps = 0;
        self.stuck = None;
        self.phase.clear();
        self.undo = None;
        self.held_seq += 1;
        let h = Held { id: self.held_seq, content, text, pics, rejected, at };
        if self.mode() == ApprovalMode::Review {
            // the files as they are now, before the agent starts (held first: a snapshot that
            // ends now, taken for a message since stopped, must see this one is another)
            self.phase = "snapshot".into();
            let id = h.id;
            self.held = Some(h);
            self.queue_job(Job::Prepare(Then::Send(id)));
            return;
        }
        self.dispatch(h);
    }

    /// Sends a message that starts a turn.
    fn dispatch(&mut self, h: Held) {
        let images = h.pics.iter().map(Pic::image).collect();
        match self.session.clone() {
            Some(sid) => {
                self.sync_effort(&sid);
                self.send_cmd(Cmd::SendMessage { session_id: sid, content: h.content, images });
            }
            None => {
                self.queued_send = Some((h.content, images));
                // what Stop gives back while the session is being made
                self.unsent = Some(Held { content: String::new(), ..h });
                self.send_cmd(Cmd::CreateSession { working_dir: self.project.clone() });
            }
        }
    }

    pub fn cancel(&mut self) {
        if !self.running {
            return;
        }
        // an open question or plan goes at once (LLM Panel tells the agent the task was stopped)
        self.close_asks();
        self.pending_build = None;
        // still taking the snapshot: the message never goes, and comes back to the composer
        if let Some(h) = self.held.take() {
            self.running = false;
            self.phase.clear();
            self.turn_t0 = None;
            self.give_back(h);
            return;
        }
        match &self.session {
            Some(sid) => {
                self.stopping = true;
                self.send_cmd(Cmd::Cancel { session_id: sid.clone() });
            }
            // still creating the session: the message never goes, and comes back to the composer
            None => {
                self.queued_send = None;
                self.running = false;
                if let Some(h) = self.unsent.take() {
                    self.give_back(h);
                }
            }
        }
    }

    /// A message stopped before it went: its rows leave the transcript, its words go back in the
    /// composer (before anything typed since) with its pictures, and the agent hears of the files
    /// rejected with the next one.
    fn give_back(&mut self, h: Held) {
        self.items.truncate(h.at);
        if !h.text.is_empty() {
            self.input = if self.input.trim().is_empty() { h.text } else { format!("{}\n{}", h.text, self.input) };
        }
        let mut pics = h.pics;
        pics.append(&mut self.pics);
        self.pics = pics;
        self.review.rejected = h.rejected;
        self.focus_input = true;
    }

    /// The oldest step waiting for a yes/no, if any (the one the keys answer).
    fn waiting(&self) -> Option<usize> {
        self.items.iter().position(|it| matches!(it, Item::Step(s) if s.request.is_some()))
    }

    fn answer(&mut self, i: usize, d: PermissionDecision) {
        let Some(sid) = self.session.clone() else { return };
        if let Item::Step(s) = &mut self.items[i] {
            // "Always" exists only for edits and commands, and not for what asks despite the mode
            if d == PermissionDecision::AllowAlways && (AlwaysRule::for_call(&s.name, &s.input).is_none() || s.reason.is_some()) {
                return;
            }
            let Some(rid) = s.request.take() else { return };
            s.decision = Some(d);
            s.state = if d == PermissionDecision::Deny { StepState::Denied } else { StepState::Running };
            if s.state == StepState::Running {
                s.t0 = Some(Instant::now());
                // edits fold back to a one-line row once allowed; command output stays visible
                s.open = s.kind() == Kind::Run;
            } else {
                s.open = false;
            }
            self.send_cmd(Cmd::PermissionResponse { session_id: sid, request_id: rid, decision: d });
        }
        self.focus_input = true;
    }

    /// The step whose question or plan waits for the user, if any (the one the keys and the
    /// composer answer).
    fn open_question(&self) -> Option<(usize, QuestionKind)> {
        self.items.iter().enumerate().find_map(|(i, it)| match it {
            Item::Step(s) => s.ask.as_ref().map(|a| (i, a.kind)),
            _ => None,
        })
    }

    fn close_asks(&mut self) {
        for it in &mut self.items {
            if let Item::Step(s) = it {
                s.ask = None;
            }
        }
    }

    /// Answers the question of step `i` with its `n`-th option.
    fn choose(&mut self, i: usize, n: usize) {
        let pick = match self.items.get(i) {
            Some(Item::Step(s)) => s.ask.as_ref().and_then(|a| a.options.get(n).cloned()),
            _ => None,
        };
        if let Some(text) = pick {
            self.answer_question(i, &text);
        }
    }

    /// Answers the question of step `i` with `text`.
    fn answer_question(&mut self, i: usize, text: &str) {
        let Some(sid) = self.session.clone() else { return };
        let Some(Item::Step(s)) = self.items.get_mut(i) else { return };
        let Some(ask) = s.ask.take_if(|a| a.kind == QuestionKind::Ask) else { return };
        let reply = plan::answered(text.trim());
        s.reply = Some(reply.clone());
        self.send_cmd(Cmd::AnswerQuestion { session_id: sid, request_id: ask.request_id, answer: reply });
        self.focus_input = true;
        self.scroll_bottom = true;
    }

    /// Approves the plan of step `i`: the project's mode becomes the one picked on the card, then
    /// the agent hears it can build (in Review mode, once the snapshot is taken).
    fn build(&mut self, i: usize) {
        let Some(sid) = self.session.clone() else { return };
        let mode = self.build_mode();
        if self.pending_build.is_some() || (mode == ApprovalMode::Review && self.review.project.is_none()) {
            return;
        }
        let Some(Item::Step(s)) = self.items.get_mut(i) else { return };
        let Some(ask) = s.ask.take_if(|a| a.kind == QuestionKind::Plan) else { return };
        let reply = plan::approved(mode);
        s.reply = Some(reply.clone());
        // the plan folds to its row; the build follows under it
        s.open = false;
        let call_id = s.call_id.clone();
        self.build_pick = None;
        self.focus_input = true;
        self.scroll_bottom = true;
        if mode == ApprovalMode::Review {
            // the files as they are now, before the agent builds
            self.pending_build = Some(PendingBuild { call_id, ask, reply });
            self.queue_job(Job::Prepare(Then::Build));
            return;
        }
        // (the gate's new mode goes first, so it's in place for the agent's next call)
        self.set_approval_mode(mode);
        self.send_cmd(Cmd::AnswerQuestion { session_id: sid, request_id: ask.request_id, answer: reply });
    }

    /// Sends the plan of step `i` back: the agent revises it as `feedback` says, or, with none,
    /// waits for the user's next message.
    fn keep_planning(&mut self, i: usize, feedback: &str) {
        let Some(sid) = self.session.clone() else { return };
        let Some(Item::Step(s)) = self.items.get_mut(i) else { return };
        let Some(ask) = s.ask.take_if(|a| a.kind == QuestionKind::Plan) else { return };
        let reply = plan::keep(Some(feedback));
        s.reply = Some(reply.clone());
        s.open = false;
        self.build_pick = None;
        self.send_cmd(Cmd::AnswerQuestion { session_id: sid, request_id: ask.request_id, answer: reply });
        self.focus_input = true;
        self.scroll_bottom = true;
    }

    fn compact(&mut self) {
        if let (Some(sid), false) = (&self.session, self.running) {
            self.compacting = true;
            self.send_cmd(Cmd::Compact { session_id: sid.clone() });
        }
    }

    fn rewind(&mut self) {
        if let (Some(sid), false) = (self.session.clone(), self.running) {
            self.unfinished.clear();
            self.get_history(&sid, Hist::Rewind);
        }
    }

    fn undo_rewind(&mut self) {
        if self.running {
            return;
        }
        match self.undo.take() {
            Some(Undo::Rewind) => {
                if let Some(sid) = self.session.clone() {
                    self.unfinished.clear();
                    self.send_cmd(Cmd::RewindUndo { session_id: sid.clone() });
                    self.get_history(&sid, Hist::Rebuild);
                }
            }
            // back to the session a first turn's rewind left
            Some(Undo::Resume(id)) => {
                self.resume(id.clone());
                // (not resumed yet: the project's MCP servers wait for an answer)
                if self.session.as_deref() != Some(id.as_str()) {
                    self.undo = Some(Undo::Resume(id));
                }
            }
            None => {}
        }
    }

    fn apply(&mut self, env: &Env) {
        for a in std::mem::take(&mut self.acts) {
            match a {
                A::Toggle(i) => {
                    if let Some(Item::Step(s)) = self.items.get_mut(i) {
                        s.open = !s.open;
                    }
                }
                A::ShowAll(i) => {
                    if let Some(Item::Step(s)) = self.items.get_mut(i) {
                        s.all = !s.all;
                    }
                }
                A::ToggleThought(i) => {
                    if let Some(Item::Thinking { open, .. }) = self.items.get_mut(i) {
                        *open = !*open;
                    }
                }
                A::Answer(i, d) => self.answer(i, d),
                A::Prompt(p) => {
                    self.input = p;
                    self.focus_input = true;
                }
                A::OpenFolder => self.pick_folder(),
                A::OpenProject(p) => self.open_project(p),
                A::CloseProject => self.close_project(),
                A::Resume(id) => self.resume(id),
                A::NewSession => self.new_session(),
                A::Compact => self.compact(),
                A::Rewind => self.rewind(),
                A::UndoRewind => self.undo_rewind(),
                A::StartModel => self.out.push(Out::StartModel),
                A::Retry => self.restart_engine(),
                A::Send => self.send(env),
                A::Attach => self.pick_pictures(),
                A::Unpic(j) => {
                    if j < self.pics.len() {
                        self.pics.remove(j);
                    }
                }
                A::OpenPic(i, j) => {
                    if let Some(Item::User { pics, .. }) = self.items.get(i) {
                        if let Some(p) = pics.get(j) {
                            self.out.push(Out::OpenImage(p.key, p.data.clone()));
                        }
                    }
                }
                A::Stop => self.cancel(),
                A::Think(e) => {
                    self.think = e;
                    self.out.push(Out::Think(e));
                }
                A::Install => self.start_install(),
                A::CancelInstall => {
                    if let Some(i) = &self.install {
                        i.cancel.store(true, Ordering::Relaxed);
                    }
                }
                A::Revoke(rule) => {
                    if let Some(sid) = self.session.clone() {
                        self.send_cmd(Cmd::RevokeRule { session_id: sid, rule });
                    }
                }
                A::Mode(m) => self.set_approval_mode(m),
                A::Accept(files) => self.queue_job(Job::Accept(files)),
                A::Reject(files) => {
                    self.review.confirm_reject = None;
                    self.queue_job(Job::Reject(files));
                }
                A::RejectAsk(file) => self.review.confirm_reject = Some(file),
                A::RejectCancel => self.review.confirm_reject = None,
                A::ToggleTerminal => self.toggle_terminal(),
                A::SystemTerminal => {
                    if let Some(dir) = self.project.clone() {
                        if let Err(e) = crate::terminal::open_system_terminal(Path::new(&dir)) {
                            self.out.push(Out::ToastErr(e));
                        }
                    }
                }
                A::ReviewToggle(i) => {
                    if let Some(r) = self.review.rows.get_mut(i) {
                        r.open = !r.open;
                    }
                }
                A::ReviewShowAll(i) => {
                    if let Some(r) = self.review.rows.get_mut(i) {
                        r.all = !r.all;
                    }
                }
                A::ReviewCollapse => self.review.collapsed = !self.review.collapsed,
                A::OpenMcp => self.open_mcp(),
                A::CloseMcp => {
                    self.mcp_page = None;
                    self.refresh_mcp();
                }
                A::McpAnswer(allow) => self.answer_mcp(allow),
                A::ToggleMemory => self.out.push(Out::ToggleMemory),
                A::EditMemory => self.out.push(Out::OpenMemory),
                A::Choose(i, n) => self.choose(i, n),
                A::BuildIn(m) => self.build_pick = Some(m),
                A::Build(i) => self.build(i),
                A::KeepPlanning(i) => {
                    let text = std::mem::take(&mut self.input);
                    self.keep_planning(i, &text);
                }
            }
        }
    }

    // ------------------------------------------------------------ approval modes and review
    /// The open project's approval mode.
    fn mode(&self) -> ApprovalMode {
        self.project.as_ref().and_then(|p| self.modes.get(p)).copied().unwrap_or_default()
    }

    /// Sets and saves the open project's mode; the mode it had, if it changed.
    fn store_mode(&mut self, m: ApprovalMode) -> Option<ApprovalMode> {
        let project = self.project.clone()?;
        let was = self.mode();
        if m == was {
            return None;
        }
        if m == ApprovalMode::Plan {
            self.plan_from.insert(project.clone(), was);
        }
        if m == ApprovalMode::Ask {
            self.modes.remove(&project);
        } else {
            self.modes.insert(project, m);
        }
        self.save_modes();
        Some(was)
    }

    /// The mode the open project had before Plan mode (Ask if that isn't known).
    fn mode_before_plan(&self) -> ApprovalMode {
        self.project.as_ref().and_then(|p| self.plan_from.get(p)).copied().filter(|m| *m != ApprovalMode::Plan).unwrap_or_default()
    }

    /// The mode the plan card builds in.
    fn build_mode(&self) -> ApprovalMode {
        self.build_pick.unwrap_or_else(|| self.mode_before_plan())
    }

    /// Shift+Tab: Plan mode on, or back to the mode before it.
    pub fn toggle_plan(&mut self) {
        let to = if self.mode() == ApprovalMode::Plan { self.mode_before_plan() } else { ApprovalMode::Plan };
        self.set_approval_mode(to);
    }

    /// Shift+Tab switches Plan mode: a project is open, and the MCP page isn't.
    fn plan_key_ok(&self) -> bool {
        self.project.is_some() && self.mcp_page.is_none()
    }

    fn set_approval_mode(&mut self, m: ApprovalMode) {
        let Some(was) = self.store_mode(m) else { return };
        // during a task (a new session's first message, waiting for its session, included) the
        // snapshot comes first: the gate hears of Review once it's taken. A snapshot this task
        // already has, or one being taken, covers it: another would take the agent's changes
        // since for the user's.
        if m == ApprovalMode::Review && self.running && self.held.is_none() && !self.review.armed {
            if self.mode_snapshot().is_none() {
                self.queue_job(Job::Prepare(Then::Mode(was)));
            }
            return;
        }
        if let Some(sid) = self.session.clone() {
            self.send_cmd(Cmd::SetApprovalMode { session_id: sid, mode: m });
        }
    }

    /// While the snapshot for a switch to Review during a task is taken: the mode before it.
    fn mode_snapshot(&self) -> Option<ApprovalMode> {
        self.review.running.iter().map(|(j, _)| j).chain(&self.review.jobs).find_map(|j| match j {
            Job::Prepare(Then::Mode(was)) => Some(*was),
            _ => None,
        })
    }

    fn save_modes(&mut self) {
        let projects = &self.projects;
        self.modes.retain(|p, _| projects.contains(p));
        self.out.push(Out::Modes(self.modes.iter().map(|(p, m)| (p.clone(), m.key().to_string())).collect()));
    }

    fn queue_job(&mut self, job: Job) {
        if self.review.project.is_some() {
            self.review.jobs.push_back(job);
            self.pump_review();
        }
    }

    /// Takes in the store job that finished, and starts the next.
    fn pump_review(&mut self) {
        loop {
            if let Some((job, rx)) = &self.review.running {
                let done = match rx.try_recv() {
                    Ok(d) => d,
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => JobDone { result: Err("The review store stopped unexpectedly.".into()), done: vec![], rows: vec![] },
                };
                let job = job.clone();
                self.review.running = None;
                self.job_done(job, done);
                // (which may have started the next job)
                continue;
            }
            let Some(job) = self.review.jobs.pop_front() else { return };
            let Some(project) = self.review.project.clone() else { return };
            let (tx, rx) = channel();
            let (store, ctx, j) = (self.review.store.clone(), self.ctx.clone(), job.clone());
            let started = std::thread::Builder::new().name("code-review".into()).spawn(move || {
                let done = run_job(&store, &project, &j);
                let _ = tx.send(done);
                ctx.request_repaint();
            });
            if started.is_err() {
                self.job_done(job, JobDone { result: Err("Couldn't start the review store.".into()), done: vec![], rows: vec![] });
                continue;
            }
            self.review.running = Some((job, rx));
        }
    }

    /// A reviewed task begins: notes where its transcript starts and the terminal's activity, so
    /// files changed from the terminal during it can be told apart.
    fn arm_review(&mut self) {
        if self.review.armed {
            return;
        }
        self.review.armed = true;
        if self.review.rows.is_empty() {
            self.review.agent_files.clear();
            self.review.term_used = false;
        }
        self.review.turn_from = self.items.len();
        self.review.term_mark = Some(self.term.activity());
        if self.term.busy() {
            self.review.term_used = true;
        }
    }

    /// A reviewed task ended: the files the agent's edits named, and whether the terminal was used.
    fn note_review_task(&mut self) {
        let project = self.review.project.clone().unwrap_or_default();
        let from = self.review.turn_from.min(self.items.len());
        let named: Vec<String> = self.items[from..]
            .iter()
            .filter_map(|it| match it {
                Item::Step(s) if !matches!(s.state, StepState::Denied | StepState::Waiting) => Some(files_named(s, &project)),
                _ => None,
            })
            .flatten()
            .collect();
        self.review.agent_files.extend(named);
        if self.review.term_mark.take().is_some_and(|m| m != self.term.activity()) || self.term.busy() {
            self.review.term_used = true;
        }
    }

    fn job_done(&mut self, job: Job, done: JobDone) {
        // the rows keep their open diffs
        let was: HashMap<String, (bool, bool)> = self.review.rows.iter().map(|r| (r.change.path.clone(), (r.open, r.all))).collect();
        self.review.rows = done.rows;
        // a few files show their diffs straight away
        let few = self.review.rows.len() <= 3;
        let used = self.review.term_used;
        for r in &mut self.review.rows {
            (r.open, r.all) = was.get(&r.change.path).copied().unwrap_or((few, false));
            r.yours = used && !self.review.agent_files.contains(&r.change.path);
        }
        if self.review.confirm_reject.as_ref().is_some_and(|f| !self.review.rows.iter().any(|r| &r.change.path == f)) {
            self.review.confirm_reject = None;
        }
        if matches!(job, Job::Finish | Job::Load) && !self.review.rows.is_empty() {
            self.review.collapsed = false;
        }
        match (job, done.result) {
            (Job::Prepare(Then::Send(id)), Ok(())) => match self.held.take_if(|h| h.id == id) {
                Some(h) => {
                    self.arm_review();
                    self.phase.clear();
                    self.dispatch(h);
                }
                // stopped while it was taken (a message sent since waits for a snapshot of its own)
                None if self.held.is_none() => self.queue_job(Job::Disarm),
                None => {}
            },
            (Job::Prepare(Then::Send(id)), Err(e)) => {
                if let Some(h) = self.held.take_if(|h| h.id == id) {
                    self.items.truncate(h.at);
                    self.input = h.text;
                    if self.pics.is_empty() {
                        self.pics = h.pics;
                    }
                    self.review.rejected = h.rejected;
                    self.running = false;
                    self.phase.clear();
                    self.turn_t0 = None;
                    self.focus_input = true;
                }
                // (a message sent since waits for its own snapshot)
                if self.held.is_none() {
                    self.out.push(Out::ToastErr(format!("Review mode couldn't take its snapshot, so nothing was sent. {e}")));
                }
            }
            (Job::Prepare(Then::Mode(_)), Ok(())) => {
                if self.mode() == ApprovalMode::Review {
                    if let Some(sid) = self.session.clone() {
                        self.send_cmd(Cmd::SetApprovalMode { session_id: sid, mode: ApprovalMode::Review });
                    }
                    self.arm_review();
                } else {
                    self.queue_job(Job::Disarm);
                }
            }
            (Job::Prepare(Then::Mode(was)), Err(e)) => {
                if self.mode() == ApprovalMode::Review {
                    self.set_approval_mode(was);
                }
                self.out.push(Out::ToastErr(format!("Review mode couldn't take its snapshot. {e}")));
            }
            (Job::Prepare(Then::Build), Ok(())) => match self.pending_build.take() {
                Some(b) => {
                    self.store_mode(ApprovalMode::Review);
                    if let Some(sid) = self.session.clone() {
                        self.send_cmd(Cmd::SetApprovalMode { session_id: sid.clone(), mode: ApprovalMode::Review });
                        self.arm_review();
                        self.send_cmd(Cmd::AnswerQuestion { session_id: sid, request_id: b.ask.request_id, answer: b.reply });
                    }
                }
                // stopped while it was taken
                None => self.queue_job(Job::Disarm),
            },
            (Job::Prepare(Then::Build), Err(e)) => {
                if let Some(b) = self.pending_build.take() {
                    // the card comes back: build in another mode, or keep planning
                    if let Some(s) = self.step_mut(&b.call_id) {
                        s.ask = Some(b.ask);
                        s.reply = None;
                        s.open = true;
                    }
                }
                self.out.push(Out::ToastErr(format!("Review mode couldn't take its snapshot, so the build didn't start. {e}")));
            }
            (Job::Prepare(Then::Nothing), Err(e)) => {
                self.review.armed = false;
                self.note(icon::WARNING, format!("Review mode couldn't take its snapshot, so this turn's changes can't be reviewed. {e}"), theme::ERR);
            }
            (Job::Reject(_), r) => {
                for f in done.done {
                    if !self.review.rejected.contains(&f) {
                        self.review.rejected.push(f);
                    }
                }
                if let Err(e) = r {
                    self.out.push(Out::ToastErr(e));
                }
            }
            (_, Err(e)) => self.out.push(Out::ToastErr(e)),
            _ => {}
        }
    }

    // ------------------------------------------------------------ events
    /// Drains the engine, the install and the folder dialog. Call every frame, shown or not.
    pub fn pump(&mut self, env: &Env) {
        self.sync_env(env);
        self.watch_model(env);
        if self.want_engine && self.engine.is_none() && self.down.is_none() {
            self.ensure_engine(env);
            if self.engine.is_none() {
                self.ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        self.pump_install();
        if let Some(rx) = &self.folder_rx {
            if let Ok(d) = rx.try_recv() {
                self.folder_rx = None;
                if let Some(d) = d {
                    self.open_project(d.to_string_lossy().into_owned());
                }
            }
        }
        self.pump_pics(env);
        let evs = match self.engine.as_mut() {
            Some(e) => e.poll(),
            None => return,
        };
        for ev in evs {
            self.on_event(ev);
        }
        if self.review.armed && !self.running {
            self.review.armed = false;
            self.review.last_end = Some(Instant::now());
            self.note_review_task();
            self.queue_job(Job::Finish);
        }
        self.pump_review();
        if self.running {
            self.ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.poll_compaction();
        self.poll_ctx_query();
    }

    fn poll_ctx_query(&mut self) {
        let Some(q) = &mut self.ctx_query else { return };
        if q.sent || self.running {
            return;
        }
        let now = Instant::now();
        if now < q.at {
            self.ctx.request_repaint_after(q.at - now);
            return;
        }
        q.sent = true;
        q.tries += 1;
        if let Some(sid) = self.session.clone() {
            self.send_cmd(Cmd::RuntimeCommand { session_id: sid, command: "context".into(), args: vec![] });
        }
    }

    /// While a compaction runs: reread the history now and then to see whether it's done.
    fn poll_compaction(&mut self) {
        let Some(c) = &mut self.compaction else { return };
        let now = Instant::now();
        if now >= c.next && !self.hist.contains(&Hist::Compaction) {
            c.next = now + COMPACT_POLL;
            if let Some(sid) = self.session.clone() {
                self.get_history(&sid, Hist::Compaction);
            }
        }
        self.ctx.request_repaint_after(COMPACT_POLL);
    }

    fn mine(&self, ev: &Ev) -> bool {
        match ev.session() {
            Some(s) => self.session.as_deref() == Some(s),
            None => true,
        }
    }

    /// The step for `call_id`; an empty id means the newest one.
    fn step_mut(&mut self, call_id: &str) -> Option<&mut Step> {
        self.items.iter_mut().rev().find_map(|it| match it {
            Item::Step(s) if call_id.is_empty() || s.call_id == call_id => Some(s.as_mut()),
            _ => None,
        })
    }

    fn note(&mut self, icon: &'static str, text: impl Into<String>, color: Color32) {
        self.items.push(Item::Note { icon, text: text.into(), color });
    }

    fn on_event(&mut self, ev: Ev) {
        // replies about sessions are handled whichever session they name
        match &ev {
            Ev::HelloOk { server, .. } => {
                self.server = Some(server.clone());
                self.down = None;
                self.send_cmd(Cmd::ListSessions { limit: Some(200) });
                // after Try again: the session shown goes back on, transcript and all. Not when a
                // message already waits to go (its snapshot was being taken): it starts a session,
                // as it would have. If it can't yet (MCP servers wait for an answer), it leaves the
                // screen instead: what's sent next starts another session.
                if let Some(id) = self.reattach.take().filter(|_| self.held.is_none() && self.queued_send.is_none()) {
                    self.resume(id.clone());
                    if self.session.as_deref() != Some(id.as_str()) {
                        self.leave_session();
                    }
                }
                return;
            }
            Ev::EngineDown { reason, message } => {
                self.down = Some((*reason, message.clone()));
                self.server = None;
                self.running = false;
                return;
            }
            Ev::Sessions { sessions } => {
                self.sessions = sessions.clone();
                return;
            }
            Ev::JcodeBuild { project_switch } => {
                self.jcode_switch = Some(*project_switch);
                return;
            }
            // kept for every session: they can come before the session is the open one
            Ev::McpReady { session_id, tool_count, failed_servers } => {
                self.mcp.ready.insert(session_id.clone(), (*tool_count, failed_servers.clone()));
                self.send_cmd(Cmd::ListTools { session_id: session_id.clone() });
                if self.session.as_deref() == Some(session_id.as_str()) && !failed_servers.is_empty() {
                    self.note(ic::PLUG, mcp_failed_note(failed_servers), theme::WARN);
                }
                return;
            }
            Ev::Tools { session_id, tools } => {
                let mcp: Vec<agent::ToolInfo> = tools.iter().filter(|t| t.name.starts_with("mcp__")).cloned().collect();
                self.mcp.tools.insert(session_id.clone(), mcp);
                return;
            }
            Ev::Attached { session } => {
                match self.sessions.iter_mut().find(|s| s.session_id == session.session_id) {
                    Some(s) => *s = session.clone(),
                    None => self.sessions.push(session.clone()),
                }
                let mut fresh = false;
                if self.session.is_none() {
                    if let Some((text, images)) = self.queued_send.take() {
                        self.unsent = None;
                        let sid = session.session_id.clone();
                        self.session = Some(sid.clone());
                        fresh = true;
                        // the gate's mode, before the first message (while the snapshot for a
                        // switch to Review is taken, the mode before: Review follows once it is)
                        let mode = match self.mode_snapshot() {
                            Some(was) if self.mode() == ApprovalMode::Review => was,
                            _ => self.mode(),
                        };
                        self.send_cmd(Cmd::SetApprovalMode { session_id: sid.clone(), mode });
                        // the Think level, before the first message: never assumed to be the level
                        // jcode starts a session at
                        self.effort = None;
                        self.sync_effort(&sid);
                        // shown by its task until jcode names it (a name set here would stop jcode's)
                        if session.title.is_none() {
                            let title = agent::title_of(plan::strip_note(&text).unwrap_or(&text));
                            self.title = Some(title.clone());
                            if let Some(s) = self.sessions.iter_mut().find(|s| s.session_id == sid) {
                                s.title = Some(title);
                            }
                        }
                        self.send_cmd(Cmd::SendMessage { session_id: sid, content: text, images });
                    }
                }
                if self.session.as_deref() == Some(session.session_id.as_str()) {
                    if let Some(t) = &session.title {
                        self.title = Some(t.clone());
                    }
                    // a resumed session (the gate may know it with another mode)
                    if !fresh {
                        self.send_cmd(Cmd::SetApprovalMode { session_id: session.session_id.clone(), mode: self.mode() });
                    }
                }
                return;
            }
            Ev::SessionRenamed { session_id, display_title, .. } => {
                if let Some(s) = self.sessions.iter_mut().find(|s| &s.session_id == session_id) {
                    s.title = Some(display_title.clone());
                }
                if self.session.as_deref() == Some(session_id.as_str()) {
                    self.title = Some(display_title.clone());
                }
                return;
            }
            Ev::Error { code, message } if code == "mcp_blocked" => {
                let message = message.clone();
                self.leave_session();
                self.queued_send = None;
                self.running = false;
                self.refresh_mcp();
                self.note(ic::PLUG, message, theme::WARN);
                return;
            }
            Ev::Error { code, message } if code == agent::REWIND_REFUSED => {
                let message = message.clone();
                self.rewind_refused(&message);
                return;
            }
            Ev::Error { message, .. } => {
                // jcode still busy with the session: ask again a little later (only a nicety)
                if let Some(q) = self.ctx_query.as_mut().filter(|q| q.sent && message.contains("Retry this runtime command")) {
                    if q.tries < CTX_QUERY_TRIES {
                        q.sent = false;
                        q.at = Instant::now() + CTX_QUERY_WAIT * (q.tries + 1);
                    } else {
                        self.ctx_query = None;
                    }
                    return;
                }
                if let Some(why) = compact_refusal(message).filter(|_| self.compacting) {
                    self.compacting = false;
                    self.note(icon::COMPACT, why, theme::FAINT);
                    return;
                }
                self.note(icon::WARNING, message.clone(), theme::ERR);
                if !self.visible {
                    self.out.push(Out::ToastErr(format!("Coding agent: {message}")));
                }
                if self.session.is_none() && self.queued_send.take().is_some() {
                    self.unsent = None;
                    self.running = false;
                }
                self.compacting = false;
                return;
            }
            _ => {}
        }
        if !self.mine(&ev) {
            return;
        }
        let project = self.project.clone();
        match ev {
            Ev::History { messages, .. } => {
                self.msg_count = messages.len();
                let mark = compaction_mark(&messages);
                let changed = mark != self.compact_mark;
                self.compact_mark = mark;
                match self.hist.pop_front() {
                    Some(Hist::Rebuild) => {
                        // (a rewind is over once its transcript is back)
                        self.rewinding = None;
                        self.rebuild(messages);
                    }
                    Some(Hist::Rewind) => self.rewind_with(messages),
                    // after a turn: jcode compacts by itself when the context runs full
                    Some(Hist::Count) if changed && self.compaction.is_none() => {
                        self.ctx_stale = false;
                        // it happened during the turn: above the turn's footer
                        let at = self.items.len() - matches!(self.items.last(), Some(Item::End { .. })) as usize;
                        let text = "The context was nearly full, so older messages were compacted to make room.".to_string();
                        self.items.insert(at, Item::Note { icon: icon::COMPACT, text, color: theme::FAINT });
                    }
                    Some(Hist::Compaction) => {
                        let Some(c) = &self.compaction else { return };
                        if self.compact_mark != c.mark {
                            self.compaction = None;
                            self.compacting = false;
                            self.ctx_stale = self.ctx_used.is_some();
                            self.note(icon::COMPACT, "Compacted: older messages are now a short summary, so there is more room for the task.", theme::FAINT);
                        } else if c.t0.elapsed() > COMPACT_WAIT {
                            self.compaction = None;
                            self.compacting = false;
                            self.note(icon::COMPACT, "Compacting is taking long. It finishes in the background; you can carry on.", theme::FAINT);
                        }
                    }
                    Some(Hist::Count) | None => {}
                }
            }
            Ev::AlwaysRules { rules, .. } => self.rules = rules,
            Ev::RuntimeCommandResult { command, data, .. } => {
                if command == "context" {
                    self.ctx_query = None;
                    let c = agent::read_context(&data);
                    if self.ctx_used.is_none() {
                        self.ctx_used = c.used;
                    }
                    self.unfinished = c.unfinished;
                    self.add_unfinished();
                }
            }
            Ev::TodoState { state, .. } => {
                self.todos = Some(state.todos);
                self.show_plan();
            }
            Ev::ContextCapChanged { effective_budget, .. } => self.budget = Some(effective_budget as u64),
            Ev::Compacted { message, .. } => {
                // accepted, or refused with the reason
                if let Some(why) = compact_refusal(&message) {
                    self.compacting = false;
                    self.note(icon::COMPACT, why, theme::FAINT);
                } else if self.compacting {
                    let now = Instant::now();
                    self.compaction = Some(Compaction { mark: self.compact_mark.clone(), t0: now, next: now + COMPACT_POLL / 2 });
                }
            }
            Ev::ModelInfo { session_id, model, reasoning_effort, .. } => {
                self.model = model;
                if let Some(e) = reasoning_effort
                    && self.effort.as_ref().is_some_and(|(s, _)| *s == session_id)
                {
                    self.effort = Some((session_id, e));
                }
            }
            Ev::TextDelta { text, message_id, .. } => {
                match self.items.last_mut() {
                    Some(Item::Text { text: t, id }) if message_id.is_none() || *id == message_id => t.push_str(&text),
                    _ => self.items.push(Item::Text { text, id: message_id }),
                }
                self.close_thinking(None);
            }
            Ev::TextReplace { text, message_id, .. } => {
                let pos = self.items.iter().rposition(|it| matches!(it, Item::Text { id, .. } if message_id.is_none() || *id == message_id));
                if let Some(i) = pos {
                    if text.is_empty() {
                        self.items.remove(i);
                    } else if let Item::Text { text: t, .. } = &mut self.items[i] {
                        *t = text;
                    }
                }
            }
            Ev::TextDone { .. } | Ev::MessageAccepted { .. } | Ev::Ok | Ev::Unknown => {}
            // (dsh only; the egui screen runs jcode)
            Ev::ToolBackground { .. } => {}
            Ev::ReasoningDelta { text, .. } => match self.items.last_mut() {
                Some(Item::Thinking { text: t, live: true, .. }) => t.push_str(&text),
                _ => self.items.push(Item::Thinking { text, secs: None, live: true, t0: Instant::now(), open: false }),
            },
            Ev::ReasoningDone { duration_secs, .. } => self.close_thinking(duration_secs),
            Ev::ToolStart { call_id, name, .. } => {
                self.close_thinking(None);
                self.turn_steps += 1;
                let open = kind_of(&name) == Kind::Run;
                let mut s = Step::new(call_id, name);
                s.open = open;
                self.items.push(Item::Step(Box::new(s)));
            }
            Ev::ToolInputDelta { call_id, delta, .. } => {
                if let Some(s) = self.step_mut(&call_id) {
                    s.raw.push_str(&delta);
                    // complete JSON: read the file for the diff now, before the tool changes it
                    if s.input.is_null() && s.raw.trim_end().ends_with('}') {
                        if let Ok(v) = serde_json::from_str::<Value>(&s.raw) {
                            s.input = v;
                            s.settle_input(project.as_deref());
                        }
                    }
                }
            }
            Ev::ToolCall { call_id, name, input, .. } => {
                if self.step_mut(&call_id).is_none() {
                    self.turn_steps += 1;
                    self.items.push(Item::Step(Box::new(Step::new(call_id.clone(), name))));
                }
                if let Some(s) = self.step_mut(&call_id) {
                    if s.input != input {
                        s.input = input;
                        s.diff = None;
                    }
                    s.settle_input(project.as_deref());
                }
            }
            Ev::ToolExec { call_id, .. } => {
                if let Some(s) = self.step_mut(&call_id) {
                    s.settle_input(project.as_deref());
                    s.request = None;
                    s.state = StepState::Running;
                    s.t0.get_or_insert_with(Instant::now);
                }
            }
            Ev::ToolOutputDelta { call_id, delta, .. } => {
                if let Some(s) = self.step_mut(&call_id) {
                    s.push_output(&delta);
                }
            }
            Ev::ToolDone { call_id, output, error, .. } => {
                let stopping = self.stopping;
                let mut failed = None;
                if let Some(s) = self.step_mut(&call_id) {
                    // jcode ends a command it was told to stop as if it had finished
                    let cut_short = stopping && error.is_none() && s.state == StepState::Running;
                    s.settle_input(project.as_deref());
                    // (and says it succeeded: not shown for a command that was stopped)
                    if !(cut_short && output.trim() == NO_OUTPUT) {
                        s.push_output(&output);
                    }
                    s.request = None;
                    // (LLM Panel closed its question or plan, if it was still open)
                    s.ask = None;
                    s.open = s.open && s.state != StepState::Waiting && panel_kind(s).is_none();
                    s.secs = s.t0.map(|t| t.elapsed().as_secs_f64());
                    // refused while its card was still up (stopped, or LLM Panel said no for it)
                    if s.state == StepState::Waiting {
                        s.state = StepState::Denied;
                    }
                    if s.state != StepState::Denied {
                        s.state = match &error {
                            None if cut_short => StepState::Stopped,
                            None => StepState::Done,
                            Some(e) if e.eq_ignore_ascii_case("interrupted") => StepState::Stopped,
                            Some(_) => StepState::Failed,
                        };
                    }
                    // a failed command stays open; a passing one, or a stopped one with nothing to
                    // show, folds to its row
                    if s.kind() == Kind::Run && (s.state == StepState::Done || (s.state == StepState::Stopped && s.output.trim().is_empty())) {
                        s.open = false;
                    }
                    s.error = error;
                    if s.state == StepState::Failed {
                        failed = Some((failure_key(s), failed_what(s), s.kind() == Kind::Todo));
                    }
                    if s.kind() == Kind::Todo && s.state == StepState::Done {
                        let dropped = drop_retried_plans(&mut self.items);
                        self.turn_steps = self.turn_steps.saturating_sub(dropped);
                    }
                }
                self.count_failure(failed);
            }
            Ev::PermissionRequest { request_id, tool_name, description, call_id, input, reason, .. } => {
                let reason = reason.map(|r| format!("Asks even in {} mode, because {r}.", mode_text(self.mode()).0));
                self.close_thinking(None);
                let found = match &call_id {
                    Some(c) => self.step_mut(c).is_some(),
                    None => self.items.iter().any(|it| matches!(it, Item::Step(s) if s.name == tool_name && !s.finished())),
                };
                if !found {
                    self.turn_steps += 1;
                    self.items.push(Item::Step(Box::new(Step::new(call_id.clone().unwrap_or_default(), tool_name.clone()))));
                }
                let target = match &call_id {
                    Some(c) if found => c.clone(),
                    _ => String::new(),
                };
                let step = if target.is_empty() {
                    self.items.iter_mut().rev().find_map(|it| match it {
                        Item::Step(s) if s.name == tool_name && !s.finished() => Some(s.as_mut()),
                        _ => None,
                    })
                } else {
                    self.step_mut(&target)
                };
                if let Some(s) = step {
                    // the call exactly as it will run (and the file before it changes)
                    if let Some(v) = input.filter(|v| !v.is_null() && *v != s.input) {
                        s.input = v;
                        s.diff = None;
                    }
                    s.settle_input(project.as_deref());
                    s.state = StepState::Waiting;
                    s.request = Some(request_id);
                    s.description = description;
                    s.reason = reason;
                    s.open = true;
                }
                if self.input.trim().is_empty() {
                    self.blur_input = true;
                }
                self.scroll_bottom = true;
                if !self.visible {
                    self.out.push(Out::Toast("The coding agent is waiting for your approval".into()));
                }
            }
            Ev::Question { request_id, call_id, kind, text, options, .. } => {
                self.close_thinking(None);
                let at = call_id
                    .as_ref()
                    .and_then(|c| self.items.iter().position(|it| matches!(it, Item::Step(s) if &s.call_id == c)))
                    .or_else(|| self.items.iter().rposition(|it| matches!(it, Item::Step(s) if !s.finished() && s.ask.is_none() && panel_kind(s) == Some(kind))));
                let i = match at {
                    Some(i) => i,
                    None => {
                        self.turn_steps += 1;
                        let tool = if kind == QuestionKind::Plan { plan::PLAN_TOOL } else { plan::ASK_TOOL };
                        let name = format!("mcp__{}__{tool}", plan::SERVER);
                        self.items.push(Item::Step(Box::new(Step::new(call_id.unwrap_or_else(|| request_id.clone()), name))));
                        self.items.len() - 1
                    }
                };
                if let Item::Step(s) = &mut self.items[i] {
                    s.settle_input(project.as_deref());
                    s.state = StepState::Running;
                    s.t0.get_or_insert_with(Instant::now);
                    s.open = true;
                    s.ask = Some(Ask { request_id, kind, text, options });
                }
                if kind == QuestionKind::Plan {
                    self.build_pick = None;
                }
                // (the keys answer while the composer is empty)
                if self.input.trim().is_empty() {
                    self.blur_input = true;
                }
                self.scroll_bottom = true;
                if !self.visible {
                    let what = if kind == QuestionKind::Plan { "The coding agent's plan is ready for you" } else { "The coding agent has a question for you" };
                    self.out.push(Out::Toast(what.into()));
                }
            }
            Ev::TokenUsage { input, output, prompt_tokens, effective_budget, .. } => {
                self.ctx_used = Some(prompt_tokens.unwrap_or(input) + output);
                self.ctx_stale = false;
                if let Some(b) = effective_budget {
                    self.budget = Some(b as u64);
                }
            }
            Ev::TurnStopped { reason, message, .. } => {
                // a stop the user asked for shows in the turn's footer; anything else says why
                let text = match reason {
                    StopReason::Interrupted => None,
                    StopReason::LimitReached => Some(format!("Stopped: limit reached. {message}")),
                    _ if message.trim().is_empty() => Some("The turn stopped unexpectedly".to_string()),
                    _ => Some(message),
                };
                if let Some(text) = text {
                    self.note(icon::WARNING, text, theme::ERR);
                }
            }
            Ev::TurnDone { success, .. } => {
                self.close_thinking(None);
                // anything still waiting or running won't finish now
                self.pending_build = None;
                for it in &mut self.items {
                    if let Item::Step(s) = it {
                        s.ask = None;
                        if !s.finished() {
                            s.request = None;
                            s.state = if s.state == StepState::Waiting { StepState::Denied } else { StepState::Stopped };
                        }
                    }
                    if let Item::User { queued, .. } = it {
                        *queued = false;
                    }
                }
                let secs = self.turn_t0.take().map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
                if self.running {
                    self.items.push(Item::End { secs, ok: success != Some(false), steps: self.turn_steps });
                }
                self.running = false;
                self.stopping = false;
                self.stuck = None;
                self.phase.clear();
                self.focus_input = true;
                // changes still waiting for review may have moved on
                if !self.review.armed && !self.review.rows.is_empty() {
                    self.queue_job(Job::List);
                }
                if let Some(sid) = self.session.clone() {
                    let now = chrono::Utc::now().timestamp_millis();
                    if let Some(s) = self.sessions.iter_mut().find(|s| s.session_id == sid) {
                        s.updated_at_ms = Some(now);
                    }
                    self.get_history(&sid, Hist::Count);
                }
            }
            Ev::SoftInterruptInjected { point, .. } => {
                // the user had their say: a fresh start for the loop guard
                self.stuck = None;
                for it in &mut self.items {
                    if let Item::User { queued, .. } = it {
                        *queued = false;
                    }
                }
                if point == "turn_start" && !self.running {
                    self.running = true;
                    self.turn_t0 = Some(Instant::now());
                    self.turn_steps = 0;
                    // reviewed with the last turn's snapshot when it just ended, else a new one
                    if self.mode() == ApprovalMode::Review {
                        self.arm_review();
                        if !self.review.last_end.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
                            self.queue_job(Job::Prepare(Then::Nothing));
                        }
                    }
                }
            }
            Ev::SessionStatus { status, .. } => {
                if status == "compacting" {
                    self.compacting = true;
                } else if status == "idle" && self.compaction.is_none() {
                    self.compacting = false;
                }
            }
            Ev::ConnectionPhase { phase, .. } => self.phase = phase,
            // handled above
            Ev::HelloOk { .. } | Ev::EngineDown { .. } | Ev::Error { .. } | Ev::Sessions { .. } | Ev::Attached { .. } | Ev::SessionRenamed { .. } | Ev::JcodeBuild { .. } | Ev::McpReady { .. } | Ev::Tools { .. } => {}
        }
    }

    /// The plan shows under its newest update; older ones fold away.
    fn show_plan(&mut self) {
        let Some(todos) = self.todos.clone() else { return };
        let newest = self.items.iter().rposition(|it| matches!(it, Item::Step(s) if s.kind() == Kind::Todo && s.state == StepState::Done));
        for (i, it) in self.items.iter_mut().enumerate() {
            if let Item::Step(s) = it {
                if s.kind() == Kind::Todo {
                    if Some(i) == newest {
                        s.open = !todos.is_empty();
                        s.todos = Some(todos.clone());
                    } else {
                        s.open = false;
                    }
                }
            }
        }
    }

    fn close_thinking(&mut self, secs: Option<f64>) {
        for it in self.items.iter_mut().rev() {
            if let Item::Thinking { live, secs: s, t0, .. } = it {
                if *live {
                    *live = false;
                    *s = Some(secs.unwrap_or_else(|| t0.elapsed().as_secs_f64()));
                }
                break;
            }
        }
    }

    /// The loop guard: stops the turn when the same call has failed the same way [`STUCK_AFTER`]
    /// times in a row, leaving one row for it and one line saying why. `failed` is the latest
    /// call's failure (its [`failure_key`], what to call it, and whether it's a plan update);
    /// `None` for one that didn't fail.
    fn count_failure(&mut self, failed: Option<(String, String, bool)>) {
        let Some((key, what, plan)) = failed else {
            self.stuck = None;
            return;
        };
        let n = match &self.stuck {
            Some((k, n)) if *k == key => n + 1,
            _ => 1,
        };
        self.stuck = Some((key.clone(), n));
        if n < STUCK_AFTER || !self.running || self.stopping || self.session.is_none() {
            return;
        }
        // one row: for the plan, its last failed update this turn (each was a try at the same
        // update), else the last of the streak
        let dropped = match plan {
            true => drop_failed(&mut self.items, |s| s.kind() == Kind::Todo, usize::MAX),
            false => drop_failed(&mut self.items, |s| failure_key(s) == key, n as usize),
        };
        self.turn_steps = self.turn_steps.saturating_sub(dropped);
        self.note(icon::WARNING, format!("Stopped: {what} failed {n} times in a row with the same error, so the agent was stuck in a loop."), theme::WARN);
        self.cancel();
    }

    fn rebuild(&mut self, messages: Vec<HistoryMessage>) {
        let project = self.project.clone();
        self.items.clear();
        for m in messages {
            match m.role.as_str() {
                "user" if !m.content.trim().is_empty() || !m.images.is_empty() => {
                    let pics: Vec<Pic> = m.images.into_iter().map(|(mime, data)| Pic::new(mime, data)).collect();
                    let content = plan::strip_note(&m.content).unwrap_or(&m.content);
                    match content.split_once(REJECTED_TAG) {
                        Some((text, rest)) => {
                            let files: Vec<String> = rest.split_once(". Those files").map_or(rest, |(f, _)| f).split(", ").map(String::from).collect();
                            let text = typed_with_pics(text, pics.len()).to_string();
                            self.items.push(Item::User { text, pics, steer: false, queued: false });
                            self.note(ic::UNDO, told_rejected(&files), theme::FAINT);
                        }
                        None => {
                            let text = typed_with_pics(content, pics.len()).to_string();
                            self.items.push(Item::User { text, pics, steer: false, queued: false });
                        }
                    }
                }
                "assistant" if !m.content.trim().is_empty() => self.items.push(Item::Text { text: m.content, id: None }),
                "tool" => {
                    let Some(t) = m.tool else { continue };
                    let mut s = Step::new(t.id, t.name);
                    s.input = t.input;
                    s.settle_input(project.as_deref());
                    s.push_output(&m.content);
                    s.state = StepState::Done;
                    // what jcode stores for a call its gate refused, or a tool that failed
                    if let Some(why) = m.content.strip_prefix("Error: Tool call blocked by pre_tool hook:") {
                        s.state = StepState::Denied;
                        if why.contains("user denied") {
                            s.decision = Some(PermissionDecision::Deny);
                        }
                    } else if m.content.trim_start_matches("Error: ").starts_with(TOOL_MISSING) {
                        // the stand-in result jcode gives a call that never finished
                        s.output.clear();
                        s.mark_unfinished();
                    } else if m.content.starts_with("Error: ") && s.kind() != Kind::Run {
                        s.state = StepState::Failed;
                        s.error = Some(first_line(m.content.trim_start_matches("Error: "), 200));
                    }
                    self.items.push(Item::Step(Box::new(s)));
                }
                "system" => {
                    if let Some(text) = compaction_note(&m.content) {
                        self.note(icon::COMPACT, text, theme::FAINT);
                    }
                }
                _ => {}
            }
        }
        drop_retried_plans(&mut self.items);
        self.add_unfinished();
        self.show_plan();
        self.scroll_bottom = true;
    }

    /// Shows the resumed session's tool calls that never finished, after its last message (the
    /// only place they can be: the next message gives them a result).
    fn add_unfinished(&mut self) {
        let project = self.project.clone();
        for t in self.unfinished.clone() {
            if self.items.iter().any(|it| matches!(it, Item::Step(s) if s.call_id == t.id)) {
                continue;
            }
            let mut s = Step::new(t.id, t.name);
            s.input = t.input;
            s.settle_input(project.as_deref());
            s.mark_unfinished();
            self.items.push(Item::Step(Box::new(s)));
        }
    }

    /// Second half of "Rewind last turn": cut before the last message the user sent, put its words
    /// and pictures back in the composer, and reload.
    ///
    /// jcode can't take back a session's first message: its rewind keeps one at least (its own
    /// `/rewind N` starts at 1). So rewinding the first turn starts a new session, as jcode's
    /// `/clear` does, and leaves this one as it was: Resume session still lists it, and Undo rewind
    /// goes back to it.
    fn rewind_with(&mut self, messages: Vec<HistoryMessage>) {
        let Some(sid) = self.session.clone() else { return };
        // (not a row that only labels a tool's picture: see `HistoryMessage::is_prompt`)
        let Some(last_user) = messages.iter().rposition(HistoryMessage::is_prompt) else {
            self.out.push(Out::Toast("Nothing to rewind".into()));
            return;
        };
        let m = &messages[last_user];
        let mut put = Rewinding { words: String::new(), pics: vec![], undo: None };
        if self.input.trim().is_empty() {
            self.input = typed_with_pics(typed_part(&m.content), m.images.len()).to_string();
            put.words = self.input.clone();
        }
        // and the pictures sent with it
        if self.pics.is_empty() {
            self.pics = m.images.iter().map(|(mime, data)| Pic::new(mime.clone(), data.clone())).collect();
            put.pics = self.pics.clone();
        }
        self.focus_input = true;
        // jcode counts only user and assistant messages
        let keep = messages[..last_user].iter().filter(|m| m.role == "user" || m.role == "assistant").count();
        if keep == 0 {
            self.leave_session();
            self.undo = Some(Undo::Resume(sid));
            self.out.push(Out::Toast(FIRST_TURN_REWOUND.into()));
            return;
        }
        put.undo = self.undo.replace(Undo::Rewind);
        self.rewinding = Some(put);
        self.send_cmd(Cmd::Rewind { session_id: sid.clone(), message_index: keep });
        self.get_history(&sid, Hist::Rebuild);
    }

    /// jcode refused the rewind just asked for, saying `why`: the message stays in the session, so
    /// its words and pictures leave the composer again (unless they were changed meanwhile), and
    /// the transcript, which is as it was, isn't reloaded (that would wipe the note).
    fn rewind_refused(&mut self, why: &str) {
        // (from a session left since: nothing to take back)
        let Some(put) = self.rewinding.take() else { return };
        if !put.words.is_empty() && self.input == put.words {
            self.input.clear();
        }
        if !put.pics.is_empty() && self.pics == put.pics {
            self.pics.clear();
        }
        self.undo = put.undo;
        if let Some(h) = self.hist.iter_mut().find(|h| **h == Hist::Rebuild) {
            *h = Hist::Count;
        }
        let why = why.trim().trim_end_matches('.');
        self.note(icon::WARNING, format!("Couldn't rewind: the coding agent said \"{why}\". Nothing was removed."), theme::ERR);
        self.scroll_bottom = true;
    }

    /// One step of the screenshot hook (`LLM_PANEL_PROMPTS`, without the `CODE:` prefix); false
    /// while it's still waiting for something.
    pub fn test_step(&mut self, step: &str, env: &Env) -> bool {
        let (cmd, arg) = step.split_once(':').unwrap_or((step, ""));
        match cmd {
            "SEND" | "STEER" => {
                if !self.can_send(env) || self.pics_on_way > 0 {
                    return false;
                }
                self.input = arg.to_string();
                self.send(env);
            }
            // pictures for the composer, as the paperclip's dialog gives them (or dropped on the window)
            "ATTACH" => self.add_files(arg.split(',').map(PathBuf::from).collect()),
            "DROP" => self.dropped(arg.split(',').map(PathBuf::from).collect()),
            // this many pictures in the composer, none still on its way
            "PICS" => return self.pics_on_way == 0 && self.pics.len() >= arg.parse().unwrap_or(1),
            "UNTIL" => {
                return match arg {
                    "approval" => self.waiting().is_some(),
                    // a question card, or a plan card, is up
                    "question" => self.open_question().is_some_and(|(_, k)| k == QuestionKind::Ask),
                    "planready" => self.open_question().is_some_and(|(_, k)| k == QuestionKind::Plan),
                    // either card, or the turn ended without one
                    "card" => self.open_question().is_some() || (self.server.is_some() && !self.running),
                    "installed" => self.install.is_none() && self.server.is_some(),
                    "cmd" => self.items.iter().any(|it| matches!(it, Item::Step(s) if s.kind() == Kind::Run && s.state == StepState::Running)),
                    "plan" => self.items.iter().any(|it| matches!(it, Item::Step(s) if s.todos.is_some())),
                    "idle" => self.server.is_some() && !self.running && !self.compacting,
                    "rules" => !self.rules.is_empty(),
                    "model" => env.status == Status::Ready,
                    "nomodel" => env.status == Status::Stopped,
                    "norules" => self.rules.is_empty(),
                    "running" => self.running,
                    "ready" => self.server.is_some() || self.down.is_some(),
                    // the review list is up (and no store job runs), or empty
                    "review" => !self.review.rows.is_empty() && self.review_idle() && !self.running,
                    "noreview" => self.review.rows.is_empty() && self.review_idle(),
                    // the project's MCP card is up; the session's MCP tools are known
                    "mcpcard" => self.mcp_ask.is_some(),
                    "mcp" => self.session.as_ref().is_some_and(|s| self.mcp.tools.contains_key(s)),
                    "checked" | "catalog" => self.mcp_page.as_mut().is_none_or(|p| p.test_step("UNTIL", arg)),
                    "termbusy" => self.term.busy(),
                    "termidle" => !self.term.busy(),
                    a => match a.strip_prefix("tools=").and_then(|n| n.parse::<usize>().ok()) {
                        Some(n) => self.items.iter().filter(|it| matches!(it, Item::Step(s) if s.finished())).count() >= n,
                        None => true,
                    },
                };
            }
            "WAIT" => {
                let t0 = *self.test_wait.get_or_insert_with(Instant::now);
                if t0.elapsed() < Duration::from_millis(arg.parse().unwrap_or(1000)) {
                    return false;
                }
                self.test_wait = None;
            }
            // answer the next card; skipped if the turn ends without one
            "ALLOW" | "ALWAYS" | "DENY" => {
                let Some(i) = self.waiting() else { return !self.running };
                let d = match cmd {
                    "ALLOW" => PermissionDecision::Allow,
                    "ALWAYS" => PermissionDecision::AllowAlways,
                    _ => PermissionDecision::Deny,
                };
                self.answer(i, d);
            }
            // answer every card the same way until the turn ends
            "ANSWERALL" => {
                if let Some(i) = self.waiting() {
                    let d = if arg == "always" { PermissionDecision::AllowAlways } else { PermissionDecision::Allow };
                    self.answer(i, d);
                }
                return !self.running && self.waiting().is_none();
            }
            // the question card: ANSWER:2 picks the second option, ANSWER:<words> answers in
            // words; skipped if the turn ends without one
            "ANSWER" => {
                let Some((i, QuestionKind::Ask)) = self.open_question() else { return !self.running };
                match arg.parse::<usize>() {
                    Ok(n) if n >= 1 => self.choose(i, n - 1),
                    _ => self.answer_question(i, arg),
                }
            }
            // the plan card: BUILD (in the mode it shows) or BUILD:turbo, KEEPPLANNING:<what to change>
            "BUILD" | "KEEPPLANNING" => {
                let Some((i, QuestionKind::Plan)) = self.open_question() else { return !self.running };
                if cmd == "KEEPPLANNING" {
                    self.keep_planning(i, arg);
                } else {
                    if !arg.is_empty() {
                        self.build_pick = Some(ApprovalMode::from_key(arg));
                    }
                    self.build(i);
                }
            }
            "BUILDIN" => self.build_pick = Some(ApprovalMode::from_key(arg)),
            // Plan mode on autopilot: each question gets its first option (or "Your call.") and
            // approval cards are refused (in Turbo only risky calls ask). With a mode, each plan is
            // built in it, until the turn ends; without one, until a plan card is up.
            "PLANALL" => {
                match self.open_question() {
                    Some((i, QuestionKind::Ask)) => {
                        let has_options = matches!(self.items.get(i), Some(Item::Step(s)) if s.ask.as_ref().is_some_and(|a| !a.options.is_empty()));
                        if has_options {
                            self.choose(i, 0);
                        } else {
                            self.answer_question(i, "Your call.");
                        }
                    }
                    Some((i, QuestionKind::Plan)) if !arg.is_empty() => {
                        self.build_pick = Some(ApprovalMode::from_key(arg));
                        self.build(i);
                    }
                    _ => {}
                }
                if let Some(i) = self.waiting() {
                    self.answer(i, PermissionDecision::Deny);
                }
                let plan_up = self.open_question().is_some_and(|(_, k)| k == QuestionKind::Plan);
                let ended = !self.running && self.open_question().is_none() && self.waiting().is_none() && self.pending_build.is_none();
                return ended || (arg.is_empty() && plan_up);
            }
            // a screenshot now, and the run goes on (LLM_PANEL_SHOT takes the last one)
            "SHOT" => match &self.shot {
                Some(s) if s.done.load(Ordering::Relaxed) => self.shot = None,
                Some(_) => return false,
                None => {
                    self.shot = Some(Shot { path: arg.to_string(), asked: false, done: Arc::default() });
                    return false;
                }
            },
            "PLANKEY" => self.toggle_plan(),
            // text in the composer, not sent
            "TYPE" => self.input = arg.to_string(),
            "THINK" => {
                let e = match arg {
                    "on" | "" if !self.think.thinks() => Effort::default(),
                    "on" => self.think,
                    "" => Effort::Off,
                    level => Effort::parse(level).unwrap_or(self.think),
                };
                if e != self.think {
                    self.think = e;
                    self.out.push(Out::Think(e));
                }
            }
            "THINKMENU" => effort_ui::open_menu(&self.ctx, "code"),
            "INSTALL" => self.start_install(),
            "PAUSE" => agent::MOCK_PAUSED.store(true, Ordering::Relaxed),
            "PLAY" => agent::MOCK_PAUSED.store(false, Ordering::Relaxed),
            "OPEN" => {
                for (i, it) in self.items.iter_mut().enumerate() {
                    if let Item::Step(s) = it {
                        s.open = match arg {
                            "edits" => s.open || matches!(s.kind(), Kind::Edit | Kind::Write | Kind::Patch),
                            "all" => true,
                            "none" => false,
                            n => s.open || n.parse::<usize>().ok() == Some(i),
                        };
                    }
                }
            }
            "PROJECT" => self.open_project(arg.to_string()),
            "NOPROJECT" => self.close_project(),
            "NEW" => self.new_session(),
            "SESSION" => {
                let list = self.project_sessions();
                if list.is_empty() {
                    return false;
                }
                let n = arg.parse::<usize>().unwrap_or(0).min(list.len() - 1);
                self.resume(list[n].session_id.clone());
            }
            "SCROLL" => {
                // to the n-th tool step (0 = first), or to an item kind: "edit"
                let steps: Vec<usize> = self
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| match it {
                        Item::Step(s) => arg != "edit" || matches!(s.kind(), Kind::Edit | Kind::Write | Kind::Patch),
                        _ => false,
                    })
                    .map(|(i, _)| i)
                    .collect();
                let n = arg.parse::<usize>().unwrap_or(0);
                self.scroll_to_item = steps.get(n.min(steps.len().saturating_sub(1))).copied();
            }
            "COMPACT" => self.compact(),
            // open the session's rules list; REVOKE takes back the first rule (REVOKE:edits, that one)
            "RULES" => self.show_rules = true,
            "REVOKE" => {
                let pick = self.rules.iter().find(|r| arg != "edits" || **r == AlwaysRule::Edits);
                if let Some(r) = pick.cloned() {
                    self.acts.push(A::Revoke(r));
                    self.apply(env);
                }
            }
            "REWIND" => self.rewind(),
            "UNDO" => self.undo_rewind(),
            "STOP" => self.cancel(),
            "MODE" => self.set_approval_mode(ApprovalMode::from_key(arg)),
            // the MCP page and the project's MCP card
            "MCP" => self.open_mcp(),
            "MCPCLOSE" => {
                self.mcp_page = None;
                self.refresh_mcp();
            }
            "MCPALLOW" | "MCPDENY" => self.answer_mcp(cmd == "MCPALLOW"),
            c if c.starts_with("MCP") => {
                if self.mcp_page.is_none() {
                    self.open_mcp();
                }
                return self.mcp_page.as_mut().is_none_or(|p| p.test_step(c, arg));
            }
            "MODEMENU" => self.show_mode_menu = true,
            "MENU" => self.show_menu = true,
            // the terminal: TERM shows or hides it, TERMTYPE types (\n is Enter), TERMRUN runs the
            // saved Run command, TERMASKRUN opens the Run command field
            "TERM" => self.toggle_terminal(),
            "TERMTYPE" => self.term.send_text(&arg.replace("\\n", "\n")),
            "TERMRUN" => return self.term.run(),
            "TERMASKRUN" => self.term.ask_run_command(),
            "REJECTASK" => self.review.confirm_reject = Some(arg.to_string()),
            // review rows by file (ACCEPT:src/a.py), or all of them as the buttons do (Reject all
            // leaves files that may hold the user's changes from the terminal)
            "ACCEPT" | "REJECT" | "ACCEPTALL" | "REJECTALL" => {
                let files: Vec<String> = self
                    .review
                    .rows
                    .iter()
                    .filter(|r| match cmd {
                        "ACCEPTALL" => true,
                        "REJECTALL" => r.change.can_reject && !r.yours,
                        _ => r.change.path == arg,
                    })
                    .map(|r| r.change.path.clone())
                    .collect();
                if files.is_empty() {
                    return self.review_idle();
                }
                self.acts.push(if cmd.starts_with("ACCEPT") { A::Accept(files) } else { A::Reject(files) });
                self.apply(env);
            }
            "REVIEWOPEN" => {
                for r in &mut self.review.rows {
                    r.open = arg.is_empty() || r.change.path == arg;
                }
            }
            _ => {}
        }
        true
    }

    /// No store job is running or waiting.
    fn review_idle(&self) -> bool {
        self.review.running.is_none() && self.review.jobs.is_empty()
    }

    /// Y / A / N answer an approval, digits a question (its options), Y / N a plan (and 1 to 3 pick
    /// the mode it's built in); Esc stops. Only while nothing has keyboard focus. Shift+Tab turns
    /// Plan mode on and off wherever the keyboard is, but in the terminal.
    pub fn keys(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.shot.as_mut().filter(|s| !s.asked) {
            s.asked = true;
            let (path, done, ctx2) = (s.path.clone(), s.done.clone(), ctx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size;
                let buf: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                if let Some(im) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                    let _ = im.save(&path);
                }
                done.store(true, Ordering::Relaxed);
                ctx2.request_repaint();
            })));
        }
        let popup = egui::Popup::is_any_open(ctx);
        if !popup && !self.terminal_has_focus() && self.plan_key_ok() && ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
            // (the key would also move the keyboard focus)
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            self.toggle_plan();
        }
        if ctx.egui_wants_keyboard_input() || popup || self.terminal_has_focus() {
            return;
        }
        if self.waiting().is_some() {
            let pressed = ctx.input(|i| {
                if i.modifiers.any() {
                    None
                } else if i.key_pressed(Key::Y) {
                    Some(PermissionDecision::Allow)
                } else if i.key_pressed(Key::A) {
                    Some(PermissionDecision::AllowAlways)
                } else if i.key_pressed(Key::N) {
                    Some(PermissionDecision::Deny)
                } else {
                    None
                }
            });
            if let (Some(d), Some(i)) = (pressed, self.waiting()) {
                self.answer(i, d);
            }
            return;
        }
        let Some((i, kind)) = self.open_question() else { return };
        const DIGITS: [Key; 9] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        let (digit, yes, no) = ctx.input(|i| {
            if i.modifiers.any() {
                (None, false, false)
            } else {
                (DIGITS.iter().position(|k| i.key_pressed(*k)), i.key_pressed(Key::Y), i.key_pressed(Key::N))
            }
        });
        match kind {
            QuestionKind::Ask => {
                if let Some(n) = digit {
                    self.choose(i, n);
                }
            }
            QuestionKind::Plan => {
                if let Some(m) = digit.and_then(|n| ApprovalMode::BUILD.get(n)) {
                    self.build_pick = Some(*m);
                }
                if yes {
                    self.build(i);
                } else if no {
                    self.keep_planning(i, "");
                }
            }
        }
    }
}

// ======================================================================= diffs

fn resolve(project: Option<&str>, file: &str) -> PathBuf {
    let p = Path::new(file);
    match project {
        Some(dir) if p.is_relative() => Path::new(dir).join(p),
        _ => p.to_path_buf(),
    }
}

/// The files an edit, write or patch call names, relative to the project (as the review list
/// shows them). Files outside the project are left out.
fn files_named(s: &Step, project: &str) -> Vec<String> {
    let named: Vec<&str> = match s.kind() {
        Kind::Edit | Kind::Write => s.input["file_path"].as_str().or_else(|| s.input["path"].as_str()).into_iter().collect(),
        Kind::Patch => s.input["patch_text"]
            .as_str()
            .or_else(|| s.input["patch"].as_str())
            .unwrap_or("")
            .lines()
            .filter_map(|l| ["*** Update File: ", "*** Add File: ", "*** Delete File: ", "*** Move to: ", "+++ b/", "--- a/"].iter().find_map(|p| l.strip_prefix(p)))
            .map(str::trim)
            .collect(),
        _ => vec![],
    };
    named.into_iter().filter_map(|f| project_relative(project, f)).collect()
}

/// `file` (absolute, or relative to the project) relative to the project, `/`-separated; `None`
/// when it is outside.
fn project_relative(project: &str, file: &str) -> Option<String> {
    let full = resolve(Some(project), file);
    let rel = full.strip_prefix(project).ok()?;
    let mut parts: Vec<&str> = vec![];
    for c in rel.components() {
        match c {
            std::path::Component::Normal(x) => parts.push(x.to_str()?),
            std::path::Component::ParentDir => {
                parts.pop()?;
            }
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > DIFF_FILE_CAP {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn edit_ops(input: &Value) -> Vec<(String, String, bool)> {
    let one = |e: &Value| Some((e["old_string"].as_str()?.to_string(), e["new_string"].as_str()?.to_string(), e["replace_all"].as_bool().unwrap_or(false)));
    match input["edits"].as_array() {
        Some(list) => list.iter().filter_map(one).collect(),
        None => one(input).into_iter().collect(),
    }
}

/// The change a tool call makes, if it's an edit: against the file on disk when the edit applies
/// to it, otherwise from the edit's own text.
fn diff_for(name: &str, input: &Value, project: Option<&str>) -> Option<Diff> {
    match kind_of(name) {
        Kind::Edit => {
            let ops = edit_ops(input);
            if ops.is_empty() {
                return None;
            }
            let path = resolve(project, input["file_path"].as_str().or_else(|| input["path"].as_str())?);
            if let Some(cur) = read_small(&path) {
                let mut next = cur.clone();
                let applies = ops.iter().all(|(old, new, all)| {
                    if old.is_empty() || !next.contains(old.as_str()) {
                        return false;
                    }
                    next = if *all { next.replace(old.as_str(), new) } else { next.replacen(old.as_str(), new, 1) };
                    true
                });
                if applies {
                    return Some(unified(&cur, &next, true));
                }
                // already made (the tool ran before the file was read): undo it to get the old text
                let mut before = cur.clone();
                let undone = ops.iter().rev().all(|(old, new, all)| {
                    if new.is_empty() || !before.contains(new.as_str()) {
                        return false;
                    }
                    before = if *all { before.replace(new.as_str(), old) } else { before.replacen(new.as_str(), old, 1) };
                    true
                });
                if undone {
                    return Some(unified(&before, &cur, true));
                }
            }
            let mut d = Diff { lines: vec![], added: 0, removed: 0, created: false, exact: false };
            for (old, new, _) in &ops {
                let part = unified(old, new, false);
                d.added += part.added;
                d.removed += part.removed;
                d.lines.extend(part.lines);
            }
            Some(d)
        }
        Kind::Write => {
            let content = input["content"].as_str()?;
            let path = resolve(project, input["file_path"].as_str().or_else(|| input["path"].as_str())?);
            let (cur, created) = match read_small(&path) {
                Some(c) => (c, false),
                None => (String::new(), !path.exists()),
            };
            let mut d = unified(&cur, content, true);
            d.created = created;
            Some(d)
        }
        Kind::Patch => {
            let text = input["patch_text"].as_str().or_else(|| input["patch"].as_str()).or_else(|| input["input"].as_str())?;
            Some(patch_diff(text))
        }
        _ => None,
    }
}

/// Unified diff with three lines of context.
fn unified(old: &str, new: &str, exact: bool) -> Diff {
    let diff = similar::TextDiff::configure().timeout(Duration::from_millis(150)).diff_lines(old, new);
    let mut d = Diff { lines: vec![], added: 0, removed: 0, created: false, exact };
    for group in diff.grouped_ops(3) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else { continue };
        let (o0, o1) = (first.old_range().start, last.old_range().end);
        let (n0, n1) = (first.new_range().start, last.new_range().end);
        if exact {
            d.lines.push(DLine { kind: DKind::Hunk, old: None, new: None, text: format!("@@ -{},{} +{},{} @@", o0 + 1, o1 - o0, n0 + 1, n1 - n0) });
        } else if !d.lines.is_empty() {
            d.lines.push(DLine { kind: DKind::Hunk, old: None, new: None, text: "⋯".into() });
        }
        for op in &group {
            for ch in diff.iter_changes(op) {
                let text = ch.value().trim_end_matches(['\n', '\r']).replace('\t', "    ");
                let (kind, old, new) = match ch.tag() {
                    similar::ChangeTag::Equal => (DKind::Ctx, ch.old_index(), ch.new_index()),
                    similar::ChangeTag::Delete => {
                        d.removed += 1;
                        (DKind::Del, ch.old_index(), None)
                    }
                    similar::ChangeTag::Insert => {
                        d.added += 1;
                        (DKind::Add, None, ch.new_index())
                    }
                };
                d.lines.push(DLine { kind, old: old.map(|n| n as u32 + 1), new: new.map(|n| n as u32 + 1), text });
            }
        }
    }
    d
}

/// A patch's own lines, coloured by their first character.
fn patch_diff(text: &str) -> Diff {
    let mut d = Diff { lines: vec![], added: 0, removed: 0, created: false, exact: false };
    for line in text.lines() {
        let (kind, body) = if line.starts_with("***") || line.starts_with("@@") || line.starts_with("diff ") || line.starts_with("+++") || line.starts_with("---") {
            (DKind::Hunk, line)
        } else if let Some(r) = line.strip_prefix('+') {
            d.added += 1;
            (DKind::Add, r)
        } else if let Some(r) = line.strip_prefix('-') {
            d.removed += 1;
            (DKind::Del, r)
        } else {
            (DKind::Ctx, line.strip_prefix(' ').unwrap_or(line))
        };
        d.lines.push(DLine { kind, old: None, new: None, text: body.replace('\t', "    ") });
    }
    d
}

// ======================================================================= text helpers

/// Tool output made displayable: no ANSI colour codes, carriage-return progress lines reduced
/// to their last state, tabs expanded.
fn clean_output(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                // CSI: ESC [ params final-byte; anything else: drop ESC and the next char
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for c2 in chars.by_ref() {
                        if ('@'..='~').contains(&c2) {
                            break;
                        }
                    }
                } else {
                    chars.next();
                }
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    continue;
                }
                // overwrite the current line
                let start = out.rfind('\n').map(|i| i + 1).unwrap_or(0);
                out.truncate(start);
            }
            '\t' => out.push_str("    "),
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

pub use crate::store::tilde;

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// A path as shown in a step: relative to the project when inside it.
fn shown_path(p: &str, project: Option<&str>) -> String {
    if let Some(dir) = project {
        if let Some(rest) = p.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) {
            return rest.to_string();
        }
    }
    tilde(p)
}

fn same_dir(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

fn base_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string())
}

/// How long ago, short: `now`, `5m`, `3h`, `2d`, then the date.
fn ago(ms: Option<i64>) -> String {
    let Some(ms) = ms else { return String::new() };
    let secs = (chrono::Utc::now().timestamp_millis() - ms).max(0) / 1000;
    match secs {
        0..60 => "now".into(),
        60..3600 => format!("{}m", secs / 60),
        3600..86_400 => format!("{}h", secs / 3600),
        86_400..604_800 => format!("{}d", secs / 86_400),
        _ => chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local).format("%b %-d").to_string()).unwrap_or_default(),
    }
}

fn secs_label(s: f64) -> String {
    if s < 60.0 { format!("{s:.1}s") } else { format!("{}m {:02}s", (s / 60.0) as u64, (s % 60.0) as u64) }
}

/// How many matches a search found: jcode's agentgrep says so in its header ("matches: 3 in 2
/// files"); other search tools list one per line.
fn search_count(output: &str) -> usize {
    output
        .lines()
        .find_map(|l| l.strip_prefix("matches: ").and_then(|r| r.split_whitespace().next()).and_then(|n| n.parse().ok()))
        .unwrap_or_else(|| output.lines().filter(|l| !l.trim().is_empty()).count())
}

/// jcode answers a refused Compact with a markdown status report; this keeps only its reason, in
/// plain words.
fn compact_refusal(message: &str) -> Option<String> {
    let reason = message.split("Cannot compact:").nth(1)?.trim_start_matches('*').trim();
    let reason = reason.lines().next().unwrap_or_default().replace("**", "");
    if let Some(pct) = reason.strip_prefix("Context usage too low (").and_then(|r| r.split(')').next()) {
        return Some(format!("Nothing to compact yet: the session uses only {pct} of the context."));
    }
    Some(reason.trim().to_string())
}

/// The text jcode gives a tool call that never finished, once the session goes on.
const TOOL_MISSING: &str = "Tool output missing (session interrupted";
/// jcode's result for a command that printed nothing (also for one it was told to stop).
const NO_OUTPUT: &str = "Command completed successfully (no output)";

/// jcode's note at the top of a compacted session's history, which changes with each compaction.
fn compaction_mark(messages: &[HistoryMessage]) -> Option<String> {
    messages.iter().find(|m| m.role == "system" && m.content.starts_with("Earlier conversation compacted")).map(|m| m.content.clone())
}

/// What the transcript says for jcode's compaction note (`None` for its other system rows).
fn compaction_note(content: &str) -> Option<String> {
    let rest = content.strip_prefix("Earlier conversation compacted")?;
    // "- 12 older historical messages hidden. …" / "- 12 historical messages hidden from the UI. …"
    let hidden = rest
        .split(" historical messages hidden")
        .next()
        .filter(|_| rest.contains(" historical messages hidden"))
        .and_then(|head| head.split_whitespace().filter_map(|w| w.parse::<usize>().ok()).last());
    Some(match hidden {
        Some(n) => format!("Older messages were compacted to make room; {n} of them aren't shown."),
        None => "Older messages were compacted to make room.".to_string(),
    })
}

/// Hides plan updates that failed when a later one in the same turn worked (jcode retries them;
/// the failure is noise once it's fixed). Returns how many were hidden.
fn drop_retried_plans(items: &mut Vec<Item>) -> usize {
    let mut drop = vec![false; items.len()];
    let mut later_ok = false;
    for (i, it) in items.iter().enumerate().rev() {
        match it {
            Item::User { .. } => later_ok = false,
            Item::Step(s) if s.kind() == Kind::Todo => {
                if s.state == StepState::Done {
                    later_ok = true;
                } else if s.state == StepState::Failed && later_ok {
                    drop[i] = true;
                }
            }
            _ => {}
        }
    }
    let n = drop.iter().filter(|d| **d).count();
    let mut i = 0;
    items.retain(|_| {
        i += 1;
        !drop[i - 1]
    });
    n
}

/// What makes two failed calls the same for the loop guard: the tool and its error, and for a
/// command the command too (different commands often fail with the same "exited with code 1").
fn failure_key(s: &Step) -> String {
    let command = if s.kind() == Kind::Run { s.input["command"].as_str().unwrap_or("") } else { "" };
    format!("{}\u{0}{}\u{0}{command}", s.name, s.error.as_deref().unwrap_or(""))
}

/// The failed call, as the loop guard's note names it.
fn failed_what(s: &Step) -> String {
    match s.kind() {
        Kind::Todo => "the plan update".into(),
        Kind::Run => "the command".into(),
        Kind::Edit | Kind::Write | Kind::Patch => "the edit".into(),
        _ => format!("the {} call", s.name),
    }
}

/// Of the last `n` calls this turn that failed and are `same`, keeps only the last: the rest were
/// tries at the same thing. Returns how many went.
fn drop_failed(items: &mut Vec<Item>, same: impl Fn(&Step) -> bool, n: usize) -> usize {
    let start = items.iter().rposition(|it| matches!(it, Item::User { .. })).map_or(0, |i| i + 1);
    let same: Vec<usize> = (start..items.len()).filter(|&i| matches!(&items[i], Item::Step(s) if s.state == StepState::Failed && same(s))).collect();
    let Some((_, earlier)) = same[same.len().saturating_sub(n)..].split_last() else { return 0 };
    let n = earlier.len();
    let mut i = 0;
    items.retain(|_| {
        i += 1;
        !earlier.contains(&(i - 1))
    });
    n
}

fn first_line(s: &str, max: usize) -> String {
    let line = s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if line.chars().count() > max { format!("{}…", line.chars().take(max - 1).collect::<String>()) } else { line.to_string() }
}

/// The row text of a step: icon, verb, target and trailing details.
fn step_label(s: &Step, project: Option<&str>) -> (&'static str, String, String) {
    let st = s.state;
    let pick = |prep: &str, ask: &str, done: &str, fail: &str, denied: &str| -> String {
        match st {
            StepState::Preparing | StepState::Running => prep,
            // stopped while it ran, or before it started
            StepState::Stopped if s.t0.is_some() => done,
            StepState::Stopped => denied,
            StepState::Waiting => ask,
            StepState::Done => done,
            StepState::Failed => fail,
            StepState::Denied => denied,
        }
        .to_string()
    };
    let path = || {
        let p = s.input["file_path"].as_str().or_else(|| s.input["path"].as_str()).unwrap_or("");
        shown_path(p, project)
    };
    let str_arg = |keys: &[&str]| keys.iter().find_map(|k| s.input[*k].as_str()).map(|v| first_line(v, 120)).unwrap_or_default();
    match s.kind() {
        Kind::Read => (icon::FILE, pick("Reading", "Read", "Read", "Couldn't read", "Didn't read"), path()),
        Kind::Edit => (icon::EDIT, pick("Editing", "Edit", "Edited", "Edit failed", "Didn't edit"), path()),
        Kind::Write => {
            let created = s.diff.as_ref().is_some_and(|d| d.created);
            let done = if created { "Created" } else { "Wrote" };
            (ic::WRITE, pick("Writing", if created { "Create" } else { "Write" }, done, "Write failed", "Didn't write"), path())
        }
        Kind::Patch => {
            let files: Vec<String> = s.input["patch_text"]
                .as_str()
                .unwrap_or("")
                .lines()
                .filter_map(|l| l.strip_prefix("*** Update File: ").or_else(|| l.strip_prefix("*** Add File: ")).or_else(|| l.strip_prefix("+++ b/")))
                .map(|f| shown_path(f.trim(), project))
                .collect();
            let target = match files.len() {
                0 => String::new(),
                1 => files[0].clone(),
                n => format!("{} and {} more", files[0], n - 1),
            };
            (ic::PATCH, pick("Patching", "Patch", "Patched", "Patch failed", "Didn't patch"), target)
        }
        Kind::Run => (icon::TERMINAL, pick("Running", "Run", "Ran", "Ran", "Didn't run"), str_arg(&["command", "cmd"])),
        Kind::Search => {
            let q = str_arg(&["query", "pattern", "glob", "path"]);
            (icon::SEARCH, pick("Searching for", "Search for", "Searched for", "Search failed:", "Didn't search for"), q)
        }
        Kind::Todo => (ic::TODO, pick("Updating the plan", "Update the plan", "Updated the plan", "Plan update failed", "Didn't update the plan"), String::new()),
        Kind::Web => {
            let target = str_arg(&["url", "query"]);
            let verb = if s.name == "websearch" { pick("Searching the web for", "Search the web for", "Searched the web for", "Web search failed:", "Didn't search") } else { pick("Fetching", "Fetch", "Fetched", "Couldn't fetch", "Didn't fetch") };
            (ic::WEB, verb, target)
        }
        Kind::Mcp if panel_tool(s) == Some(plan::SHOT_TOOL) => {
            let delay = call_args(s)["delay_seconds"].as_f64().unwrap_or(0.0).clamp(0.0, 60.0);
            let asking = || "your desktop may ask you to allow it".to_string();
            let note = match crate::shot::phase(&s.call_id).filter(|_| s.state == StepState::Running) {
                Some(Phase::Asking) => asking(),
                Some(Phase::Waiting(until)) => format!("in {:.0} s", until.saturating_duration_since(Instant::now()).as_secs_f64().ceil().max(1.0)),
                // still going after a while: the desktop is asking the user (GNOME, KDE)
                Some(Phase::Taking(since)) if since.elapsed() > Duration::from_secs(2) => asking(),
                Some(Phase::Taking(_)) => String::new(),
                None if delay >= 1.0 && matches!(s.state, StepState::Preparing | StepState::Waiting | StepState::Running) => format!("in {delay:.0} s"),
                None => String::new(),
            };
            (ic::CAMERA, pick("Taking a screenshot", "Take a screenshot", "Took a screenshot", "Screenshot failed", "Didn't take a screenshot"), note)
        }
        Kind::Mcp => {
            let action = if s.name == "mcp" { s.input["action"].as_str().unwrap_or_default() } else { s.name.trim_start_matches("mcp_") };
            let called = crate::mcp::split_tool(&s.name).or_else(|| {
                let (server, tool) = (s.input["server"].as_str()?, s.input["tool"].as_str()?);
                (action == "call").then(|| (mcp::call_tool(server, tool).to_string(), server.to_string()))
            });
            match called {
                Some((tool, server)) => (ic::PLUG, pick("Using", "Use", "Used", "Failed:", "Didn't use"), format!("{tool}  ·  {server}")),
                None if action == "search" || action == "list" => {
                    let q = str_arg(&["query"]);
                    (ic::PLUG, pick("Looking up MCP tools", "Look up MCP tools", "Looked up MCP tools", "MCP lookup failed", "Didn't look up MCP tools"), q)
                }
                None => (ic::PLUG, format!("MCP {action}"), str_arg(&["server"])),
            }
        }
        Kind::Other => {
            let target = s.input.as_object().and_then(|m| m.values().find_map(|v| v.as_str().map(|x| first_line(x, 80)))).unwrap_or_default();
            (ic::TOOL, s.name.clone(), target)
        }
    }
}

// ======================================================================= drawing helpers

fn column(ui: &Ui) -> (f32, f32) {
    let avail = ui.available_width();
    let w = (avail - 48.0).min(COLUMN);
    (w, ((avail - w) / 2.0).max(0.0))
}

/// A button for the approval card: `label` with its key on the right. `primary` uses the accent.
fn choice_btn(ui: &mut Ui, label: &str, key: &str, primary: bool, size: f32) -> egui::Response {
    let font = if primary { theme::semibold(size) } else { FontId::proportional(size) };
    let g = ui.painter().layout_no_wrap(label.to_string(), font, theme::STRONG);
    let kg = ui.painter().layout_no_wrap(key.to_string(), FontId::monospace(size - 2.0), theme::FAINT);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + kg.size().x + 34.0, 32.0), Sense::click());
    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let tint = theme::LILAC;
    let (fill, line) = if primary {
        let f = if down { 0.14 } else if hot { 0.28 } else { 0.18 };
        let l = if hot { 0.78 } else { 0.58 };
        (theme::mix(theme::SURFACE, tint, f), theme::mix(theme::BORDER_STRONG, tint, l))
    } else {
        (if hot { theme::HOVER } else { theme::RAISED }, theme::BORDER_STRONG)
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(theme::R), fill);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
    let y = rect.center().y;
    p.galley(egui::pos2(rect.left() + 14.0, y - g.size().y / 2.0), g.clone(), theme::STRONG);
    p.galley(egui::pos2(rect.right() - 12.0 - kg.size().x, y - kg.size().y / 2.0), kg, theme::FAINT);
    resp
}

/// A dark monospace block of `lines`, at most `limit` of them unless `all`. `tail` keeps the last
/// lines instead of the first. Returns true when "show more / fewer" was clicked.
fn mono_block(ui: &mut Ui, id: Id, text: &str, limit: usize, all: bool, tail: bool, size: f32, dropped: usize) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let n = lines.len();
    let mut toggled = false;
    let shown: &[&str] = if all || n <= limit {
        &lines
    } else if tail {
        &lines[n - limit..]
    } else {
        &lines[..limit]
    };
    let hidden = n - shown.len();
    Frame::new()
        .fill(theme::CODE)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::R_BOX))
        .inner_margin(Margin { left: 12, right: 12, top: 8, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            let more = |ui: &mut Ui, label: String| -> bool {
                let r = ui.add(Label::new(RichText::new(label).size(size - 1.0).color(theme::FAINT)).sense(Sense::click()).selectable(false));
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    ui.painter().line_segment([r.rect.left_bottom(), r.rect.right_bottom()], Stroke::new(1.0, theme::FAINT));
                }
                r.clicked()
            };
            if hidden > 0 && tail && more(ui, format!("{} {hidden} earlier line{}", icon::UP, if hidden == 1 { "" } else { "s" })) {
                toggled = true;
            }
            if dropped > 0 && all {
                ui.label(RichText::new(format!("… {} of output not kept …", fmt_bytes(dropped))).size(size - 1.0).color(theme::FAINT));
            }
            let body = if shown.is_empty() { String::new() } else { shown.join("\n") };
            egui::ScrollArea::horizontal().id_salt(id.with("h")).show(ui, |ui| {
                let job = egui::text::LayoutJob::simple(body, FontId::monospace(size), theme::TEXT, f32::INFINITY);
                ui.add(Label::new(job).selectable(true).wrap_mode(egui::TextWrapMode::Extend));
            });
            if hidden > 0 && !tail && more(ui, format!("{} {hidden} more line{}", icon::DOWN, if hidden == 1 { "" } else { "s" })) {
                toggled = true;
            }
            if all && n > limit && more(ui, format!("{} Show less", icon::UP)) {
                toggled = true;
            }
        });
    toggled
}

fn fmt_bytes(n: usize) -> String {
    if n >= 1 << 20 { format!("{:.1} MB", n as f64 / (1 << 20) as f64) } else { format!("{} KB", n.div_ceil(1024)) }
}

/// Red/green unified diff. Returns true when "show more / fewer" was clicked.
fn diff_block(ui: &mut Ui, d: &Diff, limit: usize, all: bool, size: f32) -> bool {
    let font = FontId::monospace(size);
    let line_h = (size * 1.5).round();
    let n = d.lines.len();
    let shown = if all { n } else { n.min(limit) };
    let max_no = d.lines.iter().filter_map(|l| l.old.max(l.new)).max().unwrap_or(0);
    let digits = max_no.to_string().len().max(2);
    let char_w = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0'));
    let gutter = if d.exact { (digits as f32) * char_w * 2.0 + 20.0 } else { 0.0 };
    let mut toggled = false;
    Frame::new().fill(theme::CODE).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(theme::R_BOX)).inner_margin(Margin::symmetric(0, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        for l in &d.lines[..shown] {
            let (rect, _) = ui.allocate_exact_size(vec2(w, line_h), Sense::hover());
            let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let (bg, sign, fg, sign_col) = match l.kind {
                DKind::Add => (Some(theme::mix(theme::CODE, theme::OK, 0.13)), "+", theme::mix(theme::TEXT, theme::OK, 0.25), theme::OK),
                DKind::Del => (Some(theme::mix(theme::CODE, theme::ERR, 0.13)), "−", theme::mix(theme::TEXT, theme::ERR, 0.25), theme::ERR),
                DKind::Hunk => (Some(theme::mix(theme::CODE, theme::SURFACE, 0.55)), "", theme::FAINT, theme::FAINT),
                DKind::Ctx => (None, "", theme::MUTED, theme::FAINT),
            };
            if let Some(bg) = bg {
                p.rect_filled(rect, 0.0, bg);
            }
            let y = rect.center().y;
            let mut x = rect.left() + 10.0;
            if d.exact && l.kind != DKind::Hunk {
                let num = |v: Option<u32>| v.map(|n| n.to_string()).unwrap_or_default();
                let col_w = digits as f32 * char_w;
                p.text(egui::pos2(x + col_w, y), Align2::RIGHT_CENTER, num(l.old), font.clone(), theme::FAINT);
                p.text(egui::pos2(x + col_w * 2.0 + 8.0, y), Align2::RIGHT_CENTER, num(l.new), font.clone(), theme::FAINT);
            }
            x += gutter;
            if l.kind == DKind::Hunk {
                p.text(egui::pos2(rect.left() + 10.0, y), Align2::LEFT_CENTER, &l.text, font.clone(), fg);
                continue;
            }
            p.text(egui::pos2(x, y), Align2::LEFT_CENTER, sign, font.clone(), sign_col);
            p.text(egui::pos2(x + char_w * 2.0, y), Align2::LEFT_CENTER, &l.text, font.clone(), fg);
        }
        if n > limit {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let label = if all { format!("{} Show less", icon::UP) } else { format!("{} {} more line{}", icon::DOWN, n - shown, if n - shown == 1 { "" } else { "s" }) };
                let r = ui.add(Label::new(RichText::new(label).size(size - 1.0).color(theme::FAINT)).sense(Sense::click()).selectable(false));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    toggled = true;
                }
            });
            ui.add_space(2.0);
        }
    });
    toggled
}

/// `+12 −3` in green and red.
fn counts(ui: &mut Ui, d: &Diff, size: f32) {
    if d.removed > 0 {
        ui.add(Label::new(RichText::new(format!("−{}", d.removed)).font(FontId::monospace(size)).color(theme::ERR)).selectable(false));
    }
    if d.added > 0 {
        ui.add(Label::new(RichText::new(format!("+{}", d.added)).font(FontId::monospace(size)).color(theme::OK)).selectable(false));
    }
}

// ======================================================================= drawing

impl CodeScreen {
    // ------------------------------------------------------------ sidebar
    /// The sidebar below the Chat / Code switch: project picker and this project's sessions.
    pub fn sidebar(&mut self, ui: &mut Ui, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        // project picker
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
        let hot = resp.hovered();
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(theme::R), if hot { theme::SURFACE } else { theme::BG });
        p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, if hot { theme::BORDER_STRONG } else { theme::BORDER }), StrokeKind::Inside);
        p.text(rect.left_center() + vec2(18.0, 0.0), Align2::CENTER_CENTER, icon::FOLDER, FontId::proportional(15.0), theme::MUTED);
        let tw = rect.width() - 34.0 - 30.0;
        match &self.project {
            Some(dir) => {
                let name = theme::elided(ui, &base_name(dir), theme::semibold(ui_sz), theme::STRONG, tw);
                let path = theme::elided(ui, &tilde(Path::new(dir).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default().as_str()), FontId::proportional(small), theme::FAINT, tw);
                let top = rect.center().y - (name.size().y + path.size().y) / 2.0;
                ui.painter().galley(egui::pos2(rect.left() + 34.0, top), name, theme::STRONG);
                ui.painter().galley(egui::pos2(rect.left() + 34.0, top + 18.0), path, theme::FAINT);
            }
            None => {
                ui.painter().text(rect.left_center() + vec2(34.0, 0.0), Align2::LEFT_CENTER, "Choose a project", FontId::proportional(ui_sz), theme::MUTED);
            }
        }
        ui.painter().text(rect.right_center() - vec2(16.0, 0.0), Align2::CENTER_CENTER, icon::DOWN, FontId::proportional(11.0), theme::FAINT);
        let resp = resp.on_hover_text("Switch project");
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(rect.width() - 8.0);
            for dir in self.projects.clone() {
                let cur = self.project.as_deref() == Some(dir.as_str());
                let label = format!("{}  {}", if cur { icon::CHECK } else { "    " }, tilde(&dir));
                if ui.button(label).clicked() {
                    self.acts.push(A::OpenProject(dir));
                }
            }
            if !self.projects.is_empty() {
                ui.separator();
            }
            if ui.button(format!("{}  Open folder…", ic::FOLDER_PLUS)).clicked() {
                self.acts.push(A::OpenFolder);
            }
            if self.project.is_some() && ui.button(format!("{}  Close project", icon::CLOSE)).clicked() {
                self.acts.push(A::CloseProject);
            }
        });
        if resp.clicked() && self.projects.is_empty() {
            self.acts.push(A::OpenFolder);
        }
        ui.add_space(12.0);
        if self.project.is_none() {
            self.apply(env);
            return;
        }
        // sessions
        ui.horizontal(|ui| {
            ui.set_height(24.0);
            ui.add_space(8.0);
            ui.add(Label::new(RichText::new("Sessions").size(small).color(theme::FAINT)).selectable(false));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_btn(ui, icon::PLUS, 24.0).on_hover_text("New session (Ctrl+N)").clicked() {
                    self.acts.push(A::NewSession);
                }
            });
        });
        ui.add_space(2.0);
        let list = self.project_sessions();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let fresh = self.session.is_none();
            if fresh {
                self.session_row(ui, None, "New session", "", true, false, ui_sz, small);
            }
            for s in &list {
                let cur = self.session.as_deref() == Some(s.session_id.as_str());
                let title = s.title.clone().unwrap_or_else(|| "Untitled session".into());
                let running = cur && self.running;
                self.session_row(ui, Some(&s.session_id), &title, &ago(s.updated_at_ms), cur, running, ui_sz, small);
            }
            if list.is_empty() && !fresh {
                ui.add_space(4.0);
            }
        });
        self.apply(env);
    }

    #[allow(clippy::too_many_arguments)]
    fn session_row(&mut self, ui: &mut Ui, id: Option<&str>, title: &str, when: &str, selected: bool, running: bool, ui_sz: f32, small: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let hovered = ui.rect_contains_pointer(rect);
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, CornerRadius::same(theme::R), theme::SURFACE);
            let bar = egui::Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(2.5, rect.height() - 16.0));
            p.rect_filled(bar, CornerRadius::same(2), theme::LILAC);
        } else if hovered {
            p.rect_filled(rect, CornerRadius::same(theme::R), theme::mix(theme::SIDE, theme::SURFACE, 0.6));
        }
        let right = if running || !when.is_empty() { 40.0 } else { 0.0 };
        let col = if selected { theme::STRONG } else { theme::TEXT };
        let g = theme::elided(ui, title, FontId::proportional(ui_sz), col, rect.width() - 20.0 - right);
        ui.painter().galley(egui::pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0), g, col);
        if running {
            ui.painter().circle_filled(rect.right_center() - vec2(14.0, 0.0), 3.0, theme::accent());
        } else if !when.is_empty() {
            ui.painter().text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, when, FontId::proportional(small), theme::FAINT);
        }
        if resp.clicked() {
            if let Some(id) = id {
                self.acts.push(A::Resume(id.to_string()));
            }
        }
    }

    // ------------------------------------------------------------ top bar
    pub fn top_bar(&mut self, ui: &mut Ui, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if !env.sidebar_open {
                if theme::icon_btn(ui, icon::SIDEBAR, 32.0).on_hover_text("Show sidebar (Ctrl+B)").clicked() {
                    self.out.push(Out::ShowSidebar);
                }
                ui.add_space(4.0);
            }
            let right_w = 330.0;
            let room = (ui.available_width() - right_w).max(60.0);
            match self.project.clone() {
                Some(dir) => {
                    let name = base_name(&dir);
                    let parent = Path::new(&dir).parent().map(|d| format!("{}/", tilde(&d.to_string_lossy()))).unwrap_or_default();
                    let ng = ui.painter().layout_no_wrap(name.clone(), theme::semibold(ui_sz), theme::STRONG);
                    let pg = theme::elided(ui, &parent, FontId::proportional(ui_sz), theme::FAINT, (room - ng.size().x - 8.0).max(20.0));
                    let (r, resp) = ui.allocate_exact_size(vec2(pg.size().x + ng.size().x, 24.0), Sense::hover());
                    ui.painter().galley(egui::pos2(r.left(), r.center().y - pg.size().y / 2.0), pg.clone(), theme::FAINT);
                    ui.painter().galley(egui::pos2(r.left() + pg.size().x, r.center().y - ng.size().y / 2.0), ng, theme::STRONG);
                    resp.on_hover_text(&dir);
                }
                None => {
                    ui.add(Label::new(RichText::new("Code").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = theme::icon_btn(ui, icon::MORE, 32.0).on_hover_text("Session");
                let has_session = self.session.is_some();
                let has_turns = self.items.iter().any(|it| matches!(it, Item::User { .. }));
                let idle = !self.running && !self.compacting;
                let sessions = self.project_sessions();
                let mut menu = egui::Popup::menu(&more);
                if std::mem::take(&mut self.show_menu) {
                    menu = menu.open_memory(egui::SetOpenCommand::Bool(true));
                }
                menu.show(|ui| {
                    ui.set_min_width(220.0);
                    if ui.add_enabled(self.project.is_some(), egui::Button::new(format!("{}  New session  (Ctrl+N)", icon::PLUS))).clicked() {
                        self.acts.push(A::NewSession);
                    }
                    ui.add_enabled_ui(!sessions.is_empty(), |ui| {
                        ui.menu_button(format!("{}  Resume session", ic::HISTORY), |ui| {
                            ui.set_min_width(260.0);
                            for s in &sessions {
                                let cur = self.session.as_deref() == Some(s.session_id.as_str());
                                let title = s.title.clone().unwrap_or_else(|| "Untitled session".into());
                                let label = format!("{}  {}   {}", if cur { icon::CHECK } else { "    " }, first_line(&title, 40), ago(s.updated_at_ms));
                                if ui.button(label).clicked() {
                                    self.acts.push(A::Resume(s.session_id.clone()));
                                    ui.close();
                                }
                            }
                        });
                    });
                    ui.separator();
                    let can_compact = has_session && idle && self.msg_count > COMPACT_MIN;
                    let compact = ui.add_enabled(can_compact, egui::Button::new(format!("{}  Compact", icon::COMPACT)));
                    let compact = if can_compact || !has_session {
                        compact.on_hover_text("Summarize the session so far to free up context")
                    } else {
                        compact.on_disabled_hover_text(format!("Available once the session has more than {COMPACT_MIN} messages"))
                    };
                    if compact.clicked() {
                        self.acts.push(A::Compact);
                    }
                    if ui.add_enabled(has_session && idle && has_turns, egui::Button::new(format!("{}  Rewind last turn", ic::REWIND))).on_hover_text("Remove your last message and everything after it").clicked() {
                        self.acts.push(A::Rewind);
                    }
                    if self.undo.is_some() && ui.add_enabled(idle, egui::Button::new(format!("{}  Undo rewind", ic::UNDO))).clicked() {
                        self.acts.push(A::UndoRewind);
                    }
                    ui.separator();
                    if ui.button(format!("{}  MCP servers…", ic::PLUG)).clicked() {
                        self.acts.push(A::OpenMcp);
                    }
                    // Memory, with its switch (the Chat setting), as wide as the menu's other items
                    let w = ui.min_rect().width().max(220.0);
                    let (row, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(row, CornerRadius::same(4), ui.visuals().widgets.hovered.weak_bg_fill);
                    }
                    let fg = if resp.hovered() { theme::STRONG } else { ui.visuals().widgets.inactive.fg_stroke.color };
                    ui.painter().text(egui::pos2(row.left() + 4.0, row.center().y), Align2::LEFT_CENTER, format!("{}  Memory", crate::memory_ui::BRAIN), FontId::proportional(ui_sz), fg);
                    let track = egui::Rect::from_center_size(egui::pos2(row.right() - 18.0, row.center().y), vec2(28.0, 16.0));
                    let t = ui.ctx().animate_bool_with_time(resp.id, env.memory, 0.12);
                    ui.painter().rect_filled(track, CornerRadius::same(8), theme::mix(theme::RAISED, theme::mix(theme::SURFACE, theme::accent(), 0.62), t));
                    ui.painter().circle_filled(egui::pos2(egui::lerp(track.left() + 8.0..=track.right() - 8.0, t), track.center().y), 5.5, theme::mix(theme::MUTED, theme::STRONG, t));
                    let resp = resp.on_hover_text(if env.memory {
                        "Memory is on: new sessions get your memory note in their prompt. Click to turn it off (Chat too)."
                    } else {
                        "Memory is off. Click to turn it on (Chat too)."
                    });
                    if resp.clicked() {
                        self.acts.push(A::ToggleMemory);
                    }
                    if ui.button(format!("{}  Edit memory…", icon::NOTE)).clicked() {
                        self.acts.push(A::EditMemory);
                        ui.close();
                    }
                    ui.separator();
                    let term = if self.term_open { "Hide terminal  (Ctrl+`)" } else { "Terminal  (Ctrl+`)" };
                    if ui.button(format!("{}  {term}", icon::TERMINAL)).clicked() {
                        self.acts.push(A::ToggleTerminal);
                    }
                    if ui
                        .add_enabled(self.project.is_some(), egui::Button::new(format!("{}  Open in system terminal", ic::OPEN_OUT)))
                        .on_hover_text("Open the project folder in your own terminal app")
                        .clicked()
                    {
                        self.acts.push(A::SystemTerminal);
                    }
                    ui.separator();
                    if ui.button(format!("{}  Open folder…", ic::FOLDER_PLUS)).clicked() {
                        self.acts.push(A::OpenFolder);
                    }
                    if self.project.is_some() && ui.button(format!("{}  Close project", icon::CLOSE)).clicked() {
                        self.acts.push(A::CloseProject);
                    }
                });
                self.term_button(ui, env);
                self.mcp_button(ui, env);
                if has_session && !self.rules.is_empty() && self.mode() == ApprovalMode::Ask {
                    self.rules_button(ui, env);
                }
                // context meter, as in the chat top bar (once the session has reported its size)
                if let Some(used) = self.ctx_used.filter(|_| self.session.is_some()) {
                    let n = self.budget.unwrap_or(env.n_ctx).max(1);
                    // just compacted: the new size is known after the next reply
                    let used = if self.ctx_stale { 0 } else { used };
                    let frac = (used as f32 / n as f32).clamp(0.0, 1.0);
                    let col = if frac > 0.95 { theme::ERR } else if frac > 0.85 { theme::WARN } else { theme::MUTED };
                    ui.add_space(8.0);
                    let (label, tip) = if self.ctx_stale {
                        (format!("– / {}", fmt_k(n)), "Compacted. The new size shows after the next reply.".to_string())
                    } else {
                        (format!("{} / {}", fmt_k(used), fmt_k(n)), format!("Context used by this session: {used} of {n} tokens"))
                    };
                    ui.add(Label::new(RichText::new(label).size(small).color(theme::MUTED)).selectable(false)).on_hover_text(&tip);
                    ui.add_space(4.0);
                    let (r, resp) = ui.allocate_exact_size(vec2(56.0, 4.0), Sense::hover());
                    ui.painter().rect_filled(r, 2.0, theme::BORDER_STRONG);
                    let mut fr = r;
                    fr.set_width((r.width() * frac).max(if used > 0 { 3.0 } else { 0.0 }));
                    ui.painter().rect_filled(fr, 2.0, col);
                    resp.on_hover_text(tip);
                }
                // model
                ui.add_space(14.0);
                let (name, dot) = self.model_label(env);
                ui.add(Label::new(RichText::new(name).size(small).color(theme::MUTED)).selectable(false)).on_hover_text("Model the agent uses");
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.0, dot);
            });
        });
        self.apply(env);
    }

    /// The terminal button in the top bar, with a dot while a command runs in the terminal.
    fn term_button(&mut self, ui: &mut Ui, env: &Env) {
        let (_, _, small) = env.sizes;
        ui.add_space(4.0);
        let btn = theme::flat_btn(ui, icon::TERMINAL, small + 2.0, 28.0, true, self.term_open);
        let busy = self.term.busy();
        if busy {
            ui.painter().circle_filled(btn.rect.right_top() + vec2(-6.0, 6.0), 3.5, theme::OK);
        }
        let tip = match (self.term_open, busy) {
            (true, true) => "Hide the terminal (Ctrl+`). A command is running in it.",
            (false, true) => "Show the terminal (Ctrl+`). A command is running in it.",
            (true, false) => "Hide the terminal (Ctrl+`)",
            (false, false) => "Terminal: your shell in the project folder (Ctrl+`)",
        };
        if btn.on_hover_text(tip).clicked() {
            self.acts.push(A::ToggleTerminal);
        }
    }

    /// The plug in the top bar: how many MCP servers are on, with a dot when something needs a look.
    fn mcp_button(&mut self, ui: &mut Ui, env: &Env) {
        let (_, _, small) = env.sizes;
        let (mine, theirs) = self.mcp_on;
        let total = mine + theirs;
        let sid = self.session.clone().unwrap_or_default();
        let ready = self.mcp.ready.get(&sid);
        let failed: Vec<String> = ready.map(|r| r.1.clone()).unwrap_or_default();
        let tools = self.mcp.tools.get(&sid).map(Vec::len).unwrap_or(0);
        let label = if total > 0 { format!("{}  {total}", ic::PLUG) } else { ic::PLUG.to_string() };
        ui.add_space(4.0);
        let btn = theme::flat_btn(ui, &label, small + 1.0, 28.0, true, self.mcp_page.is_some());
        let warn = self.mcp_ask.is_some() || !failed.is_empty() || self.mcp_broken;
        if warn {
            ui.painter().circle_filled(btn.rect.right_top() + vec2(-6.0, 6.0), 3.5, theme::WARN);
        }
        let mut tip = match total {
            0 => "MCP servers: none on".to_string(),
            1 => "MCP servers: 1 on".to_string(),
            n => format!("MCP servers: {n} on"),
        };
        if theirs > 0 {
            tip.push_str(&format!(" ({theirs} from this project)"));
        }
        if self.session.is_some() && ready.is_some() {
            tip.push_str(&format!("\nThis session: {tools} MCP tools"));
        }
        if !failed.is_empty() {
            tip.push_str(&format!("\nDidn't start: {}", failed.join(", ")));
        }
        if self.mcp_ask.is_some() {
            tip.push_str("\nThis project's own servers wait for your answer");
        }
        if self.mcp_broken {
            tip.push_str("\n~/local-llm/mcp.json can't be read");
        }
        if btn.on_hover_text(tip).clicked() {
            self.acts.push(if self.mcp_page.is_some() { A::CloseMcp } else { A::OpenMcp });
        }
    }

    /// The shield in the top bar: what this session may do without asking, each with a way to take
    /// it back.
    fn rules_button(&mut self, ui: &mut Ui, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        let n = self.rules.len();
        ui.add_space(4.0);
        let btn = theme::flat_btn(ui, &format!("{}  {n}", ic::ALLOWED), small + 1.0, 28.0, true, false).on_hover_text(if n == 1 {
            "1 rule: allowed without asking in this session".to_string()
        } else {
            format!("{n} rules: allowed without asking in this session")
        });
        let mut pop = egui::Popup::menu(&btn).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        if std::mem::take(&mut self.show_rules) {
            pop = pop.open_memory(egui::SetOpenCommand::Bool(true));
        }
        let rules = self.rules.clone();
        pop.show(|ui| {
            ui.set_width(340.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(Label::new(RichText::new("Allowed without asking").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                    ui.add(Label::new(RichText::new("In this session only. Remove a rule to be asked again.").size(small).color(theme::FAINT)).selectable(false));
                });
            });
            ui.add_space(8.0);
            for rule in rules {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                let (ic_, text, font) = match &rule {
                    AlwaysRule::Edits => (icon::EDIT, "All file edits".to_string(), FontId::proportional(ui_sz)),
                    AlwaysRule::Command { command } => (icon::TERMINAL, first_line(command, 200), FontId::monospace(small)),
                    AlwaysRule::McpTool { tool } => {
                        let text = crate::mcp::split_tool(tool).map(|(t, server)| format!("{t}  ·  {server} (MCP)")).unwrap_or_else(|| tool.clone());
                        (ic::PLUG, text, FontId::proportional(ui_sz))
                    }
                };
                let p = ui.painter();
                p.text(egui::pos2(row.left() + 13.0, row.center().y), Align2::CENTER_CENTER, ic_, FontId::proportional(15.0), theme::MUTED);
                let x = egui::Rect::from_center_size(egui::pos2(row.right() - 18.0, row.center().y), vec2(28.0, 28.0));
                let g = theme::elided(ui, &text, font, theme::TEXT, x.left() - row.left() - 36.0);
                ui.painter().galley(egui::pos2(row.left() + 29.0, row.center().y - g.size().y / 2.0), g, theme::TEXT);
                if let AlwaysRule::Command { command } = &rule {
                    resp.on_hover_text(RichText::new(command).font(FontId::monospace(small)));
                }
                let r = ui.put(x, |ui: &mut Ui| theme::icon_btn(ui, icon::CLOSE, 28.0)).on_hover_text("Remove: ask again next time");
                if r.clicked() {
                    self.acts.push(A::Revoke(rule.clone()));
                }
            }
            ui.add_space(4.0);
        });
    }

    fn model_label(&self, env: &Env) -> (String, Color32) {
        let name = match &self.model {
            Some(m) if *m == env.model_id => env.model_name.clone(),
            Some(m) => m.clone(),
            None => env.model_name.clone(),
        };
        if self.is_mock() {
            return (format!("{name} · demo engine"), theme::WARN);
        }
        if env.remote {
            return ("Local model needed".into(), theme::FAINT);
        }
        let dot = match env.status {
            Status::Ready => theme::OK,
            Status::Loading | Status::Stopping => theme::WARN,
            Status::Crashed => theme::ERR,
            Status::Stopped => theme::FAINT,
        };
        (name, dot)
    }

    // ------------------------------------------------------------ empty and error states
    fn centered(ui: &mut Ui, width: f32, top: f32, add: impl FnOnce(&mut Ui)) {
        let block = width.min(ui.available_width() - 56.0);
        let pad = ((ui.available_width() - block) / 2.0).max(0.0);
        ui.add_space((ui.available_height() * top).max(28.0));
        ui.horizontal_top(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(block);
                ui.spacing_mut().item_spacing.y = 8.0;
                add(ui);
            });
        });
    }

    /// `always`: Ask mode, where a card offers "Always allow".
    fn keys_hint(ui: &mut Ui, small: f32, mode: ApprovalMode) {
        let answers = match mode {
            ApprovalMode::Ask => (&["Y", "A", "N"][..], "Allow · Always · Deny"),
            ApprovalMode::Review | ApprovalMode::Turbo => (&["Y", "N"][..], "Allow · Deny"),
            ApprovalMode::Plan => (&["Y", "N"][..], "Build it · Keep planning"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
            for (keys, lbl) in [(&["Enter"][..], "Send"), (&["Shift+Enter"], "New line"), (&["Esc"], "Stop"), answers, (&["Shift+Tab"], "Plan mode")] {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for k in keys {
                        theme::keycap(ui, k, small - 0.5);
                    }
                    ui.add_space(2.0);
                    ui.add(Label::new(RichText::new(lbl).size(small).color(theme::FAINT)).selectable(false));
                });
            }
        });
    }

    fn down_state(&mut self, ui: &mut Ui, env: &Env, reason: DownReason, msg: &str) {
        let (body, ui_sz, small) = env.sizes;
        let (title, ic_) = match reason {
            DownReason::NotInstalled => ("Install the coding agent", ic::PLUG),
            DownReason::Unreachable => ("Couldn't start the coding agent", icon::WARNING),
            DownReason::Exited => ("The coding agent stopped", icon::WARNING),
        };
        let install = self.install.as_ref().map(|i| (i.frac, i.line.clone()));
        let error = self.install_error.clone();
        let acts = &mut self.acts;
        Self::centered(ui, 560.0, 0.2, |ui| {
            ui.add(Label::new(RichText::new(ic_).size(28.0).color(theme::MUTED)).selectable(false));
            ui.add(Label::new(RichText::new(title).font(theme::semibold(body + 6.0)).color(theme::STRONG)).selectable(false));
            if reason != DownReason::NotInstalled {
                ui.add(Label::new(RichText::new(msg).size(ui_sz).color(theme::MUTED)).wrap().selectable(true));
                ui.add_space(8.0);
                if theme::tinted_btn(ui, &format!("{}  Try again", icon::RETRY), theme::LILAC, ui_sz, vec2(124.0, 34.0), true).clicked() {
                    acts.push(A::Retry);
                }
                return;
            }
            let mb = crate::jcode::ASSET_BYTES as f64 / 1e6;
            ui.add(
                Label::new(
                    RichText::new(format!(
                        "The Code screen runs tasks with jcode, an open-source coding agent (MIT licence). LLM Panel downloads jcode {} from GitHub ({mb:.0} MB), checks it against a known checksum, and keeps it in ~/local-llm/jcode.",
                        crate::jcode::VERSION
                    ))
                    .size(ui_sz)
                    .color(theme::MUTED),
                )
                .wrap()
                .selectable(false),
            );
            ui.add_space(8.0);
            match install {
                Some((frac, line)) => {
                    let w = ui.available_width();
                    let (r, _) = ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
                    ui.painter().rect_filled(r, 3.0, theme::BORDER_STRONG);
                    let mut fr = r;
                    fr.set_width((r.width() * frac.clamp(0.0, 1.0)).max(6.0));
                    ui.painter().rect_filled(fr, 3.0, theme::accent());
                    ui.horizontal(|ui| {
                        ui.add(Label::new(RichText::new(line).size(small).color(theme::MUTED)).selectable(false));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new("Cancel").size(small))).clicked() {
                                acts.push(A::CancelInstall);
                            }
                        });
                    });
                }
                None => {
                    if let Some(e) = &error {
                        let col = if e.ends_with("cancelled.") { theme::MUTED } else { theme::ERR };
                        ui.add(Label::new(RichText::new(e).size(small).color(col)).wrap().selectable(true));
                        ui.add_space(4.0);
                    }
                    let label = if error.is_some() { format!("{}  Try again", icon::RETRY) } else { format!("{}  Install jcode", ic::DOWNLOAD) };
                    if theme::tinted_btn(ui, &label, theme::LILAC, ui_sz, vec2(150.0, 34.0), true).clicked() {
                        acts.push(A::Install);
                    }
                }
            }
        });
    }

    fn no_project_state(&mut self, ui: &mut Ui, env: &Env) {
        let (body, ui_sz, small) = env.sizes;
        let projects = self.projects.clone();
        let acts = &mut self.acts;
        Self::centered(ui, 600.0, 0.16, |ui| {
            ui.add(Label::new(RichText::new("Open a project").font(theme::semibold(body + 8.0)).color(theme::STRONG)).selectable(false));
            ui.add(
                Label::new(RichText::new("Pick a project folder. The agent reads files, edits them and runs commands there, and asks before it changes anything.").size(ui_sz).color(theme::MUTED))
                    .wrap()
                    .selectable(false),
            );
            ui.add_space(6.0);
            if theme::tinted_btn(ui, &format!("{}  Open folder…", ic::FOLDER_PLUS), theme::LILAC, ui_sz, vec2(150.0, 34.0), true).clicked() {
                acts.push(A::OpenFolder);
            }
            if !projects.is_empty() {
                ui.add_space(16.0);
                ui.add(Label::new(RichText::new("Recent projects").size(small).color(theme::FAINT)).selectable(false));
                ui.spacing_mut().item_spacing.y = 2.0;
                for dir in projects.iter().take(6) {
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                    let hot = resp.hovered();
                    if hot {
                        ui.painter().rect_filled(rect, CornerRadius::same(theme::R), theme::SURFACE);
                    }
                    let p = ui.painter();
                    p.text(rect.left_center() + vec2(14.0, 0.0), Align2::CENTER_CENTER, icon::FOLDER, FontId::proportional(14.0), theme::MUTED);
                    let name = p.layout_no_wrap(base_name(dir), theme::semibold(ui_sz), if hot { theme::STRONG } else { theme::TEXT });
                    let nw = name.size().x;
                    p.galley(egui::pos2(rect.left() + 32.0, rect.center().y - name.size().y / 2.0), name, theme::TEXT);
                    let path = theme::elided(ui, &tilde(dir), FontId::proportional(small), theme::FAINT, (rect.width() - nw - 56.0).max(20.0));
                    ui.painter().galley(egui::pos2(rect.left() + 44.0 + nw, rect.center().y - path.size().y / 2.0), path, theme::FAINT);
                    if resp.clicked() {
                        acts.push(A::OpenProject(dir.clone()));
                    }
                }
                ui.spacing_mut().item_spacing.y = 8.0;
            }
            ui.add_space(20.0);
            Self::keys_hint(ui, small, ApprovalMode::Ask);
        });
    }

    fn project_state(&mut self, ui: &mut Ui, env: &Env) {
        let (body, ui_sz, small) = env.sizes;
        let dir = self.project.clone().unwrap_or_default();
        let model_ok = self.model_ok(env);
        let starting = !model_ok && !env.remote && matches!(env.status, Status::Loading);
        let mock = self.is_mock();
        let mode = self.mode();
        let acts = &mut self.acts;
        Self::centered(ui, 600.0, 0.16, |ui| {
            ui.add(Label::new(RichText::new(base_name(&dir)).font(theme::semibold(body + 8.0)).color(theme::STRONG)).selectable(false));
            ui.add(Label::new(RichText::new(tilde(&dir)).font(FontId::monospace(small)).color(theme::FAINT)).selectable(true));
            ui.add_space(4.0);
            if !model_ok {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, if starting { theme::WARN } else { theme::FAINT });
                    let t = if env.remote {
                        "The agent runs on the local model. Switch to it in the model menu to start a task."
                    } else if starting {
                        "The model is loading…"
                    } else {
                        "The model is stopped. The agent needs it running."
                    };
                    ui.add(Label::new(RichText::new(t).size(ui_sz).color(theme::MUTED)).wrap().selectable(false));
                });
                if !starting && !env.remote {
                    ui.add_space(4.0);
                    if theme::tinted_btn(ui, &format!("{}  Start model", icon::PLAY), theme::LILAC, ui_sz, vec2(146.0, 34.0), true).clicked() {
                        acts.push(A::StartModel);
                    }
                }
            } else {
                let t = match mode {
                    _ if mock => "Demo engine: a scripted run that edits only its own demo project.",
                    ApprovalMode::Ask => "Describe a task. You'll see each step and approve every edit and command.",
                    ApprovalMode::Review => "Describe a task. Edits and commands run without asking; then you accept or reject each changed file.",
                    ApprovalMode::Turbo => "Describe a task. Nothing asks, except sudo, git push, and changes outside the project.",
                    ApprovalMode::Plan => "Describe a task. The agent looks around and asks what it needs to, then proposes a plan. Nothing changes until you approve it.",
                };
                ui.add(Label::new(RichText::new(t).size(ui_sz).color(theme::MUTED)).wrap().selectable(false));
            }
            ui.add_space(20.0);
            let starters = [
                (icon::SEARCH, "Explain this project", "How it's laid out and where the logic lives", "Explain how this project is organized and where the main logic lives."),
                (ic::BUG, "Fix failing tests", "Run the tests, find the cause, fix it", "Run the tests, find out why any fail, and fix them."),
                (icon::EDIT, "Make a change", "Add a feature or change behaviour", "Add "),
                (ic::PATCH, "Review my changes", "Look over uncommitted work for bugs", "Review the uncommitted changes in this repository for bugs and risky edits."),
            ];
            let gap = 10.0;
            let card_w = ((ui.available_width() - gap) / 2.0).floor();
            for row in starters.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (ic_, title, desc, prompt) in row {
                        let (rect, resp) = ui.allocate_exact_size(vec2(card_w, 66.0), Sense::click());
                        let hot = resp.hovered();
                        let fill = if hot { theme::SURFACE } else { theme::mix(theme::BG, theme::SURFACE, 0.55) };
                        let stroke = if hot { theme::mix(theme::BORDER_STRONG, theme::LILAC, 0.55) } else { theme::BORDER };
                        let p = ui.painter();
                        p.rect_filled(rect, CornerRadius::same(theme::R), fill);
                        p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, stroke), StrokeKind::Inside);
                        let tc = if hot { theme::STRONG } else { theme::TEXT };
                        let tg = theme::elided(ui, &format!("{ic_}  {title}"), theme::semibold(ui_sz), tc, rect.width() - 28.0);
                        let dg = theme::elided(ui, desc, FontId::proportional(small), theme::MUTED, rect.width() - 28.0);
                        ui.painter().galley(rect.min + vec2(14.0, 15.0), tg, tc);
                        ui.painter().galley(rect.min + vec2(14.0, 38.0), dg, theme::MUTED);
                        if resp.clicked() {
                            acts.push(A::Prompt((*prompt).to_string()));
                        }
                    }
                });
                ui.add_space(2.0);
            }
            ui.add_space(16.0);
            Self::keys_hint(ui, small, mode);
        });
    }

    // ------------------------------------------------------------ conversation
    pub fn conversation(&mut self, ui: &mut Ui, env: &Env, md: &mut Md) {
        if let Some((reason, msg)) = self.down.clone() {
            self.down_state(ui, env, reason, &msg);
        } else if self.server.is_none() && (self.engine.is_some() || self.want_engine) {
            Self::centered(ui, 600.0, 0.3, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED));
                    ui.label(RichText::new("Starting the coding agent…").size(env.sizes.1).color(theme::MUTED));
                });
            });
        } else if self.project.is_none() {
            self.no_project_state(ui, env);
        } else if self.items.is_empty() && !self.running {
            self.project_state(ui, env);
        } else {
            self.transcript(ui, env, md);
        }
        self.apply(env);
    }

    fn transcript(&mut self, ui: &mut Ui, env: &Env, md: &mut Md) {
        let sizes = env.sizes;
        let (body, ui_sz, small) = sizes;
        let jump = std::mem::take(&mut self.scroll_bottom);
        let scroll_item = self.scroll_to_item.take();
        let project = self.project.clone();
        let running = self.running;
        let mock_name = self.session.clone().unwrap_or_default();
        let any_live = self.items.iter().any(|it| match it {
            Item::Step(s) => matches!(s.state, StepState::Running | StepState::Waiting | StepState::Preparing),
            Item::Thinking { live, .. } => *live,
            _ => false,
        });
        let status = if running && !any_live {
            let secs = self.turn_t0.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            let what = match self.phase.as_str() {
                "connecting" | "sending request" | "waiting for response" => "Waiting for the model",
                "snapshot" => "Taking a snapshot for review",
                p if p.starts_with("retrying") => "Retrying the model",
                _ => "Working",
            };
            Some(format!("{what}… {secs}s"))
        } else if self.compacting {
            Some("Compacting the session…".to_string())
        } else {
            None
        };
        let card = PlanCard { build: self.build_mode(), snapshot: self.pending_build.as_ref().map(|b| b.call_id.clone()) };
        let items = &self.items;
        let acts = &mut self.acts;
        let thumbs = &mut self.thumbs;
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).id_salt(("code-transcript", mock_name)).show(ui, |ui| {
            let (w, pad) = column(ui);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(24.0);
            let mut prev_step = false;
            for (i, it) in items.iter().enumerate() {
                let is_step = matches!(it, Item::Step(_));
                // steps sit close together; everything else gets air
                ui.add_space(if i == 0 { 0.0 } else if is_step && prev_step { 2.0 } else { 14.0 });
                prev_step = is_step;
                if scroll_item == Some(i) {
                    ui.scroll_to_rect(egui::Rect::from_min_size(ui.cursor().min - vec2(0.0, 12.0), vec2(1.0, 1.0)), Some(Align::TOP));
                }
                ui.horizontal_top(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        match it {
                            Item::User { text, pics, steer, queued } => user_bubble(ui, i, text, pics, *steer, *queued, w, sizes, thumbs, acts),
                            Item::Thinking { text, secs, live, t0, open } => thinking(ui, i, text, *secs, *live, *t0, *open, sizes, acts),
                            Item::Text { text, .. } => md.show(ui, text, theme::TEXT),
                            Item::Step(s) => match panel_kind(s) {
                                Some(kind) => panel_step(ui, i, s, kind, md, sizes, &card, acts),
                                None => step(ui, i, s, project.as_deref(), sizes, acts),
                            },
                            Item::Note { icon: ic_, text, color } => {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.add(Label::new(RichText::new(*ic_).size(small + 1.0).color(*color)).selectable(false));
                                    ui.add(Label::new(RichText::new(text).size(small).color(*color)).wrap().selectable(true));
                                });
                            }
                            Item::End { secs, ok, steps } => {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (ic_, col, word) = if *ok { (ic::OK, theme::FAINT, "Done") } else { (icon::STOP, theme::FAINT, "Stopped") };
                                    ui.add(Label::new(RichText::new(ic_).size(small).color(col)).selectable(false));
                                    let s = format!("{word} in {} · {steps} step{}", secs_label(*secs), if *steps == 1 { "" } else { "s" });
                                    ui.add(Label::new(RichText::new(s).size(small).color(theme::FAINT)).selectable(false));
                                });
                            }
                        }
                    });
                });
            }
            if let Some(st) = &status {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(egui::Spinner::new().size(13.0).color(theme::MUTED));
                    ui.label(RichText::new(st).size(body - 1.5).color(theme::MUTED));
                });
            }
            ui.add_space(24.0);
            if jump {
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
        });
        let _ = ui_sz;
    }

    // ------------------------------------------------------------ composer
    pub fn composer(&mut self, ui: &mut Ui, env: &Env) {
        let (body, _, small) = env.sizes;
        let (w, pad) = column(ui);
        let can = self.can_send(env);
        let running = self.running;
        let ready = self.project.is_some() && self.server.is_some();
        let mode = self.mode();
        let question = self.open_question().map(|(_, k)| k);
        let has_options = self.open_question().is_some_and(|(i, _)| matches!(&self.items[i], Item::Step(s) if s.ask.as_ref().is_some_and(|a| !a.options.is_empty())));
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(w);
                if !self.review.rows.is_empty() && !running {
                    self.review_panel(ui, env);
                    ui.add_space(8.0);
                }
                if self.mcp_ask.is_some() && !running {
                    self.mcp_card(ui, env);
                    ui.add_space(8.0);
                }
                let id = composer_id();
                let has_focus = ui.ctx().memory(|m| m.has_focus(id));
                Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(
                        if has_focus { 1.5 } else { 1.0 },
                        if has_focus { theme::mix(theme::BORDER_FOCUS, theme::accent(), 0.55) } else { theme::BORDER_STRONG },
                    ))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin { left: 16, right: 12, top: 14, bottom: 10 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 8.0;
                        let on_way = self.pics_on_way;
                        if !self.pics.is_empty() || on_way > 0 {
                            let (pics, thumbs, acts) = (&self.pics, &mut self.thumbs, &mut self.acts);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                for (j, p) in pics.iter().enumerate() {
                                    pic_chip(ui, j, p, thumbs, acts);
                                }
                                if on_way > 0 {
                                    pic_chip_coming(ui);
                                }
                            });
                            // (an answer is text)
                            if question.is_some() && !pics.is_empty() {
                                let what = if pics.len() == 1 { "This picture goes" } else { "These pictures go" };
                                ui.add(Label::new(RichText::new(format!("{what} with your next message, not with the answer.")).size(small).color(theme::FAINT)).selectable(false));
                            }
                        }
                        let n_pics = self.pics.len();
                        let hint = if self.down.is_some() {
                            if matches!(self.down, Some((DownReason::NotInstalled, _))) { "Install the coding agent to give it tasks" } else { "The coding agent isn't available" }
                        } else if !ready {
                            if self.project.is_none() { "Open a project folder to start" } else { "Waiting for the coding agent…" }
                        } else if !self.model_ok(env) && env.remote {
                            "The agent needs the local model"
                        } else if !self.model_ok(env) {
                            "Start the model to give the agent a task"
                        } else if question == Some(QuestionKind::Ask) && has_options {
                            "Type your own answer, or pick one above"
                        } else if question == Some(QuestionKind::Ask) {
                            "Type your answer"
                        } else if question == Some(QuestionKind::Plan) {
                            "Say what to change in the plan, or build it as it is"
                        } else if running {
                            "Steer the agent: it reads this at its next step"
                        } else if self.mcp_ask.is_some() {
                            "Answer about this project's MCP servers first"
                        } else if n_pics == 1 {
                            "Say what to do with the picture, or send it as it is"
                        } else if n_pics > 1 {
                            "Say what to do with the pictures, or send them as they are"
                        } else {
                            "Describe a task for the agent"
                        };
                        egui::ScrollArea::vertical().max_height(200.0).id_salt("code-composer-scroll").show(ui, |ui| {
                            let te = egui::TextEdit::multiline(&mut self.input)
                                .id(id)
                                .frame(Frame::new())
                                .margin(Margin::symmetric(2, 2))
                                .hint_text(RichText::new(hint).color(theme::FAINT))
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .font(FontId::proportional(body))
                                .return_key(Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)));
                            let r = ui.add_enabled(ready, te);
                            if self.blur_input {
                                r.surrender_focus();
                                self.blur_input = false;
                            } else if self.focus_input && ready {
                                if !self.terminal_has_focus() {
                                    r.request_focus();
                                }
                                self.focus_input = false;
                            }
                            if r.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift) {
                                if self.input.ends_with('\n') {
                                    self.input.pop();
                                }
                                self.acts.push(A::Send);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.add_space(-4.0);
                            let clip = ui.add_enabled_ui(ready, |ui| theme::icon_btn(ui, icon::CLIP, 32.0)).inner;
                            if clip.on_hover_text("Attach pictures (or paste or drop them)").clicked() {
                                self.acts.push(A::Attach);
                            }
                            let tip = "Thinking effort: higher is slower, but more reliable on harder tasks.\n\
                                       Changing it during a session makes the next reply slower, because the model rereads the session.";
                            let about = "How long the agent thinks before it acts.";
                            if let Some(e) = effort_ui::pill(ui, "code", self.think, effort_ui::Look::Chip, (env.sizes.1, small), tip, about) {
                                self.acts.push(A::Think(e));
                            }
                            if ready {
                                self.mode_chip(ui, mode, env);
                            }
                            ui.add_space(4.0);
                            let note = match question {
                                Some(QuestionKind::Ask) => format!("{}  Enter answers · Esc stops", ic::QUESTION),
                                Some(QuestionKind::Plan) => format!("{}  Enter sends it back · Esc stops", ic::PLAN),
                                None if running => format!("{}  Enter steers · Esc stops", ic::STEER),
                                None => "Enter to send · Shift+Enter for a new line".to_string(),
                            };
                            ui.add(Label::new(RichText::new(note).size(small).color(theme::FAINT)).selectable(false));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // (pictures can't answer a question: they wait for the next message)
                                let has_text = !self.input.trim().is_empty() || (n_pics > 0 && question.is_none());
                                if running {
                                    if send_btn(ui, true, true).on_hover_text("Stop (Esc)").clicked() {
                                        self.acts.push(A::Stop);
                                    }
                                    let what = match question {
                                        Some(QuestionKind::Ask) => "Answer (Enter)",
                                        Some(QuestionKind::Plan) => "Keep planning, with these changes (Enter)",
                                        None => "Steer (Enter)",
                                    };
                                    if has_text && send_btn(ui, false, can).on_hover_text(what).clicked() {
                                        self.acts.push(A::Send);
                                    }
                                } else if send_btn(ui, false, can && has_text).on_hover_text("Send (Enter)").clicked() {
                                    self.acts.push(A::Send);
                                }
                            });
                        });
                    });
            });
        });
        self.apply(env);
    }
}

/// The Code screen's composer (the app asks whether it has the keyboard, for pastes).
pub fn composer_id() -> Id {
    Id::unique("code-composer")
}

impl CodeScreen {
    /// The approval mode chip of the composer, and its menu.
    fn mode_chip(&mut self, ui: &mut Ui, mode: ApprovalMode, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        let (name, line) = mode_text(mode);
        let (glyph, tint) = mode_look(mode);
        let label = format!("{glyph}  {name}");
        let g = ui.painter().layout_no_wrap(label.clone(), FontId::proportional(small), theme::TEXT);
        let caret = ui.painter().layout_no_wrap(icon::DOWN.to_string(), FontId::proportional(small - 3.0), theme::FAINT);
        let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + caret.size().x + 24.0, 24.0), Sense::click());
        let hot = resp.hovered();
        let (fill, stroke, fg) = match tint {
            Some(t) => (theme::mix(theme::SURFACE, t, if hot { 0.30 } else { 0.20 }), theme::mix(theme::BORDER_STRONG, t, 0.6), theme::mix(theme::STRONG, t, 0.35)),
            None => (if hot { theme::mix(theme::SURFACE, theme::BORDER_STRONG, 0.4) } else { theme::SURFACE }, theme::BORDER_STRONG, if hot { theme::TEXT } else { theme::FAINT }),
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(12), fill);
        p.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0, stroke), StrokeKind::Inside);
        let y = rect.center().y;
        p.text(egui::pos2(rect.left() + 9.0, y), Align2::LEFT_CENTER, label, FontId::proportional(small), fg);
        p.text(egui::pos2(rect.right() - 9.0, y + 1.0), Align2::RIGHT_CENTER, icon::DOWN, FontId::proportional(small - 3.0), if tint.is_some() { fg } else { theme::FAINT });
        let resp = resp.on_hover_text(format!("{name} mode: {line}\nShift+Tab turns Plan mode on and off."));
        let mut pop = egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        if std::mem::take(&mut self.show_mode_menu) {
            pop = pop.open_memory(egui::SetOpenCommand::Bool(true));
        }
        pop.show(|ui| {
            ui.set_width(360.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(Label::new(RichText::new("Approval mode").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                    ui.add(Label::new(RichText::new("For this project, from the agent's next step.").size(small).color(theme::FAINT)).selectable(false));
                });
            });
            ui.add_space(6.0);
            for m in ApprovalMode::ALL {
                if m == ApprovalMode::Plan {
                    ui.add_space(3.0);
                    ui.separator();
                    ui.add_space(3.0);
                }
                let (name, line) = mode_text(m);
                let (glyph, tint) = mode_look(m);
                let on = m == mode;
                let text_w = ui.available_width() - 64.0;
                let lg = ui.painter().layout(line.to_string(), FontId::proportional(small), theme::MUTED, text_w);
                let h = 30.0 + lg.size().y;
                let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
                let col = tint.unwrap_or(theme::MUTED);
                if r.hovered() || on {
                    let f = if on { theme::mix(theme::SURFACE, tint.unwrap_or(theme::BORDER_STRONG), if r.hovered() { 0.22 } else { 0.14 }) } else { theme::HOVER };
                    ui.painter().rect_filled(row, CornerRadius::same(theme::R), f);
                }
                let p = ui.painter();
                p.text(egui::pos2(row.left() + 18.0, row.top() + 17.0), Align2::CENTER_CENTER, glyph, FontId::proportional(16.0), col);
                p.text(egui::pos2(row.left() + 38.0, row.top() + 17.0), Align2::LEFT_CENTER, name, theme::semibold(ui_sz), theme::STRONG);
                p.galley(egui::pos2(row.left() + 38.0, row.top() + 27.0), lg, theme::MUTED);
                if on {
                    p.text(egui::pos2(row.right() - 16.0, row.top() + 17.0), Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(14.0), theme::mix(theme::STRONG, col, 0.4));
                }
                if m == ApprovalMode::Plan {
                    // its key, as a keycap
                    let kg = p.layout_no_wrap("Shift+Tab".into(), FontId::proportional(small - 1.5), theme::FAINT);
                    let right = row.right() - if on { 34.0 } else { 12.0 };
                    let cap = egui::Rect::from_min_size(egui::pos2(right - kg.size().x - 12.0, row.top() + 8.0), vec2(kg.size().x + 12.0, 18.0));
                    p.rect_stroke(cap, CornerRadius::same(5), Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
                    p.galley(cap.center() - kg.size() / 2.0, kg, theme::FAINT);
                }
                if r.clicked() {
                    self.acts.push(A::Mode(m));
                    ui.close();
                }
            }
            ui.add_space(4.0);
        });
    }

    /// Review mode's list of changed files, above the composer: each with its diff, Accept and
    /// Reject.
    /// The card that asks about the open project's own MCP servers, above the composer. Nothing is
    /// sent until it is answered.
    fn mcp_card(&mut self, ui: &mut Ui, env: &Env) {
        let (body, ui_sz, small) = env.sizes;
        let Some(ask) = &self.mcp_ask else { return };
        let n = ask.servers.len();
        let (it, they) = if n == 1 { ("it", "it") } else { ("them", "they") };
        let title = if ask.changed {
            "This project's MCP servers changed".to_string()
        } else if n == 1 {
            "This project has its own MCP server".to_string()
        } else {
            format!("This project has {n} MCP servers of its own")
        };
        let mut files: Vec<&str> = ask.servers.iter().map(|p| p.file.as_str()).collect();
        files.dedup();
        let text = format!(
            "{} {} {}. A server runs on this computer with your permissions each time a session starts, so allow {it} only if you trust this project. Your answer is remembered, and LLM Panel asks again if {they} change.",
            files.join(" and "),
            if files.len() == 1 { "names" } else { "name" },
            if n == 1 { "one" } else { "them" },
        );
        let acts = &mut self.acts;
        Frame::new()
            .fill(theme::SURFACE)
            .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::WARN, 0.45)))
            .corner_radius(CornerRadius::same(theme::R_BOX))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(Label::new(RichText::new(ic::PLUG).size(body + 2.0).color(theme::WARN)).selectable(false));
                    ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz + 1.0)).color(theme::STRONG)).selectable(false));
                });
                ui.add(Label::new(RichText::new(text).size(small + 0.5).color(theme::MUTED)).wrap().selectable(false));
                ui.add_space(2.0);
                for ps in &ask.servers {
                    Frame::new().fill(theme::CODE).corner_radius(CornerRadius::same(theme::R)).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add(Label::new(RichText::new(&ps.server.name).font(theme::semibold(ui_sz)).color(theme::TEXT)).selectable(false));
                            let remote = ps.server.kind().remote();
                            theme::pill(ui, if remote { "Remote" } else { "Local" }, if remote { theme::LILAC } else { theme::MUTED }, small - 1.0);
                            let target = ps.server.target();
                            let g = theme::elided(ui, &target, FontId::monospace(small - 0.5), theme::MUTED, ui.available_width());
                            let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                            ui.painter().galley(r.min, g, theme::MUTED);
                            resp.on_hover_text(RichText::new(target).font(FontId::monospace(small - 0.5)));
                        });
                    });
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if theme::tinted_btn(ui, &format!("Allow {it}"), theme::accent(), ui_sz, vec2(96.0, 30.0), true).clicked() {
                        acts.push(A::McpAnswer(true));
                    }
                    if theme::flat_btn(ui, "Don't allow", ui_sz, 30.0, true, false).on_hover_text(format!("{} won't start; you can allow {it} later on the MCP page", if n == 1 { "It" } else { "They" })).clicked() {
                        acts.push(A::McpAnswer(false));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::flat_btn(ui, &format!("{}  MCP page", ic::PLUG), small + 0.5, 28.0, true, false).on_hover_text("See them with your other servers").clicked() {
                            acts.push(A::OpenMcp);
                        }
                    });
                });
            });
    }

    fn review_panel(&mut self, ui: &mut Ui, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        let busy = !self.review_idle();
        let n = self.review.rows.len();
        let tint = theme::LILAC;
        let collapsed = self.review.collapsed;
        let max_h = (ui.ctx().content_rect().height() * 0.4).max(160.0);
        let project = self.project.clone().unwrap_or_default();
        let rows = &self.review.rows;
        let confirm = self.review.confirm_reject.clone();
        let yours = rows.iter().filter(|r| r.yours).count();
        let acts = &mut self.acts;
        Frame::new()
            .fill(theme::SURFACE)
            .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, tint, 0.5)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin { left: 14, right: 10, top: 8, bottom: if collapsed { 8 } else { 6 } })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.set_height(32.0);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(Label::new(RichText::new(ic::REVIEW).size(ui_sz + 2.0).color(tint)).selectable(false));
                    ui.add(Label::new(RichText::new("Review changes").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                    ui.add(Label::new(RichText::new(format!("{n} file{} changed", if n == 1 { "" } else { "s" })).size(small).color(theme::MUTED)).selectable(false))
                        .on_hover_text(format!("Since the agent's task began, in {}", tilde(&project)));
                    if busy {
                        ui.add(egui::Spinner::new().size(12.0).color(theme::MUTED));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let caret = if collapsed { icon::UP } else { icon::DOWN };
                        if theme::icon_btn(ui, caret, 28.0).on_hover_text(if collapsed { "Show the files" } else { "Hide the files" }).clicked() {
                            acts.push(A::ReviewCollapse);
                        }
                        let all: Vec<String> = rows.iter().map(|r| r.change.path.clone()).collect();
                        if review_btn(ui, icon::CHECK, "Accept all", Some(tint), !busy, small).on_hover_text("Keep every change as it is").clicked() {
                            acts.push(A::Accept(all.clone()));
                        }
                        // (files that may hold the user's own changes from the terminal are rejected one by one)
                        let rejectable: Vec<String> = rows.iter().filter(|r| r.change.can_reject && !r.yours).map(|r| r.change.path.clone()).collect();
                        let tip = match yours {
                            0 => "Put every file back as it was before the agent changed it".to_string(),
                            n => format!("Put back the files the agent changed. The {n} changed while you used the terminal stay: reject {} one by one.", if n == 1 { "it" } else { "them" }),
                        };
                        let rj = review_btn(ui, ic::UNDO, "Reject all", None, !busy && !rejectable.is_empty(), small);
                        let rj = if rejectable.is_empty() { rj.on_disabled_hover_text(tip) } else { rj.on_hover_text(tip) };
                        if rj.clicked() {
                            acts.push(A::Reject(rejectable));
                        }
                    });
                });
                if collapsed {
                    return;
                }
                if yours > 0 {
                    let text = format!(
                        "{}  {} changed while you used the terminal, so {} may hold your own changes. Reject all leaves {}, and rejecting one asks first.",
                        icon::TERMINAL,
                        if yours == 1 { "1 file".to_string() } else { format!("{yours} files") },
                        if yours == 1 { "it" } else { "they" },
                        if yours == 1 { "it" } else { "them" }
                    );
                    ui.add_space(2.0);
                    ui.add(Label::new(RichText::new(text).size(small).color(theme::WARN)).wrap().selectable(false));
                    ui.add_space(4.0);
                }
                ui.add_space(4.0);
                // (the panel grows only as far as asked: say how tall the list wants to be)
                let line_h = (small * 1.5).round();
                let asking = |r: &Row| confirm.as_deref() == Some(r.change.path.as_str());
                let want: f32 = rows
                    .iter()
                    .map(|r| 34.0 + if asking(r) { 6.0 * small + 30.0 } else { 0.0 } + if r.open { r.diff.as_ref().map_or(24.0, |d| d.lines.len().min(if r.all { usize::MAX } else { 20 }) as f32 * line_h + 44.0) } else { 0.0 })
                    .sum();
                egui::ScrollArea::vertical().max_height(max_h).min_scrolled_height(want.min(max_h)).id_salt("code-review-rows").auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, row) in rows.iter().enumerate() {
                        review_row(ui, i, row, busy, confirm.as_deref() == Some(row.change.path.as_str()), (ui_sz, small), acts);
                    }
                });
            });
    }
}

/// A small button of the review list: an icon and a word, tinted when `tint` is set.
fn review_btn(ui: &mut Ui, glyph: &str, label: &str, tint: Option<Color32>, enabled: bool, size: f32) -> egui::Response {
    let text = format!("{glyph}  {label}");
    let font = if tint.is_some() { theme::semibold(size) } else { FontId::proportional(size) };
    let g = ui.painter().layout_no_wrap(text.clone(), font.clone(), theme::TEXT);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 26.0), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let (fill, line, fg) = match (enabled, tint) {
        (false, _) => (theme::RAISED, theme::BORDER_STRONG, theme::FAINT),
        (true, Some(t)) => (theme::mix(theme::SURFACE, t, if down { 0.14 } else if hot { 0.30 } else { 0.20 }), theme::mix(theme::BORDER_STRONG, t, if hot { 0.8 } else { 0.6 }), theme::STRONG),
        (true, None) => (if hot { theme::HOVER } else { theme::RAISED }, theme::BORDER_STRONG, if hot { theme::STRONG } else { theme::TEXT }),
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(theme::R), fill);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
    resp
}

/// One changed file: what happened to it, its size of change, Accept and Reject, and its diff
/// when opened.
fn review_row(ui: &mut Ui, i: usize, row: &Row, busy: bool, confirm: bool, sizes: (f32, f32), acts: &mut Vec<A>) {
    let (ui_sz, small) = sizes;
    let c = &row.change;
    let (glyph, col, tag) = match c.kind {
        review::ChangeKind::Added => (ic::WRITE, theme::OK, "new"),
        review::ChangeKind::Modified => (icon::EDIT, theme::MUTED, ""),
        review::ChangeKind::Deleted => (ic::DELETED, theme::ERR, "deleted"),
    };
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    // the buttons, from the right
    let mut x = rect.right();
    let mut btn = |ui: &mut Ui, glyph: &str, label: &str, tint: Option<Color32>, enabled: bool| -> egui::Response {
        let probe = ui.painter().layout_no_wrap(format!("{glyph}  {label}"), FontId::proportional(small), theme::TEXT);
        let bw = probe.size().x + 20.0;
        x -= bw;
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 13.0), vec2(bw, 26.0));
        x -= 6.0;
        ui.put(r, |ui: &mut Ui| review_btn(ui, glyph, label, tint, enabled, small))
    };
    if btn(ui, icon::CHECK, "Accept", Some(theme::LILAC), !busy).on_hover_text("Keep this change").clicked() {
        acts.push(A::Accept(vec![c.path.clone()]));
    }
    let reject_tip = match c.kind {
        _ if !c.can_reject => "This file was too big to keep a copy of, so it can't be put back",
        _ if row.yours => "Put this file back as it was before the task. It changed while you used the terminal: you'll be asked first.",
        review::ChangeKind::Added => "Remove this file the agent made",
        _ => "Put this file back as it was before the agent changed it",
    };
    let rj = btn(ui, ic::UNDO, "Reject", None, !busy && c.can_reject && !confirm);
    let rj = if c.can_reject { rj.on_hover_text(reject_tip) } else { rj.on_disabled_hover_text(reject_tip) };
    if rj.clicked() {
        acts.push(if row.yours { A::RejectAsk(c.path.clone()) } else { A::Reject(vec![c.path.clone()]) });
    }
    // the rest of the row opens the diff
    let left = egui::Rect::from_min_max(rect.min, egui::pos2(x - 4.0, rect.max.y));
    let resp = ui.interact(left, Id::unique(("code-review-row", &c.path)), Sense::click());
    let hot = resp.hovered();
    if hot {
        ui.painter().rect_filled(left.expand2(vec2(4.0, 0.0)), CornerRadius::same(theme::R), theme::mix(theme::SURFACE, theme::HOVER, 0.7));
    }
    let p = ui.painter().with_clip_rect(left.intersect(ui.clip_rect()));
    let y = rect.center().y;
    p.text(egui::pos2(rect.left() + 9.0, y), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), col);
    // counts and the caret, from the right of the clickable part
    let mut xr = left.right() - 8.0;
    let mut put = |text: String, font: FontId, color: Color32, gap: f32| {
        let g = p.layout_no_wrap(text, font, color);
        xr -= g.size().x;
        p.galley(egui::pos2(xr, y - g.size().y / 2.0), g, color);
        xr -= gap;
    };
    put((if row.open { icon::DOWN } else { icon::RIGHT }).to_string(), FontId::proportional(11.0), if hot { theme::TEXT } else { theme::FAINT }, 12.0);
    match &row.diff {
        Some(d) => {
            if d.added > 0 {
                put(format!("+{}", d.added), FontId::monospace(small), theme::OK, if d.removed > 0 { 6.0 } else { 12.0 });
            }
            if d.removed > 0 {
                put(format!("−{}", d.removed), FontId::monospace(small), theme::ERR, 12.0);
            }
        }
        None => put(if c.after == review::Content::Binary || c.before == review::Content::Binary { "binary".into() } else { "large".into() }, FontId::proportional(small), theme::FAINT, 12.0),
    }
    if !tag.is_empty() {
        put(tag.into(), FontId::proportional(small), theme::mix(theme::FAINT, col, 0.45), 10.0);
    }
    if row.yours {
        put(format!("{}  terminal", icon::TERMINAL), FontId::proportional(small), theme::mix(theme::FAINT, theme::WARN, 0.7), 10.0);
    }
    // the path: its folder quiet, its name bright
    let x0 = rect.left() + 26.0;
    let room = (xr - x0).max(20.0);
    let (dir, name) = match c.path.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n.to_string()),
        None => (String::new(), c.path.clone()),
    };
    let font = FontId::monospace(small + 0.5);
    let ng = p.layout_no_wrap(name, font.clone(), theme::TEXT);
    let dg = theme::elided(ui, &dir, font, theme::FAINT, (room - ng.size().x).max(0.0));
    let dw = if dir.is_empty() { 0.0 } else { dg.size().x };
    p.galley(egui::pos2(x0, y - dg.size().y / 2.0), dg, theme::FAINT);
    p.galley(egui::pos2(x0 + dw, y - ng.size().y / 2.0), ng, theme::TEXT);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        acts.push(A::ReviewToggle(i));
    }
    if confirm {
        let what = match c.kind {
            review::ChangeKind::Added => "removes it",
            _ => "puts back the version from before the task",
        };
        Frame::new()
            .fill(theme::mix(theme::SURFACE, theme::WARN, 0.07))
            .stroke(Stroke::new(1.0, theme::mix(theme::BORDER, theme::WARN, 0.45)))
            .corner_radius(CornerRadius::same(theme::R))
            .inner_margin(Margin { left: 12, right: 8, top: 8, bottom: 8 })
            .outer_margin(Margin { left: 26, right: 4, top: 0, bottom: 6 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add(
                    Label::new(RichText::new(format!("{}  This file changed while you used the terminal, so it may hold your own changes. Rejecting it {what}, which undoes those too.", icon::WARNING)).size(small).color(theme::WARN))
                        .wrap()
                        .selectable(false),
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if review_btn(ui, ic::UNDO, "Reject anyway", None, !busy, small).clicked() {
                        acts.push(A::Reject(vec![c.path.clone()]));
                    }
                    if review_btn(ui, icon::CLOSE, "Cancel", None, true, small).clicked() {
                        acts.push(A::RejectCancel);
                    }
                });
            });
    }
    if !row.open {
        return;
    }
    Frame::new().inner_margin(Margin { left: 26, right: 4, top: 2, bottom: 8 }).show(ui, |ui| {
        match &row.diff {
            Some(d) if !d.lines.is_empty() => {
                if diff_block(ui, d, 20, row.all, small) {
                    acts.push(A::ReviewShowAll(i));
                }
            }
            Some(_) => {
                ui.add(Label::new(RichText::new("An empty file.").size(small).color(theme::FAINT)).selectable(false));
            }
            None => {
                let why = if c.before == review::Content::TooBig || c.after == review::Content::TooBig { "Too big to show a diff." } else { "A binary file: no diff to show." };
                ui.add(Label::new(RichText::new(why).size(small).color(theme::FAINT)).selectable(false));
            }
        }
    });
    let _ = ui_sz;
}

/// The square send / stop button of the composer (same as the chat's).
fn send_btn(ui: &mut Ui, stop: bool, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && resp.hovered();
    let (fill, line, fg) = if !enabled {
        (theme::RAISED, theme::BORDER_STRONG, theme::FAINT)
    } else if stop {
        (theme::mix(theme::SURFACE, theme::ERR, if hot { 0.30 } else { 0.18 }), theme::mix(theme::BORDER_STRONG, theme::ERR, 0.70), theme::ERR)
    } else {
        (
            theme::mix(theme::SURFACE, theme::LILAC, if hot { 0.34 } else { 0.22 }),
            theme::mix(theme::BORDER_STRONG, theme::LILAC, if hot { 0.85 } else { 0.62 }),
            theme::STRONG,
        )
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(theme::R), fill);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, if stop { icon::STOP } else { icon::UP }, FontId::proportional(15.0), fg);
    resp
}

/// Small copies of pictures: at most this many pixels a side.
const THUMB_SIDE: u32 = 640;
/// How high the transcript shows the pictures a message carried (as Chat's).
const PIC_H: f32 = 160.0;
/// How high the composer shows its pictures (as Chat's).
const CHIP_H: f32 = 48.0;

/// A picture's small copy on screen, made the first time it's shown.
fn thumb(thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>, ctx: &egui::Context, p: &Pic) -> Option<egui::TextureHandle> {
    thumbs
        .entry(p.key)
        .or_insert_with(|| {
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD.decode(&p.data).ok()?;
            let img = image::load_from_memory(&bytes).ok()?.thumbnail(THUMB_SIDE, THUMB_SIDE).to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some(ctx.load_texture(format!("code-pic-{}", p.key), ci, egui::TextureOptions::LINEAR))
        })
        .clone()
}

/// A picture's size on screen: `h` high, unless that's wider than `max_w`.
fn pic_size(p: &Pic, h: f32, max_w: f32) -> egui::Vec2 {
    let [w0, h0] = p.size.map(|v| v as f32);
    if w0 < 1.0 || h0 < 1.0 {
        return vec2(h, h);
    }
    if w0 * h / h0 > max_w { vec2(max_w, (max_w * h0 / w0).max(8.0)) } else { vec2(w0 * h / h0, h) }
}

/// Draws a picture in `rect` (its small copy is made only once it's on screen), or a camera when it
/// can't be read.
fn paint_pic(ui: &mut Ui, rect: egui::Rect, p: &Pic, thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let r = CornerRadius::same(theme::R);
    match thumb(thumbs, ui.ctx(), p) {
        Some(t) => egui::Image::new(&t).uv(cover_uv(p, rect.size())).corner_radius(r).paint_at(ui, rect),
        None => {
            ui.painter().rect_filled(rect, r, theme::RAISED);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, ic::CAMERA, FontId::proportional(18.0), theme::FAINT);
        }
    }
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
}

/// The part of a picture that fills a box of `size` without squashing it: its middle.
fn cover_uv(p: &Pic, size: egui::Vec2) -> egui::Rect {
    let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let [w0, h0] = p.size.map(|v| v as f32);
    if w0 < 1.0 || h0 < 1.0 || size.x < 1.0 || size.y < 1.0 {
        return full;
    }
    let (pic, rect) = (w0 / h0, size.x / size.y);
    if pic > rect {
        let f = rect / pic;
        egui::Rect::from_min_max(egui::pos2((1.0 - f) / 2.0, 0.0), egui::pos2((1.0 + f) / 2.0, 1.0))
    } else {
        let f = pic / rect;
        egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - f) / 2.0), egui::pos2(1.0, (1.0 + f) / 2.0))
    }
}

/// A chip's size: always as high as Chat's, as wide as the picture within limits (a very wide or
/// tall picture shows its middle).
fn chip_size(p: &Pic) -> egui::Vec2 {
    let [w0, h0] = p.size.map(|v| v as f32);
    let w = if w0 < 1.0 || h0 < 1.0 { CHIP_H } else { (w0 * CHIP_H / h0).clamp(CHIP_H * 0.75, CHIP_H * 2.2) };
    vec2(w, CHIP_H)
}

/// A picture waiting in the composer, with a cross that takes it out (Chat's look).
fn pic_chip(ui: &mut Ui, j: usize, p: &Pic, thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>, acts: &mut Vec<A>) {
    let (rect, _) = ui.allocate_exact_size(chip_size(p), Sense::hover());
    paint_pic(ui, rect, p, thumbs);
    let x = egui::Rect::from_center_size(rect.right_top() + vec2(-10.0, 10.0), vec2(16.0, 16.0));
    let b = ui.interact(x, Id::unique(("code-unpic", j)), Sense::click()).on_hover_text("Remove");
    ui.painter().rect_filled(x, CornerRadius::same(4), Color32::from_black_alpha(if b.hovered() { 235 } else { 190 }));
    ui.painter().text(x.center(), Align2::CENTER_CENTER, icon::CLOSE, FontId::proportional(10.0), Color32::WHITE);
    if b.clicked() {
        acts.push(A::Unpic(j));
    }
}

/// A picture still being made (a big screenshot takes a moment), where its chip will be.
fn pic_chip_coming(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(CHIP_H, CHIP_H), Sense::hover());
    let r = CornerRadius::same(theme::R);
    ui.painter().rect_filled(rect, r, theme::RAISED);
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
    ui.put(egui::Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), egui::Spinner::new().size(16.0).color(theme::MUTED));
}

/// The pictures a message carried, right-aligned above its text, in rows as wide as a bubble. A
/// click shows one big.
fn bubble_pics(ui: &mut Ui, i: usize, pics: &[Pic], max_w: f32, thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>, acts: &mut Vec<A>) {
    const GAP: f32 = 6.0;
    let sizes: Vec<egui::Vec2> = pics.iter().map(|p| pic_size(p, PIC_H, max_w)).collect();
    let mut rows: Vec<Vec<usize>> = vec![];
    let mut width = 0.0;
    for (j, sz) in sizes.iter().enumerate() {
        match rows.last_mut() {
            Some(row) if width + GAP + sz.x <= max_w => {
                row.push(j);
                width += GAP + sz.x;
            }
            _ => {
                rows.push(vec![j]);
                width = sz.x;
            }
        }
    }
    for row in rows {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for &j in row.iter().rev() {
                let (rect, resp) = ui.allocate_exact_size(sizes[j], Sense::click());
                paint_pic(ui, rect, &pics[j], thumbs);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    acts.push(A::OpenPic(i, j));
                }
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn user_bubble(ui: &mut Ui, i: usize, text: &str, pics: &[Pic], steer: bool, queued: bool, w: f32, sizes: (f32, f32, f32), thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>, acts: &mut Vec<A>) {
    let (body, _, small) = sizes;
    if steer {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let (t, c) = if queued { ("Queued: the agent reads this at its next step", theme::WARN) } else { ("Sent while the agent was working", theme::FAINT) };
            ui.add(Label::new(RichText::new(format!("{}  {t}", ic::STEER)).size(small).color(c)).selectable(false));
        });
    }
    if !pics.is_empty() {
        bubble_pics(ui, i, pics, w * 0.8, thumbs, acts);
    }
    if text.is_empty() {
        return;
    }
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let max = w * 0.8 - 28.0;
        let g = ui.painter().layout(text.to_string(), FontId::proportional(body), theme::TEXT, max);
        let tw = (g.size().x + 1.0).ceil().min(max);
        Frame::new()
            .fill(theme::mix(theme::SURFACE, theme::LILAC, 0.14))
            .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::LILAC, 0.32)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(tw);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add(Label::new(RichText::new(text).size(body).color(theme::STRONG)).wrap().selectable(true));
                });
            });
    });
}

#[allow(clippy::too_many_arguments)]
fn thinking(ui: &mut Ui, i: usize, text: &str, secs: Option<f64>, live: bool, t0: Instant, open: bool, sizes: (f32, f32, f32), acts: &mut Vec<A>) {
    let (body, _, small) = sizes;
    let head = if live {
        format!("Thinking… {}s", t0.elapsed().as_secs())
    } else {
        let s = secs.unwrap_or(0.0).max(1.0);
        format!("Thought for {s:.0} second{}", if s < 1.5 { "" } else { "s" })
    };
    let font = FontId::proportional(body - 1.5);
    let g = ui.painter().layout_no_wrap(head, font.clone(), theme::MUTED);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 22.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let col = if resp.hovered() { theme::TEXT } else { theme::MUTED };
    ui.painter().text(r.left_center() + vec2(5.0, 0.0), Align2::CENTER_CENTER, if open { icon::DOWN } else { icon::RIGHT }, FontId::proportional(small), theme::FAINT);
    ui.painter().galley(egui::pos2(r.left() + 18.0, r.center().y - g.size().y / 2.0), g, col);
    if resp.clicked() {
        acts.push(A::ToggleThought(i));
    }
    if open && !text.trim().is_empty() {
        let resp = Frame::new().inner_margin(Margin { left: 18, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
            let mut job = egui::text::LayoutJob::single_section(
                text.trim().to_string(),
                egui::text::TextFormat { font_id: font, color: theme::MUTED, line_height: Some((body - 1.5) * 1.5), ..Default::default() },
            );
            job.wrap.max_width = ui.available_width();
            ui.add(Label::new(job).selectable(true));
        });
        let r = resp.response.rect;
        ui.painter().rect_filled(egui::Rect::from_min_size(r.min + vec2(4.0, 0.0), vec2(2.0, r.height())), 1.0, theme::BORDER_STRONG);
    }
}

/// Whether opening a step's row would show anything.
fn has_details(s: &Step) -> bool {
    let error_shown = s.error.is_some() && s.state != StepState::Stopped;
    match s.kind() {
        Kind::Edit | Kind::Write | Kind::Patch => s.diff.as_ref().is_some_and(|d| !d.lines.is_empty()) || error_shown,
        Kind::Run => !s.input.is_null(),
        Kind::Todo => s.todos.as_ref().is_some_and(|t| !t.is_empty()) || !s.output.trim().is_empty() || error_shown,
        Kind::Read | Kind::Search | Kind::Web => !s.output.trim().is_empty() || error_shown,
        Kind::Mcp | Kind::Other => !s.input.is_null() || !s.output.trim().is_empty() || error_shown,
    }
}

/// One tool call: a one-line row, and below it the details when open (always for an approval).
fn step(ui: &mut Ui, i: usize, s: &Step, project: Option<&str>, sizes: (f32, f32, f32), acts: &mut Vec<A>) {
    let (body, ui_sz, small) = sizes;
    let mono = small;
    let (ic_, verb, target) = step_label(s, project);
    let waiting = s.state == StepState::Waiting;
    let expandable = !waiting && has_details(s);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), if expandable { Sense::click() } else { Sense::hover() });
    let hot = expandable && resp.hovered();
    if hot {
        ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), CornerRadius::same(theme::R), theme::mix(theme::BG, theme::SURFACE, 0.75));
    }
    // icon or spinner
    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 9.0, rect.center().y), vec2(16.0, 16.0));
    match s.state {
        StepState::Preparing | StepState::Running => {
            ui.put(icon_rect, egui::Spinner::new().size(13.0).color(theme::MUTED));
        }
        _ => {
            let col = match s.state {
                StepState::Failed if s.kind() == Kind::Todo => theme::FAINT,
                StepState::Failed => theme::ERR,
                StepState::Waiting => theme::WARN,
                StepState::Denied | StepState::Stopped => theme::FAINT,
                _ => theme::MUTED,
            };
            let shown = match s.state {
                StepState::Waiting => ic::ASK,
                StepState::Denied => ic::DENIED,
                _ => ic_,
            };
            ui.painter().text(icon_rect.center(), Align2::CENTER_CENTER, shown, FontId::proportional(15.0), col);
        }
    }
    // trailing details, laid out from the right
    let mut x_right = rect.right() - 4.0;
    let p = ui.painter().clone();
    let put = |x_right: &mut f32, text: String, font: FontId, color: Color32| {
        let g = p.layout_no_wrap(text, font, color);
        *x_right -= g.size().x;
        p.galley(egui::pos2(*x_right, rect.center().y - g.size().y / 2.0), g, color);
        *x_right -= 10.0;
    };
    let mut put_right = |text: String, font: FontId, color: Color32| put(&mut x_right, text, font, color);
    if expandable {
        put_right((if s.open { icon::DOWN } else { icon::RIGHT }).to_string(), FontId::proportional(11.0), if hot { theme::TEXT } else { theme::FAINT });
    }
    match s.state {
        StepState::Waiting => put_right("Needs approval".into(), FontId::proportional(small), theme::WARN),
        StepState::Denied => put_right(if s.decision == Some(PermissionDecision::Deny) { "Denied".into() } else { "Not run".into() }, FontId::proportional(small), theme::FAINT),
        StepState::Stopped => put_right(if s.unfinished { "Not finished" } else { "Stopped" }.into(), FontId::proportional(small), theme::FAINT),
        // the agent's own plan bookkeeping: shown quietly
        StepState::Failed if s.kind() == Kind::Todo => {}
        StepState::Failed => {
            let e = s.error.as_deref().unwrap_or("failed");
            let short = e.strip_prefix("exit status: ").map(|c| format!("exit {c}")).unwrap_or_else(|| first_line(e, 40));
            put_right(short, FontId::proportional(small), theme::ERR);
        }
        StepState::Running => {
            if let Some(t) = s.t0 {
                put_right(secs_label(t.elapsed().as_secs_f64()), FontId::proportional(small), theme::FAINT);
            }
        }
        _ => {
            if let Some(secs) = s.secs.filter(|v| *v >= 1.0) {
                put_right(secs_label(secs), FontId::proportional(small), theme::FAINT);
            }
            match s.kind() {
                Kind::Read => {
                    let n = s.output.lines().count();
                    if n > 0 {
                        put_right(format!("{n} line{}", if n == 1 { "" } else { "s" }), FontId::proportional(small), theme::FAINT);
                    }
                }
                Kind::Search => {
                    let n = search_count(&s.output);
                    put_right(if n == 0 { "no matches".into() } else { format!("{n} match{}", if n == 1 { "" } else { "es" }) }, FontId::proportional(small), theme::FAINT);
                }
                Kind::Todo => {
                    if let Some(t) = s.todos.as_ref().filter(|t| !t.is_empty()) {
                        let done = t.iter().filter(|x| matches!(x.status.as_str(), "completed" | "done")).count();
                        put_right(format!("{done} of {} done", t.len()), FontId::proportional(small), theme::FAINT);
                    }
                }
                _ => {}
            }
        }
    }
    // (a denied edit changed nothing: no counts)
    if let Some(d) = s.diff.as_ref().filter(|_| !matches!(s.state, StepState::Denied | StepState::Stopped)) {
        if d.added > 0 {
            put_right(format!("+{}", d.added), FontId::monospace(mono), theme::OK);
        }
        if d.removed > 0 {
            if d.added > 0 {
                // the two counts sit closer together than the other details
                put_right(String::new(), FontId::monospace(mono), theme::ERR);
            }
            put_right(format!("−{}", d.removed), FontId::monospace(mono), theme::ERR);
        }
    }
    // verb and target
    let left = rect.left() + 26.0;
    let quiet = matches!(s.state, StepState::Denied | StepState::Stopped) || (s.state == StepState::Failed && s.kind() == Kind::Todo);
    let vg = ui.painter().layout_no_wrap(verb, FontId::proportional(ui_sz), if quiet { theme::FAINT } else { theme::MUTED });
    let vw = vg.size().x;
    ui.painter().galley(egui::pos2(left, rect.center().y - vg.size().y / 2.0), vg, theme::MUTED);
    if !target.is_empty() {
        let room = (x_right - (left + vw + 8.0)).max(20.0);
        let col = if quiet { theme::FAINT } else { theme::TEXT };
        let tg = theme::elided(ui, &target, FontId::monospace(mono), col, room);
        ui.painter().galley(egui::pos2(left + vw + 8.0, rect.center().y - tg.size().y / 2.0), tg, col);
    }
    if expandable && resp.clicked() {
        acts.push(A::Toggle(i));
    }
    if waiting {
        ui.add_space(4.0);
        approval_card(ui, i, s, project, sizes, acts);
        return;
    }
    if !s.open || !expandable {
        return;
    }
    // details
    ui.add_space(2.0);
    let id = Id::unique(("code-step", &s.call_id, i));
    Frame::new().inner_margin(Margin { left: 26, right: 0, top: 0, bottom: 6 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        match s.kind() {
            Kind::Edit | Kind::Write | Kind::Patch => {
                if let Some(d) = &s.diff {
                    if !d.lines.is_empty() && diff_block(ui, d, 16, s.all, mono) {
                        acts.push(A::ShowAll(i));
                    }
                }
            }
            Kind::Run => {
                let cmd = s.input["command"].as_str().unwrap_or("");
                let text = if s.output.is_empty() && s.state == StepState::Running { String::new() } else { s.output.clone() };
                let shown = format!("$ {cmd}\n{text}");
                if mono_block(ui, id, shown.trim_end(), 12, s.all, true, mono, s.dropped) {
                    acts.push(A::ShowAll(i));
                }
            }
            Kind::Todo if s.todos.as_ref().is_some_and(|t| !t.is_empty()) => checklist(ui, s.todos.as_deref().unwrap_or_default(), sizes),
            Kind::Read | Kind::Search | Kind::Web | Kind::Todo => {
                if !s.output.trim().is_empty() && mono_block(ui, id, s.output.trim_end(), 10, s.all, false, mono, s.dropped) {
                    acts.push(A::ShowAll(i));
                }
            }
            Kind::Mcp if panel_tool(s) == Some(plan::SHOT_TOOL) => {
                if let Some(path) = s.output.lines().find_map(|l| l.strip_prefix("Small copy (")?.split_once("): ").map(|(_, p)| p.trim())) {
                    shot_thumb(ui, path, 260.0);
                }
                if !s.output.trim().is_empty() && mono_block(ui, id, s.output.trim_end(), 12, s.all, false, mono, s.dropped) {
                    acts.push(A::ShowAll(i));
                }
            }
            Kind::Mcp | Kind::Other => {
                let input = serde_json::to_string_pretty(&s.input).unwrap_or_default();
                let text = if s.output.trim().is_empty() { input } else { format!("{input}\n\n{}", s.output.trim_end()) };
                if mono_block(ui, id, &text, 12, s.all, false, mono, s.dropped) {
                    acts.push(A::ShowAll(i));
                }
            }
        }
        if let Some(e) = s.error.as_ref().filter(|_| s.state != StepState::Stopped) {
            if s.kind() != Kind::Run || !e.starts_with("exit status") {
                ui.add(Label::new(RichText::new(format!("{}  {e}", icon::WARNING)).size(body - 1.5).color(theme::ERR)).wrap().selectable(true));
            }
        }
    });
}

/// The agent's plan: one row per item, with its state.
fn checklist(ui: &mut Ui, todos: &[TodoItem], sizes: (f32, f32, f32)) {
    let (_, ui_sz, _) = sizes;
    ui.spacing_mut().item_spacing.y = 3.0;
    for t in todos {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, _) = ui.allocate_exact_size(vec2(16.0, ui_sz + 4.0), Sense::hover());
            let c = r.center();
            let p = ui.painter();
            let (text_col, strike) = match t.status.as_str() {
                "completed" | "done" => {
                    p.text(c, Align2::CENTER_CENTER, ic::OK, FontId::proportional(ui_sz), theme::OK);
                    (theme::MUTED, false)
                }
                "in_progress" | "active" => {
                    p.circle_stroke(c, 6.0, Stroke::new(1.3, theme::accent()));
                    p.circle_filled(c, 3.0, theme::accent());
                    (theme::STRONG, false)
                }
                "cancelled" | "canceled" => {
                    p.text(c, Align2::CENTER_CENTER, ic::TODO_DROPPED, FontId::proportional(ui_sz), theme::FAINT);
                    (theme::FAINT, true)
                }
                _ => {
                    p.text(c, Align2::CENTER_CENTER, ic::TODO_OPEN, FontId::proportional(ui_sz), theme::FAINT);
                    (theme::TEXT, false)
                }
            };
            let mut rt = RichText::new(t.content.trim()).size(ui_sz).color(text_col);
            if strike {
                rt = rt.strikethrough();
            }
            ui.add(Label::new(rt).wrap().selectable(true));
        });
    }
}

/// Which of LLM Panel's own tools a call is, if it is one (called by name, or through jcode's
/// `mcp` tool).
fn panel_tool(s: &Step) -> Option<&str> {
    match s.name.strip_prefix("mcp__").and_then(|r| r.split_once("__")) {
        Some((server, tool)) if server == plan::SERVER => Some(tool),
        Some(_) => None,
        None if s.name == "mcp" && s.input["server"].as_str() == Some(plan::SERVER) => s.input["tool"].as_str().map(|t| mcp::call_tool(plan::SERVER, t)),
        None => None,
    }
}

/// Which of LLM Panel's questions a call is, if it is one.
fn panel_kind(s: &Step) -> Option<QuestionKind> {
    match panel_tool(s)? {
        plan::ASK_TOOL => Some(QuestionKind::Ask),
        plan::PLAN_TOOL => Some(QuestionKind::Plan),
        _ => None,
    }
}

/// A screenshot's small copy as a picture in its step, at most `max_h` high (read once, kept
/// small).
fn shot_thumb(ui: &mut Ui, path: &str, max_h: f32) {
    let id = Id::unique(("shot-thumb", path));
    let tex = match ui.ctx().data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        Some(t) => t,
        None => {
            let t = image::open(path).ok().map(|img| {
                let img = img.to_rgba8();
                let f = (960.0 / img.width() as f32).min(540.0 / img.height() as f32).min(1.0);
                let img = image::imageops::thumbnail(&img, ((img.width() as f32 * f) as u32).max(1), ((img.height() as f32 * f) as u32).max(1));
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                ui.ctx().load_texture(format!("shot:{path}"), ci, egui::TextureOptions::LINEAR)
            });
            ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
            t
        }
    };
    if let Some(t) = tex {
        let size = t.size_vec2();
        let scale = (ui.available_width() / size.x).min(max_h / size.y).min(1.0);
        ui.add(egui::Image::new(&t).fit_to_exact_size(size * scale).corner_radius(theme::R));
    }
}

/// A call's own arguments (jcode's `mcp` tool carries them in `arguments`).
fn call_args(s: &Step) -> &Value {
    if s.name == "mcp" { &s.input["arguments"] } else { &s.input }
}

/// What the agent was told: the call's result, or the user's answer while it's on its way.
fn told(s: &Step) -> &str {
    match s.output.trim() {
        "" => s.reply.as_deref().unwrap_or(""),
        out => out,
    }
}

/// What the plan card needs from the screen.
struct PlanCard {
    /// The mode an approved plan is built in.
    build: ApprovalMode,
    /// The step whose approved plan waits for Review mode's snapshot.
    snapshot: Option<String>,
}

/// One of LLM Panel's own tools. While it waits, a question is a card with its options and a plan
/// is a card with Build it and Keep planning (what's typed in the composer answers either);
/// afterwards, a row with what the user said.
fn panel_step(ui: &mut Ui, i: usize, s: &Step, kind: QuestionKind, md: &mut Md, sizes: (f32, f32, f32), card: &PlanCard, acts: &mut Vec<A>) {
    if s.ask.is_some() {
        ui.add_space(6.0);
    }
    match (&s.ask, kind) {
        (Some(ask), QuestionKind::Ask) => question_card(ui, i, ask, md, sizes, acts),
        (Some(ask), QuestionKind::Plan) => plan_card(ui, i, ask, md, sizes, card.build, acts),
        (None, QuestionKind::Ask) => answered_question(ui, s, sizes),
        (None, QuestionKind::Plan) => answered_plan(ui, i, s, md, sizes, card.snapshot.as_deref() == Some(s.call_id.as_str()), acts),
    }
}

/// The frame of the question and plan cards: the approval card's, in the accent.
fn ask_frame(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::accent(), 0.5)))
        .corner_radius(CornerRadius::same(theme::R_BOX))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            add(ui);
        });
}

/// A card's title line: its icon in the accent, then the title.
fn ask_title(ui: &mut Ui, glyph: &str, title: &str, ui_sz: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add(Label::new(RichText::new(glyph).size(ui_sz + 2.0).color(theme::accent())).selectable(false));
        ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz + 0.5)).color(theme::STRONG)).selectable(false));
    });
}

/// The agent's question: a button per option (with its number key); an answer in words goes in
/// the composer.
fn question_card(ui: &mut Ui, i: usize, ask: &Ask, md: &mut Md, sizes: (f32, f32, f32), acts: &mut Vec<A>) {
    let (body, ui_sz, small) = sizes;
    ask_frame(ui, |ui| {
        ask_title(ui, ic::QUESTION, "The agent asks", ui_sz);
        md.show(ui, &ask.text, theme::TEXT);
        if !ask.options.is_empty() {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (n, opt) in ask.options.iter().enumerate() {
                if option_btn(ui, n + 1, opt, body - 0.5, small).clicked() {
                    acts.push(A::Choose(i, n));
                }
            }
            ui.add_space(2.0);
        }
        let hint = match ask.options.len() {
            0 => "Type your answer below and press Enter.".to_string(),
            1 => "Press 1, or type your own answer below.".to_string(),
            2 => "Press 1 or 2, or type your own answer below.".to_string(),
            n => format!("Press 1 to {n}, or type your own answer below."),
        };
        ui.add(Label::new(RichText::new(hint).size(small).color(theme::FAINT)).selectable(false));
    });
}

/// An option of a question: its number key, then its text (wrapped).
fn option_btn(ui: &mut Ui, n: usize, text: &str, size: f32, small: f32) -> egui::Response {
    let w = ui.available_width();
    let g = ui.painter().layout(text.to_string(), FontId::proportional(size), theme::TEXT, w - 58.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, (g.size().y + 18.0).max(38.0)), Sense::click());
    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let tint = theme::accent();
    let (fill, line) = if hot {
        (theme::mix(theme::SURFACE, tint, if down { 0.10 } else { 0.16 }), theme::mix(theme::BORDER_STRONG, tint, 0.7))
    } else {
        (theme::RAISED, theme::BORDER_STRONG)
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(theme::R), fill);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
    let cap = egui::Rect::from_center_size(egui::pos2(rect.left() + 22.0, rect.top() + 19.0), vec2(22.0, 20.0));
    p.rect_filled(cap, CornerRadius::same(5), if hot { theme::mix(theme::RAISED, tint, 0.3) } else { theme::SURFACE });
    p.rect_stroke(cap, CornerRadius::same(5), Stroke::new(1.0, if hot { theme::mix(theme::BORDER_STRONG, tint, 0.6) } else { theme::BORDER_STRONG }), StrokeKind::Inside);
    p.text(cap.center(), Align2::CENTER_CENTER, n.to_string(), FontId::monospace(small - 0.5), if hot { theme::STRONG } else { theme::MUTED });
    let col = if hot { theme::STRONG } else { theme::TEXT };
    p.galley(egui::pos2(rect.left() + 44.0, rect.top() + 9.0 + (rect.height() - 18.0 - g.size().y) / 2.0), g, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The agent's plan, with the mode to build it in, Build it and Keep planning.
fn plan_card(ui: &mut Ui, i: usize, ask: &Ask, md: &mut Md, sizes: (f32, f32, f32), build: ApprovalMode, acts: &mut Vec<A>) {
    let (_, ui_sz, small) = sizes;
    ask_frame(ui, |ui| {
        ask_title(ui, ic::PLAN, "The agent's plan", ui_sz);
        Frame::new()
            .fill(theme::mix(theme::BG, theme::SURFACE, 0.35))
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(theme::R))
            .inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 10 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                md.show(ui, &ask.text, theme::TEXT);
            });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add(Label::new(RichText::new("Build in").size(small).color(theme::MUTED)).selectable(false));
            ui.add_space(4.0);
            for (n, m) in ApprovalMode::BUILD.into_iter().enumerate() {
                let (name, line) = mode_text(m);
                if mode_pill(ui, m, m == build, small).on_hover_text(format!("{name} mode: {line} (key {})", n + 1)).clicked() {
                    acts.push(A::BuildIn(m));
                }
            }
        });
        ui.add(Label::new(RichText::new(mode_text(build).1).size(small).color(theme::FAINT)).wrap().selectable(false));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if choice_btn(ui, &format!("{}  Build it", ic::BUILD), "Y", true, ui_sz).on_hover_text(format!("Leave Plan mode and build this in {} mode", mode_text(build).0)).clicked() {
                acts.push(A::Build(i));
            }
            if choice_btn(ui, "Keep planning", "N", false, ui_sz).on_hover_text("Send the plan back. What you type below goes with it; with nothing typed, the agent waits for your next message.").clicked() {
                acts.push(A::KeepPlanning(i));
            }
            ui.add_space(4.0);
            ui.add(Label::new(RichText::new("Or type what to change below.").size(small).color(theme::FAINT)).selectable(false));
        });
    });
}

/// A mode on the plan card: its icon and name, in its colour when picked.
fn mode_pill(ui: &mut Ui, m: ApprovalMode, on: bool, small: f32) -> egui::Response {
    let (glyph, tint) = mode_look(m);
    let tint = tint.unwrap_or(theme::MUTED);
    let label = format!("{glyph}  {}", mode_text(m).0);
    let g = ui.painter().layout_no_wrap(label, FontId::proportional(small), theme::TEXT);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 26.0), Sense::click());
    let hot = resp.hovered();
    let (fill, line, fg) = if on {
        (theme::mix(theme::SURFACE, tint, if hot { 0.30 } else { 0.22 }), theme::mix(theme::BORDER_STRONG, tint, 0.75), theme::mix(theme::STRONG, tint, 0.3))
    } else {
        (if hot { theme::HOVER } else { theme::RAISED }, theme::BORDER_STRONG, if hot { theme::TEXT } else { theme::MUTED })
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(13), fill);
    p.rect_stroke(rect, CornerRadius::same(13), Stroke::new(1.0, line), StrokeKind::Inside);
    p.galley_with_override_text_color(rect.center() - g.size() / 2.0, g, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A line of Markdown as plain text: no heading, quote or list marker, emphasis or code ticks.
fn plain_line(line: &str) -> String {
    let l = line.trim().trim_start_matches(['#', '>', ' ']);
    let l = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).or_else(|| l.strip_prefix("+ ")).unwrap_or(l);
    let l = match l.split_once(". ") {
        Some((n, rest)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => rest,
        _ => l,
    };
    l.replace("**", "").replace("__", "").replace('`', "").trim().to_string()
}

/// What a plan's row shows: its first line that says something, as plain text. Headings ("## Goal")
/// and short labels ("Plan:") are passed over when a line with content follows.
fn plan_gist(plan: &str) -> String {
    let mut label = None;
    for line in plan.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("```")) {
        let text = plain_line(line);
        let short_label = text.ends_with(':') && text.split_whitespace().count() <= 4;
        if text.is_empty() || line.starts_with('#') || short_label {
            label = label.or(Some(text).filter(|t| !t.is_empty()));
            continue;
        }
        return text;
    }
    label.unwrap_or_default()
}

/// A question the user answered (or didn't): the question, then the answer under it.
fn answered_question(ui: &mut Ui, s: &Step, sizes: (f32, f32, f32)) {
    let (_, ui_sz, small) = sizes;
    let question = call_args(s)["question"].as_str().unwrap_or("").trim();
    let answer = plan::answer_in(told(s));
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (r, _) = ui.allocate_exact_size(vec2(16.0, ui_sz + 6.0), Sense::hover());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, ic::QUESTION, FontId::proportional(15.0), theme::MUTED);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(2.0);
            ui.add(Label::new(RichText::new(question).size(ui_sz).color(theme::MUTED)).wrap().selectable(true));
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                match answer {
                    Some(a) => {
                        ui.add(Label::new(RichText::new(ic::STEER).size(small + 1.0).color(theme::accent())).selectable(false));
                        ui.add(Label::new(RichText::new(a).size(ui_sz).color(theme::STRONG)).wrap().selectable(true));
                    }
                    None => {
                        let what = if s.finished() { "Not answered" } else { "Waiting for an answer" };
                        ui.add(Label::new(RichText::new(what).size(small).color(theme::FAINT)).selectable(false));
                    }
                }
            });
        });
    });
}

/// A plan the user approved or sent back (or that was closed): a row that opens to the plan, with
/// what the user said under it.
fn answered_plan(ui: &mut Ui, i: usize, s: &Step, md: &mut Md, sizes: (f32, f32, f32), snapshot: bool, acts: &mut Vec<A>) {
    let (_, ui_sz, small) = sizes;
    let plan_text = call_args(s)["plan"].as_str().unwrap_or("").trim();
    let result = told(s);
    let first = plan_gist(plan_text);
    let (status, col) = match plan::approved_in(result) {
        Some(m) if snapshot => (format!("Approved · taking a snapshot for {}", mode_text(m).0), theme::FAINT),
        Some(m) => (format!("Approved · built in {} mode", mode_text(m).0), theme::mix(theme::OK, theme::TEXT, 0.25)),
        None if result.starts_with(plan::KEEP) => ("Sent back".to_string(), theme::MUTED),
        None if result.starts_with(plan::NOT_PLANNING) => ("Not in Plan mode: not reviewed".to_string(), theme::FAINT),
        None if s.finished() => ("Not answered".to_string(), theme::FAINT),
        None => ("Waiting".to_string(), theme::FAINT),
    };
    let expandable = !plan_text.is_empty();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), if expandable { Sense::click() } else { Sense::hover() });
    let hot = expandable && resp.hovered();
    if hot {
        ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), CornerRadius::same(theme::R), theme::mix(theme::BG, theme::SURFACE, 0.75));
    }
    let p = ui.painter().clone();
    let y = rect.center().y;
    p.text(egui::pos2(rect.left() + 9.0, y), Align2::CENTER_CENTER, ic::PLAN, FontId::proportional(15.0), theme::MUTED);
    let mut x_right = rect.right() - 4.0;
    if expandable {
        let g = p.layout_no_wrap((if s.open { icon::DOWN } else { icon::RIGHT }).to_string(), FontId::proportional(11.0), if hot { theme::TEXT } else { theme::FAINT });
        x_right -= g.size().x;
        p.galley(egui::pos2(x_right, y - g.size().y / 2.0), g, theme::FAINT);
        x_right -= 10.0;
    }
    if snapshot {
        x_right -= 14.0;
        ui.put(egui::Rect::from_center_size(egui::pos2(x_right + 7.0, y), vec2(14.0, 14.0)), egui::Spinner::new().size(12.0).color(theme::MUTED));
        x_right -= 8.0;
    }
    let sg = p.layout_no_wrap(status, FontId::proportional(small), col);
    x_right -= sg.size().x;
    p.galley(egui::pos2(x_right, y - sg.size().y / 2.0), sg, col);
    let left = rect.left() + 26.0;
    let vg = p.layout_no_wrap("Plan".to_string(), FontId::proportional(ui_sz), theme::MUTED);
    let vw = vg.size().x;
    p.galley(egui::pos2(left, y - vg.size().y / 2.0), vg, theme::MUTED);
    if !first.is_empty() {
        let room = (x_right - 12.0 - (left + vw + 8.0)).max(20.0);
        let tg = theme::elided(ui, &first, FontId::proportional(ui_sz), theme::TEXT, room);
        p.galley(egui::pos2(left + vw + 8.0, y - tg.size().y / 2.0), tg, theme::TEXT);
    }
    if expandable && resp.clicked() {
        acts.push(A::Toggle(i));
    }
    if let Some(f) = plan::feedback_in(result) {
        ui.horizontal_top(|ui| {
            ui.add_space(26.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add(Label::new(RichText::new(ic::STEER).size(small + 1.0).color(theme::accent())).selectable(false));
            ui.add(Label::new(RichText::new(f).size(ui_sz).color(theme::STRONG)).wrap().selectable(true));
        });
    }
    if s.open && expandable {
        Frame::new().inner_margin(Margin { left: 26, right: 0, top: 2, bottom: 6 }).show(ui, |ui| {
            Frame::new()
                .fill(theme::mix(theme::BG, theme::SURFACE, 0.35))
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(CornerRadius::same(theme::R))
                .inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 10 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    md.show(ui, plan_text, theme::TEXT);
                });
        });
    }
}

/// The inline yes/no card for a permission request.
fn approval_card(ui: &mut Ui, i: usize, s: &Step, project: Option<&str>, sizes: (f32, f32, f32), acts: &mut Vec<A>) {
    let (_, ui_sz, small) = sizes;
    let kind = s.kind();
    let shot = panel_tool(s) == Some(plan::SHOT_TOOL);
    let title = match kind {
        _ if shot => "Allow a screenshot of your screen?".to_string(),
        Kind::Edit | Kind::Patch => "Allow this edit?".to_string(),
        Kind::Write if s.diff.as_ref().is_some_and(|d| d.created) => "Allow creating this file?".to_string(),
        Kind::Write => "Allow overwriting this file?".to_string(),
        Kind::Run => "Allow this command?".to_string(),
        Kind::Mcp => match crate::mcp::split_tool(&s.name).or_else(|| {
            let server = s.input["server"].as_str()?;
            Some((crate::mcp::call_tool(server, s.input["tool"].as_str()?).to_string(), server.to_string()))
        }) {
            Some((tool, server)) => format!("Allow {tool} from the {server} MCP server?"),
            None => "Allow this MCP call?".to_string(),
        },
        _ => format!("Allow {}?", s.name),
    };
    // only edits (all of them) and one exact command can be allowed for good, and not when the
    // call asks despite the mode
    let always_tip = AlwaysRule::for_call(&s.name, &s.input).filter(|_| s.reason.is_none()).map(|r| match r {
        AlwaysRule::Edits => "Don't ask again for edits in this session",
        AlwaysRule::Command { .. } => "Don't ask again for this exact command in this session",
        AlwaysRule::McpTool { .. } if shot => "Don't ask again for screenshots in this session",
        AlwaysRule::McpTool { .. } => "Don't ask again for this MCP tool in this session",
    });
    Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::WARN, 0.45)))
        .corner_radius(CornerRadius::same(theme::R_BOX))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(Label::new(RichText::new(ic::ASK).size(ui_sz + 2.0).color(theme::WARN)).selectable(false));
                ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz + 0.5)).color(theme::STRONG)).selectable(false));
            });
            let path = s.input["file_path"].as_str().map(|p| shown_path(p, project)).unwrap_or_default();
            let cmd = s.input["command"].as_str().unwrap_or("");
            let repeats = (!path.is_empty() && s.description.contains(&path)) || (!cmd.is_empty() && s.description.contains(cmd));
            if !s.description.trim().is_empty() && !repeats {
                ui.add(Label::new(RichText::new(s.description.trim()).size(ui_sz).color(theme::TEXT)).wrap().selectable(true));
            }
            if shot {
                let delay = call_args(s)["delay_seconds"].as_f64().filter(|d| *d >= 1.0).map(|d| format!(" It's taken {d:.0} s after you allow it.")).unwrap_or_default();
                let what = format!("The agent will see everything on your screen, every monitor included.{delay}");
                ui.add(Label::new(RichText::new(what).size(ui_sz).color(theme::TEXT)).wrap().selectable(false));
            }
            if let Some(why) = &s.reason {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(Label::new(RichText::new(icon::WARNING).size(small + 1.0).color(theme::WARN)).selectable(false));
                    ui.add(Label::new(RichText::new(why).size(small).color(theme::mix(theme::TEXT, theme::WARN, 0.45))).wrap().selectable(true));
                });
            }
            match (&s.diff, kind) {
                (Some(d), _) if !d.lines.is_empty() => {
                    if !path.is_empty() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add(Label::new(RichText::new(&path).font(FontId::monospace(small)).color(theme::TEXT)).selectable(true));
                            counts(ui, d, small);
                        });
                    }
                    ui.spacing_mut().item_spacing.y = 10.0;
                    diff_block(ui, d, 400, true, small);
                }
                (_, Kind::Run) => {
                    let cwd = project.map(tilde).unwrap_or_default();
                    mono_block(ui, Id::unique(("approve-cmd", &s.call_id)), &format!("$ {cmd}"), 40, true, false, small + 0.5, 0);
                    if !cwd.is_empty() {
                        ui.add(Label::new(RichText::new(format!("in {cwd}")).size(small).color(theme::FAINT)).selectable(false));
                    }
                }
                _ if shot => {}
                _ if !s.input.is_null() => {
                    let text = serde_json::to_string_pretty(&s.input).unwrap_or_default();
                    mono_block(ui, Id::unique(("approve-input", &s.call_id)), &text, 24, false, false, small, 0);
                }
                _ => {}
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if choice_btn(ui, "Allow", "Y", true, ui_sz).clicked() {
                    acts.push(A::Answer(i, PermissionDecision::Allow));
                }
                if let Some(tip) = always_tip {
                    if choice_btn(ui, "Always allow", "A", false, ui_sz).on_hover_text(tip).clicked() {
                        acts.push(A::Answer(i, PermissionDecision::AllowAlways));
                    }
                }
                if choice_btn(ui, "Deny", "N", false, ui_sz).clicked() {
                    acts.push(A::Answer(i, PermissionDecision::Deny));
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn edit_diff_uses_the_file_when_the_edit_applies() {
        let dir = std::env::temp_dir().join(format!("llm-panel-code-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.rs"), "one\ntwo\nthree\nfour\nfive\nsix\nseven\n").unwrap();
        let input = json!({"file_path": "a.rs", "edits": [{"old_string": "four\n", "new_string": "FOUR\nfour and a half\n"}]});
        let d = diff_for("edit", &input, Some(dir.to_str().unwrap())).unwrap();
        assert!(d.exact);
        assert_eq!((d.added, d.removed), (2, 1));
        assert_eq!(d.lines[0].text, "@@ -1,7 +1,8 @@");
        let del = d.lines.iter().find(|l| l.kind == DKind::Del).unwrap();
        assert_eq!((del.old, del.text.as_str()), (Some(4), "four"));
        // an edit that no longer applies falls back to its own text
        let stale = json!({"file_path": "a.rs", "old_string": "nine", "new_string": "ten"});
        let d = diff_for("edit", &stale, Some(dir.to_str().unwrap())).unwrap();
        assert!(!d.exact);
        assert_eq!((d.added, d.removed), (1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_of_a_new_file_is_all_additions() {
        let d = diff_for("write", &json!({"file_path": "/nonexistent/x/new.txt", "content": "a\nb\n"}), None).unwrap();
        assert!(d.created);
        assert_eq!((d.added, d.removed), (2, 0));
    }

    #[test]
    fn output_is_cleaned() {
        assert_eq!(clean_output("\u{1b}[1;32mok\u{1b}[0m\tdone\r\n"), "ok    done\n");
        assert_eq!(clean_output("10%\r50%\r100%\n"), "100%\n");
    }

    #[test]
    fn long_output_keeps_head_and_tail() {
        let mut s = Step::new("c".into(), "bash".into());
        let line = "x".repeat(99) + "\n";
        for _ in 0..8000 {
            s.push_output(&line);
        }
        assert!(s.output.len() <= OUTPUT_CAP);
        assert!(s.dropped > 0);
        assert!(s.output.starts_with('x') && s.output.ends_with('\n'));
    }

    #[test]
    fn paths_are_shown_short() {
        assert_eq!(shown_path("/p/src/a.rs", Some("/p")), "src/a.rs");
        assert_eq!(shown_path("src/a.rs", Some("/p")), "src/a.rs");
        assert!(same_dir("/p/", "/p"));
    }

    fn screen() -> CodeScreen {
        CodeScreen::new(egui::Context::default(), vec![], &BTreeMap::new(), &BTreeMap::new())
    }

    fn step(name: &str, input: Value, state: StepState) -> Item {
        let mut s = Step::new(format!("c-{name}"), name.into());
        s.input = input;
        s.state = state;
        Item::Step(Box::new(s))
    }

    fn changed(path: &str) -> review::Change {
        review::Change { path: path.into(), kind: review::ChangeKind::Modified, before: review::Content::Text("a\n".into()), after: review::Content::Text("b\n".into()), can_reject: true }
    }

    #[test]
    fn files_the_agents_edits_name_are_found_relative_to_the_project() {
        let p = "/home/u/proj";
        let rel = |f| project_relative(p, f);
        assert_eq!(rel("src/a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(rel("./src/../src/a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(rel("/home/u/proj/b.txt").as_deref(), Some("b.txt"));
        assert_eq!(rel("/home/u/other/b.txt"), None);
        assert_eq!(rel("../other/b.txt"), None);
        assert_eq!(rel("/home/u/proj"), None);
        let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-x\n+y\n*** Add File: /home/u/proj/new.txt\n+hi\n*** Delete File: old.txt\n*** Update File: src/c.rs\n*** Move to: src/d.rs\n*** End Patch";
        let named = |item: Item| match item {
            Item::Step(s) => files_named(&s, p),
            _ => unreachable!(),
        };
        assert_eq!(named(step("apply_patch", json!({"patch_text": patch}), StepState::Done)), ["src/a.rs", "new.txt", "old.txt", "src/c.rs", "src/d.rs"]);
        assert!(named(step("write", json!({"file_path": "/etc/passwd", "content": ""}), StepState::Done)).is_empty());
        assert!(named(step("bash", json!({"command": "touch x"}), StepState::Done)).is_empty());
    }

    #[test]
    fn review_marks_files_changed_while_the_terminal_was_used() {
        let mut c = screen();
        c.review.project = Some("/home/u/proj".into());
        let finish = |c: &mut CodeScreen| {
            let rows = vec![Row::new(changed("src/a.rs")), Row::new(changed("notes.txt")), Row::new(changed("denied.rs"))];
            c.job_done(Job::Finish, JobDone { result: Ok(()), done: vec![], rows });
        };
        let yours = |c: &CodeScreen| c.review.rows.iter().filter(|r| r.yours).map(|r| r.change.path.clone()).collect::<Vec<_>>();
        let task = |c: &mut CodeScreen, during: &dyn Fn(&mut CodeScreen)| {
            c.arm_review();
            during(c);
            c.review.armed = false;
            c.note_review_task();
            finish(c);
        };

        // a task without the terminal: nothing is marked
        task(&mut c, &|c| c.items.push(step("edit", json!({"file_path": "src/a.rs", "old_string": "a", "new_string": "b"}), StepState::Done)));
        assert!(yours(&c).is_empty());

        // Enter in the terminal during the next one: the files the agent's edits didn't name are
        // marked (a denied edit isn't the agent's change)
        task(&mut c, &|c| {
            c.items.push(step("edit", json!({"file_path": "/home/u/proj/denied.rs", "old_string": "a", "new_string": "b"}), StepState::Denied));
            c.term.send_text("echo mine > notes.txt\n");
        });
        assert_eq!(yours(&c), ["notes.txt", "denied.rs"]);
        // rejecting one of them asks first
        c.acts.push(A::RejectAsk("notes.txt".into()));
        c.apply(&test_env());
        assert_eq!(c.review.confirm_reject.as_deref(), Some("notes.txt"));
        assert!(c.review.jobs.is_empty(), "nothing is rejected before the yes");

        // typing without Enter isn't use; a list emptied by accepting or rejecting starts afresh
        c.job_done(Job::List, JobDone { result: Ok(()), done: vec![], rows: vec![] });
        assert_eq!(c.review.confirm_reject, None);
        task(&mut c, &|c| c.term.send_text("ls"));
        assert!(yours(&c).is_empty());
    }

    #[test]
    fn events_build_the_transcript() {
        let mut c = screen();
        c.session = Some("s".into());
        c.running = true;
        let sid = || "s".to_string();
        c.on_event(Ev::ReasoningDelta { session_id: sid(), text: "hmm".into() });
        c.on_event(Ev::TextDelta { session_id: sid(), text: "Hel".into(), message_id: Some("m".into()) });
        c.on_event(Ev::TextDelta { session_id: sid(), text: "lo".into(), message_id: Some("m".into()) });
        c.on_event(Ev::ToolStart { session_id: sid(), call_id: "c1".into(), name: "bash".into() });
        c.on_event(Ev::ToolInputDelta { session_id: sid(), call_id: "c1".into(), delta: "{\"command\":".into() });
        c.on_event(Ev::ToolInputDelta { session_id: sid(), call_id: String::new(), delta: "\"ls\"}".into() });
        c.on_event(Ev::PermissionRequest { session_id: sid(), request_id: "r".into(), tool_name: "bash".into(), description: "Run ls".into(), call_id: None, input: None, reason: None });
        assert_eq!(c.waiting(), Some(2));
        // events for another session are ignored
        c.on_event(Ev::TextDelta { session_id: "other".into(), text: "x".into(), message_id: None });
        assert_eq!(c.items.len(), 3);
        c.answer(2, PermissionDecision::Allow);
        assert_eq!(c.waiting(), None);
        c.on_event(Ev::ToolExec { session_id: sid(), call_id: "c1".into(), name: "bash".into() });
        c.on_event(Ev::ToolOutputDelta { session_id: sid(), call_id: "c1".into(), delta: "a\n".into() });
        c.on_event(Ev::ToolDone { session_id: sid(), call_id: "c1".into(), name: "bash".into(), output: "b\n".into(), error: None });
        let Item::Step(s) = &c.items[2] else { panic!() };
        assert_eq!((s.state, s.output.as_str(), s.input["command"].as_str()), (StepState::Done, "a\nb\n", Some("ls")));
        let Item::Text { text, .. } = &c.items[1] else { panic!() };
        assert_eq!(text, "Hello");
        c.on_event(Ev::TurnDone { session_id: sid(), success: Some(true), stop_reason: None });
        assert!(!c.running);
        assert!(matches!(c.items.last(), Some(Item::End { ok: true, steps: 1, .. })));
    }

    #[test]
    fn search_counts_come_from_agentgreps_header() {
        let real = "query: def line_total\nmatches: 1 in 1 files\n\ninvoice.py\n  symbols: 6 total, 1 matched, 5 other\n    - function line_total @ 4-8\n";
        assert_eq!(search_count(real), 1);
        assert_eq!(search_count("a.py:3: x\nb.py:9: x\n"), 2);
        assert_eq!(search_count(""), 0);
    }

    #[test]
    fn compact_refusals_are_said_plainly() {
        let real = "**Context Status:**\n• Messages: 34 (active), 34 (total history)\n• Token usage: ~25k (estimate ~25k) / 262k (9.6%)\n• Has summary: no\n• Compacting: no\n\n⚠ **Cannot compact:** Context usage too low (9.6%) - nothing to compact";
        assert_eq!(compact_refusal(real).as_deref(), Some("Nothing to compact yet: the session uses only 9.6% of the context."));
        let few = "⚠ **Cannot compact:** Not enough messages to compact (have 4, need more than 10)";
        assert_eq!(compact_refusal(few).as_deref(), Some("Not enough messages to compact (have 4, need more than 10)"));
        assert_eq!(compact_refusal("model not found"), None);
    }

    /// An engine that only records what the screen sends it.
    struct Recorder(std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>);

    impl agent::Backend for Recorder {
        fn name(&self) -> &'static str {
            "recorder"
        }
        fn run(self: Box<Self>, link: agent::Link) {
            while let Ok(c) = link.recv() {
                self.0.lock().unwrap().push(c);
            }
        }
    }

    fn recorded() -> (CodeScreen, std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>) {
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let mut c = screen();
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), crate::repaint::Repaint::default()));
        c.server = Some("recorder".into());
        (c, log)
    }

    /// The commands recorded so far, once `n` have arrived.
    fn sent(log: &std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>, n: usize) -> Vec<Cmd> {
        let t0 = Instant::now();
        while log.lock().unwrap().len() < n && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        log.lock().unwrap().clone()
    }

    fn msg(role: &str, content: &str) -> HistoryMessage {
        HistoryMessage::new(role, content, None)
    }

    #[test]
    fn the_gate_input_is_what_the_card_shows() {
        let dir = std::env::temp_dir().join(format!("lp-card-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        let mut c = screen();
        c.project = Some(dir.to_string_lossy().into_owned());
        c.session = Some("s".into());
        c.running = true;
        c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: "c1".into(), name: "edit".into() });
        // jcode's own stream may lag or differ: the gate's copy wins
        let input = serde_json::json!({"file_path": "a.txt", "edits": [{"old_string": "two", "new_string": "2"}], "intent": "Use digits"});
        c.on_event(Ev::PermissionRequest { session_id: "s".into(), request_id: "gate-1".into(), tool_name: "edit".into(), description: "Use digits".into(), call_id: Some("c1".into()), input: Some(input), reason: None });
        let Item::Step(s) = &c.items[0] else { panic!() };
        assert_eq!(s.state, StepState::Waiting);
        let d = s.diff.as_ref().expect("diff from the gate input");
        assert!(d.exact && d.added == 1 && d.removed == 1);
        // refused for it (the task was stopped) while the card was up
        c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: "c1".into(), name: "edit".into(), output: String::new(), error: Some("Blocked: stopped".into()) });
        let Item::Step(s) = &c.items[0] else { panic!() };
        assert_eq!((s.state, s.decision), (StepState::Denied, None));
        assert_eq!(c.waiting(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cards_answer_for_their_own_step() {
        let (mut c, log) = recorded();
        c.session = Some("s".into());
        c.running = true;
        for (id, cmd) in [("c1", "ls"), ("c2", "pwd")] {
            c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: id.into(), name: "bash".into() });
            let input = serde_json::json!({ "command": cmd });
            c.on_event(Ev::PermissionRequest { session_id: "s".into(), request_id: format!("r-{id}"), tool_name: "bash".into(), description: String::new(), call_id: Some(id.into()), input: Some(input), reason: None });
        }
        assert_eq!(c.waiting(), Some(0), "the keys answer the oldest card");
        c.answer(1, PermissionDecision::Deny);
        let got = sent(&log, 1);
        assert_eq!(got[0], Cmd::PermissionResponse { session_id: "s".into(), request_id: "r-c2".into(), decision: PermissionDecision::Deny });
        assert_eq!(c.waiting(), Some(0));
    }

    #[test]
    fn plan_shows_under_its_newest_update() {
        let mut c = screen();
        c.session = Some("s".into());
        for id in ["t1", "t2"] {
            c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: id.into(), name: "todo".into() });
            c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: id.into(), name: "todo".into(), output: "ok".into(), error: None });
        }
        let todos = vec![
            TodoItem { content: "Read".into(), status: "completed".into(), id: "1".into() },
            TodoItem { content: "Fix".into(), status: "in_progress".into(), id: "2".into() },
        ];
        c.on_event(Ev::TodoState { session_id: "s".into(), state: agent::TodoSnapshot { todos } });
        let steps: Vec<&Step> = c.items.iter().filter_map(|it| if let Item::Step(s) = it { Some(s.as_ref()) } else { None }).collect();
        assert!(steps[0].todos.is_none() && !steps[0].open);
        assert_eq!(steps[1].todos.as_ref().map(Vec::len), Some(2));
        assert!(steps[1].open && has_details(steps[1]));
    }

    #[test]
    fn rewind_keeps_the_user_and_assistant_rows_before_the_last_message() {
        let (mut c, log) = recorded();
        c.session = Some("s".into());
        c.hist.push_back(Hist::Rewind);
        let mut tool = msg("tool", "out");
        tool.tool = Some(agent::HistoryTool { id: "c1".into(), name: "bash".into(), input: serde_json::json!({"command": "ls"}), background: None });
        let history = vec![msg("user", "first"), tool.clone(), msg("assistant", "done"), msg("user", "second"), tool, msg("assistant", "ok")];
        c.on_event(Ev::History { session_id: "s".into(), messages: history });
        let got = sent(&log, 2);
        assert_eq!(got[0], Cmd::Rewind { session_id: "s".into(), message_index: 2 });
        assert_eq!(got[1], Cmd::GetHistory { session_id: "s".into() });
        assert_eq!(c.input, "second", "the removed message goes back to the composer");
        assert_eq!(c.msg_count, 6);
    }

    #[test]
    fn think_is_applied_before_the_next_message() {
        let (mut c, log) = recorded();
        let env = Env {
            status: Status::Ready,
            n_ctx: 262_144,
            model_name: "m".into(),
            model_id: "qwen4-unbound".into(),
            sizes: (14.0, 13.0, 12.0),
            sidebar_open: true,
            port: 8080,
            remote: false,
            think: Effort::Off,
            memory: false,
        };
        c.sync_env(&env);
        c.project = Some("/tmp".into());
        c.input = "go".into();
        c.send(&env);
        assert_eq!(sent(&log, 1)[0], Cmd::CreateSession { working_dir: Some("/tmp".into()) });
        let info = SessionInfo { session_id: "s".into(), title: None, working_dir: Some("/tmp".into()), status: "idle".into(), updated_at_ms: None };
        c.on_event(Ev::Attached { session: info });
        let got = sent(&log, 4);
        // the gate's approval mode comes first
        assert_eq!(got[1], Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Ask });
        assert_eq!(got[2], Cmd::SetReasoningEffort { session_id: "s".into(), effort: "none".into() });
        assert_eq!(got[3], Cmd::SendMessage { session_id: "s".into(), content: "go".into(), images: vec![] });
        assert_eq!(c.title.as_deref(), Some("go"));
        // unchanged: nothing more to say; the server's context reaches the engine
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.input = "again".into();
        c.send(&env);
        let got = sent(&log, 6);
        assert_eq!(got[4], Cmd::GetHistory { session_id: "s".into() });
        assert_eq!(got[5], Cmd::SendMessage { session_id: "s".into(), content: "again".into(), images: vec![] });
        assert_eq!(c.n_ctx.load(Ordering::Relaxed), 262_144);
        // a remote profile can't run the agent
        assert!(!c.model_ok(&Env { remote: true, ..env }));
    }

    /// The (session, reasoning effort) pairs sent from the last message up to the one that says
    /// `text`, once that one is sent.
    fn efforts_sent(log: &std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>, text: &str) -> Vec<(String, String)> {
        let t0 = Instant::now();
        loop {
            let all = log.lock().unwrap().clone();
            if let Some(end) = all.iter().position(|c| matches!(c, Cmd::SendMessage { content, .. } if content == text)) {
                let start = all[..end].iter().rposition(|c| matches!(c, Cmd::SendMessage { .. })).map_or(0, |i| i + 1);
                return all[start..end]
                    .iter()
                    .filter_map(|c| if let Cmd::SetReasoningEffort { session_id, effort } = c { Some((session_id.clone(), effort.clone())) } else { None })
                    .collect();
            }
            assert!(t0.elapsed() < Duration::from_secs(5), "{text:?} was never sent");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn each_think_level_reaches_jcode() {
        let (mut c, log) = recorded();
        let env = test_env();
        // the reasoning efforts sent from the last message up to the one that says `text`
        let efforts_before = |text: &str| -> Vec<String> { efforts_sent(&log, text).into_iter().map(|(_, e)| e).collect() };
        let say = |c: &mut CodeScreen, think: Effort, text: &str| {
            c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
            c.sync_env(&Env { think, ..test_env() });
            c.input = text.into();
            c.send(&env);
        };
        c.sync_env(&env);
        c.project = Some("/tmp".into());
        c.input = "go".into();
        c.send(&env);
        let info = SessionInfo { session_id: "s".into(), title: None, working_dir: Some("/tmp".into()), status: "idle".into(), updated_at_ms: None };
        c.on_event(Ev::Attached { session: info.clone() });
        // a new session is told its level before its first message
        assert_eq!(efforts_before("go"), ["high"]);
        for (level, want) in [(Effort::Low, "low"), (Effort::Max, "max"), (Effort::Off, "none"), (Effort::High, "high")] {
            say(&mut c, level, want);
            assert_eq!(efforts_before(want), [want], "{level:?}");
        }
        // jcode's report of the level the session has changes nothing
        c.on_event(Ev::ModelInfo { session_id: "s".into(), provider: None, model: None, reasoning_effort: Some("high".into()) });
        say(&mut c, Effort::High, "same");
        assert!(efforts_before("same").is_empty());
        // a session moved to another level from elsewhere is brought back to this one
        c.on_event(Ev::ModelInfo { session_id: "s".into(), provider: None, model: None, reasoning_effort: Some("low".into()) });
        say(&mut c, Effort::High, "moved");
        assert_eq!(efforts_before("moved"), ["high"]);
        // a new session that comes back at another level (here Low, as when jcode handed back the
        // session just left): the level still goes before the first message
        say(&mut c, Effort::Low, "at low");
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.new_session();
        c.sync_env(&env);
        c.input = "new".into();
        c.send(&env);
        c.on_event(Ev::Attached { session: info });
        assert_eq!(efforts_before("new"), ["high"]);
    }

    #[test]
    fn a_resumed_session_is_told_the_think_level() {
        // seen with the real jcode: resumed where a session at Max had been, jcode reported it at
        // Max too (while loading it, it gives the last session's level), so Max was never sent and
        // the session ran at its own level
        let (mut c, log) = recorded();
        let env = Env { think: Effort::Max, ..test_env() };
        let dir = project_dir("resume-think");
        let info = |id: &str| SessionInfo { session_id: id.into(), title: None, working_dir: Some(dir.clone()), status: "idle".into(), updated_at_ms: None };
        let report = |c: &mut CodeScreen, sid: &str, effort: &str| {
            c.on_event(Ev::ModelInfo { session_id: sid.into(), provider: None, model: None, reasoning_effort: Some(effort.into()) });
        };
        let say = |c: &mut CodeScreen, sid: &str, text: &str| {
            c.on_event(Ev::TurnDone { session_id: sid.into(), success: Some(true), stop_reason: None });
            c.input = text.into();
            c.send(&env);
        };
        let pair = |sid: &str, effort: &str| (sid.to_string(), effort.to_string());
        c.sync_env(&env);
        c.project = Some(dir.clone());
        c.input = "go".into();
        c.send(&env);
        c.on_event(Ev::Attached { session: info("a") });
        report(&mut c, "a", "max");
        assert_eq!(efforts_sent(&log, "go"), [pair("a", "max")]);
        // resumed from the list, and reported at the last session's level
        c.on_event(Ev::TurnDone { session_id: "a".into(), success: Some(true), stop_reason: None });
        c.resume("b".into());
        assert_eq!(c.session.as_deref(), Some("b"));
        c.on_event(Ev::Attached { session: info("b") });
        c.on_event(Ev::History { session_id: "b".into(), messages: vec![msg("user", "before"), msg("assistant", "ok")] });
        report(&mut c, "b", "max");
        say(&mut c, "b", "more");
        assert_eq!(efforts_sent(&log, "more"), [pair("b", "max")]);
        // from then on its reports count: at the level, nothing to send; moved elsewhere, sent again
        report(&mut c, "b", "max");
        say(&mut c, "b", "same");
        assert!(efforts_sent(&log, "same").is_empty());
        report(&mut c, "b", "low");
        say(&mut c, "b", "again");
        assert_eq!(efforts_sent(&log, "again"), [pair("b", "max")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tool_msg(id: &str, name: &str, input: Value, content: &str) -> HistoryMessage {
        HistoryMessage::new("tool", content, Some(agent::HistoryTool { id: id.into(), name: name.into(), input, background: None }))
    }

    fn steps(c: &CodeScreen) -> Vec<&Step> {
        c.items.iter().filter_map(|it| if let Item::Step(s) = it { Some(s.as_ref()) } else { None }).collect()
    }

    #[test]
    fn a_resumed_session_shows_its_size_and_unfinished_calls() {
        let (mut c, log) = recorded();
        c.sessions = vec![SessionInfo { session_id: "s".into(), title: None, working_dir: None, status: "idle".into(), updated_at_ms: None }];
        c.resume("s".into());
        // asked a moment after the attach; asked again while jcode says it's busy
        for n in [4, 5] {
            c.ctx_query.as_mut().unwrap().at = Instant::now();
            c.poll_ctx_query();
            let got = sent(&log, n);
            assert_eq!(got.len(), n);
            assert_eq!(got[n - 1], Cmd::RuntimeCommand { session_id: "s".into(), command: "context".into(), args: vec![] });
            if n == 4 {
                c.on_event(Ev::Error { code: "internal".into(), message: "Session is busy. Retry this runtime command after the current turn.".into() });
                assert!(c.items.is_empty(), "no error line for it");
            }
        }
        // the context reply can come before the history
        let data = serde_json::json!({ "messages": [
            { "role": "user", "content": [{ "type": "text", "text": "run it" }] },
            { "role": "assistant", "content": [
                { "type": "tool_use", "id": "c1", "name": "bash", "input": { "command": "ls" } },
                { "type": "tool_use", "id": "c2", "name": "bash", "input": { "command": "sleep 30" } }
            ], "token_usage": { "input_tokens": 9000, "prompt_tokens": 12000, "output_tokens": 340 } },
            { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "c1", "content": "a.txt" }] }
        ]});
        c.on_event(Ev::RuntimeCommandResult { session_id: "s".into(), command: "context".into(), data, message: String::new() });
        assert_eq!(c.ctx_used, Some(12_340), "the meter shows before the next task");
        let history = vec![msg("user", "run it"), tool_msg("c1", "bash", serde_json::json!({"command": "ls"}), "a.txt")];
        c.on_event(Ev::History { session_id: "s".into(), messages: history });
        let st = steps(&c);
        assert_eq!(st.len(), 2, "the unfinished call is shown after the rebuild");
        assert_eq!((st[1].call_id.as_str(), st[1].state, st[1].unfinished), ("c2", StepState::Stopped, true));
        assert_eq!(step_label(st[1], None).1, "Ran", "it started");
        // a later rebuild doesn't add it twice
        c.hist.push_back(Hist::Rebuild);
        let history = vec![msg("user", "run it"), tool_msg("c1", "bash", serde_json::json!({"command": "ls"}), "a.txt")];
        c.on_event(Ev::History { session_id: "s".into(), messages: history });
        assert_eq!(steps(&c).len(), 2);
        // a usage report from a turn wins over the stored one
        c.on_event(Ev::TokenUsage { session_id: "s".into(), input: 10, output: 5, prompt_tokens: Some(13_000), cache_read_input: None, effective_budget: None });
        assert_eq!(c.ctx_used, Some(13_005));
    }

    #[test]
    fn jcodes_stand_in_result_shows_as_not_finished() {
        let mut c = screen();
        c.session = Some("s".into());
        c.hist.push_back(Hist::Rebuild);
        let missing = "Tool output missing (session interrupted before tool execution completed)";
        let history = vec![msg("user", "go"), tool_msg("c1", "bash", serde_json::json!({"command": "sleep 30"}), missing), msg("user", "again")];
        c.on_event(Ev::History { session_id: "s".into(), messages: history });
        let st = steps(&c);
        assert_eq!((st[0].state, st[0].unfinished, st[0].output.as_str()), (StepState::Stopped, true, ""));
    }

    #[test]
    fn a_plan_update_that_worked_hides_the_failed_tries() {
        let mut c = screen();
        c.session = Some("s".into());
        c.running = true;
        c.items.push(Item::User { text: "go".into(), pics: vec![], steer: false, queued: false });
        let done = |c: &mut CodeScreen, id: &str, error: Option<&str>| {
            c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: id.into(), name: "todo".into() });
            c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: id.into(), name: "todo".into(), output: String::new(), error: error.map(String::from) });
        };
        done(&mut c, "t1", Some("Error: Retry the completion with future_work"));
        done(&mut c, "t2", Some("Error: added todo needs phase"));
        assert_eq!(steps(&c).len(), 2, "failures stay while no retry worked");
        done(&mut c, "t3", None);
        let st = steps(&c);
        assert_eq!(st.len(), 1);
        assert_eq!(st[0].call_id, "t3");
        assert_eq!(c.turn_steps, 1);
        // a failure after the last success, or in an earlier turn without a success, stays
        done(&mut c, "t4", Some("Error: unknown todo name"));
        assert_eq!(steps(&c).len(), 2);
        // the same from history
        c.hist.push_back(Hist::Rebuild);
        let failed = |id: &str| tool_msg(id, "todo", Value::Null, "Error: Retry the completion with future_work: x");
        let ok = |id: &str| tool_msg(id, "todo", Value::Null, "Plan updated");
        let history = vec![msg("user", "a"), failed("a1"), ok("a2"), msg("user", "b"), failed("b1"), msg("assistant", "ok")];
        c.on_event(Ev::History { session_id: "s".into(), messages: history });
        let ids: Vec<&str> = steps(&c).iter().map(|s| s.call_id.as_str()).collect();
        assert_eq!(ids, ["a2", "b1"]);
    }

    #[test]
    fn compaction_is_followed_until_jcode_has_done_it() {
        let (mut c, log) = recorded();
        c.session = Some("s".into());
        c.ctx_used = Some(20_583);
        c.compact();
        assert!(c.compacting);
        let accepted = "**Context Status:**\n• Messages: 18 (active)\n\n📦 **Compacting context** (manual) — summarizing older messages in the background to stay within the context window.";
        c.on_event(Ev::Compacted { session_id: "s".into(), message: accepted.into() });
        assert!(c.compacting && c.compaction.is_some());
        assert!(!c.items.iter().any(|it| matches!(it, Item::Note { text, .. } if text.contains("**"))), "no raw markdown");
        // not done yet: the history has no note about it
        c.compaction.as_mut().unwrap().next = Instant::now();
        c.poll_compaction();
        assert_eq!(sent(&log, 2)[1], Cmd::GetHistory { session_id: "s".into() });
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("user", "a")] });
        assert!(c.compacting, "still compacting");
        // done: jcode's note appears
        c.hist.push_back(Hist::Compaction);
        let note = "Earlier conversation compacted - showing all 7 compacted historical messages. Redraw may be slower while this view is open. Hidden user prompts: 0.";
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("system", note), msg("user", "a")] });
        assert!(!c.compacting && c.compaction.is_none());
        assert!(c.ctx_stale, "the meter waits for the next reply");
        assert!(matches!(c.items.last(), Some(Item::Note { text, .. }) if text.starts_with("Compacted")));
        c.on_event(Ev::TokenUsage { session_id: "s".into(), input: 0, output: 9, prompt_tokens: Some(5_942), cache_read_input: None, effective_budget: None });
        assert!(!c.ctx_stale);
        // refused: said plainly, nothing left waiting
        c.compact();
        c.on_event(Ev::Compacted { session_id: "s".into(), message: "⚠ **Cannot compact:** Context usage too low (9.6%) - nothing to compact".into() });
        assert!(!c.compacting && c.compaction.is_none());
    }

    #[test]
    fn compaction_during_a_task_is_mentioned_once() {
        let mut c = screen();
        c.session = Some("s".into());
        c.hist.push_back(Hist::Count);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("user", "a")] });
        assert!(c.items.is_empty());
        let note = "Earlier conversation compacted - showing all 4 compacted historical messages. Redraw may be slower while this view is open. Hidden user prompts: 0.";
        for _ in 0..2 {
            c.hist.push_back(Hist::Count);
            c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("system", note), msg("user", "a")] });
        }
        let notes = c.items.iter().filter(|it| matches!(it, Item::Note { text, .. } if text.contains("compacted"))).count();
        assert_eq!(notes, 1);
        // after a turn: above its footer
        c.items = vec![Item::User { text: "go".into(), pics: vec![], steer: false, queued: false }, Item::End { secs: 1.0, ok: true, steps: 1 }];
        c.hist.push_back(Hist::Count);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("system", &note.replace('4', "9")), msg("user", "a")] });
        assert!(matches!(&c.items[1], Item::Note { .. }) && matches!(&c.items[2], Item::End { .. }));
        // a resumed session says it where jcode's note is
        c.hist.push_back(Hist::Rebuild);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("system", note), msg("user", "a"), msg("system", "📝 Todo reminder: asked the agent to start a plan")] });
        assert!(matches!(&c.items[0], Item::Note { text, .. } if text == "Older messages were compacted to make room."));
        assert_eq!(c.items.len(), 2, "other system rows aren't shown");
        assert_eq!(compaction_note("Earlier conversation compacted - 12 older historical messages hidden. Showing 4 compacted messages.").as_deref(), Some("Older messages were compacted to make room; 12 of them aren't shown."));
        assert_eq!(compaction_note("📝 Todo reminder"), None);
    }

    #[test]
    fn always_allow_is_offered_only_for_edits_and_commands() {
        let (mut c, log) = recorded();
        c.session = Some("s".into());
        c.running = true;
        c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: "w1".into(), name: "webfetch".into() });
        c.on_event(Ev::PermissionRequest { session_id: "s".into(), request_id: "r1".into(), tool_name: "webfetch".into(), description: String::new(), call_id: Some("w1".into()), input: Some(serde_json::json!({"url": "https://example.com"})), reason: None });
        c.answer(0, PermissionDecision::AllowAlways);
        assert_eq!(c.waiting(), Some(0), "no rule for other tools: the card stays");
        c.answer(0, PermissionDecision::Allow);
        assert_eq!(sent(&log, 1)[0], Cmd::PermissionResponse { session_id: "s".into(), request_id: "r1".into(), decision: PermissionDecision::Allow });
        // the session's rules are listed; removing one goes to the engine
        let rule = AlwaysRule::Command { command: "cargo test".into() };
        c.on_event(Ev::AlwaysRules { session_id: "s".into(), rules: vec![AlwaysRule::Edits, rule.clone()] });
        assert_eq!(c.rules.len(), 2);
        c.acts.push(A::Revoke(rule.clone()));
        c.apply(&test_env());
        assert_eq!(sent(&log, 2)[1], Cmd::RevokeRule { session_id: "s".into(), rule });
        // other sessions' rules aren't shown; leaving the session clears them
        c.on_event(Ev::AlwaysRules { session_id: "other".into(), rules: vec![] });
        assert_eq!(c.rules.len(), 2);
        c.leave_session();
        assert!(c.rules.is_empty());
    }

    /// Runs the screen's store jobs until none is left (at most 10 s).
    fn settle(c: &mut CodeScreen) {
        let t0 = Instant::now();
        while !c.review_idle() && t0.elapsed() < Duration::from_secs(10) {
            c.pump_review();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(c.review_idle(), "the review store is stuck");
    }

    fn project_dir(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("lp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        crate::platform::fs::canonicalize(&d).unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn modes_are_kept_per_project_and_told_to_the_gate() {
        let (a, b) = (project_dir("mode-a"), project_dir("mode-b"));
        let (mut c, log) = recorded();
        c.projects = vec![a.clone(), b.clone()];
        c.open_project(a.clone());
        c.session = Some("s".into());
        c.on_event(Ev::Attached { session: SessionInfo { session_id: "s".into(), title: None, working_dir: Some(a.clone()), status: "idle".into(), updated_at_ms: None } });
        c.set_approval_mode(ApprovalMode::Turbo);
        let cmds = sent(&log, 3);
        assert!(cmds.contains(&Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Ask }), "a resumed session is told its mode: {cmds:?}");
        assert_eq!(cmds.last(), Some(&Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Turbo }));
        let saved = c.take_out().into_iter().find_map(|o| if let Out::Modes(m) = o { Some(m) } else { None }).expect("saved");
        assert_eq!(saved, BTreeMap::from([(a.clone(), "turbo".to_string())]));
        // another project has its own (Ask), and the first keeps Turbo
        c.open_project(b.clone());
        assert_eq!(c.mode(), ApprovalMode::Ask);
        let c2 = CodeScreen::new(egui::Context::default(), vec![a.clone(), b.clone()], &BTreeMap::from([(a.clone(), "turbo".into()), (b.clone(), "yolo".into())]), &BTreeMap::new());
        assert_eq!(c2.modes.get(&a), Some(&ApprovalMode::Turbo));
        assert_eq!(c2.modes.get(&b), None, "unknown modes are Ask");
        // Always-allow rules are Ask mode's: the shield shows only there (checked by its condition)
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_call_that_asks_despite_the_mode_is_allowed_once_only() {
        let mut c = screen();
        c.session = Some("s".into());
        c.running = true;
        c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: "c1".into(), name: "bash".into() });
        let input = serde_json::json!({"command": "sudo -n true"});
        c.on_event(Ev::PermissionRequest {
            session_id: "s".into(),
            request_id: "gate-1".into(),
            tool_name: "bash".into(),
            description: String::new(),
            call_id: Some("c1".into()),
            input: Some(input),
            reason: Some("it runs a command as another user (sudo)".into()),
        });
        let Item::Step(s) = &c.items[0] else { panic!() };
        assert_eq!(s.reason.as_deref(), Some("Asks even in Ask mode, because it runs a command as another user (sudo)."));
        c.answer(0, PermissionDecision::AllowAlways);
        assert_eq!(c.waiting(), Some(0), "no Always allow for it");
        c.answer(0, PermissionDecision::Deny);
        assert_eq!(c.waiting(), None);
    }

    #[test]
    fn review_mode_snapshots_before_the_task_and_lists_its_changes() {
        let dir = project_dir("review");
        let path = |f: &str| Path::new(&dir).join(f);
        std::fs::write(path("a.txt"), "one\n").unwrap();
        std::fs::write(path("b.txt"), "keep me\n").unwrap();
        let env = test_env();
        let (mut c, log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.set_approval_mode(ApprovalMode::Review);
        c.input = "change things".into();
        c.send(&env);
        assert!(c.running && c.held.is_some(), "the message waits for the snapshot");
        settle(&mut c);
        assert!(c.held.is_none() && c.review.armed);
        // no session yet: it's made, told the mode, then sent the message
        c.on_event(Ev::Attached { session: SessionInfo { session_id: "s".into(), title: None, working_dir: Some(dir.clone()), status: "idle".into(), updated_at_ms: None } });
        let cmds = sent(&log, 5);
        let at = |want: &dyn Fn(&Cmd) -> bool| cmds.iter().position(want).unwrap_or_else(|| panic!("{cmds:?}"));
        let mode_at = at(&|c| *c == Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Review });
        let send_at = at(&|c| matches!(c, Cmd::SendMessage { content, .. } if content == "change things"));
        assert!(mode_at < send_at);
        // the agent's work
        std::fs::write(path("a.txt"), "two\n").unwrap();
        std::fs::remove_file(path("b.txt")).unwrap();
        std::fs::write(path("c.txt"), "new\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        let rows: Vec<(&str, review::ChangeKind)> = c.review.rows.iter().map(|r| (r.change.path.as_str(), r.change.kind)).collect();
        assert_eq!(rows, vec![("a.txt", review::ChangeKind::Modified), ("b.txt", review::ChangeKind::Deleted), ("c.txt", review::ChangeKind::Added)]);
        assert_eq!(c.review.rows[0].diff.as_ref().map(|d| (d.added, d.removed)), Some((1, 1)));
        // accept one, reject the others
        assert!(c.test_step("ACCEPT:a.txt", &env));
        settle(&mut c);
        assert!(c.test_step("REJECTALL", &env));
        settle(&mut c);
        assert!(c.review.rows.is_empty());
        assert_eq!(std::fs::read_to_string(path("a.txt")).unwrap(), "two\n");
        assert_eq!(std::fs::read_to_string(path("b.txt")).unwrap(), "keep me\n");
        assert!(!path("c.txt").exists());
        // the next message tells the agent
        c.input = "next".into();
        c.send(&env);
        settle(&mut c);
        let cmds = sent(&log, cmds.len() + 1);
        let Some(Cmd::SendMessage { content, .. }) = cmds.last() else { panic!("{cmds:?}") };
        assert!(content.starts_with("next") && content.contains("b.txt, c.txt"), "{content}");
        assert!(matches!(c.items.last(), Some(Item::Note { text, .. }) if text == "Told the agent you rejected its changes to b.txt and c.txt."));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stop_while_the_snapshot_is_taken_sends_nothing() {
        let dir = project_dir("review-stop");
        let env = test_env();
        let (mut c, log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        c.input = "go".into();
        c.send(&env);
        c.cancel();
        assert!(!c.running && c.held.is_none());
        settle(&mut c);
        assert!(!c.review.armed);
        let cmds = sent(&log, 1);
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::SendMessage { .. })), "{cmds:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One of LLM Panel's own calls in session `s`, as jcode reports it, up to its question.
    fn panel_call(c: &mut CodeScreen, call: &str, kind: QuestionKind, input: Value) {
        let tool = if kind == QuestionKind::Plan { plan::PLAN_TOOL } else { plan::ASK_TOOL };
        let name = format!("mcp__{}__{tool}", plan::SERVER);
        c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: call.into(), name: name.clone() });
        c.on_event(Ev::ToolInputDelta { session_id: "s".into(), call_id: call.into(), delta: input.to_string() });
        c.on_event(Ev::ToolExec { session_id: "s".into(), call_id: call.into(), name });
        let (text, options) = plan::read_input(tool, &input).unwrap();
        c.on_event(Ev::Question { session_id: "s".into(), request_id: format!("q-{call}"), call_id: Some(call.into()), kind, text, options });
    }

    fn answer_cmd(call: &str, answer: String) -> Cmd {
        Cmd::AnswerQuestion { session_id: "s".into(), request_id: format!("q-{call}"), answer }
    }

    #[test]
    fn a_plan_row_shows_its_first_line_as_plain_text() {
        assert_eq!(plain_line("**Goal:** add `Bucket::try_take_n(n)`, at once"), "Goal: add Bucket::try_take_n(n), at once");
        assert_eq!(plain_line("## Steps"), "Steps");
        assert_eq!(plain_line("1. Write it"), "Write it");
        assert_eq!(plain_line("- **src/a.rs**: x"), "src/a.rs: x");
        assert_eq!(plain_line("2.5 is the factor"), "2.5 is the factor");
        // a heading or a label is passed over for the line under it
        assert_eq!(plan_gist("## Goal\nAdd an all-or-nothing `try_take_n(n)`.\n\n## Changes"), "Add an all-or-nothing try_take_n(n).");
        assert_eq!(plan_gist("Here's the plan:\n\n1. **Edit** `a.rs`"), "Edit a.rs");
        assert_eq!(plan_gist("**Goal:** add `x`"), "Goal: add x");
        assert_eq!(plan_gist("# Plan\n## Steps"), "Plan");
        assert_eq!(plan_gist("```\ncode\n```"), "code");
        assert_eq!(plan_gist(""), "");
    }

    #[test]
    fn plan_mode_is_kept_per_project_and_shift_tab_goes_back() {
        let saved = BTreeMap::from([("/p".to_string(), "plan".to_string())]);
        let mut c = CodeScreen::new(egui::Context::default(), vec!["/p".into(), "/q".into()], &saved, &BTreeMap::new());
        c.project = Some("/p".into());
        assert_eq!(c.mode(), ApprovalMode::Plan);
        // the mode before it isn't known after a restart: back to Ask
        c.toggle_plan();
        assert_eq!(c.mode(), ApprovalMode::Ask);
        c.set_approval_mode(ApprovalMode::Turbo);
        c.toggle_plan();
        assert_eq!((c.mode(), c.build_mode()), (ApprovalMode::Plan, ApprovalMode::Turbo));
        assert!(c.take_out().iter().any(|o| matches!(o, Out::Modes(m) if m.get("/p").map(String::as_str) == Some("plan"))));
        // another project keeps its own mode
        c.project = Some("/q".into());
        assert_eq!(c.mode(), ApprovalMode::Ask);
        c.project = Some("/p".into());
        c.toggle_plan();
        assert_eq!(c.mode(), ApprovalMode::Turbo);
        // (not while the MCP page is open, where the key moves the focus)
        assert!(c.plan_key_ok());
    }

    #[test]
    fn messages_sent_in_plan_mode_carry_the_note_and_lose_it_on_resume() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.session = Some("s".into());
        c.set_approval_mode(ApprovalMode::Plan);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("user", "a"), msg("assistant", "b")] });
        c.input = "Add a flag".into();
        c.send(&env);
        let cmds = sent(&log, 3);
        assert_eq!(cmds.last(), Some(&Cmd::SendMessage { session_id: "s".into(), content: plan::with_note("Add a flag"), images: vec![] }));
        assert!(matches!(c.items.last(), Some(Item::User { text, .. }) if text == "Add a flag"));
        // steering adds nothing
        c.input = "only src/".into();
        c.send(&env);
        assert_eq!(sent(&log, 4).last(), Some(&Cmd::SoftInterrupt { session_id: "s".into(), content: "only src/".into(), images: vec![], urgent: false }));
        // resumed, the user's words are shown alone
        c.rebuild(vec![msg("user", &plan::with_note(&format!("fix it{}", rejected_note(&["a.py".into()])))), msg("assistant", "ok")]);
        assert!(matches!(&c.items[0], Item::User { text, .. } if text == "fix it"));
        assert!(matches!(&c.items[1], Item::Note { text, .. } if text == "Told the agent you rejected its changes to a.py."));
    }

    #[test]
    fn questions_are_answered_from_the_card_or_the_composer() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.session = Some("s".into());
        c.running = true;
        panel_call(&mut c, "c1", QuestionKind::Ask, json!({"question": "Which store?", "options": ["SQLite", "Postgres"]}));
        assert_eq!(c.open_question(), Some((0, QuestionKind::Ask)));
        assert_eq!(c.items.len(), 1, "the question is the call's own row");
        c.acts.push(A::Choose(0, 1));
        c.apply(&env);
        assert_eq!(c.open_question(), None);
        assert_eq!(sent(&log, 1).last(), Some(&answer_cmd("c1", plan::answered("Postgres"))));
        let Item::Step(s) = &c.items[0] else { panic!() };
        assert_eq!(plan::answer_in(told(s)), Some("Postgres"));
        // answered in words: what's typed answers it, and doesn't steer
        panel_call(&mut c, "c2", QuestionKind::Ask, json!({"question": "Anything else?"}));
        c.input = "Keep the old API too".into();
        c.send(&env);
        assert_eq!(sent(&log, 2).last(), Some(&answer_cmd("c2", plan::answered("Keep the old API too"))));
        assert!(!c.items.iter().any(|it| matches!(it, Item::User { .. })));
        // the call's result arrives: the row keeps the answer
        c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: "c2".into(), name: String::new(), output: plan::answered("Keep the old API too"), error: None });
        let Item::Step(s) = &c.items[1] else { panic!() };
        assert_eq!((s.state, plan::answer_in(told(s))), (StepState::Done, Some("Keep the old API too")));
        // Stop closes an open question at once
        panel_call(&mut c, "c3", QuestionKind::Ask, json!({"question": "Sure?", "options": ["Yes"]}));
        c.cancel();
        assert_eq!(c.open_question(), None);
        let cmds = sent(&log, 3);
        assert_eq!(cmds.last(), Some(&Cmd::Cancel { session_id: "s".into() }));
        // closed by LLM Panel (the turn ended): no card is left
        c.running = true;
        panel_call(&mut c, "c4", QuestionKind::Ask, json!({"question": "Again?"}));
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(false), stop_reason: None });
        assert_eq!(c.open_question(), None);
    }

    #[test]
    fn build_it_switches_the_mode_before_the_agent_hears() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.session = Some("s".into());
        c.set_approval_mode(ApprovalMode::Turbo);
        c.toggle_plan();
        c.running = true;
        let plan_text = "## Goal\nAdd `try_take_n`.\n\n1. Write it\n2. Test it";
        panel_call(&mut c, "c1", QuestionKind::Plan, json!({"plan": plan_text}));
        assert_eq!(c.open_question(), Some((0, QuestionKind::Plan)));
        // the card builds in the mode used before Plan unless another is picked
        assert_eq!(c.build_mode(), ApprovalMode::Turbo);
        c.acts.push(A::BuildIn(ApprovalMode::Ask));
        c.acts.push(A::Build(0));
        c.apply(&env);
        let cmds = sent(&log, 4);
        assert_eq!(
            cmds[2..],
            [Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Ask }, answer_cmd("c1", plan::approved(ApprovalMode::Ask))]
        );
        assert_eq!(c.mode(), ApprovalMode::Ask);
        let Item::Step(s) = &c.items[0] else { panic!() };
        assert_eq!((plan::approved_in(told(s)), s.open), (Some(ApprovalMode::Ask), false));
        // Keep planning takes what's typed with it
        c.set_approval_mode(ApprovalMode::Plan);
        panel_call(&mut c, "c2", QuestionKind::Plan, json!({"plan": plan_text}));
        c.input = "Use a HashMap".into();
        c.acts.push(A::KeepPlanning(1));
        c.apply(&env);
        assert_eq!(sent(&log, 6).last(), Some(&answer_cmd("c2", plan::keep(Some("Use a HashMap")))));
        assert!(c.input.is_empty() && c.mode() == ApprovalMode::Plan);
        let Item::Step(s) = &c.items[1] else { panic!() };
        assert_eq!(plan::feedback_in(told(s)), Some("Use a HashMap"));
        // with nothing typed, N sends it back to wait for the next message
        panel_call(&mut c, "c3", QuestionKind::Plan, json!({"plan": plan_text}));
        assert!(c.test_step("KEEPPLANNING:", &env));
        assert_eq!(sent(&log, 7).last(), Some(&answer_cmd("c3", plan::keep(None))));
    }

    #[test]
    fn a_plan_built_in_review_mode_waits_for_the_snapshot() {
        let dir = project_dir("plan-review");
        std::fs::write(Path::new(&dir).join("a.txt"), "one\n").unwrap();
        let env = test_env();
        let (mut c, log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.session = Some("s".into());
        c.set_approval_mode(ApprovalMode::Plan);
        c.running = true;
        panel_call(&mut c, "c1", QuestionKind::Plan, json!({"plan": "Change a.txt"}));
        assert!(c.test_step("BUILD:review", &env));
        assert!(c.pending_build.is_some() && c.open_question().is_none());
        settle(&mut c);
        let cmds = sent(&log, 3);
        let at = |want: &dyn Fn(&Cmd) -> bool| cmds.iter().position(want).unwrap_or_else(|| panic!("{cmds:?}"));
        let mode_at = at(&|c| *c == Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Review });
        let answer_at = at(&|c| *c == answer_cmd("c1", plan::approved(ApprovalMode::Review)));
        assert!(mode_at < answer_at);
        assert!(c.review.armed && c.mode() == ApprovalMode::Review && c.pending_build.is_none());
        // a snapshot that can't be taken puts the card back
        c.set_approval_mode(ApprovalMode::Plan);
        panel_call(&mut c, "c2", QuestionKind::Plan, json!({"plan": "Change a.txt again"}));
        c.review = Review { project: Some(format!("{dir}/gone")), ..Review::default() };
        assert!(c.test_step("BUILD:review", &env));
        settle(&mut c);
        assert_eq!(c.open_question(), Some((1, QuestionKind::Plan)));
        assert_eq!(c.mode(), ApprovalMode::Plan);
        assert!(c.take_out().iter().any(|o| matches!(o, Out::ToastErr(e) if e.contains("didn't start"))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_rejected_note_is_shown_as_a_note_on_resume() {
        let mut c = screen();
        c.rebuild(vec![msg("user", &format!("fix it{}", rejected_note(&["a.py".into(), "b.py".into()]))), msg("assistant", "ok")]);
        assert!(matches!(&c.items[0], Item::User { text, .. } if text == "fix it"));
        assert!(matches!(&c.items[1], Item::Note { text, .. } if text == "Told the agent you rejected its changes to a.py and b.py."));
    }

    #[test]
    fn a_call_failing_the_same_way_three_times_in_a_row_stops_the_turn() {
        let (mut c, log) = recorded();
        c.session = Some("s".into());
        c.running = true;
        c.items.push(Item::User { text: "go".into(), pics: vec![], steer: false, queued: false });
        let call = |c: &mut CodeScreen, id: &str, name: &str, input: Value, error: Option<&str>| {
            c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: id.into(), name: name.into() });
            c.on_event(Ev::ToolCall { session_id: "s".into(), call_id: id.into(), name: name.into(), input });
            c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: id.into(), name: name.into(), output: String::new(), error: error.map(String::from) });
        };
        let retry = "Error: Retry the completion with future_work: [{\"name\":\"concrete next action\",\"relevance\":\"necessary\"}].";
        // a slip that the retry fixes stays quiet, as before
        call(&mut c, "t1", "todo", json!({}), Some(retry));
        call(&mut c, "t2", "todo", json!({}), None);
        assert_eq!(steps(&c).len(), 1);
        // another error, or a call that works, in between: not a loop
        call(&mut c, "t3", "todo", json!({}), Some(retry));
        call(&mut c, "t4", "todo", json!({}), Some("Error: unknown todo name \"x\""));
        call(&mut c, "t5", "todo", json!({}), Some(retry));
        call(&mut c, "r1", "read", json!({"file_path": "a.py"}), None);
        call(&mut c, "t6", "todo", json!({}), Some(retry));
        // nor different commands that fail with the same exit code
        for (id, cmd) in [("b1", "grep -rn a ."), ("b2", "grep -rn b ."), ("b3", "grep -rn c .")] {
            call(&mut c, id, "bash", json!({"command": cmd}), Some("Command exited with code 1"));
        }
        assert!(!c.stopping);
        // the same call failing the same way 3 times in a row: stopped, with one row and one line
        let before = steps(&c).len();
        for id in ["t7", "t8", "t9"] {
            call(&mut c, id, "todo", json!({}), Some(retry));
        }
        assert!(c.stopping);
        assert_eq!(sent(&log, 1).last(), Some(&Cmd::Cancel { session_id: "s".into() }));
        // every failed plan update of the turn shows as one row: the last
        let failed: Vec<&str> = steps(&c).iter().filter(|s| s.state == StepState::Failed && s.kind() == Kind::Todo).map(|s| s.call_id.as_str()).collect();
        assert_eq!(failed, ["t9"]);
        assert_eq!(steps(&c).len(), before - 3, "t3 to t8 went, t9 came");
        assert!(matches!(c.items.last(), Some(Item::Note { text, .. })
            if text == "Stopped: the plan update failed 3 times in a row with the same error, so the agent was stuck in a loop."));
        // the same command failing the same way is stuck too
        c.stopping = false;
        c.stuck = None;
        for id in ["c1", "c2", "c3"] {
            call(&mut c, id, "bash", json!({"command": "cargo test"}), Some("Command exited with code 101"));
        }
        assert!(c.stopping);
        assert!(matches!(c.items.last(), Some(Item::Note { text, .. }) if text.starts_with("Stopped: the command failed 3 times")));
        // a command's streak shows as one row; other failed commands stay
        let ids: Vec<&str> = steps(&c).iter().filter(|s| s.kind() == Kind::Run).map(|s| s.call_id.as_str()).collect();
        assert_eq!(ids, ["b1", "b2", "b3", "c3"]);
    }

    #[test]
    fn a_message_waits_for_the_resumed_transcript() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.sync_env(&env);
        c.project = Some("/tmp".into());
        c.session = Some("s".into());
        c.get_history("s", Hist::Rebuild);
        // the transcript on its way would wipe the message from the screen: it stays in the box
        c.input = "go".into();
        c.send(&env);
        assert_eq!((c.input.as_str(), c.running), ("go", false));
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("user", "a"), msg("assistant", "b")] });
        c.send(&env);
        assert!(c.input.is_empty() && c.running);
        assert!(matches!(c.items.last(), Some(Item::User { text, .. }) if text == "go"));
        // (after the Think setting)
        assert_eq!(sent(&log, 3).last(), Some(&Cmd::SendMessage { session_id: "s".into(), content: "go".into(), images: vec![] }));
        // a transcript that never comes holds nothing for good
        c.running = false;
        c.get_history("s", Hist::Rebuild);
        c.loading = Some(Instant::now() - LOAD_WAIT);
        assert!(c.can_send(&env));
    }

    /// A small PNG, as base64.
    fn png_b64(w: u32, h: u32) -> String {
        use base64::Engine as _;
        let mut bytes = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_pixel(w, h, image::Rgba([40, 90, 200, 255])).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
    }

    fn with_images(content: &str, images: Vec<agent::Image>) -> HistoryMessage {
        HistoryMessage { images, ..msg("user", content) }
    }

    /// Pictures go with the message as jcode takes them (MIME type and base64), show above it, and
    /// steer too. A message of pictures alone gets a line of text, which the transcript leaves out.
    #[test]
    fn pictures_go_with_the_message() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.sync_env(&env);
        c.project = Some("/tmp".into());
        c.session = Some("s".into());
        let png = png_b64(3, 2);
        let one = vec![("image/png".to_string(), png.clone())];
        c.pics.push(Pic::new("image/png", png.clone()));
        assert_eq!(c.pics[0].size, [3, 2]);
        c.input = "What is this?".into();
        c.send(&env);
        // (after the Think setting)
        assert_eq!(sent(&log, 2).last(), Some(&Cmd::SendMessage { session_id: "s".into(), content: "What is this?".into(), images: one.clone() }));
        assert!(c.pics.is_empty() && c.input.is_empty());
        assert!(matches!(c.items.last(), Some(Item::User { text, pics, steer: false, .. }) if text == "What is this?" && pics.len() == 1));
        // steering, with a picture and no words
        c.pics.push(Pic::new("image/png", png.clone()));
        c.send(&env);
        assert_eq!(sent(&log, 3).last(), Some(&Cmd::SoftInterrupt { session_id: "s".into(), content: "See the attached picture.".into(), images: one.clone(), urgent: false }));
        assert!(matches!(c.items.last(), Some(Item::User { text, pics, steer: true, .. }) if text.is_empty() && pics.len() == 1));
        // a new message of pictures alone
        c.running = false;
        c.pics = vec![Pic::new("image/png", png.clone()), Pic::new("image/png", png_b64(1, 1))];
        c.send(&env);
        let Some(Cmd::SendMessage { content, images, .. }) = sent(&log, 4).last().cloned() else { panic!() };
        assert_eq!((content.as_str(), images.len()), ("See the attached pictures.", 2));
        assert!(matches!(c.items.last(), Some(Item::User { text, pics, .. }) if text.is_empty() && pics.len() == 2));
        // nothing to send: no words and no pictures
        c.running = false;
        c.send(&env);
        assert_eq!(sent(&log, 4).len(), 4);
    }

    /// A resumed session shows the pictures each message carried; rewinding puts the message's words
    /// and pictures back in the composer, without LLM Panel's own notes.
    #[test]
    fn pictures_come_back_on_resume_and_rewind() {
        let (mut c, log) = recorded();
        c.project = Some("/tmp".into());
        c.session = Some("s".into());
        let png = png_b64(4, 4);
        let history = vec![
            with_images("See the attached picture.", vec![("image/png".into(), png.clone())]),
            msg("assistant", "A blue square."),
            with_images(&plan::with_note(&format!("Make it red{}", rejected_note(&["a.py".into()]))), vec![("image/png".into(), png.clone()), ("image/png".into(), png.clone())]),
            msg("assistant", "Planned."),
        ];
        c.rebuild(history.clone());
        assert!(matches!(&c.items[0], Item::User { text, pics, .. } if text.is_empty() && pics.len() == 1 && pics[0].size == [4, 4]));
        assert!(matches!(&c.items[2], Item::User { text, pics, .. } if text == "Make it red" && pics.len() == 2));
        c.rewind_with(history);
        assert_eq!(c.input, "Make it red");
        assert_eq!(c.pics.len(), 2);
        assert_eq!(sent(&log, 1)[0], Cmd::Rewind { session_id: "s".into(), message_index: 2 });
        // what's in the composer already stays (a first turn, rewound by starting a new session)
        c.input = "mine".into();
        c.pics.truncate(1);
        c.rewind_with(vec![with_images("See the attached picture.", vec![("image/png".into(), png)])]);
        assert_eq!((c.input.as_str(), c.pics.len()), ("mine", 1));
        // a message that was only pictures leaves the words empty
        c.session = Some("s".into());
        c.input.clear();
        c.pics.clear();
        c.rewind_with(vec![with_images("See the attached picture.", vec![("image/png".into(), png_b64(1, 1))])]);
        assert_eq!((c.input.as_str(), c.pics.len()), ("", 1));
    }

    /// jcode can't take back a session's first message (it refuses `rewind` 0, "Invalid message
    /// number: 0. Valid range: 1-2"). Rewinding a session that holds one user message puts its words
    /// and pictures back in the composer and leaves the session as it was: the next message starts a
    /// new one.
    #[test]
    fn rewinding_the_first_turn_starts_a_new_session() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.session = Some("s".into());
        c.title = Some("Fix the tset".into());
        c.items.push(Item::User { text: "Fix the tset".into(), pics: vec![], steer: false, queued: false });
        c.hist.push_back(Hist::Rewind);
        let png = png_b64(4, 4);
        // its only message (the turn was stopped before any answer)
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![with_images("Fix the tset", vec![("image/png".into(), png.clone())])] });
        assert_eq!(c.input, "Fix the tset");
        assert_eq!(c.pics, [Pic::new("image/png", png.clone())]);
        assert_eq!((c.session.as_deref(), c.title.as_deref()), (None, None), "the session is left");
        assert!(c.items.is_empty() && c.hist.is_empty());
        assert_eq!(c.undo, Some(Undo::Resume("s".into())));
        assert!(c.out.iter().any(|o| matches!(o, Out::Toast(t) if t == FIRST_TURN_REWOUND)));
        assert!(c.focus_input);
        // the next message, pictures and all, starts a new session; jcode never heard a rewind
        c.send(&env);
        let got = sent(&log, 2);
        assert_eq!(got, [Cmd::DetachSession { session_id: "s".into() }, Cmd::CreateSession { working_dir: Some("/p".into()) }]);
        assert_eq!(c.queued_send, Some(("Fix the tset".into(), vec![("image/png".into(), png)])));
        assert!(matches!(&c.items[..], [Item::User { text, pics, .. }] if text == "Fix the tset" && pics.len() == 1));
        assert_eq!(c.undo, None, "sending ends the undo");
    }

    /// A first turn's rewind leaves its session as it was: Undo rewind resumes it.
    #[test]
    fn undoing_a_first_turns_rewind_resumes_its_session() {
        let (mut c, log) = recorded();
        c.project = Some("/p".into());
        c.session = Some("s".into());
        c.hist.push_back(Hist::Rewind);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("user", "hello"), msg("assistant", "Hi!")] });
        assert_eq!((c.input.as_str(), c.session.as_deref()), ("hello", None));
        c.undo_rewind();
        let got = sent(&log, 4);
        let s = || "s".to_string();
        assert_eq!(got, [Cmd::DetachSession { session_id: s() }, Cmd::AttachSession { session_id: s() }, Cmd::GetHistory { session_id: s() }, Cmd::GetTodoState { session_id: s() }]);
        assert_eq!((c.session.as_deref(), c.undo.as_ref()), (Some("s"), None));
        assert_eq!(c.hist, [Hist::Rebuild]);
    }

    /// Should a jcode list the row that labels a picture a tool gave the agent (a `user` row; LLM
    /// Panel's build of jcode doesn't), the last turn still starts at the user's own message: a
    /// first turn in which the agent looked at a screenshot is still the first turn, and a later
    /// one is cut before the user's message.
    #[test]
    fn a_tool_pictures_label_is_not_the_users_message() {
        let (mut c, log) = recorded();
        c.project = Some("/p".into());
        let mut read = msg("tool", "Read image /p/shot-small.png");
        read.tool = Some(agent::HistoryTool { id: "r1".into(), name: "read".into(), input: serde_json::json!({"file_path": "/p/shot-small.png"}), background: None });
        let label = msg("user", "[Attached image associated with the preceding tool result: /p/shot-small.png]");
        let turn = |ask: &str| vec![msg("user", ask), read.clone(), label.clone(), msg("assistant", "It looks fine.")];
        c.session = Some("s".into());
        c.rewind_with(turn("Check the layout"));
        assert_eq!((c.input.as_str(), c.session.as_deref()), ("Check the layout", None));
        c.input.clear();
        c.session = Some("s".into());
        let mut two = vec![msg("user", "first"), msg("assistant", "done")];
        two.extend(turn("Check it again"));
        c.rewind_with(two);
        assert_eq!(c.input, "Check it again");
        assert_eq!(sent(&log, 2)[1], Cmd::Rewind { session_id: "s".into(), message_index: 2 });
    }

    /// If jcode still refuses a rewind, the screen says so, and the message leaves the composer
    /// again: it's still in the session.
    #[test]
    fn a_refused_rewind_says_so_and_takes_the_message_back() {
        let (mut c, log) = recorded();
        c.project = Some("/p".into());
        c.session = Some("s".into());
        // an earlier rewind jcode can still undo
        c.undo = Some(Undo::Rewind);
        let png = png_b64(2, 2);
        let history = vec![msg("user", "first"), msg("assistant", "A"), with_images("second", vec![("image/png".into(), png)]), msg("assistant", "B")];
        c.rebuild(history.clone());
        let shown = c.items.len();
        c.hist.push_back(Hist::Rewind);
        c.on_event(Ev::History { session_id: "s".into(), messages: history.clone() });
        assert_eq!((c.input.as_str(), c.pics.len()), ("second", 1));
        assert_eq!(sent(&log, 2)[..], [Cmd::Rewind { session_id: "s".into(), message_index: 2 }, Cmd::GetHistory { session_id: "s".into() }]);
        c.on_event(Ev::Error { code: agent::REWIND_REFUSED.into(), message: "Cannot rewind while a turn is processing.".into() });
        assert_eq!((c.input.as_str(), c.pics.len()), ("", 0), "the message is still in the session");
        assert_eq!(c.undo, Some(Undo::Rewind), "Undo rewind still undoes the earlier rewind");
        assert!(matches!(c.items.last(), Some(Item::Note { text, .. }) if text == "Couldn't rewind: the coding agent said \"Cannot rewind while a turn is processing\". Nothing was removed."));
        // the transcript is as it was: the history that follows doesn't wipe the note
        assert!(!c.loading());
        c.on_event(Ev::History { session_id: "s".into(), messages: history.clone() });
        assert_eq!(c.items.len(), shown + 1);
        // what the user typed meanwhile stays
        c.hist.push_back(Hist::Rewind);
        c.on_event(Ev::History { session_id: "s".into(), messages: history });
        c.input = "second, but better".into();
        c.on_event(Ev::Error { code: agent::REWIND_REFUSED.into(), message: "Invalid message number: 2. Valid range: 1-1".into() });
        assert_eq!((c.input.as_str(), c.pics.len()), ("second, but better", 0));
    }

    /// An answer to the agent's question is text: pictures stay in the composer for the next message.
    #[test]
    fn pictures_wait_while_a_question_is_open() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.session = Some("s".into());
        c.running = true;
        panel_call(&mut c, "c1", QuestionKind::Ask, json!({"question": "Which store?"}));
        c.pics.push(Pic::new("image/png", png_b64(2, 2)));
        c.send(&env);
        assert_eq!((c.open_question().is_some(), c.pics.len()), (true, 1), "pictures alone don't answer");
        c.input = "SQLite".into();
        c.send(&env);
        assert_eq!(sent(&log, 1).last(), Some(&answer_cmd("c1", plan::answered("SQLite"))));
        assert_eq!(c.pics.len(), 1);
    }

    /// Pictures still being made when Enter is pressed go with the message once they're in; a
    /// message sent before its session exists takes its pictures along.
    #[test]
    fn a_message_waits_for_its_pictures() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.sync_env(&env);
        c.project = Some("/tmp".into());
        let png = png_b64(2, 3);
        let tx = c.pic_tx();
        c.input = "look".into();
        c.send(&env);
        assert_eq!((c.input.as_str(), c.running, c.send_after_pics), ("look", false, true));
        tx.send(PicIn::Pic(Pic::new("image/png", png.clone())));
        c.pump_pics(&env);
        assert!(!c.running, "not before the worker is done");
        drop(tx);
        c.pump_pics(&env);
        assert!(c.running && c.pics.is_empty());
        assert_eq!(sent(&log, 1)[0], Cmd::CreateSession { working_dir: Some("/tmp".into()) });
        let info = SessionInfo { session_id: "s".into(), title: None, working_dir: Some("/tmp".into()), status: "idle".into(), updated_at_ms: None };
        c.on_event(Ev::Attached { session: info });
        assert_eq!(sent(&log, 4).last(), Some(&Cmd::SendMessage { session_id: "s".into(), content: "look".into(), images: vec![("image/png".into(), png)] }));
    }

    /// Dropped files: pictures attach, other files go in as their paths, broken pictures say why.
    /// Without a project there's nowhere to send them.
    #[test]
    fn dropped_files_go_into_the_composer() {
        let dir = std::env::temp_dir().join(format!("lp-code-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("shot.PNG");
        image::RgbaImage::from_pixel(5, 4, image::Rgba([0, 0, 0, 0])).save_with_format(&shot, image::ImageFormat::Png).unwrap();
        let notes = dir.join("notes.txt");
        std::fs::write(&notes, "x").unwrap();
        let broken = dir.join("broken.jpg");
        std::fs::write(&broken, "not a picture").unwrap();
        let env = test_env();
        let mut c = screen();
        c.dropped(vec![shot.clone()]);
        assert!(matches!(c.out.last(), Some(Out::ToastErr(e)) if e.contains("folder")));
        assert_eq!(c.pics_on_way, 0);
        c.server = Some("s".into());
        c.project = Some(dir.to_string_lossy().into_owned());
        c.input = "compare".into();
        c.dropped(vec![shot, notes.clone(), broken]);
        let t0 = Instant::now();
        while c.making_pictures() && t0.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
            c.pump_pics(&env);
        }
        assert_eq!(c.pics.len(), 1);
        assert_eq!((c.pics[0].mime.as_str(), c.pics[0].size), ("image/jpeg", [5, 4]));
        assert_eq!(c.input, format!("compare\n{}\n", notes.display()));
        assert!(matches!(c.out.last(), Some(Out::ToastErr(e)) if e.starts_with("broken.jpg: ")), "the broken picture says why");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A chip is always 48 px high; a very wide or tall picture shows its middle rather than a
    /// sliver or a squashed copy.
    #[test]
    fn chips_keep_their_height_and_crop_odd_shapes() {
        let pic = |w: u32, h: u32| Pic::new("image/png", png_b64(w, h));
        assert_eq!(chip_size(&pic(1280, 720)), vec2(CHIP_H * 1280.0 / 720.0, CHIP_H));
        assert_eq!(chip_size(&pic(1280, 240)), vec2(CHIP_H * 2.2, CHIP_H));
        assert_eq!(chip_size(&pic(100, 400)), vec2(CHIP_H * 0.75, CHIP_H));
        assert_eq!(chip_size(&Pic::new("image/png", "not base64".into())), vec2(CHIP_H, CHIP_H));
        let wide = cover_uv(&pic(1280, 240), chip_size(&pic(1280, 240)));
        assert!((wide.width() - 2.2 * 240.0 / 1280.0).abs() < 1e-4 && wide.height() == 1.0 && (wide.center().x - 0.5).abs() < 1e-4);
        let tall = cover_uv(&pic(100, 400), vec2(36.0, 48.0));
        assert!(tall.width() == 1.0 && (tall.height() - 100.0 / 400.0 * 48.0 / 36.0).abs() < 1e-4);
        assert_eq!(cover_uv(&pic(160, 90), vec2(160.0, 90.0)), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)));
    }

    fn test_env() -> Env {
        Env {
            status: Status::Ready,
            n_ctx: 32_768,
            model_name: "m".into(),
            model_id: "qwen4-unbound".into(),
            sizes: (14.0, 13.0, 12.0),
            sidebar_open: true,
            port: 8080,
            remote: false,
            think: Effort::High,
            memory: false,
        }
    }

    #[test]
    fn a_task_stops_when_the_model_does() {
        let (mut c, log) = recorded();
        let env = test_env();
        c.session = Some("s".into());
        c.watch_model(&env);
        c.running = true;
        c.watch_model(&env);
        assert!(c.items.is_empty(), "nothing while the model is up");
        let gone = Env { status: Status::Stopping, ..test_env() };
        c.watch_model(&gone);
        assert_eq!(sent(&log, 1)[0], Cmd::Cancel { session_id: "s".into() });
        assert!(matches!(c.items.last(), Some(Item::Note { text, .. }) if text.starts_with("The model stopped")));
        // once
        c.watch_model(&Env { status: Status::Stopped, ..test_env() });
        assert_eq!(c.items.len(), 1);
    }

    #[test]
    fn a_stopped_command_doesnt_say_it_succeeded() {
        let mut c = screen();
        c.session = Some("s".into());
        c.running = true;
        let sid = || "s".to_string();
        for id in ["c1", "c2"] {
            c.on_event(Ev::ToolStart { session_id: sid(), call_id: id.into(), name: "bash".into() });
            c.on_event(Ev::ToolInputDelta { session_id: sid(), call_id: id.into(), delta: r#"{"command":"sleep 9"}"#.into() });
            c.on_event(Ev::ToolExec { session_id: sid(), call_id: id.into(), name: "bash".into() });
            if id == "c2" {
                c.stopping = true;
            }
            c.on_event(Ev::ToolDone { session_id: sid(), call_id: id.into(), name: "bash".into(), output: NO_OUTPUT.into(), error: None });
        }
        let st = steps(&c);
        assert_eq!((st[0].state, st[0].output.as_str()), (StepState::Done, NO_OUTPUT), "a command that printed nothing");
        assert_eq!((st[1].state, st[1].output.as_str(), st[1].open), (StepState::Stopped, "", false), "one that was stopped");
    }


    /// Stop while Review mode takes its snapshot: the message never goes, and comes back to the
    /// composer with its pictures (before what was typed since); the transcript loses it, and the
    /// next message tells the agent of the files rejected.
    #[test]
    fn stop_while_the_snapshot_is_taken_gives_the_message_back() {
        let dir = project_dir("review-give-back");
        let env = test_env();
        let (mut c, _log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        c.review.rejected = vec!["old.txt".into()];
        c.input = "refactor the parser".into();
        c.pics = vec![Pic::new("image/jpeg", "AAAA".into())];
        c.send(&env);
        assert!(c.held.is_some() && c.input.is_empty() && c.pics.is_empty());
        c.input = "and the lexer".into();
        c.cancel();
        settle(&mut c);
        assert_eq!((c.input.as_str(), c.pics.len()), ("refactor the parser\nand the lexer", 1));
        assert_eq!(c.review.rejected, ["old.txt"]);
        assert!(c.items.is_empty(), "{:?}", c.items.len());
        assert!(!c.running && !c.review.armed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stop while jcode makes the session for a first message: the same, and the session it makes
    /// anyway isn't taken.
    #[test]
    fn stop_while_the_session_is_made_gives_the_message_back() {
        let env = test_env();
        let (mut c, log) = recorded();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.input = "write the tests".into();
        c.pics = vec![Pic::new("image/png", png_b64(2, 2))];
        c.send(&env);
        assert!(c.running && c.queued_send.is_some() && c.input.is_empty());
        c.cancel();
        assert!(!c.running && c.queued_send.is_none());
        assert_eq!((c.input.as_str(), c.pics.len()), ("write the tests", 1));
        assert!(c.items.is_empty());
        c.on_event(Ev::Attached { session: SessionInfo { session_id: "s".into(), title: None, working_dir: Some("/p".into()), status: "idle".into(), updated_at_ms: None } });
        assert_eq!(c.session, None);
        let cmds = sent(&log, 1);
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::SendMessage { .. })), "{cmds:?}");
    }

    /// The messages the screen has sent so far.
    fn messages(log: &std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>) -> Vec<String> {
        log.lock().unwrap().iter().filter_map(|c| if let Cmd::SendMessage { content, .. } = c { Some(content.clone()) } else { None }).collect()
    }

    /// The commands recorded so far, once `done` holds for them (or after 5 s).
    fn sent_until(log: &std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>, done: impl Fn(&[Cmd]) -> bool) -> Vec<Cmd> {
        let t0 = Instant::now();
        while !done(&log.lock().unwrap()) && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        log.lock().unwrap().clone()
    }

    /// The approval modes the gate was told, in order.
    fn modes(cmds: &[Cmd]) -> Vec<ApprovalMode> {
        cmds.iter().filter_map(|c| if let Cmd::SetApprovalMode { mode, .. } = c { Some(*mode) } else { None }).collect()
    }

    /// A message is among them.
    fn a_message(cmds: &[Cmd]) -> bool {
        cmds.iter().any(|c| matches!(c, Cmd::SendMessage { .. }))
    }

    /// Stop while the snapshot is taken, then send again before it's done: the new message waits
    /// for a snapshot of its own, so all the agent's changes are listed, and the user's text can
    /// be put back. (The store's lock holds the second snapshot back, as a slow one would.)
    #[test]
    fn a_message_sent_again_after_stop_waits_for_its_own_snapshot() {
        let dir = project_dir("review-resend");
        let path = |f: &str| Path::new(&dir).join(f);
        std::fs::write(path("a.txt"), "the user's text\n").unwrap();
        let env = test_env();
        let (mut c, log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        c.input = "first try".into();
        c.send(&env);
        c.cancel();
        // the first snapshot ends, unseen: its result waits for the screen
        let (job, rx) = c.review.running.take().expect("the first snapshot is being taken");
        let (tx, waiting) = channel();
        tx.send(rx.recv_timeout(Duration::from_secs(10)).unwrap()).unwrap();
        c.review.running = Some((job, waiting));
        let store = c.review.store.clone();
        let lock = store.lock().unwrap();
        c.input = "second try".into();
        c.send(&env);
        let held = c.held.as_ref().map(|h| h.id).expect("nothing goes before its own snapshot");
        assert!(c.review.running.as_ref().is_some_and(|(j, _)| *j == Job::Prepare(Then::Send(held))), "the first snapshot was seen");
        assert!(messages(&log).is_empty());
        drop(lock);
        settle(&mut c);
        sent_until(&log, a_message);
        assert_eq!(messages(&log), ["second try"]);
        assert!(c.review.armed);
        // the agent's work
        std::fs::write(path("a.txt"), "the agent's text\n").unwrap();
        std::fs::write(path("new.txt"), "the agent's file\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        let rows: Vec<&str> = c.review.rows.iter().map(|r| r.change.path.as_str()).collect();
        assert_eq!(rows, ["a.txt", "new.txt"]);
        assert!(c.test_step("REJECTALL", &env));
        settle(&mut c);
        assert_eq!(std::fs::read_to_string(path("a.txt")).unwrap(), "the user's text\n");
        assert!(!path("new.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review, Ask, then Review again during a task: the task's snapshot still covers it. A second
    /// one would take the agent's changes so far for the user's.
    #[test]
    fn review_chosen_again_during_a_task_keeps_its_snapshot() {
        let dir = project_dir("review-again");
        let path = |f: &str| Path::new(&dir).join(f);
        std::fs::write(path("a.txt"), "the user's text\n").unwrap();
        let env = test_env();
        let (mut c, log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.session = Some("s".into());
        c.input = "go".into();
        c.send(&env);
        c.set_approval_mode(ApprovalMode::Review);
        settle(&mut c);
        assert!(c.review.armed);
        // the agent's work, unasked
        std::fs::write(path("a.txt"), "the agent's text\n").unwrap();
        c.set_approval_mode(ApprovalMode::Ask);
        c.set_approval_mode(ApprovalMode::Review);
        settle(&mut c);
        let told = modes(&sent_until(&log, |c| modes(c).len() >= 3));
        assert_eq!(told, [ApprovalMode::Review, ApprovalMode::Ask, ApprovalMode::Review]);
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        let rows: Vec<&str> = c.review.rows.iter().map(|r| r.change.path.as_str()).collect();
        assert_eq!(rows, ["a.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn attached(c: &mut CodeScreen, dir: &str) {
        c.on_event(Ev::Attached { session: SessionInfo { session_id: "s".into(), title: None, working_dir: Some(dir.into()), status: "idle".into(), updated_at_ms: None } });
    }

    /// Review picked just after a new session's first message, while jcode makes the session:
    /// the snapshot is taken first, and the task's changes are listed.
    #[test]
    fn review_picked_while_a_new_sessions_message_waits_snapshots_first() {
        let dir = project_dir("review-new-session");
        let path = |f: &str| Path::new(&dir).join(f);
        std::fs::write(path("a.txt"), "the user's text\n").unwrap();
        let env = test_env();
        let (mut c, log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.input = "rewrite a.txt".into();
        c.send(&env);
        assert!(c.running && c.session.is_none());
        c.set_approval_mode(ApprovalMode::Review);
        settle(&mut c);
        assert!(c.review.armed);
        attached(&mut c, &dir);
        assert_eq!(modes(&sent_until(&log, a_message)), [ApprovalMode::Review], "the snapshot was taken before the session came");
        // the agent's work, unasked
        std::fs::write(path("a.txt"), "the agent's text\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        let rows: Vec<&str> = c.review.rows.iter().map(|r| r.change.path.as_str()).collect();
        assert_eq!(rows, ["a.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same, the session coming before the snapshot is taken: the gate hears the mode the
    /// message was sent in, then Review once the snapshot is taken.
    #[test]
    fn the_gate_hears_review_once_the_snapshot_is_taken() {
        let dir = project_dir("review-new-session-slow");
        let env = test_env();
        let (mut c, log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.input = "go".into();
        c.send(&env);
        let store = c.review.store.clone();
        let lock = store.lock().unwrap();
        c.set_approval_mode(ApprovalMode::Review);
        attached(&mut c, &dir);
        assert_eq!(modes(&sent_until(&log, a_message)), [ApprovalMode::Ask]);
        assert_eq!(messages(&log), ["go"]);
        drop(lock);
        settle(&mut c);
        assert!(c.review.armed);
        assert_eq!(modes(&sent_until(&log, |c| modes(c).len() >= 2)), [ApprovalMode::Ask, ApprovalMode::Review]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Try again after the coding agent stopped: the session shown goes back on (jcode gives its
    /// transcript back) and the next message goes on with it; a compaction it died in doesn't
    /// keep the composer locked. Try again starts a real engine unless `LLM_PANEL_CODE_MOCK` is
    /// set, so this runs only with it: `LLM_PANEL_CODE_MOCK=1 cargo test --release try_again`.
    #[test]
    fn try_again_puts_the_session_back_on() {
        if std::env::var("LLM_PANEL_CODE_MOCK").map_or(true, |v| v.is_empty()) {
            eprintln!("left out: needs LLM_PANEL_CODE_MOCK=1 (Try again would start the real jcode)");
            return;
        }
        let env = test_env();
        let mut c = screen();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.server = Some("jcode".into());
        c.session = Some("s".into());
        c.title = Some("Fix the parser".into());
        c.items.push(Item::User { text: "Fix the parser".into(), pics: vec![], steer: false, queued: false });
        c.compacting = true;
        c.compaction = Some(Compaction { mark: None, t0: Instant::now(), next: Instant::now() });
        // it stops, and stops again while starting
        for _ in 0..2 {
            c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "jcode exited".into() });
            c.acts.push(A::Retry);
            c.apply(&env);
        }
        // the new engine (a recorder here) says hello
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), crate::repaint::Repaint::default()));
        c.on_event(Ev::HelloOk { version: 1, server: "recorder".into(), capabilities: vec![] });
        assert_eq!(c.session.as_deref(), Some("s"));
        assert!(!c.compacting && c.compaction.is_none());
        let s = || "s".to_string();
        let cmds = sent_until(&log, |c| c.contains(&Cmd::GetHistory { session_id: s() }));
        assert!(cmds.contains(&Cmd::AttachSession { session_id: s() }) && cmds.contains(&Cmd::GetHistory { session_id: s() }), "{cmds:?}");
        c.on_event(Ev::History { session_id: s(), messages: vec![msg("user", "Fix the parser"), msg("assistant", "Fixed.")] });
        assert!(matches!(c.items.first(), Some(Item::User { text, .. }) if text == "Fix the parser"));
        assert!(c.can_send(&env));
        c.input = "now add tests".into();
        c.send(&env);
        let cmds = sent_until(&log, a_message);
        assert!(cmds.iter().any(|c| matches!(c, Cmd::SendMessage { session_id, content, .. } if session_id == "s" && content == "now add tests")), "{cmds:?}");
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::CreateSession { .. })));
    }

    /// Try again while Review takes the snapshot for a message: once taken, the message goes, to a
    /// new session as it would have, and the session put back doesn't drop it. Needs
    /// `LLM_PANEL_CODE_MOCK=1`, as above.
    #[test]
    fn try_again_keeps_a_message_waiting_for_its_snapshot() {
        if std::env::var("LLM_PANEL_CODE_MOCK").map_or(true, |v| v.is_empty()) {
            eprintln!("left out: needs LLM_PANEL_CODE_MOCK=1 (Try again would start the real jcode)");
            return;
        }
        let dir = project_dir("review-try-again");
        let env = test_env();
        let (mut c, _) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        let store = c.review.store.clone();
        let lock = store.lock().unwrap();
        c.input = "go on".into();
        c.send(&env);
        assert!(c.held.is_some());
        c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "jcode exited".into() });
        c.acts.push(A::Retry);
        c.apply(&env);
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), crate::repaint::Repaint::default()));
        drop(lock);
        settle(&mut c);
        assert!(c.queued_send.is_some());
        c.on_event(Ev::HelloOk { version: 1, server: "recorder".into(), capabilities: vec![] });
        assert!(c.queued_send.is_some() && c.session.is_none(), "the message still waits for its session");
        let cmds = sent_until(&log, |c| c.iter().any(|c| matches!(c, Cmd::ListSessions { .. })));
        assert!(cmds.iter().any(|c| matches!(c, Cmd::CreateSession { .. })), "{cmds:?}");
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::AttachSession { .. })), "{cmds:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
