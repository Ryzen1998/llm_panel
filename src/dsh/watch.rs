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
//! in LLM Panel's data folder; when the screen next opens, those still running are listed as
//! "from last time", with Stop, and so is anything else carrying the Code screen's dsh marks.
use super::client::{Client, Mux, StreamMsg};
use super::procs::{self, Built, Inputs, Job, Kind, Proc, Row, Saved, Status, Targets, Terminal};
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
/// How long a stopped process gets before SIGKILL.
pub const GRACE: Duration = Duration::from_secs(3);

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
    pub rows: Vec<Row>,
    /// A session of the Code screen's is working.
    pub task_running: bool,
    /// dsh's address (127.0.0.1) while it runs.
    pub port: u16,
    /// Grows at each change.
    pub seq: u64,
}

impl View {
    /// The quit prompt's line, while processes run.
    pub fn quit_note(&self) -> Option<String> {
        procs::quit_note(self.rows.len())
    }

    /// "Stop all" shows when two or more run.
    pub fn stop_all_shown(&self) -> bool {
        self.rows.iter().filter(|r| r.status != Status::Stopping).count() >= 2
    }
}

/// Whether dsh should stop now: the screen is left, no task runs, nothing is listed and nothing
/// is being stopped.
pub fn should_stop(screen_open: bool, task_running: bool, rows: usize, stopping: usize) -> bool {
    !screen_open && !task_running && rows == 0 && stopping == 0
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
}

impl Setup {
    /// The Code screen's: LLM Panel's settings and data folder.
    pub fn for_panel(repaint: Repaint) -> Setup {
        Setup {
            config: Box::new(|| {
                let settings = crate::store::Settings::load();
                let prof = settings.profile().clone();
                let n_ctx = context_size(&prof);
                Ok(Config::for_profile(&prof, n_ctx))
            }),
            home: super::code_home(),
            state_file: crate::store::root().join("code-processes.json"),
            repaint,
        }
    }
}

/// The model server's context size (`/props`), else the profile's default.
pub fn context_size(prof: &crate::store::ModelProfile) -> u64 {
    if prof.is_remote {
        return prof.default_ctx.max(4096);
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
    Quit(Sender<()>),
    Stream(Key, StreamMsg),
}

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
}

impl Engine {
    pub fn new(setup: Setup) -> Engine {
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
            gone: HashSet::new(),
            built: Built::default(),
            recorded: Recorded::default(),
            next_scan: None,
            dirty: false,
            saved_text: String::new(),
            failed: None,
        };
        let thread = std::thread::Builder::new().name("dsh-engine".into()).spawn(move || w.run(rx)).ok();
        Engine { tx, view, client, quitting, thread }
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

    pub fn stop_all(&self) {
        let _ = self.tx.send(Msg::StopAll);
    }

    pub fn view(&self) -> View {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The quit prompt's line, while processes run.
    pub fn quit_note(&self) -> Option<String> {
        self.view().quit_note()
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
    pgids: HashSet<i32>,
    cgroups: HashSet<String>,
}

/// A Stop under way.
struct Stopping {
    kind: Kind,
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
    /// Rows stopped whose processes are gone, still listed by dsh for a moment: not shown.
    gone: HashSet<String>,
    built: Built,
    recorded: Recorded,
    next_scan: Option<Instant>,
    /// A stream brought news: scan soon.
    dirty: bool,
    saved_text: String,
    failed: Option<String>,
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
        self.sessions.values().any(|s| s.running) || !self.built.rows.is_empty() || !self.last_time.is_empty() || !self.stopping.is_empty()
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
                let s = self.sessions.entry(session).or_default();
                if !project.is_empty() {
                    s.project = project;
                }
                s.retry_at = None;
            }
            Msg::Stop(id) => self.stop_row(&id),
            Msg::StopAll => {
                let ids: Vec<String> = self.current_rows().iter().filter(|r| r.status != Status::Stopping).map(|r| r.id.clone()).collect();
                for id in ids {
                    self.stop_row(&id);
                }
            }
            Msg::Stream(key, msg) => self.stream(key, msg),
            Msg::Quit(_) => {}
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
                            s.jobs = jobs;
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
        if let Some(d) = &self.dsh
            && !d.inst.running()
        {
            let why = d.inst.log_tail(12);
            self.failed = Some(format!("DeepSeek Harness stopped.{}", if why.is_empty() { String::new() } else { format!("\n{why}") }));
            // what it left keeps running and is listed (as "other"), with Stop
            self.drop_dsh();
            self.dirty = true;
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
        if self.dsh.is_some() && should_stop(self.screen_open, self.task_running(), self.current_rows().len(), self.stopping.len()) {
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
                let mux = inst.client.mux().ok();
                let cgroup = platform::proc::cgroup(inst.pid);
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
                    self.sessions.insert(id.to_string(), Session { project: cwd.to_string(), running, ..Default::default() });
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
        let left = self.find(0, 0);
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
        signal_targets(&t, Sig::Term, 0);
        let end = Instant::now() + GRACE;
        while Instant::now() < end && alive(&t) {
            std::thread::sleep(Duration::from_millis(100));
        }
        if alive(&t) {
            signal_targets(&t, Sig::Kill, 0);
        }
    }

    fn quit(&mut self) {
        // everything listed: SIGTERM at once (dsh's own Stop for commands is slower than its exit)
        let mut all = Targets::default();
        for t in self.built.targets.values().chain(self.last_time.iter().map(|(_, t)| t)).chain(self.stopping.values().map(|s| &s.targets)) {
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
        signal_targets(&all, Sig::Term, dsh_pid);
        self.drop_dsh();
        self.sweep();
        if alive(&all) {
            let end = Instant::now() + GRACE;
            while Instant::now() < end && alive(&all) {
                std::thread::sleep(Duration::from_millis(100));
            }
            signal_targets(&all, Sig::Kill, 0);
        }
        self.last_time.clear();
        self.stopping.clear();
        self.built = Built::default();
        self.save();
        self.set_view(|v| {
            v.rows.clear();
            v.dsh = DshState::Off;
            v.task_running = false;
            v.port = 0;
        });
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
        let scope_pids: HashSet<i32> = self.recorded.cgroups.iter().flat_map(|c| platform::proc::cgroup_pids(c)).collect();
        let mut out = Vec::new();
        for f in &facts {
            if f.pid == me || f.pid == dsh_pid || f.pid <= 1 {
                continue;
            }
            let in_tree = tree.contains(&f.pid);
            let in_group = self.recorded.pgids.contains(&f.pgid) || scope_pids.contains(&f.pid);
            if !in_tree && !in_group && f.start_ms + 1000 < since_ms {
                continue;
            }
            let Some(env) = platform::proc::env_values(f.pid, &["DSH_SHELL", "DSH_SESSION_ID", "DSH_PROFILE_DIR", run::MARK_ENV]) else {
                if in_tree || in_group {
                    out.push(self.proc_of(f, None, false, None));
                }
                continue;
            };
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
            out.push(self.proc_of(f, cgroup, agent, terminal));
        }
        out
    }

    fn proc_of(&self, f: &platform::proc::Facts, cgroup: Option<String>, agent: bool, session: Option<String>) -> Proc {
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
        // what started before this dsh is from last time (listed apart)
        let last_pids: HashSet<i32> = self.last_time.iter().flat_map(|(_, t)| t.pids.iter().map(|p| p.0)).collect();
        let mut current: Vec<Proc> = Vec::new();
        // a group is followed only while it has members (its number is then nobody else's)
        let seen_groups: HashSet<i32> = found.iter().map(|p| p.pgid).collect();
        self.recorded.pgids.retain(|g| seen_groups.contains(g));
        for p in found {
            if last_pids.contains(&p.pid) {
                continue;
            }
            if p.agent {
                if p.pgid > 0 && p.pgid != dsh_pid {
                    self.recorded.pgids.insert(p.pgid);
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
        let mut pids: Vec<i32> = current.iter().map(|p| p.pid).collect();
        pids.extend(last_pids.iter().copied());
        let ports = platform::proc::listening_ports(&pids);
        let jobs: Vec<Job> = self.sessions.values().flat_map(|s| s.jobs.iter().cloned()).collect();
        let terminals: Vec<Terminal> = self.sessions.values().flat_map(|s| s.terminals.iter().cloned()).collect();
        let projects: HashMap<String, String> = self.sessions.iter().map(|(k, s)| (k.clone(), s.project.clone())).collect();
        let stopping: HashSet<String> = self.stopping.keys().cloned().collect();
        self.built = procs::build(&Inputs {
            dsh_pid,
            dsh_cgroup: dsh_cgroup.as_deref(),
            procs: &current,
            jobs: &jobs,
            terminals: &terminals,
            projects: &projects,
            ports: &ports,
            stopping: &stopping,
            now_ms: run::now_ms(),
        });
        // rows from last time: still running?
        self.last_time.retain_mut(|(row, t)| {
            t.pids.retain(|&(p, s)| platform::proc::same_process(p, s));
            let mut ports_of: Vec<u16> = t.pids.iter().flat_map(|(p, _)| ports.get(p).cloned().unwrap_or_default()).collect();
            ports_of.sort_unstable();
            ports_of.dedup();
            row.ports = ports_of;
            row.status = if stopping.contains(&row.id) { Status::Stopping } else { Status::FromLastTime };
            !t.pids.is_empty()
        });
        // Stops that are done: the processes are gone
        let done: Vec<String> = self
            .stopping
            .iter()
            .filter(|(id, s)| !alive(&s.targets) && (s.steps.iter().all(|(_, st)| *st != Step::Term) || !self.built.rows.iter().any(|r| &r.id == *id)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in done {
            self.stopping.remove(&id);
            if self.built.rows.iter().any(|r| r.id == id) {
                self.gone.insert(id);
            }
        }
        let shown: HashSet<String> = self.built.rows.iter().map(|r| r.id.clone()).collect();
        self.gone.retain(|id| shown.contains(id));
        self.save();
    }

    fn current_rows(&self) -> Vec<Row> {
        let mut rows: Vec<Row> = self.built.rows.iter().filter(|r| !self.gone.contains(&r.id)).cloned().collect();
        rows.extend(self.last_time.iter().map(|(r, _)| r.clone()));
        rows.sort_by(|a, b| (a.started_ms, &a.id).cmp(&(b.started_ms, &b.id)));
        rows
    }

    fn publish(&mut self) {
        let rows = self.current_rows();
        let task = self.task_running();
        let dsh = match (&self.dsh, &self.failed) {
            (Some(_), _) => DshState::Ready,
            (None, Some(why)) => DshState::Failed(why.clone()),
            (None, None) => DshState::Off,
        };
        let port = self.dsh.as_ref().map_or(0, |d| d.inst.port);
        let changed = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            v.rows != rows || v.task_running != task || v.dsh != dsh || v.port != port
        };
        if changed {
            self.set_view(|v| {
                v.rows = rows;
                v.task_running = task;
                v.dsh = dsh;
                v.port = port;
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
        let saved = procs::save(platform::proc::boot_id(), pid, start, &self.current_rows(), &targets);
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
            platform::proc::signal(saved.dsh_pid, if platform::WINDOWS { Sig::Int } else { Sig::Term });
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end && platform::proc::same_process(saved.dsh_pid, saved.dsh_start) {
                std::thread::sleep(Duration::from_millis(50));
            }
            if platform::proc::same_process(saved.dsh_pid, saved.dsh_start) {
                platform::proc::signal(saved.dsh_pid, Sig::Kill);
            }
        }
        let mut rows = procs::from_last_time(&saved, boot.as_deref(), platform::proc::same_process);
        for (_, t) in &rows {
            self.recorded.pgids.extend(t.pgids.iter().copied());
            self.recorded.cgroups.extend(t.cgroups.iter().cloned());
        }
        let known: HashSet<i32> = rows.iter().flat_map(|(_, t)| t.pids.iter().map(|p| p.0)).collect();
        // marked processes the file didn't name (it may be older, or gone)
        let marked: Vec<Proc> = self.find(0, 0).into_iter().filter(|p| p.agent && !known.contains(&p.pid)).collect();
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
            now_ms: run::now_ms(),
        });
        for mut r in b.rows {
            let t = b.targets.get(&r.id).cloned().unwrap_or_default();
            r.id = format!("last:{}", r.id);
            r.status = Status::FromLastTime;
            rows.push((r, t));
        }
        self.last_time = rows;
        self.dirty = true;
    }

    // ------------------------------------------------------------------ stop

    fn stop_row(&mut self, id: &str) {
        if self.stopping.contains_key(id) {
            return;
        }
        let rows = self.current_rows();
        let Some(row) = rows.iter().find(|r| r.id == id) else { return };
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
                        platform::proc::signal_group(*pgid, Sig::Int);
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
        let mut st = Stopping { kind: row.kind, targets, since: Instant::now(), steps };
        // a step due now runs now
        while st.steps.first().is_some_and(|(at, _)| at.is_zero()) {
            let (_, step) = st.steps.remove(0);
            run_step(&step, &st.targets, self.dsh.as_ref(), dsh_pid);
        }
        self.stopping.insert(id.to_string(), st);
        self.dirty = true;
        self.scan();
        self.publish();
    }

    fn advance_stop(&mut self, id: &str) {
        let dsh_pid = self.dsh.as_ref().map_or(0, |d| d.inst.pid);
        let Some(st) = self.stopping.get_mut(id) else { return };
        let now = Instant::now();
        while st.steps.first().is_some_and(|(at, _)| now >= st.since + *at) {
            let (_, step) = st.steps.remove(0);
            // nothing left to signal: skip what is only signals
            if matches!(step, Step::Term | Step::Kill) && !alive(&st.targets) {
                continue;
            }
            run_step(&step, &st.targets, self.dsh.as_ref(), dsh_pid);
        }
        if st.steps.is_empty() && !alive(&st.targets) {
            let kind = st.kind;
            self.stopping.remove(id);
            if kind != Kind::Other {
                self.gone.insert(id.to_string());
            }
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

fn run_step(step: &Step, t: &Targets, dsh: Option<&LiveDsh>, dsh_pid: i32) {
    match step {
        Step::Close(session, term) => {
            if let Some(d) = dsh {
                let _ = d.inst.client.close_terminal(session, term);
            }
        }
        Step::Term => signal_targets(t, Sig::Term, dsh_pid),
        Step::Kill => signal_targets(t, Sig::Kill, dsh_pid),
    }
}

/// Any of the targets still runs.
fn alive(t: &Targets) -> bool {
    t.pids.iter().any(|&(p, s)| platform::proc::same_process(p, s)) || t.cgroups.iter().any(|c| !platform::proc::cgroup_pids(c).is_empty())
}

/// Signals the targets: each scope's processes (SIGKILL: the whole scope at once), each process
/// group while one of the recorded processes is in it, and each recorded process that is still
/// the same one. Never dsh itself or this process.
fn signal_targets(t: &Targets, sig: Sig, dsh_pid: i32) {
    let me = std::process::id() as i32;
    for cg in &t.cgroups {
        if sig == Sig::Kill && platform::proc::cgroup_kill(cg) {
            continue;
        }
        for pid in platform::proc::cgroup_pids(cg) {
            if pid != me && pid != dsh_pid && pid > 1 {
                platform::proc::signal(pid, sig);
            }
        }
    }
    let live: Vec<(i32, u64)> = t.pids.iter().copied().filter(|&(p, s)| p != me && p != dsh_pid && platform::proc::same_process(p, s)).collect();
    for &g in &t.pgids {
        let ours = live.iter().any(|&(p, _)| platform::proc::facts_of(p).is_some_and(|f| f.pgid == g));
        if ours && g != dsh_pid && g > 1 {
            platform::proc::signal_group(g, sig);
        }
    }
    for &(p, s) in &live {
        if platform::proc::same_process(p, s) {
            if sig == Sig::Kill && platform::WINDOWS {
                platform::proc::kill_tree(p);
            } else {
                platform::proc::signal(p, sig);
            }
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
    fn stop_all_shows_from_two_rows() {
        let row = |id: &str, status| Row { id: id.into(), kind: Kind::Other, label: String::new(), project: String::new(), status, started_ms: 0, ports: vec![] };
        let mut v = View { rows: vec![row("a", Status::Running)], ..Default::default() };
        assert!(!v.stop_all_shown());
        assert_eq!(v.quit_note().unwrap(), "1 process is running; quitting stops it");
        v.rows.push(row("b", Status::FromLastTime));
        assert!(v.stop_all_shown());
        v.rows[1].status = Status::Stopping;
        assert!(!v.stop_all_shown());
        assert_eq!(v.quit_note().unwrap(), "2 processes are running; quitting stops them");
    }
}
