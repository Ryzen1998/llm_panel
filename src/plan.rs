//! What goes between the agent and the user apart from the gate: LocalLM's own MCP server, and the
//! words a question's or plan's answer is given in.
//!
//! The server (`locallm code-mcp`, hidden) gives every Code-screen session one tool, `screenshot`,
//! which the panel takes (`shot.rs`) because it runs on the user's desktop. dsh starts it
//! (`dsh::mcp`). For each call it connects to the panel's socket ([`SOCK_ENV`]), sends one JSON line
//! `{"tool": …, "input": …}` and waits for one line back, `{"text": …, "error": bool}`, which becomes
//! the tool's result. A panel that is gone or hangs up gives an error result, never a hang.
//!
//! Questions and plans are dsh's own tools (`ask_user_question`, `exit_plan_mode`). The screen's
//! answer goes to the backend as [`answered`], [`approved`] or [`keep`] say it.
use crate::agent::ApprovalMode;
use crate::platform::ipc::Stream;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The hidden subcommand that runs the server.
pub const MCP_ARG: &str = "code-mcp";
/// Where the server finds the panel's plan socket. Also read by the panel itself, so a test
/// instance can use a socket of its own.
pub const SOCK_ENV: &str = "LLM_PANEL_PLAN_SOCK";
/// The server's name: its tool is `mcp__llm_panel__screenshot`. Kept free for it: a server of the
/// user's or a project's with this name is given another.
pub const SERVER: &str = "llm_panel";
pub const SHOT_TOOL: &str = "screenshot";
/// The most one request or answer line may hold.
const LINE_CAP: u64 = 1 << 20;
/// The most options a question may offer.
pub const MAX_OPTIONS: usize = 9;

// ======================================================================= answers

/// The user answers a question.
pub fn answered(text: &str) -> String {
    format!("The user answered: {text}")
}

/// The answer a question's result starts with, if it was answered.
pub fn answer_in(result: &str) -> Option<&str> {
    result.strip_prefix("The user answered: ").map(str::trim)
}

/// How a plan's result starts when the user approved it.
pub const APPROVED: &str = "The user approved the plan.";
/// How a plan's result starts when the user wants changes.
pub const KEEP: &str = "The user wants to keep planning.";

fn mode_name(m: ApprovalMode) -> &'static str {
    match m {
        ApprovalMode::Ask => "Ask",
        ApprovalMode::Review => "Review",
        ApprovalMode::Turbo => "Turbo",
        ApprovalMode::Plan => "Plan",
    }
}

/// The user approves a plan and builds in `mode`.
pub fn approved(mode: ApprovalMode) -> String {
    format!("{APPROVED} LocalLM has left Plan mode and is now in {} mode.", mode_name(mode))
}

/// The mode an approved plan's result names, if it is one.
pub fn approved_in(result: &str) -> Option<ApprovalMode> {
    let rest = result.strip_prefix(APPROVED)?;
    ApprovalMode::BUILD.into_iter().find(|m| rest.contains(&format!("now in {} mode", mode_name(*m))))
}

/// The user wants changes to a plan (with what they said, if they did).
pub fn keep(feedback: Option<&str>) -> String {
    match feedback.map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => format!("{KEEP} What they said: {f}"),
        None => KEEP.into(),
    }
}

/// What the user said when they kept planning, if the result is that and they said something.
pub fn feedback_in(result: &str) -> Option<&str> {
    Some(result.strip_prefix(KEEP)?.trim_start().strip_prefix("What they said: ")?.trim())
}

/// What dsh says when the user sent its plan back (its `exit_plan_mode` ends as an error then, though
/// nothing failed): what they said, or `None` within.
pub fn dsh_sent_back(result: &str) -> Option<Option<&str>> {
    if let Some((_, rest)) = result.split_once("The user chose to keep planning; ") {
        return Some(rest.strip_prefix("their feedback: ").map(str::trim).filter(|f| !f.is_empty()));
    }
    result.contains("The user dismissed the plan review to reply in their own words").then_some(None)
}

/// How dsh's `exit_plan_mode` answers once the user approved.
pub const DSH_APPROVED: &str = "Plan approved";

// ======================================================================= what a call gets when it fails

/// The call was closed before the panel answered.
const ENDED: &str = "The question was closed before the user answered.";
/// A request the panel can't place.
pub const UNMATCHED: &str = "LocalLM couldn't match this call to one it let through, so the user wasn't asked.";
/// No panel to ask.
const GONE: &str = "LocalLM isn't answering, so the user couldn't be asked. Carry on without the answer, or ask in your reply.";

// ======================================================================= the tool

/// The server's tools.
fn tools() -> Value {
    json!([
        {
            "name": SHOT_TOOL,
            "description": "Take a screenshot of the user's whole screen (every monitor) and save it as a PNG file. Use it when the user asks you to look at, check or show something on their screen or in an app they have open (a browser page, a window, an error), or when you need to see how something you built looks on their desktop. It works on Linux (Wayland and X11) and Windows: don't write your own screenshot code or install screenshot programs. LocalLM's own window is usually in front when you call it: if the user wants another app on the screenshot, ask them to bring it to the front and pass delay_seconds (5 is usually enough). The result gives the saved file and a smaller copy: call read_image on the smaller copy to see the picture.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "delay_seconds": { "type": "number", "minimum": 0, "maximum": crate::shot::MAX_DELAY, "description": "Seconds to wait before taking it (default 0), so the user can bring the right window to the front." }
                }
            }
        }
    ])
}

// ======================================================================= the server

/// `locallm code-mcp`: the MCP server on stdin and stdout. Never returns.
pub fn mcp_main() -> ! {
    let sock = std::env::var_os(SOCK_ENV).map(PathBuf::from);
    let out: Arc<Mutex<dyn Write + Send>> = Arc::new(Mutex::new(std::io::stdout()));
    serve(std::io::stdin().lock(), out, sock);
    std::process::exit(0)
}

/// Answers the JSON-RPC requests on `input`, one per line, until it ends. Tool calls are answered
/// on threads of their own (a screenshot can wait for the user), so pings are answered meanwhile.
pub fn serve(input: impl BufRead, out: Arc<Mutex<dyn Write + Send>>, sock: Option<PathBuf>) {
    let mut calls = vec![];
    for line in input.split(b'\n') {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_slice::<Value>(&line) else {
            if !line.iter().all(u8::is_ascii_whitespace) {
                send(&out, json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } }));
            }
            continue;
        };
        // notifications (no id) need no answer
        let Some(id) = msg.get("id").filter(|v| !v.is_null()).cloned() else { continue };
        let reply = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
        match msg["method"].as_str().unwrap_or_default() {
            "initialize" => {
                let version = msg["params"]["protocolVersion"].as_str().unwrap_or("2024-11-05");
                send(&out, reply(json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "llm-panel", "version": env!("CARGO_PKG_VERSION") },
                })));
            }
            "ping" => send(&out, reply(json!({}))),
            "tools/list" => send(&out, reply(json!({ "tools": tools() }))),
            "resources/list" => send(&out, reply(json!({ "resources": [] }))),
            "resources/templates/list" => send(&out, reply(json!({ "resourceTemplates": [] }))),
            "prompts/list" => send(&out, reply(json!({ "prompts": [] }))),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or_default().to_string();
                let args = msg["params"]["arguments"].clone();
                let (out, sock) = (out.clone(), sock.clone());
                let call = std::thread::Builder::new().name("mcp-call".into()).spawn(move || {
                    let (text, error) = if name != SHOT_TOOL {
                        (format!("There is no tool called {name}."), true)
                    } else {
                        match crate::shot::delay(&args) {
                            Ok(_) => ask_panel(sock.as_deref(), &name, &args),
                            Err(e) => (e, true),
                        }
                    };
                    send(&out, json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": text }], "isError": error } }));
                });
                if let Ok(t) = call {
                    calls.push(t);
                }
            }
            _ => send(&out, json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } })),
        }
    }
    // (in tests the caller waits for the answers; dsh ends the process instead)
    for t in calls {
        let _ = t.join();
    }
}

fn send(out: &Arc<Mutex<dyn Write + Send>>, msg: Value) {
    let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
    let _ = o.write_all(format!("{msg}\n").as_bytes());
    let _ = o.flush();
}

/// Asks the panel on its plan socket and waits for the answer: (text, is it an error).
fn ask_panel(sock: Option<&Path>, tool: &str, input: &Value) -> (String, bool) {
    let Some(sock) = sock else { return (GONE.into(), true) };
    let Ok(mut s) = Stream::connect(sock) else { return (GONE.into(), true) };
    let ask = json!({ "tool": tool, "input": input });
    if s.write_all(format!("{ask}\n").as_bytes()).is_err() {
        return (GONE.into(), true);
    }
    let mut line = String::new();
    let read = BufReader::new((&s).take(LINE_CAP)).read_line(&mut line);
    let v: Value = match read {
        Ok(n) if n > 0 => serde_json::from_str(line.trim()).unwrap_or(Value::Null),
        _ => Value::Null,
    };
    match v["text"].as_str() {
        Some(t) => (t.to_string(), v["error"].as_bool().unwrap_or(false)),
        None => (ENDED.into(), true),
    }
}

/// The panel's answer to one request on the plan socket.
pub fn reply(conn: &Stream, text: &str, error: bool) {
    let _ = conn.set_write_timeout(Some(std::time::Duration::from_secs(2)));
    let mut w = conn;
    let _ = w.write_all(format!("{}\n", json!({ "text": text, "error": error })).as_bytes());
}

/// Reads one request from the plan socket: (tool, input).
pub fn read_request(conn: &Stream) -> Option<(String, Value)> {
    let _ = conn.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let mut line = Vec::new();
    BufReader::new(conn.take(LINE_CAP)).read_until(b'\n', &mut line).ok()?;
    let _ = conn.set_read_timeout(None);
    let v: Value = serde_json::from_slice(&line).ok()?;
    Some((v["tool"].as_str()?.to_string(), v["input"].clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::ipc::Listener;

    #[test]
    fn answers_say_what_the_user_chose() {
        assert_eq!(answer_in(&answered("Postgres")), Some("Postgres"));
        for m in ApprovalMode::BUILD {
            assert_eq!(approved_in(&approved(m)), Some(m), "{m:?}");
        }
        assert_eq!(approved_in(&keep(None)), None);
        assert!(keep(Some("use a HashMap")).contains("use a HashMap"));
        assert_eq!(keep(Some("  ")), keep(None));
        assert_eq!(feedback_in(&keep(Some(" use a HashMap "))), Some("use a HashMap"));
        assert_eq!(feedback_in(&keep(None)), None);
        assert_eq!(feedback_in(&approved(ApprovalMode::Ask)), None);
    }

    fn run(lines: &[Value], sock: Option<PathBuf>) -> Vec<Value> {
        let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
        let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
        let out: Arc<Mutex<dyn Write + Send>> = buf.clone();
        serve(std::io::Cursor::new(input.into_bytes()), out, sock);
        let text = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn the_server_speaks_mcp() {
        let got = run(
            &[
                json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}}}),
                json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
                json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}),
                json!({"jsonrpc": "2.0", "id": 4, "method": "nope"}),
            ],
            None,
        );
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(got[0]["result"]["protocolVersion"], "2025-03-26");
        assert!(got[0]["result"]["capabilities"]["tools"].is_object());
        let names: Vec<&str> = got[1]["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names, [SHOT_TOOL]);
        assert_eq!(got[2]["result"], json!({}));
        assert_eq!(got[3]["error"]["code"], -32601);
    }

    #[test]
    fn a_call_waits_for_the_panel_and_fails_cleanly_without_it() {
        let call = |id: u64| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": SHOT_TOOL, "arguments": {"delay_seconds": 2}}});
        // nobody listening: an error result at once
        let dir = std::env::temp_dir().join(format!("lp-plan-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("plan.sock");
        let got = run(&[call(1)], Some(sock.clone()));
        assert_eq!(got[0]["result"]["isError"], true, "{got:?}");
        // a panel that answers
        let l = Listener::bind(&sock).unwrap();
        let panel = std::thread::spawn(move || {
            let (c, _) = l.accept().unwrap();
            let (tool, input) = read_request(&c).unwrap();
            reply(&c, &format!("Took it after {} s", input["delay_seconds"]), false);
            tool
        });
        let got = run(&[call(2)], Some(sock.clone()));
        assert_eq!(panel.join().unwrap(), SHOT_TOOL);
        assert_eq!(got[0]["id"], 2);
        assert_eq!(got[0]["result"]["isError"], false);
        assert_eq!(got[0]["result"]["content"][0]["text"], "Took it after 2 s");
        // a panel that hangs up without answering
        let _ = std::fs::remove_file(&sock);
        let l = Listener::bind(&sock).unwrap();
        let panel = std::thread::spawn(move || {
            let (c, _) = l.accept().unwrap();
            let _ = read_request(&c);
            drop(c);
        });
        let got = run(&[call(3)], Some(sock.clone()));
        panel.join().unwrap();
        assert_eq!(got[0]["result"]["isError"], true);
        assert_eq!(got[0]["result"]["content"][0]["text"], ENDED);
        // a tool it doesn't have never reaches the panel
        let got = run(&[json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "ask_user", "arguments": {}}})], Some(sock));
        assert_eq!(got[0]["result"]["isError"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
