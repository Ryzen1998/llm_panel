//! The machine on Windows: RAM from `GlobalMemoryStatusEx`, programs and DLLs on `PATH`, and the
//! console a command-line subcommand prints to.

use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    SetStdHandle,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Installed RAM in GiB (16 if it can't be read).
pub fn total_ram_gb() -> u64 {
    // SAFETY: a zeroed structure with its length set, as the call wants
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return 16;
        }
        m.ullTotalPhys / (1024 * 1024 * 1024)
    }
}

/// RAM in use and installed, in MiB. In use is what programs can't get back: the total less
/// what's available (the standby list doesn't count), as Task Manager shows it.
pub fn ram_mib() -> Option<(u64, u64)> {
    // SAFETY: a zeroed structure with its length set, as the call wants
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return None;
        }
        let mib = 1024 * 1024;
        Some((m.ullTotalPhys.saturating_sub(m.ullAvailPhys) / mib, m.ullTotalPhys / mib))
    }
}

/// Bytes free for this user on the disk that holds `path` (the nearest folder of it that exists),
/// or None when it can't be read.
pub fn disk_free(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let dir = path.ancestors().find(|p| p.exists())?;
    let name = super::win::wide(dir.as_os_str());
    let mut free = 0u64;
    // SAFETY: a NUL-ended wide path, and the one count asked for (the others may be null)
    let ok = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

/// Running under Wine, not Windows: tests leave out what Wine does differently (tests/platform.rs:
/// ACLs a Unix mode can't hold).
/// Fills `buf` with random bytes good enough for a key (Windows' own generator).
pub fn random(buf: &mut [u8]) -> std::io::Result<()> {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        // RtlGenRandom, under the name it's exported by
        #[link_name = "SystemFunction036"]
        fn rtl_gen_random(buf: *mut u8, len: u32) -> u8;
    }
    // SAFETY: the pointer and the length are `buf`'s
    if unsafe { rtl_gen_random(buf.as_mut_ptr(), buf.len() as u32) } != 0 { Ok(()) } else { Err(std::io::Error::other("no random numbers")) }
}

#[cfg(test)]
#[allow(dead_code)]
pub fn under_wine() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW};
    let name = super::win::wide("Software\\Wine");
    let mut key = std::ptr::null_mut();
    // SAFETY: a NUL-terminated name and an out-pointer; the key is closed at once
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, name.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return false;
        }
        RegCloseKey(key);
    }
    true
}

/// The extensions Windows runs a bare program name with (`PATHEXT`), lower-cased.
fn exe_extensions() -> Vec<String> {
    let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    pathext.split(';').filter(|e| e.starts_with('.')).map(|e| e.to_ascii_lowercase()).collect()
}

/// The Linux distribution: none here.
pub fn distro() -> String {
    String::new()
}

/// Where CUDA's toolkit may be, the likeliest first: 12.8, what Glimmer's engine is built with, then
/// the one the environment names, then the others in NVIDIA's folder.
pub fn cuda_places() -> Vec<PathBuf> {
    let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
    let all = var("ProgramFiles").map(|p| p.join(r"NVIDIA GPU Computing Toolkit\CUDA"));
    let mut out: Vec<PathBuf> = [var("CUDA_PATH_V12_8"), all.as_ref().map(|a| a.join("v12.8")), var("CUDA_HOME"), var("CUDA_PATH")].into_iter().flatten().collect();
    out.extend(all.and_then(|a| std::fs::read_dir(a).ok()).into_iter().flatten().flatten().map(|e| e.path()));
    out
}

/// The folder of a Visual Studio (or its Build Tools) from 2022 on with the C++ tools, as Microsoft's own
/// `vswhere` names it.
pub fn cxx() -> Option<PathBuf> {
    let at = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?).join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let args = ["-version", "17", "-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath", "-utf8"];
    let out = super::proc::command(at).args(args).stdin(std::process::Stdio::null()).output().ok()?;
    let dir = PathBuf::from(String::from_utf8_lossy(&out.stdout).lines().next()?.trim());
    dir.join(r"VC\Auxiliary\Build\vcvars64.bat").is_file().then_some(dir)
}

/// The first `name` in the folders of `PATH` (with the extensions of `PATHEXT` unless the name has
/// one), as `where` finds it.
pub fn which(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    let exts = if Path::new(name).extension().is_some() { vec![String::new()] } else { exe_extensions() };
    std::env::split_paths(&paths).flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}")))).find(|p| p.is_file())
}

/// CUDA 13's cuBLAS is installed system-wide: its DLL is on `PATH` (the CUDA installer puts its
/// `bin` there) or in `%CUDA_PATH%\bin`.
pub fn has_system_cublas13() -> bool {
    let dll = "cublasLt64_13.dll";
    which(dll).is_some() || std::env::var_os("CUDA_PATH").is_some_and(|c| Path::new(&c).join("bin").join(dll).is_file())
}

/// The Python of the virtual environment in `venv` (a `.venv` folder).
pub fn venv_python(venv: &Path) -> PathBuf {
    venv.join(r"Scripts\python.exe")
}

/// Points a missing standard handle at the console (`CONOUT$` / `CONIN$`). Handles the parent
/// redirected (`locallm status > file.txt`) are kept.
fn std_to_console(which: STD_HANDLE, device: &str, write: bool) {
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    // SAFETY: plain handle queries and a CreateFileW of a console device
    unsafe {
        let h = GetStdHandle(which);
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            return;
        }
        let name = super::win::wide(device);
        let access = if write { GENERIC_READ | GENERIC_WRITE } else { GENERIC_READ };
        let c = CreateFileW(name.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if c != INVALID_HANDLE_VALUE {
            // (kept open for the life of the process)
            SetStdHandle(which, c);
        }
    }
}

/// For a subcommand run from a terminal (`locallm status`): LocalLM is a windowed program,
/// which Windows starts without a console, so it prints to the terminal it was started from.
/// Started any other way, there is none, and it prints nowhere.
pub fn attach_console() {
    // SAFETY: no preconditions; fails harmlessly when the parent has no console
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0 {
        std_to_console(STD_OUTPUT_HANDLE, "CONOUT$", true);
        std_to_console(STD_ERROR_HANDLE, "CONOUT$", true);
        std_to_console(STD_INPUT_HANDLE, "CONIN$", false);
    }
}

/// For the terminal UI: a console window of its own. (Sharing the one it was started from would
/// fight the shell there for every key: Windows doesn't wait for a windowed program to end.)
pub fn open_console() {
    // SAFETY: no preconditions; AllocConsole sets the standard handles to the new console
    unsafe { AllocConsole() };
}

/// The DLLs `program` needs that can't be found. Not worked out on Windows (a missing DLL there
/// shows its own message box): always empty.
pub fn missing_libraries(_program: &Path) -> Vec<String> {
    Vec::new()
}
