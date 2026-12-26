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

/// Bytes free for this user on the disk that holds `path` (the nearest folder of it that exists),
/// or None when it can't be read.
pub fn disk_free(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let dir = path.ancestors().find(|p| p.exists())?;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed structure the call fills, and a path that ends in NUL
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut st) != 0 {
            return None;
        }
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    }
}

/// Running under Wine (only Windows builds can be). For tests/platform.rs.
/// Fills `buf` with random bytes good enough for a key (the kernel's).
pub fn random(buf: &mut [u8]) -> std::io::Result<()> {
    let mut at = 0;
    while at < buf.len() {
        // SAFETY: the pointer and the length are of the rest of `buf`
        let n = unsafe { libc::getrandom(buf[at..].as_mut_ptr().cast(), buf.len() - at, 0) };
        if n > 0 {
            at += n as usize;
        } else {
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(dead_code)]
pub fn under_wine() -> bool {
    false
}

/// The Linux distribution and those it's like, in one line ("cachyos arch").
pub fn distro() -> String {
    distro_of(&std::fs::read_to_string("/etc/os-release").unwrap_or_default())
}

fn distro_of(os_release: &str) -> String {
    let value = |name: &str| os_release.lines().find_map(|l| l.strip_prefix(name)).map(|v| v.trim().trim_matches(['"', '\'']).to_string()).unwrap_or_default();
    format!("{} {}", value("ID="), value("ID_LIKE=")).trim().to_lowercase()
}

/// Where CUDA's toolkit may be, the likeliest first.
pub fn cuda_places() -> Vec<PathBuf> {
    [std::env::var_os("CUDA_HOME").map(PathBuf::from), Some("/opt/cuda".into()), Some("/usr/local/cuda".into())].into_iter().flatten().collect()
}

/// A C++ compiler for CUDA's: its folder, where one must be named (Windows).
pub fn cxx() -> Option<PathBuf> {
    which("c++")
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

/// The shared libraries `program` needs that the dynamic linker can't find (`ldd`'s "not found"
/// lines), by file name. Empty when all are found, or when `ldd` can't tell.
pub fn missing_libraries(program: &Path) -> Vec<String> {
    let Ok(out) = Command::new("ldd").arg(program).stdin(Stdio::null()).stderr(Stdio::null()).output() else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains("=> not found"))
        .filter_map(|l| l.split_whitespace().next().map(str::to_string))
        .collect()
}
