//! The Code screen's terminal: the user's own shell, in the project folder, in a panel under the
//! composer.
//!
//! Alacritty's terminal engine (`alacritty_terminal`, Apache-2.0) runs the PTY and turns the
//! shell's output into a grid of cells. This file draws that grid with egui and turns keys, mouse
//! and clipboard into the bytes a shell expects (xterm's conventions).
//!
//! Nothing here goes through approvals: the terminal is the user's, like any terminal window.
//! The shell runs in a session of its own on a new PTY. Ending it ([`TerminalPanel::shutdown`],
//! Restart, another project) hangs that session up, then kills what is left after 2 seconds,
//! except processes that ignore hang-ups on purpose (`nohup`). A process moved to a session of
//! its own (`setsid`) isn't the terminal's any more. If LLM Panel dies, the kernel hangs the PTY
//! up the same way.
//!
//! What depends on the OS (the PTY and the shell, the busy check, hang-up and kill, the system
//! terminal) is in [`os`], for a Windows (ConPTY) port.
use crate::theme::{self, icon};
use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg, State as LoopState};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{self as aterm, Config as TermConfig, RenderableContent, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Rgb};
use egui::{
    Align, Align2, Color32, CornerRadius, Event, EventFilter, FontFamily, FontId, Id, Key, Label, Layout, Modifiers, MouseWheelUnit, PointerButton, Pos2,
    Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

/// Lines kept above the screen. At 120 columns, 5,000 lines take about 14 MB.
const SCROLLBACK: usize = 5_000;
/// Height of the strip above the grid.
const HEADER: f32 = 32.0;
/// Space between the panel's edges and the grid.
const PAD: Vec2 = vec2(10.0, 6.0);
/// How long a hung-up session gets before what is left of it is killed.
const GRACE: Duration = Duration::from_secs(2);
/// Height of the "shell ended · Restart" bar.
const ENDED_BAR: f32 = 34.0;
/// Behind the header strip: a step up from the grid.
const HEADER_BG: Color32 = theme::SIDE;
/// The font family the grid is drawn in: the app's mono family without the fonts in
/// [`ICON_FONTS`], followed by system fonts found for characters it lacks (✓, CJK, a prompt's Nerd
/// Font symbols…).
const FAMILY: &str = "llm-panel-terminal";
/// Icon fonts of the app's mono family, left out of the grid's: their private-use characters would
/// turn the Nerd Font symbols in prompts into unrelated icons.
const ICON_FONTS: [&str; 2] = ["phosphor", "emoji-icon-font"];

/// Finds a system font for a character the grid's fonts lack. Asked by egui at most once per
/// character; answers for the grid's family only.
fn system_font(req: &egui::FallbackRequest<'_>) -> Option<egui::FontInsert> {
    if !matches!(req.family, FontFamily::Name(n) if &**n == FAMILY) {
        return None;
    }
    let (name, bytes, index) = os::system_font_for(req.cluster.chars().next()?)?;
    let mut data = egui::FontData::from_static(bytes);
    data.index = index;
    Some(egui::FontInsert { name, data, families: vec![] })
}

/// Phosphor icons this panel adds to the shared set.
mod ic {
    pub const OPEN_OUT: &str = "\u{E5DE}"; // arrow-square-out
}

// ======================================================================= colours

/// The 16 ANSI colours, tuned to the app: red, green and yellow are the theme's ERR, OK and WARN,
/// magenta its rose, bright black its faint text and bright white its strong text.
const ANSI: [Color32; 16] = [
    Color32::from_rgb(0x2a, 0x30, 0x3e), // black: the raised surface, so it stays visible
    theme::ERR,
    theme::OK,
    theme::WARN,
    Color32::from_rgb(0x82, 0xa6, 0xec), // blue
    theme::ROSE,
    Color32::from_rgb(0x6c, 0xc4, 0xcf), // cyan
    Color32::from_rgb(0xc3, 0xc9, 0xd6), // white
    theme::FAINT,                        // bright black
    Color32::from_rgb(0xf2, 0x8e, 0x99),
    Color32::from_rgb(0x84, 0xda, 0xad),
    Color32::from_rgb(0xf6, 0xd6, 0x94),
    Color32::from_rgb(0xa6, 0xc0, 0xf5),
    Color32::from_rgb(0xf0, 0xaa, 0xd1),
    Color32::from_rgb(0x92, 0xdb, 0xe3),
    theme::STRONG,
];
const FG: Color32 = theme::TEXT;
const BG: Color32 = theme::CODE;
const CURSOR: Color32 = theme::ROSE;

fn rgb32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

/// The xterm 256-colour palette, with the app's 16 first.
fn indexed(i: u8) -> Color32 {
    match i {
        0..=15 => ANSI[i as usize],
        16..=231 => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        _ => {
            let g = 8 + (i - 232) * 10;
            Color32::from_rgb(g, g, g)
        }
    }
}

/// Faint text: the colour sunk towards the background.
fn dim(c: Color32) -> Color32 {
    theme::mix(c, BG, 0.4)
}

/// A named colour, or the one a program set for it (OSC 4, 10, 11).
fn named(n: NamedColor, colors: &Colors) -> Color32 {
    let i = n as usize;
    if let Some(c) = colors[i] {
        return rgb32(c);
    }
    match i {
        0..=15 => ANSI[i],
        256 => FG,
        257 => BG,
        258 => CURSOR,
        259..=266 => dim(ANSI[i - 259]),
        267 => theme::STRONG,
        268 => dim(FG),
        _ => FG,
    }
}

/// A cell's text and background colours. Bold text gets the bright colour (the mono font has one
/// weight), dim text a fainter one.
fn cell_colors(cell: &Cell, colors: &Colors) -> (Color32, Color32) {
    let f = cell.flags;
    let (bold, faint) = (f.contains(Flags::BOLD), f.contains(Flags::DIM));
    let mut fg = match cell.fg {
        AnsiColor::Spec(c) => rgb32(c),
        AnsiColor::Named(n) => named(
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
            colors[i as usize].map(rgb32).unwrap_or_else(|| indexed(i))
        }
    };
    if faint && !matches!(cell.fg, AnsiColor::Named(_)) {
        fg = dim(fg);
    }
    let mut bg = match cell.bg {
        AnsiColor::Spec(c) => rgb32(c),
        AnsiColor::Named(n) => named(n, colors),
        AnsiColor::Indexed(i) => colors[i as usize].map(rgb32).unwrap_or_else(|| indexed(i)),
    };
    if f.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
    }
    if f.contains(Flags::HIDDEN) {
        fg = bg;
    }
    (fg, bg)
}

/// The colour a program asks about (OSC 4, 10, 11, 12), as the panel draws it.
fn color_of(index: usize) -> Rgb {
    let c = match index {
        0..=255 => indexed(index as u8),
        257 => BG,
        258 => CURSOR,
        _ => FG,
    };
    Rgb { r: c.r(), g: c.g(), b: c.b() }
}

// ======================================================================= a shell on its PTY

/// What the PTY thread and the panel share.
struct Shared {
    /// Writes to the PTY. Set before the PTY thread starts, so the listener always has it.
    tx: OnceLock<EventLoopSender>,
    size: Mutex<WindowSize>,
    /// Why the shell is gone, once it is ("exit 0", "signal 9").
    ended: Mutex<Option<String>>,
    /// Text a program asked to copy (OSC 52), for the next frame.
    copy: Mutex<Option<String>>,
    /// The egui pass the panel was last drawn in: output repaints at once while it shows.
    shown: AtomicU64,
}

/// Alacritty's events, on the PTY thread.
#[derive(Clone)]
struct Listener {
    ctx: egui::Context,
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
            TermEvent::ColorRequest(i, reply) => self.write(reply(color_of(i)).into_bytes()),
            TermEvent::TextAreaSizeRequest(reply) => {
                let size = *self.shared.size.lock().unwrap();
                self.write(reply(size).into_bytes());
            }
            TermEvent::ClipboardStore(_, text) => *self.shared.copy.lock().unwrap() = Some(text),
            TermEvent::ChildExit(status) => {
                self.shared.ended.lock().unwrap().get_or_insert_with(|| os::describe_exit(status));
            }
            TermEvent::Exit => {
                self.shared.ended.lock().unwrap().get_or_insert_with(|| "ended".into());
            }
            _ => {}
        }
        // while the panel is hidden, output repaints at most twice a second (enough for the
        // screen to see busy() change)
        let now = self.ctx.cumulative_pass_nr();
        if now.saturating_sub(self.shared.shown.load(Ordering::Relaxed)) <= 1 {
            self.ctx.request_repaint();
        } else {
            self.ctx.request_repaint_after(Duration::from_millis(500));
        }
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

fn window_size(cols: usize, lines: usize, cell: Vec2) -> WindowSize {
    WindowSize { num_lines: lines as u16, num_cols: cols as u16, cell_width: cell.x.round() as u16, cell_height: cell.y.round() as u16 }
}

/// A shell on its PTY: Alacritty's grid, the PTY thread that feeds it, and the process.
struct Shell {
    term: Arc<FairMutex<Term<Listener>>>,
    tx: EventLoopSender,
    shared: Arc<Shared>,
    child: os::Child,
    io: Option<JoinHandle<(EventLoop<tty::Pty, Listener>, LoopState)>>,
    dir: PathBuf,
    /// The shell's name, e.g. `fish`.
    name: String,
    /// Columns and lines.
    size: (usize, usize),
}

impl Shell {
    /// Starts `program` in `dir` on a `cols` × `lines` PTY.
    fn start(ctx: &egui::Context, program: &str, dir: &Path, cols: usize, lines: usize, cell: Vec2) -> Result<Shell, String> {
        let size = window_size(cols, lines, cell);
        let shared = Arc::new(Shared {
            tx: OnceLock::new(),
            size: Mutex::new(size),
            ended: Mutex::new(None),
            copy: Mutex::new(None),
            shown: AtomicU64::new(ctx.cumulative_pass_nr()),
        });
        let listener = Listener { ctx: ctx.clone(), shared: shared.clone() };
        let (pty, child) = os::spawn(program, dir, size).map_err(|e| format!("Couldn't start {program}: {e}"))?;
        let config = TermConfig { scrolling_history: SCROLLBACK, ..TermConfig::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &Size(cols, lines), listener.clone())));
        let io = EventLoop::new(term.clone(), listener, pty, true, false).map_err(|e| format!("Couldn't start the terminal: {e}"))?;
        let tx = io.channel();
        let _ = shared.tx.set(tx.clone());
        let io = io.spawn();
        let name = Path::new(program).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| program.to_string());
        Ok(Shell { term, tx, shared, child, io: Some(io), dir: dir.to_path_buf(), name, size: (cols, lines) })
    }

    fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.tx.send(Msg::Input(Cow::Owned(bytes)));
        }
    }

    fn resize(&mut self, cols: usize, lines: usize, cell: Vec2) {
        if self.size == (cols, lines) {
            return;
        }
        self.size = (cols, lines);
        let ws = window_size(cols, lines, cell);
        *self.shared.size.lock().unwrap() = ws;
        self.term.lock().resize(Size(cols, lines));
        let _ = self.tx.send(Msg::Resize(ws));
    }

    /// Why the shell is gone, if it is.
    fn ended(&self) -> Option<String> {
        self.shared.ended.lock().unwrap().clone()
    }

    /// A command runs in the foreground: the shell isn't waiting at its prompt.
    fn busy(&self) -> bool {
        self.ended().is_none() && self.child.busy()
    }

    /// Hangs the session up, kills what is left after [`GRACE`], and stops the PTY thread.
    fn stop(&mut self) {
        let Some(io) = self.io.take() else { return };
        self.child.end(GRACE);
        let _ = self.tx.send(Msg::Shutdown);
        // dropping the PTY reaps the shell
        let _ = io.join();
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.stop();
    }
}

// ======================================================================= the panel

/// What the panel asks of the screen.
pub enum TermOut {
    Hide,
    /// Save this as the open project's Run command.
    SaveRunCommand(String),
    #[allow(dead_code)] // part of the screen's contract; nothing toasts good news yet
    Toast(String),
    ToastErr(String),
}

#[derive(Clone, PartialEq)]
struct Metrics {
    size: f32,
    ppp: f32,
    font: FontId,
    /// One cell, in points.
    cell: Vec2,
}

/// A run of one-cell characters of one colour, drawn as one piece of text.
struct Run {
    row: usize,
    col: usize,
    len: usize,
    text: String,
    fg: Color32,
    last: char,
}

/// Characters JetBrains Mono joins into ligatures (`->` becomes an arrow, `!=` a sign, `0x` gets a
/// small x): a run breaks between two of them, so the grid shows what programs printed, as the
/// user's own terminal does.
fn joins(prev: char, c: char) -> bool {
    (prev.is_ascii_punctuation() && c.is_ascii_punctuation()) || (prev == '0' && c == 'x') || (prev == 'w' && c == 'w')
}

/// The dots of a braille character (spinners, graphs), drawn rather than taken from a font: the
/// app's fonts have none, and drawn dots fill the cell like the other cells' glyphs.
fn braille_dots(c: char, cell: Rect) -> impl Iterator<Item = Pos2> {
    let bits = (c as u32).wrapping_sub(0x2800);
    // dots 1-8: column 0 holds 1, 2, 3, 7; column 1 holds 4, 5, 6, 8
    const AT: [(f32, f32); 8] = [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (1.0, 0.0), (1.0, 1.0), (1.0, 2.0), (0.0, 3.0), (1.0, 3.0)];
    (0..8).filter(move |i| bits & (1 << i) != 0).map(move |i| {
        let (col, row) = AT[i];
        pos2(cell.left() + cell.width() * (0.3 + 0.4 * col), cell.top() + cell.height() * (0.16 + 0.225 * row))
    })
}

/// The terminal panel: a header strip (Run, the system terminal, Restart, Hide) over the shell's
/// grid.
pub struct TerminalPanel {
    ctx: egui::Context,
    id: Id,
    /// The open project: the shell starts there (in the home folder without one).
    dir: Option<PathBuf>,
    shell: Option<Shell>,
    /// Why the shell couldn't start (shown with Restart).
    failed: Option<String>,
    /// Shells ending on threads of their own (Restart, another project), joined on shutdown.
    ending: Vec<JoinHandle<()>>,
    run_cmd: Option<String>,
    /// The Run command being typed in the header, while that field is open.
    editing: Option<String>,
    focus_editor: bool,
    editor_focused: bool,
    focused: bool,
    want_focus: bool,
    /// Typed before the shell was there: sent once it starts.
    pending: Vec<u8>,
    activity: u64,
    /// An Alt+key whose text is on its way: it goes out as Esc and the text.
    alt_pending: bool,
    scroll_acc: f32,
    metrics: Option<Metrics>,
    /// The egui pass the grid's font family was last asked for in.
    fonts_asked: Option<u64>,
    /// The egui pass the panel was last shown in.
    shown_pass: Option<u64>,
    /// The shell to start instead of the user's (tests).
    program: Option<String>,
    /// Whether a character is one cell wide in the mono font (so it can join a run of text).
    glyphs: HashMap<char, bool>,
    /// For programs that ask for mouse events: the cell last reported, and the button held.
    mouse_cell: Option<(usize, usize)>,
    mouse_down: Option<u8>,
}

impl TerminalPanel {
    /// A panel with no shell yet: the shell starts the first time the panel shows.
    pub fn new(ctx: egui::Context) -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        TerminalPanel {
            ctx,
            id: Id::unique(("llm-panel-terminal", N.fetch_add(1, Ordering::Relaxed))),
            dir: None,
            shell: None,
            failed: None,
            ending: vec![],
            run_cmd: None,
            editing: None,
            focus_editor: false,
            editor_focused: false,
            focused: false,
            want_focus: false,
            pending: vec![],
            activity: 0,
            alt_pending: false,
            scroll_acc: 0.0,
            metrics: None,
            fonts_asked: None,
            shown_pass: None,
            program: None,
            glyphs: HashMap::new(),
            mouse_cell: None,
            mouse_down: None,
        }
    }

    /// The open project. The shell starts there the next time the panel shows; a shell running
    /// in another folder is ended (on a thread of its own).
    pub fn set_project(&mut self, dir: Option<&str>) {
        let dir = dir.map(PathBuf::from);
        if dir == self.dir {
            return;
        }
        self.dir = dir;
        self.editing = None;
        self.failed = None;
        self.pending.clear();
        let folder = self.folder();
        if let Some(sh) = self.shell.take_if(|sh| sh.dir != folder) {
            self.end_later(sh);
        }
    }

    /// The open project's saved Run command, if it has one.
    pub fn set_run_command(&mut self, cmd: Option<String>) {
        self.run_cmd = cmd.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    }

    /// The shell, or the Run command field, has the keyboard: the screen leaves keys (Esc
    /// included) to it. False while the panel isn't shown.
    pub fn has_focus(&self) -> bool {
        let shown = self.shown_pass.is_some_and(|p| self.ctx.cumulative_pass_nr() <= p + 1);
        shown && (self.focused || self.editor_focused)
    }

    /// Gives the shell the keyboard (the next time the panel shows).
    pub fn focus(&mut self) {
        self.want_focus = true;
    }

    /// A command runs in the shell: its foreground isn't the prompt.
    pub fn busy(&self) -> bool {
        self.shell.as_ref().is_some_and(Shell::busy)
    }

    /// Goes up by one each time Enter, a paste or Run reaches the shell (Review mode reads it).
    pub fn activity(&self) -> u64 {
        self.activity
    }

    /// Types `text` into the shell as if typed, `\r` being Enter. For the screen's test hooks.
    #[allow(dead_code)]
    pub fn send_text(&mut self, text: &str) {
        if text.contains('\r') || text.contains('\n') {
            self.activity += 1;
        }
        let bytes = text.replace('\n', "\r").into_bytes();
        match self.shell.as_ref().filter(|sh| sh.ended().is_none()) {
            Some(sh) => sh.send(bytes),
            None => self.pending.extend(bytes),
        }
    }

    /// Runs the saved Run command, as its button does. False when there is none or a command
    /// already runs.
    #[allow(dead_code)]
    pub fn run(&mut self) -> bool {
        match self.run_cmd.clone() {
            Some(cmd) if !self.busy() => {
                self.type_command(&cmd);
                true
            }
            _ => false,
        }
    }

    /// Opens the Run command field (with the saved command, or a guess), as Run does the first
    /// time. For the screen's test hooks.
    #[allow(dead_code)]
    pub fn ask_run_command(&mut self) {
        self.editing = Some(self.run_cmd.clone().unwrap_or_else(|| guess_run_command(&self.folder())));
        self.focus_editor = true;
    }

    /// Ends the shell's session (hang-up, then SIGKILL after 2 s for what is left) and waits for
    /// it. Called when the app quits; dropping the panel does the same.
    pub fn shutdown(&mut self) {
        self.shell = None;
        for h in self.ending.drain(..) {
            let _ = h.join();
        }
    }

    /// Draws the panel into all of `ui` and handles its input. `sizes` are the app's (reading,
    /// interface, small) text sizes: the grid uses the mono font at the small size.
    pub fn show(&mut self, ui: &mut Ui, sizes: (f32, f32, f32)) -> Vec<TermOut> {
        let mut out = vec![];
        self.shown_pass = Some(ui.ctx().cumulative_pass_nr());
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER));
        let body = Rect::from_min_max(pos2(rect.min.x, header.max.y), rect.max);
        let m = self.measure(ui, sizes.2);
        let cols = (((body.width() - 2.0 * PAD.x) / m.cell.x).floor() as usize).max(2);
        let lines = (((body.height() - 2.0 * PAD.y) / m.cell.y).floor() as usize).max(1);
        if self.shell.is_none() && self.failed.is_none() {
            self.start(cols, lines, m.cell);
        }
        if let Some(sh) = self.shell.as_mut() {
            sh.shared.shown.store(ui.ctx().cumulative_pass_nr(), Ordering::Relaxed);
            if sh.ended().is_none() {
                sh.resize(cols, lines, m.cell);
            }
            if let Some(text) = sh.shared.copy.lock().unwrap().take() {
                ui.ctx().copy_text(text);
            }
        }
        self.grid(ui, body, &m);
        self.header(ui, header, sizes, &mut out);
        let line = if self.focused { theme::LILAC } else { theme::BORDER };
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, line));
        out
    }

    /// The folder the shell starts in.
    fn folder(&self) -> PathBuf {
        self.dir.clone().filter(|d| d.is_dir()).unwrap_or_else(os::home)
    }

    fn start(&mut self, cols: usize, lines: usize, cell: Vec2) {
        let program = self.program.clone().unwrap_or_else(os::user_shell);
        match Shell::start(&self.ctx, &program, &self.folder(), cols, lines, cell) {
            Ok(sh) => {
                sh.send(std::mem::take(&mut self.pending));
                self.shell = Some(sh);
            }
            Err(e) => self.failed = Some(e),
        }
    }

    fn restart(&mut self) {
        if let Some(sh) = self.shell.take() {
            self.end_later(sh);
        }
        self.failed = None;
        self.want_focus = true;
    }

    /// Ends a shell on a thread of its own, so its grace period doesn't hold up the screen.
    fn end_later(&mut self, sh: Shell) {
        self.ending.retain(|h| !h.is_finished());
        // (if the thread can't start, the closure, and the shell with it, ends here)
        if let Ok(h) = std::thread::Builder::new().name("terminal-end".into()).spawn(move || drop(sh)) {
            self.ending.push(h);
        }
    }

    /// Types `cmd` at the prompt and runs it. Ctrl+U first clears anything typed there.
    fn type_command(&mut self, cmd: &str) {
        let mut bytes = vec![0x15];
        bytes.extend_from_slice(cmd.as_bytes());
        bytes.push(b'\r');
        self.activity += 1;
        self.want_focus = true;
        match self.shell.as_ref().filter(|sh| sh.ended().is_none()) {
            Some(sh) => sh.send(bytes),
            None => {
                self.pending.extend(bytes);
                if self.shell.is_some() || self.failed.is_some() {
                    self.restart();
                }
            }
        }
    }

    fn measure(&mut self, ui: &Ui, size: f32) -> Metrics {
        let ppp = ui.ctx().pixels_per_point();
        let font = self.grid_font(ui.ctx(), size);
        if let Some(m) = self.metrics.as_ref().filter(|m| m.size == size && m.ppp == ppp && m.font == font) {
            return m.clone();
        }
        let (w, h) = ui.ctx().fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        // whole pixels per line, so rows of background meet without seams
        let h = ((h * ppp).round() / ppp).max(1.0);
        let m = Metrics { size, ppp, font, cell: vec2(w.max(1.0), h) };
        self.metrics = Some(m.clone());
        self.glyphs.clear();
        m
    }

    /// The grid's font: the app's mono family without its icon font, and with the system's fonts
    /// for the characters it lacks (see [`FAMILY`]). Until that family is installed (the pass after
    /// it is asked for, and again if the app reinstalls its fonts), the app's mono family.
    fn grid_font(&mut self, ctx: &egui::Context, size: f32) -> FontId {
        let family = FontFamily::Name(FAMILY.into());
        if ctx.fonts(|f| f.definitions().families.contains_key(&family)) {
            return FontId::new(size, family);
        }
        let pass = ctx.cumulative_pass_nr();
        if self.fonts_asked.is_none_or(|p| pass > p + 1) {
            self.fonts_asked = Some(pass);
            let mut defs = ctx.fonts(|f| f.definitions().clone());
            let mono = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
            defs.families.insert(family, mono.into_iter().filter(|n| !ICON_FONTS.contains(&n.as_str())).collect());
            ctx.set_fonts(defs);
            let key = Id::unique("llm-panel-terminal-font-provider");
            if !ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false) {
                ctx.data_mut(|d| d.insert_temp(key, true));
                ctx.add_font_provider(Arc::new(system_font));
            }
        }
        FontId::monospace(size)
    }

    /// The character is one cell wide in the mono font, so it can join a run of text.
    fn fits(&mut self, ui: &Ui, m: &Metrics, c: char) -> bool {
        if c.is_ascii_graphic() {
            return true;
        }
        *self.glyphs.entry(c).or_insert_with(|| ui.ctx().fonts_mut(|f| (f.glyph_width(&m.font, c) - m.cell.x).abs() < 0.01))
    }

    // ------------------------------------------------------------ header

    fn header(&mut self, ui: &mut Ui, rect: Rect, sizes: (f32, f32, f32), out: &mut Vec<TermOut>) {
        let small = sizes.2;
        ui.painter().rect_filled(rect, 0.0, HEADER_BG);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::mix(theme::BORDER, BG, 0.35)));
        let inner = rect.shrink2(vec2(8.0, 0.0));
        // the right side first, so the left knows how much room is left
        let mut right = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
        right.spacing_mut().item_spacing.x = 2.0;
        if theme::icon_btn(&mut right, icon::DOWN, 26.0).on_hover_text("Hide the terminal (Ctrl+`)").clicked() {
            out.push(TermOut::Hide);
        }
        if theme::icon_btn(&mut right, icon::RETRY, 26.0).on_hover_text("Restart the shell").clicked() {
            self.restart();
        }
        if theme::icon_btn(&mut right, ic::OPEN_OUT, 26.0).on_hover_text("Open this folder in the system terminal").clicked()
            && let Err(e) = os::open_system_terminal(&self.folder())
        {
            out.push(TermOut::ToastErr(e));
        }
        right.add_space(6.0);
        let (sep, _) = right.allocate_exact_size(vec2(1.0, 16.0), Sense::hover());
        right.painter().rect_filled(sep, 0.0, theme::BORDER_STRONG);
        right.add_space(6.0);
        self.run_controls(&mut right, small, out);
        let used = right.min_rect().width();

        let left_rect = Rect::from_min_max(inner.min, pos2((inner.max.x - used - 12.0).max(inner.min.x), inner.max.y));
        let mut left = ui.new_child(UiBuilder::new().max_rect(left_rect).layout(Layout::left_to_right(Align::Center)));
        left.spacing_mut().item_spacing.x = 7.0;
        left.add(Label::new(RichText::new(icon::TERMINAL).size(small + 2.0).color(theme::MUTED)).selectable(false));
        left.add(Label::new(RichText::new("Terminal").font(theme::semibold(small)).color(theme::TEXT)).selectable(false));
        let name = self.shell.as_ref().map(|sh| sh.name.clone()).unwrap_or_else(|| {
            let s = os::user_shell();
            Path::new(&s).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(s)
        });
        let place = format!("{name} · {}", tilde(&self.shell.as_ref().map(|sh| sh.dir.clone()).unwrap_or_else(|| self.folder())));
        let g = theme::elided(&left, &place, FontId::proportional(small), theme::FAINT, left.available_width().max(0.0));
        let (r, _) = left.allocate_exact_size(g.size(), Sense::hover());
        left.painter().galley(r.min, g, theme::FAINT);
    }

    /// Run (or Stop while something runs), the Run command field, and its edit button. Laid out
    /// right to left.
    fn run_controls(&mut self, ui: &mut Ui, small: f32, out: &mut Vec<TermOut>) {
        if let Some(mut text) = self.editing.take() {
            let close = theme::icon_btn(ui, icon::CLOSE, 24.0).on_hover_text("Cancel");
            let run = theme::flat_btn(ui, "Run", small, 24.0, !text.trim().is_empty(), false);
            // (as tall as its text: it sits in the header's row)
            let resp = ui
                .scope(|ui| {
                    ui.spacing_mut().interact_size.y = 0.0;
                    ui.add(
                        egui::TextEdit::singleline(&mut text)
                            .id(self.id.with("run-command"))
                            .font(FontId::monospace(small))
                            .desired_width(240.0)
                            .hint_text("Command to run, e.g. cargo run")
                            .margin(vec2(8.0, 4.0)),
                    )
                })
                .inner;
            if std::mem::take(&mut self.focus_editor) {
                resp.request_focus();
            }
            self.editor_focused = resp.has_focus();
            let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
            if close.clicked() || (resp.lost_focus() && esc) {
                self.editor_focused = false;
                return;
            }
            if (run.clicked() || (resp.lost_focus() && enter)) && !text.trim().is_empty() {
                let cmd = text.trim().to_string();
                self.run_cmd = Some(cmd.clone());
                self.editor_focused = false;
                out.push(TermOut::SaveRunCommand(cmd.clone()));
                self.type_command(&cmd);
                return;
            }
            self.editing = Some(text);
            return;
        }
        self.editor_focused = false;
        if self.busy() {
            if chip(ui, icon::STOP, "Stop", false, theme::ERR, small).on_hover_text("Stop what's running (Ctrl+C)").clicked()
                && let Some(sh) = &self.shell
            {
                sh.send(vec![0x03]);
            }
            return;
        }
        match self.run_cmd.clone() {
            Some(cmd) => {
                if theme::icon_btn(ui, icon::EDIT, 24.0).on_hover_text("Change the Run command").clicked() {
                    self.editing = Some(cmd.clone());
                    self.focus_editor = true;
                }
                if chip(ui, icon::PLAY, &cmd, true, theme::OK, small).on_hover_text(format!("Run {cmd} in this terminal")).clicked() {
                    self.type_command(&cmd);
                }
            }
            None => {
                if chip(ui, icon::PLAY, "Run", false, theme::OK, small).on_hover_text("Run the project. You choose the command the first time.").clicked() {
                    self.editing = Some(guess_run_command(&self.folder()));
                    self.focus_editor = true;
                }
            }
        }
    }

    // ------------------------------------------------------------ grid

    fn grid(&mut self, ui: &mut Ui, body: Rect, m: &Metrics) {
        ui.painter().rect_filled(body, 0.0, BG);
        let resp = ui.interact(body, self.id, Sense::click_and_drag());
        if std::mem::take(&mut self.want_focus) {
            ui.memory_mut(|mem| mem.request_focus(self.id));
        }
        if resp.clicked() || resp.drag_started() || resp.secondary_clicked() || resp.middle_clicked() {
            resp.request_focus();
        }
        let focused = ui.memory(|mem| mem.has_focus(self.id));
        if focused {
            // Tab, arrows and Esc are the shell's, not egui's focus keys
            let filter = EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|mem| mem.set_focus_lock_filter(self.id, filter));
        }
        let Some(sh) = self.shell.as_ref() else {
            self.focused = focused;
            if let Some(why) = self.failed.clone() {
                self.ended_line(ui, body, &why);
            }
            return;
        };
        let term = sh.term.clone();
        let ended = sh.ended();
        let alive = ended.is_none();
        let mut origin = body.min + PAD;
        let mut bytes = vec![];
        {
            let mut term = term.lock();
            if !alive {
                // the "shell ended" bar takes the bottom: the last lines move up above it
                let rows = (term.grid().cursor.point.line.0 + term.grid().display_offset() as i32 + 1).max(0) as f32;
                origin.y -= (origin.y + rows * m.cell.y - (body.bottom() - ENDED_BAR)).max(0.0);
            }
            term.is_focused = focused;
            if alive && focused != self.focused && term.mode().contains(TermMode::FOCUS_IN_OUT) {
                bytes.extend_from_slice(if focused { b"\x1b[I" } else { b"\x1b[O" });
            }
            if alive {
                if focused {
                    self.keys(ui, &mut term, &mut bytes);
                }
                self.mouse(ui, &resp, body, origin, m, &mut term, &mut bytes);
            }
            self.paint(ui, body, origin, m, &term, focused, alive);
        }
        self.focused = focused;
        if let Some(sh) = self.shell.as_ref() {
            sh.send(bytes);
        }
        if let Some(why) = ended {
            self.ended_line(ui, body, &format!("The shell ended ({why})"));
        }
    }

    /// The frame's keys and clipboard events, as bytes for the shell.
    fn keys(&mut self, ui: &Ui, term: &mut Term<Listener>, bytes: &mut Vec<u8>) {
        let events = ui.input(|i| i.events.clone());
        let mode = *term.mode();
        let before = bytes.len();
        for e in events {
            match e {
                Event::Text(t) => {
                    if std::mem::take(&mut self.alt_pending) {
                        bytes.push(0x1b);
                    }
                    bytes.extend_from_slice(t.as_bytes());
                }
                Event::Ime(egui::ImeEvent::Commit(t)) => bytes.extend_from_slice(t.as_bytes()),
                Event::Paste(t) => {
                    bytes.extend(paste_bytes(&t, mode.contains(TermMode::BRACKETED_PASTE)));
                    self.activity += 1;
                }
                // egui reports Ctrl+C and Ctrl+X as copy and cut
                Event::Copy => bytes.push(0x03),
                Event::Cut => bytes.push(0x18),
                Event::Key { key, pressed: true, modifiers: mods, .. } => {
                    self.alt_pending = false;
                    // the screen's own toggle
                    if key == Key::Backtick && mods.ctrl {
                        continue;
                    }
                    if mods.ctrl && mods.shift && !mods.alt && matches!(key, Key::C | Key::V) {
                        if key == Key::C {
                            if let Some(t) = term.selection_to_string().filter(|t| !t.is_empty()) {
                                ui.ctx().copy_text(t);
                            }
                        } else {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        }
                        continue;
                    }
                    if mods.shift && !mods.ctrl && !mods.alt && matches!(key, Key::PageUp | Key::PageDown | Key::Insert) {
                        match key {
                            Key::PageUp => term.scroll_display(Scroll::PageUp),
                            Key::PageDown => term.scroll_display(Scroll::PageDown),
                            _ => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste),
                        }
                        continue;
                    }
                    match key_bytes(key, mods, mode.contains(TermMode::APP_CURSOR)) {
                        Some(b) => {
                            if key == Key::Enter {
                                self.activity += 1;
                            }
                            bytes.extend(b);
                        }
                        // its text comes as a text event: with Alt, Esc goes first
                        None => self.alt_pending = mods.alt && !mods.ctrl,
                    }
                }
                _ => {}
            }
        }
        // typing brings the view back to the prompt
        if bytes.len() > before {
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        // the keys were the shell's: nothing after the panel acts on them too (egui's Ctrl+-
        // zoom, the screen's shortcuts); Ctrl+` stays for the screen
        ui.ctx().input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Key { key: Key::Backtick, modifiers, .. } if modifiers.ctrl => true,
                Event::Key { pressed, .. } => !pressed,
                Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(_) => false,
                _ => true,
            })
        });
    }

    /// The wheel, selection, and the mouse events programs ask for. Shift held, or a program
    /// that doesn't ask, gets selection instead.
    #[allow(clippy::too_many_arguments)]
    fn mouse(&mut self, ui: &Ui, resp: &egui::Response, body: Rect, origin: Pos2, m: &Metrics, term: &mut Term<Listener>, bytes: &mut Vec<u8>) {
        let mode = *term.mode();
        let mods = ui.input(|i| i.modifiers);
        let report = mode.intersects(TermMode::MOUSE_MODE) && !mods.shift;
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        let (cols, lines) = (term.columns(), term.screen_lines());
        let cell_at = |p: Pos2| -> (usize, usize, Side) {
            let x = (p.x - origin.x) / m.cell.x;
            let y = (p.y - origin.y) / m.cell.y;
            let col = (x.floor().max(0.0) as usize).min(cols - 1);
            let row = (y.floor().max(0.0) as usize).min(lines - 1);
            (col, row, if x - x.floor() < 0.5 { Side::Left } else { Side::Right })
        };

        if resp.hovered() {
            // in lines; Ctrl+wheel is left to the app (zoom)
            let dy: f32 = ui.input(|i| {
                i.events
                    .iter()
                    .map(|e| match e {
                        Event::MouseWheel { unit, delta, modifiers, .. } if !modifiers.ctrl => match unit {
                            MouseWheelUnit::Point => delta.y / m.cell.y,
                            MouseWheelUnit::Line => delta.y * 3.0,
                            MouseWheelUnit::Page => delta.y * lines as f32,
                        },
                        _ => 0.0,
                    })
                    .sum()
            });
            if dy != 0.0 {
                self.scroll_acc += dy;
                let n = self.scroll_acc.trunc() as i32;
                self.scroll_acc -= n as f32;
                if n != 0 {
                    if report {
                        let (col, row, _) = cell_at(ui.input(|i| i.pointer.hover_pos()).unwrap_or(origin));
                        for _ in 0..n.abs() {
                            bytes.extend(mouse_report(sgr, if n > 0 { 64 } else { 65 }, col, row, true, mods));
                        }
                    } else if mode.contains(TermMode::ALT_SCREEN) {
                        // full-screen programs (less, man) scroll with arrow keys
                        if mode.contains(TermMode::ALTERNATE_SCROLL) {
                            let end = if n > 0 { 'A' } else { 'B' };
                            let seq = if mode.contains(TermMode::APP_CURSOR) { format!("\x1bO{end}") } else { format!("\x1b[{end}") };
                            for _ in 0..n.abs() {
                                bytes.extend_from_slice(seq.as_bytes());
                            }
                        }
                    } else {
                        term.scroll_display(Scroll::Delta(n));
                    }
                }
                // not for a scroll area around the panel
                ui.ctx().input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            }
        }

        if report {
            let events = ui.input(|i| i.events.clone());
            for e in events {
                match e {
                    Event::PointerButton { pos, button, pressed, .. } if body.contains(pos) || (!pressed && self.mouse_down.is_some()) => {
                        let b = match button {
                            PointerButton::Primary => 0,
                            PointerButton::Middle => 1,
                            PointerButton::Secondary => 2,
                            _ => continue,
                        };
                        let (col, row, _) = cell_at(pos);
                        bytes.extend(mouse_report(sgr, b, col, row, pressed, mods));
                        self.mouse_down = pressed.then_some(b);
                        self.mouse_cell = Some((col, row));
                    }
                    Event::PointerMoved(pos) if body.contains(pos) => {
                        let (col, row, _) = cell_at(pos);
                        if self.mouse_cell == Some((col, row)) {
                            continue;
                        }
                        self.mouse_cell = Some((col, row));
                        let motion = match self.mouse_down {
                            Some(b) if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => Some(b + 32),
                            None if mode.contains(TermMode::MOUSE_MOTION) => Some(3 + 32),
                            _ => None,
                        };
                        if let Some(b) = motion {
                            bytes.extend(mouse_report(sgr, b, col, row, true, mods));
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        self.mouse_down = None;

        let point_at = |p: Pos2, term: &Term<Listener>| -> (Point, Side) {
            let (col, row, side) = cell_at(p);
            (aterm::viewport_to_point(term.grid().display_offset(), Point::new(row, Column(col))), side)
        };
        let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else { return };
        if resp.triple_clicked() {
            let (p, side) = point_at(pos, term);
            term.selection = Some(Selection::new(SelectionType::Lines, p, side));
        } else if resp.double_clicked() {
            let (p, side) = point_at(pos, term);
            term.selection = Some(Selection::new(SelectionType::Semantic, p, side));
        } else if resp.drag_started_by(PointerButton::Primary) {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
            let (p, side) = point_at(start, term);
            let mut s = Selection::new(SelectionType::Simple, p, side);
            let (p, side) = point_at(pos, term);
            s.update(p, side);
            term.selection = Some(s);
        } else if resp.dragged_by(PointerButton::Primary) {
            // past the top or bottom edge, the view scrolls along
            if pos.y < body.top() {
                term.scroll_display(Scroll::Delta(1));
                ui.ctx().request_repaint_after(Duration::from_millis(40));
            } else if pos.y > body.bottom() {
                term.scroll_display(Scroll::Delta(-1));
                ui.ctx().request_repaint_after(Duration::from_millis(40));
            }
            let (p, side) = point_at(pos, term);
            if let Some(s) = term.selection.as_mut() {
                s.update(p, side);
            }
        } else if resp.clicked() {
            term.selection = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&mut self, ui: &Ui, body: Rect, origin: Pos2, m: &Metrics, term: &Term<Listener>, focused: bool, alive: bool) {
        let painter = ui.painter_at(body);
        let (cw, ch) = (m.cell.x, m.cell.y);
        let RenderableContent { display_iter, selection, cursor, display_offset, colors, .. } = term.renderable_content();
        let off = display_offset as i32;
        let sel_bg = theme::mix(BG, theme::ROSE, 0.34);
        let mut bgs: Vec<(Rect, Color32)> = vec![];
        let mut runs: Vec<Run> = vec![];
        let mut singles: Vec<(Rect, String, Color32)> = vec![];
        let mut lines: Vec<(f32, f32, f32, Color32)> = vec![];
        let mut dots: Vec<(Pos2, Color32)> = vec![];
        for ind in display_iter {
            let cell = ind.cell;
            let f = cell.flags;
            if f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let Ok(row) = usize::try_from(ind.point.line.0 + off) else { continue };
            let col = ind.point.column.0;
            let width = if f.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };
            let (fg, mut bg) = cell_colors(cell, colors);
            if selection.is_some_and(|s| s.contains(ind.point)) {
                bg = sel_bg;
            }
            let (x, y) = (origin.x + col as f32 * cw, origin.y + row as f32 * ch);
            if bg != BG {
                let r = Rect::from_min_size(pos2(x, y), vec2(cw * width, ch));
                match bgs.last_mut() {
                    Some((last, c)) if *c == bg && last.min.y == r.min.y && (last.max.x - r.min.x).abs() < 0.5 => last.max.x = r.max.x,
                    _ => bgs.push((r, bg)),
                }
            }
            if f.intersects(Flags::ALL_UNDERLINES) {
                lines.push((x, x + cw * width, y + ch - 2.0, fg));
            }
            if f.contains(Flags::STRIKEOUT) {
                lines.push((x, x + cw * width, y + (ch * 0.55).round(), fg));
            }
            let c = cell.c;
            let zw = cell.zerowidth();
            if zw.is_none() && matches!(c, ' ' | '\t' | '\0') {
                // spaces join the run they are in: fewer, longer pieces of text
                if let Some(r) = runs.last_mut().filter(|r| r.row == row && r.col + r.len == col) {
                    r.text.push(' ');
                    r.len += 1;
                    r.last = ' ';
                }
                continue;
            }
            if ('\u{2801}'..='\u{28FF}').contains(&c) {
                let cell = Rect::from_min_size(pos2(x, y), vec2(cw, ch));
                dots.extend(braille_dots(c, cell).map(|p| (p, fg)));
                continue;
            }
            if width == 1.0 && zw.is_none() && self.fits(ui, m, c) {
                match runs.last_mut() {
                    Some(r) if r.row == row && r.col + r.len == col && r.fg == fg && !joins(r.last, c) => {
                        r.text.push(c);
                        r.len += 1;
                        r.last = c;
                    }
                    _ => runs.push(Run { row, col, len: 1, text: c.to_string(), fg, last: c }),
                }
            } else {
                // wide characters, combining marks and glyphs from other fonts: each centred in
                // its own cells, so the grid stays aligned
                let mut s = c.to_string();
                s.extend(zw.into_iter().flatten());
                singles.push((Rect::from_min_size(pos2(x, y), vec2(cw * width, ch)), s, fg));
            }
        }
        for (r, c) in bgs {
            painter.rect_filled(r, 0.0, c);
        }
        for r in runs {
            let text = r.text.trim_end();
            if !text.is_empty() {
                painter.text(pos2(origin.x + r.col as f32 * cw, origin.y + r.row as f32 * ch), Align2::LEFT_TOP, text, m.font.clone(), r.fg);
            }
        }
        for (r, s, c) in singles {
            painter.text(r.center(), Align2::CENTER_CENTER, s, m.font.clone(), c);
        }
        for (x0, x1, y, c) in lines {
            painter.hline(x0..=x1, y + 0.5, Stroke::new(1.0, c));
        }
        let dot = (cw * 0.16).clamp(1.0, 3.0);
        for (p, c) in dots {
            painter.circle_filled(p, dot, c);
        }

        // the cursor: a rose block while the shell has the keyboard, an outline otherwise
        let row = usize::try_from(cursor.point.line.0 + off).ok().filter(|r| *r < term.screen_lines());
        if let Some(row) = row.filter(|_| alive && cursor.shape != CursorShape::Hidden) {
            let cell = &term.grid()[cursor.point];
            let w = if cell.flags.contains(Flags::WIDE_CHAR) { 2.0 } else { 1.0 };
            let r = Rect::from_min_size(pos2(origin.x + cursor.point.column.0 as f32 * cw, origin.y + row as f32 * ch), vec2(cw * w, ch));
            let outline = |p: &egui::Painter| {
                p.rect_stroke(r, CornerRadius::same(1), Stroke::new(1.0, CURSOR), StrokeKind::Inside);
            };
            if !focused {
                outline(&painter);
            } else {
                match cursor.shape {
                    CursorShape::Beam => {
                        painter.rect_filled(Rect::from_min_size(r.min, vec2(2.0, ch)), 0.0, CURSOR);
                    }
                    CursorShape::Underline => {
                        painter.rect_filled(Rect::from_min_max(pos2(r.min.x, r.max.y - 2.0), r.max), 0.0, CURSOR);
                    }
                    CursorShape::HollowBlock => outline(&painter),
                    _ => {
                        painter.rect_filled(r, CornerRadius::same(1), CURSOR);
                        if !matches!(cell.c, ' ' | '\t' | '\0') && !cell.flags.contains(Flags::HIDDEN) {
                            let mut s = cell.c.to_string();
                            s.extend(cell.zerowidth().into_iter().flatten());
                            painter.text(r.center(), Align2::CENTER_CENTER, s, m.font.clone(), BG);
                        }
                    }
                }
            }
        }

        // where the view is in the scrollback, while scrolled up
        if off > 0 {
            let history = term.grid().history_size().max(1) as f32;
            let shown = term.screen_lines() as f32;
            let h = (body.height() * shown / (history + shown)).max(18.0);
            let top = body.top() + (body.height() - h) * (1.0 - off as f32 / history);
            painter.rect_filled(Rect::from_min_size(pos2(body.right() - 6.0, top), vec2(3.0, h)), CornerRadius::same(2), theme::FAINT);
        }
    }

    /// The line at the bottom of the grid when there is no shell: why, and Restart.
    fn ended_line(&mut self, ui: &mut Ui, body: Rect, why: &str) {
        let small = self.metrics.as_ref().map(|m| m.size).unwrap_or(13.0);
        let r = Rect::from_min_max(pos2(body.left(), (body.bottom() - ENDED_BAR).max(body.top())), body.max);
        ui.painter().rect_filled(r, 0.0, BG);
        ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, theme::BORDER));
        let mut row = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(PAD.x, 0.0))).layout(Layout::left_to_right(Align::Center)));
        row.spacing_mut().item_spacing.x = 8.0;
        let g = theme::elided(&row, why, FontId::proportional(small), theme::FAINT, (row.available_width() - 90.0).max(40.0));
        let (gr, _) = row.allocate_exact_size(g.size(), Sense::hover());
        row.painter().galley(gr.min, g, theme::FAINT);
        if theme::flat_btn(&mut row, "Restart", small, 24.0, true, false).clicked() {
            self.restart();
        }
    }
}

impl Drop for TerminalPanel {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A flat button with an icon and a label: Run and Stop in the header.
fn chip(ui: &mut Ui, ic: &str, label: &str, mono: bool, tint: Color32, size: f32) -> egui::Response {
    let font = if mono { FontId::monospace(size) } else { FontId::proportional(size) };
    let g = theme::elided(ui, label, font, theme::TEXT, 220.0);
    let icon_w = size + 2.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(8.0 + icon_w + 6.0 + g.size().x + 10.0, 24.0), Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    if hot {
        p.rect_filled(rect, CornerRadius::same(theme::R), theme::HOVER);
    }
    p.text(pos2(rect.left() + 8.0 + icon_w / 2.0, rect.center().y), Align2::CENTER_CENTER, ic, FontId::proportional(size + 1.0), tint);
    let pos = pos2(rect.left() + 8.0 + icon_w + 6.0, rect.center().y - g.size().y / 2.0);
    p.galley_with_override_text_color(pos, g, if hot { theme::STRONG } else { theme::TEXT });
    resp
}

/// `p` with the home folder as `~`.
fn tilde(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    match std::env::var("HOME") {
        Ok(h) if !h.is_empty() && (s == h || s.starts_with(&format!("{h}/"))) => format!("~{}", &s[h.len()..]),
        _ => s,
    }
}

/// What Run offers the first time, guessed from the project's files.
fn guess_run_command(dir: &Path) -> String {
    let has = |f: &str| dir.join(f).is_file();
    if has("Cargo.toml") {
        return "cargo run".into();
    }
    if has("package.json") {
        let pm = if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("yarn.lock") {
            "yarn"
        } else if has("bun.lockb") || has("bun.lock") {
            "bun"
        } else {
            "npm"
        };
        let dev = std::fs::read_to_string(dir.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .is_some_and(|v| v["scripts"]["dev"].is_string());
        return match (pm, dev) {
            ("yarn", true) => "yarn dev".into(),
            ("yarn", false) => "yarn start".into(),
            (pm, true) => format!("{pm} run dev"),
            (pm, false) => format!("{pm} start"),
        };
    }
    if has("Makefile") || has("makefile") || has("GNUmakefile") {
        return "make".into();
    }
    if has("go.mod") {
        return "go run .".into();
    }
    if has("main.py") {
        return "python3 main.py".into();
    }
    String::new()
}

// ======================================================================= bytes for the shell

/// The bytes xterm sends for a key that isn't plain text. `None` for keys whose text comes as a
/// text event of its own.
fn key_bytes(key: Key, m: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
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
        Key::ArrowUp => csi('A'),
        Key::ArrowDown => csi('B'),
        Key::ArrowRight => csi('C'),
        Key::ArrowLeft => csi('D'),
        Key::Home => csi('H'),
        Key::End => csi('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => ss3('P'),
        Key::F2 => ss3('Q'),
        Key::F3 => ss3('R'),
        Key::F4 => ss3('S'),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        Key::Enter => return Some(alt(b"\r")),
        Key::Tab if m.shift => return Some(b"\x1b[Z".to_vec()),
        Key::Tab => return Some(alt(b"\t")),
        Key::Backspace if m.ctrl => return Some(alt(b"\x08")),
        Key::Backspace => return Some(alt(b"\x7f")),
        Key::Escape => return Some(b"\x1b".to_vec()),
        _ if m.ctrl => return ctrl_byte(key).map(|b| alt(&[b])),
        _ => return None,
    };
    Some(s.into_bytes())
}

/// Ctrl+key as a control character: Ctrl+A is 1 … Ctrl+Z 26, Ctrl+[ Esc, Ctrl+Space NUL.
fn ctrl_byte(key: Key) -> Option<u8> {
    const LETTERS: [Key; 26] = [
        Key::A, Key::B, Key::C, Key::D, Key::E, Key::F, Key::G, Key::H, Key::I, Key::J, Key::K, Key::L, Key::M, Key::N, Key::O, Key::P, Key::Q,
        Key::R, Key::S, Key::T, Key::U, Key::V, Key::W, Key::X, Key::Y, Key::Z,
    ];
    if let Some(i) = LETTERS.iter().position(|k| *k == key) {
        return Some(i as u8 + 1);
    }
    Some(match key {
        Key::Space | Key::Num2 => 0,
        Key::OpenBracket => 0x1b,
        Key::Backslash => 0x1c,
        Key::CloseBracket => 0x1d,
        Key::Num6 => 0x1e,
        Key::Minus | Key::Slash => 0x1f,
        _ => return None,
    })
}

/// Pasted text as the shell should get it: between bracketed-paste markers when the shell asked
/// for them (so it isn't run line by line), with any markers in the text itself taken out.
fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text.replace("\r\n", "\n");
    if bracketed {
        let clean = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        text.replace('\n', "\r").into_bytes()
    }
}

/// A mouse event for a program that asked for them: SGR's form when it asked for that, else
/// X10's (which can't say columns or rows past 222).
fn mouse_report(sgr: bool, button: u8, col: usize, row: usize, pressed: bool, m: Modifiers) -> Vec<u8> {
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

/// Opens `dir` in the system's terminal app, detached from LLM Panel.
#[allow(dead_code)]
pub fn open_system_terminal(dir: &Path) -> Result<(), String> {
    os::open_system_terminal(dir)
}

// ======================================================================= what depends on the OS

/// Everything that depends on the OS. Linux (and other Unix) here; a Windows port replaces this
/// module: ConPTY through `alacritty_terminal::tty`, and a job object where this uses sessions and
/// signals.
mod os {
    use alacritty_terminal::event::WindowSize;
    use alacritty_terminal::tty;
    use std::collections::{HashMap, HashSet};
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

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
    /// `COLORTERM`.
    pub fn spawn(program: &str, dir: &Path, size: WindowSize) -> std::io::Result<(tty::Pty, Child)> {
        let env = HashMap::from([("TERM".to_string(), "xterm-256color".to_string()), ("COLORTERM".to_string(), "truecolor".to_string())]);
        #[allow(clippy::needless_update)] // Windows has one more field
        let opts = tty::Options {
            shell: Some(tty::Shell::new(program.to_string(), vec![])),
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
        Some((format!("system:{file}#{index}"), map_file(&file)?, index))
    }

    /// The file's bytes, mapped read-only for the life of the app (once per file).
    fn map_file(path: &str) -> Option<&'static [u8]> {
        static MAPPED: std::sync::Mutex<Vec<(String, &'static [u8])>> = std::sync::Mutex::new(Vec::new());
        let mut mapped = MAPPED.lock().ok()?;
        if let Some((_, b)) = mapped.iter().find(|(p, _)| p == path) {
            return Some(b);
        }
        let file = std::fs::File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok().filter(|l| *l > 0)?;
        // SAFETY: a private read-only mapping of a file opened here; it is never unmapped, so the
        // slice below stays valid for the life of the process
        let p = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
        if p == libc::MAP_FAILED {
            return None;
        }
        // SAFETY: `p` points to `len` readable bytes (see above)
        let bytes: &'static [u8] = unsafe { std::slice::from_raw_parts(p as *const u8, len) };
        mapped.push((path.to_string(), bytes));
        Some(bytes)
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
}

// ======================================================================= tests

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::index::Line;
    use std::time::Instant;

    fn test_shell(cols: usize, lines: usize) -> Shell {
        let dir = std::env::temp_dir();
        Shell::start(&egui::Context::default(), "/bin/sh", &dir, cols, lines, vec2(8.0, 16.0)).expect("sh starts")
    }

    fn screen(sh: &Shell) -> String {
        let term = sh.term.lock();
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

    fn wait_until(mut done: impl FnMut() -> bool, secs: u64) -> bool {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(secs) {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        done()
    }

    fn prompt(sh: &Shell) -> bool {
        wait_until(|| screen(sh).contains("$ "), 10)
    }

    fn cmdline(pid: i32) -> String {
        std::fs::read(format!("/proc/{pid}/cmdline")).map(|b| String::from_utf8_lossy(&b).replace('\0', " ").trim().to_string()).unwrap_or_default()
    }

    #[test]
    fn output_reaches_the_grid() {
        let sh = test_shell(80, 24);
        assert!(prompt(&sh), "no prompt:\n{}", screen(&sh));
        // the typed line says hel''lo, so only the output says hello-42
        sh.send(b"printf 'hel''lo-%s\\n' 42\r".to_vec());
        assert!(wait_until(|| screen(&sh).contains("hello-42"), 10), "{}", screen(&sh));
    }

    #[test]
    fn a_resize_reaches_the_shell() {
        let mut sh = test_shell(80, 24);
        assert!(prompt(&sh));
        sh.resize(100, 30, vec2(8.0, 16.0));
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
        let sid = sh.child.pid;
        assert!(os::members(sid).iter().any(|m| cmdline(m.pid) == "sleep 30"));
        sh.send(vec![0x03]);
        assert!(wait_until(|| !sh.busy(), 5), "still busy after Ctrl+C");
        assert!(wait_until(|| !os::members(sid).iter().any(|m| cmdline(m.pid) == "sleep 30"), 5), "sleep still runs");
    }

    #[test]
    fn ending_the_shell_leaves_nothing_running() {
        let sh = test_shell(80, 24);
        assert!(prompt(&sh));
        sh.send(b"sleep 300 &\r".to_vec());
        sh.send(b"sleep 301\r".to_vec());
        assert!(wait_until(|| sh.busy(), 10));
        let sid = sh.child.pid;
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
        let sid = sh.child.pid;
        let t0 = Instant::now();
        drop(sh);
        assert!(os::members(sid).is_empty());
        assert!(t0.elapsed() >= GRACE, "killed before the grace period");
    }

    #[test]
    fn a_nohup_process_outlives_the_shell_as_in_any_terminal() {
        let sh = test_shell(80, 24);
        assert!(prompt(&sh));
        sh.send(b"nohup sleep 302 >/dev/null 2>&1 &\r".to_vec());
        let sid = sh.child.pid;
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
    fn keys_become_xterm_sequences() {
        let none = Modifiers::NONE;
        assert_eq!(key_bytes(Key::ArrowUp, none, false), Some(b"\x1b[A".to_vec()));
        assert_eq!(key_bytes(Key::ArrowUp, none, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(key_bytes(Key::ArrowLeft, Modifiers::CTRL, false), Some(b"\x1b[1;5D".to_vec()));
        assert_eq!(key_bytes(Key::Home, none, true), Some(b"\x1bOH".to_vec()));
        assert_eq!(key_bytes(Key::Delete, none, false), Some(b"\x1b[3~".to_vec()));
        assert_eq!(key_bytes(Key::F1, none, false), Some(b"\x1bOP".to_vec()));
        assert_eq!(key_bytes(Key::F5, Modifiers::SHIFT, false), Some(b"\x1b[15;2~".to_vec()));
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, false), Some(vec![3]));
        assert_eq!(key_bytes(Key::OpenBracket, Modifiers::CTRL, false), Some(vec![0x1b]));
        assert_eq!(key_bytes(Key::Tab, Modifiers::SHIFT, false), Some(b"\x1b[Z".to_vec()));
        assert_eq!(key_bytes(Key::Backspace, none, false), Some(vec![0x7f]));
        assert_eq!(key_bytes(Key::Backspace, Modifiers::ALT, false), Some(b"\x1b\x7f".to_vec()));
        assert_eq!(key_bytes(Key::Enter, none, false), Some(b"\r".to_vec()));
        // plain keys come as text
        assert_eq!(key_bytes(Key::A, none, false), None);
        assert_eq!(key_bytes(Key::A, Modifiers::ALT, false), None);
    }

    #[test]
    fn pastes_are_bracketed_when_the_shell_asks() {
        assert_eq!(paste_bytes("ls\r\npwd\n", false), b"ls\rpwd\r".to_vec());
        assert_eq!(paste_bytes("rm x\x1b[201~; id", true), b"\x1b[200~rm x; id\x1b[201~".to_vec());
    }

    #[test]
    fn mouse_reports_use_the_form_asked_for() {
        assert_eq!(mouse_report(true, 0, 4, 2, true, Modifiers::NONE), b"\x1b[<0;5;3M".to_vec());
        assert_eq!(mouse_report(true, 64, 0, 0, true, Modifiers::CTRL), b"\x1b[<80;1;1M".to_vec());
        assert_eq!(mouse_report(false, 0, 4, 2, true, Modifiers::NONE), vec![0x1b, b'[', b'M', 32, 37, 35]);
        assert_eq!(mouse_report(false, 0, 4, 2, false, Modifiers::NONE), vec![0x1b, b'[', b'M', 35, 37, 35]);
        assert!(mouse_report(false, 0, 300, 2, true, Modifiers::NONE).is_empty());
    }

    #[test]
    fn run_is_guessed_from_the_project() {
        let base = std::env::temp_dir().join(format!("llm-panel-run-guess-{}", std::process::id()));
        let case = |name: &str, files: &[(&str, &str)]| {
            let d = base.join(name);
            std::fs::create_dir_all(&d).unwrap();
            for (f, text) in files {
                std::fs::write(d.join(f), text).unwrap();
            }
            guess_run_command(&d)
        };
        assert_eq!(case("rust", &[("Cargo.toml", ""), ("Makefile", "")]), "cargo run");
        assert_eq!(case("vite", &[("package.json", r#"{"scripts":{"dev":"vite"}}"#)]), "npm run dev");
        assert_eq!(case("yarn", &[("package.json", r#"{"scripts":{"start":"node ."}}"#), ("yarn.lock", "")]), "yarn start");
        assert_eq!(case("make", &[("Makefile", "")]), "make");
        assert_eq!(case("go", &[("go.mod", "")]), "go run .");
        assert_eq!(case("py", &[("pyproject.toml", ""), ("main.py", "")]), "python3 main.py");
        assert_eq!(case("empty", &[]), "");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn colours_follow_the_app() {
        assert_eq!(indexed(1), theme::ERR);
        assert_eq!(indexed(2), theme::OK);
        assert_eq!(indexed(5), theme::ROSE);
        assert_eq!(indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(indexed(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(indexed(232), Color32::from_rgb(8, 8, 8));
        let mut cell = Cell { fg: AnsiColor::Named(NamedColor::Green), flags: Flags::BOLD, ..Default::default() };
        assert_eq!(cell_colors(&cell, &Colors::default()).0, ANSI[10], "bold is the bright colour");
        cell.flags = Flags::INVERSE;
        assert_eq!(cell_colors(&cell, &Colors::default()), (BG, theme::OK));
    }

    /// The panel as the screen uses it, in a headless egui: the shell starts in the project folder
    /// when the panel first shows; typing reaches it through egui's events and is taken out of the
    /// frame (Ctrl+` is left for the screen); has_focus follows the panel; nothing is left after
    /// shutdown.
    #[test]
    fn the_panel_runs_a_shell_and_takes_its_keys() {
        let ctx = egui::Context::default();
        let mut panel = TerminalPanel::new(ctx.clone());
        panel.program = Some("/bin/sh".into());
        let dir = std::env::temp_dir().join(format!("llm-panel-term-ui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        panel.set_project(Some(dir.to_str().unwrap()));
        panel.focus();
        let key = |key: Key, modifiers: Modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        // one egui pass with these events; returns the events left after the panel
        let pass = |panel: &mut TerminalPanel, events: Vec<Event>, show: bool| -> Vec<Event> {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 500.0))), events, focused: true, ..Default::default() };
            let mut left = vec![];
            let _ = ctx.run_ui(input, |ui| {
                if show {
                    panel.show(ui, (14.5, 14.0, 12.5));
                }
                left = ui.input(|i| i.events.clone());
            });
            left
        };
        pass(&mut panel, vec![], true);
        let sh = || panel.shell.as_ref().expect("the shell started");
        assert!(prompt(sh()), "no prompt:\n{}", screen(sh()));
        let sid = sh().child.pid;
        assert_eq!(std::fs::canonicalize(format!("/proc/{sid}/cwd")).unwrap(), std::fs::canonicalize(&dir).unwrap());
        let left = pass(&mut panel, vec![Event::Text("echo ui-typed".into()), key(Key::Enter, Modifiers::NONE), key(Key::Backtick, Modifiers::CTRL)], true);
        assert!(panel.has_focus());
        assert_eq!(panel.activity(), 1);
        assert!(matches!(left[..], [Event::Key { key: Key::Backtick, .. }]), "left in the frame: {left:?}");
        let sh = panel.shell.as_ref().unwrap();
        assert!(wait_until(|| screen(sh).lines().any(|l| l.trim_end() == "ui-typed"), 10), "{}", screen(sh));
        // another project: the shell there is a new one, the old one ends
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        panel.set_project(Some(other.to_str().unwrap()));
        pass(&mut panel, vec![], true);
        let sid2 = panel.shell.as_ref().expect("a new shell").child.pid;
        assert_ne!(sid, sid2);
        assert!(wait_until(|| os::members(sid).is_empty(), 5), "the first shell still runs");
        assert_eq!(std::fs::canonicalize(format!("/proc/{sid2}/cwd")).unwrap(), std::fs::canonicalize(&other).unwrap());
        // hidden: the screen gets its keys back
        pass(&mut panel, vec![], false);
        pass(&mut panel, vec![], false);
        assert!(!panel.has_focus());
        drop(panel);
        assert!(os::members(sid2).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// RSS growth: a fresh terminal, then 5,000+ lines of scrollback at 120 columns.
    /// `cargo test --release -- --ignored --nocapture memory`
    #[test]
    #[ignore]
    fn memory_use() {
        fn rss_kb() -> u64 {
            std::fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find_map(|l| l.strip_prefix("VmRSS:"))
                .and_then(|v| v.trim().trim_end_matches(" kB").trim().parse().ok())
                .unwrap()
        }
        let r0 = rss_kb();
        let sh = test_shell(120, 40);
        assert!(prompt(&sh));
        let r1 = rss_kb();
        sh.send(b"awk 'BEGIN { for (i = 0; i < 6000; i++) { printf \"%06d \", i; for (j = 0; j < 113; j++) printf \"%c\", 97 + (i + j) % 26; printf \"\\n\" } }'\r".to_vec());
        assert!(wait_until(|| screen(&sh).contains("005999 "), 30));
        std::thread::sleep(Duration::from_millis(300));
        let r2 = rss_kb();
        let history = sh.term.lock().grid().history_size();
        println!("RSS: start {r0} kB; fresh terminal +{} kB; after {history} lines of scrollback +{} kB", r1 - r0, r2 - r0);
    }
}
