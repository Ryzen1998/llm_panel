//! One connection from another device: its request read and checked, the model waited for, the
//! request passed on and the answer passed back as it comes.
use super::http::{self, Refusal};
use super::{AFTER_STOP, Model, Share, key};
use crate::glimmer::{self, Preset};
use crate::pictures::{self, Fit};
use crate::platform;
use crate::server::Status;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// How long a client has to send its request's head.
const HEAD_TIME: Duration = Duration::from_secs(10);
/// A client that takes nothing for this long is given up.
const SLOW: Duration = Duration::from_secs(30);
/// How often a wait looks whether the client is still there.
const BEAT: Duration = Duration::from_millis(250);
/// The longest a request waits for the model to load.
const LOAD: Duration = Duration::from_secs(600);
/// The longest a request's pictures are worked on. (Those done are kept for the next try.)
const SHRINK: Duration = Duration::from_secs(60);

/// The model API's paths that are passed on (POST), as the model server gets them: whatever a client
/// writes, only one of these goes on.
const PASSED: [&str; 7] = ["/v1/chat/completions", "/v1/completions", "/v1/responses", "/v1/messages", "/v1/messages/count_tokens", "/tokenize", "/detokenize"];

/// Those of them Glimmer's engine has.
const GLIMMERS: [&str; 2] = ["/v1/chat/completions", "/v1/completions"];

#[derive(Debug, PartialEq)]
enum Route {
    /// The list of models, or one of them.
    Models(Option<String>),
    Pass(&'static str),
}

fn route(method: &str, path: &str) -> Result<Route, Refusal> {
    // (Anthropic's clients add /v1 themselves, to an address that may end in it already)
    let path = if path.starts_with("/v1/v1/") { &path[3..] } else { path };
    let id = path.strip_prefix("/v1/models/").filter(|i| i.len() <= 200 && i.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b)));
    let (r, wants) = if path == "/v1/models" {
        (Route::Models(None), "GET")
    } else if let Some(id) = id {
        (Route::Models(Some(id.into())), "GET")
    } else if let Some(p) = PASSED.iter().find(|p| **p == path) {
        (Route::Pass(p), "POST")
    } else {
        return Err(Refusal(404, "LocalLM passes on only the model API. The address ends in /v1 for OpenAI's clients, and goes without it for Anthropic's.".into()));
    };
    if method == wants { Ok(r) } else { Err(Refusal(405, format!("{path} takes {wants}."))) }
}

/// Why a request ends without an answer from the model.
enum End {
    Refused(Refusal),
    /// The client went, or was cut off: nobody to tell.
    Gone,
}

impl From<Refusal> for End {
    fn from(r: Refusal) -> End {
        End::Refused(r)
    }
}

impl From<std::io::Error> for End {
    fn from(_: std::io::Error) -> End {
        End::Gone
    }
}

pub fn connection(share: &Share, id: u64, sock: &TcpStream, peer: IpAddr) {
    let _ = sock.set_nodelay(true);
    let _ = sock.set_write_timeout(Some(SLOW));
    platform::net::watch_peer(sock);
    let mut path = String::new();
    if let Err(End::Refused(Refusal(status, why))) = request(share, id, sock, peer, &mut path) {
        let _ = http::answer(sock, status, &http::error_body(&path, status, &why));
    }
    let _ = sock.shutdown(std::net::Shutdown::Both);
}

fn request(share: &Share, id: u64, sock: &TcpStream, peer: IpAddr, path: &mut String) -> Result<(), End> {
    let mut r = http::Reader::new(sock, HEAD_TIME);
    let Some(head) = r.head()? else { return Err(End::Gone) };
    *path = head.path.strip_prefix("/v1").filter(|p| p.starts_with("/v1/")).unwrap_or(&head.path).to_string();
    // the key first, whatever is asked for
    let good = {
        let s = share.state();
        s.key.as_ref().is_some_and(|k| head.keys().fold(false, |ok, g| ok | key::matches(g, k)))
    };
    if !good {
        return Err(Refusal(401, "The key is missing or wrong. It's in LocalLM on the computer with the model: Settings, Model, Use from my other devices.".into()).into());
    }
    let route = route(&head.method, path)?;
    // (only what its engine has: another protocol would end there with a bare "not found")
    let for_glimmer = share.state().model.glimmer;
    if for_glimmer && matches!(route, Route::Pass(p) if !GLIMMERS.contains(&p)) {
        return Err(Refusal(404, "Glimmer takes only OpenAI's chat completions and completions. Choose the other model in LocalLM for this program.".into()).into());
    }
    let target = match route {
        Route::Models(which) => {
            // asked for often and by themselves, by some programs: it neither starts the model nor
            // counts as using it
            let m = share.state().model.clone();
            if which.as_ref().is_some_and(|w| *w != m.id) {
                return Err(Refusal(404, "There's no model of that name here.".into()).into());
            }
            let said = if m.status == Status::Ready { engines_list(&m) } else { None };
            return Ok(http::answer(sock, 200, &models(&m, said, which.is_some()))?);
        }
        Route::Pass(p) => p,
    };
    let _using = share.begin(id, peer).ok_or(End::Gone)?;
    let mut body = r.body(&head)?;
    // (read here too, so nothing the server would read another way gets past the look)
    let v: Value = serde_json::from_slice(&body.bytes).map_err(|_| Refusal(400, "The request isn't JSON.".into()))?;
    if http::fetches(&v) {
        return Err(Refusal(400, "Pictures and files must come in the request itself, as data: addresses. The computer with the model doesn't open addresses or paths for other devices.".into()).into());
    }
    wait_ready(share, id, sock)?;
    let (port, preset) = {
        let s = share.state();
        (s.model.port, s.model.pictures)
    };
    // (only a request with pictures: what's told if one doesn't fit all the same)
    let preset = preset.filter(|_| pictures::of(messages(&v)).next().is_some());
    if let Some(p) = preset
        && let Some(b) = smaller(share, id, sock, &body.bytes, &v, p)?
    {
        body.bytes = b;
    }
    drop(v);
    let room = preset.map(|p| (p, glimmer::log_end()));
    let mut up = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(3)).map_err(|_| Refusal(502, "The model server didn't answer.".into()))?;
    let _ = up.set_nodelay(true);
    up.set_write_timeout(Some(Duration::from_secs(60)))?;
    let version = if head.v11 { "1.1" } else { "1.0" };
    // X-Forwarded-For also tells Basalt that this didn't come from a program of this computer, which
    // it would trust with local files (its `security.remote_reason`)
    let mut out = format!("POST {target} HTTP/{version}\r\nHost: 127.0.0.1:{port}\r\nX-Forwarded-For: {peer}\r\nConnection: close\r\n");
    // Glimmer's own key takes the place of the one the device sent, and is read now
    if for_glimmer {
        let k = glimmer::key().ok_or_else(|| Refusal(503, "Glimmer's key can't be read on the computer with the model.".into()))?;
        out.push_str(&format!("Authorization: Bearer {k}\r\n"));
    }
    for (n, v) in head.passed() {
        out.push_str(&format!("{n}: {v}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\n\r\n", body.bytes.len()));
    let lost = || Refusal(502, "The model server stopped before it answered.".into());
    up.write_all(out.as_bytes()).map_err(|_| lost())?;
    up.write_all(&body.bytes).map_err(|_| lost())?;
    relay(share, id, sock, &mut up, head.v11, room)
}

fn messages(v: &Value) -> &[Value] {
    v["messages"].as_array().map(Vec::as_slice).unwrap_or_default()
}

/// The request's text with its pictures made small enough for Glimmer; `None` when they are.
fn smaller(share: &Share, id: u64, sock: &TcpStream, text: &[u8], v: &Value, preset: Preset) -> Result<Option<Vec<u8>>, End> {
    let t0 = Instant::now();
    let mut by = HashMap::new();
    for url in pictures::of(messages(v)) {
        if by.contains_key(url) {
            continue;
        }
        if http::gone(sock) || !share.open(id) {
            return Err(End::Gone);
        }
        if t0.elapsed() > SHRINK {
            return Err(Refusal(503, "The pictures take too long to make smaller. Try again, or send fewer.".into()).into());
        }
        match pictures::fit(url, preset.picture_blocks()) {
            Fit::AsItIs => {}
            Fit::Smaller(s) => drop(by.insert(url, s)),
            Fit::TooLarge(w, h) => {
                return Err(Refusal(400, format!("This picture is too large: {w} x {h} pixels. The most is {} megapixels.", pictures::PIXELS_MOST >> 20)).into());
            }
        }
    }
    Ok((!by.is_empty()).then(|| pictures::exchange(text, &by)))
}

/// What the model server itself says of its models. `None` when it doesn't say it in time (Glimmer's
/// answers nobody while it reads a long prompt) or in a way that can be read.
fn engines_list(m: &Model) -> Option<Value> {
    let key = if m.glimmer { Some(glimmer::key()?) } else { None };
    let (_, body) = crate::server::http_get_with(m.port, "/v1/models", key.as_deref()).filter(|(code, _)| *code == 200)?;
    serde_json::from_str(&body).ok()
}

/// The names a client may look for the context under: OpenRouter's and Basalt's, vLLM's (beside
/// `meta.n_ctx`, llama.cpp's).
const CONTEXT: [&str; 2] = ["context_length", "max_model_len"];

/// The list of models for another device, or its row alone: always one model, the one in use, under
/// the name LocalLM's own requests use. `said` is the model server's list, whose row is kept, with
/// what it leaves out filled in. (With one model loaded each engine takes any name in "model", so
/// the name is good whatever the server calls it.)
fn models(m: &Model, said: Option<Value>, alone: bool) -> Value {
    let theirs = said.as_ref().and_then(|v| {
        let rows = v["data"].as_array()?;
        let named = |r: &&Value| r["id"].as_str() == Some(m.id.as_str());
        rows.iter().find(named).or(rows.first().filter(|_| rows.len() == 1))?.as_object()
    });
    let mut row = theirs.cloned().unwrap_or_default();
    for (k, v) in [("object", json!("model")), ("created", json!(0)), ("owned_by", json!("local"))] {
        row.entry(k).or_insert(v);
    }
    row.insert("id".into(), json!(m.id));
    // (a 0 is a server that doesn't know it)
    let number = |v: Option<&Value>| v.and_then(Value::as_u64).filter(|n| *n > 0);
    let meta = |row: &serde_json::Map<String, Value>| number(row.get("meta").and_then(|v| v.get("n_ctx")));
    let ctx = CONTEXT.iter().find_map(|k| number(row.get(*k))).or_else(|| meta(&row)).or(m.ctx);
    for k in CONTEXT {
        if number(row.get(k)).is_none() {
            row.remove(k);
            row.extend(ctx.map(|n| (k.to_string(), json!(n))));
        }
    }
    if meta(&row).is_none() {
        let mut inner = row.remove("meta").and_then(|v| v.as_object().cloned()).unwrap_or_default();
        inner.remove("n_ctx");
        inner.extend(ctx.map(|n| ("n_ctx".to_string(), json!(n))));
        if !inner.is_empty() {
            row.insert("meta".into(), inner.into());
        }
    }
    let row = Value::Object(row);
    if alone {
        return row;
    }
    let mut list = json!({"object": "list", "data": [row]});
    // (Basalt gives the same list once more, by the name Codex reads it)
    if said.is_some_and(|v| v["models"].is_array() && v["models"] == v["data"]) {
        list["models"] = list["data"].clone();
    }
    list
}

/// Passes the answer back, each piece as it comes. The model server's connection closes when this
/// returns, whatever the reason, and with it the model stops writing.
///
/// `room`: the request has pictures for Glimmer, whose log ended there before it. One that didn't fit
/// on the card is told as a request that can't be answered: programs try a 500 again by themselves,
/// and each time it's the same.
fn relay(share: &Share, id: u64, mut sock: &TcpStream, up: &mut TcpStream, v11: bool, room: Option<(Preset, u64)>) -> Result<(), End> {
    let lost = || Refusal(502, "The model server stopped before it answered.".into());
    up.set_read_timeout(Some(BEAT))?;
    let mut b = vec![0u8; 32 << 10];
    let (mut early, mut reply): (Vec<u8>, Option<http::Reply>) = (Vec::new(), None);
    let mut tail: Vec<u8> = Vec::new();
    loop {
        let n = match up.read(&mut b) {
            Ok(n) => n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if http::gone(sock) || !share.open(id) {
                    return Err(End::Gone);
                }
                continue;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) if reply.is_none() => return Err(lost().into()),
            // cut off: so is the client, without the mark of an end
            Err(_) => return Err(End::Gone),
        };
        let mut out = Vec::new();
        let mut piece = &b[..n];
        if reply.is_none() {
            early.extend_from_slice(piece);
            let Some(r) = http::reply_head(&mut early, v11).map_err(|_| lost())? else {
                if n == 0 {
                    return Err(lost().into());
                }
                continue;
            };
            if let Some((p, from)) = room
                && r.status == 500
                && glimmer::picture_didnt_fit(from)
            {
                return Err(Refusal(400, p.no_room_for_picture()).into());
            }
            out.extend_from_slice(r.head.as_bytes());
            reply = Some(r);
            piece = &early;
        }
        let Some(r) = &reply else { continue };
        if r.events {
            tail.extend_from_slice(piece);
            tail.drain(..tail.len().saturating_sub(4096));
        }
        if !r.chunk {
            out.extend_from_slice(piece);
        } else if !piece.is_empty() {
            out.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
            out.extend_from_slice(piece);
            out.extend_from_slice(b"\r\n");
        }
        if n == 0 && r.chunk && (!r.events || http::events_ended(&tail)) {
            out.extend_from_slice(b"0\r\n\r\n");
        }
        sock.write_all(&out)?;
        if n == 0 {
            return Ok(());
        }
    }
}

/// Waits until the model can answer; starts it if that's what the user has set.
fn wait_ready(share: &Share, id: u64, sock: &TcpStream) -> Result<(), End> {
    let t0 = Instant::now();
    let mut asked: Option<Instant> = None;
    // since when it has been stopped by the user (a reload stops it for a moment too)
    let mut still: Option<Instant> = None;
    loop {
        {
            let mut s = share.state();
            if !s.conns.contains_key(&id) {
                return Err(End::Gone);
            }
            if let Some((_, why)) = s.failed.as_ref().filter(|(at, _)| asked.is_some_and(|a| *at >= a)) {
                return Err(Refusal(503, why.clone()).into());
            }
            match s.model.status {
                Status::Ready => return Ok(()),
                Status::Loading | Status::Stopping => still = None,
                Status::Stopped | Status::Crashed => {
                    if s.user_stop.is_some_and(|t| t.elapsed() < AFTER_STOP) {
                        if still.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) {
                            return Err(Refusal(503, "The model was just stopped in LocalLM. Start it there, or try again in a minute.".into()).into());
                        }
                    } else if !s.model.auto_start {
                        return Err(Refusal(503, "The model isn't running. Start it in LocalLM, or turn on \"Start the model when you send\" there.".into()).into());
                    } else if asked.is_none() {
                        asked = Some(Instant::now());
                        s.wanted = true;
                        share.0.repaint.request_repaint();
                    }
                }
            }
            if t0.elapsed() > LOAD {
                return Err(Refusal(503, "The model is taking too long to load.".into()).into());
            }
            let _ = share.0.changed.wait_timeout(s, BEAT);
        }
        if http::gone(sock) {
            return Err(End::Gone);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_model_api_passes() {
        for (m, p, want) in [
            ("POST", "/v1/chat/completions", Ok(Route::Pass("/v1/chat/completions"))),
            ("POST", "/v1/v1/messages", Ok(Route::Pass("/v1/messages"))),
            ("GET", "/v1/models", Ok(Route::Models(None))),
            ("GET", "/v1/models/qwen4-unbound", Ok(Route::Models(Some("qwen4-unbound".into())))),
            ("GET", "/v1/chat/completions", Err(405)),
            ("OPTIONS", "/v1/chat/completions", Err(405)),
            ("POST", "/v1/models", Err(405)),
        ] {
            assert_eq!(route(m, p).map_err(|r| r.0), want, "{m} {p}");
        }
        for p in ["", "/", "/api-monitor", "/status", "/metrics", "/health", "/props", "/slots", "/unload", "/load", "/sleep", "/v1/unload", "/v1/load", "/v1/vram", "/v1/trace", "/v1/cache/clear", "/v1/status", "/v1/answer_now", "/api/logs", "/api/monitor", "/web/app.js", "/v1/models/../unload", "/v1/models/..%2funload", "/v1//chat/completions", "/v1/chat/completions/../../unload", "/V1/chat/completions", "/models/load", "/lora-adapters", "/v1/files"] {
            for m in ["GET", "POST"] {
                assert_eq!(route(m, p).unwrap_err().0, 404, "{m} {p}");
            }
        }
    }
}
