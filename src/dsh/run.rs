//! The Code screen's dsh process: started as `dsh web` on 127.0.0.1 under its own `DSH_HOME`,
//! signed in with the token it prints, and stopped so that its own clean-up runs.
//!
//! - **Start:** the patches (model, privacy, terminals) are written into `DSH_HOME`, then
//!   `dsh web --patch … --host 127.0.0.1 --port <free> --no-open` starts with a cleared
//!   environment: what jcode keeps (`jcode::kept_env`, the desktop session included), the model
//!   server's key, the privacy switches, and `LLM_PANEL_DSH_HOME`, the mark every process that
//!   inherits dsh's environment carries (dsh's own commands get a cleaned environment, with
//!   `DSH_PROFILE_DIR` under `DSH_HOME` instead). dsh is in a process group of its own and gets
//!   SIGTERM if the thread that started it ends (`platform::proc::spawn_owned`).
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
    /// The environment besides the mark and `DSH_HOME` (the environment is cleared first).
    pub env: Vec<(String, OsString)>,
    /// How long dsh may take to print its address.
    pub ready_within: Duration,
}

impl Config {
    /// The Code screen's dsh for a model profile: LLM Panel's patches and environment.
    pub fn for_profile(prof: &crate::store::ModelProfile, n_ctx: u64) -> Config {
        let mut env: Vec<(String, OsString)> = crate::jcode::kept_env().map(|(k, v)| (k.to_string(), v)).collect();
        for (k, v) in super::launch_env(prof) {
            env.push((k.to_string(), v.into()));
        }
        Config {
            program: super::program(),
            home: super::code_home(),
            cwd: crate::store::root(),
            patches: super::code_patches(prof, n_ctx).into_iter().map(|(n, t)| (n.to_string(), t)).collect(),
            env,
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

fn write_patches(cfg: &Config) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(&cfg.home).map_err(|e| format!("Couldn't make {}: {e}", cfg.home.display()))?;
    let _ = platform::fs::set_mode(&cfg.home, 0o700);
    let mut out = Vec::new();
    for (name, text) in &cfg.patches {
        let p = cfg.home.join(name);
        crate::store::write_atomic(&p, text.as_bytes())?;
        out.push(p);
    }
    Ok(out)
}

impl Instance {
    /// Starts dsh and signs in. Call it from a thread that lives as long as dsh should: dsh gets
    /// SIGTERM when that thread ends. Setting `cancel` gives up the start (dsh is stopped).
    pub fn start(cfg: &Config, cancel: &std::sync::atomic::AtomicBool) -> Result<Instance, String> {
        if !cfg.program.is_file() {
            return Err(format!("DeepSeek Harness isn't installed at {}.", cfg.program.display()));
        }
        let patches = write_patches(cfg)?;
        let port = free_port().ok_or("No free local port for DeepSeek Harness.")?;
        let mut cmd = platform::command(&cfg.program);
        cmd.arg("web");
        for p in &patches {
            cmd.arg("--patch").arg(p);
        }
        cmd.args(["--host", "127.0.0.1", "--port", &port.to_string(), "--no-open"]);
        cmd.current_dir(&cfg.cwd).env_clear();
        for (k, v) in &cfg.env {
            cmd.env(k, v);
        }
        cmd.env("DSH_HOME", &cfg.home).env(MARK_ENV, &cfg.home);
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = platform::proc::spawn_owned(&mut cmd).map_err(|e| format!("Couldn't start DeepSeek Harness: {e}"))?;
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
                    push(&inst.log, format!("(LLM Panel) signing in failed, trying again: {e}"));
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
            env: vec![],
            ready_within: Duration::from_secs(1),
        };
        let e = Instance::start(&cfg, &Default::default()).err().unwrap();
        assert!(e.contains("isn't installed"), "{e}");
    }
}
