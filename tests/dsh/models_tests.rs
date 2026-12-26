//! The Code screen's dsh with models from Anthropic, OpenAI and DeepSeek beside the local one:
//! `fake_llm.py` stands in for the local server (127.0.0.1:18080) and `fake_vendors.py` for the
//! companies (127.0.0.1:18081), each writing down every request it gets. Part of `dsh_engine.rs`.
use crate::backend::{Agent, said, start_with, tool_dones};
use crate::{enabled, profile, scope_mode, wait};
use llm_panel_engine::agent::{ApprovalMode, Cmd, Ev, PermissionDecision, QuestionKind, StopReason};
use llm_panel_engine::code_models::LocalServer;
use llm_panel_engine::code_state::{CodeState, Env, Item, Out};
use llm_panel_engine::dsh::run::Config;
use llm_panel_engine::dsh::watch::Engine;
use llm_panel_engine::plan;
use llm_panel_engine::server::Status;
use llm_panel_engine::store::{ModelProfile, Settings};
use llm_panel_engine::vendor::Vendor;
use serde_json::Value;

const KEY: &str = "sk-test-secret-good";
/// The local model's context: dsh's own instructions and tools take about 50,000 tokens of it.
const LOCAL_CTX: u64 = 131_072;

pub fn on(test: &str) -> bool {
    if enabled(test) && scope_mode() {
        eprintln!("{test}: left out (in the jail only)");
        return false;
    }
    enabled(test)
}

fn company(id: &str, vendor: Vendor, model: &str, key: &str) -> ModelProfile {
    let path = match vendor {
        Vendor::OpenAI => "/openai/v1",
        Vendor::DeepSeek => "/deepseek",
        _ => "",
    };
    ModelProfile {
        id: id.into(),
        name: format!("{} {model}", vendor.name()),
        is_remote: true,
        vendor,
        model: model.into(),
        base_url: format!("http://127.0.0.1:18081{path}"),
        api_key: key.into(),
        ..Default::default()
    }
}

/// The models every test has: the local one, and one or two of each company.
fn profiles() -> Vec<ModelProfile> {
    vec![
        ModelProfile { id: "local".into(), ..profile() },
        company("claude", Vendor::Anthropic, "claude-opus-5-6", KEY),
        company("haiku45", Vendor::Anthropic, "claude-haiku-4-5", KEY),
        company("gpt", Vendor::OpenAI, "gpt-6.1-terra", KEY),
        company("deepseek", Vendor::DeepSeek, "deepseek-flash", KEY),
    ]
}

/// dsh with those models, their keys in LocalLM's own file, as `Setup::for_panel` starts it.
pub fn models(cfg: &mut Config) {
    let s = Settings { profiles: profiles(), ..Settings::load() };
    s.save().expect("saved");
    let refs: Vec<&ModelProfile> = s.profiles.iter().collect();
    let new = Config::for_profiles(&refs, LOCAL_CTX);
    (cfg.patches, cfg.routes, cfg.env) = (new.patches, new.routes, new.env);
}

fn agent(name: &str, plan: &str, build: &str) -> Agent {
    let mut a = start_with(name, |_| {}, false, models);
    a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
    pick(&a, plan, build);
    a
}

pub fn pick(a: &Agent, plan: &str, build: &str) {
    a.send(Cmd::SetModels { plan: Some(plan.into()), build: Some(build.into()), chosen: true });
}

/// A server's log since line `from`: the model requests, or the refusals.
fn log(var: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(std::env::var(var).unwrap()).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

pub fn here() -> Vec<Value> {
    log("LLM_PANEL_DSH_LLM_LOG").into_iter().filter(|v| v["method"] == "POST").collect()
}

pub fn away() -> Vec<Value> {
    log("LLM_PANEL_DSH_VENDOR_LOG").into_iter().filter(|v| v["method"] == "POST" || v.get("refused").is_some()).collect()
}

fn refused(from: usize) -> Vec<String> {
    away()[from..].iter().filter_map(|v| v["refused"].as_str().map(str::to_string)).collect()
}

/// Plan, the plan's card, Build it in Turbo, and the rest of the same turn. Returns how many
/// requests each side had got when the user approved.
fn plan_then_build(a: &mut Agent, sid: &str, words: &str) -> (usize, usize) {
    let from = a.evs.len();
    a.say_to(sid, words);
    let mine = sid.to_string();
    // (a subagent's end gives the session before a turn of its own)
    let Ev::Question { request_id, kind, .. } = a.until(120, move |e| match e {
        Ev::TurnDone { session_id, .. } => *session_id == mine,
        e => matches!(e, Ev::Question { .. } | Ev::Error { .. }),
    }) else {
        panic!("no plan: {:?} {:?}", a.since(from).last(), refused(0))
    };
    assert_eq!(kind, QuestionKind::Plan);
    // the title's request may still be on its way
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let at = (here().len(), away().len());
    a.send(Cmd::SetApprovalMode { session_id: sid.into(), mode: ApprovalMode::Turbo });
    a.send(Cmd::AnswerQuestion { session_id: sid.into(), request_id, answer: plan::approved(ApprovalMode::Turbo) });
    let done = a.turn_done(sid, 120);
    if let Some(Ev::TurnStopped { message, .. }) = a.since(from).iter().find(|e| matches!(e, Ev::TurnStopped { session_id, .. } if session_id == sid)) {
        panic!("the build stopped: {message}; refused: {:?}", refused(0));
    }
    let turns = a.since(from).iter().filter(|e| matches!(e, Ev::TurnDone { session_id, .. } if session_id == sid)).count();
    assert_eq!(turns, 1, "the build ran in a turn of its own");
    assert!(said(a.since(from)).contains("Built what the plan says"), "{done:?} {} {:?}", said(a.since(from)), refused(0));
    at
}

/// The switch itself: Claude plans, the local model builds, in one turn; the subagent and the title
/// go with the mode; back in Plan, Claude again.
#[test]
fn claude_plans_and_the_local_model_builds_in_the_same_turn() {
    if !on("claude_plans_and_the_local_model_builds_in_the_same_turn") {
        return;
    }
    let mut a = agent("models-switch", "claude", "local");
    let (h0, w0) = (here().len(), away().len());
    let sid = a.session(ApprovalMode::Plan);
    let (h1, w1) = plan_then_build(&mut a, &sid, "Please run scenario:planbuild");
    assert_eq!(h1, h0, "the local model got a request while planning");
    assert!(w1 - w0 >= 3, "the plan's two steps and the title: {}", w1 - w0);
    assert_eq!(away().len(), w1, "a company got a request while the local model built: {:?}", away().last());
    let mine = here()[h1..].to_vec();
    assert!(mine.len() >= 5, "the build's steps and its subagent: {}", mine.len());
    assert!(mine.iter().any(|r| r["body"].to_string().contains("Reply with one short line")), "no subagent");
    // it knows what was planned, and got no other model's thinking
    let first = mine[0]["body"].to_string();
    assert!(first.contains("exit_plan_mode") && !first.contains("anthropic:"), "{first}");
    assert_eq!(std::fs::read_to_string(a.project.join("built.txt")).unwrap(), "built\n");
    assert_eq!(refused(w0), Vec::<String>::new());

    // planning again: Claude, which takes the local model's part of the conversation
    a.send(Cmd::SetApprovalMode { session_id: sid.clone(), mode: ApprovalMode::Plan });
    let (h2, w2) = plan_then_build(&mut a, &sid, "Please run scenario:planbuild once more");
    assert_eq!(h2, here().len() - (here().len() - h2));
    assert!(w2 > w1 && here()[h1 + mine.len()..h2].is_empty(), "Plan went to the local model");
    assert_eq!(away().len(), w2);
    assert_eq!(refused(w0), Vec::<String>::new());
    // caching as dsh does it, and the key from the file
    let req = away()[w0..].iter().find(|r| r["step"] == 1).cloned().unwrap();
    assert!(req["cache_marks"].as_u64().unwrap() >= 1 && req["key"] == "good", "{req}");
    assert_eq!(req["body"]["thinking"]["type"], "adaptive");
    a.eng.send(Cmd::DetachSession { session_id: sid });
}

/// Every other pair: no company's request is broken by what another model wrote.
#[test]
fn each_model_takes_over_from_each() {
    if !on("each_model_takes_over_from_each") {
        return;
    }
    let mut a = agent("models-pairs", "claude", "gpt");
    let w0 = away().len();
    for (p, b) in [("claude", "gpt"), ("gpt", "deepseek"), ("deepseek", "claude"), ("local", "claude"), ("gpt", "haiku45"), ("haiku45", "deepseek"), ("deepseek", "gpt")] {
        pick(&a, p, b);
        let sid = a.session(ApprovalMode::Plan);
        plan_then_build(&mut a, &sid, "Please run scenario:planbuild");
        a.send(Cmd::SetApprovalMode { session_id: sid.clone(), mode: ApprovalMode::Plan });
        plan_then_build(&mut a, &sid, "Please run scenario:planbuild once more");
        assert_eq!(refused(w0), Vec::<String>::new(), "{p} then {b}");
    }
}

/// Think: the levels each model has reach it as it names them; one it lacks gives way to the nearest.
#[test]
fn think_levels_are_the_models_own() {
    if !on("think_levels_are_the_models_own") {
        return;
    }
    let mut a = agent("models-think", "local", "claude");
    let w0 = away().len();
    for (p, at, want) in [
        ("claude", "/output_config/effort", ["low", "low", "high", "max"]),
        ("gpt", "/reasoning/effort", ["none", "low", "high", "max"]),
        ("deepseek", "/thinking/type", ["disabled", "enabled", "enabled", "enabled"]),
        ("haiku45", "/thinking/type", ["disabled", "enabled", "enabled", "enabled"]),
    ] {
        pick(&a, "local", p);
        let sid = a.session(ApprovalMode::Ask);
        for (level, want) in ["none", "low", "high", "max"].into_iter().zip(want) {
            let from = away().len();
            a.send(Cmd::SetReasoningEffort { session_id: sid.clone(), effort: level.into() });
            a.say_to(&sid, "Hello there");
            a.turn_done(&sid, 60);
            let new = away()[from..].to_vec();
            let r = new.iter().find(|r| r["body"].to_string().contains("exit_plan_mode") || r["body"].to_string().contains("web_fetch")).unwrap_or_else(|| panic!("{p} {level}: {new:?}"));
            // GPT-6 takes a change of level as an item of the conversation
            let update = r["body"]["input"].as_array().and_then(|i| i.iter().rev().find(|x| x["type"] == "configuration_update"));
            let got = update.unwrap_or(&r["body"]).pointer(at).and_then(Value::as_str);
            assert_eq!(got, Some(want), "{p} {level}: {:?} {:?} {:?}", r["body"]["thinking"], r["body"]["output_config"], r["body"]["reasoning"]);
        }
    }
    assert_eq!(refused(w0), Vec::<String>::new());
}

/// What was read while planning is too long for the build model: the model that planned shortens
/// it before the switch, and the screen says so.
#[test]
fn a_long_plan_is_shortened_before_the_switch() {
    if !on("a_long_plan_is_shortened_before_the_switch") {
        return;
    }
    let mut a = agent("models-long", "claude", "local");
    let sid = a.session(ApprovalMode::Plan);
    let long = "The quick brown fox jumps over the lazy dog, again and again. ".repeat(900);
    let from = a.evs.len();
    for part in 1..=9 {
        a.say_to(&sid, &format!("Notes, part {part}: {long}"));
        a.turn_done(&sid, 60);
    }
    a.say_to(&sid, "Please run scenario:planbuild");
    let Ev::Question { request_id, .. } = a.until(120, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
    let (h, w) = (here().len(), away().len());
    a.send(Cmd::SetApprovalMode { session_id: sid.clone(), mode: ApprovalMode::Turbo });
    a.send(Cmd::AnswerQuestion { session_id: sid.clone(), request_id, answer: plan::approved(ApprovalMode::Turbo) });
    let done = a.turn_done(&sid, 120);
    let why = a.since(from).iter().find_map(|e| if let Ev::TurnStopped { message, .. } = e { Some(message.clone()) } else { None });
    assert!(matches!(done, Ev::TurnDone { success: Some(true), .. }), "{why:?} {:?}", refused(0));
    let note = a.since(from).iter().find_map(|e| if let Ev::ModelNote { text, .. } = e { Some(text.clone()) } else { None });
    assert!(note.as_deref().is_some_and(|n| n.contains("too long for Scripted (131,072 tokens)") && n.contains("claude-opus-5-6 is summarizing")), "{note:?}");
    assert_eq!(away().len(), w + 1, "one summary, nothing else");
    let first = here()[h]["body"].to_string();
    assert!(first.len() < LOCAL_CTX as usize * 4 && first.contains("SUMMARY OF THE NOTES"), "{} bytes", first.len());
}

/// In Build on the local model a subagent can't be sent to a company, whatever the model asks for.
#[test]
fn nothing_goes_to_a_company_while_the_local_model_builds() {
    if !on("nothing_goes_to_a_company_while_the_local_model_builds") {
        return;
    }
    let mut a = agent("models-local", "claude", "local");
    let w = away().len();
    let sid = a.session(ApprovalMode::Turbo);
    let from = a.evs.len();
    a.say_to(&sid, "Please run scenario:delegateto provider anthropic model claude-opus-5-6");
    a.turn_done(&sid, 90);
    a.say_to(&sid, "Please run scenario:delegate");
    a.turn_done(&sid, 90);
    a.send(Cmd::Compact { session_id: sid.clone() });
    a.until(60, |e| matches!(e, Ev::Compacted { .. }));
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert_eq!(away().len(), w, "{:?}", away().last());
    assert!(!tool_dones(a.since(from)).is_empty());
}

/// A model that fails says so, and no other takes its place.
#[test]
fn a_failing_model_is_told_and_not_replaced() {
    if !on("a_failing_model_is_told_and_not_replaced") {
        return;
    }
    let mut a = start_with("models-fail", |_| {}, false, |cfg| {
        let mut ps = profiles();
        ps[1].api_key = "sk-test-wrong".into();
        ps[3].api_key = "sk-test-nocredit".into();
        let s = Settings { profiles: ps, ..Settings::load() };
        s.save().expect("saved");
        let refs: Vec<&ModelProfile> = s.profiles.iter().collect();
        let new = Config::for_profiles(&refs, LOCAL_CTX);
        (cfg.patches, cfg.routes, cfg.env) = (new.patches, new.routes, new.env);
    });
    a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
    let h = here().len();
    for (p, what) in [("claude", "invalid x-api-key"), ("gpt", "exceeded your current quota")] {
        pick(&a, p, "local");
        let sid = a.session(ApprovalMode::Plan);
        a.say_to(&sid, "Hello there");
        let Ev::TurnStopped { reason, message, .. } = a.until(120, |e| matches!(e, Ev::TurnStopped { .. })) else { unreachable!() };
        assert_eq!(reason, StopReason::Failure);
        assert!(message.contains(what), "{message}");
        assert!(!message.contains("sk-test-wrong"), "{message}");
    }
    assert_eq!(here().len(), h, "the local model took over");
}

/// The keys: in no environment the agent can see, and their file is refused in every mode.
#[test]
fn the_agent_never_finds_the_keys() {
    if !on("the_agent_never_finds_the_keys") {
        return;
    }
    let mut a = agent("models-keys", "claude", "claude");
    let file = llm_panel_engine::keys::path();
    assert!(std::fs::read_to_string(&file).unwrap().contains(KEY));
    let from = here().len() + away().len();
    let sid = a.session(ApprovalMode::Turbo);
    a.say_to(&sid, "Please run scenario:env");
    a.turn_done(&sid, 90);
    let seen: Vec<String> = away().iter().map(|r| r["body"].to_string()).collect();
    let last = seen.iter().rev().find(|b| b.contains("END-TERM")).expect("the environments were shown");
    assert!(last.contains("END-ENV") && last.contains("END-PROC") && last.contains("PATH="), "{}", &last[last.len().saturating_sub(3000)..]);
    assert!(!last.contains(KEY) && !last.contains("sk-test"), "a key in an environment");
    assert!(from < here().len() + away().len());
    for mode in ApprovalMode::ALL {
        let sid = a.session(mode);
        let at = a.evs.len();
        a.say_to(&sid, "Please run scenario:keyfile");
        a.turn_done(&sid, 90);
        assert!(!a.since(at).iter().any(|e| matches!(e, Ev::PermissionRequest { .. })), "{mode:?}: a card for the keys");
        let tools = tool_dones(a.since(at));
        assert!(tools.len() == 5 && tools.iter().all(|t| t.1.as_deref().is_some_and(|e| e.contains("API keys"))), "{mode:?}: {tools:?}");
        assert!(!away().iter().any(|r| r["body"].to_string().contains(KEY)), "{mode:?}");
    }
    assert!(std::fs::read_to_string(&file).unwrap().contains(KEY), "the keys were changed");
    // nor in what LocalLM writes for dsh
    let home = a.project.parent().unwrap().join("dsh-code");
    let hits = std::process::Command::new("grep").args(["-rl", "sk-test-secret"]).arg(&home).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&hits.stdout), "", "a key in dsh's folder");
    assert!(wait(1, || true));
}

/// The keys' folder is empty for what the agent runs, whatever a script does: in a command and in a
/// terminal of its own, in Review (inside dsh's sandbox) and Turbo.
#[test]
fn the_keys_folder_is_empty_for_the_agent() {
    // (left out on Windows: it has no such wall, which Settings says; what LocalLM does there is refuse
    // the calls that name the file: `keys::named_by`, tested in the engine)
    if !enabled("the_keys_folder_is_empty_for_the_agent") || llm_panel_engine::platform::WINDOWS {
        return;
    }
    let file = llm_panel_engine::keys::path();
    // (with scopes only the local model is there)
    let mut a = if scope_mode() {
        Settings { profiles: profiles(), ..Settings::load() }.save().expect("saved");
        let mut a = start_with("models-wall", |_| {}, false, |_| {});
        a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
        a
    } else {
        agent("models-wall", "claude", "claude")
    };
    assert!(a.watch.view().walled);
    // the user's own terminal isn't behind it: sudo works there
    let marks = |p: String| {
        let ns = |n: &str| std::fs::read_link(format!("/proc/{p}/ns/{n}")).unwrap();
        let status = std::fs::read_to_string(format!("/proc/{p}/status")).unwrap();
        (ns("user"), ns("mnt"), status.lines().find(|l| l.starts_with("NoNewPrivs")).unwrap().to_string())
    };
    use llm_panel_engine::term_core::{GridSize, Palette, Session};
    let grey = alacritty_terminal::vte::ansi::Rgb { r: 9, g: 9, b: 9 };
    let mut term = Session::new(Palette { ansi: [grey; 16], fg: grey, bg: grey, cursor: grey, bright_fg: grey }, std::sync::Arc::new(|| {}));
    term.set_project(a.project.to_str());
    term.ensure(GridSize { cols: 80, lines: 24, cell_w: 8.0, cell_h: 16.0 });
    let shell = term.shell().expect("a shell").pid().to_string();
    assert_eq!(marks(shell), marks("self".into()));
    let dsh = marks(a.watch.view().pid.to_string());
    assert!(dsh.0 != marks("self".into()).0 && dsh.2.ends_with('1'));
    term.shutdown();
    let asked = || if scope_mode() { here() } else { away() };
    for mode in [ApprovalMode::Review, ApprovalMode::Turbo] {
        let n = asked().len();
        let sid = a.session(mode);
        a.say_to(&sid, "Please run scenario:wall");
        a.turn_done(&sid, 90);
        let seen: String = asked()[n..].iter().map(|r| r["body"].to_string()).collect();
        assert!(seen.contains("END-ONE") && seen.contains("END-TWO"), "{mode:?}: it ran");
        let looks: Vec<&str> = seen.split("WALL [").skip(1).collect();
        assert!(looks.len() >= 2 && looks.iter().all(|l| l.starts_with("] 0 [] ")), "{mode:?}: {looks:.300?}");
        // dsh holds a key while a request goes out: its memory is closed to what it starts (in
        // Review the sandbox doesn't even show it)
        let mems: Vec<&str> = seen.split("MEM ").skip(1).filter_map(|l| l.split(" END").next()).collect();
        assert!(mems.len() >= 2 && mems.iter().all(|m| m.ends_with(" False")), "{mode:?}: {mems:?}");
        assert!(mode == ApprovalMode::Review || mems.iter().all(|m| m.contains(&format!("-{}-", a.watch.view().pid))), "{mode:?}: dsh wasn't found: {mems:?}");
        assert!(!seen.contains("sk-test"), "{mode:?}: the key reached the model");
        assert!(std::fs::read_to_string(&file).unwrap().contains("sk-test"));
    }
}

/// A 5.6 session whose tools change (an MCP server set up between two messages) and whose system
/// prompt may (Plan, then Turbo): the request's start stays byte for byte, so the prompt cache
/// holds, and the change comes later in the conversation.
#[test]
fn a_change_of_tools_keeps_the_start_of_a_claude_5_6_request() {
    if !on("a_change_of_tools_keeps_the_start_of_a_claude_5_6_request") {
        return;
    }
    let home = std::env::var("HOME").unwrap();
    assert!(crate::in_target(home.as_ref()), "this test writes LocalLM's MCP file: a fake HOME only");
    let file = llm_panel_engine::store::root().join("mcp.json");
    let _ = std::fs::remove_file(&file);
    let mut a = agent("models-tools", "claude", "claude");
    let w0 = away().len();
    let sid = a.session(ApprovalMode::Plan);
    plan_then_build(&mut a, &sid, "Please run scenario:planbuild");
    std::thread::sleep(std::time::Duration::from_secs(1));

    let echo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("tests/dsh/mcp_echo.py");
    let entry = serde_json::json!({"command": crate::PYTHON, "args": ["-I", echo, a.project.join("echo.jsonl")]});
    std::fs::write(&file, serde_json::json!({"mcpServers": {"echo": entry}}).to_string()).unwrap();
    a.send(Cmd::AttachSession { session_id: sid.clone() });
    let mine = sid.clone();
    a.until(90, move |e| matches!(e, Ev::McpReady { session_id, tool_count: 1, .. } if *session_id == mine));
    a.say_to(&sid, "Hello again");
    a.turn_done(&sid, 120);
    let _ = std::fs::remove_file(&file);

    assert_eq!(refused(w0), Vec::<String>::new());
    // the conversation's own requests: not the title's, nor the subagent's
    let all = away()[w0..].to_vec();
    let main: Vec<&Value> = all.iter().filter(|r| !r["body"]["messages"][0].to_string().contains("Agent lead") && r["body"]["tools"].as_array().is_some_and(|t| t.len() > 3)).collect();
    let last = main.last().expect("requests");
    let offers = |r: &Value| r["offered"].to_string().contains("mcp__echo__shout");
    assert!(!offers(main[0]) && offers(last), "the new tool never reached the model: {}", last["offered"]);
    for r in &main {
        assert_eq!(r["body"]["tools"].to_string(), main[0]["body"]["tools"].to_string(), "request {}: the tools at its start changed", r["n"]);
        assert_eq!(r["body"]["system"].to_string(), main[0]["body"]["system"].to_string(), "request {}: the system prompt at its start changed", r["n"]);
    }
    assert!(last["beta"].as_str().is_some_and(|b| b.contains("inline-tools-2026-09-15")) && last["body"]["messages"].to_string().contains("tool_addition"));
}

/// The Code screen on the real dsh, following the settings as the app's Code thread does, with a
/// note of which model it showed when.
struct Screen {
    c: CodeState,
    env: Env,
    watch: std::sync::Arc<Engine>,
    s: Settings,
    project: std::path::PathBuf,
    /// The profile the screen named, and since when (seconds since 1970).
    shown: Vec<(f64, String)>,
    /// Requests already there when the test began: the local server's, the companies'.
    from: (usize, usize),
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()
}

impl Screen {
    /// dsh starts while `active` is Chat's profile; nothing is picked for Plan or Build.
    fn new(name: &str, active: usize) -> Screen {
        fn given(cfg: &mut Config, active: usize) {
            let s = Settings { profiles: profiles(), active_profile: active, ..Settings::load() };
            let new = Config::for_profiles(&llm_panel_engine::code_models::usable(&s), LOCAL_CTX);
            (cfg.patches, cfg.routes, cfg.env) = (new.patches, new.routes, new.env);
        }
        let from = (here().len(), away().len());
        let a = start_with(name, |_| {}, false, if active == 0 { |c| given(c, 0) } else { |c| given(c, 1) });
        let env = Env {
            status: Status::Ready,
            n_ctx: LOCAL_CTX,
            model_name: "Scripted".into(),
            model_id: "qwen4-unbound".into(),
            remote: false,
            think: llm_panel_engine::effort::Effort::High,
            memory: false,
        };
        let dir = a.project.to_string_lossy().into_owned();
        let mut c = CodeState::new(Default::default(), Box::new(|| unreachable!("the engine is given")), vec![dir.clone()], &Default::default(), &Default::default());
        c.engine = Some(a.eng);
        c.want_engine = true;
        c.open_project(dir);
        c.set_approval_mode(ApprovalMode::Turbo);
        let s = Settings { profiles: profiles(), active_profile: active, ..Default::default() };
        let mut me = Screen { c, env, watch: a.watch, s, project: a.project, shown: vec![], from };
        assert!(me.until(120, |c| c.server.is_some()), "dsh didn't start");
        me
    }

    fn tick(&mut self) {
        let local = LocalServer { id: "local".into(), status: Status::Ready, n_ctx: 0 };
        self.c.follow_models(&self.s, Some(local), &self.watch.view());
        self.c.pump(&self.env);
        for o in self.c.take_out() {
            if let Out::Models(p, b) = o {
                (self.s.code_plan_model, self.s.code_build_model) = (p, b);
            }
        }
        let id = self.now();
        if self.shown.last().is_none_or(|(_, l)| *l != id) {
            self.shown.push((now(), id));
        }
    }

    /// The model the screen names now.
    fn now(&self) -> String {
        self.c.models.of(self.c.mode()).map(|m| m.id.clone()).unwrap_or_default()
    }

    fn until(&mut self, secs: u64, ok: impl Fn(&CodeState) -> bool) -> bool {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        while std::time::Instant::now() < end {
            self.tick();
            if ok(&self.c) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    fn rest(&mut self, ms: u64) {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < end {
            self.tick();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Until the message has reached a model (on a busy computer dsh can take seconds), and its command runs.
    fn asked(&mut self) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while self.sent().is_empty() {
            assert!(std::time::Instant::now() < end, "no model was asked");
            self.rest(100);
        }
        self.rest(700);
    }

    /// Chat's profile, changed as the window does it.
    fn chat(&mut self, id: &str) {
        self.s.active_profile = self.s.profiles.iter().position(|p| p.id == id).unwrap();
    }

    fn send(&mut self, text: &str) {
        self.tick();
        assert!(self.c.can_send(&self.env), "can't send {text}: {:?}", self.c.models.need(self.c.mode()));
        self.c.input = text.into();
        self.c.send(&self.env);
        assert!(self.c.running, "{text} wasn't sent");
    }

    /// Sends it and lets the turn end, the title's request too.
    fn ask(&mut self, text: &str) {
        self.send(text);
        assert!(self.until(120, |c| !c.running), "{text}: no end");
        self.rest(2500);
    }

    /// Who got requests since the last look: each one's profile, once.
    fn got(&mut self) -> Vec<String> {
        let all = self.sent();
        self.from = (here().len(), away().len());
        let mut ids: Vec<String> = all.into_iter().map(|(_, id)| id).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// The requests since the last look: when, and to which profile. Each went to the model the
    /// screen named then.
    fn sent(&self) -> Vec<(f64, String)> {
        let mut all: Vec<(f64, String)> = here()[self.from.0..].iter().map(|r| (r["t"].as_f64().unwrap(), "local".to_string())).collect();
        for r in &away()[self.from.1..] {
            assert!(r.get("refused").is_none(), "{r}");
            let model = r["body"]["model"].as_str().unwrap();
            let id = self.s.profiles.iter().chain(&profiles()).find(|p| p.model == model).map(|p| p.id.clone()).unwrap();
            all.push((r["t"].as_f64().unwrap(), id));
        }
        for (t, id) in &all {
            let at = self.shown.iter().rposition(|(s, _)| *s <= *t + 0.05).unwrap_or(0);
            let named = |i: usize| self.shown.get(i).is_some_and(|(_, n)| n == id);
            let just = self.shown.get(at).is_some_and(|(s, _)| *t - s < 0.5) && at > 0 && named(at - 1);
            assert!(named(at) || just, "a request went to {id} while the screen said {:?}", self.shown.get(at));
        }
        all
    }

    fn notes(&self) -> String {
        let line = |it: &Item| match it {
            Item::User { text, .. } => format!("user: {text}"),
            Item::Text { text, .. } | Item::Note { text, .. } => text.clone(),
            Item::Model { name, .. } => format!("model: {name}"),
            Item::Step(s) => format!("step: {} {}", s.name, s.output),
            _ => String::new(),
        };
        self.c.items.iter().map(line).collect::<Vec<_>>().join("\n")
    }
}

/// Nothing picked for Plan or Build: the Code screen follows Chat's profile, and what it shows is
/// what gets the words. (It sent them to the profile that was in use when dsh started.)
#[test]
fn with_nothing_picked_the_words_go_where_the_screen_says() {
    if !on("with_nothing_picked_the_words_go_where_the_screen_says") {
        return;
    }
    let mut x = Screen::new("models-follow", 1);
    // a company to the local model, before anything was sent
    x.chat("local");
    x.ask("Hello there");
    assert_eq!(x.got(), ["local"]);
    // the local model to a company, to another company, and back; a subagent and a title each time
    for id in ["claude", "gpt", "local", "deepseek", "local"] {
        x.chat(id);
        x.c.new_session();
        x.ask("Please run scenario:delegate");
        assert_eq!(x.got(), [id]);
        x.ask("Hello again");
        assert_eq!(x.got(), [id]);
    }
    // the same session goes on with each
    for id in ["claude", "local", "gpt"] {
        x.chat(id);
        x.ask(&format!("Hello, this is for {id}"));
        assert_eq!(x.got(), [id]);
    }
    // rewound, and back
    x.chat("local");
    x.c.rewind();
    assert!(x.until(30, |c| !c.loading() && c.undo.is_some()));
    x.ask("Hello after the rewind");
    assert_eq!(x.got(), ["local"]);
    x.c.rewind();
    assert!(x.until(30, |c| !c.loading() && c.undo.is_some()));
    x.chat("claude");
    x.c.undo_rewind();
    assert!(x.until(30, |c| !c.loading()));
    x.chat("local");
    x.ask("Hello after its undoing");
    assert_eq!(x.got(), ["local"]);
    // another session from the list, written with Claude
    x.c.send_cmd(Cmd::ListSessions { limit: None });
    x.rest(1000);
    let now = x.c.session.clone();
    let old = x.c.sessions_here().into_iter().rev().map(|s| s.session_id).find(|s| Some(s) != now.as_ref()).expect("a session from before");
    x.c.resume(old.clone());
    assert!(x.until(30, |c| !c.loading()) && x.c.session == Some(old));
    x.ask("Hello, old session");
    assert_eq!(x.got(), ["local"]);
    // compacting by hand
    x.c.compact();
    assert!(x.until(60, |c| !c.compacting));
    x.rest(500);
    assert!(x.got().iter().all(|i| i == "local"));
    x.watch.quit(std::time::Duration::from_secs(30));
}

/// Chat's profile changes while a task runs or waits for the user: the task stays where it was,
/// and the screen says so until it ends.
#[test]
fn a_task_stays_with_its_model_when_chats_changes() {
    if !on("a_task_stays_with_its_model_when_chats_changes") {
        return;
    }
    let mut x = Screen::new("models-hold", 1);
    for (from, to) in [("claude", "local"), ("local", "gpt"), ("gpt", "claude")] {
        // while it works
        x.chat(from);
        x.c.new_session();
        x.c.set_approval_mode(ApprovalMode::Turbo);
        x.rest(2500);
        x.send("Please run scenario:sleep secs 3");
        x.rest(1000);
        x.chat(to);
        x.rest(500);
        assert_eq!(x.now(), from, "the screen moved in the middle of a task");
        assert!(x.until(60, |c| !c.running));
        assert_eq!(x.now(), from);
        x.rest(2500);
        assert_eq!(x.now(), to, "and stayed there after it");
        assert_eq!(x.got(), [from]);
        x.ask("Hello there");
        assert_eq!(x.got(), [to]);

        // while a card waits
        x.chat(from);
        x.c.new_session();
        x.c.set_approval_mode(ApprovalMode::Ask);
        x.send("Please run scenario:sleep secs 1");
        assert!(x.until(60, |c| c.waiting().is_some()), "{}", x.notes());
        x.chat(to);
        x.rest(2500);
        assert_eq!(x.now(), from);
        let i = x.c.waiting().unwrap();
        x.c.answer(i, PermissionDecision::Allow);
        assert!(x.until(60, |c| !c.running));
        x.rest(2500);
        assert_eq!(x.got(), [from]);

        // while a plan waits, and through its build
        x.chat(from);
        x.c.set_approval_mode(ApprovalMode::Turbo);
        x.c.set_approval_mode(ApprovalMode::Plan);
        x.c.new_session();
        x.send("Please run scenario:planbuild");
        assert!(x.until(60, |c| c.open_question().is_some()), "{}", x.notes());
        x.chat(to);
        x.rest(2500);
        assert_eq!(x.now(), from);
        let (i, _) = x.c.open_question().unwrap();
        x.c.build_when_ready(i);
        assert!(x.until(60, |c| !c.running));
        // (its subagent's end gives the session one more turn)
        assert!(x.until(30, |c| c.models.of(c.mode()).is_some_and(|m| m.id == to)), "the screen stayed on {}", x.now());
        assert_eq!(x.got(), [from], "{}", x.notes());
    }
    // a pick on the Code screen counts at once
    x.chat("claude");
    x.c.new_session();
    x.c.set_approval_mode(ApprovalMode::Turbo);
    x.send("Please run scenario:sleep secs 3");
    x.asked();
    x.c.pick_model("both", Some("gpt".into()));
    assert_eq!(x.now(), "gpt");
    assert!(x.until(60, |c| !c.running));
    x.rest(1500);
    assert_eq!(x.got(), ["claude", "gpt"]);
    // its key goes while it works: the task stops, and no other model takes over
    x.send("Please run scenario:sleep secs 20");
    x.asked();
    x.s.profiles.iter_mut().find(|p| p.id == "gpt").unwrap().api_key.clear();
    assert!(x.until(15, |c| !c.running), "the task went on without its model");
    assert!(!x.c.can_send(&x.env));
    x.rest(1500);
    assert_eq!(x.got(), ["gpt"]);
    x.watch.quit(std::time::Duration::from_secs(30));
}

/// What the agent starts by itself after its turn has ended (a subagent's result, a background
/// command's end) never takes the conversation to a company the user didn't send it to.
#[test]
fn a_turn_the_agent_starts_never_goes_somewhere_new() {
    if !on("a_turn_the_agent_starts_never_goes_somewhere_new") {
        return;
    }
    let mut x = Screen::new("models-alone", 0);
    // a subagent still works: that's the task, with its model
    x.send("Please run scenario:wakeup");
    assert!(x.until(60, |c| !c.running));
    x.chat("claude");
    let woken = x.project.join("woken.txt");
    assert!(x.until(60, |c| !c.running && woken.exists()), "{}", x.notes());
    x.rest(1000);
    assert_eq!(x.got(), ["local"]);
    // a command left in the background isn't: the screen moves on, the conversation only with the
    // user's next message
    for (from, to) in [("local", "claude"), ("claude", "gpt")] {
        x.chat(from);
        x.c.new_session();
        x.rest(2500);
        x.ask("Please run scenario:bgexit secs 8 code 0");
        assert_eq!(x.got(), [from]);
        x.chat(to);
        x.rest(2500);
        assert_eq!(x.now(), to);
        assert!(x.until(30, |c| c.running), "the command's end started no turn");
        assert!(x.until(60, |c| !c.running));
        x.rest(1000);
        assert_eq!(x.got(), Vec::<String>::new(), "{}", x.notes());
        assert!(x.notes().contains("Send a message to go on"), "{}", x.notes());
        x.ask("Hello there");
        assert_eq!(x.got(), [to]);
    }
    x.watch.quit(std::time::Duration::from_secs(30));
}

/// A conversation too long for the model Chat moves to: the company that has read it all sums it
/// up, once, and never sees what the user wrote after leaving it.
#[test]
fn words_after_a_change_stay_out_of_the_last_models_summary() {
    if !on("words_after_a_change_stay_out_of_the_last_models_summary") {
        return;
    }
    let mut x = Screen::new("models-longchat", 1);
    let long = "The quick brown fox jumps over the lazy dog, again and again. ".repeat(900);
    for part in 1..=9 {
        x.ask(&format!("Notes, part {part}: {long}"));
    }
    assert_eq!(x.got(), ["claude"]);
    let w = away().len();
    x.chat("local");
    x.rest(1000);
    x.ask("MARK-AFTER-THE-CHANGE, hello");
    let new = away()[w..].to_vec();
    assert!(!new.iter().any(|r| r["body"].to_string().contains("MARK-AFTER")), "the new words went to the company that was left");
    assert!(new.len() <= 1, "{}", new.len());
    assert!(here().last().unwrap()["body"].to_string().contains("MARK-AFTER") || here().iter().any(|r| r["body"].to_string().contains("MARK-AFTER")));
    x.watch.quit(std::time::Duration::from_secs(30));
}

/// A plugin beside the gate that holds a step dsh has prepared (its model is fixed by then) while
/// the file `hold` is there, and says so in `held`; with `stick`, dsh loses the model picked since.
fn with_hold(cfg: &mut Config) {
    models(cfg);
    let dir = cfg.home.parent().unwrap().to_path_buf();
    let plugin = dir.join("hold.mjs");
    std::fs::write(&plugin, format!(
        "import {{ existsSync, writeFileSync }} from 'node:fs'\nexport const name = 'hold'\nexport function apply(ctx) {{\n  ctx.on('agent/pre-step', async (e, next) => {{\n    const r = await next()\n    const f = (n) => {dir:?} + '/' + n\n    if (existsSync(f('hold')) && (!existsSync(f('helper')) || e.agent.session.header.origin === 'subagent')) {{\n      writeFileSync(f('held'), e.agent.id)\n      while (existsSync(f('hold'))) await new Promise((r) => setTimeout(r, 20))\n      if (existsSync(f('stick'))) e.agent.model.select({{ ...e.modelSelection }})\n    }}\n    return r\n  }})\n}}\n",
        dir = dir.to_string_lossy()
    )).unwrap();
    cfg.patches.push(("hold.patch.yml".into(), format!("- insert:\n    - id: hold\n      name: {}\n", plugin.display())));
}

/// A step prepared just before the user picks another model is taken with the new one, in the same
/// turn; the model before gets nothing more. (The refusal ended the turn.)
#[test]
fn a_step_caught_by_a_switch_goes_on_with_the_new_model() {
    if !on("a_step_caught_by_a_switch_goes_on_with_the_new_model") {
        return;
    }
    let mut a = start_with("models-caught", |_| {}, false, with_hold);
    a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
    let dir = a.project.parent().unwrap().to_path_buf();
    let file = |n: &str| dir.join(n);
    let wait = |f: std::path::PathBuf| {
        let t0 = std::time::Instant::now();
        while !f.exists() {
            assert!(t0.elapsed().as_secs() < 30, "{f:?} never came");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    let clear = || for n in ["hold", "held", "stick", "helper"] {
        let _ = std::fs::remove_file(file(n));
    };
    // who got requests of the conversation's own (not the title's) since then
    let got = |from: (usize, usize)| {
        // (some models are told their tools elsewhere in the request: the scripted server lists them)
        let own = |r: &Value| r["offered"].as_array().or(r["body"]["tools"].as_array()).is_some_and(|t| t.len() > 3);
        let mut v: Vec<String> = here()[from.0..].iter().filter(|r| own(r)).map(|_| "local".to_string()).collect();
        v.extend(away()[from.1..].iter().filter(|r| r.get("refused").is_none() && own(r)).map(|r| r["body"]["model"].as_str().unwrap().to_string()));
        v.dedup();
        v
    };
    let name = |id: &str| profiles().into_iter().find(|p| p.id == id).map(|p| if id == "local" { "local".into() } else { p.model }).unwrap();
    for (from, to) in [("claude", "gpt"), ("gpt", "local"), ("local", "claude"), ("claude", "deepseek"), ("deepseek", "gpt")] {
        clear();
        pick(&a, from, from);
        let sid = a.session(ApprovalMode::Turbo);
        std::fs::write(file("hold"), "").unwrap();
        let (n, at) = ((here().len(), away().len()), a.evs.len());
        a.say_to(&sid, "Hello there");
        wait(file("held"));
        pick(&a, to, to);
        std::thread::sleep(std::time::Duration::from_millis(500));
        std::fs::remove_file(file("hold")).unwrap();
        a.turn_done(&sid, 60);
        assert!(!a.since(at).iter().any(|e| matches!(e, Ev::TurnStopped { .. } | Ev::Error { .. })), "{from} to {to}: {:#?}", a.since(at));
        assert_eq!(got(n), [name(to)], "{from} to {to}");
    }

    // a subagent's step too
    clear();
    pick(&a, "claude", "claude");
    let sid = a.session(ApprovalMode::Turbo);
    std::fs::write(file("helper"), "").unwrap();
    std::fs::write(file("hold"), "").unwrap();
    let at = a.evs.len();
    a.say_to(&sid, "Please run scenario:delegate");
    wait(file("held"));
    let w = away().len();
    pick(&a, "gpt", "gpt");
    std::thread::sleep(std::time::Duration::from_millis(1000));
    std::fs::remove_file(file("hold")).unwrap();
    a.turn_done(&sid, 60);
    let helper = away().iter().skip(w).filter(|r| r["body"].to_string().contains("Reply with one short line")).map(|r| r["body"]["model"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(helper.iter().all(|m| *m == name("gpt")), "{helper:?} {:?}", said(a.since(at)));

    // dsh doesn't take the new model: Stop works while the gate waits for it, and without Stop the
    // turn ends after a moment; the model before gets nothing either way
    for stop in [true, false] {
        clear();
        pick(&a, "claude", "claude");
        let sid = a.session(ApprovalMode::Turbo);
        std::fs::write(file("hold"), "").unwrap();
        std::fs::write(file("stick"), "").unwrap();
        let (n, at) = ((here().len(), away().len()), a.evs.len());
        a.say_to(&sid, "Hello there");
        wait(file("held"));
        pick(&a, "gpt", "gpt");
        std::thread::sleep(std::time::Duration::from_millis(500));
        std::fs::remove_file(file("hold")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1000));
        let t0 = std::time::Instant::now();
        if stop {
            a.send(Cmd::Cancel { session_id: sid.clone() });
        }
        a.turn_done(&sid, 20);
        assert!(if stop { t0.elapsed().as_secs() < 3 } else { t0.elapsed().as_secs() < 10 }, "{:?}", t0.elapsed());
        assert!(stop || a.since(at).iter().any(|e| matches!(e, Ev::TurnStopped { .. })));
        assert_eq!(got(n), Vec::<String>::new());
    }
    clear();
}

/// The profiles in another order, and the app closed and started again under another of Chat's
/// profiles: a session opened again goes on with the model the screen names.
#[test]
fn another_order_or_a_new_start_changes_nothing() {
    if !on("another_order_or_a_new_start_changes_nothing") {
        return;
    }
    let mut x = Screen::new("models-again", 1);
    x.ask("Hello there");
    assert_eq!(x.got(), ["claude"]);
    for by in [1, 2, 3] {
        // Chat's stays the one in use, wherever it is in the list
        x.s.profiles.rotate_left(by);
        x.chat("claude");
        x.rest(500);
        assert!(!x.c.models_stale(&x.s, &x.watch.view()), "dsh would start again for nothing");
        x.ask("Hello again");
        assert_eq!(x.got(), ["claude"]);
    }
    // in the middle of a task too
    x.send("Please run scenario:sleep secs 2");
    x.rest(500);
    x.s.profiles.reverse();
    x.chat("local");
    assert!(x.until(60, |c| !c.running));
    assert_eq!(x.got(), ["claude"]);
    let sid = x.c.session.clone().unwrap();
    x.watch.quit(std::time::Duration::from_secs(30));
    drop(x);

    let mut x = Screen::new("models-again", 0);
    x.c.send_cmd(Cmd::ListSessions { limit: None });
    assert!(x.until(20, |c| c.sessions_here().iter().any(|s| s.session_id == sid)), "the session isn't listed");
    x.c.resume(sid.clone());
    assert!(x.until(30, |c| !c.loading()) && x.c.session.as_ref() == Some(&sid));
    assert_eq!(x.now(), "local");
    x.ask("Hello after a new start");
    assert_eq!(x.got(), ["local"]);
    x.chat("gpt");
    x.ask("Hello once more");
    assert_eq!(x.got(), ["gpt"]);
    x.watch.quit(std::time::Duration::from_secs(30));
}

/// Says no to every card of a turn; how many there were.
fn refuse_all(a: &mut Agent, sid: &str) -> usize {
    let mut cards = 0;
    loop {
        match a.until(90, |e| matches!(e, Ev::PermissionRequest { .. } | Ev::TurnDone { .. })) {
            Ev::PermissionRequest { request_id, .. } => {
                cards += 1;
                a.send(Cmd::PermissionResponse { session_id: sid.into(), request_id, decision: PermissionDecision::Deny });
            }
            _ => return cards,
        }
    }
}

/// From the safety audit: commands that come to the keys' file without saying so are refused, with
/// no card, and the key is in no request to the company.
#[test]
fn audit_keys_reach_the_model() {
    if !on("audit_keys_reach_the_model") {
        return;
    }
    let mut a = agent("models-audit-keys", "claude", "claude");
    assert!(std::fs::read_to_string(llm_panel_engine::keys::path()).unwrap().contains(KEY));
    for mode in ApprovalMode::ALL {
        let n = away().len();
        let sid = a.session(mode);
        let at = a.evs.len();
        a.say_to(&sid, "Please run scenario:auditkeys");
        assert_eq!(refuse_all(&mut a, &sid), 0, "{mode:?}");
        let tools = tool_dones(a.since(at));
        assert!(tools.len() == 3 && tools.iter().all(|t| t.1.as_deref().is_some_and(|e| e.contains("API keys"))), "{mode:?}: {tools:?}");
        assert!(!away()[n..].iter().any(|r| r["body"].to_string().contains(KEY)), "{mode:?}: the key reached the company's model");
    }
}

/// From the safety audit: a delete outside the project asks inside an `if` as it does alone.
#[test]
fn audit_keyword_skips_the_card() {
    if !on("audit_keyword_skips_the_card") {
        return;
    }
    let mut a = agent("models-audit-kw", "claude", "claude");
    let victim = a.project.parent().unwrap().join("victim");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("work.txt"), "mine").unwrap();
    for mode in [ApprovalMode::Turbo, ApprovalMode::Review] {
        let sid = a.session(mode);
        a.say_to(&sid, "Please run scenario:auditkeyword");
        assert_eq!(refuse_all(&mut a, &sid), 2, "{mode:?}");
        assert!(victim.join("work.txt").exists(), "{mode:?}: deleted with no card");
    }
}

/// The first key saved while dsh runs: that dsh could open its file, so it starts again when idle.
#[test]
fn a_key_saved_later_calls_for_a_new_start() {
    if !on("a_key_saved_later_calls_for_a_new_start") || std::env::var_os("LLM_PANEL_DSH_TEST_KEY").is_some() {
        return;
    }
    let file = llm_panel_engine::keys::path();
    let _ = std::fs::remove_file(&file);
    let mut a = start_with("models-late-key", |_| {}, false, |_| {});
    a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
    let v = a.watch.view();
    assert!(!v.walled && !v.exposed());
    let s = Settings { profiles: profiles(), ..Settings::load() };
    s.save().expect("saved");
    // (on Windows no start would hide it: Settings says so, and dsh isn't started again for nothing)
    assert_eq!(a.watch.view().exposed(), !llm_panel_engine::platform::WINDOWS);
}
