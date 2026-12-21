//! Artifacts inside the window (feature `webengine`), contained as in the viewer (CLAUDE.md,
//! "Artifacts (Chat)"): the pages are made by the viewer's own code (`viewer/src/pages.rs`,
//! `assets.rs`) and served from memory on two schemes of LLM Panel's own: the page around the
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
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::sync::atomic::{AtomicUsize, Ordering};

const CHROME: &str = "llmpanel://localhost";
const FRAME: &str = "lpart://localhost";
/// Custom schemes, named outright in the rules too ('self' may not cover them everywhere).
const CHROME_SRC: &str = "llmpanel:";
const FRAME_SRC: &str = "lpart:";
const FRAME_HTML: &str = include_str!("artifact-frame.html");
/// The page colour behind an artifact while it loads (Theme.qml's bg).
const BG: &str = "#18181b";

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
        fn serve(url: &str) -> Reply;
        /// Whether the artifact view may load this address at all.
        fn allowed(url: &str) -> bool;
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

/// Registers an artifact; the address of the page that shows it.
pub fn register(kind: &str, title: &str, source: &str) -> String {
    let v = Version { title: title.to_string(), kind: Kind::parse(kind), source: source.to_string(), done: true };
    let hash = v.hash();
    store().known.insert(hash.clone(), v);
    format!("{CHROME}/show/{hash}")
}

/// Only the page around the artifact, artifact pages and what they make themselves (`about:`,
/// `data:`, `blob:` frames) may load.
pub fn allowed(url: &str) -> bool {
    let under = |origin: &str| url == origin || url.starts_with(&format!("{origin}/"));
    under(CHROME) || under(FRAME) || url.starts_with("about:") || url.starts_with("data:") || url.starts_with("blob:")
}

/// The page around the artifact may load from itself and show frames from the artifact origin only.
fn chrome_csp() -> String {
    format!(
        "default-src 'self' {CHROME_SRC}; script-src 'self' {CHROME_SRC} 'unsafe-inline'; style-src 'self' {CHROME_SRC} 'unsafe-inline'; \
         img-src 'self' {CHROME_SRC} data:; font-src 'self' {CHROME_SRC}; connect-src 'self' {CHROME_SRC}; frame-src {FRAME_SRC}; \
         form-action 'none'; base-uri 'none'; object-src 'none'"
    )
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

fn serve(url: &str) -> ffi::Reply {
    let url = url.split(['?', '#']).next().unwrap_or("");
    let (origin, path) = match url.find("://").and_then(|i| url[i + 3..].find('/').map(|j| i + 3 + j)) {
        Some(k) => (&url[..k], &url[k..]),
        None => (url, "/"),
    };
    match origin {
        CHROME => serve_chrome(path),
        FRAME => serve_frame(path),
        _ => not_found(),
    }
}

fn serve_chrome(path: &str) -> ffi::Reply {
    if let Some(hash) = path.strip_prefix("/show/") {
        if !store().known.contains_key(hash) {
            return not_found();
        }
        let html = FRAME_HTML.replace("__SRC__", &format!("{FRAME}/a/{hash}/")).replace("__BG__", BG);
        return reply("text/html; charset=utf-8", html.into_bytes(), Some(chrome_csp()));
    }
    if let Some(f) = path.strip_prefix("/fonts/").and_then(assets::font) {
        return reply(f.mime, f.bytes.to_vec(), None);
    }
    not_found()
}

/// The viewer's `serve_frame`.
fn serve_frame(path: &str) -> ffi::Reply {
    if let Some(rest) = path.strip_prefix("/a/") {
        let (hash, file) = rest.split_once('/').unwrap_or((rest, ""));
        if !file.contains("lib/") {
            let mut s = store();
            let Some(v) = s.known.get(hash).cloned() else { return not_found() };
            if file.is_empty() || file == "index.html" {
                let page = s.pages.entry(hash.to_string()).or_insert_with(|| pages::page(&v).into_bytes()).clone();
                return reply("text/html; charset=utf-8", page, Some(artifact_csp()));
            }
            if file == v.kind.source_file() {
                return reply(v.kind.source_mime(), v.source.into_bytes(), Some(artifact_csp()));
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

/// Before Qt starts: the web engine's network goes to a local port that drops every connection
/// (loopback included), WebRTC can't go around it, and remote debugging stays off.
pub fn before_qt() {
    let port = dead_proxy();
    let flags = format!(
        "--proxy-server=127.0.0.1:{port} --proxy-bypass-list=<-loopback> --webrtc-ip-handling-policy=disable_non_proxied_udp \
         --force-webrtc-ip-handling-policy --no-pings --disable-background-networking"
    );
    // SAFETY: called first thing in main, before any other thread starts
    unsafe {
        std::env::set_var("QTWEBENGINE_CHROMIUM_FLAGS", flags);
        std::env::remove_var("QTWEBENGINE_REMOTE_DEBUGGING");
    }
}

/// A local proxy that drops every connection: anything that tries the network gets nowhere.
fn dead_proxy() -> u16 {
    match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(l) => {
            let port = l.local_addr().map(|a| a.port()).unwrap_or(1);
            std::thread::spawn(move || {
                for s in l.incoming() {
                    PROXY_HITS.fetch_add(1, Ordering::Relaxed);
                    drop(s);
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
        let url = register("markdown", "Doc", "# Hello\n\nworld");
        let hash = url.rsplit('/').next().unwrap().to_string();
        let chrome = serve(&url);
        assert_eq!(chrome.status, 200);
        let html = String::from_utf8(chrome.body).unwrap();
        assert!(html.contains(&format!("src=\"lpart://localhost/a/{hash}/\"")), "{html}");
        assert!(html.contains("sandbox=\"allow-scripts allow-same-origin allow-forms allow-modals allow-pointer-lock\""));
        assert!(chrome.csp.contains("frame-src lpart:") && chrome.csp.contains("form-action 'none'"), "{}", chrome.csp);

        let page = serve(&format!("lpart://localhost/a/{hash}/?r=1"));
        assert_eq!(page.status, 200);
        assert!(String::from_utf8_lossy(&page.body).contains("Hello"));
        assert!(page.csp.starts_with("default-src 'self' lpart: data: blob:"), "{}", page.csp);
        assert!(page.csp.contains("connect-src 'self' lpart: data: blob:;"), "{}", page.csp);

        assert_eq!(serve(&format!("lpart://localhost/a/{hash}/lib/react.js")).status, 200);
        assert_eq!(serve("lpart://localhost/a/nope/").status, 404);
        assert_eq!(serve("llmpanel://localhost/show/nope").status, 404);
        assert_eq!(serve("https://example.com/").status, 404);
    }
}
