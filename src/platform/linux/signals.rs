//! Signals on Linux: stop requests (SIGTERM, SIGINT, SIGHUP), Ctrl+C while a program has the
//! terminal, and the gate's "a signal is a no".

use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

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

static EXIT_CODE: AtomicI32 = AtomicI32::new(2);

extern "C" fn exit_now(_: libc::c_int) {
    // SAFETY: _exit is async-signal-safe
    unsafe { libc::_exit(EXIT_CODE.load(Ordering::Relaxed)) }
}

/// Every catchable request to end (SIGTERM, SIGINT, SIGHUP, SIGQUIT, SIGUSR1, SIGUSR2) makes the
/// process exit with `code` at once. (A process killed by a signal has no exit code at all.)
pub fn exit_on_signals(code: i32) {
    EXIT_CODE.store(code, Ordering::Relaxed);
    // SAFETY: the handler only calls _exit
    unsafe {
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGQUIT, libc::SIGUSR1, libc::SIGUSR2] {
            libc::signal(sig, exit_now as *const () as libc::sighandler_t);
        }
    }
}

static TOLD_TO_STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn told_to_stop(_: libc::c_int) {
    TOLD_TO_STOP.store(true, Ordering::SeqCst);
}

/// For the reaper: waits until standard input closes (the one process that writes to it ended,
/// however it ended) or this process is told to stop (SIGTERM, SIGINT, SIGQUIT). A hang-up is
/// ignored: its process group is orphaned when LLM Panel dies, and then the kernel hangs up on it.
pub fn wait_for_stdin_eof_or_stop() {
    use std::io::Read;
    // SAFETY: plain signal setup at the start of a single-threaded process; the handler only
    // stores to an atomic.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = told_to_stop as *const () as usize;
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGQUIT] {
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
    let mut buf = [0u8; 64];
    // polled with a timeout, so a signal between the check and the wait isn't missed for long
    while !TOLD_TO_STOP.load(Ordering::SeqCst) {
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
