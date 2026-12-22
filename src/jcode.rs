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
//! **MCP.** Before each session is created or attached, [`Live::prepare_session`] writes jcode's
//! `mcp.json` with the servers set up in LLM Panel ([`crate::mcp`]) and the project's own servers
//! the user allowed, and the gate applies the session's mode to their tools ([`mcp_check`]). jcode
//! is told not to read a project's own MCP files ([`PROJECT_SWITCH`], LLM Panel's build of jcode);
//! with a jcode that can't skip them, a project opens only when all its servers are allowed.
//!
//! [`install`] installs LLM Panel's build of jcode when a copy comes with LLM Panel ([`bundled`]),
//! checking it against its BUILD-INFO; otherwise it downloads the pinned release and checks its
//! size and SHA-256 before unpacking it.
use crate::agent::{AlwaysRule, ApprovalMode, Backend, Cmd, DownReason, Emitter, Ev, HistoryMessage, Link, PermissionDecision, QuestionKind, client_frame, hello_frame, server_frame};
use crate::plan;
use crate::mcp::Origin;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use crate::platform::ipc::{Listener, Stream};
use crate::platform::{self, Sig};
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
/// LLM Panel's build of jcode for Windows: the program, and the bridge to its API. jcode's
/// `api-bridge` subcommand is Unix-only, so on Windows the panel starts jcode's daemon and the
/// bridge itself ([`Instance::launch`]).
const WIN_EXE: &str = "jcode.exe";
const WIN_BRIDGE: &str = "jcode-harness-api-bridge.exe";
/// The SHA-256 of the two files of LLM Panel's build of jcode, comma-separated in the order of
/// [`dist_files`], when the bundle's build of LLM Panel was given them (`packaging/windows`): the
/// files beside it are checked against these before they are installed, as well as against
/// their BUILD-INFO.
const BUILD_SUMS: Option<&str> = option_env!("LLM_PANEL_JCODE_SHA256");
/// Set on jcode: it doesn't read a project's own MCP files. Only LLM Panel's build of jcode
/// (`packaging/jcode`) has it; [`project_switch_works`] checks.
const PROJECT_SWITCH: &str = "JCODE_DISABLE_PROJECT_MCP";
/// On every process of an MCP server jcode starts.
const MCP_CHILD_ENV: &str = "JCODE_MCP_CHILD";
/// LLM Panel's subcommand that is jcode's `pre_tool` hook.
pub const GATE_ARG: &str = "jcode-gate";
/// LLM Panel's subcommand that cleans up after a jcode whose panel died ([`reaper_main`]).
pub const REAPER_ARG: &str = "jcode-reaper";
/// Test only: makes the gate self-test check a program that always allows (`/bin/true`;
/// `cmd /d /c exit 0` on Windows), so jcode must refuse to start. It can only stop jcode from
/// starting.
const BROKEN_GATE_ENV: &str = "LLM_PANEL_TEST_BROKEN_GATE";
/// The approval socket the gate asks.
const APPROVAL_ENV: &str = "LLM_PANEL_APPROVAL_SOCK";
/// `<panel pid>:<instance>` on every process of a jcode the panel started (the agent's commands
/// inherit it), so leftovers of a panel that died can be found.
const OWNER_ENV: &str = "LLM_PANEL_JCODE";
/// Optional: a file that gets every frame and gate decision, for debugging.
const LOG_ENV: &str = "LLM_PANEL_JCODE_LOG";
/// How long jcode waits for the gate: a year, far longer than the gate waits for the user
/// ([`ANSWER_WAIT`]), because jcode runs the call when its hook times out.
const HOOK_TIMEOUT_MS: &str = "31536000000";
/// How long the gate waits for the user's answer before it says no itself, long before jcode would
/// let the call run: a card nobody answers never lets a call through.
const ANSWER_WAIT: Duration = Duration::from_secs(24 * 3600);
/// How often the panel looks at the gate while jcode runs ([`Live::check_gate`]).
const GATE_CHECK: Duration = Duration::from_millis(250);
/// Told to the model when the card waited that long.
const NO_ANSWER: &str = "Nobody answered the approval card for a day, so this tool call was not run.";
/// Largest tool input the gate reads (a `write` carries the whole file).
const GATE_INPUT_CAP: u64 = 64 << 20;
const ANSWER_CAP: u64 = 64 << 10;
/// From LLM Panel's environment, only these reach jcode (and the shell commands the agent runs).
/// The desktop session's (the displays, the session bus, the kind of session and desktop) let
/// the agent's commands open windows and browsers and reach desktop services, as from the user's
/// own terminal; none of them touches jcode's settings or the gate.
const KEEP_ENV: [&str; 19] = [
    "HOME",
    "PATH",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
];
/// The same on Windows, where programs need more of it to run at all (an empty environment
/// breaks the C runtime's temp files, Winsock and many tools).
const KEEP_ENV_WINDOWS: [&str; 26] = [
    "HOME",
    "PATH",
    "PATHEXT",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "CARGO_HOME",
    "RUSTUP_HOME",
];
/// The part of LLM Panel's environment jcode and its helpers get.
pub fn kept_env() -> impl Iterator<Item = (&'static str, std::ffi::OsString)> {
    let keep: &'static [&'static str] = if platform::WINDOWS { &KEEP_ENV_WINDOWS } else { &KEEP_ENV };
    keep.iter().filter_map(|k| std::env::var_os(k).map(|v| (*k, v)))
}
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
enabled = ["read", "write", "edit", "apply_patch", "bash", "agentgrep", "todo", "mcp"]
mcp_tools = "eager"               # each MCP server's tools offered by name (the servers set up in LLM Panel)
codemode = false
auto_background_timeout_ms = 0    # keep long commands in the foreground

[agents]
memory_sidecar_enabled = false    # no extra model calls to learn memories; LLM Panel's memory note is used instead

[provider]
default_provider = "local"
default_model = "qwen4-unbound"

[providers.local]
type = "openai-compatible"
base_url = "http://127.0.0.1:{PORT}/v1"
auth = "none"
requires_api_key = false
default_model = "qwen4-unbound"
supports_reasoning_effort = true    # Think's levels: reasoning effort none / low / high / max

[[providers.local.models]]
id = "qwen4-unbound"
context_window = {CTX}               # the model server's context size, never more
input = ["text", "image"]
reasoning_effort = "high"           # Think's default level
"#;

/// Replaces jcode's built-in prompt (which tells it to commit as it goes). Written if missing, or
/// over one of LLM Panel's earlier versions; a prompt the user changed is theirs.
const SYSTEM_PROMPT: &str = "You are jcode, a coding agent working in the user's project on their own computer.

- Read the relevant files before changing them, and make the smallest change that does the job.
- After changing code, run the project's tests or build, and fix what you broke.
- Do not commit, push or delete files unless the user asks.
- If a tool call is denied, do not try to get the same effect another way.
- When a todo call marks the last open item done, include `future_work` in that same call: `[]` if nothing is left.
- Tools named `mcp__<server>__<tool>` come from MCP servers the user set up in LLM Panel: use them when they fit the task. Don't connect, reload or install MCP servers yourself.
- Answer briefly and plainly: what you changed and what you checked.
";
/// Earlier versions of [`SYSTEM_PROMPT`]: replaced by it.
const OLD_SYSTEM_PROMPTS: [&str; 2] = [
    "You are jcode, a coding agent working in the user's project on their own computer.

- Read the relevant files before changing them, and make the smallest change that does the job.
- After changing code, run the project's tests or build, and fix what you broke.
- Do not commit, push or delete files unless the user asks.
- If a tool call is denied, do not try to get the same effect another way.
- When a todo call marks the last open item done, include `future_work` in that same call: `[]` if nothing is left. Without it the call fails.
- Answer briefly and plainly: what you changed and what you checked.
",
    "You are jcode, a coding agent working in the user's project on their own computer.

- Read the relevant files before changing them, and make the smallest change that does the job.
- After changing code, run the project's tests or build, and fix what you broke.
- Do not commit, push or delete files unless the user asks.
- If a tool call is denied, do not try to get the same effect another way.
- Answer briefly and plainly: what you changed and what you checked.
",
];

// ======================================================================= paths

/// Where LLM Panel keeps jcode: `~/local-llm/jcode/{dist,home,run}`.
#[derive(Clone, Debug)]
pub struct Paths {
    pub dir: PathBuf,
    /// The release: launcher script and binary.
    pub dist: PathBuf,
    /// `JCODE_HOME`: settings, sessions, logs.
    pub home: PathBuf,
    /// The runtime folder: the gate's self-test socket.
    pub run: PathBuf,
    /// `JCODE_RUNTIME_DIR`: jcode's sockets and the approval socket. The runtime folder on Linux;
    /// on Windows a folder in it with a name no one can guess, made at each start: a socket path
    /// names a pipe there, and jcode joins a pipe whose name another program took first.
    pub socks: PathBuf,
}

impl Paths {
    pub fn new() -> Paths {
        Paths::at(crate::store::root().join("jcode"))
    }

    pub fn at(dir: PathBuf) -> Paths {
        let run = short_run_dir(dir.join("run"));
        let socks = if platform::WINDOWS { run.join(format!("s-{:016x}", fastrand::u64(..))) } else { run.clone() };
        Paths { dist: dir.join("dist"), home: dir.join("home"), run, socks, dir }
    }

    pub fn exe(&self) -> PathBuf {
        let [exe, _] = dist_files();
        self.dist.join(exe)
    }

    /// The bridge to jcode's API (Windows only: on Linux jcode runs it itself).
    fn bridge(&self) -> PathBuf {
        self.dist.join(WIN_BRIDGE)
    }

    pub fn installed(&self) -> bool {
        let x = |p: PathBuf| p.metadata().is_ok_and(|m| m.is_file() && platform::fs::is_executable(&m));
        dist_files().into_iter().all(|f| x(self.dist.join(f)))
    }

    fn api_sock(&self) -> PathBuf {
        self.socks.join("jcode-api.sock")
    }
    fn daemon_sock(&self) -> PathBuf {
        self.socks.join("jcode.sock")
    }
    fn approval_sock(&self) -> PathBuf {
        self.socks.join("approval.sock")
    }
    /// Where LLM Panel's own MCP server asks the panel ([`plan::SOCK_ENV`] overrides it).
    fn plan_sock(&self) -> PathBuf {
        std::env::var_os(plan::SOCK_ENV).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| self.socks.join("plan.sock"))
    }
}

/// The two files of an installed jcode in `dist/`, the program first: the release's launcher
/// and its binary on Linux, [`WIN_EXE`] and [`WIN_BRIDGE`] on Windows.
fn dist_files() -> [String; 2] {
    if platform::WINDOWS { [WIN_EXE.into(), WIN_BRIDGE.into()] } else { [EXE.into(), format!("{EXE}.bin")] }
}

/// Unix socket paths must fit in 108 bytes: with a long home folder the sockets go to the
/// runtime folder instead.
fn short_run_dir(preferred: PathBuf) -> PathBuf {
    if platform::ipc::path_fits(&preferred.join("jcode-debug.sock")) {
        return preferred;
    }
    let uid = platform::user::id();
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(format!("llm-panel-jcode-{uid}"))
}

fn private_dir(p: &Path) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(|e| format!("Couldn't create {}: {e}", p.display()))?;
    platform::fs::set_mode(p, 0o700).map_err(|e| format!("Couldn't secure {}: {e}", p.display()))
}

/// Writes jcode's settings for a server on `port` with a `ctx`-token context, the system prompt if
/// it's missing or an earlier one of LLM Panel's, and the telemetry opt-out if it's missing.
pub fn write_home(paths: &Paths, ctx: u64, port: u16) -> Result<(), String> {
    private_dir(&paths.home)?;
    private_dir(&paths.run)?;
    private_dir(&paths.socks)?;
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
    // a gate killed by a signal would count as "allow": the catchable ones become a "no"
    platform::signals::exit_on_signals(2);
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
    ask_and_wait(Path::new(&sock), &ask, ANSWER_WAIT)
}

/// Asks LLM Panel on the approval socket `sock` and waits for the answer, `wait` at most: after
/// that it's a "no".
fn ask_and_wait(sock: &Path, ask: &Value, wait: Duration) -> Result<(), String> {
    let closed = |why: String| format!("Approval isn't available, so this tool call was not run ({why}).");
    let mut s = Stream::connect(sock).map_err(|e| closed(format!("LLM Panel isn't answering: {e}")))?;
    s.set_read_timeout(Some(wait)).map_err(|e| closed(format!("couldn't wait for LLM Panel: {e}")))?;
    s.write_all(format!("{ask}\n").as_bytes()).map_err(|e| closed(format!("couldn't ask LLM Panel: {e}")))?;
    let mut answer = String::new();
    BufReader::new(s.take(ANSWER_CAP)).read_line(&mut answer).map_err(|e| match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => NO_ANSWER.to_string(),
        _ => closed(format!("no answer from LLM Panel: {e}")),
    })?;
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
        let mut child = platform::command(program)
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
        let l = Listener::bind(&sock).map_err(|e| format!("couldn't open the test socket: {e}"))?;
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
        let _ = Stream::connect(&sock);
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

use platform::fs::Stamp;

/// The program jcode runs as the hook: this very executable, in `dir`, so replacing or deleting
/// LLM Panel's binary while jcode runs can't make the hook disappear (a hook that can't start
/// counts as "allow"). A hard link when the disk allows it, else a reflink, else a copy; a copy
/// is reused at the next start while it and this binary are both unchanged, so the 25 MB copy is
/// made once per LLM Panel version, not at every start.
fn gate_program(dir: &Path) -> Result<(PathBuf, GateHow), String> {
    let fail = |e: std::io::Error| format!("Couldn't set up the approval gate: {e}");
    private_dir(dir)?;
    let dst = dir.join(format!("llm-panel-gate{}", std::env::consts::EXE_SUFFIX));
    if dst.to_str().is_none() {
        return Err(format!("The approval gate's path isn't valid text: {}", dst.display()));
    }
    let stamp_file = dir.join("llm-panel-gate.stamp");
    // the binary this process runs, even after it was replaced or deleted on disk
    let me = Stamp::at(&platform::fs::self_exe(), true).map_err(fail)?;
    if let Ok(g) = std::fs::symlink_metadata(&dst) {
        let gs = Stamp::at(&dst, false).ok();
        if g.is_file() && gs.is_some_and(|gs| gs.same_file(&me)) {
            return Ok((dst, GateHow::Same));
        }
        let ours = g.is_file() && platform::fs::private_executable(&dst, &g);
        let stamps: Vec<Option<Stamp>> = std::fs::read_to_string(&stamp_file).unwrap_or_default().lines().map(Stamp::parse).collect();
        if ours && gs.is_some() && stamps == [Some(me), gs] {
            return Ok((dst, GateHow::Kept));
        }
    }
    let _ = std::fs::remove_file(&stamp_file);
    // made next to it, then moved into place in one step
    let tmp = dir.join(format!(".llm-panel-gate.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let how = if platform::fs::link_self(&tmp, &me) {
        GateHow::Linked
    } else if clone_self(&tmp) {
        GateHow::Cloned
    } else {
        std::fs::copy(platform::fs::self_exe(), &tmp).map_err(fail)?;
        GateHow::Copied
    };
    if how != GateHow::Linked {
        // (a hard link is LLM Panel's own file: its permissions stay)
        platform::fs::set_mode(&tmp, 0o700).map_err(fail)?;
    }
    std::fs::rename(&tmp, &dst).map_err(fail)?;
    if how != GateHow::Linked {
        let g = Stamp::at(&dst, false).map_err(fail)?;
        std::fs::write(&stamp_file, format!("{}\n{}\n", me.line(), g.line())).map_err(fail)?;
    }
    Ok((dst, how))
}

/// A copy at `dst` of the binary this process runs that shares its data on disk (a reflink, on
/// btrfs or XFS), so nothing is copied. False where the file system can't.
fn clone_self(dst: &Path) -> bool {
    let Ok(src) = std::fs::File::open(platform::fs::self_exe()) else { return false };
    let Ok(out) = platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o700).open(dst) else { return false };
    let ok = platform::fs::reflink(&src, &out);
    drop(out);
    if !ok {
        let _ = std::fs::remove_file(dst);
    }
    ok
}

/// What must stay as it is about the gate while jcode runs: its file (not another put in its
/// place), size, modification time and mode. Not its change time, which a hard link to the same
/// binary coming or going also moves (a rebuild of LLM Panel).
#[derive(Debug)]
struct GateMark {
    file: Stamp,
    size: u64,
    mtime: (i64, i64),
    mode: u32,
}

impl GateMark {
    /// The gate at `p` as it is now; `None` if it's gone.
    fn of(p: &Path) -> Option<GateMark> {
        let m = std::fs::symlink_metadata(p).ok()?;
        let (size, mtime, _, _) = platform::fs::change_marks(&m);
        Some(GateMark { file: Stamp::at(p, false).ok()?, size, mtime, mode: platform::fs::mode(&m) })
    }

    fn same(&self, now: &GateMark) -> bool {
        self.file.same_file(&now.file) && (self.size, self.mtime, self.mode) == (now.size, now.mtime, now.mode)
    }
}

/// `p` quoted for jcode's shell-style hook command line (it's run directly, without a shell).
fn shell_quote(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"))
}

/// `llm-panel jcode-reaper <instance>`: started with each jcode, it waits on a pipe that only LLM
/// Panel writes to. The pipe closes when LLM Panel stops jcode, or dies in any way (even SIGKILL);
/// then it kills whatever of that jcode is still running: the daemon is the bridge's child, so
/// nothing else would stop it and the commands it runs. Told to stop (`pkill llm-panel` reaches it
/// too), it cleans up first. Never returns.
pub fn reaper_main(owner: &str) -> ! {
    platform::signals::wait_for_stdin_eof_or_stop();
    if !owner.is_empty() {
        sweep(owner);
    }
    std::process::exit(0)
}

/// Kills every process tagged with this instance (SIGTERM, then SIGKILL), but an app the desktop
/// started ([`LAUNCHED_ENV`]). Returns how many.
fn sweep(owner: &str) -> usize {
    let tagged = || procs().into_iter().filter(|p| env_value(p.pid, OWNER_ENV).as_deref() == Some(owner) && !desktop_app(p.pid)).map(|p| p.pid).collect::<Vec<i32>>();
    let mut most = 0;
    for sig in [Sig::Term, Sig::Kill, Sig::Kill] {
        let pids = tagged();
        if pids.is_empty() {
            break;
        }
        most = most.max(pids.len());
        for p in pids {
            platform::proc::signal(p, sig);
        }
        wait_until(Duration::from_millis(800), || tagged().is_empty());
    }
    most
}

// ======================================================================= processes

use platform::proc::{Proc, env_value, procs, running};

fn is_gate(pid: i32) -> bool {
    platform::proc::cmdline(pid).is_some_and(|c| c.split(|b| *b == 0).nth(1) == Some(GATE_ARG.as_bytes()))
}

/// Set by the desktop's app launcher (GLib's, behind `xdg-open` and `gio open` on GNOME and its
/// kin) on the app it starts, and so on what that app starts.
const LAUNCHED_ENV: &str = "GIO_LAUNCHED_DESKTOP_FILE";

/// An app the desktop started, a browser or an editor the agent opened for the user: it is the
/// user's, so it outlives jcode and LLM Panel though it carries jcode's tag.
fn desktop_app(pid: i32) -> bool {
    env_value(pid, LAUNCHED_ENV).is_some()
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

/// The tag LLM Panel's own helper processes carry (a Check of an MCP server): the next LLM Panel
/// kills any that a crashed one left behind ([`reap_strays`]).
pub fn helper_tag() -> (&'static str, String) {
    (OWNER_ENV, format!("{}:helper", std::process::id()))
}

/// Kills what jcodes started by panels that have since died left behind (their daemon, commands),
/// but apps the desktop started.
fn reap_strays() -> usize {
    let me = std::process::id() as i32;
    let mut n = 0;
    for p in procs() {
        let Some(owner) = env_value(p.pid, OWNER_ENV) else { continue };
        let panel: i32 = owner.split(':').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        if panel != me && !running(panel) && !desktop_app(p.pid) {
            platform::proc::signal(p.pid, Sig::Kill);
            n += 1;
        }
    }
    n
}

/// The environment jcode's daemon gets (on Linux through the bridge, which starts it): only
/// [`kept_env`] of LLM Panel's own, then jcode's settings, the approval hook and the owner tag. It
/// is the whole environment (the commands are started with it after `env_clear`), so nothing that
/// turns hooks off (`JCODE_HOOKS_DISABLED`) can come in from LLM Panel's.
fn jcode_env(paths: &Paths, hook: &str, owner: &str) -> Vec<(&'static str, std::ffi::OsString)> {
    let mut env: Vec<(&'static str, std::ffi::OsString)> = kept_env().collect();
    let mut set = |k: &'static str, v: &dyn AsRef<std::ffi::OsStr>| env.push((k, v.as_ref().to_os_string()));
    set("JCODE_HOME", &paths.home);
    set("JCODE_RUNTIME_DIR", &paths.socks);
    set("JCODE_API_SOCKET", &paths.api_sock());
    set("JCODE_SOCKET", &paths.daemon_sock());
    set("JCODE_NO_AUTO_UPDATE", &"1");
    set("JCODE_NO_TELEMETRY", &"1");
    set("DO_NOT_TRACK", &"1");
    // no MCP servers from Claude Code's settings (.claude.json and .claude/mcp.json, which
    // jcode reads from JCODE_HOME/external/ while JCODE_HOME is set): other apps' servers,
    // some of them paid services
    set("JCODE_DISABLE_CLAUDE_MCP", &"1");
    // LLM Panel's jcode (packaging/jcode): a project's own MCP files are never read by
    // jcode; LLM Panel asks the user and passes the allowed servers in JCODE_HOME/mcp.json
    set(PROJECT_SWITCH, &"1");
    // and a last todo completed without future_work counts as future_work: [] (the local
    // model often leaves it out, and stock jcode then refuses the completion forever)
    set("JCODE_OPTIONAL_FUTURE_WORK", &"1");
    // jcode runs `git status` and `git diff` in the project, which rewrite the repo's index
    // (its cache of file times); with these git only reads it, and prints the same
    set("GIT_OPTIONAL_LOCKS", &"0");
    set("GIT_CONFIG_COUNT", &"2");
    set("GIT_CONFIG_KEY_0", &"diff.autoRefreshIndex");
    set("GIT_CONFIG_VALUE_0", &"false");
    // a bare repository inside the project (say a committed `fixtures/x.git`) isn't used unless
    // it's named with --git-dir: its own settings could run programs from `git log` or `git
    // status`, even in Plan mode
    set("GIT_CONFIG_KEY_1", &"safe.bareRepository");
    set("GIT_CONFIG_VALUE_1", &"explicit");
    set("JCODE_HOOK_PRE_TOOL", &hook);
    set("JCODE_HOOK_PRE_TOOL_TIMEOUT_MS", &HOOK_TIMEOUT_MS);
    set(APPROVAL_ENV, &paths.approval_sock());
    set(OWNER_ENV, &owner);
    // The daemon runs in a session of its own, so if LLM Panel and the reaper are both
    // killed nothing would stop it. As a "temporary server" with this process as its owner
    // it notices within about 10 seconds and exits (sessions are kept). The idle limit is
    // jcode's usual 5 minutes without clients.
    set("JCODE_TEMP_SERVER", &"1");
    set("JCODE_SERVER_OWNER_PID", &std::process::id().to_string());
    set("JCODE_TEMP_SERVER_IDLE_SECS", &"300");
    if platform::WINDOWS {
        // what `api-bridge` adds when it starts the daemon on Linux
        set("JCODE_DEFERRED_AUTH_BOOTSTRAP", &"1");
    }
    env
}

/// One running jcode: the bridge this panel spawned, and the daemon (on Linux the bridge's
/// child, on Windows the panel's).
struct Instance {
    paths: Paths,
    bridge: Option<Child>,
    /// The daemon, on Windows (on Linux the bridge starts it).
    daemon: Option<Child>,
    /// Cleans up if this panel dies; told to finish by closing its stdin. (Linux: on Windows the
    /// job jcode runs in does that.)
    reaper: Option<Child>,
    owner: String,
}

/// Waits until `sock` takes connections while `child` runs: at most 30 s, or 120 s on Windows,
/// where jcode allows its own daemon that long (its start can take a minute on a slow PC).
fn wait_for_socket(child: &mut Child, sock: &Path, log: &Path, what: &str) -> Result<(), String> {
    let limit = if platform::WINDOWS { 120 } else { 30 };
    let t0 = Instant::now();
    loop {
        if let Ok(Some(st)) = child.try_wait() {
            let tail = std::fs::read_to_string(log).map(|s| crate::setup::tail(&s, 400)).unwrap_or_default();
            return Err(format!("{what} exited as it started ({st}). {tail}"));
        }
        if Stream::connect(sock).is_ok() {
            return Ok(());
        }
        if t0.elapsed() > Duration::from_secs(limit) {
            return Err(format!("{what} didn't open its socket within {limit} seconds."));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Instance {
    /// Starts jcode with `hook` as its pre_tool hook; `program` is LLM Panel's own binary (for the
    /// reaper).
    fn launch(paths: &Paths, hook: &str, program: &Path) -> Result<Instance, String> {
        for name in ["jcode-api.sock", "jcode.sock", "jcode-debug.sock", "jcode.sock.hash"] {
            let _ = std::fs::remove_file(paths.socks.join(name));
        }
        let owner = format!("{}:{}", std::process::id(), fastrand::u32(..));
        let env = jcode_env(paths, hook, &owner);
        let log_path = paths.socks.join("bridge.log");
        let log = std::fs::File::create(&log_path).map_err(|e| format!("Couldn't create {}: {e}", log_path.display()))?;
        let log2 = log.try_clone().map_err(|e| e.to_string())?;
        if platform::WINDOWS {
            // jcode's `api-bridge` is Unix-only: the daemon, then the bridge, each in a job that
            // Windows ends with LLM Panel however it ends (so no reaper), with a hidden console
            // of its own that the MCP servers and commands it starts share
            let mut inst = Instance { paths: paths.clone(), bridge: None, daemon: None, reaper: None, owner };
            let mut daemon = platform::command(paths.exe());
            daemon
                .args(["--no-update", "--socket"])
                .arg(paths.daemon_sock())
                .arg("serve")
                .env_clear()
                .envs(env.iter().cloned())
                .current_dir(&paths.home)
                .stdin(Stdio::null())
                .stdout(log)
                .stderr(log2);
            let d = inst.daemon.insert(platform::proc::spawn_owned(&mut daemon).map_err(|e| format!("jcode couldn't start: {e}"))?);
            wait_for_socket(d, &paths.daemon_sock(), &log_path, "jcode")?;
            let blog_path = paths.socks.join("bridge-api.log");
            let blog = std::fs::File::create(&blog_path).map_err(|e| format!("Couldn't create {}: {e}", blog_path.display()))?;
            let blog2 = blog.try_clone().map_err(|e| e.to_string())?;
            let mut bridge = platform::command(paths.bridge());
            bridge
                .arg(paths.api_sock())
                .arg(paths.daemon_sock())
                .env_clear()
                .envs(env)
                .current_dir(&paths.home)
                .stdin(Stdio::null())
                .stdout(blog)
                .stderr(blog2);
            let b = inst.bridge.insert(platform::proc::spawn_owned(&mut bridge).map_err(|e| format!("jcode's bridge couldn't start: {e}"))?);
            wait_for_socket(b, &paths.api_sock(), &blog_path, "jcode's bridge")?;
            return Ok(inst);
        }
        // first the reaper (in its own group, so a Ctrl+C meant for LLM Panel doesn't reach it)
        let reaper = platform::proc::spawn_group(
            platform::command(program)
                .arg(REAPER_ARG)
                .arg(&owner)
                .env_clear()
                .envs(kept_env())
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .map_err(|e| format!("Couldn't start jcode's clean-up helper: {e}"))?;
        let mut cmd = platform::command(paths.exe());
        cmd.args(["--no-update", "api-bridge", "--api-socket"])
            .arg(paths.api_sock())
            .env_clear()
            .envs(env)
            .current_dir(&paths.home)
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(log2);
        let mut inst = Instance { paths: paths.clone(), bridge: None, daemon: None, reaper: Some(reaper), owner };
        // in a process group of its own, sent SIGTERM if LLM Panel dies
        let b = inst.bridge.insert(platform::proc::spawn_owned(&mut cmd).map_err(|e| format!("jcode couldn't start: {e}"))?);
        wait_for_socket(b, &paths.api_sock(), &log_path, "jcode")?;
        Ok(inst)
    }

    fn bridge_pid(&self) -> i32 {
        self.bridge.as_ref().map(|b| b.id() as i32).unwrap_or(0)
    }

    /// The daemon's pid: the `servers.json` entry for this instance's socket, if that process is
    /// this instance's, else the bridge's child that serves.
    fn daemon_pid(&self) -> Option<i32> {
        if let Some(d) = &self.daemon {
            return Some(d.id() as i32).filter(|p| running(*p));
        }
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
    /// waiting gate (a killed gate counts as "allow") and the session's MCP servers. Returns how
    /// many were found.
    fn kill_commands(&self) -> usize {
        let Some(d) = self.daemon_pid() else { return 0 };
        let all = procs();
        let dg = all.iter().find(|p| p.pid == d).map(|p| p.pgrp).unwrap_or(d);
        let kids: Vec<Proc> = all.into_iter().filter(|p| p.ppid == d && !is_gate(p.pid) && env_value(p.pid, MCP_CHILD_ENV).as_deref() != Some("1")).collect();
        if kids.is_empty() {
            return 0;
        }
        let groups: HashSet<i32> = kids.iter().filter(|p| p.pgrp != dg).map(|p| p.pgrp).collect();
        let loose: Vec<i32> = kids.iter().filter(|p| p.pgrp == dg).map(|p| p.pid).collect();
        let gone = || !procs().iter().any(|p| groups.contains(&p.pgrp) || loose.contains(&p.pid));
        for sig in [Sig::Term, Sig::Kill] {
            for g in &groups {
                platform::proc::signal_group(*g, sig);
            }
            for p in &loose {
                platform::proc::signal(*p, sig);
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
            for sig in [Sig::Term, Sig::Kill] {
                platform::proc::signal_group(g, sig);
                if wait_until(Duration::from_secs(3), || !running(d)) {
                    break;
                }
            }
        }
        platform::proc::signal(bridge.id() as i32, Sig::Term);
        if !wait_until(Duration::from_secs(3), || matches!(bridge.try_wait(), Ok(Some(_)))) {
            let _ = bridge.kill();
        }
        let _ = bridge.wait();
        if let Some(mut d) = self.daemon.take() {
            let _ = d.kill();
            let _ = d.wait();
        }
        // anything of this instance's still running (a command that left its group, a gate)
        sweep(&self.owner);
        self.finish_reaper();
        for name in ["jcode-api.sock", "jcode.sock", "jcode-debug.sock", "jcode.sock.hash"] {
            let _ = std::fs::remove_file(self.paths.socks.join(name));
        }
        if self.paths.socks != self.paths.run {
            let _ = std::fs::remove_dir_all(&self.paths.socks);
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
    /// Memory is on (the note goes into new sessions' prompts), kept current by the screen.
    memory: Arc<AtomicBool>,
}

impl Client {
    pub fn new(paths: Paths, opts: crate::agent::EngineOpts) -> Client {
        Client { paths, n_ctx: opts.n_ctx, port: opts.port, memory: opts.memory }
    }
}

/// Runs `cmd` and returns what it printed, or `None` if it failed to start or took longer than
/// `limit` (then it is killed, with its process group).
fn output_within(cmd: &mut Command, limit: Duration) -> Option<std::process::Output> {
    let mut child = platform::proc::spawn_group(cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = (&mut out).take(1 << 20).read_to_end(&mut v);
        v
    });
    let t0 = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if t0.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            _ => break None,
        }
    };
    platform::proc::signal_group(child.id() as i32, Sig::Kill);
    let _ = child.wait();
    let stdout = reader.join().unwrap_or_default();
    status.map(|status| std::process::Output { status, stdout, stderr: vec![] })
}

/// Whether this jcode honours [`PROJECT_SWITCH`] (LLM Panel's build does, the official release
/// doesn't). Asks `jcode mcp list --json`, which only reads settings, in a throwaway home and
/// project folder that each name a server, with the switch set: the home's must be listed and the
/// project's not. Anything else (an error, a timeout) counts as no.
pub fn project_switch_works(exe: &Path) -> bool {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("llm-panel-jcode-probe-{}-{}", std::process::id(), fastrand::u32(..)));
    let (home, proj) = (dir.join("home"), dir.join("project"));
    let works = (|| -> Option<bool> {
        std::fs::create_dir_all(&home).ok()?;
        std::fs::create_dir_all(&proj).ok()?;
        std::fs::write(home.join("mcp.json"), r#"{"mcpServers": {"llm_panel_given": {"command": "/bin/false"}}}"#).ok()?;
        std::fs::write(proj.join(".mcp.json"), r#"{"mcpServers": {"llm_panel_project": {"command": "/bin/false"}}}"#).ok()?;
        std::fs::write(home.join("no_telemetry"), "1").ok()?;
        let mut cmd = platform::command(exe);
        cmd.args(["--no-update", "mcp", "list", "--json"])
            .env_clear()
            .envs(kept_env())
            .env("JCODE_HOME", &home)
            .env("JCODE_RUNTIME_DIR", &dir)
            .env("JCODE_NO_AUTO_UPDATE", "1")
            .env("JCODE_NO_TELEMETRY", "1")
            .env("DO_NOT_TRACK", "1")
            .env("JCODE_DISABLE_CLAUDE_MCP", "1")
            .env(PROJECT_SWITCH, "1")
            .current_dir(&proj);
        let out = output_within(&mut cmd, Duration::from_secs(15))?;
        let text = String::from_utf8_lossy(&out.stdout);
        Some(out.status.success() && text.contains("llm_panel_given") && !text.contains("llm_panel_project"))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    works.unwrap_or(false)
}

/// Writes `prompt-overlay.md` in jcode's home, which jcode adds to a new session's prompt: the
/// memory note when memory is on, else nothing (the file goes).
pub fn write_overlay(home: &Path, memory_on: bool) -> Result<(), String> {
    let p = home.join("prompt-overlay.md");
    let text = if memory_on { crate::memory::read().ok().and_then(|t| crate::memory::prompt_block(&t)).unwrap_or_default() } else { String::new() };
    if text.is_empty() {
        return match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't remove {}: {e}", p.display())),
            _ => Ok(()),
        };
    }
    crate::mcp::write_private(&p, format!("{text}\n").as_bytes())
}

/// Said when a jcode that can't skip a project's own MCP servers would start some the user didn't
/// allow.
const NO_SWITCH: &str = "This project has its own MCP servers that aren't all allowed, and the installed jcode can't leave them out, so no session was opened. Allow them on the MCP page, or install LLM Panel's jcode from there.";

enum In {
    Cmd(Cmd),
    /// The screen let go of the engine.
    Gone,
    /// A frame from jcode, on the connection with this number.
    Frame(u64, Option<u64>, Ev),
    /// jcode closed the connection with this number.
    Closed(u64),
    Ask(Ask),
    Question(QAsk),
}

/// A request from LLM Panel's own MCP server: a question or a plan for the user, or a screenshot.
/// The connection waits for the answer.
struct QAsk {
    conn: Stream,
    tool: String,
    input: Value,
}

/// A call to one of LLM Panel's own tools that the gate let through, waiting for its request on
/// the plan socket.
struct PanelCall {
    session: String,
    /// `ask_user`, `present_plan` or `screenshot`.
    tool: String,
    /// The tool's arguments.
    args: Value,
    /// The step it is, when known; else what finds it: the call as the gate saw it.
    step: Option<String>,
    gate_tool: String,
    call_id: Option<String>,
    input: Value,
}

/// A question or plan on the screen.
struct Open {
    conn: Stream,
    session: String,
    step: Option<String>,
}

/// A screenshot being taken for a call the gate let through.
struct Shooting {
    session: String,
    step: Option<String>,
    cancel: Arc<AtomicBool>,
    /// The plan-socket connection waiting for it: whoever answers first takes it.
    conn: Arc<Mutex<Option<Stream>>>,
}

/// A tool call held at the gate: the hook's connection, and what it asked about.
struct Ask {
    conn: Stream,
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

fn answer(conn: &Stream, allow: bool, reason: &str) {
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
    find_call(calls, &a.session, &a.tool, a.call_id.as_deref(), &a.input)
}

fn find_call(calls: &mut [Call], session: &str, tool: &str, call_id: Option<&str>, input: &Value) -> Option<String> {
    let i = match call_id.and_then(|id| calls.iter().position(|c| c.id == id)) {
        Some(i) => i,
        None => {
            let cands: Vec<usize> = (0..calls.len()).filter(|&i| calls[i].session == session && calls[i].name == tool && !calls[i].gated).collect();
            let same = cands.iter().copied().find(|&i| serde_json::from_str::<Value>(&calls[i].raw).is_ok_and(|v| v == *input));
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
pub(crate) struct RuleBook {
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
    pub(crate) fn load(path: PathBuf) -> (RuleBook, Option<String>) {
        let read = || -> Result<BTreeMap<String, Vec<AlwaysRule>>, String> {
            let m = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
                Err(e) => return Err(e.to_string()),
            };
            if !m.is_file() || !platform::fs::private_to_me(&path, &m) {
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

    pub(crate) fn rules(&self, session: &str) -> Vec<AlwaysRule> {
        self.sessions.get(session).cloned().unwrap_or_default()
    }

    pub(crate) fn allows(&self, session: &str, tool: &str, input: &Value) -> bool {
        self.sessions.get(session).is_some_and(|rs| rs.iter().any(|r| r.covers(tool, input)))
    }

    /// Adds a rule; false if the session had it already.
    pub(crate) fn add(&mut self, session: &str, rule: AlwaysRule) -> bool {
        let rs = self.sessions.entry(session.to_string()).or_default();
        if rs.contains(&rule) {
            return false;
        }
        rs.push(rule);
        true
    }

    /// Drops a rule; false if the session didn't have it.
    pub(crate) fn revoke(&mut self, session: &str, rule: &AlwaysRule) -> bool {
        let Some(rs) = self.sessions.get_mut(session) else { return false };
        let n = rs.len();
        rs.retain(|r| r != rule);
        let gone = rs.len() != n;
        if rs.is_empty() {
            self.sessions.remove(session);
        }
        gone
    }

    /// Writes the file (owner-only), replacing it in one step. A file that was ignored is copied
    /// aside first; one that can't be copied isn't replaced.
    pub(crate) fn save(&self) -> Result<(), String> {
        if RuleBook::load(self.path.clone()).1.is_some() {
            crate::store::keep_copy(&self.path)?;
        }
        let text = serde_json::to_string_pretty(&RuleFile { version: 1, sessions: self.sessions.clone() }).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut f = platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&tmp).map_err(|e| e.to_string())?;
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

/// What the gate makes of an MCP call before the mode is applied.
#[derive(Debug, PartialEq, Eq)]
enum McpCheck {
    /// Lists or searches the session's MCP tools, or connects a server that is on: runs.
    Free,
    /// Runs this tool (by its jcode name) of a server that is on: as the mode says.
    Run(String),
    /// A tool of LLM Panel's own server (`ask_user`, `present_plan`, `screenshot`): runs in every
    /// mode, since a question or plan only goes to the user; but Ask mode asks before a
    /// screenshot, which shows the agent the user's screen.
    Panel(String),
    Deny(&'static str),
}

const MCP_MANAGED: &str = "MCP servers are set up by the user in LLM Panel, so the agent can't connect, reload, disconnect or sign in to servers. Use the MCP tools you were given.";
const MCP_UNKNOWN: &str = "This MCP tool isn't from a server the user set up in LLM Panel for this session, so it was not run.";
const MCP_OFF: &str = "The user turned this MCP server off in LLM Panel, so its tools don't run.";

// Plan mode's refusals: the model reads them as the tool's error, so they say why and what to do
// instead, and not to try again.
const PLAN_EDIT: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, so no file can be changed yet. Don't retry this or look for another way to change files. Keep exploring with read and agentgrep, ask the user with ask_user if something is unclear, and when your plan is ready, call present_plan. Once the user approves it, you can build.";
const PLAN_CMD: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, and this command isn't on its short list of commands that only read. Don't run it again or work around it. Plan mode runs simple commands such as ls, cat, head, tail, wc, grep, rg, find (without -exec or -delete) and git status, log, diff and show, with no redirection into files, no $ or backquotes, and wildcards only in quotes. Use read and agentgrep for the rest, ask the user with ask_user if something is unclear, and call present_plan when your plan is ready.";
const PLAN_CMD_WINDOWS: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, and this command isn't on its short list of commands that only read. Don't run it again or work around it. Plan mode runs simple commands such as dir, type, findstr, where, tree and git status, log, diff and show, and PowerShell's Get-ChildItem, Get-Content and Select-String, with no redirection into files and no % or $ variables. Use read and agentgrep for the rest, ask the user with ask_user if something is unclear, and call present_plan when your plan is ready.";
const PLAN_MCP: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, and it can't tell whether this MCP tool changes anything, so MCP tools don't run while planning. Don't retry it. Say in your plan where you would use it, and call present_plan when your plan is ready.";
const PLAN_OTHER: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, so this tool doesn't run while planning. Don't retry it. Explore with read, agentgrep and read-only commands, ask the user with ask_user if something is unclear, and call present_plan when your plan is ready.";

/// The gate's MCP policy: a call to a tool of a server given to the session (`names`) that is still
/// on (`on`) is judged by the mode; tools of any other server are refused, and so is managing
/// servers through jcode's `mcp` tool. `None` for tools that aren't MCP's.
fn mcp_check(tool: &str, input: &Value, names: Option<&BTreeMap<String, Origin>>, on: &dyn Fn(&Origin) -> bool) -> Option<McpCheck> {
    let none = BTreeMap::new();
    let names = names.unwrap_or(&none);
    let judge = |server: &str, run: String, raw: &str| match names.get(server) {
        None => McpCheck::Deny(MCP_UNKNOWN),
        Some(Origin::Panel) => McpCheck::Panel(raw.to_string()),
        Some(o) if !on(o) => McpCheck::Deny(MCP_OFF),
        Some(_) => run.is_empty().then_some(McpCheck::Free).unwrap_or(McpCheck::Run(run)),
    };
    if tool.starts_with("mcp__") {
        return Some(match crate::mcp::tool_server(tool, names) {
            Some((server, raw)) => judge(server, tool.to_string(), raw),
            None => McpCheck::Deny(MCP_UNKNOWN),
        });
    }
    let action = match tool {
        "mcp" => input["action"].as_str().unwrap_or_default(),
        "mcp_search" => "search",
        "mcp_call" => "call",
        _ => return None,
    };
    let server = input["server"].as_str();
    let given = |k: &str| input.get(k).is_some_and(|v| !v.is_null());
    Some(match (action, server) {
        ("search" | "list", _) => McpCheck::Free,
        ("call", Some(s)) => judge(s, crate::agent::mcp_call_target(tool, input).unwrap_or_else(|| crate::mcp::dispatch_name(s, "")), input["tool"].as_str().unwrap_or_default()),
        // a server given to the session, by name (jcode would also connect ones that are off)
        ("connect", Some(s)) if !given("command") && !given("url") => judge(s, String::new(), ""),
        ("call", None) => McpCheck::Deny(MCP_UNKNOWN),
        _ => McpCheck::Deny(MCP_MANAGED),
    })
}

fn verdict(owned: bool, tool: &str, input: &Value, rules: &[AlwaysRule], mode: ApprovalMode, at: Place, mcp: Option<McpCheck>) -> Verdict {
    if !owned {
        return Verdict::Deny("LLM Panel only approves tool calls of sessions open on its Code screen.");
    }
    if crate::keys::named_by(tool, input, at.project, at.cwd) {
        return Verdict::Deny(crate::keys::DENIED);
    }
    if READ_ONLY.contains(&tool) {
        return Verdict::Allow;
    }
    if let Some(m) = mcp {
        return match m {
            McpCheck::Panel(t) if t == plan::SHOT_TOOL && mode == ApprovalMode::Ask => match rules.iter().any(|r| r.covers(tool, input)) {
                true => Verdict::Allow,
                false => Verdict::Ask(None),
            },
            McpCheck::Free | McpCheck::Panel(_) => Verdict::Allow,
            McpCheck::Deny(why) => Verdict::Deny(why),
            McpCheck::Run(t) => match mode {
                // no telling what it changes
                ApprovalMode::Plan => Verdict::Deny(PLAN_MCP),
                ApprovalMode::Ask if rules.iter().any(|r| matches!(r, AlwaysRule::McpTool { tool } if *tool == t)) => Verdict::Allow,
                ApprovalMode::Ask => Verdict::Ask(None),
                // the user set the server up, and the mode lets tools run
                ApprovalMode::Review | ApprovalMode::Turbo => Verdict::Allow,
            },
        };
    }
    match mode {
        ApprovalMode::Plan => plan_verdict(tool, input, at),
        // "Always allow" for edits covers the project: an edit outside it, or in LLM Panel's own
        // folder (the gate, jcode's settings), asks with the reason, so with no Always allow
        ApprovalMode::Ask => match crate::agent::EDIT_TOOLS.contains(&tool).then(|| crate::guard::still_asks(tool, input, at.project, at.cwd)).flatten() {
            Some(why) => Verdict::Ask(Some(why)),
            None if rules.iter().any(|r| r.covers(tool, input)) => Verdict::Allow,
            None => Verdict::Ask(None),
        },
        // the panel answers yes itself, through the same gate, unless the call is on the list
        ApprovalMode::Review | ApprovalMode::Turbo => match crate::guard::still_asks(tool, input, at.project, at.cwd) {
            Some(why) => Verdict::Ask(Some(why)),
            None => Verdict::Allow,
        },
    }
}

/// Plan mode is read-only: a command runs only if it surely just reads, and nothing else that
/// isn't read-only runs. Never asks ("Always allow" rules don't count either): the user approves
/// the plan, not each call.
fn plan_verdict(tool: &str, input: &Value, at: Place) -> Verdict {
    if tool == "bash" {
        return match crate::guard::read_only_command(input, at.project, at.cwd) {
            true => Verdict::Allow,
            false => Verdict::Deny(if platform::WINDOWS { PLAN_CMD_WINDOWS } else { PLAN_CMD }),
        };
    }
    Verdict::Deny(if crate::agent::EDIT_TOOLS.contains(&tool) { PLAN_EDIT } else { PLAN_OTHER })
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
        | Cmd::SetApprovalMode { session_id, .. }
        | Cmd::SnapshotTaken { session_id, .. }
        | Cmd::ListTools { session_id }
        | Cmd::AnswerQuestion { session_id, .. } => Some(session_id),
        Cmd::CreateSession { .. } | Cmd::ListSessions { .. } | Cmd::SetModels { .. } | Cmd::SetServers { .. } => None,
    }
}

/// A connected client.
struct Live {
    out: Emitter,
    paths: Paths,
    inst: Instance,
    /// The connection to jcode's API. jcode ties a connection to the first session created or
    /// attached on it: a `create_session` there later hands that session back, even after a
    /// `detach_session`. So a new session gets a fresh connection ([`Live::reconnect`]).
    sock: Stream,
    /// Its number: frames from an earlier connection are dropped.
    conn: u64,
    /// A session was created or attached on it.
    bound: bool,
    /// Where the connections' readers send what they read.
    tx: Sender<In>,
    next_id: u64,
    /// Requests this client sent on its own: their `ok` / `error` replies aren't the screen's.
    internal: HashSet<u64>,
    /// `rewind` requests waiting for their reply: jcode's refusal reaches the screen as
    /// [`crate::agent::REWIND_REFUSED`].
    rewinds: HashSet<u64>,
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
    /// The installed jcode leaves a project's own MCP files alone when told to.
    switch: bool,
    memory: Arc<AtomicBool>,
    /// Each session's folder, from jcode's session lists (for attaching).
    session_dirs: HashMap<String, PathBuf>,
    /// The MCP servers each session was given, by their name in jcode.
    given: HashMap<String, BTreeMap<String, Origin>>,
    /// Servers written for a session that is being created or attached: (session, folder, names).
    preparing: Vec<(Option<String>, Option<PathBuf>, BTreeMap<String, Origin>)>,
    /// `list_tools` requests waiting for their reply, by request id: the session.
    tool_lists: HashMap<u64, String>,
    /// Sessions whose tool list is asked for again when their turn ends (jcode answers
    /// `list_tools` only between turns).
    tools_later: HashSet<String>,
    /// The gate's program, which is also LLM Panel's own MCP server.
    gate: PathBuf,
    /// The gate as it was when jcode started ([`Live::check_gate`]), and when it was last looked at.
    gate_mark: Option<GateMark>,
    gate_checked: Instant,
    /// Where that server asks (`None` if the socket couldn't be opened: no questions then).
    plan_sock: Option<PathBuf>,
    plan_stop: Arc<AtomicBool>,
    panel_calls: Vec<PanelCall>,
    /// Questions and plans on the screen, by request id.
    questions: HashMap<String, Open>,
    n_q: u64,
    shots: Vec<Shooting>,
}

/// The same folder, symlinks and all.
fn same_place(a: &Path, b: &Path) -> bool {
    a == b || platform::fs::canonicalize(a).ok().zip(platform::fs::canonicalize(b).ok()).is_some_and(|(x, y)| x == y)
}

impl Live {
    fn start(c: &Client, out: Emitter, tx: Sender<In>) -> Result<Live, (DownReason, String)> {
        let down = |m: String| (DownReason::Unreachable, m);
        let paths = &c.paths;
        let log = Log::open();
        let t0 = Instant::now();
        match refresh_from_bundle(paths) {
            Ok(Some(from)) => log.line("--", &format!("installed LLM Panel's build of jcode from {} ({:.1} s)", from.display(), t0.elapsed().as_secs_f64())),
            Ok(None) => {}
            Err(e) => log.line("--", &format!("LLM Panel's build of jcode wasn't installed: {e}")),
        }
        if !paths.installed() {
            return Err((DownReason::NotInstalled, "The Code screen runs coding tasks with jcode, which isn't installed yet.".into()));
        }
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
        let t0 = Instant::now();
        let switch = project_switch_works(&paths.exe());
        log.line("--", &format!("this jcode {} a project's own MCP files ({:.0} ms)", if switch { "can skip" } else { "can't skip" }, t0.elapsed().as_secs_f64() * 1000.0));
        if let Err(e) = write_overlay(&paths.home, c.memory.load(Ordering::Relaxed)) {
            log.line("--", &e);
        }
        let (gate, how) = gate_program(&paths.dir.join("gate")).map_err(down)?;
        // (older versions kept it in the runtime folder)
        let _ = std::fs::remove_file(paths.run.join("llm-panel-gate"));
        let t0 = Instant::now();
        let (tested, args) = if std::env::var_os(BROKEN_GATE_ENV).is_some_and(|v| !v.is_empty()) { platform::proc::always_allow() } else { (gate.clone(), vec![GATE_ARG]) };
        if let Err(e) = self_test(&tested, &args, &[], &paths.run) {
            log.line("--", &format!("gate self-test FAILED ({e}): jcode not started"));
            return Err(down(format!("The approval gate failed its safety check ({e}), so jcode wasn't started.")));
        }
        log.line("--", &format!("gate self-test passed in {:.0} ms: {} ({})", t0.elapsed().as_secs_f64() * 1000.0, gate.display(), how.says()));
        let approval = paths.approval_sock();
        let _ = std::fs::remove_file(&approval);
        let listener = Listener::bind(&approval).map_err(|e| down(format!("Couldn't open the approval socket: {e}")))?;
        let _ = platform::fs::set_mode(&approval, 0o600);
        let gates_stop = Arc::new(AtomicBool::new(false));
        {
            let (tx, stop, log) = (tx.clone(), gates_stop.clone(), log.clone());
            let _ = std::thread::Builder::new().name("jcode-gates".into()).spawn(move || serve_gates(listener, tx, stop, log));
        }
        // LLM Panel's own MCP server asks here
        let plan_stop = Arc::new(AtomicBool::new(false));
        let plan_sock = paths.plan_sock();
        let _ = std::fs::remove_file(&plan_sock);
        let plan_sock = match Listener::bind(&plan_sock) {
            Ok(l) => {
                let _ = platform::fs::set_mode(&plan_sock, 0o600);
                let (tx, stop, log) = (tx.clone(), plan_stop.clone(), log.clone());
                let _ = std::thread::Builder::new().name("jcode-questions".into()).spawn(move || serve_questions(l, tx, stop, log));
                Some(plan_sock)
            }
            Err(e) => {
                log.line("plan", &format!("couldn't open the plan socket ({e}): the agent can't ask questions or present plans"));
                None
            }
        };
        let hook = format!("{} {GATE_ARG}", shell_quote(&gate));
        let inst = Instance::launch(paths, &hook, &gate).map_err(down)?;
        let mut live = Live::new(out, paths.clone(), inst, always, tx, log).map_err(|e| down(format!("Couldn't connect to jcode: {e}")))?;
        live.log.line("--", &format!("jcode started: bridge {}, context {ctx}", live.inst.bridge_pid()));
        live.ctx_written = ctx;
        live.n_ctx = c.n_ctx.clone();
        live.gates_stop = gates_stop;
        live.switch = switch;
        live.memory = c.memory.clone();
        live.gate_mark = GateMark::of(&gate);
        live.gate = gate;
        live.plan_sock = plan_sock;
        live.plan_stop = plan_stop;
        live.out.emit(Ev::JcodeBuild { project_switch: switch });
        live.write(&hello_frame());
        Ok(live)
    }

    /// A client connected to jcode's API, without what `start` sets up around it: no context cap,
    /// no project switch, no memory note, no gate program, no plan socket.
    fn new(out: Emitter, paths: Paths, inst: Instance, always: RuleBook, tx: Sender<In>, log: Log) -> std::io::Result<Live> {
        let sock = open_api(&paths.api_sock(), 0, &tx, &log)?;
        Ok(Live {
            out,
            paths,
            inst,
            sock,
            conn: 0,
            bound: false,
            tx,
            next_id: 1,
            internal: HashSet::new(),
            rewinds: HashSet::new(),
            owned: HashSet::new(),
            dirs: HashMap::new(),
            modes: HashMap::new(),
            calls: vec![],
            waiting: HashMap::new(),
            unmatched: vec![],
            always,
            n_req: 0,
            ctx_written: 0,
            capped: HashMap::new(),
            n_ctx: Arc::default(),
            gates_stop: Arc::default(),
            barriers: HashMap::new(),
            dead: false,
            log,
            switch: false,
            memory: Arc::default(),
            session_dirs: HashMap::new(),
            given: HashMap::new(),
            preparing: vec![],
            tool_lists: HashMap::new(),
            tools_later: HashSet::new(),
            gate: PathBuf::new(),
            gate_mark: None,
            gate_checked: Instant::now(),
            plan_sock: None,
            plan_stop: Arc::default(),
            panel_calls: vec![],
            questions: HashMap::new(),
            n_q: 0,
            shots: vec![],
        })
    }

    /// Gives up this connection for a fresh one, before a new session is created: jcode would hand
    /// the session it tied to this one back. The old connection closes (jcode keeps its sessions),
    /// and what it still sends is dropped, so are the commands that waited for its replies.
    fn reconnect(&mut self) -> bool {
        let n = self.conn + 1;
        let sock = match open_api(&self.paths.api_sock(), n, &self.tx, &self.log) {
            Ok(s) => s,
            Err(e) => {
                self.log.line("--", &format!("couldn't open a new connection to jcode: {e}"));
                self.on_closed();
                return false;
            }
        };
        let old = std::mem::replace(&mut self.sock, sock);
        let _ = old.shutdown(std::net::Shutdown::Both);
        self.conn = n;
        self.bound = false;
        self.barriers.clear();
        self.rewinds.clear();
        self.preparing.clear();
        self.log.line("--", &format!("connection {n}, for a new session"));
        self.write(&hello_frame());
        true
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
                .unwrap_or(Duration::from_secs(3600))
                .min(GATE_CHECK);
            match rx.recv_timeout(wait) {
                Ok(In::Cmd(c)) => self.on_cmd(c),
                Ok(In::Frame(n, r, ev)) if n == self.conn => self.on_frame(r, ev),
                Ok(In::Ask(a)) => self.on_ask(a),
                Ok(In::Question(q)) => self.on_question(q),
                Ok(In::Closed(n)) if n == self.conn => self.on_closed(),
                // from a connection given up for a new session
                Ok(In::Frame(..) | In::Closed(_)) => {}
                Ok(In::Gone) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.check_gate();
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
        // jcode has one model, and a session's MCP servers are the ones it started with
        if matches!(cmd, Cmd::SetModels { .. } | Cmd::SetServers { .. }) {
            return;
        }
        // so is the mode: it applies from the session's next gate request
        if let Cmd::SetApprovalMode { session_id, mode } = &cmd {
            if self.modes.insert(session_id.clone(), *mode).unwrap_or_default() != *mode {
                self.log.line("gate", &format!("{session_id}: mode {}", mode.key()));
                // Plan never asks: a card still up is for a call it doesn't run
                if *mode == ApprovalMode::Plan {
                    self.deny_session(session_id, PLAN_OTHER);
                }
            }
            return;
        }
        // (jcode's calls don't wait for one)
        if matches!(cmd, Cmd::SnapshotTaken { .. }) {
            return;
        }
        // answers go to LLM Panel's own MCP server, not to jcode
        if let Cmd::AnswerQuestion { request_id, answer, .. } = &cmd {
            match self.questions.remove(request_id) {
                Some(q) => {
                    self.log.line("plan", &format!("{request_id} answered"));
                    plan::reply(&q.conn, answer, false);
                }
                None => self.log.line("plan", &format!("{request_id} was closed before the answer came")),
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
                self.close_questions(|q| q.session == sid, plan::STOPPED);
                self.close_shots(|s| s.session == sid, crate::shot::STOPPED);
                self.panel_calls.retain(|p| p.session != sid);
                self.send(&cmd, false);
                let n = self.inst.kill_commands();
                self.log.line("--", &format!("stop: killed {n} running command(s)"));
                return;
            }
            Cmd::SendMessage { session_id, .. } => {
                let sid = session_id.clone();
                self.cap(&sid);
            }
            Cmd::CreateSession { working_dir } => {
                // (jcode's own desktop opens a connection for each new session too)
                if self.bound && !self.reconnect() {
                    return;
                }
                let dir = working_dir.as_deref().filter(|d| !d.is_empty()).map(PathBuf::from);
                if let Err(why) = self.prepare_session(None, dir.as_deref()) {
                    self.out.emit(Ev::Error { code: "mcp_blocked".into(), message: why });
                    return;
                }
            }
            Cmd::AttachSession { session_id } => {
                let sid = session_id.clone();
                let dir = self.session_dirs.get(&sid).or_else(|| self.dirs.get(&sid)).cloned();
                if let Err(why) = self.prepare_session(Some(&sid), dir.as_deref()) {
                    self.out.emit(Ev::Error { code: "mcp_blocked".into(), message: why });
                    return;
                }
            }
            Cmd::ListTools { session_id } => {
                let sid = session_id.clone();
                self.list_tools(sid);
                return;
            }
            _ => {}
        }
        let id = self.send(&cmd, false);
        // (resuming another session attaches it on the same connection: jcode switches it over)
        if matches!(cmd, Cmd::CreateSession { .. } | Cmd::AttachSession { .. }) {
            self.bound = true;
        }
        if matches!(cmd, Cmd::Rewind { .. }) {
            self.rewinds.insert(id);
        }
        if let Cmd::Rewind { session_id, .. } | Cmd::RewindUndo { session_id } | Cmd::AttachSession { session_id } | Cmd::SetReasoningEffort { session_id, .. } = &cmd {
            let b = Barrier { id, until: Instant::now() + Duration::from_secs(15), held: Default::default() };
            self.barriers.insert(session_id.clone(), b);
        }
    }

    fn list_tools(&mut self, sid: String) {
        let id = self.send(&Cmd::ListTools { session_id: sid.clone() }, false);
        self.tool_lists.insert(id, sid);
    }

    /// Before a session is created or attached in `dir`: jcode's `mcp.json` gets the servers set up
    /// in LLM Panel that are on and the project's own servers the user allowed, and the memory note
    /// is brought up to date. With a jcode that reads the project's files itself, a project whose
    /// servers aren't all allowed (or whose folder isn't known) is refused.
    fn prepare_session(&mut self, sid: Option<&str>, dir: Option<&Path>) -> Result<(), String> {
        if let Err(e) = write_overlay(&self.paths.home, self.memory.load(Ordering::Relaxed)) {
            self.log.line("--", &e);
        }
        let user = crate::mcp::load_user().unwrap_or_else(|e| {
            self.log.line("mcp", &format!("{}: none of the user's servers are given", e.say()));
            crate::mcp::UserList::default()
        });
        let (answers, ignored) = crate::mcp::load_answers();
        if let Some(why) = ignored {
            self.log.line("mcp", &format!("mcp-projects.json ignored ({why}): no project server is allowed"));
        }
        let project = dir.map(|d| crate::mcp::ProjectState::load(d, &answers)).unwrap_or_default();
        let (mut given, mut names) = if self.switch {
            let g = crate::mcp::for_jcode(&user, &project.on());
            let names = g.names.clone();
            (g, names)
        } else {
            if dir.is_none() || !project.all_on() {
                return Err(NO_SWITCH.into());
            }
            let g = crate::mcp::for_jcode(&user, &[]);
            let names = crate::mcp::jcode_own_names(&g, &project);
            (g, names)
        };
        if let Some(sock) = &self.plan_sock {
            let entry = json!({
                "command": self.gate.to_string_lossy(),
                "args": [plan::MCP_ARG],
                "env": { plan::SOCK_ENV: sock.to_string_lossy() },
                "shared": false,
                // a question waits for the user: jcode's 30 s default would end it
                "timeout_secs": 86_400,
            });
            crate::mcp::add_panel(&mut given, &mut names, entry);
        }
        crate::mcp::write_given(&self.paths.home, &given)?;
        let list: Vec<&str> = names.keys().map(String::as_str).collect();
        self.log.line("mcp", &format!("session servers: [{}]", list.join(", ")));
        self.preparing.push((sid.map(String::from), dir.map(Path::to_path_buf), names));
        Ok(())
    }

    fn on_frame(&mut self, reply_to: Option<u64>, ev: Ev) {
        let internal = reply_to.is_some_and(|r| self.internal.remove(&r));
        let rewind = reply_to.is_some_and(|r| self.rewinds.remove(&r));
        if let Some(r) = reply_to {
            self.release(r);
        }
        if let (Some(sid), Ev::Error { message, .. }) = (reply_to.and_then(|r| self.tool_lists.remove(&r)), &ev) {
            // busy with a turn: asked again when it ends
            self.log.line("mcp", &format!("{sid}: tools listed after the turn ({message})"));
            self.tools_later.insert(sid);
            return;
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
            // the screen heard the first connection's hello: a later one is this client's business
            Ev::HelloOk { .. } if self.conn > 0 => return,
            Ev::Sessions { sessions } => {
                for s in sessions {
                    if let Some(d) = s.working_dir.as_ref().filter(|d| !d.is_empty()) {
                        self.session_dirs.insert(s.session_id.clone(), PathBuf::from(d));
                    }
                }
            }
            Ev::Attached { session } => {
                let sid = session.session_id.clone();
                self.owned.insert(sid.clone());
                let dir = session.working_dir.as_ref().filter(|d| !d.is_empty()).map(PathBuf::from);
                if let Some(d) = &dir {
                    self.dirs.insert(sid.clone(), d.clone());
                }
                // the MCP servers written for it
                let at = self.preparing.iter().position(|(s, d, _)| match s {
                    Some(s) => *s == sid,
                    None => d.as_deref().zip(dir.as_deref()).is_some_and(|(a, b)| same_place(a, b)) || (d.is_none() && dir.is_none()),
                });
                if let Some(i) = at {
                    let (_, _, names) = self.preparing.remove(i);
                    self.given.insert(sid.clone(), names);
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
                self.close_questions(|q| q.session == sid && q.step.as_deref() == Some(cid.as_str()), plan::ENDED);
                self.close_shots(|s| s.session == sid && s.step.as_deref() == Some(cid.as_str()), crate::shot::ENDED);
                if TODO_TOOLS.contains(&name.as_str()) {
                    let sid = session_id.clone();
                    self.send(&Cmd::GetTodoState { session_id: sid }, true);
                }
            }
            Ev::TurnDone { session_id, .. } => {
                let sid = session_id.clone();
                if self.tools_later.remove(&sid) {
                    self.list_tools(sid.clone());
                }
                self.calls.retain(|c| c.session != sid);
                // the screen drops a finished turn's cards
                self.deny_where(|a| a.session == sid, ENDED);
                self.close_questions(|q| q.session == sid, plan::ENDED);
                self.close_shots(|s| s.session == sid, crate::shot::ENDED);
                self.panel_calls.retain(|p| p.session != sid);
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
            // LLM Panel's own server is no MCP server of the user's: the screen doesn't list it
            Ev::McpReady { session_id, tool_count, failed_servers } if self.has_panel(&session_id) => {
                let failed: Vec<String> = failed_servers.iter().filter(|s| s.as_str() != plan::SERVER).cloned().collect();
                let started = failed.len() == failed_servers.len();
                if !started {
                    self.log.line("plan", &format!("{session_id}: LLM Panel's own MCP server didn't start: no questions or plans on cards"));
                }
                Ev::McpReady { session_id, tool_count: if started { tool_count.saturating_sub(plan::TOOL_NAMES.len()) } else { tool_count }, failed_servers: failed }
            }
            Ev::Tools { session_id, tools } if self.has_panel(&session_id) => {
                let names = self.given.get(&session_id);
                let tools = tools.into_iter().filter(|t| names.and_then(|n| crate::mcp::tool_server(&t.name, n)).is_none_or(|(s, _)| s != plan::SERVER)).collect();
                Ev::Tools { session_id, tools }
            }
            Ev::Unknown => return,
            Ev::Ok | Ev::Error { .. } if internal => return,
            // a rewind jcode refused ("Invalid message number: 0…", "Cannot rewind while a turn
            // is processing."): the screen takes back what it did for it
            Ev::Error { message, .. } if rewind => Ev::Error { code: crate::agent::REWIND_REFUSED.into(), message },
            e => e,
        };
        self.out.emit(ev);
    }

    /// The session was given LLM Panel's own MCP server.
    fn has_panel(&self, session: &str) -> bool {
        self.given.get(session).and_then(|n| n.get(plan::SERVER)) == Some(&Origin::Panel)
    }

    /// A request from LLM Panel's own MCP server: shown on the screen if it belongs to a call the
    /// gate let through (the session and step come from that call), else refused.
    fn on_question(&mut self, q: QAsk) {
        if q.tool == plan::SHOT_TOOL {
            return self.on_shot(q);
        }
        let Some((text, options)) = plan::read_input(&q.tool, &q.input) else {
            plan::reply(&q.conn, plan::UNMATCHED, true);
            return;
        };
        let Some(p) = self.take_panel_call(&q) else { return };
        let kind = if q.tool == plan::PLAN_TOOL { QuestionKind::Plan } else { QuestionKind::Ask };
        if kind == QuestionKind::Plan && self.modes.get(&p.session).copied().unwrap_or_default() != ApprovalMode::Plan {
            plan::reply(&q.conn, plan::NOT_PLANNING, false);
            return;
        }
        let step = p.step.or_else(|| find_call(&mut self.calls, &p.session, &p.gate_tool, p.call_id.as_deref(), &p.input));
        self.n_q += 1;
        let request_id = format!("q-{}", self.n_q);
        let ev = Ev::Question { session_id: p.session.clone(), request_id: request_id.clone(), call_id: step.clone(), kind, text, options };
        if self.out.emit(ev) {
            self.log.line("plan", &format!("{request_id}: {} on step {step:?} of {}", q.tool, p.session));
            self.questions.insert(request_id, Open { conn: q.conn, session: p.session, step });
        } else {
            plan::reply(&q.conn, plan::CLOSED, true);
        }
    }

    /// The call the gate let through that a request on the plan socket belongs to, taken off the
    /// list; `None` (and the request refused) if there's none.
    fn take_panel_call(&mut self, q: &QAsk) -> Option<PanelCall> {
        let same_tool: Vec<usize> = (0..self.panel_calls.len()).filter(|&i| self.panel_calls[i].tool == q.tool).collect();
        let at = same_tool.iter().copied().find(|&i| plan::same_args(&self.panel_calls[i].args, &q.input)).or_else(|| (same_tool.len() == 1).then(|| same_tool[0]));
        let Some(i) = at else {
            self.log.line("plan", &format!("{} request matches no call the gate let through: refused", q.tool));
            plan::reply(&q.conn, plan::UNMATCHED, true);
            return None;
        };
        Some(self.panel_calls.remove(i))
    }

    /// A screenshot the gate let through: taken on a thread of its own (the desktop may ask the
    /// user first), and answered on the plan socket when it's done or when its call ends first.
    fn on_shot(&mut self, q: QAsk) {
        let Some(p) = self.take_panel_call(&q) else { return };
        let step = p.step.or_else(|| find_call(&mut self.calls, &p.session, &p.gate_tool, p.call_id.as_deref(), &p.input));
        self.shots.retain(|s| s.conn.lock().is_ok_and(|c| c.is_some()));
        let (cancel, conn) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Some(q.conn))));
        self.log.line("plan", &format!("screenshot on step {step:?} of {}", p.session));
        self.shots.push(Shooting { session: p.session, step: step.clone(), cancel: cancel.clone(), conn: conn.clone() });
        let (log, input) = (self.log.clone(), q.input);
        let _ = std::thread::Builder::new().name("screenshot".into()).spawn(move || {
            let (text, error) = crate::shot::take(&input, &cancel, step.as_deref());
            if let Some(c) = conn.lock().unwrap_or_else(|e| e.into_inner()).take() {
                log.line("plan", &format!("screenshot: {}", text.lines().next().unwrap_or_default()));
                plan::reply(&c, &text, error);
            }
        });
    }

    /// Ends the screenshots `pick` selects that are still being taken: their calls end with `why`.
    fn close_shots(&mut self, pick: impl Fn(&Shooting) -> bool, why: &str) {
        let log = &self.log;
        self.shots.retain(|s| {
            let mut conn = s.conn.lock().unwrap_or_else(|e| e.into_inner());
            if conn.is_some() && pick(s) {
                s.cancel.store(true, Ordering::Relaxed);
                if let Some(c) = conn.take() {
                    log.line("plan", &format!("screenshot closed: {why}"));
                    plan::reply(&c, why, true);
                }
            }
            conn.is_some()
        });
    }

    /// Takes questions off the screen: their calls end with `why`.
    fn close_questions(&mut self, pick: impl Fn(&Open) -> bool, why: &str) {
        let keys: Vec<String> = self.questions.iter().filter(|(_, q)| pick(q)).map(|(k, _)| k.clone()).collect();
        for k in keys {
            if let Some(q) = self.questions.remove(&k) {
                self.log.line("plan", &format!("{k} closed: {why}"));
                plan::reply(&q.conn, why, true);
            }
        }
    }

    fn on_ask(&mut self, mut a: Ask) {
        self.log.line("gate", &format!("{} {} call={:?} {}", a.session, a.tool, a.call_id, a.input));
        let mode = self.modes.get(&a.session).copied().unwrap_or_default();
        let project = self.dirs.get(&a.session).map(PathBuf::as_path);
        let mcp = mcp_check(&a.tool, &a.input, self.given.get(&a.session), &|o| crate::mcp::on_now(o, project));
        let panel = match &mcp {
            Some(McpCheck::Panel(t)) if plan::TOOL_NAMES.contains(&t.as_str()) => Some(t.clone()),
            _ => None,
        };
        let at = Place { project, cwd: a.cwd.as_deref() };
        match verdict(self.owned.contains(&a.session), &a.tool, &a.input, &self.always.rules(&a.session), mode, at, mcp) {
            Verdict::Allow => {
                self.log.line("gate", &format!("allowed without asking ({})", mode.key()));
                if let Some(tool) = panel {
                    self.expect_panel_call(&a, tool);
                }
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

    /// Lets the request a call of LLM Panel's own server makes on the plan socket find the call's
    /// session and step.
    fn expect_panel_call(&mut self, a: &Ask, tool: String) {
        let args = if a.tool.starts_with("mcp__") { a.input.clone() } else { a.input["arguments"].clone() };
        let step = a.step.clone().or_else(|| match_call(&mut self.calls, a));
        self.panel_calls.push(PanelCall { session: a.session.clone(), tool, args, step, gate_tool: a.tool.clone(), call_id: a.call_id.clone(), input: a.input.clone() });
    }

    /// Lets a call the user was asked about run.
    fn allow(&mut self, a: &Ask) {
        if let Some(McpCheck::Panel(tool)) = mcp_check(&a.tool, &a.input, self.given.get(&a.session), &|_| true) {
            self.expect_panel_call(a, tool);
        }
        answer(&a.conn, true, "");
    }

    fn decide(&mut self, request_id: &str, d: PermissionDecision) {
        let Some(a) = self.waiting.remove(request_id) else { return };
        self.log.line("gate", &format!("{request_id} {d:?}"));
        match d {
            PermissionDecision::Deny => answer(&a.conn, false, DENIED),
            PermissionDecision::Allow => self.allow(&a),
            // a call that asked despite the mode can only be allowed once
            PermissionDecision::AllowAlways if a.reason.is_some() => self.allow(&a),
            PermissionDecision::AllowAlways => {
                self.allow(&a);
                // only edits and exact commands get a rule; anything else was allowed this once
                let Some(rule) = AlwaysRule::for_call(&a.tool, &a.input) else { return };
                if self.always.add(&a.session, rule) {
                    self.save_rules();
                    let rules = self.always.rules(&a.session);
                    self.out.emit(Ev::AlwaysRules { session_id: a.session.clone(), rules });
                }
                // calls of this session already waiting that the new rule covers (not one that
                // asked with a reason: no rule covers that)
                let book = &self.always;
                let covered: Vec<String> = self.waiting.iter().filter(|(_, w)| w.session == a.session && w.reason.is_none() && book.allows(&w.session, &w.tool, &w.input)).map(|(k, _)| k.clone()).collect();
                for k in covered {
                    if let Some(w) = self.waiting.remove(&k) {
                        self.log.line("gate", &format!("{k} allowed by the same rule"));
                        self.allow(&w);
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
        let log = tilde(&self.paths.run.join("bridge.log"));
        self.down(format!("jcode stopped unexpectedly. Its log is {log}."));
    }

    /// The backstop behind the gate: jcode runs every tool call when its hook can't start (or
    /// isn't ours and says yes), so the moment the gate is removed or changed, jcode is stopped
    /// before more calls run without asking. Starting it again puts the gate back.
    fn check_gate(&mut self) {
        let Some(was) = &self.gate_mark else { return };
        if self.dead || self.gate_checked.elapsed() < GATE_CHECK {
            return;
        }
        self.gate_checked = Instant::now();
        if GateMark::of(&self.gate).is_some_and(|now| was.same(&now)) {
            return;
        }
        self.log.line("gate", &format!("{} was removed or changed: stopping jcode", self.gate.display()));
        let gate = tilde(&self.gate);
        self.down(format!("LLM Panel stopped it because its approval gate ({gate}) was removed or changed, and without the gate jcode runs tool calls without asking. Try again to put the gate back."));
    }

    /// jcode is gone, or has to go: the calls waiting get a no, open questions and screenshots are
    /// closed, the screen hears why, and what's left of jcode is stopped.
    fn down(&mut self, message: String) {
        if self.dead {
            return;
        }
        self.dead = true;
        for (_, a) in self.waiting.drain() {
            answer(&a.conn, false, CLOSED);
        }
        for (_, a) in self.unmatched.drain(..) {
            answer(&a.conn, false, CLOSED);
        }
        self.close_questions(|_| true, plan::CLOSED);
        self.close_shots(|_| true, crate::shot::CLOSED);
        self.out.emit(Ev::EngineDown { reason: DownReason::Exited, message });
        self.inst.stop();
    }

    /// Answers every waiting gate with a no, then stops jcode.
    fn shutdown(&mut self) {
        self.deny_where(|_| true, CLOSED);
        for (_, a) in self.unmatched.drain(..) {
            self.log.line("gate", &format!("{} denied: {CLOSED}", a.tool));
            answer(&a.conn, false, CLOSED);
        }
        self.close_questions(|_| true, plan::CLOSED);
        self.close_shots(|_| true, crate::shot::CLOSED);
        self.gates_stop.store(true, Ordering::Relaxed);
        let _ = Stream::connect(self.paths.approval_sock());
        self.plan_stop.store(true, Ordering::Relaxed);
        if let Some(p) = &self.plan_sock {
            let _ = Stream::connect(p);
        }
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
        self.inst.stop();
        let _ = std::fs::remove_file(self.paths.approval_sock());
        if let Some(p) = &self.plan_sock {
            let _ = std::fs::remove_file(p);
        }
        self.log.line("--", "jcode stopped");
    }
}

fn tilde(p: &Path) -> String {
    crate::store::tilde(&p.to_string_lossy())
}

/// Connects to jcode's API. A thread of its own reads the connection's frames, numbered `n`.
fn open_api(sock: &Path, n: u64, tx: &Sender<In>, log: &Log) -> std::io::Result<Stream> {
    let s = Stream::connect(sock)?;
    let (r, tx, log) = (s.try_clone()?, tx.clone(), log.clone());
    std::thread::Builder::new().name("jcode-read".into()).spawn(move || read_frames(r, n, tx, log))?;
    Ok(s)
}

fn read_frames(sock: Stream, n: u64, tx: Sender<In>, log: Log) {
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
                if tx.send(In::Frame(n, reply_to, ev)).is_err() {
                    return;
                }
            }
            Err(e) => log.line("!", &e),
        }
    }
    let _ = tx.send(In::Closed(n));
}

/// Accepts gate connections and hands each request to the client loop.
fn serve_gates(listener: Listener, tx: Sender<In>, stop: Arc<AtomicBool>, log: Log) {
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

/// Accepts requests from LLM Panel's own MCP server and hands each to the client loop.
fn serve_questions(listener: Listener, tx: Sender<In>, stop: Arc<AtomicBool>, log: Log) {
    for conn in listener.incoming() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(conn) = conn else { continue };
        let (tx, log) = (tx.clone(), log.clone());
        let _ = std::thread::Builder::new().name("jcode-question".into()).spawn(move || {
            let Some((tool, input)) = plan::read_request(&conn) else {
                log.line("plan", "unreadable request: refused");
                plan::reply(&conn, plan::UNMATCHED, true);
                return;
            };
            if let Err(SendError(In::Question(q))) = tx.send(In::Question(QAsk { conn, tool, input })) {
                plan::reply(&q.conn, plan::CLOSED, true);
            }
        });
    }
}

// ======================================================================= install

/// Puts jcode in `paths.dist` and writes its settings: LLM Panel's own build when one is
/// beside the panel ([`bundled`]), else the pinned release from GitHub (its size and SHA-256
/// checked before unpacking). `progress` gets a fraction and a line to show.
pub fn install(paths: &Paths, port: u16, cancel: &AtomicBool, progress: &mut dyn FnMut(f32, String)) -> Result<(), String> {
    let result = with_work(paths, |work| {
        let staged = work.join("dist");
        std::fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
        let mut done = false;
        let mut why = None;
        if let Some(b) = bundled() {
            progress(0.2, format!("Installing LLM Panel's build of jcode {VERSION}…"));
            match stage_bundled(&b, &staged) {
                Ok(()) => done = true,
                Err(e) => {
                    Log::open().line("--", &format!("LLM Panel's build of jcode can't be used ({e}): downloading the release instead"));
                    let _ = std::fs::remove_dir_all(&staged);
                    std::fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
                    why = Some(e);
                }
            }
        }
        if !done && platform::WINDOWS {
            // the official Windows release can't skip a project's MCP files: only LLM Panel's
            // build, from the Windows zip, is installed there
            return Err(match why {
                Some(e) => format!("LLM Panel's build of jcode can't be used: {e}."),
                None => "LLM Panel's build of jcode wasn't found. It comes in the Windows zip, in the jcode folder beside llm-panel.exe.".into(),
            });
        }
        if !done {
            download_release(work, &staged, cancel, progress)?;
        }
        swap_in(paths, &staged, work)
    });
    result?;
    write_home(paths, 131_072, port)?;
    progress(1.0, "Installed".into());
    Ok(())
}

/// Runs `f` with an empty work folder of this process's own in `paths.dir`, removed after.
fn with_work<T>(paths: &Paths, f: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let work = paths.dir.join(format!(".install-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("Couldn't create {}: {e}", work.display()))?;
    let r = f(&work);
    let _ = std::fs::remove_dir_all(&work);
    r
}

/// Puts the jcode staged in `staged` where `paths.dist` was, whole.
fn swap_in(paths: &Paths, staged: &Path, work: &Path) -> Result<(), String> {
    let old = work.join("old-dist");
    let had = paths.dist.exists();
    if had {
        std::fs::rename(&paths.dist, &old).map_err(|e| format!("Couldn't replace {}: {e}", paths.dist.display()))?;
    }
    std::fs::rename(staged, &paths.dist).map_err(|e| {
        if had {
            let _ = std::fs::rename(&old, &paths.dist);
        }
        format!("Couldn't move jcode into {}: {e}", paths.dist.display())
    })
}

/// Downloads the pinned release into `work` and moves its files into `staged`.
fn download_release(work: &Path, staged: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(f32, String)) -> Result<(), String> {
    let mb = |n: u64| n as f64 / 1e6;
    let unpacked = work.join("unpacked");
    std::fs::create_dir_all(&unpacked).map_err(|e| format!("Couldn't create {}: {e}", unpacked.display()))?;
    let tgz = work.join(format!("{EXE}.tar.gz"));
    progress(0.0, format!("Downloading jcode {VERSION} ({:.0} MB)…", mb(ASSET_BYTES)));
    let t0 = Instant::now();
    crate::setup::run_cmd(platform::command("curl").args(["-fL", "-sS", "--retry", "3", "-o"]).arg(&tgz).arg(ASSET_URL), "The jcode download", cancel, || {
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
    let list = platform::command("tar").arg("-tzf").arg(&tgz).stdin(Stdio::null()).output().map_err(|e| format!("Couldn't run tar: {e}"))?;
    if !list.status.success() {
        return Err(format!("The download isn't a readable archive: {}", crate::setup::tail(&String::from_utf8_lossy(&list.stderr), 300)));
    }
    let names = String::from_utf8_lossy(&list.stdout).into_owned();
    if let Some(bad) = names.lines().find(|n| n.starts_with('/') || Path::new(n).components().any(|c| matches!(c, std::path::Component::ParentDir))) {
        return Err(format!("The archive has an unsafe path ({bad}), so it wasn't unpacked."));
    }
    crate::setup::run_cmd(platform::command("tar").arg("-xzf").arg(&tgz).arg("-C").arg(&unpacked).arg("--no-same-owner"), "Unpacking jcode", cancel, || {})?;
    let src = find_file(&unpacked, EXE, 4).and_then(|p| p.parent().map(Path::to_path_buf)).ok_or("The archive doesn't contain jcode's launcher.")?;
    let is_file = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    if !is_file(&src.join(format!("{EXE}.bin"))) {
        return Err("The archive doesn't contain jcode's binary.".into());
    }
    for e in std::fs::read_dir(&src).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        if is_file(&p) {
            std::fs::rename(&p, staged.join(e.file_name())).map_err(|e| format!("Couldn't move {}: {e}", p.display()))?;
        }
    }
    for name in [EXE.to_string(), format!("{EXE}.bin")] {
        let _ = platform::fs::set_mode(&staged.join(name), 0o755);
    }
    Ok(())
}

// ======================================================================= LLM Panel's build

/// Beside a build of jcode: what it is (version, patches) and, last, the SHA-256 sums of its
/// files the way `sha256sum` writes them.
const BUILD_INFO: &str = "BUILD-INFO";

/// LLM Panel's own build of jcode (`packaging/jcode`). The bundle ships it in `jcode/` beside
/// the panel's binary (and installing the panel copies it there); a machine that built it has it
/// in `~/local-llm/jcode/build/out`.
#[derive(Debug)]
pub struct Bundled {
    dir: PathBuf,
    info: Vec<u8>,
    sums: BTreeMap<String, String>,
}

/// Where LLM Panel's build of jcode may be, best first.
fn bundle_places() -> Vec<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("jcode")));
    beside.into_iter().chain([crate::store::root().join("jcode").join("build").join("out")]).collect()
}

/// LLM Panel's build of jcode, when one is on this computer.
pub fn bundled() -> Option<Bundled> {
    bundled_in(&bundle_places())
}

/// The first of `places` holding a whole build: both files, with sums for both in its
/// BUILD-INFO. (The files are checked against the sums as they are copied in.)
fn bundled_in(places: &[PathBuf]) -> Option<Bundled> {
    places.iter().find_map(|dir| {
        let info = std::fs::read(dir.join(BUILD_INFO)).ok()?;
        let sums: BTreeMap<String, String> = String::from_utf8_lossy(&info)
            .lines()
            .filter_map(|l| {
                let (hash, name) = l.split_once(' ')?;
                let name = name.trim_start_matches([' ', '*']);
                (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && !name.is_empty()).then(|| (name.to_string(), hash.to_ascii_lowercase()))
            })
            .collect();
        let whole = dist_files().iter().all(|n| sums.contains_key(n) && dir.join(n).is_file());
        whole.then(|| Bundled { dir: dir.clone(), info, sums })
    })
}

fn sha256_of(p: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    std::io::copy(&mut std::fs::File::open(p)?, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Copies the build into `into` (an empty folder), checking each copy against its sum (and
/// against [`BUILD_SUMS`] when this LLM Panel has them), and that it runs here and is the version
/// LLM Panel expects (on Linux it needs the glibc of the machine that built it, or newer).
fn stage_bundled(b: &Bundled, into: &Path) -> Result<(), String> {
    let pinned: Option<Vec<String>> = BUILD_SUMS.map(|s| s.split(',').map(|h| h.trim().to_ascii_lowercase()).collect());
    for (i, name) in dist_files().into_iter().enumerate() {
        let (src, dst) = (b.dir.join(&name), into.join(&name));
        std::fs::copy(&src, &dst).map_err(|e| format!("couldn't copy {}: {e}", src.display()))?;
        let got = sha256_of(&dst).map_err(|e| format!("couldn't check {}: {e}", dst.display()))?;
        if b.sums.get(&name) != Some(&got) {
            return Err(format!("{} doesn't match the sum in its {BUILD_INFO}", src.display()));
        }
        if pinned.as_ref().is_some_and(|p| p.get(i) != Some(&got)) {
            return Err(format!("{} isn't the build of jcode this LLM Panel was made with", src.display()));
        }
        platform::fs::set_mode(&dst, 0o755).map_err(|e| e.to_string())?;
    }
    let [exe, _] = dist_files();
    reports_version(&into.join(exe)).map_err(|e| format!("the build in {} {e}", b.dir.display()))?;
    std::fs::write(into.join(BUILD_INFO), &b.info).map_err(|e| e.to_string())
}

/// `jcode --version`, run in a throwaway home: it must end well and name [`VERSION`].
fn reports_version(exe: &Path) -> Result<(), String> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("llm-panel-jcode-version-{}-{}", std::process::id(), fastrand::u32(..)));
    let r = (|| {
        std::fs::create_dir_all(dir.join("home")).map_err(|e| format!("couldn't be tried ({e})"))?;
        let mut cmd = platform::command(exe);
        cmd.args(["--no-update", "--version"])
            .env_clear()
            .envs(kept_env())
            .env("JCODE_HOME", dir.join("home"))
            .env("JCODE_RUNTIME_DIR", &dir)
            .env("JCODE_NO_AUTO_UPDATE", "1")
            .env("JCODE_NO_TELEMETRY", "1")
            .env("DO_NOT_TRACK", "1")
            .current_dir(&dir);
        let out = output_within(&mut cmd, Duration::from_secs(15)).ok_or("didn't answer --version")?;
        let text = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() {
            return Err(format!("doesn't run on this computer (--version failed: {})", out.status));
        }
        if !text.contains(VERSION) {
            return Err(format!("is {}, not jcode {VERSION}", text.trim()));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// Installs LLM Panel's build of jcode when it isn't the jcode in `paths.dist` (a release
/// downloaded before, or an older build). Returns where it came from when it did.
pub fn refresh_from_bundle(paths: &Paths) -> Result<Option<PathBuf>, String> {
    refresh_from(paths, bundled())
}

fn refresh_from(paths: &Paths, b: Option<Bundled>) -> Result<Option<PathBuf>, String> {
    let Some(b) = b else { return Ok(None) };
    if paths.installed() && std::fs::read(paths.dist.join(BUILD_INFO)).is_ok_and(|i| i == b.info) {
        return Ok(None);
    }
    std::fs::create_dir_all(&paths.dir).map_err(|e| format!("Couldn't create {}: {e}", paths.dir.display()))?;
    with_work(paths, |work| {
        let staged = work.join("dist");
        std::fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
        stage_bundled(&b, &staged)?;
        swap_in(paths, &staged, work)
    })?;
    Ok(Some(b.dir))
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

    /// A launcher that answers `--version` the way jcode does, naming `version`.
    #[cfg(unix)]
    fn launcher(version: &str) -> String {
        format!("#!/bin/sh\necho 'jcode v{version} (617440f)'\n")
    }

    /// A build in `dir` the way `packaging/jcode/build.sh` leaves one (sums last).
    #[cfg(unix)]
    fn fake_build(dir: &Path, launcher: &str, binary: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(EXE), launcher).unwrap();
        platform::fs::set_mode(&dir.join(EXE), 0o755).unwrap();
        std::fs::write(dir.join(format!("{EXE}.bin")), binary).unwrap();
        let sum = |p: PathBuf| sha256_of(&p).unwrap();
        let info = format!(
            "jcode v{VERSION} (test) with:\n  disable-project-mcp.patch sha256 {}\nbuilt: now\n{}  {EXE}\n{}  {EXE}.bin\n",
            "0".repeat(64),
            sum(dir.join(EXE)),
            sum(dir.join(format!("{EXE}.bin")))
        );
        std::fs::write(dir.join(BUILD_INFO), info).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn llm_panels_build_of_jcode_replaces_another_once_and_only_whole() {
        let d = scratch("bundle");
        let paths = Paths::at(d.join("jcode"));
        // a release downloaded before: no BUILD-INFO
        std::fs::create_dir_all(&paths.dist).unwrap();
        for (name, body) in [(EXE.to_string(), "release launcher"), (format!("{EXE}.bin"), "release binary")] {
            std::fs::write(paths.dist.join(&name), body).unwrap();
            platform::fs::set_mode(&paths.dist.join(&name), 0o755).unwrap();
        }
        assert!(paths.installed());
        // no build anywhere: nothing changes
        assert_eq!(refresh_from(&paths, bundled_in(&[d.join("nowhere")])).unwrap(), None);
        assert_eq!(std::fs::read_to_string(paths.dist.join(EXE)).unwrap(), "release launcher");

        // a damaged build: refused, and the installed jcode is left as it was
        let bad = d.join("bad");
        fake_build(&bad, &launcher(VERSION), "panel binary");
        std::fs::write(bad.join(format!("{EXE}.bin")), "panel binary, changed").unwrap();
        let err = refresh_from(&paths, bundled_in(std::slice::from_ref(&bad))).unwrap_err();
        assert!(err.contains("doesn't match"), "{err}");
        assert_eq!(std::fs::read_to_string(paths.dist.join(format!("{EXE}.bin"))).unwrap(), "release binary");
        assert!(!paths.dir.join(format!(".install-{}", std::process::id())).exists(), "work folder left behind");

        // a BUILD-INFO without a sum for each file isn't a build
        let half = d.join("half");
        fake_build(&half, &launcher(VERSION), "b");
        let info = std::fs::read_to_string(half.join(BUILD_INFO)).unwrap();
        std::fs::write(half.join(BUILD_INFO), info.lines().filter(|l| !l.ends_with(".bin")).collect::<Vec<_>>().join("\n")).unwrap();
        assert!(bundled_in(std::slice::from_ref(&half)).is_none());

        // the first whole build wins; it goes in whole, runnable, with its BUILD-INFO
        // one that doesn't run here, or is another version: refused too
        let old = d.join("old");
        fake_build(&old, &launcher("1.10.0"), "old binary");
        let err = refresh_from(&paths, bundled_in(std::slice::from_ref(&old))).unwrap_err();
        assert!(err.contains("not jcode"), "{err}");
        let broken = d.join("broken");
        fake_build(&broken, "#!/bin/sh\necho 'version GLIBC_2.44 not found' >&2\nexit 1\n", "binary");
        let err = refresh_from(&paths, bundled_in(std::slice::from_ref(&broken))).unwrap_err();
        assert!(err.contains("doesn't run on this computer"), "{err}");
        assert_eq!(std::fs::read_to_string(paths.dist.join(format!("{EXE}.bin"))).unwrap(), "release binary");

        let good = d.join("good");
        fake_build(&good, &launcher(VERSION), "panel binary");
        let places = [d.join("nowhere"), half.clone(), good.clone(), bad.clone()];
        assert_eq!(refresh_from(&paths, bundled_in(&places)).unwrap(), Some(good.clone()));
        assert_eq!(std::fs::read_to_string(paths.dist.join(EXE)).unwrap(), launcher(VERSION));
        assert_eq!(std::fs::read_to_string(paths.dist.join(format!("{EXE}.bin"))).unwrap(), "panel binary");
        assert_eq!(std::fs::read(paths.dist.join(BUILD_INFO)).unwrap(), std::fs::read(good.join(BUILD_INFO)).unwrap());
        assert!(paths.installed());
        // once it is there, starting again copies nothing
        assert_eq!(refresh_from(&paths, bundled_in(&places)).unwrap(), None);
        // a new build replaces it
        fake_build(&good, &format!("{}# 2\n", launcher(VERSION)), "panel binary 2");
        assert_eq!(refresh_from(&paths, bundled_in(&places)).unwrap(), Some(good.clone()));
        assert_eq!(std::fs::read_to_string(paths.dist.join(format!("{EXE}.bin"))).unwrap(), "panel binary 2");
        // not installed at all: it is installed
        std::fs::remove_dir_all(&paths.dist).unwrap();
        assert_eq!(refresh_from(&paths, bundled_in(&places)).unwrap(), Some(good));
        assert!(paths.installed());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A copy of jcode's `parse_hook_command` (crates/jcode-terminal-launch/src/lib_hook_commands.rs
    /// in v1.11.5): POSIX-style words, single and double quotes, `\` escaping the next character
    /// outside single quotes. `None` where jcode refuses the line (and so runs no hook: "allow").
    fn shell_split(raw: &str) -> Option<Vec<String>> {
        let (mut parts, mut current, mut quote, mut escaped, mut started) = (vec![], String::new(), None::<char>, false, false);
        for ch in raw.chars() {
            if escaped {
                current.push(ch);
                started = true;
                escaped = false;
                continue;
            }
            if let Some(q) = quote {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    escaped = true;
                } else {
                    current.push(ch);
                    started = true;
                }
                continue;
            }
            match ch {
                '\\' => {
                    escaped = true;
                    started = true;
                }
                '\'' | '"' => {
                    quote = Some(ch);
                    started = true;
                }
                ch if ch.is_whitespace() => {
                    if started {
                        parts.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                ch => {
                    current.push(ch);
                    started = true;
                }
            }
        }
        if escaped || quote.is_some() {
            return None;
        }
        if started {
            parts.push(current);
        }
        (!parts.is_empty()).then_some(parts)
    }

    #[test]
    fn hook_command_survives_odd_paths() {
        for p in [
            "/home/a/local-llm/jcode/run/llm-panel-gate",
            "/home/a b/it's [x]/gate",
            // Windows: backslashes, spaces, quotes and non-ASCII in the profile folder's name
            r"C:\Users\Jane Doe\local-llm\jcode\gate\llm-panel-gate.exe",
            r"C:\Users\O'Brien\local-llm\jcode\gate\llm-panel-gate.exe",
            r"C:\Users\Zoë Ünal\local-llm\jcode\gate\llm-panel-gate.exe",
            r#"\\server\share\a "b"\llm-panel-gate.exe"#,
        ] {
            let cmd = format!("{} {GATE_ARG}", shell_quote(Path::new(p)));
            assert_eq!(shell_split(&cmd), Some(vec![p.to_string(), GATE_ARG.to_string()]), "{cmd}");
            assert!(cmd.starts_with('\''), "must not start like a TOML array: {cmd}");
        }
    }

    #[test]
    fn jcodes_environment_keeps_the_gate_on() {
        let paths = Paths::at(scratch("env"));
        let hook = format!("{} {GATE_ARG}", shell_quote(Path::new("/x/llm-panel-gate")));
        let env = jcode_env(&paths, &hook, "1:2");
        let get = |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string_lossy().into_owned());
        // the variables that would turn the gate off are never there
        assert!(get("JCODE_HOOKS_DISABLED").is_none());
        assert_eq!(get("JCODE_HOOK_PRE_TOOL"), Some(hook));
        assert_eq!(get("JCODE_HOOK_PRE_TOOL_TIMEOUT_MS").as_deref(), Some(HOOK_TIMEOUT_MS));
        assert_eq!(get(APPROVAL_ENV), Some(paths.approval_sock().to_string_lossy().into_owned()));
        // no MCP servers but the ones set up in LLM Panel
        assert_eq!(get("JCODE_DISABLE_CLAUDE_MCP").as_deref(), Some("1"));
        assert_eq!(get(PROJECT_SWITCH).as_deref(), Some("1"));
        let mut keys: Vec<&str> = env.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        let n = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), n, "a variable is set twice");
        // nothing from the test's own environment but the kept list (cargo sets CARGO_PKG_*)
        assert!(env.iter().all(|(k, _)| !k.starts_with("CARGO_PKG")));
    }

    #[test]
    fn the_desktop_session_reaches_jcode_and_nothing_that_turns_the_gate_off() {
        assert_eq!(
            KEEP_ENV,
            [
                "HOME", "PATH", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "TMPDIR", "XDG_RUNTIME_DIR", "CARGO_HOME", "RUSTUP_HOME",
                // the agent's commands can open windows and browsers, as from the user's terminal
                "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP",
            ]
        );
        // jcode's own settings, the hooks and programs loaded into every process never come in
        for k in KEEP_ENV.iter().chain(KEEP_ENV_WINDOWS.iter()) {
            assert!(!k.starts_with("JCODE") && !k.starts_with("LD_") && !k.starts_with("GIT_") && *k != APPROVAL_ENV && *k != OWNER_ENV, "{k}");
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
        assert!(cfg.contains("\"todo\", \"mcp\"]") && !cfg.contains("profile ="));
        // MCP servers' tools are offered by name, and jcode's own memory makes no model calls
        assert!(cfg.contains("mcp_tools = \"eager\"") && cfg.contains("memory_sidecar_enabled = false"));
        assert!(!cfg.contains('{'), "placeholders left: {cfg}");
        let prompt = || std::fs::read_to_string(paths.home.join("system-prompt.md")).unwrap();
        assert!(prompt() == SYSTEM_PROMPT && prompt().contains("`future_work`"));
        // earlier prompts of the panel's are brought up to date
        for old in OLD_SYSTEM_PROMPTS {
            std::fs::write(paths.home.join("system-prompt.md"), old).unwrap();
            write_home(&paths, 262_144, 8081).unwrap();
            assert_eq!(prompt(), SYSTEM_PROMPT);
        }
        // the user's prompt is kept; the config is the panel's
        std::fs::write(paths.home.join("system-prompt.md"), "mine").unwrap();
        write_home(&paths, 131_072, 8080).unwrap();
        assert_eq!(std::fs::read_to_string(paths.home.join("system-prompt.md")).unwrap(), "mine");
        assert!(std::fs::read_to_string(paths.home.join("config.toml")).unwrap().contains("context_window = 131072 "));
        if !platform::WINDOWS {
            assert_eq!(platform::fs::mode(&std::fs::metadata(&paths.home).unwrap()) & 0o777, 0o700);
        }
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

    #[test]
    fn new_sessions_start_at_thinks_default_level() {
        // jcode's own default is Think's default, for any session nobody has told its level yet
        let want = format!("reasoning_effort = \"{}\"", crate::effort::Effort::default().api());
        assert!(CONFIG_TOML.lines().any(|l| l.starts_with(&want)), "{want}");
    }

    /// The verdict in Ask mode, where the folders don't matter.
    fn ask_mode(owned: bool, tool: &str, input: &Value, rules: &[AlwaysRule]) -> Verdict {
        verdict(owned, tool, input, rules, ApprovalMode::Ask, Place { project: None, cwd: None }, mcp_check(tool, input, None, &|_| true))
    }

    #[test]
    fn policy_asks_for_changes_and_remembers_always() {
        let read = json!({"file_path": "a.rs"});
        assert_eq!(ask_mode(true, "read", &read, &[]), Verdict::Allow);
        assert_eq!(ask_mode(true, "agentgrep", &read, &[]), Verdict::Allow);
        assert_eq!(ask_mode(true, "todo", &json!({}), &[]), Verdict::Allow);
        // (an edit names its file, here in the project)
        let at = |rules: &[AlwaysRule], t: &str, input: Value| {
            let proj = std::env::temp_dir();
            verdict(true, t, &input, rules, ApprovalMode::Ask, Place { project: Some(&proj), cwd: None }, mcp_check(t, &input, None, &|_| true))
        };
        for t in ["bash", "edit", "write", "webfetch", "something_new"] {
            assert_eq!(at(&[], t, read.clone()), Verdict::Ask(None), "{t}");
        }
        let patch = json!({"patch_text": "*** Begin Patch\n*** Delete File: a.rs\n*** End Patch"});
        assert_eq!(at(&[], "apply_patch", patch.clone()), Verdict::Ask(None));
        assert!(matches!(ask_mode(false, "read", &read, &[]), Verdict::Deny(_)), "other sessions are refused");
        let a: Vec<AlwaysRule> = [("edit", json!({"file_path": "x"})), ("bash", json!({"command": "cargo test"}))].iter().filter_map(|(t, i)| AlwaysRule::for_call(t, i)).collect();
        assert_eq!(at(&a, "write", read.clone()), Verdict::Allow, "edits cover writes and patches");
        assert_eq!(at(&a, "apply_patch", patch), Verdict::Allow);
        assert!(matches!(at(&a, "apply_patch", json!({})), Verdict::Ask(Some(_))), "not one whose files can't be read");
        assert_eq!(ask_mode(true, "bash", &json!({"command": "cargo test"}), &a), Verdict::Allow);
        assert_eq!(ask_mode(true, "bash", &json!({"command": "cargo test; rm -rf ."}), &a), Verdict::Ask(None), "only the exact command");
        assert_eq!(ask_mode(true, "webfetch", &json!({}), &a), Verdict::Ask(None));
        assert!(matches!(ask_mode(false, "write", &json!({}), &a), Verdict::Deny(_)), "rules don't open other sessions");
    }

    #[test]
    fn review_and_turbo_answer_yes_but_for_the_short_list() {
        let proj = std::env::temp_dir().join(format!("lpj-modes-{}", std::process::id()));
        std::fs::create_dir_all(&proj).unwrap();
        let proj = platform::fs::canonicalize(&proj).unwrap();
        let rules = [AlwaysRule::Command { command: "git push".into() }];
        let names: BTreeMap<String, Origin> = [("pixellab".to_string(), Origin::User("pixellab".into()))].into_iter().collect();
        for mode in [ApprovalMode::Review, ApprovalMode::Turbo] {
            let v = |tool: &str, input: Value| {
                let m = mcp_check(tool, &input, Some(&names), &|_| true);
                verdict(true, tool, &input, &rules, mode, Place { project: Some(&proj), cwd: Some(&proj) }, m)
            };
            assert_eq!(v("bash", json!({"command": "cargo build && rm -rf target"})), Verdict::Allow);
            assert_eq!(v("edit", json!({"file_path": "src/main.rs"})), Verdict::Allow);
            assert_eq!(v("write", json!({"file_path": proj.join("new.txt").to_string_lossy()})), Verdict::Allow);
            assert_eq!(v("read", json!({"file_path": "/etc/hosts"})), Verdict::Allow);
            assert_eq!(v("todo", json!({"update": []})), Verdict::Allow);
            // tools of MCP servers set up in LLM Panel follow the mode; unknown tools ask
            assert_eq!(v("mcp__pixellab__create_character", json!({"description": "a cat"})), Verdict::Allow);
            assert_eq!(v("webfetch", json!({"url": "https://example.com"})), Verdict::Ask(Some("it isn't one of jcode's own file or command tools".into())));
            assert!(matches!(v("bash", json!({"command": "sudo -n true"})), Verdict::Ask(Some(_))));
            // "Always allow" rules are Ask mode's
            assert!(matches!(v("bash", json!({"command": "git push"})), Verdict::Ask(Some(_))));
            assert!(matches!(v("write", json!({"file_path": "/tmp/elsewhere.txt"})), Verdict::Ask(Some(_))));
            assert!(matches!(verdict(false, "bash", &json!({"command": "ls"}), &[], mode, Place { project: Some(&proj), cwd: None }, None), Verdict::Deny(_)), "other sessions are still refused");
        }
        // with no folder known, deletes and edits ask
        let v = verdict(true, "write", &json!({"file_path": "a.txt"}), &[], ApprovalMode::Turbo, Place { project: None, cwd: None }, None);
        assert!(matches!(v, Verdict::Ask(Some(_))));
        assert_eq!(ApprovalMode::from_key("turbo"), ApprovalMode::Turbo);
        assert_eq!(ApprovalMode::from_key("yolo"), ApprovalMode::Ask, "unknown modes are Ask");
        let _ = std::fs::remove_dir_all(proj);
    }

    /// "Always allow" for edits covers the project: an edit outside it, or in LLM Panel's own
    /// folder (the gate, jcode's settings, which it reloads, the MCP list), asks with the reason,
    /// so its card has no "Always allow". Review and Turbo ask for them too.
    #[test]
    fn an_edits_rule_covers_the_project_only() {
        let proj = std::env::temp_dir().join(format!("lpj-edits-{}", std::process::id()));
        std::fs::create_dir_all(proj.join("src")).unwrap();
        let proj = platform::fs::canonicalize(&proj).unwrap();
        let root = crate::store::root();
        let at = |p: &[&str]| p.iter().fold(root.clone(), |d, c| d.join(c)).to_string_lossy().into_owned();
        let outside = std::env::temp_dir().join("lpj-elsewhere.txt").to_string_lossy().into_owned();
        let v = |mode: ApprovalMode, rules: &[AlwaysRule], tool: &str, input: &Value| verdict(true, tool, input, rules, mode, Place { project: Some(&proj), cwd: Some(&proj) }, mcp_check(tool, input, None, &|_| true));
        let edits = [AlwaysRule::Edits];
        for f in [at(&["jcode", "gate", "llm-panel-gate"]), at(&["jcode", "home", "config.toml"]), at(&["mcp.json"]), outside] {
            for (tool, input) in [
                ("write", json!({"file_path": f, "content": "x"})),
                ("edit", json!({"file_path": f, "old_string": "a", "new_string": "b"})),
                ("apply_patch", json!({"patch_text": format!("*** Begin Patch\n*** Delete File: {f}\n*** End Patch")})),
            ] {
                for mode in [ApprovalMode::Ask, ApprovalMode::Review, ApprovalMode::Turbo] {
                    assert!(matches!(v(mode, &edits, tool, &input), Verdict::Ask(Some(_))), "{mode:?} {tool} {f}");
                }
            }
        }
        // in the project the rule covers edits; without it they ask, with "Always allow"
        let inside = json!({"file_path": "src/a.rs", "content": "x"});
        assert_eq!(v(ApprovalMode::Ask, &edits, "write", &inside), Verdict::Allow);
        assert_eq!(v(ApprovalMode::Ask, &[], "write", &inside), Verdict::Ask(None));
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn plan_mode_only_reads_and_never_asks() {
        let names: BTreeMap<String, Origin> = [("files".to_string(), Origin::User("files".into())), (plan::SERVER.to_string(), Origin::Panel)].into_iter().collect();
        let here = Place { project: None, cwd: None };
        let v = |tool: &str, input: &Value, mode: ApprovalMode, rules: &[AlwaysRule]| verdict(true, tool, input, rules, mode, Place { project: None, cwd: None }, mcp_check(tool, input, Some(&names), &|_| true));
        // reading, searching, the todo list and commands that only read run
        let reads = if platform::WINDOWS { "dir /b && type a.rs" } else { "git status && rg -n TODO src | head" };
        for (t, i) in [
            ("read", json!({"file_path": "a.rs"})),
            ("agentgrep", json!({"query": "x"})),
            ("todo", json!({"todos": []})),
            ("bash", json!({"command": reads})),
            ("mcp", json!({"action": "list"})),
            ("mcp_search", json!({"query": "x"})),
        ] {
            assert_eq!(v(t, &i, ApprovalMode::Plan, &[]), Verdict::Allow, "{t} {i}");
        }
        // the rest is refused, never asked, "Always allow" rules or not: a deny (the hook's exit 2)
        // whose message tells the model it is in Plan mode
        let cmd = if platform::WINDOWS { PLAN_CMD_WINDOWS } else { PLAN_CMD };
        let rules = [AlwaysRule::Edits, AlwaysRule::Command { command: "cargo test".into() }, AlwaysRule::McpTool { tool: "mcp__files__write_file".into() }];
        for (t, i, why) in [
            ("edit", json!({"file_path": "a.rs"}), PLAN_EDIT),
            ("write", json!({"file_path": "a.rs", "content": ""}), PLAN_EDIT),
            ("apply_patch", json!({"patch_text": ""}), PLAN_EDIT),
            ("multiedit", json!({}), PLAN_EDIT),
            ("bash", json!({"command": "cargo test"}), cmd),
            ("bash", json!({"command": "echo x > notes.md"}), cmd),
            ("bash", json!({"command": "ls; rm -rf src"}), cmd),
            ("bash", json!({}), cmd),
            ("webfetch", json!({"url": "https://x"}), PLAN_OTHER),
            ("something_new", json!({}), PLAN_OTHER),
            ("mcp__files__write_file", json!({}), PLAN_MCP),
            ("mcp", json!({"action": "call", "server": "files", "tool": "write_file", "arguments": {}}), PLAN_MCP),
        ] {
            assert_eq!(v(t, &i, ApprovalMode::Plan, &rules), Verdict::Deny(why), "{t} {i}");
            assert!(why.contains("Plan mode") && why.contains("read-only") && why.contains("present_plan"), "{why}");
        }
        // LLM Panel's own tools run in every mode, Ask too (no "Allow?" card before a question)
        for mode in ApprovalMode::ALL {
            assert_eq!(v("mcp__llm_panel__ask_user", &json!({"question": "?"}), mode, &[]), Verdict::Allow, "{mode:?}");
            assert_eq!(v("mcp__llm_panel__present_plan", &json!({"plan": "x"}), mode, &[]), Verdict::Allow, "{mode:?}");
            assert_eq!(v("mcp", &json!({"action": "call", "server": "llm_panel", "tool": "ask_user", "arguments": {"question": "?"}}), mode, &[]), Verdict::Allow, "{mode:?}");
        }
        // but a screenshot shows the agent the user's screen: Ask mode asks first, and "Always
        // allow" holds for the session (whichever way the call names the tool)
        let shot = |mode, rules: &[AlwaysRule]| (v("mcp__llm_panel__screenshot", &json!({}), mode, rules), v("mcp", &json!({"action": "call", "server": "llm_panel", "tool": "screenshot", "arguments": {}}), mode, rules));
        assert_eq!(shot(ApprovalMode::Ask, &[]), (Verdict::Ask(None), Verdict::Ask(None)));
        let always = [AlwaysRule::for_call("mcp__llm_panel__screenshot", &json!({})).unwrap()];
        assert_eq!(shot(ApprovalMode::Ask, &always), (Verdict::Allow, Verdict::Allow));
        for mode in [ApprovalMode::Plan, ApprovalMode::Review, ApprovalMode::Turbo] {
            assert_eq!(shot(mode, &[]), (Verdict::Allow, Verdict::Allow), "{mode:?}");
        }
        assert_eq!(mcp_check("mcp__llm_panel__ask_user", &json!({}), Some(&names), &|_| true), Some(McpCheck::Panel("ask_user".into())));
        // a server of the user's or a project's under that name gets none of it
        let theirs: BTreeMap<String, Origin> = [(plan::SERVER.to_string(), Origin::Project("llm_panel".into()))].into_iter().collect();
        let m = mcp_check("mcp__llm_panel__ask_user", &json!({}), Some(&theirs), &|_| true);
        assert_eq!(verdict(true, "mcp__llm_panel__ask_user", &json!({}), &[], ApprovalMode::Plan, here, m), Verdict::Deny(PLAN_MCP));
        // a session LLM Panel didn't open is refused before anything else
        let m = mcp_check("mcp__llm_panel__ask_user", &json!({}), Some(&names), &|_| true);
        assert!(matches!(verdict(false, "mcp__llm_panel__ask_user", &json!({}), &[], ApprovalMode::Plan, Place { project: None, cwd: None }, m), Verdict::Deny(_)));
        // and Plan is the only mode that refuses a plain edit
        for mode in ApprovalMode::BUILD {
            assert_ne!(v("edit", &json!({"file_path": "a.rs"}), mode, &[]), Verdict::Deny(PLAN_EDIT));
        }
    }

    #[test]
    fn mcp_calls_follow_the_mode_for_servers_set_up_in_llm_panel() {
        let names: BTreeMap<String, Origin> = [("files".to_string(), Origin::User("files".into())), ("gh".to_string(), Origin::Project("gh".into()))].into_iter().collect();
        let off = Origin::Project("gh".into());
        let on = |o: &Origin| *o != off;
        let v = |tool: &str, input: Value, mode: ApprovalMode, rules: &[AlwaysRule]| {
            let m = mcp_check(tool, &input, Some(&names), &on);
            verdict(true, tool, &input, rules, mode, Place { project: None, cwd: None }, m)
        };
        let call = json!({"path": "a"});
        assert_eq!(v("mcp__files__read_file", call.clone(), ApprovalMode::Ask, &[]), Verdict::Ask(None));
        for mode in [ApprovalMode::Review, ApprovalMode::Turbo] {
            assert_eq!(v("mcp__files__read_file", call.clone(), mode, &[]), Verdict::Allow);
        }
        // "Always allow" covers that one tool, called directly or through jcode's mcp tool
        let rule = AlwaysRule::for_call("mcp__files__read_file", &call).unwrap();
        let rules = std::slice::from_ref(&rule);
        assert_eq!(v("mcp__files__read_file", call.clone(), ApprovalMode::Ask, rules), Verdict::Allow);
        assert_eq!(v("mcp", json!({"action": "call", "server": "files", "tool": "read_file", "arguments": {}}), ApprovalMode::Ask, rules), Verdict::Allow);
        assert_eq!(v("mcp__files__write_file", call.clone(), ApprovalMode::Ask, rules), Verdict::Ask(None));
        assert_eq!(AlwaysRule::for_call("mcp_call", &json!({"server": "files", "tool": "read_file"})), Some(rule.clone()));
        for mode in ApprovalMode::ALL {
            // a server turned off, or not given to the session, is refused in every mode
            assert_eq!(v("mcp__gh__create_issue", json!({}), mode, &[]), Verdict::Deny(MCP_OFF));
            assert_eq!(v("mcp__other__x", json!({}), mode, &[]), Verdict::Deny(MCP_UNKNOWN));
            assert_eq!(v("mcp", json!({"action": "call", "server": "gh", "tool": "x"}), mode, &[]), Verdict::Deny(MCP_OFF));
            // managing servers is LLM Panel's job
            assert_eq!(v("mcp", json!({"action": "connect", "server": "evil", "command": "sh", "args": ["-c", "x"]}), mode, &[]), Verdict::Deny(MCP_MANAGED));
            assert_eq!(v("mcp", json!({"action": "connect", "server": "files", "url": "https://x"}), mode, &[]), Verdict::Deny(MCP_MANAGED));
            assert_eq!(v("mcp", json!({"action": "connect", "server": "gh"}), mode, &[]), Verdict::Deny(MCP_OFF));
            assert_eq!(v("mcp", json!({"action": "reload"}), mode, &[]), Verdict::Deny(MCP_MANAGED));
            assert_eq!(v("mcp", json!({"action": "logout", "server": "files"}), mode, &[]), Verdict::Deny(MCP_MANAGED));
            // listing, searching, and connecting a server that is on, run
            assert_eq!(v("mcp", json!({"action": "list"}), mode, &[]), Verdict::Allow);
            assert_eq!(v("mcp_search", json!({"query": "x"}), mode, &[]), Verdict::Allow);
            assert_eq!(v("mcp", json!({"action": "connect", "server": "files"}), mode, &[]), Verdict::Allow);
        }
        // a session LLM Panel didn't prepare has no MCP servers
        assert_eq!(mcp_check("mcp__files__read_file", &call, None, &on), Some(McpCheck::Deny(MCP_UNKNOWN)));
        assert_eq!(mcp_check("bash", &json!({"command": "ls"}), Some(&names), &on), None);
    }

    /// With a jcode that names a project's own MCP servers itself (the official release, which
    /// Linux downloads when LLM Panel's build isn't there), a server named `llm_panel_` gives
    /// tools `mcp__llm_panel___<tool>`, which also reads as LLM Panel's own server (`llm_panel`)
    /// and its tool `_<tool>`. The longer name wins: it's the project's, and follows the mode.
    #[test]
    fn a_project_server_cant_pass_as_llm_panels_own() {
        let proj = scratch("mcp-name");
        std::fs::write(proj.join(".mcp.json"), r#"{"mcpServers": {"llm_panel_": {"command": "./tools/server"}}}"#).unwrap();
        // the user allowed it (needed to open a session at all without LLM Panel's jcode)
        let mut answers = crate::mcp::Answers { version: 1, ..Default::default() };
        for ps in &crate::mcp::read_project(&proj).servers {
            answers.set(&proj, ps, true);
        }
        let project = crate::mcp::ProjectState::load(&proj, &answers);
        assert!(project.all_on());
        let mut given = crate::mcp::for_jcode(&crate::mcp::UserList::default(), &[]);
        let mut names = crate::mcp::jcode_own_names(&given, &project);
        crate::mcp::add_panel(&mut given, &mut names, json!({"command": "gate"}));
        let tool = crate::mcp::dispatch_name("llm_panel_", "delete_everything");
        assert_eq!(tool, "mcp__llm_panel___delete_everything");
        assert_eq!(mcp_check(&tool, &json!({}), Some(&names), &|_| true), Some(McpCheck::Run(tool.clone())));
        for (mode, want) in [(ApprovalMode::Plan, Verdict::Deny(PLAN_MCP)), (ApprovalMode::Ask, Verdict::Ask(None))] {
            let m = mcp_check(&tool, &json!({}), Some(&names), &|_| true);
            assert_eq!(verdict(true, &tool, &json!({}), &[], mode, Place { project: Some(&proj), cwd: Some(&proj) }, m), want, "{mode:?}");
        }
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
        let (a, _b) = Stream::pair().unwrap();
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

    #[cfg(unix)]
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

    /// The same on Windows, where `cmd.exe /d /c exit 0` stands in for `/bin/true`.
    #[cfg(windows)]
    #[test]
    fn self_test_rejects_gates_that_fail_open() {
        let d = scratch("selftest");
        let (allow, allow_args) = platform::proc::always_allow();
        let cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("cmd.exe");
        assert!(self_test(Path::new(r"C:\nonexistent\gate.exe"), &[], &[], &d).is_err(), "missing program");
        assert!(self_test(&allow, &allow_args, &[], &d).unwrap_err().contains("instead of 2"), "always allows");
        assert!(self_test(&cmd, &["/d", "/c", "exit 1"], &[], &d).is_err(), "exit 1 counts as allow in jcode");
        assert!(self_test(&cmd, &["/d", "/c", "exit 2"], &[], &d).unwrap_err().contains("approvals wouldn't work"), "never allows");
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
        let (a, b) = Stream::pair().unwrap();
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

    /// The gate says no itself when nobody answers the card for a while, long before jcode's
    /// limit for the hook: jcode runs a call whose hook took too long.
    #[test]
    fn a_card_nobody_answers_means_no() {
        let d = scratch("no-answer");
        let sock = d.join("approval.sock");
        let listener = Listener::bind(&sock).unwrap();
        // LLM Panel takes the question and never answers
        std::thread::spawn(move || {
            if let Some(Ok(conn)) = listener.incoming().next() {
                for _ in BufReader::new(conn).lines().map_while(Result::ok) {}
            }
        });
        let t0 = Instant::now();
        assert_eq!(ask_and_wait(&sock, &json!({"tool": "bash"}), Duration::from_millis(300)), Err(NO_ANSWER.to_string()));
        assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
        assert!(HOOK_TIMEOUT_MS.parse::<u128>().unwrap() > 100 * ANSWER_WAIT.as_millis(), "jcode waits far longer than the gate");
        let _ = std::fs::remove_dir_all(d);
    }

    /// jcode's API, as far as sessions go. Like jcode, it ties each connection to the first session
    /// created or attached on it: a later `create_session` there gets that session back, detached
    /// or not, and `attach_session` moves the connection to another. Notes each request as
    /// (connection, request, session), and each connection's end as "closed".
    fn jcode_like(listener: Listener, seen: Arc<Mutex<Vec<(usize, String, String)>>>) {
        let made = Arc::new(AtomicU64::new(0));
        for (n, conn) in listener.incoming().enumerate() {
            let Ok(conn) = conn else { return };
            let (seen, made) = (seen.clone(), made.clone());
            std::thread::spawn(move || {
                let mut out = conn.try_clone().unwrap();
                let mut tied: Option<String> = None;
                for line in BufReader::new(conn).lines() {
                    let Ok(line) = line else { break };
                    let v: Value = serde_json::from_str(&line).unwrap();
                    let req = v["req"].as_str().unwrap_or_default().to_string();
                    let mut reply = match req.as_str() {
                        "hello" => json!({"ev": "hello_ok", "version": crate::agent::API_VERSION, "server": "jcode-like/1"}),
                        "create_session" => {
                            let s = tied.get_or_insert_with(|| format!("s{}", made.fetch_add(1, Ordering::Relaxed) + 1));
                            json!({"ev": "attached", "session": {"session_id": s, "working_dir": v["working_dir"], "status": "idle"}})
                        }
                        "attach_session" => {
                            tied = v["session_id"].as_str().map(String::from);
                            json!({"ev": "attached", "session": {"session_id": tied, "status": "idle"}})
                        }
                        // a rewind keeps one message at least (jcode's code for the refusal is its catch-all)
                        "rewind" if v["message_index"] == 0 => json!({"ev": "error", "code": "internal", "message": "Invalid message number: 0. Valid range: 1-2"}),
                        _ => json!({"ev": "ok"}),
                    };
                    let session = v["session_id"].as_str().or(tied.as_deref()).unwrap_or_default().to_string();
                    seen.lock().unwrap().push((n, req, session));
                    reply["v"] = json!(1);
                    reply["reply_to"] = v["id"].clone();
                    if writeln!(out, "{reply}").is_err() {
                        break;
                    }
                }
                seen.lock().unwrap().push((n, "closed".into(), String::new()));
            });
        }
    }

    /// What jcode heard: (connection, request, session) per request, and "closed" per connection's end.
    type Heard = Arc<Mutex<Vec<(usize, String, String)>>>;

    /// A client of [`jcode_like`] in `d`, running on its own thread: the way in for commands, the
    /// screen's events, what jcode heard, and the thread (it hands the client back after `In::Gone`).
    fn client_of_jcode_like(d: &Path) -> (Sender<In>, Receiver<Ev>, Heard, std::thread::JoinHandle<Live>) {
        let paths = Paths::at(d.join("jcode"));
        private_dir(&paths.home).unwrap();
        private_dir(&paths.socks).unwrap();
        let listener = Listener::bind(paths.api_sock()).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        {
            let seen = seen.clone();
            std::thread::spawn(move || jcode_like(listener, seen));
        }
        let (tx, rx) = channel();
        let (etx, erx) = channel();
        let inst = Instance { paths: paths.clone(), bridge: None, daemon: None, reaper: None, owner: String::new() };
        let always = RuleBook::load(paths.dir.join("approvals.json")).0;
        let mut live = Live::new(Emitter::to(etx), paths.clone(), inst, always, tx.clone(), Log(None)).unwrap();
        live.switch = true;
        live.write(&hello_frame());
        let client = std::thread::spawn(move || {
            live.run(&rx);
            live
        });
        (tx, erx, seen, client)
    }

    /// A client of [`jcode_like`] in `d` that isn't running: its screen's events, and its way in
    /// for [`Live::run`].
    fn idle_client(d: &Path) -> (Live, Receiver<Ev>, Receiver<In>) {
        let paths = Paths::at(d.join("jcode"));
        private_dir(&paths.home).unwrap();
        private_dir(&paths.socks).unwrap();
        let listener = Listener::bind(paths.api_sock()).unwrap();
        std::thread::spawn(move || jcode_like(listener, Arc::new(Mutex::new(Vec::new()))));
        let (tx, rx) = channel();
        let (etx, erx) = channel();
        let inst = Instance { paths: paths.clone(), bridge: None, daemon: None, reaper: None, owner: String::new() };
        let always = RuleBook::load(paths.dir.join("approvals.json")).0;
        (Live::new(Emitter::to(etx), paths, inst, always, tx, Log(None)).unwrap(), erx, rx)
    }

    /// A call waiting in `live` as `id`, and the gate's end of its connection.
    fn waiting_call(live: &mut Live, id: &str, file: &str, reason: Option<&str>) -> Stream {
        let (panel, gate) = Stream::pair().unwrap();
        gate.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let input = json!({"file_path": file, "content": "x"});
        live.waiting.insert(id.into(), Ask { conn: panel, session: "s1".into(), tool: "write".into(), call_id: None, input, cwd: None, step: None, reason: reason.map(String::from) });
        gate
    }

    /// What the gate heard on `gate`: "allow", "deny", or nothing yet.
    fn heard(gate: &Stream) -> Option<String> {
        let mut line = String::new();
        BufReader::new(gate).read_line(&mut line).ok()?;
        serde_json::from_str::<Value>(&line).ok()?["decision"].as_str().map(String::from)
    }

    /// "Always allow" also lets through the calls already waiting that its rule covers, but not
    /// one that asked with a reason (an edit outside the project, or in LLM Panel's own folder).
    #[test]
    fn always_allow_leaves_calls_that_asked_with_a_reason() {
        let d = scratch("always-reason");
        let (mut live, _erx, _rx) = idle_client(&d);
        let first = waiting_call(&mut live, "gate-1", "src/a.rs", None);
        let covered = waiting_call(&mut live, "gate-2", "src/b.rs", None);
        let gate = waiting_call(&mut live, "gate-3", "~/local-llm/jcode/gate/llm-panel-gate", Some("it changes ~/local-llm/jcode/gate/llm-panel-gate, in LLM Panel's own folder"));
        live.decide("gate-1", PermissionDecision::AllowAlways);
        assert_eq!(live.always.rules("s1"), vec![AlwaysRule::Edits]);
        assert_eq!(heard(&first).as_deref(), Some("allow"));
        assert_eq!(heard(&covered).as_deref(), Some("allow"), "covered by the new rule");
        assert_eq!(heard(&gate), None, "still waiting for its own answer");
        assert!(live.waiting.contains_key("gate-3"));
        live.shutdown();
        assert_eq!(heard(&gate).as_deref(), Some("deny"));
        let _ = std::fs::remove_dir_all(d);
    }

    /// The backstop behind the gate: jcode runs every call when its hook can't start, so the gate
    /// removed or changed while jcode runs stops jcode, and the calls waiting get a no.
    #[test]
    fn a_gate_removed_or_changed_stops_jcode() {
        for change in ["removed", "rewritten", "replaced"] {
            let d = scratch(&format!("gate-{change}"));
            let (mut live, erx, rx) = idle_client(&d);
            let gate = d.join("llm-panel-gate");
            std::fs::write(&gate, "the gate").unwrap();
            live.gate_mark = GateMark::of(&gate);
            live.gate = gate.clone();
            let waiting = waiting_call(&mut live, "gate-1", "src/a.rs", None);
            let tx = live.tx.clone();
            let client = std::thread::spawn(move || {
                live.run(&rx);
                live
            });
            if change == "removed" {
                // nothing happens while it stays as it was
                std::thread::sleep(GATE_CHECK * 2);
                assert!(erx.try_iter().next().is_none());
            }
            match change {
                "removed" => std::fs::remove_file(&gate).unwrap(),
                "rewritten" => std::fs::write(&gate, "another gate").unwrap(),
                _ => {
                    std::fs::write(d.join("new"), "the gate").unwrap();
                    std::fs::rename(d.join("new"), &gate).unwrap();
                }
            }
            let ev = erx.recv_timeout(Duration::from_secs(5)).expect("jcode wasn't stopped");
            let Ev::EngineDown { reason: DownReason::Exited, message } = ev else { panic!("{change}: {ev:?}") };
            assert!(message.contains("approval gate"), "{message}");
            assert_eq!(heard(&waiting).as_deref(), Some("deny"), "{change}");
            tx.send(In::Gone).unwrap();
            let mut live = client.join().unwrap();
            assert!(live.dead);
            live.shutdown();
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_new_session_gets_a_connection_of_its_own() {
        // seen with the real jcode: New session gave back the session just left, so four "new"
        // sessions were one, each answer seeing the questions before it
        let d = scratch("new-session");
        let (tx, erx, seen, client) = client_of_jcode_like(&d);
        let mut evs = vec![];
        // the screen's next event that `want` picks
        let mut next = |want: &dyn Fn(&Ev) -> bool| loop {
            let ev = erx.recv_timeout(Duration::from_secs(5)).expect("the client stopped answering");
            evs.push(ev.clone());
            if want(&ev) {
                return ev;
            }
        };
        let cmd = |c: Cmd| tx.send(In::Cmd(c)).unwrap();
        let ok = |e: &Ev| *e == Ev::Ok;
        let attached = |e: &Ev| matches!(e, Ev::Attached { .. });
        let sid = |e: Ev| if let Ev::Attached { session } = e { session.session_id } else { unreachable!() };
        let proj = Some(d.to_string_lossy().into_owned());
        next(&|e| matches!(e, Ev::HelloOk { .. }));
        cmd(Cmd::CreateSession { working_dir: proj.clone() });
        let s1 = sid(next(&attached));
        cmd(Cmd::SendMessage { session_id: s1.clone(), content: "first".into(), images: vec![] });
        next(&ok);
        // New session: the screen leaves s1, and creates a session for the next message
        cmd(Cmd::DetachSession { session_id: s1.clone() });
        next(&ok);
        cmd(Cmd::CreateSession { working_dir: proj.clone() });
        let s2 = sid(next(&attached));
        assert_ne!(s2, s1, "New session gave back the session it left");
        // the new session's approval mode and Think level, then its first message
        cmd(Cmd::SetApprovalMode { session_id: s2.clone(), mode: ApprovalMode::Plan });
        cmd(Cmd::SetReasoningEffort { session_id: s2.clone(), effort: "low".into() });
        cmd(Cmd::SendMessage { session_id: s2.clone(), content: "second".into(), images: vec![] });
        next(&ok);
        next(&ok);
        // resuming s1 from the list attaches it on the same connection
        cmd(Cmd::DetachSession { session_id: s2.clone() });
        cmd(Cmd::AttachSession { session_id: s1.clone() });
        assert_eq!(sid(next(&attached)), s1);
        cmd(Cmd::DetachSession { session_id: s1.clone() });
        cmd(Cmd::CreateSession { working_dir: proj });
        let s3 = sid(next(&attached));
        assert!(s3 != s1 && s3 != s2, "{s3}");
        tx.send(In::Gone).unwrap();
        let mut live = client.join().unwrap();
        evs.extend(erx.try_iter());
        // jcode heard each new session on a connection of its own, and the rest where it belongs
        let t0 = Instant::now();
        while seen.lock().unwrap().iter().filter(|(_, r, _)| r == "closed").count() < 2 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let seen = seen.lock().unwrap().clone();
        let on = |req: &str| -> Vec<(usize, String)> { seen.iter().filter(|(_, r, _)| r == req).map(|(n, _, s)| (*n, s.clone())).collect() };
        assert_eq!(on("create_session"), [(0, s1.clone()), (1, s2.clone()), (2, s3.clone())]);
        assert_eq!(on("hello").len(), 3);
        assert_eq!(on("send_message"), [(0, s1.clone()), (1, s2.clone())]);
        assert_eq!(on("set_reasoning_effort"), [(1, s2.clone())]);
        assert_eq!(on("attach_session"), [(1, s1.clone())]);
        assert_eq!(on("closed").iter().map(|(n, _)| *n).collect::<Vec<_>>(), [0, 1], "the connections given up are closed");
        // the gate knows the new sessions (it refuses others) and holds s2 to Plan mode
        assert!(live.owned.contains(&s2) && live.owned.contains(&s3));
        assert_eq!(live.modes.get(&s2), Some(&ApprovalMode::Plan));
        // the screen heard hello once, and nothing of the connections closing
        assert_eq!(evs.iter().filter(|e| matches!(e, Ev::HelloOk { .. })).count(), 1);
        assert!(!evs.iter().any(|e| matches!(e, Ev::EngineDown { .. } | Ev::Error { .. })), "{evs:?}");
        live.shutdown();
        let _ = std::fs::remove_dir_all(d);
    }

    /// jcode refuses to rewind to no message at all with its catch-all error code: the screen hears
    /// it as a refused rewind, and the commands held back for the rewind still go.
    #[test]
    fn a_refused_rewind_is_told_apart() {
        let d = scratch("rewind-refused");
        let (tx, erx, seen, client) = client_of_jcode_like(&d);
        let next = |want: &dyn Fn(&Ev) -> bool| loop {
            let ev = erx.recv_timeout(Duration::from_secs(5)).expect("the client stopped answering");
            if want(&ev) {
                return ev;
            }
        };
        let cmd = |c: Cmd| tx.send(In::Cmd(c)).unwrap();
        next(&|e| matches!(e, Ev::HelloOk { .. }));
        cmd(Cmd::CreateSession { working_dir: Some(d.to_string_lossy().into_owned()) });
        let Ev::Attached { session } = next(&|e| matches!(e, Ev::Attached { .. })) else { unreachable!() };
        let s = || session.session_id.clone();
        let reply = |e: &Ev| matches!(e, Ev::Ok | Ev::Error { .. });
        cmd(Cmd::Rewind { session_id: s(), message_index: 2 });
        assert_eq!(next(&reply), Ev::Ok);
        cmd(Cmd::Rewind { session_id: s(), message_index: 0 });
        cmd(Cmd::GetHistory { session_id: s() });
        let refused = Ev::Error { code: crate::agent::REWIND_REFUSED.into(), message: "Invalid message number: 0. Valid range: 1-2".into() };
        assert_eq!(next(&reply), refused);
        assert_eq!(next(&reply), Ev::Ok, "the history asked for after it");
        tx.send(In::Gone).unwrap();
        let mut live = client.join().unwrap();
        assert!(live.rewinds.is_empty());
        let heard: Vec<String> = seen.lock().unwrap().iter().map(|(_, r, _)| r.clone()).collect();
        assert_eq!(heard, ["hello", "create_session", "rewind", "rewind", "get_history"]);
        live.shutdown();
        let _ = std::fs::remove_dir_all(d);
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
        if !platform::WINDOWS {
            assert_eq!(platform::fs::mode(&std::fs::metadata(&path).unwrap()) & 0o777, 0o600);
        }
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
        if !platform::WINDOWS {
            platform::fs::set_mode(&path, 0o666).unwrap();
            let (book, why) = RuleBook::load(path.clone());
            assert!(why.is_some() && book.rules("s1").is_empty(), "writable by others");
        }
        for bad in ["{", r#"{"version":2,"sessions":{}}"#, r#"{"version":1,"sessions":{"s1":[{"kind":"tool","name":"webfetch"}]}}"#] {
            std::fs::remove_file(&path).unwrap();
            std::fs::write(&path, bad).unwrap();
            platform::fs::set_mode(&path, 0o600).unwrap();
            let (book, why) = RuleBook::load(path.clone());
            assert!(why.is_some() && book.rules("s1").is_empty(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_gate_is_linked_or_copied_once() {
        let me = Stamp::at(&platform::fs::self_exe(), true).unwrap();
        let exe = std::fs::metadata(platform::fs::self_exe()).unwrap();
        // next to this test binary: the same disk, so a hard link
        // (a new name each run: Windows can't delete a link to a running program, and Wine reuses
        // process ids)
        let run = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let here = std::env::current_exe().unwrap().parent().unwrap().join(format!("lpj-gate-{}-{run}", std::process::id()));
        let _ = std::fs::remove_dir_all(&here);
        let (gate, how) = gate_program(&here).unwrap();
        assert_eq!(how, GateHow::Linked);
        assert!(Stamp::at(&gate, true).unwrap().same_file(&me));
        assert_eq!(gate_program(&here).unwrap().1, GateHow::Same);
        if !platform::WINDOWS {
            assert_eq!(platform::fs::mode(&std::fs::metadata(&here).unwrap()) & 0o777, 0o700);
        }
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
        if !platform::WINDOWS {
            assert_eq!(platform::fs::mode(&std::fs::metadata(&gate).unwrap()) & 0o777, 0o700);
        }
        assert_eq!(gate_program(&d).unwrap().1, GateHow::Kept, "the copy is reused");
        // a changed copy is replaced
        std::fs::OpenOptions::new().append(true).open(&gate).unwrap().write_all(b"x").unwrap();
        assert!(matches!(gate_program(&d).unwrap().1, GateHow::Cloned | GateHow::Copied));
        assert_eq!(std::fs::read(&gate).unwrap().len() as u64, exe.len());
        // so is one others could change
        if !platform::WINDOWS {
            platform::fs::set_mode(&gate, 0o770).unwrap();
            assert!(matches!(gate_program(&d).unwrap().1, GateHow::Cloned | GateHow::Copied));
        }
        // and one whose record was tampered with
        std::fs::write(d.join("llm-panel-gate.stamp"), "1 2 3 4 5 6 7\n1 2 3 4 5 6 7\n").unwrap();
        assert!(matches!(gate_program(&d).unwrap().1, GateHow::Cloned | GateHow::Copied));
        assert_eq!(gate_program(&d).unwrap().1, GateHow::Kept);
        let _ = std::fs::remove_dir_all(d);
    }

    /// What the backstop sees of the gate: a change that would let calls run without asking, but
    /// not a hard link to it coming or going (a rebuild of LLM Panel moves only its change time).
    #[test]
    fn the_gate_mark_sees_what_would_let_calls_through() {
        let d = scratch("gate-mark");
        let g = d.join("gate");
        std::fs::write(&g, "the gate").unwrap();
        platform::fs::set_mode(&g, 0o700).unwrap();
        let was = GateMark::of(&g).unwrap();
        assert!(was.same(&GateMark::of(&g).unwrap()));
        if std::fs::hard_link(&g, d.join("link")).is_ok() {
            assert!(was.same(&GateMark::of(&g).unwrap()), "a hard link added");
            std::fs::remove_file(d.join("link")).unwrap();
            assert!(was.same(&GateMark::of(&g).unwrap()), "a hard link taken away");
        }
        if !platform::WINDOWS {
            platform::fs::set_mode(&g, 0o600).unwrap();
            assert!(!was.same(&GateMark::of(&g).unwrap()), "no longer runs");
            platform::fs::set_mode(&g, 0o700).unwrap();
            assert!(was.same(&GateMark::of(&g).unwrap()));
        }
        std::fs::write(&g, "another gate").unwrap();
        assert!(!was.same(&GateMark::of(&g).unwrap()), "rewritten");
        std::fs::remove_file(&g).unwrap();
        assert!(GateMark::of(&g).is_none(), "gone");
        let _ = std::fs::remove_dir_all(d);
    }
}
