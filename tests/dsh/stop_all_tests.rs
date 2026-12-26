//! Stop stops all of it: what the agent hadn't read is in the composer and nowhere else, and the
//! subagents of the session end with the task. Part of `dsh_engine.rs`; see `stop_tests.rs` for
//! `LLM_PANEL_STOP_ROUNDS` and `LLM_PANEL_STOP_LOAD`.
use crate::backend::{Agent, agent, pump_until, screen};
use crate::stop_tests::{Load, asked_since, number, stand_still};
use crate::{enabled, log_lines, port_open, requests_since, say, tool_said, wait};
use llm_panel_engine::agent::{ApprovalMode, Cmd, Ev, PermissionDecision, StopReason};
use llm_panel_engine::code_state::{CodeState, Env, Item, Pic, StepState};
use llm_panel_engine::dsh::backend::Dsh;
use llm_panel_engine::dsh::gate::Gate;
use llm_panel_engine::dsh::mcp::Mcp;
use llm_panel_engine::dsh::settings::{self, Section, Settings};
use llm_panel_engine::dsh::watch::Engine;
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// Runs `round` as often as asked, and says how many went right.
pub fn count(what: &str, mut round: impl FnMut(usize) -> Result<(), String>) {
    let n = number("LLM_PANEL_STOP_ROUNDS", 2);
    let bad: Vec<String> = (0..n).filter_map(|i| round(i).err().map(|e| format!("round {i}: {e}"))).collect();
    say(&format!("STOP ALL {what}: {} of {n} right{}", n - bad.len(), bad.first().map(|b| format!("; {b}")).unwrap_or_default()));
    assert!(bad.is_empty(), "{what}: {bad:#?}");
}

pub fn same<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> Result<(), String> {
    if got == want { Ok(()) } else { Err(format!("{what}: {got:?}, not {want:?}")) }
}

// ----------------------------------------------------------------------- what the agent hadn't read

/// How often `words` stand in the newest request with tools since line `from`; `None`: there was none.
pub fn told(from: usize, words: &str) -> Option<usize> {
    let all = requests_since(from);
    let r = all.iter().rev().find(|r| r["body"]["tools"].as_array().is_some_and(|t| !t.is_empty()))?;
    Some(r["body"]["messages"].to_string().matches(words).count())
}

pub fn say_it(c: &mut CodeState, env: &Env, words: &str) {
    c.input = words.into();
    c.send(env);
}

/// A new session whose task runs a command.
pub fn at_a_command(c: &mut CodeState, env: &Env, task: &str) {
    c.leave_session();
    c.input.clear();
    c.pics.clear();
    say_it(c, env, task);
    assert!(pump_until(c, env, 60, |c| c.items.iter().any(|i| matches!(i, Item::Step(s) if s.name == crate::SHELL && s.state == StepState::Running))), "the command runs");
}

fn ended(c: &mut CodeState, env: &Env) -> Result<(), String> {
    if pump_until(c, env, 40, |c| !c.running) { Ok(()) } else { Err("the turn didn't end".into()) }
}

pub fn in_transcript(c: &CodeState, words: &str) -> usize {
    c.items.iter().filter(|i| matches!(i, Item::User { text, .. } if text.contains(words))).count()
}

/// The next message, and how often each of `words` reached the model with it.
pub fn next(c: &mut CodeState, env: &Env, text: Option<&str>, words: &[&str]) -> Result<Vec<usize>, String> {
    let from = log_lines();
    if let Some(t) = text {
        c.input = t.into();
        c.pics.clear();
    }
    c.send(env);
    if !pump_until(c, env, 40, |c| !c.running) {
        return Err("the next message's turn didn't end".into());
    }
    words.iter().map(|w| told(from, w).ok_or_else(|| "the model wasn't asked".to_string())).collect()
}

#[test]
fn a_message_the_agent_hadnt_read_is_only_in_the_composer() {
    if !enabled("a_message_the_agent_hadnt_read_is_only_in_the_composer") {
        return;
    }
    let (mut c, env, watch, _project) = screen(agent("stop-all-words"), ApprovalMode::Turbo);
    let _load = Load::new();
    // two of them, one with a picture, and a draft; then they're sent again, or not
    for again in [true, false] {
        count(if again { "unread messages, sent again" } else { "unread messages, not sent again" }, |i| {
            let (a, b) = (format!("NOTE-{again}-{i}-one"), format!("NOTE-{again}-{i}-two"));
            at_a_command(&mut c, &env, "Please run scenario:sleep secs 25");
            say_it(&mut c, &env, &a);
            c.pics = vec![Pic::new("image/png", PNG.into())];
            say_it(&mut c, &env, &b);
            c.input = "a draft".into();
            pump_until(&mut c, &env, 1, |_| false);
            let from = log_lines();
            c.cancel();
            ended(&mut c, &env)?;
            same("the composer", (c.input.clone(), c.pics.len()), (format!("{a}\n{b}\na draft"), 1))?;
            same("their rows", in_transcript(&c, "NOTE-"), 0)?;
            pump_until(&mut c, &env, 1, |c| c.running);
            same("asked by itself", (c.running, asked_since(from)), (false, 0))?;
            let text = if again { None } else { Some("Hello there") };
            same("in the next request", next(&mut c, &env, text, &[&a, &b])?, vec![again as usize; 2])
        });
    }
    // one sent just after Stop goes to the agent, by itself, and the unread one doesn't
    count("a message just after Stop", |i| {
        let (a, b) = (format!("NOTE-{i}-before"), format!("NOTE-{i}-after"));
        at_a_command(&mut c, &env, "Please run scenario:sleep secs 25");
        say_it(&mut c, &env, &a);
        pump_until(&mut c, &env, 1, |_| false);
        let from = log_lines();
        c.cancel();
        say_it(&mut c, &env, &b);
        if !pump_until(&mut c, &env, 40, |c| !c.running && asked_since(from) > 0) {
            return Err(format!("it didn't go: running {}, composer {:?}", c.running, c.input));
        }
        same("in the request", (told(from, &a), told(from, &b)), (Some(0), Some(1)))?;
        same("the composer", c.input.as_str(), a.as_str())?;
        same("the rows", (in_transcript(&c, &a), in_transcript(&c, &b)), (0, 1))
    });
    watch.quit(Duration::from_secs(30));
}

/// Stop at the very moment the agent reads a message: it's in the conversation or in the composer,
/// never in both, never in neither. The same for the message a task starts with.
#[test]
fn a_message_read_as_stop_comes_is_in_one_place() {
    if !enabled("a_message_read_as_stop_comes_is_in_one_place") {
        return;
    }
    let (mut c, env, watch, _project) = screen(agent("stop-all-moment"), ApprovalMode::Turbo);
    let _load = Load::new();
    let mut seen = [0, 0];
    let mut one_place = |c: &mut CodeState, a: &str| -> Result<(), String> {
        ended(c, &env)?;
        let (row, box_) = (in_transcript(c, a), c.input.matches(a).count());
        same("transcript and composer", row + box_, 1)?;
        seen[box_] += 1;
        same("in the next request", next(c, &env, Some("Hello there"), &[a])?, vec![row])
    };
    count("a steer read as Stop comes", |i| {
        let a = format!("NOTE-{i}-moment");
        at_a_command(&mut c, &env, "Please run scenario:sleep secs 1");
        say_it(&mut c, &env, &a);
        // (the command ends after a second: from a little before to a little after)
        let at = Instant::now() + Duration::from_millis(850 + (i as u64 * 37) % 370);
        while Instant::now() < at {
            c.pump(&env);
            std::thread::sleep(Duration::from_millis(2));
        }
        c.cancel();
        one_place(&mut c, &a)
    });
    count("the task's own message, stopped at once", |i| {
        let a = format!("NOTE-{i}-first");
        c.leave_session();
        // (a session that's there already: the message is what's stopped, not the session's making)
        say_it(&mut c, &env, "Hello");
        pump_until(&mut c, &env, 40, |c| !c.running);
        say_it(&mut c, &env, &format!("{a} scenario:silent secs 20"));
        let at = Instant::now() + Duration::from_millis((i as u64 * 7) % 80);
        while Instant::now() < at {
            c.pump(&env);
            std::thread::sleep(Duration::from_millis(1));
        }
        c.cancel();
        one_place(&mut c, &a)
    });
    say(&format!("STOP ALL at the moment of reading: {} read, {} back in the composer", seen[0], seen[1]));
    watch.quit(Duration::from_secs(30));
}

// ----------------------------------------------------------------------- subagents

/// Requests of subagents told to do `what` since line `from`.
pub fn helpers_asked(from: usize, what: &str) -> usize {
    let own = format!("Please run scenario:{what}");
    requests_since(from).iter().filter(|r| r["body"]["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "user" && m["content"].to_string().contains(&own)))).count()
}

/// Sessions with a turn on its way.
fn working(a: &Agent) -> usize {
    let v = a.watch.client().unwrap().call("session/list", json!({"_request": {}}), Duration::from_secs(20)).unwrap();
    let v = v.get("value").cloned().unwrap_or(v);
    v["items"].as_array().expect("a list").iter().filter(|i| i["running"] == true).count()
}

pub fn left(p: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(p).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("child") || n == "woken.txt").collect();
    v.sort();
    for f in &v {
        let _ = std::fs::remove_file(p.join(f));
    }
    v
}

struct Kind {
    what: &'static str,
    mode: ApprovalMode,
    task: &'static str,
    /// What the subagents do, and how many requests of theirs come before Stop.
    does: &'static str,
    asked: usize,
    /// Cards of theirs that are open at Stop.
    cards: usize,
}

/// Starts the task, waits until its subagents are at it, stops it, and looks for what goes on.
fn helpers_stopped(a: &mut Agent, k: &Kind) -> Result<(), String> {
    let sid = a.session(k.mode);
    let (from, lines) = (a.evs.len(), log_lines());
    a.say_to(&sid, k.task);
    let (mut seen, mut open, mut own) = (from, 0, false);
    let end = Instant::now() + Duration::from_secs(60);
    while !(own && open >= k.cards && helpers_asked(lines, k.does) >= k.asked) {
        if Instant::now() > end {
            return Err(format!("never got there: own command {own}, {open} cards, {} requests", helpers_asked(lines, k.does)));
        }
        a.until_or(0, |_| false);
        for e in a.evs[seen..].to_vec() {
            match e {
                Ev::PermissionRequest { input, .. } if input.as_ref().is_some_and(|i| i["command"].as_str().is_some_and(|c| c.contains("by the helper"))) => open += 1,
                Ev::PermissionRequest { session_id, request_id, .. } => a.send(Cmd::PermissionResponse { session_id, request_id, decision: PermissionDecision::Allow }),
                Ev::ToolExec { name, .. } if name == crate::SHELL => own = true,
                _ => {}
            }
        }
        seen = a.evs.len();
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
    a.until_or(0, |_| false);
    let (at, lines) = (a.evs.len(), log_lines());
    a.send(Cmd::Cancel { session_id: sid.clone() });
    let done = a.turn_done(&sid, 40);
    if !matches!(done, Ev::TurnDone { stop_reason: Some(StopReason::Interrupted), .. }) {
        return Err(format!("ended as {done:?}"));
    }
    // (longer than what they were at takes)
    a.until_or(4, |_| false);
    let turns = a.since(at).iter().filter(|e| matches!(e, Ev::SoftInterruptInjected { .. })).count();
    let cards = a.since(at).iter().filter(|e| matches!(e, Ev::PermissionRequest { .. })).count();
    same("files, turns by itself, cards, requests, sessions at work", (left(&a.project), turns, cards, asked_since(lines), working(a)), (vec![], 0, 0, 0, 0))?;
    // the next message: one turn, and the agent knows what became of them
    let (at, lines) = (a.evs.len(), log_lines());
    a.say_to(&sid, "Thanks, a short answer please");
    let done = a.turn_done(&sid, 60);
    a.until_or(1, |_| false);
    let ends = a.since(at).iter().filter(|e| matches!(e, Ev::TurnDone { .. })).count();
    if !matches!(done, Ev::TurnDone { success: Some(true), .. }) || ends != 1 || a.since(at).iter().any(|e| matches!(e, Ev::Error { .. })) {
        return Err(format!("the next message: {done:?}, {ends} turns"));
    }
    match told(lines, "was stopped before it finished") {
        Some(n) if n > 0 => Ok(()),
        n => Err(format!("the agent isn't told that they were stopped: {n:?}")),
    }
}

/// Subagents of subagents: dsh's limit is one level.
pub fn deeper(a: &Agent) {
    let client = a.watch.client().unwrap();
    let sub = Settings::read(&client).unwrap().section(Section::Subagents).clone();
    settings::save(&client, &sub, "maxDepth", &json!(2), None, None).expect("save");
}

fn kinds(name: &str, all: &[Kind]) {
    if !enabled(name) {
        return;
    }
    let mut a = agent(&format!("stop-all-{}", &name[..12]));
    if all.iter().any(|k| k.does == "childwrite as 9") {
        deeper(&a);
    }
    let _load = Load::new();
    for k in all {
        count(k.what, |_| helpers_stopped(&mut a, k));
    }
    a.watch.quit(Duration::from_secs(30));
}

#[test]
fn helpers_end_at_a_command() {
    kinds("helpers_end_at_a_command", &[
        Kind { what: "a subagent in a command", mode: ApprovalMode::Turbo, task: "Please run scenario:helpers", does: "childwrite", asked: 1, cards: 0 },
        Kind { what: "three subagents in commands", mode: ApprovalMode::Turbo, task: "Please run scenario:helpers times 3", does: "childwrite", asked: 3, cards: 0 },
    ]);
}

#[test]
fn waiting_helpers_end() {
    kinds("waiting_helpers_end", &[
        Kind { what: "two subagents that wait for cards", mode: ApprovalMode::Ask, task: "Please run scenario:helpers times 2", does: "childwrite", asked: 2, cards: 2 },
        Kind { what: "a subagent whose model hasn't answered", mode: ApprovalMode::Turbo, task: "Please run scenario:helpers do silent secs 3", does: "silent", asked: 1, cards: 0 },
    ]);
}

#[test]
fn nested_helpers_end() {
    kinds("nested_helpers_end", &[
        Kind { what: "a subagent's own subagent", mode: ApprovalMode::Turbo, task: "Please run scenario:helpers do childnest", does: "childwrite as 9", asked: 1, cards: 0 },
    ]);
}

/// A session taken back a turn is another one to dsh, but not to the user: Stop ends the subagents from
/// before that too.
#[test]
fn a_rewound_sessions_helpers_end() {
    if !enabled("a_rewound_sessions_helpers_end") {
        return;
    }
    let mut a = agent("stop-all-rewound");
    let _load = Load::new();
    count("a subagent from before a rewind", |_| {
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Hello");
        a.turn_done(&sid, 60);
        let from = log_lines();
        a.say_to(&sid, "Please run scenario:wakeup secs 6");
        a.turn_done(&sid, 60);
        same("it's at it", wait(20, || helpers_asked(from, "childwrite") > 0), true)?;
        a.send(Cmd::Rewind { session_id: sid.clone(), message_index: 2 });
        let e = a.until(30, |e| matches!(e, Ev::Error { .. } | Ev::Ok));
        same("rewound", matches!(e, Ev::Ok), true)?;
        a.say_to(&sid, "Please run scenario:sleep secs 25");
        a.until(30, |e| matches!(e, Ev::ToolExec { name, .. } if name == crate::SHELL));
        same("it still is", working(&a), 2)?;
        a.send(Cmd::Cancel { session_id: sid.clone() });
        a.turn_done(&sid, 40);
        a.until_or(6, |_| false);
        same("files, sessions at work", (left(&a.project), working(&a)), (vec![], 0))
    });
    a.watch.quit(Duration::from_secs(30));
}

/// Stop while they're being made: from the first call on.
#[test]
fn helpers_just_being_made_end() {
    if !enabled("helpers_just_being_made_end") {
        return;
    }
    let mut a = agent("stop-all-made");
    let _load = Load::new();
    count("subagents just being made", |i| {
        let sid = a.session(ApprovalMode::Turbo);
        a.say_to(&sid, "Please run scenario:helpers times 3");
        a.until(60, |e| matches!(e, Ev::ToolExec { name, .. } if name == "subagent"));
        std::thread::sleep(Duration::from_millis((i as u64 * 11) % 160));
        a.until_or(0, |_| false);
        let at = a.evs.len();
        a.send(Cmd::Cancel { session_id: sid.clone() });
        let done = a.turn_done(&sid, 40);
        same("ended as stopped", matches!(done, Ev::TurnDone { stop_reason: Some(StopReason::Interrupted), .. }), true)?;
        a.until_or(3, |_| false);
        let turns = a.since(at).iter().filter(|e| matches!(e, Ev::SoftInterruptInjected { .. })).count();
        same("files, turns by itself, sessions at work", (left(&a.project), turns, working(&a)), (vec![], 0, 0))
    });
    a.watch.quit(Duration::from_secs(30));
}

/// Another session's subagent goes on and its result starts that session's turn; a server the agent left
/// running stays; and the stopped session can have subagents again.
#[test]
fn stop_leaves_the_rest_alone() {
    if !enabled("stop_leaves_the_rest_alone") {
        return;
    }
    let mut a = agent("stop-all-rest");
    let _load = Load::new();
    let port = 18931;
    let first = a.session(ApprovalMode::Turbo);
    a.say_to(&first, &format!("Please run scenario:bgserver port {port}"));
    a.turn_done(&first, 60);
    assert!(wait(20, || port_open(port)), "the server is up");
    count("another session's subagent, and a server", |_| {
        let other = a.session(ApprovalMode::Turbo);
        let from = log_lines();
        a.say_to(&other, "Please run scenario:wakeup");
        a.turn_done(&other, 60);
        same("the other's subagent is at it", wait(20, || helpers_asked(from, "childwrite") > 0), true)?;
        let from = log_lines();
        a.say_to(&first, "Please run scenario:helpers secs 1");
        same("the subagent is at it", wait(20, || helpers_asked(from, "childwrite as 1") > 0), true)?;
        a.send(Cmd::Cancel { session_id: first.clone() });
        a.turn_done(&first, 40);
        // the other session's own turn, started by its subagent's result
        let theirs = a.turn_done(&other, 40);
        same("the other's turn", matches!(theirs, Ev::TurnDone { success: Some(true), .. }), true)?;
        same("files", left(&a.project), vec!["child.txt".to_string(), "woken.txt".to_string()])?;
        same("the server", port_open(port), true)?;
        // a subagent in the stopped session works as before
        let from = log_lines();
        a.say_to(&first, "Please run scenario:delegate");
        a.turn_done(&first, 60);
        let said = tool_said(from, "scenario:delegate");
        same("a new subagent", said.contains("started subagent"), true).map_err(|e| format!("{e}: {said}"))?;
        // (its result comes back in a turn by itself, as ever)
        a.until_or(10, |e| matches!(e, Ev::SoftInterruptInjected { .. })).ok_or("its result never came back")?;
        a.turn_done(&first, 60);
        Ok(())
    });
    a.watch.quit(Duration::from_secs(30));
}

// ----------------------------------------------------------------------- the screen, and the other ways to stop

/// What the steps that started subagents say of them.
fn helper_rows(c: &CodeState) -> Vec<String> {
    c.items.iter().filter_map(|i| if let Item::Step(s) = i { Some(s).filter(|s| s.name == "subagent").map(|s| s.background.as_ref().map(|b| b.text.clone()).unwrap_or_default()) } else { None }).collect()
}

/// The subagents' steps say that they were stopped, at once and when the session is opened again, and
/// a review ends with them.
#[test]
fn stopped_helpers_show_as_stopped() {
    if !enabled("stopped_helpers_show_as_stopped") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("stop-all-shown"), ApprovalMode::Review);
    let _load = Load::new();
    count("stopped subagents on the screen, in Review", |_| {
        let from = log_lines();
        at_a_command(&mut c, &env, "Please run scenario:helpers times 2 secs 3");
        same("both at it", pump_until(&mut c, &env, 20, |_| helpers_asked(from, "childwrite") >= 2), true)?;
        pump_until(&mut c, &env, 1, |_| false);
        c.cancel();
        ended(&mut c, &env)?;
        let two = vec!["stopped".to_string(); 2];
        pump_until(&mut c, &env, 5, |c| helper_rows(c) == two && !c.review.armed);
        same("live, the review", (helper_rows(&c), c.review.armed), (two.clone(), false))?;
        let sid = c.session.clone().unwrap();
        c.leave_session();
        c.resume(sid);
        pump_until(&mut c, &env, 20, |c| !helper_rows(c).is_empty());
        same("opened again", helper_rows(&c), two)?;
        pump_until(&mut c, &env, 3, |c| c.running);
        same("by itself, files", (c.running, left(&project)), (false, vec![]))
    });
    watch.quit(Duration::from_secs(30));
}

/// The loop guard's stop is the same: the subagent ends, and an unread message comes back.
#[test]
fn the_loop_guard_stops_all_of_it() {
    if !enabled("the_loop_guard_stops_all_of_it") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("stop-all-loop"), ApprovalMode::Turbo);
    let _load = Load::new();
    let mut back = 0;
    count("the loop guard's stop", |i| {
        let a = format!("NOTE-{i}-loop");
        let from = log_lines();
        at_a_command(&mut c, &env, "Please run scenario:helploop secs 1");
        same("the subagent is at it", pump_until(&mut c, &env, 20, |_| helpers_asked(from, "childwrite") > 0), true)?;
        // (sent as it goes round, so it's read or not)
        same("it goes round", pump_until(&mut c, &env, 20, |c| c.stuck.as_ref().is_some_and(|s| s.1 >= 2) || !c.running), true)?;
        if c.running {
            say_it(&mut c, &env, &a);
        }
        ended(&mut c, &env)?;
        pump_until(&mut c, &env, 1, |_| false);
        let (row, box_) = (in_transcript(&c, &a), c.input.matches(&a).count());
        same("transcript and composer", row + box_, 1)?;
        back += box_;
        pump_until(&mut c, &env, 4, |c| c.running);
        same("by itself, files, the subagent", (c.running, left(&project), helper_rows(&c)), (false, vec![], vec!["stopped".to_string()]))?;
        same("in the next request", next(&mut c, &env, Some("Hello there"), &[&a])?, vec![row])
    });
    say(&format!("STOP ALL by the loop guard: {back} came back to the composer"));
    watch.quit(Duration::from_secs(30));
}

/// A session left at work: its task and its subagents stop, and what it hadn't read is in the composer.
#[test]
fn leaving_a_session_loses_nothing() {
    if !enabled("leaving_a_session_loses_nothing") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("stop-all-left"), ApprovalMode::Turbo);
    let _load = Load::new();
    count("a session left at work", |i| {
        let a = format!("NOTE-{i}-left");
        at_a_command(&mut c, &env, "Please run scenario:helpers secs 2");
        say_it(&mut c, &env, &a);
        pump_until(&mut c, &env, 1, |_| false);
        let sid = c.session.clone().unwrap();
        c.leave_session();
        pump_until(&mut c, &env, 10, |c| !c.input.is_empty());
        same("the composer", c.input.as_str(), a.as_str())?;
        pump_until(&mut c, &env, 3, |_| false);
        same("files", left(&project), vec![])?;
        c.resume(sid);
        pump_until(&mut c, &env, 20, |c| !c.items.is_empty());
        // (the end of the turn it was left in comes only now; a message sent before it reads as ended at once,
        // though it goes on: seen under load, in CLAUDE.md's "Seen and left")
        pump_until(&mut c, &env, 1, |_| false);
        same("in the next request", next(&mut c, &env, Some("Hello there"), &[&a])?, vec![0])
    });
    watch.quit(Duration::from_secs(30));
}

/// dsh stands still for a while: Stop holds once it goes on.
#[test]
fn a_dsh_that_stood_still_stops_all_of_it() {
    if !enabled("a_dsh_that_stood_still_stops_all_of_it") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("stop-all-still"), ApprovalMode::Turbo);
    let _load = Load::new();
    count("dsh stood still for 7 s", |i| {
        let a = format!("NOTE-{i}-still");
        at_a_command(&mut c, &env, "Please run scenario:helpers secs 12");
        say_it(&mut c, &env, &a);
        pump_until(&mut c, &env, 1, |_| false);
        let from = log_lines();
        // (what a command that runs already does meanwhile, nobody can stop)
        stand_still(&watch, true);
        c.cancel();
        std::thread::sleep(Duration::from_secs(7));
        stand_still(&watch, false);
        ended(&mut c, &env)?;
        pump_until(&mut c, &env, 3, |_| false);
        same("composer, rows, files, asked, subagent", (c.input.as_str(), in_transcript(&c, &a), left(&project), asked_since(from), helper_rows(&c)), (a.as_str(), 0, vec![], 0, vec!["stopped".to_string()]))?;
        same("in the next request", next(&mut c, &env, Some("Hello there"), &[&a])?, vec![0])
    });
    watch.quit(Duration::from_secs(30));
}

/// A new backend on the same dsh engine, as the app's Try again makes it.
pub fn try_again(c: &mut CodeState, watch: &Arc<Engine>, gate: &Arc<Gate>, mcp: &Arc<Mcp>, project: &Path) {
    (c.reattach, c.engine, c.down) = (c.session.take(), None, None);
    (c.stops, c.steered) = (0, 0);
    let approvals = project.with_file_name("dsh-code").join("approvals.json");
    c.engine = Some(llm_panel_engine::agent::Engine::start(Box::new(Dsh::new(watch.clone(), gate.clone(), approvals, mcp.clone()).by_the_mode()), Default::default()));
    c.server = None;
}

/// It stands still for good, so it's ended: the next one doesn't have the message that the composer has back.
#[test]
fn a_dsh_ended_at_stop_keeps_no_message() {
    if !enabled("a_dsh_ended_at_stop_keeps_no_message") {
        return;
    }
    let a = agent("stop-all-gone");
    let (gate, mcp) = (a.gate.clone(), a.mcp.clone());
    let (mut c, env, watch, project) = screen(a, ApprovalMode::Turbo);
    let _load = Load::new();
    count("dsh stood still for good", |i| {
        let a = format!("NOTE-{i}-gone");
        at_a_command(&mut c, &env, "Please run scenario:helpers secs 40");
        say_it(&mut c, &env, &a);
        pump_until(&mut c, &env, 1, |_| false);
        let pid = watch.view().pid;
        stand_still(&watch, true);
        c.cancel();
        same("dsh is ended", pump_until(&mut c, &env, 60, |c| c.down.is_some()), true)?;
        same("composer, rows", (c.input.as_str(), in_transcript(&c, &a)), (a.as_str(), 0))?;
        same("it's gone", wait(20, || !llm_panel_engine::platform::proc::running(pid) && watch.view().pid != pid), true)?;
        try_again(&mut c, &watch, &gate, &mcp, &project);
        same("dsh is up again", pump_until(&mut c, &env, 60, |c| c.server.is_some() && c.session.is_some()), true)?;
        pump_until(&mut c, &env, 30, |c| !c.items.is_empty());
        pump_until(&mut c, &env, 3, |c| c.running);
        same("by itself, files", (c.running, left(&project)), (false, vec![]))?;
        same("in the next request", next(&mut c, &env, Some("Hello there"), &[&a])?, vec![0])
    });
    watch.quit(Duration::from_secs(30));
}

/// A command the agent left running in the background goes on after Stop, and dsh tells the agent of its end
/// in a turn by itself, as it does without a Stop: that's how dsh is meant to work.
#[test]
fn a_background_command_outlives_stop_and_its_end_is_told() {
    if !enabled("a_background_command_outlives_stop_and_its_end_is_told") {
        return;
    }
    let mut a = agent("stop-all-background");
    let sid = a.session(ApprovalMode::Turbo);
    a.say_to(&sid, "Please run scenario:bgexit secs 9");
    a.turn_done(&sid, 60);
    a.say_to(&sid, "Please run scenario:sleep secs 25");
    a.until(30, |e| matches!(e, Ev::ToolExec { name, .. } if name == crate::SHELL));
    let at = a.evs.len();
    a.send(Cmd::Cancel { session_id: sid.clone() });
    a.turn_done(&sid, 40);
    assert!(a.until_or(2, |e| matches!(e, Ev::ToolBackground { .. } | Ev::SoftInterruptInjected { .. })).is_none(), "it runs still");
    a.until(20, |e| matches!(e, Ev::SoftInterruptInjected { point, .. } if point == "turn_start"));
    a.turn_done(&sid, 40);
    let end = a.since(at).iter().find_map(|e| if let Ev::ToolBackground { background, .. } = e { Some(background.clone()) } else { None }).expect("its end");
    say(&format!("STOP ALL a background command: {end:?}"));
    assert_eq!(end.exit_code, Some(3));
    a.watch.quit(Duration::from_secs(30));
}
