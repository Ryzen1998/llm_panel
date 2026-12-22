// Windows: a windowed program (no console window behind the GUI); `platform::sys` gives the
// subcommands a console
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

// the screens (egui); everything else is the engine's (`llm_panel_engine`, listed in src/engine.rs)
mod app;
mod code;
mod effort_ui;
mod mcp_page;
mod md;
mod memory_ui;
mod setup_ui;
mod terminal;
mod theme;
mod tui;

// the engine's modules, under the names the screens have always used (`crate::store` and so on)
use llm_panel_engine::{agent, api, apps, code_state, daemon, dsh, effort, glimmer, jcode, links, mcp, md_parse, memory, old_artifacts, plan, platform, programs, proto, repaint, review, search, server, setup, store};

/// What the engine calls when something changed: a repaint of this window.
fn waker(ctx: &egui::Context) -> repaint::Repaint {
    let ctx = ctx.clone();
    repaint::Repaint::new(move || ctx.request_repaint())
}

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const USAGE: &str = "\
llm-panel                  open the desktop app
llm-panel tui              terminal UI — attaches to the background daemon, starting it if needed
llm-panel daemon           run the headless daemon in the foreground (for systemd)
llm-panel status           show what the daemon and model are doing
llm-panel stop             stop the daemon and the model  (--keep-model leaves the model loaded)
llm-panel install-service  write a systemd user unit that starts the daemon at login
llm-panel setup            first-time install in the terminal  (--ctx N, --no-opencode, --force)";

/// Subcommands that never open a window. `None` means: carry on and start the GUI.
fn cli(args: &[String]) -> Option<Result<(), String>> {
    let rest = args.get(1..).unwrap_or(&[]);
    let first = args.first()?.as_str();
    // Windows starts LLM Panel without a console: the terminal UI gets a console window of its
    // own; other subcommands print to the terminal they were run from (the daemon to its log: a
    // console would end it when that window closes)
    match first {
        "tui" => platform::sys::open_console(),
        "daemon" => {}
        _ => platform::sys::attach_console(),
    }
    Some(match first {
        "tui" => tui::run(),
        "daemon" => daemon::run(),
        "status" => daemon::cli_status(),
        "stop" => daemon::cli_stop(!rest.iter().any(|a| a == "--keep-model")),
        "install-service" => daemon::cli_install_service(),
        "setup" => setup::run_cli(rest),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        "--version" | "-V" => {
            println!("llm-panel {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(format!("unknown command: {other}\n\n{USAGE}")),
    })
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // jcode's approval hook (hidden): checked first, so nothing else runs before it decides
    if args.first().map(String::as_str) == Some(jcode::GATE_ARG) {
        jcode::gate_main();
    }
    // LLM Panel's own MCP server for Code-screen sessions (hidden): ask_user and present_plan
    if args.first().map(String::as_str) == Some(plan::MCP_ARG) {
        plan::mcp_main();
    }
    if args.first().map(String::as_str) == Some(jcode::REAPER_ARG) {
        jcode::reaper_main(args.get(1).map(String::as_str).unwrap_or(""));
    }
    // the platform's own hidden helpers (Windows: the one that sends a Ctrl+C to a console)
    platform::run_helper_if_asked(&args);
    // the data folder is `$HOME/local-llm` (on Windows `HOME` becomes `%USERPROFILE%` if unset)
    platform::user::init_home();
    platform::direct::init();
    if let Some(res) = cli(&args) {
        if let Err(e) = res {
            eprintln!("llm-panel: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }

    // single instance: a second launch just raises the running window (this app's or the Qt
    // app's: they share the socket and the lock); the daemon and a window keep the same chats and
    // settings in memory, so only one may run
    let (_window, listener) = match daemon::start_window() {
        daemon::WindowStart::Raised => return Ok(()),
        daemon::WindowStart::Refused(msg) => {
            eprintln!("llm-panel: {msg}");
            platform::desktop::alert("LLM Panel didn't open", &msg);
            return Ok(());
        }
        daemon::WindowStart::Open(lock, listener) => (lock, listener),
    };
    let raise = Arc::new(AtomicBool::new(false));

    let saved_size = store::Settings::load().win_size.unwrap_or([1280.0, 840.0]);
    let icon = image::load_from_memory(include_bytes!("../assets/icon.png")).ok().map(|i| {
        let i = i.to_rgba8();
        egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
    });
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LLM Panel")
        .with_app_id("llm-panel")
        .with_inner_size([saved_size[0].max(760.0), saved_size[1].max(520.0)])
        .with_min_inner_size([760.0, 520.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, ..Default::default() };
    let r = eframe::run_native(
        "llm-panel",
        options,
        Box::new(move |cc| {
            if let Some(l) = listener {
                let (raise, ctx) = (raise.clone(), cc.egui_ctx.clone());
                daemon::serve_raises(l, move || {
                    raise.store(true, Ordering::Relaxed);
                    ctx.request_repaint();
                });
            }
            Ok(Box::new(app::App::new(cc, raise)))
        }),
    );
    // (dropping `_window` removes the socket)
    r
}
