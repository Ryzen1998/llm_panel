//! `llm-panel daemon`: the app without a window. It owns the model server, chats and streaming,
//! and serves any number of clients (the TUI) over a Unix socket, so closing a terminal only detaches.
use crate::core::Core;
use crate::proto::{Cmd, Ev};
use crate::store::root;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// Exit status of `llm-panel daemon` when another instance (or the window) holds the lock.
/// The systemd unit lists it in `RestartPreventExitStatus=` so it isn't restarted in a loop.
pub const EXIT_LOCKED: i32 = 75;

/// `d` is a directory we own and can create files in (not another user's `/run/user/N` kept by
/// `su`, nor one removed at logout).
fn usable_runtime_dir(d: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid has no preconditions
    let uid = unsafe { libc::geteuid() };
    std::fs::metadata(d).is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o300 == 0o300)
}

/// Where sockets live: `$XDG_RUNTIME_DIR`, or a private directory under the data dir when that
/// isn't set or usable (never a shared, guessable place like `/tmp`).
pub fn runtime_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(PathBuf::from) {
        if usable_runtime_dir(&d) {
            return d;
        }
    }
    let d = root().join("run");
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    d
}

pub fn sock_path() -> PathBuf {
    if let Ok(p) = std::env::var("LLM_PANEL_DAEMON_SOCK") {
        return PathBuf::from(p);
    }
    runtime_dir().join("llm-panel-daemon.sock")
}

pub fn log_path() -> PathBuf {
    root().join("daemon.log")
}

/// Next to the data it protects, so every process using the same chats and settings sees it
/// whatever its environment.
fn lock_path() -> PathBuf {
    root().join("llm-panel.lock")
}

pub enum LockErr {
    /// The lock file couldn't be opened or locked.
    Io(String),
    /// Another process holds it.
    Held,
}

/// Lock the lock file: exclusively, recording us as the owner, or (`record_owner` false) with a
/// shared lock that only checks nobody holds it exclusively — so two probes never collide.
fn lock_file(record_owner: bool) -> Result<File, LockErr> {
    let path = lock_path();
    let _ = std::fs::create_dir_all(root());
    let mut f = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| LockErr::Io(format!("couldn't open the lock file {}: {e}", path.display())))?;
    // SAFETY: flock on a file descriptor we own
    let op = if record_owner { libc::LOCK_EX } else { libc::LOCK_SH };
    if unsafe { libc::flock(f.as_raw_fd(), op | libc::LOCK_NB) } != 0 {
        let e = std::io::Error::last_os_error();
        return Err(if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
            LockErr::Held
        } else {
            LockErr::Io(format!("couldn't lock {}: {e}", path.display()))
        });
    }
    if record_owner {
        // "<pid> <role>", so others can say who has it (and `stop` can find a daemon without its socket)
        let role = match std::env::args().nth(1).as_deref() {
            Some("daemon") => "daemon",
            Some("setup") => "setup",
            _ => "window",
        };
        let _ = f.set_len(0);
        let _ = f.rewind();
        let _ = writeln!(f, "{} {role}", std::process::id());
    }
    Ok(f)
}

/// The GUI and the daemon both keep chats and settings in memory and write the same files,
/// so only one of them may run at a time. Returns the held lock, or `None` if the other has it.
pub fn take_lock() -> Option<File> {
    try_lock().ok()
}

/// Like `take_lock`, with the reason it failed. When the holder recorded no owner it is a probe
/// (`status`, a starting TUI) or a starter about to record itself: retry for a second before
/// calling it held.
pub fn try_lock() -> Result<File, LockErr> {
    let t0 = Instant::now();
    loop {
        match lock_file(true) {
            Err(LockErr::Held) if holder().is_none() && t0.elapsed() < Duration::from_secs(1) => {
                std::thread::sleep(Duration::from_millis(50))
            }
            r => return r,
        }
    }
}

/// Is the lock free of an owner right now? (A shared lock, taken and dropped.)
fn probe_lock() -> Result<(), LockErr> {
    lock_file(false).map(drop)
}

/// What the lock file says about whoever holds it. Only meaningful while the lock is held.
struct Holder {
    pid: i32,
    role: String,
    sock: Option<PathBuf>,
}

fn holder() -> Option<Holder> {
    let mut s = String::new();
    File::open(lock_path()).ok()?.read_to_string(&mut s).ok()?;
    let mut lines = s.lines();
    let mut first = lines.next()?.split_whitespace();
    let pid: i32 = first.next()?.parse().ok()?;
    let role = first.next()?.to_string();
    let sock = lines.next().filter(|l| !l.is_empty()).map(PathBuf::from);
    // SAFETY: signal 0 only checks that the process exists
    let alive = pid > 0 && unsafe { libc::kill(pid, 0) } == 0;
    alive.then_some(Holder { pid, role, sock })
}

/// `pid` is a live `llm-panel daemon` (not a recycled pid).
fn is_daemon_pid(pid: i32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| c.split(|&b| b == 0).any(|a| a == b"daemon"))
}

/// A user-facing explanation of a failed lock, for something that wants to run the daemon.
fn lock_message(e: LockErr) -> String {
    match e {
        LockErr::Io(m) => m,
        LockErr::Held => match holder() {
            Some(h) if h.role == "daemon" => format!(
                "the daemon (pid {}) is running but not answering on {} — run `llm-panel stop` to stop it, then try again",
                h.pid,
                h.sock.unwrap_or_else(sock_path).display()
            ),
            Some(h) if h.role == "setup" => format!("`llm-panel setup` is running (pid {}) — wait for it to finish", h.pid),
            Some(_) => "the LLM Panel window is open — close it first (the GUI and the daemon can't run together)".into(),
            None => "another LLM Panel process is starting up — try again in a moment".into(),
        },
    }
}

/// The same, for the desktop app.
pub fn window_lock_message(e: LockErr) -> String {
    match e {
        LockErr::Io(m) => m,
        LockErr::Held => match holder() {
            Some(h) if h.role == "setup" => format!("`llm-panel setup` is running (pid {}) — wait for it to finish.", h.pid),
            Some(h) if h.role == "window" => format!("LLM Panel is already open (pid {}).", h.pid),
            None => "Another LLM Panel process is starting up — try again in a moment.".into(),
            Some(_) => {
                "The headless daemon is running. Use `llm-panel tui` in a terminal, or run `llm-panel stop` first to use the desktop app.".into()
            }
        },
    }
}

/// Connect to the daemon. Falls back to the socket the running daemon recorded in the lock
/// file, in case it was started with a different `XDG_RUNTIME_DIR` (systemd vs a bare shell).
pub fn connect() -> std::io::Result<UnixStream> {
    let primary = sock_path();
    let e = match UnixStream::connect(&primary) {
        Ok(s) => return Ok(s),
        Err(e) => e,
    };
    if std::env::var_os("LLM_PANEL_DAEMON_SOCK").is_none() {
        if let Some(sock) = holder().filter(|h| h.role == "daemon").and_then(|h| h.sock).filter(|s| *s != primary) {
            return UnixStream::connect(sock);
        }
    }
    Err(e)
}

pub fn is_running() -> bool {
    connect().is_ok()
}

enum Input {
    Connected(u64, UnixStream),
    Cmd(u64, Cmd),
    Gone(u64),
}

/// Exit with `EXIT_LOCKED`: under systemd that means "don't restart me".
fn locked_exit(msg: &str) -> ! {
    eprintln!("llm-panel: {msg}");
    std::process::exit(EXIT_LOCKED)
}

static SIGNALLED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    SIGNALLED.store(true, Ordering::Relaxed);
}

/// The current disposition of `sig` is "ignore" (read without changing it).
fn signal_ignored(sig: libc::c_int) -> bool {
    // SAFETY: a null new action only reads the current one into `old`
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(sig, std::ptr::null(), &mut old) == 0 && old.sa_sigaction == libc::SIG_IGN
    }
}

/// Run the daemon in the foreground until a client asks it to shut down or it is signalled.
pub fn run() -> Result<(), String> {
    let sock = sock_path();
    if is_running() {
        locked_exit("the daemon is already running (attach with `llm-panel tui`)");
    }
    let mut lock = match try_lock() {
        Ok(l) => l,
        Err(LockErr::Held) => locked_exit(&lock_message(LockErr::Held)),
        Err(e) => return Err(lock_message(e)),
    };
    let _ = std::fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).map_err(|e| format!("couldn't bind {}: {e}", sock.display()))?;
    let _ = std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600));
    // where we listen, for clients whose XDG_RUNTIME_DIR differs from ours
    let _ = writeln!(lock, "{}", sock.display());
    // a client that goes away must not kill us on the next write
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    // systemctl stop, logout, Ctrl-C: shut down cleanly (save the chat being answered) instead of dying
    // — but a SIGHUP/SIGINT ignored at entry (`nohup`, `cmd &` in a script) stays ignored
    for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        if sig != libc::SIGTERM && signal_ignored(sig) {
            continue;
        }
        unsafe { libc::signal(sig, on_signal as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t) };
    }
    println!("llm-panel daemon {} listening on {}", env!("CARGO_PKG_VERSION"), sock.display());

    let (tx, rx) = channel::<Input>();
    std::thread::spawn(move || {
        let mut next_id = 1u64;
        for stream in listener.incoming().flatten() {
            let id = next_id;
            next_id += 1;
            let Ok(reader) = stream.try_clone() else { continue };
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            if tx.send(Input::Connected(id, stream)).is_err() {
                return;
            }
            let tx = tx.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(reader).lines() {
                    let Ok(line) = line else { break };
                    if let Ok(cmd) = serde_json::from_str::<Cmd>(&line) {
                        if tx.send(Input::Cmd(id, cmd)).is_err() {
                            return;
                        }
                    }
                }
                let _ = tx.send(Input::Gone(id));
            });
        }
    });

    let mut core = Core::new();
    let r = serve(&mut core, rx);
    let _ = std::fs::remove_file(&sock);
    // still holding the lock, so `llm-panel stop` keeps waiting and nothing else starts meanwhile
    core.wait_model_gone();
    drop(lock);
    r
}

fn serve(core: &mut Core, rx: Receiver<Input>) -> Result<(), String> {
    let mut clients: HashMap<u64, UnixStream> = HashMap::new();
    loop {
        let wait = Duration::from_millis(if core.streaming() { 30 } else { 200 });
        let mut first = match rx.recv_timeout(wait) {
            Ok(i) => Some(i),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Err("listener stopped".into()),
        };
        while let Some(input) = first.take().or_else(|| rx.try_recv().ok()) {
            match input {
                Input::Connected(id, stream) => {
                    clients.insert(id, stream);
                    core.hello(id);
                }
                Input::Cmd(id, cmd) => {
                    if !core.quit {
                        core.handle(id, cmd)
                    }
                }
                Input::Gone(id) => {
                    clients.remove(&id);
                    core.gone(id);
                }
            }
        }
        if SIGNALLED.load(Ordering::Relaxed) {
            // like `llm-panel stop`: a logout or `systemctl stop` shouldn't leave the model holding VRAM
            core.shutdown(true);
        }
        if !core.quit {
            core.tick();
        }
        let mut dead = vec![];
        for (target, ev) in core.take_out() {
            let Ok(mut line) = serde_json::to_string(&ev) else { continue };
            line.push('\n');
            for (id, stream) in clients.iter_mut() {
                if target.is_none_or(|t| t == *id) && !dead.contains(id) && stream.write_all(line.as_bytes()).is_err() {
                    dead.push(*id);
                }
            }
        }
        for id in dead {
            if let Some(s) = clients.remove(&id) {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
            core.gone(id);
        }
        if core.quit {
            return Ok(());
        }
    }
}

/// Connect to the daemon, starting it detached from this terminal if it isn't running.
pub fn connect_or_start() -> Result<UnixStream, String> {
    if let Ok(s) = connect() {
        return Ok(s);
    }
    probe_lock().map_err(lock_message)?;
    let exe = std::env::current_exe().map_err(|e| format!("couldn't find my own binary: {e}"))?;
    let _ = std::fs::create_dir_all(root());
    let log = File::options().create(true).append(true).open(log_path()).map_err(|e| format!("couldn't open {}: {e}", log_path().display()))?;
    let log2 = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.arg("daemon").stdin(Stdio::null()).stdout(log).stderr(log2);
    // its own session: closing this terminal (SIGHUP) must not take the daemon down
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| format!("couldn't start the daemon: {e}"))?;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(8) {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(s) = connect() {
            return Ok(s);
        }
        // it gave up (lost a race for the lock, couldn't bind…): no point waiting
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
    }
    Err(format!("the daemon didn't come up — see {}", log_path().display()))
}

pub fn send(stream: &mut UnixStream, cmd: &Cmd) -> std::io::Result<()> {
    let mut line = serde_json::to_string(cmd).map_err(std::io::Error::other)?;
    line.push('\n');
    stream.write_all(line.as_bytes())
}

/// Read events from the daemon on a background thread. `None` marks the connection closing.
pub fn reader(stream: &UnixStream) -> std::io::Result<Receiver<Option<Ev>>> {
    let r = stream.try_clone()?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(r).lines() {
            let Ok(line) = line else { break };
            if let Ok(ev) = serde_json::from_str::<Ev>(&line) {
                if tx.send(Some(ev)).is_err() {
                    return;
                }
            }
        }
        let _ = tx.send(None);
    });
    Ok(rx)
}

// ---------------------------------------------------------------- small CLI commands
/// `llm-panel status`
pub fn cli_status() -> Result<(), String> {
    let stream = connect().map_err(|_| match probe_lock() {
        Err(LockErr::Held) if holder().is_some_and(|h| h.role == "daemon") => lock_message(LockErr::Held),
        _ => "the daemon is not running".to_string(),
    })?;
    let rx = reader(&stream).map_err(|e| e.to_string())?;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(3) {
        if let Ok(Some(Ev::State(s))) = rx.recv_timeout(Duration::from_millis(500)) {
            println!("daemon     running (v{}), {} client(s) attached", s.version, s.clients.saturating_sub(1));
            println!("model      {} — {}", s.profile, s.status.label());
            println!("context    {} tokens", s.n_ctx);
            if let Some((used, total)) = s.vram {
                println!("vram       {:.1} / {:.1} GB", used as f64 / 1024.0, total as f64 / 1024.0);
            }
            if let Some(c) = s.live_chat {
                println!("replying   in chat {c}");
            }
            return Ok(());
        }
    }
    Err("the daemon didn't answer".into())
}

/// How long `llm-panel stop` waits for a daemon that is stopping the model: the daemon itself
/// waits up to `Core::wait_model_gone` (14 s) for the server to exit before letting go of the lock.
const STOP_WAIT: Duration = Duration::from_secs(18);

/// `llm-panel stop [--keep-model]`
pub fn cli_stop(stop_model: bool) -> Result<(), String> {
    let stopped = || !is_running() && !matches!(probe_lock(), Err(LockErr::Held));
    let Ok(mut stream) = connect() else {
        // no socket to talk to, but a daemon may still hold the lock (its socket file was deleted)
        let h = match probe_lock() {
            Err(LockErr::Held) => holder().filter(|h| h.role == "daemon" && is_daemon_pid(h.pid)),
            _ => None,
        };
        let Some(h) = h else { return Err("the daemon is not running".into()) };
        // SIGTERM makes it shut down cleanly: it saves the chat and stops the model
        unsafe { libc::kill(h.pid, libc::SIGTERM) };
        let t0 = Instant::now();
        while t0.elapsed() < STOP_WAIT {
            std::thread::sleep(Duration::from_millis(100));
            if stopped() {
                println!("daemon stopped (pid {}, not reachable on its socket, so it was sent SIGTERM) — the model is stopping too", h.pid);
                if !stop_model {
                    println!("note: --keep-model can't be honoured without the socket");
                }
                return Ok(());
            }
        }
        return Err(format!("the daemon (pid {}) didn't stop after SIGTERM", h.pid));
    };
    send(&mut stream, &Cmd::Shutdown { stop_model }).map_err(|e| e.to_string())?;
    let t0 = Instant::now();
    while t0.elapsed() < if stop_model { STOP_WAIT } else { Duration::from_secs(5) } {
        std::thread::sleep(Duration::from_millis(100));
        if stopped() {
            println!("daemon stopped{}", if stop_model { " (model stopping too)" } else { " (model left running)" });
            return Ok(());
        }
    }
    Err("the daemon is still running".into())
}

/// Quote the executable of an `ExecStart=` line for systemd: double quotes with C-style escapes,
/// and `%` doubled so it isn't taken as a specifier. (`$` needs nothing: systemd doesn't expand
/// variables in the executable path.)
fn systemd_quote(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '%' => o.push_str("%%"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// `llm-panel install-service`: a systemd user unit, for starting the daemon at login.
pub fn cli_install_service() -> Result<(), String> {
    let home = PathBuf::from(std::env::var("HOME").map_err(|_| "HOME is not set")?);
    let dir = home.join(".config/systemd/user");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map_err(|e| format!("couldn't find my own binary: {e}"))?;
    let exe = exe.to_str().ok_or_else(|| format!("the binary's path isn't valid UTF-8: {}", exe.display()))?;
    if exe.contains('\n') {
        return Err("the binary's path contains a newline".into());
    }
    // KillMode=process: the model server lives in this unit's cgroup, and `llm-panel stop
    // --keep-model` must leave it running; otherwise the daemon stops the model itself on SIGTERM.
    let unit = format!(
        "[Unit]\nDescription=LLM Panel daemon (headless local AI chat)\n\n[Service]\nExecStart={} daemon\nRestart=on-failure\n\
         # {EXIT_LOCKED}: the desktop app (or another daemon) holds the lock — restarting won't help\n\
         RestartPreventExitStatus={EXIT_LOCKED}\nKillMode=process\n\n[Install]\nWantedBy=default.target\n",
        systemd_quote(exe)
    );
    let path = dir.join("llm-panel.service");
    std::fs::write(&path, unit).map_err(|e| e.to_string())?;
    let _ = Command::new("systemctl").args(["--user", "daemon-reload"]).status();
    println!("wrote {} (runs {exe})", path.display());
    println!("start it now and at every login:   systemctl --user enable --now llm-panel");
    println!("keep it running while logged out:  loginctl enable-linger");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_dir_checks() {
        let base = std::env::temp_dir().join(format!("llm-panel-rt-test-{}", std::process::id()));
        let ok = base.join("ok");
        std::fs::create_dir_all(&ok).unwrap();
        std::fs::set_permissions(&ok, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(usable_runtime_dir(&ok));
        assert!(!usable_runtime_dir(&base.join("missing")));
        let file = base.join("file");
        std::fs::write(&file, "").unwrap();
        assert!(!usable_runtime_dir(&file));
        let ro = base.join("ro");
        std::fs::create_dir_all(&ro).unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o500)).unwrap();
        assert!(!usable_runtime_dir(&ro));
        // owned by root, not by an ordinary user
        if unsafe { libc::geteuid() } != 0 {
            assert!(!usable_runtime_dir(std::path::Path::new("/")));
        }
        let _ = std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn ignored_signal_is_seen() {
        // SIGUSR2: nothing else in the test binary uses it
        unsafe { libc::signal(libc::SIGUSR2, libc::SIG_IGN) };
        assert!(signal_ignored(libc::SIGUSR2));
        unsafe { libc::signal(libc::SIGUSR2, libc::SIG_DFL) };
        assert!(!signal_ignored(libc::SIGUSR2));
    }
}
