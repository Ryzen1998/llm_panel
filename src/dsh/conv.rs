//! A dsh conversation in the Code screen's terms: the frames of `session/follow` (a snapshot, the
//! durable events, the live `assistant-stream` frames) become [`Ev`]s, and a session's stored
//! events become its transcript ([`HistoryMessage`] rows).
//!
//! What dsh sends, in order, for one model reply: an `assistant-stream` `start`, `chunk`s (the
//! model's raw stream: reasoning, text and tool-call deltas, then each block whole at its
//! `block-end`, the usage, the finish), the durable `assistant/message`, then the stream's `end`
//! (committed, with the message's seq, or abandoned). Then a `tool/call` and a `tool/result` per
//! call, and at last `turn/end`.
use super::procs::Status;
use crate::agent::{Background, Ev, HistoryMessage, HistoryTool, Image, StopReason, TodoItem, TodoSnapshot, ToolInfo};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The streamed reply in flight.
#[derive(Default)]
struct Attempt {
    id: String,
    /// The text streamed so far (all text blocks, in order).
    text: String,
    /// Reasoning is streaming (a `ReasoningDone` is owed).
    thinking: bool,
    /// Tool calls started from the stream.
    tools: HashSet<String>,
    /// The durable message came (its seq): its text needs nothing more.
    committed: Option<u64>,
}

/// The commands a session's steps started (dsh registers a job for each command, tied to its
/// tool call): a command still running when its step's result came went on in the background,
/// and its `job/settled` says how it ended.
///
/// A dsh that dies settles nothing. When a later dsh takes the session live again, it writes a
/// result for a call that was cut off (an error, [`OUTCOME_UNKNOWN`]: the command never went to
/// the background), then `session/end-seed`: a job still open there was the dead dsh's, and
/// ended with it. A fork (Rewind) starts with the events it was forked with and an end-seed that
/// says `inherited`: a job open there goes on in the session it was forked from, whose events
/// tell its end ([`backgrounds`]).
///
/// The calls that started a subagent are followed too: one that was stopped says so on its step.
#[derive(Default)]
struct Jobs {
    /// By job id: (call id, the Running list's row id, started ms, in the background).
    open: HashMap<String, (String, String, u64, bool)>,
    /// The session's subagents by name, and the calls that started them by their session.
    names: HashMap<String, String>,
    helpers: HashMap<String, String>,
}

impl Jobs {
    /// Takes in one durable event of session `sid`; the steps whose command went to the
    /// background, or whose background command ended, come back with what each step shows.
    fn feed(&mut self, sid: &str, e: &Value) -> Vec<(String, Background)> {
        if e["type"] == "session/end-seed" {
            if e["data"]["inherited"] == true {
                return Vec::new();
            }
            let mut gone: Vec<(String, String, u64, bool)> = self.open.drain().map(|(_, t)| t).filter(|t| t.3).collect();
            gone.sort_by(|a, b| (a.2, &a.0).cmp(&(b.2, &b.0)));
            return gone.into_iter().map(|(call, row, _, _)| (call, with_dsh(row))).collect();
        }
        self.feed_one(sid, e).into_iter().collect()
    }

    fn feed_one(&mut self, sid: &str, e: &Value) -> Option<(String, Background)> {
        let d = &e["data"];
        match e["type"].as_str()? {
            "job/registered" => {
                let call = d.pointer("/toolCall/callId").and_then(Value::as_str)?;
                if !matches!(d["kind"].as_str(), Some("bash" | "pwsh")) {
                    return None;
                }
                let owner = d["owner"].as_str().unwrap_or(sid);
                let job = s(d, "jobId");
                let row = format!("job:{owner}:{job}");
                self.open.insert(job, (call.to_string(), row, d["startedAt"].as_u64().unwrap_or(0), false));
                None
            }
            "tool/result" => {
                if e.pointer("/surfaceOp/op").and_then(Value::as_str) == Some("replace") {
                    return None;
                }
                let call = d.pointer("/message/toolCallId").and_then(Value::as_str)?;
                if d.pointer("/error/code").and_then(Value::as_str) == Some(OUTCOME_UNKNOWN) {
                    // cut off with the dsh that ran it: not in the background
                    self.open.retain(|_, t| t.0 != call);
                    return None;
                }
                if let Some(child) = text_of(&d["message"]["content"]).strip_prefix("started subagent ").and_then(|n| self.names.get(n.trim())) {
                    self.helpers.insert(child.clone(), call.to_string());
                    return None;
                }
                let (_, (call, row, _, bg)) = self.open.iter_mut().find(|(_, t)| t.0 == call && !t.3)?;
                *bg = true;
                Some((call.clone(), Background { row_id: row.clone(), status: "running".into(), exit_code: None, ran_ms: None, text: "in background".into() }))
            }
            "subagent/catalog" => {
                self.names.insert(s(d, "name"), s(d, "childId"));
                None
            }
            // what dsh tells the agent when a subagent ends
            "agent/inbox/spliced" => {
                let end = d["inserted"].as_array()?.iter().map(|m| &m["source"]).find(|x| x["kind"] == "subagent-settled" && x["stopReason"] == "aborted")?;
                let child = s(end, "senderSessionId");
                let call = self.helpers.remove(&child)?;
                Some((call, Background { row_id: format!("subagent:{child}"), status: "stopped".into(), exit_code: None, ran_ms: None, text: "stopped".into() }))
            }
            "job/settled" => {
                let (call, row, started, bg) = self.open.remove(d["jobId"].as_str()?)?;
                if !bg {
                    return None;
                }
                Some((call, ended(row, d, started)))
            }
            _ => None,
        }
    }
}

/// The error code of the result dsh writes, when it takes a session live again, for a call the
/// dsh before it never finished.
const OUTCOME_UNKNOWN: &str = "TOOL_OUTCOME_UNKNOWN";

/// What a call reads as that a stop ended, by the code dsh gives its result: it never ran (its card was
/// up, or it stood behind one), or it was cut short. dsh's own words name neither the task nor the stop.
fn ended_by_stop(data: &Value) -> Option<&'static str> {
    match data.pointer("/error/code").and_then(Value::as_str)? {
        "ABORTED_BEFORE_DISPATCH" => Some("The task was stopped, so this tool call was not run."),
        // (a question's own words for it; LocalLM closes one unanswered only at a stop)
        "ABORTED" | "ASK_ABORTED" | "ASK_CANCELLED" => Some(crate::code_state::CUT_SHORT),
        _ => None,
    }
}

/// What a step whose command was in the background shows once the dsh that ran it is gone
/// ([`crate::code_state`] says the same when it sees dsh go).
pub fn with_dsh(row_id: String) -> Background {
    Background { row_id, status: "stopped".into(), exit_code: None, ran_ms: None, text: crate::agent::ENDED_WITH_AGENT.into() }
}

/// How a background command ended, from its `job/settled`: dsh's `completed` is an exit (its
/// code is in `detail`, "exit code: 3", when known), `killed` a stop, `failed` a command that
/// never ran.
fn ended(row_id: String, d: &Value, started: u64) -> Background {
    let ran_ms = d["finishedAt"].as_u64().map(|f| f.saturating_sub(d["startedAt"].as_u64().unwrap_or(started)));
    let exit_code = d["exitCode"].as_i64().or_else(|| d["detail"].as_str()?.split("exit code: ").nth(1)?.split(|c: char| !c.is_ascii_digit() && c != '-').next()?.parse().ok()).and_then(|c| i32::try_from(c).ok());
    let status = match d["status"].as_str() {
        Some("killed") => Status::Stopped,
        Some("failed") => Status::Failed,
        _ => Status::Exited(exit_code),
    };
    ended_as(row_id, status, ran_ms)
}

/// What a step whose background command ended as `status` shows.
fn ended_as(row_id: String, status: Status, ran_ms: Option<u64>) -> Background {
    let after = ran_ms.map(|ms| format!(" after {}", super::procs::elapsed_text(ms))).unwrap_or_default();
    let (status, exit_code, text) = match status {
        Status::Failed => ("failed", None, "failed".to_string()),
        Status::Exited(Some(c)) => ("exited", Some(c), format!("exited with code {c}{after}")),
        Status::Exited(None) => ("exited", None, format!("exited{after}")),
        _ => ("stopped", None, format!("stopped{after}")),
    };
    Background { row_id, status: status.into(), exit_code, ran_ms: if status == "failed" { None } else { ran_ms }, text }
}

/// How the background command of the Running list's `row` ended, for its step; `None` while it lives.
pub fn end_of(row: &super::procs::Row) -> Option<Background> {
    (!row.status.live()).then(|| ended_as(row.id.clone(), row.status, (row.ended_ms > 0).then(|| row.elapsed_ms(row.ended_ms))))
}

/// The session a background command's row belongs to (`job:<session>:<job>`).
pub fn owner_of(row_id: &str) -> Option<&str> {
    Some(row_id.strip_prefix("job:")?.rsplit_once(':')?.0)
}

/// What a session's own events say of the commands its steps left in the background, by row id.
pub fn backgrounds(records: &[Value]) -> HashMap<String, Background> {
    let mut jobs = Jobs::default();
    records.iter().flat_map(|r| jobs.feed("", &r["event"])).map(|(_, bg)| (bg.row_id.clone(), bg)).collect()
}

/// One session's translation state.
#[derive(Default)]
pub struct Conv {
    /// The commands its steps started, and which went on in the background.
    jobs: Jobs,
    /// What [`Jobs`] said about the last event, for [`Conv::event`] to pass on.
    job_news: Vec<(String, Background)>,
    attempt: Option<Attempt>,
    /// Tool names by call id, for `tool/result` (which names only the call).
    tools: HashMap<String, String>,
    /// Calls whose `ToolStart` the screen has had (from the stream or a durable `tool/call`).
    started: HashSet<String>,
    /// Calls whose input the screen has (`ToolCall` sent).
    called: HashSet<String>,
    /// Their inputs (the loop guard compares commands).
    inputs: HashMap<String, Value>,
    /// Which one each call was, counted as they began, and how many had begun at the last failure.
    begun: HashMap<String, usize>,
    begun_at_failure: usize,
    /// Calls that have their result.
    done: HashSet<String>,
    /// The highest durable seq seen (records at or below it are skipped when a snapshot repeats them).
    pub last_seq: Option<u64>,
    /// The context window the requests use (from `request/context`).
    pub window: Option<u64>,
    /// The prompt size of the last model call (input + cache reads) and its output.
    pub used: Option<(u64, u64)>,
    /// `used` is an estimate: a compaction made the context smaller, and no reply came since.
    pub estimated: bool,
    /// The smallest prompt seen: about what stays whatever is compacted (dsh's own words, the tools).
    least: Option<u64>,
    /// What the compaction being written takes out, as dsh counts it.
    freed: Option<u64>,
    /// The agent's latest todo list.
    pub todos: Option<TodoSnapshot>,
    /// A turn is open (`turn/start` seen, `turn/end` not yet).
    pub in_turn: bool,
    /// The session's title.
    pub title: Option<String>,
    /// The model and effort the session uses (`model/selection`).
    pub model: Option<(String, String, Option<String>)>,
    /// dsh's plan mode is on (`plan/mode`).
    pub plan_mode: Option<bool>,
    /// The tools the model was offered last (`request/header`).
    pub offered: Vec<ToolInfo>,
    /// The model route the session's requests use (provider, model).
    pub route: Option<(String, String)>,
    /// The model that wrote the last reply (provider, model).
    pub answered: Option<(String, String)>,
    /// dsh's input waiting for its own turn, and for the next step (`agent/inbox/spliced`).
    pub next_turn: Vec<Queued>,
    next_step: Vec<Queued>,
    /// Everything ever queued for a next step, by id.
    was_step: HashSet<String>,
    /// What the last splice took out of its queue.
    claimed: Vec<Queued>,
}

/// An item of dsh's input queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Queued {
    pub id: String,
    /// The person's own words (not one of dsh's notes).
    pub person: bool,
    /// It was waiting for a step first: a stopped turn hands what its next step didn't take back
    /// to the head of the turn queue.
    pub from_step: bool,
}

/// What a frame meant beyond the events it gave.
#[derive(Debug, Default, PartialEq)]
pub struct Noted {
    /// A turn started (`turn/start`).
    pub turn_started: bool,
    /// The turn ended.
    pub turn_ended: bool,
    /// That turn's number.
    pub turn: u64,
    /// Steering reached the model (a `next-step` item was taken).
    pub steered: bool,
    /// Tool calls that ended, in order: (tool, its error if it failed, its input, whether it began
    /// before the last failure was known, as calls made together do), for the loop guard.
    pub ended: Vec<(String, Option<String>, Value, bool)>,
    /// Compaction ran (manual or automatic): its summary was committed.
    pub compacted: bool,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// The text of content blocks (`text` blocks only), joined.
pub fn text_of(content: &Value) -> String {
    content.as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("")
}

/// A tool call's arguments (raw JSON text) as a value; the text itself if it doesn't parse.
pub fn args_of(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
}

/// A tool call's input as the screen reads it: dsh's `apply_patch` names its patch `input`, the
/// screen `patch_text`, so a patch gets both.
pub fn screen_input(name: &str, raw: &str) -> Value {
    screen_args(name, args_of(raw))
}

/// [`screen_input`] for arguments already read.
pub fn screen_args(name: &str, mut v: Value) -> Value {
    if name == "apply_patch"
        && v.get("patch_text").is_none()
        && let Some(p) = v.get("input").and_then(Value::as_str).map(str::to_string)
    {
        v["patch_text"] = Value::String(p);
    }
    v
}

/// dsh's tool names the screen knows by another: its plan list is `todo_write`.
pub fn screen_tool(name: &str) -> &str {
    match name {
        "todo_write" => "todowrite",
        n => n,
    }
}

impl Noted {
    fn merge(&mut self, o: Noted) {
        self.turn_started |= o.turn_started;
        self.turn_ended |= o.turn_ended;
        self.turn = self.turn.max(o.turn);
        self.steered |= o.steered;
        self.ended.extend(o.ended);
        self.compacted |= o.compacted;
    }
}

impl Conv {
    /// One frame of `session/follow` for session `sid`: the events for the screen go to `out`.
    pub fn frame(&mut self, sid: &str, frame: &Value, out: &mut Vec<Ev>) -> Noted {
        let mut noted = Noted::default();
        match frame["type"].as_str() {
            Some("snapshot") => {
                // the records the snapshot repeats are history (the screen asks for it); only
                // what runs now matters: a turn open, a reply streaming
                let records = frame["records"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                // opened again (the stream broke): what happened meanwhile is shown now
                let reopened = self.last_seq.is_some();
                for r in records {
                    let e = &r["event"];
                    if reopened {
                        let n = self.event(sid, e, out);
                        noted.merge(n);
                    } else {
                        self.quiet(e);
                        self.past_call(e);
                        // (what's in the background goes on being followed)
                        self.jobs.feed(sid, e);
                    }
                }
                if let Some(seq) = frame["cursor"].as_u64() {
                    self.last_seq = Some(self.last_seq.map_or(seq, |l| l.max(seq)));
                }
                if let Some(t) = frame.pointer("/projections/values/title").and_then(Value::as_str) {
                    self.title = Some(t.to_string());
                }
                if let Some(p) = frame.pointer("/projections/values/plan/active").and_then(Value::as_bool) {
                    self.plan_mode = Some(p);
                }
                if let Some(a) = frame.pointer("/assistantStream/activeAttempt").filter(|a| a.is_object()) {
                    // a reply already streaming: what came so far, then the rest as it comes (a
                    // reply the screen had part of starts again)
                    let id = s(a, "attemptId");
                    if let Some(old) = self.attempt.take().filter(|old| old.id == id && !old.text.is_empty()) {
                        out.push(Ev::TextReplace { session_id: sid.into(), text: String::new(), message_id: Some(old.id) });
                    }
                    self.attempt = Some(Attempt { id, ..Attempt::default() });
                    for rec in a["stream"].as_array().into_iter().flatten() {
                        for chunk in expand(rec) {
                            self.chunk(sid, &chunk, out);
                        }
                    }
                }
            }
            Some("event") => noted = self.event(sid, &frame["event"], out),
            Some("assistant-stream") => {
                let f = &frame["frame"];
                match f["type"].as_str() {
                    Some("start") => {
                        self.close_attempt(sid, out);
                        self.attempt = Some(Attempt { id: s(f, "attemptId"), ..Attempt::default() });
                    }
                    Some("chunk") => self.chunk(sid, &f["chunk"], out),
                    Some("end") => {
                        let committed = f.pointer("/outcome/kind").and_then(Value::as_str) == Some("committed");
                        if !committed && let Some(a) = &self.attempt {
                            // an abandoned reply (an error before its end): its text goes
                            if !a.text.is_empty() {
                                out.push(Ev::TextReplace { session_id: sid.into(), text: String::new(), message_id: Some(a.id.clone()) });
                            }
                        }
                        self.close_attempt(sid, out);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        noted
    }

    /// Ends the streamed reply: its thinking and text are done.
    fn close_attempt(&mut self, sid: &str, out: &mut Vec<Ev>) {
        if let Some(a) = self.attempt.take() {
            if a.thinking {
                out.push(Ev::ReasoningDone { session_id: sid.into(), duration_secs: None });
            }
            if !a.text.is_empty() {
                out.push(Ev::TextDone { session_id: sid.into(), message_id: Some(a.id) });
            }
        }
    }

    /// A raw stream chunk of the reply in flight.
    fn chunk(&mut self, sid: &str, c: &Value, out: &mut Vec<Ev>) {
        let Some(a) = self.attempt.as_mut() else { return };
        match c["type"].as_str() {
            Some("reasoning-delta") => {
                let t = s(c, "text");
                if !t.is_empty() {
                    a.thinking = true;
                    out.push(Ev::ReasoningDelta { session_id: sid.into(), text: t });
                }
            }
            Some("text-delta") => {
                let t = s(c, "text");
                if !t.is_empty() {
                    if a.thinking {
                        a.thinking = false;
                        out.push(Ev::ReasoningDone { session_id: sid.into(), duration_secs: None });
                    }
                    a.text.push_str(&t);
                    out.push(Ev::TextDelta { session_id: sid.into(), text: t, message_id: Some(a.id.clone()) });
                }
            }
            Some("tool-call-delta") => {
                let id = s(c, "id");
                if id.is_empty() {
                    return;
                }
                if a.thinking {
                    a.thinking = false;
                    out.push(Ev::ReasoningDone { session_id: sid.into(), duration_secs: None });
                }
                if !a.tools.contains(&id) && !self.started.contains(&id) {
                    let name = c["name"].as_str().map(str::to_string).or_else(|| self.tools.get(&id).cloned()).unwrap_or_default();
                    if name.is_empty() {
                        return;
                    }
                    a.tools.insert(id.clone());
                    self.started.insert(id.clone());
                    self.tools.insert(id.clone(), name.clone());
                    out.push(Ev::ToolStart { session_id: sid.into(), call_id: id.clone(), name: screen_tool(&name).to_string() });
                }
                let d = s(c, "argumentsDelta");
                if !d.is_empty() {
                    out.push(Ev::ToolInputDelta { session_id: sid.into(), call_id: id, delta: d });
                }
            }
            Some("block-end") if c.pointer("/block/type").and_then(Value::as_str) == Some("reasoning") => {
                if a.thinking {
                    a.thinking = false;
                    out.push(Ev::ReasoningDone { session_id: sid.into(), duration_secs: None });
                }
            }
            Some("block-end") if c.pointer("/block/type").and_then(Value::as_str) == Some("tool-call") => {
                // the call's whole input, as the model wrote it
                let b = &c["block"];
                let id = s(b, "id");
                if let Some(name) = self.tools.get(&id).cloned() {
                    let input = screen_input(&name, b["arguments"].as_str().unwrap_or(""));
                    self.called.insert(id.clone());
                    self.inputs.insert(id.clone(), input.clone());
                    out.push(Ev::ToolCall { session_id: sid.into(), call_id: id, name: screen_tool(&name).to_string(), input });
                }
            }
            Some("usage") => {
                let u = &c["usage"];
                let input = u["inputTokens"].as_u64().unwrap_or(0);
                // what a company's cache keeps is part of the prompt too (Anthropic counts it apart)
                let cache = u["cacheReadTokens"].as_u64().unwrap_or(0) + u["cacheWriteTokens"].as_u64().unwrap_or(0);
                let output = u["outputTokens"].as_u64().unwrap_or(0);
                self.used = Some((input + cache, output));
                out.push(Ev::TokenUsage {
                    session_id: sid.into(),
                    input,
                    output,
                    prompt_tokens: Some(input + cache),
                    cache_read_input: (cache > 0).then_some(cache),
                    effective_budget: self.window.map(|w| w as usize),
                });
            }
            _ => {}
        }
    }

    /// Keeps what a past event says about the session's state, without telling the screen.
    /// Applies one of dsh's queue changes, keeping what it took out in `claimed`.
    fn splice(&mut self, d: &Value) {
        let step = match d["target"].as_str() {
            Some("next-step") => true,
            Some("next-turn") => false,
            _ => return,
        };
        let inserted: Vec<Queued> = d["inserted"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| {
                let id = s(m, "id");
                Queued { person: m.pointer("/source/kind").and_then(Value::as_str) == Some("user"), from_step: !step && self.was_step.contains(&id), id }
            })
            .collect();
        if step {
            self.was_step.extend(inserted.iter().map(|q| q.id.clone()));
        }
        let q = if step { &mut self.next_step } else { &mut self.next_turn };
        // a window of the log may not hold every earlier change: stay inside what is known
        let start = (d["start"].as_u64().unwrap_or(0) as usize).min(q.len());
        let n = (d["removedCount"].as_u64().unwrap_or(0) as usize).min(q.len() - start);
        self.claimed = q.splice(start..start + n, inserted).collect();
    }

    /// dsh's own notes a stopped turn handed back to the head of the turn queue: each would get a
    /// turn of its own before the person's next message.
    pub fn stale(&self) -> Vec<String> {
        self.next_turn.iter().filter(|q| !q.person && q.from_step).map(|q| q.id.clone()).collect()
    }

    fn quiet(&mut self, e: &Value) {
        let d = &e["data"];
        if let Some(seq) = e["seq"].as_u64() {
            self.last_seq = Some(self.last_seq.map_or(seq, |l| l.max(seq)));
        }
        match e["type"].as_str() {
            Some("turn/start") => self.in_turn = true,
            Some("turn/end") => self.in_turn = false,
            Some("request/context") => {
                self.window = d["contextWindow"].as_u64().or(self.window);
                if let (Some(p), Some(m)) = (d["provider"].as_str(), d["model"].as_str()) {
                    self.route = Some((p.to_string(), m.to_string()));
                }
            }
            Some("compaction/summary") => self.freed = d["shadowedTokenCount"].as_u64(),
            // the summary takes the place of what it sums up: the new size, until a reply tells it
            Some("user/message") if is_checkpoint(e) => {
                if let (Some(freed), Some((prompt, output))) = (self.freed.take(), self.used) {
                    let was = prompt + output;
                    let summary = text_of(&d["content"]).chars().count() as u64 / 4;
                    self.used = Some(((was.saturating_sub(freed).max(self.least.unwrap_or(0)) + summary).min(was), 0));
                    self.estimated = true;
                }
            }
            Some("todo/write") => self.todos = Some(todos_of(d)),
            Some("session/title") => self.title = d["title"].as_str().map(str::to_string).or(self.title.take()),
            Some("model/selection") => {
                self.model = Some((s(d, "provider"), s(d, "model"), d["reasoningEffort"].as_str().map(str::to_string)));
                self.route = Some((s(d, "provider"), s(d, "model")));
            }
            Some("plan/mode") => self.plan_mode = d["active"].as_bool(),
            Some("agent/inbox/spliced") => self.splice(d),
            Some("request/header") => {
                if let Some(tools) = d.pointer("/header/tools").and_then(Value::as_array) {
                    self.offered = tools.iter().filter_map(|t| Some(ToolInfo { name: t["name"].as_str()?.to_string(), description: s(t, "description") })).collect();
                }
            }
            Some("assistant/message") => {
                if let (Some(p), Some(m)) = (d.pointer("/message/source/provider").and_then(Value::as_str), d.pointer("/message/source/model").and_then(Value::as_str)) {
                    self.answered = Some((p.to_string(), m.to_string()));
                }
                if let Some(u) = d.get("usage").filter(|u| u.is_object()) {
                    let input = u["inputTokens"].as_u64().unwrap_or(0) + u["cacheReadTokens"].as_u64().unwrap_or(0) + u["cacheWriteTokens"].as_u64().unwrap_or(0);
                    self.used = Some((input, u["outputTokens"].as_u64().unwrap_or(0)));
                    self.estimated = false;
                    self.least = Some(self.least.map_or(input, |l| l.min(input))).filter(|l| *l > 0);
                }
            }
            _ => {}
        }
    }

    /// Records a call of a past event (one the screen gets from the history, not as events).
    fn past_call(&mut self, e: &Value) {
        let d = &e["data"];
        match e["type"].as_str() {
            Some("tool/call") => {
                let id = s(d, "callId");
                self.tools.insert(id.clone(), s(d, "name"));
                self.started.insert(id.clone());
                self.called.insert(id);
            }
            Some("tool/result") => {
                self.done.insert(d.pointer("/message/toolCallId").and_then(Value::as_str).unwrap_or_default().to_string());
            }
            _ => {}
        }
    }

    /// A durable event.
    fn event(&mut self, sid: &str, e: &Value, out: &mut Vec<Ev>) -> Noted {
        let mut noted = Noted::default();
        // (a snapshot taken again repeats events already shown)
        if let (Some(seq), Some(last)) = (e["seq"].as_u64(), self.last_seq)
            && seq <= last
        {
            return noted;
        }
        self.quiet(e);
        self.job_news = self.jobs.feed(sid, e);
        let d = &e["data"];
        match e["type"].as_str() {
            Some("turn/start") => (noted.turn_started, noted.turn) = (true, d["turn"].as_u64().unwrap_or(0)),
            Some("turn/end") => {
                noted.turn = d["turn"].as_u64().unwrap_or(0);
                self.close_attempt(sid, out);
                // calls that never got their result
                let open: Vec<String> = self.started.iter().filter(|c| !self.done.contains(*c)).cloned().collect();
                for c in open {
                    self.done.insert(c.clone());
                    let name = self.tools.get(&c).map(|n| screen_tool(n).to_string()).unwrap_or_default();
                    out.push(Ev::ToolDone { session_id: sid.into(), call_id: c, name, output: String::new(), error: Some("interrupted".into()) });
                }
                let reason = &d["reason"];
                let (stop, message) = match reason["kind"].as_str() {
                    Some("completed") => (None, String::new()),
                    Some("aborted") | Some("interrupted") => (Some(StopReason::Interrupted), String::new()),
                    Some("max-tokens") => (Some(StopReason::LimitReached), "The model reached its output limit.".to_string()),
                    Some("error") => {
                        let m = reason.pointer("/error/message").and_then(Value::as_str).unwrap_or("The model request failed.");
                        (Some(StopReason::Failure), m.to_string())
                    }
                    Some("blocked") => (Some(StopReason::Failure), "The turn was blocked.".to_string()),
                    _ => (None, String::new()),
                };
                if let Some(r) = stop {
                    out.push(Ev::TurnStopped { session_id: sid.into(), reason: r, message });
                }
                out.push(Ev::TurnDone { session_id: sid.into(), success: Some(stop.is_none()), stop_reason: stop });
                noted.turn_ended = true;
            }
            Some("assistant/message") => {
                let msg = &d["message"];
                let streamed = self.attempt.as_mut().map(|a| {
                    a.committed = e["seq"].as_u64();
                    (a.text.clone(), a.tools.clone())
                });
                match streamed {
                    // streamed: the stream's text stands unless the message says otherwise
                    Some((text, _)) => {
                        let whole = text_of(&msg["content"]);
                        if whole != text && let Some(a) = self.attempt.as_mut() {
                            out.push(Ev::TextReplace { session_id: sid.into(), text: whole.clone(), message_id: Some(a.id.clone()) });
                            a.text = whole;
                        }
                    }
                    // not streamed (the screen joined late): the whole reply at once
                    None => {
                        let id = format!("seq-{}", e["seq"].as_u64().unwrap_or(0));
                        for b in msg["content"].as_array().into_iter().flatten() {
                            match b["type"].as_str() {
                                Some("reasoning") => {
                                    out.push(Ev::ReasoningDelta { session_id: sid.into(), text: s(b, "text") });
                                    out.push(Ev::ReasoningDone { session_id: sid.into(), duration_secs: None });
                                }
                                Some("text") if !s(b, "text").is_empty() => {
                                    out.push(Ev::TextDelta { session_id: sid.into(), text: s(b, "text"), message_id: Some(id.clone()) });
                                    out.push(Ev::TextDone { session_id: sid.into(), message_id: Some(id.clone()) });
                                }
                                Some("tool-call") => {
                                    let cid = s(b, "id");
                                    let name = s(b, "name");
                                    self.tools.insert(cid.clone(), name.clone());
                                    if self.started.insert(cid.clone()) {
                                        out.push(Ev::ToolStart { session_id: sid.into(), call_id: cid.clone(), name: screen_tool(&name).to_string() });
                                    }
                                    let input = screen_input(&name, b["arguments"].as_str().unwrap_or(""));
                                    self.called.insert(cid.clone());
                                    self.inputs.insert(cid.clone(), input.clone());
                                    out.push(Ev::ToolCall { session_id: sid.into(), call_id: cid, name: screen_tool(&name).to_string(), input });
                                }
                                _ => {}
                            }
                        }
                        if let Some(u) = d.get("usage").filter(|u| u.is_object()) {
                            let input = u["inputTokens"].as_u64().unwrap_or(0);
                            let cache = u["cacheReadTokens"].as_u64().unwrap_or(0);
                            out.push(Ev::TokenUsage {
                                session_id: sid.into(),
                                input,
                                output: u["outputTokens"].as_u64().unwrap_or(0),
                                prompt_tokens: Some(input + cache),
                                cache_read_input: (cache > 0).then_some(cache),
                                effective_budget: self.window.map(|w| w as usize),
                            });
                        }
                    }
                }
            }
            Some("tool/call") => {
                let id = s(d, "callId");
                let name = s(d, "name");
                self.tools.insert(id.clone(), name.clone());
                if self.started.insert(id.clone()) {
                    out.push(Ev::ToolStart { session_id: sid.into(), call_id: id.clone(), name: screen_tool(&name).to_string() });
                }
                let input = screen_input(&name, d["arguments"].as_str().unwrap_or(""));
                self.inputs.insert(id.clone(), input.clone());
                let n = self.begun.len() + 1;
                self.begun.entry(id.clone()).or_insert(n);
                if self.called.insert(id.clone()) {
                    out.push(Ev::ToolCall { session_id: sid.into(), call_id: id.clone(), name: screen_tool(&name).to_string(), input });
                }
                out.push(Ev::ToolExec { session_id: sid.into(), call_id: id, name: screen_tool(&name).to_string() });
            }
            Some("tool/result") => {
                let m = &d["message"];
                let id = s(m, "toolCallId");
                // a pruned result taken again (surface replace) is old news
                if e["surfaceOp"].get("op").and_then(Value::as_str) == Some("replace") {
                    return noted;
                }
                let name = self.tools.get(&id).cloned().unwrap_or_default();
                let text = text_of(&m["content"]);
                let failed = m["isError"].as_bool().unwrap_or(false);
                self.done.insert(id.clone());
                let error = failed.then(|| {
                    let t = text.strip_prefix("Error: ").unwrap_or(&text).trim().to_string();
                    if let Some(why) = ended_by_stop(d) {
                        return why.to_string();
                    }
                    if t.is_empty() { d.pointer("/error/code").and_then(Value::as_str).unwrap_or("failed").to_string() } else { t }
                });
                let together = failed && self.begun.get(&id).is_some_and(|n| *n <= self.begun_at_failure);
                if failed {
                    self.begun_at_failure = self.begun.len();
                }
                noted.ended.push((name.clone(), error.clone(), self.inputs.get(&id).cloned().unwrap_or(Value::Null), together));
                out.push(Ev::ToolDone { session_id: sid.into(), call_id: id, name: screen_tool(&name).to_string(), output: if failed { String::new() } else { text }, error });
            }
            Some("todo/write") => {
                if let Some(t) = &self.todos {
                    out.push(Ev::TodoState { session_id: sid.into(), state: t.clone() });
                }
            }
            Some("session/title") => {
                if let Some(t) = d["title"].as_str() {
                    out.push(Ev::SessionRenamed { session_id: sid.into(), title: Some(t.to_string()), display_title: t.to_string() });
                }
            }
            Some("model/selection") => {
                out.push(Ev::ModelInfo {
                    session_id: sid.into(),
                    provider: d["provider"].as_str().map(str::to_string),
                    model: d["model"].as_str().map(str::to_string),
                    reasoning_effort: d["reasoningEffort"].as_str().map(|e| if e == "off" { "none" } else { e }.to_string()),
                });
            }
            Some("agent/inbox/spliced") => {
                // the person's steer, taken by the model at a step's end
                if d["target"] == "next-step" && d["outcome"] != "canceled" && self.claimed.iter().any(|q| q.person) {
                    noted.steered = true;
                }
            }
            // (by hand, or by itself when the context runs full)
            Some("compaction/start") => out.push(Ev::SessionStatus { session_id: sid.into(), status: "summarizing".into() }),
            Some("compaction/end") => out.push(Ev::SessionStatus { session_id: sid.into(), status: "summarized".into() }),
            Some("compaction/summary") => noted.compacted = true,
            Some("user/message") if is_checkpoint(e) => {
                if let Some((tokens, _)) = self.used.filter(|_| self.estimated) {
                    out.push(Ev::ContextEstimate { session_id: sid.into(), tokens });
                }
            }
            _ => {}
        }
        for (call_id, background) in std::mem::take(&mut self.job_news) {
            out.push(Ev::ToolBackground { session_id: sid.into(), call_id, background });
        }
        noted
    }
}

/// The todo list of a `todo/write` event.
fn todos_of(d: &Value) -> TodoSnapshot {
    let todos = d["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, t)| TodoItem { content: s(t, "content"), status: s(t, "status"), id: t["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("{}", i + 1)) })
        .collect();
    TodoSnapshot { todos }
}

/// The raw chunks of one compact stream record (dsh's `AssistantStreamRecord`: runs of text,
/// reasoning or tool-call argument pieces, or one other chunk), as they were streamed.
fn expand(rec: &Value) -> Vec<Value> {
    let index = &rec["index"];
    let pieces = |k: &str| rec[k].as_array().cloned().unwrap_or_default();
    match rec["type"].as_str() {
        Some("text-chunks") => pieces("texts").into_iter().map(|t| json!({"type": "text-delta", "index": index, "text": t})).collect(),
        Some("reasoning-chunks") => pieces("texts").into_iter().map(|t| json!({"type": "reasoning-delta", "index": index, "text": t})).collect(),
        Some("tool-call-chunks") => pieces("args")
            .into_iter()
            .map(|a| json!({"type": "tool-call-delta", "index": index, "id": rec["id"], "name": rec["name"], "argumentsDelta": a}))
            .collect(),
        Some("chunk") => rec.get("chunk").filter(|c| c.is_object()).cloned().into_iter().collect(),
        _ => Vec::new(),
    }
}

/// A user message the person typed (not one of dsh's notes to the model).
pub fn typed(msg: &Value) -> bool {
    msg.pointer("/source/kind").and_then(Value::as_str) == Some("user")
}

/// Whether an event is a compaction's summary taking the place of the messages before it.
fn is_checkpoint(e: &Value) -> bool {
    e["surfaceOp"].get("op").and_then(Value::as_str) == Some("replace") && e.pointer("/data/source/kind").and_then(Value::as_str) == Some("compact-checkpoint")
}

/// How the transcript's note on a compaction starts (the screen looks for it).
pub const COMPACTED: &str = "Earlier conversation compacted";

/// One row of the transcript and the seq of the event it came from.
pub type Row = (HistoryMessage, u64);

/// A session's transcript from its stored events (oldest first):
/// the person's messages (with their pictures: `images` maps an attachment id to its bytes),
/// the replies' text, and each tool call with its result. dsh's notes to the model, reasoning and
/// the events a compaction replaced are left out; a compaction leaves its summary as a `system`
/// row (the screen counts those to notice one).
pub fn history(records: &[Value], images: &HashMap<String, Image>) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    // tool calls waiting for their result: row index by call id
    let mut calls: HashMap<String, usize> = HashMap::new();
    let mut jobs = Jobs::default();
    for r in records {
        let e = &r["event"];
        let d = &e["data"];
        let seq = e["seq"].as_u64().unwrap_or(0);
        for (call, bg) in jobs.feed("", e) {
            if let Some(&i) = calls.get(&call)
                && let Some(t) = rows[i].0.tool.as_mut()
            {
                t.background = Some(bg);
            }
        }
        let replace = e["surfaceOp"].get("op").and_then(Value::as_str) == Some("replace");
        match e["type"].as_str() {
            Some("user/message") if typed(d) => {
                let mut content = text_of(&d["content"]);
                let pics: Vec<Image> = d["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|b| b["type"] == "image")
                    .filter_map(|b| b.pointer("/attachment/attachmentId").and_then(Value::as_str))
                    .filter_map(|id| images.get(id).cloned())
                    .collect();
                if content.is_empty() && pics.is_empty() {
                    continue;
                }
                content = content.trim_end().to_string();
                rows.push((HistoryMessage { images: pics, ..HistoryMessage::new("user", content, None) }, seq));
            }
            Some("user/message") if is_checkpoint(e) => {
                rows.push((HistoryMessage::new("system", format!("{COMPACTED} (at event {seq}): the messages before this were summarized for the model."), None), seq));
            }
            Some("assistant/message") => {
                let msg = &d["message"];
                let text = text_of(&msg["content"]);
                let model = msg.pointer("/source/model").and_then(Value::as_str).map(|m| (s(&msg["source"], "provider"), Some(m.to_string())));
                if !text.trim().is_empty() {
                    rows.push((HistoryMessage { model: model.clone(), ..HistoryMessage::new("assistant", text, None) }, seq));
                }
                for b in msg["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool-call") {
                    let id = s(b, "id");
                    let tool = HistoryTool { id: id.clone(), name: screen_tool(&s(b, "name")).to_string(), input: screen_input(&s(b, "name"), b["arguments"].as_str().unwrap_or("")), background: None };
                    calls.insert(id, rows.len());
                    rows.push((HistoryMessage { model: model.clone(), ..HistoryMessage::new("tool", String::new(), Some(tool)) }, seq));
                }
            }
            Some("tool/result") if !replace => {
                let m = &d["message"];
                let id = s(m, "toolCallId");
                let text = text_of(&m["content"]);
                let text = if m["isError"].as_bool().unwrap_or(false) && !text.starts_with("Error") { format!("Error: {text}") } else { text };
                // the call a dsh that died never finished: worded so that the screen shows
                // it "not finished" (what it did is unknown)
                let text = if d.pointer("/error/code").and_then(Value::as_str) == Some(OUTCOME_UNKNOWN) { format!("Error: {})", crate::code_state::TOOL_MISSING) } else { text };
                let text = ended_by_stop(d).map(|why| format!("Error: {why}")).unwrap_or(text);
                if let Some(&i) = calls.get(&id) {
                    rows[i].0.content = text;
                }
            }
            _ => {}
        }
    }
    rows
}

/// Where to fork a session to take back the person's message at event `first_out` and all after
/// it (dsh takes nothing out of a session; a fork copies the events up to a seq, inclusive). A
/// message that opened a turn: the end of the turn before, and what followed it up to the next
/// turn's start (dsh's own rule for a fork's default boundary). A message sent during a turn (a
/// steer): just before it; dsh closes the turn cut open. None: no turn ended before it.
pub fn fork_boundary(records: &[Value], first_out: u64) -> Option<u64> {
    let before: Vec<&Value> = records.iter().map(|r| &r["event"]).filter(|e| e["seq"].as_u64().is_some_and(|s| s < first_out)).collect();
    let end = before.iter().rposition(|e| e["type"] == "turn/end");
    // the person's message that opened this turn is after the last turn's end: this one is a steer
    let since = &before[end.map_or(0, |i| i + 1)..];
    if since.iter().any(|e| e["type"] == "user/message" && typed(&e["data"])) {
        return first_out.checked_sub(1);
    }
    let end = end?;
    let mut at = before[end]["seq"].as_u64()?;
    for e in &before[end + 1..] {
        let appended = e["surfaceOp"] == "append" || e.pointer("/surfaceOp/op").and_then(Value::as_str) == Some("append");
        if e["type"] == "turn/start" || (e["type"] == "user/message" && appended) || e["type"] == "agent/inbox/spliced" {
            break;
        }
        at = e["seq"].as_u64()?;
    }
    Some(at)
}

/// The pictures of a message, as dsh names them.
pub fn pictures_of(content: &Value) -> Vec<Value> {
    content.as_array().into_iter().flatten().filter(|b| b["type"] == "image" && b["attachment"].is_object()).map(|b| b["attachment"].clone()).collect()
}

/// The person's messages dsh had taken out of its inbox when it was closed, for its next step or because
/// it was closed ("canceled"): they are in no conversation and in no queue, only here. (One a Stop took is
/// back with the person; its turn ends as the person's.) Not once the person has sent another since: the
/// talk went on without them.
pub fn lost(records: &[Value]) -> Vec<Value> {
    let seed = records.iter().rposition(|r| r["event"]["type"] == "session/end-seed" && r["event"]["data"]["inherited"] == true);
    let mut queues: HashMap<String, Vec<Value>> = HashMap::new();
    let (mut taken, mut lost) = (Vec::<Value>::new(), Vec::<Value>::new());
    let mut turn = false;
    for (i, r) in records.iter().enumerate() {
        let (e, d) = (&r["event"], &r["event"]["data"]);
        match e["type"].as_str() {
            Some("agent/inbox/spliced") => {
                let q = queues.entry(s(d, "target")).or_default();
                let n = |k: &str| d[k].as_u64().unwrap_or(0) as usize;
                let at = n("start").min(q.len());
                let end = (at + n("removedCount")).min(q.len());
                let new: Vec<Value> = d["inserted"].as_array().cloned().unwrap_or_default();
                // (back in the inbox: a step that never opened)
                taken.retain(|m| !new.iter().any(|x| x["id"] == m["id"]));
                let out: Vec<Value> = q.splice(at..end, new).collect();
                if turn || d["outcome"].is_null() {
                    taken.extend(out.into_iter().filter(typed));
                }
            }
            Some("user/message") => {
                taken.retain(|m| m["id"] != d["id"]);
                if typed(d) {
                    lost.clear();
                }
            }
            Some("turn/start") => turn = true,
            Some("turn/end") => {
                turn = false;
                let gone = std::mem::take(&mut taken);
                if d.pointer("/reason/reason/kind").and_then(Value::as_str) == Some("disposed") {
                    lost.extend(gone);
                }
            }
            _ => {}
        }
        // (a fork's own story starts here)
        if Some(i) == seed {
            queues.clear();
            taken.clear();
            lost.clear();
        }
    }
    lost
}

/// The attachment ids of the pictures in the person's messages.
pub fn picture_ids(records: &[Value]) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for r in records {
        let d = &r["event"]["data"];
        if r["event"]["type"] == "user/message" && typed(d) {
            for b in d["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "image") {
                if let Some(id) = b.pointer("/attachment/attachmentId").and_then(Value::as_str) {
                    out.push((id.to_string(), b["attachment"].clone()));
                }
            }
        }
    }
    out
}

/// The tool calls of the stored events that never got a result (stopped, or dsh closed, while
/// they ran), as `context`'s `unfinished` gives them.
pub fn unfinished(records: &[Value]) -> Vec<HistoryTool> {
    let answered: HashSet<String> = records
        .iter()
        .filter(|r| r["event"]["type"] == "tool/result")
        .filter_map(|r| r["event"]["data"].pointer("/message/toolCallId").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mut out = Vec::new();
    for r in records.iter().filter(|r| r["event"]["type"] == "assistant/message") {
        for b in r["event"]["data"]["message"]["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "tool-call") {
            let id = s(b, "id");
            if !answered.contains(&id) {
                out.push(HistoryTool { id, name: screen_tool(&s(b, "name")).to_string(), input: screen_input(&s(b, "name"), b["arguments"].as_str().unwrap_or("")), background: None });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which messages dsh lost as it was closed, from its log alone.
    #[test]
    fn what_a_closing_dsh_lost_is_found_in_its_log() {
        let msg = |id: &str| json!({"id": id, "role": "user", "source": {"kind": "user"}, "content": [{"type": "text", "text": id}]});
        let put = |at: usize, id: &str| ("agent/inbox/spliced", json!({"target": "next-step", "start": at, "inserted": [msg(id)]}));
        let take = |n: usize, how: Option<&str>| {
            let mut d = json!({"target": "next-step", "start": 0, "removedCount": n, "inserted": []});
            how.inspect(|h| d["outcome"] = json!(h));
            ("agent/inbox/spliced", d)
        };
        let start = || ("turn/start", json!({"turn": 1}));
        let end = |why: &str| ("turn/end", json!({"turn": 1, "reason": {"kind": "aborted", "reason": {"kind": why}}}));
        let read = |id: &str| ("user/message", msg(id));
        let ids = |evs: Vec<(&str, Value)>| lost(&evs.into_iter().map(|(t, d)| json!({"event": {"type": t, "data": d}})).collect::<Vec<_>>()).iter().map(|m| s(m, "id")).collect::<Vec<_>>();
        // taken for the next step, or thrown out, as dsh closed
        assert_eq!(ids(vec![start(), put(0, "a"), put(1, "b"), take(2, None), end("disposed")]), ["a", "b"]);
        assert_eq!(ids(vec![start(), put(0, "a"), put(1, "b"), take(2, Some("canceled")), end("disposed")]), ["a", "b"]);
        // read; stopped by the person; still queued; put back
        assert!(ids(vec![start(), put(0, "a"), take(1, None), read("a"), end("disposed")]).is_empty());
        assert!(ids(vec![start(), put(0, "a"), take(1, Some("canceled")), end("user")]).is_empty());
        assert!(ids(vec![start(), put(0, "a"), end("disposed")]).is_empty());
        assert!(ids(vec![start(), put(0, "a"), take(1, None), put(0, "a"), end("disposed")]).is_empty());
        // dropped with no turn on: given back before
        assert!(ids(vec![put(0, "a"), take(1, Some("canceled")), start(), end("disposed")]).is_empty());
        // the person has gone on since; a fork's parent isn't asked
        assert!(ids(vec![start(), put(0, "a"), take(1, None), end("disposed"), read("next")]).is_empty());
        assert!(ids(vec![start(), put(0, "a"), take(1, None), end("disposed"), ("session/end-seed", json!({"inherited": true}))]).is_empty());
        assert_eq!(ids(vec![start(), put(0, "a"), take(1, None), end("disposed"), ("session/end-seed", json!({}))]), ["a"]);
    }

    /// What Stop ended reads as stopped, or as not run, live and in the session's history: never as a
    /// failure with dsh's words for it.
    #[test]
    fn what_a_stop_ended_reads_as_stopped() {
        for (code, words, want) in [("ABORTED_BEFORE_DISPATCH", "tool call aborted before dispatch", "The task was stopped, so this tool call was not run."), ("ABORTED", "tool call aborted", "interrupted"), ("ASK_ABORTED", "the turn was stopped", "interrupted")] {
            let call = json!({"callId": "c1", "name": "bash", "arguments": "{\"command\":\"ls\"}"});
            let result = json!({"message": {"toolCallId": "c1", "isError": true, "content": [{"type": "text", "text": format!("Error: {words}")}]}, "error": {"name": "AbortError", "code": code}});
            let mut c = Conv::default();
            let mut out = vec![];
            c.frame("s", &json!({"type": "event", "event": {"seq": 1, "type": "tool/call", "data": call}}), &mut out);
            c.frame("s", &json!({"type": "event", "event": {"seq": 2, "type": "tool/result", "data": result}}), &mut out);
            assert!(out.iter().any(|e| matches!(e, Ev::ToolDone { error: Some(e), .. } if e == want)), "{out:?}");
            assert_eq!(ended_by_stop(&result), Some(want));
        }
        assert_eq!(ended_by_stop(&json!({"error": {"code": "ENOENT"}})), None);
    }

    fn ev(seq: u64, kind: &str, data: Value) -> Value {
        json!({"type": "event", "event": {"type": kind, "seq": seq, "time": 0, "data": data}})
    }

    /// dsh died with a command running, and a later dsh opened the session: the result it writes
    /// for the call cut off in its step (TOOL_OUTCOME_UNKNOWN) doesn't put the step in the
    /// background, and a command that was in the background ends at `session/end-seed`, where
    /// the later dsh took the session over. Streamed or read back, the same.
    /// After a compaction the context's size is an estimate, live and read back, until a reply says.
    #[test]
    fn a_compaction_gives_an_estimate_of_the_context() {
        let reply = |seq: u64, input: u64| json!({"seq": seq, "type": "assistant/message", "data": {"message": {"content": [{"type": "text", "text": "ok"}]}, "usage": {"inputTokens": input, "outputTokens": 100}}});
        let events = [
            reply(1, 20_000),
            reply(2, 50_000),
            json!({"seq": 3, "type": "compaction/summary", "data": {"shadowedTokenCount": 25_000}}),
            json!({"seq": 4, "type": "user/message", "surfaceOp": {"op": "replace", "startSeq": 1, "endSeq": 2}, "data": {"source": {"kind": "compact-checkpoint"}, "content": [{"type": "text", "text": "x".repeat(4_000)}]}}),
        ];
        let mut c = Conv::default();
        let mut out = vec![];
        for e in &events {
            c.event("s", e, &mut out);
        }
        assert!(matches!(out.last(), Some(Ev::ContextEstimate { tokens: 26_100, .. })), "{out:?}");
        // the same from the stored events
        let mut again = Conv::default();
        events.iter().for_each(|e| again.quiet(e));
        assert_eq!((again.used, again.estimated), (Some((26_100, 0)), true));
        // never under what was there with nothing said, nor over what it was
        let mut c = Conv::default();
        for e in [reply(1, 20_000), json!({"seq": 2, "type": "compaction/summary", "data": {"shadowedTokenCount": 900_000}}), events[3].clone()] {
            c.quiet(&e);
        }
        assert_eq!(c.used, Some((20_100, 0)));
        c.event("s", &reply(5, 27_000), &mut out);
        assert_eq!((c.used, c.estimated), (Some((27_000, 100)), false));
    }

    #[test]
    fn commands_of_a_dsh_that_died_end_with_it() {
        let reg = |seq, job: &str, call: &str| ev(seq, "job/registered", json!({"jobId": job, "owner": "s", "kind": "bash", "label": "x", "startedAt": 1_000, "toolCall": {"callId": call}}));
        let bg = |seq, call: &str| ev(seq, "tool/result", json!({"message": {"toolCallId": call, "isError": false, "content": [{"type": "text", "text": "started background job"}]}}));
        let cut = |seq, call: &str| {
            ev(seq, "tool/result", json!({"message": {"id": format!("interrupted-tool-result-{call}-{seq}"), "toolCallId": call, "isError": true, "content": [{"type": "text", "text": "The tool call was interrupted"}]}, "error": {"name": "ToolOutcomeUnknownError", "code": "TOOL_OUTCOME_UNKNOWN"}}))
        };
        let call = |seq, id: &str| ev(seq, "tool/call", json!({"callId": id, "name": "bash", "arguments": "{\"command\":\"x\"}"}));
        let frames = [
            call(1, "c1"), reg(2, "bash-1", "c1"), bg(3, "c1"),
            call(4, "c2"), reg(5, "bash-2", "c2"),
            // dsh died here; the next one opens the session
            cut(6, "c2"), ev(7, "turn/end", json!({"turn": 1, "reason": {"kind": "interrupted"}})), ev(8, "session/end-seed", json!({})),
        ];
        let mut c = Conv::default();
        let mut out = Vec::new();
        for f in &frames {
            c.frame("s", f, &mut out);
        }
        let marks: Vec<(String, String, String)> = out
            .iter()
            .filter_map(|e| match e {
                Ev::ToolBackground { call_id, background: b, .. } => Some((call_id.clone(), b.status.clone(), b.text.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            marks,
            [("c1".to_string(), "running".to_string(), "in background".to_string()), ("c1".into(), "stopped".into(), crate::agent::ENDED_WITH_AGENT.into())]
        );
        let assistant = |seq, id: &str| json!({"type": "event", "event": {"type": "assistant/message", "seq": seq, "time": 0, "data": {"message": {"content": [{"type": "tool-call", "id": id, "name": "bash", "arguments": "{\"command\":\"x\"}"}]}}}});
        let records: Vec<Value> = [assistant(0, "c1"), reg(2, "bash-1", "c1"), bg(3, "c1"), assistant(4, "c2"), reg(5, "bash-2", "c2"), frames[5].clone(), frames[6].clone(), frames[7].clone()]
            .into_iter()
            .map(|f| json!({"event": f["event"]}))
            .collect();
        let rows = history(&records, &HashMap::new());
        let tools: Vec<(String, Option<String>)> = rows.iter().filter_map(|(m, _)| m.tool.as_ref()).map(|t| (t.id.clone(), t.background.as_ref().map(|b| b.text.clone()))).collect();
        assert_eq!(tools, [("c1".to_string(), Some(crate::agent::ENDED_WITH_AGENT.to_string())), ("c2".into(), None)]);
        // the call cut off reads as one that never finished
        let c2 = rows.iter().find(|(m, _)| m.tool.as_ref().is_some_and(|t| t.id == "c2")).unwrap();
        assert!(c2.0.content.trim_start_matches("Error: ").starts_with(crate::code_state::TOOL_MISSING), "{}", c2.0.content);
    }

    /// A fork (Rewind) starts with the events it was made from: a server left running there still
    /// runs, and its end is in the first session's events. A later dsh that opens the fork ends it.
    #[test]
    fn a_fork_doesnt_end_what_runs_in_the_session_it_was_made_from() {
        let assistant = |seq, id: &str| ev(seq, "assistant/message", json!({"message": {"content": [{"type": "tool-call", "id": id, "name": "bash", "arguments": "{\"command\":\"x\"}"}]}}));
        let reg = |seq, job: &str, call: &str| ev(seq, "job/registered", json!({"jobId": job, "owner": "s", "kind": "bash", "label": "x", "startedAt": 1_000, "toolCall": {"callId": call}}));
        let res = |seq, call: &str| ev(seq, "tool/result", json!({"message": {"toolCallId": call, "isError": false, "content": [{"type": "text", "text": "started"}]}}));
        let text = |evs: &[Value]| history(evs, &HashMap::new()).into_iter().find_map(|(m, _)| m.tool?.background).map(|b| b.text);
        let mut fork = vec![assistant(0, "c1"), reg(2, "bash-1", "c1"), res(3, "c1"), ev(4, "session/end-seed", json!({"inherited": true}))];
        assert_eq!(text(&fork).as_deref(), Some("in background"));
        let mut first = fork[..3].to_vec();
        assert!(backgrounds(&first)["job:s:bash-1"].running());
        first.push(ev(4, "job/settled", json!({"jobId": "bash-1", "owner": "s", "status": "killed", "startedAt": 1_000, "finishedAt": 5_000})));
        assert_eq!(backgrounds(&first)["job:s:bash-1"].text, "stopped after 4s");
        assert_eq!(owner_of("job:s:bash-1"), Some("s"));
        fork.push(ev(5, "session/end-seed", json!({})));
        assert_eq!(text(&fork).as_deref(), Some(crate::agent::ENDED_WITH_AGENT));
    }

    /// A step whose command outlives it is marked "in background" with its row; its end comes
    /// later with how and after how long. A command that ends within its step isn't marked.
    #[test]
    fn a_command_left_running_is_marked_and_its_end_follows() {
        let reg = |seq, job: &str, call: &str| ev(seq, "job/registered", json!({"jobId": job, "owner": "s", "kind": "bash", "label": "x", "startedAt": 1_000, "toolCall": {"callId": call}}));
        let res = |seq, call: &str| ev(seq, "tool/result", json!({"message": {"toolCallId": call, "isError": false, "content": [{"type": "text", "text": "started background job"}]}}));
        let settled = |seq, job: &str, status: &str, detail: &str| ev(seq, "job/settled", json!({"jobId": job, "owner": "s", "status": status, "startedAt": 1_000, "finishedAt": 5_000, "detail": detail}));
        let call = |seq, id: &str| ev(seq, "tool/call", json!({"callId": id, "name": "bash", "arguments": "{\"command\":\"x\"}"}));
        let frames = [
            call(1, "c1"), reg(2, "bash-1", "c1"), res(3, "c1"),
            call(4, "c2"), reg(5, "bash-2", "c2"), settled(6, "bash-2", "completed", "exit code: 0"), res(7, "c2"),
            call(8, "c3"), reg(9, "bash-3", "c3"), res(10, "c3"),
            settled(11, "bash-1", "completed", "exit code: 3"),
            settled(12, "bash-3", "killed", "signal: SIGTERM; cancelled by the user"),
        ];
        let mut c = Conv::default();
        let mut out = Vec::new();
        for f in &frames {
            c.frame("s", f, &mut out);
        }
        let marks: Vec<(String, String, String, Option<i32>)> = out
            .iter()
            .filter_map(|e| match e {
                Ev::ToolBackground { call_id, background: b, .. } => Some((call_id.clone(), b.row_id.clone(), b.text.clone(), b.exit_code)),
                _ => None,
            })
            .collect();
        assert_eq!(
            marks,
            [
                ("c1".to_string(), "job:s:bash-1".to_string(), "in background".to_string(), None),
                ("c3".into(), "job:s:bash-3".into(), "in background".into(), None),
                ("c1".into(), "job:s:bash-1".into(), "exited with code 3 after 4s".into(), Some(3)),
                ("c3".into(), "job:s:bash-3".into(), "stopped after 4s".into(), None),
            ]
        );
        // the ToolBackground comes after the step's ToolDone
        let done = out.iter().position(|e| matches!(e, Ev::ToolDone { call_id, .. } if call_id == "c1")).unwrap();
        let bg = out.iter().position(|e| matches!(e, Ev::ToolBackground { call_id, .. } if call_id == "c1")).unwrap();
        assert!(done < bg);
        // the history keeps the end
        let assistant = |seq, id: &str| json!({"type": "event", "event": {"type": "assistant/message", "seq": seq, "time": 0, "data": {"message": {"content": [{"type": "tool-call", "id": id, "name": "bash", "arguments": "{\"command\":\"x\"}"}]}}}});
        let records: Vec<Value> = [assistant(0, "c1"), reg(2, "bash-1", "c1"), res(3, "c1"), assistant(4, "c2"), reg(5, "bash-2", "c2"), settled(6, "bash-2", "completed", "exit code: 0"), res(7, "c2"), settled(11, "bash-1", "failed", "")]
            .into_iter()
            .map(|f| json!({"event": f["event"]}))
            .collect();
        let rows = history(&records, &HashMap::new());
        let bgs: Vec<Option<String>> = rows.iter().filter_map(|(m, _)| m.tool.as_ref()).map(|t| t.background.as_ref().map(|b| format!("{} {}", b.status, b.text))).collect();
        assert_eq!(bgs, [Some("failed failed".to_string()), None]);
        // a dsh that names the code itself; an exit with no code
        assert_eq!(ended("r".into(), &json!({"status": "completed", "exitCode": 2, "startedAt": 0, "finishedAt": 185_000}), 0).text, "exited with code 2 after 3m 05s");
        assert_eq!(ended("r".into(), &json!({"status": "completed", "startedAt": 0, "finishedAt": 1_000}), 0).text, "exited after 1s");
    }

    /// A stopped subagent is marked on the step that started it; one that finished isn't, nor another's.
    #[test]
    fn a_stopped_subagent_is_marked() {
        let ev = |seq: u64, kind: &str, data: Value| json!({"seq": seq, "type": kind, "data": data});
        let end = |child: &str, why: &str| json!({"target": "next-step", "start": 0, "removedCount": 0, "inserted": [{"id": child, "source": {"kind": "subagent-settled", "stopReason": why, "senderSessionId": child}}]});
        let started = |call: &str, name: &str| json!({"message": {"toolCallId": call, "content": [{"type": "text", "text": format!("started subagent {name}")}]}});
        let mut jobs = Jobs::default();
        let mut news = Vec::new();
        for e in [
            ev(1, "subagent/catalog", json!({"childId": "c1", "name": "ada"})),
            ev(2, "tool/result", started("t1", "ada")),
            ev(3, "subagent/catalog", json!({"childId": "c2", "name": "bo"})),
            ev(4, "tool/result", started("t2", "bo")),
            ev(5, "agent/inbox/spliced", end("c2", "completed")),
            ev(6, "agent/inbox/spliced", end("c1", "aborted")),
            ev(7, "agent/inbox/spliced", end("c9", "aborted")),
        ] {
            news.extend(jobs.feed("s", &e));
        }
        assert_eq!(news.iter().map(|(c, b)| (c.as_str(), b.status.as_str(), b.text.as_str())).collect::<Vec<_>>(), [("t1", "stopped", "stopped")]);
    }

    #[test]
    fn a_fork_takes_back_whole_turns_or_cuts_before_a_steer() {
        let typed = |text: &str| json!({"source": {"kind": "user"}, "content": [{"type": "text", "text": text}]});
        let note = json!({"source": {"kind": "system"}, "content": [{"type": "text", "text": "<system-reminder>…"}]});
        let msg = |seq, data: Value| {
            let mut e = ev(seq, "user/message", data);
            e["event"]["surfaceOp"] = json!({"op": "append"});
            e
        };
        let records = vec![
            msg(0, note.clone()),
            msg(1, typed("first")),
            ev(2, "turn/start", json!({})),
            ev(3, "assistant/message", json!({})),
            ev(4, "turn/end", json!({})),
            ev(5, "session/title", json!({})),
            msg(6, typed("second")),
            ev(7, "turn/start", json!({})),
            ev(8, "assistant/message", json!({})),
            msg(9, typed("a steer")),
            ev(10, "assistant/message", json!({})),
            ev(11, "turn/end", json!({})),
        ];
        // the second turn back: the first turn and the title after it stay
        assert_eq!(fork_boundary(&records, 6), Some(5));
        // the steer back: the second turn up to it stays
        assert_eq!(fork_boundary(&records, 9), Some(8));
        // the first turn: no turn ended before it
        assert_eq!(fork_boundary(&records, 1), None);
        // a turn that starts before its message
        let records = vec![msg(0, typed("one")), ev(1, "turn/start", json!({})), ev(2, "turn/end", json!({})), ev(3, "turn/start", json!({})), msg(4, typed("two"))];
        assert_eq!(fork_boundary(&records, 4), Some(2));
    }
    fn st(kind: &str, extra: Value) -> Value {
        let mut f = json!({"type": kind, "attemptId": "a1", "revision": 1});
        for (k, v) in extra.as_object().unwrap() {
            f[k] = v.clone();
        }
        json!({"type": "assistant-stream", "frame": f})
    }
    fn chunk(c: Value) -> Value {
        st("chunk", json!({"chunk": c}))
    }

    /// One reply as dsh streams it (the shapes seen from dsh 0.3.0-rc.2): thinking, text, a tool
    /// call, the durable message, the stream's end, the call and its result, the turn's end.
    #[test]
    fn a_stopped_turns_notes_are_known() {
        let mut c = Conv::default();
        let mut out = Vec::new();
        let splice = |seq, target: &str, start, removed, inserted: Value| ev(seq, "agent/inbox/spliced", json!({"target": target, "start": start, "removedCount": removed, "inserted": inserted}));
        let note = json!([{"id": "n1", "role": "user", "content": [], "source": {"kind": "system-reminder"}}]);
        let steer = json!([{"id": "u1", "role": "user", "content": [], "source": {"kind": "user"}}]);
        // dsh's note and the person's steer wait for a step; the step takes the note alone
        c.frame("s", &splice(1, "next-step", 0, 0, note.clone()), &mut out);
        assert!(!c.frame("s", &splice(2, "next-step", 0, 1, json!([])), &mut out).steered, "dsh's note isn't a steer");
        c.frame("s", &splice(3, "next-step", 0, 0, note), &mut out);
        c.frame("s", &splice(4, "next-step", 1, 0, steer.clone()), &mut out);
        // the turn is stopped: both come back to the head of the turn queue, then the person's message
        c.frame("s", &splice(5, "next-step", 0, 2, json!([])), &mut out);
        let back = json!([{"id": "n1", "role": "user", "content": [], "source": {"kind": "system-reminder"}}, steer[0]]);
        c.frame("s", &splice(6, "next-turn", 0, 0, back), &mut out);
        c.frame("s", &splice(7, "next-turn", 2, 0, json!([{"id": "u2", "role": "user", "content": [], "source": {"kind": "user"}}])), &mut out);
        assert_eq!(c.stale(), ["n1"]);
        // dsh's own follow-up (a background job ended) was never a step's: it stays
        c.frame("s", &splice(8, "next-turn", 3, 0, json!([{"id": "f1", "role": "user", "content": [], "source": {"kind": "job"}}])), &mut out);
        assert_eq!(c.stale(), ["n1"]);
        c.frame("s", &splice(9, "next-turn", 0, 1, json!([])), &mut out);
        assert!(c.stale().is_empty());
        // a steer the step takes is noted
        c.frame("s", &splice(10, "next-step", 0, 0, json!([{"id": "u3", "role": "user", "content": [], "source": {"kind": "user"}}])), &mut out);
        assert!(c.frame("s", &splice(11, "next-step", 0, 1, json!([])), &mut out).steered);
    }

    #[test]
    fn a_patch_reads_as_the_screen_wants_it() {
        let v = screen_input("apply_patch", r#"{"input": "*** Begin Patch\n*** Add File: a.txt\n+a\n*** End Patch"}"#);
        assert_eq!(v["patch_text"], v["input"]);
        assert_eq!(screen_input("edit", r#"{"input": "x"}"#).get("patch_text"), None);
        assert_eq!(screen_input("apply_patch", "not json"), Value::String("not json".into()));
    }

    #[test]
    fn a_streamed_reply_reads_in_order() {
        let mut c = Conv::default();
        let mut out = Vec::new();
        let frames = [
            ev(10, "turn/start", json!({"turn": 1})),
            ev(11, "request/context", json!({"contextWindow": 32768})),
            st("start", json!({"startedAfterSeq": 11})),
            chunk(json!({"type": "block-start", "index": 0, "blockType": "reasoning"})),
            chunk(json!({"type": "reasoning-delta", "index": 0, "text": "Look "})),
            chunk(json!({"type": "reasoning-delta", "index": 0, "text": "first."})),
            chunk(json!({"type": "text-delta", "index": 1, "text": "I'll "})),
            chunk(json!({"type": "text-delta", "index": 1, "text": "look."})),
            chunk(json!({"type": "tool-call-delta", "index": 2, "id": "c1", "name": "bash", "argumentsDelta": ""})),
            chunk(json!({"type": "tool-call-delta", "index": 2, "id": "c1", "name": "bash", "argumentsDelta": "{\"command\": \"ls\"}"})),
            chunk(json!({"type": "block-end", "index": 0, "block": {"type": "reasoning", "text": "Look first."}})),
            chunk(json!({"type": "block-end", "index": 2, "block": {"type": "tool-call", "id": "c1", "name": "bash", "arguments": "{\"command\":\"ls\"}"}})),
            chunk(json!({"type": "usage", "usage": {"inputTokens": 1200, "outputTokens": 60}})),
            ev(12, "assistant/message", json!({"message": {"content": [{"type": "reasoning", "text": "Look first."}, {"type": "text", "text": "I'll look."}, {"type": "tool-call", "id": "c1", "name": "bash", "arguments": "{\"command\":\"ls\"}"}]}})),
            st("end", json!({"outcome": {"kind": "committed", "eventType": "assistant/message", "seq": 12}})),
            ev(13, "tool/call", json!({"callId": "c1", "name": "bash", "arguments": "{\"command\":\"ls\"}"})),
            ev(14, "tool/result", json!({"message": {"toolCallId": "c1", "isError": false, "content": [{"type": "text", "text": "a.txt\n"}]}})),
            ev(15, "todo/write", json!({"todos": [{"content": "Look", "status": "completed"}]})),
            ev(16, "turn/end", json!({"turn": 1, "reason": {"kind": "completed"}})),
        ];
        let mut ended = false;
        for f in &frames {
            ended |= c.frame("s", f, &mut out).turn_ended;
        }
        assert!(ended && !c.in_turn);
        let names: Vec<String> = out.iter().map(|e| serde_json::to_value(e).unwrap()["ev"].as_str().unwrap().to_string()).collect();
        assert_eq!(
            names,
            [
                "reasoning_delta", "reasoning_delta", "reasoning_done", "text_delta", "text_delta", "tool_start", "tool_input_delta",
                "tool_call", "token_usage", "text_done", "tool_exec", "tool_done", "todo_state", "turn_done"
            ]
        );
        assert!(matches!(&out[7], Ev::ToolCall { input, .. } if input["command"] == "ls"));
        assert!(matches!(&out[8], Ev::TokenUsage { prompt_tokens: Some(1200), effective_budget: Some(32768), .. }));
        assert!(matches!(&out[11], Ev::ToolDone { output, error: None, name, .. } if output == "a.txt\n" && name == "bash"));
        assert!(matches!(&out[12], Ev::TodoState { state, .. } if state.todos[0].status == "completed"));
        assert!(matches!(out.last(), Some(Ev::TurnDone { success: Some(true), .. })));
        // a repeated event (a snapshot taken again) is shown once
        let mut again = Vec::new();
        c.frame("s", &frames[16], &mut again);
        assert!(again.is_empty());
    }

    #[test]
    fn failures_stops_and_late_joins() {
        let mut c = Conv::default();
        let mut out = Vec::new();
        // an error result: the error without dsh's "Error: ", and noted for the loop guard
        c.frame("s", &ev(1, "tool/call", json!({"callId": "c1", "name": "web_fetch", "arguments": "{\"url\":\"http://x\"}"})), &mut out);
        let n = c.frame("s", &ev(2, "tool/result", json!({"message": {"toolCallId": "c1", "isError": true, "content": [{"type": "text", "text": "Error: refused"}]}})), &mut out);
        assert_eq!(n.ended, [("web_fetch".to_string(), Some("refused".to_string()), json!({"url": "http://x"}), false)]);
        assert!(matches!(&out[..], [Ev::ToolStart { .. }, Ev::ToolCall { .. }, Ev::ToolExec { .. }, Ev::ToolDone { error: Some(e), .. }] if e == "refused"));
        // a turn stopped with a call still running: the call is closed, the turn says why
        out.clear();
        c.frame("s", &ev(3, "tool/call", json!({"callId": "c2", "name": "bash", "arguments": "{\"command\":\"sleep 9\"}"})), &mut out);
        out.clear();
        c.frame("s", &ev(4, "turn/end", json!({"reason": {"kind": "aborted", "reason": {"kind": "user"}}})), &mut out);
        assert!(matches!(&out[..], [Ev::ToolDone { error: Some(e), .. }, Ev::TurnStopped { reason: StopReason::Interrupted, .. }, Ev::TurnDone { success: Some(false), .. }] if e == "interrupted"));
        // a model error says what went wrong
        out.clear();
        c.frame("s", &ev(5, "turn/end", json!({"reason": {"kind": "error", "error": {"message": "connection refused", "code": "TRANSPORT"}}})), &mut out);
        assert!(matches!(&out[0], Ev::TurnStopped { reason: StopReason::Failure, message, .. } if message == "connection refused"));
        // joined after the reply streamed: the durable message gives all of it
        out.clear();
        c.frame("s", &ev(6, "assistant/message", json!({"message": {"content": [{"type": "text", "text": "Hi."}, {"type": "tool-call", "id": "c3", "name": "todo_write", "arguments": "{}"}]}})), &mut out);
        assert!(matches!(&out[..], [Ev::TextDelta { text, .. }, Ev::TextDone { .. }, Ev::ToolStart { name, .. }, Ev::ToolCall { .. }] if text == "Hi." && name == "todowrite"));
        // an abandoned reply takes its text back
        out.clear();
        c.frame("s", &st("start", json!({})), &mut out);
        c.frame("s", &chunk(json!({"type": "text-delta", "text": "Par"})), &mut out);
        c.frame("s", &st("end", json!({"outcome": {"kind": "abandoned"}})), &mut out);
        assert!(matches!(&out[..], [Ev::TextDelta { .. }, Ev::TextReplace { text, .. }, Ev::TextDone { .. }] if text.is_empty()));
    }

    #[test]
    fn calls_made_together_that_fail_are_one_failure() {
        let (mut c, mut rest) = (Conv::default(), vec![]);
        // three at once that fail alike are one failure for the loop guard; one made after they were
        // known is the next
        let call = |n: u64, id: &str| ev(n, "tool/call", json!({"callId": id, "name": "web_search", "arguments": "{\"queries\":[\"a\"]}"}));
        let fail = |n: u64, id: &str| ev(n, "tool/result", json!({"message": {"toolCallId": id, "content": [{"type": "text", "text": "Error: no"}], "isError": true}}));
        let mut seen = vec![];
        for f in [call(101, "p1"), call(102, "p2"), call(103, "p3"), fail(104, "p2"), fail(105, "p1"), fail(106, "p3"), call(107, "p4"), fail(108, "p4")] {
            seen.extend(c.frame("s", &f, &mut rest).ended.into_iter().map(|e| e.3));
        }
        assert_eq!(seen, [false, true, true, false]);
    }

    /// Opened while a reply streams: the snapshot's compact stream gives what came so far, and the
    /// live chunks carry on from there.
    #[test]
    fn joining_mid_reply_shows_what_streamed() {
        let mut c = Conv::default();
        let mut out = Vec::new();
        let snap = json!({"type": "snapshot", "cursor": 40, "records": [
            {"event": {"type": "turn/start", "seq": 39, "data": {"turn": 2}}},
            {"event": {"type": "request/context", "seq": 40, "data": {"contextWindow": 8192}}}
        ], "projections": {"values": {"title": "Fix it"}}, "assistantStream": {"revision": 3, "activeAttempt": {
            "attemptId": "s:7", "startedAfterSeq": 40, "turn": 2, "step": 1, "nextIndex": 4, "stream": [
                {"type": "reasoning-chunks", "time0": 0, "index": 0, "dt": [0, 1], "texts": ["Hm", "m."]},
                {"type": "text-chunks", "time0": 2, "index": 2, "dt": [0], "texts": ["Do"]},
                {"type": "tool-call-chunks", "time0": 3, "index": 3, "dt": [0], "id": "c9", "name": "read", "args": ["{\"file_path\""]}
            ]}}});
        c.frame("s", &snap, &mut out);
        assert!(c.in_turn && c.window == Some(8192) && c.title.as_deref() == Some("Fix it"));
        let names: Vec<String> = out.iter().map(|e| serde_json::to_value(e).unwrap()["ev"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["reasoning_delta", "reasoning_delta", "reasoning_done", "text_delta", "tool_start", "tool_input_delta"]);
        out.clear();
        let live = json!({"type": "assistant-stream", "frame": {"type": "chunk", "attemptId": "s:7", "revision": 3, "index": 4, "chunk": {"type": "tool-call-delta", "id": "c9", "argumentsDelta": ": \"a\"}"}}});
        c.frame("s", &live, &mut out);
        assert!(matches!(&out[..], [Ev::ToolInputDelta { call_id, .. }] if call_id == "c9"));
        // an event the snapshot held, sent again, is skipped
        out.clear();
        c.frame("s", &ev(40, "request/context", json!({"contextWindow": 1})), &mut out);
        assert_eq!(c.window, Some(8192));
    }

    #[test]
    fn the_transcript_keeps_what_the_person_and_the_agent_said() {
        let rec = |seq: u64, kind: &str, data: Value| json!({"type": "event", "event": {"type": kind, "seq": seq, "data": data}});
        let records = vec![
            rec(1, "system/message", json!({"message": {"content": [{"type": "text", "text": "You are…"}]}})),
            rec(2, "user/message", json!({"source": {"kind": "user"}, "content": [{"type": "text", "text": "Fix it"}, {"type": "image", "attachment": {"attachmentId": "img1", "mediaType": "image/png"}}]})),
            rec(3, "user/message", json!({"source": {"kind": "runtime-context"}, "content": [{"type": "text", "text": "<system-reminder>…"}]})),
            rec(4, "assistant/message", json!({"message": {"content": [{"type": "reasoning", "text": "hm"}, {"type": "text", "text": "Looking."}, {"type": "tool-call", "id": "c1", "name": "edit", "arguments": "{\"file_path\":\"a\"}"}]}})),
            rec(5, "tool/result", json!({"message": {"toolCallId": "c1", "isError": true, "content": [{"type": "text", "text": "stale"}]}})),
            rec(6, "assistant/message", json!({"message": {"content": [{"type": "tool-call", "id": "c2", "name": "bash", "arguments": "{}"}]}})),
        ];
        let mut images = HashMap::new();
        images.insert("img1".to_string(), ("image/png".to_string(), "QUJD".to_string()));
        let rows = history(&records, &images);
        let kinds: Vec<(&str, &str)> = rows.iter().map(|(m, _)| (m.role.as_str(), m.content.as_str())).collect();
        assert_eq!(kinds, [("user", "Fix it"), ("assistant", "Looking."), ("tool", "Error: stale"), ("tool", "")]);
        assert_eq!(rows[0].0.images, [("image/png".to_string(), "QUJD".to_string())]);
        assert_eq!(rows[2].0.tool.as_ref().unwrap().input["file_path"], "a");
        assert_eq!(rows.iter().map(|r| r.1).collect::<Vec<_>>(), [2, 4, 4, 6]);
        assert_eq!(picture_ids(&records).len(), 1);
        let open = unfinished(&records);
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, "c2");
    }
}
