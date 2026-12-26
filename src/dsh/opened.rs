//! Apps the agent opened on the user's desktop: a browser behind `xdg-open`, a file manager behind
//! `gio open`. They're the user's, though they carry dsh's marks, stay in the process group and
//! scope of the command that opened them, and may have been open for days: Stop all, quitting and
//! dsh's end leave them. The Running list still names each one, with its own Stop.
//!
//! GLib's launcher marks what it starts: `GIO_LAUNCHED_DESKTOP_FILE` (the app's desktop file) and
//! `GIO_LAUNCHED_DESKTOP_FILE_PID`. What the app starts inherits both, or hangs under it. dsh's own
//! environment never has them (it starts with a cleared one). A command can set them itself, and
//! nothing tells that apart, which is why such a process is listed and not hidden; but only an
//! *installed* desktop file counts, and one in the user's own folders only if it's older than dsh.
use crate::platform;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

const FILE_ENV: &str = "GIO_LAUNCHED_DESKTOP_FILE";
const PID_ENV: &str = "GIO_LAUNCHED_DESKTOP_FILE_PID";

/// Which processes belong to an app opened on the desktop. Make a new one for each look: what it
/// found is kept.
pub struct Apps {
    /// When the agent's dsh started, in ms since the epoch (0: not known).
    since_ms: u64,
    dirs: Vec<PathBuf>,
    home: PathBuf,
    seen: HashMap<i32, Option<i32>>,
}

impl Apps {
    pub fn new(since_ms: u64) -> Apps {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        Apps { since_ms, dirs: installed_dirs(&home, |k| std::env::var(k).ok()), home, seen: HashMap::new() }
    }

    /// The app `pid` belongs to (named by its first process's pid), or `None`.
    pub fn of(&mut self, pid: i32) -> Option<i32> {
        let me = std::process::id() as i32;
        let mut path = Vec::new();
        let mut at = pid;
        let found = loop {
            if at <= 1 || at == me || path.len() > 64 {
                break None;
            }
            if let Some(known) = self.seen.get(&at) {
                break *known;
            }
            path.push(at);
            if let Some(env) = platform::proc::env_values(at, &[FILE_ENV, PID_ENV])
                && let Some(file) = &env[0]
                && self.installed(Path::new(file))
            {
                break Some(env[1].as_deref().and_then(|p| p.parse().ok()).filter(|p| *p > 1).unwrap_or(at));
            }
            match platform::proc::facts_of(at) {
                Some(f) => at = f.ppid,
                None => break None,
            }
        };
        for p in path {
            self.seen.insert(p, found);
        }
        found
    }

    /// `file` is an installed app's: in one of the applications folders, and if that's the user's own
    /// (the agent can write there), there since before dsh started.
    fn installed(&self, file: &Path) -> bool {
        if file.extension().is_none_or(|e| e != "desktop") || file.components().any(|c| c == Component::ParentDir) {
            return false;
        }
        if !self.dirs.iter().any(|d| file.starts_with(d)) {
            return false;
        }
        let Ok(m) = std::fs::metadata(file) else { return false };
        if !m.is_file() {
            return false;
        }
        let theirs = !self.home.as_os_str().is_empty() && file.starts_with(&self.home);
        // (`touch -d` sets the first, not the second)
        let ms = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
        let changed_ms = ms(m.modified()).unwrap_or(u64::MAX).max(ms(m.created()).unwrap_or(0));
        !theirs || self.since_ms == 0 || changed_ms < self.since_ms
    }
}

/// The folders installed apps' desktop files are in.
fn installed_dirs(home: &Path, env: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    let mut data: Vec<PathBuf> = vec![set("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from), home.join(".local/share/flatpak/exports/share")];
    data.extend(set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()).split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    data.extend(["/usr/local/share", "/usr/share", "/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"].map(PathBuf::from));
    data.into_iter().filter(|d| d.is_absolute() && d.components().count() > 1).map(|d| d.join("applications")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (Desktop files are Linux's.)
    #[cfg_attr(windows, ignore)]
    #[test]
    fn only_installed_desktop_files_count() {
        let home = std::env::temp_dir().join(format!("lp-opened-{}", std::process::id()));
        let apps = home.join(".local/share/applications");
        let sys = home.join("sys/share/applications");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&sys).unwrap();
        for f in [apps.join("mine.desktop"), sys.join("a.desktop"), home.join("x.desktop"), sys.join("a.txt")] {
            std::fs::write(f, "[Desktop Entry]\n").unwrap();
        }
        let now = super::super::run::now_ms();
        let with = |since_ms: u64, home: &Path| Apps {
            since_ms,
            dirs: installed_dirs(home, |k| (k == "XDG_DATA_DIRS").then(|| home.join("sys/share").to_string_lossy().into_owned())),
            home: home.to_path_buf(),
            seen: HashMap::new(),
        };
        // there before dsh started
        let old = with(now + 60_000, &home);
        assert!(old.installed(&apps.join("mine.desktop")) && old.installed(&sys.join("a.desktop")));
        // written since: the agent may have
        let new = with(now - 60_000, &home);
        assert!(!new.installed(&apps.join("mine.desktop")));
        for bad in [home.join("x.desktop"), sys.join("a.txt"), sys.join("none.desktop"), sys.join("../../../x.desktop"), PathBuf::from("a.desktop")] {
            assert!(!old.installed(&bad), "{}", bad.display());
        }
        // a system folder's files aren't the agent's to write
        let elsewhere = Apps { home: home.join("nobody"), ..with(now - 60_000, &home) };
        assert!(elsewhere.installed(&sys.join("a.desktop")));
        let _ = std::fs::remove_dir_all(&home);
    }
}
