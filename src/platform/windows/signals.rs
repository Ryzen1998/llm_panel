//! Console events on Windows, which stand in for Linux's signals: Ctrl+C, Ctrl+Break, the console
//! window closing, logoff and shutdown. Plus the named event `locallm stop` uses instead of a
//! SIGTERM.

use super::win::wide;
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, SetConsoleCtrlHandler};
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, INFINITE, WaitForSingleObject};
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
