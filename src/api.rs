//! OpenAI-compatible calls to llama-server (or any remote OpenAI-compatible endpoint):
//! streaming replies, compaction summaries, and title generation.
use crate::effort::Effort;
use crate::glimmer::Preset;
use crate::repaint::Repaint;
use crate::store::{Chat, Compact, Message, ModelProfile, Settings};
use crate::vendor::{Vendor, api as company};
use serde_json::{Map, Value, json};
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

pub enum Event {
    Reasoning(String),
    Content(String),
    Usage { prompt: u64, completion: u64 },
    Speed(f64),
    Done(Result<(), String>),
}

/// How an answer ended, by the reason its server gives (every protocol's word for it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Whole,
    /// At a length limit: the request's own, or the model's context.
    Cut,
    /// By a filter, or a refusal.
    Filtered,
    /// The server ran short of something partway (DeepSeek).
    Busy,
}

impl End {
    pub fn of(reason: &str) -> End {
        match reason {
            "length" | "max_tokens" | "max_output_tokens" | "model_context_window_exceeded" => End::Cut,
            "content_filter" | "refusal" => End::Filtered,
            "insufficient_system_resource" => End::Busy,
            _ => End::Whole,
        }
    }

    /// A reply's end: one that isn't whole says so (what came of it stays).
    pub fn reply(self) -> Result<(), String> {
        Err(match self {
            End::Whole => return Ok(()),
            End::Cut => "The reply was cut off at its length limit. Send “go on” for the rest.",
            End::Filtered => "A content filter stopped the reply.",
            End::Busy => "The model's server ran short of resources, so the reply isn't whole. Try again in a moment.",
        }
        .into())
    }
}

pub struct Stream {
    pub rx: Receiver<Event>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Clone, Debug)]
pub struct Sampling {
    pub temperature: f32,
    pub top_p: f32,
    pub min_p: f32,
    pub repeat_penalty: f32,
    pub max_tokens: u32,
    pub seed: Option<i64>,
    pub thinking: bool,
    /// How hard the model thinks while `thinking` is on.
    pub effort: Effort,
}

impl Sampling {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            temperature: s.temperature,
            top_p: s.top_p,
            min_p: s.min_p,
            repeat_penalty: s.repeat_penalty,
            max_tokens: s.max_tokens,
            seed: s.seed,
            thinking: s.thinking,
            effort: s.think_effort,
        }
    }
}

/// A reply's thinking fields for the local server: the template's switch and the level (see `effort`).
/// Glimmer's levels are other words, it has no "off" (what comes nearest is the lowest, cut short) and
/// its template takes no switch.
fn thinking_fields(p: &ModelProfile, effort: Effort) -> Map<String, Value> {
    let mut m = Map::new();
    if p.is_glimmer() {
        m.insert("reasoning_effort".into(), json!(effort.glimmer()));
        if !effort.thinks() {
            m.insert("reasoning_budget_tokens".into(), json!(0));
        }
        return m;
    }
    m.insert("chat_template_kwargs".into(), json!({"enable_thinking": effort.thinks()}));
    m.insert("reasoning_effort".into(), json!(effort.api()));
    m
}

/// No thinking for a title or a fact.
fn short_answer(p: &ModelProfile) -> Map<String, Value> {
    if p.is_glimmer() { thinking_fields(p, Effort::Off) } else { [("chat_template_kwargs".to_string(), json!({"enable_thinking": false}))].into_iter().collect() }
}

pub const COMPACT_PROMPT: &str = "Summarize our conversation so far as a briefing for yourself, so you can continue it \
without the original messages. Keep: my goals and preferences, decisions made, important facts and numbers, any code \
or file contents that still matter (verbatim if short), and open questions. If the system message has a summary of an \
earlier part of this conversation, carry over what still matters from it. Leave out the rest of the system message: you \
will get its instructions and its memory of facts about me again, so an instruction or a remembered fact belongs in the \
briefing only if we talked about it in this conversation. Use concise bullet points. Do not add commentary.";

/// What a summary may think, in tokens. Its request asks for the level of the reply before it, as
/// the level stands at the top of the prompt; this keeps the thinking short at any level.
const SUMMARY_THINKING: u32 = 256;
/// A summary's length at most, in tokens.
const SUMMARY_TOKENS: u32 = 4096;
/// Added to `COMPACT_PROMPT` after a summary that didn't fit.
const SHORTER: &str = " Keep it under 1,200 words, the most important first: your last try was too long and was cut off.";

pub const TITLE_PROMPT: &str = "Generate a concise 3 to 6 word title for this conversation. Output ONLY the title, with no quotes, punctuation at the end, or explanation.";

pub const FACT_PROMPT: &str = "You turn a chat message into one line for a memory note that an assistant reads at the start \
of later chats with the same user. Reply with the line only: at most 25 words, plain text, no quotes and no lead-in. When it's \
about the user, write it in the third person without a name, for example: Prefers Rust for desktop apps.";

/// The prompt's size in tokens before a send, as `api_messages` would build it (bytes / 3, plus the
/// memory note and attachments).
pub fn estimate_chat_tokens(s: &Settings, chat: &Chat) -> u64 {
    let mut chars: u64 = s.system.trim().len() as u64 + chat.system.trim().len() as u64;
    if let Some(c) = &chat.compact {
        chars += c.summary.len() as u64;
    }
    let start = chat.compact.as_ref().map(|c| c.upto).unwrap_or(0).min(chat.messages.len());
    let mut toks: u64 = chars / 3 + crate::memory::prompt_tokens(s);
    for m in &chat.messages[start..] {
        // mirrors `api::api_messages`: reasoning is never sent, and empty assistant turns are skipped
        if m.role == "assistant" && m.content.is_empty() {
            continue;
        }
        toks += 4 + m.content.len() as u64 / 3;
        for a in &m.attachments {
            toks += a.approx_tokens();
        }
    }
    toks
}

/// The messages array sent to the model. The memory block (`memory::for_prompt`) and the
/// compaction summary go into the system prompt.
pub fn api_messages(settings: &Settings, chat: &Chat, msgs: &[Message], memory: Option<&str>) -> Vec<Value> {
    let mut system: Vec<String> = [settings.system.trim(), chat.system.trim(), memory.unwrap_or("").trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    if let Some(c) = &chat.compact {
        system.push(format!(
            "Summary of the earlier part of this conversation (older messages were compacted):\n{}",
            c.summary
        ));
    }
    let mut out = vec![];
    if !system.is_empty() {
        out.push(json!({"role": "system", "content": system.join("\n\n")}));
    }
    for m in msgs {
        if m.role == "assistant" {
            if !m.content.is_empty() {
                out.push(json!({"role": "assistant", "content": m.content}));
            }
            continue;
        }
        let mut text = String::new();
        for a in m.attachments.iter().filter(|a| a.kind != "image") {
            text.push_str(&format!("<file name=\"{}\">\n{}\n</file>\n\n", a.name, a.text));
        }
        text.push_str(&m.content);
        let images: Vec<_> = m.attachments.iter().filter(|a| a.kind == "image").collect();
        if images.is_empty() {
            out.push(json!({"role": "user", "content": text}));
        } else {
            let mut parts = vec![json!({"type": "text", "text": if text.is_empty() { "(see image)".to_string() } else { text }})];
            for a in images {
                parts.push(json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{}", a.data)}}));
            }
            out.push(json!({"role": "user", "content": parts}));
        }
    }
    out
}

/// How a chat's last reply was asked for: what its prompt starts with, before the messages.
pub struct Asked {
    profile: ModelProfile,
    /// The chat's summary then: a later one makes another prompt.
    compact: Option<Compact>,
    system: Option<String>,
    effort: Effort,
}

impl Asked {
    /// `messages`: the reply's, from `api_messages`.
    pub fn new(profile: &ModelProfile, chat: &Chat, messages: &[Value], sampling: &Sampling) -> Self {
        Asked {
            profile: profile.clone(),
            compact: chat.compact.clone(),
            system: system_of(messages),
            effort: Effort::effective(sampling.thinking, sampling.effort),
        }
    }
}

/// The system message's text, if the messages start with one.
fn system_of(messages: &[Value]) -> Option<String> {
    messages.first().filter(|m| m["role"] == "system").and_then(|m| m["content"].as_str()).map(String::from)
}

/// Gives the messages this system message (`None`: none) in place of the one they have.
fn set_system(messages: &mut Vec<Value>, system: Option<&str>) {
    if messages.first().is_some_and(|m| m["role"] == "system") {
        messages.remove(0);
    }
    if let Some(s) = system {
        messages.insert(0, json!({"role": "system", "content": s}));
    }
}

/// What a summary is asked for with (`summary_ask`).
#[derive(Default)]
pub struct SummaryAsk {
    messages: Vec<Value>,
    effort: Effort,
    /// The system message without the memory note and the like: for the second try.
    plain_system: Option<String>,
}

impl From<Vec<Value>> for SummaryAsk {
    /// A chat's messages, for a summary with nothing more to it.
    fn from(messages: Vec<Value>) -> Self {
        SummaryAsk { messages, ..Self::default() }
    }
}

/// The request for a summary of `msgs`: it starts exactly as the request for the chat's last reply
/// did (the same system message, thinking level and messages), so a server that kept that prompt
/// reads only what is new. `extra` is what a reply gets now (the memory note and the like). `last`
/// is how the last reply was asked for: the instructions, the note and the level may have changed
/// since, and the local server still has the prompt as it was. (A remote one gets the words set now,
/// so nothing turned off since; a company's, the level of then: its cache goes by it.)
pub fn summary_ask(s: &Settings, chat: &Chat, msgs: &[Message], extra: Option<&str>, last: Option<&Asked>) -> SummaryAsk {
    let mut ask = SummaryAsk {
        messages: api_messages(s, chat, msgs, extra),
        effort: Effort::effective(s.thinking, s.think_effort),
        plain_system: system_of(&api_messages(s, chat, &[], None)),
    };
    if let Some(a) = last.filter(|a| a.profile == *s.profile() && a.compact == chat.compact) {
        if !a.profile.is_remote {
            set_system(&mut ask.messages, a.system.as_deref());
        }
        if !a.profile.is_remote || a.profile.company().is_some() {
            ask.effort = a.effort;
        }
    }
    ask
}

/// The body of a summary's request.
fn summary_body(profile: &ModelProfile, messages: &[Value], effort: Effort, room: u32) -> Value {
    let mut obj = Map::new();
    obj.insert("model".into(), json!(profile.api_model_id()));
    obj.insert("messages".into(), json!(messages));
    obj.insert("stream".into(), json!(false));
    obj.insert("temperature".into(), json!(0.3));
    let mut max = room;
    if !profile.is_remote {
        obj.extend(thinking_fields(profile, effort));
        if effort.thinks() {
            // a cap on the thinking changes nothing in the prompt; the summary keeps its own room
            // (and 64 for the words the server closes the thinking with)
            obj.insert("reasoning_budget_tokens".into(), json!(SUMMARY_THINKING));
            max += SUMMARY_THINKING + 64;
        }
    }
    obj.insert("max_tokens".into(), json!(max));
    Value::Object(obj)
}

/// The summary in an answer, without any thinking, and its size in tokens.
fn summary_of(v: &Value) -> Option<(String, u64)> {
    let msg = &v["choices"][0]["message"];
    let raw = msg["content"].as_str().unwrap_or("").trim();
    // a server that doesn't tell the thinking apart leaves it at the start of the text
    let text = match raw.strip_prefix("<think>") {
        Some(rest) => rest.split_once("</think>").map(|(_, t)| t.trim()).unwrap_or(""),
        None => raw,
    };
    if text.is_empty() {
        return None;
    }
    let guess = text.len() as u64 / 3;
    let usage = &v["usage"];
    let thought = usage["completion_tokens_details"]["reasoning_tokens"].as_u64();
    let has_thoughts = text.len() < raw.len() || ["reasoning_content", "reasoning"].iter().any(|k| msg[*k].as_str().is_some_and(|r| !r.is_empty()));
    let toks = match (usage["completion_tokens"].as_u64(), thought) {
        (Some(all), Some(t)) if t > 0 || !has_thoughts => all.saturating_sub(t),
        (Some(all), None) if !has_thoughts => all,
        _ => guess,
    };
    Some((text.to_string(), toks))
}

/// Resolving the host name, and then connecting (TCP + TLS), to a local or remote endpoint.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Longest wait for the response headers, and longest silence on an open connection after that.
/// A local model can spend minutes on prompt processing before answering, and a non-streaming
/// summary only answers once it's fully generated. ureq's per-read limit also caps the header
/// wait, so both use this one value (a shorter per-read limit would cut the header wait short).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Uploading the request (large histories with images to a slow remote).
const SEND_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// The error text `compact` returns when it was cancelled through its flag.
pub const CANCELLED: &str = "cancelled";

fn agent() -> ureq::Agent {
    agent_with(10)
}

/// For a company's API (`vendor::api`): no redirects, so a key never follows one elsewhere.
pub fn agent_for_companies() -> ureq::Agent {
    agent_with(0)
}

fn agent_with(redirects: u32) -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(redirects)
        .http_status_as_error(false)
        .timeout_resolve(Some(RESOLVE_TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_send_request(Some(SEND_TIMEOUT))
        .timeout_send_body(Some(SEND_TIMEOUT))
        .timeout_recv_response(Some(ANSWER_TIMEOUT))
        .timeout_per_read(Some(ANSWER_TIMEOUT))
        .build()
        .into()
}

/// Readable text for a failed request; timeouts say which wait ran out.
pub fn error_msg(e: &ureq::Error) -> String {
    use ureq::Timeout as T;
    match e {
        ureq::Error::Timeout(T::Resolve | T::Connect) => {
            format!("couldn't reach the model: no connection within {} seconds", CONNECT_TIMEOUT.as_secs())
        }
        ureq::Error::Timeout(T::SendRequest | T::SendBody | T::PerWrite) => {
            format!("couldn't send the request to the model within {} minutes", SEND_TIMEOUT.as_secs() / 60)
        }
        ureq::Error::Timeout(_) => timeout_msg(),
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => timeout_msg(),
        e => e.to_string(),
    }
}

fn timeout_msg() -> String {
    format!("the model didn't answer within {} minutes", ANSWER_TIMEOUT.as_secs() / 60)
}

/// A failed read of the response body that was a timeout.
fn is_timeout(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::TimedOut
        || matches!(e.get_ref().and_then(|x| x.downcast_ref::<ureq::Error>()), Some(ureq::Error::Timeout(_)))
}

/// A fresh agent that is shut down — closing its connection, which tells the server to stop —
/// as soon as `cancel` is set. On Linux that also interrupts a blocked connect handshake, header
/// wait or body read; on Windows (and Wine) it doesn't, so a request that has to return at once
/// on cancel runs under [`unless_cancelled`]. The watcher thread ends when the returned guard is
/// dropped.
pub(crate) struct CancelAgent {
    pub(crate) agent: ureq::Agent,
    done: Arc<AtomicBool>,
}

impl CancelAgent {
    fn new(cancel: &Arc<AtomicBool>) -> Self {
        Self::with(agent(), cancel)
    }

    pub(crate) fn with(agent: ureq::Agent, cancel: &Arc<AtomicBool>) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let (a2, c2, d2) = (agent.clone(), cancel.clone(), done.clone());
        std::thread::spawn(move || {
            while !d2.load(Ordering::Relaxed) {
                if c2.load(Ordering::Relaxed) {
                    a2.shutdown();
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Self { agent, done }
    }
}

impl Drop for CancelAgent {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Relaxed);
    }
}

/// Runs `work` — a request through a [`CancelAgent`] made inside it — on a thread of its own, and
/// returns its result, or `None` as soon as `cancel` is set, without waiting for the request to
/// notice: on Windows a read blocked on a socket doesn't wake when another thread shuts it down.
/// The request left behind ends when its read does (the server answers or closes the connection,
/// or the read's timeout runs out). A panic in `work` is passed on.
pub(crate) fn unless_cancelled<T: Send + 'static>(cancel: &AtomicBool, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = channel();
    let worker = std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(r) => return Some(r),
            Err(RecvTimeoutError::Timeout) if cancel.load(Ordering::Relaxed) => return None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => match worker.join() {
                Err(panic) => std::panic::resume_unwind(panic),
                Ok(()) => unreachable!("the worker ended without its result"),
            },
        }
    }
}

/// The profile for one request, with the key as it is now (`ModelProfile::request_key`).
fn keyed(mut p: ModelProfile) -> ModelProfile {
    p.api_key = p.request_key();
    p
}

fn post(agent: &ureq::Agent, url: &str, api_key: &str, body: &Value) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let mut req = agent.post(url).header("Content-Type", "application/json");
    if !api_key.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", api_key.trim()));
    }
    req.send(body.to_string())
}

/// Makes the pictures small enough for Glimmer (`pictures`); other models get them as they are. If
/// there are some, [`in_words`] wants what this gives.
fn fit_pictures(p: &ModelProfile, messages: &mut [Value]) -> Option<(Preset, u64)> {
    let preset = p.picture_preset()?;
    crate::pictures::of(messages).next()?;
    crate::pictures::fit_messages(messages, preset.picture_blocks());
    Some((preset, crate::glimmer::log_end()))
}

/// Glimmer's bare 500 in words, if it was a picture the graphics card had no room for.
fn in_words(room: Option<(Preset, u64)>, e: String) -> String {
    match room {
        Some((p, from)) if e.starts_with("HTTP 500") && crate::glimmer::picture_didnt_fit(from) => p.no_room_for_picture(),
        _ => e,
    }
}

/// What a refused request's answer says: OpenAI's form, or Glimmer's (`{"detail": …}`).
fn said(v: &Value) -> Option<String> {
    v["error"]["message"].as_str().or_else(|| v["detail"].as_str()).map(String::from).or_else(|| v["detail"][0]["msg"].as_str().map(String::from)).map(plain)
}

/// Glimmer's words for a full card, in the user's.
fn plain(e: String) -> String {
    if e.contains("CUDA out of memory") { "the graphics card's memory is full. Low memory leaves the model more room".into() } else { e }
}

/// Text of an OpenAI-style `error` value: `{"message": …}`, a bare string, or the raw JSON.
fn error_text(e: &Value) -> String {
    plain(e["message"].as_str().map(String::from).or_else(|| e.as_str().map(String::from)).unwrap_or_else(|| e.to_string()))
}

pub fn stream_reply(profile: ModelProfile, messages: Vec<Value>, sampling: Sampling, repaint: Repaint) -> Stream {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    std::thread::spawn(move || {
        let profile = keyed(profile);
        if let Some(v) = profile.company() {
            let (tx2, c3, repaint2) = (tx.clone(), c2.clone(), repaint.clone());
            let r = unless_cancelled(&c2, move || company_stream(v, &profile, &messages, &sampling, &tx2, &c3, &repaint2));
            let r = match r {
                Some(r) if !c2.load(Ordering::Relaxed) => r,
                _ => Ok(()),
            };
            let _ = tx.send(Event::Done(r));
            repaint.request_repaint();
            return;
        }
        let mut obj = Map::new();
        obj.insert("model".into(), json!(profile.api_model_id()));
        obj.insert("messages".into(), json!(messages));
        obj.insert("stream".into(), json!(true));
        obj.insert("stream_options".into(), json!({"include_usage": true}));
        // Glimmer brings its own sampling: only what the user set differs from it
        let usual = Settings::default();
        let set = |now: f32, usual: f32| !profile.is_glimmer() || (now - usual).abs() > 0.001;
        if set(sampling.temperature, usual.temperature) {
            obj.insert("temperature".into(), json!(sampling.temperature));
        }
        if set(sampling.top_p, usual.top_p) && (profile.is_glimmer() || (sampling.top_p - 1.0).abs() > 0.001) {
            obj.insert("top_p".into(), json!(sampling.top_p));
        }
        if !profile.is_remote {
            if set(sampling.min_p, usual.min_p) && sampling.min_p > 0.0 {
                obj.insert("min_p".into(), json!(sampling.min_p));
            }
            if (sampling.repeat_penalty - 1.0).abs() > 0.001 {
                obj.insert("repeat_penalty".into(), json!(sampling.repeat_penalty));
            }
            obj.extend(thinking_fields(&profile, Effort::effective(sampling.thinking, sampling.effort)));
        }
        if sampling.max_tokens > 0 {
            obj.insert("max_tokens".into(), json!(sampling.max_tokens));
        }
        if let Some(seed) = sampling.seed {
            obj.insert("seed".into(), json!(seed));
        }
        let mut body = Value::Object(obj);
        let url = profile.completions_url();
        let (tx2, c3, repaint2) = (tx.clone(), c2.clone(), repaint.clone());
        let r = unless_cancelled(&c2, move || {
            let room = body["messages"].as_array_mut().and_then(|m| fit_pictures(&profile, m));
            run_stream(&url, &profile.api_key, body, &tx2, &c3, &repaint2).map_err(|e| in_words(room, e))
        });
        // a stop is a normal end, not an error, even one that broke the connection
        let r = match r {
            Some(r) if !c2.load(Ordering::Relaxed) => r,
            _ => Ok(()),
        };
        let _ = tx.send(Event::Done(r));
        repaint.request_repaint();
    });
    Stream { rx, cancel }
}

/// A reply from DeepSeek, OpenAI or Anthropic, in the company's own protocol (`vendor::api`).
fn company_stream(
    v: Vendor,
    p: &ModelProfile,
    messages: &[Value],
    sampling: &Sampling,
    tx: &Sender<Event>,
    cancel: &Arc<AtomicBool>,
    repaint: &Repaint,
) -> Result<(), String> {
    let mut call = company::reply(v, p, messages, sampling)?;
    let hide = |e: String| crate::keys::scrub(&e, &p.api_key);
    let agent = CancelAgent::with(agent_for_companies(), cancel);
    let mut again = true;
    let resp = loop {
        let mut req = agent.agent.post(&call.url).header("Content-Type", "application/json");
        for (k, x) in &call.headers {
            req = req.header(*k, x);
        }
        let mut resp = req.send(call.body.to_string()).map_err(|e| hide(company::unreachable(v, &error_msg(&e))))?;
        let code = resp.status().as_u16();
        if code == 200 {
            break resp;
        }
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        let body = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| json!({"error": {"message": text.chars().take(200).collect::<String>()}}));
        // OpenAI gives summaries of the thinking only to accounts it has verified: without one, then
        if again && code == 400 && body["error"].to_string().contains("summar") && call.body["reasoning"].get("summary").is_some() {
            again = false;
            call.body["reasoning"].as_object_mut().map(|r| r.remove("summary"));
            continue;
        }
        return Err(hide(company::explain(v, &p.model, code, &body)));
    };
    let reader = BufReader::new(resp.into_body().into_reader());
    if v == Vendor::DeepSeek {
        return read_stream(reader, tx, cancel, repaint).map_err(hide);
    }
    let mut at = company::Sofar::default();
    read_events(reader, cancel, |e| {
        let mut out = Vec::new();
        let done = company::read(v, e, &mut at, &mut out);
        for ev in out {
            let _ = tx.send(ev);
        }
        repaint.request_repaint();
        done
    })
    .map_err(hide)
}

/// Each event of a stream of server-sent events, until `each` says the reply is whole.
fn read_events(mut reader: impl BufRead, cancel: &AtomicBool, mut each: impl FnMut(&Value) -> Result<bool, String>) -> Result<(), String> {
    let mut line = String::new();
    while !cancel.load(Ordering::Relaxed) {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => return Err("connection lost before the reply was finished".into()),
            Ok(_) => {}
            Err(e) if is_timeout(&e) => return Err(timeout_msg()),
            Err(e) => return Err(format!("connection lost: {e}")),
        }
        if let Some(v) = line.trim().strip_prefix("data:").and_then(|d| serde_json::from_str::<Value>(d.trim()).ok())
            && each(&v)?
        {
            break;
        }
    }
    Ok(())
}

/// A short answer from a company's model: its text, its tokens and how it ended.
fn company_short(v: Vendor, p: &ModelProfile, messages: &Value, max: u64, agent: &ureq::Agent) -> Result<(String, Option<u64>, End), String> {
    company_whole(v, p, company::short(v, p, messages.as_array().map(Vec::as_slice).unwrap_or_default(), max)?, agent)
}

/// A company's whole answer to a call: its text, tokens and end.
fn company_whole(v: Vendor, p: &ModelProfile, call: company::Call, agent: &ureq::Agent) -> Result<(String, Option<u64>, End), String> {
    let a = company::ask(agent, v, p, &call).map_err(|(_, e)| e)?;
    Ok(company::whole(v, &a))
}

fn run_stream(
    url: &str,
    api_key: &str,
    body: Value,
    tx: &Sender<Event>,
    cancel: &Arc<AtomicBool>,
    repaint: &Repaint,
) -> Result<(), String> {
    let agent = CancelAgent::new(cancel);
    let resp = post(&agent.agent, url, api_key, &body).map_err(|e| match e {
        ureq::Error::Timeout(_) => error_msg(&e),
        e => format!("couldn't reach the model: {e}"),
    })?;
    let code = resp.status().as_u16();
    let mut reader = BufReader::new(resp.into_body().into_reader());
    if code != 200 {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut reader, &mut s);
        let msg = serde_json::from_str::<Value>(&s)
            .ok()
            .and_then(|v| said(&v))
            .unwrap_or(s);
        return Err(crate::keys::scrub(&format!("HTTP {code}: {}", msg.chars().take(300).collect::<String>()), api_key));
    }
    read_stream(reader, tx, cancel, repaint).map_err(|e| crate::keys::scrub(&e, api_key))
}

/// A chat completions stream.
fn read_stream(mut reader: impl BufRead, tx: &Sender<Event>, cancel: &AtomicBool, repaint: &Repaint) -> Result<(), String> {
    let mut line = String::new();
    // set once the model says why it stopped: the reply is over even if `[DONE]` never comes
    let mut finished: Option<End> = None;
    // how much of the reply is thinking (bytes), for a server that doesn't say
    let (mut thought, mut said) = (0u64, 0u64);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(()); // dropping the reader closes the connection, which stops generation
        }
        line.clear();
        match reader.read_line(&mut line) {
            // Basalt ends a stream only by closing the connection, which a dying server does too
            Ok(0) => return finished.map_or_else(|| Err("connection lost before the reply was finished".into()), End::reply),
            Ok(_) => {}
            Err(e) if is_timeout(&e) => return Err(timeout_msg()),
            Err(e) => return Err(format!("connection lost: {e}")),
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Some(data) = line.trim().strip_prefix("data:") else { continue };
        let data = data.trim();
        if data == "[DONE]" {
            return finished.unwrap_or(End::Whole).reply();
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            return Err(format!("the model reported an error: {}", error_text(e).chars().take(300).collect::<String>()));
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            // (some servers send the last text with the counts)
            let (t, s) = v["choices"].as_array().into_iter().flatten().fold((thought, said), |(t, s), ch| (t + thinking_of(ch).map_or(0, str::len) as u64, s + content_of(ch).map_or(0, str::len) as u64));
            let whole = u["completion_tokens"].as_u64().unwrap_or(0);
            let thinking = u["completion_tokens_details"]["reasoning_tokens"].as_u64().unwrap_or_else(|| (whole * t).checked_div(t + s).unwrap_or(0));
            let _ = tx.send(Event::Usage { prompt: u["prompt_tokens"].as_u64().unwrap_or(0), completion: whole.saturating_sub(thinking) });
        }
        if let Some(t) = v["timings"]["predicted_per_second"].as_f64() {
            let _ = tx.send(Event::Speed(t));
        }
        if let Some(choices) = v["choices"].as_array() {
            for ch in choices {
                if let Some(r) = thinking_of(ch) {
                    thought += r.len() as u64;
                    let _ = tx.send(Event::Reasoning(r.to_string()));
                }
                if let Some(c) = content_of(ch) {
                    said += c.len() as u64;
                    let _ = tx.send(Event::Content(c.to_string()));
                }
                finished = ch["finish_reason"].as_str().filter(|s| !s.is_empty()).map(End::of).or(finished);
            }
        }
        repaint.request_repaint();
    }
}

/// A streamed piece's thinking.
fn thinking_of(choice: &Value) -> Option<&str> {
    let d = &choice["delta"];
    d["reasoning_content"].as_str().or_else(|| d["reasoning"].as_str()).filter(|s| !s.is_empty())
}

/// A streamed piece's answer text.
fn content_of(choice: &Value) -> Option<&str> {
    choice["delta"]["content"].as_str().filter(|s| !s.is_empty())
}

/// Asks for a shorter summary in place of the one that was cut.
fn ask_shorter(messages: &mut [Value]) {
    if let Some(m) = messages.last_mut() {
        m["content"] = json!(format!("{COMPACT_PROMPT}{SHORTER}"));
    }
}

/// Non-streaming summary request; returns (summary, its tokens). When the server refuses the
/// request (the reply's system message may leave no room for the answer) or the model only thinks,
/// it asks once more without the memory note and with thinking off. A summary cut at its length
/// limit holds only a part of the conversation, so it's never given as one: it's asked for once
/// more too, shorter, and then it's an error.
/// Setting `cancel` aborts it at any point (including while waiting for the server) and the
/// result is then `Err(CANCELLED)`.
pub fn compact(
    profile: ModelProfile,
    ask: SummaryAsk,
    cancel: Arc<AtomicBool>,
    repaint: Repaint,
) -> Receiver<Result<(String, u64), String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let profile = keyed(profile);
        let SummaryAsk { mut messages, effort, plain_system } = ask;
        messages.push(json!({"role": "user", "content": COMPACT_PROMPT}));
        let url = profile.completions_url();
        let (c2, key) = (cancel.clone(), profile.api_key.clone());
        let r = unless_cancelled(&cancel, move || -> Result<(String, u64), String> {
            let cut = || "the summary was too long and was cut off, so the chat stays as it was".to_string();
            let filtered = || "the model stopped before the summary was whole, so the chat stays as it was".to_string();
            if let Some(v) = profile.company() {
                let agent = CancelAgent::with(agent_for_companies(), &c2);
                let mut room = SUMMARY_TOKENS as u64;
                let (text, toks) = loop {
                    match company_whole(v, &profile, company::summary(v, &profile, &messages, effort, room)?, &agent.agent)? {
                        (text, toks, End::Whole) => break (text, toks),
                        (_, _, End::Cut) if room == SUMMARY_TOKENS as u64 && !c2.load(Ordering::Relaxed) => {
                            room *= 4;
                            ask_shorter(&mut messages);
                        }
                        (_, _, End::Cut) => return Err(cut()),
                        _ => return Err(filtered()),
                    }
                };
                let text = text.trim().to_string();
                let n = text.len() as u64 / 3;
                // (tokens of thinking aren't part of the summary)
                return if text.is_empty() { Err("the model returned an empty summary".into()) } else { Ok((text, toks.map_or(n, |t| t.min(n.max(1))))) };
            }
            let room = fit_pictures(&profile, &mut messages);
            let agent = CancelAgent::new(&c2);
            // (whether another try may help, why)
            let was_cut = std::cell::Cell::new(false);
            let ask = |body: &Value| -> Result<(String, u64), (bool, String)> {
                let mut resp = post(&agent.agent, &url, &profile.api_key, body).map_err(|e| (false, error_msg(&e)))?;
                let code = resp.status().as_u16();
                let s = resp.body_mut().read_to_string().map_err(|e| (false, error_msg(&e)))?;
                let v: Value = serde_json::from_str(&s)
                    .map_err(|_| (code == 400, format!("HTTP {code}: {}", s.chars().take(300).collect::<String>())))?;
                if code != 200 {
                    return Err((code == 400, format!("HTTP {code}: {}", said(&v).unwrap_or("error".into()))));
                }
                if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
                    return Err((false, format!("the model reported an error: {}", error_text(e).chars().take(300).collect::<String>())));
                }
                match (End::of(v["choices"][0]["finish_reason"].as_str().unwrap_or_default()), summary_of(&v)) {
                    (End::Whole, Some(s)) => Ok(s),
                    (End::Cut, Some(_)) => {
                        was_cut.set(true);
                        Err((true, cut()))
                    }
                    (End::Whole | End::Cut, None) => Err((true, "the model returned an empty summary".into())),
                    _ => Err((false, filtered())),
                }
            };
            let body = summary_body(&profile, &messages, effort, SUMMARY_TOKENS);
            ask(&body).or_else(|(again, why)| {
                set_system(&mut messages, plain_system.as_deref());
                let mut room = SUMMARY_TOKENS;
                if was_cut.get() {
                    ask_shorter(&mut messages);
                    // (more room could be more than a small local context has left)
                    room *= if profile.is_remote { 2 } else { 1 };
                }
                let plain = summary_body(&profile, &messages, Effort::Off, room);
                if again && plain != body && !c2.load(Ordering::Relaxed) { ask(&plain).map_err(|(_, why)| why) } else { Err(why) }
            })
            .map_err(|e| in_words(room, e))
        });
        let r = match r {
            // (a server's words can repeat the key it was sent)
            Some(r) if !cancel.load(Ordering::Relaxed) => r.map_err(|e| crate::keys::scrub(&e, &key)),
            _ => Err(CANCELLED.to_string()),
        };
        let _ = tx.send(r);
        repaint.request_repaint();
    });
    rx
}

/// Asks the model to write `text` as one short fact for the memory note (a plain completion, run
/// only when the user asks for it). Setting `cancel` aborts it; the result is then `Err(CANCELLED)`.
/// `from_user`: the text is the user's own message (else it's a reply of the model's).
pub fn one_line_fact(
    profile: ModelProfile,
    text: String,
    from_user: bool,
    cancel: Arc<AtomicBool>,
    repaint: Repaint,
) -> Receiver<Result<String, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let profile = keyed(profile);
        let text: String = text.chars().take(6000).collect();
        let ask = if from_user {
            format!("My message:\n\n{text}\n\nWrite the one fact about me in it that's worth remembering.")
        } else {
            format!("Your earlier reply to me:\n\n{text}\n\nWrite the one thing in it that's most worth remembering in later chats with me.")
        };
        let mut obj = Map::new();
        obj.insert("model".into(), json!(profile.api_model_id()));
        obj.insert(
            "messages".into(),
            json!([
                {"role": "system", "content": FACT_PROMPT},
                {"role": "user", "content": ask}
            ]),
        );
        obj.insert("stream".into(), json!(false));
        obj.insert("temperature".into(), json!(0.2));
        obj.insert("max_tokens".into(), json!(120));
        if !profile.is_remote {
            obj.extend(short_answer(&profile));
        }
        let body = Value::Object(obj);
        let url = profile.completions_url();
        let (c2, key) = (cancel.clone(), profile.api_key.clone());
        let r = unless_cancelled(&cancel, move || -> Result<String, String> {
            if let Some(v) = profile.company() {
                let agent = CancelAgent::with(agent_for_companies(), &c2);
                let (raw, ..) = company_short(v, &profile, &body["messages"], 200, &agent.agent)?;
                return clean_fact(&raw).ok_or_else(|| "the model returned nothing".to_string());
            }
            let agent = CancelAgent::new(&c2);
            let mut resp = post(&agent.agent, &url, &profile.api_key, &body).map_err(|e| error_msg(&e))?;
            let code = resp.status().as_u16();
            let s = resp.body_mut().read_to_string().map_err(|e| error_msg(&e))?;
            let v: Value = serde_json::from_str(&s).map_err(|_| format!("HTTP {code}: {}", s.chars().take(200).collect::<String>()))?;
            if code != 200 {
                return Err(format!("HTTP {code}: {}", said(&v).unwrap_or("error".into())));
            }
            let raw = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
            clean_fact(raw).ok_or_else(|| "the model returned nothing".to_string())
        });
        let r = match r {
            // (a server's words can repeat the key it was sent)
            Some(r) if !cancel.load(Ordering::Relaxed) => r.map_err(|e| crate::keys::scrub(&e, &key)),
            _ => Err(CANCELLED.to_string()),
        };
        let _ = tx.send(r);
        repaint.request_repaint();
    });
    rx
}

/// The fact in a model's answer: its first real line, without a list marker, a "Fact:" label or quotes.
fn clean_fact(raw: &str) -> Option<String> {
    // a reasoning block some templates leave in the content
    let raw = match raw.rfind("</think>") {
        Some(p) => &raw[p + "</think>".len()..],
        None => raw,
    };
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty())?;
    let line = line.trim_start_matches(['-', '*', '•']).trim();
    let line = ["Fact:", "fact:", "FACT:"].iter().find_map(|p| line.strip_prefix(p)).unwrap_or(line).trim();
    let line = line.trim_matches(|c| matches!(c, '"' | '\'' | '`' | '“' | '”')).trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// Generate a short title from the first exchange.
pub fn generate_title(
    profile: ModelProfile,
    chat_id: String,
    user_text: String,
    assistant_text: String,
    repaint: Repaint,
) -> Receiver<(String, Result<String, String>)> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let profile = keyed(profile);
        let snippet = format!(
            "User: {}\n\nAssistant: {}",
            user_text.chars().take(400).collect::<String>(),
            assistant_text.chars().take(400).collect::<String>(),
        );
        let mut obj = Map::new();
        obj.insert("model".into(), json!(profile.api_model_id()));
        obj.insert(
            "messages".into(),
            json!([
                {"role": "system", "content": TITLE_PROMPT},
                {"role": "user", "content": snippet}
            ]),
        );
        obj.insert("stream".into(), json!(false));
        obj.insert("temperature".into(), json!(0.3));
        obj.insert("max_tokens".into(), json!(40));
        if !profile.is_remote {
            obj.extend(short_answer(&profile));
        }
        let body = Value::Object(obj);
        let url = profile.completions_url();
        let r = (|| {
            let raw = if let Some(v) = profile.company() {
                company_short(v, &profile, &body["messages"], 60, &agent_for_companies())?.0
            } else {
                let mut resp = post(&agent(), &url, &profile.api_key, &body).map_err(|e| error_msg(&e))?;
                let code = resp.status().as_u16();
                let s = resp.body_mut().read_to_string().map_err(|e| error_msg(&e))?;
                let v: Value = serde_json::from_str(&s)
                    .map_err(|_| format!("HTTP {code}: {}", s.chars().take(200).collect::<String>()))?;
                if code != 200 {
                    return Err(format!("HTTP {code}: {}", said(&v).unwrap_or("error".into())));
                }
                v["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string()
            };
            let title = raw
                .trim()
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches(|c| c == '"' || c == '\'' || c == '`')
                .trim_end_matches('.')
                .trim()
                .to_string();
            if title.is_empty() {
                return Err("empty title".into());
            }
            Ok(title)
        })();
        let _ = tx.send((chat_id, r.map_err(|e| crate::keys::scrub(&e, &profile.api_key))));
        repaint.request_repaint();
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Instant;

    fn local_profile(port: u16) -> ModelProfile {
        ModelProfile { is_remote: true, base_url: format!("http://127.0.0.1:{port}/v1"), ..Default::default() }
    }

    /// Reads one whole request: the headers and the `Content-Length` body. Closing a socket with
    /// request bytes still unread resets the connection instead of ending it, and the client can
    /// then lose part of the answer.
    fn read_request(s: &TcpStream) {
        let mut r = BufReader::new(s);
        let (mut line, mut len) = (String::new(), 0);
        while r.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap();
            }
            line.clear();
        }
        r.read_exact(&mut vec![0; len]).unwrap();
    }

    /// Also where shutting the socket down doesn't wake the blocked read (Windows, Wine).
    #[test]
    fn cancel_interrupts_a_stalled_request() {
        // accepts, reads the request, never answers
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut held = vec![];
            for s in l.incoming().flatten() {
                let mut s2 = s.try_clone().unwrap();
                let _ = s2.read(&mut [0u8; 4096]);
                held.push(s);
            }
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let rx = compact(local_profile(port), SummaryAsk::default(), cancel.clone(), Repaint::default());
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        cancel.store(true, Ordering::Relaxed);
        let r = rx.recv_timeout(Duration::from_secs(3)).expect("compact didn't return after cancel");
        assert_eq!(r, Err(CANCELLED.to_string()));
        assert!(t.elapsed() < Duration::from_secs(2));

        let cancel = Arc::new(AtomicBool::new(false));
        let rx = one_line_fact(local_profile(port), "I like tea".into(), true, cancel.clone(), Repaint::default());
        std::thread::sleep(Duration::from_millis(300));
        cancel.store(true, Ordering::Relaxed);
        let r = rx.recv_timeout(Duration::from_secs(3)).expect("one_line_fact didn't return after cancel");
        assert_eq!(r, Err(CANCELLED.to_string()));

        let s = stream_reply(local_profile(port), vec![], Sampling::from_settings(&Settings::default()), Repaint::default());
        std::thread::sleep(Duration::from_millis(300));
        s.cancel.store(true, Ordering::Relaxed);
        let done = loop {
            match s.rx.recv_timeout(Duration::from_secs(3)).expect("stream didn't end after cancel") {
                Event::Done(r) => break r,
                _ => {}
            }
        };
        assert_eq!(done, Ok(()));
    }

    /// The JSON body of one reply request to a local model server, as it reaches the server.
    fn local_request_body(sampling: Sampling) -> Value {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            if let Some(Ok(mut s)) = l.incoming().next() {
                let mut r = BufReader::new(&s);
                let (mut line, mut len) = (String::new(), 0);
                while r.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let _ = tx.send(serde_json::from_slice::<Value>(&body).unwrap());
                let _ = write!(s, "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: [DONE]\n\n");
            }
        });
        let profile = ModelProfile { is_remote: false, port, ..Default::default() };
        let s = stream_reply(profile, vec![json!({"role": "user", "content": "hi"})], sampling, Repaint::default());
        let body = rx.recv_timeout(Duration::from_secs(5)).expect("no request reached the server");
        while !matches!(s.rx.recv_timeout(Duration::from_secs(5)), Ok(Event::Done(_)) | Err(_)) {}
        body
    }

    #[test]
    fn each_think_level_reaches_the_server() {
        // (Think on, level) -> (reasoning_effort, enable_thinking)
        let cases = [
            ((false, Effort::Max), ("none", false)),
            ((true, Effort::Off), ("none", false)),
            ((true, Effort::Low), ("low", true)),
            ((true, Effort::High), ("high", true)),
            ((true, Effort::Max), ("max", true)),
        ];
        for ((on, level), (effort, think)) in cases {
            let sampling = Sampling { thinking: on, effort: level, ..Sampling::from_settings(&Settings::default()) };
            let body = local_request_body(sampling);
            assert_eq!(body["reasoning_effort"], effort, "{on} {level:?}");
            assert_eq!(body["chat_template_kwargs"], json!({"enable_thinking": think}), "{on} {level:?}");
            // the model's own levels: no thinking budget
            assert!(body.get("reasoning_budget_tokens").is_none() && body.get("reasoning_budget").is_none());
        }
    }

    /// A stand-in model server: keeps each request's body and answers the n-th request that isn't
    /// streamed with the n-th of `answers` (HTTP status, body); a streamed one gets one word.
    fn stub(answers: Vec<(u16, Value)>) -> (u16, Receiver<Value>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut answers = answers.into_iter();
            for mut s in l.incoming().flatten() {
                let mut r = BufReader::new(&s);
                let (mut line, mut len) = (String::new(), 0);
                while r.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let v: Value = serde_json::from_slice(&body).unwrap();
                let (code, b) = if v["stream"] == json!(true) {
                    (200, "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".to_string())
                } else {
                    answers.next().map(|(c, b)| (c, b.to_string())).unwrap_or((500, "{}".into()))
                };
                let _ = tx.send(v);
                let _ = write!(s, "HTTP/1.0 {code} X\r\nContent-Length: {}\r\n\r\n{b}", b.len());
            }
        });
        (port, rx)
    }

    fn answer(content: &str) -> (u16, Value) {
        (200, json!({"choices": [{"message": {"content": content}}], "usage": {"completion_tokens": 7}}))
    }

    /// A request's prompt as Basalt's Qwen4 template writes it (`serve/models/qwen4_encoding.py`):
    /// the thinking level first, then each message, then the opening of the answer.
    fn render(body: &Value) -> String {
        let level = match body["reasoning_effort"].as_str() {
            _ if body["chat_template_kwargs"]["enable_thinking"] == false => "off",
            Some("max") => "xhigh",
            Some("none") => "off",
            l => l.unwrap_or("high"),
        };
        let mut p = format!("<|im_start|>system\nReasoning effort is set to {level}.<|im_end|>\n");
        for m in body["messages"].as_array().unwrap() {
            let role = m["role"].as_str().unwrap();
            let text = match &m["content"] {
                Value::String(s) => s.clone(),
                parts => parts.as_array().unwrap().iter().map(|p| p["text"].as_str().map(String::from).unwrap_or_else(|| format!("<image {}>", p["image_url"]["url"]))).collect(),
            };
            let text = if role == "assistant" { format!("<think></think>{}", text.trim()) } else { text };
            p.push_str(&format!("<|im_start|>{role}\n{text}<|im_end|>\n"));
        }
        p.push_str("<|im_start|>assistant\n<think>");
        if level == "off" {
            p.push_str("</think>");
        }
        p
    }

    /// The server's prompt cache reads on from the first token two prompts differ in: the summary's
    /// has to hold the whole prompt of the reply before it, whatever the chat and the settings.
    #[test]
    fn a_summary_starts_with_the_last_replys_whole_prompt() {
        let msg = |role: &str, text: &str| Message { role: role.into(), content: text.into(), reasoning: if role == "assistant" { "SECRET THOUGHT".into() } else { String::new() }, ..Default::default() };
        let pic = crate::store::Attachment { name: "p.jpg".into(), kind: "image".into(), data: "QUJD".into(), ..Default::default() };
        let file = crate::store::Attachment { name: "a.txt".into(), kind: "text".into(), text: "file text".into(), ..Default::default() };
        let note = crate::memory::prompt_block("- Prefers Rust.\n- Lives in Kerala.\n").unwrap();
        let (none, later): (fn(&mut Settings, &mut Chat), &str) = (|_, _| {}, "- Prefers Zig.");
        // name, the chat and settings of the reply, by hand or before a long message, the note then
        // and now, what changed between the reply and the summary
        type Tweak = fn(&mut Settings, &mut Chat);
        let cases: Vec<(&str, Tweak, bool, Option<&str>, Option<&str>, Tweak)> = vec![
            ("first, by hand", none, true, Some(&note), Some(&note), none),
            ("first, before a long message", none, false, Some(&note), Some(&note), none),
            ("a later one", |_, c| c.compact = Some(Compact { upto: 2, summary: "- They talked of apples.".into() }), false, Some(&note), Some(&note), none),
            ("the chat's own instructions", |_, c| c.system = "Talk like a pirate.".into(), true, Some(&note), Some(&note), none),
            ("nothing in the system message", |s, _| s.system.clear(), true, None, None, none),
            ("thinking off", |s, _| s.thinking = false, true, Some(&note), Some(&note), none),
            ("low", |s, _| s.think_effort = Effort::Low, false, None, None, none),
            ("max", |s, _| s.think_effort = Effort::Max, true, None, None, none),
            ("the level changed", none, true, Some(&note), Some(&note), |s, _| s.think_effort = Effort::Low),
            ("thinking turned off since", none, false, Some(&note), Some(&note), |s, _| s.thinking = false),
            ("a fact saved since", none, true, Some(&note), Some(later), none),
            ("memory turned off since", none, true, Some(&note), None, none),
            ("a first fact since", |s, _| s.system.clear(), true, None, Some(later), none),
            ("instructions changed since", none, true, Some(&note), Some(&note), |s, c| (s.system, c.system) = ("Other.".into(), "New.".into())),
            ("remote", |s, _| s.profiles[0].is_remote = true, true, Some(&note), Some(&note), none),
        ];
        for (name, setup, by_hand, then, now, change) in cases {
            let (port, rx) = stub(vec![answer("- The summary.")]);
            let mut s = Settings { system: "You are helpful.".into(), thinking: true, think_effort: Effort::High, ..Default::default() };
            s.profiles = vec![ModelProfile { port, base_url: format!("http://127.0.0.1:{port}/v1"), model: "scripted".into(), ..Default::default() }];
            s.active_profile = 0;
            let mut chat = Chat::default();
            chat.messages = vec![msg("user", "about apples"), msg("assistant", "first answer"), msg("user", "look at these"), msg("assistant", " second answer\n"), msg("user", "third")];
            chat.messages[2].attachments = vec![file.clone(), pic.clone()];
            setup(&mut s, &mut chat);
            // as `request_reply_for` asks
            let from = chat.compact.as_ref().map(|c| c.upto).unwrap_or(0);
            let msgs = api_messages(&s, &chat, &chat.messages[from..], then);
            let sampling = Sampling::from_settings(&s);
            let asked = Asked::new(s.profile(), &chat, &msgs, &sampling);
            let st = stream_reply(s.profile().clone(), msgs, sampling, Repaint::default());
            let reply = rx.recv_timeout(Duration::from_secs(5)).expect("the reply's request");
            while !matches!(st.rx.recv_timeout(Duration::from_secs(5)), Ok(Event::Done(_)) | Err(_)) {}
            chat.messages.push(msg("assistant", "third answer"));
            // as `start_compact` asks
            change(&mut s, &mut chat);
            if !by_hand {
                chat.messages.push(msg("user", "THE LONG MESSAGE"));
            }
            let upto = chat.messages.len() - if by_hand { 0 } else { 1 };
            let ask = summary_ask(&s, &chat, &chat.messages[from..upto], now, Some(&asked));
            let got = compact(s.profile().clone(), ask, Default::default(), Repaint::default()).recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(got, Ok(("- The summary.".to_string(), 7)), "{name}");
            let sum = rx.recv_timeout(Duration::from_secs(5)).expect("the summary's request");
            if let Some(dir) = std::env::var_os("LP_PROMPT_BODIES") {
                let dir = std::path::PathBuf::from(dir).join(name);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("reply.json"), reply.to_string()).unwrap();
                std::fs::write(dir.join("compact.json"), sum.to_string()).unwrap();
            }
            let (r, c) = (render(&reply), render(&sum));
            let shared = r.bytes().zip(c.bytes()).take_while(|(a, b)| a == b).count();
            assert_eq!(shared, r.len(), "{name}: the prompts part at {:?}", &c[c.floor_char_boundary(shared)..].chars().take(80).collect::<String>());
            // only the reply's answer and the question for the summary are new
            let new = &c[shared..];
            assert!(new.contains("third answer") && new.contains(COMPACT_PROMPT) && new.matches("<|im_start|>").count() == 2, "{name}: {new}");
            assert!(!c.contains("SECRET THOUGHT") && !c.contains("THE LONG MESSAGE"), "{name}");
            // the thinking is short, on top of the summary's own room; a remote server gets no field of ours
            let thinks = r.ends_with("<think>") && !s.profile().is_remote;
            assert_eq!(sum.get("reasoning_budget_tokens").is_some(), thinks, "{name}");
            assert_eq!(sum["max_tokens"], if thinks { 4096 + 256 + 64 } else { 4096 }, "{name}");
            assert_eq!(sum.get("reasoning_effort").is_none(), s.profile().is_remote, "{name}");
        }
    }

    /// What the last reply was asked with counts only for the same prompt: not after a compaction
    /// or with another model, and a remote endpoint never gets a note that was turned off since.
    #[test]
    fn a_summary_uses_the_settings_of_now_when_the_old_prompt_is_gone() {
        let mut s = Settings { system: "Now.".into(), ..Default::default() };
        let mut chat = Chat { messages: vec![Message::user("hi".into(), vec![])], ..Default::default() };
        let asked = |s: &Settings, chat: &Chat| Asked { profile: s.profile().clone(), compact: chat.compact.clone(), system: Some("Then.".into()), effort: Effort::Max };
        let system = |s: &Settings, chat: &Chat, a: &Asked| {
            let ask = summary_ask(s, chat, &chat.messages, None, Some(a));
            (system_of(&ask.messages).unwrap(), ask.effort)
        };
        let a = asked(&s, &chat);
        assert_eq!(system(&s, &chat, &a), ("Then.".into(), Effort::Max));
        chat.compact = Some(Compact { upto: 0, summary: "apples".into() });
        let (sys, effort) = system(&s, &chat, &a);
        assert!(sys.starts_with("Now.") && sys.ends_with("apples") && effort == Effort::Off, "{sys}");
        let a = asked(&s, &chat);
        s.profiles[s.active_profile].port += 1;
        assert!(system(&s, &chat, &a).0.starts_with("Now."), "another model server");
        s.profiles[s.active_profile].is_remote = true;
        let a = asked(&s, &chat);
        assert!(system(&s, &chat, &a).0.starts_with("Now."), "remote");
        // a company: the words of now, the level its cache goes by
        s.profiles[s.active_profile].vendor = crate::vendor::Vendor::Anthropic;
        let a = asked(&s, &chat);
        let (sys, effort) = system(&s, &chat, &a);
        assert!(sys.starts_with("Now.") && effort == Effort::Max, "{sys} {effort:?}");
    }

    /// Runs a summary against `answers`: how it ended, and the requests it took.
    fn summarize(answers: Vec<(u16, Value)>, extra: Option<&str>) -> (Result<(String, u64), String>, Vec<Value>) {
        let (port, rx) = stub(answers);
        let mut s = Settings { system: "Be brief.".into(), thinking: true, ..Default::default() };
        s.profiles = vec![ModelProfile { port, ..Default::default() }];
        s.active_profile = 0;
        let chat = Chat { messages: vec![Message::user("hi".into(), vec![])], ..Default::default() };
        let ask = summary_ask(&s, &chat, &chat.messages, extra, None);
        let r = compact(s.profile().clone(), ask, Default::default(), Repaint::default()).recv_timeout(Duration::from_secs(5)).unwrap();
        (r, rx.try_iter().collect())
    }

    #[test]
    fn a_summary_never_holds_the_thinking() {
        let with = |msg: Value, usage: Value| vec![(200, json!({"choices": [{"message": msg}], "usage": usage}))];
        // the thinking's tokens aren't the summary's
        let (r, _) = summarize(with(json!({"content": "- S.", "reasoning_content": "hmm"}), json!({"completion_tokens": 300, "completion_tokens_details": {"reasoning_tokens": 256}})), None);
        assert_eq!(r, Ok(("- S.".into(), 44)));
        // a server that doesn't count it: a guess by the summary's length
        let (r, _) = summarize(with(json!({"content": "- Six more", "reasoning_content": "hmm"}), json!({"completion_tokens": 300})), None);
        assert_eq!(r, Ok(("- Six more".into(), 3)));
        let (r, _) = summarize(with(json!({"content": "<think>hmm</think>\n\n- S. `</think>` closes it"}), json!({})), None);
        assert_eq!(r.unwrap().0, "- S. `</think>` closes it");
    }

    #[test]
    fn a_refused_or_empty_summary_is_asked_for_once_more_without_extras() {
        let full = (400, json!({"error": {"message": "request exceeds the context window"}}));
        for first in [full.clone(), answer(""), answer("<think>never done")] {
            let (r, asked) = summarize(vec![first, answer("- S.")], Some("Memory: facts"));
            assert_eq!(r, Ok(("- S.".into(), 7)));
            assert_eq!(asked.len(), 2);
            assert_eq!(asked[0]["messages"][0]["content"], "Be brief.\n\nMemory: facts");
            assert_eq!(asked[1]["messages"][0]["content"], "Be brief.");
            assert_eq!((&asked[1]["chat_template_kwargs"], &asked[1]["max_tokens"]), (&json!({"enable_thinking": false}), &json!(4096)));
            assert_eq!(asked[0]["messages"].as_array().unwrap()[1..], asked[1]["messages"].as_array().unwrap()[1..]);
        }
        // once: the second refusal is the answer; and any other failure isn't tried again
        let (r, asked) = summarize(vec![full.clone(), full], None);
        assert_eq!((r, asked.len()), (Err("HTTP 400: request exceeds the context window".into()), 2));
        let (r, asked) = summarize(vec![(500, json!({"error": {"message": "broke"}}))], None);
        assert_eq!((r, asked.len()), (Err("HTTP 500: broke".into()), 1));
    }

    /// A summary the length limit cut would replace the older messages with a part of them: it's asked
    /// for once more, shorter and with thinking off, and a second cut one isn't used at all.
    #[test]
    fn a_summary_cut_at_its_limit_is_never_used() {
        let ended = |why: &str, text: &str| (200, json!({"choices": [{"message": {"content": text}, "finish_reason": why}], "usage": {"completion_tokens": 7}}));
        let (r, asked) = summarize(vec![ended("length", "- The first ha"), ended("stop", "- S.")], Some("Memory: facts"));
        assert_eq!((r, asked.len()), (Ok(("- S.".into(), 7)), 2));
        assert_eq!(asked[1]["chat_template_kwargs"], json!({"enable_thinking": false}));
        // (a request that fitted a small context the first time fits it again)
        assert!(asked[1]["max_tokens"].as_u64() <= asked[0]["max_tokens"].as_u64());
        let last = |b: &Value| b["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
        assert!(last(&asked[0]) == COMPACT_PROMPT && last(&asked[1]).starts_with(COMPACT_PROMPT) && last(&asked[1]).len() > COMPACT_PROMPT.len());
        // thinking off and no note already: another try is still worth it
        let (r, asked) = summarize(vec![ended("length", "- The first ha"), ended("length", "- The first ha")], None);
        assert!(r.as_ref().is_err_and(|e| e.contains("cut off")) && asked.len() == 2, "{r:?}");
        // stopped by a filter: not whole either, and the same again wouldn't help
        let (r, asked) = summarize(vec![ended("content_filter", "- The first ha"), ended("stop", "- S.")], None);
        assert!(r.is_err() && asked.len() == 1, "{r:?}");
    }

    /// A server's words can repeat the key it was sent.
    #[test]
    fn no_error_repeats_the_key() {
        let said = json!({"error": {"message": "bad key sk-secret-123 for this model"}});
        let p = |port| ModelProfile { api_key: "sk-secret-123".into(), ..local_profile(port) };
        let wait = Duration::from_secs(5);
        for (code, body) in [(401, said.clone()), (200, said), (502, json!("no JSON object: sk-secret-123"))] {
            let (port, _rx) = stub(vec![(code, body); 3]);
            let hidden = |e: String| assert!(!e.contains("sk-secret"), "HTTP {code}: {e}");
            hidden(compact(p(port), vec![json!({"role": "user", "content": "hi"})].into(), Default::default(), Repaint::default()).recv_timeout(wait).unwrap().unwrap_err());
            hidden(one_line_fact(p(port), "tea".into(), true, Default::default(), Repaint::default()).recv_timeout(wait).unwrap().unwrap_err());
            hidden(generate_title(p(port), "c".into(), "a".into(), "b".into(), Repaint::default()).recv_timeout(wait).unwrap().1.unwrap_err());
        }
    }

    /// The note is in the summary's request, so the prompt has to keep it out of the summary (and
    /// keep an earlier summary, which is in the same message).
    #[test]
    fn the_summary_prompt_keeps_the_memory_note_out() {
        assert!(COMPACT_PROMPT.contains("Leave out the rest of the system message"));
        assert!(COMPACT_PROMPT.contains("memory of facts about me"));
        assert!(COMPACT_PROMPT.contains("carry over what still matters"));
    }

    #[test]
    fn think_follows_the_settings() {
        let mut s = Settings::default();
        assert_eq!((s.thinking, s.think_effort), (false, Effort::High));
        s.thinking = true;
        s.think_effort = Effort::Low;
        let sampling = Sampling::from_settings(&s);
        assert_eq!(Effort::effective(sampling.thinking, sampling.effort), Effort::Low);
        assert_eq!(thinking_fields(&ModelProfile::default(), Effort::Low)["reasoning_effort"], "low");
        // Glimmer's words for them; its Off is the lowest, cut short
        let g = |e| Value::Object(thinking_fields(&crate::glimmer::profile(), e));
        assert_eq!((g(Effort::Low), g(Effort::High), g(Effort::Max)), (json!({"reasoning_effort": "low"}), json!({"reasoning_effort": "high"}), json!({"reasoning_effort": "xhigh"})));
        assert_eq!(g(Effort::Off), json!({"reasoning_effort": "low", "reasoning_budget_tokens": 0}));
    }

    #[test]
    fn memory_goes_into_the_system_prompt() {
        let mut s = Settings::default();
        s.system = "Be brief.".into();
        let chat = Chat { system: "Talk like a pirate.".into(), messages: vec![Message::user("hi".into(), vec![])], ..Default::default() };
        let m = api_messages(&s, &chat, &chat.messages, Some("Memory: facts\n- Prefers Rust"));
        assert_eq!(m[0]["role"], "system");
        assert_eq!(m[0]["content"], "Be brief.\n\nTalk like a pirate.\n\nMemory: facts\n- Prefers Rust");
        assert_eq!(m[1]["content"], "hi");
        let m = api_messages(&s, &chat, &chat.messages, None);
        assert_eq!(m[0]["content"], "Be brief.\n\nTalk like a pirate.");
    }

    #[test]
    fn no_system_message_without_a_prompt() {
        let chat = Chat { messages: vec![Message::user("hi".into(), vec![])], ..Default::default() };
        let m = api_messages(&Settings::default(), &chat, &chat.messages, None);
        assert_eq!(m[0]["content"], "hi", "no system message at all");
    }

    #[test]
    fn facts_are_cleaned_to_one_line() {
        assert_eq!(clean_fact("Prefers Rust for GUI apps."), Some("Prefers Rust for GUI apps.".into()));
        assert_eq!(clean_fact("\n- \"Lives in Lisbon.\"\nMore text"), Some("Lives in Lisbon.".into()));
        assert_eq!(clean_fact("<think>hmm</think>\n\nFact: Uses KDE Plasma."), Some("Uses KDE Plasma.".into()));
        assert_eq!(clean_fact("  \n "), None);
    }

    #[test]
    fn timeouts_read_as_plain_messages() {
        use ureq::Timeout as T;
        assert_eq!(error_msg(&ureq::Error::Timeout(T::PerRead)), "the model didn't answer within 15 minutes");
        assert_eq!(error_msg(&ureq::Error::Timeout(T::RecvResponse)), "the model didn't answer within 15 minutes");
        assert!(error_msg(&ureq::Error::Timeout(T::Connect)).starts_with("couldn't reach the model"));
        let io = std::io::Error::other(ureq::Error::Timeout(T::PerRead));
        assert!(is_timeout(&io));
        assert!(!is_timeout(&std::io::Error::other("reset")));
    }

    #[test]
    fn in_stream_error_is_reported() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Some(Ok(mut s)) = l.incoming().next() {
                read_request(&s);
                let body = "data: {\"error\":{\"message\":\"context overflow\"}}\n\n";
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            }
        });
        let s = stream_reply(local_profile(port), vec![], Sampling::from_settings(&Settings::default()), Repaint::default());
        let done = loop {
            if let Event::Done(r) = s.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                break r;
            }
        };
        assert!(done.as_ref().is_err_and(|e| e.contains("context overflow")), "{done:?}");
    }

    /// A reply's thinking isn't sent again, so it isn't counted: as the server counts it, or by its
    /// share of the text when it doesn't.
    #[test]
    fn a_replys_thinking_isnt_counted() {
        let piece = |f: &str, t: &str| format!("data: {{\"choices\":[{{\"delta\":{{\"{f}\":\"{t}\"}}}}]}}\n\n");
        for (details, want) in [(",\"completion_tokens_details\":{\"reasoning_tokens\":70}", 30), ("", 25), (",\"completion_tokens_details\":{\"reasoning_tokens\":0}", 100)] {
            let sse = format!(
                "{}{}data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}],\"usage\":{{\"prompt_tokens\":10,\"completion_tokens\":100{details}}}}}\n\n",
                piece("reasoning_content", "thinking...."),
                piece("content", "yes!")
            );
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                if let Some(Ok(mut s)) = l.incoming().next() {
                    read_request(&s);
                    let _ = write!(s, "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{sse}");
                }
            });
            let s = stream_reply(local_profile(port), vec![], Sampling::from_settings(&Settings::default()), Repaint::default());
            let mut got = None;
            while let Ok(e) = s.rx.recv_timeout(Duration::from_secs(5)) {
                match e {
                    Event::Usage { prompt, completion } => got = Some((prompt, completion)),
                    Event::Done(r) => {
                        assert_eq!(r, Ok(()));
                        break;
                    }
                    _ => {}
                }
            }
            assert_eq!(got, Some((10, want)), "{details}");
        }
    }

    const HALF: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"Half\"},\"finish_reason\":null}]}\n\n";

    /// Streams one reply from a server that answers the way Basalt does (HTTP/1.0, no length,
    /// the close ends the stream). Returns the text that arrived and how the reply ended.
    fn reply_to(sse: &str) -> (String, Result<(), String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let sse = sse.to_string();
        std::thread::spawn(move || {
            if let Some(Ok(mut s)) = l.incoming().next() {
                read_request(&s);
                let _ = write!(s, "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{sse}");
            }
        });
        let s = stream_reply(local_profile(port), vec![], Sampling::from_settings(&Settings::default()), Repaint::default());
        let mut text = String::new();
        loop {
            match s.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Content(c) => text.push_str(&c),
                Event::Done(r) => return (text, r),
                _ => {}
            }
        }
    }

    #[test]
    fn a_reply_cut_off_mid_stream_is_an_error() {
        let lost = Err("connection lost before the reply was finished".to_string());
        // the server dies between two events, or half way through one
        assert_eq!(reply_to(HALF), ("Half".to_string(), lost.clone()));
        assert_eq!(reply_to(&format!("{HALF}data: {{\"choi")), ("Half".to_string(), lost.clone()));
        // an empty finish_reason doesn't finish anything
        assert_eq!(reply_to(&HALF.replace("null", "\"\"")), ("Half".to_string(), lost));
    }

    #[test]
    fn done_marker_or_finish_reason_ends_a_reply() {
        let whole = ("Half".to_string(), Ok(()));
        assert_eq!(reply_to(&format!("{HALF}data: [DONE]\n\n")), whole);
        assert_eq!(reply_to(&HALF.replace("null", "\"stop\"")), whole);
    }

    /// A reply that ends at its length limit keeps its text and says so; what comes after (the
    /// counts) is still read.
    #[test]
    fn a_reply_cut_at_its_limit_says_so() {
        for sse in [
            HALF.replace("null", "\"length\""),
            format!("{}data: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":5,\"completion_tokens\":9}}}}\n\ndata: [DONE]\n\n", HALF.replace("null", "\"length\"")),
        ] {
            let (text, end) = reply_to(&sse);
            assert!(text == "Half" && end.as_ref().is_err_and(|e| e.contains("length limit")), "{text} {end:?}");
        }
        assert!(reply_to(&HALF.replace("null", "\"content_filter\"")).1.is_err());
    }

    #[test]
    fn stopping_a_reply_mid_stream_is_not_an_error() {
        // sends half a reply, then holds the connection open
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (hold, held) = channel::<()>();
        std::thread::spawn(move || {
            if let Some(Ok(mut s)) = l.incoming().next() {
                read_request(&s);
                let _ = write!(s, "HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{HALF}");
                let _ = held.recv();
            }
        });
        let s = stream_reply(local_profile(port), vec![], Sampling::from_settings(&Settings::default()), Repaint::default());
        let next = || s.rx.recv_timeout(Duration::from_secs(5)).expect("no event from the stream");
        while !matches!(next(), Event::Content(_)) {}
        s.cancel.store(true, Ordering::Relaxed);
        let done = loop {
            if let Event::Done(r) = next() {
                break r;
            }
        };
        assert_eq!(done, Ok(()));
        drop(hold);
    }

    #[test]
    fn estimate_ignores_reasoning_and_empty_assistant_turns() {
        let mut s = Settings::default();
        s.system.clear();
        s.memory = false;
        let mut chat = Chat::default();
        chat.messages.push(Message::user("x".repeat(300), vec![]));
        let base = estimate_chat_tokens(&s, &chat);
        assert_eq!(base, 4 + 100);
        chat.messages.push(Message { role: "assistant".into(), content: "y".repeat(30), reasoning: "z".repeat(9000), ..Default::default() });
        assert_eq!(estimate_chat_tokens(&s, &chat), base + 4 + 10);
        chat.messages.push(Message { role: "assistant".into(), reasoning: "z".repeat(9000), ..Default::default() });
        assert_eq!(estimate_chat_tokens(&s, &chat), base + 4 + 10);
    }
}
