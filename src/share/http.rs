//! The little HTTP the forwarder needs, strict where being lax could let a request mean one thing
//! here and another to the model server: one request per connection, its head and body read with
//! limits and deadlines, and passed on written anew ([`super::serve`]).
use serde_json::{Value, json};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub const HEAD_MOST: usize = 32 << 10;
/// One request's body: a long conversation with pictures.
pub const BODY_MOST: usize = 64 << 20;
/// All bodies in memory at once.
const ROOM: usize = 256 << 20;
/// A body that stops arriving for this long, or takes longer than this in all, is given up.
const BODY_PAUSE: Duration = Duration::from_secs(30);
const BODY_TIME: Duration = Duration::from_secs(600);

/// A refusal: the status, and why in words.
#[derive(Debug, PartialEq)]
pub struct Refusal(pub u16, pub String);

fn no<T>(status: u16, why: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal(status, why.into()))
}

#[derive(Debug, Default)]
pub struct Head {
    pub method: String,
    /// The path, without a query or a slash at its end.
    pub path: String,
    /// HTTP/1.1 (else 1.0).
    pub v11: bool,
    headers: Vec<(String, String)>,
}

impl Head {
    /// A header's value (the first one's); `name` in small letters.
    pub fn get<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        self.all(name).next()
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.headers.iter().filter(move |(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Every key the request gives, the way OpenAI's clients do and the way Anthropic's do (some
    /// send both, one of them made up).
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        let bearer = self.all("authorization").filter_map(|v| v.split_once(' ')).filter(|(s, _)| s.eq_ignore_ascii_case("bearer")).map(|(_, k)| k.trim());
        bearer.chain(self.all("x-api-key"))
    }

    /// The headers that go on to the model server: what the model API uses, and nothing that says who
    /// or where the client is, or carries the key.
    pub fn passed(&self) -> impl Iterator<Item = (&str, &str)> {
        const NAMES: [&str; 4] = ["content-type", "accept", "user-agent", "x-client-request-id"];
        // (`x-…session…`: which conversation a request belongs to, by several programs' names)
        const STARTS: [&str; 7] = ["anthropic-", "openai-", "x-session-", "x-opencode-session", "x-claude-code-session", "x-grok-", "x-llm-flow-id"];
        self.headers.iter().map(|(n, v)| (n.as_str(), v.as_str())).filter(|(n, _)| NAMES.contains(n) || STARTS.iter().any(|s| n.starts_with(s)))
    }
}

fn token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// The head of a request, whole and without the empty line at its end.
pub fn parse_head(text: &[u8]) -> Result<Head, Refusal> {
    let bad = || Refusal(400, "This isn't a request LocalLM can read.".into());
    let text = std::str::from_utf8(text).map_err(|_| bad())?;
    let mut lines = text.split("\r\n");
    let first: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
    let [method, target, version] = first[..] else { return Err(bad()) };
    if !token(method) || !target.starts_with('/') || !target.bytes().all(|b| b.is_ascii_graphic()) || !["HTTP/1.1", "HTTP/1.0"].contains(&version) {
        return Err(bad());
    }
    let mut h = Head { method: method.into(), path: target.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').into(), v11: version == "HTTP/1.1", headers: Vec::new() };
    for l in lines {
        // (no folded lines, no space before the colon, no stray line ends)
        let (name, value) = l.split_once(':').ok_or_else(bad)?;
        if !token(name) || value.chars().any(|c| c.is_control() && c != '\t') || h.headers.len() >= 100 {
            return Err(bad());
        }
        h.headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
    }
    Ok(h)
}

/// Reads with a deadline of its own beside the pause allowed between two pieces.
pub struct Reader<'a> {
    s: &'a TcpStream,
    /// Read, not yet used.
    buf: Vec<u8>,
    until: Instant,
    pause: Duration,
}

impl<'a> Reader<'a> {
    pub fn new(s: &'a TcpStream, time: Duration) -> Self {
        Reader { s, buf: Vec::new(), until: Instant::now() + time, pause: time }
    }

    /// More bytes into `buf`; an error when none come.
    fn more(&mut self) -> std::io::Result<()> {
        let left = self.until.saturating_duration_since(Instant::now()).min(self.pause);
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.s.set_read_timeout(Some(left))?;
        let mut b = [0u8; 16 << 10];
        loop {
            match self.s.read(&mut b) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => {
                    self.buf.extend_from_slice(&b[..n]);
                    return Ok(());
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// Up to `end`, which is left out; `None` when it's longer than `most`.
    fn upto(&mut self, end: &[u8], most: usize) -> std::io::Result<Option<Vec<u8>>> {
        let mut from = 0;
        loop {
            if let Some(i) = self.buf[from..].windows(end.len()).position(|w| w == end) {
                let mut head: Vec<u8> = self.buf.drain(..from + i + end.len()).collect();
                head.truncate(from + i);
                return Ok((head.len() <= most).then_some(head));
            }
            if self.buf.len() > most {
                return Ok(None);
            }
            from = self.buf.len().saturating_sub(end.len() - 1);
            self.more()?;
        }
    }

    /// The request's head. `Ok(None)`: the client went, or said nothing in time; nobody to answer.
    pub fn head(&mut self) -> Result<Option<Head>, Refusal> {
        match self.upto(b"\r\n\r\n", HEAD_MOST) {
            Ok(Some(h)) => parse_head(&h).map(Some),
            Ok(None) => no(431, "The request's headers are too large."),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof || self.buf.is_empty() => Ok(None),
            Err(_) => no(408, "The request stopped arriving."),
        }
    }

    /// The request's body, by its length or in chunks.
    pub fn body(&mut self, h: &Head) -> Result<Body, Refusal> {
        (self.until, self.pause) = (Instant::now() + BODY_TIME, BODY_PAUSE);
        let lengths: Vec<&str> = h.all("content-length").collect();
        let coded: Vec<&str> = h.all("transfer-encoding").collect();
        let large = || Refusal(413, format!("The request is larger than {} MB.", BODY_MOST >> 20));
        let mut out = Body { bytes: Vec::new(), held: 0 };
        let chunked = match (&lengths[..], &coded[..]) {
            ([], []) => return Ok(out),
            ([_], []) => false,
            ([], [c]) if c.eq_ignore_ascii_case("chunked") => true,
            _ => return no(400, "The request says its length in more than one way."),
        };
        if !chunked {
            let n = lengths[0];
            if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                return no(400, "The request's length isn't a number.");
            }
            let n = n.parse::<usize>().ok().filter(|n| *n <= BODY_MOST).ok_or_else(large)?;
            out.hold(n)?;
            self.go_on(h)?;
            self.take(n, &mut out.bytes)?;
            return Ok(out);
        }
        self.go_on(h)?;
        let broken = |_| Refusal(400, "The request stopped arriving.".into());
        loop {
            let line = self.upto(b"\r\n", 1024).map_err(broken)?.unwrap_or_default();
            let size = std::str::from_utf8(&line).ok().and_then(|l| l.split(';').next()).map(str::trim_end).unwrap_or_default();
            if size.is_empty() || size.len() > 8 || !size.bytes().all(|b| b.is_ascii_hexdigit()) {
                return no(400, "The request's chunks can't be read.");
            }
            let n = usize::from_str_radix(size, 16).unwrap_or(usize::MAX);
            if n == 0 {
                // lines after the last chunk are dropped
                for _ in 0..64 {
                    match self.upto(b"\r\n", 8192).map_err(broken)? {
                        Some(l) if l.is_empty() => return Ok(out),
                        Some(_) => {}
                        None => break,
                    }
                }
                return no(400, "The request's chunks can't be read.");
            }
            if n > BODY_MOST - out.bytes.len() {
                return Err(large());
            }
            out.hold(n)?;
            self.take(n, &mut out.bytes)?;
            let mut end = Vec::new();
            self.take(2, &mut end)?;
            if end != b"\r\n" {
                return no(400, "The request's chunks can't be read.");
            }
        }
    }

    /// Tells a client that waits for it to send the body (curl, with a large one).
    fn go_on(&self, h: &Head) -> Result<(), Refusal> {
        if h.v11 && self.buf.is_empty() && h.get("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue")) {
            let mut s = self.s;
            s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").map_err(|_| Refusal(400, String::new()))?;
        }
        Ok(())
    }

    fn take(&mut self, n: usize, out: &mut Vec<u8>) -> Result<(), Refusal> {
        let mut left = n;
        loop {
            let k = left.min(self.buf.len());
            out.extend(self.buf.drain(..k));
            left -= k;
            if left == 0 {
                return Ok(());
            }
            self.more().map_err(|e| Refusal(if e.kind() == ErrorKind::UnexpectedEof { 400 } else { 408 }, "The request stopped arriving.".into()))?;
        }
    }
}

/// A body in memory, and the share of [`ROOM`] it takes until it goes.
#[derive(Debug)]
pub struct Body {
    pub bytes: Vec<u8>,
    held: usize,
}

static HELD: AtomicUsize = AtomicUsize::new(0);

impl Body {
    fn hold(&mut self, n: usize) -> Result<(), Refusal> {
        if HELD.fetch_add(n, Ordering::Relaxed) + n > ROOM {
            HELD.fetch_sub(n, Ordering::Relaxed);
            return no(503, "Too many large requests at once. Try again in a moment.");
        }
        self.held += n;
        Ok(())
    }
}

impl Drop for Body {
    fn drop(&mut self) {
        HELD.fetch_sub(self.held, Ordering::Relaxed);
    }
}

/// Whether the client went away. Anything it sends after its request is dropped.
pub fn gone(mut s: &TcpStream) -> bool {
    let mut b = [0u8; 1024];
    if s.set_read_timeout(Some(Duration::from_millis(1))).is_err() {
        return true;
    }
    match s.read(&mut b) {
        Ok(n) => n == 0,
        Err(e) => !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted),
    }
}

/// Whether a request names a picture, a film or a file by an address or a path instead of bringing
/// it along: the model server would open it on this computer, for someone on another one.
/// Basalt refuses that itself for a forwarded request; llama.cpp fetches it.
pub fn fetches(body: &Value) -> bool {
    fn from_elsewhere(v: &Value) -> bool {
        match v {
            Value::String(s) => !s.is_empty() && !s.trim_start().get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")),
            Value::Object(o) => ["url", "path"].iter().any(|k| o.get(*k).is_some_and(from_elsewhere)),
            _ => false,
        }
    }
    fn look(v: &Value) -> bool {
        match v {
            Value::Array(a) => a.iter().any(look),
            Value::Object(o) => {
                let is = |t: &str| o.get("type").is_some_and(|k| k == t);
                o.iter().any(|(k, v)| match k.as_str() {
                    // what the model gave a tool of the client's is only text here
                    "input" | "arguments" if is("tool_use") => false,
                    "image_url" | "video_url" | "audio_url" | "file_url" | "input_video" | "image" | "video" => from_elsewhere(v),
                    // (a search result's is a line of text)
                    "source" if v.is_object() || is("image") || is("video") => from_elsewhere(v) || look(v),
                    _ => look(v),
                })
            }
            _ => false,
        }
    }
    ["messages", "input", "system", "prompt"].iter().any(|k| look(&body[*k]))
}

/// An error in the form of the API that was asked: Anthropic's, else OpenAI's.
pub fn error_body(path: &str, status: u16, why: &str) -> Value {
    let kind = match status {
        401 => "authentication_error",
        404 if path.starts_with("/v1/messages") => "not_found_error",
        413 if path.starts_with("/v1/messages") => "request_too_large",
        400..500 => "invalid_request_error",
        _ if path.starts_with("/v1/messages") => "api_error",
        _ => "server_error",
    };
    if path.starts_with("/v1/messages") {
        return json!({"type": "error", "error": {"type": kind, "message": why}});
    }
    let code = match status {
        401 => json!("invalid_api_key"),
        503 => json!("model_not_ready"),
        _ => Value::Null,
    };
    json!({"error": {"message": why, "type": kind, "param": null, "code": code}})
}

pub fn answer(mut s: &TcpStream, status: u16, body: &Value) -> std::io::Result<()> {
    let name = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Content Too Large",
        431 => "Request Header Fields Too Large",
        502 => "Bad Gateway",
        _ => "Service Unavailable",
    };
    let body = body.to_string();
    // (OpenAI's and Anthropic's clients try a failed request again by themselves unless told not to)
    let retry = if status == 200 { "" } else { "X-Should-Retry: false\r\n" };
    let head = format!("HTTP/1.1 {status} {name}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{retry}Connection: close\r\n\r\n", body.len());
    s.write_all(&[head.as_bytes(), body.as_bytes()].concat())?;
    s.shutdown(Shutdown::Write)?;
    // what the client still sends is read for a moment: closed with some of it unread, the
    // connection is reset and the answer may be lost
    let (t0, mut had, mut b) = (Instant::now(), 0, [0u8; 16 << 10]);
    s.set_read_timeout(Some(Duration::from_millis(500)))?;
    while t0.elapsed() < Duration::from_secs(2) && had < 4 << 20 {
        match s.read(&mut b) {
            Ok(n) if n > 0 => had += n,
            _ => break,
        }
    }
    Ok(())
}

/// The model server's answer, up to its body: what to send on, and how its end is told.
pub struct Reply {
    pub status: u16,
    pub head: String,
    /// The end of the answer is the end of the connection: it's passed on in chunks, so that a
    /// client can tell an answer that ended from one that was cut off.
    pub chunk: bool,
    /// A stream of events, which says itself when it's over.
    pub events: bool,
}

/// Reads the head of the model server's answer out of `buf` once it's whole; what follows it stays.
pub fn reply_head(buf: &mut Vec<u8>, v11: bool) -> Result<Option<Reply>, ()> {
    let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") else { return if buf.len() > 64 << 10 { Err(()) } else { Ok(None) } };
    let text: Vec<u8> = buf.drain(..i + 4).collect();
    let text = String::from_utf8_lossy(&text[..i]).into_owned();
    let mut lines = text.split("\r\n");
    let (_, status) = lines.next().unwrap_or_default().split_once(' ').ok_or(())?;
    let mut r = Reply { status: status.get(..3).and_then(|s| s.parse().ok()).unwrap_or(0), head: format!("HTTP/1.1 {status}\r\n"), chunk: v11, events: false };
    for l in lines {
        let Some((n, v)) = l.split_once(':') else { continue };
        let (n, v) = (n.to_ascii_lowercase(), v.trim());
        match n.as_str() {
            "content-length" | "transfer-encoding" => r.chunk = false,
            "content-type" => r.events = v.to_ascii_lowercase().starts_with("text/event-stream"),
            "content-encoding" | "retry-after" | "cache-control" | "allow" | "x-should-retry" => {}
            _ if n.starts_with("x-request-id") || n.starts_with("request-id") || n.starts_with("openai-") || n.starts_with("anthropic-") => {}
            _ => continue,
        }
        r.head.push_str(&format!("{n}: {v}\r\n"));
    }
    if r.chunk {
        r.head.push_str("transfer-encoding: chunked\r\n");
    }
    r.head.push_str("connection: close\r\n\r\n");
    Ok(Some(r))
}

/// Whether a stream of events ended the way its API ends one; `tail` is its last piece.
pub fn events_ended(tail: &[u8]) -> bool {
    let t = String::from_utf8_lossy(tail);
    ["[DONE]", "message_stop", "response.completed", "response.failed", "response.incomplete", "event: error"].iter().any(|m| t.contains(m))
}
