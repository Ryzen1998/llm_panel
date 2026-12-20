//! `llm-panel jcode-gate`, jcode's pre_tool hook, run as jcode runs it. jcode lets a tool call run
//! on exit 0 and blocks it on exit 2; anything else also lets it run, so every failure must be 2.
//! The same tests run on Linux (Unix sockets, signals) and Windows (named pipes, TerminateProcess),
//! through LLM Panel's own platform layer.
#[allow(dead_code, unused_imports)]
#[path = "../src/platform/mod.rs"]
mod platform;

use platform::ipc::Listener;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const GATE: &str = env!("CARGO_BIN_EXE_llm-panel");

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lpg-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs the gate with `stdin` and a clean environment, as jcode does (on Windows also as a process
/// with no window: jcode adds CREATE_NO_WINDOW, and the gate, a windowed program there, must still
/// get its pipes).
fn gate(sock: &Path, stdin: &[u8]) -> Output {
    let mut cmd = Command::new(GATE);
    cmd.arg("jcode-gate")
        .env_clear()
        .env("LLM_PANEL_APPROVAL_SOCK", sock)
        .env("JCODE_HOOK_EVENT", "pre_tool")
        .env("JCODE_HOOK_TOOL_NAME", "bash")
        .env("JCODE_HOOK_SESSION_ID", "ses-1")
        .env("JCODE_HOOK_CWD", "/tmp/project")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

/// A panel that answers one request with `reply` (hangs up without answering when None) and
/// hands back what it was asked.
fn panel(sock: &Path, reply: Option<&'static str>) -> std::thread::JoinHandle<String> {
    let l = Listener::bind(sock).unwrap();
    std::thread::spawn(move || {
        let (c, _) = l.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&c).read_line(&mut line).unwrap();
        if let Some(r) = reply {
            (&c).write_all(r.as_bytes()).unwrap();
        }
        line
    })
}

const CALL: &[u8] = br#"{"command":"cargo test","intent":"Run the tests"}"#;

#[test]
fn no_panel_means_no() {
    let d = dir("nopanel");
    let out = gate(&d.join("missing.sock"), CALL);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Approval isn't available"));
    assert!(out.stdout.is_empty());
}

#[test]
fn panel_hanging_up_means_no() {
    let d = dir("hangup");
    let sock = d.join("a.sock");
    let t = panel(&sock, None);
    let out = gate(&sock, CALL);
    t.join().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[test]
fn deny_carries_the_reason_to_the_model() {
    let d = dir("deny");
    let sock = d.join("a.sock");
    let t = panel(&sock, Some("{\"decision\":\"deny\",\"reason\":\"The user denied this tool call.\"}\n"));
    let out = gate(&sock, CALL);
    t.join().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), "The user denied this tool call.");
    assert!(out.stdout.is_empty());
}

#[test]
fn allow_exits_0_and_prints_nothing() {
    let d = dir("allow");
    let sock = d.join("a.sock");
    let t = panel(&sock, Some("{\"decision\":\"allow\"}\n"));
    let out = gate(&sock, CALL);
    let asked: serde_json::Value = serde_json::from_str(&t.join().unwrap()).unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    // jcode would read anything on stdout as a changed input
    assert!(out.stdout.is_empty());
    assert_eq!(asked["tool"], "bash");
    assert_eq!(asked["session_id"], "ses-1");
    assert_eq!(asked["cwd"], "/tmp/project");
    assert_eq!(asked["input"]["command"], "cargo test");
}

#[test]
fn a_garbled_answer_means_no() {
    for reply in ["yes\n", "{\"decision\":\"ALLOW\"}\n", "{\"decision\":true}\n", "{}\n", "{\"decision\":\"allow\""] {
        let d = dir("garbled");
        let sock = d.join("a.sock");
        let t = panel(&sock, Some(reply));
        let out = gate(&sock, CALL);
        t.join().unwrap();
        assert_eq!(out.status.code(), Some(2), "answer {reply:?} must not allow");
    }
}

#[test]
fn input_that_isnt_json_means_no() {
    let d = dir("badinput");
    let sock = d.join("a.sock");
    let out = gate(&sock, b"{not json");
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn empty_input_is_still_asked_about() {
    let d = dir("empty");
    let sock = d.join("a.sock");
    let t = panel(&sock, Some("{\"decision\":\"allow\"}\n"));
    let out = gate(&sock, b"");
    let asked: serde_json::Value = serde_json::from_str(&t.join().unwrap()).unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(asked["input"].is_null());
}

/// jcode passes the whole call on stdin (only its copy in the environment is cut short).
#[test]
fn a_long_tool_input_reaches_the_gate_whole() {
    let d = dir("long");
    let sock = d.join("a.sock");
    let t = panel(&sock, Some("{\"decision\":\"allow\"}\n"));
    let call = serde_json::json!({ "command": "x".repeat(40 << 10) }).to_string();
    let out = gate(&sock, call.as_bytes());
    let asked: serde_json::Value = serde_json::from_str(&t.join().unwrap()).unwrap();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(asked["input"]["command"].as_str().map(str::len), Some(40 << 10));
}

#[test]
fn killing_a_waiting_gate_means_no() {
    let d = dir("killed");
    let sock = d.join("a.sock");
    let l = Listener::bind(&sock).unwrap();
    let mut child = Command::new(GATE)
        .arg("jcode-gate")
        .env_clear()
        .env("LLM_PANEL_APPROVAL_SOCK", &sock)
        .env("JCODE_HOOK_TOOL_NAME", "bash")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(CALL).unwrap();
    // the gate is now waiting for an answer that never comes
    let (_conn, _) = l.accept().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // SIGTERM on Linux; on Windows, ending it the way LLM Panel ends processes
    platform::proc::signal(child.id() as i32, platform::Sig::Term);
    let t0 = Instant::now();
    let status = child.wait().unwrap();
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert_eq!(status.code(), Some(2), "a gate stopped by SIGTERM must exit 2, not die by the signal");
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    assert!(out.is_empty());
}

/// `llm-panel jcode-reaper <instance>`: when its stdin closes (LLM Panel stopped or died), it kills
/// what that jcode instance left running, and nothing else. (Linux: on Windows a job object ends
/// jcode's processes with LLM Panel.)
#[cfg(unix)]
#[test]
fn reaper_cleans_up_only_its_own_instance() {
    let mut mine = tagged("4242:1");
    let mut other = tagged("4242:2");
    let mut reaper = Command::new(GATE).args(["jcode-reaper", "4242:1"]).stdin(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(mine.try_wait().unwrap().is_none(), "nothing happens while LLM Panel is there");
    drop(reaper.stdin.take());
    let t0 = Instant::now();
    while reaper.try_wait().unwrap().is_none() {
        assert!(t0.elapsed() < Duration::from_secs(5), "the reaper didn't finish");
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = mine.wait().unwrap();
    assert!(!status.success(), "its instance's process was killed");
    assert!(other.try_wait().unwrap().is_none(), "another instance's process is left alone");
    let _ = other.kill();
    let _ = other.wait();
}

/// A process of jcode instance `tag`, as the commands jcode runs are: tagged, and without the
/// desktop launcher's variable (jcode starts with a cleared environment; a test run from a
/// program the desktop started has it).
#[cfg(unix)]
fn tagged(tag: &str) -> std::process::Child {
    Command::new("sleep").arg("60").env("LLM_PANEL_JCODE", tag).env_remove("GIO_LAUNCHED_DESKTOP_FILE").spawn().unwrap()
}

/// An app the agent opened through the desktop's launcher (`xdg-open`, `gio open`: a browser, an
/// editor that wasn't running) carries the instance's tag, but it's the user's: the reaper leaves
/// it, and still stops the agent's own commands.
#[cfg(unix)]
#[test]
fn the_reaper_leaves_apps_the_desktop_started() {
    let mut app = Command::new("sleep").arg("60").env("LLM_PANEL_JCODE", "4245:1").env("GIO_LAUNCHED_DESKTOP_FILE", "/usr/share/applications/firefox.desktop").spawn().unwrap();
    let mut command = tagged("4245:1");
    let mut reaper = Command::new(GATE).args(["jcode-reaper", "4245:1"]).stdin(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    drop(reaper.stdin.take());
    assert!(ends(&mut reaper), "the reaper didn't finish");
    assert!(ends(&mut command), "the agent's own command was left running");
    assert!(app.try_wait().unwrap().is_none(), "the app the desktop started was killed");
    let _ = app.kill();
    let _ = app.wait();
}

/// Waits up to 5 s for `child` to end.
#[cfg(unix)]
fn ends(child: &mut std::process::Child) -> bool {
    let t0 = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if t0.elapsed() > Duration::from_secs(5) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[cfg(unix)]
#[test]
fn a_reaper_told_to_stop_cleans_up_first() {
    for sig in [libc::SIGTERM, libc::SIGINT] {
        let mut mine = tagged("4243:1");
        let mut reaper = Command::new(GATE).args(["jcode-reaper", "4243:1"]).stdin(Stdio::piped()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        // SAFETY: signalling our own child
        unsafe { libc::kill(reaper.id() as i32, sig) };
        assert!(ends(&mut reaper), "the reaper didn't finish on signal {sig}");
        assert!(ends(&mut mine), "signal {sig}: its instance's process was left running");
    }
}

#[cfg(unix)]
#[test]
fn a_hangup_doesnt_stop_the_reaper() {
    let mut mine = tagged("4244:1");
    let mut reaper = Command::new(GATE).args(["jcode-reaper", "4244:1"]).stdin(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    // SAFETY: signalling our own child
    unsafe { libc::kill(reaper.id() as i32, libc::SIGHUP) };
    std::thread::sleep(Duration::from_millis(300));
    assert!(reaper.try_wait().unwrap().is_none(), "a hangup stopped the reaper");
    assert!(mine.try_wait().unwrap().is_none(), "nothing happens while LLM Panel is there");
    drop(reaper.stdin.take());
    assert!(ends(&mut reaper), "the reaper didn't finish");
    assert!(ends(&mut mine), "its instance's process was left running");
}
