//! The Code screen's MCP servers on dsh. dsh's `mcp-manager` keeps one set of servers for the whole
//! dsh, not one per session or project. LLM Panel sets it with a patch of its own
//! ([`PATCH_FILE`], given with `--patch`), which dsh reloads by itself about 2 s after the file
//! changes (its HMR), restarting only the servers whose entries changed. The patch holds:
//! - the user's servers that are on (`~/local-llm/mcp.json`) and the open project's own servers the
//!   user allowed (`mcp-projects.json`), named as for jcode ([`crate::mcp::for_jcode`]), each run
//!   in the project's folder, as jcode runs them;
//! - LLM Panel's own server (`llm-panel jcode-mcp`, [`crate::plan::SERVER`]) with its screenshot
//!   tool only: dsh asks its questions and shows its plans with its own tools, which the gate
//!   plugin already brings to the screen's cards.
//!
//! dsh reads no project's or other app's MCP files itself. Every entry is checked before it's
//! written (one bad entry would stop all of dsh's servers): a server dsh can't run is left out and
//! named in [`Mcp::left_out`].
//!
//! **Stop** (the Running list's): the server's entry gets `enabled: false`, and dsh closes it
//! (stdin, then SIGTERM after 2 s, then SIGKILL). Killing it wouldn't do: dsh starts a server that
//! ends by itself again, 0.5 s later, then up to 30 s apart, and gives up after 10 failed tries in a
//! row. A stopped server stays off until dsh starts again.
use crate::mcp::{self as m, Origin};
use crate::plan;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The patch's file name in `DSH_HOME`.
pub const PATCH_FILE: &str = "llm-panel-mcp.patch.yml";
/// Set in each of the user's and projects' program servers: its name in dsh. Its processes carry
/// it, so the Running list knows them.
pub const MARK_ENV: &str = "LLM_PANEL_MCP_SERVER";
/// By when dsh has taken in a changed list.
const TAKEN_IN: Duration = Duration::from_secs(3);
/// dsh's row for its servers.
const ROW: &str = "mcp-manager";
/// The longest a tool call may take in dsh: Node's longest timer.
const MAX_CALL_MS: u64 = (1 << 31) - 1;
/// LLM Panel's own server waits for the user (a screenshot's desktop question): a day.
const PANEL_CALL_MS: u64 = 86_400_000;

/// A server dsh was given, by its name there.
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    pub origin: Origin,
    /// For a project's own server: the project.
    pub project: Option<PathBuf>,
    /// What it runs, secrets masked: the Running list's label.
    pub target: String,
    /// Stopped from the Running list: dsh was told to close it.
    pub stopped: bool,
}

/// The servers dsh was given, by their names there.
pub type Servers = BTreeMap<String, Given>;

/// LLM Panel's own server: the program that runs it (`<program> jcode-mcp`) and the socket its calls
/// come to (the gate's panel socket).
#[derive(Clone, Debug)]
pub struct Panel {
    pub program: PathBuf,
    pub socket: String,
}

/// What the list is made from.
pub struct Lists {
    pub user: m::UserList,
    /// The project's own servers the user allowed.
    pub project: Vec<m::ProjectServer>,
}

impl Lists {
    /// The files as they are now: the user's list, and the project's servers the user allowed.
    pub fn load(project: Option<&Path>) -> Lists {
        let user = m::load_user().unwrap_or_default();
        let project = match project {
            Some(dir) => {
                let (answers, ignored) = m::load_answers();
                if ignored.is_some() { vec![] } else { m::ProjectState::load(dir, &answers).on().into_iter().cloned().collect() }
            }
            None => vec![],
        };
        Lists { user, project }
    }
}

#[derive(Default)]
struct State {
    /// The project the list was made for last.
    project: Option<PathBuf>,
    stopped: BTreeSet<String>,
    servers: Servers,
    left_out: Vec<(String, String)>,
    /// The patch as written last, and when it was last changed while dsh may be running.
    text: String,
    changed: Option<Instant>,
}

/// The MCP servers of the Code screen's dsh.
pub struct Mcp {
    home: PathBuf,
    panel: Option<Panel>,
    lists: Box<dyn Fn(Option<&Path>) -> Lists + Send + Sync>,
    /// Where `${VAR}` in an entry is filled in from: the environment dsh gets.
    env: Box<dyn Fn(&str) -> Option<String> + Send + Sync>,
    state: Mutex<State>,
}

impl Mcp {
    /// For dsh with `DSH_HOME` `home`; `panel`, LLM Panel's own server, if it can run.
    pub fn new(home: &Path, panel: Option<Panel>) -> Mcp {
        Mcp {
            home: home.to_path_buf(),
            panel,
            lists: Box::new(Lists::load),
            env: Box::new(|k| crate::jcode::kept_env().find(|(n, _)| *n == k).map(|(_, v)| v.to_string_lossy().into_owned())),
            state: Mutex::new(State::default()),
        }
    }

    /// The lists from `f` instead of the files (tests).
    pub fn with_lists(mut self, f: impl Fn(Option<&Path>) -> Lists + Send + Sync + 'static) -> Mcp {
        self.lists = Box::new(f);
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The patch for a dsh start: the list for the project the screen opened last, with no server
    /// stopped. Its name and text.
    pub fn patch(&self) -> Result<(String, String), String> {
        let mut st = self.lock();
        st.stopped.clear();
        let text = self.build(&mut st);
        st.text = text.clone();
        Ok((PATCH_FILE.into(), text))
    }

    /// When a project is opened, before a session is made or opened in it, and when the user changes
    /// the list: the list for the project `dir`, written if it changed (dsh starts and stops servers
    /// up to 2 s later, in the sessions open too). True if it changed.
    pub fn prepare(&self, dir: Option<&Path>) -> Result<bool, String> {
        let mut st = self.lock();
        if dir.is_some() {
            st.project = dir.map(Path::to_path_buf);
        }
        self.rewrite(&mut st)
    }

    /// The Running list's Stop: dsh closes the server and keeps it closed. False if dsh wasn't
    /// given it.
    pub fn stop(&self, name: &str) -> Result<bool, String> {
        let mut st = self.lock();
        if name == plan::SERVER || !st.servers.contains_key(name) {
            return Ok(false);
        }
        st.stopped.insert(name.to_string());
        self.rewrite(&mut st)?;
        Ok(true)
    }

    fn rewrite(&self, st: &mut State) -> Result<bool, String> {
        let text = self.build(st);
        if text == st.text {
            return Ok(false);
        }
        super::home::write(&self.home.join(PATCH_FILE), text.as_bytes())?;
        st.text = text;
        st.changed = Some(Instant::now());
        Ok(true)
    }

    /// The list changed a moment ago: dsh may still have the one before.
    pub fn settling(&self) -> bool {
        self.lock().changed.is_some_and(|t| t.elapsed() < TAKEN_IN)
    }

    /// The servers dsh was given, by their names there.
    pub fn servers(&self) -> Servers {
        self.lock().servers.clone()
    }

    /// The servers left out of the list, and why.
    pub fn left_out(&self) -> Vec<(String, String)> {
        self.lock().left_out.clone()
    }

    /// The project the list is for.
    pub fn project(&self) -> Option<PathBuf> {
        self.lock().project.clone()
    }

    /// The patch's text, from the files as they are now; `st` gets what it holds.
    fn build(&self, st: &mut State) -> String {
        let dir = st.project.clone();
        let lists = (self.lists)(dir.as_deref());
        let on: Vec<&m::ProjectServer> = lists.project.iter().collect();
        let given = m::for_jcode(&lists.user, &on);
        let mut entries = Map::new();
        let mut servers = Servers::new();
        let mut left_out = Vec::new();
        let none = Map::new();
        for (name, jc) in given.json["mcpServers"].as_object().unwrap_or(&none) {
            let Some(origin) = given.names.get(name).cloned() else { continue };
            let server = match &origin {
                Origin::User(n) => lists.user.get(n),
                Origin::Project(n) => lists.project.iter().find(|p| &p.server.name == n).map(|p| &p.server),
                Origin::Panel => None,
            };
            let shown = match &origin {
                Origin::User(n) | Origin::Project(n) => n.clone(),
                Origin::Panel => name.clone(),
            };
            match entry(name, jc, dir.as_deref(), &*self.env) {
                Ok(mut e) => {
                    let stopped = st.stopped.contains(name);
                    if stopped {
                        e.insert("enabled".into(), json!(false));
                    }
                    entries.insert(name.clone(), Value::Object(e));
                    let project = matches!(origin, Origin::Project(_)).then(|| dir.clone()).flatten();
                    let target = server.map(m::Server::target).unwrap_or_default();
                    servers.insert(name.clone(), Given { origin, project, target, stopped });
                }
                Err(why) => left_out.push((shown, why)),
            }
        }
        if let Some(p) = &self.panel {
            entries.insert(plan::SERVER.into(), panel_entry(p));
            servers.insert(plan::SERVER.into(), Given { origin: Origin::Panel, project: None, target: String::new(), stopped: false });
        }
        st.servers = servers;
        st.left_out = left_out;
        text(&entries)
    }
}

/// The patch with these entries.
fn text(entries: &Map<String, Value>) -> String {
    // JSON is YAML: no quoting rules of YAML's own to get wrong
    format!("# Written by LocalLM: the Code screen's MCP servers. Changes here are overwritten.\n- id: {ROW}\n  config: {}\n", json!({ "servers": entries }))
}

/// LLM Panel's own server's entry.
fn panel_entry(p: &Panel) -> Value {
    json!({
        "transport": "stdio",
        "command": p.program.to_string_lossy(),
        "args": [plan::MCP_ARG],
        "env": { plan::SOCK_ENV: p.socket, plan::AGENT_ENV: "dsh" },
        "toolCallTimeoutMs": PANEL_CALL_MS,
    })
}

/// A name dsh takes for a server.
fn name_ok(name: &str) -> bool {
    (1..=32).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// dsh's entry for the server jcode would get as `jc` (an entry of `$JCODE_HOME/mcp.json`), run in
/// `dir`. `Err` says why dsh can't run it.
fn entry(name: &str, jc: &Value, dir: Option<&Path>, env: &dyn Fn(&str) -> Option<String>) -> Result<Map<String, Value>, String> {
    if !name_ok(name) {
        return Err(format!("its name ({name}) isn't one DeepSeek Harness takes"));
    }
    let x = |s: &str| expand(s, env);
    let strings = |v: &Value| -> Result<Vec<String>, String> { v.as_array().into_iter().flatten().map(|a| x(a.as_str().unwrap_or_default())).collect() };
    let map = |v: &Value| -> Result<Map<String, Value>, String> {
        v.as_object().into_iter().flatten().map(|(k, val)| Ok((k.clone(), json!(x(val.as_str().unwrap_or_default())?)))).collect()
    };
    let mut e = Map::new();
    match jc["type"].as_str() {
        Some("sse") => return Err("it uses the older HTTP + SSE transport, which DeepSeek Harness doesn't speak".into()),
        Some(_) => {
            let url = x(jc["url"].as_str().unwrap_or_default())?;
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                return Err("its URL must start with https:// or http://".into());
            }
            e.insert("transport".into(), json!("streamable-http"));
            e.insert("url".into(), json!(url));
            e.insert("headers".into(), Value::Object(map(&jc["headers"])?));
        }
        None => {
            let command = x(jc["command"].as_str().unwrap_or_default())?;
            if command.trim().is_empty() {
                return Err("it has no command".into());
            }
            let mut vars = map(&jc["env"])?;
            vars.insert(MARK_ENV.into(), json!(name));
            e.insert("transport".into(), json!("stdio"));
            e.insert("command".into(), json!(command));
            e.insert("args".into(), json!(strings(&jc["args"])?));
            e.insert("env".into(), Value::Object(vars));
            if let Some(d) = dir {
                e.insert("cwd".into(), json!(d.to_string_lossy()));
            }
        }
    }
    if let Some(t) = jc["timeout_secs"].as_u64() {
        e.insert("toolCallTimeoutMs".into(), json!(t.saturating_mul(1000).clamp(1, MAX_CALL_MS)));
    }
    Ok(e)
}

/// `${VAR}` and `${VAR:-default}` filled in from `env` (as jcode fills them in from its own
/// environment: a variable it doesn't have is empty). dsh refuses any other `${…}` (its own
/// `${credential:…}` aside), which would stop all its servers: such a value is an error.
pub fn expand(s: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[i..]);
            return Ok(out);
        };
        let inner = &after[..end];
        let (var, default) = match inner.split_once(":-") {
            Some((v, d)) => (v, Some(d)),
            None => (inner, None),
        };
        let ok = var.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && var.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !ok || default.is_some_and(|d| d.contains("${")) {
            return Err(format!("it uses ${{{inner}}}, which LocalLM can't fill in"));
        }
        match env(var).filter(|v| !v.is_empty()) {
            Some(v) => out.push_str(&v),
            None => out.push_str(default.unwrap_or_default()),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists(user: &str, project: &[(&str, Value)]) -> Lists {
        let path = std::env::temp_dir().join(format!("lp-dsh-mcp-{}-{}.json", std::process::id(), fastrand::u32(..)));
        std::fs::write(&path, user).unwrap();
        let list = m::load_user_at(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let project = project
            .iter()
            .map(|(n, v)| m::ProjectServer { server: m::Server::from_json(n, v).unwrap(), file: ".mcp.json".into(), fingerprint: m::Server::fingerprint_of(v) })
            .collect();
        Lists { user: list, project }
    }

    fn patched(text: &str) -> Value {
        let at = text.find("config: ").expect("config") + 8;
        let v: Value = serde_json::from_str(text[at..].trim()).expect("JSON");
        v["servers"].clone()
    }

    #[test]
    fn variables_are_filled_in_or_refused() {
        let env = |k: &str| match k {
            "HOME" => Some("/home/u".to_string()),
            "EMPTY" => Some(String::new()),
            _ => None,
        };
        assert_eq!(expand("${HOME}/x", &env).unwrap(), "/home/u/x");
        assert_eq!(expand("a ${NOPE} b", &env).unwrap(), "a  b");
        assert_eq!(expand("${NOPE:-dflt}", &env).unwrap(), "dflt");
        assert_eq!(expand("${EMPTY:-dflt}", &env).unwrap(), "dflt");
        assert_eq!(expand("$HOME and ${ not closed", &env).unwrap(), "$HOME and ${ not closed");
        assert!(expand("${input:pat}", &env).is_err());
        assert!(expand("${credential:GH}", &env).is_err());
        assert!(expand("${A:-${B}}", &env).is_err());
    }

    #[test]
    fn the_list_is_what_dsh_takes() {
        let dir = std::env::temp_dir().join(format!("lp-dsh-mcp-home-{}", std::process::id()));
        let user = r#"{"mcpServers": {
            "GitHub Tools": {"command": "npx", "args": ["-y", "gh-server", "--root", "${HOME}"], "env": {"GH_TOKEN": "secret"}},
            "docs": {"type": "http", "url": "https://example.invalid/mcp", "headers": {"Authorization": "Bearer x"}},
            "old": {"type": "sse", "url": "https://example.invalid/sse"},
            "bad": {"command": "x", "args": ["${input:pat}"]},
            "off": {"command": "y", "disabled": true},
            "llm_panel": {"command": "impostor"},
            "slow": {"command": "z", "timeout_secs": 600}
        }}"#;
        let project = [("files", json!({"command": "files-server", "args": ["."]}))];
        let (u, p) = (user.to_string(), project.to_vec());
        let panel = Panel { program: PathBuf::from("/opt/llm-panel"), socket: "/run/x/panel.sock".into() };
        let mcp = Mcp::new(&dir, Some(panel)).with_lists(move |d| lists(&u, if d.is_some() { &p } else { &[] }));
        let mcp = Mcp { env: Box::new(|k| (k == "HOME").then(|| "/home/u".to_string())), ..mcp };
        let (name, text) = mcp.patch().unwrap();
        assert_eq!(name, PATCH_FILE);
        assert!(text.contains("- id: mcp-manager\n  config: {"), "{text}");
        let s = patched(&text);
        // no project yet: the user's servers that dsh can run, in no folder
        let names: Vec<&str> = s.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(names, ["docs", "github_tools", "llm_panel", "llm_panel_user", "slow"]);
        assert_eq!(s["github_tools"]["transport"], "stdio");
        assert_eq!(s["github_tools"]["args"], json!(["-y", "gh-server", "--root", "/home/u"]));
        assert_eq!(s["github_tools"]["env"], json!({"GH_TOKEN": "secret", MARK_ENV: "github_tools"}));
        assert!(s["github_tools"].get("cwd").is_none());
        assert_eq!(s["docs"], json!({"transport": "streamable-http", "url": "https://example.invalid/mcp", "headers": {"Authorization": "Bearer x"}}));
        assert_eq!(s["slow"]["toolCallTimeoutMs"], 600_000);
        // LLM Panel's own is ours, with the screenshot tool only; the user's of that name gets another
        assert_eq!(s["llm_panel"]["command"], "/opt/llm-panel");
        assert_eq!(s["llm_panel"]["args"], json!(["jcode-mcp"]));
        assert_eq!(s["llm_panel"]["env"], json!({ plan::SOCK_ENV: "/run/x/panel.sock", plan::AGENT_ENV: "dsh" }));
        assert_eq!(s["llm_panel_user"]["command"], "impostor");
        let mut left = mcp.left_out();
        left.sort();
        assert_eq!(left.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["bad", "old"]);
        assert!(left[0].1.contains("${input:pat}") && left[1].1.contains("SSE"), "{left:?}");
        let given = mcp.servers();
        assert_eq!(given["github_tools"].origin, Origin::User("GitHub Tools".into()));
        assert_eq!(given["github_tools"].target, "npx -y gh-server --root '${HOME}'");
        assert_eq!(given["llm_panel"].origin, Origin::Panel);

        // a project: its allowed servers come in, everything runs in its folder
        let proj = dir.join("proj");
        assert!(mcp.prepare(Some(&proj)).unwrap(), "the list changed");
        let s = patched(&std::fs::read_to_string(dir.join(PATCH_FILE)).unwrap());
        assert_eq!(s["files"]["cwd"], json!(proj.to_string_lossy()));
        assert_eq!(s["github_tools"]["cwd"], json!(proj.to_string_lossy()));
        assert!(s["llm_panel"].get("cwd").is_none());
        let given = mcp.servers();
        assert_eq!((given["files"].origin.clone(), given["files"].project.clone()), (Origin::Project("files".into()), Some(proj.clone())));
        assert_eq!(given["github_tools"].project, None);
        assert!(!mcp.prepare(Some(&proj)).unwrap(), "the same list isn't written again");

        // Stop: dsh keeps the entry, turned off, until it starts again
        assert!(mcp.stop("files").unwrap());
        assert!(!mcp.stop("llm_panel").unwrap() && !mcp.stop("nobody").unwrap());
        let s = patched(&std::fs::read_to_string(dir.join(PATCH_FILE)).unwrap());
        assert_eq!(s["files"]["enabled"], false);
        assert!(s["github_tools"].get("enabled").is_none());
        assert!(mcp.servers()["files"].stopped);
        let (_, text) = mcp.patch().unwrap();
        assert!(patched(&text)["files"].get("enabled").is_none(), "a new start has it on again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
