//! Setup's third part: the Code screen's agent, DeepSeek Harness (dsh), into `~/local-llm/dsh`.
//!
//! - **The version** LocalLM is made for ([`VERSION`]), with every package it needs at the version and
//!   checksum of our lock file (`dsh/package-lock.json`): `npm ci` takes these or stops.
//! - **No install scripts run.** Four of its packages have one; on Linux they'd build or mark what
//!   already lies ready in the packages (compared on 2026-12-23: the same files with and without).
//! - **It appears whole or not at all**: made in [`STAGE`], tried, then renamed into place. What npm has
//!   fetched stays there when it's stopped, so the next try carries on.
//! - A `dsh` folder that's there is never changed, whoever made it and whatever version it holds.
//! - It needs Node.js ([`node`]), which only the user can install on Linux; setup says how. On Windows
//!   setup gets one for LocalLM alone ([`OWN_NODE`]) where there's none that will do: nodejs.org's zip,
//!   held to its checksum, unpacked to `~/local-llm/node`. No administrator, nothing on the `PATH`.
use super::{glimmer, run_lines, tail};
use crate::platform;
use crate::store::root;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;

pub const PACKAGE: &str = "@deepseek-ai/dsh";
pub const VERSION: &str = "0.3.0-rc.2";
pub const NODE_URL: &str = "https://nodejs.org/en/download";
/// What dsh's own package asks for ("^24.22.3 || >=26.13.1").
pub const NODE_WANTED: &str = "24.22.3 or a later 24, or 26.13.1 or newer";
/// What it takes on the disk, with what's downloaded, and once it's there.
pub const ROOM: u64 = 1_100_000_000;
pub const SIZE: u64 = 860_000_000;
/// Where it's put together, beside its place.
const STAGE: &str = ".dsh-setup";

/// The Node.js setup gets on Windows, and its zip's SHA-256 (`SHASUMS256.txt` beside it).
pub const OWN_NODE: &str = "26.15.0";
const OWN_NODE_SHA: &str = "879421a4c4fc4c77a55c8e12ac1e1dadb3c4d4a52292d89d86a853468ba97f53";

/// Where it comes from.
#[derive(Clone, Debug)]
pub struct Source {
    /// Windows' Node.js: the zip's address and SHA-256.
    pub node: (String, String),
    /// Another registry than the user's npm uses (the tests').
    pub registry: Option<String>,
    pub package: String,
    pub lock: String,
}

impl Source {
    pub fn real() -> Source {
        let node = (format!("https://nodejs.org/dist/v{OWN_NODE}/node-v{OWN_NODE}-win-x64.zip"), OWN_NODE_SHA.into());
        Source { node, registry: None, package: include_str!("dsh/package.json").into(), lock: include_str!("dsh/package-lock.json").into() }
    }
}

pub fn folder() -> PathBuf {
    root().join("dsh")
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Its version, "" when it doesn't say.
    Installed(String),
    Absent,
    /// The folder holds something else, or a part of it.
    Foreign,
}

pub fn state(dir: &Path) -> State {
    if crate::dsh::program_in(dir).is_file() {
        let own = std::fs::read_to_string(dir.join("node_modules").join(PACKAGE).join("package.json")).unwrap_or_default();
        let v: Value = serde_json::from_str(&own).unwrap_or_default();
        return State::Installed(v["version"].as_str().unwrap_or_default().into());
    }
    match std::fs::read_dir(dir).map(|mut d| d.next().is_some()) {
        Ok(true) => State::Foreign,
        Ok(false) => State::Absent,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && dir.symlink_metadata().is_err() => State::Absent,
        Err(_) => State::Foreign,
    }
}

pub const FOREIGN: &str = "~/local-llm/dsh isn't empty and holds no working DeepSeek Harness. Setup didn't make it, so it changes nothing there. Move that folder away, then look again.";

/// The Node.js here, as far as dsh is concerned.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Ok(String),
    /// Too old for dsh, or between the versions it takes.
    Old(String),
    /// Node.js would do, but its npm isn't here.
    NoNpm(String),
    Missing,
}

pub fn node() -> Node {
    let bin = if platform::WINDOWS { node_for(std::env::var_os("PATH").as_deref()) } else { platform::sys::which("node") };
    let Some(bin) = bin else { return Node::Missing };
    match node_version(&bin) {
        None => Node::Missing,
        Some(v) if !fits(&v) => Node::Old(v),
        Some(v) if npm_of(&bin).is_none() => Node::NoNpm(v),
        Some(v) => Node::Ok(v),
    }
}

/// The folder of the Node.js setup got on Windows.
pub fn own_node_dir() -> PathBuf {
    root().join("node")
}

/// The Node.js dsh runs on, on Windows: the first on `path` that will do, else setup's own, else
/// the first there is.
pub fn node_for(path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let all: Vec<PathBuf> = path.into_iter().flat_map(std::env::split_paths).chain([own_node_dir()]).map(|d| d.join("node.exe")).filter(|p| p.is_file()).collect();
    all.iter().find(|b| node_version(b).is_some_and(|v| fits(&v))).or(all.first()).cloned()
}

/// What runs npm with this Node.js. (On Windows npm's own script: `npm.cmd` would take arguments
/// through cmd.exe, and find whichever `node` comes first.)
fn npm_of(node: &Path) -> Option<std::process::Command> {
    if !platform::WINDOWS {
        return platform::sys::which("npm").map(|_| platform::command("npm"));
    }
    let script = ["node_modules", "npm", "bin", "npm-cli.js"].iter().fold(node.parent()?.to_path_buf(), |d, p| d.join(p));
    script.is_file().then(|| {
        let mut c = platform::command(node);
        c.arg(script);
        c
    })
}

/// Gets [`OWN_NODE`] into `~/local-llm/node`.
fn get_node(src: &Source, stage: &Path, cancel: &AtomicBool, at: &dyn Fn(f64, String), log: &dyn Fn(String)) -> Result<(), String> {
    at(0.0, format!("Getting Node.js {OWN_NODE}…"));
    log(format!("Getting Node.js {OWN_NODE}: {}", src.node.0));
    let (zip, out) = (stage.join("node.zip"), stage.join("node"));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).map_err(|e| format!("Couldn't make {}: {e}", out.display()))?;
    super::curl_to(&src.node.0, &zip, "Downloading Node.js", cancel)?;
    super::verify_sha256(&zip, &src.node.1, "Node.js")?;
    super::run_cmd(platform::command(super::system32("tar.exe")).arg("-xf").arg(&zip).arg("-C").arg(&out).arg("--strip-components=1"), "Unpacking Node.js", cancel, || {})?;
    let _ = std::fs::remove_file(&zip);
    match node_version(&out.join("node.exe")) {
        Some(v) if fits(&v) => {}
        _ => return Err("Node.js was downloaded but doesn't start here.".into()),
    }
    // (setup's own folder: what's there is an older one of its, or a broken one)
    let to = own_node_dir();
    if to.symlink_metadata().is_ok() {
        std::fs::remove_dir_all(&to).map_err(|e| format!("Couldn't replace {}: {e}", to.display()))?;
    }
    put(&out, &to).map_err(|e| format!("Couldn't put Node.js in place: {e}"))
}

/// Renames a folder into its place. On Windows a virus scanner still reading in a new one stops that
/// for a moment: it's tried for 15 s.
fn put(from: &Path, to: &Path) -> std::io::Result<()> {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        match std::fs::rename(from, to) {
            Err(e) if platform::WINDOWS && e.kind() == std::io::ErrorKind::PermissionDenied && std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(250)),
            r => return r,
        }
    }
}

fn node_version(bin: &Path) -> Option<String> {
    let out = platform::command(bin).arg("--version").stdin(Stdio::null()).output().ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().trim_start_matches('v').to_string();
    v.starts_with(|c: char| c.is_ascii_digit()).then_some(v)
}

fn fits(v: &str) -> bool {
    // (a version before a release, such as 26.13.1-rc.1, isn't one of these)
    let mut n = v.split('.').map(|p| p.parse::<u32>());
    match (n.next(), n.next(), n.next()) {
        (Some(Ok(a)), Some(Ok(b)), Some(Ok(c))) => (a == 24 && (b, c) >= (22, 3)) || (a, b, c) >= (26, 13, 1),
        _ => false,
    }
}

impl Node {
    /// It can run dsh (npm is only for the install).
    pub fn runs(&self) -> bool {
        matches!(self, Node::Ok(_) | Node::NoNpm(_))
    }

    pub fn need(&self, distro: &str) -> glimmer::Need {
        let ok = matches!(self, Node::Ok(_));
        if platform::WINDOWS && !ok {
            return glimmer::Need { key: "node", name: "Node.js", state: "later", detail: "Setup gets it, for LocalLM only.".into(), fix: String::new(), link: "" };
        }
        let detail = match self {
            Node::Ok(v) => v.clone(),
            Node::Old(v) => format!("Version {v} is too old. Needed: {NODE_WANTED}."),
            Node::NoNpm(v) => format!("Version {v} is here, but its npm is missing."),
            Node::Missing => format!("Missing. Needed: {NODE_WANTED}."),
        };
        let mut fix = if ok { String::new() } else { glimmer::command(distro, &["node"]) };
        if matches!(self, Node::Old(_)) {
            fix = whole_update(&fix);
        }
        let link = if !ok && fix.is_empty() { NODE_URL } else { "" };
        glimmer::Need { key: "node", name: "Node.js", state: if ok { "ok" } else { "missing" }, detail, fix, link }
    }
}

/// A newer package on Arch comes with an update of the whole system: updating one alone can break others.
pub fn whole_update(command: &str) -> String {
    command.replacen("pacman -S --needed", "pacman -Syu", 1)
}

/// Why an installed dsh can't start here for want of Node.js, if so (its program is a Node.js script).
pub fn cant_run(program: &Path, path: Option<&std::ffi::OsStr>) -> Option<String> {
    use std::io::Read;
    let mut first = [0u8; 64];
    let n = std::fs::File::open(program).and_then(|mut f| f.read(&mut first)).unwrap_or(0);
    if !first[..n].starts_with(b"#!/usr/bin/env node") {
        return None;
    }
    let bin = if platform::WINDOWS { node_for(path) } else { path.into_iter().flat_map(std::env::split_paths).map(|d| d.join("node")).find(|p| p.is_file()) };
    match bin.as_deref().and_then(node_version) {
        _ if platform::WINDOWS && !bin.as_deref().and_then(node_version).is_some_and(|v| fits(&v)) => Some("The coding agent runs on Node.js, which isn't here any more. Settings › Setup wizard gets it.".into()),
        None => Some(format!("The coding agent runs on Node.js, which isn't installed. It needs version {NODE_WANTED}.")),
        Some(v) if !fits(&v) => Some(format!("The coding agent needs Node.js {NODE_WANTED}. Version {v} isn't one it runs on.")),
        Some(_) => None,
    }
}

/// How many packages of the lock file this computer gets.
fn packages(lock: &str) -> usize {
    let v: Value = serde_json::from_str(lock).unwrap_or_default();
    let (os, cpu) = (if platform::WINDOWS { "win32" } else { "linux" }, if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" });
    let takes = |p: &Value, key: &str, me: &str| p[key].as_array().is_none_or(|l| l.iter().any(|x| x == me));
    v["packages"].as_object().map_or(0, |all| all.iter().filter(|(k, p)| !k.is_empty() && takes(p, "os", os) && takes(p, "cpu", cpu) && takes(p, "libc", "glibc")).count())
}

/// Installs dsh into `dir`. `at` hears how far it is (0–1) in words, `log` what npm says.
pub fn install(src: &Source, dir: &Path, cancel: &AtomicBool, at: &dyn Fn(f64, String), log: &dyn Fn(String)) -> Result<(), String> {
    let up = dir.parent().ok_or("no folder to install into")?;
    std::fs::create_dir_all(up).map_err(|e| format!("Couldn't make {}: {e}", up.display()))?;
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(up.join(".dsh-setup.lock")).map_err(|e| format!("Couldn't make setup's lock file: {e}"))?;
    if !matches!(platform::fs::try_lock(&lock, true), Ok(true)) {
        return Err("The coding agent is being installed already, in another window or terminal.".into());
    }
    let stage = up.join(STAGE);
    if platform::WINDOWS && !matches!(node(), Node::Ok(_)) && state(dir) != State::Foreign {
        std::fs::create_dir_all(&stage).map_err(|e| format!("Couldn't make {}: {e}", stage.display()))?;
        get_node(src, &stage, cancel, at, log)?;
    }
    match state(dir) {
        State::Installed(_) => return Ok(()),
        State::Foreign => return Err(FOREIGN.into()),
        State::Absent => {}
    }
    match node() {
        Node::Ok(v) => log(format!("Found Node.js {v}")),
        n => return Err(format!("Node.js: {}", n.need("").detail)),
    }
    if let Some(e) = glimmer::no_room(ROOM, platform::sys::disk_free(up)) {
        return Err(e);
    }
    let new = stage.join("dsh");
    let made = std::fs::create_dir_all(&new).and_then(|_| std::fs::write(new.join("package.json"), &src.package)).and_then(|_| std::fs::write(new.join("package-lock.json"), &src.lock));
    made.map_err(|e| format!("Couldn't write in {}: {e}", stage.display()))?;

    let total = packages(&src.lock).max(1);
    let bin = if platform::WINDOWS { node_for(std::env::var_os("PATH").as_deref()) } else { platform::sys::which("node") };
    let mut npm = bin.as_deref().and_then(npm_of).ok_or("npm isn't here any more")?;
    npm.args(["ci", "--ignore-scripts", "--include=optional", "--no-global", "--no-audit", "--no-fund", "--no-update-notifier", "--loglevel", "http", "--fetch-retry-mintimeout", "1000", "--fetch-retry-maxtimeout", "8000", "--cache"]).arg(stage.join("cache"));
    if let Some(r) = &src.registry {
        npm.args(["--registry", r]);
    }
    npm.current_dir(&new).env("NO_COLOR", "1");
    log(format!("npm ci: {PACKAGE} {VERSION}, {total} packages"));
    at(0.0, "Starting npm…".into());
    let mut got = 0;
    run_lines(&mut npm, "npm", cancel, |line| {
        let Some(l) = line else { return false };
        if l.starts_with("npm http ") {
            if l.contains(".tgz") {
                got = (got + 1).min(total);
                at(got as f64 / total as f64 * 0.9, if got < total { format!("Downloading · {got} of {total} packages") } else { "Unpacking…".into() });
            }
            return false;
        }
        log(tail(l, 300));
        !l.contains("A complete log of this run")
    })?;
    at(0.95, "Trying it…".into());
    let tried = crate::dsh::command(&crate::dsh::program_in(&new), std::env::var_os("PATH").as_deref()).arg("--version").env("DSH_HOME", stage.join("home")).current_dir(&stage).stdin(Stdio::null()).output();
    match tried {
        Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).contains(VERSION) => {}
        Ok(o) => return Err(format!("The coding agent was installed but doesn't start: {}", tail(&format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)), 400))),
        Err(e) => return Err(format!("The coding agent was installed but doesn't start: {e}")),
    }
    // (an empty folder in its place makes way)
    let _ = std::fs::remove_dir(dir);
    put(&new, dir).map_err(|e| format!("Couldn't put the coding agent in place: {e}"))?;
    let _ = std::fs::remove_dir_all(&stage);
    log(format!("DeepSeek Harness {VERSION} is installed."));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_is_new_enough_or_not() {
        for v in ["24.22.3", "24.30.0", "26.13.1", "26.15.0", "27.0.0"] {
            assert!(fits(v), "{v}");
        }
        for v in ["18.19.1", "22.22.0", "24.22.2", "25.9.0", "26.13.0", "26.13.1-rc.1", "x"] {
            assert!(!fits(v), "{v}");
        }
        if platform::WINDOWS {
            // setup gets it itself: nothing waits for the user
            for n in [Node::Missing, Node::Old("22.1.0".into()), Node::NoNpm("26.15.0".into())] {
                assert_eq!((n.need("").state, n.need("").fix.as_str(), n.need("").link), ("later", "", ""));
            }
            return;
        }
        assert_eq!(Node::Missing.need("cachyos arch").fix, "sudo pacman -S --needed nodejs npm");
        let old = Node::Old("22.1.0".into()).need("arch");
        assert_eq!(old.fix, "sudo pacman -Syu nodejs npm");
        assert!(old.detail.contains("22.1.0 is too old"));
        // elsewhere the distribution's may be too old: Node.js's own page
        assert_eq!((Node::Missing.need("ubuntu debian").fix.as_str(), Node::Missing.need("ubuntu debian").link), ("", NODE_URL));
    }

    #[test]
    fn the_lock_file_names_one_version_with_its_checksums() {
        let s = Source::real();
        let v: Value = serde_json::from_str(&s.lock).unwrap();
        let all = v["packages"].as_object().unwrap();
        assert_eq!(all[&format!("node_modules/{PACKAGE}")]["version"], VERSION);
        let own: Value = serde_json::from_str(&s.package).unwrap();
        assert_eq!((&own["dependencies"][PACKAGE], &all[""]["dependencies"][PACKAGE]), (&Value::from(VERSION), &Value::from(VERSION)), "npm ci wants both to agree");
        for (k, p) in all.iter().filter(|(k, _)| !k.is_empty()) {
            assert!(p["integrity"].as_str().is_some_and(|i| i.starts_with("sha512-")), "{k}");
            assert!(p["resolved"].as_str().is_some_and(|u| u.starts_with("https://registry.npmjs.org/")), "{k}");
        }
        if !platform::WINDOWS && cfg!(target_arch = "x86_64") {
            // (npm installs 665 of them: it leaves out two optional ones)
            assert_eq!(packages(&s.lock), 667);
        }
    }
}
