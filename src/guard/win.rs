//! What a line runs on Windows, where the agent's commands and terminals are PowerShell: its
//! commands, past PowerShell's own words (`if`, `foreach`, `try`…), blocks and `$( … )`, and the
//! programs that only run another (`cmd /c`, `powershell -Command`, `Start-Process`, `iex`,
//! Git Bash, WSL), each with the folders it may run in and the values its variables may have. The
//! checks on it are the same as for a POSIX shell ([`See`]).
//!
//! It reads the safe way round, as `shell.rs` does: every folder and every value a line leaves
//! open counts, and what can't be read is said to be so ([`See::unreadable`]). PowerShell can
//! reach all of .NET, so only types known to be harmless pass. Names of commands reach the checks
//! in full (`rm` as `remove-item`), so `rd` there is always cmd.exe's; paths come with `/`, and
//! without Windows' other spellings of them ([`spelled`]).
use super::shell::{self, Dirs, See};
use super::{normal, program_name, resolve};
use crate::platform;
use std::collections::HashMap;
use std::path::PathBuf;

/// Stands in a word for what only PowerShell will know (`$` makes the path unknown).
pub(super) const UNKNOWN: &str = "$…";
const OUTPUT: &str = "$(…)";
const GIVEN: &str = "it runs what another command prints, or text only the shell will know, as a script";
const PROGRAM: &str = "it runs a program that only the shell will know";
const DEEP: &str = "it runs shells inside shells too deep to read";
const DEEPEST: u32 = 6;
/// Past so many values of a command's variables they count as unknown.
const MOST: usize = 32;

pub(super) fn walk(script: &str, dirs: Dirs, see: &mut dyn See) -> Option<String> {
    let mut w = Walk { see, vars: HashMap::new(), lost: false, depth: 0 };
    w.script(script, &mut { dirs }, false)
}

// ------------------------------------------------------------------------------- the script's parts

#[derive(Debug, Clone)]
enum Piece {
    Text(String),
    /// A variable, lowercase, without its scope (`$script:x` → `x`; `$env:X` → `env:x`).
    Var(String),
    /// `$( … )`, `( … )`, `@( … )`
    Sub(Vec<Stmt>),
    /// `@{ … }`, `$x.Name`, `$x[0]`: not worked out. What runs in it is read all the same.
    Other(Vec<Stmt>),
}

#[derive(Debug, Clone, Default)]
struct Word {
    pieces: Vec<Piece>,
    /// `{ … }`
    block: Option<Vec<Stmt>>,
    /// `@name`
    splat: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Seq,
    And,
    Or,
}

#[derive(Debug, Clone)]
enum Stmt {
    Pipe(Vec<Elem>, End),
    /// `$x = …`; no value for one that can't be told (`foreach ($x in …)`, `+=`).
    Set(Vec<String>, Option<Box<Stmt>>),
    /// What stands in a keyword's `( … )` or `{ … }`.
    Group(Vec<Stmt>),
    Unreadable(&'static str),
}

/// One part of a pipeline: a command's words, or an expression's values.
#[derive(Debug, Clone, Default)]
struct Elem {
    words: Vec<Word>,
    files: Vec<Word>,
    expr: bool,
    /// `& …`, `. …`
    call: bool,
    /// An expression of values and commas alone.
    plain: bool,
    /// `[Type]`, and the member named after `::`.
    types: Vec<(String, Option<String>)>,
    /// `.Name( … )`: whether it has arguments, and whether the first is a block.
    calls: Vec<(String, bool, bool)>,
    raw: bool,
}

fn single(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}'..='\u{201B}')
}
fn double(c: char) -> bool {
    matches!(c, '"' | '\u{201C}'..='\u{201E}')
}
fn dash(c: char) -> bool {
    matches!(c, '-' | '\u{2013}'..='\u{2015}')
}
fn blank(c: char) -> bool {
    c != '\n' && c != '\r' && c.is_whitespace()
}
fn name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

struct Parser {
    c: Vec<char>,
    i: usize,
    deep: u32,
    /// A quote, comment or bracket that never ends.
    open: bool,
}

impl Parser {
    fn new(script: &str) -> Parser {
        Parser { c: script.chars().collect(), i: 0, deep: 0, open: false }
    }
    fn at(&self, n: usize) -> char {
        self.c.get(self.i + n).copied().unwrap_or('\0')
    }
    fn end(&self) -> bool {
        self.i >= self.c.len()
    }

    /// Past blanks, comments and a backquote at a line's end (`lines`: past new lines too).
    fn skip(&mut self, lines: bool) {
        loop {
            match self.at(0) {
                '<' if self.at(1) == '#' => {
                    self.i += 2;
                    while !self.end() && !(self.at(0) == '#' && self.at(1) == '>') {
                        self.i += 1;
                    }
                    self.open |= self.end();
                    self.i += 2;
                }
                '#' => {
                    while !self.end() && !matches!(self.at(0), '\n' | '\r') {
                        self.i += 1;
                    }
                }
                '`' if matches!(self.at(1), '\n' | '\r') => self.i += if self.at(1) == '\r' && self.at(2) == '\n' { 3 } else { 2 },
                '\n' | '\r' if lines => self.i += 1,
                c if !self.end() && blank(c) => self.i += 1,
                _ => return,
            }
        }
    }

    /// The statements up to `close` (taken too), or the end.
    fn stmts(&mut self, close: Option<char>, hash: bool) -> Vec<Stmt> {
        let mut out = vec![];
        if self.deep > 60 {
            self.i = self.c.len();
            return vec![Stmt::Unreadable(DEEP)];
        }
        self.deep += 1;
        loop {
            self.skip(true);
            if self.end() {
                self.open |= close.is_some();
                break;
            }
            let c = self.at(0);
            if Some(c) == close {
                self.i += 1;
                break;
            }
            match c {
                ';' | ',' | ')' | '}' | ']' | '&' if c != '&' || self.at(1) == '&' => {
                    self.i += if c == '&' { 2 } else { 1 };
                    continue;
                }
                '|' => {
                    self.i += 1;
                    continue;
                }
                '{' => {
                    self.i += 1;
                    let inner = self.stmts(Some('}'), false);
                    out.push(Stmt::Group(inner));
                    continue;
                }
                _ => {}
            }
            if hash {
                self.key();
                self.skip(true);
            }
            let from = self.i;
            self.stmt(&mut out);
            if self.i == from {
                self.i += 1;
            }
        }
        self.deep -= 1;
        out
    }

    /// `name =` in a hashtable.
    fn key(&mut self) {
        let from = self.i;
        let q = self.at(0);
        if single(q) || double(q) {
            self.i += 1;
            while !self.end() && !(single(q) && single(self.at(0)) || double(q) && double(self.at(0))) {
                self.i += 1;
            }
            self.i += 1;
        } else {
            while name_char(self.at(0)) || self.at(0) == '-' {
                self.i += 1;
            }
        }
        self.skip(false);
        if self.at(0) == '=' && self.i > from { self.i += 1 } else { self.i = from }
    }

    fn ident(&self) -> String {
        self.c[self.i.min(self.c.len())..].iter().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_lowercase()
    }

    /// One statement, or a keyword and what stands in its brackets.
    fn stmt(&mut self, out: &mut Vec<Stmt>) {
        let word = self.ident();
        let next = self.c.get(self.i + word.len()).copied().unwrap_or('\0');
        if !word.is_empty() && !(name_char(next) || matches!(next, '-' | '.' | '\\' | '/' | ':' | '`' | '\'' | '"' | '$')) {
            let after = |p: &mut Parser| {
                p.i += word.len();
                p.skip(true);
            };
            match word.as_str() {
                "if" | "elseif" | "while" | "until" | "switch" | "for" | "param" => {
                    after(self);
                    while self.at(0) == '-' {
                        self.i += 1;
                        self.i += self.ident().len();
                        self.skip(true);
                    }
                    if self.at(0) == '(' {
                        self.i += 1;
                        let inner = self.stmts(Some(')'), false);
                        out.push(Stmt::Group(inner));
                    }
                    return;
                }
                "foreach" => {
                    let from = self.i;
                    after(self);
                    while self.at(0) == '-' {
                        self.i += 1;
                        self.i += self.ident().len();
                        self.skip(true);
                    }
                    if self.at(0) == '(' {
                        self.i += 1;
                        self.skip(true);
                        if self.at(0) == '$' {
                            let w = self.variable();
                            if let Some(Piece::Var(v)) = w.pieces.first() {
                                out.push(Stmt::Set(vec![v.clone()], None));
                            }
                            self.skip(true);
                            if self.ident() == "in" {
                                self.i += 2;
                            }
                        }
                        let inner = self.stmts(Some(')'), false);
                        out.push(Stmt::Group(inner));
                        return;
                    }
                    self.i = from;
                }
                "else" | "do" | "try" | "finally" | "begin" | "process" | "end" | "clean" | "dynamicparam" | "return" | "throw" | "exit" | "break" | "continue"
                | "data" => {
                    self.i += word.len();
                    return;
                }
                "catch" | "trap" => {
                    after(self);
                    while self.at(0) == '[' || self.at(0) == ',' {
                        while !self.end() && self.at(0) != ']' && self.at(0) != ',' {
                            self.i += 1;
                        }
                        self.i += 1;
                        self.skip(true);
                    }
                    return;
                }
                "function" | "filter" | "workflow" | "configuration" => {
                    after(self);
                    while !self.end() && !self.at(0).is_whitespace() && !matches!(self.at(0), '(' | '{') {
                        self.i += 1;
                    }
                    self.skip(true);
                    if self.at(0) == '(' {
                        self.i += 1;
                        let inner = self.stmts(Some(')'), false);
                        out.push(Stmt::Group(inner));
                    }
                    return;
                }
                "using" | "enum" => {
                    while !self.end() && !matches!(self.at(0), '\n' | ';' | '{') {
                        self.i += 1;
                    }
                    if self.at(0) == '{' {
                        self.i += 1;
                        while !self.end() && self.at(0) != '}' {
                            self.i += 1;
                        }
                    }
                    return;
                }
                "class" => {
                    out.push(Stmt::Unreadable("it defines a PowerShell class, which LocalLM can't read"));
                    self.i += word.len();
                    return;
                }
                _ => {}
            }
        }
        let s = self.pipeline();
        out.push(s);
    }

    fn pipeline(&mut self) -> Stmt {
        let mut elems = vec![];
        loop {
            self.skip(false);
            let mut e = Elem::default();
            if let Some(value) = self.elem(&mut e) {
                // an assignment: the names are the variables that came before the `=`
                let names = e.words.iter().filter_map(|w| match &w.pieces[..] {
                    [Piece::Var(v)] => Some(v.clone()),
                    _ => None,
                });
                let names: Vec<String> = names.collect();
                let more = !e.plain || !e.types.is_empty() || !e.calls.is_empty() || e.words.iter().any(|w| !matches!(w.pieces[..], [Piece::Var(_)]));
                let set = Stmt::Set(names, value.map(Box::new));
                // (what else stands before the `=` is read too: `$x[$(…)] = …`)
                return if more { Stmt::Group(vec![Stmt::Pipe(vec![Elem { expr: true, plain: false, ..e }], End::Seq), set]) } else { set };
            }
            elems.push(e);
            // a pipe may stand on the next line (PowerShell 7)
            let from = self.i;
            self.skip(true);
            if self.at(0) == '|' && self.at(1) != '|' {
                self.i += 1;
                self.skip(true);
                if self.end() {
                    return Stmt::Pipe(elems, End::Seq);
                }
                continue;
            }
            self.i = from;
            self.skip(false);
            let end = match (self.at(0), self.at(1)) {
                ('&', '&') => End::And,
                ('|', '|') => End::Or,
                _ => End::Seq,
            };
            if end != End::Seq {
                self.i += 2;
            } else if matches!(self.at(0), '&' | ';') {
                self.i += 1;
            }
            return Stmt::Pipe(elems, end);
        }
    }

    /// One part of a pipeline into `e`. `Some` for an assignment, with its value.
    #[allow(clippy::option_option)]
    fn elem(&mut self, e: &mut Elem) -> Option<Option<Stmt>> {
        let c = self.at(0);
        if c == '&' || (c == '.' && (self.at(1).is_whitespace() || single(self.at(1)) || double(self.at(1)) || matches!(self.at(1), '$' | '(' | '{' | '['))) {
            e.call = true;
            self.i += 1;
            self.skip(false);
        } else {
            let number = c.is_ascii_digit() && {
                let w: String = self.c[self.i..].iter().take_while(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | ')' | '}' | ',' | '.' | '+' | '*' | '/' | '-' | '%' | '>')).collect();
                w.chars().all(|c| c.is_ascii_digit())
                    || w.starts_with("0x")
                    || w.trim_end_matches(|c: char| c.is_ascii_alphabetic()).chars().all(|c| c.is_ascii_digit()) && matches!(w.to_ascii_lowercase().trim_start_matches(|c: char| c.is_ascii_digit()), "kb" | "mb" | "gb" | "tb" | "l" | "d")
            };
            e.expr = number || single(c) || double(c) || dash(c) || matches!(c, '$' | '(' | '[' | '@' | '!' | '+' | ',');
        }
        if e.expr {
            e.plain = true;
            return self.expression(e);
        }
        loop {
            self.skip(false);
            if self.end() {
                return None;
            }
            match self.at(0) {
                '\n' | '\r' | ';' | '|' | ')' | '}' | '&' => return None,
                ',' => {
                    self.i += 1;
                    self.skip(true);
                }
                '>' => self.redirect(e),
                _ => {
                    if self.at(0) == '-' && self.at(1) == '-' && self.at(2) == '%' {
                        e.raw = true;
                        while !self.end() && !matches!(self.at(0), '\n' | '\r') {
                            self.i += 1;
                        }
                        return None;
                    }
                    let from = self.i;
                    let w = self.word(e);
                    // `2>`, `*>`: which output, not an argument
                    let stream = self.at(0) == '>' && matches!(&w.pieces[..], [Piece::Text(t)] if t == "*" || t.len() == 1 && t.starts_with(|c: char| c.is_ascii_digit()));
                    if !stream {
                        e.words.push(w);
                    }
                    if self.i == from {
                        self.i += 1;
                    }
                }
            }
        }
    }

    fn redirect(&mut self, e: &mut Elem) {
        while self.at(0) == '>' {
            self.i += 1;
        }
        if self.at(0) == '&' {
            self.i += 2;
            return;
        }
        self.skip(false);
        if !self.end() && !matches!(self.at(0), '\n' | '\r' | ';' | '|') {
            let w = self.word(e);
            e.files.push(w);
        }
    }

    /// `$x`, `${x}`, `$env:X`, `$( … )`, `$$`…, at a `$`.
    fn variable(&mut self) -> Word {
        self.i += 1;
        let mut w = Word::default();
        let name: String = match self.at(0) {
            '(' => {
                self.i += 1;
                w.pieces.push(Piece::Sub(self.stmts(Some(')'), false)));
                return w;
            }
            '{' => {
                self.i += 1;
                let mut n = String::new();
                while !self.end() && self.at(0) != '}' {
                    if self.at(0) == '`' {
                        self.i += 1;
                    }
                    n.push(self.at(0));
                    self.i += 1;
                }
                self.i += 1;
                n
            }
            '$' | '?' | '^' => {
                self.i += 1;
                "?".into()
            }
            _ => {
                let from = self.i;
                while name_char(self.at(0)) || (self.at(0) == ':' && self.at(1) != ':' && name_char(self.at(1))) {
                    self.i += 1;
                }
                self.c[from.min(self.c.len())..self.i.min(self.c.len())].iter().collect()
            }
        };
        if name.is_empty() {
            w.pieces.push(Piece::Text("$".into()));
            return w;
        }
        let mut n = name.to_lowercase();
        for scope in ["global:", "script:", "local:", "private:", "using:", "variable:"] {
            if let Some(r) = n.strip_prefix(scope) {
                n = r.to_string();
            }
        }
        w.pieces.push(Piece::Var(n));
        w
    }

    /// A backquote's character, at the backquote.
    fn escaped(&mut self) -> Option<char> {
        self.i += 1;
        if self.end() {
            return None;
        }
        let c = self.at(0);
        self.i += 1;
        Some(match c {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            '0' => '\0',
            'a' => '\u{7}',
            'b' => '\u{8}',
            'e' => '\u{1b}',
            'f' => '\u{c}',
            'v' => '\u{b}',
            'u' if self.at(0) == '{' => {
                let hex: String = self.c[self.i + 1..].iter().take_while(|c| **c != '}').collect();
                self.i = (self.i + hex.len() + 2).min(self.c.len());
                u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('\u{fffd}')
            }
            c => c,
        })
    }

    /// A string at its quote (or a here-string at its `@`), into `w`.
    fn string(&mut self, w: &mut Word) {
        let here = self.at(0) == '@';
        if here {
            self.i += 1;
        }
        let expands = double(self.at(0));
        self.i += 1;
        if here {
            while !self.end() && self.at(0) != '\n' {
                self.i += 1;
            }
            self.i += 1;
        }
        let mut text = String::new();
        loop {
            if self.end() {
                self.open = true;
                break;
            }
            let c = self.at(0);
            let quote = if expands { double(c) } else { single(c) };
            if here {
                if quote && self.at(1) == '@' && (self.i == 0 || self.c[self.i - 1] == '\n') {
                    self.i += 2;
                    break;
                }
            } else if quote {
                let again = if expands { double(self.at(1)) } else { single(self.at(1)) };
                if !again {
                    self.i += 1;
                    break;
                }
                self.i += 1;
            }
            if expands && c == '`' {
                text.extend(self.escaped());
                continue;
            }
            if expands && c == '$' && (name_char(self.at(1)) || matches!(self.at(1), '(' | '{' | '$' | '?' | '^')) {
                w.pieces.push(Piece::Text(std::mem::take(&mut text)));
                let v = self.variable();
                w.pieces.extend(v.pieces);
                continue;
            }
            text.push(c);
            self.i += 1;
        }
        w.pieces.push(Piece::Text(text));
    }

    /// `.Name`, `::Name`, `[ … ]`, `.Name( … )` after a value; what stands in their brackets.
    fn members(&mut self, e: &mut Elem) -> Option<Vec<Stmt>> {
        let mut inner = vec![];
        let mut any = false;
        loop {
            let c = self.at(0);
            let name = if c == ':' && self.at(1) == ':' {
                self.i += 2;
                true
            } else if (c == '.' && (name_char(self.at(1)) || single(self.at(1)) || double(self.at(1)) || matches!(self.at(1), '$' | '('))) || (c == '?' && self.at(1) == '.') {
                self.i += if c == '?' { 2 } else { 1 };
                true
            } else if c == '[' {
                self.i += 1;
                inner.extend(self.stmts(Some(']'), false));
                any = true;
                continue;
            } else if c == '(' && any {
                false
            } else {
                break;
            };
            any = true;
            if !name {
                // a call of what came before: `$x['Delete']( … )`
                e.calls.push((UNKNOWN.into(), true, false));
                self.i += 1;
                inner.extend(self.stmts(Some(')'), false));
                continue;
            }
            let start = self.at(0);
            let mut n = String::new();
            if name_char(start) {
                while name_char(self.at(0)) {
                    n.push(self.at(0));
                    self.i += 1;
                }
            } else {
                n = UNKNOWN.into();
                let mut w = Word::default();
                match start {
                    '$' => w = self.variable(),
                    '(' => {
                        self.i += 1;
                        w.pieces.push(Piece::Sub(self.stmts(Some(')'), false)));
                    }
                    _ => self.string(&mut w),
                }
                if let [Piece::Text(t)] = &w.pieces[..] {
                    n = t.clone();
                }
                inner.extend(w.pieces.into_iter().filter_map(|p| if let Piece::Sub(s) = p { Some(Stmt::Group(s)) } else { None }));
            }
            if let Some(last) = e.types.last_mut()
                && c == ':'
                && last.1.is_none()
            {
                last.1 = Some(n.to_lowercase());
            }
            if self.at(0) == '(' || self.at(0) == '{' {
                let block = self.at(0) == '{';
                self.i += 1;
                let args = self.stmts(Some(if block { '}' } else { ')' }), false);
                let first = block || matches!(args.first(), Some(Stmt::Group(_)));
                e.calls.push((n.to_lowercase(), !args.is_empty() || block, first));
                inner.extend(args);
            }
        }
        any.then_some(inner)
    }

    /// An argument (or the command's name).
    fn word(&mut self, e: &mut Elem) -> Word {
        let mut w = Word::default();
        let c = self.at(0);
        // these end where they end: what's glued to them is the next argument
        if single(c) || double(c) || (c == '@' && (single(self.at(1)) || double(self.at(1)))) {
            self.string(&mut w);
            if let Some(inner) = self.members_of_string(e) {
                w.pieces.push(Piece::Other(inner));
            }
            return w;
        }
        if c == '{' {
            self.i += 1;
            w.block = Some(self.stmts(Some('}'), false));
            return w;
        }
        if c == '(' || (c == '@' && self.at(1) == '(') {
            self.i += if c == '@' { 2 } else { 1 };
            w.pieces.push(Piece::Sub(self.stmts(Some(')'), false)));
            if let Some(inner) = self.members(e) {
                w.pieces.push(Piece::Other(inner));
            }
            return w;
        }
        if c == '@' && self.at(1) == '{' {
            self.i += 2;
            w.pieces.push(Piece::Other(self.stmts(Some('}'), true)));
            return w;
        }
        if c == '@' && name_char(self.at(1)) {
            w.splat = true;
        }
        if c == '$' && self.at(1) != '(' {
            w = self.variable();
            if let Some(inner) = self.members(e) {
                w.pieces.push(Piece::Other(inner));
                return w;
            }
        }
        let mut text = String::new();
        while !self.end() {
            let c = self.at(0);
            if c.is_whitespace() || matches!(c, ';' | '|' | '&' | ',' | '(' | ')' | '{' | '}' | '>') {
                break;
            }
            if c == '`' {
                if matches!(self.at(1), '\n' | '\r') {
                    break;
                }
                text.extend(self.escaped());
            } else if c == '$' {
                w.pieces.push(Piece::Text(std::mem::take(&mut text)));
                w.pieces.extend(self.variable().pieces);
            } else if single(c) || double(c) {
                w.pieces.push(Piece::Text(std::mem::take(&mut text)));
                self.string(&mut w);
            } else {
                text.push(if text.is_empty() && w.pieces.is_empty() && dash(c) { '-' } else { c });
                self.i += 1;
            }
        }
        if !text.is_empty() {
            w.pieces.push(Piece::Text(text));
        }
        // one text in one piece
        let mut joined: Vec<Piece> = vec![];
        for p in w.pieces {
            match (joined.last_mut(), p) {
                (Some(Piece::Text(a)), Piece::Text(b)) => a.push_str(&b),
                (_, p) => joined.push(p),
            }
        }
        joined.retain(|p| !matches!(p, Piece::Text(t) if t.is_empty()));
        w.pieces = joined;
        w
    }

    /// `'x'.Name( … )`: only right after the string, and only a member (`'x'.txt` is one too).
    fn members_of_string(&mut self, e: &mut Elem) -> Option<Vec<Stmt>> {
        if self.at(0) == '.' && name_char(self.at(1)) { self.members(e) } else { None }
    }

    /// Values and operators, up to the end of this part. `Some` at an assignment.
    #[allow(clippy::option_option)]
    fn expression(&mut self, e: &mut Elem) -> Option<Option<Stmt>> {
        loop {
            self.skip(false);
            if self.end() {
                return None;
            }
            let c = self.at(0);
            match c {
                '\n' | '\r' | ';' | '|' | ')' | '}' | ']' | '&' => return None,
                ',' => {
                    self.i += 1;
                    self.skip(true);
                }
                '>' => self.redirect(e),
                '=' => {
                    self.i += 1;
                    self.skip(true);
                    let mut v = vec![];
                    self.stmt(&mut v);
                    // (`$x = if (…) {…} else {…}`: the rest is read as statements of its own)
                    return Some(if v.len() == 1 { v.pop() } else { Some(Stmt::Group(v)) });
                }
                '+' | '*' | '/' | '%' | '?' if self.at(1) == '=' || (c == '?' && self.at(1) == '?' && self.at(2) == '=') => {
                    while self.at(0) != '=' {
                        self.i += 1;
                    }
                    self.i += 1;
                    self.skip(true);
                    let mut v = vec![];
                    self.stmt(&mut v);
                    v.push(Stmt::Group(vec![]));
                    return Some(Some(Stmt::Group(v)));
                }
                '[' => {
                    self.i += 1;
                    let mut n = String::new();
                    let mut depth = 1;
                    while !self.end() {
                        match self.at(0) {
                            '[' => depth += 1,
                            ']' => depth -= 1,
                            _ => {}
                        }
                        if depth == 0 {
                            break;
                        }
                        n.push(self.at(0));
                        self.i += 1;
                    }
                    self.i += 1;
                    e.types.push((n, None));
                    if self.at(0) == ':' && self.at(1) == ':' {
                        e.plain = false;
                        let inner = self.members(e).unwrap_or_default();
                        e.words.push(Word { pieces: vec![Piece::Other(inner)], ..Word::default() });
                    }
                }
                '{' => {
                    self.i += 1;
                    let block = Some(self.stmts(Some('}'), false));
                    e.words.push(Word { block, ..Word::default() });
                }
                _ if single(c) || double(c) || matches!(c, '$' | '(' | '@') => {
                    let from = self.i;
                    let mut w = if c == '$' { self.variable() } else { self.word(e) };
                    if (c == '$' || single(c) || double(c)) && let Some(inner) = self.members(e) {
                        w.pieces.push(Piece::Other(inner));
                    }
                    e.plain &= !w.pieces.iter().any(|p| matches!(p, Piece::Other(_)));
                    e.words.push(w);
                    if self.i == from {
                        self.i += 1;
                    }
                }
                _ if c.is_ascii_digit() => {
                    let mut n = String::new();
                    while name_char(self.at(0)) || self.at(0) == '.' {
                        n.push(self.at(0));
                        self.i += 1;
                    }
                    e.words.push(Word { pieces: vec![Piece::Text(n)], ..Word::default() });
                }
                // an operator (`+`, `-replace`, `-f`, `!`)
                _ => {
                    e.plain = false;
                    self.i += 1;
                    if dash(c) || name_char(c) {
                        while name_char(self.at(0)) {
                            self.i += 1;
                        }
                    }
                    // the line goes on after one
                    self.skip(true);
                }
            }
        }
    }
}

/// Enter after `line` doesn't end it in PowerShell: a quote, comment or bracket is open, or it
/// ends in a backquote.
pub(crate) fn unended(line: &str) -> bool {
    let mut p = Parser::new(line);
    p.stmts(None, false);
    p.open || line.trim_end_matches('\r').ends_with('`')
}

// ------------------------------------------------------------------------------------- walking it

struct Walk<'a> {
    see: &'a mut dyn See,
    /// Every value the script gives a variable, wherever: which one holds isn't followed.
    vars: HashMap<String, Vec<Option<Stmt>>>,
    /// Variables are set in ways not followed (`Set-Variable`, `-OutVariable`).
    lost: bool,
    depth: u32,
}

/// PowerShell's own short names. (Not `sc`: Set-Content in Windows' own PowerShell, the program that makes
/// services in PowerShell 7. The program's name says more to the checks.)
const ALIASES: &[(&str, &str)] = &[
    ("rm", "remove-item"), ("ri", "remove-item"), ("rmdir", "remove-item"), ("rd", "remove-item"), ("del", "remove-item"), ("erase", "remove-item"),
    ("cd", "set-location"), ("chdir", "set-location"), ("sl", "set-location"), ("pushd", "push-location"), ("popd", "pop-location"),
    ("iex", "invoke-expression"), ("saps", "start-process"), ("start", "start-process"), ("sajb", "start-job"),
    ("icm", "invoke-command"), ("%", "foreach-object"), ("foreach", "foreach-object"), ("?", "where-object"), ("where", "where-object"),
    ("sal", "set-alias"), ("nal", "new-alias"), ("sv", "set-variable"), ("nv", "new-variable"), ("set", "set-variable"),
    ("gci", "get-childitem"), ("ls", "get-childitem"), ("dir", "get-childitem"), ("gi", "get-item"), ("gc", "get-content"), ("cat", "get-content"),
    ("type", "get-content"), ("cp", "copy-item"), ("copy", "copy-item"), ("cpi", "copy-item"), ("mv", "move-item"), ("move", "move-item"), ("mi", "move-item"),
    ("ren", "rename-item"), ("rni", "rename-item"), ("sls", "select-string"), ("select", "select-object"), ("sort", "sort-object"), ("measure", "measure-object"),
    ("ft", "format-table"), ("fl", "format-list"), ("echo", "write-output"), ("write", "write-output"), ("ni", "new-item"), ("ndr", "new-psdrive"),
    ("mount", "new-psdrive"), ("ac", "add-content"), ("si", "set-item"), ("tee", "tee-object"), ("r", "invoke-history"),
    ("ihy", "invoke-history"), ("rvpa", "resolve-path"), ("iwmi", "invoke-wmimethod"), ("etsn", "enter-pssession"), ("nsn", "new-pssession"),
    ("gps", "get-process"), ("ps", "get-process"), ("spps", "stop-process"), ("kill", "stop-process"), ("ipmo", "import-module"), ("gcm", "get-command"),
];

/// Programs another name mustn't hide.
const WATCHED: &[&str] = &[
    "remove-item", "invoke-expression", "start-process", "invoke-command", "set-location", "push-location", "set-alias", "new-alias", "new-psdrive", "cmd",
    "powershell", "pwsh", "bash", "sh", "wsl", "git", "rm", "runas", "sudo", "gsudo", "robocopy", "schtasks", "sc", "reg", "wmic", "new-object", "new-item",
    "invoke-cimmethod", "invoke-wmimethod", "register-scheduledtask", "foreach-object", "invoke-history", "psexec",
];

/// .NET types (without `System.`) whose members only work out or show something.
const HARMLESS: &[&str] = &[
    "string", "string[]", "int", "int16", "int32", "int64", "long", "short", "double", "float", "single", "decimal", "bool", "boolean", "byte", "sbyte", "char",
    "uint", "uint16", "uint32", "uint64", "ulong", "ushort", "bigint", "datetime", "datetimeoffset", "timespan", "guid", "math", "mathf", "convert", "regex",
    "text.regularexpressions.regex", "text.encoding", "text.utf8encoding", "text.unicodeencoding", "text.asciiencoding", "text.stringbuilder", "io.path", "array",
    "object", "psobject", "pscustomobject", "hashtable", "ordered", "void", "nullable", "version", "semver", "uri", "xml", "switch", "switchparameter",
    "stringcomparison", "stringsplitoptions", "net.webutility", "web.httputility", "globalization.cultureinfo", "globalization.numberstyles", "cultureinfo",
    "console", "consolecolor", "bitconverter", "diagnostics.stopwatch", "net.servicepointmanager", "net.securityprotocoltype", "random", "tuple",
    "linq.enumerable", "io.searchoption", "io.fileinfo", "io.directoryinfo", "io.fileshare", "io.filemode", "io.fileaccess", "io.fileattributes", "io.streamreader",
    "io.memorystream", "io.stringreader", "net.webclient", "net.http.httpclient", "dayofweek", "exception", "ipaddress", "net.ipaddress", "net.dns", "net.sockets.tcpclient",
    "timezoneinfo", "runtime.interopservices.runtimeinformation", "runtime.interopservices.osplatform", "psversiontable", "ref", "io.compression.zipfile",
    "io.compression.compressionlevel", "text.json.jsondocument", "text.json.jsonserializer", "management.automation.language.parser", "management.automation.semanticversion",
    // attributes in a param block
    "parameter", "cmdletbinding", "alias", "outputtype", "allownull", "allowemptystring", "allowemptycollection", "supportswildcards",
];

/// Why a use of a .NET type asks, if it does.
fn type_risk(name: &str, member: Option<&str>) -> bool {
    let n: String = name.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
    let n = n.strip_prefix("system.").unwrap_or(&n);
    let n = n.split(['(', '[', ',']).next().unwrap_or(n);
    match (n, member) {
        ("io.file", m) => m.is_some_and(|m| m == "createsymboliclink" || m == UNKNOWN),
        ("io.directory", m) => m.is_some_and(|m| !(m.starts_with("get") || m.starts_with("enumerate") || matches!(m, "exists" | "createdirectory"))),
        ("environment", m) => m.is_some_and(|m| m == "setenvironmentvariable" || m == UNKNOWN),
        (n, _) => !(HARMLESS.contains(&n) || n.starts_with("collections.") || n.starts_with("numerics.") || n.starts_with("security.cryptography.") || n.starts_with("validate")),
    }
}

/// A parameter's name in `a` (`-Recurse`, `-rec:$true`), if it's `full` or a start of it at least
/// `least` long.
fn is_param(a: &str, full: &str, least: usize) -> bool {
    let Some(n) = a.strip_prefix('-') else { return false };
    let n = n.split(':').next().unwrap_or(n).to_ascii_lowercase();
    n.len() >= least && full.starts_with(&n)
}

/// The value given to a parameter, and the words that are nobody's value.
fn param<'w>(args: &'w [String], full: &str, least: usize) -> Option<&'w str> {
    let at = args.iter().position(|a| is_param(a, full, least))?;
    match args[at].split_once(':') {
        Some((_, v)) if !v.is_empty() => Some(v),
        _ => args.get(at + 1).map(String::as_str),
    }
}

/// How a path's odd spellings end.
enum Spelled {
    Plain(String),
    /// Another computer's (`\\host\share`).
    Elsewhere,
    Unreadable,
}

/// A word with Windows' other spellings of a path taken back to the plain one: `\` as `/`,
/// `\\?\C:\x`, `\\.\C:\x`, `\\localhost\C$\x`, `FileSystem::C:\x`, `C:x` in a folder of that
/// drive, dots and blanks at a name's end. (Short names and links are the system's to work out:
/// `real`.)
fn spelled(w: &str, dirs: &Dirs) -> Spelled {
    let mut s = w.replace('\\', "/");
    if let Some(at) = s.find("::")
        && s[..at].to_ascii_lowercase().ends_with("filesystem")
    {
        s = s[at + 2..].to_string();
    }
    let drive = |b: &[u8]| b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    if s.starts_with("//?/") || s.starts_with("//./") || s.starts_with("/??/") {
        let rest = &s[4..];
        if rest.get(..4).is_some_and(|u| u.eq_ignore_ascii_case("unc/")) {
            s = format!("//{}", &rest[4..]);
        } else if drive(rest.as_bytes()) && rest.as_bytes().get(2).is_none_or(|c| *c == b'/') {
            s = rest.to_string();
        } else {
            return Spelled::Unreadable;
        }
    }
    if let Some(rest) = s.strip_prefix("//") {
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        let share = path.split('/').next().unwrap_or("");
        let word = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '$' | ' ' | '@' | '…'));
        if word(host) && word(share) {
            let low = host.to_ascii_lowercase();
            let me = low == "localhost" || low == "." || low.starts_with("127.") || low == "--1.ipv6-literal.net" || std::env::var("COMPUTERNAME").is_ok_and(|n| n.eq_ignore_ascii_case(host));
            let c = share.as_bytes();
            if !(me && c.len() == 2 && c[1] == b'$' && c[0].is_ascii_alphabetic()) {
                return Spelled::Elsewhere;
            }
            s = format!("{}:/{}", &share[..1], path[2..].trim_start_matches('/'));
        }
    }
    let b = s.as_bytes();
    if drive(b) && b.get(2) != Some(&b'/') {
        // the folder this drive was left in: ours, if we're on it
        let same = |d: &Option<PathBuf>| d.as_ref().is_some_and(|d| d.to_string_lossy().get(..2).is_some_and(|x| x.eq_ignore_ascii_case(&s[..2])));
        if !dirs.is_empty() && dirs.iter().all(same) {
            s = if s.len() == 2 { ".".into() } else { s[2..].to_string() };
        } else if platform::WINDOWS || s.len() == 2 {
            return Spelled::Unreadable;
        }
    }
    if s.contains(". ") || s.contains(" /") || s.contains("./") || s.ends_with(['.', ' ']) {
        let part = |p: &str| {
            let t = p.trim_end_matches([' ', '.']);
            if t.is_empty() || t.contains(' ') && !s.contains('/') { p.to_string() } else { t.to_string() }
        };
        s = s.split('/').map(part).collect::<Vec<_>>().join("/");
    }
    Spelled::Plain(s)
}

/// The variables a path may use: they're in the agent's environment as in LocalLM's.
const PATH_VARS: [&str; 15] = [
    "USERPROFILE", "HOME", "HOMEDRIVE", "HOMEPATH", "TEMP", "TMP", "APPDATA", "LOCALAPPDATA", "ProgramData", "ProgramFiles", "SystemRoot", "windir", "SystemDrive",
    "PUBLIC", "ALLUSERSPROFILE",
];

fn path_var(name: &str) -> Option<String> {
    let known = PATH_VARS.iter().find(|v| v.eq_ignore_ascii_case(name))?;
    std::env::var(known).ok().filter(|v| !v.is_empty())
}

/// What `~` and `$HOME` may be: the profile folder, which is PowerShell's, and `HOME`, which is
/// LocalLM's (and Git Bash's) and can be another.
fn homes() -> Vec<String> {
    let mut out: Vec<String> = ["HOME", "USERPROFILE"].iter().filter_map(|v| path_var(v)).collect();
    out.dedup();
    out
}

fn add(dirs: &mut Dirs, d: Option<PathBuf>) {
    if !dirs.contains(&d) {
        dirs.push(d);
    }
}

/// What comes down the pipe to a command.
#[derive(Clone, Default)]
struct Fed {
    any: bool,
    /// A listing's folders, and whether it goes into theirs.
    listed: Option<(Vec<String>, bool)>,
}

impl Walk<'_> {
    fn script(&mut self, script: &str, dirs: &mut Dirs, _fed: bool) -> Option<String> {
        if self.depth > DEEPEST {
            return self.see.unreadable(DEEP);
        }
        self.depth += 1;
        let stmts = Parser::new(script).stmts(None, false);
        self.gather(&stmts);
        let r = self.stmts(&stmts, dirs);
        self.depth -= 1;
        r
    }

    // ---- variables

    fn gather(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            match s {
                Stmt::Group(g) => self.gather(g),
                Stmt::Unreadable(_) => {}
                Stmt::Set(names, value) => {
                    for n in names {
                        let v = value.as_deref().filter(|_| names.len() == 1).cloned();
                        self.vars.entry(n.clone()).or_default().push(v);
                    }
                    if let Some(v) = value {
                        self.gather(std::slice::from_ref(v));
                    }
                }
                Stmt::Pipe(elems, _) => {
                    for e in elems {
                        self.lost |= e.types.iter().any(|(t, _)| t.eq_ignore_ascii_case("ref"));
                        for (i, w) in e.words.iter().chain(&e.files).enumerate() {
                            if let Some(b) = &w.block {
                                self.gather(b);
                            }
                            for p in &w.pieces {
                                match p {
                                    Piece::Sub(s) | Piece::Other(s) => self.gather(s),
                                    Piece::Text(t) => {
                                        let t = t.to_ascii_lowercase();
                                        self.lost |= i == 0 && !e.expr && matches!(full_name(&t).as_str(), "set-variable" | "new-variable")
                                            || t.starts_with("variable:")
                                            || is_param(&t, "outvariable", 4)
                                            || is_param(&t, "pipelinevariable", 2)
                                            || matches!(t.as_str(), "-ov" | "-pv" | "-variable");
                                    }
                                    Piece::Var(_) => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn var(&self, name: &str, dirs: &Dirs, deep: u32) -> Vec<String> {
        let unknown = || vec![UNKNOWN.to_string()];
        let set = self.vars.get(name);
        let mut out = match name {
            "true" => return vec!["True".into()],
            "false" => return vec!["False".into()],
            "null" => return vec![String::new()],
            "home" => Some(homes()).filter(|h| !h.is_empty()).unwrap_or_else(unknown),
            "pwd" => dirs.iter().map(|d| d.as_ref().map_or(UNKNOWN.to_string(), |d| d.to_string_lossy().into_owned())).collect(),
            n if n.starts_with("env:") => path_var(&n[4..]).map_or_else(|| if set.is_some() { vec![] } else { unknown() }, |v| vec![v]),
            _ if self.lost || set.is_none() => return unknown(),
            _ => vec![],
        };
        for v in set.into_iter().flatten() {
            if deep > 5 || out.len() > MOST {
                return unknown();
            }
            match v {
                Some(s) => out.extend(self.value(std::slice::from_ref(s), dirs, deep + 1).unwrap_or_else(unknown)),
                None => out.extend(unknown()),
            }
        }
        out
    }

    /// The values of `( … )`, if they can be told: plain values, or a path put together.
    fn value(&self, stmts: &[Stmt], dirs: &Dirs, deep: u32) -> Option<Vec<String>> {
        let [Stmt::Pipe(elems, _)] = stmts else { return None };
        let [e] = &elems[..] else { return None };
        if e.expr {
            let ok = e.plain && e.words.iter().all(|w| w.block.is_none());
            return ok.then(|| e.words.iter().flat_map(|w| self.values(w, dirs, deep + 1)).collect());
        }
        let words = self.expand(&e.words, dirs, deep + 1);
        let mut out = vec![];
        for w in words {
            let (name, args) = w.split_first()?;
            let given: Vec<&str> = args.iter().map(String::as_str).filter(|a| !a.starts_with('-')).collect();
            match full_name(name).as_str() {
                "join-path" if !given.is_empty() => out.push(given.join("/")),
                "resolve-path" | "convert-path" | "get-item" if given.len() == 1 => out.push(given[0].into()),
                _ => return None,
            }
        }
        Some(out)
    }

    fn values(&self, w: &Word, dirs: &Dirs, deep: u32) -> Vec<String> {
        if w.splat {
            return vec![format!("@{UNKNOWN}")];
        }
        if w.block.is_some() {
            return vec![];
        }
        let mut out = vec![String::new()];
        for p in &w.pieces {
            let vals = match p {
                Piece::Text(t) => vec![t.clone()],
                Piece::Var(v) => self.var(v, dirs, deep),
                Piece::Sub(s) if deep <= 6 => self.value(s, dirs, deep).unwrap_or_else(|| vec![OUTPUT.into()]),
                Piece::Sub(_) => vec![OUTPUT.into()],
                Piece::Other(_) => {
                    // a member of a value: nothing of the value holds
                    return vec![UNKNOWN.into()];
                }
            };
            if out.len() * vals.len() > MOST {
                return vec![UNKNOWN.into()];
            }
            out = out.iter().flat_map(|a| vals.iter().map(move |v| format!("{a}{v}"))).collect();
        }
        // (`~` alone is read as `HOME` later: here it's the profile folder too)
        let tilde = |v: &str| v.strip_prefix('~').filter(|r| r.is_empty() || r.starts_with(['/', '\\'])).map(String::from);
        let more: Vec<String> = out.iter().filter_map(|v| tilde(v)).flat_map(|r| homes().into_iter().skip(1).map(move |h| format!("{h}{r}"))).collect();
        out.extend(more);
        out
    }

    /// Each way the words may turn out.
    fn expand(&self, words: &[Word], dirs: &Dirs, deep: u32) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = vec![vec![]];
        for w in words.iter().filter(|w| w.block.is_none()) {
            let mut vals = self.values(w, dirs, deep);
            vals.sort();
            vals.dedup();
            if vals.is_empty() {
                continue;
            }
            if out.len() * vals.len() > MOST {
                vals = vec![UNKNOWN.into()];
            }
            out = out.iter().flat_map(|a| vals.iter().map(move |v| a.iter().cloned().chain([v.clone()]).collect())).collect();
        }
        out
    }

    // ---- statements

    fn stmts(&mut self, stmts: &[Stmt], dirs: &mut Dirs) -> Option<String> {
        for (i, s) in stmts.iter().enumerate() {
            let why = match s {
                Stmt::Group(g) => self.stmts(g, dirs),
                Stmt::Unreadable(why) => self.see.unreadable(why),
                Stmt::Set(_, v) => v.as_ref().and_then(|v| self.stmts(std::slice::from_ref(&**v), dirs)),
                Stmt::Pipe(elems, end) => {
                    let before = dirs.clone();
                    let mut fed = Fed::default();
                    let mut why = None;
                    for e in elems {
                        let next = self.elem(e, dirs, &fed);
                        match next {
                            Ok(f) => fed = f,
                            Err(w) => {
                                why = Some(w);
                                break;
                            }
                        }
                    }
                    // `cd x && …`: what comes next runs in x only (to the end of the chain, which
                    // `;` ends: from there on the folder before counts again)
                    if why.is_none() && *end == End::And && *dirs != before {
                        let moved: Dirs = dirs.iter().filter(|d| !before.contains(d)).cloned().collect();
                        let chain = stmts[i + 1..].iter().position(|s| !matches!(s, Stmt::Pipe(_, End::And))).map_or(stmts.len(), |n| i + 2 + n);
                        let mut there = moved;
                        why = self.stmts(&stmts[i + 1..chain.min(stmts.len())], &mut there);
                        for d in there {
                            add(dirs, d);
                        }
                        if why.is_none() {
                            return self.stmts(&stmts[chain.min(stmts.len())..], dirs);
                        }
                    }
                    why
                }
            };
            if why.is_some() {
                return why;
            }
        }
        None
    }

    /// What stands inside a word: `$( … )`, blocks, a member's arguments.
    fn inside(&mut self, w: &Word, dirs: &mut Dirs) -> Option<String> {
        if let Some(b) = &w.block
            && let Some(why) = self.stmts(b, dirs)
        {
            return Some(why);
        }
        for p in &w.pieces {
            if let Piece::Sub(s) | Piece::Other(s) = p
                && let Some(why) = self.stmts(s, dirs)
            {
                return Some(why);
            }
        }
        None
    }

    /// The words of a command to the check, in every spelling that may matter.
    fn words(&mut self, words: &[String], dirs: &Dirs) -> Option<String> {
        let mut all: Vec<String> = vec![];
        for w in words {
            let value = w.strip_prefix('-').and_then(|_| w.split_once([':', '='])).map(|(_, v)| v);
            for w in std::iter::once(w.as_str()).chain(value).chain(w.split_once('=').map(|(_, v)| v)) {
                match spelled(w, dirs) {
                    Spelled::Plain(s) => {
                        // a stream of the file: `x.json::$DATA`, `x.json:name`
                        if let Some(at) = s.char_indices().skip(2).find(|(_, c)| *c == ':').map(|(n, _)| n)
                            && !s[at..].starts_with("://")
                        {
                            all.push(s[..at].to_string());
                        }
                        all.push(s);
                    }
                    Spelled::Elsewhere => {
                        if let Some(why) = self.see.unreadable(&format!("it opens {w}, on another computer")) {
                            return Some(why);
                        }
                    }
                    Spelled::Unreadable => {
                        if let Some(why) = self.see.unreadable(&format!("it names a path in a way LocalLM can't read ({w})")) {
                            return Some(why);
                        }
                    }
                }
            }
        }
        all.dedup();
        self.see.words(&all, dirs)
    }

    fn program(&mut self, name: &str, args: &[String], fed: bool, dirs: &Dirs) -> Option<String> {
        let args: Vec<String> = args.iter().map(|a| if let Spelled::Plain(s) = spelled(a, dirs) { s } else { a.clone() }).collect();
        self.see.program(name, &args, fed, dirs)
    }

    fn elem(&mut self, e: &Elem, dirs: &mut Dirs, fed: &Fed) -> Result<Fed, String> {
        let ok = |r: Option<String>| r.map_or(Ok(()), Err);
        for w in e.words.iter().chain(&e.files) {
            ok(self.inside(w, dirs))?;
        }
        if e.raw {
            ok(self.see.unreadable("it uses --%, which hands the rest of the line on as it is"))?;
        }
        for (t, member) in &e.types {
            if type_risk(t, member.as_deref()) {
                ok(self.see.unreadable(&format!("it uses .NET's [{t}], and LocalLM can't tell what that does")))?;
            }
        }
        for (n, args, block) in &e.calls {
            let odd = n.starts_with("invoke") || n == UNKNOWN || (n == "delete" && *args) || (n == "foreach" && !block) || matches!(n.as_str(), "newscriptblock" | "expandstring" | "createinstance" | "shellexecute");
            if odd {
                ok(self.see.unreadable(&format!("it calls {} on something, and LocalLM can't tell what that does", if n == UNKNOWN { "a method" } else { n })))?;
            }
        }
        for f in &e.files {
            for v in self.values(f, dirs, 0) {
                ok(self.words(&[v], dirs))?;
            }
        }
        let out = Fed { any: true, listed: None };
        if e.expr {
            let vals: Vec<String> = e.words.iter().flat_map(|w| self.values(w, dirs, 0)).collect();
            ok(self.words(&vals, dirs))?;
            return Ok(out);
        }
        let Some(first) = e.words.first() else { return Ok(out) };
        if first.block.is_some() {
            return Ok(out);
        }
        // a block kept in a variable was read where it was made
        if let [Piece::Var(v)] = &first.pieces[..]
            && !self.lost
            && let Some(set) = self.vars.get(v)
            && set.iter().all(|s| matches!(s, Some(Stmt::Group(_)))
                || matches!(s, Some(Stmt::Pipe(p, _)) if matches!(&p[..], [e] if matches!(&e.words[..], [w] if w.block.is_some()))))
        {
            return Ok(out);
        }
        let mut out = out;
        for words in self.expand(&e.words, dirs, 0) {
            let blocks = e.words.iter().any(|w| w.block.is_some());
            out = self.command(&words, dirs, fed, blocks)?;
        }
        Ok(out)
    }

    fn command(&mut self, words: &[String], dirs: &mut Dirs, fed: &Fed, blocks: bool) -> Result<Fed, String> {
        let ok = |r: Option<String>| r.map_or(Ok(()), Err);
        let mut out = Fed { any: true, listed: None };
        let Some((first, args)) = words.split_first() else { return Ok(out) };
        if first.contains('$') {
            ok(self.words(words, dirs))?;
            ok(self.see.unreadable(PROGRAM))?;
            return Ok(out);
        }
        ok(self.words(words, dirs))?;
        let name = full_name(first);
        let splat = args.iter().any(|a| a.starts_with('@') && a.contains(UNKNOWN));
        if splat && WATCHED.contains(&name.as_str()) {
            ok(self.see.unreadable("its arguments are a list that only the shell will know"))?;
        }
        if args.iter().chain([first]).any(|a| ["function:", "alias:"].iter().any(|p| a.to_ascii_lowercase().starts_with(p))) {
            ok(self.see.unreadable("it gives a command another meaning"))?;
        }
        let given = || args.iter().filter(|a| !a.starts_with('-'));
        match name.as_str() {
            "set-location" | "push-location" => {
                let to = param(args, "path", 2).or_else(|| param(args, "literalpath", 2)).or_else(|| given().next().map(String::as_str));
                match to {
                    None if args.is_empty() => {}
                    // `cd -` goes back: a folder it was in
                    None => {}
                    Some(t) if t == "+" => {}
                    Some(t) => {
                        let t = match spelled(t, dirs) {
                            Spelled::Plain(s) => s,
                            _ => UNKNOWN.into(),
                        };
                        for d in dirs.clone() {
                            add(dirs, resolve(&t, d.as_deref()).map(|p| if platform::WINDOWS { normal(&p) } else { p }));
                        }
                    }
                }
            }
            "pop-location" => {}
            n if is_drive(n) => add(dirs, None),
            "invoke-expression" => {
                let text = args.iter().filter(|a| !is_param(a, "command", 1)).cloned().collect::<Vec<_>>().join(" ");
                if text.is_empty() || text.contains(UNKNOWN) || text.contains(OUTPUT) {
                    ok(self.see.unreadable(GIVEN))?;
                } else {
                    ok(self.script(&text, dirs, false))?;
                }
            }
            "start-process" => ok(self.start_process(args, dirs))?,
            "invoke-command" if args.iter().any(|a| ["computername", "hostname", "session", "connectionuri", "vmname", "containerid"].iter().any(|p| is_param(a, p, 2)) || is_param(a, "cn", 2)) => {
                ok(self.see.unreadable("it runs commands on another computer"))?;
            }
            // `… | % Delete`
            "foreach-object" => {
                let member = param(args, "membername", 1).or_else(|| given().next().map(String::as_str));
                if !blocks && member.is_some_and(|m| m.contains('$') || ["delete", "invoke"].iter().any(|n| m.to_ascii_lowercase().starts_with(n))) {
                    ok(self.see.unreadable("it calls a method on each thing it's given, and LocalLM can't tell what that does"))?;
                }
            }
            "set-alias" | "new-alias" => {
                let to = param(args, "value", 1).or_else(|| given().nth(1).map(String::as_str)).unwrap_or(UNKNOWN);
                if to.contains('$') || WATCHED.contains(&full_name(to).as_str()) {
                    ok(self.see.unreadable("it gives a command another name"))?;
                }
            }
            "new-psdrive" | "subst" => ok(self.see.unreadable("it gives a folder another name"))?,
            "net" if args.first().is_some_and(|a| a.eq_ignore_ascii_case("use")) => ok(self.see.unreadable("it connects to another computer (net use)"))?,
            "new-item" if args.iter().any(|a| ["junction", "symboliclink", "hardlink"].contains(&a.to_ascii_lowercase().as_str())) => {
                let paths: Vec<String> = given().filter(|a| !["junction", "symboliclink", "hardlink"].contains(&a.to_ascii_lowercase().as_str())).cloned().collect();
                ok(self.program("mklink", &paths, false, dirs))?;
            }
            "new-object" => {
                if args.iter().any(|a| is_param(a, "comobject", 2)) {
                    ok(self.see.unreadable("it drives another program through COM, and LocalLM can't tell what that does"))?;
                }
                if let Some(t) = param(args, "typename", 1).or_else(|| given().next().map(String::as_str))
                    && type_risk(t, None)
                {
                    ok(self.see.unreadable(&format!("it uses .NET's {t}, and LocalLM can't tell what that does")))?;
                }
            }
            "get-childitem" | "get-item" => {
                ok(self.program(&name, args, fed.any, dirs))?;
                let all = args.iter().any(|a| super::is_recurse_flag(a));
                let mut roots: Vec<String> = vec![];
                let mut value = false;
                for a in args {
                    if std::mem::take(&mut value) {
                        continue;
                    }
                    match a.strip_prefix('-') {
                        Some(_) if a.contains(':') && !a.ends_with(':') => roots.extend(a.split_once(':').filter(|_| is_param(a, "path", 2) || is_param(a, "literalpath", 2)).map(|(_, v)| v.to_string())),
                        Some(_) => value = ["filter", "include", "exclude", "depth", "attributes", "name-"].iter().any(|p| is_param(a, p, 3)),
                        None => roots.push(a.clone()),
                    }
                }
                if roots.is_empty() {
                    roots.push(if fed.any { UNKNOWN.into() } else { ".".into() });
                }
                out.listed = Some((roots, all));
            }
            // they pass on what they're given
            "where-object" | "select-object" | "sort-object" | "tee-object" => out.listed.clone_from(&fed.listed),
            "remove-item" => {
                let mut args = args.to_vec();
                if fed.any && super::remove_targets(&args).is_empty() {
                    match &fed.listed {
                        Some((roots, all)) if !roots.iter().any(|r| r.contains('$')) => {
                            if *all {
                                args.push("-Recurse".into());
                            }
                            args.extend(roots.iter().map(|r| if r.contains(['*', '?', '[']) { r.clone() } else { format!("{}/*", r.trim_end_matches(['/', '\\'])) }));
                        }
                        _ => {}
                    }
                }
                ok(self.program("remove-item", &args, fed.any, dirs))?;
            }
            _ => ok(self.run(&name, args, fed.any, dirs))?,
        }
        Ok(out)
    }

    /// A program, from PowerShell or cmd.exe.
    fn run(&mut self, name: &str, args: &[String], fed: bool, dirs: &mut Dirs) -> Option<String> {
        match name {
            "cmd" => match super::cmd_script(args) {
                Some(s) if args.iter().any(|a| a.to_ascii_lowercase().starts_with("/v")) && s.contains('!') => self.see.unreadable(PROGRAM),
                Some(s) => self.cmd(&s, dirs),
                None if fed => self.see.unreadable(GIVEN),
                None => None,
            },
            "powershell" | "pwsh" | "powershell_ise" => self.powershell(args, fed, dirs),
            // Git Bash, MSYS, and the programs of theirs that only run another
            "bash" | "sh" | "zsh" | "dash" | "ksh" | "fish" | "env" | "xargs" | "nohup" | "nice" | "find" | "busybox" => {
                let line = unix_paths(&shell::quoted(&[&[name.to_string()], args].concat()), "/");
                if fed && args.is_empty() { self.see.unreadable(GIVEN) } else { shell::walk(&line, dirs.clone(), self.see) }
            }
            "wsl" => {
                let line = super::wsl_command(args)?;
                shell::walk(&unix_paths(&line, "/mnt/"), dirs.clone(), self.see)
            }
            _ => self.program(name, args, fed, dirs),
        }
    }

    fn start_process(&mut self, args: &[String], dirs: &Dirs) -> Option<String> {
        let verb = param(args, "verb", 1);
        if let Some(v) = verb.filter(|v| v.eq_ignore_ascii_case("runas") || v.eq_ignore_ascii_case("runasuser") || v.contains('$')) {
            return self.program("start-process -verb", &[v.to_string()], false, dirs);
        }
        if args.iter().any(|a| is_param(a, "credential", 2)) {
            return self.program("start-process -verb", &["-Credential".into()], false, dirs);
        }
        let (mut plain, mut program, mut given, mut cwd) = (vec![], None, vec![], None);
        let mut i = 0;
        let mut list = false;
        while let Some(a) = args.get(i) {
            let valued = |p: &str, n: usize| is_param(a, p, n);
            let value = a.split_once(':').map(|(_, v)| v.to_string()).filter(|v| a.starts_with('-') && !v.is_empty());
            if valued("filepath", 1) || valued("workingdirectory", 2) {
                let v = value.or_else(|| {
                    i += 1;
                    args.get(i).cloned()
                });
                if valued("filepath", 1) { program = v } else { cwd = v }
                list = false;
            } else if valued("argumentlist", 1) || valued("args", 4) {
                given.extend(value);
                list = true;
            } else if a.starts_with('-') && !list {
                // (a switch, or one whose value then counts as an argument: read all the same)
            } else if list {
                // everything after -ArgumentList, its list and what may follow it
                given.push(a.clone());
            } else {
                plain.push(a.clone());
            }
            i += 1;
        }
        let mut plain = plain.into_iter();
        let program = program.or_else(|| plain.next())?;
        let given: Vec<String> = plain.chain(given).collect();
        if program.contains('$') {
            return self.see.unreadable(PROGRAM);
        }
        // it hands them on as one line, which the program splits again
        let line = given.join(" ");
        let words: Vec<String> = cmd_commands(&line).into_iter().flatten().collect();
        let mut dirs = dirs.clone();
        if let Some(d) = cwd {
            dirs = dirs.iter().map(|c| resolve(&d.replace('\\', "/"), c.as_deref())).collect();
        }
        let name = full_name(&program);
        if name == "cmd" {
            let s = super::cmd_script(&line.split(' ').map(String::from).collect::<Vec<_>>())?;
            return self.cmd(&s, &mut dirs);
        }
        if (line.contains(UNKNOWN) || line.contains(OUTPUT)) && WATCHED.contains(&name.as_str()) {
            return self.see.unreadable("its arguments are a list that only the shell will know");
        }
        self.run(&name, &words, false, &mut dirs)
    }

    /// `powershell [options] [-Command] <script…>`
    fn powershell(&mut self, args: &[String], fed: bool, dirs: &mut Dirs) -> Option<String> {
        const TAKES_VALUE: [&str; 21] = [
            "executionpolicy", "ep", "ex", "exe", "windowstyle", "w", "win", "inputformat", "if", "inp", "outputformat", "of", "o", "out",
            "configurationname", "config", "psconsolefile", "version", "v", "settingsfile", "custompipename",
        ];
        let mut i = 0;
        while let Some(a) = args.get(i) {
            let Some(opt) = a.strip_prefix('-').or_else(|| a.strip_prefix('/')).map(str::to_ascii_lowercase) else {
                // the first word that isn't an option starts the command (or names a file)
                return self.given_script(&args[i..], dirs);
            };
            if opt.is_empty() {
                return self.see.unreadable(GIVEN);
            }
            if "command".starts_with(&opt) || "commandwithargs".starts_with(&opt) || opt == "cwa" {
                return if args.get(i + 1).is_some_and(|a| a == "-") { self.see.unreadable(GIVEN) } else { self.given_script(&args[i + 1..], dirs) };
            }
            if opt == "e" || opt == "ec" || (opt.len() >= 2 && "encodedcommand".starts_with(&opt)) || (opt.len() >= 2 && "encodedarguments".starts_with(&opt)) {
                return self.see.unreadable("it runs an encoded PowerShell command, which can't be read");
            }
            if opt == "f" || (opt.len() >= 2 && "file".starts_with(&opt)) {
                return if args.get(i + 1).is_some_and(|a| a == "-") { self.see.unreadable(GIVEN) } else { None };
            }
            if opt == "wd" || (opt.len() >= 2 && "workingdirectory".starts_with(&opt)) {
                let d = args.get(i + 1).map(|d| d.replace('\\', "/")).unwrap_or_default();
                *dirs = dirs.iter().map(|c| resolve(&d, c.as_deref())).collect();
                i += 2;
                continue;
            }
            i += if TAKES_VALUE.contains(&opt.as_str()) { 2 } else { 1 };
        }
        if fed { self.see.unreadable(GIVEN) } else { None }
    }

    fn given_script(&mut self, words: &[String], dirs: &mut Dirs) -> Option<String> {
        let text = words.join(" ");
        if text.contains(UNKNOWN) || text.contains(OUTPUT) { self.see.unreadable(GIVEN) } else { self.script(&text, &mut dirs.clone(), false) }
    }

    /// A cmd.exe line. Every word of a command is looked at as a program (`if … rd`, `for … do rd`,
    /// `start "" rd` put programs after other words), so an `echo rd /s /q C:\` asks too: the safe
    /// side.
    fn cmd(&mut self, line: &str, dirs: &mut Dirs) -> Option<String> {
        if self.depth > DEEPEST {
            return self.see.unreadable(DEEP);
        }
        self.depth += 1;
        let r = self.cmd_line(line, dirs);
        self.depth -= 1;
        r
    }

    fn cmd_line(&mut self, line: &str, dirs: &mut Dirs) -> Option<String> {
        for words in cmd_commands(line) {
            let words: Vec<String> = words.iter().map(|w| cmd_word(w, dirs)).collect();
            if words[0] == ">" {
                if let Some(why) = self.words(&words[1..], dirs) {
                    return Some(why);
                }
                continue;
            }
            if let Some(why) = self.words(&words, dirs) {
                return Some(why);
            }
            if words[0].contains('$') {
                if let Some(why) = self.see.unreadable(PROGRAM) {
                    return Some(why);
                }
                continue;
            }
            if words.len() == 1 && is_drive(&words[0]) {
                add(dirs, None);
                continue;
            }
            for (i, w) in words.iter().enumerate() {
                let w = w.trim_matches(['\'', '`', '@']);
                // cmd reads `cd..`, `cd\` and `rd/s/q` as the command and its first argument
                let glued: Vec<String>;
                let (name, args) = match split_glued(w) {
                    Some((name, first)) => {
                        glued = std::iter::once(first).chain(words[i + 1..].iter().cloned()).collect();
                        (name, &glued[..])
                    }
                    None => (program_name(w), &words[i + 1..]),
                };
                let why = match name.as_str() {
                    "cd" | "chdir" | "pushd" => {
                        if let Some(to) = super::cmd_targets(args).next() {
                            for d in dirs.clone() {
                                add(dirs, resolve(&to.replace('\\', "/"), d.as_deref()).map(|p| if platform::WINDOWS { normal(&p) } else { p }));
                            }
                        }
                        None
                    }
                    "rmdir" => self.program("rd", args, false, dirs),
                    "erase" => self.program("del", args, false, dirs),
                    "forfiles" => super::forfiles_script(args).and_then(|s| self.cmd(&s, &mut vec![None])),
                    "subst" => self.see.unreadable("it gives a folder another name"),
                    "mklink" => self.program("mklink", &super::cmd_targets(args).map(String::from).collect::<Vec<_>>(), false, dirs),
                    "" => None,
                    _ => self.run(&name, args, false, dirs),
                };
                if why.is_some() {
                    return why;
                }
            }
        }
        None
    }
}

/// A command's name in full, lowercase: aliases undone, without its module, folder or `.exe`.
fn full_name(w: &str) -> String {
    let base = program_name(w);
    // `rm.exe` is Git's
    let bare = !w.contains(['/', '\\']) && w.to_lowercase() == base;
    ALIASES.iter().find(|(a, _)| bare && *a == base).map_or(base, |(_, n)| (*n).to_string())
}

fn is_drive(w: &str) -> bool {
    let b = w.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// `/c/Users` (Git Bash) or `/mnt/c/Users` (WSL) as `C:/Users`.
fn unix_paths(line: &str, before: &str) -> String {
    let c: Vec<char> = line.chars().collect();
    let pre: Vec<char> = before.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let starts = i == 0 || matches!(c[i - 1], ' ' | '\'' | '"' | '=' | ':' | '\n' | '\t' | '>' | '<');
        let l = i + pre.len();
        if platform::WINDOWS && starts && c[i..].starts_with(&pre) && c.get(l).is_some_and(char::is_ascii_alphabetic) && c.get(l + 1) == Some(&'/') {
            out.push(c[l]);
            out.push(':');
            i = l + 1;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

/// A word with the `%VAR%`s of paths put in; any other `%` makes it unknown.
fn cmd_word(w: &str, dirs: &Dirs) -> String {
    let mut out = String::new();
    let mut rest = w;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let value = after.find('%').and_then(|end| {
            let name = &after[..end];
            let v = if name.eq_ignore_ascii_case("cd") {
                match &dirs[..] {
                    [Some(d)] => Some(d.to_string_lossy().into_owned()),
                    _ => None,
                }
            } else {
                path_var(name)
            };
            v.map(|v| (v, end))
        });
        let Some((v, end)) = value else {
            out.push_str(UNKNOWN);
            return out;
        };
        out.push_str(&v);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// `cd..`, `cd\`, `rd/s`: cmd's own commands glued to their first argument, split.
fn split_glued(w: &str) -> Option<(String, String)> {
    let low = w.to_ascii_lowercase();
    ["chdir", "pushd", "rmdir", "erase", "cd", "rd", "del"].iter().find_map(|name| {
        let rest = low.strip_prefix(name)?;
        let glued = rest.starts_with(['.', '\\', '/']) && !matches!(rest, ".exe" | ".cmd" | ".bat" | ".com");
        glued.then(|| (name.to_string(), w[name.len()..].to_string()))
    })
}

/// The commands of a cmd.exe line, each as its words with quotes and `^` undone. `&` `&&` `||`
/// `|`, parentheses and new lines end a command; a redirection's file comes as a command of its
/// own, `>` and the file.
pub(super) fn cmd_commands(line: &str) -> Vec<Vec<String>> {
    let c: Vec<char> = line.chars().collect();
    let mut w = Words::default();
    let mut quoted = false;
    let mut i = 0;
    while i < c.len() {
        let x = c[i];
        if quoted {
            if x == '"' {
                quoted = false;
            } else {
                w.word.push(x);
            }
            i += 1;
            continue;
        }
        match x {
            '"' => {
                quoted = true;
                w.in_word = true;
            }
            '^' => {
                if i + 1 < c.len() {
                    i += 1;
                    if c[i] != '\n' {
                        w.word.push(c[i]);
                        w.in_word = true;
                    }
                }
            }
            ' ' | '\t' => w.end_word(),
            '&' | '|' | '(' | ')' | '\n' | '\r' => w.end_cmd(),
            '<' | '>' => {
                if w.in_word && w.word.chars().all(|d| d.is_ascii_digit()) {
                    w.word.clear();
                    w.in_word = false;
                } else {
                    w.end_word();
                }
                while i + 1 < c.len() && matches!(c[i + 1], '<' | '>') {
                    i += 1;
                }
                // `2>&1`: the other handle isn't a file name
                if c.get(i + 1) == Some(&'&') {
                    i += 1;
                    while i + 1 < c.len() && c[i + 1].is_ascii_digit() {
                        i += 1;
                    }
                } else {
                    w.skip_next = true;
                }
            }
            x => {
                w.word.push(x);
                w.in_word = true;
            }
        }
        i += 1;
    }
    w.end_cmd();
    w.out
}

#[derive(Default)]
struct Words {
    out: Vec<Vec<String>>,
    cmd: Vec<String>,
    word: String,
    in_word: bool,
    /// The next word is a redirection's file: it becomes a command of its own, `>` and the file,
    /// so it isn't an argument, but a check of every word still sees it.
    skip_next: bool,
}

impl Words {
    fn end_word(&mut self) {
        if !self.in_word {
            return;
        }
        self.in_word = false;
        let w = std::mem::take(&mut self.word);
        if std::mem::take(&mut self.skip_next) {
            // (not a descriptor: `>&2`, `<&-`)
            if w != "-" && !w.chars().all(|c| c.is_ascii_digit()) {
                self.out.push(vec![">".into(), w]);
            }
        } else {
            self.cmd.push(w);
        }
    }

    fn end_cmd(&mut self) {
        self.end_word();
        if !self.cmd.is_empty() {
            self.out.push(std::mem::take(&mut self.cmd));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The programs a script runs, as the checks get them, and what it can't read.
    #[derive(Default)]
    struct List(Vec<String>);
    impl See for List {
        fn words(&mut self, _: &[String], _: &Dirs) -> Option<String> {
            None
        }
        fn program(&mut self, name: &str, args: &[String], _: bool, _: &Dirs) -> Option<String> {
            self.0.push([&[name.to_string()], args].concat().join(" "));
            None
        }
        fn unreadable(&mut self, why: &str) -> Option<String> {
            self.0.push(format!("? {why}"));
            None
        }
    }
    fn runs(script: &str) -> Vec<String> {
        let mut l = List::default();
        walk(script, vec![Some("/p".into())], &mut l);
        l.0
    }

    #[test]
    fn scripts_are_read_as_powershell_reads_them() {
        for (script, want) in [
            ("a 'it''s' \"b`\"c\" # rm x", &["a it's b\"c"][..]),
            ("a `\n b; c", &["a b", "c"]),
            ("a |\n b\n| c", &["a", "b", "c"]),
            ("a x,\n y", &["a x y"]),
            ("if ($true) { a } elseif (b) { c } else { d }", &["a", "b", "c", "d"]),
            ("foreach ($f in a) { b $f }", &["a", "b $…"]),
            ("for ($i = 0; $i -lt 3; $i++) { a }", &["a"]),
            ("while (a) { b }; do { c } until (d)", &["a", "b", "c", "d"]),
            ("try { a } catch [IO.IOException], [Exception] { b } finally { c }", &["a", "b", "c"]),
            ("function f($x = (a)) { b }; f", &["a", "b", "f"]),
            ("$x = a; $y = 'q'; b $y", &["a", "b q"]),
            ("$x = if ($true) { a } else { b }; c", &["a", "b", "c"]),
            ("a \"x $(b y) z\"", &["b y", "a x $(…) z"]),
            ("a (b) @(c) @{k = d; 'l' = e}", &["b", "c", "d", "e", "a $(…) $(…) $…"]),
            ("a > out.txt 2>&1", &["a"]),
            ("return a", &["a"]),
            ("switch (a) { 'x' { b } default { c } }", &["a", "b", "c"]),
            ("& a b; . c", &["a b", "c"]),
            ("a @'\nrm x\n'@", &["a rm x\n"]),
            ("<# rm x #> a", &["a"]),
            ("a \u{2018}b c\u{2019} \u{2013}d", &["a b c -d"]),
            ("a 'b'c", &["a b c"]),
            ("a b'c'd", &["a bcd"]),
            ("cmd /c \"a & b\"", &["a", "b"]),
            ("powershell -NoProfile -c 'a; b'", &["a", "b"]),
            ("iex 'a b'", &["a b"]),
            ("7z x a", &["7z x a"]),
            ("a && b || c & d", &["a", "b", "c", "d"]),
            ("rm x", &["remove-item x"]),
            ("rm.exe x", &["rm x"]),
            ("Microsoft.PowerShell.Management\\Remove-Item x", &["remove-item x"]),
        ] {
            let mut got = runs(script);
            got.sort();
            let mut want: Vec<String> = want.iter().map(|w| w.to_string()).collect();
            want.sort();
            assert_eq!(got, want, "{script}");
        }
    }

    #[test]
    fn a_line_that_goes_on_is_told() {
        for l in ["a 'b", "a \"b", "a `", "a @'\nb", "if ($x) {", "a (", "<# a"] {
            assert!(unended(l), "{l}");
        }
        for l in ["", "a", "a 'b'", "a \"b`\"\"", "if ($x) { a }", "a \\"] {
            assert!(!unended(l), "{l}");
        }
    }

    #[test]
    fn windows_other_spellings_of_a_path_are_taken_back() {
        let at = vec![Some(PathBuf::from("C:/Users/me/p"))];
        let s = |w: &str| match spelled(w, &at) {
            Spelled::Plain(s) => s,
            Spelled::Elsewhere => "elsewhere".into(),
            Spelled::Unreadable => "unreadable".into(),
        };
        for (w, want) in [
            (r"C:\a\b", "C:/a/b"),
            (r"\\?\C:\a", "C:/a"),
            (r"\\.\c:\a", "c:/a"),
            (r"\??\C:\a", "C:/a"),
            (r"\\localhost\C$\a", "C:/a"),
            (r"\\127.0.0.1\c$\a", "c:/a"),
            (r"\\?\UNC\localhost\c$\a", "c:/a"),
            (r"FileSystem::C:\a", "C:/a"),
            (r"Microsoft.PowerShell.Core\FileSystem::C:\a", "C:/a"),
            (r"C:a\b", "a/b"),
            ("C:", "."),
            (r"C:\a.\b ", "C:/a/b"),
            (r"..\x", "../x"),
            (r"HKCU:\Software", "HKCU:/Software"),
            ("https://a.b/c", "https://a.b/c"),
            (r"\\host\share\x", "elsewhere"),
            ("//host/share", "elsewhere"),
            (r"\\localhost\Users\me", "elsewhere"),
            (r"\\?\UNC\host\share", "elsewhere"),
            (r"\\?\GLOBALROOT\x", "unreadable"),
            (r"\\?\Volume{1}\x", "unreadable"),
        ] {
            assert_eq!(s(w), want, "{w}");
        }
    }
}
