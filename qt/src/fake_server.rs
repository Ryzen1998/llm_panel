//! A scripted stand-in for the model: an OpenAI-style endpoint on 127.0.0.1 (a free port of its
//! own), started on first use. A streaming request gets one of a few written replies in small
//! pieces, in turn; any other (a title, a summary, a fact for the memory note) a short answer.
//! The app's tests and test windows talk to this, never to a model server.
//!
//! The last user message can ask for something on purpose: `[[think]]` thinks first,
//! `[[short]]` is answered in one line, `[[slow]]` sends a piece every 120 ms, `[[error]]` gets an
//! HTTP 500, `[[drop]]` loses the connection halfway, and `[[artifact]]` is answered with a small
//! page in an artifact block (the same id each time: each is a new version of it). `[[code]]`, `[[page]]`
//! and `[[table]]` are answered with nothing before the code block, the artifact or the table, and
//! `[[say]]WORDS` with WORDS themselves ("\\n" is a new line); these go with `[[think]]`, `[[slow]]` and
//! `[[drop]]`. Every request is kept (`requests()`).
//!
//! It also stands in for a local model server, as a process of its own (`serve_as_model`): under
//! test, Start runs it from launchers in the fake home (`install_launchers`), never a real server.
use llm_panel_engine::platform;
use llm_panel_engine::server;
use llm_panel_engine::store::{self, ModelProfile};
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A profile that points the engine at this server.
pub fn profile() -> ModelProfile {
    ModelProfile {
        name: "Scripted replies".into(),
        is_remote: true,
        model: "scripted".into(),
        base_url: format!("http://127.0.0.1:{}/v1", port()),
        ..Default::default()
    }
}

/// A local profile whose Start runs the scripted model server (`install_launchers`) on a free port
/// of its own: never 8080, the owner's model server's.
pub fn local_profile() -> ModelProfile {
    ModelProfile {
        name: "Scripted model".into(),
        is_remote: false,
        model: "scripted-model.basalt".into(),
        use_script: true,
        port: free_port(),
        default_ctx: 131072,
        ..Default::default()
    }
}

/// A port nothing listens on now, for a server started later: below those the system gives to
/// whoever asks for any (32768 up on Linux), so no other program is handed it in between, and
/// from a place of this process's own, so two test windows don't pick the same.
pub fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    const FROM: u32 = 26000;
    const COUNT: u32 = 6000;
    for _ in 0..COUNT {
        let n = std::process::id().wrapping_mul(7).wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed));
        let port = (FROM + n % COUNT) as u16;
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    panic!("no free local port");
}

/// Under test, what Start runs in the fake home: `start-server.sh` (a Basalt profile's launcher)
/// and `llama.cpp/current/llama-server` (a llama.cpp profile's) both start the scripted model
/// server, `exe` being the shell words that run it, so that no Start under test reaches a real one.
///
/// On Windows Start runs `basalt.exe` and `llama-server.exe` themselves: there they are copies of
/// `program`, the window's program, which looks at its own name ([`named_as_engine`]).
pub fn install_launchers(exe: &str, program: &Path) -> io::Result<()> {
    let root = store::root();
    if platform::WINDOWS {
        for to in ["basalt/bin/basalt.exe", "llama.cpp/current/llama-server.exe"] {
            let to = root.join(to);
            std::fs::create_dir_all(to.parent().unwrap_or(&root))?;
            let _ = std::fs::remove_file(&to);
            std::fs::hard_link(program, &to).or_else(|_| std::fs::copy(program, &to).map(|_| ()))?;
        }
        // (the window's program, and so its copies, load Qt's DLLs, which lie beside it as it ships)
        let mut path = vec![program.parent().unwrap_or(&root).to_path_buf()];
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        if let Ok(p) = std::env::join_paths(path) {
            // SAFETY: Windows only (above), where the environment can be changed at any time
            unsafe { std::env::set_var("PATH", p) };
        }
        return Ok(());
    }
    let start = format!(
        "#!/bin/sh\n# LocalLM under test: the scripted model server, never a real one\nexport LLM_PANEL_QT_SERVE=1\nexec {exe} -m serve.server --port \"$PORT\" --ctx \"$CTX\"\n"
    );
    write_launcher(&root.join("start-server.sh"), &start)?;
    let llama = "#!/bin/sh\n# LocalLM under test: llama-server's port and context, given to the scripted model server\n\
                 PORT=; CTX=\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --port) PORT=$2; shift ;;\n    -c) CTX=$2; shift ;;\n  esac\n  shift\ndone\n\
                 export PORT CTX\nexec \"$(dirname \"$0\")/../../start-server.sh\"\n";
    write_launcher(&root.join("llama.cpp").join("current").join("llama-server"), llama)
}

/// This program under an engine's name ([`install_launchers`]): it's the scripted model server.
pub fn named_as_engine() -> Option<i32> {
    let me = std::env::current_exe().ok()?;
    let name = me.file_stem()?.to_string_lossy().into_owned();
    if !platform::WINDOWS || !matches!(name.as_str(), "basalt" | "llama-server") {
        return None;
    }
    if crate::demo::not_real_home().is_err() {
        return Some(2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if name == "llama-server" || args.first().is_some_and(|a| a == "-m") {
        return Some(serve_as_model());
    }
    // (as Basalt's own program does: the server is a process under it)
    let after = |flag: &str| args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone()).unwrap_or_default();
    let mut c = platform::command(&me);
    c.args(["-m", "serve.server", "--port", &after("--port"), "--ctx", &after("--max-context")]);
    Some(c.status().ok().and_then(|s| s.code()).unwrap_or(1))
}

/// Waits until the process that started this one is gone.
fn outlive_parent() {
    #[cfg(unix)]
    {
        let parent = std::os::unix::process::parent_id();
        while std::os::unix::process::parent_id() == parent {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    #[cfg(not(unix))]
    if let Some((parent, _)) = platform::proc::stat(std::process::id() as i32) {
        while platform::proc::running(parent) {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn write_launcher(path: &Path, text: &str) -> io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// `s` as one word for the shell.
pub fn shell_word(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The largest context the scripted model server "has memory for": a 256K one doesn't start.
const SCRIPTED_MAX_CTX: u64 = 196_608;

/// The scripted model server, as a process of its own (what the launchers run): its command line
/// names `-m serve.server` and `--port`, as Basalt's does, so the engine finds it by its port as it
/// finds a real server. `/health` says it is loading for `LLM_PANEL_QT_FAKE_LOAD_MS` (default
/// 1500), then gives the context it was started with; chat requests get the scripted replies. A
/// context over [`SCRIPTED_MAX_CTX`] fails as a server out of memory does. It exits by itself when
/// the process that started it does, so a test never leaves one behind. Returns the exit code.
pub fn serve_as_model() -> i32 {
    let args: Vec<String> = std::env::args().collect();
    let after = |flag: &str| args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone());
    let port: u16 = after("--port").and_then(|p| p.parse().ok()).unwrap_or(0);
    let ctx: u64 = after("--ctx").or_else(|| after("-c")).and_then(|c| c.parse().ok()).unwrap_or(131_072);
    say(&format!("scripted model server (pid {}): a stand-in for tests, with no model and no GPU", std::process::id()));
    if port == 0 || port == server::PORT {
        say(&format!("error: refusing port {port}: under test, never the model server's"));
        return 1;
    }
    say(&format!("loading scripted-model with a {ctx}-token context"));
    if ctx > SCRIPTED_MAX_CTX {
        say(&format!("error: not enough memory for a {ctx}-token context (this stand-in stops at {SCRIPTED_MAX_CTX})"));
        return 1;
    }
    let l = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            say(&format!("error: couldn't listen on 127.0.0.1:{port}: {e}"));
            return 1;
        }
    };
    std::thread::spawn(|| {
        outlive_parent();
        std::thread::sleep(linger());
        std::process::exit(0);
    });
    let load = Duration::from_millis(std::env::var("LLM_PANEL_QT_FAKE_LOAD_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500));
    let started = Instant::now();
    std::thread::spawn(move || {
        for part in 1..=4u32 {
            std::thread::sleep(load / 4);
            say(&format!("loading: {}%", part * 25));
        }
        say(&format!("ready: listening on 127.0.0.1:{port}"));
    });
    for s in l.incoming().flatten() {
        std::thread::spawn(move || serve_model(s, started + load, ctx));
    }
    0
}

/// Under test, a tool the Tools menu opened (`tools::stand_in`): it waits, and goes when the
/// window that opened it does, or on a signal (quitting's "Quit and stop them"). Returns the exit
/// code.
pub fn stand_in_tool() -> i32 {
    outlive_parent();
    std::thread::sleep(linger());
    0
}

/// Under test, how long a stand-in (a tool, the scripted model server) outlives the app that
/// started it: `LLM_PANEL_QT_STANDIN_LINGER` seconds, 30 at most, so a test can see that "Leave
/// them and quit" left it running; none by default.
fn linger() -> Duration {
    Duration::from_secs(std::env::var("LLM_PANEL_QT_STANDIN_LINGER").ok().and_then(|v| v.parse().ok()).unwrap_or(0).min(30))
}

/// Under test with `LLM_PANEL_QT_FAKE_TOOLS=1`: the four tools look installed in the fake home,
/// as files that are never run (a tool opens as a stand-in).
pub fn install_tool_stubs() -> io::Result<()> {
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let stub = "#!/bin/sh\n# LocalLM under test: a tool that is never run (the Tools menu opens a stand-in)\nexit 1\n";
    let dsh = llm_panel_engine::dsh::program();
    let of = if platform::WINDOWS { [home.join(".opencode/bin/opencode.exe"), home.join(".local/bin/aider.exe"), dsh, home.join(".local/bin/hermes")] } else { [home.join(".local/bin/hermes"), home.join(".local/bin/opencode"), dsh, home.join(".local/bin/aider")] };
    for p in of {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&p, stub)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

/// A line in the server's log (its stdout), at once.
fn say(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn serve_model(mut s: TcpStream, ready_at: Instant, ctx: u64) {
    let Ok((path, body)) = read_request(&s) else { return };
    let ready = Instant::now() >= ready_at;
    let reply = |s: &mut TcpStream, code: &str, body: Value| {
        let body = body.to_string();
        let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    };
    let loading = json!({"error": {"code": 503, "message": "Loading model"}});
    match path.as_str() {
        "/health" if ready => reply(&mut s, "200 OK", json!({"status": "ok", "max_context": ctx})),
        "/props" => reply(&mut s, "200 OK", json!({"default_generation_settings": {"n_ctx": ctx}})),
        "/v1/models" => reply(&mut s, "200 OK", json!({"data": [{"id": "scripted-model"}]})),
        "/metrics" => {
            let u = USE.lock().unwrap();
            let last: Vec<Value> = u.1.iter().map(|(at, took)| json!({"time": at, "duration_s": took})).collect();
            let state = if !ready { "loading" } else if u.0 > 0 { "generating" } else { "idle" };
            reply(&mut s, "200 OK", json!({"live": {"state": state, "queued": 0}, "requests": last}));
        }
        p if (p.ends_with("/chat/completions") || p == "/v1/messages") && ready => {
            say(&format!("POST {}", if p == "/v1/messages" { p } else { "/v1/chat/completions" }));
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
            USE.lock().unwrap().0 += 1;
            let t0 = Instant::now();
            if p == "/v1/messages" { messages(s, &body) } else { chat(s, &body) }
            let mut u = USE.lock().unwrap();
            u.0 -= 1;
            u.1 = Some((at, t0.elapsed().as_secs_f64()));
            say("the reply's end");
        }
        _ if !ready => reply(&mut s, "503 Service Unavailable", loading),
        _ => reply(&mut s, "404 Not Found", json!({"error": {"code": 404, "message": "Not found"}})),
    }
}

/// Requests answered now, and the last one's start and length: what Basalt's `/metrics` tells.
static USE: Mutex<(usize, Option<(f64, f64)>)> = Mutex::new((0, None));

/// A request in Anthropic's form, streamed or not: one short reply.
fn messages(mut s: TcpStream, body: &[u8]) {
    let req: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let usage = json!({"input_tokens": 100, "output_tokens": 12});
    if req["stream"] != json!(true) {
        let body = json!({"id": "msg_1", "type": "message", "role": "assistant", "model": "scripted-model", "content": [{"type": "text", "text": SHORT}], "stop_reason": "end_turn", "usage": usage}).to_string();
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        return;
    }
    let _ = s.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\n");
    let mut event = |v: Value| write!(s, "event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap_or_default()).is_ok();
    let start = json!({"id": "msg_1", "type": "message", "role": "assistant", "model": "scripted-model", "content": [], "stop_reason": null, "usage": usage});
    let _ = event(json!({"type": "message_start", "message": start}));
    let _ = event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}));
    let pace = if last_user_text(&req).contains("[[slow]]") { 120 } else { pace() };
    for p in pieces_of(SHORT) {
        if !event(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": p}})) {
            return;
        }
        std::thread::sleep(Duration::from_millis(pace));
    }
    let _ = event(json!({"type": "content_block_stop", "index": 0}));
    let _ = event(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": usage}));
    let _ = event(json!({"type": "message_stop"}));
}

/// The bodies of the requests so far, oldest first.
#[cfg(test)]
pub fn requests() -> Vec<Value> {
    REQUESTS.lock().unwrap().clone()
}

static REQUESTS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

fn port() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| {
        let l = TcpListener::bind("127.0.0.1:0").expect("a local port for the scripted replies");
        let port = l.local_addr().map(|a| a.port()).unwrap_or(0);
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                std::thread::spawn(move || serve(s));
            }
        });
        port
    })
}

/// Milliseconds between pieces (`LLM_PANEL_QT_FAKE_MS`, default 14: about 70 pieces a second).
fn pace() -> u64 {
    std::env::var("LLM_PANEL_QT_FAKE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(14)
}

/// The text of the last user message (its text parts, when it has pictures too).
fn last_user_text(req: &Value) -> String {
    let Some(m) = req["messages"].as_array().and_then(|ms| ms.iter().rev().find(|m| m["role"] == "user")) else {
        return String::new();
    };
    match &m["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn serve(s: TcpStream) {
    let Ok((_, body)) = read_request(&s) else { return };
    chat(s, &body);
}

/// A chat request, streamed or not.
fn chat(mut s: TcpStream, body: &[u8]) {
    let req: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    if cfg!(test) {
        REQUESTS.lock().unwrap().push(req.clone());
    }
    let ask = last_user_text(&req);
    if ask.contains("[[error]]") {
        let body = json!({"error": {"message": "scripted failure", "type": "server_error"}}).to_string();
        let _ = write!(s, "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        return;
    }
    if req["stream"] != json!(true) {
        return answer(s, &req);
    }
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    if s.write_all(head.as_bytes()).is_err() {
        return;
    }
    let named = named_reply(&ask);
    let reply = if let Some(r) = &named {
        r
    } else if ask.contains("[[short]]") || ask.contains("[[think]]") || ask.contains("[[drop]]") || ask.contains("[[slow]]") {
        SHORT
    } else {
        static N: AtomicUsize = AtomicUsize::new(0);
        REPLIES[N.fetch_add(1, Ordering::Relaxed) % REPLIES.len()]
    };
    let pace = if ask.contains("[[slow]]") { 120 } else { pace() };
    // "code N MS", "table N MS", "chips N MS", "words N MS": a long answer of one kind, N pieces MS ms
    // apart (qt/kit/chat-shapes.txt)
    let w: Vec<&str> = ask.split_whitespace().collect();
    if let [kind @ ("code" | "table" | "chips" | "words"), n, ms] = w[..]
        && let (Ok(n), Ok(ms)) = (n.parse::<usize>(), ms.parse())
    {
        for k in 0..n {
            let piece = match kind {
                "code" if k == 0 => "Here it is:\n\n```rust\n".to_string(),
                "code" => format!("    let value_{k} = compute({k}, \"text\"); // a line of the file\n"),
                "table" if k == 0 => "| name | what it does | size | `where` |\n|---|---|---|---|\n".to_string(),
                "table" => format!("| item {k} | does the `thing_{k}` well | {k} KB | `src/file_{k}.rs` |\n"),
                "chips" => format!("the `value_{k}` goes to `fn_{k}()` and{}", if k % 12 == 11 { ".\n\n" } else { " " }),
                _ if k % 12 == 11 => "word.\n\n".to_string(),
                _ => "word ".to_string(),
            };
            let chunk = json!({"choices": [{"index": 0, "delta": {"content": piece}, "finish_reason": null}]});
            if s.write_all(format!("data: {chunk}\n\n").as_bytes()).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(ms));
        }
        let last = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 512, "completion_tokens": n}});
        let _ = s.write_all(format!("data: {last}\n\ndata: [DONE]\n\n").as_bytes());
        return;
    }
    let mut pieces = 0u64;
    let thoughts = if ask.contains("[[think]]") { pieces_of(THOUGHTS) } else { vec![] };
    let words = pieces_of(reply);
    let cut = if ask.contains("[[drop]]") { words.len() / 2 } else { usize::MAX };
    let all = thoughts.iter().map(|t| ("reasoning_content", t)).chain(words.iter().map(|w| ("content", w)));
    for (i, (field, piece)) in all.enumerate() {
        if i == thoughts.len() + cut.min(words.len()) && cut != usize::MAX {
            return; // `[[drop]]`: the connection is lost halfway
        }
        let chunk = json!({"choices": [{"index": 0, "delta": {field: piece}, "finish_reason": null}]});
        if s.write_all(format!("data: {chunk}\n\n").as_bytes()).is_err() {
            return; // stopped: the client closed the connection
        }
        pieces += 1;
        std::thread::sleep(Duration::from_millis(pace));
    }
    let tps = if pace == 0 { 0.0 } else { 1000.0 / pace as f64 };
    let last = json!({
        "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 512, "completion_tokens": pieces, "completion_tokens_details": {"reasoning_tokens": thoughts.len().min(pieces as usize)}},
        "timings": {"predicted_per_second": tps},
    });
    let _ = s.write_all(format!("data: {last}\n\ndata: [DONE]\n\n").as_bytes());
}

/// A request that isn't streamed: the title, the summary that compacts a chat, a memory fact.
fn answer(mut s: TcpStream, req: &Value) {
    let all = req["messages"].as_array().map(|ms| ms.iter().map(|m| m["content"].to_string()).collect::<String>()).unwrap_or_default();
    let text = if all.contains("title for this conversation") {
        "Scripted title"
    } else if all.contains("Summarize our conversation") {
        // (a chat with a slow reply in it gets a slow summary: what the window shows meanwhile)
        if all.contains("[[slow]]") {
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
        "- The user asked for scripted replies and got them."
    } else if all.contains("memory note") {
        "Likes scripted replies."
    } else {
        "A scripted answer."
    };
    let body = json!({
        "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 100, "completion_tokens": 12},
    })
    .to_string();
    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

/// Reads one whole request (headers and body), so closing the socket ends the answer cleanly: its
/// path, and its body.
fn read_request(s: &TcpStream) -> std::io::Result<(String, Vec<u8>)> {
    let mut r = BufReader::new(s);
    let (mut line, mut len) = (String::new(), 0usize);
    r.read_line(&mut line)?;
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok((path, body))
}

/// The reply a message asks for by its marker.
pub fn named_reply(ask: &str) -> Option<String> {
    if let Some((_, words)) = ask.split_once("[[say]]") {
        return Some(words.trim_start().replace("\\n", "\n"));
    }
    let replies = [("[[artifact]]", ARTIFACT), ("[[code]]", CODE), ("[[page]]", ARTIFACT.split_once("\n\n").unwrap_or_default().1), ("[[table]]", TABLE)];
    replies.into_iter().find(|(m, _)| ask.contains(m)).map(|(_, r)| r.to_string())
}

/// Token-sized pieces: up to four characters, ending after a space when there is one.
pub fn pieces_of(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in text.chars() {
        cur.push(c);
        if c == ' ' || c == '\n' || cur.chars().count() >= 4 {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

const THOUGHTS: &str = "The user wants a short answer. I'll think it over for a moment, then reply in one line.";

const SHORT: &str = "Here is a short scripted reply, written in a few small pieces so it streams for a moment.";

/// `[[artifact]]`: a page in an artifact block, between two lines of text.
const ARTIFACT: &str = "Here it is: a timer you can keep open.\n\n<artifact id=\"pomodoro-timer\" type=\"html\" title=\"Pomodoro timer\">\n<!DOCTYPE html>\n<html>\n<body style=\"font-family: sans-serif\">\n<h1 id=\"t\">25:00</h1>\n<button onclick=\"start()\">Start</button>\n<script>\nlet left = 25 * 60;\nfunction start() {\n  setInterval(() => {\n    left -= 1;\n    document.getElementById('t').textContent = Math.floor(left / 60) + ':' + String(left % 60).padStart(2, '0');\n  }, 1000);\n}\n</script>\n</body>\n</html>\n</artifact>\n\nSpace starts it.";

/// `[[code]]`: a code block and nothing else.
const CODE: &str = "```python\nimport time\n\nfor left in range(10, 0, -1):\n    print(left)\n    time.sleep(1)\nprint(\"Go\")\n```";

/// `[[table]]`: a table and nothing else.
const TABLE: &str = "| Planet | Moons | Day |\n|:--|--:|--:|\n| Mars | 2 | 24.6 h |\n| Jupiter | 97 | 9.9 h |\n| Saturn | 274 | 10.7 h |\n";

const REPLIES: &[&str] = &[
    r#"## Reading a file line by line in Rust

The simplest way is `BufReader::lines`, which hands you one `String` per line and handles the
buffering for you:

```rust
use std::fs::File;
use std::io::{self, BufRead, BufReader};

fn main() -> io::Result<()> {
    let file = File::open("notes.txt")?;
    for (n, line) in BufReader::new(file).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        println!("{:>4}: {}", n + 1, line);
    }
    Ok(())
}
```

A few things worth knowing:

1. **Errors per line.** Each item is an `io::Result<String>`, so a bad UTF-8 sequence stops you
   at that line instead of panicking.
2. **Allocation.** `lines()` allocates a new `String` for every line. For big files, reuse one
   buffer with `read_line`:

   ```rust
   let mut buf = String::new();
   while reader.read_line(&mut buf)? > 0 {
       handle(&buf);
       buf.clear();
   }
   ```

3. **Line endings.** `lines()` strips `\n` and `\r\n`; `read_line` keeps them.

| Approach | Allocates per line | Keeps line ending |
|:--|:--:|:--:|
| `lines()` | yes | no |
| `read_line` | no (reused buffer) | yes |
| `split(b'\n')` | yes (`Vec<u8>`) | no |

> If the file might not be UTF-8 at all, read bytes with `split(b'\n')` and decode with
> `String::from_utf8_lossy` where you need text.

See the [`BufRead` docs](https://doc.rust-lang.org/std/io/trait.BufRead.html) for the rest.
"#,
    // (starts with its code: a reply's first row changes its kind as it streams)
    r#"```python
import os
import time
from pathlib import Path

def watch(folder: str, every: float = 1.0) -> None:
    seen = set(os.listdir(folder))
    print(f"Watching {folder} ({len(seen)} files already there)")
    while True:
        time.sleep(every)
        now = set(os.listdir(folder))
        for name in sorted(now - seen):
            size = Path(folder, name).stat().st_size
            print(f"+ {name}  ({size:,} bytes)")
        for name in sorted(seen - now):
            print(f"- {name}")
        seen = now

if __name__ == "__main__":
    watch(os.path.expanduser("~/Downloads"))
```

### How it works

It watches a folder and prints new files as they appear, with the standard library only.

- It keeps the set of names it has **already seen**, and every second compares it with what's
  in the folder now.
- *New* names are printed with a `+` and their size; names that disappeared get a `-`.
- It polls, so it's simple and works everywhere, but a file that appears and disappears within
  one interval is missed.

If you need events instead of polling, `watchdog` gives you `on_created` / `on_deleted`
callbacks on Linux (inotify), macOS (FSEvents) and Windows:

```bash
pip install watchdog
watchmedo log --patterns="*" --recursive ~/Downloads
```

- [x] standard library only
- [x] works on Linux, macOS and Windows
- [ ] catches files that live less than a second
"#,
    r#"Sure — here's a small interactive page: a pomodoro timer with start, pause and reset.

<artifact id="pomodoro" type="html" title="Pomodoro timer">
<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<style>
  body { font-family: system-ui, sans-serif; background: #1d1d22; color: #eee; display: grid; place-items: center; height: 100vh; margin: 0; }
  .t { font-size: 72px; font-variant-numeric: tabular-nums; letter-spacing: 2px; }
  button { font-size: 16px; margin: 6px; padding: 8px 18px; border-radius: 8px; border: 0; background: #e58fbd; color: #1d1d22; cursor: pointer; }
</style>
</head>
<body>
<div>
  <div class="t" id="t">25:00</div>
  <div><button id="go">Start</button><button id="reset">Reset</button></div>
</div>
<script>
  let left = 25 * 60, timer = null;
  const show = () => t.textContent = String(Math.floor(left / 60)).padStart(2, "0") + ":" + String(left % 60).padStart(2, "0");
  go.onclick = () => {
    if (timer) { clearInterval(timer); timer = null; go.textContent = "Start"; return; }
    timer = setInterval(() => { left = Math.max(0, left - 1); show(); }, 1000);
    go.textContent = "Pause";
  };
  reset.onclick = () => { left = 25 * 60; show(); };
</script>
</body>
</html>
</artifact>

Click **Start** to count down from 25 minutes; **Reset** puts it back. The timer keeps
running while the page is open, and it doesn't need the network.
"#,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_put_the_reply_back_together_on_char_boundaries() {
        for r in REPLIES {
            let p = pieces_of(r);
            assert_eq!(p.concat(), *r);
            assert!(p.iter().all(|s| s.chars().count() <= 4));
        }
        assert_eq!(pieces_of("héllo wörld"), ["héll", "o ", "wörl", "d"]);
    }
}
