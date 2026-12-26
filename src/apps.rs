//! The other programs LocalLM launches and keeps an eye on: OpenCode, Aider, DeepSeek Harness and
//! Hermes. Their processes are found by what they run (`platform::proc::find_user_procs`), so the
//! window and the daemon agree on what's using the model.
use crate::platform;
use crate::store;
use platform::proc::find_user_procs;
use std::path::PathBuf;

pub fn hermes_bin() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/bin/hermes")
}

pub fn hermes_installed() -> bool {
    hermes_bin().is_file()
}

/// Hermes is using the model: the dashboard, or a `hermes gateway` (started elsewhere, e.g. by
/// systemd). Only for the idle-unload exemption — never used to decide what to stop.
pub fn hermes_in_use() -> bool {
    !find_user_procs(|comm, argv| is_hermes_dashboard(comm, argv) || is_hermes_gateway(comm, argv)).is_empty()
}

/// A Hermes process. The installed launcher runs `python3 -I -c '<script>' <args>` and Hermes names
/// its process `hermes` (so `comm` is `hermes`); other layouts run `hermes …` or `python …/hermes …`.
fn is_hermes_proc(comm: &[u8], argv: &[&[u8]]) -> bool {
    comm == b"hermes" || argv.iter().take(2).any(|a| arg_basename(a) == b"hermes")
}

/// The Hermes dashboard server (`hermes dashboard …`), not the short-lived `hermes dashboard --stop`.
fn is_hermes_dashboard(comm: &[u8], argv: &[&[u8]]) -> bool {
    is_hermes_proc(comm, argv) && argv.iter().any(|a| *a == b"dashboard") && !argv.iter().any(|a| *a == b"--stop")
}

/// The Hermes messaging gateway (`hermes gateway …`).
fn is_hermes_gateway(comm: &[u8], argv: &[&[u8]]) -> bool {
    is_hermes_proc(comm, argv) && argv.iter().any(|a| *a == b"gateway")
}

pub fn hermes_dashboard_pids() -> Vec<i32> {
    find_user_procs(is_hermes_dashboard)
}

/// File-name part of an argv entry (`/usr/bin/foo` → `foo`).
fn arg_basename(a: &[u8]) -> &[u8] {
    a.rsplit(|&b| b == b'/').next().unwrap_or(a)
}

/// Whether `argv` has `flag` immediately followed by exactly `value`.
fn has_flag_value(argv: &[&[u8]], flag: &str, value: &str) -> bool {
    argv.windows(2).any(|w| w[0] == flag.as_bytes() && w[1] == value.as_bytes())
}

/// The process is the tool `name` itself: run directly (`name …`) or as a script by an interpreter
/// (`python …/name …`, `node …/name …`) — not a terminal emulator whose argv merely contains it
/// (`konsole … -e …/name …`).
fn runs_tool(argv: &[&[u8]], name: &str) -> bool {
    argv.iter().take(2).any(|a| arg_basename(a) == name.as_bytes())
}

/// `argv` is a DeepSeek Harness launched by the panel (`node …/dsh … --patch <patch>`).
fn is_panel_dsh(argv: &[&[u8]], patch: &str) -> bool {
    // (on Windows `node …\\dsh\\lib\\bin.js`)
    let script = crate::platform::WINDOWS && argv.get(1).is_some_and(|a| String::from_utf8_lossy(a).replace('\\', "/").ends_with("/dsh/lib/bin.js"));
    (script || runs_tool(argv, "dsh")) && has_flag_value(argv, "--patch", patch)
}

/// `argv` is an Aider launched by the panel (`python …/aider … --model-metadata-file <meta>`).
fn is_panel_aider(argv: &[&[u8]], meta: &str) -> bool {
    runs_tool(argv, "aider") && has_flag_value(argv, "--model-metadata-file", meta)
}

/// `argv` is OpenCode's background service (`opencode serve --service`), which stays up without
/// anyone using the model.
fn is_opencode_service(argv: &[&[u8]]) -> bool {
    argv.iter().any(|a| *a == b"serve") && argv.iter().any(|a| *a == b"--service")
}

/// DeepSeek Harness instances launched by the panel (`dsh … --patch <root>/dsh-patch.yml`).
pub fn dsh_pids() -> Vec<i32> {
    let patch = store::root().join("dsh-patch.yml").to_string_lossy().into_owned();
    find_user_pids(|argv| is_panel_dsh(argv, &patch))
}

/// Aider instances launched by the panel (`aider … --model-metadata-file <root>/aider-model.json`).
pub fn aider_pids() -> Vec<i32> {
    let meta = store::root().join("aider-model.json").to_string_lossy().into_owned();
    find_user_pids(|argv| is_panel_aider(argv, &meta))
}

/// Interactive OpenCode sessions: the executable (or the script run by an interpreter) is named
/// `opencode`, excluding its background service (`opencode serve --service`), which runs without a
/// user and isn't something the panel started.
pub fn opencode_pids() -> Vec<i32> {
    find_user_pids(|argv| runs_tool(argv, "opencode") && !is_opencode_service(argv))
}

/// PIDs of the current user's processes (other than this one) whose argv satisfies `pred`.
pub fn find_user_pids(pred: impl Fn(&[&[u8]]) -> bool) -> Vec<i32> {
    find_user_procs(|_, argv| pred(argv))
}


pub fn notify_desktop(title: &str, body: &str) {
    platform::desktop::notify(title, body);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_matching() {
        // OpenCode: interactive sessions count, the background service doesn't
        let oc_tui: Vec<&[u8]> = vec![b"opencode"];
        let oc_node: Vec<&[u8]> = vec![b"/usr/bin/node", b"/home/u/.local/bin/opencode", b"run"];
        let oc_svc: Vec<&[u8]> = vec![b"/home/u/.opencode/bin/opencode", b"serve", b"--service"];
        let oc_pty: Vec<&[u8]> = vec![b"/home/u/.cache/opencode/bin/opencode-pty/0.6/opencode-pty", b"daemon"];
        assert!(runs_tool(&oc_tui, "opencode") && !is_opencode_service(&oc_tui));
        assert!(runs_tool(&oc_node, "opencode") && !is_opencode_service(&oc_node));
        assert!(runs_tool(&oc_svc, "opencode") && is_opencode_service(&oc_svc));
        assert!(!runs_tool(&oc_pty, "opencode"));

        // DeepSeek Harness: `node …/.bin/dsh web --patch <file>`, not an editor or the terminal that launched it
        let patch = "/r/dsh-patch.yml";
        let dsh: Vec<&[u8]> = vec![b"node", b"/r/dsh/node_modules/.bin/dsh", b"web", b"--patch", b"/r/dsh-patch.yml"];
        let dsh_direct: Vec<&[u8]> = vec![b"/r/dsh/node_modules/.bin/dsh", b"web", b"--patch", b"/r/dsh-patch.yml"];
        assert!(is_panel_dsh(&dsh, patch) && is_panel_dsh(&dsh_direct, patch));
        assert!(!is_panel_dsh(&dsh, "/r/dsh-patch.yml.bak"));
        let vim: Vec<&[u8]> = vec![b"vim", b"/r/dsh-patch.yml"];
        assert!(!is_panel_dsh(&vim, patch));
        let konsole: Vec<&[u8]> = vec![
            b"konsole", b"--workdir", b"/p", b"-p", b"tabtitle=DeepSeek Harness", b"-e",
            b"/r/dsh/node_modules/.bin/dsh", b"web", b"--patch", b"/r/dsh-patch.yml",
        ];
        let kitty: Vec<&[u8]> = vec![b"kitty", b"--directory", b"/p", b"--title", b"t", b"/r/dsh/node_modules/.bin/dsh", b"web", b"--patch", b"/r/dsh-patch.yml"];
        assert!(!is_panel_dsh(&konsole, patch) && !is_panel_dsh(&kitty, patch));

        // Aider: `~/.local/bin/aider` is a uv script, so the process is `python …/aider …`
        let meta = "/r/aider-model.json";
        let aider: Vec<&[u8]> = vec![
            b"/home/u/.local/share/uv/tools/aider-chat/bin/python", b"/home/u/.local/bin/aider",
            b"--model", b"openai/local", b"--model-metadata-file", b"/r/aider-model.json",
        ];
        let aider_plain: Vec<&[u8]> = vec![b"aider", b"--model-metadata-file", b"/r/aider-model.json"];
        assert!(is_panel_aider(&aider, meta) && is_panel_aider(&aider_plain, meta));
        let term: Vec<&[u8]> = vec![b"/usr/bin/konsole", b"-e", b"/home/u/.local/bin/aider", b"--model-metadata-file", b"/r/aider-model.json"];
        assert!(!is_panel_aider(&term, meta));
        let other_aider: Vec<&[u8]> = vec![b"aider", b"--model-metadata-file", b"/elsewhere/aider-model.json"];
        assert!(!is_panel_aider(&other_aider, meta));

        // Hermes: the installed launcher runs `python3 -I -c '<script>' …` and names the process `hermes`
        let script: &[u8] = b"import os, re, sys\nsys.path.insert(0, '/home/u/.hermes/hermes-agent')\n# dashboard gateway hermes\n";
        let py: &[u8] = b"/home/u/.hermes/tools/python-3.14/bin/python3";
        let dash: Vec<&[u8]> = vec![py, b"-I", b"-c", script, b"dashboard", b"--port", b"9119", b"--host", b"127.0.0.1", b"--no-open", b"--skip-build"];
        let gateway: Vec<&[u8]> = vec![py, b"-I", b"-c", script, b"gateway", b"run"];
        let stopper: Vec<&[u8]> = vec![py, b"-I", b"-c", script, b"dashboard", b"--stop"];
        let tui: Vec<&[u8]> = vec![py, b"-I", b"-c", script];
        assert!(is_hermes_dashboard(b"hermes", &dash));
        assert!(!is_hermes_dashboard(b"hermes", &gateway) && is_hermes_gateway(b"hermes", &gateway));
        assert!(!is_hermes_gateway(b"hermes", &dash));
        assert!(!is_hermes_dashboard(b"hermes", &stopper));
        assert!(!is_hermes_dashboard(b"hermes", &tui) && !is_hermes_gateway(b"hermes", &tui));
        // some other python3 whose argv happens to say `dashboard` is not Hermes
        let other_py: Vec<&[u8]> = vec![py, b"-I", b"-c", b"print(1)", b"dashboard"];
        assert!(!is_hermes_dashboard(b"python3", &other_py));
        // other install layouts: `hermes dashboard`, `python …/hermes dashboard` (comm is then the interpreter)
        let venv: Vec<&[u8]> = vec![b"/home/u/.hermes/venv/bin/python", b"/home/u/.local/bin/hermes", b"dashboard", b"--port", b"9119"];
        let direct: Vec<&[u8]> = vec![b"hermes", b"dashboard"];
        assert!(is_hermes_dashboard(b"python", &venv) && is_hermes_dashboard(b"hermes", &direct));
        let notes: Vec<&[u8]> = vec![b"less", b"hermes-dashboard-notes.txt"];
        assert!(!is_hermes_dashboard(b"less", &notes));
    }
}
