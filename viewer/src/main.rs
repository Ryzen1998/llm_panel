//! llm-panel-viewer: LLM Panel's window for artifacts — the pages, small apps, charts, diagrams
//! and documents the model writes in Chat. It is never a browser: there's no address bar, nothing
//! reaches the network or the user's files, and a link opens in the browser only when the user
//! clicks "Open in browser" in the window's bar.
//!
//! LLM Panel starts it on the first Open and talks to it in JSON lines:
//!
//! - stdin: `show` (an artifact's versions and the one to show), `pending` (a version is being
//!   written), `shot` (a screenshot, for tests), `quit`. The viewer exits when stdin closes.
//! - stdout: `ready`, `closed` (the user closed the window), `fatal` (it can't run), `shot`.
//!
//! The window is a page of its own (`chrome.html`, at `llmpanel://localhost/`) with the artifact
//! in a sandboxed frame on another origin (`lpart://localhost/a/<hash>/`; on Windows these are
//! `https://llmpanel.localhost/` and `https://lpart.localhost/`). Both are served from memory by
//! this program, with the libraries artifacts may use (`assets.rs`). What keeps an artifact in:
//! the frame's sandbox (no popups, downloads or top navigation), content-security rules on every
//! page (only its own origin, `data:` and `blob:`), a navigation filter, and a proxy that goes
//! nowhere for anything that tries the network anyway.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod assets;
mod pages;

use pages::{Kind, Version};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon, Theme, Window, WindowBuilder};
use wry::http::{Request, Response, header};
use wry::{NewWindowResponse, ProxyConfig, ProxyEndpoint, WebContext, WebView, WebViewBuilder};

#[cfg(not(windows))]
mod origin {
    pub const CHROME: &str = "llmpanel://localhost";
    pub const FRAME: &str = "lpart://localhost";
    /// Custom schemes, named outright in the rules too ('self' may not cover them everywhere).
    pub const CHROME_SRC: &str = "llmpanel:";
    pub const FRAME_SRC: &str = "lpart:";
}
#[cfg(windows)]
mod origin {
    pub const CHROME: &str = "https://llmpanel.localhost";
    pub const FRAME: &str = "https://lpart.localhost";
    pub const CHROME_SRC: &str = "";
    pub const FRAME_SRC: &str = "https://lpart.localhost";
}
use origin::{CHROME, CHROME_SRC, FRAME, FRAME_SRC};

const CHROME_HTML: &str = include_str!("chrome.html");

enum UserEvent {
    /// A line from LLM Panel.
    Cmd(Value),
    StdinClosed,
    /// A message from the window's page (its token checked).
    Ipc(Value),
    /// A test screenshot written (or not). Only on Linux: on Windows `shot` fails at once.
    #[cfg_attr(windows, allow(dead_code))]
    Shot(String, bool),
}

/// A line to LLM Panel.
fn out(v: Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

fn fatal(what: &str, message: &str) -> ! {
    eprintln!("llm-panel-viewer: {message}");
    out(json!({"type": "fatal", "what": what, "message": message}));
    std::process::exit(3);
}

#[derive(Default)]
struct State {
    key: String,
    versions: Vec<Version>,
    index: usize,
    pending: Option<usize>,
    chrome_ready: bool,
    /// Every version shown in this run, by hash, for its page and source.
    known: HashMap<String, Version>,
    pages: HashMap<String, Rc<Vec<u8>>>,
}

impl State {
    fn set(&mut self, v: &Value) {
        let versions: Vec<Version> = v["versions"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|x| Version {
                        title: x["title"].as_str().unwrap_or("").to_string(),
                        kind: Kind::parse(x["kind"].as_str().unwrap_or("html")),
                        source: x["source"].as_str().unwrap_or("").to_string(),
                        done: x["done"].as_bool().unwrap_or(true),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if versions.is_empty() {
            return;
        }
        if self.known.len() > 400 {
            self.known.clear();
            self.pages.clear();
        }
        for ver in &versions {
            self.known.insert(ver.hash(), ver.clone());
        }
        self.index = (v["index"].as_u64().unwrap_or(0) as usize).min(versions.len() - 1);
        self.versions = versions;
        self.key = v["key"].as_str().unwrap_or("").to_string();
        self.pending = None;
    }

    /// What the window's page shows (sources stay here: it fetches them when needed).
    fn for_chrome(&self) -> Value {
        json!({
            "key": self.key,
            "index": self.index,
            "pending": self.pending,
            "versions": self.versions.iter().map(|v| json!({
                "title": v.title, "kind": v.kind.key(), "hash": v.hash(), "done": v.done,
            })).collect::<Vec<_>>(),
        })
    }

    fn title(&self) -> String {
        match self.versions.get(self.index) {
            Some(v) if !v.title.is_empty() => format!("{} — LLM Panel", v.title),
            _ => "LLM Panel".into(),
        }
    }
}

// ------------------------------------------------------------------ serving

fn respond(status: u16, mime: &str, body: Cow<'static, [u8]>, csp: Option<&str>, cache: bool) -> Response<Cow<'static, [u8]>> {
    let mut b = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CACHE_CONTROL, if cache { "max-age=86400" } else { "no-store" });
    if let Some(csp) = csp {
        b = b.header("Content-Security-Policy", csp);
    }
    b.body(body).unwrap_or_else(|_| Response::new(Cow::Borrowed(&b""[..])))
}

fn not_found() -> Response<Cow<'static, [u8]>> {
    respond(404, "text/plain; charset=utf-8", Cow::Borrowed(b"Not found"), None, false)
}

/// The window's own page may load from itself and show frames from the artifact origin only.
fn chrome_csp() -> String {
    format!(
        "default-src 'self' {CHROME_SRC}; script-src 'self' {CHROME_SRC} 'unsafe-inline'; style-src 'self' {CHROME_SRC} 'unsafe-inline'; \
         img-src 'self' {CHROME_SRC} data:; font-src 'self' {CHROME_SRC}; connect-src 'self' {CHROME_SRC}; frame-src {FRAME_SRC}; \
         form-action 'none'; base-uri 'none'; object-src 'none'"
    )
}

/// An artifact may run its own scripts and load from its origin, `data:` and `blob:`, nothing else.
fn artifact_csp() -> String {
    let me = if CHROME_SRC.is_empty() { "" } else { FRAME_SRC };
    format!(
        "default-src 'self' {me} data: blob: 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval'; connect-src 'self' {me} data: blob:; \
         form-action 'none'; base-uri 'self'; object-src 'none'"
    )
}

fn serve_chrome(state: &State, token: &str, req: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path();
    if path == "/" || path == "/index.html" {
        let html = CHROME_HTML.replace("__TOKEN__", token).replace("__FRAME__", FRAME);
        return respond(200, "text/html; charset=utf-8", Cow::Owned(html.into_bytes()), Some(&chrome_csp()), false);
    }
    if let Some(hash) = path.strip_prefix("/src/") {
        return match state.known.get(hash) {
            Some(v) => respond(200, "text/plain; charset=utf-8", Cow::Owned(v.source.clone().into_bytes()), None, false),
            None => not_found(),
        };
    }
    if let Some(f) = path.strip_prefix("/fonts/").and_then(assets::font) {
        return respond(200, f.mime, Cow::Borrowed(f.bytes), None, true);
    }
    not_found()
}

fn serve_frame(state: &mut State, req: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path().to_string();
    if let Some(rest) = path.strip_prefix("/a/") {
        let (hash, file) = rest.split_once('/').unwrap_or((rest, ""));
        if !file.contains("lib/") {
            let Some(v) = state.known.get(hash).cloned() else { return not_found() };
            if file.is_empty() || file == "index.html" {
                let page = state.pages.entry(hash.to_string()).or_insert_with(|| Rc::new(pages::page(&v).into_bytes())).clone();
                return respond(200, "text/html; charset=utf-8", Cow::Owned(page.to_vec()), Some(&artifact_csp()), false);
            }
            if file == v.kind.source_file() {
                return respond(200, v.kind.source_mime(), Cow::Owned(v.source.into_bytes()), Some(&artifact_csp()), false);
            }
            return not_found();
        }
    }
    if let Some(i) = path.find("/lib/") {
        return match assets::lib(&path[i + 5..]) {
            Some(a) => respond(200, a.mime, Cow::Borrowed(a.bytes), None, true),
            None => not_found(),
        };
    }
    if let Some(f) = path.strip_prefix("/fonts/").and_then(assets::font) {
        return respond(200, f.mime, Cow::Borrowed(f.bytes), None, true);
    }
    not_found()
}

/// Only the window's page, artifact pages and what they make themselves (`about:`, `data:`,
/// `blob:` frames) may load.
fn allowed(url: &str) -> bool {
    let under = |origin: &str| url == origin || url.starts_with(&format!("{origin}/"));
    under(CHROME) || under(FRAME) || url.starts_with("about:") || url.starts_with("data:") || url.starts_with("blob:")
}

// ------------------------------------------------------------------ helpers

/// A token only the window's page knows, so a message from an artifact can't pass for one of its.
fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut t = String::new();
    for i in 0..2u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i ^ std::process::id() as u64);
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        t.push_str(&format!("{:016x}", h.finish()));
    }
    t
}

/// A local proxy that drops every connection: anything that tries the network gets nowhere.
fn dead_proxy() -> u16 {
    match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(l) => {
            let port = l.local_addr().map(|a| a.port()).unwrap_or(1);
            std::thread::spawn(move || {
                for s in l.incoming() {
                    drop(s);
                }
            });
            port
        }
        // port 1 refuses connections just the same
        Err(_) => 1,
    }
}

fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("LLM_PANEL_VIEWER_DATA") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    home.join("local-llm").join("viewer")
}

fn load_size(dir: &Path) -> (f64, f64) {
    let v: Value = std::fs::read_to_string(dir.join("window.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let w = v["width"].as_f64().filter(|w| (520.0..=10000.0).contains(w)).unwrap_or(1060.0);
    let h = v["height"].as_f64().filter(|h| (360.0..=10000.0).contains(h)).unwrap_or(760.0);
    (w, h)
}

fn save_size(dir: &Path, window: &Window) {
    let size = window.inner_size().to_logical::<f64>(window.scale_factor());
    if size.width >= 520.0 && size.height >= 360.0 {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("window.json"), json!({"width": size.width.round(), "height": size.height.round()}).to_string());
    }
}

fn icon() -> Option<Icon> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(assets::ICON_PNG));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()].chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        _ => return None,
    };
    Icon::from_rgba(rgba, info.width, info.height).ok()
}

/// Opens a link the user chose to open, in their browser (or mail program).
fn open_external(url: &str) {
    let ok = (url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:")) && !url.chars().any(char::is_control);
    if !ok {
        return;
    }
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(not(windows))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if let Ok(mut child) = cmd.spawn() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Shows the window and, with `focus`, brings it to the front. `token` is the activation token of
/// the click in LLM Panel that asked for it: without one, the desktop may leave the window behind
/// (focus-stealing prevention) and only flag it.
fn bring_up(window: &Window, focus: bool, token: Option<&str>) {
    #[cfg(not(windows))]
    gtk_side::present(window, focus, token);
    #[cfg(windows)]
    {
        let _ = token;
        window.set_visible(true);
        if focus {
            window.set_minimized(false);
            window.set_focus();
        }
    }
}

fn push_state(webview: &WebView, state: &State) {
    if state.chrome_ready && !state.versions.is_empty() {
        let _ = webview.evaluate_script(&format!("window.LP && LP.show({})", state.for_chrome()));
    }
}

// ------------------------------------------------------------------ Linux

#[cfg(not(windows))]
mod gtk_side {
    use super::UserEvent;
    use tao::event_loop::EventLoopProxy;
    use webkit2gtk::{ContextMenuAction as A, ContextMenuExt, ContextMenuItemExt, SettingsExt, WebContextExt, WebViewExt};

    /// The engine set up for a viewer: small caches, no camera or microphone, a menu without
    /// navigation, and a reload if its web process crashes.
    pub fn setup(wv: &webkit2gtk::WebView, devtools: bool) {
        if let Some(c) = wv.context() {
            c.set_cache_model(webkit2gtk::CacheModel::DocumentViewer);
        }
        if let Some(s) = WebViewExt::settings(wv) {
            s.set_enable_media_stream(false);
            s.set_enable_webrtc(false);
            s.set_enable_page_cache(false);
            s.set_javascript_can_open_windows_automatically(false);
            s.set_allow_file_access_from_file_urls(false);
            s.set_allow_universal_access_from_file_urls(false);
            s.set_enable_back_forward_navigation_gestures(false);
            s.set_enable_developer_extras(devtools);
            // with devtools on, the pages' console goes to stdout too (LLM Panel skips non-JSON lines)
            s.set_enable_write_console_messages_to_stdout(devtools);
        }
        wv.connect_context_menu(move |_, menu, _, _| {
            let keep = |a: A| {
                matches!(
                    a,
                    A::Copy
                        | A::Cut
                        | A::Paste
                        | A::PasteAsPlainText
                        | A::Delete
                        | A::SelectAll
                        | A::InputMethods
                        | A::Unicode
                        | A::InsertEmoji
                        | A::SpellingGuess
                        | A::NoGuessesFound
                        | A::IgnoreSpelling
                        | A::LearnSpelling
                        | A::IgnoreGrammar
                        | A::CopyLinkToClipboard
                        | A::CopyImageToClipboard
                        | A::MediaPlay
                        | A::MediaPause
                        | A::MediaMute
                        | A::ToggleMediaControls
                        | A::ToggleMediaLoop
                ) || (devtools && a == A::InspectElement)
            };
            for item in menu.items() {
                if item.is_separator() || !keep(item.stock_action()) {
                    menu.remove(&item);
                }
            }
            // nothing left: no menu at all
            menu.n_items() == 0
        });
        wv.connect_web_process_terminated(|wv, _| wv.reload());
    }

    unsafe extern "C" {
        /// GTK 3.22+: the token the next activation (present) of a window hands the compositor.
        fn gdk_wayland_display_set_startup_notification_id(display: *mut gtk::gdk::ffi::GdkDisplay, startup_id: *const std::ffi::c_char);
    }

    /// Shows the window; with `focus`, presents it with the activation token (xdg-activation on
    /// Wayland, a startup id on X11) so the compositor lets it come to the front.
    pub fn present(window: &tao::window::Window, focus: bool, token: Option<&str>) {
        use gtk::glib::object::ObjectExt;
        use gtk::glib::translate::ToGlibPtr;
        use gtk::prelude::{GtkWindowExt, WidgetExt};
        use tao::platform::unix::WindowExtUnix;
        let w = window.gtk_window();
        if !w.is_visible() {
            w.show_all();
        }
        if !focus {
            return;
        }
        if let Some(t) = token.filter(|t| !t.is_empty() && !t.contains('\0')) {
            let display = WidgetExt::display(w);
            if display.type_().name() == "GdkWaylandDisplay" {
                let id = std::ffi::CString::new(t).unwrap_or_default();
                // SAFETY: a live GdkWaylandDisplay (checked above) and a NUL-terminated string,
                // which GTK copies.
                unsafe { gdk_wayland_display_set_startup_notification_id(display.to_glib_none().0, id.as_ptr()) };
            } else {
                w.set_startup_id(t);
            }
        }
        w.deiconify();
        w.present();
    }

    pub fn copy(text: &str) {
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_text(text);
    }

    /// A screenshot of the page (test hook).
    pub fn shot(wv: &webkit2gtk::WebView, path: String, proxy: EventLoopProxy<UserEvent>) {
        wv.snapshot(webkit2gtk::SnapshotRegion::Visible, webkit2gtk::SnapshotOptions::NONE, None::<&gio::Cancellable>, move |res| {
            let ok = res
                .ok()
                .and_then(|s| cairo::ImageSurface::try_from(s).ok())
                .and_then(|img| std::fs::File::create(&path).ok().map(|mut f| img.write_to_png(&mut f).is_ok()))
                .unwrap_or(false);
            let _ = proxy.send_event(UserEvent::Shot(path, ok));
        });
    }
}

// ------------------------------------------------------------------ main

fn main() {
    let data = data_dir();
    let devtools = std::env::var_os("LLM_PANEL_VIEWER_DEVTOOLS").is_some();

    #[cfg(not(windows))]
    {
        // its windows group with LLM Panel's (app id `llm-panel`, as llm-panel.desktop says)
        glib::set_prgname(Some("llm-panel"));
        if gtk::init().is_err() {
            fatal("display", "can't open the display (GTK couldn't start)");
        }
        gtk::gdk::set_program_class("llm-panel");
    }

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();

    // LLM Panel's lines; when it closes stdin (it quit), so does the viewer
    {
        let proxy = proxy.clone();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if proxy.send_event(UserEvent::Cmd(v)).is_err() {
                        break;
                    }
                }
            }
            let _ = proxy.send_event(UserEvent::StdinClosed);
        });
    }

    let (w, h) = load_size(&data);
    let window = match WindowBuilder::new()
        .with_title("LLM Panel")
        .with_inner_size(LogicalSize::new(w, h))
        .with_min_inner_size(LogicalSize::new(520.0, 360.0))
        .with_theme(Some(Theme::Dark))
        .with_window_icon(icon())
        .with_visible(std::env::var_os("LLM_PANEL_VIEWER_VISIBLE").is_some())
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => fatal("window", &format!("can't open a window: {e}")),
    };

    let token = token();
    let state = Rc::new(RefCell::new(State::default()));
    let mut web_context = WebContext::new(Some(data.join("web")));
    let port = dead_proxy();
    let builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_custom_protocol("llmpanel".into(), {
            let (state, token) = (state.clone(), token.clone());
            move |_, req| serve_chrome(&state.borrow(), &token, &req)
        })
        .with_custom_protocol("lpart".into(), {
            let state = state.clone();
            move |_, req| serve_frame(&mut state.borrow_mut(), &req)
        })
        .with_url(format!("{CHROME}/"))
        .with_ipc_handler({
            let (proxy, token) = (proxy.clone(), token.clone());
            move |req: Request<String>| {
                if let Ok(v) = serde_json::from_str::<Value>(req.body()) {
                    if v["token"].as_str() == Some(token.as_str()) {
                        let _ = proxy.send_event(UserEvent::Ipc(v));
                    }
                }
            }
        })
        .with_navigation_handler(|url| allowed(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_proxy_config(ProxyConfig::Http(ProxyEndpoint { host: "127.0.0.1".into(), port: port.to_string() }))
        .with_background_color((26, 30, 38, 255))
        .with_devtools(devtools)
        .with_hotkeys_zoom(true)
        .with_clipboard(false)
        .with_autoplay(true)
        .with_focused(true);

    #[cfg(not(windows))]
    let built = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        match window.default_vbox() {
            Some(vbox) => builder.build_gtk(vbox),
            None => fatal("window", "the window has no box for the page"),
        }
    };
    #[cfg(windows)]
    let built = {
        use wry::WebViewBuilderExtWindows;
        builder.with_https_scheme(true).build(&window)
    };
    let webview = match built {
        Ok(w) => w,
        Err(e) => {
            let msg = e.to_string();
            // WebView2's runtime missing shows up as "file not found" creating its environment
            let missing = cfg!(windows) && (msg.contains("80070002") || msg.to_ascii_lowercase().contains("webview2"));
            fatal(if missing { "webview-missing" } else { "webview" }, &format!("can't start the web engine: {msg}"));
        }
    };
    #[cfg(not(windows))]
    {
        use wry::WebViewExtUnix;
        gtk_side::setup(&webview.webview(), devtools);
    }
    out(json!({"type": "ready"}));

    let mut shown = false;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let exit = |control_flow: &mut ControlFlow, closed: bool| {
            save_size(&data, &window);
            if closed {
                out(json!({"type": "closed"}));
            }
            *control_flow = ControlFlow::Exit;
        };
        match event {
            Event::UserEvent(UserEvent::Cmd(v)) => match v["type"].as_str() {
                Some("show") => {
                    state.borrow_mut().set(&v);
                    let s = state.borrow();
                    window.set_title(&s.title());
                    push_state(&webview, &s);
                    let focus = v["focus"].as_bool().unwrap_or(true);
                    if devtools {
                        eprintln!("llm-panel-viewer: show (focus {focus}, token {})", v["token"].as_str().is_some());
                    }
                    if !shown || focus {
                        shown = true;
                        bring_up(&window, focus, v["token"].as_str());
                    }
                }
                Some("pending") => {
                    let mut s = state.borrow_mut();
                    if v["key"].as_str() == Some(s.key.as_str()) {
                        let n = v["version"].as_u64().unwrap_or(0);
                        s.pending = Some(n as usize);
                        if s.chrome_ready {
                            let _ = webview.evaluate_script(&format!("window.LP && LP.pending({n})"));
                        }
                    }
                }
                Some("shot") => {
                    let path = v["path"].as_str().unwrap_or("").to_string();
                    #[cfg(not(windows))]
                    {
                        use wry::WebViewExtUnix;
                        gtk_side::shot(&webview.webview(), path, proxy.clone());
                    }
                    #[cfg(windows)]
                    out(json!({"type": "shot", "path": path, "ok": false}));
                }
                Some("quit") => exit(control_flow, false),
                // debugging only: run a script in the window's page
                Some("eval") if devtools => {
                    let _ = webview.evaluate_script(v["js"].as_str().unwrap_or(""));
                }
                _ => {}
            },
            Event::UserEvent(UserEvent::StdinClosed) => exit(control_flow, false),
            Event::UserEvent(UserEvent::Ipc(v)) => match v["cmd"].as_str() {
                Some("ready") => {
                    let mut s = state.borrow_mut();
                    s.chrome_ready = true;
                    // the window's page paints itself now; underneath, artifact pages get the white
                    // a browser gives a page that sets no background (frames take the view's colour)
                    let _ = webview.set_background_color((255, 255, 255, 255));
                    push_state(&webview, &s);
                }
                Some("select") => {
                    let mut s = state.borrow_mut();
                    let i = v["index"].as_u64().unwrap_or(0) as usize;
                    if i < s.versions.len() {
                        s.index = i;
                        window.set_title(&s.title());
                    }
                }
                Some("open") => open_external(v["url"].as_str().unwrap_or("")),
                Some("copy") => {
                    #[cfg(not(windows))]
                    gtk_side::copy(v["text"].as_str().unwrap_or(""));
                }
                Some("close") => exit(control_flow, true),
                _ => {}
            },
            Event::UserEvent(UserEvent::Shot(path, ok)) => out(json!({"type": "shot", "path": path, "ok": ok})),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => exit(control_flow, true),
            Event::WindowEvent { event: WindowEvent::Focused(f), .. } if devtools => eprintln!("llm-panel-viewer: focused {f}"),
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_pages_may_load() {
        assert!(allowed(&format!("{CHROME}/")));
        assert!(allowed(&format!("{FRAME}/a/0123/")));
        assert!(allowed("about:blank") && allowed("about:srcdoc") && allowed("blob:x") && allowed("data:text/html,x"));
        assert!(!allowed("https://example.com/"));
        assert!(!allowed("http://127.0.0.1:8080/v1/models"));
        assert!(!allowed("file:///etc/passwd"));
        assert!(!allowed(&format!("{CHROME}.evil.example/")));
    }

    #[test]
    fn artifacts_are_kept_to_their_origin() {
        let csp = artifact_csp();
        assert!(csp.contains("connect-src 'self'") && csp.contains("form-action 'none'"));
        assert!(!csp.contains("http:") && !csp.contains("https:") && !csp.contains('*'));
        let chrome = chrome_csp();
        assert!(chrome.contains(&format!("frame-src {FRAME_SRC}")));
    }

    #[test]
    fn the_artifact_frame_is_covered_while_it_loads_never_hidden() {
        // WebKitGTK (2.54) settles whether a frame takes the mouse wheel when the frame's page lays
        // out; a frame hidden from hit testing then counts as one that can't, and showing it later
        // doesn't change that. A page laid out while hidden ignored the wheel until its size changed.
        let style = CHROME_HTML.split("<style>").nth(1).and_then(|s| s.split("</style>").next()).unwrap_or_default();
        assert!(style.contains("iframe"), "the frame's rules are in the chrome's style");
        for rule in style.split('}') {
            let Some((selector, body)) = rule.split_once('{') else { continue };
            if !selector.contains("iframe") && !selector.contains("#frame") {
                continue;
            }
            let body: String = body.to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
            for hides in ["visibility:hidden", "visibility:collapse", "display:none", "pointer-events:none", "content-visibility:hidden"] {
                assert!(!body.contains(hides), "`{}` hides the artifact frame ({hides}): cover it instead", selector.trim());
            }
        }
        assert!(!CHROME_HTML.contains("frame\").style.") && !CHROME_HTML.contains("frame.style."), "no inline style hides the frame");
    }

    #[test]
    fn pages_and_sources_are_served_by_hash() {
        let mut st = State::default();
        st.set(&json!({"key": "c/x", "index": 5, "versions": [
            {"title": "One", "kind": "svg", "source": "<svg xmlns='http://www.w3.org/2000/svg'/>", "done": true},
            {"title": "Two", "kind": "html", "source": "<p>hi</p>", "done": false},
        ]}));
        assert_eq!(st.index, 1, "index clamped");
        assert_eq!(st.title(), "Two — LLM Panel");
        let h0 = st.versions[0].hash();
        let get = |st: &mut State, path: &str| {
            let req = Request::builder().uri(format!("{FRAME}{path}")).body(Vec::new()).unwrap();
            serve_frame(st, &req)
        };
        let page = get(&mut st, &format!("/a/{h0}/"));
        assert_eq!(page.status(), 200);
        assert!(page.headers()["content-security-policy"].to_str().unwrap().contains("default-src 'self'"));
        assert!(String::from_utf8_lossy(page.body()).contains("source.svg"));
        assert_eq!(get(&mut st, &format!("/a/{h0}/source.svg")).headers()["content-type"], "image/svg+xml; charset=utf-8");
        assert_eq!(get(&mut st, &format!("/a/{h0}/lib/d3.js")).status(), 200);
        assert_eq!(get(&mut st, "/lib/esm/three.js").status(), 200);
        assert_eq!(get(&mut st, "/a/ffff/").status(), 404);
        assert_eq!(get(&mut st, "/etc/passwd").status(), 404);
        let req = Request::builder().uri(format!("{CHROME}/src/{h0}")).body(Vec::new()).unwrap();
        assert_eq!(serve_chrome(&st, "t", &req).body().as_ref(), st.versions[0].source.as_bytes());
        let req = Request::builder().uri(format!("{CHROME}/")).body(Vec::new()).unwrap();
        let chrome = String::from_utf8_lossy(serve_chrome(&st, "secret", &req).body().as_ref()).to_string();
        assert!(chrome.contains("const TOKEN = \"secret\"") && chrome.contains(&format!("const FRAME = \"{FRAME}\"")));
    }
}
