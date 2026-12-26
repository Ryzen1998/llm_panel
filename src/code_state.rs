//! The Code screen's state and rules, apart from the drawing (`qt/src/code.rs` shows them): projects and sessions, the transcript (items and tool steps, diffs), approval
//! and question cards, plan cards, the approval modes and Review's snapshot jobs, rewind and undo,
//! compaction, pictures in the composer, the queue of sends and the loop guard.
//!
//! Nothing here draws. A view calls [`CodeState::pump`] whenever it's woken (by the `Repaint` it
//! gave, or at [`CodeState::wake`]), reads the public fields to draw, sends what the user does as
//! [`Act`]s through [`CodeState::act`] (or the methods they call), and takes the app-level
//! requests from [`CodeState::take_out`]. The agent itself runs in an `agent::Engine` that the
//! state starts with its [`Starter`] (DeepSeek Harness, `dsh`).
use crate::agent::{self, AlwaysRule, ApprovalMode, Cmd, DownReason, Engine, Ev, HistoryMessage, HistoryTool, PermissionDecision, QuestionKind, SessionInfo, StopReason, TodoItem};
use crate::code_models::Need;
use crate::dsh::conv::COMPACTED;
use crate::dsh::procs::Helper;
use crate::effort::Effort;
use crate::mcp;
use crate::plan;
use crate::repaint::Repaint;
use crate::review;
use crate::server::Status;
use crate::shot::Phase;
use crate::transcript::Items;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Most of a tool's output kept in memory; the middle of a longer one is dropped.
pub const OUTPUT_CAP: usize = 512 * 1024;
pub const OUTPUT_HEAD: usize = 64 * 1024;
/// Files bigger than this aren't read to build a diff.
pub const DIFF_FILE_CAP: u64 = 2 * 1024 * 1024;
pub const MAX_PROJECTS: usize = 12;

/// Makes the coding agent's engine.
pub type Starter = Box<dyn FnMut() -> Box<dyn agent::Backend> + Send>;

/// What Review mode needs to know of the view's terminal: how often Enter, a paste or Run reached
/// the shell, and whether a command runs in it now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermInfo {
    pub activity: u64,
    pub busy: bool,
}

/// How a line in the transcript is tinted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Faint,
    Warn,
    Err,
}

/// The icon of a note or a step, by meaning; each view has its own glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Stop,
    Warning,
    Compact,
    Undo,
    Plug,
    File,
    Edit,
    Write,
    Patch,
    Terminal,
    Search,
    Todo,
    Web,
    Camera,
    Tool,
}

impl Glyph {
    /// Its name, as the Qt app's icon set names it.
    pub fn key(self) -> &'static str {
        match self {
            Glyph::Stop => "stop",
            Glyph::Warning => "warning",
            Glyph::Compact => "compact",
            Glyph::Undo => "undo",
            Glyph::Plug => "plug",
            Glyph::File => "file",
            Glyph::Edit => "edit",
            Glyph::Write => "write",
            Glyph::Patch => "patch",
            Glyph::Terminal => "terminal",
            Glyph::Search => "search",
            Glyph::Todo => "todo",
            Glyph::Web => "web",
            Glyph::Camera => "camera",
            Glyph::Tool => "tool",
        }
    }
}

impl Tone {
    pub fn key(self) -> &'static str {
        match self {
            Tone::Faint => "faint",
            Tone::Warn => "warn",
            Tone::Err => "err",
        }
    }
}

/// What the screen needs from the rest of the app, each frame.
pub struct Env {
    pub status: Status,
    pub n_ctx: u64,
    /// The active profile's display name and the id it sends to the server.
    pub model_name: String,
    pub model_id: String,
    /// The active model profile is a remote server.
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
    /// The models picked for Plan and Build (profile ids): save them.
    Models(Option<String>, Option<String>),
    /// Show this picture big (its key and base64 JPEG, as Chat's pictures).
    OpenImage(u64, String),
}

// ======================================================================= pictures
// ======================================================================= pictures

/// A picture for the agent, in the composer or the transcript: a JPEG at most 1280 px a side, made
/// by `store::image_attachment` (or one a resumed session sent before).
#[derive(Clone, Debug, PartialEq)]
pub struct Pic {
    /// MIME type and plain base64, as the agent takes them.
    pub mime: String,
    pub data: Arc<str>,
    /// Its small copy's key (the same as Chat's for the same picture).
    pub key: u64,
    /// Width and height in pixels, from the file's header; 0 if it couldn't be read.
    pub size: [u32; 2],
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
        Pic { mime: mime.into(), data: data.into(), key, size }
    }

    /// From a pasted, dropped or picked picture.
    pub fn of(a: crate::store::Attachment) -> Pic {
        Pic::new("image/jpeg", a.data)
    }

    pub fn image(&self) -> agent::Image {
        (self.mime.clone(), self.data.to_string())
    }
}

/// What the agent gets as the text of a message that is only pictures. The transcript leaves it out.
pub fn pictures_only(n: usize) -> String {
    if n == 1 { "See the attached picture.".into() } else { "See the attached pictures.".into() }
}

/// The text the user typed with `n` pictures: the message's text without [`pictures_only`].
pub fn typed_with_pics(text: &str, n: usize) -> &str {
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
pub struct PicTx(Sender<PicIn>, Repaint);

impl PicTx {
    pub fn send(&self, p: PicIn) {
        let _ = self.0.send(p);
        self.1.request_repaint();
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
pub enum StepState {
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
pub enum DKind {
    Hunk,
    Ctx,
    Add,
    Del,
}

pub struct DLine {
    pub kind: DKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

pub struct Diff {
    pub lines: Vec<DLine>,
    pub added: usize,
    pub removed: usize,
    /// The file didn't exist.
    pub created: bool,
    /// Line numbers are the file's (false: diffed from the edit's text alone).
    pub exact: bool,
}

pub struct Step {
    pub call_id: String,
    pub name: String,
    /// Input JSON as it streams in.
    pub raw: String,
    pub input: Value,
    pub state: StepState,
    pub output: String,
    /// Bytes dropped from the middle of a very long output.
    pub dropped: usize,
    pub error: Option<String>,
    pub t0: Option<Instant>,
    pub secs: Option<f64>,
    pub open: bool,
    /// Show the whole output or diff instead of a preview.
    pub all: bool,
    pub diff: Option<Arc<Diff>>,
    /// The permission request waiting on this step.
    pub request: Option<String>,
    pub description: String,
    /// Why the call asks although the mode lets calls run (it can only be allowed once).
    pub reason: Option<String>,
    pub decision: Option<PermissionDecision>,
    /// For a plan update: the plan it left.
    pub todos: Option<Vec<TodoItem>>,
    /// It never got a result: the session was stopped or closed while it ran.
    pub unfinished: bool,
    /// The question or plan this call waits on the user for.
    pub ask: Option<Ask>,
    /// What the user's answer told the agent, until the call's result says it.
    pub reply: Option<String>,
    /// Its command went on running after the step ended (DeepSeek Harness): the Running list's row
    /// and the step's line ("in background", "exited with code 3 after 4s").
    pub background: Option<agent::Background>,
    /// A subagent's call that had a card (the subagent's session): it outlives the agent's turn.
    pub helper: Option<String>,
}

/// A question or plan put to the user, while it waits.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub request_id: String,
    pub kind: QuestionKind,
    /// The question, or the plan (Markdown).
    pub text: String,
    pub options: Vec<String>,
}

impl Step {
    pub fn new(call_id: String, name: String) -> Self {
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
            background: None,
            helper: None,
        }
    }

    /// Parses the streamed input once it's complete (and builds the diff for edits).
    pub fn settle_input(&mut self, project: Option<&str>) {
        if self.input.is_null() && !self.raw.trim().is_empty() {
            self.input = serde_json::from_str(&self.raw).unwrap_or_else(|_| Value::String(self.raw.clone()));
        }
        if !self.input.is_null() {
            // (a file written is long: once is enough)
            self.raw = String::new();
        }
        if self.diff.is_none() {
            self.diff = diff_for(&self.name, &self.input, project).map(Arc::new);
        }
    }

    pub fn push_output(&mut self, s: &str) {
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
    pub fn mark_unfinished(&mut self) {
        self.state = StepState::Stopped;
        self.unfinished = true;
        // (it started: worded as run, not as refused)
        self.t0.get_or_insert_with(Instant::now);
    }

    /// Plan mode refused it at the gate (it never ran): the gate's words are its error.
    pub fn refused_in_plan(&self) -> bool {
        self.state == StepState::Denied && self.error.as_deref().is_some_and(is_plan_refusal)
    }

    pub fn finished(&self) -> bool {
        matches!(self.state, StepState::Done | StepState::Failed | StepState::Denied | StepState::Stopped)
    }

    pub fn kind(&self) -> Kind {
        kind_of(&self.name)
    }
}

/// How a tool is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Edit,
    Write,
    Patch,
    Run,
    Search,
    Todo,
    Web,
    /// A tool of an MCP server.
    Mcp,
    Other,
}

pub fn kind_of(name: &str) -> Kind {
    if name.starts_with("mcp__") {
        return Kind::Mcp;
    }
    match name {
        "read" | "read_file" | "view" => Kind::Read,
        "edit" | "multiedit" | "str_replace" | "str_replace_editor" => Kind::Edit,
        "write" | "create" | "write_file" => Kind::Write,
        "apply_patch" | "patch" => Kind::Patch,
        "bash" | "pwsh" | "shell" | "run" | "exec" => Kind::Run,
        "grep" | "glob" | "ls" | "find" | "search" => Kind::Search,
        "todo" | "todowrite" | "plan" => Kind::Todo,
        "web_search" | "web_fetch" | "webfetch" | "websearch" | "fetch" => Kind::Web,
        _ => Kind::Other,
    }
}

pub enum Item {
    /// `by`: the model that answered it, by name (`None`: nobody can say, or none did yet).
    User { text: String, pics: Vec<Pic>, steer: bool, queued: bool, by: Option<String> },
    Thinking { text: String, secs: Option<f64>, live: bool, t0: Instant, open: bool },
    Text { text: String, id: Option<String> },
    Step(Box<Step>),
    Note { icon: Glyph, text: String, tone: Tone },
    /// This model works from here on; `goes_to`: who gets what it reads (`None`: this computer).
    Model { name: String, goes_to: Option<String> },
    End { secs: f64, ok: bool, steps: usize },
}

/// What a `history` reply is for (one per `get_history` sent, in order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hist {
    /// Rebuild the transcript from it.
    Rebuild,
    /// Find the last user turn, rewind before it, then rebuild.
    Rewind,
    /// Only notice a compaction.
    Glance,
    /// See whether the compaction asked for has finished.
    Compaction,
}

/// What "Undo rewind" goes back to.
#[derive(Clone, Debug, PartialEq)]
pub enum Undo {
    /// The engine's own undo: the session gets back what the rewind removed.
    Rewind,
    /// This session, as its first turn's rewind left it: a session's first message
    /// can't be taken back, so that rewind started a new session instead. Going back is resuming it.
    Resume(String),
}

/// A rewind the engine hasn't answered yet: what it put in the composer, and what Undo rewind did before
/// it, to put back if it's refused.
pub struct Rewinding {
    pub words: String,
    pub pics: Vec<Pic>,
    pub undo: Option<Undo>,
}

/// What the screen says when a first turn's rewind starts a new session.
pub const FIRST_TURN_REWOUND: &str = "Rewound to the start. Your next message opens a new session.";

/// A compaction the engine has accepted: the screen rereads the history until its note about it
/// changes.
pub struct Compaction {
    /// The history's compaction note before it started.
    pub mark: Option<String>,
    pub t0: Instant,
    pub next: Instant,
}

/// The `context` request for a resumed session, sent a moment after the attach.
pub struct CtxQuery {
    pub at: Instant,
    pub sent: bool,
}

/// How often, and for how long, the screen looks for the end of a compaction.
pub const COMPACT_POLL: Duration = Duration::from_millis(1500);
/// How long after the last subagent went a turn may still start by its result.
pub const HELPERS_QUIET: Duration = Duration::from_secs(2);
pub const CTX_QUERY_WAIT: Duration = Duration::from_millis(400);
/// How long a send waits for a transcript on its way (it would wipe what's sent meanwhile).
pub const LOAD_WAIT: Duration = Duration::from_secs(5);
/// A call failing the same way this many times in a row stops the turn: the agent is stuck (a
/// model can keep retrying the same mistake a thousand times).
pub const STUCK_AFTER: u32 = 3;
pub const COMPACT_WAIT: Duration = Duration::from_secs(120);

/// Clicks collected while drawing, applied after.
pub enum Act {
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

pub struct CodeState {
    /// Tells the view that something changed (worker threads and the engine call it).
    pub repaint: Repaint,
    /// Makes the coding agent's engine when the screen first needs it, and again on Try again.
    pub starter: Starter,
    /// The view's terminal, as Review mode needs to know it (the view keeps it current).
    pub term: TermInfo,
    /// The soonest time the view should call [`CodeState::pump`] again without a repaint.
    pub wake: Option<Instant>,
    pub engine: Option<Engine>,
    /// e.g. `dsh`, once the engine said hello.
    pub server: Option<String>,
    pub down: Option<(DownReason, String)>,
    pub projects: Vec<String>,
    pub project: Option<String>,
    pub sessions: Vec<SessionInfo>,
    pub session: Option<String>,
    pub title: Option<String>,
    pub model: Option<String>,
    pub items: Items,
    pub running: bool,
    pub turn_t0: Option<Instant>,
    pub turn_steps: usize,
    /// The turn's latest failed call, as [`failure_key`] says, and how many times in a row it failed.
    pub stuck: Option<(String, u32)>,
    /// When that was: web calls begun before it were made together with it.
    pub stuck_at: Option<Instant>,
    /// A compaction the user asked for is on its way: nothing is sent until it's over.
    pub compacting: bool,
    /// The older messages are being summed up, by hand or by itself in a task: since when, in ms
    /// since 1970.
    pub summing: Option<i64>,
    pub phase: String,
    pub ctx_used: Option<u64>,
    /// The session was compacted since `ctx_used` was measured: its new size is known after the
    /// next reply.
    pub ctx_stale: bool,
    /// `ctx_used` is an estimate, for the time from a compaction to the next reply.
    pub ctx_about: bool,
    pub budget: Option<u64>,
    /// The session's "Always allow" rules.
    pub rules: Vec<AlwaysRule>,
    /// Tool calls of the resumed session that never finished (from the `context` reply).
    pub unfinished: Vec<HistoryTool>,
    pub ctx_query: Option<CtxQuery>,
    pub compaction: Option<Compaction>,
    /// The history's note about the session's last compaction, as of the last history reply.
    pub compact_mark: Option<String>,
    pub input: String,
    /// Pictures waiting in the composer: they go with the next message.
    pub pics: Vec<Pic>,
    /// Where pictures made on worker threads (pasted, dropped, picked) arrive.
    pub pics_tx: Sender<PicIn>,
    pub pics_rx: Receiver<PicIn>,
    /// Workers still making pictures.
    pub pics_on_way: usize,
    /// Send what's in the composer once the pictures on their way are in.
    pub send_after_pics: bool,
    /// What the user sent and the agent can't take yet ([`CodeState::submit`]).
    pub waits: Option<Waits>,
    /// How many reviewed tasks have ended with files listed: the view shows them at each.
    pub review_ends: u64,
    /// The message that starts a turn, until the agent has taken it: given back if it never does.
    pub on_way: Option<Held>,
    /// The same message once the engine took it, until the agent has read it: a Stop before that gives
    /// it back.
    pub taken: Option<Held>,
    /// How many Stops the engine hasn't answered yet ([`Ev::Unread`]).
    pub stops: usize,
    /// How many messages this engine was sent during tasks.
    pub steered: usize,
    /// What was sent in a session left at work: the engine says what of it wasn't read.
    pub left: Vec<Left>,
    /// Sessions whose unread messages came back as the engine died: the next one still has them.
    pub took_back: BTreeSet<String>,
    /// Messages in the composer that the session keeps too, until they go another way.
    pub leftover: Option<Leftover>,
    /// The session's subagents at work; they may go on after its turn.
    pub helpers: Vec<Helper>,
    /// When that last changed.
    pub helpers_at: Option<Instant>,
    /// Stop was pressed for them, with no turn running.
    pub helpers_stopping: bool,
    /// The message that started this turn is back in the composer: its end leaves no row.
    pub turn_gone: bool,
    pub focus_input: bool,
    pub scroll_bottom: bool,
    pub hist: VecDeque<Hist>,
    /// When the last transcript (resume, rewind, undo) was asked for.
    pub loading: Option<Instant>,
    /// The Think level (from the app, each frame).
    pub think: Effort,
    /// The reasoning effort a session is known to have: (session, `Effort::api`). Known only once
    /// this screen has given the session its level: before that, a report can be
    /// of the level it had before.
    pub effort: Option<(String, String)>,
    /// The session's plan as last reported (replies can overtake a history rebuild).
    pub todos: Option<Vec<TodoItem>>,
    /// The screen asked for the engine; it starts once the model's context size is known.
    pub want_engine: bool,
    pub created: Instant,
    /// Stop was asked for and the turn hasn't ended yet.
    pub stopping: bool,
    /// The model was up at the last frame (a task stops when it goes away).
    pub model_up: bool,
    /// A message waiting for `create_session` to answer, with its pictures.
    pub queued_send: Option<(String, Vec<agent::Image>)>,
    /// That message as the user sent it: what Stop gives back.
    pub unsent: Option<Held>,
    /// After Try again: the session to put back on once the new engine is up.
    pub reattach: Option<String>,
    /// The engine went because the screen was left (`reattach` comes back with it): what the
    /// transcript shows is still right, and stays.
    pub parked: bool,
    /// The rows on show are from before the screen was left: the history is put against them.
    returning: bool,
    /// Offers "Undo rewind" after a rewind, until the next message.
    pub undo: Option<Undo>,
    pub rewinding: Option<Rewinding>,
    pub out: Vec<Out>,
    /// The screen is on show this frame (set by the app).
    pub visible: bool,
    /// Each project's approval mode, by folder (Ask when not set).
    pub modes: BTreeMap<String, ApprovalMode>,
    /// The mode the gate was last given, and for which session (`sync_gate`).
    gate_mode: std::cell::RefCell<Option<(String, ApprovalMode)>>,
    /// Review mode for the open project: its snapshot and the changes waiting for the user.
    pub review: Review,
    /// A message held back while Review mode takes its snapshot.
    pub held: Option<Held>,
    /// Messages held so far (numbers the next).
    pub held_seq: u64,
    /// The open session's MCP servers, as the engine reported them.
    pub mcp: McpLive,
    /// The open project's own MCP servers that wait for the user's answer.
    pub mcp_ask: Option<McpAsk>,
    /// MCP servers on for the open project: the user's, and the project's own.
    pub mcp_on: (usize, usize),
    /// `~/local-llm/mcp.json` couldn't be read (none of its servers are given).
    pub mcp_broken: bool,
    /// The terminal's Run command per project folder.
    pub run_cmds: BTreeMap<String, String>,
    /// The mode each project was in before Plan mode (where Shift+Tab goes back to, and what an
    /// approved plan builds in unless the user picks another).
    pub plan_from: BTreeMap<String, ApprovalMode>,
    /// The mode picked on the plan card.
    pub build_pick: Option<ApprovalMode>,
    /// An approved plan waiting for Review mode's snapshot before the agent hears of it.
    pub pending_build: Option<PendingBuild>,
    /// The models for Plan and Build (`code_models`).
    pub models: crate::code_models::CodeModels,
}

/// An approved plan that builds in Review mode, while the snapshot is taken.
pub struct PendingBuild {
    pub call_id: String,
    /// The plan card, put back if the snapshot fails.
    pub ask: Ask,
    /// What the agent is told once the snapshot is there.
    pub reply: String,
}

/// The card that asks about a project's own MCP servers.
pub struct McpAsk {
    pub dir: String,
    pub servers: Vec<mcp::ProjectServer>,
    /// Some were allowed before and have changed since.
    pub changed: bool,
}

/// What the engine said about each session's MCP servers.
#[derive(Default)]
pub struct McpLive {
    /// (tools, servers that failed to start), once they have started.
    pub ready: HashMap<String, (usize, Vec<String>)>,
    /// The MCP tools the model is offered.
    pub tools: HashMap<String, Vec<agent::ToolInfo>>,
}

/// Said in the transcript when MCP servers didn't start.
pub fn mcp_failed_note(failed: &[String]) -> String {
    match failed {
        [one] => format!("The MCP server {one} didn't start, so its tools aren't available in this session. Check it on the MCP page."),
        _ => format!("The MCP servers {} didn't start, so their tools aren't available in this session. Check them on the MCP page.", failed.join(", ")),
    }
}

/// A session left while its agent worked: the message that started the turn, and those sent during it.
pub struct Left {
    pub session: String,
    pub first: Option<Held>,
    pub steers: Vec<(String, Vec<Pic>)>,
}

/// Messages no agent read, back in the composer ([`Ev::Leftover`]).
#[derive(Clone, Debug, Default)]
pub struct Leftover {
    pub session: String,
    pub ids: Vec<String>,
    /// What of them stands at the composer's start: the words, and the pictures' keys.
    pub text: String,
    pub pics: Vec<u64>,
    /// They were given back before the session told of them, so where in the composer isn't known.
    pub mixed: bool,
    /// How many the transcript still has to say so of.
    pub told: usize,
}

/// A message waiting for Review mode's snapshot before it goes to the agent.
pub struct Held {
    /// Numbers its snapshot job: a snapshot taken for a message since stopped isn't this one's.
    pub id: u64,
    /// What the agent gets (the user's text, and the note about rejected files).
    pub content: String,
    /// What the user typed, and the pictures sent with it: put back if the snapshot fails.
    pub text: String,
    pub pics: Vec<Pic>,
    pub rejected: Vec<String>,
    /// Where its items start in the transcript.
    pub at: usize,
}

/// A message that waits for something that passes by itself. Its words and pictures stay in the
/// composer, where an edit takes it back.
pub struct Waits {
    pub text: String,
    /// What for: "model", "compact", "agent" (it starts, or opens a session) or "pictures".
    pub why: &'static str,
    /// When the model was asked to start, and whether it was seen loading since.
    asked: Option<Instant>,
    loading: bool,
}

/// What became of a message ([`CodeState::submit`]).
#[derive(Debug, PartialEq)]
pub enum Sent {
    /// The agent has it: it leaves the composer.
    Taken,
    /// It stays in the composer and goes by itself.
    Waits,
    /// It stays in the composer, and this is why.
    Kept(String),
    /// There was nothing to send.
    Nothing,
}

/// How long a model asked to start may still read as stopped.
const START_WAIT: Duration = Duration::from_secs(5);

/// Review mode, for the open project. The store does its file work on a thread, one job at a
/// time; the screen keeps the list of changes it last reported.
#[derive(Default)]
pub struct Review {
    pub project: Option<String>,
    pub store: Arc<Mutex<Option<review::Store>>>,
    pub rows: Vec<Row>,
    pub jobs: VecDeque<Job>,
    pub running: Option<(Job, Receiver<JobDone>)>,
    /// A task has just ended, and its files aren't listed yet.
    ended: bool,
    /// The turn in flight is reviewed when it ends.
    pub armed: bool,
    /// The turn in flight isn't the screen's: a subagent works on after its turn. Reviewed when the
    /// next turn ends (its result starts one), or before the next message goes.
    pub helper: bool,
    /// The turn about to end leaves a subagent at work ([`Ev::HelpersWork`]).
    pub stays: bool,
    /// The engine holds the agent's calls until the snapshot being taken is done (its number).
    pub asked: Option<u64>,
    /// When the last reviewed turn ended.
    /// What the agent did in the task in flight, to tell its changes from the user's.
    pub trace: review::Trace,
    /// The terminal was used during a task in the list (Enter, a paste, Run, or a command
    /// running when it began or ended): files the agent didn't name may hold the user's changes.
    pub term_used: bool,
    /// The terminal's activity count when the task in flight began.
    pub term_mark: Option<u64>,
    /// The file whose Reject waits for the user's yes.
    pub confirm_reject: Option<String>,
    /// The version of it the user is asked about.
    pub confirm_mark: Option<review::Mark>,
    /// Files the user put back, for the agent's next message in this session.
    pub rejected: Vec<String>,
    /// The same for other sessions, whose agents hear of it when they're back on (kept on disk too:
    /// [`review::save_unheard`]).
    pub unheard: BTreeMap<String, Vec<String>>,
    pub collapsed: bool,
}

/// A changed file in the review list.
pub struct Row {
    pub change: review::Change,
    /// `None` for binary files and files too big to show.
    pub diff: Option<Arc<Diff>>,
    pub open: bool,
    pub all: bool,
    /// It may hold the user's own changes ([`review::Change::doubt`]): Reject all leaves it, and
    /// rejecting it asks first.
    pub yours: bool,
}

impl Review {
    /// The line over the list when some of it may be the user's own work, else empty.
    pub fn banner(&self) -> String {
        review::Doubt::banner(&self.rows.iter().filter_map(|r| r.change.doubt).collect())
    }

    /// What the user is asked before the file waiting for a yes is rejected.
    pub fn question(&self) -> Option<String> {
        let row = self.rows.iter().find(|r| Some(&r.change.path) == self.confirm_reject.as_ref())?;
        let file = &row.change.path;
        let why = row.change.doubt.unwrap_or(review::Doubt::Since).why(file);
        let what = if row.change.kind == review::ChangeKind::Added { "takes it out of the project" } else { "puts it back as it was before the task" };
        Some(match row.change.mark {
            Some(_) => format!("{why} Rejecting {what}. The version there is now goes to LocalLM's review folder."),
            None => format!("{why} Rejecting {what}."),
        })
    }
}

impl Row {
    pub fn new(change: review::Change) -> Row {
        use review::Content::{Missing, Text};
        let diff = match (&change.before, &change.after) {
            (Text(a), Text(b)) => Some(unified(a, b, true)),
            (Missing, Text(b)) => Some(Diff { created: true, ..unified("", b, true) }),
            (Text(a), Missing) => Some(unified(a, "", true)),
            _ => None,
        };
        let yours = change.doubt.is_some();
        Row { change, diff: diff.map(Arc::new), open: false, all: false, yours }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// The project was opened: list what waits for review, and finish a task the panel didn't
    /// see end.
    Load,
    Prepare(Then),
    /// List what a task changed; `more`: a subagent of it works on.
    Finish { trace: Box<review::Trace>, more: bool },
    /// List the changes again (files may have changed since).
    List,
    Accept(Vec<String>),
    /// Each file with the version the user was shown.
    Reject(Vec<(String, review::Mark)>),
    /// A snapshot no task follows.
    Disarm,
}

/// What waits for a snapshot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    /// The held message with this number.
    Send(u64),
    /// Telling the gate (the mode changed to Review during a task; it was this mode before).
    Mode(ApprovalMode),
    /// Nothing: a turn started without a message (a late steer).
    Nothing,
    /// The approved plan, built in Review mode.
    Build,
}

pub struct JobDone {
    pub result: Result<(), String>,
    /// The files it accepted or rejected.
    pub done: Vec<String>,
    /// Files a Reject left as they are, because they had changed since they were listed.
    pub changed: Vec<String>,
    /// Where the versions a Reject took out are kept.
    pub kept: Option<PathBuf>,
    pub rows: Vec<Row>,
}

impl JobDone {
    fn of(result: Result<(), String>) -> JobDone {
        JobDone { result, done: vec![], changed: vec![], kept: None, rows: vec![] }
    }
}

/// Runs a store job (on a worker thread).
pub fn run_job(store: &Mutex<Option<review::Store>>, project: &str, job: &Job) -> JobDone {
    let mut g = store.lock().unwrap_or_else(|e| e.into_inner());
    // (a project closed and opened again has a second store on the same files, and the first may
    // still be at work)
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        // only Review mode makes a store
        let opened = match job {
            Job::Load | Job::List | Job::Disarm => review::Store::existing(Path::new(project)),
            _ => review::Store::open(Path::new(project)).map(Some),
        };
        match opened {
            Ok(Some(st)) => *g = Some(st),
            Ok(None) => return JobDone::of(Ok(())),
            Err(e) => return JobDone::of(Err(e)),
        }
    }
    let Some(st) = g.as_mut() else { return JobDone::of(Ok(())) };
    let mut out = JobDone::of(Ok(()));
    out.result = match job {
        Job::Load | Job::List => {
            let r = if st.owed() && *job == Job::Load { st.finish_unseen() } else { Ok(()) };
            st.refresh();
            r
        }
        Job::Prepare(_) => st.prepare(),
        Job::Finish { trace, more } => st.finish(trace, *more),
        Job::Disarm => st.disarm(),
        Job::Accept(files) => {
            let (done, r) = st.accept(files);
            out.done = done;
            r
        }
        Job::Reject(files) => {
            let r = st.reject(files);
            (out.done, out.kept) = (r.done, r.kept);
            let mut first = Ok(());
            for (f, why) in r.left {
                match why {
                    review::Refused::Changed => out.changed.push(f),
                    review::Refused::Failed(e) if first.is_ok() => first = Err(e),
                    review::Refused::Failed(_) => {}
                }
            }
            first.and(r.saved)
        }
    };
    out.rows = st.changes().into_iter().map(Row::new).collect();
    out
}

/// What the agent is told with its next message about files the user put back.
pub const REJECTED_TAG: &str = "\n\n[LocalLM: the user rejected your changes to ";

pub fn rejected_note(files: &[String]) -> String {
    // (true of one file, of all of them, and beside files rejected in an earlier message)
    format!("{REJECTED_TAG}{}. Only those files: each is back as it was before you changed it, or gone if you created it. This undid none of your other changes.]", files.join(", "))
}

/// The note as sessions from before LocalLM's name have it.
const OLD_REJECTED_TAG: &str = "\n\n[LLM Panel: the user rejected your changes to ";

/// A message's own text and the files its note names, whichever words the note was sent with.
fn split_rejected(content: &str) -> Option<(&str, Vec<String>)> {
    let (text, rest) = content.split_once(REJECTED_TAG).or_else(|| content.split_once(OLD_REJECTED_TAG))?;
    let files = [". Only those files: ", ". Those files are "].iter().find_map(|end| rest.rsplit_once(end)).map_or(rest, |(f, _)| f);
    Some((text, files.split(", ").map(String::from).collect()))
}

/// What the user typed, from a message as the session keeps it: without LocalLM's note on rejected
/// files.
pub fn typed_part(content: &str) -> &str {
    split_rejected(content).map_or(content, |(text, _)| text)
}

/// `a`, `a and b`, `a, b and 2 more`.
pub fn file_list(files: &[String]) -> String {
    match files {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

pub fn told_rejected(files: &[String]) -> String {
    format!("Told the agent you rejected its changes to {}.", file_list(files))
}

/// The mode's name and its line in the menu.
pub fn mode_text(m: ApprovalMode) -> (&'static str, &'static str) {
    match m {
        ApprovalMode::Ask => ("Ask", "Asks before every edit and command."),
        ApprovalMode::Review => ("Review", "Commands and edits run without asking. Afterwards, accept or reject each changed file. Only changes inside the project can be rejected."),
        ApprovalMode::Turbo if crate::platform::WINDOWS => ("Turbo", "Nothing asks, except administrator rights, git push, and deleting or editing outside the project."),
        ApprovalMode::Turbo => ("Turbo", "Nothing asks, except sudo, git push, and deleting or editing outside the project."),
        ApprovalMode::Plan => ("Plan", "Read-only. The agent looks around, asks you questions and proposes a plan. Nothing changes until you approve it."),
    }
}

impl CodeState {
    /// `projects`: the recent project folders; `modes` and `runs`: each project's approval mode and
    /// terminal Run command, as the settings keep them.
    pub fn new(repaint: Repaint, starter: Starter, projects: Vec<String>, modes: &BTreeMap<String, String>, runs: &BTreeMap<String, String>) -> Self {
        let (pics_tx, pics_rx) = channel();
        CodeState {
            repaint,
            starter,
            term: TermInfo::default(),
            wake: None,
            engine: None,
            server: None,
            down: None,
            projects,
            project: None,
            sessions: vec![],
            session: None,
            title: None,
            model: None,
            items: Items::default(),
            running: false,
            turn_t0: None,
            turn_steps: 0,
            stuck: None,
            stuck_at: None,
            compacting: false,
            summing: None,
            phase: String::new(),
            ctx_used: None,
            ctx_stale: false,
            ctx_about: false,
            parked: false,
            returning: false,
            budget: None,
            rules: vec![],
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
            waits: None,
            review_ends: 0,
            on_way: None,
            taken: None,
            stops: 0,
            steered: 0,
            left: vec![],
            took_back: BTreeSet::new(),
            leftover: None,
            helpers: vec![],
            helpers_at: None,
            helpers_stopping: false,
            turn_gone: false,
            focus_input: true,
            scroll_bottom: true,
            hist: VecDeque::new(),
            loading: None,
            think: Effort::default(),
            effort: None,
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
            out: vec![],
            visible: false,
            gate_mode: Default::default(),
            modes: modes.iter().map(|(p, m)| (p.clone(), ApprovalMode::from_key(m))).filter(|(_, m)| *m != ApprovalMode::Ask).collect(),
            review: Review::default(),
            held: None,
            held_seq: 0,
            mcp: McpLive::default(),
            mcp_ask: None,
            mcp_on: (0, 0),
            mcp_broken: false,
            run_cmds: runs.clone(),
            plan_from: BTreeMap::new(),
            build_pick: None,
            pending_build: None,
            models: Default::default(),
        }
    }

    pub fn take_out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    /// A turn is running.
    pub fn busy(&self) -> bool {
        self.running
    }

    pub fn send_cmd(&self, cmd: Cmd) {
        if let Some(e) = &self.engine {
            if let Cmd::SetApprovalMode { session_id, mode } = &cmd {
                *self.gate_mode.borrow_mut() = Some((session_id.clone(), *mode));
            }
            e.send(cmd);
        }
    }

    /// Starts the engine the first time the screen is shown: once the model server is up, or soon after if it isn't running or loading.
    pub fn ensure_engine(&mut self, env: &Env) {
        self.sync_env(env);
        self.want_engine = true;
        let settled = env.status == Status::Ready || self.model_up_now() == Some(true) || (env.status != Status::Loading && self.created.elapsed() > Duration::from_secs(2));
        if self.engine.is_none() && settled {
            self.start_engine();
        }
    }

    pub fn start_engine(&mut self) {
        self.engine = Some(Engine::start((self.starter)(), self.repaint.clone()));
        (self.stops, self.steered) = (0, 0);
    }

    pub fn sync_env(&mut self, env: &Env) {
        self.think = env.think;
    }

    /// The model stopped (from the sidebar, or it crashed) while the agent works: stop the task
    /// instead of leaving it retrying against a server that's gone.
    pub fn watch_model(&mut self, env: &Env) {
        let up = self.model_ok(env);
        if self.model_up && !up && (self.running || !self.helpers.is_empty()) && !self.stopping && !self.helpers_stopping {
            self.cancel();
            self.note(Glyph::Stop, "The model stopped, so the agent stopped too. Start the model, then send a message to carry on.", Tone::Faint);
            self.scroll_bottom = true;
        }
        self.model_up = up;
    }

    pub fn restart_engine(&mut self) {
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

    /// Stops the engine (and with it anything it runs), refusing any tool call still
    /// waiting for approval. Called when the app quits.
    pub fn shutdown(&mut self) {
        self.want_engine = false;
        self.engine = None;
    }

    /// At quit, once the agent and all it started have ended: lists what a reviewed task changed, so
    /// what the user does afterwards isn't taken for the agent's. Waits `within` at most; what isn't
    /// done by then is worked out at the next start, with every file nobody can vouch for marked.
    pub fn end_review(&mut self, within: Duration) {
        let end = Instant::now() + within;
        // (a message or a plan still waiting for its snapshot never goes)
        self.held = None;
        self.pending_build = None;
        self.settle_review(end);
        if std::mem::take(&mut self.review.armed) {
            self.review.helper = false;
            self.list_changes(false);
            self.settle_review(end);
        }
    }

    fn settle_review(&mut self, end: Instant) {
        self.pump_review();
        while !self.review_idle() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
            self.pump_review();
        }
    }

    // ------------------------------------------------------------ projects & sessions
    /// True (and says so) when a task is running, so the session can't be switched away from.
    pub fn refuse_while_busy(&mut self) -> bool {
        if self.running {
            self.out.push(Out::Toast("A task is running. Stop it first (Esc).".into()));
        }
        self.running || self.refuse_with_helpers()
    }

    /// The same for subagents that work on after the turn.
    fn refuse_with_helpers(&mut self) -> bool {
        match self.helpers.len() {
            0 => return false,
            1 => self.out.push(Out::Toast("A subagent is still at work. Stop it first (Esc).".into())),
            n => self.out.push(Out::Toast(format!("{n} subagents are still at work. Stop them first (Esc)."))),
        }
        true
    }

    /// Nothing of the agent's is on its way in the session: the screen may let the engine go. (A subagent's
    /// result starts a turn, whose start may come a moment after the subagent's end.)
    pub fn quiet(&self) -> bool {
        !self.running && self.helpers.is_empty() && self.helpers_at.is_none_or(|t| t.elapsed() > HELPERS_QUIET)
    }

    fn set_helpers(&mut self, helpers: Vec<Helper>) {
        if helpers.is_empty() && self.helpers.is_empty() {
            return;
        }
        self.helpers = helpers;
        self.helpers_at = Some(Instant::now());
        self.wake_in(HELPERS_QUIET + Duration::from_millis(50));
        self.helpers_stopping &= !self.helpers.is_empty();
        // (what one that's gone still had open won't end any more)
        let here: Vec<String> = self.helpers.iter().map(|h| h.id.clone()).collect();
        self.end_steps(|s| s.helper.as_ref().is_some_and(|h| !here.contains(h)));
    }

    // ------------------------------------------------------------ messages no agent has read
    /// The session was opened with messages the agent before this one never read: they go back into the
    /// composer, before what's there.
    fn take_leftover(&mut self, sid: String, messages: Vec<agent::Unread>) {
        // (the engine died a while ago, and the screen gave them back then)
        let here = self.took_back.remove(&sid);
        let mut l = self.leftover.take().filter(|l| l.session == sid).unwrap_or(Leftover { session: sid, ..Default::default() });
        let mut new: Vec<agent::Unread> = messages.into_iter().filter(|m| !l.ids.contains(&m.id)).collect();
        l.ids.extend(new.iter().map(|m| m.id.clone()));
        if here {
            l.mixed = true;
            new.clear();
        }
        if !new.is_empty() {
            let at = self.items.len();
            l.told = new.len();
            let mut texts = Vec::new();
            for m in new.into_iter().rev() {
                let (text, rejected) = split_rejected(&m.text).map_or((m.text.as_str(), vec![]), |(t, f)| (t, f));
                let text = typed_with_pics(text, m.images.len()).to_string();
                let pics: Vec<Pic> = m.images.into_iter().map(|(mime, data)| Pic::new(mime, data)).collect();
                l.pics.splice(0..0, pics.iter().map(|p| p.key));
                if !text.is_empty() {
                    texts.insert(0, text.clone());
                }
                self.give_back(Held { id: 0, content: String::new(), text, pics, rejected, at });
            }
            texts.extend(Some(std::mem::take(&mut l.text)).filter(|t| !t.is_empty()));
            l.text = texts.join("\n");
        }
        self.leftover = Some(l).filter(|l| !l.ids.is_empty());
    }

    /// Says why the composer isn't empty, under the transcript that just came.
    fn tell_leftover(&mut self) {
        let n = self.leftover.as_mut().map_or(0, |l| std::mem::take(&mut l.told));
        let said = match n {
            0 => return,
            1 => "The agent stopped before it read your last message. It's back in the box below and wasn't sent.".to_string(),
            n => format!("The agent stopped before it read your last {n} messages. They're back in the box below and weren't sent."),
        };
        // (Chat and back: the rows stayed)
        if !self.items.iter().any(|it| matches!(it, Item::Note { text, .. } if *text == said)) {
            self.note(Glyph::Undo, said, Tone::Faint);
        }
    }

    /// What was left unread goes with the next message, or the user took it out of the composer: the
    /// session forgets it.
    fn settle_leftover(&mut self) {
        if self.server.is_none() {
            return;
        }
        if let Some(l) = self.leftover.take() {
            self.send_cmd(Cmd::DropUnread { session_id: l.session, ids: l.ids });
        }
    }

    /// The session is left: what it left unread stays its own, and is there when it's opened again. If the
    /// user has worked on it, it's their draft now and goes where they go.
    fn put_leftover_away(&mut self) {
        let Some(l) = &self.leftover else { return };
        let rest = match self.input.strip_prefix(l.text.as_str()) {
            Some("") => Some(""),
            Some(r) if l.text.is_empty() => Some(r),
            Some(r) => r.strip_prefix('\n'),
            None => None,
        };
        let pics = self.pics.len() >= l.pics.len() && self.pics.iter().zip(&l.pics).all(|(p, k)| p.key == *k);
        match rest.filter(|_| pics && !l.mixed) {
            Some(rest) => {
                self.input = rest.to_string();
                self.pics.drain(..l.pics.len());
                self.leftover = None;
            }
            None => self.settle_leftover(),
        }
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
        self.review = Review { unheard: review::load_unheard(Path::new(&dir)), project: Some(dir), ..Review::default() };
        self.queue_job(Job::Load);
        self.send_cmd(Cmd::ListSessions { limit: Some(200) });
        self.focus_input = true;
        self.servers_changed();
    }

    /// The project's MCP servers, or the user's, may be others than the engine has: it gets the list as
    /// it is now, so an open session has them too, and a new one's first message finds them started.
    pub fn servers_changed(&mut self) {
        self.refresh_mcp();
        self.give_servers();
    }

    fn give_servers(&self) {
        if let Some(dir) = &self.project {
            self.send_cmd(Cmd::SetServers { working_dir: dir.clone() });
        }
    }

    /// Reads the MCP settings again: the counts in the top bar, and the card when the project's own
    /// servers wait for an answer.
    pub fn refresh_mcp(&mut self) {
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
    pub fn answer_mcp(&mut self, allow: bool) {
        let Some(ask) = self.mcp_ask.take() else { return };
        let (mut answers, _) = mcp::load_answers();
        for ps in &ask.servers {
            answers.set(Path::new(&ask.dir), ps, allow);
        }
        match mcp::save_answers(&answers) {
            Ok(()) => {
                let names: Vec<&str> = ask.servers.iter().map(|p| p.server.name.as_str()).collect();
                let t = if allow {
                    format!("Allowed {} for this project.", names.join(", "))
                } else {
                    format!("{} won't start. You can allow {} later on the MCP page.", names.join(", "), if names.len() == 1 { "it" } else { "them" })
                };
                self.out.push(Out::Toast(t));
            }
            Err(e) => self.out.push(Out::ToastErr(format!("Your answer couldn't be saved: {e}"))),
        }
        self.servers_changed();
    }

    pub fn close_project(&mut self) {
        if self.refuse_while_busy() {
            return;
        }
        self.leave_session();
        self.project = None;
        self.review = Review::default();
    }

    /// Stops what runs in the current session and clears the transcript.
    pub fn leave_session(&mut self) {
        // the note about rejected files is for the session that made them: it hears when it's back
        if let Some(sid) = self.session.clone().or(self.reattach.clone()) {
            self.keep_rejected(&sid);
        }
        self.review.rejected.clear();
        self.put_leftover_away();
        self.helpers.clear();
        (self.helpers_at, self.helpers_stopping) = (None, false);
        if let Some(sid) = self.session.take() {
            if self.running {
                self.send_cmd(Cmd::Cancel { session_id: sid.clone() });
                // (what of it the agent hasn't read comes to the composer, which stays)
                let first = self.on_way.take().or(self.taken.take());
                let mut steers = Vec::new();
                while let Some(i) = self.items.iter().rposition(|it| matches!(it, Item::User { queued: true, .. })) {
                    if let Item::User { text, pics, .. } = self.items.remove(i) {
                        steers.insert(0, (text, pics));
                    }
                }
                self.left.push(Left { session: sid.clone(), first, steers });
            }
            self.send_cmd(Cmd::DetachSession { session_id: sid });
        }
        self.items.clear();
        self.running = false;
        (self.review.helper, self.review.asked) = (false, None);
        self.compacted();
        self.title = None;
        // the next session's level is never assumed: its first message carries the Think level
        self.effort = None;
        self.ctx_used = None;
        (self.ctx_stale, self.ctx_about) = (false, false);
        (self.parked, self.returning) = (false, false);
        self.rules.clear();
        self.unfinished.clear();
        self.ctx_query = None;
        self.compaction = None;
        self.compact_mark = None;
        self.queued_send = None;
        (self.unsent, self.on_way, self.taken) = (None, None, None);
        self.stops = 0;
        self.turn_gone = false;
        // (one that waited was for the session left: it stays in the composer)
        self.waits = None;
        self.reattach = None;
        // (the composer keeps its text and pictures)
        self.undo = None;
        self.rewinding = None;
        self.hist.clear();
        self.todos = None;
        self.stopping = false;
    }

    /// Puts the files rejected in session `sid`, not told yet, with those that wait for it.
    fn keep_rejected(&mut self, sid: &str) {
        for f in std::mem::take(&mut self.review.rejected) {
            self.tell_later(sid, f);
        }
        self.save_unheard();
    }

    fn tell_later(&mut self, sid: &str, file: String) {
        let list = self.review.unheard.entry(sid.to_string()).or_default();
        if !list.contains(&file) {
            list.push(file);
        }
    }

    /// Keeps on disk what no agent has heard yet of the files rejected.
    fn save_unheard(&self) {
        let Some(project) = &self.review.project else { return };
        let mut all = self.review.unheard.clone();
        if let Some(sid) = self.session.as_ref().or(self.reattach.as_ref()).filter(|_| !self.review.rejected.is_empty()) {
            all.entry(sid.clone()).or_default().extend(self.review.rejected.iter().cloned());
        }
        review::save_unheard(Path::new(project), &all);
    }

    /// A fresh session, created on the first message.
    pub fn new_session(&mut self) {
        if self.refuse_while_busy() {
            return;
        }
        self.leave_session();
        self.focus_input = true;
    }

    pub fn resume(&mut self, id: String) {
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
        self.review.rejected = self.review.unheard.remove(&id).unwrap_or_default();
        self.send_cmd(Cmd::AttachSession { session_id: id.clone() });
        self.get_history(&id, Hist::Rebuild);
        self.send_cmd(Cmd::GetTodoState { session_id: id });
        // its context size and unfinished tool calls (the history has neither)
        self.ctx_query = Some(CtxQuery { at: Instant::now() + CTX_QUERY_WAIT, sent: false });
    }

    pub fn get_history(&mut self, sid: &str, why: Hist) {
        if matches!(why, Hist::Rebuild | Hist::Rewind) {
            self.loading = Some(Instant::now());
        }
        self.hist.push_back(why);
        self.send_cmd(Cmd::GetHistory { session_id: sid.to_string() });
    }

    /// Before a message: give the session the reasoning effort the Think level asks for. A change
    /// in the middle of a session makes the server reread it once (a KV-cache miss).
    pub fn sync_effort(&mut self, sid: &str) {
        let want = self.think.api();
        let known = self.effort.as_ref().filter(|(s, _)| s == sid).map(|(_, e)| e.as_str());
        if known != Some(want) {
            self.send_cmd(Cmd::SetReasoningEffort { session_id: sid.to_string(), effort: want.to_string() });
            self.effort = Some((sid.to_string(), want.to_string()));
        }
    }

    pub fn project_sessions(&self) -> Vec<SessionInfo> {
        let Some(p) = &self.project else { return vec![] };
        let mut v: Vec<SessionInfo> = self.sessions.iter().filter(|s| s.working_dir.as_deref().is_some_and(|d| same_dir(d, p))).cloned().collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.updated_at_ms));
        v
    }

    // ------------------------------------------------------------ pictures
    /// The composer takes pictures now: a project is open and the agent is there.
    pub fn takes_pictures(&self) -> bool {
        self.project.is_some() && self.server.is_some()
    }

    /// A worker's way into the composer (see [`PicTx`]).
    pub fn pic_tx(&mut self) -> PicTx {
        self.pics_on_way += 1;
        PicTx(self.pics_tx.clone(), self.repaint.clone())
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

    /// Pictures are being made for the composer.
    pub fn making_pictures(&self) -> bool {
        self.pics_on_way > 0
    }

    /// Takes in the pictures that are ready, and sends a message that waited for them.
    pub fn pump_pics(&mut self, env: &Env) {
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
    /// The model is up.
    pub fn model_ok(&self, env: &Env) -> bool {
        self.model_up_now().unwrap_or(env.remote || env.status == Status::Ready)
    }

    pub fn can_send(&self, env: &Env) -> bool {
        self.server.is_some() && self.project.is_some() && self.model_ok(env) && !self.compacting && !self.loading() && self.mcp_ask.is_none()
    }

    /// Whether the model of this mode is there, also where the app has no list of models.
    fn model_need(&self, env: &Env) -> Need {
        if self.model_ok(env) {
            return Need::Nothing;
        }
        if !self.models.list.is_empty() {
            return self.models.need(self.mode());
        }
        match env.status {
            _ if env.remote => Need::Pick,
            Status::Loading | Status::Stopping => Need::Loading,
            _ => Need::Start,
        }
    }

    /// The model is being stopped: a start has to wait for that.
    fn model_stops(&self, env: &Env) -> bool {
        let status = if self.models.list.is_empty() { Some(env.status) } else { self.models.local.as_ref().map(|l| l.status) };
        status == Some(Status::Stopping)
    }

    /// Why a message can't go now: `Err` when only the user can change that, else what it waits for.
    pub fn held_up(&self, env: &Env) -> Option<Result<&'static str, String>> {
        let kept = |s: &str| Some(Err(s.to_string()));
        if self.project.is_none() {
            return kept("Open a project folder first, then send your message.");
        }
        if self.mcp_ask.is_some() {
            return kept("Answer about this project's MCP servers first, then send your message.");
        }
        if self.down.is_some() {
            return kept("The coding agent isn't running. Start it again, then send your message.");
        }
        match self.model_need(env) {
            Need::Nothing => {}
            Need::Pick => return kept("This model can't be used here. Pick another one, then send your message."),
            Need::Start if !self.models.auto_start => return kept("The model isn't running. Start it, then send your message."),
            Need::Start | Need::Loading => return Some(Ok("model")),
            Need::Restart => return Some(Ok("agent")),
        }
        if self.compacting {
            return Some(Ok("compact"));
        }
        if self.server.is_none() || self.loading() || (self.running && self.session.is_none()) || self.held.is_some() {
            return Some(Ok("agent"));
        }
        (self.pics_on_way > 0).then_some(Ok("pictures"))
    }

    /// Sends what's in the composer, or says why it stays there. What passes by itself (the model
    /// loads, a compaction, the agent starts) is waited for: call this again while `waits` is set.
    /// `to`: the question or plan it answers. `gone`: the model still reads as ready but has just
    /// been unloaded.
    pub fn submit(&mut self, env: &Env, to: Option<(usize, QuestionKind)>, gone: bool) -> Sent {
        let text = self.input.trim().to_string();
        let waited = self.waits.take().filter(|w| w.text == text);
        match (to, self.open_question()) {
            (Some((i, kind)), open) if open == Some((i, kind)) => {
                match kind {
                    QuestionKind::Ask if text.is_empty() => return Sent::Nothing,
                    QuestionKind::Ask => self.answer_question(i, &text),
                    QuestionKind::Plan => self.keep_planning(i, &text),
                }
                self.input.clear();
                return Sent::Taken;
            }
            (Some(_), _) if text.is_empty() => return Sent::Nothing,
            (Some(_), _) => return Sent::Kept("The agent isn't waiting for this answer any more. Your words are still in the box.".into()),
            // (never taken for the answer to a question the user may not have seen)
            (None, Some(_)) => return Sent::Kept("The agent has just asked something, so your message wasn't sent. It's still in the box.".into()),
            (None, None) => {}
        }
        if text.is_empty() && self.pics.is_empty() && self.pics_on_way == 0 {
            return Sent::Nothing;
        }
        let why = match self.held_up(env) {
            Some(Err(why)) => return Sent::Kept(why),
            Some(Ok(why)) => why,
            None if gone && !self.models.auto_start => return Sent::Kept("The model has just unloaded after being idle. Start it, then send your message.".into()),
            None if gone => "model",
            None => {
                self.send(env);
                // (never said to be sent while the words are still here)
                return if self.input.is_empty() { Sent::Taken } else { Sent::Kept("The agent can't take a message just now. Send it again in a moment.".into()) };
            }
        };
        let mut w = waited.unwrap_or(Waits { text, why, asked: None, loading: false });
        w.why = why;
        match self.model_need(env) {
            Need::Loading if !self.model_stops(env) => w.loading = true,
            Need::Start => match w.asked {
                None => {
                    w.asked = Some(Instant::now());
                    self.out.push(Out::StartModel);
                }
                Some(t) if w.loading || t.elapsed() > START_WAIT => return Sent::Kept("The model didn't start. Your message is still in the box; the server log says why.".into()),
                Some(_) => {}
            },
            _ => {}
        }
        self.waits = Some(w);
        self.wake_in(Duration::from_millis(100));
        Sent::Waits
    }

    /// The message that waits doesn't go: it stays in the composer.
    pub fn unsend(&mut self) {
        self.waits = None;
    }

    /// The composer's text is now `text`: one that waited to be sent is taken back by an edit.
    pub fn typed(&mut self, text: String) {
        self.waits.take_if(|w| w.text != text.trim());
        self.input = text;
    }

    /// A transcript is on its way: it replaces the screen's, so what's sent now would vanish.
    pub fn loading(&self) -> bool {
        self.loading.is_some_and(|t| t.elapsed() < LOAD_WAIT) && self.hist.iter().any(|h| matches!(h, Hist::Rebuild | Hist::Rewind))
    }

    /// The name of the model that works in the mode there is.
    fn worker(&self, env: &Env) -> String {
        self.models.of(self.mode()).map_or_else(|| env.model_name.clone(), |m| m.name.clone())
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
        // (first: else dsh would send what it still has along with this)
        self.settle_leftover();
        let pics = std::mem::take(&mut self.pics);
        let said = if text.is_empty() { pictures_only(pics.len()) } else { text.clone() };
        if self.running {
            if let Some(sid) = &self.session {
                let images = pics.iter().map(Pic::image).collect();
                self.send_cmd(Cmd::SoftInterrupt { session_id: sid.clone(), content: said, images, urgent: false });
                self.items.push(Item::User { text, pics, steer: true, queued: true, by: Some(self.worker(env)) });
                self.steered += 1;
            }
            return;
        }
        let at = self.items.len();
        self.items.push(Item::User { text: text.clone(), pics: pics.clone(), steer: false, queued: false, by: Some(self.worker(env)) });
        // the agent hears which of its changes the user put back
        let rejected = std::mem::take(&mut self.review.rejected);
        let mut content = said;
        if !rejected.is_empty() {
            content.push_str(&rejected_note(&rejected));
            self.note(Glyph::Undo, told_rejected(&rejected), Tone::Faint);
            self.save_unheard();
        }
        self.mark_model();
        self.warm_up();
        // (the engine now closes the unfinished calls; the rows stay as they are)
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
            // (what a subagent changed since the last turn is listed first: a snapshot on its own
            // would take it for the user's)
            if std::mem::take(&mut self.review.helper) && std::mem::take(&mut self.review.armed) {
                self.list_changes(false);
            }
            self.queue_job(Job::Prepare(Then::Send(id)));
            return;
        }
        self.dispatch(h);
    }

    /// Sends a message that starts a turn.
    pub fn dispatch(&mut self, h: Held) {
        let images = h.pics.iter().map(Pic::image).collect();
        match self.session.clone() {
            Some(sid) => {
                self.sync_effort(&sid);
                self.send_cmd(Cmd::SendMessage { session_id: sid, content: h.content, images });
                self.on_way = Some(Held { content: String::new(), ..h });
                (self.taken, self.turn_gone) = (None, false);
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
            if let (true, Some(sid)) = (self.compacting && !self.stopping, self.session.clone()) {
                self.stopping = true;
                self.stops += 1;
                self.send_cmd(Cmd::Cancel { session_id: sid });
            } else if let (false, false, Some(sid)) = (self.compacting || self.helpers_stopping, self.helpers.is_empty(), self.session.clone()) {
                self.helpers_stopping = true;
                self.stops += 1;
                self.send_cmd(Cmd::Cancel { session_id: sid });
            }
            return;
        }
        // an open question or plan goes at once
        self.close_asks();
        self.pending_build = None;
        self.models.building = None;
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
                // (what the agent hasn't read comes back once the engine says what that is)
                self.stops += 1;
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

    /// The agent never got these: the message that was to start a turn, and those sent during one
    /// that it hadn't read (`steers`). Their rows go, their words and pictures return to the composer.
    fn take_back_unread(&mut self, steers: usize) {
        self.take_back_steers(steers);
        let first = self.unsent.take().or(self.on_way.take());
        self.queued_send = None;
        if let Some(h) = first {
            self.running = false;
            self.turn_t0 = None;
            self.phase.clear();
            self.give_back(h);
        }
    }

    /// The engine's answer to a Stop: the agent never read the last `steers` messages sent before it,
    /// nor, with `first`, the one that started the turn. They're in the composer from here on, and
    /// nowhere else.
    fn unread(&mut self, steers: usize, first: bool, seen: usize) {
        // (the engine's own loop guard stops without being asked)
        self.stops = self.stops.saturating_sub(1);
        // (sent after that Stop: they're on their way to the agent)
        let mut later = Vec::new();
        for _ in seen..self.steered {
            let Some(i) = self.last_steer() else { break };
            later.push(self.items.remove(i));
        }
        for _ in 0..steers {
            let Some(i) = self.last_steer() else { break };
            self.take_back_row(i);
        }
        if first && let Some(h) = self.on_way.take().or(self.taken.take()) {
            self.turn_gone = self.running;
            self.give_back(h);
        }
        later.into_iter().rev().for_each(|it| self.items.push(it));
        if !self.running && self.stops == 0 {
            self.unqueue();
        }
    }

    fn last_steer(&self) -> Option<usize> {
        self.items.iter().rposition(|it| matches!(it, Item::User { steer: true, .. }))
    }

    /// The same for a session that was left at work.
    fn unread_left(&mut self, i: usize, steers: usize, first: bool) {
        let mut l = self.left.remove(i);
        let at = self.items.len();
        let from = l.steers.len().saturating_sub(steers);
        for (text, pics) in l.steers.drain(from..).rev() {
            self.give_back(Held { id: 0, content: String::new(), text, pics, rejected: vec![], at });
        }
        if first && let Some(h) = l.first {
            // (the files it named are the left session's to hear of)
            for f in h.rejected {
                self.tell_later(&l.session, f);
            }
            self.give_back(Held { rejected: vec![], at, ..h });
        }
    }

    /// The last `n` messages sent during the task that the agent hasn't read.
    fn take_back_steers(&mut self, n: usize) {
        for _ in 0..n {
            let Some(i) = self.items.iter().rposition(|it| matches!(it, Item::User { queued: true, .. })) else { break };
            self.take_back_row(i);
        }
    }

    fn take_back_row(&mut self, i: usize) {
        if let Item::User { text, pics, .. } = self.items.remove(i) {
            // (`give_back` cuts the transcript where the message began: what came since stays)
            let at = self.items.len();
            self.give_back(Held { id: 0, content: String::new(), text, pics, rejected: vec![], at });
        }
    }

    /// A message stopped before it went: its rows leave the transcript, its words go back in the
    /// composer (before anything typed since) with its pictures, and the agent hears of the files
    /// rejected with the next one.
    pub fn give_back(&mut self, h: Held) {
        self.items.truncate(h.at);
        if !h.text.is_empty() {
            self.input = if self.input.trim().is_empty() { h.text } else { format!("{}\n{}", h.text, self.input) };
        }
        let mut pics = h.pics;
        pics.append(&mut self.pics);
        self.pics = pics;
        for f in h.rejected {
            if !self.review.rejected.contains(&f) {
                self.review.rejected.push(f);
            }
        }
        self.save_unheard();
        self.focus_input = true;
    }

    /// The oldest step waiting for a yes/no, if any (the one the keys answer).
    pub fn waiting(&self) -> Option<usize> {
        self.items.iter().position(|it| matches!(it, Item::Step(s) if s.request.is_some()))
    }

    pub fn answer(&mut self, i: usize, d: PermissionDecision) {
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
            let runs = (s.state == StepState::Running && reach(s).is_some_and(|r| r != Reach::Named)).then(|| s.call_id.clone());
            if let Some(id) = runs {
                self.trace(|t, _| t.starts(&id));
            }
            self.send_cmd(Cmd::PermissionResponse { session_id: sid, request_id: rid, decision: d });
        }
        self.focus_input = true;
    }

    /// The step whose question or plan waits for the user, if any (the one the keys and the
    /// composer answer).
    pub fn open_question(&self) -> Option<(usize, QuestionKind)> {
        self.items.iter().enumerate().find_map(|(i, it)| match it {
            Item::Step(s) => s.ask.as_ref().map(|a| (i, a.kind)),
            _ => None,
        })
    }

    pub fn close_asks(&mut self) {
        self.items.change(
            |_, it| matches!(it, Item::Step(s) if s.ask.is_some()),
            |_, it| {
                if let Item::Step(s) = it {
                    s.ask = None;
                }
            },
        );
    }

    /// Answers the question of step `i` with its `n`-th option.
    pub fn choose(&mut self, i: usize, n: usize) {
        let pick = match self.items.get(i) {
            Some(Item::Step(s)) => s.ask.as_ref().and_then(|a| a.options.get(n).cloned()),
            _ => None,
        };
        if let Some(text) = pick {
            self.answer_question(i, &text);
        }
    }

    /// Answers the question of step `i` with `text`.
    pub fn answer_question(&mut self, i: usize, text: &str) {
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
    pub fn build(&mut self, i: usize) {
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
        // (a snapshot this task has already covers the build too: another would take what the agent
        // changed since for the user's)
        if mode == ApprovalMode::Review && !self.review.armed {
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
    pub fn keep_planning(&mut self, i: usize, feedback: &str) {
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

    /// The compaction asked for is over, however it went.
    fn compacted(&mut self) {
        if self.compacting && !self.running {
            self.stopping = false;
        }
        self.compacting = false;
        self.summing = None;
    }

    pub fn compact(&mut self) {
        if let (Some(sid), false) = (&self.session, self.running) {
            self.compacting = true;
            self.summing = Some(now_ms());
            self.send_cmd(Cmd::Compact { session_id: sid.clone() });
        }
    }

    pub fn rewind(&mut self) {
        if let (Some(sid), false) = (self.session.clone(), self.running) {
            // (the session it becomes wouldn't know them, nor the cards they may have up)
            if self.refuse_with_helpers() {
                return;
            }
            self.settle_leftover();
            self.unfinished.clear();
            self.get_history(&sid, Hist::Rewind);
        }
    }

    pub fn undo_rewind(&mut self) {
        if self.running || self.refuse_with_helpers() {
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

    // ------------------------------------------------------------ approval modes and review
    /// The open project's approval mode.
    pub fn mode(&self) -> ApprovalMode {
        self.project.as_ref().and_then(|p| self.modes.get(p)).copied().unwrap_or_default()
    }

    /// Sets and saves the open project's mode; the mode it had, if it changed.
    pub fn store_mode(&mut self, m: ApprovalMode) -> Option<ApprovalMode> {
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
        if self.running {
            self.mark_model();
        }
        Some(was)
    }

    /// The mode the open project had before Plan mode (Ask if that isn't known).
    pub fn mode_before_plan(&self) -> ApprovalMode {
        self.project.as_ref().and_then(|p| self.plan_from.get(p)).copied().filter(|m| *m != ApprovalMode::Plan).unwrap_or_default()
    }

    /// The mode the plan card builds in.
    pub fn build_mode(&self) -> ApprovalMode {
        self.build_pick.unwrap_or_else(|| self.mode_before_plan())
    }

    /// Shift+Tab: Plan mode on, or back to the mode before it.
    pub fn toggle_plan(&mut self) {
        let to = if self.mode() == ApprovalMode::Plan { self.mode_before_plan() } else { ApprovalMode::Plan };
        self.set_approval_mode(to);
    }

    pub fn set_approval_mode(&mut self, m: ApprovalMode) {
        if let Some(why) = self.mode_waits(m) {
            self.out.push(Out::ToastErr(why));
            return;
        }
        let Some(was) = self.store_mode(m) else { return self.sync_gate() };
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

    /// The gate has the mode the screen shows: whatever changed `modes`, and by whichever way, a
    /// difference is sent. (A switch to Review during a task takes its snapshot first.)
    fn sync_gate(&mut self) {
        let Some(sid) = self.session.clone() else { return };
        // (a session being opened gets its mode once it's attached)
        let Some(has) = self.gate_mode.borrow().as_ref().filter(|(s, _)| *s == sid).map(|(_, m)| *m) else { return };
        if has == self.mode() || self.mode_snapshot().is_some_and(|was| was == has) {
            return;
        }
        if self.mode() == ApprovalMode::Review && self.running && self.held.is_none() && !self.review.armed {
            if self.mode_snapshot().is_none() {
                self.queue_job(Job::Prepare(Then::Mode(has)));
            }
            return;
        }
        self.send_cmd(Cmd::SetApprovalMode { session_id: sid, mode: self.mode() });
    }

    /// The projects and their modes as Settings has them. The open project's mode changes as a pick
    /// on this screen does, with all it takes; one that can't be taken now is told, and put back.
    pub fn take_modes(&mut self, projects: Vec<String>, mut modes: BTreeMap<String, ApprovalMode>) {
        modes.retain(|_, m| *m != ApprovalMode::Ask);
        self.projects = projects;
        let Some(open) = self.project.clone() else {
            self.modes = modes;
            return;
        };
        let (is, to) = (self.mode(), modes.remove(&open).unwrap_or_default());
        if is != ApprovalMode::Ask {
            modes.insert(open, is);
        }
        self.modes = modes;
        if to != is {
            self.set_approval_mode(to);
            if self.mode() != to {
                self.save_modes();
            }
        }
    }

    /// While the snapshot for a switch to Review during a task is taken: the mode before it.
    pub fn mode_snapshot(&self) -> Option<ApprovalMode> {
        self.review.running.iter().map(|(j, _)| j).chain(&self.review.jobs).find_map(|j| match j {
            Job::Prepare(Then::Mode(was)) => Some(*was),
            _ => None,
        })
    }

    pub fn save_modes(&mut self) {
        // (the open one keeps its mode though Settings took it off the list)
        let (projects, open) = (&self.projects, &self.project);
        self.modes.retain(|p, _| projects.contains(p) || Some(p) == open.as_ref());
        self.out.push(Out::Modes(self.modes.iter().map(|(p, m)| (p.clone(), m.key().to_string())).collect()));
    }

    pub fn queue_job(&mut self, job: Job) {
        if self.review.project.is_some() {
            self.review.jobs.push_back(job);
            self.pump_review();
        }
    }

    /// Takes in the store job that finished, and starts the next.
    pub fn pump_review(&mut self) {
        loop {
            if let Some((job, rx)) = &self.review.running {
                let done = match rx.try_recv() {
                    Ok(d) => d,
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => JobDone::of(Err("The review store stopped unexpectedly.".into())),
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
            let (store, ctx, j) = (self.review.store.clone(), self.repaint.clone(), job.clone());
            let started = std::thread::Builder::new().name("code-review".into()).spawn(move || {
                let done = run_job(&store, &project, &j);
                let _ = tx.send(done);
                ctx.request_repaint();
            });
            if started.is_err() {
                self.job_done(job, JobDone::of(Err("Couldn't start the review store.".into())));
                continue;
            }
            self.review.running = Some((job, rx));
        }
    }

    /// What runs now is reviewed: with the snapshot it has, else a new one.
    fn cover(&mut self) {
        if self.review.armed || self.preparing() {
            return;
        }
        self.arm_review();
        // (the engine holds the agent's calls until it's taken)
        self.queue_job(Job::Prepare(Then::Nothing));
    }

    /// A snapshot is being taken, or is about to be.
    fn preparing(&self) -> bool {
        self.review.running.iter().map(|(j, _)| j).chain(&self.review.jobs).any(|j| matches!(j, Job::Prepare(_)))
    }

    /// Tells the engine that its calls may run (`ok`) or can't, once no snapshot is on its way.
    fn answer_snapshot(&mut self, ok: bool) {
        if self.preparing() {
            return;
        }
        if let (Some(n), Some(sid)) = (self.review.asked.take(), self.session.clone()) {
            self.send_cmd(Cmd::SnapshotTaken { session_id: sid, n, ok });
        }
    }

    /// A reviewed task begins: notes where its transcript starts and the terminal's activity, so
    /// files changed from the terminal during it can be told apart.
    pub fn arm_review(&mut self) {
        if self.review.armed {
            return;
        }
        self.review.armed = true;
        if self.review.rows.is_empty() {
            self.review.term_used = false;
        }
        self.review.term_mark = Some(self.term.activity);
        if self.term.busy {
            self.review.term_used = true;
        }
        // what of the agent's runs already: this turn's first call, commands in the background, its
        // terminals
        let on: Vec<String> = self
            .items
            .iter()
            .filter_map(|it| match it {
                Item::Step(s) if s.background.as_ref().is_some_and(agent::Background::running) || (s.name == "terminal_open" && s.state == StepState::Done) => Some(s.call_id.clone()),
                Item::Step(s) if s.state == StepState::Running && reach(s).is_some_and(|r| r != Reach::Named) => Some(s.call_id.clone()),
                _ => None,
            })
            .collect();
        self.review.trace = review::Trace::default();
        let helper = self.review.helper;
        self.trace(|t, _| {
            on.iter().for_each(|id| t.starts(id));
            if helper {
                t.starts(HELPER);
            }
        });
    }

    /// Notes something of the reviewed task in flight, on disk too.
    fn trace(&mut self, f: impl FnOnce(&mut review::Trace, &Path)) {
        let Some(project) = self.review.project.as_ref().filter(|_| self.review.armed) else { return };
        let project = Path::new(project);
        let t = &mut self.review.trace;
        f(t, project);
        t.session = self.session.clone().or(self.reattach.clone());
        t.term |= self.term.busy || self.review.term_mark.is_some_and(|m| m != self.term.activity);
        review::save_trace(project, t);
    }

    /// A call of the reviewed task ended: the files it wrote, or when it ran.
    fn trace_done(&mut self, call_id: &str) {
        if !self.review.armed {
            return;
        }
        let Some(Item::Step(s)) = self.step_at(call_id).map(|i| &self.items[i]) else { return };
        let (id, secs, done, how) = (s.call_id.clone(), s.secs.unwrap_or(0.0), s.state == StepState::Done, reach(s));
        if s.state == StepState::Denied {
            return self.trace(|t, _| t.waits(&id));
        }
        let project = self.review.project.clone().unwrap_or_default();
        let files = files_named(s, &project);
        match how {
            // (an edit that failed may have written something, and one that names no file of the
            // project may have reached one another way)
            Some(Reach::Named) if done && !files.is_empty() => self.trace(|t, p| files.iter().for_each(|f| t.wrote(p, f))),
            Some(Reach::Named | Reach::While) => self.trace(|t, _| t.ends(&id, secs)),
            Some(Reach::On) => self.trace(|t, _| t.starts(&id)),
            None => {}
        }
    }

    /// A reviewed task ended (`more`: but a subagent of it works on): lists what it changed.
    pub fn list_changes(&mut self, more: bool) {
        if self.review.term_mark.take().is_some_and(|m| m != self.term.activity) || self.term.busy {
            self.review.term_used = true;
            self.review.trace.term = true;
        }
        let t = &mut self.review.trace;
        if let Some(sid) = self.session.as_ref().or(self.reattach.as_ref()) {
            t.session = Some(sid.clone());
        }
        let trace = Box::new(if more { t.clone() } else { std::mem::take(t) });
        self.queue_job(Job::Finish { trace, more });
        if more {
            self.review.trace.term = false;
            self.review.term_mark = Some(self.term.activity);
        }
    }

    pub fn job_done(&mut self, job: Job, done: JobDone) {
        // the rows keep their open diffs
        let was: HashMap<String, (bool, bool, Option<String>)> = self.review.rows.iter().map(|r| (r.change.path.clone(), (r.open, r.all, r.change.by.clone()))).collect();
        self.review.rows = done.rows;
        // a few files show their diffs straight away
        let few = self.review.rows.len() <= 3;
        for r in &mut self.review.rows {
            (r.open, r.all) = was.get(&r.change.path).map_or((few, false), |(open, all, _)| (*open, *all));
        }
        if self.review.confirm_reject.as_ref().is_some_and(|f| !self.review.rows.iter().any(|r| &r.change.path == f)) {
            (self.review.confirm_reject, self.review.confirm_mark) = (None, None);
        }
        if matches!(job, Job::Finish { .. } | Job::Load) && !self.review.rows.is_empty() {
            self.review.collapsed = false;
        }
        if matches!(job, Job::Finish { more: false, .. }) && std::mem::take(&mut self.review.ended) && !self.review.rows.is_empty() {
            self.review_ends += 1;
        }
        let noted = matches!(job, Job::Prepare(_)).then_some(done.result.is_ok());
        match (job, done.result) {
            (Job::Prepare(Then::Send(id)), Ok(())) => match self.held.take_if(|h| h.id == id) {
                // (the agent stopped meanwhile: there's nobody to send it to)
                Some(h) if self.down.is_some() => {
                    self.running = false;
                    self.phase.clear();
                    self.turn_t0 = None;
                    self.give_back(h);
                    self.queue_job(Job::Disarm);
                }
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
                    self.running = false;
                    self.phase.clear();
                    self.turn_t0 = None;
                    self.give_back(h);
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
                self.review.helper = false;
                let what = "the agent can't change anything in this turn";
                self.note(Glyph::Warning, format!("Review mode couldn't take its snapshot, so {what}. {e}"), Tone::Err);
            }
            (Job::Reject(asked), r) => {
                // the agent that made each hears of it: this session's, or another's when it's back
                let here = self.session.clone().or(self.reattach.clone());
                for f in &done.done {
                    match was.get(f).and_then(|(_, _, by)| by.clone()) {
                        Some(by) if Some(&by) != here.as_ref() => self.tell_later(&by, f.clone()),
                        _ if self.review.rejected.contains(f) => {}
                        _ => self.review.rejected.push(f.clone()),
                    }
                }
                self.save_unheard();
                match &done.changed[..] {
                    [] => {}
                    // one the user picked: they're asked about the version there is now
                    [f] if asked.len() == 1 => {
                        self.review.confirm_reject = Some(f.clone());
                        self.review.confirm_mark = self.review.rows.iter().find(|r| &r.change.path == f).map(|r| r.change.mark);
                    }
                    files => {
                        let (it, was) = if files.len() == 1 { ("it was", "it") } else { ("they were", "them") };
                        self.out.push(Out::ToastErr(format!("{} changed after {it} listed, so nothing was done to {was}. Look again, then reject one by one.", file_list(files))));
                    }
                }
                if let (Some(dir), true) = (done.kept, r.is_ok() && done.changed.is_empty()) {
                    self.out.push(Out::Toast(format!("Rejected {}. What was there is kept for 30 days in {}", file_list(&done.done), crate::store::tilde(&dir.to_string_lossy()))));
                }
                if let Err(e) = r {
                    self.out.push(Out::ToastErr(e));
                }
            }
            (_, Err(e)) => self.out.push(Out::ToastErr(e)),
            _ => {}
        }
        if let Some(ok) = noted {
            self.answer_snapshot(ok);
        }
    }

    // ------------------------------------------------------------ events
    /// Drains the engine. Call every frame, shown or not.
    pub fn pump(&mut self, env: &Env) {
        self.sync_env(env);
        self.watch_model(env);
        if self.want_engine && self.engine.is_none() && self.down.is_none() {
            self.ensure_engine(env);
            if self.engine.is_none() {
                self.wake_in(Duration::from_millis(250));
            }
        }
        self.pump_pics(env);
        let evs = match self.engine.as_mut() {
            Some(e) => e.poll(),
            // (the screen was left: no agent runs, but a review may have to end)
            None => {
                if self.review.armed && !self.running {
                    self.review.helper = false;
                    self.end_reviewed_task();
                }
                return self.pump_review();
            }
        };
        for ev in evs {
            self.on_event(ev);
        }
        // (the user took it all out)
        if self.leftover.is_some() && self.input.trim().is_empty() && self.pics.is_empty() && !self.making_pictures() && !self.loading() {
            self.settle_leftover();
        }
        if self.review.armed && !self.running && !self.review.helper {
            self.end_reviewed_task();
        }
        self.pump_review();
        self.sync_gate();
        if self.running {
            self.wake_in(Duration::from_millis(250));
        }
        self.pump_models();
        self.poll_compaction();
        self.poll_ctx_query();
    }

    fn end_reviewed_task(&mut self) {
        self.review.armed = false;
        self.review.ended = true;
        self.list_changes(false);
    }

    pub fn poll_ctx_query(&mut self) {
        let Some(q) = &mut self.ctx_query else { return };
        if q.sent || self.running {
            return;
        }
        let now = Instant::now();
        if now < q.at {
            let d = q.at - now;
            self.wake_in(d);
            return;
        }
        q.sent = true;
        if let Some(sid) = self.session.clone() {
            self.send_cmd(Cmd::RuntimeCommand { session_id: sid, command: "context".into(), args: vec![] });
        }
    }

    /// While a compaction runs: reread the history now and then to see whether it's done.
    pub fn poll_compaction(&mut self) {
        let Some(c) = &mut self.compaction else { return };
        let now = Instant::now();
        if now >= c.next && !self.hist.contains(&Hist::Compaction) {
            c.next = now + COMPACT_POLL;
            if let Some(sid) = self.session.clone() {
                self.get_history(&sid, Hist::Compaction);
            }
        }
        self.wake_in(COMPACT_POLL);
    }

    pub fn mine(&self, ev: &Ev) -> bool {
        match ev.session() {
            Some(s) => self.session.as_deref() == Some(s),
            None => true,
        }
    }

    /// Where the step for `call_id` is; an empty id means the newest one.
    pub fn step_at(&self, call_id: &str) -> Option<usize> {
        self.items.iter().rposition(|it| matches!(it, Item::Step(s) if call_id.is_empty() || s.call_id == call_id))
    }

    /// The step for `call_id`, to change it (its row is made again); an empty id means the newest one.
    pub fn step_mut(&mut self, call_id: &str) -> Option<&mut Step> {
        let i = self.step_at(call_id)?;
        match self.items.get_mut(i) {
            Some(Item::Step(s)) => Some(s),
            _ => None,
        }
    }

    pub fn note(&mut self, icon: Glyph, text: impl Into<String>, tone: Tone) {
        self.items.push(Item::Note { icon, text: text.into(), tone });
    }

    pub fn on_event(&mut self, ev: Ev) {
        // replies about sessions are handled whichever session they name
        match &ev {
            Ev::HelloOk { server, .. } => {
                self.server = Some(server.clone());
                self.down = None;
                self.models.told = None;
                self.tell_models();
                self.send_cmd(Cmd::ListSessions { limit: Some(200) });
                self.give_servers();
                // after Try again: the session shown goes back on, transcript and all. Not when a
                // message already waits to go (its snapshot was being taken): it starts a session,
                // as it would have. If it can't yet (MCP servers wait for an answer), it leaves the
                // screen instead: what's sent next starts another session.
                if let Some(id) = self.reattach.take().filter(|_| self.held.is_none() && self.queued_send.is_none()) {
                    self.keep_rejected(&id);
                    // (a message sent meanwhile waits for this session)
                    let waits = self.waits.take();
                    let shown = std::mem::take(&mut self.parked).then(|| (std::mem::take(&mut self.items), self.ctx_used, self.ctx_stale, self.ctx_about));
                    self.resume(id.clone());
                    if self.session.as_deref() != Some(id.as_str()) {
                        self.leave_session();
                    } else if let Some((items, used, stale, about)) = shown {
                        // (they stay on the screen until the history is there)
                        self.items = items;
                        self.returning = true;
                        (self.ctx_used, self.ctx_stale, self.ctx_about) = (used, stale, about);
                    }
                    self.waits = waits;
                }
                return;
            }
            Ev::EngineDown { reason, message } => {
                self.down = Some((*reason, message.clone()));
                self.server = None;
                // (an approval that waited for its model or its snapshot has nothing to go to)
                (self.models.building, self.pending_build) = (None, None);
                // the turn's calls won't finish: one that waited for a yes wasn't run, one that
                // ran was cut short (code-error.png)
                if self.running || !self.helpers.is_empty() {
                    self.close_thinking(None);
                    self.end_steps(|_| true);
                }
                self.helpers.clear();
                (self.helpers_at, self.helpers_stopping) = (None, false);
                // and what went on in the background ended with it (its row's clock stops too)
                self.items.change(
                    |_, it| matches!(it, Item::Step(s) if s.background.as_ref().is_some_and(agent::Background::running)),
                    |_, it| {
                        if let Item::Step(s) = it
                            && let Some(bg) = s.background.as_mut()
                        {
                            bg.end_with_agent();
                        }
                    },
                );
                self.running = false;
                (self.review.helper, self.review.asked) = (false, None);
                let unread = self.on_way.is_some() || self.items.iter().any(|it| matches!(it, Item::User { queued: true, .. }));
                self.take_back_unread(usize::MAX);
                self.took_back.extend(self.session.clone().filter(|_| unread));
                // (what a session left just now had sent: nobody will say any more what was read)
                while !self.left.is_empty() {
                    self.took_back.insert(self.left[0].session.clone());
                    self.unread_left(0, usize::MAX, false);
                }
                self.stops = 0;
                return;
            }
            // a session that isn't the one shown: nobody notes its files
            Ev::SnapshotNeeded { session_id, n } if self.session.as_deref() != Some(session_id.as_str()) => {
                return self.send_cmd(Cmd::SnapshotTaken { session_id: session_id.clone(), n: *n, ok: false });
            }
            Ev::Sessions { sessions } => {
                self.sessions = sessions.clone();
                return;
            }
            // kept for every session: they can come before the session is the open one
            Ev::McpReady { session_id, tool_count, failed_servers } => {
                self.mcp.ready.insert(session_id.clone(), (*tool_count, failed_servers.clone()));
                self.send_cmd(Cmd::ListTools { session_id: session_id.clone() });
                // (told again whenever the list changes: said once)
                let said = mcp_failed_note(failed_servers);
                if self.session.as_deref() == Some(session_id.as_str()) && !failed_servers.is_empty() && !self.items.iter().any(|it| matches!(it, Item::Note { text, .. } if *text == said)) {
                    self.note(Glyph::Plug, said, Tone::Warn);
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
                        self.on_way = self.unsent.take();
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
                        // a session starts at
                        self.effort = None;
                        self.sync_effort(&sid);
                        // shown by its task until the engine names it
                        if session.title.is_none() {
                            let title = agent::title_of(&text);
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
            Ev::Error { code, message } if code == agent::REWIND_REFUSED => {
                let message = message.clone();
                self.rewind_refused(&message);
                return;
            }
            Ev::Error { code, message } if code == agent::NOT_SENT => {
                let message = message.clone();
                // (the one that starts a turn, or the last one sent during it)
                self.take_back_unread(self.on_way.is_none() as usize);
                self.note(Glyph::Warning, message.clone(), Tone::Err);
                if !self.visible {
                    self.out.push(Out::ToastErr(format!("Coding agent: {message}")));
                }
                return;
            }
            Ev::Error { message, .. } => {
                if let Some(why) = compact_refusal(message).filter(|_| self.compacting) {
                    self.compacted();
                    self.note(Glyph::Compact, why, Tone::Faint);
                    return;
                }
                // (no session came of it: the message that was to start it returns)
                if self.session.is_none() && self.queued_send.is_some() {
                    self.take_back_unread(0);
                }
                self.note(Glyph::Warning, message.clone(), Tone::Err);
                if !self.visible {
                    self.out.push(Out::ToastErr(format!("Coding agent: {message}")));
                }
                self.compacted();
                return;
            }
            _ => {}
        }
        if let Ev::Unread { session_id, steers, first, .. } = &ev
            && let Some(i) = self.left.iter().position(|l| l.session == *session_id)
        {
            return self.unread_left(i, *steers, *first);
        }
        if !self.mine(&ev) {
            return;
        }
        // (whatever the engine said of a message: its first words tell that it took it)
        if matches!(ev, Ev::ReasoningDelta { .. } | Ev::TextDelta { .. } | Ev::ToolStart { .. } | Ev::TurnDone { .. }) {
            self.on_way = None;
            // (at a turn's end only the engine's answer to a Stop tells)
            if self.stops == 0 || !matches!(ev, Ev::TurnDone { .. }) {
                self.taken = None;
            }
        }
        let project = self.project.clone();
        match ev {
            Ev::History { messages, .. } => {
                let mark = compaction_mark(&messages);
                let changed = mark != self.compact_mark;
                self.compact_mark = mark;
                match self.hist.pop_front() {
                    Some(Hist::Rebuild) => {
                        // (a rewind is over once its transcript is back)
                        self.rewinding = None;
                        if std::mem::take(&mut self.returning) {
                            self.come_back(messages);
                        } else {
                            self.rebuild(messages);
                        }
                        self.tell_leftover();
                    }
                    Some(Hist::Rewind) => self.rewind_with(messages),
                    // after a turn: the engine compacts by itself when the context runs full
                    Some(Hist::Glance) if changed && self.compaction.is_none() => {
                        self.ctx_stale = false;
                        // it happened during the turn: above the turn's footer
                        let at = self.items.len() - matches!(self.items.last(), Some(Item::End { .. })) as usize;
                        let text = "The context was nearly full, so older messages were compacted to make room.".to_string();
                        self.items.insert(at, Item::Note { icon: Glyph::Compact, text, tone: Tone::Faint });
                    }
                    Some(Hist::Compaction) => {
                        let Some(c) = &self.compaction else { return };
                        if self.compact_mark != c.mark {
                            self.compaction = None;
                            self.compacted();
                            self.ctx_stale = self.ctx_used.is_some();
                            self.note(Glyph::Compact, "Compacted: older messages are now a short summary, so there is more room for the task.", Tone::Faint);
                        } else if c.t0.elapsed() > COMPACT_WAIT {
                            self.compaction = None;
                            self.compacted();
                            self.note(Glyph::Compact, "Compacting is taking long. It finishes in the background; you can carry on.", Tone::Faint);
                        }
                    }
                    Some(Hist::Glance) | None => {}
                }
            }
            Ev::AlwaysRules { rules, .. } => self.rules = rules,
            Ev::RuntimeCommandResult { command, data, .. } => {
                if command == "context" {
                    self.ctx_query = None;
                    let c = agent::read_context(&data);
                    if self.ctx_used.is_none() {
                        self.ctx_used = c.used;
                        self.ctx_about = c.estimated;
                    }
                    self.unfinished = c.unfinished;
                    self.add_unfinished();
                }
            }
            Ev::TodoState { state, .. } => {
                self.todos = Some(state.todos);
                self.show_plan();
            }
            Ev::Compacted { message, .. } => {
                // accepted, or refused with the reason
                if let Some(why) = compact_refusal(&message) {
                    let why = if self.stopping || why.starts_with("Compaction cancelled") { "Compacting stopped. Nothing was changed.".into() } else { why };
                    self.compacted();
                    self.note(Glyph::Compact, why, Tone::Faint);
                } else if self.compacting {
                    let now = Instant::now();
                    self.compaction = Some(Compaction { mark: self.compact_mark.clone(), t0: now, next: now + COMPACT_POLL / 2 });
                }
            }
            Ev::ModelNote { text, .. } => self.note(Glyph::Compact, text, Tone::Faint),
            Ev::ModelInfo { session_id, model, reasoning_effort, .. } => {
                self.model = model;
                if let Some(e) = reasoning_effort
                    && self.effort.as_ref().is_some_and(|(s, _)| *s == session_id)
                {
                    self.effort = Some((session_id, e));
                }
            }
            Ev::TextDelta { text, message_id, .. } => {
                let goes_on = matches!(self.items.last(), Some(Item::Text { id, .. }) if message_id.is_none() || *id == message_id);
                match self.items.last_mut().filter(|_| goes_on) {
                    Some(Item::Text { text: t, .. }) => t.push_str(&text),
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
            Ev::MessageAccepted { .. } => {
                if let Some(h) = self.on_way.take() {
                    self.taken = Some(h);
                }
            }
            Ev::Unread { steers, first, seen, .. } => self.unread(steers, first, seen),
            Ev::TextDone { .. } | Ev::Ok => {}
            Ev::ToolBackground { call_id, background, .. } => {
                let runs = background.running();
                if let Some(s) = self.step_mut(&call_id) {
                    s.background = Some(background);
                    self.trace(|t, _| if runs { t.starts(&call_id) } else { t.ends(&call_id, 0.0) });
                }
            }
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
                // (what comes once the input is known adds nothing)
                if let Some(s) = self.step_mut(&call_id).filter(|s| s.input.is_null()) {
                    s.raw.push_str(&delta);
                    // complete JSON: read the file for the diff now, before the tool changes it
                    if s.raw.trim_end().ends_with('}') {
                        if let Ok(v) = serde_json::from_str::<Value>(&s.raw) {
                            s.input = v;
                            s.settle_input(project.as_deref());
                        }
                    }
                }
            }
            Ev::ToolCall { call_id, name, input, .. } => {
                if self.step_at(&call_id).is_none() {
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
                    // dsh says a call is made (its tool/call) on another path than its gate's
                    // question, so this can come after the card: the card stays until answered
                    if s.request.is_none() {
                        s.state = StepState::Running;
                        s.t0.get_or_insert_with(Instant::now);
                        if reach(s).is_some_and(|r| r != Reach::Named) {
                            self.trace(|t, _| t.starts(&call_id));
                        }
                    }
                }
            }
            Ev::ToolDone { call_id, output, error, .. } => {
                let stopping = self.stopping;
                let mut failed = None;
                let mut web_since = None;
                if let Some(s) = self.step_mut(&call_id) {
                    // (dsh ends a plan's call with an error when the user sends the plan back)
                    let (output, error) = match &error {
                        Some(e) if sent_back(s, e) => (String::new(), None),
                        None if sent_back(s, &output) => (String::new(), None),
                        _ => (output, error),
                    };
                    // (a command told to stop can end as if it had finished)
                    let cut_short = stopping && error.is_none() && s.state == StepState::Running;
                    s.settle_input(project.as_deref());
                    s.push_output(&output);
                    s.request = None;
                    // (its question or plan is closed, if it was still open)
                    s.ask = None;
                    s.open = s.open && s.state != StepState::Waiting && panel_kind(s).is_none();
                    s.secs = s.t0.map(|t| t.elapsed().as_secs_f64());
                    // refused while its card was still up (stopped, or LocalLM said no for it)
                    if s.state == StepState::Waiting {
                        s.state = StepState::Denied;
                    }
                    if s.state != StepState::Denied {
                        s.state = match &error {
                            None if cut_short => StepState::Stopped,
                            None => StepState::Done,
                            Some(e) if e.eq_ignore_ascii_case(CUT_SHORT) => StepState::Stopped,
                            Some(_) => StepState::Failed,
                        };
                    }
                    // a failed command stays open; a passing one, or a stopped one with nothing to
                    // show, folds to its row
                    if s.kind() == Kind::Run && (s.state == StepState::Done || (s.state == StepState::Stopped && s.output.trim().is_empty())) {
                        s.open = false;
                    }
                    // Plan mode's gate said no: refused, not failed (a command never ran, so it has no
                    // exit code), though a call refused again and again still stops the turn
                    let refused = s.state == StepState::Failed && error.as_deref().is_some_and(is_plan_refusal);
                    s.error = error;
                    if s.state == StepState::Failed {
                        web_since = s.t0.filter(|_| s.kind() == Kind::Web);
                        failed = Some((failure_key(s), failed_what(s), s.kind() == Kind::Todo));
                    }
                    if refused {
                        s.state = StepState::Denied;
                        s.open = false;
                    }
                    if s.kind() == Kind::Todo && s.state == StepState::Done {
                        let dropped = drop_retried_plans(&mut self.items);
                        self.turn_steps = self.turn_steps.saturating_sub(dropped);
                    }
                }
                self.trace_done(&call_id);
                // (searches asked at once all fail alike when the service is down: that's one try)
                let together = web_since.zip(self.stuck_at).is_some_and(|(a, b)| a < b) && self.stuck.as_ref().zip(failed.as_ref()).is_some_and(|(s, f)| s.0 == f.0);
                if !together {
                    self.count_failure(failed);
                }
            }
            Ev::PermissionRequest { request_id, tool_name, description, call_id, input, reason, helper, .. } => {
                let reason = reason.map(|r| format!("Asks even in {} mode, because {r}.", mode_text(self.mode()).0));
                self.close_thinking(None);
                let found = match &call_id {
                    Some(c) => self.step_at(c).is_some(),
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
                    let at = self.items.iter().rposition(|it| matches!(it, Item::Step(s) if s.name == tool_name && !s.finished()));
                    match at.and_then(|i| self.items.get_mut(i)) {
                        Some(Item::Step(s)) => Some(s.as_mut()),
                        _ => None,
                    }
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
                    s.helper = helper;
                    s.open = true;
                    let id = s.call_id.clone();
                    self.trace(|t, _| t.waits(&id));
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
                    .or_else(|| {
                        let open = |it: &Item| matches!(it, Item::Step(s) if !s.finished() && s.ask.is_none() && panel_kind(s) == Some(kind));
                        let its = |it: &Item| matches!(it, Item::Step(s) if questions(s).iter().any(|(q, _)| !q.is_empty() && text.starts_with(q.as_str())));
                        self.items.iter().rposition(|it| open(it) && its(it)).or_else(|| self.items.iter().rposition(open))
                    });
                let i = match at {
                    Some(i) => i,
                    None => {
                        self.turn_steps += 1;
                        let name = if kind == QuestionKind::Plan { PLAN_TOOL } else { ASK_TOOL }.to_string();
                        self.items.push(Item::Step(Box::new(Step::new(call_id.unwrap_or_else(|| request_id.clone()), name))));
                        self.items.len() - 1
                    }
                };
                // (a plan approved that couldn't be built: its card is back, and nothing may change)
                let back = kind == QuestionKind::Plan && matches!(self.items.get(i), Some(Item::Step(s)) if s.reply.is_some());
                if let Item::Step(s) = &mut self.items[i] {
                    s.settle_input(project.as_deref());
                    s.reply = None;
                    s.state = StepState::Running;
                    s.t0.get_or_insert_with(Instant::now);
                    s.open = true;
                    s.ask = Some(Ask { request_id, kind, text, options });
                }
                if back {
                    let pick = self.mode();
                    self.set_approval_mode(ApprovalMode::Plan);
                    self.build_pick = Some(pick).filter(|m| *m != ApprovalMode::Plan);
                } else if kind == QuestionKind::Plan {
                    self.build_pick = None;
                }
                self.scroll_bottom = true;
                if !self.visible {
                    let what = if kind == QuestionKind::Plan { "The coding agent's plan is ready for you" } else { "The coding agent has a question for you" };
                    self.out.push(Out::Toast(what.into()));
                }
            }
            Ev::ContextEstimate { tokens, .. } => {
                self.ctx_used = Some(tokens);
                self.ctx_about = true;
            }
            Ev::TokenUsage { input, output, prompt_tokens, effective_budget, .. } => {
                self.ctx_used = Some(prompt_tokens.unwrap_or(input) + output);
                (self.ctx_stale, self.ctx_about) = (false, false);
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
                    _ => Some(self.why_stopped(message)),
                };
                if let Some(text) = text {
                    self.note(Glyph::Warning, text, Tone::Err);
                }
            }
            Ev::TurnDone { success, .. } => {
                self.review.helper = std::mem::take(&mut self.review.stays) && self.review.armed;
                if self.review.helper {
                    // what's changed so far is listed; the next end of a turn lists the rest
                    self.trace(|t, _| t.starts(HELPER));
                    self.list_changes(true);
                }
                self.close_thinking(None);
                // anything still waiting or running won't finish now
                self.pending_build = None;
                self.end_open_steps();
                if self.stops == 0 {
                    self.unqueue();
                }
                let secs = self.turn_t0.take().map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
                if self.running && !std::mem::take(&mut self.turn_gone) {
                    self.items.push(Item::End { secs, ok: success != Some(false), steps: self.turn_steps });
                }
                self.running = false;
                self.stopping = false;
                if !self.compacting {
                    self.summing = None;
                }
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
                    self.get_history(&sid, Hist::Glance);
                }
            }
            Ev::SoftInterruptInjected { point, .. } => {
                // the user had their say: a fresh start for the loop guard
                self.stuck = None;
                self.unqueue();
                if point == "turn_start" && !self.running {
                    // (a turn the agent starts by itself; the model may have changed since the last)
                    self.mark_model();
                    self.running = true;
                    self.turn_t0 = Some(Instant::now());
                    self.turn_steps = 0;
                    if self.mode() == ApprovalMode::Review {
                        self.cover();
                    }
                }
            }
            Ev::Leftover { session_id, messages } => self.take_leftover(session_id, messages),
            Ev::Helpers { helpers, .. } => self.set_helpers(helpers),
            Ev::HelpersWork { .. } => self.review.stays = true,
            // (what they changed is listed at the next look)
            Ev::HelpersDone { .. } => self.review.helper &= self.running,
            Ev::SnapshotNeeded { session_id, n } => {
                if self.mode() != ApprovalMode::Review {
                    // (the mode is on its way to the engine)
                    return self.send_cmd(Cmd::SnapshotTaken { session_id, n, ok: true });
                }
                self.review.helper |= !self.running;
                self.cover();
                self.review.asked = Some(n);
                self.answer_snapshot(true);
            }
            Ev::SessionStatus { status, .. } => {
                match status.as_str() {
                    "compacting" => {
                        self.compacting = true;
                        self.summing.get_or_insert_with(now_ms);
                    }
                    "summarizing" => _ = self.summing.get_or_insert_with(now_ms),
                    // (one asked for by hand is over once its answer is here)
                    "summarized" if !self.compacting => self.summing = None,
                    "idle" if self.compaction.is_none() => self.compacted(),
                    _ => {}
                }
            }
            // handled above
            Ev::HelloOk { .. } | Ev::EngineDown { .. } | Ev::Error { .. } | Ev::Sessions { .. } | Ev::Attached { .. } | Ev::SessionRenamed { .. } | Ev::McpReady { .. } | Ev::Tools { .. } => {}
        }
    }

    /// Steps that won't finish now: one that waited for a yes wasn't run, one that ran was cut short.
    /// (A subagent at work goes on, and its card still waits.)
    fn end_open_steps(&mut self) {
        let here: Vec<String> = self.helpers.iter().map(|h| h.id.clone()).collect();
        self.end_steps(|s| s.helper.as_ref().is_none_or(|h| !here.contains(h)));
    }

    fn end_steps(&mut self, which: impl Fn(&Step) -> bool) {
        self.items.change(
            |_, it| matches!(it, Item::Step(s) if (s.ask.is_some() || !s.finished()) && which(s)),
            |_, it| {
                if let Item::Step(s) = it {
                    s.ask = None;
                    if !s.finished() {
                        s.request = None;
                        s.state = if s.state == StepState::Waiting { StepState::Denied } else { StepState::Stopped };
                    }
                }
            },
        );
    }

    /// The messages sent during the task reached the agent (or won't).
    fn unqueue(&mut self) {
        self.items.change(
            |_, it| matches!(it, Item::User { queued: true, .. }),
            |_, it| {
                if let Item::User { queued, .. } = it {
                    *queued = false;
                }
            },
        );
    }

    /// The plan shows under its newest update; older ones fold away.
    pub fn show_plan(&mut self) {
        let Some(todos) = self.todos.clone() else { return };
        let newest = self.items.iter().rposition(|it| matches!(it, Item::Step(s) if s.kind() == Kind::Todo && s.state == StepState::Done));
        self.items.change(
            |i, it| matches!(it, Item::Step(s) if s.kind() == Kind::Todo && (Some(i) == newest || s.open)),
            |i, it| {
                if let Item::Step(s) = it {
                    if Some(i) == newest {
                        s.open = !todos.is_empty();
                        s.todos = Some(todos.clone());
                    } else {
                        s.open = false;
                    }
                }
            },
        );
    }

    /// While no engine runs (the screen was left): steps whose background command ended, by the
    /// Running list, say how. `up`: dsh still runs; without it a command that isn't listed is gone.
    pub fn commands_ended(&mut self, rows: &[crate::dsh::procs::Row], up: bool) {
        let row = |s: &Step| s.background.as_ref().filter(|b| b.running()).map(|b| rows.iter().find(|r| r.id == b.row_id));
        self.items.change(
            |_, it| matches!(it, Item::Step(s) if row(s).is_some_and(|r| r.map_or(!up, |r| !r.status.live()))),
            |_, it| {
                if let Item::Step(s) = it
                    && let Some(bg) = s.background.as_mut()
                {
                    match rows.iter().find(|r| r.id == bg.row_id).and_then(crate::dsh::conv::end_of) {
                        Some(end) => *bg = end,
                        None => bg.end_with_agent(),
                    }
                }
            },
        );
    }

    pub fn close_thinking(&mut self, secs: Option<f64>) {
        // (only the newest thought can be live)
        let newest = self.items.iter().rposition(|it| matches!(it, Item::Thinking { .. }));
        let live = newest.filter(|i| matches!(self.items[*i], Item::Thinking { live: true, .. }));
        if let Some(Item::Thinking { live, secs: s, t0, .. }) = live.and_then(|i| self.items.get_mut(i)) {
            *live = false;
            *s = Some(secs.unwrap_or_else(|| t0.elapsed().as_secs_f64()));
        }
    }

    /// The loop guard: stops the turn when the same call has failed the same way [`STUCK_AFTER`]
    /// times in a row, leaving one row for it and one line saying why. `failed` is the latest
    /// call's failure (its [`failure_key`], what to call it, and whether it's a plan update);
    /// `None` for one that didn't fail.
    pub fn count_failure(&mut self, failed: Option<(String, String, bool)>) {
        let Some((key, what, plan)) = failed else {
            self.stuck = None;
            return;
        };
        let n = match &self.stuck {
            Some((k, n)) if *k == key => n + 1,
            _ => 1,
        };
        self.stuck = Some((key.clone(), n));
        self.stuck_at = Some(Instant::now());
        if n < STUCK_AFTER || !self.running || self.stopping || self.session.is_none() {
            return;
        }
        // one row: for the plan, its last failed update this turn (each was a try at the same
        // update), else the last of the streak
        let dropped = match plan {
            true => drop_failed(&mut self.items, |s| s.kind() == Kind::Todo, usize::MAX),
            // (web calls made together count as one try but are a row each)
            false => drop_failed(&mut self.items, |s| failure_key(s) == key, if what.contains(" web_") { usize::MAX } else { n as usize }),
        };
        self.turn_steps = self.turn_steps.saturating_sub(dropped);
        self.note(Glyph::Warning, format!("Stopped: {what} failed {n} times in a row with the same error, so the agent was stuck in a loop."), Tone::Warn);
        self.cancel();
    }

    /// The session shown is back on after the screen was left: the rows stay as they are (what's open,
    /// the thoughts, the times), as long as the history tells the same. Else the history is shown,
    /// with the steps both have as they were.
    fn come_back(&mut self, messages: Vec<HistoryMessage>) {
        let mut shown = std::mem::take(&mut self.items);
        self.rebuild(messages);
        // (the history has no thoughts, times or notes)
        fn told(items: &[Item]) -> Vec<(char, &str)> {
            let one = |it| match it {
                &Item::User { ref text, .. } => Some(('u', text.trim())),
                &Item::Text { ref text, .. } => Some(('t', text.trim())).filter(|t| !t.1.is_empty()),
                &Item::Step(ref s) => Some(('s', s.call_id.as_str())),
                _ => None,
            };
            items.iter().filter_map(one).collect()
        }
        let old: HashMap<String, usize> = shown.iter().enumerate().filter_map(|(i, it)| if let Item::Step(s) = it { Some((s.call_id.clone(), i)) } else { None }).collect();
        if told(&shown) == told(&self.items) {
            // what ended in the background meanwhile is the one thing that may be new
            for it in self.items.iter() {
                if let Item::Step(now) = it
                    && let Some(i) = old.get(&now.call_id)
                    && matches!(&shown[*i], Item::Step(s) if s.background != now.background)
                    && let Some(Item::Step(s)) = shown.get_mut(*i)
                {
                    s.background = now.background.clone();
                }
            }
            self.items = shown;
            return;
        }
        let was = |id: &str| old.get(id).and_then(|i| if let Item::Step(s) = &shown[*i] { Some((s.open, s.all, s.secs)) } else { None });
        self.items.change(
            |_, it| matches!(it, Item::Step(s) if was(&s.call_id).is_some()),
            |_, it| {
                if let Item::Step(s) = it
                    && let Some(w) = was(&s.call_id)
                {
                    (s.open, s.all, s.secs) = w;
                }
            },
        );
    }

    /// A row read back was written by this model: the message it answers says so, or, where the model
    /// changed within a turn, a row of its own.
    fn wrote(&mut self, name: String, goes_to: Option<String>) {
        let at = self.items.iter().rposition(|it| matches!(it, Item::User { .. } | Item::Model { .. }));
        match at.map(|i| &self.items[i]) {
            Some(Item::User { by: None, .. }) => {
                if let Some(Item::User { by, .. }) = at.and_then(|i| self.items.get_mut(i)) {
                    *by = Some(name);
                }
            }
            Some(Item::User { by: Some(n), .. } | Item::Model { name: n, .. }) if *n == name => {}
            _ => self.items.push(Item::Model { name, goes_to }),
        }
    }

    pub fn rebuild(&mut self, messages: Vec<HistoryMessage>) {
        let project = self.project.clone();
        self.items.clear();
        for m in messages {
            if let Some((name, goes_to)) = m.model.clone() {
                self.wrote(name, goes_to);
            }
            match m.role.as_str() {
                "user" if !m.content.trim().is_empty() || !m.images.is_empty() => {
                    let pics: Vec<Pic> = m.images.into_iter().map(|(mime, data)| Pic::new(mime, data)).collect();
                    let content = m.content.as_str();
                    match split_rejected(content) {
                        Some((text, files)) => {
                            let text = typed_with_pics(text, pics.len()).to_string();
                            self.items.push(Item::User { text, pics, steer: false, queued: false, by: None });
                            self.note(Glyph::Undo, told_rejected(&files), Tone::Faint);
                        }
                        None => {
                            let text = typed_with_pics(content, pics.len()).to_string();
                            self.items.push(Item::User { text, pics, steer: false, queued: false, by: None });
                        }
                    }
                }
                "assistant" if !m.content.trim().is_empty() => self.items.push(Item::Text { text: m.content, id: None }),
                "tool" => {
                    let Some(t) = m.tool else { continue };
                    let mut s = Step::new(t.id, t.name);
                    s.input = t.input;
                    s.background = t.background;
                    s.settle_input(project.as_deref());
                    s.push_output(&m.content);
                    s.state = StepState::Done;
                    if sent_back(&mut s, m.content.trim_start_matches("Error: ")) {
                        self.items.push(Item::Step(Box::new(s)));
                        continue;
                    }
                    if s.name == PLAN_TOOL && m.content.starts_with(plan::DSH_APPROVED) {
                        s.reply = Some(plan::APPROVED.into());
                        s.output.clear();
                    }
                    if let Some(why) = m.content.strip_prefix("Error: ").filter(|w| is_plan_refusal(w)) {
                        // Plan mode refused it at the gate: it never ran
                        s.output.clear();
                        s.state = StepState::Denied;
                        s.error = Some(why.trim().to_string());
                    } else if let Some(why) = m.content.strip_prefix("Error: ").filter(|w| w.starts_with(USER_DENIED) || w.trim_end().ends_with(NOT_RUN)) {
                        // the user said no, or stopped the task while its card was up (dsh)
                        s.output.clear();
                        s.state = StepState::Denied;
                        s.decision = why.starts_with(USER_DENIED).then_some(PermissionDecision::Deny);
                        s.error = Some(why.trim().to_string());
                    } else if m.content.strip_prefix("Error: ") == Some(CUT_SHORT) {
                        // it ran, or was asked, when the task was stopped
                        s.output.clear();
                        s.state = StepState::Stopped;
                        s.error = Some(CUT_SHORT.into());
                    } else if m.content.trim_start_matches("Error: ").starts_with(TOOL_MISSING) {
                        // the stand-in result of a call that never finished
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
                        self.note(Glyph::Compact, text, Tone::Faint);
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
    pub fn add_unfinished(&mut self) {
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
    /// A session's first message can't be taken back: a rewind keeps one at least. So rewinding the
    /// first turn starts a new session and leaves this one as it was: Resume session still lists it, and Undo rewind
    /// goes back to it.
    pub fn rewind_with(&mut self, messages: Vec<HistoryMessage>) {
        let Some(sid) = self.session.clone() else { return };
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
        // (only user and assistant messages count)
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

    /// The engine refused the rewind just asked for, saying `why`: the message stays in the session, so
    /// its words and pictures leave the composer again (unless they were changed meanwhile), and
    /// the transcript, which is as it was, isn't reloaded (that would wipe the note).
    pub fn rewind_refused(&mut self, why: &str) {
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
            *h = Hist::Glance;
        }
        let why = why.trim().trim_end_matches('.');
        self.note(Glyph::Warning, format!("Couldn't rewind: the coding agent said \"{why}\". Nothing was removed."), Tone::Err);
        self.scroll_bottom = true;
    }

    /// No store job is running or waiting.
    pub fn review_idle(&self) -> bool {
        self.review.running.is_none() && self.review.jobs.is_empty()
    }

    /// Asks the view to call [`CodeState::pump`] again within `d` (it keeps the soonest).
    pub fn wake_in(&mut self, d: Duration) {
        let at = Instant::now() + d;
        if self.wake.is_none_or(|w| at < w) {
            self.wake = Some(at);
        }
    }

    /// The time the view should wake at, once: taken, it's forgotten.
    pub fn take_wake(&mut self) -> Option<Instant> {
        self.wake.take()
    }

    /// What the user did, in the view's words. The view's own acts (a file dialog, the terminal,
    /// the MCP page, a picture shown big) are the view's to do first: here they do nothing.
    pub fn act(&mut self, a: Act, env: &Env) {
        match a {
            Act::Toggle(i) => {
                if let Some(Item::Step(s)) = self.items.get_mut(i) {
                    s.open = !s.open;
                }
            }
            Act::ShowAll(i) => {
                if let Some(Item::Step(s)) = self.items.get_mut(i) {
                    s.all = !s.all;
                }
            }
            Act::ToggleThought(i) => {
                if let Some(Item::Thinking { open, .. }) = self.items.get_mut(i) {
                    *open = !*open;
                }
            }
            Act::Answer(i, d) => self.answer(i, d),
            Act::Prompt(p) => {
                self.input = p;
                self.focus_input = true;
            }
            Act::OpenProject(p) => self.open_project(p),
            Act::CloseProject => self.close_project(),
            Act::Resume(id) => self.resume(id),
            Act::NewSession => self.new_session(),
            Act::Compact => self.compact(),
            Act::Rewind => self.rewind(),
            Act::UndoRewind => self.undo_rewind(),
            Act::StartModel => self.out.push(Out::StartModel),
            Act::Retry => self.restart_engine(),
            Act::Send => self.send(env),
            Act::Unpic(j) => {
                if j < self.pics.len() {
                    self.pics.remove(j);
                }
            }
            Act::OpenPic(i, j) => {
                if let Some(Item::User { pics, .. }) = self.items.get(i) {
                    if let Some(p) = pics.get(j) {
                        self.out.push(Out::OpenImage(p.key, p.data.to_string()));
                    }
                }
            }
            Act::Stop => self.cancel(),
            Act::Think(e) => {
                self.think = e;
                self.out.push(Out::Think(e));
            }
            Act::Revoke(rule) => {
                if let Some(sid) = self.session.clone() {
                    self.send_cmd(Cmd::RevokeRule { session_id: sid, rule });
                }
            }
            Act::Mode(m) => self.set_approval_mode(m),
            Act::Accept(files) => self.queue_job(Job::Accept(files)),
            Act::Reject(files) => {
                let (asked, mark) = (self.review.confirm_reject.take(), self.review.confirm_mark.take());
                let shown = |f: &String| match mark {
                    // the version the user said yes to, not one listed since
                    Some(m) if asked.as_ref() == Some(f) => Some(m),
                    _ => self.review.rows.iter().find(|r| &r.change.path == f).map(|r| r.change.mark),
                };
                let files = files.into_iter().filter_map(|f| shown(&f).map(|m| (f, m))).collect();
                self.queue_job(Job::Reject(files));
            }
            Act::RejectAsk(file) => {
                self.review.confirm_mark = self.review.rows.iter().find(|r| r.change.path == file).map(|r| r.change.mark);
                self.review.confirm_reject = Some(file);
            }
            Act::RejectCancel => (self.review.confirm_reject, self.review.confirm_mark) = (None, None),
            Act::ReviewToggle(i) => {
                if let Some(r) = self.review.rows.get_mut(i) {
                    r.open = !r.open;
                }
            }
            Act::ReviewShowAll(i) => {
                if let Some(r) = self.review.rows.get_mut(i) {
                    r.all = !r.all;
                }
            }
            Act::ReviewCollapse => self.review.collapsed = !self.review.collapsed,
            Act::CloseMcp => self.refresh_mcp(),
            Act::McpAnswer(allow) => self.answer_mcp(allow),
            Act::ToggleMemory => self.out.push(Out::ToggleMemory),
            Act::EditMemory => self.out.push(Out::OpenMemory),
            Act::Choose(i, n) => self.choose(i, n),
            Act::BuildIn(m) => self.build_pick = Some(m),
            Act::Build(i) => self.build_when_ready(i),
            Act::KeepPlanning(i) => {
                let text = std::mem::take(&mut self.input);
                self.keep_planning(i, &text);
            }
            Act::OpenFolder | Act::Attach | Act::OpenMcp | Act::ToggleTerminal | Act::SystemTerminal => {}
        }
    }

    /// The files "Accept all" keeps: every changed file listed.
    pub fn accept_all_files(&self) -> Vec<String> {
        self.review.rows.iter().map(|r| r.change.path.clone()).collect()
    }

    /// The files "Reject all" puts back: those that can be, but not files that may hold the user's
    /// own changes (each of those asks first).
    pub fn reject_all_files(&self) -> Vec<String> {
        self.review.rows.iter().filter(|r| r.change.can_reject && !r.yours).map(|r| r.change.path.clone()).collect()
    }

    /// Shift+Tab switches Plan mode: a project is open.
    pub fn plan_key_ok(&self) -> bool {
        self.project.is_some()
    }

    /// The open project's sessions, newest first.
    pub fn sessions_here(&self) -> Vec<SessionInfo> {
        self.project_sessions()
    }

    /// A recent project's line on the screen with no project: "4 sessions · 2 h ago", from the
    /// sessions the engine listed (its latest 200); empty before it listed them or with none there.
    pub fn project_detail(&self, dir: &str) -> String {
        let here = self.sessions.iter().filter(|s| s.working_dir.as_deref().is_some_and(|w| same_dir(w, dir)));
        let (n, latest) = here.fold((0usize, None::<i64>), |(n, t), s| (n + 1, t.max(s.updated_at_ms)));
        project_detail(n, latest, chrono::Utc::now().timestamp_millis())
    }

    /// The terminal's Run command saved for the open project.
    pub fn run_command(&self) -> Option<String> {
        self.project.as_ref().and_then(|p| self.run_cmds.get(p).cloned())
    }

    /// Saves (or, empty, forgets) the open project's terminal Run command.
    pub fn save_run_command(&mut self, cmd: &str) {
        if let Some(p) = self.project.clone() {
            if cmd.trim().is_empty() {
                self.run_cmds.remove(&p);
            } else {
                self.run_cmds.insert(p, cmd.trim().to_string());
            }
            self.out.push(Out::RunCommands(self.run_cmds.clone()));
        }
    }
}

// ======================================================================= diffs

pub fn resolve(project: Option<&str>, file: &str) -> PathBuf {
    let p = Path::new(file);
    match project {
        Some(dir) if p.is_relative() => Path::new(dir).join(p),
        _ => p.to_path_buf(),
    }
}

/// The name a review's trace has for subagents that work on after their turn.
const HELPER: &str = "subagents";

/// Which files a call may change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Those it names.
    Named,
    /// Any, while it runs.
    While,
    /// Any, and what it started goes on after it: a terminal, a subagent.
    On,
}

/// `None`: the call changes nothing.
fn reach(s: &Step) -> Option<Reach> {
    match s.kind() {
        Kind::Edit | Kind::Write | Kind::Patch => Some(Reach::Named),
        Kind::Read | Kind::Search | Kind::Todo | Kind::Web => None,
        _ if panel_tool(s).is_some() => None,
        Kind::Run | Kind::Mcp => Some(Reach::While),
        Kind::Other if ["subagent", "subagent_fork", "send_message"].contains(&s.name.as_str()) => Some(Reach::On),
        Kind::Other if crate::dsh::policy::FREE.contains(&s.name.as_str()) => None,
        Kind::Other => Some(Reach::On),
    }
}

pub fn is_web_search(s: &Step) -> bool {
    matches!(s.name.as_str(), "web_search" | "websearch")
}

/// What a web search looks for: one call of dsh's `web_search` may ask several things.
pub fn web_queries(s: &Step) -> Vec<String> {
    let list = s.input["queries"].as_array().into_iter().flatten().filter_map(Value::as_str);
    list.map(|q| q.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|q| !q.is_empty()).collect()
}

/// The files an edit, write or patch call names, relative to the project (as the review list
/// shows them). Files outside the project are left out.
pub fn files_named(s: &Step, project: &str) -> Vec<String> {
    let named = match s.kind() {
        Kind::Edit | Kind::Write | Kind::Patch => crate::guard::edit_targets(&s.input).unwrap_or_default(),
        _ => vec![],
    };
    named.iter().filter_map(|f| project_relative(project, f)).collect()
}

/// `file` (absolute, or relative to the project) relative to the project, `/`-separated; `None`
/// when it is outside.
pub fn project_relative(project: &str, file: &str) -> Option<String> {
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

pub fn read_small(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > DIFF_FILE_CAP {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

pub fn edit_ops(input: &Value) -> Vec<(String, String, bool)> {
    let one = |e: &Value| Some((e["old_string"].as_str()?.to_string(), e["new_string"].as_str()?.to_string(), e["replace_all"].as_bool().unwrap_or(false)));
    match input["edits"].as_array() {
        Some(list) => list.iter().filter_map(one).collect(),
        None => one(input).into_iter().collect(),
    }
}

/// The change a tool call makes, if it's an edit: against the file on disk when the edit applies
/// to it, otherwise from the edit's own text.
pub fn diff_for(name: &str, input: &Value, project: Option<&str>) -> Option<Diff> {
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
                // already written (dsh can run a call its gate let through before the screen
                // hears of it): what the file held before is gone, so its text shows as added
                Some(c) if c == content && !content.is_empty() => (String::new(), false),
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
pub fn unified(old: &str, new: &str, exact: bool) -> Diff {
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
pub fn patch_diff(text: &str) -> Diff {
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
pub fn clean_output(s: &str) -> String {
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

pub fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// A path as shown in a step: relative to the project when inside it.
pub fn shown_path(p: &str, project: Option<&str>) -> String {
    if let Some(dir) = project {
        if let Some(rest) = p.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) {
            return rest.to_string();
        }
    }
    tilde(p)
}

pub fn same_dir(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// "N sessions · when" (the design's recent projects): `just now`, `12 min ago`, `2 h ago`,
/// `yesterday`, `3 d ago`, `3 w ago`. Empty with no sessions.
pub fn project_detail(sessions: usize, latest_ms: Option<i64>, now_ms: i64) -> String {
    if sessions == 0 {
        return String::new();
    }
    let count = if sessions == 1 { "1 session".to_string() } else { format!("{sessions} sessions") };
    let Some(t) = latest_ms else { return count };
    let secs = (now_ms - t).max(0) / 1000;
    let when = match secs {
        0..60 => "just now".to_string(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        86_400..172_800 => "yesterday".to_string(),
        172_800..604_800 => format!("{} d ago", secs / 86_400),
        _ => format!("{} w ago", secs / 604_800),
    };
    format!("{count} · {when}")
}

/// How long ago, short: `now`, `5m`, `3h`, `2d`, then the date.
pub fn ago(ms: Option<i64>) -> String {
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

pub fn secs_label(s: f64) -> String {
    if s < 60.0 { format!("{s:.1}s") } else { format!("{}m {:02}s", (s / 60.0) as u64, (s % 60.0) as u64) }
}

/// Why a compaction was refused, if this is a refusal ("Cannot compact: …").
pub fn compact_refusal(message: &str) -> Option<String> {
    Some(message.split("Cannot compact:").nth(1)?.trim().lines().next().unwrap_or_default().trim().to_string())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// What the agent is told of a call the user said no to (`dsh::backend`).
pub const USER_DENIED: &str = "The user denied this tool call.";
/// How LocalLM's words for a call it never let run end (`dsh::backend`, `dsh::gate`).
const NOT_RUN: &str = "so this tool call was not run.";

/// The error of a call a stop cut short (`dsh::conv`).
pub const CUT_SHORT: &str = "interrupted";

/// The words of Plan mode's refusals at the gate (`dsh::policy`): "Blocked: LocalLM is in
/// Plan mode, which is read-only, …" (or LLM Panel, LocalLM's name before, in older sessions).
pub fn is_plan_refusal(text: &str) -> bool {
    text.starts_with("Blocked: ") && text.contains(" is in Plan mode, which is read-only")
}

/// The text the engine gives a tool call that never finished, once the session goes on.
pub const TOOL_MISSING: &str = "Tool output missing (session interrupted";

/// The engine's note in a compacted session's history (`dsh::conv::COMPACTED`), which changes with each compaction.
pub fn compaction_mark(messages: &[HistoryMessage]) -> Option<String> {
    messages.iter().find(|m| m.role == "system" && m.content.starts_with(COMPACTED)).map(|m| m.content.clone())
}

/// What the transcript says for that note (`None` for other system rows).
pub fn compaction_note(content: &str) -> Option<String> {
    content.starts_with(COMPACTED).then(|| "Older messages were compacted to make room.".to_string())
}

/// Hides plan updates that failed when a later one in the same turn worked (the model tried again;
/// the failure is noise once it's fixed). Returns how many were hidden.
pub fn drop_retried_plans(items: &mut Items) -> usize {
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
pub fn failure_key(s: &Step) -> String {
    let command = if s.kind() == Kind::Run { s.input["command"].as_str().unwrap_or("") } else { "" };
    format!("{}\u{0}{}\u{0}{command}", s.name, s.error.as_deref().unwrap_or(""))
}

/// The failed call, as the loop guard's note names it.
pub fn failed_what(s: &Step) -> String {
    match s.kind() {
        Kind::Todo => "the plan update".into(),
        Kind::Run => "the command".into(),
        Kind::Edit | Kind::Write | Kind::Patch => "the edit".into(),
        _ => format!("the {} call", s.name),
    }
}

/// Of the last `n` calls this turn that failed and are `same`, keeps only the last: the rest were
/// tries at the same thing. Returns how many went.
pub fn drop_failed(items: &mut Items, same: impl Fn(&Step) -> bool, n: usize) -> usize {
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

pub fn first_line(s: &str, max: usize) -> String {
    let line = s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if line.chars().count() > max { format!("{}…", line.chars().take(max - 1).collect::<String>()) } else { line.to_string() }
}

/// The row text of a step: icon, verb, target and trailing details.
pub fn step_label(s: &Step, project: Option<&str>) -> (Glyph, String, String) {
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
        Kind::Read => (Glyph::File, pick("Reading", "Read", "Read", "Couldn't read", "Didn't read"), path()),
        Kind::Edit => (Glyph::Edit, pick("Editing", "Edit", "Edited", "Edit failed", "Didn't edit"), path()),
        Kind::Write => {
            let created = s.diff.as_ref().is_some_and(|d| d.created);
            let done = if created { "Created" } else { "Wrote" };
            (Glyph::Write, pick("Writing", if created { "Create" } else { "Write" }, done, "Write failed", "Didn't write"), path())
        }
        Kind::Patch => {
            // (as the gate reads them; a patch in the unified form names a file twice)
            let mut files: Vec<String> = crate::guard::edit_targets(&s.input).unwrap_or_default().iter().map(|f| shown_path(f, project)).collect();
            files.dedup();
            let target = match files.len() {
                0 => String::new(),
                1 => files[0].clone(),
                n => format!("{} and {} more", files[0], n - 1),
            };
            (Glyph::Patch, pick("Patching", "Patch", "Patched", "Patch failed", "Didn't patch"), target)
        }
        Kind::Run => (Glyph::Terminal, pick("Running", "Run", "Ran", "Ran", "Didn't run"), str_arg(&["command", "cmd"])),
        Kind::Search => {
            let q = str_arg(&["query", "pattern", "glob", "path"]);
            (Glyph::Search, pick("Searching for", "Search for", "Searched for", "Search failed:", "Didn't search for"), q)
        }
        Kind::Todo => (Glyph::Todo, pick("Updating the plan", "Update the plan", "Updated the plan", "Plan update failed", "Didn't update the plan"), String::new()),
        Kind::Web => {
            let queries = web_queries(s);
            let target = if queries.is_empty() { str_arg(&["url", "query"]) } else { first_line(&queries.join(" · "), 200) };
            let verb = if is_web_search(s) { pick("Searching the web for", "Search the web for", "Searched the web for", "Web search failed:", "Didn't search") } else { pick("Fetching", "Fetch", "Fetched", "Couldn't fetch", "Didn't fetch") };
            (Glyph::Web, verb, target)
        }
        Kind::Mcp if panel_tool(s) == Some(plan::SHOT_TOOL) => {
            let delay = s.input["delay_seconds"].as_f64().unwrap_or(0.0).clamp(0.0, 60.0);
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
            (Glyph::Camera, pick("Taking a screenshot", "Take a screenshot", "Took a screenshot", "Screenshot failed", "Didn't take a screenshot"), note)
        }
        Kind::Mcp => {
            let called = mcp::split_tool(&s.name).map_or(s.name.clone(), |(tool, server)| format!("{tool}  ·  {server}"));
            (Glyph::Plug, pick("Using", "Use", "Used", "Failed:", "Didn't use"), called)
        }
        Kind::Other => {
            let target = s.input.as_object().and_then(|m| m.values().find_map(|v| v.as_str().map(|x| first_line(x, 80)))).unwrap_or_default();
            (Glyph::Tool, s.name.clone(), target)
        }
    }
}

/// Whether opening a step's row would show anything.
pub fn has_details(s: &Step) -> bool {
    let error_shown = s.error.is_some() && s.state != StepState::Stopped;
    match s.kind() {
        Kind::Edit | Kind::Write | Kind::Patch => s.diff.as_ref().is_some_and(|d| !d.lines.is_empty()) || error_shown,
        Kind::Run => !s.input.is_null(),
        Kind::Todo => s.todos.as_ref().is_some_and(|t| !t.is_empty()) || !s.output.trim().is_empty() || error_shown,
        Kind::Read | Kind::Search | Kind::Web => !s.output.trim().is_empty() || error_shown,
        Kind::Mcp | Kind::Other => !s.input.is_null() || !s.output.trim().is_empty() || error_shown,
    }
}

/// Which of LocalLM's own tools a call is, if it is one.
pub fn panel_tool(s: &Step) -> Option<&str> {
    let (server, tool) = s.name.strip_prefix("mcp__")?.split_once("__")?;
    (server == plan::SERVER).then_some(tool)
}

/// dsh's tool for a question to the user, and the one for a finished plan.
pub const ASK_TOOL: &str = "ask_user_question";
pub const PLAN_TOOL: &str = "exit_plan_mode";

/// Whether a call puts something to the user, and what.
pub fn panel_kind(s: &Step) -> Option<QuestionKind> {
    match s.name.as_str() {
        ASK_TOOL => Some(QuestionKind::Ask),
        PLAN_TOOL => Some(QuestionKind::Plan),
        _ => None,
    }
}

/// The questions a call asks, each with what the user answered (dsh asks several in one call; its
/// result has the answers).
pub fn questions(s: &Step) -> Vec<(String, Option<String>)> {
    let Some(asked) = s.input["questions"].as_array() else {
        // (its input isn't here yet)
        return plan::answer_in(told(s)).map(|a| (String::new(), Some(a.to_string()))).into_iter().collect();
    };
    let result: Value = serde_json::from_str(s.output.trim()).unwrap_or_default();
    let answers = result["answers"].as_array().map(Vec::as_slice).unwrap_or_default();
    let said = |i: usize, q: &Value| {
        let a = answers.iter().find(|a| a["id"].is_string() && a["id"] == q["id"]).or_else(|| answers.get(i))?;
        let picked = a["selected"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let words: Vec<&str> = picked.chain(a["custom"].as_str()).map(str::trim).filter(|w| !w.is_empty()).collect();
        (!words.is_empty()).then(|| words.join(", "))
    };
    let mut all: Vec<_> = asked.iter().enumerate().map(|(i, q)| (q["question"].as_str().unwrap_or_default().trim().to_string(), said(i, q))).collect();
    // (the only one's answer, while it's on its way)
    if let [(_, a @ None)] = all.as_mut_slice() {
        *a = s.reply.as_deref().and_then(plan::answer_in).map(str::to_string);
    }
    all
}

/// Takes a plan the user sent back for what it is: an answer, not a failure of the call. `result` is
/// what dsh gave; whether it was that.
fn sent_back(s: &mut Step, result: &str) -> bool {
    let Some(words) = plan::dsh_sent_back(result).filter(|_| s.name == PLAN_TOOL) else { return false };
    s.reply = Some(plan::keep(words));
    s.output.clear();
    s.error = None;
    true
}

/// What the agent was told: the call's result, or the user's answer while it's on its way.
pub fn told(s: &Step) -> &str {
    match s.output.trim() {
        "" => s.reply.as_deref().unwrap_or(""),
        out => out,
    }
}

/// A line of Markdown as plain text: no heading, quote or list marker, emphasis or code ticks.
pub fn plain_line(line: &str) -> String {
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
pub fn plan_gist(plan: &str) -> String {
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

/// What Run offers the first time, guessed from the project's files.
pub fn guess_run_command(dir: &Path) -> String {
    let has = |f: &str| dir.join(f).is_file();
    if has("Cargo.toml") {
        return "cargo run".into();
    }
    if has("package.json") {
        let pm = if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("yarn.lock") {
            "yarn"
        } else if has("bun.lockb") || has("bun.lock") {
            "bun"
        } else {
            "npm"
        };
        let dev = std::fs::read_to_string(dir.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .is_some_and(|v| v["scripts"]["dev"].is_string());
        return match (pm, dev) {
            ("yarn", true) => "yarn dev".into(),
            ("yarn", false) => "yarn start".into(),
            (pm, true) => format!("{pm} run dev"),
            (pm, false) => format!("{pm} start"),
        };
    }
    if has("Makefile") || has("makefile") || has("GNUmakefile") {
        return "make".into();
    }
    if has("go.mod") {
        return "go run .".into();
    }
    if has("main.py") {
        return "python3 main.py".into();
    }
    String::new()
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn a_recent_projects_detail_counts_its_sessions_and_says_when() {
        let now = 1_800_000_000_000;
        let ago = |s: i64| Some(now - s * 1000);
        assert_eq!(super::project_detail(0, None, now), "");
        assert_eq!(super::project_detail(1, ago(20), now), "1 session · just now");
        assert_eq!(super::project_detail(4, ago(2 * 3600 + 5), now), "4 sessions · 2 h ago");
        assert_eq!(super::project_detail(11, ago(30 * 3600), now), "11 sessions · yesterday");
        assert_eq!(super::project_detail(2, ago(3 * 86_400), now), "2 sessions · 3 d ago");
        assert_eq!(super::project_detail(1, ago(22 * 86_400), now), "1 session · 3 w ago");
        assert_eq!(super::project_detail(3, ago(12 * 60), now), "3 sessions · 12 min ago");
        assert_eq!(super::project_detail(3, None, now), "3 sessions");
    }

    use super::*;
    use serde_json::json;

    /// The user's clicks these tests make, by name.
    fn test_step(c: &mut CodeState, step: &str, env: &Env) -> bool {
        let (cmd, arg) = step.split_once(':').unwrap_or((step, ""));
        match cmd {
            "ACCEPT" => c.act(Act::Accept(vec![arg.to_string()]), env),
            "REJECTALL" => {
                let files = c.reject_all_files();
                c.act(Act::Reject(files), env);
            }
            "KEEPPLANNING" => {
                let Some((i, QuestionKind::Plan)) = c.open_question() else { return false };
                c.keep_planning(i, arg);
            }
            "BUILD" => {
                let Some((i, QuestionKind::Plan)) = c.open_question() else { return false };
                c.build_pick = Some(ApprovalMode::from_key(arg));
                c.build(i);
            }
            _ => unreachable!("{step}"),
        }
        true
    }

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
    fn a_write_already_made_shows_its_text_as_added() {
        let dir = std::env::temp_dir().join(format!("lp-written-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.txt");
        std::fs::write(&f, "one\ntwo\n").unwrap();
        let d = diff_for("write", &json!({"file_path": f.to_string_lossy(), "content": "one\ntwo\n"}), None).unwrap();
        assert_eq!((d.added, d.removed), (2, 0));
        let d = diff_for("write", &json!({"file_path": f.to_string_lossy(), "content": "one\n2\n"}), None).unwrap();
        assert_eq!((d.added, d.removed), (1, 1));
        let _ = std::fs::remove_dir_all(dir);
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

    /// Engines that take commands and do nothing.
    pub(super) fn idle_starter() -> Starter {
        Box::new(|| Box::new(Recorder(Default::default())))
    }

    fn screen() -> CodeState {
        CodeState::new(Repaint::default(), idle_starter(), vec![], &BTreeMap::new(), &BTreeMap::new())
    }

    fn step(name: &str, input: Value, state: StepState) -> Item {
        let mut s = Step::new(format!("c-{name}"), name.into());
        s.input = input;
        s.state = state;
        Item::Step(Box::new(s))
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

    /// The agent's command `id` runs, and does `work`.
    fn command(c: &mut CodeState, id: &str, work: impl FnOnce()) {
        let sid = c.session.clone().unwrap();
        c.on_event(Ev::ToolCall { session_id: sid.clone(), call_id: id.into(), name: "bash".into(), input: json!({"command": "make"}) });
        c.on_event(Ev::ToolExec { session_id: sid.clone(), call_id: id.into(), name: "bash".into() });
        work();
        c.on_event(Ev::ToolDone { session_id: sid, call_id: id.into(), name: "bash".into(), output: String::new(), error: None });
    }

    /// The agent writes `file` with its own tool.
    fn agent_writes(c: &mut CodeState, id: &str, file: &Path, text: &str) {
        let sid = c.session.clone().unwrap();
        c.on_event(Ev::ToolCall { session_id: sid.clone(), call_id: id.into(), name: "write".into(), input: json!({"file_path": file, "content": text}) });
        c.on_event(Ev::ToolExec { session_id: sid.clone(), call_id: id.into(), name: "write".into() });
        std::fs::write(file, text).unwrap();
        c.on_event(Ev::ToolDone { session_id: sid, call_id: id.into(), name: "write".into(), output: String::new(), error: None });
    }

    #[test]
    fn review_marks_files_changed_while_the_terminal_was_used() {
        let dir = project_dir("review-terminal");
        let path = |f: &str| Path::new(&dir).join(f);
        std::fs::create_dir_all(path("src")).unwrap();
        for f in ["src/a.rs", "notes.txt", "denied.rs"] {
            std::fs::write(path(f), "a\n").unwrap();
        }
        let env = test_env();
        let (mut c, _log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        let yours = |c: &CodeState| c.review.rows.iter().filter(|r| r.yours).map(|r| r.change.path.clone()).collect::<Vec<_>>();
        let task = |c: &mut CodeState, during: &dyn Fn(&mut CodeState)| {
            c.input = "work".into();
            c.send(&env);
            settle(c);
            during(c);
            c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
            c.pump(&env);
            settle(c);
        };

        // a task that changes nothing has nothing to show; one that does is shown once
        task(&mut c, &|_| {});
        assert_eq!(c.review_ends, 0);
        // a task without the terminal: nothing is marked
        task(&mut c, &|c| {
            agent_writes(c, "w1", &path("src/a.rs"), "b\n");
            command(c, "b1", || std::fs::write(path("made.txt"), "b\n").unwrap());
        });
        assert_eq!((c.review.rows.len(), c.review_ends), (2, 1));
        c.queue_job(Job::List);
        settle(&mut c);
        assert_eq!(c.review_ends, 1);
        assert!(yours(&c).is_empty(), "{:?}", yours(&c));
        assert_eq!(c.review.banner(), "");

        // Enter in the terminal during the next one: the files the agent's edits didn't name are
        // marked (a denied edit isn't the agent's change), but not those of the task before
        task(&mut c, &|c| {
            agent_writes(c, "w2", &path("src/a.rs"), "c\n");
            command(c, "b2", || {
                std::fs::write(path("notes.txt"), "b\n").unwrap();
                std::fs::write(path("denied.rs"), "b\n").unwrap();
            });
            // (Enter in the terminal)
            c.term.activity += 1;
        });
        assert_eq!(yours(&c), ["denied.rs", "notes.txt"]);
        assert!(c.review.banner().contains("TERMINAL"));
        assert_eq!(c.reject_all_files(), ["made.txt", "src/a.rs"]);
        // rejecting one of them asks first
        c.act(Act::RejectAsk("notes.txt".into()), &env);
        assert_eq!(c.review.confirm_reject.as_deref(), Some("notes.txt"));
        assert!(c.review.question().unwrap().contains("terminal"));
        assert!(c.review.jobs.is_empty(), "nothing is rejected before the yes");

        // the marks outlive the app: they're there when the project opens again
        let mut c = CodeState::new(Repaint::default(), idle_starter(), vec![dir.clone()], &BTreeMap::new(), &BTreeMap::new());
        c.open_project(dir.clone());
        settle(&mut c);
        assert_eq!(yours(&c), ["denied.rs", "notes.txt"]);
        assert_eq!(c.review_ends, 0, "files that waited since an earlier start open nothing");
        c.job_done(Job::List, JobDone { result: Ok(()), done: vec![], changed: vec![], kept: None, rows: vec![] });
        assert_eq!(c.review.confirm_reject, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The user edits in their own editor while the agent works: nothing of the agent's ran that
    /// could have written those files, so Reject all leaves them.
    #[test]
    fn what_the_user_edits_beside_the_agent_isnt_the_agents() {
        let dir = project_dir("review-beside");
        let path = |f: &str| Path::new(&dir).join(f);
        std::fs::write(path("a.txt"), "a\n").unwrap();
        std::fs::write(path("notes.txt"), "notes\n").unwrap();
        let env = test_env();
        let (mut c, _log) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        c.input = "work".into();
        c.send(&env);
        settle(&mut c);
        agent_writes(&mut c, "w1", &path("a.txt"), "the agent's\n");
        std::fs::write(path("notes.txt"), "an hour of the user's\n").unwrap();
        std::fs::write(path("mine.txt"), "the user's\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        assert_eq!(c.review.rows.len(), 3);
        assert_eq!(c.reject_all_files(), ["a.txt"]);
        c.act(Act::Reject(c.reject_all_files()), &env);
        settle(&mut c);
        assert_eq!(std::fs::read_to_string(path("a.txt")).unwrap(), "a\n");
        assert_eq!(std::fs::read_to_string(path("notes.txt")).unwrap(), "an hour of the user's\n");
        assert!(path("mine.txt").exists());
        assert!(c.review.banner().contains("YOURS?"), "{}", c.review.banner());
        let _ = std::fs::remove_dir_all(dir);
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
        c.on_event(Ev::PermissionRequest { session_id: sid(), request_id: "r".into(), tool_name: "bash".into(), description: "Run ls".into(), call_id: None, input: None, reason: None, helper: None });
        assert_eq!(c.waiting(), Some(2));
        // events for another session are ignored
        c.on_event(Ev::TextDelta { session_id: "other".into(), text: "x".into(), message_id: None });
        assert_eq!(c.items.len(), 3);
        c.answer(2, PermissionDecision::Allow);
        assert_eq!(c.waiting(), None);
        c.on_event(Ev::ToolExec { session_id: sid(), call_id: "c1".into(), name: "bash".into() });
        c.on_event(Ev::ToolDone { session_id: sid(), call_id: "c1".into(), name: "bash".into(), output: "a\nb\n".into(), error: None });
        let Item::Step(s) = &c.items[2] else { panic!() };
        assert_eq!((s.state, s.output.as_str(), s.input["command"].as_str()), (StepState::Done, "a\nb\n", Some("ls")));
        let Item::Text { text, .. } = &c.items[1] else { panic!() };
        assert_eq!(text, "Hello");
        c.on_event(Ev::TurnDone { session_id: sid(), success: Some(true), stop_reason: None });
        assert!(!c.running);
        assert!(matches!(c.items.last(), Some(Item::End { ok: true, steps: 1, .. })));
    }

    /// A session read back says who wrote what: the message heads the turn with that model's name, a
    /// change within a turn has a row, and what nobody can say has no name.
    #[test]
    fn a_session_read_back_keeps_its_models_names() {
        let (mut c, _log) = recorded();
        let by = |m: HistoryMessage, name: &str| HistoryMessage { model: Some((name.into(), None)), ..m };
        c.rebuild(vec![
            msg("user", "a"),
            by(msg("assistant", "one"), "Muse Glimmer"),
            msg("user", "b"),
            by(msg("assistant", "two"), "Qwen4"),
            by(msg("assistant", "three"), "Muse Glimmer"),
            msg("user", "c"),
            msg("assistant", "four"),
        ]);
        let heads: Vec<Option<&str>> = c.items.iter().filter_map(|it| if let Item::User { by, .. } = it { Some(by.as_deref()) } else { None }).collect();
        assert_eq!(heads, [Some("Muse Glimmer"), Some("Qwen4"), None]);
        let rows: Vec<&str> = c.items.iter().filter_map(|it| if let Item::Model { name, .. } = it { Some(name.as_str()) } else { None }).collect();
        assert_eq!(rows, ["Muse Glimmer"]);
    }

    #[test]
    fn compact_refusals_are_said_plainly() {
        assert_eq!(compact_refusal("Cannot compact: Nothing to compact yet.").as_deref(), Some("Nothing to compact yet."));
        assert_eq!(compact_refusal("Cannot compact: DeepSeek Harness refused.").as_deref(), Some("DeepSeek Harness refused."));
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

    pub(crate) fn recorded() -> (CodeState, std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>) {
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

    /// The engine gets the project's servers as it's opened, before anything is sent, and again when
    /// the MCP page changes something; a server that doesn't start is named once, however often it's told.
    #[test]
    fn the_engine_hears_of_the_servers_at_once() {
        let (mut c, log) = recorded();
        c.servers_changed();
        c.open_project("/tmp/lp-servers".into());
        c.servers_changed();
        let set = |v: &[Cmd]| v.iter().filter(|x| matches!(x, Cmd::SetServers { working_dir } if working_dir == "/tmp/lp-servers")).count();
        assert_eq!(set(&sent(&log, 3)), 2, "{:?}", log.lock().unwrap());
        c.session = Some("s".into());
        let ready = |failed: &[&str]| Ev::McpReady { session_id: "s".into(), tool_count: 0, failed_servers: failed.iter().map(|s| s.to_string()).collect() };
        for ev in [ready(&["a"]), ready(&["a"]), ready(&[]), ready(&["a", "b"])] {
            c.on_event(ev);
        }
        assert_eq!(c.items.iter().filter(|i| matches!(i, Item::Note { .. })).count(), 2);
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
        // the engine's own stream may lag or differ: the gate's copy wins
        let input = serde_json::json!({"file_path": "a.txt", "edits": [{"old_string": "two", "new_string": "2"}], "intent": "Use digits"});
        c.on_event(Ev::PermissionRequest { session_id: "s".into(), request_id: "gate-1".into(), tool_name: "edit".into(), description: "Use digits".into(), call_id: Some("c1".into()), input: Some(input), reason: None, helper: None });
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
    fn a_late_tool_exec_leaves_the_card_up() {
        let mut c = screen();
        c.session = Some("s".into());
        c.running = true;
        c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: "c1".into(), name: "bash".into() });
        c.on_event(Ev::PermissionRequest { session_id: "s".into(), request_id: "gate-1".into(), tool_name: "bash".into(), description: String::new(), call_id: Some("c1".into()), input: Some(serde_json::json!({"command": "ls"})), reason: None, helper: None });
        c.on_event(Ev::ToolExec { session_id: "s".into(), call_id: "c1".into(), name: "bash".into() });
        assert_eq!(c.waiting(), Some(0));
        let Item::Step(s) = &c.items[0] else { panic!() };
        assert_eq!(s.state, StepState::Waiting);
    }

    #[test]
    fn cards_answer_for_their_own_step() {
        let (mut c, log) = recorded();
        c.session = Some("s".into());
        c.running = true;
        for (id, cmd) in [("c1", "ls"), ("c2", "pwd")] {
            c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: id.into(), name: "bash".into() });
            let input = serde_json::json!({ "command": cmd });
            c.on_event(Ev::PermissionRequest { session_id: "s".into(), request_id: format!("r-{id}"), tool_name: "bash".into(), description: String::new(), call_id: Some(id.into()), input: Some(input), reason: None, helper: None });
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
    }

    #[test]
    fn think_is_applied_before_the_next_message() {
        let (mut c, log) = recorded();
        let env = Env {
            status: Status::Ready,
            n_ctx: 262_144,
            model_name: "m".into(),
            model_id: "qwen4-unbound".into(),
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
        // unchanged: nothing more to say
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.input = "again".into();
        c.send(&env);
        let got = sent(&log, 6);
        assert_eq!(got[4], Cmd::GetHistory { session_id: "s".into() });
        assert_eq!(got[5], Cmd::SendMessage { session_id: "s".into(), content: "again".into(), images: vec![] });
        // a remote profile works whatever the local server does
        assert!(c.model_ok(&Env { remote: true, status: Status::Stopped, ..env }));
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
    fn each_think_level_reaches_the_engine() {
        let (mut c, log) = recorded();
        let env = test_env();
        // the reasoning efforts sent from the last message up to the one that says `text`
        let efforts_before = |text: &str| -> Vec<String> { efforts_sent(&log, text).into_iter().map(|(_, e)| e).collect() };
        let say = |c: &mut CodeState, think: Effort, text: &str| {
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
        // the engine's report of the level the session has changes nothing
        c.on_event(Ev::ModelInfo { session_id: "s".into(), provider: None, model: None, reasoning_effort: Some("high".into()) });
        say(&mut c, Effort::High, "same");
        assert!(efforts_before("same").is_empty());
        // a session moved to another level from elsewhere is brought back to this one
        c.on_event(Ev::ModelInfo { session_id: "s".into(), provider: None, model: None, reasoning_effort: Some("low".into()) });
        say(&mut c, Effort::High, "moved");
        assert_eq!(efforts_before("moved"), ["high"]);
        // a new session that comes back at another level (here Low): the level still goes before the first message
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
        // a report from before it was told is no reason not to tell it
        let (mut c, log) = recorded();
        let env = Env { think: Effort::Max, ..test_env() };
        let dir = project_dir("resume-think");
        let info = |id: &str| SessionInfo { session_id: id.into(), title: None, working_dir: Some(dir.clone()), status: "idle".into(), updated_at_ms: None };
        let report = |c: &mut CodeState, sid: &str, effort: &str| {
            c.on_event(Ev::ModelInfo { session_id: sid.into(), provider: None, model: None, reasoning_effort: Some(effort.into()) });
        };
        let say = |c: &mut CodeState, sid: &str, text: &str| {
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

    fn steps(c: &CodeState) -> Vec<&Step> {
        c.items.iter().filter_map(|it| if let Item::Step(s) = it { Some(s.as_ref()) } else { None }).collect()
    }

    #[test]
    fn a_resumed_session_shows_its_size_and_unfinished_calls() {
        let (mut c, log) = recorded();
        c.sessions = vec![SessionInfo { session_id: "s".into(), title: None, working_dir: None, status: "idle".into(), updated_at_ms: None }];
        c.resume("s".into());
        // asked a moment after the attach, once
        for _ in 0..2 {
            c.ctx_query.as_mut().unwrap().at = Instant::now();
            c.poll_ctx_query();
        }
        assert_eq!(sent(&log, 4)[3..], [Cmd::RuntimeCommand { session_id: "s".into(), command: "context".into(), args: vec![] }]);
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
    fn calls_that_wont_finish_end_when_the_agent_stops() {
        let mut c = screen();
        c.session = Some("s".into());
        c.running = true;
        for id in ["c1", "c2"] {
            c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: id.into(), name: "bash".into() });
        }
        c.on_event(Ev::ToolExec { session_id: "s".into(), call_id: "c1".into(), name: "bash".into() });
        c.step_mut("c2").expect("the second call").state = StepState::Waiting;
        c.on_event(Ev::EngineDown { reason: DownReason::Exited, message: "DeepSeek Harness stopped.".into() });
        let st = steps(&c);
        assert_eq!(st.iter().map(|s| s.state).collect::<Vec<_>>(), [StepState::Stopped, StepState::Denied], "the running one was cut short, the waiting one never ran");
        assert!(!c.running);
        assert_eq!(c.down.as_ref().map(|d| d.0), Some(DownReason::Exited));
    }

    /// The screen was left (no engine) with a server running, and Stop all ended it: back on the
    /// screen, its step says how it ended, before the session is read again.
    #[test]
    fn a_command_that_ends_while_the_screen_is_away_is_said_to_have_ended() {
        use crate::dsh::procs::{Kind, Row, Status as RowStatus};
        let (mut c, _log) = recorded();
        let running = |n: u32| agent::Background { row_id: format!("job:s:bash-{n}"), status: "running".into(), exit_code: None, ran_ms: None, text: "in background".into() };
        for n in 1..=2 {
            let mut s = Step::new(format!("c{n}"), "bash".into());
            (s.state, s.background) = (StepState::Done, Some(running(n)));
            c.items.push(Item::Step(Box::new(s)));
        }
        let row = |n: u32, status, ended_ms| Row { id: format!("job:s:bash-{n}"), kind: Kind::Background, label: String::new(), project: String::new(), status, started_ms: 1_000, ended_ms, ports: vec![] };
        let said = |c: &CodeState| c.items.iter().filter_map(|it| if let Item::Step(s) = it { s.background.as_ref().map(|b| b.text.clone()) } else { None }).collect::<Vec<_>>();
        let marks = c.items.marks().to_vec();
        c.commands_ended(&[row(1, RowStatus::Running, 0), row(2, RowStatus::Stopping, 0)], true);
        c.commands_ended(&[], true);
        assert_eq!(c.items.marks(), marks, "nothing ended (one not listed yet may still run)");
        c.commands_ended(&[row(1, RowStatus::Stopped, 13_000), row(2, RowStatus::Running, 0)], true);
        assert_eq!(said(&c), ["stopped after 12s", "in background"]);
        // dsh went, and the row with it (cleared from the list)
        c.commands_ended(&[], false);
        assert_eq!(said(&c), ["stopped after 12s", agent::ENDED_WITH_AGENT]);
    }

    /// A command the agent left in the background ends when the agent stops: its step no longer
    /// says "in background", whether a turn was running or not; one that already ended keeps its
    /// line.
    #[test]
    fn background_commands_end_when_the_agent_stops() {
        let mut c = screen();
        c.session = Some("s".into());
        for id in ["c1", "c2"] {
            c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: id.into(), name: "bash".into() });
            c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: id.into(), name: "bash".into(), output: String::new(), error: None });
        }
        let running = agent::Background { row_id: "job:s:bash-1".into(), status: "running".into(), exit_code: None, ran_ms: None, text: "in background".into() };
        let exited = agent::Background { row_id: "job:s:bash-2".into(), status: "exited".into(), exit_code: Some(3), ran_ms: Some(4000), text: "exited with code 3 after 4s".into() };
        c.on_event(Ev::ToolBackground { session_id: "s".into(), call_id: "c1".into(), background: running });
        c.on_event(Ev::ToolBackground { session_id: "s".into(), call_id: "c2".into(), background: exited.clone() });
        assert!(steps(&c)[0].background.as_ref().is_some_and(|b| b.running()));
        c.on_event(Ev::EngineDown { reason: DownReason::Exited, message: "DeepSeek Harness stopped.".into() });
        let st = steps(&c);
        let bg = st[0].background.as_ref().unwrap();
        assert_eq!((bg.status.as_str(), bg.text.as_str(), bg.row_id.as_str()), ("stopped", agent::ENDED_WITH_AGENT, "job:s:bash-1"));
        assert_eq!(st[1].background.as_ref(), Some(&exited));
    }

    /// Try again puts the session shown back on, as the one row it was in the list: the new
    /// engine's list and its Attached name it once, with its title.
    #[test]
    fn try_again_reopens_the_same_session() {
        let mut c = CodeState::new(Repaint::default(), idle_starter(), vec![], &BTreeMap::new(), &BTreeMap::new());
        let info = |title: Option<&str>| SessionInfo { session_id: "s".into(), title: title.map(str::to_string), working_dir: Some("/p".into()), status: "idle".into(), updated_at_ms: Some(1) };
        c.on_event(Ev::Sessions { sessions: vec![info(Some("A scripted test"))] });
        c.session = Some("s".into());
        c.on_event(Ev::EngineDown { reason: DownReason::Exited, message: "DeepSeek Harness stopped.".into() });
        c.restart_engine();
        assert_eq!(c.reattach.as_deref(), Some("s"));
        c.on_event(Ev::HelloOk { server: "dsh".into() });
        assert_eq!(c.session.as_deref(), Some("s"), "the same session, not a new one");
        // a dsh that died before it saved the title lists the session without one…
        c.on_event(Ev::Sessions { sessions: vec![info(None)] });
        // …and the session, once open, with it
        c.on_event(Ev::Attached { session: info(Some("A scripted test")) });
        assert_eq!(c.sessions.len(), 1, "{:?}", c.sessions);
        assert_eq!(c.sessions[0].title.as_deref(), Some("A scripted test"));
        assert_eq!(c.session.as_deref(), Some("s"));
    }

    #[test]
    fn a_stand_in_result_shows_as_not_finished() {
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
        c.items.push(Item::User { text: "go".into(), pics: vec![], steer: false, queued: false, by: None });
        let done = |c: &mut CodeState, id: &str, error: Option<&str>| {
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
    fn compaction_is_followed_until_the_history_says_so() {
        let (mut c, log) = recorded();
        c.session = Some("s".into());
        c.ctx_used = Some(20_583);
        c.compact();
        assert!(c.compacting);
        let accepted = "Compacted the conversation.";
        c.on_event(Ev::Compacted { session_id: "s".into(), message: accepted.into() });
        assert!(c.compacting && c.compaction.is_some());
        // not done yet: the history has no note about it
        c.compaction.as_mut().unwrap().next = Instant::now();
        c.poll_compaction();
        assert_eq!(sent(&log, 2)[1], Cmd::GetHistory { session_id: "s".into() });
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("user", "a")] });
        assert!(c.compacting, "still compacting");
        // done: the note appears
        c.hist.push_back(Hist::Compaction);
        let note = "Earlier conversation compacted (at event 7): the messages before this were summarized for the model.";
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("system", note), msg("user", "a")] });
        assert!(!c.compacting && c.compaction.is_none());
        assert!(c.ctx_stale, "the meter waits for the next reply");
        assert!(matches!(c.items.last(), Some(Item::Note { text, .. }) if text.starts_with("Compacted")));
        c.on_event(Ev::TokenUsage { session_id: "s".into(), input: 0, output: 9, prompt_tokens: Some(5_942), cache_read_input: None, effective_budget: None });
        assert!(!c.ctx_stale);
        assert!(c.summing.is_none());
        // Stop ends one, and it's said as that
        c.compact();
        assert!(c.summing.is_some());
        c.cancel();
        c.cancel();
        assert_eq!(sent(&log, 9).iter().filter(|x| matches!(x, Cmd::Cancel { .. })).count(), 1);
        assert!(c.stopping && c.compacting, "until the engine says it has");
        c.on_event(Ev::Compacted { session_id: "s".into(), message: "Cannot compact: Compaction cancelled.".into() });
        assert!(!c.compacting && !c.stopping && c.summing.is_none());
        assert!(matches!(c.items.last(), Some(Item::Note { text, .. }) if text.starts_with("Compacting stopped")));
        // one by itself, in a task: shown until it's done, and what's sent still steers
        c.running = true;
        c.on_event(Ev::SessionStatus { session_id: "s".into(), status: "summarizing".into() });
        assert!(c.summing.is_some() && !c.compacting);
        c.on_event(Ev::SessionStatus { session_id: "s".into(), status: "summarized".into() });
        assert!(c.summing.is_none());
        c.running = false;
        // refused: said plainly, nothing left waiting
        c.compact();
        c.on_event(Ev::Compacted { session_id: "s".into(), message: "Cannot compact: Nothing to compact yet.".into() });
        assert!(!c.compacting && c.compaction.is_none());
    }

    #[test]
    fn compaction_during_a_task_is_mentioned_once() {
        let mut c = screen();
        c.session = Some("s".into());
        c.hist.push_back(Hist::Glance);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("user", "a")] });
        assert!(c.items.is_empty());
        let note = "Earlier conversation compacted (at event 4): the messages before this were summarized for the model.";
        for _ in 0..2 {
            c.hist.push_back(Hist::Glance);
            c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("system", note), msg("user", "a")] });
        }
        let notes = c.items.iter().filter(|it| matches!(it, Item::Note { text, .. } if text.contains("compacted"))).count();
        assert_eq!(notes, 1);
        // after a turn: above its footer
        c.items = vec![Item::User { text: "go".into(), pics: vec![], steer: false, queued: false, by: None }, Item::End { secs: 1.0, ok: true, steps: 1 }].into();
        c.hist.push_back(Hist::Glance);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("system", &note.replace('4', "9")), msg("user", "a")] });
        assert!(matches!(&c.items[1], Item::Note { .. }) && matches!(&c.items[2], Item::End { .. }));
        // a resumed session says it where the note is
        c.hist.push_back(Hist::Rebuild);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![msg("system", note), msg("user", "a"), msg("system", "📝 Todo reminder: asked the agent to start a plan")] });
        assert!(matches!(&c.items[0], Item::Note { text, .. } if text == "Older messages were compacted to make room."));
        assert_eq!(c.items.len(), 2, "other system rows aren't shown");
        assert_eq!(compaction_note("📝 Todo reminder"), None);
    }

    #[test]
    fn always_allow_is_offered_only_for_edits_and_commands() {
        let (mut c, log) = recorded();
        c.session = Some("s".into());
        c.running = true;
        c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: "w1".into(), name: "webfetch".into() });
        c.on_event(Ev::PermissionRequest { session_id: "s".into(), request_id: "r1".into(), tool_name: "webfetch".into(), description: String::new(), call_id: Some("w1".into()), input: Some(serde_json::json!({"url": "https://example.com"})), reason: None, helper: None });
        c.answer(0, PermissionDecision::AllowAlways);
        assert_eq!(c.waiting(), Some(0), "no rule for other tools: the card stays");
        c.answer(0, PermissionDecision::Allow);
        assert_eq!(sent(&log, 1)[0], Cmd::PermissionResponse { session_id: "s".into(), request_id: "r1".into(), decision: PermissionDecision::Allow });
        // the session's rules are listed; removing one goes to the engine
        let rule = AlwaysRule::Command { command: "cargo test".into() };
        c.on_event(Ev::AlwaysRules { session_id: "s".into(), rules: vec![AlwaysRule::Edits, rule.clone()] });
        assert_eq!(c.rules.len(), 2);
        c.act(Act::Revoke(rule.clone()), &test_env());
        assert_eq!(sent(&log, 2)[1], Cmd::RevokeRule { session_id: "s".into(), rule });
        // other sessions' rules aren't shown; leaving the session clears them
        c.on_event(Ev::AlwaysRules { session_id: "other".into(), rules: vec![] });
        assert_eq!(c.rules.len(), 2);
        c.leave_session();
        assert!(c.rules.is_empty());
    }

    /// Runs the screen's store jobs until none is left (at most 10 s).
    fn settle(c: &mut CodeState) {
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
        let cmds = sent(&log, 4);
        assert!(cmds.contains(&Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Ask }), "a resumed session is told its mode: {cmds:?}");
        assert_eq!(cmds.last(), Some(&Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Turbo }));
        let saved = c.take_out().into_iter().find_map(|o| if let Out::Modes(m) = o { Some(m) } else { None }).expect("saved");
        assert_eq!(saved, BTreeMap::from([(a.clone(), "turbo".to_string())]));
        // another project has its own (Ask), and the first keeps Turbo
        c.open_project(b.clone());
        assert_eq!(c.mode(), ApprovalMode::Ask);
        let c2 = CodeState::new(Repaint::default(), idle_starter(), vec![a.clone(), b.clone()], &BTreeMap::from([(a.clone(), "turbo".into()), (b.clone(), "yolo".into())]), &BTreeMap::new());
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
            helper: None,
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
        let cmds = sent(&log, 6);
        let at = |want: &dyn Fn(&Cmd) -> bool| cmds.iter().position(want).unwrap_or_else(|| panic!("{cmds:?}"));
        let mode_at = at(&|c| *c == Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Review });
        let send_at = at(&|c| matches!(c, Cmd::SendMessage { content, .. } if content == "change things"));
        assert!(mode_at < send_at);
        // the agent's work
        command(&mut c, "b1", || {
            std::fs::write(path("a.txt"), "two\n").unwrap();
            std::fs::remove_file(path("b.txt")).unwrap();
            std::fs::write(path("c.txt"), "new\n").unwrap();
        });
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        let rows: Vec<(&str, review::ChangeKind)> = c.review.rows.iter().map(|r| (r.change.path.as_str(), r.change.kind)).collect();
        assert_eq!(rows, vec![("a.txt", review::ChangeKind::Modified), ("b.txt", review::ChangeKind::Deleted), ("c.txt", review::ChangeKind::Added)]);
        assert_eq!(c.review.rows[0].diff.as_ref().map(|d| (d.added, d.removed)), Some((1, 1)));
        // accept one, reject the others
        assert!(test_step(&mut c, "ACCEPT:a.txt", &env));
        settle(&mut c);
        assert!(test_step(&mut c, "REJECTALL", &env));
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

    /// Chat and back to Code: the engine went and came again, and the transcript is as it was left, with
    /// what's open, the thoughts and the context's size. What the history has new is shown.
    #[test]
    fn coming_back_to_the_screen_keeps_the_transcript() {
        let (mut c, _) = recorded();
        let parked = |c: &mut CodeState| {
            c.reattach = c.session.take();
            c.parked = true;
            c.on_event(Ev::HelloOk { server: "x".into() });
        };
        let history = |more: &[&str]| {
            let mut h = vec![msg("user", "look it up"), tool_msg("w", "web_search", json!({"query": "q"}), "found"), msg("assistant", "Here it is.")];
            h.extend(more.iter().map(|m| msg("assistant", m)));
            Ev::History { session_id: "s".into(), messages: h }
        };
        c.session = Some("s".into());
        c.items.push(Item::User { text: "look it up".into(), pics: vec![], steer: false, queued: false, by: None });
        c.items.push(Item::Thinking { text: "hm".into(), secs: Some(2.0), live: false, t0: Instant::now(), open: false });
        let mut s = Step::new("w".into(), "web_search".into());
        (s.input, s.output, s.state, s.secs, s.open) = (json!({"query": "q"}), "found".into(), StepState::Done, Some(1.4), true);
        c.items.push(Item::Step(Box::new(s)));
        c.items.push(Item::Text { text: "Here it is.".into(), id: None });
        c.items.push(Item::End { secs: 3.0, ok: true, steps: 1 });
        (c.ctx_used, c.ctx_about) = (Some(9_000), true);
        let marks = c.items.marks().to_vec();
        parked(&mut c);
        assert_eq!((c.session.as_deref(), c.items.len()), (Some("s"), 5), "the rows stay on while it comes back");
        c.on_event(history(&[]));
        assert_eq!(c.items.marks(), marks, "nothing is made again");
        assert_eq!((c.ctx_used, c.ctx_about), (Some(9_000), true));
        // the history went on without the screen: it counts, and what was open stays open
        parked(&mut c);
        c.on_event(history(&["And more."]));
        assert!(matches!(c.items.last(), Some(Item::Text { text, .. }) if text == "And more."));
        assert!(steps(&c)[0].open && steps(&c)[0].secs == Some(1.4));
        // opening another session is a fresh start
        c.resume("t".into());
        assert!(c.items.is_empty() && !c.parked && !c.returning);
    }

    /// dsh's question goes onto the row of the call that asks it, also when it comes without the
    /// call's id; the plan sent back three times over is no loop.
    #[test]
    fn dshs_question_and_plan_keep_to_their_row() {
        let (mut c, _) = recorded();
        c.session = Some("s".into());
        c.running = true;
        let sid = || "s".to_string();
        let call = |c: &mut CodeState, id: &str, name: &str, input: Value| {
            c.on_event(Ev::ToolStart { session_id: sid(), call_id: id.into(), name: name.into() });
            c.on_event(Ev::ToolCall { session_id: sid(), call_id: id.into(), name: name.into(), input });
        };
        let ask = |c: &mut CodeState, id: &str, text: &str| c.on_event(Ev::Question { session_id: sid(), request_id: id.into(), call_id: None, kind: QuestionKind::Ask, text: text.into(), options: vec![] });
        call(&mut c, "a", "ask_user_question", json!({"questions": [{"id": "1", "question": "Which store?"}]}));
        call(&mut c, "b", "ask_user_question", json!({"questions": [{"id": "1", "question": "Which colour?"}]}));
        ask(&mut c, "q", "Which store?");
        assert_eq!((c.items.len(), c.open_question()), (2, Some((0, QuestionKind::Ask))));
        c.answer_question(0, "SQLite");
        c.on_event(Ev::ToolDone { session_id: sid(), call_id: "a".into(), name: "ask_user_question".into(), output: r#"{"answers":[{"id":"1","selected":["SQLite"]}]}"#.into(), error: None });
        assert!(matches!(&c.items[0], Item::Step(s) if s.state == StepState::Done && questions(s) == [("Which store?".to_string(), Some("SQLite".to_string()))]));
        for i in 0..4 {
            let id = format!("p{i}");
            call(&mut c, &id, "exit_plan_mode", json!({"plan": "Do it"}));
            c.on_event(Ev::ToolDone { session_id: sid(), call_id: id, name: "exit_plan_mode".into(), output: String::new(), error: Some("The user chose to keep planning; revise the plan and present it again.".into()) });
        }
        assert!(c.stuck.is_none() && !c.stopping && c.items.len() == 6);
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
        let cmds = sent(&log, 2);
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::SendMessage { .. })), "{cmds:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A call of dsh's that puts a question or a plan to the user, in session `s`, up to its card.
    fn panel_call(c: &mut CodeState, call: &str, kind: QuestionKind, input: Value) {
        let name = if kind == QuestionKind::Plan { PLAN_TOOL } else { ASK_TOOL }.to_string();
        let options: Vec<String> = input["options"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
        let text = input["question"].as_str().or(input["plan"].as_str()).unwrap().to_string();
        let input = match kind {
            QuestionKind::Plan => input,
            QuestionKind::Ask => json!({"questions": [{"id": "q", "question": text, "options": options.iter().map(|o| json!({"label": o})).collect::<Vec<_>>()}]}),
        };
        c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: call.into(), name: name.clone() });
        c.on_event(Ev::ToolInputDelta { session_id: "s".into(), call_id: call.into(), delta: input.to_string() });
        c.on_event(Ev::ToolExec { session_id: "s".into(), call_id: call.into(), name });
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
        let mut c = CodeState::new(Repaint::default(), idle_starter(), vec!["/p".into(), "/q".into()], &saved, &BTreeMap::new());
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
    fn messages_sent_in_plan_mode_are_the_users_words() {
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
        assert_eq!(cmds.last(), Some(&Cmd::SendMessage { session_id: "s".into(), content: "Add a flag".into(), images: vec![] }));
        assert!(matches!(c.items.last(), Some(Item::User { text, .. }) if text == "Add a flag"));
        // steering adds nothing
        c.input = "only src/".into();
        c.send(&env);
        assert_eq!(sent(&log, 4).last(), Some(&Cmd::SoftInterrupt { session_id: "s".into(), content: "only src/".into(), images: vec![], urgent: false }));
        // resumed, the user's words are shown alone
        c.rebuild(vec![msg("user", &format!("fix it{}", rejected_note(&["a.py".into()]))), msg("assistant", "ok")]);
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
        c.act(Act::Choose(0, 1), &env);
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
        c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: "c2".into(), name: String::new(), output: r#"{"answers":[{"id":"q","selected":[],"custom":"Keep the old API too"}]}"#.into(), error: None });
        let Item::Step(s) = &c.items[1] else { panic!() };
        assert_eq!((s.state, questions(s)), (StepState::Done, vec![("Anything else?".to_string(), Some("Keep the old API too".to_string()))]));
        // Stop closes an open question at once
        panel_call(&mut c, "c3", QuestionKind::Ask, json!({"question": "Sure?", "options": ["Yes"]}));
        c.cancel();
        assert_eq!(c.open_question(), None);
        let cmds = sent(&log, 3);
        assert_eq!(cmds.last(), Some(&Cmd::Cancel { session_id: "s".into() }));
        // closed (the turn ended): no card is left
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
        c.act(Act::BuildIn(ApprovalMode::Ask), &env);
        c.act(Act::Build(0), &env);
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
        c.act(Act::KeepPlanning(1), &env);
        assert_eq!(sent(&log, 6).last(), Some(&answer_cmd("c2", plan::keep(Some("Use a HashMap")))));
        assert!(c.input.is_empty() && c.mode() == ApprovalMode::Plan);
        let Item::Step(s) = &c.items[1] else { panic!() };
        assert_eq!(plan::feedback_in(told(s)), Some("Use a HashMap"));
        // with nothing typed, N sends it back to wait for the next message
        panel_call(&mut c, "c3", QuestionKind::Plan, json!({"plan": plan_text}));
        assert!(test_step(&mut c, "KEEPPLANNING:", &env));
        assert_eq!(sent(&log, 7).last(), Some(&answer_cmd("c3", plan::keep(None))));
    }

    /// Claude plans, the model here builds.
    fn two_models(c: &mut CodeState, status: Status) {
        use crate::code_models::{CodeModel, LocalServer};
        let m = |id: &str, to: Option<&str>| CodeModel { id: id.into(), name: id.into(), goes_to: to.map(str::to_string), levels: Effort::ALL.to_vec(), context: 100_000, ours: to.is_none(), glimmer: false, off: String::new() };
        c.models.list = vec![m("here", None), m("claude", Some("Anthropic"))];
        c.models.plan = Some("claude".into());
        c.models.build = Some("here".into());
        c.models.auto_start = true;
        c.models.local = Some(LocalServer { id: "here".into(), status, n_ctx: 32_768 });
        c.server = Some("dsh".into());
        c.session = Some("s".into());
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
    }

    fn starts(c: &mut CodeState) -> usize {
        c.take_out().iter().filter(|o| matches!(o, Out::StartModel)).count()
    }

    #[test]
    fn an_approved_plan_waits_for_the_model_that_builds() {
        let (mut c, log) = recorded();
        let env = test_env();
        two_models(&mut c, Status::Stopped);
        c.set_approval_mode(ApprovalMode::Turbo);
        c.toggle_plan();
        // the plan doesn't wait for the local server, which starts meanwhile
        assert_eq!(c.model_up_now(), Some(true));
        c.take_out();
        c.warm_up();
        assert_eq!(starts(&mut c), 1);
        c.models.auto_start = false;
        c.warm_up();
        assert_eq!(starts(&mut c), 0, "started though the user said not to");
        c.running = true;
        assert!(c.concerns_local(), "the model that will build isn't idle while the plan is made");
        panel_call(&mut c, "c1", QuestionKind::Plan, json!({"plan": "Do it"}));

        // unloaded while the card was open: Build starts it and waits; the gate stays in Plan and
        // the agent hears nothing
        let before = sent(&log, 3).len();
        c.act(Act::Build(0), &env);
        assert_eq!(starts(&mut c), 1);
        c.models.local.as_mut().unwrap().status = Status::Loading;
        c.pump_models();
        assert!(c.models.building.is_some() && c.concerns_local());
        // (the agent dying then leaves nothing waiting, so the model may be unloaded for idleness)
        let since = c.models.building;
        let mut dead = recorded().0;
        two_models(&mut dead, Status::Loading);
        (dead.running, dead.models.building) = (true, since);
        dead.on_event(Ev::EngineDown { reason: DownReason::Exited, message: String::new() });
        assert!(dead.models.building.is_none() && !dead.running);
        assert_eq!((c.mode(), c.open_question()), (ApprovalMode::Plan, Some((0, QuestionKind::Plan))));
        std::thread::sleep(Duration::from_millis(50));
        let told = sent(&log, 0)[before..].to_vec();
        assert!(!told.iter().any(|m| matches!(m, Cmd::AnswerQuestion { .. } | Cmd::SetApprovalMode { .. })), "{told:?}");
        // the same button takes the wait back
        c.act(Act::Build(0), &env);
        c.models.local.as_mut().unwrap().status = Status::Ready;
        c.pump_models();
        assert_eq!(c.mode(), ApprovalMode::Plan);
        c.models.local.as_mut().unwrap().status = Status::Loading;
        c.act(Act::Build(0), &env);
        c.models.local.as_mut().unwrap().status = Status::Ready;
        c.pump_models();
        assert_eq!((c.mode(), c.open_question()), (ApprovalMode::Turbo, None));
        let all = sent(&log, before + 3);
        let at = |want: &Cmd| all.iter().rposition(|m| m == want).unwrap_or_else(|| panic!("{all:?}"));
        assert!(at(&Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Turbo }) < at(&answer_cmd("c1", plan::approved(ApprovalMode::Turbo))));
        assert!(matches!(c.items.last(), Some(Item::Model { name, goes_to: None }) if name == "here"), "the transcript doesn't say who builds");
    }

    #[test]
    fn no_model_takes_the_place_of_the_one_picked() {
        let (mut c, _) = recorded();
        let env = test_env();
        two_models(&mut c, Status::Crashed);
        c.set_approval_mode(ApprovalMode::Plan);
        c.running = true;
        panel_call(&mut c, "c1", QuestionKind::Plan, json!({"plan": "Do it"}));
        // the local model doesn't start: the plan stays, and nobody else builds it
        c.act(Act::Build(0), &env);
        c.models.building = Some(Instant::now() - Duration::from_secs(6));
        c.pump_models();
        assert!(c.models.building.is_none() && c.mode() == ApprovalMode::Plan && c.open_question().is_some());
        assert!(c.take_out().iter().any(|o| matches!(o, Out::ToastErr(e) if e.contains("didn't start"))));
        // the mode can't go to a model that isn't there in the middle of a task
        c.set_approval_mode(ApprovalMode::Turbo);
        assert_eq!(c.mode(), ApprovalMode::Plan);
        // nor can the pick, for the part at work
        c.pick_model("plan", Some("here".into()));
        assert_eq!(c.models.plan.as_deref(), Some("claude"));
        // the model for Build can change at any time, and Plan keeps its own
        c.pick_model("build", Some("claude".into()));
        assert_eq!((c.models.plan.as_deref(), c.models.build.as_deref()), (Some("claude"), Some("claude")));
        c.act(Act::Build(0), &env);
        assert_ne!(c.mode(), ApprovalMode::Plan);
        // no key any more: Build says to pick another
        c.models.list[1].off = "no API key".into();
        assert_eq!(c.model_up_now(), Some(false));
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
        assert!(test_step(&mut c, "BUILD:review", &env));
        assert!(c.pending_build.is_some() && c.open_question().is_none());
        settle(&mut c);
        let cmds = sent(&log, 4);
        let at = |want: &dyn Fn(&Cmd) -> bool| cmds.iter().position(want).unwrap_or_else(|| panic!("{cmds:?}"));
        let mode_at = at(&|c| *c == Cmd::SetApprovalMode { session_id: "s".into(), mode: ApprovalMode::Review });
        let answer_at = at(&|c| *c == answer_cmd("c1", plan::approved(ApprovalMode::Review)));
        assert!(mode_at < answer_at);
        assert!(c.review.armed && c.mode() == ApprovalMode::Review && c.pending_build.is_none());
        // a snapshot that can't be taken puts the card back
        c.set_approval_mode(ApprovalMode::Plan);
        panel_call(&mut c, "c2", QuestionKind::Plan, json!({"plan": "Change a.txt again"}));
        c.review = Review { project: Some(format!("{dir}/gone")), ..Review::default() };
        assert!(test_step(&mut c, "BUILD:review", &env));
        settle(&mut c);
        assert_eq!(c.open_question(), Some((1, QuestionKind::Plan)));
        assert_eq!(c.mode(), ApprovalMode::Plan);
        assert!(c.take_out().iter().any(|o| matches!(o, Out::ToastErr(e) if e.contains("didn't start"))));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A command Plan mode's gate refused never ran: its row reads as refused, not as a command
    /// that exited, live and after the session is reopened; refused again and again, the loop
    /// guard still stops the turn.
    #[test]
    fn a_command_plan_mode_refused_reads_as_refused() {
        let why = "Blocked: LocalLM is in Plan mode, which is read-only, and this command isn't on its short list of commands that only read.";
        let mut c = screen();
        c.session = Some("s".into());
        c.running = true;
        let sid = || "s".to_string();
        c.on_event(Ev::ToolStart { session_id: sid(), call_id: "c1".into(), name: "bash".into() });
        c.on_event(Ev::ToolCall { session_id: sid(), call_id: "c1".into(), name: "bash".into(), input: serde_json::json!({"command": "touch x"}) });
        c.on_event(Ev::ToolDone { session_id: sid(), call_id: "c1".into(), name: "bash".into(), output: String::new(), error: Some(why.into()) });
        let Item::Step(s) = &c.items[0] else { panic!() };
        assert_eq!((s.state, s.decision, s.open), (StepState::Denied, None, false));
        assert!(s.refused_in_plan() && s.error.as_deref() == Some(why));
        // the loop guard still counts it
        for id in ["c2", "c3"] {
            c.on_event(Ev::ToolStart { session_id: sid(), call_id: id.into(), name: "bash".into() });
            c.on_event(Ev::ToolCall { session_id: sid(), call_id: id.into(), name: "bash".into(), input: serde_json::json!({"command": "touch x"}) });
            c.on_event(Ev::ToolDone { session_id: sid(), call_id: id.into(), name: "bash".into(), output: String::new(), error: Some(why.into()) });
        }
        assert!(c.stopping, "the loop guard didn't stop the turn");
        assert!(c.items.iter().any(|it| matches!(it, Item::Note { text, .. } if text.contains("stuck in a loop"))));
        // reopened: what dsh keeps for it is the refusal as an error (from before the rename too)
        for old in [why.to_string(), why.replace("LocalLM", "LLM Panel")] {
            let mut c = screen();
            c.rebuild(vec![msg("user", "plan it"), tool_msg("c1", "bash", serde_json::json!({"command": "touch x"}), &format!("Error: {old}")), tool_msg("c2", "bash", serde_json::json!({"command": "false"}), "Error: exit status 1")]);
            let Item::Step(s) = &c.items[1] else { panic!("{:?}", c.items.len()) };
            assert_eq!(s.state, StepState::Denied);
            assert!(s.refused_in_plan() && s.output.is_empty(), "{old}");
            // so do a command the user denied, and one stopped while its card was up
            for (said, decision) in [(USER_DENIED, Some(PermissionDecision::Deny)), ("The user stopped the task, so this tool call was not run.", None), ("The task was stopped, so this tool call was not run.", None)] {
                let mut c = screen();
                c.rebuild(vec![tool_msg("c1", "bash", serde_json::json!({"command": "touch x"}), &format!("Error: {said}"))]);
                let Item::Step(s) = &c.items[0] else { panic!() };
                assert!(s.state == StepState::Denied && s.decision == decision && !s.refused_in_plan(), "{said}");
            }
            // a command, a plan and a question the stop cut short
            for name in ["bash", "exit_plan_mode", "ask_user_question"] {
                let mut c = screen();
                c.rebuild(vec![tool_msg("c1", name, serde_json::json!({"command": "sleep 9"}), "Error: interrupted")]);
                let Item::Step(s) = &c.items[0] else { panic!() };
                assert!(s.state == StepState::Stopped && s.output.is_empty() && !s.unfinished, "{name}");
            }
            // a command that ran and failed is still a command that ran
            let Item::Step(s) = &c.items[2] else { panic!() };
            assert!(s.state == StepState::Done && !s.refused_in_plan());
        }
    }

    /// One file rejected, another accepted: the agent took the accepted one for gone too.
    #[test]
    fn the_rejected_note_speaks_of_those_files_only() {
        let note = rejected_note(&["a.py".into(), "b.py".into()]);
        assert!(note.contains("a.py, b.py. Only those files: each is back as it was before you changed it, or gone if you created it."), "{note}");
        assert!(note.contains("none of your other changes"), "{note}");
        // sessions from before keep their notes: other words, and LLM Panel's name
        let old = "a.py, b.py. Those files are back as they were before you changed them, and files you created are gone.]";
        for note in [note, format!("{REJECTED_TAG}{old}"), format!("{OLD_REJECTED_TAG}{old}")] {
            let message = format!("fix it{note}");
            assert_eq!(split_rejected(&message), Some(("fix it", vec!["a.py".to_string(), "b.py".to_string()])), "{note}");
            assert_eq!(typed_part(&message), "fix it");
        }
        assert_eq!(split_rejected("fix it"), None);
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
        c.items.push(Item::User { text: "go".into(), pics: vec![], steer: false, queued: false, by: None });
        let call = |c: &mut CodeState, id: &str, name: &str, input: Value, error: Option<&str>| {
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
        // searches made at once that fail alike are one try, not a loop
        c.stopping = false;
        c.stuck = None;
        let start = |c: &mut CodeState, id: &str| {
            c.on_event(Ev::ToolStart { session_id: "s".into(), call_id: id.into(), name: "web_search".into() });
            c.on_event(Ev::ToolCall { session_id: "s".into(), call_id: id.into(), name: "web_search".into(), input: json!({"queries": ["a", "b  c"]}) });
            c.on_event(Ev::ToolExec { session_id: "s".into(), call_id: id.into(), name: "web_search".into() });
        };
        let fail = |c: &mut CodeState, id: &str| c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: id.into(), name: "web_search".into(), output: String::new(), error: Some("down".into()) });
        for id in ["w1", "w2", "w3", "w4"] {
            start(&mut c, id);
        }
        let s = steps(&c).into_iter().find(|s| s.call_id == "w1").unwrap();
        assert!(s.kind() == Kind::Web && step_label(s, None).2 == "a · b c");
        for id in ["w1", "w2", "w3", "w4"] {
            fail(&mut c, id);
        }
        assert!(!c.stopping);
        // one after another is a loop, and leaves one row
        for id in ["w5", "w6"] {
            assert!(!c.stopping);
            start(&mut c, id);
            fail(&mut c, id);
        }
        assert!(c.stopping);
        assert_eq!(steps(&c).iter().filter(|s| s.kind() == Kind::Web).map(|s| s.call_id.as_str()).collect::<Vec<_>>(), ["w6"]);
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

    /// Pictures go with the message as the engine takes them (MIME type and base64), show above it, and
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
    /// and pictures back in the composer, without LocalLM's own notes.
    #[test]
    fn pictures_come_back_on_resume_and_rewind() {
        let (mut c, log) = recorded();
        c.project = Some("/tmp".into());
        c.session = Some("s".into());
        let png = png_b64(4, 4);
        let history = vec![
            with_images("See the attached picture.", vec![("image/png".into(), png.clone())]),
            msg("assistant", "A blue square."),
            with_images(&format!("Make it red{}", rejected_note(&["a.py".into()])), vec![("image/png".into(), png.clone()), ("image/png".into(), png.clone())]),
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

    /// A session's first message can't be taken back. Rewinding a session that holds one user message puts its words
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
        c.items.push(Item::User { text: "Fix the tset".into(), pics: vec![], steer: false, queued: false, by: None });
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
        // the next message, pictures and all, starts a new session; the engine never heard of a rewind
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

    /// If the engine refuses a rewind, the screen says so, and the message leaves the composer
    /// again: it's still in the session.
    #[test]
    fn a_refused_rewind_says_so_and_takes_the_message_back() {
        let (mut c, log) = recorded();
        c.project = Some("/p".into());
        c.session = Some("s".into());
        // an earlier rewind that can still be undone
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

    fn test_env() -> Env {
        Env {
            status: Status::Ready,
            n_ctx: 32_768,
            model_name: "m".into(),
            model_id: "qwen4-unbound".into(),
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
    fn a_stopped_command_reads_as_stopped() {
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
            c.on_event(Ev::ToolDone { session_id: sid(), call_id: id.into(), name: "bash".into(), output: String::new(), error: None });
        }
        let st = steps(&c);
        assert_eq!(st[0].state, StepState::Done, "a command that printed nothing");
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

    /// Stop while the engine makes the session for a first message: the same, and the session it makes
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

    /// A project and a session on `recorded`'s engine, with no list of models.
    fn at_work() -> (CodeState, std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>, Env) {
        let (mut c, log) = recorded();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.session = Some("s".into());
        c.models.auto_start = true;
        (c, log, test_env())
    }

    fn kept(s: Sent, word: &str) {
        assert!(matches!(&s, Sent::Kept(why) if why.contains(word)), "{s:?} without {word:?}");
    }

    /// Enter while the model is stopped: it starts, the words stay in the composer, and go once.
    #[test]
    fn a_message_waits_for_the_model_it_starts() {
        let (mut c, log, mut env) = at_work();
        env.status = Status::Stopped;
        c.typed("go".into());
        assert_eq!(c.submit(&env, None, false), Sent::Waits);
        assert_eq!((starts(&mut c), c.input.as_str()), (1, "go"));
        // (the status is from before the start for a moment)
        assert_eq!(c.submit(&env, None, false), Sent::Waits);
        env.status = Status::Loading;
        assert_eq!(c.submit(&env, None, false), Sent::Waits);
        assert_eq!((starts(&mut c), c.input.as_str(), c.running), (0, "go", false));
        env.status = Status::Ready;
        assert_eq!(c.submit(&env, None, false), Sent::Taken);
        assert!(c.input.is_empty() && c.waits.is_none() && c.running);
        sent_until(&log, a_message);
        assert_eq!(messages(&log), ["go"]);

        // it starts and dies: the words are kept, with the reason
        let (mut c, _log, mut env) = at_work();
        env.status = Status::Stopped;
        c.typed("go".into());
        c.submit(&env, None, false);
        env.status = Status::Loading;
        c.submit(&env, None, false);
        env.status = Status::Crashed;
        kept(c.submit(&env, None, false), "didn't start");
        assert!(c.input == "go" && c.waits.is_none());

        // unloaded for idleness this very moment, while it still reads as ready
        let (mut c, _log, mut env) = at_work();
        c.typed("go".into());
        assert_eq!(c.submit(&env, None, true), Sent::Waits);
        env.status = Status::Stopping;
        assert_eq!((c.submit(&env, None, false), starts(&mut c)), (Sent::Waits, 0));
        env.status = Status::Stopped;
        assert_eq!((c.submit(&env, None, false), starts(&mut c)), (Sent::Waits, 1));

        // the user doesn't let LocalLM start it
        c.models.auto_start = false;
        c.unsend();
        kept(c.submit(&env, None, false), "isn't running");
        assert_eq!((starts(&mut c), c.input.as_str()), (0, "go"));
    }

    #[test]
    fn a_message_waits_for_what_passes_and_an_edit_takes_it_back() {
        let (mut c, log, env) = at_work();
        c.compacting = true;
        c.typed("go".into());
        assert_eq!(c.submit(&env, None, false), Sent::Waits);
        assert_eq!(c.waits.as_ref().map(|w| w.why), Some("compact"));
        // the same words again (the window's echo) change nothing, an edit does
        c.typed("go".into());
        assert!(c.waits.is_some());
        c.typed("go on".into());
        assert!(c.waits.is_none());
        assert_eq!(c.submit(&env, None, false), Sent::Waits);
        c.compacting = false;
        assert_eq!(c.submit(&env, None, false), Sent::Taken);

        // the engine is still coming up, with the session to put back on
        let (mut c, log2, env) = at_work();
        (c.server, c.reattach) = (None, c.session.take());
        c.typed("go".into());
        assert_eq!(c.submit(&env, None, false), Sent::Waits);
        c.on_event(Ev::HelloOk { server: "recorder".into() });
        assert!(c.waits.is_some(), "coming back to the session dropped the message");
        assert_eq!(c.submit(&env, None, false), Sent::Waits);
        c.on_event(Ev::History { session_id: "s".into(), messages: vec![] });
        assert_eq!(c.submit(&env, None, false), Sent::Taken);
        sent_until(&log2, a_message);
        assert_eq!(messages(&log2), ["go"]);
        sent_until(&log, a_message);
        assert_eq!(messages(&log), ["go on"]);

        // another session: the message was for the one left, and its words stay
        let (mut c, _log, env) = at_work();
        c.compacting = true;
        c.typed("go".into());
        c.submit(&env, None, false);
        c.new_session();
        assert!(c.waits.is_none() && c.input == "go");
        // no project, an agent that stopped, a question that's gone, one that has just come
        c.down = Some((agent::DownReason::Exited, "gone".into()));
        kept(c.submit(&env, None, false), "isn't running");
        (c.down, c.project) = (None, None);
        kept(c.submit(&env, None, false), "project");
        kept(c.submit(&env, Some((0, QuestionKind::Ask)), false), "any more");
        assert_eq!(c.input, "go");
    }

    /// The agent never took it: the words come back, before what was typed since.
    #[test]
    fn a_message_the_agent_never_took_comes_back() {
        // refused by the engine (its sandbox, its model)
        let (mut c, _log, env) = at_work();
        c.pics = vec![Pic::new("image/png", png_b64(2, 2))];
        c.typed("go".into());
        assert_eq!(c.submit(&env, None, false), Sent::Taken);
        c.typed("typed since".into());
        let refused = || Ev::Error { code: agent::NOT_SENT.into(), message: "The message wasn't sent.".into() };
        c.on_event(refused());
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(false), stop_reason: None });
        assert_eq!((c.input.as_str(), c.pics.len(), c.running), ("go\ntyped since", 1, false));
        assert!(matches!(&c.items[..], [Item::Note { tone: Tone::Err, .. }]), "{}", c.items.len());

        // a steer refused: that one only, and the task goes on
        let (mut c, _log, env) = at_work();
        c.typed("go".into());
        c.submit(&env, None, false);
        c.on_event(Ev::MessageAccepted { session_id: "s".into() });
        for t in ["one", "two"] {
            c.typed(t.into());
            assert_eq!(c.submit(&env, None, false), Sent::Taken);
        }
        c.on_event(refused());
        assert_eq!((c.input.as_str(), c.running), ("two", true));
        // Stop: what wasn't read comes back too, once the engine has said so
        c.typed(String::new());
        c.cancel();
        assert!(c.input.is_empty() && c.stopping && c.running);
        c.on_event(unread(1, false, c.steered));
        assert_eq!((c.input.as_str(), c.stops), ("one", 0));
        c.typed("one".into());
        c.stopping = false;
        assert_eq!(c.submit(&env, None, false), Sent::Taken);
        c.typed("two".into());
        // the agent dies with the other one unread; the message it took stays in the transcript
        c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "gone".into() });
        assert_eq!((c.input.as_str(), c.running), ("one\ntwo", false));
        assert!(matches!(c.items.first(), Some(Item::User { text, .. }) if text == "go"));

        // it dies while it makes the session
        let (mut c, _log, env) = at_work();
        c.session = None;
        c.typed("first".into());
        assert_eq!(c.submit(&env, None, false), Sent::Taken);
        c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "gone".into() });
        assert!(c.input == "first" && c.queued_send.is_none() && c.items.is_empty());
    }

    fn unread(steers: usize, first: bool, seen: usize) -> Ev {
        Ev::Unread { session_id: "s".into(), steers, first, seen }
    }

    /// Stop gives back what the engine says the agent never read: not a message it read just then, nor one
    /// sent after Stop. The turn's own message comes back too, and its end leaves no row.
    #[test]
    fn stop_gives_back_what_was_not_read() {
        let users = |c: &CodeState| c.items.iter().filter_map(|i| if let Item::User { text, .. } = i { Some(text.clone()) } else { None }).collect::<Vec<_>>();
        let ends = |c: &CodeState| c.items.iter().filter(|i| matches!(i, Item::End { .. })).count();
        let done = || Ev::TurnDone { session_id: "s".into(), success: Some(false), stop_reason: Some(StopReason::Interrupted) };
        let start = |words: &[&str]| {
            let (mut c, log, env) = at_work();
            for t in words {
                c.typed((*t).into());
                assert_eq!(c.submit(&env, None, false), Sent::Taken);
            }
            c.on_event(Ev::MessageAccepted { session_id: "s".into() });
            (c, log, env)
        };
        // "one" was read as Stop came, "late" was sent after it; the turn's end comes first, or last
        for end_first in [false, true] {
            let (mut c, _log, env) = start(&["go", "one", "two"]);
            c.typed("a draft".into());
            c.cancel();
            let seen = c.steered;
            c.typed("late".into());
            c.submit(&env, None, false);
            c.typed("a draft".into());
            if end_first {
                c.on_event(done());
            }
            c.on_event(unread(1, false, seen));
            if !end_first {
                c.on_event(done());
            }
            assert_eq!((c.input.as_str(), users(&c), ends(&c)), ("two\na draft", vec!["go".to_string(), "one".into(), "late".into()], 1), "{end_first}");
            assert!(!c.items.iter().any(|i| matches!(i, Item::User { queued: true, .. })));
        }
        // not even the turn's own message was read
        let (mut c, _log, env) = start(&["go", "one"]);
        c.cancel();
        let seen = c.steered;
        c.typed("late".into());
        c.submit(&env, None, false);
        c.on_event(unread(1, true, seen));
        assert!(c.running && c.stopping, "until its turn has ended");
        c.on_event(done());
        assert_eq!((c.input.as_str(), users(&c), ends(&c), c.running), ("go\none", vec!["late".to_string()], 0, false));
        // the engine's loop guard stopped it before the screen's did
        let (mut c, _log, _env) = start(&["go", "one"]);
        c.on_event(unread(1, false, c.steered));
        c.cancel();
        c.on_event(unread(0, false, c.steered));
        assert_eq!((c.input.as_str(), users(&c), c.stops), ("one", vec!["go".to_string()], 0));
        // a reply came: the turn's message was read
        let (mut c, _log, _env) = start(&["go"]);
        c.on_event(Ev::TextDelta { session_id: "s".into(), text: "Hi".into(), message_id: None });
        assert!(c.taken.is_none());
    }

    /// The session is left with its agent at work: what it hadn't read comes to the composer, once. If the
    /// agent dies meanwhile too, and then the next one is told to drop it.
    #[test]
    fn what_a_left_session_had_not_read_comes_back() {
        for dies in [false, true] {
            let (mut c, log, env) = at_work();
            for t in ["go", "one"] {
                c.typed(t.into());
                c.submit(&env, None, false);
            }
            c.on_event(Ev::MessageAccepted { session_id: "s".into() });
            c.leave_session();
            assert!(c.input.is_empty() && c.items.is_empty());
            if dies {
                c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "gone".into() });
                c.on_event(Ev::Attached { session: SessionInfo { session_id: "s".into(), ..Default::default() } });
            } else {
                c.on_event(unread(1, false, c.steered));
                c.on_event(unread(1, false, c.steered));
            }
            assert_eq!((c.input.as_str(), c.items.len(), c.left.len()), ("one", 0, 0));
            // the next agent tells of it again as the session is opened: it's here already, and goes once
            if dies {
                c.session = Some("s".into());
                c.on_event(leftover(&[("m1", "one", 0)]));
                assert_eq!((c.input.as_str(), c.leftover.as_ref().map(|l| l.ids.clone())), ("one", Some(vec!["m1".to_string()])));
                (c.running, c.down, c.server) = (false, None, Some("recorder".into()));
                c.submit(&env, None, false);
            }
            let cmds = sent_until(&log, |l| !dies || l.iter().any(|c| matches!(c, Cmd::DropUnread { .. })));
            assert_eq!(dropped(&cmds), if dies { vec![vec!["m1".to_string()]] } else { vec![] });
        }
    }

    fn leftover(messages: &[(&str, &str, usize)]) -> Ev {
        let messages = messages.iter().map(|(id, text, pics)| agent::Unread { id: id.to_string(), text: text.to_string(), images: vec![("image/png".into(), "AA==".into()); *pics] }).collect();
        Ev::Leftover { session_id: "s".into(), messages }
    }

    fn dropped(cmds: &[Cmd]) -> Vec<Vec<String>> {
        cmds.iter().filter_map(|c| if let Cmd::DropUnread { ids, .. } = c { Some(ids.clone()) } else { None }).collect()
    }

    /// Messages no agent read, told as the session is opened: they stand before the draft, and the session
    /// forgets them only once they went another way.
    #[test]
    fn leftover_messages_are_the_sessions_until_they_go() {
        let open = || {
            let (mut c, log, env) = at_work();
            (c.running, c.input) = (false, "a draft".into());
            c.on_event(leftover(&[("m1", "one", 0), ("m2", "See the attached picture.", 1)]));
            assert_eq!((c.input.as_str(), c.pics.len()), ("one\na draft", 1));
            c.on_event(leftover(&[("m1", "one", 0), ("m2", "See the attached picture.", 1)]));
            assert_eq!((c.input.as_str(), c.pics.len()), ("one\na draft", 1), "told twice");
            c.hist.push_back(Hist::Rebuild);
            c.on_event(Ev::History { session_id: "s".into(), messages: vec![] });
            assert_eq!(c.items.iter().filter(|i| matches!(i, Item::Note { .. })).count(), 1);
            assert!(dropped(&log.lock().unwrap()).is_empty());
            (c, log, env)
        };
        let ids = vec![vec!["m1".to_string(), "m2".to_string()]];
        let gone = |log: &_| dropped(&sent_until(log, |l| !dropped(l).is_empty()));
        // left as they are: they stay the session's, and only the draft goes along
        let (mut c, log, _env) = open();
        c.leave_session();
        assert_eq!((c.input.as_str(), c.pics.len(), c.leftover.is_none()), ("a draft", 0, true));
        std::thread::sleep(Duration::from_millis(50));
        assert!(dropped(&log.lock().unwrap()).is_empty());
        // worked on: the user's draft
        let (mut c, log, _env) = open();
        c.typed("one, or two\na draft".into());
        c.leave_session();
        assert_eq!((c.input.as_str(), c.pics.len(), gone(&log)), ("one, or two\na draft", 1, ids.clone()));
        // a picture taken out is work too
        let (mut c, log, _env) = open();
        c.pics.clear();
        c.leave_session();
        assert_eq!((c.input.as_str(), gone(&log)), ("one\na draft", ids.clone()));
        // sent: forgotten first, then sent
        let (mut c, log, env) = open();
        c.submit(&env, None, false);
        let cmds = sent_until(&log, |l| l.iter().any(|c| matches!(c, Cmd::SendMessage { .. })));
        let at = |f: fn(&Cmd) -> bool| cmds.iter().position(f).unwrap();
        assert!(at(|c| matches!(c, Cmd::DropUnread { .. })) < at(|c| matches!(c, Cmd::SendMessage { .. })));
        // taken out, words and pictures
        let (mut c, log, env) = open();
        c.typed(String::new());
        c.pump(&env);
        assert!(c.leftover.is_some(), "the picture is there still");
        c.pics.clear();
        c.pump(&env);
        assert_eq!((c.leftover.is_none(), gone(&log)), (true, ids));
    }

    fn helper(id: &str) -> Helper {
        Helper { id: id.into(), root: "s".into(), label: "Part".into(), since_ms: 1 }
    }

    /// Subagents after the turn: their card stays, Stop ends them without a turn, and nothing else goes on
    /// in the session meanwhile but a message.
    #[test]
    fn helpers_work_on_after_the_turn() {
        let (mut c, log, _env) = at_work();
        let tell = |c: &mut CodeState, h: &[&str]| c.on_event(Ev::Helpers { session_id: "s".into(), helpers: h.iter().map(|h| helper(h)).collect() });
        let card = |c: &mut CodeState, id: &str, of: Option<&str>| {
            c.on_event(Ev::PermissionRequest { session_id: "s".into(), request_id: format!("r-{id}"), tool_name: "bash".into(), description: String::new(), call_id: Some(id.into()), input: Some(serde_json::json!({"command": "ls"})), reason: None, helper: of.map(str::to_string) })
        };
        tell(&mut c, &["h1", "h2"]);
        card(&mut c, "a", None);
        card(&mut c, "b", Some("h1"));
        card(&mut c, "c", Some("h2"));
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        let states = |c: &CodeState| c.items.iter().filter_map(|i| if let Item::Step(s) = i { Some(s.request.is_some()) } else { None }).collect::<Vec<_>>();
        assert_eq!(states(&c), [false, true, true]);
        assert!(!c.running && !c.quiet());
        c.new_session();
        assert_eq!(c.session.as_deref(), Some("s"), "they'd be left at work");
        // one ends: its card goes, the other's stays
        tell(&mut c, &["h2"]);
        assert_eq!(states(&c), [false, false, true]);
        c.cancel();
        assert!(c.helpers_stopping);
        c.cancel();
        let n = |l: &[Cmd]| l.iter().filter(|c| matches!(c, Cmd::Cancel { .. })).count();
        sent_until(&log, |l| n(l) > 0);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(n(&log.lock().unwrap()), 1, "once is enough");
        tell(&mut c, &[]);
        assert_eq!((states(&c), c.helpers_stopping, c.quiet()), (vec![false; 3], false, false));
        // (a turn by its result may still start)
        c.helpers_at = Some(Instant::now() - HELPERS_QUIET - Duration::from_millis(1));
        assert!(c.quiet());
        // the engine goes with some at work
        tell(&mut c, &["h3"]);
        card(&mut c, "d", Some("h3"));
        c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "gone".into() });
        assert_eq!((c.helpers.len(), states(&c)), (0, vec![false; 4]));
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

    /// A plan approved that the agent couldn't be given the model for: its card is back, in Plan,
    /// with the way to build that was picked.
    #[test]
    fn a_plan_that_comes_back_can_be_answered_again() {
        let (mut c, log) = recorded();
        two_models(&mut c, Status::Ready);
        c.set_approval_mode(ApprovalMode::Turbo);
        c.toggle_plan();
        c.running = true;
        let ask = |c: &mut CodeState| c.on_event(Ev::Question { session_id: "s".into(), request_id: "q-c1".into(), call_id: Some("c1".into()), kind: QuestionKind::Plan, text: "Do it".into(), options: vec![] });
        ask(&mut c);
        c.build(0);
        assert!(c.mode() == ApprovalMode::Turbo && c.open_question().is_none());
        ask(&mut c);
        assert_eq!((c.mode(), c.build_mode(), c.open_question()), (ApprovalMode::Plan, ApprovalMode::Turbo, Some((0, QuestionKind::Plan))));
        assert!(matches!(c.items.get(0), Some(Item::Step(s)) if s.reply.is_none() && s.open));
        let cmds = sent_until(&log, |l| modes(l).last() == Some(&ApprovalMode::Plan));
        assert_eq!(modes(&cmds).last(), Some(&ApprovalMode::Plan), "the gate stays in Turbo");
        c.build(0);
        assert!(c.mode() == ApprovalMode::Turbo && c.open_question().is_none());
    }

    /// A mode changed in Settings reaches the gate as one picked on the screen does; the two can't
    /// differ, the project's place on Settings' list or not.
    #[test]
    fn a_mode_set_in_settings_reaches_the_gate() {
        use ApprovalMode::*;
        let (mut c, log) = recorded();
        let p = "/work/a".to_string();
        c.project = Some(p.clone());
        c.projects = vec![p.clone()];
        c.session = Some("s".into());
        let map = |m: ApprovalMode| BTreeMap::from([(p.clone(), m)]);
        c.set_approval_mode(Turbo);
        let last = |want: ApprovalMode| modes(&sent_until(&log, |l| modes(l).last() == Some(&want))).last().copied();
        assert_eq!(last(Turbo), Some(Turbo));
        for (from, to) in [(Turbo, Ask), (Turbo, Plan), (Review, Ask), (Ask, Turbo)] {
            for running in [false, true] {
                c.running = false;
                c.set_approval_mode(from);
                assert_eq!(last(from), Some(from));
                c.running = running;
                c.take_modes(vec![p.clone()], map(to));
                assert_eq!((c.mode(), last(to)), (to, Some(to)), "{from:?} to {to:?}, running: {running}");
            }
        }
        c.running = false;
        // forgotten: Ask; and a pick made after that is the gate's too, and stays the screen's
        c.set_approval_mode(Turbo);
        c.take_modes(vec![], BTreeMap::new());
        assert_eq!((c.mode(), last(Ask)), (Ask, Some(Ask)));
        c.set_approval_mode(Turbo);
        assert_eq!((c.mode(), last(Turbo)), (Turbo, Some(Turbo)));
        // the map changed behind its back, or the shown mode picked again
        c.modes.clear();
        c.sync_gate();
        assert_eq!(last(Ask), Some(Ask));
        // the same again sends nothing
        let n = log.lock().unwrap().len();
        c.take_modes(vec![p.clone()], BTreeMap::new());
        c.sync_gate();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(log.lock().unwrap().len(), n);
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
        command(&mut c, "b1", || {
            std::fs::write(path("a.txt"), "the agent's text\n").unwrap();
            std::fs::write(path("new.txt"), "the agent's file\n").unwrap();
        });
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        let rows: Vec<&str> = c.review.rows.iter().map(|r| r.change.path.as_str()).collect();
        assert_eq!(rows, ["a.txt", "new.txt"]);
        assert!(test_step(&mut c, "REJECTALL", &env));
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

    fn attached(c: &mut CodeState, dir: &str) {
        c.on_event(Ev::Attached { session: SessionInfo { session_id: "s".into(), title: None, working_dir: Some(dir.into()), status: "idle".into(), updated_at_ms: None } });
    }

    /// Review picked just after a new session's first message, while the engine makes the session:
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

    /// Try again after the coding agent stopped: the session shown goes back on (the engine gives its
    /// transcript back) and the next message goes on with it; a compaction it died in doesn't
    /// keep the composer locked.
    #[test]
    fn try_again_puts_the_session_back_on() {
        let env = test_env();
        let mut c = screen();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.server = Some("dsh".into());
        c.session = Some("s".into());
        c.title = Some("Fix the parser".into());
        c.items.push(Item::User { text: "Fix the parser".into(), pics: vec![], steer: false, queued: false, by: None });
        c.compacting = true;
        c.compaction = Some(Compaction { mark: None, t0: Instant::now(), next: Instant::now() });
        // it stops, and stops again while starting
        for _ in 0..2 {
            c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "DeepSeek Harness stopped.".into() });
            c.act(Act::Retry, &env);
        }
        // the new engine (a recorder here) says hello
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), crate::repaint::Repaint::default()));
        c.on_event(Ev::HelloOk { server: "recorder".into() });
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
    /// new session as it would have, and the session put back doesn't drop it.
    #[test]
    fn try_again_keeps_a_message_waiting_for_its_snapshot() {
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
        c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "DeepSeek Harness stopped.".into() });
        c.act(Act::Retry, &env);
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), crate::repaint::Repaint::default()));
        drop(lock);
        settle(&mut c);
        assert!(c.queued_send.is_some());
        c.on_event(Ev::HelloOk { server: "recorder".into() });
        assert!(c.queued_send.is_some() && c.session.is_none(), "the message still waits for its session");
        let cmds = sent_until(&log, |c| c.iter().any(|c| matches!(c, Cmd::ListSessions { .. })));
        assert!(cmds.iter().any(|c| matches!(c, Cmd::CreateSession { .. })), "{cmds:?}");
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::AttachSession { .. })), "{cmds:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_is_guessed_from_the_project() {
        let base = std::env::temp_dir().join(format!("llm-panel-run-guess-{}", std::process::id()));
        let case = |name: &str, files: &[(&str, &str)]| {
            let d = base.join(name);
            std::fs::create_dir_all(&d).unwrap();
            for (f, text) in files {
                std::fs::write(d.join(f), text).unwrap();
            }
            guess_run_command(&d)
        };
        assert_eq!(case("rust", &[("Cargo.toml", ""), ("Makefile", "")]), "cargo run");
        assert_eq!(case("vite", &[("package.json", r#"{"scripts":{"dev":"vite"}}"#)]), "npm run dev");
        assert_eq!(case("yarn", &[("package.json", r#"{"scripts":{"start":"node ."}}"#), ("yarn.lock", "")]), "yarn start");
        assert_eq!(case("make", &[("Makefile", "")]), "make");
        assert_eq!(case("go", &[("go.mod", "")]), "go run .");
        assert_eq!(case("py", &[("pyproject.toml", ""), ("main.py", "")]), "python3 main.py");
        assert_eq!(case("empty", &[]), "");
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// Audit (safety): turns dsh starts by itself (a background subagent's result, a goal's next
/// round) in Review mode.
#[cfg(test)]
mod own_turns {
    use super::tests::idle_starter;
    use super::*;

    struct Recorder(Arc<Mutex<Vec<Cmd>>>);

    impl agent::Backend for Recorder {
        fn name(&self) -> &'static str {
            "dsh"
        }
        fn run(self: Box<Self>, link: agent::Link) {
            while let Ok(c) = link.recv() {
                self.0.lock().unwrap().push(c);
            }
        }
    }

    fn env() -> Env {
        Env {
            status: Status::Ready,
            n_ctx: 32_768,
            model_name: "m".into(),
            model_id: "qwen4-unbound".into(),
            remote: false,
            think: Effort::High,
            memory: false,
        }
    }

    fn settle(c: &mut CodeState) {
        let t0 = Instant::now();
        while !c.review_idle() && t0.elapsed() < Duration::from_secs(10) {
            c.pump_review();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(c.review_idle(), "the review store is stuck");
    }

    fn wait_for_message(log: &Arc<Mutex<Vec<Cmd>>>) {
        let t0 = Instant::now();
        while !log.lock().unwrap().iter().any(|c| matches!(c, Cmd::SendMessage { .. })) && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// In Review, the dsh backend tells the screen of a turn only when the screen's own message or
    /// steer starts it (`backend.rs` `frame`: `queued`, `steers`). A turn dsh starts by itself
    /// changes files with no snapshot taken: they should still be listed for review.
    #[test]
    fn a_turn_dsh_starts_by_itself_is_reviewed_too() {
        let dir = {
            let d = std::env::temp_dir().join(format!("lp-audit-review-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            crate::platform::fs::canonicalize(&d).unwrap().to_string_lossy().into_owned()
        };
        let path = |f: &str| Path::new(&dir).join(f);
        std::fs::write(path("a.txt"), "the user's text\n").unwrap();
        let env = env();
        let log = Arc::new(Mutex::new(vec![]));
        let mut c = CodeState::new(Repaint::default(), idle_starter(), vec![], &BTreeMap::new(), &BTreeMap::new());
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), Repaint::default()));
        c.server = Some("recorder".into());
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        c.input = "start the work, with a subagent".into();
        c.send(&env);
        settle(&mut c);
        wait_for_message(&log);
        assert!(c.review.armed);
        // the turn the user started: one change, reviewed and accepted
        std::fs::write(path("a.txt"), "the agent's text\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        assert_eq!(c.review.rows.iter().map(|r| r.change.path.as_str()).collect::<Vec<_>>(), ["a.txt"]);
        c.act(Act::Accept(vec!["a.txt".into()]), &env);
        settle(&mut c);
        assert!(c.review.rows.is_empty());
        // later, dsh's own next turn (the subagent's result came back), told of as the backend does
        let answers = |log: &Arc<Mutex<Vec<Cmd>>>| -> Vec<(u64, bool)> {
            std::thread::sleep(Duration::from_millis(50));
            log.lock().unwrap().iter().filter_map(|c| if let Cmd::SnapshotTaken { n, ok, .. } = c { Some((*n, *ok)) } else { None }).collect()
        };
        c.on_event(Ev::SoftInterruptInjected { session_id: "s".into(), content: None, point: "turn_start".into() });
        c.on_event(Ev::SnapshotNeeded { session_id: "s".into(), n: 7 });
        assert!(c.running && answers(&log).is_empty(), "the agent's calls wait for the snapshot");
        settle(&mut c);
        assert_eq!(answers(&log), [(7, true)]);
        std::fs::write(path("b.txt"), "written by the agent's next turn\n").unwrap();
        // it ends with a subagent still at work: what's there is listed, the snapshot stays
        c.on_event(Ev::HelpersWork { session_id: "s".into() });
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        let rows = |c: &CodeState| c.review.rows.iter().map(|r| r.change.path.clone()).collect::<Vec<_>>();
        assert_eq!(rows(&c), ["b.txt"]);
        assert!(!c.running && c.review.armed);
        std::fs::write(path("a.txt"), "the subagent's text\n").unwrap();
        // the user types in their terminal meanwhile: what changed may be theirs, and is marked so
        assert!(!c.review.term_used);
        c.term.activity += 1;
        // the next message: the subagent's change is listed before the new snapshot
        c.input = "go on".into();
        c.send(&env);
        settle(&mut c);
        assert_eq!(rows(&c), ["a.txt", "b.txt"]);
        assert!(c.review.term_used);
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env);
        settle(&mut c);
        assert_eq!(rows(&c), ["a.txt", "b.txt"]);
        // a session that isn't the one shown gets a no; so does one whose files can't be noted
        c.on_event(Ev::SnapshotNeeded { session_id: "other".into(), n: 8 });
        assert_eq!(answers(&log).last(), Some(&(8, false)));
        c.on_event(Ev::SnapshotNeeded { session_id: "s".into(), n: 9 });
        // (its store can't be written)
        let name = Path::new(&dir).file_name().unwrap().to_string_lossy().into_owned();
        let store = std::fs::read_dir(crate::store::root().join("code-review")).unwrap().flatten().map(|e| e.path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with(&name)).unwrap();
        std::fs::remove_dir_all(&store).unwrap();
        std::fs::write(&store, "").unwrap();
        settle(&mut c);
        std::fs::remove_file(&store).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(answers(&log).last(), Some(&(9, false)));
        assert!(!c.review.armed && !c.review.helper);
    }
}

/// Audit (safety, merges): what Review may do to the user's files. (Each failed on a58c1b3.)
#[cfg(test)]
mod review_safety {
    use super::tests::idle_starter;
    use super::*;

    struct Recorder(Arc<Mutex<Vec<Cmd>>>);
    impl agent::Backend for Recorder {
        fn name(&self) -> &'static str {
            "dsh"
        }
        fn run(self: Box<Self>, link: agent::Link) {
            while let Ok(c) = link.recv() {
                self.0.lock().unwrap().push(c);
            }
        }
    }
    fn env() -> Env {
        Env { status: Status::Ready, n_ctx: 32_768, model_name: "m".into(), model_id: "x".into(), remote: false, think: Effort::High, memory: false }
    }
    fn settle(c: &mut CodeState) {
        let t0 = Instant::now();
        while !c.review_idle() && t0.elapsed() < Duration::from_secs(10) {
            c.pump_review();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(c.review_idle());
    }
    fn dir(n: &str) -> String {
        let d = std::env::temp_dir().join(format!("lp-am-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        crate::platform::fs::canonicalize(&d).unwrap().to_string_lossy().into_owned()
    }
    fn open(n: &str) -> (CodeState, Arc<Mutex<Vec<Cmd>>>, String) {
        let d = dir(n);
        std::fs::write(Path::new(&d).join("a.txt"), "the user's text\n").unwrap();
        let log = Arc::new(Mutex::new(vec![]));
        let mut c = CodeState::new(Repaint::default(), idle_starter(), vec![], &BTreeMap::new(), &BTreeMap::new());
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), Repaint::default()));
        c.server = Some("recorder".into());
        c.projects = vec![d.clone()];
        c.open_project(d.clone());
        settle(&mut c);
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        (c, log, d)
    }
    /// The next start of the program, with the same project.
    fn again(d: &str) -> (CodeState, Arc<Mutex<Vec<Cmd>>>) {
        let log = Arc::new(Mutex::new(vec![]));
        let mut c = CodeState::new(Repaint::default(), idle_starter(), vec![d.to_string()], &BTreeMap::new(), &BTreeMap::new());
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), Repaint::default()));
        c.server = Some("recorder".into());
        c.open_project(d.to_string());
        settle(&mut c);
        (c, log)
    }
    fn hello() -> Ev {
        Ev::HelloOk { server: "recorder".into() }
    }
    /// The session's transcript arrives (nothing is sent before it).
    fn transcript(c: &mut CodeState) {
        let session_id = c.session.clone().unwrap();
        c.on_event(Ev::History { session_id, messages: vec![] });
    }
    fn messages(log: &Arc<Mutex<Vec<Cmd>>>) -> Vec<String> {
        std::thread::sleep(Duration::from_millis(80));
        log.lock().unwrap().iter().filter_map(|c| if let Cmd::SendMessage { content, .. } = c { Some(content.clone()) } else { None }).collect()
    }
    fn task_and_reject(c: &mut CodeState, d: &str) {
        c.input = "work".into();
        c.send(&env());
        settle(c);
        std::fs::write(Path::new(d).join("a.txt"), "the agent's text\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env());
        settle(c);
        c.act(Act::Reject(vec!["a.txt".into()]), &env());
        settle(c);
        assert_eq!(std::fs::read_to_string(Path::new(d).join("a.txt")).unwrap(), "the user's text\n");
    }

    #[test]
    fn control_the_agent_hears_of_a_rejected_file() {
        let (mut c, log, d) = open("ctl");
        task_and_reject(&mut c, &d);
        c.input = "go on".into();
        c.send(&env());
        settle(&mut c);
        assert!(messages(&log).last().unwrap().contains("a.txt"));
    }

    /// The Code screen is left (Ctrl+1) and opened again: qt/src/code.rs `park`, then HelloOk.
    #[test]
    fn the_agent_hears_of_a_rejected_file_after_the_screen_was_left() {
        let (mut c, log, d) = open("park");
        task_and_reject(&mut c, &d);
        // park()
        c.reattach = c.session.take();
        c.server = None;
        c.hist.clear();
        // the next engine
        c.on_event(hello());
        assert_eq!(c.session.as_deref(), Some("s"), "the same session is back");
        transcript(&mut c);
        c.input = "go on".into();
        c.send(&env());
        settle(&mut c);
        let m = messages(&log);
        assert!(m.last().unwrap().contains("a.txt"), "the agent isn't told its change was put back: {m:?}");
    }

    /// A snapshot that fails gives the message back over what was typed since.
    #[test]
    fn a_failed_snapshot_keeps_what_was_typed_since() {
        let (mut c, _log, d) = open("typed");
        c.input = "first".into();
        // the store can't be written
        let root = crate::store::root().join("code-review");
        let name = Path::new(&d).file_name().unwrap().to_string_lossy().into_owned();
        let store = std::fs::read_dir(&root).into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with(&name));
        if let Some(s) = &store {
            std::fs::remove_dir_all(s).unwrap();
            std::fs::write(s, "a file").unwrap();
        } else {
            // made on first use: put files in place of the whole folder's children by making the project unreadable
            std::fs::remove_dir_all(&d).unwrap();
        }
        c.send(&env());
        c.input = "typed while the snapshot was taken".into();
        settle(&mut c);
        assert!(!c.running, "the snapshot failed");
        assert!(c.input.contains("first") && c.input.contains("typed while"), "composer now holds only: {:?}", c.input);
        if let Some(s) = store { let _ = std::fs::remove_file(s); }
    }

    /// LocalLM is quit in the middle of a reviewed task (`shutdown`, as qt/src/code.rs' `Msg::Quit`).
    /// The user goes on by hand; the next time the project opens, their work isn't the agent's.
    #[test]
    fn work_after_quitting_mid_task_isnt_the_agents() {
        let (mut c, _log, d) = open("quit");
        let p = |f: &str| Path::new(&d).join(f);
        std::fs::write(p("b.txt"), "b\n").unwrap();
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        std::fs::write(p("a.txt"), "the agent's text\n").unwrap();
        assert!(c.running);
        c.shutdown();
        drop(c);
        // days later, in an editor
        std::fs::write(p("b.txt"), "a day's work of the user's\n").unwrap();
        std::fs::write(p("mine.txt"), "a new file of the user's\n").unwrap();
        let mut c = CodeState::new(Repaint::default(), idle_starter(), vec![d.clone()], &BTreeMap::new(), &BTreeMap::new());
        c.open_project(d.clone());
        settle(&mut c);
        let rows: Vec<(String, bool)> = c.review.rows.iter().map(|r| (r.change.path.clone(), r.yours)).collect();
        let all = c.reject_all_files();
        c.act(Act::Reject(all.clone()), &env());
        settle(&mut c);
        assert!(
            p("mine.txt").exists() && std::fs::read_to_string(p("b.txt")).unwrap().contains("day's work"),
            "listed (path, tagged as the user's): {rows:?}; Reject all took {all:?}; b.txt is now {:?}, mine.txt exists: {}",
            std::fs::read_to_string(p("b.txt")).unwrap(),
            p("mine.txt").exists()
        );
    }

    /// The user edits a listed file after the task ended (in an editor), then rejects it.
    #[test]
    fn reject_says_when_the_file_changed_since_it_was_listed() {
        let (mut c, _log, d) = open("since");
        let a = Path::new(&d).join("a.txt");
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        std::fs::write(&a, "the agent's text\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env());
        settle(&mut c);
        std::fs::write(&a, "the agent's text\nand an hour of the user's\n").unwrap();
        let shown = format!("{:?}", c.review.rows[0].change.after);
        c.act(Act::Reject(c.reject_all_files()), &env());
        settle(&mut c);
        assert!(std::fs::read_to_string(&a).unwrap().contains("hour of the user's"), "gone unasked; the diff on show had {shown}");
    }

    /// Leaving in the middle of a task, as the Qt window does it: its changes are listed before the
    /// program goes, so the user's later work is told apart, and what the agent did can be rejected.
    #[test]
    fn quitting_mid_task_lists_what_the_agent_did() {
        let (mut c, _log, d) = open("quit-list");
        let p = |f: &str| Path::new(&d).join(f);
        std::fs::write(p("b.txt"), "b\n").unwrap();
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        c.on_event(Ev::ToolCall { session_id: "s".into(), call_id: "c1".into(), name: "bash".into(), input: serde_json::json!({"command": "make"}) });
        c.on_event(Ev::ToolExec { session_id: "s".into(), call_id: "c1".into(), name: "bash".into() });
        std::fs::write(p("a.txt"), "the agent's text\n").unwrap();
        c.shutdown();
        c.end_review(Duration::from_secs(10));
        drop(c);
        std::fs::write(p("b.txt"), "a day's work of the user's\n").unwrap();
        std::fs::write(p("mine.txt"), "a new file of the user's\n").unwrap();
        let (mut c, _log) = again(&d);
        let rows: Vec<(String, bool)> = c.review.rows.iter().map(|r| (r.change.path.clone(), r.yours)).collect();
        assert_eq!(rows, [("a.txt".to_string(), false)]);
        c.act(Act::Reject(c.reject_all_files()), &env());
        settle(&mut c);
        assert_eq!(std::fs::read_to_string(p("a.txt")).unwrap(), "the user's text\n");
        // the session that made it hears of it when it's opened again, also after another start
        drop(c);
        let (mut c, log) = again(&d);
        c.resume("s".into());
        transcript(&mut c);
        c.input = "go on".into();
        c.send(&env());
        assert!(messages(&log).last().unwrap().contains("a.txt"));
        // once
        drop(c);
        let (mut c, log) = again(&d);
        c.resume("s".into());
        transcript(&mut c);
        c.input = "go on".into();
        c.send(&env());
        assert_eq!(messages(&log), ["go on"]);
    }

    /// The program is killed in the middle: the trace on disk still tells what the agent's own edits
    /// wrote from what nobody can vouch for.
    #[test]
    fn a_crash_mid_task_knows_what_the_agents_edits_wrote() {
        let (mut c, _log, d) = open("crash");
        let p = |f: &str| Path::new(&d).join(f);
        std::fs::write(p("b.txt"), "b\n").unwrap();
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        for f in ["a.txt", "b.txt"] {
            c.on_event(Ev::ToolCall { session_id: "s".into(), call_id: f.into(), name: "write".into(), input: serde_json::json!({"file_path": f, "content": "x"}) });
            std::fs::write(p(f), "the agent's text\n").unwrap();
            c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: f.into(), name: "write".into(), output: String::new(), error: None });
        }
        drop(c);
        std::fs::write(p("b.txt"), "the agent's text\nand the user's\n").unwrap();
        std::fs::write(p("mine.txt"), "a new file of the user's\n").unwrap();
        let (c, _log) = again(&d);
        let rows: Vec<(String, bool)> = c.review.rows.iter().map(|r| (r.change.path.clone(), r.yours)).collect();
        assert_eq!(rows, [("a.txt".to_string(), false), ("b.txt".to_string(), true), ("mine.txt".to_string(), true)]);
        assert!(c.review.banner().contains("LocalLM closed before this task ended"), "{}", c.review.banner());
    }

    /// One file rejected after it changed again: nothing is done, and the user is asked about the
    /// version there is now. A yes puts it back, unless it changed once more; what was there is kept.
    #[test]
    fn a_file_changed_since_it_was_listed_is_asked_about() {
        let (mut c, _log, d) = open("asked");
        let a = Path::new(&d).join("a.txt");
        let now = || std::fs::read_to_string(&a).unwrap();
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        std::fs::write(&a, "the agent's text\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env());
        settle(&mut c);
        std::fs::write(&a, "the user's hour\n").unwrap();
        c.act(Act::Reject(vec!["a.txt".into()]), &env());
        settle(&mut c);
        assert_eq!((now().as_str(), c.review.confirm_reject.as_deref()), ("the user's hour\n", Some("a.txt")));
        assert!(c.review.question().is_some());
        // it changes again, and the list is even made again, while the question is up
        std::fs::write(&a, "the user's second hour\n").unwrap();
        c.queue_job(Job::List);
        settle(&mut c);
        c.act(Act::Reject(vec!["a.txt".into()]), &env());
        settle(&mut c);
        assert_eq!((now().as_str(), c.review.confirm_reject.as_deref()), ("the user's second hour\n", Some("a.txt")));
        c.act(Act::Reject(vec!["a.txt".into()]), &env());
        settle(&mut c);
        assert_eq!(now(), "the user's text\n");
        let kept = c.take_out().into_iter().find_map(|o| if let Out::Toast(t) = o { t.split_once("days in ").map(|(_, d)| d.to_string()) } else { None }).expect("says where it's kept");
        assert_eq!(std::fs::read_to_string(Path::new(&kept.replace('~', &std::env::var("HOME").unwrap())).join("a.txt")).unwrap(), "the user's second hour\n");
    }

    /// The screen is left while a subagent works on: the engine goes, and the review ends then, not
    /// when the screen is next opened.
    #[test]
    fn leaving_the_screen_ends_the_review() {
        let (mut c, _log, d) = open("left");
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        c.on_event(Ev::HelpersWork { session_id: "s".into() });
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env());
        settle(&mut c);
        assert!(c.review.armed);
        std::fs::write(Path::new(&d).join("a.txt"), "the subagent's text\n").unwrap();
        c.reattach = c.session.take();
        c.engine = None;
        c.pump(&env());
        assert!(!c.review.armed);
        settle(&mut c);
        assert_eq!(c.reject_all_files(), ["a.txt"]);
        std::fs::write(Path::new(&d).join("mine.txt"), "the user's\n").unwrap();
        c.on_event(hello());
        c.pump(&env());
        settle(&mut c);
        assert_eq!(c.review.rows.len(), 1);
    }

    /// A file one session's task changed, rejected while another session is open: the one that made
    /// the change hears of it.
    #[test]
    fn the_session_that_made_a_change_hears_it_was_rejected() {
        let (mut c, log, d) = open("two");
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        std::fs::write(Path::new(&d).join("a.txt"), "the agent's text\n").unwrap();
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(true), stop_reason: None });
        c.pump(&env());
        settle(&mut c);
        c.resume("other".into());
        c.act(Act::Reject(vec!["a.txt".into()]), &env());
        settle(&mut c);
        for (sid, hears) in [("other", false), ("s", true)] {
            c.resume(sid.into());
            transcript(&mut c);
            c.input = format!("on in {sid}");
            c.send(&env());
            settle(&mut c);
            let m = messages(&log).last().unwrap().clone();
            assert!(m.starts_with(&format!("on in {sid}")) && m.contains("a.txt") == hears, "{sid}: {m}");
            c.on_event(Ev::TurnDone { session_id: sid.into(), success: Some(true), stop_reason: None });
            c.pump(&env());
            settle(&mut c);
        }
    }

    fn call(c: &mut CodeState, id: &str, name: &str, input: serde_json::Value) {
        c.on_event(Ev::ToolCall { session_id: "s".into(), call_id: id.into(), name: name.into(), input });
        c.on_event(Ev::ToolExec { session_id: "s".into(), call_id: id.into(), name: name.into() });
    }
    fn done(c: &mut CodeState, id: &str, name: &str) {
        c.on_event(Ev::ToolDone { session_id: "s".into(), call_id: id.into(), name: name.into(), output: String::new(), error: None });
    }
    fn ends(c: &mut CodeState) {
        c.on_event(Ev::TurnDone { session_id: "s".into(), success: Some(false), stop_reason: None });
        c.pump(&env());
        settle(c);
    }
    fn listed(c: &CodeState) -> Vec<(String, bool)> {
        c.review.rows.iter().map(|r| (r.change.path.clone(), r.yours)).collect()
    }
    fn plan_card(c: &mut CodeState) {
        c.on_event(Ev::Question { session_id: "s".into(), request_id: "q".into(), call_id: Some("plan".into()), kind: QuestionKind::Plan, text: "Do it".into(), options: vec![] });
    }

    /// Settings turns the project to Review in the middle of a task: the snapshot is taken, the
    /// trace begins with the command that runs already, and the user's own work is told apart. The
    /// task then stops badly; its changes are listed all the same.
    #[test]
    fn review_set_in_settings_during_a_task_tells_whose_work_it_is() {
        let (mut c, _log, d) = open("settings-mid");
        let p = |f: &str| Path::new(&d).join(f);
        std::fs::write(p("mine.txt"), "mine\n").unwrap();
        c.set_approval_mode(ApprovalMode::Turbo);
        c.input = "work".into();
        c.send(&env());
        assert!(c.running && !c.review.armed);
        call(&mut c, "b1", "bash", serde_json::json!({"command": "make"}));
        c.take_modes(vec![d.clone()], BTreeMap::from([(d.clone(), ApprovalMode::Review)]));
        settle(&mut c);
        assert!(c.review.armed && c.mode() == ApprovalMode::Review);
        std::fs::write(p("a.txt"), "the agent's text\n").unwrap();
        done(&mut c, "b1", "bash");
        // (longer than the slack given to a command's end)
        std::thread::sleep(Duration::from_millis(2100));
        std::fs::write(p("mine.txt"), "mine, and more\n").unwrap();
        ends(&mut c);
        assert_eq!(listed(&c), [("a.txt".to_string(), false), ("mine.txt".to_string(), true)]);
        assert_eq!(c.reject_all_files(), ["a.txt"]);
    }

    /// A plan approved for Review comes back because its model was refused, and is approved again:
    /// one snapshot serves both, and so it does when the agent had changed files before the plan.
    #[test]
    fn a_plan_that_comes_back_keeps_the_tasks_snapshot() {
        let (mut c, _log, d) = open("plan-back");
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        assert!(c.review.armed);
        call(&mut c, "w1", "write", serde_json::json!({"file_path": "a.txt", "content": "x"}));
        std::fs::write(Path::new(&d).join("a.txt"), "the agent's text\n").unwrap();
        done(&mut c, "w1", "write");
        c.set_approval_mode(ApprovalMode::Plan);
        for _ in 0..2 {
            plan_card(&mut c);
            assert!(c.mode() == ApprovalMode::Plan && c.build_mode() == ApprovalMode::Review);
            c.build(c.open_question().unwrap().0);
            settle(&mut c);
            assert!(c.mode() == ApprovalMode::Review && c.review.armed && c.pending_build.is_none());
        }
        ends(&mut c);
        assert_eq!(listed(&c), [("a.txt".to_string(), false)]);
    }

    /// A step the agent takes again after a change of model runs its calls under new ids, or the
    /// same: either way a file is listed once, as the agent's.
    #[test]
    fn a_step_taken_again_is_listed_once() {
        let (mut c, _log, d) = open("again");
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        for id in ["b1", "b1", "b2"] {
            call(&mut c, id, "bash", serde_json::json!({"command": "make"}));
            std::fs::write(Path::new(&d).join("a.txt"), format!("the agent's text {id}\n")).unwrap();
            done(&mut c, id, "bash");
        }
        ends(&mut c);
        assert_eq!(listed(&c), [("a.txt".to_string(), false)]);
    }

    /// Quitting in a reviewed task whose model is held (Chat's changed since), with an approval that
    /// waits for the model that builds: what the agent did is listed, and nothing waits on.
    #[test]
    fn quitting_with_a_held_model_lists_the_changes() {
        use crate::code_models::CodeModel;
        let (mut c, log, d) = open("held-quit");
        let m = |id: &str| CodeModel { id: id.into(), name: id.into(), goes_to: Some(id.into()), levels: vec![], context: 1000, ours: false, glimmer: false, off: String::new() };
        c.models.list = vec![m("one"), m("two")];
        c.input = "work".into();
        c.send(&env());
        settle(&mut c);
        assert!(c.running && c.review.armed);
        call(&mut c, "b1", "bash", serde_json::json!({"command": "make"}));
        std::fs::write(Path::new(&d).join("a.txt"), "the agent's text\n").unwrap();
        done(&mut c, "b1", "bash");
        c.models.held = Some([Some(m("one")), Some(m("one"))]);
        c.models.list.reverse();
        c.set_approval_mode(ApprovalMode::Plan);
        plan_card(&mut c);
        c.models.building = Some(Instant::now());
        c.shutdown();
        let t0 = Instant::now();
        c.end_review(Duration::from_secs(10));
        assert!(t0.elapsed() < Duration::from_secs(5) && !c.review.armed && c.review_idle());
        assert!(!log.lock().unwrap().iter().any(|c| matches!(c, Cmd::AnswerQuestion { .. })));
        drop(c);
        let (c, _log) = again(&d);
        assert_eq!(listed(&c), [("a.txt".to_string(), false)]);
    }
}
