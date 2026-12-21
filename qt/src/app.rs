//! `Backend`: the app-wide things QML asks Rust for: the version, links, artifacts, test hooks,
//! and the status of the app as a whole (the model and its server, RAM and VRAM, speeds, the
//! composer's Think, memory and Artifacts chips), which the chat thread keeps current
//! (`session::Status`). The status names are the design's (`Placeholders.qml`).
use crate::hub::{Msg, hub};
use crate::session::Status;
use llm_panel_engine::memory;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use std::pin::Pin;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QString, version, READ, CONSTANT)]
        #[qproperty(bool, webengine, READ, CONSTANT)]
        #[qproperty(bool, testing, READ, CONSTANT)]
        // "ready", "loading", "stopping", "stopped" or "failed".
        #[qproperty(QString, server_state, READ, NOTIFY)]
        // What to do about a server that isn't ready ("" when it is).
        #[qproperty(QString, server_note, READ, NOTIFY)]
        // "127.0.0.1:8080"
        #[qproperty(QString, server_address, READ, NOTIFY)]
        // The profile's name ("Qwen4 35B Unbound"), its first word, and the model id requests use.
        #[qproperty(QString, model_name, READ, NOTIFY)]
        #[qproperty(QString, model_short, READ, NOTIFY)]
        #[qproperty(QString, model_id, READ, NOTIFY)]
        // The context the server gives a chat: tokens, and as the card writes it ("128K").
        #[qproperty(i32, context_tokens, READ, NOTIFY)]
        #[qproperty(QString, context_size, READ, NOTIFY)]
        // GB (0 when unknown).
        #[qproperty(f64, ram_used, READ, NOTIFY)]
        #[qproperty(f64, ram_total, READ, NOTIFY)]
        #[qproperty(f64, vram_used, READ, NOTIFY)]
        #[qproperty(f64, vram_total, READ, NOTIFY)]
        // The size of the chat in front, in tokens.
        #[qproperty(i32, chat_tokens, READ, NOTIFY)]
        // Think, and its level: "Off", "Low", "High" or "Max".
        #[qproperty(bool, thinking, READ, NOTIFY)]
        #[qproperty(QString, think_level, READ, NOTIFY)]
        #[qproperty(bool, memory, READ, NOTIFY)]
        #[qproperty(bool, artifacts, READ, NOTIFY)]
        // "74 tok/s": the last reply's speed, and the one streaming now ("~71 tok/s" estimated).
        #[qproperty(QString, last_speed, READ, NOTIFY)]
        #[qproperty(QString, live_speed, READ, NOTIFY)]
        // The status bar's right side: "generating 71 tok/s", "thinking 4 s", "last reply 74 tok/s".
        #[qproperty(QString, activity, READ, NOTIFY)]
        // A reply, a compaction or a send waiting for the model is on its way (in any chat).
        #[qproperty(bool, busy, READ, NOTIFY)]
        // A message sent now can go out (the model is ready or loading, or sending starts it);
        // when it can't, `serverNote` says why.
        #[qproperty(bool, can_send, READ, NOTIFY)]
        // How long the reply streaming now has been thinking, in seconds (-1 when it isn't).
        #[qproperty(i32, think_secs, READ, NOTIFY)]
        // Show thinking (a setting): a reply's reasoning shows while the model thinks.
        #[qproperty(bool, show_thinking, READ, NOTIFY)]
        type Backend = super::BackendRust;
    }

    impl cxx_qt::Threading for Backend {}
    impl cxx_qt::Initialize for Backend {}

    #[auto_cxx_name]
    extern "RustQt" {
        /// A test setting (`LLM_PANEL_QT_…` only), empty if unset.
        #[qinvokable]
        fn env(self: &Backend, name: &QString) -> QString;
        /// A line on stdout, for the test driver.
        #[qinvokable]
        fn log(self: &Backend, line: &QString);
        /// Opens an http(s) or mailto link in the browser (only ever from a user's click); false if
        /// it isn't one. Under test it is only logged.
        #[qinvokable]
        fn open_link(self: &Backend, url: &QString) -> bool;
        /// Registers an artifact with the in-memory web server; the address of its page, or "" when
        /// this build has no web engine.
        #[qinvokable]
        fn show_artifact(self: &Backend, kind: &QString, title: &QString, source: &QString) -> QString;
        /// Whether the artifact view may go to this address (its own pages and what they make).
        #[qinvokable]
        fn artifact_url_allowed(self: &Backend, url: &QString) -> bool;
        /// An artifact's source as highlighted rich text, for its Code view.
        #[qinvokable]
        fn highlight(self: &Backend, code: &QString, lang: &QString) -> QString;
        /// Under test: reads steps from stdin, one per line, and hands each to QML (`step`).
        #[qinvokable]
        fn listen(self: Pin<&mut Backend>);
        /// A test step from stdin.
        #[qsignal]
        fn step(self: Pin<&mut Backend>, line: QString);
        /// Connections that reached the artifact view's dead proxy (the network check).
        #[qinvokable]
        fn proxy_hits(self: &Backend) -> i32;
        /// Think at this level: "Off", "Low", "High" or "Max" (Off keeps the level for later).
        #[qinvokable]
        fn set_think(self: &Backend, level: &QString);
        /// Whether replies get the memory note.
        #[qinvokable]
        fn set_memory(self: &Backend, on: bool);
        /// Whether replies get the artifact rule (the model writes artifacts only while it's on).
        #[qinvokable]
        fn set_artifacts(self: &Backend, on: bool);
        /// The memory note's size, for Remember this: "15 facts, 431 of 2,048 tokens".
        #[qinvokable]
        fn memory_note(self: &Backend) -> QString;
        /// Something to tell the user for a moment ("Conversation compacted", an error).
        #[qsignal]
        fn toast(self: Pin<&mut Backend>, text: QString, error: bool);
    }
}

pub struct BackendRust {
    version: QString,
    webengine: bool,
    testing: bool,
    server_state: QString,
    server_note: QString,
    server_address: QString,
    model_name: QString,
    model_short: QString,
    model_id: QString,
    context_tokens: i32,
    context_size: QString,
    ram_used: f64,
    ram_total: f64,
    vram_used: f64,
    vram_total: f64,
    chat_tokens: i32,
    thinking: bool,
    think_level: QString,
    memory: bool,
    artifacts: bool,
    last_speed: QString,
    live_speed: QString,
    activity: QString,
    busy: bool,
    can_send: bool,
    think_secs: i32,
    show_thinking: bool,
}

impl Default for BackendRust {
    fn default() -> Self {
        Self {
            version: QString::from(env!("CARGO_PKG_VERSION")),
            webengine: cfg!(feature = "webengine"),
            testing: std::env::var_os("LLM_PANEL_QT_STEPS").is_some(),
            server_state: QString::from("stopped"),
            server_note: QString::default(),
            server_address: QString::default(),
            model_name: QString::default(),
            model_short: QString::default(),
            model_id: QString::default(),
            context_tokens: 0,
            context_size: QString::default(),
            ram_used: 0.0,
            ram_total: 0.0,
            vram_used: 0.0,
            vram_total: 0.0,
            chat_tokens: 0,
            thinking: false,
            think_level: QString::from("Off"),
            memory: true,
            artifacts: true,
            last_speed: QString::default(),
            live_speed: QString::default(),
            activity: QString::default(),
            busy: false,
            can_send: true,
            think_secs: -1,
            show_thinking: false,
        }
    }
}

impl cxx_qt::Initialize for qobject::Backend {
    fn initialize(self: Pin<&mut Self>) {
        hub().send(Msg::Backend(self.qt_thread()));
    }
}

/// Sets a property and says it changed, if it did.
macro_rules! put {
    ($b:ident, $field:ident, $changed:ident, $v:expr) => {{
        let v = $v;
        if $b.$field != v {
            $b.as_mut().rust_mut().$field = v;
            $b.as_mut().$changed();
        }
    }};
}

impl qobject::Backend {
    fn env(&self, name: &QString) -> QString {
        let name = name.to_string();
        if !name.starts_with("LLM_PANEL_QT_") {
            return QString::default();
        }
        QString::from(std::env::var(name).unwrap_or_default().as_str())
    }

    fn log(&self, line: &QString) {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }

    fn open_link(&self, url: &QString) -> bool {
        let url = url.to_string();
        let Some(url) = llm_panel_engine::links::openable(&url) else { return false };
        if self.testing {
            println!("link: would open {url}");
            return true;
        }
        llm_panel_engine::links::open_link(&url)
    }

    fn show_artifact(&self, kind: &QString, title: &QString, source: &QString) -> QString {
        #[cfg(feature = "webengine")]
        {
            QString::from(crate::artifacts::register(&kind.to_string(), &title.to_string(), &source.to_string()).as_str())
        }
        #[cfg(not(feature = "webengine"))]
        {
            let _ = (kind, title, source);
            QString::default()
        }
    }

    fn artifact_url_allowed(&self, url: &QString) -> bool {
        #[cfg(feature = "webengine")]
        {
            crate::artifacts::allowed(&url.to_string())
        }
        #[cfg(not(feature = "webengine"))]
        {
            let _ = url;
            false
        }
    }

    fn listen(self: Pin<&mut Self>) {
        if !self.testing {
            return;
        }
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if qt.queue(move |b| b.step(QString::from(line.as_str()))).is_err() {
                    break;
                }
            }
        });
    }

    fn proxy_hits(&self) -> i32 {
        #[cfg(feature = "webengine")]
        {
            crate::artifacts::proxy_hits() as i32
        }
        #[cfg(not(feature = "webengine"))]
        {
            0
        }
    }

    fn set_think(&self, level: &QString) {
        hub().send(Msg::Think(level.to_string()));
    }

    fn set_memory(&self, on: bool) {
        hub().send(Msg::Setting("memory".into(), on.into()));
    }

    fn set_artifacts(&self, on: bool) {
        hub().send(Msg::Setting("artifacts".into(), on.into()));
    }

    fn memory_note(&self) -> QString {
        let text = memory::read().unwrap_or_default();
        QString::from(note_size(&memory::fit(&text)).as_str())
    }

    /// From the chat thread: the status as it is now.
    pub fn set_status(mut self: Pin<&mut Self>, st: Status) {
        if self.testing && (self.server_state.to_string() != st.server_state || self.server_note.to_string() != st.server_note) {
            println!("server: {} {}", st.server_state, st.server_note);
        }
        let q = |s: &str| QString::from(s);
        put!(self, server_state, server_state_changed, q(&st.server_state));
        put!(self, server_note, server_note_changed, q(&st.server_note));
        put!(self, server_address, server_address_changed, q(&st.server_address));
        put!(self, model_name, model_name_changed, q(&st.model_name));
        put!(self, model_short, model_short_changed, q(&st.model_short));
        put!(self, model_id, model_id_changed, q(&st.model_id));
        put!(self, context_tokens, context_tokens_changed, st.context_tokens.min(i32::MAX as u64) as i32);
        put!(self, context_size, context_size_changed, q(&st.context_size));
        put!(self, ram_used, ram_used_changed, st.ram_used);
        put!(self, ram_total, ram_total_changed, st.ram_total);
        put!(self, vram_used, vram_used_changed, st.vram_used);
        put!(self, vram_total, vram_total_changed, st.vram_total);
        put!(self, chat_tokens, chat_tokens_changed, st.chat_tokens.min(i32::MAX as u64) as i32);
        put!(self, thinking, thinking_changed, st.thinking);
        put!(self, think_level, think_level_changed, q(&st.think_level));
        put!(self, memory, memory_changed, st.memory);
        put!(self, artifacts, artifacts_changed, st.artifacts);
        put!(self, last_speed, last_speed_changed, q(&st.last_speed));
        put!(self, live_speed, live_speed_changed, q(&st.live_speed));
        put!(self, activity, activity_changed, q(&st.activity));
        put!(self, busy, busy_changed, st.busy);
        put!(self, can_send, can_send_changed, st.can_send);
        put!(self, think_secs, think_secs_changed, st.think_secs.clamp(-1, i32::MAX as i64) as i32);
        put!(self, show_thinking, show_thinking_changed, st.show_thinking);
    }

    /// From the chat thread: a toast.
    pub fn show_toast(self: Pin<&mut Self>, text: String, err: bool) {
        if self.testing {
            println!("toast: {}{text}", if err { "error: " } else { "" });
        }
        self.toast(QString::from(text.as_str()), err);
    }

    fn highlight(&self, code: &QString, lang: &QString) -> QString {
        let look = crate::markdown::Look::default();
        QString::from(crate::markdown::highlight(&code.to_string(), &lang.to_string(), &look).as_str())
    }
}

/// "15 facts, 431 of 2,048 tokens"
fn note_size(fit: &memory::Fit) -> String {
    let facts = if fit.facts == 1 { "1 fact".to_string() } else { format!("{} facts", fit.facts) };
    format!("{facts}, {} of {} tokens", grouped(fit.tokens), grouped(memory::BUDGET_TOKENS))
}

/// 2048 → "2,048"
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{grouped, note_size};
    use llm_panel_engine::memory;

    #[test]
    fn the_notes_size_reads_as_the_design_writes_it() {
        assert_eq!((grouped(7), grouped(431), grouped(2048), grouped(1234567)), ("7".into(), "431".into(), "2,048".into(), "1,234,567".into()));
        let fit = memory::fit("- Likes tea.\n- Builds with --release.\n");
        assert_eq!(fit.facts, 2);
        assert_eq!(note_size(&fit), format!("2 facts, {} of 2,048 tokens", fit.tokens));
        assert!(note_size(&memory::fit("- One.")).starts_with("1 fact,"));
    }
}
