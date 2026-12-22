//! `Backend`: the app-wide things QML asks Rust for: the version, links, artifacts, test hooks,
//! and the status of the app as a whole (the model and its server, RAM and VRAM, speeds, the
//! composer's Think, memory and Artifacts chips), which the chat thread keeps current
//! (`session::Status`).
use crate::hub::{Msg, hub};
use crate::session::{ServerAct, Status};
use llm_panel_engine::store;
use llm_panel_engine::{memory, server};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use serde_json::{Value, json};
use std::pin::Pin;
use std::time::Duration;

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
        // The local model's server when the profile in use is elsewhere and the Code screen works
        // with one here: its profile's name ("" for none) and its state, as serverState says it.
        // what a model that loads waits for, or why it didn't start ("": nothing more to say)
        #[qproperty(QString, server_detail, READ, NOTIFY)]
        // the local model is Glimmer: its preset's key as picked, and the name of the one it runs with
        #[qproperty(bool, glimmer, READ, NOTIFY)]
        #[qproperty(QString, preset, READ, NOTIFY)]
        #[qproperty(QString, preset_now, READ, NOTIFY)]
        #[qproperty(QString, side_name, READ, NOTIFY)]
        #[qproperty(QString, side_state, READ, NOTIFY)]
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
        // The engine serving the profile in use: "Basalt", "llama.cpp", "remote".
        #[qproperty(QString, engine, READ, NOTIFY)]
        // The profiles, for the model menu and Settings: JSON `[{name, remote, where, address,
        // url, model, file, engine, active}]` (no keys).
        #[qproperty(QString, profiles, READ, NOTIFY)]
        // The profile in use is an endpoint elsewhere: nothing here to start or stop.
        #[qproperty(bool, remote, READ, NOTIFY)]
        // The context size picked for the local model, in tokens.
        #[qproperty(i32, context_choice, READ, NOTIFY)]
        // The settings (not the profiles), as JSON.
        #[qproperty(QString, settings, READ, NOTIFY)]
        // The model opened to the user's other devices, as JSON (`share::ShareView`; no key).
        #[qproperty(QString, share, READ, NOTIFY)]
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
        fn show_artifact(self: &Backend, kind: &QString, title: &QString, source: &QString, chat: &QString, artifact: &QString, temporary: bool) -> QString;
        /// Whether a chat's artifact has something saved (localStorage; `src/saved.rs`).
        #[qinvokable]
        fn artifact_has_saved(self: &Backend, chat: &QString, artifact: &QString) -> bool;
        /// What all artifacts have saved on disk: JSON `{count, bytes}`.
        #[qinvokable]
        fn saved_data(self: &Backend) -> QString;
        /// Forgets what a chat's artifact saved, or with no chat what all did: "" or what went wrong.
        #[qinvokable]
        fn clear_saved(self: Pin<&mut Backend>, chat: &QString, artifact: &QString) -> QString;
        /// Saved data was cleared: a page on show has to start over.
        #[qsignal]
        fn saved_cleared(self: Pin<&mut Backend>);
        /// Save as's name for an artifact with this title, without its ending.
        #[qinvokable]
        fn artifact_file_name(self: &Backend, title: &QString) -> QString;
        /// Saves an artifact to `path` (a path or a file URL): as one page that keeps the pane's
        /// rules in a browser, or its source for a `.jsx`, `.mmd` or `.md` name of that kind.
        /// JSON: `{path}`, `{error}`, or `{exists}` when another file has the name it would get and
        /// `replace` is off (`.html` was added after the dialog asked).
        #[qinvokable]
        fn save_artifact(self: &Backend, kind: &QString, title: &QString, source: &QString, path: &QString, replace: bool) -> QString;
        /// Writes that page into LocalLM's folder and opens it with the system's browser;
        /// "" or what went wrong.
        #[qinvokable]
        fn open_artifact_outside(self: &Backend, kind: &QString, title: &QString, source: &QString) -> QString;
        /// Whether the artifact view may go to this address (its own pages and what they make).
        #[qinvokable]
        fn artifact_url_allowed(self: &Backend, url: &QString) -> bool;
        /// An artifact's source as highlighted rich text, for its Code view.
        #[qinvokable]
        fn highlight(self: &Backend, code: &QString, lang: &QString) -> QString;
        /// The message "Ask for a fix" writes about an artifact's error (`pane::fix_request`).
        #[qinvokable]
        fn fix_request(self: &Backend, about: &QString) -> QString;
        /// What changed between two sources, for `CodeCompare.qml` (JSON).
        #[qinvokable]
        fn compare(self: &Backend, old: &QString, new_: &QString) -> QString;
        /// Markdown as the blocks `MessageBody` draws, with `look` (`Prose.look`): a plan.
        #[qinvokable]
        fn blocks(self: &Backend, text: &QString, look: &QString) -> QString;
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
        /// Starts the local model (with the context size picked).
        #[qinvokable]
        fn start_model(self: &Backend);
        /// Stops the local model (one this app's server started or found on the profile's port).
        #[qinvokable]
        fn stop_model(self: &Backend);
        /// Uses the profile at this index (not while the local model runs).
        #[qinvokable]
        fn select_profile(self: &Backend, index: i32);
        /// This context size for the local model; while it runs, it reloads with it.
        #[qinvokable]
        fn set_context(self: &Backend, tokens: i32);
        /// Glimmer's preset, by its key; while it runs, it reloads with it.
        #[qinvokable]
        fn set_preset(self: &Backend, key: &QString);
        /// The presets: JSON `[{key, label, hint, context}]`.
        #[qinvokable]
        fn preset_choices(self: &Backend) -> QString;
        /// `switchAsked`'s yes: the model that runs stops, whoever uses it, and this one starts.
        #[qinvokable]
        fn switch_model(self: &Backend, id: &QString);
        /// One local model has to stop for another while someone is using it (`why`).
        #[qsignal]
        fn switch_asked(self: Pin<&mut Backend>, id: QString, from: QString, to: QString, why: QString);
        /// The context sizes: JSON `[{tokens, label, hint}]`, largest first.
        #[qinvokable]
        fn context_choices(self: &Backend) -> QString;
        /// The key other devices use the model with, only asked for to copy it, or a new one in its
        /// place; "" and a toast when that fails.
        #[qinvokable]
        fn share_key(self: Pin<&mut Backend>, make_new: bool) -> QString;
        /// The end of the model server's log.
        #[qinvokable]
        fn server_log(self: &Backend) -> QString;
        /// Where the log is kept ("~/local-llm/server.log").
        #[qinvokable]
        fn server_log_file(self: &Backend) -> QString;
        /// The theme on show, before the window's own colours change (`Theme.apply`).
        #[qinvokable]
        fn show_theme(self: &Backend, key: &QString);
        /// What the page in the artifact pane is told of it (`artifact-frame.html`, `lpTheme`), as JSON.
        #[qinvokable]
        fn page_theme(self: &Backend) -> QString;
        /// Changes a setting: `value` is JSON (`true`, `0.7`, `"text"`).
        #[qinvokable]
        fn set_setting(self: &Backend, key: &QString, value: &QString);
        /// The profiles for the editor, whether each has a key but never the key: JSON `{active,
        /// profiles, companies}` (`vendors::for_window`), or `{error}`: then nothing may be saved
        /// over them.
        #[qinvokable]
        fn profile_list(self: &Backend) -> QString;
        /// Saves the profiles (JSON, as `profileList` gives them) and the one in use; "" when they
        /// were taken, else why not. `seen` is `profileList`'s answer they were made from: if the
        /// profiles aren't those any more, nothing is saved.
        #[qinvokable]
        fn save_profiles(self: &Backend, profiles: &QString, active: i32, seen: &QString) -> QString;
        /// Whether two addresses are the same server (a saved key goes only to its own).
        #[qinvokable]
        fn same_server(self: &Backend, a: &QString, b: &QString) -> bool;
        /// Asks the company of the profile being edited (JSON, as it would be saved) for its models
        /// ("list") or for the smallest reply ("check"); `companyAnswered` brings the answer.
        #[qinvokable]
        fn ask_company(self: Pin<&mut Backend>, ticket: i32, what: &QString, profile: &QString);
        /// JSON `{ok, text, models}`.
        #[qsignal]
        fn company_answered(self: Pin<&mut Backend>, ticket: i32, answer: QString);
        /// The memory note's text: JSON `{text}`, or `{error}`.
        #[qinvokable]
        fn memory_text(self: &Backend) -> QString;
        /// Saves the memory note's text.
        #[qinvokable]
        fn set_memory_text(self: &Backend, text: &QString);
        /// Whether the window is in front (a reply that ends while it isn't may be told of).
        #[qinvokable]
        fn set_window_active(self: &Backend, active: bool);
        /// How much of the window the user sees: "inUse", "shown" or "hidden".
        #[qinvokable]
        fn set_window_seen(self: &Backend, seen: &QString);
        /// Opens a folder in the file manager: "data" (~/local-llm), "chats", or the folder of the
        /// model file `file`. Under test it is only logged. False if it couldn't.
        #[qinvokable]
        fn open_folder(self: &Backend, which: &QString, file: &QString) -> bool;
        /// The data folder, as "~/local-llm".
        #[qinvokable]
        fn data_folder(self: &Backend) -> QString;
        /// What keeps the API keys from the coding agent here ([`llm_panel_engine::keys::protection`]).
        #[qinvokable]
        fn keys_note(self: &Backend) -> QString;
        /// A path as the user knows it: the home folder as "~".
        #[qinvokable]
        fn tilde(self: &Backend, path: &QString) -> QString;
        /// The saved chats: JSON `{count, bytes}`.
        #[qinvokable]
        fn chats_size(self: &Backend) -> QString;
        /// A local profile's model file (a name in the models folder, or a path): JSON `{path,
        /// size, found}`.
        #[qinvokable]
        fn model_file(self: &Backend, file: &QString) -> QString;
        /// The memory note's facts: JSON `{facts: [{line, text, out}], tokens, budget, path}`.
        #[qinvokable]
        fn memory_facts(self: &Backend) -> QString;
        /// Changes the memory note: "add" a fact, "edit" or "delete" the fact on `line`, or makes
        /// `text` the whole note ("text"). The facts after it (as `memoryFacts` gives them), or
        /// `{error}`.
        #[qinvokable]
        fn memory_change(self: &Backend, op: &QString, line: i32, text: &QString, was: &QString) -> QString;
        /// The model files there are, for a local profile: JSON `{gguf, basalt}`, lists of names.
        #[qinvokable]
        fn model_files(self: &Backend) -> QString;
        /// What About shows: JSON `{version, system, qt, gpu}`.
        #[qinvokable]
        fn about(self: &Backend) -> QString;
        /// The Tools menu: JSON `{model, tools: [{key, name, installed, perProject}], recent:
        /// [{label, path}]}`.
        #[qinvokable]
        fn tools(self: &Backend) -> QString;
        /// Opens a tool of the Tools menu ("hermes", "opencode", "dsh", "aider") in a terminal, in
        /// the folder `dir` ("~/…" in the home folder).
        #[qinvokable]
        fn open_tool(self: &Backend, tool: &QString, dir: &QString);
        /// What quitting would leave running: JSON `{items: [names], generating}`.
        #[qinvokable]
        fn running(self: &Backend) -> QString;
        /// The quit prompt's "Quit and stop them": quitting stops what `running` names.
        #[qinvokable]
        fn stop_all_on_quit(self: &Backend);
        /// Something to tell the user for a moment ("Conversation compacted", an error). `stay`:
        /// until they close it.
        #[qsignal]
        fn toast(self: Pin<&mut Backend>, text: QString, error: bool, stay: bool);
    }
}

pub struct BackendRust {
    version: QString,
    webengine: bool,
    testing: bool,
    server_state: QString,
    server_note: QString,
    server_address: QString,
    server_detail: QString,
    glimmer: bool,
    preset: QString,
    preset_now: QString,
    side_name: QString,
    side_state: QString,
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
    engine: QString,
    profiles: QString,
    remote: bool,
    context_choice: i32,
    share: QString,
    settings: QString,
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
            server_detail: QString::default(),
            glimmer: false,
            preset: QString::default(),
            preset_now: QString::default(),
            side_name: QString::default(),
            side_state: QString::default(),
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
            engine: QString::default(),
            profiles: QString::from("[]"),
            remote: false,
            context_choice: 0,
            share: QString::from("{}"),
            settings: QString::from("{}"),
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

    fn show_artifact(&self, kind: &QString, title: &QString, source: &QString, chat: &QString, artifact: &QString, temporary: bool) -> QString {
        #[cfg(feature = "webengine")]
        {
            let (chat, artifact) = (chat.to_string(), artifact.to_string());
            let owner = crate::artifacts::Owner { chat: &chat, artifact: &artifact, temporary };
            QString::from(crate::artifacts::register(&kind.to_string(), &title.to_string(), &source.to_string(), Some(owner)).as_str())
        }
        #[cfg(not(feature = "webengine"))]
        {
            let _ = (kind, title, source, chat, artifact, temporary);
            QString::default()
        }
    }

    #[cfg(feature = "webengine")]
    fn artifact_has_saved(&self, chat: &QString, artifact: &QString) -> bool {
        crate::saved::has(&chat.to_string(), &artifact.to_string())
    }

    #[cfg(feature = "webengine")]
    fn saved_data(&self) -> QString {
        QString::from(crate::saved::size().to_string().as_str())
    }

    #[cfg(feature = "webengine")]
    fn clear_saved(self: Pin<&mut Self>, chat: &QString, artifact: &QString) -> QString {
        let r = if chat.is_empty() { crate::saved::clear_all() } else { crate::saved::clear(&chat.to_string(), &artifact.to_string()) };
        self.saved_cleared();
        QString::from(r.err().map(|e| format!("Couldn't clear all of it: {e}")).unwrap_or_default().as_str())
    }

    #[cfg(not(feature = "webengine"))]
    fn artifact_has_saved(&self, _: &QString, _: &QString) -> bool {
        false
    }

    #[cfg(not(feature = "webengine"))]
    fn saved_data(&self) -> QString {
        QString::from(r#"{"count": 0, "bytes": 0}"#)
    }

    #[cfg(not(feature = "webengine"))]
    fn clear_saved(self: Pin<&mut Self>, _: &QString, _: &QString) -> QString {
        QString::default()
    }

    #[cfg(feature = "webengine")]
    fn artifact_file_name(&self, title: &QString) -> QString {
        QString::from(crate::standalone::name_for(&title.to_string()).as_str())
    }

    #[cfg(not(feature = "webengine"))]
    fn artifact_file_name(&self, title: &QString) -> QString {
        title.clone()
    }

    #[cfg(feature = "webengine")]
    fn save_artifact(&self, kind: &QString, title: &QString, source: &QString, path: &QString, replace: bool) -> QString {
        let Some(path) = crate::messages::local_path(&path.to_string()) else { return QString::from("{}") };
        let v = match crate::standalone::save(&version(kind, title, source), &path, replace) {
            Ok(to) => json!({"path": tilde(&to)}),
            Err((to, None)) => json!({"exists": tilde(&to)}),
            Err((to, Some(e))) => json!({"error": format!("Couldn't save {}: {e}", tilde(&to))}),
        };
        QString::from(v.to_string().as_str())
    }

    #[cfg(not(feature = "webengine"))]
    fn save_artifact(&self, _: &QString, _: &QString, _: &QString, _: &QString, _: bool) -> QString {
        QString::from("{}")
    }

    #[cfg(feature = "webengine")]
    fn open_artifact_outside(&self, kind: &QString, title: &QString, source: &QString) -> QString {
        let v = version(kind, title, source);
        let file = match crate::standalone::write_page(&store::root().join("artifact-pages"), &v) {
            Ok(f) => f,
            Err(e) => return QString::from(format!("Couldn't write the page: {e}").as_str()),
        };
        if self.testing {
            println!("open: page {}", tilde(&file));
            return QString::default();
        }
        if crate::start::ffi::open_local(&file.to_string_lossy()) {
            QString::default()
        } else {
            QString::from("Couldn't find a browser to open the page")
        }
    }

    #[cfg(not(feature = "webengine"))]
    fn open_artifact_outside(&self, _: &QString, _: &QString, _: &QString) -> QString {
        QString::from("This build has no artifacts")
    }

    fn artifact_url_allowed(&self, url: &QString) -> bool {
        #[cfg(feature = "webengine")]
        {
            crate::artifacts::page_allowed(&url.to_string())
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

    fn start_model(&self) {
        hub().send(Msg::Server(ServerAct::Start));
    }

    fn stop_model(&self) {
        hub().send(Msg::Server(ServerAct::Stop));
    }

    fn select_profile(&self, index: i32) {
        if let Ok(i) = usize::try_from(index) {
            hub().send(Msg::Server(ServerAct::Profile(i)));
        }
    }

    fn set_context(&self, tokens: i32) {
        if let Ok(t) = u64::try_from(tokens) {
            hub().send(Msg::Server(ServerAct::Context(t)));
        }
    }

    fn set_preset(&self, key: &QString) {
        hub().send(Msg::Server(ServerAct::Preset(key.to_string())));
    }

    fn preset_choices(&self) -> QString {
        use llm_panel_engine::glimmer::Preset;
        let list: Vec<Value> = Preset::ALL.iter().map(|p| json!({"key": p.key(), "label": p.name(), "hint": p.hint(), "context": store::fmt_k(p.ctx())})).collect();
        QString::from(Value::Array(list).to_string().as_str())
    }

    fn switch_model(&self, id: &QString) {
        hub().send(Msg::Server(ServerAct::Switch(id.to_string())));
    }

    /// From the chat thread: the question before one local model stops for another.
    pub fn ask_switch(self: Pin<&mut Self>, id: String, from: String, to: String, why: String) {
        if self.testing {
            println!("switch asked: {from} -> {to}: {why}");
        }
        let q = |s: String| QString::from(s.as_str());
        self.switch_asked(q(id), q(from), q(to), q(why));
    }

    fn context_choices(&self) -> QString {
        let list: Vec<Value> = server::CTX_CHOICES.iter().rev().map(|&(tokens, label, hint)| json!({"tokens": tokens, "label": label, "hint": hint})).collect();
        QString::from(Value::Array(list).to_string().as_str())
    }

    fn share_key(self: Pin<&mut Self>, make_new: bool) -> QString {
        match hub().ask(|tx| Msg::ShareKey(make_new, tx), Duration::from_secs(5)) {
            Some(Ok(k)) => QString::from(k.as_str()),
            r => {
                let why = r.and_then(Result::err).unwrap_or_else(|| "The key couldn't be read just now. Try again.".into());
                self.show_toast(why, true, false);
                QString::default()
            }
        }
    }

    fn server_log(&self) -> QString {
        QString::from(server::tail_log(400).as_str())
    }

    fn server_log_file(&self) -> QString {
        QString::from(tilde(&server::log_file()).as_str())
    }

    fn show_theme(&self, key: &QString) {
        crate::theme::show_everywhere(&key.to_string());
    }

    fn page_theme(&self) -> QString {
        #[cfg(feature = "webengine")]
        return QString::from(crate::pages::theme_message(crate::theme::now()).as_str());
        #[cfg(not(feature = "webengine"))]
        QString::default()
    }

    fn set_setting(&self, key: &QString, value: &QString) {
        match serde_json::from_str::<Value>(&value.to_string()) {
            Ok(v) => hub().send(Msg::Setting(key.to_string(), v)),
            Err(e) => eprintln!("locallm-app: setting {key}: not JSON ({e})"),
        }
    }

    fn profile_list(&self) -> QString {
        QString::from(profiles_answer(hub().ask(Msg::Profiles, Duration::from_secs(2))).as_str())
    }

    fn ask_company(self: Pin<&mut Self>, ticket: i32, what: &QString, profile: &QString) {
        let (qt, what, profile) = (self.qt_thread(), what.to_string(), profile.to_string());
        std::thread::spawn(move || {
            // (no answer isn't "no key": the saved one couldn't be asked for)
            let answer = match hub().ask(Msg::Profiles, Duration::from_secs(5)) {
                Some((had, _)) => crate::vendors::ask(&what, &profile, &had).to_string(),
                None => serde_json::json!({"ok": false, "text": "LocalLM is busy and didn't send anything. Try again in a moment."}).to_string(),
            };
            let _ = qt.queue(move |b| b.company_answered(ticket, QString::from(answer.as_str())));
        });
    }

    fn save_profiles(&self, profiles: &QString, active: i32, seen: &QString) -> QString {
        let Some(seen) = seen_profiles(&seen.to_string()) else {
            return QString::from("The profiles couldn't be read, so nothing was saved. Close this and open it again.");
        };
        let (profiles, keys) = match crate::vendors::from_window(&profiles.to_string()) {
            Ok(p) => p,
            Err(e) => return QString::from(e.as_str()),
        };
        let active = usize::try_from(active).unwrap_or(0);
        let r = hub().ask(|reply| Msg::SetProfiles { profiles, keys, active, seen, reply }, Duration::from_secs(5));
        QString::from(match r {
            Some(Ok(())) => String::new(),
            Some(Err(e)) => e,
            None => "The chat thread didn't answer".into(),
        }.as_str())
    }

    fn same_server(&self, a: &QString, b: &QString) -> bool {
        llm_panel_engine::keys::same_server(&a.to_string(), &b.to_string())
    }

    fn memory_text(&self) -> QString {
        QString::from(match memory::read() {
            Ok(text) => json!({"text": text}),
            Err(e) => json!({"error": e}),
        }.to_string().as_str())
    }

    fn set_memory_text(&self, text: &QString) {
        hub().send(Msg::SetMemory(text.to_string()));
    }

    fn set_window_seen(&self, seen: &QString) {
        use server::Seen;
        let seen = match seen.to_string().as_str() {
            "inUse" => Seen::InUse,
            "shown" => Seen::Shown,
            _ => Seen::Hidden,
        };
        server::set_seen(seen);
    }

    fn set_window_active(&self, active: bool) {
        hub().send(Msg::Active(active));
    }

    fn open_folder(&self, which: &QString, file: &QString) -> bool {
        let dir = match which.to_string().as_str() {
            "data" => store::root(),
            "chats" => store::chat_dir(),
            // where the agent's screenshot tool keeps them (made 0700 by its first picture)
            "screenshots" => match llm_panel_engine::shot::dir() {
                d if d.is_dir() => d,
                _ => store::root(),
            },
            "model" => match model_path(&file.to_string()).parent() {
                Some(d) => d.to_path_buf(),
                None => return false,
            },
            _ => return false,
        };
        if self.testing {
            println!("open: {which} {}", tilde(&dir));
            return true;
        }
        crate::start::ffi::open_local(&dir.to_string_lossy())
    }

    fn data_folder(&self) -> QString {
        QString::from(tilde(&store::root()).as_str())
    }

    fn keys_note(&self) -> QString {
        QString::from(llm_panel_engine::keys::protection())
    }

    fn tilde(&self, path: &QString) -> QString {
        QString::from(tilde(std::path::Path::new(&path.to_string())).as_str())
    }

    fn chats_size(&self) -> QString {
        let (mut count, mut bytes) = (0u64, 0u64);
        for e in std::fs::read_dir(store::chat_dir()).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "json") {
                count += 1;
                bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
        QString::from(json!({"count": count, "bytes": bytes}).to_string().as_str())
    }

    fn model_file(&self, file: &QString) -> QString {
        let path = model_path(&file.to_string());
        let size = size_of(&path);
        QString::from(json!({"path": tilde(&path), "size": size.map(gib).unwrap_or_default(), "found": size.is_some()}).to_string().as_str())
    }

    fn memory_facts(&self) -> QString {
        QString::from(match memory::read() {
            Ok(text) => facts_json(&text),
            Err(e) => json!({"error": e}).to_string(),
        }.as_str())
    }

    fn memory_change(&self, op: &QString, line: i32, text: &QString, was: &QString) -> QString {
        let r = memory::change(|now| changed_note(&now, &op.to_string(), usize::try_from(line).ok(), &text.to_string(), &was.to_string()).map(|new| (Some(new.clone()), new)));
        QString::from(match r {
            Ok(new) => facts_json(&new),
            Err(e) => json!({"error": e}).to_string(),
        }.as_str())
    }

    fn tools(&self) -> QString {
        let v = hub().ask(Msg::Tools, Duration::from_secs(5)).unwrap_or_else(|| json!({"model": "", "tools": [], "recent": []}));
        QString::from(v.to_string().as_str())
    }

    fn open_tool(&self, tool: &QString, dir: &QString) {
        hub().send(Msg::OpenTool { tool: tool.to_string(), dir: dir.to_string() });
    }

    fn running(&self) -> QString {
        // (no answer in time: nothing to ask about, as before this prompt)
        let v = hub().ask(Msg::Running, Duration::from_secs(5)).unwrap_or_else(|| json!({"items": [], "generating": false}));
        QString::from(v.to_string().as_str())
    }

    fn stop_all_on_quit(&self) {
        crate::hub::stop_all_on_quit();
    }

    fn model_files(&self) -> QString {
        QString::from(json!({"gguf": server::discover_ggufs(), "basalt": server::discover_basalts()}).to_string().as_str())
    }

    fn about(&self) -> QString {
        let os = match std::env::consts::OS {
            "linux" => "Linux",
            "windows" => "Windows",
            "macos" => "macOS",
            o => o,
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            a => a,
        };
        QString::from(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "system": format!("{os} {arch}"),
            "qt": crate::start::ffi::qt_version(),
            "gpu": gpu_name(),
        }).to_string().as_str())
    }

    /// From the chat thread: the status as it is now.
    pub fn set_status(mut self: Pin<&mut Self>, st: Status) {
        if self.testing && (self.server_state.to_string() != st.server_state || self.server_note.to_string() != st.server_note) {
            println!("server: {} {}", st.server_state, st.server_note);
        }
        if self.testing && self.share.to_string() != st.share {
            let v: serde_json::Value = serde_json::from_str(&st.share).unwrap_or_default();
            let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
            println!("share: {} {} looks {}", s("state"), s("url"), llm_panel_engine::share::real_looks());
        }
        let q = |s: &str| QString::from(s);
        put!(self, server_state, server_state_changed, q(&st.server_state));
        put!(self, server_note, server_note_changed, q(&st.server_note));
        put!(self, server_address, server_address_changed, q(&st.server_address));
        let side = |s: &str| if st.remote { q(s) } else { QString::default() };
        put!(self, server_detail, server_detail_changed, q(&st.server_detail));
        put!(self, glimmer, glimmer_changed, st.glimmer);
        put!(self, preset, preset_changed, q(&st.preset));
        put!(self, preset_now, preset_now_changed, q(&st.preset_now));
        put!(self, side_name, side_name_changed, side(&st.local_name));
        put!(self, side_state, side_state_changed, side(&st.local_state));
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
        put!(self, engine, engine_changed, q(&st.engine));
        put!(self, profiles, profiles_changed, q(&st.profiles));
        put!(self, remote, remote_changed, st.remote);
        put!(self, context_choice, context_choice_changed, st.context_choice.min(i32::MAX as u64) as i32);
        put!(self, settings, settings_changed, q(&st.settings));
        put!(self, share, share_changed, q(&st.share));
    }

    /// From the chat thread: a toast.
    pub fn show_toast(self: Pin<&mut Self>, text: String, err: bool, stay: bool) {
        if self.testing {
            println!("toast: {}{text}", if err { "error: " } else { "" });
        }
        self.toast(QString::from(text.as_str()), err, stay);
    }

    fn blocks(&self, text: &QString, look: &QString) -> QString {
        use crate::markdown::{Look, blocks_json, highlight, prose_blocks};
        let look = Look::from_json(&look.to_string());
        QString::from(blocks_json(&prose_blocks(&text.to_string(), false, &look), false, |b| highlight(&b.code, &b.lang, &look)).as_str())
    }

    fn fix_request(&self, about: &QString) -> QString {
        QString::from(crate::pane::fix_request(&serde_json::from_str(&about.to_string()).unwrap_or_default()).as_str())
    }

    fn compare(&self, old: &QString, new: &QString) -> QString {
        QString::from(crate::pane::compare(&old.to_string(), &new.to_string()).to_string().as_str())
    }

    fn highlight(&self, code: &QString, lang: &QString) -> QString {
        let look = crate::markdown::Look::default();
        QString::from(crate::markdown::highlight(&code.to_string(), &lang.to_string(), &look).as_str())
    }
}

/// A model file: a path, or a name in the models folder (a Basalt model in ~/local-llm/models, a
/// GGUF in its gguf folder).
fn model_path(file: &str) -> std::path::PathBuf {
    let p = std::path::PathBuf::from(file);
    if p.is_absolute() {
        p
    } else if (store::ModelProfile { model: file.into(), use_script: false, ..Default::default() }).is_glimmer() {
        store::root().join(p)
    } else if file.to_lowercase().ends_with(".basalt") {
        store::root().join("models").join(p)
    } else {
        store::models_dir().join(p)
    }
}

/// The bytes of a file, or of everything in a folder (a model can be a folder of files).
fn size_of(path: &std::path::Path) -> Option<u64> {
    let m = std::fs::metadata(path).ok()?;
    if !m.is_dir() {
        return Some(m.len());
    }
    Some(std::fs::read_dir(path).ok()?.flatten().filter_map(|e| size_of(&e.path())).sum())
}

/// 34359738368 → "32.0 GiB"
fn gib(bytes: u64) -> String {
    let g = bytes as f64 / (1u64 << 30) as f64;
    if g >= 1.0 { format!("{g:.1} GiB") } else { format!("{:.0} MiB", bytes as f64 / (1u64 << 20) as f64) }
}

/// The graphics card with its memory: "NVIDIA GeForce RTX 5070 Ti · 16 GB" ("" when there is none
/// nvidia-smi can see). Asked once.
fn gpu_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| match server::detect_gpu_full() {
        Some((name, mib, _)) if mib > 0 => format!("{name} · {} GB", (mib as f64 / 1024.0).round()),
        Some((name, _, _)) => name,
        None => String::new(),
    })
    .clone()
}

/// The facts of a memory note, for the Memory page.
fn facts_json(text: &str) -> String {
    let fit = memory::fit(text);
    let facts: Vec<Value> = text
        .lines()
        .enumerate()
        .filter_map(|(i, l)| memory::fact_of(l).map(|f| json!({"line": i, "text": f, "out": fit.left_out.contains(&i)})))
        .collect();
    json!({"facts": facts, "tokens": fit.tokens, "budget": memory::BUDGET_TOKENS, "path": tilde(&memory::path())}).to_string()
}

/// `profile_list`'s JSON: the chat thread's profiles, or why there are none to show.
fn profiles_answer(answer: Option<(Vec<llm_panel_engine::store::ModelProfile>, usize)>) -> String {
    match answer {
        Some((profiles, active)) => crate::vendors::for_window(&profiles, active),
        // (never an empty list: the editor would save its one new profile over all of them)
        None => json!({"error": "The profiles couldn't be read: LocalLM is busy. Close this and try again."}),
    }
    .to_string()
}

/// What `profile_list` answered with; `None` for its error.
fn seen_profiles(answer: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(answer).ok()?;
    (v["active"].is_u64() && v["profiles"].is_array()).then_some(v)
}

/// The note `now` with one change (`memory_change`), tidied for saving. `was` is the fact the page
/// showed at `line`: another one there now stays.
fn changed_note(now: &str, op: &str, line: Option<usize>, text: &str, was: &str) -> Result<String, String> {
    let fact = memory::one_line(text);
    let mut lines: Vec<String> = now.lines().map(String::from).collect();
    let at = |lines: &Vec<String>| line.filter(|&l| l < lines.len() && memory::fact_of(&lines[l]) == Some(was)).ok_or_else(|| "That fact has changed: look again".to_string());
    match op {
        "add" => {
            if fact.is_empty() {
                return Err("There's nothing to remember".into());
            }
            let key = |f: &str| memory::one_line(f).to_lowercase();
            if memory::facts(now).iter().any(|f| key(f) == key(&fact)) {
                return Err("The note already has that fact".into());
            }
            lines.push(format!("- {fact}"));
        }
        "edit" if fact.is_empty() => {
            let l = at(&lines)?;
            lines.remove(l);
        }
        "edit" => {
            let l = at(&lines)?;
            lines[l] = format!("- {fact}");
        }
        "delete" => {
            let l = at(&lines)?;
            lines.remove(l);
        }
        "text" => return Ok(memory::normalize(text)),
        _ => return Err(format!("unknown change {op}")),
    }
    Ok(memory::normalize(&lines.join("\n")))
}

/// A path as the user knows it: the home folder as "~".
pub fn tilde(p: &std::path::Path) -> String {
    let p = p.to_string_lossy().into_owned();
    let Ok(home) = std::env::var("HOME") else { return p };
    // (also the home as a canonical path is spelled: one reached through a link, or `..`)
    let real = std::fs::canonicalize(&home).ok().map(|r| r.to_string_lossy().into_owned());
    for h in std::iter::once(home).chain(real) {
        let h = h.trim_end_matches(['/', '\\']);
        if h.is_empty() {
            continue;
        }
        if p == h {
            return "~".into();
        }
        if p.starts_with(h) && p[h.len()..].starts_with(['/', '\\']) {
            return format!("~{}", &p[h.len()..]);
        }
    }
    p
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

#[cfg(feature = "webengine")]
fn version(kind: &QString, title: &QString, source: &QString) -> crate::pages::Version {
    crate::pages::Version { title: title.to_string(), kind: crate::pages::Kind::parse(&kind.to_string()), source: source.to_string() }
}

#[cfg(test)]
mod tests {
    use super::{changed_note, gib, grouped, note_size, profiles_answer, seen_profiles};
    use llm_panel_engine::memory;
    use llm_panel_engine::store::ModelProfile;

    /// A chat thread too slow to answer is an error for the editor, never "there are no profiles".
    #[test]
    fn a_model_is_looked_for_where_its_engine_keeps_it() {
        let root = llm_panel_engine::store::root();
        for (file, at) in [("glimmer-exl3-cpp/models/honkware-uncensored-sc", "glimmer-exl3-cpp/models/honkware-uncensored-sc"), ("q.basalt", "models/q.basalt")] {
            assert_eq!(super::model_path(file), root.join(at));
        }
        assert_eq!(super::model_path("a.gguf"), llm_panel_engine::store::models_dir().join("a.gguf"));
    }

    #[test]
    fn profiles_that_cant_be_read_are_an_error_not_an_empty_list() {
        let none: serde_json::Value = serde_json::from_str(&profiles_answer(None)).unwrap();
        assert!(none["error"].is_string() && none.get("profiles").is_none(), "{none}");
        assert_eq!(seen_profiles(&none.to_string()), None);
        let mine = (vec![ModelProfile { name: "Mine".into(), api_key: "sk".into(), ..Default::default() }], 0);
        let shown = profiles_answer(Some(mine.clone()));
        assert!(!shown.contains("\"sk\""), "the window never gets a key: {shown}");
        assert_eq!(seen_profiles(&shown), Some(crate::vendors::for_window(&mine.0, mine.1)));
    }

    #[test]
    fn the_memory_page_changes_one_fact_at_a_time() {
        let note = "# About me\n- Likes tea.\n\n* Builds with --release.\n";
        assert_eq!(changed_note(note, "add", None, "  Uses   fish  ", "").unwrap(), "# About me\n- Likes tea.\n- Builds with --release.\n- Uses fish\n");
        assert!(changed_note(note, "add", None, "likes TEA.", "").unwrap_err().contains("already"));
        assert!(changed_note(note, "add", None, " ", "").is_err());
        assert_eq!(changed_note(note, "edit", Some(3), "Builds in debug.", "Builds with --release.").unwrap(), "# About me\n- Likes tea.\n- Builds in debug.\n");
        assert_eq!(changed_note(note, "edit", Some(1), "", "Likes tea.").unwrap(), "# About me\n- Builds with --release.\n");
        assert_eq!(changed_note(note, "delete", Some(1), "", "Likes tea.").unwrap(), "# About me\n- Builds with --release.\n");
        // a line that isn't a fact (the heading, a blank line, past the end) is refused
        for l in [0, 2, 9] {
            assert!(changed_note(note, "delete", Some(l), "", "").is_err(), "line {l}");
        }
        // nor is a line that holds another fact by now than the one the page showed
        assert!(changed_note(note, "delete", Some(1), "", "Likes coffee.").unwrap_err().contains("has changed"));
        assert_eq!(changed_note(note, "text", None, "one\n\n- two", "").unwrap(), "- one\n- two\n");
    }

    #[test]
    fn sizes_read_as_the_design_writes_them() {
        assert_eq!(gib(32 << 30), "32.0 GiB");
        assert_eq!(gib(1536 << 20), "1.5 GiB");
        assert_eq!(gib(300 << 20), "300 MiB");
    }

    #[test]
    fn the_notes_size_reads_as_the_design_writes_it() {
        assert_eq!((grouped(7), grouped(431), grouped(2048), grouped(1234567)), ("7".into(), "431".into(), "2,048".into(), "1,234,567".into()));
        let fit = memory::fit("- Likes tea.\n- Builds with --release.\n");
        assert_eq!(fit.facts, 2);
        assert_eq!(note_size(&fit), format!("2 facts, {} of 2,048 tokens", fit.tokens));
        assert!(note_size(&memory::fit("- One.")).starts_with("1 fact,"));
    }
}
