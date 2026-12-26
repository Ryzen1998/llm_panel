//! `locallm`: LocalLM's command. The helper modes run here, with no Qt, so they start
//! fast: the terminal UI, the daemon, status, stop, install-service, setup, and LocalLM's own MCP
//! server for the Code screen (hidden). With no subcommand, or `--app <id>` (an installed app's
//! window), it runs the window's program, `locallm-app`, from its own folder.

// the terminal UI, kept beside the engine's sources
#[path = "../../src/tui.rs"]
mod tui;

// the engine's modules under the names `tui.rs` uses (`crate::store` and so on)
use llm_panel_engine::{artifact_apps, daemon, glimmer, md_parse as md, memory, plan, platform, programs, proto, server, setup, store};

const USAGE: &str = "\
locallm                  open LocalLM's window
locallm tui              terminal UI — attaches to the background daemon, starting it if needed
locallm daemon           run the headless daemon in the foreground (for systemd)
locallm status           show what the daemon and model are doing
locallm stop             stop the daemon and the model  (--keep-model leaves the model loaded)
locallm install-service  write a systemd user unit that starts the daemon at login
locallm setup            installs the models, the coding agent and the menu entry; asks which
                         (--model qwen|glimmer|both, --no-agent, --opencode, --ctx N, --yes)
locallm setup glimmer    Muse Glimmer alone  (--yes)
locallm --version        print the version";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // LocalLM's own MCP server for the Code screen's sessions (hidden): checked first
    if args.first().map(String::as_str) == Some(plan::MCP_ARG) {
        plan::mcp_main();
    }
    // the platform's own hidden helpers (Windows: the one that sends a Ctrl+C to a console)
    platform::run_helper_if_asked(&args);
    let first = args.first().map(String::as_str);
    // the window, and an installed app's window: the Qt program beside this one
    if matches!(first, None | Some("--app") | Some("--demo-data")) {
        std::process::exit(open_window(&args));
    }
    // the data folder is `$HOME/local-llm` (on Windows `HOME` becomes `%USERPROFILE%` if unset)
    platform::user::init_home();
    platform::direct::init();
    if let Err(e) = cli(&args) {
        eprintln!("locallm: {e}");
        std::process::exit(1);
    }
}

/// Subcommands that never open a window.
fn cli(args: &[String]) -> Result<(), String> {
    let rest = args.get(1..).unwrap_or(&[]);
    let first = args.first().map(String::as_str).unwrap_or_default();
    match first {
        "tui" => platform::sys::open_console(),
        "daemon" => {}
        _ => platform::sys::attach_console(),
    }
    match first {
        "tui" => tui::run(),
        "daemon" => daemon::run(),
        "status" => daemon::cli_status(),
        "stop" => daemon::cli_stop(!rest.iter().any(|a| a == "--keep-model")),
        "install-service" => daemon::cli_install_service(),
        "setup" => setup::run_cli(rest),
        // (hidden: LocalLM's uninstaller on Windows, before it takes the programs away)
        "before-uninstall" if platform::WINDOWS => {
            platform::desktop::remove_entries();
            artifact_apps::rest(&artifact_apps::Places::here()?);
            Ok(())
        }
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        "--version" | "-V" => {
            println!("locallm {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(format!("unknown command: {other}\n\n{USAGE}")),
    }
}

/// Runs `locallm-app` with `args` and waits for it; its exit code. A window that can't start for
/// want of Qt's libraries says which, here and on the desktop (started from the app menu, nobody
/// sees a terminal).
fn open_window(args: &[String]) -> i32 {
    let Some(app) = programs::beside_me(programs::APP) else {
        let me = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        let msg = format!("LocalLM's window program ({}) wasn't found beside {me}. Install LocalLM again.", programs::file_name(programs::APP));
        eprintln!("locallm: {msg}");
        platform::desktop::alert("LocalLM didn't open", &msg);
        return 1;
    };
    // (whatever ends this program ends the window too: it's the one a launcher or `kill` sees)
    let status = match platform::proc::spawn_owned(platform::command(&app).args(args)).and_then(|mut w| w.wait()) {
        Ok(s) => s,
        Err(e) => {
            let msg = format!("LocalLM's window didn't start: {e}");
            eprintln!("locallm: {msg}");
            platform::desktop::alert("LocalLM didn't open", &msg);
            return 1;
        }
    };
    let code = status.code().unwrap_or(1);
    // 127: the dynamic linker gave up before the program ran (a library is missing)
    if code == 127 {
        let missing = platform::sys::missing_libraries(&app);
        if !missing.is_empty() {
            let msg = programs::missing_message(&missing);
            eprintln!("locallm: {msg}");
            platform::desktop::alert("LocalLM didn't open", &msg);
        }
    }
    code
}
