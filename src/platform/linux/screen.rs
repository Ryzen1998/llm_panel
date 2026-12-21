//! Screenshots on Linux, chosen by the kind of session:
//!
//! - Wayland: the compositor's own screen copy first (Sway, Hyprland, river, labwc, niri, COSMIC:
//!   nothing is asked or shown), then the desktop portal (GNOME and KDE, which keep screen copy
//!   to themselves: the desktop asks the user once). Never X11 there: on Wayland the X server
//!   (Xwayland) sees only the X apps, not the screen.
//! - X11 (Xfce, Cinnamon, MATE, i3, GNOME or KDE on Xorg): the root window, which spans every
//!   monitor; then the portal.
//!
//! The portal leaves a file (GNOME: `~/Pictures/Screenshot.png`); it's read and removed.

#[path = "screen/dbus.rs"]
pub(super) mod dbus;
#[path = "screen/pixels.rs"]
mod pixels;
#[path = "screen/portal.rs"]
mod portal;
#[path = "screen/wayland.rs"]
mod wayland;
#[path = "screen/x11.rs"]
mod x11;

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use super::{Shot, ShotError};

/// A way to take the screenshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// The Wayland compositor's screen copy (`ext-image-copy-capture`, `wlr-screencopy`).
    Compositor,
    /// The X server's root window.
    X11,
    /// The XDG desktop portal's Screenshot.
    Portal,
}

/// The ways to try, in order, for the session the environment (`get`) describes.
pub fn methods(get: &dyn Fn(&str) -> Option<String>) -> Vec<Method> {
    let has = |k: &str| get(k).is_some_and(|v| !v.trim().is_empty());
    let session = get("XDG_SESSION_TYPE").unwrap_or_default().trim().to_ascii_lowercase();
    if session == "x11" && has("DISPLAY") {
        vec![Method::X11, Method::Portal]
    } else if has("WAYLAND_DISPLAY") {
        vec![Method::Compositor, Method::Portal]
    } else if session == "wayland" {
        vec![Method::Portal]
    } else if has("DISPLAY") {
        vec![Method::X11, Method::Portal]
    } else {
        vec![Method::Portal]
    }
}

/// How long the compositor may take, and the desktop's first-time question may wait for the user.
const COMPOSITOR_WAIT: Duration = Duration::from_secs(10);
const PORTAL_WAIT: Duration = Duration::from_secs(120);

/// Takes a screenshot of every monitor. `cancel` ends a wait (and closes a portal dialog).
pub fn capture(cancel: &AtomicBool) -> Result<Shot, ShotError> {
    capture_with(&|k| std::env::var(k).ok(), cancel)
}

fn capture_with(get: &dyn Fn(&str) -> Option<String>, cancel: &AtomicBool) -> Result<Shot, ShotError> {
    let mut tried = Vec::new();
    for method in methods(get) {
        match method {
            Method::Compositor => match wayland::capture(cancel, COMPOSITOR_WAIT) {
                Ok(c) => return Ok(Shot { img: c.img, monitors: c.monitors, missed: c.missed, method: format!("the compositor's screen copy ({})", c.protocol) }),
                Err(wayland::Error::Stopped) => return Err(ShotError::Stopped),
                Err(wayland::Error::Missing(why)) => tried.push(format!("The compositor offers no screen copy ({why}).")),
                Err(wayland::Error::Failed(why)) => tried.push(format!("The compositor's screen copy failed ({why}).")),
            },
            Method::X11 => match x11::capture() {
                Ok(c) => return Ok(Shot { img: c.img, monitors: c.monitors, missed: 0, method: "the X server's root window".into() }),
                Err(why) => tried.push(format!("Reading the X screen failed ({why}).")),
            },
            Method::Portal => match from_portal(get, cancel) {
                Ok(img) => return Ok(Shot { img, monitors: 0, missed: 0, method: "the desktop portal".into() }),
                Err(portal::Error::Refused { undo }) => return Err(ShotError::Refused { undo }),
                Err(portal::Error::Unasked) => return Err(ShotError::Unasked),
                Err(portal::Error::Cancelled) => return Err(ShotError::Cancelled),
                Err(portal::Error::Stopped) => return Err(ShotError::Stopped),
                Err(portal::Error::TimedOut) => tried.push(format!("The desktop's screenshot question went unanswered for {} minutes.", PORTAL_WAIT.as_secs() / 60)),
                Err(portal::Error::Missing(why)) => tried.push(format!("No desktop portal takes screenshots here ({why}).")),
                Err(portal::Error::Failed(why)) => tried.push(format!("The desktop portal failed ({why}).")),
            },
        }
    }
    Err(ShotError::Failed(tried.join(" ")))
}

/// A screenshot now would have the desktop ask the user first: the portal is the only way here,
/// and it keeps no "yes" for LLM Panel. (A screenshot with a delay then takes a first one at once,
/// while the user is still in LLM Panel: GNOME asks only while LLM Panel's window is in front.)
pub fn would_ask() -> bool {
    let get = |k: &str| std::env::var(k).ok();
    for m in methods(&get) {
        match m {
            Method::Compositor if wayland::offered(Duration::from_secs(2)) => return false,
            Method::X11 if x11::reachable() => return false,
            Method::Portal => return !portal::allowed(&get),
            _ => {}
        }
    }
    false
}

/// The portal's picture, read and then removed.
fn from_portal(get: &dyn Fn(&str) -> Option<String>, cancel: &AtomicBool) -> Result<image::RgbaImage, portal::Error> {
    let asked = SystemTime::now();
    let path = portal::screenshot(get, cancel, PORTAL_WAIT)?;
    let bytes = match std::fs::metadata(&path) {
        Ok(m) if m.len() > 512 << 20 => Err(std::io::Error::other("it's over 512 MiB")),
        _ => std::fs::read(&path),
    };
    remove_if_new(&path, asked);
    let bytes = bytes.map_err(|e| portal::Error::Failed(format!("couldn't read its picture {}: {e}", path.display())))?;
    let img = image::load_from_memory(&bytes).map_err(|e| portal::Error::Failed(format!("its picture didn't decode: {e}")))?;
    Ok(img.to_rgba8())
}

/// Removes the portal's file: a plain file made since `since`, never a link or an older file.
fn remove_if_new(path: &Path, since: SystemTime) {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return };
    let new = meta.modified().is_ok_and(|t| t + Duration::from_secs(10) >= since);
    if meta.file_type().is_file() && new {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let pairs: Vec<(String, String)> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())
    }

    #[test]
    fn each_session_gets_its_own_ways() {
        use Method::*;
        // GNOME, KDE, Sway, Hyprland… on Wayland (Xwayland's DISPLAY too): never X11
        let wayland = env(&[("XDG_SESSION_TYPE", "wayland"), ("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")]);
        assert_eq!(methods(&wayland), [Compositor, Portal]);
        let no_socket = env(&[("XDG_SESSION_TYPE", "wayland"), ("DISPLAY", ":0")]);
        assert_eq!(methods(&no_socket), [Portal]);
        // X11 desktops, also with a stale WAYLAND_DISPLAY; startx from a console
        assert_eq!(methods(&env(&[("XDG_SESSION_TYPE", "x11"), ("DISPLAY", ":0")])), [X11, Portal]);
        assert_eq!(methods(&env(&[("XDG_SESSION_TYPE", "x11"), ("DISPLAY", ":1"), ("WAYLAND_DISPLAY", "wayland-0")])), [X11, Portal]);
        assert_eq!(methods(&env(&[("XDG_SESSION_TYPE", "tty"), ("DISPLAY", ":0")])), [X11, Portal]);
        // no session type at all
        assert_eq!(methods(&env(&[("WAYLAND_DISPLAY", "wayland-1")])), [Compositor, Portal]);
        assert_eq!(methods(&env(&[("DISPLAY", ":0")])), [X11, Portal]);
        assert_eq!(methods(&env(&[])), [Portal]);
        // empty values count as unset
        assert_eq!(methods(&env(&[("WAYLAND_DISPLAY", " "), ("DISPLAY", "")])), [Portal]);
    }

    #[test]
    fn with_nothing_to_ask_it_says_so() {
        let dir = std::env::temp_dir().join(format!("llm-panel-shot-{}", std::process::id()));
        let none = dir.join("none");
        let get = env(&[("DBUS_SESSION_BUS_ADDRESS", &format!("unix:path={}", none.display())), ("XDG_RUNTIME_DIR", &none.display().to_string())]);
        let Err(ShotError::Failed(why)) = capture_with(&get, &AtomicBool::new(false)) else { panic!("a screenshot from nowhere") };
        assert!(why.starts_with("No desktop portal takes screenshots here (no session bus"), "{why}");
    }

    #[test]
    fn only_the_portals_new_file_is_removed() {
        let dir = std::env::temp_dir().join(format!("llm-panel-shot-rm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let since = SystemTime::now();
        let new = dir.join("Screenshot.png");
        std::fs::write(&new, b"png").unwrap();
        remove_if_new(&new, since);
        assert!(!new.exists());
        // an older file of the same name, a link to a new one, a folder: all stay
        let old = dir.join("Screenshot-1.png");
        std::fs::write(&old, b"png").unwrap();
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(since - Duration::from_secs(3600)).unwrap();
        remove_if_new(&old, since);
        assert!(old.exists());
        let target = dir.join("kept.png");
        std::fs::write(&target, b"png").unwrap();
        let link = dir.join("link.png");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        remove_if_new(&link, since);
        assert!(link.symlink_metadata().is_ok() && target.exists());
        remove_if_new(&dir, since);
        assert!(dir.is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
