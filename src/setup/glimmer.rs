//! Setup's second part: Muse Glimmer 1.5 30B with its own engine, into `~/local-llm/glimmer-exl3-cpp`.
//!
//! - **Whose folder it is** ([`State`]): a whole one is "installed" and never touched. One without
//!   setup's mark ([`MARK`]) is somebody else's: setup names what it lacks and writes nothing there.
//! - **What it needs** ([`needs`]) is shown before anything is fetched. What only an administrator
//!   can install comes with the command for the user to run; setup never uses `sudo`.
//! - **What it does** ([`run`]): the engine from its repository at one commit, a Python environment,
//!   its own preparation and build (`docs/build.md` there), then the model and the drafter from
//!   Hugging Face at fixed revisions, each file held to its SHA-256. The start script comes last, so
//!   a folder is whole only when all of it worked. Each part that's done is noted in the mark: a run
//!   that was stopped carries on from there, a download from the byte it had.
//! - The engine is under the AGPL and the model has terms of its own: LocalLM links both, fetches
//!   them from where they are published and starts them.
use super::{CANCELLED, download_detail, find_uv, is_blackwell, run_installer, tail, verify_sha256};
use crate::glimmer::{DRAFTER, FOLDER, MODEL, PROGRAM, missing, missing_words};
use crate::platform::{self, Sig};
use crate::store::root;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

pub const ENGINE_URL: &str = "https://github.com/snirjhar-colab/glimmer-exl3-cpp";
pub const ENGINE_COMMIT: &str = "04113b912328e2f0ce182750cb45cc2c0e1572ed";
pub const MODEL_URL: &str = "https://huggingface.co/Honkware/Muse-Glimmer-1.5-30B-Uncensored-exl3-SC-3.0bpw";
const MODEL_REVISION: &str = "929df756def2321d221f77672d0e8fb30ec1442b";
pub const DRAFTER_URL: &str = "https://huggingface.co/aktor-lab/Muse-Glimmer-1.5-30B-assistant-EXL3-4.0bpw-mixed";
const DRAFTER_REVISION: &str = "8412b274ab5db8d7e8ef2603a87ad240fed26adb";
const CUDA_URL: &str = "https://developer.nvidia.com/cuda-downloads";

/// The file by which setup knows a folder it made.
pub const MARK: &str = ".locallm-setup.json";
/// Less memory on the card than this and not even Low memory fits.
const CARD_MIB: u64 = 15_000;

/// The parts, in the order they're done: key, name.
pub const ROWS: [(&str, &str); 5] = [("engine", "Glimmer's engine"), ("python", "Python packages"), ("build", "Build for this card"), ("model", "Muse Glimmer 1.5 30B Uncensored"), ("drafter", "Drafter, for speed")];

#[derive(Clone, Debug)]
pub struct File {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

/// Where everything comes from.
#[derive(Clone, Debug)]
pub struct Source {
    pub engine: String,
    pub commit: String,
    /// The folder of PyTorch's package lists, one for each CUDA version.
    pub torch: String,
    /// Another package list than PyPI's (the tests').
    pub packages: Option<String>,
    /// "<repository>/resolve/<revision>"
    pub model: String,
    pub drafter: String,
    pub model_files: Vec<File>,
    pub drafter_files: Vec<File>,
    /// What the environment and the build take on the disk, roughly.
    pub python_bytes: u64,
    pub build_bytes: u64,
}

impl Source {
    pub fn real() -> Source {
        let files = |part: &str| {
            include_str!("glimmer-files.txt")
                .lines()
                .filter_map(|l| {
                    let mut w = l.split_whitespace();
                    (w.next() == Some(part)).then_some(())?;
                    Some(File { sha256: w.next()?.into(), bytes: w.next()?.parse().ok()?, path: w.next()?.into() })
                })
                .collect::<Vec<_>>()
        };
        Source {
            engine: ENGINE_URL.into(),
            commit: ENGINE_COMMIT.into(),
            torch: "https://download.pytorch.org/whl".into(),
            packages: None,
            model: format!("{MODEL_URL}/resolve/{MODEL_REVISION}"),
            drafter: format!("{DRAFTER_URL}/resolve/{DRAFTER_REVISION}"),
            model_files: files("model"),
            drafter_files: files("drafter"),
            python_bytes: 5_200_000_000,
            build_bytes: 400_000_000,
        }
    }
}

fn sum(files: &[File]) -> u64 {
    files.iter().map(|f| f.bytes).sum()
}

/// Whose the folder is, and whether it's whole.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Installed,
    Absent,
    /// Begun by setup and not finished.
    Begun,
    /// Not setup's, and these parts are missing.
    Foreign(Vec<&'static str>),
}

pub fn state(dir: &Path) -> State {
    let lacks = missing(dir);
    if lacks.is_empty() {
        State::Installed
    } else if dir.symlink_metadata().is_err() {
        State::Absent
    } else if mark(dir).is_some() {
        State::Begun
    } else {
        State::Foreign(lacks)
    }
}

fn mark(dir: &Path) -> Option<Value> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join(MARK)).ok()?).ok()?;
    (v["made_by"] == "LocalLM").then_some(v)
}

fn is_done(dir: &Path, part: &str) -> bool {
    mark(dir).is_some_and(|m| m["done"].as_array().is_some_and(|d| d.iter().any(|x| x == part)))
}

fn set_done(dir: &Path, part: Option<&str>) -> Result<(), String> {
    let mut done = mark(dir).and_then(|m| m["done"].as_array().cloned()).unwrap_or_default();
    if let Some(p) = part.filter(|p| !done.iter().any(|x| x == p)) {
        done.push(json!(p));
    }
    let text = serde_json::to_string_pretty(&json!({"made_by": "LocalLM", "done": done})).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{MARK}.tmp"));
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, dir.join(MARK))).map_err(|e| format!("Couldn't write {}: {e}", dir.join(MARK).display()))
}

/// This computer, as far as the install asks.
#[derive(Clone, Debug, Default)]
pub struct Machine {
    /// Name, MiB, compute capability.
    pub gpu: Option<(String, u64, String)>,
    /// CUDA's toolkit: its folder and version.
    pub cuda: Option<(PathBuf, (u32, u32))>,
    pub compiler: bool,
    pub git: bool,
    pub curl: bool,
    pub uv: bool,
    pub ffmpeg: bool,
    /// `ID` and `ID_LIKE` of the Linux distribution.
    pub distro: String,
    pub free: Option<u64>,
}

impl Machine {
    pub fn look() -> Machine {
        let has = |n: &str| platform::sys::which(n).is_some();
        Machine {
            gpu: crate::server::detect_gpu_full(),
            cuda: find_cuda(),
            compiler: has("c++"),
            git: has("git"),
            curl: has("curl"),
            uv: find_uv().is_some(),
            ffmpeg: has("ffmpeg") && has("ffprobe"),
            distro: platform::sys::distro(),
            free: platform::sys::disk_free(&root()),
        }
    }

    fn blackwell(&self) -> bool {
        self.gpu.as_ref().is_some_and(|(n, _, c)| is_blackwell(c, n))
    }
}

fn find_cuda() -> Option<(PathBuf, (u32, u32))> {
    let by_path = platform::sys::which("nvcc").and_then(|p| platform::fs::canonicalize(&p).ok()).and_then(|p| Some(p.parent()?.parent()?.to_path_buf()));
    let places = [std::env::var_os("CUDA_HOME").map(PathBuf::from), Some("/opt/cuda".into()), Some("/usr/local/cuda".into()), by_path];
    places.into_iter().flatten().find_map(|dir| {
        let out = platform::command(dir.join("bin/nvcc")).arg("--version").stdin(Stdio::null()).output().ok()?;
        Some((dir, nvcc_version(&String::from_utf8_lossy(&out.stdout))?))
    })
}

/// "Cuda compilation tools, release 13.5, V13.5.79" → (13, 5)
fn nvcc_version(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.split("release ").nth(1)?.split(',').next()?.trim().split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// How the engine is built here.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// "src" (RTX 50) or "release".
    pub backend: &'static str,
    /// PyTorch's list for the toolkit: PyTorch refuses to build with a toolkit of another major version.
    pub torch: &'static str,
    /// The card's compute capability, "12.0".
    pub arch: String,
    pub cuda: PathBuf,
}

/// What fits the card and the toolkit, or why nothing does.
pub fn plan(m: &Machine) -> Result<Plan, String> {
    if platform::WINDOWS {
        return Err("Glimmer runs on Linux only for now.".into());
    }
    let Some((name, mib, cap)) = &m.gpu else { return Err("No NVIDIA card was found.".into()) };
    if *mib < CARD_MIB {
        return Err(format!("Glimmer needs a card with 16 GB of memory. This one ({name}) has {:.0}.", *mib as f64 / 1024.0));
    }
    let src = m.blackwell();
    let Some((dir, (major, minor))) = &m.cuda else { return Err("NVIDIA's CUDA toolkit is missing.".into()) };
    // (the folder goes into a script and a PATH)
    if !dir.is_absolute() || !dir.to_string_lossy().chars().all(|c| c.is_alphanumeric() || "/._-+".contains(c)) {
        return Err(format!("CUDA's folder has a name setup can't use: {}", dir.display()));
    }
    let torch = match (src, major, minor) {
        (true, 13, _) => "cu130",
        (_, 12, 8..) => "cu128",
        (true, ..) => return Err(format!("This card needs CUDA toolkit 12.8 or 13. Version {major}.{minor} is installed.")),
        (false, ..) => return Err(format!("With this card the engine needs CUDA toolkit 12.8. Version {major}.{minor} is installed.")),
    };
    if cap.split_once('.').is_none_or(|(a, b)| a.parse::<u32>().is_err() || b.parse::<u32>().is_err()) {
        return Err("The card doesn't say its compute capability: its driver may be too old.".into());
    }
    Ok(Plan { backend: if src { "src" } else { "release" }, torch, arch: cap.clone(), cuda: dir.clone() })
}

/// One thing the install wants of this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    pub key: &'static str,
    pub name: &'static str,
    /// "ok", "missing" (nothing starts without it), "later" (setup gets it), "optional"
    pub state: &'static str,
    pub detail: String,
    /// The command for the user to run, where one is known.
    pub fix: String,
    pub link: &'static str,
}

/// The command that installs `what` here ("" when the distribution isn't one of these).
fn fix(distro: &str, what: &str) -> String {
    let is = |names: &[&str]| distro.split_whitespace().any(|d| names.contains(&d));
    let (tool, names): (&str, [(&str, &str); 5]) = if is(&["arch"]) {
        ("pacman -S", [("cuda", "cuda"), ("compiler", "gcc"), ("git", "git"), ("curl", "curl"), ("ffmpeg", "ffmpeg")])
    } else if is(&["debian", "ubuntu"]) {
        ("apt install", [("cuda", ""), ("compiler", "build-essential"), ("git", "git"), ("curl", "curl"), ("ffmpeg", "ffmpeg")])
    } else if is(&["fedora", "rhel"]) {
        ("dnf install", [("cuda", ""), ("compiler", "gcc-c++"), ("git", "git"), ("curl", "curl"), ("ffmpeg", "ffmpeg-free")])
    } else if is(&["suse", "opensuse"]) {
        ("zypper install", [("cuda", ""), ("compiler", "gcc-c++"), ("git", "git"), ("curl", "curl"), ("ffmpeg", "ffmpeg")])
    } else {
        return String::new();
    };
    names.iter().find(|n| n.0 == what && !n.1.is_empty()).map(|n| format!("sudo {tool} {}", n.1)).unwrap_or_default()
}

pub fn needs(m: &Machine) -> Vec<Need> {
    let plan = plan(m);
    let need = |key, name, ok: bool, detail: &str, or: &str| Need { key, name, state: if ok { "ok" } else { "missing" }, detail: if ok { detail } else { or }.into(), fix: if ok { String::new() } else { fix(&m.distro, key) }, link: "" };
    let mut out = Vec::new();
    let card = m.gpu.as_ref().map(|(n, mib, _)| format!("{n}, {:.0} GB", *mib as f64 / 1024.0));
    out.push(need("card", "Graphics card", m.gpu.as_ref().is_some_and(|g| g.1 >= CARD_MIB), card.as_deref().unwrap_or(""), &match &card {
        Some(c) => format!("16 GB needed. Found: {c}."),
        None => "An NVIDIA card with 16 GB is needed. None was found.".into(),
    }));
    let mut cuda = need("cuda", "CUDA toolkit", m.cuda.is_some(), &m.cuda.as_ref().map(|(d, v)| format!("{}.{} in {}", v.0, v.1, d.display())).unwrap_or_default(), "Missing. NVIDIA's compiler for the card, a few GB.");
    if let (Some(_), true, Err(e)) = (&m.cuda, out[0].state == "ok", &plan) {
        cuda = Need { state: "missing", detail: e.clone(), fix: String::new(), ..cuda };
    }
    if cuda.state == "missing" {
        cuda.link = CUDA_URL;
        // (Arch's package is CUDA 13, which other cards' engine can't be built with)
        if m.gpu.is_some() && !m.blackwell() {
            cuda.fix.clear();
        }
    }
    out.push(cuda);
    out.push(need("compiler", "C++ compiler", m.compiler, "Installed", "Missing. It builds the engine."));
    out.push(need("git", "Git", m.git, "Installed", "Missing. It fetches the engine."));
    if !m.curl {
        out.push(need("curl", "curl", false, "", "Missing. It downloads the model."));
    }
    let uv = need("uv", "uv", m.uv, "Installed", "Setup installs it, for your user only.");
    out.push(Need { state: if m.uv { "ok" } else { "later" }, ..uv });
    let ff = need("ffmpeg", "FFmpeg", m.ffmpeg, "Installed", "Only for video, which LocalLM doesn't send.");
    out.push(Need { state: if m.ffmpeg { "ok" } else { "optional" }, ..ff });
    out
}

/// The disk space the rest of the install takes, some of it to spare.
pub fn room_needed(src: &Source, dir: &Path) -> u64 {
    let left = |files: &[File], to: &str, part: &str| -> u64 {
        files.iter().filter(|f| !is_done(dir, &done_name(part, f))).map(|f| f.bytes.saturating_sub(len(&part_of(&dir.join(to).join(&f.path))))).sum()
    };
    let mut n = left(&src.model_files, MODEL, "model") + left(&src.drafter_files, DRAFTER, "drafter");
    if !is_done(dir, &format!("python {}", src.commit)) {
        n += src.python_bytes;
    }
    if !is_done(dir, &format!("build {}", src.commit)) {
        n += src.build_bytes;
    }
    n + n / 20
}

/// What each part takes, for the page: bytes, in the order of [`ROWS`].
pub fn sizes(src: &Source) -> [u64; 5] {
    [0, src.python_bytes, src.build_bytes, sum(&src.model_files), sum(&src.drafter_files)]
}

pub fn no_room(need: u64, free: Option<u64>) -> Option<String> {
    let gb = |b: u64| b as f64 / 1e9;
    free.filter(|f| *f < need).map(|f| format!("This needs about {:.0} GB, and the disk has {:.0} GB free. Make room first.", gb(need).ceil(), gb(f).floor()))
}

pub enum Event {
    /// The install is on this row of [`ROWS`].
    Row(usize),
    /// How far the row is (0–1, or below 0 when nobody knows), in words.
    Progress(f64, String),
    Log(String),
    Done(Result<(), String>),
}

fn len(p: &Path) -> u64 {
    p.metadata().map_or(0, |m| m.len())
}

fn part_of(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(".part");
    s.into()
}

fn done_name(part: &str, f: &File) -> String {
    format!("{part} {} {}", f.path, f.sha256)
}

struct Run<'a> {
    src: &'a Source,
    plan: &'a Plan,
    dir: &'a Path,
    tx: &'a Sender<Event>,
    cancel: &'a AtomicBool,
}

/// Installs Glimmer into `dir`, or carries on. Refuses a folder setup didn't make.
pub fn run(src: &Source, plan: &Plan, dir: &Path, tx: &Sender<Event>, cancel: &AtomicBool) -> Result<(), String> {
    let up = dir.parent().ok_or("no folder to install into")?;
    std::fs::create_dir_all(up).map_err(|e| format!("Couldn't make {}: {e}", up.display()))?;
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(up.join(".glimmer-setup.lock")).map_err(|e| format!("Couldn't make setup's lock file: {e}"))?;
    if !matches!(platform::fs::try_lock(&lock, true), Ok(true)) {
        return Err("Glimmer is being installed already, in another window or terminal.".into());
    }
    match state(dir) {
        State::Installed => return Ok(()),
        State::Foreign(lacks) => return Err(foreign_words(&lacks)),
        State::Absent | State::Begun => {}
    }
    if let Some(e) = no_room(room_needed(src, dir), platform::sys::disk_free(up)) {
        return Err(e);
    }
    let r = Run { src, plan, dir, tx, cancel };
    let build = format!("build {}", src.commit);
    r.row(0);
    let uv = r.uv()?;
    if !is_done(dir, &build) {
        r.try_compiler(up)?;
    }
    r.engine()?;
    r.row(1);
    r.python(&uv)?;
    r.row(2);
    if !is_done(dir, &build) {
        r.build()?;
        set_done(dir, Some(&build))?;
    }
    r.row(3);
    r.files("model", &src.model, &src.model_files, MODEL)?;
    r.row(4);
    r.files("drafter", &src.drafter, &src.drafter_files, DRAFTER)?;
    // last: with it the folder is whole
    let script = dir.join("start-glimmer.sh");
    let tmp = part_of(&script);
    std::fs::write(&tmp, start_script(&plan.cuda))
        .and_then(|_| platform::fs::set_mode(&tmp, 0o755))
        .and_then(|_| std::fs::rename(&tmp, &script))
        .map_err(|e| format!("Couldn't write {}: {e}", script.display()))?;
    match missing(dir) {
        m if m.is_empty() => {
            r.log("Glimmer is installed.");
            Ok(())
        }
        m => Err(format!("{}. Try again; if it stays so, move the folder away first.", missing_words(&m))),
    }
}

/// Why setup leaves a folder alone.
pub fn foreign_words(lacks: &[&'static str]) -> String {
    format!("{}. Setup didn't make this folder, so it changes nothing there. Complete it yourself, or move it away and look again.", missing_words(lacks))
}

/// The start script: this computer's own `start-glimmer.sh` as its maker wrote it, with the
/// toolkit's folder found here.
fn start_script(cuda: &Path) -> String {
    include_str!("start-glimmer.sh").replace("${CUDA_HOME:-/opt/cuda}", &format!("${{CUDA_HOME:-{}}}", cuda.display()))
}

/// The engine looks whether its port is free with a socket that a connection just closed can block
/// for a minute: one line lets it start again at once.
fn reuse_port(serve: &str) -> Option<String> {
    const LINE: &str = "s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)";
    const BIND: &str = "        s.bind((\"127.0.0.1\", a.port))\n";
    (!serve.contains(LINE) && serve.matches(BIND).count() == 1).then(|| serve.replace(BIND, &format!("        {LINE}\n{BIND}")))
}

impl Run<'_> {
    fn row(&self, i: usize) {
        let _ = self.tx.send(Event::Row(i));
    }

    fn log(&self, s: impl Into<String>) {
        let _ = self.tx.send(Event::Log(s.into()));
    }

    fn progress(&self, frac: f64, s: impl Into<String>) {
        let _ = self.tx.send(Event::Progress(frac, s.into()));
    }

    fn uv(&self) -> Result<PathBuf, String> {
        if let Some(u) = find_uv() {
            return Ok(u);
        }
        self.progress(-1.0, "Installing uv, for your user…");
        self.log("Installing uv to ~/.local/bin…");
        run_installer("https://astral.sh/uv/install.sh", "sh", "uv", self.cancel).map_err(|e| format!("uv couldn't be installed: {e}"))?;
        find_uv().ok_or_else(|| "uv was installed but isn't in ~/.local/bin".into())
    }

    /// A program of the build, with the toolkit first on the PATH and nobody else's Python settings.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        // the wrapper ends the whole group when LocalLM dies: the signal reaches only itself
        let mut c = platform::command("sh");
        c.args(["-c", r#"trap 'trap - TERM; kill 0' TERM; "$@" & wait $!"#, "sh"]).arg(program).current_dir(self.dir);
        let path = std::env::var_os("PATH").unwrap_or_default();
        let dirs = std::iter::once(self.plan.cuda.join("bin")).chain(std::env::split_paths(&path));
        c.env("PATH", std::env::join_paths(dirs).unwrap_or(path)).env("CUDA_HOME", &self.plan.cuda);
        c.env("TORCH_CUDA_ARCH_LIST", &self.plan.arch).env("MAX_JOBS", "2").env("PYTHONUNBUFFERED", "1").env("GIT_TERMINAL_PROMPT", "0");
        // uv's own Python has the headers and the shared library the build wants
        c.env("UV_PYTHON_PREFERENCE", "only-managed").env("UV_NO_CONFIG", "1").env("UV_NO_PROGRESS", "1");
        for v in ["VIRTUAL_ENV", "PYTHONPATH", "PYTHONHOME", "GLIMMER_VENV", "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            c.env_remove(v);
        }
        c
    }

    /// Whether the toolkit takes the compiler that's here (each takes only some versions): seen in
    /// seconds, before gigabytes are fetched.
    fn try_compiler(&self, up: &Path) -> Result<(), String> {
        self.progress(-1.0, "Trying the compiler…");
        let dir = up.join(".glimmer-setup-try");
        let _ = std::fs::remove_dir_all(&dir);
        let made = std::fs::create_dir(&dir).and_then(|_| std::fs::write(dir.join("try.cu"), "#include <vector>\n__global__ void one(float *x) { x[0] = 1.f; }\nint size() { return (int)std::vector<int>(3).size(); }\n"));
        let r = made.map_err(|e| format!("Couldn't make {}: {e}", dir.display())).and_then(|_| {
            let mut c = self.command(self.plan.cuda.join("bin/nvcc"));
            c.current_dir(&dir).args(["-std=c++17", "-c", "try.cu", "-o", "try.o"]).arg(format!("-arch=sm_{}", self.plan.arch.replace('.', "")));
            self.watch(&mut c, "", "CUDA's compiler doesn't work with the C++ compiler here. It")
        });
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    fn engine(&self) -> Result<(), String> {
        let name = format!("engine {}", self.src.commit);
        if is_done(self.dir, &name) {
            return Ok(());
        }
        if self.dir.symlink_metadata().is_err() {
            std::fs::create_dir(self.dir).map_err(|e| format!("Couldn't make {}: {e}", self.dir.display()))?;
        }
        set_done(self.dir, None)?;
        self.log(format!("Fetching the engine: {} at {}", self.src.engine, &self.src.commit[..10.min(self.src.commit.len())]));
        let git = |args: &[&str]| {
            let mut c = self.command("git");
            c.args(["-c", "core.autocrlf=false", "-c", "core.hooksPath=/dev/null"]).args(args);
            self.watch(&mut c, "Fetching the engine", "Fetching the engine")
        };
        git(&["init", "-q", "."])?;
        git(&["fetch", "-q", "--depth", "1", &self.src.engine, &self.src.commit])?;
        git(&["checkout", "-q", "--force", "--detach", &self.src.commit])?;
        let serve = self.dir.join("scripts/serve.py");
        let text = std::fs::read_to_string(&serve).map_err(|e| format!("The engine's scripts/serve.py can't be read: {e}"))?;
        if let Some(t) = reuse_port(&text) {
            std::fs::write(&serve, t).map_err(|e| format!("Couldn't write {}: {e}", serve.display()))?;
        }
        set_done(self.dir, Some(&name))
    }

    fn python(&self, uv: &Path) -> Result<(), String> {
        let name = format!("python {}", self.src.commit);
        if is_done(self.dir, &name) {
            return Ok(());
        }
        let py = platform::sys::venv_python(&self.dir.join(".venv"));
        if !py.exists() {
            self.watch(self.command(uv).args(["venv", "--python", "3.12", ".venv"]), "Making a Python 3.12 environment", "Making the Python environment")?;
        }
        // (uv holds each package to the checksum its list gives)
        let list = format!("{}/{}", self.src.torch, self.plan.torch);
        self.log(format!("Installing PyTorch 2.10.0 ({})", self.plan.torch));
        self.watch(self.command(uv).args(["pip", "install", "--python"]).arg(&py).args(["torch==2.10.0", "--index-url", &list]), "Installing PyTorch, about 4 GB", "Installing PyTorch")?;
        let mut c = self.command(uv);
        c.args(["pip", "install", "--python"]).arg(&py).args(["-r", "requirements-linux.txt"]);
        if let Some(p) = &self.src.packages {
            c.args(["--index-url", p]);
        }
        self.watch(&mut c, "Installing the other packages", "Installing the Python packages")?;
        set_done(self.dir, Some(&name))
    }

    fn build(&self) -> Result<(), String> {
        let py = platform::sys::venv_python(&self.dir.join(".venv"));
        let work = self.dir.join(".work");
        // a download that was cut off would fail its checksum for good: these small ones start over
        let _ = std::fs::remove_dir_all(work.join("http"));
        for e in std::fs::read_dir(&work).into_iter().flatten().flatten().map(|e| e.path()) {
            if e.extension().is_some_and(|x| x == "zip" || x == "whl") {
                let _ = std::fs::remove_file(e);
            }
        }
        self.watch(self.command(&py).args(["-B", "tools/prepare.py", "--backend", self.plan.backend]), "Fetching the sources", "Preparing the engine's sources")?;
        self.watch(self.command(&py).args(["-B", "tools/build_linux.py"]), "Building", "Building the engine")?;
        self.watch(self.command(self.dir.join(PROGRAM)).arg("--version"), "Trying the engine", "The engine was built, but it")
    }

    /// Fetches what isn't there of a repository's files, each to `<name>.part` first.
    fn files(&self, part: &str, from: &str, files: &[File], to: &str) -> Result<(), String> {
        let to = self.dir.join(to);
        let total = sum(files);
        let mut had = 0;
        for f in files {
            let dest = to.join(&f.path);
            let name = done_name(part, f);
            if is_done(self.dir, &name) && len(&dest) == f.bytes {
                had += f.bytes;
                continue;
            }
            if let Some(d) = dest.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("Couldn't make {}: {e}", d.display()))?;
            }
            let tmp = part_of(&dest);
            if len(&tmp) > f.bytes {
                let _ = std::fs::remove_file(&tmp);
            }
            if len(&tmp) < f.bytes {
                self.log(format!("Downloading {}", f.path));
                let (t0, start) = (Instant::now(), len(&tmp));
                let mut c = platform::command("curl");
                c.args(["-fL", "-sS", "-C", "-", "--retry", "3", "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60"]);
                if from.starts_with("https:") {
                    c.args(["--proto", "=https"]);
                }
                c.arg("-o").arg(&tmp).arg(format!("{from}/{}", f.path));
                super::run_cmd(&mut c, "The download", self.cancel, || {
                    let cur = len(&tmp);
                    let mbps = cur.saturating_sub(start) as f64 / (1u64 << 20) as f64 / t0.elapsed().as_secs_f64().max(0.5);
                    self.progress((had + cur) as f64 / total.max(1) as f64, download_detail(had + cur, total, mbps));
                })
                .map_err(|e| if e == CANCELLED { e } else { format!("{e}. What's here is kept: try again to carry on.") })?;
            }
            if len(&tmp) != f.bytes {
                return Err(format!("The download of {} stopped early ({} of {} bytes). Try again to carry on.", f.path, len(&tmp), f.bytes));
            }
            if f.bytes > 100 << 20 {
                self.progress((had + f.bytes) as f64 / total.max(1) as f64, format!("Checking {}", f.path));
            }
            verify_sha256(&tmp, &f.sha256, &f.path)?;
            if self.cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            std::fs::rename(&tmp, &dest).map_err(|e| format!("Couldn't put {} in place: {e}", f.path))?;
            set_done(self.dir, Some(&name))?;
            had += f.bytes;
        }
        Ok(())
    }

    /// Runs a program to its end: its lines go to the log, "[12/45]" in one is how far it is, and the
    /// time goes on in the row. On Cancel its whole group ends. `failed` starts the error.
    fn watch(&self, cmd: &mut Command, doing: &str, failed: &str) -> Result<(), String> {
        use std::io::{BufRead, BufReader, Read};
        if self.cancel.load(Ordering::Relaxed) {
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
        let t0 = Instant::now();
        let mut last: std::collections::VecDeque<String> = Default::default();
        let mut frac = -1.0;
        let mut take = |line: String, frac: &mut f64| {
            if let Some(f) = ninja(&line) {
                *frac = f;
            }
            self.log(tail(&line, 300));
            last.push_back(line);
            if last.len() > 25 {
                last.pop_front();
            }
        };
        let status = loop {
            if self.cancel.load(Ordering::Relaxed) {
                platform::proc::signal_group(group, Sig::Kill);
                let _ = child.wait();
                return Err(CANCELLED.into());
            }
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(l) => take(l, &mut frac),
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(50)),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !doing.is_empty() {
                self.progress(frac, format!("{doing} · {}", so_far(t0.elapsed().as_secs())));
            }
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
            take(l, &mut frac);
        }
        if status.success() {
            return Ok(());
        }
        let said = last.into_iter().collect::<Vec<_>>().join("\n");
        Err(format!("{failed} failed: {}", if said.is_empty() { status.to_string() } else { tail(&said, 600) }))
    }
}

/// "[12/45] Building CXX object…" → 0.27
fn ninja(line: &str) -> Option<f64> {
    let (a, b) = line.trim_start().strip_prefix('[')?.split_once(']')?.0.split_once('/')?;
    let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (b > 0.0 && a <= b).then(|| a / b)
}

fn so_far(secs: u64) -> String {
    if secs < 60 { format!("{secs} s") } else { format!("{} min {} s", secs / 60, secs % 60) }
}

/// `locallm setup glimmer [--yes]`
pub fn run_cli(args: &[String]) -> Result<(), String> {
    use std::io::{BufRead, Write};
    if let Some(a) = args.iter().find(|a| *a != "--yes") {
        return Err(format!("unknown option {a} (use --yes)"));
    }
    let _lock = crate::daemon::take_lock().ok_or("LocalLM is running (the window or the daemon): close it first, or use Settings › Setup wizard there")?;
    let dir = crate::glimmer::folder();
    match state(&dir) {
        State::Installed => {
            println!("Glimmer is installed in {}. Nothing to do.", dir.display());
            return Ok(());
        }
        State::Foreign(l) => return Err(foreign_words(&l)),
        State::Absent | State::Begun => {}
    }
    let (m, src) = (Machine::look(), Source::real());
    println!("Muse Glimmer 1.5 30B Uncensored, into ~/local-llm/{FOLDER}\n");
    for ((_, name), b) in ROWS.iter().zip(sizes(&src)).filter(|(_, b)| *b > 0) {
        println!("  {name:<34}{:>6.1} GB", b as f64 / 1e9);
    }
    println!();
    for n in needs(&m) {
        println!("  {:<9}{:<16}{}", n.state, n.name, n.detail);
        if !n.fix.is_empty() {
            println!("{:27}{}", "", n.fix);
        }
        if !n.link.is_empty() {
            println!("{:27}{}", "", n.link);
        }
    }
    let need = room_needed(&src, &dir);
    println!("\n  Disk: about {:.0} GB needed{}", need as f64 / 1e9, m.free.map(|f| format!(", {:.0} GB free", f as f64 / 1e9)).unwrap_or_default());
    println!("  The engine is under the AGPL-3.0: {ENGINE_URL}\n  The model has its own terms: {MODEL_URL}\n");
    if needs(&m).iter().any(|n| n.state == "missing") {
        return Err("something is missing (above). Install it and run this again.".into());
    }
    let plan = plan(&m)?;
    if let Some(e) = no_room(need, m.free) {
        return Err(e);
    }
    if !args.iter().any(|a| a == "--yes") {
        print!("Download and build it now? [y/N] ");
        let _ = std::io::stdout().flush();
        let mut l = String::new();
        let _ = std::io::stdin().lock().read_line(&mut l);
        if !matches!(l.trim(), "y" | "Y" | "yes") {
            println!("Nothing was changed.");
            return Ok(());
        }
    }
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let r = run(&src, &plan, &dir, &tx, &AtomicBool::new(false));
        let _ = tx.send(Event::Done(r));
    });
    let mut open = false;
    for ev in rx {
        if open && !matches!(ev, Event::Progress(..)) {
            println!();
            open = false;
        }
        match ev {
            Event::Row(i) => println!("{}/{} · {}", i + 1, ROWS.len(), ROWS[i].1),
            Event::Log(l) => println!("  {l}"),
            Event::Progress(f, d) => {
                print!("\r  {}{d}\x1b[K", if f >= 0.0 { format!("{:>3.0} %  ", f * 100.0) } else { String::new() });
                let _ = std::io::stdout().flush();
                open = true;
            }
            Event::Done(r) => {
                r?;
                let mut s = crate::store::Settings::load();
                installed(&mut s);
                s.save()?;
                println!("Glimmer is ready. Pick it with: {} tui", super::CLI);
                return Ok(());
            }
        }
    }
    Err("setup stopped unexpectedly".into())
}

/// After an install: Glimmer is in the list, and in use if there's no other local model to start.
pub fn installed(s: &mut crate::store::Settings) {
    s.glimmer_removed = false;
    crate::glimmer::list_in(s);
    let other = crate::server::has_basalt() && super::has_basalt_model();
    if !other && s.profiles.get(s.active_profile).is_none_or(|p| !p.is_remote)
        && let Some(i) = s.profiles.iter().position(|p| p.is_glimmer())
    {
        s.active_profile = i;
    }
}

#[cfg(test)]
mod tests;
