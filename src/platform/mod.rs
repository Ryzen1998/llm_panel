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
//! Windows in short: a socket path names a named pipe (the way jcode names its own); a process
//! LLM Panel starts goes into a job object of its own, which stands in for its process group (and
//! for PDEATHSIG, when Windows is to kill it with LLM Panel); a process LLM Panel ends gets exit
//! code 2, which jcode reads as "no" from its approval gate; `HOME` is set to `%USERPROFILE%` when
//! it's missing, so the data folder is `%USERPROFILE%\local-llm`.
//!
//! - `ipc`: local connections (Unix sockets / named pipes).
//! - `proc`: finding, starting and stopping processes.
//! - `fs`: file modes and owners, links, file locks, mapped files.
//! - `signals`: Ctrl+C, terminal hang-ups and stop requests.
//! - `user`: the user's home folder and id.
//! - `sys`: the machine (RAM, libraries, programs on `PATH`).
//! - `desktop`: notifications, terminals, fonts, the app launcher.
//! - `term`: the Code screen terminal's PTY, shell and fonts.
//! - `screen`: screenshots of every monitor (the compositor, X11 or the desktop portal on Linux;
//!   GDI on Windows).
//! - `launcher`: shortcuts and app ids for artifacts installed as apps (Windows; Linux needs none).
//! - `net`: this computer's own addresses and the networks it reaches directly (an app's internet
//!   stays off them).
//! - `direct`: requests to this computer never go through the user's proxy.
//! - `wall`: starting a program that can't see one folder (Linux's namespaces).

pub mod direct;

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

#[cfg_attr(windows, path = "windows/screen.rs")]
#[cfg_attr(not(windows), path = "linux/screen.rs")]
pub mod screen;

#[cfg_attr(windows, path = "windows/launcher.rs")]
#[cfg_attr(not(windows), path = "linux/launcher.rs")]
pub mod launcher;

#[cfg_attr(windows, path = "windows/net.rs")]
#[cfg_attr(not(windows), path = "linux/net.rs")]
pub mod net;

#[cfg_attr(windows, path = "windows/wall.rs")]
#[cfg_attr(not(windows), path = "linux/wall.rs")]
pub mod wall;

/// A screenshot of every monitor, as one picture laid out like the desktop.
pub struct Shot {
    pub img: image::RgbaImage,
    /// How many monitors are in it (0 when the way it was taken doesn't say), and how many
    /// couldn't be taken.
    pub monitors: usize,
    pub missed: usize,
    /// How it was taken ("the desktop portal").
    pub method: String,
}

/// Why there's no screenshot. (Windows asks nobody: there it only fails.)
#[derive(Debug, PartialEq)]
#[cfg_attr(windows, allow(dead_code))]
pub enum ShotError {
    /// The desktop said no. `undo`: it said no without asking, from an earlier "Deny" it keeps,
    /// and this command makes it ask again; `None`: the user said no just now.
    Refused { undo: Option<String> },
    /// The desktop would ask the user first but couldn't: GNOME asks only while LLM Panel's
    /// window is in front.
    Unasked,
    /// The user closed the desktop's question without answering.
    Cancelled,
    /// The caller stopped it.
    Stopped,
    /// Nothing here could take it; the text says what was tried and how each went.
    Failed(String),
}

/// Small helpers the Windows bodies share (wide strings, owned handles).
#[cfg(windows)]
#[path = "windows/win.rs"]
mod win;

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

/// Runs one of the platform's own hidden helpers when this process was started as one (on
/// Windows, the program that delivers a Ctrl+C to another console); returns at once otherwise.
pub fn run_helper_if_asked(args: &[String]) {
    proc::helper_main(args)
}

/// The Windows named pipe for a socket path, named the way jcode names its own pipes
/// (`crates/jcode-transport/src/windows.rs`): the file stem (letters, digits, `-` and `_`, at most
/// 32; `jcode` if none), then the first 16 hex digits of the SHA-256 of the whole path,
/// lower-cased, with `\` as `/`. The panel and jcode must agree exactly, or a client dials a pipe
/// nobody listens on.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn pipe_name(path: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    let stem: String = file_stem(path)
        .unwrap_or("jcode")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(32)
        .collect();
    let stem = if stem.is_empty() { "jcode" } else { &stem };
    let normalized = path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let digest = Sha256::digest(normalized.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!(r"\\.\pipe\{stem}-{hex}")
}

/// The file name without its extension, as Windows' `Path::file_stem` gives it.
#[cfg(windows)]
fn file_stem(path: &std::path::Path) -> Option<&str> {
    path.file_stem().and_then(|s| s.to_str())
}

/// The same for a Windows path seen from Linux (the tests check jcode's pipe names here too):
/// `\` and `/` both separate, and a leading dot isn't an extension.
#[cfg(not(windows))]
fn file_stem(path: &std::path::Path) -> Option<&str> {
    let name = path.to_str()?.rsplit(['/', '\\']).next()?;
    if name.is_empty() || name == ".." {
        return None;
    }
    match name.rfind('.') {
        Some(0) | None => Some(name),
        Some(i) => Some(&name[..i]),
    }
}

/// This build is for Windows. For product decisions that differ by system (which jcode build to
/// install, what setup downloads, features left out on Windows); both branches are compiled
/// everywhere, so neither rots.
pub const WINDOWS: bool = cfg!(windows);
