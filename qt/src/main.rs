//! LLM Panel in Qt Quick: the foundation for moving the screens from egui (CLAUDE.md, "Qt app").
//! The engine (`llm_panel_engine`) is the egui app's own; this crate adds the QML screens, the
//! QObjects they use, and artifacts inside the window (Qt WebEngine, feature `webengine`).
mod app;
#[cfg(any(feature = "webengine", test))]
mod artifacts;
// the viewer's own page code, shared until the viewer goes (only part of it is used here)
#[cfg(any(feature = "webengine", test))]
#[allow(dead_code)]
#[path = "../../viewer/src/assets.rs"]
mod assets;
mod chats;
mod demo;
mod fake_server;
mod markdown;
mod messages;
#[cfg(any(feature = "webengine", test))]
#[allow(dead_code)]
#[path = "../../viewer/src/pages.rs"]
mod pages;
mod start;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--version") => {
            println!("llm-panel-qt {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--demo-data") => std::process::exit(demo::run()),
        _ => {}
    }
    cxx_qt::init_crate!(cxx_qt_lib);
    cxx_qt::init_crate!(llm_panel_qt);
    cxx_qt::init_qml_module!("LlmPanel");
    #[cfg(feature = "webengine")]
    artifacts::before_qt();
    std::process::exit(start::ffi::run());
}
