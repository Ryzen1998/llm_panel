//! `MessageModel`: one chat as rows of blocks (text, code, an artifact card, a user's message),
//! and what the Chat screen does with it: send (with files and pasted pictures), stop, try again,
//! versions, edits, compacting, Remember this, the chat's instructions and its title.
//!
//! The chat itself is on the chat thread (`hub.rs`: the engine's core, in `session.rs`). This
//! model sends it commands and takes in what comes back: the rows that changed, made (Markdown
//! parsed, a streaming reply's code coloured) over there. So the window's thread never reads,
//! parses or colours a chat while a reply streams, and as each top-level block is a row of its
//! own, it lays out only the last paragraph each time.
use crate::hub::{self, Msg, hub};
use crate::markdown::{self, Kind, Look};
use crate::rows::{self, Row, RowKind};
use crate::session::{Act, ViewUpdate};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant};
use llm_panel_engine::store::{self, Attachment};
use serde_json::json;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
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
        #[qproperty(QString, chat_id, READ, NOTIFY)]
        #[qproperty(QString, instructions, READ, NOTIFY)]
        // a temporary chat: not saved, listed or searched until `saveChat`
        #[qproperty(bool, temporary, READ, NOTIFY)]
        #[qproperty(i32, chat_tokens, READ, NOTIFY)]
        #[qproperty(bool, compacting, READ, NOTIFY)]
        #[qproperty(QString, attachments, READ, NOTIFY)]
        #[qproperty(bool, attaching, READ, NOTIFY)]
        // A message sent during a reply, waiting for it to end ("" for none): it goes out when
        // the reply ends well, else back to the composer (`sendRejected`).
        #[qproperty(QString, held, READ, NOTIFY)]
        // the message being edited (`beginEdit`): the next `send` takes its place, or -1
        #[qproperty(i32, editing, READ, NOTIFY)]
        type MessageModel = super::MessageRust;
    }

    impl cxx_qt::Threading for MessageModel {}
    impl cxx_qt::Initialize for MessageModel {}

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
        /// Shows the chat saved in this file (`ChatListModel.path`).
        #[qinvokable]
        fn load(self: Pin<&mut MessageModel>, path: &QString);
        /// Shows the chat with this id (`ChatListModel`'s `chatId`).
        #[qinvokable]
        fn open(self: Pin<&mut MessageModel>, id: &QString);
        /// A new, empty chat (it is saved once it has a message).
        #[qinvokable]
        fn new_chat(self: Pin<&mut MessageModel>);
        /// A temporary chat: never written to disk until `saveChat`; opening another chat or
        /// starting a new one drops it, and stops its reply.
        #[qinvokable]
        fn new_temp_chat(self: Pin<&mut MessageModel>);
        /// Keeps the temporary chat: saved and listed from now on.
        #[qinvokable]
        fn save_chat(self: Pin<&mut MessageModel>);
        /// Sends a message with the attachments added so far (starting a chat if none is shown).
        /// During a reply it is held, and goes out when the reply ends (`held`).
        #[qinvokable]
        fn send(self: Pin<&mut MessageModel>, text: &QString);
        /// The held message back to the composer, unsent (`sendRejected` with no reason).
        #[qinvokable]
        fn unhold(self: Pin<&mut MessageModel>);
        /// Message `msg` as the user copies it: a reply as Markdown, its artifacts as code.
        #[qinvokable]
        fn copy_text(self: &MessageModel, msg: i32) -> QString;
        /// What Remember this starts from: the words of message `msg` (its prose: not its code or an
        /// artifact's source) made one line, cut as the egui app cuts it.
        #[qinvokable]
        fn draft_fact(self: &MessageModel, msg: i32) -> QString;
        /// The versions of the artifact with this id, in order: JSON `[{"row", "version", "same",
        /// "done"}]`, `same` where the source is `source` (Try again and an edit put another in its
        /// place under the same number).
        #[qinvokable]
        fn artifact_versions(self: &MessageModel, id: &QString, source: &QString) -> QString;
        /// The last reply (the message of the last row that isn't the user's), or -1.
        #[qinvokable]
        fn last_reply(self: &MessageModel) -> i32;
        /// The last message the user sent, or -1.
        #[qinvokable]
        fn last_sent(self: &MessageModel) -> i32;
        /// The first row of message `msg`, or -1.
        #[qinvokable]
        fn first_row(self: &MessageModel, msg: i32) -> i32;
        /// The rows whose words hold this text (any case), in order: JSON `[row, …]`.
        #[qinvokable]
        fn find(self: &MessageModel, text: &QString) -> QString;
        /// Sends this text in place of message `msg` (the user's), as a new version of it.
        #[qinvokable]
        fn edit(self: Pin<&mut MessageModel>, msg: i32, text: &QString);
        /// Starts editing message `msg` (the user's): its words, for the composer, and its
        /// attachments in place of those added so far. The next `send` makes a new version of it.
        #[qinvokable]
        fn begin_edit(self: Pin<&mut MessageModel>, msg: i32) -> QString;
        /// Leaves the edit; the attachments added before it are back.
        #[qinvokable]
        fn cancel_edit(self: Pin<&mut MessageModel>);
        /// Asks for a reply to the last message when it is the user's and has none.
        #[qinvokable]
        fn reply(self: Pin<&mut MessageModel>);
        /// Attachment `index` of message `msg` (-1: of those added to the next one): a picture as a
        /// data URL, a file's text.
        #[qinvokable]
        fn attachment_content(self: &MessageModel, msg: i32, index: i32) -> QString;
        /// The summary that stands for the older messages, as `MessageBody` takes it
        /// (`markdown::blocks_json`).
        #[qinvokable]
        fn summary(self: &MessageModel) -> QString;
        /// The summary as the model wrote it, to copy.
        #[qinvokable]
        fn summary_text(self: &MessageModel) -> QString;
        /// Stops the reply (or the compaction, or a send waiting for the model).
        #[qinvokable]
        fn stop(self: Pin<&mut MessageModel>);
        /// Asks for a new version of reply `msg`.
        #[qinvokable]
        fn retry(self: Pin<&mut MessageModel>, msg: i32);
        /// Shows version `version` (from 0) of message `msg`.
        #[qinvokable]
        fn switch_branch(self: Pin<&mut MessageModel>, msg: i32, version: i32);
        /// Compacts the chat: the model summarizes it, and later replies see the summary.
        #[qinvokable]
        fn compact(self: Pin<&mut MessageModel>);
        /// Adds this fact, from message `msg`, to the memory note.
        #[qinvokable]
        fn remember(self: Pin<&mut MessageModel>, msg: i32, fact: &QString);
        /// Takes a fact saved from message `msg` out of the memory note.
        #[qinvokable]
        fn forget(self: Pin<&mut MessageModel>, msg: i32, fact: &QString);
        /// Asks the model to write message `msg` as one fact for the memory note (`factSuggested`).
        #[qinvokable]
        fn suggest_fact(self: Pin<&mut MessageModel>, msg: i32);
        /// The chat's own instructions (its system prompt).
        #[qinvokable]
        fn set_instructions(self: Pin<&mut MessageModel>, text: &QString);
        /// Asks the model for a title for the chat.
        #[qinvokable]
        fn gen_title(self: Pin<&mut MessageModel>);
        /// Saves the chat as Markdown to this file (a path or a file URL).
        #[qinvokable]
        fn export_chat(self: Pin<&mut MessageModel>, path: &QString, overwrite: bool);
        /// Adds files (paths or file URLs, one a line) to the next message.
        #[qinvokable]
        fn attach(self: Pin<&mut MessageModel>, urls: &QString);
        /// Adds the picture or files on the clipboard to the next message; false if it holds
        /// neither (then paste the text as usual).
        #[qinvokable]
        fn paste_attachments(self: Pin<&mut MessageModel>) -> bool;
        #[qinvokable]
        fn remove_attachment(self: Pin<&mut MessageModel>, index: i32);
        /// A picture added so far, as a data URL for its thumbnail ("" for a file).
        #[qinvokable]
        fn attachment_preview(self: &MessageModel, index: i32) -> QString;
        #[qinvokable]
        fn clear_attachments(self: Pin<&mut MessageModel>);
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
        /// What was on its way (a reply, a send, a compaction) ended: "" or what went wrong.
        #[qsignal]
        fn reply_done(self: Pin<&mut MessageModel>, error: QString);
        /// A message wasn't sent: its text, to put back in the composer (its attachments are back
        /// in `attachments`), and why.
        #[qsignal]
        fn send_rejected(self: Pin<&mut MessageModel>, text: QString, reason: QString, edit: bool);
        /// The fact the model suggests for message `msg` (`suggestFact`).
        #[qsignal]
        fn fact_suggested(self: Pin<&mut MessageModel>, msg: i32, fact: QString);
    }
}

/// How long opening a chat waits for its rows before it lets the window go on (they come later).
const OPEN_WAIT: Duration = Duration::from_secs(3);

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
const REASONING: i32 = 269;
const THINK_SECS: i32 = 270;
const THINKING: i32 = 271;
const SPEED: i32 = 272;
const VERSIONS: i32 = 273;
const VERSION: i32 = 274;
const FILES: i32 = 275;
const REMEMBERED: i32 = 276;
const ERROR: i32 = 277;
const STOPPED: i32 = 278;
const COMPACTED: i32 = 279;
const ART_ID: i32 = 280;
/// Remember this starts from at most this much of the message (as in the egui app).
const DRAFT_CHARS: usize = 280;
const ART_VERSION: i32 = 281;
const ART_VERSIONS: i32 = 282;
const MINE: i32 = 283;

pub struct MessageRust {
    title: QString,
    streaming: bool,
    messages: i32,
    status: QString,
    chat_id: QString,
    instructions: QString,
    temporary: bool,
    chat_tokens: i32,
    compacting: bool,
    attachments: QString,
    attaching: bool,
    held: QString,
    editing: i32,
    /// The attachments added before an edit began: they come back when it ends.
    stash: Vec<Attachment>,
    /// This model's id with the chat thread.
    view: u64,
    look: Look,
    rows: Vec<Row>,
    /// The last update taken in, and whether a full one was asked for (one went missing).
    seq: u64,
    resyncing: bool,
    /// Commands are numbered: an update says which it has seen.
    cmd: u64,
    /// A command that puts something on its way (a send): `streaming` until an update has seen it.
    awaiting: Option<u64>,
    /// The attachments for the next message, and how many loads of them are still running.
    pending: Vec<Attachment>,
    loading: usize,
    update_us: Vec<u32>,
}

impl Default for MessageRust {
    fn default() -> Self {
        Self {
            title: QString::default(),
            streaming: false,
            messages: 0,
            status: QString::default(),
            chat_id: QString::default(),
            instructions: QString::default(),
            temporary: false,
            chat_tokens: 0,
            compacting: false,
            attachments: QString::from("[]"),
            attaching: false,
            held: QString::default(),
            editing: -1,
            stash: Vec::new(),
            view: 0,
            look: Look::default(),
            rows: Vec::new(),
            seq: 0,
            resyncing: false,
            cmd: 0,
            awaiting: None,
            pending: Vec::new(),
            loading: 0,
            update_us: Vec::new(),
        }
    }
}

impl Drop for MessageRust {
    fn drop(&mut self) {
        if self.view != 0 {
            hub::post(Msg::Gone(self.view));
        }
    }
}

impl cxx_qt::Initialize for qobject::MessageModel {
    fn initialize(mut self: Pin<&mut Self>) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.as_mut().rust_mut().view = id;
        hub().send(Msg::View(id, self.qt_thread()));
    }
}

/// Where the files to attach come from.
enum Source {
    Files(Vec<PathBuf>),
    Png(Vec<u8>),
}

/// A local path from a path or a `file://` URL (as QML's file dialogs give them).
pub fn local_path(s: &str) -> Option<PathBuf> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let Some(rest) = s.strip_prefix("file://") else { return Some(PathBuf::from(s)) };
    // file:///home/… (or file://localhost/…); percent-escapes decoded
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[i], bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    let s = String::from_utf8_lossy(&out).into_owned();
    // file:///C:/… is C:/… on Windows
    #[cfg(windows)]
    let s = s.strip_prefix('/').filter(|r| r.as_bytes().get(1) == Some(&b':')).map(String::from).unwrap_or(s);
    Some(PathBuf::from(s))
}

impl qobject::MessageModel {
    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(r) = usize::try_from(index.row()).ok().and_then(|i| self.rows.get(i)) else { return QVariant::default() };
        let s = |v: &str| QVariant::from(&QString::from(v));
        let h = &r.head;
        match role {
            KIND => s(r.kind.delegate()),
            HTML => s(&r.block.html),
            CODE => s(&r.block.code),
            CODE_HTML => {
                if !r.kind.is_code() {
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
            MINE => QVariant::from(&r.kind.is_user()),
            LINES => QVariant::from(&(r.block.code.lines().count() as i32)),
            REASONING => s(&h.reasoning),
            THINK_SECS => QVariant::from(&h.think_secs.unwrap_or(-1.0)),
            THINKING => QVariant::from(&h.thinking),
            SPEED => s(&h.speed),
            VERSIONS => QVariant::from(&(h.versions as i32)),
            VERSION => QVariant::from(&(h.version as i32)),
            FILES => s(&h.files),
            REMEMBERED => s(&h.remembered),
            ERROR => s(&h.error),
            STOPPED => QVariant::from(&h.stopped),
            COMPACTED => QVariant::from(&h.compacted),
            ART_ID => s(&r.block.id),
            ART_VERSION => QVariant::from(&(r.art_version as i32)),
            ART_VERSIONS => QVariant::from(&(r.art_versions as i32)),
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
            (MINE, "mine"),
            (REASONING, "reasoning"),
            (THINK_SECS, "thinkSecs"),
            (THINKING, "thinking"),
            (SPEED, "speed"),
            (VERSIONS, "versions"),
            (VERSION, "version"),
            (FILES, "files"),
            (REMEMBERED, "remembered"),
            (ERROR, "error"),
            (STOPPED, "stopped"),
            (COMPACTED, "compacted"),
            (ART_ID, "artId"),
            (ART_VERSION, "artVersion"),
            (ART_VERSIONS, "artVersions"),
        ] {
            h.insert(role, QByteArray::from(name));
        }
        h
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rows.len() as i32
    }

    fn next_cmd(mut self: Pin<&mut Self>) -> u64 {
        let mut r = self.as_mut().rust_mut();
        r.cmd += 1;
        r.cmd
    }

    fn load(self: Pin<&mut Self>, path: &QString) {
        let path = path.to_string();
        let id = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        self.open(&QString::from(id.as_str()));
    }

    fn open(mut self: Pin<&mut Self>, id: &QString) {
        let (id, view) = (id.to_string(), self.view);
        let cmd = self.as_mut().next_cmd();
        // waits for the rows, so the window shows the chat as soon as it is asked to
        if let Some(u) = hub().ask(|reply| Msg::Open { view, id, cmd, reply }, OPEN_WAIT) {
            self.as_mut().apply(u);
        }
    }

    fn new_chat(mut self: Pin<&mut Self>) {
        let cmd = self.as_mut().next_cmd();
        hub().send(Msg::NewChat { view: self.view, cmd });
    }

    fn new_temp_chat(mut self: Pin<&mut Self>) {
        let cmd = self.as_mut().next_cmd();
        hub().send(Msg::NewTempChat { view: self.view, cmd });
    }

    fn save_chat(self: Pin<&mut Self>) {
        if self.temporary {
            self.act(Act::Save, false);
        }
    }

    fn send(self: Pin<&mut Self>, text: &QString) {
        let edit = usize::try_from(self.editing).ok();
        self.send_as(text.to_string(), edit);
    }

    fn begin_edit(mut self: Pin<&mut Self>, msg: i32) -> QString {
        let Ok(m) = usize::try_from(msg) else { return QString::default() };
        let view = self.view;
        let Some(atts) = hub().ask(|reply| Msg::Files { view, msg: m, reply }, Duration::from_secs(2)) else { return QString::default() };
        {
            let mut r = self.as_mut().rust_mut();
            let before = std::mem::replace(&mut r.pending, atts);
            // (from one edit to another: what was added before the first one stays put by)
            if r.editing < 0 {
                r.stash = before;
            }
        }
        self.as_mut().put_editing(msg);
        self.as_mut().put_attachments();
        self.copy_text(msg)
    }

    fn cancel_edit(mut self: Pin<&mut Self>) {
        if self.editing < 0 {
            return;
        }
        self.as_mut().end_edit(false);
        self.as_mut().put_attachments();
    }

    /// The edit is over: what was added before it is back (`keep`: after what the edit had).
    fn end_edit(mut self: Pin<&mut Self>, keep: bool) {
        {
            let mut r = self.as_mut().rust_mut();
            let stash = std::mem::take(&mut r.stash);
            if !keep {
                r.pending.clear();
            }
            r.pending.extend(stash);
        }
        self.as_mut().put_editing(-1);
    }

    fn put_editing(mut self: Pin<&mut Self>, msg: i32) {
        if self.editing != msg {
            self.as_mut().rust_mut().editing = msg;
            self.editing_changed();
        }
    }

    fn reply(mut self: Pin<&mut Self>) {
        if self.streaming {
            return;
        }
        self.as_mut().rust_mut().update_us.clear();
        self.act(Act::Reply, true);
    }

    fn attachment_content(&self, msg: i32, index: i32) -> QString {
        let Ok(i) = usize::try_from(index) else { return QString::default() };
        let of = |a: &Attachment| match a.kind.as_str() {
            "image" if a.data.is_empty() => QString::default(),
            "image" => QString::from(format!("data:image/jpeg;base64,{}", a.data).as_str()),
            _ => QString::from(a.text.as_str()),
        };
        let Ok(msg) = usize::try_from(msg) else { return self.pending.get(i).map(of).unwrap_or_default() };
        let view = self.view;
        let atts = hub().ask(|reply| Msg::Files { view, msg, reply }, Duration::from_secs(2)).unwrap_or_default();
        atts.get(i).map(of).unwrap_or_default()
    }

    fn summary_text(&self) -> QString {
        let view = self.view;
        QString::from(hub().ask(|reply| Msg::Summary { view, reply }, Duration::from_secs(2)).unwrap_or_default().as_str())
    }

    fn summary(&self) -> QString {
        let text = self.summary_text().to_string();
        let blocks = markdown::blocks(&text, false, &self.look);
        QString::from(markdown::blocks_json(&blocks, false, |b| markdown::highlight(&b.code, &b.lang, &self.look)).as_str())
    }

    fn edit(self: Pin<&mut Self>, msg: i32, text: &QString) {
        let Ok(msg) = usize::try_from(msg) else { return };
        self.send_as(text.to_string(), Some(msg));
    }

    fn send_as(mut self: Pin<&mut Self>, text: String, edit: Option<usize>) {
        if self.attaching {
            self.as_mut().put_status("Wait for the attachments to load");
            return;
        }
        if text.trim().is_empty() && self.pending.is_empty() {
            return;
        }
        let atts = std::mem::take(&mut self.as_mut().rust_mut().pending);
        if self.editing >= 0 {
            self.as_mut().end_edit(false);
        }
        let cmd = self.as_mut().next_cmd();
        {
            let mut r = self.as_mut().rust_mut();
            r.awaiting = Some(cmd);
            r.update_us.clear();
        }
        self.as_mut().put_attachments();
        // (during a reply it is held: the reply's status stays)
        if !self.streaming {
            self.as_mut().put_streaming(true);
            self.as_mut().put_status("Sending…");
        }
        hub().send(Msg::Send { view: self.view, text, atts, edit, cmd });
    }

    fn attachment_preview(&self, index: i32) -> QString {
        let a = usize::try_from(index).ok().and_then(|i| self.pending.get(i));
        match a {
            Some(a) if a.kind == "image" && !a.data.is_empty() => QString::from(format!("data:image/jpeg;base64,{}", a.data).as_str()),
            _ => QString::default(),
        }
    }

    fn unhold(self: Pin<&mut Self>) {
        self.act(Act::Unhold, false);
    }

    fn copy_text(&self, msg: i32) -> QString {
        let Ok(msg) = usize::try_from(msg) else { return QString::default() };
        let view = self.view;
        let text = hub().ask(|reply| Msg::Text { view, msg, reply }, Duration::from_secs(2)).unwrap_or_default();
        QString::from(text.as_str())
    }

    fn draft_fact(&self, msg: i32) -> QString {
        let Ok(m) = usize::try_from(msg) else { return QString::default() };
        // a message of nothing but code: all of it, as the egui app drafts
        let text = draft_words(&self.rows, m).unwrap_or_else(|| self.copy_text(msg).to_string());
        QString::from(llm_panel_engine::memory::draft_from(&text, DRAFT_CHARS).as_str())
    }

    fn artifact_versions(&self, id: &QString, source: &QString) -> QString {
        QString::from(versions_of(&self.rows, &id.to_string(), &source.to_string()).to_string().as_str())
    }

    fn last_reply(&self) -> i32 {
        self.rows.iter().rev().find(|r| !r.kind.is_user()).map(|r| r.msg as i32).unwrap_or(-1)
    }

    fn last_sent(&self) -> i32 {
        self.rows.iter().rev().find(|r| r.kind.is_user()).map(|r| r.msg as i32).unwrap_or(-1)
    }

    fn first_row(&self, msg: i32) -> i32 {
        let Ok(msg) = usize::try_from(msg) else { return -1 };
        self.rows.iter().position(|r| r.msg == msg).map(|i| i as i32).unwrap_or(-1)
    }

    fn find(&self, text: &QString) -> QString {
        let rows = find_rows(&self.rows, &text.to_string());
        QString::from(json!(rows).to_string().as_str())
    }

    /// A command about this chat. `busy`: it puts something on its way (`streaming` from now).
    fn act(mut self: Pin<&mut Self>, act: Act, busy: bool) {
        let cmd = self.as_mut().next_cmd();
        if busy && !self.streaming {
            self.as_mut().rust_mut().awaiting = Some(cmd);
            self.as_mut().put_streaming(true);
        }
        hub().send(Msg::Act { view: self.view, cmd, act });
    }

    fn stop(self: Pin<&mut Self>) {
        self.act(Act::Stop, false);
    }

    fn retry(mut self: Pin<&mut Self>, msg: i32) {
        let Ok(msg) = usize::try_from(msg) else { return };
        if self.streaming {
            return;
        }
        self.as_mut().rust_mut().update_us.clear();
        self.act(Act::Retry(msg), true);
    }

    fn switch_branch(self: Pin<&mut Self>, msg: i32, version: i32) {
        let (Ok(msg), Ok(version)) = (usize::try_from(msg), usize::try_from(version)) else { return };
        self.act(Act::Branch(msg, version), false);
    }

    fn compact(self: Pin<&mut Self>) {
        if self.streaming {
            return;
        }
        self.act(Act::Compact, true);
    }

    fn remember(self: Pin<&mut Self>, msg: i32, fact: &QString) {
        let Ok(msg) = usize::try_from(msg) else { return };
        self.act(Act::Remember(msg, fact.to_string()), false);
    }

    fn forget(self: Pin<&mut Self>, msg: i32, fact: &QString) {
        let Ok(msg) = usize::try_from(msg) else { return };
        self.act(Act::Forget(msg, fact.to_string()), false);
    }

    fn suggest_fact(self: Pin<&mut Self>, msg: i32) {
        let Ok(msg) = usize::try_from(msg) else { return };
        self.act(Act::SuggestFact(msg), false);
    }

    fn set_instructions(self: Pin<&mut Self>, text: &QString) {
        self.act(Act::Instructions(text.to_string()), false);
    }

    fn gen_title(self: Pin<&mut Self>) {
        self.act(Act::GenTitle, false);
    }

    fn export_chat(self: Pin<&mut Self>, path: &QString, overwrite: bool) {
        let Some(p) = local_path(&path.to_string()) else { return };
        self.act(Act::Export(p.to_string_lossy().into_owned(), overwrite), false);
    }

    fn attach(self: Pin<&mut Self>, urls: &QString) {
        let paths: Vec<PathBuf> = urls.to_string().lines().filter_map(local_path).collect();
        if !paths.is_empty() {
            self.load_attachments(Source::Files(paths));
        }
    }

    fn paste_attachments(self: Pin<&mut Self>) -> bool {
        let png = crate::start::ffi::clipboard_image_png();
        if !png.is_empty() {
            self.load_attachments(Source::Png(png));
            return true;
        }
        let files: Vec<PathBuf> = crate::start::ffi::clipboard_files().lines().map(PathBuf::from).collect();
        if files.is_empty() {
            return false;
        }
        self.load_attachments(Source::Files(files));
        true
    }

    /// Reads attachments on a thread of their own (a PDF or a big picture takes a while).
    fn load_attachments(mut self: Pin<&mut Self>, src: Source) {
        let qt = self.qt_thread();
        self.as_mut().rust_mut().loading += 1;
        self.as_mut().put_attaching(true);
        std::thread::spawn(move || {
            let got: Vec<Result<Attachment, String>> = match src {
                Source::Files(paths) => paths.iter().map(|p| store::attachment_from_path(p)).collect(),
                // (the egui app's name for a pasted picture: it is sent as a JPEG)
                Source::Png(bytes) => vec![store::image_attachment_from_bytes(&bytes, "pasted image.jpg".into())],
            };
            let _ = qt.queue(move |m| m.attachments_loaded(got));
        });
    }

    fn attachments_loaded(mut self: Pin<&mut Self>, got: Vec<Result<Attachment, String>>) {
        let mut errors = Vec::new();
        {
            let mut r = self.as_mut().rust_mut();
            r.loading = r.loading.saturating_sub(1);
            for a in got {
                match a {
                    Ok(a) => r.pending.push(a),
                    Err(e) => errors.push(e),
                }
            }
        }
        for e in errors {
            hub().send(Msg::Toast(format!("Couldn't attach {e}"), true));
        }
        let busy = self.loading > 0;
        self.as_mut().put_attaching(busy);
        self.as_mut().put_attachments();
    }

    fn remove_attachment(mut self: Pin<&mut Self>, index: i32) {
        let Ok(i) = usize::try_from(index) else { return };
        if i < self.pending.len() {
            self.as_mut().rust_mut().pending.remove(i);
            self.as_mut().put_attachments();
        }
    }

    fn clear_attachments(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().pending.clear();
        self.as_mut().put_attachments();
    }

    fn set_look(mut self: Pin<&mut Self>, json: &QString) {
        let look = Look::from_json(&json.to_string());
        if look == self.look {
            return;
        }
        self.as_mut().rust_mut().look = look.clone();
        // the chat thread makes the rows again with it
        hub().send(Msg::Look(look));
    }

    fn artifact(&self, row: i32) -> QString {
        let Some(r) = usize::try_from(row).ok().and_then(|i| self.rows.get(i)) else { return QString::default() };
        if r.kind != RowKind::Block(Kind::Artifact) {
            return QString::default();
        }
        let v = json!({
            "kind": r.block.lang,
            "title": r.block.title,
            "source": r.block.code,
            "state": r.block.state,
            "id": r.block.id,
            "version": r.art_version,
            "versions": r.art_versions,
            "row": row,
        });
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

    /// From the chat thread: the chat as it changed.
    pub fn apply(mut self: Pin<&mut Self>, u: ViewUpdate) {
        let (ack, cost, t) = (u.ack.clone(), u.cost.clone(), Instant::now());
        self.as_mut().take_in(u);
        cost.store(t.elapsed().as_micros().min(u32::MAX as u128) as u32, Ordering::Relaxed);
        ack.store(true, Ordering::Release);
    }

    fn take_in(mut self: Pin<&mut Self>, u: ViewUpdate) {
        if u.seq <= self.seq {
            return; // older than one already taken in
        }
        if !u.reset && u.seq != self.seq + 1 {
            // one went missing: all the rows again, please (until then, nothing from here on)
            if !self.resyncing {
                self.as_mut().rust_mut().resyncing = true;
                hub().send(Msg::Resync(self.view));
            }
            return;
        }
        let t = Instant::now();
        if u.reset {
            self.as_mut().begin_reset_model();
            self.as_mut().rust_mut().rows = u.rows;
            self.as_mut().end_reset_model();
        } else {
            self.as_mut().replace_from(u.start, u.rows);
            if u.relook {
                self.as_mut().colour_again();
            }
            if u.streaming || u.done.is_some() {
                let us = t.elapsed().as_micros().min(u32::MAX as u128) as u32;
                self.as_mut().rust_mut().update_us.push(us);
            }
        }
        {
            let mut r = self.as_mut().rust_mut();
            r.seq = u.seq;
            if u.reset {
                r.resyncing = false;
            }
            if r.awaiting.is_some_and(|a| u.cmd >= a) {
                r.awaiting = None;
            }
        }
        self.as_mut().put_title(&u.title);
        // an edit was of the chat before: what it had stays in the composer as a new message
        if self.editing >= 0 && self.chat_id.to_string() != u.chat_id {
            self.as_mut().end_edit(true);
            self.as_mut().put_attachments();
        }
        self.as_mut().put_chat_id(&u.chat_id);
        self.as_mut().put_instructions(&u.system);
        if self.temporary != u.temporary {
            self.as_mut().rust_mut().temporary = u.temporary;
            self.as_mut().temporary_changed();
        }
        self.as_mut().put_messages(u.messages as i32);
        self.as_mut().put_chat_tokens(u.chat_tokens.min(i32::MAX as u64) as i32);
        self.as_mut().put_compacting(u.compacting);
        self.as_mut().put_status(&u.status);
        let held = QString::from(u.held.as_str());
        if self.held != held {
            self.as_mut().rust_mut().held = held;
            self.as_mut().held_changed();
        }
        let busy = u.streaming || self.awaiting.is_some();
        self.as_mut().put_streaming(busy);
        if let Some(e) = u.done {
            self.as_mut().reply_done(QString::from(e.as_str()));
        }
    }

    /// Every code row loses its colours; those on the screen ask for new ones.
    fn colour_again(mut self: Pin<&mut Self>) {
        for r in &self.rows {
            r.code_html.take();
        }
        let mut roles = QList::<i32>::default();
        roles.append(CODE_HTML);
        let root = QModelIndex::default();
        for i in (0..self.rows.len()).filter(|i| self.rows[*i].kind.is_code()).collect::<Vec<_>>() {
            let at = self.index(i as i32, 0, &root);
            self.as_mut().data_changed(&at, &at, &roles);
        }
    }

    /// From the chat thread: a message that wasn't sent. Its attachments go back to the composer.
    /// `edit`: it was to take the place of this message of this chat.
    pub fn rejected(mut self: Pin<&mut Self>, text: String, atts: Vec<Attachment>, edit: Option<(String, usize)>, reason: String) {
        let again = edit.filter(|(c, _)| self.editing < 0 && *c == self.chat_id.to_string());
        let is_edit = again.is_some();
        if let Some((_, msg)) = again {
            // still an edit of that message
            let mut r = self.as_mut().rust_mut();
            r.stash = std::mem::take(&mut r.pending);
            drop(r);
            self.as_mut().put_editing(msg as i32);
        }
        if !atts.is_empty() {
            let mut r = self.as_mut().rust_mut();
            // (while another message is edited they wait with the draft)
            let other = r.editing >= 0 && !is_edit;
            let to = if other { &mut r.stash } else { &mut r.pending };
            to.splice(0..0, atts);
        }
        self.as_mut().put_attachments();
        self.as_mut().send_rejected(QString::from(text.as_str()), QString::from(reason.as_str()), is_edit);
    }

    /// From the chat thread: the fact suggested for a message.
    pub fn fact(self: Pin<&mut Self>, msg: usize, fact: String) {
        self.fact_suggested(msg as i32, QString::from(fact.as_str()));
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

    /// Rows `start..` become `new` (`rows::change`): changed rows in place, then those that go and
    /// those that come. The list lays itself out once, after all of it.
    fn replace_from(mut self: Pin<&mut Self>, start: usize, new: Vec<Row>) {
        let c = rows::change(&self.rows, start, new);
        if let (Some((lo, _)), Some((hi, _))) = (c.set.first(), c.set.last()) {
            let a = self.index(*lo as i32, 0, &QModelIndex::default());
            let b = self.index(*hi as i32, 0, &QModelIndex::default());
            for (i, row) in c.set {
                self.as_mut().rust_mut().rows[i] = row;
            }
            self.as_mut().data_changed(&a, &b, &QList::<i32>::default());
        }
        if self.rows.len() > c.keep {
            let (first, last) = (c.keep as i32, self.rows.len() as i32 - 1);
            self.as_mut().begin_remove_rows(&QModelIndex::default(), first, last);
            self.as_mut().rust_mut().rows.truncate(c.keep);
            self.as_mut().end_remove_rows();
        }
        self.as_mut().insert_rows(c.insert);
    }

    fn put_attachments(mut self: Pin<&mut Self>) {
        // (a picture's bytes are base64)
        let size = |a: &Attachment| if a.kind == "image" { a.data.len() / 4 * 3 } else { a.text.len() };
        let v: Vec<_> = self.pending.iter().map(|a| json!({"name": a.name, "kind": a.kind, "size": size(a)})).collect();
        let s = QString::from(json!(v).to_string().as_str());
        if self.attachments != s {
            self.as_mut().rust_mut().attachments = s;
            self.attachments_changed();
        }
    }

    fn put_title(mut self: Pin<&mut Self>, t: &str) {
        let t = QString::from(t);
        if self.title != t {
            self.as_mut().rust_mut().title = t;
            self.title_changed();
        }
    }

    fn put_chat_id(mut self: Pin<&mut Self>, t: &str) {
        let t = QString::from(t);
        if self.chat_id != t {
            self.as_mut().rust_mut().chat_id = t;
            self.chat_id_changed();
        }
    }

    fn put_instructions(mut self: Pin<&mut Self>, t: &str) {
        let t = QString::from(t);
        if self.instructions != t {
            self.as_mut().rust_mut().instructions = t;
            self.instructions_changed();
        }
    }

    fn put_streaming(mut self: Pin<&mut Self>, on: bool) {
        if self.streaming != on {
            self.as_mut().rust_mut().streaming = on;
            self.streaming_changed();
        }
    }

    fn put_compacting(mut self: Pin<&mut Self>, on: bool) {
        if self.compacting != on {
            self.as_mut().rust_mut().compacting = on;
            self.compacting_changed();
        }
    }

    fn put_attaching(mut self: Pin<&mut Self>, on: bool) {
        if self.attaching != on {
            self.as_mut().rust_mut().attaching = on;
            self.attaching_changed();
        }
    }

    fn put_messages(mut self: Pin<&mut Self>, n: i32) {
        if self.messages != n {
            self.as_mut().rust_mut().messages = n;
            self.messages_changed();
        }
    }

    fn put_chat_tokens(mut self: Pin<&mut Self>, n: i32) {
        if self.chat_tokens != n {
            self.as_mut().rust_mut().chat_tokens = n;
            self.chat_tokens_changed();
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

/// The rows whose words hold `text` (any case): a message's words, a code block's code, an
/// artifact's title.
fn find_rows(rows: &[Row], text: &str) -> Vec<usize> {
    let want = text.trim().to_lowercase();
    if want.is_empty() {
        return Vec::new();
    }
    rows.iter()
        .enumerate()
        .filter(|(_, r)| {
            let words = match r.kind {
                RowKind::User | RowKind::Block(Kind::Text) => plain(&r.block.html),
                RowKind::UserCode | RowKind::Block(Kind::Code) => r.block.code.clone(),
                RowKind::Block(Kind::Artifact) => r.block.title.clone(),
            };
            words.to_lowercase().contains(&want)
        })
        .map(|(i, _)| i)
        .collect()
}

/// The words of the rich text the rows hold: tags out, the entities `markdown.rs` writes decoded.
fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    words(&out)
}

/// The words of a row as they read: as `plain`, but a tag inside a line (bold, a link, inline code)
/// leaves no space, so "<b>50 minutes</b>," reads "50 minutes,".
fn prose(html: &str) -> String {
    const BLOCK: &[&str] = &[
        "p", "br", "li", "ul", "ol", "td", "th", "tr", "table", "blockquote", "h1", "h2", "h3", "h4", "h5", "h6", "div", "pre", "hr",
    ];
    // (inline code's padding)
    let html = html.replace("&nbsp;<code", "<code").replace("</code>&nbsp;", "</code>");
    let mut out = String::with_capacity(html.len());
    let mut tag: Option<String> = None;
    for c in html.chars() {
        match tag.as_mut() {
            None if c == '<' => tag = Some(String::new()),
            None => out.push(c),
            Some(t) if c == '>' => {
                let name: String = t.trim_start_matches('/').chars().take_while(char::is_ascii_alphanumeric).collect();
                if BLOCK.contains(&name.to_ascii_lowercase().as_str()) {
                    out.push(' ');
                }
                tag = None;
            }
            Some(t) => t.push(c),
        }
    }
    words(&out)
}

/// The entities `markdown.rs` writes decoded, and the whitespace made single spaces.
fn words(text: &str) -> String {
    let out = text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " ");
    let out = out.replace("&amp;", "&");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What Remember this drafts from: the words of message `msg` a person reads (its prose, lists,
/// quotes and tables), not its code or an artifact's source; `None` when it has none.
fn draft_words(rows: &[Row], msg: usize) -> Option<String> {
    let text: Vec<String> = rows
        .iter()
        .filter(|r| r.msg == msg && matches!(r.kind, RowKind::User | RowKind::Block(Kind::Text)))
        .map(|r| prose(&r.block.html))
        .filter(|w| !w.is_empty())
        .collect();
    (!text.is_empty()).then(|| text.join(" "))
}

fn versions_of(rows: &[Row], id: &str, source: &str) -> serde_json::Value {
    rows.iter()
        .enumerate()
        .filter(|(_, r)| r.kind == RowKind::Block(Kind::Artifact) && r.block.id == id)
        .map(|(i, r)| json!({"row": i, "version": r.art_version, "same": r.block.code == source, "done": r.block.state == "done"}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{draft_words, find_rows, plain, prose, versions_of};
    use crate::markdown::{Look, blocks};
    use crate::rows::rows_of;
    use llm_panel_engine::store::Message;
    use super::local_path;
    use std::path::PathBuf;

    #[test]
    fn file_urls_become_paths() {
        assert_eq!(local_path("file:///home/me/My%20notes.txt"), Some(PathBuf::from("/home/me/My notes.txt")));
        assert_eq!(local_path("file://localhost/tmp/a%2Bb.md"), Some(PathBuf::from("/tmp/a+b.md")));
        assert_eq!(local_path("/home/me/plain.txt"), Some(PathBuf::from("/home/me/plain.txt")));
        assert_eq!(local_path("file:///tmp/%zz"), Some(PathBuf::from("/tmp/%zz")));
        assert_eq!(local_path("  "), None);
    }

    #[test]
    fn a_version_written_again_isnt_the_one_that_was_open() {
        let reply = |words: &str| Message { role: "assistant".into(), content: format!("Here:\n<artifact id=\"t\" type=\"html\" title=\"T\">\n{words}\n</artifact>"), ..Default::default() };
        let rows = |words: &str| rows_of(&reply(words), 1, false, false, &Look::default());
        let source = rows("<p>one</p>").into_iter().find(|r| r.block.id == "t").unwrap().block.code;
        let same = |words: &str| versions_of(&rows(words), "t", &source)[0]["same"].clone();
        assert_eq!((same("<p>one</p>"), same("<p>two</p>")), (true.into(), false.into()));
        assert_eq!(versions_of(&rows("<p>one</p>"), "t", &source)[0]["done"], true);
        assert_eq!(versions_of(&rows("<p>one</p>"), "other", &source), serde_json::json!([]));
    }

    #[test]
    fn find_looks_at_the_words_not_the_tags() {
        assert_eq!(plain("<p>Fish &amp; <b>chips</b> &lt;3</p>"), "Fish & chips <3");
        let look = Look::default();
        let reply = Message { role: "assistant".into(), content: "Use **span** here.\n\n```rust\nlet style = 1;\n```".into(), ..Default::default() };
        let mut rows = rows_of(&Message::user("What is a span?".into(), vec![]), 0, false, false, &look);
        rows.extend(rows_of(&reply, 1, false, false, &look));
        assert_eq!(rows.len(), 3);
        assert_eq!(find_rows(&rows, "SPAN"), [0, 1]);
        // inside the code, and never in a tag's name or attributes
        assert_eq!(find_rows(&rows, "let style"), [2]);
        assert_eq!(find_rows(&rows, "style"), [2]);
        assert!(find_rows(&rows, "  ").is_empty());
        assert_eq!(blocks("x", false, &look).len(), 1);
    }

    #[test]
    fn remember_drafts_from_the_prose() {
        assert_eq!(prose("<p>Now <b>50 minutes</b>, <a href=\"x\">see</a> <code>tick()</code>.</p><ul><li>one</li><li>two</li></ul>"), "Now 50 minutes, see tick(). one two");
        let look = Look::default();
        let reply = Message {
            role: "assistant".into(),
            content: "Done: **50 minutes** now.\n\n<artifact id=\"t\" type=\"html\" title=\"Timer\">\n<p>const LONG = 30;</p>\n</artifact>\n\n```js\nconst FOCUS = 50;\n```\n\n- Keep the *deadline*.".into(),
            ..Default::default()
        };
        let mut rows = rows_of(&Message::user("Make it 50 &amp; <b>drain</b>".into(), vec![]), 0, false, false, &look);
        rows.extend(rows_of(&reply, 1, false, false, &look));
        rows.extend(rows_of(&Message { role: "assistant".into(), content: "```sh\nls\n```".into(), ..Default::default() }, 2, false, false, &look));
        assert_eq!(draft_words(&rows, 1).as_deref(), Some("Done: 50 minutes now. Keep the deadline."));
        // a user's message is its own words, tags and all
        assert_eq!(draft_words(&rows, 0).as_deref(), Some("Make it 50 &amp; <b>drain</b>"));
        // nothing but code: no words of its own (the caller drafts from the whole message)
        assert_eq!(draft_words(&rows, 2), None);
        assert_eq!(draft_words(&rows, 9), None);
    }
}
