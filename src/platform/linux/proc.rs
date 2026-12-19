//! Processes on Linux: process groups and sessions, signals, and what `/proc` says about them.

use super::Sig;
use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

/// A command for `program`. (On Windows it opens no console window.)
pub fn command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

/// A program, with its arguments, that exits 0 whatever it is given (for checking that a broken
/// gate is refused).
pub fn always_allow() -> (std::path::PathBuf, Vec<&'static str>) {
    (std::path::PathBuf::from("/bin/true"), vec![])
}

/// Linux has no hidden helpers (see `platform::run_helper_if_asked`).
pub fn helper_main(_args: &[String]) {}

/// Starts `cmd` leading a process group of its own: a Ctrl+C in a terminal LLM Panel runs in
/// doesn't reach it, and [`signal_group`] reaches it and what it starts.
pub fn spawn_group(cmd: &mut Command) -> std::io::Result<Child> {
    cmd.process_group(0).spawn()
}

/// Starts `cmd` in a session of its own: closing the terminal (SIGHUP) doesn't take it down.
pub fn spawn_session(cmd: &mut Command) -> std::io::Result<Child> {
    // SAFETY: setsid is async-signal-safe and touches no memory of the parent
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn()
}

/// Like [`spawn_group`], and the child gets SIGTERM if this process dies (even by SIGKILL).
pub fn spawn_owned(cmd: &mut Command) -> std::io::Result<Child> {
    cmd.process_group(0);
    // SAFETY: prctl is async-signal-safe and touches no memory of the parent
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    cmd.spawn()
}

fn raw(sig: Sig) -> libc::c_int {
    match sig {
        Sig::Term => libc::SIGTERM,
        Sig::Int => libc::SIGINT,
        Sig::Kill => libc::SIGKILL,
    }
}

/// Sends `sig` to a process, never to this one (nor to pid 0 or 1).
pub fn signal(pid: i32, sig: Sig) {
    // SAFETY: plain syscalls on ids checked to be someone else's
    unsafe {
        if pid <= 1 || pid == libc::getpid() {
            return;
        }
        libc::kill(pid, raw(sig));
    }
}

/// Sends `sig` to a process group (a process started with [`spawn_group`] and what it started),
/// never to this process's own group.
pub fn signal_group(pgid: i32, sig: Sig) {
    // SAFETY: plain syscalls on ids checked to be someone else's
    unsafe {
        if pgid <= 1 || pgid == libc::getpid() || pgid == libc::getpgrp() {
            return;
        }
        libc::killpg(pgid, raw(sig));
    }
}

/// The process exists (it may be a zombie).
pub fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists
    pid > 0 && unsafe { libc::kill(pid, 0) } == 0
}

/// (parent pid, start time in clock ticks) of a live process, from `/proc/<pid>/stat`.
pub fn stat(pid: i32) -> Option<(i32, u64)> {
    parse_stat(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// (parent pid, start time) from the text of `/proc/<pid>/stat`.
pub fn parse_stat(s: &str) -> Option<(i32, u64)> {
    // the command name (field 2) is in parentheses and may itself contain spaces or ')'
    let f: Vec<&str> = s[s.rfind(')')? + 1..].split_whitespace().collect();
    Some((f.get(1)?.parse().ok()?, f.get(19)?.parse().ok()?))
}

/// The process `pid` is still the one that had this start time (not exited, pid not reused).
pub fn same_process(pid: i32, start: u64) -> bool {
    stat(pid).is_some_and(|(_, s)| s == start)
}

/// All live descendants of `pid` as (pid, start time), found by following parent links in `/proc`.
pub fn descendants(pid: i32) -> Vec<(i32, u64)> {
    let all: Vec<(i32, i32, u64)> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.file_name().to_str()?.parse::<i32>().ok()?;
            let (pp, st) = stat(p)?;
            Some((p, pp, st))
        })
        .collect();
    let mut out: Vec<(i32, u64)> = Vec::new();
    let mut todo = vec![pid];
    while let Some(parent) = todo.pop() {
        for &(p, pp, st) in &all {
            if pp == parent && p != pid && !out.iter().any(|&(o, _)| o == p) {
                out.push((p, st));
                todo.push(p);
            }
        }
    }
    out
}

/// `pid` is `ancestor` or one of its descendants.
pub fn descends_from(pid: i32, ancestor: i32) -> bool {
    let mut p = pid;
    for _ in 0..64 {
        if p == ancestor {
            return true;
        }
        match stat(p) {
            Some((pp, _)) if pp > 1 => p = pp,
            _ => return false,
        }
    }
    false
}

/// Sends `sig` to each process of `list` that is still the one recorded (pid and start time).
pub fn signal_all(list: &[(i32, u64)], sig: Sig) {
    for &(p, st) in list {
        if p > 1 && same_process(p, st) {
            // SAFETY: a live process checked above
            unsafe { libc::kill(p, raw(sig)) };
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub pgrp: i32,
}

/// Every process this user can see: pid, parent, process group (zombies left out).
pub fn procs() -> Vec<Proc> {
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

/// The process is running (not exited, not a zombie).
pub fn running(pid: i32) -> bool {
    pid > 0
        && std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| s.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().next().map(|st| !matches!(st, "Z" | "X"))))
            .unwrap_or(false)
}

/// Every process id there is now.
pub fn pids() -> Vec<i32> {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()).collect()
}

/// The process's arguments, each followed by a NUL (as `/proc/<pid>/cmdline` gives them).
pub fn cmdline(pid: i32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/cmdline")).ok()
}

/// The value of `key` in the process's environment (as it started).
pub fn env_value(pid: i32, key: &str) -> Option<String> {
    let data = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let prefix = format!("{key}=");
    data.split(|b| *b == 0).find_map(|kv| kv.strip_prefix(prefix.as_bytes()).map(|v| String::from_utf8_lossy(v).into_owned()))
}

/// The current user's processes other than this one, as (pid, kernel name, command line with a NUL
/// after each argument), for `pred(comm, argv)` to pick from. (`comm` is the kernel's process
/// name, `/proc/<pid>/comm`, without the trailing newline.)
pub fn find_user_procs(pred: impl Fn(&[u8], &[&[u8]]) -> bool) -> Vec<i32> {
    use std::os::unix::fs::MetadataExt;
    let my_pid = std::process::id() as i32;
    let uid = unsafe { libc::getuid() };
    let mut pids = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        if pid == my_pid || e.metadata().map(|m| m.uid() != uid).unwrap_or(true) {
            continue;
        }
        let Ok(cmd) = std::fs::read(e.path().join("cmdline")) else { continue };
        let argv: Vec<&[u8]> = cmd.split(|&b| b == 0).filter(|a| !a.is_empty()).collect();
        if argv.is_empty() {
            continue;
        }
        let comm = std::fs::read(e.path().join("comm")).unwrap_or_default();
        let comm = comm.strip_suffix(b"\n").unwrap_or(&comm);
        if pred(comm, &argv) {
            pids.push(pid);
        }
    }
    pids
}
