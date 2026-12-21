//! Launchers for artifacts installed as apps, on Linux. A `.desktop` file and an icon are plain
//! files the engine writes itself (`artifact_apps.rs`), and the window's app id comes from Qt
//! (`QGuiApplication::setDesktopFileName`), so only Windows needs the system here: these are the
//! Windows parts' stand-ins.

use std::path::{Path, PathBuf};

/// A Windows shortcut (`.lnk`): Windows only.
pub fn shortcut(_lnk: &Path, _target: &Path, _args: &str, _dir: &Path, _icon: &Path, _description: &str, _app_id: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "shortcuts are made on Windows only"))
}

/// The Start menu's Programs folder and the desktop's folder: Windows only.
pub fn known_folders() -> (Option<PathBuf>, Option<PathBuf>) {
    (None, None)
}

/// The process's AppUserModelID: Windows only (nothing to do here).
pub fn set_app_id(_id: &str) -> std::io::Result<()> {
    Ok(())
}
