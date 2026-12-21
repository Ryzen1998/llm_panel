//! `ChatListModel`: the saved chats, newest first, grouped by day (Today, Yesterday, …) like the
//! egui sidebar. Read from the store (`~/local-llm/chats`).
use cxx_qt::CxxQtType;
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};
use llm_panel_engine::store::Chat;
use std::pin::Pin;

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
        type ChatListModel = super::ChatListRust;
    }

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
        /// Reads the chats again.
        #[qinvokable]
        fn reload(self: Pin<&mut ChatListModel>);
        /// The file of the chat in this row.
        #[qinvokable]
        fn path(self: &ChatListModel, row: i32) -> QString;
        /// The row of the first chat with this title, or -1.
        #[qinvokable]
        fn find(self: &ChatListModel, title: &QString) -> i32;
    }
}

struct Item {
    title: String,
    group: &'static str,
    path: String,
    messages: usize,
}

#[derive(Default)]
pub struct ChatListRust {
    count: i32,
    items: Vec<Item>,
}

const TITLE: i32 = 256;
const GROUP: i32 = 257;
const PATH: i32 = 258;
const MESSAGES: i32 = 259;

/// The sidebar's day groups (the egui app's `day_group`).
pub fn day_group(today: chrono::NaiveDate, ts: f64) -> &'static str {
    let then = chrono::DateTime::from_timestamp(ts as i64, 0).map(|d| d.with_timezone(&chrono::Local));
    let Some(then) = then else { return "Older" };
    match (today - then.date_naive()).num_days() {
        ..=0 => "Today",
        1 => "Yesterday",
        2..=7 => "Previous 7 days",
        8..=30 => "Previous 30 days",
        _ => "Older",
    }
}

impl qobject::ChatListModel {
    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(it) = usize::try_from(index.row()).ok().and_then(|r| self.items.get(r)) else { return QVariant::default() };
        match role {
            TITLE => QVariant::from(&QString::from(it.title.as_str())),
            GROUP => QVariant::from(&QString::from(it.group)),
            PATH => QVariant::from(&QString::from(it.path.as_str())),
            MESSAGES => QVariant::from(&(it.messages as i32)),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut h = QHash::<QHashPair_i32_QByteArray>::default();
        for (role, name) in [(TITLE, "title"), (GROUP, "group"), (PATH, "path"), (MESSAGES, "messages")] {
            h.insert(role, QByteArray::from(name));
        }
        h
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.items.len() as i32
    }

    fn reload(mut self: Pin<&mut Self>) {
        let today = chrono::Local::now().date_naive();
        let items: Vec<Item> = Chat::load_all()
            .into_iter()
            .map(|c| Item {
                group: if c.pinned { "Pinned" } else { day_group(today, c.updated) },
                path: c.path().to_string_lossy().into_owned(),
                messages: c.messages.len(),
                title: c.title,
            })
            .collect();
        let n = items.len() as i32;
        self.as_mut().begin_reset_model();
        self.as_mut().rust_mut().items = items;
        self.as_mut().end_reset_model();
        self.as_mut().put_count(n);
    }

    fn path(&self, row: i32) -> QString {
        let p = usize::try_from(row).ok().and_then(|r| self.items.get(r)).map(|it| it.path.as_str()).unwrap_or("");
        QString::from(p)
    }

    fn find(&self, title: &QString) -> i32 {
        let t = title.to_string();
        self.items.iter().position(|it| it.title == t).map(|i| i as i32).unwrap_or(-1)
    }

    fn put_count(mut self: Pin<&mut Self>, n: i32) {
        if self.count != n {
            self.as_mut().rust_mut().count = n;
            self.count_changed();
        }
    }
}
