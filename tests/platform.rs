//! LLM Panel's platform layer (`src/platform/`) on its own, without the app: the same file runs on
//! Linux and, cross-built, on Windows.
#[allow(dead_code, unused_imports)]
#[path = "../src/platform/mod.rs"]
mod platform;

use platform::Sig;
use std::time::Duration;

#[cfg(unix)]
#[test]
fn runtime_dir_checks() {
    use platform::fs::{set_mode, usable_runtime_dir};
    let base = std::env::temp_dir().join(format!("llm-panel-rt-test-{}", std::process::id()));
    let ok = base.join("ok");
    std::fs::create_dir_all(&ok).unwrap();
    set_mode(&ok, 0o700).unwrap();
    assert!(usable_runtime_dir(&ok));
    assert!(!usable_runtime_dir(&base.join("missing")));
    let file = base.join("file");
    std::fs::write(&file, "").unwrap();
    assert!(!usable_runtime_dir(&file));
    let ro = base.join("ro");
    std::fs::create_dir_all(&ro).unwrap();
    set_mode(&ro, 0o500).unwrap();
    assert!(!usable_runtime_dir(&ro));
    // owned by root, not by an ordinary user
    if unsafe { libc::geteuid() } != 0 {
        assert!(!usable_runtime_dir(std::path::Path::new("/")));
    }
    let _ = set_mode(&ro, 0o700);
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn ignored_signal_is_seen() {
    use platform::signals::signal_ignored;
    // SIGUSR2: nothing else in this test binary uses it
    unsafe { libc::signal(libc::SIGUSR2, libc::SIG_IGN) };
    assert!(signal_ignored(libc::SIGUSR2));
    unsafe { libc::signal(libc::SIGUSR2, libc::SIG_DFL) };
    assert!(!signal_ignored(libc::SIGUSR2));
}

#[cfg(unix)]
#[test]
fn stat_fields_survive_odd_command_names() {
    use platform::proc::parse_stat;
    let line = "4242 (a) b (c)) S 77 4242 4242 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 987654 1000 10 18446744073709551615";
    assert_eq!(parse_stat(line), Some((77, 987654)));
    assert_eq!(parse_stat("1 (x) S"), None);
}

/// A shell that starts one grandchild and waits: `sh -c "sleep 30 & wait"`, or the same with cmd
/// and `ping` on Windows.
fn shell_with_grandchild() -> std::process::Child {
    let mut cmd = if platform::WINDOWS {
        let mut c = platform::command("cmd.exe");
        c.args(["/D", "/C", "start /B /WAIT ping -n 30 127.0.0.1 >NUL"]);
        c
    } else {
        let mut c = platform::command("sh");
        c.args(["-c", "sleep 30 & wait"]);
        c
    };
    platform::proc::spawn_group(cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null())).unwrap()
}

#[test]
fn descendants_are_found_through_the_parent_chain() {
    use platform::proc::{descendants, descends_from, same_process, signal_all, signal_group};
    // shell → its child (grandchild of this test process); only processes this test started
    let mut c = shell_with_grandchild();
    let pid = c.id() as i32;
    let mut kids = Vec::new();
    for _ in 0..100 {
        kids = descendants(pid);
        if !kids.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!kids.is_empty(), "no child found");
    if !platform::WINDOWS {
        assert_eq!(kids.len(), 1, "{kids:?}");
    }
    let (kid, st) = *kids.last().unwrap();
    assert!(same_process(kid, st));
    assert!(descends_from(kid, pid));
    assert!(!descends_from(pid, kid));
    assert!(descendants(std::process::id() as i32).iter().any(|&(p, _)| p == kid));
    signal_all(&kids, Sig::Kill);
    signal_group(pid, Sig::Kill);
    let _ = c.wait();
    for _ in 0..100 {
        if !same_process(kid, st) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!same_process(kid, st));
}

/// The panel dials jcode's pipes by name on Windows: its names must be jcode's, exactly
/// (vectors from `crates/jcode-transport/src/windows.rs` in jcode v1.11.5). Checked on both
/// systems, since the function is plain text work.
#[test]
fn pipe_names_match_jcodes() {
    use std::path::Path;
    assert_eq!(
        platform::pipe_name(Path::new(r"C:\Users\jeremy\AppData\Local\jcode\run\jcode-api.sock")),
        r"\\.\pipe\jcode-api-5e00c01702e8cfe4"
    );
    assert_eq!(platform::pipe_name(Path::new(r"C:\a\b\jcode.sock")), r"\\.\pipe\jcode-52dfdb00b2f35a71");
}
