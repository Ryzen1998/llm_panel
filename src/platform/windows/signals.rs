//! Console events on Windows, which stand in for Linux's signals: Ctrl+C, Ctrl+Break, the console
//! window closing, logoff and shutdown. Plus the named event `llm-panel stop` uses instead of a
//! SIGTERM, and the gate's "a crash is a no".

use super::win::wide;
use std::io::Read;
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, SetConsoleCtrlHandler};
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentProcess, GetCurrentProcessId, INFINITE, TerminateProcess, WaitForSingleObject};
use windows_sys::core::BOOL;

/// The process is being ended (console closed, logoff, shutdown): Windows ends it as soon as the
/// handler returns, so the handler waits a little for the main loop to finish its clean stop.
fn ending(event: u32) -> bool {
    matches!(event, CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT)
}

static STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn on_stop(event: u32) -> BOOL {
    STOP.store(true, Ordering::SeqCst);
    if ending(event) {
        // (the process exits from main before this, once it has stopped)
        std::thread::sleep(Duration::from_secs(4));
    }
    1
}

/// For the daemon: Ctrl+C, Ctrl+Break, closing its console, a logoff or `llm-panel stop` ask it
/// to stop ([`stop_requested`]) instead of killing it. `llm-panel stop` sets the named event
/// `Local\llm-panel-stop-<pid>` (see `platform::proc::signal`). (A write to a client that went
/// away is an error on Windows, never a signal.)
pub fn catch_stop_requests() {
    // SAFETY: a handler that only stores to an atomic and sleeps
    unsafe { SetConsoleCtrlHandler(Some(on_stop), 1) };
    // SAFETY: GetCurrentProcessId has no preconditions
    let name = wide(super::proc::stop_event_name(unsafe { GetCurrentProcessId() }));
    // SAFETY: a NUL-terminated name, default security (this user, SYSTEM and administrators)
    let ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, name.as_ptr()) };
    if !ev.is_null() {
        let ev = ev as usize;
        std::thread::spawn(move || {
            // SAFETY: the event stays open for the life of the process
            if unsafe { WaitForSingleObject(ev as _, INFINITE) } == 0 {
                STOP.store(true, Ordering::SeqCst);
            }
        });
    }
}

/// A stop was asked for since [`catch_stop_requests`].
pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

static TERM_SIGNAL: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn on_term_signal(event: u32) -> BOOL {
    if !ending(event) {
        // Ctrl+C and Ctrl+Break: the default (in raw mode they arrive as keys anyway)
        return 0;
    }
    TERM_SIGNAL.store(true, Ordering::SeqCst);
    // time for the terminal UI to put the console back and exit
    std::thread::sleep(Duration::from_secs(3));
    1
}

/// For the TUI: its console closing, a logoff or a shutdown set [`terminal_signalled`].
pub fn catch_terminal_signals() {
    // SAFETY: a handler that only stores to an atomic and sleeps
    unsafe { SetConsoleCtrlHandler(Some(on_term_signal), 1) };
}

/// The console is closing (or the user is logging off) since [`catch_terminal_signals`].
pub fn terminal_signalled() -> bool {
    TERM_SIGNAL.load(Ordering::SeqCst)
}

static EXIT_CODE: AtomicU32 = AtomicU32::new(2);

unsafe extern "system" fn exit_now(_: u32) -> BOOL {
    // SAFETY: ends this process at once, like _exit
    unsafe { TerminateProcess(GetCurrentProcess(), EXIT_CODE.load(Ordering::Relaxed)) };
    1
}

unsafe extern "system" fn exit_on_crash(_: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: as above
    unsafe { TerminateProcess(GetCurrentProcess(), EXIT_CODE.load(Ordering::Relaxed)) };
    // EXCEPTION_EXECUTE_HANDLER (not reached)
    1
}

/// Every console event, and a crash, make the process exit with `code` at once: Windows would
/// otherwise end it with a code of its own (a crash code like 0xC0000005), which jcode reads as
/// "allow" from its gate. No crash dialog either, which would hang the gate. (A process ended
/// from outside gets whatever code its killer picks: LLM Panel picks 2.)
pub fn exit_on_signals(code: i32) {
    EXIT_CODE.store(code as u32, Ordering::Relaxed);
    // SAFETY: plain process-wide settings; the handlers only end the process
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        SetConsoleCtrlHandler(Some(exit_now), 1);
        SetUnhandledExceptionFilter(Some(exit_on_crash));
    }
}

static TOLD_TO_STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn told_to_stop(_: u32) -> BOOL {
    TOLD_TO_STOP.store(true, Ordering::SeqCst);
    1
}

/// For the reaper: waits until standard input closes (the one process that writes to it ended,
/// however it ended) or this process gets a console event.
pub fn wait_for_stdin_eof_or_stop() {
    // SAFETY: a handler that only stores to an atomic
    unsafe { SetConsoleCtrlHandler(Some(told_to_stop), 1) };
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        let mut stdin = std::io::stdin();
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
        let _ = tx.send(());
    });
    while !TOLD_TO_STOP.load(Ordering::SeqCst) {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            _ => return,
        }
    }
}

unsafe extern "system" fn ignore_ctrl_c(event: u32) -> BOOL {
    (event == CTRL_C_EVENT || event == CTRL_BREAK_EVENT) as BOOL
}

/// Runs an interactive program in this console and waits for it: Ctrl+C and Ctrl+Break are for
/// the program, so this process ignores them while it waits. (A handler, not
/// `SetConsoleCtrlHandler(NULL)`, whose "ignore" the program would inherit.)
pub fn run_in_foreground(cmd: &mut Command) -> std::io::Result<ExitStatus> {
    use std::os::windows::process::CommandExt;
    // this console, not a hidden one of its own (`platform::command` hides it)
    cmd.creation_flags(0);
    // SAFETY: a handler that only returns a value
    unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl_c), 1) };
    let status = cmd.status();
    // SAFETY: removes the handler added above
    unsafe { SetConsoleCtrlHandler(Some(ignore_ctrl_c), 0) };
    status
}
