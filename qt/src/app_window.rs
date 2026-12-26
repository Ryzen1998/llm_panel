//! An installed app's own process (`locallm-app --app <id>`, CLAUDE.md "Artifact apps"): the one
//! artifact the app was made from, in a window under the app's own name and icon, with its own web
//! profile (what its pages save stays in `apps/<id>/web`). No chat, no model, no main window's
//! lock: only the app's own (one window per app, `artifact_apps::hold`).
//!
//! The window is `qml/AppMain.qml`; `AppHost` is what it asks Rust for. The app's socket
//! (`<runtime>/llm-panel-app-<id>.sock`) takes one line: `raise` (a second launch), `close`
//! (Settings is removing it), `sync` (Settings changed the switch: follow it now), `state` (answers `online`, `offline` or `restart`: Settings shows
//! "internet after restart" for the last).
//!
//! The internet switch (`Manifest::internet`): off, the web engine has the pane's dead proxy; on,
//! `app_net`'s filtering proxy, started here before Qt and kept for the process's life. Turning it
//! off while the window runs closes the proxy at once and reloads the page; turning it on again
//! opens it, if the window started with it. A window started without it says it starts at the
//! next start, and offers Restart now.
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use llm_panel_engine::app_net::{self, Event, Why};
use llm_panel_engine::artifact_apps::{self, Manifest, Places};
use llm_panel_engine::platform;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Mutex, OnceLock};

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
        #[qproperty(QString, app_id, READ, CONSTANT)]
        #[qproperty(QString, name, READ, NOTIFY)]
        // "app", "page", "image", "diagram", "document"
        #[qproperty(QString, kind_word, READ, NOTIFY)]
        // "react", "html", "svg", "mermaid", "markdown"
        #[qproperty(QString, kind, READ, NOTIFY)]
        #[qproperty(i32, version, READ, NOTIFY)]
        // the version installed since this window opened (it runs at the next start), or 0
        #[qproperty(i32, new_version, READ, NOTIFY)]
        #[qproperty(QString, chat_title, READ, CONSTANT)]
        #[qproperty(QString, installed_on, READ, CONSTANT)]
        #[qproperty(QString, folder, READ, CONSTANT)]
        #[qproperty(QString, saved_size, READ, NOTIFY)]
        #[qproperty(bool, on_desktop, READ, NOTIFY)]
        #[qproperty(bool, windows, READ, CONSTANT)]
        // the switch as saved
        #[qproperty(bool, internet, READ, NOTIFY)]
        // whether this window has the internet now
        #[qproperty(bool, online, READ, NOTIFY)]
        // the page that shows the artifact (llmpanel://localhost/show/…)
        #[qproperty(QString, url, READ, CONSTANT)]
        #[qproperty(bool, testing, READ, CONSTANT)]
        // the latest address the app tried and may not reach; `blocked_local`: refused as this
        // computer or the local network, internet or not
        #[qproperty(QString, blocked, READ, NOTIFY)]
        #[qproperty(bool, blocked_local, READ, NOTIFY)]
        type AppHost = super::AppHostRust;

        /// Reads the app's details again (Settings may have changed the switch or the desktop).
        #[qinvokable]
        fn poll(self: Pin<&mut AppHost>);
        /// The internet switch, from the window's menu or its banner.
        #[qinvokable]
        fn set_internet(self: Pin<&mut AppHost>, on: bool);
        /// The window is closing for Remove: the app is removed once it has.
        #[qinvokable]
        fn remove_app(self: &AppHost);
        /// The settings about themes (`Theme.asked`), as JSON.
        #[qinvokable]
        fn theme_settings(self: &AppHost) -> QString;
        /// The theme on show, and what the page is told of it (as `Backend.showTheme`, `pageTheme`).
        #[qinvokable]
        fn show_theme(self: &AppHost, key: &QString) -> QString;
        /// The window is closing to start again (Restart now).
        #[qinvokable]
        fn restart(self: &AppHost);
        #[qinvokable]
        fn show_folder(self: &AppHost);
        /// Opens a link the page asked for, on the user's click: http, https and mailto only.
        #[qinvokable]
        fn open_link(self: &AppHost, url: &QString) -> bool;
        #[qinvokable]
        fn dismiss_problem(self: Pin<&mut AppHost>);
        /// Whether the app's page may go to this address (only its own two origins).
        #[qinvokable]
        fn url_allowed(self: &AppHost, url: &QString) -> bool;
        /// A load the page reported blocked (its rules refused it), shown as the dead proxy's are.
        #[qinvokable]
        fn page_blocked(self: Pin<&mut AppHost>, uri: &QString);
        #[qinvokable]
        fn log(self: &AppHost, line: &QString);
        /// Under test: lines from stdin, as `step`.
        #[qinvokable]
        fn listen(self: Pin<&mut AppHost>);
        #[qsignal]
        fn step(self: Pin<&mut AppHost>, line: QString);
        /// The page is to be loaded again (the internet went off or on).
        #[qsignal]
        fn reload_asked(self: Pin<&mut AppHost>);
        /// Settings asked the app to close (it is being removed).
        #[qsignal]
        fn close_asked(self: Pin<&mut AppHost>);
    }

    impl cxx_qt::Threading for AppHost {}
    impl cxx_qt::Initialize for AppHost {}
}

/// How the window ended: as usual, or to be removed or started again.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Exit {
    Close,
    Remove,
    Restart,
}

/// What the process knows of its app, set before Qt starts.
struct Ctx {
    places: Places,
    id: String,
    url: String,
    first: Manifest,
    /// The filtering proxy, when the app started with its internet on.
    proxy: Option<app_net::Proxy>,
    exit: Mutex<Exit>,
}

static CTX: OnceLock<Ctx> = OnceLock::new();
/// The window's object, for the proxy's and the socket's threads.
static HOST: Mutex<Option<cxx_qt::CxxQtThread<qobject::AppHost>>> = Mutex::new(None);

fn ctx() -> &'static Ctx {
    CTX.get().expect("the app's context is set before Qt starts")
}

fn with_host(f: impl FnOnce(Pin<&mut qobject::AppHost>) + Send + 'static) {
    if let Some(t) = HOST.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = t.queue(f);
    }
}

/// The word for what an artifact of this kind is, as the screens say it.
pub fn kind_word(kind: &str) -> &'static str {
    match kind {
        "react" => "app",
        "html" => "page",
        "svg" => "image",
        "mermaid" => "diagram",
        "markdown" => "document",
        _ => "artifact",
    }
}

/// A size as the screens write it ("14 KB").
pub fn size_words(bytes: u64) -> String {
    match bytes {
        0 => "nothing yet".into(),
        b if b < 1024 => format!("{b} bytes"),
        b if b < 1024 * 1024 => format!("{} KB", b.div_ceil(1024)),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

/// The app's socket: where a second launch, Settings and the list reach its window. Named after
/// the app (`llm-panel-app-<id>.sock`), or after a hash of its id where that wouldn't fit a
/// socket's path.
pub fn sock_path(id: &str) -> PathBuf {
    let dir = llm_panel_engine::daemon::runtime_dir();
    let named = dir.join(format!("{}.sock", artifact_apps::desktop_id(id)));
    if platform::ipc::path_fits(&named) {
        return named;
    }
    // FNV-1a: the same in every build, so an older LLM Panel's window finds a newer app's socket
    let h = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    dir.join(format!("lpa-{h:016x}.sock"))
}

/// Sends one line to the app's open window; its answer (empty if it gave none), or `None` when no
/// window of the app is open.
pub fn ask(id: &str, line: &str) -> Option<String> {
    use std::io::{Read, Write};
    let mut s = platform::ipc::Stream::connect(&sock_path(id)).ok()?;
    s.write_all(format!("{line}\n").as_bytes()).ok()?;
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    Some(out.trim().to_string())
}

/// `locallm-app --app <id>`: the app's window, until it closes; the exit code.
pub fn run(id: &str) -> i32 {
    platform::user::init_home();
    platform::direct::init();
    let fail = |msg: &str| {
        eprintln!("locallm-app --app {id}: {msg}");
        platform::desktop::alert("The app didn't open", msg);
        1
    };
    if !cfg!(feature = "webengine") {
        return fail("This build of LocalLM has no Qt WebEngine, which apps run in.");
    }
    let testing = std::env::var_os("LLM_PANEL_QT_STEPS").is_some();
    if testing && let Err(e) = crate::demo::not_real_home() {
        return fail(&format!("LLM_PANEL_QT_STEPS: {e}"));
    }
    if !artifact_apps::valid_id(id) {
        return fail(&format!("“{id}” isn't an app's id."));
    }
    let places = match Places::here() {
        Ok(p) => p,
        Err(e) => return fail(&e),
    };
    let (m, source) = match artifact_apps::load(&places, id) {
        Ok(x) => x,
        Err(e) => return fail(&e),
    };
    // one window per app: its web storage is open in it
    let running = match artifact_apps::hold(&places, id) {
        Ok(Some(r)) => r,
        Ok(None) => {
            platform::desktop::allow_raise();
            if ask(id, "raise").is_none() {
                return fail(&format!("{} is already open.", m.name));
            }
            return 0;
        }
        Err(e) => return fail(&e),
    };
    if platform::WINDOWS
        && let Err(e) = platform::launcher::set_app_id(&artifact_apps::windows_app_id(id))
    {
        eprintln!("locallm-app --app {id}: the taskbar won't group it as its own app: {e}");
    }
    let sock = sock_path(id);
    let _ = std::fs::remove_file(&sock);
    match platform::ipc::Listener::bind(&sock) {
        Ok(l) => serve(l),
        Err(e) => eprintln!("locallm-app --app {id}: no socket, so a second launch can't bring it forward: {e}"),
    }

    #[cfg(feature = "webengine")]
    {
        use crate::artifacts::{self, Net};
        let proxy = if m.internet {
            match app_net::start(on_proxy_event) {
                Ok(p) => Some(p),
                Err(e) => {
                    eprintln!("locallm-app --app {id}: the internet proxy didn't start, so the app runs without: {e}");
                    None
                }
            }
        } else {
            None
        };
        artifacts::before_qt(match &proxy {
            Some(p) => Net::AppOnline(p.port()),
            None => Net::AppOffline,
        });
        artifacts::on_dead_proxy(|line| {
            // `CONNECT host:port HTTP/1.1`: the host is what the app tried to reach
            let target = line.split_whitespace().nth(1).unwrap_or("").to_string();
            if line.starts_with("CONNECT ") && !target.is_empty() {
                let host = host_of(&target);
                with_host(move |h| h.show_blocked(&host, false));
            }
        });
        artifacts::app_starts_with(places.dir(id).join(crate::apps::START_DATA));
        let url = artifacts::register(&m.kind, &m.title, &source, None);
        let _ = CTX.set(Ctx { places: places.clone(), id: id.to_string(), url, first: m.clone(), proxy, exit: Mutex::new(Exit::Close) });
    }

    cxx_qt::init_crate!(cxx_qt_lib);
    cxx_qt::init_crate!(llm_panel_qt);
    cxx_qt::init_qml_module!("LlmPanel");
    let start = crate::start::ffi::AppStart {
        desktop_id: m.desktop_id(),
        name: m.name.clone(),
        storage: places.web_dir(id).to_string_lossy().into_owned(),
        icon_dir: places.dir(id).join("icon").to_string_lossy().into_owned(),
    };
    // (nothing of its own to save: only that it ends)
    crate::start::at_the_end(|| {});
    let code = crate::start::ffi::run_app(&start);
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let _ = std::fs::remove_file(&sock);
    let exit = CTX.get().map(|c| *c.exit.lock().unwrap_or_else(|e| e.into_inner())).unwrap_or(Exit::Close);
    // the lock goes first: removing needs the folder free, and the new window needs the lock
    drop(running);
    match exit {
        Exit::Close => code,
        Exit::Remove => match artifact_apps::remove(&places, id) {
            Ok(_) => 0,
            Err(e) => fail(&format!("It couldn't be removed: {e}")),
        },
        Exit::Restart => {
            let me = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("locallm-app"));
            match std::process::Command::new(me).arg("--app").arg(id).spawn() {
                Ok(_) => 0,
                Err(e) => fail(&format!("It didn't start again: {e}")),
            }
        }
    }
}

/// `host:port` → host (an IPv6 address keeps its brackets).
fn host_of(target: &str) -> String {
    match target.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h.to_string(),
        _ => target.to_string(),
    }
}

/// The proxy's refusals, to the window: a local address gets its own banner.
fn on_proxy_event(e: &Event) {
    if std::env::var_os("LLM_PANEL_QT_STEPS").is_some() {
        println!("app-net: {e:?}");
    }
    if let Event::Refused { target, why } = e {
        let host = host_of(target);
        let local = *why == Why::Local;
        if matches!(why, Why::Local | Why::Off) {
            with_host(move |h| h.show_blocked(&host, local));
        }
    }
}

/// The app's socket: one line in, one line out.
fn serve(listener: platform::ipc::Listener) {
    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        for c in listener.incoming().flatten() {
            let mut line = String::new();
            let mut r = BufReader::new(c);
            let _ = r.get_mut().set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let _ = r.read_line(&mut line);
            let mut c = r.into_inner();
            match line.trim() {
                "raise" => crate::start::ffi::raise_window(),
                "close" => with_host(|h| h.close_asked()),
                // Settings changed the switch: the proxy follows it now, the window after
                "sync" => {
                    if let Some(cx) = CTX.get() {
                        if let (Some(proxy), Ok((m, _))) = (cx.proxy.as_ref(), artifact_apps::load(&cx.places, &cx.id)) {
                            proxy.set_open(m.internet);
                            #[cfg(feature = "webengine")]
                            crate::artifacts::set_online(m.internet);
                        }
                    }
                    with_host(|h| h.poll());
                    let _ = c.write_all(b"ok");
                }
                "state" => {
                    let state = match CTX.get() {
                        Some(cx) if cx.proxy.as_ref().is_some_and(|p| p.is_open()) => "online",
                        Some(cx) if artifact_apps::load(&cx.places, &cx.id).is_ok_and(|(m, _)| m.internet) => "restart",
                        _ => "offline",
                    };
                    let _ = c.write_all(state.as_bytes());
                }
                _ => {}
            }
        }
    });
}

pub struct AppHostRust {
    app_id: QString,
    name: QString,
    kind_word: QString,
    kind: QString,
    version: i32,
    new_version: i32,
    chat_title: QString,
    installed_on: QString,
    folder: QString,
    saved_size: QString,
    on_desktop: bool,
    windows: bool,
    internet: bool,
    online: bool,
    url: QString,
    testing: bool,
    blocked: QString,
    blocked_local: bool,
}

impl Default for AppHostRust {
    fn default() -> Self {
        let Some(cx) = CTX.get() else {
            // (only the app's own process loads AppMain)
            return AppHostRust {
                app_id: QString::default(),
                name: QString::default(),
                kind_word: QString::default(),
                kind: QString::default(),
                version: 0,
                new_version: 0,
                chat_title: QString::default(),
                installed_on: QString::default(),
                folder: QString::default(),
                saved_size: QString::default(),
                on_desktop: false,
                windows: platform::WINDOWS,
                internet: false,
                online: false,
                url: QString::default(),
                testing: false,
                blocked: QString::default(),
                blocked_local: false,
            };
        };
        let m = &cx.first;
        let installed = chrono::DateTime::from_timestamp(m.installed, 0)
            .map(|t| t.with_timezone(&chrono::Local).format("%-d %b %Y").to_string())
            .unwrap_or_default();
        AppHostRust {
            app_id: QString::from(m.id.as_str()),
            name: QString::from(m.name.as_str()),
            kind_word: QString::from(kind_word(&m.kind)),
            kind: QString::from(m.kind.as_str()),
            version: m.version.max(1) as i32,
            new_version: 0,
            chat_title: QString::from(m.origin.as_ref().map(|o| o.chat_title.as_str()).unwrap_or("")),
            installed_on: QString::from(installed.as_str()),
            folder: QString::from(llm_panel_engine::store::tilde(&cx.places.dir(&cx.id).to_string_lossy()).as_str()),
            saved_size: QString::from(size_words(artifact_apps::data_size(&cx.places, &cx.id)).as_str()),
            on_desktop: m.desktop,
            windows: platform::WINDOWS,
            internet: m.internet,
            online: cx.proxy.as_ref().is_some_and(|p| p.is_open()),
            url: QString::from(cx.url.as_str()),
            testing: std::env::var_os("LLM_PANEL_QT_STEPS").is_some(),
            blocked: QString::default(),
            blocked_local: false,
        }
    }
}

impl cxx_qt::Initialize for qobject::AppHost {
    fn initialize(self: Pin<&mut Self>) {
        *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.qt_thread());
    }
}

macro_rules! put {
    ($b:ident, $field:ident, $changed:ident, $v:expr) => {{
        let v = $v;
        if $b.$field != v {
            $b.as_mut().rust_mut().$field = v;
            $b.as_mut().$changed();
        }
    }};
}

impl qobject::AppHost {
    fn poll(mut self: Pin<&mut Self>) {
        let Some(cx) = CTX.get() else { return };
        let Ok((m, _)) = artifact_apps::load(&cx.places, &cx.id) else { return };
        put!(self, name, name_changed, QString::from(m.name.as_str()));
        put!(self, kind_word, kind_word_changed, QString::from(kind_word(&m.kind)));
        put!(self, kind, kind_changed, QString::from(m.kind.as_str()));
        // the page on show is the version the window started with
        put!(self, new_version, new_version_changed, if m.hash == cx.first.hash { 0 } else { m.version.max(1) as i32 });
        put!(self, on_desktop, on_desktop_changed, m.desktop);
        put!(self, saved_size, saved_size_changed, QString::from(size_words(artifact_apps::data_size(&cx.places, &cx.id)).as_str()));
        self.apply_internet(m.internet);
    }

    /// The switch is `on` now: the window follows it as far as it can.
    fn apply_internet(mut self: Pin<&mut Self>, on: bool) {
        let cx = ctx();
        put!(self, internet, internet_changed, on);
        let Some(proxy) = cx.proxy.as_ref() else { return };
        // (`sync` may have opened or closed the proxy already: the window still has to follow)
        if proxy.is_open() == on && self.online == on {
            return;
        }
        // off: no new tunnels and the open ones cut, at once; on again: the proxy the window
        // started with opens
        proxy.set_open(on);
        #[cfg(feature = "webengine")]
        crate::artifacts::set_online(on);
        put!(self, online, online_changed, on);
        self.as_mut().rust_mut().blocked = QString::default();
        self.as_mut().blocked_changed();
        self.as_mut().reload_asked();
    }

    fn set_internet(mut self: Pin<&mut Self>, on: bool) {
        let cx = ctx();
        match artifact_apps::set_internet(&cx.places, &cx.id, on) {
            Ok(m) => self.as_mut().apply_internet(m.internet),
            Err(e) => eprintln!("locallm-app --app {}: the switch wasn't saved: {e}", cx.id),
        }
    }

    fn theme_settings(&self) -> QString {
        QString::from(crate::theme::settings().to_string().as_str())
    }

    fn show_theme(&self, key: &QString) -> QString {
        crate::theme::show_everywhere(&key.to_string());
        QString::from(crate::pages::theme_message(crate::theme::now()).as_str())
    }

    fn remove_app(&self) {
        *ctx().exit.lock().unwrap_or_else(|e| e.into_inner()) = Exit::Remove;
    }

    fn restart(&self) {
        *ctx().exit.lock().unwrap_or_else(|e| e.into_inner()) = Exit::Restart;
    }

    fn show_folder(&self) {
        let cx = ctx();
        let dir = cx.places.dir(&cx.id);
        if self.testing {
            println!("folder: would show {}", dir.display());
            return;
        }
        crate::start::ffi::open_local(&dir.to_string_lossy());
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

    fn dismiss_problem(mut self: Pin<&mut Self>) {
        put!(self, blocked, blocked_changed, QString::default());
        put!(self, blocked_local, blocked_local_changed, false);
    }

    fn url_allowed(&self, url: &QString) -> bool {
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

    fn page_blocked(self: Pin<&mut Self>, uri: &QString) {
        let uri = uri.to_string();
        // the host of an address, the address itself when it has none
        let host = uri.split_once("://").map(|(_, r)| r.split(['/', '?', '#']).next().unwrap_or(r).to_string()).unwrap_or(uri);
        let local = !host.is_empty() && !llm_panel_engine::app_net::web_request_allowed(&format!("https://{host}/"));
        let online = self.online;
        self.show_blocked(&host, local && online);
    }

    fn show_blocked(mut self: Pin<&mut Self>, host: &str, local: bool) {
        if self.testing {
            println!("blocked: {host} local={local}");
        }
        put!(self, blocked, blocked_changed, QString::from(host));
        put!(self, blocked_local, blocked_local_changed, local);
    }

    fn log(&self, line: &QString) {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }

    fn listen(self: Pin<&mut Self>) {
        if !self.testing {
            return;
        }
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if qt.queue(move |h| h.step(QString::from(line.as_str()))).is_err() {
                    break;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_for_kinds_sizes_and_hosts() {
        assert_eq!([kind_word("react"), kind_word("html"), kind_word("svg"), kind_word("mermaid"), kind_word("markdown")], ["app", "page", "image", "diagram", "document"]);
        assert_eq!(size_words(0), "nothing yet");
        assert_eq!(size_words(14 * 1024 - 5), "14 KB");
        assert_eq!(size_words(3 * 1024 * 1024 + 1), "3.0 MB");
        assert_eq!(host_of("example.com:443"), "example.com");
        assert_eq!(host_of("[::1]:443"), "[::1]");
        assert_eq!(host_of("weird"), "weird");
    }
}
