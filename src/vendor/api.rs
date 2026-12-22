//! Chat's requests to DeepSeek, OpenAI and Anthropic, each in the company's own protocol: Messages
//! (with prompt caching), Responses, and chat completions. Also their model lists and Check.
//! `crate::api` runs the requests; what differs is here: the address and headers, what a model may
//! be asked for (`vendor::Model`), the pieces of a reply, and errors in plain words. A key goes
//! only to its company's address (no redirects), and is taken out of anything a server says.
use super::{Model, Think, Vendor};
use crate::api::{End, Event, Sampling};
use crate::effort::Effort;
use crate::store::ModelProfile;
use serde_json::{Map, Value, json};

const ANTHROPIC_VERSION: &str = "2023-06-01";
/// What a reply may take when the user set no limit (Anthropic wants one in every request).
const REPLY: u64 = 64_000;
/// Room for a short thought before a title or a fact, on a model that always thinks.
const THOUGHT: u64 = 4_000;

/// A request, ready to send.
pub struct Call {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Value,
}

/// What a request asks for, apart from its messages.
struct Ask {
    effort: Effort,
    /// The most tokens the answer may take, 0 for the model's own limit.
    max: u64,
    sampling: Option<(f32, f32)>,
    seed: Option<i64>,
    stream: bool,
    /// The words of the thinking come with it, where a model has to be asked for them.
    shown: bool,
}

fn headers(v: Vendor, key: &str) -> Vec<(&'static str, String)> {
    let key = key.trim().to_string();
    match v {
        Vendor::Anthropic => vec![("x-api-key", key), ("anthropic-version", ANTHROPIC_VERSION.into())],
        _ => vec![("Authorization", format!("Bearer {key}"))],
    }
}

fn url(v: Vendor, p: &ModelProfile) -> String {
    let base = p.address();
    match v {
        Vendor::Anthropic => format!("{base}/v1/messages"),
        Vendor::OpenAI => format!("{base}/responses"),
        Vendor::DeepSeek | Vendor::Other => format!("{base}/chat/completions"),
    }
}

/// Chat's request for a reply. `messages` as `api::api_messages` makes them.
pub fn reply(v: Vendor, p: &ModelProfile, messages: &[Value], s: &Sampling) -> Result<Call, String> {
    let m = v.model(&p.model, p.listed.as_ref());
    let last = messages.iter().rev().find(|m| m["role"] == "user");
    if !m.pictures && last.is_some_and(|l| l["content"].as_array().is_some_and(|c| c.iter().any(|x| x["type"] == "image_url"))) {
        return Err(format!("{} can't see pictures. Send the message without them, or pick another model.", m.name));
    }
    let ask = Ask {
        effort: Effort::effective(s.thinking, s.effort),
        max: s.max_tokens as u64,
        sampling: Some((s.temperature, s.top_p)),
        seed: s.seed,
        stream: true,
        shown: true,
    };
    call(v, p, &m, messages, &ask)
}

/// A short question of LocalLM's own (a title, a fact): as little thinking as the model
/// allows, at most `max` tokens of answer.
pub fn short(v: Vendor, p: &ModelProfile, messages: &[Value], max: u64) -> Result<Call, String> {
    let m = v.model(&p.model, p.listed.as_ref());
    let thinks = m.level(Effort::Off).is_some_and(Effort::thinks);
    call(v, p, &m, messages, &Ask { effort: Effort::Off, max: max + if thinks { THOUGHT } else { 0 }, sampling: None, seed: None, stream: false, shown: false })
}

/// The request for a chat's summary, of at most `max` tokens. It is the chat's last reply's with more
/// messages at its end, and all else a company's prompt cache goes by as it was: a cached prompt
/// costs a tenth or less, and another level or thinking off would have the whole chat read again
/// at the full price (Anthropic's and OpenAI's pages on prompt caching; DeepSeek's doesn't say). The
/// thinking gets room of its own, which isn't part of the prompt.
pub fn summary(v: Vendor, p: &ModelProfile, messages: &[Value], effort: Effort, max: u64) -> Result<Call, String> {
    let m = v.model(&p.model, p.listed.as_ref());
    let room = if m.level(effort).is_some_and(Effort::thinks) { max * 5 } else { max };
    call(v, p, &m, messages, &Ask { effort, max: room, sampling: None, seed: None, stream: false, shown: true })
}

fn call(v: Vendor, p: &ModelProfile, m: &Model, messages: &[Value], ask: &Ask) -> Result<Call, String> {
    if p.api_key.trim().is_empty() {
        return Err(format!("No API key is set for {}. Add it in Settings › Model.", v.name()));
    }
    let body = match v {
        Vendor::Anthropic => anthropic(m, messages, ask),
        Vendor::OpenAI => openai(m, messages, ask),
        _ => deepseek(m, messages, ask),
    };
    Ok(Call { url: url(v, p), headers: headers(v, &p.api_key), body })
}

/// The system prompt, and the rest as (role, text, pictures as data URLs), blank turns filled in
/// and pictures the model can't see said in words.
fn split(m: &Model, messages: &[Value]) -> (String, Vec<(String, String, Vec<String>)>) {
    let mut system = Vec::new();
    let mut out = Vec::new();
    for x in messages {
        let role = x["role"].as_str().unwrap_or("user").to_string();
        let (mut text, mut pictures) = (String::new(), Vec::new());
        match &x["content"] {
            Value::Array(parts) => {
                for p in parts {
                    if let Some(t) = p["text"].as_str() {
                        text.push_str(t);
                    } else if let Some(u) = p.pointer("/image_url/url").and_then(Value::as_str) {
                        pictures.push(u.to_string());
                    }
                }
            }
            c => text.push_str(c.as_str().unwrap_or_default()),
        }
        if role == "system" {
            system.push(text);
            continue;
        }
        if !m.pictures && !pictures.is_empty() {
            text.push_str("\n\n(A picture was here. This model can't see pictures.)");
            pictures.clear();
        }
        if text.trim().is_empty() {
            text = "(empty message)".into();
        }
        out.push((role, text, pictures));
    }
    // a request starts and ends with the user
    if out.first().is_none_or(|f: &(String, String, Vec<String>)| f.0 != "user") {
        out.insert(0, ("user".into(), "(The conversation goes on from here.)".into(), vec![]));
    }
    if out.last().is_some_and(|l| l.0 != "user") {
        out.push(("user".into(), "Please go on.".into(), vec![]));
    }
    (system.join("\n\n"), out)
}

fn anthropic(m: &Model, messages: &[Value], ask: &Ask) -> Value {
    let (system, turns) = split(m, messages);
    let msgs: Vec<Value> = turns
        .into_iter()
        .map(|(role, text, pictures)| {
            let mut parts: Vec<Value> = pictures
                .iter()
                .filter_map(|u| u.strip_prefix("data:")?.split_once(";base64,"))
                .map(|(mime, data)| json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": data}}))
                .collect();
            parts.push(json!({"type": "text", "text": text}));
            json!({"role": role, "content": parts})
        })
        .collect();
    let mut max = if ask.max == 0 { REPLY.min(m.max_out) } else { ask.max.min(m.max_out) };
    let mut o = Map::new();
    o.insert("model".into(), json!(m.id));
    o.insert("messages".into(), json!(msgs));
    o.insert("stream".into(), json!(ask.stream));
    if !system.trim().is_empty() {
        o.insert("system".into(), json!(system));
    }
    // the conversation so far is read from the company's cache at the next message
    o.insert("cache_control".into(), json!({"type": "ephemeral"}));
    let level = m.level(ask.effort);
    match (m.think, level) {
        (Think::None, _) | (_, None) => {}
        (_, Some(Effort::Off)) => {
            o.insert("thinking".into(), json!({"type": "disabled"}));
        }
        (Think::Budget, Some(l)) => {
            // the budget is part of the answer's limit
            let budget = if l == Effort::Low { 4_096 } else { 16_384 };
            max = max.max(budget + 1_024).min(m.max_out);
            o.insert("thinking".into(), json!({"type": "enabled", "budget_tokens": budget}));
        }
        (_, Some(l)) => {
            // without `display` the newer models send no thinking to show
            o.insert("thinking".into(), json!({"type": "adaptive", "display": "summarized"}));
            o.insert("output_config".into(), json!({"effort": m.wire(l)}));
        }
    }
    o.insert("max_tokens".into(), json!(max));
    // not both, and none while it thinks
    if let Some((t, _)) = ask.sampling.filter(|_| m.sampling && level.is_none_or(|l| !l.thinks())) {
        o.insert("temperature".into(), json!(round(t.clamp(0.0, 1.0))));
    }
    Value::Object(o)
}

fn openai(m: &Model, messages: &[Value], ask: &Ask) -> Value {
    let (system, turns) = split(m, messages);
    let input: Vec<Value> = turns
        .into_iter()
        .map(|(role, text, pictures)| {
            let kind = if role == "assistant" { "output_text" } else { "input_text" };
            let mut parts = vec![json!({"type": kind, "text": text})];
            parts.extend(pictures.iter().map(|u| json!({"type": "input_image", "image_url": u})));
            json!({"role": role, "content": parts})
        })
        .collect();
    let mut o = Map::new();
    o.insert("model".into(), json!(m.id));
    o.insert("input".into(), json!(input));
    o.insert("stream".into(), json!(ask.stream));
    // OpenAI keeps no copy for later requests
    o.insert("store".into(), json!(false));
    if !system.trim().is_empty() {
        o.insert("instructions".into(), json!(system));
    }
    if ask.max > 0 {
        o.insert("max_output_tokens".into(), json!(ask.max.clamp(16, m.max_out)));
    }
    if let Some(l) = m.level(ask.effort) {
        let mut r = json!({"effort": if l == Effort::Off { "none" } else { m.wire(l) }});
        if l.thinks() && ask.shown {
            r["summary"] = json!("auto");
        }
        o.insert("reasoning".into(), r);
    }
    if let Some((t, p)) = ask.sampling.filter(|_| m.sampling) {
        o.insert("temperature".into(), json!(round(t.clamp(0.0, 2.0))));
        if p < 0.999 {
            o.insert("top_p".into(), json!(round(p)));
        }
    }
    Value::Object(o)
}

fn deepseek(m: &Model, messages: &[Value], ask: &Ask) -> Value {
    let (system, turns) = split(m, messages);
    let mut msgs = Vec::new();
    if !system.trim().is_empty() {
        msgs.push(json!({"role": "system", "content": system}));
    }
    for (role, text, pictures) in turns {
        if pictures.is_empty() || role != "user" {
            msgs.push(json!({"role": role, "content": text}));
        } else {
            let mut parts = vec![json!({"type": "text", "text": text})];
            parts.extend(pictures.iter().map(|u| json!({"type": "image_url", "image_url": {"url": u}})));
            msgs.push(json!({"role": role, "content": parts}));
        }
    }
    let mut o = Map::new();
    o.insert("model".into(), json!(m.id));
    o.insert("messages".into(), json!(msgs));
    o.insert("stream".into(), json!(ask.stream));
    if ask.stream {
        o.insert("stream_options".into(), json!({"include_usage": true}));
    }
    if ask.max > 0 {
        o.insert("max_tokens".into(), json!(ask.max.min(m.max_out)));
    }
    let level = m.level(ask.effort);
    match level {
        Some(l) if l.thinks() => {
            o.insert("thinking".into(), json!({"type": "enabled"}));
            o.insert("reasoning_effort".into(), json!(m.wire(l)));
        }
        Some(_) => {
            o.insert("thinking".into(), json!({"type": "disabled"}));
        }
        None => {}
    }
    if let Some((t, p)) = ask.sampling.filter(|_| m.sampling && level.is_none_or(|l| !l.thinks())) {
        o.insert("temperature".into(), json!(round(t.clamp(0.0, 2.0))));
        if p < 0.999 {
            o.insert("top_p".into(), json!(round(p)));
        }
    }
    if let Some(n) = ask.seed {
        o.insert("seed".into(), json!(n));
    }
    Value::Object(o)
}

/// 0.7f32 as 0.7, not 0.699999988079071.
fn round(x: f32) -> f64 {
    (x as f64 * 1000.0).round() / 1000.0
}

/// What a stream said so far that its counts need.
#[derive(Default)]
pub struct Sofar {
    prompt: u64,
    /// It thought (shown or not).
    thought: bool,
    /// The answer's length, in bytes.
    said: u64,
}

/// What one event of an Anthropic or OpenAI stream says (DeepSeek's is chat completions, which
/// `crate::api` reads). `Ok(true)`: the reply is whole. Its tokens are the answer's alone: the
/// thinking isn't sent back with the next message.
pub fn read(v: Vendor, e: &Value, at: &mut Sofar, out: &mut Vec<Event>) -> Result<bool, String> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let kind = e["type"].as_str().unwrap_or_default();
    if v == Vendor::Anthropic {
        match kind {
            "message_start" => {
                let u = &e["message"]["usage"];
                at.prompt = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"].iter().filter_map(|k| u[k].as_u64()).sum();
            }
            // (thinking that isn't shown comes as a block with nothing to read in it)
            "content_block_start" => at.thought |= e["content_block"]["type"].as_str().is_some_and(|t| t.contains("thinking")),
            "content_block_delta" => {
                let d = &e["delta"];
                at.said += d["text"].as_str().map_or(0, str::len) as u64;
                at.thought |= d["type"] == "thinking_delta";
                out.extend(text(&d["text"]).map(Event::Content));
                out.extend(text(&d["thinking"]).map(Event::Reasoning));
            }
            "message_delta" => {
                if let Some(n) = e["usage"]["output_tokens"].as_u64() {
                    // (it doesn't say how many of them were thinking: then a guess by the answer's length)
                    let n = if at.thought { n.min(at.said.div_ceil(3)) } else { n };
                    out.push(Event::Usage { prompt: at.prompt, completion: n });
                }
                match e["delta"]["stop_reason"].as_str() {
                    Some("refusal") => return Err("Claude declined to answer this. Rewording it, or another model, may help.".into()),
                    Some("model_context_window_exceeded") => return Err("The conversation is longer than the model can take. Compact it, then try again.".into()),
                    Some(why) => return End::of(why).reply().map(|()| true),
                    None => {}
                }
            }
            "message_stop" => return Ok(true),
            "error" => return Err(explain(v, "", 0, e)),
            _ => {}
        }
        return Ok(false);
    }
    match kind {
        "response.output_text.delta" | "response.refusal.delta" => out.extend(text(&e["delta"]).map(Event::Content)),
        "response.reasoning_summary_text.delta" => out.extend(text(&e["delta"]).map(Event::Reasoning)),
        // a summary comes in parts, each with a title of its own
        "response.reasoning_summary_part.done" => out.push(Event::Reasoning("\n\n".into())),
        "response.completed" | "response.incomplete" => {
            let u = &e["response"]["usage"];
            if let (Some(p), Some(c)) = (u["input_tokens"].as_u64(), u["output_tokens"].as_u64()) {
                let thought = u["output_tokens_details"]["reasoning_tokens"].as_u64().unwrap_or(0);
                out.push(Event::Usage { prompt: p, completion: c.saturating_sub(thought) });
            }
            return match e["response"]["incomplete_details"]["reason"].as_str().unwrap_or_default() {
                "content_filter" => Err("OpenAI's content filter stopped the reply.".into()),
                why => End::of(why).reply().map(|()| true),
            };
        }
        "response.failed" => return Err(explain(v, "", 0, &e["response"])),
        "error" => return Err(explain(v, "", 0, &if e["error"].is_object() { e.clone() } else { json!({"error": e}) })),
        _ => {}
    }
    Ok(false)
}

/// A whole answer's text, its tokens and how it ended.
pub fn whole(v: Vendor, a: &Value) -> (String, Option<u64>, End) {
    let end = |why: &Value| End::of(why.as_str().unwrap_or_default());
    let join = |parts: &Value, kind: &str| -> String {
        parts.as_array().into_iter().flatten().filter(|p| p["type"] == kind).filter_map(|p| p["text"].as_str()).collect()
    };
    match v {
        Vendor::Anthropic => (join(&a["content"], "text"), a["usage"]["output_tokens"].as_u64(), end(&a["stop_reason"])),
        Vendor::OpenAI => {
            let text = a["output"].as_array().into_iter().flatten().filter(|i| i["type"] == "message").map(|i| join(&i["content"], "output_text")).collect();
            (text, a["usage"]["output_tokens"].as_u64(), end(&a["incomplete_details"]["reason"]))
        }
        _ => (a["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string(), a["usage"]["completion_tokens"].as_u64(), end(&a["choices"][0]["finish_reason"])),
    }
}

/// What went wrong, by kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Key,
    Credit,
    Model,
    Busy,
    Network,
    Other,
}

impl Trouble {
    pub fn key(self) -> &'static str {
        match self {
            Trouble::Key => "key",
            Trouble::Credit => "credit",
            Trouble::Model => "model",
            Trouble::Busy => "busy",
            Trouble::Network => "network",
            Trouble::Other => "other",
        }
    }
}

/// The kind of an error answer: by its status, code and type first, its words last.
pub fn trouble(code: u16, body: &Value) -> Trouble {
    let e = &body["error"];
    let word = |k: &str| e[k].as_str().unwrap_or_default().to_ascii_lowercase();
    let (kind, id, said) = (word("type"), word("code"), word("message"));
    let any = |list: &[&str]| list.iter().any(|w| kind.contains(w) || id.contains(w) || said.contains(w));
    if code == 402 || any(&["billing_error", "insufficient_quota", "credit_balance", "spend_limit", "credit balance", "insufficient balance"]) {
        Trouble::Credit
    } else if code == 401 || any(&["authentication_error", "invalid_api_key"]) {
        Trouble::Key
    } else if code == 404 || any(&["model_not_found", "not_found_error", "model not exist"]) {
        Trouble::Model
    } else if code == 429 || code == 503 || code == 529 || any(&["overloaded", "rate_limit", "slow_down"]) {
        Trouble::Busy
    } else {
        Trouble::Other
    }
}

/// An error answer in plain words. `code` 0: it came inside a reply.
pub fn explain(v: Vendor, model: &str, code: u16, body: &Value) -> String {
    let who = v.name();
    let said: String = body["error"]["message"].as_str().or(body["error"].as_str()).unwrap_or("no reason given").chars().take(300).collect();
    match trouble(code, body) {
        Trouble::Key => format!("{who} didn't accept the API key. Replace it in Settings › Model."),
        Trouble::Credit => format!("Your {who} account has no credit left, or reached its spending limit. Add credit on {who}'s site."),
        Trouble::Model if !model.is_empty() => format!("{who} has no model called {model}, or this key can't use it."),
        Trouble::Busy => format!("{who} is busy, or asks to slow down. Try again in a moment. ({said})"),
        _ if code == 403 => format!("{who} doesn't let this key do that: {said}"),
        _ if code == 0 => format!("{who} stopped with an error: {said}"),
        _ => format!("{who} refused the request (HTTP {code}): {said}"),
    }
}

/// A company's error as dsh passes it on ("OpenAI API error (401): {…}", "429 {…}", "401: …"), in
/// the same plain words as Chat's. `None`: it isn't one, so it stays as it is.
pub fn explain_dsh(v: Vendor, text: &str) -> Option<String> {
    let brace = text.find('{');
    let head = &text[..brace.unwrap_or(text.len())];
    let digits = |w: &&str| w.len() == 3 && w.bytes().all(|b| b.is_ascii_digit());
    let code: u16 = head.split(|c: char| !c.is_ascii_alphanumeric()).take(8).find(digits)?.parse().ok().filter(|c| (400..600).contains(c))?;
    let said = || head.split_once(&code.to_string()).map(|(_, r)| r.trim_matches(|c: char| ") :".contains(c)).to_string()).unwrap_or_default();
    let body = match brace.and_then(|i| serde_json::from_str::<Value>(text[i..].trim()).ok()) {
        Some(b) if b["error"].is_null() => json!({"error": b}),
        Some(b) => b,
        None => json!({"error": {"message": said()}}),
    };
    Some(explain(v, "", code, &body))
}

/// A request that couldn't be made at all.
pub fn unreachable(v: Vendor, why: &str) -> String {
    format!("Couldn't reach {}. Check the internet connection. ({why})", v.name())
}

/// Sends `c`, reads the whole answer, and gives its text or what went wrong.
pub fn ask(agent: &ureq::Agent, v: Vendor, p: &ModelProfile, c: &Call) -> Result<Value, (Trouble, String)> {
    let mut req = agent.post(&c.url).header("Content-Type", "application/json");
    for (k, x) in &c.headers {
        req = req.header(*k, x);
    }
    answer(req.send(c.body.to_string()), v, p)
}

fn answer(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>, v: Vendor, p: &ModelProfile) -> Result<Value, (Trouble, String)> {
    let hide = |s: String| crate::keys::scrub(&s, &p.api_key);
    let net = |e: ureq::Error| (Trouble::Network, hide(unreachable(v, &crate::api::error_msg(&e))));
    let mut resp = r.map_err(net)?;
    let code = resp.status().as_u16();
    let text = resp.body_mut().with_config().limit(32 << 20).read_to_string().map_err(net)?;
    let body: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({"error": {"message": text.chars().take(200).collect::<String>()}}));
    if code == 200 { Ok(body) } else { Err((trouble(code, &body), hide(explain(v, &p.model, code, &body)))) }
}

/// Check: the smallest request there is, to the model the profile names (a few tokens, a fraction
/// of a cent).
pub fn check(p: &ModelProfile) -> Result<String, (Trouble, String)> {
    let v = p.company().ok_or((Trouble::Other, "Only for DeepSeek, OpenAI and Anthropic.".to_string()))?;
    let mut c = short(v, p, &[json!({"role": "user", "content": "Hi"})], 16).map_err(|e| (Trouble::Key, e))?;
    // a word or a thought, whatever fits: only that it answers counts
    let max = if v == Vendor::OpenAI { "max_output_tokens" } else { "max_tokens" };
    if c.body["thinking"]["budget_tokens"].is_null() {
        c.body[max] = json!(16);
    }
    ask(&crate::api::agent_for_companies(), v, p, &c)?;
    Ok(format!("{} answered. The key and the model work.", v.name()))
}

/// The company's own list of models, the newest first as it gives them; the ones that don't chat
/// (pictures, speech, embeddings) left out.
pub fn list(p: &ModelProfile) -> Result<Vec<Model>, (Trouble, String)> {
    let v = p.company().ok_or((Trouble::Other, "Only for DeepSeek, OpenAI and Anthropic.".to_string()))?;
    if p.api_key.trim().is_empty() {
        return Err((Trouble::Key, format!("Add your {} key first.", v.name())));
    }
    let agent = crate::api::agent_for_companies();
    let mut out: Vec<Model> = Vec::new();
    let mut after = String::new();
    // Anthropic gives its list in pages
    for _ in 0..10 {
        let mut url = match v {
            Vendor::Anthropic => format!("{}/v1/models?limit=1000", p.address()),
            _ => format!("{}/models", p.address()),
        };
        if !after.is_empty() {
            url.push_str(&format!("&after_id={after}"));
        }
        let mut req = agent.get(&url);
        for (k, x) in headers(v, &p.api_key) {
            req = req.header(k, &x);
        }
        let page = answer(req.call(), v, p)?;
        let mut items: Vec<&Value> = page["data"].as_array().into_iter().flatten().collect();
        if v == Vendor::OpenAI {
            items.sort_by_key(|i| std::cmp::Reverse(i["created"].as_i64()));
        }
        out.extend(items.into_iter().filter_map(|i| listed(v, i)));
        match page["last_id"].as_str() {
            // it goes into the next address
            Some(id) if page["has_more"] == true && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) => after = id.to_string(),
            _ => break,
        }
    }
    Ok(out)
}

/// A model of a company's list, with what the list says about it when the table doesn't know it.
fn listed(v: Vendor, i: &Value) -> Option<Model> {
    let id = i["id"].as_str().filter(|s| !s.is_empty() && s.len() < 200)?;
    if v == Vendor::OpenAI {
        let chats = id.starts_with("gpt-") || id.starts_with("chatgpt") || (id.starts_with('o') && id[1..].starts_with(|c: char| c.is_ascii_digit()));
        let other = ["image", "audio", "realtime", "transcribe", "tts", "embedding", "search", "instruct", "moderation"];
        if !chats || other.iter().any(|w| id.contains(w)) {
            return None;
        }
    }
    let mut m = v.model(id, None);
    if m.in_dsh || v.models().iter().any(|k| k.name == m.name) {
        return Some(m);
    }
    if let Some(n) = i["display_name"].as_str().or(i["name"].as_str()) {
        m.name = n.chars().take(80).collect();
    }
    let num = |a: &str, b: &str| i[a].as_u64().or(i[b].as_u64()).filter(|n| *n >= 1024);
    m.context = num("max_input_tokens", "context_window").unwrap_or(m.context);
    m.max_out = num("max_tokens", "max_output_tokens").unwrap_or(m.max_out);
    if v == Vendor::Anthropic && i["capabilities"].is_object() {
        let has = |p: &str| i["capabilities"].pointer(p).and_then(|x| x["supported"].as_bool()).unwrap_or(false);
        m.pictures = has("/image_input");
        m.think = if has("/thinking/types/adaptive") { Think::Adaptive } else if has("/thinking/types/enabled") { Think::Budget } else { Think::None };
        m.top = if m.think != Think::Adaptive { "" } else if has("/effort/max") { "max" } else if has("/effort/xhigh") { "xhigh" } else { "" }.into();
        let level = |e: Effort| match (m.think, e) {
            (Think::None, _) => false,
            (_, Effort::Off) => has("/thinking/types/disabled"),
            (Think::Budget, e) => e != Effort::Max,
            (_, Effort::Low) => has("/effort/low"),
            (_, Effort::High) => has("/effort/high"),
            (_, Effort::Max) => !m.top.is_empty(),
        };
        m.levels = Effort::ALL.into_iter().filter(|e| level(*e)).collect();
        if m.levels.is_empty() {
            m.think = Think::None;
        }
        m.sampling = m.think == Think::None;
    }
    if v == Vendor::DeepSeek
        && let Some(kinds) = i["input_modalities"].as_array()
    {
        m.pictures = kinds.iter().any(|k| k == "image");
    }
    Some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dsh_errors_are_said_plainly() {
        let say = |v, t: &str| explain_dsh(v, t).unwrap_or_default();
        assert_eq!(say(Vendor::OpenAI, r#"OpenAI API error (500): {"message":"Internal server error","type":"api_error","param":null,"code":null}"#), "OpenAI refused the request (HTTP 500): Internal server error");
        assert!(say(Vendor::Anthropic, r#"401 {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#).contains("didn't accept the API key"));
        assert!(say(Vendor::OpenAI, "OpenAI API error (429): You exceeded your current quota (insufficient_quota)").contains("no credit left"));
        assert!(say(Vendor::DeepSeek, "402: Insufficient Balance").contains("no credit left"));
        // not a company's answer
        assert_eq!(explain_dsh(Vendor::OpenAI, "Cannot switch to gpt: it doesn't fit"), None);
        assert_eq!(explain_dsh(Vendor::OpenAI, "LocalLM didn't send this to OpenAI: the model in use now is Claude"), None);
    }
}
