//! jcode, the coding agent behind the Code screen (github.com/1jehuang/jcode, MIT licence).
//!
//! [`Client`] is the [`Backend`] that runs it. It starts a private jcode (an `api-bridge`, plus the
//! daemon that bridge starts) whose state lives in `~/local-llm/jcode`, talks to it over jcode's
//! harness API (protocol v1: one JSON object per line on a Unix socket) and passes its events on to
//! the screen, whose [`Ev`] mirrors that protocol.
//!
//! **Approvals.** The harness API has no permission prompts: jcode runs edits and commands unasked.
//! What it has is a `pre_tool` hook, a program it runs before every tool call. That program is LLM
//! Panel itself (`llm-panel jcode-gate`, [`gate_main`]): it hands the call to the client over the
//! approval socket and waits for the user. Exit 0 lets the call run; exit 2 blocks it, and stderr
//! goes to the model. jcode runs the call on *any other* outcome (the hook missing, crashing, being
//! killed or timing out), so the gate turns every failure into exit 2, the hook timeout is a day,
//! and [`self_test`] proves the gate fails closed before jcode is started.
//!
//! "Always allow" adds a rule to the session ([`AlwaysRule`]: every edit, or one exact command).
//! [`RuleBook`] keeps the rules in `approvals.json`, so resuming a session brings them back.
//!
//! [`install`] downloads the pinned release and checks its size and SHA-256 before unpacking it.
use crate::agent::{AlwaysRule, ApprovalMode, Backend, Cmd, DownReason, Emitter, Ev, HistoryMessage, Link, PermissionDecision, client_frame, hello_frame, server_frame};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SendError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The release LLM Panel installs (and was tested with).
pub const VERSION: &str = "1.11.5";
const ASSET_URL: &str = "https://github.com/1jehuang/jcode/releases/download/v1.11.5/jcode-linux-x86_64.tar.gz";
pub const ASSET_BYTES: u64 = 66_913_441;
const ASSET_SHA256: &str = "35e736a902832d13fcf52f07365ac9ecb55724d76cef51cb8076f727bf076506";
/// The release's launcher script; the binary next to it is `<EXE>.bin`.
const EXE: &str = "jcode-linux-x86_64";
/// LLM Panel's subcommand that is jcode's `pre_tool` hook.
pub const GATE_ARG: &str = "jcode-gate";
/// LLM Panel's subcommand that cleans up after a jcode whose panel died ([`reaper_main`]).
pub const REAPER_ARG: &str = "jcode-reaper";
/// Test only: makes the gate self-test check `/bin/true` (which always allows), so jcode must
/// refuse to start. It can only stop jcode from starting.
const BROKEN_GATE_ENV: &str = "LLM_PANEL_TEST_BROKEN_GATE";
/// The approval socket the gate asks.
const APPROVAL_ENV: &str = "LLM_PANEL_APPROVAL_SOCK";
/// `<panel pid>:<instance>` on every process of a jcode the panel started (the agent's commands
/// inherit it), so leftovers of a panel that died can be found.
const OWNER_ENV: &str = "LLM_PANEL_JCODE";
/// Optional: a file that gets every frame and gate decision, for debugging.
const LOG_ENV: &str = "LLM_PANEL_JCODE_LOG";
/// How long jcode waits for the gate (the user may take a while): a day.
const HOOK_TIMEOUT_MS: &str = "86400000";
/// Largest tool input the gate reads (a `write` carries the whole file).
const GATE_INPUT_CAP: u64 = 64 << 20;
const ANSWER_CAP: u64 = 64 << 10;
/// From LLM Panel's environment, only these reach jcode (and the shell commands the agent runs).
const KEEP_ENV: [&str; 13] =
    ["HOME", "PATH", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "TMPDIR", "XDG_RUNTIME_DIR", "CARGO_HOME", "RUSTUP_HOME"];
/// Tools that only read, or only touch jcode's own plan: they run without asking.
const READ_ONLY: [&str; 12] = ["read", "agentgrep", "grep", "glob", "ls", "list", "search", "todo", "todoread", "todowrite", "todo_read", "todo_write"];
/// Tools that change files: one "Always allow" covers them all for the session.
const TODO_TOOLS: [&str; 3] = ["todo", "todowrite", "todo_write"];
/// Told to the model when the user says no (the system prompt says not to work around it).
const DENIED: &str = "The user denied this tool call.";
const STOPPED: &str = "The user stopped the task, so this tool call was not run.";
const CLOSED: &str = "LLM Panel closed, so this tool call was not run.";
/// jcode ended the call (it moves a running call to the background when the user steers) while it
/// still waited for the user: its card is gone, so it must not run on a later answer.
const ENDED: &str = "This tool call was moved to the background before the user answered, so it was not run. Ask again if it's still needed.";

/// jcode's settings. LLM Panel owns this file and rewrites it each time it starts jcode.
const CONFIG_TOML: &str = r#"# jcode settings for the local model. LLM Panel writes this file each time it starts jcode,
# so changes made here are replaced.

[features]
check_updates = false     # LLM Panel installs a pinned release
memory = false            # memory recall needs hosted providers
swarm = false             # no extra agent sessions on a single-slot local model
auto_poke = false         # no automatic follow-up turns
mermaid = false

[tools]
enabled = ["read", "write", "edit", "apply_patch", "bash", "agentgrep", "todo"]
codemode = false
auto_background_timeout_ms = 0    # keep long commands in the foreground

[provider]
default_provider = "local"
default_model = "qwen4-unbound"

[providers.local]
type = "openai-compatible"
base_url = "http://127.0.0.1:{PORT}/v1"
auth = "none"
requires_api_key = false
default_model = "qwen4-unbound"
supports_reasoning_effort = true    # Think on / off = reasoning effort "high" / "none"

[[providers.local.models]]
id = "qwen4-unbound"
context_window = {CTX}               # the model server's context size, never more
input = ["text", "image"]
reasoning_effort = "high"           # Think on by default
"#;

/// Replaces jcode's built-in prompt (which tells it to commit as it goes). Written if missing, or
/// over one of LLM Panel's earlier versions; a prompt the user changed is theirs.
const SYSTEM_PROMPT: &str = "You are jcode, a coding agent working in the user's project on their own computer.

- Read the relevant files before changing them, and make the smallest change that does the job.
- After changing code, run the project's tests or build, and fix what you broke.
- Do not commit, push or delete files unless the user asks.
- If a tool call is denied, do not try to get the same effect another way.
- When a todo call marks the last open item done, include `future_work` in that same call: `[]` if nothing is left. Without it the call fails.
- Answer briefly and plainly: what you changed and what you checked.
";
/// Earlier versions of [`SYSTEM_PROMPT`]: replaced by it.
const OLD_SYSTEM_PROMPTS: [&str; 1] = ["You are jcode, a coding agent working in the user's project on their own computer.

- Read the relevant files before changing them, and make the smallest change that does the job.
- After changing code, run the project's tests or build, and fix what you broke.
- Do not commit, push or delete files unless the user asks.
- If a tool call is denied, do not try to get the same effect another way.
- Answer briefly and plainly: what you changed and what you checked.
"];

// ======================================================================= paths

/// Where LLM Panel keeps jcode: `~/local-llm/jcode/{dist,home,run}`.
#[derive(Clone, Debug)]
pub struct Paths {
    pub dir: PathBuf,
    /// The release: launcher script and binary.
    pub dist: PathBuf,
    /// `JCODE_HOME`: settings, sessions, logs.
    pub home: PathBuf,
    /// `JCODE_RUNTIME_DIR`: sockets.
    pub run: PathBuf,
}

impl Paths {
    pub fn new() -> Paths {
        Paths::at(crate::store::root().join("jcode"))
    }

    pub fn at(dir: PathBuf) -> Paths {
        let run = short_run_dir(dir.join("run"));
        Paths { dist: dir.join("dist"), home: dir.join("home"), run, dir }
    }

    pub fn exe(&self) -> PathBuf {
        self.dist.join(EXE)
    }

    pub fn installed(&self) -> bool {
        let x = |p: PathBuf| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
        x(self.exe()) && x(self.dist.join(format!("{EXE}.bin")))
    }

    fn api_sock(&self) -> PathBuf {
        self.run.join("jcode-api.sock")
    }
    fn daemon_sock(&self) -> PathBuf {
        self.run.join("jcode.sock")
    }
    fn approval_sock(&self) -> PathBuf {
        self.run.join("approval.sock")
    }
}

/// Unix socket paths must fit in 108 bytes: with a long home folder the sockets go to the
/// runtime folder instead.
fn short_run_dir(preferred: PathBuf) -> PathBuf {
    if preferred.join("jcode-debug.sock").as_os_str().len() <= 100 {
        return preferred;
    }
    // SAFETY: getuid can't fail
    let uid = unsafe { libc::getuid() };
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(format!("llm-panel-jcode-{uid}"))
}

fn private_dir(p: &Path) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(|e| format!("Couldn't create {}: {e}", p.display()))?;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("Couldn't secure {}: {e}", p.display()))
}

/// Writes jcode's settings for a server on `port` with a `ctx`-token context, the system prompt if
/// it's missing or an earlier one of LLM Panel's, and the telemetry opt-out if it's missing.
pub fn write_home(paths: &Paths, ctx: u64, port: u16) -> Result<(), String> {
    private_dir(&paths.home)?;
    private_dir(&paths.run)?;
    let config = CONFIG_TOML.replace("{PORT}", &port.to_string()).replace("{CTX}", &ctx.to_string());
    let path = paths.home.join("config.toml");
    let tmp = paths.home.join("config.toml.tmp");
    std::fs::write(&tmp, config).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
    for (name, text, old) in [("system-prompt.md", SYSTEM_PROMPT, &OLD_SYSTEM_PROMPTS[..]), ("no_telemetry", "1", &[][..])] {
        let p = paths.home.join(name);
        let replace = match std::fs::read_to_string(&p) {
            Ok(now) => old.contains(&now.as_str()),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
        if replace {
            std::fs::write(&p, text).map_err(|e| format!("Couldn't write {}: {e}", p.display()))?;
        }
    }
    Ok(())
}

// ======================================================================= the gate

/// `llm-panel jcode-gate`: jcode's `pre_tool` hook. Reads the tool input on stdin (the tool's name,
/// session and folder come in `JCODE_HOOK_*` variables), asks LLM Panel on the approval socket and
/// waits. Exit 0 = allow; exit 2 = block, with the reason on stderr for the model. Prints nothing
/// on stdout (jcode would read JSON there as a changed input). Never returns.
pub fn gate_main() -> ! {
    extern "C" fn on_signal(_: libc::c_int) {
        // SAFETY: _exit is async-signal-safe
        unsafe { libc::_exit(2) }
    }
    // a gate killed by a signal would count as "allow": the catchable ones become a "no"
    // SAFETY: the handler only calls _exit
    unsafe {
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT, libc::SIGUSR1, libc::SIGUSR2] {
            libc::signal(sig, on_signal as *const () as libc::sighandler_t);
        }
    }
    std::panic::set_hook(Box::new(|info| {
        let _ = writeln!(std::io::stderr(), "The approval check failed ({info}), so this tool call was not run.");
        std::process::exit(2);
    }));
    let code = match std::panic::catch_unwind(ask_panel) {
        Ok(Ok(())) => 0,
        Ok(Err(why)) => {
            let _ = writeln!(std::io::stderr(), "{why}");
            2
        }
        Err(_) => 2,
    };
    std::process::exit(code)
}

fn ask_panel() -> Result<(), String> {
    let closed = |why: String| format!("Approval isn't available, so this tool call was not run ({why}).");
    let sock = std::env::var_os(APPROVAL_ENV).ok_or_else(|| closed("no approval socket".into()))?;
    let mut raw = Vec::new();
    std::io::stdin().lock().take(GATE_INPUT_CAP + 1).read_to_end(&mut raw).map_err(|e| closed(format!("couldn't read the call: {e}")))?;
    if raw.len() as u64 > GATE_INPUT_CAP {
        return Err("This tool call is too large to review, so it was not run.".into());
    }
    let input: Value = if raw.iter().all(u8::is_ascii_whitespace) {
        Value::Null
    } else {
        serde_json::from_slice(&raw).map_err(|e| closed(format!("the call isn't JSON: {e}")))?
    };
    let var = |k: &str| std::env::var(k).ok();
    let ask = json!({
        "session_id": var("JCODE_HOOK_SESSION_ID"),
        "tool": var("JCODE_HOOK_TOOL_NAME"),
        "cwd": var("JCODE_HOOK_CWD"),
        "call_id": var("JCODE_HOOK_TOOL_CALL_ID"),
        "input": input,
    });
    let mut s = UnixStream::connect(&sock).map_err(|e| closed(format!("LLM Panel isn't answering: {e}")))?;
    s.write_all(format!("{ask}\n").as_bytes()).map_err(|e| closed(format!("couldn't ask LLM Panel: {e}")))?;
    let mut answer = String::new();
    BufReader::new(s.take(ANSWER_CAP)).read_line(&mut answer).map_err(|e| closed(format!("no answer from LLM Panel: {e}")))?;
    let v: Value = serde_json::from_str(answer.trim()).map_err(|_| closed("LLM Panel stopped without answering".into()))?;
    if v["decision"] == "allow" {
        return Ok(());
    }
    Err(v["reason"].as_str().map(str::trim).filter(|r| !r.is_empty()).unwrap_or(DENIED).to_string())
}

/// Runs the gate as jcode will (`program args…`, nothing else in its environment but `env`) and
/// checks that it fails closed: with nobody on the approval socket and with a listener that hangs
/// up unanswered it must exit 2, and when told "allow" it must exit 0. `dir` holds a test socket.
pub fn self_test(program: &Path, args: &[&str], env: &[(&str, &str)], dir: &Path) -> Result<(), String> {
    let sock = dir.join("gate-test.sock");
    let run = |what: &str| -> Result<i32, String> {
        let mut child = Command::new(program)
            .args(args)
            .env_clear()
            .envs(env.iter().copied())
            .env(APPROVAL_ENV, &sock)
            .env("JCODE_HOOK_TOOL_NAME", "bash")
            .env("JCODE_HOOK_SESSION_ID", "self-test")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("the gate can't start ({e})"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(br#"{"command":"true","intent":"LLM Panel's gate self-test"}"#);
        }
        let t0 = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) if t0.elapsed() < Duration::from_secs(10) => std::thread::sleep(Duration::from_millis(5)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("the gate hung ({what})"));
                }
            }
        };
        status.code().ok_or_else(|| format!("the gate was killed ({what})"))
    };
    // a listener that answers `reply` (or hangs up when None), for one gate run
    let with_panel = |reply: Option<&'static str>, what: &str| -> Result<(i32, String), String> {
        let _ = std::fs::remove_file(&sock);
        let l = UnixListener::bind(&sock).map_err(|e| format!("couldn't open the test socket: {e}"))?;
        let t = std::thread::spawn(move || {
            let Ok((c, _)) = l.accept() else { return String::new() };
            let mut line = String::new();
            let _ = BufReader::new(&c).read_line(&mut line);
            if let Some(r) = reply {
                let _ = (&c).write_all(format!("{r}\n").as_bytes());
            }
            line
        });
        let code = run(what);
        // wakes the listener if the gate never connected
        let _ = UnixStream::connect(&sock);
        let asked = t.join().unwrap_or_default();
        let _ = std::fs::remove_file(&sock);
        Ok((code?, asked))
    };
    let _ = std::fs::remove_file(&sock);
    match run("nobody to ask")? {
        2 => {}
        c => return Err(format!("with nobody to ask, the gate exited {c} instead of 2, so jcode would run the call")),
    }
    match with_panel(None, "no answer")?.0 {
        2 => {}
        c => return Err(format!("left without an answer, the gate exited {c} instead of 2, so jcode would run the call")),
    }
    match with_panel(Some(r#"{"decision":"deny","reason":"self-test"}"#), "deny")?.0 {
        2 => {}
        c => return Err(format!("told \"deny\", the gate exited {c} instead of 2, so jcode would run the call")),
    }
    let (code, asked) = with_panel(Some(r#"{"decision":"allow"}"#), "allow")?;
    let asked: Value = serde_json::from_str(asked.trim()).unwrap_or(Value::Null);
    if code != 0 || asked["tool"] != "bash" || asked["input"]["command"] != "true" {
        return Err(format!("told \"allow\", the gate exited {code}: approvals wouldn't work"));
    }
    Ok(())
}

/// How [`gate_program`] put the gate in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateHow {
    /// The gate from last time is this very binary (a hard link to it).
    Same,
    /// The copy from last time, unchanged, of this unchanged binary.
    Kept,
    /// A new hard link to this binary.
    Linked,
    /// A new copy sharing this binary's data on disk (a reflink: nothing copied).
    Cloned,
    /// A new full copy (another disk, or no reflinks there). Kept for the next start.
    Copied,
}

impl GateHow {
    fn says(self) -> &'static str {
        match self {
            GateHow::Same => "kept: a hard link to LLM Panel",
            GateHow::Kept => "kept: the copy made earlier",
            GateHow::Linked => "new hard link to LLM Panel",
            GateHow::Cloned => "new reflink copy, no data copied",
            GateHow::Copied => "new full copy, kept for next time",
        }
    }
}

/// What the file system says about a file: same device, inode, size and times means nobody has
/// written to it (any write moves its change time, which can't be set back).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    fn of(m: &std::fs::Metadata) -> Stamp {
        Stamp { dev: m.dev(), ino: m.ino(), size: m.size(), mtime: (m.mtime(), m.mtime_nsec()), ctime: (m.ctime(), m.ctime_nsec()) }
    }

    fn line(&self) -> String {
        format!("{} {} {} {} {} {} {}", self.dev, self.ino, self.size, self.mtime.0, self.mtime.1, self.ctime.0, self.ctime.1)
    }

    fn parse(line: &str) -> Option<Stamp> {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [dev, ino, size, ms, mn, cs, cn] = f[..] else { return None };
        Some(Stamp { dev: dev.parse().ok()?, ino: ino.parse().ok()?, size: size.parse().ok()?, mtime: (ms.parse().ok()?, mn.parse().ok()?), ctime: (cs.parse().ok()?, cn.parse().ok()?) })
    }
}

/// The program jcode runs as the hook: this very executable, in `dir`, so replacing or deleting
/// LLM Panel's binary while jcode runs can't make the hook disappear (a hook that can't start
/// counts as "allow"). A hard link when the disk allows it, else a reflink, else a copy; a copy
/// is reused at the next start while it and this binary are both unchanged, so the 25 MB copy is
/// made once per LLM Panel version, not at every start.
fn gate_program(dir: &Path) -> Result<(PathBuf, GateHow), String> {
    let fail = |e: std::io::Error| format!("Couldn't set up the approval gate: {e}");
    private_dir(dir)?;
    let dst = dir.join("llm-panel-gate");
    if dst.to_str().is_none() {
        return Err(format!("The approval gate's path isn't valid text: {}", dst.display()));
    }
    let stamp_file = dir.join("llm-panel-gate.stamp");
    // the binary this process runs, even after it was replaced or deleted on disk
    let me = std::fs::metadata("/proc/self/exe").map_err(fail)?;
    if let Ok(g) = std::fs::symlink_metadata(&dst) {
        if g.is_file() && (g.dev(), g.ino()) == (me.dev(), me.ino()) {
            return Ok((dst, GateHow::Same));
        }
        // SAFETY: getuid can't fail
        let ours = g.is_file() && g.uid() == unsafe { libc::getuid() } && g.mode() & 0o7077 == 0 && g.mode() & 0o100 != 0;
        let stamps: Vec<Option<Stamp>> = std::fs::read_to_string(&stamp_file).unwrap_or_default().lines().map(Stamp::parse).collect();
        if ours && stamps == [Some(Stamp::of(&me)), Some(Stamp::of(&g))] {
            return Ok((dst, GateHow::Kept));
        }
    }
    let _ = std::fs::remove_file(&stamp_file);
    // made next to it, then moved into place in one step
    let tmp = dir.join(format!(".llm-panel-gate.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let how = if link_self(&tmp, &me) {
        GateHow::Linked
    } else if clone_self(&tmp) {
        GateHow::Cloned
    } else {
        std::fs::copy("/proc/self/exe", &tmp).map_err(fail)?;
        GateHow::Copied
    };
    if how != GateHow::Linked {
        // (a hard link is LLM Panel's own file: its permissions stay)
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700)).map_err(fail)?;
    }
    std::fs::rename(&tmp, &dst).map_err(fail)?;
    if how != GateHow::Linked {
        let g = std::fs::symlink_metadata(&dst).map_err(fail)?;
        std::fs::write(&stamp_file, format!("{}\n{}\n", Stamp::of(&me).line(), Stamp::of(&g).line())).map_err(fail)?;
    }
    Ok((dst, how))
}

/// A hard link at `dst` to the binary this process runs (`me`): through `/proc/self/exe`, which
/// names that very file even if its path now holds another one.
fn link_self(dst: &Path, me: &std::fs::Metadata) -> bool {
    let Ok(to) = std::ffi::CString::new(dst.as_os_str().as_bytes()) else { return false };
    // SAFETY: two valid C strings
    if unsafe { libc::linkat(libc::AT_FDCWD, c"/proc/self/exe".as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::AT_SYMLINK_FOLLOW) } == 0 {
        return true;
    }
    // where links through /proc are refused: the path, if it still names the same file
    let same = |p: &PathBuf| std::fs::metadata(p).is_ok_and(|m| (m.dev(), m.ino()) == (me.dev(), me.ino()));
    std::env::current_exe().ok().filter(same).is_some_and(|exe| std::fs::hard_link(exe, dst).is_ok())
}

/// A copy at `dst` of the binary this process runs that shares its data on disk (a reflink, on
/// btrfs or XFS), so nothing is copied. False where the file system can't.
fn clone_self(dst: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(src) = std::fs::File::open("/proc/self/exe") else { return false };
    let Ok(out) = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(dst) else { return false };
    // SAFETY: FICLONE between two open files
    let ok = unsafe { libc::ioctl(out.as_raw_fd(), libc::FICLONE, src.as_raw_fd()) } == 0;
    drop(out);
    if !ok {
        let _ = std::fs::remove_file(dst);
    }
    ok
}

/// `p` quoted for jcode's shell-style hook command line (it's run directly, without a shell).
fn shell_quote(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"))
}

static REAPER_TOLD_TO_STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn reaper_on_signal(_: libc::c_int) {
    REAPER_TOLD_TO_STOP.store(true, Ordering::SeqCst);
}

/// `llm-panel jcode-reaper <instance>`: started with each jcode, it waits on a pipe that only LLM
/// Panel writes to. The pipe closes when LLM Panel stops jcode, or dies in any way (even SIGKILL);
/// then it kills whatever of that jcode is still running: the daemon is the bridge's child, so
/// nothing else would stop it and the commands it runs. Told to stop (`pkill llm-panel` reaches it
/// too), it cleans up first. Never returns.
pub fn reaper_main(owner: &str) -> ! {
    // SAFETY: plain signal setup at the start of a single-threaded process; the handler only
    // stores to an atomic.
    unsafe {
        // its process group is orphaned when LLM Panel dies, and then the kernel hangs up on it
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = reaper_on_signal as *const () as usize;
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGQUIT] {
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
    let mut buf = [0u8; 64];
    // polled with a timeout, so a signal between the check and the wait isn't missed for long
    while !REAPER_TOLD_TO_STOP.load(Ordering::SeqCst) {
        let mut p = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd
        match unsafe { libc::poll(&mut p, 1, 500) } {
            0 => continue,
            n if n < 0 => {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            _ => {}
        }
        match std::io::stdin().read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    if !owner.is_empty() {
        sweep(owner);
    }
    std::process::exit(0)
}

/// Kills every process tagged with this instance (SIGTERM, then SIGKILL). Returns how many.
fn sweep(owner: &str) -> usize {
    let tagged = || procs().into_iter().filter(|p| env_value(p.pid, OWNER_ENV).as_deref() == Some(owner)).map(|p| p.pid).collect::<Vec<i32>>();
    let mut most = 0;
    for sig in [libc::SIGTERM, libc::SIGKILL, libc::SIGKILL] {
        let pids = tagged();
        if pids.is_empty() {
            break;
        }
        most = most.max(pids.len());
        for p in pids {
            signal(p, sig, false);
        }
        wait_until(Duration::from_millis(800), || tagged().is_empty());
    }
    most
}

// ======================================================================= processes

#[derive(Clone, Copy, Debug)]
struct Proc {
    pid: i32,
    ppid: i32,
    pgrp: i32,
}

/// Every process this user can see: pid, parent, process group (zombies left out).
fn procs() -> Vec<Proc> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return vec![] };
    dir.flatten()
        .filter_map(|e| {
            let pid: i32 = e.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let mut f = stat.rsplit_once(')')?.1.split_whitespace();
            if matches!(f.next()?, "Z" | "X") {
                return None;
            }
            Some(Proc { pid, ppid: f.next()?.parse().ok()?, pgrp: f.next()?.parse().ok()? })
        })
        .collect()
}

fn running(pid: i32) -> bool {
    pid > 0
        && std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| s.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().next().map(|st| !matches!(st, "Z" | "X"))))
            .unwrap_or(false)
}

fn env_value(pid: i32, key: &str) -> Option<String> {
    let data = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let prefix = format!("{key}=");
    data.split(|b| *b == 0).find_map(|kv| kv.strip_prefix(prefix.as_bytes()).map(|v| String::from_utf8_lossy(v).into_owned()))
}

fn is_gate(pid: i32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| c.split(|b| *b == 0).nth(1) == Some(GATE_ARG.as_bytes()))
}

/// Sends `sig` to a process (`group` false) or a process group, never to this process or its group.
fn signal(id: i32, sig: libc::c_int, group: bool) {
    // SAFETY: plain syscalls on ids checked to be someone else's
    unsafe {
        if id <= 1 || id == libc::getpid() || (group && id == libc::getpgrp()) {
            return;
        }
        if group {
            libc::killpg(id, sig);
        } else {
            libc::kill(id, sig);
        }
    }
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let t0 = Instant::now();
    while !done() {
        if t0.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Kills what jcodes started by panels that have since died left behind (their daemon, commands).
fn reap_strays() -> usize {
    let me = std::process::id() as i32;
    let mut n = 0;
    for p in procs() {
        let Some(owner) = env_value(p.pid, OWNER_ENV) else { continue };
        let panel: i32 = owner.split(':').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        if panel != me && !running(panel) {
            signal(p.pid, libc::SIGKILL, false);
            n += 1;
        }
    }
    n
}

/// One running jcode: the bridge this panel spawned, and the daemon the bridge spawned.
struct Instance {
    paths: Paths,
    bridge: Option<Child>,
    /// Cleans up if this panel dies; told to finish by closing its stdin.
    reaper: Option<Child>,
    owner: String,
}

impl Instance {
    /// Starts jcode with `hook` as its pre_tool hook; `program` is LLM Panel's own binary (for the
    /// reaper).
    fn launch(paths: &Paths, hook: &str, program: &Path) -> Result<Instance, String> {
        for name in ["jcode-api.sock", "jcode.sock", "jcode-debug.sock", "jcode.sock.hash"] {
            let _ = std::fs::remove_file(paths.run.join(name));
        }
        let owner = format!("{}:{}", std::process::id(), fastrand::u32(..));
        // first the reaper (in its own group, so a Ctrl+C meant for LLM Panel doesn't reach it)
        let reaper = Command::new(program)
            .arg(REAPER_ARG)
            .arg(&owner)
            .env_clear()
            .envs(KEEP_ENV.iter().filter_map(|k| std::env::var_os(k).map(|v| (*k, v))))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|e| format!("Couldn't start jcode's clean-up helper: {e}"))?;
        let log_path = paths.run.join("bridge.log");
        let log = std::fs::File::create(&log_path).map_err(|e| format!("Couldn't create {}: {e}", log_path.display()))?;
        let log2 = log.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(paths.exe());
        cmd.args(["--no-update", "api-bridge", "--api-socket"])
            .arg(paths.api_sock())
            .env_clear()
            .envs(KEEP_ENV.iter().filter_map(|k| std::env::var_os(k).map(|v| (*k, v))))
            .env("JCODE_HOME", &paths.home)
            .env("JCODE_RUNTIME_DIR", &paths.run)
            .env("JCODE_API_SOCKET", paths.api_sock())
            .env("JCODE_SOCKET", paths.daemon_sock())
            .env("JCODE_NO_AUTO_UPDATE", "1")
            .env("JCODE_NO_TELEMETRY", "1")
            .env("DO_NOT_TRACK", "1")
            // no MCP servers from Claude Code's settings (.claude.json and .claude/mcp.json, which
            // jcode reads from JCODE_HOME/external/ while JCODE_HOME is set): other apps' servers,
            // some of them paid services
            .env("JCODE_DISABLE_CLAUDE_MCP", "1")
            // jcode runs `git status` and `git diff` in the project, which rewrite the repo's index
            // (its cache of file times); with these git only reads it, and prints the same
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "diff.autoRefreshIndex")
            .env("GIT_CONFIG_VALUE_0", "false")
            .env("JCODE_HOOK_PRE_TOOL", hook)
            .env("JCODE_HOOK_PRE_TOOL_TIMEOUT_MS", HOOK_TIMEOUT_MS)
            .env(APPROVAL_ENV, paths.approval_sock())
            .env(OWNER_ENV, &owner)
            // The daemon runs in a session of its own, so if LLM Panel and the reaper are both
            // killed nothing would stop it. As a "temporary server" with this process as its owner
            // it notices within about 10 seconds and exits (sessions are kept). The idle limit is
            // jcode's usual 5 minutes without clients.
            .env("JCODE_TEMP_SERVER", "1")
            .env("JCODE_SERVER_OWNER_PID", std::process::id().to_string())
            .env("JCODE_TEMP_SERVER_IDLE_SECS", "300")
            .current_dir(&paths.home)
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(log2)
            .process_group(0);
        // SAFETY: prctl is async-signal-safe and touches no memory of the parent
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut inst = Instance { paths: paths.clone(), bridge: None, reaper: Some(reaper), owner };
        inst.bridge = Some(cmd.spawn().map_err(|e| format!("jcode couldn't start: {e}"))?);
        let t0 = Instant::now();
        loop {
            if let Some(Ok(Some(st))) = inst.bridge.as_mut().map(|b| b.try_wait()) {
                let tail = std::fs::read_to_string(&log_path).map(|s| crate::setup::tail(&s, 400)).unwrap_or_default();
                return Err(format!("jcode exited as it started ({st}). {tail}"));
            }
            if UnixStream::connect(paths.api_sock()).is_ok() {
                return Ok(inst);
            }
            if t0.elapsed() > Duration::from_secs(30) {
                return Err("jcode didn't open its socket within 30 seconds.".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn bridge_pid(&self) -> i32 {
        self.bridge.as_ref().map(|b| b.id() as i32).unwrap_or(0)
    }

    /// The daemon's pid: the `servers.json` entry for this instance's socket, if that process is
    /// this instance's, else the bridge's child that serves.
    fn daemon_pid(&self) -> Option<i32> {
        let mine = |pid: i32| env_value(pid, OWNER_ENV).as_deref() == Some(self.owner.as_str());
        let listed = std::fs::read_to_string(self.paths.home.join("servers.json")).ok().and_then(|text| {
            let v: Value = serde_json::from_str(&text).ok()?;
            let sock = self.paths.daemon_sock();
            let entries: Vec<&Value> = match &v {
                Value::Object(m) => m.values().collect(),
                Value::Array(a) => a.iter().collect(),
                _ => vec![],
            };
            entries.into_iter().find(|e| e["socket"].as_str().map(Path::new) == Some(sock.as_path()))?["pid"].as_i64().map(|p| p as i32)
        });
        if let Some(pid) = listed.filter(|p| running(*p) && mine(*p)) {
            return Some(pid);
        }
        let bridge = self.bridge_pid();
        procs().into_iter().find(|p| p.ppid == bridge && mine(p.pid)).map(|p| p.pid)
    }

    /// Kills the commands the daemon is running (each leads a process group of its own), except a
    /// waiting gate: a killed gate counts as "allow". Returns how many were found.
    fn kill_commands(&self) -> usize {
        let Some(d) = self.daemon_pid() else { return 0 };
        let all = procs();
        let dg = all.iter().find(|p| p.pid == d).map(|p| p.pgrp).unwrap_or(d);
        let kids: Vec<Proc> = all.into_iter().filter(|p| p.ppid == d && !is_gate(p.pid)).collect();
        if kids.is_empty() {
            return 0;
        }
        let groups: HashSet<i32> = kids.iter().filter(|p| p.pgrp != dg).map(|p| p.pgrp).collect();
        let loose: Vec<i32> = kids.iter().filter(|p| p.pgrp == dg).map(|p| p.pid).collect();
        let gone = || !procs().iter().any(|p| groups.contains(&p.pgrp) || loose.contains(&p.pid));
        for sig in [libc::SIGTERM, libc::SIGKILL] {
            for g in &groups {
                signal(*g, sig, true);
            }
            for p in &loose {
                signal(*p, sig, false);
            }
            if wait_until(Duration::from_millis(600), gone) {
                break;
            }
        }
        kids.len()
    }

    /// Stops it all, in the order jcode's own launcher uses: commands, daemon, bridge.
    fn stop(&mut self) {
        let Some(mut bridge) = self.bridge.take() else {
            self.finish_reaper();
            return;
        };
        self.kill_commands();
        if let Some(d) = self.daemon_pid() {
            let g = procs().iter().find(|p| p.pid == d).map(|p| p.pgrp).unwrap_or(d);
            for sig in [libc::SIGTERM, libc::SIGKILL] {
                signal(g, sig, true);
                if wait_until(Duration::from_secs(3), || !running(d)) {
                    break;
                }
            }
        }
        signal(bridge.id() as i32, libc::SIGTERM, false);
        if !wait_until(Duration::from_secs(3), || matches!(bridge.try_wait(), Ok(Some(_)))) {
            let _ = bridge.kill();
        }
        let _ = bridge.wait();
        // anything of this instance's still running (a command that left its group, a gate)
        sweep(&self.owner);
        self.finish_reaper();
        for name in ["jcode-api.sock", "jcode.sock", "jcode-debug.sock", "jcode.sock.hash"] {
            let _ = std::fs::remove_file(self.paths.run.join(name));
        }
    }

    fn finish_reaper(&mut self) {
        let Some(mut r) = self.reaper.take() else { return };
        drop(r.stdin.take());
        if !wait_until(Duration::from_secs(3), || matches!(r.try_wait(), Ok(Some(_)))) {
            let _ = r.kill();
        }
        let _ = r.wait();
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop();
    }
}

// ======================================================================= the client

/// Runs jcode for the Code screen.
pub struct Client {
    paths: Paths,
    /// The model server's context size, kept current by the screen.
    n_ctx: Arc<AtomicU64>,
    port: u16,
}

impl Client {
    pub fn new(paths: Paths, n_ctx: Arc<AtomicU64>, port: u16) -> Client {
        Client { paths, n_ctx, port }
    }
}

enum In {
    Cmd(Cmd),
    /// The screen let go of the engine.
    Gone,
    Frame(Option<u64>, Ev),
    /// jcode closed the connection.
    Closed,
    Ask(Ask),
}

/// A tool call held at the gate: the hook's connection, and what it asked about.
struct Ask {
    conn: UnixStream,
    session: String,
    tool: String,
    call_id: Option<String>,
    input: Value,
    /// The folder the call runs in, as jcode tells the hook.
    cwd: Option<PathBuf>,
    /// The streamed tool call it was matched to (its card is on that step).
    step: Option<String>,
    /// Why it asks although the session's mode lets calls run.
    reason: Option<String>,
}

fn answer(conn: &UnixStream, allow: bool, reason: &str) {
    let msg = if allow { json!({ "decision": "allow" }) } else { json!({ "decision": "deny", "reason": reason }) };
    let _ = conn.set_write_timeout(Some(Duration::from_secs(2)));
    let mut w = conn;
    let _ = w.write_all(format!("{msg}\n").as_bytes());
}

/// A tool call seen in the event stream, to match a gate request to its step.
struct Call {
    id: String,
    session: String,
    name: String,
    raw: String,
    gated: bool,
}

/// The streamed tool call a gate request is about: the one jcode names, else the oldest of the
/// session's calls to that tool not matched yet (the one with the same input, if there is one).
fn match_call(calls: &mut [Call], a: &Ask) -> Option<String> {
    let i = match a.call_id.as_ref().and_then(|id| calls.iter().position(|c| &c.id == id)) {
        Some(i) => i,
        None => {
            let cands: Vec<usize> = (0..calls.len()).filter(|&i| calls[i].session == a.session && calls[i].name == a.tool && !calls[i].gated).collect();
            let same = cands.iter().copied().find(|&i| serde_json::from_str::<Value>(&calls[i].raw).is_ok_and(|v| v == a.input));
            same.or_else(|| cands.first().copied())?
        }
    };
    calls[i].gated = true;
    Some(calls[i].id.clone())
}

/// The "Always allow" rules of every session, kept in a file of their own (`approvals.json`, next
/// to jcode's folders) so that resuming a session after LLM Panel restarts brings its rules back.
/// A new session starts with none. A file that can't be trusted (unreadable, not this user's, or
/// writable by others) is ignored: then nothing is allowed without asking.
struct RuleBook {
    path: PathBuf,
    sessions: BTreeMap<String, Vec<AlwaysRule>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct RuleFile {
    version: u32,
    sessions: BTreeMap<String, Vec<AlwaysRule>>,
}

impl RuleBook {
    /// The rules in `path`, and why the file was ignored if it was.
    fn load(path: PathBuf) -> (RuleBook, Option<String>) {
        let read = || -> Result<BTreeMap<String, Vec<AlwaysRule>>, String> {
            let m = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
                Err(e) => return Err(e.to_string()),
            };
            // SAFETY: getuid can't fail
            if !m.is_file() || m.uid() != unsafe { libc::getuid() } || m.mode() & 0o022 != 0 {
                return Err("not a private file of this user".into());
            }
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let f: RuleFile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            if f.version != 1 {
                return Err(format!("version {}", f.version));
            }
            Ok(f.sessions)
        };
        match read() {
            Ok(sessions) => (RuleBook { path, sessions }, None),
            Err(why) => (RuleBook { path, sessions: BTreeMap::new() }, Some(why)),
        }
    }

    fn rules(&self, session: &str) -> Vec<AlwaysRule> {
        self.sessions.get(session).cloned().unwrap_or_default()
    }

    fn allows(&self, session: &str, tool: &str, input: &Value) -> bool {
        self.sessions.get(session).is_some_and(|rs| rs.iter().any(|r| r.covers(tool, input)))
    }

    /// Adds a rule; false if the session had it already.
    fn add(&mut self, session: &str, rule: AlwaysRule) -> bool {
        let rs = self.sessions.entry(session.to_string()).or_default();
        if rs.contains(&rule) {
            return false;
        }
        rs.push(rule);
        true
    }

    /// Drops a rule; false if the session didn't have it.
    fn revoke(&mut self, session: &str, rule: &AlwaysRule) -> bool {
        let Some(rs) = self.sessions.get_mut(session) else { return false };
        let n = rs.len();
        rs.retain(|r| r != rule);
        let gone = rs.len() != n;
        if rs.is_empty() {
            self.sessions.remove(session);
        }
        gone
    }

    /// Writes the file (owner-only), replacing it in one step.
    fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&RuleFile { version: 1, sessions: self.sessions.clone() }).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

/// What the gate does with a call before anyone is asked.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Allow,
    Deny(&'static str),
    /// Ask the user; with the reason when the session's mode would have let it run.
    Ask(Option<String>),
}

/// The session's own folder and the call's: where the deny list of Review and Turbo looks.
struct Place<'a> {
    project: Option<&'a Path>,
    cwd: Option<&'a Path>,
}

fn verdict(owned: bool, tool: &str, input: &Value, rules: &[AlwaysRule], mode: ApprovalMode, at: Place) -> Verdict {
    if !owned {
        return Verdict::Deny("LLM Panel only approves tool calls of sessions open on its Code screen.");
    }
    if READ_ONLY.contains(&tool) {
        return Verdict::Allow;
    }
    match mode {
        ApprovalMode::Ask if rules.iter().any(|r| r.covers(tool, input)) => Verdict::Allow,
        ApprovalMode::Ask => Verdict::Ask(None),
        // the panel answers yes itself, through the same gate, unless the call is on the list
        ApprovalMode::Review | ApprovalMode::Turbo => match crate::guard::still_asks(tool, input, at.project, at.cwd) {
            Some(why) => Verdict::Ask(Some(why)),
            None => Verdict::Allow,
        },
    }
}

/// Removes the reasoning jcode keeps inside stored assistant text (`*⁣…⁣*`, U+2063 markers).
pub fn strip_reasoning(s: &str) -> String {
    const M: char = '\u{2063}';
    if !s.contains(M) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(M) {
        out.push_str(rest[..i].strip_suffix('*').unwrap_or(&rest[..i]));
        let after = &rest[i + M.len_utf8()..];
        rest = match after.find(M) {
            Some(j) => {
                let r = &after[j + M.len_utf8()..];
                r.strip_prefix('*').unwrap_or(r)
            }
            None => "",
        };
    }
    out.push_str(rest);
    out.trim().to_string()
}

#[derive(Clone)]
struct Log(Option<Arc<Mutex<(std::fs::File, Instant)>>>);

impl Log {
    fn open() -> Log {
        let f = std::env::var_os(LOG_ENV).and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
        Log(f.map(|f| Arc::new(Mutex::new((f, Instant::now())))))
    }
    fn line(&self, tag: &str, text: &str) {
        let Some(m) = &self.0 else { return };
        let Ok(mut g) = m.lock() else { return };
        let t = g.1.elapsed().as_secs_f64();
        let text = if text.len() > 4000 { format!("{}…(+{})", &text[..text.floor_char_boundary(4000)], text.len() - 4000) } else { text.to_string() };
        let _ = writeln!(g.0, "{t:9.3} {tag} {}", text.trim_end());
    }
}

impl Backend for Client {
    fn name(&self) -> &'static str {
        "jcode"
    }

    fn run(self: Box<Self>, link: Link) {
        let out = link.emitter();
        let (tx, rx) = channel();
        let fwd = tx.clone();
        let _ = std::thread::Builder::new().name("jcode-cmds".into()).spawn(move || {
            while let Ok(c) = link.recv() {
                if fwd.send(In::Cmd(c)).is_err() {
                    return;
                }
            }
            let _ = fwd.send(In::Gone);
        });
        match Live::start(&self, out.clone(), tx) {
            Ok(mut live) => {
                live.run(&rx);
                live.shutdown();
            }
            Err((reason, message)) => {
                out.emit(Ev::EngineDown { reason, message });
                while let Ok(i) = rx.recv() {
                    if matches!(i, In::Gone) {
                        break;
                    }
                }
            }
        }
    }
}

/// jcode answers requests concurrently, so a request whose effect later ones must see (a rewind,
/// an attach, a change of reasoning effort) holds back the session's next commands until its reply.
struct Barrier {
    id: u64,
    until: Instant,
    held: std::collections::VecDeque<Cmd>,
}

/// The session a command is about, if any.
fn cmd_session(c: &Cmd) -> Option<&str> {
    match c {
        Cmd::SendMessage { session_id, .. }
        | Cmd::SoftInterrupt { session_id, .. }
        | Cmd::Cancel { session_id }
        | Cmd::PermissionResponse { session_id, .. }
        | Cmd::AttachSession { session_id }
        | Cmd::DetachSession { session_id }
        | Cmd::GetHistory { session_id }
        | Cmd::Compact { session_id }
        | Cmd::Rewind { session_id, .. }
        | Cmd::RewindUndo { session_id }
        | Cmd::SetReasoningEffort { session_id, .. }
        | Cmd::SetContextCap { session_id, .. }
        | Cmd::GetTodoState { session_id }
        | Cmd::RuntimeCommand { session_id, .. }
        | Cmd::RevokeRule { session_id, .. }
        | Cmd::SetApprovalMode { session_id, .. } => Some(session_id),
        Cmd::CreateSession { .. } | Cmd::ListSessions { .. } => None,
    }
}

/// A connected client.
struct Live {
    out: Emitter,
    paths: Paths,
    inst: Instance,
    sock: UnixStream,
    next_id: u64,
    /// Requests this client sent on its own: their `ok` / `error` replies aren't the screen's.
    internal: HashSet<u64>,
    /// Sessions opened through this client. Gate requests for any other are refused.
    owned: HashSet<String>,
    /// Their folders, and how much they may do without asking (Ask when not set).
    dirs: HashMap<String, PathBuf>,
    modes: HashMap<String, ApprovalMode>,
    calls: Vec<Call>,
    /// Calls the user is being asked about, by request id.
    waiting: HashMap<String, Ask>,
    /// Gate requests whose tool call hasn't shown up in the stream yet, with a deadline.
    unmatched: Vec<(Instant, Ask)>,
    always: RuleBook,
    n_req: u64,
    ctx_written: u64,
    capped: HashMap<String, u64>,
    n_ctx: Arc<AtomicU64>,
    gates_stop: Arc<AtomicBool>,
    barriers: HashMap<String, Barrier>,
    dead: bool,
    log: Log,
}

impl Live {
    fn start(c: &Client, out: Emitter, tx: Sender<In>) -> Result<Live, (DownReason, String)> {
        let down = |m: String| (DownReason::Unreachable, m);
        let paths = &c.paths;
        if !paths.installed() {
            return Err((DownReason::NotInstalled, "The Code screen runs coding tasks with jcode, which isn't installed yet.".into()));
        }
        let log = Log::open();
        let strays = reap_strays();
        if strays > 0 {
            log.line("--", &format!("removed {strays} process(es) left by an LLM Panel that is gone"));
        }
        let ctx = match c.n_ctx.load(Ordering::Relaxed) {
            0 => 131_072,
            n => n,
        };
        let (always, ignored) = RuleBook::load(paths.dir.join("approvals.json"));
        if let Some(why) = ignored {
            log.line("--", &format!("approvals.json ignored ({why}): no session has Always allow rules"));
        }
        write_home(paths, ctx, c.port).map_err(down)?;
        let (gate, how) = gate_program(&paths.dir.join("gate")).map_err(down)?;
        // (older versions kept it in the runtime folder)
        let _ = std::fs::remove_file(paths.run.join("llm-panel-gate"));
        let t0 = Instant::now();
        let tested = if std::env::var_os(BROKEN_GATE_ENV).is_some_and(|v| !v.is_empty()) { PathBuf::from("/bin/true") } else { gate.clone() };
        if let Err(e) = self_test(&tested, &[GATE_ARG], &[], &paths.run) {
            log.line("--", &format!("gate self-test FAILED ({e}): jcode not started"));
            return Err(down(format!("The approval gate failed its safety check ({e}), so jcode wasn't started.")));
        }
        log.line("--", &format!("gate self-test passed in {:.0} ms: {} ({})", t0.elapsed().as_secs_f64() * 1000.0, gate.display(), how.says()));
        let approval = paths.approval_sock();
        let _ = std::fs::remove_file(&approval);
        let listener = UnixListener::bind(&approval).map_err(|e| down(format!("Couldn't open the approval socket: {e}")))?;
        let _ = std::fs::set_permissions(&approval, std::fs::Permissions::from_mode(0o600));
        let gates_stop = Arc::new(AtomicBool::new(false));
        {
            let (tx, stop, log) = (tx.clone(), gates_stop.clone(), log.clone());
            let _ = std::thread::Builder::new().name("jcode-gates".into()).spawn(move || serve_gates(listener, tx, stop, log));
        }
        let hook = format!("{} {GATE_ARG}", shell_quote(&gate));
        let inst = Instance::launch(paths, &hook, &gate).map_err(down)?;
        let sock = UnixStream::connect(paths.api_sock()).map_err(|e| down(format!("Couldn't connect to jcode: {e}")))?;
        {
            let (r, log) = (sock.try_clone().map_err(|e| down(e.to_string()))?, log.clone());
            let _ = std::thread::Builder::new().name("jcode-read".into()).spawn(move || read_frames(r, tx, log));
        }
        log.line("--", &format!("jcode started: bridge {}, context {ctx}", inst.bridge_pid()));
        let mut live = Live {
            out,
            paths: paths.clone(),
            inst,
            sock,
            next_id: 1,
            internal: HashSet::new(),
            owned: HashSet::new(),
            dirs: HashMap::new(),
            modes: HashMap::new(),
            calls: vec![],
            waiting: HashMap::new(),
            unmatched: vec![],
            always,
            n_req: 0,
            ctx_written: ctx,
            capped: HashMap::new(),
            n_ctx: c.n_ctx.clone(),
            gates_stop,
            barriers: HashMap::new(),
            dead: false,
            log,
        };
        live.write(&hello_frame());
        Ok(live)
    }

    fn run(&mut self, rx: &Receiver<In>) {
        loop {
            let now = Instant::now();
            let wait = self
                .unmatched
                .iter()
                .map(|(t, _)| *t)
                .chain(self.barriers.values().map(|b| b.until))
                .map(|t| t.saturating_duration_since(now))
                .min()
                .unwrap_or(Duration::from_secs(3600));
            match rx.recv_timeout(wait) {
                Ok(In::Cmd(c)) => self.on_cmd(c),
                Ok(In::Frame(r, ev)) => self.on_frame(r, ev),
                Ok(In::Ask(a)) => self.on_ask(a),
                Ok(In::Closed) => self.on_closed(),
                Ok(In::Gone) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.match_unmatched();
            // a reply that never came doesn't hold the session forever
            let late: Vec<u64> = self.barriers.values().filter(|b| b.until <= Instant::now()).map(|b| b.id).collect();
            for id in late {
                self.log.line("--", &format!("no reply to request {id}: carrying on"));
                self.release(id);
            }
        }
    }

    /// The reply to request `id` came: send what its barrier held back.
    fn release(&mut self, id: u64) {
        let Some(sid) = self.barriers.iter().find(|(_, b)| b.id == id).map(|(s, _)| s.clone()) else { return };
        if let Some(b) = self.barriers.remove(&sid) {
            for cmd in b.held {
                self.on_cmd(cmd);
            }
        }
    }

    fn write(&mut self, line: &str) {
        if self.dead {
            return;
        }
        self.log.line(">", line);
        if self.sock.write_all(format!("{line}\n").as_bytes()).is_err() {
            self.on_closed();
        }
    }

    fn send(&mut self, cmd: &Cmd, internal: bool) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        if internal {
            self.internal.insert(id);
        }
        self.write(&client_frame(id, cmd));
        id
    }

    fn on_cmd(&mut self, cmd: Cmd) {
        if self.dead {
            return;
        }
        // so is the mode: it applies from the session's next gate request
        if let Cmd::SetApprovalMode { session_id, mode } = &cmd {
            if self.modes.insert(session_id.clone(), *mode).unwrap_or_default() != *mode {
                self.log.line("gate", &format!("{session_id}: mode {}", mode.key()));
            }
            return;
        }
        // the rules are this client's, not jcode's
        if let Cmd::RevokeRule { session_id, rule } = &cmd {
            if self.always.revoke(session_id, rule) {
                self.log.line("gate", &format!("{session_id}: rule revoked: {rule:?}"));
                self.save_rules();
            }
            let rules = self.always.rules(session_id);
            self.out.emit(Ev::AlwaysRules { session_id: session_id.clone(), rules });
            return;
        }
        // runtime commands can also change settings, sign out or reload the daemon: only the
        // read-only one the screen uses goes through
        if let Cmd::RuntimeCommand { command, .. } = &cmd {
            if command != "context" {
                self.out.emit(Ev::Error { code: "invalid_request".into(), message: format!("LLM Panel doesn't send jcode's \"{command}\" command.") });
                return;
            }
        }
        // approvals, Stop and steering never wait
        let urgent = matches!(cmd, Cmd::PermissionResponse { .. } | Cmd::Cancel { .. } | Cmd::SoftInterrupt { .. });
        if let Some(b) = cmd_session(&cmd).filter(|_| !urgent).and_then(|sid| self.barriers.get_mut(sid)) {
            b.held.push_back(cmd);
            return;
        }
        match &cmd {
            Cmd::PermissionResponse { request_id, decision, .. } => {
                let (rid, d) = (request_id.clone(), *decision);
                self.decide(&rid, d);
                return;
            }
            Cmd::Cancel { session_id } => {
                let sid = session_id.clone();
                self.deny_session(&sid, STOPPED);
                self.send(&cmd, false);
                let n = self.inst.kill_commands();
                self.log.line("--", &format!("stop: killed {n} running command(s)"));
                return;
            }
            Cmd::SendMessage { session_id, .. } => {
                let sid = session_id.clone();
                self.cap(&sid);
            }
            _ => {}
        }
        let id = self.send(&cmd, false);
        if let Cmd::Rewind { session_id, .. } | Cmd::RewindUndo { session_id } | Cmd::AttachSession { session_id } | Cmd::SetReasoningEffort { session_id, .. } = &cmd {
            let b = Barrier { id, until: Instant::now() + Duration::from_secs(15), held: Default::default() };
            self.barriers.insert(session_id.clone(), b);
        }
    }

    fn on_frame(&mut self, reply_to: Option<u64>, ev: Ev) {
        let internal = reply_to.is_some_and(|r| self.internal.remove(&r));
        if let Some(r) = reply_to {
            self.release(r);
        }
        match &ev {
            Ev::HelloOk { version, .. } if *version != crate::agent::API_VERSION => {
                self.out.emit(Ev::EngineDown { reason: DownReason::Unreachable, message: format!("This jcode speaks protocol {version}; LLM Panel needs {}.", crate::agent::API_VERSION) });
                self.dead = true;
                return;
            }
            Ev::Error { message, .. } if reply_to == Some(0) => {
                self.out.emit(Ev::EngineDown { reason: DownReason::Unreachable, message: format!("jcode refused the connection: {message}") });
                self.dead = true;
                return;
            }
            Ev::Attached { session } => {
                let sid = session.session_id.clone();
                self.owned.insert(sid.clone());
                if let Some(d) = session.working_dir.as_ref().filter(|d| !d.is_empty()) {
                    self.dirs.insert(sid.clone(), PathBuf::from(d));
                }
                self.cap(&sid);
                // the screen learns the session from this event, then its rules
                let rules = self.always.rules(&sid);
                self.out.emit(ev);
                self.out.emit(Ev::AlwaysRules { session_id: sid, rules });
                return;
            }
            Ev::ToolStart { session_id, call_id, name } => {
                self.calls.push(Call { id: call_id.clone(), session: session_id.clone(), name: name.clone(), raw: String::new(), gated: false });
            }
            Ev::ToolInputDelta { session_id, call_id, delta } => {
                let c = if call_id.is_empty() { self.calls.iter_mut().rev().find(|c| &c.session == session_id) } else { self.calls.iter_mut().find(|c| &c.id == call_id) };
                if let Some(c) = c {
                    c.raw.push_str(delta);
                }
            }
            Ev::ToolDone { session_id, call_id, name, .. } => {
                self.calls.retain(|c| &c.id != call_id);
                let (sid, cid) = (session_id.clone(), call_id.clone());
                self.deny_where(|a| a.session == sid && a.step.as_deref() == Some(cid.as_str()), ENDED);
                if TODO_TOOLS.contains(&name.as_str()) {
                    let sid = session_id.clone();
                    self.send(&Cmd::GetTodoState { session_id: sid }, true);
                }
            }
            Ev::TurnDone { session_id, .. } => {
                let sid = session_id.clone();
                self.calls.retain(|c| c.session != sid);
                // the screen drops a finished turn's cards
                self.deny_where(|a| a.session == sid, ENDED);
            }
            _ => {}
        }
        let ev = match ev {
            Ev::History { session_id, messages } => Ev::History {
                session_id,
                messages: messages
                    .into_iter()
                    .map(|m| if m.role == "assistant" { HistoryMessage { content: strip_reasoning(&m.content), ..m } } else { m })
                    .collect(),
            },
            Ev::Unknown => return,
            Ev::Ok | Ev::Error { .. } if internal => return,
            e => e,
        };
        self.out.emit(ev);
    }

    fn on_ask(&mut self, mut a: Ask) {
        self.log.line("gate", &format!("{} {} call={:?} {}", a.session, a.tool, a.call_id, a.input));
        let mode = self.modes.get(&a.session).copied().unwrap_or_default();
        let at = Place { project: self.dirs.get(&a.session).map(PathBuf::as_path), cwd: a.cwd.as_deref() };
        match verdict(self.owned.contains(&a.session), &a.tool, &a.input, &self.always.rules(&a.session), mode, at) {
            Verdict::Allow => {
                self.log.line("gate", &format!("allowed without asking ({})", mode.key()));
                answer(&a.conn, true, "");
            }
            Verdict::Deny(why) => {
                self.log.line("gate", why);
                answer(&a.conn, false, why);
            }
            Verdict::Ask(reason) => {
                if let Some(why) = &reason {
                    self.log.line("gate", &format!("asks in {} mode: {why}", mode.key()));
                }
                a.reason = reason;
                match match_call(&mut self.calls, &a) {
                    Some(id) => self.ask_screen(a, Some(id)),
                    // its tool_start may still be on its way
                    None => self.unmatched.push((Instant::now() + Duration::from_millis(400), a)),
                }
            }
        }
    }

    fn match_unmatched(&mut self) {
        if self.unmatched.is_empty() {
            return;
        }
        let now = Instant::now();
        for (deadline, a) in std::mem::take(&mut self.unmatched) {
            match match_call(&mut self.calls, &a) {
                Some(id) => self.ask_screen(a, Some(id)),
                None if now >= deadline => self.ask_screen(a, None),
                None => self.unmatched.push((deadline, a)),
            }
        }
    }

    fn ask_screen(&mut self, mut a: Ask, call_id: Option<String>) {
        a.step = call_id.clone();
        self.n_req += 1;
        let request_id = format!("gate-{}", self.n_req);
        let ev = Ev::PermissionRequest {
            session_id: a.session.clone(),
            request_id: request_id.clone(),
            tool_name: a.tool.clone(),
            description: a.input["intent"].as_str().unwrap_or_default().to_string(),
            call_id,
            input: Some(a.input.clone()),
            reason: a.reason.clone(),
        };
        if self.out.emit(ev) {
            self.waiting.insert(request_id, a);
        } else {
            answer(&a.conn, false, CLOSED);
        }
    }

    fn decide(&mut self, request_id: &str, d: PermissionDecision) {
        let Some(a) = self.waiting.remove(request_id) else { return };
        self.log.line("gate", &format!("{request_id} {d:?}"));
        match d {
            PermissionDecision::Deny => answer(&a.conn, false, DENIED),
            PermissionDecision::Allow => answer(&a.conn, true, ""),
            // a call that asked despite the mode can only be allowed once
            PermissionDecision::AllowAlways if a.reason.is_some() => answer(&a.conn, true, ""),
            PermissionDecision::AllowAlways => {
                answer(&a.conn, true, "");
                // only edits and exact commands get a rule; anything else was allowed this once
                let Some(rule) = AlwaysRule::for_call(&a.tool, &a.input) else { return };
                if self.always.add(&a.session, rule) {
                    self.save_rules();
                    let rules = self.always.rules(&a.session);
                    self.out.emit(Ev::AlwaysRules { session_id: a.session.clone(), rules });
                }
                // calls of this session already waiting that the new rule covers
                let book = &self.always;
                let covered: Vec<String> = self.waiting.iter().filter(|(_, w)| w.session == a.session && book.allows(&w.session, &w.tool, &w.input)).map(|(k, _)| k.clone()).collect();
                for k in covered {
                    if let Some(w) = self.waiting.remove(&k) {
                        self.log.line("gate", &format!("{k} allowed by the same rule"));
                        answer(&w.conn, true, "");
                    }
                }
            }
        }
    }

    /// Answers "no" to the waiting calls `pick` selects.
    fn deny_where(&mut self, pick: impl Fn(&Ask) -> bool, why: &str) {
        let keys: Vec<String> = self.waiting.iter().filter(|(_, a)| pick(a)).map(|(k, _)| k.clone()).collect();
        for k in keys {
            if let Some(a) = self.waiting.remove(&k) {
                self.log.line("gate", &format!("{k} denied: {why}"));
                answer(&a.conn, false, why);
            }
        }
    }

    fn deny_session(&mut self, session: &str, why: &str) {
        self.deny_where(|a| a.session == session, why);
        for (deadline, a) in std::mem::take(&mut self.unmatched) {
            if a.session == session {
                answer(&a.conn, false, why);
            } else {
                self.unmatched.push((deadline, a));
            }
        }
    }

    fn save_rules(&self) {
        if let Err(e) = self.always.save() {
            self.log.line("--", &format!("couldn't save approvals.json: {e}"));
        }
    }

    /// Keeps a session within the server's context when the server runs with less than jcode was
    /// configured for.
    fn cap(&mut self, session: &str) {
        let live = self.n_ctx.load(Ordering::Relaxed);
        if live == 0 || live >= self.ctx_written || self.capped.get(session) == Some(&live) {
            return;
        }
        self.capped.insert(session.to_string(), live);
        self.send(&Cmd::SetContextCap { session_id: session.to_string(), max_context_tokens: Some(live as usize) }, true);
    }

    fn on_closed(&mut self) {
        if self.dead {
            return;
        }
        self.dead = true;
        for (_, a) in self.waiting.drain() {
            answer(&a.conn, false, CLOSED);
        }
        let log = tilde(&self.paths.run.join("bridge.log"));
        self.out.emit(Ev::EngineDown { reason: DownReason::Exited, message: format!("jcode stopped unexpectedly. Its log is {log}.") });
        self.inst.stop();
    }

    /// Answers every waiting gate with a no, then stops jcode.
    fn shutdown(&mut self) {
        self.deny_where(|_| true, CLOSED);
        for (_, a) in self.unmatched.drain(..) {
            self.log.line("gate", &format!("{} denied: {CLOSED}", a.tool));
            answer(&a.conn, false, CLOSED);
        }
        self.gates_stop.store(true, Ordering::Relaxed);
        let _ = UnixStream::connect(self.paths.approval_sock());
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
        self.inst.stop();
        let _ = std::fs::remove_file(self.paths.approval_sock());
        self.log.line("--", "jcode stopped");
    }
}

fn tilde(p: &Path) -> String {
    crate::code::tilde(&p.to_string_lossy())
}

fn read_frames(sock: UnixStream, tx: Sender<In>, log: Log) {
    for line in BufReader::with_capacity(1 << 16, sock).split(b'\n') {
        let Ok(line) = line else { break };
        let line = String::from_utf8_lossy(&line);
        if line.trim().is_empty() {
            continue;
        }
        if !line.contains(r#""ev":"runtime_info""#) {
            log.line("<", &line);
        }
        match server_frame(&line) {
            Ok((reply_to, ev)) => {
                if tx.send(In::Frame(reply_to, ev)).is_err() {
                    return;
                }
            }
            Err(e) => log.line("!", &e),
        }
    }
    let _ = tx.send(In::Closed);
}

/// Accepts gate connections and hands each request to the client loop.
fn serve_gates(listener: UnixListener, tx: Sender<In>, stop: Arc<AtomicBool>, log: Log) {
    for conn in listener.incoming() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(conn) = conn else { continue };
        let (tx, log) = (tx.clone(), log.clone());
        let _ = std::thread::Builder::new().name("jcode-gate-ask".into()).spawn(move || {
            let _ = conn.set_read_timeout(Some(Duration::from_secs(10)));
            let mut line = Vec::new();
            let read = BufReader::new((&conn).take(GATE_INPUT_CAP + 64 * 1024)).read_until(b'\n', &mut line);
            let v = read.ok().and_then(|_| serde_json::from_slice::<Value>(&line).ok());
            let Some(v) = v else {
                log.line("gate", "unreadable request: denied");
                answer(&conn, false, "LLM Panel couldn't read this tool call, so it was not run.");
                return;
            };
            let _ = conn.set_read_timeout(None);
            let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
            let cwd = v["cwd"].as_str().filter(|d| Path::new(d).is_absolute()).map(PathBuf::from);
            let ask = Ask { session: s("session_id"), tool: s("tool"), call_id: v["call_id"].as_str().map(String::from), input: v["input"].clone(), cwd, conn, step: None, reason: None };
            if let Err(SendError(In::Ask(a))) = tx.send(In::Ask(ask)) {
                answer(&a.conn, false, CLOSED);
            }
        });
    }
}

// ======================================================================= install

/// Downloads the pinned jcode release into `paths.dist` (checking its size and SHA-256 before
/// unpacking) and writes jcode's settings. `progress` gets a fraction and a line to show.
pub fn install(paths: &Paths, port: u16, cancel: &AtomicBool, progress: &mut dyn FnMut(f32, String)) -> Result<(), String> {
    let mb = |n: u64| n as f64 / 1e6;
    std::fs::create_dir_all(&paths.dir).map_err(|e| format!("Couldn't create {}: {e}", paths.dir.display()))?;
    let work = paths.dir.join(".install");
    let _ = std::fs::remove_dir_all(&work);
    let unpacked = work.join("unpacked");
    std::fs::create_dir_all(&unpacked).map_err(|e| format!("Couldn't create {}: {e}", unpacked.display()))?;
    let result = (|| -> Result<(), String> {
        let tgz = work.join(format!("{EXE}.tar.gz"));
        progress(0.0, format!("Downloading jcode {VERSION} ({:.0} MB)…", mb(ASSET_BYTES)));
        let t0 = Instant::now();
        crate::setup::run_cmd(Command::new("curl").args(["-fL", "-sS", "--retry", "3", "-o"]).arg(&tgz).arg(ASSET_URL), "The jcode download", cancel, || {
            let n = tgz.metadata().map(|m| m.len()).unwrap_or(0);
            let rate = mb(n) / t0.elapsed().as_secs_f64().max(0.5);
            progress((n as f32 / ASSET_BYTES as f32).min(1.0) * 0.9, format!("{:.1} of {:.1} MB  ·  {rate:.1} MB/s", mb(n), mb(ASSET_BYTES)));
        })
        .map_err(|e| if e == crate::setup::CANCELLED { "Install cancelled.".to_string() } else { e })?;
        let got = tgz.metadata().map(|m| m.len()).unwrap_or(0);
        if got != ASSET_BYTES {
            return Err(format!("The download is {got} bytes, not the {ASSET_BYTES} bytes of jcode {VERSION}, so it wasn't used."));
        }
        progress(0.92, "Checking the download…".into());
        crate::setup::verify_sha256(&tgz, ASSET_SHA256, "The jcode download")?;
        progress(0.95, "Unpacking…".into());
        let list = Command::new("tar").arg("-tzf").arg(&tgz).stdin(Stdio::null()).output().map_err(|e| format!("Couldn't run tar: {e}"))?;
        if !list.status.success() {
            return Err(format!("The download isn't a readable archive: {}", crate::setup::tail(&String::from_utf8_lossy(&list.stderr), 300)));
        }
        let names = String::from_utf8_lossy(&list.stdout).into_owned();
        if let Some(bad) = names.lines().find(|n| n.starts_with('/') || Path::new(n).components().any(|c| matches!(c, std::path::Component::ParentDir))) {
            return Err(format!("The archive has an unsafe path ({bad}), so it wasn't unpacked."));
        }
        crate::setup::run_cmd(Command::new("tar").arg("-xzf").arg(&tgz).arg("-C").arg(&unpacked).arg("--no-same-owner"), "Unpacking jcode", cancel, || {})?;
        let src = find_file(&unpacked, EXE, 4).and_then(|p| p.parent().map(Path::to_path_buf)).ok_or("The archive doesn't contain jcode's launcher.")?;
        let is_file = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
        if !is_file(&src.join(format!("{EXE}.bin"))) {
            return Err("The archive doesn't contain jcode's binary.".into());
        }
        // the new release goes in whole, replacing an older one
        let staged = work.join("dist");
        std::fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(&src).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            if is_file(&p) {
                std::fs::rename(&p, staged.join(e.file_name())).map_err(|e| format!("Couldn't move {}: {e}", p.display()))?;
            }
        }
        for name in [EXE.to_string(), format!("{EXE}.bin")] {
            let _ = std::fs::set_permissions(staged.join(name), std::fs::Permissions::from_mode(0o755));
        }
        let old = work.join("old-dist");
        if paths.dist.exists() {
            std::fs::rename(&paths.dist, &old).map_err(|e| format!("Couldn't replace {}: {e}", paths.dist.display()))?;
        }
        std::fs::rename(&staged, &paths.dist).map_err(|e| format!("Couldn't move jcode into {}: {e}", paths.dist.display()))?;
        write_home(paths, 131_072, port)?;
        progress(1.0, "Installed".into());
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn find_file(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    let entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    for e in &entries {
        if e.file_name() == name && std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_file()) {
            return Some(e.path());
        }
    }
    if depth == 0 {
        return None;
    }
    entries.iter().filter(|e| std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_dir())).find_map(|e| find_file(&e.path(), name, depth - 1))
}

// ======================================================================= tests

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lpj-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Splits a hook command line the way a POSIX shell would (quotes and backslashes).
    fn shell_split(s: &str) -> Vec<String> {
        let (mut out, mut cur, mut quote, mut any) = (vec![], String::new(), None::<char>, false);
        let mut it = s.chars();
        while let Some(c) = it.next() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), c) => cur.push(c),
                (None, '\'' | '"') => {
                    quote = Some(c);
                    any = true;
                }
                (None, '\\') => cur.extend(it.next()),
                (None, c) if c.is_whitespace() => {
                    if any || !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                    any = false;
                }
                (None, c) => cur.push(c),
            }
        }
        if any || !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    #[test]
    fn hook_command_survives_odd_paths() {
        for p in ["/home/a/local-llm/jcode/run/llm-panel-gate", "/home/a b/it's [x]/gate"] {
            let cmd = format!("{} {GATE_ARG}", shell_quote(Path::new(p)));
            assert_eq!(shell_split(&cmd), vec![p.to_string(), GATE_ARG.to_string()]);
            assert!(cmd.starts_with('\''), "must not start like a TOML array: {cmd}");
        }
    }

    #[test]
    fn config_has_the_context_and_port() {
        let d = scratch("home");
        let paths = Paths::at(d.clone());
        write_home(&paths, 262_144, 8081).unwrap();
        let cfg = std::fs::read_to_string(paths.home.join("config.toml")).unwrap();
        assert!(cfg.contains("context_window = 262144 "));
        assert!(cfg.contains("base_url = \"http://127.0.0.1:8081/v1\""));
        assert!(cfg.contains("\"todo\"]") && !cfg.contains("profile ="));
        assert!(!cfg.contains('{'), "placeholders left: {cfg}");
        let prompt = || std::fs::read_to_string(paths.home.join("system-prompt.md")).unwrap();
        assert!(prompt() == SYSTEM_PROMPT && prompt().contains("`future_work`"));
        // an earlier prompt of the panel's is brought up to date
        std::fs::write(paths.home.join("system-prompt.md"), OLD_SYSTEM_PROMPTS[0]).unwrap();
        write_home(&paths, 262_144, 8081).unwrap();
        assert_eq!(prompt(), SYSTEM_PROMPT);
        // the user's prompt is kept; the config is the panel's
        std::fs::write(paths.home.join("system-prompt.md"), "mine").unwrap();
        write_home(&paths, 131_072, 8080).unwrap();
        assert_eq!(std::fs::read_to_string(paths.home.join("system-prompt.md")).unwrap(), "mine");
        assert!(std::fs::read_to_string(paths.home.join("config.toml")).unwrap().contains("context_window = 131072 "));
        assert_eq!(std::fs::metadata(&paths.home).unwrap().permissions().mode() & 0o777, 0o700);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn reasoning_is_stripped_from_history() {
        let m = '\u{2063}';
        assert_eq!(strip_reasoning(&format!("*{m}let me look{m}*Fixed it.")), "Fixed it.");
        assert_eq!(strip_reasoning(&format!("A *{m}x{m}* B *{m}y{m}*")), "A  B");
        assert_eq!(strip_reasoning("plain *text*"), "plain *text*");
        assert_eq!(strip_reasoning(&format!("Done.*{m}unfinished")), "Done.");
    }

    /// The verdict in Ask mode, where the folders don't matter.
    fn ask_mode(owned: bool, tool: &str, input: &Value, rules: &[AlwaysRule]) -> Verdict {
        verdict(owned, tool, input, rules, ApprovalMode::Ask, Place { project: None, cwd: None })
    }

    #[test]
    fn policy_asks_for_changes_and_remembers_always() {
        let read = json!({"file_path": "a.rs"});
        assert_eq!(ask_mode(true, "read", &read, &[]), Verdict::Allow);
        assert_eq!(ask_mode(true, "agentgrep", &read, &[]), Verdict::Allow);
        assert_eq!(ask_mode(true, "todo", &json!({}), &[]), Verdict::Allow);
        for t in ["bash", "edit", "write", "apply_patch", "webfetch", "something_new"] {
            assert_eq!(ask_mode(true, t, &json!({}), &[]), Verdict::Ask(None), "{t}");
        }
        assert!(matches!(ask_mode(false, "read", &read, &[]), Verdict::Deny(_)), "other sessions are refused");
        let a: Vec<AlwaysRule> = [("edit", json!({"file_path": "x"})), ("bash", json!({"command": "cargo test"}))].iter().filter_map(|(t, i)| AlwaysRule::for_call(t, i)).collect();
        assert_eq!(ask_mode(true, "write", &json!({}), &a), Verdict::Allow, "edits cover writes and patches");
        assert_eq!(ask_mode(true, "apply_patch", &json!({}), &a), Verdict::Allow);
        assert_eq!(ask_mode(true, "bash", &json!({"command": "cargo test"}), &a), Verdict::Allow);
        assert_eq!(ask_mode(true, "bash", &json!({"command": "cargo test; rm -rf ."}), &a), Verdict::Ask(None), "only the exact command");
        assert_eq!(ask_mode(true, "webfetch", &json!({}), &a), Verdict::Ask(None));
        assert!(matches!(ask_mode(false, "write", &json!({}), &a), Verdict::Deny(_)), "rules don't open other sessions");
    }

    #[test]
    fn review_and_turbo_answer_yes_but_for_the_short_list() {
        let proj = std::env::temp_dir().join(format!("lpj-modes-{}", std::process::id()));
        std::fs::create_dir_all(&proj).unwrap();
        let proj = proj.canonicalize().unwrap();
        let rules = [AlwaysRule::Command { command: "git push".into() }];
        for mode in [ApprovalMode::Review, ApprovalMode::Turbo] {
            let v = |tool: &str, input: Value| verdict(true, tool, &input, &rules, mode, Place { project: Some(&proj), cwd: Some(&proj) });
            assert_eq!(v("bash", json!({"command": "cargo build && rm -rf target"})), Verdict::Allow);
            assert_eq!(v("edit", json!({"file_path": "src/main.rs"})), Verdict::Allow);
            assert_eq!(v("write", json!({"file_path": proj.join("new.txt").to_string_lossy()})), Verdict::Allow);
            assert_eq!(v("read", json!({"file_path": "/etc/hosts"})), Verdict::Allow);
            assert_eq!(v("todo", json!({"update": []})), Verdict::Allow);
            // only jcode's own file and command tools follow the mode: MCP and unknown tools ask
            assert_eq!(v("mcp__pixellab__create_character", json!({"description": "a cat"})), Verdict::Ask(Some("it's a tool from an MCP server (pixellab)".into())));
            assert_eq!(v("webfetch", json!({"url": "https://example.com"})), Verdict::Ask(Some("it isn't one of jcode's own file or command tools".into())));
            assert!(matches!(v("bash", json!({"command": "sudo -n true"})), Verdict::Ask(Some(_))));
            // "Always allow" rules are Ask mode's
            assert!(matches!(v("bash", json!({"command": "git push"})), Verdict::Ask(Some(_))));
            assert!(matches!(v("write", json!({"file_path": "/tmp/elsewhere.txt"})), Verdict::Ask(Some(_))));
            assert!(matches!(verdict(false, "bash", &json!({"command": "ls"}), &[], mode, Place { project: Some(&proj), cwd: None }), Verdict::Deny(_)), "other sessions are still refused");
        }
        // with no folder known, deletes and edits ask
        let v = verdict(true, "write", &json!({"file_path": "a.txt"}), &[], ApprovalMode::Turbo, Place { project: None, cwd: None });
        assert!(matches!(v, Verdict::Ask(Some(_))));
        // Ask mode is unchanged: an MCP tool asks there as any other tool does, without a reason
        let v = verdict(true, "mcp__blender__execute_blender_code", &json!({}), &[], ApprovalMode::Ask, Place { project: Some(&proj), cwd: None });
        assert_eq!(v, Verdict::Ask(None));
        assert_eq!(ApprovalMode::from_key("turbo"), ApprovalMode::Turbo);
        assert_eq!(ApprovalMode::from_key("yolo"), ApprovalMode::Ask, "unknown modes are Ask");
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn real_frames_become_events() {
        let ev = |s: &str| server_frame(s).unwrap().1;
        assert_eq!(ev(r#"{"v":1,"ev":"tool_start","session_id":"s","call_id":"c1","name":"edit"}"#), Ev::ToolStart { session_id: "s".into(), call_id: "c1".into(), name: "edit".into() });
        let Ev::TokenUsage { input, output, prompt_tokens, cache_read_input, effective_budget, .. } =
            ev(r#"{"v":1,"ev":"token_usage","session_id":"s","input":120,"output":30,"prompt_tokens":44000,"cache_read_input":43800,"effective_budget":262144}"#)
        else {
            panic!()
        };
        assert_eq!((input, output, prompt_tokens, cache_read_input, effective_budget), (120, 30, Some(44000), Some(43800), Some(262144)));
        let Ev::ModelInfo { reasoning_effort, .. } = ev(r#"{"v":1,"ev":"model_info","session_id":"s","provider":"local","model":"qwen4-unbound","reasoning_effort":"none"}"#) else {
            panic!()
        };
        assert_eq!(reasoning_effort.as_deref(), Some("none"));
        let Ev::TodoState { state, .. } = ev(
            r#"{"v":1,"reply_to":7,"ev":"todo_state","session_id":"s","state":{"todos":[{"content":"Fix","status":"completed","priority":"high","id":"1"},{"content":"Test","status":"in_progress","priority":"low","id":"2"}],"plan":{},"goals":[]}}"#,
        ) else {
            panic!()
        };
        assert_eq!(state.todos.len(), 2);
        assert_eq!((state.todos[1].content.as_str(), state.todos[1].status.as_str()), ("Test", "in_progress"));
        assert_eq!(ev(r#"{"v":1,"ev":"runtime_info","session_id":"s","info":{}}"#), Ev::Unknown);
        let (r, e) = server_frame(r#"{"v":1,"reply_to":3,"ev":"error","code":"invalid_request","message":"no"}"#).unwrap();
        assert_eq!(r, Some(3));
        assert!(matches!(e, Ev::Error { .. }));
    }

    #[test]
    fn commands_jcode_needs_serialize() {
        let f = |c: Cmd| serde_json::from_str::<Value>(&client_frame(5, &c)).unwrap();
        let v = f(Cmd::SetReasoningEffort { session_id: "s".into(), effort: "none".into() });
        assert_eq!((v["req"].as_str(), v["effort"].as_str(), v["id"].as_u64()), (Some("set_reasoning_effort"), Some("none"), Some(5)));
        let v = f(Cmd::SetContextCap { session_id: "s".into(), max_context_tokens: Some(131072) });
        assert_eq!((v["req"].as_str(), v["max_context_tokens"].as_u64()), (Some("set_context_cap"), Some(131072)));
        assert_eq!(f(Cmd::GetTodoState { session_id: "s".into() })["req"], "get_todo_state");
        assert_eq!(f(Cmd::Rewind { session_id: "s".into(), message_index: 4 })["message_index"], 4);
    }

    fn ask(session: &str, tool: &str, call_id: Option<&str>, input: Value) -> Ask {
        let (a, _b) = UnixStream::pair().unwrap();
        Ask { conn: a, session: session.into(), tool: tool.into(), call_id: call_id.map(String::from), input, cwd: None, step: None, reason: None }
    }

    #[test]
    fn gate_requests_find_their_tool_call() {
        let mut calls = vec![
            Call { id: "c1".into(), session: "s".into(), name: "bash".into(), raw: r#"{"command":"ls"}"#.into(), gated: false },
            Call { id: "c2".into(), session: "s".into(), name: "bash".into(), raw: r#"{"command":"pwd"}"#.into(), gated: false },
            Call { id: "c3".into(), session: "t".into(), name: "edit".into(), raw: String::new(), gated: false },
        ];
        let pick = |calls: &mut Vec<Call>, a: &Ask| match_call(calls, a);
        assert_eq!(pick(&mut calls, &ask("s", "bash", None, json!({"command": "pwd"}))).as_deref(), Some("c2"), "same input wins");
        assert_eq!(pick(&mut calls, &ask("s", "bash", None, json!({"command": "other"}))).as_deref(), Some("c1"), "else the oldest unmatched");
        assert_eq!(pick(&mut calls, &ask("s", "bash", None, json!({}))), None, "all matched");
        assert_eq!(pick(&mut calls, &ask("t", "edit", Some("c3"), json!({}))).as_deref(), Some("c3"));
        assert_eq!(pick(&mut calls, &ask("s", "edit", None, json!({}))), None, "other sessions' calls aren't taken");
    }

    #[test]
    fn self_test_rejects_gates_that_fail_open() {
        let d = scratch("selftest");
        let sh = Path::new("/bin/sh");
        assert!(self_test(Path::new("/nonexistent/gate"), &[], &[], &d).is_err(), "missing program");
        assert!(self_test(Path::new("/bin/true"), &[], &[], &d).unwrap_err().contains("instead of 2"), "always allows");
        assert!(self_test(Path::new("/bin/false"), &[], &[], &d).is_err(), "exit 1 counts as allow in jcode");
        assert!(self_test(sh, &["-c", "exit 2"], &[], &d).unwrap_err().contains("approvals wouldn't work"), "never allows");
        let _ = std::fs::remove_dir_all(d);
    }

    /// Not a test on its own: the gate, when `self_test_accepts_the_real_gate` runs this test
    /// binary as the gate program.
    #[test]
    fn gate_child() {
        if std::env::var_os("LLM_PANEL_TEST_GATE_CHILD").is_some() {
            gate_main();
        }
    }

    #[test]
    fn self_test_accepts_the_real_gate() {
        let d = scratch("realgate");
        let me = std::env::current_exe().unwrap();
        let args = ["--exact", "jcode::tests::gate_child", "--test-threads=1", "--nocapture"];
        self_test(&me, &args, &[("LLM_PANEL_TEST_GATE_CHILD", "1")], &d).unwrap();
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn answers_reach_the_gate() {
        let (a, b) = UnixStream::pair().unwrap();
        answer(&a, false, "nope");
        let mut line = String::new();
        BufReader::new(&b).read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!((v["decision"].as_str(), v["reason"].as_str()), (Some("deny"), Some("nope")));
        answer(&a, true, "");
        line.clear();
        BufReader::new(&b).read_line(&mut line).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["decision"], "allow");
    }

    #[test]
    fn rules_are_kept_per_session_and_can_be_taken_back() {
        let d = scratch("rules");
        let path = d.join("approvals.json");
        let (mut book, why) = RuleBook::load(path.clone());
        assert!(why.is_none() && book.rules("s1").is_empty(), "no file: no rules");
        let cmd = AlwaysRule::Command { command: "cargo test".into() };
        assert!(book.add("s1", AlwaysRule::Edits) && book.add("s1", cmd.clone()));
        assert!(!book.add("s1", AlwaysRule::Edits), "once");
        book.save().unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        // a restart brings them back, for that session only
        let (mut book, why) = RuleBook::load(path.clone());
        assert!(why.is_none());
        assert_eq!(book.rules("s1"), vec![AlwaysRule::Edits, cmd.clone()]);
        assert!(book.rules("s2").is_empty(), "a new session starts with none");
        assert!(book.allows("s1", "write", &json!({})) && !book.allows("s2", "write", &json!({})));
        assert!(book.revoke("s1", &AlwaysRule::Edits) && !book.revoke("s1", &AlwaysRule::Edits));
        book.save().unwrap();
        let (book, _) = RuleBook::load(path.clone());
        assert_eq!(book.rules("s1"), vec![cmd.clone()]);
        assert!(!book.allows("s1", "edit", &json!({})));
        // a file that can't be trusted counts as no rules
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        let (book, why) = RuleBook::load(path.clone());
        assert!(why.is_some() && book.rules("s1").is_empty(), "writable by others");
        for bad in ["{", r#"{"version":2,"sessions":{}}"#, r#"{"version":1,"sessions":{"s1":[{"kind":"tool","name":"webfetch"}]}}"#] {
            std::fs::remove_file(&path).unwrap();
            std::fs::write(&path, bad).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
            let (book, why) = RuleBook::load(path.clone());
            assert!(why.is_some() && book.rules("s1").is_empty(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_gate_is_linked_or_copied_once() {
        let exe = std::fs::metadata("/proc/self/exe").unwrap();
        // next to this test binary: the same disk, so a hard link
        let here = std::env::current_exe().unwrap().parent().unwrap().join(format!("lpj-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&here);
        let (gate, how) = gate_program(&here).unwrap();
        assert_eq!(how, GateHow::Linked);
        let g = std::fs::metadata(&gate).unwrap();
        assert_eq!((g.dev(), g.ino()), (exe.dev(), exe.ino()));
        assert_eq!(gate_program(&here).unwrap().1, GateHow::Same);
        assert_eq!(std::fs::metadata(&here).unwrap().permissions().mode() & 0o777, 0o700);
        let _ = std::fs::remove_dir_all(&here);
        // elsewhere when the disk differs (or links aren't allowed): a copy, made once
        let d = scratch("gate");
        let (gate, how) = gate_program(&d).unwrap();
        if how == GateHow::Linked {
            let _ = std::fs::remove_dir_all(d);
            return; // the temp folder is on the same disk here: nothing more to see
        }
        assert!(matches!(how, GateHow::Cloned | GateHow::Copied), "{how:?}");
        assert_eq!(std::fs::read(&gate).unwrap().len() as u64, exe.len());
        assert_eq!(std::fs::metadata(&gate).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(gate_program(&d).unwrap().1, GateHow::Kept, "the copy is reused");
        // a changed copy is replaced
        std::fs::OpenOptions::new().append(true).open(&gate).unwrap().write_all(b"x").unwrap();
        assert!(matches!(gate_program(&d).unwrap().1, GateHow::Cloned | GateHow::Copied));
        assert_eq!(std::fs::read(&gate).unwrap().len() as u64, exe.len());
        // so is one others could change
        std::fs::set_permissions(&gate, std::fs::Permissions::from_mode(0o770)).unwrap();
        assert!(matches!(gate_program(&d).unwrap().1, GateHow::Cloned | GateHow::Copied));
        // and one whose record was tampered with
        std::fs::write(d.join("llm-panel-gate.stamp"), "1 2 3 4 5 6 7\n1 2 3 4 5 6 7\n").unwrap();
        assert!(matches!(gate_program(&d).unwrap().1, GateHow::Cloned | GateHow::Copied));
        assert_eq!(gate_program(&d).unwrap().1, GateHow::Kept);
        let _ = std::fs::remove_dir_all(d);
    }
}
