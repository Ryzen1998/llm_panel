//! LocalLM's gate inside dsh, the panel's side. dsh loads the plugin (`gate.mjs`) from a patch
//! the panel writes at each start ([`Gate::patch`]), with the socket to ask on and a fresh nonce.
//! The plugin says hello with the nonce, then asks about every tool call, sandbox escalation and
//! question; the backend ([`super::backend`]) answers. dsh only warns when a plugin fails to load,
//! so nothing may use dsh until the hello came ([`Gate::up`]); and the plugin itself says no to
//! everything once its connection is gone.
//!
//! Lines, one JSON object each. From the plugin: `{"type":"hello","nonce","pid"}`, then
//! `{"type":"pre_tool"|"approval"|"question"|"model"|"search"|"page"|"failed","id",…}` (`model`: a request about to go
//! to a model; `search`: the words of a `web_search` call, which the panel looks up;
//! `failed`: Glimmer answered such a request with a 500, and the answer may say why) and `{"type":"cancel","id"}` (the turn was
//! stopped while it waited), and `{"type":"stopped","id",…}`, the answer to a stop ([`Gate::ask`]), then
//! `{"type":"helpers_gone","session"}` once the subagents it ended are gone. `{"type":"helpers","list":[{"id","root","label","at"}],"gone"?:{"id","how"}}`:
//! the subagents at work, at each change; `{"type":"helper_result","sessionId","callId","error","text"}`: how a subagent's call that had a card ended. To it: `{"stop":SESSION,"id","take":[…],"also":[…]}`
//! (see `stop` in the plugin) `{"unread":SESSION,"id"}` (what the session still has unread: `queued`), `{"drop":SESSION,"id","ids":[…]}`, `{"ping":true,"id"}`,
//! `{"helpers":true}` (the list again), `{"stop_helpers":[…]}`, `{"id","allow":bool,"reason"?,"tell"?}` for a tool call or an
//! escalation (`tell`: LocalLM wants to hear its result; for a request to a model also its `key`), `{"id","answers":[…]}` or `{"id","dismissed":true}` for a question,
//! `{"id","answers":[{"sources":[…]}|{"error"}]}` for a search, one per query.
use crate::platform::{
    self,
    ipc::{Listener, Stream},
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The plugin, as dsh loads it.
pub const PLUGIN: &str = include_str!("gate.mjs");
/// Beside it, so dsh's compatibility check stops at ours (no `engines.dsh`: compatible).
const PACKAGE: &str = "{\"name\":\"llm-panel-dsh-gate\",\"version\":\"1.0.0\",\"private\":true,\"type\":\"module\"}\n";
/// The plugin row's id in dsh.
pub const ROW: &str = "llm-panel-gate";
/// The search provider the plugin registers with dsh: LocalLM's own ([`crate::web_search`]).
pub const SEARCH: &str = "locallm";
/// The longest request line (a `write` call carries the whole file).
const LINE_CAP: u64 = 64 << 20;
/// How long a connection has to say hello.
const HELLO_WAIT: Duration = Duration::from_secs(10);
/// The answer when no Code screen listens.
pub const NO_SCREEN: &str = "LocalLM's Code screen isn't open, so this tool call was not run.";

/// What the gate tells the backend, with the connection's number.
#[derive(Debug)]
pub enum Msg {
    /// The plugin of the dsh started last said hello.
    Up,
    /// A request (`pre_tool`, `approval`, `question`, `model`, `search`, `cancel`), or news of a stop.
    Req(Value),
    /// Its connection closed: the plugin now says no to everything.
    Closed,
    /// A call of LocalLM's own MCP server, on the panel socket (the number is 0).
    Panel(PanelAsk),
}

/// A call of LocalLM's own MCP server (`locallm code-mcp`, which dsh runs): answered with
/// [`crate::plan::reply`] on `conn`. It says only which tool and with what; the backend matches it
/// to a call the gate let through.
pub struct PanelAsk {
    pub conn: Stream,
    pub tool: String,
    pub input: Value,
}

impl std::fmt::Debug for PanelAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelAsk").field("tool", &self.tool).field("input", &self.input).finish()
    }
}

/// The answer to LocalLM's own MCP server when no Code screen listens.
pub const NO_SCREEN_PANEL: &str = "LocalLM's Code screen isn't open, so this call was not answered.";

struct Inner {
    nonce: String,
    /// A plugin said hello with this nonce already: no one else may (a program that read the
    /// patch can't push the plugin out).
    used: bool,
    /// The connection's number (each hello gets a new one).
    no: u64,
    conn: Option<(u64, Stream)>,
    sink: Option<Sink>,
    /// Who waits for the answer to a stop, by its id ([`Gate::ask`]).
    asked: Option<(String, Sender<Value>)>,
}

/// Where the gate's messages go: false once no one takes them.
pub type Sink = Box<dyn Fn(u64, Msg) -> bool + Send>;

pub struct Gate {
    dir: PathBuf,
    sock: PathBuf,
    /// Beside it: where LocalLM's own MCP server's calls come.
    panel_sock: PathBuf,
    /// A folder made for the socket only (a short path), removed with the gate.
    sock_dir: Option<PathBuf>,
    inner: Arc<Mutex<Inner>>,
    stop: Arc<AtomicBool>,
}

fn lock(m: &Mutex<Inner>) -> std::sync::MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A folder only this user can open.
fn private_dir(p: &Path) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(|e| format!("couldn't create {}: {e}", p.display()))?;
    platform::fs::set_mode(p, 0o700).map_err(|e| format!("couldn't secure {}: {e}", p.display()))
}

/// A fresh nonce. It ties a hello to the patch of this start (an earlier dsh's plugin can't pass
/// for this one's); it isn't a secret from the user's other programs, which can read the patch.
fn nonce() -> String {
    format!("{:016x}{:016x}", fastrand::u64(..), fastrand::u64(..))
}

impl Gate {
    /// Opens the gate's socket, for dsh with `DSH_HOME` `home`; the plugin goes in a folder there.
    pub fn new(home: &Path) -> Result<Arc<Gate>, String> {
        let dir = home.join("llm-panel-gate");
        private_dir(&dir)?;
        // a Unix socket's path must be short: the home folder if it fits, else a fresh private
        // folder in the runtime folder or the temporary one
        // (the panel's socket beside it has the longer name)
        let preferred = dir.join("gate.sock");
        let (sock, sock_dir) = if platform::ipc::path_fits(&dir.join("panel.sock")) {
            (preferred, None)
        } else {
            let uid = platform::user::id();
            let bases = [std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from), Some(std::env::temp_dir())];
            let mut found = None;
            for base in bases.into_iter().flatten() {
                let d = base.join(format!("lp-dsh-{uid}-{:08x}", fastrand::u32(..)));
                if !platform::ipc::path_fits(&d.join("panel.sock")) {
                    continue;
                }
                // made new here, so no one else's
                if std::fs::create_dir(&d).is_ok() && platform::fs::set_mode(&d, 0o700).is_ok() {
                    found = Some(d);
                    break;
                }
            }
            let d = found.ok_or("couldn't find a short private folder for the gate's socket")?;
            (d.join("gate.sock"), Some(d))
        };
        let _ = std::fs::remove_file(&sock);
        let listener = Listener::bind(&sock).map_err(|e| format!("couldn't open the gate's socket: {e}"))?;
        let panel_sock = sock.with_file_name("panel.sock");
        let _ = std::fs::remove_file(&panel_sock);
        let panel = Listener::bind(&panel_sock).map_err(|e| format!("couldn't open the panel's socket: {e}"))?;
        let inner = Arc::new(Mutex::new(Inner { nonce: nonce(), used: false, no: 0, conn: None, sink: None, asked: None }));
        let stop = Arc::new(AtomicBool::new(false));
        let gate = Arc::new(Gate { dir, sock, panel_sock, sock_dir, inner: inner.clone(), stop: stop.clone() });
        let (inner2, stop2) = (inner.clone(), stop.clone());
        std::thread::Builder::new()
            .name("dsh-gate".into())
            .spawn(move || accept(listener, inner, stop))
            .map_err(|e| format!("couldn't start the gate: {e}"))?;
        std::thread::Builder::new()
            .name("dsh-panel".into())
            .spawn(move || accept_panel(panel, inner2, stop2))
            .map_err(|e| format!("couldn't start the gate: {e}"))?;
        Ok(gate)
    }

    /// Where LocalLM's own MCP server sends its calls ([`crate::plan::SOCK_ENV`]).
    pub fn panel_address(&self) -> String {
        if platform::WINDOWS { platform::pipe_name(&self.panel_sock) } else { self.panel_sock.to_string_lossy().into_owned() }
    }

    /// The address the plugin connects to: the socket's path, or on Windows the pipe it names.
    pub fn address(&self) -> String {
        if platform::WINDOWS { platform::pipe_name(&self.sock) } else { self.sock.to_string_lossy().into_owned() }
    }

    /// Writes the plugin and its patch for the next dsh start, with a fresh nonce: the plugin of
    /// the dsh started before can't connect any more, and its connection is closed. Returns the
    /// patch's name and text.
    pub fn patch(&self) -> Result<(String, String), String> {
        let plugin = self.dir.join("llm-panel-gate.mjs");
        super::home::write(&self.dir.join("package.json"), PACKAGE.as_bytes())?;
        super::home::write(&plugin, PLUGIN.as_bytes())?;
        let n = nonce();
        {
            let mut i = lock(&self.inner);
            i.nonce = n.clone();
            i.used = false;
            if let Some((_, c)) = i.conn.take() {
                let _ = c.shutdown(std::net::Shutdown::Both);
            }
        }
        let text = format!(
            "- insert:\n    - id: {ROW}\n      name: {}\n      config:\n        socket: {}\n        nonce: {}\n        hide: [{}]\n        search: {}\n\
             # the providers the plugin adds, whatever was picked on dsh's own page\n- id: web\n  config:\n    searchProvider: {}\n    fetchProvider: {}\n",
            super::yaml_str(&plugin.to_string_lossy()),
            super::yaml_str(&self.address()),
            super::yaml_str(&n),
            super::policy::hidden().map(super::yaml_str).collect::<Vec<_>>().join(", "),
            super::yaml_str(SEARCH),
            super::yaml_str(SEARCH),
            super::yaml_str(SEARCH),
        );
        Ok(("llm-panel-gate.patch.yml".into(), text))
    }

    /// Where the gate's requests go from now on. A plugin already connected is reported at once.
    pub fn subscribe(&self, sink: Sink) {
        let mut i = lock(&self.inner);
        if let Some((g, _)) = &i.conn {
            sink(*g, Msg::Up);
        }
        i.sink = Some(sink);
    }

    /// No one answers any more: requests get a no.
    pub fn unsubscribe(&self) {
        lock(&self.inner).sink = None;
    }

    /// The connection's number, while the plugin of the dsh started last is connected.
    pub fn up(&self) -> Option<u64> {
        lock(&self.inner).conn.as_ref().map(|(g, _)| *g)
    }

    /// Sends one answer on connection `no`; false if it's gone.
    pub fn send(&self, no: u64, v: &Value) -> bool {
        let i = lock(&self.inner);
        match &i.conn {
            Some((g, c)) if *g == no => write_line(c, v),
            _ => false,
        }
    }

    /// Sends the plugin a stop or a ping (`v`, with an `id`) on connection `no` and waits for its answer.
    /// `None`: none came in time; a stop's then comes as a request ([`Msg::Req`]) when it does. dsh takes the
    /// lines in order, so what's sent after this is read after it, however late.
    pub fn ask(&self, no: u64, v: &Value, wait: Duration) -> Option<Value> {
        let (tx, rx) = std::sync::mpsc::channel();
        lock(&self.inner).asked = Some((v["id"].as_str().unwrap_or_default().to_string(), tx));
        let got = if self.send(no, v) { rx.recv_timeout(wait).ok() } else { None };
        lock(&self.inner).asked = None;
        // (it came just as the wait ended)
        got.or_else(|| rx.try_recv().ok())
    }

    /// Closes the plugin's connection (it then says no to everything).
    pub fn close(&self) {
        if let Some((_, c)) = lock(&self.inner).conn.take() {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.close();
        // wake the accepting threads
        let _ = Stream::connect(&self.sock);
        let _ = Stream::connect(&self.panel_sock);
        let _ = std::fs::remove_file(&self.sock);
        let _ = std::fs::remove_file(&self.panel_sock);
        if let Some(d) = &self.sock_dir {
            let _ = std::fs::remove_dir(d);
        }
    }
}

fn write_line(c: &Stream, v: &Value) -> bool {
    let mut line = v.to_string();
    line.push('\n');
    let mut w: &Stream = c;
    w.write_all(line.as_bytes()).and_then(|_| w.flush()).is_ok()
}

fn accept(listener: Listener, inner: Arc<Mutex<Inner>>, stop: Arc<AtomicBool>) {
    for conn in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(conn) = conn else { continue };
        let inner = inner.clone();
        let _ = std::thread::Builder::new().name("dsh-gate-conn".into()).spawn(move || serve(conn, inner));
    }
}

/// One connection: a hello with the current nonce, then requests until it closes.
fn serve(conn: Stream, inner: Arc<Mutex<Inner>>) {
    let _ = conn.set_read_timeout(Some(HELLO_WAIT));
    let Ok(read) = conn.try_clone() else { return };
    let mut r = BufReader::new(read);
    let mut line = Vec::new();
    let hello = (&mut r).take(4096).read_until(b'\n', &mut line).ok().and_then(|_| serde_json::from_slice::<Value>(&line).ok());
    let no = {
        let mut i = lock(&inner);
        let ok = hello.as_ref().is_some_and(|h| h["type"] == "hello" && h["nonce"].as_str() == Some(i.nonce.as_str()));
        if !ok || i.used {
            return;
        }
        i.used = true;
        i.no += 1;
        let g = i.no;
        let Ok(w) = conn.try_clone() else { return };
        i.conn = Some((g, w));
        if let Some(sink) = &i.sink {
            sink(g, Msg::Up);
        }
        g
    };
    let _ = conn.set_read_timeout(None);
    loop {
        line.clear();
        let n = match (&mut r).take(LINE_CAP).read_until(b'\n', &mut line) {
            Ok(n) => n,
            Err(_) => break,
        };
        if n == 0 || !line.ends_with(b"\n") {
            break;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&line) else { continue };
        if v["type"] == "stopped" {
            let mut i = lock(&inner);
            if let Some((_, tx)) = i.asked.take_if(|(id, _)| v["id"] == **id) {
                let _ = tx.send(v);
                continue;
            }
        }
        let delivered = lock(&inner).sink.as_ref().is_some_and(|sink| sink(no, Msg::Req(v.clone())));
        if !delivered {
            refuse(&conn, &v);
        }
    }
    let mut i = lock(&inner);
    if i.conn.as_ref().is_some_and(|(g, _)| *g == no) {
        i.conn = None;
    }
    if let Some(sink) = &i.sink {
        sink(no, Msg::Closed);
    }
}

/// LocalLM's own MCP server's calls: one request per connection, passed on to the backend.
fn accept_panel(listener: Listener, inner: Arc<Mutex<Inner>>, stop: Arc<AtomicBool>) {
    for conn in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(conn) = conn else { continue };
        let inner = inner.clone();
        let _ = std::thread::Builder::new().name("dsh-panel-conn".into()).spawn(move || {
            let Some((tool, input)) = crate::plan::read_request(&conn) else { return };
            let delivered = match (&lock(&inner).sink, conn.try_clone()) {
                (Some(sink), Ok(c)) => sink(0, Msg::Panel(PanelAsk { conn: c, tool, input })),
                _ => false,
            };
            if !delivered {
                crate::plan::reply(&conn, NO_SCREEN_PANEL, true);
            }
        });
    }
}

/// The answer to a request nobody can take.
pub fn refusal(req: &Value, why: &str) -> Option<Value> {
    let id = req["id"].as_str()?;
    Some(match req["type"].as_str() {
        Some("question") => json!({"id": id, "dismissed": true}),
        Some("search") => json!({"id": id, "error": why}),
        // (the page as dsh gives it)
        Some("page" | "failed") => json!({"id": id}),
        Some("pre_tool" | "approval" | "model") => json!({"id": id, "allow": false, "reason": why}),
        _ => return None,
    })
}

fn refuse(conn: &Stream, req: &Value) {
    if let Some(a) = refusal(req, NO_SCREEN) {
        write_line(conn, &a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// A stand-in for the plugin: hello with a nonce, then requests; only the current nonce gets
    /// in, and with no one listening a request gets a no.
    #[test]
    fn only_the_current_plugin_gets_in() {
        let home = std::env::temp_dir().join(format!("lp-gate-{}-{}", std::process::id(), fastrand::u32(..)));
        let gate = Gate::new(&home).unwrap();
        let (_, patch) = gate.patch().unwrap();
        let nonce = patch.lines().find_map(|l| l.trim().strip_prefix("nonce: ")).unwrap().trim_matches('"').to_string();
        assert!(home.join("llm-panel-gate/llm-panel-gate.mjs").is_file());
        assert!(patch.contains("        search: \"locallm\"\n") && patch.ends_with("\n- id: web\n  config:\n    searchProvider: \"locallm\"\n    fetchProvider: \"locallm\"\n"), "{patch}");
        assert!(patch.contains("        hide: [\"plugin_manager\", \"plugin_market\", \"cordis_inspect\", \"schedule_create\", \"schedule_edit\"]\n"), "{patch}");
        let connect = |n: &str| {
            let c = Stream::connect(PathBuf::from(gate.address().as_str())).unwrap();
            write_line(&c, &json!({"type": "hello", "nonce": n, "pid": 1}));
            c
        };
        let read_line = |c: &Stream| {
            let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
            let mut l = Vec::new();
            let _ = BufReader::new(c).read_until(b'\n', &mut l);
            l
        };
        // a wrong nonce: dropped
        let bad = connect("nope");
        assert!(read_line(&bad).is_empty());
        assert_eq!(gate.up(), None);
        // the right one, with no one listening: a no
        let good = connect(&nonce);
        assert!(wait_for(|| gate.up().is_some()));
        let first = gate.up();
        // the same nonce again: dropped, and the first stays
        let again = connect(&nonce);
        assert!(read_line(&again).is_empty());
        assert_eq!(gate.up(), first);
        write_line(&good, &json!({"type": "pre_tool", "id": "r1", "tool": "bash"}));
        let a: Value = serde_json::from_slice(&read_line(&good)).unwrap();
        assert_eq!(a, json!({"id": "r1", "allow": false, "reason": NO_SCREEN}));
        // with a listener: the request reaches it, and the answer goes back
        let (tx, rx) = channel();
        gate.subscribe(Box::new(move |n, m| tx.send((n, m)).is_ok()));
        let (g, m) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(m, Msg::Up));
        write_line(&good, &json!({"type": "question", "id": "q1", "questions": []}));
        let (g2, m) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(g2 == g && matches!(m, Msg::Req(ref v) if v["id"] == "q1"));
        assert!(gate.send(g, &json!({"id": "q1", "dismissed": true})));
        assert_eq!(serde_json::from_slice::<Value>(&read_line(&good)).unwrap()["dismissed"], true);
        // a stop is answered to who asked; an answer that comes too late goes the ordinary way
        let answer = |id: &str| write_line(&good, &json!({"type": "stopped", "id": id, "session": "s", "unread": []}));
        std::thread::scope(|s| {
            s.spawn(|| {
                assert_eq!(serde_json::from_slice::<Value>(&read_line(&good)).unwrap()["stop"], "s");
                answer("another");
                answer("s1");
            });
            assert_eq!(gate.ask(g, &json!({"stop": "s", "id": "s1"}), Duration::from_secs(5)).unwrap()["id"], "s1");
        });
        assert!(gate.ask(g, &json!({"stop": "s", "id": "s2"}), Duration::from_millis(20)).is_none());
        answer("s2");
        for late in ["another", "s2"] {
            let (_, m) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(matches!(m, Msg::Req(ref v) if v["id"] == late));
        }
        // a new start's nonce closes the old connection
        gate.patch().unwrap();
        let (_, m) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(m, Msg::Closed));
        assert_eq!(gate.up(), None);
        assert!(!gate.send(g, &json!({"id": "x"})));
        drop(gate);
        let _ = std::fs::remove_dir_all(&home);
    }

    fn wait_for(mut ok: impl FnMut() -> bool) -> bool {
        for _ in 0..100 {
            if ok() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
}
