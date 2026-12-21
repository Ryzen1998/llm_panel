//! Talking to a running `dsh web`: its own API, as its web page talks to it.
//!
//! - **Calls** are `POST /api/<service>/<method>` with a typert envelope,
//!   `{"type":"client-request","rpcId":…,"method":…,"payload":{"args":{…}}}`; the answer is
//!   `{"result":{"ok":true,"value":…}}` or `{"result":{"ok":false,"error":{"code","message"}}}`. The
//!   argument names are the method's parameter names (`request`, `sessionId`, `agentId` for an
//!   agent…), checked by dsh against the method's descriptor.
//! - **Streams** (a session's jobs, its terminals, the events dsh sends a client: approvals,
//!   questions, a session starting or ending) go over one WebSocket, `/api/remote.mux`, as JSON
//!   text messages: `{"type":"open","streamId","endpoint","payload":{"args"}}` and `cancel` from
//!   here; `item`, `error` and `end` back. The `$events` stream is dsh's events: `ready` (with this
//!   client's id), `emit` (a notification), `waterfall` (a request waiting for an answer, sent back
//!   with the `$events/result` call) and `cancel`.
//! - **Sign-in:** dsh prints a URL with a one-time token; `GET /?token=…` answers with its cookie.
//!
//! Only 127.0.0.1, with plain HTTP/1.1 and WebSocket written here on `std::net` (no new crates).
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A call dsh refused or couldn't answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallError {
    /// dsh's code (`gateway/arguments-invalid`, …), `http/<status>`, or `io` when it couldn't be
    /// reached.
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

fn io_err(e: impl std::fmt::Display) -> CallError {
    CallError { code: "io".into(), message: e.to_string() }
}

/// One HTTP/1.1 exchange with 127.0.0.1:`port` (`Connection: close`): status, headers (names in
/// lower case) and body (chunked bodies put back together).
pub fn http(port: u16, method: &str, target: &str, headers: &[(&str, &str)], body: &str, timeout: Duration) -> Result<(u16, Vec<(String, String)>, Vec<u8>), CallError> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(io_err)?;
    s.set_read_timeout(Some(timeout)).map_err(io_err)?;
    s.set_write_timeout(Some(Duration::from_secs(10))).map_err(io_err)?;
    let mut req = format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    s.write_all(req.as_bytes()).map_err(io_err)?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).map_err(io_err)?;
    let (status, headers, rest) = split_head(&raw).ok_or_else(|| io_err("not an HTTP answer"))?;
    let chunked = headers.iter().any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"));
    Ok((status, headers, if chunked { dechunk(rest) } else { rest.to_vec() }))
}

/// The status, headers and the rest of an HTTP answer.
fn split_head(raw: &[u8]) -> Option<(u16, Vec<(String, String)>, &[u8])> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let mut lines = head.lines();
    let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    Some((status, headers, &raw[end + 4..]))
}

/// A chunked body put back together.
pub fn dechunk(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = String::from_utf8_lossy(&rest[..eol]);
        let Ok(n) = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16) else { break };
        let data = &rest[eol + 2..];
        if n == 0 || data.len() < n {
            break;
        }
        out.extend_from_slice(&data[..n]);
        rest = data[n..].strip_prefix(b"\r\n").unwrap_or(&data[n..]);
    }
    out
}

/// The value of a typert answer, or its error.
pub fn unwrap_answer(answer: &Value) -> Result<Value, CallError> {
    let result = answer.get("result").ok_or_else(|| CallError { code: "protocol".into(), message: format!("no result in {answer}") })?;
    if result.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(result.get("value").cloned().unwrap_or(Value::Null));
    }
    let e = result.get("error").cloned().unwrap_or(Value::Null);
    Err(CallError {
        code: e.get("code").and_then(Value::as_str).unwrap_or("error").to_string(),
        message: e.get("message").and_then(Value::as_str).unwrap_or("dsh refused the call").to_string(),
    })
}

/// A value some services wrap once more in their own `{ok, value}` (or `{ok:false, error}`).
pub fn inner(v: Value) -> Result<Value, CallError> {
    match v.get("ok").and_then(Value::as_bool) {
        Some(true) if v.get("value").is_some() => Ok(v["value"].clone()),
        Some(false) => Err(CallError {
            code: v.pointer("/error/code").and_then(Value::as_str).unwrap_or("error").to_string(),
            message: v.pointer("/error/message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| v["error"].to_string()),
        }),
        _ => Ok(v),
    }
}

/// A signed-in connection to one `dsh web`.
#[derive(Clone, Debug)]
pub struct Client {
    pub port: u16,
    cookie: String,
    next: Arc<AtomicU64>,
}

impl Client {
    /// Signs in with the URL dsh printed (`http://127.0.0.1:<port>/?token=…`): dsh answers the token
    /// with its cookie.
    pub fn sign_in(port: u16, url: &str) -> Result<Client, CallError> {
        let target = url.split_once(&format!("127.0.0.1:{port}")).map(|(_, t)| t).filter(|t| t.starts_with('/')).ok_or_else(|| io_err("not dsh's address"))?;
        let (status, headers, _) = http(port, "GET", target, &[], "", Duration::from_secs(10))?;
        let cookie = headers
            .iter()
            .find(|(k, _)| k == "set-cookie")
            .and_then(|(_, v)| v.split(';').next())
            .map(str::to_string)
            .ok_or_else(|| CallError { code: format!("http/{status}"), message: "dsh didn't sign this client in".into() })?;
        Ok(Client { port, cookie, next: Arc::new(AtomicU64::new(1)) })
    }

    /// A client that isn't signed in yet: dsh refuses its calls.
    pub(crate) fn unsigned(port: u16) -> Client {
        Client { port, cookie: String::new(), next: Arc::new(AtomicU64::new(1)) }
    }

    fn rpc_id(&self) -> String {
        format!("llm-panel-{}", self.next.fetch_add(1, Ordering::Relaxed))
    }

    /// Calls `method` (`service/method`) with `args`, waiting at most `timeout` for the answer.
    pub fn call(&self, method: &str, args: Value, timeout: Duration) -> Result<Value, CallError> {
        let body = json!({"type": "client-request", "rpcId": self.rpc_id(), "method": method, "payload": {"args": args}}).to_string();
        let origin = format!("http://127.0.0.1:{}", self.port);
        let (status, _, raw) = http(
            self.port,
            "POST",
            &format!("/api/{method}"),
            &[("Content-Type", "application/json"), ("Cookie", &self.cookie), ("Origin", &origin)],
            &body,
            timeout,
        )?;
        let answer: Value = serde_json::from_slice(&raw).map_err(|_| CallError {
            code: format!("http/{status}"),
            message: String::from_utf8_lossy(&raw[..raw.len().min(200)]).into_owned(),
        })?;
        unwrap_answer(&answer)
    }

    /// Opens the stream multiplexer (`/api/remote.mux`).
    pub fn mux(&self) -> Result<Mux, CallError> {
        Mux::connect(self.port, &self.cookie)
    }
}

/// The calls the Code screen makes (argument shapes as dsh's own page sends them).
impl Client {
    fn request(&self, method: &str, request: Value) -> Result<Value, CallError> {
        self.call(method, json!({"request": request}), Duration::from_secs(30)).and_then(inner)
    }

    /// The project folder as dsh's workspace (dsh hands back the one there is); its id.
    pub fn workspace(&self, folder: &std::path::Path) -> Result<String, CallError> {
        let v = self.request("workspace/create", json!({"path": folder.to_string_lossy()}))?;
        id_at(&v, "/workspace/workspaceId")
    }

    /// A new session in a workspace; its id.
    pub fn new_session(&self, workspace: &str) -> Result<String, CallError> {
        let v = self.request("session/create", json!({"workspaceId": workspace}))?;
        id_at(&v, "/sessionId")
    }

    /// Sends a message (`steer`: into the running turn).
    pub fn prompt(&self, session: &str, text: &str, steer: bool) -> Result<Value, CallError> {
        let id = format!("llm-panel-{}", self.next.fetch_add(1, Ordering::Relaxed));
        self.request(
            "session/prompt",
            json!({"requestId": id, "sessionId": session, "mode": if steer { "steer" } else { "queue" }, "content": [{"type": "text", "text": text}]}),
        )
    }

    /// Stops the session's turn.
    pub fn cancel(&self, session: &str) -> Result<Value, CallError> {
        self.request("session/cancel", json!({"sessionId": session}))
    }

    /// Makes a saved session live, as dsh's own page does when it opens one: `commands/execute`
    /// resolves the session's agent first (resuming it from its log, once, however many ask), and
    /// `/permission` with no preset only says which one is set. `permissionPresets/set` refuses a
    /// session dsh doesn't hold live, and `session/follow`'s `activate` only starts that in the
    /// background.
    pub fn resume(&self, session: &str) -> Result<(), CallError> {
        let v = self.call("commands/execute", json!({"agentId": session, "line": "/permission", "submittedAttachments": []}), Duration::from_secs(30)).and_then(inner)?;
        match v.pointer("/result/kind").and_then(Value::as_str) {
            Some("error") => Err(CallError { code: "session/resume".into(), message: v.pointer("/result/text").and_then(Value::as_str).unwrap_or("DeepSeek Harness refused").to_string() }),
            _ => Ok(()),
        }
    }

    /// The session's permission preset: `read-only`, `workspace-write` or `danger-full-access`.
    pub fn set_preset(&self, session: &str, preset: &str) -> Result<Value, CallError> {
        self.request("permissionPresets/set", json!({"sessionId": session, "preset": preset}))
    }

    /// Waits up to `timeout_ms` for the session to have news (`reason`: idle, input-required or
    /// timeout).
    pub fn wait(&self, session: &str, timeout_ms: u64) -> Result<Value, CallError> {
        self.call("session/wait", json!({"request": {"sessionId": session, "timeoutMs": timeout_ms}}), Duration::from_millis(timeout_ms + 15_000)).and_then(inner)
    }

    /// Stops a job on the user's behalf.
    pub fn kill_job(&self, session: &str, job: &str) -> Result<Value, CallError> {
        self.request("job/kill", json!({"sessionId": session, "jobId": job}))
    }

    /// Closes a terminal (the agent's session is the terminal's agent).
    pub fn close_terminal(&self, session: &str, terminal: &str) -> Result<Value, CallError> {
        self.call("terminal/close", json!({"agentId": session, "id": terminal}), Duration::from_secs(10))
    }
}

fn id_at(v: &Value, at: &str) -> Result<String, CallError> {
    v.pointer(at).and_then(Value::as_str).map(str::to_string).ok_or_else(|| CallError { code: "protocol".into(), message: format!("no id in {v}") })
}

/// What a stream sends.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamMsg {
    Item(Value),
    Error(CallError),
    End,
}

/// Where a stream's messages go: false once nobody wants them (the stream is dropped).
type Sink = Box<dyn Fn(StreamMsg) -> bool + Send>;

/// One WebSocket to dsh carrying any number of streams. Dropping it closes the socket; every
/// stream still open then gets an error.
pub struct Mux {
    writer: Arc<Mutex<TcpStream>>,
    streams: Arc<Mutex<HashMap<String, Sink>>>,
    next: AtomicU64,
    closed: Arc<AtomicBool>,
}

impl Mux {
    fn connect(port: u16, cookie: &str) -> Result<Mux, CallError> {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(io_err)?;
        s.set_read_timeout(Some(Duration::from_secs(10))).map_err(io_err)?;
        let key = base64_key();
        let req = format!(
            "GET /api/remote.mux HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nOrigin: http://127.0.0.1:{port}\r\nCookie: {cookie}\r\n\r\n"
        );
        s.write_all(req.as_bytes()).map_err(io_err)?;
        // the answer's head, byte by byte so nothing after it is taken
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if s.read(&mut b).map_err(io_err)? == 0 || head.len() > 16 * 1024 {
                return Err(io_err("dsh closed the stream socket"));
            }
            head.push(b[0]);
        }
        let status = split_head(&head).map(|(st, _, _)| st).unwrap_or(0);
        if status != 101 {
            return Err(CallError { code: format!("http/{status}"), message: "dsh refused the stream socket".into() });
        }
        // short reads, so the reader thread sees Stop and Windows (where shutting a socket down
        // doesn't wake a blocked read) behaves the same
        s.set_read_timeout(Some(Duration::from_millis(250))).map_err(io_err)?;
        let reader = s.try_clone().map_err(io_err)?;
        let mux = Mux {
            writer: Arc::new(Mutex::new(s)),
            streams: Arc::new(Mutex::new(HashMap::new())),
            next: AtomicU64::new(1),
            closed: Arc::new(AtomicBool::new(false)),
        };
        let (writer, streams, closed) = (mux.writer.clone(), mux.streams.clone(), mux.closed.clone());
        std::thread::Builder::new()
            .name("dsh-mux".into())
            .spawn(move || read_loop(reader, writer, streams, closed))
            .map_err(io_err)?;
        Ok(mux)
    }

    /// The socket is gone (dsh stopped, or the connection broke).
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    /// Opens a stream of `endpoint` (`job/list`, `$events`, …) with `args`; its id and what it sends.
    pub fn open(&self, endpoint: &str, args: Value) -> Result<(String, Receiver<StreamMsg>), CallError> {
        let (tx, rx) = channel();
        let id = self.open_with(endpoint, args, move |m| tx.send(m).is_ok())?;
        Ok((id, rx))
    }

    /// Opens a stream whose messages go to `sink` (on the socket's reader thread: keep it short);
    /// its id.
    pub fn open_with(&self, endpoint: &str, args: Value, sink: impl Fn(StreamMsg) -> bool + Send + 'static) -> Result<String, CallError> {
        let id = format!("s{}", self.next.fetch_add(1, Ordering::Relaxed));
        self.streams.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), Box::new(sink));
        let msg = json!({"type": "open", "streamId": id, "endpoint": endpoint, "payload": {"args": args}});
        if let Err(e) = self.send(&msg.to_string()) {
            self.streams.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return Err(e);
        }
        Ok(id)
    }

    /// Ends a stream from this side.
    pub fn cancel(&self, id: &str) {
        self.streams.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        let _ = self.send(&json!({"type": "cancel", "streamId": id}).to_string());
    }

    fn send(&self, text: &str) -> Result<(), CallError> {
        if self.is_closed() {
            return Err(io_err("the stream socket is closed"));
        }
        let mut w = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        w.write_all(&frame(0x1, text.as_bytes())).map_err(io_err)
    }
}

impl Drop for Mux {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        let mut w = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let _ = w.write_all(&frame(0x8, &[0x03, 0xe8]));
        let _ = w.shutdown(std::net::Shutdown::Both);
    }
}

/// 16 random bytes in base64, for `Sec-WebSocket-Key`.
fn base64_key() -> String {
    use base64::Engine;
    let bytes: Vec<u8> = (0..16).map(|_| fastrand::u8(..)).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// One masked client frame (`opcode` 1 text, 8 close, 10 pong).
pub fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | opcode);
    let n = payload.len();
    if n < 126 {
        out.push(0x80 | n as u8);
    } else if n < 65536 {
        out.push(0x80 | 126);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(n as u64).to_be_bytes());
    }
    let mask = [fastrand::u8(..), fastrand::u8(..), fastrand::u8(..), fastrand::u8(..)];
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

/// One frame taken off the front of `buf`: (fin, opcode, payload, bytes used), or None while it
/// isn't all there.
pub fn parse_frame(buf: &[u8]) -> Option<(bool, u8, Vec<u8>, usize)> {
    if buf.len() < 2 {
        return None;
    }
    let (fin, opcode) = (buf[0] & 0x80 != 0, buf[0] & 0x0f);
    let masked = buf[1] & 0x80 != 0;
    let (len, mut at) = match buf[1] & 0x7f {
        126 => (u16::from_be_bytes(buf.get(2..4)?.try_into().ok()?) as usize, 4),
        127 => (u64::from_be_bytes(buf.get(2..10)?.try_into().ok()?) as usize, 10),
        n => (n as usize, 2),
    };
    let mask = if masked {
        let m: [u8; 4] = buf.get(at..at + 4)?.try_into().ok()?;
        at += 4;
        Some(m)
    } else {
        None
    };
    let data = buf.get(at..at.checked_add(len)?)?;
    let payload = match mask {
        Some(m) => data.iter().enumerate().map(|(i, b)| b ^ m[i % 4]).collect(),
        None => data.to_vec(),
    };
    Some((fin, opcode, payload, at + len))
}

fn read_loop(mut s: TcpStream, writer: Arc<Mutex<TcpStream>>, streams: Arc<Mutex<HashMap<String, Sink>>>, closed: Arc<AtomicBool>) {
    let mut buf: Vec<u8> = Vec::new();
    let mut message: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    'read: while !closed.load(Ordering::Relaxed) {
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => continue,
            Err(_) => break,
        }
        while let Some((fin, opcode, payload, used)) = parse_frame(&buf) {
            buf.drain(..used);
            match opcode {
                0x0 | 0x1 | 0x2 => {
                    message.extend_from_slice(&payload);
                    if fin {
                        dispatch(&std::mem::take(&mut message), &streams);
                    }
                }
                0x8 => break 'read,
                0x9 => {
                    let _ = writer.lock().unwrap_or_else(|e| e.into_inner()).write_all(&frame(0xA, &payload));
                }
                _ => {}
            }
        }
    }
    closed.store(true, Ordering::Relaxed);
    // every stream still open hears that it ended
    let gone: Vec<Sink> = streams.lock().unwrap_or_else(|e| e.into_inner()).drain().map(|(_, s)| s).collect();
    for sink in gone {
        sink(StreamMsg::Error(io_err("the stream socket closed")));
    }
}

fn dispatch(text: &[u8], streams: &Mutex<HashMap<String, Sink>>) {
    let Ok(v) = serde_json::from_slice::<Value>(text) else { return };
    let Some(id) = v.get("streamId").and_then(Value::as_str) else { return };
    let msg = match v.get("type").and_then(Value::as_str) {
        Some("item") => StreamMsg::Item(v.get("value").cloned().unwrap_or(Value::Null)),
        Some("error") => StreamMsg::Error(CallError {
            code: v.pointer("/error/code").and_then(Value::as_str).unwrap_or("error").to_string(),
            message: v.pointer("/error/message").and_then(Value::as_str).unwrap_or("the stream failed").to_string(),
        }),
        Some("end") => StreamMsg::End,
        _ => return,
    };
    let done = !matches!(msg, StreamMsg::Item(_));
    // the sink runs outside the lock: it may open or cancel streams itself
    let Some(sink) = streams.lock().unwrap_or_else(|e| e.into_inner()).remove(id) else { return };
    if sink(msg) && !done {
        streams.lock().unwrap_or_else(|e| e.into_inner()).entry(id.to_string()).or_insert(sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_go_out_masked_and_come_back_whole() {
        let text = "x".repeat(300);
        let f = frame(0x1, text.as_bytes());
        assert_eq!(f[0], 0x81);
        assert_eq!(f[1], 0x80 | 126);
        let (fin, op, payload, used) = parse_frame(&f).unwrap();
        assert!(fin);
        assert_eq!((op, used), (1, f.len()));
        assert_eq!(payload, text.as_bytes());
        // a server frame (unmasked), short and split across reads
        let server = [0x81u8, 3, b'a', b'b', b'c'];
        assert!(parse_frame(&server[..4]).is_none());
        assert_eq!(parse_frame(&server).unwrap().2, b"abc");
        let big = vec![7u8; 70_000];
        assert_eq!(parse_frame(&frame(0x2, &big)).unwrap().2.len(), 70_000);
    }

    #[test]
    fn answers_are_unwrapped_and_errors_kept() {
        let ok = json!({"type": "server-response", "result": {"ok": true, "value": {"accepted": true}}});
        assert_eq!(unwrap_answer(&ok).unwrap(), json!({"accepted": true}));
        let bad = json!({"result": {"ok": false, "error": {"code": "gateway/arguments-invalid", "message": "missing \"request\""}}});
        let e = unwrap_answer(&bad).unwrap_err();
        assert_eq!(e.code, "gateway/arguments-invalid");
        assert_eq!(inner(json!({"ok": true, "value": {"items": []}})).unwrap(), json!({"items": []}));
        assert!(inner(json!({"ok": false, "error": {"code": "x", "message": "no"}})).is_err());
        assert_eq!(inner(json!([1, 2])).unwrap(), json!([1, 2]));
    }

    #[test]
    fn chunked_bodies_are_put_back_together() {
        assert_eq!(dechunk(b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n"), b"abcde");
        let (st, h, rest) = split_head(b"HTTP/1.1 303 See Other\r\nSet-Cookie: a=b; HttpOnly\r\n\r\nxy").unwrap();
        assert_eq!(st, 303);
        assert_eq!(h[0], ("set-cookie".to_string(), "a=b; HttpOnly".to_string()));
        assert_eq!(rest, b"xy");
    }

    #[test]
    fn stream_messages_reach_their_stream_and_end_it() {
        let streams: Mutex<HashMap<String, Sink>> = Mutex::new(HashMap::new());
        let (tx, rx) = channel();
        streams.lock().unwrap().insert("s1".to_string(), Box::new(move |m| tx.send(m).is_ok()));
        dispatch(br#"{"type":"item","streamId":"s1","value":{"type":"rows","jobs":[]}}"#, &streams);
        dispatch(br#"{"type":"item","streamId":"s9","value":1}"#, &streams);
        dispatch(br#"{"type":"end","streamId":"s1"}"#, &streams);
        assert_eq!(rx.recv().unwrap(), StreamMsg::Item(json!({"type": "rows", "jobs": []})));
        assert_eq!(rx.recv().unwrap(), StreamMsg::End);
        assert!(streams.lock().unwrap().is_empty());
    }
}
