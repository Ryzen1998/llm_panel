//! The Code screen's dsh, live, and the list of what it started.
//!
//! **Lifecycle** (see [`should_stop`]): dsh starts when the Code screen opens; a running task or
//! any listed process keeps it while the user is in Chat or elsewhere; it stops once the screen is
//! left with nothing running. At quit everything listed is stopped, then dsh, then whatever
//! survived it ([`Engine::quit`]); the quit prompt names what runs ([`Engine::quit_note`]).
//!
//! **The list** comes from dsh's streams (each tracked session's `job/list`, `terminal/watch` and
//! `session/observeState`) and a scan of the processes every 2 s, only while something runs
//! (a task, or a listed process). See `procs` for how the rows are made.
//!
//! **Stop:** a command through dsh (`job/kill`); a terminal with a Ctrl+C to what runs in its
//! front, then dsh's `terminal/close`; anything else with SIGTERM to its scope or process group.
//! Whatever still runs 3 s later gets SIGKILL (on Windows: ended with its tree). The row shows
//! "Stopping…" until its processes are gone.
//!
//! **Crash safety:** the list's processes (pid, start time, group, scope) are kept in a small file
//! in LocalLM's data folder; when the screen next opens, those still running are listed as
//! "from last time", with Stop, and so is anything else carrying the Code screen's dsh marks.
use super::client::{Client, Mux, StreamMsg};
use super::mcp::Mcp;
use super::opened::Apps;
use super::procs::{self, Built, Helper, Inputs, Job, Kind, Proc, Row, Saved, Status, Targets, Terminal};
use super::run::{self, Config, Instance};
use crate::platform::{self, Sig};
use crate::repaint::Repaint;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the processes are scanned while something runs.
pub const SCAN_EVERY: Duration = Duration::from_secs(2);
/// A process younger than this whose environment reads as empty is looked at again.
const STARTING_MS: u64 = 3000;
/// How long a stopped process gets before SIGKILL.
pub const GRACE: Duration = Duration::from_secs(3);
/// How long dsh gets to close an MCP server after its patch changed (dsh reads a patch file about
/// 2 s after it changes, and closes a server within 4 s) before the server is signalled.
const MCP_GRACE: Duration = Duration::from_secs(10);
/// How long after a command ended by itself dsh may still drop its job (a foreground call that
/// took its result): until then its ended row can go again.
const FOREGROUND_GRACE: Duration = Duration::from_secs(3);

/// dsh's state, for the screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum DshState {
    #[default]
    Off,
    Starting,
    Ready,
    /// It stopped by itself or couldn't start: why, with its last output.
    Failed(String),
}

/// What the screen shows.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub dsh: DshState,
    /// Live and ended rows, oldest first; an ended row stays until it is dismissed.
    pub rows: Vec<Row>,
    /// A session of the Code screen's is working.
    pub task_running: bool,
    /// How many sessions have a turn on its way, subagents' included.
    pub tasks: usize,
    /// dsh's address (127.0.0.1) while it runs.
    pub port: u16,
    /// dsh's process while it runs (0 when it doesn't).
    pub pid: i32,
    /// The models it was given ([`Config::routes`]).
    pub routes: Vec<super::models::Route>,
    /// It was started with the API keys' folder hidden from it ([`super::run::Instance::walled`]).
    pub walled: bool,
    /// Grows at each change.
    pub seq: u64,
}

impl View {
    /// dsh runs where it could open the API keys' file, and needn't: a key was saved since it
    /// started. A new start hides it.
    pub fn exposed(&self) -> bool {
        self.dsh == DshState::Ready && !self.walled && crate::keys::any() && crate::keys::walls()
    }
}

/// The list's counts, as the design's `RunningWatch` has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub running: usize,
    pub stopping: usize,
    /// Running or stopping: what quitting would stop.
    pub alive: usize,
    pub ended: usize,
    /// Ended badly: never started, or ended by itself with a known exit code other than 0 (one
    /// whose code isn't known isn't taken for a failure). The design's rule (`RunningWatch`).
    pub failed: usize,
    /// Rows from last time still alive.
    pub leftover: usize,
    /// Subagents among those alive.
    pub helpers: usize,
    /// MCP servers running ([`Row::mcp_server`]): not in the counts above.
    pub servers: usize,
    /// Apps the agent opened on the user's desktop that are still open ([`Row::desktop_app`]): not in
    /// the counts above either.
    pub apps: usize,
}

impl View {
    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for r in &self.rows {
            if r.mcp_server().is_some() || r.desktop_app() {
                if r.status.live() {
                    *(if r.desktop_app() { &mut c.apps } else { &mut c.servers }) += 1;
                } else {
                    c.ended += 1;
                }
                continue;
            }
            match r.status {
                Status::Running => c.running += 1,
                Status::Stopping => c.stopping += 1,
                Status::Failed => c.failed += 1,
                Status::Exited(Some(code)) if code > 0 => c.failed += 1,
                Status::Exited(_) | Status::Stopped => {}
            }
            if r.status.live() {
                c.alive += 1;
                match r.kind {
                    Kind::Leftover => c.leftover += 1,
                    Kind::Helper => c.helpers += 1,
                    _ => {}
                }
            } else {
                c.ended += 1;
            }
        }
        c
    }

    /// The quit prompt's line, while processes run (or are stopping).
    pub fn quit_note(&self) -> Option<String> {
        let c = self.counts();
        procs::quit_note(c.alive, c.helpers)
    }

    /// The note after a crash, while rows from last time run.
    pub fn leftover_note(&self) -> Option<String> {
        procs::leftover_note(self.counts().leftover)
    }

    /// "Stop all" shows when two or more run.
    pub fn stop_all_shown(&self) -> bool {
        self.counts().running >= 2
    }

    /// "Clear ended" shows when a row has ended.
    pub fn clear_ended_shown(&self) -> bool {
        self.counts().ended > 0
    }
}

/// The rows that end when dsh dies by itself: everything it ran but its MCP servers (they're part
/// of the agent and go without a row, as when dsh quits), apps opened on the desktop, rows already ended, and rows from last
/// time (an earlier dsh's, still with their Stop).
pub fn ended_with_dsh(live: &[Row]) -> Vec<Row> {
    live.iter().filter(|r| r.mcp_server().is_none() && !r.desktop_app() && !r.id.starts_with("last:") && r.status.live()).cloned().collect()
}

/// Whether dsh should stop now: the screen is left, no task runs, nothing listed lives (ended
/// rows don't count) and nothing is being stopped.
pub fn should_stop(screen_open: bool, task_running: bool, live_rows: usize, stopping: usize) -> bool {
    !screen_open && !task_running && live_rows == 0 && stopping == 0
}

/// The settings the engine runs with.
pub struct Setup {
    /// How to start dsh (asked at each start, so the profile in use then counts).
    pub config: Box<dyn Fn() -> Result<Config, String> + Send>,
    /// dsh's `DSH_HOME` (the config's is replaced by it): its marks name it.
    pub home: PathBuf,
    /// The crash-safety file.
    pub state_file: PathBuf,
    pub repaint: Repaint,
    /// dsh's MCP servers ([`Setup::with_mcp`]): their rows' labels, and their Stop.
    pub mcp: Option<Arc<Mcp>>,
}

impl Setup {
    /// Adds a patch made at each start (after the others): its file name and text.
    pub fn with_patch(mut self, patch: impl Fn() -> Result<(String, String), String> + Send + 'static) -> Setup {
        let config = self.config;
        self.config = Box::new(move || {
            let mut c = config()?;
            c.patches.push(patch()?);
            Ok(c)
        });
        self
    }

    /// dsh gets `mcp`'s servers (a patch made at each start); their rows' Stop turns them off.
    pub fn with_mcp(mut self, mcp: Arc<Mcp>) -> Setup {
        self.mcp = Some(mcp.clone());
        self.with_patch(move || mcp.patch())
    }

    /// The Code screen's: LocalLM's settings and data folder.
    pub fn for_panel(repaint: Repaint) -> Setup {
        Setup {
            config: Box::new(|| {
                let settings = crate::store::Settings::load();
                let profs = crate::code_models::usable(&settings);
                if profs.is_empty() {
                    return Err("No model is ready for the coding agent. Set one up in Settings › Model.".into());
                }
                let mut cfg = Config::for_profiles(&profs, models_context(&settings, &profs));
                cfg.agents = crate::memory::for_prompt(&settings);
                Ok(cfg)
            }),
            home: super::code_home(),
            state_file: crate::store::root().join("code-processes.json"),
            repaint,
            mcp: None,
        }
    }
}

/// The context of the local model among `profs`: what its server says, else what it will start
/// with; without one, the first profile's.
pub fn models_context(settings: &crate::store::Settings, profs: &[&crate::store::ModelProfile]) -> u64 {
    match profs.iter().find(|p| !p.is_remote) {
        Some(p) => {
            let mut p = (*p).clone();
            p.default_ctx = if p.is_glimmer() { p.preset().ctx() } else if settings.ctx > 0 { settings.ctx } else { p.default_ctx };
            context_size(&p)
        }
        None => profs.first().map_or(0, |p| context_size(p)),
    }
}

/// The model server's context size (`/props`), else the profile's default.
pub fn context_size(prof: &crate::store::ModelProfile) -> u64 {
    if prof.is_remote {
        return prof.far_context();
    }
    if prof.is_glimmer() {
        // (its preset has it, whether it runs or not)
        return prof.preset().ctx();
    }
    let ask = || -> Option<u64> {
        let (_, _, body) = super::client::http(prof.port, "GET", "/props", &[], "", Duration::from_millis(1500)).ok()?;
        let json: Value = serde_json::from_slice(&body).ok()?;
        json.pointer("/default_generation_settings/n_ctx").and_then(Value::as_u64).filter(|n| *n > 0)
    };
    ask().unwrap_or(prof.default_ctx.max(4096))
}

enum Msg {
    Open,
    Left,
    Track(String, String),
    Stop(String),
    StopAll,
    StopLeftover,
    Dismiss(String),
    ClearEnded,
    StopDsh(String),
    StopIdle(Sender<bool>),
    Helpers(Vec<Helper>, Option<(String, Status)>),
    HelperStop(HelperStop),
    Quit(Sender<()>),
    Stream(Key, StreamMsg),
    Rescan,
}

/// Stops these subagents (by their sessions), through the gate.
pub type HelperStop = Box<dyn Fn(Vec<String>) + Send>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Jobs(String),
    Terms(String),
    State(String),
}

impl Key {
    fn session(&self) -> &str {
        match self {
            Key::Jobs(s) | Key::Terms(s) | Key::State(s) => s,
        }
    }
}

/// The Code screen's dsh and its process list. Dropping it quits (stops everything).
pub struct Engine {
    tx: Sender<Msg>,
    view: Arc<Mutex<View>>,
    client: Arc<Mutex<Option<Client>>>,
    quitting: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    home: PathBuf,
}

impl Engine {
    pub fn new(setup: Setup) -> Engine {
        let home = setup.home.clone();
        let (tx, rx) = channel();
        let view = Arc::new(Mutex::new(View::default()));
        let client = Arc::new(Mutex::new(None));
        let quitting = Arc::new(AtomicBool::new(false));
        let mut w = Worker {
            setup,
            tx: tx.clone(),
            view: view.clone(),
            client: client.clone(),
            quitting: quitting.clone(),
            dsh: None,
            screen_open: false,
            sessions: HashMap::new(),
            last_time: Vec::new(),
            last_time_loaded: false,
            stopping: HashMap::new(),
            ended: Vec::new(),
            shown_live: HashMap::new(),
            user_stopped: HashSet::new(),
            dismissed: HashSet::new(),
            recent_job_ends: HashMap::new(),
            built: Built::default(),
            recorded: Recorded::default(),
            agent_seen: false,
            starting: Default::default(),
            next_scan: None,
            dirty: false,
            saved_text: String::new(),
            failed: None,
            dsh_ms: 0,
            apps: HashSet::new(),
            moved: HashMap::new(),
            helpers: Vec::new(),
            stop_helpers: None,
        };
        let thread = std::thread::Builder::new().name("dsh-engine".into()).spawn(move || w.run(rx)).ok();
        Engine { tx, view, client, quitting, thread, home }
    }

    /// The memory note as it is now (`None`: memory is off, or nothing to give), for the turns that
    /// start from here on.
    pub fn set_note(&self, text: Option<&str>) -> Result<(), String> {
        if !self.home.is_dir() {
            return Ok(());
        }
        super::run::write_note(&self.home, text)
    }

    /// The Code screen opened: start dsh if it isn't running.
    pub fn open(&self) {
        let _ = self.tx.send(Msg::Open);
    }

    /// The Code screen was left: dsh stops once nothing runs.
    pub fn left(&self) {
        let _ = self.tx.send(Msg::Left);
    }

    /// Follow a session of the screen's (its jobs, terminals and whether it works), in `project`.
    pub fn track(&self, session: &str, project: &str) {
        let _ = self.tx.send(Msg::Track(session.to_string(), project.to_string()));
    }

    /// Stop one row.
    pub fn stop(&self, row: &str) {
        let _ = self.tx.send(Msg::Stop(row.to_string()));
    }

    /// Stop every running row.
    pub fn stop_all(&self) {
        let _ = self.tx.send(Msg::StopAll);
    }

    /// Stop the rows from last time (the crash note's "Stop them").
    pub fn stop_leftover(&self) {
        let _ = self.tx.send(Msg::StopLeftover);
    }

    /// Look at the processes again soon: dsh said its MCP servers changed (they are looked for
    /// only then, and while something else runs).
    pub fn rescan(&self) {
        let _ = self.tx.send(Msg::Rescan);
    }

    /// Take an ended row off the list.
    pub fn dismiss(&self, row: &str) {
        let _ = self.tx.send(Msg::Dismiss(row.to_string()));
    }

    /// Take every ended row off the list ("Clear ended").
    pub fn clear_ended(&self) {
        let _ = self.tx.send(Msg::ClearEnded);
    }

    /// The subagents at work, all of them, and how the one that just went ended.
    pub fn helpers(&self, list: Vec<Helper>, gone: Option<(String, Status)>) {
        let _ = self.tx.send(Msg::Helpers(list, gone));
    }

    /// How subagents' rows are stopped.
    pub fn stop_helpers_with(&self, stop: HelperStop) {
        let _ = self.tx.send(Msg::HelperStop(stop));
    }

    pub fn view(&self) -> View {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The quit prompt's line, while processes run.
    pub fn quit_note(&self) -> Option<String> {
        self.view().quit_note()
    }

    /// Stops dsh at once, and what it runs (its gate failed); `why` is shown until the next start.
    pub fn stop_dsh(&self, why: &str) {
        let _ = self.tx.send(Msg::StopDsh(why.into()));
    }

    /// Stops dsh so that its next start has other models, unless it works or something it started
    /// runs (false then). Returns once it's gone.
    pub fn stop_idle(&self) -> bool {
        let (tx, rx) = channel();
        self.tx.send(Msg::StopIdle(tx)).is_ok() && rx.recv_timeout(Duration::from_secs(12)).unwrap_or(false)
    }

    /// dsh's `DSH_HOME`.
    pub fn home(&self) -> PathBuf {
        self.home.clone()
    }

    /// A client of the running dsh (for the screen's own calls).
    pub fn client(&self) -> Option<Client> {
        self.client.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Stops everything listed, then dsh, then whatever survived it; returns when done (or after
    /// `within`).
    pub fn quit(&self, within: Duration) {
        self.quitting.store(true, Ordering::Relaxed);
        let (tx, rx) = channel();
        if self.tx.send(Msg::Quit(tx)).is_ok() {
            let _ = rx.recv_timeout(within);
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.quit(Duration::from_secs(20));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A session the screen follows.
#[derive(Default)]
struct Session {
    project: String,
    /// When the engine began to follow it (ms since the epoch): older jobs are history.
    since_ms: u64,
    running: bool,
    jobs: Vec<Job>,
    terminals: Vec<Terminal>,
    /// Its streams are open (else they are opened again at the next tick).
    open: HashSet<String>,
    retry_at: Option<Instant>,
}

/// Groups and scopes the agent's processes were seen in: a process that left dsh's tree and its
/// marks is still found there.
#[derive(Default)]
struct Recorded {
    /// Each group with the agent's processes (pid, start time) seen in it: it counts only while one
    /// of them is in it still, since its number may be someone else's after.
    pgids: HashMap<i32, Vec<(i32, u64)>>,
    cgroups: HashSet<String>,
}

/// A Stop under way.
struct Stopping {
    targets: Targets,
    since: Instant,
    /// The steps still to take, each at a time after `since`.
    steps: Vec<(Duration, Step)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Close(String, String),
    Term,
    Kill,
}

struct LiveDsh {
    inst: Instance,
    mux: Option<Mux>,
    cgroup: Option<String>,
}

struct Worker {
    setup: Setup,
    tx: Sender<Msg>,
    view: Arc<Mutex<View>>,
    client: Arc<Mutex<Option<Client>>>,
    quitting: Arc<AtomicBool>,
    dsh: Option<LiveDsh>,
    screen_open: bool,
    sessions: HashMap<String, Session>,
    last_time: Vec<(Row, Targets)>,
    last_time_loaded: bool,
    stopping: HashMap<String, Stopping>,
    /// Rows that ended, until they are dismissed.
    ended: Vec<Row>,
    /// The live rows last shown: one that isn't there any more has ended.
    shown_live: HashMap<String, Row>,
    /// Rows whose Stop was pressed: they end as "stopped".
    user_stopped: HashSet<String>,
    /// Rows taken off the list: never shown again, though dsh may still name them for a moment.
    dismissed: HashSet<String>,
    /// Command rows that ended by themselves a moment ago. A foreground call drops its job from
    /// dsh's list as soon as it has its result; its row goes too (the call's result says it all).
    recent_job_ends: HashMap<String, Instant>,
    built: Built,
    recorded: Recorded,
    /// The last scan found an agent process (listed or not yet).
    agent_seen: bool,
    /// A process of the last look had only just started, so it couldn't be told whose it is.
    starting: std::cell::Cell<bool>,
    next_scan: Option<Instant>,
    /// A stream brought news: scan soon.
    dirty: bool,
    saved_text: String,
    failed: Option<String>,
    /// When the last dsh started, in ms since the epoch: this one, or the one whose processes are
    /// left (0: not known).
    dsh_ms: u64,
    /// The processes of apps opened on the desktop, as last seen (from an earlier dsh too).
    apps: HashSet<(i32, u64)>,
    /// Those of them moved out of dsh's scopes, or tried (how often).
    moved: HashMap<(i32, u64), u32>,
    /// Subagents at work, as rows.
    helpers: Vec<Row>,
    stop_helpers: Option<HelperStop>,
}

impl Worker {
    fn run(&mut self, rx: Receiver<Msg>) {
        loop {
            let wait = self.next_deadline().map_or(Duration::from_secs(30), |d| d.saturating_duration_since(Instant::now()));
            match rx.recv_timeout(wait) {
                Ok(Msg::Quit(done)) => {
                    self.quit();
                    let _ = done.send(());
                    return;
                }
                Ok(m) => self.handle(m),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.quit();
                    return;
                }
            }
            // take in everything that queued up before acting on it
            while let Ok(m) = rx.try_recv() {
                if let Msg::Quit(done) = m {
                    self.quit();
                    let _ = done.send(());
                    return;
                }
                self.handle(m);
            }
            self.tick();
        }
    }

    fn something_runs(&self) -> bool {
        self.sessions.values().any(|s| s.running)
            || self.built.rows.iter().any(|r| r.mcp_server().is_none())
            || !self.last_time.is_empty()
            || !self.stopping.is_empty()
            || self.agent_seen
            || self.starting.get()
    }

    fn next_deadline(&self) -> Option<Instant> {
        let mut d: Option<Instant> = self.next_scan;
        for s in self.stopping.values() {
            if let Some((at, _)) = s.steps.first() {
                let t = s.since + *at;
                d = Some(d.map_or(t, |x| x.min(t)));
            }
        }
        if self.dsh.is_some() {
            // notice dsh stopping by itself, and reopen streams
            let t = Instant::now() + Duration::from_secs(1);
            d = Some(d.map_or(t, |x| x.min(t)));
        }
        d
    }

    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Open => {
                self.screen_open = true;
                if !self.last_time_loaded {
                    self.last_time_loaded = true;
                    self.load_last_time();
                }
                if self.dsh.is_none() {
                    self.start_dsh();
                }
            }
            Msg::Left => self.screen_open = false,
            Msg::Track(session, project) => {
                let s = self.sessions.entry(session).or_insert_with(|| Session { since_ms: run::now_ms(), ..Default::default() });
                if !project.is_empty() {
                    s.project = project;
                }
                s.retry_at = None;
            }
            Msg::Stop(id) => self.stop_row(&id),
            Msg::StopAll => {
                // (the subagents at once and first: else one's end would have its agent go on, and a
                // command one waits for would only fail)
                let all: Vec<String> = self.helpers.iter().filter(|r| r.status == Status::Running).map(|r| r.id.clone()).collect();
                self.stop_helper_rows(&all);
                let ids: Vec<String> =
                    self.live_rows().iter().filter(|r| r.status == Status::Running && r.mcp_server().is_none() && !r.desktop_app()).map(|r| r.id.clone()).collect();
                for id in ids {
                    self.stop_row(&id);
                }
            }
            Msg::StopLeftover => {
                let ids: Vec<String> =
                    self.live_rows().iter().filter(|r| r.status == Status::Running && r.kind == Kind::Leftover).map(|r| r.id.clone()).collect();
                for id in ids {
                    self.stop_row(&id);
                }
            }
            Msg::Dismiss(id) => {
                if let Some(at) = self.ended.iter().position(|r| r.id == id) {
                    self.ended.remove(at);
                    self.recent_job_ends.remove(&id);
                    self.dismissed.insert(id);
                    self.dirty = true;
                }
            }
            Msg::ClearEnded => {
                for r in self.ended.drain(..) {
                    self.recent_job_ends.remove(&r.id);
                    self.dismissed.insert(r.id);
                }
                self.dirty = true;
            }
            Msg::Rescan => self.dirty = true,
            Msg::StopDsh(why) => {
                if self.dsh.is_some() {
                    self.dsh_gone();
                }
                self.failed = Some(why);
                self.dirty = true;
            }
            Msg::StopIdle(done) => {
                let busy = self.task_running() || self.live_rows().iter().any(|r| r.mcp_server().is_none() && !r.id.starts_with("last:"));
                if !busy && self.dsh.is_some() {
                    self.stop_dsh();
                    self.publish();
                }
                let _ = done.send(!busy);
            }
            Msg::Stream(key, msg) => self.stream(key, msg),
            Msg::Helpers(list, gone) => self.set_helpers(list, gone),
            Msg::HelperStop(f) => self.stop_helpers = Some(f),
            Msg::Quit(_) => {}
        }
    }

    fn set_helpers(&mut self, list: Vec<Helper>, gone: Option<(String, Status)>) {
        // (the gate's word can come after its dsh went)
        if self.dsh.is_none() {
            return;
        }
        let was = std::mem::take(&mut self.helpers);
        self.helpers = list
            .iter()
            .map(|h| {
                let id = h.row();
                was.iter().find(|r| r.id == id).cloned().unwrap_or_else(|| Row {
                    id,
                    kind: Kind::Helper,
                    label: if h.label.trim().is_empty() { "Subagent".into() } else { procs::first_line(&h.label) },
                    project: self.sessions.get(&h.root).map(|s| s.project.clone()).unwrap_or_default(),
                    status: Status::Running,
                    started_ms: h.since_ms,
                    ended_ms: 0,
                    ports: Vec::new(),
                })
            })
            .collect();
        let left: Vec<Row> = was.into_iter().filter(|r| !self.helpers.iter().any(|n| n.id == r.id)).collect();
        for r in left {
            let how = gone.as_ref().filter(|(id, _)| Helper::of_row(&r.id) == Some(id)).map_or(Status::Exited(None), |g| g.1);
            // (one that finished as its Stop was pressed did finish)
            let how = if how != Status::Exited(None) && self.user_stopped.contains(&r.id) { Status::Stopped } else { how };
            self.end(r, Some(how));
        }
    }

    fn stop_helper_rows(&mut self, ids: &[String]) {
        let Some(stop) = &self.stop_helpers else { return };
        let mut who = Vec::new();
        for r in self.helpers.iter_mut().filter(|r| ids.contains(&r.id) && r.status == Status::Running) {
            r.status = Status::Stopping;
            who.extend(Helper::of_row(&r.id).map(str::to_string));
            self.user_stopped.insert(r.id.clone());
        }
        if !who.is_empty() {
            stop(who);
        }
    }

    fn stream(&mut self, key: Key, msg: StreamMsg) {
        if debug() {
            let text = format!("{msg:?}");
            eprintln!("dsh-engine: {key:?} {}", text.chars().take(600).collect::<String>());
        }
        let Some(s) = self.sessions.get_mut(key.session()) else { return };
        match msg {
            StreamMsg::Item(v) => {
                match &key {
                    Key::Jobs(sess) => {
                        if let Some(jobs) = procs::jobs_of_frame(sess, &v) {
                            let before: HashSet<String> = s.jobs.iter().map(|j| j.id.clone()).collect();
                            let since = s.since_ms;
                            s.jobs = jobs;
                            let sess = sess.clone();
                            self.failed_jobs(&sess, &before, since);
                        }
                    }
                    Key::Terms(sess) => s.terminals = Terminal::list(sess, &v),
                    Key::State(_) => {
                        if let Some(r) = v.get("running").and_then(Value::as_bool) {
                            s.running = r;
                        }
                    }
                }
                self.dirty = true;
            }
            StreamMsg::Error(_) | StreamMsg::End => {
                let name = stream_name(&key);
                s.open.remove(name);
                s.retry_at = Some(Instant::now() + Duration::from_secs(2));
                self.dirty = true;
            }
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        // dsh stopped by itself
        if self.dsh.as_ref().is_some_and(|d| !d.inst.running()) {
            self.died();
        }
        self.open_streams();
        // the Stops under way
        let due: Vec<String> = self.stopping.iter().filter(|(_, s)| s.steps.first().is_some_and(|(at, _)| now >= s.since + *at)).map(|(k, _)| k.clone()).collect();
        for id in due {
            self.advance_stop(&id);
        }
        let scan_due = self.next_scan.is_some_and(|t| now >= t);
        if self.dirty || scan_due || (self.something_runs() && self.next_scan.is_none()) {
            self.dirty = false;
            self.scan();
            self.next_scan = self.something_runs().then(|| Instant::now() + SCAN_EVERY);
        }
        let live = self.live_rows().iter().filter(|r| r.mcp_server().is_none() && !r.desktop_app()).count();
        let stopping = self.stopping.keys().filter(|id| !id.starts_with("mcp:") && !id.starts_with("app:")).count();
        if self.dsh.is_some() && should_stop(self.screen_open, self.task_running(), live, stopping) {
            self.stop_dsh();
        }
        self.publish();
    }

    fn task_running(&self) -> bool {
        self.sessions.values().any(|s| s.running)
    }

    // ------------------------------------------------------------------ dsh

    fn start_dsh(&mut self) {
        self.failed = None;
        self.set_view(|v| v.dsh = DshState::Starting);
        let cfg = match (self.setup.config)() {
            Ok(mut c) => {
                c.home = self.setup.home.clone();
                c
            }
            Err(e) => {
                self.failed = Some(e);
                return;
            }
        };
        match Instance::start(&cfg, &self.quitting) {
            Ok(inst) => {
                let (routes, walled) = (cfg.routes.clone(), inst.walled);
                self.set_view(|v| (v.routes, v.walled) = (routes, walled));
                let mux = inst.client.mux().ok();
                let cgroup = platform::proc::cgroup(inst.pid);
                self.dsh_ms = inst.started_ms;
                *self.client.lock().unwrap_or_else(|e| e.into_inner()) = Some(inst.client.clone());
                self.dsh = Some(LiveDsh { inst, mux, cgroup });
                for s in self.sessions.values_mut() {
                    s.open.clear();
                    s.retry_at = None;
                }
                self.discover_sessions();
                self.dirty = true;
            }
            Err(e) => self.failed = Some(e),
        }
    }

    /// Sessions working now that the screen didn't name (a subagent's, one started elsewhere).
    fn discover_sessions(&mut self) {
        let Some(d) = &self.dsh else { return };
        let Ok(v) = d.inst.call("session/list", json!({"_request": {}}), Duration::from_secs(5)) else { return };
        let Ok(v) = super::client::inner(v) else { return };
        for item in v.get("items").and_then(Value::as_array).into_iter().flatten() {
            let Some(id) = item.get("sessionId").and_then(Value::as_str) else { continue };
            let running = item.get("running").and_then(Value::as_bool).unwrap_or(false);
            let cwd = item.get("cwd").and_then(Value::as_str).unwrap_or("");
            match self.sessions.get_mut(id) {
                Some(s) => {
                    if s.project.is_empty() {
                        s.project = cwd.to_string();
                    }
                }
                None if running => {
                    self.sessions.insert(id.to_string(), Session { project: cwd.to_string(), running, since_ms: run::now_ms(), ..Default::default() });
                }
                None => {}
            }
        }
    }

    fn open_streams(&mut self) {
        let Some(d) = &self.dsh else { return };
        let Some(mux) = &d.mux else { return };
        if mux.is_closed() {
            return;
        }
        let now = Instant::now();
        for (id, s) in self.sessions.iter_mut() {
            if s.retry_at.is_some_and(|t| now < t) {
                continue;
            }
            s.retry_at = None;
            for key in [Key::Jobs(id.clone()), Key::Terms(id.clone()), Key::State(id.clone())] {
                let name = stream_name(&key);
                if s.open.contains(name) {
                    continue;
                }
                let (endpoint, args) = match &key {
                    Key::Jobs(sess) => ("job/list", json!({"request": {"sessionId": sess}})),
                    Key::Terms(sess) => ("terminal/watch", json!({"sessionId": sess})),
                    Key::State(sess) => ("session/observeState", json!({"request": {"sessionId": sess}})),
                };
                let tx = self.tx.clone();
                let k = key.clone();
                if mux.open_with(endpoint, args, move |m| tx.send(Msg::Stream(k.clone(), m)).is_ok()).is_ok() {
                    s.open.insert(name.to_string());
                } else {
                    s.retry_at = Some(now + Duration::from_secs(2));
                }
            }
        }
    }

    fn drop_dsh(&mut self) {
        // dsh ends its scopes whole as it exits
        self.free_apps();
        *self.client.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(mut d) = self.dsh.take() {
            d.mux = None;
            d.inst.stop(Duration::from_secs(5));
        }
        for s in self.sessions.values_mut() {
            s.open.clear();
            s.running = false;
            s.jobs.clear();
            s.terminals.clear();
        }
        self.helpers.clear();
    }

    /// dsh stopped by itself.
    fn died(&mut self) {
        let why = self.dsh.as_ref().map(|d| d.inst.log_tail(12)).unwrap_or_default();
        self.failed = Some(format!("DeepSeek Harness stopped.{}", if why.is_empty() { String::new() } else { format!("\n{why}") }));
        self.dsh_gone();
    }

    /// dsh died, or the panel stops it because it can't trust it (its gate went): what it ran ends
    /// with it, as its own quit would have ended it. The rows end as stopped (their clocks stop),
    /// then whatever it left still running is ended; not what an earlier dsh left (those rows keep
    /// their Stop).
    fn dsh_gone(&mut self) {
        for row in ended_with_dsh(&self.live_rows()) {
            self.end(row, Some(Status::Stopped));
        }
        // a job that ended as dsh died stays listed: with dsh's list gone, nothing can say it was
        // a foreground call's
        self.recent_job_ends.clear();
        self.drop_dsh();
        let keep: Vec<Targets> = self.last_time.iter().map(|(_, t)| t.clone()).collect();
        self.sweep_but(&keep);
        self.built = Built::default();
        self.dirty = true;
    }

    /// Stops dsh so that its clean-up runs, then whatever it left.
    fn stop_dsh(&mut self) {
        self.drop_dsh();
        self.sweep();
        self.built = Built::default();
        self.dirty = true;
    }

    /// Ends whatever still carries the Code screen's dsh marks or is in a group or scope it used
    /// (dsh is gone by now): SIGTERM, then SIGKILL after [`GRACE`].
    fn sweep(&mut self) {
        self.sweep_but(&[]);
    }

    /// [`Self::sweep`], leaving the processes of `keep` (by pid, group or scope).
    fn sweep_but(&mut self, keep: &[Targets]) {
        let kept = |p: &Proc| {
            keep.iter().any(|t| t.pids.contains(&(p.pid, p.start)) || t.pgids.contains(&p.pgid) || p.cgroup.as_ref().is_some_and(|c| t.cgroups.contains(c)))
        };
        let left: Vec<Proc> = self.find(0, 0).into_iter().filter(|p| p.app.is_none() && !kept(p)).collect();
        if left.is_empty() {
            return;
        }
        let mut t = Targets::default();
        for p in &left {
            if !t.pids.contains(&(p.pid, p.start)) {
                t.pids.push((p.pid, p.start));
            }
            if let Some(cg) = &p.cgroup
                && procs::is_dsh_scope(cg)
                && !t.cgroups.contains(cg)
            {
                t.cgroups.push(cg.clone());
            }
        }
        signal_targets(&t, Sig::Term, 0, self.dsh_ms);
        let end = Instant::now() + GRACE;
        while Instant::now() < end && alive(&t, self.dsh_ms) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if alive(&t, self.dsh_ms) {
            signal_targets(&t, Sig::Kill, 0, self.dsh_ms);
        }
    }

    fn quit(&mut self) {
        // everything listed: SIGTERM at once (dsh's own Stop for commands is slower than its exit)
        let mut all = Targets::default();
        for t in self.built.targets.values().chain(self.last_time.iter().map(|(_, t)| t)).chain(self.stopping.values().map(|s| &s.targets)).filter(|t| !t.app) {
            for p in &t.pids {
                if !all.pids.contains(p) {
                    all.pids.push(*p);
                }
            }
            for g in &t.pgids {
                if !all.pgids.contains(g) {
                    all.pgids.push(*g);
                }
            }
            for c in &t.cgroups {
                if !all.cgroups.contains(c) {
                    all.cgroups.push(c.clone());
                }
            }
        }
        let dsh_pid = self.dsh.as_ref().map_or(0, |d| d.inst.pid);
        self.free_apps();
        signal_targets(&all, Sig::Term, dsh_pid, self.dsh_ms);
        self.drop_dsh();
        self.sweep();
        if alive(&all, self.dsh_ms) {
            let end = Instant::now() + GRACE;
            while Instant::now() < end && alive(&all, self.dsh_ms) {
                std::thread::sleep(Duration::from_millis(100));
            }
            signal_targets(&all, Sig::Kill, 0, self.dsh_ms);
        }
        self.last_time.clear();
        self.stopping.clear();
        self.built = Built::default();
        self.save();
        self.set_view(|v| {
            v.rows.clear();
            v.dsh = DshState::Off;
            v.task_running = false;
            v.tasks = 0;
            v.port = 0;
        });
    }

    /// Moves apps opened on the desktop out of dsh's scopes, into scopes of their own: dsh ends a
    /// scope whole, when its command is stopped and all of them when it exits. (Where the user has
    /// no service manager there are no scopes, and nothing to move.)
    fn free_apps(&mut self) {
        let mut apps = Apps::new(self.dsh_ms);
        let mut scopes: HashSet<String> = self.recorded.cgroups.clone();
        scopes.extend(self.built.targets.values().flat_map(|t| t.cgroups.iter().cloned()));
        // (a command's scope may be younger than the last scan)
        if let Some(d) = &self.dsh {
            scopes.extend(platform::proc::all_facts().iter().filter_map(|f| platform::proc::cgroup(f.pid)).filter(|c| procs::is_dsh_scope(c) && procs::scope_owner(c) == Some(d.inst.pid)));
        }
        let mut by_app: HashMap<i32, Vec<i32>> = HashMap::new();
        for scope in scopes {
            for pid in platform::proc::cgroup_pids(&scope) {
                let (Some(app), Some((_, start))) = (apps.of(pid), platform::proc::stat(pid)) else { continue };
                let tries = self.moved.entry((pid, start)).or_default();
                if *tries < 3 {
                    *tries += 1;
                    by_app.entry(app).or_default().push(pid);
                }
            }
        }
        for (app, pids) in by_app {
            let unit = format!("app-llm-panel-opened-{app}-{:08x}.scope", fastrand::u32(..));
            if let Err(e) = platform::proc::own_scope(&pids, &unit)
                && debug()
            {
                eprintln!("dsh-engine: {pids:?} couldn't be moved to {unit}: {e}");
            }
        }
    }

    // ------------------------------------------------------------------ scan

    /// The processes of the Code screen's dsh: its tree, what carries its marks, what is in a group
    /// or scope its agent processes were seen in. `dsh_pid` 0: dsh is gone (only marks, groups
    /// and scopes count). Processes that started before `since_ms` count only by group or scope.
    fn find(&self, dsh_pid: i32, since_ms: u64) -> Vec<Proc> {
        let home = &self.setup.home;
        let facts = platform::proc::all_facts();
        let me = std::process::id() as i32;
        let mut tree: HashSet<i32> = HashSet::new();
        if dsh_pid > 0 {
            let mut todo = vec![dsh_pid];
            while let Some(p) = todo.pop() {
                for f in facts.iter().filter(|f| f.ppid == p) {
                    if tree.insert(f.pid) {
                        todo.push(f.pid);
                    }
                }
            }
        }
        let groups: HashSet<i32> = self
            .recorded
            .pgids
            .iter()
            .filter(|(g, m)| facts.iter().any(|f| f.pgid == **g && m.contains(&(f.pid, f.start))))
            .map(|(g, _)| *g)
            .collect();
        let mut apps = Apps::new(self.dsh_ms);
        let scope_pids: HashSet<i32> = self.recorded.cgroups.iter().flat_map(|c| platform::proc::cgroup_pids(c)).collect();
        let mut out = Vec::new();
        self.starting.set(false);
        let young = run::now_ms().saturating_sub(STARTING_MS);
        for f in &facts {
            if f.pid == me || f.pid == dsh_pid || f.pid <= 1 {
                continue;
            }
            let in_tree = tree.contains(&f.pid);
            let in_group = groups.contains(&f.pgid) || scope_pids.contains(&f.pid);
            if !in_tree && !in_group && f.start_ms + 1000 < since_ms && !self.apps.contains(&(f.pid, f.start)) {
                continue;
            }
            let Some(env) = platform::proc::env_values(f.pid, &["DSH_SHELL", "DSH_SESSION_ID", "DSH_PROFILE_DIR", run::MARK_ENV, super::mcp::MARK_ENV]) else {
                if in_tree || in_group {
                    out.push(Proc { app: apps.of(f.pid), ..self.proc_of(f, None, false, None, None) });
                }
                continue;
            };
            if f.start_ms > young && env.iter().all(Option::is_none) && platform::proc::starting(f.pid) {
                self.starting.set(true);
            }
            let marked = env[3].as_deref().is_some_and(|m| same_path(m, home))
                || env[2].as_deref().is_some_and(|d| PathBuf::from(d).starts_with(home));
            let cgroup = platform::proc::cgroup(f.pid);
            let in_scope = cgroup.as_deref().is_some_and(|c| procs::is_dsh_scope(c) && (procs::scope_owner(c) == Some(dsh_pid) || self.recorded.cgroups.contains(c)));
            if !(in_tree || in_group || in_scope || marked) {
                continue;
            }
            // dsh's commands carry DSH_SHELL (and DSH_SESSION_ID); a terminal and what runs in it
            // carry dsh's own environment and DSH_SESSION_ID
            let agent = env[0].is_some() || env[1].is_some();
            let terminal = if env[0].is_none() { env[1].clone() } else { None };
            // an MCP server dsh runs carries its name (and never dsh's own marks)
            let mcp = if agent { None } else { env[4].clone() };
            out.push(Proc { app: apps.of(f.pid), ..self.proc_of(f, cgroup, agent, terminal, mcp) });
        }
        out
    }

    fn proc_of(&self, f: &platform::proc::Facts, cgroup: Option<String>, agent: bool, session: Option<String>, mcp: Option<String>) -> Proc {
        Proc {
            pid: f.pid,
            ppid: f.ppid,
            pgid: f.pgid,
            sid: f.sid,
            tpgid: f.tpgid,
            start: f.start,
            start_ms: f.start_ms,
            cmd: platform::proc::cmdline(f.pid).map(|c| procs::command_text(&c)).unwrap_or_default(),
            cwd: platform::proc::cwd(f.pid).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            cgroup: cgroup.or_else(|| platform::proc::cgroup(f.pid)),
            agent,
            terminal_session: session,
            mcp,
            app: None,
        }
    }

    fn scan(&mut self) {
        let (dsh_pid, dsh_ms, dsh_cgroup) = match &self.dsh {
            Some(d) => (d.inst.pid, d.inst.started_ms, d.cgroup.clone()),
            None => (0, u64::MAX, None),
        };
        if self.dsh.is_some() && self.task_running() {
            self.discover_sessions();
        }
        // with dsh gone, whatever carries its marks counts
        let since = if dsh_pid > 0 { dsh_ms } else { 0 };
        let found = self.find(dsh_pid, since);
        // dsh died as its processes were read: its commands no longer hang under it and would be
        // listed again as strays
        if dsh_pid > 0 && self.dsh.as_ref().is_some_and(|d| !d.inst.running()) {
            self.died();
            // (an app it opened is still there)
            return self.scan();
        }
        self.apps = found.iter().filter(|p| p.app.is_some()).map(|p| (p.pid, p.start)).collect();
        if !self.apps.is_empty() {
            self.free_apps();
            self.moved.retain(|p, _| self.apps.contains(p));
            for (_, t) in &mut self.last_time {
                t.pids.retain(|p| !self.apps.contains(p));
            }
        }
        // what started before this dsh is from last time (listed apart)
        let last_pids: HashSet<i32> = self.last_time.iter().flat_map(|(_, t)| t.pids.iter().map(|p| p.0)).collect();
        let mut current: Vec<Proc> = Vec::new();
        // a group is followed only while a process seen in it is in it (its number is then nobody else's)
        self.recorded.pgids.retain(|g, members| {
            members.retain(|&(p, s)| group_of(p, s) == Some(*g));
            !members.is_empty()
        });
        for p in found {
            if last_pids.contains(&p.pid) {
                continue;
            }
            if p.agent && p.app.is_none() {
                if p.pgid > 0 && p.pgid != dsh_pid {
                    let members = self.recorded.pgids.entry(p.pgid).or_default();
                    if !members.contains(&(p.pid, p.start)) {
                        members.push((p.pid, p.start));
                    }
                }
                if let Some(cg) = &p.cgroup
                    && procs::is_dsh_scope(cg)
                {
                    self.recorded.cgroups.insert(cg.clone());
                }
            }
            current.push(p);
        }
        if debug() {
            eprintln!("dsh-engine: scan, dsh {dsh_pid}");
            for p in &current {
                let cg = p.cgroup.as_deref().unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
                eprintln!("dsh-engine:   {} <- {} pg {} sid {} agent {} {:?} [{cg}] {}", p.pid, p.ppid, p.pgid, p.sid, p.agent, p.terminal_session, p.cmd.chars().take(90).collect::<String>());
            }
        }
        // an agent process not listed yet (younger than a second, or its job on its way) is
        // looked at again
        self.agent_seen = current.iter().any(|p| p.agent && p.app.is_none());
        let mut pids: Vec<i32> = current.iter().map(|p| p.pid).collect();
        pids.extend(last_pids.iter().copied());
        let ports = platform::proc::listening_ports(&pids);
        let jobs: Vec<Job> = self.sessions.values().flat_map(|s| s.jobs.iter().cloned()).collect();
        let terminals: Vec<Terminal> = self.sessions.values().flat_map(|s| s.terminals.iter().cloned()).collect();
        let projects: HashMap<String, String> = self.sessions.iter().map(|(k, s)| (k.clone(), s.project.clone())).collect();
        let stopping: HashSet<String> = self.stopping.keys().cloned().collect();
        let servers: HashMap<String, String> = self.setup.mcp.as_ref().map(|m| m.servers().into_iter().map(|(n, g)| (n, g.target)).collect()).unwrap_or_default();
        self.built = procs::build(&Inputs {
            dsh_pid,
            dsh_cgroup: dsh_cgroup.as_deref(),
            procs: &current,
            jobs: &jobs,
            terminals: &terminals,
            projects: &projects,
            ports: &ports,
            stopping: &stopping,
            servers: &servers,
            now_ms: run::now_ms(),
        });
        // rows from last time: still running?
        self.last_time.retain_mut(|(row, t)| {
            t.pids.retain(|&(p, s)| platform::proc::same_process(p, s));
            let mut ports_of: Vec<u16> = t.pids.iter().flat_map(|(p, _)| ports.get(p).cloned().unwrap_or_default()).collect();
            ports_of.sort_unstable();
            ports_of.dedup();
            row.ports = ports_of;
            row.status = if stopping.contains(&row.id) { Status::Stopping } else { Status::Running };
            !t.pids.is_empty()
        });
        // Stops that are done: the processes are gone
        let done: Vec<String> = self
            .stopping
            .iter()
            .filter(|(id, s)| !alive(&s.targets, self.dsh_ms) && (s.steps.iter().all(|(_, st)| *st != Step::Term) || !self.built.rows.iter().any(|r| &r.id == *id)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in done {
            self.stopping.remove(&id);
            self.end_stopped(&id);
        }
        let named: HashSet<&String> = self.built.rows.iter().map(|r| &r.id).collect();
        self.dismissed.retain(|id| named.contains(id));
        self.save();
    }

    /// The rows that live (running or stopping), oldest first.
    fn live_rows(&self) -> Vec<Row> {
        let ended: HashSet<&str> = self.ended.iter().map(|r| r.id.as_str()).collect();
        let mut rows: Vec<Row> =
            self.built.rows.iter().filter(|r| !ended.contains(r.id.as_str()) && !self.dismissed.contains(&r.id)).cloned().collect();
        rows.extend(self.last_time.iter().map(|(r, _)| r.clone()));
        rows.extend(self.helpers.iter().filter(|r| !ended.contains(r.id.as_str())).cloned());
        rows.sort_by(|a, b| (a.started_ms, &a.id).cmp(&(b.started_ms, &b.id)));
        rows
    }

    /// A row whose Stop is done: it ends as "stopped".
    fn end_stopped(&mut self, id: &str) {
        let row = self.shown_live.get(id).cloned().or_else(|| self.live_rows().into_iter().find(|r| r.id == id));
        if let Some(row) = row {
            self.end(row, Some(Status::Stopped));
        }
    }

    /// `row` ended: how, if `status` doesn't say (a Stop pressed for it says "stopped"; else
    /// dsh's job or terminal says, or "exited" without a code). A command whose job dsh dropped
    /// was a foreground call: its row just goes.
    fn end(&mut self, mut row: Row, status: Option<Status>) {
        if self.ended.iter().any(|e| e.id == row.id) || self.dismissed.contains(&row.id) {
            return;
        }
        let now = run::now_ms();
        let by_user = self.user_stopped.remove(&row.id);
        // an MCP server closed with dsh, or because dsh isn't given it any more (another project):
        // nothing to show
        if status.is_none()
            && !by_user
            && let Some(name) = row.mcp_server()
            && (self.dsh.is_none() || self.setup.mcp.as_ref().is_none_or(|m| m.servers().get(name).is_none_or(|g| g.stopped)))
        {
            return;
        }
        let parts: Vec<&str> = row.id.splitn(3, ':').collect();
        let (status, ended_ms, by_itself) = match (status, by_user) {
            (Some(s), _) => (s, now, false),
            (None, true) => (Status::Stopped, now, false),
            (None, false) => match (row.kind, parts.as_slice()) {
                (Kind::Background, ["job", session, job]) => {
                    let Some(j) = self.sessions.get(*session).and_then(|s| s.jobs.iter().find(|j| j.id == *job)) else { return };
                    (j.ended().unwrap_or(Status::Exited(None)), j.finished_ms.unwrap_or(now), true)
                }
                (Kind::Terminal, ["term", session, term]) => {
                    let t = self.sessions.get(*session).and_then(|s| s.terminals.iter().find(|t| t.id == *term));
                    (t.and_then(Terminal::ended).unwrap_or(Status::Exited(None)), now, false)
                }
                _ => (Status::Exited(None), now, false),
            },
        };
        if by_itself {
            self.recent_job_ends.insert(row.id.clone(), Instant::now());
        }
        row.status = status;
        row.ended_ms = ended_ms.max(row.started_ms).max(1);
        row.ports.clear();
        self.ended.push(row);
        self.dirty = true;
    }

    /// A command job dsh registered as failed (never started) is listed as failed, once.
    fn failed_jobs(&mut self, session: &str, before: &HashSet<String>, since_ms: u64) {
        let Some(s) = self.sessions.get(session) else { return };
        let project = s.project.clone();
        let failed: Vec<Job> = s
            .jobs
            .iter()
            .filter(|j| j.is_command() && j.status == "failed" && !before.contains(&j.id) && j.started_ms + 2000 >= since_ms)
            .cloned()
            .collect();
        for j in failed {
            let id = format!("job:{session}:{}", j.id);
            if self.ended.iter().any(|e| e.id == id) || self.dismissed.contains(&id) {
                continue;
            }
            let row = Row {
                id,
                kind: Kind::Background,
                label: procs::first_line(&j.label),
                project: project.clone(),
                status: Status::Failed,
                started_ms: j.started_ms,
                ended_ms: j.finished_ms.unwrap_or(j.started_ms).max(j.started_ms).max(1),
                ports: Vec::new(),
            };
            self.recent_job_ends.insert(row.id.clone(), Instant::now());
            self.ended.push(row);
            self.dirty = true;
        }
    }

    fn publish(&mut self) {
        servers_back(&self.built.rows, &mut self.ended);
        let live = self.live_rows();
        let live_ids: HashSet<String> = live.iter().map(|r| r.id.clone()).collect();
        // what was live and isn't any more has ended
        let gone: Vec<Row> = self.shown_live.values().filter(|r| !live_ids.contains(&r.id)).cloned().collect();
        for r in gone {
            self.end(r, None);
        }
        // a foreground call's job leaves dsh's list as soon as the call has its result
        let recent: Vec<(String, Instant)> = self.recent_job_ends.iter().map(|(k, v)| (k.clone(), *v)).collect();
        for (id, at) in recent {
            let listed = match id.splitn(3, ':').collect::<Vec<_>>().as_slice() {
                ["job", session, job] => self.sessions.get(*session).is_none_or(|s| s.jobs.iter().any(|j| j.id == *job)),
                _ => true,
            };
            if !listed {
                self.ended.retain(|r| r.id != id);
                self.recent_job_ends.remove(&id);
                self.dirty = true;
            } else if at.elapsed() > FOREGROUND_GRACE {
                self.recent_job_ends.remove(&id);
            }
        }
        // a group's number came back while an ended row still had it
        for e in &mut self.ended {
            if live_ids.contains(&e.id) {
                e.id = format!("{}~{}", e.id, e.ended_ms);
            }
        }
        self.user_stopped.retain(|id| live_ids.contains(id));
        self.shown_live = live.iter().map(|r| (r.id.clone(), r.clone())).collect();
        let mut rows = live;
        rows.extend(self.ended.iter().cloned());
        rows.sort_by(|a, b| (a.started_ms, &a.id).cmp(&(b.started_ms, &b.id)));
        let task = self.task_running();
        let tasks = self.sessions.values().filter(|s| s.running).count();
        let dsh = match (&self.dsh, &self.failed) {
            (Some(_), _) => DshState::Ready,
            (None, Some(why)) => DshState::Failed(why.clone()),
            (None, None) => DshState::Off,
        };
        let port = self.dsh.as_ref().map_or(0, |d| d.inst.port);
        let pid = self.dsh.as_ref().map_or(0, |d| d.inst.pid);
        let changed = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            v.rows != rows || v.task_running != task || v.tasks != tasks || v.dsh != dsh || v.port != port || v.pid != pid
        };
        if changed {
            self.set_view(|v| {
                v.rows = rows;
                v.task_running = task;
                v.tasks = tasks;
                v.dsh = dsh;
                v.port = port;
                v.pid = pid;
            });
        }
    }

    fn set_view(&self, f: impl FnOnce(&mut View)) {
        {
            let mut v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut v);
            v.seq += 1;
        }
        self.setup.repaint.request_repaint();
    }

    // ------------------------------------------------------------------ crash safety

    fn save(&mut self) {
        let mut targets = self.built.targets.clone();
        for (r, t) in &self.last_time {
            targets.insert(r.id.clone(), t.clone());
        }
        let (pid, start) = self.dsh.as_ref().map_or((0, 0), |d| (d.inst.pid, d.inst.start));
        let saved = procs::save(platform::proc::boot_id(), pid, start, self.dsh_ms, &self.live_rows(), &targets);
        let text = serde_json::to_string_pretty(&saved).unwrap_or_default();
        if text != self.saved_text {
            let _ = crate::store::write_atomic(&self.setup.state_file, text.as_bytes());
            self.saved_text = text;
        }
    }

    /// The rows from last time: the saved list's processes that still run, and anything else
    /// that carries the Code screen's dsh marks (the old dsh itself is stopped first, so that its
    /// own clean-up runs).
    fn load_last_time(&mut self) {
        let saved: Saved = std::fs::read(&self.setup.state_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let boot = platform::proc::boot_id();
        // the old dsh: the same process (this boot, same start), still carrying this home's mark
        let old_dsh = saved.dsh_pid > 0
            && saved.boot == boot
            && platform::proc::same_process(saved.dsh_pid, saved.dsh_start)
            && platform::proc::env_values(saved.dsh_pid, &[run::MARK_ENV]).is_some_and(|e| e[0].as_deref().is_some_and(|m| same_path(m, &self.setup.home)));
        if old_dsh {
            self.dsh_ms = saved.dsh_ms;
            self.recorded.cgroups.extend(saved.rows.iter().flat_map(|r| r.cgroups.iter().filter(|c| procs::is_dsh_scope(c)).cloned()));
            self.free_apps();
            platform::proc::signal(saved.dsh_pid, if platform::WINDOWS { Sig::Int } else { Sig::Term });
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end && platform::proc::same_process(saved.dsh_pid, saved.dsh_start) {
                std::thread::sleep(Duration::from_millis(50));
            }
            if platform::proc::same_process(saved.dsh_pid, saved.dsh_start) {
                platform::proc::signal(saved.dsh_pid, Sig::Kill);
            }
        }
        if self.dsh_ms == 0 && saved.boot == boot {
            self.dsh_ms = saved.dsh_ms;
        }
        let mut rows = procs::from_last_time(&saved, boot.as_deref(), group_of);
        let mut apps = Apps::new(self.dsh_ms);
        for (_, t) in &mut rows {
            t.pids.retain(|&(p, _)| apps.of(p).is_none());
        }
        rows.retain(|(_, t)| !t.pids.is_empty());
        for (_, t) in &rows {
            for &(p, s) in &t.pids {
                if let Some(g) = group_of(p, s).filter(|g| t.pgids.contains(g)) {
                    self.recorded.pgids.entry(g).or_default().push((p, s));
                }
            }
            self.recorded.cgroups.extend(t.cgroups.iter().cloned());
        }
        let known: HashSet<i32> = rows.iter().flat_map(|(_, t)| t.pids.iter().map(|p| p.0)).collect();
        // marked processes the file didn't name (it may be older, or gone)
        let (opened, found): (Vec<Proc>, Vec<Proc>) = self.find(0, 0).into_iter().partition(|p| p.app.is_some());
        // (apps an earlier dsh opened stay the user's, each with its row)
        self.apps = opened.iter().map(|p| (p.pid, p.start)).collect();
        let marked: Vec<Proc> = found.into_iter().filter(|p| p.agent && !known.contains(&p.pid)).collect();
        let (projects, ports) = (HashMap::new(), HashMap::new());
        let b = procs::build(&Inputs {
            dsh_pid: 0,
            dsh_cgroup: None,
            procs: &marked,
            jobs: &[],
            terminals: &[],
            projects: &projects,
            ports: &ports,
            stopping: &HashSet::new(),
            servers: &HashMap::new(),
            now_ms: run::now_ms(),
        });
        for mut r in b.rows {
            let t = b.targets.get(&r.id).cloned().unwrap_or_default();
            r.id = format!("last:{}", r.id);
            (r.kind, r.status) = (Kind::Leftover, Status::Running);
            rows.push((r, t));
        }
        self.last_time = rows;
        self.dirty = true;
    }

    // ------------------------------------------------------------------ stop

    fn stop_row(&mut self, id: &str) {
        if Helper::of_row(id).is_some() {
            return self.stop_helper_rows(&[id.to_string()]);
        }
        if self.stopping.contains_key(id) {
            return;
        }
        let rows = self.live_rows();
        let Some(row) = rows.iter().find(|r| r.id == id) else { return };
        self.user_stopped.insert(id.to_string());
        if !row.desktop_app() {
            // (dsh ends a command's scope whole)
            self.free_apps();
        }
        let targets = self
            .built
            .targets
            .get(id)
            .cloned()
            .or_else(|| self.last_time.iter().find(|(r, _)| r.id == id).map(|(_, t)| t.clone()))
            .unwrap_or_default();
        let dsh_pid = self.dsh.as_ref().map_or(0, |d| d.inst.pid);
        let parts: Vec<&str> = id.splitn(3, ':').collect();
        let steps = match (row.kind, row.status, parts.as_slice()) {
            (Kind::Background, Status::Running | Status::Stopping, ["job", session, job]) => {
                let killed = self.dsh.as_ref().is_some_and(|d| d.inst.client.kill_job(session, job).is_ok());
                if killed { vec![(GRACE, Step::Term), (GRACE * 2, Step::Kill)] } else { now_then_kill() }
            }
            // an MCP server: dsh closes it once its patch turns it off (stdin, SIGTERM 2 s later,
            // SIGKILL 2 s after that); a signal alone would only make dsh start it again
            (Kind::Process, Status::Running | Status::Stopping, ["mcp", name, _]) => match self.setup.mcp.as_ref().map(|m| m.stop(name)) {
                Some(Ok(true)) => vec![(MCP_GRACE, Step::Term), (MCP_GRACE + GRACE, Step::Kill)],
                _ => now_then_kill(),
            },
            (Kind::Terminal, Status::Running | Status::Stopping, ["term", session, term]) => {
                // a Ctrl+C to what runs in the terminal's front, then dsh closes it
                if let Some((pgid, pids)) = self.built.front.get(id)
                    && pids.iter().any(|&(p, s)| platform::proc::same_process(p, s))
                {
                    if platform::WINDOWS {
                        for &(p, _) in pids {
                            platform::proc::signal(p, Sig::Int);
                        }
                    } else {
                        let t = Targets { pgids: vec![*pgid], pids: pids.clone(), ..Default::default() };
                        signal_groups(&t, Sig::Int, dsh_pid, &mut Apps::new(self.dsh_ms));
                    }
                }
                vec![
                    (Duration::from_millis(800), Step::Close(session.to_string(), term.to_string())),
                    (Duration::from_millis(800) + GRACE, Step::Term),
                    (Duration::from_millis(800) + GRACE * 2, Step::Kill),
                ]
            }
            _ => now_then_kill(),
        };
        let since = self.dsh_ms;
        let mut st = Stopping { targets, since: Instant::now(), steps };
        // a step due now runs now
        while st.steps.first().is_some_and(|(at, _)| at.is_zero()) {
            let (_, step) = st.steps.remove(0);
            run_step(&step, &st.targets, self.dsh.as_ref(), dsh_pid, since);
        }
        self.stopping.insert(id.to_string(), st);
        self.dirty = true;
        self.scan();
        self.publish();
    }

    fn advance_stop(&mut self, id: &str) {
        let since = self.dsh_ms;
        let dsh_pid = self.dsh.as_ref().map_or(0, |d| d.inst.pid);
        let Some(st) = self.stopping.get_mut(id) else { return };
        let now = Instant::now();
        while st.steps.first().is_some_and(|(at, _)| now >= st.since + *at) {
            let (_, step) = st.steps.remove(0);
            // nothing left to signal: skip what is only signals
            if matches!(step, Step::Term | Step::Kill) && !alive(&st.targets, since) {
                continue;
            }
            run_step(&step, &st.targets, self.dsh.as_ref(), dsh_pid, since);
        }
        if st.steps.is_empty() && !alive(&st.targets, since) {
            self.stopping.remove(id);
            self.end_stopped(id);
        }
        self.dirty = true;
    }
}

/// `LLM_PANEL_DSH_LOG=1`: what dsh's streams send, and the Stops, on stderr.
fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LLM_PANEL_DSH_LOG").is_ok_and(|v| v == "1"))
}

fn now_then_kill() -> Vec<(Duration, Step)> {
    vec![(Duration::ZERO, Step::Term), (GRACE, Step::Kill)]
}

fn stream_name(k: &Key) -> &'static str {
    match k {
        Key::Jobs(_) => "jobs",
        Key::Terms(_) => "terminals",
        Key::State(_) => "state",
    }
}

fn same_path(a: &str, b: &std::path::Path) -> bool {
    PathBuf::from(a) == b
}

/// The process group a process is in, if it still is the same one.
fn group_of(pid: i32, start: u64) -> Option<i32> {
    platform::proc::facts_of(pid).filter(|f| f.start == start).map(|f| f.pgid)
}

fn run_step(step: &Step, t: &Targets, dsh: Option<&LiveDsh>, dsh_pid: i32, since_ms: u64) {
    match step {
        Step::Close(session, term) => {
            if let Some(d) = dsh {
                let _ = d.inst.client.close_terminal(session, term);
            }
        }
        Step::Term => signal_targets(t, Sig::Term, dsh_pid, since_ms),
        Step::Kill => signal_targets(t, Sig::Kill, dsh_pid, since_ms),
    }
}

/// Any of the targets still runs. An app opened on the desktop from the same scope doesn't count
/// (see [`signal_targets`]).
fn alive(t: &Targets, since_ms: u64) -> bool {
    let mut apps = Apps::new(since_ms);
    let mut counts = |p: i32| t.app || apps.of(p).is_none();
    t.pids.iter().any(|&(p, s)| platform::proc::same_process(p, s) && counts(p)) || t.cgroups.iter().any(|c| platform::proc::cgroup_pids(c).into_iter().any(&mut counts))
}

/// Signals the targets: each scope's processes (SIGKILL: the whole scope at once), each process
/// group while one of the recorded processes is in it, and each recorded process that is still
/// the same one. Never dsh itself or this process; nor an app opened on the desktop ([`Apps`]; since
/// `since_ms`), unless it's the target: then the rest of its scope and group is signalled one by one.
fn signal_targets(t: &Targets, sig: Sig, dsh_pid: i32, since_ms: u64) {
    let me = std::process::id() as i32;
    let mut apps = Apps::new(since_ms);
    for cg in &t.cgroups {
        // (killed one by one, a process can start another meanwhile: looked at again)
        for _ in 0..if sig == Sig::Kill { 5 } else { 1 } {
            let all = platform::proc::cgroup_pids(cg);
            let theirs: Vec<i32> = all.iter().copied().filter(|&p| p != me && p != dsh_pid && p > 1 && apps.of(p).is_none()).collect();
            if theirs.is_empty() || (sig == Sig::Kill && !all.iter().any(|&p| apps.of(p).is_some()) && platform::proc::cgroup_kill(cg)) {
                break;
            }
            for pid in theirs {
                platform::proc::signal(pid, sig);
            }
            if sig == Sig::Kill {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    signal_groups(t, sig, dsh_pid, &mut apps);
    for &(p, s) in &t.pids {
        if p != me && p != dsh_pid && platform::proc::same_process(p, s) && (t.app || apps.of(p).is_none()) {
            if sig == Sig::Kill && platform::WINDOWS {
                platform::proc::kill_tree(p);
            } else {
                platform::proc::signal(p, sig);
            }
        }
    }
}

/// An MCP server's row has the same id each time dsh starts it (it starts one as a short probe
/// first, and again when it's turned back on): one that ended and has a later process runs again.
/// An end nobody asked for is dropped (a scan fell between two processes); a Stop stays listed,
/// under an id of its own.
fn servers_back(built: &[Row], ended: &mut Vec<Row>) {
    ended.retain_mut(|e| {
        let back = e.mcp_server().is_some() && built.iter().any(|r| r.id == e.id && r.started_ms > e.started_ms);
        if back && e.status != Status::Exited(None) {
            e.id = format!("{}~{}", e.id, e.ended_ms);
            return true;
        }
        !back
    });
}

/// The groups of [`signal_targets`]: each only while one of the recorded processes is in it.
fn signal_groups(t: &Targets, sig: Sig, dsh_pid: i32, apps: &mut Apps) {
    let me = std::process::id() as i32;
    for &g in &t.pgids {
        if g <= 1 || g == dsh_pid || !t.pids.iter().any(|&(p, s)| p != me && p != dsh_pid && group_of(p, s) == Some(g)) {
            continue;
        }
        let members: Vec<platform::proc::Facts> = platform::proc::all_facts().into_iter().filter(|f| f.pgid == g).collect();
        if members.iter().any(|f| apps.of(f.pid).is_some()) {
            for f in members {
                if f.pid != me && f.pid != dsh_pid && apps.of(f.pid).is_none() && platform::proc::same_process(f.pid, f.start) {
                    platform::proc::signal(f.pid, sig);
                }
            }
        } else {
            platform::proc::signal_group(g, sig);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsh_stops_only_when_the_screen_is_left_with_nothing_running() {
        assert!(!should_stop(true, false, 0, 0), "the screen is open");
        assert!(!should_stop(false, true, 0, 0), "a task runs");
        assert!(!should_stop(false, false, 1, 0), "a process is listed");
        assert!(!should_stop(false, false, 0, 1), "a Stop is under way");
        assert!(should_stop(false, false, 0, 0));
    }

    #[test]
    fn the_counts_follow_the_design() {
        let row = |id: &str, kind, status| Row { id: id.into(), kind, label: String::new(), project: String::new(), status, started_ms: 0, ended_ms: 0, ports: vec![] };
        let mut v = View { rows: vec![row("a", Kind::Process, Status::Running)], ..Default::default() };
        assert!(!v.stop_all_shown());
        assert_eq!(v.quit_note().unwrap(), "1 process is running; quitting stops it.");
        v.rows.push(row("b", Kind::Leftover, Status::Running));
        assert!(v.stop_all_shown());
        assert_eq!(v.leftover_note().unwrap(), "LocalLM didn't shut down cleanly last time, so 1 process it had started is still running.");
        v.rows[1].status = Status::Stopping;
        assert!(!v.stop_all_shown());
        assert_eq!(v.quit_note().unwrap(), "2 processes are running; quitting stops them.");
        // ended rows: listed, but they keep nothing alive
        v.rows.push(row("c", Kind::Background, Status::Exited(Some(1))));
        v.rows.push(row("d", Kind::Background, Status::Failed));
        v.rows.push(row("e", Kind::Terminal, Status::Stopped));
        assert_eq!(v.counts(), Counts { running: 1, stopping: 1, alive: 2, ended: 3, failed: 2, leftover: 1, helpers: 0, servers: 0, apps: 0 }, "exit 1 and never started");
        assert_eq!(v.quit_note().unwrap(), "2 processes are running; quitting stops them.");
        assert!(v.clear_ended_shown());
        // MCP servers: listed, counted apart, never in the quit prompt or Stop all
        v.rows.push(row("mcp:files:900", Kind::Process, Status::Running));
        v.rows.push(row("mcp:docs:900", Kind::Process, Status::Running));
        v.rows.push(row("mcp:old:800~5", Kind::Process, Status::Stopped));
        assert_eq!(v.rows[5].mcp_server(), Some("files"));
        assert_eq!(v.rows[7].mcp_server(), Some("old"));
        assert_eq!(v.rows[0].mcp_server(), None);
        assert_eq!(v.counts(), Counts { running: 1, stopping: 1, alive: 2, ended: 4, failed: 2, leftover: 1, helpers: 0, servers: 2, apps: 0 });
        assert_eq!(v.quit_note().unwrap(), "2 processes are running; quitting stops them.");
        assert!(!v.stop_all_shown());
    }

    /// A scan between an MCP server's probe and its real process finds neither, so its row ends;
    /// the next one must list it as running again. One the user stopped stays listed beside it.
    #[test]
    fn an_mcp_server_started_again_is_running_again() {
        let row = |id: &str, status, started_ms, ended_ms| Row { id: id.into(), kind: Kind::Process, label: String::new(), project: String::new(), status, started_ms, ended_ms, ports: vec![] };
        let ids = |v: &[Row]| v.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        let built = [row("mcp:echo:900", Status::Running, 2000, 0), row("other:77", Status::Running, 2000, 0)];
        let mut ended = vec![row("mcp:echo:900", Status::Exited(None), 1000, 1500)];
        servers_back(&built, &mut ended);
        assert!(ended.is_empty(), "the probe's end: {ended:?}");
        let mut ended = vec![row("mcp:echo:900", Status::Stopped, 1000, 1500)];
        servers_back(&built, &mut ended);
        assert_eq!(ids(&ended), ["mcp:echo:900~1500"]);
        // the same process still in the scan it ended in, another server, and rows that aren't servers
        let mut ended = vec![row("mcp:echo:900", Status::Stopped, 2000, 2500), row("mcp:docs:900", Status::Exited(None), 1000, 1500), row("other:77", Status::Exited(None), 1000, 1500)];
        servers_back(&built, &mut ended);
        assert_eq!(ids(&ended), ["mcp:echo:900", "mcp:docs:900", "other:77"]);
    }

    /// dsh died by itself: its commands, terminals and processes end with it (as stopped), not
    /// its MCP servers (no row), nor a row that had ended already.
    #[test]
    fn what_dsh_ran_ends_when_it_dies() {
        let row = |id: &str, kind, status| Row { id: id.into(), kind, label: String::new(), project: String::new(), status, started_ms: 0, ended_ms: 0, ports: vec![] };
        let live = [
            row("job:s:bash-1", Kind::Background, Status::Running),
            row("term:s:t1", Kind::Terminal, Status::Running),
            row("other:4242", Kind::Process, Status::Stopping),
            row("mcp:echo:900", Kind::Process, Status::Running),
            row("job:s:bash-2", Kind::Background, Status::Exited(Some(0))),
            row("last:old-7", Kind::Process, Status::Running),
        ];
        let ids: Vec<String> = ended_with_dsh(&live).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, ["job:s:bash-1", "term:s:t1", "other:4242"]);
    }

    #[test]
    fn failed_is_what_the_running_list_calls_failed() {
        // RunningWatch.endedBadly: "failed", or "exited" with a known code other than 0
        let row = |id: &str, status| Row { id: id.into(), kind: Kind::Background, label: String::new(), project: String::new(), status, started_ms: 0, ended_ms: 0, ports: vec![] };
        let cases = [(Status::Failed, 1), (Status::Exited(Some(2)), 1), (Status::Exited(Some(0)), 0), (Status::Exited(None), 0), (Status::Exited(Some(-1)), 0), (Status::Stopped, 0), (Status::Running, 0)];
        for (status, want) in cases {
            let v = View { rows: vec![row("a", status.clone())], ..Default::default() };
            assert_eq!(v.counts().failed, want, "{status:?}");
        }
        // an MCP server that ended badly is a server, not a failed process
        let v = View { rows: vec![row("mcp:x:1", Status::Exited(Some(1)))], ..Default::default() };
        assert_eq!((v.counts().failed, v.counts().ended), (0, 1));
    }
}

/// Audit repros (procs area): what the sweep at dsh's death, Stop all and quit would act on.
/// Every process here is this test's own; nothing is signalled but by `Drop` (its own children).
#[cfg(all(test, target_os = "linux"))]
mod audit_procs {
    use super::*;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};

    struct Kid(Child);
    /// A look at the moment a command starts (its environment still reads as empty) isn't the last one: else
    /// what left its command just as the turn ended would never be listed.
    #[test]
    fn a_program_that_has_just_started_is_looked_at_again() {
        let home = std::env::temp_dir().join(format!("lp-starting-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let mut w = worker(&home);
        let mut early = 0;
        for i in 0..20 {
            let mut c = Command::new("/usr/bin/sleep");
            c.arg("600").env_clear().env("DSH_SHELL", "1").env(run::MARK_ENV, &home);
            c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
            let kid = Kid(c.spawn().unwrap());
            w.scan();
            early += !w.agent_seen as usize;
            assert!(w.something_runs(), "{i}: not looked at again");
            let end = Instant::now() + Duration::from_secs(5);
            while !w.agent_seen && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
                w.scan();
            }
            assert!(w.agent_seen, "{i}: not found");
            drop(kid);
        }
        println!("{early} of 20 were looked at too early");
        // one that has no environment at all isn't waited for for ever
        let mut c = Command::new("/usr/bin/sleep");
        let kid = Kid(c.arg("600").env_clear().stdin(Stdio::null()).stdout(Stdio::null()).process_group(0).spawn().unwrap());
        w.scan();
        assert!(w.starting.get());
        let end = Instant::now() + Duration::from_secs(20);
        while w.starting.get() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
            w.scan();
        }
        assert!(!w.starting.get());
        drop(kid);
        let _ = std::fs::remove_dir_all(&home);
    }

    impl Kid {
        fn pid(&self) -> i32 {
            self.0.id() as i32
        }
    }
    impl Drop for Kid {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// A `sleep` with a distinctive argv, in a process group of its own, with exactly `env`.
    fn sleeper(tag: &str, env: &[(&str, String)]) -> Kid {
        sleeper_in(0, tag, env)
    }

    fn worker(home: &std::path::Path) -> Worker {
        let (tx, _rx) = channel();
        Worker {
            setup: Setup {
                config: Box::new(|| Err("no dsh in this test".into())),
                home: home.to_path_buf(),
                state_file: home.join("code-processes.json"),
                repaint: Repaint::default(),
                mcp: None,
            },
            tx,
            view: Arc::new(Mutex::new(View::default())),
            client: Arc::new(Mutex::new(None)),
            quitting: Arc::new(AtomicBool::new(false)),
            dsh: None,
            screen_open: false,
            sessions: HashMap::new(),
            last_time: Vec::new(),
            last_time_loaded: false,
            stopping: HashMap::new(),
            ended: Vec::new(),
            shown_live: HashMap::new(),
            user_stopped: HashSet::new(),
            dismissed: HashSet::new(),
            recent_job_ends: HashMap::new(),
            built: Built::default(),
            recorded: Recorded::default(),
            agent_seen: false,
            starting: Default::default(),
            next_scan: None,
            dirty: false,
            saved_text: String::new(),
            failed: None,
            dsh_ms: 0,
            apps: HashSet::new(),
            moved: HashMap::new(),
            helpers: Vec::new(),
            stop_helpers: None,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lp-audit-procs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// `sleeper` in `group` (0: its own).
    fn sleeper_in(group: i32, tag: &str, env: &[(&str, String)]) -> Kid {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", "exec sleep 600", tag]).env_clear().env("PATH", "/usr/bin:/bin");
        for (k, v) in env {
            c.env(k, v);
        }
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(group);
        let k = Kid(c.spawn().unwrap());
        // until its environment is the exec'd one
        std::thread::sleep(Duration::from_millis(300));
        k
    }

    impl Kid {
        fn runs(&mut self) -> bool {
            self.0.try_wait().unwrap().is_none()
        }

        fn ends(&mut self) -> bool {
            for _ in 0..50 {
                if !self.runs() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            false
        }
    }

    /// dsh's marks on what the agent runs, and GLib's on what its launcher starts.
    fn marks(home: &std::path::Path, desktop_file: Option<&str>) -> Vec<(&'static str, String)> {
        let mut v = vec![
            ("DSH_SHELL", "/bin/bash".to_string()),
            ("DSH_SESSION_ID", "sess-1".to_string()),
            ("DSH_PROFILE_DIR", home.join("profiles/web").to_string_lossy().into_owned()),
        ];
        v.extend(desktop_file.map(|f| ("GIO_LAUNCHED_DESKTOP_FILE", f.to_string())));
        v
    }

    /// Some app installed here (its file is only named, never opened).
    fn installed_app() -> Option<String> {
        let mut all: Vec<_> = std::fs::read_dir("/usr/share/applications").ok()?.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "desktop")).collect();
        all.sort();
        let first = all.first().map(|p| p.to_string_lossy().into_owned());
        if first.is_none() {
            println!("left out: no app is installed here");
        }
        first
    }

    /// The agent opened a page with `xdg-open` / `gio open`: GLib started the user's browser
    /// (GIO_LAUNCHED_DESKTOP_FILE), in the command's own process group, and it inherited dsh's marks.
    /// It's listed, and only its own Stop ends it: not the command's Stop, Stop all, dsh's end or
    /// quitting. The agent's own commands still end.
    #[test]
    fn a_desktop_app_the_agent_opened_isnt_swept() {
        let Some(app) = installed_app() else { return };
        let home = scratch("desktop");
        let mut command = sleeper("lp-audit-command", &marks(&home, None));
        let mut browser = sleeper_in(command.pid(), "lp-audit-browser", &marks(&home, Some(&app)));
        let mut other = sleeper("lp-audit-server", &marks(&home, None));
        let mut w = worker(&home);
        let found: HashMap<i32, Option<i32>> = w.find(0, 0).iter().map(|p| (p.pid, p.app)).collect();
        assert_eq!(found, HashMap::from([(command.pid(), None), (browser.pid(), Some(browser.pid())), (other.pid(), None)]));
        // the group's Stop, as the row of the command that opened it has it
        let start = platform::proc::stat(command.pid()).unwrap().1;
        let t = Targets { pids: vec![(command.pid(), start)], pgids: vec![command.pid()], ..Default::default() };
        signal_targets(&t, Sig::Term, 0, 0);
        assert!(command.ends());
        assert!(browser.runs(), "the command's Stop ended the browser in its group");
        // what's left when dsh went
        w.sweep();
        assert!(other.ends(), "the agent's own server isn't swept");
        assert!(browser.runs(), "the sweep ended the browser");
        // listed, not counted as the agent's, left by Stop all
        w.handle(Msg::Open);
        w.scan();
        w.publish();
        let (rows, counts) = { let v = w.view.lock().unwrap(); (v.rows.clone(), v.counts()) };
        let id = format!("app:{}", browser.pid());
        assert!(rows.iter().any(|r| r.id == id && r.desktop_app()), "{rows:?}");
        assert_eq!((counts.apps, counts.running), (1, 0));
        w.handle(Msg::StopAll);
        std::thread::sleep(Duration::from_millis(300));
        assert!(browser.runs(), "Stop all ended the browser");
        // its own Stop
        w.stop_row(&id);
        assert!(browser.ends(), "the app's own Stop didn't end it");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Quitting leaves an app, too; and a command that only says it's an app (a desktop file that
    /// isn't an installed one) ends like any other.
    #[test]
    fn quitting_leaves_an_opened_app_but_not_one_that_only_says_so() {
        let Some(app) = installed_app() else { return };
        let home = scratch("quit");
        let made_up = home.join("mine.desktop");
        std::fs::write(&made_up, "[Desktop Entry]\n").unwrap();
        let mut browser = sleeper("lp-audit-browser2", &marks(&home, Some(&app)));
        let mut fake = sleeper("lp-audit-fake", &marks(&home, Some(&made_up.to_string_lossy())));
        let mut w = worker(&home);
        w.scan();
        w.quit();
        assert!(fake.ends(), "a made-up desktop file kept a command running");
        assert!(browser.runs(), "quitting ended the browser");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Rows from last time keep every process group they were saved with while any one of their
    /// processes still runs. A group number whose members are all gone can belong to someone else
    /// by now (pid reuse; here: a stranger's group stands in for it). After loading, the stranger
    /// is in `find(0, 0)`, which is exactly what `sweep()` (stop_dsh, quit) signals, and each scan
    /// keeps its group recorded because the stranger itself is "seen" in it.
    #[test]
    fn a_saved_group_number_now_someone_elses_isnt_swept() {
        let home = scratch("pgid");
        let mut agent = sleeper("lp-audit-leftover", &[("DSH_SHELL", "/bin/bash".into()), ("DSH_PROFILE_DIR", home.join("p").to_string_lossy().into_owned())]);
        let mut stranger = sleeper("lp-audit-stranger", &[]);
        let start = platform::proc::stat(agent.pid()).unwrap().1;
        let saved = Saved {
            boot: platform::proc::boot_id(),
            dsh_pid: 0,
            dsh_start: 0,
            dsh_ms: 0,
            rows: vec![procs::SavedRow {
                id: "term:s:t1".into(),
                kind: Kind::Terminal,
                label: "npm run dev".into(),
                project: "/p".into(),
                started_ms: 1,
                pids: vec![(agent.pid(), start)],
                // the terminal's shell group (still alive) and a job's group, gone since; its number reused
                pgids: vec![agent.pid(), stranger.pid()],
                cgroups: vec![],
            }],
        };
        std::fs::write(home.join("code-processes.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
        let mut w = worker(&home);
        w.load_last_time();
        w.scan();
        w.scan();
        let found: Vec<i32> = w.find(0, 0).iter().map(|p| p.pid).collect();
        w.quit();
        let _ = std::fs::remove_dir_all(&home);
        assert!(agent.ends() && stranger.runs(), "quitting ends what's left, and nobody else's group");
        assert!(found.contains(&agent.pid()), "the leftover is found (control): {found:?}");
        assert!(!found.contains(&stranger.pid()), "a process merely holding a saved group number would be swept at quit: {found:?}");
    }
}
