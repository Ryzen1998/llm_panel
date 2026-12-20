//! The desktop on Windows: message boxes, console windows for tools, the colour emoji font, the
//! Start-menu shortcut and the Run entry that starts the daemon at login.

use super::win::wide;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};

/// A notification that doesn't need an answer ("Reply ready"). Not shown on Windows: a toast needs
/// an installed app identity, and the window already flashes on the taskbar when it wants
/// attention.
pub fn notify(_title: &str, _body: &str) {}

/// A message the user must see before LLM Panel exits ("LLM Panel didn't open"). Waits until it's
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
/// terminal, Windows Terminal unless the user picked another), in `dir`, with one extra
/// environment variable. (The child returned is cmd's `start`, which ends at once, as some Linux
/// terminals' launchers do.)
pub fn launch_in_terminal(dir: &str, title: &str, program: &Path, args: &[&str], env_key: &str, env_val: &str) -> Result<Child, String> {
    start_in_console(Path::new(dir), title, program, args, &[(env_key, env_val)]).map_err(|e| format!("Couldn't open terminal: {e}"))
}

fn fonts_dir() -> PathBuf {
    let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("Fonts")
}

/// Windows' colour emoji font, Segoe UI Emoji (COLR), mapped (not read) into memory so only the
/// pages of the emoji shown cost RAM.
pub fn color_emoji_font() -> Option<&'static [u8]> {
    let path = fonts_dir().join("seguiemj.ttf");
    super::fs::map_readonly(path.to_str()?)
}

/// `assets/icon.png` as an icon file (an .ico holding one PNG image, which Windows Vista and
/// later read).
fn ico_bytes() -> Vec<u8> {
    let png: &[u8] = include_bytes!("../../../assets/icon.png");
    // width and height from the PNG header (0 in an .ico entry means 256 or more)
    let dim = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
    let size = |d: u32| if d >= 256 { 0u8 } else { d as u8 };
    let mut ico = vec![0, 0, 1, 0, 1, 0];
    ico.extend_from_slice(&[size(dim(16)), size(dim(20)), 0, 0]);
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&32u16.to_le_bytes());
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(png);
    ico
}

/// `s` inside single quotes for PowerShell (a quote inside is doubled).
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Puts LLM Panel in the Start menu: a shortcut to `exe`, with an icon file written next to it.
/// (`home` and the Linux icon aren't needed.)
pub fn install_launcher(_home: &Path, exe: &Path, _icon: &Path) {
    let Some(dir) = exe.parent() else { return };
    let ico = dir.join("llm-panel.ico");
    let _ = std::fs::write(&ico, ico_bytes());
    let Some(appdata) = std::env::var_os("APPDATA") else { return };
    let programs = PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs");
    let _ = std::fs::create_dir_all(&programs);
    let lnk = programs.join("LLM Panel.lnk");
    // WScript.Shell makes .lnk files; PowerShell is on every Windows 10 and 11
    let script = format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut({}); $s.TargetPath = {}; $s.WorkingDirectory = {}; $s.IconLocation = {}; $s.Description = 'Chat with a local model'; $s.Save()",
        ps_quote(&lnk.to_string_lossy()),
        ps_quote(&exe.to_string_lossy()),
        ps_quote(&dir.to_string_lossy()),
        ps_quote(&ico.to_string_lossy())
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Starts `exe daemon` at every login: a value in the user's `Run` key (no administrator needed).
/// Returns what to tell the user. (`locked_exit` is for systemd's restart rule; Windows doesn't
/// restart it.)
pub fn install_autostart(exe: &Path, _locked_exit: i32) -> Result<Vec<String>, String> {
    let exe = exe.to_str().ok_or_else(|| format!("the binary's path isn't valid text: {}", exe.display()))?;
    let command = format!("\"{exe}\" daemon");
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let name = wide("LLM Panel daemon");
    let data = wide(&command);
    // SAFETY: NUL-terminated strings; the data's size in bytes includes the NUL
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
    if r != 0 {
        return Err(format!("couldn't write the Run entry: {}", std::io::Error::from_raw_os_error(r as i32)));
    }
    Ok(vec![
        format!("added \"LLM Panel daemon\" to HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run (runs {command})"),
        "it starts at your next login; to start it now:   llm-panel daemon".into(),
        "to undo: Task Manager → Startup apps, or delete that value with regedit".into(),
    ])
}

/// Lets the running instance bring its window to the front when this, the program the user just
/// started, asks it to (Windows lets only the foreground program do that, until the next input).
pub fn allow_raise() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    // SAFETY: no preconditions
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// No activation tokens here: `allow_raise` lets the next window come to the front instead.
pub const ACTIVATION_TOKENS: bool = false;

/// Activation tokens are a Wayland thing (see the Linux body); never made here.
pub struct Activator;

impl Activator {
    /// # Safety
    /// None needed here: it makes nothing.
    pub unsafe fn new(_display: *mut std::ffi::c_void, _surface: *mut std::ffi::c_void) -> Option<Self> {
        None
    }
    pub fn pump(&mut self) {}
    pub fn request(&mut self) -> bool {
        false
    }
    pub fn take(&mut self) -> Option<String> {
        None
    }
}

/// What to tell the user when the artifact viewer can't start because the web engine it needs
/// (Microsoft Edge WebView2) isn't installed.
pub fn webview_missing() -> String {
    "Artifacts open in LLM Panel's viewer, which needs the Microsoft Edge WebView2 Runtime, and it isn't installed. \
     It comes with Windows 11 and current Windows 10. Install the \"Evergreen\" WebView2 Runtime from Microsoft's \
     website, then click Open again."
        .into()
}
