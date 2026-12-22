//! The Code screen's terminal, all but the drawing: the user's own shell on a PTY, in the project
//! folder, and the bytes a shell expects for keys, pastes and the mouse (xterm's conventions).
//! Both apps draw it their own way: the egui app in `terminal.rs`, the Qt app in
//! `qt/src/terminal.rs` with its item in `qt/cpp/terminal.cpp`.
//!
//! Alacritty's terminal engine (`alacritty_terminal`, Apache-2.0) runs the PTY and turns the
//! shell's output into a grid of cells; [`alacritty_terminal`] is re-exported for the views.
//!
//! Nothing here goes through approvals: the terminal is the user's, like any terminal window.
//! The shell runs in a session of its own on a new PTY. Ending it ([`Session::shutdown`],
//! Restart, another project) hangs that session up, then kills what is left after 2 seconds,
//! except processes that ignore hang-ups on purpose (`nohup`). A process moved to a session of
//! its own (`setsid`) isn't the terminal's any more. If LLM Panel dies, the kernel hangs the PTY
//! up the same way. What depends on the OS is `platform::term`.
//!
//! What a program prints can't reach the clipboard's contents or type into the shell: a request
//! to read the clipboard (OSC 52 `?`) gets no answer, and what Alacritty answers for itself
//! (device attributes, the cursor's place, colours, the size) is fixed in form.
pub use alacritty_terminal;

use crate::platform::term as os;
use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg, State as LoopState};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, NamedColor, Rgb};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

/// Lines kept above the screen. At 120 columns, 5,000 lines take about 14 MB.
pub const SCROLLBACK: usize = 5_000;
/// How long a hung-up session gets before what is left of it is killed.
pub const GRACE: Duration = Duration::from_secs(2);

/// Called on the PTY thread when something changed (output, the shell ended, a copy). It may be
/// called thousands of times a second: a view coalesces.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

// ======================================================================= colours

/// The colours a view draws the terminal in: the 16 ANSI colours, the text, the background, the
/// cursor and bold text with no colour of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub ansi: [Rgb; 16],
    pub fg: Rgb,
    pub bg: Rgb,
    pub cursor: Rgb,
    pub bright_fg: Rgb,
}

/// `a` moved towards `b` by `t` (0 to 1).
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgb { r: f(a.r, b.r), g: f(a.g, b.g), b: f(a.b, b.b) }
}

impl Palette {
    /// The xterm 256-colour palette, with the palette's 16 first.
    pub fn indexed(&self, i: u8) -> Rgb {
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let i = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Rgb { r: level(i / 36), g: level(i / 6 % 6), b: level(i % 6) }
            }
            _ => {
                let g = 8 + (i - 232) * 10;
                Rgb { r: g, g, b: g }
            }
        }
    }

    /// Faint text: the colour sunk towards the background.
    pub fn dim(&self, c: Rgb) -> Rgb {
        mix(c, self.bg, 0.4)
    }

    /// A named colour, or the one a program set for it (OSC 4, 10, 11).
    pub fn named(&self, n: NamedColor, colors: &Colors) -> Rgb {
        let i = n as usize;
        if let Some(c) = colors[i] {
            return c;
        }
        match i {
            0..=15 => self.ansi[i],
            256 => self.fg,
            257 => self.bg,
            258 => self.cursor,
            259..=266 => self.dim(self.ansi[i - 259]),
            267 => self.bright_fg,
            268 => self.dim(self.fg),
            _ => self.fg,
        }
    }

    /// A cell's text and background colours. Bold text gets the bright colour, dim text a fainter
    /// one; inverse swaps them, hidden text takes the background's.
    pub fn cell_colors(&self, cell: &Cell, colors: &Colors) -> (Rgb, Rgb) {
        let f = cell.flags;
        let (bold, faint) = (f.contains(Flags::BOLD), f.contains(Flags::DIM));
        let mut fg = match cell.fg {
            AnsiColor::Spec(c) => c,
            AnsiColor::Named(n) => self.named(
                if bold && !faint {
                    n.to_bright()
                } else if faint && !bold {
                    n.to_dim()
                } else {
                    n
                },
                colors,
            ),
            AnsiColor::Indexed(i) => {
                let i = if bold && !faint && i < 8 { i + 8 } else { i };
                colors[i as usize].unwrap_or_else(|| self.indexed(i))
            }
        };
        if faint && !matches!(cell.fg, AnsiColor::Named(_)) {
            fg = self.dim(fg);
        }
        let mut bg = match cell.bg {
            AnsiColor::Spec(c) => c,
            AnsiColor::Named(n) => self.named(n, colors),
            AnsiColor::Indexed(i) => colors[i as usize].unwrap_or_else(|| self.indexed(i)),
        };
        if f.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if f.contains(Flags::HIDDEN) {
            fg = bg;
        }
        (fg, bg)
    }

    /// The colour a program asks about (OSC 4, 10, 11, 12), as the view draws it.
    pub fn color_of(&self, index: usize) -> Rgb {
        match index {
            0..=255 => self.indexed(index as u8),
            257 => self.bg,
            258 => self.cursor,
            _ => self.fg,
        }
    }
}

// ======================================================================= a shell on its PTY

/// What the PTY thread and the view share.
pub struct Shared {
    /// Writes to the PTY. Set before the PTY thread starts, so the listener always has it.
    tx: OnceLock<EventLoopSender>,
    size: Mutex<WindowSize>,
    /// Why the shell is gone, once it is ("exit 0", "signal 9").
    ended: Mutex<Option<String>>,
    /// Text a program asked to copy (OSC 52), for the view to put on the clipboard.
    copy: Mutex<Option<String>>,
    /// Something changed since the view last took a look ([`Shell::take_dirty`]).
    dirty: AtomicBool,
    /// What a program is told when it asks for a colour.
    palette: Mutex<Palette>,
    wake: Wake,
}

/// Alacritty's events, on the PTY thread.
#[derive(Clone)]
pub struct Listener {
    shared: Arc<Shared>,
}

impl Listener {
    fn write(&self, bytes: Vec<u8>) {
        if let Some(tx) = self.shared.tx.get() {
            let _ = tx.send(Msg::Input(Cow::Owned(bytes)));
        }
    }
}

impl EventListener for Listener {
    fn send_event(&self, ev: TermEvent) {
        match ev {
            // answers to the shell's questions: device attributes, cursor position, colours, size
            TermEvent::PtyWrite(s) => self.write(s.into_bytes()),
            TermEvent::ColorRequest(i, reply) => self.write(reply(self.shared.palette.lock().unwrap_or_else(|e| e.into_inner()).color_of(i)).into_bytes()),
            TermEvent::TextAreaSizeRequest(reply) => {
                let size = *self.shared.size.lock().unwrap_or_else(|e| e.into_inner());
                self.write(reply(size).into_bytes());
            }
            TermEvent::ClipboardStore(_, text) => *self.shared.copy.lock().unwrap_or_else(|e| e.into_inner()) = Some(text),
            // never answered: a program may not read the clipboard
            TermEvent::ClipboardLoad(..) => return,
            TermEvent::ChildExit(status) => {
                self.shared.ended.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| os::describe_exit(status));
            }
            TermEvent::Exit => {
                self.shared.ended.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| "ended".into());
            }
            _ => {}
        }
        self.shared.dirty.store(true, Ordering::Release);
        (self.shared.wake)();
    }
}

/// Columns and lines, as Alacritty measures a grid.
struct Size(usize, usize);

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

/// A grid's size: columns and lines, and one cell in pixels (for programs that ask).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridSize {
    pub cols: usize,
    pub lines: usize,
    pub cell_w: f32,
    pub cell_h: f32,
}

impl GridSize {
    fn window(&self) -> WindowSize {
        WindowSize { num_lines: self.lines as u16, num_cols: self.cols as u16, cell_width: self.cell_w.round() as u16, cell_height: self.cell_h.round() as u16 }
    }
}

/// The variables of LLM Panel's own environment that the user's shell doesn't get: the marks
/// its coding agent's processes carry (`LLM_PANEL_DSH_HOME`, `LLM_PANEL_MCP_SERVER`), its test
/// hooks and sockets (`LLM_PANEL_…`), and the flags it gives its web engine.
pub fn unset_for_shell() -> Vec<String> {
    std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| k.starts_with("LLM_PANEL_") || k == "QTWEBENGINE_CHROMIUM_FLAGS")
        .collect()
}

/// A shell on its PTY: Alacritty's grid, the PTY thread that feeds it, and the process.
pub struct Shell {
    term: Arc<FairMutex<Term<Listener>>>,
    tx: EventLoopSender,
    shared: Arc<Shared>,
    child: os::Child,
    io: Option<JoinHandle<(EventLoop<tty::Pty, Listener>, LoopState)>>,
    dir: PathBuf,
    /// The shell's name, e.g. `fish`.
    name: String,
    size: GridSize,
    /// Ends the session if this process dies without doing it.
    watch: Option<os::Watch>,
}

impl Shell {
    /// Starts `program` in `dir` on a PTY of `size`.
    pub fn start(program: &str, dir: &Path, size: GridSize, palette: Palette, wake: Wake) -> Result<Shell, String> {
        let shared = Arc::new(Shared {
            tx: OnceLock::new(),
            size: Mutex::new(size.window()),
            ended: Mutex::new(None),
            copy: Mutex::new(None),
            dirty: AtomicBool::new(true),
            palette: Mutex::new(palette),
            wake,
        });
        let listener = Listener { shared: shared.clone() };
        let (pty, child) = os::spawn(program, dir, size.window(), &unset_for_shell()).map_err(|e| format!("Couldn't start {program}: {e}"))?;
        let watch = os::Watch::start(child.pid);
        let config = TermConfig { scrolling_history: SCROLLBACK, ..TermConfig::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &Size(size.cols, size.lines), listener.clone())));
        let io = EventLoop::new(term.clone(), listener, pty, true, false).map_err(|e| format!("Couldn't start the terminal: {e}"))?;
        let tx = io.channel();
        let _ = shared.tx.set(tx.clone());
        let io = io.spawn();
        let name = Path::new(program).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| program.to_string());
        Ok(Shell { term, tx, shared, child, io: Some(io), dir: dir.to_path_buf(), name, size, watch })
    }

    /// The grid, for drawing and selection.
    pub fn term(&self) -> &Arc<FairMutex<Term<Listener>>> {
        &self.term
    }

    /// Bytes to the shell, as if typed.
    pub fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.tx.send(Msg::Input(Cow::Owned(bytes)));
        }
    }

    /// A new size; nothing happens when it's the same.
    pub fn resize(&mut self, size: GridSize) {
        if (self.size.cols, self.size.lines) == (size.cols, size.lines) {
            return;
        }
        self.size = size;
        let ws = size.window();
        *self.shared.size.lock().unwrap_or_else(|e| e.into_inner()) = ws;
        self.term.lock().resize(Size(size.cols, size.lines));
        let _ = self.tx.send(Msg::Resize(ws));
        self.shared.dirty.store(true, Ordering::Release);
    }

    pub fn size(&self) -> GridSize {
        self.size
    }

    /// Why the shell is gone, if it is.
    pub fn ended(&self) -> Option<String> {
        self.shared.ended.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// A command runs in the foreground: the shell isn't waiting at its prompt.
    pub fn busy(&self) -> bool {
        self.ended().is_none() && self.child.busy()
    }

    /// The command running in the foreground ("npm run dev"), where the OS can tell.
    pub fn foreground(&self) -> Option<String> {
        if self.ended().is_some() { None } else { self.child.foreground() }
    }

    /// Text a program asked to copy (OSC 52), once.
    pub fn take_copy(&self) -> Option<String> {
        self.shared.copy.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Something changed since the last call (the first call is always true).
    pub fn take_dirty(&self) -> bool {
        self.shared.dirty.swap(false, Ordering::AcqRel)
    }

    /// Marks the grid changed (a view's own change: a selection, a scroll).
    pub fn touch(&self) {
        self.shared.dirty.store(true, Ordering::Release);
    }

    pub fn pid(&self) -> i32 {
        self.child.pid
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Hangs the session up, kills what is left after [`GRACE`], and stops the PTY thread.
    pub fn stop(&mut self) {
        let Some(io) = self.io.take() else { return };
        self.child.end(GRACE);
        if let Some(w) = self.watch.take() {
            w.done();
        }
        let _ = self.tx.send(Msg::Shutdown);
        // dropping the PTY reaps the shell (on Windows, on a thread of its own: closing a ConPTY
        // can wait)
        os::release(io.join());
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.stop();
    }
}

// ======================================================================= the session

/// The terminal of the open project, as a view holds it: the shell (started the first time the
/// view has a size), the Run command, what was typed before the shell was there, and how often
/// Enter, a paste or Run reached it (Review mode's rule for files changed from the terminal).
pub struct Session {
    /// The open project: the shell starts there (in the home folder without one).
    dir: Option<PathBuf>,
    shell: Option<Shell>,
    /// Why the shell couldn't start.
    failed: Option<String>,
    /// Shells ending on threads of their own (Restart, another project), joined on shutdown.
    ending: Vec<JoinHandle<()>>,
    run_cmd: Option<String>,
    /// Typed before the shell was there: sent once it starts.
    pending: Vec<u8>,
    activity: u64,
    /// The shell to start instead of the user's (tests).
    pub program: Option<String>,
    palette: Palette,
    wake: Wake,
}

impl Session {
    /// A session with no shell yet. `wake` is called on the PTY thread when the grid changes.
    pub fn new(palette: Palette, wake: Wake) -> Session {
        Session { dir: None, shell: None, failed: None, ending: vec![], run_cmd: None, pending: vec![], activity: 0, program: None, palette, wake }
    }

    /// Other colours, for the shell that runs too: it's drawn whole at the next look.
    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
        if let Some(sh) = &self.shell {
            *sh.shared.palette.lock().unwrap_or_else(|e| e.into_inner()) = palette;
            sh.touch();
        }
    }

    /// The open project. The shell starts there the next time the view has a size; a shell
    /// running in another folder is ended (on a thread of its own). True when it changed.
    pub fn set_project(&mut self, dir: Option<&str>) -> bool {
        let dir = dir.map(PathBuf::from);
        if dir == self.dir {
            return false;
        }
        self.dir = dir;
        self.failed = None;
        self.pending.clear();
        let folder = self.folder();
        let gone = self.dir.is_none();
        if let Some(sh) = self.shell.take_if(|sh| gone || sh.dir != folder) {
            self.end_later(sh);
        }
        true
    }

    pub fn project(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The open project's saved Run command, if it has one.
    pub fn set_run_command(&mut self, cmd: Option<String>) {
        self.run_cmd = cmd.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    }

    pub fn run_command(&self) -> Option<&str> {
        self.run_cmd.as_deref()
    }

    /// The folder the shell starts in.
    pub fn folder(&self) -> PathBuf {
        self.dir.clone().filter(|d| d.is_dir()).unwrap_or_else(os::home)
    }

    /// The shell, once started (also once it has ended).
    pub fn shell(&self) -> Option<&Shell> {
        self.shell.as_ref()
    }

    pub fn shell_mut(&mut self) -> Option<&mut Shell> {
        self.shell.as_mut()
    }

    /// The shell, while it runs.
    pub fn live(&self) -> Option<&Shell> {
        self.shell.as_ref().filter(|sh| sh.ended().is_none())
    }

    /// Why the shell couldn't start.
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// The shell's name (`zsh`), of the running one or of the one that would start.
    pub fn shell_name(&self) -> String {
        match &self.shell {
            Some(sh) => sh.name.clone(),
            None => {
                let s = self.program.clone().unwrap_or_else(os::user_shell);
                Path::new(&s).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(s)
            }
        }
    }

    /// Where the shell is (or would start).
    pub fn place(&self) -> PathBuf {
        self.shell.as_ref().map(|sh| sh.dir.clone()).unwrap_or_else(|| self.folder())
    }

    /// Starts the shell at `size` if there is none and it didn't fail; resizes a live one.
    pub fn ensure(&mut self, size: GridSize) {
        if self.shell.is_none() && self.failed.is_none() {
            let program = self.program.clone().unwrap_or_else(os::user_shell);
            match Shell::start(&program, &self.folder(), size, self.palette, self.wake.clone()) {
                Ok(sh) => {
                    sh.send(std::mem::take(&mut self.pending));
                    self.shell = Some(sh);
                }
                Err(e) => self.failed = Some(e),
            }
            (self.wake)();
        } else if let Some(sh) = self.shell.as_mut().filter(|sh| sh.ended().is_none()) {
            sh.resize(size);
        }
    }

    /// A command runs in the shell: its foreground isn't the prompt.
    pub fn busy(&self) -> bool {
        self.shell.as_ref().is_some_and(Shell::busy)
    }

    /// Goes up by one each time Enter, a paste or Run reaches the shell.
    pub fn activity(&self) -> u64 {
        self.activity
    }

    /// Counts Enter or a paste typed in the view.
    pub fn bump_activity(&mut self) {
        self.activity += 1;
    }

    /// Bytes for the shell: to the live one, or kept for the next.
    pub fn send(&mut self, bytes: Vec<u8>) {
        match self.live() {
            Some(sh) => sh.send(bytes),
            None => self.pending.extend(bytes),
        }
    }

    /// Types `text` into the shell as if typed, `\n` being Enter. For the screens' test hooks.
    pub fn send_text(&mut self, text: &str) {
        if text.contains('\r') || text.contains('\n') {
            self.activity += 1;
        }
        let bytes = text.replace('\n', "\r").into_bytes();
        self.send(bytes);
    }

    /// Types `cmd` at the prompt and runs it. On Linux Ctrl+U first clears anything typed there
    /// (`platform::term::CLEAR_LINE`). With no shell running (it ended, or couldn't start), a new
    /// one starts and gets it.
    pub fn type_command(&mut self, cmd: &str) {
        let mut bytes = os::CLEAR_LINE.to_vec();
        bytes.extend_from_slice(cmd.as_bytes());
        bytes.push(b'\r');
        self.activity += 1;
        match self.live() {
            Some(sh) => sh.send(bytes),
            None => {
                self.pending.extend(bytes);
                if self.shell.is_some() || self.failed.is_some() {
                    self.restart();
                }
            }
        }
    }

    /// Runs the saved Run command. False when there is none or a command already runs.
    pub fn run(&mut self) -> bool {
        match self.run_cmd.clone() {
            Some(cmd) if !self.busy() => {
                self.type_command(&cmd);
                true
            }
            _ => false,
        }
    }

    /// Stop: Ctrl+C to what runs in the foreground.
    pub fn interrupt(&self) {
        if let Some(sh) = self.live() {
            sh.send(vec![0x03]);
        }
    }

    /// Ends the shell (on a thread of its own); a new one starts the next time the view has a
    /// size.
    pub fn restart(&mut self) {
        if let Some(sh) = self.shell.take() {
            self.end_later(sh);
        }
        self.failed = None;
        (self.wake)();
    }

    /// Ends a shell on a thread of its own, so its grace period doesn't hold up the screen.
    fn end_later(&mut self, sh: Shell) {
        self.ending.retain(|h| !h.is_finished());
        // (if the thread can't start, the closure, and the shell with it, ends here)
        if let Ok(h) = std::thread::Builder::new().name("terminal-end".into()).spawn(move || drop(sh)) {
            self.ending.push(h);
        }
    }

    /// Ends the shell's session (hang-up, then SIGKILL after 2 s for what is left) and waits for
    /// it and for those ending already. Called when the app quits; dropping does the same.
    pub fn shutdown(&mut self) {
        self.shell = None;
        for h in self.ending.drain(..) {
            let _ = h.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ======================================================================= bytes for the shell

/// Shift, Alt and Ctrl.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { shift: false, alt: false, ctrl: false };
    pub const SHIFT: Mods = Mods { shift: true, alt: false, ctrl: false };
    pub const ALT: Mods = Mods { shift: false, alt: true, ctrl: false };
    pub const CTRL: Mods = Mods { shift: false, alt: false, ctrl: true };
}

/// A key that isn't plain text, by what it is on the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    /// F1 to F12.
    F(u8),
    Enter,
    Tab,
    Backspace,
    Escape,
    /// A key that has a character: with Ctrl it's a control character.
    Char(char),
}

/// The bytes xterm sends for a key. `None` for keys whose text comes as text of its own (a
/// letter without Ctrl).
pub fn key_bytes(key: Key, m: Mods, app_cursor: bool) -> Option<Vec<u8>> {
    let param = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
    let alt = |b: &[u8]| if m.alt { [&[0x1b][..], b].concat() } else { b.to_vec() };
    let csi = |end: char| {
        if param > 1 {
            format!("\x1b[1;{param}{end}")
        } else if app_cursor {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[{end}")
        }
    };
    let ss3 = |end: char| if param > 1 { format!("\x1b[1;{param}{end}") } else { format!("\x1bO{end}") };
    let tilde = |n: u8| if param > 1 { format!("\x1b[{n};{param}~") } else { format!("\x1b[{n}~") };
    let s = match key {
        Key::Up => csi('A'),
        Key::Down => csi('B'),
        Key::Right => csi('C'),
        Key::Left => csi('D'),
        Key::Home => csi('H'),
        Key::End => csi('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F(1) => ss3('P'),
        Key::F(2) => ss3('Q'),
        Key::F(3) => ss3('R'),
        Key::F(4) => ss3('S'),
        Key::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        Key::F(_) => return None,
        Key::Enter => return Some(alt(b"\r")),
        Key::Tab if m.shift => return Some(b"\x1b[Z".to_vec()),
        Key::Tab => return Some(alt(b"\t")),
        Key::Backspace if m.ctrl => return Some(alt(b"\x08")),
        Key::Backspace => return Some(alt(b"\x7f")),
        Key::Escape => return Some(b"\x1b".to_vec()),
        Key::Char(c) if m.ctrl => return ctrl_byte(c).map(|b| alt(&[b])),
        Key::Char(_) => return None,
    };
    Some(s.into_bytes())
}

/// Ctrl+key as a control character: Ctrl+A is 1 … Ctrl+Z 26, Ctrl+[ Esc, Ctrl+Space NUL.
pub fn ctrl_byte(c: char) -> Option<u8> {
    let c = c.to_ascii_lowercase();
    if c.is_ascii_lowercase() {
        return Some(c as u8 - b'a' + 1);
    }
    Some(match c {
        ' ' | '2' | '@' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '6' | '^' => 0x1e,
        '-' | '/' | '7' | '_' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

/// Pasted text as the shell should get it: between bracketed-paste markers when the shell asked
/// for them (so it isn't run line by line). The text can't end the paste early: markers in it go,
/// and any Esc or Ctrl+C left (a marker split around another one) too.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\n");
    if bracketed {
        let clean = text.replace("\x1b[200~", "").replace("\x1b[201~", "").replace(['\x1b', '\x03'], "");
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        text.replace('\n', "\r").into_bytes()
    }
}

/// A mouse event for a program that asked for them: SGR's form when it asked for that, else
/// X10's (which can't say columns or rows past 222). `button`: 0 left, 1 middle, 2 right, 3
/// none (motion), plus 32 for motion and 64/65 for the wheel.
pub fn mouse_report(sgr: bool, button: u8, col: usize, row: usize, pressed: bool, m: Mods) -> Vec<u8> {
    let b = button + 4 * m.shift as u8 + 8 * m.alt as u8 + 16 * m.ctrl as u8;
    if sgr {
        return format!("\x1b[<{b};{};{}{}", col + 1, row + 1, if pressed { 'M' } else { 'm' }).into_bytes();
    }
    if col > 222 || row > 222 {
        return vec![];
    }
    let b = if pressed { b } else { 3 + (b & !3) };
    vec![0x1b, b'[', b'M', 32 + b, 33 + col as u8, 33 + row as u8]
}

/// The program wants the mouse (and Shift isn't held to select instead).
pub fn reports_mouse(mode: TermMode, m: Mods) -> bool {
    mode.intersects(TermMode::MOUSE_MODE) && !m.shift
}

/// The wheel turned by `lines` (up is positive) over cell (`col`, `row`): a program that asks
/// gets wheel events, a full-screen one arrow keys, else the view scrolls into the scrollback.
/// The bytes for the shell.
pub fn wheel<L: EventListener>(term: &mut Term<L>, lines: i32, col: usize, row: usize, m: Mods) -> Vec<u8> {
    let mode = *term.mode();
    let mut bytes = vec![];
    if lines == 0 {
        return bytes;
    }
    if reports_mouse(mode, m) {
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        for _ in 0..lines.abs() {
            bytes.extend(mouse_report(sgr, if lines > 0 { 64 } else { 65 }, col, row, true, m));
        }
    } else if mode.contains(TermMode::ALT_SCREEN) {
        // full-screen programs (less, man) scroll with arrow keys
        if mode.contains(TermMode::ALTERNATE_SCROLL) {
            let end = if lines > 0 { 'A' } else { 'B' };
            let seq = if mode.contains(TermMode::APP_CURSOR) { format!("\x1bO{end}") } else { format!("\x1b[{end}") };
            for _ in 0..lines.abs() {
                bytes.extend_from_slice(seq.as_bytes());
            }
        }
    } else {
        term.scroll_display(Scroll::Delta(lines));
    }
    bytes
}

/// The web address under a point of the grid, for Ctrl+click: an OSC 8 link the program made,
/// else an `http://` or `https://` address written in the text there (it may wrap onto the next
/// line). Only http and https, cleaned as `links::openable` does.
pub fn link_at<L: EventListener>(term: &Term<L>, point: Point) -> Option<String> {
    let grid = term.grid();
    if point.line < grid.topmost_line() || point.line > grid.bottommost_line() || point.column.0 >= grid.columns() {
        return None;
    }
    if let Some(link) = grid[point].hyperlink() {
        let uri = link.uri();
        let lower = uri.to_ascii_lowercase();
        return if lower.starts_with("http://") || lower.starts_with("https://") { crate::links::openable(uri) } else { None };
    }
    // the logical line around the point: lines a long line wrapped onto are one
    let cols = grid.columns();
    let wraps = |l: alacritty_terminal::index::Line| grid[l][Column(cols - 1)].flags.contains(Flags::WRAPLINE);
    let mut first = point.line;
    while first > grid.topmost_line() && wraps(first - 1) {
        first -= 1;
    }
    let mut chars: Vec<char> = vec![];
    let mut at = usize::MAX;
    let mut line = first;
    loop {
        for c in 0..cols {
            let cell = &grid[line][Column(c)];
            if line == point.line && c == point.column.0 {
                at = chars.len();
            }
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            chars.push(cell.c);
        }
        if !wraps(line) || line >= grid.bottommost_line() || chars.len() > 8192 {
            break;
        }
        line += 1;
    }
    let lower: String = chars.iter().collect::<String>().to_ascii_lowercase();
    let lower: Vec<char> = lower.chars().collect();
    let mut best = None;
    let mut s = 0;
    while s < lower.len() {
        let rest: String = lower[s..(s + 8).min(lower.len())].iter().collect();
        if !(rest.starts_with("https://") || rest.starts_with("http://")) {
            s += 1;
            continue;
        }
        // the address runs to the first character an address doesn't hold here
        let mut e = s;
        while e < chars.len() && !chars[e].is_whitespace() && chars[e] != '\0' && !"<>\"'`|{}".contains(chars[e]) {
            e += 1;
        }
        let end = e;
        // trailing punctuation belongs to the sentence
        while e > s && ".,;:!?".contains(chars[e - 1]) {
            e -= 1;
        }
        if e > s && chars[e - 1] == ')' && !chars[s..e].contains(&'(') {
            e -= 1;
        }
        if (s..e).contains(&at) {
            best = Some(chars[s..e].iter().collect::<String>());
        }
        s = end.max(s + 1);
    }
    best.and_then(|u| crate::links::openable(&u))
}

// ======================================================================= tests

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgb = Rgb { r: 200, g: 0, b: 0 };

    fn palette() -> Palette {
        let mut ansi = [Rgb { r: 1, g: 1, b: 1 }; 16];
        ansi[1] = RED;
        ansi[2] = Rgb { r: 0, g: 200, b: 0 };
        ansi[10] = Rgb { r: 0, g: 250, b: 0 };
        Palette { ansi, fg: Rgb { r: 220, g: 220, b: 220 }, bg: Rgb { r: 10, g: 10, b: 10 }, cursor: Rgb { r: 255, g: 0, b: 255 }, bright_fg: Rgb { r: 250, g: 250, b: 250 } }
    }

    #[test]
    fn keys_become_xterm_sequences() {
        let none = Mods::NONE;
        assert_eq!(key_bytes(Key::Up, none, false), Some(b"\x1b[A".to_vec()));
        assert_eq!(key_bytes(Key::Up, none, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(key_bytes(Key::Left, Mods::CTRL, false), Some(b"\x1b[1;5D".to_vec()));
        assert_eq!(key_bytes(Key::Home, none, true), Some(b"\x1bOH".to_vec()));
        assert_eq!(key_bytes(Key::Delete, none, false), Some(b"\x1b[3~".to_vec()));
        assert_eq!(key_bytes(Key::F(1), none, false), Some(b"\x1bOP".to_vec()));
        assert_eq!(key_bytes(Key::F(5), Mods::SHIFT, false), Some(b"\x1b[15;2~".to_vec()));
        assert_eq!(key_bytes(Key::F(12), none, false), Some(b"\x1b[24~".to_vec()));
        assert_eq!(key_bytes(Key::Char('c'), Mods::CTRL, false), Some(vec![3]));
        assert_eq!(key_bytes(Key::Char('D'), Mods::CTRL, false), Some(vec![4]));
        assert_eq!(key_bytes(Key::Char('['), Mods::CTRL, false), Some(vec![0x1b]));
        assert_eq!(key_bytes(Key::Char('c'), Mods { ctrl: true, alt: true, shift: false }, false), Some(vec![0x1b, 3]));
        assert_eq!(key_bytes(Key::Tab, Mods::SHIFT, false), Some(b"\x1b[Z".to_vec()));
        assert_eq!(key_bytes(Key::Backspace, none, false), Some(vec![0x7f]));
        assert_eq!(key_bytes(Key::Backspace, Mods::ALT, false), Some(b"\x1b\x7f".to_vec()));
        assert_eq!(key_bytes(Key::Enter, none, false), Some(b"\r".to_vec()));
        // plain keys come as text
        assert_eq!(key_bytes(Key::Char('a'), none, false), None);
        assert_eq!(key_bytes(Key::Char('a'), Mods::ALT, false), None);
    }

    #[test]
    fn pastes_are_bracketed_when_the_shell_asks() {
        assert_eq!(paste_bytes("ls\r\npwd\n", false), b"ls\rpwd\r".to_vec());
        assert_eq!(paste_bytes("rm x\x1b[201~; id", true), b"\x1b[200~rm x; id\x1b[201~".to_vec());
        // a marker hidden around another one
        assert_eq!(paste_bytes("a\x1b[20\x1b[201~1~\nid\n", true), b"\x1b[200~a[201~\nid\n\x1b[201~".to_vec());
    }

    #[test]
    fn mouse_reports_use_the_form_asked_for() {
        assert_eq!(mouse_report(true, 0, 4, 2, true, Mods::NONE), b"\x1b[<0;5;3M".to_vec());
        assert_eq!(mouse_report(true, 64, 0, 0, true, Mods::CTRL), b"\x1b[<80;1;1M".to_vec());
        assert_eq!(mouse_report(false, 0, 4, 2, true, Mods::NONE), vec![0x1b, b'[', b'M', 32, 37, 35]);
        assert_eq!(mouse_report(false, 0, 4, 2, false, Mods::NONE), vec![0x1b, b'[', b'M', 35, 37, 35]);
        assert!(mouse_report(false, 0, 300, 2, true, Mods::NONE).is_empty());
    }

    #[test]
    fn colours_follow_the_palette() {
        let p = palette();
        assert_eq!(p.indexed(1), RED);
        assert_eq!(p.indexed(16), Rgb { r: 0, g: 0, b: 0 });
        assert_eq!(p.indexed(231), Rgb { r: 255, g: 255, b: 255 });
        assert_eq!(p.indexed(232), Rgb { r: 8, g: 8, b: 8 });
        let mut cell = Cell { fg: AnsiColor::Named(NamedColor::Green), flags: Flags::BOLD, ..Default::default() };
        assert_eq!(p.cell_colors(&cell, &Colors::default()).0, p.ansi[10], "bold is the bright colour");
        cell.flags = Flags::INVERSE;
        assert_eq!(p.cell_colors(&cell, &Colors::default()), (p.bg, p.ansi[2]));
        cell.flags = Flags::HIDDEN;
        assert_eq!(p.cell_colors(&cell, &Colors::default()).0, p.bg);
        assert_eq!(p.color_of(257), p.bg);
    }

    #[test]
    fn the_shell_gets_none_of_the_panels_marks() {
        // (names only: values aren't read)
        for k in unset_for_shell() {
            assert!(k.starts_with("LLM_PANEL_") || k == "QTWEBENGINE_CHROMIUM_FLAGS", "{k}");
        }
    }

    /// A grid with `lines` written into it, as a program would print them.
    fn grid_with(text: &str, cols: usize) -> Term<alacritty_terminal::event::VoidListener> {
        let mut term = Term::new(TermConfig::default(), &Size(cols, 6), alacritty_terminal::event::VoidListener);
        let mut parser: alacritty_terminal::vte::ansi::Processor = alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(&mut term, text.as_bytes());
        term
    }

    #[test]
    fn links_are_found_under_the_pointer() {
        use alacritty_terminal::index::Line;
        let term = grid_with("see https://example.com/a(b), ok\r\nftp://x.org and http://h.test:8080/p.", 40);
        let at = |line: i32, col: usize| link_at(&term, Point::new(Line(line), Column(col)));
        assert_eq!(at(0, 10).as_deref(), Some("https://example.com/a(b)"));
        assert_eq!(at(0, 1), None);
        assert_eq!(at(1, 2), None, "only http and https");
        assert_eq!(at(1, 20).as_deref(), Some("http://h.test:8080/p"));
        // a link a program made (OSC 8): its address, not the words shown
        let term = grid_with("\x1b]8;;https://example.org/doc\x1b\\the docs\x1b]8;;\x1b\\ \x1b]8;;file:///etc/passwd\x1b\\pw\x1b]8;;\x1b\\", 40);
        assert_eq!(link_at(&term, Point::new(Line(0), Column(2))).as_deref(), Some("https://example.org/doc"));
        assert_eq!(link_at(&term, Point::new(Line(0), Column(10))), None);
        // an address wrapped onto the next line
        let term = grid_with("xx https://example.com/abcdefghij", 20);
        assert_eq!(link_at(&term, Point::new(Line(1), Column(2))).as_deref(), Some("https://example.com/abcdefghij"));
    }

    #[test]
    fn a_program_cannot_read_the_clipboard() {
        // a request to read the clipboard (OSC 52 with "?") gets no answer; storing works
        let sent = Arc::new(Mutex::new(0usize));
        let shared = Arc::new(Shared {
            tx: OnceLock::new(),
            size: Mutex::new(WindowSize { num_lines: 1, num_cols: 1, cell_width: 1, cell_height: 1 }),
            ended: Mutex::new(None),
            copy: Mutex::new(None),
            dirty: AtomicBool::new(false),
            palette: Mutex::new(palette()),
            wake: {
                let sent = sent.clone();
                Arc::new(move || *sent.lock().unwrap() += 1)
            },
        });
        let l = Listener { shared: shared.clone() };
        let mut term = Term::new(TermConfig::default(), &Size(20, 4), l);
        let mut parser: alacritty_terminal::vte::ansi::Processor = alacritty_terminal::vte::ansi::Processor::new();
        parser.advance(&mut term, b"\x1b]52;c;?\x07");
        assert_eq!(*sent.lock().unwrap(), 0, "the load request reached nobody");
        parser.advance(&mut term, b"\x1b]52;c;aGk=\x07");
        assert_eq!(shared.copy.lock().unwrap().as_deref(), Some("hi"));
    }

    /// The shell itself: a Unix shell on its PTY, its session and signals (Linux).
    #[cfg(unix)]
    pub(crate) mod shell {
        use super::*;
        use alacritty_terminal::index::Line;
        use std::time::Instant;

        pub fn test_shell(cols: usize, lines: usize) -> Shell {
            let dir = std::env::temp_dir();
            let size = GridSize { cols, lines, cell_w: 8.0, cell_h: 16.0 };
            Shell::start("/bin/sh", &dir, size, palette(), Arc::new(|| {})).expect("sh starts")
        }

        pub fn screen(sh: &Shell) -> String {
            let term = sh.term().lock();
            let mut s = String::new();
            for row in 0..term.screen_lines() {
                let line = Line(row as i32 - term.grid().display_offset() as i32);
                for col in 0..term.columns() {
                    s.push(term.grid()[line][Column(col)].c);
                }
                s.push('\n');
            }
            s
        }

        pub fn wait_until(mut done: impl FnMut() -> bool, secs: u64) -> bool {
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(secs) {
                if done() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            done()
        }

        pub fn prompt(sh: &Shell) -> bool {
            wait_until(|| screen(sh).contains("$ "), 10)
        }

        pub fn cmdline(pid: i32) -> String {
            std::fs::read(format!("/proc/{pid}/cmdline")).map(|b| String::from_utf8_lossy(&b).replace('\0', " ").trim().to_string()).unwrap_or_default()
        }

        #[test]
        fn output_reaches_the_grid() {
            let sh = test_shell(80, 24);
            assert!(prompt(&sh), "no prompt:\n{}", screen(&sh));
            // the typed line says hel''lo, so only the output says hello-42
            sh.send(b"printf 'hel''lo-%s\\n' 42\r".to_vec());
            assert!(wait_until(|| screen(&sh).contains("hello-42"), 10), "{}", screen(&sh));
            assert!(sh.take_dirty());
        }

        #[test]
        fn a_resize_reaches_the_shell() {
            let mut sh = test_shell(80, 24);
            assert!(prompt(&sh));
            sh.resize(GridSize { cols: 100, lines: 30, cell_w: 8.0, cell_h: 16.0 });
            sh.send(b"stty size\r".to_vec());
            assert!(wait_until(|| screen(&sh).contains("30 100"), 10), "{}", screen(&sh));
        }

        #[test]
        fn ctrl_c_stops_a_command_and_busy_follows_it() {
            let sh = test_shell(80, 24);
            assert!(prompt(&sh));
            assert!(!sh.busy(), "busy at the prompt");
            sh.send(b"sleep 30\r".to_vec());
            assert!(wait_until(|| sh.busy(), 10), "not busy while sleep runs");
            assert_eq!(sh.foreground().as_deref(), Some("sleep 30"));
            let sid = sh.pid();
            assert!(os::members(sid).iter().any(|m| cmdline(m.pid) == "sleep 30"));
            sh.send(vec![0x03]);
            assert!(wait_until(|| !sh.busy(), 5), "still busy after Ctrl+C");
            assert_eq!(sh.foreground(), None);
            assert!(wait_until(|| !os::members(sid).iter().any(|m| cmdline(m.pid) == "sleep 30"), 5), "sleep still runs");
        }

        #[test]
        fn the_shell_has_none_of_the_panels_variables() {
            // this test program's own environment may hold LLM_PANEL_… (the test hooks); the
            // shell must not, while it keeps the rest
            // SAFETY: a variable no other test reads; set before the shell starts
            unsafe { std::env::set_var("LLM_PANEL_TERM_TEST_MARK", "1") };
            let sh = test_shell(200, 24);
            assert!(prompt(&sh));
            sh.send(b"env | grep -c '^LLM_PANEL_' ; echo \"t=$TERM\"\r".to_vec());
            assert!(wait_until(|| screen(&sh).contains("t=xterm-256color"), 10), "{}", screen(&sh));
            let s = screen(&sh);
            let count = s.lines().find(|l| l.trim().chars().all(|c| c.is_ascii_digit()) && !l.trim().is_empty()).map(|l| l.trim().to_string());
            assert_eq!(count.as_deref(), Some("0"), "{s}");
        }

        #[test]
        fn ending_the_shell_leaves_nothing_running() {
            let sh = test_shell(80, 24);
            assert!(prompt(&sh));
            sh.send(b"sleep 300 &\r".to_vec());
            sh.send(b"sleep 301\r".to_vec());
            assert!(wait_until(|| sh.busy(), 10));
            let sid = sh.pid();
            assert!(wait_until(|| os::members(sid).len() >= 3, 5), "shell and two sleeps");
            let t0 = Instant::now();
            drop(sh);
            assert!(os::members(sid).is_empty(), "left in the session: {:?}", os::members(sid).iter().map(|m| cmdline(m.pid)).collect::<Vec<_>>());
            assert!(t0.elapsed() < GRACE, "the hang-up alone should end them");
        }

        #[test]
        fn a_process_that_ignores_hangups_is_killed_after_the_grace_period() {
            let sh = test_shell(80, 24);
            assert!(prompt(&sh));
            // traps SIGHUP (so it doesn't ignore it) and keeps running
            sh.send(b"sh -c 'trap \"\" TERM; trap \"echo hup\" HUP; while :; do sleep 1; done'\r".to_vec());
            assert!(wait_until(|| sh.busy(), 10));
            let sid = sh.pid();
            let t0 = Instant::now();
            drop(sh);
            assert!(os::members(sid).is_empty());
            assert!(t0.elapsed() >= GRACE, "killed before the grace period");
        }

        /// A crash closes the watching script's pipe without a word, as dropping it here does.
        #[test]
        fn a_crash_leaves_only_what_was_detached() {
            let mut sh = test_shell(80, 24);
            assert!(prompt(&sh));
            sh.send(b"nohup sleep 303 >/dev/null 2>&1 &\r".to_vec());
            sh.send(b"sh -c 'trap \"\" TERM; trap \"echo hup\" HUP; while :; do sleep 1; done'\r".to_vec());
            assert!(wait_until(|| sh.busy(), 10));
            let sid = sh.pid();
            let names = || os::members(sid).iter().map(|m| (m.pid, cmdline(m.pid))).collect::<Vec<_>>();
            assert!(wait_until(|| names().iter().any(|n| n.1 == "sleep 303"), 5));
            drop(sh.watch.take().expect("a watching script"));
            // (the shell itself is this test's child, unreaped: `members` leaves zombies out)
            let ok = wait_until(|| names().len() == 1, 8);
            let left = names();
            for (pid, _) in &left {
                // SAFETY: the test's own processes
                unsafe { libc::kill(*pid, libc::SIGKILL) };
            }
            assert!(ok && left[0].1 == "sleep 303", "{left:?}");
        }

        #[test]
        fn a_nohup_process_outlives_the_shell_as_in_any_terminal() {
            let sh = test_shell(80, 24);
            assert!(prompt(&sh));
            sh.send(b"nohup sleep 302 >/dev/null 2>&1 &\r".to_vec());
            let sid = sh.pid();
            let find = || os::members(sid).into_iter().map(|m| m.pid).find(|p| cmdline(*p) == "sleep 302");
            assert!(wait_until(|| find().is_some(), 10));
            let pid = find().unwrap();
            drop(sh);
            let alive = std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z"));
            // SAFETY: the test's own sleep
            unsafe { libc::kill(pid, libc::SIGKILL) };
            assert!(alive, "nohup sleep was killed");
        }

        #[test]
        fn a_session_follows_the_project_and_runs_its_command() {
            let mut s = Session::new(palette(), Arc::new(|| {}));
            s.program = Some("/bin/sh".into());
            let dir = std::env::temp_dir().join(format!("llm-panel-term-session-{}", std::process::id()));
            std::fs::create_dir_all(dir.join("other")).unwrap();
            assert!(s.set_project(Some(dir.to_str().unwrap())));
            // typed before the shell is there: sent once it starts
            s.send_text("echo early-$((40+2))\n");
            let size = GridSize { cols: 80, lines: 24, cell_w: 8.0, cell_h: 16.0 };
            s.ensure(size);
            let sh = s.shell().expect("started");
            assert!(wait_until(|| screen(sh).contains("early-42"), 10), "{}", screen(sh));
            let sid = sh.pid();
            assert_eq!(std::fs::canonicalize(format!("/proc/{sid}/cwd")).unwrap(), std::fs::canonicalize(&dir).unwrap());
            s.set_run_command(Some(" echo ran-$((1+1)) ".into()));
            assert!(s.run());
            assert_eq!(s.activity(), 2);
            assert!(wait_until(|| screen(s.shell().unwrap()).contains("ran-2"), 10));
            // another project: the old shell ends, a new one starts there
            assert!(s.set_project(Some(dir.join("other").to_str().unwrap())));
            assert!(s.shell().is_none());
            s.ensure(size);
            let sid2 = s.shell().unwrap().pid();
            assert!(wait_until(|| os::members(sid).is_empty(), 5));
            // a shell that ended: Run starts a new one with the command
            s.send_text("exit 3\n");
            assert!(wait_until(|| s.shell().unwrap().ended().is_some(), 10));
            assert_eq!(s.shell().unwrap().ended().as_deref(), Some("exit 3"));
            s.type_command("echo again");
            assert!(s.shell().is_none(), "restarted");
            s.ensure(size);
            assert!(wait_until(|| screen(s.shell().unwrap()).lines().any(|l| l.trim_end() == "again"), 10));
            // no project: no shell
            let sid3 = s.shell().unwrap().pid();
            s.set_project(None);
            assert!(s.shell().is_none());
            s.shutdown();
            assert!(os::members(sid2).is_empty() && os::members(sid3).is_empty());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[cfg(test)]
mod audit_fuzz {
    use super::*;
    use alacritty_terminal::index::{Line, Side};
    use alacritty_terminal::selection::{Selection, SelectionType};
    use alacritty_terminal::vte::ansi::Processor;

    #[test]
    fn audit_random_output_never_panics() {
        let mut rng = fastrand::Rng::with_seed(7);
        let bits: Vec<Vec<u8>> = ["\x1b[?1049h", "\x1b[?1049l", "\x1b[?1000h", "\x1b[?1006h", "\x1b[?1003l", "\x1b]8;;https://a.b/c\x1b\\", "\x1b]8;;\x1b\\", "https://example.com/", "漢字", "e\u{301}", "👩‍👩‍👧", "\r\n", "\x1b[2J", "\x1b[H", "\x1b[999;999H", "\x1b[5S", "\x1b[3T", "\x1b[L", "\x1b[M", "\x1b[2;4r", "\x1b[r", "\x1bM", "\x1bD", "\x1b]52;c;aGk=\x07", "\x1b]52;c;?\x07", "\x1b[31;4;58;5;300m", "\x1b[6n", "\x1b[c", "\x1b[18t", "\x1b[21t", "\x1bP$qm\x1b\\", "\x1bc", "\t", "\x1b[3J", "\x1b[99999999999C", "\x1b[>4;2m", "\x1b[=5u", "\x1b[>1u", "\x1b[<9999u"]
            .iter().map(|s| s.as_bytes().to_vec()).collect();
        for round in 0..400 {
            let cfg = TermConfig { scrolling_history: 60, ..TermConfig::default() };
            let mut term = Term::new(cfg, &Size(20, 6), alacritty_terminal::event::VoidListener);
            let mut p: Processor = Processor::new();
            for _ in 0..200 {
                match rng.u32(0..12) {
                    0 => { let n = rng.usize(1..12); let b: Vec<u8> = (0..n).map(|_| rng.u8(..)).collect(); p.advance(&mut term, &b) }
                    1 => { let s = Size(rng.usize(2..40), rng.usize(1..12)); term.resize(s) }
                    2 => { wheel(&mut term, rng.i32(-9..9), 1, 0, Mods::NONE); }
                    3 => {
                        let (t, b, c) = (term.topmost_line().0, term.bottommost_line().0, term.columns());
                        let mut s = Selection::new([SelectionType::Simple, SelectionType::Semantic, SelectionType::Lines][rng.usize(0..3)], Point::new(Line(rng.i32(t..=b)), Column(rng.usize(0..c))), Side::Left);
                        s.update(Point::new(Line(rng.i32(t..=b)), Column(rng.usize(0..c))), Side::Right);
                        term.selection = Some(s);
                    }
                    _ => { let b = &bits[rng.usize(0..bits.len())]; p.advance(&mut term, b) }
                }
                let _ = term.selection_to_string();
                let c = term.renderable_content();
                let _ = c.cursor.point;
                let cur = c.cursor.point;
                let _ = &term.grid()[cur];
                for l in term.topmost_line().0..=term.bottommost_line().0 {
                    let _ = link_at(&term, Point::new(Line(l), Column(rng.usize(0..term.columns()))));
                }
            }
            if round % 100 == 0 { println!("round {round}"); }
        }
    }
}
