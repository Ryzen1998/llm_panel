//! The rows a chat is shown as: one per top-level block of a reply (text, code, an artifact card)
//! and one per message of the user's. Every row carries its message's facts (`Head`), which QML
//! reads on a message's first or last row. Rows are made on the session's thread (`session.rs`),
//! never the window's: the window only swaps in the rows that changed.
use crate::markdown::{self, Block, Highlighter, Kind, Look};
use llm_panel_engine::store::Message;
use serde_json::json;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    User,
    /// A code block in the user's message.
    UserCode,
    Block(Kind),
}

impl RowKind {
    pub fn is_code(self) -> bool {
        matches!(self, RowKind::UserCode | RowKind::Block(Kind::Code))
    }

    /// The row's `kind` in QML: which delegate draws it.
    pub fn delegate(self) -> &'static str {
        match self {
            RowKind::User => "user",
            RowKind::Block(Kind::Text) => "text",
            RowKind::UserCode | RowKind::Block(Kind::Code) => "code",
            RowKind::Block(Kind::Artifact) => "artifact",
        }
    }

    /// A row of the user's message.
    pub fn is_user(self) -> bool {
        matches!(self, RowKind::User | RowKind::UserCode)
    }
}

/// What every row of a message knows about the message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    /// Whose words a reply is: the model's name, or "Assistant" where the chat doesn't say.
    pub who: String,
    /// The model's thinking, and how long it thought (once it answered or stopped).
    pub reasoning: String,
    pub think_secs: Option<f64>,
    /// It is thinking now: streaming, with thoughts and no answer yet.
    pub thinking: bool,
    /// The reply's speed once it's done, "74 tok/s" (while it streams, `Backend.liveSpeed`).
    pub speed: String,
    /// How many versions this place in the chat has (Try again, an edit), and which one this is
    /// (from 0).
    pub versions: usize,
    pub version: usize,
    /// The message's attachments as JSON, `[{"name": …, "kind": "text"|"pdf"|"image", "size": bytes}]`
    /// (`size` 0 when unknown).
    pub files: String,
    /// The facts saved from it with Remember this, as JSON, `["…"]`.
    pub remembered: String,
    pub error: String,
    pub stopped: bool,
    /// The messages before this one were compacted into a summary.
    pub compacted: bool,
}

#[derive(Clone)]
pub struct Row {
    pub kind: RowKind,
    pub block: Block,
    pub msg: usize,
    pub first: bool,
    pub last: bool,
    pub streaming: bool,
    pub head: Arc<Head>,
    /// An artifact's version (from 1) and how many the chat has of it; 0 for other rows. The
    /// session sets them, as they depend on the whole chat.
    pub art_version: usize,
    pub art_versions: usize,
    /// The highlighted code, made the first time the row is shown (or by `Colours` while a reply
    /// streams, so the window never colours code then).
    pub code_html: RefCell<Option<String>>,
}

impl Row {
    pub fn same(&self, o: &Row) -> bool {
        self.kind == o.kind
            && self.block == o.block
            && (self.msg, self.first, self.last, self.streaming) == (o.msg, o.first, o.last, o.streaming)
            && self.head == o.head
            && (self.art_version, self.art_versions) == (o.art_version, o.art_versions)
    }

    /// Takes over the colours of the row it replaces, when that shows the same code.
    pub fn keep_colours(&self, old: &Row) {
        let mut mine = self.code_html.borrow_mut();
        if mine.is_none() && self.kind == old.kind && self.block == old.block {
            *mine = old.code_html.take();
        }
    }
}

/// How the rows at the end of a list become others.
pub struct Change {
    /// Rows that stay and show something else now, from the first to the last of them.
    pub set: Vec<(usize, Row)>,
    /// The rows from here on go,
    pub keep: usize,
    /// and these come in their place.
    pub insert: Vec<Row>,
}

/// What makes `rows[start..]` into `new`. A row changes in place only while its delegate stays the
/// same: a list never chooses another for a row it has (Qt's DelegateChooser), so the first that
/// needs another goes, with all after it, and new ones come. A reply's first row does that
/// whenever the reply starts with code or an artifact: it began as an empty text.
pub fn change(rows: &[Row], start: usize, new: Vec<Row>) -> Change {
    let start = start.min(rows.len());
    let old = &rows[start..];
    for (o, n) in old.iter().zip(&new) {
        if !o.same(n) {
            n.keep_colours(o);
        }
    }
    let stay = old.iter().zip(&new).take_while(|(o, n)| o.kind.delegate() == n.kind.delegate()).count();
    let mut new = new;
    let insert = new.split_off(stay);
    let set = new.into_iter().enumerate().filter(|(i, n)| !old[*i].same(n)).map(|(i, n)| (start + i, n)).collect();
    Change { set, keep: start + stay, insert }
}

fn head_of(m: &Message, streaming: bool, compacted: bool) -> Head {
    // a text file's size (the chat thread drops pictures' bytes, and a PDF keeps only its text)
    let files: Vec<_> = m
        .attachments
        .iter()
        .map(|a| json!({"name": a.name, "kind": a.kind, "size": if a.kind == "text" { a.text.len() } else { 0 }}))
        .collect();
    Head {
        who: if m.role == "user" { String::new() } else { m.by().to_string() },
        reasoning: m.reasoning.clone(),
        think_secs: m.think_secs,
        thinking: streaming && m.content.is_empty() && !m.reasoning.is_empty(),
        speed: if streaming { String::new() } else { m.tps.map(speed).unwrap_or_default() },
        versions: m.siblings.len().max(1),
        version: m.sibling_idx.min(m.siblings.len().saturating_sub(1)),
        files: if files.is_empty() { String::new() } else { json!(files).to_string() },
        remembered: if m.remembered.is_empty() { String::new() } else { json!(m.remembered).to_string() },
        error: m.error.clone().unwrap_or_default(),
        stopped: m.stopped,
        compacted,
    }
}

/// A speed as the app writes it.
pub fn speed(tps: f64) -> String {
    format!("{tps:.0} tok/s")
}

/// What decides a message's rows: when this is the same, its rows are too.
pub fn key(m: &Message, msg: usize, streaming: bool, compacted: bool) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (m.role.as_str(), m.content.as_str(), m.reasoning.as_str(), m.stopped, m.error.as_deref(), m.model.as_str()).hash(&mut h);
    (m.siblings.len(), m.sibling_idx, &m.remembered, msg, streaming, compacted).hash(&mut h);
    (m.think_secs.map(f64::to_bits), m.tps.map(f64::to_bits)).hash(&mut h);
    for a in &m.attachments {
        (a.name.as_str(), a.kind.as_str()).hash(&mut h);
    }
    h.finish()
}

/// The rows of one message.
pub fn rows_of(m: &Message, msg: usize, streaming: bool, compacted: bool, look: &Look) -> Vec<Row> {
    let head = Arc::new(head_of(m, streaming, compacted));
    let row = |kind: RowKind, block: Block| Row {
        kind,
        block,
        msg,
        first: false,
        last: false,
        streaming,
        head: head.clone(),
        art_version: 0,
        art_versions: 0,
        code_html: RefCell::new(None),
    };
    let empty = || Block { kind: Kind::Text, html: String::new(), code: String::new(), lang: String::new(), title: String::new(), id: String::new(), state: "" };
    let mut rows: Vec<Row> = if m.role == "user" {
        let mut rows: Vec<Row> = markdown::user_blocks(&m.content, look).into_iter().map(|b| row(if b.kind == Kind::Code { RowKind::UserCode } else { RowKind::User }, b)).collect();
        if rows.is_empty() {
            // files or pictures alone
            rows.push(row(RowKind::User, empty()));
        }
        rows
    } else {
        markdown::blocks(&m.content, streaming, look).into_iter().map(|b| row(RowKind::Block(b.kind), b)).collect()
    };
    if rows.is_empty() {
        // a reply that hasn't said anything yet (or an empty one): one row to hold its place
        rows.push(row(RowKind::Block(Kind::Text), empty()));
    }
    rows[0].first = true;
    let last = rows.len() - 1;
    rows[last].last = true;
    rows
}

/// The colouring of a streaming reply's code blocks, kept between renders: a block that didn't
/// change keeps its colours, and one that grew (the one still streaming) gets only its new lines
/// coloured. For one look: `clear` when it changes.
#[derive(Default)]
pub struct Colours(Vec<Coloured>);

struct Coloured {
    by: Highlighter,
    code: String,
    html: String,
}

impl Colours {
    pub fn fill(&mut self, rows: &[Row], look: &Look) {
        let mut n = 0;
        for r in rows.iter().filter(|r| r.kind.is_code()) {
            *r.code_html.borrow_mut() = Some(self.of(n, &r.block, look));
            n += 1;
        }
        self.0.truncate(n);
    }

    /// The colours of code block `n` of the message; those before it were asked for first.
    pub fn of(&mut self, n: usize, block: &Block, look: &Look) -> String {
        let (lang, code) = (&block.lang, &block.code);
        if self.0.get(n).is_none_or(|c| c.by.lang() != lang) {
            self.0.truncate(n);
            self.0.push(Coloured { by: Highlighter::new(lang), code: String::new(), html: String::new() });
        }
        let c = &mut self.0[n];
        if c.html.is_empty() || c.code != *code {
            c.html = c.by.html(code, look);
            c.code.clone_from(code);
        }
        c.html.clone()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Lines coloured so far, over all blocks.
    #[cfg(test)]
    pub fn lines(&self) -> usize {
        self.0.iter().map(|c| c.by.lines).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(content: &str) -> Message {
        Message { role: "assistant".into(), content: content.into(), ..Default::default() }
    }

    /// The code rows' (language, code, colours) at one moment of a reply.
    fn coloured(c: &mut Colours, content: &str, look: &Look) -> Vec<(String, String, String)> {
        let rows = rows_of(&reply(content), 0, true, false, look);
        c.fill(&rows, look);
        rows.iter()
            .filter(|r| r.kind == RowKind::Block(Kind::Code))
            .map(|r| (r.block.lang.clone(), r.block.code.clone(), r.code_html.borrow().clone().expect("coloured")))
            .collect()
    }

    /// Streams `content` in pieces cut at random and checks each code block against a colouring of
    /// all of it from the start. Returns the blocks' languages, as they came.
    fn stream(name: &str, content: &str, look: &Look, rng: &mut fastrand::Rng, pieces: usize) -> Vec<String> {
        let mut cuts: Vec<usize> = (0..pieces).map(|_| content.floor_char_boundary(rng.usize(..=content.len()))).collect();
        cuts.push(content.len());
        cuts.sort();
        let mut c = Colours::default();
        let mut langs = Vec::new();
        for cut in cuts {
            for (lang, code, html) in coloured(&mut c, &content[..cut], look) {
                assert_eq!(html, markdown::tests::coloured_from_the_start(&code, &lang, look), "{name} at {cut}: {code:?}");
                if !langs.contains(&lang) {
                    langs.push(lang);
                }
            }
        }
        langs
    }

    const SAMPLES: &[(&str, &str)] = &[
        ("rust", "/* a /* nested */ note */\n#[derive(Debug)]\nfn main<'a>() -> Result<(), String> {\n    let s = r#\"raw \"text\"\n over lines\"#; // end\n    println!(\"{s}\\n\");\n    Ok(())\n}\n"),
        ("python", "\"\"\"doc\nstring\"\"\"\n@dec\ndef f(x: int = 1) -> str:\n    return f\"{x!r:>10} é\"  # note\n\nclass A(B):\n    r = r'\\d+'\n"),
        ("js", "const f = async (a) => `x ${a.map(b => `${b}`)}\nmore`;\n/* note\n * x */\nlet r = /ab+c/gi.test('x') ? 1 : 0;\n"),
        ("html", "<!DOCTYPE html>\n<style>\nbody { color: red; /* c */ }\n</style>\n<script>\nlet a = \"</b>\";\n// x\n</script>\n<p class=\"a\">hi &amp; <b>there</b></p>\n<!-- a\nb -->\n"),
        ("css", "@media (max-width: 10px) {\n  .a > #b:hover::after { content: \"x\"; margin: 1px 2em; }\n}\n/* open\n"),
        ("json", "{\n  \"a\": [1, 2.5e3, true, null],\n  \"b\": {\"c\": \"\\u00e9 x\"}\n}\n"),
        ("yaml", "a: &x\n  - 1\n  - \"two\"\nb: |\n  text\n  more\nc: *x # note\n"),
        ("sh", "#!/bin/sh\ncat <<'EOF' | grep x\nin $HOME \"here\nEOF\nfor i in 1 2; do echo \"${i}\" $(ls); done # x\n"),
        ("bash", "x=$((1 + 2))\ncat <<A <<B\none $x\nA\ntwo\nB\n[[ -f x ]] && echo 'a\nb'\n"),
        ("c", "#include <stdio.h>\n#define M(x) \\\n  ((x) + 1)\n#if 0\nint dead;\n#endif\nint main(void) { char *s = \"a\\\nb\"; return M('c'); }\n"),
        ("cpp", "template <typename T> struct A : B<T> { auto f() -> int { return R\"(raw\nx)\"[0]; } };\n// c\n"),
        ("cs", "using System;\nclass A { string s = @\"a\nb\"; int X => 1; }\n"),
        ("java", "/** doc\n * @param x */\npublic class A<T> { @Override int f() { return 'a' + 1L; } }\n"),
        ("go", "package main\n\nfunc main() {\n\ts := `raw\nx`\n\tfmt.Printf(\"%d\\n\", len(s)) // c\n}\n"),
        ("rb", "def f(x)\n  s = <<~T\n    a #{x + 1}\n  T\n  %w[a b].map { |y| y =~ /z#{y}/ }\nend\n=begin\nnote\n=end\n"),
        ("php", "<h1><?php echo \"a $b {$c['d']}\"; ?></h1>\n<?php\n$x = <<<EOT\ntext $y\nEOT;\n// c\n"),
        ("sql", "SELECT a, 'it''s' FROM t -- note\nWHERE b = \"c\" /* x\ny */ AND d IN (1, 2);\n"),
        ("lua", "--[[ a\nb ]]\nlocal s = [==[x\ny]==]\nfunction f(a) return a .. 'z' end\n"),
        ("pl", "my $x = q{a\nb};\n$x =~ s/a(b)/$1/g;\n=pod\n\ntext\n\n=cut\nprint \"$x\\n\";\n"),
        ("hs", "module M where\n{- a {- b -} -}\nf :: Int -> Maybe Int\nf x = Just (x + 1) -- c\n"),
        ("xml", "<?xml version=\"1.0\"?>\n<a b='c'><![CDATA[ x\n <y> ]]></a>\n"),
        ("md", "# Title\n\n*a* `b`\n\n- x\n\n    code\n\n> q\n"),
        ("diff", "--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new\n same\n"),
        ("tex", "\\documentclass{a}\n% c\n\\begin{verbatim}\nx $y\n\\end{verbatim}\n$a_1^2$\n"),
        ("makefile", "A := $(shell ls)\nall: a.o\n\t@echo \"$@\" \\\n\t  more\n# c\n"),
        ("r", "f <- function(x, ...) { # c\n  x %in% c(1L, NA, \"a\")\n}\n"),
        ("scala", "object A { val s = s\"\"\"a $b\nc\"\"\"; def f[T](x: T) = x match { case _ => 1 } }\n"),
        ("clj", "(defn f [x] ; c\n  {:a \"b\nc\" :d #\"re\"})\n"),
        ("erl", "-module(a).\nf(X) when X > 1 -> <<\"a\">>; % c\nf(_) -> ok.\n"),
        ("groovy", "def s = \"\"\"a ${b}\nc\"\"\"\nclass A { int x = 1 }\n"),
        ("RUST", "fn upper() { 1u8; }\n"),
        ("no-such-language", "<b> & \"x\"\n"),
        ("", "plain <i>\ntext\n"),
    ];

    #[test]
    fn a_growing_code_block_is_coloured_as_from_the_start() {
        let mut rng = fastrand::Rng::with_seed(7);
        let look = Look { syntax: "graphite".into(), ..Default::default() };
        for (lang, code) in SAMPLES {
            assert_eq!(stream(lang, &format!("Here:\n\n````{lang}\n{code}````\n\nDone."), &look, &mut rng, 14).last().map(String::as_str), Some(*lang));
            // CRLF line ends, and in a list (the block's lines lose their indent)
            stream(lang, &format!("````{lang}\n{code}````\n").replace('\n', "\r\n"), &look, &mut rng, 6);
            stream(lang, &format!("1. x\n\n````{lang}\n{code}````\n").replace('\n', "\n   "), &look, &mut rng, 6);
            // never closed, with no line end after it
            stream(lang, &format!("````{lang}\n{code}{}", code.trim_end()), &look, &mut rng, 6);
        }
    }

    /// Every kind of text that can be selected (`cpp/aim.cpp`): a double click takes the word under
    /// the pointer at each row of pixels, down to halfway to the next line, and a link is found there
    /// too. In a process of its own, since it needs Qt's application object.
    #[test]
    fn the_pointer_takes_the_line_it_is_on() {
        const MARK: &str = "LP_TEST_AIM";
        if std::env::var_os(MARK).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "rows::tests::the_pointer_takes_the_line_it_is_on", "--nocapture"])
                .env(MARK, "1")
                .env("QT_QPA_PLATFORM", "offscreen")
                .env("QT_QUICK_BACKEND", "software")
                .output()
                .unwrap();
            // `cargo test the_pointer -- --nocapture` shows the table, without the fix and with it
            println!("{}", String::from_utf8_lossy(&out.stdout));
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        let look = Look { syntax: "graphite".into(), ..Default::default() };
        let long = "Alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango uniform victor whiskey";
        let linked = "Alpha bravo [charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo](https://example.com) sierra";
        let code = "fn alpha() {\n    let bravo = charlie(delta);\n\n    echo(foxtrot, golf);\n}\n";
        let text = |md: &str| {
            let b = markdown::blocks(md, false, &look);
            assert_eq!(b.len(), 1, "{md}");
            // (a table with room for its columns: a wider one scrolls, its end out of the pointer's reach)
            serde_json::json!({"html": b[0].html, "width": if md.starts_with('|') { 460 } else { 330 }})
        };
        let coloured = |wrap: bool| serde_json::json!({"code": code.repeat(3), "codeHtml": markdown::highlight(&code.repeat(3), "rust", &look), "lang": "rust", "wrap": wrap, "width": 220});
        let mine = |t: &str| serde_json::json!({"html": markdown::user_blocks(t, &look)[0].html, "plain": true, "width": 330});
        let whole = markdown::blocks_json(&markdown::prose_blocks(&format!("{long}\n\n```rust\n{code}```\n\n- {long}"), false, &look), false, |b| markdown::highlight(&b.code, &b.lang, &look));
        let kinds = [
            ("paragraph", "ProseText", text(long)),
            ("heading 1", "ProseText", text(&format!("# {long}"))),
            ("heading 2", "ProseText", text(&format!("## {long}"))),
            ("heading 3", "ProseText", text(&format!("### {long}"))),
            ("list", "ProseText", text(&format!("- {long}\n- short words\n  - {long}\n- last words"))),
            ("numbered list", "ProseText", text(&format!("1. {long}\n2. short words"))),
            ("quote", "ProseText", text(&format!("> {long}"))),
            ("table", "ProseText", text(&format!("| first head | second head |\n|---|--:|\n| {long} | short words |\n| next words | {long} |"))),
            ("inline code", "ProseText", text(&long.replace("delta echo", "`delta echo`").replace("papa", "`papa`"))),
            ("bold", "ProseText", text(&long.replace("kilo lima", "**kilo lima**"))),
            ("link", "ProseText", text(linked)),
            ("link in a table", "ProseText", text("| first head | second head |\n|---|---|\n| [alpha bravo](https://example.com) | short words |")),
            ("your message", "ProseText", mine(&format!("{long}\nsecond line\n\nfourth line"))),
            ("code", "CodeBox", coloured(false)),
            ("code, wrapped", "CodeBox", coloured(true)),
            ("a whole message", "MessageBody", serde_json::json!({"blocks": whole, "width": 330})),
        ];
        let items: Vec<String> = kinds.iter().map(|(name, qml, props)| format!("{name}\u{1}{qml}\u{1}{props}")).collect();
        let mut bad = String::new();
        for zoom in [0.9, 1.0, 1.1, 1.25] {
            let of = |with: bool| crate::start::ffi::rows_picked(&items.join("\0"), zoom, with);
            let (before, after) = (of(false), of(true));
            assert_eq!(after.lines().count(), kinds.len());
            println!("text size {zoom}: kind, line height, rows tried, rows that took another word: without the fix, with it");
            for (b, a) in before.lines().zip(after.lines()) {
                let (b, a): (Vec<&str>, Vec<&str>) = (b.split('\t').collect(), a.split('\t').collect());
                println!("  {:<18}{:>4}{:>6}{:>6}{:>6}  {}", a[0], a[1], a[2], b[3], a[3], b[4]);
                if a[2] == "0" || a[3] != "0" {
                    bad += &format!("size {zoom}: {}\n", a.join(", "));
                }
            }
        }
        assert_eq!(bad, "");
    }

    /// A selection leaves nothing behind once it's cleared, also when the text grew or the theme changed
    /// under it (`Tools.redraw`). In a process of its own, since it needs Qt's application object.
    #[test]
    fn a_cleared_selection_leaves_no_mark() {
        const MARK: &str = "LP_TEST_MARKS";
        if std::env::var_os(MARK).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "rows::tests::a_cleared_selection_leaves_no_mark", "--nocapture"])
                .env(MARK, "1")
                .env("QT_QPA_PLATFORM", "offscreen")
                .env("QT_QUICK_BACKEND", "software")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        let in_theme = |key: &str| {
            let t = crate::themes::THEMES.iter().find(|t| t.key == key).unwrap();
            Look {
                text: t.css("textCode").into(),
                dim: t.css("textDim").into(),
                link: t.css("link").into(),
                code_bg: t.css("bg3").into(),
                code_fg: t.css("text").into(),
                border: t.css("lineStrong").into(),
                syntax: t.key.into(),
                ..Default::default()
            }
        };
        let prose = |md: &str, theme: &str| serde_json::json!({"html": markdown::blocks(md, false, &in_theme(theme))[0].html, "width": 460}).to_string();
        let code = |n: usize, theme: &str| {
            let text = "fn alpha() {\n    let bravo = charlie(delta);\n\n    echo(foxtrot);\n}\n".repeat(n);
            serde_json::json!({"code": text, "codeHtml": markdown::highlight(&text, "rust", &in_theme(theme)), "lang": "rust", "width": 460}).to_string()
        };
        let table = "| Planet | Moons | Words |\n|:--|--:|:--|\n| Mars | 2 | dusty and `red` |\n| [Jupiter](https://example.com) | 97 | striped and **large** |\n";
        let kinds = [
            ("paragraph", "Alpha bravo charlie delta echo foxtrot golf hotel `india` juliet kilo lima mike november oscar papa quebec romeo", " sierra tango"),
            ("heading", "# Alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima", " mike"),
            ("list", "- alpha bravo charlie\n- delta echo\n  - foxtrot golf\n- hotel india", "\n- juliet kilo"),
            ("quote", "> alpha bravo charlie\n>\n> delta echo foxtrot golf", " hotel"),
            ("table", table, "| Saturn | 274 | ringed and pale |\n"),
        ];
        let mut items = Vec::new();
        for (name, md, more) in kinds {
            let now = prose(md, "graphite");
            items.push(format!("{name}, grown\u{1}ProseText\u{1}{now}\u{1}{}", prose(&format!("{md}{more}"), "graphite")));
            items.push(format!("{name}, in another theme\u{1}ProseText\u{1}{now}\u{1}{}\u{1}chalk", prose(md, "chalk")));
        }
        items.push(format!("code, grown\u{1}CodeBox\u{1}{}\u{1}{}", code(2, "graphite"), code(3, "graphite")));
        items.push(format!("code, in another theme\u{1}CodeBox\u{1}{}\u{1}{}\u{1}chalk", code(2, "graphite"), code(2, "chalk")));
        assert_eq!(crate::start::ffi::marks_left(&items.join("\0")), "");
    }

    /// Every text the user can select has the filter that test tries: a new one mustn't miss it.
    #[test]
    fn every_text_that_can_be_selected_has_the_pointer_right() {
        let (mut edits, mut bad) = (0, Vec::new());
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/qml")).unwrap() {
            let f = f.unwrap().path();
            let text = std::fs::read_to_string(&f).unwrap();
            let n = text.lines().filter(|l| l.trim() == "TextEdit {").count();
            edits += n;
            if n != text.matches("Tools.aim(").count() {
                bad.push(f);
            }
        }
        assert!(edits >= 5 && bad.is_empty(), "{edits} texts; without Tools.aim: {bad:?}");
    }

    /// The window adds a streaming block's new lines to what it shows (`cpp/richtext.cpp`): the
    /// text, colours and formats of every line come out as if the block had been set whole.
    /// In a process of its own, since it needs Qt's application object.
    #[test]
    fn code_that_grows_on_screen_looks_as_if_set_whole() {
        const MARK: &str = "LP_TEST_GROWN";
        if std::env::var_os(MARK).is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "rows::tests::code_that_grows_on_screen_looks_as_if_set_whole", "--nocapture"])
                .env(MARK, "1")
                .env("QT_QPA_PLATFORM", "offscreen")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            return;
        }
        let mut rng = fastrand::Rng::with_seed(5);
        let look = Look { syntax: "graphite".into(), ..Default::default() };
        let (mut texts, mut added) = (0, 0);
        for sheet in ["", "<style>pre{line-height:19px; -qt-line-height-type:fixed;}</style>"] {
            for (lang, code) in SAMPLES {
                for code in [code.to_string(), code.replace('\n', "\n\n"), format!("{code}\n\n{code}"), code.repeat(4)] {
                    let mut c = Colours::default();
                    let mut cuts: Vec<usize> = (0..12).map(|_| code.floor_char_boundary(rng.usize(..=code.len()))).collect();
                    cuts.sort();
                    // then all of it, and other, shorter code in the same place
                    cuts.extend([code.len(), code.floor_char_boundary(code.len() / 2)]);
                    let shown: Vec<String> = cuts.iter().map(|n| format!("{sheet}{}", c.of(0, &block(&code[..*n], lang), &look)).replace('\0', "")).collect();
                    let (mut grown, mut recoloured) = (0, 0);
                    let why = crate::start::ffi::compare_grown(&shown.join("\0"), &mut grown, &mut recoloured);
                    assert_eq!(why, "", "{lang}: {code:?}");
                    (texts, added) = (texts + shown.len() as i32, added + grown);
                }
            }
        }
        assert!(added * 2 > texts, "{added} of {texts} were added to what was there");
        // another theme: the same words, recoloured where they stand, as if set whole
        let looks: Vec<Look> = crate::themes::THEMES
            .iter()
            .map(|t| Look {
                text: t.css("textCode").into(),
                dim: t.css("textDim").into(),
                link: t.css("link").into(),
                code_bg: t.css("bg3").into(),
                code_fg: t.css("text").into(),
                border: t.css("lineStrong").into(),
                syntax: t.key.into(),
                ..Default::default()
            })
            .collect();
        let words = "# A heading\n\nSome *words* with `code`, **strong** and [a link](https://example.com) #6e8bff.\n\n1. one\n2. two\n   - in it\n\n> a quote\n\n| a | b |\n|---|--:|\n| `x` | 1 < 2 |\n";
        let in_all = |make: &dyn Fn(&Look) -> String, what: &str| {
            let shown: Vec<String> = looks.iter().chain([&looks[0]]).map(make).collect();
            let (mut grown, mut recoloured) = (0, 0);
            assert_eq!(crate::start::ffi::compare_grown(&shown.join("\0"), &mut grown, &mut recoloured), "", "{what}");
            assert_eq!(recoloured + grown, looks.len() as i32, "{what}: set again whole");
        };
        for i in 0..markdown::blocks(words, false, &looks[0]).len() {
            in_all(&|l| format!("<style>b{{color:{}}} li{{color:{}}}</style>{}", l.code_fg, l.dim, markdown::blocks(words, false, l)[i].html), &format!("block {i}"));
        }
        for (lang, code) in SAMPLES {
            in_all(&|l| markdown::highlight(&code.replace('\0', ""), lang, l), lang);
        }
    }

    fn block(code: &str, lang: &str) -> Block {
        rows_of(&reply(&format!("~~~~~~{lang}\n{code}")), 0, true, false, &Look::default()).remove(0).block
    }

    #[test]
    fn odd_code_blocks_are_coloured_as_from_the_start() {
        let mut rng = fastrand::Rng::with_seed(11);
        let look = Look::default();
        let long = format!("let s = \"{}\"; f({});\nlet t = 1;\n", "é<x>".repeat(700), "a + 1, ".repeat(300));
        let odd: Vec<(&str, String)> = vec![
            ("a long line", format!("```rust\n{long}```")),
            ("a string never closed", "```c\nchar *s = \"never\nint x = 1;\n'\n\"\nint y;\n```".into()),
            ("a comment never closed", format!("```js\nlet a = 1; /* open\n{}", "still & in it\n".repeat(20))),
            ("blank lines", "```python\n\n\n'''\n\n\nx = 1\n\n```".into()),
            ("lone carriage returns", "```rust\nfn a() {}\r// x\rlet b;\n\r\nfn c() {}\n```".into()),
            ("tabs and NUL", "```go\n\t\t`a\0b\n\t`\n\u{2028}x := 1\n```".into()),
            ("fences of another length", "````md\n```rust\nfn a() {}\n```\n````\n\n~~~sh\necho 'x\n~~~".into()),
            ("several blocks", "```rust\nfn a() {}\n```\nand\n\n```python\nx = 'a'\n```\n\n```rust\nfn a() {}\n```\n\n    indented = 1\n\nend".into()),
        ];
        for (name, content) in &odd {
            for _ in 0..3 {
                stream(name, content, &look, &mut rng, 14);
            }
        }
        // the language changes while the block streams, with the same code and more
        let mut c = Colours::default();
        for (lang, code) in [("j", "let a"), ("java", "let a = 1;\nle"), ("javascript", "let a = 1;\nlet b"), ("rust", "let a = 1;\nlet b"), ("rs", "let a = 1;\nlet b = 2;\n")] {
            let got = coloured(&mut c, &format!("```{lang}\n{code}"), &look);
            assert_eq!(got.len(), 1);
            assert_eq!(got[0].0, lang);
            assert_eq!(got[0].2, markdown::tests::coloured_from_the_start(&got[0].1, lang, &look), "{lang}");
        }
        // the same place in another reply: other code, another language, less code
        for content in ["```rust\nfn a() {}\nfn b() {}\n", "```rust\nfn a() {}\nstruct B;\n", "```rust\nfn a() {}\n", "```py\nfn a() {}\nx\n", "no code", "```rust\nfn a() {}\nx\n"] {
            for (lang, code, html) in coloured(&mut c, content, &look) {
                assert_eq!(html, markdown::tests::coloured_from_the_start(&code, &lang, &look), "{content}");
            }
        }
    }

    /// A message whose facts changed (Remember this, a version) gets new rows: the same code keeps
    /// the colours it has, other code doesn't.
    #[test]
    fn a_row_that_replaces_one_with_the_same_code_keeps_its_colours() {
        let look = Look::default();
        let rows = |content: &str, remembered: &[&str]| rows_of(&Message { remembered: remembered.iter().map(|s| s.to_string()).collect(), ..reply(content) }, 0, false, false, &look);
        let old = rows("```rust\nfn a() {}\n```", &[]);
        *old[0].code_html.borrow_mut() = Some("colours".into());
        for (new, want) in [
            (rows("```python\nfn a() {}\n```", &[]), None),
            (rows("```rust\nfn b() {}\n```", &[]), None),
            (rows("fn a() {}", &[]), None),
            (rows("```rust\nfn a() {}\n```", &["a fact"]), Some("colours")),
        ] {
            new[0].keep_colours(&old[0]);
            assert!(!new[0].same(&old[0]));
            assert_eq!(new[0].code_html.borrow().as_deref(), want);
        }
    }

    /// A list as Qt's: a row keeps the delegate it was given when it came.
    #[derive(Default)]
    struct List(Vec<(&'static str, Row)>);

    impl List {
        /// Takes the rows from `start` on; returns how many came new.
        fn take(&mut self, start: usize, new: Vec<Row>) -> usize {
            let had: Vec<Row> = self.0.iter().map(|(_, r)| r.clone()).collect();
            let c = change(&had, start, new);
            for (i, r) in c.set {
                self.0[i].1 = r;
            }
            self.0.truncate(c.keep);
            let came = c.insert.len();
            self.0.extend(c.insert.into_iter().map(|r| (r.kind.delegate(), r)));
            came
        }

        fn check(&self, want: &[Row], what: &str) {
            assert_eq!(self.0.len(), want.len(), "{what}");
            for (i, ((drawn, r), w)) in self.0.iter().zip(want).enumerate() {
                assert_eq!(*drawn, w.kind.delegate(), "{what}: row {i} is drawn as another kind");
                assert!(r.same(w), "{what}: row {i}");
            }
        }
    }

    #[test]
    fn a_row_that_changes_its_kind_gets_another_delegate() {
        let look = Look::default();
        let art = "<artifact id=\"a\" type=\"html\" title=\"A\">\n<p>x</p>\n</artifact>";
        let replies = [
            "```python\nprint(1)\n```".to_string(),
            format!("{art}\n\nSpace starts it."),
            format!("```html\n{art}\n```"),
            "| a | b |\n|---|---|\n| 1 | 2 |\n".to_string(),
            format!("Look:\n\n```py\nx\n```\nand\n\n~~~\nls\n~~~\n\n{art}\n\n- a\n- b\n\n    code"),
        ];
        for text in &replies {
            for thought in ["", "Hm."] {
                let at = |n: usize, streaming: bool| {
                    let m = Message { reasoning: thought.into(), ..reply(&text[..n]) };
                    rows_of(&m, 1, streaming, false, &look)
                };
                let mut list = List::default();
                let yours = rows_of(&Message::user("Go".into(), vec![]), 0, false, false, &look);
                let n = yours.len();
                list.take(0, yours);
                let (mut came, mut most) = (0, 0);
                for cut in (0..=text.len()).filter(|c| text.is_char_boundary(*c)) {
                    let new = at(cut, true);
                    most = most.max(new.len());
                    came += list.take(n, new.clone());
                    list.check(&[list.0[0].1.clone()].into_iter().chain(new).collect::<Vec<_>>(), &text[..cut]);
                }
                // (the rest change in place: a row isn't made again for a word)
                assert!(came <= 3 * most, "{came} rows made for {most}: {text}");
                // it ends, then Try again: an empty reply in its place
                list.take(n, at(text.len(), false));
                list.take(n, at(0, true));
                list.check(&[list.0[0].1.clone()].into_iter().chain(at(0, true)).collect::<Vec<_>>(), "again");
            }
        }
        // a message of yours that is only code after an edit, and words again
        let mut list = List::default();
        for text in ["words", "```\ncode\n```", "words"] {
            let new = rows_of(&Message::user(text.into(), vec![]), 0, false, false, &look);
            list.take(0, new.clone());
            list.check(&new, text);
        }
    }

    #[test]
    fn rows_that_come_again_keep_their_colours() {
        let look = Look::default();
        let made = |t: &str| rows_of(&reply(t), 0, true, false, &look);
        let old = made("One\n\nTwo\n\n```rs\nx\n```");
        *old[2].code_html.borrow_mut() = Some("colours".into());
        let c = change(&old, 0, made("One\n\n```\ny\n```\n\n```rs\nx\n```\n\nEnd"));
        assert_eq!((c.keep, c.insert.len()), (1, 3));
        assert_eq!(c.insert[1].code_html.borrow().as_deref(), Some("colours"));
    }

    /// Too long to colour: plain from there on, whichever way it came.
    #[test]
    fn very_long_code_turns_plain_while_it_streams() {
        let look = Look::default();
        let mut c = Colours::default();
        let line = "x < 1\n";
        let code = format!("```rust\n{}", line.repeat(200_000 / line.len() + 50));
        // (one long comment line first, so the coloured part is cheap)
        let code = code.replacen("x < 1\n", &format!("//{}\n", " ".repeat(199_000)), 1);
        for cut in [199_500, 200_000, 201_000, 201_100] {
            for (lang, code, html) in coloured(&mut c, &code[..cut], &look) {
                assert!(html == markdown::tests::coloured_from_the_start(&code, &lang, &look), "{cut}");
                assert_eq!(html.contains("<span"), code.len() <= 200_000, "{cut}");
            }
        }
    }

    /// The work a streaming block takes: each line once when it's finished, and the line being
    /// written once an update.
    #[test]
    fn a_streaming_code_block_colours_only_its_new_lines() {
        let look = Look::default();
        let n = 300;
        let code: String = (0..n).map(|i| format!("fn f{i}(x: &str) -> usize {{ x.len() * {i} }} // {i}\n")).collect();
        let content = format!("Here:\n\n```rust\n{code}```\n");
        let mut c = Colours::default();
        let mut updates = 0;
        for cut in (0..content.len()).step_by(10).chain([content.len()]) {
            coloured(&mut c, &content[..cut], &look);
            updates += 1;
        }
        assert!((n..=n + updates).contains(&c.lines()), "{} lines coloured for {n} lines in {updates} updates", c.lines());
        let before = c.lines();
        // the text after it: nothing is coloured again
        coloured(&mut c, &format!("{content}\nAnd some words."), &look);
        assert_eq!(c.lines(), before);
    }

    /// By hand: what an update costs while code streams, and a whole reply.
    /// `cargo test --release -p llm-panel-qt what_streaming_code_costs -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn what_streaming_code_costs() {
        use std::time::Instant;
        let look = Look { syntax: "graphite".into(), ..Default::default() };
        let mut text = String::from("Here:\n\n```rust\n");
        for i in 0.. {
            if text.len() > 64_000 {
                break;
            }
            text.push_str(&format!("fn f{i}(x: &str) -> Result<usize, String> {{ let v = x.len() * {i}; Ok(v) }} // {i}\n"));
        }
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
        for len in [2_000, 8_000, 20_000, 64_000] {
            let mut c = Colours::default();
            coloured(&mut c, &text[..len - 410], &look);
            let mut v: Vec<f64> = (0..=40)
                .map(|i| {
                    let m = reply(&text[..len - 400 + i * 10]);
                    let t = Instant::now();
                    let rows = rows_of(&m, 0, true, false, &look);
                    c.fill(&rows, &look);
                    ms(t)
                })
                .collect();
            v.sort_by(f64::total_cmp);
            println!("{len:6} chars: {:.2} ms an update (median of 41; {:.2} to {:.2})", v[20], v[0], v[40]);
        }
        for _ in 0..3 {
            let (mut c, t) = (Colours::default(), Instant::now());
            for cut in (10..=20_000).step_by(10) {
                let rows = rows_of(&reply(&text[..cut]), 0, true, false, &look);
                c.fill(&rows, &look);
            }
            println!("20 KB in 2,000 updates: {:.0} ms in all", ms(t));
        }
    }
}
