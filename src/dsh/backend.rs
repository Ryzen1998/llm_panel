//! dsh as the Code screen's engine ([`Backend`]): the screen's [`Cmd`]s become dsh's calls, and
//! dsh's conversation streams ([`conv`]) and the gate's requests ([`gate`]) become the screen's
//! [`Ev`]s.
//!
//! - **Start:** the Running list's engine ([`watch::Engine`]) starts dsh with the gate's patch.
//!   Nothing is sent to dsh until the gate's plugin said hello; then [`Ev::HelloOk`].
//! - **Sessions:** a workspace per project, a session per conversation, one `session/follow`
//!   stream per session the screen has open.
//! - **Modes:** Ask and Review run in dsh's `workspace-write` sandbox, Turbo in
//!   `danger-full-access`, Plan in `read-only` with dsh's own plan mode; the gate ([`policy`])
//!   decides every call in each mode.
//! - **Fails closed:** without the gate's hello nothing is sent; if its connection goes, dsh is
//!   stopped and the screen hears that the engine stopped ([`Ev::EngineDown`]).
//! - **Rewind:** dsh takes nothing out of a session; it forks the start of one into a new
//!   session. A rewind forks the session before the turn taken back, and the screen keeps its id
//!   for the fork: commands for it go to the fork, and the fork's events come back under it
//!   ([`Rewinds`], kept in `rewinds.json` beside the rules). Undo rewind goes back one fork.
//! - **MCP:** before a session is made or opened, dsh's servers are set for its project
//!   ([`super::mcp`]); their state comes from `mcpManager/watch` ([`Ev::McpReady`]). LocalLM's
//!   own server's screenshot calls come on the gate's panel socket, matched to the calls the gate
//!   let through.
use super::client::{CallError, Client, Mux, StreamMsg, inner};
use super::conv::{self, Conv};
use super::gate::{self, Gate};
use super::mcp::Mcp;
use super::models::{self, Picks, Route};
use super::procs::{Helper, Status};
use super::policy::{self, Verdict};
use super::typed::Line;
use super::watch::{self, DshState};
use crate::agent::{
    ApprovalMode, Backend, Background, Cmd, DownReason, Emitter, Ev, HistoryMessage, HistoryTool, Image, Link, PermissionDecision, QuestionKind, SessionInfo, StopReason,
};
use crate::effort::Effort;
use super::rules::RuleBook;
use crate::mcp::Origin;
use crate::plan;
use crate::platform::ipc::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long dsh may take to start.
const START_WITHIN: Duration = Duration::from_secs(150);
/// How long dsh may take to load LocalLM's gate once it's up.
const HELLO_WITHIN: Duration = Duration::from_secs(20);
/// A call to dsh.
const CALL: Duration = Duration::from_secs(30);
/// How often a session's events are read again for how a command it left running ended.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// How long dsh may take to answer Stop: it does so at once, unless it stands still.
const STOP_WITHIN: Duration = Duration::from_secs(5);
/// Stop unanswered: how long the turn has to end all the same before dsh is asked once more
/// ([`STOP_AGAIN`]), then ended.
const STOP_GRACE: Duration = Duration::from_secs(10);
const STOP_AGAIN: Duration = Duration::from_secs(2);
/// A compaction (a model call).
const COMPACT: Duration = Duration::from_secs(900);
/// The loop guard: the same call failing the same way this many times in a row stops the turn
/// (the screen's own is `code_state::STUCK_AFTER`).
pub const STUCK_AFTER: usize = 3;
/// How many settled messages' ids are kept.
const SETTLED_KEPT: usize = 2000;
/// How many older pages of a session's events the transcript reads at most.
const HISTORY_PAGES: usize = 40;

const DENIED: &str = crate::code_state::USER_DENIED;
const STOPPED: &str = "The user stopped the task, so this tool call was not run.";
const CLOSED: &str = "LocalLM closed, so this tool call was not run.";
const REMOTE: &str = "LocalLM only approves tool calls on this computer.";
const NO_SNAPSHOT: &str = "LocalLM is in Review mode and couldn't note the project's files first, so this tool call was not run: the user couldn't have undone it. Don't retry it; tell the user.";
const NO_GATE: &str = "LocalLM's gate didn't load in DeepSeek Harness, so the coding agent wasn't used. Try again; if it keeps happening, DeepSeek Harness may need updating.";
const GATE_GONE: &str = "LocalLM lost its gate inside DeepSeek Harness, so the coding agent was stopped. Nothing ran without asking.";
/// The gate went because dsh itself ended (it crashed, or something outside LocalLM ended it).
const DSH_ENDED: &str = "DeepSeek Harness stopped by itself in the middle of the task. Nothing ran without asking.";

/// dsh answered neither Stop nor the question after it.
const DIDNT_STOP: &str = "DeepSeek Harness didn't stop when it was asked to, so LocalLM ended it. Nothing that waited for you ran.";

/// dsh's sandbox for each mode.
pub fn preset(mode: ApprovalMode) -> &'static str {
    match mode {
        ApprovalMode::Ask | ApprovalMode::Review => "workspace-write",
        ApprovalMode::Turbo => "danger-full-access",
        ApprovalMode::Plan => "read-only",
    }
}

/// The screenshot tool of LocalLM's own MCP server, as dsh names it.
fn shot_tool() -> String {
    format!("mcp__{}__{}", plan::SERVER, plan::SHOT_TOOL)
}

/// The Think level behind the screen's name for it (`Effort::api`).
fn screen_level(effort: &str) -> Effort {
    match effort {
        "none" => Effort::Off,
        e => Effort::parse(e).unwrap_or_default(),
    }
}

/// 200000 as "200,000".
fn thousands(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The Code screen's engine on dsh.
pub struct Dsh {
    watch: Arc<watch::Engine>,
    gate: Arc<Gate>,
    /// Where the Always-allow rules are kept.
    rules: PathBuf,
    /// dsh's MCP servers.
    mcp: Arc<Mcp>,
    /// Every command asks first, whatever the mode ([`policy::COMMANDS_ASK`]).
    commands_ask: bool,
}

impl Dsh {
    /// The Running list's engine must start dsh with `gate`'s patch ([`watch::Setup::with_patch`])
    /// and `mcp`'s ([`watch::Setup::with_mcp`]).
    pub fn new(watch: Arc<watch::Engine>, gate: Arc<Gate>, rules: PathBuf, mcp: Arc<Mcp>) -> Dsh {
        Dsh { watch, gate, rules, mcp, commands_ask: policy::COMMANDS_ASK }
    }

    /// For the tests of what the modes do: commands go by the mode on Windows too.
    pub fn by_the_mode(mut self) -> Dsh {
        self.commands_ask = false;
        self
    }
}

impl Backend for Dsh {
    fn name(&self) -> &'static str {
        "dsh"
    }

    fn run(self: Box<Self>, link: Link) {
        let out = link.emitter();
        let (tx, rx) = channel();
        let fwd = tx.clone();
        let _ = std::thread::Builder::new().name("dsh-cmds".into()).spawn(move || {
            while let Ok(c) = link.recv() {
                if fwd.send(In::Cmd(c)).is_err() {
                    return;
                }
            }
            let _ = fwd.send(In::Gone);
        });
        let mut w = Worker::new(*self, out, tx);
        w.run(rx);
        w.shutdown();
    }
}

enum In {
    Cmd(Cmd),
    Gone,
    /// A frame of a session's follow stream (the follow's number, [`Sess::follow`]).
    Frame(String, u64, StreamMsg),
    Gate(u64, gate::Msg),
    /// A frame of dsh's `mcpManager/watch` stream (its number).
    Servers(u64, StreamMsg),
    /// A call made off the loop finished.
    Done(Box<dyn FnOnce(&mut Worker) + Send>),
}

#[derive(Debug, PartialEq)]
enum Phase {
    Starting { since: Instant, ready_at: Option<Instant> },
    Up,
    Down,
}

/// A session the screen opened.
#[derive(Default)]
struct Sess {
    project: Option<PathBuf>,
    mode: ApprovalMode,
    conv: Conv,
    /// The follow stream, while the screen shows the session: its number here (fixed before it
    /// opens, so its first frame is known as its own) and the mux's id.
    follow: Option<(u64, String)>,
    /// Reopen the follow stream after this (it ended by itself).
    refollow: Option<Instant>,
    /// The screen's messages sent and not started yet, and steers not taken yet.
    queued: usize,
    steers: usize,
    /// The loop guard: the last failure's key, and how many times in a row.
    failing: Option<(String, usize)>,
    /// The events of the last transcript read (for `context`'s unfinished calls).
    records: Vec<Value>,
    /// The Think level the screen gave it (`Effort::api`).
    effort: Option<String>,
    /// What dsh was last told to use (provider, model, effort).
    selected: Option<(String, String, Option<String>)>,
    /// The profile the user last sent something to in this session, or picked while it worked: what
    /// goes elsewhere goes only there ([`models::may_send`]).
    agreed: Option<String>,
    /// dsh holds the session live (made by this dsh, or resumed by [`Worker::resume`]): only then
    /// does it take a sandbox.
    live: bool,
    /// A fork's steps whose command goes on in the session it was forked from, by call: that
    /// session's events tell how it ends, not this one's.
    inherited: Vec<(String, Background)>,
    /// When that session's events were last read for it.
    looked: Option<Instant>,
    /// The sandbox dsh last took for the session.
    sandbox: Option<&'static str>,
    /// Review: the screen has noted the files since the last turn's end, for what runs now.
    noted: bool,
    /// Which [`Ev::SnapshotNeeded`] waits for its answer.
    asked: Option<u64>,
    /// Subagents that were let change something since then.
    helpers: HashSet<String>,
    /// The user's messages dsh took, by request id, and whether each was sent during a turn: at Stop,
    /// those the model never had go back to the composer.
    sent: Vec<(String, bool)>,
    /// Those of the Stops dsh hasn't answered yet, by the Stop's id.
    taking: Vec<(String, Vec<(String, bool)>)>,
    /// A compaction asked for by hand runs.
    compacting: bool,
    /// Stop was pressed and the turn hasn't ended yet: what it still asks gets a no ([`Worker::cancel`]).
    stopped: bool,
    /// It was just opened: what the agent before didn't read is looked for with its history.
    opened: bool,
    /// Which turn that is, once dsh said.
    stop_turn: Option<u64>,
    /// dsh didn't answer that: when it's asked again.
    stop_by: Option<Instant>,
}

impl Sess {
    /// A turn runs, or a message is on its way to start one.
    fn works(&self) -> bool {
        self.conv.in_turn || self.queued > 0
    }

    /// The stopped turn ended, or another begins.
    fn stop_over(&mut self) {
        (self.stopped, self.stop_turn, self.stop_by) = (false, None, None);
    }
}

/// Rewound sessions: the screen's session id, and dsh's forks of it standing behind it.
#[derive(Default, Serialize, Deserialize)]
struct Rewinds {
    /// The screen's session id → the forks behind it, the newest last.
    #[serde(default)]
    rewound: BTreeMap<String, Vec<String>>,
    /// Forks an Undo rewind left: not listed.
    #[serde(default)]
    undone: BTreeSet<String>,
}

impl Rewinds {
    fn load(path: &Path) -> Rewinds {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn is_empty(&self) -> bool {
        self.rewound.is_empty() && self.undone.is_empty()
    }

    /// dsh's session behind the screen's `id`.
    fn behind(&self, id: &str) -> String {
        self.rewound.get(id).and_then(|v| v.last()).cloned().unwrap_or_else(|| id.to_string())
    }

    /// The sessions `sid` was rewound from.
    fn before(&self, sid: &str) -> Vec<String> {
        self.rewound.iter().find(|(_, v)| v.last().is_some_and(|l| l == sid)).map(|(k, v)| std::iter::once(k).chain(&v[..v.len() - 1]).cloned().collect()).unwrap_or_default()
    }

    /// The screen's id for dsh's session `sid`, when it stands behind another id.
    fn shown_as(&self, sid: &str) -> Option<String> {
        self.rewound.iter().find(|(_, v)| v.last().is_some_and(|l| l == sid)).map(|(k, _)| k.clone())
    }

    /// dsh's list as the screen knows it: a rewound session once, under its id, as its newest
    /// fork; the sessions it was forked from, and forks taken back, left out.
    fn list(&self, sessions: &mut Vec<SessionInfo>) {
        let hidden: HashSet<&str> = self
            .rewound
            .iter()
            .flat_map(|(k, v)| std::iter::once(k.as_str()).chain(v[..v.len().saturating_sub(1)].iter().map(String::as_str)))
            .chain(self.undone.iter().map(String::as_str))
            .collect();
        sessions.retain(|s| !hidden.contains(s.session_id.as_str()));
        for s in sessions.iter_mut() {
            if let Some(k) = self.shown_as(&s.session_id) {
                s.session_id = k;
            }
        }
    }
}

/// A call the user is asked about.
struct Waiting {
    gate: u64,
    id: String,
    session: String,
    tool: String,
    input: Value,
    reason: Option<String>,
    /// A sandbox escalation (no Always allow).
    escalation: bool,
    call_id: Option<String>,
    /// The gate's request, judged again when Plan is picked.
    req: Value,
}

impl Waiting {
    /// The folder its session works in.
    fn cwd(&self) -> Option<&Path> {
        self.req["cwd"].as_str().map(Path::new).filter(|d| d.is_absolute())
    }
}

/// A call that waits for Review mode's snapshot.
struct Early {
    gate: u64,
    session: String,
    /// The gate's request, judged once the files are noted.
    req: Value,
}

/// A call of LocalLM's own MCP server the gate let through, until the server asks for it.
struct PanelCall {
    session: String,
    call_id: Option<String>,
    input: Value,
    at: Instant,
}

/// A screenshot being taken: its answer goes on `conn` (taken by whoever answers first).
struct Shooting {
    session: String,
    cancel: Arc<AtomicBool>,
    conn: Arc<Mutex<Option<Stream>>>,
}

/// A question (or a plan) the user is asked.
struct Asking {
    gate: u64,
    id: String,
    session: String,
    call_id: Option<String>,
    questions: Vec<Value>,
    answers: Vec<Value>,
    plan: bool,
}

struct Worker {
    watch: Arc<watch::Engine>,
    gate: Arc<Gate>,
    out: Emitter,
    tx: Sender<In>,
    phase: Phase,
    client: Option<Client>,
    mux: Option<Mux>,
    /// The gate's connection, once its plugin said hello.
    gate_no: Option<u64>,
    /// Commands that came before dsh was up.
    held: VecDeque<Cmd>,
    sessions: HashMap<String, Sess>,
    /// Subagents' sessions: their parent.
    parents: HashMap<String, String>,
    /// The subagents at work, as the gate last told.
    helpers: Vec<Helper>,
    /// Subagents' calls the user let run from a card: the screen hears how each ended from the gate,
    /// since it doesn't follow their sessions. By session and call: the screen's session, the tool.
    helper_calls: HashMap<(String, String), (String, String)>,
    waiting: HashMap<String, Waiting>,
    /// Calls that wait for Review mode's snapshot.
    early: Vec<Early>,
    /// What each of the agent's terminals may hold on its line.
    lines: HashMap<String, Line>,
    asking: HashMap<String, Asking>,
    rules: RuleBook,
    rules_path: PathBuf,
    /// [`Dsh::commands_ask`].
    commands_ask: bool,
    rewinds: Rewinds,
    rewinds_path: PathBuf,
    /// Messages dsh's log says no agent read, but that went another way since ([`Cmd::DropUnread`]).
    settled: Vec<String>,
    settled_path: PathBuf,
    mcp: Arc<Mcp>,
    panel_calls: Vec<PanelCall>,
    shots: Vec<Shooting>,
    /// Searches on their way: the gate's request id, and the flag that stops one.
    searches: HashMap<String, Arc<AtomicBool>>,
    /// Calls whose site's addresses are being asked for ([`Verdict::LookUp`]), by request id: their
    /// session.
    looking: HashMap<String, String>,
    /// dsh's `mcpManager/watch` stream (its number and the mux's id), and when to open it again.
    servers_watch: Option<(u64, String)>,
    servers_retry: Option<Instant>,
    /// The servers' state when they last settled: the tools they offer and those that failed.
    mcp_ready: Option<(usize, Vec<String>)>,
    /// The models dsh was given, and which of them Plan and Build use.
    routes: Vec<Route>,
    picks: Picks,
    n: u64,
    /// The messages sent during a task so far, in any session ([`Ev::Unread`]).
    steered: usize,
    /// When this backend started (in the messages' request ids, [`request_id`]).
    started_ms: i64,
    log: bool,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Nobody waits for them any more.
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop_searches();
    }
}

impl Worker {
    fn new(d: Dsh, out: Emitter, tx: Sender<In>) -> Worker {
        let rewinds_path = d.rules.with_file_name("rewinds.json");
        let settled_path = d.rules.with_file_name("settled.json");
        let rules_path = d.rules.clone();
        super::home::found(&rules_path);
        let (rules, why) = RuleBook::load(d.rules);
        let log = std::env::var_os("LLM_PANEL_DSH_LOG").is_some_and(|v| v != "0");
        if let Some(why) = why {
            eprintln!("dsh: Always-allow rules ignored: {why}");
        }
        Worker {
            watch: d.watch,
            gate: d.gate,
            out,
            tx,
            phase: Phase::Starting { since: Instant::now(), ready_at: None },
            client: None,
            mux: None,
            rules_path,
            commands_ask: d.commands_ask,
            gate_no: None,
            held: VecDeque::new(),
            sessions: HashMap::new(),
            parents: HashMap::new(),
            helpers: Vec::new(),
            helper_calls: HashMap::new(),
            waiting: HashMap::new(),
            early: Vec::new(),
            lines: HashMap::new(),
            asking: HashMap::new(),
            rules,
            rewinds: Rewinds::load(&rewinds_path),
            rewinds_path,
            settled: std::fs::read(&settled_path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
            settled_path,
            mcp: d.mcp,
            panel_calls: Vec::new(),
            shots: Vec::new(),
            searches: HashMap::new(),
            looking: HashMap::new(),
            servers_watch: None,
            servers_retry: None,
            mcp_ready: None,
            routes: Vec::new(),
            picks: Picks::default(),
            n: 0,
            steered: 0,
            started_ms: now_ms(),
            log,
        }
    }

    fn say(&self, what: &str) {
        if self.log {
            eprintln!("[dsh-backend] {what}");
        }
    }

    fn run(&mut self, rx: Receiver<In>) {
        let tx = self.tx.clone();
        self.gate.subscribe(Box::new(move |no, m| tx.send(In::Gate(no, m)).is_ok()));
        self.watch.open();
        loop {
            let wait = if self.phase == Phase::Up { Duration::from_millis(500) } else { Duration::from_millis(100) };
            match rx.recv_timeout(wait) {
                Ok(In::Gone) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(i) => self.take(i),
                Err(RecvTimeoutError::Timeout) => {}
            }
            while let Ok(i) = rx.try_recv() {
                if matches!(i, In::Gone) {
                    return;
                }
                self.take(i);
            }
            self.tick();
        }
    }

    /// The screen left: its sessions' waits get a no, and dsh may stop once nothing runs.
    fn shutdown(&mut self) {
        self.gate.unsubscribe();
        for (_, w) in std::mem::take(&mut self.waiting) {
            self.gate.send(w.gate, &json!({"id": w.id, "allow": false, "reason": CLOSED}));
        }
        for (_, a) in std::mem::take(&mut self.asking) {
            self.gate.send(a.gate, &json!({"id": a.id, "dismissed": true}));
        }
        self.close_shots(|_| true, crate::shot::CLOSED);
        if let Some(m) = self.mux.take() {
            for sess in self.sessions.values_mut() {
                if let Some((_, id)) = sess.follow.take() {
                    m.cancel(&id);
                }
            }
            if let Some((_, id)) = self.servers_watch.take() {
                m.cancel(&id);
            }
        }
        self.watch.left();
    }

    fn take(&mut self, i: In) {
        match i {
            In::Cmd(c) => match self.phase {
                Phase::Up => self.command(c),
                Phase::Starting { .. } => self.held.push_back(c),
                Phase::Down => {}
            },
            In::Frame(sid, no, m) => self.frame(&sid, no, m),
            In::Gate(no, m) => self.gate_msg(no, m),
            In::Servers(no, m) => self.servers_frame(no, m),
            In::Done(f) => f(self),
            In::Gone => {}
        }
    }

    fn down(&mut self, reason: DownReason, message: String) {
        if self.phase == Phase::Down {
            return;
        }
        self.say(&format!("down: {message}"));
        self.phase = Phase::Down;
        self.emit(Ev::EngineDown { reason, message });
    }

    fn tick(&mut self) {
        let now = Instant::now();
        match self.phase {
            Phase::Starting { since, ready_at } => {
                match self.watch.view().dsh {
                    DshState::Failed(why) => {
                        let reason = if why.contains("isn't installed") || why.contains("not found") || why.contains("needs Node.js") { DownReason::NotInstalled } else { DownReason::Unreachable };
                        self.down(reason, why);
                    }
                    DshState::Ready => {
                        let ready_at = ready_at.unwrap_or(now);
                        self.phase = Phase::Starting { since, ready_at: Some(ready_at) };
                        match (self.watch.client(), self.gate_no.or_else(|| self.gate.up())) {
                            (Some(c), Some(no)) => self.up(c, no),
                            _ if now.duration_since(ready_at) > HELLO_WITHIN => {
                                self.watch.stop_dsh(NO_GATE);
                                self.down(DownReason::Unreachable, NO_GATE.into());
                            }
                            _ => {}
                        }
                    }
                    _ if now.duration_since(since) > START_WITHIN => self.down(DownReason::Unreachable, "DeepSeek Harness didn't start in time.".into()),
                    _ => {}
                }
            }
            Phase::Up => {
                let v = self.watch.view();
                if v.dsh != DshState::Ready {
                    let why = match v.dsh {
                        DshState::Failed(w) => w,
                        _ => "DeepSeek Harness stopped.".into(),
                    };
                    self.down(DownReason::Exited, why);
                    return;
                }
                if self.mux.as_ref().is_none_or(Mux::is_closed) {
                    self.mux = self.client.as_ref().and_then(|c| c.mux().ok());
                    for sess in self.sessions.values_mut() {
                        if sess.follow.take().is_some() {
                            sess.refollow = Some(now);
                        }
                    }
                    if self.servers_watch.take().is_some() {
                        self.servers_retry = Some(now);
                    }
                }
                if self.servers_retry.is_some_and(|t| now >= t) {
                    self.watch_servers();
                }
                let due: Vec<String> = self.sessions.iter().filter(|(_, x)| x.refollow.is_some_and(|t| now >= t)).map(|(k, _)| k.clone()).collect();
                for sid in due {
                    self.follow(&sid);
                }
                self.watch_inherited(&v.rows);
                self.stops_unanswered(now);
            }
            Phase::Down => {}
        }
    }

    fn up(&mut self, client: Client, no: u64) {
        self.gate_no = Some(no);
        self.lines.clear();
        // dsh's own files are watched while it runs: a change there could take the gate away
        let tx = self.tx.clone();
        super::home::watch(self.watch.home(), self.watch.view().pid, move |why| {
            let _ = tx.send(In::Done(Box::new(move |w: &mut Worker| {
                w.watch.stop_dsh(&why);
                w.down(DownReason::Exited, why);
            })));
        });
        self.mux = client.mux().ok();
        self.routes = self.watch.view().routes;
        self.client = Some(client);
        self.phase = Phase::Up;
        self.say("up");
        self.watch_servers();
        let gate = self.gate.clone();
        self.watch.stop_helpers_with(Box::new(move |ids| _ = gate.send(no, &json!({"stop_helpers": ids}))));
        self.gate.send(no, &json!({"helpers": true}));
        self.emit(Ev::HelloOk { server: "dsh".into() });
        while let Some(c) = self.held.pop_front() {
            self.command(c);
        }
    }

    fn call(&self, method: &str, args: Value) -> Result<Value, CallError> {
        let c = self.client.as_ref().ok_or_else(|| not_running())?;
        inner(c.call(method, args, CALL)?)
    }

    /// A call that may take long (a compaction): off the loop, `then` on it.
    fn call_later(&self, method: &str, args: Value, wait: Duration, then: impl FnOnce(&mut Worker, Result<Value, CallError>) + Send + 'static) {
        let Some(c) = self.client.clone() else { return };
        let tx = self.tx.clone();
        let method = method.to_string();
        let _ = std::thread::Builder::new().name("dsh-call".into()).spawn(move || {
            let r = c.call(&method, args, wait).and_then(inner);
            let _ = tx.send(In::Done(Box::new(move |w: &mut Worker| then(w, r))));
        });
    }

    /// Tells the screen `ev`, under the screen's ids for rewound sessions.
    fn emit(&self, mut ev: Ev) -> bool {
        if !self.rewinds.is_empty() {
            if let Ev::Sessions { sessions } = &mut ev {
                self.rewinds.list(sessions);
            } else if let Some(sid) = ev.session_mut()
                && let Some(k) = self.rewinds.shown_as(sid)
            {
                *sid = k;
            }
        }
        self.out.emit(ev)
    }

    fn error(&self, e: impl std::fmt::Display) {
        self.emit(Ev::Error { code: String::new(), message: e.to_string() });
    }

    // ------------------------------------------------------------------ commands

    fn command(&mut self, mut c: Cmd) {
        self.say(&format!("cmd {}", serde_json::to_string(&c).unwrap_or_default().chars().take(300).collect::<String>()));
        match &c {
            Cmd::Rewind { session_id, message_index } => return self.rewind(&session_id.clone(), *message_index),
            Cmd::RewindUndo { session_id } => return self.rewind_undo(&session_id.clone()),
            _ => {}
        }
        // a rewound session: dsh's fork behind it
        if let Some(sid) = c.session_mut() {
            *sid = self.rewinds.behind(sid);
        }
        match c {
            Cmd::ListSessions { limit } => self.list_sessions(limit),
            Cmd::CreateSession { working_dir } => self.create_session(working_dir),
            Cmd::AttachSession { session_id } => self.attach(&session_id),
            Cmd::DetachSession { session_id } => {
                // (off the screen, nobody notes its files)
                if let Some(sess) = self.sessions.get_mut(&session_id) {
                    (sess.noted, sess.asked) = (false, None);
                }
                if let Some(sess) = self.sessions.get_mut(&session_id)
                    && let Some((_, id)) = sess.follow.take()
                {
                    sess.refollow = None;
                    if let Some(m) = &self.mux {
                        m.cancel(&id);
                    }
                }
            }
            Cmd::GetHistory { session_id } => self.history(&session_id),
            Cmd::SendMessage { session_id, content, images } => self.prompt(&session_id, &content, &images, false),
            Cmd::SoftInterrupt { session_id, content, images, .. } => {
                self.steered += 1;
                self.prompt(&session_id, &content, &images, true)
            }
            Cmd::DropUnread { session_id, ids } => self.drop_unread(&session_id, ids),
            Cmd::Cancel { session_id } => self.cancel(&session_id),
            Cmd::PermissionResponse { request_id, decision, .. } => self.decide(&request_id, decision),
            Cmd::Compact { session_id } => self.compact(&session_id),
            Cmd::Rewind { .. } | Cmd::RewindUndo { .. } => {}
            Cmd::SetReasoningEffort { session_id, effort } => self.set_effort(&session_id, &effort),
            Cmd::GetTodoState { session_id } => {
                let state = self.sessions.get(&session_id).and_then(|x| x.conv.todos.clone()).unwrap_or_default();
                self.emit(Ev::TodoState { session_id, state });
            }
            Cmd::RuntimeCommand { session_id, command, .. } => self.runtime(&session_id, &command),
            Cmd::RevokeRule { session_id, rule } => {
                if self.rules.revoke(&session_id, &rule) {
                    self.save_rules();
                }
                self.tell_rules(&session_id);
            }
            Cmd::SetApprovalMode { session_id, mode } => self.set_mode(&session_id, mode),
            Cmd::SnapshotTaken { session_id, n, ok } => self.snapshot_taken(&session_id, n, ok),
            Cmd::ListTools { session_id } => {
                let tools = self.sessions.get(&session_id).map(|x| x.conv.offered.clone()).unwrap_or_default();
                self.emit(Ev::Tools { session_id, tools });
            }
            Cmd::AnswerQuestion { request_id, answer, .. } => self.answer(&request_id, &answer),
            Cmd::SetServers { working_dir } => self.prepare_mcp(Path::new(&working_dir)),
            Cmd::SetModels { plan, build, chosen } => {
                self.picks = Picks { plan, build };
                let live: Vec<String> = self.sessions.iter().filter(|(_, x)| x.live).map(|(k, _)| k.clone()).collect();
                for sid in live {
                    // (only the session on screen: the pick was made there)
                    if chosen && self.sessions.get(&sid).is_some_and(|x| x.follow.is_some() && x.works()) {
                        self.agree(&sid);
                    }
                    self.sync_model(&sid);
                }
            }
        }
    }

    fn list_sessions(&mut self, limit: Option<u32>) {
        match self.call("session/list", json!({"_request": {}})) {
            Ok(v) => {
                let mut sessions: Vec<SessionInfo> = v["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    // (a subagent's session is its agent's business; a fork of the user's has a parent
                    // too, but not this origin)
                    .filter(|i| !i["blank"].as_bool().unwrap_or(false) && i["cwd"].is_string() && i["origin"] != "subagent")
                    .filter_map(session_info)
                    .collect();
                sessions.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));
                if let Some(n) = limit {
                    sessions.truncate(n as usize);
                }
                self.emit(Ev::Sessions { sessions });
            }
            Err(e) => self.error(e),
        }
    }

    fn create_session(&mut self, working_dir: Option<String>) {
        let Some(dir) = working_dir.filter(|d| Path::new(d).is_absolute()) else {
            return self.error("A new session needs the project's folder.");
        };
        self.prepare_mcp(Path::new(&dir));
        let client = self.client.clone();
        let made = client.as_ref().ok_or_else(|| not_running()).and_then(|c| {
            let ws = c.workspace(Path::new(&dir))?;
            c.new_session(&ws)
        });
        let sid = match made {
            Ok(sid) => sid,
            Err(e) => return self.error(format!("Couldn't start a session: {e}")),
        };
        self.say(&format!("session {sid} in {dir}"));
        let sess = self.sessions.entry(sid.clone()).or_default();
        sess.project = Some(PathBuf::from(&dir));
        sess.live = true;
        self.watch.track(&sid, &dir);
        self.sync_preset(&sid);
        self.sync_model(&sid);
        self.follow(&sid);
        self.emit(Ev::Attached { session: SessionInfo { session_id: sid.clone(), title: None, working_dir: Some(dir), status: "idle".into(), updated_at_ms: Some(now_ms()) } });
        self.mcp_ready_to(&sid);
    }

    /// The session as dsh lists it.
    fn listed(&self, sid: &str) -> Result<Option<SessionInfo>, CallError> {
        let v = self.call("session/list", json!({"_request": {}}))?;
        Ok(v["items"].as_array().into_iter().flatten().find(|i| i["sessionId"] == sid).and_then(session_info))
    }

    fn attach(&mut self, sid: &str) {
        let info = match self.listed(sid) {
            Ok(i) => i,
            Err(e) => return self.error(e),
        };
        let Some(mut info) = info else {
            return self.error(format!("DeepSeek Harness has no session {sid}."));
        };
        if let Some(d) = &info.working_dir {
            self.prepare_mcp(Path::new(d));
        }
        let sess = self.sessions.entry(sid.to_string()).or_default();
        sess.opened = true;
        if let Some(d) = &info.working_dir {
            sess.project = Some(PathBuf::from(d));
            self.watch.track(sid, d);
        }
        // a session saved by an earlier dsh (or before this one started) is only on disk: it
        // takes a sandbox once it's live again
        let was_live = self.sessions.get(sid).is_some_and(|x| x.live);
        if let Err(e) = self.resume(sid) {
            return self.error(format!("Couldn't open the session: {e}"));
        }
        // dsh lists a session that isn't live from its saved projections, which a dsh that died
        // may not have written (a title made just before it died is missing): live, it's listed
        // from the session itself
        if !was_live
            && let Ok(Some(now)) = self.listed(sid)
        {
            info = now;
        }
        self.sync_preset(sid);
        self.sync_model(sid);
        self.follow(sid);
        self.emit(Ev::Attached { session: info });
        // the rules kept for it: they hold from now on, so the screen lists them
        self.tell_rules(sid);
        self.tell_helpers(sid);
        self.mcp_ready_to(sid);
    }

    /// The session's "Always allow" rules as they are now.
    fn tell_rules(&self, sid: &str) {
        self.emit(Ev::AlwaysRules { session_id: sid.to_string(), rules: self.rules.rules(sid) });
    }

    /// Opens the session's follow stream (its frames come back as [`In::Frame`]).
    fn follow(&mut self, sid: &str) {
        let Some(m) = &self.mux else { return };
        let args = json!({"request": {
            "address": {"kind": "session", "sessionId": sid},
            "activate": true,
            "assistantStream": true,
            "maxMessages": 200,
            "turnWindow": {"minMessages": 20, "minTurns": 1}
        }});
        let tx = self.tx.clone();
        self.n += 1;
        let (sid2, no) = (sid.to_string(), self.n);
        let opened = m.open_with("session/follow", args, move |msg| tx.send(In::Frame(sid2.clone(), no, msg)).is_ok());
        let sess = self.sessions.entry(sid.to_string()).or_default();
        match opened {
            Ok(id) => {
                sess.follow = Some((no, id));
                sess.refollow = None;
            }
            Err(_) => sess.refollow = Some(Instant::now() + Duration::from_secs(1)),
        }
    }

    fn history(&mut self, sid: &str) {
        let records = match self.records(sid) {
            Ok(r) => r,
            Err(e) => return self.error(format!("Couldn't read the session: {e}")),
        };
        if self.sessions.get_mut(sid).is_some_and(|x| std::mem::take(&mut x.opened)) {
            let messages = self.leftover(sid, &records);
            if !messages.is_empty() {
                self.emit(Ev::Leftover { session_id: sid.to_string(), messages });
            }
        }
        let images: HashMap<String, Image> = conv::picture_ids(&records).into_iter().filter_map(|(id, att)| Some((id, self.picture(sid, &att)?))).collect();
        let mut messages: Vec<HistoryMessage> = conv::history(&records, &images).into_iter().map(|(m, _)| m).collect();
        // the models by the names the user knows; one that isn't in their list any more has none
        for m in &mut messages {
            m.model = m.model.take().and_then(|(provider, id)| models::named(&self.routes, &provider, &id?));
        }
        let inherited = self.settle_inherited(sid, &mut messages);
        if let Some(sess) = self.sessions.get_mut(sid) {
            sess.records = records;
            sess.inherited = inherited;
        }
        self.emit(Ev::History { session_id: sid.to_string(), messages });
    }

    /// A picture dsh keeps for the session.
    fn picture(&self, sid: &str, att: &Value) -> Option<Image> {
        let v = self.call("session/attachment", json!({"request": {"sessionId": sid, "attachment": att}})).ok()?;
        let mime = v.pointer("/attachment/mediaType").and_then(Value::as_str).or_else(|| att["mediaType"].as_str()).unwrap_or("image/png");
        Some((mime.to_string(), v["data"].as_str()?.to_string()))
    }

    /// What the user sent in the session that no agent read: LocalLM quit or died first. dsh has some of
    /// it in its inbox still, and would send it along with the next message. A steer it had taken for its
    /// next step when it was closed is in its log only ([`conv::lost`]).
    fn leftover(&mut self, sid: &str, records: &[Value]) -> Vec<crate::agent::Unread> {
        self.n += 1;
        let v = json!({"unread": sid, "id": format!("unread-{}", self.n)});
        let told = self.gate_no.and_then(|no| self.gate.ask(no, &v, STOP_WITHIN));
        self.say(&format!("{sid}: unread: {told:?}"));
        // (an agent at work reads them itself)
        let Some(queued) = told.as_ref().and_then(|t| t["queued"].as_array()) else { return Vec::new() };
        let mut all = conv::lost(records);
        all.retain(|m| !queued.iter().any(|q| q["id"] == m["id"]));
        all.extend(queued.iter().cloned());
        let (settled, open): (Vec<Value>, Vec<Value>) = all.into_iter().partition(|m| self.settled.contains(&s(m, "id")));
        // (dsh was gone before it heard)
        let again: Vec<String> = settled.iter().map(|m| s(m, "id")).filter(|id| queued.iter().any(|q| q["id"] == **id)).collect();
        if !again.is_empty() {
            self.drop_unread(sid, again);
        }
        open.iter()
            .map(|m| crate::agent::Unread {
                id: s(m, "id"),
                text: conv::text_of(&m["content"]).trim_end().to_string(),
                images: conv::pictures_of(&m["content"]).iter().filter_map(|att| self.picture(sid, att)).collect(),
            })
            .collect()
    }

    fn drop_unread(&mut self, sid: &str, ids: Vec<String>) {
        self.settled.extend(ids.iter().filter(|i| !self.settled.contains(i)).cloned().collect::<Vec<_>>());
        let over = self.settled.len().saturating_sub(SETTLED_KEPT);
        self.settled.drain(..over);
        if let Err(e) = crate::mcp::write_private(&self.settled_path, json!(self.settled).to_string().as_bytes()) {
            eprintln!("dsh: couldn't keep which messages were given back: {e}");
        }
        self.n += 1;
        let v = json!({"drop": sid, "id": format!("drop-{}", self.n), "ids": ids});
        let told = self.gate_no.and_then(|no| self.gate.ask(no, &v, STOP_WITHIN));
        self.say(&format!("{sid}: dropped what was given back: {told:?}"));
    }

    /// Steps of a fork whose command was started in the session it was forked from: how each ended
    /// comes from that session. Those still running come back.
    fn settle_inherited(&mut self, sid: &str, messages: &mut [HistoryMessage]) -> Vec<(String, Background)> {
        let mut said: HashMap<String, HashMap<String, Background>> = HashMap::new();
        let mut open = Vec::new();
        for t in messages.iter_mut().filter_map(|m| m.tool.as_mut()) {
            let Some(bg) = &mut t.background else { continue };
            let Some(owner) = conv::owner_of(&bg.row_id).filter(|o| *o != sid && !o.is_empty()).map(str::to_string) else { continue };
            // (one the fork saw end in the session itself, before the fork, stays as it is)
            if !bg.running() && bg.text != crate::agent::ENDED_WITH_AGENT {
                continue;
            }
            if !said.contains_key(&owner) {
                let of = self.records(&owner).map(|r| conv::backgrounds(&r)).unwrap_or_default();
                said.insert(owner.clone(), of);
            }
            if let Some(end) = said[&owner].get(&bg.row_id).filter(|b| !b.running()) {
                *bg = end.clone();
            }
            if bg.running() {
                open.push((t.id.clone(), bg.clone()));
            }
        }
        open
    }

    /// A fork's inherited commands: once one's row doesn't live any more, the step says how it ended.
    fn watch_inherited(&mut self, rows: &[super::procs::Row]) {
        let now = Instant::now();
        let live = |id: &str| rows.iter().any(|r| r.id == id && r.status.live());
        let due: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, x)| x.inherited.iter().any(|(_, b)| !live(&b.row_id)) && x.looked.is_none_or(|t| now >= t + LOOK_AGAIN))
            .map(|(k, _)| k.clone())
            .collect();
        for sid in due {
            let Some(sess) = self.sessions.get_mut(&sid) else { continue };
            sess.looked = Some(now);
            let mut open = std::mem::take(&mut sess.inherited);
            let owners: HashSet<String> = open.iter().filter(|(_, b)| !live(&b.row_id)).filter_map(|(_, b)| conv::owner_of(&b.row_id).map(str::to_string)).collect();
            let mut said: HashMap<String, Background> = HashMap::new();
            for o in owners {
                said.extend(self.records(&o).map(|r| conv::backgrounds(&r)).unwrap_or_default());
            }
            open.retain(|(call, b)| {
                let Some(end) = said.get(&b.row_id).filter(|e| !e.running()) else { return true };
                self.emit(Ev::ToolBackground { session_id: sid.clone(), call_id: call.clone(), background: end.clone() });
                false
            });
            if let Some(sess) = self.sessions.get_mut(&sid) {
                sess.inherited = open;
            }
        }
    }

    /// The session's events, every page.
    fn records(&mut self, sid: &str) -> Result<Vec<Value>, CallError> {
        let address = json!({"kind": "session", "sessionId": sid});
        let mut records: Vec<Value> = Vec::new();
        let mut before: Option<u64> = None;
        for _ in 0..HISTORY_PAGES {
            let mut req = json!({"address": address, "maxMessages": 500});
            if let Some(b) = before {
                req["beforeSeq"] = json!(b);
            }
            let page = self.call("session/events", json!({"request": req}))?;
            let mut got: Vec<Value> = page["records"].as_array().cloned().unwrap_or_default();
            let first = got.iter().filter_map(|r| r["event"]["seq"].as_u64()).min();
            got.append(&mut records);
            records = got;
            match (page["hasMore"].as_bool(), first) {
                (Some(true), Some(f)) if before != Some(f) => before = Some(f),
                _ => break,
            }
        }
        Ok(records)
    }

    // ------------------------------------------------------------------ rewind

    /// "Rewind": keep the first `keep` messages (the person's and the agent's) of the screen's session `id`. dsh forks the session before the first message taken
    /// back, and the fork stands behind `id` from then on.
    fn rewind(&mut self, id: &str, keep: usize) {
        let refuse = |w: &Self, message: String| {
            w.emit(Ev::Error { code: crate::agent::REWIND_REFUSED.into(), message });
        };
        let sid = self.rewinds.behind(id);
        if self.sessions.get(&sid).is_some_and(|x| x.conv.in_turn) {
            return refuse(self, "Cannot rewind while a turn is processing.".into());
        }
        let records = match self.records(&sid) {
            Ok(r) => r,
            Err(e) => return refuse(self, format!("Couldn't read the session: {e}")),
        };
        let rows = conv::history(&records, &HashMap::new());
        let counted = |m: &HistoryMessage| m.role == "user" || m.role == "assistant";
        let count = rows.iter().filter(|(m, _)| counted(m)).count();
        if keep == 0 || keep > count {
            return refuse(self, format!("Invalid message number: {keep}. Valid range: 1-{count}"));
        }
        let mut seen = 0;
        let Some(first_out) = rows.iter().find(|(m, _)| {
            seen += counted(m) as usize;
            counted(m) && seen > keep
        }) else {
            // all of it kept: nothing to do
            self.emit(Ev::Ok);
            return;
        };
        let Some(at) = conv::fork_boundary(&records, first_out.1) else {
            return refuse(self, "the session can't be cut there".into());
        };
        let fork = match self.call("session/fork", json!({"request": {"sessionId": sid, "atSeq": at}})) {
            Ok(v) => match v["sessionId"].as_str() {
                Some(f) => f.to_string(),
                None => return refuse(self, format!("DeepSeek Harness didn't say which session it made ({v})")),
            },
            Err(e) => return refuse(self, e.to_string()),
        };
        self.say(&format!("rewind {id}: {sid} forked at {at} into {fork}"));
        self.rewinds.rewound.entry(id.to_string()).or_default().push(fork.clone());
        self.save_rewinds();
        self.switch_session(&sid, &fork);
        self.emit(Ev::Ok);
    }

    /// "Undo rewind": the screen's session `id` goes back to the session the last fork was made
    /// from. The fork stays in dsh, left out of the list.
    fn rewind_undo(&mut self, id: &str) {
        let Some(stack) = self.rewinds.rewound.get_mut(id) else { return };
        let Some(fork) = stack.pop() else { return };
        let back = stack.last().cloned().unwrap_or_else(|| id.to_string());
        if stack.is_empty() {
            self.rewinds.rewound.remove(id);
        }
        self.rewinds.undone.insert(fork.clone());
        self.save_rewinds();
        self.say(&format!("undo rewind {id}: back from {fork} to {back}"));
        self.switch_session(&fork, &back);
        self.emit(Ev::Ok);
    }

    /// The screen's session moves from dsh's session `from` to `to`: the follow stream, the
    /// Running list's tracking, the mode, the Always-allow rules and the Think level go with it.
    fn switch_session(&mut self, from: &str, to: &str) {
        let (project, mode, effort) = match self.sessions.get_mut(from) {
            Some(x) => {
                if let Some((_, id)) = x.follow.take()
                    && let Some(m) = &self.mux
                {
                    m.cancel(&id);
                }
                x.refollow = None;
                x.inherited.clear();
                (x.project.clone(), x.mode, x.effort.clone())
            }
            None => (None, ApprovalMode::default(), None),
        };
        let sess = self.sessions.entry(to.to_string()).or_default();
        sess.project = project.clone();
        sess.mode = mode;
        sess.effort = effort;
        sess.selected = None;
        if let Some(d) = &project {
            self.watch.track(to, &d.to_string_lossy());
        }
        let want = self.rules.rules(from);
        for r in self.rules.rules(to) {
            if !want.contains(&r) {
                self.rules.revoke(to, &r);
            }
        }
        for r in want {
            self.rules.add(to, r);
        }
        self.save_rules();
        // a fork is only on disk until it's resumed
        if let Err(e) = self.resume(to) {
            self.error(format!("Couldn't open the session: {e}"));
        }
        self.sync_preset(to);
        self.sync_model(to);
        self.follow(to);
        self.sync_plan_mode(to);
    }

    fn save_rewinds(&self) {
        let text = serde_json::to_string_pretty(&self.rewinds).unwrap_or_default();
        if let Err(e) = crate::mcp::write_private(&self.rewinds_path, text.as_bytes()) {
            eprintln!("dsh: couldn't keep the rewound sessions: {e}");
        }
    }

    fn prompt(&mut self, sid: &str, text: &str, images: &[Image], steer: bool) {
        let mut content = Vec::new();
        if !text.is_empty() {
            content.push(json!({"type": "text", "text": text}));
        }
        for (i, (mime, data)) in images.iter().enumerate() {
            content.push(json!({"type": "image", "mediaType": mime, "data": data, "name": format!("picture-{}.{}", i + 1, mime.rsplit('/').next().unwrap_or("png"))}));
        }
        if content.is_empty() {
            return;
        }
        // under the mode's own sandbox, or not at all
        let sandboxed = self.sessions.get(sid).is_some_and(|x| x.sandbox == Some(preset(x.mode)));
        if !sandboxed && !self.sync_preset(sid) {
            return self.not_sent(sid, steer, "The message wasn't sent, because the sandbox isn't set. Send it again to try once more.");
        }
        if !steer {
            if let Some(x) = self.sessions.get_mut(sid) {
                x.stop_over();
            }
            self.sync_plan_mode(sid);
            // (the screen notes the files before it sends)
            if let Some(x) = self.sessions.get_mut(sid) {
                (x.noted, x.asked) = (true, None);
            }
            self.judge_early(sid);
        }
        // never on another model than the one picked
        if let Err(why) = self.model_or_why(sid) {
            return self.not_sent(sid, steer, why.unwrap_or_else(|| "The message wasn't sent, because the model isn't set. Send it again to try once more.".into()));
        }
        self.agree(sid);
        self.n += 1;
        let id = request_id(self.started_ms, self.n);
        let req = json!({"request": {"requestId": id, "sessionId": sid, "mode": if steer { "steer" } else { "queue" }, "content": content}});
        match self.call("session/prompt", req) {
            Ok(_) => {
                if let Some(x) = self.sessions.get_mut(sid) {
                    x.sent.push((id, steer));
                    if steer {
                        x.steers += 1;
                    } else {
                        x.queued += 1;
                    }
                }
                self.emit(Ev::MessageAccepted { session_id: sid.to_string() });
            }
            Err(e) => self.not_sent(sid, steer, format!("DeepSeek Harness didn't take the message: {e}")),
        }
    }

    /// Stop, the user's or the loop guard's: the session's turn, what it was sent and hasn't read, and
    /// its subagents (`stop` in gate.mjs, which does it in one go). What the agent left running on
    /// purpose stays, with its own Stop in the Running list.
    ///
    /// dsh is told first, and only then does what waits get its no. Its cancel ends every wait of the turn
    /// at once, before it answers (gate.mjs then forgets those requests), so whatever the turn waited for,
    /// it ends as stopped. The other way round a no was an answer like any other: a plan's ended the turn
    /// by itself, as if it had finished, and a card's sent the model on. Both go on the gate's own socket,
    /// where that order holds even if dsh stands still.
    ///
    /// The loop waits for dsh meanwhile, so nothing is allowed in between; what comes late finds
    /// nothing waiting.
    fn cancel(&mut self, sid: &str) {
        let Some(x) = self.sessions.get_mut(sid) else { return self.unread(sid, 0, false) };
        if x.compacting && !x.works() {
            // only the compaction: subagents go on, and what waits stays
            if let Err(e) = self.dsh_cancel(sid) {
                self.error(format!("Couldn't stop the compaction: {e}"));
            }
            return self.unread(sid, 0, false);
        }
        x.stopped = x.works();
        x.stop_turn = None;
        self.n += 1;
        let id = format!("stop-{}", self.n);
        let sent = std::mem::take(&mut x.sent);
        let take: Vec<&str> = sent.iter().map(|t| t.0.as_str()).collect();
        let v = json!({"stop": sid, "id": id, "take": take, "also": self.rewinds.before(sid)});
        x.taking.push((id, sent));
        let shots = self.take_shots(|x| x.session == sid);
        match self.gate_no.and_then(|no| self.gate.ask(no, &v, STOP_WITHIN)) {
            Some(a) => self.stop_answered(sid, &a),
            None => {
                self.say(&format!("{sid}: stop: no answer"));
                if let Some(x) = self.sessions.get_mut(sid) {
                    x.stop_by = Some(Instant::now() + STOP_GRACE);
                }
            }
        }
        for e in self.take_early(|e| e.session == sid) {
            self.gate.send(e.gate, &json!({"id": e.req["id"], "allow": false, "reason": STOPPED}));
        }
        let looking: Vec<String> = self.looking.iter().filter(|(_, s)| *s == sid).map(|(id, _)| id.clone()).collect();
        for id in looking {
            self.looking.remove(&id);
            if let Some(no) = self.gate_no {
                self.gate.send(no, &json!({"id": id, "allow": false, "reason": STOPPED}));
            }
        }
        let keys: Vec<String> = self.waiting.iter().filter(|(_, w)| w.session == sid).map(|(k, _)| k.clone()).collect();
        for k in keys {
            if let Some(w) = self.waiting.remove(&k) {
                self.gate.send(w.gate, &json!({"id": w.id, "allow": false, "reason": STOPPED}));
            }
        }
        let keys: Vec<String> = self.asking.iter().filter(|(_, a)| a.session == sid).map(|(k, _)| k.clone()).collect();
        for k in keys {
            if let Some(a) = self.asking.remove(&k) {
                self.gate.send(a.gate, &json!({"id": a.id, "dismissed": true}));
            }
        }
        for c in shots {
            plan::reply(&c, crate::shot::STOPPED, true);
        }
        self.panel_calls.retain(|p| p.session != sid);
        if self.sessions.get(sid).is_some_and(|x| x.stop_by.is_none()) {
            self.sync_plan_mode(sid);
        }
    }

    /// dsh's own cancel: the turn or the compaction, nothing else.
    fn dsh_cancel(&self, sid: &str) -> Result<Value, CallError> {
        let c = self.client.as_ref().ok_or_else(not_running)?;
        inner(c.call("session/cancel", json!({"request": {"sessionId": sid}}), STOP_WITHIN)?)
    }

    /// The gate stopped the session: which turn that was, and what of the user's the model never had.
    fn stop_answered(&mut self, sid: &str, a: &Value) {
        self.say(&format!("{sid}: stopped: {a}"));
        let failed = a["error"].as_str().map(str::to_string);
        let Some(x) = self.sessions.get_mut(sid) else { return };
        x.stop_by = None;
        let Some(i) = x.taking.iter().position(|t| a["id"] == *t.0) else { return };
        let taken = x.taking.remove(i).1;
        if let Some(why) = failed {
            // (dsh isn't as the gate knows it: at least the turn is stopped; its queue stays dsh's)
            x.sent.splice(0..0, taken);
            self.say(&format!("{sid}: the gate couldn't stop it: {why}"));
            if let Err(e) = self.dsh_cancel(sid) {
                self.error(format!("Couldn't stop the task: {e}"));
            }
            return self.unread(sid, 0, false);
        }
        let unread: Vec<&(String, bool)> = taken.iter().filter(|(id, _)| a["unread"].as_array().is_some_and(|u| u.iter().any(|i| i == id))).collect();
        let steers = unread.iter().filter(|t| t.1).count();
        let first = unread.len() > steers;
        x.steers = x.steers.saturating_sub(steers);
        x.stop_turn = a["turn"].as_u64();
        // no turn was open: none ends as stopped, not even for the message that was to start one
        let never = x.stop_turn.is_none() && first;
        x.stopped = x.stop_turn.is_some();
        if never {
            x.queued = x.queued.saturating_sub(1);
        }
        self.unread(sid, steers, first);
        if never {
            self.emit(Ev::TurnDone { session_id: sid.to_string(), success: Some(false), stop_reason: Some(StopReason::Interrupted) });
        }
    }

    fn unread(&self, sid: &str, steers: usize, first: bool) {
        self.emit(Ev::Unread { session_id: sid.to_string(), steers, first, seen: self.steered });
    }

    /// The subagents at work changed: the Running list and the session they work for hear of it.
    fn helpers_at_work(&mut self, v: &Value) {
        let was = std::mem::replace(&mut self.helpers, Helper::list(v));
        let gone = v["gone"]["id"].as_str().map(|id| {
            let how = match v["gone"]["how"].as_str() {
                Some("stopped") => Status::Stopped,
                Some("failed") => Status::Failed,
                _ => Status::Exited(None),
            };
            (id.to_string(), how)
        });
        if let Some((id, _)) = &gone {
            self.helper_calls.retain(|k, _| k.0 != *id);
            // (its card has nobody to answer to any more)
            self.waiting.retain(|_, w| w.req["sessionId"] != **id);
        }
        self.watch.helpers(self.helpers.clone(), gone);
        let roots: BTreeSet<String> = was.iter().chain(&self.helpers).map(|h| h.root.clone()).collect();
        for sid in roots {
            self.tell_helpers(&sid);
        }
    }

    fn tell_helpers(&self, sid: &str) {
        let helpers = self.helpers.iter().filter(|h| h.root == sid).cloned().collect();
        self.emit(Ev::Helpers { session_id: sid.to_string(), helpers });
    }

    /// How a subagent's call that had a card ended.
    fn helper_result(&mut self, v: &Value) {
        let Some((sid, name)) = self.helper_calls.remove(&(s(v, "sessionId"), s(v, "callId"))) else { return };
        let text = s(v, "text");
        let error = (v["error"] == true).then(|| text.clone());
        self.emit(Ev::ToolDone { session_id: sid, call_id: s(v, "callId"), name, output: if error.is_some() { String::new() } else { text }, error });
    }

    /// The gate's yes to a call that had a card. A subagent's is told how it ends.
    fn allow(&mut self, w: &Waiting) {
        let own = s(&w.req, "sessionId");
        let helper = own != w.session;
        if let (true, Some(c)) = (helper, &w.call_id) {
            self.helper_calls.insert((own, c.clone()), (w.session.clone(), conv::screen_tool(&w.tool).to_string()));
        }
        self.gate.send(w.gate, &json!({"id": w.id, "allow": true, "tell": helper}));
    }

    /// The subagents a Stop ended are gone. If the turn ended before them, the review waited.
    fn helpers_gone(&mut self, sid: &str) {
        let Some(x) = self.sessions.get_mut(sid).filter(|x| !x.helpers.is_empty() && !x.works()) else { return };
        (x.noted, x.asked) = (false, None);
        x.helpers.clear();
        self.emit(Ev::HelpersDone { session_id: sid.to_string() });
    }

    /// Turns dsh didn't answer Stop for, and that didn't end since: it's asked once more, and ended if
    /// it still says nothing. Otherwise the screen would say "stopping" for good.
    fn stops_unanswered(&mut self, now: Instant) {
        let due: Vec<String> = self.sessions.iter().filter(|(_, x)| x.stop_by.is_some_and(|t| now >= t)).map(|(k, _)| k.clone()).collect();
        for sid in due {
            // (the stop itself lies in dsh's socket: it's done first once dsh goes on)
            self.n += 1;
            let ping = json!({"ping": true, "id": format!("ping-{}", self.n)});
            if self.gate_no.is_some_and(|no| self.gate.ask(no, &ping, STOP_AGAIN).is_none()) {
                self.watch.stop_dsh(DIDNT_STOP);
                return self.down(DownReason::Exited, DIDNT_STOP.into());
            }
            if let Some(x) = self.sessions.get_mut(&sid) {
                x.stop_by = None;
            }
        }
    }

    fn compact(&mut self, sid: &str) {
        let sid2 = sid.to_string();
        self.agree(sid);
        if let Some(x) = self.sessions.get_mut(sid) {
            x.compacting = true;
        }
        self.emit(Ev::SessionStatus { session_id: sid.to_string(), status: "compacting".into() });
        self.call_later("commands/execute", json!({"agentId": sid, "line": "/compact", "submittedAttachments": []}), COMPACT, move |w, r| {
            if let Some(x) = w.sessions.get_mut(&sid2) {
                x.compacting = false;
            }
            let message = match r {
                Ok(v) => {
                    let text = v.pointer("/result/text").and_then(Value::as_str).unwrap_or_default().to_string();
                    match v.pointer("/result/kind").and_then(Value::as_str) {
                        // (no summary was made: there's no end to wait for)
                        Some("success") if text.starts_with("No compactable") => "Cannot compact: Nothing to compact yet.".into(),
                        Some("success") => text,
                        _ => format!("Cannot compact: {}", if text.is_empty() { "DeepSeek Harness refused." } else { &text }),
                    }
                }
                Err(e) => format!("Cannot compact: {e}"),
            };
            w.emit(Ev::Compacted { session_id: sid2, message });
        });
    }

    fn set_effort(&mut self, sid: &str, effort: &str) {
        self.sessions.entry(sid.to_string()).or_default().effort = Some(effort.to_string());
        if !self.sync_model(sid) {
            return;
        }
        // the level stays the screen's choice, also for a model that has none or a nearer one
        let r = self.sessions.get(sid).and_then(|x| x.selected.clone());
        self.emit(Ev::ModelInfo {
            session_id: sid.to_string(),
            provider: r.as_ref().map(|r| r.0.clone()),
            model: r.map(|r| r.1),
            reasoning_effort: Some(effort.to_string()),
        });
    }

    /// dsh's model for the session: the one of its mode, at the screen's Think level (or the
    /// nearest the model has). dsh reads it at each step, so a change counts from the next one.
    /// False, with the reason told, when it couldn't be set: then nothing may be sent.
    fn sync_model(&mut self, sid: &str) -> bool {
        let Some(sess) = self.sessions.get(sid) else { return true };
        let want = match self.picks.route(&self.routes, sess.mode) {
            Ok(r) => r.clone(),
            // (the screen says it above the composer; `model_or_why` tells it when it's in the way)
            Err(_) => return false,
        };
        let level = sess.effort.as_deref().map_or(Effort::High, screen_level);
        let effort = want.effort(level);
        let next = (want.provider.clone(), want.model.clone(), effort.clone());
        if sess.selected.as_ref() == Some(&next) {
            return true;
        }
        let mut req = json!({"sessionId": sid, "provider": want.provider, "model": want.model});
        if let Some(e) = &effort {
            req["reasoningEffort"] = json!(e);
        }
        if let Err(e) = self.call("session/selectModel", json!({"request": req})) {
            self.error(format!("Couldn't switch to {}: {e}", want.name));
            return false;
        }
        self.say(&format!("{sid}: model {}/{} {effort:?}", want.provider, want.model));
        if let Some(x) = self.sessions.get_mut(sid) {
            x.selected = Some(next);
        }
        true
    }

    /// The user acts in the session: what they send goes to the model of its mode.
    fn agree(&mut self, sid: &str) {
        if let Some(x) = self.sessions.get_mut(sid) {
            x.agreed = self.picks.route(&self.routes, x.mode).ok().map(|r| r.profile.clone());
        }
    }

    /// `sync_model`, for something that can't go on without the model: why when it's missing
    /// (`None`: the screen was told already).
    fn model_or_why(&mut self, sid: &str) -> Result<(), Option<String>> {
        if let Some(e) = self.sessions.get(sid).and_then(|x| self.picks.route(&self.routes, x.mode).err()) {
            return Err(Some(e));
        }
        if self.sync_model(sid) { Ok(()) } else { Err(None) }
    }

    /// A request dsh is about to send to a model ([`models::may_send`]).
    fn model_request(&mut self, no: u64, v: &Value) {
        let id = s(v, "id");
        let (provider, model, purpose) = (s(v, "provider"), s(v, "model"), s(v, "purpose"));
        let own_id = s(v, "sessionId");
        let owner = self.owner(v);
        let q = models::Request { provider: &provider, model: &model, purpose: &purpose, own: owner.as_deref() == Some(own_id.as_str()) };
        let may = match owner.as_ref().and_then(|o| self.sessions.get(o)) {
            Some(x) => {
                let want = self.picks.route(&self.routes, x.mode).ok();
                let agreed = want.is_some_and(|w| x.agreed.as_ref() == Some(&w.profile));
                models::may_send(&q, &self.routes, want, agreed, x.conv.answered.as_ref())
            }
            // a session the screen doesn't have open: only what every mode would use, and nothing
            // elsewhere
            None => [ApprovalMode::Plan, ApprovalMode::Ask]
                .into_iter()
                .try_for_each(|m| models::may_send(&q, &self.routes, self.picks.route(&self.routes, m).ok(), false, None)),
        };
        // the summary the last model makes so that the next one can take the conversation
        if let (Ok(()), Some(o), "compaction") = (&may, &owner, purpose.as_str())
            && let Some(x) = self.sessions.get(o)
            && let Ok(next) = self.picks.route(&self.routes, x.mode)
            && (next.provider != provider || next.model != model)
        {
            let by = self.routes.iter().find(|r| r.provider == provider && r.model == model).map_or(model.as_str(), |r| r.name.as_str());
            self.emit(Ev::ModelNote {
                session_id: o.clone(),
                text: format!("The conversation so far is too long for {} ({} tokens), so {by} is summarizing it first.", next.name, thousands(next.context)),
            });
        }
        match may {
            Ok(()) => {
                let route = self.routes.iter().find(|r| r.provider == provider && r.model == model);
                let key = route.and_then(|r| r.key.as_ref());
                let mut a = json!({"id": id, "allow": true});
                if route.is_some_and(|r| r.pictures.is_some()) {
                    // (gate.mjs gives it back if the model fails: `failed`)
                    a["log"] = json!(crate::glimmer::log_end());
                }
                if let Some(k) = key {
                    a["key"] = k.for_gate();
                }
                self.gate.send(no, &a);
            }
            Err(why) => {
                self.say(&format!("model request refused ({purpose}): {why}"));
                let mut a = json!({"id": id, "allow": false, "reason": why});
                // a step prepared before a switch: gate.mjs takes it again with the model in use now
                let want = owner.as_ref().and_then(|o| self.sessions.get(o)).and_then(|x| self.picks.route(&self.routes, x.mode).ok());
                if let Some(w) = want.filter(|w| purpose.is_empty() && (w.provider != provider || w.model != model)) {
                    a["now"] = json!({"provider": w.provider, "model": w.model});
                }
                self.gate.send(no, &a);
            }
        }
    }

    fn runtime(&mut self, sid: &str, command: &str) {
        if command != "context" {
            self.emit(Ev::Ok);
            return;
        }
        // what `agent::read_context` reads: the last call's size, and calls that never finished
        let sess = self.sessions.get(sid);
        let used = sess.and_then(|x| x.conv.used);
        let open: Vec<HistoryTool> = sess.map(|x| conv::unfinished(&x.records)).unwrap_or_default();
        let mut messages = Vec::new();
        if let Some((prompt, output)) = used {
            messages.push(json!({"role": "assistant", "content": [], "token_usage": {"prompt_tokens": prompt, "output_tokens": output}}));
        }
        if !open.is_empty() {
            let blocks: Vec<Value> = open.iter().map(|t| json!({"type": "tool_use", "id": t.id, "name": t.name, "input": t.input})).collect();
            messages.push(json!({"role": "assistant", "content": blocks}));
        }
        self.emit(Ev::RuntimeCommandResult { session_id: sid.to_string(), command: "context".into(), data: json!({"messages": messages, "estimated": self.sessions.get(sid).is_some_and(|x| x.conv.estimated)}), message: String::new() });
    }

    fn set_mode(&mut self, sid: &str, mode: ApprovalMode) {
        let sess = self.sessions.entry(sid.to_string()).or_default();
        let was = sess.mode;
        sess.mode = mode;
        // (the user's own change in a task they started; opening a session sends its mode too)
        if was != mode && sess.works() && sess.agreed.is_some() {
            self.agree(sid);
        }
        self.say(&format!("{sid}: mode {} -> {}", was.key(), mode.key()));
        self.sync_preset(sid);
        self.sync_model(sid);
        self.sync_plan_mode(sid);
        // (nothing waits for a snapshot in another mode)
        if mode != ApprovalMode::Review {
            self.judge_early(sid);
        }
        // a card still up asked under the mode before: Plan asks about next to nothing, so it's
        // judged again
        if mode == ApprovalMode::Plan {
            let up: Vec<String> = self.waiting.iter().filter(|(_, w)| w.session == sid).map(|(k, _)| k.clone()).collect();
            for w in up.iter().filter_map(|k| self.waiting.remove(k)).collect::<Vec<_>>() {
                if w.escalation { self.escalation(w.gate, &w.req) } else { self.pre_tool(w.gate, &w.req) }
            }
        }
    }

    /// Whether a subagent that was let change something in this turn is still at it.
    fn helpers_work(&self, sid: &str) -> bool {
        let Some(x) = self.sessions.get(sid).filter(|x| !x.helpers.is_empty()) else { return false };
        match self.call("session/list", json!({"_request": {}})) {
            Ok(v) => v["items"].as_array().into_iter().flatten().any(|i| i["running"] == true && i["sessionId"].as_str().is_some_and(|s| x.helpers.contains(s))),
            // (can't tell: the snapshot there stays)
            Err(_) => true,
        }
    }

    fn take_early(&mut self, pick: impl Fn(&Early) -> bool) -> Vec<Early> {
        let (out, keep) = std::mem::take(&mut self.early).into_iter().partition(|e| pick(e));
        self.early = keep;
        out
    }

    /// What waited for a snapshot is judged now, as if it had just come.
    fn judge_early(&mut self, sid: &str) {
        for e in self.take_early(|e| e.session == sid) {
            self.pre_tool(e.gate, &e.req);
        }
    }

    /// The screen's word on a snapshot asked for. One from before the last turn's end says nothing
    /// about now: that turn's review took it.
    fn snapshot_taken(&mut self, sid: &str, n: u64, ok: bool) {
        let Some(x) = self.sessions.get_mut(sid).filter(|x| x.asked == Some(n)) else { return };
        x.asked = None;
        x.noted = ok;
        self.say(&format!("{sid}: snapshot {n}: {ok}"));
        if ok {
            return self.judge_early(sid);
        }
        for e in self.take_early(|e| e.session == sid) {
            self.gate.send(e.gate, &json!({"id": e.req["id"], "allow": false, "reason": NO_SNAPSHOT}));
        }
    }

    /// Asks the screen to note the files for what waits.
    fn need_snapshot(&mut self, sid: &str) {
        self.n += 1;
        let n = self.n;
        if let Some(x) = self.sessions.get_mut(sid) {
            x.asked = Some(n);
        }
        self.say(&format!("{sid}: needs snapshot {n}"));
        if !self.emit(Ev::SnapshotNeeded { session_id: sid.to_string(), n }) {
            for e in self.take_early(|e| e.session == sid) {
                self.gate.send(e.gate, &json!({"id": e.req["id"], "allow": false, "reason": CLOSED}));
            }
        }
    }

    /// Makes the session live in dsh if it isn't yet (see [`Client::resume`]).
    fn resume(&mut self, sid: &str) -> Result<(), CallError> {
        if self.sessions.get(sid).is_some_and(|x| x.live) {
            return Ok(());
        }
        let c = self.client.as_ref().ok_or_else(not_running)?;
        c.resume(sid)?;
        self.say(&format!("{sid}: resumed"));
        self.sessions.entry(sid.to_string()).or_default().live = true;
        Ok(())
    }

    /// dsh's sandbox, as the session's mode says. `false` if dsh didn't take it (the screen is
    /// told): nothing is sent to the session until it does ([`Self::prompt`]).
    fn sync_preset(&mut self, sid: &str) -> bool {
        let Some(x) = self.sessions.get_mut(sid) else { return false };
        let want = preset(x.mode);
        // (an answer lost on the way may leave either)
        x.sandbox = None;
        match self.client.as_ref().map(|c| c.set_preset(sid, want)) {
            Some(Ok(_)) => {
                if let Some(x) = self.sessions.get_mut(sid) {
                    x.sandbox = Some(want);
                }
                true
            }
            Some(Err(e)) => {
                self.error(format!("Couldn't set the sandbox: {e}"));
                false
            }
            None => false,
        }
    }

    /// A message dsh didn't get: the screen's turn ends (a steer's turn goes on).
    fn not_sent(&self, sid: &str, steer: bool, why: impl std::fmt::Display) {
        self.emit(Ev::Error { code: crate::agent::NOT_SENT.into(), message: why.to_string() });
        if !steer {
            self.emit(Ev::TurnDone { session_id: sid.to_string(), success: Some(false), stop_reason: None });
        }
    }

    /// dsh's plan mode, as the session's mode says. dsh switches between turns at once, and during
    /// a turn from its next step. Not while a plan review waits and the mode isn't Plan: approving
    /// the plan leaves plan mode, and any other answer syncs again.
    fn sync_plan_mode(&mut self, sid: &str) {
        let reviewing = self.asking.values().any(|a| a.session == sid && a.plan);
        let Some(sess) = self.sessions.get(sid) else { return };
        let want = sess.mode == ApprovalMode::Plan;
        if sess.conv.plan_mode.unwrap_or(false) == want || (reviewing && !want) {
            return;
        }
        let line = if want { "/plan" } else { "/plan off" };
        match self.call("commands/execute", json!({"agentId": sid, "line": line, "submittedAttachments": []})) {
            Ok(v) if v.pointer("/result/kind").and_then(Value::as_str) == Some("error") => {
                self.say(&format!("{line}: {}", v.pointer("/result/text").and_then(Value::as_str).unwrap_or("")));
            }
            Ok(_) => {
                if let Some(x) = self.sessions.get_mut(sid) {
                    x.conv.plan_mode = Some(want);
                }
            }
            Err(e) => self.say(&format!("{line}: {e}")),
        }
    }

    // ------------------------------------------------------------------ streams

    fn frame(&mut self, sid: &str, no: u64, m: StreamMsg) {
        let Some(sess) = self.sessions.get_mut(sid) else { return };
        if sess.follow.as_ref().map(|f| f.0) != Some(no) {
            return;
        }
        let v = match m {
            StreamMsg::Item(v) => v,
            StreamMsg::Error(_) | StreamMsg::End => {
                sess.follow = None;
                sess.refollow = Some(Instant::now() + Duration::from_secs(1));
                return;
            }
        };
        if self.log {
            let what = match v["type"].as_str() {
                Some("event") => format!("event {} {}", v.pointer("/event/seq").unwrap_or(&Value::Null), v.pointer("/event/type").and_then(Value::as_str).unwrap_or("?")),
                Some("assistant-stream") => format!("stream {}", v.pointer("/frame/type").and_then(Value::as_str).unwrap_or("?")),
                t => t.unwrap_or("?").to_string(),
            };
            if !what.ends_with("stream chunk") {
                let t = v.pointer("/event/type").and_then(Value::as_str).unwrap_or("");
                let data = if matches!(t, "user/message" | "agent/inbox/spliced" | "agent/inbox/queued" | "turn/end" | "turn/start") || t.starts_with("agent/inbox") {
                    v.pointer("/event/data").map(|d| d.to_string().chars().take(300).collect::<String>()).unwrap_or_default()
                } else {
                    String::new()
                };
                eprintln!("[dsh-backend] {sid}: {what} {data}");
            }
        }
        let mut out = Vec::new();
        let noted = sess.conv.frame(sid, &v, &mut out);
        // (frames from before the Stop may still come: the stopped turn's own start isn't another's)
        let another = noted.turn_started && sess.stop_turn.is_some_and(|t| noted.turn > t);
        if noted.turn_ended || another {
            sess.stop_over();
        }
        if noted.turn_started {
            sess.failing = None;
            if sess.queued > 0 {
                sess.queued -= 1;
            } else if sess.steers > 0 {
                sess.steers -= 1;
                out.push(Ev::SoftInterruptInjected { session_id: sid.to_string(), content: None, point: "turn_start".into() });
            } else {
                // dsh's own: a subagent's result, a goal's next round
                out.push(Ev::SoftInterruptInjected { session_id: sid.to_string(), content: None, point: "turn_start".into() });
            }
        }
        if noted.steered && sess.steers > 0 {
            sess.steers -= 1;
            out.push(Ev::SoftInterruptInjected { session_id: sid.to_string(), content: None, point: "step".into() });
        }
        // the loop guard: a call that worked ends a streak
        let mut stuck = None;
        for (tool, err, input, together) in &noted.ended {
            if tool == "terminal_send"
                && let Some(l) = self.lines.get_mut(&s(input, "sessionId"))
            {
                l.ended(err.is_none());
            }
            let Some(err) = err else {
                sess.failing = None;
                continue;
            };
            let key = format!("{tool}\u{1}{err}\u{1}{}", if matches!(tool.as_str(), "bash" | "pwsh") { input["command"].as_str().unwrap_or("") } else { "" });
            let n = match &sess.failing {
                // (searches asked at once all fail alike when the service is down: that's one try)
                Some((k, n)) if *k == key && *together && tool.starts_with("web_") => *n,
                Some((k, n)) if *k == key => n + 1,
                _ => 1,
            };
            sess.failing = Some((key, n));
            if n >= STUCK_AFTER {
                stuck = Some((tool.clone(), n));
            }
        }
        let ended = noted.turn_ended;
        // (asked of dsh only when a subagent was let change something since the last snapshot)
        let helpers = ended && self.sessions[sid].mode == ApprovalMode::Review && self.helpers_work(sid);
        if helpers {
            self.emit(Ev::HelpersWork { session_id: sid.to_string() });
        }
        for e in out {
            self.emit(e);
        }
        if let Some((tool, n)) = stuck {
            self.stuck(sid, &tool, n);
        }
        if ended {
            self.close_shots(|x| x.session == sid, crate::shot::ENDED);
            self.panel_calls.retain(|p| p.session != sid);
        }
        if ended && let Some(x) = self.sessions.get_mut(sid) {
            x.failing = None;
            x.queued = 0;
            if !helpers {
                (x.noted, x.asked) = (false, None);
                x.helpers.clear();
            }
            let more = !helpers && self.early.iter().any(|e| e.session == sid);
            // a stopped turn hands dsh's own notes back to the head of its queue, where each would
            // get a turn of its own before the person's next message: they're stale now
            let stale = x.conv.stale();
            for id in stale {
                let r = self.call("session/updateQueue", json!({"request": {"sessionId": sid, "itemId": id, "action": {"kind": "remove"}}}));
                self.say(&format!("{sid}: dropped dsh's note {id} from the queue: {}", r.map(|_| "ok".to_string()).unwrap_or_else(|e| e.to_string())));
            }
            // a subagent's call waits still: the snapshot asked for was the ended turn's
            if more {
                self.need_snapshot(sid);
            }
        }
    }

    /// The loop guard: the same call failed the same way [`STUCK_AFTER`] times in a row.
    fn stuck(&mut self, sid: &str, tool: &str, n: usize) {
        if let Some(x) = self.sessions.get_mut(sid) {
            x.failing = None;
        }
        // named as the screen names it
        let what = match tool {
            "todo_write" => "the plan update".to_string(),
            "bash" | "pwsh" => "the command".to_string(),
            "edit" | "write" | "apply_patch" | "str_replace_editor" => "the edit".to_string(),
            t => format!("the {} call", conv::screen_tool(t)),
        };
        self.say(&format!("{sid}: stuck on {tool} ({n} times)"));
        self.emit(Ev::TurnStopped {
            session_id: sid.to_string(),
            reason: StopReason::Failure,
            message: format!("Stopped: {what} failed {n} times in a row with the same error, so the agent was stuck in a loop."),
        });
        self.cancel(sid);
    }

    // ------------------------------------------------------------------ MCP

    /// dsh's servers for the project the screen opens, or that of a session it makes or opens. Their state is told
    /// again once dsh has taken the change in.
    fn prepare_mcp(&mut self, dir: &Path) {
        match self.mcp.prepare(Some(dir)) {
            Ok(true) => {
                self.say(&format!("mcp: servers set for {}", dir.display()));
                self.mcp_ready = None;
            }
            Ok(false) => {}
            Err(e) => eprintln!("dsh: couldn't set the MCP servers: {e}"),
        }
    }

    /// Opens dsh's `mcpManager/watch` stream (its frames come back as [`In::Servers`]).
    fn watch_servers(&mut self) {
        self.servers_retry = None;
        let Some(m) = &self.mux else { return };
        self.n += 1;
        let no = self.n;
        let tx = self.tx.clone();
        match m.open_with("mcpManager/watch", json!({}), move |msg| tx.send(In::Servers(no, msg)).is_ok()) {
            Ok(id) => self.servers_watch = Some((no, id)),
            Err(e) => {
                self.say(&format!("mcpManager/watch: {e}"));
                self.servers_retry = Some(Instant::now() + Duration::from_secs(2));
            }
        }
    }

    /// The servers' state, the whole list each time: once none of ours is still starting, the
    /// screen hears how many tools they offer and which failed ([`Ev::McpReady`]).
    fn servers_frame(&mut self, no: u64, m: StreamMsg) {
        if self.servers_watch.as_ref().map(|w| w.0) != Some(no) {
            return;
        }
        let list = match m {
            StreamMsg::Item(v) => {
                self.watch.rescan();
                v
            }
            StreamMsg::Error(_) | StreamMsg::End => {
                self.servers_watch = None;
                self.servers_retry = Some(Instant::now() + Duration::from_secs(2));
                return;
            }
        };
        let given = self.mcp.servers();
        let mut settled = true;
        let mut tools = 0;
        let mut failed: Vec<String> = self.mcp.left_out().into_iter().map(|(n, _)| n).collect();
        let mut listed = Vec::new();
        for s in list.as_array().into_iter().flatten() {
            let name = s["name"].as_str().unwrap_or_default();
            let Some(g) = given.get(name) else { continue };
            listed.push(name.to_string());
            let state = s.pointer("/status/state").and_then(Value::as_str).unwrap_or_default();
            if self.log {
                eprintln!("[dsh-backend] mcp {name}: {}", s["status"]);
            }
            match state {
                "connected" if name != plan::SERVER => tools += s.pointer("/status/toolCount").and_then(Value::as_u64).unwrap_or(0) as usize,
                "connected" | "disabled" | "closed" => {}
                "connecting" | "reconnecting" => settled = false,
                // failed, or waiting for a credential or a sign-in
                _ if name == plan::SERVER => eprintln!("dsh: LocalLM's own MCP server didn't start ({}): no screenshots", s["status"]),
                _ => failed.push(match &g.origin {
                    Origin::User(n) | Origin::Project(n) => n.clone(),
                    Origin::Panel => name.to_string(),
                }),
            }
        }
        // a server given a moment ago that dsh hasn't taken in yet
        if given.iter().any(|(n, g)| !g.stopped && !listed.contains(n)) {
            settled = false;
        }
        if !settled {
            return;
        }
        failed.sort();
        let now = Some((tools, failed));
        if self.mcp_ready != now {
            self.mcp_ready = now;
            let open: Vec<String> = self.sessions.keys().cloned().collect();
            for sid in open {
                self.mcp_ready_to(&sid);
            }
        }
    }

    /// Tells the screen the servers' state for a session, once they settled.
    fn mcp_ready_to(&self, sid: &str) {
        if let Some((tool_count, failed_servers)) = &self.mcp_ready {
            self.emit(Ev::McpReady { session_id: sid.to_string(), tool_count: *tool_count, failed_servers: failed_servers.clone() });
        }
    }

    /// A call the gate let through: a screenshot is kept until LocalLM's own server asks for it.
    fn let_through(&mut self, session: &str, tool: &str, call_id: Option<String>, input: &Value) {
        if tool == shot_tool() {
            self.panel_calls.retain(|p| p.at.elapsed() < Duration::from_secs(600));
            self.panel_calls.push(PanelCall { session: session.to_string(), call_id, input: input.clone(), at: Instant::now() });
        }
        if tool == "terminal_send" {
            self.lines.entry(s(input, "sessionId")).or_default().sent(input["text"].as_str().unwrap_or_default(), policy::submits(input));
        }
    }

    /// A call of LocalLM's own MCP server: a screenshot the gate let through is taken on a thread
    /// of its own (the desktop may ask the user first) and answered when it's done, or when its
    /// turn ends or is stopped first. Anything else is refused.
    fn on_panel(&mut self, ask: gate::PanelAsk) {
        if ask.tool != plan::SHOT_TOOL {
            plan::reply(&ask.conn, &format!("There is no tool called {} here.", ask.tool), true);
            return;
        }
        let at = (0..self.panel_calls.len()).find(|&i| self.panel_calls[i].input == ask.input).or_else(|| (self.panel_calls.len() == 1).then_some(0));
        let Some(i) = at else {
            self.say("screenshot: no call the gate let through matches: refused");
            plan::reply(&ask.conn, plan::UNMATCHED, true);
            return;
        };
        let p = self.panel_calls.remove(i);
        self.say(&format!("screenshot on {:?} of {}", p.call_id, p.session));
        self.shots.retain(|x| x.conn.lock().is_ok_and(|c| c.is_some()));
        let (cancel, conn) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Some(ask.conn))));
        self.shots.push(Shooting { session: p.session, cancel: cancel.clone(), conn: conn.clone() });
        let input = ask.input;
        let _ = std::thread::Builder::new().name("screenshot".into()).spawn(move || {
            let (text, error) = crate::shot::take(&input, &cancel, p.call_id.as_deref());
            if let Some(c) = conn.lock().unwrap_or_else(|e| e.into_inner()).take() {
                plan::reply(&c, &text, error);
            }
        });
    }

    /// Ends the screenshots `pick` selects that are still being taken: their calls end with `why`.
    fn close_shots(&mut self, pick: impl Fn(&Shooting) -> bool, why: &str) {
        for c in self.take_shots(pick) {
            plan::reply(&c, why, true);
        }
    }

    /// Stops taking those screenshots; their calls still wait for an answer, on what comes back.
    fn take_shots(&mut self, pick: impl Fn(&Shooting) -> bool) -> Vec<Stream> {
        let mut taken = Vec::new();
        self.shots.retain(|x| {
            let mut conn = x.conn.lock().unwrap_or_else(|e| e.into_inner());
            if conn.is_some() && pick(x) {
                x.cancel.store(true, Ordering::Relaxed);
                taken.extend(conn.take());
            }
            conn.is_some()
        });
        taken
    }

    // ------------------------------------------------------------------ the gate

    fn gate_msg(&mut self, no: u64, m: gate::Msg) {
        match m {
            gate::Msg::Up => {
                self.say(&format!("gate {no} up"));
                if self.gate_no.is_none() || self.phase != Phase::Up {
                    self.gate_no = Some(no);
                }
            }
            gate::Msg::Closed => {
                if self.gate_no == Some(no) {
                    self.gate_no = None;
                    self.waiting.clear();
                    self.asking.clear();
                    self.early.clear();
                    self.looking.clear();
                    self.stop_searches();
                    if self.phase == Phase::Up {
                        // either way dsh and what it runs stop now; the words say which happened
                        // (a dying dsh takes its gate with it, before the watch sees it end and even
                        // before it counts as ended)
                        let why = if crate::platform::proc::ending(self.watch.view().pid) { DSH_ENDED } else { GATE_GONE };
                        self.watch.stop_dsh(why);
                        self.down(DownReason::Exited, why.into());
                    }
                }
            }
            gate::Msg::Panel(ask) => self.on_panel(ask),
            gate::Msg::Req(v) => {
                if self.gate_no != Some(no) || self.phase != Phase::Up {
                    if let Some(a) = gate::refusal(&v, gate::NO_SCREEN) {
                        self.gate.send(no, &a);
                    }
                    return;
                }
                match v["type"].as_str() {
                    Some("pre_tool") => self.pre_tool(no, &v),
                    Some("approval") => self.escalation(no, &v),
                    Some("model") => self.model_request(no, &v),
                    Some("search") => self.search(no, &v),
                    Some("page") => self.page(no, v),
                    Some("failed") => self.failed(no, v),
                    Some("question") => self.question(no, &v),
                    // (a Stop dsh answers late)
                    Some("stopped") if v["session"].is_string() => self.stop_answered(&s(&v, "session"), &v),
                    Some("helpers_gone") => self.helpers_gone(&s(&v, "session")),
                    Some("helpers") => self.helpers_at_work(&v),
                    Some("helper_result") => self.helper_result(&v),
                    Some("cancel") => {
                        let id = s(&v, "id");
                        self.waiting.retain(|_, w| w.id != id);
                        self.early.retain(|e| e.req["id"] != id);
                        self.asking.retain(|_, a| a.id != id);
                        self.looking.remove(&id);
                        if let Some(stop) = self.searches.remove(&id) {
                            stop.store(true, Ordering::Relaxed);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// The session a request is for: its own, or the nearest one the screen opened above it.
    fn owner(&mut self, v: &Value) -> Option<String> {
        let mut sid = s(v, "sessionId");
        let parent = s(v, "parentSession");
        if !parent.is_empty() && !sid.is_empty() && parent != sid {
            self.parents.insert(sid.clone(), parent);
        }
        for _ in 0..16 {
            if self.sessions.contains_key(&sid) {
                return Some(sid);
            }
            sid = self.parents.get(&sid)?.clone();
        }
        None
    }

    /// A search of dsh's `web_search` tool, which went through the gate as a tool call before: this
    /// process asks the search service ([`crate::web_search`]), so its key never gets to dsh.
    fn search(&mut self, no: u64, v: &Value) {
        let id = s(v, "id");
        let queries: Vec<String> = v["queries"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        let max = v["max"].as_u64().unwrap_or(10) as usize;
        let stop = Arc::new(AtomicBool::new(false));
        self.searches.insert(id.clone(), stop.clone());
        self.say(&format!("search: {} queries", queries.len()));
        let (gate, tx) = (self.gate.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let answers = crate::web_search::run(&queries, max, &stop);
            gate.send(no, &json!({"id": id, "answers": crate::web_search::answers_json(&answers)}));
            let _ = tx.send(In::Done(Box::new(move |w| {
                w.searches.remove(&id);
            })));
        });
    }

    /// A page dsh's `web_fetch` got, before the model sees it ([`super::page`]).
    fn page(&self, no: u64, v: Value) {
        let gate = self.gate.clone();
        std::thread::spawn(move || {
            let shown = || super::page::shown(v["url"].as_str()?, v["html"] == true, v["content"].as_str()?, v["cut"] == true);
            // (whatever a page does to it, dsh gets an answer: the page as it is)
            let answer = match std::panic::catch_unwind(shown).ok().flatten() {
                Some(s) => json!({"id": v["id"], "content": s.content, "cut": s.cut, "parts": s.parts}),
                None => json!({"id": v["id"]}),
            };
            gate.send(no, &answer);
        });
    }

    /// Glimmer answered a request with a bare failure: if a picture didn't fit on the card, that's
    /// said, and dsh doesn't try it again.
    fn failed(&self, no: u64, v: Value) {
        let gate = self.gate.clone();
        let preset = self.routes.iter().find(|r| r.provider == s(&v, "provider") && r.model == s(&v, "model")).and_then(|r| r.pictures);
        std::thread::spawn(move || {
            let why = preset.filter(|_| crate::glimmer::picture_didnt_fit(v["log"].as_u64().unwrap_or(0))).map(|p| p.no_room_for_picture());
            gate.send(no, &json!({"id": v["id"], "why": why}));
        });
    }

    fn stop_searches(&mut self) {
        for (_, stop) in self.searches.drain() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn pre_tool(&mut self, no: u64, v: &Value) {
        self.judge(no, v, None);
    }

    /// Asks for a site's addresses off the loop, then judges the call that wants it again (under the
    /// mode there is then).
    fn look_up(&mut self, no: u64, sid: &str, v: &Value, name: String, port: u16) {
        let id = s(v, "id");
        self.looking.insert(id.clone(), sid.to_string());
        let (v, tx) = (v.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let found = super::address::look_up(&name, port);
            let _ = tx.send(In::Done(Box::new(move |w| {
                // (gone: the turn was stopped meanwhile)
                if w.looking.remove(&id).is_some() {
                    w.judge(no, &v, Some(found));
                }
            })));
        });
    }

    /// `found`: what the addresses of the site it names are, once they were looked up.
    fn judge(&mut self, no: u64, v: &Value, found: Option<super::address::Found>) {
        let id = s(v, "id");
        let tool = s(v, "tool");
        let input = v["args"].clone();
        let deny = |w: &Worker, why: &str| {
            w.say(&format!("deny {tool}: {why}"));
            w.gate.send(no, &json!({"id": id, "allow": false, "reason": why}));
        };
        let Some(sid) = self.owner(v) else { return deny(self, policy::NOT_OWNED) };
        if v["host"].as_str().is_some_and(|h| !h.is_empty() && h != "local") {
            return deny(self, REMOTE);
        }
        let sess = &self.sessions[&sid];
        if sess.stopped {
            return deny(self, STOPPED);
        }
        if sess.mode == ApprovalMode::Review && !sess.noted && !policy::changes_nothing(&tool, &input) {
            let asked = sess.asked.is_some();
            self.early.push(Early { gate: no, session: sid.clone(), req: v.clone() });
            if !asked {
                self.need_snapshot(&sid);
            }
            return;
        }
        let from = s(v, "sessionId");
        if from != sid && !policy::changes_nothing(&tool, &input) {
            self.sessions.get_mut(&sid).unwrap().helpers.insert(from);
        }
        let sess = &self.sessions[&sid];
        let cwd = v["cwd"].as_str().filter(|d| Path::new(d).is_absolute()).map(PathBuf::from);
        let rules = self.rules.rules(&sid);
        let servers = self.mcp.servers();
        let on = |g: &policy::Given| crate::mcp::on_now(&g.origin, g.project.as_deref());
        let line = self.lines.get(&s(&input, "sessionId")).filter(|_| tool == "terminal_send").cloned().unwrap_or_default();
        let call = policy::Call {
            tool: &tool,
            input: &input,
            mode: sess.mode,
            rules: &rules,
            project: sess.project.as_deref(),
            cwd: cwd.as_deref(),
            line: &line,
            servers: &servers,
            on: &on,
        };
        let mut verdict = policy::verdict(&call);
        if self.commands_ask {
            verdict = policy::commands_ask(verdict, &call);
        }
        if self.watch.view().walled {
            verdict = policy::behind_wall(verdict, &call);
        }
        if let (Verdict::LookUp(..), Some(f)) = (&verdict, found) {
            verdict = policy::looked_up(f);
        }
        let call_id = v["callId"].as_str().map(str::to_string);
        match verdict {
            Verdict::LookUp(name, port) => self.look_up(no, &sid, v, name, port),
            Verdict::Allow => {
                self.say(&format!("allow {tool}"));
                self.let_through(&sid, &tool, call_id, &input);
                self.gate.send(no, &json!({"id": id, "allow": true}));
            }
            Verdict::Deny(why) => deny(self, &why),
            Verdict::Ask(reason) => {
                self.say(&format!("ask {tool}"));
                let ev = Ev::PermissionRequest {
                    session_id: sid.clone(),
                    request_id: id.clone(),
                    tool_name: conv::screen_tool(&tool).to_string(),
                    description: input["description"].as_str().unwrap_or_default().to_string(),
                    call_id: call_id.clone(),
                    input: Some(conv::screen_args(&tool, input.clone())),
                    reason: reason.clone(),
                    helper: (s(v, "sessionId") != sid).then(|| s(v, "sessionId")),
                };
                if self.emit(ev) {
                    self.waiting.insert(id.clone(), Waiting { gate: no, id, session: sid, tool, input, reason, escalation: false, call_id, req: v.clone() });
                } else {
                    deny(self, CLOSED);
                }
            }
        }
    }

    /// dsh's sandbox asks to go wider than the session's mode lets it.
    fn escalation(&mut self, no: u64, v: &Value) {
        let id = s(v, "id");
        let Some(sid) = self.owner(v) else {
            self.gate.send(no, &json!({"id": id, "allow": false}));
            return;
        };
        let mode = self.sessions[&sid].mode;
        if self.sessions[&sid].stopped {
            self.gate.send(no, &json!({"id": id, "allow": false, "reason": STOPPED}));
            return;
        }
        if mode == ApprovalMode::Plan {
            self.gate.send(no, &json!({"id": id, "allow": false, "reason": policy::PLAN_ESCALATION}));
            return;
        }
        let tool = s(v, "toolName");
        let why = v["reason"].as_str().filter(|r| !r.is_empty()).unwrap_or("the command needs more than the sandbox allows");
        let reason = format!("it asks to go beyond the sandbox ({why})");
        let call_id = v["callId"].as_str().map(str::to_string);
        let ev = Ev::PermissionRequest {
            session_id: sid.clone(),
            request_id: id.clone(),
            tool_name: conv::screen_tool(&tool).to_string(),
            description: String::new(),
            call_id: call_id.clone(),
            input: None,
            reason: Some(reason.clone()),
            helper: (s(v, "sessionId") != sid).then(|| s(v, "sessionId")),
        };
        if self.emit(ev) {
            self.waiting.insert(id.clone(), Waiting { gate: no, id, session: sid, tool, input: Value::Null, reason: Some(reason), escalation: true, call_id, req: v.clone() });
        } else {
            self.gate.send(no, &json!({"id": id, "allow": false}));
        }
    }

    fn decide(&mut self, request_id: &str, d: PermissionDecision) {
        let Some(w) = self.waiting.remove(request_id) else { return };
        self.say(&format!("{request_id} {d:?}"));
        if d != PermissionDecision::Deny && !w.escalation {
            self.let_through(&w.session, &w.tool, w.call_id.clone(), &w.input);
        }
        match d {
            PermissionDecision::Deny => {
                self.gate.send(w.gate, &json!({"id": w.id, "allow": false, "reason": DENIED}));
            }
            PermissionDecision::Allow => self.allow(&w),
            // a call that asked despite the mode, or an escalation, can only be allowed once
            PermissionDecision::AllowAlways if w.reason.is_some() || w.escalation => self.allow(&w),
            PermissionDecision::AllowAlways => {
                self.allow(&w);
                let Some(rule) = policy::rule_for(&w.tool, &w.input, self.project_of(&w), w.cwd()) else { return };
                if self.rules.add(&w.session, rule) {
                    self.save_rules();
                    self.tell_rules(&w.session);
                }
                // calls of this session already waiting that the new rule covers
                let rules = self.rules.rules(&w.session);
                let covered: Vec<String> = self
                    .waiting
                    .iter()
                    .filter(|(_, x)| x.session == w.session && x.reason.is_none() && !x.escalation && policy::covers(&rules, &x.tool, &x.input, self.project_of(x), x.cwd()))
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in covered {
                    if let Some(x) = self.waiting.remove(&k) {
                        self.let_through(&x.session, &x.tool, x.call_id.clone(), &x.input);
                        self.allow(&x);
                    }
                }
            }
        }
    }

    fn project_of(&self, w: &Waiting) -> Option<&Path> {
        self.sessions.get(&w.session)?.project.as_deref()
    }

    fn save_rules(&self) {
        if let Err(e) = super::home::saved(&self.rules_path, || self.rules.save()) {
            self.error(format!("Couldn't save the Always-allow rules: {e}"));
        }
    }

    /// `ask_user_question`, or `exit_plan_mode`'s plan review: one card per question, in turn.
    fn question(&mut self, no: u64, v: &Value) {
        let id = s(v, "id");
        let Some(sid) = self.owner(v).filter(|s| !self.sessions[s].stopped) else {
            self.gate.send(no, &json!({"id": id, "dismissed": true}));
            return;
        };
        let questions: Vec<Value> = v["questions"].as_array().cloned().unwrap_or_default();
        if questions.is_empty() {
            self.gate.send(no, &json!({"id": id, "answers": []}));
            return;
        }
        let plan = questions.iter().any(|q| q["id"] == "plan-review" || q.pointer("/intent/kind").and_then(Value::as_str) == Some("plan-review"));
        let a = Asking { gate: no, id: id.clone(), session: sid, call_id: v["callId"].as_str().map(str::to_string), questions, answers: Vec::new(), plan };
        self.asking.insert(id.clone(), a);
        self.ask_next(&id);
    }

    /// Shows the next unanswered question of a request, or sends the answers.
    fn ask_next(&mut self, id: &str) {
        let Some(a) = self.asking.get(id) else { return };
        let at = a.answers.len();
        let Some(q) = a.questions.get(at) else {
            let a = self.asking.remove(id).expect("asked");
            self.gate.send(a.gate, &json!({"id": a.id, "answers": a.answers}));
            if a.plan {
                self.sync_plan_mode(&a.session);
            }
            return;
        };
        let (kind, text, options) = if a.plan {
            (QuestionKind::Plan, q["detail"].as_str().unwrap_or_else(|| q["question"].as_str().unwrap_or_default()).to_string(), vec![])
        } else {
            let mut text = s(q, "question");
            if let Some(d) = q["detail"].as_str().filter(|d| !d.is_empty()) {
                text = format!("{text}\n\n{d}");
            }
            let options = q["options"].as_array().into_iter().flatten().filter_map(|o| o["label"].as_str().map(str::to_string)).take(plan::MAX_OPTIONS).collect();
            (QuestionKind::Ask, text, options)
        };
        let ev = Ev::Question { session_id: a.session.clone(), request_id: format!("{id}#{at}"), call_id: a.call_id.clone(), kind, text, options };
        if !self.emit(ev) {
            let a = self.asking.remove(id).expect("asked");
            self.gate.send(a.gate, &json!({"id": a.id, "dismissed": true}));
        }
    }

    /// The screen's answer, in the words of `plan` ([`plan::answered`], [`plan::approved`],
    /// [`plan::keep`]).
    fn answer(&mut self, request_id: &str, answer: &str) {
        let (id, at) = match request_id.rsplit_once('#') {
            Some((id, n)) => (id.to_string(), n.parse::<usize>().unwrap_or(0)),
            None => (request_id.to_string(), 0),
        };
        let Some(a) = self.asking.get_mut(&id) else { return };
        if at != a.answers.len() {
            return;
        }
        let q = a.questions[at].clone();
        let qid = q["id"].clone();
        if a.plan {
            let reply = if plan::approved_in(answer).is_some() {
                // the screen set the mode already: the sandbox and the model follow it, and approving
                // ends plan mode. The rest of the turn is the build model's: dsh reads the session's
                // model at each step, so it must have it before the plan's call returns.
                let sid = a.session.clone();
                if let Err(why) = self.model_or_why(&sid) {
                    // the card comes back (the screen took it as it was answered); the error says why
                    if let Some(w) = why {
                        self.error(w);
                    }
                    return self.ask_next(&id);
                }
                self.agree(&sid);
                json!({"id": qid, "selected": [q.pointer("/intent/approve").and_then(Value::as_str).unwrap_or("Approve")]})
            } else if let Some(f) = plan::feedback_in(answer) {
                json!({"id": qid, "selected": ["Keep planning"], "custom": f})
            } else {
                // keep planning with nothing said: the turn ends, and the agent waits for the user
                let a = self.asking.remove(&id).expect("asked");
                self.gate.send(a.gate, &json!({"id": a.id, "dismissed": true}));
                let sid = a.session;
                self.sync_plan_mode(&sid);
                return;
            };
            let Some(a) = self.asking.get_mut(&id) else { return };
            a.answers.push(reply);
        } else {
            let text = plan::answer_in(answer).unwrap_or(answer).trim().to_string();
            let picked = q["options"].as_array().into_iter().flatten().filter_map(|o| o["label"].as_str()).find(|l| *l == text).map(str::to_string);
            a.answers.push(match picked {
                Some(l) => json!({"id": qid, "selected": [l]}),
                None => json!({"id": qid, "selected": [], "custom": text}),
            });
        }
        self.ask_next(&id);
    }
}

/// A message's request id. dsh takes a prompt whose id the session's log already holds as said
/// (it answers "accepted" and runs nothing), so the id names this backend's start as well as the
/// process: after Try again, or in a later dsh, a resumed session has the earlier ids in its log.
fn request_id(started_ms: i64, n: u64) -> String {
    format!("lp-{}-{started_ms}-{n}", std::process::id())
}

fn not_running() -> CallError {
    CallError { code: "io".into(), message: "DeepSeek Harness isn't running.".into() }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// An item of `session/list` as the screen lists it.
fn session_info(i: &Value) -> Option<SessionInfo> {
    let id = i["sessionId"].as_str()?.to_string();
    let title = i.pointer("/projections/values/title").and_then(|t| t.as_str().or_else(|| t["title"].as_str())).filter(|t| !t.is_empty()).map(str::to_string);
    let updated = i["updatedAt"].as_i64().or_else(|| i["updatedAt"].as_f64().map(|f| f as i64));
    Some(SessionInfo {
        session_id: id,
        title,
        working_dir: i["cwd"].as_str().map(str::to_string),
        status: if i["running"].as_bool().unwrap_or(false) { "running".into() } else { "idle".into() },
        updated_at_ms: updated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The screen sees a rewound session once, under its own id, as its newest fork; the session it
    /// came from, older forks and forks taken back are left out; a file it can't read is no map.
    #[test]
    fn rewound_sessions_show_once_under_the_screens_id() {
        let mut r = Rewinds::default();
        r.rewound.insert("s1".into(), vec!["f1".into(), "f2".into()]);
        r.undone.insert("f3".into());
        assert_eq!(r.behind("s1"), "f2");
        assert_eq!(r.behind("s9"), "s9");
        assert_eq!(r.shown_as("f2").as_deref(), Some("s1"));
        assert_eq!(r.shown_as("f1"), None);
        let info = |id: &str| SessionInfo { session_id: id.into(), ..SessionInfo::default() };
        let mut list: Vec<SessionInfo> = ["s1", "f1", "f2", "f3", "s9"].into_iter().map(info).collect();
        r.list(&mut list);
        assert_eq!(list.iter().map(|s| s.session_id.as_str()).collect::<Vec<_>>(), ["s1", "s9"]);
        // kept and read back
        let d = std::env::temp_dir().join(format!("llm-panel-rewinds-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("rewinds.json");
        std::fs::write(&path, serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(Rewinds::load(&path).behind("s1"), "f2");
        std::fs::write(&path, "not json").unwrap();
        assert!(Rewinds::load(&path).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A message's id is new to a session that a backend before this one wrote to: dsh runs
    /// nothing for an id its log holds.
    #[test]
    fn request_ids_differ_from_one_start_to_the_next() {
        assert_ne!(request_id(1_000, 3), request_id(9_000, 3));
        assert_ne!(request_id(1_000, 3), request_id(1_000, 4));
        assert!(request_id(1_000, 3).starts_with(&format!("lp-{}-", std::process::id())));
    }

    #[test]
    fn levels_and_sandboxes() {
        assert_eq!(ApprovalMode::ALL.map(preset), ["workspace-write", "workspace-write", "danger-full-access", "read-only"]);
        assert_eq!(["none", "low", "high", "max"].map(screen_level), Effort::ALL);
        assert_eq!([thousands(999), thousands(32768), thousands(1_000_000)], ["999", "32,768", "1,000,000"]);
    }

    #[test]
    fn sessions_list_as_the_screen_lists_them() {
        let i = json!({"sessionId": "s1", "cwd": "/p", "running": true, "updatedAt": 1700000000000_i64, "projections": {"values": {"title": {"title": "Fix it"}}}});
        let s = session_info(&i).unwrap();
        assert_eq!((s.session_id.as_str(), s.title.as_deref(), s.working_dir.as_deref(), s.status.as_str(), s.updated_at_ms), ("s1", Some("Fix it"), Some("/p"), "running", Some(1700000000000)));
        let i = json!({"sessionId": "s2", "projections": {"values": {"title": "Plain"}}});
        assert_eq!(session_info(&i).unwrap().title.as_deref(), Some("Plain"));
    }

    /// What a stand-in dsh was asked, in order; `refuse` of its answers to `permissionPresets/set`
    /// are errors.
    fn stand_in(refuse: usize) -> (Client, Arc<Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            let mut left = refuse;
            for s in l.incoming() {
                let Ok(mut s) = s else { return };
                let mut r = BufReader::new(s.try_clone().unwrap());
                let (mut first, mut len) = (String::new(), 0usize);
                let _ = r.read_line(&mut first);
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = n.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; len];
                let _ = r.read_exact(&mut body);
                let what = first.split_whitespace().nth(1).unwrap_or_default().trim_start_matches("/api/").to_string();
                let no = what == "permissionPresets/set" && left > 0;
                left -= no as usize;
                log.lock().unwrap().push(what);
                let answer = if no { r#"{"result":{"ok":false,"error":{"code":"permission","message":"no live session"}}}"# } else { r#"{"result":{"ok":true,"value":{}}}"# };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
            }
        });
        (Client::unsigned(port), asked)
    }

    /// A message goes only under its mode's sandbox: while dsh doesn't take that, nothing is sent
    /// and the screen's turn ends.
    #[test]
    fn nothing_is_sent_until_the_sandbox_is_set() {
        let home = std::env::temp_dir().join(format!("lp-sandbox-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let watch = Arc::new(watch::Engine::new(watch::Setup {
            config: Box::new(|| Err("not in this test".into())),
            home: home.clone(),
            state_file: home.join("processes.json"),
            repaint: Default::default(),
            mcp: None,
        }));
        let dsh = Dsh::new(watch, Gate::new(&home).unwrap(), home.join("approvals.json"), Arc::new(Mcp::new(&home, None)));
        let ((out, evs), (tx, _rx)) = (channel(), channel());
        let mut w = Worker::new(dsh, Emitter::to(out), tx);
        let (client, asked) = stand_in(2);
        w.client = Some(client);
        w.routes = models::routes(&[&crate::store::ModelProfile { id: "here".into(), model: "m".into(), ..Default::default() }], 1000);
        // (picking the session's model sends the model nothing)
        let asked = || std::mem::take(&mut *asked.lock().unwrap()).into_iter().filter(|w| w != "session/selectModel").collect::<Vec<_>>();
        w.set_mode("s", ApprovalMode::Ask);
        assert_eq!(asked(), ["permissionPresets/set"]);
        w.prompt("s", "hello", &[], false);
        assert_eq!(asked(), ["permissionPresets/set"], "asked again, refused again, and nothing sent");
        let got: Vec<Ev> = evs.try_iter().collect();
        assert!(got.iter().any(|e| matches!(e, Ev::Error { message, .. } if message.contains("wasn't sent"))), "{got:?}");
        assert!(matches!(got.last(), Some(Ev::TurnDone { success: Some(false), .. })), "{got:?}");
        w.prompt("s", "hello", &[], false);
        assert_eq!(asked(), ["permissionPresets/set", "session/prompt"]);
        w.prompt("s", "more", &[], true);
        assert_eq!(asked(), ["session/prompt"], "set once");
        let _ = std::fs::remove_dir_all(&home);
    }

    fn worker_for(tag: &str) -> (Worker, std::sync::mpsc::Receiver<Ev>, PathBuf) {
        let home = std::env::temp_dir().join(format!("lp-nomodel-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let watch = Arc::new(watch::Engine::new(watch::Setup { config: Box::new(|| Err("not in this test".into())), home: home.clone(), state_file: home.join("processes.json"), repaint: Default::default(), mcp: None }));
        let dsh = Dsh::new(watch, Gate::new(&home).unwrap(), home.join("approvals.json"), Arc::new(Mcp::new(&home, None)));
        let ((out, evs), (tx, rx)) = (channel(), channel());
        std::mem::forget(rx);
        (Worker::new(dsh, Emitter::to(out), tx), evs, home)
    }

    /// dsh refuses `session/selectModel`, takes the rest.
    fn refuses_models() -> (Client, Arc<Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let (mut first, mut len) = (String::new(), 0usize);
            let _ = r.read_line(&mut first);
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() { break; }
                if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") { len = n.trim().parse().unwrap_or(0); }
            }
            let mut body = vec![0; len];
            let _ = r.read_exact(&mut body);
            let what = first.split_whitespace().nth(1).unwrap_or_default().trim_start_matches("/api/").to_string();
            let a = if what == "session/selectModel" { r#"{"result":{"ok":false,"error":{"code":"model","message":"no such model"}}}"# } else { r#"{"result":{"ok":true,"value":{}}}"# };
            log.lock().unwrap().push(what);
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{a}", a.len());
        });
        (Client::unsigned(port), asked)
    }

    /// A message whose model dsh doesn't take isn't sent; the screen's turn must end.
    #[test]
    fn a_message_with_no_model_ends_its_turn() {
        let (mut w, evs, home) = worker_for("nomodel");
        let (client, asked) = refuses_models();
        w.client = Some(client);
        w.routes = models::routes(&[&crate::store::ModelProfile { id: "here".into(), model: "m".into(), ..Default::default() }], 1000);
        w.set_mode("s", ApprovalMode::Ask);
        w.prompt("s", "hello", &[], false);
        assert!(!asked.lock().unwrap().iter().any(|a| a == "session/prompt"));
        let got: Vec<Ev> = evs.try_iter().collect();
        let _ = std::fs::remove_dir_all(&home);
        assert!(got.iter().any(|e| matches!(e, Ev::TurnDone { .. })), "not sent, and the turn never ends: {got:?}");
    }

    /// A plan approved while dsh refuses the model that builds: the card comes back, and why.
    #[test]
    fn a_plan_whose_builder_is_refused_comes_back() {
        let (mut w, evs, home) = worker_for("planback");
        w.client = Some(refuses_models().0);
        w.routes = models::routes(&[&crate::store::ModelProfile { id: "here".into(), model: "m".into(), ..Default::default() }], 1000);
        w.set_mode("s", ApprovalMode::Turbo);
        let q = json!({"id": "q", "question": "Build it?", "detail": "The plan"});
        w.asking.insert("a".into(), Asking { gate: 1, id: "a".into(), session: "s".into(), call_id: Some("c1".into()), plan: true, questions: vec![q], answers: vec![] });
        let _ = evs.try_iter().count();
        w.answer("a#0", &plan::approved(ApprovalMode::Turbo));
        let got: Vec<Ev> = evs.try_iter().collect();
        let _ = std::fs::remove_dir_all(&home);
        let at = |f: &dyn Fn(&Ev) -> bool| got.iter().position(f);
        let (why, card) = (at(&|e| matches!(e, Ev::Error { .. })), at(&|e| matches!(e, Ev::Question { kind: QuestionKind::Plan, request_id, text, .. } if request_id == "a#0" && text == "The plan")));
        assert!(why.is_some() && why < card && w.asking.contains_key("a"), "{got:?}");
    }
}
