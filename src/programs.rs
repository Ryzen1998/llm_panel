//! LocalLM's programs and where they are. On Linux it is two: `locallm`, the command (the helper
//! modes, no Qt: they start often and must start fast), and `locallm-app`, the window (Qt Quick),
//! which `locallm` runs when there's no subcommand. Both are installed side by side in
//! `~/local-llm/bin`; `~/.local/bin/locallm` links to the command.

use crate::platform;
use crate::store::root;
use std::path::{Path, PathBuf};

/// The app's name, wherever a person or the model reads it.
pub const NAME: &str = "LocalLM";
/// The command: `locallm`, and the desktop entry's id (`locallm.desktop`, the window's app id).
pub const COMMAND: &str = "locallm";
/// The command people type on this system: `locallm`; on Windows, where the egui app still ships
/// (until its own step), `llm-panel`.
pub const CLI: &str = if platform::WINDOWS { "llm-panel" } else { COMMAND };
/// The window's program (Qt Quick), beside the command.
pub const APP: &str = "locallm-app";

/// `name` as a program file on this system (`.exe` on Windows).
pub fn file_name(name: &str) -> String {
    format!("{name}{}", if platform::WINDOWS { ".exe" } else { "" })
}

/// Where setup and the install script put the programs: `~/local-llm/bin`.
pub fn bin_dir() -> PathBuf {
    root().join("bin")
}

/// The installed program `name` (`~/local-llm/bin/<name>`), whether or not it's there.
pub fn installed(name: &str) -> PathBuf {
    bin_dir().join(file_name(name))
}

/// The program `name` in this program's own folder (links followed: started through
/// `~/.local/bin/locallm`, that's `~/local-llm/bin`), if it's there.
pub fn beside_me(name: &str) -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let me = platform::fs::canonicalize(&me).unwrap_or(me);
    beside(&me, name)
}

/// The program `name` in the folder of `program`, if it's there.
pub fn beside(program: &Path, name: &str) -> Option<PathBuf> {
    let p = program.parent()?.join(file_name(name));
    p.is_file().then_some(p)
}

/// The Qt packages a missing library comes from (Arch's names: qt6-base and so on), for the
/// message when the window can't start. Unknown libraries are named as they are.
pub fn packages_for(libraries: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for lib in libraries {
        let pkg = if lib.starts_with("libQt6WebEngine") {
            "qt6-webengine"
        } else if lib.starts_with("libQt6WebChannel") {
            "qt6-webchannel"
        } else if lib.starts_with("libQt6Positioning") {
            "qt6-positioning"
        } else if lib.starts_with("libQt6Qml") || lib.starts_with("libQt6Quick") {
            "qt6-declarative"
        } else if lib.starts_with("libQt6") {
            "qt6-base"
        } else {
            lib.as_str()
        };
        if !out.iter().any(|p| p == pkg) {
            out.push(pkg.to_string());
        }
    }
    out
}

/// What to tell the user when the window's program can't start for want of libraries.
pub fn missing_message(libraries: &[String]) -> String {
    format!(
        "LocalLM's window needs Qt 6, and these libraries weren't found: {}.\n\
         Install them with your package manager (on Arch and CachyOS: sudo pacman -S --needed {}), then open LocalLM again.",
        libraries.join(", "),
        packages_for(libraries).join(" ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_qt_libraries_name_their_packages() {
        let libs: Vec<String> = ["libQt6WebEngineQuick.so.6", "libQt6WebEngineCore.so.6", "libQt6Quick.so.6", "libQt6Core.so.6", "libQt6WebChannel.so.6", "libfoo.so.1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(packages_for(&libs), ["qt6-webengine", "qt6-declarative", "qt6-base", "qt6-webchannel", "libfoo.so.1"]);
        let m = missing_message(&libs[2..4]);
        assert!(m.contains("libQt6Quick.so.6, libQt6Core.so.6") && m.contains("pacman -S --needed qt6-declarative qt6-base"), "{m}");
    }

    #[test]
    fn a_program_beside_another() {
        let d = std::env::temp_dir().join(format!("lp-programs-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(file_name(APP)), b"").unwrap();
        assert_eq!(beside(&d.join(file_name(COMMAND)), APP), Some(d.join(file_name(APP))));
        assert_eq!(beside(&d.join(file_name(COMMAND)), "nothing-here"), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
