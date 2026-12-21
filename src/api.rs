//! OpenAI-compatible calls to llama-server (or any remote OpenAI-compatible endpoint):
//! streaming replies, compaction summaries, and title generation.
use crate::effort::Effort;
use crate::repaint::Repaint;
use crate::store::{Chat, Message, ModelProfile, Settings};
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
fn thinking_fields(effort: Effort) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("chat_template_kwargs".into(), json!({"enable_thinking": effort.thinks()}));
    m.insert("reasoning_effort".into(), json!(effort.api()));
    m
}

pub const COMPACT_PROMPT: &str = "Summarize our conversation so far as a briefing for yourself, so you can continue it \
without the original messages. Keep: my goals and preferences, decisions made, important facts and numbers, any code \
or file contents that still matter (verbatim if short), and open questions. Use concise bullet points. Do not add commentary.";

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
struct CancelAgent {
    agent: ureq::Agent,
    done: Arc<AtomicBool>,
}

impl CancelAgent {
    fn new(cancel: &Arc<AtomicBool>) -> Self {
        Self::with(agent(), cancel)
    }

    fn with(agent: ureq::Agent, cancel: &Arc<AtomicBool>) -> Self {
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
fn unless_cancelled<T: Send + 'static>(cancel: &AtomicBool, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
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

fn post(agent: &ureq::Agent, url: &str, api_key: &str, body: &Value) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let mut req = agent.post(url).header("Content-Type", "application/json");
    if !api_key.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", api_key.trim()));
    }
    req.send(body.to_string())
}

/// Text of an OpenAI-style `error` value: `{"message": …}`, a bare string, or the raw JSON.
fn error_text(e: &Value) -> String {
    e["message"].as_str().map(String::from).or_else(|| e.as_str().map(String::from)).unwrap_or_else(|| e.to_string())
}

pub fn stream_reply(profile: ModelProfile, messages: Vec<Value>, sampling: Sampling, repaint: Repaint) -> Stream {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    std::thread::spawn(move || {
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
        obj.insert("temperature".into(), json!(sampling.temperature));
        if (sampling.top_p - 1.0).abs() > 0.001 {
            obj.insert("top_p".into(), json!(sampling.top_p));
        }
        if !profile.is_remote {
            if sampling.min_p > 0.0 {
                obj.insert("min_p".into(), json!(sampling.min_p));
            }
            if (sampling.repeat_penalty - 1.0).abs() > 0.001 {
                obj.insert("repeat_penalty".into(), json!(sampling.repeat_penalty));
            }
            obj.extend(thinking_fields(Effort::effective(sampling.thinking, sampling.effort)));
        }
        if sampling.max_tokens > 0 {
            obj.insert("max_tokens".into(), json!(sampling.max_tokens));
        }
        if let Some(seed) = sampling.seed {
            obj.insert("seed".into(), json!(seed));
        }
        let body = Value::Object(obj);
        let url = profile.completions_url();
        let (tx2, c3, repaint2) = (tx.clone(), c2.clone(), repaint.clone());
        let r = unless_cancelled(&c2, move || run_stream(&url, &profile.api_key, body, &tx2, &c3, &repaint2));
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
    let mut prompt = 0;
    read_events(reader, cancel, |e| {
        let mut out = Vec::new();
        let done = company::read(v, e, &mut prompt, &mut out);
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

/// A short whole answer from a company's model: its text and tokens.
fn company_short(v: Vendor, p: &ModelProfile, messages: &Value, max: u64, agent: &ureq::Agent) -> Result<(String, Option<u64>), String> {
    let call = company::short(v, p, messages.as_array().map(Vec::as_slice).unwrap_or_default(), max)?;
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
            .and_then(|v| v["error"]["message"].as_str().map(String::from))
            .unwrap_or(s);
        return Err(crate::keys::scrub(&format!("HTTP {code}: {}", msg.chars().take(300).collect::<String>()), api_key));
    }
    read_stream(reader, tx, cancel, repaint).map_err(|e| crate::keys::scrub(&e, api_key))
}

/// A chat completions stream.
fn read_stream(mut reader: impl BufRead, tx: &Sender<Event>, cancel: &AtomicBool, repaint: &Repaint) -> Result<(), String> {
    let mut line = String::new();
    // set once the model says why it stopped: the reply is whole even if `[DONE]` never comes
    let mut finished = false;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(()); // dropping the reader closes the connection, which stops generation
        }
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) if finished => return Ok(()),
            // Basalt ends a stream only by closing the connection, which a dying server does too
            Ok(0) => return Err("connection lost before the reply was finished".into()),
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
            return Ok(());
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            return Err(format!("the model reported an error: {}", error_text(e).chars().take(300).collect::<String>()));
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            let _ = tx.send(Event::Usage {
                prompt: u["prompt_tokens"].as_u64().unwrap_or(0),
                completion: u["completion_tokens"].as_u64().unwrap_or(0),
            });
        }
        if let Some(t) = v["timings"]["predicted_per_second"].as_f64() {
            let _ = tx.send(Event::Speed(t));
        }
        if let Some(choices) = v["choices"].as_array() {
            for ch in choices {
                let reasoning = ch["delta"]["reasoning_content"]
                    .as_str()
                    .or_else(|| ch["delta"]["reasoning"].as_str())
                    .filter(|s| !s.is_empty());
                if let Some(r) = reasoning {
                    let _ = tx.send(Event::Reasoning(r.to_string()));
                }
                if let Some(c) = ch["delta"]["content"].as_str().filter(|s| !s.is_empty()) {
                    let _ = tx.send(Event::Content(c.to_string()));
                }
                finished |= ch["finish_reason"].as_str().is_some_and(|s| !s.is_empty());
            }
        }
        repaint.request_repaint();
    }
}

/// Non-streaming summary request; returns (summary, completion tokens).
/// Setting `cancel` aborts it at any point (including while waiting for the server) and the
/// result is then `Err(CANCELLED)`.
pub fn compact(
    profile: ModelProfile,
    mut messages: Vec<Value>,
    cancel: Arc<AtomicBool>,
    repaint: Repaint,
) -> Receiver<Result<(String, u64), String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        messages.push(json!({"role": "user", "content": COMPACT_PROMPT}));
        let mut obj = Map::new();
        obj.insert("model".into(), json!(profile.api_model_id()));
        obj.insert("messages".into(), json!(messages));
        obj.insert("stream".into(), json!(false));
        obj.insert("temperature".into(), json!(0.3));
        obj.insert("max_tokens".into(), json!(4096));
        if !profile.is_remote {
            obj.insert("chat_template_kwargs".into(), json!({"enable_thinking": false}));
        }
        let body = Value::Object(obj);
        let url = profile.completions_url();
        let c2 = cancel.clone();
        let r = unless_cancelled(&cancel, move || -> Result<(String, u64), String> {
            if let Some(v) = profile.company() {
                let agent = CancelAgent::with(agent_for_companies(), &c2);
                let (text, toks) = company_short(v, &profile, &body["messages"], 4096, &agent.agent)?;
                let text = text.trim().to_string();
                let n = text.len() as u64 / 3;
                // (tokens of thinking aren't part of the summary)
                return if text.is_empty() { Err("the model returned an empty summary".into()) } else { Ok((text, toks.map_or(n, |t| t.min(n.max(1))))) };
            }
            let agent = CancelAgent::new(&c2);
            let mut resp = post(&agent.agent, &url, &profile.api_key, &body).map_err(|e| error_msg(&e))?;
            let code = resp.status().as_u16();
            let s = resp.body_mut().read_to_string().map_err(|e| error_msg(&e))?;
            let v: Value = serde_json::from_str(&s)
                .map_err(|_| format!("HTTP {code}: {}", s.chars().take(300).collect::<String>()))?;
            if code != 200 {
                return Err(format!("HTTP {code}: {}", v["error"]["message"].as_str().unwrap_or("error")));
            }
            if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
                return Err(format!("the model reported an error: {}", error_text(e).chars().take(300).collect::<String>()));
            }
            let text = v["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_string();
            if text.is_empty() {
                return Err("the model returned an empty summary".into());
            }
            let toks = v["usage"]["completion_tokens"].as_u64().unwrap_or(text.len() as u64 / 3);
            Ok((text, toks))
        });
        let r = match r {
            Some(r) if !cancel.load(Ordering::Relaxed) => r,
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
            obj.insert("chat_template_kwargs".into(), json!({"enable_thinking": false}));
        }
        let body = Value::Object(obj);
        let url = profile.completions_url();
        let c2 = cancel.clone();
        let r = unless_cancelled(&cancel, move || -> Result<String, String> {
            if let Some(v) = profile.company() {
                let agent = CancelAgent::with(agent_for_companies(), &c2);
                let (raw, _) = company_short(v, &profile, &body["messages"], 200, &agent.agent)?;
                return clean_fact(&raw).ok_or_else(|| "the model returned nothing".to_string());
            }
            let agent = CancelAgent::new(&c2);
            let mut resp = post(&agent.agent, &url, &profile.api_key, &body).map_err(|e| error_msg(&e))?;
            let code = resp.status().as_u16();
            let s = resp.body_mut().read_to_string().map_err(|e| error_msg(&e))?;
            let v: Value = serde_json::from_str(&s).map_err(|_| format!("HTTP {code}: {}", s.chars().take(200).collect::<String>()))?;
            if code != 200 {
                return Err(format!("HTTP {code}: {}", v["error"]["message"].as_str().unwrap_or("error")));
            }
            let raw = v["choices"][0]["message"]["content"].as_str().unwrap_or("");
            clean_fact(raw).ok_or_else(|| "the model returned nothing".to_string())
        });
        let r = match r {
            Some(r) if !cancel.load(Ordering::Relaxed) => r,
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
            obj.insert("chat_template_kwargs".into(), json!({"enable_thinking": false}));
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
                    return Err(format!("HTTP {code}: {}", v["error"]["message"].as_str().unwrap_or("error")));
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
        let _ = tx.send((chat_id, r));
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
        let rx = compact(local_profile(port), vec![], cancel.clone(), Repaint::default());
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

    #[test]
    fn think_follows_the_settings() {
        let mut s = Settings::default();
        assert_eq!((s.thinking, s.think_effort), (false, Effort::High));
        s.thinking = true;
        s.think_effort = Effort::Low;
        let sampling = Sampling::from_settings(&s);
        assert_eq!(Effort::effective(sampling.thinking, sampling.effort), Effort::Low);
        assert_eq!(thinking_fields(Effort::Low)["reasoning_effort"], "low");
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
}
