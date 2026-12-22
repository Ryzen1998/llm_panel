//! A message's Markdown as blocks for the message list: text (Qt rich text: the HTML subset Qt's
//! text items draw, styled inline), code (shown in its own box, highlighted on demand) and
//! artifact cards. Raw HTML in a reply shows as text, and images as links: Qt's text items would
//! otherwise fetch an `<img>` from the network.
// the engine's parser for artifact blocks (named for the egui app, which shows them only as code)
use crate::formula::{self, Formula};
use llm_panel_engine::old_artifacts::{self as artifact, Seg, State};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::sync::OnceLock;
use syntect::easy::HighlightLines;
use syntect::highlighting::{HighlightState, Theme, ThemeSet};
use syntect::html::{IncludeBackground, styled_line_to_highlighted_html};
use syntect::parsing::{ParseState, SyntaxSet};
use syntect::util::LinesWithEndings;

/// The colours and fonts the rich text uses, from `Theme.qml` (QML hands them over as JSON).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub text: String,
    pub dim: String,
    pub link: String,
    pub code_bg: String,
    pub code_fg: String,
    pub border: String,
    pub mono: String,
    pub syntax: String,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            text: "#e6e6ea".into(),
            dim: "#9b9ba4".into(),
            link: "#e58fbd".into(),
            code_bg: "#26262c".into(),
            code_fg: "#e9c2d6".into(),
            border: "#34343b".into(),
            mono: "JetBrains Mono".into(),
            syntax: "base16-ocean.dark".into(),
        }
    }
}

impl Look {
    pub fn from_json(s: &str) -> Look {
        let v: serde_json::Value = serde_json::from_str(s).unwrap_or_default();
        let d = Look::default();
        let get = |k: &str, dflt: &str| v[k].as_str().filter(|s| !s.is_empty()).unwrap_or(dflt).to_string();
        Look {
            text: get("text", &d.text),
            dim: get("dim", &d.dim),
            link: get("link", &d.link),
            code_bg: get("codeBg", &d.code_bg),
            code_fg: get("codeFg", &d.code_fg),
            border: get("border", &d.border),
            mono: get("mono", &d.mono),
            syntax: get("syntax", &d.syntax),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Code,
    Artifact,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    /// Text: the rich text.
    pub html: String,
    /// Code: the code. Artifact: its source.
    pub code: String,
    /// Code: the fence's language. Artifact: its kind ("html", "react", …).
    pub lang: String,
    /// Artifact: its title, and its id (blocks with the same id are versions of one artifact).
    pub title: String,
    pub id: String,
    /// Artifact: "opening", "writing" or "done".
    pub state: &'static str,
}

impl Block {
    fn code(code: String, lang: String) -> Block {
        Block { kind: Kind::Code, code, lang, ..Block::text(String::new()) }
    }

    fn text(html: String) -> Block {
        Block { kind: Kind::Text, html, code: String::new(), lang: String::new(), title: String::new(), id: String::new(), state: "" }
    }
}

/// A reply's blocks. `streaming` hides a tail that may be the start of an artifact block.
pub fn blocks(content: &str, streaming: bool, look: &Look) -> Vec<Block> {
    let mut out = Vec::new();
    let segs = artifact::split(content, streaming);
    let last = segs.len().saturating_sub(1);
    for (i, seg) in segs.into_iter().enumerate() {
        match seg {
            Seg::Text(t) => markdown_blocks(&t, streaming && i == last, look, &mut out),
            Seg::Art(a) => out.push(Block {
                kind: Kind::Artifact,
                html: String::new(),
                lang: a.kind.key().into(),
                id: a.id,
                title: a.title.clone(),
                state: match a.state {
                    State::Opening => "opening",
                    State::Writing => "writing",
                    State::Done => "done",
                },
                code: a.source,
            }),
        }
    }
    out
}

/// A reply of the coding agent's: Markdown alone (it writes no artifact blocks, and one it quotes
/// is text). `streaming`: more of it is on its way.
pub fn prose_blocks(text: &str, streaming: bool, look: &Look) -> Vec<Block> {
    let mut out = Vec::new();
    markdown_blocks(text, streaming, look, &mut out);
    out
}

/// A user's message as blocks: their words as written, but for the two marks people type to set
/// code apart. A fence that closes is a code block and `words` between backticks are code, as in a
/// reply; everything else stays as typed (a `*`, a `#` or a list isn't Markdown here).
pub fn user_blocks(text: &str, look: &Look) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut words = String::new();
    let lines: Vec<&str> = text.trim_end().split('\n').collect();
    let mut i = 0;
    let flush = |words: &mut String, out: &mut Vec<Block>| {
        // the blank lines around a code block are the gap it has anyway
        let t = words.trim_matches('\n').trim_end();
        if !t.trim().is_empty() {
            out.push(Block::text(plain_html(t, look)));
        }
        words.clear();
    };
    while i < lines.len() {
        if let Some((mark, lang)) = fence(lines[i]) {
            let closes = |l: &&str| fence(l).is_some_and(|(m, rest)| m.starts_with(mark) && rest.is_empty());
            if let Some(n) = lines[i + 1..].iter().position(closes) {
                flush(&mut words, &mut out);
                let code = lines[i + 1..i + 1 + n].iter().map(|l| l.strip_suffix('\r').unwrap_or(l)).collect::<Vec<_>>().join("\n");
                out.push(Block::code(code, lang.split([' ', ',', '{']).next().unwrap_or("").to_string()));
                i += n + 2;
                continue;
            }
        }
        words.push_str(lines[i]);
        words.push('\n');
        i += 1;
    }
    flush(&mut words, &mut out);
    out
}

/// A line that opens or closes a code block: its run of ``` or ~~~, and what follows (the
/// language).
fn fence(line: &str) -> Option<(&str, &str)> {
    let l = line.trim_end();
    let t = l.trim_start_matches(' ');
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~') && l.len() - t.len() <= 3)?;
    let n = t.len() - t.trim_start_matches(c).len();
    let (mark, rest) = t.split_at(n);
    (n >= 3 && !(c == '`' && rest.contains('`'))).then(|| (mark, rest.trim()))
}

/// Words as written: escaped, line breaks kept, `code` between single backticks on one line.
fn plain_html(text: &str, look: &Look) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push_str("<br/>");
        }
        let mut rest = line;
        while let Some((before, code, after)) = rest.split_once('`').and_then(|(b, r)| r.split_once('`').map(|(c, a)| (b, c, a))) {
            out.push_str(&prose_esc(before));
            if code.trim().is_empty() {
                out.push_str(&format!("`{}`", prose_esc(code)));
            } else {
                out.push_str(&inline_code(code, look));
            }
            rest = after;
        }
        out.push_str(&prose_esc(rest));
    }
    out
}

/// Code inside a line. The no-break spaces around it are its padding, and how the window finds
/// where to draw the chip behind it (`Prose.chips`): so nothing else in a block's text is one
/// (`prose_esc`). They copy as plain spaces.
fn inline_code(code: &str, look: &Look) -> String {
    format!("&nbsp;<code style=\"font-family:'{}'; color:{}\">{}</code>&nbsp;", look.mono, look.code_fg, prose_esc(code))
}

/// `esc` for words in a line: a no-break space is written as a narrow one (see `inline_code`).
fn prose_esc(s: &str) -> String {
    esc(s).replace('\u{a0}', "\u{202f}")
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

/// A list, list item or quote open in the row being built. A code block is a row of its own, so
/// one inside them closes them at the end of the row before it and opens them again in the row
/// after: an ordered list then goes on from the number it had come to.
#[derive(Clone, Copy)]
enum Open {
    Quote { bottom: u32 },
    /// `next`: the number the next item gets; `cont`: shown as the unnumbered wrapper that holds
    /// the rest of an item a code block split
    List { ordered: bool, next: u64, bottom: u32, cont: bool },
    /// `cut`: a code block split it, so the rest of it has no number of its own
    Item { cut: bool },
}

const ITEM: &str = "<li style=\"margin-bottom:3px\">";

/// The open lists, items and quotes, each with whether the row being built has it open.
struct Nest(Vec<(Open, bool)>);

impl Nest {
    /// Opens again in `html` what a code block closed, so what comes next sits inside it.
    fn show(&mut self, html: &mut String, look: &Look) {
        for i in 0..self.0.len() {
            if self.0[i].1 {
                continue;
            }
            let cut_item = matches!(self.0.get(i + 1), Some((Open::Item { cut: true }, _)));
            match &mut self.0[i].0 {
                Open::Quote { bottom } => html.push_str(&quote_tag(*bottom, look)),
                Open::List { ordered, next, bottom, cont } => {
                    *cont = cut_item;
                    if cut_item {
                        html.push_str(&format!("<ul style=\"list-style-type:none; margin-top:0; margin-bottom:{bottom}px\">"));
                    } else {
                        html.push_str(&list_tag(ordered.then_some(*next), *bottom));
                    }
                }
                Open::Item { .. } => html.push_str(ITEM),
            }
            self.0[i].1 = true;
        }
    }

    /// Closes in `html` all that is open, for a code block; the items open become cut.
    fn cut(&mut self, html: &mut String) {
        for (open, shown) in self.0.iter_mut().rev() {
            if std::mem::take(shown) {
                html.push_str(close_tag(open));
            }
            if let Open::Item { cut } = open {
                *cut = true;
            }
        }
    }

    /// The end of a list, item or quote: its closing tag if the row has it open.
    fn end(&mut self, html: &mut String) {
        let Some((open, shown)) = self.0.pop() else { return };
        if shown {
            html.push_str(close_tag(&open));
        }
        // the wrapper that held the rest of a split item: the next item is numbered again
        if let (Open::Item { cut: true }, Some((Open::List { cont: true, .. }, list_shown))) = (open, self.0.last_mut()) {
            if std::mem::take(list_shown) {
                html.push_str("</ul>");
            }
        }
    }
}

/// Blocks as `MessageBody.qml` takes them: `[{"k": "text"|"plain"|"code", "html", "code", "lang"}]`;
/// `colours`: a code block's rich text. `mine`: the user's words, as written.
pub fn blocks_json(blocks: &[Block], mine: bool, mut colours: impl FnMut(&Block) -> String) -> String {
    let rows: Vec<serde_json::Value> = blocks
        .iter()
        .map(|b| match b.kind {
            Kind::Code => serde_json::json!({"k": "code", "code": b.code, "lang": b.lang, "html": colours(b)}),
            _ => serde_json::json!({"k": if mine { "plain" } else { "text" }, "html": b.html}),
        })
        .collect();
    serde_json::Value::from(rows).to_string()
}

fn close_tag(open: &Open) -> &'static str {
    match open {
        Open::Quote { .. } => "</blockquote>",
        Open::List { ordered: true, cont: false, .. } => "</ol>",
        Open::List { .. } => "</ul>",
        Open::Item { .. } => "</li>",
    }
}

fn list_tag(start: Option<u64>, bottom: u32) -> String {
    match start {
        Some(n) => format!("<ol start=\"{n}\" style=\"margin-top:0; margin-bottom:{bottom}px\">"),
        None => format!("<ul style=\"margin-top:0; margin-bottom:{bottom}px\">"),
    }
}

fn quote_tag(bottom: u32, look: &Look) -> String {
    format!("<blockquote style=\"margin:0 0 {bottom}px 14px; color:{}\">", look.dim)
}

/// Markdown as rows: each top-level block (paragraph, heading, list, table, quote, rule) is a
/// row of its own, so a reply that grows only ever changes its last row, and the window lays out
/// a paragraph, not the whole reply, each time more comes. Code blocks are rows of their own too.
/// LaTeX is taken out before (`formula::lift`) and comes back as readable text where its mark stands.
fn markdown_blocks(text: &str, streaming: bool, look: &Look, out: &mut Vec<Block>) {
    let (text, maths) = formula::lift(text, streaming);
    // a display formula just ended: what follows in its paragraph starts a line
    let mut after_display = false;
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut html = String::new();
    // how many block containers are open: a row ends when this comes back to 0
    let mut depth = 0usize;
    let mut code: Option<(String, String)> = None;
    // table state: column alignments, whether in the head, the current column
    let mut aligns: Vec<Alignment> = Vec::new();
    let mut in_head = false;
    let mut col = 0usize;
    // for each open link or image: whether it became an <a> (an openable address) or a <span>
    let mut links: Vec<bool> = Vec::new();
    let mut nest = Nest(Vec::new());
    let flush = |html: &mut String, out: &mut Vec<Block>| {
        if !html.trim().is_empty() {
            out.push(Block::text(std::mem::take(html)));
        }
        html.clear();
    };
    for ev in Parser::new_ext(&text, opts) {
        if let Some((_, buf)) = code.as_mut() {
            match ev {
                Event::Text(t) => buf.push_str(&as_written(&t, &maths)),
                Event::End(TagEnd::CodeBlock) => {
                    let (lang, mut body) = code.take().unwrap_or_default();
                    if body.ends_with('\n') {
                        body.pop();
                    }
                    flush(&mut html, out);
                    out.push(Block::code(body, lang));
                }
                _ => {}
            }
            continue;
        }
        // what a code block closed opens again before anything else goes in; a list, item or
        // quote ending, or another code block, needs it no more
        if !matches!(ev, Event::End(TagEnd::Item | TagEnd::List(_) | TagEnd::BlockQuote(_)) | Event::Start(Tag::CodeBlock(_))) {
            nest.show(&mut html, look);
        }
        if let Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::BlockQuote(_) | Tag::List(_) | Tag::Table(_) | Tag::HtmlBlock) = ev {
            depth += 1;
        }
        let closes = matches!(
            ev,
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Table | TagEnd::HtmlBlock)
        );
        if closes {
            after_display = false;
        }
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => html.push_str(&format!("<p style=\"margin-top:0; margin-bottom:{}px\">", bottom_of(depth, 10))),
                Tag::HtmlBlock => html.push_str("<p style=\"margin-top:0; margin-bottom:0; white-space:pre-wrap\">"),
                Tag::Heading { level, .. } => {
                    let (size, top) = match level as u8 {
                        1 => (22, 14),
                        2 => (19, 12),
                        3 => (16, 10),
                        _ => (15, 8),
                    };
                    html.push_str(&format!(
                        "<h{n} style=\"font-size:{size}px; font-weight:600; margin-top:{top}px; margin-bottom:{b}px\">",
                        n = (level as u8).min(6),
                        b = bottom_of(depth, 6)
                    ));
                }
                Tag::BlockQuote(_) => {
                    let bottom = bottom_of(depth, 10);
                    html.push_str(&quote_tag(bottom, look));
                    nest.0.push((Open::Quote { bottom }, true));
                }
                Tag::CodeBlock(kind) => {
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => l.split([' ', ',', '{']).next().unwrap_or("").to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    // the rows before it end here, with all they opened closed
                    nest.cut(&mut html);
                    flush(&mut html, out);
                    code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    let bottom = bottom_of(depth, 10);
                    html.push_str(&list_tag(start, bottom));
                    nest.0.push((Open::List { ordered: start.is_some(), next: start.unwrap_or(1), bottom, cont: false }, true));
                }
                Tag::Item => {
                    html.push_str(ITEM);
                    if let Some((Open::List { next, .. }, _)) = nest.0.last_mut() {
                        *next += 1;
                    }
                    nest.0.push((Open::Item { cut: false }, true));
                }
                Tag::Table(a) => {
                    aligns = a;
                    html.push_str(&format!(
                        "<table border=\"1\" cellspacing=\"0\" cellpadding=\"6\" style=\"border-collapse:collapse; border-color:{}; border-style:solid; margin-bottom:{}px\">",
                        look.border,
                        bottom_of(depth, 10)
                    ));
                }
                Tag::TableHead => {
                    in_head = true;
                    col = 0;
                    html.push_str("<tr>");
                }
                Tag::TableRow => {
                    col = 0;
                    html.push_str("<tr>");
                }
                Tag::TableCell => {
                    let align = match aligns.get(col) {
                        Some(Alignment::Center) => "center",
                        Some(Alignment::Right) => "right",
                        _ => "left",
                    };
                    if in_head {
                        html.push_str(&format!("<th align=\"{align}\" style=\"background-color:{}; font-weight:600\">", look.code_bg));
                    } else {
                        html.push_str(&format!("<td align=\"{align}\">"));
                    }
                }
                Tag::Emphasis => html.push_str("<i>"),
                Tag::Strong => html.push_str("<b>"),
                Tag::Strikethrough => html.push_str("<s>"),
                // an image is never an <img>: Qt would fetch it
                Tag::Link { ref dest_url, .. } | Tag::Image { ref dest_url, .. } => {
                    let u = llm_panel_engine::links::openable(&as_written(dest_url, &maths));
                    match &u {
                        Some(u) => html.push_str(&format!("<a href=\"{}\" style=\"color:{}; text-decoration:none\">", esc(u), look.link)),
                        None => html.push_str("<span>"),
                    }
                    if matches!(tag, Tag::Image { .. }) {
                        html.push_str("[image: ");
                    }
                    links.push(u.is_some());
                }
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph | TagEnd::HtmlBlock => html.push_str("</p>"),
                TagEnd::Heading(level) => html.push_str(&format!("</h{}>", (level as u8).min(6))),
                TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => nest.end(&mut html),
                TagEnd::Table => html.push_str("</table>"),
                TagEnd::TableHead => {
                    in_head = false;
                    html.push_str("</tr>");
                }
                TagEnd::TableRow => html.push_str("</tr>"),
                TagEnd::TableCell => {
                    html.push_str(if in_head { "</th>" } else { "</td>" });
                    col += 1;
                }
                TagEnd::Emphasis => html.push_str("</i>"),
                TagEnd::Strong => html.push_str("</b>"),
                TagEnd::Strikethrough => html.push_str("</s>"),
                TagEnd::Link | TagEnd::Image => {
                    if end == TagEnd::Image {
                        html.push(']');
                    }
                    html.push_str(if links.pop().unwrap_or(false) { "</a>" } else { "</span>" });
                }
                _ => {}
            },
            Event::Text(t) => with_maths(&t, &maths, &mut after_display, &mut html),
            Event::Code(c) => html.push_str(&inline_code(&as_written(&c, &maths), look)),
            Event::Html(h) | Event::InlineHtml(h) => html.push_str(&prose_esc(&as_written(&h, &maths))),
            Event::SoftBreak if after_display => {}
            Event::SoftBreak => html.push(' '),
            Event::HardBreak => html.push_str("<br/>"),
            Event::Rule => {
                html.push_str("<hr/>");
                if depth == 0 {
                    flush(&mut html, out);
                }
            }
            Event::TaskListMarker(done) => html.push_str(if done { "&#9745; " } else { "&#9744; " }),
            Event::FootnoteReference(r) => html.push_str(&format!("[{}]", esc(&r))),
            _ => {}
        }
        if closes {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                flush(&mut html, out);
            }
        }
    }
    // a code block still streaming: what has come so far
    if let Some((lang, body)) = code.take() {
        flush(&mut html, out);
        out.push(Block::code(body, lang));
    }
    flush(&mut html, out);
}

/// `t` with its marks as the LaTeX they stand for: in code, a link, raw HTML.
fn as_written(t: &str, maths: &[Formula]) -> String {
    if maths.is_empty() {
        return t.to_string();
    }
    let mut out = String::new();
    for part in marks(t, maths) {
        out.push_str(part.map_or_else(|t| t, |f| &f.raw));
    }
    out
}

/// A text's words and the formulas in it, in order.
fn marks<'a>(t: &'a str, maths: &'a [Formula]) -> Vec<Result<&'a Formula, &'a str>> {
    let mut out = Vec::new();
    let mut rest = t;
    while let Some((before, n, after)) = rest.split_once(formula::MARK).and_then(|(b, r)| r.split_once(formula::MARK_END).map(|(n, a)| (b, n, a))) {
        out.push(Err(before));
        out.extend(n.parse().ok().and_then(|n: usize| maths.get(n)).map(Ok));
        rest = after;
    }
    out.push(Err(rest));
    out
}

/// Words of a line, with their formulas as readable text. A display formula has lines of its own.
fn with_maths(t: &str, maths: &[Formula], after_display: &mut bool, html: &mut String) {
    for part in marks(t, maths) {
        match part {
            Err(words) => {
                let words = if *after_display { words.trim_start() } else { words };
                if words.is_empty() {
                    continue;
                }
                if std::mem::take(after_display) {
                    html.push_str("<br/>");
                }
                html.push_str(&prose_esc(words));
            }
            Ok(f) => {
                // (what can't be read stays as written, its line ends too)
                let lines: Vec<String> = match &f.lines {
                    Some(l) => l.iter().map(|l| prose_esc(l).replace(formula::BOX, "<b>").replace(formula::BOX_END, "</b>")).collect(),
                    None => f.raw.split('\n').map(prose_esc).collect(),
                };
                if (f.display || *after_display) && !html.ends_with("\">") {
                    let end = html.trim_end_matches(' ').len();
                    html.truncate(end);
                    html.push_str("<br/>");
                }
                *after_display = f.display;
                html.push_str(&lines.join("<br/>"));
            }
        }
    }
}

/// A block's bottom margin: none at the top level (the gap between rows does that), `px` inside
/// another block. `depth` already counts the block being opened.
fn bottom_of(depth: usize, px: u32) -> u32 {
    if depth <= 1 { 0 } else { px }
}

fn syntaxes() -> &'static SyntaxSet {
    static S: OnceLock<SyntaxSet> = OnceLock::new();
    S.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn theme(name: &str) -> &'static Theme {
    static T: OnceLock<ThemeSet> = OnceLock::new();
    let ts = T.get_or_init(|| {
        let mut ts = ThemeSet::load_defaults();
        // the design's own code colours (written by design/src/tokens.py), by the theme's name
        for theme in &crate::themes::THEMES {
            if let Ok(t) = ThemeSet::load_from_reader(&mut std::io::Cursor::new(theme.syntax)) {
                ts.themes.insert(theme.key.into(), t);
            }
        }
        ts
    });
    ts.themes.get(name).or_else(|| ts.themes.get("base16-ocean.dark")).unwrap_or_else(|| ts.themes.values().next().unwrap())
}

/// Longer code is shown plain: colouring it would take too long.
const COLOUR_MAX: usize = 200_000;

/// Code as rich text, coloured by syntect. Very long code is shown plain.
pub fn highlight(code: &str, lang: &str, look: &Look) -> String {
    Highlighter::new(lang).html(code, look)
}

/// Colours a code block that grows: the finished lines are coloured once, and the next call goes on
/// from the state after them. Only the last line, while it has no line end, is done again. What
/// comes out is what `highlight` makes of the whole code.
pub struct Highlighter {
    lang: String,
    /// The finished lines coloured so far, and their rich text (with the opening tag).
    done: String,
    html: String,
    /// The highlighter's state after `done`; `None` before the first line.
    state: Option<(HighlightState, ParseState)>,
    /// Lines coloured in all, for the tests.
    #[cfg(test)]
    pub lines: usize,
}

impl Highlighter {
    pub fn new(lang: &str) -> Self {
        Highlighter {
            lang: lang.into(),
            done: String::new(),
            html: String::new(),
            state: None,
            #[cfg(test)]
            lines: 0,
        }
    }

    pub fn lang(&self) -> &str {
        &self.lang
    }

    /// The whole block as rich text. `code` is the code of the call before with more at its end;
    /// anything else is coloured from the start. The look must stay the same.
    pub fn html(&mut self, code: &str, look: &Look) -> String {
        let ss = syntaxes();
        let syntax = (!self.lang.is_empty())
            .then(|| ss.find_syntax_by_token(&self.lang).or_else(|| ss.find_syntax_by_token(&self.lang.to_ascii_lowercase())))
            .flatten()
            .filter(|_| code.len() <= COLOUR_MAX);
        if self.state.is_none() || syntax.is_none() || !code.starts_with(self.done.as_str()) {
            self.done.clear();
            self.state = None;
            self.html = format!("<pre style=\"margin-top:0; margin-bottom:0; white-space:pre-wrap; font-family:'{}'; color:{}\">", look.mono, look.text);
        }
        let Some(syntax) = syntax else { return format!("{}{}</pre>", self.html, esc(code)) };
        let theme = theme(&look.syntax);
        let mut h = match self.state.take() {
            Some((hs, ps)) => HighlightLines::from_state(theme, hs, ps),
            None => HighlightLines::new(syntax, theme),
        };
        let line = |h: &mut HighlightLines, line: &str, out: &mut String| {
            match h.highlight_line(line, ss).ok().and_then(|r| styled_line_to_highlighted_html(&r, IncludeBackground::No).ok()) {
                Some(s) => out.push_str(&s),
                None => out.push_str(&esc(line)),
            }
        };
        let (new, last) = code[self.done.len()..].split_at(code[self.done.len()..].rfind('\n').map_or(0, |i| i + 1));
        #[cfg(test)]
        {
            self.lines += LinesWithEndings::from(new).count() + LinesWithEndings::from(last).count();
        }
        for l in LinesWithEndings::from(new) {
            line(&mut h, l, &mut self.html);
        }
        self.done.push_str(new);
        let (hs, ps) = h.state();
        let mut out = self.html.clone();
        if !last.is_empty() {
            line(&mut HighlightLines::from_state(theme, hs.clone(), ps.clone()), last, &mut out);
        }
        self.state = Some((hs, ps));
        out.push_str("</pre>");
        out
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The code coloured line by line from its start, with no state kept: what `Highlighter` is
    /// compared with.
    pub fn coloured_from_the_start(code: &str, lang: &str, look: &Look) -> String {
        let mut out = format!("<pre style=\"margin-top:0; margin-bottom:0; white-space:pre-wrap; font-family:'{}'; color:{}\">", look.mono, look.text);
        let ss = syntaxes();
        let syntax = ss.find_syntax_by_token(lang).or_else(|| ss.find_syntax_by_token(&lang.to_ascii_lowercase()));
        match syntax.filter(|_| !lang.is_empty() && code.len() <= 200_000) {
            Some(syntax) => {
                let mut h = HighlightLines::new(syntax, theme(&look.syntax));
                for line in LinesWithEndings::from(code) {
                    match h.highlight_line(line, ss).ok().and_then(|r| styled_line_to_highlighted_html(&r, IncludeBackground::No).ok()) {
                        Some(s) => out.push_str(&s),
                        None => out.push_str(&esc(line)),
                    }
                }
            }
            None => out.push_str(&esc(code)),
        }
        out.push_str("</pre>");
        out
    }

    #[test]
    fn a_users_words_stay_as_typed_but_for_code() {
        let look = Look::default();
        let kinds = |t: &str| user_blocks(t, &look).iter().map(|b| b.kind).collect::<Vec<_>>();
        let b = user_blocks("Fix *this* & `a<b>`:\n\n```rust\nfn main() {}\n```\n\n# not a heading", &look);
        assert_eq!(b.iter().map(|b| b.kind).collect::<Vec<_>>(), [Kind::Text, Kind::Code, Kind::Text]);
        assert!(b[0].html.contains("*this* &amp; ") && b[0].html.contains("a&lt;b&gt;</code>"), "{}", b[0].html);
        assert_eq!((b[1].code.as_str(), b[1].lang.as_str()), ("fn main() {}", "rust"));
        assert!(b[2].html.contains("# not a heading"), "{}", b[2].html);
        // a fence that never closes, or closes with another mark, is words
        assert_eq!(kinds("```\nhalf"), [Kind::Text]);
        assert_eq!(kinds("```\nhalf\n~~~"), [Kind::Text]);
        assert_eq!(kinds("~~~\na\n~~~"), [Kind::Code]);
        assert!(kinds("  \n").is_empty());
    }

    /// Formulas come out of LaTeX as readable text, a display one on lines of its own; what isn't
    /// one, code and what can't be read stay as written.
    #[test]
    fn formulas_are_readable_text() {
        let html = |md: &str| {
            let made = blocks(md, false, &Look::default()).into_iter().map(|b| if b.kind == Kind::Code { format!("[{}]", b.code) } else { b.html });
            made.collect::<Vec<_>>().join("|").replace("<p style=\"margin-top:0; margin-bottom:0px\">", "<p>")
        };
        assert_eq!(html(r"So $x^2$ is **$\frac{a}{b}$**."), "<p>So x² is <b>a/b</b>.</p>");
        assert_eq!(html("Then\n$$ \\frac{18}{12} $$\nand on"), "<p>Then</p>|<p>18/12</p>|<p>and on</p>");
        assert_eq!(html(r"\[ \boxed{x = 4} \]"), "<p><b>x = 4</b></p>");
        assert_eq!(html(r"\[ a &= b < c \\ d &= e \]"), "<p>a = b &lt; c<br/>d = e</p>");
        // in a list: lines inside its item
        let h = html(r"- take \[ a = b \] then");
        assert!(h.contains("take<br/>a = b<br/>then</li>"), "{h}");
        let h = html("1. one\n   \\[ a = b \\]\n   two");
        assert!(h.contains("one<br/>a = b<br/>two</li>"), "{h}");
        // a bar in a table's formula doesn't end its cell
        let h = html("|a|b|\n|-|-|\n|$|x| = 1$|2|");
        assert!(h.contains("|x| = 1</td>"), "{h}");
        // unknown: as written, where Markdown would have eaten half of it
        assert_eq!(html(r"\[ \foo_a * b_c * d \]"), r"<p>\[ \foo_a * b_c * d \]</p>");
        assert_eq!(html("It costs $5 to $10."), "<p>It costs $5 to $10.</p>");
        assert_eq!(html("```\n$$x^2$$\n```"), "[$$x^2$$]");
        assert!(html("`$x^2$`").contains(">$x^2$</code>"));
    }

    #[test]
    fn code_blocks_split_the_text_and_the_rest_is_rich_text() {
        let b = blocks("Some **bold** and `code`.\n\n```rust\nfn main() {}\n```\n\nAfter.", false, &Look::default());
        assert_eq!(b.iter().map(|b| b.kind).collect::<Vec<_>>(), [Kind::Text, Kind::Code, Kind::Text]);
        assert!(b[0].html.contains("<b>bold</b>"), "{}", b[0].html);
        assert!(b[0].html.contains("<code style="), "{}", b[0].html);
        assert_eq!((b[1].lang.as_str(), b[1].code.as_str()), ("rust", "fn main() {}"));
        assert!(b[2].html.contains("After."));
    }

    /// Each row opens and closes its own tags.
    fn balanced(html: &str) {
        for t in ["ol", "ul", "li", "blockquote"] {
            assert_eq!(html.matches(&format!("<{t} ")).count() + html.matches(&format!("<{t}>")).count(), html.matches(&format!("</{t}>")).count(), "{t}: {html}");
        }
    }

    #[test]
    fn a_list_split_by_a_code_block_keeps_its_numbers() {
        let md = "1. **One.** Fine.\n2. **Two.** Like this:\n\n   ```rust\n   let x = 1;\n   ```\n\n3. **Three.** After.\n4. Four.";
        let b = blocks(md, false, &Look::default());
        assert_eq!(b.iter().map(|b| b.kind).collect::<Vec<_>>(), [Kind::Text, Kind::Code, Kind::Text]);
        b.iter().for_each(|b| balanced(&b.html));
        assert!(b[0].html.starts_with("<ol start=\"1\""), "{}", b[0].html);
        assert_eq!(b[1].code, "let x = 1;");
        assert!(b[2].html.starts_with("<ol start=\"3\""), "{}", b[2].html);
        assert_eq!(b[2].html.matches("<li ").count(), 2, "{}", b[2].html);
        assert!(b[2].html.contains("<b>Three.</b>"), "{}", b[2].html);
    }

    #[test]
    fn the_rest_of_a_split_item_has_no_number() {
        let md = "1. One:\n\n   ```\n   code\n   ```\n\n   more of one\n2. Two\n\n> quoted\n>\n> ```\n> q\n> ```\n>\n> - after";
        let b = blocks(md, false, &Look::default());
        assert_eq!(b.iter().map(|b| b.kind).collect::<Vec<_>>(), [Kind::Text, Kind::Code, Kind::Text, Kind::Text, Kind::Code, Kind::Text]);
        b.iter().for_each(|b| balanced(&b.html));
        let rest = &b[2].html;
        assert!(rest.starts_with("<ul style=\"list-style-type:none"), "{rest}");
        let (cont, next) = rest.split_once("</ul>").unwrap();
        assert!(cont.contains("more of one"), "{rest}");
        assert!(next.starts_with("<ol start=\"2\"") && next.contains("Two"), "{rest}");
        // a quote goes on after its code block, as a quote
        assert!(b[3].html.starts_with("<blockquote") && b[3].html.ends_with("</blockquote>"), "{}", b[3].html);
        assert!(b[5].html.starts_with("<blockquote") && b[5].html.contains("<ul ") && b[5].html.contains("after"), "{}", b[5].html);
    }

    #[test]
    fn a_code_block_still_streaming_shows_what_came() {
        let b = blocks("Here:\n\n```python\nprint(1)\nprint(", true, &Look::default());
        assert_eq!(b.len(), 2);
        assert_eq!(b[1].code, "print(1)\nprint(");
    }

    #[test]
    fn raw_html_and_images_never_reach_the_rich_text_as_tags() {
        let b = blocks("<img src=\"http://example.com/x.png\"> hi\n\n![cat](http://example.com/cat.png) <script>x</script>", false, &Look::default());
        let html: String = b.iter().map(|b| b.html.clone()).collect();
        assert!(!html.contains("<img"), "{html}");
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("[image: cat]</a>"), "{html}");
    }

    #[test]
    fn only_openable_links_become_links() {
        let b = blocks("[ok](https://example.com) and [no](javascript:alert(1)) and [file](file:///etc/passwd)", false, &Look::default());
        let h = &b[0].html;
        assert!(h.contains("<a href=\"https://example.com/\"") || h.contains("<a href=\"https://example.com\""), "{h}");
        assert!(!h.contains("javascript:"), "{h}");
        assert!(!h.contains("file:"), "{h}");
        assert_eq!(h.matches("<a ").count(), h.matches("</a>").count(), "{h}");
        assert_eq!(h.matches("<span>").count(), h.matches("</span>").count(), "{h}");
    }

    #[test]
    fn an_artifact_becomes_a_card() {
        let msg = "Here:\n\n<artifact id=\"t\" type=\"html\" title=\"Timer\">\n<p>hi</p>\n</artifact>\n\nDone.";
        let b = blocks(msg, false, &Look::default());
        assert_eq!(b.iter().map(|b| b.kind).collect::<Vec<_>>(), [Kind::Text, Kind::Artifact, Kind::Text]);
        assert_eq!((b[1].title.as_str(), b[1].lang.as_str(), b[1].state), ("Timer", "html", "done"));
        assert_eq!(b[1].code.trim(), "<p>hi</p>");
    }

    #[test]
    fn highlighting_colours_known_languages_and_escapes_everything() {
        let h = highlight("let x = \"<b>\";", "rust", &Look::default());
        assert!(h.contains("color:#"), "{h}");
        assert!(h.contains("&lt;b&gt;"), "{h}");
        let plain = highlight("<b>", "no-such-language", &Look::default());
        assert!(plain.contains("&lt;b&gt;") && !plain.contains("<b>"), "{plain}");
    }

    #[test]
    fn each_top_level_block_is_a_row_so_a_growing_reply_changes_only_its_last() {
        let md = "# Title\n\nFirst paragraph.\n\n- one\n- two\n\n  nested para\n\n> quote\n\n---\n\n| a |\n|---|\n| 1 |\n\nLast one is still gro";
        let b = blocks(md, true, &Look::default());
        let kinds: Vec<&str> = b.iter().map(|b| b.html.split(['>', ' ']).next().unwrap_or("")).collect();
        assert_eq!(kinds, ["<h1", "<p", "<ul", "<blockquote", "<hr/", "<table", "<p"], "{b:#?}");
        // a top-level block has no gap of its own; one inside a list keeps it
        assert!(b[1].html.contains("margin-bottom:0px"), "{}", b[1].html);
        assert!(b[2].html.contains("margin-bottom:10px\">nested para"), "{}", b[2].html);
        // more text only changes the last row
        let more = blocks(&format!("{md}wing."), true, &Look::default());
        assert_eq!(b.len(), more.len());
        assert!(b.iter().zip(&more).take(b.len() - 1).all(|(x, y)| x == y));
    }

    #[test]
    fn tables_keep_their_alignment() {
        let b = blocks("| a | b |\n|:--|--:|\n| 1 | 2 |\n", false, &Look::default());
        assert!(b[0].html.contains("<td align=\"left\">1</td><td align=\"right\">2</td>"), "{}", b[0].html);
    }
}
