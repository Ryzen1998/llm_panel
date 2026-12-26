//! Subagents at work once the task has ended, whose sessions are listed, and messages no agent had read
//! when LocalLM quit. Part of `dsh_engine.rs`; `stop_tests.rs` has `LLM_PANEL_STOP_ROUNDS` and
//! `LLM_PANEL_STOP_LOAD`.
use crate::backend::{agent, pump_until, screen};
use crate::stop_all_tests::{PNG, at_a_command, count, deeper, helpers_asked, in_transcript, left, next, same, say_it, told, try_again};
use crate::stop_tests::{Load, asked_since, stand_still};
use crate::{enabled, log_lines, say, wait};
use llm_panel_engine::agent::{ApprovalMode, Cmd, Ev, PermissionDecision};
use llm_panel_engine::code_state::{CodeState, Env, Item, Pic, StepState};
use llm_panel_engine::dsh::procs::{Kind, Row, Status};
use llm_panel_engine::dsh::watch::{DshState, Engine};
use llm_panel_engine::platform;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

// ----------------------------------------------------------------------- subagents after the turn

fn rows(w: &Engine) -> Vec<Row> {
    w.view().rows.into_iter().filter(|r| r.kind == Kind::Helper).collect()
}

fn statuses(w: &Engine) -> Vec<Status> {
    rows(w).iter().map(|r| r.status).collect()
}

/// A new session whose turn has ended with `n` subagents at work, each at its command (or its card).
fn after_the_turn(c: &mut CodeState, env: &Env, watch: &Engine, task: &str, n: usize) -> Result<(), String> {
    c.leave_session();
    c.input.clear();
    watch.clear_ended();
    let from = log_lines();
    say_it(c, env, task);
    let there = pump_until(c, env, 60, |c| !c.running && c.session.is_some() && c.helpers.len() == n && helpers_asked(from, "child") >= n);
    same("the turn is over with its subagents at work", there, true).map_err(|e| format!("{e}: running {}, {:?}", c.running, c.helpers))
}

/// The turn is over and a subagent works on: the screen has it, the Running list has it, and the composer's
/// Stop ends it for good. The agent hears of it with the next message.
#[test]
fn helpers_after_the_turn_show_and_stop() {
    if !enabled("helpers_after_the_turn_show_and_stop") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("helpers-after"), ApprovalMode::Turbo);
    let _load = Load::new();
    count("subagents after the turn, the composer's Stop", |_| {
        after_the_turn(&mut c, &env, &watch, "Please run scenario:after times 2 secs 6", 2)?;
        wait(3, || rows(&watch).len() == 2);
        let r = rows(&watch);
        same("the rows", r.iter().map(|r| (r.label.as_str(), r.status, r.project == project.to_string_lossy())).collect(), vec![("Part 1", Status::Running, true), ("Part 2", Status::Running, true)])?;
        same("since", r.iter().zip(&c.helpers).all(|(r, h)| r.started_ms == h.since_ms && h.since_ms > 1_600_000_000_000), true)?;
        same("the quit prompt", watch.view().quit_note().is_some_and(|n| n.contains("2 subagents")), true)?;
        same("the engine stays", c.quiet(), false)?;
        // neither another session nor Rewind while they work
        let sid = c.session.clone();
        c.take_out();
        c.new_session();
        c.rewind();
        same("the session", (c.session == sid, c.take_out().len()), (true, 2))?;
        let from = log_lines();
        c.cancel();
        same("stopping", c.helpers_stopping, true)?;
        same("gone", pump_until(&mut c, &env, 15, |c| c.helpers.is_empty()), true)?;
        wait(3, || watch.view().counts().alive == 0);
        same("how they ended", statuses(&watch), vec![Status::Stopped; 2])?;
        let again = pump_until(&mut c, &env, 6, |c| c.running);
        same("by itself, files, asked", (again, left(&project), asked_since(from)), (false, vec![], 0))?;
        same("the engine may go", (c.quiet(), c.stops, c.helpers_stopping), (true, 0, false))?;
        same("the agent is told", next(&mut c, &env, Some("Thanks"), &["was stopped before it finished"])?[0] > 0, true)
    });
    watch.quit(Duration::from_secs(30));
}

/// One of two is stopped by its row: the other goes on, its result starts a turn, and that turn is shown
/// as running and stops like any other. Both by their rows: nothing starts.
#[test]
fn a_helpers_row_stops_that_one() {
    if !enabled("a_helpers_row_stops_that_one") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("helpers-row"), ApprovalMode::Turbo);
    let _load = Load::new();
    count("one subagent of two, by its row", |_| {
        after_the_turn(&mut c, &env, &watch, "Please run scenario:after times 2 secs 5", 2)?;
        wait(3, || rows(&watch).len() == 2);
        watch.stop(&rows(&watch)[0].id);
        same("it's gone", pump_until(&mut c, &env, 15, |c| c.helpers.len() == 1), true)?;
        wait(3, || statuses(&watch)[0] == Status::Stopped);
        same("the rows", statuses(&watch), vec![Status::Stopped, Status::Running])?;
        // (dsh tells the agent at once, as it does when one ends: a turn, then the other's)
        same("the other's end", pump_until(&mut c, &env, 30, |c| c.helpers.is_empty()), true)?;
        same("its turn", pump_until(&mut c, &env, 20, |c| !c.running && c.quiet()), true)?;
        same("how they ended", statuses(&watch), vec![Status::Stopped, Status::Exited(None)])?;
        same("the files", left(&project), vec!["child-2.txt".to_string(), "woken.txt".to_string()])
    });
    count("Stop all", |_| {
        after_the_turn(&mut c, &env, &watch, "Please run scenario:after times 2 secs 6", 2)?;
        wait(3, || rows(&watch).len() == 2);
        let from = log_lines();
        watch.stop_all();
        same("gone", pump_until(&mut c, &env, 15, |c| c.helpers.is_empty()), true)?;
        let again = pump_until(&mut c, &env, 6, |c| c.running);
        same("by itself, files, asked", (again, left(&project), asked_since(from)), (false, vec![], 0))?;
        same("how they ended", statuses(&watch), vec![Status::Stopped; 2])
    });
    // (one after the other, each by its row)
    count("both, by their rows", |_| {
        after_the_turn(&mut c, &env, &watch, "Please run scenario:after times 2 secs 6", 2)?;
        wait(3, || rows(&watch).len() == 2);
        for r in rows(&watch) {
            watch.stop(&r.id);
        }
        same("gone", pump_until(&mut c, &env, 15, |c| c.helpers.is_empty()), true)?;
        same("over", pump_until(&mut c, &env, 20, |c| !c.running && c.quiet()), true)?;
        same("their files", left(&project).iter().any(|f| f.starts_with("child")), false)?;
        same("how they ended", statuses(&watch), vec![Status::Stopped; 2])
    });
    watch.quit(Duration::from_secs(30));
}

/// It ends by itself with Chat on the screen, as the app does it: the engine stays until the agent has had
/// its turn. That turn is running on the screen, and Stop ends it.
#[test]
fn a_helpers_result_starts_a_turn_that_shows() {
    if !enabled("a_helpers_result_starts_a_turn_that_shows") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("helpers-result"), ApprovalMode::Turbo);
    let _load = Load::new();
    count("a result's turn", |i| {
        after_the_turn(&mut c, &env, &watch, "Please run scenario:after secs 1", 1)?;
        // from here on never quiet until the turn it starts is over
        let mut gap = false;
        let ran = pump_until(&mut c, &env, 20, |c| c.running || c.quiet());
        gap |= !c.running;
        same("a turn by itself, no gap before it", (ran, gap), (true, false))?;
        if i % 2 == 1 {
            c.cancel();
            same("stopped", pump_until(&mut c, &env, 20, |c| !c.running), true)?;
            same("its end", matches!(c.items.last(), Some(Item::End { ok: false, .. })), true)?;
        } else {
            same("over", pump_until(&mut c, &env, 20, |c| !c.running), true)?;
            same("the files", left(&project), vec!["child.txt".to_string(), "woken.txt".to_string()].into_iter().map(|f| f.replace("child.", "child-1.")).collect())?;
        }
        left(&project);
        // (dsh says that it ended just after it woke the agent; a quick Stop comes in between)
        wait(3, || watch.view().counts().alive == 0);
        same("its row", statuses(&watch), vec![Status::Exited(None)])
    });
    watch.quit(Duration::from_secs(30));
}

/// The turn's end leaves a subagent's card up; the answer counts, and the step says how the call ended.
/// Stop takes the card away.
#[test]
fn a_helpers_card_outlives_the_turn() {
    if !enabled("a_helpers_card_outlives_the_turn") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("helpers-card"), ApprovalMode::Ask);
    let _load = Load::new();
    let step = |c: &CodeState| c.items.iter().rev().find_map(|i| if let Item::Step(s) = i { Some(s).filter(|s| s.helper.is_some()).map(|s| (s.state, s.request.is_some())) } else { None });
    for stop in [false, true] {
        count(if stop { "a card, then Stop" } else { "a card, answered" }, |_| {
            after_the_turn(&mut c, &env, &watch, "Please run scenario:after secs 1", 1)?;
            same("its card", pump_until(&mut c, &env, 20, |c| c.waiting().is_some()), true)?;
            pump_until(&mut c, &env, 1, |_| false);
            same("still up, no turn", (c.waiting().is_some(), c.running, step(&c)), (true, false, Some((StepState::Waiting, true))))?;
            if stop {
                c.cancel();
                same("gone", pump_until(&mut c, &env, 15, |c| c.helpers.is_empty()), true)?;
                same("the step", (step(&c), c.waiting()), (Some((StepState::Denied, false)), None))?;
                let again = pump_until(&mut c, &env, 4, |c| c.running);
                return same("by itself, files", (again, left(&project)), (false, vec![]));
            }
            c.answer(c.waiting().unwrap(), PermissionDecision::Allow);
            same("it ended", pump_until(&mut c, &env, 20, |c| step(c) == Some((StepState::Done, false))), true).map_err(|e| format!("{e}: {:?}", step(&c)))?;
            // the agent's own turn wants a card too
            same("the agent's card", pump_until(&mut c, &env, 30, |c| c.running && c.waiting().is_some()), true)?;
            c.answer(c.waiting().unwrap(), PermissionDecision::Deny);
            same("over", pump_until(&mut c, &env, 30, |c| !c.running), true)?;
            same("files", left(&project), vec!["child-1.txt".to_string()])
        });
    }
    watch.quit(Duration::from_secs(30));
}

/// A subagent's own subagent has a row too, and ends with it.
#[test]
fn a_helpers_helper_shows_and_ends_with_it() {
    if !enabled("a_helpers_helper_shows_and_ends_with_it") {
        return;
    }
    let a = agent("helpers-nested");
    deeper(&a);
    let (mut c, env, watch, project) = screen(a, ApprovalMode::Turbo);
    let _load = Load::new();
    count("a subagent's subagent", |_| {
        after_the_turn(&mut c, &env, &watch, "Please run scenario:after do childnest", 1).or_else(|e| if c.helpers.len() == 2 { Ok(()) } else { Err(e) })?;
        same("both", pump_until(&mut c, &env, 20, |c| c.helpers.len() == 2), true)?;
        wait(3, || rows(&watch).len() == 2);
        same("the rows", rows(&watch).iter().map(|r| r.label.clone()).collect(), vec!["Part 1".to_string(), "Write a file".to_string()])?;
        watch.stop(&rows(&watch)[0].id);
        same("both gone", pump_until(&mut c, &env, 15, |c| c.helpers.is_empty()), true)?;
        let again = pump_until(&mut c, &env, 5, |c| c.running);
        same("by itself, files", (again, left(&project)), (false, vec![]))?;
        same("how they ended", statuses(&watch), vec![Status::Stopped; 2])
    });
    watch.quit(Duration::from_secs(30));
}

/// A message while a subagent works after the turn starts a turn as ever, and the subagent goes on.
#[test]
fn a_message_while_a_helper_works() {
    if !enabled("a_message_while_a_helper_works") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("helpers-message"), ApprovalMode::Turbo);
    let _load = Load::new();
    count("a message meanwhile", |_| {
        after_the_turn(&mut c, &env, &watch, "Please run scenario:after secs 6", 1)?;
        let from = log_lines();
        say_it(&mut c, &env, "Hello there");
        same("it's on", c.running, true)?;
        same("answered", pump_until(&mut c, &env, 20, |c| !c.running), true)?;
        same("the subagent, the request", (c.helpers.len(), told(from, "Hello there")), (1, Some(1)))?;
        same("its result's turn", pump_until(&mut c, &env, 20, |c| c.running), true)?;
        same("over", pump_until(&mut c, &env, 20, |c| c.quiet()), true)?;
        same("its file", left(&project).contains(&"child-1.txt".to_string()), true)
    });
    watch.quit(Duration::from_secs(30));
}

/// dsh dies with a subagent at work: it's gone from the screen, its row ended as stopped. After Try again
/// there is none.
#[test]
fn helpers_end_with_dsh() {
    if !enabled("helpers_end_with_dsh") {
        return;
    }
    let a = agent("helpers-died");
    let (gate, mcp) = (a.gate.clone(), a.mcp.clone());
    let (mut c, env, watch, project) = screen(a, ApprovalMode::Ask);
    let _load = Load::new();
    count("dsh died", |_| {
        after_the_turn(&mut c, &env, &watch, "Please run scenario:after secs 20", 1)?;
        same("its card", pump_until(&mut c, &env, 20, |c| c.waiting().is_some()), true)?;
        wait(3, || rows(&watch).len() == 1);
        platform::proc::signal(watch.view().pid, platform::Sig::Kill);
        same("down", pump_until(&mut c, &env, 20, |c| c.down.is_some()), true)?;
        wait(10, || watch.view().counts().alive == 0);
        same("subagents, card, rows", (c.helpers.len(), c.waiting(), statuses(&watch)), (0, None, vec![Status::Stopped]))?;
        try_again(&mut c, &watch, &gate, &mcp, &project);
        same("up again", pump_until(&mut c, &env, 60, |c| c.server.is_some() && c.session.is_some() && !c.loading()), true)?;
        let again = pump_until(&mut c, &env, 3, |c| c.running || !c.helpers.is_empty());
        same("none, by itself, files", (again, left(&project)), (false, vec![]))
    });
    watch.quit(Duration::from_secs(30));
}

/// Chat is on the screen, and the engine goes as the app lets it go: once nothing of the agent's is on its
/// way. So the subagent gets to its end and the agent has its turn; then dsh stops.
#[test]
fn a_helper_keeps_dsh_up() {
    if !enabled("a_helper_keeps_dsh_up") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("helpers-up"), ApprovalMode::Turbo);
    after_the_turn(&mut c, &env, &watch, "Please run scenario:after secs 5", 1).unwrap();
    assert!(wait(3, || rows(&watch).len() == 1));
    assert!(!watch.stop_idle(), "it isn't idle");
    assert!(pump_until(&mut c, &env, 40, |c| c.quiet()), "over");
    assert_eq!(left(&project), ["child-1.txt", "woken.txt"]);
    c.engine = None;
    assert!(wait(30, || watch.view().dsh == DshState::Off), "then dsh stops");
    watch.quit(Duration::from_secs(30));
}

// ----------------------------------------------------------------------- the sessions listed

fn listed(c: &mut CodeState, env: &Env) -> Vec<(String, Option<String>)> {
    c.sessions.clear();
    c.send_cmd(Cmd::ListSessions { limit: Some(200) });
    pump_until(c, env, 20, |c| !c.sessions.is_empty());
    let mut v: Vec<_> = c.sessions.iter().map(|s| (s.session_id.clone(), s.title.clone())).collect();
    v.sort();
    v
}

/// The list has the user's sessions, all of them, and no subagent's: at once, after a rewind, and after a
/// restart (sessions made before this rule are the same to dsh).
#[test]
fn only_the_users_sessions_are_listed() {
    if !enabled("only_the_users_sessions_are_listed") {
        return;
    }
    let (mut c, env, watch, _) = screen(agent("helpers-list"), ApprovalMode::Turbo);
    let mut mine = Vec::new();
    // one with a subagent; one with two turns, rewound (a fork, with a parent); one never answered (its title
    // is missing), one stopped at once
    for (task, turns) in [("Please run scenario:after secs 1", 2), ("Hello", 1), ("Please run scenario:silent secs 2", 1)] {
        c.leave_session();
        c.input.clear();
        say_it(&mut c, &env, task);
        assert!(pump_until(&mut c, &env, 40, |c| !c.running && c.session.is_some()));
        if turns == 2 {
            assert!(pump_until(&mut c, &env, 40, |c| c.running) && pump_until(&mut c, &env, 40, |c| c.quiet()));
        }
        if task == "Hello" {
            say_it(&mut c, &env, "Please run scenario:after secs 1");
            pump_until(&mut c, &env, 40, |c| !c.running);
            assert!(pump_until(&mut c, &env, 40, |c| c.running) && pump_until(&mut c, &env, 40, |c| c.quiet()));
            c.rewind();
            assert!(pump_until(&mut c, &env, 40, |c| c.input.contains("scenario:after") && !c.loading()), "rewound");
            say_it(&mut c, &env, "Please run scenario:after secs 1");
            pump_until(&mut c, &env, 40, |c| !c.running);
            assert!(pump_until(&mut c, &env, 40, |c| c.running) && pump_until(&mut c, &env, 40, |c| c.quiet()));
        }
        mine.push(c.session.clone().unwrap());
    }
    c.leave_session();
    say_it(&mut c, &env, "Please run scenario:silent secs 20");
    assert!(pump_until(&mut c, &env, 20, |c| c.session.is_some()));
    pump_until(&mut c, &env, 1, |_| false);
    c.cancel();
    assert!(pump_until(&mut c, &env, 20, |c| !c.running));
    mine.push(c.session.clone().unwrap());
    mine.sort();
    let all = watch.client().unwrap().call("session/list", serde_json::json!({"_request": {}}), Duration::from_secs(20)).unwrap();
    let all = all.get("value").cloned().unwrap_or(all);
    let helpers = all["items"].as_array().unwrap().iter().filter(|i| i["origin"] == "subagent").count();
    let got = listed(&mut c, &env);
    say(&format!("LISTED {got:?}, {helpers} of subagents left out"));
    assert_eq!(got.iter().map(|s| s.0.clone()).collect::<Vec<_>>(), mine);
    assert_eq!(helpers, 3);
    watch.quit(Duration::from_secs(30));
    drop(c);
    let (mut c, env, watch, _) = screen(agent("helpers-list"), ApprovalMode::Turbo);
    assert_eq!(listed(&mut c, &env).into_iter().map(|s| s.0).collect::<Vec<_>>(), mine, "after a restart");
    assert_eq!(c.project_sessions().len(), 4);
    watch.quit(Duration::from_secs(30));
}

// ----------------------------------------------------------------------- unread at a quit

type Screen = (CodeState, Env, Arc<Engine>, PathBuf);

/// A task at its command, then these messages, which it doesn't read (the last with a picture). The session.
fn unread(s: &mut Screen, notes: &[String]) -> String {
    let (c, env) = (&mut s.0, &s.1);
    at_a_command(c, env, "Please run scenario:sleep secs 25");
    for (i, n) in notes.iter().enumerate() {
        if i + 1 == notes.len() {
            c.pics = vec![Pic::new("image/png", PNG.into())];
        }
        say_it(c, env, n);
    }
    pump_until(c, env, 1, |_| false);
    c.session.clone().unwrap()
}

fn quit(s: Screen) {
    s.2.quit(Duration::from_secs(30));
}

fn opened(name: &str, sid: &str, draft: &str) -> Screen {
    let mut s = screen(agent(name), ApprovalMode::Turbo);
    s.0.input = draft.into();
    open(&mut s, sid);
    s
}

fn open(s: &mut Screen, sid: &str) {
    s.0.resume(sid.into());
    assert!(pump_until(&mut s.0, &s.1, 40, |c| !c.items.is_empty() && !c.loading()), "opened");
    pump_until(&mut s.0, &s.1, 1, |_| false);
}

fn notes(what: &str, i: usize) -> Vec<String> {
    vec![format!("NOTE-{what}-{i}-one"), format!("NOTE-{what}-{i}-two")]
}

/// As dsh closes, its command ends, and once in a while the agent still takes up what waits: then the messages
/// are in the conversation, each once, and not in the composer. `Some` if so, and whether all is right.
fn read_at_the_close(c: &CodeState, n: &[String], draft: &str) -> Option<Result<(), String>> {
    if in_transcript(c, "NOTE-") == 0 {
        return None;
    }
    say("STOP ALL (read just as dsh closed)");
    let each: Vec<usize> = n.iter().map(|x| in_transcript(c, x)).collect();
    Some(same("read at the close: rows, composer, pictures, settled", (each, c.input.as_str(), c.pics.len(), c.leftover.is_none()), (vec![1; n.len()], draft, 0, true)))
}

fn in_the_composer(c: &CodeState, want: &str, pics: usize) -> Result<(), String> {
    same("the composer", (c.input.as_str(), c.pics.len()), (want, pics))?;
    same("in the transcript", in_transcript(c, "NOTE-"), 0)
}

/// LocalLM quits with messages unread: they're in the session's composer when it's opened, before a draft,
/// however often LocalLM is started before; they go once, when the user sends them.
#[test]
fn unread_at_a_quit_is_in_the_composer() {
    if !enabled("unread_at_a_quit_is_in_the_composer") {
        return;
    }
    let name = "helpers-unread";
    let _load = Load::new();
    count("unread at a quit", |i| {
        let n = notes("quit", i);
        let mut s = screen(agent(name), ApprovalMode::Turbo);
        let sid = unread(&mut s, &n);
        quit(s);
        let both = n.join("\n");
        // opened, and quit again without sending
        let s = opened(name, &sid, "");
        if let Some(r) = read_at_the_close(&s.0, &n, "") {
            quit(s);
            return r;
        }
        let first = in_the_composer(&s.0, &both, 1);
        quit(s);
        first?;
        let mut s = opened(name, &sid, "a draft");
        let from = log_lines();
        let (c, env) = (&mut s.0, &s.1);
        in_the_composer(c, &format!("{both}\na draft"), 1)?;
        same("a note says so, once", c.items.iter().filter(|i| matches!(i, Item::Note { text, .. } if text.contains("last 2 messages"))).count(), 1)?;
        let again = pump_until(c, env, 2, |c| c.running);
        same("by itself, asked", (again, asked_since(from)), (false, 0))?;
        let sent = next(c, env, None, &[&n[0], &n[1], "a draft"])?;
        let after = next(c, env, Some("Hello there"), &[&n[0], &n[1]])?;
        quit(s);
        same("in the requests", (sent, after), (vec![1, 1, 1], vec![1, 1]))?;
        // and it's over
        let s = opened(name, &sid, "");
        let r = same("later", (s.0.input.as_str(), s.0.pics.len(), in_transcript(&s.0, &n[0])), ("", 0, 1));
        quit(s);
        r
    });
}

/// The same, but the user takes them out of the composer: they're gone, and never sent.
#[test]
fn unread_messages_taken_out_of_the_composer_are_gone() {
    if !enabled("unread_messages_taken_out_of_the_composer_are_gone") {
        return;
    }
    let name = "helpers-cleared";
    let _load = Load::new();
    count("taken out", |i| {
        let n = notes("clear", i);
        let mut s = screen(agent(name), ApprovalMode::Turbo);
        let sid = unread(&mut s, &n);
        quit(s);
        let mut s = opened(name, &sid, "");
        if let Some(r) = read_at_the_close(&s.0, &n, "") {
            quit(s);
            return r;
        }
        in_the_composer(&s.0, &n.join("\n"), 1)?;
        s.0.typed(String::new());
        s.0.pics.clear();
        pump_until(&mut s.0, &s.1, 1, |_| false);
        same("settled", s.0.leftover.is_none(), true)?;
        let sent = next(&mut s.0, &s.1, Some("Hello there"), &[&n[0], &n[1]])?;
        quit(s);
        let s = opened(name, &sid, "");
        let r = same("later", (sent, s.0.input.as_str()), (vec![0, 0], ""));
        quit(s);
        r
    });
}

/// They're the session's: another session's composer doesn't have them, and they're there on return. Worked
/// on, they're the user's draft, which goes along and is nowhere else.
#[test]
fn unread_messages_stay_with_their_session() {
    if !enabled("unread_messages_stay_with_their_session") {
        return;
    }
    let name = "helpers-own";
    let _load = Load::new();
    count("another session meanwhile", |i| {
        let n = notes("own", i);
        let mut s = screen(agent(name), ApprovalMode::Turbo);
        say_it(&mut s.0, &s.1, "Hello");
        pump_until(&mut s.0, &s.1, 40, |c| !c.running && c.session.is_some());
        let other = s.0.session.clone().unwrap();
        let sid = unread(&mut s, &n);
        quit(s);
        let both = n.join("\n");
        let mut s = opened(name, &sid, "a draft");
        if let Some(r) = read_at_the_close(&s.0, &n, "a draft") {
            quit(s);
            return r;
        }
        open(&mut s, &other);
        same("the other's composer", (s.0.input.as_str(), s.0.pics.len()), ("a draft", 0))?;
        let sent = next(&mut s.0, &s.1, None, &[&n[0], "a draft"])?;
        open(&mut s, &sid);
        same("sent there", sent, vec![0, 1])?;
        in_the_composer(&s.0, &both, 1)?;
        // worked on
        s.0.typed(format!("{both}, but better"));
        s.0.input = s.0.input.replacen("NOTE", "Note", 1);
        open(&mut s, &other);
        same("the draft goes along", (s.0.input.contains("but better"), s.0.pics.len()), (true, 1))?;
        s.0.typed(String::new());
        s.0.pics.clear();
        open(&mut s, &sid);
        same("and isn't there twice", s.0.input.as_str(), "")?;
        let sent = next(&mut s.0, &s.1, Some("Hello there"), &[&n[0], &n[1]])?;
        quit(s);
        same("in the next request", sent, vec![0, 0])
    });
}

/// Run by `unread_at_a_crash_is_in_the_composer` in a child process: messages the agent hasn't read, then it
/// waits to be killed.
#[test]
#[ignore]
fn unread_child() {
    let Ok(i) = std::env::var("LLM_PANEL_DSH_UNREAD_CHILD") else { return };
    let mut s = screen(agent("helpers-crash"), ApprovalMode::Turbo);
    let sid = unread(&mut s, &notes("crash", i.parse().unwrap()));
    println!("UNREAD-CHILD-READY {} {sid}", s.2.view().pid);
    std::thread::sleep(Duration::from_secs(600));
}

/// LocalLM is killed, alone (dsh then closes by itself) or with dsh.
#[test]
fn unread_at_a_crash_is_in_the_composer() {
    if !enabled("unread_at_a_crash_is_in_the_composer") {
        return;
    }
    use std::io::{BufRead, BufReader};
    let _load = Load::new();
    for with_dsh in [false, true] {
        count(if with_dsh { "killed with dsh" } else { "killed" }, |i| {
            let i = i * 2 + with_dsh as usize;
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "helpers_tests::unread_child", "--nocapture", "--test-threads=1"])
                .env("LLM_PANEL_DSH_UNREAD_CHILD", i.to_string())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let out = BufReader::new(child.stdout.take().unwrap());
            let line = out.lines().map_while(Result::ok).find_map(|l| l.split_once("UNREAD-CHILD-READY ").map(|(_, r)| r.to_string())).ok_or("the child didn't get there")?;
            let (pid, sid) = line.split_once(' ').unwrap();
            let pid: i32 = pid.parse().unwrap();
            if with_dsh {
                platform::proc::signal(pid, platform::Sig::Kill);
            }
            platform::proc::signal(child.id() as i32, platform::Sig::Kill);
            let _ = child.wait();
            same("dsh is gone", wait(20, || !platform::proc::running(pid)), true)?;
            let n = notes("crash", i);
            let mut s = opened("helpers-crash", sid.trim(), "");
            if let Some(r) = read_at_the_close(&s.0, &n, "") {
                quit(s);
                return r;
            }
            in_the_composer(&s.0, &n.join("\n"), 1)?;
            let sent = next(&mut s.0, &s.1, None, &[&n[0], &n[1]])?;
            quit(s);
            same("in the request", sent, vec![1, 1])
        });
    }
}

/// dsh died and the composer has them back already: the next dsh, which still has them too, doesn't bring them
/// a second time, and doesn't send them along.
#[test]
fn unread_as_dsh_died_comes_back_once() {
    if !enabled("unread_as_dsh_died_comes_back_once") {
        return;
    }
    let a = agent("helpers-once");
    let (gate, mcp) = (a.gate.clone(), a.mcp.clone());
    let mut s = screen(a, ApprovalMode::Turbo);
    let _load = Load::new();
    count("dsh died with messages unread", |i| {
        let n = notes("once", i);
        unread(&mut s, &n);
        let (c, env) = (&mut s.0, &s.1);
        if i % 2 == 1 {
            stand_still(&s.2, true);
        }
        platform::proc::signal(s.2.view().pid, platform::Sig::Kill);
        same("down", pump_until(c, env, 20, |c| c.down.is_some()), true)?;
        let both = n.join("\n");
        in_the_composer(c, &both, 1)?;
        wait(10, || s.2.view().dsh != DshState::Ready);
        try_again(c, &s.2, &gate, &mcp, &s.3);
        same("up again", pump_until(c, env, 60, |c| c.server.is_some() && c.session.is_some() && !c.items.is_empty() && !c.loading()), true)?;
        pump_until(c, env, 1, |_| false);
        in_the_composer(c, &both, 1)?;
        if i % 2 == 1 {
            return same("in the next request", next(c, env, Some("Hello there"), &[&n[0], &n[1]])?, vec![0, 0]);
        }
        same("in the next request", next(c, env, None, &[&n[0], &n[1]])?, vec![1, 1])
    });
    s.2.quit(Duration::from_secs(30));
}

/// Rewind with unread messages in the composer: the session they were in is another one now, and neither has
/// them any more. Undo rewind goes back to it: a message then goes alone.
#[test]
fn unread_messages_and_rewind() {
    if !enabled("unread_messages_and_rewind") {
        return;
    }
    let name = "helpers-rewind";
    let _load = Load::new();
    count("rewound", |i| {
        let n = notes("rewind", i);
        let mut s = screen(agent(name), ApprovalMode::Turbo);
        say_it(&mut s.0, &s.1, "Hello");
        pump_until(&mut s.0, &s.1, 40, |c| !c.running && c.session.is_some());
        say_it(&mut s.0, &s.1, "Please run scenario:sleep secs 25");
        pump_until(&mut s.0, &s.1, 40, |c| c.items.iter().any(|i| matches!(i, Item::Step(s) if s.state == StepState::Running)));
        for x in &n {
            say_it(&mut s.0, &s.1, x);
        }
        pump_until(&mut s.0, &s.1, 1, |_| false);
        let sid = s.0.session.clone().unwrap();
        quit(s);
        let mut s = opened(name, &sid, "");
        if let Some(r) = read_at_the_close(&s.0, &n, "") {
            quit(s);
            return r;
        }
        let (c, env) = (&mut s.0, &s.1);
        in_the_composer(c, &n.join("\n"), 0)?;
        c.rewind();
        same("rewound", pump_until(c, env, 40, |c| c.undo.is_some() && !c.loading()), true)?;
        same("the composer", n.iter().all(|x| c.input.matches(x.as_str()).count() == 1), true)?;
        if i % 2 == 0 {
            c.undo_rewind();
            pump_until(c, env, 40, |c| !c.loading());
            pump_until(c, env, 1, |_| false);
        }
        let sent = next(c, env, Some("Hello there"), &[&n[0], &n[1]])?;
        quit(s);
        same("in the next request", sent, vec![0, 0])
    });
}

/// The engine's own word, without the screen: what's told is told before the history, with its picture.
#[test]
fn unread_messages_come_before_the_history() {
    if !enabled("unread_messages_come_before_the_history") {
        return;
    }
    let name = "helpers-told";
    // (once in a while, on Windows often, the agent takes them up in the very moment dsh closes: then
    // they're in the conversation, which another round shows)
    for round in 0..6 {
        let mut s = screen(agent(name), ApprovalMode::Turbo);
        let n = notes("told", round);
        let sid = unread(&mut s, &n);
        quit(s);
        let mut a = agent(name);
        let evs = crate::backend::open_again(&mut a, &sid);
        a.watch.quit(Duration::from_secs(30));
        let h = evs.iter().position(|e| matches!(e, Ev::History { .. })).unwrap();
        let Some(l) = evs.iter().position(|e| matches!(e, Ev::Leftover { .. })) else {
            assert!(n.iter().all(|n| format!("{:?}", evs[h]).contains(n)), "neither told nor in the conversation: {:?}", evs[h]);
            say("STOP ALL (read just as dsh closed)");
            continue;
        };
        assert!(l < h);
        let Ev::Leftover { messages, .. } = &evs[l] else { unreachable!() };
        assert_eq!(messages.iter().map(|m| (m.text.clone(), m.images.len())).collect::<Vec<_>>(), [(n[0].clone(), 0), (n[1].clone(), 1)]);
        return;
    }
    panic!("read at the close in every round");
}
