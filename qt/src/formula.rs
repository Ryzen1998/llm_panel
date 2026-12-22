//! LaTeX formulas in a reply as text a person can read: x², √(a + b), (a + b)/2, ∑ᵢ₌₁ⁿ i, each line of
//! an `aligned` on its own. Unicode only: no picture, no web page, so a formula is selected and copied
//! as what it shows. What isn't known here stays exactly as written: [`read`] gives `None`.
//!
//! [`lift`] takes the formulas out of a message before its Markdown is read (Markdown would eat
//! `\[`, `_` and `\\`) and leaves a mark in each one's place; `markdown.rs` puts the text there.
use pulldown_cmark::{Event, Options, Parser, Tag};
use std::ops::Range;

/// Round a formula's number in the text given to Markdown. Noncharacters: no real text has them.
pub const MARK: char = '\u{fdd0}';
pub const MARK_END: char = '\u{fdd1}';
/// Round what `\boxed` holds, in a formula's text.
pub const BOX: char = '\u{fdd2}';
pub const BOX_END: char = '\u{fdd3}';

/// A formula taken out of a message.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// As written, with its delimiters.
    pub raw: String,
    /// Its lines, readable; `None`: it can't be read, and `raw` is shown.
    pub lines: Option<Vec<String>>,
    /// On lines of its own (`$$`, `\[`).
    pub display: bool,
}

/// How long a formula that hasn't ended may be waited for while a reply streams.
const WAIT_DISPLAY: usize = 6000;
const WAIT_INLINE: usize = 200;

/// `text` with a mark for each formula, and the formulas. Code is left alone. `streaming`: more is on
/// its way, so a formula at the end that hasn't ended isn't shown as LaTeX: its finished lines are, or
/// nothing yet.
pub fn lift(text: &str, streaming: bool) -> (String, Vec<Formula>) {
    let none = || (text.to_string(), Vec::new());
    if !(text.contains('$') || text.contains('\\')) || text.contains(MARK) || text.contains(BOX) {
        return none();
    }
    let code = code_ranges(text);
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut found: Vec<Formula> = Vec::new();
    let mut from = 0; // copied up to here
    let mut i = 0;
    let mut next_code = 0;
    while i < b.len() {
        while next_code < code.len() && code[next_code].end <= i {
            next_code += 1;
        }
        if let Some(c) = code.get(next_code).filter(|c| c.start <= i) {
            i = c.end;
            continue;
        }
        if b[i] != b'$' && b[i] != b'\\' {
            i += 1;
            continue;
        }
        let stop = code.get(next_code).map_or(text.len(), |c| c.start);
        match open_at(text, i, stop) {
            Open::No(n) => i += n,
            Open::Closed { inner, end, display } => {
                let lead = quote_prefix(text, i);
                let body = unquoted(&text[inner], &lead);
                let mut lines = read(&body);
                let mut end = end;
                if display {
                    // the sentence's full stop stays with its formula
                    if let (Some(p), Some(last)) = (text[end..].chars().next().filter(|c| ".,;:".contains(*c)), lines.as_mut().and_then(|l| l.last_mut())) {
                        if !last.ends_with(['.', ',', ';', ':']) {
                            last.push(p);
                        }
                        end += 1;
                    }
                }
                out.push_str(&text[from..i]);
                put(&mut out, text, i, end, display, found.len());
                found.push(Formula { raw: unquoted(&text[i..end], &lead), lines, display });
                (i, from) = (end, end);
            }
            // (not the end of the message: a code block follows)
            Open::Waits { .. } if !streaming || stop < text.len() => i += 1 + (b[i] == b'\\' || b[i + 1..].first() == Some(&b'$')) as usize,
            Open::Waits { inner, display } => {
                out.push_str(&text[from..i]);
                let lead = quote_prefix(text, i);
                if let Some(lines) = display.then(|| so_far(&unquoted(&text[inner..], &lead))).flatten() {
                    put(&mut out, text, i, text.len(), true, found.len());
                    found.push(Formula { raw: String::new(), lines: Some(lines), display });
                }
                return (out, found);
            }
        }
    }
    if found.is_empty() {
        return none();
    }
    out.push_str(&text[from..]);
    (out, found)
}

/// The code in a message, as Markdown sees it: blocks and `spans`.
fn code_ranges(text: &str) -> Vec<Range<usize>> {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    Parser::new_ext(text, opts)
        .into_offset_iter()
        .filter(|(e, _)| matches!(e, Event::Code(_) | Event::Start(Tag::CodeBlock(_))))
        .map(|(_, r)| r)
        .collect()
}

/// Writes formula `n`'s mark. A display formula gets a paragraph of its own where that changes
/// nothing around it; in a list, a quote, a table or a heading its lines break inside the text.
fn put(out: &mut String, text: &str, at: usize, end: usize, display: bool, n: usize) {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let head = &text[line..at];
    let first = text[line..].chars().next().unwrap_or(' ');
    let listed = {
        let t = text[line..].trim_start_matches(|c: char| c.is_ascii_digit());
        (t.len() < text[line..].len() && (t.starts_with(". ") || t.starts_with(") "))) || ["- ", "* ", "+ "].iter().any(|m| text[line..].starts_with(m))
    };
    let own = display && !matches!(first, ' ' | '\t' | '>' | '|' | '#') && !listed;
    if own {
        if !head.is_empty() || line > 0 {
            out.push_str("\n\n");
        }
        out.push_str(&format!("{MARK}{n}{MARK_END}"));
        if end < text.len() {
            out.push_str("\n\n");
        }
    } else {
        out.push_str(&format!("{MARK}{n}{MARK_END}"));
    }
}

/// The `> ` a line in a quote begins with, up to `at`: the formula's other lines have it too.
fn quote_prefix(text: &str, at: usize) -> String {
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    text[line..at].chars().filter(|c| *c == '>').collect()
}

fn unquoted(s: &str, prefix: &str) -> String {
    if prefix.is_empty() {
        return s.to_string();
    }
    let strip = |l: &str| {
        let mut l = l;
        for _ in prefix.chars() {
            l = l.trim_start().strip_prefix('>').unwrap_or(l);
        }
        l.strip_prefix(' ').unwrap_or(l).to_string()
    };
    s.split('\n').enumerate().map(|(i, l)| if i == 0 { l.to_string() } else { strip(l) }).collect::<Vec<_>>().join("\n")
}

enum Open {
    /// No formula: go on so many bytes.
    No(usize),
    Closed { inner: Range<usize>, end: usize, display: bool },
    /// It began, and the text ends before it does.
    Waits { inner: usize, display: bool },
}

/// What begins at `i`, a `$` or a `\`, and ends before `stop`.
fn open_at(text: &str, i: usize, stop: usize) -> Open {
    let rest = &text[i..stop];
    let ends = stop == text.len();
    let closed = |open: usize, inner: usize, close: usize, display| Open::Closed { inner: i + open..i + open + inner, end: i + open + inner + close, display };
    // up to `close`, over no blank line; an escaped sign doesn't close
    let until = |from: usize, close: &str| -> Result<usize, bool> {
        let s = &rest[from..];
        let mut k = 0;
        while k < s.len() {
            if s[k..].starts_with(close) {
                return Ok(k);
            }
            let c = s[k..].chars().next().unwrap_or(' ');
            if c == '\n' && s[k + 1..].trim_start_matches([' ', '\t', '>']).starts_with('\n') {
                return Err(false);
            }
            k += if c == '\\' { 1 + s[k + 1..].chars().next().map_or(0, char::len_utf8) } else { c.len_utf8() };
        }
        Err(ends)
    };
    if rest.starts_with('\\') {
        for (open, close, display) in [("\\[", "\\]", true), ("\\(", "\\)", false)] {
            if !rest.starts_with(open) {
                continue;
            }
            return match until(2, close) {
                Ok(n) if maths(&rest[2..2 + n], display) => closed(2, n, 2, display),
                Err(true) if rest.len() < if display { WAIT_DISPLAY } else { WAIT_INLINE } => Open::Waits { inner: i + 2, display },
                _ => Open::No(2),
            };
        }
        if let Some(name) = rest.strip_prefix("\\begin{").and_then(|r| r.split_once('}')).map(|r| r.0).filter(|n| LINES.contains(&n.trim_end_matches('*'))) {
            let close = format!("\\end{{{name}}}");
            return match rest.find(&close) {
                Some(n) => Open::Closed { inner: i..i + n + close.len(), end: i + n + close.len(), display: true },
                None if ends && rest.len() < WAIT_DISPLAY => Open::Waits { inner: i, display: true },
                None => Open::No(1),
            };
        }
        // (an escaped sign, a letter after a path's backslash; a lone one at the end may open yet)
        return match rest[1..].chars().next() {
            Some(c) if c.is_ascii_punctuation() => Open::No(2),
            None if ends => Open::Waits { inner: i + 1, display: false },
            _ => Open::No(1),
        };
    }
    if rest.starts_with("$$") {
        return match until(2, "$$") {
            Ok(n) if maths(&rest[2..2 + n], true) => closed(2, n, 2, true),
            Err(true) if rest.len() < WAIT_DISPLAY && may_be_display(&rest[2..]) => Open::Waits { inner: i + 2, display: true },
            _ => Open::No(2),
        };
    }
    // a price or a variable stands in a word, or has no partner that could close it
    if text[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric()) {
        return Open::No(1);
    }
    let line = rest[1..].split('\n').next().unwrap_or("");
    let mut k = 0;
    while let Some(n) = line[k..].find('$') {
        if line[..k + n].ends_with('\\') {
            k += n + 1;
            continue;
        }
        let after = text[i + 1 + k + n + 1..].chars().next();
        let inner = &line[..k + n];
        return if after.is_none_or(|c| !c.is_alphanumeric() && c != '$') && dollar(inner) { closed(1, inner.len(), 1, false) } else { Open::No(1) };
    }
    if ends && rest.len() == line.len() + 1 && rest.len() < WAIT_INLINE && may_be_dollar(line) { Open::Waits { inner: i + 1, display: false } } else { Open::No(1) }
}

/// Words of two letters or more that no command or brace holds: prose, a variable, a path.
fn has_words(s: &str) -> bool {
    let (mut depth, mut run, mut in_cmd) = (0i32, 0, false);
    for c in s.chars() {
        match c {
            '\\' => (in_cmd, run) = (true, 0),
            _ if c.is_ascii_alphabetic() && in_cmd => {}
            _ if c.is_alphabetic() => {
                in_cmd = false;
                run += (depth == 0) as i32;
                if run > 2 {
                    return true;
                }
            }
            _ => {
                (in_cmd, run) = (false, 0);
                depth += (c == '{') as i32 - (c == '}') as i32;
            }
        }
    }
    false
}

fn has_command(s: &str) -> bool {
    s.as_bytes().windows(2).any(|w| w[0] == b'\\' && w[1].is_ascii_alphabetic())
}

/// Whether what stands between `\(` and `\)`, `\[` and `\]` or two `$$` is a formula: these are also
/// how Markdown writes plain brackets, and `$$` is a shell's own number.
fn maths(s: &str, display: bool) -> bool {
    let signs = if display { "^_=+*/<>-" } else { "^_=" };
    !s.trim().is_empty() && (has_command(s) || (!has_words(s) && (s.contains(|c| signs.contains(c)) || !display)))
}

fn may_be_display(s: &str) -> bool {
    has_command(s) || !has_words(s)
}

/// Whether what stands between two `$` on a line is a formula: "$5 to $10", "$HOME/bin:$PATH" aren't.
fn dollar(s: &str) -> bool {
    let t = s.trim();
    let spaced = t.len() != s.len();
    let strong = has_command(s) || s.contains('^') || (s.contains('_') && s.contains('{'));
    // (a price here and another later, with a formula between them)
    if t.is_empty() || (spaced && (!strong || has_words(s))) || !t.contains(char::is_alphanumeric) || ["\\(", "\\["].iter().any(|o| t.contains(o)) || !has_command(s) && has_words(s) {
        return false;
    }
    strong || (!has_words(t) && !t.starts_with(['(', '{', '!', '?', '@', '#', '*']) && !t.ends_with(['=', '+', '-', '*', '/', ',', ';', ':', '(', '[', '{', '&', '|', '.', '"', '\'']) && !t.contains(['"', '\'', '`', '&', ';']))
}

/// Whether `s`, after a `$` with none following yet, may still become a formula.
fn may_be_dollar(s: &str) -> bool {
    // (what comes before its first sign or command says enough)
    let head = s.split(['\\', '^']).next().unwrap_or("");
    let s = if head.len() < s.len() { head.trim_end() } else { s };
    if s.starts_with(' ') || has_words(s) {
        return false;
    }
    // "$5", "$5.99" may be the start of one; "$5 a", "$5, " no longer
    let after = s.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | ','));
    after.len() == s.len() || after.trim_start().is_empty() && !s.ends_with(' ') || after.trim_start().starts_with(['+', '-', '=', '<', '>', '*', '/', '\\', '_', '(']) || after.starts_with(|c: char| c.is_ascii_lowercase())
}

// ------------------------------------------------------------------------------ reading LaTeX

/// Environments whose rows are lines of their own.
const LINES: [&str; 9] = ["aligned", "align", "alignat", "gather", "gathered", "split", "equation", "eqnarray", "multline"];

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Cmd(String),
    Char(char),
    Open,
    Close,
    Sup,
    Sub,
    Amp,
    Row,
    Space,
}

#[derive(Clone, Debug)]
enum Node {
    /// A letter, a digit, a sign that stands as one.
    Ord(String),
    /// Stands as the writer spaced it: `/ : , ; | !`
    Loose(char),
    Bin(&'static str),
    Rel(String),
    Open(String),
    Close(String),
    /// sin, log, lim
    Fun(String),
    /// ∑, ∫
    Big(&'static str),
    Text(String),
    Group(Vec<Item>),
    Frac(Vec<Item>, Vec<Item>),
    Root(Option<Vec<Item>>, Vec<Item>),
    /// A mark over (or through) each letter, or over the last.
    Mark(char, bool, Vec<Item>),
    Boxed(Vec<Item>),
    /// `cases` and matrices: open, close, what parts the cells, the rows.
    Table(&'static str, &'static str, &'static str, Vec<Vec<Vec<Item>>>),
    Gap(&'static str),
    /// A space in the source: kept between two letters or numbers.
    Space,
    /// A new line of a display formula.
    Line,
}

#[derive(Clone, Debug)]
struct Item {
    node: Node,
    sub: Option<Vec<Item>>,
    sup: Option<Vec<Item>>,
}

/// A formula (without its delimiters) as readable lines, or `None` if it has something unknown.
pub fn read(tex: &str) -> Option<Vec<String>> {
    if tex.len() > 20_000 {
        return None;
    }
    let mut p = Reader { toks: lex(tex), i: 0, depth: 0 };
    let items = p.list(&mut |_| false)?;
    if p.i < p.toks.len() {
        return None;
    }
    let lines: Vec<String> = items.split(|i| matches!(i.node, Node::Line)).map(|l| show(l, false).trim_matches(' ').to_string()).filter(|l| !l.trim().is_empty()).collect();
    (!lines.is_empty()).then_some(lines)
}

/// The lines that are finished of a display formula that isn't.
fn so_far(tex: &str) -> Option<Vec<String>> {
    let t = tex.trim_start();
    let end = match t.strip_prefix("\\begin{").and_then(|r| r.split_once('}')) {
        Some((name, _)) if LINES.contains(&name.trim_end_matches('*')) => format!("\\end{{{name}}}"),
        Some(_) => return None,
        None => String::new(),
    };
    // (from the last line end back, to one that isn't inside `cases` or a matrix)
    let mut cut = t.len();
    for _ in 0..12 {
        let n = t[..cut].rfind("\\\\")?;
        if let Some(l) = read(&format!("{}{end}", &t[..n])) {
            return Some(l);
        }
        cut = n;
    }
    None
}

fn lex(s: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        out.push(match x {
            '\\' => match c.next() {
                Some('\\') => {
                    c.next_if_eq(&'*');
                    // \\[2pt]
                    let mut ahead = c.clone();
                    if ahead.next() == Some('[') {
                        let inner: String = ahead.by_ref().take_while(|c| *c != ']').collect();
                        if inner.len() < 9 && inner.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') && inner.ends_with(|c: char| c.is_ascii_alphabetic()) {
                            c = ahead;
                        }
                    }
                    Tok::Row
                }
                Some(a) if a.is_ascii_alphabetic() => {
                    let mut name = a.to_string();
                    while let Some(n) = c.next_if(|n| n.is_ascii_alphabetic()) {
                        name.push(n);
                    }
                    c.next_if_eq(&'*');
                    while c.next_if(|n| n.is_whitespace()).is_some() {}
                    // a text's own spaces count
                    if TEXTS.contains(&name.as_str()) && c.peek() == Some(&'{') {
                        c.next();
                        let (mut depth, mut t) = (1, String::new());
                        for n in c.by_ref() {
                            depth += (n == '{') as i32 - (n == '}') as i32;
                            if depth == 0 {
                                break;
                            }
                            t.push(n);
                        }
                        out.push(Tok::Cmd(name));
                        out.extend([Tok::Open].into_iter().chain(t.chars().map(Tok::Char)).chain((depth == 0).then_some(Tok::Close)));
                        continue;
                    }
                    Tok::Cmd(name)
                }
                Some(o) if o.is_whitespace() => Tok::Cmd(" ".into()),
                Some(o) => Tok::Cmd(o.to_string()),
                None => Tok::Cmd(String::new()),
            },
            '{' => Tok::Open,
            '}' => Tok::Close,
            '^' => Tok::Sup,
            '_' => Tok::Sub,
            '&' => Tok::Amp,
            '~' => Tok::Cmd(" ".into()),
            _ if x.is_whitespace() => {
                while c.next_if(|n| n.is_whitespace()).is_some() {}
                Tok::Space
            }
            _ => Tok::Char(x),
        });
    }
    out
}

/// Commands whose braces hold words, not maths.
const TEXTS: [&str; 7] = ["text", "textbf", "textit", "textrm", "texttt", "mbox", "operatorname"];
const FUNCTIONS: [&str; 32] = [
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "log", "ln", "lg", "exp", "lim", "max", "min", "sup", "inf", "det", "dim", "ker", "gcd", "arg", "deg", "hom", "liminf", "limsup", "Pr", "argmax",
];

struct Reader {
    toks: Vec<Tok>,
    i: usize,
    depth: usize,
}

impl Reader {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i)
    }

    fn skip_space(&mut self) {
        while self.peek() == Some(&Tok::Space) {
            self.i += 1;
        }
    }

    /// Items up to a token `stop` takes (left there), or the end.
    fn list(&mut self, stop: &mut dyn FnMut(&Tok) -> bool) -> Option<Vec<Item>> {
        self.depth += 1;
        if self.depth > 40 {
            return None;
        }
        let mut out: Vec<Item> = Vec::new();
        while let Some(t) = self.peek().cloned() {
            if stop(&t) || t == Tok::Close {
                break;
            }
            self.i += 1;
            match t {
                Tok::Sup | Tok::Sub => {
                    let arg = self.arg()?;
                    while matches!(out.last(), Some(Item { node: Node::Space, .. })) {
                        out.pop();
                    }
                    if out.last().is_none_or(|i| matches!(i.node, Node::Gap(_) | Node::Line)) {
                        out.push(item(Node::Ord(String::new())));
                    }
                    let last = out.last_mut()?;
                    let slot = if t == Tok::Sup { &mut last.sup } else { &mut last.sub };
                    match slot {
                        // (f'^2: the prime is an exponent too)
                        Some(s) => s.extend(arg),
                        None => *slot = Some(arg),
                    }
                }
                Tok::Char('\'') => {
                    let prime = item(Node::Ord("′".into()));
                    match out.last_mut() {
                        Some(l) => l.sup.get_or_insert_default().push(prime),
                        None => return None,
                    }
                }
                Tok::Amp => {
                    if self.peek() == Some(&Tok::Amp) {
                        self.i += 1;
                        out.push(item(Node::Gap("\u{2003}")));
                    }
                }
                Tok::Row => out.push(item(Node::Line)),
                Tok::Space => out.push(item(Node::Space)),
                Tok::Open => {
                    let g = self.braced()?;
                    out.push(item(Node::Group(g)));
                }
                Tok::Char(c) => out.push(item(char_node(c)?)),
                Tok::Cmd(name) => self.command(&name, &mut out)?,
                Tok::Close => return None,
            }
        }
        self.depth -= 1;
        Some(out)
    }

    /// What a `{` just read holds, with its `}`: one line.
    fn braced(&mut self) -> Option<Vec<Item>> {
        let g = self.list(&mut |_| false)?;
        (self.peek() == Some(&Tok::Close)).then(|| self.i += 1)?;
        (!g.iter().any(|i| matches!(i.node, Node::Line))).then_some(g)
    }

    /// A command's argument, or a script: `{…}`, or the one thing that follows.
    fn arg(&mut self) -> Option<Vec<Item>> {
        self.skip_space();
        let t = self.peek()?.clone();
        self.i += 1;
        self.depth += 1;
        if self.depth > 40 {
            return None;
        }
        let made = match t {
            Tok::Open => self.braced(),
            Tok::Char(c) => Some(vec![item(char_node(c)?)]),
            Tok::Cmd(name) => {
                let mut v = Vec::new();
                self.command(&name, &mut v)?;
                Some(v)
            }
            _ => None,
        };
        self.depth -= 1;
        made
    }

    /// `[…]` after a command.
    fn option(&mut self) -> Option<Option<Vec<Item>>> {
        if self.peek() != Some(&Tok::Char('[')) {
            return Some(None);
        }
        self.i += 1;
        let v = self.list(&mut |t| *t == Tok::Char(']'))?;
        self.i += 1;
        (self.i <= self.toks.len()).then_some(Some(v))
    }

    /// The words in `{…}`.
    fn word(&mut self) -> Option<String> {
        self.skip_space();
        if self.peek() != Some(&Tok::Open) {
            return None;
        }
        self.i += 1;
        let mut s = String::new();
        loop {
            match self.peek()? {
                Tok::Close => break,
                Tok::Char(c) => s.push(*c),
                Tok::Space => s.push(' '),
                _ => return None,
            }
            self.i += 1;
        }
        self.i += 1;
        Some(s)
    }

    /// The bracket after `\left`, `\right` or `\big`.
    fn bracket(&mut self) -> Option<&'static str> {
        self.skip_space();
        let t = self.peek()?.clone();
        self.i += 1;
        Some(match t {
            Tok::Char('.') => "",
            Tok::Char('(') => "(",
            Tok::Char(')') => ")",
            Tok::Char('[') => "[",
            Tok::Char(']') => "]",
            Tok::Char('|') => "|",
            Tok::Char('/') => "/",
            Tok::Char('<') => "⟨",
            Tok::Char('>') => "⟩",
            Tok::Cmd(c) => match c.as_str() {
                "{" | "lbrace" => "{",
                "}" | "rbrace" => "}",
                "|" | "Vert" | "lVert" | "rVert" => "‖",
                "vert" | "lvert" | "rvert" => "|",
                "langle" => "⟨",
                "rangle" => "⟩",
                "lfloor" => "⌊",
                "rfloor" => "⌋",
                "lceil" => "⌈",
                "rceil" => "⌉",
                _ => return None,
            },
            _ => return None,
        })
    }

    fn command(&mut self, name: &str, out: &mut Vec<Item>) -> Option<()> {
        let node = match name {
            "frac" | "dfrac" | "tfrac" | "cfrac" => Node::Frac(self.arg()?, self.arg()?),
            "binom" | "dbinom" | "tbinom" => {
                let (n, k) = (self.arg()?, self.arg()?);
                Node::Text(format!("({} choose {})", show(&n, false), show(&k, false)))
            }
            "sqrt" => Node::Root(self.option()?, self.arg()?),
            "text" | "textbf" | "textit" | "textrm" | "texttt" | "mbox" => {
                let w = self.word()?;
                if w.contains(['$', '\\']) {
                    return None;
                }
                Node::Text(w)
            }
            "operatorname" => Node::Fun(self.word()?),
            "mathrm" | "mathbf" | "mathit" | "mathsf" | "mathtt" | "boldsymbol" | "bm" | "mathcal" | "mathfrak" | "mathscr" | "mathnormal" => {
                let a = self.arg()?;
                // letters set upright are a word (a unit, a name)
                let word: Option<String> = a.iter().map(|i| match &i.node {
                    Node::Ord(s) if i.sub.is_none() && i.sup.is_none() => Some(s.as_str()),
                    Node::Space => Some(" "),
                    _ => None,
                }).collect();
                match word {
                    Some(w) if name == "mathrm" && w.chars().count() > 1 => Node::Text(w),
                    _ => Node::Group(a),
                }
            }
            "mathbb" => {
                let w = self.arg()?;
                let s: Option<String> = w.iter().map(|i| match &i.node {
                    Node::Ord(s) => Some(match s.as_str() {
                        "R" => "ℝ",
                        "N" => "ℕ",
                        "Z" => "ℤ",
                        "Q" => "ℚ",
                        "C" => "ℂ",
                        "P" => "ℙ",
                        o => o,
                    }.to_string()),
                    _ => None,
                }).collect();
                Node::Ord(s?)
            }
            "boxed" | "fbox" => Node::Boxed(self.arg()?),
            "hat" | "widehat" => Node::Mark('\u{302}', false, self.arg()?),
            "bar" => Node::Mark('\u{304}', false, self.arg()?),
            "overline" => Node::Mark('\u{305}', true, self.arg()?),
            "underline" => Node::Mark('\u{332}', true, self.arg()?),
            "vec" | "overrightarrow" => Node::Mark('\u{20d7}', false, self.arg()?),
            "dot" => Node::Mark('\u{307}', false, self.arg()?),
            "ddot" => Node::Mark('\u{308}', false, self.arg()?),
            "tilde" | "widetilde" => Node::Mark('\u{303}', false, self.arg()?),
            "underbrace" | "overbrace" => Node::Group(self.arg()?),
            "left" | "bigl" | "Bigl" | "biggl" | "Biggl" => Node::Open(self.bracket()?.into()),
            "right" | "bigr" | "Bigr" | "biggr" | "Biggr" => Node::Close(self.bracket()?.into()),
            "middle" => Node::Rel(self.bracket()?.into()),
            "big" | "Big" | "bigg" | "Bigg" => {
                let b = self.bracket()?;
                if matches!(b, "(" | "[" | "{" | "⟨" | "⌊" | "⌈") { Node::Open(b.into()) } else if b == "/" || b == "|" { Node::Loose(b.chars().next()?) } else { Node::Close(b.into()) }
            }
            "begin" => return self.environment(out),
            "pmod" => {
                let a = self.arg()?;
                Node::Text(format!(" (mod {})", show(&a, false)))
            }
            "tag" => Node::Text(format!("\u{2003}({})", self.word()?)),
            "label" => {
                self.word()?;
                return Some(());
            }
            "xrightarrow" => {
                self.option()?;
                let a = self.arg()?;
                Node::Rel(format!("–{}→", show(&a, false)))
            }
            "not" => {
                let a = self.arg()?;
                match &a[..] {
                    [Item { node: Node::Rel(r), .. }] => Node::Rel(match r.as_str() {
                        "=" => "≠".into(),
                        "∈" => "∉".into(),
                        "≡" => "≢".into(),
                        "⊂" => "⊄".into(),
                        o => format!("{o}\u{338}"),
                    }),
                    _ => return None,
                }
            }
            "displaystyle" | "textstyle" | "scriptstyle" | "limits" | "nolimits" | "nonumber" | "notag" | "!" | "allowbreak" | "hline" => return Some(()),
            _ if FUNCTIONS.contains(&name) => Node::Fun(match name {
                "liminf" => "lim inf",
                "limsup" => "lim sup",
                "argmax" => "arg max",
                n => n,
            }.into()),
            _ => symbol(name)?,
        };
        out.push(item(node));
        Some(())
    }

    fn environment(&mut self, out: &mut Vec<Item>) -> Option<()> {
        let full = self.word()?;
        let name = full.trim_end_matches('*');
        let lines = LINES.contains(&name);
        if name == "array" || name == "alignat" {
            self.word()?;
        }
        let (open, close, by) = match name {
            _ if lines => ("", "", ""),
            "cases" => ("{ ", "", ", "),
            "pmatrix" => ("(", ")", " "),
            "bmatrix" => ("[", "]", " "),
            "Bmatrix" => ("{", "}", " "),
            "vmatrix" => ("|", "|", " "),
            "Vmatrix" => ("‖", "‖", " "),
            "matrix" | "smallmatrix" | "array" => ("", "", " "),
            _ => return None,
        };
        let is_end = |t: &Tok| matches!(t, Tok::Cmd(c) if c == "end");
        if lines {
            let inner = self.list(&mut |t| is_end(t))?;
            self.i += 1;
            (self.word()? == full).then_some(())?;
            // a line of its own for what came before and comes after
            if out.iter().any(|i| !matches!(i.node, Node::Space)) {
                out.push(item(Node::Line));
            }
            out.extend(inner);
            return Some(());
        }
        let mut rows = vec![vec![]];
        loop {
            let cell = self.list(&mut |t| is_end(t) || matches!(t, Tok::Amp | Tok::Row))?;
            rows.last_mut()?.push(cell);
            self.i += 1;
            match self.toks.get(self.i - 1)? {
                Tok::Amp => {}
                Tok::Row => rows.push(vec![]),
                Tok::Cmd(_) => break,
                _ => return None,
            }
        }
        (self.word()? == full).then_some(())?;
        rows.retain(|r| r.iter().any(|c| !show(c, false).trim().is_empty()));
        out.push(item(Node::Table(open, close, by, rows)));
        Some(())
    }
}

fn item(node: Node) -> Item {
    Item { node, sub: None, sup: None }
}

fn char_node(c: char) -> Option<Node> {
    Some(match c {
        '+' => Node::Bin("+"),
        '-' | '−' => Node::Bin("−"),
        '*' => Node::Bin("*"),
        '=' | '<' | '>' | '≤' | '≥' | '≠' | '≈' | '→' => Node::Rel(c.into()),
        '×' => Node::Bin("×"),
        '÷' => Node::Bin("÷"),
        '·' => Node::Bin("·"),
        '±' => Node::Bin("±"),
        '(' | '[' => Node::Open(c.into()),
        ')' | ']' => Node::Close(c.into()),
        '/' | ':' | ',' | ';' | '|' | '!' | '?' => Node::Loose(c),
        '#' | '$' | '\\' => return None,
        MARK..=BOX_END => return None,
        _ => Node::Ord(c.into()),
    })
}

fn symbol(name: &str) -> Option<Node> {
    let ord = |s: &str| Some(Node::Ord(s.into()));
    let rel = |s: &str| Some(Node::Rel(s.into()));
    match name {
        "alpha" => ord("α"),
        "beta" => ord("β"),
        "gamma" => ord("γ"),
        "delta" => ord("δ"),
        "epsilon" => ord("ϵ"),
        "varepsilon" => ord("ε"),
        "zeta" => ord("ζ"),
        "eta" => ord("η"),
        "theta" => ord("θ"),
        "vartheta" => ord("ϑ"),
        "iota" => ord("ι"),
        "kappa" => ord("κ"),
        "lambda" => ord("λ"),
        "mu" => ord("μ"),
        "nu" => ord("ν"),
        "xi" => ord("ξ"),
        "pi" => ord("π"),
        "rho" | "varrho" => ord("ρ"),
        "sigma" => ord("σ"),
        "varsigma" => ord("ς"),
        "tau" => ord("τ"),
        "upsilon" => ord("υ"),
        "phi" => ord("ϕ"),
        "varphi" => ord("φ"),
        "chi" => ord("χ"),
        "psi" => ord("ψ"),
        "omega" => ord("ω"),
        "Gamma" => ord("Γ"),
        "Delta" => ord("Δ"),
        "Theta" => ord("Θ"),
        "Lambda" => ord("Λ"),
        "Xi" => ord("Ξ"),
        "Pi" => ord("Π"),
        "Sigma" => ord("Σ"),
        "Upsilon" => ord("Υ"),
        "Phi" => ord("Φ"),
        "Psi" => ord("Ψ"),
        "Omega" => ord("Ω"),
        "infty" => ord("∞"),
        "partial" => ord("∂"),
        "nabla" => ord("∇"),
        "hbar" => ord("ħ"),
        "ell" => ord("ℓ"),
        "Re" => ord("ℜ"),
        "Im" => ord("ℑ"),
        "aleph" => ord("ℵ"),
        "emptyset" | "varnothing" => ord("∅"),
        "forall" => ord("∀"),
        "exists" => ord("∃"),
        "nexists" => ord("∄"),
        "neg" | "lnot" => ord("¬"),
        "angle" => ord("∠"),
        "triangle" => ord("△"),
        "square" | "Box" => ord("□"),
        "blacksquare" | "qed" => ord("∎"),
        "degree" | "circ" => ord("°"),
        "prime" => ord("′"),
        "dagger" => ord("†"),
        "top" => ord("⊤"),
        "bot" => ord("⊥"),
        "checkmark" => ord("✓"),
        "ldots" | "dots" | "dotsc" => ord("…"),
        "cdots" | "dotsb" => ord("⋯"),
        "vdots" => ord("⋮"),
        "ddots" => ord("⋱"),
        "therefore" => rel("∴"),
        "because" => rel("∵"),
        "%" | "$" | "#" | "_" | "&" => ord(name),
        "{" | "lbrace" => Some(Node::Open("{".into())),
        "}" | "rbrace" => Some(Node::Close("}".into())),
        "langle" => Some(Node::Open("⟨".into())),
        "rangle" => Some(Node::Close("⟩".into())),
        "lfloor" => Some(Node::Open("⌊".into())),
        "rfloor" => Some(Node::Close("⌋".into())),
        "lceil" => Some(Node::Open("⌈".into())),
        "rceil" => Some(Node::Close("⌉".into())),
        "lvert" => Some(Node::Open("|".into())),
        "rvert" => Some(Node::Close("|".into())),
        "lVert" => Some(Node::Open("‖".into())),
        "rVert" => Some(Node::Close("‖".into())),
        "vert" => Some(Node::Loose('|')),
        "|" | "Vert" => Some(Node::Loose('‖')),
        "backslash" => ord("\\"),
        "times" => Some(Node::Bin("×")),
        "div" => Some(Node::Bin("÷")),
        "cdot" => Some(Node::Bin("·")),
        "ast" => Some(Node::Bin("∗")),
        "star" => Some(Node::Bin("⋆")),
        "pm" => Some(Node::Bin("±")),
        "mp" => Some(Node::Bin("∓")),
        "oplus" => Some(Node::Bin("⊕")),
        "otimes" => Some(Node::Bin("⊗")),
        "cup" => Some(Node::Bin("∪")),
        "cap" => Some(Node::Bin("∩")),
        "setminus" => Some(Node::Bin("∖")),
        "land" | "wedge" => Some(Node::Bin("∧")),
        "lor" | "vee" => Some(Node::Bin("∨")),
        "bmod" | "mod" => Some(Node::Bin("mod")),
        "leq" | "le" | "leqslant" => rel("≤"),
        "geq" | "ge" | "geqslant" => rel("≥"),
        "lt" => rel("<"),
        "gt" => rel(">"),
        "neq" | "ne" => rel("≠"),
        "approx" => rel("≈"),
        "equiv" => rel("≡"),
        "sim" => rel("∼"),
        "simeq" => rel("≃"),
        "cong" => rel("≅"),
        "propto" => rel("∝"),
        "ll" => rel("≪"),
        "gg" => rel("≫"),
        "coloneqq" => rel("≔"),
        "in" => rel("∈"),
        "notin" => rel("∉"),
        "ni" => rel("∋"),
        "subset" => rel("⊂"),
        "subseteq" => rel("⊆"),
        "supset" => rel("⊃"),
        "supseteq" => rel("⊇"),
        "mid" => rel("|"),
        "parallel" => rel("∥"),
        "perp" => rel("⊥"),
        "to" | "rightarrow" | "longrightarrow" => rel("→"),
        "gets" | "leftarrow" => rel("←"),
        "leftrightarrow" => rel("↔"),
        "Rightarrow" | "implies" | "Longrightarrow" => rel("⇒"),
        "Leftarrow" | "impliedby" => rel("⇐"),
        "Leftrightarrow" | "iff" | "Longleftrightarrow" => rel("⇔"),
        "mapsto" => rel("↦"),
        "uparrow" => rel("↑"),
        "downarrow" => rel("↓"),
        "vdash" => rel("⊢"),
        "models" => rel("⊨"),
        "sum" => Some(Node::Big("∑")),
        "prod" => Some(Node::Big("∏")),
        "int" => Some(Node::Big("∫")),
        "iint" => Some(Node::Big("∬")),
        "iiint" => Some(Node::Big("∭")),
        "oint" => Some(Node::Big("∮")),
        "bigcup" => Some(Node::Big("⋃")),
        "bigcap" => Some(Node::Big("⋂")),
        "quad" => Some(Node::Gap("\u{2003}")),
        "qquad" => Some(Node::Gap("\u{2003}\u{2003}")),
        "," | ":" | ";" | " " | "enspace" | "thinspace" => Some(Node::Gap(" ")),
        _ => None,
    }
}

// ------------------------------------------------------------------------------ writing it

#[derive(Clone, Copy, PartialEq, Debug)]
enum Class {
    Start,
    Ord,
    Op,
    Open,
    Loose,
    /// A space of the writer's own.
    Gap,
}

/// Items as text. `tight`: in a power or an index, with no spaces round signs.
fn show(items: &[Item], tight: bool) -> String {
    let mut out = String::new();
    let mut prev = Class::Start;
    // a space of the source stands between here and the next
    let mut spaced = false;
    let gap = |out: &mut String| {
        if !out.is_empty() && !out.ends_with([' ', '\u{2003}']) {
            out.push(' ');
        }
    };
    let solid = |i: &&Item| !matches!(&i.node, Node::Space) && !matches!(&i.node, Node::Gap(g) if *g == " ");
    for (n, it) in items.iter().enumerate() {
        let before = items[..n].iter().rev().find(solid);
        let after = items[n + 1..].iter().find(solid);
        // something beside it that would read as a part of it: 1/2x
        let touches = |i: Option<&Item>, left: bool| {
            i.is_some_and(|i| match &i.node {
                Node::Ord(s) => !matches!(s.as_str(), "%" | "…" | "⋯" | "") || !left && s == "%",
                Node::Group(_) | Node::Frac(..) | Node::Root(..) | Node::Mark(..) | Node::Boxed(_) | Node::Table(..) => true,
                Node::Text(t) => if left { !t.ends_with(char::is_whitespace) } else { !t.starts_with(char::is_whitespace) },
                Node::Loose(c) => *c == '/' || !left && *c == '!',
                Node::Bin(b) => *b == "÷",
                Node::Open(b) => !left && !b.is_empty(),
                Node::Close(b) => left && !b.is_empty(),
                // (a limit's own words stand apart from what it's of)
                Node::Fun(f) => !(left && i.sub.is_some() && matches!(f.as_str(), "lim" | "max" | "min" | "sup" | "inf")),
                Node::Big(_) => !left,
                _ => false,
            })
        };
        let scripts = it.sub.is_some() || it.sup.is_some();
        let (mut text, class) = match &it.node {
            Node::Space => {
                spaced = true;
                continue;
            }
            Node::Line => continue,
            Node::Gap(g) => {
                if *g != " " || !tight {
                    if *g == " " { gap(&mut out) } else { out.push_str(g) }
                }
                spaced = false;
                prev = if prev == Class::Start { prev } else { Class::Gap };
                continue;
            }
            Node::Ord(s) => (s.clone(), Class::Ord),
            Node::Text(s) => (s.clone(), Class::Ord),
            Node::Loose(c) => (c.to_string(), Class::Loose),
            Node::Open(b) => (b.clone(), Class::Open),
            Node::Close(b) => (b.clone(), Class::Ord),
            Node::Rel(r) => (r.clone(), Class::Op),
            Node::Bin(b) => (b.to_string(), Class::Op),
            Node::Fun(f) => (f.clone(), Class::Ord),
            Node::Big(b) => (b.to_string(), Class::Ord),
            Node::Group(g) => {
                let s = show(g, tight);
                (if scripts && !product(&s) { wrap(&s) } else { s }, Class::Ord)
            }
            Node::Boxed(g) => (format!("{BOX}{}{BOX_END}", show(g, false)), Class::Ord),
            Node::Mark(m, each, g) => (marked(&show(g, tight), *m, *each), Class::Ord),
            Node::Root(k, x) => {
                let s = show(x, tight);
                let s = if single(&s) && !touches(after, false) { s } else { wrap(&s) };
                let sign = match k.as_ref().map(|k| show(k, true)) {
                    None => "√".to_string(),
                    Some(k) => match k.as_str() {
                        "2" => "√".into(),
                        "3" => "∛".into(),
                        "4" => "∜".into(),
                        k => format!("{}√", raised(k).unwrap_or_else(|| format!("({k})"))),
                    },
                };
                let s = format!("{sign}{s}");
                (if scripts { wrap(&s) } else { s }, Class::Ord)
            }
            Node::Frac(a, b) => {
                let (up, down) = (show(a, tight), show(b, tight));
                // two and a half: a number, then a fraction of numbers
                let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
                let whole = matches!(before, Some(Item { node: Node::Ord(s), sub: None, sup: None }) if digits(s)) && digits(&up) && digits(&down);
                let up = if product(&up) { up } else { wrap(&up) };
                let named = matches!(&b[..], [Item { node: Node::Text(t), sub: None, sup: None }] if !t.contains(' '));
                let down = if named || single(&down) { down } else { wrap(&down) };
                let s = format!("{up}/{down}");
                if whole && !scripts {
                    match ["1/2 ½", "1/3 ⅓", "2/3 ⅔", "1/4 ¼", "3/4 ¾", "1/5 ⅕", "1/8 ⅛"].iter().find_map(|v| v.strip_prefix(s.as_str())) {
                        Some(v) => (v.trim().to_string(), Class::Ord),
                        None => {
                            gap(&mut out);
                            (s, Class::Ord)
                        }
                    }
                } else if scripts || touches(before, true) || touches(after, false) {
                    (wrap(&s), Class::Ord)
                } else {
                    (s, Class::Ord)
                }
            }
            Node::Table(open, close, by, rows) => {
                let rows: Vec<String> = rows.iter().map(|r| r.iter().map(|c| show(c, false).trim().to_string()).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(by)).collect();
                (format!("{open}{}{close}", rows.iter().map(|r| r.trim_end_matches([',', ';'])).collect::<Vec<_>>().join("; ")), Class::Ord)
            }
        };
        if let Some(s) = &it.sub {
            text.push_str(&script(&show(s, true), lowered, '_'));
        }
        if let Some(s) = &it.sup {
            text.push_str(&script(&show(s, true), raised, '^'));
        }
        let word = matches!(it.node, Node::Fun(_) | Node::Big(_));
        match (&it.node, class) {
            // a sign before a number, not between two: −1
            (Node::Bin(_), _) if matches!(prev, Class::Start | Class::Op | Class::Open) || prev == Class::Loose && !matches!(before, Some(Item { node: Node::Loose('!' | '|' | '‖'), .. })) => {
                if spaced && prev == Class::Loose {
                    gap(&mut out);
                }
                out.push_str(&text);
                spaced = false;
                prev = Class::Open;
                continue;
            }
            (_, Class::Op) if !tight || text == "mod" => {
                gap(&mut out);
                out.push_str(&text);
                out.push(' ');
                spaced = false;
                prev = Class::Op;
                continue;
            }
            _ => {}
        }
        if text.is_empty() {
            continue;
        }
        // (∂²u, d²y)
        if spaced && matches!(before, Some(Item { node: Node::Ord(s), sup: Some(_), .. }) if matches!(s.as_str(), "∂" | "d" | "∇")) {
            spaced = false;
        }
        if text.starts_with(' ') && (spaced || out.ends_with(' ')) {
            text.remove(0);
            gap(&mut out);
        }
        let words_before = matches!(before, Some(Item { node: Node::Fun(_), .. }));
        if word && prev == Class::Ord || words_before && !matches!(it.node, Node::Open(_)) || (matches!(before, Some(Item { node: Node::Big(_), .. }))) || spaced && matches!(prev, Class::Ord | Class::Loose) && !(tight && class != Class::Ord) {
            gap(&mut out);
        }
        out.push_str(&text);
        spaced = false;
        prev = class;
    }
    out
}

fn wrap(s: &str) -> String {
    if wrapped(s) { s.to_string() } else { format!("({s})") }
}

/// One pair of brackets holds it all.
fn wrapped(s: &str) -> bool {
    let mut depth = 0;
    let last = s.chars().count().saturating_sub(1);
    s.starts_with('(')
        && s.ends_with(')')
        && s.chars().enumerate().all(|(i, c)| {
            depth += (c == '(') as i32 - (c == ')') as i32;
            depth > 0 || i == last
        })
}

/// A small mark that belongs to the letter before it.
fn small(c: char) -> bool {
    SUP.contains(c) || SUB.contains(c) || matches!(c, '\u{300}'..='\u{36f}' | '\u{20d0}'..='\u{20ff}' | '′' | '†')
}

/// Factors side by side, with no sign between them: a fraction's upper part needs no brackets.
fn product(s: &str) -> bool {
    let mut depth = 0;
    !s.is_empty()
        && s.chars().all(|c| {
            depth += (c == '(') as i32 - (c == ')') as i32;
            depth > 0 || matches!(c, ')' | '.' | ',' | '∞' | '√' | '°' | '%' | '∂' | '∇' | '_') || c.is_alphanumeric() || small(c)
        })
}

/// One number, or one letter with its marks: nothing to put brackets round.
fn single(s: &str) -> bool {
    if wrapped(s) || !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
        return true;
    }
    let mut c = s.chars();
    let Some(first) = c.next() else { return false };
    if !(first.is_alphabetic() || matches!(first, '∞' | '∂')) || small(first) {
        return false;
    }
    let rest = c.as_str().trim_start_matches(small);
    // dx, ∂t², g(x)
    let d = matches!(first, 'd' | '∂') && rest.chars().next().is_some_and(char::is_alphabetic) && rest.chars().skip(1).all(small);
    rest.is_empty() || d || wrapped(rest)
}

fn marked(s: &str, mark: char, each: bool) -> String {
    if !each {
        return format!("{s}{mark}");
    }
    s.chars().flat_map(|c| [Some(c), (!small(c) && c != ' ').then_some(mark)]).flatten().collect()
}

const SUP: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻᵀ";
const SUP_OF: &str = "0123456789+−=()abcdefghijklmnoprstuvwxyzT";
const SUB: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ";
const SUB_OF: &str = "0123456789+−=()aehijklmnoprstuvx";

fn mapped(s: &str, from: &str, to: &str) -> Option<String> {
    s.chars().filter(|c| *c != ' ').map(|c| from.chars().position(|f| f == c).and_then(|i| to.chars().nth(i))).collect()
}

fn raised(s: &str) -> Option<String> {
    // degrees and primes are raised as they are
    if !s.is_empty() && s.chars().all(|c| matches!(c, '°' | '′' | '†' | '*')) {
        return Some(s.to_string());
    }
    if s == "⊤" {
        return Some("ᵀ".into());
    }
    let (primes, rest) = s.split_at(s.len() - s.trim_start_matches('′').len());
    mapped(rest, SUP_OF, SUP).map(|r| format!("{primes}{r}"))
}

fn lowered(s: &str) -> Option<String> {
    mapped(s, SUB_OF, SUB)
}

/// A power or an index: in small figures if there are such for all of it, else ^(…), _(…).
fn script(s: &str, small: fn(&str) -> Option<String>, sign: char) -> String {
    match small(s) {
        Some(m) => m,
        None if s.chars().count() == 1 || s.chars().all(|c| c.is_ascii_alphabetic()) || s.chars().all(|c| c.is_ascii_digit()) => format!("{sign}{s}"),
        None => format!("{sign}{}", wrap(s)),
    }
}

#[cfg(test)]
mod tests;
