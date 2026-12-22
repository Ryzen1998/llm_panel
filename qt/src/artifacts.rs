//! Artifacts inside the window (feature `webengine`), contained as the egui app's viewer kept them
//! (CLAUDE.md, "Qt app"): the pages are made by `pages.rs` with the libraries in `assets.rs` (the
//! viewer's page code, moved here when the viewer was removed) and served from memory on two schemes
//! of LLM Panel's own: the page around the
//! artifact on `llmpanel://localhost`, the artifact in a sandboxed frame on `lpart://localhost`,
//! each with the viewer's CSP. The web engine may load nothing else (`allowed`, checked for every
//! request by `cpp/artifacts.cpp`), its proxy is a dead local port, and there's no channel from a
//! page to the app.
//!
//! Without the feature only its tests are built (`cargo test`), so the rules are checked even
//! where Qt WebEngine isn't installed.
#![cfg_attr(not(feature = "webengine"), allow(dead_code))]
use crate::assets;
use crate::pages::{self, Kind, Version};
use crate::theme;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const CHROME: &str = "llmpanel://localhost";
/// Custom schemes, named outright in the rules too ('self' may not cover them everywhere).
const CHROME_SRC: &str = "llmpanel:";
const FRAME_SRC: &str = "lpart:";
const FRAME_HTML: &str = include_str!("artifact-frame.html");

#[cxx::bridge(namespace = "lp")]
mod ffi {
    /// An answer to a request on one of the two schemes.
    struct Reply {
        status: u16,
        mime: String,
        csp: String,
        body: Vec<u8>,
    }

    extern "Rust" {
        /// The answer for an `llmpanel://` or `lpart://` address.
        /// `from`: the address of the page that asks ("" when the window itself does).
        fn serve(url: &str, from: &str) -> Reply;
        /// What an artifact saved, from the page around it (`POST /keep/HOST/TURN`): "some" or "none"
        /// is saved now, or "" if it isn't taken.
        fn keep_items(path: &str, data: &[u8]) -> String;
        /// An installed app has what it started with.
        fn app_started();
        /// Whether the artifact view may load this address at all.
        fn allowed(url: &str) -> bool;
        /// The interceptor's question: `allowed`, and in an installed app whose internet is on,
        /// https and wss to the public internet too, for what a page loads (never a frame or a
        /// page of its own: `frame` is a navigation).
        fn allowed_request(url: &str, frame: bool) -> bool;
        /// Keeps a file a page made until the user has said where to (or that they don't want it).
        /// False while another one waits.
        fn keep_file(data: &[u8]) -> bool;
        fn drop_file();
        /// Writes it at `path` (a dialog's `file:` address): "" or what went wrong.
        fn save_file(path: &str) -> String;
        /// The name to offer for a file a page calls `name`.
        fn file_name(name: &str) -> String;
        /// The path of a dialog's `file:` address.
        fn plain_path(path: &str) -> String;
        /// `path` as a person writes it.
        fn short_path(path: &str) -> String;
        /// The file dialog's patterns for the types a page's `<input accept>` names.
        fn patterns(types: &str) -> String;
        /// Ends a page's process: only one of this program's own.
        fn end_page(pid: i64) -> bool;
    }
}

struct Store {
    known: HashMap<String, Version>,
    pages: HashMap<String, Vec<u8>>,
}

fn store() -> MutexGuard<'static, Store> {
    static S: LazyLock<Mutex<Store>> = LazyLock::new(|| Mutex::new(Store { known: HashMap::new(), pages: HashMap::new() }));
    S.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whose saved data a page gets (localStorage goes by the host): a chat's artifact, all its versions
/// the same, and another artifact's never.
pub struct Owner<'a> {
    pub chat: &'a str,
    pub artifact: &'a str,
    /// A temporary chat: nothing of it goes to disk.
    pub temporary: bool,
}

/// Registers an artifact; the address of the page that shows it. An installed app has a profile of
/// its own and gives no owner.
pub fn register(kind: &str, title: &str, source: &str, owner: Option<Owner>) -> String {
    let v = Version { title: title.to_string(), kind: Kind::parse(kind), source: source.to_string() };
    let hash = v.hash();
    store().known.insert(hash.clone(), v);
    let host = owner.map_or("localhost".to_string(), |o| crate::saved::open(o.chat, o.artifact, title, !o.temporary));
    format!("{CHROME}/show/{host}/{hash}")
}

/// The path of an address on one of the artifacts' own hosts.
fn frame_path(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("lpart://")?;
    let (host, path) = rest.find(['/', '?', '#']).map_or((rest, ""), |i| rest.split_at(i));
    (!host.is_empty() && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())).then_some(path)
}

/// Whether a page or a frame may go there: the page around an artifact, an artifact's page, or
/// what a page makes itself. An artifact is one page: "about.html" beside it isn't there.
pub fn page_allowed(url: &str) -> bool {
    if let Some(path) = frame_path(url) {
        let path = path.split(['?', '#']).next().unwrap_or("");
        return path == "/keep" || path.strip_prefix("/a/").and_then(|p| p.split_once('/')).is_some_and(|(hash, file)| matches!(file, "" | "index.html") && store().known.contains_key(hash));
    }
    url.starts_with(&format!("{CHROME}/show/")) || ["about:", "data:", "blob:"].iter().any(|s| url.starts_with(s))
}

// ---- what a page saves (`saved.rs`)

fn keep_items(path: &str, data: &[u8]) -> String {
    match crate::saved::take(path, data) {
        Some(true) => "some".into(),
        Some(false) => "none".into(),
        None => String::new(),
    }
}

/// What an installed app starts with, until it has it: the data saved in the chat's pane.
static APP_START: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

/// `file`: see `apps::START_DATA`.
pub fn app_starts_with(file: std::path::PathBuf) {
    if file.is_file() {
        *APP_START.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    }
}

fn app_start() -> Option<String> {
    let file = APP_START.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    data.is_array().then(|| data.to_string())
}

fn app_started() {
    if let Some(file) = APP_START.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = std::fs::remove_file(file);
    }
}

/// The page that keeps an artifact's saved data, if its host has one.
fn keep_page(host: &str) -> Option<String> {
    let (saved, first) = if host == "localhost" { (app_start()?, true) } else { (crate::saved::page(host)?.0, false) };
    // (nothing in it ends the script)
    Some(include_str!("artifact-keep.html").replace("__FIRST__", if first { "true" } else { "false" }).replace("__SAVED__", &saved.replace('<', "\\u003c")))
}

/// Whether `from` may have a page of `host`'s: the page around it, or itself. An artifact can't open
/// another's page, which would run with the other's saved data.
fn may_open(host: &str, from: &str) -> bool {
    let from = from.strip_suffix('/').unwrap_or(from);
    from.is_empty() || from == CHROME || from.starts_with("llmpanel://localhost/") || from.strip_prefix("lpart://").and_then(|r| r.split(['/', '?', '#']).next()) == Some(host)
}

// ---- what a page asks for (`qml/PageAsks.qml`)

static FILE: Mutex<Option<Vec<u8>>> = Mutex::new(None);

fn keep_file(data: &[u8]) -> bool {
    let mut f = FILE.lock().unwrap_or_else(|e| e.into_inner());
    if f.is_some() {
        return false;
    }
    *f = Some(data.to_vec());
    true
}

fn drop_file() {
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn save_file(path: &str) -> String {
    let Some(data) = FILE.lock().unwrap_or_else(|e| e.into_inner()).take() else { return "The file is gone.".into() };
    let Some(to) = crate::messages::local_path(path) else { return "Files can be saved on this computer only.".into() };
    match std::fs::write(&to, data) {
        Ok(()) => String::new(),
        Err(e) => format!("Couldn't save {}: {e}", short_path(path)),
    }
}

fn plain_path(path: &str) -> String {
    crate::messages::local_path(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn short_path(path: &str) -> String {
    let p = crate::messages::local_path(path).unwrap_or_else(|| path.into());
    llm_panel_engine::store::tilde(&p.to_string_lossy())
}

/// The last part of the name only, with nothing in it that a folder, a hidden file or a shell takes
/// for its own.
fn file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = last.chars().filter(|c| !c.is_control() && !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).map(|c| if ":*?\"<>|".contains(c) { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches('.').trim();
    if s.is_empty() {
        return "file".into();
    }
    // a long one keeps its ending
    let (stem, ext) = s.rsplit_once('.').filter(|(_, e)| e.len() <= 12).map_or((s, ""), |(a, b)| (a, b));
    let stem: String = stem.chars().take(100).collect();
    if ext.is_empty() { stem } else { format!("{stem}.{ext}") }
}

fn patterns(types: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for t in types.split(',').map(|t| t.trim().to_ascii_lowercase()).filter(|t| !t.is_empty()) {
        let known: &[&str] = match t.as_str() {
            "image/*" => &["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif"],
            "audio/*" => &["mp3", "wav", "ogg", "flac", "m4a", "opus"],
            "video/*" => &["mp4", "webm", "mkv", "mov"],
            "text/*" => &["txt", "md", "csv", "html", "css", "js", "json", "xml"],
            "text/plain" => &["txt"],
            "text/csv" => &["csv"],
            "text/html" => &["html", "htm"],
            "text/markdown" => &["md"],
            "application/json" | "text/json" => &["json"],
            "application/pdf" => &["pdf"],
            "image/png" => &["png"],
            "image/jpeg" => &["jpg", "jpeg"],
            "image/svg+xml" => &["svg"],
            t if t.starts_with('.') && t.len() > 1 && t[1..].bytes().all(|b| b.is_ascii_alphanumeric()) => {
                out.push(format!("*{t}"));
                continue;
            }
            // one kind nobody here knows: nothing is hidden from the user for it
            _ => return String::new(),
        };
        out.extend(known.iter().map(|e| format!("*.{e}")));
    }
    out.sort();
    out.dedup();
    out.join(" ")
}

fn end_page(pid: i64) -> bool {
    use llm_panel_engine::platform::{Sig, proc};
    let (Ok(pid), me) = (i32::try_from(pid), std::process::id() as i32) else { return false };
    if pid <= 1 || pid == me || !proc::descends_from(pid, me) {
        return false;
    }
    proc::signal(pid, Sig::Kill);
    true
}

/// The pages are made again in the theme on show the next time they're asked for. The one in the
/// pane is told by the window (`Backend.pageTheme`), so it keeps its place.
pub fn show_theme() {
    store().pages.clear();
}

/// Only the page around the artifact, artifact pages and what they make themselves (`about:`,
/// `data:`, `blob:` frames) may load.
pub fn allowed(url: &str) -> bool {
    let under = |origin: &str| url == origin || url.starts_with(&format!("{origin}/"));
    under(CHROME) || frame_path(url).is_some() || url.starts_with("about:") || url.starts_with("data:") || url.starts_with("blob:")
}

/// What the web engine of this process may reach: the chat's pane and an installed app with its
/// internet off have no network at all; an app with it on reaches the public internet through
/// `app_net`'s proxy (CLAUDE.md, "Artifact apps").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    /// The chat's artifact pane.
    Pane,
    /// An installed app, internet off.
    AppOffline,
    /// An installed app, internet on: its proxy's port.
    AppOnline(u16),
}

/// Whether this process is an installed app whose internet is on now (its proxy open). Only an
/// app started with it on can have it: the proxy is fixed when the web engine starts.
static ONLINE: AtomicBool = AtomicBool::new(false);

pub fn set_online(on: bool) {
    ONLINE.store(on, Ordering::SeqCst);
}

pub fn online() -> bool {
    ONLINE.load(Ordering::SeqCst)
}

fn allowed_request(url: &str, frame: bool) -> bool {
    request_allowed(url, frame, online())
}

fn request_allowed(url: &str, frame: bool, online: bool) -> bool {
    allowed(url) || (!frame && online && llm_panel_engine::app_net::web_request_allowed(url))
}

/// The page around the artifact may load from itself and show frames from the artifact origin only.
fn chrome_csp() -> String {
    format!(
        "default-src 'self' {CHROME_SRC}; script-src 'self' {CHROME_SRC} 'unsafe-inline'; style-src 'self' {CHROME_SRC} 'unsafe-inline'; \
         img-src 'self' {CHROME_SRC} data:; font-src 'self' {CHROME_SRC}; connect-src 'self' {CHROME_SRC}; frame-src {FRAME_SRC}; \
         form-action 'none'; base-uri 'none'; object-src 'none'"
    )
}

/// The artifact's rules: [`artifact_csp`], or in an app whose internet is on, those with https
/// and wss added (`app_net::internet_csp`). Read when each page is served, so a reload after the
/// internet goes off gets the closed rules.
fn frame_csp() -> String {
    csp_for(online())
}

fn csp_for(online: bool) -> String {
    if online { llm_panel_engine::app_net::internet_csp(FRAME_SRC) } else { artifact_csp() }
}

/// An artifact may run its own scripts and load from its origin, `data:` and `blob:`, nothing else.
fn artifact_csp() -> String {
    format!(
        "default-src 'self' {FRAME_SRC} data: blob: 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'; connect-src 'self' {FRAME_SRC} data: blob:; \
         form-action 'none'; base-uri 'self'; object-src 'none'"
    )
}

fn reply(mime: &str, body: Vec<u8>, csp: Option<String>) -> ffi::Reply {
    ffi::Reply { status: 200, mime: mime.to_string(), csp: csp.unwrap_or_default(), body }
}

fn not_found() -> ffi::Reply {
    ffi::Reply { status: 404, mime: "text/plain; charset=utf-8".into(), csp: String::new(), body: b"Not found".to_vec() }
}

fn serve(url: &str, from: &str) -> ffi::Reply {
    let url = url.split(['?', '#']).next().unwrap_or("");
    let (origin, path) = match url.find("://").and_then(|i| url[i + 3..].find('/').map(|j| i + 3 + j)) {
        Some(k) => (&url[..k], &url[k..]),
        None => (url, "/"),
    };
    if origin == CHROME {
        serve_chrome(path)
    } else if frame_path(origin).is_some() {
        serve_frame(&origin["lpart://".len()..], path, from)
    } else {
        not_found()
    }
}

fn serve_chrome(path: &str) -> ffi::Reply {
    if let Some((host, hash)) = path.strip_prefix("/show/").and_then(|p| p.split_once('/')).filter(|(h, _)| frame_path(&format!("lpart://{h}")).is_some()) {
        let Some(kind) = store().known.get(hash).map(|v| v.kind) else { return not_found() };
        // white behind web pages and React, which may leave their background to the browser (as in
        // the viewer), the window's own colour behind the others
        let frame_bg = if matches!(kind, Kind::Html | Kind::React) { "#ffffff" } else { "var(--bg)" };
        // (an app's own storage is the web engine's: only its first start has something to fill in)
        let turn = if host == "localhost" { app_start().map(|_| 0) } else { crate::saved::turn(host) };
        let html = FRAME_HTML
            .replace("__SRC__", &format!("lpart://{host}/a/{hash}/"))
            .replace("__HOST__", host)
            .replace("__TURN__", &turn.map_or("null".to_string(), |t| t.to_string())).replace("__FRAME_BG__", frame_bg).replace("__BG__", theme::now().css("bg1"));
        return reply("text/html; charset=utf-8", html.into_bytes(), Some(chrome_csp()));
    }
    if let Some(f) = path.strip_prefix("/fonts/").and_then(assets::font) {
        return reply(f.mime, f.bytes.to_vec(), None);
    }
    not_found()
}

/// The artifact origin: each page and its source by hash, the libraries and the fonts.
fn serve_frame(host: &str, path: &str, from: &str) -> ffi::Reply {
    if (path == "/keep" || (path.starts_with("/a/") && !path.contains("/lib/"))) && !may_open(host, from) {
        return not_found();
    }
    if path == "/keep" {
        return keep_page(host).map_or_else(not_found, |p| reply("text/html; charset=utf-8", p.into_bytes(), Some(artifact_csp())));
    }
    if let Some(rest) = path.strip_prefix("/a/") {
        let (hash, file) = rest.split_once('/').unwrap_or((rest, ""));
        if !file.contains("lib/") {
            let mut s = store();
            let Some(v) = s.known.get(hash).cloned() else { return not_found() };
            if file.is_empty() || file == "index.html" {
                let page = s.pages.entry(hash.to_string()).or_insert_with(|| pages::page(&v).into_bytes()).clone();
                return reply("text/html; charset=utf-8", page, Some(frame_csp()));
            }
            if file == v.kind.source_file() {
                return reply(v.kind.source_mime(), v.file_source().into_bytes(), Some(frame_csp()));
            }
            return not_found();
        }
    }
    if let Some(i) = path.find("/lib/") {
        return match assets::lib(&path[i + 5..]) {
            Some(a) => reply(a.mime, a.bytes.to_vec(), None),
            None => not_found(),
        };
    }
    if let Some(f) = path.strip_prefix("/fonts/").and_then(assets::font) {
        return reply(f.mime, f.bytes.to_vec(), None);
    }
    not_found()
}

static PROXY_HITS: AtomicUsize = AtomicUsize::new(0);

/// How many connections reached the dead proxy (the network canary test reads it).
pub fn proxy_hits() -> usize {
    PROXY_HITS.load(Ordering::Relaxed)
}

type Report = Box<dyn Fn(&str) + Send + Sync>;

/// Who hears of what reached the dead proxy (an app's window: "the app tried to reach …").
static DEAD_REPORT: Mutex<Option<Report>> = Mutex::new(None);

/// `f` hears the first line of every connection the dead proxy gets (`CONNECT host:port`).
pub fn on_dead_proxy(f: impl Fn(&str) + Send + Sync + 'static) {
    *DEAD_REPORT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
}

/// Before Qt starts: the web engine's network goes to a local port that drops every connection
/// (loopback included), or in an app whose internet is on to that app's filtering proxy; WebRTC
/// may not send UDP itself (only through the proxy; the views leave Qt's own WebRTC setting off so
/// this one counts), and remote debugging and switching off Chromium's sandbox stay off whatever
/// the environment says (artifacts are pages the model wrote). These flags replace any the
/// environment had; the app passes Qt no command line.
pub fn before_qt(net: Net) {
    let testing = std::env::var_os("LLM_PANEL_QT_STEPS").is_some();
    let port = match net {
        Net::AppOnline(port) => port,
        Net::Pane | Net::AppOffline => dead_proxy(testing, net == Net::AppOffline),
    };
    set_online(matches!(net, Net::AppOnline(_)));
    let mut flags = format!(
        "--proxy-server=127.0.0.1:{port} --proxy-bypass-list=<-loopback> \
         --force-webrtc-ip-handling-policy=disable_non_proxied_udp --no-pings --disable-background-networking"
    );
    // pages drawn without the GPU and its device left alone (tests on a private display, or a GPU
    // driver that misbehaves)
    if std::env::var_os("LLM_PANEL_QT_NO_GPU").is_some_and(|v| v == "1") {
        flags.push_str(" --disable-gpu --render-node-override=/dev/null");
    }
    // SAFETY: called first thing in main, before any other thread starts
    unsafe {
        std::env::set_var("QTWEBENGINE_CHROMIUM_FLAGS", flags);
        std::env::remove_var("QTWEBENGINE_REMOTE_DEBUGGING");
        std::env::remove_var("QTWEBENGINE_DISABLE_SANDBOX");
    }
}

/// A local proxy that drops every connection: anything that tries the network gets nowhere. Under
/// test it first prints what each connection asked for; in an app (`report`), whoever
/// [`on_dead_proxy`] named hears it.
fn dead_proxy(testing: bool, report: bool) -> u16 {
    match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(l) => {
            let port = l.local_addr().map(|a| a.port()).unwrap_or(1);
            std::thread::spawn(move || {
                for s in l.incoming() {
                    PROXY_HITS.fetch_add(1, Ordering::Relaxed);
                    if !(testing || report) {
                        continue;
                    }
                    let Ok(mut s) = s else { continue };
                    std::thread::spawn(move || {
                        use std::io::Read;
                        let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(300)));
                        let mut buf = [0u8; 256];
                        let n = s.read(&mut buf).unwrap_or(0);
                        let first = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string();
                        if testing {
                            println!("proxy: {}", if first.is_empty() { "(a connection that asked nothing)" } else { &first });
                        }
                        if report && !first.is_empty() && let Some(f) = DEAD_REPORT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                            f(&first);
                        }
                    });
                }
            });
            port
        }
        // port 1 refuses connections just the same
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_two_origins_and_what_pages_make_may_load() {
        for ok in ["llmpanel://localhost/show/ab", "lpart://localhost/a/x/", "lpart://localhost", "about:blank", "data:text/html,x", "blob:lpart://localhost/1"] {
            assert!(allowed(ok), "{ok}");
        }
        for no in [
            "https://example.com/",
            "http://127.0.0.1:8080/v1/models",
            "lpart://localhost.evil.com/",
            "lpart://user@localhost/",
            "lpart:///a/",
            "llmpanel://localhostx/",
            "file:///etc/passwd",
            "ws://127.0.0.1:8080/",
            "qrc:/qt/qml/LlmPanel/qml/Main.qml",
        ] {
            assert!(!allowed(no), "{no}");
        }
    }

    #[test]
    fn pages_come_from_memory_with_the_viewers_rules() {
        let url = register("markdown", "Doc", "# Hello\n\nworld", None);
        let hash = url.rsplit('/').next().unwrap().to_string();
        let chrome = serve(&url, "");
        assert_eq!(chrome.status, 200);
        let html = String::from_utf8(chrome.body).unwrap();
        assert!(html.contains(&format!("const SRC = \"lpart://localhost/a/{hash}/\", HOST = \"localhost\", TURN = null;")), "{html}");
        assert!(html.contains("sandbox=\"allow-scripts allow-same-origin allow-forms allow-modals allow-pointer-lock\""));
        assert!(chrome.csp.contains("frame-src lpart:") && chrome.csp.contains("form-action 'none'"), "{}", chrome.csp);
        assert!(html.contains(&format!("background: var(--bg); }}")) && !html.contains("__"), "a document's frame has the window's colour: {html}");
        let react = String::from_utf8(serve(&register("react", "App", "export default () => null", None), "").body).unwrap();
        assert!(react.contains("background: #ffffff; }"), "a React page's frame is white, as in the viewer: {react}");

        let page = serve(&format!("lpart://localhost/a/{hash}/?r=1"), "");
        assert_eq!(page.status, 200);
        assert!(String::from_utf8_lossy(&page.body).contains("Hello"));
        assert!(page.csp.starts_with("default-src 'self' lpart: data: blob:"), "{}", page.csp);
        assert!(page.csp.contains("connect-src 'self' lpart: data: blob:;"), "{}", page.csp);

        assert_eq!(serve(&format!("lpart://localhost/a/{hash}/lib/react.js"), "").status, 200);
        assert_eq!(serve("lpart://localhost/a/nope/", "").status, 404);
        assert_eq!(serve("llmpanel://localhost/show/localhost/nope", "").status, 404);
        assert_eq!(serve("https://example.com/", "").status, 404);
    }

    #[test]
    fn an_artifacts_data_is_its_own_and_its_versions_share_it() {
        // (temporary: nothing goes to disk)
        fn own(artifact: &str) -> Option<Owner<'_>> {
            let (chat, artifact) = artifact.split_once('/').unwrap();
            Some(Owner { chat, artifact, temporary: true })
        }
        let host = |source: &str, owner: Option<Owner>| register("html", "T", source, owner).split('/').nth(4).unwrap().to_string();
        assert_eq!(host("v1", own("chat1/todo")), host("v2", own("chat1/todo")), "the versions of one");
        assert_ne!(host("v1", own("chat1/todo")), host("v1", own("chat1/list")), "another in the chat");
        assert_ne!(host("v1", own("chat1/todo")), host("v1", own("chat2/todo")), "the same words in another chat");
        assert_eq!(host("v1", None), "localhost", "an installed app's saved data stays where it was");
        let url = register("html", "T", "<p>x</p>", own("chat1/todo"));
        let (h, hash) = url.rsplit_once('/').map(|(a, b)| (a.rsplit('/').next().unwrap().to_string(), b.to_string())).unwrap();
        assert!(String::from_utf8_lossy(&serve(&url, "").body).contains(&format!("const SRC = \"lpart://{h}/a/{hash}/\", HOST = \"{h}\", TURN = 1;")));
        assert_eq!(serve(&format!("lpart://{h}/lib/react.js"), "").status, 200);

        // saved, and there for its own page only
        let keep = format!("lpart://{h}/keep");
        assert_eq!(keep_items(&format!("/keep/{h}/1"), br#"{"items": [["note", "</script><b>"]]}"#), "some");
        assert_eq!(keep_items(&format!("/keep/{h}/2"), br#"{"items": [["note", "x"]]}"#), "", "another turn's");
        assert_eq!(keep_items("/keep/a1/1", br#"{"items": [["note", "x"]]}"#), "", "a host nobody opened");
        let page = serve(&keep, "llmpanel://localhost");
        assert!(page.csp == artifact_csp(), "no way out beside the artifact's own rules: {}", page.csp);
        let page = String::from_utf8(page.body).unwrap();
        assert!(page.contains(r#"[["note","\u003c/script>\u003cb>"]], first = false;"#), "{page}");
        let other = host("v1", own("chat1/list"));
        for (from, status) in [(format!("lpart://{h}"), 200), (format!("lpart://{h}/"), 200), (format!("lpart://{other}"), 404), ("lpart://localhost".into(), 404), ("null".into(), 404), ("https://example.com".into(), 404)] {
            assert_eq!(serve(&keep, &from).status, status, "{from}");
            assert_eq!(serve(&format!("lpart://{h}/a/{hash}/"), &from).status, status, "{from}");
        }
        assert!(!String::from_utf8_lossy(&serve(&format!("lpart://{other}/keep"), "").body).contains("note"));
        assert_eq!(serve("lpart://localhost/keep", "").status, 404, "an app has no such page but at its first start");
    }

    #[test]
    fn a_page_can_go_nowhere_but_to_itself() {
        let hash = register("html", "T", "<p>x</p>", None).rsplit('/').next().unwrap().to_string();
        for ok in [format!("lpart://localhost/a/{hash}/"), format!("lpart://a1/a/{hash}/?q=1#x"), format!("llmpanel://localhost/show/localhost/{hash}"), "about:blank".into(), "blob:lpart://a1/x".into()] {
            assert!(page_allowed(&ok), "{ok}");
        }
        for no in [format!("lpart://localhost/a/{hash}/about.html"), "lpart://localhost/".into(), "lpart://localhost/a/nope/".into(), "lpart://localhost/lib/d3.js".into(), "llmpanel://localhost/save?1".into(), "https://example.com/".into(), "file:///etc/passwd".into()] {
            assert!(!page_allowed(&no), "{no}");
        }
    }

    #[test]
    fn a_file_a_page_made_is_written_only_where_the_user_says() {
        for (asked, offered) in [
            ("report.csv", "report.csv"),
            ("../../.bashrc", "bashrc"),
            ("/etc/passwd", "passwd"),
            ("C:\\x\\run.bat", "run.bat"),
            (".hidden", "hidden"),
            ("a\nb\u{202e}gpj.sh", "abgpj.sh"),
            ("", "file"),
            ("..", "file"),
            ("My notes: 2026.md", "My notes 2026.md"),
        ] {
            assert_eq!(file_name(asked), offered, "{asked:?}");
        }
        assert!(file_name(&format!("{}.csv", "x".repeat(500))).ends_with("x.csv"));
        let to = std::env::temp_dir().join(format!("lp-page-file-{}", std::process::id()));
        let url = format!("file://{}", to.display());
        drop_file();
        assert!(keep_file(b"one"));
        assert!(!keep_file(b"two"), "the one the user is asked about isn't swapped");
        assert_eq!(save_file(&url), "");
        assert_eq!(std::fs::read(&to).unwrap(), b"one");
        assert_ne!(save_file(&url), "", "once");
        assert!(keep_file(b"three"));
        drop_file();
        assert_ne!(save_file(&url), "");
        let _ = std::fs::remove_file(&to);
        assert_eq!(patterns("image/png,.csv"), "*.csv *.png");
        assert_eq!(patterns("image/png,application/x-odd"), "");
    }

    #[test]
    fn only_a_process_of_our_own_is_ended() {
        assert!(!end_page(1) && !end_page(0) && !end_page(-1) && !end_page(i64::from(std::process::id())));
        #[cfg(unix)]
        {
            let mut c = std::process::Command::new("sleep").arg("60").spawn().unwrap();
            assert!(end_page(i64::from(c.id())));
            assert!(!c.wait().unwrap().success());
        }
    }

    #[test]
    fn sources_libraries_and_fonts_are_served_by_path() {
        // what the viewer's own server test checked of this page code, through this server
        let url = register("svg", "Dot", "<svg xmlns='http://www.w3.org/2000/svg'/>", None);
        let hash = url.rsplit('/').next().unwrap().to_string();
        assert!(String::from_utf8_lossy(&serve(&format!("lpart://localhost/a/{hash}/"), "").body).contains("source.svg"));
        let src = serve(&format!("lpart://localhost/a/{hash}/source.svg"), "");
        assert_eq!((src.status, src.mime.as_str()), (200, "image/svg+xml; charset=utf-8"));
        assert!(src.csp.starts_with("default-src 'self' lpart:"), "{}", src.csp);
        assert_eq!(serve(&format!("lpart://localhost/a/{hash}/source.html"), "").status, 404, "only its own kind's source");
        assert_eq!(serve(&format!("lpart://localhost/a/{hash}/lib/d3.js"), "").status, 200);
        assert_eq!(serve("lpart://localhost/lib/esm/three.js", "").status, 200);
        assert_eq!(serve("lpart://localhost/fonts/Inter-Regular.ttf", "").status, 200);
        assert_eq!(serve("lpart://localhost/lib/nope.js", "").status, 404);
        assert_eq!(serve("lpart://localhost/etc/passwd", "").status, 404);
    }

    #[test]
    fn an_online_app_may_load_from_the_public_internet_but_never_a_frame_or_a_local_address() {
        for ok in ["https://cdn.example.com/lib.js", "wss://chat.example.com/socket", "https://93.184.215.14/x.png"] {
            assert!(request_allowed(ok, false, true), "{ok}");
            assert!(!request_allowed(ok, false, false), "offline: {ok}");
            assert!(!request_allowed(ok, true, true), "a navigation: {ok}");
        }
        for no in [
            "http://example.com/",
            "ws://example.com/",
            "https://127.0.0.1/",
            "https://localhost:8080/",
            "https://printer.local/",
            "https://192.168.1.1/",
            "https://[::1]/",
            "file:///etc/passwd",
        ] {
            assert!(!request_allowed(no, false, true), "{no}");
        }
        // what the pane allows stays allowed in every mode
        assert!(request_allowed("lpart://localhost/a/x/", true, false));
        assert!(csp_for(true).contains("connect-src 'self' lpart: data: blob: https: wss:"), "{}", csp_for(true));
        assert!(!csp_for(false).contains("https:"), "{}", csp_for(false));
        assert!(csp_for(true).contains("form-action 'none'") && csp_for(true).contains("frame-src 'self' lpart: data: blob:;"));
    }
}
