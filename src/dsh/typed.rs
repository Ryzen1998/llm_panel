//! What the agent's typing makes of a terminal's line. `terminal_send` writes its text to a live
//! shell, with Enter or without, so what runs is what several calls typed together: `sud`, then
//! `o rm …`. The gate judges the lines a send would really make ([`Line::with`]), and what it can't
//! read (keys that edit the line, history, too much typed) it says so ([`Typed::Unreadable`]).
//!
//! A send the gate let through may still fail in dsh, so the shell may hold less than was typed:
//! every line it may hold is kept, until the send's end says which it is. Too many lines only make
//! the gate ask more.

use crate::platform;

/// The most lines, and bytes of them, kept for one terminal: past them nothing is readable.
const MAX_LINES: usize = 32;
const MAX_BYTES: usize = 64 << 10;

/// What a terminal's shell may hold, not run yet: the lines begun, or one that Enter didn't end
/// (an open quote, a `\` at its end).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// If every send worked, and if any may have failed.
    sure: Vec<String>,
    maybe: Vec<String>,
    /// Sends let through whose end hasn't come, and whether one failed since the lines were sure.
    open: usize,
    failed: bool,
    lost: bool,
    /// The lines that moved the shell to another folder: the next one's paths start from there.
    moves: String,
}

impl Default for Line {
    fn default() -> Line {
        Line { sure: vec![String::new()], maybe: vec![String::new()], open: 0, failed: false, lost: false, moves: String::new() }
    }
}

/// What a send does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    /// Only keys that interrupt, stop or end what runs (Ctrl+C, Ctrl+D, Ctrl+Z, Ctrl+\): what
    /// `terminal_signal` does.
    Signals,
    /// The lines the shell may be left with or run. The first is the text on its own.
    Lines(Vec<String>),
    /// Why it can't be told; it reads after "because".
    Unreadable(&'static str),
}

const KEYS: &str = "it presses keys that can change what's on the terminal's line, so LocalLM can't read what would run";
const HISTORY: &str = "it calls back an earlier command from the shell's history, so LocalLM can't read what would run";
const LOST: &str = "too much was typed in this terminal without Enter for LocalLM to read what would run (a new terminal starts clean)";

/// The text of a send with Enter as `\n`, without the signal keys it starts with.
fn text_of(text: &str) -> String {
    text.trim_start_matches(['\u{3}', '\u{4}', '\u{1a}', '\u{1c}']).replace("\r\n", "\n").replace('\r', "\n")
}

impl Line {
    pub fn with(&self, text: &str, submit: bool) -> Typed {
        let rest = text_of(text);
        if rest.is_empty() && !submit {
            return Typed::Signals;
        }
        if rest.chars().any(|c| c.is_control() && c != '\n') {
            return Typed::Unreadable(KEYS);
        }
        if rest.split('\n').any(calls_history) {
            return Typed::Unreadable(HISTORY);
        }
        if self.lost {
            return Typed::Unreadable(LOST);
        }
        let mut lines = vec![rest.clone()];
        lines.extend(self.maybe.iter().chain(&self.sure).filter(|l| !l.is_empty()).map(|l| format!("{l}{rest}")));
        lines.dedup();
        Typed::Lines(lines)
    }

    /// Nothing is begun on it: a send is its own text, whole.
    pub fn clean(&self) -> bool {
        !self.lost && self.sure.iter().chain(&self.maybe).all(String::is_empty)
    }

    /// The moves to other folders so far, as lines to read before the next.
    pub fn moves(&self) -> &str {
        &self.moves
    }

    /// The gate let a send through.
    pub fn sent(&mut self, text: &str, submit: bool) {
        let rest = text_of(text);
        self.open += 1;
        if rest.is_empty() && !submit {
            return;
        }
        // (keys the user let through may have done anything to the line)
        self.lost |= rest.chars().any(|c| c.is_control() && c != '\n');
        let after = |lines: &[String]| -> Vec<String> { lines.iter().flat_map(|l| left(&format!("{l}{rest}"), submit)).collect() };
        let done = |v: Vec<String>| -> Vec<String> {
            let mut out: Vec<String> = vec![];
            for l in v {
                if !out.contains(&l) {
                    out.push(l);
                }
            }
            out
        };
        let next = after(&self.maybe);
        self.maybe = done(std::mem::take(&mut self.maybe).into_iter().chain(next).collect());
        self.sure = done(after(&self.sure));
        if self.maybe.len() > MAX_LINES || self.maybe.iter().chain(&self.sure).map(String::len).sum::<usize>() > MAX_BYTES {
            self.lost = true;
            (self.sure, self.maybe) = (vec![String::new()], vec![String::new()]);
        }
        for l in self.sure.iter().chain([&rest]).flat_map(|l| l.split('\n')).filter(|l| moves(l)) {
            self.moves.push_str(l);
            self.moves.push('\n');
        }
        if self.moves.len() > MAX_BYTES {
            self.lost = true;
            self.moves.clear();
        }
    }

    /// A send let through ended: it reached the terminal (`ok`), or may not have.
    pub fn ended(&mut self, ok: bool) {
        self.open = self.open.saturating_sub(1);
        self.failed |= !ok;
        if self.open == 0 {
            if self.failed {
                self.sure = self.maybe.clone();
            } else {
                self.maybe = self.sure.clone();
            }
            self.failed = false;
        }
    }
}

/// What the shell may still hold after `line` was typed, with Enter or without.
fn left(line: &str, submit: bool) -> Vec<String> {
    let line = if submit { format!("{line}\n") } else { line.to_string() };
    let Some(end) = line.rfind('\n') else { return vec![line] };
    let tail = line[end + 1..].to_string();
    // (a program that isn't the shell, or a comment, may have taken what looks unended)
    if unended(&line[..end]) { vec![line, tail] } else { vec![tail] }
}

/// Enter after `line` doesn't end the command: a quote is open, or it ends in a `\`.
fn unended(line: &str) -> bool {
    if platform::WINDOWS {
        return crate::guard::unended_in_powershell(line);
    }
    let mut quote = None;
    let mut chars = line.chars().peekable();
    let mut before = ' ';
    while let Some(c) = chars.next() {
        match quote {
            // in '…' nothing escapes; in $'…', "…" and `…` a \ does
            None if c == '\'' => quote = Some(if before == '$' { '$' } else { '\'' }),
            None if c == '"' || c == '`' => quote = Some(c),
            Some('\'') if c == '\'' => quote = None,
            Some('$') if c == '\'' => quote = None,
            Some(q) if q != '$' && q != '\'' && c == q => quote = None,
            Some('\'') => {}
            _ if c == '\\' && chars.next().is_none() => return true,
            _ => {}
        }
        before = c;
    }
    quote.is_some()
}

/// The shell may put an earlier command in place of part of this line (`!!`, `!su`, `^a^b`).
fn calls_history(line: &str) -> bool {
    // (PowerShell has commands for it, which the guard knows)
    if platform::WINDOWS {
        return false;
    }
    let c: Vec<char> = line.chars().collect();
    line.trim_start().starts_with('^') || c.windows(2).any(|w| w[0] == '!' && !w[1].is_whitespace() && !matches!(w[1], '=' | '(' | '"' | '\'' | ')' | ']'))
}

/// The line may leave the shell in another folder.
fn moves(line: &str) -> bool {
    line.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).any(|w| {
        matches!(w, "cd" | "pushd" | "popd")
            || platform::WINDOWS && ["cd", "chdir", "sl", "pushd", "set-location", "push-location"].iter().any(|n| w.eq_ignore_ascii_case(n))
    })
}
