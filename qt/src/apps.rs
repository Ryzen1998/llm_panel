//! `Apps`: artifacts installed as apps, for the main window (the pane's Install as app, the update
//! offer under an artifact's row, Settings › Apps). The work is the engine's
//! (`artifact_apps.rs`); each change runs on a thread of its own and says when it's done
//! (`finished`), then the list (`list`, JSON) is read again.
//!
//! At LLM Panel's start the list is read once after `sweep` (half removals and stale half
//! installs) and `repair` (launchers whose program moved now start this one).
//!
//! The icon is drawn by QML (`AppIcon`, grabbed at each of `artifact_apps::ICON_SIZES` into the
//! folder `iconFolder` gives) and read here as PNGs.
use crate::app_window::{self, kind_word, size_words};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use llm_panel_engine::artifact_apps::{self, Manifest, NewApp, Origin, Places};
use llm_panel_engine::old_artifacts::{self, Seg, State};
use llm_panel_engine::{platform, programs, store};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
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
        // [{id, name, kind, kindWord, version, latest, chat, artifact, chatTitle, saved, desktop,
        //   internet, pending, running, undo}], by name
        #[qproperty(QString, list, READ, NOTIFY)]
        #[qproperty(bool, windows, READ, CONSTANT)]
        // where the apps are ("~/local-llm/apps")
        #[qproperty(QString, folder, READ, CONSTANT)]
        // whether there's a desktop folder to put a launcher on
        #[qproperty(bool, can_desktop, READ, CONSTANT)]
        type Apps = super::AppsRust;

        /// Reads the list again.
        #[qinvokable]
        fn refresh(self: &Apps);
        /// A new empty folder for the icon's PNGs (`<n>.png`), for `install`.
        #[qinvokable]
        fn icon_folder(self: &Apps) -> QString;
        /// Installs an artifact: JSON {name, desktop, internet, kind, title, source, version,
        /// chat, artifact, chatTitle, icons (the folder from `iconFolder`)}. `finished("install",
        /// id, error)`.
        #[qinvokable]
        fn install(self: &Apps, args: &QString);
        /// Gives the app another version of its artifact. `finished("update", id, error)`.
        #[qinvokable]
        fn update(self: &Apps, id: &QString, kind: &QString, title: &QString, source: &QString, version: i32);
        /// Gives the app the latest version its chat has (Settings' Update).
        #[qinvokable]
        fn update_from_chat(self: &Apps, id: &QString);
        #[qinvokable]
        fn undo_update(self: &Apps, id: &QString);
        /// Removes the app; an open window of it is asked to close first. `finished("remove", …)`.
        #[qinvokable]
        fn remove(self: &Apps, id: &QString);
        #[qinvokable]
        fn set_desktop(self: &Apps, id: &QString, on: bool);
        #[qinvokable]
        fn set_internet(self: &Apps, id: &QString, on: bool);
        #[qinvokable]
        fn show_folder(self: &Apps, id: &QString);
        /// Starts the app (or brings its window forward).
        #[qinvokable]
        fn open(self: &Apps, id: &QString);
        /// Something done: `op` ("install", "update", "undo", "remove", "desktop", "internet",
        /// "open"), the app, and what went wrong ("" when nothing did).
        #[qsignal]
        fn finished(self: Pin<&mut Apps>, op: QString, id: QString, error: QString);
    }

    impl cxx_qt::Threading for Apps {}
    impl cxx_qt::Initialize for Apps {}
}

pub struct AppsRust {
    list: QString,
    windows: bool,
    folder: QString,
    can_desktop: bool,
}

impl Default for AppsRust {
    fn default() -> Self {
        let places = places().ok();
        AppsRust {
            list: QString::from("[]"),
            windows: platform::WINDOWS,
            folder: QString::from(store::tilde(&store::root().join("apps").to_string_lossy()).as_str()),
            can_desktop: places.is_some_and(|p| p.desktop.is_some()),
        }
    }
}

/// The user's places, or under test the fake home's only: a test window never writes a launcher
/// outside its own home.
fn places() -> Result<Places, String> {
    let p = Places::here()?;
    if std::env::var_os("LLM_PANEL_QT_FAKE").is_some() {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let inside = |q: &Path| !home.as_os_str().is_empty() && q.starts_with(&home);
        if !(inside(&p.apps) && inside(&p.menu) && (p.icons.as_os_str().is_empty() || inside(&p.icons)) && p.desktop.as_deref().is_none_or(inside)) {
            return Err("refusing: under test the app menu, icons and desktop must be inside the fake home (set XDG_DATA_HOME and XDG_CONFIG_HOME there)".into());
        }
    }
    Ok(p)
}

/// In an app's folder until its first start is over: what the artifact had saved in the chat's pane.
#[cfg_attr(not(feature = "webengine"), allow(dead_code))]
pub const START_DATA: &str = "start-data.json";

/// The program launchers start, by a path that stays the same across updates: the installed
/// command `~/local-llm/bin/locallm` (`locallm --app <id>` runs the window's program beside it),
/// else the `locallm` beside this program, else this program. Under test, this program.
fn program() -> PathBuf {
    let me = std::env::current_exe().unwrap_or_else(|_| programs::installed(programs::APP));
    if std::env::var_os("LLM_PANEL_QT_FAKE").is_some() {
        return me;
    }
    let installed = programs::installed(programs::COMMAND);
    if installed.is_file() {
        return installed;
    }
    programs::beside_me(programs::COMMAND).unwrap_or(me)
}

/// The latest finished version of an artifact in a chat, and its number as the chat window counts
/// them: a block that was never finished has a number too.
fn latest_in(messages: &[store::Message], artifact: &str) -> Option<(u32, old_artifacts::Artifact)> {
    messages
        .iter()
        .filter(|m| m.role == "assistant" && old_artifacts::may_have(&m.content))
        .flat_map(|m| old_artifacts::split(&m.content, false))
        .filter_map(|s| match s {
            Seg::Art(a) if a.id == artifact => Some(a),
            _ => None,
        })
        .zip(1..)
        .filter(|(a, _)| a.state == State::Done)
        .last()
        .map(|(a, n)| (n, a))
}

fn latest_in_chat(chat: &str, artifact: &str) -> Option<(u32, old_artifacts::Artifact)> {
    if chat.is_empty() || !chat.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return None;
    }
    let text = std::fs::read_to_string(store::chat_dir().join(format!("{chat}.json"))).ok()?;
    latest_in(&serde_json::from_str::<store::Chat>(&text).ok()?.messages, artifact)
}

fn entry(places: &Places, m: &Manifest) -> Value {
    let (chat, artifact, chat_title) = m.origin.as_ref().map(|o| (o.chat.as_str(), o.artifact.as_str(), o.chat_title.as_str())).unwrap_or(("", "", ""));
    let found = latest_in_chat(chat, artifact);
    let latest = found.as_ref().map_or(0, |f| f.0);
    // its own version, written again since (Try again gives a reply the same number)
    let rewritten = found.is_some_and(|(n, a)| n == m.version && artifact_apps::hash(&a.source) != m.hash);
    // the window's answer: whether it runs, and whether it has the internet the switch says
    let state = app_window::ask(&m.id, "state");
    json!({
        "id": m.id,
        "name": m.name,
        "kind": m.kind,
        "kindWord": kind_word(&m.kind),
        "version": m.version,
        "latest": latest.max(m.version),
        "rewritten": rewritten,
        "chat": chat,
        "artifact": artifact,
        "chatTitle": chat_title,
        "saved": size_words(artifact_apps::data_size(places, &m.id)),
        "desktop": m.desktop,
        "internet": m.internet,
        "running": state.is_some(),
        "pending": state.as_deref() == Some("restart"),
        "undo": m.previous.is_some(),
    })
}

fn read_list() -> String {
    let Ok(places) = places() else { return "[]".into() };
    Value::Array(artifact_apps::list(&places).iter().map(|m| entry(&places, m)).collect()).to_string()
}

impl cxx_qt::Initialize for qobject::Apps {
    fn initialize(self: Pin<&mut Self>) {
        // finish what an earlier run left half done, point moved launchers at this program, then
        // the list
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            if let Ok(p) = places() {
                artifact_apps::sweep(&p);
                for id in artifact_apps::repair(&p, &program()) {
                    println!("apps: {id}'s launchers start {} now", program().display());
                }
            }
            let list = read_list();
            let _ = qt.queue(move |a| a.set_list(list));
        });
    }
}

/// Starts an app's program and, on a thread of its own, waits for its end (unwaited, it would stay
/// in the process list until LLM Panel quits). Its process id.
fn start(mut cmd: std::process::Command) -> Result<u32, String> {
    let mut child = cmd.spawn().map_err(|e| format!("It didn't start: {e}"))?;
    let pid = child.id();
    let _ = std::thread::Builder::new().name("app-wait".into()).spawn(move || child.wait());
    Ok(pid)
}

impl qobject::Apps {
    fn set_list(mut self: Pin<&mut Self>, list: String) {
        let list = QString::from(list.as_str());
        if self.list != list {
            self.as_mut().rust_mut().list = list;
            self.as_mut().list_changed();
        }
    }

    /// Runs `work` on a thread of its own; then `finished(op, id, error)` and the list again.
    fn work(&self, op: &'static str, id: String, work: impl FnOnce(&Places) -> Result<String, String> + Send + 'static) {
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let (id, error) = match places().and_then(|p| work(&p)) {
                Ok(done) => (if done.is_empty() { id } else { done }, String::new()),
                Err(e) => (id, e),
            };
            let list = read_list();
            let _ = qt.queue(move |mut a| {
                a.as_mut().set_list(list);
                a.finished(QString::from(op), QString::from(id.as_str()), QString::from(error.as_str()));
            });
        });
    }

    fn refresh(&self) {
        self.work("refresh", String::new(), |_| Ok(String::new()));
    }

    fn icon_folder(&self) -> QString {
        let Ok(p) = places() else { return QString::default() };
        // a `.new-` folder: `sweep` clears one an install left behind
        let dir = p.apps.join(format!(".new-icons-{:08x}", fastrand::u32(..)));
        match std::fs::create_dir_all(&dir) {
            Ok(()) => QString::from(dir.to_string_lossy().as_ref()),
            Err(_) => QString::default(),
        }
    }

    fn install(&self, args: &QString) {
        let a: Value = serde_json::from_str(&args.to_string()).unwrap_or(Value::Null);
        self.work("install", String::new(), move |places| {
            let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
            let icons_dir = PathBuf::from(s("icons"));
            // only a folder `iconFolder` made
            let ours = icons_dir.parent() == Some(places.apps.as_path()) && icons_dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".new-icons-"));
            let icons: Vec<(u32, Vec<u8>)> = if ours {
                artifact_apps::ICON_SIZES.iter().filter_map(|n| std::fs::read(icons_dir.join(format!("{n}.png"))).ok().map(|b| (*n, b))).collect()
            } else {
                Vec::new()
            };
            if ours {
                let _ = std::fs::remove_dir_all(&icons_dir);
            }
            let origin = (!s("chat").is_empty() && !s("artifact").is_empty()).then(|| Origin { chat: s("chat"), artifact: s("artifact"), chat_title: s("chatTitle") });
            let program = program();
            let (name, kind, title, source) = (s("name"), s("kind"), s("title"), s("source"));
            let new = NewApp {
                name: &name,
                kind: &kind,
                title: &title,
                source: &source,
                version: a["version"].as_u64().unwrap_or(0) as u32,
                origin,
                desktop: a["desktop"].as_bool().unwrap_or(false),
                internet: a["internet"].as_bool().unwrap_or(false),
                program: &program,
            };
            let id = artifact_apps::install(places, &new, &icons)?.id;
            // what was saved in the pane comes along: a copy, which is the app's own from then on
            #[cfg(feature = "webengine")]
            if let Some(data) = crate::saved::data_for_app(&s("chat"), &s("artifact")) {
                use llm_panel_engine::platform::fs;
                use std::io::Write;
                let file = places.dir(&id).join(START_DATA);
                let made = fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&file).and_then(|mut f| f.write_all(data.as_bytes()));
                if let Err(e) = made {
                    eprintln!("apps: {} starts without what was saved in the chat: {e}", new.name);
                    let _ = std::fs::remove_file(&file);
                }
            }
            Ok(id)
        });
    }

    fn update(&self, id: &QString, kind: &QString, title: &QString, source: &QString, version: i32) {
        let (id, kind, title, source) = (id.to_string(), kind.to_string(), title.to_string(), source.to_string());
        self.work("update", id.clone(), move |places| {
            artifact_apps::update(places, &id, &kind, &title, &source, version.max(0) as u32).map(|_| String::new())
        });
    }

    fn update_from_chat(&self, id: &QString) {
        let id = id.to_string();
        self.work("update", id.clone(), move |places| {
            let (m, _) = artifact_apps::load(places, &id)?;
            let o = m.origin.as_ref().ok_or("It doesn't know the chat it came from.")?;
            let (number, latest) = latest_in_chat(&o.chat, &o.artifact).ok_or("Its chat doesn't have the artifact any more.")?;
            artifact_apps::update(places, &id, latest.kind.key(), &latest.title, &latest.source, number)?;
            Ok(String::new())
        });
    }

    fn undo_update(&self, id: &QString) {
        let id = id.to_string();
        self.work("undo", id.clone(), move |places| artifact_apps::undo_update(places, &id).map(|_| String::new()));
    }

    fn remove(&self, id: &QString) {
        let id = id.to_string();
        self.work("remove", id.clone(), move |places| {
            // an open window has the app's storage open: it closes first (3 s at most)
            if app_window::ask(&id, "close").is_some() {
                let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
                loop {
                    if matches!(artifact_apps::hold(places, &id), Ok(Some(_))) {
                        break;
                    }
                    if std::time::Instant::now() > until {
                        return Err("Its window didn't close. Close it, then remove it again.".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            artifact_apps::remove(places, &id).map(|_| String::new())
        });
    }

    fn set_desktop(&self, id: &QString, on: bool) {
        let id = id.to_string();
        self.work("desktop", id.clone(), move |places| artifact_apps::set_desktop(places, &id, on).map(|_| String::new()));
    }

    fn set_internet(&self, id: &QString, on: bool) {
        let id = id.to_string();
        self.work("internet", id.clone(), move |places| {
            artifact_apps::set_internet(places, &id, on)?;
            // an open window follows at once, so the list reads its state right
            let _ = app_window::ask(&id, "sync");
            Ok(String::new())
        });
    }

    fn show_folder(&self, id: &QString) {
        let Ok(p) = places() else { return };
        let id = id.to_string();
        if !artifact_apps::valid_id(&id) {
            return;
        }
        let dir = p.dir(&id);
        if std::env::var_os("LLM_PANEL_QT_STEPS").is_some() {
            println!("folder: would show {}", dir.display());
            return;
        }
        crate::start::ffi::open_local(&dir.to_string_lossy());
    }

    fn open(&self, id: &QString) {
        let id = id.to_string();
        self.work("open", id.clone(), move |places| {
            artifact_apps::load(places, &id)?;
            if app_window::ask(&id, "raise").is_some() {
                return Ok(String::new());
            }
            let me = std::env::current_exe().map_err(|e| format!("LocalLM's program wasn't found: {e}"))?;
            let mut cmd = std::process::Command::new(me);
            cmd.arg("--app").arg(&id).stdin(std::process::Stdio::null());
            // a test window's apps print to its log; the user's run on their own
            if std::env::var_os("LLM_PANEL_QT_STEPS").is_none() {
                cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            }
            start(cmd)?;
            Ok(String::new())
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn the_latest_version_has_the_number_the_chat_shows() {
        let says = |role: &str, content: &str| super::store::Message { role: role.into(), content: content.into(), ..Default::default() };
        let art = |words: &str| format!("Here:\n<artifact id=\"t\" type=\"html\" title=\"T\">\n{words}\n</artifact>");
        let cut = says("assistant", "<artifact id=\"t\" type=\"html\" title=\"T\">\n<p>cut");
        let mut chat = vec![says("assistant", &art("<p>1</p>")), cut.clone(), says("user", &art("<p>mine</p>")), says("assistant", &art("<p>3</p>"))];
        let latest = |chat: &[super::store::Message]| super::latest_in(chat, "t").map(|(n, a)| (n, a.source.trim().to_string()));
        assert_eq!(latest(&chat), Some((3, "<p>3</p>".into())));
        chat.push(cut);
        assert_eq!(latest(&chat), Some((3, "<p>3</p>".into())), "one that was never finished is no update");
        assert_eq!(super::latest_in(&chat, "other").map(|f| f.0), None);
    }

    #[test]
    fn an_app_that_ended_leaves_nothing_in_the_process_list() {
        let pid = super::start(std::process::Command::new("true")).unwrap();
        let t0 = std::time::Instant::now();
        while std::path::Path::new(&format!("/proc/{pid}")).exists() {
            assert!(t0.elapsed() < std::time::Duration::from_secs(5), "still listed");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(super::start(std::process::Command::new("/nonexistent/app")).is_err());
    }
}
