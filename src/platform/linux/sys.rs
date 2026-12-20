//! The machine on Linux: RAM from `/proc/meminfo`, libraries from `ldconfig`, programs from
//! `which`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Installed RAM in GiB (16 if it can't be read).
pub fn total_ram_gb() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|n| n.parse::<u64>().ok())
        })
        .map(|kb| kb / (1024 * 1024))
        .unwrap_or(16)
}

/// RAM in use and installed, in MiB. In use is what programs can't get back: `MemTotal` less
/// `MemAvailable` (the page cache doesn't count).
pub fn ram_mib() -> Option<(u64, u64)> {
    let s = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = |name: &str| s.lines().find(|l| l.starts_with(name))?.split_whitespace().nth(1)?.parse::<u64>().ok();
    let (total, available) = (kb("MemTotal:")?, kb("MemAvailable:")?);
    Some((total.saturating_sub(available) / 1024, total / 1024))
}

/// Running under Wine (only Windows builds can be). For tests/platform.rs.
#[cfg(test)]
#[allow(dead_code)]
pub fn under_wine() -> bool {
    false
}

/// Where `name` is on the `PATH`, as `which` finds it.
pub fn which(name: &str) -> Option<PathBuf> {
    let out = Command::new("which").arg(name).stderr(Stdio::null()).output().ok()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(PathBuf::from(s));
        }
    }
    None
}

/// CUDA 13's cuBLAS is installed system-wide (the dynamic linker knows `libcublasLt.so.13`).
pub fn has_system_cublas13() -> bool {
    Command::new("ldconfig").arg("-p").output().ok().is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("libcublasLt.so.13"))
}

/// The Python of the virtual environment in `venv` (a `.venv` folder).
pub fn venv_python(venv: &Path) -> PathBuf {
    venv.join("bin/python")
}

/// For a subcommand run from a terminal: print there. (A Linux program always has its terminal.)
pub fn attach_console() {}

/// For the terminal UI: a terminal of its own. (On Linux it runs in the one it was started from.)
pub fn open_console() {}
