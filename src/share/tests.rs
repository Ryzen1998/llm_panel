//! The forwarder end to end over loopback: a made-up model server on 127.0.0.1, and the model opened
//! on 127.0.0.5 in place of the Tailscale address.
use super::*;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};

const AT: &str = "127.0.0.5";

/// What reached the model server: each request's head and body; and how many answers it couldn't
/// finish because its client went.
#[derive(Default)]
struct Seen {
    requests: Mutex<Vec<(String, Vec<u8>)>>,
    /// The whole answer to a request for its list of models ("": it says nothing).
    list: Mutex<Option<String>>,
    left: AtomicUsize,
}

/// A model server, HTTP/1.0 with the end of the connection as the answer's end, as Basalt's.
fn upstream() -> (u16, Arc<Seen>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let seen = Arc::new(Seen::default());
    let s2 = seen.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let seen = s2.clone();
            std::thread::spawn(move || answer(s, &seen));
        }
    });
    (port, seen)
}

fn answer(mut s: TcpStream, seen: &Seen) {
    let mut r = http::Reader::new(&s, Duration::from_secs(5));
    let mut raw = Vec::new();
    // (the head as it came, by reading it apart from the parser)
    let mut b = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        match (&s).read(&mut b) {
            Ok(1) => raw.push(b[0]),
            _ => return,
        }
    }
    let head = http::parse_head(&raw[..raw.len() - 4]).unwrap_or_else(|_| panic!("a request LocalLM wrote is one"));
    let body = std::mem::take(&mut r.body(&head).unwrap().bytes);
    let text = String::from_utf8_lossy(&body).into_owned();
    seen.requests.lock().unwrap().push((String::from_utf8(raw).unwrap(), body));
    let list = seen.list.lock().unwrap().clone().filter(|_| head.path == "/v1/models");
    if let Some(l) = list {
        if l.is_empty() {
            std::thread::sleep(Duration::from_secs(4));
        }
        let _ = s.write_all(l.as_bytes());
    } else if text.contains("\"stream\"") {
        let _ = s.write_all(b"HTTP/1.0 200 OK\r\nServer: basalt\r\nContent-Type: text/event-stream\r\nAccess-Control-Allow-Origin: *\r\n\r\n");
        for i in 0..if text.contains("endless") { 1000 } else { 5 } {
            if s.write_all(format!("data: {i}\n\n").as_bytes()).is_err() {
                seen.left.fetch_add(1, Ordering::SeqCst);
                return;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        if !text.contains("cut") {
            let _ = s.write_all(b"data: [DONE]\n\n");
        }
    } else {
        let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}");
    }
}

struct T {
    share: Share,
    port: u16,
    key: String,
    seen: Arc<Seen>,
}

/// The key's file is one for all these tests.
static KEY: Mutex<()> = Mutex::new(());

fn model(port: u16, status: Status, auto_start: bool) -> Model {
    Model { port, id: "test-model".into(), ctx: None, status, auto_start, glimmer: false, pictures: None }
}

fn open() -> T {
    let (port, seen) = upstream();
    let share = Share::new(Repaint::default());
    share.stand_in(Some(AT.parse().unwrap()), None);
    share.set_model(model(port, Status::Ready, false));
    let key = {
        let _one = KEY.lock().unwrap_or_else(|e| e.into_inner());
        share.set_on(true, false);
        share.state().key.clone().unwrap()
    };
    let t = T { share, port, key, seen };
    t.until("on");
    t
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(10), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl T {
    fn until(&self, state: &str) {
        wait(state, || self.share.view().state == state);
    }

    fn connect(&self) -> TcpStream {
        let s = TcpStream::connect((AT, self.port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s
    }

    fn send(&self, raw: &[u8]) -> TcpStream {
        let mut s = self.connect();
        s.write_all(raw).unwrap();
        s
    }

    fn post(&self, path: &str, auth: &str, body: &str) -> TcpStream {
        self.send(format!("POST {path} HTTP/1.1\r\nHost: x\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes())
    }

    fn bearer(&self) -> String {
        format!("Authorization: Bearer {}\r\n", self.key)
    }

    /// A good request's whole answer.
    fn ask(&self, body: &str) -> String {
        all(self.post("/v1/chat/completions", &self.bearer(), body))
    }

    fn reached(&self) -> usize {
        self.seen.requests.lock().unwrap().len()
    }
}

impl Drop for T {
    fn drop(&mut self) {
        self.share.shut();
    }
}

fn all(mut s: TcpStream) -> String {
    let mut b = Vec::new();
    let _ = s.read_to_end(&mut b);
    String::from_utf8_lossy(&b).into_owned()
}

fn status(answer: &str) -> u16 {
    answer.get(9..12).and_then(|s| s.parse().ok()).unwrap_or(0)
}

#[test]
fn without_the_key_nothing_reaches_the_model_and_nothing_starts() {
    let t = open();
    let wrong = format!("Authorization: Bearer {}x\r\n", t.key);
    let short = format!("x-api-key: {}\r\n", &t.key[..t.key.len() - 1]);
    for auth in ["", "Authorization: Bearer \r\n", "x-api-key: \r\n", &format!("Authorization: Basic {}\r\n", t.key), &wrong, &short] {
        let a = all(t.post("/v1/chat/completions", auth, "{}"));
        assert_eq!(status(&a), 401, "{auth}: {a}");
        assert!(a.contains("\"code\":\"invalid_api_key\"") && !a.contains(&t.key), "{a}");
    }
    let a = all(t.post("/v1/messages", &wrong, "{}"));
    assert!(status(&a) == 401 && a.contains("\"type\":\"error\"") && a.contains("authentication_error"), "{a}");
    // not even which paths there are, or the models' names
    assert_eq!(status(&all(t.send(b"GET /unload HTTP/1.1\r\n\r\n"))), 401);
    assert_eq!(status(&all(t.send(b"GET /v1/models HTTP/1.1\r\n\r\n"))), 401);
    t.share.set_model(model(t.port, Status::Stopped, true));
    assert_eq!(status(&all(t.post("/v1/chat/completions", &wrong, "{}"))), 401);
    assert!(!t.share.take_wanted() && t.reached() == 0);
    assert!(t.share.last_used().is_none(), "it doesn't count as use");
    // either way of giving it is good, beside a made-up one too
    t.share.set_model(model(t.port, Status::Ready, true));
    for auth in [t.bearer(), format!("X-Api-Key: {}\r\n", t.key), format!("Authorization: bearer none\r\nx-api-key: {}\r\n", t.key)] {
        assert_eq!(status(&all(t.post("/v1/messages", &auth, "{}"))), 200, "{auth}");
    }
    assert_eq!(t.reached(), 3);
}

/// The model server gets the request as LocalLM writes it: none of the trust it has in this computer.
#[test]
fn the_request_goes_on_written_anew() {
    let t = open();
    let body = "{\"messages\":[{\"role\":\"user\",\"content\":\"h\u{e9}\"}]}";
    let auth = format!("{}Origin: http://evil\r\nX-Forwarded-For: 127.0.0.1\r\nCookie: a=b\r\nForwarded: for=127.0.0.1\r\nanthropic-version: 2023-06-01\r\nx-session-id: s1\r\nConnection: keep-alive, x-session-id\r\nAccept: text/event-stream\r\n", t.bearer());
    let a = all(t.post("/v1/v1/messages?beta=true", &auth, body));
    assert!(status(&a) == 200 && a.ends_with("{\"ok\":true}"), "{a}");
    let (head, got) = t.seen.requests.lock().unwrap()[0].clone();
    assert_eq!(got, body.as_bytes());
    assert_eq!(
        head,
        format!(
            "POST /v1/messages HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nX-Forwarded-For: 127.0.0.1\r\nConnection: close\r\nanthropic-version: 2023-06-01\r\nx-session-id: s1\r\naccept: text/event-stream\r\ncontent-type: application/json\r\nContent-Length: {}\r\n\r\n",
            t.port,
            body.len()
        )
    );
    // in chunks, with what's allowed around them
    let a = all(t.send(format!("POST /v1/completions HTTP/1.1\r\n{}Transfer-Encoding: chunked\r\n\r\n5;x=1\r\n{{\"a\":\r\n3\r\n 1}}\r\n0\r\nT: 1\r\n\r\n", t.bearer()).as_bytes()));
    assert_eq!(status(&a), 200, "{a}");
    assert_eq!(t.seen.requests.lock().unwrap()[1].1, b"{\"a\": 1}");
    // curl waits to be told to go on
    let mut s = t.send(format!("POST /v1/completions HTTP/1.1\r\n{}Expect: 100-continue\r\nContent-Length: 2\r\n\r\n", t.bearer()).as_bytes());
    let mut b = [0u8; 25];
    s.read_exact(&mut b).unwrap();
    assert_eq!(&b, b"HTTP/1.1 100 Continue\r\n\r\n");
    s.write_all(b"{}").unwrap();
    assert_eq!(status(&all(s)), 200);
}

#[test]
fn a_request_that_could_mean_two_things_is_refused() {
    let t = open();
    let k = t.bearer();
    for (what, raw, want) in [
        ("two lengths", format!("POST /v1/messages HTTP/1.1\r\n{k}Content-Length: 2\r\nContent-Length: 3\r\n\r\n{{}}"), 400),
        ("a length and chunks", format!("POST /v1/messages HTTP/1.1\r\n{k}Content-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n{{}}"), 400),
        ("another coding", format!("POST /v1/messages HTTP/1.1\r\n{k}Transfer-Encoding: gzip, chunked\r\n\r\n"), 400),
        ("a signed length", format!("POST /v1/messages HTTP/1.1\r\n{k}Content-Length: +2\r\n\r\n{{}}"), 400),
        ("a signed chunk", format!("POST /v1/messages HTTP/1.1\r\n{k}Transfer-Encoding: chunked\r\n\r\n+2\r\n{{}}\r\n0\r\n\r\n"), 400),
        ("a chunk without its end", format!("POST /v1/messages HTTP/1.1\r\n{k}Transfer-Encoding: chunked\r\n\r\n2\r\n{{}}xx0\r\n\r\n"), 400),
        ("a folded line", format!("POST /v1/messages HTTP/1.1\r\n{k}X-A: 1\r\n  b: 2\r\n\r\n"), 400),
        ("a space before the colon", format!("POST /v1/messages HTTP/1.1\r\n{k}Content-Length : 2\r\n\r\n{{}}"), 400),
        ("a bare line end", format!("POST /v1/messages HTTP/1.1\r\n{k}X-A: 1\nContent-Length: 2\r\n\r\n{{}}"), 400),
        ("a whole address", format!("POST http://127.0.0.1/v1/messages HTTP/1.1\r\n{k}Content-Length: 2\r\n\r\n{{}}"), 400),
        ("not JSON", format!("POST /v1/messages HTTP/1.1\r\n{k}Content-Length: 2\r\n\r\n{{]"), 400),
        ("no body", format!("POST /v1/messages HTTP/1.1\r\n{k}\r\n"), 400),
        ("too large", format!("POST /v1/messages HTTP/1.1\r\n{k}Content-Length: {}\r\n\r\n", http::BODY_MOST + 1), 413),
        ("far too large", format!("POST /v1/messages HTTP/1.1\r\n{k}Content-Length: 99999999999999999999999\r\n\r\n"), 413),
        ("a chunk too large", format!("POST /v1/messages HTTP/1.1\r\n{k}Transfer-Encoding: chunked\r\n\r\nffffffff\r\n"), 413),
        ("a long head", format!("POST /v1/messages HTTP/1.1\r\n{k}X-A: {}\r\n\r\n", "a".repeat(http::HEAD_MOST)), 431),
        ("the server's controls", format!("POST /unload HTTP/1.1\r\n{k}Content-Length: 2\r\n\r\n{{}}"), 404),
    ] {
        let a = all(t.send(raw.as_bytes()));
        assert_eq!(status(&a), want, "{what}: {a}");
    }
    assert_eq!(t.reached(), 0);
}

#[test]
fn slow_and_silent_clients_are_given_up() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let pair = || (TcpStream::connect(l.local_addr().unwrap()).unwrap(), l.accept().unwrap().0);
    let short = Duration::from_millis(150);
    // a head a byte at a time never gets more than the whole time
    let (mut c, s) = pair();
    let th = std::thread::spawn(move || {
        while c.write_all(b"a").is_ok() {
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let t0 = Instant::now();
    assert_eq!(http::Reader::new(&s, short).head().unwrap_err().0, 408);
    assert!(t0.elapsed() < Duration::from_secs(2));
    drop(s);
    th.join().unwrap();
    // nothing said, or gone: nobody to answer
    let (_c, s) = pair();
    assert!(http::Reader::new(&s, short).head().unwrap().is_none());
    let (c, s) = pair();
    drop(c);
    assert!(http::Reader::new(&s, short).head().unwrap().is_none());
    assert!(http::gone(&s));
}

#[test]
fn connections_have_a_limit() {
    let t = open();
    let held: Vec<TcpStream> = (0..MOST).map(|_| t.connect()).collect();
    wait("all in", || t.share.state().conns.len() == MOST);
    assert_eq!(all(t.post("/v1/messages", &t.bearer(), "{}")), "", "one more is closed at once");
    drop(held);
    wait("all gone", || t.share.state().conns.is_empty());
    assert_eq!(status(&t.ask("{}")), 200);
}

#[test]
fn a_stream_comes_piece_by_piece_and_its_end_can_be_told() {
    let t = open();
    let mut s = t.post("/v1/chat/completions", &t.bearer(), "{\"stream\":true}");
    let (mut got, mut b, mut at) = (String::new(), [0u8; 4096], Vec::new());
    loop {
        let n = s.read(&mut b).unwrap();
        if n == 0 {
            break;
        }
        got.push_str(std::str::from_utf8(&b[..n]).unwrap());
        while got.contains(&format!("data: {}\n\n", at.len())) {
            at.push(Instant::now());
        }
    }
    assert_eq!(at.len(), 5, "{got}");
    for w in at.windows(2) {
        let gap = w[1] - w[0];
        assert!(gap > Duration::from_millis(25), "each piece came when it was written, not with the next: {gap:?}");
    }
    let head = got.split("\r\n\r\n").next().unwrap().to_ascii_lowercase();
    assert!(head.contains("text/event-stream") && head.contains("transfer-encoding: chunked") && !head.contains("allow-origin") && !head.contains("server:"), "{head}");
    assert!(got.ends_with("data: [DONE]\n\n\r\n0\r\n\r\n"), "{got}");
    // one the server didn't finish has no end either
    let a = t.ask("{\"stream\":true,\"x\":\"cut\"}");
    assert!(a.contains("data: 4") && !a.ends_with("0\r\n\r\n"), "{a}");
    // a client of the old kind gets it as it is
    let a = all(t.send(format!("POST /v1/messages HTTP/1.0\r\n{}Content-Length: 15\r\n\r\n{{\"stream\":true}}", t.bearer()).as_bytes()));
    assert!(a.ends_with("data: 4\n\ndata: [DONE]\n\n") && !a.contains("chunked"), "{a}");
}

#[test]
fn a_client_that_leaves_stops_its_reply() {
    let t = open();
    let mut s = t.post("/v1/chat/completions", &t.bearer(), "{\"stream\":true,\"x\":\"endless\"}");
    s.read_exact(&mut [0u8; 64]).unwrap();
    assert_eq!(t.share.active(), [AT.replace('5', "1")]);
    drop(s);
    wait("the model stops writing", || t.seen.left.load(Ordering::SeqCst) == 1);
    wait("it isn't in use", || t.share.active().is_empty());
}

#[test]
fn a_new_key_and_the_switch_end_what_is_on_its_way() {
    let t = open();
    let ask = |key: &str| t.post("/v1/chat/completions", &format!("x-api-key: {key}\r\n"), "{\"stream\":true,\"x\":\"endless\"}");
    let mut s = ask(&t.key);
    s.read_exact(&mut [0u8; 64]).unwrap();
    let new = {
        let _one = KEY.lock().unwrap_or_else(|e| e.into_inner());
        let new = t.share.new_key().unwrap();
        assert_eq!(t.share.key().unwrap(), new, "it's the one saved");
        new
    };
    assert_ne!(new, t.key);
    all(s);
    wait("the reply stops", || t.seen.left.load(Ordering::SeqCst) == 1);
    assert_eq!(status(&all(ask(&t.key))), 401);
    let mut s = ask(&new);
    s.read_exact(&mut [0u8; 64]).unwrap();
    t.share.set_on(false, false);
    all(s);
    wait("that one too", || t.seen.left.load(Ordering::SeqCst) == 2);
    assert_eq!(t.share.view().state, "off");
    wait("nothing listens", || TcpStream::connect((AT, t.port)).is_err());
    // and on again
    t.share.set_on(true, false);
    t.until("on");
}

#[test]
fn the_idle_unload_waits_for_other_devices() {
    let t = open();
    let limit = Duration::from_millis(300);
    let gone = || t.share.unload(limit, || true);
    let mut s = t.post("/v1/chat/completions", &t.bearer(), "{\"stream\":true,\"x\":\"endless\"}");
    s.read_exact(&mut [0u8; 64]).unwrap();
    std::thread::sleep(limit * 2);
    assert!(!gone(), "a reply on its way, however long");
    assert!(t.share.last_used().unwrap().elapsed() < limit);
    drop(s);
    wait("the reply's end", || t.share.active().is_empty());
    assert!(!gone(), "the time counts from its end");
    // the list of models isn't use
    all(t.send(format!("GET /v1/models HTTP/1.1\r\n{}\r\n", t.bearer()).as_bytes()));
    std::thread::sleep(limit * 2);
    assert!(!t.share.unload(limit, || false), "what the agent holds stays");
    assert!(gone());
    // a request that comes right after waits for the next start: it isn't sent to a model that goes
    let n = t.reached();
    let s = t.post("/v1/chat/completions", &t.bearer(), "{}");
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(t.reached(), n);
    t.share.set_model(model(t.port, Status::Ready, false));
    assert_eq!(status(&all(s)), 200);
}

#[test]
fn a_stopped_model_is_started_for_a_request_if_the_user_has_it_so() {
    let t = open();
    t.share.set_model(model(t.port, Status::Stopped, false));
    let a = t.ask("{}");
    assert!(status(&a) == 503 && a.contains("isn't running") && a.contains("X-Should-Retry: false"), "{a}");
    assert!(all(t.post("/v1/messages", &t.bearer(), "{}")).contains("\"type\":\"error\""));
    assert!(!t.share.take_wanted());
    // the list is there without it, and starts nothing
    t.share.set_model(model(t.port, Status::Stopped, true));
    let a = all(t.send(format!("GET /v1/models HTTP/1.1\r\n{}\r\n", t.bearer()).as_bytes()));
    assert!(status(&a) == 200 && a.contains("\"id\":\"test-model\""), "{a}");
    assert_eq!(status(&all(t.send(format!("GET /v1/models/other HTTP/1.1\r\n{}\r\n", t.bearer()).as_bytes()))), 404);
    // nor does a request that is refused anyway
    assert_eq!(status(&t.ask("{]")), 400);
    assert!(!t.share.take_wanted());
    let s = t.post("/v1/chat/completions", &t.bearer(), "{}");
    wait("it's asked for", || t.share.take_wanted());
    t.share.set_model(model(t.port, Status::Loading, true));
    std::thread::sleep(Duration::from_millis(400));
    assert!(t.reached() == 0 && !t.share.take_wanted(), "asked once, and it waits");
    assert_eq!(t.share.active().len(), 1);
    t.share.set_model(model(t.port, Status::Ready, true));
    assert_eq!(status(&all(s)), 200);
    // one that can't start says why
    t.share.set_model(model(t.port, Status::Crashed, true));
    let s = t.post("/v1/chat/completions", &t.bearer(), "{}");
    wait("it's asked for", || t.share.take_wanted());
    t.share.start_failed("The model didn't start: no such file");
    assert!(all(s).contains("no such file"));
    // a client that goes while it waits is let go
    let s = t.post("/v1/chat/completions", &t.bearer(), "{}");
    wait("it's asked for", || t.share.take_wanted());
    drop(s);
    wait("let go", || t.share.active().is_empty());
}

/// In every state there's one model, by one name, with its context wherever a client looks for it.
#[test]
fn the_list_has_the_one_model_and_its_context_in_every_state() {
    use serde_json::{Value, json};
    let t = open();
    let get = |path: &str| all(t.send(format!("GET {path} HTTP/1.1\r\n{}\r\n", t.bearer()).as_bytes()));
    let body = |a: String| {
        assert_eq!(status(&a), 200, "{a}");
        serde_json::from_str::<Value>(a.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let set = |s: Status, ctx: Option<u64>| t.share.set_model(Model { ctx, ..model(t.port, s, true) });
    let says = |l: &Value| *t.seen.list.lock().unwrap() = Some(format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{l}"));
    // the list and the row alone say the same; the row
    let row = |what: &str| {
        let list = body(get("/v1/models"));
        assert_eq!((list["object"].as_str(), list["data"].as_array().unwrap().len()), (Some("list"), 1), "{what}: {list}");
        let row = list["data"][0].clone();
        assert_eq!(body(get("/v1/models/test-model")), row, "{what}");
        assert_eq!((row["id"].as_str(), row["object"].as_str()), (Some("test-model"), Some("model")), "{what}");
        assert_eq!(status(&get("/v1/models/other")), 404, "{what}");
        row
    };
    let has = |what: &str, n: u64| {
        let r = row(what);
        assert_eq!([&r["context_length"], &r["max_model_len"], &r["meta"]["n_ctx"]], [&json!(n); 3], "{what}: {r}");
        r
    };
    for s in [Status::Stopped, Status::Loading, Status::Stopping, Status::Crashed] {
        set(s, Some(196608));
        has(s.label(), 196608);
        // one nobody knows is left out, not made up
        set(s, None);
        let r = row(s.label());
        assert!(r.get("context_length").is_none() && r.get("max_model_len").is_none() && r.get("meta").is_none(), "{r}");
    }
    assert_eq!(t.reached(), 0, "a model that isn't ready isn't asked");
    // as Basalt answers: its own words are kept, and the other names filled in
    set(Status::Ready, Some(131072));
    let basalt = json!({"id": "test-model", "object": "model", "created": 7, "owned_by": "basalt", "meta": {"n_ctx": 65536, "x": 1}, "context_length": 65536, "architecture": {"input_modalities": ["text", "image"]}, "reasoning": {"supported_efforts": ["high"]}});
    says(&json!({"object": "list", "data": [basalt], "models": [basalt]}));
    let r = has("Basalt", 65536);
    assert!(r["owned_by"] == "basalt" && r["created"] == 7 && r["meta"]["x"] == 1 && r["architecture"] == basalt["architecture"] && r["reasoning"] == basalt["reasoning"], "{r}");
    let list = body(get("/v1/models"));
    assert_eq!(list["models"], list["data"], "Codex reads it by that name");
    // as Glimmer's engine does
    says(&json!({"object": "list", "data": [{"id": "test-model", "object": "model", "logging": null, "meta": {"n_ctx": 32768}, "max_model_len": 32768}]}));
    has("Glimmer", 32768);
    // a server that doesn't say, or says 0
    for l in [json!({"data": [{"id": "test-model"}]}), json!({"data": [{"id": "test-model", "context_length": 0, "max_model_len": null, "meta": {"n_ctx": 0}}]}), json!({"data": [{"id": "test-model", "meta": 3}]})] {
        says(&l);
        has("no context", 131072);
    }
    // a folder of models: only the one in use; the only one by another name is it
    says(&json!({"data": [{"id": "a", "context_length": 1}, {"id": "test-model", "owned_by": "it"}, {"id": "b"}]}));
    assert_eq!(has("several", 131072)["owned_by"], "it");
    says(&json!({"data": [{"id": "/models/x.gguf", "owned_by": "it"}]}));
    assert_eq!(has("another name", 131072)["owned_by"], "it");
    // an answer nobody can read, none in time, no server: our own row
    says(&json!({"data": [{"id": "a", "context_length": 1}, {"id": "b"}]}));
    assert_eq!(has("others only", 131072)["owned_by"], "local");
    for l in [json!({"data": []}), json!({"data": 5}), json!({"data": ["test-model"]}), json!("no"), json!([[]])] {
        says(&l);
        has("nonsense", 131072);
    }
    for l in ["HTTP/1.0 200 OK\r\n\r\n<html>", "HTTP/1.0 500 No\r\n\r\n{\"data\":[{\"id\":\"test-model\",\"context_length\":5}]}", "what", ""] {
        *t.seen.list.lock().unwrap() = Some(l.into());
        has("no answer", 131072);
    }
    // none of it was use, and none a wish to start it
    assert!(t.share.last_used().is_none() && !t.share.take_wanted());
    let n = t.reached();
    for path in ["/v1/models", "/v1/models/test-model"] {
        let a = all(t.send(format!("GET {path} HTTP/1.1\r\n\r\n").as_bytes()));
        assert!(status(&a) == 401 && !a.contains("test-model") && !a.contains("131072"), "{a}");
    }
    assert_eq!(t.reached(), n);
}

#[test]
fn a_program_that_tries_again_doesnt_undo_the_users_stop() {
    let t = open();
    t.share.set_model(model(t.port, Status::Ready, true));
    t.share.stopped_by_user();
    t.share.set_model(model(t.port, Status::Stopped, true));
    let a = t.ask("{}");
    assert!(status(&a) == 503 && a.contains("just stopped"), "{a}");
    assert!(!t.share.take_wanted());
    // a reload (another context size) stops it too: a request waits that out
    t.share.set_model(model(t.port, Status::Ready, true));
    t.share.stopped_by_user();
    t.share.set_model(model(t.port, Status::Stopped, true));
    let s = t.post("/v1/chat/completions", &t.bearer(), "{}");
    std::thread::sleep(Duration::from_millis(300));
    t.share.set_model(model(t.port, Status::Loading, true));
    t.share.set_model(model(t.port, Status::Ready, true));
    assert_eq!(status(&all(s)), 200);
}

/// The model server would open them on this computer.
#[test]
fn files_and_addresses_of_this_computer_are_refused() {
    let t = open();
    let msg = |part: &str| format!("{{\"messages\":[{{\"role\":\"user\",\"content\":[{part}]}}]}}");
    for part in [
        r#"{"type":"image_url","image_url":{"url":"file:///etc/passwd"}}"#,
        r#"{"type":"image_url","image_url":{"url":"/etc/passwd"}}"#,
        r#"{"type":"image_url","image_url":"http://127.0.0.1:8080/metrics"}"#,
        r#"{"type":"image_url","image_url":{"url":" HTTP://192.168.1.1/"}}"#,
        r#"{"type":"image_url","im\u0061ge_url":{"url":"file:///x"}}"#,
        r#"{"type":"video_url","video_url":{"url":"http://10.0.0.1/"}}"#,
        r#"{"type":"image","source":{"type":"url","url":"http://10.0.0.1/"}}"#,
        r#"{"type":"image","source":{"path":"/etc/passwd"}}"#,
        r#"{"type":"video","source":"/home/x.mp4"}"#,
        r#"{"type":"input_video","input_video":{"url":{"url":"/home/x.mp4"}}}"#,
        r#"{"type":"file","file":{"file_url":"file:///etc/passwd"}}"#,
        r#"{"type":"input_file","file_url":"/etc/passwd"}"#,
        r#"{"type":"document","source":{"type":"url","url":"http://10.0.0.1/"}}"#,
        r#"{"type":"tool_result","content":[{"type":"image","source":{"type":"url","url":"https://x/"}}]}"#,
    ] {
        let a = t.ask(&msg(part));
        assert!(status(&a) == 400 && a.contains("data:"), "{part}: {a}");
    }
    let a = all(t.post("/v1/responses", &t.bearer(), r#"{"input":[{"role":"user","content":[{"type":"input_image","image_url":"file:///x"}]}]}"#));
    assert_eq!(status(&a), 400);
    assert_eq!(t.reached(), 0);
    for part in [
        r#"{"type":"image_url","image_url":{"url":"data:image/png;base64,AAAA"}}"#,
        r#"{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}}"#,
        r#"{"type":"file","file":{"filename":"a.pdf","file_data":"data:application/pdf;base64,AAAA"}}"#,
        r#"{"type":"search_result","source":"https://example.com","title":"x","content":[]}"#,
        r#"{"type":"text","text":"see image_url http://example.com"}"#,
        // what the model gave the client's own tool
        r#"{"type":"tool_use","id":"1","name":"show","input":{"image_url":"https://example.com/a.png"}}"#,
    ] {
        assert_eq!(status(&t.ask(&msg(part))), 200, "{part}");
    }
}

#[test]
fn it_says_why_it_isnt_open_and_comes_back_by_itself() {
    let (port, _seen) = upstream();
    let taken = TcpListener::bind((AT, port)).unwrap();
    let share = Share::new(Repaint::default());
    share.stand_in(Some(AT.parse().unwrap()), None);
    share.set_model(model(port, Status::Ready, false));
    let state = || share.view().state;
    assert_eq!(state(), "off");
    {
        let _one = KEY.lock().unwrap_or_else(|e| e.into_inner());
        share.set_on(true, false);
    }
    wait("taken", || state() == "taken");
    assert!(share.view().note.contains(&port.to_string()) && share.view().url.is_empty());
    drop(taken);
    wait("on by itself", || state() == "on");
    assert_eq!(share.view().url, format!("http://{AT}:{port}/v1"));
    // Tailscale goes: said; and comes back (with the listener it had)
    share.state().stand_in = Some((None, None));
    wait("no Tailscale", || state() == "no-tailscale");
    let names = crate::store::root().join("tailscale-status.json");
    std::fs::create_dir_all(crate::store::root()).unwrap();
    std::fs::write(&names, r#"{"Self":{"DNSName":"pc.tail1.ts.net."},"Peer":{"a":{"DNSName":"laptop.tail1.ts.net.","TailscaleIPs":["127.0.0.1"]}}}"#).unwrap();
    {
        let mut s = share.state();
        s.stand_in = Some((Some(AT.parse().unwrap()), Some(names)));
        s.names_at = None;
    }
    wait("back", || state() == "on" && share.view().name_url == format!("http://pc.tail1.ts.net:{port}/v1"));
    // a device is named
    let k = share.state().key.clone().unwrap();
    let mut s = TcpStream::connect((AT, port)).unwrap();
    s.write_all(format!("POST /v1/messages HTTP/1.1\r\nx-api-key: {k}\r\nContent-Length: 2\r\n\r\n{{}}").as_bytes()).unwrap();
    all(s);
    assert_eq!(share.view().using, ["laptop"]);
    // a model elsewhere: nothing is opened
    share.set_on(true, true);
    assert_eq!(state(), "elsewhere");
    wait("closed", || TcpStream::connect((AT, port)).is_err());
    share.shut();
}

/// A stand-in set late closes what was open before it, and nothing of before is said any more.
#[test]
fn a_late_stand_in_closes_what_was_open() {
    let (port, _seen) = upstream();
    let share = Share::new(Repaint::default());
    share.stand_in(Some("127.0.0.7".parse().unwrap()), None);
    share.set_model(model(port, Status::Ready, false));
    {
        let _one = KEY.lock().unwrap_or_else(|e| e.into_inner());
        share.set_on(true, false);
    }
    wait("on", || share.view().state == "on");
    share.state().names.own = "pc.tail1.ts.net".into();
    share.stand_in(Some("127.0.0.8".parse().unwrap()), None);
    let v = share.view();
    assert!(v.state != "on" || v.url.contains("127.0.0.8"), "{v:?}");
    wait("closed", || TcpStream::connect(("127.0.0.7", port)).is_err());
    wait("on the other", || share.view().state == "on");
    assert_eq!((share.view().url, share.view().name_url), (format!("http://127.0.0.8:{port}/v1"), String::new()));
    share.stand_in(None, None);
    wait("none", || share.view().state == "no-tailscale");
    wait("closed too", || TcpStream::connect(("127.0.0.8", port)).is_err());
    share.shut();
}

/// In a home that isn't the account's (a test's, a try-out's) the real Tailscale gives nothing,
/// whoever forgot the stand-in: a daemon started there too.
#[test]
fn another_home_never_gets_the_real_address() {
    if tailscale::own_home() {
        eprintln!("skipped: HOME is the real home folder; run the tests under a fake HOME");
        return;
    }
    assert!(tailscale::addresses().is_empty() && tailscale::ask().is_none());
    let share = Share::new(Repaint::default());
    share.set_model(model(9, Status::Ready, false));
    {
        let _one = KEY.lock().unwrap_or_else(|e| e.into_inner());
        share.set_on(true, false);
    }
    wait("said", || share.view().state == "failed" && share.view().note.contains("home folder"));
    assert!(share.state().listeners.is_empty());
    share.shut();
}

/// Under test, or by a mistake, never anything but loopback.
#[test]
fn a_stand_in_is_only_ever_loopback() {
    let share = Share::new(Repaint::default());
    for a in ["0.0.0.0", "192.168.1.2", "100.64.0.1", "::"] {
        share.stand_in(Some(a.parse().unwrap()), None);
        assert_eq!(share.state().stand_in, Some((None, None)), "{a}");
    }
}

#[test]
fn the_key_is_private_and_a_broken_one_is_never_written_over() {
    let _one = KEY.lock().unwrap_or_else(|e| e.into_inner());
    let _keys = crate::keys::TESTS.lock().unwrap_or_else(|e| e.into_inner());
    let k = key::make().unwrap();
    assert!(k.len() > 50 && key::load_or_make().unwrap() == k && key::make().unwrap() != k);
    let p = key::path();
    assert!(crate::keys::is_ours(&p), "a call that names it is refused");
    if !platform::WINDOWS {
        assert_eq!(platform::fs::mode(&std::fs::metadata(&p).unwrap()) & 0o777, 0o600);
        platform::fs::set_mode(&p, 0o644).unwrap();
        key::load_or_make().unwrap();
        assert_eq!(platform::fs::mode(&std::fs::metadata(&p).unwrap()) & 0o777, 0o600);
    }
    // it doesn't put the agent behind the wall
    let keys_json = p.with_file_name("keys.json");
    if !keys_json.exists() {
        assert!(!crate::keys::any());
    }
    std::fs::write(&p, "short\n").unwrap();
    assert!(key::load_or_make().is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "short\n");
    key::make().unwrap();
    assert!(key::matches("abc", "abc") && !key::matches("abc", "abd") && !key::matches("", "abc"));
}
