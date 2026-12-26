//! Starting/stopping llama-server (or using a remote OpenAI-compatible profile)
//! and watching its state on a background thread (polled every 1.5 s, less often while the window isn't in use: `Seen`).
use crate::glimmer::{self, Preset};
use crate::platform::{self, Sig};
use crate::repaint::Repaint;
use crate::store::{ModelProfile, models_dir, root};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const PORT: u16 = 8080;
pub const MODEL_FILE: &str = "Qwen4-35B-A3B-Unbound-NVFP4.basalt";
pub const MODEL_NAME: &str = "Qwen4 35B Unbound";
/// Size of the complete `MODEL_FILE` download when this was written; setup prefers the size the
/// server reports at download time (see [`bundled_model_complete`]).
pub const MODEL_FILE_BYTES: u64 = 34_384_265_959;
pub const CTX_CHOICES: [(u64, &str, &str); 5] = [
    (32768, "32K", "low VRAM"),
    (65536, "64K", "12 GB GPUs"),
    (131072, "128K", "fast · DFlash2"),
    (196608, "192K", "long context"),
    (262144, "256K", "max context"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Status {
    Stopped,
    Loading,
    Ready,
    Stopping,
    Crashed,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Stopped => "Stopped",
            Status::Loading => "Loading…",
            Status::Ready => "Ready",
            Status::Stopping => "Stopping…",
            Status::Crashed => "Crashed",
        }
    }
    pub fn running(self) -> bool {
        matches!(self, Status::Loading | Status::Ready | Status::Stopping)
    }
}

#[derive(Clone, Debug)]
pub struct Info {
    pub status: Status,
    pub n_ctx: u64,
    /// The context the local server that runs now really has: what it said, or what it was started
    /// with. `None`: not known (yet). Counts only while it runs ([`Status::running`]).
    pub run_ctx: Option<u64>,
    pub vram: Option<(u64, u64)>, // MiB used, total
    /// This machine's RAM, MiB in use and installed (shown beside the VRAM).
    pub ram: Option<(u64, u64)>,
    pub mtp: bool,
    /// What it's waiting for while it loads, or why it didn't start ("": nothing to add).
    pub note: String,
    /// Glimmer: how it runs (`glimmer::Preset`'s name; "" while it doesn't).
    pub preset: &'static str,
}

/// A start that isn't there yet: what it waits for is in `Info::note`. Its number tells the thread
/// that waits whether it's still wanted.
type Wait = Option<u64>;

pub struct Server {
    pub info: Arc<Mutex<Info>>,
    profile: Arc<Mutex<ModelProfile>>,
    child: Arc<Mutex<Option<std::process::Child>>>,
    stopping: Arc<Mutex<Option<Instant>>>,
    /// Cleared when `n_ctx`/`mtp` must be re-read from the running server (profile changed).
    ctx_known: Arc<AtomicBool>,
    /// The Glimmer that has been ready (its pid, 0: none): it stays loaded until it ends, and can't
    /// answer while it reads a long prompt.
    was_up: Arc<AtomicI32>,
    /// Bumped (under the `info` lock) by `start`/`stop`/`set_profile`, so a poll that began before
    /// one of them doesn't overwrite the status it set with one computed from an older snapshot.
    epoch: Arc<AtomicU64>,
    /// See [`Server::started_by_panel`]; refreshed by every poll.
    by_panel: Arc<AtomicBool>,
    /// Descendants (pid, start time) of the server being stopped, remembered while it was alive so
    /// that an engine process it leaves behind (Basalt's runs in its own process group) can still be
    /// stopped after the server itself has exited or been killed.
    stop_kids: Arc<Mutex<Vec<(i32, u64)>>>,
    /// See [`Server::own_only`].
    own_only: Arc<AtomicBool>,
    /// The start under way before its process is there. A start and a stop hold the lock, so there's
    /// never a second start beside one, nor one after its stop.
    waiting: Arc<Mutex<Wait>>,
    /// Glimmer: the preset picked, the one it was started with and the free memory then (MiB).
    tried: Arc<Mutex<Option<(Preset, Preset, Option<u64>)>>>,
    /// What the user should hear of a start (`take_said`).
    said: Arc<Mutex<Vec<String>>>,
}

/// How much of the app the user can see: how often the model server and the card are looked at. One
/// for the whole program, as it has one window; the daemon never changes it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Seen {
    /// Minimised, or no part of it on the screen: only the server's state is looked at, which the
    /// idle unload and a reply on its way need, not the memory the model card shows.
    Hidden,
    /// On the screen, but another window has the keyboard.
    Shown,
    /// In use.
    InUse,
}

/// What the user sees, and a count that ends every poller's rest when it changes.
static SEEN: (Mutex<(Seen, u64)>, Condvar) = (Mutex::new((Seen::InUse, 0)), Condvar::new());

/// What the user can see changed. When the window comes back, everything is looked at at once.
pub fn set_seen(seen: Seen) {
    let mut s = SEEN.0.lock().unwrap();
    if seen > s.0 {
        s.1 += 1;
        SEEN.1.notify_all();
    }
    s.0 = seen;
}

/// Looks again now: a server was started or stopped, or another profile is in use.
fn look_now() {
    SEEN.0.lock().unwrap().1 += 1;
    SEEN.1.notify_all();
}

/// How long a poller rests. A server on its way up or down is watched as closely as ever.
fn rest(seen: Seen, status: Status) -> Duration {
    match (seen, status) {
        (_, Status::Loading | Status::Stopping) | (Seen::InUse, _) => Duration::from_millis(1500),
        (Seen::Shown, _) => Duration::from_secs(5),
        (Seen::Hidden, _) => Duration::from_secs(10),
    }
}

/// `Server::start` while one is under way.
pub const ALREADY_STARTING: &str = "the model is already starting";

/// How long a stop waits before escalating to SIGKILL.
const KILL_AFTER: Duration = Duration::from_secs(10);

pub fn log_file() -> PathBuf {
    root().join("server.log")
}

/// How the engine ended, as the log's last line (Windows): one that Windows itself couldn't start, for a
/// missing DLL say, wrote nothing there.
fn note_end(code: i32) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_file()) {
        let _ = writeln!(f, "LocalLM: {}", end_in_words(code));
    }
}

fn end_in_words(code: i32) -> String {
    let why = match code as u32 {
        0xC000_0135 => " A DLL it needs isn't on this computer (often Microsoft's Visual C++ runtime).",
        0xC000_007B => " One of its DLLs is damaged or made for another kind of processor.",
        0xC000_0139 => " One of its DLLs is of another version than it needs.",
        0xC000_0005 => " It crashed (an access violation).",
        0xC000_001D => " It uses instructions this processor doesn't have.",
        0xC000_0409 => " It stopped itself after an error.",
        _ => "",
    };
    let code = if (code as u32) >= 0x8000_0000 { format!("0x{:08X}", code as u32) } else { code.to_string() };
    format!("the engine ended with code {code}.{why}")
}

/// Records which model server LocalLM launched: one line `"<pid> <start time>\n"`, the start time
/// being field 22 of `/proc/<pid>/stat` (clock ticks after boot), so a reused pid doesn't match.
fn launch_record() -> PathBuf {
    root().join(".llm-panel-server.pid")
}

use platform::proc::{descendants, descends_from, same_process};

/// The server process `pid` found now was launched by LocalLM (it is, or descends from, the
/// process recorded in [`launch_record`]).
fn launched_by_panel(pid: i32) -> bool {
    let Ok(s) = std::fs::read_to_string(launch_record()) else { return false };
    let mut it = s.split_whitespace().map(|x| x.parse::<u64>().ok());
    let (Some(Some(rp)), Some(Some(rst))) = (it.next(), it.next()) else { return false };
    let rp = rp as i32;
    same_process(rp, rst) && descends_from(pid, rp)
}

/// The process `pid` is the one LocalLM launched, in a process group of its own.
fn leads_group(pid: i32) -> bool {
    launched_by_panel(pid) && std::fs::read_to_string(launch_record()).is_ok_and(|s| s.split_whitespace().next() == Some(&pid.to_string()))
}

/// Written into `basalt/` by setup once the engine is extracted and its Python env is synced.
pub const BASALT_MARKER: &str = ".llm-panel-installed";

/// The Basalt launcher and its Python environment exist. Setup additionally requires
/// [`BASALT_MARKER`] before it skips (re)installing; this check stays lenient so installs made
/// before the marker existed aren't sent back through setup.
pub fn has_basalt() -> bool {
    let b = root().join("basalt");
    b.join("bin").join(format!("basalt{}", std::env::consts::EXE_SUFFIX)).is_file() && platform::sys::venv_python(&b.join(".venv")).exists()
}

/// Written by setup next to the bundled model when its verified download has a size other than
/// [`MODEL_FILE_BYTES`] (the upstream file changed): `<MODEL_FILE>.size`, the byte count as text.
pub fn model_size_record() -> PathBuf {
    root().join("models").join(format!("{MODEL_FILE}.size"))
}

/// The bundled model at `p` is complete: [`MODEL_FILE_BYTES`] long, or as long as the size setup
/// recorded for its last verified download.
pub fn bundled_model_complete(p: &std::path::Path) -> bool {
    let Ok(len) = p.metadata().map(|m| m.len()) else { return false };
    len == MODEL_FILE_BYTES
        || std::fs::read_to_string(model_size_record()).ok().and_then(|s| s.trim().parse::<u64>().ok()) == Some(len)
}

/// `.basalt` models in `~/local-llm/models/`. The bundled model is only listed once it is fully
/// downloaded (older versions downloaded it in place, so a partial file can sit under its name).
pub fn discover_basalts() -> Vec<String> {
    let dir = root().join("models");
    let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_file() {
            if let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) {
                if name == MODEL_FILE && !bundled_model_complete(&p) {
                    continue;
                }
                if name.to_lowercase().ends_with(".basalt") {
                    out.push(name);
                }
            }
        }
    }
    out.sort();
    out
}

pub fn detect_gpu_full() -> Option<(String, u64, String)> {
    let out = platform::command("nvidia-smi")
        .args(["--query-gpu=name,memory.total,compute_cap", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let mut parts = s.lines().next()?.split(',');
    let name = parts.next()?.trim().to_string();
    let mib = parts.next()?.trim().parse::<u64>().ok()?;
    let cap = parts.next().map(|c| c.trim().to_string()).unwrap_or_default();
    Some((name, mib, cap))
}

/// Scan `~/local-llm/models/gguf/` (and 1-level subdirs) for `.gguf` model files (excluding `mmproj*` and non-first split shards).
pub fn discover_ggufs() -> Vec<String> {
    let base = models_dir();
    let mut out = Vec::new();
    let mut scan = |dir: &std::path::Path, prefix: &str| {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let low = name.to_lowercase();
            if !low.ends_with(".gguf") || low.contains("mmproj") {
                continue;
            }
            if low.contains("-of-") && !low.contains("-00001-of-") {
                continue;
            }
            out.push(if prefix.is_empty() { name } else { format!("{prefix}/{name}") });
        }
    };
    scan(&base, "");
    for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(sub) = p.file_name().map(|n| n.to_string_lossy().into_owned()) {
                scan(&p, &sub);
            }
        }
    }
    out.sort();
    out
}

/// The bundled model's server: `start-server.sh` on Linux. On Windows, Basalt itself with the
/// settings setup wrote to `basalt_config.json` (the command line wins over the file), so no
/// cmd.exe sits between LocalLM and the server, and a Ctrl+C on its console stops it cleanly.
fn basalt_command(ctx: u64, port: u16) -> std::process::Command {
    if platform::WINDOWS {
        let b = root().join("basalt");
        let mut c = platform::command(b.join("bin").join("basalt.exe"));
        c.arg("serve")
            .arg("--config")
            .arg(b.join("basalt_config.json"))
            .args(["--max-context", &ctx.to_string(), "--port", &port.to_string()])
            .current_dir(&b);
        c
    } else {
        let mut c = platform::command(root().join("start-server.sh"));
        c.env("CTX", ctx.to_string()).env("PORT", port.to_string());
        c
    }
}

/// The engine that serves a profile, as the status bar and About name it: "Basalt" (the bundled
/// server, with its release version when its `BUILD.json` gives one), "llama.cpp", or "remote" for
/// an endpoint elsewhere, whose engine isn't known.
pub fn engine_name(p: &ModelProfile) -> String {
    if p.is_remote {
        return "remote".into();
    }
    if p.is_glimmer() {
        return "Glimmer EXL3".into();
    }
    if !p.use_script {
        return "llama.cpp".into();
    }
    let b = root().join("basalt");
    [b.join("bin").join("BUILD.json"), b.join("BUILD.json")]
        .iter()
        .find_map(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["version"].as_str().map(|v| v.trim().to_string()))
        .filter(|v| !v.is_empty())
        .map_or_else(|| "Basalt".into(), |v| format!("Basalt {v}"))
}

/// llama.cpp's server, by the program's name (`llama-server.exe` on Windows, in any case).
fn is_llama_server(program: &[u8]) -> bool {
    if program.ends_with(b"llama-server") {
        return true;
    }
    let p = program.to_ascii_lowercase();
    p.ends_with(b"llama-server.exe") || platform::WINDOWS && p.ends_with(b"llama-server")
}

/// Any model server — `llama-server`, or Basalt's `python -m serve.server` — whose command line holds
/// `model_file` or names `port`, whoever started it: setup changes the engine only while there's
/// none. A profile's own server is [`profile_server_pid`].
pub fn find_pid(port: u16, model_file: &str) -> Option<i32> {
    find_pid_where(port, model_file, |_, _| true)
}

/// The first of them that `ours` takes, by its pid and command line.
pub fn find_pid_where(port: u16, model_file: &str, ours: impl Fn(i32, &[&[u8]]) -> bool) -> Option<i32> {
    let port_str = port.to_string();
    let model_bytes = model_file.as_bytes();
    for pid in platform::proc::pids() {
        let Some(cmd) = platform::proc::cmdline(pid) else { continue };
        let parts: Vec<&[u8]> = cmd.split(|&b| b == 0).collect();
        let is_llama = parts.first().is_some_and(|a| is_llama_server(a));
        let is_basalt_server = parts.windows(2).any(|w| w[0] == b"-m" && w[1] == b"serve.server");
        if !is_llama && !is_basalt_server {
            continue;
        }
        let matches_model = !model_bytes.is_empty() && cmd.windows(model_bytes.len()).any(|w| w == model_bytes);
        let matches_port = parts.windows(2).any(|w| w[0] == b"--port" && w[1] == port_str.as_bytes());
        if (matches_model || matches_port) && ours(pid, &parts) {
            return Some(pid);
        }
    }
    None
}

/// The model server of a local profile: the one on its `port`, which Stop signals and the status
/// is read from. A server whose command line names another port isn't it, even when it runs the same
/// model file (another LocalLM's, or one started by hand); one that names no port is known by its
/// model file.
fn profile_server_pid(port: u16, model_file: &str) -> Option<i32> {
    let port = port.to_string();
    platform::proc::pids().into_iter().find(|&pid| {
        platform::proc::cmdline(pid).is_some_and(|cmd| {
            let argv: Vec<&[u8]> = cmd.split(|&b| b == 0).collect();
            is_profile_server(&argv, &port, model_file.as_bytes())
        })
    })
}

/// The server of this profile, whichever engine it has, whoever started it.
pub fn server_pid(p: &ModelProfile) -> Option<i32> {
    if p.is_remote {
        None
    } else if p.is_glimmer() {
        platform::proc::pids().into_iter().find(|&pid| glimmer_args(pid, |a| glimmer::is_server(a, p.port)) == Some(true))
    } else {
        profile_server_pid(p.port, &p.model)
    }
}

/// What `f` makes of the command line of the process `pid`.
fn glimmer_args<T>(pid: i32, f: impl FnOnce(&[&[u8]]) -> T) -> Option<T> {
    let cmd = platform::proc::cmdline(pid)?;
    Some(f(&cmd.split(|&b| b == 0).collect::<Vec<_>>()))
}

/// The context a running server's command line asks for, where that is what it gets: Basalt's and
/// Glimmer's. (llama.cpp may give each request less: it's asked when it's up.)
fn asked_ctx(argv: &[&[u8]], p: &ModelProfile) -> Option<u64> {
    let flags: &[&[u8]] = if p.is_glimmer() { &[b"--ctx", b"--ctx-size"] } else if p.use_script { &[b"--max-context"] } else { &[] };
    flags.iter().find_map(|f| glimmer::number(argv, f)).filter(|n| *n > 0)
}

/// [`profile_server_pid`]'s test of one command line.
fn is_profile_server(argv: &[&[u8]], port: &str, model_file: &[u8]) -> bool {
    let is_llama = argv.first().is_some_and(|a| is_llama_server(a));
    let is_basalt_server = argv.windows(2).any(|w| w[0] == b"-m" && w[1] == b"serve.server");
    if !is_llama && !is_basalt_server {
        return false;
    }
    let named_port = argv.windows(2).find(|w| w[0] == b"--port").map(|w| w[1]).or_else(|| argv.iter().find_map(|a| a.strip_prefix(b"--port=")));
    match named_port {
        Some(p) => p == port.as_bytes(),
        None => !model_file.is_empty() && argv.iter().any(|a| names_file(a, model_file)),
    }
}

/// `arg` is `file`, or a path (or `--flag=path`) whose last part is `file`: `model.gguf` is not
/// `other-model.gguf`.
fn names_file(arg: &[u8], file: &[u8]) -> bool {
    arg == file || (arg.len() > file.len() && arg.ends_with(file) && matches!(arg[arg.len() - file.len() - 1], b'/' | b'\\' | b'='))
}

fn http_get(port: u16, path: &str) -> Option<(u16, String)> {
    http_get_with(port, path, None)
}

pub(crate) fn http_get_with(port: u16, path: &str, key: Option<&str>) -> Option<(u16, String)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(1200)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut req = agent.get(&format!("http://127.0.0.1:{port}{path}"));
    if let Some(k) = key {
        req = req.header("Authorization", &format!("Bearer {k}"));
    }
    let mut r = req.call().ok()?;
    let code = r.status().as_u16();
    let body = r.body_mut().read_to_string().unwrap_or_default();
    Some((code, body))
}

/// What a model server says of the requests it gets, whoever sends them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// A request is running or waits.
    pub busy: bool,
    /// How long ago the last one ended, when the server says that (Basalt).
    pub ended: Option<Duration>,
    /// Changes with each request, for a server that doesn't (llama.cpp).
    pub mark: u64,
}

/// [`usage`] of this profile's server, as its engine tells it.
pub fn usage_of(p: &ModelProfile) -> Option<Usage> {
    if p.is_glimmer() { Some(glimmer::usage(p.port)) } else { usage(p.port) }
}

/// Asks the server on `port` who uses it: Basalt's `/metrics`, llama.cpp's `/slots`. `None` when it
/// doesn't say. Takes up to a few seconds: not for the core's own thread.
pub fn usage(port: u16) -> Option<Usage> {
    let json = |path: &str| http_get(port, path).filter(|(c, _)| *c == 200).and_then(|(_, b)| serde_json::from_str::<serde_json::Value>(&b).ok());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    json("/metrics").and_then(|v| basalt_usage(&v, now)).or_else(|| json("/slots").and_then(|v| llama_usage(&v)))
}

fn basalt_usage(v: &serde_json::Value, now: f64) -> Option<Usage> {
    let state = v["live"]["state"].as_str()?;
    let busy = matches!(state, "reading" | "generating") || v["live"]["queued"].as_u64().unwrap_or(0) > 0;
    let end = v["requests"].as_array()?.iter().filter_map(|r| Some(r["time"].as_f64()? + r["duration_s"].as_f64().unwrap_or(0.0))).fold(0.0, f64::max);
    Some(Usage { busy, ended: (end > 0.0).then(|| Duration::from_secs_f64((now - end).clamp(0.0, 1e9))), mark: 0 })
}

fn llama_usage(v: &serde_json::Value) -> Option<Usage> {
    let slots = v.as_array().filter(|s| s.iter().all(|s| s["is_processing"].is_boolean()))?;
    let mark = slots.iter().fold(0u64, |m, s| m.wrapping_mul(31).wrapping_add(s["id_task"].as_i64().unwrap_or(-1) as u64));
    Some(Usage { busy: slots.iter().any(|s| s["is_processing"] == true), ended: None, mark })
}

fn vram() -> Option<(u64, u64)> {
    let out = platform::command("nvidia-smi")
        .args(["--query-gpu=memory.used,memory.total", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let mut it = s.lines().next()?.split(',').map(|x| x.trim().parse::<u64>().ok());
    Some((it.next()??, it.next()??))
}

/// The card's free memory, MiB.
fn vram_free() -> Option<u64> {
    let out = platform::command("nvidia-smi").args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().next()?.trim().parse().ok()
}

/// The card's free memory once it has stopped growing: a model that just ended gives its own back
/// over a moment. Takes 0.4 s at least, 10 s at most.
pub fn settled_vram() -> Option<u64> {
    let mut last = vram_free()?;
    for _ in 0..25 {
        std::thread::sleep(Duration::from_millis(400));
        let now = vram_free()?;
        if now <= last + 32 {
            return Some(now);
        }
        last = now;
    }
    Some(last)
}

/// Longest wait for a port to be free again: the kernel keeps an ended server's connections for a
/// minute, and Glimmer can't listen meanwhile.
const PORT_WAIT: Duration = Duration::from_secs(75);

enum Port {
    Free,
    /// Nothing listens, but it can't be had yet.
    Lingers,
    Taken,
}

fn port_state(port: u16) -> Port {
    if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
        Port::Free
    } else if std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500)).is_ok() {
        Port::Taken
    } else {
        Port::Lingers
    }
}

impl Server {
    pub fn new(ctx: Repaint, profile: ModelProfile, n_ctx: u64) -> Self {
        let is_remote = profile.is_remote;
        let init_ctx = if is_remote { profile.far_context() } else { n_ctx };
        let s = Server {
            info: Arc::new(Mutex::new(Info {
                status: if is_remote { Status::Ready } else { Status::Stopped },
                n_ctx: init_ctx,
                run_ctx: None,
                vram: None,
                ram: None,
                mtp: !is_remote,
                note: String::new(),
                preset: "",
            })),
            profile: Arc::new(Mutex::new(profile)),
            child: Arc::new(Mutex::new(None)),
            stopping: Arc::new(Mutex::new(None)),
            ctx_known: Arc::new(AtomicBool::new(false)),
            was_up: Arc::default(),
            epoch: Arc::new(AtomicU64::new(0)),
            by_panel: Arc::new(AtomicBool::new(false)),
            stop_kids: Arc::new(Mutex::new(Vec::new())),
            own_only: Arc::new(AtomicBool::new(false)),
            waiting: Arc::default(),
            tried: Arc::default(),
            said: Arc::default(),
        };
        if !is_remote {
            let p = s.profile.lock().unwrap().clone();
            let ours = server_pid(&p).is_some_and(launched_by_panel);
            s.by_panel.store(ours, Ordering::Relaxed);
        }
        let poller = s.share();
        std::thread::spawn(move || {
            // (until nobody has the server any more)
            while Arc::strong_count(&poller.info) > 1 {
                let (seen, count) = *SEEN.0.lock().unwrap();
                poller.poll(&ctx, seen);
                let status = poller.info.lock().unwrap().status;
                let s = SEEN.0.lock().unwrap();
                let _ = SEEN.1.wait_timeout_while(s, rest(seen, status), |s| s.1 == count);
            }
        });
        s
    }

    /// Another handle on the same shared state (for the poll thread).
    fn share(&self) -> Server {
        Server {
            info: self.info.clone(),
            profile: self.profile.clone(),
            child: self.child.clone(),
            stopping: self.stopping.clone(),
            ctx_known: self.ctx_known.clone(),
            was_up: self.was_up.clone(),
            epoch: self.epoch.clone(),
            by_panel: self.by_panel.clone(),
            stop_kids: self.stop_kids.clone(),
            own_only: self.own_only.clone(),
            waiting: self.waiting.clone(),
            tried: self.tried.clone(),
            said: self.said.clone(),
        }
    }

    /// Under test: Stop, and the kill that follows a stop that takes too long, act only on the
    /// process `start` launched, by its pid; never on a server found by its port or model file.
    pub fn own_only(&self) {
        self.own_only.store(true, Ordering::Relaxed);
    }

    /// Whether a stop may signal the server `pid`: always, except under [`Server::own_only`], where
    /// only the process `start` launched (still running) may be.
    fn may_signal(&self, pid: i32) -> bool {
        // (on Windows the engine's launcher starts the server as a process under it)
        !self.own_only.load(Ordering::Relaxed) || self.child_alive().is_some_and(|c| c as i32 == pid || platform::WINDOWS && descends_from(pid, c as i32))
    }

    /// True when the model server that is currently running (or loading) was launched by LocalLM
    /// (this process or an earlier run of the GUI/daemon), false if it was started some other way.
    /// Survives a restart of the panel: start() records the launched server's pid in a file under
    /// store::root(), and this compares it with the server process found now.
    pub fn started_by_panel(&self) -> bool {
        !self.profile.lock().unwrap().is_remote && self.by_panel.load(Ordering::Relaxed)
    }

    pub fn set_profile(&self, p: ModelProfile) {
        let is_remote = p.is_remote;
        let def_ctx = p.far_context();
        let use_script = p.use_script;
        let own_ctx = p.is_glimmer().then(|| p.preset().ctx());
        let was_remote = std::mem::replace(&mut *self.profile.lock().unwrap(), p).is_remote;
        let mut i = self.info.lock().unwrap();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        // a local server's real n_ctx / mtp is re-read on the next poll that finds it Ready
        // (cleared under the `info` lock after the bump, so an older poll can't set it back)
        self.ctx_known.store(false, Ordering::Relaxed);
        if is_remote {
            i.status = Status::Ready;
            i.n_ctx = def_ctx;
            i.mtp = false;
        } else {
            i.mtp = use_script;
            if let Some(n) = own_ctx.filter(|_| !i.status.running()) {
                i.n_ctx = n;
            }
            if was_remote {
                // "Ready" was the remote endpoint's; the next poll (≤ 1.5 s) finds any local server
                i.status = Status::Stopped;
                self.by_panel.store(false, Ordering::Relaxed);
            }
        }
        drop(i);
        look_now();
    }

    /// Whether the process launched by `start()` is still running (it may not be visible as a
    /// server yet: `start-server.sh` → `basalt` → `python -m serve.server`).
    fn child_alive(&self) -> Option<u32> {
        let mut g = self.child.lock().unwrap();
        match g.as_mut().map(|c| c.try_wait()) {
            Some(Ok(None)) => g.as_ref().map(|c| c.id()),
            _ => None,
        }
    }

    pub fn info(&self) -> Info {
        self.info.lock().unwrap().clone()
    }

    /// What the user should hear about a start, once.
    pub fn take_said(&self) -> Vec<String> {
        std::mem::take(&mut *self.said.lock().unwrap())
    }

    /// The profile this server runs.
    pub fn profile(&self) -> ModelProfile {
        self.profile.lock().unwrap().clone()
    }

    /// Shown as loading (`note`: what for) while the model before it stops; [`Server::start_held`]
    /// goes on with it, and Stop takes it back.
    pub fn hold(&self, note: &str) {
        let mut w = self.waiting.lock().unwrap();
        self.wait_on(&mut w, note);
    }

    /// The start that was held, or an error when it was taken back meanwhile.
    pub fn start_held(&self, ctx_size: u64) -> Result<(), String> {
        if self.waiting.lock().unwrap().take().is_none() {
            return Err("the start was taken back".into());
        }
        let r = self.start(ctx_size);
        if let Err(e) = &r {
            self.settle(Status::Crashed, e);
        }
        r
    }

    /// Whether a start is held or waits for something before its process is there.
    pub fn held(&self) -> bool {
        self.waiting.lock().unwrap().is_some()
    }

    fn wait_on(&self, w: &mut Wait, note: &str) -> u64 {
        let n = self.epoch.load(Ordering::SeqCst) + 1;
        *w = Some(n);
        *self.stopping.lock().unwrap() = None;
        self.settle(Status::Loading, note);
        n
    }

    /// The status and its note, as a start, a stop or a failure sets them.
    fn settle(&self, status: Status, note: &str) {
        let mut i = self.info.lock().unwrap();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        i.status = status;
        i.note = note.into();
        drop(i);
        look_now();
    }

    /// Starts Glimmer: what's missing is said at once; the port, the card's memory and the preset
    /// are looked at on a thread, as they can take a while.
    fn start_glimmer(&self, prof: &ModelProfile, again: Option<Preset>) -> Result<(), String> {
        let lacks = glimmer::missing(&glimmer::folder());
        if !lacks.is_empty() {
            return Err(glimmer::missing_words(&lacks));
        }
        let mut w = self.waiting.lock().unwrap();
        if w.is_some() {
            return Err(ALREADY_STARTING.into());
        }
        let n = self.wait_on(&mut w, if again.is_some() { "starting again in Low memory" } else { "" });
        drop(w);
        {
            let mut i = self.info.lock().unwrap();
            i.n_ctx = prof.preset().ctx();
            i.run_ctx = Some(i.n_ctx); // (Automatic's two choices have the same)
        }
        let (me, port, pick) = (self.share(), prof.port, prof.preset());
        std::thread::spawn(move || {
            if let Err(why) = me.launch_glimmer(n, port, pick, again) {
                let mut w = me.waiting.lock().unwrap();
                if *w == Some(n) {
                    *w = None;
                    me.settle(Status::Crashed, &why);
                }
            }
        });
        Ok(())
    }

    fn launch_glimmer(&self, n: u64, port: u16, pick: Preset, again: Option<Preset>) -> Result<(), String> {
        let wanted = || *self.waiting.lock().unwrap() == Some(n);
        let t0 = Instant::now();
        loop {
            match port_state(port) {
                Port::Free => break,
                Port::Taken => return Err(format!("Port {port} is taken by another program. Stop it, or give Glimmer another port in Settings.")),
                Port::Lingers if t0.elapsed() > PORT_WAIT => return Err(format!("Port {port} isn't free yet. Try again in a minute.")),
                Port::Lingers => {
                    if !wanted() {
                        return Ok(());
                    }
                    self.info.lock().unwrap().note = "waiting for its port to be free, up to a minute".into();
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
        let free = settled_vram();
        let preset = match again {
            Some(p) => p,
            None => glimmer::choose(pick, free)?,
        };
        let log = std::fs::File::create(log_file()).map_err(|e| e.to_string())?;
        let log2 = log.try_clone().map_err(|e| e.to_string())?;
        // (held until the child is known, so a Stop now either comes first or finds it)
        let mut w = self.waiting.lock().unwrap();
        if *w != Some(n) {
            return Ok(());
        }
        let child = platform::proc::spawn_group(glimmer::command(preset, port).stdin(Stdio::null()).stdout(log).stderr(log2)).map_err(|e| format!("couldn't start Glimmer: {e}"))?;
        *self.tried.lock().unwrap() = Some((pick, preset, free));
        *w = None;
        if pick == Preset::Auto && preset == Preset::Low && again.is_none() {
            let had = free.map(|f| format!(": {:.1} GB of the card is free", f as f64 / 1024.0)).unwrap_or_default();
            self.said.lock().unwrap().push(format!("Glimmer starts in Low memory{had}. It writes slower."));
        }
        self.launched(child, preset.ctx(), preset != Preset::Low);
        self.info.lock().unwrap().run_ctx = Some(preset.ctx());
        Ok(())
    }

    /// A Glimmer this server started ended by itself: why, in words. One that ran out of memory while
    /// it loaded is started once more in Low memory, if the user left the choice to LocalLM.
    fn glimmer_ended(&self, prof: &ModelProfile, loading: bool) -> String {
        let (pick, used, free) = self.tried.lock().unwrap().take().unwrap_or_default();
        let fault = glimmer::fault(&tail_log(200));
        if !loading {
            return if fault == glimmer::Fault::NoRoom { "Glimmer ran out of memory on the graphics card. Low memory leaves it more room.".into() } else { String::new() };
        }
        match fault {
            glimmer::Fault::NoRoom if pick == Preset::Auto && used == Preset::Fast => {
                self.said.lock().unwrap().push("The card's memory was too full for Glimmer in Fast, so it starts in Low memory. It writes slower.".into());
                match self.start_glimmer(prof, Some(Preset::Low)) {
                    Ok(()) => String::new(),
                    Err(e) => e,
                }
            }
            glimmer::Fault::NoRoom => glimmer::no_room(used, free),
            glimmer::Fault::Port => format!("Port {} is taken. Try again in a minute, or give Glimmer another port in Settings.", prof.port),
            glimmer::Fault::Said(why) => why,
        }
    }

    /// Launches the local server (status becomes Loading). Refuses with `Err` while a previously
    /// launched process is still alive or a server is already running for this profile.
    pub fn start(&self, ctx_size: u64) -> Result<(), String> {
        let prof = self.profile.lock().unwrap().clone();
        if prof.is_remote {
            let mut i = self.info.lock().unwrap();
            self.epoch.fetch_add(1, Ordering::SeqCst);
            i.status = Status::Ready;
            i.n_ctx = prof.far_context();
            i.mtp = false;
            return Ok(());
        }
        if self.child_alive().is_some() {
            return Err(ALREADY_STARTING.into());
        }
        if self.held() {
            return Err(ALREADY_STARTING.into());
        }
        if server_pid(&prof).is_some() {
            return Err("the model server is already running".into());
        }
        {
            // engine processes of the last stop still exiting (they hold the VRAM)
            let mut kids = self.stop_kids.lock().unwrap();
            kids.retain(|&(p, st)| same_process(p, st));
            if !kids.is_empty() {
                return Err("the previous model is still shutting down — try again in a few seconds".into());
            }
        }
        if prof.is_glimmer() {
            return self.start_glimmer(&prof, None);
        }
        let log = std::fs::File::create(log_file()).map_err(|e| e.to_string())?;
        let log2 = log.try_clone().map_err(|e| e.to_string())?;
        let child = if prof.use_script {
            platform::proc::spawn_group(basalt_command(ctx_size, prof.port).stdin(Stdio::null()).stdout(log).stderr(log2))
                .map_err(|e| format!("couldn't start the model: {e}"))?
        } else {
            let bin_dir = root().join("llama.cpp").join("current");
            let local_bin = bin_dir.join(format!("llama-server{}", std::env::consts::EXE_SUFFIX));
            let server_bin = if local_bin.is_file() { local_bin } else { PathBuf::from("llama-server") };
            let model_path = if PathBuf::from(&prof.model).is_absolute() {
                PathBuf::from(&prof.model)
            } else {
                models_dir().join(&prof.model)
            };
            let mut cmd = platform::command(&server_bin);
            if bin_dir.is_dir() {
                let ld = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
                let new_ld = if ld.is_empty() {
                    bin_dir.to_string_lossy().into_owned()
                } else {
                    format!("{}:{ld}", bin_dir.to_string_lossy())
                };
                cmd.env("LD_LIBRARY_PATH", new_ld);
            }
            let extra: Vec<&str> = prof.extra_args.split_whitespace().collect();
            let has_arg = |flag: &str| extra.iter().any(|&a| a == flag);
            cmd.arg("-m")
                .arg(&model_path)
                .args(["-fa", "on", "-np", "1", "-c"])
                .arg(ctx_size.to_string())
                .args(["--jinja", "--host", "127.0.0.1", "--port"])
                .arg(prof.port.to_string());
            if !has_arg("-ngl") && !has_arg("--n-gpu-layers") && !has_arg("-fit") && !has_arg("--fit") {
                cmd.args(["-ngl", "99"]);
            }
            if !has_arg("-ctk") && !has_arg("--cache-type-k") {
                cmd.args(["-ctk", "q8_0"]);
            }
            if !has_arg("-ctv") && !has_arg("--cache-type-v") {
                cmd.args(["-ctv", "q4_0"]);
            }
            if !prof.mmproj.trim().is_empty() {
                let mp = if PathBuf::from(&prof.mmproj).is_absolute() {
                    PathBuf::from(&prof.mmproj)
                } else {
                    models_dir().join(&prof.mmproj)
                };
                if mp.is_file() {
                    cmd.arg("--mmproj").arg(mp).arg("--no-mmproj-offload");
                    if !has_arg("--image-min-tokens") {
                        cmd.args(["--image-min-tokens", "1024"]);
                    }
                }
            }
            for arg in extra {
                cmd.arg(arg);
            }
            platform::proc::spawn_group(cmd.stdin(Stdio::null()).stdout(log).stderr(log2)).map_err(|e| format!("couldn't start llama-server: {e}"))?
        };
        self.launched(child, ctx_size, prof.use_script);
        self.info.lock().unwrap().run_ctx = prof.sure_ctx(ctx_size);
        Ok(())
    }

    /// The process is there: it's this server's from now on.
    fn launched(&self, child: std::process::Child, ctx_size: u64, mtp: bool) {
        let pid = child.id() as i32;
        *self.child.lock().unwrap() = Some(child);
        *self.stopping.lock().unwrap() = None;
        let mut i = self.info.lock().unwrap();
        // under the `info` lock: a poll that started earlier sees the new epoch and leaves this
        // status alone; one that already finished can't delete the record written here
        self.epoch.fetch_add(1, Ordering::SeqCst);
        // the launched process keeps its pid as the server (`start-server.sh` and `basalt` exec)
        if let Some((_, st)) = platform::proc::stat(pid) {
            let _ = std::fs::write(launch_record(), format!("{pid} {st}\n"));
        }
        self.by_panel.store(true, Ordering::Relaxed);
        i.status = Status::Loading;
        i.n_ctx = ctx_size;
        i.mtp = mtp;
        i.note.clear();
        drop(i);
        look_now();
    }

    /// Asks the server to exit (SIGINT, Glimmer SIGTERM; SIGKILL after 10 s). A start that still waits
    /// for something is taken back. While a launched process is still
    /// starting up and no server is visible yet, its whole process group is signalled instead.
    pub fn stop(&self) {
        let prof = self.profile.lock().unwrap().clone();
        if prof.is_remote {
            return;
        }
        // (a start holds the lock until its child is known)
        if self.waiting.lock().unwrap().take().is_some() {
            self.settle(Status::Stopped, "");
            return;
        }
        let target = match server_pid(&prof).filter(|&pid| self.may_signal(pid)) {
            Some(pid) => Some((pid, prof.is_glimmer() && leads_group(pid))),
            // spawned with spawn_group, so its pid is the group id
            None => self.child_alive().map(|pid| (pid as i32, true)),
        };
        if let Some((pid, group)) = target {
            self.remember_kids(pid);
            let sig = if prof.is_glimmer() { Sig::Term } else { Sig::Int };
            if group {
                platform::proc::signal_group(pid, sig);
            } else {
                platform::proc::signal(pid, sig);
            }
            *self.stopping.lock().unwrap() = Some(Instant::now());
            let mut i = self.info.lock().unwrap();
            self.epoch.fetch_add(1, Ordering::SeqCst);
            i.status = Status::Stopping;
            i.note.clear();
            drop(i);
            look_now();
        }
    }

    /// Adds the current descendants of the server `pid` to the processes a stop must see gone.
    fn remember_kids(&self, pid: i32) {
        let mut kids = self.stop_kids.lock().unwrap();
        for k in descendants(pid) {
            if !kids.contains(&k) {
                kids.push(k);
            }
        }
    }

    /// SIGKILLs the server `pid` (and its process group if `group`) plus every descendant seen.
    fn kill_tree(&self, pid: i32, group: bool) {
        self.remember_kids(pid);
        // descendants first: once the server dies they are re-parented and can't be found again
        platform::proc::signal_all(&self.stop_kids.lock().unwrap(), Sig::Kill);
        if group {
            platform::proc::signal_group(pid, Sig::Kill);
        } else {
            platform::proc::signal(pid, Sig::Kill);
        }
    }

    /// The server has exited during a stop: asks any of its remembered descendants that are still
    /// running (e.g. the Basalt engine, holding the model in VRAM) to exit too — SIGTERM, then
    /// SIGKILL once the stop is older than [`KILL_AFTER`]. True while any of them remain.
    fn stop_leftovers(&self, since_stop: Instant) -> bool {
        let mut kids = self.stop_kids.lock().unwrap();
        kids.retain(|&(p, st)| same_process(p, st));
        if kids.is_empty() {
            return false;
        }
        platform::proc::signal_all(&kids, if since_stop.elapsed() > KILL_AFTER { Sig::Kill } else { Sig::Term });
        true
    }

    fn poll(&self, ctx: &Repaint, seen: Seen) {
        let epoch = self.epoch.load(Ordering::SeqCst);
        let prof = self.profile.lock().unwrap().clone();
        // (hidden, the card and the RAM aren't looked at: what was there stays until it's back)
        let (v, ram) = if seen == Seen::Hidden {
            let i = self.info.lock().unwrap();
            (i.vram, i.ram)
        } else {
            (vram(), platform::sys::ram_mib())
        };
        {
            // repainted only when the card's tenths of a GB change, not for every page the system touches
            let mut i = self.info.lock().unwrap();
            let tenths = |r: Option<(u64, u64)>| r.map(|(used, total)| (used * 10 / 1024, total * 10 / 1024));
            let changed = tenths(i.ram) != tenths(ram);
            i.ram = ram;
            drop(i);
            if changed {
                ctx.request_repaint();
            }
        }
        if prof.is_remote {
            self.poll_remote(&prof, v, epoch, ctx);
        } else {
            self.poll_local(&prof, v, epoch, ctx);
        }
    }

    fn poll_remote(&self, prof: &ModelProfile, v: Option<(u64, u64)>, epoch: u64, ctx: &Repaint) {
        let mut i = self.info.lock().unwrap();
        if self.epoch.load(Ordering::SeqCst) != epoch {
            return; // the profile changed meanwhile; the next poll uses the new one
        }
        self.by_panel.store(false, Ordering::Relaxed);
        let changed = i.status != Status::Ready || i.vram != v || i.n_ctx != prof.far_context();
        i.status = Status::Ready;
        i.n_ctx = prof.far_context();
        i.mtp = false;
        i.vram = v;
        drop(i);
        if changed {
            ctx.request_repaint();
        }
    }

    fn poll_local(&self, prof: &ModelProfile, v: Option<(u64, u64)>, epoch: u64, ctx: &Repaint) {
        if self.held() {
            // nothing is there yet: only the card is shown
            let mut i = self.info.lock().unwrap();
            let changed = i.vram != v;
            i.vram = v;
            drop(i);
            if changed {
                ctx.request_repaint();
            }
            return;
        }
        let mut crashed = false;
        let mut child_pid = None;
        let mut guard = self.child.lock().unwrap();
        match guard.as_mut().map(|c| c.try_wait()) {
            // a non-zero exit or death by signal that we didn't ask for is a crash
            Some(Ok(Some(st))) => {
                crashed = !st.success() && self.stopping.lock().unwrap().is_none();
                if crashed && platform::WINDOWS {
                    note_end(st.code().unwrap_or(-1));
                }
                *guard = None;
            }
            Some(Ok(None)) => child_pid = guard.as_ref().map(|c| c.id() as i32),
            Some(Err(_)) => *guard = None,
            None => {}
        }
        drop(guard);
        if crashed && prof.is_glimmer() {
            let loading = self.info.lock().unwrap().status == Status::Loading;
            let why = self.glimmer_ended(prof, loading);
            if !self.held() {
                self.settle(Status::Crashed, &why);
            }
            ctx.request_repaint();
            return;
        }
        let pid = server_pid(prof);
        let since_stop = *self.stopping.lock().unwrap();
        let mut glimmer_ctx = None;
        let status = match (pid, since_stop) {
            // launched but not a visible server yet (script / launcher still starting up)
            (None, Some(t)) if child_pid.is_some() => {
                if let Some(g) = child_pid.filter(|g| *g > 0) {
                    if t.elapsed() > KILL_AFTER {
                        // spawned with spawn_group, so its pid is the group id
                        self.kill_tree(g, true);
                    } else {
                        self.remember_kids(g);
                    }
                }
                Status::Stopping
            }
            (None, None) if child_pid.is_some() => Status::Loading,
            // the server is gone but processes it started are still running
            (None, Some(t)) if self.stop_leftovers(t) => Status::Stopping,
            (None, _) => {
                *self.stopping.lock().unwrap() = None;
                let prev = self.info.lock().unwrap().status;
                if crashed || prev == Status::Crashed {
                    Status::Crashed
                } else {
                    Status::Stopped
                }
            }
            (Some(pid), Some(t)) => {
                if !self.may_signal(pid) {
                    // (under test: a server this one didn't launch is never signalled)
                } else if t.elapsed() > KILL_AFTER {
                    self.kill_tree(pid, prof.is_glimmer() && leads_group(pid));
                } else {
                    self.remember_kids(pid);
                }
                Status::Stopping
            }
            (Some(pid), None) if prof.is_glimmer() => {
                let list = glimmer::key().and_then(|k| http_get_with(prof.port, "/v1/models", Some(&k)));
                match list {
                    Some((200, body)) => match glimmer::context_in(&body) {
                        Some(n) => {
                            glimmer_ctx = Some(n);
                            self.was_up.store(pid, Ordering::Relaxed);
                            Status::Ready
                        }
                        None => Status::Loading,
                    },
                    // busy, not loading: a task mustn't end over it
                    _ if self.was_up.load(Ordering::Relaxed) == pid => Status::Ready,
                    _ => Status::Loading,
                }
            }
            (Some(_), None) => match http_get(prof.port, "/health") {
                Some((200, ref body)) => {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
                        if v.get("loaded").and_then(|b| b.as_bool()) == Some(false) {
                            Status::Loading
                        } else {
                            Status::Ready
                        }
                    } else {
                        Status::Ready
                    }
                }
                _ => Status::Loading,
            },
        };
        let mut n_ctx = None;
        let mut mtp = None;
        // the server answered the reads below, so n_ctx / mtp need not be read again
        let mut answered = false;
        // what its command line says it was started with
        let args_ctx = pid.and_then(|p| glimmer_args(p, |a| asked_ctx(a, prof))).flatten();
        let runs = pid.filter(|_| prof.is_glimmer()).and_then(|p| glimmer_args(p, Preset::of_args)).flatten();
        if let Some(p) = runs {
            n_ctx = glimmer_ctx.filter(|n| *n > 0).or(args_ctx).or(Some(p.ctx()));
            mtp = Some(p != Preset::Low);
            answered = true;
        } else if status == Status::Ready && (self.info.lock().unwrap().status != Status::Ready || !self.ctx_known.load(Ordering::Relaxed)) {
            if let Some((200, body)) = http_get(prof.port, "/health") {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                    answered = true;
                    if let Some(mc) = v["max_context"].as_u64() {
                        n_ctx = Some(mc);
                    }
                    if v["service"].as_str() == Some("basalt") {
                        mtp = Some(true);
                    }
                }
            }
            if n_ctx.is_none() {
                answered = false;
                if let Some((200, body)) = http_get(prof.port, "/props") {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                        answered = true;
                        n_ctx = v["default_generation_settings"]["n_ctx"].as_u64();
                    }
                }
            }
            if mtp.is_none() {
                if let Some(pid) = pid {
                    if let Some(cmd) = platform::proc::cmdline(pid) {
                        mtp = Some(cmd.windows(9).any(|w| w == b"draft-mtp"));
                    }
                }
            }
        }
        let ours = child_pid.is_some() || pid.is_some_and(launched_by_panel);
        let mut i = self.info.lock().unwrap();
        let mut changed = i.vram != v;
        i.vram = v;
        // start()/stop()/set_profile() ran since this poll began: their status stands (it is
        // newer than the snapshot above); the next poll re-reads everything
        if self.epoch.load(Ordering::SeqCst) == epoch {
            changed |= i.status != status;
            // (of this run, not of one before it, which may have been another model's)
            let known = i.run_ctx.filter(|_| i.status.running());
            i.status = status;
            i.preset = runs.map_or("", Preset::name);
            if status != Status::Crashed {
                i.note.clear();
            }
            if let Some(n) = n_ctx {
                i.n_ctx = n;
            }
            // (one that LocalLM didn't start, or that it started before it was opened again)
            i.run_ctx = match status {
                Status::Stopped | Status::Crashed => None,
                _ => n_ctx.filter(|n| *n > 0).or(known).or(args_ctx),
            };
            if let Some(m) = mtp {
                i.mtp = m;
            }
            if answered {
                self.ctx_known.store(true, Ordering::Relaxed);
            }
            self.by_panel.store(ours, Ordering::Relaxed);
            if matches!(status, Status::Stopped | Status::Crashed) {
                let _ = std::fs::remove_file(launch_record());
            }
        }
        drop(i);
        if changed {
            ctx.request_repaint();
        }
    }
}

pub fn tail_log(max_lines: usize) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(log_file()) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(40_000);
    let _ = f.seek(SeekFrom::Start(start));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    let mut s = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        if let Some(nl) = s.find('\n') {
            s = s[nl + 1..].to_string();
        }
    }
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(max_lines)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engines_end_is_told_in_words() {
        assert_eq!(end_in_words(1), "the engine ended with code 1.");
        assert_eq!(end_in_words(0xC000_0135_u32 as i32), "the engine ended with code 0xC0000135. A DLL it needs isn't on this computer (often Microsoft's Visual C++ runtime).");
    }

    /// Out of sight the server's state is looked at every 10 s, one that starts or stops as closely
    /// as ever, and coming back ends the rest at once.
    /// With a proxy set, the model server on this computer is asked directly and others through the
    /// proxy (in a child process, whose environment has one).
    #[test]
    fn this_computer_is_asked_without_the_proxy() {
        use std::io::{Read, Write};
        const ROLE: &str = "LLM_PANEL_TEST_PROXY_CHILD";
        if let Ok(port) = std::env::var(ROLE) {
            platform::direct::init();
            assert_eq!(http_get(port.parse().unwrap(), "/health"), Some((200, "direct".into())));
            for host in ["localhost", "LOCALHOST"] {
                let mut r = ureq::get(format!("http://{host}:{port}/")).call().unwrap();
                assert_eq!(r.body_mut().read_to_string().unwrap(), "direct");
            }
            // (a name that isn't there: only the proxy can answer for it)
            let mut r = ureq::get("http://model.invalid/").call().unwrap();
            assert_eq!(r.body_mut().read_to_string().unwrap(), "proxy");
            return;
        }
        let answers = |words: &'static str| {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for mut s in l.incoming().flatten() {
                    let mut b = [0; 2048];
                    // (a proxy is asked for a tunnel first)
                    while let Ok(n @ 1..) = s.read(&mut b) {
                        let tunnel = b[..n].starts_with(b"CONNECT");
                        let body = if tunnel { "" } else { words };
                        let length = if tunnel { String::new() } else { format!("Content-Length: {}\r\n", body.len()) };
                        let _ = write!(s, "HTTP/1.1 200 OK\r\n{length}\r\n{body}");
                    }
                }
            });
            port
        };
        let (here, proxy) = (answers("direct"), format!("http://127.0.0.1:{}", answers("proxy")));
        let mut child = platform::command(std::env::current_exe().unwrap());
        child.args(["--exact", "server::tests::this_computer_is_asked_without_the_proxy", "--nocapture"]);
        for k in ["ALL_PROXY", "all_proxy", "https_proxy", "http_proxy", "NO_PROXY", "no_proxy"] {
            child.env_remove(k);
        }
        let out = child.env("HTTP_PROXY", &proxy).env("HTTPS_PROXY", &proxy).env(ROLE, here.to_string()).output().unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn a_hidden_window_looks_less_often() {
        let ms = |seen, status| rest(seen, status).as_millis();
        for up in [Status::Stopped, Status::Ready, Status::Crashed] {
            assert_eq!((ms(Seen::InUse, up), ms(Seen::Shown, up), ms(Seen::Hidden, up)), (1500, 5000, 10000));
        }
        for moving in [Status::Loading, Status::Stopping] {
            assert_eq!((ms(Seen::Shown, moving), ms(Seen::Hidden, moving)), (1500, 1500));
        }
    }

    /// The two servers' own words on who uses them.
    #[test]
    fn a_servers_requests_are_read_from_what_it_tells() {
        let u = |state: &str, queued: u32| basalt_usage(&serde_json::json!({"live": {"state": state, "queued": queued}, "requests": [{"time": 900.0, "duration_s": 40.0}, {"time": 100.5, "duration_s": 3.0}]}), 1000.0).unwrap();
        assert_eq!(u("idle", 0), Usage { busy: false, ended: Some(Duration::from_secs(60)), mark: 0 });
        assert!(u("reading", 0).busy && u("generating", 0).busy && u("idle", 1).busy);
        let l = |on: bool, task: i64| llama_usage(&serde_json::json!([{"id": 0, "is_processing": on, "id_task": task}])).unwrap();
        assert!(l(true, 3).busy && !l(false, 3).busy);
        assert!(l(false, 3).mark == l(false, 3).mark && l(false, 3).mark != l(false, 9).mark);
        // what isn't theirs says nothing
        assert_eq!((basalt_usage(&serde_json::json!({"a": 1}), 1.0), llama_usage(&serde_json::json!({"error": "x"}))), (None, None));
        assert_eq!(llama_usage(&serde_json::json!([{"x": 1}])), None);
    }

    fn argv(args: &[&'static str]) -> Vec<&'static [u8]> {
        args.iter().map(|a| a.as_bytes()).collect()
    }

    /// A profile's server is the one on its port. One on another port that runs the same model file
    /// isn't (Stop on the profile used to stop it); one that names no port is known by its model
    /// file, as a whole file name.
    #[test]
    fn a_profiles_server_is_the_one_on_its_port() {
        let model = MODEL_FILE.as_bytes();
        let basalt = argv(&["/b/.venv/bin/python", "-m", "serve.server", "--model", "/m/Qwen4-35B-A3B-Unbound-NVFP4.basalt", "--port", "8080"]);
        assert!(is_profile_server(&basalt, "8080", model));
        assert!(!is_profile_server(&basalt, "18463", model), "same model file, another port");
        assert!(is_profile_server(&basalt, "8080", b"other.basalt"), "the port decides");
        // Windows' Basalt names its model in the config file
        let windows = argv(&["C:\\b\\.venv\\Scripts\\python.exe", "-m", "serve.server", "--config", "C:\\b\\basalt_config.json", "--port=8081"]);
        assert!(is_profile_server(&windows, "8081", model));
        assert!(!is_profile_server(&windows, "8080", model));
        let llama = argv(&["/usr/bin/llama-server", "-m", "/m/gguf/qwen-8b.gguf", "-c", "4096"]);
        assert!(is_profile_server(&llama, "8080", b"qwen-8b.gguf"));
        assert!(!is_profile_server(&llama, "8080", b"8b.gguf"), "only the end of its file name");
        assert!(!is_profile_server(&llama, "8080", b""));
        let llama = argv(&["C:\\Users\\Zoë\\local-llm\\bin\\llama-server.exe", "-m", "C:\\m\\qwen-8b.gguf", "--port", "8081"]);
        assert!(is_profile_server(&llama, "8081", b"qwen-8b.gguf"), "Windows' name for it");
        assert!(!is_profile_server(&llama, "8080", b"qwen-8b.gguf"));
        assert!(is_profile_server(&argv(&["LLAMA-SERVER.EXE", "--port", "8081"]), "8081", b""));
        assert!(!is_profile_server(&argv(&["C:\\x\\llama-server.exe.txt", "--port", "8081"]), "8081", b""));
        assert!(!is_profile_server(&argv(&["vim", "--port", "8080", "qwen-8b.gguf"]), "8080", b"qwen-8b.gguf"));
    }

    /// A stand-in with a Basalt server's command line: `sh` blocked on `read`, stopped when dropped.
    struct StandIn(std::process::Child);

    impl StandIn {
        fn start(args: &[&str]) -> StandIn {
            let child = platform::command("sh")
                .args(["-c", "read _", "-m", "serve.server"])
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            StandIn(child)
        }
        fn pid(&self) -> i32 {
            self.0.id() as i32
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The same through the process list, with model names and port numbers of this test run's
    /// own (the stand-ins listen on nothing): no real server, and no other test run, can match them.
    #[test]
    fn a_server_on_another_port_isnt_the_profiles() {
        if platform::WINDOWS {
            return; // the stand-in is a POSIX shell
        }
        let id = std::process::id();
        let model = format!("llm-panel-test-{id}.basalt");
        let path = format!("/x/{model}");
        let port = 20000 + (id % 20000) as u16;
        let other = StandIn::start(&[&path, "--port", &port.to_string()]);
        assert_eq!(profile_server_pid(port, "no-such-model.basalt"), Some(other.pid()));
        let portless = StandIn::start(&[&path]);
        // a profile on another port with the same model file: the server that names no port is its own
        assert_eq!(profile_server_pid(port + 1, &model), Some(portless.pid()));
        assert_eq!(profile_server_pid(port + 1, &format!("test-{id}.basalt")), None);
    }
}
