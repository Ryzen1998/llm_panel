//! The processes dsh started for the agent, as the Code screen lists them: one list across all of
//! its dsh's sessions, each row with its kind, label, project, status, start time, listening
//! ports and a Stop.
//!
//! What the rows are built from:
//! - **dsh's jobs** (`job/list`, a stream per session): every command the agent runs is a job from
//!   its start, foreground or in the background, with its command as the label. Jobs of other
//!   kinds (workflows) are agent work, not processes, and aren't listed.
//! - **Subagents** aren't processes either, but they work on after their turn and can be stopped, so
//!   they have rows too: the gate says who is at work (`Engine::helpers` in `watch`).
//! - **dsh's terminals** (`terminal/watch`): a terminal the agent opened, and what runs in it.
//! - **The processes themselves**, in a scan: dsh's own tree, and anything carrying dsh's marks
//!   (`DSH_PROFILE_DIR` under its home, LocalLM's `LLM_PANEL_DSH_HOME`), in a process group or
//!   systemd scope dsh made, so a server that left dsh's tree (`nohup`, `setsid`, `&`) is found.
//!   Each command dsh runs is a process of its own under dsh ("a spawn", in its own session and
//!   process group, or its own scope), so a spawn is matched to its job (or terminal), and what no
//!   job or terminal accounts for is listed as "other". Spawns that carry no mark of the agent's
//!   (`DSH_SHELL` for a command, `DSH_SESSION_ID` for a terminal) are dsh's plumbing: MCP servers,
//!   language servers, its own helpers. They are never listed.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// How long a job runs before it is listed (unless it listens already): short commands don't
/// flash by.
pub const SHOW_AFTER_MS: u64 = 1000;
/// How long a command dsh just started may run before its job is in dsh's list (the list and the
/// scan don't arrive together): until then it isn't taken for "other".
pub const JOB_WAIT_MS: u64 = 3000;

/// What a row is (the design's `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// A command the agent left running (in the background, or still in the foreground).
    Background,
    /// A terminal the agent opened.
    Terminal,
    /// Anything else of the agent's that runs: a process no job or terminal accounts for.
    #[serde(alias = "Other")]
    Process,
    /// Still running from LocalLM's last run, which ended without stopping it (a crash).
    Leftover,
    /// An app the agent opened on the user's desktop (`opened`): only its own Stop ends it.
    Desktop,
    /// A subagent at work.
    Helper,
}

impl Kind {
    /// The design's word for it.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Background => "background",
            Kind::Terminal => "terminal",
            Kind::Process => "process",
            Kind::Leftover => "leftover",
            Kind::Desktop => "desktop",
            Kind::Helper => "helper",
        }
    }
}

/// Where a row is in its life (the design's `status` and `exitCode`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    /// Stop was pressed and its processes still run.
    Stopping,
    /// It ended by itself: with its exit code, when known. A process found in a scan has none
    /// (LocalLM isn't its parent), and a terminal closed without one has none either.
    Exited(Option<i32>),
    /// It never started (dsh couldn't start the command or the terminal).
    Failed,
    /// Ended by Stop (LocalLM's, or a kill dsh made for the agent): never "exited 143".
    Stopped,
}

impl Status {
    /// The design's word for it.
    pub fn word(self) -> &'static str {
        match self {
            Status::Running => "running",
            Status::Stopping => "stopping",
            Status::Exited(_) => "exited",
            Status::Failed => "failed",
            Status::Stopped => "stopped",
        }
    }

    /// The exit code of an exited row, when known.
    pub fn exit_code(self) -> Option<i32> {
        match self {
            Status::Exited(c) => c,
            _ => None,
        }
    }

    /// Running or stopping: it keeps dsh up and counts for the quit prompt.
    pub fn live(self) -> bool {
        matches!(self, Status::Running | Status::Stopping)
    }
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Unique and stable for the row's whole life: `job:<session>:<job>`,
    /// `term:<session>:<terminal>`, `other:<group>`, `app:<pid>`, `helper:<its session>:<started ms>`, `last:<id>`. (Should a group's number come
    /// back while an ended row still has it, the ended row's id gets `~<ended ms>`.)
    pub id: String,
    pub kind: Kind,
    /// The command (its first line), or the terminal's.
    pub label: String,
    /// The project folder, a whole path (the row shows its last part): the session's for a job;
    /// for a terminal, a process or an MCP server, the project of dsh's sessions that holds the
    /// folder it runs in (a server started in `web/` is the project's), else that folder. Empty
    /// when it can't be known (a process whose folder can't be read).
    pub project: String,
    pub status: Status,
    /// Milliseconds since the Unix epoch.
    pub started_ms: u64,
    /// When it ended, in ms since the epoch; 0 while it lives.
    pub ended_ms: u64,
    /// TCP ports its processes listen on (none once it ended).
    pub ports: Vec<u16>,
}

impl Row {
    /// For an MCP server's row (`mcp:<name>:<dsh's pid>`): the server's name in dsh. Such a row
    /// doesn't keep dsh up and isn't counted for the quit prompt or stopped by Stop all: the server
    /// is part of the coding agent, and ends with it.
    pub fn mcp_server(&self) -> Option<&str> {
        self.id.strip_prefix("mcp:")?.split(':').next()
    }

    /// An app the agent opened on the desktop: like a server's row, it doesn't keep dsh up and isn't
    /// counted for the quit prompt or stopped by Stop all, since it's the user's and outlives dsh.
    pub fn desktop_app(&self) -> bool {
        self.kind == Kind::Desktop
    }

    /// The addresses to open: `localhost:<port>`.
    pub fn addresses(&self) -> Vec<String> {
        self.ports.iter().map(|p| format!("localhost:{p}")).collect()
    }

    /// How long it has run at `now_ms`, or ran, once it ended.
    pub fn elapsed_ms(&self, now_ms: u64) -> u64 {
        let end = if self.ended_ms > 0 { self.ended_ms } else { now_ms };
        end.saturating_sub(self.started_ms)
    }
}

/// A running time as the list shows it: `42s`, `3m 05s`, `2h 07m`, `3d 04h`.
pub fn elapsed_text(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m {:02}s", s / 60, s % 60),
        3600..=86399 => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d {:02}h", s / 86400, s % 86400 / 3600),
    }
}

/// A subagent at work, as the gate tells it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Helper {
    /// Its session.
    pub id: String,
    /// The session of the agent it works for (the one above all, for a subagent's subagent).
    pub root: String,
    /// What it was asked to do, in a few words.
    #[serde(default)]
    pub label: String,
    /// Since when, in ms since the epoch.
    #[serde(rename = "at")]
    pub since_ms: u64,
}

impl Helper {
    /// The list the gate sends.
    pub fn list(v: &Value) -> Vec<Helper> {
        v["list"].as_array().into_iter().flatten().filter_map(|h| serde_json::from_value(h.clone()).ok()).collect()
    }

    /// Its row's id. One that a message wakes again gets another row.
    pub fn row(&self) -> String {
        format!("helper:{}:{}", self.id, self.since_ms)
    }

    /// The subagent's session, from its row's id.
    pub fn of_row(id: &str) -> Option<&str> {
        id.strip_prefix("helper:")?.rsplit_once(':').map(|(s, _)| s)
    }
}

/// The quit prompt's line while processes run (running or stopping ones).
/// `helpers`: how many of them are subagents.
pub fn quit_note(running: usize, helpers: usize) -> Option<String> {
    let of = |n: usize, one: &str, more: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {more}") };
    let processes = running.saturating_sub(helpers);
    let what = match (processes, helpers) {
        (0, 0) => return None,
        (p, 0) => of(p, "process", "processes"),
        (0, h) => of(h, "subagent", "subagents"),
        (p, h) => format!("{} and {}", of(h, "subagent", "subagents"), of(p, "process", "processes")),
    };
    let (is, it) = if running == 1 { ("is running", "it") } else { ("are running", "them") };
    Some(format!("{what} {is}; quitting stops {it}."))
}

/// The note above the rows after a crash, while rows from last time run.
pub fn leftover_note(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some("LocalLM didn't shut down cleanly last time, so 1 process it had started is still running.".into()),
        n => Some(format!("LocalLM didn't shut down cleanly last time, so {n} processes it had started are still running.")),
    }
}

/// A job of dsh's, with its session.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub session: String,
    pub id: String,
    pub kind: String,
    pub label: String,
    /// running, stopping, completed, killed or failed
    pub status: String,
    pub started_ms: u64,
    /// Once it settled: when, and the command's exit code (dsh reports one for `completed`).
    pub finished_ms: Option<u64>,
    pub exit_code: Option<i32>,
}

impl Job {
    /// A job from `job/list`'s JobView.
    pub fn from_view(session: &str, v: &Value) -> Option<Job> {
        Some(Job {
            session: session.to_string(),
            id: v.get("id")?.as_str()?.to_string(),
            kind: v.get("kind").and_then(Value::as_str).unwrap_or("").to_string(),
            label: v.get("label").and_then(Value::as_str).unwrap_or("").to_string(),
            status: v.get("status").and_then(Value::as_str).unwrap_or("").to_string(),
            started_ms: v.get("startedAt").and_then(Value::as_u64).unwrap_or(0),
            finished_ms: v.get("finishedAt").and_then(Value::as_u64),
            exit_code: v.get("exitCode").and_then(Value::as_i64).and_then(|c| i32::try_from(c).ok()),
        })
    }

    pub fn live(&self) -> bool {
        matches!(self.status.as_str(), "running" | "stopping")
    }

    /// How a settled job ended, as a row's status: `completed` is an exit (a non-zero one too:
    /// dsh keeps real exits `completed`), `killed` a stop, `failed` a command dsh couldn't run.
    pub fn ended(&self) -> Option<Status> {
        match self.status.as_str() {
            "completed" => Some(Status::Exited(self.exit_code)),
            "killed" => Some(Status::Stopped),
            "failed" => Some(Status::Failed),
            _ => None,
        }
    }

    /// A job that runs a command (a process); the others are agent work.
    pub fn is_command(&self) -> bool {
        matches!(self.kind.as_str(), "bash" | "pwsh")
    }

    /// The terminal a background terminal send runs in (`pty-send`, labelled `<terminal>: <text>`).
    pub fn terminal(&self) -> Option<(&str, &str)> {
        (self.kind == "pty-send").then(|| self.label.split_once(": ").unwrap_or((self.label.as_str(), "")))
    }
}

/// The jobs of a `job/list` frame (`{type: "rows", jobs: [...]}`), or None for another frame.
pub fn jobs_of_frame(session: &str, frame: &Value) -> Option<Vec<Job>> {
    if frame.get("type").and_then(Value::as_str) != Some("rows") {
        return None;
    }
    Some(frame.get("jobs")?.as_array()?.iter().filter_map(|v| Job::from_view(session, v)).collect())
}

/// A terminal of dsh's, with its session.
#[derive(Clone, Debug, PartialEq)]
pub struct Terminal {
    pub session: String,
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub shell: String,
    pub running: bool,
    /// `running`, `exited` (with its exit code when the shell gave one) or `failed`.
    pub state: String,
    pub exit_code: Option<i32>,
}

impl Terminal {
    /// A terminal from WebTerminalInfo.
    pub fn from_info(session: &str, v: &Value) -> Option<Terminal> {
        Some(Terminal {
            session: session.to_string(),
            id: v.get("id")?.as_str()?.to_string(),
            title: v.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
            cwd: v.get("cwd").and_then(Value::as_str).unwrap_or("").to_string(),
            shell: v.pointer("/shell/name").and_then(Value::as_str).unwrap_or("").to_string(),
            running: v.get("state").and_then(Value::as_str) == Some("running"),
            state: v.get("state").and_then(Value::as_str).unwrap_or("").to_string(),
            exit_code: v.get("exitCode").and_then(Value::as_i64).and_then(|c| i32::try_from(c).ok()),
        })
    }

    /// How an ended terminal ended, as a row's status.
    pub fn ended(&self) -> Option<Status> {
        match self.state.as_str() {
            "exited" => Some(Status::Exited(self.exit_code)),
            "failed" => Some(Status::Failed),
            _ => None,
        }
    }

    /// The terminals of a `terminal/list` answer or `terminal/watch` item (an array).
    pub fn list(session: &str, v: &Value) -> Vec<Terminal> {
        v.as_array().map(|a| a.iter().filter_map(|t| Terminal::from_info(session, t)).collect()).unwrap_or_default()
    }
}

/// A process found in a scan that belongs to the Code screen's dsh.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub pgid: i32,
    pub sid: i32,
    /// The process group in front on its terminal.
    pub tpgid: i32,
    pub start: u64,
    pub start_ms: u64,
    pub cmd: String,
    pub cwd: String,
    pub cgroup: Option<String>,
    /// dsh started it for the agent: it carries `DSH_SHELL` (a command) or `DSH_SESSION_ID` (a
    /// terminal).
    pub agent: bool,
    /// The session of a terminal's process: `DSH_SESSION_ID` without `DSH_SHELL` (dsh's commands
    /// carry both).
    pub terminal_session: Option<String>,
    /// The MCP server it runs (or a process of): its name in dsh ([`super::mcp::MARK_ENV`]).
    pub mcp: Option<String>,
    /// The app opened on the user's desktop it belongs to, by its first process ([`super::opened`]).
    pub app: Option<i32>,
}

/// A command line for the list: the arguments with spaces, the first line only.
pub fn command_text(argv: &[u8]) -> String {
    let parts: Vec<String> = argv.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    first_line(&parts.join(" "))
}

/// The first non-empty line, trimmed.
pub fn first_line(s: &str) -> String {
    s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

/// What Stop acts on: process groups, systemd scopes and single processes (pid and start time,
/// so a pid given to another program since is never signalled).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Targets {
    pub pgids: Vec<i32>,
    pub cgroups: Vec<String>,
    pub pids: Vec<(i32, u64)>,
    /// The processes are those of an app opened on the desktop, and its own Stop was pressed: for any
    /// other target such processes are left out.
    pub app: bool,
}

impl Targets {
    fn add(&mut self, p: &Proc, dsh_pid: i32, dsh_cgroup: Option<&str>) {
        if !self.pids.contains(&(p.pid, p.start)) {
            self.pids.push((p.pid, p.start));
        }
        // dsh's own group and scope are never a target: only the agent's processes in them
        if p.pgid > 0 && p.pgid != dsh_pid && !self.pgids.contains(&p.pgid) {
            self.pgids.push(p.pgid);
        }
        if let Some(cg) = &p.cgroup
            && is_dsh_scope(cg)
            && Some(cg.as_str()) != dsh_cgroup
            && !self.cgroups.contains(cg)
        {
            self.cgroups.push(cg.clone());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pids.is_empty() && self.cgroups.is_empty()
    }
}

/// A systemd scope dsh made for one command or terminal (`dsh-subprocess-<dsh pid>-<hex>.scope`,
/// `dsh-terminal-…`).
pub fn is_dsh_scope(cgroup: &str) -> bool {
    let last = cgroup.rsplit('/').next().unwrap_or("");
    (last.starts_with("dsh-subprocess-") || last.starts_with("dsh-terminal-")) && last.ends_with(".scope")
}

/// The pid of the dsh that made a scope (from its name).
pub fn scope_owner(cgroup: &str) -> Option<i32> {
    let last = cgroup.rsplit('/').next()?;
    let rest = last.strip_prefix("dsh-subprocess-").or_else(|| last.strip_prefix("dsh-terminal-"))?;
    rest.split('-').next()?.parse().ok()
}

/// The rows, with what each one's Stop acts on.
#[derive(Clone, Debug, Default)]
pub struct Built {
    pub rows: Vec<Row>,
    pub targets: HashMap<String, Targets>,
    /// The front process group of each terminal row (for its Ctrl+C), when known.
    pub front: HashMap<String, (i32, Vec<(i32, u64)>)>,
}

/// What [`build`] works from.
pub struct Inputs<'a> {
    pub dsh_pid: i32,
    pub dsh_cgroup: Option<&'a str>,
    /// The processes of the Code screen's dsh (see [`Proc`]), dsh itself left out.
    pub procs: &'a [Proc],
    pub jobs: &'a [Job],
    pub terminals: &'a [Terminal],
    /// Each session's project folder.
    pub projects: &'a HashMap<String, String>,
    /// Listening ports by pid.
    pub ports: &'a HashMap<i32, Vec<u16>>,
    /// Rows whose Stop was pressed.
    pub stopping: &'a HashSet<String>,
    /// The MCP servers' labels (what they run, secrets masked), by their names in dsh.
    pub servers: &'a HashMap<String, String>,
    pub now_ms: u64,
}

/// The rows of the list from dsh's jobs and terminals and a scan.
/// The project a folder belongs to: the longest of `projects` that holds it (whole components),
/// else the folder itself. A folder removed since ("… (deleted)", as Linux shows it) counts by its
/// old path.
pub fn project_holding<'a>(folder: &str, projects: impl IntoIterator<Item = &'a String>) -> String {
    let folder = folder.strip_suffix(" (deleted)").unwrap_or(folder);
    if folder.is_empty() {
        return String::new();
    }
    projects
        .into_iter()
        .filter(|p| !p.is_empty() && std::path::Path::new(folder).starts_with(p.as_str()))
        .max_by_key(|p| p.len())
        .cloned()
        .unwrap_or_else(|| folder.to_string())
}

pub fn build(i: &Inputs) -> Built {
    // apps opened on the desktop are nobody's: not their command's, not a terminal's
    let (apps, procs): (Vec<Proc>, Vec<Proc>) = i.procs.iter().cloned().partition(|p| p.app.is_some());
    let procs = procs.as_slice();
    let mut children: HashMap<i32, Vec<usize>> = HashMap::new();
    for (n, p) in procs.iter().enumerate() {
        children.entry(p.ppid).or_default().push(n);
    }
    let subtree = |root: usize| -> Vec<usize> {
        let mut out = vec![root];
        let mut k = 0;
        while k < out.len() {
            if let Some(c) = children.get(&procs[out[k]].pid) {
                for &x in c {
                    if !out.contains(&x) {
                        out.push(x);
                    }
                }
            }
            k += 1;
        }
        out
    };

    // each process dsh started directly, with everything under it
    enum Spawn {
        Command(Vec<usize>),
        Terminal(String, Vec<usize>),
        Server(String, Vec<usize>),
    }
    let mut spawns: Vec<(usize, Spawn)> = Vec::new();
    let mut claimed: HashSet<usize> = HashSet::new();
    let mut roots: Vec<usize> = (0..procs.len()).filter(|&n| procs[n].ppid == i.dsh_pid).collect();
    roots.sort_by_key(|&n| (procs[n].start_ms, procs[n].pid));
    for root in roots {
        let members = subtree(root);
        if let Some(sess) = members.iter().find_map(|&m| procs[m].terminal_session.clone()) {
            spawns.push((root, Spawn::Terminal(sess, members)));
        } else if let Some(name) = members.iter().find_map(|&m| procs[m].mcp.clone()) {
            spawns.push((root, Spawn::Server(name, members)));
        } else if members.iter().any(|&m| procs[m].agent) {
            spawns.push((root, Spawn::Command(members)));
        } else {
            // dsh's plumbing: never listed, never anyone's
            claimed.extend(members);
        }
    }

    let mut built = Built::default();
    let project_of = |session: &str| i.projects.get(session).cloned().unwrap_or_default();
    let holding = |folder: &str| project_holding(folder, i.projects.values());
    let targets_of = |members: &[usize]| {
        let mut t = Targets::default();
        for &m in members {
            t.add(&procs[m], i.dsh_pid, i.dsh_cgroup);
        }
        t
    };
    let ports_of = |members: &[usize]| -> Vec<u16> {
        let mut out: Vec<u16> = members.iter().flat_map(|m| i.ports.get(&procs[*m].pid).cloned().unwrap_or_default()).collect();
        out.sort_unstable();
        out.dedup();
        out
    };
    let status_of = |id: &str, dsh_stopping: bool| if dsh_stopping || i.stopping.contains(id) { Status::Stopping } else { Status::Running };

    // terminals: each session's running terminals in dsh's order, matched to that session's
    // terminal spawns in the order they started
    let mut by_session: HashMap<&str, Vec<&Terminal>> = HashMap::new();
    for t in i.terminals.iter().filter(|t| t.running) {
        by_session.entry(t.session.as_str()).or_default().push(t);
    }
    let mut term_spawns: HashMap<String, Vec<(usize, &Vec<usize>)>> = HashMap::new();
    for (root, s) in &spawns {
        if let Spawn::Terminal(sess, members) = s {
            term_spawns.entry(sess.clone()).or_default().push((*root, members));
        }
    }
    for (sess, terms) in &by_session {
        let found = term_spawns.get(*sess).cloned().unwrap_or_default();
        for (k, t) in terms.iter().enumerate() {
            let id = format!("term:{}:{}", t.session, t.id);
            let spawn = found.get(k);
            let members: Vec<usize> = spawn.map(|(_, m)| (*m).clone()).unwrap_or_default();
            claimed.extend(members.iter().copied());
            // the label: what runs in the front of the terminal, else a background send's text,
            // else its title
            let shell = spawn.and_then(|(_, m)| m.iter().copied().find(|&x| procs[x].terminal_session.is_some()));
            let front = shell.and_then(|sh| {
                let tp = procs[sh].tpgid;
                members.iter().copied().filter(|&x| x != sh && tp > 0 && procs[x].pgid == tp).min_by_key(|&x| (procs[x].start_ms, procs[x].pid))
            });
            let sent = i.jobs.iter().filter(|j| j.live() && j.terminal().is_some_and(|(tid, _)| tid == t.id)).max_by_key(|j| j.started_ms);
            let label = front
                .map(|x| procs[x].cmd.clone())
                .or_else(|| sent.map(|j| first_line(j.terminal().map_or("", |(_, text)| text))))
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| if t.title.is_empty() { t.shell.clone() } else { t.title.clone() });
            if let (Some(sh), Some(_)) = (shell, front) {
                let tp = procs[sh].tpgid;
                let pids = members.iter().filter(|&&x| procs[x].pgid == tp).map(|&x| (procs[x].pid, procs[x].start)).collect();
                built.front.insert(id.clone(), (tp, pids));
            }
            let started_ms = spawn.map(|(r, _)| procs[*r].start_ms).unwrap_or(i.now_ms);
            built.targets.insert(id.clone(), targets_of(&members));
            built.rows.push(Row {
                status: status_of(&id, false),
                kind: Kind::Terminal,
                label,
                project: if t.cwd.is_empty() { project_of(&t.session) } else { holding(&t.cwd) },
                started_ms,
                ended_ms: 0,
                ports: ports_of(&members),
                id,
            });
        }
    }

    // MCP servers dsh runs: a row each, its negotiation probe (if one still runs) with it
    let mut servers: Vec<(String, Vec<usize>)> = Vec::new();
    for (_, sp) in &spawns {
        if let Spawn::Server(name, members) = sp {
            claimed.extend(members.iter().copied());
            match servers.iter_mut().find(|(n, _)| n == name) {
                Some((_, m)) => m.extend(members.iter().copied()),
                None => servers.push((name.clone(), members.clone())),
            }
        }
    }
    for (name, members) in servers {
        let first = *members.iter().min_by_key(|&&m| (procs[m].start_ms, procs[m].pid)).expect("a server has a process");
        let id = format!("mcp:{name}:{}", i.dsh_pid);
        built.targets.insert(id.clone(), targets_of(&members));
        built.rows.push(Row {
            status: status_of(&id, false),
            kind: Kind::Process,
            label: i.servers.get(&name).filter(|l| !l.is_empty()).cloned().unwrap_or_else(|| procs[first].cmd.clone()),
            project: holding(&procs[first].cwd),
            started_ms: procs[first].start_ms,
            ended_ms: 0,
            ports: ports_of(&members),
            id,
        });
    }

    // commands: each live command job matched to the spawn that runs it, by its command in the
    // spawn's command lines and by start time
    let mut cmd_spawns: Vec<(usize, &Vec<usize>)> =
        spawns.iter().filter_map(|(r, s)| if let Spawn::Command(m) = s { Some((*r, m)) } else { None }).collect();
    let mut jobs: Vec<&Job> = i.jobs.iter().filter(|j| j.live() && j.is_command()).collect();
    jobs.sort_by_key(|j| (j.started_ms, j.id.clone()));
    for j in jobs {
        let want = normalize(&first_line(&j.label));
        let best = cmd_spawns
            .iter()
            .enumerate()
            .filter_map(|(k, (root, members))| {
                let text = !want.is_empty() && members.iter().any(|&m| normalize(&procs[m].cmd).contains(&want));
                let dt = procs[*root].start_ms.abs_diff(j.started_ms);
                let close = dt <= 3000;
                (text || close).then_some((k, (!text) as u8, dt))
            })
            .min_by_key(|&(_, miss, dt)| (miss, dt))
            .map(|(k, _, _)| k);
        let members: Vec<usize> = best.map(|k| cmd_spawns.remove(k).1.clone()).unwrap_or_default();
        claimed.extend(members.iter().copied());
        let ports = ports_of(&members);
        let id = format!("job:{}:{}", j.session, j.id);
        built.targets.insert(id.clone(), targets_of(&members));
        if i.now_ms.saturating_sub(j.started_ms) < SHOW_AFTER_MS && ports.is_empty() && !i.stopping.contains(&id) {
            continue;
        }
        built.rows.push(Row {
            status: status_of(&id, j.status == "stopping"),
            kind: Kind::Background,
            label: first_line(&j.label),
            project: project_of(&j.session),
            started_ms: j.started_ms,
            ended_ms: 0,
            ports,
            id,
        });
    }

    // a command dsh started a moment ago whose job hasn't reached the list yet: wait for it
    for (root, members) in cmd_spawns {
        if i.now_ms.saturating_sub(procs[root].start_ms) < JOB_WAIT_MS {
            claimed.extend(members.iter().copied());
        }
    }

    // anything of the agent's that no job or terminal accounts for, one row per process group
    let loose: Vec<usize> = (0..procs.len()).filter(|n| procs[*n].agent && !claimed.contains(n)).collect();
    let loose_set: HashSet<i32> = loose.iter().map(|&n| procs[n].pid).collect();
    let mut groups: Vec<(i32, Vec<usize>)> = Vec::new();
    for &n in &loose {
        // Windows has no process groups: the topmost loose process stands for its tree
        let key = if procs[n].pgid > 0 && procs[n].pgid != i.dsh_pid {
            procs[n].pgid
        } else {
            let mut top = n;
            for _ in 0..64 {
                match (0..procs.len()).find(|&x| procs[x].pid == procs[top].ppid && loose_set.contains(&procs[x].pid)) {
                    Some(up) => top = up,
                    None => break,
                }
            }
            procs[top].pid
        };
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, m)) => m.push(n),
            None => groups.push((key, vec![n])),
        }
    }
    for (key, members) in groups {
        // named after its first process that isn't a sandbox's wrapper
        let first = *members
            .iter()
            .min_by_key(|&&m| (is_wrapper(&procs[m].cmd), procs[m].start_ms, procs[m].pid))
            .expect("a group has members");
        let id = format!("other:{key}");
        let ports = ports_of(&members);
        // as with jobs: what ends at once doesn't flash by
        if i.now_ms.saturating_sub(procs[first].start_ms) < SHOW_AFTER_MS && ports.is_empty() && !i.stopping.contains(&id) {
            continue;
        }
        built.targets.insert(id.clone(), targets_of(&members));
        built.rows.push(Row {
            status: status_of(&id, false),
            kind: Kind::Process,
            label: procs[first].cmd.clone(),
            project: holding(&procs[first].cwd),
            started_ms: procs[first].start_ms,
            ended_ms: 0,
            ports,
            id,
        });
    }
    // a row for each app, its Stop by its processes alone: it shares its group and scope with the
    // command that opened it
    let mut by_app: std::collections::BTreeMap<i32, Vec<&Proc>> = Default::default();
    for p in &apps {
        by_app.entry(p.app.unwrap_or(p.pid)).or_default().push(p);
    }
    for (app, members) in by_app {
        let first = members.iter().min_by_key(|p| (p.pid != app, p.start_ms, p.pid)).expect("an app has a process");
        let id = format!("app:{app}");
        let mut ports: Vec<u16> = members.iter().flat_map(|p| i.ports.get(&p.pid).cloned().unwrap_or_default()).collect();
        ports.sort_unstable();
        ports.dedup();
        built.targets.insert(id.clone(), Targets { pids: members.iter().map(|p| (p.pid, p.start)).collect(), app: true, ..Default::default() });
        built.rows.push(Row {
            status: status_of(&id, false),
            kind: Kind::Desktop,
            label: first.cmd.clone(),
            project: holding(&first.cwd),
            started_ms: first.start_ms,
            ended_ms: 0,
            ports,
            id,
        });
    }
    built.rows.sort_by(|a, b| (a.started_ms, &a.id).cmp(&(b.started_ms, &b.id)));
    built
}

/// A process that only wraps the command: bubblewrap (dsh's sandbox) or `systemd-run` (its scope).
pub fn is_wrapper(cmd: &str) -> bool {
    let program = cmd.split_whitespace().next().unwrap_or("");
    matches!(program.rsplit('/').next().unwrap_or(""), "bwrap" | "systemd-run")
}

fn normalize(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ------------------------------------------------------------------ from last time

/// The list, kept in LocalLM's data folder so that what still runs after a crash is listed the
/// next time the Code screen opens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    /// The boot it was saved in (`platform::proc::boot_id`); after a reboot nothing in it runs.
    #[serde(default)]
    pub boot: Option<String>,
    #[serde(default)]
    pub dsh_pid: i32,
    #[serde(default)]
    pub dsh_start: u64,
    /// When that dsh started, in ms since the epoch.
    #[serde(default)]
    pub dsh_ms: u64,
    #[serde(default)]
    pub rows: Vec<SavedRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedRow {
    pub id: String,
    pub kind: Kind,
    pub label: String,
    #[serde(default)]
    pub project: String,
    pub started_ms: u64,
    #[serde(default)]
    pub pids: Vec<(i32, u64)>,
    #[serde(default)]
    pub pgids: Vec<i32>,
    #[serde(default)]
    pub cgroups: Vec<String>,
}

/// The saved form of the rows (rows from last time keep their first id). Apps opened on the desktop
/// aren't kept: they're found again by their marks.
pub fn save(boot: Option<String>, dsh_pid: i32, dsh_start: u64, dsh_ms: u64, rows: &[Row], targets: &HashMap<String, Targets>) -> Saved {
    Saved {
        boot,
        dsh_pid,
        dsh_start,
        dsh_ms,
        rows: rows
            .iter()
            .filter(|r| !r.desktop_app())
            .filter_map(|r| {
                let t = targets.get(&r.id)?;
                (!t.pids.is_empty()).then(|| SavedRow {
                    id: r.id.strip_prefix("last:").unwrap_or(&r.id).to_string(),
                    kind: r.kind,
                    label: r.label.clone(),
                    project: r.project.clone(),
                    started_ms: r.started_ms,
                    pids: t.pids.clone(),
                    pgids: t.pgids.clone(),
                    cgroups: t.cgroups.clone(),
                })
            })
            .collect(),
    }
}

/// The saved rows whose processes still run, as rows from last time (kind [`Kind::Leftover`]) with
/// what their Stop acts on. `group_of(pid, start)` is the process group of that very process, if it
/// still runs: a saved group counts only while one of its saved processes is in it (its number may
/// be someone else's by now), and only dsh's own scopes are taken from the file. Nothing, if it was saved before a reboot
/// (`boot`: this boot's id).
pub fn from_last_time(saved: &Saved, boot: Option<&str>, group_of: impl Fn(i32, u64) -> Option<i32>) -> Vec<(Row, Targets)> {
    if saved.boot.as_deref() != boot {
        return Vec::new();
    }
    saved
        .rows
        .iter()
        .filter_map(|r| {
            let (pids, now): (Vec<(i32, u64)>, Vec<i32>) = r.pids.iter().filter_map(|&(p, s)| group_of(p, s).map(|g| ((p, s), g))).unzip();
            if pids.is_empty() {
                return None;
            }
            let row = Row {
                id: format!("last:{}", r.id),
                kind: Kind::Leftover,
                label: r.label.clone(),
                project: r.project.clone(),
                status: Status::Running,
                started_ms: r.started_ms,
                ended_ms: 0,
                ports: Vec::new(),
            };
            let cgroups = r.cgroups.iter().filter(|c| is_dsh_scope(c)).cloned().collect();
            let pgids = r.pgids.iter().copied().filter(|g| now.contains(g)).collect();
            Some((row, Targets { pgids, cgroups, pids, app: false }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(pid: i32, ppid: i32, pgid: i32, start_ms: u64, cmd: &str) -> Proc {
        Proc { pid, ppid, pgid, sid: pgid, start: start_ms / 10, start_ms, cmd: cmd.into(), cwd: "/proj".into(), ..Default::default() }
    }
    fn agent(mut x: Proc) -> Proc {
        x.agent = true;
        x
    }
    fn term(mut x: Proc, session: &str) -> Proc {
        x.agent = true;
        x.terminal_session = Some(session.into());
        x
    }
    fn job(id: &str, kind: &str, label: &str, status: &str, started_ms: u64) -> Job {
        Job { session: "s1".into(), id: id.into(), kind: kind.into(), label: label.into(), status: status.into(), started_ms, finished_ms: None, exit_code: None }
    }

    fn inputs<'a>(procs: &'a [Proc], jobs: &'a [Job], terminals: &'a [Terminal], ports: &'a HashMap<i32, Vec<u16>>, stopping: &'a HashSet<String>, projects: &'a HashMap<String, String>) -> Inputs<'a> {
        static NO_SERVERS: std::sync::LazyLock<HashMap<String, String>> = std::sync::LazyLock::new(HashMap::new);
        Inputs { dsh_pid: 100, dsh_cgroup: Some("/app.slice/panel.scope"), procs, jobs, terminals, projects, ports, stopping, servers: &NO_SERVERS, now_ms: 60_000 }
    }

    #[test]
    fn jobs_terminals_and_loose_processes_make_one_list_and_plumbing_none() {
        let procs = vec![
            // a background server: bwrap, bwrap, the command
            p(200, 100, 200, 10_000, "bwrap --die-with-parent -- bash -c python3 -m http.server 8001"),
            p(201, 200, 200, 10_001, "bwrap --die-with-parent -- bash -c python3 -m http.server 8001"),
            agent(p(202, 201, 200, 10_002, "python3 -m http.server 8001")),
            // a terminal with a server in its front
            p(300, 100, 300, 20_000, "bwrap -- /bin/fish -i"),
            term(p(301, 300, 301, 20_001, "/bin/fish -i"), "s1"),
            term(p(302, 301, 302, 25_000, "python3 -m http.server 8002"), "s1"),
            // an MCP server: dsh's plumbing
            p(400, 100, 100, 5_000, "node mcp-server.js"),
            // a server that left the tree (setsid, its job long done)
            agent(Proc { cwd: "/proj/web".into(), ..p(500, 1, 500, 30_000, "python3 -m http.server 8003") }),
            // and two of a nohup'd group
            agent(p(600, 1, 590, 31_000, "nohup python3 -m http.server 8004")),
            agent(p(601, 600, 590, 31_500, "python3 worker.py")),
        ];
        let mut procs = procs;
        procs[4].tpgid = 302;
        let jobs = vec![
            job("bash-1", "bash", "python3 -m http.server 8001", "running", 9_990),
            job("bash-2", "bash", "ls", "completed", 9_000),
            job("agent-1", "subagent", "look around", "running", 1_000),
        ];
        let terminals = Terminal::list("s1", &json!([{"id": "t1", "title": "server", "cwd": "/proj", "shell": {"name": "fish"}, "state": "running"}]));
        let ports = HashMap::from([(202, vec![8001]), (302, vec![8002]), (500, vec![8003]), (601, vec![8004]), (400, vec![9999])]);
        let projects = HashMap::from([("s1".to_string(), "/proj".to_string())]);
        let stopping = HashSet::new();
        let b = build(&inputs(&procs, &jobs, &terminals, &ports, &stopping, &projects));
        let rows: Vec<(&str, Kind, &str, Vec<u16>)> = b.rows.iter().map(|r| (r.id.as_str(), r.kind, r.label.as_str(), r.ports.clone())).collect();
        assert_eq!(
            rows,
            vec![
                ("job:s1:bash-1", Kind::Background, "python3 -m http.server 8001", vec![8001]),
                ("term:s1:t1", Kind::Terminal, "python3 -m http.server 8002", vec![8002]),
                ("other:500", Kind::Process, "python3 -m http.server 8003", vec![8003]),
                ("other:590", Kind::Process, "nohup python3 -m http.server 8004", vec![8004]),
            ]
        );
        assert_eq!(b.rows[1].started_ms, 20_000);
        assert_eq!(b.rows[0].addresses(), vec!["localhost:8001"]);
        // every row's project is the project folder, a server started in a subfolder too
        assert!(b.rows.iter().all(|r| r.project == "/proj"), "{:?}", b.rows.iter().map(|r| &r.project).collect::<Vec<_>>());
        let t = &b.targets["job:s1:bash-1"];
        assert_eq!(t.pgids, vec![200]);
        assert_eq!(t.pids.len(), 3);
        assert_eq!(b.front["term:s1:t1"].0, 302);
        // nothing of dsh's plumbing is anyone's target
        assert!(b.targets.values().all(|t| t.pids.iter().all(|&(pid, _)| pid != 400) && !t.pgids.contains(&100)));
    }

    #[test]
    fn a_short_command_waits_to_be_listed_and_a_stopping_one_says_so() {
        let procs = vec![agent(p(200, 100, 200, 59_800, "sleep 1"))];
        let jobs = vec![job("bash-1", "bash", "sleep 1", "running", 59_700)];
        let (ports, projects) = (HashMap::new(), HashMap::new());
        let mut stopping = HashSet::new();
        let b = build(&inputs(&procs, &jobs, &[], &ports, &stopping, &projects));
        assert!(b.rows.is_empty(), "{:?}", b.rows);
        // still its job's, not "other"
        assert!(b.targets.contains_key("job:s1:bash-1"));
        stopping.insert("job:s1:bash-1".to_string());
        let b = build(&inputs(&procs, &jobs, &[], &ports, &stopping, &projects));
        assert_eq!(b.rows[0].status, Status::Stopping);
        let jobs = vec![job("bash-1", "bash", "sleep 1", "stopping", 1_000)];
        let b = build(&inputs(&procs, &jobs, &[], &ports, &HashSet::new(), &projects));
        assert_eq!(b.rows[0].status, Status::Stopping);
    }

    #[test]
    fn a_command_waits_for_its_job_and_is_named_after_the_command() {
        let procs = vec![
            agent(p(200, 100, 200, 58_500, "bwrap --die-with-parent -- bash -c python3 -m http.server 8001")),
            agent(p(201, 200, 200, 58_501, "bwrap --die-with-parent -- bash -c python3 -m http.server 8001")),
            agent(p(202, 201, 200, 58_502, "python3 -m http.server 8001")),
        ];
        let ports = HashMap::from([(202, vec![8001])]);
        let (stopping, projects) = (HashSet::new(), HashMap::new());
        let b = build(&inputs(&procs, &[], &[], &ports, &stopping, &projects));
        assert!(b.rows.is_empty(), "taken for other before its job came: {:?}", b.rows);
        let mut later = inputs(&procs, &[], &[], &ports, &stopping, &projects);
        later.now_ms = 70_000;
        let b = build(&later);
        assert_eq!(b.rows.len(), 1);
        assert_eq!((b.rows[0].kind, b.rows[0].label.as_str()), (Kind::Process, "python3 -m http.server 8001"));
    }

    #[test]
    fn two_commands_at_once_go_to_their_own_jobs() {
        let procs = vec![
            agent(p(200, 100, 200, 10_000, "python3 -m http.server 9001")),
            agent(p(210, 100, 210, 10_010, "python3 -m http.server 9002")),
        ];
        let jobs = vec![
            job("b", "bash", "python3 -m http.server 9002", "running", 10_000),
            job("a", "bash", "python3 -m http.server   9001\n# serve it", "running", 10_000),
        ];
        let ports = HashMap::from([(200, vec![9001]), (210, vec![9002])]);
        let (stopping, projects) = (HashSet::new(), HashMap::new());
        let b = build(&inputs(&procs, &jobs, &[], &ports, &stopping, &projects));
        let got: Vec<(&str, Vec<u16>)> = b.rows.iter().map(|r| (r.id.as_str(), r.ports.clone())).collect();
        assert_eq!(got, vec![("job:s1:a", vec![9001]), ("job:s1:b", vec![9002])]);
    }

    #[test]
    fn a_folder_belongs_to_the_project_that_holds_it() {
        let projects = ["/home/a/proj".to_string(), "/home/a/proj/sub".to_string(), "/home/a/pro".to_string()];
        assert_eq!(project_holding("/home/a/proj/web", &projects), "/home/a/proj");
        assert_eq!(project_holding("/home/a/proj/sub/x", &projects), "/home/a/proj/sub", "the nearest project");
        assert_eq!(project_holding("/home/a/proj2", &projects), "/home/a/proj2", "whole components only");
        assert_eq!(project_holding("/home/a/proj/web (deleted)", &projects), "/home/a/proj");
        assert_eq!(project_holding("/tmp", &projects), "/tmp");
        assert_eq!(project_holding("", &projects), "");
    }

    #[test]
    fn frames_and_terminals_are_read() {
        let f = json!({"type": "rows", "jobs": [{"id": "bash-9", "kind": "bash", "label": "npm run dev", "status": "running", "startedAt": 5, "output": {"total": 0, "earliest": 0}}]});
        let jobs = jobs_of_frame("s", &f).unwrap();
        assert_eq!(jobs[0], Job { session: "s".into(), id: "bash-9".into(), kind: "bash".into(), label: "npm run dev".into(), status: "running".into(), started_ms: 5, finished_ms: None, exit_code: None });
        assert!(jobs_of_frame("s", &json!({"type": "gap"})).is_none());
        let pty = job("pty-1", "pty-send", "8ea9: npm start", "running", 1);
        assert_eq!(pty.terminal(), Some(("8ea9", "npm start")));
        assert!(!pty.is_command());
        assert_eq!(command_text(b"python3\0-m\0http.server\0"), "python3 -m http.server");
        assert_eq!(first_line("\n  cd x &&\n npm start"), "cd x &&");
    }

    #[test]
    fn times_and_the_quit_note_read_well() {
        assert_eq!(elapsed_text(42_000), "42s");
        assert_eq!(elapsed_text(185_000), "3m 05s");
        assert_eq!(elapsed_text(7_620_000), "2h 07m");
        assert_eq!(elapsed_text(273_600_000), "3d 04h");
        assert_eq!(quit_note(0, 0), None);
        assert_eq!(quit_note(1, 0).unwrap(), "1 process is running; quitting stops it.");
        assert_eq!(quit_note(2, 0).unwrap(), "2 processes are running; quitting stops them.");
        assert_eq!(quit_note(1, 1).unwrap(), "1 subagent is running; quitting stops it.");
        assert_eq!(quit_note(3, 2).unwrap(), "2 subagents and 1 process are running; quitting stops them.");
        assert_eq!(leftover_note(0), None);
        assert_eq!(leftover_note(2).unwrap(), "LocalLM didn't shut down cleanly last time, so 2 processes it had started are still running.");
    }

    #[test]
    fn rows_end_as_the_design_names_it() {
        let view = |status: &str, exit: Value| Job::from_view("s1", &json!({"id": "bash-1", "kind": "bash", "label": "make", "status": status, "startedAt": 5, "finishedAt": 9, "exitCode": exit})).unwrap();
        assert_eq!(view("completed", json!(0)).ended(), Some(Status::Exited(Some(0))));
        assert_eq!(view("completed", json!(2)).ended(), Some(Status::Exited(Some(2))));
        assert_eq!(view("killed", Value::Null).ended(), Some(Status::Stopped));
        assert_eq!(view("failed", Value::Null).ended(), Some(Status::Failed));
        assert_eq!(view("running", Value::Null).ended(), None);
        assert_eq!(view("completed", json!(0)).finished_ms, Some(9));
        let term = |state: &str, exit: Value| Terminal::from_info("s1", &json!({"id": "t1", "state": state, "exitCode": exit})).unwrap();
        assert_eq!(term("exited", json!(130)).ended(), Some(Status::Exited(Some(130))));
        assert_eq!(term("exited", Value::Null).ended(), Some(Status::Exited(None)));
        assert_eq!(term("failed", Value::Null).ended(), Some(Status::Failed));
        assert_eq!(term("running", Value::Null).ended(), None);
        assert_eq!((Status::Exited(None).word(), Status::Exited(Some(3)).exit_code()), ("exited", Some(3)));
        assert!(Status::Stopping.live() && !Status::Stopped.live() && !Status::Failed.live());
        assert_eq!([Kind::Background, Kind::Terminal, Kind::Process, Kind::Leftover].map(Kind::word), ["background", "terminal", "process", "leftover"]);
        let mut row = Row { id: "a".into(), kind: Kind::Process, label: String::new(), project: String::new(), status: Status::Running, started_ms: 1_000, ended_ms: 0, ports: vec![] };
        assert_eq!(row.elapsed_ms(9_000), 8_000);
        (row.status, row.ended_ms) = (Status::Stopped, 4_000);
        assert_eq!(row.elapsed_ms(9_000), 3_000, "an ended row's clock stands still");
    }

    #[test]
    fn scopes_are_recognised_by_name() {
        let cg = "/user.slice/user-1000.slice/user@1000.service/app.slice/dsh-subprocess-4242-a1b2c3d4e5f6.scope";
        assert!(is_dsh_scope(cg));
        assert_eq!(scope_owner(cg), Some(4242));
        assert_eq!(scope_owner("/x/dsh-terminal-77-00ff.scope"), Some(77));
        assert!(!is_dsh_scope("/user.slice/app-gnome-llm\\x2dpanel-1.scope"));
    }

    #[test]
    fn an_app_opened_on_the_desktop_is_a_row_of_its_own() {
        // `xdg-open` in a command that still runs: the browser is under it, in its group and scope
        let scope = Some("/a/dsh-subprocess-10-ab.scope".to_string());
        let mut sh = agent(p(20, 10, 20, 1000, "/bin/bash -c xdg-open http://x; npm run dev"));
        let mut web = agent(p(21, 20, 20, 1100, "/usr/bin/browser http://x"));
        let mut tab = p(22, 21, 20, 1200, "/usr/bin/browser --tab");
        let mut dev = agent(p(23, 20, 20, 1300, "node dev.js"));
        for x in [&mut sh, &mut web, &mut tab, &mut dev] {
            x.cgroup = scope.clone();
        }
        (web.app, tab.app) = (Some(21), Some(21));
        let (projects, ports) = (HashMap::new(), HashMap::new());
        let b = build(&Inputs {
            dsh_pid: 10,
            dsh_cgroup: None,
            procs: &[sh, web, tab, dev],
            jobs: &[job("j1", "bash", "xdg-open http://x; npm run dev", "running", 1000)],
            terminals: &[],
            projects: &projects,
            ports: &ports,
            stopping: &HashSet::new(),
            servers: &HashMap::new(),
            now_ms: 100_000,
        });
        let rows: Vec<(&str, Kind, &str)> = b.rows.iter().map(|r| (r.id.as_str(), r.kind, r.label.as_str())).collect();
        assert_eq!(rows, [("job:s1:j1", Kind::Background, "xdg-open http://x; npm run dev"), ("app:21", Kind::Desktop, "/usr/bin/browser http://x")]);
        assert_eq!(b.targets["job:s1:j1"].pids.iter().map(|p| p.0).collect::<Vec<_>>(), [20, 23]);
        let t = &b.targets["app:21"];
        assert_eq!((t.pids.len(), t.pgids.len(), t.cgroups.len(), t.app), (2, 0, 0, true));
        assert!(save(None, 10, 1, 1, &b.rows, &b.targets).rows.iter().all(|r| r.id != "app:21"));
    }

    #[test]
    fn what_still_runs_is_listed_from_last_time() {
        let row = Row { id: "other:500".into(), kind: Kind::Process, label: "python3 -m http.server 8003".into(), project: "/p".into(), status: Status::Running, started_ms: 7, ended_ms: 0, ports: vec![8003] };
        let scope = "/user.slice/user-1000.slice/user@1000.service/app.slice/dsh-subprocess-10-a1b2c3d4e5f6.scope";
        let app = "/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-llm\\x2dpanel-1.scope";
        let t = Targets { pgids: vec![500, 600], cgroups: vec![scope.into(), app.into()], pids: vec![(500, 70), (501, 71)], app: false };
        let boot = Some("b1".to_string());
        let saved = save(boot.clone(), 10, 1, 5, std::slice::from_ref(&row), &HashMap::from([("other:500".to_string(), t)]));
        let text = serde_json::to_string(&saved).unwrap();
        let back: Saved = serde_json::from_str(&text).unwrap();
        assert_eq!(back, saved);
        let last = from_last_time(&back, Some("b1"), |pid, start| (pid == 501 && start == 71).then_some(500));
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].0.id, "last:other:500");
        assert_eq!((last[0].0.kind, last[0].0.status), (Kind::Leftover, Status::Running));
        assert_eq!(last[0].1.pids, vec![(501, 71)]);
        // a group none of them is in any more isn't theirs
        assert_eq!(last[0].1.pgids, vec![500]);
        // only dsh's own scopes are taken from the file
        assert_eq!(last[0].1.cgroups, vec![scope.to_string()]);
        assert!(from_last_time(&back, Some("b1"), |_, _| None).is_empty());
        // after a reboot a pid and start time can name another process: nothing is listed
        assert!(from_last_time(&back, Some("b2"), |_, _| Some(500)).is_empty());
        // a row from last time saved again keeps its id
        assert_eq!(save(boot, 0, 0, 0, &[last[0].0.clone()], &HashMap::from([(last[0].0.id.clone(), last[0].1.clone())])).rows[0].id, "other:500");
    }
}
