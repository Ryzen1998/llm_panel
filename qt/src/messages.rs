//! `MessageModel`: one chat's messages as rows of blocks (text, code, artifact card, or a user's
//! message), and a reply streamed into the last rows.
//!
//! Streaming goes through the engine's own `api::stream_reply`, here against the scripted server
//! in `fake_server.rs`, never a model server. A worker thread per reply takes what the stream
//! sends and, at most every `TICK`, renders the reply's rows (Markdown and code colouring
//! included); Qt's thread then only swaps in the rows that changed. So the window's thread never
//! parses or colours a reply while it streams, and as each top-level block is a row of its own,
//! it lays out only the last paragraph each time.
use crate::markdown::{self, Block, Kind, Look};
use cxx_qt::{CxxQtThread, CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant};
use llm_panel_engine::api::{self, Event, Sampling};
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::store::{Chat, Message};
use serde_json::json;
use std::cell::RefCell;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QtCore/QAbstractListModel>);
        type QAbstractListModel;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(QString, title, READ, NOTIFY)]
        #[qproperty(bool, streaming, READ, NOTIFY)]
        #[qproperty(i32, messages, READ, NOTIFY)]
        #[qproperty(QString, status, READ, NOTIFY)]
        type MessageModel = super::MessageRust;
    }

    impl cxx_qt::Threading for MessageModel {}

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[inherit]
        fn begin_reset_model(self: Pin<&mut MessageModel>);
        #[inherit]
        fn end_reset_model(self: Pin<&mut MessageModel>);
        #[inherit]
        fn begin_insert_rows(self: Pin<&mut MessageModel>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        fn end_insert_rows(self: Pin<&mut MessageModel>);
        #[inherit]
        fn begin_remove_rows(self: Pin<&mut MessageModel>, parent: &QModelIndex, first: i32, last: i32);
        #[inherit]
        fn end_remove_rows(self: Pin<&mut MessageModel>);
        #[inherit]
        fn index(self: &MessageModel, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
        #[inherit]
        #[qsignal]
        fn data_changed(self: Pin<&mut MessageModel>, top_left: &QModelIndex, bottom_right: &QModelIndex, roles: &QList_i32);
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &MessageModel, index: &QModelIndex, role: i32) -> QVariant;
        #[qinvokable]
        #[cxx_override]
        fn role_names(self: &MessageModel) -> QHash_i32_QByteArray;
        #[qinvokable]
        #[cxx_override]
        fn row_count(self: &MessageModel, parent: &QModelIndex) -> i32;
        /// Shows the chat saved in this file.
        #[qinvokable]
        fn load(self: Pin<&mut MessageModel>, path: &QString);
        /// Sends a message and streams the (scripted) reply.
        #[qinvokable]
        fn send(self: Pin<&mut MessageModel>, text: &QString);
        /// Stops the reply.
        #[qinvokable]
        fn stop(self: Pin<&mut MessageModel>);
        /// The colours and fonts of the rich text, as JSON from `Theme.qml`.
        #[qinvokable]
        fn set_look(self: Pin<&mut MessageModel>, json: &QString);
        /// The artifact in this row as JSON (`kind`, `title`, `source`), or "".
        #[qinvokable]
        fn artifact(self: &MessageModel, row: i32) -> QString;
        /// The row of the n-th artifact card (from 0), or -1.
        #[qinvokable]
        fn artifact_row(self: &MessageModel, n: i32) -> i32;
        /// How long the window's thread spent on each update of the reply, for the test log.
        #[qinvokable]
        fn render_stats(self: &MessageModel) -> QString;
        /// The reply ended: "" or the error.
        #[qsignal]
        fn reply_done(self: Pin<&mut MessageModel>, error: QString);
    }
}

/// How often a streaming reply is re-rendered, at most.
const TICK: Duration = Duration::from_millis(33);

const KIND: i32 = 256;
const HTML: i32 = 257;
const CODE: i32 = 258;
const CODE_HTML: i32 = 259;
const LANG: i32 = 260;
const FIRST: i32 = 261;
const LAST: i32 = 262;
const STREAMING: i32 = 263;
const MSG: i32 = 264;
const TITLE: i32 = 265;
const STATE: i32 = 266;
const LINES: i32 = 267;
const FOOTER: i32 = 268;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowKind {
    User,
    Block(Kind),
}

struct Row {
    kind: RowKind,
    block: Block,
    msg: usize,
    first: bool,
    last: bool,
    streaming: bool,
    footer: String,
    /// The highlighted code, made the first time the row is shown.
    code_html: RefCell<Option<String>>,
}

impl Row {
    fn same(&self, o: &Row) -> bool {
        self.kind == o.kind
            && self.block == o.block
            && (self.msg, self.first, self.last, self.streaming) == (o.msg, o.first, o.last, o.streaming)
            && self.footer == o.footer
    }
}

pub struct MessageRust {
    title: QString,
    streaming: bool,
    messages: i32,
    status: QString,
    look: Look,
    chat: Option<Chat>,
    rows: Vec<Row>,
    /// The reply being streamed (as far as it has been shown), its message's index and the row
    /// where its rows start.
    reply: Message,
    reply_msg: usize,
    reply_row: usize,
    /// Stops the reply's stream (and its worker).
    cancel: Option<Arc<AtomicBool>>,
    /// Which reply updates are for: an update from a reply that was stopped is dropped.
    reply_ticket: u64,
    started: Option<Instant>,
    update_us: Vec<u32>,
}

impl Default for MessageRust {
    fn default() -> Self {
        Self {
            title: QString::default(),
            streaming: false,
            messages: 0,
            status: QString::default(),
            look: Look::default(),
            chat: None,
            rows: Vec::new(),
            reply: Message::default(),
            reply_msg: 0,
            reply_row: 0,
            cancel: None,
            reply_ticket: 0,
            started: None,
            update_us: Vec::new(),
        }
    }
}

/// The rows of one message.
fn rows_of(m: &Message, msg: usize, streaming: bool, look: &Look) -> Vec<Row> {
    let row = |kind: RowKind, block: Block| Row {
        kind,
        block,
        msg,
        first: false,
        last: false,
        streaming,
        footer: String::new(),
        code_html: RefCell::new(None),
    };
    let mut rows: Vec<Row> = if m.role == "user" {
        let html = markdown::plain_html(&m.content);
        vec![row(RowKind::User, Block { kind: Kind::Text, html, code: String::new(), lang: String::new(), title: String::new(), state: "" })]
    } else {
        markdown::blocks(&m.content, streaming, look).into_iter().map(|b| row(RowKind::Block(b.kind), b)).collect()
    };
    if rows.is_empty() {
        // a reply that hasn't said anything yet (or an empty one): one row to hold its place
        rows.push(row(RowKind::Block(Kind::Text), Block { kind: Kind::Text, html: String::new(), code: String::new(), lang: String::new(), title: String::new(), state: "" }));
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

impl qobject::MessageModel {
    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(r) = usize::try_from(index.row()).ok().and_then(|i| self.rows.get(i)) else { return QVariant::default() };
        let s = |v: &str| QVariant::from(&QString::from(v));
        match role {
            KIND => s(match r.kind {
                RowKind::User => "user",
                RowKind::Block(Kind::Text) => "text",
                RowKind::Block(Kind::Code) => "code",
                RowKind::Block(Kind::Artifact) => "artifact",
            }),
            HTML => s(&r.block.html),
            CODE => s(&r.block.code),
            CODE_HTML => {
                if r.kind != RowKind::Block(Kind::Code) {
                    return s("");
                }
                let mut c = r.code_html.borrow_mut();
                let html = c.get_or_insert_with(|| markdown::highlight(&r.block.code, &r.block.lang, &self.look));
                s(html)
            }
            LANG => s(&r.block.lang),
            FIRST => QVariant::from(&r.first),
            LAST => QVariant::from(&r.last),
            STREAMING => QVariant::from(&r.streaming),
            MSG => QVariant::from(&(r.msg as i32)),
            TITLE => s(&r.block.title),
            STATE => s(r.block.state),
            LINES => QVariant::from(&(r.block.code.lines().count() as i32)),
            FOOTER => s(&r.footer),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut h = QHash::<QHashPair_i32_QByteArray>::default();
        for (role, name) in [
            (KIND, "kind"),
            (HTML, "html"),
            (CODE, "code"),
            (CODE_HTML, "codeHtml"),
            (LANG, "lang"),
            (FIRST, "first"),
            (LAST, "last"),
            (STREAMING, "streaming"),
            (MSG, "msg"),
            (TITLE, "title"),
            (STATE, "artState"),
            (LINES, "lines"),
            (FOOTER, "footer"),
        ] {
            h.insert(role, QByteArray::from(name));
        }
        h
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rows.len() as i32
    }

    fn load(mut self: Pin<&mut Self>, path: &QString) {
        self.as_mut().stop();
        let chat = std::fs::read_to_string(path.to_string())
            .ok()
            .and_then(|s| serde_json::from_str::<Chat>(&s).ok());
        let look = self.look.clone();
        let rows: Vec<Row> = chat
            .as_ref()
            .map(|c| c.messages.iter().enumerate().flat_map(|(i, m)| rows_of(m, i, false, &look)).collect())
            .unwrap_or_default();
        let title = chat.as_ref().map(|c| c.title.clone()).unwrap_or_default();
        let n = chat.as_ref().map(|c| c.messages.len()).unwrap_or(0) as i32;
        self.as_mut().begin_reset_model();
        {
            let mut r = self.as_mut().rust_mut();
            r.rows = rows;
            r.chat = chat;
        }
        self.as_mut().end_reset_model();
        self.as_mut().put_title(&title);
        self.as_mut().put_messages(n);
        self.as_mut().put_status("");
    }

    fn send(mut self: Pin<&mut Self>, text: &QString) {
        let text = text.to_string();
        if self.streaming || text.trim().is_empty() || self.chat.is_none() {
            return;
        }
        // the user's message, in this window only (the slice doesn't save)
        let user = Message::user(text, vec![]);
        let (msg, history) = {
            let mut r = self.as_mut().rust_mut();
            let chat = r.chat.as_mut().unwrap();
            chat.messages.push(user.clone());
            let history: Vec<serde_json::Value> = chat
                .messages
                .iter()
                .rev()
                .take(8)
                .rev()
                .map(|m| json!({"role": m.role, "content": m.content}))
                .collect();
            (chat.messages.len() - 1, history)
        };
        let look = self.look.clone();
        let mut rows = rows_of(&user, msg, false, &look);
        let reply = Message { role: "assistant".into(), ..Default::default() };
        let reply_row = self.rows.len() + rows.len();
        rows.extend(rows_of(&reply, msg + 1, true, &look));
        self.as_mut().insert_rows(rows);

        // the engine streams it, from the scripted server
        let profile = crate::fake_server::profile();
        let sampling = Sampling {
            temperature: 0.7,
            top_p: 1.0,
            min_p: 0.0,
            repeat_penalty: 1.0,
            max_tokens: 0,
            seed: None,
            thinking: false,
            effort: Default::default(),
        };
        let api::Stream { rx, cancel } = api::stream_reply(profile, history, sampling, Repaint::new(|| {}));
        let ticket = {
            let mut r = self.as_mut().rust_mut();
            r.reply = reply;
            r.reply_msg = msg + 1;
            r.reply_row = reply_row;
            r.cancel = Some(cancel.clone());
            r.reply_ticket += 1;
            r.started = Some(Instant::now());
            r.update_us.clear();
            r.reply_ticket
        };
        self.as_mut().put_streaming(true);
        self.as_mut().put_messages(msg as i32 + 2);
        self.as_mut().put_status("Writing…");
        let (qt, look) = (self.qt_thread(), self.look.clone());
        std::thread::spawn(move || render_reply_as_it_comes(rx, cancel, msg + 1, look, ticket, qt));
    }

    /// From the reply's worker: the reply so far and its rows. Swaps in the rows that changed.
    fn update(mut self: Pin<&mut Self>, ticket: u64, u: Update) {
        if ticket != self.reply_ticket || !self.streaming {
            return;
        }
        let t = Instant::now();
        let start = self.reply_row;
        self.as_mut().rust_mut().reply = u.reply;
        self.as_mut().replace_from(start, u.rows);
        let us = t.elapsed().as_micros().min(u32::MAX as u128) as u32;
        self.as_mut().rust_mut().update_us.push(us);
        if let Some(end) = u.ended {
            self.as_mut().finish(end.err(), false);
        }
    }

    fn stop(mut self: Pin<&mut Self>) {
        if !self.streaming {
            return;
        }
        {
            let mut r = self.as_mut().rust_mut();
            if let Some(c) = &r.cancel {
                c.store(true, Ordering::Relaxed);
            }
            // an update already on its way is dropped: the reply ends as far as it was shown
            r.reply_ticket += 1;
            r.reply.stopped = true;
        }
        let (start, new) = (self.reply_row, rows_of(&self.reply, self.reply_msg, false, &self.look));
        self.as_mut().replace_from(start, new);
        self.as_mut().finish(None, true);
    }

    /// The reply ended (its last rows are already shown): it joins the chat.
    fn finish(mut self: Pin<&mut Self>, error: Option<String>, stopped: bool) {
        {
            let mut r = self.as_mut().rust_mut();
            r.cancel = None;
            r.reply_ticket += 1;
            r.reply.stopped = stopped;
            r.reply.error = error.clone();
            let reply = r.reply.clone();
            if let Some(chat) = r.chat.as_mut() {
                chat.messages.push(reply);
            }
        }
        let secs = self.started.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
        let status = match &error {
            Some(e) => e.clone(),
            None if stopped => "Stopped".to_string(),
            None => format!("Done in {secs:.1} s"),
        };
        self.as_mut().put_streaming(false);
        self.as_mut().put_status(&status);
        self.as_mut().reply_done(QString::from(error.as_deref().unwrap_or("")));
    }

    fn insert_rows(mut self: Pin<&mut Self>, rows: Vec<Row>) {
        if rows.is_empty() {
            return;
        }
        let first = self.rows.len() as i32;
        let last = first + rows.len() as i32 - 1;
        self.as_mut().begin_insert_rows(&QModelIndex::default(), first, last);
        self.as_mut().rust_mut().rows.extend(rows);
        self.as_mut().end_insert_rows();
    }

    /// Rows `start..` become `new`: changed rows in place, then any added or removed at the end.
    fn replace_from(mut self: Pin<&mut Self>, start: usize, new: Vec<Row>) {
        let old = self.rows.len().saturating_sub(start);
        let common = old.min(new.len());
        let mut new = new.into_iter();
        let (mut lo, mut hi) = (usize::MAX, 0usize);
        for i in 0..common {
            let row = new.next().unwrap();
            if !self.rows[start + i].same(&row) {
                self.as_mut().rust_mut().rows[start + i] = row;
                lo = lo.min(start + i);
                hi = start + i;
            }
        }
        if lo != usize::MAX {
            let a = self.index(lo as i32, 0, &QModelIndex::default());
            let b = self.index(hi as i32, 0, &QModelIndex::default());
            self.as_mut().data_changed(&a, &b, &QList::<i32>::default());
        }
        if old > common {
            let (first, last) = ((start + common) as i32, (start + old - 1) as i32);
            self.as_mut().begin_remove_rows(&QModelIndex::default(), first, last);
            self.as_mut().rust_mut().rows.truncate(start + common);
            self.as_mut().end_remove_rows();
        }
        let rest: Vec<Row> = new.collect();
        self.as_mut().insert_rows(rest);
    }

    fn set_look(mut self: Pin<&mut Self>, json: &QString) {
        let look = Look::from_json(&json.to_string());
        if look == self.look {
            return;
        }
        self.as_mut().rust_mut().look = look;
        // rows already made keep their old colours until the chat is shown again
    }

    fn artifact(&self, row: i32) -> QString {
        let Some(r) = usize::try_from(row).ok().and_then(|i| self.rows.get(i)) else { return QString::default() };
        if r.kind != RowKind::Block(Kind::Artifact) {
            return QString::default();
        }
        let v = json!({"kind": r.block.lang, "title": r.block.title, "source": r.block.code, "state": r.block.state});
        QString::from(v.to_string().as_str())
    }

    fn artifact_row(&self, n: i32) -> i32 {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == RowKind::Block(Kind::Artifact))
            .nth(n.max(0) as usize)
            .map(|(i, _)| i as i32)
            .unwrap_or(-1)
    }

    fn render_stats(&self) -> QString {
        let mut v = self.update_us.clone();
        if v.is_empty() {
            return QString::from("updates=0");
        }
        v.sort_unstable();
        let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
        let s = format!(
            "updates={} on the window's thread p50={}us p95={}us max={}us rows={}",
            v.len(),
            p(0.5),
            p(0.95),
            v[v.len() - 1],
            self.rows.len()
        );
        QString::from(s.as_str())
    }

    fn put_title(mut self: Pin<&mut Self>, t: &str) {
        let t = QString::from(t);
        if self.title != t {
            self.as_mut().rust_mut().title = t;
            self.title_changed();
        }
    }

    fn put_streaming(mut self: Pin<&mut Self>, on: bool) {
        if self.streaming != on {
            self.as_mut().rust_mut().streaming = on;
            self.streaming_changed();
        }
    }

    fn put_messages(mut self: Pin<&mut Self>, n: i32) {
        if self.messages != n {
            self.as_mut().rust_mut().messages = n;
            self.messages_changed();
        }
    }

    fn put_status(mut self: Pin<&mut Self>, s: &str) {
        let s = QString::from(s);
        if self.status != s {
            self.as_mut().rust_mut().status = s;
            self.status_changed();
        }
    }
}

impl Drop for MessageRust {
    fn drop(&mut self) {
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::Relaxed);
        }
    }
}

/// What a reply's worker hands to Qt's thread: the reply so far, its rows, and its end if it came.
struct Update {
    reply: Message,
    rows: Vec<Row>,
    ended: Option<Result<(), String>>,
}

/// A reply's worker: takes what the stream sends; when something came, lets a `TICK`'s worth
/// gather, renders the reply's rows (code coloured here, not in the window) and queues them to
/// Qt's thread. While an update hasn't been shown yet it keeps gathering, so a busy window is
/// never sent a backlog.
fn render_reply_as_it_comes(rx: Receiver<Event>, cancel: Arc<AtomicBool>, msg: usize, look: Look, ticket: u64, qt: CxxQtThread<qobject::MessageModel>) {
    let mut reply = Message { role: "assistant".into(), ..Default::default() };
    let mut ended: Option<Result<(), String>> = None;
    let mut colours = Colours::default();
    let shown = Arc::new(AtomicBool::new(true));
    let mut last = Instant::now();
    let take = |ev: Event, reply: &mut Message, ended: &mut Option<Result<(), String>>| match ev {
        Event::Content(c) => reply.content.push_str(&c),
        Event::Reasoning(t) => reply.reasoning.push_str(&t),
        Event::Speed(t) => reply.tps = Some(t),
        Event::Usage { .. } => {}
        Event::Done(res) => *ended = Some(res),
    };
    let gather = |reply: &mut Message, ended: &mut Option<Result<(), String>>| {
        while ended.is_none() {
            match rx.try_recv() {
                Ok(ev) => take(ev, reply, ended),
                Err(_) => break,
            }
        }
    };
    loop {
        match rx.recv() {
            Ok(ev) => take(ev, &mut reply, &mut ended),
            // the stream's thread ended without saying how: keep what came
            Err(_) => ended = ended.or(Some(Ok(()))),
        }
        if ended.is_none() {
            std::thread::sleep(TICK.saturating_sub(last.elapsed()));
            gather(&mut reply, &mut ended);
        }
        while !shown.load(Ordering::Acquire) && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(4));
            gather(&mut reply, &mut ended);
        }
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if let Some(Err(e)) = &ended {
            reply.error = Some(e.clone());
        }
        let rows = rows_of(&reply, msg, ended.is_none(), &look);
        colours.fill(&rows, &look);
        last = Instant::now();
        shown.store(false, Ordering::Release);
        let (s2, u) = (shown.clone(), Update { reply: reply.clone(), rows, ended: ended.clone() });
        let queued = qt.queue(move |m| {
            s2.store(true, Ordering::Release);
            m.update(ticket, u);
        });
        if queued.is_err() || ended.is_some() {
            return;
        }
    }
}

/// The colouring of a reply's code blocks, kept between renders: only a block that changed
/// (in practice the one still streaming) is coloured again.
#[derive(Default)]
struct Colours(Vec<(String, String, String)>);

impl Colours {
    fn fill(&mut self, rows: &[Row], look: &Look) {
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
}
