//! Chat's requests to DeepSeek, OpenAI and Anthropic, their model lists and Check, against
//! `tests/dsh/fake_vendors.py`: scripted stand-ins on 127.0.0.1 that refuse what the companies'
//! documentation says the real ones refuse. Nothing here reaches a company.
use llm_panel_engine::api::{self, Event, Sampling};
use llm_panel_engine::effort::Effort;
use llm_panel_engine::repaint::Repaint;
use llm_panel_engine::store::{Chat, Message, ModelProfile, Settings};
use llm_panel_engine::vendor::api::{Trouble, check, list};
use llm_panel_engine::vendor::{Think, Vendor};
use serde_json::{Value, json};
use std::io::BufRead;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const COMPANIES: [Vendor; 3] = Vendor::COMPANIES;

struct Fake {
    child: Child,
    port: u16,
    log: PathBuf,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.log);
    }
}

impl Fake {
    fn start(name: &str) -> Fake {
        let log = std::env::temp_dir().join(format!("locallm-vendors-{}-{name}.jsonl", std::process::id()));
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/dsh/fake_vendors.py");
        let child = Command::new(if cfg!(windows) { "python" } else { "python3" }).arg("-B").arg(script).arg("0").arg(&log).stdout(Stdio::piped()).spawn().expect("python3 runs the scripted companies");
        // it takes a port itself and says which: one picked here could be another test's by then,
        // and a connection to it would prove nothing
        let mut fake = Fake { child, port: 0, log };
        let mut line = String::new();
        std::io::BufReader::new(fake.child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
        fake.port = line.trim().rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or_else(|| panic!("the scripted companies didn't start: {line:?}"));
        fake
    }

    fn profile(&self, v: Vendor, model: &str, key: &str) -> ModelProfile {
        let at = match v {
            Vendor::OpenAI => "/openai/v1",
            Vendor::DeepSeek => "/deepseek",
            _ => "",
        };
        let base_url = format!("http://127.0.0.1:{}{at}", self.port);
        ModelProfile { id: "t".into(), is_remote: true, vendor: v, model: model.into(), base_url, api_key: key.into(), ..Default::default() }
    }

    /// The bodies of the requests it took, and what it refused.
    fn seen(&self) -> (Vec<Value>, Vec<String>) {
        let text = std::fs::read_to_string(&self.log).unwrap_or_default();
        let all: Vec<Value> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        let refused = all.iter().filter_map(|v| v["refused"].as_str().map(String::from)).collect();
        (all.into_iter().filter(|v| v["body"].is_object()).map(|mut v| v["body"].take()).collect(), refused)
    }
}

/// A finished reply: the thinking, the text, the tokens in and out, and how it ended.
struct Reply {
    thought: String,
    text: String,
    usage: (u64, u64),
    end: Result<(), String>,
}

fn reply(p: ModelProfile, messages: Vec<Value>, s: Sampling) -> Reply {
    let stream = api::stream_reply(p, messages, s, Repaint::default());
    let mut r = Reply { thought: String::new(), text: String::new(), usage: (0, 0), end: Ok(()) };
    loop {
        match stream.rx.recv_timeout(Duration::from_secs(20)).expect("the reply ends") {
            Event::Reasoning(t) => r.thought.push_str(&t),
            Event::Content(t) => r.text.push_str(&t),
            Event::Usage { prompt, completion } => r.usage = (prompt, completion),
            Event::Speed(_) => {}
            Event::Done(end) => {
                r.end = end;
                return r;
            }
        }
    }
}

fn user(text: &str) -> Vec<Value> {
    vec![json!({"role": "user", "content": text})]
}

/// The user's own settings from the local model, all of them away from their defaults.
fn sampling(e: Effort) -> Sampling {
    let mut s = Sampling::from_settings(&Settings::default());
    (s.temperature, s.top_p, s.min_p, s.repeat_penalty, s.seed) = (0.7, 0.9, 0.05, 1.1, Some(7));
    (s.thinking, s.effort) = (e.thinks(), e);
    s
}

/// Every model of the table, at every level, with settings the local model takes and the
/// companies refuse, a system prompt, an earlier exchange and a picture.
#[test]
fn every_model_takes_every_level() {
    let fake = Fake::start("levels");
    let picture = json!([{"type": "text", "text": "What is this?"}, {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,/9j/4AAQ"}}]);
    let one = |v: Vendor, m: llm_panel_engine::vendor::Model| {
        let mut tried = 0;
        let p = fake.profile(v, &m.id, "good-key-1");
        for e in Effort::ALL {
            let mut msgs = vec![
                json!({"role": "system", "content": "Be brief."}),
                json!({"role": "user", "content": "Hello"}),
                json!({"role": "assistant", "content": "Hi."}),
            ];
            msgs.push(json!({"role": "user", "content": if m.pictures { picture.clone() } else { json!("And now?") }}));
            let r = reply(p.clone(), msgs, sampling(e));
            // the stand-ins know the documentation's models, not all of the table's
            if r.end.as_ref().is_err_and(|e| e.contains("has no model called")) {
                continue;
            }
            assert_eq!(r.end, Ok(()), "{} at {e:?}", m.id);
            assert!(!r.text.is_empty() && r.usage.0 > 0 && r.usage.1 > 0, "{} at {e:?}: {:?}", m.id, r.usage);
            assert_eq!(!r.thought.trim().is_empty(), m.level(e).is_some_and(Effort::thinks), "{} at {e:?} thought {:?}", m.id, r.thought);
            tried += 1;
        }
        tried
    };
    let one = &one;
    let tried: usize = std::thread::scope(|s| {
        let all: Vec<_> = COMPANIES.into_iter().flat_map(|v| v.models().into_iter().map(move |m| (v, m))).collect();
        let runs: Vec<_> = all.into_iter().map(|(v, m)| s.spawn(move || one(v, m))).collect();
        runs.into_iter().map(|r| r.join().unwrap()).sum()
    });
    assert!(tried >= 80, "{tried}");
    let (bodies, _) = fake.seen();
    assert!(bodies.iter().all(|b| b.get("min_p").is_none() && b.get("repeat_penalty").is_none() && b.get("chat_template_kwargs").is_none()));
    // Anthropic's cache is asked for, and OpenAI keeps nothing
    let of = |w: &str| bodies.iter().filter(|b| b["model"].as_str().is_some_and(|m| m.starts_with(w))).cloned().collect::<Vec<_>>();
    assert!(of("claude").iter().all(|b| b["cache_control"]["type"] == "ephemeral" && b["max_tokens"].is_u64()));
    assert!(of("gpt").iter().all(|b| b["store"] == false));
}

#[test]
fn titles_facts_and_summaries_work_on_each() {
    let fake = Fake::start("short");
    for (v, m) in [(Vendor::Anthropic, "claude-opus-5-6"), (Vendor::Anthropic, "claude-haiku-4-5"), (Vendor::OpenAI, "gpt-6.1-sol"), (Vendor::DeepSeek, "deepseek-flash")] {
        let p = fake.profile(v, m, "good-key-1");
        let off = || Arc::new(AtomicBool::new(false));
        let wait = Duration::from_secs(20);
        let (_, title) = api::generate_title(p.clone(), "c".into(), "Hello".into(), "Hi".into(), Repaint::default()).recv_timeout(wait).unwrap();
        assert!(title.is_ok_and(|t| !t.is_empty()), "{m}");
        assert!(api::one_line_fact(p.clone(), "I like tea".into(), true, off(), Repaint::default()).recv_timeout(wait).unwrap().is_ok(), "{m}");
        // a chat to compact ends with the model's reply
        let mut chat = user("Hello");
        chat.push(json!({"role": "assistant", "content": "Hi."}));
        let (text, tokens) = api::compact(p, chat.into(), off(), Repaint::default()).recv_timeout(wait).unwrap().unwrap();
        assert!(!text.is_empty() && tokens > 0, "{m}");
    }
    assert_eq!(fake.seen().1, Vec::<String>::new());
}

#[test]
fn check_says_what_is_wrong() {
    let fake = Fake::start("check");
    for v in COMPANIES {
        let model = v.models()[0].id.clone();
        let at = |m: &str, k: &str| check(&fake.profile(v, m, k));
        assert!(at(&model, "good-key-1").is_ok_and(|s| s.contains(v.name())), "{v:?} {:?}", at(&model, "good-key-1"));
        for (m, key, want) in [
            (model.as_str(), "sk-secret-wrong", Trouble::Key),
            (&model, "", Trouble::Key),
            (&model, "sk-secret-nocredit", Trouble::Credit),
            (&model, "sk-secret-limited", Trouble::Busy),
            (&model, "sk-secret-busy", Trouble::Busy),
            ("no-such-model", "good-key-1", Trouble::Model),
        ] {
            let (kind, said) = at(m, key).unwrap_err();
            assert_eq!(kind, want, "{v:?} {m} {key}: {said}");
            assert!(!said.contains("sk-secret") && said.contains(v.name()), "{said}");
            // a reply says the same
            let r = reply(fake.profile(v, m, key), user("Hello"), sampling(Effort::High));
            assert!(r.end.as_ref().is_err_and(|e| !e.contains("sk-secret") && e.contains(v.name())), "{:?}", r.end);
        }
        // nothing listens there
        let mut p = fake.profile(v, &model, "good-key-1");
        p.base_url = "http://127.0.0.1:9".into();
        assert_eq!(check(&p).unwrap_err().0, Trouble::Network);
        assert!(reply(p, user("Hello"), sampling(Effort::High)).end.is_err_and(|e| e.contains("internet connection")));
    }
}

/// A key goes to its company only: an answer that sends the request elsewhere isn't followed.
#[test]
fn a_key_never_follows_a_redirect() {
    use std::io::{Read, Write};
    let elsewhere = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    elsewhere.set_nonblocking(true).unwrap();
    let to = elsewhere.local_addr().unwrap();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
            let mut buf = [0u8; 65536];
            while s.read(&mut buf).is_ok_and(|n| n > 0) {}
            let _ = write!(s, "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{to}/v1/messages\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });
    for v in COMPANIES {
        let p = ModelProfile { is_remote: true, vendor: v, model: v.models()[0].id.clone(), base_url: format!("http://127.0.0.1:{port}"), api_key: "sk-secret".into(), ..Default::default() };
        assert!(check(&p).is_err() && list(&p).is_err());
        assert!(reply(p, user("Hello"), sampling(Effort::High)).end.is_err());
    }
    assert!(elsewhere.accept().is_err(), "the request went on to the other address");
}

#[test]
fn lists_hold_the_models_that_chat() {
    let fake = Fake::start("lists");
    // (Anthropic's comes in two pages)
    let claude = list(&fake.profile(Vendor::Anthropic, "", "good-key-1")).unwrap();
    assert!(claude.len() > 10, "{}", claude.len());
    let nova = claude.iter().find(|m| m.id == "claude-nova-6").expect("the second page's last");
    assert_eq!((nova.name.as_str(), nova.context, nova.max_out, nova.think, nova.pictures), ("Claude Nova 6", 1_000_000, 128_000, Think::Adaptive, true));
    assert_eq!(nova.levels, [Effort::Low, Effort::High, Effort::Max]);
    // picked from the list, it works as the list says
    let mut p = fake.profile(Vendor::Anthropic, "claude-nova-6", "good-key-1");
    p.listed = Some(nova.clone());
    assert_eq!(reply(p.clone(), user("Hello"), sampling(Effort::Max)).end, Ok(()));
    assert!(check(&p).is_ok());

    let gpt: Vec<String> = list(&fake.profile(Vendor::OpenAI, "", "good-key-1")).unwrap().into_iter().map(|m| m.id).collect();
    assert!(gpt.contains(&"gpt-7-nova".to_string()) && gpt.contains(&"o3".to_string()), "{gpt:?}");
    assert!(gpt.iter().all(|m| !["image", "embedding", "whisper", "tts", "realtime"].iter().any(|w| m.contains(w))), "{gpt:?}");
    assert!(!list(&fake.profile(Vendor::DeepSeek, "", "good-key-1")).unwrap().is_empty());
    for v in COMPANIES {
        assert_eq!(list(&fake.profile(v, "", "sk-secret-wrong")).unwrap_err().0, Trouble::Key);
    }
}

#[test]
fn a_broken_or_refused_reply_is_an_error() {
    let fake = Fake::start("broken");
    for v in COMPANIES {
        let p = fake.profile(v, &v.models()[0].id, "good-key-1");
        let r = reply(p.clone(), user("[[drop]] hello"), sampling(Effort::High));
        assert!(r.end.as_ref().is_err_and(|e| e.contains("connection lost")), "{v:?} {:?}", r.end);
        assert!(reply(p, user("[[fail]]"), sampling(Effort::High)).end.is_err_and(|e| e.contains(v.name())));
    }
    let p = fake.profile(Vendor::Anthropic, "claude-opus-5-6", "good-key-1");
    assert!(reply(p, user("[[refused]]"), sampling(Effort::High)).end.is_err_and(|e| e.contains("declined")));
    // a picture for a model that can't see
    if let Some((v, m)) = COMPANIES.into_iter().find_map(|v| v.models().into_iter().find(|m| !m.pictures).map(|m| (v, m))) {
        let msg = vec![json!({"role": "user", "content": [{"type": "image_url", "image_url": {"url": "data:image/png;base64,AA"}}]})];
        assert!(reply(fake.profile(v, &m.id, "good-key-1"), msg, sampling(Effort::High)).end.is_err_and(|e| e.contains("pictures")));
    }
}

/// A server on a port of its own that answers each request with the next of `answers`, in the pieces
/// given (the last one from then on), and closes. Keeps the requests' bodies.
fn raw(kind: &'static str, answers: Vec<Vec<Vec<u8>>>) -> (u16, Arc<Mutex<Vec<Value>>>) {
    use std::io::{BufRead, BufReader, Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(vec![]));
    let bodies = asked.clone();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            let _ = r.read_exact(&mut body);
            let n = {
                let mut b = bodies.lock().unwrap();
                b.push(serde_json::from_slice(&body).unwrap_or_default());
                b.len() - 1
            };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nConnection: close\r\n\r\n");
            for p in &answers[n.min(answers.len() - 1)] {
                let _ = s.write_all(p).and_then(|()| s.flush());
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    });
    (port, asked)
}

fn at(v: Vendor, port: u16) -> ModelProfile {
    if v == Vendor::Other {
        return ModelProfile { is_remote: true, model: "m".into(), base_url: format!("http://127.0.0.1:{port}/v1"), ..Default::default() };
    }
    ModelProfile { id: "t".into(), is_remote: true, vendor: v, model: v.models()[0].id.clone(), base_url: format!("http://127.0.0.1:{port}"), api_key: "k".into(), ..Default::default() }
}

fn streamed(v: Vendor, sse: &str) -> Reply {
    reply(at(v, raw("text/event-stream", vec![vec![sse.as_bytes().to_vec()]]).0), user("hi"), sampling(Effort::High))
}

/// Pings, comments, CRLF, unknown events, letters cut in two by the network, no newline at the end.
#[test]
fn awkward_streams_read_whole() {
    let a = "event: message_start\r\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5}}}\r\n\r\n: hi\r\nevent: ping\r\ndata: {\"type\":\"ping\"}\r\n\r\ndata: {\"type\":\"new_thing\",\"x\":1}\r\n\r\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Grüße 😀 日本\"}}\r\n\r\ndata:{\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":7}}";
    let o = "event: response.created\ndata: {\"type\":\"response.created\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"Grüße 😀 日本\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":5,\"output_tokens\":7}}}";
    for (v, s) in [(Vendor::Anthropic, a), (Vendor::OpenAI, o)] {
        let r = reply(at(v, raw("text/event-stream", vec![s.as_bytes().chunks(3).map(<[u8]>::to_vec).collect()]).0), user("hi"), sampling(Effort::High));
        assert_eq!((r.text.as_str(), r.usage, r.end), ("Grüße 😀 日本", (5, 7), Ok(())), "{v:?}");
    }
}

/// A reply that ended at a length limit keeps its text and its counts, and says it isn't whole.
#[test]
fn a_reply_cut_at_its_limit_says_so() {
    let a = r#"data: {"type":"message_start","message":{"usage":{"input_tokens":5}}}

data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"Half"}}

data: {"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{"output_tokens":7}}

"#;
    let o = r#"data: {"type":"response.output_text.delta","delta":"Half"}

data: {"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":5,"output_tokens":7}}}

"#;
    let d = r#"data: {"choices":[{"delta":{"content":"Half"},"finish_reason":null}]}

data: {"choices":[{"delta":{},"finish_reason":"length"}]}

data: {"choices":[],"usage":{"prompt_tokens":5,"completion_tokens":7}}

data: [DONE]

"#;
    for (v, s) in [(Vendor::Anthropic, a), (Vendor::OpenAI, o), (Vendor::DeepSeek, d), (Vendor::Other, d)] {
        let r = streamed(v, s);
        assert_eq!((r.text.as_str(), r.usage), ("Half", (5, 7)), "{v:?}");
        assert!(r.end.as_ref().is_err_and(|e| e.contains("length limit")), "{v:?}: {:?}", r.end);
    }
}

/// The thinking isn't sent back with the next message, so the context meter doesn't count it.
/// OpenAI says how much it was; Anthropic doesn't, and shows only a summary of it.
#[test]
fn thinking_isnt_counted() {
    let o = r#"data: {"type":"response.output_text.delta","delta":"yes!"}

data: {"type":"response.completed","response":{"usage":{"input_tokens":1000,"output_tokens":40100,"output_tokens_details":{"reasoning_tokens":40000}}}}

"#;
    assert_eq!(streamed(Vendor::OpenAI, o).usage, (1000, 100));
    let answer = "word ".repeat(60);
    let a = |thinks: &str| format!(r#"data: {{"type":"message_start","message":{{"usage":{{"input_tokens":1000}}}}}}

{thinks}data: {{"type":"content_block_delta","delta":{{"type":"text_delta","text":"{answer}"}}}}

data: {{"type":"message_delta","delta":{{"stop_reason":"end_turn"}},"usage":{{"output_tokens":40100}}}}

"#);
    let shown = "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Hm.\"}}\n\n";
    let hidden = "data: {\"type\":\"content_block_start\",\"content_block\":{\"type\":\"redacted_thinking\",\"data\":\"x\"}}\n\n";
    for thinks in [shown, hidden] {
        let (p, n) = streamed(Vendor::Anthropic, &a(thinks)).usage;
        assert!(p == 1000 && (50..=150).contains(&n), "{n}");
    }
    // without thinking the count is the answer's own
    assert_eq!(streamed(Vendor::Anthropic, &a("")).usage, (1000, 40100));
}

/// A summary cut by its own limit isn't the whole conversation: it never passes for one. It's asked
/// for once more.
#[test]
fn a_summary_cut_short_isnt_taken_for_whole() {
    let a = |end: &str| format!(r#"{{"type":"message","content":[{{"type":"text","text":"1. The user wants"}}],"stop_reason":"{end}","usage":{{"output_tokens":4096}}}}"#);
    let o = |end: &str| {
        let (status, why) = if end == "stop" { ("completed", "null".to_string()) } else { ("incomplete", format!(r#"{{"reason":"{end}"}}"#)) };
        format!(r#"{{"status":"{status}","incomplete_details":{why},"output":[{{"type":"message","content":[{{"type":"output_text","text":"1. The user wants"}}]}}],"usage":{{"output_tokens":4096}}}}"#)
    };
    let d = |end: &str| format!(r#"{{"choices":[{{"message":{{"content":"1. The user wants"}},"finish_reason":"{end}"}}],"usage":{{"completion_tokens":4096}}}}"#);
    for (v, cut, whole, refused) in [
        (Vendor::Anthropic, a("max_tokens"), a("end_turn"), a("refusal")),
        (Vendor::OpenAI, o("max_output_tokens"), o("stop"), o("content_filter")),
        (Vendor::DeepSeek, d("length"), d("stop"), d("content_filter")),
        (Vendor::Other, d("length"), d("stop"), d("content_filter")),
    ] {
        let run = |answers: Vec<&String>| {
            let (port, asked) = raw("application/json", answers.into_iter().map(|s| vec![s.as_bytes().to_vec()]).collect());
            let r = api::compact(at(v, port), user("hi").into(), Arc::new(AtomicBool::new(false)), Repaint::default()).recv_timeout(Duration::from_secs(20)).unwrap();
            (r, asked.lock().unwrap().len())
        };
        let (r, n) = run(vec![&cut]);
        assert!(r.as_ref().is_err_and(|e| e.contains("cut off")) && n == 2, "{v:?}: {r:?} after {n}");
        let (r, n) = run(vec![&cut, &whole]);
        assert!(r.is_ok_and(|(t, _)| t == "1. The user wants") && n == 2, "{v:?}");
        let (r, n) = run(vec![&refused, &whole]);
        assert!(r.is_err() && n == 1, "{v:?}: {r:?} after {n}");
    }
}

/// What a company's prompt cache goes by, apart from the messages: Anthropic's page lists the
/// thinking settings and the effort beside the system prompt and tools, OpenAI's the effort.
/// DeepSeek's says nothing of its thinking, so that has to stay too.
const KEYED: [&str; 9] = ["model", "system", "instructions", "tools", "thinking", "output_config", "reasoning", "reasoning_effort", "cache_control"];

/// A request's conversation, whichever protocol it is in.
fn turns(b: &Value) -> &Vec<Value> {
    b["messages"].as_array().or(b["input"].as_array()).unwrap()
}

/// `next` starts with everything the cache kept of `before`.
fn goes_on(before: &Value, next: &Value, what: &str) {
    for k in KEYED {
        assert_eq!(before[k], next[k], "{what}: {k}");
    }
    let (b, n) = (turns(before), turns(next));
    assert!(n.len() > b.len() && n[..b.len()] == b[..], "{what}: the messages before it changed");
}

/// Compacting a long chat costs about what its next message would, not the whole chat again: the
/// summary's request is the last reply's with more at its end, at every level, and so is the second
/// try's after a summary that was cut. After it the chat goes on from the summary the same way.
#[test]
fn a_summary_is_asked_for_as_the_reply_before_it_was() {
    let models = [
        (Vendor::Anthropic, "claude-opus-5-6"),
        (Vendor::Anthropic, "claude-sonnet-5"),
        (Vendor::Anthropic, "claude-opus-4-6"),
        (Vendor::Anthropic, "claude-haiku-4-5"),
        (Vendor::OpenAI, "gpt-6.1-terra"),
        (Vendor::DeepSeek, "deepseek-flash"),
    ];
    std::thread::scope(|s| {
        for (v, model) in models {
            s.spawn(move || summary_after_a_reply(v, model));
        }
    });
}

fn summary_after_a_reply(v: Vendor, model: &str) {
    let fake = Fake::start(&format!("cache-{model}"));
    let wait = Duration::from_secs(20);
    let off = || Arc::new(AtomicBool::new(false));
    let msg = |role: &str, text: &str| Message { role: role.into(), content: text.into(), ..Default::default() };
    for e in Effort::ALL {
        let what = format!("{model} at {e:?}");
        let p = fake.profile(v, model, "good-key-1");
        let mut s = Settings { system: "You help.".into(), think_effort: e, thinking: e.thinks(), ..Default::default() };
        s.profiles = vec![p.clone()];
        s.active_profile = 0;
        let mut chat = Chat { messages: vec![msg("user", "one"), msg("assistant", "1"), msg("user", "two")], ..Default::default() };
        let note = Some("Memory: likes tea");
        let send = |s: &Settings, chat: &Chat| {
            let from = chat.compact.as_ref().map_or(0, |c| c.upto);
            let msgs = api::api_messages(s, chat, &chat.messages[from..], note);
            let sampling = Sampling::from_settings(s);
            let asked = api::Asked::new(s.profile(), chat, &msgs, &sampling);
            assert_eq!(reply(s.profile().clone(), msgs, sampling).end, Ok(()), "{what}");
            asked
        };
        let asked = send(&s, &chat);
        chat.messages.push(msg("assistant", "2"));
        // the level picked since is for the next message
        s.think_effort = if e == Effort::Low { Effort::High } else { Effort::Low };
        s.thinking = true;
        let ask = || api::summary_ask(&s, &chat, &chat.messages, note, Some(&asked));
        let (summary, _) = api::compact(p.clone(), ask(), off(), Repaint::default()).recv_timeout(wait).unwrap().unwrap();
        let (b, refused) = fake.seen();
        assert!(refused.is_empty(), "{what}: {refused:?}");
        let (first, sum) = (&b[b.len() - 2], &b[b.len() - 1]);
        goes_on(first, sum, &what);
        assert_eq!(turns(sum).len(), turns(first).len() + 2, "{what}: the answer and the question for the summary");

        // cut, then whole
        let cut = match v {
            Vendor::Anthropic => r#"{"type":"message","content":[{"type":"text","text":"1. The"}],"stop_reason":"max_tokens"}"#,
            Vendor::OpenAI => r#"{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"output":[{"type":"message","content":[{"type":"output_text","text":"1. The"}]}]}"#,
            _ => r#"{"choices":[{"message":{"content":"1. The"},"finish_reason":"length"}]}"#,
        };
        let (port, took) = raw("application/json", vec![vec![cut.as_bytes().to_vec()]]);
        let at = ModelProfile { base_url: format!("http://127.0.0.1:{port}"), ..p.clone() };
        assert!(api::compact(at, ask(), off(), Repaint::default()).recv_timeout(wait).unwrap().is_err());
        let tries = took.lock().unwrap().clone();
        assert_eq!(tries.len(), 2);
        for t in &tries {
            goes_on(first, t, &what);
        }
        let n = turns(&tries[0]).len();
        assert!(turns(&tries[1]).len() == n && turns(&tries[1])[..n - 1] == turns(&tries[0])[..n - 1], "{what}: only the question differs");

        // the messages after it start a prompt of their own, and the second reads the first's
        chat.compact = Some(llm_panel_engine::store::Compact { upto: chat.messages.len(), summary });
        chat.messages.push(msg("user", "three"));
        send(&s, &chat);
        chat.messages.extend([msg("assistant", "3"), msg("user", "four")]);
        send(&s, &chat);
        let (b, _) = fake.seen();
        goes_on(&b[b.len() - 2], &b[b.len() - 1], &format!("{what}, after the summary"));
    }
}
