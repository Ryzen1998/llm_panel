//! `ProcessListModel`: what the coding agent left running (design/components/running.png), the
//! rows of the engine's Running list (`dsh::watch::View`), as `RunningWatch.qml` reads them. The
//! Code thread (`code.rs`) owns the engine and passes a new list on only when its `seq` moved;
//! nothing here ticks: the QML clock draws the times from `startedMs`.
use crate::code::{Msg, RunAct, send};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QModelIndex, QString, QVariant};
use llm_panel_engine::dsh::procs::{Kind, Row};
use serde_json::Value;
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
        // DeepSeek Harness: "off", "starting", "ready" or "failed: why".
        #[qproperty(QString, dsh, READ, NOTIFY)]
        // The quit prompt's line while processes run ("" when none), and the one after a crash.
        #[qproperty(QString, quit_note, READ, NOTIFY)]
        #[qproperty(QString, leftover_note, READ, NOTIFY)]
        #[qproperty(bool, stop_all_shown, READ, NOTIFY)]
        #[qproperty(bool, clear_ended_shown, READ, NOTIFY)]
        // Processes that ended badly, the engine's count (`watch::Counts::failed`): RunningWatch
        // takes it rather than counting its own.
        #[qproperty(i32, failed, READ, NOTIFY)]
        type ProcessListModel = super::ProcessListRust;
    }

    impl cxx_qt::Threading for ProcessListModel {}
    impl cxx_qt::Initialize for ProcessListModel {}

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[inherit]
        fn begin_reset_model(self: Pin<&mut ProcessListModel>);
        #[inherit]
        fn end_reset_model(self: Pin<&mut ProcessListModel>);
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &ProcessListModel, index: &QModelIndex, role: i32) -> QVariant;
        #[qinvokable]
        #[cxx_override]
        fn role_names(self: &ProcessListModel) -> QHash_i32_QByteArray;
        #[qinvokable]
        #[cxx_override]
        fn row_count(self: &ProcessListModel, parent: &QModelIndex) -> i32;
        /// Stops one row's processes.
        #[qinvokable]
        fn stop(self: &ProcessListModel, key: &QString);
        /// Stops every running row (not the MCP servers').
        #[qinvokable]
        fn stop_all(self: &ProcessListModel);
        /// Takes an ended row off the list.
        #[qinvokable]
        fn dismiss(self: &ProcessListModel, key: &QString);
        #[qinvokable]
        fn clear_ended(self: &ProcessListModel);
        /// Stops what still runs from last time.
        #[qinvokable]
        fn stop_leftover(self: &ProcessListModel);
    }
}

#[derive(Default)]
pub struct ProcessListRust {
    count: i32,
    dsh: QString,
    quit_note: QString,
    leftover_note: QString,
    stop_all_shown: bool,
    clear_ended_shown: bool,
    failed: i32,
    rows: Vec<Row>,
}

const KEY: i32 = 256;
const ID: i32 = 257;
const KIND: i32 = 258;
const LABEL: i32 = 259;
const PROJECT: i32 = 260;
const STATUS: i32 = 261;
const EXIT: i32 = 262;
const STARTED: i32 = 263;
const ENDED: i32 = 264;
const ADDRESSES: i32 = 265;
const SERVER: i32 = 266;

impl cxx_qt::Initialize for qobject::ProcessListModel {
    fn initialize(self: Pin<&mut Self>) {
        send(Msg::Procs(self.qt_thread()));
    }
}

/// A row as the quit prompt reads it: the Running list's roles.
pub fn row_json(r: &Row) -> serde_json::Value {
    serde_json::json!({
        "key": r.id, "kind": kind_word(r), "label": r.label, "project": r.project, "status": r.status.word(),
        "exitCode": r.status.exit_code().unwrap_or(-1), "startedMs": r.started_ms as f64, "endedMs": r.ended_ms as f64,
        "addresses": r.addresses().join(" "),
    })
}

/// The QML's word for a row's kind: an MCP server's row is a "process" too.
fn kind_word(r: &Row) -> &'static str {
    match r.kind {
        Kind::Background => "background",
        Kind::Terminal => "terminal",
        Kind::Process => "process",
        Kind::Leftover => "leftover",
        Kind::Desktop => "desktop",
        Kind::Helper => "helper",
    }
}

impl qobject::ProcessListModel {
    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(r) = usize::try_from(index.row()).ok().and_then(|i| self.rows.get(i)) else { return QVariant::default() };
        let s = |v: &str| QVariant::from(&QString::from(v));
        match role {
            KEY | ID => s(&r.id),
            KIND => s(kind_word(r)),
            LABEL => s(&r.label),
            PROJECT => s(&r.project),
            STATUS => s(r.status.word()),
            EXIT => QVariant::from(&r.status.exit_code().unwrap_or(-1)),
            STARTED => QVariant::from(&(r.started_ms as f64)),
            ENDED => QVariant::from(&(r.ended_ms as f64)),
            ADDRESSES => s(&r.addresses().join(" ")),
            SERVER => QVariant::from(&r.mcp_server().is_some()),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut h = QHash::<QHashPair_i32_QByteArray>::default();
        for (role, name) in [
            (KEY, "key"),
            (ID, "rowId"),
            (KIND, "kind"),
            (LABEL, "label"),
            (PROJECT, "project"),
            (STATUS, "status"),
            (EXIT, "exitCode"),
            (STARTED, "startedMs"),
            (ENDED, "endedMs"),
            (ADDRESSES, "addresses"),
            (SERVER, "isServer"),
        ] {
            h.insert(role, QByteArray::from(name));
        }
        h
    }

    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rows.len() as i32
    }

    /// From the Code thread: the list as it is now, and its notes.
    pub fn set_rows(mut self: Pin<&mut Self>, rows: Vec<Row>, extra: String) {
        if rows != self.rows {
            self.as_mut().begin_reset_model();
            self.as_mut().rust_mut().rows = rows;
            self.as_mut().end_reset_model();
            let n = self.rows.len() as i32;
            if n != self.count {
                self.as_mut().rust_mut().count = n;
                self.as_mut().count_changed();
            }
        }
        let e: Value = serde_json::from_str(&extra).unwrap_or(Value::Null);
        let q = |k: &str| QString::from(e[k].as_str().unwrap_or(""));
        let (dsh, quit, left) = (q("dsh"), q("quitNote"), q("leftoverNote"));
        let (all, ended) = (e["stopAll"].as_bool().unwrap_or(false), e["clearEnded"].as_bool().unwrap_or(false));
        if self.dsh != dsh {
            self.as_mut().rust_mut().dsh = dsh;
            self.as_mut().dsh_changed();
        }
        if self.quit_note != quit {
            self.as_mut().rust_mut().quit_note = quit;
            self.as_mut().quit_note_changed();
        }
        if self.leftover_note != left {
            self.as_mut().rust_mut().leftover_note = left;
            self.as_mut().leftover_note_changed();
        }
        if self.stop_all_shown != all {
            self.as_mut().rust_mut().stop_all_shown = all;
            self.as_mut().stop_all_shown_changed();
        }
        if self.clear_ended_shown != ended {
            self.as_mut().rust_mut().clear_ended_shown = ended;
            self.as_mut().clear_ended_shown_changed();
        }
        let failed = e["failed"].as_i64().unwrap_or(0) as i32;
        if self.failed != failed {
            self.as_mut().rust_mut().failed = failed;
            self.as_mut().failed_changed();
        }
    }

    fn stop(&self, key: &QString) {
        send(Msg::Running(RunAct::Stop(key.to_string())));
    }

    fn stop_all(&self) {
        send(Msg::Running(RunAct::StopAll));
    }

    fn dismiss(&self, key: &QString) {
        send(Msg::Running(RunAct::Dismiss(key.to_string())));
    }

    fn clear_ended(&self) {
        send(Msg::Running(RunAct::ClearEnded));
    }

    fn stop_leftover(&self) {
        send(Msg::Running(RunAct::StopLeftover));
    }
}
