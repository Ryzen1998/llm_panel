//! LocalLM's window in Qt Quick (CLAUDE.md, "Qt app"). The engine is `llm_panel_engine`; this crate adds the QML screens, the
//! QObjects they use, the chat thread that runs the engine's core for them, and artifacts inside
//! the window (Qt WebEngine, feature `webengine`).
// (Windows: a windowed program, which gets no console of its own)
#![cfg_attr(not(test), windows_subsystem = "windows")]
#![recursion_limit = "256"] // the Code screen's `json!` blocks
mod app;
mod app_window;
mod apps;
#[cfg(any(feature = "webengine", test))]
mod artifacts;
#[cfg(any(feature = "webengine", test))]
mod assets;
#[cfg_attr(not(feature = "webengine"), allow(dead_code))]
mod libs;
#[cfg(test)]
mod child_test;
mod chats;
mod code;
mod code_models;
mod code_rows;
mod code_script;
mod demo;
mod fake_server;
mod formula;
mod hub;
mod markdown;
mod mcp_page;
mod messages;
mod pane;
#[cfg(any(feature = "webengine", test))]
mod pages;
mod running;
#[cfg(any(feature = "webengine", test))]
mod saved;
mod agent_prefs;
mod rows;
mod session;
mod setup_page;
#[cfg(any(feature = "webengine", test))]
mod standalone;
mod start;
mod terminal;
mod theme;
mod themes;
mod tools;
mod vendors;

use llm_panel_engine::{daemon, platform};

fn main() {
    // the platform's own hidden helpers (Windows: the one that sends a Ctrl+C to a console)
    platform::run_helper_if_asked(&std::env::args().skip(1).collect::<Vec<_>>());
    match std::env::args().nth(1).as_deref() {
        // LocalLM's own MCP server, as the Code screen's coding agent runs it
        Some(a) if a == llm_panel_engine::plan::MCP_ARG => llm_panel_engine::plan::mcp_main(),
        Some("--version") => {
            println!("locallm-app {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--demo-data") => std::process::exit(demo::run()),
        // at login on Windows: the daemon with no console (`desktop::install_autostart`)
        Some("daemon") if platform::WINDOWS => {
            platform::user::init_home();
            platform::direct::init();
            std::process::exit(daemon::run().map_or(1, |_| 0));
        }
        // an installed app's own window: the artifact alone, no chat, no model
        Some("--app") => start::end(app_window::run(&std::env::args().nth(2).unwrap_or_default())),
        _ => {}
    }
    // the data folder is `$HOME/local-llm` (on Windows `HOME` becomes `%USERPROFILE%` if unset)
    platform::user::init_home();
    platform::direct::init();
    if let Some(code) = fake_server::named_as_engine() {
        std::process::exit(code);
    }
    // under test, Start runs this program as the scripted model server (`fake_server.rs`)
    if std::env::var_os("LLM_PANEL_QT_SERVE").is_some() {
        if std::env::var_os("LLM_PANEL_QT_FAKE").is_none() || demo::not_real_home().is_err() {
            eprintln!("locallm-app: refusing: the scripted model server runs only under test, in a fake home");
            std::process::exit(2);
        }
        std::process::exit(fake_server::serve_as_model());
    }
    // under test, a tool the Tools menu opens is this program, standing in for it
    if std::env::var_os("LLM_PANEL_QT_TOOL").is_some() {
        if std::env::var_os("LLM_PANEL_QT_FAKE").is_none() || demo::not_real_home().is_err() {
            eprintln!("locallm-app: refusing: a tool's stand-in runs only under test, in a fake home");
            std::process::exit(2);
        }
        std::process::exit(fake_server::stand_in_tool());
    }
    if let Err(e) = check_test_setup() {
        eprintln!("locallm-app: {e}");
        std::process::exit(2);
    }
    // one window on the chats and settings (a lock and a socket). A
    // second launch brings the open window forward instead.
    let (window, listener) = match daemon::start_window() {
        daemon::WindowStart::Raised => return,
        daemon::WindowStart::Refused(msg) => {
            eprintln!("locallm-app: {msg}");
            platform::desktop::alert("LocalLM didn't open", &msg);
            std::process::exit(1);
        }
        daemon::WindowStart::Open(lock, listener) => (lock, listener),
    };
    if let Some(l) = listener {
        // (a test window says so, for the kit's checks)
        let say = std::env::var_os("LLM_PANEL_QT_FAKE").is_some();
        daemon::serve_raises(l, move || {
            if say {
                println!("raise: another launch asked for this window");
            }
            start::ffi::raise_window();
        });
    }
    // (Windows: the taskbar groups the window with the Start menu's shortcut)
    let _ = platform::launcher::set_app_id("LocalLM");
    cxx_qt::init_crate!(cxx_qt_lib);
    cxx_qt::init_crate!(llm_panel_qt);
    cxx_qt::init_qml_module!("LlmPanel");
    #[cfg(feature = "webengine")]
    artifacts::before_qt(artifacts::Net::Pane);
    // a logout, a shutdown or `kill` ends it as closing the window does (the chat thread sees to it)
    platform::signals::catch_stop_requests();
    // (beside the taking down of the window, which may never end: `start::TAKE_DOWN`)
    start::at_the_end(|| {
        save_artifacts();
        // the coding agent ends, and what it started with it, whatever the quit prompt said
        code::shutdown();
        // a reply still streaming is saved as far as it came
        hub::shutdown();
    });
    let code = start::ffi::run();
    start::finish();
    // (what an artifact saved in its last moment was still on its way then: it comes while the web engine is taken down)
    save_artifacts();
    drop(window);
    start::end(code);
}

fn save_artifacts() {
    #[cfg(feature = "webengine")]
    saved::flush();
}

/// Test windows talk only to the scripted server, in a home and a runtime folder of their own:
/// they never reach a model server, the owner's chats, or the owner's open window.
fn check_test_setup() -> Result<(), String> {
    let fake = std::env::var_os("LLM_PANEL_QT_FAKE").is_some();
    if std::env::var_os("LLM_PANEL_QT_STEPS").is_some() && !fake {
        return Err("refusing: a test window (LLM_PANEL_QT_STEPS) needs LLM_PANEL_QT_FAKE, so it never reaches a model server".into());
    }
    if !fake {
        return Ok(());
    }
    demo::not_real_home().map_err(|e| format!("LLM_PANEL_QT_FAKE: {e}"))?;
    // (its own ports and settings, and setup's stand-ins: only where nobody's model server can be reached)
    if std::env::var("LLM_PANEL_QT_FAKE").is_ok_and(|f| f == "own") {
        let nets = std::fs::read_to_string("/proc/self/net/dev").unwrap_or_default();
        if nets.lines().skip(2).any(|l| !l.trim_start().starts_with("lo:")) || std::env::var_os("LLM_PANEL_SETUP_SOURCES").is_none() {
            return Err("refusing: LLM_PANEL_QT_FAKE=own wants a network of its own and LLM_PANEL_SETUP_SOURCES (qt/kit/setup-real.py)".into());
        }
    }
    // a test never searches the web: it asks a stand-in on this computer (tests/dsh/fake_search.py),
    // or nobody
    let port = std::env::var("LLM_PANEL_QT_SEARCH").ok().and_then(|p| p.parse().ok()).unwrap_or(9);
    llm_panel_engine::web_search::use_stand_in(port, std::time::Duration::from_millis(300));
    #[cfg(target_os = "linux")]
    {
        let real = std::path::PathBuf::from(format!("/run/user/{}", platform::user::id())).join("llm-panel.sock");
        if daemon::window_sock_path() == real {
            return Err(format!(
                "refusing: LLM_PANEL_QT_FAKE with the real window socket ({}); set LLM_PANEL_SOCK or another XDG_RUNTIME_DIR",
                real.display()
            ));
        }
    }
    Ok(())
}
