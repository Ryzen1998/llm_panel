//! Artifact blocks: pages, small apps, charts, diagrams and documents a model writes in a tagged
//! block of its reply. The egui app no longer shows artifacts: its chats show such a block as code
//! ([`to_markdown`]). The Qt app shows each as a card that opens beside the chat. The block stays
//! in `Message::content` either way:
//!
//! ```text
//! <artifact id="pomodoro-timer" type="html" title="Pomodoro timer">
//! <!DOCTYPE html>…
//! </artifact>
//! ```
//!
//! An artifact's versions are its blocks with the same id along a chat's messages, in order
//! ([`index`]). Models didn't always write the block the same way, so [`split`] takes the
//! attributes in any order and quoting, `identifier` for `id` (none: the id is made from the
//! title), Claude's MIME types for `type` (or none: the kind is then guessed from the source), and
//! a code fence inside the block or around it. A block still being streamed parses too: while its
//! opening tag is unfinished it is [`State::Opening`], and until its closing tag arrives it is
//! [`State::Writing`].
use std::borrow::Cow;
use std::collections::HashMap;

/// What a block holds, which decides its code block's language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A complete web page (CSS and JavaScript inline).
    Html,
    /// One React component (JSX) with a default export.
    React,
    /// An SVG image.
    Svg,
    /// A Mermaid diagram.
    Mermaid,
    /// A Markdown document.
    Markdown,
}

impl Kind {
    /// The title of a block that has none.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Html => "HTML",
            Kind::React => "React",
            Kind::Svg => "SVG",
            Kind::Mermaid => "Diagram",
            Kind::Markdown => "Document",
        }
    }

    /// The name a block's `type` gives it, as the artifact rule teaches it (and the Qt app's pages
    /// know it by).
    pub fn key(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::React => "react",
            Kind::Svg => "svg",
            Kind::Mermaid => "mermaid",
            Kind::Markdown => "markdown",
        }
    }

    /// The language for highlighting the source in a code card, and for Markdown fences.
    pub fn code_lang(self) -> &'static str {
        match self {
            Kind::Html => "html",
            Kind::React => "jsx",
            Kind::Svg => "xml",
            Kind::Mermaid => "mermaid",
            Kind::Markdown => "markdown",
        }
    }

    /// The kind a `type` attribute names, if it names one.
    pub fn parse(s: &str) -> Option<Kind> {
        let t = s.trim().to_ascii_lowercase();
        let t = t.strip_prefix("application/vnd.ant.").unwrap_or(&t);
        Some(match t {
            "html" | "htm" | "text/html" | "web" | "webpage" | "page" | "app" | "game" | "website" => Kind::Html,
            "react" | "jsx" | "tsx" | "component" | "react-component" => Kind::React,
            "svg" | "image/svg+xml" | "image" => Kind::Svg,
            "mermaid" | "diagram" | "flowchart" => Kind::Mermaid,
            "markdown" | "md" | "text/markdown" | "document" | "doc" | "text" | "text/plain" => Kind::Markdown,
            _ => return None,
        })
    }

    /// A guess from the source, for a block without a usable `type`.
    pub fn sniff(source: &str) -> Kind {
        let t = source.trim_start();
        let head: String = t.chars().take(400).collect::<String>().to_ascii_lowercase();
        if head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg")) {
            Kind::Svg
        } else if head.starts_with("<!doctype") || head.starts_with("<html") || head.starts_with("<head") || head.starts_with("<body") {
            Kind::Html
        } else if is_mermaid(t) {
            Kind::Mermaid
        } else if t.contains("export default") || t.contains("import React") || t.contains("from 'react'") || t.contains("from \"react\"") {
            Kind::React
        } else if t.starts_with('<') {
            Kind::Html
        } else {
            Kind::Markdown
        }
    }
}

impl Kind {
    /// The kind to show `source` as when its tag says `self`: another only where the source can't
    /// be what the tag says (a whole web page called a React component, a component called a page).
    fn for_source(self, source: &str) -> Kind {
        let head: String = source.trim_start().chars().take(200).collect::<String>().to_ascii_lowercase();
        if head.starts_with("<!doctype html") || head.starts_with("<html") {
            return Kind::Html;
        }
        if self == Kind::Markdown {
            return self;
        }
        if head.starts_with("<svg") && self != Kind::Html {
            return Kind::Svg;
        }
        let module = head.starts_with("import ") || head.starts_with("export default") || head.starts_with("\"use client\"");
        if module && source.contains("export default") {
            return Kind::React;
        }
        if self != Kind::Mermaid && !source.contains("</") && is_mermaid(source.trim_start()) { Kind::Mermaid } else { self }
    }
}

/// How far a block has come in (only a reply still streaming has the first two for long).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// `<artifact …` without its `>` yet.
    Opening,
    /// The opening tag is complete, the closing tag hasn't come (yet: a stopped reply stays here).
    Writing,
    /// The whole block.
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Artifact {
    /// Blocks with the same id are versions of one artifact.
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub source: String,
    pub state: State,
}

/// A piece of a message: text to render as Markdown, or an artifact block.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Text(String),
    Art(Artifact),
}

/// A quick test before [`split`]: the text may hold an artifact block.
pub fn may_have(content: &str) -> bool {
    let b = content.as_bytes();
    b.windows(9).any(|w| w.eq_ignore_ascii_case(b"<artifact")) || b.windows(12).any(|w| w.eq_ignore_ascii_case(b"<antartifact"))
}

/// Splits a message into text and artifact blocks. `streaming` hides a tail that may be the start
/// of a block (`<arti…`), so it doesn't flash up as text.
pub fn split(content: &str, streaming: bool) -> Vec<Seg> {
    let mut segs = Vec::new();
    if !may_have(content) && !streaming {
        if !content.trim().is_empty() {
            segs.push(Seg::Text(content.to_string()));
        }
        return segs;
    }
    let mut text_start = 0;
    let mut pos = 0;
    let mut fence: Option<(u8, usize)> = None;
    while pos < content.len() {
        let line_end = content[pos..].find('\n').map_or(content.len(), |i| pos + i);
        let next = (line_end + 1).min(content.len());
        let line = &content[pos..line_end];
        let lead = line.len() - line.trim_start().len();
        if let Some((ch, len)) = fence {
            if is_fence_close(line, ch, len) {
                fence = None;
            }
            pos = next;
            continue;
        }
        let mut wrapped = None;
        if let Some((ch, len)) = fence_open(line) {
            // a fence whose first line is the block: the model fenced the whole block
            let after = &content[next..];
            let (after_line, complete) = match after.find('\n') {
                Some(i) => (&after[..i], true),
                None => (after, false),
            };
            let t = after_line.trim_start();
            if (is_open_tag_start(t) && !is_other_xml(t)) || (streaming && !complete && !t.is_empty() && is_partial_open(t)) {
                wrapped = Some((ch, len));
            } else if streaming && after.trim().is_empty() {
                // a fence just opened: its first line tells whether it holds a block
                push_text(&mut segs, &content[text_start..pos]);
                return segs;
            } else {
                fence = Some((ch, len));
                pos = next;
                continue;
            }
        }
        if wrapped.is_none() && !is_open_tag_start(line.trim_start()) {
            // a tag after words on its line ("Here it is: <artifact id=…>")
            if let Some(at) = tag_after_words(&content[pos..], line.len(), streaming) {
                if !is_only_marks(&line[..at]) {
                    push_text(&mut segs, &content[text_start..pos + at]);
                } else {
                    push_text(&mut segs, &content[text_start..pos]);
                }
                let (art, end) = parse_block(content, pos + at, streaming);
                segs.push(Seg::Art(art));
                text_start = end;
                pos = end;
                continue;
            }
        }
        let (tag_line, tag_pos) = match wrapped {
            Some(_) => {
                let l_end = content[next..].find('\n').map_or(content.len(), |i| next + i);
                let l = &content[next..l_end];
                (l, next + (l.len() - l.trim_start().len()))
            }
            None => (line, pos + lead),
        };
        if !is_open_tag_start(tag_line.trim_start()) || is_other_xml(tag_line.trim_start()) {
            if wrapped.is_some() {
                // only a partial tag after the fence (streaming): hide both
                push_text(&mut segs, &content[text_start..pos]);
                return segs;
            }
            pos = next;
            continue;
        }
        push_text(&mut segs, &content[text_start..pos]);
        let (art, end) = parse_block(content, tag_pos, streaming);
        segs.push(Seg::Art(art));
        let mut resume = end;
        if let Some((ch, len)) = wrapped {
            // drop the fence's closing line after the block
            let rest = &content[resume..];
            let mut skip = 0;
            for l in rest.split_inclusive('\n') {
                if l.trim().is_empty() {
                    skip += l.len();
                    continue;
                }
                if is_fence_close(l.trim_end_matches('\n'), ch, len) {
                    resume += skip + l.len();
                }
                break;
            }
        }
        text_start = resume;
        pos = resume;
    }
    let mut tail = &content[text_start.min(content.len())..];
    if streaming {
        // the last line may be the start of a block (or of a fence around one)
        let last_start = tail.rfind('\n').map_or(0, |i| i + 1);
        let last = tail[last_start..].trim_start();
        if !last.is_empty() && (is_partial_open(last) || fence_open(last).is_some() || last.chars().all(|c| c == '`' || c == '~')) {
            tail = &tail[..last_start];
        } else if fence.is_none()
            && let Some(i) = tail.rfind('<').filter(|&i| i > last_start)
            && OPEN_TAGS.iter().any(|t| tail.len() - i <= t.len() + 1 && starts_ci(&format!("{t} "), &tail[i..]))
            && tail[last_start..i].matches('`').count() % 2 == 0
        {
            // or of one after words
            tail = &tail[..i];
        }
    }
    push_text(&mut segs, tail);
    segs
}

fn push_text(segs: &mut Vec<Seg>, text: &str) {
    if !text.trim().is_empty() {
        segs.push(Seg::Text(text.to_string()));
    }
}


/// The ids of a chat's artifacts, each with the places of its versions (message, segment) in order.
pub fn index<'a>(messages: impl IntoIterator<Item = (usize, &'a [Seg])>) -> HashMap<String, Vec<(usize, usize)>> {
    let places = messages.into_iter().flat_map(|(mi, segs)| {
        segs.iter().enumerate().filter_map(move |(si, s)| match s {
            Seg::Art(a) => Some(((mi, si), a.id.as_str())),
            _ => None,
        })
    });
    index_by(places)
}

/// [`index`] for blocks a caller keeps its own way: each place a block with this id is at, in the
/// chat's order; the versions of each id, in order.
pub fn index_by<'a, P>(places: impl IntoIterator<Item = (P, &'a str)>) -> HashMap<String, Vec<P>> {
    let mut out: HashMap<String, Vec<P>> = HashMap::new();
    for (place, id) in places {
        out.entry(id.to_string()).or_default().push(place);
    }
    out
}

/// A reply as Markdown: each block becomes its title in bold and a fenced code block with the whole
/// source. A reply without blocks comes back as it is.
pub fn to_markdown(content: &str) -> Cow<'_, str> {
    if !may_have(content) {
        return Cow::Borrowed(content);
    }
    let mut out = String::new();
    for s in split(content, false) {
        match s {
            Seg::Text(t) => out.push_str(&t),
            Seg::Art(a) => {
                if !out.is_empty() && !out.ends_with("\n\n") {
                    out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
                }
                let unfinished = if a.state == State::Done { "" } else { " (unfinished)" };
                out.push_str(&format!("**{}**{unfinished}\n\n", a.title));
                let longest = a.source.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                let fence = "`".repeat((longest + 1).max(3));
                out.push_str(&format!("{fence}{}\n{}\n{fence}\n\n", a.kind.code_lang(), a.source));
            }
        }
    }
    Cow::Owned(out.trim_end().to_string())
}

// ---------------------------------------------------------------- the tag

const OPEN_TAGS: [&str; 2] = ["<artifact", "<antartifact"];
const CLOSE_TAGS: [&str; 2] = ["</artifact", "</antartifact"];

fn starts_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

/// The line starts an opening tag: `<artifact` then a space, `>` or `/`, or the end of the text.
fn is_open_tag_start(line: &str) -> bool {
    OPEN_TAGS.iter().any(|t| {
        starts_ci(line, t) && line[t.len()..].chars().next().is_none_or(|c| c.is_whitespace() || c == '>' || c == '/')
    })
}

/// The text is the start of an opening tag, cut off (`<`, `<art`, `<artifact`).
fn is_partial_open(s: &str) -> bool {
    OPEN_TAGS.iter().any(|t| s.len() <= t.len() && starts_ci(t, s)) || is_open_tag_start(s)
}

/// Where in its line (the first `line_len` bytes of `text`) an opening tag starts that comes after
/// words, list marks or bold: one with attributes and nothing after it on its line, outside
/// `code`. (A tag named in a sentence has words after it, or no attributes.)
fn tag_after_words(text: &str, line_len: usize, streaming: bool) -> Option<usize> {
    let line = &text[..line_len];
    let at = line.match_indices('<').map(|(i, _)| i).find(|&i| is_open_tag_start(&line[i..]) && line[i..].contains('='))?;
    if line[..at].matches('`').count() % 2 == 1 {
        return None;
    }
    let (attrs, end) = parse_open_tag(&text[at..]);
    if !attrs.iter().any(|(k, _)| matches!(k.as_str(), "id" | "identifier" | "type")) {
        return None;
    }
    match end {
        Some(end) => {
            let rest = text[at + end..].split('\n').next().unwrap_or("");
            // a whole reply that only names the tag has no block to close
            (is_only_marks(rest) && (streaming || find_close(&text[at + end..]).is_some())).then_some(at)
        }
        None => streaming.then_some(at),
    }
}

/// A line that starts with somebody else's `<artifact …>`, not a block's: `<artifact>x.jar</artifact>`
/// (Maven), `<artifact name="x" ext="jar"/>` (Ivy). A block's tag has an id, a type or a title, or
/// nothing at all and the source starting on the next line or with a tag of its own.
fn is_other_xml(line: &str) -> bool {
    let (attrs, end) = parse_open_tag(line);
    let Some(end) = end else { return false };
    if attrs.iter().any(|(k, _)| matches!(k.as_str(), "id" | "identifier" | "type" | "kind" | "title")) {
        return false;
    }
    let rest = line[end..].trim();
    !attrs.is_empty() || !(rest.is_empty() || rest.starts_with('<') || rest.starts_with(['*', '_']))
}

/// Nothing but the marks of bold, a list, a heading or a quote.
fn is_only_marks(s: &str) -> bool {
    s.chars().all(|c| c.is_whitespace() || matches!(c, '*' | '_' | '-' | '+' | '#' | '>'))
}

fn fence_open(line: &str) -> Option<(u8, usize)> {
    let t = line.trim_start();
    if line.len() - t.len() > 3 {
        return None;
    }
    let ch = *t.as_bytes().first()?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let len = t.bytes().take_while(|&b| b == ch).count();
    // a backtick fence's info string can't hold a backtick
    (len >= 3 && !(ch == b'`' && t[len..].contains('`'))).then_some((ch, len))
}

fn is_fence_close(line: &str, ch: u8, len: usize) -> bool {
    let t = line.trim();
    t.len() >= len && t.bytes().all(|b| b == ch) && line.len() - line.trim_start().len() <= 3
}

/// Parses the block whose opening tag starts at `at`; returns it and where the text after it starts.
fn parse_block(content: &str, at: usize, streaming: bool) -> (Artifact, usize) {
    let (attrs, tag_end) = parse_open_tag(&content[at..]);
    let attr = |names: &[&str]| attrs.iter().find(|(k, _)| names.contains(&k.as_str())).map(|(_, v)| v.trim().to_string());
    let Some(tag_end) = tag_end else {
        // the opening tag isn't finished: what it has so far
        let kind = attr(&["type"]).and_then(|t| Kind::parse(&t)).unwrap_or(Kind::Html);
        let title = attr(&["title"]).filter(|t| !t.is_empty()).unwrap_or_default();
        let id = attr(&["id", "identifier"]).unwrap_or_default();
        let art = Artifact { id, kind, title, source: String::new(), state: State::Opening };
        return (art, content.len());
    };
    let self_closing = content[at..at + tag_end].trim_end_matches('>').trim_end().ends_with('/');
    let mut body_start = at + tag_end;
    // the end of bold around the tag
    let marks = content[body_start..].len() - content[body_start..].trim_start_matches(['*', '_']).len();
    if marks > 0 && content[body_start + marks..].split('\n').next().is_some_and(|l| l.trim().is_empty()) {
        body_start += marks;
    }
    if content[body_start..].starts_with("\r\n") {
        body_start += 2;
    } else if content[body_start..].starts_with('\n') {
        body_start += 1;
    }
    let named = attr(&["type", "kind"]).and_then(|t| Kind::parse(&t));
    let next = next_block(&content[body_start..]).filter(|_| named != Some(Kind::Markdown));
    let (body, state, end) = if self_closing {
        ("", State::Done, at + tag_end)
    } else {
        match find_close(&content[body_start..]).filter(|(s, _)| next.is_none_or(|n| *s < n)) {
            Some((s, e)) => (&content[body_start..body_start + s], State::Done, body_start + e),
            // no closing tag before the next block, or before the reply's end though the page or
            // the image is whole: it ends where its own last tag does, and what follows is text
            None if next.is_some() => {
                let all = &content[body_start..body_start + next.unwrap_or(0)];
                let end = own_end(all).unwrap_or(all.len());
                (&all[..end], State::Done, body_start + end)
            }
            None if !streaming && own_end(&content[body_start..]).is_some() => {
                let end = own_end(&content[body_start..]).unwrap_or(0);
                (&content[body_start..body_start + end], State::Done, body_start + end)
            }
            None => {
                let mut body = &content[body_start..];
                if streaming {
                    // a closing tag cut off at the end of what has come so far
                    if let Some(i) = body.rfind('<') {
                        let t = &body[i..];
                        if CLOSE_TAGS.iter().any(|c| t.len() <= c.len() + 1 && starts_ci(&format!("{c}>"), t)) {
                            body = &body[..i];
                        }
                    }
                }
                (body, State::Writing, content.len())
            }
        }
    };
    let source = clean_body(body, state == State::Done || !streaming, named);
    let kind = named.map_or_else(|| Kind::sniff(&source), |k| k.for_source(&source));
    let title = attr(&["title", "name"])
        .filter(|t| !t.is_empty())
        .or_else(|| guess_title(kind, &source))
        .unwrap_or_else(|| kind.label().to_string());
    let id = attr(&["id", "identifier"])
        .map(|i| i.trim().to_string())
        .filter(|i| !i.is_empty())
        .unwrap_or_else(|| slug(&title));
    // the rest of the closing tag's line goes with the block when it's blank
    let mut end = end;
    if state == State::Done {
        let rest = &content[end..];
        let line = rest.split('\n').next().unwrap_or("");
        if line.trim().is_empty() {
            end = (end + line.len() + 1).min(content.len());
        }
    }
    (Artifact { id, kind, title, source, state }, end)
}

/// `Pomodoro Timer!` → `pomodoro-timer`.
fn slug(title: &str) -> String {
    let mut s = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            s.push(c);
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() { "artifact".into() } else { s }
}

/// The attributes of an opening tag (`tag` starts at `<artifact`), and the length of the tag up to
/// and including its `>` (`None` while it isn't there yet). An attribute whose value is cut off
/// is left out.
fn parse_open_tag(tag: &str) -> (Vec<(String, String)>, Option<usize>) {
    let b = tag.as_bytes();
    let name_len = OPEN_TAGS.iter().find(|t| starts_ci(tag, t)).map_or(0, |t| t.len());
    let mut i = name_len;
    let mut attrs = Vec::new();
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            return (attrs, None);
        }
        if b[i] == b'>' {
            return (attrs, Some(i + 1));
        }
        if b[i] == b'/' {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'>' && b[i] != b'/' {
            i += 1;
        }
        let name = tag[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            return (attrs, None);
        }
        if b[i] != b'=' {
            if !name.is_empty() {
                attrs.push((name, String::new()));
            } else {
                i += 1; // a stray character
            }
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            return (attrs, None);
        }
        let value = if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            match value_end(&tag[i + 1..], q) {
                Some((n, closed)) => {
                    let v = &tag[i + 1..i + 1 + n];
                    i += n + 1 + usize::from(closed);
                    v
                }
                None => return (attrs, None),
            }
        } else {
            let s = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                i += 1;
            }
            if i >= b.len() {
                return (attrs, None);
            }
            &tag[s..i]
        };
        attrs.push((name, decode_entities(value)));
    }
}

/// Where a quoted value ends, and whether its quote is there. `s` starts after the opening quote.
/// The closing one is followed by the tag's end or another attribute (`title="The "best" timer"`
/// has quotes of its own), and a value whose quote was forgotten ends with the tag on its line.
fn value_end(s: &str, quote: u8) -> Option<(usize, bool)> {
    let line = s.find('\n').unwrap_or(s.len());
    let quotes = || s[..line].bytes().enumerate().filter(|(_, c)| *c == quote).map(|(i, _)| i);
    let ends = |i: &usize| {
        let rest = s[i + 1..].trim_start();
        let name = rest.bytes().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b':')).count();
        rest.starts_with('>') || rest.starts_with("/>") || (name > 0 && rest[name..].trim_start().starts_with('='))
    };
    if let Some(i) = quotes().find(ends).or_else(|| quotes().next()) {
        return Some((i, true));
    }
    if line == s.len() {
        return None; // still coming in
    }
    match s[..line].rfind('>') {
        Some(i) => Some((i, false)),
        // a value over several lines
        None => s.bytes().position(|c| c == quote).map(|i| (i, true)),
    }
}

/// Where the next block starts in `body`, when a line of it is an opening tag with an id and a
/// type: the model went on without closing this one.
fn next_block(body: &str) -> Option<usize> {
    let mut at = 0;
    for l in body.split_inclusive('\n') {
        if is_open_tag_start(l.trim_start()) {
            let from = at + l.len() - l.trim_start().len();
            let (attrs, end) = parse_open_tag(&body[from..]);
            let has = |n: &[&str]| attrs.iter().any(|(k, _)| n.contains(&k.as_str()));
            if end.is_some() && has(&["id", "identifier"]) && has(&["type"]) {
                return Some(from);
            }
        }
        at += l.len();
    }
    None
}

/// The end of a whole web page or image in `body` (its last `</html>` or `</svg>`).
fn own_end(body: &str) -> Option<usize> {
    let lower = body.to_ascii_lowercase();
    let head = lower.trim_start();
    let head = head.strip_prefix("```").map_or(head, |h| h.split_once('\n').map_or("", |(_, r)| r.trim_start()));
    let tag = if head.starts_with("<svg") || head.starts_with("<?xml") {
        "</svg>"
    } else if head.starts_with("<!doctype") || head.starts_with("<html") {
        "</html>"
    } else {
        return None;
    };
    let mut end = lower.rfind(tag)? + tag.len();
    // and the closing line of a fence around it
    let rest = &body[end..];
    let line = rest.trim_start().split('\n').next().unwrap_or("");
    if is_fence_close(line, b'`', 3) {
        end = body.len() - rest.trim_start().len() + line.len();
    }
    Some(end)
}

/// Where the closing tag starts and ends in `body` (case-insensitive, `>` may be missing at the
/// end). One with a quote right after it is a string in the source's own code, unless it's the only one.
fn find_close(body: &str) -> Option<(usize, usize)> {
    let lower = body.to_ascii_lowercase();
    let quoted = |after: usize| lower[after..].trim_start_matches('>').starts_with(['"', '\'', '`']);
    let mut best: Option<(usize, usize)> = None;
    for t in CLOSE_TAGS {
        let first = lower.find(t);
        if let Some(s) = lower.match_indices(t).map(|(i, _)| i).find(|i| !quoted(i + t.len())).or(first) {
            let after = s + t.len();
            let end = match lower[after..].find('>') {
                Some(n) if lower[after..after + n].trim().is_empty() => after + n + 1,
                _ => after,
            };
            if best.is_none_or(|(b, _)| s < b) {
                best = Some((s, end));
            }
        }
    }
    best
}

/// The source without blank lines around it and without a code fence around it. `kind`: what its
/// tag calls it.
fn clean_body(body: &str, finished: bool, kind: Option<Kind>) -> String {
    let mut lines: Vec<&str> = body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    if let Some((ch, len)) = lines.first().and_then(|l| fence_open(l)) {
        let info = lines[0].trim().trim_start_matches(ch as char).trim().to_ascii_lowercase();
        // a document fenced as one: its own code blocks close before its last line does
        let document = matches!(info.as_str(), "markdown" | "md") && lines.len() > 1 && lines.last().is_some_and(|l| is_fence_close(l, ch, len));
        // only a document can start with a code block of its own: any other source is what's in it
        let code = kind.is_some_and(|k| k != Kind::Markdown);
        // a fence around the whole source goes; one that closes earlier is the source's own
        match lines.iter().skip(1).position(|l| is_fence_close(l, ch, len)) {
            Some(i) if i + 2 == lines.len() => {
                lines.pop();
                lines.remove(0);
            }
            None => {
                lines.remove(0);
            }
            Some(_) if document => {
                lines.pop();
                lines.remove(0);
            }
            Some(i) if code => {
                lines.truncate(i + 1);
                lines.remove(0);
            }
            Some(_) => {}
        }
    } else if finished {
        // a closing fence without its opening line (the model opened it before the tag)
        let fences = lines.iter().filter(|l| fence_open(l).is_some()).count();
        if fences % 2 == 1 && lines.last().is_some_and(|l| is_fence_close(l, b'`', 3) || is_fence_close(l, b'~', 3)) {
            lines.pop();
        }
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// A title from the source: an HTML page's `<title>`, an SVG's `<title>`, a document's first heading.
fn guess_title(kind: Kind, source: &str) -> Option<String> {
    let t = match kind {
        Kind::Html | Kind::Svg => {
            let lower = source.to_ascii_lowercase();
            let s = lower.find("<title")?;
            let open_end = s + lower[s..].find('>')? + 1;
            let close = open_end + lower[open_end..].find("</title")?;
            decode_entities(source[open_end..close].trim())
        }
        Kind::Markdown => source.lines().find_map(|l| l.trim_start().strip_prefix('#').map(|h| h.trim_start_matches('#').trim().to_string()))?,
        Kind::Mermaid => source.lines().find_map(|l| l.trim().strip_prefix("title").map(|t| t.trim_start_matches(':').trim().to_string()))?,
        Kind::React => return None,
    };
    let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty()).then(|| t.chars().take(80).collect())
}

/// The kind of a code block that is a whole web page, SVG image or diagram from its first word to its
/// last, going by its fence's language too; `None` for a piece of one and for all other code.
pub fn whole(source: &str, lang: &str) -> Option<Kind> {
    let t = source.trim();
    let lang = lang.trim().to_ascii_lowercase();
    if lang == "mermaid" || lang == "mmd" {
        return is_mermaid(t).then_some(Kind::Mermaid);
    }
    if !matches!(lang.as_str(), "" | "html" | "htm" | "xhtml" | "svg" | "xml" | "text" | "txt" | "plaintext") || !t.starts_with('<') {
        return None;
    }
    let head: String = t.chars().take(1000).collect::<String>().to_ascii_lowercase();
    let mut from = t.len().saturating_sub(200);
    while !t.is_char_boundary(from) {
        from -= 1;
    }
    let mut tail = t[from..].to_ascii_lowercase();
    // (a comment may stand before the first tag and after the last)
    while tail.ends_with("-->")
        && let Some(i) = tail.rfind("<!--")
    {
        tail.truncate(i);
        tail.truncate(tail.trim_end().len());
    }
    let mut h = head.as_str();
    loop {
        let end = if h.starts_with("<!--") { "-->" } else if h.starts_with("<?xml") || h.starts_with("<!doctype svg") { ">" } else { break };
        h = h.split_once(end)?.1.trim_start();
    }
    if (h.starts_with("<!doctype html") || h.starts_with("<html")) && tail.ends_with("</html>") {
        Some(Kind::Html)
    } else if h.starts_with("<svg") && tail.ends_with("</svg>") {
        Some(Kind::Svg)
    } else {
        None
    }
}

/// The title a page, picture or diagram gives itself, on one line.
pub fn title_in(source: &str, kind: Kind) -> Option<String> {
    let text = if kind == Kind::Mermaid {
        let mut lines = source.trim_start().lines();
        if lines.next()?.trim() != "---" {
            return None;
        }
        lines.take_while(|l| l.trim() != "---").find_map(|l| l.strip_prefix("title:"))?.trim().trim_matches(['"', '\'']).to_string()
    } else {
        // (byte for byte as long as the source, so the places are the same)
        let low = source.to_ascii_lowercase();
        let at = low.match_indices("<title").map(|(i, _)| i).find(|i| low[i + 6..].starts_with(['>', ' ', '\n']))?;
        let from = at + low[at..].find('>')? + 1;
        let to = from + low[from..].find("</title")?;
        source[from..to].replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " ").replace("&amp;", "&")
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = text.chars().take(80).collect();
    let plain = matches!(text.to_ascii_lowercase().as_str(), "" | "document" | "untitled" | "untitled document" | "title" | "page title" | "html" | "test");
    (!plain).then_some(text)
}

/// The source starts like a Mermaid diagram (after any front matter and `%%` lines).
fn is_mermaid(source: &str) -> bool {
    const STARTS: [&str; 27] = [
        "graph", "flowchart", "sequencediagram", "classdiagram", "statediagram", "erdiagram", "gantt", "pie", "journey",
        "mindmap", "timeline", "gitgraph", "quadrantchart", "requirementdiagram", "sankey", "xychart", "block",
        "packet", "architecture", "kanban", "radar", "treemap", "c4context", "c4container", "c4component", "zenuml",
        "venn",
    ];
    let mut lines = source.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("%%"));
    let mut first = lines.next().unwrap_or("");
    if first == "---" {
        // front matter (`title:`, `config:`)
        for l in lines.by_ref() {
            if l == "---" {
                break;
            }
        }
        first = lines.next().unwrap_or("");
    }
    let word = first.split(|c: char| c.is_whitespace() || c == ';' || c == ':').next().unwrap_or("").to_ascii_lowercase();
    let word = word.split('-').next().unwrap_or("");
    STARTS.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arts(segs: &[Seg]) -> Vec<&Artifact> {
        segs.iter().filter_map(|s| if let Seg::Art(a) = s { Some(a) } else { None }).collect()
    }

    const PAGE: &str = "<!DOCTYPE html>\n<html><head><title>Timer</title></head>\n<body>hi</body></html>";

    #[test]
    fn plain_text_is_one_segment() {
        assert_eq!(split("Hello **there**.", false), vec![Seg::Text("Hello **there**.".into())]);
        assert!(split("  \n", false).is_empty());
    }

    #[test]
    fn a_block_between_text() {
        let msg = format!("Here it is:\n\n<artifact id=\"timer\" type=\"html\" title=\"Pomodoro timer\">\n{PAGE}\n</artifact>\n\nEnjoy!");
        let segs = split(&msg, false);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0], Seg::Text("Here it is:\n\n".into()));
        let Seg::Art(a) = &segs[1] else { panic!() };
        assert_eq!((a.id.as_str(), a.kind, a.title.as_str(), a.state), ("timer", Kind::Html, "Pomodoro timer", State::Done));
        assert_eq!(a.source, PAGE);
        assert_eq!(segs[2], Seg::Text("\nEnjoy!".into()));
    }

    #[test]
    fn attributes_in_any_order_and_quoting() {
        let msg = "<artifact title='Tom &amp; Jerry' type=\"application/vnd.ant.react\" identifier=cats>\nexport default function A() { return <b/> }\n</artifact>";
        let segs = split(msg, false);
        let a = arts(&segs)[0];
        assert_eq!((a.id.as_str(), a.kind, a.title.as_str()), ("cats", Kind::React, "Tom & Jerry"));
        // Claude's own tag name, upper case, and MIME types
        let msg = "<antArtifact identifier=\"d\" type=\"image/svg+xml\" title=\"Dot\">\n<svg></svg>\n</antArtifact>";
        let a = split(msg, false).into_iter().next().unwrap();
        assert!(matches!(a, Seg::Art(Artifact { kind: Kind::Svg, state: State::Done, .. })));
        let msg = "<ARTIFACT ID=\"x\" TYPE=\"MERMAID\">\ngraph TD; A-->B\n</ARTIFACT>";
        let a = arts(&split(msg, false))[0].clone();
        assert_eq!((a.id.as_str(), a.kind), ("x", Kind::Mermaid));
    }

    #[test]
    fn missing_attributes_are_guessed() {
        let a = arts(&split(&format!("<artifact>\n{PAGE}\n</artifact>"), false))[0].clone();
        assert_eq!((a.kind, a.title.as_str(), a.id.as_str()), (Kind::Html, "Timer", "timer"));
        let a = arts(&split("<artifact title=\"Flow!\">\nflowchart LR\n  a --> b\n</artifact>", false))[0].clone();
        assert_eq!((a.kind, a.title.as_str(), a.id.as_str()), (Kind::Mermaid, "Flow!", "flow"));
        let a = arts(&split("<artifact>\n# Plan\n\nSteps.\n</artifact>", false))[0].clone();
        assert_eq!((a.kind, a.title.as_str()), (Kind::Markdown, "Plan"));
        let a = arts(&split("<artifact type=\"python\">\nimport React from 'react'\nexport default () => null\n</artifact>", false))[0].clone();
        assert_eq!(a.kind, Kind::React);
    }

    #[test]
    fn only_a_tag_at_the_start_of_a_line_counts() {
        let msg = "Write it in an <artifact> block, or <artifactual> things.";
        assert_eq!(split(msg, false), vec![Seg::Text(msg.into())]);
        let msg = "  <artifact id=\"a\">\n<svg/>\n</artifact>";
        assert_eq!(arts(&split(msg, false)).len(), 1);
    }

    #[test]
    fn a_tag_inside_a_code_block_is_an_example() {
        let msg = "The format:\n\n```\nSome text first\n<artifact id=\"x\" type=\"html\">\n...\n</artifact>\n```\n";
        assert_eq!(split(msg, false), vec![Seg::Text(msg.into())]);
    }

    #[test]
    fn fences_inside_and_around_the_block_go() {
        let msg = format!("<artifact id=\"p\" type=\"html\" title=\"P\">\n```html\n{PAGE}\n```\n</artifact>");
        assert_eq!(arts(&split(&msg, false))[0].source, PAGE);
        let msg = format!("Sure.\n```xml\n<artifact id=\"p\" type=\"html\" title=\"P\">\n{PAGE}\n</artifact>\n```\nDone.");
        let segs = split(&msg, false);
        assert_eq!(segs.len(), 3, "{segs:?}");
        assert_eq!(segs[0], Seg::Text("Sure.\n".into()));
        assert_eq!(arts(&segs)[0].source, PAGE);
        assert_eq!(segs[2], Seg::Text("Done.".into()));
        // the fence closed inside the block
        let msg = format!("<artifact id=\"p\" type=\"html\">\n{PAGE}\n```\n</artifact>");
        assert_eq!(arts(&split(&msg, false))[0].source, PAGE);
    }

    #[test]
    fn half_streamed_blocks() {
        // the start of a tag isn't shown as text while streaming
        assert_eq!(split("Here:\n<arti", true), vec![Seg::Text("Here:\n".into())]);
        assert_eq!(split("Here:\n<", true), vec![Seg::Text("Here:\n".into())]);
        assert_eq!(split("Here:\n```", true), vec![Seg::Text("Here:\n".into())]);
        // …but it is once the reply is over
        assert_eq!(split("Here:\n<arti", false), vec![Seg::Text("Here:\n<arti".into())]);
        // an unfinished opening tag: only the finished attributes
        let segs = split("Here:\n<artifact id=\"pomodoro\" type=\"html\" title=\"Pomo", true);
        assert_eq!(segs[0], Seg::Text("Here:\n".into()));
        let a = arts(&segs)[0];
        assert_eq!((a.id.as_str(), a.kind, a.title.as_str(), a.state), ("pomodoro", Kind::Html, "", State::Opening));
        // the body streaming in, with a closing tag cut off
        let segs = split("<artifact id=\"t\" type=\"html\" title=\"T\">\n<!DOCTYPE html>\n<p>one</p>\n</arti", true);
        let a = arts(&segs)[0];
        assert_eq!((a.state, a.source.as_str()), (State::Writing, "<!DOCTYPE html>\n<p>one</p>"));
        // a fence opened before the tag, tag not there yet
        assert_eq!(split("Sure.\n```html\n<artif", true), vec![Seg::Text("Sure.\n".into())]);
        // a stopped reply keeps an unfinished block
        let a = arts(&split("<artifact id=\"t\" type=\"svg\">\n<svg>", false))[0].clone();
        assert_eq!((a.state, a.source.as_str()), (State::Writing, "<svg>"));
    }

    #[test]
    fn two_blocks_in_one_reply() {
        let msg = "<artifact id=\"a\" type=\"svg\" title=\"A\">\n<svg/>\n</artifact>\nand\n<artifact id=\"b\" type=\"markdown\" title=\"B\">\n# B\n</artifact>";
        let segs = split(msg, false);
        assert_eq!(segs.len(), 3);
        assert_eq!(arts(&segs).iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), ["A", "B"]);
        assert_eq!(arts(&segs).iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(segs[1], Seg::Text("and\n".into()));
    }

    #[test]
    fn versions_follow_the_messages() {
        let v1 = split("<artifact id=\"t\" type=\"html\" title=\"T\">\n<p>1</p>\n</artifact>", false);
        let other = split("<artifact id=\"o\" type=\"svg\" title=\"O\">\n<svg/>\n</artifact>", false);
        let v2 = split("Changed it.\n<artifact id=\"t\" type=\"html\" title=\"T\">\n<p>2</p>\n</artifact>", false);
        let idx = index([(1, v1.as_slice()), (3, other.as_slice()), (5, v2.as_slice())]);
        assert_eq!(idx["t"], vec![(1, 0), (5, 1)]);
        assert_eq!(idx["o"], vec![(3, 0)]);
        // the same for places a caller keeps itself
        let rows = index_by([(10, "t"), (11, "o"), (14, "t")]);
        assert_eq!((rows["t"].as_slice(), rows["o"].as_slice()), ([10, 14].as_slice(), [11].as_slice()));
        assert_eq!([Kind::Html, Kind::React, Kind::Svg, Kind::Mermaid, Kind::Markdown].map(Kind::key), ["html", "react", "svg", "mermaid", "markdown"]);
    }

    #[test]
    fn markdown_keeps_the_source() {
        let msg = "Here:\n<artifact id=\"t\" type=\"markdown\" title=\"Notes\">\n# Notes\n```js\nx()\n```\n</artifact>\nBye.";
        assert_eq!(to_markdown(msg), "Here:\n\n**Notes**\n\n````markdown\n# Notes\n```js\nx()\n```\n````\n\nBye.");
        assert!(matches!(to_markdown("plain"), Cow::Borrowed("plain")));
        // a stopped reply's block, and an example inside a code block (left as it is)
        assert_eq!(to_markdown("<artifact type=\"svg\" title=\"Dot\">\n<svg>"), "**Dot** (unfinished)\n\n```xml\n<svg>\n```");
        let example = "The format:\n\n```\nSome text first\n<artifact id=\"x\" type=\"html\">\n...\n</artifact>\n```";
        assert_eq!(to_markdown(example), example);
    }

    /// Text as `T:…`, a block as `id kind state|title|source`.
    fn told(msg: &str, streaming: bool) -> Vec<String> {
        split(msg, streaming)
            .iter()
            .map(|s| match s {
                Seg::Text(t) => format!("T:{}", t.trim()),
                Seg::Art(a) => format!("{} {} {:?}|{}|{}", a.id, a.kind.key(), a.state, a.title, a.source),
            })
            .collect()
    }

    #[test]
    fn a_tag_after_words_on_its_line_is_a_block_and_one_in_a_sentence_is_not() {
        let block = format!("t html Done|T|{PAGE}");
        for (before, text) in [("Here it is: ", Some("T:Here it is:")), ("- ", None), ("1. The page: ", Some("T:1. The page:"))] {
            let got = told(&format!("{before}<artifact id=\"t\" type=\"html\" title=\"T\">\n{PAGE}\n</artifact>\nBye"), false);
            let want: Vec<String> = text.into_iter().map(String::from).chain([block.clone(), "T:Bye".into()]).collect();
            assert_eq!(got, want, "{before}");
        }
        assert_eq!(told(&format!("**<artifact id=\"t\" type=\"html\" title=\"T\">**\n{PAGE}\n</artifact>"), false), [block]);
        // named in a sentence, or in code
        for s in ["Put it in <artifact id=\"x\" type=\"html\"> and close it.", "Write `<artifact id=\"x\" type=\"html\">`", "a < b, and 1 <artifact"] {
            assert_eq!(split(s, false), [Seg::Text(s.into())], "{s}");
        }
        // coming in: never seen as text
        assert_eq!(told("Here: <arti", true), ["T:Here:"]);
        assert_eq!(told("Here: <artifact ", true), ["T:Here:"]);
        assert_eq!(told("Here: <artifact id=\"t\" ty", true), ["T:Here:", "t html Opening||"]);
        assert_eq!(told("if a < b", true), ["T:if a < b"]);
    }

    /// Replies as a local model writes them (`tests/artifact-replies/`): each good one has just
    /// the blocks named here, no bad one has any.
    #[test]
    fn replies_as_models_write_them() {
        let good = [
            ("plain", "timer html Done"),
            ("after-words", "timer html Done"),
            ("numbered-list", "timer html Done"),
            ("fenced-whole", "timer html Done"),
            ("fenced-inside", "timer html Done"),
            ("title-quote-lost", "timer html Done"),
            ("title-quotes", "timer html Done"),
            ("never-closed", "timer html Done"),
            ("two-first-not-closed", "timer html Done, logo svg Done"),
            ("wrong-kind", "timer html Done"),
            ("document-with-code", "guide markdown Done"),
            ("document-about-artifacts", "guide markdown Done"),
            ("cut-off", "timer html Writing"),
        ];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/artifact-replies");
        let mut seen = 0;
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let name = f.file_name().to_string_lossy().trim_end_matches(".md").to_string();
            let reply = std::fs::read_to_string(f.path()).unwrap();
            let segs = split(&reply, false);
            let got: Vec<String> = arts(&segs).iter().map(|a| format!("{} {} {:?}", a.id, a.kind.key(), a.state)).collect();
            let want = match name.strip_prefix("good-") {
                Some(n) => good.iter().find(|g| g.0 == n).unwrap_or_else(|| panic!("{name} isn't listed")).1,
                None => "",
            };
            assert_eq!(got.join(", "), want, "{name}");
            for a in arts(&segs).iter().filter(|a| a.state == State::Done && a.kind == Kind::Html) {
                assert!(a.source.starts_with("<!DOCTYPE") && a.source.ends_with("</html>"), "{name}: {}", a.source);
            }
            for s in &segs {
                if let Seg::Text(t) = s
                    && want != ""
                {
                    assert!(!t.contains("<html") && !t.contains("artifact"), "{name}: {t}");
                }
            }
            seen += 1;
        }
        assert_eq!(seen, good.len() + 7);
    }

    #[test]
    fn a_title_with_quotes_in_it_or_one_missing_keeps_the_page_whole() {
        let t = |attrs: &str| told(&format!("<artifact {attrs}>\n{PAGE}\n</artifact>"), false);
        assert_eq!(t("id=\"t\" type=\"html\" title=\"Timer"), [format!("t html Done|Timer|{PAGE}")]);
        assert_eq!(t("id=\"t\" title=\"The \"best\" timer\" type=\"html\""), [format!("t html Done|The \"best\" timer|{PAGE}")]);
        assert_eq!(t("title='Sam's timer' id='t' type='html'"), [format!("t html Done|Sam's timer|{PAGE}")]);
        assert_eq!(t("id=\"t\" type=\"html\" title=\"a > b\""), [format!("t html Done|a > b|{PAGE}")]);
    }

    #[test]
    fn a_block_never_closed_ends_with_its_page_or_the_next_block() {
        let open = "<artifact id=\"t\" type=\"html\" title=\"T\">";
        let done = format!("t html Done|T|{PAGE}");
        assert_eq!(told(&format!("{open}\n{PAGE}\n\nIt counts down."), false), [done.clone(), "T:It counts down.".into()]);
        assert_eq!(told(&format!("{open}\n```html\n{PAGE}\n```\nIt counts down."), false), [done.clone(), "T:It counts down.".into()]);
        let two = format!("{open}\n{PAGE}\n\nAnd:\n<artifact id=\"u\" type=\"svg\" title=\"U\">\n<svg/>\n</artifact>");
        for streaming in [false, true] {
            assert_eq!(told(&two, streaming), [done.clone(), "T:And:".into(), "u svg Done|U|<svg/>".into()]);
        }
        // one cut off stays unfinished
        assert_eq!(told(&format!("{open}\n<!DOCTYPE html>\n<p>x"), false), ["t html Writing|T|<!DOCTYPE html>\n<p>x"]);
        // the closing tag as a string in the page's own code
        let s = "<script>const s = \"</artifact>\";</script>\n<p>x</p>";
        assert_eq!(told(&format!("{open}\n{s}\n</artifact>"), false), [format!("t html Done|T|{s}")]);
    }

    #[test]
    fn a_source_that_cant_be_what_its_tag_says_is_shown_as_what_it_is() {
        let kind = |ty: &str, src: &str| arts(&split(&format!("<artifact id=\"t\" type=\"{ty}\">\n{src}\n</artifact>"), false))[0].kind;
        let jsx = "import React from 'react';\nexport default function A() { return <b>x</b>; }";
        assert_eq!(kind("react", PAGE), Kind::Html);
        assert_eq!(kind("mermaid", PAGE), Kind::Html);
        assert_eq!(kind("html", jsx), Kind::React);
        assert_eq!(kind("html", "graph TD\n A-->B"), Kind::Mermaid);
        assert_eq!(kind("react", "<svg xmlns=\"x\"></svg>"), Kind::Svg);
        // what can be is left alone
        assert_eq!(kind("html", "<svg></svg>"), Kind::Html);
        assert_eq!(kind("html", "<div>graph</div>"), Kind::Html);
        assert_eq!(kind("markdown", "import x\n\nexport default y"), Kind::Markdown);
        assert_eq!(kind("react", "const App = () => <b>x</b>;"), Kind::React);
    }

    #[test]
    fn a_fence_that_isnt_the_sources_own_goes() {
        let src = |ty: &str, body: &str| arts(&split(&format!("<artifact id=\"t\" type=\"{ty}\">\n{body}\n</artifact>"), false))[0].source.clone();
        assert_eq!(src("markdown", "```markdown\n# Doc\n\n```js\nx()\n```\n\nEnd\n```"), "# Doc\n\n```js\nx()\n```\n\nEnd");
        assert_eq!(src("html", &format!("```html\n{PAGE}\n```\n\nIt works offline.")), PAGE);
        // a document's own first code block stays
        let doc = "```sh\nmake\n```\n\nThen run it.";
        assert_eq!(src("markdown", doc), doc);
    }

    #[test]
    fn mermaid_is_recognised_after_front_matter() {
        assert!(is_mermaid("---\ntitle: Flow\n---\nflowchart TD\n a-->b"));
        assert!(is_mermaid("%%{init: {}}%%\nsequenceDiagram\n A->>B: hi"));
        assert!(is_mermaid("stateDiagram-v2\n [*] --> A"));
        assert!(!is_mermaid("Graphs are nice"));
    }
}
