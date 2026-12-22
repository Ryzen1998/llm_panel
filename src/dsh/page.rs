//! What the agent gets of a long web page. dsh's `web_fetch` cut a page's HTML at 100,000 characters
//! and turned all that was left into Markdown, so a page's menus came first and often alone (GitHub's
//! pages, MDN's), and a page that did fit filled the model's context with menus, link targets and
//! footers. The gate's plugin (`gate.mjs`) fetches with dsh's own fetcher, passes the page here before
//! dsh turns it into Markdown, and dsh puts its notice about untrusted content over it as ever.
//!
//! - **A small page is left alone** ([`SMALL`]), byte for byte.
//! - **Left out of the others:** what is never content (scripts, buttons, hidden parts), the page's
//!   frame (menus, search boxes, footers), links' titles and links into the page itself, a target
//!   that was there already. Where little would be left, the frame stays ([`Doc::frame_matters`]).
//! - **Parts:** what's still longer than [`PART`] comes in parts, cut at a heading where there is one.
//!   A note at the end says so, with the address of the next part (`…#part-2`) and the sections still
//!   to come. A section can be opened by its own name (`…#section`), and the page with its menus by
//!   `…#whole-page`. All of it is in the address, so the tool is the same as ever for the model.
//!
//! The page is untrusted: it only ever becomes the tool's result, and nothing here fails on it.
use std::collections::{HashMap, HashSet};

/// A page that gives no more text than this isn't touched.
const SMALL: usize = 10_000;
/// dsh's own cut of a page's HTML: what is longer never came whole.
const DSH_CUT: usize = 100_000;
/// About how much text a part has: 6,000 to 7,000 tokens.
const PART: usize = 24_000;
/// The last part may be this much longer, so no page ends in a scrap.
const SLACK: usize = PART / 4;
/// The most HTML of a part (dsh turns 200,000 characters into Markdown at most).
const PART_HTML: usize = 150_000;
/// The sections named in a note take so many characters at most.
const SECTIONS: usize = 1_500;
/// Deeper pages stay as they are (dsh leaves such a page out).
const DEPTH: usize = 400;

/// What the agent gets instead of the page.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    pub content: String,
    /// The fetcher cut the page itself, and this is where it was cut.
    pub cut: bool,
    /// In how many parts the page comes.
    pub parts: usize,
}

/// `content` as the agent gets it when it opens `url`; `None`: as it is. `cut`: the fetcher didn't
/// read all of it.
pub fn shown(url: &str, html: bool, content: &str, cut: bool) -> Option<Shown> {
    let (page, fragment) = url.split_once('#').unwrap_or((url, ""));
    let want = Want::of(fragment);
    if html { Doc::parse(content)?.shown(page, want, content.len(), cut) } else { text(page, want, content, cut) }
}

/// What the address asks for behind its `#`.
#[derive(Clone, Copy)]
struct Want<'a> {
    whole: bool,
    /// From 1.
    part: usize,
    section: Option<&'a str>,
}

impl Want<'_> {
    fn of(f: &str) -> Want<'_> {
        let (whole, rest) = match f.strip_prefix("whole-page") {
            Some(r) => (true, r.trim_start_matches('-')),
            None => (false, f),
        };
        let part = rest.strip_prefix("part-").and_then(|n| n.parse::<usize>().ok()).filter(|n| *n > 0);
        Want { whole, part: part.unwrap_or(1), section: (!whole && part.is_none() && !f.is_empty()).then_some(f) }
    }

    /// The address of part `n`.
    fn next(&self, page: &str, n: usize) -> String {
        format!("{page}#{}part-{n}", if self.whole { "whole-page-" } else { "" })
    }
}

/// Plain text and JSON: only cut into parts, at a line's end where there is one.
fn text(page: &str, want: Want, content: &str, cut: bool) -> Option<Shown> {
    if room(content) <= PART + SLACK {
        return None;
    }
    let mut parts = Vec::new();
    let mut rest = content;
    while !rest.is_empty() {
        let end = |most: usize| {
            let mut sum = 0;
            let over = |(_, c): &(usize, char)| {
                sum += weight(*c);
                sum > most
            };
            rest.char_indices().find(over).map_or(rest.len(), |(i, _)| i)
        };
        let at = if end(PART + SLACK) == rest.len() {
            rest.len()
        } else {
            let (from, to) = (end(PART * 3 / 4), end(PART));
            let near = &rest[from..to];
            near.rfind('\n').or_else(|| near.rfind(',')).or_else(|| near.rfind(' ')).map_or(to, |i| from + i + 1)
        };
        parts.push(&rest[..at]);
        rest = &rest[at..];
    }
    let n = want.part.min(parts.len());
    let last = n == parts.len();
    let mut out = parts[n - 1].to_string();
    out.push_str(&format!("\n\n(LocalLM: this is part {n} of {} of a long page.{})", parts.len(), if last { String::new() } else { format!(" It goes on: open {} with web_fetch for the next part, if you need it.", want.next(page, n + 1)) }));
    Some(Shown { content: out, cut: cut && last, parts: parts.len() })
}

// ------------------------------------------------------------------------------- the page's tree

#[derive(Default)]
struct Node {
    /// "" for text.
    tag: String,
    attrs: Vec<(String, String)>,
    /// As it stands in the page, entities and all.
    text: String,
    kids: Vec<usize>,
}

struct Doc {
    nodes: Vec<Node>,
    title: String,
}

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
/// What their text is isn't HTML.
const RAW: &[&str] = &["script", "style", "noscript", "title", "textarea", "iframe", "xmp"];
/// Never content.
const NEVER: &[&str] = &["script", "style", "noscript", "template", "iframe", "object", "embed", "svg", "canvas", "select", "input", "textarea", "dialog", "title", "meta", "link", "base", "map", "datalist", "tool-tip"];
const BLOCK: &[&str] = &[
    "address", "article", "aside", "blockquote", "center", "dd", "details", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "li", "main", "menu", "nav", "ol",
    "p", "pre", "section", "summary", "table", "tbody", "tfoot", "thead", "tr", "ul",
];
const TABLE: &[&str] = &["table", "thead", "tbody", "tfoot", "tr", "td", "th", "caption"];

fn level(tag: &str) -> Option<u8> {
    match tag.as_bytes() {
        [b'h', n @ b'1'..=b'6'] => Some(n - b'0'),
        _ => None,
    }
}

/// How much room a character takes in the model's context, beside a Latin letter's: Chinese, Japanese
/// and Korean ones take about a token each.
fn weight(c: char) -> usize {
    if c >= '\u{2e80}' { 3 } else { 1 }
}

fn room(t: &str) -> usize {
    t.chars().map(weight).sum()
}

/// The same once its white space is one space each.
fn length(t: &str) -> usize {
    t.split_whitespace().map(|w| room(w) + 1).sum()
}

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn has_class(&self, name: &str) -> bool {
        self.attr("class").is_some_and(|c| c.split_whitespace().any(|c| c == name))
    }

    /// Hidden from who reads the page (as dsh's converter sees it).
    fn hidden(&self) -> bool {
        self.attr("hidden").is_some()
            || self.attr("aria-hidden").is_some_and(|v| v.eq_ignore_ascii_case("true"))
            || self.attr("style").is_some_and(|s| {
                s.split(';').filter_map(|d| d.split_once(':')).any(|(p, v)| {
                    let v = v.trim().to_ascii_lowercase();
                    let v = v.trim_end_matches("!important").trim_end();
                    (p.trim().eq_ignore_ascii_case("display") && v == "none") || (p.trim().eq_ignore_ascii_case("visibility") && matches!(v, "hidden" | "collapse"))
                })
            })
    }
}

impl Doc {
    /// `None`: too deep to be a page.
    fn parse(src: &str) -> Option<Doc> {
        let mut d = Doc { nodes: vec![Node { tag: "body".into(), ..Node::default() }], title: String::new() };
        let mut open = vec![0usize];
        let mut rest = src;
        while !rest.is_empty() {
            let at = rest.find('<').unwrap_or(rest.len());
            if at > 0 {
                d.text(&open, &rest[..at]);
                rest = &rest[at..];
                continue;
            }
            if let Some(r) = rest.strip_prefix("<!--") {
                rest = r.find("-->").map_or("", |i| &r[i + 3..]);
                continue;
            }
            let after = &rest[1..];
            let first = after.bytes().next().unwrap_or(b' ');
            if matches!(first, b'!' | b'?') {
                rest = after.find('>').map_or("", |i| &after[i + 1..]);
                continue;
            }
            let closing = first == b'/';
            let name_at = &after[closing as usize..];
            if !name_at.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) {
                d.text(&open, "&lt;");
                rest = after;
                continue;
            }
            let n = name_at.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').unwrap_or(name_at.len());
            let tag = name_at[..n].to_ascii_lowercase();
            let Some((attrs, bare, tail)) = attributes(&name_at[n..]) else { break };
            rest = tail;
            if closing {
                // (a stray end tag in a cell doesn't end the table around it)
                let table = TABLE.contains(&tag.as_str());
                let found = open.iter().rposition(|i| d.nodes[*i].tag == tag || (!table && matches!(d.nodes[*i].tag.as_str(), "td" | "th")));
                if let Some(i) = found.filter(|i| *i > 0 && d.nodes[open[*i]].tag == tag) {
                    open.truncate(i);
                }
                continue;
            }
            d.imply_ends(&mut open, &tag);
            if RAW.contains(&tag.as_str()) {
                let end = raw_end(rest, &tag);
                if tag == "title" && d.title.is_empty() && !open.iter().any(|i| d.nodes[*i].tag == "svg") {
                    d.title = rest[..end].split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect();
                }
                rest = &rest[end..];
            }
            if tag == "html" || tag == "body" || tag == "head" {
                continue;
            }
            let leaf = VOID.contains(&tag.as_str()) || (bare && !BLOCK.contains(&tag.as_str()) && tag != "a");
            let id = d.nodes.len();
            d.nodes.push(Node { tag, attrs, ..Node::default() });
            let up = *open.last().unwrap_or(&0);
            d.nodes[up].kids.push(id);
            if !leaf {
                open.push(id);
                if open.len() > DEPTH {
                    return None;
                }
            }
        }
        Some(d)
    }

    fn text(&mut self, open: &[usize], t: &str) {
        let up = *open.last().unwrap_or(&0);
        let id = self.nodes.len();
        self.nodes.push(Node { text: t.into(), ..Node::default() });
        self.nodes[up].kids.push(id);
    }

    /// Ends the elements a new one ends without a tag of their own: `<li>` after `<li>`, a cell after a cell.
    fn imply_ends(&self, open: &mut Vec<usize>, tag: &str) {
        let (ends, within): (&[&str], &[&str]) = match tag {
            "li" => (&["li"], &["ul", "ol", "menu"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl"]),
            "td" | "th" => (&["td", "th"], &["tr", "table"]),
            "tr" => (&["tr"], &["table"]),
            "thead" | "tbody" | "tfoot" => (&["thead", "tbody", "tfoot", "caption"], &["table"]),
            t if BLOCK.contains(&t) => (&["p"], &["li", "td", "th", "dd", "div", "section", "article", "blockquote", "main", "button", "a"]),
            _ => return,
        };
        for i in (1..open.len()).rev() {
            let t = self.nodes[open[i]].tag.as_str();
            if ends.contains(&t) {
                open.truncate(i);
                return;
            }
            if within.contains(&t) {
                return;
            }
        }
    }

    /// (all its text, what of it isn't a link's), but for the parts left out.
    fn weigh(&self, i: usize, out: &HashSet<usize>, in_link: bool) -> (usize, usize) {
        let n = &self.nodes[i];
        if n.tag.is_empty() {
            let l = length(&n.text);
            return (l, if in_link { 0 } else { l });
        }
        if out.contains(&i) || NEVER.contains(&n.tag.as_str()) || n.hidden() {
            return (0, 0);
        }
        let link = in_link || (n.tag == "a" && n.attr("href").is_some());
        n.kids.iter().map(|k| self.weigh(*k, out, link)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }

    /// The page's frame: what stands around the content on each of a site's pages. `within`: in the
    /// page's main part or an article, where a header or a footer is the content's own.
    fn frame(&self, i: usize, within: bool, out: &mut HashSet<usize>) {
        let n = &self.nodes[i];
        let role = n.attr("role").unwrap_or_default().to_ascii_lowercase();
        let within = within || matches!(n.tag.as_str(), "main" | "article" | "blockquote") || role == "main";
        let mostly_links = || {
            let (all, words) = self.weigh(i, &HashSet::new(), false);
            words * 2 < all
        };
        let frame = match n.tag.as_str() {
            "" => return,
            "nav" => true,
            "footer" => !within,
            // (a page's title is often in its header)
            "header" => !within && !self.any(i, &|n| n.tag == "h1"),
            "aside" => mostly_links(),
            // the same page in other languages
            "ul" => n.kids.len() > 5 && n.kids.iter().filter(|k| !self.nodes[**k].tag.is_empty()).all(|k| self.any(*k, &|n| n.tag == "a" && n.attr("hreflang").is_some())),
            _ => false,
        } || match role.as_str() {
            "navigation" | "search" | "menu" | "menubar" | "tooltip" | "dialog" | "alertdialog" | "contentinfo" => true,
            "banner" => !self.any(i, &|n| n.tag == "h1"),
            "complementary" => mostly_links(),
            _ => false,
        };
        if frame && role != "main" {
            out.insert(i);
            return;
        }
        for k in &n.kids {
            self.frame(*k, within, out);
        }
    }

    fn any(&self, i: usize, is: &dyn Fn(&Node) -> bool) -> bool {
        is(&self.nodes[i]) || self.nodes[i].kids.iter().any(|k| self.any(*k, is))
    }

    /// Whether what's left without the frame is too little: the frame is what the page has (a list of
    /// a site's pages, or a menu that was never closed).
    fn frame_matters(&self, out: &HashSet<usize>) -> bool {
        let (all, words) = self.weigh(0, &HashSet::new(), false);
        let (left, left_words) = self.weigh(0, out, false);
        left_words * 5 < words * 2 || (left_words < 300 && all - left > 2_000)
    }

    /// The page's main part, if it says which and nearly all of what's left is in it.
    fn main(&self, out: &HashSet<usize>) -> usize {
        let mut found = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            if n.tag == "main" || n.attr("role") == Some("main") {
                found.push(i);
            }
        }
        let words = self.weigh(0, out, false).1;
        found.into_iter().find(|i| self.weigh(*i, out, false).1 * 10 >= words * 7).unwrap_or(0)
    }

    fn shown(&self, page: &str, want: Want, size: usize, cut: bool) -> Option<Shown> {
        let mut out = HashSet::new();
        let mut plain = Flat::of(self, page, 0, &out);
        if plain.cost(0, plain.pieces.len()) <= SMALL && size <= DSH_CUT && !want.whole {
            return None;
        }
        let mut left_out = false;
        if !want.whole {
            self.frame(0, false, &mut out);
            if !self.frame_matters(&out) {
                let less = Flat::of(self, page, self.main(&out), &out);
                left_out = plain.cost(0, plain.pieces.len()) > less.cost(0, less.pieces.len()) + 1_500;
                plain = less;
            }
        }
        Some(plain.shown(&self.title, page, want, cut, left_out))
    }
}

/// A tag's attributes, whether it closes itself, and what follows it. `None`: it never ends.
fn attributes(mut s: &str) -> Option<(Vec<(String, String)>, bool, &str)> {
    let mut out = Vec::new();
    let mut bare = false;
    loop {
        s = s.trim_start();
        match s.bytes().next()? {
            b'>' => return Some((out, bare, &s[1..])),
            b'/' => {
                bare = true;
                s = &s[1..];
                continue;
            }
            _ => bare = false,
        }
        // (a stray `=` is a name's first letter, so this always moves on)
        let first = s.chars().next()?.len_utf8();
        let n = s[first..].find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>' | '/')).map_or(s.len(), |i| i + first);
        let name = s[..n].to_ascii_lowercase();
        s = s[n..].trim_start();
        let mut value = "";
        if let Some(r) = s.strip_prefix('=') {
            let r = r.trim_start();
            (value, s) = match r.bytes().next()? {
                q @ (b'"' | b'\'') => {
                    let end = r[1..].find(q as char)?;
                    (&r[1..1 + end], &r[end + 2..])
                }
                _ => r.split_at(r.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(r.len())),
            };
        }
        if out.len() < 60 {
            out.push((name, value.to_string()));
        }
    }
}

/// Where the text of a raw element ends.
fn raw_end(s: &str, tag: &str) -> usize {
    let mut from = 0;
    while let Some(i) = s[from..].find("</") {
        let at = from + i;
        let name = s.as_bytes().get(at + 2..at + 2 + tag.len());
        if name.is_some_and(|n| n.eq_ignore_ascii_case(tag.as_bytes())) && s.as_bytes().get(at + 2 + tag.len()).is_none_or(|b| !b.is_ascii_alphanumeric()) {
            return at;
        }
        from = at + 2;
    }
    s.len()
}

// ------------------------------------------------------------------------ what is sent, in a row

/// A piece of the page as it's sent.
struct Piece {
    /// An element's start or end, or text.
    what: What,
    html: String,
    /// About how much of the Markdown it is.
    cost: usize,
    /// How well a part can start here: 0 not at all, 3 a heading.
    seam: u8,
}

#[derive(Clone, PartialEq)]
enum What {
    Open(String),
    Close,
    /// A link's start (its target) and its end: only the first of a target's in a part is a link.
    Link(String),
    LinkEnd,
    Text,
}

struct Heading {
    /// The piece it starts at.
    at: usize,
    level: u8,
    title: String,
    /// Its name behind the `#`, if it has one.
    id: String,
}

#[derive(Default)]
struct Flat {
    pieces: Vec<Piece>,
    headings: Vec<Heading>,
    /// Where the element of each name starts, and where it ends if it's a section.
    ids: HashMap<String, (usize, Option<usize>)>,
}

/// An element that is sent as it is, without its attributes but these.
fn kept(n: &Node) -> String {
    let mut s = format!("<{}", n.tag);
    let keep: &[&str] = match n.tag.as_str() {
        "td" | "th" => &["align"],
        "ol" => &["start"],
        _ => &[],
    };
    for k in keep {
        if let Some(v) = n.attr(k) {
            s.push_str(&format!(" {k}=\"{}\"", v.replace('"', "&quot;")));
        }
    }
    s.push('>');
    s
}

/// The language of a block of code, as its classes say.
fn language(classes: &str) -> Option<String> {
    let mut words = classes.split_whitespace().peekable();
    while let Some(w) = words.next() {
        let name = if w == "brush:" { words.peek().copied().unwrap_or_default() } else { w.strip_prefix("language-").or_else(|| w.strip_prefix("highlight-source-")).or_else(|| w.strip_prefix("highlight-")).unwrap_or_default() };
        if !name.is_empty() && name.len() < 20 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'_')) && !matches!(name, "default" | "none" | "text" | "plaintext") {
            return Some(name.to_ascii_lowercase());
        }
    }
    None
}

impl Flat {
    fn of(d: &Doc, page: &str, root: usize, out: &HashSet<usize>) -> Flat {
        let mut f = Flat::default();
        let page = page.replace('&', "&amp;");
        let site = page.find("://").and_then(|i| page[i + 3..].find('/').map(|j| i + 3 + j)).unwrap_or(page.len());
        f.add(d, root, out, &Here { page: &page, path: &page[site..], lang: None, link: false, heading: false });
        f
    }

    fn push(&mut self, what: What, html: String, cost: usize, seam: u8) {
        self.pieces.push(Piece { what, html, cost, seam });
    }

    fn add(&mut self, d: &Doc, i: usize, out: &HashSet<usize>, here: &Here) {
        let n = &d.nodes[i];
        let tag = n.tag.as_str();
        if tag.is_empty() {
            return self.words(&n.text, "", "");
        }
        if out.contains(&i) || NEVER.contains(&tag) || n.hidden() || (tag == "button" && !here.heading) || n.has_class("mw-editsection") || n.has_class("headerlink") {
            return;
        }
        let at = self.pieces.len();
        let heading = level(tag).filter(|_| i != 0);
        let mut here = Here { heading: here.heading || heading.is_some(), ..*here };
        let lang = n.attr("class").and_then(language);
        here.lang = lang.as_deref().or(here.lang);
        let mut ended = None;
        match tag {
            "pre" => {
                let mut code = String::new();
                d.code(i, &mut code, &mut here);
                let head = here.lang.map_or("<pre><code>".to_string(), |l| format!("<pre><code class=\"language-{l}\">"));
                self.push(What::Open("pre".into()), head, 8, 1);
                self.words(&code, "\n", "pre");
                self.push(What::Close, "</code></pre>".into(), 0, 0);
            }
            "a" if n.attr("href").is_some() => {
                let href = n.attr("href").unwrap_or_default().trim();
                let inside = href.starts_with('#') || href.split_once('#').is_some_and(|(p, _)| p == here.page || (p == here.path && !p.is_empty()));
                let link = !here.link && !inside && !href.is_empty() && !href.to_ascii_lowercase().starts_with("javascript:");
                let mut sub = Flat::default();
                let here = Here { link: true, ..here };
                n.kids.iter().for_each(|k| sub.add(d, *k, out, &here));
                let says = sub.pieces.iter().any(|p| p.html.starts_with("<img") || (p.what == What::Text && p.html.chars().any(|c| !c.is_whitespace() && !(inside && matches!(c, '¶' | '#' | '§' | '🔗')))));
                if says {
                    if link {
                        self.push(What::Link(href.into()), format!("<a href=\"{}\">", href.replace('"', "&quot;")), href.chars().count() + 4, 0);
                    }
                    self.take(sub);
                    if link {
                        self.push(What::LinkEnd, "</a>".into(), 0, 0);
                    }
                }
            }
            "img" => {
                let alt = n.attr("alt").unwrap_or_default().trim();
                let src = n.attr("src").unwrap_or_default();
                if !alt.is_empty() && !src.is_empty() && !src.trim_start().to_ascii_lowercase().starts_with("data:") {
                    let html = format!("<img alt=\"{}\" src=\"{}\">", alt.replace('"', "&quot;"), src.replace('"', "&quot;"));
                    self.push(What::Text, html, alt.chars().count() + src.chars().count() + 5, 0);
                }
            }
            "br" | "hr" => self.push(What::Text, format!("<{tag}>"), 2, 0),
            _ if VOID.contains(&tag) => {}
            // (only a box around words: nothing of it shows)
            "span" | "font" | "button" | "a" | "body" | "form" | "label" => n.kids.iter().for_each(|k| self.add(d, *k, out, &here)),
            _ => {
                let block = BLOCK.contains(&tag);
                let seam = match heading {
                    Some(1..=3) => 3,
                    Some(_) => 2,
                    None => (block && !matches!(tag, "tbody" | "thead" | "tfoot" | "hr")) as u8,
                };
                let cost = match tag {
                    "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "td" | "th" | "tr" => 4,
                    "code" | "em" | "i" | "strong" | "b" => 2,
                    _ => block as usize,
                };
                self.push(What::Open(n.tag.clone()), kept(n), cost, seam);
                if heading.is_some() {
                    self.headings.push(Heading { at, level: heading.unwrap_or(1), title: String::new(), id: String::new() });
                }
                n.kids.iter().for_each(|k| self.add(d, *k, out, &here));
                if self.pieces.len() == at + 1 && !matches!(tag, "td" | "th" | "tr") {
                    // nothing in it
                    self.pieces.truncate(at);
                    self.headings.retain(|h| h.at < at);
                    return;
                }
                self.push(What::Close, format!("</{tag}>"), 0, 0);
                if heading.is_some() {
                    self.name_heading(at, d, i);
                } else if let Some(h) = self.headings.iter_mut().find(|h| h.at > at)
                    && self.pieces[at + 1..h.at].iter().all(|p| p.what != What::Text || p.html.trim().is_empty())
                    && matches!(tag, "section" | "div" | "article")
                {
                    // a box that starts with a heading is that heading's section, and has its name
                    h.at = at;
                    if h.id.is_empty() {
                        h.id = n.attr("id").unwrap_or_default().into();
                    }
                    self.pieces[at].seam = 3;
                    ended = (tag == "section").then_some(self.pieces.len());
                }
            }
        }
        for name in [n.attr("id"), n.attr("name").filter(|_| tag == "a")].into_iter().flatten().filter(|n| !n.is_empty()) {
            self.ids.entry(name.to_string()).or_insert((at, ended));
        }
    }

    /// Text, in pieces a part can end between. `at`: where else than at a space it's cut.
    fn words(&mut self, t: &str, at: &str, within: &str) {
        let pre = within == "pre";
        let mut rest = t;
        while !rest.is_empty() {
            let mut end = rest.len();
            if end > 2_000 {
                let most = rest.floor_char_boundary(2_000);
                let from = rest.floor_char_boundary(1_000);
                end = rest[from..most].rfind(if at.is_empty() { " " } else { at }).map_or(most, |i| from + i + 1);
            }
            let (now, after) = rest.split_at(end);
            let cost = if pre { room(now) } else { length(now) };
            // (white space between two elements is one space at most)
            let html = if !pre && now.trim().is_empty() { if now.contains('\n') { "\n".into() } else { " ".into() } } else { now.to_string() };
            self.push(What::Text, html, cost, 0);
            rest = after;
        }
    }

    /// Another's pieces, after these.
    fn take(&mut self, o: Flat) {
        let by = self.pieces.len();
        self.pieces.extend(o.pieces);
        self.headings.extend(o.headings.into_iter().map(|h| Heading { at: h.at + by, ..h }));
        for (k, (a, b)) in o.ids {
            self.ids.entry(k).or_insert((a + by, b.map(|b| b + by)));
        }
    }

    /// The words of the heading that starts at `at`, and its name: its own, or that of an anchor in it.
    fn name_heading(&mut self, at: usize, d: &Doc, i: usize) {
        let words: String = self.pieces[at..].iter().filter(|p| p.what == What::Text && !p.html.starts_with('<')).map(|p| p.html.as_str()).collect();
        let title = words.split_whitespace().collect::<Vec<_>>().join(" ");
        fn name(d: &Doc, i: usize) -> Option<&str> {
            let n = &d.nodes[i];
            n.attr("id").or(n.attr("name").filter(|_| n.tag == "a")).filter(|v| !v.is_empty()).or_else(|| n.kids.iter().find_map(|k| name(d, *k)))
        }
        if let Some(h) = self.headings.iter_mut().find(|h| h.at == at) {
            h.title = title;
            h.id = name(d, i).unwrap_or_default().to_string();
        }
    }

    fn cost(&self, from: usize, to: usize) -> usize {
        let mut seen = HashSet::new();
        self.pieces[from..to].iter().map(|p| if let What::Link(t) = &p.what && !seen.insert(t) { 0 } else { p.cost }).sum()
    }

    /// Where the parts start, and the end.
    fn cuts(&self) -> Vec<usize> {
        let all = self.pieces.len();
        let mut out = vec![0];
        let mut from = 0;
        while from < all {
            let (mut cost, mut html) = (0, 0);
            let mut seen = HashSet::new();
            // the last place to start the next part at, of each kind
            let mut seams = [None; 4];
            let mut end = all;
            for (i, p) in self.pieces.iter().enumerate().skip(from) {
                if i > from {
                    let kind = p.seam as usize;
                    if cost >= [PART, PART / 4, PART / 2, PART / 2][kind] {
                        seams[kind] = Some(i);
                    }
                }
                cost += if let What::Link(t) = &p.what && !seen.insert(t) { 0 } else { p.cost };
                html += p.html.len();
                if (cost > PART && i > from) || html > PART_HTML {
                    end = i.max(from + 1);
                    break;
                }
            }
            if end < all && self.cost(end, all) > SLACK || html > PART_HTML {
                end = seams[3].or(seams[2]).or(seams[1]).unwrap_or(end);
            } else {
                end = all;
            }
            out.push(end);
            from = end;
        }
        out
    }

    /// The pieces from `from` to `to` as a page of their own: the elements they stand in are opened
    /// again, a table with its heading row, a list with its next number.
    fn html(&self, from: usize, to: usize) -> String {
        let mut open: Vec<usize> = Vec::new();
        for (i, p) in self.pieces[..from].iter().enumerate() {
            match p.what {
                What::Open(_) => open.push(i),
                What::Close => drop(open.pop()),
                _ => {}
            }
        }
        let mut out = String::new();
        for i in &open {
            let p = &self.pieces[*i];
            match &p.what {
                What::Open(t) if t == "ol" => {
                    let start = p.html.split("start=\"").nth(1).and_then(|s| s.split('"').next()?.parse::<i64>().ok()).unwrap_or(1);
                    out.push_str(&format!("<ol start=\"{}\">", start.saturating_add(self.items(*i, from) as i64)));
                }
                What::Open(t) if t == "table" => {
                    out.push_str(&p.html);
                    out.push_str(&self.heading_row(*i, from));
                }
                _ => out.push_str(&p.html),
            }
        }
        let mut seen = HashSet::new();
        // (a part can start in a link: its end is nothing then)
        let mut link = false;
        for (i, p) in self.pieces.iter().enumerate().take(to).skip(from) {
            match &p.what {
                What::Link(t) => {
                    link = seen.insert(t);
                    if !link {
                        continue;
                    }
                }
                What::LinkEnd if !std::mem::take(&mut link) => continue,
                What::Open(_) => open.push(i),
                What::Close => drop(open.pop()),
                _ => {}
            }
            out.push_str(&p.html);
        }
        if link {
            out.push_str("</a>");
        }
        for i in open.iter().rev() {
            if let What::Open(t) = &self.pieces[*i].what {
                out.push_str(&if t == "pre" { "</code></pre>".to_string() } else { format!("</{t}>") });
            }
        }
        out
    }

    /// How many items of the list at `i` ended before `to`.
    fn items(&self, i: usize, to: usize) -> usize {
        let (mut depth, mut n) = (0, 0);
        for p in &self.pieces[i + 1..to] {
            match &p.what {
                What::Open(_) => depth += 1,
                What::Close => {
                    depth -= 1;
                    n += (depth == 0) as usize;
                }
                _ => {}
            }
        }
        n
    }

    /// The first row of the table at `i`, if it's over before `to` and has headings only.
    fn heading_row(&self, i: usize, to: usize) -> String {
        let row = &self.pieces[i + 1..to];
        let Some(a) = row.iter().position(|p| p.what == What::Open("tr".into())) else { return String::new() };
        let Some(b) = row.iter().skip(a).position(|p| p.html == "</tr>").map(|b| a + b) else { return String::new() };
        let row = &row[a..=b];
        if b - a > 200 || row.iter().any(|p| p.what == What::Open("td".into())) || !row.iter().any(|p| p.what == What::Open("th".into())) {
            return String::new();
        }
        format!("<thead>{}</thead>", row.iter().filter(|p| !matches!(p.what, What::Link(_) | What::LinkEnd)).map(|p| p.html.as_str()).collect::<String>())
    }

    /// Where the section of this name is: its start, and its end if it has one.
    fn section(&self, name: &str) -> Option<(usize, Option<usize>)> {
        let plain = crate::web_search::decoded(name);
        let (at, end) = [name, &plain, &format!("user-content-{plain}")].into_iter().find_map(|n| self.ids.get(n)).copied()?;
        if end.is_some() {
            return Some((at, end));
        }
        // a heading's goes to the next one that isn't below it
        let h = self.headings.iter().find(|h| h.at == at || (h.at <= at && h.id == plain));
        if let Some(h) = h {
            return Some((h.at, Some(self.headings.iter().find(|n| n.at > at && n.level <= h.level).map_or(self.pieces.len(), |n| n.at))));
        }
        // a term's goes to the end of its list, or to the next that has a name
        if self.pieces.get(at).is_some_and(|p| p.what == What::Open("dt".into())) {
            let mut depth = 0i32;
            for (i, p) in self.pieces.iter().enumerate().skip(at) {
                match &p.what {
                    What::Open(t) => {
                        if i > at && depth == 0 && t == "dt" && self.ids.values().any(|(a, _)| *a == i) {
                            return Some((at, Some(i)));
                        }
                        depth += 1;
                    }
                    What::Close => {
                        depth -= 1;
                        if depth < 0 {
                            return Some((at, Some(i)));
                        }
                    }
                    _ => {}
                }
            }
        }
        Some((at, None))
    }

    /// The sections from piece `from` on, as a note names them: as deep as there's room for.
    fn to_come(&self, from: usize) -> String {
        let named = |deepest: u8| {
            let mut out = String::new();
            for h in self.headings.iter().filter(|h| h.at >= from && h.level <= deepest && !h.title.is_empty() && !h.id.is_empty()) {
                let title: String = h.title.chars().take(70).collect();
                let id = h.id.strip_prefix("user-content-").unwrap_or(&h.id);
                out.push_str(&format!("{}{title} (<code>#{id}</code>)", if out.is_empty() { "" } else { "; " }));
                if out.len() > SECTIONS {
                    out.push_str("; …");
                    return (out, false);
                }
            }
            (out, true)
        };
        let mut best = String::new();
        for deepest in 1..=4 {
            let (list, whole) = named(deepest);
            if whole || best.is_empty() {
                best = list;
            }
            if !whole {
                break;
            }
        }
        best
    }

    fn shown(&self, title: &str, page: &str, want: Want, cut: bool, left_out: bool) -> Shown {
        let cuts = self.cuts();
        let parts = (cuts.len() - 1).max(1);
        let all = self.pieces.len();
        let addr = |a: &str| format!("<code>{}</code>", a.replace('&', "&amp;").replace('<', "&lt;"));
        let whole = if left_out { format!(" The site's menus and footers are left out; with them: {}.", addr(&format!("{page}#whole-page"))) } else { String::new() };
        let mut note = String::new();
        let (mut from, mut to) = (0, all);
        if parts > 1 {
            let section = want.section.and_then(|s| Some((s, self.section(s)?)));
            // the part after what's shown, from 1; 0: there's none
            let mut next = 0;
            if let Some((name, (at, end))) = section {
                from = at;
                to = end.unwrap_or(all);
                if self.cost(from, to) > PART + SLACK {
                    let k = (1..parts).find(|k| cuts[*k] > from && self.cost(from, cuts[*k]) > PART / 3).unwrap_or(parts);
                    to = cuts[k].min(to);
                    next = if k < parts { k + 1 } else { 0 };
                }
                note = format!("this is only the page's section {}.", addr(&format!("#{name}")));
                if next == 0 {
                    note.push_str(&format!(" The page from its start, in {parts} parts: {}.", addr(page)));
                }
            } else {
                let n = want.part.min(parts);
                (from, to) = (cuts[n - 1], cuts[n]);
                note.push_str(&format!("this is part {n} of {parts} of a long page."));
                next = if n < parts { n + 1 } else { 0 };
            }
            if next > 0 {
                note.push_str(&format!(" It goes on: for the next part, if you need it, open {} with web_fetch.", addr(&want.next(page, next))));
                let list = self.to_come(to);
                if !list.is_empty() {
                    note.push_str(&format!(" To read one section alone, put its name behind the address. Still to come: {list}."));
                }
            }
        }
        note.push_str(&whole);
        let mut content = format!("<title>{title}</title>{}", self.html(from, to));
        if !note.is_empty() {
            content.push_str(&format!("<hr><p>(LocalLM: {})</p>", note.trim_start()));
        }
        Shown { content, cut: cut && to == all, parts }
    }
}

/// Where an element stands.
#[derive(Clone, Copy)]
struct Here<'a> {
    /// The page's address, and its path on the site.
    page: &'a str,
    path: &'a str,
    /// What the boxes around it say its code is.
    lang: Option<&'a str>,
    link: bool,
    heading: bool,
}

impl Doc {
    /// The text of a block of code.
    fn code(&self, i: usize, out: &mut String, here: &mut Here) {
        for k in &self.nodes[i].kids {
            let n = &self.nodes[*k];
            match n.tag.as_str() {
                "" => out.push_str(&n.text),
                "br" => out.push('\n'),
                t if NEVER.contains(&t) || t == "button" || n.hidden() => {}
                _ => self.code(*k, out, here),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://docs.example/guide.html";

    fn section(n: usize) -> String {
        format!("<section id=\"part{n}\"><h2>Chapter {n}<a class=\"headerlink\" href=\"#part{n}\">¶</a></h2><p>Start{n}. {} <a href=\"/ref/{n}\" title=\"A long title\">ref {n}</a> End{n}.</p></section>", "Words of the chapter. ".repeat(100))
    }

    fn site(content: &str) -> String {
        let menu: String = (0..300).map(|i| format!("<li><a href=\"/menu/{i}\">Menu entry {i}</a></li>")).collect();
        format!("<html><head><title>The guide</title><script>var x = '<p>no</p>';</script></head><body><nav><ul>{menu}</ul></nav><main><h1>Guide</h1>{content}</main><footer>Imprint</footer></body></html>")
    }

    /// A small page, a small text and a page that isn't one stay as they are.
    #[test]
    fn a_small_page_is_not_touched() {
        for page in ["", "<", "<p", "<h1>Hi</h1><nav><a href=/x>Menu</a></nav><p>Text", "no tags at all"] {
            assert_eq!(shown(URL, true, page, false), None, "{page}");
            assert_eq!(shown(URL, false, page, false), None, "{page}");
        }
        assert_eq!(shown(&format!("{URL}#part-2"), true, "<p>Short</p>", false), None);
        assert_eq!(shown(URL, true, &"<div>".repeat(5_000), false), None, "too deep");
    }

    /// The menu, the footer, scripts, links' titles and heading marks go; the content stays, and the
    /// note says how to get the rest.
    #[test]
    fn what_is_never_content_is_left_out() {
        let s = shown(URL, true, &site(&(1..=6).map(section).collect::<String>()), false).unwrap();
        for gone in ["Menu entry", "Imprint", "<script", "A long title", "¶"] {
            assert!(!s.content.contains(gone), "{gone}");
        }
        for stays in ["<title>The guide</title>", "Start1.", "End6.", "<a href=\"/ref/3\">ref 3</a>", "guide.html#whole-page"] {
            assert!(s.content.contains(stays), "{stays}");
        }
        assert_eq!((s.parts, s.cut), (1, false));
        let whole = shown(&format!("{URL}#whole-page"), true, &site(&section(1)), false).unwrap();
        assert!(whole.content.contains("Menu entry 299") && whole.content.contains("Imprint"));
    }

    /// Every chapter is in exactly one part, each part names the next, the last names none, and a
    /// part past the end is the last.
    #[test]
    fn a_long_page_comes_whole_in_parts() {
        let page = site(&(1..=40).map(section).collect::<String>());
        let first = shown(URL, true, &page, true).unwrap();
        assert!(first.parts > 2 && !first.cut);
        assert!(first.content.contains("Still to come: ") && first.content.contains("Chapter 40 (<code>#part40</code>)"), "{}", first.content);
        let mut all = String::new();
        for n in 1..=first.parts {
            let p = shown(&format!("{URL}#part-{n}"), true, &page, true).unwrap();
            assert!(length(&p.content) < PART + SLACK + 2 * SECTIONS, "part {n}");
            assert_eq!(p.content.contains(&format!("guide.html#part-{}</code>", n + 1)), n < first.parts, "part {n}");
            assert_eq!(p.cut, n == first.parts, "the fetcher's cut is told at the end");
            all.push_str(&p.content);
        }
        for n in 1..=40 {
            assert_eq!((all.matches(&format!("Start{n}. ")).count(), all.matches(&format!("End{n}.")).count()), (1, 1), "chapter {n}");
        }
        assert_eq!(shown(&format!("{URL}#part-99"), true, &page, false), shown(&format!("{URL}#part-{}", first.parts), true, &page, false));
        // one section by its name; an unknown name is the start
        let one = shown(&format!("{URL}#part-x"), true, &page, false).unwrap();
        assert!(one.content.contains("Start1. "));
        let one = shown(&format!("{URL}#part30"), true, &page, false).unwrap();
        assert!(one.content.contains("Start30. ") && one.content.contains("End30.") && !one.content.contains("Start31. ") && one.content.contains("only the page's section"), "{}", one.content);
    }

    /// A list, a table and code cut in the middle go on as what they are, and are closed before the note.
    #[test]
    fn what_a_part_cuts_goes_on_in_the_next() {
        let words = "some words in a row ".repeat(10);
        let list = format!("<ol>{}</ol>", (1..=400).map(|i| format!("<li>item{i} {words}")).collect::<String>());
        let two = shown(&format!("{URL}#part-2"), true, &site(&list), false).unwrap().content;
        let first = two.split("item").nth(1).and_then(|s| s.split(' ').next()).unwrap();
        assert!(two.contains(&format!("<ol start=\"{first}\">")) && first != "1", "{first}");
        assert!(two.contains("</ol></main><hr>"), "{}", &two[two.len() - 400..]);
        let table = format!("<table><tr><th>Name<th>Words</tr>{}</table>", (1..=400).map(|i| format!("<tr><td>row{i}<td>{words}")).collect::<String>());
        let two = shown(&format!("{URL}#part-2"), true, &site(&table), false).unwrap().content;
        assert!(two.contains("<thead><tr><th>Name</th><th>Words</th></tr></thead>") && !two.contains("row1<") && two.contains("</table></main><hr>"), "{}", &two[..600]);
        let code = format!("<div class=\"highlight-python\"><pre>{}</pre></div>", (1..=3000).map(|i| format!("line{i} = &lt;{i}&gt;\n")).collect::<String>());
        let two = shown(&format!("{URL}#part-2"), true, &site(&code), false).unwrap().content;
        assert!(two.contains("<pre><code class=\"language-python\">line") && two.contains("</code></pre></div></main><hr>"), "{}", &two[..600]);
    }

    /// A page that is all menu (a list of a site's pages) keeps it.
    #[test]
    fn a_page_of_links_keeps_them() {
        let s = shown(URL, true, &site("<p>All pages:</p>"), false);
        assert!(s.is_none_or(|s| s.content.contains("Menu entry 299")));
    }

    /// Text and JSON are only cut; the parts together are the text, whatever its letters.
    #[test]
    fn a_long_text_comes_in_parts() {
        let json: String = (0..6000).map(|i| format!("{{\"n\":{i},\"名\":\"é\"}},")).collect();
        for text in [json, "语言".repeat(20_000)] {
            let n = shown(URL, false, &text, false).unwrap().parts;
            let all: String = (1..=n).map(|i| shown(&format!("{URL}#part-{i}"), false, &text, false).unwrap().content.split("\n\n(LocalLM: ").next().unwrap().to_string()).collect();
            assert!(n > 2 && all == text);
        }
    }

    /// Nothing a page holds stops it: cut anywhere, tags in any order.
    #[test]
    fn odd_pages_dont_stop_it() {
        let page = site(&(1..=3).map(section).collect::<String>());
        for i in (0..page.len()).step_by(97) {
            let bad = format!("{}{}", &page[page.floor_char_boundary(i)..], &page[..page.floor_char_boundary(i)]).repeat(3);
            shown(URL, true, &bad, false);
        }
        let bits = ["<table>", "</p>", "<li>", "<a href='", "\"", ">", "<pre>", "é", "</table>", "<td", " = ", "<h2 id=x>", "</h2>", "<ol start=-9223372036854775808>", "<main>", "</a>", "words ", "<", "/", "<!--", "-->", "<title>"];
        fastrand::seed(7);
        for _ in 0..300 {
            let odd: String = (0..2_500).map(|_| bits[fastrand::usize(..bits.len())]).collect();
            for f in ["", "#part-2", "#x", "#whole-page"] {
                shown(&format!("{URL}{f}"), true, &odd, false);
            }
        }
    }

    /// Writes what the agent gets of saved pages, for `target/render.mjs`-like scripts:
    /// `LP_PAGES="<file>=<address> …"`.
    #[test]
    #[ignore = "by hand: LP_PAGES names saved pages"]
    fn write_saved_pages_as_shown() {
        for one in std::env::var("LP_PAGES").unwrap_or_default().split_whitespace() {
            let (file, url) = one.split_once('=').unwrap();
            let content = std::fs::read_to_string(file).unwrap();
            let t = std::time::Instant::now();
            let s = shown(url, !file.ends_with(".json"), &content, false);
            let took = t.elapsed();
            let fragment = url.split_once('#').map_or(String::new(), |(_, f)| format!(".{f}"));
            println!("{file} {url}: {took:?}, {:?} parts", s.as_ref().map(|s| s.parts));
            std::fs::write(format!("{file}{fragment}.shown"), s.map_or(content, |s| s.content)).unwrap();
        }
    }
}
