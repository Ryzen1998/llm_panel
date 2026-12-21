//! The Code screen terminal on Linux: a PTY through `alacritty_terminal`, the shell in a session
//! of its own, ended with SIGHUP then SIGKILL; fonts found with fontconfig. (Moved here unchanged
//! from `terminal.rs`'s `mod os`.)

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::tty;
use std::collections::{HashMap, HashSet};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// What clears the line typed at the prompt before the Run command is typed: Ctrl+U.
pub const CLEAR_LINE: &[u8] = &[0x15];

/// Lets go of what the PTY thread leaves when it ends (the PTY itself, which reaps the shell).
pub fn release<T: Send + 'static>(t: T) {
    drop(t)
}

/// The shell process, and its PTY (for the busy check).
pub struct Child {
    pub pid: i32,
    master: OwnedFd,
}

/// The user's shell: `$SHELL`, else the passwd entry, else `/bin/sh`.
pub fn user_shell() -> String {
    if let Some(s) = std::env::var_os("SHELL").filter(|s| !s.is_empty()) {
        return s.to_string_lossy().into_owned();
    }
    let mut buf = vec![0 as libc::c_char; 4096];
    // SAFETY: a zeroed passwd is a valid out-parameter; getpwuid_r fills it and `buf`
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut res: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: every pointer is valid for the call, `buf.len()` is its real size
    let rc = unsafe { libc::getpwuid_r(libc::getuid(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut res) };
    if rc == 0 && !res.is_null() && !pw.pw_shell.is_null() {
        // SAFETY: pw_shell points into `buf`, NUL-terminated
        let s = unsafe { std::ffi::CStr::from_ptr(pw.pw_shell) }.to_string_lossy().into_owned();
        if !s.is_empty() {
            return s;
        }
    }
    "/bin/sh".into()
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| PathBuf::from("/"))
}

/// Starts `program`, an interactive shell, in `dir` on a new PTY: in a session of its own
/// with the PTY as its controlling terminal, and with the app's environment plus `TERM` and
/// `COLORTERM`, less the variables named in `unset` (through `env -u`, which then becomes the
/// shell: same process, so `busy` still knows it).
pub fn spawn(program: &str, dir: &Path, size: WindowSize, unset: &[String]) -> std::io::Result<(tty::Pty, Child)> {
    let env = HashMap::from([("TERM".to_string(), "xterm-256color".to_string()), ("COLORTERM".to_string(), "truecolor".to_string())]);
    let env_tool = Path::new("/usr/bin/env");
    let shell = if unset.is_empty() || !env_tool.is_file() {
        tty::Shell::new(program.to_string(), vec![])
    } else {
        let mut args: Vec<String> = unset.iter().flat_map(|n| ["-u".to_string(), n.clone()]).collect();
        args.push(program.to_string());
        tty::Shell::new(env_tool.to_string_lossy().into_owned(), args)
    };
    #[allow(clippy::needless_update)] // Windows has one more field
    let opts = tty::Options {
        shell: Some(shell),
        working_directory: Some(dir.to_path_buf()),
        drain_on_exit: true,
        env,
        ..Default::default()
    };
    let pty = tty::new(&opts, size, 0)?;
    let pid = pty.child().id() as i32;
    let master = OwnedFd::from(pty.file().try_clone()?);
    Ok((pty, Child { pid, master }))
}

/// "exit 0", "signal 9".
pub fn describe_exit(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(c), _) => format!("exit {c}"),
        (None, Some(s)) => format!("signal {s}"),
        _ => "ended".into(),
    }
}

impl Child {
    /// A command runs in the foreground: the PTY's foreground process group isn't the shell's.
    pub fn busy(&self) -> bool {
        // SAFETY: tcgetpgrp only reads the terminal's foreground group
        let fg = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        fg > 0 && fg != self.pid
    }

    /// The command running in the foreground, as its command line ("npm run dev"), while one
    /// runs.
    pub fn foreground(&self) -> Option<String> {
        // SAFETY: tcgetpgrp only reads the terminal's foreground group
        let fg = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        if fg <= 0 || fg == self.pid {
            return None;
        }
        let raw = std::fs::read(format!("/proc/{fg}/cmdline")).ok()?;
        let line = raw.split(|b| *b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect::<Vec<_>>().join(" ");
        (!line.is_empty()).then_some(line)
    }

    /// Ends the shell's session: SIGHUP, and SIGCONT for stopped jobs, to every process group
    /// in it; after `grace`, SIGKILL to what is still there (the shell always), except
    /// processes that ignore SIGHUP on purpose (`nohup`). Processes that left the session
    /// (`setsid`) aren't touched.
    pub fn end(&self, grace: Duration) {
        let groups: HashSet<i32> = members(self.pid).iter().map(|m| m.pgrp).collect();
        for g in groups {
            // SAFETY: signals to the process groups of this shell's session
            unsafe {
                libc::kill(-g, libc::SIGHUP);
                libc::kill(-g, libc::SIGCONT);
            }
        }
        let deadline = Instant::now() + grace;
        // past the grace period, killing goes on (for children forked meanwhile) for at most
        // another second
        let give_up = deadline + Duration::from_secs(1);
        loop {
            let left: Vec<Member> = members(self.pid).into_iter().filter(|m| m.pid == self.pid || !m.ignores_hup).collect();
            let now = Instant::now();
            if left.is_empty() || now >= give_up {
                return;
            }
            if now >= deadline {
                for m in &left {
                    // SAFETY: a process of this shell's session
                    unsafe { libc::kill(m.pid, libc::SIGKILL) };
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Ends the session of shell `$1` when its standard input closes without a line, as
/// [`Child::end`] does: SIGHUP and SIGCONT to its process groups, and after 2 s SIGKILL to what is
/// left, less what ignores SIGHUP (the lowest bit of `SigIgn`).
const WATCH: &str = r#"
read -r said && exit
sid=$1
each() {
    for p in /proc/[0-9]*; do
        IFS= read -r l < "$p/stat" || continue
        set -- ${l##*) }
        case $1$4 in [!ZX]"$sid") ;; *) continue ;; esac
        if [ "$how" = hup ]; then
            kill -s HUP -- "-$3"; kill -s CONT -- "-$3"
            continue
        fi
        while read -r k v; do
            [ "$k" = SigIgn: ] && break
        done < "$p/status"
        case ${p#/proc/}:$v in "$sid":*) ;; *[13579bdf]) continue ;; esac
        left=1
        [ "$how" = kill ] && kill -s KILL "${p#/proc/}"
    done
}
how=hup; each
how=look
for i in 1 2 3 4 5 6 7 8 9 10; do
    left=0; each
    [ $left = 0 ] && exit
    sleep 0.2
done
how=kill
for i in 1 2 3; do each; sleep 0.1; done
"#;

/// A small shell script that outlives a crash of this program and then ends the terminal's
/// session. The kernel's hang-up alone would leave a program that handles SIGHUP (a server that
/// reloads on it) running.
pub struct Watch {
    child: std::process::Child,
}

impl Watch {
    pub fn start(sid: i32) -> Option<Watch> {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", WATCH, "terminal-watch", &sid.to_string()]).env_clear().env("PATH", "/usr/bin:/bin").current_dir("/");
        // a process group of its own: Ctrl+C where the app was started doesn't reach it
        c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        c.spawn().ok().map(|child| Watch { child })
    }

    /// The session has been ended: nothing left to watch.
    pub fn done(mut self) {
        use std::io::Write;
        if let Some(mut pipe) = self.child.stdin.take() {
            let _ = pipe.write_all(b"done\n");
        }
        let _ = self.child.wait();
    }
}

pub struct Member {
    pub pid: i32,
    pgrp: i32,
    ignores_hup: bool,
}

/// The live processes of session `sid` (zombies left out).
pub fn members(sid: i32) -> Vec<Member> {
    let mut out = vec![];
    let Ok(dir) = std::fs::read_dir("/proc") else { return out };
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) else { continue };
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        // the command name may hold spaces and ')': the fields after the last ')' are
        // state, ppid, pgrp, session…
        let Some(rest) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
        let f: Vec<&str> = rest.split_whitespace().collect();
        if f.len() < 4 || f[3].parse::<i32>().ok() != Some(sid) || matches!(f[0], "Z" | "X") {
            continue;
        }
        out.push(Member { pid, pgrp: f[2].parse().unwrap_or(pid), ignores_hup: ignores_hup(pid) });
    }
    out
}

/// The process ignores SIGHUP (`SigIgn` in its status), as `nohup` makes it.
fn ignores_hup(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/status"))
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("SigIgn:")).and_then(|v| u64::from_str_radix(v.trim(), 16).ok()))
        .is_some_and(|mask| mask & (1 << (libc::SIGHUP - 1)) != 0)
}

/// A font installed on the system with a glyph for `c`, found with fontconfig: preferably
/// upright, regular, monospaced and JetBrains Mono's (for private-use characters a Nerd Font's
/// Mono variant), in the locale's CJK variant. Returned as an egui font name, the file mapped
/// into memory (only the pages of glyphs in use cost RAM), and the face index.
pub fn system_font_for(c: char) -> Option<(String, &'static [u8], u32)> {
    let out = Command::new("fc-list")
        .arg("-f")
        .arg("%{file}\t%{index}\t%{spacing}\t%{weight}\t%{slant}\t%{family[0]}\n")
        .arg(format!(":charset={:x}", c as u32))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let private = matches!(c as u32, 0xE000..=0xF8FF | 0xF0000..);
    let lang = std::env::var("LC_ALL").or_else(|_| std::env::var("LC_CTYPE")).or_else(|_| std::env::var("LANG")).unwrap_or_default();
    let cjk = match lang.get(..5).unwrap_or(&lang) {
        l if l.starts_with("ja") => "JP",
        l if l.starts_with("ko") => "KR",
        "zh_TW" => "TC",
        "zh_HK" => "HK",
        l if l.starts_with("zh") => "SC",
        _ => "",
    };
    let mut best: Option<(i32, String, u32)> = None;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let [file, index, spacing, weight, slant, family] = f[..] else { continue };
        let Ok(index) = index.parse::<u32>() else { continue };
        let lower = file.to_ascii_lowercase();
        // outline fonts only (egui can't draw bitmap ones), and no variable-font instances
        if index >= 0x10000 || ![".ttf", ".otf", ".ttc", ".otc"].iter().any(|e| lower.ends_with(e)) {
            continue;
        }
        let mut score = 0;
        if slant != "0" {
            score -= 20;
        }
        score += match weight.parse::<i32>() {
            Ok(75..=80) => 6,
            Ok(50..=100) => 3,
            _ => 0,
        };
        if spacing == "100" {
            score += 8;
        }
        if private && (family.contains("Nerd Font Mono") || family.contains("NFM")) {
            score += 4;
        }
        if family.contains("JetBrains") {
            score += 2;
        }
        if !cjk.is_empty() && family.contains(cjk) {
            score += 1;
        }
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, file.to_string(), index));
        }
    }
    let (_, file, index) = best?;
    Some((format!("system:{file}#{index}"), super::fs::map_readonly(&file)?, index))
}

/// Opens the first terminal app found, in `dir`, in a session of its own: it stays open when
/// LLM Panel quits. The list is app.rs's, plus Ptyxis (GNOME's terminal since GNOME 47), foot
/// and `xdg-terminal-exec` (the user's chosen terminal, which starts in the inherited folder).
pub fn open_system_terminal(dir: &Path) -> Result<(), String> {
    let d = dir.to_string_lossy().into_owned();
    let apps: [(&str, Vec<String>); 11] = [
        ("konsole", vec!["--workdir".into(), d.clone()]),
        // one Ptyxis serves every window: it needs the folder spelled out
        ("ptyxis", vec!["--new-window".into(), format!("--working-directory={d}")]),
        ("kgx", vec!["--working-directory".into(), d.clone()]),
        ("gnome-terminal", vec![format!("--working-directory={d}")]),
        ("kitty", vec!["--directory".into(), d.clone()]),
        ("alacritty", vec!["--working-directory".into(), d.clone()]),
        ("ghostty", vec![format!("--working-directory={d}")]),
        ("wezterm", vec!["start".into(), "--cwd".into(), d.clone()]),
        ("foot", vec![format!("--working-directory={d}")]),
        ("xdg-terminal-exec", vec![]),
        ("xterm", vec![]),
    ];
    for (app, args) in apps {
        let Some(path) = which(app) else { continue };
        let mut cmd = Command::new(path);
        cmd.args(args).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: setsid is async-signal-safe and touches no memory of the parent
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        return match cmd.spawn() {
            Ok(mut child) => {
                // waited for on a thread of its own, so it never lingers as a zombie
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                Ok(())
            }
            Err(e) => Err(format!("Couldn't open {app}: {e}")),
        };
    }
    Err("No terminal app was found. LLM Panel looks for Konsole, Ptyxis, GNOME Console and Terminal, kitty, Alacritty, Ghostty, WezTerm, foot, xdg-terminal-exec and xterm.".into())
}

/// `name` on the PATH, if it's there and executable.
fn which(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|d| d.join(name)).find(|p| p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}
