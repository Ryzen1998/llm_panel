//! Stop, whatever the turn waits for: it always reads as stopped, nothing that waited runs or is
//! allowed by it, the model isn't asked again, and the session goes on after it. Part of `dsh_engine.rs`.
//!
//! `LLM_PANEL_STOP_ROUNDS=N` stops each kind N times (default 2); `LLM_PANEL_STOP_LOAD=N` keeps N threads
//! busy meanwhile (with `taskset`, as many as there are processors), `LLM_PANEL_STOP_BUSY=P` only P % of the
//! time: all the time, dsh is 20 times slower and often doesn't start within LocalLM's limit.
use crate::backend::{Agent, agent, start_with, tool_dones};
use crate::{enabled, log_lines, requests_since, say, wait};
use llm_panel_engine::agent::{ApprovalMode, Cmd, DownReason, Ev, HistoryMessage, PermissionDecision, StopReason};
use llm_panel_engine::plan;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub fn number(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Threads that keep processors busy while it lives.
pub struct Load(Arc<AtomicBool>);

impl Load {
    pub fn new() -> Load {
        let on = Arc::new(AtomicBool::new(true));
        for _ in 0..number("LLM_PANEL_STOP_LOAD", 0) {
            let on = on.clone();
            let busy = number("LLM_PANEL_STOP_BUSY", 100) as u64;
            std::thread::spawn(move || {
                while on.load(Ordering::Relaxed) {
                    let t = Instant::now();
                    while t.elapsed() < Duration::from_micros(busy * 100) {
                        std::hint::spin_loop()
                    }
                    if busy < 100 {
                        std::thread::sleep(Duration::from_micros((100 - busy) * 100));
                    }
                }
            });
        }
        Load(on)
    }
}

impl Drop for Load {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// The model requests with tools since line `from`: the turns' own, not a title's.
pub fn asked_since(from: usize) -> usize {
    requests_since(from).iter().filter(|r| r["body"]["tools"].as_array().is_some_and(|t| !t.is_empty())).count()
}

/// The answers a user who is too late gives to every card and question in `evs`.
fn too_late(a: &Agent, sid: &str, from: usize) {
    for e in a.since(from) {
        match e {
            Ev::PermissionRequest { request_id, .. } => a.send(Cmd::PermissionResponse { session_id: sid.into(), request_id: request_id.clone(), decision: PermissionDecision::Allow }),
            Ev::Question { request_id, .. } => a.send(Cmd::AnswerQuestion { session_id: sid.into(), request_id: request_id.clone(), answer: plan::approved(ApprovalMode::Turbo) }),
            _ => {}
        }
    }
}

/// Sends `message` in a new session in `mode`, waits until `ready`, stops, and looks at how it ended.
/// `Err` says what was wrong.
fn stopped(a: &mut Agent, mode: ApprovalMode, message: &str, ready: &dyn Fn(&mut Agent, usize)) -> Result<f64, String> {
    let sid = a.session(mode);
    let from = a.evs.len();
    let sent = log_lines();
    a.say_to(&sid, message);
    ready(a, from);
    // (a message only just sent: its first request may leave as Stop is on its way, but no second)
    let early = message.contains("scenario:silent") && asked_since(sent) == 0;
    stop_and_look(a, &sid, from, early as usize)
}

/// Stops the turn that began at event `from`, as [`stopped`] does; the model may be asked `may_ask` times after.
fn stop_and_look(a: &mut Agent, sid: &str, from: usize, may_ask: usize) -> Result<f64, String> {
    let lines = log_lines();
    let t = Instant::now();
    a.send(Cmd::Cancel { session_id: sid.into() });
    too_late(a, sid, from);
    let s2 = sid.to_string();
    let Some(done) = a.until_or(40, move |e| matches!(e, Ev::TurnDone { session_id, .. } if *session_id == s2)) else { return Err("the turn didn't end in 40 s".into()) };
    let took = t.elapsed().as_secs_f64();
    if !matches!(done, Ev::TurnDone { stop_reason: Some(StopReason::Interrupted), success: Some(false), .. }) {
        return Err(format!("ended as {done:?}"));
    }
    // (what a stop let through would show a moment later)
    std::thread::sleep(Duration::from_millis(150));
    a.until_or(0, |_| false);
    if let Some(e) = a.since(from).iter().find(|e| matches!(e, Ev::Error { .. })) {
        return Err(format!("an error: {e:?}"));
    }
    if asked_since(lines) > may_ask {
        return Err(format!("the model was asked {} times after Stop", asked_since(lines)));
    }
    Ok(took)
}

/// Stops one kind of wait over and over: every round must end as stopped, and `ran` find nothing.
fn rounds(a: &mut Agent, what: &str, mode: ApprovalMode, message: &str, ready: &dyn Fn(&mut Agent, usize), ran: &dyn Fn(&Path) -> Option<String>) {
    let n = number("LLM_PANEL_STOP_ROUNDS", 2);
    let project = a.project.clone();
    let (mut bad, mut times) = (Vec::new(), Vec::new());
    for i in 0..n {
        match stopped(a, mode, message, ready).and_then(|t| ran(&project).map_or(Ok(t), |r| Err(format!("ran after all: {r}")))) {
            Ok(t) => times.push(t),
            Err(e) => bad.push(format!("round {i}: {e}")),
        }
    }
    say(&format!("STOP {what}: {} of {n} read as stopped, the longest took {:.2} s{}", times.len(), times.iter().copied().fold(0.0, f64::max), if bad.is_empty() { String::new() } else { format!("; {}", bad[0]) }));
    assert!(bad.is_empty(), "{what}: {bad:#?}");
}

fn nothing(_: &Path) -> Option<String> {
    None
}

fn no_file(name: &'static str) -> impl Fn(&Path) -> Option<String> {
    move |p| p.join(name).exists().then(|| name.to_string())
}

fn card(a: &mut Agent, _: usize) {
    a.until(60, |e| matches!(e, Ev::PermissionRequest { .. }));
}

fn question(a: &mut Agent, _: usize) {
    a.until(60, |e| matches!(e, Ev::Question { .. }));
}

/// The next message of a stopped session runs as ever.
fn goes_on(a: &mut Agent) {
    let sid = a.evs.iter().rev().find_map(|e| if let Ev::TurnDone { session_id, .. } = e { Some(session_id.clone()) } else { None }).expect("a turn");
    let from = a.evs.len();
    a.say_to(&sid, "Thanks, a short answer please");
    let done = a.turn_done(&sid, 60);
    assert!(matches!(done, Ev::TurnDone { success: Some(true), .. }) && !a.since(from).iter().any(|e| matches!(e, Ev::Error { .. })), "{done:?}");
}

#[test]
fn stop_while_a_plan_or_a_question_waits() {
    if !enabled("stop_while_a_plan_or_a_question_waits") {
        return;
    }
    let mut a = agent("stop-asking");
    let _load = Load::new();
    rounds(&mut a, "a plan", ApprovalMode::Plan, "Please plan a --name option", &question, &nothing);
    goes_on(&mut a);
    rounds(&mut a, "a question", ApprovalMode::Turbo, "Please run scenario:ask", &question, &nothing);
    // the first of two answered, the second open
    let second = |a: &mut Agent, _: usize| {
        let Ev::Question { session_id, request_id, .. } = a.until(60, |e| matches!(e, Ev::Question { .. })) else { unreachable!() };
        a.send(Cmd::AnswerQuestion { session_id, request_id, answer: plan::answered("Rose") });
        question(a, 0);
    };
    rounds(&mut a, "the second of two questions", ApprovalMode::Ask, "Please run scenario:asktwo", &second, &nothing);
    goes_on(&mut a);
    a.watch.quit(Duration::from_secs(30));
}

#[test]
fn stop_while_cards_wait() {
    if !enabled("stop_while_cards_wait") {
        return;
    }
    let mut a = agent("stop-cards");
    let _load = Load::new();
    rounds(&mut a, "a card", ApprovalMode::Ask, "Please run scenario:patchin", &card, &no_file("in.txt"));
    goes_on(&mut a);
    rounds(&mut a, "a card for more than the sandbox", ApprovalMode::Turbo, "Please run scenario:sudo", &card, &nothing);
    let from = log_lines();
    let ran = |p: &Path| {
        let got = requests_since(from).iter().filter(|r| r["path"].as_str().is_some_and(|p| p.starts_with("/slow?stop"))).count();
        (got > 0).then(|| format!("{got} pages fetched")).or_else(|| no_file("queued.txt")(p))
    };
    rounds(&mut a, "a card with calls behind it", ApprovalMode::Ask, "Please run scenario:queued", &card, &ran);
    // two subagents' cards and the agent's own question
    let three = |a: &mut Agent, from: usize| {
        let up = |a: &Agent| a.since(from).iter().filter(|e| matches!(e, Ev::PermissionRequest { tool_name, .. } if tool_name == crate::SHELL)).count();
        let mut seen = from;
        let mut asked = false;
        while up(a) < 2 || !asked {
            a.until(60, |e| matches!(e, Ev::PermissionRequest { .. } | Ev::Question { .. }));
            for i in seen..a.evs.len() {
                match a.evs[i].clone() {
                    // (the subagents themselves)
                    Ev::PermissionRequest { session_id, request_id, tool_name, .. } if tool_name != crate::SHELL => {
                        a.send(Cmd::PermissionResponse { session_id, request_id, decision: PermissionDecision::Allow });
                    }
                    Ev::Question { .. } => asked = true,
                    _ => {}
                }
            }
            seen = a.evs.len();
        }
    };
    rounds(&mut a, "two subagents' cards and a question at once", ApprovalMode::Ask, "Please run scenario:several", &three, &no_file("child.txt"));
    goes_on(&mut a);
    a.watch.quit(Duration::from_secs(30));
}

#[test]
fn stop_while_something_runs() {
    if !enabled("stop_while_something_runs") {
        return;
    }
    let mut a = agent("stop-running");
    let _load = Load::new();
    let running = |a: &mut Agent, _: usize| {
        a.until(60, |e| matches!(e, Ev::ToolExec { .. }));
        std::thread::sleep(Duration::from_millis(300));
    };
    rounds(&mut a, "a command", ApprovalMode::Turbo, "Please run scenario:sleep secs 25", &running, &nothing);
    rounds(&mut a, "a screenshot", ApprovalMode::Turbo, "Please run scenario:mcpshot secs 25", &running, &|p| {
        let shots = p.ancestors().find(|d| d.join("dsh-engine-test").is_dir()).unwrap().join("local-llm/screenshots");
        std::fs::read_dir(shots).ok().and_then(|mut d| d.next()).map(|_| "a screenshot".into())
    });
    goes_on(&mut a);
    a.watch.quit(Duration::from_secs(30));
}

#[test]
fn stop_while_the_model_works() {
    if !enabled("stop_while_the_model_works") {
        return;
    }
    let mut a = agent("stop-model");
    let _load = Load::new();
    // (the server's log has a request once it came)
    let asked = |a: &mut Agent, _: usize| {
        let from = log_lines();
        let _ = a;
        assert!(wait(60, || asked_since(from.saturating_sub(1)) > 0));
    };
    rounds(&mut a, "a model that hasn't answered", ApprovalMode::Turbo, "Please run scenario:silent secs 25", &asked, &nothing);
    rounds(&mut a, "a model that thinks", ApprovalMode::Turbo, "Please run scenario:slowthink", &|a, _| {
        a.until(60, |e| matches!(e, Ev::ReasoningDelta { .. }));
    }, &nothing);
    rounds(&mut a, "a message just sent", ApprovalMode::Turbo, "Please run scenario:silent secs 25", &|a, _| {
        a.until(60, |e| matches!(e, Ev::MessageAccepted { .. }));
    }, &nothing);
    goes_on(&mut a);
    a.watch.quit(Duration::from_secs(30));
}

/// The turn waits for a subagent, and the subagent for the user.
#[test]
fn stop_while_a_subagent_works() {
    if !enabled("stop_while_a_subagent_works") {
        return;
    }
    let mut a = agent("stop-helper");
    let _load = Load::new();
    let n = number("LLM_PANEL_STOP_ROUNDS", 2);
    let mut bad = Vec::new();
    for i in 0..n {
        let sid = a.session(ApprovalMode::Ask);
        let from = a.evs.len();
        a.say_to(&sid, "Please run scenario:helpwait");
        // the subagent itself, then what it wants to write
        let Ev::PermissionRequest { request_id, .. } = a.until(60, |e| matches!(e, Ev::PermissionRequest { .. })) else { unreachable!() };
        let mut cards = 1;
        if !a.since(from).iter().any(|e| matches!(e, Ev::PermissionRequest { tool_name, .. } if tool_name == crate::SHELL)) {
            a.send(Cmd::PermissionResponse { session_id: sid.clone(), request_id, decision: PermissionDecision::Allow });
            card(&mut a, from);
            cards += 1;
        }
        let later = a.evs.len() - 1;
        a.until_or(10, |e| matches!(e, Ev::ToolExec { name, .. } if name == "wait_agent"));
        a.send(Cmd::Cancel { session_id: sid.clone() });
        too_late(&a, &sid, later);
        let done = a.turn_done(&sid, 40);
        std::thread::sleep(Duration::from_millis(300));
        if !matches!(done, Ev::TurnDone { stop_reason: Some(StopReason::Interrupted), .. }) {
            bad.push(format!("round {i} ({cards} cards): {done:?}"));
        }
    }
    std::thread::sleep(Duration::from_secs(3));
    assert!(!a.project.join("child.txt").exists(), "the subagent's command ran");
    say(&format!("STOP a subagent that waits for its card: {} of {n} read as stopped", n - bad.len()));
    assert!(bad.is_empty(), "{bad:#?}");
    a.watch.quit(Duration::from_secs(30));
}

/// Review: a turn dsh starts by itself has a call that waits for the files to be noted.
#[test]
fn stop_while_a_call_waits_for_the_snapshot() {
    if !enabled("stop_while_a_call_waits_for_the_snapshot") {
        return;
    }
    let mut a = agent("stop-early");
    let _load = Load::new();
    let n = number("LLM_PANEL_STOP_ROUNDS", 2);
    let mut bad = Vec::new();
    for i in 0..n {
        let sid = a.session(ApprovalMode::Review);
        a.say_to(&sid, "Please run scenario:wakelate");
        a.turn_done(&sid, 60);
        // the turn dsh starts when the helper is done wants to write, and waits
        let from = a.evs.len();
        a.until(60, |e| matches!(e, Ev::SnapshotNeeded { .. }));
        let waits = !a.project.join("woken.txt").exists();
        if let Err(e) = stop_and_look(&mut a, &sid, from, 0) {
            bad.push(format!("round {i}: {e}"));
        }
        // the note that comes too late
        if let Some(no) = a.since(from).iter().rev().find_map(|e| if let Ev::SnapshotNeeded { n, .. } = e { Some(*n) } else { None }) {
            a.send(Cmd::SnapshotTaken { session_id: sid.clone(), n: no, ok: true });
        }
        std::thread::sleep(Duration::from_millis(300));
        if !waits || a.project.join("woken.txt").exists() {
            bad.push(format!("round {i}: it ran (waited: {waits})"));
        }
        let _ = std::fs::remove_file(a.project.join("woken.txt"));
    }
    say(&format!("STOP a call that waits for the snapshot: {} of {n} read as stopped", n - bad.len().min(n)));
    assert!(bad.is_empty(), "{bad:#?}");
    a.watch.quit(Duration::from_secs(30));
}

/// A stopped plan and a stopped card read the same when the session is opened again.
#[test]
fn a_stopped_call_reads_as_not_run() {
    if !enabled("a_stopped_call_reads_as_not_run") {
        return;
    }
    let mut a = agent("stop-history");
    for (mode, message, tool) in [(ApprovalMode::Ask, "Please run scenario:lines\ntouch lines.txt", crate::SHELL), (ApprovalMode::Ask, "Please run scenario:patchin", "apply_patch"), (ApprovalMode::Plan, "Please plan a --name option", "exit_plan_mode"), (ApprovalMode::Ask, "Please run scenario:ask", "ask_user_question"), (ApprovalMode::Turbo, "Please run scenario:sleep secs 25", crate::SHELL)] {
        let from = a.evs.len();
        let sid = a.session(mode);
        a.say_to(&sid, message);
        let runs = mode == ApprovalMode::Turbo;
        a.until(60, move |e| matches!(e, Ev::PermissionRequest { .. } | Ev::Question { .. }) || runs && matches!(e, Ev::ToolExec { .. }));
        std::thread::sleep(Duration::from_millis(if runs { 500 } else { 0 }));
        a.send(Cmd::Cancel { session_id: sid.clone() });
        a.turn_done(&sid, 40);
        let live: Vec<_> = tool_dones(a.since(from)).into_iter().filter(|t| t.0 == tool).collect();
        a.send(Cmd::GetHistory { session_id: sid.clone() });
        let Ev::History { messages, .. } = a.until(30, |e| matches!(e, Ev::History { .. })) else { unreachable!() };
        let kept: Vec<&HistoryMessage> = messages.iter().filter(|m| m.tool.as_ref().is_some_and(|t| t.name == tool)).collect();
        say(&format!("STOPPED {tool}: live {live:?}, kept {:?}", kept.iter().map(|m| &m.content).collect::<Vec<_>>()));
        assert_eq!((live.len(), kept.len()), (1, 1));
        let want = if runs || tool != crate::SHELL && tool != "apply_patch" { "interrupted" } else { "The task was stopped, so this tool call was not run." };
        assert!(live[0].1.as_deref() == Some(want) && kept[0].content == format!("Error: {want}"));
        assert!(!a.project.join("lines.txt").exists() && !a.project.join("in.txt").exists());
    }
    a.watch.quit(Duration::from_secs(30));
}

/// Has the test's own dsh stand still, or go on.
pub fn stand_still(watch: &llm_panel_engine::dsh::watch::Engine, on: bool) {
    let pid = watch.view().pid;
    assert!(pid > 1);
    if llm_panel_engine::platform::WINDOWS {
        // (what Resource Monitor's "Suspend process" does)
        let code = format!("import ctypes as c; k = c.windll.kernel32; k.OpenProcess.restype = c.c_void_p; h = c.c_void_p(k.OpenProcess(0x800, 0, {pid})); r = c.windll.ntdll.{}(h); assert r == 0, r", if on { "NtSuspendProcess" } else { "NtResumeProcess" });
        assert!(std::process::Command::new(crate::PYTHON).args(["-I", "-c", &code]).status().unwrap().success());
        return;
    }
    assert!(std::process::Command::new("kill").args([if on { "-STOP" } else { "-CONT" }, &pid.to_string()]).status().unwrap().success());
}

/// dsh stands still (SIGSTOP) with a card open and doesn't answer Stop. For a while: the turn is stopped
/// once it goes on. For good: it's ended, and the screen says so. The call never runs.
#[test]
fn stop_when_dsh_doesnt_answer() {
    if !enabled("stop_when_dsh_doesnt_answer") {
        return;
    }
    let still = |a: &Agent, on: bool| stand_still(&a.watch, on);
    let mut a = start_with("stop-still", |_| {}, false, |_| {});
    a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
    let sid = a.session(ApprovalMode::Ask);
    let from = a.evs.len();
    a.say_to(&sid, "Please run scenario:patchin");
    card(&mut a, from);
    still(&a, true);
    let lines = log_lines();
    a.send(Cmd::Cancel { session_id: sid.clone() });
    too_late(&a, &sid, from);
    std::thread::sleep(Duration::from_secs(8));
    still(&a, false);
    let done = a.turn_done(&sid, 40);
    say(&format!("STOP while dsh stood still for 8 s: {done:?}; {:?}", a.since(from).iter().filter(|e| matches!(e, Ev::Error { .. })).collect::<Vec<_>>()));
    assert!(matches!(done, Ev::TurnDone { stop_reason: Some(StopReason::Interrupted), .. }), "{done:?}");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!a.project.join("in.txt").exists() && asked_since(lines) == 0);
    goes_on(&mut a);

    let from = a.evs.len();
    a.say_to(&sid, "Please run scenario:patchin");
    card(&mut a, from);
    still(&a, true);
    let pid = a.watch.view().pid;
    let t = Instant::now();
    a.send(Cmd::Cancel { session_id: sid.clone() });
    too_late(&a, &sid, from);
    let down = a.until(60, |e| matches!(e, Ev::EngineDown { .. }));
    say(&format!("STOP while dsh stands still for good: {down:?} after {:.1} s", t.elapsed().as_secs_f64()));
    assert!(matches!(&down, Ev::EngineDown { reason: DownReason::Exited, message } if message.contains("didn't stop")), "{down:?}");
    assert!(wait(20, || !llm_panel_engine::platform::proc::running(pid)), "dsh is still there");
    assert!(!a.project.join("in.txt").exists());
    a.watch.quit(Duration::from_secs(30));
}
