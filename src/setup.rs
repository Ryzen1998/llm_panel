//! First-run GUI Setup Wizard for NVIDIA RTX 50-series (Blackwell):
//! Self-installs LocalLM + desktop entry, installs uv, Basalt (latest Linux x64),
//! CUDA 13 cuBLAS (no sudo needed), Qwen4-35B-A3B-Unbound-NVFP4.basalt (~34.4 GB),
//! and OpenCode wired directly to Basalt. The wizard's state and the install are here; the
//! window draws it.
pub mod agent;
pub mod all;
pub mod glimmer;

use crate::programs::{self, COMMAND as CLI};
use crate::platform::{self, Sig};
use crate::repaint::Repaint;
use crate::server;
use crate::store::{self, ModelProfile, root};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const MODEL_NAME: &str = server::MODEL_FILE;
const MODEL_BYTES: u64 = server::MODEL_FILE_BYTES;

/// Where Qwen4 and its engine come from.
#[derive(Clone, Debug)]
pub struct Source {
    /// GitHub's word on Basalt's latest release.
    pub basalt: String,
    /// PyPI's on the cuBLAS package.
    pub cublas: String,
    pub model: String,
}

impl Source {
    pub fn real() -> Source {
        Source {
            basalt: "https://api.github.com/repos/jesdga95/basalt/releases/latest".into(),
            cublas: "https://pypi.org/pypi/nvidia-cublas/json".into(),
            model: format!("https://huggingface.co/nokeepai/Qwen4-35B-A3B-Unbound-Basalt/resolve/main/{MODEL_NAME}"),
        }
    }
}

/// The context size in the saved settings, if there are saved settings.
fn saved_ctx() -> Option<u64> {
    if !root().join("panel-state.json").is_file() {
        return None;
    }
    let s = store::Settings::load();
    (s.load_error.is_none() && s.ctx >= 4096).then_some(s.ctx)
}

/// Puts setup's profile into `profiles` and returns its index: an existing profile of the same
/// name keeps everything setup doesn't own (name, port, mmproj, extra args, remote URL and key);
/// only the local/script/model/context fields are set.
pub fn merge_setup_profile(profiles: &mut Vec<ModelProfile>, new: ModelProfile) -> usize {
    match profiles.iter().position(|p| p.name == new.name) {
        Some(pos) => {
            let p = &mut profiles[pos];
            p.is_remote = false;
            p.vendor = Default::default();
            p.use_script = new.use_script;
            p.model = new.model;
            p.default_ctx = new.default_ctx;
            pos
        }
        None => {
            profiles.push(new);
            profiles.len() - 1
        }
    }
}

/// Where setup's finished profile goes among the user's, and its index: an existing profile of its
/// name keeps the user's fields (`merge_setup_profile`); on a fresh install it takes the place of
/// the default profile while that one's script doesn't exist yet; else it's added.
pub fn place_setup_profile(profiles: &mut Vec<ModelProfile>, new: ModelProfile) -> usize {
    if profiles.iter().any(|p| p.name == new.name) {
        merge_setup_profile(profiles, new)
    } else if profiles.len() == 1 && profiles[0].use_script && !start_script().is_file() {
        profiles[0] = new;
        0
    } else {
        profiles.push(new);
        profiles.len() - 1
    }
}

/// Everything Qwen4 needs is here: its engine, the libraries, a model and the start script.
pub fn has_qwen() -> bool {
    basalt_complete() && has_cublas13() && has_basalt_model() && start_script().is_file()
}

/// No model on this computer can be started. (One is enough: Glimmer whole in its folder counts.)
pub fn needs_setup() -> bool {
    !(server::has_basalt() && has_basalt_model() && start_script().is_file()) && !crate::glimmer::missing(&crate::glimmer::folder()).is_empty()
}

/// The script that starts the bundled model by hand: `start-server.sh`, or `start-server.cmd` on
/// Windows (where LLM Panel itself starts Basalt directly, with the same settings).
pub fn start_script() -> PathBuf {
    root().join(if platform::WINDOWS { "start-server.cmd" } else { "start-server.sh" })
}

/// A complete `.basalt` model is present (the bundled one only at its exact size; downloads
/// in progress live under `<name>.part`).
pub fn has_basalt_model() -> bool {
    !server::discover_basalts().is_empty()
}

pub fn has_opencode() -> bool {
    opencode_bin().is_some()
}

/// OpenCode's program: where its installer puts it (`~/.opencode/bin`, linked from
/// `~/.local/bin` on Linux), npm's global folder on Windows, else the PATH.
pub fn opencode_bin() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let exe = std::env::consts::EXE_SUFFIX;
    let mut places = vec![home.join(".local/bin/opencode"), home.join(format!(".opencode/bin/opencode{exe}"))];
    if platform::WINDOWS
        && let Some(appdata) = std::env::var_os("APPDATA")
    {
        places.push(PathBuf::from(appdata).join("npm").join("opencode.cmd"));
    }
    places.into_iter().find(|p| p.is_file()).or_else(|| platform::sys::which("opencode"))
}

pub fn has_dsh() -> bool {
    crate::dsh::program().is_file()
}

fn find_uv() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let exe = std::env::consts::EXE_SUFFIX;
    for cand in [home.join(format!(".local/bin/uv{exe}")), home.join(format!(".cargo/bin/uv{exe}")), PathBuf::from("/usr/bin/uv")] {
        if cand.is_file() {
            return Some(cand);
        }
    }
    platform::sys::which("uv")
}

/// The files of CUDA 13's cuBLAS that Basalt loads, and the folder setup puts them in (on
/// Windows beside `basalt.exe`, where Windows looks for DLLs first).
fn cublas_files() -> (PathBuf, [&'static str; 2]) {
    if platform::WINDOWS {
        (root().join("basalt").join("bin"), ["cublas64_13.dll", "cublasLt64_13.dll"])
    } else {
        (root().join("basalt/lib"), ["libcublas.so.13", "libcublasLt.so.13"])
    }
}

fn has_cublas13() -> bool {
    let (dir, files) = cublas_files();
    if files.iter().all(|f| dir.join(f).is_file()) {
        return true;
    }
    platform::sys::has_system_cublas13()
}

/// A card Basalt runs on: compute capability 12 or later, or an RTX 50 / Blackwell name.
pub fn is_blackwell(cap: &str, name: &str) -> bool {
    if let Ok(v) = cap.parse::<f32>() {
        if v >= 12.0 {
            return true;
        }
    }
    let low = name.to_lowercase();
    low.contains("rtx 50") || low.contains("blackwell") || low.contains("gb10") || low.contains("b200")
}

use platform::sys::total_ram_gb;

pub enum SetupEvent {
    Step(String),
    Progress(f32, String),
    Log(String),
    Done(Result<(ModelProfile, u64), String>),
}

/// The context size setup starts with: a configured machine keeps its own, a new one gets a default
/// for its card's memory (MiB).
fn first_ctx(vram: Option<u64>) -> u64 {
    saved_ctx().unwrap_or(match vram {
        Some(vram) if vram >= 15_000 => 131072,
        Some(vram) if vram >= 11_000 => 65536,
        _ => 32768,
    })
}

pub struct SetupWizard {
    pub gpu: Option<(String, u64, String)>,
    pub blackwell_ok: bool,
    pub ram_gb: u64,
    pub has_basalt: bool,
    pub has_cublas: bool,
    pub has_model: bool,
    pub has_opencode: bool,
    pub install_opencode: bool,
    pub ctx_size: u64,
    pub running: bool,
    pub step: String,
    pub progress: f32,
    pub detail: String,
    pub logs: Vec<String>,
    pub error: Option<String>,
    rx: Option<Receiver<SetupEvent>>,
    cancel: Arc<AtomicBool>,
}

impl SetupWizard {
    pub fn new() -> Self {
        let gpu = server::detect_gpu_full();
        let blackwell_ok = gpu.as_ref().is_some_and(|(n, _, c)| is_blackwell(c, n));
        let ram_gb = total_ram_gb();
        let ctx_size = first_ctx(gpu.as_ref().map(|g| g.1));
        Self {
            gpu,
            blackwell_ok,
            ram_gb,
            has_basalt: basalt_complete(),
            has_cublas: has_cublas13(),
            has_model: has_basalt_model(),
            has_opencode: has_opencode(),
            install_opencode: false,
            ctx_size,
            running: false,
            step: String::new(),
            progress: 0.0,
            detail: String::new(),
            logs: vec![],
            error: None,
            rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn start(&mut self, ctx: Repaint) {
        if self.running {
            return;
        }
        self.running = true;
        self.error = None;
        self.logs.clear();
        self.progress = 0.0;
        self.step = "Starting setup…".into();
        self.detail.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let install_opencode = self.install_opencode;
        let ctx_size = self.ctx_size;
        let ram_gb = self.ram_gb;
        std::thread::spawn(move || {
            let res = run_setup(&tx, &cancel, &ctx, install_opencode, ctx_size, ram_gb, true);
            let _ = tx.send(SetupEvent::Done(res));
            ctx.request_repaint();
        });
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Returns `Some((profile, ctx_size))` when setup completes successfully.
    pub fn pump(&mut self) -> Option<(ModelProfile, u64)> {
        let rx = self.rx.as_ref()?;
        let mut finished = None;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                SetupEvent::Step(s) => self.step = s,
                SetupEvent::Progress(p, d) => {
                    self.progress = p.clamp(0.0, 1.0);
                    self.detail = d;
                }
                SetupEvent::Log(l) => {
                    self.logs.push(l);
                    if self.logs.len() > 80 {
                        self.logs.remove(0);
                    }
                }
                SetupEvent::Done(res) => {
                    self.running = false;
                    match res {
                        Ok(pair) => finished = Some(pair),
                        Err(e) => self.error = Some(e),
                    }
                }
            }
        }
        if !self.running {
            self.rx = None;
        }
        finished
    }
}

fn send_log(tx: &Sender<SetupEvent>, ctx: &Repaint, msg: impl Into<String>) {
    let _ = tx.send(SetupEvent::Log(msg.into()));
    ctx.request_repaint();
}

fn self_install_panel(tx: &Sender<SetupEvent>, ctx: &Repaint) {
    match install_self() {
        Ok(lines) => lines.into_iter().for_each(|l| send_log(tx, ctx, l)),
        Err(e) => send_log(tx, ctx, e),
    }
}

/// LocalLM itself: its programs into `~/local-llm/bin`, the command's link and the app menu's entry
/// with its icon. What to log.
pub fn install_self() -> Result<Vec<String>, String> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let exe = std::env::current_exe().map_err(|e| format!("LocalLM's own program wasn't found: {e}"))?;
    let exe = platform::fs::canonicalize(&exe).unwrap_or(exe);
    let mut log = install_programs(&exe, &programs::bin_dir())?;
    let icon = root().join("llm-panel.svg");
    if !icon.is_file() {
        std::fs::write(&icon, include_bytes!("../assets/icon.svg")).map_err(|e| format!("Couldn't write {}: {e}", icon.display()))?;
    }
    let command = programs::installed(programs::COMMAND);
    platform::desktop::install_launcher(&home, &command, &icon);
    log.push("LocalLM is in the app menu.".into());
    Ok(log)
}

/// [`install_self`] for who leaves setup without installing anything: only when LocalLM isn't
/// installed yet. Whether it was put there now.
pub fn install_self_once() -> bool {
    !programs::installed(programs::COMMAND).is_file() && install_self().is_ok()
}

/// The list of what the Windows package holds beside the two programs (packaging/windows/deploy.ps1).
const PACKAGE_FILES: &str = "files.txt";

/// Copies LocalLM's programs from `exe`'s folder into `bin`, each through a new file renamed into
/// place (a running copy keeps running): the command `locallm` and the window `locallm-app`, which
/// on Linux needs system Qt 6 (said here when a library is missing). What to log.
pub fn install_programs(exe: &std::path::Path, bin: &std::path::Path) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(bin).map_err(|e| format!("Couldn't create {}: {e}", bin.display()))?;
    let from = exe.parent().ok_or("LocalLM's own folder wasn't found")?;
    let same = |a: &std::path::Path, b: &std::path::Path| platform::fs::canonicalize(a).ok().zip(platform::fs::canonicalize(b).ok()).is_some_and(|(a, b)| a == b);
    let mut log = Vec::new();
    let mut files = vec![programs::file_name(programs::COMMAND), programs::file_name(programs::APP)];
    // Windows: what the window loads (Qt) lies beside it, and the package says which files those are
    if let Ok(list) = std::fs::read_to_string(from.join(PACKAGE_FILES)) {
        for l in list.lines().map(str::trim).chain([PACKAGE_FILES]).filter(|l| !l.is_empty()) {
            if !files.iter().any(|f| f == l) {
                files.push(l.into());
            }
        }
        if let Some(bad) = files.iter().find(|f| !std::path::Path::new(f).components().all(|c| matches!(c, std::path::Component::Normal(_)))) {
            return Err(format!("{PACKAGE_FILES} names a file outside its folder: {bad}"));
        }
    }
    for file in files {
        let src = from.join(&file);
        let dst = bin.join(&file);
        if !src.is_file() {
            return Err(format!("{file} wasn't found beside {}, so LocalLM wasn't installed", exe.display()));
        }
        if !same(&src, &dst) {
            if let Some(d) = dst.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("Couldn't create {}: {e}", d.display()))?;
            }
            copy_file(&src, &dst)?;
            let _ = platform::fs::set_mode(&dst, 0o755);
            if [programs::COMMAND, programs::APP].iter().any(|p| programs::file_name(p) == file) {
                log.push(format!("Installed {file} to {}", dst.display()));
            }
        }
    }
    if !platform::WINDOWS {
        let missing = platform::sys::missing_libraries(&bin.join(programs::APP));
        if !missing.is_empty() {
            log.push(programs::missing_message(&missing));
        }
    }
    Ok(log)
}

/// Copies `src` to `dst` through a new file renamed into place, so a program running from an
/// older copy keeps running.
fn copy_file(src: &std::path::Path, dst: &std::path::Path) -> Result<(), String> {
    let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let part = dst.with_file_name(format!(".{name}.part"));
    std::fs::copy(src, &part).map_err(|err| format!("couldn't copy {}: {err}", src.display()))?;
    // (Windows doesn't let a running program's file be written over, but it may be renamed)
    if platform::WINDOWS && dst.is_file() && std::fs::rename(&part, dst).is_err() {
        let old = dst.with_file_name(format!(".{name}.old"));
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(dst, &old);
    }
    if platform::WINDOWS && !part.exists() {
        return Ok(());
    }
    std::fs::rename(&part, dst).map_err(|err| {
        let _ = std::fs::remove_file(&part);
        format!("couldn't put {name} in place: {err}")
    })
}

pub const CANCELLED: &str = "Setup cancelled (downloads are saved and can be resumed anytime).";

/// Written in `basalt/` while setup extracts and syncs a fresh engine; removed when that finishes.
const BASALT_INSTALLING: &str = ".llm-panel-installing";

/// Basalt is extracted, its Python env synced, and setup finished that step (marker written).
/// A working install from before the marker existed (launcher present, its Python runs, no
/// unfinished install of ours) counts too: the marker is written for it without re-syncing.
fn basalt_complete() -> bool {
    let dir = root().join("basalt");
    if !server::has_basalt() {
        return false;
    }
    if dir.join(server::BASALT_MARKER).is_file() {
        return true;
    }
    if dir.join(BASALT_INSTALLING).exists() {
        return false;
    }
    let python_runs = platform::command(platform::sys::venv_python(&dir.join(".venv")))
        .args(["-c", ""])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    python_runs && std::fs::write(dir.join(server::BASALT_MARKER), b"ok\n").is_ok()
}

const BASALT_FOREIGN: &str = "~/local-llm/basalt holds something that isn't a whole Basalt, and setup didn't put it there, so it changes nothing. Move that folder away, then try again.";

/// `basalt/` holds files, isn't a whole engine, and setup didn't begin it.
fn basalt_foreign() -> bool {
    let dir = root().join("basalt");
    let holds = std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some()) || dir.is_file();
    holds && !server::has_basalt() && !dir.join(BASALT_INSTALLING).exists()
}

/// Setup changes files in `basalt/` (engine, libraries, config) only while no model server runs.
fn ensure_model_stopped() -> Result<(), String> {
    // (one that runs in another folder, such as another account's, isn't this engine's)
    let engine = platform::fs::canonicalize(&root().join("basalt")).unwrap_or_else(|_| root().join("basalt"));
    let ours = |pid, argv: &[&[u8]]| match platform::proc::cwd(pid) {
        Some(d) => d.starts_with(&engine),
        None => !platform::WINDOWS || may_be_basalt(argv, &engine.to_string_lossy()),
    };
    match server::find_pid_where(server::PORT, MODEL_NAME, ours) {
        Some(_) => Err("The model server is running — stop the model first (Stop in LocalLM), then run setup again. \
             Setup doesn't change the Basalt engine while it is in use."
            .into()),
        None => Ok(()),
    }
}

/// Windows doesn't tell a process's folder: Basalt's server then is what runs its module, or a program that lies
/// in `engine`. (A `llama-server.exe` on the same port is the user's own.)
fn may_be_basalt(argv: &[&[u8]], engine: &str) -> bool {
    let plain = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase() + "\\";
    argv.windows(2).any(|w| w[0] == b"-m" && w[1] == b"serve.server") || argv.first().is_some_and(|p| plain(&String::from_utf8_lossy(p)).starts_with(&plain(engine)))
}

/// A program in Windows' own System32 folder (not whatever the PATH finds first).
fn system32(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(name)
}

/// Last `max` chars of `s`, trimmed.
pub fn tail(s: &str, max: usize) -> String {
    let s = s.trim();
    let n = s.chars().count();
    if n <= max { s.to_string() } else { format!("…{}", s.chars().skip(n - max).collect::<String>()) }
}

/// Runs `cmd` to completion with its output captured (read on threads, so a chatty child can't
/// block on a full pipe). Every 250 ms it calls `tick` and checks `cancel`; on cancel the child's
/// whole process group is killed. The child also gets SIGTERM if this process dies, so a closed
/// window or a Ctrl-C'd `locallm setup` doesn't leave a download running.
/// The error names `what` and includes the tail of the child's stderr (or stdout).
pub fn run_cmd(cmd: &mut Command, what: &str, cancel: &AtomicBool, mut tick: impl FnMut()) -> Result<(), String> {
    use std::io::Read;
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = platform::proc::spawn_owned(cmd).map_err(|e| format!("{what}: couldn't run it ({e})"))?;
    let pgid = child.id() as i32;
    let (otx, orx) = channel::<(bool, Vec<u8>)>();
    let pipes: [(bool, Option<Box<dyn Read + Send>>); 2] = [
        (false, child.stdout.take().map(|r| Box::new(r) as Box<dyn Read + Send>)),
        (true, child.stderr.take().map(|r| Box::new(r) as Box<dyn Read + Send>)),
    ];
    for (is_err, pipe) in pipes {
        if let Some(mut r) = pipe {
            let otx = otx.clone();
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = r.read_to_end(&mut buf);
                let _ = otx.send((is_err, buf));
            });
        }
    }
    drop(otx);
    let kill = |child: &mut std::process::Child| {
        // the child is unreaped, so its pid (= its process group id) can't have been reused
        platform::proc::signal_group(pgid, Sig::Kill);
        let _ = child.wait();
    };
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            kill(&mut child);
            return Err(CANCELLED.into());
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                tick();
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(e) => {
                kill(&mut child);
                return Err(format!("{what}: {e}"));
            }
        }
    };
    if status.success() {
        return Ok(());
    }
    // don't hang on a pipe kept open by a background grandchild
    let (mut out, mut err) = (String::new(), String::new());
    while let Ok((is_err, buf)) = orx.recv_timeout(Duration::from_secs(2)) {
        let text = String::from_utf8_lossy(&buf).into_owned();
        if is_err { err = text } else { out = text }
    }
    let detail = if err.trim().is_empty() { out } else { err };
    if detail.trim().is_empty() {
        Err(format!("{what} failed ({status})"))
    } else {
        Err(format!("{what} failed ({status}): {}", tail(&detail, 800)))
    }
}

/// Runs a program to its end, its output a line at a time: `each` gets every line, and `None` a few times a
/// second in between; the lines it answers true to are the ones an error ends with. On `cancel` the
/// program's whole group ends. `failed` starts the error.
pub fn run_lines(cmd: &mut Command, failed: &str, cancel: &AtomicBool, mut each: impl FnMut(Option<&str>) -> bool) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Read};
    use std::sync::mpsc::RecvTimeoutError;
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = platform::proc::spawn_owned(cmd).map_err(|e| format!("{failed} couldn't be run: {e}"))?;
    let group = child.id() as i32;
    let (tx, rx) = channel::<String>();
    let pipes: [Option<Box<dyn Read + Send>>; 2] = [child.stdout.take().map(|p| Box::new(p) as _), child.stderr.take().map(|p| Box::new(p) as _)];
    for p in pipes.into_iter().flatten() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(p);
            let mut line = Vec::new();
            while r.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line).trim_end().to_string();
                line.clear();
                if !text.trim().is_empty() && tx.send(text).is_err() {
                    return;
                }
            }
        });
    }
    drop(tx);
    let mut last: std::collections::VecDeque<String> = Default::default();
    let mut take = |line: Option<String>| {
        if each(line.as_deref()) && let Some(line) = line {
            last.push_back(line);
            if last.len() > 25 {
                last.pop_front();
            }
        }
    };
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            platform::proc::signal_group(group, Sig::Kill);
            let _ = child.wait();
            return Err(CANCELLED.into());
        }
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(l) => take(Some(l)),
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(50)),
            Err(RecvTimeoutError::Timeout) => {}
        }
        take(None);
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(s)) => break s,
            Err(e) => {
                platform::proc::signal_group(group, Sig::Kill);
                return Err(format!("{failed} failed: {e}"));
            }
        }
    };
    while let Ok(l) = rx.recv_timeout(Duration::from_millis(500)) {
        take(Some(l));
    }
    if status.success() {
        return Ok(());
    }
    let said = last.into_iter().collect::<Vec<_>>().join("\n");
    Err(format!("{failed} failed: {}", if said.is_empty() { status.to_string() } else { tail(&said, 600) }))
}

/// `curl` a URL to `dest` (no resume), cancellable.
fn curl_to(url: &str, dest: &std::path::Path, what: &str, cancel: &AtomicBool) -> Result<(), String> {
    let r = run_cmd(platform::command("curl").args(["-fL", "-sS", "--retry", "3", "-o"]).arg(dest).arg(url), what, cancel, || {});
    if r.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    r
}

/// Download an installer script and run it with `shell` — never `curl | sh`, so a failed or
/// truncated download can't run half a script. (`powershell`: a Windows installer, run hidden.)
fn run_installer(url: &str, shell: &str, name: &str, cancel: &AtomicBool) -> Result<(), String> {
    let _ = std::fs::create_dir_all(root());
    if shell == "powershell" {
        let script = root().join(format!(".{name}-install.ps1"));
        curl_to(url, &script, &format!("Downloading the {name} installer"), cancel)?;
        // (run_cmd puts it in a job that ends with LLM Panel, with whatever it starts)
        let r = run_cmd(
            platform::command("powershell.exe").args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script),
            &format!("The {name} installer"),
            cancel,
            || {},
        );
        let _ = std::fs::remove_file(&script);
        return r;
    }
    let script = root().join(format!(".{name}-install.sh"));
    curl_to(url, &script, &format!("Downloading the {name} installer"), cancel)?;
    // run_cmd's PDEATHSIG reaches only its direct child: this wrapper passes it on to the whole
    // process group (the installer and the curl/tar it starts) when the panel dies
    let wrapper = r#"trap 'trap - TERM; kill 0' TERM; "$0" "$1" & wait $!"#;
    let r = run_cmd(platform::command("sh").args(["-c", wrapper, shell]).arg(&script), &format!("The {name} installer"), cancel, || {});
    let _ = std::fs::remove_file(&script);
    r
}

/// Lowercase hex SHA-256 of a file: coreutils `sha256sum`, else `shasum -a 256`, else Python.
/// (On Windows, computed here: none of those is there.)
fn sha256_file(p: &std::path::Path) -> Result<String, String> {
    if platform::WINDOWS {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        let mut f = std::fs::File::open(p).map_err(|e| format!("couldn't open it: {e}"))?;
        std::io::copy(&mut f, &mut h).map_err(|e| format!("couldn't read it: {e}"))?;
        return Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect());
    }
    const PY: &str = "import hashlib, sys\nh = hashlib.sha256()\nwith open(sys.argv[1], 'rb') as f:\n    for b in iter(lambda: f.read(1 << 20), b''):\n        h.update(b)\nprint(h.hexdigest())";
    let tools: [(&str, &[&str]); 3] = [("sha256sum", &[]), ("shasum", &["-a", "256"]), ("python3", &["-c", PY])];
    let mut why = String::new();
    for (bin, args) in tools {
        match platform::command(bin).args(args).arg(p).stdin(Stdio::null()).output() {
            Ok(out) => {
                let s = String::from_utf8_lossy(&out.stdout);
                match s.split_whitespace().next() {
                    Some(h) if out.status.success() && h.len() == 64 => return Ok(h.to_lowercase()),
                    _ => why = format!("{bin} failed: {}", tail(&String::from_utf8_lossy(&out.stderr), 300)),
                }
            }
            Err(e) if why.is_empty() => why = format!("couldn't run {bin}: {e}"),
            Err(_) => {}
        }
    }
    Err(why)
}

pub fn verify_sha256(p: &std::path::Path, expected: &str, what: &str) -> Result<(), String> {
    let got = sha256_file(p).map_err(|e| {
        let _ = std::fs::remove_file(p);
        format!("{what} couldn't be checksummed ({e}); the download was deleted.")
    })?;
    if got != expected.trim().to_lowercase() {
        let _ = std::fs::remove_file(p);
        return Err(format!("{what} failed its checksum (expected sha256 {expected}, got {got}); the download was deleted — retry setup."));
    }
    Ok(())
}

pub fn run_setup(
    tx: &Sender<SetupEvent>,
    cancel: &Arc<AtomicBool>,
    ctx: &Repaint,
    install_opencode: bool,
    ctx_size: u64,
    ram_gb: u64,
    install_self: bool,
) -> Result<(ModelProfile, u64), String> {
    // LocalLM's programs into ~/local-llm/bin, the link and the desktop entry (nothing to do
    // when they run from there already)
    if install_self {
        self_install_panel(tx, ctx);
    }
    let done = install_qwen(&Source::real(), tx, cancel, ctx, ctx_size, ram_gb)?;
    if install_opencode {
        match self::install_opencode(tx, cancel, ctx, Some(ctx_size)) {
            Err(e) if cancel.load(Ordering::Relaxed) => return Err(e),
            Err(e) => send_log(tx, ctx, format!("Warning: {e}")),
            Ok(()) => {}
        }
    }
    let _ = tx.send(SetupEvent::Progress(1.0, "Setup complete! Ready to chat.".into()));
    ctx.request_repaint();
    Ok(done)
}

/// Qwen4 with its engine: uv, Basalt, cuBLAS, the model, the start script. What's here already is
/// kept, a download carries on. The profile that starts it, and its context size.
pub fn install_qwen(src: &Source, tx: &Sender<SetupEvent>, cancel: &Arc<AtomicBool>, ctx: &Repaint, ctx_size: u64, ram_gb: u64) -> Result<(ModelProfile, u64), String> {
    let check_cancel = || -> Result<(), String> { if cancel.load(Ordering::Relaxed) { Err(CANCELLED.into()) } else { Ok(()) } };

    // 1. Ensure uv is installed
    let uv_bin = if let Some(u) = find_uv() {
        send_log(tx, ctx, format!("Found uv: {}", u.display()));
        u
    } else {
        let _ = tx.send(SetupEvent::Step("1/5 · Installing uv Python manager…".into()));
        let _ = tx.send(SetupEvent::Progress(0.03, "Downloading uv installer…".into()));
        ctx.request_repaint();
        send_log(tx, ctx, "Installing uv to ~/.local/bin…");
        let installer = if platform::WINDOWS { ("https://astral.sh/uv/install.ps1", "powershell") } else { ("https://astral.sh/uv/install.sh", "sh") };
        run_installer(installer.0, installer.1, "uv", cancel).map_err(|e| format!("Failed to install uv (needed for the Basalt server environment): {e}"))?;
        find_uv().ok_or("uv installed but binary was not found in ~/.local/bin/uv")?
    };
    check_cancel()?;

    // 2. Install Basalt (latest Linux x64) + uv sync — or repair an install that never finished
    if basalt_foreign() {
        return Err(BASALT_FOREIGN.into());
    }
    ensure_model_stopped()?;
    if basalt_complete() {
        send_log(tx, ctx, "Basalt engine already installed.");
    } else if server::has_basalt() {
        // an existing engine is only ever re-synced, never reinstalled over
        let _ = tx.send(SetupEvent::Step("2/5 · Repairing Basalt engine…".into()));
        ctx.request_repaint();
        sync_basalt_env(tx, cancel, ctx, &uv_bin).map_err(|e| {
            if cancel.load(Ordering::Relaxed) {
                e
            } else {
                format!("Repairing the Basalt engine failed: {e}. The installed engine was left as it is — fix the problem and retry setup.")
            }
        })?;
    } else {
        let _ = tx.send(SetupEvent::Step("2/5 · Installing Basalt engine…".into()));
        let _ = tx.send(SetupEvent::Progress(0.06, if platform::WINDOWS { "Fetching the latest Basalt release…" } else { "Fetching latest Basalt Linux x64 release…" }.into()));
        ctx.request_repaint();
        install_basalt(&src.basalt, tx, cancel, ctx, &uv_bin)?;
    }
    check_cancel()?;

    // 3. Ensure CUDA 13 cuBLAS libraries exist in ~/local-llm/basalt/lib
    if !has_cublas13() {
        let _ = tx.send(SetupEvent::Step("3/5 · Fetching CUDA 13 cuBLAS libraries…".into()));
        let _ = tx.send(SetupEvent::Progress(0.11, "Downloading nvidia-cublas (CUDA 13) wheel…".into()));
        ctx.request_repaint();
        install_cublas13(&src.cublas, tx, cancel, ctx)?;
    } else {
        send_log(tx, ctx, "CUDA 13 cuBLAS libraries ready.");
    }
    check_cancel()?;

    // 4. Download Qwen4-35B-A3B-Unbound-NVFP4.basalt
    let models_dir = root().join("models");
    std::fs::create_dir_all(&models_dir).map_err(|e| format!("Failed to create models dir: {e}"))?;
    let dest = models_dir.join(MODEL_NAME);
    if server::bundled_model_complete(&dest) {
        send_log(tx, ctx, format!("Model already downloaded: {MODEL_NAME}"));
    } else {
        let _ = tx.send(SetupEvent::Step("4/5 · Downloading Qwen4 35B-A3B Unbound (NVFP4)…".into()));
        ctx.request_repaint();
        send_log(tx, ctx, format!("Downloading {MODEL_NAME} (~32.0 GiB, resumable)…"));
        download_model(&src.model, &dest, tx, cancel, ctx)?;
    }
    check_cancel()?;

    // 5. Write optimized start-server.sh + basalt_config.json 
    let _ = tx.send(SetupEvent::Step("5/5 · Configuring Basalt…".into()));
    let _ = tx.send(SetupEvent::Progress(0.94, "Writing Basalt launcher and config…".into()));
    ctx.request_repaint();

    let ple_io = if ram_gb >= 56 { "ram" } else { "direct" };
    let ram_reserve_mib: u64 = if ram_gb >= 56 { 4096 } else if ram_gb >= 24 { 10240 } else { 4096 };
    let resident_budget_gib: u64 = if ram_gb >= 56 { 20 } else if ram_gb >= 24 { 8 } else { 6 };
    ensure_model_stopped()?;
    for kept in write_basalt_configs(ctx_size, ple_io, ram_reserve_mib, resident_budget_gib)? {
        send_log(tx, ctx, format!("Your previous version was saved as {}.", kept.display()));
    }
    send_log(tx, ctx, format!("Configured Basalt (ctx={ctx_size}, kv=int8, ple-io={ple_io}, ram-cap={resident_budget_gib}GiB, vision=dynamic)."));

    let profile = ModelProfile {
        name: "Qwen4 35B Unbound".into(),
        is_remote: false,
        model: MODEL_NAME.into(),
        mmproj: String::new(),
        use_script: true,
        port: server::PORT,
        default_ctx: ctx_size,
        ..Default::default()
    };
    Ok((profile, ctx_size))
}

/// OpenCode, by its own installer, wired to Qwen4 when that's here (`qwen_ctx`: its context size).
pub fn install_opencode(tx: &Sender<SetupEvent>, cancel: &Arc<AtomicBool>, ctx: &Repaint, qwen_ctx: Option<u64>) -> Result<(), String> {
    if !has_opencode() && platform::WINDOWS {
        send_log(tx, ctx, "OpenCode isn't installed. To use it, install it from opencode.ai (for example `npm i -g opencode-ai`); it's set up for this model already.");
    } else if !has_opencode() {
        let _ = tx.send(SetupEvent::Progress(0.96, "Installing OpenCode coding agent…".into()));
        ctx.request_repaint();
        send_log(tx, ctx, "Installing OpenCode…");
        match run_installer("https://opencode.ai/v2/install", "bash", "opencode", cancel) {
            Ok(()) => {
                let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
                let oc = home.join(".opencode/bin/opencode");
                if oc.is_file() {
                    let link = home.join(".local/bin/opencode");
                    let _ = std::fs::remove_file(&link);
                    let _ = platform::fs::symlink(&oc, &link);
                }
                send_log(tx, ctx, "OpenCode installed.");
            }
            Err(e) if cancel.load(Ordering::Relaxed) => return Err(e),
            Err(e) => return Err(format!("OpenCode couldn't be installed: {e}. `curl -fsSL https://opencode.ai/v2/install | bash` does it by hand.")),
        }
    } else {
        send_log(tx, ctx, "OpenCode already installed.");
    }
    // (with no Qwen4 here it gets its model when it's opened from Tools)
    if let Some(ctx_size) = qwen_ctx {
        match merge_opencode_config(
            &format!("http://127.0.0.1:{}/v1", server::PORT),
            "local",
            "qwen4-unbound",
            "Qwen4 35B-A3B Unbound (NVFP4)",
            ctx_size,
        ) {
            Ok(()) => send_log(tx, ctx, "Added Basalt provider to ~/.config/opencode/opencode.json (existing settings preserved)."),
            Err(e) => send_log(tx, ctx, format!("Warning: OpenCode config not updated — {e}")),
        }
    }
    Ok(())
}

/// Writes `basalt/basalt_config.json` and `start-server.sh` (`start-server.cmd` on Windows). A file
/// whose current contents differ (e.g. edited by hand) is first copied to `<name>.bak`; those
/// backups are returned.
fn write_basalt_configs(ctx_size: u64, ple_io: &str, ram_reserve_mib: u64, resident_budget_gib: u64) -> Result<Vec<PathBuf>, String> {
    let mut kept = Vec::new();
    let mut backup = |p: &std::path::Path, new: &str| {
        if std::fs::read(p).is_ok_and(|old| old != new.as_bytes()) {
            let mut b = p.as_os_str().to_os_string();
            b.push(".bak");
            if std::fs::copy(p, &b).is_ok() {
                kept.push(PathBuf::from(b));
            }
        }
    };
    let dest = root();
    let basalt_dir = dest.join("basalt");
    let model_path = dest.join("models").join(MODEL_NAME);

    let cfg = serde_json::json!({
        "version": 2,
        "models": [{
            "model": model_path.to_string_lossy(),
            "alias": "qwen4-unbound",
            "gpu": 0,
            "kv": "int8",
            "max-context": ctx_size,
            "ple-io": ple_io,
            "ram-reserve-mib": ram_reserve_mib,
            "resident-budget-gib": resident_budget_gib,
            "vision": "dynamic"
        }],
        "server": { "port": server::PORT }
    });
    let cfg = serde_json::to_string_pretty(&cfg).unwrap_or_default();
    backup(&basalt_dir.join("basalt_config.json"), &cfg);
    std::fs::write(basalt_dir.join("basalt_config.json"), cfg).map_err(|e| format!("Failed to write basalt_config.json: {e}"))?;

    if platform::WINDOWS {
        // LLM Panel starts basalt.exe itself, with this config; the script is for starting it by hand
        let script = format!(
            "@echo off\r\nrem Starts the local model by hand (LocalLM starts it the same way): OpenAI API at http://127.0.0.1:%PORT%/v1\r\nrem The settings are in basalt\\basalt_config.json. Context size: set CTX=131072, then run this.\r\nsetlocal\r\nset \"DIR=%~dp0\"\r\nif not defined CTX set \"CTX={ctx_size}\"\r\nif not defined PORT set \"PORT={port}\"\r\ncd /d \"%DIR%basalt\"\r\n\"%DIR%basalt\\bin\\basalt.exe\" serve --config \"%DIR%basalt\\basalt_config.json\" --max-context %CTX% --port %PORT% %*\r\n",
            port = server::PORT
        );
        let script_path = start_script();
        backup(&script_path, &script);
        std::fs::write(&script_path, script).map_err(|e| format!("Failed to write start-server.cmd: {e}"))?;
        return Ok(kept);
    }
    let script = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\nDIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\nBASALT_DIR=\"$DIR/basalt\"\nexport LD_LIBRARY_PATH=\"$BASALT_DIR/lib${{LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}}\"\nCTX=\"${{CTX:-{ctx_size}}}\"\nPORT=\"${{PORT:-8080}}\"\ncd \"$BASALT_DIR\"\nexec ./bin/basalt serve \"$DIR/models/{MODEL_NAME}\" --alias qwen4-unbound --gpu 0 --kv int8 --max-context \"$CTX\" --ple-io {ple_io} --ram-reserve-mib {ram_reserve_mib} --resident-budget-gib {resident_budget_gib} --vision dynamic --port \"$PORT\" \"$@\"\n"
    );
    let script_path = dest.join("start-server.sh");
    backup(&script_path, &script);
    std::fs::write(&script_path, script).map_err(|e| format!("Failed to write start-server.sh: {e}"))?;
    let _ = platform::fs::set_mode(&script_path, 0o755);
    Ok(kept)
}

/// OpenCode's entry for a model and its shown name: Glimmer has one of its own, so each local model's
/// stays right while the other one is in use.
pub fn opencode_provider(prof: &ModelProfile) -> (&'static str, &'static str) {
    if prof.is_glimmer() { ("glimmer", "Glimmer (Local)") } else { ("basalt", "Basalt (Local)") }
}

/// Adds/updates a model's provider (`basalt`, or [`opencode_provider`]'s) in `~/.config/opencode/opencode.json`, keeping everything else.
/// If the existing file can't be read as a JSON object (e.g. it has comments), it is left untouched
/// and an error is returned — never replaced with a fresh config. A real key isn't written there:
/// OpenCode reads it from the environment it's started with (`{env:…}` in its config).
pub fn merge_opencode_config(base_url: &str, api_key: &str, model_id: &str, model_name: &str, ctx_size: u64) -> Result<(), String> {
    merge_opencode(("basalt", "Basalt (Local)"), base_url, api_key, model_id, model_name, ctx_size)
}

/// [`merge_opencode_config`] under the provider `(id, name)`.
pub fn merge_opencode((provider, provider_name): (&str, &str), base_url: &str, api_key: &str, model_id: &str, model_name: &str, ctx_size: u64) -> Result<(), String> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let cfg_dir = home.join(".config/opencode");
    let _ = std::fs::create_dir_all(&cfg_dir);
    let cfg_path = cfg_dir.join("opencode.json");
    // write through a symlinked config instead of replacing the link
    let cfg_path = platform::fs::canonicalize(&cfg_path).unwrap_or(cfg_path);

    let mut root = match std::fs::read_to_string(&cfg_path) {
        Ok(s) if s.trim().is_empty() => serde_json::json!({}),
        Ok(s) => match serde_json::from_str::<serde_json::Value>(&s) {
            Ok(v) if v.is_object() => v,
            _ => {
                return Err(format!(
                    "{} isn't plain JSON (comments?) — left it untouched; add the model there by hand",
                    cfg_path.display()
                ));
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(format!("Couldn't read {}: {e}", cfg_path.display())),
    };

    let api_key = if matches!(api_key.trim(), "" | "local" | "none") { api_key } else { "{env:OPENAI_API_KEY}" };
    let obj = root.as_object_mut().unwrap();
    obj.entry("$schema")
        .or_insert_with(|| serde_json::json!("https://opencode.ai/config.json"));
    obj.entry("model")
        .or_insert_with(|| serde_json::json!(format!("{provider}/{model_id}")));

    let providers = obj
        .entry("provider")
        .or_insert_with(|| serde_json::json!({}));
    if !providers.is_object() {
        *providers = serde_json::json!({});
    }
    providers.as_object_mut().unwrap().insert(
        provider.into(),
        serde_json::json!({
            "npm": "@ai-sdk/openai-compatible",
            "name": provider_name,
            "options": {
                "baseURL": base_url,
                "apiKey": api_key
            },
            "models": {
                model_id: {
                    "name": model_name,
                    "limit": { "context": ctx_size, "output": 32768 },
                    "modalities": { "input": ["text", "image"], "output": ["text"] }
                }
            }
        }),
    );

    let pretty = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    let tmp = cfg_path.with_extension("json.tmp");
    std::fs::write(&tmp, pretty)
        .and_then(|_| std::fs::rename(&tmp, &cfg_path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("Couldn't write {}: {e}", cfg_path.display())
        })
}

fn install_basalt(api: &str, tx: &Sender<SetupEvent>, cancel: &Arc<AtomicBool>, ctx: &Repaint, uv_bin: &PathBuf) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let mut resp = agent
        .get(api)
        .header("User-Agent", "llm-panel")
        .call()
        .map_err(|e| format!("Couldn't query Basalt releases: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let assets = v["assets"].as_array().ok_or("No Basalt release assets found")?;
    let (os, ext, fallback) = if platform::WINDOWS { ("windows-x64", ".zip", "basalt-windows-x64.zip") } else { ("linux-x64", ".tar.gz", "basalt-linux-x64.tar.gz") };
    let pick = assets
        .iter()
        .find(|a| {
            let n = a["name"].as_str().unwrap_or("");
            n.contains(os) && n.ends_with(ext)
        })
        .ok_or(format!("No {os} Basalt release archive found"))?;
    let url = pick["browser_download_url"].as_str().ok_or("Missing Basalt download URL")?;
    let name = pick["name"].as_str().unwrap_or(fallback);
    // GitHub publishes `"digest": "sha256:<hex>"` for release assets (older releases have none)
    let digest = pick["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).filter(|h| h.len() == 64);
    send_log(tx, ctx, format!("Downloading {name}…"));

    let basalt_dir = root().join("basalt");
    let _ = std::fs::create_dir_all(&basalt_dir);
    let _ = std::fs::remove_file(basalt_dir.join(server::BASALT_MARKER));
    std::fs::write(basalt_dir.join(BASALT_INSTALLING), b"").map_err(|e| format!("Couldn't write in {}: {e}", basalt_dir.display()))?;
    // only a plain file name from the API may become a path
    let file_name = std::path::Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| fallback.into());
    let archive = root().join(file_name);
    curl_to(url, &archive, "Basalt download", cancel)?;
    match digest {
        Some(h) => {
            verify_sha256(&archive, h, "The Basalt archive")?;
            send_log(tx, ctx, "Checksum verified.");
        }
        None => send_log(tx, ctx, "The release publishes no checksum for this archive; skipping verification."),
    }

    send_log(tx, ctx, "Extracting Basalt…");
    let mut tar = if platform::WINDOWS {
        // Windows' own tar (bsdtar) reads zip files; another tar on the PATH (Git's) may not
        let mut t = platform::command(system32("tar.exe"));
        t.args(["-xf"]);
        t
    } else {
        let mut t = platform::command("tar");
        t.args(["-xzf"]);
        t
    };
    let r = run_cmd(tar.arg(&archive).arg("-C").arg(&basalt_dir).args(["--strip-components=1"]), "Extracting the Basalt archive", cancel, || {});
    let _ = std::fs::remove_file(&archive);
    r?;
    sync_basalt_env(tx, cancel, ctx, uv_bin)
}

/// `uv sync --locked` in `basalt/`, then mark the engine install complete.
fn sync_basalt_env(tx: &Sender<SetupEvent>, cancel: &Arc<AtomicBool>, ctx: &Repaint, uv_bin: &PathBuf) -> Result<(), String> {
    let basalt_dir = root().join("basalt");
    let _ = tx.send(SetupEvent::Progress(0.09, "Syncing Basalt Python environment (uv sync)…".into()));
    ctx.request_repaint();
    send_log(tx, ctx, "Running uv sync --locked…");
    run_cmd(platform::command(uv_bin).args(["sync", "--locked", "--directory"]).arg(&basalt_dir), "uv sync (Basalt Python environment)", cancel, || {})?;
    if !server::has_basalt() {
        return Err("Basalt is incomplete after install (bin/basalt or .venv missing)".into());
    }
    std::fs::write(basalt_dir.join(server::BASALT_MARKER), b"ok\n").map_err(|e| format!("Couldn't write the Basalt install marker: {e}"))?;
    let _ = std::fs::remove_file(basalt_dir.join(BASALT_INSTALLING));
    send_log(tx, ctx, "Basalt engine installed.");
    Ok(())
}

fn install_cublas13(api: &str, tx: &Sender<SetupEvent>, cancel: &Arc<AtomicBool>, ctx: &Repaint) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let mut resp = agent
        .get(api)
        .header("User-Agent", "llm-panel")
        .call()
        .map_err(|e| format!("Couldn't query PyPI nvidia-cublas: {e}"))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let urls = v["urls"].as_array().ok_or("No nvidia-cublas wheels found")?;
    let pick = urls
        .iter()
        .find(|u| {
            let f = u["filename"].as_str().unwrap_or("");
            let os = if platform::WINDOWS { f.contains("win_amd64") } else { f.contains("manylinux") && f.contains("x86_64") };
            os && f.ends_with(".whl")
        })
        .ok_or(if platform::WINDOWS { "No Windows x64 nvidia-cublas wheel found" } else { "No Linux x86_64 nvidia-cublas wheel found" })?;
    let whl_url = pick["url"].as_str().ok_or("Missing wheel URL")?;
    let whl_sha = pick["digests"]["sha256"].as_str().filter(|h| h.len() == 64).ok_or("PyPI lists no sha256 for the nvidia-cublas wheel")?;
    let whl_name = pick["filename"].as_str().and_then(|n| std::path::Path::new(n).file_name()).map(|n| n.to_string_lossy().into_owned());
    let whl_name = whl_name.unwrap_or_else(|| "nvidia_cublas.whl".into());
    send_log(tx, ctx, format!("Downloading {whl_name}…"));

    let (lib_dir, files) = cublas_files();
    let _ = std::fs::create_dir_all(&lib_dir);
    let tmp_whl = root().join("basalt").join(&whl_name);
    curl_to(whl_url, &tmp_whl, "cuBLAS wheel download", cancel)?;
    verify_sha256(&tmp_whl, whl_sha, "The cuBLAS wheel")?;
    send_log(tx, ctx, "Checksum verified.");

    send_log(tx, ctx, format!("Extracting {} & {}…", files[0], files[1]));
    let py = platform::sys::venv_python(&root().join("basalt/.venv"));
    let python_bin = if py.is_file() { py } else { PathBuf::from("python3") };
    // each library is written to a temp name and renamed, so an interrupted extract never
    // leaves a truncated library under the name `has_cublas13()` looks for
    let wanted = if platform::WINDOWS { "'cublas64_13.dll', 'cublasLt64_13.dll', 'nvblas64_13.dll'" } else { "'libcublas.so.13', 'libcublasLt.so.13', 'libnvblas.so.13'" };
    let extract_code = format!(
        "import sys, zipfile, os, shutil\nwhl, out = sys.argv[1], sys.argv[2]\nwith zipfile.ZipFile(whl) as z:\n    for n in z.namelist():\n        b = os.path.basename(n)\n        if b in ({wanted}):\n            dst = os.path.join(out, b)\n            with z.open(n) as src, open(dst + '.part', 'wb') as f:\n                shutil.copyfileobj(src, f)\n            os.replace(dst + '.part', dst)\n"
    );
    let r = run_cmd(platform::command(python_bin).args(["-c", &extract_code]).arg(&tmp_whl).arg(&lib_dir), "Extracting the cuBLAS wheel", cancel, || {});
    let _ = std::fs::remove_file(&tmp_whl);
    r?;
    if !lib_dir.join(files[1]).is_file() {
        return Err(format!("Failed to extract {} from nvidia-cublas wheel", files[1]));
    }
    send_log(tx, ctx, format!("CUDA 13 cuBLAS libraries installed into {}.", lib_dir.display()));
    Ok(())
}

/// Size of the file at `url` from a HEAD request's `Content-Length` (redirects followed), if the
/// server answers with one.
fn remote_size(url: &str) -> Option<u64> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let r = agent.head(url).header("User-Agent", "llm-panel").call().ok()?;
    r.headers().get("content-length")?.to_str().ok()?.trim().parse::<u64>().ok().filter(|n| *n > 0)
}

/// Resumable download of the model into `<dest>.part`, renamed to `dest` once it has the size the
/// server reports for it (`MODEL_BYTES` if it doesn't say). `<dest>.part.size` records the size a
/// `.part` was started for, so a partial of an older upstream file is never resumed with bytes of a
/// newer one. An existing `dest` of an unexpected size is left alone: where it came from is unknown.
/// A `<dest>.lock` flock keeps two setups from writing the same file.
fn download_model(
    url: &str,
    dest: &PathBuf,
    tx: &Sender<SetupEvent>,
    cancel: &Arc<AtomicBool>,
    ctx: &Repaint,
) -> Result<(), String> {
    let with_suffix = |sfx: &str| {
        let mut s = dest.as_os_str().to_os_string();
        s.push(sfx);
        PathBuf::from(s)
    };
    let part = with_suffix(".part");
    let part_record = with_suffix(".part.size");
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(with_suffix(".lock"))
        .map_err(|e| format!("Couldn't create the download lock file: {e}"))?;
    // released when `lock` is dropped
    if !matches!(platform::fs::try_lock(&lock, true), Ok(true)) {
        return Err(format!("The model is already being downloaded by another LocalLM window or `{CLI} setup` — let that finish, or close it and retry."));
    }
    let size = |p: &PathBuf| p.metadata().map(|m| m.len()).ok();
    let part_started_for = std::fs::read_to_string(&part_record).ok().and_then(|s| s.trim().parse::<u64>().ok());
    // if the server doesn't say, the size a partial download was started for, else the built-in size
    let expected = remote_size(url).or(part_started_for).unwrap_or(MODEL_BYTES);
    // remembered so the finished file is recognised as complete (see `server::bundled_model_complete`)
    let record_size = || -> Result<(), String> {
        let record = server::model_size_record();
        if expected == MODEL_BYTES {
            let _ = std::fs::remove_file(&record);
            Ok(())
        } else {
            std::fs::write(&record, format!("{expected}\n")).map_err(|e| format!("Couldn't write {}: {e}", record.display()))
        }
    };
    match size(dest) {
        Some(_) if server::bundled_model_complete(dest) => return Ok(()),
        Some(n) if n == expected => return record_size(),
        Some(n) => {
            return Err(format!(
                "{} already exists but is {n} bytes, not the {expected} bytes of the model. It may be an unfinished download \
                 from an older LocalLM — delete or move it away, then retry setup.",
                dest.display()
            ));
        }
        None => {}
    }
    // `.part` files from versions without the record were started for MODEL_BYTES
    let part_for = part_started_for.unwrap_or(MODEL_BYTES);
    if size(&part).is_some_and(|n| part_for != expected || n > expected) {
        send_log(tx, ctx, "Discarding a partial download that doesn't match the current model file…");
        let _ = std::fs::remove_file(&part);
    }
    std::fs::write(&part_record, format!("{expected}\n")).map_err(|e| format!("Couldn't write {}: {e}", part_record.display()))?;

    if size(&part) != Some(expected) {
        let t0 = Instant::now();
        let start_bytes = size(&part).unwrap_or(0);
        run_cmd(
            platform::command("curl").args(["-fL", "-C", "-", "--retry", "3", "-sS", "-o"]).arg(&part).arg(url),
            "Model download",
            cancel,
            || {
                let cur = size(&part).unwrap_or(0);
                let frac = (cur as f64 / expected as f64).clamp(0.0, 0.99) as f32;
                let elapsed = t0.elapsed().as_secs_f64().max(0.5);
                let mbps = (cur.saturating_sub(start_bytes) as f64 / (1024.0 * 1024.0)) / elapsed;
                let _ = tx.send(SetupEvent::Progress(0.14 + frac * 0.78, download_detail(cur, expected, mbps)));
                ctx.request_repaint();
            },
        )
        .map_err(|e| if e == CANCELLED { "Download cancelled (progress is saved and resumable).".to_string() } else { e })?;
    }
    match size(&part).unwrap_or(0) {
        n if n == expected => {}
        n if n > expected => {
            let _ = std::fs::remove_file(&part);
            return Err(format!("The downloaded model is larger than expected ({n} of {expected} bytes) and was deleted — retry setup."));
        }
        n => return Err(format!("The model download stopped early ({n} of {expected} bytes) — retry setup to resume it.")),
    }
    record_size()?;
    std::fs::rename(&part, dest).map_err(|e| format!("Couldn't move the finished download into place: {e}"))?;
    let _ = std::fs::remove_file(&part_record);
    drop(lock);
    let _ = std::fs::remove_file(with_suffix(".lock"));
    Ok(())
}

/// Where the model's download is: "Downloading · 13.2 of 32.0 GiB · 28 MB/s · about 11 minutes left"
/// (`mbps`: MiB a second since it started; the time left once there is a speed to go by).
pub fn download_detail(cur: u64, expected: u64, mbps: f64) -> String {
    let gib = |b: u64| b as f64 / (1u64 << 30) as f64;
    let mut s = format!("Downloading · {:.1} of {:.1} GiB", gib(cur), gib(expected));
    if mbps >= 0.05 {
        s.push_str(&format!(" · {} MB/s", if mbps >= 10.0 { format!("{mbps:.0}") } else { format!("{mbps:.1}") }));
        let secs = expected.saturating_sub(cur) as f64 / (mbps * 1024.0 * 1024.0);
        let left = match secs {
            s if s < 60.0 => "less than a minute left".to_string(),
            s if s < 90.0 => "about a minute left".to_string(),
            s if s < 3600.0 => format!("about {} minutes left", (s / 60.0).round()),
            s => format!("about {:.1} hours left", s / 3600.0),
        };
        s.push_str(&format!(" · {left}"));
    }
    s
}

/// `locallm setup` ([`all`]).
pub fn run_cli(args: &[String]) -> Result<(), String> {
    all::run_cli(args)
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_basalts_own_server_is_in_setups_way_on_windows() {
        let engine = r"C:\Users\Me\local-llm\basalt";
        for (argv, want) in [
            (&[r"C:\tools\llama-server.exe", "--port", "8080"][..], false),
            (&["llama-server", "--port", "8080"], false),
            (&[r"C:\Users\Me\local-llm\basalt-old\bin\llama-server.exe", "--port", "8080"], false),
            (&[r"c:/users/me/local-llm/basalt/bin/basalt.exe", "serve"], true),
            (&[r"C:\py\python.exe", "-m", "serve.server", "--port", "8080"], true),
        ] {
            let argv: Vec<&[u8]> = argv.iter().map(|a| a.as_bytes()).collect();
            assert_eq!(super::may_be_basalt(&argv, engine), want, "{argv:?}");
        }
    }

    use super::*;

    #[test]
    fn a_package_brings_what_its_list_names() {
        let d = std::env::temp_dir().join(format!("lp-package-{}", std::process::id()));
        let (from, bin) = (d.join("unpacked"), d.join("bin"));
        std::fs::create_dir_all(from.join("qml/Qt")).unwrap();
        let (command, app) = (programs::file_name(programs::COMMAND), programs::file_name(programs::APP));
        for f in [command.as_str(), &app, "Qt.lib", "qml/Qt/a.qml", "not ours.txt"] {
            std::fs::write(from.join(f), f).unwrap();
        }
        std::fs::write(from.join(PACKAGE_FILES), format!("{command}\r\n{app}\r\nQt.lib\r\nqml/Qt/a.qml\r\n")).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(&app), "older").unwrap();
        install_programs(&from.join(&command), &bin).unwrap();
        for f in [command.as_str(), &app, "Qt.lib", "qml/Qt/a.qml", PACKAGE_FILES] {
            assert_eq!(std::fs::read(bin.join(f)).unwrap(), std::fs::read(from.join(f)).unwrap(), "{f}");
        }
        assert!(!bin.join("not ours.txt").exists());
        // from its own place there's nothing to copy; a list that leads out of the folder is refused
        install_programs(&bin.join(&command), &bin).unwrap();
        std::fs::write(from.join(PACKAGE_FILES), "../elsewhere.txt\n").unwrap();
        assert!(install_programs(&from.join(&command), &bin).unwrap_err().contains("outside"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn setup_keeps_user_fields_of_its_profile() {
        let mine = ModelProfile {
            name: "Qwen4 35B Unbound".into(),
            port: 8099,
            extra_args: "--foo".into(),
            model: "old.basalt".into(),
            default_ctx: 196608,
            ..Default::default()
        };
        let other = ModelProfile { name: "Other".into(), ..Default::default() };
        let mut ps = vec![other, mine];
        let new = ModelProfile {
            name: "Qwen4 35B Unbound".into(),
            model: MODEL_NAME.into(),
            use_script: true,
            port: server::PORT,
            default_ctx: 131072,
            ..Default::default()
        };
        assert_eq!(merge_setup_profile(&mut ps, new.clone()), 1);
        assert_eq!((ps[1].port, ps[1].extra_args.as_str()), (8099, "--foo"));
        assert_eq!((ps[1].model.as_str(), ps[1].default_ctx, ps[1].use_script), (MODEL_NAME, 131072, true));
        let mut ps = vec![ModelProfile { name: "Other".into(), ..Default::default() }];
        assert_eq!(merge_setup_profile(&mut ps, new), 1);
        assert_eq!(ps.len(), 2);
    }

    #[test]
    fn the_downloads_progress_reads_as_the_wizard_writes_it() {
        let g = 1u64 << 30;
        assert_eq!(download_detail(0, 32 * g, 0.0), "Downloading · 0.0 of 32.0 GiB");
        // 18.8 GiB left at 28 MiB/s: 11.5 minutes
        let cur = (13.2 * g as f64) as u64;
        assert_eq!(download_detail(cur, 32 * g, 28.0), "Downloading · 13.2 of 32.0 GiB · 28 MB/s · about 11 minutes left");
        assert!(download_detail(31 * g, 32 * g, 40.0).ends_with("less than a minute left"));
        assert!(download_detail(0, 32 * g, 2.5).ends_with("2.5 MB/s · about 3.6 hours left"));
    }

    #[test]
    fn a_copied_program_replaces_the_old_one_whole() {
        let d = std::env::temp_dir().join(format!("llm-panel-copy-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (src, dst) = (d.join("new"), d.join("program"));
        std::fs::write(&src, b"new program").unwrap();
        std::fs::write(&dst, b"old program, longer than the new one").unwrap();
        copy_file(&src, &dst).unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"new program");
        assert!(!d.join(".program.part").exists());
        // nothing to copy: the old program stays as it was
        std::fs::write(&dst, b"old").unwrap();
        assert!(copy_file(&d.join("missing"), &dst).is_err());
        assert_eq!(std::fs::read(&dst).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&d);
    }
}
