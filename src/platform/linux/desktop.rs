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
            .args(["-a", "LLM Panel", &title, &body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

/// A message the user must see before LLM Panel exits ("LLM Panel didn't open").
pub fn alert(title: &str, body: &str) {
    let _ = Command::new("notify-send").args(["-a", "LLM Panel", title, body]).spawn();
}

/// Runs a command-line program in whichever terminal app is installed (Konsole, Ptyxis, GNOME
/// Console/Terminal, kitty…, or the one `xdg-terminal-exec` picks), in `dir`, with one extra
/// environment variable.
pub fn launch_in_terminal(dir: &str, title: &str, program: &Path, args: &[&str], env_key: &str, env_val: &str) -> Result<Child, String> {
    use std::os::unix::process::CommandExt;
    let mut cmd = terminal_command(dir, title, program, args, on_path)?;
    cmd.env(env_key, env_val)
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
            "Couldn't open a terminal for {}: no terminal app was found. LLM Panel looks for Konsole, Ptyxis, GNOME Console and \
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

/// Puts LLM Panel in the desktop's app list and on the user's `PATH`: a link in `~/.local/bin`
/// and a `.desktop` entry. `exe` is the installed binary, `icon` its icon.
pub fn install_launcher(home: &Path, exe: &Path, icon: &Path) {
    let local_bin = home.join(".local/bin");
    let apps_dir = home.join(".local/share/applications");
    let _ = std::fs::create_dir_all(&local_bin);
    let _ = std::fs::create_dir_all(&apps_dir);
    let link = local_bin.join("llm-panel");
    let _ = std::fs::remove_file(&link);
    let _ = std::os::unix::fs::symlink(exe, &link);

    let desktop = format!(
        "[Desktop Entry]\nType=Application\nName=LLM Panel\nGenericName=Local AI Chat (Basalt)\nComment=Chat with local Qwen4 on Basalt, start/stop server, open OpenCode\nExec={}\nIcon={}\nTerminal=false\nCategories=Development;\nStartupWMClass=llm-panel\n",
        exe.display(),
        icon.display()
    );
    let _ = std::fs::write(apps_dir.join("llm-panel.desktop"), desktop);
    let _ = Command::new("update-desktop-database").arg(&apps_dir).stdout(Stdio::null()).stderr(Stdio::null()).status();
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
    // KillMode=process: the model server lives in this unit's cgroup, and `llm-panel stop
    // --keep-model` must leave it running; otherwise the daemon stops the model itself on SIGTERM.
    let unit = format!(
        "[Unit]\nDescription=LLM Panel daemon (headless local AI chat)\n\n[Service]\nExecStart={} daemon\nRestart=on-failure\n\
         # {locked_exit}: the desktop app (or another daemon) holds the lock — restarting won't help\n\
         RestartPreventExitStatus={locked_exit}\nKillMode=process\n\n[Install]\nWantedBy=default.target\n",
        systemd_quote(exe)
    );
    let path = dir.join("llm-panel.service");
    std::fs::write(&path, unit).map_err(|e| e.to_string())?;
    let _ = Command::new("systemctl").args(["--user", "daemon-reload"]).status();
    Ok(vec![
        format!("wrote {} (runs {exe})", path.display()),
        "start it now and at every login:   systemctl --user enable --now llm-panel".into(),
        "keep it running while logged out:  loginctl enable-linger".into(),
    ])
}

/// Lets the running instance bring its window to the front. (Nothing to allow on Linux.)
pub fn allow_raise() {}
