//! Everything that depends on the operating system, behind one small interface.
//!
//! Each area has a Linux body (`linux/`) and a Windows body (`windows/`) with the same functions.
//! Nothing outside this folder uses libc, windows-sys, `std::os::{unix,windows}`, `/proc` or a
//! `cfg` on the OS: `tests/platform_boundary.rs` checks that. The Linux bodies are the code LLM
//! Panel always had, moved here unchanged; the Windows bodies do the same job with Windows' own
//! means (named pipes, job objects, Toolhelp snapshots, console control events).
//!
//! The folder is self-contained (no `crate::` paths), so `tests/jcode_gate.rs` builds it too and
//! runs the gate the way jcode runs it on both systems.
//!
//! - `ipc`: local connections (Unix sockets / named pipes).
//! - `proc`: finding, starting and stopping processes.
//! - `fs`: file modes and owners, links, file locks, mapped files.
//! - `signals`: Ctrl+C, terminal hang-ups and stop requests.
//! - `user`: the user's home folder and id.
//! - `sys`: the machine (RAM, libraries, programs on `PATH`).
//! - `desktop`: notifications, terminals, fonts, the app launcher.
//! - `term`: the Code screen terminal's PTY, shell and fonts.

#[cfg_attr(windows, path = "windows/ipc.rs")]
#[cfg_attr(not(windows), path = "linux/ipc.rs")]
pub mod ipc;

#[cfg_attr(windows, path = "windows/proc.rs")]
#[cfg_attr(not(windows), path = "linux/proc.rs")]
pub mod proc;

#[cfg_attr(windows, path = "windows/fs.rs")]
#[cfg_attr(not(windows), path = "linux/fs.rs")]
pub mod fs;

#[cfg_attr(windows, path = "windows/signals.rs")]
#[cfg_attr(not(windows), path = "linux/signals.rs")]
pub mod signals;

#[cfg_attr(windows, path = "windows/user.rs")]
#[cfg_attr(not(windows), path = "linux/user.rs")]
pub mod user;

#[cfg_attr(windows, path = "windows/sys.rs")]
#[cfg_attr(not(windows), path = "linux/sys.rs")]
pub mod sys;

#[cfg_attr(windows, path = "windows/desktop.rs")]
#[cfg_attr(not(windows), path = "linux/desktop.rs")]
pub mod desktop;

#[cfg_attr(windows, path = "windows/term.rs")]
#[cfg_attr(not(windows), path = "linux/term.rs")]
pub mod term;

/// What to ask of a process. On Linux these are the signals of the same names. Windows has no
/// signals: `Int` is a console Ctrl+C where one can be delivered, and `Term` and `Kill` end the
/// process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sig {
    Term,
    Int,
    Kill,
}

pub use proc::command;

/// This build is for Windows. For product decisions that differ by system (which jcode build to
/// install, what setup downloads, features left out on Windows); both branches are compiled
/// everywhere, so neither rots.
#[allow(dead_code)] // (the Windows port's first users come in the next change)
pub const WINDOWS: bool = cfg!(windows);
