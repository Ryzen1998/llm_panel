//! Test only: a scripted coding agent with long sessions, for measuring the Code screen (and for
//! `qt/kit/code-long.txt`). With `LLM_PANEL_QT_CODE_SCRIPT` set (and only under
//! `LLM_PANEL_QT_FAKE`) it takes DeepSeek Harness's place: every project lists the sessions named
//! in it, `ROWS[+PICTURES]` separated by commas ("30,300,1200,300+5"), each that many rows long: a
//! message, a file written, a few words, again and again. A message "words N MS" gets N words, one
//! each MS ms ("code", "table", "chips" and "think": N lines, rows, chips or words of a thought);
//! "edits N" writes N more files; "fails" is an edit that fails; `[[code]]`, `[[table]]` and
//! `[[say]]WORDS` are answered as the scripted server answers them; anything else gets a word. No model, no process.
use llm_panel_engine::agent::{Backend, Cmd, Ev, HistoryMessage, HistoryTool, Link, SessionInfo, TodoSnapshot};
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;

/// The sessions asked for, when the hook is on.
pub fn wanted() -> Option<Scripted> {
    crate::hub::testing().then(|| std::env::var("LLM_PANEL_QT_CODE_SCRIPT").ok()).flatten().filter(|s| !s.is_empty()).map(Scripted)
}

pub struct Scripted(String);

/// A session's history: `rows` transcript rows, the first `pics` messages with a picture
/// (`LLM_PANEL_QT_CODE_PIC`).
fn history(rows: usize, pics: usize) -> Vec<HistoryMessage> {
    let pic = std::env::var_os("LLM_PANEL_QT_CODE_PIC").and_then(|p| llm_panel_engine::store::attachment_from_path(std::path::Path::new(&p)).ok());
    let mut out = Vec::with_capacity(rows);
    for i in 0..rows / 3 {
        let mut m = HistoryMessage::new("user", format!("Please change file {i}"), None);
        if let Some(p) = pic.as_ref().filter(|_| i < pics) {
            m.images = vec![("image/jpeg".into(), p.data.clone())];
        }
        out.push(m);
        out.push(HistoryMessage::new("tool", "ok\n".repeat(20), Some(write(i))));
        out.push(HistoryMessage::new("assistant", format!("Done: `src/file_{i}.rs` has the **new lines** now. {}", "It holds what you asked for. ".repeat(i % 9)), None));
    }
    out
}

fn write(i: usize) -> HistoryTool {
    let content: String = (0..60).map(|k| format!("let value_{k} = compute({i}, {k}); // a line of the file\n")).collect();
    HistoryTool { id: format!("c{i}"), name: "write".into(), input: json!({"file_path": format!("src/file_{i}.rs"), "content": content}), background: None }
}

impl Backend for Scripted {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn run(self: Box<Self>, link: Link) {
        let dir = std::env::var("LLM_PANEL_QT_CODE_SCRIPT_DIR").unwrap_or_default();
        let session = |id: &str| SessionInfo { session_id: id.into(), title: Some(format!("Session of {id} rows")), working_dir: Some(dir.clone()), status: "idle".into(), updated_at_ms: Some(llm_panel_engine::dsh::run::now_ms() as i64) };
        // what each session holds beyond its script (rewind cuts it)
        let mut held: HashMap<String, Vec<HistoryMessage>> = HashMap::new();
        for id in self.0.split(',') {
            let (rows, pics) = id.split_once('+').unwrap_or((id, "0"));
            held.insert(id.to_string(), history(rows.parse().unwrap_or(30), pics.parse().unwrap_or(0)));
        }
        let mut made = 100_000;
        link.emit(Ev::HelloOk { server: "scripted/1".into() });
        while let Ok(cmd) = link.recv() {
            match cmd {
                Cmd::ListSessions { .. } => {
                    link.emit(Ev::Sessions { sessions: self.0.split(',').map(session).collect() });
                }
                Cmd::CreateSession { .. } => {
                    held.insert("new".into(), vec![]);
                    link.emit(Ev::Attached { session: session("new") });
                }
                Cmd::AttachSession { session_id } => {
                    link.emit(Ev::Attached { session: session(&session_id) });
                }
                Cmd::GetHistory { session_id } => {
                    link.emit(Ev::History { messages: held.get(&session_id).cloned().unwrap_or_default(), session_id });
                }
                Cmd::GetTodoState { session_id } => {
                    link.emit(Ev::TodoState { session_id, state: TodoSnapshot::default() });
                }
                Cmd::Rewind { session_id, message_index } => {
                    if let Some(h) = held.get_mut(&session_id) {
                        let mut n = 0;
                        let cut = h.iter().position(|m| {
                            n += (m.role != "tool") as usize;
                            n > message_index
                        });
                        h.truncate(cut.unwrap_or(h.len()));
                    }
                    link.emit(Ev::Ok);
                }
                Cmd::SendMessage { session_id, content, .. } => {
                    let words: Vec<&str> = content.split_whitespace().collect();
                    let num = |n: usize, d: u64| words.get(n).and_then(|w| w.parse().ok()).unwrap_or(d);
                    let kept = held.entry(session_id.clone()).or_default();
                    kept.push(HistoryMessage::new("user", content.clone(), None));
                    if words.first() == Some(&"edits") {
                        for _ in 0..num(1, 1) {
                            made += 1;
                            let t = write(made);
                            kept.push(HistoryMessage::new("tool", "ok", Some(t.clone())));
                            let (session_id, call_id) = (session_id.clone(), t.id);
                            link.emit(Ev::ToolCall { session_id: session_id.clone(), call_id: call_id.clone(), name: t.name.clone(), input: t.input });
                            link.emit(Ev::ToolExec { session_id: session_id.clone(), call_id: call_id.clone(), name: t.name.clone() });
                            std::thread::sleep(Duration::from_millis(50));
                            link.emit(Ev::ToolDone { session_id, call_id, name: t.name, output: "ok".into(), error: None });
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                    if words.first() == Some(&"fails") {
                        let (session_id, call_id) = (session_id.clone(), "fails".to_string());
                        let input = json!({"file_path": "src/a_file_with_a_name.rs", "old_string": "a", "new_string": "b"});
                        link.emit(Ev::ToolCall { session_id: session_id.clone(), call_id: call_id.clone(), name: "edit".into(), input });
                        link.emit(Ev::ToolExec { session_id: session_id.clone(), call_id: call_id.clone(), name: "edit".into() });
                        let why = "old_string was not found in \"/a/long/path/to/a/project/src/a_file_with_a_name.rs\"";
                        link.emit(Ev::ToolDone { session_id, call_id, name: "edit".into(), output: why.into(), error: Some(why.into()) });
                    }
                    let kind = words.first().copied().unwrap_or_default().to_string();
                    let (n, ms) = if ["words", "code", "table", "chips", "think"].contains(&kind.as_str()) { (num(1, 100), num(2, 5)) } else { (1, 0) };
                    let mut said = String::new();
                    let named = crate::fake_server::named_reply(&content).map(|r| crate::fake_server::pieces_of(&r));
                    let (n, ms) = named.as_ref().map_or((n, ms), |p| (p.len() as u64, 14));
                    for k in 0..n {
                        let w = match kind.as_str() {
                            _ if named.is_some() => named.as_ref().map(|p| p[k as usize].clone()).unwrap_or_default(),
                            "code" if k == 0 => "Here it is:\n\n```rust\n".to_string(),
                            "code" => format!("    let value_{k} = compute({k}, \"text\"); // a line of the file\n"),
                            "table" if k == 0 => "| name | what it does | size | `where` |\n|---|---|---|---|\n".to_string(),
                            "table" => format!("| item {k} | does the `thing_{k}` well | {k} KB | `src/file_{k}.rs` |\n"),
                            "chips" => format!("the `value_{k}` goes to `fn_{k}()` and{}", if k % 12 == 11 { ".\n\n" } else { " " }),
                            _ if k % 12 == 11 => "word.\n\n".to_string(),
                            _ => "word ".to_string(),
                        };
                        let w = w.as_str();
                        said.push_str(w);
                        if kind == "think" {
                            link.emit(Ev::ReasoningDelta { session_id: session_id.clone(), text: w.into() });
                        } else {
                            link.emit(Ev::TextDelta { session_id: session_id.clone(), text: w.into(), message_id: None });
                        }
                        match link.try_recv() {
                            Ok(Some(Cmd::Cancel { .. })) => break,
                            Err(_) => return,
                            _ => std::thread::sleep(Duration::from_millis(ms)),
                        }
                    }
                    kept.push(HistoryMessage::new("assistant", said, None));
                    link.emit(Ev::TurnDone { session_id, success: Some(true), stop_reason: None });
                }
                _ => {}
            }
        }
    }
}
