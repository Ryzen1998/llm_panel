//! `llm-panel jcode-mcp`, LLM Panel's own MCP server (Plan mode's `ask_user` and `present_plan`,
//! and `screenshot`), run as jcode runs it: JSON-RPC over stdio, with the panel's plan socket in its environment. A
//! question goes to the panel and the user's answer comes back as the tool's result, while the
//! server keeps answering jcode; without a panel, a call fails at once instead of hanging.
#[allow(dead_code, unused_imports)]
#[path = "../src/platform/mod.rs"]
mod platform;

use platform::ipc::Listener;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_llm-panel");

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lpm-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The server with a clean environment, as jcode starts it (on Windows also with no window).
fn server(sock: &Path) -> (Child, ChildStdin, BufReader<ChildStdout>) {
    let mut cmd = Command::new(BIN);
    cmd.arg("jcode-mcp").env_clear().env("LLM_PANEL_PLAN_SOCK", sock).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().unwrap();
    let stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    (child, stdin, stdout)
}

fn send(stdin: &mut ChildStdin, msg: Value) {
    stdin.write_all(format!("{msg}\n").as_bytes()).unwrap();
    stdin.flush().unwrap();
}

fn call(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn read(out: &mut BufReader<ChildStdout>) -> Value {
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))
}

fn start(stdin: &mut ChildStdin, out: &mut BufReader<ChildStdout>) {
    send(stdin, call(1, "initialize", json!({"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "jcode", "version": "1"}})));
    let r = read(out);
    assert_eq!(r["id"], 1);
    assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
    assert!(r["result"]["capabilities"]["tools"].is_object());
    send(stdin, json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
}

/// The server ends by itself once jcode closes its stdin.
fn ends(child: &mut Child) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) {
        if let Ok(Some(st)) = child.try_wait() {
            return st.success();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    false
}

#[test]
fn a_question_goes_to_the_panel_and_its_answer_comes_back() {
    let d = dir("ask");
    let sock = d.join("plan.sock");
    let l = Listener::bind(&sock).unwrap();
    // the panel: takes the question, and answers when the user has (a moment later)
    let panel = std::thread::spawn(move || {
        let (c, _) = l.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&c).read_line(&mut line).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        (&c).write_all(b"{\"text\": \"The user answered: B\", \"error\": false}\n").unwrap();
        line
    });
    let (mut child, mut stdin, mut out) = server(&sock);
    start(&mut stdin, &mut out);
    send(&mut stdin, call(2, "tools/list", json!({})));
    let r = read(&mut out);
    let names: Vec<&str> = r["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(names, ["ask_user", "present_plan", "screenshot"]);
    send(&mut stdin, call(3, "tools/call", json!({"name": "ask_user", "arguments": {"question": "A or B?", "options": ["A", "B"]}})));
    // jcode still gets its answers while the question waits
    send(&mut stdin, call(4, "ping", json!({})));
    let r = read(&mut out);
    assert_eq!((r["id"].as_u64(), r["result"].is_object()), (Some(4), true), "{r}");
    let r = read(&mut out);
    assert_eq!(r["id"], 3);
    assert_eq!(r["result"]["content"][0]["text"], "The user answered: B");
    assert_eq!(r["result"]["isError"], false);
    let asked: Value = serde_json::from_str(&panel.join().unwrap()).unwrap();
    assert_eq!(asked["tool"], "ask_user");
    assert_eq!(asked["input"]["options"], json!(["A", "B"]));
    drop(stdin);
    assert!(ends(&mut child));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn without_a_panel_a_call_fails_at_once() {
    let d = dir("nopanel");
    let (mut child, mut stdin, mut out) = server(&d.join("missing.sock"));
    start(&mut stdin, &mut out);
    let t0 = Instant::now();
    send(&mut stdin, call(2, "tools/call", json!({"name": "present_plan", "arguments": {"plan": "1. Do it"}})));
    let r = read(&mut out);
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert!(!r["result"]["content"][0]["text"].as_str().unwrap_or("").is_empty());
    // what isn't MCP gets an error, not silence
    send(&mut stdin, call(3, "no/such/method", json!({})));
    assert_eq!(read(&mut out)["error"]["code"], -32601);
    drop(stdin);
    assert!(ends(&mut child));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_panel_that_hangs_up_gives_an_error_result() {
    let d = dir("hangup");
    let sock = d.join("plan.sock");
    let l = Listener::bind(&sock).unwrap();
    let panel = std::thread::spawn(move || {
        let (c, _) = l.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&c).read_line(&mut line).unwrap();
        // LLM Panel quits without answering
        drop(c);
    });
    let (mut child, mut stdin, mut out) = server(&sock);
    start(&mut stdin, &mut out);
    send(&mut stdin, call(2, "tools/call", json!({"name": "ask_user", "arguments": {"question": "Still there?"}})));
    let r = read(&mut out);
    assert_eq!(r["result"]["isError"], true, "{r}");
    panel.join().unwrap();
    drop(stdin);
    assert!(ends(&mut child));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_screenshot_is_taken_by_the_panel_and_a_bad_delay_never_gets_there() {
    let d = dir("shot");
    let sock = d.join("plan.sock");
    let l = Listener::bind(&sock).unwrap();
    // the panel takes it (here: says where it would be) and answers
    let panel = std::thread::spawn(move || {
        let (c, _) = l.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&c).read_line(&mut line).unwrap();
        (&c).write_all(b"{\"text\": \"Took a screenshot. Small copy: /x/s-small.png\", \"error\": false}\n").unwrap();
        line
    });
    let (mut child, mut stdin, mut out) = server(&sock);
    start(&mut stdin, &mut out);
    send(&mut stdin, call(2, "tools/list", json!({})));
    let tools = read(&mut out)["result"]["tools"].clone();
    let shot = tools.as_array().unwrap().iter().find(|t| t["name"] == "screenshot").unwrap().clone();
    assert!(shot["description"].as_str().unwrap().contains("call the read tool on the smaller copy"));
    assert_eq!(shot["inputSchema"]["properties"]["delay_seconds"]["maximum"], 30);
    send(&mut stdin, call(3, "tools/call", json!({"name": "screenshot", "arguments": {"delay_seconds": 31}})));
    let r = read(&mut out);
    assert_eq!((r["id"].as_u64(), &r["result"]["isError"]), (Some(3), &json!(true)), "{r}");
    send(&mut stdin, call(4, "tools/call", json!({"name": "screenshot", "arguments": {}})));
    let r = read(&mut out);
    assert_eq!(r["id"], 4);
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(r["result"]["content"][0]["text"], "Took a screenshot. Small copy: /x/s-small.png");
    let asked: Value = serde_json::from_str(&panel.join().unwrap()).unwrap();
    assert_eq!((asked["tool"].as_str(), &asked["input"]), (Some("screenshot"), &json!({})));
    drop(stdin);
    assert!(ends(&mut child));
    let _ = std::fs::remove_dir_all(d);
}
