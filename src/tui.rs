//! `llm-panel tui`: a terminal client for the daemon. Everything it shows comes from the daemon and
//! every action is a command sent to it, so quitting (or losing the terminal) only detaches.
use crate::programs::CLI;
use crate::daemon;
use crate::memory;
use crate::md::{self, Block as MdBlock};
use crate::proto::{ChatMeta, Cmd, Ev, StateView};
use crate::glimmer::Preset;
use crate::server::{CTX_CHOICES, Status};
use crate::store::{self, Chat, Message, fmt_k};
use base64::Engine;
use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode};
use ratatui::crossterm::{cursor, execute};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::{DefaultTerminal, Frame};
use serde_json::{Value, json};
use std::hash::{Hash, Hasher};
use std::io::Write;
use crate::platform::{self, ipc::Stream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

// ---------------------------------------------------------------- look
const ROSE: Color = Color::Rgb(229, 143, 189);
const LILAC: Color = Color::Rgb(180, 161, 219);
const OK: Color = Color::Rgb(99, 200, 149);
const WARN: Color = Color::Rgb(240, 198, 116);
const ERR: Color = Color::Rgb(231, 112, 125);
const MUTED: Color = Color::Rgb(154, 163, 184);
const FAINT: Color = Color::Rgb(106, 115, 138);
const CODE: Color = Color::Rgb(152, 195, 240);

fn fg(c: Color) -> Style {
    Style::default().fg(c)
}
fn bold(c: Color) -> Style {
    Style::default().fg(c).add_modifier(Modifier::BOLD)
}
fn plain() -> Style {
    Style::default()
}

/// Cut `s` to `w` terminal columns, ending in an ellipsis if it was shortened.
fn fit(s: &str, w: usize) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if used + cw + 1 > w {
            break;
        }
        out.push(ch);
        used += cw;
    }
    out.push('…');
    out
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2)).max(1).min(area.width);
    let h = h.min(area.height.saturating_sub(2)).max(1).min(area.height);
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

/// Turn a pasted or dropped path into a file path: strips quotes, decodes `file://` URLs
/// (percent-escapes included) and shell-style backslash escapes such as `My\ File.txt`.
fn decode_path(raw: &str) -> String {
    let raw = raw.trim_end_matches(['\r', '\n']).trim();
    let raw = raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')).or_else(|| raw.strip_prefix('"').and_then(|r| r.strip_suffix('"'))).unwrap_or(raw);
    if let Some(url) = raw.strip_prefix("file://") {
        // file:///path or file://localhost/path
        let url = url.strip_prefix("localhost").unwrap_or(url);
        let b = url.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if b[i] == b'%'
                && i + 2 < b.len()
                && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
            {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
            out.push(b[i]);
            i += 1;
        }
        return String::from_utf8_lossy(&out).into_owned();
    }
    let expanded = match raw.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
        None => raw.to_string(),
    };
    if !expanded.contains('\\') || std::path::Path::new(&expanded).exists() {
        return expanded;
    }
    let mut out = String::with_capacity(expanded.len());
    let mut it = expanded.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ---------------------------------------------------------------- terminal
/// An interactive program (OpenCode, Aider) owns the terminal right now.
static JOB_RUNNING: AtomicBool = AtomicBool::new(false);

/// Raw mode, alternate screen and bracketed paste on. Alternate scroll is turned off: with it the
/// mouse wheel sends arrow keys, and Up in an empty box edits the last message.
fn term_enter() -> std::io::Result<()> {
    enable_raw_mode()?;
    let mut out = std::io::stdout();
    execute!(out, EnterAlternateScreen, EnableBracketedPaste)?;
    write!(out, "\x1b[?1007l")?;
    out.flush()
}

/// Undo `term_enter` and show the cursor. Every step is tried even if an earlier one fails.
fn term_leave() {
    let _ = disable_raw_mode();
    let mut out = std::io::stdout();
    let _ = execute!(out, DisableBracketedPaste);
    let _ = write!(out, "\x1b[?1007h");
    let _ = execute!(out, LeaveAlternateScreen);
    let _ = execute!(out, cursor::Show);
}

/// Once per process: restore the terminal on panic, and turn SIGTERM/SIGHUP into a clean quit.
fn install_guards() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            term_leave();
            prev(info);
        }));
        platform::signals::catch_terminal_signals();
        // The main loop normally sees the flag within one poll. With the terminal gone (SIGHUP) it can
        // be stuck inside crossterm's reader, which spins on a hung-up tty — so make sure we still exit.
        std::thread::spawn(|| {
            while !platform::signals::terminal_signalled() {
                std::thread::sleep(Duration::from_millis(100));
            }
            std::thread::sleep(Duration::from_millis(500));
            // while a program owns the terminal, its screen is not ours to reset
            if !JOB_RUNNING.load(Ordering::SeqCst) {
                term_leave();
            }
            std::process::exit(0);
        });
    });
}

// ---------------------------------------------------------------- text wrapping
type Seg = (String, Style);

/// Split into runs of spaces, runs of other characters, and single newlines.
fn tokens(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = 0;
    let mut kind = 0u8;
    for (i, c) in s.char_indices() {
        let k = if c == '\n' {
            3
        } else if c == ' ' {
            1
        } else {
            2
        };
        if k != kind || k == 3 {
            if i > start {
                out.push(&s[start..i]);
            }
            start = i;
            kind = k;
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Word-wrap styled text to `width` columns. Every line starts with a prefix span
/// (`first` on the first line, `rest` after), which callers may replace, e.g. with a list marker.
fn wrap_segs(segs: &[Seg], width: usize, first: Span<'static>, rest: &Span<'static>) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = vec![];
    let mut base = first.width();
    let mut w = base;
    let mut cur: Vec<Span<'static>> = vec![first];
    let width = width.max(rest.width() + 8);
    macro_rules! newline {
        () => {{
            lines.push(Line::from(std::mem::take(&mut cur)));
            cur.push(rest.clone());
            base = rest.width();
            w = base;
        }};
    }
    for (text, style) in segs {
        let text = text.replace('\t', "    ").replace('\r', "");
        for tok in tokens(&text) {
            if tok == "\n" {
                newline!();
                continue;
            }
            let tw = tok.width();
            if w + tw > width {
                if tok.starts_with(' ') {
                    // spaces at a wrap point are dropped
                    if w > base {
                        newline!();
                    }
                    continue;
                }
                if w > base {
                    newline!();
                }
                if w + tw > width {
                    // a single word longer than the line: break it by character
                    let mut piece = String::new();
                    let mut pw = 0;
                    for ch in tok.chars() {
                        let cw = ch.width().unwrap_or(0);
                        if w + pw + cw > width && pw > 0 {
                            cur.push(Span::styled(std::mem::take(&mut piece), *style));
                            newline!();
                            pw = 0;
                        }
                        piece.push(ch);
                        pw += cw;
                    }
                    cur.push(Span::styled(piece, *style));
                    w += pw;
                    continue;
                }
            }
            cur.push(Span::styled(tok.to_string(), *style));
            w += tw;
        }
    }
    lines.push(Line::from(cur));
    lines
}

fn md_segs(spans: &[md::Span], base: Style) -> Vec<Seg> {
    spans
        .iter()
        .map(|s| {
            let mut st = base;
            if s.bold {
                st = st.add_modifier(Modifier::BOLD);
            }
            if s.italic || s.math {
                st = st.add_modifier(Modifier::ITALIC);
            }
            if s.strike {
                st = st.add_modifier(Modifier::CROSSED_OUT);
            }
            if s.code {
                st = st.fg(CODE);
            }
            if s.url.is_some() {
                st = st.fg(ROSE).add_modifier(Modifier::UNDERLINED);
            }
            (s.text.clone(), st)
        })
        .collect()
}

fn spans_text(spans: &[md::Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect::<String>().replace('\n', " ")
}

/// Render parsed Markdown as terminal lines. Every line begins with the `indent` span.
fn md_lines(blocks: &[MdBlock], width: usize, indent: &str, base: Style, out: &mut Vec<Line<'static>>) {
    let pre = Span::raw(indent.to_string());
    for (bi, b) in blocks.iter().enumerate() {
        if bi > 0 {
            out.push(Line::from(pre.clone()));
        }
        match b {
            MdBlock::Para(spans) => out.extend(wrap_segs(&md_segs(spans, base), width, pre.clone(), &pre)),
            MdBlock::Heading(level, spans) => {
                let st = if *level <= 2 { bold(ROSE) } else { base.add_modifier(Modifier::BOLD) };
                let segs: Vec<Seg> = md_segs(spans, st).into_iter().map(|(t, s)| (t, s.add_modifier(Modifier::BOLD))).collect();
                out.extend(wrap_segs(&segs, width, pre.clone(), &pre));
            }
            MdBlock::Code { lang, code } => {
                let bar = Span::styled(format!("{indent}│ "), fg(FAINT));
                out.push(Line::from(vec![pre.clone(), Span::styled(format!("┌─ {}", if lang.is_empty() { "code" } else { lang }), fg(FAINT))]));
                for l in code.split('\n') {
                    // keep indentation: code is wrapped by character, never re-flowed
                    let l = l.replace('\t', "    ");
                    let room = width.saturating_sub(bar.width()).max(8);
                    let mut piece = String::new();
                    let mut pw = 0;
                    for ch in l.chars() {
                        let cw = ch.width().unwrap_or(0);
                        if pw + cw > room {
                            out.push(Line::from(vec![bar.clone(), Span::styled(std::mem::take(&mut piece), fg(CODE))]));
                            pw = 0;
                        }
                        piece.push(ch);
                        pw += cw;
                    }
                    out.push(Line::from(vec![bar.clone(), Span::styled(piece, fg(CODE))]));
                }
                out.push(Line::from(vec![pre.clone(), Span::styled("└─", fg(FAINT))]));
            }
            MdBlock::Math(raw) => {
                out.extend(wrap_segs(&[(raw.clone(), base.add_modifier(Modifier::ITALIC))], width, Span::raw(format!("{indent}  ")), &Span::raw(format!("{indent}  "))));
            }
            MdBlock::Quote(inner) => {
                let mut tmp = vec![];
                md_lines(inner, width, &format!("{indent}▎ "), fg(MUTED), &mut tmp);
                for l in &mut tmp {
                    if let Some(first) = l.spans.first_mut() {
                        first.style = fg(LILAC);
                    }
                }
                out.extend(tmp);
            }
            MdBlock::List { start, items } => {
                for (i, item) in items.iter().enumerate() {
                    let marker = match start {
                        Some(n) => format!("{}. ", n + i as u64),
                        None => "• ".to_string(),
                    };
                    let pad = " ".repeat(marker.width());
                    let prefix = format!("{indent}{pad}");
                    let mark = Span::styled(format!("{indent}{marker}"), fg(MUTED));
                    let mut tmp = vec![];
                    md_lines(item, width, &prefix, base, &mut tmp);
                    match tmp.first_mut() {
                        // the first span starts with the item's plain indent; anything after it
                        // (a quote bar, a nested marker, math indent) is kept
                        Some(l) => match l.spans.first_mut() {
                            Some(first) if first.content.starts_with(prefix.as_str()) => {
                                let rest = first.content[prefix.len()..].to_string();
                                if rest.is_empty() {
                                    *first = mark;
                                } else {
                                    first.content = rest.into();
                                    l.spans.insert(0, mark);
                                }
                            }
                            _ => l.spans.insert(0, mark),
                        },
                        None => tmp.push(Line::from(mark)),
                    }
                    out.extend(tmp);
                }
            }
            MdBlock::Rule => out.push(Line::from(vec![pre.clone(), Span::styled("─".repeat(width.saturating_sub(indent.width()).min(60)), fg(FAINT))])),
            MdBlock::Table { rows, header } => {
                let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
                let mut widths = vec![0usize; ncols];
                for r in rows {
                    for (ci, cell) in r.iter().enumerate() {
                        widths[ci] = widths[ci].max(spans_text(cell).width()).min(40);
                    }
                }
                for (ri, r) in rows.iter().enumerate() {
                    let mut spans = vec![pre.clone()];
                    for (ci, wd) in widths.iter().enumerate() {
                        let text = r.get(ci).map(|c| spans_text(c)).unwrap_or_default();
                        let text = fit(&text, *wd);
                        let fill = " ".repeat(wd.saturating_sub(text.width()));
                        let st = if *header && ri == 0 { base.add_modifier(Modifier::BOLD) } else { base };
                        if ci > 0 {
                            spans.push(Span::styled(" │ ", fg(FAINT)));
                        }
                        spans.push(Span::styled(format!("{text}{fill}"), st));
                    }
                    out.push(Line::from(spans));
                    if *header && ri == 0 {
                        let rule: Vec<String> = widths.iter().map(|w| "─".repeat(*w)).collect();
                        out.push(Line::from(vec![pre.clone(), Span::styled(rule.join("─┼─"), fg(FAINT))]));
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- line editor
/// Byte ranges of user-perceived characters, close to Unicode grapheme clusters without a new
/// dependency: a character plus any zero-width ones after it (combining marks, variation
/// selectors, ZWJ), the character after a ZWJ, emoji skin-tone modifiers, and flag pairs.
fn clusters(s: &str) -> Vec<(usize, usize)> {
    let is_ri = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let mut out: Vec<(usize, usize)> = vec![];
    let mut prev: Option<char> = None;
    let mut ris = 0;
    for (i, c) in s.char_indices() {
        let end = i + c.len_utf8();
        let joins = match (out.last(), prev) {
            (Some(_), Some(p)) if p != '\n' && c != '\n' => {
                c.width() == Some(0) || p == '\u{200D}' || ('\u{1F3FB}'..='\u{1F3FF}').contains(&c) || (is_ri(c) && is_ri(p) && ris == 1)
            }
            _ => false,
        };
        if joins {
            out.last_mut().unwrap().1 = end;
            if is_ri(c) {
                ris += 1;
            }
        } else {
            out.push((i, end));
            ris = usize::from(is_ri(c));
        }
        prev = Some(c);
    }
    out
}

#[derive(Default, Clone)]
struct Editor {
    text: String,
    cur: usize,
}

impl Editor {
    fn with(s: &str) -> Self {
        Editor { text: s.to_string(), cur: s.len() }
    }
    fn clear(&mut self) {
        self.text.clear();
        self.cur = 0;
    }
    fn insert(&mut self, s: &str) {
        let s = s.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
        self.text.insert_str(self.cur, &s);
        self.cur += s.len();
    }
    /// Start of the character cluster before the cursor.
    fn prev(&self) -> Option<usize> {
        clusters(&self.text[..self.cur]).last().map(|c| c.0)
    }
    /// End of the character cluster after the cursor.
    fn next(&self) -> Option<usize> {
        clusters(&self.text[self.cur..]).first().map(|c| self.cur + c.1)
    }
    fn line_start(&self) -> usize {
        self.text[..self.cur].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }
    fn line_end(&self) -> usize {
        self.text[self.cur..].find('\n').map(|i| self.cur + i).unwrap_or(self.text.len())
    }
    /// Wrapped rows, and `(byte, row, col)` for every cursor position.
    fn layout(&self, w: usize) -> (Vec<String>, Vec<(usize, usize, usize)>) {
        let w = w.max(4);
        let mut rows = vec![String::new()];
        let mut pos = vec![];
        let (mut r, mut c) = (0, 0);
        for (i, j) in clusters(&self.text) {
            let g = &self.text[i..j];
            if g == "\n" {
                pos.push((i, r, c));
                r += 1;
                c = 0;
                rows.push(String::new());
                continue;
            }
            // measured as a whole, the way ratatui draws it
            let cw = g.width();
            if c + cw > w {
                r += 1;
                c = 0;
                rows.push(String::new());
            }
            pos.push((i, r, c));
            rows[r].push_str(g);
            c += cw;
        }
        pos.push((self.text.len(), r, c));
        (rows, pos)
    }
    fn cursor_rc(&self, pos: &[(usize, usize, usize)]) -> (usize, usize) {
        // the cursor sits on a cluster boundary; if it ever doesn't, use the cluster it is inside
        pos.iter().rev().find(|p| p.0 <= self.cur).map(|p| (p.1, p.2)).unwrap_or((0, 0))
    }
    /// Move the cursor a wrapped row up or down. False if there is no such row.
    fn vertical(&mut self, w: usize, down: bool) -> bool {
        let (_, pos) = self.layout(w);
        let (r, c) = self.cursor_rc(&pos);
        let target = if down { r + 1 } else if r == 0 { return false } else { r - 1 };
        let best = pos.iter().filter(|p| p.1 == target).min_by_key(|p| p.2.abs_diff(c));
        match best {
            Some(p) => {
                self.cur = p.0;
                true
            }
            None => false,
        }
    }
    /// Editing keys shared by the composer and prompts. True if the key was used.
    fn key(&mut self, k: &KeyEvent, w: usize) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Char(c) if !ctrl && !alt => self.insert(c.encode_utf8(&mut [0; 4])),
            KeyCode::Backspace => {
                if let Some(i) = self.prev() {
                    self.text.replace_range(i..self.cur, "");
                    self.cur = i;
                }
            }
            KeyCode::Delete => {
                if let Some(j) = self.next() {
                    self.text.replace_range(self.cur..j, "");
                }
            }
            KeyCode::Left => self.cur = self.prev().unwrap_or(0),
            KeyCode::Right => self.cur = self.next().unwrap_or(self.text.len()),
            KeyCode::Home => self.cur = self.line_start(),
            KeyCode::End => self.cur = self.line_end(),
            KeyCode::Char('a') if ctrl => self.cur = self.line_start(),
            KeyCode::Char('e') if ctrl => self.cur = self.line_end(),
            KeyCode::Char('u') if ctrl => {
                let s = self.line_start();
                self.text.replace_range(s..self.cur, "");
                self.cur = s;
            }
            KeyCode::Char('k') if ctrl => {
                let e = self.line_end();
                self.text.replace_range(self.cur..e, "");
            }
            KeyCode::Char('w') if ctrl => {
                let head = self.text[..self.cur].trim_end();
                let s = head.char_indices().rev().find(|(_, c)| c.is_whitespace()).map(|(i, c)| i + c.len_utf8()).unwrap_or(0);
                self.text.replace_range(s..self.cur, "");
                self.cur = s;
            }
            KeyCode::Up => return self.vertical(w, false),
            KeyCode::Down => return self.vertical(w, true),
            _ => return false,
        }
        true
    }
}

// ---------------------------------------------------------------- state
#[derive(Clone)]
enum Act {
    NewChat,
    Stop,
    StartModel,
    StopModel,
    CtxMenu,
    SetCtx(u64),
    /// How Glimmer runs, and one of its presets.
    RunsMenu,
    SetRuns(String),
    /// One local model stops for this one.
    Switch(String),
    ToggleThink,
    ToggleReasoning,
    Compact,
    Retry,
    EditLast,
    Branch(bool),
    Rename,
    Delete,
    DeleteNow,
    Pin,
    MoveMenu,
    Move(Option<String>),
    NewFolder(bool),
    DeleteFolderMenu,
    DeleteFolder(String),
    GenTitle,
    Export,
    /// Export again after the user agreed to replace an existing file.
    ExportOverwrite(String, String),
    Instructions,
    PresetMenu,
    Preset(String),
    Settings,
    ProfileMenu,
    Profile(usize),
    Log,
    Attach,
    ClearAttach,
    /// Put a kept (rejected) message back into the box.
    RestoreStash,
    CopyLast,
    OpenCode,
    Aider,
    Sidebar,
    Help,
    Detach,
    ShutdownMenu,
    Shutdown(bool),
    /// "Remember this" on message `idx`: a prompt to edit the fact, then saved by the daemon.
    Remember(usize),
    UndoRemember,
    ToggleMemory,
    EditMemory,
    SearchChats,
    /// Open a search result.
    OpenFound(String),
}

#[derive(Clone, Copy)]
enum Kind {
    Bool,
    F32 { step: f64, min: f64, max: f64 },
    U32 { step: u64, min: u64, max: u64 },
    Seed,
    Text,
}

const SETTINGS: [(&str, &str, Kind); 15] = [
    ("thinking", "Think before answering", Kind::Bool),
    ("memory", "Use memory (the facts you saved) in every chat", Kind::Bool),
    ("temperature", "Temperature", Kind::F32 { step: 0.05, min: 0.0, max: 1.5 }),
    ("top_p", "Top-p", Kind::F32 { step: 0.05, min: 0.1, max: 1.0 }),
    ("min_p", "Min-p", Kind::F32 { step: 0.01, min: 0.0, max: 0.5 }),
    ("repeat_penalty", "Repeat penalty", Kind::F32 { step: 0.02, min: 1.0, max: 1.5 }),
    ("max_tokens", "Max reply tokens (0 = unlimited)", Kind::U32 { step: 256, min: 0, max: 32768 }),
    ("seed", "Seed (empty = random)", Kind::Seed),
    ("system", "System prompt for every chat", Kind::Text),
    ("auto_compact", "Auto-compact when context fills", Kind::Bool),
    ("compact_at", "Compact at % of context", Kind::U32 { step: 5, min: 50, max: 95 }),
    ("auto_start", "Start the model when sending", Kind::Bool),
    ("idle_unload_mins", "Unload model after idle minutes (0 = never)", Kind::U32 { step: 5, min: 0, max: 120 }),
    ("auto_title", "Generate chat titles automatically", Kind::Bool),
    ("notify_done", "Desktop notification when nobody is attached", Kind::Bool),
];

enum After {
    Rename,
    NewFolder(bool),
    Export,
    Instructions,
    Attach,
    Setting(&'static str, Kind),
    Remember(usize),
    Memory,
    Search,
}

impl After {
    /// Instructions, the system prompt and the memory note take several lines; names, paths and
    /// numbers take one.
    fn multiline(&self) -> bool {
        matches!(self, After::Instructions | After::Memory | After::Setting(_, Kind::Text))
    }
}

enum Modal {
    None,
    Pick { title: String, items: Vec<(String, Act)>, filter: String, sel: usize },
    Prompt { title: String, ed: Editor, then: After },
    Confirm { text: String, act: Act },
    Text { title: String, lines: Vec<String>, scroll: usize, log: bool },
    Settings { sel: usize },
}

#[derive(PartialEq)]
enum Focus {
    Input,
    List,
}

/// What Esc does in the message box right now (the hints are built from this too).
#[derive(PartialEq)]
enum EscDoes {
    JumpToEnd,
    Stop,
    CancelEdit,
    Nothing,
}

/// Narrower than this, the chat list is not drawn beside the conversation.
const SIDEBAR_MIN_W: u16 = 72;

/// This many plain keys arriving at once can only be a paste from a terminal without bracketed paste.
const PASTE_BURST: usize = 32;

/// Without bracketed paste, a paste arrives as a stream of key presses. Used only while the message
/// box has focus and no window is open (`composer`). The batch is taken as pasted text if it holds an
/// Enter before its last key (it would otherwise send part of the text), is long, or follows right
/// after a paste (`tail`). Returns the text and whether a final Enter should still send it, so plain
/// characters ending in one Enter behave like typing and pressing Enter. `None`: handle the keys one by one.
fn burst_text(batch: &[Event], composer: bool, tail: bool) -> Option<(String, bool)> {
    if !composer {
        return None;
    }
    let mut text = String::new();
    for ev in batch {
        match ev {
            Event::Key(k) if k.kind == KeyEventKind::Release => {}
            Event::Key(k) if !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => match k.code {
                KeyCode::Char(c) => text.push(c),
                KeyCode::Enter => text.push('\n'),
                KeyCode::Tab => text.push('\t'),
                _ => return None,
            },
            _ => return None,
        }
    }
    let n = text.chars().count();
    let body = text.strip_suffix('\n').unwrap_or(&text);
    if body.contains('\n') {
        Some((text, false))
    } else if n >= PASTE_BURST || (tail && !body.is_empty()) {
        Some((body.to_string(), body.len() < text.len()))
    } else {
        None
    }
}

/// Windows reports AltGr as Ctrl+Alt (its console sets LEFT_CTRL and RIGHT_ALT, and crossterm
/// passes that on), so `@ { } [ ] \ | ~ €` on German, French, Nordic… layouts, Polish `ą ł ń` and
/// Lithuanian digits arrive as Ctrl+Alt+key. Such a key is typed text unless its character is an
/// ASCII letter: the shortcuts are Ctrl+letter, and an AltGr combination the layout doesn't map
/// arrives as the key's own letter.
fn altgr_text(mut k: KeyEvent) -> KeyEvent {
    let both = KeyModifiers::CONTROL | KeyModifiers::ALT;
    if let KeyCode::Char(c) = k.code {
        if k.modifiers.contains(both) && !c.is_ascii_alphabetic() && !c.is_control() {
            k.modifiers.remove(both);
        }
    }
    k
}

/// Size limits checked when a file is attached; the daemon reads and checks it fully at send.
const TEXT_LIMIT: u64 = 2_000_000;
const PDF_LIMIT: u64 = 200_000_000;
const IMAGE_LIMIT: u64 = 50_000_000;

/// Cheap checks for an attachment, so obvious mistakes are caught when the file is added: no
/// converting or decoding here (that would freeze the screen), only the size and a look for NUL
/// bytes in the first 8 KB of what should be text.
fn check_attachment(p: &std::path::Path) -> Result<(), String> {
    use std::io::Read;
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let meta = std::fs::metadata(p).map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name}: not a file"));
    }
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let (limit, what) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" => (IMAGE_LIMIT, "50 MB for an image"),
        "pdf" => (PDF_LIMIT, "200 MB for a PDF"),
        _ => (TEXT_LIMIT, "2 MB of text"),
    };
    if meta.len() > limit {
        return Err(format!("{name}: too large (max {what})"));
    }
    if limit == TEXT_LIMIT {
        let mut head = Vec::with_capacity(8192);
        std::fs::File::open(p).and_then(|f| f.take(8192).read_to_end(&mut head)).map_err(|e| format!("{name}: {e}"))?;
        if head.contains(&0) {
            return Err(format!("{name}: binary files aren't supported"));
        }
    }
    Ok(())
}

/// `add` placed under `draft`, separated by a blank line (or alone if the draft is empty).
fn append_draft(draft: &str, add: &str) -> String {
    if draft.trim().is_empty() { add.to_string() } else { format!("{}\n\n{add}", draft.trim_end()) }
}

/// Text typed into a one-line prompt (a name or a path), with any line breaks made spaces.
fn one_line(s: &str) -> String {
    s.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

enum Row {
    Head(String),
    Chat(usize, bool),
}

/// An interactive program to run in this terminal while the TUI steps aside.
struct Job {
    program: PathBuf,
    args: Vec<String>,
    env: (String, String),
    label: String,
}

struct Tui {
    stream: Stream,
    rx: Receiver<Option<Ev>>,
    st: Option<StateView>,
    metas: Vec<ChatMeta>,
    folders: Vec<String>,
    cur: Option<String>,
    chat: Option<Chat>,
    input: Editor,
    files: Vec<String>,
    edit: Option<usize>,
    /// A rejected message that arrived while the box held something else (text, files).
    stash: Option<(String, Vec<String>)>,
    focus: Focus,
    sidebar: bool,
    list_sel: usize,
    list_filter: String,
    filtering: bool,
    /// Lines scrolled up from the bottom; 0 follows new text.
    scroll: usize,
    show_thoughts: bool,
    modal: Modal,
    toast: Option<(String, bool, Instant)>,
    cache: Vec<(u64, Vec<Line<'static>>)>,
    lines: Vec<Line<'static>>,
    lines_w: usize,
    lines_dirty: bool,
    msg_h: usize,
    input_w: usize,
    /// Wrap width of the open prompt's editor, as last drawn.
    prompt_w: usize,
    /// When the last burst of keys was taken as pasted text; a short tail right after it is too.
    last_burst: Option<Instant>,
    job: Option<Job>,
    warned_version: bool,
    quit: bool,
    exit_msg: Option<String>,
}

pub fn run() -> Result<(), String> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(format!("{CLI} tui needs a terminal — run it directly, without redirecting its input or output"));
    }
    let stream = daemon::connect_or_start()?;
    let rx = daemon::reader(&stream).map_err(|e| e.to_string())?;
    install_guards();
    let setup = term_enter().and_then(|_| ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(std::io::stdout())));
    let mut term = match setup {
        Ok(t) => t,
        Err(e) => {
            term_leave();
            return Err(format!("couldn't set up the terminal: {e}"));
        }
    };
    let mut app = Tui::new(stream, rx);
    let res = app.main_loop(&mut term);
    term_leave();
    if let Some(m) = &app.exit_msg {
        println!("{m}");
    }
    res
}

impl Tui {
    fn new(stream: Stream, rx: Receiver<Option<Ev>>) -> Self {
        let mut t = Tui {
            stream,
            rx,
            st: None,
            metas: vec![],
            folders: vec![],
            cur: None,
            chat: None,
            input: Editor::default(),
            files: vec![],
            edit: None,
            stash: None,
            focus: Focus::Input,
            sidebar: true,
            list_sel: 0,
            list_filter: String::new(),
            filtering: false,
            scroll: 0,
            show_thoughts: false,
            modal: Modal::None,
            toast: None,
            cache: vec![],
            lines: vec![],
            lines_w: 0,
            lines_dirty: true,
            msg_h: 10,
            input_w: 40,
            prompt_w: 60,
            last_burst: None,
            job: None,
            warned_version: false,
            quit: false,
            exit_msg: None,
        };
        t.cmd(Cmd::NewChat);
        t
    }

    fn cmd(&mut self, c: Cmd) {
        if daemon::send(&mut self.stream, &c).is_err() {
            self.exit_msg = Some("Lost the connection to the daemon.".into());
            self.quit = true;
        }
    }
    fn say(&mut self, t: impl Into<String>) {
        self.toast = Some((t.into(), false, Instant::now()));
    }
    fn err(&mut self, t: impl Into<String>) {
        self.toast = Some((t.into(), true, Instant::now()));
    }

    // ------------------------------------------------------------ derived state
    fn status(&self) -> Status {
        self.st.as_ref().map(|s| s.status).unwrap_or(Status::Stopped)
    }
    fn setting(&self, key: &str) -> Value {
        self.st.as_ref().map(|s| s.settings[key].clone()).unwrap_or(Value::Null)
    }
    fn flag(&self, key: &str) -> bool {
        self.setting(key).as_bool().unwrap_or(false)
    }
    fn live_here(&self) -> bool {
        self.cur.is_some() && self.st.as_ref().is_some_and(|s| s.live_chat == self.cur)
    }
    fn busy(&self) -> bool {
        self.st.as_ref().is_some_and(|s| s.live_chat.is_some() || s.compacting.is_some())
    }
    fn queued(&self) -> bool {
        self.st.as_ref().is_some_and(|s| s.queued)
    }
    /// A reply (false) or compaction (true) running in a chat other than the open one, with its title.
    fn busy_elsewhere(&self) -> Option<(String, bool)> {
        let st = self.st.as_ref()?;
        let (id, compacting) = match (&st.live_chat, &st.compacting) {
            (Some(id), _) if Some(id) != self.cur.as_ref() => (id, false),
            (_, Some(id)) if Some(id) != self.cur.as_ref() => (id, true),
            _ => return None,
        };
        let title = self.metas.iter().find(|m| &m.id == id).map(|m| m.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "another chat".into());
        Some((title, compacting))
    }
    /// A reply, queued message or compaction in this chat that Esc can cancel.
    fn stoppable(&self) -> bool {
        self.live_here() || self.queued() || (self.cur.is_some() && self.st.as_ref().is_some_and(|s| s.compacting == self.cur))
    }
    fn esc_does(&self) -> EscDoes {
        if self.scroll > 0 {
            EscDoes::JumpToEnd
        } else if self.stoppable() {
            EscDoes::Stop
        } else if self.edit.is_some() {
            EscDoes::CancelEdit
        } else {
            EscDoes::Nothing
        }
    }
    /// Leave edit mode, dropping the edited text (a plain draft is left alone).
    fn abandon_edit(&mut self) {
        if self.edit.take().is_some() {
            self.input.clear();
        }
    }
    fn has_msgs(&self) -> bool {
        self.chat.as_ref().is_some_and(|c| !c.messages.is_empty())
    }
    fn n_ctx(&self) -> u64 {
        self.st.as_ref().map(|s| s.n_ctx).unwrap_or(0).max(1)
    }

    fn rows(&self) -> Vec<Row> {
        let q = self.list_filter.to_lowercase();
        let ok = |m: &ChatMeta| q.is_empty() || m.title.to_lowercase().contains(&q);
        let mut rows = vec![];
        let pinned: Vec<usize> = self.metas.iter().enumerate().filter(|(_, m)| m.pinned && ok(m)).map(|(i, _)| i).collect();
        if !pinned.is_empty() {
            rows.push(Row::Head("Pinned".into()));
            rows.extend(pinned.into_iter().map(|i| Row::Chat(i, false)));
        }
        for f in &self.folders {
            let inside: Vec<usize> =
                self.metas.iter().enumerate().filter(|(_, m)| !m.pinned && m.folder.as_deref() == Some(f.as_str()) && ok(m)).map(|(i, _)| i).collect();
            if inside.is_empty() && !q.is_empty() {
                continue;
            }
            rows.push(Row::Head(format!("▾ {f}")));
            rows.extend(inside.into_iter().map(|i| Row::Chat(i, true)));
        }
        let rest: Vec<usize> = self
            .metas
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.pinned && m.folder.as_ref().is_none_or(|f| !self.folders.contains(f)) && ok(m))
            .map(|(i, _)| i)
            .collect();
        if !rest.is_empty() {
            rows.push(Row::Head("Chats".into()));
            rows.extend(rest.into_iter().map(|i| Row::Chat(i, false)));
        }
        rows
    }
    /// Chats in the order the sidebar shows them.
    fn order(&self) -> Vec<usize> {
        self.rows().into_iter().filter_map(|r| if let Row::Chat(i, _) = r { Some(i) } else { None }).collect()
    }

    // ------------------------------------------------------------ daemon events
    fn on_ev(&mut self, ev: Ev) {
        match ev {
            Ev::State(s) => {
                if !self.warned_version && s.version != env!("CARGO_PKG_VERSION") {
                    self.warned_version = true;
                    self.err(format!("The daemon is v{} but this client is v{} — run `{CLI} stop` and reattach", s.version, env!("CARGO_PKG_VERSION")));
                }
                // the last message shows a "working" line only while its reply is streaming
                if self.st.as_ref().map(|o| &o.live_chat) != Some(&s.live_chat) {
                    self.lines_dirty = true;
                }
                self.st = Some(s);
            }
            Ev::Chats { chats, folders } => {
                // keep the highlight on the same chat when the list reorders (pin, new reply)
                let sel_id = self.order().get(self.list_sel).map(|&i| self.metas[i].id.clone());
                self.metas = chats;
                self.folders = folders;
                let order = self.order();
                self.list_sel = match sel_id.and_then(|id| order.iter().position(|&i| self.metas[i].id == id)) {
                    Some(p) => p,
                    None => self.list_sel.min(order.len().saturating_sub(1)),
                };
            }
            Ev::Created { id } => {
                self.abandon_edit();
                self.cur = Some(id);
                self.chat = None;
                self.scroll = 0;
                self.cache.clear();
                self.lines_dirty = true;
            }
            Ev::Chat { chat } => {
                if self.cur.as_deref() == Some(chat.id.as_str()) {
                    self.chat = Some(*chat);
                    self.cache.clear();
                    self.lines_dirty = true;
                }
            }
            Ev::Delta { chat_id, reasoning, content } => {
                if self.cur.as_deref() == Some(chat_id.as_str()) {
                    if let Some(m) = self.chat.as_mut().and_then(|c| c.messages.last_mut()).filter(|m| m.role == "assistant") {
                        m.reasoning.push_str(&reasoning);
                        m.content.push_str(&content);
                        self.lines_dirty = true;
                    }
                }
            }
            Ev::Toast { text, err } => self.toast = Some((text, err, Instant::now())),
            Ev::Log { text } => {
                let lines: Vec<String> = text.lines().map(String::from).collect();
                self.modal = Modal::Text { title: "Server log — r refresh · Esc close".into(), scroll: usize::MAX, lines, log: true };
            }
            Ev::SendRejected { chat_id, text, files, edit, reason, .. } => {
                // put the message back; if something new has been typed since, keep it aside instead
                if self.input.text.trim().is_empty() && self.files.is_empty() {
                    let here = self.cur.as_deref() == Some(chat_id.as_str());
                    self.input = Editor::with(&text);
                    self.files = files;
                    // an edit index only means something in the chat it came from
                    self.edit = if here { edit } else { None };
                    self.focus = Focus::Input;
                    self.err(reason);
                } else {
                    // one slot: a second rejection is added to the first, so nothing is lost
                    let (old_text, mut old_files) = self.stash.take().unwrap_or_default();
                    for f in files {
                        if !old_files.contains(&f) {
                            old_files.push(f);
                        }
                    }
                    self.stash = Some((append_draft(&old_text, &text), old_files));
                    self.err(format!("{reason} — your message was kept: Ctrl+P → Restore unsent message"));
                }
            }
            Ev::NoChat { id } => {
                if self.cur.as_deref() == Some(id.as_str()) {
                    // keep any text as a plain draft (it may be a rejected edit that was just put back)
                    self.edit = None;
                    self.cur = None;
                    self.chat = None;
                    self.scroll = 0;
                    self.cache.clear();
                    self.lines_dirty = true;
                    self.cmd(Cmd::NewChat);
                }
                self.err("That chat no longer exists");
            }
            Ev::Found { query, hits } => {
                if hits.is_empty() {
                    self.err(format!("No chats match “{query}”"));
                } else {
                    let items = hits
                        .into_iter()
                        .map(|h| (format!("{}  —  {}", h.title, h.snippet), Act::OpenFound(h.id)))
                        .collect();
                    self.pick(&format!("Chats matching “{query}”"), items);
                }
            }
            Ev::AskSwitch { id, from, to, why } => {
                self.modal = Modal::Confirm { text: format!("{why} Stop {from} and start {to}?"), act: Act::Switch(id) };
            }
            Ev::ExportExists { chat_id, path } => {
                let name = PathBuf::from(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
                self.modal = Modal::Confirm { text: format!("“{name}” already exists. Replace it?"), act: Act::ExportOverwrite(chat_id, path) };
            }
            Ev::Bye => {
                self.exit_msg = Some("The daemon was shut down.".into());
                self.quit = true;
            }
        }
    }

    fn open(&mut self, id: String) {
        if self.cur.as_deref() != Some(id.as_str()) {
            // an edit belongs to the chat it was started in
            self.abandon_edit();
        }
        self.cur = Some(id.clone());
        self.chat = None;
        self.scroll = 0;
        self.cache.clear();
        self.lines_dirty = true;
        self.cmd(Cmd::OpenChat { id });
    }

    // ------------------------------------------------------------ actions
    fn send(&mut self) {
        let Some(id) = self.cur.clone() else { return };
        let text = self.input.text.trim().to_string();
        if text.is_empty() && self.files.is_empty() {
            return;
        }
        if self.queued() {
            self.err("A message is already waiting for the model to load — Esc cancels it");
            return;
        }
        if self.busy() {
            self.busy_err();
            return;
        }
        let st = self.status();
        let remote = self.st.as_ref().is_some_and(|s| s.is_remote);
        if st != Status::Ready && !remote && !self.flag("auto_start") {
            self.err("Start the model first (Ctrl+G)");
            return;
        }
        if st == Status::Stopping {
            self.err("The model is stopping — try again in a moment");
            return;
        }
        let files = std::mem::take(&mut self.files);
        let edit = self.edit.take();
        self.cmd(Cmd::Send { chat_id: id, text, files, edit });
        self.input.clear();
        self.scroll = 0;
    }

    /// Say why nothing can be sent right now, and how to stop what is running.
    fn busy_err(&mut self) {
        match self.busy_elsewhere() {
            Some((title, false)) => self.err(format!("Busy — a reply is running in “{title}” · Ctrl+P → Stop the reply there, or open that chat and press Esc")),
            Some((title, true)) => self.err(format!("Busy — “{title}” is being compacted · Ctrl+P → Stop it, or open that chat and press Esc")),
            None => self.err("Busy — wait for the current reply (Esc stops it)"),
        }
    }

    /// Attach a file. `Ok(false)` if `raw` isn't a path to a file; `Err` if it is one that is plainly
    /// unusable (too large, binary). Only cheap checks here; the daemon reads it fully at send.
    fn attach(&mut self, raw: &str) -> Result<bool, String> {
        let raw = decode_path(raw);
        if raw.is_empty() {
            return Ok(false);
        }
        let p = match crate::platform::fs::canonicalize(std::path::Path::new(&raw)) {
            Ok(p) if p.is_file() => p,
            _ => return Ok(false),
        };
        let s = p.to_string_lossy().into_owned();
        if !self.files.contains(&s) {
            check_attachment(&p)?;
            self.files.push(s);
        }
        Ok(true)
    }

    fn last_assistant(&self) -> Option<(usize, &Message)> {
        let c = self.chat.as_ref()?;
        let i = c.messages.len().checked_sub(1)?;
        Some((i, &c.messages[i])).filter(|(_, m)| m.role == "assistant")
    }

    fn pick(&mut self, title: &str, items: Vec<(String, Act)>) {
        self.modal = Modal::Pick { title: title.into(), items, filter: String::new(), sel: 0 };
    }
    fn prompt(&mut self, title: &str, initial: &str, then: After) {
        self.modal = Modal::Prompt { title: title.into(), ed: Editor::with(initial), then };
    }

    fn palette(&self) -> Vec<(String, Act)> {
        let mut v: Vec<(String, Act)> = vec![];
        let mut add = |l: &str, a: Act| v.push((l.to_string(), a));
        let st = self.st.as_ref();
        let remote = st.is_some_and(|s| s.is_remote);
        let running = self.status().running();
        let has = self.has_msgs();
        add("New chat  (Ctrl+N)", Act::NewChat);
        if self.live_here() {
            add("Stop generating  (Esc)", Act::Stop);
        }
        // Stop is global in the daemon, so a reply in another chat can be stopped from here
        if let Some((title, compacting)) = self.busy_elsewhere() {
            add(&if compacting { format!("Stop compacting “{title}”") } else { format!("Stop the reply in “{title}”") }, Act::Stop);
        }
        if self.stash.is_some() {
            add("Restore unsent message", Act::RestoreStash);
        }
        if !remote {
            if running {
                add("Stop model  (Ctrl+G)", Act::StopModel);
            } else {
                add("Start model  (Ctrl+G)", Act::StartModel);
                if st.is_some_and(|s| s.preset.is_some()) {
                    add("How it runs…", Act::RunsMenu);
                } else {
                    add("Context size…", Act::CtxMenu);
                }
            }
        }
        add(if self.flag("thinking") { "Thinking: turn off  (Ctrl+T)" } else { "Thinking: turn on  (Ctrl+T)" }, Act::ToggleThink);
        add(if self.show_thoughts { "Hide the model's reasoning  (Ctrl+R)" } else { "Show the model's reasoning  (Ctrl+R)" }, Act::ToggleReasoning);
        add("Attach file…", Act::Attach);
        if !self.files.is_empty() {
            add("Clear attachments", Act::ClearAttach);
        }
        if has {
            add("Retry last reply (keeps the old version)", Act::Retry);
            add("Edit last message  (↑ in an empty box)", Act::EditLast);
            if self.chat.as_ref().is_some_and(|c| c.messages.iter().any(|m| m.siblings.len() > 1)) {
                add("Previous version of the last branch", Act::Branch(false));
                add("Next version of the last branch", Act::Branch(true));
            }
            add("Copy last reply", Act::CopyLast);
            add("Compact conversation", Act::Compact);
            add("Rename chat…", Act::Rename);
            add("Generate title", Act::GenTitle);
            add(if self.chat.as_ref().is_some_and(|c| c.pinned) { "Unpin chat" } else { "Pin chat" }, Act::Pin);
            add("Move to folder…", Act::MoveMenu);
            add("Export as Markdown…", Act::Export);
        }
        add("Chat instructions…", Act::Instructions);
        add("Apply a prompt preset…", Act::PresetMenu);
        if let Some(c) = &self.chat {
            if let Some(i) = c.messages.iter().rposition(|m| m.role == "user" && !m.content.trim().is_empty()) {
                add("Remember something from your last message…", Act::Remember(i));
            }
            if let Some(i) = c.messages.iter().rposition(|m| m.role == "assistant" && !m.content.trim().is_empty()) {
                add("Remember something from the last reply…", Act::Remember(i));
            }
            if c.messages.iter().any(|m| !m.remembered.is_empty()) {
                add("Undo the last fact remembered in this chat", Act::UndoRemember);
            }
        }
        add(if self.flag("memory") { "Memory: turn off" } else { "Memory: turn on" }, Act::ToggleMemory);
        add("Edit memory…", Act::EditMemory);
        add("Search all chats…", Act::SearchChats);
        if has {
            add("Delete chat", Act::Delete);
        }
        add("New folder…", Act::NewFolder(false));
        if !self.folders.is_empty() {
            add("Delete folder…", Act::DeleteFolderMenu);
        }
        add("Settings  (Ctrl+O)", Act::Settings);
        if st.is_some_and(|s| s.profiles.len() > 1) {
            add("Switch model profile…", Act::ProfileMenu);
        }
        add("Server log  (Ctrl+L)", Act::Log);
        add("Open OpenCode in this directory", Act::OpenCode);
        add("Open Aider in this directory", Act::Aider);
        add("Toggle chat list  (Ctrl+B)", Act::Sidebar);
        add("Keyboard help  (F1)", Act::Help);
        add("Detach — leave everything running  (Ctrl+Q)", Act::Detach);
        add("Shut down the daemon…", Act::ShutdownMenu);
        v
    }

    fn run_act(&mut self, a: Act) {
        let cur = self.cur.clone();
        match a {
            Act::NewChat => {
                self.focus = Focus::Input;
                self.cmd(Cmd::NewChat);
            }
            Act::Stop => self.cmd(Cmd::Stop),
            Act::StartModel => self.cmd(Cmd::StartModel),
            Act::StopModel => self.cmd(Cmd::StopModel),
            Act::CtxMenu => {
                let items = CTX_CHOICES.iter().map(|(v, a, b)| (format!("{a} context · {b}"), Act::SetCtx(*v))).collect();
                self.pick("Context size", items);
            }
            Act::SetCtx(v) => self.cmd(Cmd::SetCtx { ctx: v }),
            Act::RunsMenu => {
                let items = Preset::ALL.iter().map(|p| (format!("{} · {}", p.name(), p.hint()), Act::SetRuns(p.key().into()))).collect();
                self.pick("How Glimmer runs", items);
            }
            Act::SetRuns(preset) => {
                if let Some(id) = self.st.as_ref().and_then(|s| s.local.as_ref()).map(|l| l.id.clone()) {
                    self.cmd(Cmd::SetPreset { id, preset });
                }
            }
            Act::Switch(id) => self.cmd(Cmd::SwitchModel { id }),
            Act::ToggleThink => {
                let on = !self.flag("thinking");
                // set it locally too, so a second press before the daemon's echo flips it back
                if let Some(st) = self.st.as_mut() {
                    st.settings["thinking"] = json!(on);
                }
                self.cmd(Cmd::SetSetting { key: "thinking".into(), value: json!(on) });
                self.say(if on { "Thinking on" } else { "Thinking off" });
            }
            Act::ToggleReasoning => {
                self.show_thoughts = !self.show_thoughts;
                self.lines_dirty = true;
            }
            Act::Remember(i) => {
                let text = self.chat.as_ref().and_then(|c| c.messages.get(i)).map(|m| memory::draft_from(&m.content, 280)).unwrap_or_default();
                self.prompt("Remember this (edit it to one fact, then Enter)", &text, After::Remember(i));
            }
            Act::UndoRemember => {
                let last = self.chat.as_ref().and_then(|c| c.messages.iter().enumerate().rev().find_map(|(i, m)| m.remembered.last().map(|f| (i, f.clone()))));
                if let (Some(id), Some((idx, fact))) = (cur, last) {
                    self.cmd(Cmd::Forget { chat_id: id, idx, fact });
                }
            }
            Act::ToggleMemory => {
                let on = !self.flag("memory");
                if let Some(st) = self.st.as_mut() {
                    st.settings["memory"] = json!(on);
                }
                self.cmd(Cmd::SetSetting { key: "memory".into(), value: json!(on) });
                self.say(if on { "Memory on" } else { "Memory off" });
            }
            Act::EditMemory => match memory::read() {
                Ok(t) => self.prompt("Memory — one fact per line (Alt+Enter new line, Enter saves)", t.trim_end(), After::Memory),
                Err(e) => self.err(e),
            },
            Act::SearchChats => self.prompt("Search all chats", "", After::Search),
            Act::OpenFound(id) => self.open(id),
            Act::Compact => {
                // the daemon refuses these silently; the hint line shows when compaction really runs
                if self.busy() {
                    self.busy_err();
                } else if self.chat.as_ref().is_none_or(|c| c.messages.len() < 2) {
                    self.err("Nothing to compact yet");
                } else if let Some(id) = cur {
                    self.cmd(Cmd::Compact { chat_id: id });
                }
            }
            Act::Retry => match (cur, self.last_assistant().map(|(i, _)| i)) {
                (Some(id), Some(idx)) => self.cmd(Cmd::Retry { chat_id: id, idx }),
                _ => self.err("There is no reply to retry"),
            },
            Act::EditLast => {
                let last = self.chat.as_ref().and_then(|c| c.messages.iter().rposition(|m| m.role == "user").map(|i| (i, c.messages[i].content.clone())));
                if let Some((i, text)) = last {
                    self.input = Editor::with(&text);
                    self.edit = Some(i);
                    self.focus = Focus::Input;
                }
            }
            Act::Branch(next) => {
                let hit = self.chat.as_ref().and_then(|c| c.messages.iter().rposition(|m| m.siblings.len() > 1).map(|i| (i, c.messages[i].sibling_idx, c.messages[i].siblings.len())));
                if let (Some(id), Some((idx, at, n))) = (cur, hit) {
                    let target = if next { (at + 1) % n } else { (at + n - 1) % n };
                    self.cmd(Cmd::SwitchBranch { chat_id: id, idx, target });
                }
            }
            Act::Rename => {
                let t = self.chat.as_ref().map(|c| c.title.clone()).unwrap_or_default();
                self.prompt("Rename chat", &t, After::Rename);
            }
            Act::Delete => {
                let t = self.chat.as_ref().map(|c| c.title.clone()).unwrap_or_default();
                self.modal = Modal::Confirm { text: format!("Delete “{t}” for good?"), act: Act::DeleteNow };
            }
            Act::DeleteNow => {
                if let Some(id) = cur {
                    self.cmd(Cmd::Delete { chat_id: id });
                    self.cmd(Cmd::NewChat);
                }
            }
            Act::Pin => {
                if let Some(id) = cur {
                    self.cmd(Cmd::TogglePin { chat_id: id });
                }
            }
            Act::MoveMenu => {
                let mut items: Vec<(String, Act)> = self.folders.iter().map(|f| (f.clone(), Act::Move(Some(f.clone())))).collect();
                items.push(("(no folder)".into(), Act::Move(None)));
                items.push(("New folder…".into(), Act::NewFolder(true)));
                self.pick("Move to folder", items);
            }
            Act::Move(f) => {
                if let Some(id) = cur {
                    self.cmd(Cmd::MoveToFolder { chat_id: id, folder: f });
                }
            }
            Act::NewFolder(move_cur) => self.prompt("New folder name", "", After::NewFolder(move_cur)),
            Act::DeleteFolderMenu => {
                let items = self.folders.iter().map(|f| (format!("{f}  (its chats are kept)"), Act::DeleteFolder(f.clone()))).collect();
                self.pick("Delete folder", items);
            }
            Act::DeleteFolder(f) => self.cmd(Cmd::DeleteFolder { name: f }),
            Act::GenTitle => {
                if let Some(id) = cur {
                    self.cmd(Cmd::GenTitle { chat_id: id });
                }
            }
            Act::Export => {
                let title = self.chat.as_ref().map(|c| c.title.clone()).unwrap_or_else(|| "chat".into());
                let name: String = title.chars().map(|c| if c.is_alphanumeric() || c == ' ' { c } else { '_' }).collect();
                let dir = std::env::current_dir().unwrap_or_default();
                self.prompt("Export to file", &dir.join(format!("{}.md", name.trim())).to_string_lossy(), After::Export);
            }
            Act::ExportOverwrite(chat_id, path) => self.cmd(Cmd::Export { chat_id, path, overwrite: true }),
            Act::Instructions => {
                let t = self.chat.as_ref().map(|c| c.system.clone()).unwrap_or_default();
                self.prompt("Instructions for this chat only (Alt+Enter for a new line)", &t, After::Instructions);
            }
            Act::PresetMenu => {
                let items: Vec<(String, Act)> = self
                    .setting("presets")
                    .as_array()
                    .map(|a| a.iter().filter_map(|p| Some((p["name"].as_str()?.to_string(), Act::Preset(p["prompt"].as_str()?.to_string())))).collect())
                    .unwrap_or_default();
                if items.is_empty() {
                    self.err("No presets are defined");
                } else {
                    self.pick("Apply preset to this chat", items);
                }
            }
            Act::Preset(p) => {
                if let Some(id) = cur {
                    self.cmd(Cmd::SetInstructions { chat_id: id, text: p });
                }
            }
            Act::Settings => self.modal = Modal::Settings { sel: 0 },
            Act::ProfileMenu => {
                let items = self.st.as_ref().map(|s| s.profiles.iter().enumerate().map(|(i, p)| (p.clone(), Act::Profile(i))).collect()).unwrap_or_default();
                self.pick("Model profile", items);
            }
            Act::Profile(i) => self.cmd(Cmd::SelectProfile { idx: i }),
            Act::Log => self.cmd(Cmd::GetLog),
            Act::Attach => self.prompt("Attach file (path; you can also paste or drop a path into the message box)", "", After::Attach),
            Act::ClearAttach => self.files.clear(),
            Act::RestoreStash => {
                if let Some((text, files)) = self.stash.take() {
                    let joined = append_draft(&self.input.text, &text);
                    self.input = Editor::with(&joined);
                    for f in files {
                        if !self.files.contains(&f) {
                            self.files.push(f);
                        }
                    }
                    self.focus = Focus::Input;
                }
            }
            Act::CopyLast => match self.chat.as_ref().and_then(|c| c.messages.iter().rev().find(|m| m.role == "assistant" && !m.content.is_empty())) {
                Some(m) => {
                    // OSC 52: the terminal puts it on the clipboard, which also works over SSH
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&m.content);
                    let mut out = std::io::stdout();
                    let _ = write!(out, "\x1b]52;c;{b64}\x07");
                    let _ = out.flush();
                    self.say("Copied (needs a terminal that allows clipboard access)");
                }
                None => self.err("Nothing to copy yet"),
            },
            Act::OpenCode => self.job = self.opencode_job(),
            Act::Aider => self.job = self.aider_job(),
            Act::Sidebar => {
                self.sidebar = !self.sidebar;
                if !self.sidebar {
                    self.focus = Focus::Input;
                }
            }
            Act::Help => {
                let lines = HELP.replace("locallm", CLI).lines().map(String::from).collect();
                self.modal = Modal::Text { title: "Keys — Esc close".into(), lines, scroll: 0, log: false };
            }
            Act::Detach => {
                self.exit_msg = Some(format!("Detached — LocalLM keeps running. Reattach: {CLI} tui · Stop it: {CLI} stop"));
                self.quit = true;
            }
            Act::ShutdownMenu => self.pick(
                "Shut down the daemon",
                vec![("Stop the daemon and the model".into(), Act::Shutdown(true)), ("Stop the daemon, leave the model running".into(), Act::Shutdown(false))],
            ),
            Act::Shutdown(stop_model) => self.cmd(Cmd::Shutdown { stop_model }),
        }
    }

    fn profile_endpoint(&self) -> (store::ModelProfile, String, String) {
        let prof = store::Settings::load().profile().clone();
        let base = if prof.is_remote { prof.base_url.trim_end_matches('/').to_string() } else { format!("http://127.0.0.1:{}/v1", prof.port) };
        let model = prof.api_model_id().to_string();
        (prof, base, model)
    }

    fn opencode_job(&mut self) -> Option<Job> {
        let bin = crate::setup::opencode_bin().unwrap_or_else(|| PathBuf::from("opencode"));
        let (prof, base, model) = self.profile_endpoint();
        let key = Some(prof.request_key()).filter(|k| !k.is_empty()).unwrap_or_else(|| "local".into());
        if let Err(e) = crate::setup::merge_opencode(crate::setup::opencode_provider(&prof), &base, &key, &model, &prof.name, self.n_ctx()) {
            self.err(e);
        }
        // (OpenCode's own default stays; Glimmer is named for this start)
        let args = if prof.is_glimmer() { vec!["--model".into(), format!("glimmer/{model}")] } else { vec![] };
        Some(Job { program: bin, args, env: ("OPENAI_API_KEY".into(), key), label: "OpenCode".into() })
    }

    fn aider_job(&mut self) -> Option<Job> {
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let bin = Some(home.join(".local/bin/aider")).filter(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("aider"));
        let (prof, base, model) = self.profile_endpoint();
        let n = self.n_ctx();
        let meta = store::root().join("aider-model.json");
        let key_name = format!("openai/{model}");
        let _ = std::fs::write(
            &meta,
            json!({key_name.clone(): {"max_tokens": n, "max_input_tokens": n, "max_output_tokens": 32768,
                "input_cost_per_token": 0, "output_cost_per_token": 0, "litellm_provider": "openai", "mode": "chat"}})
            .to_string(),
        );
        let key = Some(prof.request_key()).filter(|k| !k.is_empty()).unwrap_or_else(|| "none".into());
        let args = ["--model", &key_name, "--openai-api-base", &base, "--edit-format", "diff", "--model-metadata-file", &meta.to_string_lossy(), "--analytics-disable", "--no-show-model-warnings", "--no-check-update"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        Some(Job { program: bin, args, env: ("OPENAI_API_KEY".into(), key), label: "Aider".into() })
    }

    // ------------------------------------------------------------ keys
    fn on_key(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        if !matches!(self.modal, Modal::None) {
            self.modal_key(k);
            return;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        // global shortcuts
        if ctrl {
            let act = match k.code {
                KeyCode::Char('p') => {
                    let items = self.palette();
                    self.pick("Commands — type to filter", items);
                    return;
                }
                KeyCode::Char('n') => Some(Act::NewChat),
                KeyCode::Char('b') => Some(Act::Sidebar),
                KeyCode::Char('t') => Some(Act::ToggleThink),
                KeyCode::Char('r') => Some(Act::ToggleReasoning),
                KeyCode::Char('l') => Some(Act::Log),
                KeyCode::Char('o') => Some(Act::Settings),
                KeyCode::Char('q') => Some(Act::Detach),
                KeyCode::Char('g') => {
                    if self.st.as_ref().is_some_and(|s| s.is_remote) {
                        self.say("This is a remote endpoint — nothing to start or stop");
                        return;
                    }
                    let st = self.status();
                    Some(if st.running() { Act::StopModel } else { Act::StartModel })
                }
                // with text in the box Ctrl+D does nothing (it must never reach the chat list's `d`)
                KeyCode::Char('d') if self.input.text.is_empty() => Some(Act::Detach),
                KeyCode::Char('d') => return,
                KeyCode::Char('c') => {
                    if !self.input.text.is_empty() || self.edit.is_some() {
                        self.input.clear();
                        self.edit = None;
                    } else if self.live_here() {
                        self.cmd(Cmd::Stop);
                    } else {
                        self.say("Ctrl+Q detaches (everything keeps running) · Ctrl+P lists all commands");
                    }
                    return;
                }
                _ => None,
            };
            if let Some(a) = act {
                self.run_act(a);
                return;
            }
        }
        match k.code {
            KeyCode::F(1) => return self.run_act(Act::Help),
            KeyCode::PageUp => {
                self.scroll = (self.scroll + self.msg_h.saturating_sub(2).max(1)).min(self.lines.len().saturating_sub(self.msg_h));
                return;
            }
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_sub(self.msg_h.saturating_sub(2).max(1));
                return;
            }
            KeyCode::Home if ctrl => {
                self.scroll = self.lines.len().saturating_sub(self.msg_h);
                return;
            }
            KeyCode::End if ctrl => {
                self.scroll = 0;
                return;
            }
            KeyCode::Tab => {
                // on a narrow terminal the list is drawn full-width while it has focus
                if self.focus == Focus::Input {
                    self.sidebar = true;
                    self.focus = Focus::List;
                    // start on the chat that is open
                    if let Some(p) = self.order().iter().position(|&i| Some(&self.metas[i].id) == self.cur.as_ref()) {
                        self.list_sel = p;
                    }
                } else {
                    self.focus = Focus::Input;
                    self.filtering = false;
                }
                return;
            }
            _ => {}
        }
        if self.focus == Focus::List {
            self.list_key(k);
            return;
        }
        // composer
        match k.code {
            // scrolled up, the first Esc jumps to the end and a second one stops the reply
            KeyCode::Esc => match self.esc_does() {
                EscDoes::JumpToEnd => self.scroll = 0,
                EscDoes::Stop => self.cmd(Cmd::Stop),
                EscDoes::CancelEdit => self.abandon_edit(),
                EscDoes::Nothing => {}
            },
            KeyCode::Enter if alt => self.input.insert("\n"),
            KeyCode::Char('j') if ctrl => self.input.insert("\n"),
            KeyCode::Enter => self.send(),
            KeyCode::Up if self.input.text.is_empty() && self.edit.is_none() => self.run_act(Act::EditLast),
            _ => {
                let w = self.input_w;
                let had_text = !self.input.text.is_empty();
                self.input.key(&k, w);
                // emptying the box abandons an edit, so the next message is appended, not a new version
                // (an edit that started empty, of a message that was only attachments, is kept)
                if had_text && self.input.text.is_empty() {
                    self.edit = None;
                }
            }
        }
    }

    fn list_key(&mut self, k: KeyEvent) {
        let order = self.order();
        let n = order.len();
        let sel_id = order.get(self.list_sel).map(|&i| self.metas[i].id.clone());
        // letters here are commands; with Ctrl or Alt held they mean something else, so ignore them
        if k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        // with the filter cleared, the highlight stays on the chat it was on
        let reselect = |me: &mut Self| {
            if let Some(p) = sel_id.as_ref().and_then(|id| me.order().iter().position(|&i| &me.metas[i].id == id)) {
                me.list_sel = p;
            }
        };
        if self.filtering {
            self.list_sel = 0;
            match k.code {
                KeyCode::Esc => {
                    self.filtering = false;
                    self.list_filter.clear();
                    reselect(self);
                }
                KeyCode::Enter | KeyCode::Down => self.filtering = false,
                KeyCode::Backspace => {
                    self.list_filter.pop();
                }
                KeyCode::Char(c) => self.list_filter.push(c),
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Esc => {
                if !self.list_filter.is_empty() {
                    self.list_filter.clear();
                    reselect(self);
                } else {
                    self.focus = Focus::Input;
                }
            }
            KeyCode::Down | KeyCode::Char('j') if n > 0 => self.list_sel = (self.list_sel + 1).min(n - 1),
            KeyCode::Up | KeyCode::Char('k') => self.list_sel = self.list_sel.saturating_sub(1),
            KeyCode::Home | KeyCode::Char('g') => self.list_sel = 0,
            KeyCode::End | KeyCode::Char('G') => self.list_sel = n.saturating_sub(1),
            KeyCode::Char('/') => {
                self.filtering = true;
                self.list_filter.clear();
            }
            KeyCode::Char('n') => self.run_act(Act::NewChat),
            KeyCode::Enter => {
                if let Some(id) = sel_id {
                    self.open(id);
                    self.focus = Focus::Input;
                }
            }
            // these act on the highlighted chat, so open it first
            KeyCode::Char(c @ ('d' | 'r' | 'p' | 'm')) => {
                if let Some(id) = sel_id {
                    if self.cur.as_deref() != Some(id.as_str()) {
                        self.open(id.clone());
                    }
                    match c {
                        'p' => self.cmd(Cmd::TogglePin { chat_id: id }),
                        'm' => self.run_act(Act::MoveMenu),
                        'r' => {
                            let t = self.metas.iter().find(|m| m.id == id).map(|m| m.title.clone()).unwrap_or_default();
                            self.prompt("Rename chat", &t, After::Rename);
                        }
                        _ => {
                            let t = self.metas.iter().find(|m| m.id == id).map(|m| m.title.clone()).unwrap_or_default();
                            self.modal = Modal::Confirm { text: format!("Delete “{t}” for good?"), act: Act::DeleteNow };
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn modal_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let mut modal = std::mem::replace(&mut self.modal, Modal::None);
        let mut keep = true;
        let mut run: Option<Act> = None;
        match &mut modal {
            Modal::None => {}
            Modal::Pick { items, filter, sel, .. } => {
                let q = filter.to_lowercase();
                let shown: Vec<usize> = items.iter().enumerate().filter(|(_, (l, _))| q.is_empty() || l.to_lowercase().contains(&q)).map(|(i, _)| i).collect();
                match k.code {
                    KeyCode::Esc => keep = false,
                    KeyCode::Up => *sel = sel.saturating_sub(1),
                    KeyCode::Down => *sel = (*sel + 1).min(shown.len().saturating_sub(1)),
                    KeyCode::Char('p') if ctrl => *sel = sel.saturating_sub(1),
                    KeyCode::Char('n') if ctrl => *sel = (*sel + 1).min(shown.len().saturating_sub(1)),
                    KeyCode::PageUp => *sel = sel.saturating_sub(8),
                    KeyCode::PageDown => *sel = (*sel + 8).min(shown.len().saturating_sub(1)),
                    KeyCode::Enter => {
                        if let Some(&i) = shown.get(*sel) {
                            run = Some(items[i].1.clone());
                        }
                        keep = false;
                    }
                    KeyCode::Backspace => {
                        filter.pop();
                        *sel = 0;
                    }
                    KeyCode::Char(c) if !ctrl && !alt => {
                        filter.push(c);
                        *sel = 0;
                    }
                    _ => {}
                }
            }
            Modal::Confirm { act, .. } => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    run = Some(act.clone());
                    keep = false;
                }
                _ => keep = false,
            },
            Modal::Text { lines, scroll, log, .. } => {
                let max = lines.len().saturating_sub(1);
                *scroll = (*scroll).min(max);
                match k.code {
                    KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => keep = false,
                    KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => *scroll = (*scroll + 1).min(max),
                    KeyCode::PageUp => *scroll = scroll.saturating_sub(15),
                    KeyCode::PageDown => *scroll = (*scroll + 15).min(max),
                    KeyCode::Home => *scroll = 0,
                    KeyCode::End => *scroll = usize::MAX,
                    // the window stays open; the new text replaces it when it arrives
                    KeyCode::Char('r') if *log => self.cmd(Cmd::GetLog),
                    _ => {}
                }
            }
            Modal::Prompt { ed, then, .. } => match k.code {
                KeyCode::Esc => keep = false,
                KeyCode::Enter if alt && then.multiline() => ed.insert("\n"),
                KeyCode::Char('j') if ctrl && then.multiline() => ed.insert("\n"),
                KeyCode::Enter if alt => {}
                KeyCode::Char('j') if ctrl => {}
                KeyCode::Enter => {
                    let text = if then.multiline() { ed.text.trim().to_string() } else { one_line(&ed.text) };
                    let cur = self.cur.clone();
                    match then {
                        After::Rename => {
                            if let (Some(id), false) = (cur, text.is_empty()) {
                                self.cmd(Cmd::Rename { chat_id: id, title: text });
                            }
                        }
                        After::NewFolder(move_cur) => {
                            if !text.is_empty() {
                                match (cur, *move_cur) {
                                    (Some(id), true) => self.cmd(Cmd::MoveToFolder { chat_id: id, folder: Some(text) }),
                                    _ => self.cmd(Cmd::NewFolder { name: text }),
                                }
                            }
                        }
                        After::Export => {
                            if let (Some(id), false) = (cur, text.is_empty()) {
                                let p = match text.strip_prefix("~/") {
                                    Some(rest) => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest),
                                    None => std::env::current_dir().unwrap_or_default().join(&text),
                                };
                                self.cmd(Cmd::Export { chat_id: id, path: p.to_string_lossy().into_owned(), overwrite: false });
                            }
                        }
                        After::Instructions => {
                            if let Some(id) = cur {
                                self.cmd(Cmd::SetInstructions { chat_id: id, text });
                            }
                        }
                        After::Remember(idx) => {
                            if let (Some(id), false) = (cur, text.is_empty()) {
                                self.cmd(Cmd::Remember { chat_id: id, idx: *idx, fact: text });
                            }
                        }
                        After::Memory => self.cmd(Cmd::SetMemory { text }),
                        After::Search => {
                            if !text.is_empty() {
                                self.cmd(Cmd::Search { query: text });
                            }
                        }
                        After::Attach => match self.attach(&text) {
                            _ if text.is_empty() => {}
                            Ok(true) => self.say("File attached"),
                            Ok(false) => self.err(format!("Not a file: {text}")),
                            Err(e) => self.err(format!("Can't attach {e}")),
                        },
                        After::Setting(key, kind) => {
                            let value = match kind {
                                Kind::Seed => text.parse::<i64>().map(|v| json!(v)).unwrap_or(Value::Null),
                                Kind::F32 { min, max, .. } => match text.parse::<f64>() {
                                    Ok(v) => json!(v.clamp(*min, *max)),
                                    Err(_) => {
                                        self.err("That isn't a number");
                                        self.modal = Modal::Settings { sel: SETTINGS.iter().position(|s| s.0 == *key).unwrap_or(0) };
                                        return;
                                    }
                                },
                                Kind::U32 { min, max, .. } => match text.parse::<u64>() {
                                    Ok(v) => json!(v.clamp(*min, *max)),
                                    Err(_) => {
                                        self.err("That isn't a whole number");
                                        self.modal = Modal::Settings { sel: SETTINGS.iter().position(|s| s.0 == *key).unwrap_or(0) };
                                        return;
                                    }
                                },
                                _ => json!(text),
                            };
                            self.cmd(Cmd::SetSetting { key: key.to_string(), value });
                            self.modal = Modal::Settings { sel: SETTINGS.iter().position(|s| s.0 == *key).unwrap_or(0) };
                            return;
                        }
                    }
                    keep = false;
                }
                _ => {
                    ed.key(&k, self.prompt_w);
                }
            },
            Modal::Settings { sel } => {
                let (key, label, kind) = SETTINGS[*sel];
                let val = self.setting(key);
                // apply it here too, so a held arrow key keeps stepping without waiting for the daemon's echo
                let set = |me: &mut Self, v: Value| {
                    if let Some(st) = me.st.as_mut() {
                        st.settings[key] = v.clone();
                    }
                    me.cmd(Cmd::SetSetting { key: key.to_string(), value: v })
                };
                match k.code {
                    KeyCode::Esc | KeyCode::Char('q') => keep = false,
                    KeyCode::Up | KeyCode::Char('k') => *sel = sel.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => *sel = (*sel + 1).min(SETTINGS.len() - 1),
                    KeyCode::Left | KeyCode::Right | KeyCode::Char('h') | KeyCode::Char('l') => {
                        let up = matches!(k.code, KeyCode::Right | KeyCode::Char('l'));
                        match kind {
                            Kind::Bool => set(self, json!(!val.as_bool().unwrap_or(false))),
                            Kind::F32 { step, min, max } => {
                                let v = val.as_f64().unwrap_or(min) + if up { step } else { -step };
                                set(self, json!(((v.clamp(min, max)) * 100.0).round() / 100.0));
                            }
                            Kind::U32 { step, min, max } => {
                                let v = val.as_u64().unwrap_or(min);
                                let v = if up { v.saturating_add(step) } else { v.saturating_sub(step) };
                                set(self, json!(v.clamp(min, max)));
                            }
                            _ => {}
                        }
                    }
                    KeyCode::Enter | KeyCode::Char(' ') => match kind {
                        Kind::Bool => set(self, json!(!val.as_bool().unwrap_or(false))),
                        _ => {
                            let initial = match &val {
                                Value::String(s) => s.clone(),
                                Value::Null => String::new(),
                                Value::Number(n) if n.is_f64() => format!("{:.2}", n.as_f64().unwrap_or(0.0)),
                                v => v.to_string(),
                            };
                            self.modal = Modal::Prompt { title: label.to_string(), ed: Editor::with(&initial), then: After::Setting(key, kind) };
                            return;
                        }
                    },
                    _ => {}
                }
            }
        }
        if keep {
            self.modal = modal;
        }
        if let Some(a) = run {
            self.run_act(a);
        }
    }

    fn on_paste(&mut self, text: String) {
        match &mut self.modal {
            Modal::Prompt { ed, then, .. } => {
                let text = text.trim_end_matches(['\n', '\r']);
                if then.multiline() { ed.insert(text) } else { ed.insert(&text.replace("\r\n", " ").replace(['\n', '\r'], " ")) }
            }
            Modal::Pick { filter, sel, .. } => {
                filter.push_str(text.lines().next().unwrap_or("").trim());
                *sel = 0;
            }
            Modal::None => {
                // a dropped or pasted file path becomes an attachment
                let t = text.trim();
                let single = !t.contains(['\n', '\r']);
                let looks_like_path = ["/", "~/", "file://", "'/", "\"/", "'~/"].iter().any(|p| t.starts_with(p));
                if single && looks_like_path {
                    match self.attach(&text) {
                        Ok(true) => return self.say("File attached"),
                        Err(e) => return self.err(format!("Can't attach {e}")),
                        Ok(false) => {}
                    }
                }
                self.focus = Focus::Input;
                self.input.insert(&text);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ message lines
    fn msg_lines(&self, m: &Message, width: usize, live: bool) -> Vec<Line<'static>> {
        let mut out: Vec<Line<'static>> = vec![];
        let pre = Span::raw("  ");
        let versions = if m.siblings.len() > 1 { format!("   ‹ version {}/{} ›", m.sibling_idx + 1, m.siblings.len()) } else { String::new() };
        if m.role == "user" {
            out.push(Line::from(vec![Span::styled("You", bold(LILAC)), Span::styled(versions, fg(FAINT))]));
            for a in &m.attachments {
                let what = match a.kind.as_str() {
                    "image" => "image".to_string(),
                    k => format!("{k}, ~{} tokens", fmt_k(a.approx_tokens())),
                };
                out.push(Line::from(vec![pre.clone(), Span::styled(format!("📎 {} ({what})", a.name), fg(MUTED))]));
            }
            if !m.content.is_empty() {
                out.extend(wrap_segs(&[(m.content.clone(), plain())], width, pre.clone(), &pre));
            }
        } else {
            let mut meta = vec![];
            if let Some(t) = m.tps {
                meta.push(format!("{t:.0} tok/s"));
            }
            if m.stopped {
                meta.push("stopped".into());
            }
            let meta = if meta.is_empty() { String::new() } else { format!("   {}", meta.join(" · ")) };
            out.push(Line::from(vec![Span::styled(m.by().to_string(), bold(ROSE)), Span::styled(meta, fg(FAINT)), Span::styled(versions, fg(FAINT))]));
            if !m.reasoning.is_empty() {
                if self.show_thoughts {
                    let bar = Span::styled("  ┊ ", fg(FAINT));
                    out.extend(wrap_segs(&[(m.reasoning.trim().to_string(), fg(MUTED).add_modifier(Modifier::ITALIC))], width, bar.clone(), &bar));
                    out.push(Line::default());
                } else {
                    let head = match m.think_secs {
                        Some(s) => format!("▸ Thought for {:.0}s", s.max(1.0)),
                        None if live && m.content.is_empty() => format!("▸ Thinking… (~{} tokens so far)", fmt_k(m.reasoning.len() as u64 / 4)),
                        None => "▸ Reasoning".to_string(),
                    };
                    out.push(Line::from(vec![pre.clone(), Span::styled(format!("{head}  ·  Ctrl+R shows it"), fg(FAINT))]));
                }
            }
            if !m.content.is_empty() {
                md_lines(&md::parse(&m.content), width, "  ", plain(), &mut out);
            } else if live && m.reasoning.is_empty() {
                out.push(Line::from(vec![pre.clone(), Span::styled("… working", fg(MUTED))]));
            }
            if let Some(e) = &m.error {
                out.extend(wrap_segs(&[(format!("⚠ {e}"), fg(ERR))], width, pre.clone(), &pre));
            }
        }
        for f in &m.remembered {
            out.extend(wrap_segs(&[(format!("✓ Remembered: {f}"), fg(MUTED))], width, pre.clone(), &pre));
        }
        out.push(Line::default());
        out
    }

    /// Rebuild the conversation's lines. True if only the last message changed (text streaming in),
    /// so everything above it kept its place.
    fn rebuild_lines(&mut self, width: usize) -> bool {
        let Some(chat) = self.chat.take() else {
            self.lines.clear();
            return false;
        };
        let mut tail_only = true;
        let n = chat.messages.len();
        let live = self.live_here();
        if self.cache.len() != n {
            self.cache.resize(n, (0, vec![]));
        }
        let mut all: Vec<Line<'static>> = vec![];
        for (i, m) in chat.messages.iter().enumerate() {
            if chat.compact.as_ref().is_some_and(|c| c.upto == i) {
                all.push(Line::from(Span::styled("── earlier messages were compacted into a summary ──", fg(FAINT))));
                all.push(Line::default());
            }
            let is_live = live && i + 1 == n;
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (m.content.len(), m.reasoning.len(), m.error.is_some(), m.stopped, m.sibling_idx, m.siblings.len(), self.show_thoughts, width, is_live).hash(&mut h);
            m.remembered.hash(&mut h);
            m.tps.map(|t| t.to_bits()).hash(&mut h);
            m.think_secs.map(|t| t.to_bits()).hash(&mut h);
            let key = h.finish();
            if self.cache[i].0 != key || self.cache[i].1.is_empty() {
                self.cache[i] = (key, self.msg_lines(m, width, is_live));
                if i + 1 < n {
                    tail_only = false;
                }
            }
            all.extend(self.cache[i].1.iter().cloned());
        }
        if chat.compact.as_ref().is_some_and(|c| c.upto >= n) && n > 0 {
            all.push(Line::from(Span::styled("── everything above was compacted into a summary ──", fg(FAINT))));
        }
        self.chat = Some(chat);
        self.lines = all;
        tail_only
    }

    // ------------------------------------------------------------ drawing
    fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        let (side, main) = if self.sidebar && area.width >= SIDEBAR_MIN_W {
            let [a, b] = Layout::horizontal([Constraint::Length(32), Constraint::Min(30)]).areas(area);
            (Some(a), b)
        } else {
            (None, area)
        };
        self.input_w = main.width.saturating_sub(4).max(8) as usize;
        let (in_rows, in_pos) = self.input.layout(self.input_w);
        let shown_rows = in_rows.len().clamp(1, 8);
        let files_h = if self.files.is_empty() { 0 } else { 1 };
        let [title, msgs, files, comp, hint] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(3), Constraint::Length(files_h), Constraint::Length(shown_rows as u16 + 2), Constraint::Length(1)]).areas(main);

        if let Some(side) = side {
            self.draw_sidebar(f, side);
        }
        self.draw_title(f, title);

        // messages
        let inner = Rect { x: msgs.x + 1, y: msgs.y, width: msgs.width.saturating_sub(2), height: msgs.height };
        let width = (inner.width as usize).min(120);
        if self.lines_dirty || self.lines_w != width {
            let before = self.lines.len();
            let tail_only = self.rebuild_lines(width);
            // scrolled up, stay on the same text while a reply adds lines below it; any other change
            // (another version, reasoning shown or hidden) leaves the offset alone
            if self.scroll > 0 && self.lines_w == width && tail_only {
                self.scroll = (self.scroll + self.lines.len()).saturating_sub(before);
            }
            self.lines_w = width;
            self.lines_dirty = false;
        }
        self.msg_h = inner.height as usize;
        if self.chat.as_ref().is_some_and(|c| c.messages.is_empty()) || self.chat.is_none() {
            self.draw_welcome(f, inner);
        } else {
            let total = self.lines.len();
            self.scroll = self.scroll.min(total.saturating_sub(self.msg_h));
            let end = total - self.scroll;
            let top = end.saturating_sub(self.msg_h);
            f.render_widget(Paragraph::new(self.lines[top..end].to_vec()), inner);
        }

        if files_h > 0 {
            let names: Vec<String> = self.files.iter().map(|p| PathBuf::from(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
            let text = fit(&format!(" 📎 {}", names.join(", ")), files.width as usize);
            f.render_widget(Paragraph::new(Span::styled(text, fg(MUTED))), files);
        }

        // composer
        let focused = self.focus == Focus::Input && matches!(self.modal, Modal::None);
        let head = if self.edit.is_some() {
            let esc = if self.esc_does() == EscDoes::CancelEdit { "Esc cancels" } else { "Ctrl+C cancels" };
            Span::styled(format!(" Editing — sending makes a new version · {esc} "), fg(WARN))
        } else {
            Span::styled(" Message ", fg(if focused { LILAC } else { FAINT }))
        };
        let think = if self.flag("thinking") { Span::styled(" Think on ", fg(ROSE)) } else { Span::styled(" Think off ", fg(FAINT)) };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(fg(if focused { LILAC } else { FAINT }))
            .title(head)
            .title_bottom(Line::from(think).right_aligned());
        let (cr, cc) = self.input.cursor_rc(&in_pos);
        let first = (cr + 1).saturating_sub(shown_rows);
        let body: Vec<Line> = if self.input.text.is_empty() {
            let hintt = match self.status() {
                Status::Ready => "Ask anything",
                Status::Loading => "The model is loading…",
                _ if self.flag("auto_start") => "Ask anything — the model starts automatically",
                _ => "Start the model to chat (Ctrl+G)",
            };
            vec![Line::from(Span::styled(hintt, fg(FAINT)))]
        } else {
            in_rows.iter().skip(first).take(shown_rows).map(|r| Line::from(r.clone())).collect()
        };
        f.render_widget(Paragraph::new(body).block(block), comp);
        if focused {
            let x = comp.x + 1 + (cc as u16).min(comp.width.saturating_sub(3));
            f.set_cursor_position((x, comp.y + 1 + (cr - first) as u16));
        }

        self.draw_hint(f, hint);
        // too narrow for the list beside the conversation: while it has focus it takes the whole screen
        if side.is_none() && self.focus == Focus::List {
            f.render_widget(Clear, area);
            let [list, hint] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
            self.draw_sidebar(f, list);
            self.draw_hint(f, hint);
        }
        self.draw_modal(f, area);
    }

    fn draw_title(&self, f: &mut Frame, area: Rect) {
        let st = self.status();
        let (dot, label) = match st {
            Status::Ready => (OK, "Ready"),
            Status::Loading => (WARN, "Loading…"),
            Status::Stopping => (WARN, "Stopping…"),
            Status::Crashed => (ERR, "Crashed"),
            Status::Stopped => (FAINT, "Stopped"),
        };
        let used = self.chat.as_ref().map(|c| c.ctx_tokens).unwrap_or(0);
        let n = self.n_ctx();
        let frac = used as f64 / n as f64;
        let meter_col = if frac > 0.95 { ERR } else if frac * 100.0 > self.setting("compact_at").as_f64().unwrap_or(85.0) { WARN } else { MUTED };
        let right = vec![
            Span::styled(format!("{} / {} ", fmt_k(used), fmt_k(n)), fg(meter_col)),
            Span::styled("● ", fg(dot)),
            Span::styled(format!("{label} "), fg(MUTED)),
        ];
        let right_w: usize = right.iter().map(|s| s.width()).sum();
        let mut title = self.chat.as_ref().map(|c| if c.messages.is_empty() { "New chat".to_string() } else { c.title.clone() }).unwrap_or_else(|| "…".into());
        let mut tags = String::new();
        if self.chat.as_ref().is_some_and(|c| !c.system.trim().is_empty()) {
            tags.push_str("  [custom instructions]");
        }
        if self.chat.as_ref().is_some_and(|c| c.compact.is_some()) {
            tags.push_str("  [compacted]");
        }
        let room = (area.width as usize).saturating_sub(right_w + 2);
        title = fit(&title, room.saturating_sub(tags.width()).max(8));
        let left_w = 1 + title.width() + tags.width();
        let gap = (area.width as usize).saturating_sub(left_w + right_w);
        let mut spans = vec![Span::raw(" "), Span::styled(title, bold(Color::Reset)), Span::styled(tags, fg(FAINT)), Span::raw(" ".repeat(gap))];
        spans.extend(right);
        f.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    fn draw_welcome(&self, f: &mut Frame, area: Rect) {
        let name = self.st.as_ref().map(|s| s.profile.clone()).unwrap_or_else(|| "LocalLM".into());
        let remote = self.st.as_ref().is_some_and(|s| s.is_remote);
        let sub = match self.status() {
            Status::Ready if remote => format!("Remote endpoint · {} context", fmt_k(self.n_ctx())),
            Status::Ready => format!("Ready · {} context", fmt_k(self.n_ctx())),
            Status::Loading => "Loading the model…".into(),
            Status::Stopping => "Stopping…".into(),
            Status::Crashed => "The model stopped unexpectedly — Ctrl+L shows the log".into(),
            Status::Stopped => "Stopped — Ctrl+G starts it, or just send a message".into(),
        };
        let key = |k: &str, d: &str| Line::from(vec![Span::styled(format!("  {k:<12}"), fg(LILAC)), Span::styled(d.to_string(), fg(MUTED))]);
        let mut lines = vec![
            Line::default(),
            Line::from(Span::styled(format!("  {name}"), bold(Color::Reset))),
            Line::from(Span::styled(format!("  {sub}"), fg(MUTED))),
            Line::default(),
            key("Enter", "send  ·  Alt+Enter new line"),
            key("Ctrl+P", "every command"),
            key("Tab", "chat list"),
        ];
        // a remote endpoint has no model here to start or stop
        if !remote {
            lines.push(key("Ctrl+G", "start / stop the model"));
        }
        lines.extend([
            key("Ctrl+T", "thinking on / off"),
            key("Esc", "stop a reply"),
            key("Ctrl+Q", "detach — the daemon keeps running"),
            Line::default(),
            Line::from(Span::styled("  Paste or drop a file path to attach it.", fg(FAINT))),
        ]);
        f.render_widget(Paragraph::new(lines), area);
    }

    fn draw_hint(&mut self, f: &mut Frame, area: Rect) {
        if self.toast.as_ref().is_some_and(|t| t.2.elapsed() > Duration::from_secs(4)) {
            self.toast = None;
        }
        let line = if let Some((t, err, _)) = &self.toast {
            Line::from(Span::styled(format!(" {}", fit(t, area.width.saturating_sub(2) as usize)), fg(if *err { ERR } else { OK })))
        } else if self.focus == Focus::List {
            Line::from(Span::styled(" ↑↓ · Enter open · / filter · n new · r rename · p pin · m move · d delete · Tab back", fg(FAINT)))
        } else if self.scroll > 0 {
            // Esc only jumps here; say what a second Esc would do
            let then = if self.queued() {
                " · then Esc cancels the queued message"
            } else if self.stoppable() && self.live_here() {
                " · then Esc stops the reply"
            } else if self.stoppable() {
                " · then Esc stops compacting"
            } else {
                ""
            };
            Line::from(Span::styled(format!(" ↓ {} more lines · PgDn · Esc jumps to the end{then}", self.scroll), fg(WARN)))
        } else if self.queued() {
            Line::from(Span::styled(" Message queued — it sends when the model is ready · Esc cancels", fg(WARN)))
        } else if self.st.as_ref().is_some_and(|s| s.compacting.is_some()) {
            let text = match self.busy_elsewhere() {
                Some((title, true)) => format!(" Compacting “{title}”… · Ctrl+P → Stop compacting"),
                _ if self.stoppable() => " Compacting the conversation… · Esc stops".into(),
                _ => " Compacting the conversation…".into(),
            };
            Line::from(Span::styled(text, fg(WARN)))
        } else if self.live_here() {
            Line::from(Span::styled(" Replying… · Esc stops", fg(MUTED)))
        } else if self.edit.is_some() {
            Line::from(Span::styled(" Enter sends the new version · Esc cancels the edit", fg(FAINT)))
        } else {
            Line::from(Span::styled(" Enter send · Ctrl+P commands · Tab chats · PgUp/PgDn scroll · Ctrl+Q detach", fg(FAINT)))
        };
        f.render_widget(Paragraph::new(line), area);
    }

    fn draw_sidebar(&mut self, f: &mut Frame, area: Rect) {
        let focused = self.focus == Focus::List && matches!(self.modal, Modal::None);
        let block = Block::default().borders(Borders::RIGHT).border_style(fg(if focused { LILAC } else { FAINT }));
        let inner = block.inner(area);
        f.render_widget(block, area);
        let [head, list, model] = Layout::vertical([Constraint::Length(2), Constraint::Min(2), Constraint::Length(6)]).areas(inner);
        let w = inner.width as usize;

        let head_line = if self.filtering || !self.list_filter.is_empty() {
            Line::from(vec![Span::styled(" / ", fg(LILAC)), Span::raw(self.list_filter.clone()), Span::styled(if self.filtering { "▏" } else { "" }, fg(LILAC))])
        } else {
            Line::from(Span::styled(" LocalLM", bold(Color::Reset)))
        };
        f.render_widget(Paragraph::new(vec![head_line]), head);

        // chat list, scrolled to keep the selection in view
        let rows = self.rows();
        let order = self.order();
        let sel_meta = order.get(self.list_sel).copied();
        let sel_row = rows.iter().position(|r| matches!(r, Row::Chat(i, _) if Some(*i) == sel_meta)).unwrap_or(0);
        let h = list.height as usize;
        let top = if sel_row >= h { sel_row + 1 - h } else { 0 };
        let mut lines = vec![];
        for r in rows.iter().skip(top).take(h) {
            match r {
                Row::Head(t) => lines.push(Line::from(Span::styled(format!(" {}", fit(t, w.saturating_sub(2))), fg(FAINT)))),
                Row::Chat(i, indent) => {
                    let m = &self.metas[*i];
                    let is_cur = Some(&m.id) == self.cur.as_ref();
                    let is_sel = focused && Some(*i) == sel_meta;
                    let live = self.st.as_ref().is_some_and(|s| s.live_chat.as_ref() == Some(&m.id));
                    let lead = if live { "● " } else if m.pinned { "★ " } else if is_cur { "▸ " } else { "  " };
                    let pad = if *indent { "  " } else { "" };
                    let text = fit(&format!(" {pad}{lead}{}", m.title), w.saturating_sub(1));
                    let fill = " ".repeat(w.saturating_sub(text.width()));
                    let style = if is_sel {
                        Style::default().fg(Color::Black).bg(LILAC)
                    } else if is_cur {
                        bold(Color::Reset)
                    } else {
                        fg(MUTED)
                    };
                    lines.push(Line::from(Span::styled(format!("{text}{fill}"), style)));
                }
            }
        }
        if rows.is_empty() {
            lines.push(Line::from(Span::styled(if self.list_filter.is_empty() { " No chats yet" } else { " No chats match" }, fg(FAINT))));
        }
        f.render_widget(Paragraph::new(lines), list);

        // model box
        let Some(st) = self.st.as_ref() else { return };
        let (dot, label) = match st.status {
            Status::Ready => (OK, "Ready"),
            Status::Loading => (WARN, "Loading…"),
            Status::Stopping => (WARN, "Stopping…"),
            Status::Crashed => (ERR, "Crashed"),
            Status::Stopped => (FAINT, "Stopped"),
        };
        let ctx = if st.status.running() || st.is_remote { st.n_ctx } else { st.ctx_sel };
        let mut ml = vec![
            Line::from(Span::styled("─".repeat(w), fg(FAINT))),
            Line::from(Span::styled(format!(" {}", fit(&st.profile, w.saturating_sub(2))), bold(Color::Reset))),
            Line::from(vec![Span::styled(" ● ", fg(dot)), Span::styled(format!("{label} · {} context", fmt_k(ctx)), fg(MUTED))]),
        ];
        if let Some((used, total)) = st.vram {
            let frac = (used as f64 / total.max(1) as f64).clamp(0.0, 1.0);
            let bar_w = w.saturating_sub(2);
            let filled = (bar_w as f64 * frac).round() as usize;
            ml.push(Line::from(Span::styled(format!(" VRAM {:.1} / {:.1} GB", used as f64 / 1024.0, total as f64 / 1024.0), fg(FAINT))));
            ml.push(Line::from(vec![
                Span::raw(" "),
                Span::styled("━".repeat(filled), fg(if frac > 0.96 { WARN } else { LILAC })),
                Span::styled("━".repeat(bar_w - filled.min(bar_w)), fg(Color::Rgb(58, 66, 84))),
            ]));
        }
        ml.push(Line::from(Span::styled(if st.is_remote { " Remote endpoint" } else if st.status.running() { " Ctrl+G stop model" } else { " Ctrl+G start model" }, fg(FAINT))));
        f.render_widget(Paragraph::new(ml), model);
    }

    fn draw_modal(&mut self, f: &mut Frame, area: Rect) {
        let boxed = |title: &str| Block::default().borders(Borders::ALL).border_style(fg(LILAC)).title(Span::styled(format!(" {title} "), bold(LILAC)));
        match &mut self.modal {
            Modal::None => {}
            Modal::Pick { title, items, filter, sel } => {
                let q = filter.to_lowercase();
                let shown: Vec<&(String, Act)> = items.iter().filter(|(l, _)| q.is_empty() || l.to_lowercase().contains(&q)).collect();
                *sel = (*sel).min(shown.len().saturating_sub(1));
                let h = (shown.len() as u16 + 4).min(area.height.saturating_sub(4)).max(5);
                let r = centered(area, 64, h);
                f.render_widget(Clear, r);
                let block = boxed(title);
                let inner = block.inner(r);
                f.render_widget(block, r);
                let rows_h = inner.height.saturating_sub(2) as usize;
                let top = if *sel >= rows_h { *sel + 1 - rows_h } else { 0 };
                let w = inner.width as usize;
                let mut lines = vec![Line::from(vec![Span::styled(" › ", fg(LILAC)), Span::raw(filter.clone()), Span::styled("▏", fg(LILAC))]), Line::from(Span::styled("─".repeat(w), fg(FAINT)))];
                for (i, (label, _)) in shown.iter().enumerate().skip(top).take(rows_h) {
                    let text = fit(&format!(" {label}"), w);
                    let fill = " ".repeat(w.saturating_sub(text.width()));
                    let style = if i == *sel { Style::default().fg(Color::Black).bg(LILAC) } else { plain() };
                    lines.push(Line::from(Span::styled(format!("{text}{fill}"), style)));
                }
                if shown.is_empty() {
                    lines.push(Line::from(Span::styled(" Nothing matches", fg(FAINT))));
                }
                f.render_widget(Paragraph::new(lines), inner);
            }
            Modal::Prompt { title, ed, .. } => {
                let bw = 72u16.min(area.width.saturating_sub(4));
                let w = bw.saturating_sub(4) as usize;
                self.prompt_w = w;
                let (rows, pos) = ed.layout(w);
                let shown = rows.len().clamp(1, 10);
                let r = centered(area, bw, shown as u16 + 3);
                f.render_widget(Clear, r);
                let block = boxed(&fit(title, bw.saturating_sub(6) as usize)).title_bottom(Line::from(Span::styled(" Enter save · Esc cancel ", fg(FAINT))).right_aligned());
                let inner = block.inner(r);
                f.render_widget(block, r);
                let (cr, cc) = ed.cursor_rc(&pos);
                let first = (cr + 1).saturating_sub(shown);
                let lines: Vec<Line> = rows.iter().skip(first).take(shown).map(|l| Line::from(format!(" {l}"))).collect();
                f.render_widget(Paragraph::new(lines), inner);
                f.set_cursor_position((inner.x + 1 + (cc as u16).min(inner.width.saturating_sub(2)), inner.y + (cr - first) as u16));
            }
            Modal::Confirm { text, .. } => {
                let r = centered(area, (text.width() as u16 + 6).max(36), 5);
                f.render_widget(Clear, r);
                let block = boxed("Confirm");
                let inner = block.inner(r);
                f.render_widget(block, r);
                let lines = vec![Line::from(format!(" {}", fit(text, inner.width.saturating_sub(2) as usize))), Line::default(), Line::from(Span::styled(" y / Enter = yes · any other key = no", fg(FAINT)))];
                f.render_widget(Paragraph::new(lines), inner);
            }
            Modal::Text { title, lines, scroll, .. } => {
                let r = centered(area, area.width.saturating_sub(6).min(130), area.height.saturating_sub(4));
                f.render_widget(Clear, r);
                let block = boxed(title);
                let inner = block.inner(r);
                f.render_widget(block, r);
                let h = inner.height as usize;
                *scroll = (*scroll).min(lines.len().saturating_sub(h));
                let w = inner.width.saturating_sub(2) as usize;
                let body: Vec<Line> = lines.iter().skip(*scroll).take(h).map(|l| Line::from(Span::styled(format!(" {}", fit(l, w)), fg(MUTED)))).collect();
                f.render_widget(Paragraph::new(body), inner);
            }
            Modal::Settings { sel } => {
                let r = centered(area, 76, SETTINGS.len() as u16 + 4);
                f.render_widget(Clear, r);
                let block = boxed("Settings").title_bottom(Line::from(Span::styled(" ↑↓ move · ←→ adjust · Enter edit · Esc close ", fg(FAINT))).right_aligned());
                let inner = block.inner(r);
                f.render_widget(block, r);
                let w = inner.width as usize;
                let settings = self.st.as_ref().map(|s| s.settings.clone()).unwrap_or(Value::Null);
                // on a short terminal, show a window of rows that keeps the selection in view
                let h = inner.height as usize;
                let all_fit = h >= SETTINGS.len() + 2;
                let top = if all_fit || *sel < h { 0 } else { *sel + 1 - h };
                let mut lines = vec![];
                for (i, (key, label, kind)) in SETTINGS.iter().enumerate().skip(top).take(h.max(1)) {
                    let v = &settings[*key];
                    let val = match kind {
                        Kind::Bool => if v.as_bool().unwrap_or(false) { "on".to_string() } else { "off".to_string() },
                        Kind::F32 { .. } => format!("{:.2}", v.as_f64().unwrap_or(0.0)),
                        Kind::U32 { .. } => v.as_u64().unwrap_or(0).to_string(),
                        Kind::Seed => v.as_i64().map(|n| n.to_string()).unwrap_or_else(|| "random".into()),
                        Kind::Text => {
                            let s = v.as_str().unwrap_or("").replace('\n', " ");
                            if s.is_empty() { "(none)".into() } else { fit(&s, 26) }
                        }
                    };
                    let left = format!(" {label}");
                    let gap = w.saturating_sub(left.width() + val.width() + 1);
                    let text = format!("{left}{}{val} ", " ".repeat(gap));
                    let style = if i == *sel { Style::default().fg(Color::Black).bg(LILAC) } else { plain() };
                    lines.push(Line::from(Span::styled(text, style)));
                }
                if all_fit {
                    lines.push(Line::default());
                    lines.push(Line::from(Span::styled(" Model profiles and endpoints are edited in the desktop app.", fg(FAINT))));
                }
                f.render_widget(Paragraph::new(lines), inner);
            }
        }
    }

    // ------------------------------------------------------------ main loop
    fn main_loop(&mut self, term: &mut DefaultTerminal) -> Result<(), String> {
        let mut dirty = true;
        let mut last_draw = Instant::now();
        loop {
            loop {
                match self.rx.try_recv() {
                    Ok(Some(ev)) => {
                        self.on_ev(ev);
                        dirty = true;
                    }
                    Ok(None) | Err(TryRecvError::Disconnected) => {
                        if self.exit_msg.is_none() {
                            self.exit_msg = Some(format!("The daemon went away. Start again with: {CLI} tui"));
                        }
                        return Ok(());
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            if self.quit {
                return Ok(());
            }
            if platform::signals::terminal_signalled() {
                self.exit_msg = Some("Detached (the terminal was closed or the TUI was told to quit) — LocalLM keeps running.".into());
                return Ok(());
            }
            // toasts expire on their own
            if self.toast.is_some() && last_draw.elapsed() > Duration::from_millis(500) {
                dirty = true;
            }
            if dirty {
                term.draw(|f| self.draw(f)).map_err(|e| e.to_string())?;
                dirty = false;
                last_draw = Instant::now();
            }
            if event::poll(Duration::from_millis(40)).map_err(|e| e.to_string())? {
                // take everything that has arrived, so a paste can be told from typing
                let mut batch = vec![];
                loop {
                    batch.push(event::read().map_err(|e| e.to_string())?);
                    if batch.len() >= 4096 || !event::poll(Duration::ZERO).map_err(|e| e.to_string())? {
                        break;
                    }
                }
                if platform::WINDOWS {
                    for ev in &mut batch {
                        if let Event::Key(k) = ev {
                            *k = altgr_text(*k);
                        }
                    }
                }
                // the paste guard only applies in the message box; elsewhere keys are commands
                let composer = self.focus == Focus::Input && matches!(self.modal, Modal::None);
                let tail = self.last_burst.is_some_and(|t| t.elapsed() < Duration::from_millis(150));
                let burst = match burst_text(&batch, composer, false) {
                    Some(b) => {
                        self.last_burst = Some(Instant::now());
                        Some(b)
                    }
                    // a short tail right after a paste is part of it, but doesn't extend the window
                    None if tail => burst_text(&batch, composer, true),
                    None => None,
                };
                match burst {
                    // characters and one final Enter: exactly as if typed, then sent
                    Some((text, true)) => {
                        self.input.insert(&text);
                        self.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                    }
                    Some((text, false)) => self.on_paste(text),
                    None => {
                        for ev in batch {
                            match ev {
                                Event::Key(k) => self.on_key(k),
                                Event::Paste(t) => self.on_paste(t),
                                _ => {}
                            }
                            if self.job.is_some() || self.quit {
                                break;
                            }
                        }
                    }
                }
                dirty = true;
            }
            if let Some(job) = self.job.take() {
                self.run_job(term, job)?;
                dirty = true;
            }
        }
    }

    /// Hand the terminal to an interactive program, then take it back. Fails only if the terminal
    /// can't be set up again.
    fn run_job(&mut self, term: &mut DefaultTerminal, job: Job) -> Result<(), String> {
        term_leave();
        println!("Starting {} — quit it to come back to LocalLM.", job.label);
        let mut cmd = platform::command(&job.program);
        cmd.args(&job.args).env(&job.env.0, &job.env.1);
        // like system(3): Ctrl+C / Ctrl+\ are for the program while this process waits
        JOB_RUNNING.store(true, Ordering::SeqCst);
        let status = platform::signals::run_in_foreground(&mut cmd);
        JOB_RUNNING.store(false, Ordering::SeqCst);
        if let Err(e) = term_enter() {
            term_leave();
            return Err(format!("couldn't take the terminal back after {}: {e}", job.label));
        }
        let _ = term.clear();
        match status {
            // keep an earlier error (e.g. a config problem) visible; it was shown before the program took over
            Ok(_) if self.toast.as_ref().is_some_and(|t| t.1) => {
                if let Some(t) = self.toast.as_mut() {
                    t.2 = Instant::now();
                }
            }
            Ok(s) if s.success() || s.code().is_none() => self.say(format!("Back from {}", job.label)),
            Ok(s) => self.err(format!("{} exited with code {}", job.label, s.code().unwrap_or(-1))),
            Err(e) => self.err(format!("Couldn't run {} ({}): {e}", job.label, job.program.display())),
        }
        Ok(())
    }
}

const HELP: &str = "\
MESSAGE BOX
  Enter            send
  Alt+Enter        new line (also Ctrl+J)
  ↑ (empty box)    edit your last message — sending makes a new version
  Esc              jump to the end if scrolled up · else stop a reply,
                   a queued message or compacting · else cancel an edit
  Ctrl+C           clear the box (and cancel an edit) · stop a reply if empty
  Ctrl+U / Ctrl+W  delete to line start / delete a word
  paste a path     attaches that file (text, PDF or image)

EVERYWHERE
  Ctrl+P           all commands (type to filter)
  Tab              switch between the chat list and the message box
                   (on a narrow terminal the list fills the screen)
  PgUp / PgDn      scroll the conversation · Ctrl+Home / Ctrl+End
  Ctrl+N           new chat
  Ctrl+G           start / stop the model (local models only)
  Ctrl+T           thinking on / off
  Ctrl+R           show / hide the model's reasoning
  Ctrl+O           settings
  Ctrl+L           server log
  Ctrl+B           show / hide the chat list
  Ctrl+Q           detach — the daemon, the model and any reply keep going

CHAT LIST
  ↑ ↓ / j k        move          Enter   open
  /                filter        n       new chat
  r  rename        p  pin        m  move to folder        d  delete

OUTSIDE THE TUI
  locallm tui              attach (starts the daemon if needed)
  locallm status           is it running, what is the model doing
  locallm stop             stop the daemon and the model
  locallm stop --keep-model
  locallm install-service  start the daemon at login (systemd user unit)
  locallm setup            first-time install, without the desktop app";

#[cfg(test)]
mod tests {
    use super::*;

    fn line_text(l: &Line) -> String {
        l.spans.iter().map(|s| s.content.as_ref()).collect()
    }
    fn render(md_src: &str) -> Vec<String> {
        let mut out = vec![];
        md_lines(&md::parse(md_src), 80, "", plain(), &mut out);
        out.iter().map(line_text).collect()
    }

    #[test]
    fn centered_handles_zero_size() {
        let r = centered(Rect::new(0, 0, 0, 0), 64, 10);
        assert_eq!((r.width, r.height), (0, 0));
        let r = centered(Rect::new(0, 0, 1, 1), 64, 10);
        assert_eq!((r.width, r.height), (1, 1));
        let r = centered(Rect::new(0, 0, 100, 40), 64, 10);
        assert_eq!(r, Rect::new(18, 15, 64, 10));
    }

    #[test]
    fn decode_paths() {
        assert_eq!(decode_path("file:///tmp/My%20File%C3%A9.txt\r\n"), "/tmp/My Fileé.txt");
        assert_eq!(decode_path("file://localhost/tmp/a.txt"), "/tmp/a.txt");
        assert_eq!(decode_path("'/tmp/a b.txt'"), "/tmp/a b.txt");
        assert_eq!(decode_path("\"/tmp/a b.txt\""), "/tmp/a b.txt");
        assert_eq!(decode_path("/nonexistent-dir-xyz/My\\ File\\ \\(1\\).txt"), "/nonexistent-dir-xyz/My File (1).txt");
        assert_eq!(decode_path("file:///tmp/100%"), "/tmp/100%");
        assert_eq!(decode_path("/tmp/plain.txt "), "/tmp/plain.txt");
    }

    #[test]
    fn clusters_group_combining_and_emoji() {
        let s = "a❤\u{FE0F}e\u{301}👍🏽🇮🇳🇺🇸👨\u{200D}👩\u{200D}👧\nz";
        let parts: Vec<&str> = clusters(s).iter().map(|&(a, b)| &s[a..b]).collect();
        assert_eq!(parts, vec!["a", "❤\u{FE0F}", "e\u{301}", "👍🏽", "🇮🇳", "🇺🇸", "👨\u{200D}👩\u{200D}👧", "\n", "z"]);
    }

    #[test]
    fn editor_moves_by_cluster_and_measures_width() {
        let mut ed = Editor::with("x❤\u{FE0F}");
        let (_, pos) = ed.layout(40);
        assert_eq!(ed.cursor_rc(&pos), (0, 1 + "❤\u{FE0F}".width()));
        ed.key(&KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE), 40);
        assert_eq!(ed.text, "x");
        let mut ed = Editor::with("e\u{301}z");
        ed.cur = 0;
        ed.key(&KeyEvent::new(KeyCode::Right, KeyModifiers::NONE), 40);
        assert_eq!(ed.cur, "e\u{301}".len());
        ed.key(&KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE), 40);
        assert_eq!(ed.text, "e\u{301}");
    }

    #[test]
    fn editor_wraps_and_moves_vertically() {
        let mut ed = Editor::with("abcdefghij");
        let (rows, _) = ed.layout(4);
        assert_eq!(rows, vec!["abcd", "efgh", "ij"]);
        ed.cur = 1;
        assert!(ed.vertical(4, true));
        assert_eq!(ed.cur, 5);
        assert!(ed.vertical(4, true));
        assert_eq!(ed.cur, 9);
        assert!(!ed.vertical(4, true));
        // wide characters never straddle the edge
        let ed = Editor::with("ab漢字");
        let (rows, _) = ed.layout(5);
        assert_eq!(rows, vec!["ab漢", "字"]);
    }

    fn keys(s: &str) -> Vec<Event> {
        s.chars()
            .map(|c| {
                let code = match c {
                    '\r' => KeyCode::Enter,
                    '\t' => KeyCode::Tab,
                    c => KeyCode::Char(c),
                };
                Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
            })
            .collect()
    }

    #[test]
    fn burst_rule() {
        // typed text and one Enter arriving together still sends
        assert_eq!(burst_text(&keys("hello world\r"), true, false), None);
        // outside the message box keys are never taken as a paste
        assert_eq!(burst_text(&keys("jjjjjj"), false, false), None);
        assert_eq!(burst_text(&keys(&"j".repeat(200)), false, false), None);
        assert_eq!(burst_text(&keys("jjjjjj"), true, false), None);
        // an Enter before the end would send part of the text
        assert_eq!(burst_text(&keys("a\rb\rc"), true, false), Some(("a\nb\nc".into(), false)));
        assert_eq!(burst_text(&keys("a\rb\r"), true, false), Some(("a\nb\n".into(), false)));
        let long = "x".repeat(200);
        assert_eq!(burst_text(&keys(&long), true, false), Some((long.clone(), false)));
        // a long line ending in one Enter is inserted and then sent, as if typed
        assert_eq!(burst_text(&keys(&format!("{long}\r")), true, false), Some((long, true)));
        // a short tail right after a paste keeps a Tab as text
        assert_eq!(burst_text(&keys("a\tb"), true, true), Some(("a\tb".into(), false)));
        assert_eq!(burst_text(&keys("\r"), true, true), None);
        // anything but plain keys: one by one
        let mut b = keys(&"x".repeat(40));
        b.push(Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE)));
        assert_eq!(burst_text(&b, true, false), None);
    }

    #[test]
    fn cheap_attachment_checks() {
        let dir = std::env::temp_dir().join(format!("llm-panel-tui-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = dir.join("notes.txt");
        std::fs::write(&text, "hello\n").unwrap();
        assert!(check_attachment(&text).is_ok());
        let bin = dir.join("blob.dat");
        std::fs::write(&bin, [1u8, 2, 0, 3]).unwrap();
        assert!(check_attachment(&bin).unwrap_err().contains("binary"));
        let big = dir.join("big.log");
        std::fs::File::create(&big).unwrap().set_len(TEXT_LIMIT + 1).unwrap();
        assert!(check_attachment(&big).unwrap_err().contains("too large"));
        // not decoded or converted here: a broken image or PDF is the daemon's to report at send
        let png = dir.join("pic.PNG");
        std::fs::write(&png, [0u8; 16]).unwrap();
        assert!(check_attachment(&png).is_ok());
        let pdf = dir.join("doc.pdf");
        std::fs::File::create(&pdf).unwrap().set_len(TEXT_LIMIT + 1).unwrap();
        assert!(check_attachment(&pdf).is_ok());
        assert!(check_attachment(&dir).unwrap_err().contains("not a file"));
        assert!(check_attachment(&dir.join("missing.txt")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stash_and_one_line() {
        assert_eq!(append_draft("", "kept"), "kept");
        assert_eq!(append_draft("  \n", "kept"), "kept");
        assert_eq!(append_draft("draft\n", "kept"), "draft\n\nkept");
        assert_eq!(one_line("a\nb\r\n  c  "), "a b c");
        assert_eq!(one_line("/tmp/x.md\n"), "/tmp/x.md");
    }

    #[test]
    fn list_markers_keep_what_follows_them() {
        assert_eq!(render("- one\n- two"), vec!["• one", "• two"]);
        assert_eq!(render("1. one\n2. two"), vec!["1. one", "2. two"]);
        let quoted = render("- > quoted");
        assert!(quoted[0].starts_with("• ▎ "), "{quoted:?}");
        let nested = render("- - inner");
        assert!(nested[0].starts_with("• "), "{nested:?}");
        assert!(nested[0].contains("• inner") && nested[0].matches('•').count() == 2, "{nested:?}");
        let empty = render("- \n- b");
        assert!(empty.iter().any(|l| l.trim_end() == "•"), "{empty:?}");
    }

    /// Windows sends AltGr as Ctrl+Alt (with Shift when that is held too): the event loop turns
    /// such keys into typed characters before anything else sees them.
    #[test]
    fn altgr_keys_type_their_characters() {
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        let mut e = Editor::with("");
        for (c, m) in [
            ('@', altgr),
            ('{', altgr),
            ('}', altgr),
            ('[', altgr),
            (']', altgr),
            ('\\', altgr),
            ('|', altgr),
            ('~', altgr),
            ('€', altgr),
            ('ł', altgr),
            ('Ł', altgr | KeyModifiers::SHIFT),
            ('1', altgr),
        ] {
            assert!(e.key(&altgr_text(KeyEvent::new(KeyCode::Char(c), m)), 80), "{c}");
        }
        assert_eq!(e.text, "@{}[]\\|~€łŁ1");
        // a paste of them without bracketed paste is still told from typing
        let batch: Vec<Event> = (0..40).map(|_| Event::Key(altgr_text(KeyEvent::new(KeyCode::Char('@'), altgr)))).collect();
        assert_eq!(burst_text(&batch, true, false), Some(("@".repeat(40), false)));
    }

    #[test]
    fn ctrl_alt_shortcuts_are_left_alone() {
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        for k in [
            KeyEvent::new(KeyCode::Char('p'), altgr),
            KeyEvent::new(KeyCode::Char('Q'), altgr | KeyModifiers::SHIFT),
            KeyEvent::new(KeyCode::Char('5'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('@'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('{'), KeyModifiers::ALT),
            KeyEvent::new(KeyCode::Enter, altgr),
        ] {
            let out = altgr_text(k);
            assert_eq!((out.code, out.modifiers), (k.code, k.modifiers), "{k:?}");
        }
    }
}
