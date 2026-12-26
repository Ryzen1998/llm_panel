//! Processes on Windows, which has no process groups and no signals.
//!
//! - A program LocalLM starts with [`spawn_group`] or [`spawn_owned`] starts suspended, goes into
//!   a job object of its own and then runs: everything it starts joins that job. The job stands in
//!   for the process group: [`signal_group`] ends the whole job (and, to be sure, the process tree,
//!   for anything that left it). A [`spawn_owned`] job is "kill on close": Windows ends everything
//!   in it when LocalLM ends, however it ends (Linux's PDEATHSIG).
//! - Ending a process is `TerminateProcess` with exit code [`KILLED_EXIT`] (2).
//! - [`Sig::Term`] first asks LocalLM's own daemon to stop through a named event (its SIGTERM);
//!   [`Sig::Int`] is a Ctrl+C on the process's console, sent by a small helper (this program,
//!   started with a hidden argument), since a GUI program has no console to send it from.
//! - The process list comes from a Toolhelp snapshot (pid, parent, program), start times from
//!   `GetProcessTimes`, command lines from `NtQueryInformationProcess` and environments from the
//!   process's own memory. Windows reuses pids and keeps a dead parent's pid in its children: a
//!   child counts only if it started after its parent.

use super::Sig;
use super::win::{Handle, wide};
use std::ffi::OsStr;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, STILL_ACTIVE, UNICODE_STRING};
use windows_sys::Win32::Security::{EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::System::Console::{AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32,
    Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, DETACHED_PROCESS, EVENT_MODIFY_STATE,
    GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, GetProcessTimes, OpenEventW, OpenProcess, OpenProcessToken, OpenThread,
    PROCESS_BASIC_INFORMATION, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
    PROCESS_VM_READ, ResumeThread, SetEvent, THREAD_SUSPEND_RESUME, TerminateProcess,
};

/// The exit code of a process LocalLM ends.
pub const KILLED_EXIT: u32 = 2;

/// The hidden argument that makes this program the Ctrl+C helper.
const CTRL_C_ARG: &str = "__llm-panel-ctrl-c";

fn own_pid() -> u32 {
    // SAFETY: no preconditions
    unsafe { GetCurrentProcessId() }
}

/// A command for `program` that opens no console window (without this, each console program
/// LocalLM runs, from `nvidia-smi` every 1.5 s to the model server, would flash one).
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Windows' own cmd.exe (not whatever `%ComSpec%` says: this one is for LocalLM's own use).
pub fn cmd_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join(r"System32\cmd.exe")
}

// ------------------------------------------------------------------ jobs

/// The jobs of the programs started here: (pid, start time, job). Kept while something runs in
/// the job, so [`signal_group`] still reaches what a program left behind after it ended.
static JOBS: Mutex<Vec<(u32, u64, Handle)>> = Mutex::new(Vec::new());

fn new_job(kill_on_close: bool) -> Option<Handle> {
    // SAFETY: an unnamed job with default security
    let job = Handle::new(unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) })?;
    if kill_on_close {
        // SAFETY: a zeroed limit structure with one flag set, of the size the class expects
        unsafe {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const info).cast(), size) == 0 {
                return None;
            }
        }
    }
    Some(job)
}

/// Processes still running in the job.
fn job_active(job: HANDLE) -> u32 {
    // SAFETY: a zeroed structure of the size the class expects
    unsafe {
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
        let size = size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32;
        if QueryInformationJobObject(job, JobObjectBasicAccountingInformation, (&raw mut info).cast(), size, std::ptr::null_mut()) == 0 {
            return 0;
        }
        info.ActiveProcesses
    }
}

/// Runs every thread of a process started suspended (it has just its first one).
fn resume(pid: u32) -> bool {
    // SAFETY: a thread snapshot walked with a correctly sized entry; each thread handle is closed
    unsafe {
        let Some(snap) = Handle::new(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)) else { return false };
        let mut t: THREADENTRY32 = std::mem::zeroed();
        t.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut resumed = false;
        let mut more = Thread32First(snap.0, &mut t) != 0;
        while more {
            if t.th32OwnerProcessID == pid {
                if let Some(th) = Handle::new(OpenThread(THREAD_SUSPEND_RESUME, 0, t.th32ThreadID)) {
                    resumed |= ResumeThread(th.0) != u32::MAX;
                }
            }
            more = Thread32Next(snap.0, &mut t) != 0;
        }
        resumed
    }
}

/// Starts `cmd` suspended, puts it in a new job, then lets it run: whatever it starts is in the
/// job from its first instruction on. Without a job (Windows refused one) it still runs.
fn spawn_in_job(cmd: &mut Command, flags: u32, kill_on_close: bool) -> std::io::Result<Child> {
    cmd.creation_flags(flags | CREATE_SUSPENDED);
    let mut child = cmd.spawn()?;
    let h = child.as_raw_handle() as HANDLE;
    let job = new_job(kill_on_close);
    // SAFETY: the child's own process handle
    let joined = job.as_ref().is_some_and(|j| unsafe { AssignProcessToJobObject(j.0, h) } != 0);
    if !resume(child.id()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(std::io::Error::other("couldn't start the program (it stayed suspended)"));
    }
    if let (true, Some(job), Some(start)) = (joined, job, times(h).map(|t| t.0)) {
        let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain(|(_, _, j)| job_active(j.0) > 0);
        jobs.push((child.id(), start, job));
    }
    Ok(child)
}

/// Ends this process at once: no other thread is waited for, nothing is cleaned up.
pub fn end_me(code: i32) -> ! {
    // SAFETY: ends this process (not `ExitProcess`, which waits for what the graphics driver does as it's unloaded)
    unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
    std::process::abort()
}

/// Starts `cmd` with a job of its own (its "process group"): [`signal_group`] reaches it and what
/// it starts, and nothing from LocalLM's console (if it has one) reaches it.
pub fn spawn_group(cmd: &mut Command) -> std::io::Result<Child> {
    spawn_in_job(cmd, CREATE_NO_WINDOW, false)
}

/// Starts `cmd` with no console at all and out of LocalLM's job, if it is in one: closing the
/// terminal it was started from doesn't take it down (Linux's `setsid`).
pub fn spawn_session(cmd: &mut Command) -> std::io::Result<Child> {
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
    match cmd.spawn() {
        Ok(c) => Ok(c),
        // a job that doesn't allow leaving it: then it stays in, which is all Windows allows
        Err(_) => {
            cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
            cmd.spawn()
        }
    }
}

/// Like [`spawn_group`], and Windows ends it and everything it started when LocalLM ends, even
/// if LocalLM is killed (the job is "kill on close", and only LocalLM holds it).
pub fn spawn_owned(cmd: &mut Command) -> std::io::Result<Child> {
    spawn_in_job(cmd, CREATE_NO_WINDOW, true)
}

/// Puts a running process (and what it starts from now on) in a "kill on close" job; the job
/// ends with the returned handle. For programs another library started, such as the terminal's
/// shell.
pub fn adopt(pid: u32) -> Option<Handle> {
    let job = new_job(true)?;
    let p = open(pid, PROCESS_SET_QUOTA | PROCESS_TERMINATE)?;
    // SAFETY: our job and an open process handle
    (unsafe { AssignProcessToJobObject(job.0, p.0) } != 0).then_some(job)
}

/// Ends everything in `job`.
pub fn end_job(job: &Handle) {
    // SAFETY: our job
    unsafe { TerminateJobObject(job.0, KILLED_EXIT) };
}

// ------------------------------------------------------------------ signals

fn open(pid: u32, access: u32) -> Option<Handle> {
    // SAFETY: no preconditions; failure is a null handle
    Handle::new(unsafe { OpenProcess(access, 0, pid) })
}

fn terminate(pid: u32) {
    if pid == 0 || pid == own_pid() {
        return;
    }
    if let Some(h) = open(pid, PROCESS_TERMINATE) {
        // SAFETY: an open process handle
        unsafe { TerminateProcess(h.0, KILLED_EXIT) };
    }
}

/// The name of the event that asks LocalLM's process `pid` to stop (`platform::signals`).
pub(super) fn stop_event_name(pid: u32) -> String {
    format!("Local\\llm-panel-stop-{pid}")
}

/// Asks LocalLM's own process `pid` to stop cleanly; false if it isn't listening for that.
fn ask_to_stop(pid: u32) -> bool {
    let name = wide(stop_event_name(pid));
    // SAFETY: a NUL-terminated name; the handle is closed by `Handle`
    unsafe { Handle::new(OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr())).is_some_and(|ev| SetEvent(ev.0) != 0) }
}

/// A Ctrl+C on the console `pid` is attached to (each program started here has a hidden console of
/// its own), for every program on it. Sent by the helper, which waits at most 2 s.
fn ctrl_c(pid: u32) -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    let Ok(mut child) = command(me).arg(CTRL_C_ARG).arg(pid.to_string()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
    else {
        return false;
    };
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) if t0.elapsed() < Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// The Ctrl+C helper: attaches to the console of the process named on the command line and sends
/// Ctrl+C to everything on it, ignoring it itself. Never returns when this process is the helper.
pub fn helper_main(args: &[String]) {
    if args.first().map(String::as_str) != Some(CTRL_C_ARG) {
        return;
    }
    let Some(pid) = args.get(1).and_then(|p| p.parse::<u32>().ok()) else { std::process::exit(2) };
    // SAFETY: console calls on this process only
    let sent = unsafe {
        FreeConsole();
        AttachConsole(pid) != 0 && SetConsoleCtrlHandler(None, 1) != 0 && GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) != 0
    };
    std::process::exit(if sent { 0 } else { 1 })
}

/// Asks or makes a process stop, never this one: `Int` is a Ctrl+C on its console, `Term` asks
/// LocalLM's own daemon through its stop event and ends anything else, `Kill` ends it.
pub fn signal(pid: i32, sig: Sig) {
    if pid <= 0 || pid as u32 == own_pid() {
        return;
    }
    let pid = pid as u32;
    match sig {
        Sig::Int => {
            ctrl_c(pid);
        }
        Sig::Term => {
            if !ask_to_stop(pid) {
                terminate(pid)
            }
        }
        Sig::Kill => terminate(pid),
    }
}

/// The same for a "process group": a program started with [`spawn_group`] or [`spawn_owned`]
/// and everything it started. `Int` is a Ctrl+C on its console; `Term` and `Kill` end its job and
/// its process tree.
///
/// The process and its tree are reached only while `pgid` is a process started from this one
/// (running, or ended but still open): Windows gives a gone process's pid to the next one, so the
/// pid alone may name another program by now. A job made here holds only what started in it, so
/// it is ended either way.
pub fn signal_group(pgid: i32, sig: Sig) {
    if pgid <= 0 || pgid as u32 == own_pid() {
        return;
    }
    let pid = pgid as u32;
    let ours = started_here(pid);
    if sig == Sig::Int {
        if ours {
            ctrl_c(pid);
        }
        return;
    }
    let tree = if ours { descendants(pgid) } else { Vec::new() };
    {
        let jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        for (_, _, job) in jobs.iter().filter(|(p, _, _)| *p == pid) {
            end_job(job);
        }
    }
    if ours {
        terminate(pid);
    }
    signal_all(&tree, Sig::Kill);
}

// ------------------------------------------------------------------ what is running

/// (creation, exit) times of a process, as 100 ns units since 1601.
fn times(h: HANDLE) -> Option<(u64, u64)> {
    let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    // SAFETY: an open process handle and four out-parameters
    unsafe {
        let mut t: [FILETIME; 4] = std::mem::zeroed();
        let [c, e, k, u] = &mut t;
        (GetProcessTimes(h, c, e, k, u) != 0).then(|| (ft(t[0]), ft(t[1])))
    }
}

fn start_time(pid: u32) -> Option<u64> {
    times(open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?.0).map(|t| t.0)
}

fn still_active(h: HANDLE) -> bool {
    let mut code = 0u32;
    // SAFETY: an open process handle
    unsafe { GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE as u32 }
}

/// The process exists and hasn't ended.
pub fn alive(pid: i32) -> bool {
    running(pid)
}

/// The process is running (not ended).
pub fn running(pid: i32) -> bool {
    pid > 0 && open(pid as u32, PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|h| still_active(h.0))
}

/// The process has ended (here nothing tells that one is on its way out).
pub fn ending(pid: i32) -> bool {
    !running(pid)
}

/// One process in a snapshot: pid, parent pid, program file name.
struct Entry {
    pid: u32,
    ppid: u32,
    exe: String,
}

fn snapshot() -> Vec<Entry> {
    let mut out = vec![];
    // SAFETY: a process snapshot walked with a correctly sized entry
    unsafe {
        let Some(snap) = Handle::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)) else { return out };
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap.0, &mut e) != 0;
        while more {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            out.push(Entry { pid: e.th32ProcessID, ppid: e.th32ParentProcessID, exe: String::from_utf16_lossy(&e.szExeFile[..n]) });
            more = Process32NextW(snap.0, &mut e) != 0;
        }
    }
    out
}

/// (parent pid, start time) of a live process.
pub fn stat(pid: i32) -> Option<(i32, u64)> {
    if pid <= 0 {
        return None;
    }
    let start = start_time(pid as u32)?;
    let ppid = snapshot().into_iter().find(|e| e.pid == pid as u32)?.ppid;
    Some((ppid as i32, start))
}

/// The process `pid` is still the one that had this start time (running, pid not reused).
/// None: a process's start time here is the wall-clock time it started (not counted from the
/// boot), so a saved pid and start time can't name another process after a reboot.
pub fn boot_id() -> Option<String> {
    None
}

pub fn same_process(pid: i32, start: u64) -> bool {
    pid > 0
        && open(pid as u32, PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|h| still_active(h.0) && times(h.0).is_some_and(|t| t.0 == start))
}

/// The pid Windows recorded as `pid`'s parent, read from the process itself (so also for one that
/// has ended but is still open somewhere).
fn parent_of(pid: u32) -> Option<u32> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    // SAFETY: a zeroed structure of the size the class expects
    unsafe {
        let mut pbi: PROCESS_BASIC_INFORMATION = std::mem::zeroed();
        let st = NtQueryInformationProcess(h.0, ProcessBasicInformation, (&raw mut pbi).cast(), size_of::<PROCESS_BASIC_INFORMATION>() as u32, std::ptr::null_mut());
        (st >= 0).then_some(pbi.InheritedFromUniqueProcessId as u32)
    }
}

/// `pid` is a process started from this one, directly or by one of its children (running, or
/// ended but still open). Every parent link must lead to a process that started no later than
/// its child: a link to a pid that Windows has given to another program since doesn't count.
fn started_here(pid: u32) -> bool {
    let me = own_pid();
    let (Some(my_start), Some(mut start)) = (start_time(me), start_time(pid)) else { return false };
    let mut p = pid;
    for _ in 0..64 {
        let Some(parent) = parent_of(p) else { return false };
        if parent == me {
            return start >= my_start;
        }
        let Some(parent_start) = start_time(parent) else { return false };
        if parent == p || start < parent_start {
            return false;
        }
        (p, start) = (parent, parent_start);
    }
    false
}

/// Windows still has this process, running or ended: ended, only while somebody has it open.
#[doc(hidden)]
pub fn there(pid: i32) -> bool {
    start_time(pid as u32).is_some()
}

/// All live descendants of `pid` as (pid, start time), found by following parent links (a child
/// counts only if it started after its parent: a dead parent's pid may belong to someone else now).
/// None once `pid` itself is gone: Windows keeps a dead parent's pid in its children and gives it
/// to other processes, so whoever names that pid as its parent may be anyone's child.
pub fn descendants(pid: i32) -> Vec<(i32, u64)> {
    let Some(start) = start_time(pid as u32) else { return Vec::new() };
    let all = snapshot();
    let mut out: Vec<(i32, u64)> = Vec::new();
    let mut todo = vec![(pid as u32, start)];
    while let Some((parent, parent_start)) = todo.pop() {
        for e in all.iter().filter(|e| e.ppid == parent && e.pid != pid as u32 && e.pid != 0) {
            if out.iter().any(|&(o, _)| o == e.pid as i32) {
                continue;
            }
            let Some(st) = start_time(e.pid) else { continue };
            if st < parent_start {
                continue;
            }
            out.push((e.pid as i32, st));
            todo.push((e.pid, st));
        }
    }
    out
}

/// `pid` is `ancestor` or one of its descendants.
pub fn descends_from(pid: i32, ancestor: i32) -> bool {
    let all = snapshot();
    let mut p = pid as u32;
    let mut start = start_time(p);
    for _ in 0..64 {
        if p == ancestor as u32 {
            return true;
        }
        let Some(e) = all.iter().find(|e| e.pid == p) else { return false };
        let parent_start = start_time(e.ppid);
        if e.ppid == 0 || e.ppid == p || matches!((start, parent_start), (Some(s), Some(ps)) if s < ps) {
            return false;
        }
        p = e.ppid;
        start = parent_start;
    }
    false
}

/// Sends `sig` to each process of `list` that is still the one recorded (pid and start time).
pub fn signal_all(list: &[(i32, u64)], sig: Sig) {
    for &(p, st) in list {
        if same_process(p, st) {
            signal(p, sig);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    /// Windows has no process groups: each process is its own.
    pub pgrp: i32,
}

/// Every process there is (running ones).
pub fn procs() -> Vec<Proc> {
    snapshot().into_iter().filter(|e| e.pid != 0).map(|e| Proc { pid: e.pid as i32, ppid: e.ppid as i32, pgrp: e.pid as i32 }).collect()
}

/// Every process id there is now.
pub fn pids() -> Vec<i32> {
    snapshot().into_iter().filter(|e| e.pid != 0).map(|e| e.pid as i32).collect()
}

const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005_u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023_u32 as i32;

/// The process's command line as Windows keeps it.
fn command_line(pid: u32) -> Option<String> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    // u64s, so the UNICODE_STRING at the start is aligned
    let mut buf = vec![0u64; 512];
    let mut len = 0u32;
    // SAFETY: a buffer of the size given; Windows writes a UNICODE_STRING pointing into it
    unsafe {
        let mut st = NtQueryInformationProcess(h.0, ProcessCommandLineInformation, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut len);
        if matches!(st, STATUS_INFO_LENGTH_MISMATCH | STATUS_BUFFER_OVERFLOW | STATUS_BUFFER_TOO_SMALL) && len as usize > buf.len() * 8 {
            buf = vec![0u64; (len as usize).div_ceil(8)];
            st = NtQueryInformationProcess(h.0, ProcessCommandLineInformation, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut len);
        }
        if st < 0 {
            return None;
        }
        let us = &*(buf.as_ptr() as *const UNICODE_STRING);
        if us.Buffer.is_null() || us.Length == 0 {
            return Some(String::new());
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(us.Buffer, us.Length as usize / 2)))
    }
}

/// A command line split into arguments the way programs built with the C runtime split it.
fn split_args(line: &str) -> Vec<String> {
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;
    if line.trim().is_empty() {
        // (an empty line would give this program's own path)
        return vec![];
    }
    let w = wide(line);
    let mut n = 0i32;
    // SAFETY: a NUL-terminated line; the array is LocalAlloc'd and freed by `Local`
    unsafe {
        let argv = CommandLineToArgvW(w.as_ptr(), &mut n);
        if argv.is_null() {
            return vec![line.to_string()];
        }
        let _free = super::win::Local(argv.cast());
        (0..n.max(0) as usize).map(|i| super::win::from_wide(*argv.add(i))).collect()
    }
}

/// The process's arguments, each followed by a NUL (the form of Linux's `/proc/<pid>/cmdline`).
pub fn cmdline(pid: i32) -> Option<Vec<u8>> {
    if pid <= 0 {
        return None;
    }
    let mut out = Vec::new();
    for a in split_args(&command_line(pid as u32)?) {
        out.extend_from_slice(a.as_bytes());
        out.push(0);
    }
    Some(out)
}

/// Reads a pointer-sized value from another process.
fn read_usize(h: HANDLE, at: usize) -> Option<usize> {
    let mut v = 0usize;
    let mut n = 0usize;
    // SAFETY: reading into a local of the size asked for
    let ok = unsafe { ReadProcessMemory(h, at as *const _, (&raw mut v).cast(), size_of::<usize>(), &mut n) };
    (ok != 0 && n == size_of::<usize>()).then_some(v)
}

/// The value of `key` in the process's environment (names compared without case, as Windows does).
/// Read from the process's memory: its PEB, its parameters, then the environment block (x64
/// layout: parameters at PEB + 0x20, environment at + 0x80, its size at + 0x3F0).
pub fn env_value(pid: i32, key: &str) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    let h = open(pid as u32, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    // SAFETY: a zeroed structure of the size the class expects
    let peb = unsafe {
        let mut pbi: PROCESS_BASIC_INFORMATION = std::mem::zeroed();
        let st = NtQueryInformationProcess(
            h.0,
            ProcessBasicInformation,
            (&raw mut pbi).cast(),
            size_of::<PROCESS_BASIC_INFORMATION>() as u32,
            std::ptr::null_mut(),
        );
        if st < 0 || pbi.PebBaseAddress.is_null() {
            return None;
        }
        pbi.PebBaseAddress as usize
    };
    let params = read_usize(h.0, peb + 0x20)?;
    let env = read_usize(h.0, params + 0x80)?;
    let size = match read_usize(h.0, params + 0x3F0)? {
        0 => 32 * 1024,
        n => n.min(1 << 20),
    };
    let mut block = vec![0u16; size / 2];
    let mut n = 0usize;
    // SAFETY: reading into a buffer of the size asked for
    if unsafe { ReadProcessMemory(h.0, env as *const _, block.as_mut_ptr().cast(), block.len() * 2, &mut n) } == 0 {
        return None;
    }
    let prefix: Vec<u16> = format!("{key}=").encode_utf16().collect();
    let same = |a: u16, b: u16| a == b || (a < 128 && b < 128 && (a as u8).eq_ignore_ascii_case(&(b as u8)));
    block[..n / 2]
        .split(|&c| c == 0)
        .take_while(|kv| !kv.is_empty())
        .find(|kv| kv.len() >= prefix.len() && kv.iter().zip(&prefix).all(|(&a, &b)| same(a, b)))
        .map(|kv| String::from_utf16_lossy(&kv[prefix.len()..]))
}

/// The process runs as this user.
fn owned_by_me(pid: u32, me: &[u8]) -> bool {
    let Some(p) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return false };
    // SAFETY: token queries into an aligned buffer of the size Windows asks for
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(p.0, TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let token = Handle(token);
        let mut len = 0u32;
        GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        if GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) == 0 {
            return false;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        EqualSid(user.User.Sid, me.as_ptr() as *mut _) != 0
    }
}

/// `C:\Tools\opencode.exe` → `C:/Tools/opencode`: how the program names in a command line are
/// given to the matching code, which splits on `/` (as Linux paths do) and expects no `.exe`.
fn program_form(arg: &str) -> String {
    let a = arg.replace('\\', "/");
    let lower = a.to_ascii_lowercase();
    match [".exe", ".cmd", ".bat", ".com"].iter().find(|e| lower.ends_with(*e)) {
        Some(e) => a[..a.len() - e.len()].to_string(),
        None => a,
    }
}

/// The current user's processes other than this one, for `pred(name, argv)` to pick from:
/// `name` is the program's file name without `.exe` (Linux's `comm`), and the first two
/// arguments (the program, or an interpreter and its script) come with `/` separators and without
/// `.exe` (see [`program_form`]); the others are as they were given.
pub fn find_user_procs(pred: impl Fn(&[u8], &[&[u8]]) -> bool) -> Vec<i32> {
    let Some(me) = super::user::sid() else { return vec![] };
    let mine = own_pid();
    let mut out = vec![];
    for e in snapshot() {
        if e.pid == 0 || e.pid == mine || !owned_by_me(e.pid, &me) {
            continue;
        }
        let Some(line) = command_line(e.pid) else { continue };
        let mut args = split_args(&line);
        if args.is_empty() {
            continue;
        }
        for a in args.iter_mut().take(2) {
            *a = program_form(a);
        }
        let argv: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
        let name = program_form(&e.exe);
        if pred(name.as_bytes(), &argv) {
            out.push(e.pid as i32);
        }
    }
    out
}

/// What the Code screen's list of running processes needs to know about one process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub pid: i32,
    pub ppid: i32,
    /// Windows has no process groups or sessions in the Unix sense: 0.
    pub pgid: i32,
    pub sid: i32,
    /// Windows has no terminal process groups: 0.
    pub tpgid: i32,
    /// The creation time Windows records (a FILETIME): with the pid, it names this process and no
    /// later one that gets the same pid.
    pub start: u64,
    /// Start time in milliseconds since the Unix epoch.
    pub start_ms: u64,
}

/// A FILETIME (100 ns steps since 1601) as milliseconds since the Unix epoch.
fn filetime_ms(ft: u64) -> u64 {
    (ft / 10_000).saturating_sub(11_644_473_600_000)
}

/// [`Facts`] of a running process.
pub fn facts_of(pid: i32) -> Option<Facts> {
    let e = snapshot().into_iter().find(|e| e.pid == pid as u32 && pid > 0)?;
    let start = start_time(e.pid)?;
    Some(Facts { pid, ppid: e.ppid as i32, pgid: 0, sid: 0, tpgid: 0, start, start_ms: filetime_ms(start) })
}

/// [`Facts`] of every running process this user may open.
pub fn all_facts() -> Vec<Facts> {
    snapshot()
        .into_iter()
        .filter(|e| e.pid != 0)
        .filter_map(|e| {
            let start = start_time(e.pid)?;
            Some(Facts { pid: e.pid as i32, ppid: e.ppid as i32, pgid: 0, sid: 0, tpgid: 0, start, start_ms: filetime_ms(start) })
        })
        .collect()
}

/// Windows has no control groups (a Job object plays their part).
pub fn cgroup(_pid: i32) -> Option<String> {
    None
}

/// Windows has no control groups.
pub fn cgroup_pids(_path: &str) -> Vec<i32> {
    Vec::new()
}

/// The TCP ports each of `pids` listens on, from the system's tables of listening sockets
/// (`GetExtendedTcpTable`, IPv4 and IPv6).
pub fn listening_ports(pids: &[i32]) -> std::collections::HashMap<i32, Vec<u16>> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    let mut out: std::collections::HashMap<i32, Vec<u16>> = std::collections::HashMap::new();
    // AF_INET and AF_INET6, with each family's row size
    for (family, row) in [(2u32, size_of::<MIB_TCPROW_OWNER_PID>()), (23u32, size_of::<MIB_TCP6ROW_OWNER_PID>())] {
        let mut size = 0u32;
        let mut buf: Vec<u32> = Vec::new();
        // the table can grow between the call that sizes it and the one that fills it
        for _ in 0..4 {
            buf.resize((size as usize).div_ceil(4).max(1), 0);
            // SAFETY: the buffer is `size` bytes (rounded up to whole u32s), as the call is told
            let rc = unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0) };
            if rc == 0 {
                break;
            }
            if rc != 122 {
                // anything but ERROR_INSUFFICIENT_BUFFER
                size = 0;
                break;
            }
        }
        if size == 0 || buf.is_empty() {
            continue;
        }
        let n = buf[0] as usize;
        let bytes: &[u8] = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), buf.len() * 4) };
        for i in 0..n {
            let at = 4 + i * row;
            if at + row > bytes.len() {
                break;
            }
            let word = |off: usize| u32::from_ne_bytes(bytes[at + off..at + off + 4].try_into().unwrap_or([0; 4]));
            // v4: state, local addr, local port, remote addr, remote port, pid
            // v6: local addr[16], scope, local port, remote addr[16], scope, remote port, state, pid
            let (port, pid) = if family == 2 { (word(8), word(20)) } else { (word(20), word(52)) };
            let port = u16::from_be((port & 0xffff) as u16);
            if pids.contains(&(pid as i32)) {
                let v = out.entry(pid as i32).or_default();
                if !v.contains(&port) {
                    v.push(port);
                    v.sort_unstable();
                }
            }
        }
    }
    out
}

/// Several variables of the process's environment at once, in the order of `keys` (names compared
/// without case). None when the environment can't be read.
pub fn env_values(pid: i32, keys: &[&str]) -> Option<Vec<Option<String>>> {
    open(pid as u32, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    Some(keys.iter().map(|k| env_value(pid, k)).collect())
}

/// A process's environment is there from its start on Windows.
pub fn starting(_pid: i32) -> bool {
    false
}

/// Another process's working folder isn't read on Windows.
pub fn cwd(_pid: i32) -> Option<std::path::PathBuf> {
    None
}

/// Windows has no control groups.
pub fn cgroup_kill(_path: &str) -> bool {
    false
}

/// Windows has no control groups to move a process between.
pub fn own_scope(_pids: &[i32], _unit: &str) -> Result<(), String> {
    Err("there are no scopes on Windows".into())
}

/// Ends a process and everything it started at once (`taskkill /T /F`).
pub fn kill_tree(pid: i32) {
    if pid <= 0 || pid as u32 == own_pid() {
        return;
    }
    let _ = command("taskkill").args(["/T", "/F", "/PID", &pid.to_string()]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}
