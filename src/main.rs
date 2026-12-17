mod api;
mod app;
mod md;
mod server;
mod setup;
mod store;
mod theme;

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn socket_path() -> std::path::PathBuf {
    // tests point a second instance at its own socket so it doesn't just raise the running app
    if let Ok(p) = std::env::var("LLM_PANEL_SOCK") {
        return std::path::PathBuf::from(p);
    }
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    std::path::PathBuf::from(dir).join("llm-panel.sock")
}

fn main() -> eframe::Result {
    // single instance: a second launch just raises the running window
    let sock = socket_path();
    if let Ok(mut s) = UnixStream::connect(&sock) {
        let _ = s.write_all(b"raise");
        return Ok(());
    }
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
