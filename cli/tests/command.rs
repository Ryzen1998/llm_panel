//! `locallm` as people and programs run it: the version and help, an unknown command, LocalLM's
//! own MCP server answering as the Code screen's agent starts it, and the window's program run
//! from the command's folder (a stand-in here), its arguments and exit code passed through.
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_locallm");

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("llm-cmd-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs `bin` with a cleared environment; `HOME/fakebin` first on the PATH (a desktop alert goes
/// to a stand-in `notify-send` there, never to the desktop).
fn run(bin: &Path, args: &[&str], home: &Path) -> (i32, String, String) {
    let path = format!("{}:/usr/bin:/bin", home.join("fakebin").display());
    let out = Command::new(bin).args(args).env_clear().env("HOME", home).env("PATH", path).stdin(Stdio::null()).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn version_help_and_an_unknown_command() {
    let home = dir("help");
    let (code, out, _) = run(Path::new(BIN), &["--version"], &home);
    assert_eq!((code, out.trim()), (0, format!("locallm {}", env!("CARGO_PKG_VERSION")).as_str()));
    let (code, out, _) = run(Path::new(BIN), &["help"], &home);
    assert!(code == 0 && out.contains("locallm tui") && out.contains("locallm setup") && !out.contains("llm-panel"), "{out}");
    let (code, _, err) = run(Path::new(BIN), &["frobnicate"], &home);
    assert!(code == 1 && err.contains("unknown command: frobnicate") && err.contains("locallm status"), "{err}");
    // nothing was written for any of them
    assert!(std::fs::read_dir(&home).unwrap().next().is_none());
    let _ = std::fs::remove_dir_all(&home);
}

/// The Code screen's agent starts `locallm jcode-mcp` with a cleared environment: it answers
/// `initialize` and lists LocalLM's own tools.
#[test]
fn its_own_mcp_server_answers() {
    let mut child = Command::new(BIN)
        .arg("jcode-mcp")
        .env_clear()
        .env("LLM_PANEL_PLAN_SOCK", std::env::temp_dir().join("no-such-panel.sock"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |line: &str| {
        writeln!(stdin, "{line}").unwrap();
        let mut answer = String::new();
        stdout.read_line(&mut answer).unwrap();
        answer
    };
    let init = ask(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#);
    assert!(init.contains("\"serverInfo\"") && init.contains("\"id\":1"), "{init}");
    let tools = ask(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
    assert!(tools.contains("ask_user") && tools.contains("present_plan") && tools.contains("screenshot"), "{tools}");
    let _ = child.kill();
    let _ = child.wait();
}

/// With no subcommand (or `--app <id>`), the command runs `locallm-app` from its own folder,
/// links followed (`~/.local/bin/locallm` is a link), with the arguments as given, and exits with
/// its code; without it, it says what's missing.
#[cfg(unix)]
#[test]
fn it_runs_the_window_beside_it() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let d = dir("window");
    let bin = d.join("local llm/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(BIN, bin.join("locallm")).unwrap();
    let home = d.join("home");
    std::fs::create_dir_all(home.join(".local/bin")).unwrap();
    symlink(bin.join("locallm"), home.join(".local/bin/locallm")).unwrap();
    // no window program: said, in the terminal and on the desktop
    std::fs::create_dir_all(home.join("fakebin")).unwrap();
    let alerts = d.join("alerts.txt");
    std::fs::write(home.join("fakebin/notify-send"), format!("#!/bin/sh\necho \"$@\" >> '{}'\n", alerts.display())).unwrap();
    std::fs::set_permissions(home.join("fakebin/notify-send"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, _, err) = run(&home.join(".local/bin/locallm"), &[], &home);
    assert!(code == 1 && err.contains("locallm-app") && err.contains("wasn't found beside"), "{err}");
    let alert = std::fs::read_to_string(&alerts).unwrap();
    assert!(alert.starts_with("-a LocalLM LocalLM didn't open") && alert.contains("wasn't found beside"), "{alert}");
    // a stand-in that writes down its arguments
    let said = d.join("said.txt");
    std::fs::write(bin.join("locallm-app"), format!("#!/bin/sh\necho \"$@\" > '{}'\nexit 7\n", said.display())).unwrap();
    std::fs::set_permissions(bin.join("locallm-app"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, _, _) = run(&home.join(".local/bin/locallm"), &["--app", "pomodoro-ab12"], &home);
    assert_eq!(code, 7);
    assert_eq!(std::fs::read_to_string(&said).unwrap().trim(), "--app pomodoro-ab12");
    let (code, _, _) = run(&home.join(".local/bin/locallm"), &[], &home);
    assert_eq!((code, std::fs::read_to_string(&said).unwrap().trim()), (7, ""));
    // ending the command, however it ends, ends the window
    let pid_file = d.join("pid.txt");
    std::fs::write(bin.join("locallm-app"), format!("#!/bin/sh\necho $$ > '{0}.new'\nmv '{0}.new' '{0}'\nexec sleep 60\n", pid_file.display())).unwrap();
    let mut me = Command::new(bin.join("locallm")).env_clear().env("HOME", &home).env("PATH", "/usr/bin:/bin").spawn().unwrap();
    let wait = |what: &str, ok: &dyn Fn() -> bool| {
        for _ in 0..100 {
            if ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("{what}");
    };
    wait("the window starts", &|| pid_file.exists());
    let window = std::fs::read_to_string(&pid_file).unwrap().trim().to_string();
    me.kill().unwrap();
    me.wait().unwrap();
    // (gone, or a zombie whoever adopted it hasn't reaped)
    wait("the window ends with the command", &|| {
        std::fs::read_to_string(format!("/proc/{window}/stat")).map_or(true, |s| s.contains(") Z "))
    });
    let _ = std::fs::remove_dir_all(&d);
}
