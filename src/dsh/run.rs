//! The Code screen's dsh process: started as `dsh web` on 127.0.0.1 under its own `DSH_HOME`,
//! signed in with the token it prints, and stopped so that its own clean-up runs.
//!
//! - **Memory:** the memory note goes into `DSH_HOME`'s `AGENTS.md` (dsh gives it to a session's
//!   first request, as a note); `DSH_AGENTS_HOME` is a folder of LocalLM's, so the user's
//!   `~/.agents` (another app's instructions and skills) stays out.
//! - **Start:** the patches (model, privacy, terminals) are written into `DSH_HOME`, then
//!   `dsh web --patch … --host 127.0.0.1 --port <free> --no-open` starts with a cleared
//!   environment: what `dsh::env` keeps (the desktop session included), the privacy
//!   switches (no API key: the gate puts those on each request, see `models::Key`), and `LLM_PANEL_DSH_HOME`, the mark every process that
//!   inherits dsh's environment carries (dsh's own commands get a cleaned environment, with
//!   `DSH_PROFILE_DIR` under `DSH_HOME` instead). dsh is in a process group of its own and gets
//!   SIGTERM if the thread that started it ends (`platform::proc::spawn_owned`).
//! - **The API keys:** while one is saved, dsh starts behind a wall (`platform::wall`): for it and
//!   all it starts, `~/local-llm/.keys` is empty. A dsh that runs when the first key is saved starts
//!   again once it's idle ([`Instance::walled`], `watch::View::exposed`).
//! - **Stop:** dsh ends its commands' scopes and process groups itself when it is told to stop
//!   (SIGTERM; a Ctrl+C on Windows, where Node gets no SIGTERM). [`Instance::stop`] asks, waits,
//!   then kills dsh's group. What may still run after that is the process list's to sweep
//!   (`watch`).
use super::client::{CallError, Client};
use crate::platform::{self, Sig};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The mark in dsh's environment: every process that inherits it (terminals, and what they
/// start) names the `DSH_HOME` it belongs to.
pub const MARK_ENV: &str = "LLM_PANEL_DSH_HOME";
/// How many of dsh's last stderr lines a failure keeps.
const LOG_LINES: usize = 40;

/// How to start dsh.
#[derive(Clone, Debug)]
pub struct Config {
    pub program: PathBuf,
    /// `DSH_HOME`: dsh's data, and the patches.
    pub home: PathBuf,
    /// Where dsh itself runs (its sessions run in their projects).
    pub cwd: PathBuf,
    /// (file name, text): written into `home` and given with `--patch`, in this order.
    pub patches: Vec<(String, String)>,
    /// `home`'s `AGENTS.md`: the memory note when memory is on (else the file goes).
    pub agents: Option<String>,
    /// The environment besides the mark and `DSH_HOME` (the environment is cleared first).
    pub env: Vec<(String, OsString)>,
    /// The models dsh is given, in `patches`' first layer (the first is its default).
    pub routes: Vec<super::models::Route>,
    /// How long dsh may take to print its address.
    pub ready_within: Duration,
}

impl Config {
    /// The Code screen's dsh for a model profile: LocalLM's patches and environment.
    pub fn for_profile(prof: &crate::store::ModelProfile, n_ctx: u64) -> Config {
        Config::for_profiles(&[prof], n_ctx)
    }

    /// The same for several models (Plan's and Build's): the first is dsh's default.
    pub fn for_profiles(profs: &[&crate::store::ModelProfile], n_ctx: u64) -> Config {
        let mut env: Vec<(String, OsString)> = crate::dsh::env::kept_env().map(|(k, v)| (k.to_string(), v)).collect();
        for (k, v) in super::code_env() {
            env.push((k.to_string(), v.into()));
        }
        // setup's own Node.js, for MCP servers too (`npx`): after what the user has
        if platform::WINDOWS
            && let Some((_, path)) = env.iter_mut().find(|(k, _)| k == "PATH")
        {
            let own = crate::setup::agent::own_node_dir();
            if own.is_dir() && let Ok(p) = std::env::join_paths(std::env::split_paths(path).chain([own])) {
                *path = p;
            }
        }
        Config {
            program: super::program(),
            home: super::code_home(),
            // (dsh takes a `.env` where it's started, too)
            cwd: super::code_home(),
            patches: super::code_patches(profs, n_ctx).into_iter().map(|(n, t)| (n.to_string(), t)).collect(),
            agents: None,
            env,
            routes: super::models::routes(profs, n_ctx),
            ready_within: Duration::from_secs(90),
        }
    }
}

/// A running dsh.
pub struct Instance {
    pub pid: i32,
    /// The process's start time as the OS counts it (see `platform::proc::Facts`).
    pub start: u64,
    pub started_ms: u64,
    pub port: u16,
    pub home: PathBuf,
    pub client: Client,
    child: Mutex<Option<Child>>,
    log: Arc<Mutex<VecDeque<String>>>,
    /// It was started where the API keys' folder is empty.
    pub walled: bool,
}

fn free_port() -> Option<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    l.local_addr().ok().map(|a| a.port())
}

/// The address with the sign-in token in a line dsh printed, if it is one.
pub fn token_url(line: &str, port: u16) -> Option<String> {
    let prefix = format!("http://127.0.0.1:{port}/");
    let at = line.find(&prefix)?;
    let url: String = line[at..].chars().take_while(|c| !c.is_whitespace()).collect();
    url.contains("token=").then_some(url)
}

/// A line of dsh's output with any token hidden (for logs).
pub fn hide_token(line: &str) -> String {
    match line.find("token=") {
        Some(at) => {
            let rest: String = line[at + 6..].chars().skip_while(|c| !c.is_whitespace() && *c != '&').collect();
            format!("{}token=…{rest}", &line[..at])
        }
        None => line.to_string(),
    }
}

/// The file of `home` dsh reads the memory note from.
pub const AGENTS_FILE: &str = "AGENTS.md";
/// The folder `DSH_AGENTS_HOME` names (in `home`; LocalLM puts nothing there).
pub const AGENTS_HOME: &str = "agents";

/// The memory note as `home`'s `AGENTS.md`, or no such file. dsh looks at it before each turn: a
/// new session gets it whole, one that had another is told what changed (or that it's gone).
pub fn write_note(home: &std::path::Path, text: Option<&str>) -> Result<(), String> {
    let note = home.join(AGENTS_FILE);
    match text {
        Some(t) => {
            let t = format!("{t}\n");
            if std::fs::read_to_string(&note).is_ok_and(|is| is == t) { Ok(()) } else { crate::mcp::write_private(&note, t.as_bytes()) }
        }
        None => match std::fs::remove_file(&note) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't remove {}: {e}", note.display())),
            _ => Ok(()),
        },
    }
}

/// Writes the patches and the memory note into `home`, and makes the `DSH_AGENTS_HOME` folder.
fn write_patches(cfg: &Config) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(&cfg.home).map_err(|e| format!("Couldn't make {}: {e}", cfg.home.display()))?;
    let _ = platform::fs::set_mode(&cfg.home, 0o700);
    let mut out = Vec::new();
    for (name, text) in &cfg.patches {
        let p = cfg.home.join(name);
        super::home::write(&p, text.as_bytes())?;
        out.push(p);
    }
    write_note(&cfg.home, cfg.agents.as_deref())?;
    let agents = cfg.home.join(AGENTS_HOME);
    std::fs::create_dir_all(&agents).map_err(|e| format!("Couldn't make {}: {e}", agents.display()))?;
    let _ = platform::fs::set_mode(&agents, 0o700);
    Ok(out)
}

impl Instance {
    /// Starts dsh and signs in. Call it from a thread that lives as long as dsh should: dsh gets
    /// SIGTERM when that thread ends. Setting `cancel` gives up the start (dsh is stopped).
    pub fn start(cfg: &Config, cancel: &std::sync::atomic::AtomicBool) -> Result<Instance, String> {
        if !cfg.program.is_file() {
            return Err(format!("DeepSeek Harness isn't installed at {}.", cfg.program.display()));
        }
        // (it runs on Node.js, which the system may have lost or updated since)
        let path = cfg.env.iter().find(|(k, _)| k == "PATH").map(|(_, v)| v.clone());
        let path = path.as_deref();
        if let Some(why) = crate::setup::agent::cant_run(&cfg.program, path) {
            return Err(why);
        }
        let patches = write_patches(cfg)?;
        super::home::check(&cfg.home)?;
        let port = free_port().ok_or("No free local port for DeepSeek Harness.")?;
        let command = || {
            let mut cmd = super::command(&cfg.program, path);
            cmd.arg("web");
            for p in &patches {
                cmd.arg("--patch").arg(p);
            }
            cmd.args(["--host", "127.0.0.1", "--port", &port.to_string(), "--no-open"]);
            cmd.current_dir(&cfg.cwd).env_clear();
            for (k, v) in &cfg.env {
                cmd.env(k, v);
            }
            cmd.env("DSH_HOME", &cfg.home).env("DSH_AGENTS_HOME", cfg.home.join(AGENTS_HOME)).env(MARK_ENV, &cfg.home);
            cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            cmd
        };
        // while a key is saved, dsh and all it starts run where the keys' folder is empty (only then:
        // `sudo` doesn't work there). Where that can't be, the guard's words are what there is, and
        // Settings says so (`keys::protection`)
        let walled = (crate::keys::any() && crate::keys::walls())
            .then(|| platform::wall::spawn_owned_without(&mut command(), &crate::keys::dir()).inspect_err(|_| crate::keys::no_walls()).ok())
            .flatten();
        let (mut child, walled) = match walled {
            Some(c) => (c, true),
            None => (platform::proc::spawn_owned(&mut command()).map_err(|e| format!("Couldn't start DeepSeek Harness: {e}"))?, false),
        };
        let pid = child.id() as i32;
        let facts = platform::proc::facts_of(pid);
        let log: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));

        let (tx, rx) = channel::<String>();
        if let Some(out) = child.stdout.take() {
            let log = log.clone();
            std::thread::Builder::new()
                .name("dsh-out".into())
                .spawn(move || {
                    for line in BufReader::new(out).lines().map_while(Result::ok) {
                        if let Some(url) = token_url(&line, port) {
                            let _ = tx.send(url);
                        }
                        push(&log, hide_token(&line));
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        if let Some(err) = child.stderr.take() {
            let log = log.clone();
            std::thread::Builder::new()
                .name("dsh-err".into())
                .spawn(move || {
                    for line in BufReader::new(err).lines().map_while(Result::ok) {
                        push(&log, hide_token(&line));
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        let mut inst = Instance {
            pid,
            start: facts.as_ref().map_or(0, |f| f.start),
            started_ms: facts.as_ref().map_or_else(now_ms, |f| f.start_ms),
            port,
            home: cfg.home.clone(),
            // replaced once signed in
            client: Client::unsigned(port),
            child: Mutex::new(Some(child)),
            log,
            walled,
        };
        let end = Instant::now() + cfg.ready_within;
        let url = loop {
            if let Ok(url) = rx.recv_timeout(Duration::from_millis(100)) {
                break url;
            }
            if !inst.running() {
                let why = inst.log_tail(12);
                return Err(format!("DeepSeek Harness stopped while starting.{}", if why.is_empty() { String::new() } else { format!("\n{why}") }));
            }
            if Instant::now() > end {
                inst.stop(Duration::from_secs(3));
                return Err("DeepSeek Harness didn't start in time.".into());
            }
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                inst.stop(Duration::from_secs(3));
                return Err("Stopped while starting.".into());
            }
        };
        // a busy machine can keep dsh from answering for a while: tried again until the start's time
        // is up (each try waits 10 s)
        loop {
            match Client::sign_in(port, &url) {
                Ok(c) => {
                    inst.client = c;
                    return Ok(inst);
                }
                Err(e) if e.code == "io" && inst.running() && Instant::now() < end && !cancel.load(std::sync::atomic::Ordering::Relaxed) => {
                    push(&inst.log, format!("(LocalLM) signing in failed, trying again: {e}"));
                    std::thread::sleep(Duration::from_millis(250));
                }
                Err(e) => {
                    inst.stop(Duration::from_secs(3));
                    return Err(format!("Couldn't sign in to DeepSeek Harness: {e}"));
                }
            }
        }
    }

    /// dsh is still running (not reaped).
    pub fn running(&self) -> bool {
        let mut c = self.child.lock().unwrap_or_else(|e| e.into_inner());
        match c.as_mut() {
            Some(ch) => match ch.try_wait() {
                Ok(None) => true,
                _ => {
                    *c = None;
                    false
                }
            },
            None => false,
        }
    }

    /// dsh's last output lines (stderr and stdout, tokens hidden).
    pub fn log_tail(&self, n: usize) -> String {
        let log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.iter().skip(log.len().saturating_sub(n)).cloned().collect::<Vec<_>>().join("\n")
    }

    /// Asks dsh to stop (its clean-up ends its commands), waits up to `grace`, then kills its
    /// process group. True when dsh stopped by itself.
    pub fn stop(&self, grace: Duration) -> bool {
        if !self.running() {
            return true;
        }
        platform::proc::signal(self.pid, if platform::WINDOWS { Sig::Int } else { Sig::Term });
        let end = Instant::now() + grace;
        while Instant::now() < end {
            if !self.running() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        platform::proc::signal_group(self.pid, Sig::Kill);
        platform::proc::signal(self.pid, Sig::Kill);
        let end = Instant::now() + Duration::from_secs(2);
        while self.running() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// A call to dsh's API.
    pub fn call(&self, method: &str, args: serde_json::Value, timeout: Duration) -> Result<serde_json::Value, CallError> {
        self.client.call(method, args, timeout)
    }

}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop(Duration::from_secs(5));
    }
}

fn push(log: &Mutex<VecDeque<String>>, line: String) {
    let mut l = log.lock().unwrap_or_else(|e| e.into_inner());
    if l.len() == LOG_LINES {
        l.pop_front();
    }
    l.push_back(line);
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_url_is_found_and_hidden_in_logs() {
        let line = "dsh web: open http://127.0.0.1:4011/?token=abc123 to sign in";
        assert_eq!(token_url(line, 4011).as_deref(), Some("http://127.0.0.1:4011/?token=abc123"));
        assert_eq!(token_url(line, 4012), None);
        assert_eq!(token_url("http://127.0.0.1:4011/ no token", 4011), None);
        assert_eq!(hide_token(line), "dsh web: open http://127.0.0.1:4011/?token=… to sign in");
    }

    #[test]
    fn a_missing_program_is_said_plainly() {
        let cfg = Config {
            program: PathBuf::from("/nonexistent/dsh"),
            home: std::env::temp_dir().join("lp-dsh-none"),
            cwd: std::env::temp_dir(),
            patches: vec![],
            agents: None,
            env: vec![],
            routes: vec![],
            ready_within: Duration::from_secs(1),
        };
        let e = Instance::start(&cfg, &Default::default()).err().unwrap();
        assert!(e.contains("isn't installed"), "{e}");
    }

    #[test]
    fn the_memory_note_is_written_and_removed_with_the_switch() {
        let home = std::env::temp_dir().join(format!("lp-dsh-agents-{}", std::process::id()));
        let mut cfg = Config {
            program: PathBuf::from("/nonexistent/dsh"),
            home: home.clone(),
            cwd: std::env::temp_dir(),
            patches: vec![("a.patch.yml".into(), "- id: x\n".into())],
            agents: Some("## Memory\n- The cat is called Biscuit".into()),
            env: vec![],
            routes: vec![],
            ready_within: Duration::from_secs(1),
        };
        let written = write_patches(&cfg).unwrap();
        assert_eq!(written, [home.join("a.patch.yml")]);
        assert_eq!(std::fs::read_to_string(home.join(AGENTS_FILE)).unwrap(), "## Memory\n- The cat is called Biscuit\n");
        assert!(home.join(AGENTS_HOME).is_dir());
        if !platform::WINDOWS {
            let m = std::fs::metadata(home.join(AGENTS_FILE)).unwrap();
            assert_eq!(platform::fs::mode(&m) & 0o777, 0o600);
        }
        cfg.agents = None;
        write_patches(&cfg).unwrap();
        assert!(!home.join(AGENTS_FILE).exists(), "memory off: no note");
        write_patches(&cfg).unwrap();
        let _ = std::fs::remove_dir_all(&home);
    }
}
