//! The rows a chat is shown as: one per top-level block of a reply (text, code, an artifact card)
//! and one per message of the user's. Every row carries its message's facts (`Head`), which QML
//! reads on a message's first or last row. Rows are made on the session's thread (`session.rs`),
//! never the window's: the window only swaps in the rows that changed.
use crate::markdown::{self, Block, Kind, Look};
use llm_panel_engine::store::Message;
use serde_json::json;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    User,
    Block(Kind),
}

/// What every row of a message knows about the message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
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
    /// The message's attachments as JSON, `[{"name": …, "kind": "text"|"pdf"|"image"}]`.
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
    pub footer: String,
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
            && self.footer == o.footer
            && self.head == o.head
            && (self.art_version, self.art_versions) == (o.art_version, o.art_versions)
    }
}

fn head_of(m: &Message, streaming: bool, compacted: bool) -> Head {
    let files: Vec<_> = m.attachments.iter().map(|a| json!({"name": a.name, "kind": a.kind})).collect();
    Head {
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
    (m.role.as_str(), m.content.as_str(), m.reasoning.as_str(), m.stopped, m.error.as_deref()).hash(&mut h);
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
        footer: String::new(),
        head: head.clone(),
        art_version: 0,
        art_versions: 0,
        code_html: RefCell::new(None),
    };
    let empty = || Block { kind: Kind::Text, html: String::new(), code: String::new(), lang: String::new(), title: String::new(), id: String::new(), state: "" };
    let mut rows: Vec<Row> = if m.role == "user" {
        let html = markdown::plain_html(&m.content);
        vec![row(RowKind::User, Block { html, ..empty() })]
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
    if m.role != "user" {
        rows[last].footer = footer(m, streaming);
    }
    rows
}

fn footer(m: &Message, streaming: bool) -> String {
    if streaming {
        return String::new();
    }
    let mut parts = Vec::new();
    if let Some(t) = m.tps {
        parts.push(format!("{t:.1} tok/s"));
    }
    if m.stopped {
        parts.push("Stopped".to_string());
    }
    if let Some(e) = &m.error {
        parts.push(e.clone());
    }
    parts.join(" · ")
}

/// The colouring of a streaming reply's code blocks, kept between renders: only a block that
/// changed (in practice the one still streaming) is coloured again.
#[derive(Default)]
pub struct Colours(Vec<(String, String, String)>);

impl Colours {
    pub fn fill(&mut self, rows: &[Row], look: &Look) {
        let mut n = 0;
        for r in rows.iter().filter(|r| r.kind == RowKind::Block(Kind::Code)) {
            let (lang, code) = (&r.block.lang, &r.block.code);
            let html = match self.0.get(n) {
                Some((l, c, h)) if l == lang && c == code => h.clone(),
                _ => {
                    let h = markdown::highlight(code, lang, look);
                    let entry = (lang.clone(), code.clone(), h.clone());
                    if n < self.0.len() {
                        self.0[n] = entry;
                    } else {
                        self.0.push(entry);
                    }
                    h
                }
            };
            *r.code_html.borrow_mut() = Some(html);
            n += 1;
        }
        self.0.truncate(n);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}
