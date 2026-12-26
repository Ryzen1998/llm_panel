//! LocalLM's platform layer (`src/platform/`) on its own, without the app: the same file runs on
//! Linux and, cross-built, on Windows.
#[allow(dead_code, unused_imports)]
#[path = "../src/platform/mod.rs"]
mod platform;

use platform::Sig;
use std::process::Stdio;
use std::time::Duration;

/// This test binary, run as one of the child tests below (`<name>`), with `env` set.
fn child_of_this_test(name: &str, env: &[(&str, &str)]) -> std::process::Command {
    let mut c = std::process::Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", name, "--test-threads=1", "--nocapture", "--quiet"]);
    for (k, v) in env {
        c.env(k, v);
    }
    c
}

/// Not a test on its own: sleeps for 30 s when run by another test.
#[test]
fn sleep_child() {
    if std::env::var_os("LLM_PANEL_TEST_SLEEP").is_some() {
        std::thread::sleep(Duration::from_secs(30));
    }
}

/// Not a test on its own: once a line comes on stdin, starts a sleeping child, prints its pid and
/// waits for it.
#[test]
fn spawner_child() {
    if std::env::var_os("LLM_PANEL_TEST_SPAWNER").is_none() {
        return;
    }
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    let mut kid = child_of_this_test("sleep_child", &[("LLM_PANEL_TEST_SLEEP", "1")]).env_remove("LLM_PANEL_TEST_SPAWNER").stdout(Stdio::null()).spawn().unwrap();
    println!("pid {}", kid.id());
    let _ = kid.wait();
}

/// The daemon's lock: a second holder is refused, and the owner line in the file stays readable
/// (on Windows the lock covers a byte far past the end of the file).
#[test]
fn a_lock_keeps_its_file_readable() {
    let d = std::env::temp_dir().join(format!("llm-panel-lock-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("daemon.lock");
    std::fs::write(&p, "4242\n").unwrap();
    let open = || std::fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();
    let a = open();
    assert!(platform::fs::try_lock(&a, true).unwrap());
    let b = open();
    assert!(!platform::fs::try_lock(&b, true).unwrap(), "already held");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "4242\n", "the owner line stays readable");
    drop(a);
    // Another test's child can still hold the file for a moment: between its fork and its exec it
    // has a copy of every descriptor (they close at the exec), and the lock goes with the last one.
    let mut free = false;
    for _ in 0..100 {
        free = platform::fs::try_lock(&b, true).unwrap();
        if free {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(free, "free once its holder closes the file (and other tests' children have exec'd)");
    drop(b);
    let _ = std::fs::remove_dir_all(&d);
}

/// Always-allow rules and the answers about projects' MCP servers are read only from files no one
/// else can change: on Windows, the file's ACL decides.
#[cfg(windows)]
#[test]
fn a_file_others_can_write_isnt_private() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION};
    let d = std::env::temp_dir().join(format!("llm-panel-acl-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join("approvals.json");
    std::fs::write(&p, "{}").unwrap();
    let private = || platform::fs::private_to_me(&p, &std::fs::symlink_metadata(&p).unwrap());
    assert!(private(), "a new file in the user's own folders is theirs alone");
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    // gives the file the DACL written in `sddl`, with nothing inherited
    let set = |sddl: &str| {
        let (text, path) = (wide(sddl.as_ref()), wide(p.as_os_str()));
        // SAFETY: NUL-terminated strings; the descriptor is freed after its DACL's last use
        unsafe {
            let mut sd = std::ptr::null_mut();
            assert_ne!(ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut sd, std::ptr::null_mut()), 0, "{sddl}");
            let (mut present, mut dacl, mut defaulted) = (0, std::ptr::null_mut::<ACL>(), 0);
            assert_ne!(GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted), 0);
            let info = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
            let r = SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, info, std::ptr::null_mut(), std::ptr::null_mut(), dacl, std::ptr::null());
            LocalFree(sd);
            assert_eq!(r, 0, "{sddl}");
        }
    };
    // OW: the owner; WD: Everyone; BU, BG: the machine's users, guests; SY, BA: SYSTEM, Administrators.
    // The last column: Wine can hold it (Wine keeps only what a Unix mode can: read, write and run
    // for the owner, the group and everyone).
    for (sddl, mine, wine) in [
        ("D:P(A;;FA;;;OW)(A;;FR;;;WD)", true, true),
        ("D:P(A;;FA;;;OW)(A;;FA;;;SY)(A;;FA;;;BA)", true, true),
        ("D:P(A;;FA;;;OW)(D;;FA;;;BG)", true, true),
        ("D:P(A;;FA;;;OW)(A;;FA;;;WD)", false, true),
        ("D:P(A;;FA;;;OW)(A;;FW;;;BU)", false, false),
        ("D:P(A;;FA;;;OW)(A;;SD;;;WD)", false, false),
        ("D:P(A;;FA;;;OW)(A;;WD;;;WD)", false, false),
        ("D:NO_ACCESS_CONTROL", false, false),
    ] {
        if !wine && platform::sys::under_wine() {
            continue;
        }
        set(sddl);
        assert_eq!(private(), mine, "{sddl}");
    }
    set("D:P(A;;FA;;;OW)");
    let _ = std::fs::remove_dir_all(&d);
}

/// A process LocalLM ends exits with 2: a gate killed while it waits means "no".
#[cfg(windows)]
#[test]
fn processes_the_panel_ends_exit_2() {
    for sig in [Sig::Term, Sig::Kill] {
        let mut c = child_of_this_test("sleep_child", &[("LLM_PANEL_TEST_SLEEP", "1")]).stdout(Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        platform::proc::signal(c.id() as i32, sig);
        assert_eq!(c.wait().unwrap().code(), Some(2), "{sig:?}");
    }
}

/// A job made with `adopt` ends the process and what it started since, when its handle closes (the
/// Code screen's terminal: the shell and its programs end with LocalLM).
#[cfg(windows)]
#[test]
fn closing_a_job_ends_what_it_holds() {
    use std::io::{BufRead, BufReader, Write};
    use std::time::Instant;
    let mut c = child_of_this_test("spawner_child", &[("LLM_PANEL_TEST_SPAWNER", "1")]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let job = platform::proc::adopt(c.id()).expect("the process joins a job");
    c.stdin.as_mut().unwrap().write_all(b"go\n").unwrap();
    let mut out = BufReader::new(c.stdout.take().unwrap());
    let kid: i32 = loop {
        let mut l = String::new();
        assert!(out.read_line(&mut l).unwrap() > 0, "no pid printed");
        if let Some(p) = l.trim().strip_prefix("pid ") {
            break p.parse().unwrap();
        }
    };
    assert!(platform::proc::running(kid));
    drop(job);
    let _ = c.wait();
    let t0 = Instant::now();
    while platform::proc::running(kid) {
        assert!(t0.elapsed() < Duration::from_secs(5), "the grandchild outlived its job");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Not a test on its own: starts a sleeping child, prints its pid and exits without waiting for
/// it, so the child lives on and names a parent that is gone.
#[cfg(windows)]
#[test]
fn orphan_maker_child() {
    if std::env::var_os("LLM_PANEL_TEST_ORPHAN").is_none() {
        return;
    }
    let kid = child_of_this_test("sleep_child", &[("LLM_PANEL_TEST_SLEEP", "1")]).env_remove("LLM_PANEL_TEST_ORPHAN").stdout(Stdio::null()).spawn().unwrap();
    println!("pid {}", kid.id());
}

/// Starts `orphan_maker_child` and waits for it to end: (the maker, still open here, and the pid
/// and start time of the child it left running).
#[cfg(windows)]
fn orphan() -> (std::process::Child, i32, u64) {
    use std::io::{BufRead, BufReader};
    let mut maker = child_of_this_test("orphan_maker_child", &[("LLM_PANEL_TEST_ORPHAN", "1")]).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(maker.stdout.take().unwrap());
    let kid: i32 = loop {
        let mut l = String::new();
        assert!(out.read_line(&mut l).unwrap() > 0, "no pid printed");
        if let Some(p) = l.trim().strip_prefix("pid ") {
            break p.parse().unwrap();
        }
    };
    // the child inherited the pipe too: the rest is read on the side, not waited for
    std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
    let _ = maker.wait();
    let (_, start) = platform::proc::stat(kid).expect("the child is running");
    (maker, kid, start)
}

/// Windows keeps a gone process's pid in its children and gives it to other programs: the
/// "group" of a pid whose process is gone reaches nobody, and a live process that wasn't started
/// from here isn't ended through its pid (the stand-in for someone else's program is a child
/// whose parent is gone). Run in a test process of its own, so no other test's child can be
/// given the gone pid meanwhile.
#[cfg(windows)]
#[test]
fn a_gone_programs_pid_reaches_nobody() {
    use std::time::Instant;
    if std::env::var_os("LLM_PANEL_TEST_GONE").is_none() {
        let out = child_of_this_test("a_gone_programs_pid_reaches_nobody", &[("LLM_PANEL_TEST_GONE", "1")]).output().unwrap();
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        return;
    }
    let (maker, kid, st) = orphan();
    let gone = maker.id() as i32;
    // the last handle to it here: once Windows lets go of it too, its pid is free
    drop(maker);
    let t0 = Instant::now();
    let mut counted = true;
    while t0.elapsed() < Duration::from_secs(5) {
        counted = platform::proc::descendants(gone).iter().any(|&(p, _)| p == kid);
        if !counted {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if counted && platform::proc::there(gone) {
        // (another program, a virus scanner say, has the ended process open: its pid can't go to
        // anybody else until it lets go, so its child is still known for its own)
        println!("the ended process is still open somewhere: nothing to see");
        platform::proc::signal_all(&[(kid, st)], Sig::Kill);
        return;
    }
    platform::proc::signal_group(gone, Sig::Kill);
    platform::proc::signal_group(kid, Sig::Term);
    platform::proc::signal_group(kid, Sig::Kill);
    std::thread::sleep(Duration::from_millis(300));
    let still = platform::proc::same_process(kid, st);
    platform::proc::signal_all(&[(kid, st)], Sig::Kill);
    assert!(!counted, "a gone process's pid counted as a parent");
    assert!(still, "signal_group ended a process that wasn't started from here");
}

/// A program started here that has ended but is still open here (LocalLM's callers hold the
/// child until they reap it) keeps its pid: what it left running is still ended with it.
#[cfg(windows)]
#[test]
fn an_ended_program_still_open_here_takes_its_children_with_it() {
    use std::time::Instant;
    let (maker, kid, st) = orphan();
    let leader = maker.id() as i32;
    let found = platform::proc::descendants(leader).iter().any(|&(p, _)| p == kid);
    platform::proc::signal_group(leader, Sig::Kill);
    let t0 = Instant::now();
    while platform::proc::same_process(kid, st) && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let ended = !platform::proc::same_process(kid, st);
    platform::proc::signal_all(&[(kid, st)], Sig::Kill);
    drop(maker);
    assert!(found, "the child of an ended program wasn't found");
    assert!(ended, "the child of an ended program outlived signal_group");
}

/// The terminal command a launch button (Aider, OpenCode…) would run when only `installed` are
/// there: (program, arguments, working folder). Nothing is started.
#[cfg(unix)]
fn terminal_for(installed: &[&str]) -> Result<(String, Vec<String>, Option<String>), String> {
    let c = platform::desktop::terminal_command("/a dir", "Aider", std::path::Path::new("/opt/x/aider"), &["--model", "m b"], |b| {
        installed.iter().any(|i| *i == b)
    })?;
    let args = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    Ok((c.get_program().to_string_lossy().into_owned(), args, c.get_current_dir().map(|d| d.to_string_lossy().into_owned())))
}

/// A current GNOME desktop (Fedora 41+, Ubuntu 25.10) may have only Ptyxis and xdg-terminal-exec:
/// the launch buttons use them, keep the program and its arguments apart, and say plainly when
/// no terminal app is there (no xterm to fall back on either).
#[cfg(unix)]
#[test]
fn launch_buttons_find_the_terminal_the_desktop_has() {
    let tail = ["/opt/x/aider", "--model", "m b"];
    let (prog, args, _) = terminal_for(&["ptyxis", "xdg-terminal-exec"]).unwrap();
    assert_eq!(prog, "ptyxis");
    // an instance of its own: a running Ptyxis would give the program its environment, not ours
    assert_eq!(args[..4], ["--standalone", "--new-window", "--working-directory=/a dir", "--"]);
    assert_eq!(args[4..], tail);
    let (prog, args, dir) = terminal_for(&["xdg-terminal-exec"]).unwrap();
    assert_eq!((prog.as_str(), dir.as_deref()), ("xdg-terminal-exec", Some("/a dir")));
    assert_eq!(args, tail);
    let (prog, args, _) = terminal_for(&["foot", "xterm"]).unwrap();
    assert_eq!(prog, "foot");
    assert_eq!(args[..2], ["--working-directory=/a dir", "--title=Aider"]);
    assert_eq!(args[2..], tail);
    // the order stays: Konsole first, xterm last
    assert_eq!(terminal_for(&["xterm", "ptyxis", "konsole"]).unwrap().0, "konsole");
    let (prog, args, dir) = terminal_for(&["xterm"]).unwrap();
    assert_eq!((prog.as_str(), dir.as_deref()), ("xterm", Some("/a dir")));
    assert_eq!(args[..3], ["-T", "Aider", "-e"]);
    let e = terminal_for(&[]).unwrap_err();
    assert!(e.contains("no terminal app was found") && e.contains("Ptyxis") && e.contains("xdg-terminal-exec"), "{e}");
}

/// Not a test on its own: run by the test below with `PATH` set to a folder that holds only a fake
/// `ptyxis` (so no real terminal can open).
#[cfg(unix)]
#[test]
fn terminal_child() {
    let Some(mark) = std::env::var_os("LLM_PANEL_TEST_TERMINAL") else { return };
    let mark = std::path::PathBuf::from(mark);
    assert_eq!(std::env::var_os("PATH").as_deref(), mark.parent().map(|d| d.as_os_str()), "PATH must hold only the fake terminal");
    let mut c = platform::desktop::launch_in_terminal("/", "t", std::path::Path::new("/opt/x/aider"), &["a b"], &[("LLM_PANEL_TEST_KEY", "v 1"), ("LLM_PANEL_TEST_OTHER", "2")])
        .expect("the terminal on the PATH");
    assert!(c.wait().unwrap().success());
}

/// The terminal is looked for on the `PATH`, started with the program's arguments as they are,
/// and gets the extra environment variables.
#[cfg(unix)]
#[test]
fn a_terminal_on_the_path_is_started() {
    let d = std::env::temp_dir().join(format!("llm-panel-terminal-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let mark = d.join("ran");
    let fake = d.join("ptyxis");
    // shell builtins only: the PATH holds nothing else
    std::fs::write(&fake, format!("#!/bin/sh\nprintf '%s\\n' \"$LLM_PANEL_TEST_KEY\" \"$LLM_PANEL_TEST_OTHER\" \"$@\" > '{}'\n", mark.display())).unwrap();
    platform::fs::set_mode(&fake, 0o755).unwrap();
    let out = child_of_this_test("terminal_child", &[("LLM_PANEL_TEST_TERMINAL", mark.to_str().unwrap())]).env("PATH", &d).output().unwrap();
    let ran = std::fs::read_to_string(&mark).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(ran.lines().collect::<Vec<_>>(), ["v 1", "2", "--standalone", "--new-window", "--working-directory=/", "--", "/opt/x/aider", "a b"]);
}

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

/// The model card's RAM meter: in use and installed, in MiB.
#[test]
fn ram_in_use_is_read() {
    let (used, total) = platform::sys::ram_mib().expect("the RAM can be read");
    assert!(total > 0 && used > 0 && used <= total, "{used} of {total} MiB");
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

/// A socket path names the same pipe in every version, so that an older program still finds a
/// newer one's. Checked on both systems, since the function is plain text work.
#[test]
fn pipe_names_stay_as_they_are() {
    use std::path::Path;
    assert_eq!(
        platform::pipe_name(Path::new(r"C:\Users\jeremy\AppData\Local\jcode\run\jcode-api.sock")),
        r"\\.\pipe\jcode-api-5e00c01702e8cfe4"
    );
    assert_eq!(platform::pipe_name(Path::new(r"C:\a\b\jcode.sock")), r"\\.\pipe\jcode-52dfdb00b2f35a71");
}

/// Takes a real screenshot of the display the environment names and saves it where
/// `LLM_PANEL_SHOT_TEST_OUT` says. Never run by `cargo test`; run by hand against a private
/// display, in an environment of its own (`env -i`), so the real screen is never touched:
/// `env -i HOME=… XDG_RUNTIME_DIR=… WAYLAND_DISPLAY=… DBUS_SESSION_BUS_ADDRESS=…
/// LLM_PANEL_SHOT_TEST_OUT=/x/shot.png <the platform test binary> --ignored --exact
/// screenshot_of_the_display_the_environment_names`. `LLM_PANEL_SHOT_TEST_STOP_AFTER` (seconds)
/// stops it partway, as the Stop button does; `LLM_PANEL_SHOT_TEST_LINGER` (seconds) keeps the
/// program running that long afterwards, as LocalLM would (a late answer is still awaited).
#[test]
#[ignore]
fn screenshot_of_the_display_the_environment_names() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let out = std::env::var_os("LLM_PANEL_SHOT_TEST_OUT").expect("LLM_PANEL_SHOT_TEST_OUT: where the picture goes");
    let cancel = Arc::new(AtomicBool::new(false));
    if let Some(secs) = std::env::var("LLM_PANEL_SHOT_TEST_STOP_AFTER").ok().and_then(|s| s.parse::<f64>().ok()) {
        let c = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs_f64(secs));
            c.store(true, Ordering::Relaxed);
        });
    }
    let t0 = std::time::Instant::now();
    match platform::screen::capture(&cancel) {
        Ok(shot) => {
            shot.img.save(&out).unwrap();
            println!("SHOT {}x{} with {} ({} monitors, {} missed) in {:.2}s", shot.img.width(), shot.img.height(), shot.method, shot.monitors, shot.missed, t0.elapsed().as_secs_f64());
        }
        Err(e) => println!("NO SHOT after {:.2}s: {e:?}", t0.elapsed().as_secs_f64()),
    }
    if let Some(secs) = std::env::var("LLM_PANEL_SHOT_TEST_LINGER").ok().and_then(|s| s.parse::<f64>().ok()) {
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
    }
}

/// A program behind the wall can't reach the folder in any of the ways out of a namespace, this
/// process still sees what it needs of the program, and ssh still works there.
#[cfg(unix)]
#[test]
fn a_folder_is_hidden_from_a_program_and_all_it_starts() {
    use std::io::Read;
    let base = std::env::temp_dir().join(format!("lp-wall-{}", std::process::id()));
    let dir = base.join("home/.keys");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(base.join("at")).unwrap();
    std::fs::write(dir.join("k.json"), "SECRET-KEY").unwrap();
    std::fs::write(base.join("home/other"), "seen").unwrap();
    if !std::process::Command::new("unshare").args(["-Um", "true"]).status().is_ok_and(|s| s.success()) {
        eprintln!("left out: this computer has no namespaces for users");
        return;
    }
    platform::wall::works(&dir).unwrap();
    let me = std::process::id();
    let run = |script: &str, stop: bool| {
        let mut c = std::process::Command::new("/bin/sh");
        c.args(["-c", script, "sh"]).arg(&dir).arg(base.join("home")).arg(base.join("at")).arg(me.to_string());
        c.env("WALL_TEST", "yes").current_dir(&base).stdin(if stop { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        platform::wall::spawn_owned_without(&mut c, &dir).unwrap()
    };
    let out = |script: &str| {
        let o = run(script, false).wait_with_output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    };
    assert_eq!(out("ls -A \"$1\"; cat \"$2/other\""), "seen");
    for way in [
        "cat \"$1/k.json\"",
        "grep -r SECRET \"$2\"",
        "cat /proc/$4/root\"$1\"/k.json",
        "cd /proc/$4/cwd && cat \"$1/k.json\"",
        "umount \"$1\"; umount -l \"$1\"; cat \"$1/k.json\"",
        "unshare -Urm sh -c 'umount \"$1\"; umount -l \"$1\"; cat \"$1/k.json\"' sh \"$1\"",
        "unshare -Urm sh -c 'mount --bind \"$2\" \"$3\"; cat \"$3/.keys/k.json\"; mount --rbind \"$2\" \"$3\"; umount \"$3/.keys\"; cat \"$3/.keys/k.json\"' sh \"$1\" \"$2\" \"$3\"",
        "nsenter -t $4 -m cat \"$1/k.json\"; nsenter -t $4 -U -m cat \"$1/k.json\"; nsenter -t $4 -U cat \"$1/k.json\"",
        "bwrap --dev-bind / / cat \"$1/k.json\"",
        "setsid sh -c 'cat \"$1/k.json\"' sh \"$1\"",
    ] {
        let o = out(way);
        assert!(!o.contains("SECRET-KEY"), "{way}: {o}");
    }
    // nothing of this process's own
    let o = out("for f in environ maps mem; do head -c1 /proc/$4/$f >/dev/null 2>&1 && echo GOT $f; done; for f in /proc/$4/fd/*; do readlink $f; head -c1 $f 2>/dev/null; done; readlink /proc/$4/cwd /proc/$4/root");
    assert_eq!(o, "", "of LocalLM's process");
    // nothing of the program that started it either: not its memory, and no core dump of it
    if platform::wall::memory_guarded() {
        assert_eq!(out("sh -c 'head -c1 /proc/$PPID/mem >/dev/null 2>&1 && echo GOT; :'; :"), "");
    }
    assert_eq!(out("ulimit -Sc; ulimit -Hc; ulimit -c 100 2>/dev/null && echo RAISED").trim(), "0\n0");
    assert!(out("echo x > \"$1/new\"").contains("Read-only"), "{}", out("echo x > \"$1/new\""));
    for f in ["/usr/lib/systemd/ssh_config.d/20-systemd-ssh-proxy.conf"].iter().filter(|f| std::path::Path::new(f).exists()) {
        assert!(out(&format!("cat {f}; echo x >> {f}")).contains("Read-only"), "the copies can't be changed");
    }
    // ssh takes the system's settings, whose files are root's
    if std::path::Path::new("/usr/bin/ssh").exists() {
        let plain = std::process::Command::new("/usr/bin/ssh").args(["-F", "/etc/ssh/ssh_config", "-G", "localhost"]).output().unwrap();
        let o = out("/usr/bin/ssh -F /etc/ssh/ssh_config -G localhost");
        assert!(!plain.status.success() || o.contains("hostname localhost"), "{o}");
    }
    // the folder is as it was outside, and stays so when its file is replaced
    let mut c = run("read x; cat \"$1/k.json\"; echo x > \"$1/k.json\"", true);
    let pid = c.id() as i32;
    std::fs::write(dir.join("new"), "SECRET-KEY 2").unwrap();
    std::fs::rename(dir.join("new"), dir.join("k.json")).unwrap();
    // what the Running list reads of a program
    // (a program that has just started has an empty environment for some milliseconds)
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while platform::proc::starting(pid) && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(platform::proc::env_value(pid, "WALL_TEST").as_deref(), Some("yes"));
    assert_eq!(platform::proc::cwd(pid), Some(std::fs::canonicalize(&base).unwrap()));
    assert!(std::fs::read_dir(format!("/proc/{pid}/fd")).unwrap().count() >= 3);
    assert_eq!(platform::proc::facts_of(pid).map(|f| (f.ppid, f.pgid)), Some((me as i32, pid)));
    drop(c.stdin.take());
    let mut text = String::new();
    c.stdout.take().unwrap().read_to_string(&mut text).unwrap();
    c.wait().unwrap();
    assert_eq!((text.as_str(), std::fs::read_to_string(dir.join("k.json")).unwrap().as_str()), ("", "SECRET-KEY 2"));
    // it ends with a signal, group and all
    let mut c = run("sleep 60 & wait", true);
    platform::proc::signal_group(c.id() as i32, Sig::Term);
    assert!(!c.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&base);
}

/// A program behind the wall ends when the thread that started it does, as without one.
#[cfg(unix)]
#[test]
fn a_program_behind_the_wall_ends_with_its_owner() {
    let dir = std::env::temp_dir().join(format!("lp-wall-owner-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    if !std::process::Command::new("unshare").args(["-Um", "true"]).status().is_ok_and(|s| s.success()) {
        return;
    }
    let at = dir.clone();
    let mut c = std::thread::spawn(move || {
        let mut c = std::process::Command::new("/bin/sleep");
        platform::wall::spawn_owned_without(c.arg("60"), &at).unwrap()
    })
    .join()
    .unwrap();
    let t0 = std::time::Instant::now();
    assert!(!c.wait().unwrap().success() && t0.elapsed() < Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Another launch says "raise" and is gone before the window listens again: it's heard all the same.
#[test]
fn a_client_that_is_gone_already_is_still_heard() {
    use std::io::{Read, Write};
    let sock = std::env::temp_dir().join(format!("lp-gone-{}.sock", std::process::id()));
    let l = platform::ipc::Listener::bind(&sock).unwrap();
    for i in 0..5 {
        let mut c = platform::ipc::Stream::connect(&sock).unwrap();
        c.write_all(format!("raise{i}").as_bytes()).unwrap();
        drop(c);
        let (mut s, _) = l.accept().expect("the one that has gone");
        let mut said = String::new();
        s.read_to_string(&mut said).unwrap();
        assert_eq!(said, format!("raise{i}"));
    }
    drop(l);
    let _ = std::fs::remove_file(&sock);
}
