//! The Code screen's terminal in the Qt app: the engine's session (`term_core`: the user's shell
//! on a PTY, in the project folder) between two sides.
//!
//! - The item, `TermView` (`cpp/terminal.cpp`), on Qt's threads: it asks for what to draw
//!   ([`term_frame`]) and hands over keys, text, pastes and the mouse in cells.
//! - The Code thread (`code.rs`): the open project, Run, Stop, Restart, what the pane's bar shows,
//!   Review mode's rule (activity, busy), the quit prompt's row, and the end.
//!
//! The PTY thread wakes the item once per frame at most: [`POSTED`] stays set until the item has
//! taken a frame, so a flood of output costs one queued call per frame, and none while the terminal
//! is hidden. Nothing here draws or polls.
use llm_panel_engine::term_core::alacritty_terminal::grid::{Dimensions, Scroll};
use llm_panel_engine::term_core::alacritty_terminal::index::{Column, Line, Point, Side};
use llm_panel_engine::term_core::alacritty_terminal::selection::{Selection, SelectionType};
use llm_panel_engine::term_core::alacritty_terminal::term::cell::{Cell, Flags};
use llm_panel_engine::term_core::alacritty_terminal::term::{TermMode, viewport_to_point};
use llm_panel_engine::term_core::alacritty_terminal::vte::ansi::{CursorShape, Rgb};
use llm_panel_engine::term_core::{self as tc, GridSize, Mods, Palette, Session};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[cxx::bridge(namespace = "lp")]
mod ffi {
    /// A filled rectangle, in pixels from its row's top-left corner; `rgba` is 0xRRGGBBAA.
    struct TermQuad {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rgba: u32,
    }

    /// A piece of text in one colour and style. `alone`: a character centred in its own cells (a
    /// wide one, or one with marks on it); otherwise each character takes one cell.
    struct TermSpan {
        col: u32,
        cols: u32,
        text: String,
        rgb: u32,
        bold: bool,
        italic: bool,
        alone: bool,
    }

    /// A row of the screen. `hash` names what it shows: a row the item has drawn already and can
    /// reuse comes without its content (`known`).
    struct TermRow {
        hash: u64,
        known: bool,
        quads: Vec<TermQuad>,
        spans: Vec<TermSpan>,
    }

    /// What the terminal shows.
    struct TermFrame {
        rows: Vec<TermRow>,
        /// -1: not on the screen.
        cursor_row: i32,
        cursor_col: i32,
        cursor_cols: i32,
        /// 0 none, 1 block, 2 beam, 3 underline, 4 outline.
        cursor_shape: i32,
        cursor_text: String,
        cursor_rgb: u32,
        background: u32,
        /// The scroll bar's thumb while scrolled up: its height and place, as parts of the item's
        /// height (0: at the prompt, no thumb).
        thumb: f32,
        thumb_at: f32,
        ended: bool,
        /// Text a program asked to copy (OSC 52), else empty.
        copy: String,
    }

    extern "Rust" {
        /// Whether there's something new to draw; if so, all of it in `frame`. `known`: the hash
        /// of each row the item has (twice when it has two alike). `all`: draw even when nothing changed (a new font or size).
        fn term_frame(frame: &mut TermFrame, known: &[u64], all: bool) -> bool;
        /// The item is shown at this size (in cells; a cell in pixels): starts the shell if the
        /// project has none, resizes it otherwise.
        fn term_ensure(cols: i32, lines: i32, cell_w: f32, cell_h: f32, scale: f32);
        /// A key pressed: `key` one of Qt's special keys as `cpp/terminal.cpp` numbers them (0:
        /// none), `ch` the key's own character (0: none), `text` what it types. False when it's
        /// nothing for the shell.
        fn term_key(key: i32, ch: u32, text: &str, mods: i32) -> bool;
        /// Text from an input method.
        fn term_text(text: &str);
        fn term_paste(text: &str);
        /// The selected text.
        fn term_selection() -> String;
        fn term_focus(on: bool);
        /// The mouse, at (`x`, `y`) in cells from the top-left corner. `event`: 0 press, 1 move, 2
        /// release. `button`: 0 left, 1 middle, 2 right, -1 none. `clicks`: 1 to 3 for a press.
        /// True when a program took it.
        fn term_mouse(event: i32, button: i32, clicks: i32, x: f32, y: f32, mods: i32) -> bool;
        /// The wheel, in lines (up is positive).
        fn term_wheel(lines: i32, x: f32, y: f32, mods: i32);
        /// Scrolls the view by pages (up is positive).
        fn term_page(pages: i32);
        /// The http or https address under a point, else empty.
        fn term_link(x: f32, y: f32) -> String;
        /// Opens it in the browser (under test, only logs it).
        fn term_open(url: &str);
    }

    unsafe extern "C++" {
        include!("llm-panel-qt/cpp/terminal.h");
        /// Queues the item's look at what changed (from any thread).
        fn term_wake();
    }
}
use ffi::{TermFrame, TermQuad, TermRow, TermSpan};

/// A theme's terminal colours: `term…`, `textCode` on `inset`, `text`; and `selection`, with how
/// much of it goes over a selected cell's background.
fn colours_of(t: &crate::theme::Theme) -> (Palette, (Rgb, f32)) {
    let c = |name: &str| {
        let [r, g, b] = t.rgba(name).0;
        Rgb { r, g, b }
    };
    const HUES: [&str; 8] = ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"];
    let ansi = std::array::from_fn(|i| c(&format!("term{}{}", if i < 8 { "" } else { "Bright" }, HUES[i % 8])));
    let palette = Palette { ansi, fg: c("textCode"), bg: c("inset"), cursor: c("text"), bright_fg: c("text") };
    // (as Qt rounds it in Theme.qml)
    (palette, (c("selection"), (t.rgba("selection").1 * 255.0).round() / 255.0))
}

/// The terminal in the theme on show now: a shell that runs keeps running, and is drawn again.
pub fn show_theme() {
    let mut t = term();
    let (palette, selection) = colours_of(crate::theme::now());
    (t.palette, t.selection) = (palette, selection);
    t.session.set_palette(palette);
    drop(t);
    wake();
}

/// The item has been told something changed and hasn't taken a frame since.
static POSTED: AtomicBool = AtomicBool::new(false);

struct Term {
    session: Session,
    palette: Palette,
    selection: (Rgb, f32),
    /// The mouse, for programs that ask: the button held and the cell last reported.
    held: Option<u8>,
    cell: Option<(usize, usize)>,
    /// Where a selection by drag would start: made on the first move.
    press: Option<(Point, Side)>,
    selecting: bool,
    scale: f32,
    focused: bool,
    /// Since when a command runs (Unix time, ms).
    busy_since: Option<u64>,
    /// When Enter, a paste or Run last went to the shell.
    acted: Option<Instant>,
    /// Busy and ended, as the last frame saw them: the Code thread hears of a change at once.
    state: (bool, bool),
}

fn wake() {
    if !POSTED.swap(true, Ordering::AcqRel) {
        ffi::term_wake();
    }
}

fn term() -> MutexGuard<'static, Term> {
    static T: LazyLock<Mutex<Term>> = LazyLock::new(|| {
        let (palette, selection) = colours_of(crate::theme::now());
        Mutex::new(Term {
            session: Session::new(palette, Arc::new(wake)),
            palette,
            selection,
            held: None,
            cell: None,
            press: None,
            selecting: false,
            scale: 1.0,
            focused: false,
            busy_since: None,
            acted: None,
            state: (false, false),
        })
    });
    T.lock().unwrap_or_else(|e| e.into_inner())
}

// ======================================================================= for the Code thread

/// What the pane shows of the terminal beside the grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub shell: String,
    /// Where the shell is, the home folder as `~`.
    pub place: String,
    pub busy: bool,
    /// "exit 0", "signal 9".
    pub ended: Option<String>,
    pub failed: Option<String>,
    pub activity: u64,
}

/// The open project and its Run command; a shell of another project ends. Then what to show.
pub fn sync(project: Option<&str>, run: Option<String>) -> Shown {
    let mut t = term();
    if t.session.set_project(project) {
        (t.held, t.cell, t.press, t.selecting) = (None, None, None, false);
        wake();
    }
    t.session.set_run_command(run);
    let busy = t.session.busy();
    match (busy, t.busy_since.is_some()) {
        (true, false) => {
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
            t.busy_since = Some(ms);
        }
        (false, true) => t.busy_since = None,
        _ => {}
    }
    let s = &t.session;
    Shown {
        shell: s.shell_name(),
        place: tilde(&s.place().to_string_lossy()),
        busy,
        ended: s.shell().and_then(|sh| sh.ended()),
        failed: s.failed().map(String::from),
        activity: s.activity(),
    }
}

fn tilde(p: &str) -> String {
    match std::env::var("HOME") {
        Ok(h) if !h.is_empty() && (p == h || p.starts_with(&format!("{h}/"))) => format!("~{}", &p[h.len()..]),
        _ => p.to_string(),
    }
}

/// The Code thread looks more often: something was just sent to the shell, so a command may be
/// starting (one that prints nothing wakes nobody).
pub fn lively() -> bool {
    term().acted.is_some_and(|t| t.elapsed() < Duration::from_millis(1500))
}

/// Runs a command at the prompt (Run).
pub fn run(cmd: &str) {
    let mut t = term();
    t.acted = Some(Instant::now());
    t.session.type_command(cmd);
    to_prompt(&t);
    wake();
}

/// Stop: Ctrl+C.
pub fn interrupt() {
    let mut t = term();
    t.acted = Some(Instant::now());
    t.session.interrupt();
}

/// Ends the shell; the item starts a new one when it's next shown.
pub fn restart() {
    let mut t = term();
    (t.held, t.cell, t.press, t.selecting) = (None, None, None, false);
    t.session.restart();
}

/// The command running in the terminal, as a row of the quit prompt (the Running list's roles).
pub fn quit_row() -> Option<serde_json::Value> {
    let t = term();
    if !t.session.busy() {
        return None;
    }
    let label = t.session.shell().and_then(|sh| sh.foreground()).unwrap_or_else(|| "a command in the terminal".into());
    let started = t.busy_since.unwrap_or(0);
    Some(serde_json::json!({
        "key": "terminal", "kind": "terminal", "label": label, "project": t.session.folder().to_string_lossy(), "status": "running", "exitCode": -1,
        "startedMs": started as f64, "endedMs": 0.0, "addresses": "",
    }))
}

/// Ends the shell and everything in its session, and waits for it. At quit.
pub fn shutdown() {
    term().session.shutdown();
}

// ======================================================================= what to draw

fn u(c: Rgb) -> u32 {
    (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
}

fn rgba(c: Rgb, a: f32) -> u32 {
    u(c) << 8 | (a * 255.0).round() as u32
}

/// The lines of U+2500 to U+257F, a digit each for up, right, down and left: 0 none, 1 light,
/// 2 heavy, 3 double. Dashed lines are drawn whole, round corners square, and the diagonals (0)
/// come from the font.
const BOX: [u16; 128] = [
    0x0101, 0x0202, 0x1010, 0x2020, 0x0101, 0x0202, 0x1010, 0x2020, 0x0101, 0x0202, 0x1010, 0x2020, 0x0110, 0x0210, 0x0120, 0x0220,
    0x0011, 0x0012, 0x0021, 0x0022, 0x1100, 0x1200, 0x2100, 0x2200, 0x1001, 0x1002, 0x2001, 0x2002, 0x1110, 0x1210, 0x2110, 0x1120,
    0x2120, 0x2210, 0x1220, 0x2220, 0x1011, 0x1012, 0x2011, 0x1021, 0x2021, 0x2012, 0x1022, 0x2022, 0x0111, 0x0112, 0x0211, 0x0212,
    0x0121, 0x0122, 0x0221, 0x0222, 0x1101, 0x1102, 0x1201, 0x1202, 0x2101, 0x2102, 0x2201, 0x2202, 0x1111, 0x1112, 0x1211, 0x1212,
    0x2111, 0x1121, 0x2121, 0x2112, 0x2211, 0x1122, 0x1221, 0x2212, 0x1222, 0x2122, 0x2221, 0x2222, 0x0101, 0x0202, 0x1010, 0x2020,
    0x0303, 0x3030, 0x0310, 0x0130, 0x0330, 0x0013, 0x0031, 0x0033, 0x1300, 0x3100, 0x3300, 0x1003, 0x3001, 0x3003, 0x1310, 0x3130,
    0x3330, 0x1013, 0x3031, 0x3033, 0x0313, 0x0131, 0x0333, 0x1303, 0x3101, 0x3303, 0x1313, 0x3131, 0x3333, 0x0110, 0x0011, 0x1001,
    0x1100, 0x0000, 0x0000, 0x0000, 0x0001, 0x1000, 0x0100, 0x0010, 0x0002, 0x2000, 0x0200, 0x0020, 0x0201, 0x1020, 0x0102, 0x2010,
];

/// One cell on the screen's own pixels: `line` is a thin line's thickness (whole pixels).
#[derive(Clone, Copy)]
struct CellBox {
    w: f32,
    h: f32,
    scale: f32,
    line: f32,
}

impl CellBox {
    fn new(w: f32, h: f32, scale: f32) -> CellBox {
        let scale = scale.max(0.5);
        CellBox { w, h, scale, line: (w * scale / 7.0).round().max(1.0) / scale }
    }

    fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }
}

/// Characters drawn as shapes rather than taken from the font, so lines and blocks meet from cell
/// to cell: box lines, block elements and braille dots. False for any other character.
fn shape(c: char, x: f32, b: &CellBox, fg: Rgb, out: &mut Vec<TermQuad>) -> bool {
    let (w, h, t) = (b.w, b.h, b.line);
    let mut quad = |x0: f32, y0: f32, x1: f32, y1: f32, a: f32| {
        if x1 > x0 && y1 > y0 {
            out.push(TermQuad { x: x + x0, y: y0, w: x1 - x0, h: y1 - y0, rgba: rgba(fg, a) });
        }
    };
    match c as u32 {
        cp @ 0x2500..=0x257F => {
            let arms = BOX[(cp - 0x2500) as usize];
            if arms == 0 {
                return false;
            }
            let arm = |n: u32| (arms >> (n * 4) & 0xF) as f32;
            let (up, right, down, left) = (arm(3), arm(2), arm(1), arm(0));
            let (cx, cy) = (b.snap((w - t) / 2.0), b.snap((h - t) / 2.0));
            // how far a line reaches past the middle: to the far side of the lines it meets
            let reach = |a: f32, c: f32| if a.max(c) == 3.0 { t } else if a.max(c) == 2.0 { t / 2.0 } else { 0.0 };
            let (rv, rh) = (reach(up, down), reach(left, right));
            for (a, vertical, first) in [(up, true, true), (down, true, false), (left, false, true), (right, false, false)] {
                if a == 0.0 {
                    continue;
                }
                // the offsets of its strokes from the middle one, and their thickness
                let strokes: &[(f32, f32)] = match a as u8 {
                    1 => &[(0.0, 1.0)],
                    2 => &[(-0.5, 2.0)],
                    _ => &[(-1.0, 1.0), (1.0, 1.0)],
                };
                for (off, thick) in strokes {
                    let (s0, s1) = (off * t, off * t + thick * t);
                    if vertical {
                        let (y0, y1) = if first { (0.0, cy + t + rh) } else { (cy - rh, h) };
                        quad(cx + s0, y0, cx + s1, y1, 1.0);
                    } else {
                        let (x0, x1) = if first { (0.0, cx + t + rv) } else { (cx - rv, w) };
                        quad(x0, cy + s0, x1, cy + s1, 1.0);
                    }
                }
            }
        }
        0x2580 => quad(0.0, 0.0, w, b.snap(h / 2.0), 1.0),
        cp @ 0x2581..=0x2588 => quad(0.0, b.snap(h * (1.0 - (cp - 0x2580) as f32 / 8.0)), w, h, 1.0),
        cp @ 0x2589..=0x258F => quad(0.0, 0.0, w * (0x2590 - cp) as f32 / 8.0, h, 1.0),
        0x2590 => quad(w / 2.0, 0.0, w, h, 1.0),
        cp @ 0x2591..=0x2593 => quad(0.0, 0.0, w, h, (cp - 0x2590) as f32 * 0.25),
        0x2594 => quad(0.0, 0.0, w, b.snap(h / 8.0), 1.0),
        0x2595 => quad(w * 7.0 / 8.0, 0.0, w, h, 1.0),
        cp @ 0x2596..=0x259F => {
            // upper left, upper right, lower left, lower right
            let q = [0b0010u8, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111][(cp - 0x2596) as usize];
            let (mx, my) = (w / 2.0, b.snap(h / 2.0));
            for (bit, x0, y0, x1, y1) in [(8, 0.0, 0.0, mx, my), (4, mx, 0.0, w, my), (2, 0.0, my, mx, h), (1, mx, my, w, h)] {
                if q & bit != 0 {
                    quad(x0, y0, x1, y1, 1.0);
                }
            }
        }
        cp @ 0x2800..=0x28FF => {
            const AT: [(f32, f32); 8] = [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (1.0, 0.0), (1.0, 1.0), (1.0, 2.0), (0.0, 3.0), (1.0, 3.0)];
            let d = b.snap(w * 0.26).max(t);
            for (i, (col, row)) in AT.iter().enumerate() {
                if (cp - 0x2800) & (1 << i) != 0 {
                    let (x0, y0) = (b.snap(w * (0.28 + 0.44 * col) - d / 2.0), b.snap(h * (0.155 + 0.23 * row) - d / 2.0));
                    quad(x0, y0, x0 + d, y0 + d, 1.0);
                }
            }
        }
        _ => return false,
    }
    true
}

/// A cell as it's drawn: colours resolved, the selection in its background.
struct Drawn<'a> {
    cell: &'a Cell,
    fg: Rgb,
    bg: Rgb,
    underline: Rgb,
}

impl Hash for Drawn<'_> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        (self.cell.c, u(self.fg), u(self.bg), self.cell.flags.bits()).hash(h);
        if self.cell.flags.intersects(Flags::ALL_UNDERLINES) {
            u(self.underline).hash(h);
        }
        self.cell.zerowidth().hash(h);
    }
}

/// A row's shapes and pieces of text. `ground`: the terminal's own background, which nothing draws.
fn row(cells: &[Drawn], b: &CellBox, ground: Rgb) -> (Vec<TermQuad>, Vec<TermSpan>) {
    let mut quads: Vec<TermQuad> = vec![];
    let mut spans: Vec<TermSpan> = vec![];
    // backgrounds first, under everything
    for (i, d) in cells.iter().enumerate() {
        if d.bg == ground {
            continue;
        }
        let (x, c) = (i as f32 * b.w, rgba(d.bg, 1.0));
        match quads.last_mut() {
            Some(q) if q.rgba == c && (q.x + q.w - x).abs() < 0.01 => q.w += b.w,
            _ => quads.push(TermQuad { x, y: 0.0, w: b.w, h: b.h, rgba: c }),
        }
    }
    let lines_from = quads.len();
    // where the open piece of text ends
    let mut open: Option<usize> = None;
    for (i, d) in cells.iter().enumerate() {
        let f = d.cell.flags;
        if f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let x = i as f32 * b.w;
        let cols = if f.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        let mut line = |y: f32, c: Rgb| {
            let (y, c, w) = (b.snap(y), rgba(c, 1.0), b.w * cols as f32);
            match quads[lines_from..].iter_mut().rev().take(3).find(|q| q.rgba == c && q.y == y && q.h == b.line && (q.x + q.w - x).abs() < 0.01) {
                Some(q) => q.w += w,
                None => quads.push(TermQuad { x, y, w, h: b.line, rgba: c }),
            }
        };
        if f.intersects(Flags::ALL_UNDERLINES) {
            line(b.h * 0.86, d.underline);
            if f.contains(Flags::DOUBLE_UNDERLINE) {
                line(b.h * 0.86 - 2.0 * b.line, d.underline);
            }
        }
        if f.contains(Flags::STRIKEOUT) {
            line(b.h * 0.52, d.fg);
        }
        let c = d.cell.c;
        let marks = d.cell.zerowidth();
        if f.contains(Flags::HIDDEN) || (marks.is_none() && matches!(c, ' ' | '\t' | '\0')) {
            // spaces join the piece they are in: fewer, longer pieces
            if open == Some(i) {
                if let Some(s) = spans.last_mut() {
                    s.text.push(' ');
                    s.cols += 1;
                    open = Some(i + 1);
                }
            }
            continue;
        }
        if shape(c, x, b, d.fg, &mut quads) {
            open = None;
            continue;
        }
        let (bold, italic, rgb) = (f.contains(Flags::BOLD), f.contains(Flags::ITALIC), u(d.fg));
        if cols == 2 || marks.is_some() {
            let mut text = c.to_string();
            text.extend(marks.into_iter().flatten());
            spans.push(TermSpan { col: i as u32, cols, text, rgb, bold, italic, alone: true });
            open = None;
            continue;
        }
        match spans.last_mut() {
            Some(s) if open == Some(i) && s.rgb == rgb && s.bold == bold && s.italic == italic => {
                s.text.push(c);
                s.cols += 1;
            }
            _ => spans.push(TermSpan { col: i as u32, cols: 1, text: c.to_string(), rgb, bold, italic, alone: false }),
        }
        open = Some(i + 1);
    }
    for s in &mut spans {
        if !s.alone {
            let n = s.text.trim_end_matches(' ').len();
            s.text.truncate(n);
        }
    }
    (quads, spans)
}

fn term_frame(frame: &mut TermFrame, known: &[u64], all: bool) -> bool {
    // before the look: output that comes during it asks for the next frame
    POSTED.store(false, Ordering::Release);
    let mut t = term();
    let (palette, selected) = (t.palette, t.selection);
    frame.background = u(palette.bg);
    let state = t.session.shell().map(|sh| (sh.busy(), sh.ended().is_some())).unwrap_or_default();
    if t.state != state || crate::hub::testing() {
        t.state = state;
        crate::code::nudge();
    }
    let Some(sh) = t.session.shell() else {
        frame.rows.clear();
        frame.cursor_row = -1;
        frame.thumb = 0.0;
        return !known.is_empty() || all;
    };
    if !sh.take_dirty() && !all {
        return false;
    }
    let ended = sh.ended().is_some();
    let size = sh.size();
    let b = CellBox::new(size.cell_w, size.cell_h, t.scale);
    frame.copy = sh.take_copy().unwrap_or_default();
    frame.ended = ended;
    let grid = sh.term().clone();
    let grid = grid.lock();
    let content = grid.renderable_content();
    let (off, colors, selection) = (content.display_offset as i32, content.colors, content.selection);
    let (cols, lines) = (grid.columns(), grid.screen_lines());
    frame.rows.clear();
    let mut have: std::collections::HashMap<u64, usize> = Default::default();
    for k in known {
        *have.entry(*k).or_default() += 1;
    }
    for r in 0..lines {
        let line = Line(r as i32 - off);
        let cells: Vec<Drawn> = (0..cols)
            .map(|c| {
                let cell = &grid.grid()[line][Column(c)];
                let (fg, mut bg) = palette.cell_colors(cell, colors);
                if selection.is_some_and(|s| s.contains(Point::new(line, Column(c)))) {
                    bg = tc::mix(bg, selected.0, selected.1);
                }
                let underline = cell.underline_color().map(|u| palette.cell_colors(&Cell { fg: u, ..Cell::default() }, colors).0).unwrap_or(fg);
                Drawn { cell, fg, bg, underline }
            })
            .collect();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        cells.hash(&mut h);
        let hash = h.finish().max(1);
        if let Some(n) = have.get_mut(&hash).filter(|n| **n > 0) {
            *n -= 1;
            frame.rows.push(TermRow { hash, known: true, quads: vec![], spans: vec![] });
            continue;
        }
        let (quads, spans) = row(&cells, &b, palette.bg);
        frame.rows.push(TermRow { hash, known: false, quads, spans });
    }
    let cur = content.cursor;
    let at = usize::try_from(cur.point.line.0 + off).ok().filter(|r| *r < lines);
    let cell = &grid.grid()[cur.point];
    frame.cursor_row = at.map(|r| r as i32).unwrap_or(-1);
    frame.cursor_col = cur.point.column.0 as i32;
    frame.cursor_cols = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
    frame.cursor_shape = match cur.shape {
        _ if ended || at.is_none() => 0,
        CursorShape::Hidden => 0,
        _ if !t.focused => 4,
        CursorShape::Block => 1,
        CursorShape::Beam => 2,
        CursorShape::Underline => 3,
        CursorShape::HollowBlock => 4,
    };
    frame.cursor_rgb = u(colors[258].unwrap_or(palette.cursor));
    frame.cursor_text.clear();
    if !cell.flags.contains(Flags::HIDDEN) && !matches!(cell.c, ' ' | '\t' | '\0') {
        frame.cursor_text.push(cell.c);
        frame.cursor_text.extend(cell.zerowidth().into_iter().flatten());
    }
    let history = grid.grid().history_size();
    (frame.thumb, frame.thumb_at) = if off > 0 && history > 0 {
        let h = lines as f32 / (history + lines) as f32;
        (h, 1.0 - off as f32 / history as f32)
    } else {
        (0.0, 0.0)
    };
    true
}

// ======================================================================= input

fn mods_of(m: i32) -> Mods {
    Mods { shift: m & 1 != 0, alt: m & 2 != 0, ctrl: m & 4 != 0 }
}

/// Typing brings the view back to the prompt and lets the selection go.
fn to_prompt(t: &Term) {
    if let Some(sh) = t.session.live() {
        let mut g = sh.term().lock();
        g.scroll_display(Scroll::Bottom);
        g.selection = None;
        drop(g);
        sh.touch();
        wake();
    }
}

fn term_ensure(cols: i32, lines: i32, cell_w: f32, cell_h: f32, scale: f32) {
    let mut t = term();
    t.scale = scale;
    // no project, no shell: the Code screen shows its picker
    if t.session.project().is_none() {
        return;
    }
    let started = t.session.shell().is_none();
    t.session.ensure(GridSize { cols: cols.max(2) as usize, lines: lines.max(1) as usize, cell_w, cell_h });
    if started {
        let focused = t.focused;
        if let Some(sh) = t.session.shell() {
            sh.term().lock().is_focused = focused;
        }
        drop(t);
        crate::code::nudge();
    }
}

fn term_key(key: i32, ch: u32, text: &str, mods: i32) -> bool {
    let m = mods_of(mods);
    let mut t = term();
    let Some(sh) = t.session.live() else { return false };
    let app_cursor = sh.term().lock().mode().contains(TermMode::APP_CURSOR);
    let k = match key {
        1 => Some(tc::Key::Up),
        2 => Some(tc::Key::Down),
        3 => Some(tc::Key::Right),
        4 => Some(tc::Key::Left),
        5 => Some(tc::Key::Home),
        6 => Some(tc::Key::End),
        7 => Some(tc::Key::Insert),
        8 => Some(tc::Key::Delete),
        9 => Some(tc::Key::PageUp),
        10 => Some(tc::Key::PageDown),
        11 => Some(tc::Key::Enter),
        12 => Some(tc::Key::Tab),
        13 => Some(tc::Key::Backspace),
        14 => Some(tc::Key::Escape),
        101..=112 => Some(tc::Key::F((key - 100) as u8)),
        _ => None,
    };
    let bytes = key_input(k, char::from_u32(ch).filter(|c| *c != '\0'), text, m, app_cursor);
    if bytes.is_empty() {
        return false;
    }
    sh.send(bytes);
    if k == Some(tc::Key::Enter) {
        t.session.bump_activity();
        t.acted = Some(Instant::now());
    }
    to_prompt(&t);
    true
}

/// A key as bytes: a special key's sequence, a control character, or the text it types (Alt puts
/// Esc before it).
fn key_input(key: Option<tc::Key>, ch: Option<char>, text: &str, m: Mods, app_cursor: bool) -> Vec<u8> {
    if let Some(k) = key {
        return tc::key_bytes(k, m, app_cursor).unwrap_or_default();
    }
    let printable = !text.is_empty() && !text.chars().any(char::is_control);
    if m.ctrl && !(m.alt && printable) {
        // the key's own character, else (another layout: Ctrl+С on a Cyrillic one) what Qt made
        if let Some(b) = ch.and_then(|c| tc::key_bytes(tc::Key::Char(c), m, app_cursor)) {
            return b;
        }
        if !text.is_empty() && !printable {
            return text.as_bytes().to_vec();
        }
        return vec![];
    }
    let mut out = vec![];
    if m.alt && !m.ctrl && !text.is_empty() {
        out.push(0x1b);
    }
    // (Ctrl+Alt with a printable character is AltGr's)
    out.extend_from_slice(text.as_bytes());
    out
}

fn term_text(text: &str) {
    let t = term();
    if let Some(sh) = t.session.live().filter(|_| !text.is_empty()) {
        sh.send(text.as_bytes().to_vec());
        to_prompt(&t);
    }
}

fn term_paste(text: &str) {
    if text.is_empty() {
        return;
    }
    let mut t = term();
    let Some(sh) = t.session.live() else { return };
    let bracketed = sh.term().lock().mode().contains(TermMode::BRACKETED_PASTE);
    sh.send(tc::paste_bytes(text, bracketed));
    t.session.bump_activity();
    t.acted = Some(Instant::now());
    to_prompt(&t);
}

fn term_selection() -> String {
    term().session.shell().and_then(|sh| sh.term().lock().selection_to_string()).unwrap_or_default()
}

fn term_focus(on: bool) {
    let mut t = term();
    if t.focused == on {
        return;
    }
    t.focused = on;
    if let Some(sh) = t.session.shell() {
        let mut g = sh.term().lock();
        g.is_focused = on;
        let report = g.mode().contains(TermMode::FOCUS_IN_OUT);
        drop(g);
        if report && sh.ended().is_none() {
            sh.send(if on { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() });
        }
        sh.touch();
        wake();
    }
}

/// The cell under a point given in cells, inside the grid, and the half of it.
fn cell_at(x: f32, y: f32, cols: usize, lines: usize) -> (usize, usize, Side) {
    let col = (x.floor().max(0.0) as usize).min(cols - 1);
    let row = (y.floor().max(0.0) as usize).min(lines - 1);
    // past the last column, the whole of it is selected
    let side = if x - (col as f32) < 0.5 { Side::Left } else { Side::Right };
    (col, row, side)
}

fn term_mouse(event: i32, button: i32, clicks: i32, x: f32, y: f32, mods: i32) -> bool {
    let m = mods_of(mods);
    let mut t = term();
    let t = &mut *t;
    let Some(sh) = t.session.shell() else { return false };
    let mut g = sh.term().lock();
    let mode = *g.mode();
    let (cols, lines) = (g.columns(), g.screen_lines());
    let (col, row, side) = cell_at(x, y, cols, lines);
    // a program that took the press gets the release too
    if sh.ended().is_none() && !t.selecting && t.press.is_none() && (tc::reports_mouse(mode, m) || (event == 2 && t.held.is_some())) {
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        let bytes = match event {
            0 => {
                t.held = u8::try_from(button).ok();
                tc::mouse_report(sgr, button.max(0) as u8, col, row, true, m)
            }
            2 => {
                t.held = None;
                tc::mouse_report(sgr, button.max(0) as u8, col, row, false, m)
            }
            _ if t.cell == Some((col, row)) => vec![],
            _ => match t.held {
                Some(b) if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => tc::mouse_report(sgr, b + 32, col, row, true, m),
                None if mode.contains(TermMode::MOUSE_MOTION) => tc::mouse_report(sgr, 3 + 32, col, row, true, m),
                _ => vec![],
            },
        };
        t.cell = Some((col, row));
        sh.send(bytes);
        return true;
    }
    t.held = None;
    if event != 1 && button != 0 {
        return false;
    }
    let p = viewport_to_point(g.grid().display_offset(), Point::new(row, Column(col)));
    match event {
        0 => {
            g.selection = match clicks {
                2 => Some(Selection::new(SelectionType::Semantic, p, side)),
                3 => Some(Selection::new(SelectionType::Lines, p, side)),
                _ => None,
            };
            t.press = Some((p, side));
            t.selecting = clicks > 1;
        }
        1 => {
            let Some((p0, s0)) = t.press else { return false };
            if !t.selecting {
                if (p0, s0) == (p, side) {
                    return false;
                }
                g.selection = Some(Selection::new(SelectionType::Simple, p0, s0));
                t.selecting = true;
            }
            // past the top or bottom edge, the view scrolls along
            if y < 0.0 {
                g.scroll_display(Scroll::Delta(1));
            } else if y > lines as f32 {
                g.scroll_display(Scroll::Delta(-1));
            }
            let p = viewport_to_point(g.grid().display_offset(), Point::new(row, Column(col)));
            if let Some(s) = g.selection.as_mut() {
                s.update(p, side);
            }
        }
        _ => {
            t.press = None;
            t.selecting = false;
            return false;
        }
    }
    drop(g);
    sh.touch();
    wake();
    false
}

fn term_wheel(lines: i32, x: f32, y: f32, mods: i32) {
    let t = term();
    let Some(sh) = t.session.shell() else { return };
    let mut g = sh.term().lock();
    let (col, row, _) = cell_at(x, y, g.columns(), g.screen_lines());
    let bytes = tc::wheel(&mut *g, lines, col, row, mods_of(mods));
    drop(g);
    if sh.ended().is_none() {
        sh.send(bytes);
    }
    sh.touch();
    wake();
}

fn term_page(pages: i32) {
    let t = term();
    let Some(sh) = t.session.shell() else { return };
    sh.term().lock().scroll_display(if pages > 0 { Scroll::PageUp } else { Scroll::PageDown });
    sh.touch();
    wake();
}

fn term_link(x: f32, y: f32) -> String {
    let t = term();
    let Some(sh) = t.session.shell() else { return String::new() };
    let g = sh.term().lock();
    let (cols, lines) = (g.columns(), g.screen_lines());
    if x < 0.0 || y < 0.0 || x >= cols as f32 || y >= lines as f32 {
        return String::new();
    }
    let p = viewport_to_point(g.grid().display_offset(), Point::new(y as usize, Column(x as usize)));
    tc::link_at(&g, p).unwrap_or_default()
}

fn term_open(url: &str) {
    let Some(url) = llm_panel_engine::links::openable(url).filter(|u| u.starts_with("http")) else { return };
    if crate::hub::testing() {
        println!("link: would open {url}");
        return;
    }
    // (off Qt's thread: starting the opener can take a moment)
    std::thread::spawn(move || llm_panel_engine::links::open_link(&url));
}

/// The screen's text, for the tests' steps.
pub fn screen() -> String {
    let t = term();
    let Some(sh) = t.session.shell() else { return String::new() };
    let g = sh.term().lock();
    let off = g.grid().display_offset() as i32;
    let mut out = String::new();
    for r in 0..g.screen_lines() as i32 {
        let line: String = (0..g.columns())
            .map(|c| &g.grid()[Line(r - off)][Column(c)])
            .filter(|c| !c.flags.contains(Flags::WIDE_CHAR_SPACER))
            .map(|c| c.c)
            .collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use llm_panel_engine::term_core::alacritty_terminal::vte::ansi::{Color, NamedColor};

    fn graphite() -> Palette {
        colours_of(&crate::themes::THEMES[0]).0
    }

    #[test]
    fn the_terminal_has_the_designs_colours() {
        // Graphite's, as they were when it was the only theme
        let ansi = [
            0x1d1f23, 0xf06a62, 0x3fcf8e, 0xf0b450, 0x6e8bff, 0xc08cf5, 0x5fd0d6, 0xa4a8b0, 0x5c616b, 0xff8f88, 0x74e3ad, 0xffcb7a, 0x97abff, 0xd6b3ff, 0x8fe3e8,
            0xe8e9ec,
        ];
        let (p, sel) = colours_of(&crate::themes::THEMES[0]);
        assert_eq!(p.ansi.map(u), ansi);
        assert_eq!((u(p.fg), u(p.bg), u(p.cursor), u(p.bright_fg)), (0xd5d7dc, 0x0c0d0f, 0xe8e9ec, 0xe8e9ec));
        assert_eq!((u(sel.0), sel.1), (0x6e8bff, 0x52 as f32 / 255.0));
        // each theme has its own
        for t in &crate::themes::THEMES[1..] {
            assert_ne!(colours_of(t).0, p, "{}", t.key);
        }
    }

    #[test]
    fn keys_are_what_a_shell_expects() {
        let k = |key, ch, text, m| key_input(key, ch, text, m, false);
        let ctrl_alt = Mods { ctrl: true, alt: true, shift: false };
        let ctrl_shift = Mods { ctrl: true, alt: false, shift: true };
        assert_eq!(k(None, Some('a'), "a", Mods::NONE), b"a");
        assert_eq!(k(None, Some('A'), "é", Mods::NONE), "é".as_bytes());
        assert_eq!(k(None, Some('C'), "\u{3}", Mods::CTRL), [3]);
        assert_eq!(k(None, Some('D'), "\u{4}", Mods::CTRL), [4]);
        assert_eq!(k(None, Some(' '), " ", Mods::CTRL), [0]);
        assert_eq!(k(None, Some('_'), "\u{1f}", ctrl_shift), [0x1f]);
        assert_eq!(k(None, Some('F'), "f", Mods::ALT), b"\x1bf");
        // AltGr where it comes as Ctrl+Alt
        assert_eq!(k(None, Some('Q'), "@", ctrl_alt), b"@");
        assert_eq!(k(None, Some('C'), "\u{3}", ctrl_alt), [0x1b, 3]);
        // a layout whose key has no Latin letter: Qt's own control character
        assert_eq!(k(None, None, "\u{3}", Mods::CTRL), [3]);
        // a modifier alone
        assert!(k(None, None, "", Mods::CTRL).is_empty());
        assert_eq!(k(Some(tc::Key::Up), None, "", Mods::NONE), b"\x1b[A");
        assert_eq!(k(Some(tc::Key::Tab), None, "", Mods::SHIFT), b"\x1b[Z");
    }

    fn cells(text: &str) -> Vec<Cell> {
        text.chars().map(|c| Cell { c, ..Cell::default() }).collect()
    }

    fn built(cells: &[Cell]) -> (Vec<TermQuad>, Vec<TermSpan>) {
        let drawn: Vec<Drawn> = cells
            .iter()
            .map(|cell| {
                let (fg, bg) = graphite().cell_colors(cell, &Default::default());
                Drawn { cell, fg, bg, underline: fg }
            })
            .collect();
        row(&drawn, &CellBox::new(8.0, 20.0, 1.0), graphite().bg)
    }

    #[test]
    fn a_row_becomes_few_pieces() {
        let mut c = cells("ls -l  ok  ");
        for x in &mut c[7..9] {
            x.fg = Color::Named(NamedColor::Green);
        }
        let (quads, spans) = built(&c);
        assert!(quads.is_empty());
        let got: Vec<_> = spans.iter().map(|s| (s.col, s.text.as_str(), s.rgb)).collect();
        assert_eq!(got, [(0, "ls -l", 0xd5d7dc), (7, "ok", 0x3fcf8e)]);
        // a wide character stands alone in its two cells
        let mut c = cells("a漢 b");
        c[1].flags = Flags::WIDE_CHAR;
        c[2].flags = Flags::WIDE_CHAR_SPACER;
        let (_, spans) = built(&c);
        let got: Vec<_> = spans.iter().map(|s| (s.col, s.cols, s.text.as_str(), s.alone)).collect();
        assert_eq!(got, [(0, 1, "a", false), (1, 2, "漢", true), (3, 1, "b", false)]);
        // backgrounds and underlines of neighbours are one shape each
        let mut c = cells("abcd");
        for x in &mut c {
            x.bg = Color::Named(NamedColor::Red);
            x.flags = Flags::UNDERLINE;
        }
        let (quads, _) = built(&c);
        assert_eq!(quads.iter().map(|q| (q.w, q.rgba)).collect::<Vec<_>>(), [(32.0, 0xf06a62ff), (32.0, 0xd5d7dcff)]);
    }

    #[test]
    fn lines_and_blocks_meet_from_cell_to_cell() {
        // ─ and │ reach both edges, at any scale, on whole pixels
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let b = CellBox::new(7.2, 24.0 / 1.25, scale);
            let mut q = vec![];
            assert!(shape('─', 0.0, &b, graphite().fg, &mut q));
            let (x0, x1) = (q.iter().map(|q| q.x).fold(9.0, f32::min), q.iter().map(|q| q.x + q.w).fold(0.0, f32::max));
            assert_eq!((x0, x1), (0.0, 7.2));
            let px = q[0].h * scale;
            assert!((px - px.round()).abs() < 1e-3 && px >= 1.0, "{px}");
            q.clear();
            assert!(shape('│', 0.0, &b, graphite().fg, &mut q));
            assert_eq!((q.iter().map(|q| q.y).fold(9.0, f32::min), q.iter().map(|q| q.y + q.h).fold(0.0, f32::max)), (0.0, b.h));
        }
        let b = CellBox::new(8.0, 20.0, 1.0);
        let n = |c| {
            let mut q = vec![];
            assert!(shape(c, 0.0, &b, graphite().fg, &mut q), "{c}");
            q.len()
        };
        assert_eq!((n('█'), n('▚'), n('⣿'), n('┼'), n('╬')), (1, 2, 8, 4, 8));
        assert!(!shape('╱', 0.0, &b, graphite().fg, &mut vec![]));
        assert!(!shape('a', 0.0, &b, graphite().fg, &mut vec![]));
    }
}
