//! The Code screen terminal on Windows: a ConPTY through `alacritty_terminal`, the shell
//! (`%ComSpec%`, cmd.exe) in a job of its own that ends with the terminal or with LLM Panel, and
//! fonts picked from the ones Windows ships.

use super::proc;
use super::win::Handle;
use alacritty_terminal::event::WindowSize;
use alacritty_terminal::tty;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What clears the line typed at the prompt before the Run command is typed: nothing. cmd.exe
/// clears it with Esc, but through ConPTY an Esc before text reads as Alt plus that text.
pub const CLEAR_LINE: &[u8] = &[];

/// Lets go of what the PTY thread leaves when it ends, on a thread of its own: closing a ConPTY
/// can wait for its last output to be read, and the screen must not wait with it.
pub fn release<T: Send + 'static>(t: T) {
    if std::thread::Builder::new().name("terminal-release".into()).spawn(move || drop(t)).is_err() {
        // (no thread: the PTY is left open rather than the screen stopped)
    }
}

/// The shell process, and the job that holds it and everything started from it.
pub struct Child {
    pub pid: i32,
    job: Option<Handle>,
    /// The last busy check (a process snapshot): at most four a second.
    busy: Mutex<Option<(Instant, bool)>>,
}

/// The user's shell: `%ComSpec%` (cmd.exe).
pub fn user_shell() -> String {
    if let Some(s) = std::env::var_os("ComSpec").filter(|s| !s.is_empty()) {
        return s.to_string_lossy().into_owned();
    }
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join(r"System32\cmd.exe").to_string_lossy().into_owned()
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| PathBuf::from(r"C:\"))
}

/// Starts `program`, an interactive shell, in `dir` on a new ConPTY, with the app's environment
/// plus `TERM` and `COLORTERM`, and puts it in a job that ends with LLM Panel. `unset` is
/// Linux's: on Windows the panel's own marks (DeepSeek Harness's) never reach its environment.
pub fn spawn(program: &str, dir: &Path, size: WindowSize, _unset: &[String]) -> std::io::Result<(tty::Pty, Child)> {
    let env = HashMap::from([("TERM".to_string(), "xterm-256color".to_string()), ("COLORTERM".to_string(), "truecolor".to_string())]);
    let opts = tty::Options {
        shell: Some(tty::Shell::new(program.to_string(), vec![])),
        working_directory: Some(dir.to_path_buf()),
        drain_on_exit: true,
        env,
        escape_args: true,
    };
    let pty = tty::new(&opts, size, 0)?;
    let pid = pty.child_watcher().pid().map(|p| p.get()).unwrap_or(0);
    // (ConPTY starts the shell running: anything it starts in the first instant is found by
    // the tree walk in `end` instead)
    let job = proc::adopt(pid);
    Ok((pty, Child { pid: pid as i32, job, busy: Mutex::new(None) }))
}

/// "exit 0", or for a crash "exit 0xC0000005".
pub fn describe_exit(status: ExitStatus) -> String {
    match status.code() {
        Some(c) if (c as u32) >= 0xC000_0000 => format!("exit 0x{:08X}", c as u32),
        Some(c) => format!("exit {c}"),
        None => "ended".into(),
    }
}

/// Not needed here: the shell's job object ends its processes when LLM Panel goes.
pub struct Watch;

impl Watch {
    pub fn start(_sid: i32) -> Option<Watch> {
        None
    }

    pub fn done(self) {}
}

impl Child {
    /// A command runs: the shell has a live child (cmd.exe has none at its prompt).
    pub fn busy(&self) -> bool {
        let mut last = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, busy)) = *last
            && at.elapsed() < Duration::from_millis(250)
        {
            return busy;
        }
        let busy = !proc::descendants(self.pid).is_empty();
        *last = Some((Instant::now(), busy));
        busy
    }

    /// The command running in the foreground: Windows can't tell which, so `None`.
    pub fn foreground(&self) -> Option<String> {
        None
    }

    /// Ends everything started from the terminal: the job, then whatever left it, then the
    /// shell. (Windows has no hang-up to wait on: closing the ConPTY afterwards is it, so there
    /// is no grace period.)
    pub fn end(&self, _grace: Duration) {
        let tree = proc::descendants(self.pid);
        if let Some(job) = &self.job {
            proc::end_job(job);
        }
        proc::signal_all(&tree, super::Sig::Kill);
        proc::signal(self.pid, super::Sig::Kill);
    }
}

fn fonts_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        // fonts installed for this user only (Nerd Fonts usually are)
        dirs.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
    }
    let root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("windir")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    dirs.push(root.join("Fonts"));
    dirs
}

/// The user's locale's language tag, such as `ja-JP`.
fn locale() -> String {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: a buffer of the size given
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize - 1])
}

/// Font files to try for `c`, best first: monospaced ones for most text, the locale's own for
/// Chinese, Japanese and Korean, Nerd Fonts for private-use characters.
fn candidates(c: char) -> Vec<(PathBuf, u32)> {
    let dirs = fonts_dirs();
    let in_dirs = |name: &str| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file());
    let mut out: Vec<(PathBuf, u32)> = vec![];
    let cp = c as u32;
    if matches!(cp, 0xE000..=0xF8FF | 0xF0000..) {
        // a Nerd Font's Mono variant, if one is installed
        let mut nerd: Vec<PathBuf> = dirs
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flat_map(|rd| rd.flatten().map(|e| e.path()))
            .filter(|p| {
                let n = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                (n.contains("nerdfontmono") || n.contains("nfm-")) && (n.ends_with(".ttf") || n.ends_with(".otf"))
            })
            .collect();
        // Regular before Bold or Italic, JetBrains Mono's first
        nerd.sort_by_key(|p| {
            let n = p.to_string_lossy().to_ascii_lowercase();
            (!n.contains("regular"), !n.contains("jetbrains"), n)
        });
        out.extend(nerd.into_iter().map(|p| (p, 0)));
        return out;
    }
    let cjk = matches!(cp, 0x1100..=0x11FF | 0x2E80..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF);
    let mut names: Vec<&str> = vec![];
    if cjk {
        let lang = locale();
        let mine: &[&str] = match lang.as_str() {
            l if l.starts_with("ja") => &["msgothic.ttc", "YuGothM.ttc", "meiryo.ttc"],
            l if l.starts_with("ko") => &["malgun.ttf", "gulim.ttc"],
            "zh-TW" | "zh-HK" | "zh-MO" => &["msjh.ttc", "mingliu.ttc"],
            _ => &["msyh.ttc", "simsun.ttc"],
        };
        names.extend(mine);
        names.extend(["msyh.ttc", "msgothic.ttc", "YuGothM.ttc", "malgun.ttf", "msjh.ttc", "simsun.ttc", "mingliu.ttc", "gulim.ttc"]);
    }
    names.extend([
        "CascadiaMono.ttf",
        "consola.ttf",
        "lucon.ttf",
        "seguisym.ttf",
        "segoeui.ttf",
        "arial.ttf",
        "cambria.ttc",
        "Nirmala.ttc",
        "Nirmala.ttf",
        "leelawui.ttf",
        "ebrima.ttf",
        "gadugi.ttf",
        "mmrtext.ttf",
        "himalaya.ttf",
        "seguihis.ttf",
        "seguiemj.ttf",
    ]);
    let mut seen = std::collections::HashSet::new();
    for n in names {
        if seen.insert(n.to_ascii_lowercase())
            && let Some(p) = in_dirs(n)
        {
            out.push((p, 0));
        }
    }
    out
}

/// A font installed on the system with a glyph for `c`, from the fonts Windows ships (and a Nerd
/// Font for private-use characters, if one is installed). Returned as an egui font name, the file
/// mapped into memory (only the pages of glyphs in use cost RAM), and the face index.
pub fn system_font_for(c: char) -> Option<(String, &'static [u8], u32)> {
    use skrifa::MetadataProvider;
    for (path, index) in candidates(c) {
        let Some(file) = path.to_str() else { continue };
        let Some(bytes) = super::fs::map_readonly(file) else { continue };
        let Ok(font) = skrifa::FontRef::from_index(bytes, index) else { continue };
        if font.charmap().map(c).is_some() {
            return Some((format!("system:{file}#{index}"), bytes, index));
        }
    }
    None
}

/// Opens the user's shell in a console window of its own, in `dir` (on Windows 11 it opens in
/// the default terminal, Windows Terminal unless the user picked another). It stays open when
/// LLM Panel quits.
pub fn open_system_terminal(dir: &Path) -> Result<(), String> {
    let shell = user_shell();
    super::desktop::start_in_console(dir, "", Path::new(&shell), &[], &[]).map(drop).map_err(|e| format!("Couldn't open {shell}: {e}"))
}
