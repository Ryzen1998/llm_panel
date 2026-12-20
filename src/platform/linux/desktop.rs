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

/// The windowing system hands out activation tokens (xdg-activation on Wayland, startup ids on
/// X11): ask for one when the user opens a window of another program (the artifact viewer), so
/// the window comes up in front instead of tripping focus-stealing prevention.
pub const ACTIVATION_TOKENS: bool = true;

/// Activation tokens tied to the user's last click or key press in LLM Panel's window, on
/// Wayland. A program LLM Panel opens a window of (the artifact viewer) activates its window with
/// one, and the compositor brings it to the front. (winit asks for tokens without the input's
/// serial, and GNOME then leaves an open window behind and only flags it.)
///
/// It works on the window's own Wayland connection, with an event queue of its own and its own
/// seat objects that see the same input. winit reads the connection; this never does (winit keeps
/// a read pending, so a read here would wait on it forever): it only sends requests and takes the
/// events winit has read into its queue, in `pump`.
pub struct Activator {
    conn: wayland_client::Connection,
    queue: wayland_client::EventQueue<ActivationState>,
    state: ActivationState,
    surface: wayland_client::protocol::wl_surface::WlSurface,
}

#[derive(Default)]
pub struct ActivationState {
    seat: Option<wayland_client::protocol::wl_seat::WlSeat>,
    pointer: Option<wayland_client::protocol::wl_pointer::WlPointer>,
    keyboard: Option<wayland_client::protocol::wl_keyboard::WlKeyboard>,
    activation: Option<wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1>,
    /// The serial of the last button or key press in the window.
    serial: Option<u32>,
    token: Option<String>,
}

impl Activator {
    /// For the window whose Wayland display and surface these are (from its window handle).
    ///
    /// # Safety
    /// `display` must be a live `wl_display` and `surface` a live `wl_surface` on it, both
    /// outliving the `Activator`.
    pub unsafe fn new(display: *mut std::ffi::c_void, surface: *mut std::ffi::c_void) -> Option<Self> {
        use wayland_client::Proxy;
        use wayland_client::backend::{Backend, ObjectId};
        use wayland_client::protocol::wl_surface::WlSurface;
        if display.is_null() || surface.is_null() {
            return None;
        }
        // SAFETY: the caller's promise; the connection stays winit's (foreign: never closed here)
        let conn = wayland_client::Connection::from_backend(unsafe { Backend::from_foreign_display(display.cast()) });
        // SAFETY: as above; a foreign proxy, only passed as an argument
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast()) }.ok()?;
        let surface = WlSurface::from_id(&conn, id).ok()?;
        let queue = conn.new_event_queue();
        conn.display().get_registry(&queue.handle(), ());
        conn.flush().ok()?;
        Some(Activator { conn, queue, state: ActivationState::default(), surface })
    }

    /// Takes in what happened since the last call: the globals at first, then each press's serial
    /// and a token's arrival. Call it every frame.
    pub fn pump(&mut self) {
        if self.queue.dispatch_pending(&mut self.state).is_ok() {
            // requests the events led to (binding the seat, its pointer and keyboard)
            let _ = self.conn.flush();
        }
    }

    /// Asks for a token tied to the last press in the window. False when there's been none, or
    /// the compositor has no activation.
    pub fn request(&mut self) -> bool {
        self.pump();
        let s = &mut self.state;
        let (Some(activation), Some(seat), Some(serial)) = (&s.activation, &s.seat, s.serial) else { return false };
        s.token = None;
        let token = activation.get_activation_token(&self.queue.handle(), ());
        token.set_serial(serial, seat);
        token.set_surface(&self.surface);
        token.commit();
        self.conn.flush().is_ok()
    }

    /// The token asked for, once it has come (see `pump`).
    pub fn take(&mut self) -> Option<String> {
        self.pump();
        self.state.token.take()
    }
}

mod activation_events {
    use super::ActivationState;
    use wayland_client::protocol::{wl_keyboard, wl_pointer, wl_registry, wl_seat};
    use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
    use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};

    impl Dispatch<wl_registry::WlRegistry, ()> for ActivationState {
        fn event(s: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
            if let wl_registry::Event::Global { name, interface, version } = event {
                match interface.as_str() {
                    "wl_seat" if s.seat.is_none() => s.seat = Some(registry.bind(name, version.min(7), qh, ())),
                    "xdg_activation_v1" if s.activation.is_none() => s.activation = Some(registry.bind(name, 1, qh, ())),
                    _ => {}
                }
            }
        }
    }

    impl Dispatch<wl_seat::WlSeat, ()> for ActivationState {
        fn event(s: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
            if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
                if caps.contains(wl_seat::Capability::Pointer) && s.pointer.is_none() {
                    s.pointer = Some(seat.get_pointer(qh, ()));
                }
                if caps.contains(wl_seat::Capability::Keyboard) && s.keyboard.is_none() {
                    s.keyboard = Some(seat.get_keyboard(qh, ()));
                }
            }
        }
    }

    impl Dispatch<wl_pointer::WlPointer, ()> for ActivationState {
        fn event(s: &mut Self, _: &wl_pointer::WlPointer, event: wl_pointer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let wl_pointer::Event::Button { serial, state: WEnum::Value(wl_pointer::ButtonState::Pressed), .. } = event {
                s.serial = Some(serial);
            }
        }
    }

    impl Dispatch<wl_keyboard::WlKeyboard, ()> for ActivationState {
        // (the keymap's file descriptor closes as its event is dropped)
        fn event(s: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let wl_keyboard::Event::Key { serial, state: WEnum::Value(wl_keyboard::KeyState::Pressed), .. } = event {
                s.serial = Some(serial);
            }
        }
    }

    impl Dispatch<xdg_activation_v1::XdgActivationV1, ()> for ActivationState {
        fn event(_: &mut Self, _: &xdg_activation_v1::XdgActivationV1, _: xdg_activation_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    }

    impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for ActivationState {
        fn event(s: &mut Self, token: &xdg_activation_token_v1::XdgActivationTokenV1, event: xdg_activation_token_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
            if let xdg_activation_token_v1::Event::Done { token: t } = event {
                s.token = Some(t);
                token.destroy();
            }
        }
    }
}

/// What to tell the user when the artifact viewer can't start because the web engine it needs
/// (WebKitGTK 4.1) isn't installed.
pub fn webview_missing() -> String {
    "Artifacts open in LLM Panel's viewer, which needs WebKitGTK 4.1, and it isn't installed. Install it, then click Open again:\n\n\
     Arch, CachyOS, Manjaro: sudo pacman -S webkit2gtk-4.1\n\
     Debian, Ubuntu: sudo apt install libwebkit2gtk-4.1-0\n\
     Fedora: sudo dnf install webkit2gtk4.1\n\
     openSUSE: sudo zypper install libwebkit2gtk-4_1-0"
        .into()
}
