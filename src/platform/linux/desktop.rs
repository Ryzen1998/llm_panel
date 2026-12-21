//! The desktop on Linux: notify-send, terminal apps, fontconfig, the `.desktop` launcher.

use std::path::Path;
use std::process::{Child, Command, Stdio};

/// A notification that doesn't need an answer ("Reply ready"). Returns at once.
pub fn notify(title: &str, body: &str) {
    let title = title.to_string();
    let body = body.chars().take(180).collect::<String>();
    std::thread::spawn(move || {
        // `status()` waits, so the child is reaped on this thread
        let _ = Command::new("notify-send")
            .args(["-a", "LocalLM", &title, &body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

/// A message the user must see before LLM Panel exits ("LLM Panel didn't open").
pub fn alert(title: &str, body: &str) {
    let _ = Command::new("notify-send").args(["-a", "LocalLM", title, body]).spawn();
}

/// Runs a command-line program in whichever terminal app is installed (Konsole, Ptyxis, GNOME
/// Console/Terminal, kitty…, or the one `xdg-terminal-exec` picks), in `dir`, with `env` added
/// to the environment.
pub fn launch_in_terminal(dir: &str, title: &str, program: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<Child, String> {
    use std::os::unix::process::CommandExt;
    let mut cmd = terminal_command(dir, title, program, args, on_path)?;
    cmd.envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("Couldn't open terminal: {e}"))
}

/// `name` is on the `PATH` and executable.
fn on_path(name: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let Some(paths) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&paths).any(|d| d.join(name).metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// The command that runs `program` with `args` in the first terminal app that `has` says is
/// installed, in `dir`, titled `title` where the app takes a title; `Err` says that none is.
pub fn terminal_command(dir: &str, title: &str, program: &Path, args: &[&str], has: impl Fn(&str) -> bool) -> Result<Command, String> {
    let cmd = if has("konsole") {
        let mut c = Command::new("konsole");
        c.args(["--workdir", dir, "-p", &format!("tabtitle={title}"), "-e"]).arg(program).args(args);
        c
    } else if has("ptyxis") {
        // one Ptyxis serves every window and gives what it starts its own environment (seen with
        // Ptyxis 50): an instance of its own keeps ours (the API key); the folder is spelled out
        let mut c = Command::new("ptyxis");
        c.args(["--standalone", "--new-window", &format!("--working-directory={dir}"), "--"]).arg(program).args(args);
        c
    } else if has("kgx") {
        let mut c = Command::new("kgx");
        c.args(["--working-directory", dir, "--title", title, "-e"]).arg(program).args(args);
        c
    } else if has("gnome-terminal") {
        let mut c = Command::new("gnome-terminal");
        c.args(["--working-directory", dir, "--title", title, "--"]).arg(program).args(args);
        c
    } else if has("kitty") {
        let mut c = Command::new("kitty");
        c.args(["--directory", dir, "--title", title]).arg(program).args(args);
        c
    } else if has("alacritty") {
        let mut c = Command::new("alacritty");
        c.args(["--working-directory", dir, "--title", title, "-e"]).arg(program).args(args);
        c
    } else if has("ghostty") {
        let mut c = Command::new("ghostty");
        c.args([&format!("--working-directory={dir}"), "-e"]).arg(program).args(args);
        c
    } else if has("wezterm") {
        let mut c = Command::new("wezterm");
        c.args(["start", "--cwd", dir, "--"]).arg(program).args(args);
        c
    } else if has("foot") {
        let mut c = Command::new("foot");
        c.args([format!("--working-directory={dir}"), format!("--title={title}")]).arg(program).args(args);
        c
    } else if has("xdg-terminal-exec") {
        // the desktop's own choice of terminal, started in `dir` (its options vary by version)
        let mut c = Command::new("xdg-terminal-exec");
        c.current_dir(dir).arg(program).args(args);
        c
    } else if has("xterm") {
        let mut c = Command::new("xterm");
        c.current_dir(dir).args(["-T", title, "-e"]).arg(program).args(args);
        c
    } else {
        return Err(format!(
            "Couldn't open a terminal for {}: no terminal app was found. LocalLM looks for Konsole, Ptyxis, GNOME Console and \
             Terminal, kitty, Alacritty, Ghostty, WezTerm, foot, xdg-terminal-exec and xterm.",
            program.display()
        ));
    };
    Ok(cmd)
}

/// The desktop's colour emoji font, mapped (not read) into memory so only the pages of the emoji
/// actually shown cost RAM. It is ~10 MB, so it is used from the system instead of being bundled.
pub fn color_emoji_font() -> Option<&'static [u8]> {
    let asked = Command::new("fc-match")
        .args(["-f", "%{file}", "emoji"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|p| p.to_lowercase().contains("emoji"));
    let known = ["/usr/share/fonts/noto/NotoColorEmoji.ttf", "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf", "/usr/share/fonts/google-noto-color-emoji-fonts/NotoColorEmoji.ttf"];
    let path = asked.into_iter().chain(known.iter().map(|s| s.to_string())).find(|p| std::path::Path::new(p).is_file())?;
    super::fs::map_readonly(&path)
}

/// Puts LocalLM in the desktop's app list and on the user's `PATH`: a link `~/.local/bin/locallm`
/// and `locallm.desktop`. `exe` is the installed command, `icon` its icon. The egui app's link and
/// entry (`llm-panel`, `llm-panel.desktop`) go when they start a program in `exe`'s folder, so
/// the menu shows one app, not two.
pub fn install_launcher(home: &Path, exe: &Path, icon: &Path) {
    let local_bin = home.join(".local/bin");
    let apps_dir = home.join(".local/share/applications");
    let _ = std::fs::create_dir_all(&local_bin);
    let _ = std::fs::create_dir_all(&apps_dir);
    let link = local_bin.join("locallm");
    let _ = std::fs::remove_file(&link);
    let _ = std::os::unix::fs::symlink(exe, &link);
    if let Some(dir) = exe.parent() {
        let old_link = local_bin.join("llm-panel");
        if std::fs::read_link(&old_link).is_ok_and(|t| t.parent() == Some(dir)) {
            let _ = std::fs::remove_file(&old_link);
        }
        let old_entry = apps_dir.join("llm-panel.desktop");
        let old_exec = format!("Exec={}", dir.join("llm-panel").display());
        if std::fs::read_to_string(&old_entry).is_ok_and(|t| t.lines().any(|l| l.trim_end() == old_exec)) {
            let _ = std::fs::remove_file(&old_entry);
        }
    }
    let _ = std::fs::write(apps_dir.join("locallm.desktop"), desktop_entry(exe, icon));
    let _ = Command::new("update-desktop-database").arg(&apps_dir).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

/// LocalLM's `.desktop` entry: its name, the command by its absolute path, the icon, and the
/// window's X11 class (on Wayland the window's app id is the entry's name, `locallm`).
fn desktop_entry(exe: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=LocalLM\nGenericName=Local AI Chat\nComment=Chat with your local model, code with it, and run its server\nExec={}\nIcon={}\nTerminal=false\nCategories=Development;\nStartupWMClass=locallm\n",
        exec_word(exe),
        icon.display()
    )
}

/// A path as one word of an `Exec=` line: quoted (with `"`, `` ` ``, `$` and `\\` escaped) when it
/// holds a space or another reserved character; then every `\\` doubled, as a desktop entry's
/// strings are unescaped before the line is split into words.
fn exec_word(p: &Path) -> String {
    let s = p.to_string_lossy();
    if !s.chars().any(|c| " \t\n\"'\\><~|&;$*?#()`".contains(c)) {
        return s.into_owned();
    }
    let mut o = String::from("\"");
    for c in s.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            o.push('\\');
        }
        o.push(c);
    }
    o.push('"');
    o.replace('\\', "\\\\")
}

/// Quote the executable of an `ExecStart=` line for systemd: double quotes with C-style escapes,
/// and `%` doubled so it isn't taken as a specifier. (`$` needs nothing: systemd doesn't expand
/// variables in the executable path.)
fn systemd_quote(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '%' => o.push_str("%%"),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Starts `exe daemon` at every login: a systemd user unit. `locked_exit` is the exit status that
/// means "another instance holds the lock", which must not be restarted. Returns what to tell the
/// user.
pub fn install_autostart(exe: &Path, locked_exit: i32) -> Result<Vec<String>, String> {
    let home = std::path::PathBuf::from(std::env::var("HOME").map_err(|_| "HOME is not set")?);
    let dir = home.join(".config/systemd/user");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = exe.to_str().ok_or_else(|| format!("the binary's path isn't valid UTF-8: {}", exe.display()))?;
    if exe.contains('\n') {
        return Err("the binary's path contains a newline".into());
    }
    // KillMode=process: the model server lives in this unit's cgroup, and `locallm stop
    // --keep-model` must leave it running; otherwise the daemon stops the model itself on SIGTERM.
    let unit = format!(
        "[Unit]\nDescription=LocalLM daemon (headless local AI chat)\n\n[Service]\nExecStart={} daemon\nRestart=on-failure\n\
         # {locked_exit}: the desktop app (or another daemon) holds the lock — restarting won't help\n\
         RestartPreventExitStatus={locked_exit}\nKillMode=process\n\n[Install]\nWantedBy=default.target\n",
        systemd_quote(exe)
    );
    let path = dir.join("locallm.service");
    std::fs::write(&path, unit).map_err(|e| e.to_string())?;
    let _ = Command::new("systemctl").args(["--user", "daemon-reload"]).status();
    Ok(vec![
        format!("wrote {} (runs {exe})", path.display()),
        "start it now and at every login:   systemctl --user enable --now locallm".into(),
        "keep it running while logged out:  loginctl enable-linger".into(),
    ])
}

/// Lets the running instance bring its window to the front. (Nothing to allow on Linux.)
pub fn allow_raise() {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The launcher: `locallm` on the PATH and in the menu (a path with a space quoted), and
    /// LLM Panel's own link and entry gone when they started the program beside it; anyone
    /// else's stay.
    #[test]
    fn the_launcher_replaces_llm_panels() {
        let d = std::env::temp_dir().join(format!("lp-launcher-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let home = d.join("my home");
        let bin = home.join("local-llm/bin");
        let apps = home.join(".local/share/applications");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(home.join(".local/bin")).unwrap();
        std::os::unix::fs::symlink(bin.join("llm-panel"), home.join(".local/bin/llm-panel")).unwrap();
        std::fs::write(apps.join("llm-panel.desktop"), format!("[Desktop Entry]\nName=LLM Panel\nExec={}\n", bin.join("llm-panel").display())).unwrap();
        install_launcher(&home, &bin.join("locallm"), &home.join("local-llm/llm-panel.svg"));
        assert_eq!(std::fs::read_link(home.join(".local/bin/locallm")).unwrap(), bin.join("locallm"));
        assert!(!home.join(".local/bin/llm-panel").exists() && !apps.join("llm-panel.desktop").exists());
        let entry = std::fs::read_to_string(apps.join("locallm.desktop")).unwrap();
        assert!(entry.contains("\nName=LocalLM\n") && entry.contains("\nStartupWMClass=locallm\n"), "{entry}");
        assert!(entry.contains(&format!("\nExec=\"{}\"\n", bin.join("locallm").display())), "{entry}");
        // another program's entry of that name is the user's: it stays
        std::fs::write(apps.join("llm-panel.desktop"), "[Desktop Entry]\nExec=/opt/other/llm-panel\n").unwrap();
        install_launcher(&home, &bin.join("locallm"), &home.join("local-llm/llm-panel.svg"));
        assert!(apps.join("llm-panel.desktop").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn exec_words_are_quoted_as_the_spec_says() {
        assert_eq!(exec_word(Path::new("/home/me/local-llm/bin/locallm")), "/home/me/local-llm/bin/locallm");
        assert_eq!(exec_word(Path::new("/home/a b/locallm")), "\"/home/a b/locallm\"");
        // in the file: \\" (read as \", then as ")
        assert_eq!(exec_word(Path::new("/x/a\"b")), "\"/x/a\\\\\"b\"");
    }
}
