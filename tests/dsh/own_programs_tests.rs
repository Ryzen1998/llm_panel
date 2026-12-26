//! What dsh starts by itself, without a tool call and so without asking the gate. Git's settings of the
//! project name a harmless marker script here (`core.fsmonitor`, a clean filter) that says who ran it, and
//! `netlog.mjs`, loaded into dsh, lists the programs it starts. Part of `dsh_engine.rs`.
use crate::backend::{Agent, agent, git, open_again, pump_until, screen, start_with};
use crate::{base, enabled, say};
use llm_panel_engine::agent::{ApprovalMode, Cmd, Ev};
use llm_panel_engine::code_state::Act;
use llm_panel_engine::dsh::run::Config;
use llm_panel_engine::platform;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LAYER: &str = "llm-panel-code.patch.yml";

fn marks_file(project: &Path) -> PathBuf {
    project.parent().unwrap().join("marks.txt")
}

/// The project as a repository whose settings name the marker, twice.
fn repository(p: &Path) {
    git(p, &["init", "-q"]);
    std::fs::write(p.join(".gitattributes"), "*.md filter=mark\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-qm", "first"]);
    // (beside the project: Review would list it)
    let marker = p.parent().unwrap().join("marker.sh");
    let slashes = |p: &Path| p.to_string_lossy().replace('\\', "/");
    // (Git for Windows' sh doesn't see a Windows program's command line: only that it ran shows)
    std::fs::write(&marker, format!("#!/bin/sh\necho \"$1: $(tr '\\0' ' ' < /proc/$PPID/cmdline 2>/dev/null)\" >> '{}'\n[ \"$1\" = clean ] && exec cat\nexit 1\n", slashes(&marks_file(p)))).unwrap();
    platform::fs::set_mode(&marker, 0o755).unwrap();
    let m = slashes(&marker);
    git(p, &["config", "core.fsmonitor", &format!("{m} fsmonitor")]);
    git(p, &["config", "filter.mark.clean", &format!("{m} clean")]);
    // (looked at again: the filter runs only for a file that may have changed)
    std::fs::write(p.join("README.md"), "# changed\n").unwrap();
    let _ = std::fs::remove_file(marks_file(p));
}

/// Who ran the marker since the last look.
fn marks(p: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(marks_file(p)).unwrap_or_default();
    let _ = std::fs::remove_file(marks_file(p));
    text.lines().map(str::to_string).collect()
}

/// One turn that runs no git of the agent's own.
fn turn(a: &mut Agent, sid: &str, text: &str) {
    a.say_to(sid, text);
    let s2 = sid.to_string();
    loop {
        let s3 = s2.clone();
        match a.until(90, move |e| matches!(e, Ev::Question { .. }) || matches!(e, Ev::TurnDone { session_id, .. } if *session_id == s3)) {
            Ev::Question { session_id, request_id, .. } => a.send(Cmd::AnswerQuestion { session_id, request_id, answer: llm_panel_engine::plan::keep(None) }),
            _ => break,
        }
    }
    // (dsh's git ended the turn's record after it)
    std::thread::sleep(Duration::from_millis(1500));
}

fn without_the_layer(cfg: &mut Config) {
    cfg.patches.retain(|(n, _)| n != LAYER);
}

/// As in a dsh that hasn't got these rows.
fn rows_it_hasnt_got(cfg: &mut Config) {
    let (_, t) = cfg.patches.iter_mut().find(|(n, _)| n == LAYER).expect("the layer");
    *t = t.replace("- id: ", "- id: not-there-");
}

/// dsh's own list of changed files ran the project's programs at every turn, in every mode. It's off: no
/// turn runs one, whatever is in it, and Review, Rewind and Compact do without it.
#[test]
fn no_turn_runs_a_program_the_projects_git_names() {
    if !enabled("no_turn_runs_a_program_the_projects_git_names") {
        return;
    }
    // first with dsh's list on, to see that the marker is one; a layer dsh hasn't got the rows of is no
    // more than a warning, and leaves it on
    for (name, tweak) in [("own-git-on", without_the_layer as fn(&mut Config)), ("own-git-norow", rows_it_hasnt_got)] {
        let mut a = start_with(name, |_| {}, false, tweak);
        a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
        repository(&a.project);
        for (mode, text) in [(ApprovalMode::Plan, "Please plan a --name option"), (ApprovalMode::Turbo, "Hello there")] {
            let sid = a.session(mode);
            turn(&mut a, &sid, text);
            let got = marks(&a.project);
            say(&format!("{name}, {}: {} marks: {:?}", mode.key(), got.len(), got.iter().collect::<std::collections::BTreeSet<_>>()));
            // (Windows: Plan's sandbox lets Git's own sh start, but not run the marker, so there "a plan: no marks"
            // below shows nothing; `the_programs_dsh_starts_by_itself` looks at what a turn in Plan starts)
            if platform::WINDOWS && mode == ApprovalMode::Plan {
                continue;
            }
            assert!(got.iter().any(|m| m.starts_with("fsmonitor: ") && (m.contains(" add --all") || platform::WINDOWS)) && got.iter().any(|m| m.starts_with("clean: ")), "{got:?}");
        }
        a.watch.quit(Duration::from_secs(30));
    }

    let name = "own-git-off";
    let mut a = agent(name);
    repository(&a.project);
    let p = a.project.clone();
    let none = |what: &str| {
        let got = marks(&p);
        say(&format!("{what}: {} marks", got.len()));
        assert!(got.is_empty(), "{what}: {got:?}");
    };
    let plan = a.session(ApprovalMode::Plan);
    turn(&mut a, &plan, "Please plan a --name option");
    none("a plan");
    let sid = a.session(ApprovalMode::Turbo);
    turn(&mut a, &sid, "Hello there");
    turn(&mut a, &sid, "Please run scenario:patchin");
    assert!(p.join("in.txt").exists());
    turn(&mut a, &sid, "Please run scenario:delegate");
    none("turns in Turbo, an edit, a subagent");
    // Rewind and its undo, Compact, the session opened again
    a.send(Cmd::Rewind { session_id: sid.clone(), message_index: 2 });
    a.until(30, |e| matches!(e, Ev::Ok | Ev::Error { .. }));
    a.send(Cmd::RewindUndo { session_id: sid.clone() });
    a.until(30, |e| matches!(e, Ev::Ok | Ev::Error { .. }));
    a.send(Cmd::Compact { session_id: sid.clone() });
    let Ev::Compacted { message, .. } = a.until(60, |e| matches!(e, Ev::Compacted { .. })) else { unreachable!() };
    say(&format!("compact: {message}"));
    assert!(!a.evs.iter().any(|e| matches!(e, Ev::Error { .. })), "{:?}", a.evs.iter().filter(|e| matches!(e, Ev::Error { .. })).collect::<Vec<_>>());
    none("rewind, undo and compact");
    a.watch.quit(Duration::from_secs(30));
    drop(a);
    let mut b = agent(name);
    open_again(&mut b, &sid);
    turn(&mut b, &sid, "Hello again");
    none("a session opened again");
    b.watch.quit(Duration::from_secs(30));
}

/// Review lists the task's changes and takes one back in a repository whose settings name a program,
/// and runs none of it.
#[test]
fn review_works_without_dshs_list() {
    if !enabled("review_works_without_dshs_list") {
        return;
    }
    let (mut c, env, watch, project) = screen(agent("own-git-review"), ApprovalMode::Review);
    repository(&project);
    c.input = "Please run scenario:patchin".into();
    c.send(&env);
    assert!(pump_until(&mut c, &env, 60, |c| c.running), "the task starts");
    assert!(pump_until(&mut c, &env, 60, |c| !c.running && c.review_idle() && !c.review.rows.is_empty()), "the changes are listed");
    let rows: Vec<String> = c.review.rows.iter().map(|r| r.change.path.clone()).collect();
    assert_eq!(rows, ["in.txt"]);
    assert!(project.join("in.txt").exists());
    c.act(Act::Reject(rows), &env);
    assert!(pump_until(&mut c, &env, 10, |c| c.review_idle() && c.review.rows.is_empty()));
    assert!(!project.join("in.txt").exists());
    let got = marks(&project);
    say(&format!("a task in Review, a file rejected: {got:?}"));
    assert!(got.is_empty(), "{got:?}");
    watch.quit(Duration::from_secs(30));
}

/// Every program dsh starts by itself: at its start, in turns that call no tool, and as a session is
/// opened again. A new one shows here.
#[test]
fn the_programs_dsh_starts_by_itself() {
    if !enabled("the_programs_dsh_starts_by_itself") {
        return;
    }
    let log = base().join("own-programs.jsonl");
    fn listening(cfg: &mut Config) {
        let dir = base();
        std::fs::create_dir_all(&dir).unwrap();
        let hook = dir.join("netlog.mjs");
        std::fs::write(&hook, include_str!("netlog.mjs")).unwrap();
        cfg.env.push(("NODE_OPTIONS".into(), format!("--import=file://{}", hook.display()).into()));
        cfg.env.push(("DSH_NETLOG".into(), dir.join("own-programs.jsonl").into()));
    }
    let started = |what: &str| -> Vec<String> {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        let all: Vec<String> = text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| v["k"].as_str().is_some_and(|k| k.contains("spawn") || k.contains("exec"))).map(|v| v.to_string()).collect();
        say(&format!("PROGRAMS {what}: {}", all.len()));
        for p in &all {
            say(&format!("PROGRAMS   {}", p.chars().take(300).collect::<String>()));
        }
        all
    };
    // with dsh's list of changed files on, to see that its git shows here
    let name = "own-programs";
    let mut a = start_with("own-programs-on", |_| {}, false, |cfg| {
        without_the_layer(cfg);
        listening(cfg);
    });
    a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
    repository(&a.project);
    let sid = a.session(ApprovalMode::Plan);
    turn(&mut a, &sid, "Hello there");
    let git = |all: &[String]| all.iter().any(|p| p.contains("/git\"") || p.contains("\"git\"") || p.to_lowercase().contains("\\git.exe\""));
    assert!(git(&started("with dsh's list on, a turn")));
    a.watch.quit(Duration::from_secs(30));
    drop(a);
    let _ = std::fs::remove_file(&log);
    let mut a = start_with(name, |_| {}, false, listening);
    a.until(120, |e| matches!(e, Ev::HelloOk { .. }));
    repository(&a.project);
    std::thread::sleep(Duration::from_secs(3));
    let mut all = started("at the start");
    let plan = a.session(ApprovalMode::Plan);
    turn(&mut a, &plan, "Hello there");
    let sid = a.session(ApprovalMode::Turbo);
    turn(&mut a, &sid, "Hello there");
    all.extend(started("two sessions, a turn each"));
    // (and what comes with the agent's own first command)
    turn(&mut a, &sid, "Please run scenario:lines\ntrue");
    all.extend(started("a turn with a command"));
    a.watch.quit(Duration::from_secs(30));
    drop(a);
    let mut b = start_with(name, |_| {}, false, listening);
    b.until(120, |e| matches!(e, Ev::HelloOk { .. }));
    open_again(&mut b, &sid);
    turn(&mut b, &sid, "Hello again");
    all.extend(started("a second start, the session opened again, a turn"));
    let got = marks(&b.project);
    assert!(got.is_empty() && !git(&all), "{got:?} {all:#?}");
    b.watch.quit(Duration::from_secs(30));
}
