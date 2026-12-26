//! What a line runs in a POSIX shell: its simple commands, past the shell's own words (`if`, `do`,
//! `{`, `!`, functions), the programs that only run another (`env`, `xargs`, `find -exec`,
//! `bash -c`…) and `$( … )`, each with the folders it may run in and the values its variables may
//! have. Read once, here, for both of the guard's checks ([`See`]).
//!
//! It reads the safe way round: where a line leaves two answers (a `cd` that may fail, a branch
//! that may not run), both count, and what can't be read is said to be so ([`See::unreadable`]).
//! It isn't a shell: what a script file or another language does stays unread.
use super::{is_assignment, resolve};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// The folders a command may run in; `None` is one that can't be told.
pub(super) type Dirs = Vec<Option<PathBuf>>;

/// Stands in a word for what only the shell will know. (`$` makes the path unknown; no variable's
/// name starts so.)
const UNKNOWN: &str = "$…";
const OUTPUT: &str = "$(…)";
const GIVEN: &str = "it runs what another command prints as a shell script";
/// How deep shells inside shells are read.
const DEEPEST: u32 = 6;
/// Past so many folders, or values of a command's variables, they count as unknown.
const MOST: usize = 32;

/// A check on a line. The first `Some` ends the walk and is its answer.
pub(super) trait See {
    /// The words of a command, or a redirection's file.
    fn words(&mut self, words: &[String], dirs: &Dirs) -> Option<String>;
    /// A program that runs. `fed`: more arguments come from `xargs`.
    fn program(&mut self, name: &str, args: &[String], fed: bool, dirs: &Dirs) -> Option<String>;
    /// Something that can't be read runs; `why` reads after "because".
    fn unreadable(&mut self, why: &str) -> Option<String>;
}

pub(super) fn walk(line: &str, dirs: Dirs, see: &mut dyn See) -> Option<String> {
    Walk { see, vars: HashMap::new() }.line(line, &mut { dirs }, 0, false)
}

// ------------------------------------------------------------------------------- the line's parts

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    /// `;`, a new line.
    Seq,
    And,
    Or,
    Pipe,
    /// `&`
    Back,
    /// `;;` and the like, in a `case`.
    Case,
}

#[derive(Debug, Default)]
struct Cmd {
    words: Vec<String>,
    /// Files it's redirected to or from.
    files: Vec<String>,
    /// What runs inside its `$( … )`, backquotes and `<( … )`.
    subs: Vec<String>,
    /// Its here-documents and here-strings.
    stdin: Vec<String>,
    /// `name=( … )`
    arrays: Vec<(String, Vec<String>)>,
}

#[derive(Debug)]
enum Item {
    Cmd(Cmd),
    Op(Op),
    Open,
    Close,
}

/// What the next word is, when it isn't an argument.
enum Next {
    File,
    HereString,
    /// A here-document's end (true: `<<-`, its lines may start with tabs).
    Delim(bool),
}

#[derive(Default)]
struct Parse {
    items: Vec<Item>,
    cmd: Cmd,
    word: String,
    in_word: bool,
    quoted: bool,
    /// The word has a `{` outside quotes.
    brace: bool,
    next: Option<Next>,
    /// The command (its place in `items`) each here-document that starts on the next line is for,
    /// its end, whether tabs may stand before that, and whether `$( … )` in it runs.
    docs: Vec<(usize, String, bool, bool)>,
    /// Inside `[[ … ]]`.
    test: bool,
}

/// Words of the shell's that a command can follow.
const BEFORE: [&str; 11] = ["if", "then", "elif", "else", "while", "until", "do", "!", "{", "time", "coproc"];

impl Parse {
    fn put(&mut self, c: char) {
        self.word.push(c);
        self.in_word = true;
    }

    fn sub(&mut self, text: String) {
        self.cmd.subs.push(text);
        self.word.push_str(OUTPUT);
        self.in_word = true;
    }

    fn end_word(&mut self) {
        if !std::mem::take(&mut self.in_word) {
            return;
        }
        let w = std::mem::take(&mut self.word);
        let (quoted, brace) = (std::mem::take(&mut self.quoted), std::mem::take(&mut self.brace));
        match self.next.take() {
            Some(Next::Delim(tabs)) => self.docs.push((self.items.len(), w, tabs, !quoted)),
            Some(Next::HereString) => self.cmd.stdin.push(w),
            // (not a descriptor: `>&2`, `<&-`)
            Some(Next::File) if w == "-" || w.chars().all(|c| c.is_ascii_digit()) => {}
            Some(Next::File) => self.cmd.files.push(w),
            None => {
                match w.as_str() {
                    "[[" if self.starts() => self.test = true,
                    "]]" => self.test = false,
                    _ => {}
                }
                if brace {
                    braces(&w, &mut self.cmd.words);
                } else {
                    self.cmd.words.push(w);
                }
            }
        }
    }

    /// A command's first word comes next.
    fn starts(&self) -> bool {
        self.cmd.words.iter().all(|w| BEFORE.contains(&w.as_str()))
    }

    fn end_cmd(&mut self) {
        self.end_word();
        let c = &self.cmd;
        let mine = self.docs.iter().any(|d| d.0 == self.items.len());
        if mine || !(c.words.is_empty() && c.files.is_empty() && c.subs.is_empty() && c.stdin.is_empty() && c.arrays.is_empty()) {
            self.items.push(Item::Cmd(std::mem::take(&mut self.cmd)));
        }
        self.test = false;
    }

    fn op(&mut self, op: Op) {
        self.end_cmd();
        self.items.push(Item::Op(op));
    }
}

fn text(c: &[char]) -> String {
    c.iter().collect()
}

fn parse(line: &str) -> Vec<Item> {
    let c: Vec<char> = line.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let mut p = Parse::default();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            // bash's $'…', where a backslash escapes, and $"…", a plain "…"
            '$' if at(i + 1) == '\'' => {
                (p.in_word, p.quoted) = (true, true);
                let end = ansi_end(&c, i + 2);
                p.word.push_str(&ansi_text(&c[(i + 2).min(end)..end]));
                i = end;
            }
            '$' if at(i + 1) == '"' => {}
            '\'' => {
                (p.in_word, p.quoted) = (true, true);
                i += 1;
                while i < c.len() && c[i] != '\'' {
                    p.word.push(c[i]);
                    i += 1;
                }
            }
            '"' => {
                (p.in_word, p.quoted) = (true, true);
                i += 1;
                while i < c.len() && c[i] != '"' {
                    match c[i] {
                        '\\' if i + 1 < c.len() => {
                            i += 1;
                            match c[i] {
                                '\n' => {}
                                // (before any other letter it stands for itself: Windows' paths)
                                x if crate::platform::WINDOWS && !matches!(x, '$' | '`' | '"' | '\\') => {
                                    p.word.push('\\');
                                    p.word.push(x);
                                }
                                x => p.word.push(x),
                            }
                        }
                        '$' | '`' => i = expansion(&c, i, &mut p),
                        x => p.word.push(x),
                    }
                    i += 1;
                }
            }
            '\\' => {
                if i + 1 < c.len() {
                    i += 1;
                    if c[i] != '\n' {
                        p.put(c[i]);
                        p.quoted = true;
                    }
                }
            }
            '$' | '`' => {
                p.in_word = true;
                i = expansion(&c, i, &mut p);
            }
            '#' if !p.in_word => {
                while i + 1 < c.len() && c[i + 1] != '\n' {
                    i += 1;
                }
            }
            ' ' | '\t' => p.end_word(),
            // in [[ … ]] these compare and group
            '\n' | ';' | '&' | '|' | '(' | ')' | '<' | '>' if p.test => p.end_word(),
            '\n' => {
                p.op(Op::Seq);
                // here-documents start on the next line, up to their ends
                for (cmd, delim, tabs, runs) in std::mem::take(&mut p.docs) {
                    let mut doc = String::new();
                    while i < c.len() {
                        let start = i + 1;
                        let end = c.get(start..).and_then(|r| r.iter().position(|&x| x == '\n')).map_or(c.len(), |p| start + p);
                        let l = text(c.get(start..end).unwrap_or_default());
                        i = end;
                        if (if tabs { l.trim_start_matches('\t') } else { &l }) == delim {
                            break;
                        }
                        doc.push_str(&l);
                        doc.push('\n');
                    }
                    if let Some(Item::Cmd(cmd)) = p.items.get_mut(cmd) {
                        if runs {
                            cmd.subs.extend(inner_subs(&doc));
                        }
                        cmd.stdin.push(doc);
                    }
                }
            }
            ';' => {
                let case = matches!(at(i + 1), ';' | '&');
                while matches!(at(i + 1), ';' | '&') {
                    i += 1;
                }
                p.op(if case { Op::Case } else { Op::Seq });
            }
            // `&>`: both outputs
            '&' if at(i + 1) == '>' => p.end_word(),
            '&' if at(i + 1) == '&' => {
                i += 1;
                p.op(Op::And);
            }
            '&' => p.op(Op::Back),
            '|' if at(i + 1) == '|' => {
                i += 1;
                p.op(Op::Or);
            }
            '|' => {
                i += usize::from(at(i + 1) == '&');
                p.op(Op::Pipe);
            }
            // name=( … )
            '(' if p.in_word && p.word.ends_with('=') && is_assignment(&p.word.replace("+=", "=")) => {
                let end = closing(&c, i + 1);
                let name = std::mem::take(&mut p.word).trim_end_matches(['+', '=']).to_string();
                p.in_word = false;
                let mut words = vec![];
                for item in parse(&text(&c[i + 1..end])) {
                    if let Item::Cmd(c) = item {
                        words.extend(c.words);
                        p.cmd.subs.extend(c.subs);
                    }
                }
                p.cmd.arrays.push((name, words));
                i = end;
            }
            // (( … )): numbers
            '(' if at(i + 1) == '(' && !p.in_word && (p.starts() || p.cmd.words == ["for"]) && counts(&c[i + 1..closing(&c, i + 1)]) => {
                let end = closing(&c, i + 1);
                p.cmd.subs.extend(inner_subs(&text(&c[i + 1..end])));
                i = end;
            }
            '(' => {
                let close = (i + 1..c.len()).find(|&j| !c[j].is_whitespace());
                p.end_word();
                if let Some(end) = close.filter(|&j| c[j] == ')' && !p.cmd.words.is_empty()) {
                    // `name()`: its body follows
                    p.cmd.words.clear();
                    i = end;
                } else {
                    p.end_cmd();
                    p.items.push(Item::Open);
                }
            }
            ')' => {
                p.end_cmd();
                p.items.push(Item::Close);
            }
            // <( … ): a file with what it prints
            '<' | '>' if at(i + 1) == '(' => {
                let end = closing(&c, i + 2);
                p.sub(text(&c[i + 2..end]));
                i = end;
            }
            '<' | '>' => {
                // a number before it is the redirected file descriptor
                if p.in_word && p.word.chars().all(|x| x.is_ascii_digit()) {
                    p.word.clear();
                    p.in_word = false;
                } else {
                    p.end_word();
                }
                let mut op = c[i].to_string();
                while matches!(at(i + 1), '<' | '>' | '&' | '|' | '-') && !(matches!(at(i + 1), '<' | '>') && at(i + 2) == '(') {
                    i += 1;
                    op.push(c[i]);
                }
                p.next = Some(match op.as_str() {
                    o if o.starts_with("<<<") => Next::HereString,
                    o if o.starts_with("<<") => Next::Delim(o.ends_with('-')),
                    _ => Next::File,
                });
            }
            x => {
                p.brace |= x == '{';
                p.put(x);
            }
        }
        i += 1;
    }
    p.end_cmd();
    p.items
}

/// At a `$` or a backquote at `i`: takes in what runs there, and gives the index of its last
/// character.
fn expansion(c: &[char], i: usize, p: &mut Parse) -> usize {
    if c[i] == '`' {
        let mut end = i + 1;
        while end < c.len() && c[end] != '`' {
            end += if c[end] == '\\' { 2 } else { 1 };
        }
        let end = end.min(c.len());
        // (inside, a backslash hides a backquote, a `$` and itself)
        let mut inner = String::new();
        let mut it = c[i + 1..end].iter().peekable();
        while let Some(&x) = it.next() {
            match it.peek() {
                Some(&&n) if x == '\\' && matches!(n, '`' | '\\' | '$') => {
                    inner.push(n);
                    it.next();
                }
                _ => inner.push(x),
            }
        }
        p.sub(inner);
        return end;
    }
    match c.get(i + 1) {
        Some('(') => {
            let end = closing(c, i + 2);
            let inner = &c[i + 2..end];
            if counts(inner) {
                p.cmd.subs.extend(inner_subs(&text(inner)));
                p.word.push_str(UNKNOWN);
                p.in_word = true;
            } else {
                p.sub(text(inner));
            }
            end
        }
        // ${ … }, whole: its spaces and quotes are its own
        Some('{') => {
            let (mut end, mut depth) = (i + 2, 1);
            while end < c.len() {
                match c[end] {
                    '\\' => end += 1,
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
                end += 1;
            }
            let end = end.min(c.len().saturating_sub(1));
            let whole = text(&c[i..=end]);
            p.cmd.subs.extend(inner_subs(&whole));
            p.word.push_str(&whole);
            p.in_word = true;
            end
        }
        _ => {
            p.word.push('$');
            i
        }
    }
}

/// `( … )` from its first character to its last: with one more pair around it, a sum.
fn counts(inner: &[char]) -> bool {
    inner.first() == Some(&'(') && closing(inner, 1) + 1 == inner.len()
}

/// What runs inside a text where quotes mean nothing: a here-document, a sum.
fn inner_subs(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let mut p = Parse::default();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '\\' => i += 1,
            '`' => i = expansion(&c, i, &mut p),
            '$' if c.get(i + 1) == Some(&'(') => i = expansion(&c, i, &mut p),
            _ => {}
        }
        i += 1;
    }
    p.cmd.subs
}

/// `a{b,c}d` as the words bash makes of it.
fn braces(w: &str, out: &mut Vec<String>) {
    let c: Vec<char> = w.chars().collect();
    for open in (0..c.len()).filter(|&i| c[i] == '{' && (i == 0 || c[i - 1] != '$')) {
        let (mut depth, mut cuts) = (0, vec![open]);
        for (i, x) in c.iter().enumerate().skip(open) {
            match x {
                '{' => depth += 1,
                ',' if depth == 1 => cuts.push(i),
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        cuts.push(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        if depth == 0 && cuts.len() > 2 && out.len() < 256 {
            let end = cuts[cuts.len() - 1];
            for part in cuts.windows(2) {
                braces(&format!("{}{}{}", text(&c[..open]), text(&c[part[0] + 1..part[1]]), text(&c[end + 1..])), out);
            }
            return;
        }
    }
    out.push(w.into());
}

/// Where the `$'…'` whose text starts at `i` ends (its quote), or the end of the line.
fn ansi_end(c: &[char], mut i: usize) -> usize {
    while i < c.len() && c[i] != '\'' {
        i += if c[i] == '\\' { 2 } else { 1 };
    }
    i.min(c.len())
}

/// What bash makes of the text in `$'…'`.
fn ansi_text(c: &[char]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let x = c[i];
        i += 1;
        if x != '\\' || i == c.len() {
            out.push(x);
            continue;
        }
        // up to `most` digits of a character's number
        let number = |from: usize, most: usize, radix: u32| {
            let digits: String = c[from..].iter().take(most).take_while(|d| d.is_digit(radix)).collect();
            (digits.len(), u32::from_str_radix(&digits, radix).ok().and_then(char::from_u32))
        };
        let e = c[i];
        let (digits, made) = match e {
            'x' => number(i + 1, 2, 16),
            'u' => number(i + 1, 4, 16),
            'U' => number(i + 1, 8, 16),
            '0'..='7' => number(i, 3, 8),
            _ => (0, None),
        };
        if let Some(m) = made {
            out.push(m);
            i += digits + usize::from(!e.is_ascii_digit());
            continue;
        }
        out.push(match e {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'a' | 'b' | 'e' | 'E' | 'f' | 'v' => ' ',
            e => e,
        });
        i += 1;
    }
    out
}

/// Where `$(` opened at `start - 2` closes (its `)`), or the end of the line.
pub(super) fn closing(c: &[char], start: usize) -> usize {
    let mut depth = 1;
    let mut docs: Vec<String> = vec![];
    let mut i = start;
    while i < c.len() {
        match c[i] {
            '\\' => i += 1,
            '$' if c.get(i + 1) == Some(&'\'') => i = ansi_end(c, i + 2),
            '\'' => {
                i += 1;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
            }
            '"' => {
                i += 1;
                while i < c.len() && c[i] != '"' {
                    match c[i] {
                        '\\' => i += 1,
                        // (quotes in there are its own)
                        '$' if c.get(i + 1) == Some(&'(') => i = closing(c, i + 2),
                        _ => {}
                    }
                    i += 1;
                }
            }
            // a here-document: quotes and parentheses in it mean nothing
            '<' if c.get(i + 1) == Some(&'<') && c.get(i + 2) == Some(&'<') => i += 2,
            '<' if c.get(i + 1) == Some(&'<') => {
                let rest = &c[i + 2..];
                let skip = rest.iter().take_while(|x| matches!(x, '-' | ' ' | '\t')).count();
                let word: Vec<char> = rest[skip..].iter().copied().take_while(|x| !x.is_whitespace() && !matches!(x, ')' | ';' | '&' | '|' | '<' | '>')).collect();
                let end: String = word.iter().filter(|x| !matches!(x, '\'' | '"' | '\\')).collect();
                i += 1 + skip + word.len();
                if !end.is_empty() {
                    docs.push(end);
                }
            }
            '\n' => {
                for end in std::mem::take(&mut docs) {
                    while i < c.len() {
                        let next = c[i + 1..].iter().position(|&x| x == '\n').map_or(c.len(), |p| i + 1 + p);
                        let line: String = c[i + 1..next].iter().collect();
                        // (`EOF)`: bash takes the end there too)
                        if let Some(rest) = line.trim_start_matches('\t').strip_prefix(end.as_str()).filter(|r| r.is_empty() || r.starts_with(')')) {
                            i = if rest.is_empty() { next - 1 } else { next - rest.chars().count() - 1 };
                            break;
                        }
                        i = next;
                    }
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
        i += 1;
    }
    c.len()
}


// ---------------------------------------------------------------------------------------- the walk

/// A group, a branch, a loop, a `case` or a subshell, and how it began.
struct Block {
    kind: Kind,
    list: List,
    dirs: Dirs,
}

#[derive(PartialEq)]
enum Kind {
    Paren,
    Brace,
    If,
    /// Where it starts in the line's parts.
    Loop(usize),
    Case,
}

/// The commands up to the next `;`.
#[derive(Clone, Default)]
struct List {
    /// The folders it began in.
    start: Dirs,
    /// After a `&&` or `||`: what follows may not run.
    maybe: bool,
    /// A `cd` in it may not have moved the shell.
    doubt: bool,
}

struct Walk<'a> {
    see: &'a mut dyn See,
    /// What each variable set in the line may hold; `None`: anything.
    vars: HashMap<String, Option<Vec<String>>>,
}

/// Programs that run what their arguments say, somewhere in them, past options not known here.
const RUNNERS: [&str; 39] = [
    "taskset", "chrt", "flock", "parallel", "watch", "script", "busybox", "toybox", "strace", "ltrace", "unshare", "bwrap", "nsenter", "setpriv", "firejail",
    "systemd-inhibit", "dbus-run-session", "dbus-launch", "xvfb-run", "entr", "ssh-agent", "valgrind", "hyperfine", "fakeroot", "faketime", "numactl", "prlimit",
    "poetry", "uv", "direnv", "nix-shell", "gdb", "runuser", "catchsegv", "npx",
    "bunx", "pnpx", "pnpm", "yarn",
];
pub(super) const SHELLS: [&str; 8] = ["bash", "sh", "zsh", "dash", "ksh", "mksh", "ash", "fish"];
/// What the guard looks for among a runner's words.
const WATCHED: [&str; 14] = ["sudo", "doas", "pkexec", "su", "run0", "rm", "git", "find", "env", "xargs", "eval", "systemd-run", "rimraf", "nohup"];

/// How a simple command came to run.
#[derive(Clone, Copy, Default)]
struct From<'a> {
    depth: u32,
    /// `xargs` adds arguments to it.
    fed: bool,
    /// Another command's output is its input.
    piped: bool,
    stdin: &'a [String],
}

/// What [`script`] found a shell to run.
enum Script<'a> {
    /// `-c`: the text, and `$0`, `$1`…
    Text(&'a str, &'a [String]),
    /// Its input.
    Input,
    /// `-c` with nothing after it (from `xargs`), or what another command prints.
    Given,
    /// A file, or nothing.
    Other,
}

impl Walk<'_> {
    fn line(&mut self, line: &str, dirs: &mut Dirs, depth: u32, piped_in: bool) -> Option<String> {
        if depth > DEEPEST {
            return self.see.unreadable("it runs shells inside shells too deep to read");
        }
        let items = parse(line);
        let mut blocks: Vec<Block> = vec![];
        let mut list = List { start: dirs.clone(), ..Default::default() };
        // loops are read twice when they move the shell: the second round starts where the first ended
        let mut again: HashSet<usize> = HashSet::new();
        // how many blocks were open at the pipe whose output is read
        let mut piped: Option<usize> = None;
        let mut before = Op::Seq;
        let mut moved = false;
        let mut i = 0;
        while i < items.len() {
            let at = i;
            i += 1;
            match &items[at] {
                Item::Open => {
                    blocks.push(Block { kind: Kind::Paren, list: list.clone(), dirs: dirs.clone() });
                    list = List { start: dirs.clone(), ..Default::default() };
                    before = Op::Seq;
                }
                Item::Close => {
                    // (a `)` with none open ends a pattern of a `case`)
                    if let Some(n) = blocks.iter().rposition(|b| matches!(b.kind, Kind::Paren | Kind::Case)).filter(|&n| blocks[n].kind == Kind::Paren) {
                        let b = blocks.swap_remove(n);
                        blocks.truncate(n);
                        (*dirs, list) = (b.dirs, b.list);
                    }
                    before = Op::Seq;
                }
                Item::Op(op) => {
                    let leaves = moved
                        && *op == Op::Or
                        && matches!(items.get(i), Some(Item::Cmd(c)) if c.words.first().is_some_and(|w| w == "exit" || w == "return"));
                    match op {
                        Op::And => list.maybe = true,
                        // `cd x || exit`: past it, the shell is there
                        Op::Or if leaves && !list.maybe => {
                            (list.doubt, list.maybe) = (false, true);
                        }
                        Op::Or => {
                            list.maybe = true;
                            if list.doubt {
                                join(dirs, &list.start);
                            }
                        }
                        Op::Pipe => {
                            if moved || list.doubt {
                                join(dirs, &list.start);
                            }
                            piped = Some(blocks.len());
                        }
                        Op::Seq | Op::Back | Op::Case => {
                            if list.doubt || *op == Op::Back {
                                join(dirs, &list.start);
                            }
                            if let Some(b) = blocks.last().filter(|b| *op == Op::Case && b.kind == Kind::Case) {
                                join(dirs, &b.dirs);
                            }
                            list = List { start: dirs.clone(), ..Default::default() };
                        }
                    }
                    if *op != Op::Pipe && piped.is_some_and(|n| blocks.len() <= n) {
                        piped = None;
                    }
                    before = *op;
                    moved = false;
                }
                Item::Cmd(c) => {
                    moved = false;
                    let mut w = &c.words[..];
                    let mut header = false;
                    while let Some(first) = w.first() {
                        let kind = match first.as_str() {
                            "if" => Kind::If,
                            "while" | "until" | "for" | "select" => Kind::Loop(at),
                            "case" => Kind::Case,
                            "{" => Kind::Brace,
                            "then" | "do" | "!" | "coproc" => {
                                w = &w[1..];
                                continue;
                            }
                            "elif" | "else" => {
                                if let Some(b) = blocks.last() {
                                    join(dirs, &b.dirs);
                                }
                                w = &w[1..];
                                continue;
                            }
                            "function" => {
                                w = w.get(2..).unwrap_or_default();
                                continue;
                            }
                            end @ ("fi" | "done" | "esac" | "}") => {
                                w = &w[1..];
                                let fits = |k: &Kind| matches!((end, k), ("fi", Kind::If) | ("done", Kind::Loop(_)) | ("esac", Kind::Case) | ("}", Kind::Brace));
                                if blocks.last().is_some_and(|b| fits(&b.kind)) {
                                    let b = blocks.pop().unwrap();
                                    let new = dirs.iter().any(|d| !b.dirs.contains(d));
                                    if list.doubt {
                                        join(dirs, &list.start);
                                    }
                                    join(dirs, &b.dirs);
                                    list = b.list;
                                    join(&mut list.start, dirs);
                                    if let Kind::Loop(start) = b.kind
                                        && new
                                        && again.insert(start)
                                    {
                                        i = start;
                                        header = true;
                                        break;
                                    }
                                }
                                continue;
                            }
                            _ => break,
                        };
                        let looped = matches!(kind, Kind::Loop(_));
                        blocks.push(Block { kind, list: list.clone(), dirs: dirs.clone() });
                        list = List { start: dirs.clone(), ..Default::default() };
                        w = &w[1..];
                        if looped && matches!(first.as_str(), "for" | "select") {
                            if let Some((name, rest)) = w.split_first() {
                                let values = (rest.first().is_some_and(|x| x == "in")).then(|| rest[1..].to_vec());
                                self.set(name, values);
                            }
                            header = true;
                        }
                        // (what follows `in` is a pattern, or the first of its commands on a new line)
                        header |= first == "case";
                        if header {
                            break;
                        }
                    }
                    if i == at + 1 || !header {
                        for s in &c.subs {
                            if let Some(why) = self.line(s, &mut dirs.clone(), depth + 1, false) {
                                return Some(why);
                            }
                        }
                        for f in &c.files {
                            for f in self.expand(std::slice::from_ref(f)) {
                                if let Some(why) = self.see.words(&f, dirs) {
                                    return Some(why);
                                }
                            }
                        }
                        for (name, words) in &c.arrays {
                            if let Some(why) = self.see.words(words, dirs) {
                                return Some(why);
                            }
                            self.set(name, Some(words.clone()));
                        }
                    }
                    if header {
                        if i == at + 1
                            && let Some(why) = self.see.words(w, dirs)
                        {
                            return Some(why);
                        }
                        continue;
                    }
                    // a `case`'s pattern isn't a command
                    let pattern = blocks.last().is_some_and(|b| b.kind == Kind::Case)
                        && (matches!(items.get(i), Some(Item::Close)) || w.len() == 1 && matches!(items.get(i), Some(Item::Op(Op::Pipe))));
                    if w.is_empty() || pattern || w[0] == "[[" {
                        if let Some(why) = self.see.words(w, dirs) {
                            return Some(why);
                        }
                        continue;
                    }
                    let from = From { depth, fed: false, piped: piped.is_some() || piped_in, stdin: &c.stdin };
                    let was = dirs.clone();
                    let mut to: Dirs = vec![];
                    for words in self.expand(w) {
                        let mut d = was.clone();
                        if let Some(why) = self.simple(&words, &mut d, from) {
                            return Some(why);
                        }
                        join(&mut to, &d);
                    }
                    if to != was {
                        // it moved the shell, for sure when the folder is there and nothing kept it
                        // from running (a pipe's commands run in shells of their own)
                        moved = true;
                        let there = to.iter().all(|d| d.as_ref().is_some_and(|d| d.is_dir()));
                        list.doubt |= !there || list.maybe || before == Op::Pipe;
                        *dirs = to;
                    }
                }
            }
        }
        if list.doubt {
            join(dirs, &list.start);
        }
        None
    }

    /// One simple command, its variables put in.
    fn simple(&mut self, words: &[String], dirs: &mut Dirs, from: From) -> Option<String> {
        if from.depth > DEEPEST {
            return self.see.unreadable("it runs shells inside shells too deep to read");
        }
        if let Some(why) = self.see.words(words, dirs) {
            return Some(why);
        }
        let deeper = From { depth: from.depth + 1, stdin: &[], ..from };
        let mut w = words;
        let mut fed = from.fed;
        let mut token: Option<String> = None;
        let mut there = dirs.clone();
        let (name, args) = loop {
            while let Some(first) = w.first()
                && is_assignment(&first.replacen("+=", "=", 1))
            {
                let (name, value) = first.split_once('=').unwrap_or_default();
                match name.strip_suffix('+') {
                    Some(name) => self.set(name, None),
                    None => self.set(name, Some(vec![value.to_string()])),
                }
                w = &w[1..];
            }
            let (first, rest) = w.split_first()?;
            let name = first.rsplit('/').next().unwrap_or(first);
            // their options that take a separate value
            let takes: &[&str] = match name {
                "env" => &["-u", "--unset", "-C", "--chdir", "-S", "--split-string"],
                "nice" => &["-n", "--adjustment"],
                "ionice" => &["-c", "-n", "-p", "--class", "--classdata"],
                "timeout" => &["-s", "--signal", "-k", "--kill-after"],
                "stdbuf" => &["-i", "-o", "-e", "--input", "--output", "--error"],
                "xargs" => &["-a", "-d", "-E", "-I", "-L", "-n", "-P", "-s", "--arg-file", "--delimiter", "--max-args", "--max-procs", "--max-chars"],
                "exec" => &["-a"],
                "time" => &["-f", "-o", "--format", "--output"],
                "command" | "builtin" | "nohup" | "setsid" | "unbuffer" | "chronic" => &[],
                _ => break (first.as_str(), rest),
            };
            w = rest;
            fed |= name == "xargs";
            while let Some(o) = w.first().filter(|o| o.starts_with('-') && o.len() > 1) {
                w = &w[1..];
                if o == "--" {
                    break;
                }
                // `command -v sudo` only says where it is
                if name == "command" && !o.starts_with("--") && o.contains(['v', 'V']) {
                    return None;
                }
                let mut value = o.split_once('=').map(|(_, v)| v.to_string());
                if takes.contains(&o.as_str()) && !w.is_empty() {
                    value = Some(w[0].clone());
                    w = &w[1..];
                }
                let attached = |s: &str| o.strip_prefix(s).filter(|v| !v.is_empty() && !o.starts_with("--")).map(String::from);
                if name == "env" && (o.starts_with("-S") || o.starts_with("--split")) {
                    let line = format!("{} {}", attached("-S").or(value).unwrap_or_default(), quoted(w));
                    return self.line(&line, &mut dirs.clone(), from.depth + 1, from.piped);
                } else if name == "env" && (o.starts_with("-C") || o.starts_with("--chd")) {
                    let to = attached("-C").or(value).unwrap_or_default();
                    there = there.iter().map(|d| resolve(&to, d.as_deref())).collect();
                } else if name == "xargs" && (o.starts_with("-I") || o.starts_with("-i") || o.starts_with("--replace")) {
                    token = Some(attached("-I").or_else(|| attached("-i")).or(value).unwrap_or("{}".into()));
                }
            }
            // timeout's duration
            if name == "timeout" && !w.is_empty() {
                w = &w[1..];
            }
        };
        if let Some(t) = token.filter(|t| !t.is_empty()) {
            let words: Vec<String> = std::iter::once(name).chain(args.iter().map(String::as_str)).map(|a| a.replace(&t, UNKNOWN)).collect();
            return self.simple(&words, &mut there, From { fed: false, ..deeper });
        }
        // what a path ends in is the program
        let base = name.rsplit('/').next().unwrap_or(name);
        if base.contains(['$', '`', '*', '?']) || base.contains('[') && base != "[" {
            return self.see.unreadable("it runs a program whose name only the shell will know");
        }
        if let Some(why) = self.see.program(base, args, fed, &there) {
            return Some(why);
        }
        match base {
            "cd" | "pushd" | "chdir" => {
                let to = args.iter().find(|a| !a.starts_with('-') || *a == "-");
                let home = std::env::var_os("HOME").map(PathBuf::from);
                let mut new: Dirs = vec![];
                for d in there.iter() {
                    let d = match to {
                        None => home.clone(),
                        Some(t) if t == "-" => None,
                        Some(t) => resolve(t, d.as_deref()),
                    };
                    join(&mut new, &[d.map(|d| super::real(&d))]);
                }
                *dirs = new;
            }
            "popd" => *dirs = vec![None],
            "export" | "declare" | "typeset" | "local" | "readonly" => {
                for (name, value) in args.iter().filter(|a| is_assignment(a)).filter_map(|a| a.split_once('=')) {
                    self.set(name, Some(vec![value.to_string()]));
                }
            }
            "read" | "mapfile" | "readarray" | "getopts" | "printf" | "let" => {
                for a in args.iter().filter(|_| base != "printf" || args[0].starts_with("-v")) {
                    let name: String = a.trim_start_matches("-v").chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                    self.set(&name, None);
                }
            }
            "eval" => return self.line(&args.join(" "), dirs, from.depth + 1, from.piped),
            "trap" => return args.first().filter(|a| !a.starts_with('-')).and_then(|a| self.line(a, &mut dirs.clone(), from.depth + 1, false)),
            // what it stands for, with something after it
            "alias" => {
                return args.iter().filter_map(|a| a.split_once('=')).find_map(|(_, v)| self.line(&format!("{v} {UNKNOWN}"), &mut dirs.clone(), from.depth + 1, false));
            }
            "source" | "." => match args.first().map(String::as_str) {
                Some(f) if f.contains(OUTPUT) => return self.see.unreadable(GIVEN),
                Some(f) if is_input(f) => return self.input(dirs, from),
                _ => {}
            },
            "find" => return self.find(args, &there, deeper),
            "fd" | "fdfind" => {
                let at = args.iter().position(|a| matches!(a.as_str(), "-x" | "-X" | "--exec" | "--exec-batch"))?;
                let folders = args[..at].iter().filter(|a| !a.starts_with('-')).count() > 1 || args[..at].iter().any(|a| a.starts_with("--search-path") || a.starts_with("--base-dir") || a.starts_with("-C"));
                let found = if folders { UNKNOWN } else { "./*" };
                let mut words: Vec<String> = args[at + 1..].iter().map(|a| a.replace("{}", found)).collect();
                words.push(found.into());
                return self.simple(&words, &mut there, deeper);
            }
            // `git submodule foreach '…'`, `git rebase --exec '…'`, `git bisect run …`
            "git" => {
                let i = args.iter().position(|a| matches!(a.as_str(), "foreach" | "run" | "-x" | "--exec") || a.starts_with("--exec="))?;
                let rest = args[i].strip_prefix("--exec=").map(String::from).into_iter().chain(args[i + 1..].iter().cloned()).collect::<Vec<_>>();
                let sub = super::git_subcommand(args)?;
                if matches!((sub, args[i].as_str()), ("submodule", "foreach") | ("bisect", "run")) {
                    let rest: Vec<&str> = rest.iter().map(String::as_str).skip_while(|a| a.starts_with('-')).collect();
                    return self.line(&rest.join(" "), &mut vec![None], from.depth + 1, false);
                }
                return if sub == "rebase" { self.line(rest.first()?, &mut there, from.depth + 1, false) } else { None };
            }
            b if SHELLS.contains(&b) => return self.shell(args, &there, From { fed, ..from }),
            b if RUNNERS.contains(&b) => {
                for (i, a) in args.iter().enumerate() {
                    let name = a.rsplit('/').next().unwrap_or(a);
                    let why = if a.contains(char::is_whitespace) {
                        self.line(a, &mut there.clone(), from.depth + 1, false)
                    } else if WATCHED.contains(&name) || SHELLS.contains(&name) {
                        let words: Vec<String> = args[i..].iter().map(|a| a.replace("{}", UNKNOWN)).collect();
                        self.simple(&words, &mut there.clone(), From { fed: b == "parallel" || b == "entr" || fed, ..deeper })
                    } else {
                        None
                    };
                    if why.is_some() {
                        return why;
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn shell(&mut self, args: &[String], dirs: &Dirs, from: From) -> Option<String> {
        match script(args) {
            Script::Text(text, rest) => {
                // `$1`… in it are what follows
                let had = self.vars.clone();
                for n in 0..10 {
                    let value = rest.get(n).map(|v| vec![v.clone()]);
                    self.vars.insert(n.to_string(), value.filter(|_| !from.fed));
                }
                self.vars.insert("@".into(), (!from.fed && rest.len() > 1).then(|| rest[1..].to_vec()));
                self.vars.insert("*".into(), self.vars["@"].clone());
                let text = text.to_string();
                let why = self.line(&text, &mut dirs.clone(), from.depth + 1, from.piped);
                self.vars = had;
                why
            }
            Script::Input => self.input(&mut dirs.clone(), from),
            Script::Given => self.see.unreadable(GIVEN),
            Script::Other => None,
        }
    }

    /// A shell that reads its commands from its input.
    fn input(&mut self, dirs: &mut Dirs, from: From) -> Option<String> {
        if from.stdin.is_empty() && from.piped {
            return self.see.unreadable(GIVEN);
        }
        from.stdin.iter().find_map(|s| self.line(s, dirs, from.depth + 1, false))
    }

    /// The commands of find's `-exec`, with what it finds as `folder/*`.
    fn find(&mut self, args: &[String], dirs: &Dirs, from: From) -> Option<String> {
        let roots = super::find_roots(args);
        let mut i = 0;
        while i < args.len() {
            let action = args[i].as_str();
            i += 1;
            if !matches!(action, "-exec" | "-execdir" | "-ok" | "-okdir") {
                continue;
            }
            let end = (i..args.len()).find(|&j| args[j] == ";" || args[j] == "+" && args[j - 1] == "{}").unwrap_or(args.len());
            for r in &roots {
                let found = format!("{}/*", r.trim_end_matches('/'));
                let words: Vec<String> = args[i..end].iter().map(|a| a.replace("{}", &found)).collect();
                // (`-execdir` runs in the folder of what it finds: a path up from there could be anywhere)
                let away = action.ends_with("dir") && args[i..end].iter().any(|a| a.contains(".."));
                let mut dirs = if away { vec![None] } else { dirs.clone() };
                if let Some(why) = self.simple(&words, &mut dirs, From { fed: false, piped: false, ..from }) {
                    return Some(why);
                }
            }
            i = end;
        }
        None
    }

    /// A variable's new value, beside those it had: which one counts depends on what ran.
    fn set(&mut self, name: &str, values: Option<Vec<String>>) {
        let home = std::env::var("HOME").unwrap_or_default();
        let plain = |v: String| {
            let v = v.replace("${HOME}", &home);
            let v = if v == "$HOME" || v.starts_with("$HOME/") { v.replacen("$HOME", &home, 1) } else { v };
            // (what's left unknown stays so: a `$` before what is no name)
            v.replace('$', "$…").replace("$……", "$…")
        };
        let values = values.map(|v| v.into_iter().map(plain).collect::<Vec<_>>());
        let known = self.vars.entry(name.to_string()).or_insert_with(|| Some(vec![]));
        match (known.as_mut(), values) {
            (Some(k), Some(v)) => {
                k.extend(v);
                k.dedup();
                if k.len() > MOST {
                    *known = None;
                }
            }
            _ => *known = None,
        }
    }

    /// The command once for each value its variables may have.
    fn expand(&mut self, words: &[String]) -> Vec<Vec<String>> {
        // `${x:=value}` sets one
        for w in words {
            for part in w.split("${").skip(1) {
                let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                if part[name.len()..].starts_with([':', '=']) && part[name.len()..].trim_start_matches(':').starts_with('=') {
                    self.vars.insert(name, None);
                }
            }
        }
        let mut out = vec![words.to_vec()];
        loop {
            let used = out.iter().flatten().find_map(|w| variables(w).into_iter().find(|v| matches!(self.vars.get(&v.2), Some(Some(_)))).map(|v| v.2));
            let Some(name) = used else { return out };
            let mut values = self.vars[&name].clone().unwrap_or_default();
            if values.is_empty() {
                values.push(String::new());
            }
            if out.len() * values.len() > MOST {
                values = vec![UNKNOWN.into()];
            }
            out = out.iter().flat_map(|cmd| values.iter().map(|v| put(cmd, &name, v))).collect();
        }
    }
}

/// `cmd` with `value` for the variable `name`; a word that is only the variable splits at spaces.
fn put(cmd: &[String], name: &str, value: &str) -> Vec<String> {
    let mut out = vec![];
    for w in cmd {
        let uses: Vec<_> = variables(w).into_iter().filter(|v| v.2 == name).collect();
        if uses.is_empty() {
            out.push(w.clone());
        } else if uses.len() == 1 && uses[0].0 == 0 && uses[0].1 == w.len() {
            out.extend(value.split_whitespace().map(String::from));
        } else {
            let (mut text, mut from) = (String::new(), 0);
            for (a, b, _) in uses {
                text.push_str(&w[from..a]);
                text.push_str(value);
                from = b;
            }
            text.push_str(&w[from..]);
            out.push(text);
        }
    }
    out
}

/// The plain variables in a word (`$x`, `${x}`, `${x[…]}`): where each starts and ends, its name.
fn variables(w: &str) -> Vec<(usize, usize, String)> {
    let mut out = vec![];
    for (at, _) in w.match_indices('$') {
        let rest = &w[at + 1..];
        let braced = rest.starts_with('{');
        let r = &rest[usize::from(braced)..];
        let len = match r.chars().next() {
            Some(c) if c == '@' || c == '*' || c.is_ascii_digit() => 1,
            _ => r.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(r.len()),
        };
        if len == 0 {
            continue;
        }
        let end = at + 1 + usize::from(braced) + len;
        let end = if !braced {
            Some(end)
        } else if w[end..].starts_with('}') {
            Some(end + 1)
        } else if w[end..].starts_with('[') {
            w[end..].find("]}").map(|n| end + n + 2)
        } else {
            None
        };
        if let Some(end) = end {
            out.push((at, end, r[..len].to_string()));
        }
    }
    out
}

/// `more` among `dirs`.
fn join(dirs: &mut Dirs, more: &[Option<PathBuf>]) {
    for d in more {
        if !dirs.contains(d) {
            dirs.push(if dirs.len() < MOST { d.clone() } else { None });
        }
        if dirs.len() > MOST {
            return;
        }
    }
}

pub(super) fn quoted(words: &[String]) -> String {
    words.iter().map(|w| format!("'{}'", w.replace('\'', "'\\''"))).collect::<Vec<_>>().join(" ")
}

/// A shell's own input as a file.
fn is_input(f: &str) -> bool {
    matches!(f, "-" | "/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
}

/// What `bash` and the like run.
fn script(args: &[String]) -> Script<'_> {
    let (mut c, mut s, mut i) = (false, false, 0);
    while let Some(a) = args.get(i) {
        if let Some(text) = a.strip_prefix("--command=") {
            return Script::Text(text, &[]);
        }
        match a.as_str() {
            "--command" => c = true,
            "-o" | "+o" | "-O" | "+O" | "--rcfile" | "--init-file" => i += 1,
            "--version" | "--help" => return Script::Other,
            "--" | "-" => {
                i += 1;
                break;
            }
            a if a.starts_with("--") => {}
            a if a.starts_with(['-', '+']) => {
                c |= a.contains('c');
                s |= a.contains('s');
                // `-eo pipefail`
                i += usize::from(a.ends_with('o') && !a.contains('c'));
            }
            _ => break,
        }
        i += 1;
    }
    let rest = args.get(i..).unwrap_or_default();
    match rest.first() {
        Some(text) if c => Script::Text(text, &rest[1..]),
        None if c => Script::Given,
        Some(f) if f.contains(OUTPUT) => Script::Given,
        Some(f) if !s && !is_input(f) => Script::Other,
        _ => Script::Input,
    }
}

/// The simple commands of a line in the order they stand: a redirection as `>` and its file before
/// its command, what `$( … )` runs after the rest.
#[cfg(test)]
pub(super) fn shell_commands(line: &str) -> Vec<Vec<String>> {
    let (mut out, mut subs) = (vec![], vec![]);
    for item in parse(line) {
        if let Item::Cmd(c) = item {
            out.extend(c.files.into_iter().map(|f| vec![">".into(), f]));
            out.extend(Some(c.words).filter(|w| !w.is_empty()));
            subs.extend(c.subs);
        }
    }
    out.extend(subs.iter().flat_map(|s| shell_commands(s)));
    out
}

