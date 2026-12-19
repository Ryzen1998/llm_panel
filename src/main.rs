mod agent;
mod api;
mod app;
mod code;
mod core;
mod daemon;
mod guard;
mod jcode;
mod mcp;
mod mcp_page;
mod terminal;
mod md;
mod memory;
mod memory_ui;
mod proto;
mod review;
mod search;
mod server;
mod setup;
mod store;
mod theme;
mod tui;

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn socket_path() -> std::path::PathBuf {
    // tests point a second instance at its own socket so it doesn't just raise the running app
    if let Ok(p) = std::env::var("LLM_PANEL_SOCK") {
        return std::path::PathBuf::from(p);
    }
    daemon::runtime_dir().join("llm-panel.sock")
}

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
    Some(match args.first()?.as_str() {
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
    if args.first().map(String::as_str) == Some(jcode::REAPER_ARG) {
        jcode::reaper_main(args.get(1).map(String::as_str).unwrap_or(""));
    }
    if let Some(res) = cli(&args) {
        if let Err(e) = res {
            eprintln!("llm-panel: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }

    // single instance: a second launch just raises the running window
    let sock = socket_path();
    if let Ok(mut s) = UnixStream::connect(&sock) {
        let _ = s.write_all(b"raise");
        return Ok(());
    }
    // the daemon and the window keep the same chats and settings in memory: only one may run
    let testing = std::env::var("LLM_PANEL_SOCK").is_ok() || std::env::var("LLM_PANEL_SHOT").is_ok();
    let _lock = if testing {
        None
    } else {
        match daemon::try_lock() {
            Ok(l) => Some(l),
            Err(e) => {
                let msg = daemon::window_lock_message(e);
                eprintln!("llm-panel: {msg}");
                let _ = std::process::Command::new("notify-send").args(["-a", "LLM Panel", "LLM Panel didn't open", &msg]).spawn();
                return Ok(());
            }
        }
    };
    let _ = std::fs::remove_file(&sock);
    let raise = Arc::new(AtomicBool::new(false));
    let listener = UnixListener::bind(&sock).ok();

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
                std::thread::spawn(move || {
                    for mut c in l.incoming().flatten() {
                        let mut b = [0u8; 8];
                        let _ = c.read(&mut b);
                        raise.store(true, Ordering::Relaxed);
                        ctx.request_repaint();
                    }
                });
            }
            Ok(Box::new(app::App::new(cc, raise)))
        }),
    );
    let _ = std::fs::remove_file(socket_path());
    r
}
