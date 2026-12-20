//! The XDG Desktop Portal's Screenshot, non-interactive. GNOME, KDE, wlroots desktops (through
//! xdg-desktop-portal-wlr), Hyprland, COSMIC and the xapp desktops (Cinnamon, MATE, Xfce) answer it.
//!
//! The portal asks the user the first time ("Allow LLM Panel to Take Screenshots?" on GNOME 51,
//! the same question in KDE's own dialog) and keeps the answer in its permission store, table
//! `screenshot`, under the app id it gives LLM Panel: `llm-panel` when LLM Panel runs in the
//! systemd scope its launcher gives it (`app-gnome-llm\x2dpanel-….scope`) and its desktop file is
//! installed, else the empty id that every app the portal can't name shares. Refused, the portal
//! answers 2 at once from then on. GNOME 51 shows the question only while the asking app is the
//! focused one: asked from behind another window, it answers 2 without asking or storing anything.
//! GNOME puts each picture in the user's Pictures folder (`Screenshot.png`, `Screenshot-1.png`…):
//! the caller reads it and removes it.
//!
//! Stopped while the question is up, GNOME's question stays up (xdg-desktop-portal 1.22 doesn't
//! close it, even on `Request.Close`), and a "yes" to it later still leaves a picture: the request
//! is left open and its answer awaited in the background, to remove that picture.

use super::dbus::{Bus, CallError, SIGNAL, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.Screenshot";
const REQUEST: &str = "org.freedesktop.portal.Request";
const STORE: &str = "org.freedesktop.impl.portal.PermissionStore";
const STORE_PATH: &str = "/org/freedesktop/impl/portal/PermissionStore";
/// How long a late answer is awaited after a stop or a timeout, to remove the picture it brings.
const LEFTOVER_WAIT: Duration = Duration::from_secs(3600);

/// Why the portal gave no picture.
#[derive(Debug, PartialEq)]
pub enum Error {
    /// No session bus, no portal, or no portal that takes screenshots here.
    Missing(String),
    /// The desktop said no. `undo`: it said no without asking, from a "no" it keeps, and this
    /// command makes it ask again; `None`: the user said no just now.
    Refused { undo: Option<String> },
    /// The desktop said no without asking and keeps no "no": it would ask, but couldn't (GNOME
    /// asks only while LLM Panel's window is in front).
    Unasked,
    /// The user closed the desktop's dialog.
    Cancelled,
    /// No answer in time (a dialog nobody answered).
    TimedOut,
    /// The caller stopped it.
    Stopped,
    Failed(String),
}

/// Asks the portal for a screenshot of the whole screen and waits for the file's path, at most
/// `wait` (a first-time question to the user counts in it). `cancel` stops the wait; a picture
/// the portal gives later is removed.
pub fn screenshot(get: &dyn Fn(&str) -> Option<String>, cancel: &AtomicBool, wait: Duration) -> Result<PathBuf, Error> {
    request(get, &own_app_id(get), cancel, wait)
}

/// [`screenshot`] for a process the portal knows as `own` (its app id, or empty).
fn request(get: &dyn Fn(&str) -> Option<String>, own: &str, cancel: &AtomicBool, wait: Duration) -> Result<PathBuf, Error> {
    let asked = SystemTime::now();
    let mut bus = Bus::session(get).map_err(|e| Error::Missing(format!("no session bus: {e}")))?;
    // LLM Panel's own id first; the shared empty id too, as an older portal names no host app
    let ids: Vec<&str> = if own.is_empty() { vec![""] } else { vec![own, ""] };
    // read before asking: a "Deny" the user gives now is kept at once too
    let before = answers(&mut bus, &ids);
    let token = format!("llm_panel_{:08x}", fastrand::u32(..));
    let sender = bus.name.trim_start_matches(':').replace('.', "_");
    let expected = format!("{PATH}/request/{sender}/{token}");
    let rule = |p: &str| format!("type='signal',interface='{REQUEST}',member='Response',path='{p}'");
    let short = Duration::from_secs(5);
    bus.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "AddMatch", &[Value::Str(rule(&expected))], short)
        .map_err(|e| Error::Failed(format!("AddMatch: {e}")))?;
    let options = Value::dict(vec![("handle_token", Value::Str(token)), ("interactive", Value::Bool(false))]);
    // (the portal may be started for this call: give it time)
    let reply = match bus.call_msg(DEST, PATH, IFACE, "Screenshot", &[Value::Str(String::new()), options], Duration::from_secs(25)) {
        Ok(m) => m,
        Err(CallError::Error { name, message }) if is_missing(&name) => return Err(Error::Missing(format!("{name}: {message}"))),
        Err(e) => return Err(Error::Failed(format!("Screenshot: {e}"))),
    };
    let portal = reply.sender.clone().unwrap_or_default();
    let handle = reply.body.first().and_then(Value::str).unwrap_or(&expected).to_string();
    if handle != expected {
        // portals before 0.9 pick the path themselves
        let _ = bus.call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "AddMatch", &[Value::Str(rule(&handle))], short);
    }
    let (code, results) = match response(&mut bus, &portal, &handle, Instant::now() + wait, Some(cancel)) {
        Ok(Some(r)) => r,
        Ok(None) => {
            let why = if cancel.load(Ordering::Relaxed) { Error::Stopped } else { Error::TimedOut };
            // The desktop's question may still be up: GNOME's stays open (the portal doesn't pass
            // Close on to it, so the request isn't closed either), and a "yes" to it later leaves
            // a picture in the user's Pictures folder. Wait for that answer and remove the picture.
            let _ = std::thread::Builder::new().name("screenshot-leftover".into()).spawn(move || {
                if let Ok(Some((0, results))) = response(&mut bus, &portal, &handle, Instant::now() + LEFTOVER_WAIT, None) {
                    if let Some(path) = results.get("uri").and_then(Value::str).and_then(file_of) {
                        super::remove_if_new(&path, asked);
                    }
                }
            });
            return Err(why);
        }
        Err(e) => return Err(Error::Failed(format!("the portal's answer didn't come: {e}"))),
    };
    match code {
        0 => match results.get("uri").and_then(Value::str) {
            Some(uri) => file_of(uri).ok_or_else(|| Error::Failed(format!("the portal gave a picture at {uri}, which isn't a local file"))),
            None => Err(Error::Failed("the portal's answer has no picture".into())),
        },
        1 => Err(Error::Cancelled),
        _ => {
            let after = answers(&mut bus, &ids);
            let now = before.iter().zip(&after).any(|(b, a)| *b != Some(false) && *a == Some(false));
            Err(match (before[0], before.get(1).copied().flatten()) {
                _ if now => Error::Refused { undo: None },
                (Some(false), _) => Error::Refused { undo: Some(reset_command(ids[0])) },
                (Some(true), _) => Error::Failed("the portal said no without asking, though it keeps a yes for LLM Panel".into()),
                (None, Some(false)) => Error::Refused { undo: Some(reset_command("")) },
                (None, _) => Error::Unasked,
            })
        }
    }
}

/// The portal's answer to the request at `handle` (its code and results), waiting until `until`
/// at most; `None` when the time is up first, or `cancel` is set.
fn response(bus: &mut Bus, portal: &str, handle: &str, until: Instant, cancel: Option<&AtomicBool>) -> Result<Option<(u32, Value)>, String> {
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) || Instant::now() >= until {
            return Ok(None);
        }
        let Some(m) = bus.next((Instant::now() + Duration::from_millis(250)).min(until))? else { continue };
        // only the portal's own answer counts (any program on the bus could send a signal)
        let from_portal = portal.is_empty() || m.sender.as_deref() == Some(portal);
        if m.kind != SIGNAL || m.member.as_deref() != Some("Response") || m.path.as_deref() != Some(handle) || !from_portal {
            continue;
        }
        let code = m.body.first().and_then(Value::u32).unwrap_or(2);
        return Ok(Some((code, m.body.get(1).cloned().unwrap_or(Value::Array("{sv}".into(), vec![])))));
    }
}

/// D-Bus errors that mean there's no portal, or none that takes screenshots.
fn is_missing(name: &str) -> bool {
    matches!(
        name,
        "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.UnknownMethod"
            | "org.freedesktop.DBus.Error.UnknownInterface"
            | "org.freedesktop.DBus.Error.UnknownObject"
            | "org.freedesktop.DBus.Error.NameHasNoOwner"
            | "org.freedesktop.DBus.Error.Spawn.ChildExited"
            | "org.freedesktop.DBus.Error.Spawn.ExecFailed"
    )
}

/// The answers the portal's permission store keeps for these app ids taking screenshots: yes,
/// no, or none (never asked, or no store).
fn answers(bus: &mut Bus, ids: &[&str]) -> Vec<Option<bool>> {
    let table = bus.call(STORE, STORE_PATH, STORE, "Lookup", &[Value::Str("screenshot".into()), Value::Str("screenshot".into())], Duration::from_secs(3)).ok();
    let apps = match table.as_ref().and_then(|b| b.first()) {
        Some(Value::Array(_, apps)) => apps.as_slice(),
        _ => &[],
    };
    let answer = |v: &Value| match v {
        Value::Array(_, vs) if vs.iter().any(|x| x.str() == Some("no")) => Some(false),
        Value::Array(_, vs) if vs.iter().any(|x| x.str() == Some("yes")) => Some(true),
        _ => None,
    };
    ids.iter().map(|id| apps.iter().find_map(|e| match e {
        Value::Entry(a, v) if a.str() == Some(id) => answer(v),
        _ => None,
    })).collect()
}

/// The portal keeps a "yes" for LLM Panel taking screenshots (so it won't ask).
pub fn allowed(get: &dyn Fn(&str) -> Option<String>) -> bool {
    Bus::session(get).is_ok_and(|mut bus| answers(&mut bus, &[own_app_id(get).as_str()]) == [Some(true)])
}

/// The command that makes the portal forget its answer for the app id, so it asks again.
fn reset_command(app: &str) -> String {
    let app = format!("'{}'", app.replace('\'', r"'\''"));
    format!("busctl --user call {STORE} {STORE_PATH} {STORE} DeletePermission sss screenshot screenshot {app}")
}

/// The app id the portal gives this process, worked out as xdg-desktop-portal does for an app
/// that isn't sandboxed: from the systemd unit it runs in, if a desktop file of that name is
/// installed; else the empty id.
pub fn own_app_id(get: &dyn Fn(&str) -> Option<String>) -> String {
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let unit = cgroup.lines().find_map(|l| l.strip_prefix("0::")).and_then(|p| p.rsplit('/').next()).unwrap_or_default();
    match app_id_of_unit(unit) {
        Some(id) if has_desktop_file(get, &id) => id,
        _ => String::new(),
    }
}

/// The application id in a unit name: `app[-<launcher>]-<id>-<random>.scope` or
/// `app[-<launcher>]-<id>[@<random>].service` (systemd.io/DESKTOP_ENVIRONMENTS), unescaped.
fn app_id_of_unit(unit: &str) -> Option<String> {
    let rest = unit.strip_prefix("app-")?;
    let body = match rest.strip_suffix(".scope") {
        Some(b) => b.rsplit_once('-')?.0,
        None => {
            let b = rest.strip_suffix(".service")?;
            b.split_once('@').map_or(b, |(b, _)| b)
        }
    };
    // a launcher's name is letters and digits; the id's own dashes are escaped (\x2d)
    let id = match body.split_once('-') {
        Some((launcher, id)) if !launcher.is_empty() && launcher.bytes().all(|c| c.is_ascii_alphanumeric()) && !id.is_empty() => id,
        _ => body,
    };
    let mut out = Vec::with_capacity(id.len());
    let b = id.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && b.get(i + 1) == Some(&b'x') {
            if let Some(x) = id.get(i + 2..i + 4).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(x);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).ok().filter(|s| !s.is_empty())
}

/// A desktop file `<id>.desktop` is installed (in `$XDG_DATA_HOME` or `$XDG_DATA_DIRS`).
fn has_desktop_file(get: &dyn Fn(&str) -> Option<String>, id: &str) -> bool {
    let set = |k: &str| get(k).filter(|v| !v.is_empty());
    let home = set("XDG_DATA_HOME").or_else(|| set("HOME").map(|h| format!("{h}/.local/share")));
    let dirs = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter().chain(dirs.split(':').map(String::from)).filter(|d| !d.is_empty()).any(|d| std::path::Path::new(&d).join("applications").join(format!("{id}.desktop")).is_file())
}

/// The local path of a `file://` URI.
fn file_of(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let rest = uri.strip_prefix("file://")?;
    let path = if rest.starts_with('/') { rest } else { rest.strip_prefix("localhost")? };
    if !path.starts_with('/') {
        return None;
    }
    let b = path.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(x) = path.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

#[cfg(test)]
mod tests {
    use super::super::dbus::{self, METHOD_CALL, Msg};
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::{Arc, Mutex};

    /// What the stand-in portal does with the Screenshot call: the response code and results,
    /// after how long; `None` never answers.
    type Answer = Option<(u32, Vec<(&'static str, Value)>, Duration)>;

    /// The answers (app id, answer) the stand-in's permission store keeps before the Screenshot
    /// call and after it.
    type Kept = (&'static [(&'static str, &'static str)], &'static [(&'static str, &'static str)]);

    /// A stand-in session bus with a portal on it. Returns the bus address and the members the
    /// portal was called with.
    fn stand_in(dir: &std::path::Path, answer: Answer, kept: Kept, missing: bool) -> (String, Arc<Mutex<Vec<String>>>) {
        let sock = dir.join("bus");
        let _ = std::fs::remove_file(&sock);
        let l = UnixListener::bind(&sock).unwrap();
        let calls = Arc::new(Mutex::new(vec![]));
        let seen = calls.clone();
        std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            // EXTERNAL auth: a NUL, a line, then BEGIN
            let mut line = vec![];
            let mut b = [0u8; 1];
            while !line.ends_with(b"\r\n") {
                c.read_exact(&mut b).unwrap();
                line.push(b[0]);
            }
            assert!(line.starts_with(b"\0AUTH EXTERNAL "), "{line:?}");
            c.write_all(b"OK 0123456789abcdef0123456789abcdef\r\n").unwrap();
            let mut begin = [0u8; 7];
            c.read_exact(&mut begin).unwrap();
            assert_eq!(&begin, b"BEGIN\r\n");
            let mut serial = 100;
            let mut asked = false;
            let send = |c: &mut UnixStream, msg: Vec<u8>| c.write_all(&msg).unwrap();
            loop {
                let Some(m) = read(&mut c) else { return };
                assert_eq!(m.kind, METHOD_CALL);
                let member = m.member.clone().unwrap_or_default();
                seen.lock().unwrap().push(member.clone());
                serial += 1;
                match member.as_str() {
                    "Hello" => send(&mut c, dbus::reply(serial, m.serial, None, &[Value::Str(":1.7".into())])),
                    "AddMatch" => send(&mut c, dbus::reply(serial, m.serial, None, &[])),
                    "Screenshot" if missing => send(&mut c, dbus::reply(serial, m.serial, Some("org.freedesktop.DBus.Error.ServiceUnknown"), &[Value::Str("The name is not activatable".into())])),
                    "Screenshot" => {
                        asked = true;
                        let token = m.body[1].get("handle_token").and_then(Value::str).unwrap().to_string();
                        assert_eq!(m.body[1].get("interactive"), Some(&Value::Bool(false)));
                        let handle = format!("{PATH}/request/1_7/{token}");
                        send(&mut c, dbus::reply_from(serial, m.serial, None, ":1.2", &[Value::Path(handle.clone())]));
                        // a program that isn't the portal answers first, with another file
                        serial += 1;
                        let fake = Value::dict(vec![("uri", Value::Str("file:///etc/passwd".into()))]);
                        send(&mut c, dbus::signal(serial, ":1.66", &handle, REQUEST, "Response", &[Value::U32(0), fake]));
                        if let Some((code, results, after)) = &answer {
                            std::thread::sleep(*after);
                            serial += 1;
                            let results = Value::dict(results.clone());
                            send(&mut c, dbus::signal(serial, ":1.2", &handle, REQUEST, "Response", &[Value::U32(*code), results]));
                        }
                    }
                    "Lookup" => {
                        let entry = |(app, a): &(&str, &str)| Value::Entry(Box::new(Value::Str(app.to_string())), Box::new(Value::Array("s".into(), vec![Value::Str(a.to_string())])));
                        let apps = if asked { kept.1 } else { kept.0 }.iter().map(entry).collect();
                        let body = [Value::Array("{sas}".into(), apps), Value::Variant(Box::new(Value::Byte(0)))];
                        send(&mut c, dbus::reply_from(serial, m.serial, None, ":1.3", &body));
                    }
                    _ => {}
                }
            }
        });
        (format!("unix:path={}", sock.display()), calls)
    }

    fn read(c: &mut UnixStream) -> Option<Msg> {
        let mut head = [0u8; 16];
        c.read_exact(&mut head).ok()?;
        let n = dbus::message_len(&head)?;
        let mut rest = vec![0u8; n - 16];
        c.read_exact(&mut rest).ok()?;
        let mut all = head.to_vec();
        all.extend(rest);
        dbus::parse(&all).ok()
    }

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lp-portal-{tag}-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn run(d: &std::path::Path, answer: Answer, kept: Kept, missing: bool, wait: Duration, cancel: &AtomicBool) -> (Result<PathBuf, Error>, Vec<String>) {
        let (addr, calls) = stand_in(d, answer, kept, missing);
        let get = move |k: &str| (k == "DBUS_SESSION_BUS_ADDRESS").then(|| addr.clone());
        let got = request(&get, "llm-panel", cancel, wait);
        // (the stand-in may record a last call after the call returns)
        std::thread::sleep(Duration::from_millis(50));
        let calls = calls.lock().unwrap().clone();
        (got, calls)
    }

    #[test]
    fn the_portal_gives_a_file() {
        let d = dir("ok");
        let uri = Value::Str("file:///home/u/Pictures/Screenshot%20from%20today.png".into());
        let (got, calls) = run(&d, Some((0, vec![("uri", uri)], Duration::ZERO)), (&[], &[]), false, Duration::from_secs(5), &AtomicBool::new(false));
        assert_eq!(got, Ok(PathBuf::from("/home/u/Pictures/Screenshot from today.png")));
        assert_eq!(calls, ["Hello", "Lookup", "AddMatch", "Screenshot"]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_refusal_says_whether_it_was_remembered_or_not_asked() {
        let d = dir("no");
        let no = |kept: Kept| run(&d, Some((2, vec![], Duration::ZERO)), kept, false, Duration::from_secs(5), &AtomicBool::new(false));
        let undo = |app: &str| format!("busctl --user call org.freedesktop.impl.portal.PermissionStore /org/freedesktop/impl/portal/PermissionStore org.freedesktop.impl.portal.PermissionStore DeletePermission sss screenshot screenshot '{app}'");
        // an earlier "Deny", kept: said no without asking, and the command that makes it ask again
        let (got, calls) = no((&[("llm-panel", "no")], &[("llm-panel", "no")]));
        assert_eq!(got, Err(Error::Refused { undo: Some(undo("llm-panel")) }));
        assert_eq!(calls, ["Hello", "Lookup", "AddMatch", "Screenshot", "Lookup"]);
        // kept under the shared empty id (an older portal names no host app)
        assert_eq!(no((&[("", "no")], &[("", "no")])).0, Err(Error::Refused { undo: Some(undo("")) }));
        // "Deny" just now, under either id
        assert_eq!(no((&[], &[("llm-panel", "no")])).0, Err(Error::Refused { undo: None }));
        assert_eq!(no((&[("", "yes")], &[("", "no")])).0, Err(Error::Refused { undo: None }));
        // nothing kept for LLM Panel before or after: it couldn't ask (GNOME, LLM Panel's window
        // not in front), whatever is kept for apps it can't name
        assert_eq!(no((&[], &[])).0, Err(Error::Unasked));
        assert_eq!(no((&[("", "yes")], &[("", "yes")])).0, Err(Error::Unasked));
        // a "yes" kept, and still no picture
        assert!(matches!(no((&[("llm-panel", "yes")], &[("llm-panel", "yes")])).0, Err(Error::Failed(_))));
        let (got, _) = run(&d, Some((1, vec![], Duration::ZERO)), (&[], &[]), false, Duration::from_secs(5), &AtomicBool::new(false));
        assert_eq!(got, Err(Error::Cancelled));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn no_portal_no_answer_and_stop() {
        let d = dir("none");
        let (got, _) = run(&d, None, (&[], &[]), true, Duration::from_secs(5), &AtomicBool::new(false));
        assert!(matches!(got, Err(Error::Missing(ref m)) if m.contains("ServiceUnknown")), "{got:?}");
        // a dialog nobody answers in time; when the user allows it later, the picture is removed
        let late = d.join("Screenshot.png");
        std::fs::write(&late, b"the user's screen").unwrap();
        let uri = Value::Str(format!("file://{}", late.display()));
        let t0 = Instant::now();
        let (got, calls) = run(&d, Some((0, vec![("uri", uri)], Duration::from_millis(1200))), (&[], &[]), false, Duration::from_millis(600), &AtomicBool::new(false));
        assert_eq!(got, Err(Error::TimedOut));
        assert!(t0.elapsed() < Duration::from_secs(1));
        assert!(!calls.contains(&"Close".to_string()), "{calls:?}");
        assert!(late.exists());
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!late.exists(), "the late picture is left behind");
        // Stop while it waits
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            s2.store(true, Ordering::Relaxed);
        });
        let (got, calls) = run(&d, None, (&[], &[]), false, Duration::from_secs(20), &stop);
        assert_eq!(got, Err(Error::Stopped));
        assert_eq!(calls.last().map(String::as_str), Some("Screenshot"));
        // no bus at all
        let none = |_: &str| None;
        assert!(matches!(screenshot(&none, &AtomicBool::new(false), Duration::from_secs(1)), Err(Error::Missing(_))));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_app_id_comes_from_the_launchers_scope() {
        assert_eq!(app_id_of_unit(r"app-gnome-llm\x2dpanel-1269769.scope").as_deref(), Some("llm-panel"));
        assert_eq!(app_id_of_unit(r"app-llm\x2dpanel-55.scope").as_deref(), Some("llm-panel"));
        assert_eq!(app_id_of_unit("app-gnome-org.gnome.Ptyxis-1234.scope").as_deref(), Some("org.gnome.Ptyxis"));
        assert_eq!(app_id_of_unit("app-org.kde.konsole@a1b2.service").as_deref(), Some("org.kde.konsole"));
        assert_eq!(app_id_of_unit("app-flatpak-org.foo.Bar-99.scope").as_deref(), Some("org.foo.Bar"));
        for not in ["session-2.scope", "vte-spawn-1f.scope", "app.slice", "app-.scope", "user@1000.service"] {
            assert_eq!(app_id_of_unit(not), None, "{not}");
        }
        // only an app with a desktop file is named; else it's the empty id
        let d = dir("apps");
        std::fs::create_dir_all(d.join("share/applications")).unwrap();
        std::fs::write(d.join("share/applications/llm-panel.desktop"), "[Desktop Entry]\n").unwrap();
        let data = d.join("share").display().to_string();
        let get = |k: &str| (k == "XDG_DATA_DIRS").then(|| data.clone());
        assert!(has_desktop_file(&get, "llm-panel"));
        assert!(!has_desktop_file(&get, "org.gnome.Ptyxis"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn file_uris_become_paths() {
        assert_eq!(file_of("file:///tmp/out.png"), Some(PathBuf::from("/tmp/out.png")));
        assert_eq!(file_of("file://localhost/a%2Fb%20c.png"), Some(PathBuf::from("/a/b c.png")));
        assert_eq!(file_of("file://otherhost/x.png"), None);
        assert_eq!(file_of("https://example.com/x.png"), None);
    }
}
