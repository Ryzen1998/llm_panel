//! OpenAI-compatible calls to llama-server (or any remote OpenAI-compatible endpoint):
//! streaming replies, compaction summaries, and title generation.
use crate::store::{Chat, Message, ModelProfile, Settings};
use serde_json::{Map, Value, json};
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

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
        }
    }
}

pub const COMPACT_PROMPT: &str = "Summarize our conversation so far as a briefing for yourself, so you can continue it \
without the original messages. Keep: my goals and preferences, decisions made, important facts and numbers, any code \
or file contents that still matter (verbatim if short), and open questions. Use concise bullet points. Do not add commentary.";

pub const TITLE_PROMPT: &str = "Generate a concise 3 to 6 word title for this conversation. Output ONLY the title, with no quotes, punctuation at the end, or explanation.";

/// The messages array sent to the model (compaction summary goes into the system prompt).
pub fn api_messages(settings: &Settings, chat: &Chat, msgs: &[Message]) -> Vec<Value> {
    let mut system: Vec<String> = [settings.system.trim(), chat.system.trim()]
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

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).build().into()
}

fn post(url: &str, api_key: &str, body: &Value) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
    let mut req = agent().post(url).header("Content-Type", "application/json");
    if !api_key.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", api_key.trim()));
    }
    req.send(body.to_string())
}

pub fn stream_reply(profile: ModelProfile, messages: Vec<Value>, sampling: Sampling, repaint: egui::Context) -> Stream {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    std::thread::spawn(move || {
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
            obj.insert("chat_template_kwargs".into(), json!({"enable_thinking": sampling.thinking}));
            obj.insert("reasoning_effort".into(), json!(if sampling.thinking { "high" } else { "none" }));
        }
        if sampling.max_tokens > 0 {
            obj.insert("max_tokens".into(), json!(sampling.max_tokens));
        }
        if let Some(seed) = sampling.seed {
            obj.insert("seed".into(), json!(seed));
        }
        let body = Value::Object(obj);
        let url = profile.completions_url();
        let r = run_stream(&url, &profile.api_key, body, &tx, &c2, &repaint);
        let _ = tx.send(Event::Done(r));
        repaint.request_repaint();
    });
    Stream { rx, cancel }
}

fn run_stream(
    url: &str,
    api_key: &str,
    body: Value,
    tx: &Sender<Event>,
    cancel: &AtomicBool,
    repaint: &egui::Context,
) -> Result<(), String> {
    let resp = post(url, api_key, &body).map_err(|e| format!("couldn't reach the model: {e}"))?;
    let code = resp.status().as_u16();
    let mut reader = BufReader::new(resp.into_body().into_reader());
    if code != 200 {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut reader, &mut s);
        let msg = serde_json::from_str::<Value>(&s)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(String::from))
            .unwrap_or(s);
        return Err(format!("HTTP {code}: {}", msg.chars().take(300).collect::<String>()));
    }
    let mut line = String::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(()); // dropping the reader closes the connection, which stops generation
        }
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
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
            }
        }
        repaint.request_repaint();
    }
}

/// Non-streaming summary request; returns (summary, completion tokens).
pub fn compact(profile: ModelProfile, mut messages: Vec<Value>, repaint: egui::Context) -> Receiver<Result<(String, u64), String>> {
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
        let r = (|| {
            let mut resp = post(&url, &profile.api_key, &body).map_err(|e| e.to_string())?;
            let code = resp.status().as_u16();
            let s = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_str(&s)
                .map_err(|_| format!("HTTP {code}: {}", s.chars().take(300).collect::<String>()))?;
            if code != 200 {
                return Err(format!("HTTP {code}: {}", v["error"]["message"].as_str().unwrap_or("error")));
            }
            let text = v["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().to_string();
            if text.is_empty() {
                return Err("the model returned an empty summary".into());
            }
            let toks = v["usage"]["completion_tokens"].as_u64().unwrap_or(text.len() as u64 / 3);
            Ok((text, toks))
        })();
        let _ = tx.send(r);
        repaint.request_repaint();
    });
    rx
}

/// Generate a short title from the first exchange.
pub fn generate_title(
    profile: ModelProfile,
    chat_id: String,
    user_text: String,
    assistant_text: String,
    repaint: egui::Context,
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
            let mut resp = post(&url, &profile.api_key, &body).map_err(|e| e.to_string())?;
            let code = resp.status().as_u16();
            let s = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
            let v: Value = serde_json::from_str(&s)
                .map_err(|_| format!("HTTP {code}: {}", s.chars().take(200).collect::<String>()))?;
            if code != 200 {
                return Err(format!("HTTP {code}: {}", v["error"]["message"].as_str().unwrap_or("error")));
            }
            let raw = v["choices"][0]["message"]["content"].as_str().unwrap_or("").trim();
            let title = raw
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
