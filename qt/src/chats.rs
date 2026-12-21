//! `ChatListModel`: the saved chats as the egui sidebar lists them (the pinned ones; the folders,
//! each with its chats unless it is folded; the rest by day: Today, Yesterday, …), and what the
//! sidebar does with them: rename, delete, pin, folders, search. The list comes from the chat
//! thread (`hub.rs`), which keeps it current.
use crate::hub::{Msg, hub};
use crate::session::{self, Act, ChatItem};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};
use llm_panel_engine::proto::{Cmd, FoundChat};
use serde_json::json;
use std::pin::Pin;
use std::time::Duration;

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
        #[qproperty(i32, count, READ, NOTIFY)]
        // The folders, as a JSON list of names.
        #[qproperty(QString, folders, READ, NOTIFY)]
        type ChatListModel = super::ChatListRust;
    }

    impl cxx_qt::Threading for ChatListModel {}
    impl cxx_qt::Initialize for ChatListModel {}

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[inherit]
        fn begin_reset_model(self: Pin<&mut ChatListModel>);
        #[inherit]
        fn end_reset_model(self: Pin<&mut ChatListModel>);
        #[inherit]
        fn index(self: &ChatListModel, row: i32, column: i32, parent: &QModelIndex) -> QModelIndex;
        #[inherit]
        #[qsignal]
        fn data_changed(self: Pin<&mut ChatListModel>, top_left: &QModelIndex, bottom_right: &QModelIndex, roles: &QList_i32);
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &ChatListModel, index: &QModelIndex, role: i32) -> QVariant;
        #[qinvokable]
        #[cxx_override]
        fn role_names(self: &ChatListModel) -> QHash_i32_QByteArray;
        #[qinvokable]
        #[cxx_override]
        fn row_count(self: &ChatListModel, parent: &QModelIndex) -> i32;
        /// The list as it is now (it also follows every change by itself).
        #[qinvokable]
        fn reload(self: Pin<&mut ChatListModel>);
        /// The file of the chat in this row.
        #[qinvokable]
        fn path(self: &ChatListModel, row: i32) -> QString;
        /// The id of the chat in this row.
        #[qinvokable]
        fn chat_id(self: &ChatListModel, row: i32) -> QString;
        /// The row of the first chat with this title, or -1.
        #[qinvokable]
        fn find(self: &ChatListModel, title: &QString) -> i32;
        /// What the chat's menu needs of a chat in the list: JSON `{"title", "pinned", "folder"}`,
        /// or "" when it isn't listed (a new chat, not saved yet).
        #[qinvokable]
        fn chat(self: &ChatListModel, id: &QString) -> QString;
        /// The row of the chat with this id, or -1.
        #[qinvokable]
        fn row_of(self: &ChatListModel, id: &QString) -> i32;
        #[qinvokable]
        fn rename(self: &ChatListModel, id: &QString, title: &QString);
        /// Deletes the chat, as the egui app does.
        #[qinvokable]
        fn remove(self: &ChatListModel, id: &QString);
        #[qinvokable]
        fn toggle_pin(self: &ChatListModel, id: &QString);
        /// Puts the chat in this folder ("" for none).
        #[qinvokable]
        fn move_to_folder(self: &ChatListModel, id: &QString, folder: &QString);
        #[qinvokable]
        fn new_folder(self: &ChatListModel, name: &QString);
        #[qinvokable]
        fn delete_folder(self: &ChatListModel, name: &QString);
        /// Renames a folder; its chats go with it.
        #[qinvokable]
        fn rename_folder(self: &ChatListModel, name: &QString, to: &QString);
        /// Folds the folder in the list, or unfolds it (kept in the settings, as the egui app does).
        #[qinvokable]
        fn toggle_folder(self: &ChatListModel, name: &QString);
        /// Searches the chats' titles and messages; the answer comes as `found`.
        #[qinvokable]
        fn search(self: &ChatListModel, query: &QString);
        /// Search results as JSON: `[{"id", "title", "msg" (-1 for the title), "snippet", "text",
        /// "when"}]`; `snippet` is rich text with the words searched for in `<b>`, `text` its plain
        /// words (rich text can't elide: the window measures these to cut the snippet).
        #[qsignal]
        fn found(self: Pin<&mut ChatListModel>, query: QString, results: QString);
    }
}

#[derive(Default)]
pub struct ChatListRust {
    count: i32,
    folders: QString,
    items: Vec<ChatItem>,
}

const TITLE: i32 = 256;
const GROUP: i32 = 257;
const PATH: i32 = 258;
const MESSAGES: i32 = 259;
const ID: i32 = 260;
const PINNED: i32 = 261;
const FOLDER: i32 = 262;
const KIND: i32 = 263;
const WHEN: i32 = 264;
const LIVE: i32 = 265;
const COUNT: i32 = 266;
const COLLAPSED: i32 = 267;

impl cxx_qt::Initialize for qobject::ChatListModel {
    fn initialize(self: Pin<&mut Self>) {
        hub().send(Msg::List(self.qt_thread()));
    }
}

/// A command for the core about the list (from the session's own client).
fn command(c: Cmd) {
    hub().send(Msg::Act { view: session::SELF, cmd: 0, act: Act::Core(c) });
}

impl qobject::ChatListModel {
    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(it) = usize::try_from(index.row()).ok().and_then(|r| self.items.get(r)) else { return QVariant::default() };
        let s = |v: &str| QVariant::from(&QString::from(v));
        match role {
            TITLE => s(&it.title),
            GROUP => s(it.group),
            PATH => s(&it.path),
            MESSAGES => QVariant::from(&(it.messages as i32)),
            ID => s(&it.id),
            PINNED => QVariant::from(&it.pinned),
            FOLDER => s(&it.folder),
            KIND => s(it.kind),
            WHEN => s(&it.when),
            LIVE => QVariant::from(&it.live),
            COUNT => QVariant::from(&(it.count as i32)),
            COLLAPSED => QVariant::from(&it.collapsed),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut h = QHash::<QHashPair_i32_QByteArray>::default();
        for (role, name) in [
            (TITLE, "title"),
            (GROUP, "group"),
            (PATH, "path"),
            (MESSAGES, "messages"),
            (ID, "chatId"),
            (PINNED, "pinned"),
            (FOLDER, "folder"),
            (KIND, "kind"),
            (WHEN, "when"),
            // (not "live": the sidebar's row has a `live` of its own)
            (LIVE, "replying"),
            (COUNT, "count"),
            (COLLAPSED, "collapsed"),
        ] {
            h.insert(role, QByteArray::from(name));
        }
        h
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.items.len() as i32
    }

    fn reload(self: Pin<&mut Self>) {
        if let Some((items, folders)) = hub().ask(Msg::ListNow, Duration::from_secs(3)) {
            self.set_items(items, folders);
        }
    }

    /// From the chat thread: the list as it is now.
    pub fn set_items(mut self: Pin<&mut Self>, items: Vec<ChatItem>, folders: Vec<String>) {
        let same_rows = items.len() == self.items.len() && items.iter().zip(&self.items).all(|(a, b)| (a.kind, &a.id, a.group) == (b.kind, &b.id, b.group) && (a.kind == "chat" || a.title == b.title));
        if same_rows {
            // the same rows in the same places (a time, a title, a dot changed): only those change,
            // so the list keeps where it was scrolled to
            let changed: Vec<usize> = items.iter().zip(&self.items).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect();
            self.as_mut().rust_mut().items = items;
            for i in changed {
                let at = self.index(i as i32, 0, &QModelIndex::default());
                self.as_mut().data_changed(&at, &at, &cxx_qt_lib::QList::<i32>::default());
            }
        } else {
            let n = items.len() as i32;
            self.as_mut().begin_reset_model();
            self.as_mut().rust_mut().items = items;
            self.as_mut().end_reset_model();
            if self.count != n {
                self.as_mut().rust_mut().count = n;
                self.as_mut().count_changed();
            }
        }
        let f = QString::from(json!(folders).to_string().as_str());
        if self.folders != f {
            self.as_mut().rust_mut().folders = f;
            self.as_mut().folders_changed();
        }
    }

    /// From the chat thread: search results.
    pub fn show_found(self: Pin<&mut Self>, query: String, hits: Vec<FoundChat>) {
        let when = |id: &str| self.items.iter().find(|it| it.id == id).map(|it| it.when.clone()).unwrap_or_default();
        let v: Vec<_> = hits
            .iter()
            .map(|h| {
                json!({
                    "id": h.id,
                    "title": h.title,
                    "msg": h.idx.map(|i| i as i64).unwrap_or(-1),
                    "snippet": marked(&h.snippet, &query),
                    // one letter for one, so that it lines up with `snippet`'s
                    "text": h.snippet.replace(['\n', '\r', '\t'], " "),
                    "when": when(&h.id),
                })
            })
            .collect();
        self.found(QString::from(query.as_str()), QString::from(json!(v).to_string().as_str()));
    }

    fn item(&self, row: i32) -> Option<&ChatItem> {
        usize::try_from(row).ok().and_then(|r| self.items.get(r))
    }

    fn path(&self, row: i32) -> QString {
        QString::from(self.item(row).map(|it| it.path.as_str()).unwrap_or(""))
    }

    fn chat_id(&self, row: i32) -> QString {
        QString::from(self.item(row).map(|it| it.id.as_str()).unwrap_or(""))
    }

    fn find(&self, title: &QString) -> i32 {
        let t = title.to_string();
        self.items.iter().position(|it| it.kind == "chat" && it.title == t).map(|i| i as i32).unwrap_or(-1)
    }

    fn chat(&self, id: &QString) -> QString {
        let id = id.to_string();
        match self.items.iter().find(|it| it.kind == "chat" && it.id == id) {
            Some(it) => QString::from(json!({"title": it.title, "pinned": it.pinned, "folder": it.folder}).to_string().as_str()),
            None => QString::default(),
        }
    }

    fn row_of(&self, id: &QString) -> i32 {
        let id = id.to_string();
        self.items.iter().position(|it| it.id == id).map(|i| i as i32).unwrap_or(-1)
    }

    fn rename(&self, id: &QString, title: &QString) {
        command(Cmd::Rename { chat_id: id.to_string(), title: title.to_string() });
    }

    fn remove(&self, id: &QString) {
        command(Cmd::Delete { chat_id: id.to_string() });
    }

    fn toggle_pin(&self, id: &QString) {
        command(Cmd::TogglePin { chat_id: id.to_string() });
    }

    fn move_to_folder(&self, id: &QString, folder: &QString) {
        let folder = Some(folder.to_string()).filter(|f| !f.is_empty());
        command(Cmd::MoveToFolder { chat_id: id.to_string(), folder });
    }

    fn new_folder(&self, name: &QString) {
        command(Cmd::NewFolder { name: name.to_string() });
    }

    fn delete_folder(&self, name: &QString) {
        command(Cmd::DeleteFolder { name: name.to_string() });
    }

    fn rename_folder(&self, name: &QString, to: &QString) {
        command(Cmd::RenameFolder { name: name.to_string(), to: to.to_string() });
    }

    fn search(&self, query: &QString) {
        command(Cmd::Search { query: query.to_string() });
    }

    fn toggle_folder(&self, name: &QString) {
        hub().send(Msg::Act { view: session::SELF, cmd: 0, act: Act::ToggleFolder(name.to_string()) });
    }
}

/// `text` as rich text, with each word of `query` in it (any ASCII case) in `<b>`.
pub fn marked(text: &str, query: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for w in query.split_whitespace().map(str::to_ascii_lowercase).filter(|w| !w.is_empty()) {
        let mut from = 0;
        while let Some(i) = lower[from..].find(&w) {
            spans.push((from + i, from + i + w.len()));
            from += i + w.len();
        }
    }
    spans.sort_unstable();
    // words that overlap or touch are one mark
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in spans {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let (mut out, mut at) = (String::new(), 0);
    for (a, b) in merged {
        out.push_str(&esc(&text[at..a]));
        out.push_str("<b>");
        out.push_str(&esc(&text[a..b]));
        out.push_str("</b>");
        at = b;
    }
    out.push_str(&esc(&text[at..]));
    out
}

#[cfg(test)]
mod tests {
    use super::marked;

    #[test]
    fn search_words_are_marked_and_the_rest_escaped() {
        assert_eq!(marked("winit has no <drop> events on Wayland", "wayland drop"), "winit has no &lt;<b>drop</b>&gt; events on <b>Wayland</b>");
        assert_eq!(marked("WAYLAND_DISPLAY", "wayland"), "<b>WAYLAND</b>_DISPLAY");
        assert_eq!(marked("abcabc", "abc bca"), "<b>abcabc</b>");
        assert_eq!(marked("plain", ""), "plain");
    }
}
