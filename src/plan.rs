//! Plan mode, apart from the gate: LLM Panel's own MCP server, the texts the agent gets back from
//! it, and the note that goes with each message sent in Plan mode.
//!
//! The server (`llm-panel jcode-mcp`, hidden) gives every Code-screen session three tools:
//! `ask_user`, a question for the user, `present_plan`, a plan for the user to approve, and
//! `screenshot`, which the panel takes (`shot.rs`) because it runs on the user's desktop. jcode
//! starts one per session from `$JCODE_HOME/mcp.json`. For each call it connects to the panel's
//! plan socket ([`SOCK_ENV`]), sends one JSON line `{"tool": …, "input": …}` and waits for one
//! line back, `{"text": …, "error": bool}`: the user's answer, which becomes the tool's result.
//! The panel decides everything else (which session and step the call belongs to, whether it is
//! shown at all). A panel that is gone or hangs up gives an error result, never a hang.
use crate::agent::ApprovalMode;
use crate::platform::ipc::Stream;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The hidden subcommand that runs the server.
pub const MCP_ARG: &str = "jcode-mcp";
/// Where the server finds the panel's plan socket. Also read by the panel itself, so a test
/// instance can use a socket of its own.
pub const SOCK_ENV: &str = "LLM_PANEL_PLAN_SOCK";
/// `dsh` when DeepSeek Harness runs the server: it offers the screenshot tool only (dsh asks
/// questions and shows plans with its own tools, which reach the same cards).
pub const AGENT_ENV: &str = "LLM_PANEL_MCP_AGENT";
/// The server's name in jcode: its tools are `mcp__llm_panel__ask_user`,
/// `mcp__llm_panel__present_plan` and `mcp__llm_panel__screenshot`. Kept free for it: a server
/// of the user's or a project's with this name is given another.
pub const SERVER: &str = "llm_panel";
pub const ASK_TOOL: &str = "ask_user";
pub const PLAN_TOOL: &str = "present_plan";
pub const SHOT_TOOL: &str = "screenshot";
/// All of the server's tools (the screen doesn't count them among the user's MCP tools).
pub const TOOL_NAMES: [&str; 3] = [ASK_TOOL, PLAN_TOOL, SHOT_TOOL];
/// The most one request or answer line may hold.
const LINE_CAP: u64 = 1 << 20;
/// The most options a question may offer, and the longest option shown.
pub const MAX_OPTIONS: usize = 9;
const OPTION_CAP: usize = 300;

// ======================================================================= what the agent is told

/// Where the note after a message sent in Plan mode starts (it runs to the end of the message).
const NOTE_TAG: &str = "\n\n[LocalLM: Plan mode is on.";

/// The note after each message sent in Plan mode (after it, so a title made from the message's
/// start is the user's words).
pub const NOTE: &str = "[LocalLM: Plan mode is on. It is read-only: you can read files, search and run read-only commands, but edits, writes and other commands are blocked until the user approves a plan. Explore the code to understand the task. If something is unclear or there is a real choice to make, ask the user with the ask_user tool. When you know what to do, call present_plan with a concrete plan: what you will change, in which files, and how you will check that it works. Do not build anything yet.]";

/// A message as sent in Plan mode.
pub fn with_note(text: &str) -> String {
    format!("{text}\n\n{NOTE}")
}

/// A message without the Plan mode note, if it has one.
pub fn strip_note(content: &str) -> Option<&str> {
    content.rfind(NOTE_TAG).map(|i| &content[..i])
}

/// What the agent gets when the user answers a question.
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

/// What the agent gets when the user approves its plan and builds in `mode`.
pub fn approved(mode: ApprovalMode) -> String {
    let how = match mode {
        ApprovalMode::Ask => "the user approves each edit and command as you go",
        ApprovalMode::Review => "edits and commands run without asking, and the user reviews the changed files at the end",
        ApprovalMode::Turbo | ApprovalMode::Plan => "edits and commands run without asking",
    };
    format!(
        "{APPROVED} LocalLM has left Plan mode and is now in {} mode: {how}. Build it now, following the plan step by step. Keep your todo list up to date, and say what you did when you are done.",
        mode_name(mode)
    )
}

/// The mode an approved plan's result names, if it is one.
pub fn approved_in(result: &str) -> Option<ApprovalMode> {
    let rest = result.strip_prefix(APPROVED)?;
    ApprovalMode::BUILD.into_iter().find(|m| rest.contains(&format!("now in {} mode", mode_name(*m))))
}

/// What the agent gets when the user wants changes to its plan (with what they said, if they did).
pub fn keep(feedback: Option<&str>) -> String {
    match feedback.map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => format!(
            "{KEEP} What they said: {f}\n\nYou are still in Plan mode, which is read-only. Look into whatever this needs, ask with ask_user if something is unclear, then call present_plan again with the revised plan."
        ),
        None => format!(
            "{KEEP} They will say what to change in their next message. End your turn now: say in one line that you are waiting for their feedback, and do not call present_plan again until they reply."
        ),
    }
}

/// What the user said when they kept planning, if the result is that and they said something.
pub fn feedback_in(result: &str) -> Option<&str> {
    let rest = result.strip_prefix(KEEP)?.trim_start().strip_prefix("What they said: ")?;
    Some(rest.split_once("\n\nYou are still in Plan mode").map_or(rest, |(f, _)| f).trim())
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

/// `present_plan` outside Plan mode.
pub const NOT_PLANNING: &str = "LocalLM is not in Plan mode, so the plan needs no approval: carry on with the task.";
/// The user stopped the task while the question was open.
pub const STOPPED: &str = "The user stopped the task before answering.";
/// The turn ended, or the call was closed, while the question was open.
pub const ENDED: &str = "The question was closed before the user answered.";
/// LLM Panel quit while the question was open.
pub const CLOSED: &str = "LocalLM closed before the user answered.";
/// A request the panel can't place.
pub const UNMATCHED: &str = "LocalLM couldn't match this call to one it let through, so the user wasn't asked.";
/// No panel to ask.
const GONE: &str = "LocalLM isn't answering, so the user couldn't be asked. Carry on without the answer, or ask in your reply.";

// ======================================================================= the tools

/// The tools offered: all three for jcode, the screenshot alone for dsh (whose `read` reads text,
/// so the picture is read with `read_image`).
fn tools_for(dsh: bool) -> Value {
    let all = tools();
    if !dsh {
        return all;
    }
    let mut shot = all.as_array().and_then(|a| a.iter().find(|t| t["name"] == SHOT_TOOL)).cloned().unwrap_or(Value::Null);
    if let Some(d) = shot["description"].as_str() {
        shot["description"] = json!(d.replace("call the read tool on the smaller copy", "call read_image on the smaller copy"));
    }
    json!([shot])
}

fn tools() -> Value {
    json!([
        {
            "name": ASK_TOOL,
            "description": "Ask the user a question and wait for the answer. Use it when you need a decision or a fact only the user has, instead of guessing, above all while planning. When the answer is a choice, give 2 to 5 short options (the user can also type their own answer). One question per call.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question": { "type": "string", "description": "The question, in one or two sentences." },
                    "options": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Short answers to pick from, 2 to 5. Leave out for an open question."
                    }
                },
                "required": ["question"]
            }
        },
        {
            "name": PLAN_TOOL,
            "description": "Plan mode only: show the user your finished plan and ask for approval to build it. Call it once you have explored enough and settled open questions with ask_user. Write the plan in Markdown: the goal, the files you will change and how, and how you will check that it works. Then wait: the user approves it (and you can edit files and run commands) or asks for changes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plan": { "type": "string", "description": "The plan, in Markdown." }
                },
                "required": ["plan"]
            }
        },
        {
            "name": SHOT_TOOL,
            "description": "Take a screenshot of the user's whole screen (every monitor) and save it as a PNG file. Use it when the user asks you to look at, check or show something on their screen or in an app they have open (a browser page, a window, an error), or when you need to see how something you built looks on their desktop. It works on Linux (Wayland and X11) and Windows: don't write your own screenshot code or install screenshot programs. LocalLM's own window is usually in front when you call it: if the user wants another app on the screenshot, ask them to bring it to the front and pass delay_seconds (5 is usually enough). The result gives the saved file and a smaller copy: call the read tool on the smaller copy to see the picture.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "delay_seconds": { "type": "number", "minimum": 0, "maximum": crate::shot::MAX_DELAY, "description": "Seconds to wait before taking it (default 0), so the user can bring the right window to the front." }
                }
            }
        }
    ])
}

/// What a call asks: the question and its options, or the plan. `None` if it asks nothing.
pub fn read_input(tool: &str, input: &Value) -> Option<(String, Vec<String>)> {
    let text = |k: &str| input[k].as_str().map(str::trim).filter(|t| !t.is_empty()).map(String::from);
    match tool {
        ASK_TOOL => {
            let options = input["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| o.as_str().map(str::trim).filter(|o| !o.is_empty()))
                .map(|o| if o.chars().count() > OPTION_CAP { format!("{}…", o.chars().take(OPTION_CAP - 1).collect::<String>()) } else { o.to_string() })
                .take(MAX_OPTIONS)
                .collect();
            Some((text("question")?, options))
        }
        PLAN_TOOL => Some((text("plan")?, vec![])),
        _ => None,
    }
}

// ======================================================================= the server

/// `llm-panel jcode-mcp`: the MCP server on stdin and stdout. Never returns.
pub fn mcp_main() -> ! {
    let sock = std::env::var_os(SOCK_ENV).map(PathBuf::from);
    let out: Arc<Mutex<dyn Write + Send>> = Arc::new(Mutex::new(std::io::stdout()));
    let dsh = std::env::var(AGENT_ENV).is_ok_and(|a| a == "dsh");
    serve_for(std::io::stdin().lock(), out, sock, dsh);
    std::process::exit(0)
}

/// Answers the JSON-RPC requests on `input`, one per line, until it ends. Tool calls are answered
/// on threads of their own (a question can wait for hours), so pings are answered meanwhile.
pub fn serve(input: impl BufRead, out: Arc<Mutex<dyn Write + Send>>, sock: Option<PathBuf>) {
    serve_for(input, out, sock, false)
}

/// [`serve`], for DeepSeek Harness's agent when `dsh` (the screenshot tool only).
pub fn serve_for(input: impl BufRead, out: Arc<Mutex<dyn Write + Send>>, sock: Option<PathBuf>, dsh: bool) {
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
            "tools/list" => send(&out, reply(json!({ "tools": tools_for(dsh) }))),
            "resources/list" => send(&out, reply(json!({ "resources": [] }))),
            "resources/templates/list" => send(&out, reply(json!({ "resourceTemplates": [] }))),
            "prompts/list" => send(&out, reply(json!({ "prompts": [] }))),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or_default().to_string();
                let args = msg["params"]["arguments"].clone();
                let (out, sock) = (out.clone(), sock.clone());
                let call = std::thread::Builder::new().name("mcp-call".into()).spawn(move || {
                    let (text, error) = match read_input(&name, &args) {
                        _ if dsh && name != SHOT_TOOL => (format!("There is no tool called {name}."), true),
                        Some(_) => ask_panel(sock.as_deref(), &name, &args),
                        None if name == SHOT_TOOL => match crate::shot::delay(&args) {
                            Ok(_) => ask_panel(sock.as_deref(), &name, &args),
                            Err(e) => (e, true),
                        },
                        None if name == ASK_TOOL => ("ask_user needs a question.".to_string(), true),
                        None if name == PLAN_TOOL => ("present_plan needs the plan.".to_string(), true),
                        None => (format!("There is no tool called {name}."), true),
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
    // (in tests the caller waits for the answers; jcode ends the process instead)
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

/// Two calls' arguments are the same, `intent` aside (jcode may add one to a tool's input).
pub fn same_args(a: &Value, b: &Value) -> bool {
    let strip = |v: &Value| match v {
        Value::Object(m) => Value::Object(m.iter().filter(|(k, _)| k.as_str() != "intent").map(|(k, v)| (k.clone(), v.clone())).collect()),
        v => v.clone(),
    };
    strip(a) == strip(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::ipc::Listener;

    #[test]
    fn the_note_comes_off_again() {
        let sent = with_note("Add a --verbose flag");
        assert!(sent.starts_with("Add a --verbose flag\n\n[LocalLM: Plan mode is on.") && sent.ends_with(']'));
        assert_eq!(strip_note(&sent), Some("Add a --verbose flag"));
        assert_eq!(strip_note("Add a --verbose flag"), None);
        // a note of an earlier wording still comes off, and only the last one
        assert_eq!(strip_note("hi\n\n[LocalLM: Plan mode is on. Older words.]"), Some("hi"));
        let quoted = format!("Why does it say {NOTE_TAG:?}?");
        assert_eq!(strip_note(&with_note(&quoted)), Some(quoted.as_str()));
    }

    #[test]
    fn answers_say_what_the_user_chose() {
        assert_eq!(answer_in(&answered("Postgres")), Some("Postgres"));
        for m in ApprovalMode::BUILD {
            assert_eq!(approved_in(&approved(m)), Some(m), "{m:?}");
        }
        assert_eq!(approved_in(&keep(None)), None);
        assert!(keep(Some("use a HashMap")).contains("use a HashMap"));
        assert!(keep(Some("  ")).contains("next message"));
        assert_eq!(feedback_in(&keep(Some(" use a HashMap "))), Some("use a HashMap"));
        assert_eq!(feedback_in(&keep(None)), None);
        assert_eq!(feedback_in(&approved(ApprovalMode::Ask)), None);
    }

    #[test]
    fn calls_are_read_and_checked() {
        let (q, opts) = read_input(ASK_TOOL, &json!({"question": " Which one? ", "options": ["A", "", "B", 3]})).unwrap();
        assert_eq!((q.as_str(), opts), ("Which one?", vec!["A".to_string(), "B".to_string()]));
        assert!(read_input(ASK_TOOL, &json!({"options": ["A"]})).is_none());
        assert!(read_input(PLAN_TOOL, &json!({"plan": "  "})).is_none());
        let many: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        assert_eq!(read_input(ASK_TOOL, &json!({"question": "n?", "options": many})).unwrap().1.len(), MAX_OPTIONS);
        assert!(same_args(&json!({"question": "q", "intent": "ask"}), &json!({"question": "q"})));
        assert!(!same_args(&json!({"question": "q"}), &json!({"question": "r"})));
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
        assert_eq!(names, TOOL_NAMES);
        assert_eq!(got[2]["result"], json!({}));
        assert_eq!(got[3]["error"]["code"], -32601);
    }

    #[test]
    fn a_question_waits_for_the_panel_and_fails_cleanly_without_it() {
        let call = |id: u64| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": ASK_TOOL, "arguments": {"question": "Tabs or spaces?", "options": ["Tabs", "Spaces"]}}});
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
            reply(&c, &answered(input["options"][1].as_str().unwrap()), false);
            tool
        });
        let got = run(&[call(2)], Some(sock.clone()));
        assert_eq!(panel.join().unwrap(), ASK_TOOL);
        assert_eq!(got[0]["id"], 2);
        assert_eq!(got[0]["result"]["isError"], false);
        assert_eq!(got[0]["result"]["content"][0]["text"], "The user answered: Spaces");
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
        // a call that asks nothing never reaches the panel
        let got = run(&[json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": PLAN_TOOL, "arguments": {}}})], Some(sock));
        assert_eq!(got[0]["result"]["isError"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
