//! The desktop on Windows: message boxes, console windows for tools, the colour emoji font, the
//! Start-menu shortcut and the Run entry that starts the daemon at login.

use super::win::wide;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::Shell::{NIF_ICON, NIF_INFO, NIF_TIP, NIIF_NOSOUND, NIIF_RESPECT_QUIET_TIME, NIIF_USER, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, HWND_MESSAGE, IDI_APPLICATION, LoadIconW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MSG, MessageBoxW, PM_REMOVE, PeekMessageW,
};

/// A notification that doesn't need an answer ("Reply ready"), shown as one of an icon in the
/// notification area that is there for as long: a toast of its own would need an installed identity.
pub fn notify(title: &str, body: &str) {
    let (title, body) = (title.to_string(), body.to_string());
    std::thread::spawn(move || note(&title, &body, Duration::from_secs(12)));
}

/// Shows the notification for `stay`; whether Windows took it.
fn note(title: &str, body: &str, stay: Duration) -> bool {
    /// As much of `s` as fits, with "…" for the rest.
    fn put(s: &str, into: &mut [u16]) {
        let room = into.len() - 1;
        let mut all: Vec<u16> = s.encode_utf16().collect();
        if all.len() > room {
            all.truncate(room - 1);
            // (not half a character)
            if all.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
                all.pop();
            }
            all.push('…' as u16);
        }
        into[..all.len()].copy_from_slice(&all);
    }
    // SAFETY: a hidden window of a class Windows has, made, used and destroyed on this thread; the
    // structure is zeroed, sized, and outlives each call
    unsafe {
        let class = wide("STATIC");
        let window = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null_mut());
        if window.is_null() {
            return false;
        }
        let mut n: NOTIFYICONDATAW = std::mem::zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = window;
        n.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
        // (the program's own icon, the first it has; else Windows' plain one)
        let own = LoadIconW(GetModuleHandleW(null()), 1 as _);
        n.hIcon = if own.is_null() { LoadIconW(null_mut(), IDI_APPLICATION) } else { own };
        n.dwInfoFlags = NIIF_USER | NIIF_NOSOUND | NIIF_RESPECT_QUIET_TIME;
        put("LocalLM", &mut n.szTip);
        put(title, &mut n.szInfoTitle);
        put(body, &mut n.szInfo);
        let shown = Shell_NotifyIconW(NIM_ADD, &n) != 0;
        let end = std::time::Instant::now() + stay;
        while shown && std::time::Instant::now() < end {
            let mut m: MSG = std::mem::zeroed();
            while PeekMessageW(&mut m, window, 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if shown {
            Shell_NotifyIconW(NIM_DELETE, &n);
        }
        DestroyWindow(window);
        shown
    }
}

/// A message the user must see before LocalLM exits ("LocalLM didn't open"). Waits until it's
/// dismissed.
pub fn alert(title: &str, body: &str) {
    let (t, b) = (wide(title), wide(body));
    // SAFETY: two NUL-terminated strings, no owner window
    unsafe { MessageBoxW(std::ptr::null_mut(), b.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
}

/// Starts `program` with `args` in a console window of its own, in `dir`, through cmd's `start`
/// (Rust's `Command` would give it this process's standard handles, which a windowed program
/// doesn't have, instead of the new console's). The values reach cmd through variables, so no
/// character in a path can be read as cmd syntax; an argument holding `"` is refused.
pub(super) fn start_in_console(dir: &Path, title: &str, program: &Path, args: &[&str], env: &[(&str, &str)]) -> std::io::Result<Child> {
    let mut line = String::from(r#""start "%LLM_PANEL_TITLE%" /d "%LLM_PANEL_DIR%" "%LLM_PANEL_PROGRAM%""#);
    let mut cmd = Command::new(super::proc::cmd_exe());
    for (i, a) in args.iter().enumerate() {
        if a.contains('"') {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("an argument holds a quote: {a}")));
        }
        if a.is_empty() {
            line.push_str(r#" """#);
            continue;
        }
        let var = format!("LLM_PANEL_ARG{i}");
        line.push_str(&format!(r#" "%{var}%""#));
        // (a backslash before the closing quote would escape it for the program's parser)
        let trailing = a.len() - a.trim_end_matches('\\').len();
        cmd.env(&var, format!("{a}{}", "\\".repeat(trailing)));
    }
    line.push('"');
    cmd.args(["/d", "/s", "/c"])
        .raw_arg(&line)
        .env("LLM_PANEL_TITLE", if title.is_empty() { " " } else { title })
        .env("LLM_PANEL_DIR", dir)
        .env("LLM_PANEL_PROGRAM", program)
        .envs(env.iter().copied())
        .current_dir(dir)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
}

/// Runs a command-line program in a console window of its own (on Windows 11, in the default
/// terminal, Windows Terminal unless the user picked another), in `dir`, with `env` added to the
/// environment. (The child returned is cmd's `start`, which ends at once, as some Linux
/// terminals' launchers do.)
pub fn launch_in_terminal(dir: &str, title: &str, program: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<Child, String> {
    start_in_console(Path::new(dir), title, program, args, env).map_err(|e| format!("Couldn't open terminal: {e}"))
}

/// LocalLM's AppUserModelID: its window's and its shortcut's, so the taskbar shows them as one.
pub const APP_ID: &str = "LocalLM";

/// Puts LocalLM in the Start menu: a shortcut to the window's program beside `exe` (the command would
/// open a console with it), with an icon file written next to it. (`home` and the Linux icon aren't
/// needed.)
pub fn install_launcher(_home: &Path, exe: &Path, _icon: &Path) {
    let Some(dir) = exe.parent() else { return };
    let ico = dir.join("locallm.ico");
    let _ = std::fs::write(&ico, include_bytes!("../../../assets/icon.ico"));
    let Some(programs) = super::launcher::known_folders().0 else { return };
    let _ = std::fs::create_dir_all(&programs);
    let _ = super::launcher::shortcut(&programs.join("LocalLM.lnk"), &dir.join("locallm-app.exe"), "", dir, &ico, "Chat with a local model", APP_ID);
}

/// Starts `exe daemon` at every login: a value in the user's `Run` key (no administrator needed).
/// Returns what to tell the user. (`locked_exit` is for systemd's restart rule; Windows doesn't
/// restart it.)
pub fn install_autostart(exe: &Path, _locked_exit: i32) -> Result<Vec<String>, String> {
    // (the window's program: a windowed one, so no console stays open with it)
    let app = exe.with_file_name("locallm-app.exe");
    let exe = if app.is_file() { app } else { exe.to_path_buf() };
    let exe = exe.to_str().ok_or_else(|| format!("the binary's path isn't valid text: {}", exe.display()))?;
    let command = format!("\"{exe}\" daemon");
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let name = wide("LocalLM daemon");
    let data = wide(&command);
    // SAFETY: NUL-terminated strings; the data's size in bytes includes the NUL
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
    if r != 0 {
        return Err(format!("couldn't write the Run entry: {}", std::io::Error::from_raw_os_error(r as i32)));
    }
    Ok(vec![
        format!("added \"LocalLM daemon\" to HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run (runs {command})"),
        "it starts at your next login; to start it now:   locallm daemon".into(),
        "to undo: Task Manager → Startup apps, or delete that value with regedit".into(),
    ])
}

/// Takes away what [`install_autostart`] and [`install_launcher`] made, for LocalLM's uninstaller.
pub fn remove_entries() {
    use windows_sys::Win32::System::Registry::RegDeleteKeyValueW;
    let (key, name) = (wide(r"Software\Microsoft\Windows\CurrentVersion\Run"), wide("LocalLM daemon"));
    // SAFETY: NUL-terminated strings
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
    if let Some(programs) = super::launcher::known_folders().0 {
        let _ = std::fs::remove_file(programs.join("LocalLM.lnk"));
    }
}

/// Lets the running instance bring its window to the front when this, the program the user just
/// started, asks it to (Windows lets only the foreground program do that, until the next input).
pub fn allow_raise() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: no preconditions
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Long words are cut to what Windows takes, and it takes the notification.
    #[test]
    fn a_notification_is_shown() {
        let long = "Zoë’s reply 🙂 ".repeat(60);
        for (title, body) in [("Reply ready — Zoë", "Here it is."), (long.as_str(), long.as_str())] {
            let shown = note(title, body, Duration::from_millis(300));
            // (a service's session has no taskbar: there nobody can take it)
            // SAFETY: looks a window up by its class
            let taskbar = unsafe { !windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()).is_null() };
            println!("shown: {shown}, a taskbar: {taskbar}");
            assert!(shown || !taskbar);
        }
    }
}
