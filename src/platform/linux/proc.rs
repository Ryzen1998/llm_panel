//! Processes on Linux: process groups and sessions, signals, and what `/proc` says about them.

use super::Sig;
use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

/// A command for `program`. (On Windows it opens no console window.)
pub fn command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

/// Linux has no hidden helpers (see `platform::run_helper_if_asked`).
pub fn helper_main(_args: &[String]) {}

/// Ends this process at once: no other thread is waited for, nothing is cleaned up.
pub fn end_me(code: i32) -> ! {
    // SAFETY: ends the process
    unsafe { libc::_exit(code) }
}

/// Starts `cmd` leading a process group of its own: a Ctrl+C in a terminal LocalLM runs in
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

/// This boot's id: a process's start time (`same_process`) is counted from the boot, so a pid
/// and start time saved before a reboot can name another process after it.
pub fn boot_id() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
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

/// The process has ended or is on its way out: the kernel closes its files and sockets a moment
/// before it counts as ended, so whoever reads the other end can hear of it first.
pub fn ending(pid: i32) -> bool {
    pid <= 0 || std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |s| stat_ending(&s))
}

/// [`ending`] from the text of `/proc/<pid>/stat`: a zombie, or its flags have the kernel's
/// `PF_EXITING`.
fn stat_ending(stat: &str) -> bool {
    const PF_EXITING: u64 = 0x4;
    let f: Vec<&str> = stat.rsplit_once(')').map_or(stat, |(_, r)| r).split_whitespace().collect();
    f.first().is_none_or(|s| matches!(*s, "Z" | "X")) || f.get(6).and_then(|n| n.parse::<u64>().ok()).is_some_and(|n| n & PF_EXITING != 0)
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

/// What the Code screen's list of running processes needs to know about one process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub pid: i32,
    pub ppid: i32,
    /// Process group and session (Windows has neither: 0 there).
    pub pgid: i32,
    pub sid: i32,
    /// The process group in front on the process's terminal (-1 or 0 without one; 0 on Windows).
    pub tpgid: i32,
    /// Start time as the OS counts it (clock ticks since boot here): with the pid, it names this
    /// process and no later one that gets the same pid.
    pub start: u64,
    /// Start time in milliseconds since the Unix epoch.
    pub start_ms: u64,
}

fn boot_ms() -> u64 {
    static BOOT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *BOOT.get_or_init(|| {
        std::fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse::<u64>().ok()))
            .map_or(0, |s| s * 1000)
    })
}

fn ticks_per_s() -> u64 {
    // SAFETY: sysconf only reads a constant
    let t = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if t > 0 { t as u64 } else { 100 }
}

/// [`Facts`] from the text of `/proc/<pid>/stat`, with the boot time (ms since the epoch) and the
/// clock's ticks per second. None for a zombie.
pub fn parse_facts(pid: i32, stat: &str, boot_ms: u64, ticks_per_s: u64) -> Option<Facts> {
    let f: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
    if matches!(*f.first()?, "Z" | "X") {
        return None;
    }
    let start: u64 = f.get(19)?.parse().ok()?;
    Some(Facts {
        pid,
        ppid: f.get(1)?.parse().ok()?,
        pgid: f.get(2)?.parse().ok()?,
        sid: f.get(3)?.parse().ok()?,
        tpgid: f.get(5)?.parse().ok()?,
        start,
        start_ms: boot_ms + start * 1000 / ticks_per_s.max(1),
    })
}

/// [`Facts`] of a running process.
pub fn facts_of(pid: i32) -> Option<Facts> {
    parse_facts(pid, &std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?, boot_ms(), ticks_per_s())
}

/// [`Facts`] of every running process (zombies left out).
pub fn all_facts() -> Vec<Facts> {
    let (boot, ticks) = (boot_ms(), ticks_per_s());
    pids()
        .into_iter()
        .filter_map(|p| parse_facts(p, &std::fs::read_to_string(format!("/proc/{p}/stat")).ok()?, boot, ticks))
        .collect()
}

/// The process's control group (cgroup v2: the path after `0::` in `/proc/<pid>/cgroup`). A
/// systemd scope is one: everything a program started inside one stays in it, whatever it does.
pub fn cgroup(pid: i32) -> Option<String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("0::")).map(|p| p.trim().to_string()).filter(|p| !p.is_empty())
}

/// The processes in a control group (by its path from [`cgroup`]), not those of groups inside it.
pub fn cgroup_pids(path: &str) -> Vec<i32> {
    let file = std::path::Path::new("/sys/fs/cgroup").join(path.trim_start_matches('/')).join("cgroup.procs");
    std::fs::read_to_string(file).map(|t| t.lines().filter_map(|l| l.trim().parse().ok()).collect()).unwrap_or_default()
}

/// The (socket inode, port) of each listening TCP socket in the text of `/proc/<pid>/net/tcp` or
/// `tcp6`.
pub fn parse_listen(text: &str) -> Vec<(u64, u16)> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            // 0A: TCP_LISTEN
            if f.get(3)? != &"0A" {
                return None;
            }
            let port = u16::from_str_radix(f.get(1)?.rsplit_once(':')?.1, 16).ok()?;
            Some((f.get(9)?.parse().ok()?, port))
        })
        .collect()
}

/// The TCP ports each of `pids` listens on (none for a process that listens on nothing), read from
/// the sockets it holds open and the listening sockets of its network namespace.
pub fn listening_ports(pids: &[i32]) -> std::collections::HashMap<i32, Vec<u16>> {
    use std::collections::HashMap;
    let mut by_netns: HashMap<String, HashMap<u64, u16>> = HashMap::new();
    let mut out = HashMap::new();
    for &pid in pids {
        let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
        let inodes: Vec<u64> = dir
            .flatten()
            .filter_map(|e| {
                let link = std::fs::read_link(e.path()).ok()?;
                link.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
            })
            .collect();
        if inodes.is_empty() {
            continue;
        }
        let ns = std::fs::read_link(format!("/proc/{pid}/ns/net")).map(|l| l.to_string_lossy().into_owned()).unwrap_or_default();
        let listening = by_netns.entry(ns).or_insert_with(|| {
            ["tcp", "tcp6"]
                .iter()
                .flat_map(|f| parse_listen(&std::fs::read_to_string(format!("/proc/{pid}/net/{f}")).unwrap_or_default()))
                .collect()
        });
        let mut ports: Vec<u16> = inodes.iter().filter_map(|i| listening.get(i).copied()).collect();
        ports.sort_unstable();
        ports.dedup();
        if !ports.is_empty() {
            out.insert(pid, ports);
        }
    }
    out
}

/// Several variables of the process's environment at once (as it started), in the order of
/// `keys`. None when the environment can't be read (another user's process, or gone).
pub fn env_values(pid: i32, keys: &[&str]) -> Option<Vec<Option<String>>> {
    let data = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let mut out = vec![None; keys.len()];
    for kv in data.split(|b| *b == 0) {
        for (i, k) in keys.iter().enumerate() {
            if out[i].is_none() && kv.len() > k.len() && kv.starts_with(k.as_bytes()) && kv[k.len()] == b'=' {
                out[i] = Some(String::from_utf8_lossy(&kv[k.len() + 1..]).into_owned());
            }
        }
    }
    Some(out)
}

/// The process has only just started its program, whose environment can't be seen yet: it reads as empty for
/// some milliseconds. (So does one that really has none.)
pub fn starting(pid: i32) -> bool {
    std::fs::read(format!("/proc/{pid}/environ")).is_ok_and(|d| d.is_empty())
}

/// The process's working folder.
pub fn cwd(pid: i32) -> Option<std::path::PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// Kills every process in a control group at once (cgroup v2's `cgroup.kill`, Linux 5.14+).
/// False when the group can't be killed that way (gone, not ours, or an older kernel).
pub fn cgroup_kill(path: &str) -> bool {
    let file = std::path::Path::new("/sys/fs/cgroup").join(path.trim_start_matches('/')).join("cgroup.kill");
    !path.trim_matches('/').is_empty() && std::fs::write(file, b"1").is_ok()
}

/// Moves processes of this user into a systemd scope of their own (`unit`, a `.scope` name), through
/// the user's service manager: what ends the group they were in no longer reaches them.
pub fn own_scope(pids: &[i32], unit: &str) -> Result<(), String> {
    use super::screen::dbus::{Bus, Value};
    let property = |name: &str, v: Value| Value::Struct(vec![Value::Str(name.into()), Value::Variant(Box::new(v))]);
    let list = Value::Array("u".into(), pids.iter().filter_map(|&p| u32::try_from(p).ok()).map(Value::U32).collect());
    let args = [
        Value::Str(unit.into()),
        Value::Str("fail".into()),
        Value::Array("(sv)".into(), vec![property("PIDs", list), property("CollectMode", Value::Str("inactive-or-failed".into()))]),
        Value::Array("(sa(sv))".into(), vec![]),
    ];
    let mut bus = Bus::session(&|k| std::env::var(k).ok())?;
    let wait = std::time::Duration::from_secs(3);
    bus.call("org.freedesktop.systemd1", "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager", "StartTransientUnit", &args, wait).map_err(|e| e.to_string())?;
    // the answer comes before the move: wait for it, a second at most
    let end = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while pids.iter().any(|&p| cgroup(p).is_some_and(|c| !c.ends_with(&format!("/{unit}")))) {
        if std::time::Instant::now() > end {
            return Err(format!("{unit} started, but not every process is in it"));
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Ok(())
}

/// Ends a process and everything it started at once (SIGKILL to each, children first).
pub fn kill_tree(pid: i32) {
    let mut all = descendants(pid);
    all.reverse();
    signal_all(&all, Sig::Kill);
    signal(pid, Sig::Kill);
}

#[cfg(test)]
mod dsh_list_tests {
    use super::*;

    #[test]
    fn facts_come_from_stat_and_zombies_are_left_out() {
        let stat = "4242 (python3 (x) y) S 4200 4241 4241 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 12345 1000 10 18446744073709551615";
        let f = parse_facts(4242, stat, 1_700_000_000_000, 100).unwrap();
        assert_eq!((f.ppid, f.pgid, f.sid, f.tpgid, f.start), (4200, 4241, 4241, -1, 12345));
        assert_eq!(f.start_ms, 1_700_000_000_000 + 123_450);
        assert!(parse_facts(1, &stat.replace(") S ", ") Z "), 0, 100).is_none());
    }

    /// A killed process still shows as running or sleeping for a moment after its sockets closed;
    /// its flags say it's on its way out.
    #[test]
    fn a_process_on_its_way_out_is_ending() {
        let stat = "4242 (python3 (x) y) R 4200 4241 4241 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 12345 1000 10 18446744073709551615";
        assert!(!stat_ending(stat));
        assert!(stat_ending(&stat.replace("4194560", "4194564")), "PF_EXITING");
        assert!(stat_ending(&stat.replace(") R ", ") Z ")));
        assert!(!ending(std::process::id() as i32));
        assert!(ending(0) && ending(i32::MAX));
    }

    #[test]
    fn only_listening_sockets_count() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
           0: 0100007F:4A61 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 555 1 0000 100 0 0 10 0\n\
           1: 0100007F:4A62 0100007F:9C40 01 00000000:00000000 00:00000000 00000000  1000        0 556 1 0000 100 0 0 10 0\n";
        assert_eq!(parse_listen(text), vec![(555, 0x4A61)]);
        let v6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
           0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 777 1 0000 100 0 0 10 0\n";
        assert_eq!(parse_listen(v6), vec![(777, 8080)]);
    }

    #[test]
    fn a_listening_socket_of_this_process_is_found() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let me = std::process::id() as i32;
        assert!(listening_ports(&[me]).get(&me).is_some_and(|p| p.contains(&port)));
        let f = facts_of(me).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        assert!(f.start_ms <= now + 1000 && f.start_ms + 24 * 3600 * 1000 > now, "{} vs {now}", f.start_ms);
        assert!(all_facts().iter().any(|x| x.pid == me));
    }
}
