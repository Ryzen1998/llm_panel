//! Hiding a folder from a program and all it starts: Windows has no means for it that an ordinary
//! user may use, so the callers fall back on what else protects the folder.

use std::path::Path;
use std::process::{Child, Command};

pub fn spawn_owned_without(_cmd: &mut Command, _dir: &Path) -> std::io::Result<Child> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub fn memory_guarded() -> bool {
    false
}

pub fn works(_dir: &Path) -> Result<(), String> {
    Err("not on Windows".into())
}
