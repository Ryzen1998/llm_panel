//! Signals on Linux: stop requests (SIGTERM, SIGINT, SIGHUP), Ctrl+C while a program has
//! the terminal.

use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// The current disposition of `sig` is "ignore" (read without changing it).
pub fn signal_ignored(sig: libc::c_int) -> bool {
    // SAFETY: a null new action only reads the current one into `old`
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(sig, std::ptr::null(), &mut old) == 0 && old.sa_sigaction == libc::SIG_IGN
    }
}

/// For the daemon: a client that goes away must not kill it on the next write (SIGPIPE ignored),
/// and `systemctl stop`, a logout or Ctrl-C ask it to stop ([`stop_requested`]) instead of killing
/// it — but a SIGHUP/SIGINT ignored at entry (`nohup`, `cmd &` in a script) stays ignored.
pub fn catch_stop_requests() {
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        if sig != libc::SIGTERM && signal_ignored(sig) {
            continue;
        }
        unsafe { libc::signal(sig, on_stop as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t) };
    }
}

/// A stop was asked for since [`catch_stop_requests`].
pub fn stop_requested() -> bool {
    STOP.load(Ordering::Relaxed)
}

static TERM_SIGNAL: AtomicBool = AtomicBool::new(false);

extern "C" fn on_term_signal(_: libc::c_int) {
    TERM_SIGNAL.store(true, Ordering::SeqCst);
}

/// For the TUI: SIGTERM and SIGHUP (the terminal closed) set [`terminal_signalled`].
pub fn catch_terminal_signals() {
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_term_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        sa.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa.sa_mask);
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGHUP, &sa, std::ptr::null_mut());
    }
}

/// SIGTERM or SIGHUP arrived since [`catch_terminal_signals`].
pub fn terminal_signalled() -> bool {
    TERM_SIGNAL.load(Ordering::SeqCst)
}

/// Runs an interactive program in this terminal and waits for it, like system(3): Ctrl+C / Ctrl+\
/// are for the program, so this process ignores them while it waits; the program itself gets the
/// default handling back (ignored signals are inherited).
pub fn run_in_foreground(cmd: &mut Command) -> std::io::Result<ExitStatus> {
    use std::os::unix::process::CommandExt;
    unsafe {
        cmd.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGQUIT, libc::SIG_DFL);
            Ok(())
        });
    }
    let (old_int, old_quit) = unsafe { (libc::signal(libc::SIGINT, libc::SIG_IGN), libc::signal(libc::SIGQUIT, libc::SIG_IGN)) };
    let status = cmd.status();
    unsafe {
        libc::signal(libc::SIGINT, old_int);
        libc::signal(libc::SIGQUIT, old_quit);
    }
    status
}
