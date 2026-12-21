//! `ChatListModel`: the saved chats, pinned first and then newest, grouped by day (Today,
//! Yesterday, …) like the egui sidebar, and what the sidebar does with them: rename, delete, pin,
//! folders, search. The list comes from the chat thread (`hub.rs`), which keeps it current.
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
        /// Searches the chats' titles and messages; the answer comes as `found`.
        #[qinvokable]
        fn search(self: &ChatListModel, query: &QString);
        /// Search results as JSON: `[{"id", "title", "msg" (-1 for the title), "snippet"}]`.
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
        if items != self.items {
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
        let v: Vec<_> = hits
            .iter()
            .map(|h| json!({"id": h.id, "title": h.title, "msg": h.idx.map(|i| i as i64).unwrap_or(-1), "snippet": h.snippet}))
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
        self.items.iter().position(|it| it.title == t).map(|i| i as i32).unwrap_or(-1)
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

    fn search(&self, query: &QString) {
        command(Cmd::Search { query: query.to_string() });
    }
}
