//! MCP servers for the Code screen's coding agent (jcode).
//!
//! - **The user's list**, `~/local-llm/mcp.json` (`{"mcpServers": {…}}`, the Claude format):
//!   [`UserList`]. Only servers on this list, and a project's own servers the user allowed, reach
//!   jcode. `"disabled": true` turns one off. Fields LLM Panel doesn't use are kept.
//! - **A project's own servers**, in the files jcode would read there ([`PROJECT_FILES`]): LLM Panel
//!   reads them with jcode's rules ([`read_project`]), asks the user the first time, and keeps the
//!   answers in `~/local-llm/mcp-projects.json` ([`Answers`]), never in the project. Each answer has
//!   a fingerprint of what the server runs: a changed server asks again. A file that can't be read
//!   or parsed starts nothing.
//! - **What jcode gets**: [`for_jcode`] writes `$JCODE_HOME/mcp.json` before each session, with the
//!   user's servers that are on and the project's servers that are allowed, under short names that
//!   map back to them ([`Origin`]), so the approval gate knows whose tool a call is.
//! - **On this machine**: [`scan`] reads other apps' MCP settings, read only, for the user to copy.
//! - **Catalog**: the official MCP Registry ([`search`]), fetched only when the user opens it.
//! - **Check**: [`check`] connects to one server once with `jcode mcp test`, in a private home.
//!
//! Nothing here starts a server except [`check`], which the user asks for.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use crate::platform::{self, Sig};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The files in a project folder jcode reads MCP servers from, in jcode's order (a later file's
/// server replaces an earlier one of the same name).
pub const PROJECT_FILES: [&str; 3] = [".jcode/mcp.json", ".mcp.json", ".claude/mcp.json"];
/// Settings files bigger than this aren't read.
const FILE_CAP: u64 = 1 << 20;
/// Shown in place of a secret.
pub const MASK: &str = "••••";
/// The longest name jcode is given for a server (tool names must fit in 64 characters).
const NAME_CAP: usize = 24;

// ======================================================================= one server

/// How jcode reaches a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    /// A program LLM Panel's jcode starts, talking over stdin and stdout.
    #[default]
    Stdio,
    /// A remote server over MCP Streamable HTTP.
    Http,
    /// A remote server over the older HTTP + SSE transport.
    Sse,
}

impl Kind {
    pub fn remote(self) -> bool {
        self != Kind::Stdio
    }
}

/// A server, as written in the Claude format: `command` / `args` / `env` for a program, `url` /
/// `headers` for a remote one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Server {
    pub name: String,
    pub kind: Kind,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    /// Off: listed, not given to jcode.
    pub disabled: bool,
    /// jcode's reply timeout for this server, in seconds (30 when not set).
    pub timeout_secs: Option<u64>,
    /// What else the entry holds, kept when it is saved again.
    pub extra: Map<String, Value>,
}

/// Keys of a server entry LLM Panel reads; the rest is kept in [`Server::extra`].
const KNOWN: [&str; 9] = ["type", "command", "args", "env", "url", "headers", "disabled", "enabled", "timeout_secs"];

fn strings(v: Option<&Value>, what: &str) -> Result<Vec<String>, String> {
    match v {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Array(a)) => a.iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| format!("{what} must all be text"))).collect(),
        Some(_) => Err(format!("{what} must be a list")),
    }
}

fn string_map(v: Option<&Value>, what: &str) -> Result<BTreeMap<String, String>, String> {
    match v {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(Value::Object(m)) => m.iter().map(|(k, x)| x.as_str().map(|s| (k.clone(), s.to_string())).ok_or_else(|| format!("{what} values must be text ({k})"))).collect(),
        Some(_) => Err(format!("{what} must be an object")),
    }
}

impl Server {
    /// A program server.
    pub fn stdio(name: &str, command: &str, args: &[&str]) -> Server {
        Server { name: name.into(), command: command.into(), args: args.iter().map(|s| s.to_string()).collect(), ..Server::default() }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Reads an entry the way jcode does: an explicit `type` of `http` / `streamable-http` or
    /// `sse` is remote, any other explicit type is a program, and with no type a `url` without a
    /// `command` is remote.
    pub fn from_json(name: &str, v: &Value) -> Result<Server, String> {
        let o = v.as_object().ok_or("isn't an object")?;
        let text = |k: &str| -> Result<String, String> {
            match o.get(k) {
                None | Some(Value::Null) => Ok(String::new()),
                Some(Value::String(s)) => Ok(s.clone()),
                Some(_) => Err(format!("{k} must be text")),
            }
        };
        let ty = text("type")?;
        let command = text("command")?;
        let url = text("url")?;
        let kind = match ty.trim().to_ascii_lowercase().as_str() {
            "http" | "streamable-http" | "streamable_http" | "streamablehttp" => Kind::Http,
            "sse" => Kind::Sse,
            "" if !url.trim().is_empty() && command.trim().is_empty() => Kind::Http,
            _ => Kind::Stdio,
        };
        let disabled = o.get("disabled").and_then(Value::as_bool).unwrap_or(false) || o.get("enabled").and_then(Value::as_bool) == Some(false);
        let timeout_secs = match o.get("timeout_secs") {
            None | Some(Value::Null) => None,
            Some(t) => Some(t.as_u64().ok_or("timeout_secs must be a whole number")?),
        };
        Ok(Server {
            name: name.to_string(),
            kind,
            command,
            args: strings(o.get("args"), "args")?,
            env: string_map(o.get("env"), "env")?,
            url,
            headers: string_map(o.get("headers"), "headers")?,
            disabled,
            timeout_secs,
            extra: o.iter().filter(|(k, _)| !KNOWN.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect(),
        })
    }

    /// The entry as it is saved (Claude format).
    pub fn to_json(&self) -> Value {
        let mut o = Map::new();
        match self.kind() {
            Kind::Stdio => {
                o.insert("command".into(), json!(self.command));
                if !self.args.is_empty() {
                    o.insert("args".into(), json!(self.args));
                }
                if !self.env.is_empty() {
                    o.insert("env".into(), json!(self.env));
                }
            }
            k => {
                o.insert("type".into(), json!(if k == Kind::Sse { "sse" } else { "http" }));
                o.insert("url".into(), json!(self.url));
                if !self.headers.is_empty() {
                    o.insert("headers".into(), json!(self.headers));
                }
            }
        }
        if self.disabled {
            o.insert("disabled".into(), json!(true));
        }
        if let Some(t) = self.timeout_secs {
            o.insert("timeout_secs".into(), json!(t));
        }
        for (k, v) in &self.extra {
            o.entry(k.clone()).or_insert_with(|| v.clone());
        }
        Value::Object(o)
    }

    /// Why jcode couldn't use it, if it couldn't.
    pub fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("It has no name.".into());
        }
        match self.kind() {
            Kind::Stdio if self.command.trim().is_empty() => Some("It has no command.".into()),
            Kind::Http | Kind::Sse if !(self.url.starts_with("https://") || self.url.starts_with("http://")) => Some("Its URL must start with https:// or http://.".into()),
            _ => None,
        }
    }

    /// What it runs, for showing: the command line or the URL, with secrets masked.
    pub fn target(&self) -> String {
        match self.kind() {
            Kind::Stdio => command_line(&self.command, &self.args),
            _ => mask_url(&self.url),
        }
    }

    /// Hidden values it carries: env values and header values.
    pub fn secrets(&self) -> usize {
        self.env.values().filter(|v| !v.is_empty()).count() + self.headers.values().filter(|v| !v.is_empty()).count()
    }

    /// The `${VAR}` references in it. jcode fills them in from its own environment, which LLM Panel
    /// keeps to a few basics, so these are empty for the agent.
    pub fn env_refs(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        let all = std::iter::once(&self.command).chain(&self.args).chain(self.env.values()).chain(std::iter::once(&self.url)).chain(self.headers.values());
        for s in all {
            let mut rest = s.as_str();
            while let Some(i) = rest.find("${") {
                rest = &rest[i + 2..];
                let Some(end) = rest.find('}') else { break };
                let name = rest[..end].split(":-").next().unwrap_or_default();
                if !name.is_empty() && !name.starts_with("input:") && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    out.insert(name.to_string());
                }
                rest = &rest[end + 1..];
            }
        }
        out.into_iter().collect()
    }

    /// SHA-256 of what it runs, as written: type, command, args, env, url and headers. Being off or
    /// on in the project's file doesn't change it.
    pub fn fingerprint_of(raw: &Value) -> String {
        let mut m = BTreeMap::new();
        if let Some(o) = raw.as_object() {
            for k in ["type", "command", "args", "env", "url", "headers"] {
                if let Some(v) = o.get(k) {
                    m.insert(k, canonical(v));
                }
            }
        }
        let text = m.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n");
        hex(&Sha256::digest(text.as_bytes()))
    }
}

/// JSON with object keys sorted, so equal values print the same.
fn canonical(v: &Value) -> String {
    match v {
        Value::Object(o) => {
            let sorted: BTreeMap<&String, String> = o.iter().map(|(k, v)| (k, canonical(v))).collect();
            let inner: Vec<String> = sorted.iter().map(|(k, v)| format!("{}:{v}", Value::String((*k).clone()))).collect();
            format!("{{{}}}", inner.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(canonical).collect::<Vec<_>>().join(",")),
        v => v.to_string(),
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// ======================================================================= names

/// The name jcode gets for a server: lower case letters and digits, single underscores between
/// them, at most [`NAME_CAP`] characters. Tool names are `mcp__<name>__<tool>`, so with these names
/// a tool name always says which server it belongs to.
pub fn safe_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    out.truncate(NAME_CAP);
    let out = out.trim_matches('_').to_string();
    if out.is_empty() { "server".into() } else { out }
}

/// The tool name jcode gives a server's tool (jcode's `dispatch_name`): characters outside
/// `[A-Za-z0-9_]` become `_`; past 64 characters it is cut and ends in a hash.
pub fn dispatch_name(server: &str, tool: &str) -> String {
    let raw = format!("mcp__{server}__{tool}");
    let mut name: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if name.len() > 64 {
        let mut h = 0x811c9dc5u32;
        for b in server.as_bytes().iter().chain(std::iter::once(&0)).chain(tool.as_bytes()) {
            h ^= u32::from(*b);
            h = h.wrapping_mul(0x0100_0193);
        }
        let suffix = format!("_{h:08x}");
        name.truncate(64 - suffix.len());
        name.push_str(&suffix);
    }
    name
}

/// For a tool name `mcp__<server>__<tool>`: the server's jcode name among `names`, and the rest.
/// Names may end in `_`, so two can fit (`mcp__llm_panel___x` is `llm_panel`'s `_x` or
/// `llm_panel_`'s `x`): the longer wins, so a server can't pass for one whose name starts its own,
/// such as LLM Panel's `llm_panel`, whose tools run unasked.
pub fn tool_server<'a, V>(tool: &'a str, names: &'a BTreeMap<String, V>) -> Option<(&'a str, &'a str)> {
    let rest = tool.strip_prefix("mcp__")?;
    names.keys().filter_map(|n| rest.strip_prefix(n.as_str()).and_then(|r| r.strip_prefix("__")).map(|t| (n.as_str(), t))).max_by_key(|(n, _)| n.len())
}

/// The tool an `mcp` call names, without the `mcp__<server>__` a model sometimes puts in front
/// (it calls `{"server": "docs", "tool": "mcp__docs__search"}` as often as `"tool": "search"`).
pub fn call_tool<'a>(server: &str, tool: &'a str) -> &'a str {
    tool.strip_prefix(dispatch_name(server, "").as_str()).filter(|t| !t.is_empty()).unwrap_or(tool)
}

/// For showing a tool name: `(tool, server)` from `mcp__server__tool`.
pub fn split_tool(tool: &str) -> Option<(String, String)> {
    let rest = tool.strip_prefix("mcp__")?;
    let (server, t) = rest.split_once("__")?;
    Some((t.to_string(), server.to_string()))
}

/// A name not in `taken`: `base`, else `base-2`, `base-3`…
pub fn free_name(base: &str, taken: &dyn Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|n| format!("{base}-{n}")).find(|n| !taken(n)).unwrap_or_default()
}

// ======================================================================= masking

fn secret_word(w: &str) -> bool {
    let l = w.to_ascii_lowercase();
    // "pat" (a personal access token) only as a word of its own: `--db-path` names no secret
    ["token", "key", "secret", "password", "passwd", "auth", "bearer", "credential"].iter().any(|s| l.contains(s))
        || l.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part == "pat")
}

/// The value looks like a token: a known prefix, or a long run of letters and digits.
pub fn looks_secret(v: &str) -> bool {
    let v = v.trim();
    let prefixes = ["sk-", "sk_", "ghp_", "gho_", "ghu_", "ghs_", "github_pat_", "xoxb-", "xoxp-", "xoxa-", "glpat-", "AKIA", "AIza", "ya29.", "eyJ", "Bearer ", "pk_live_", "rk_live_", "hf_"];
    if prefixes.iter().any(|p| v.starts_with(p)) && v.len() >= 12 {
        return true;
    }
    v.len() >= 32
        && v.chars().all(|c| c.is_ascii_alphanumeric() || "-_+=".contains(c))
        && v.chars().any(|c| c.is_ascii_digit())
        && v.chars().any(|c| c.is_ascii_alphabetic())
}

/// A command line for showing, each word quoted if needed, with token-looking words and the values
/// of secret-sounding flags masked.
pub fn command_line(command: &str, args: &[String]) -> String {
    let mut out = vec![quote(command)];
    let mut hide_next = false;
    for a in args {
        if hide_next {
            out.push(MASK.into());
            hide_next = false;
            continue;
        }
        if let Some((flag, _)) = a.split_once('=').filter(|(f, _)| f.starts_with('-') && secret_word(f)) {
            out.push(format!("{flag}={MASK}"));
        } else if looks_secret(a) {
            out.push(MASK.into());
        } else {
            hide_next = a.starts_with('-') && !a.contains('=') && secret_word(a);
            out.push(quote(a));
        }
    }
    out.join(" ")
}

/// A word as a shell would need it.
pub fn quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@=+,%^~".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// A URL for showing: a user name or password, and the values in its query, masked.
pub fn mask_url(u: &str) -> String {
    let (base, query) = match u.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (u, None),
    };
    let base = match base.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('/') {
            Some((host, path)) if host.contains('@') => format!("{scheme}://{MASK}@{}/{path}", host.rsplit('@').next().unwrap_or_default()),
            None if rest.contains('@') => format!("{scheme}://{MASK}@{}", rest.rsplit('@').next().unwrap_or_default()),
            _ => base.to_string(),
        },
        None => base.to_string(),
    };
    match query {
        Some(q) => {
            let parts: Vec<String> = q.split('&').map(|kv| match kv.split_once('=') {
                Some((k, v)) if !v.is_empty() => format!("{k}={MASK}"),
                _ => kv.to_string(),
            }).collect();
            format!("{base}?{}", parts.join("&"))
        }
        None => base,
    }
}

// ======================================================================= files

/// A settings file that couldn't be used, with where it went wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct FileError {
    pub path: PathBuf,
    /// From 1; 0 when the problem isn't at one place.
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl FileError {
    pub fn say(&self) -> String {
        if self.line > 0 {
            format!("{}, line {}, column {}: {}", crate::store::tilde(&self.path.to_string_lossy()), self.line, self.column, self.message)
        } else {
            format!("{}: {}", crate::store::tilde(&self.path.to_string_lossy()), self.message)
        }
    }
}

fn read_capped(path: &Path) -> Result<Option<String>, FileError> {
    let err = |m: String| FileError { path: path.to_path_buf(), line: 0, column: 0, message: m };
    let f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(err(e.to_string())),
    };
    let mut s = String::new();
    f.take(FILE_CAP + 1).read_to_string(&mut s).map_err(|e| err(format!("can't be read: {e}")))?;
    if s.len() as u64 > FILE_CAP {
        return Err(err("it's too big to be a settings file".into()));
    }
    // (Notepad starts files with a byte-order mark)
    Ok(Some(s.strip_prefix('\u{FEFF}').map(str::to_string).unwrap_or(s)))
}

fn parse_json(path: &Path, text: &str) -> Result<Value, FileError> {
    serde_json::from_str(text).map_err(|e| FileError { path: path.to_path_buf(), line: e.line(), column: e.column(), message: plain_json_error(&e) })
}

fn plain_json_error(e: &serde_json::Error) -> String {
    let s = e.to_string();
    // serde says "… at line 3 column 5": the place is shown on its own
    match s.rfind(" at line ") {
        Some(i) => s[..i].to_string(),
        None => s,
    }
}

/// Writes a file only this user can read, replacing the old one in one step.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("invalid path")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    let tmp = path.with_extension(format!("tmp{}", fastrand::u32(..)));
    let res = (|| -> std::io::Result<()> {
        let mut f = platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map_err(|e| format!("Couldn't save {}: {e}", path.display()))
}

// ======================================================================= the user's list

/// `~/local-llm/mcp.json`.
pub fn user_path() -> PathBuf {
    crate::store::root().join("mcp.json")
}

/// The servers set up in LLM Panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserList {
    /// By name.
    pub servers: Vec<Server>,
    /// Entries LLM Panel can't read (name, why, the entry): kept in the file, never given to jcode.
    pub broken: Vec<(String, String, Value)>,
    /// The file's other top-level keys, and which key holds the servers.
    top: Map<String, Value>,
    key: String,
}

impl UserList {
    pub fn get(&self, name: &str) -> Option<&Server> {
        self.servers.iter().find(|s| s.name == name)
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some() || self.broken.iter().any(|(n, _, _)| n == name)
    }

    /// Adds or replaces (by `old` name, or by its own name) a server.
    pub fn put(&mut self, old: Option<&str>, s: Server) {
        let at = old.unwrap_or(&s.name).to_string();
        self.servers.retain(|x| x.name != at && x.name != s.name);
        self.broken.retain(|(n, _, _)| n != &at);
        self.servers.push(s);
        self.servers.sort_by(|a, b| a.name.cmp(&b.name));
    }

    pub fn remove(&mut self, name: &str) -> bool {
        let n = self.servers.len() + self.broken.len();
        self.servers.retain(|x| x.name != name);
        self.broken.retain(|(x, _, _)| x != name);
        n != self.servers.len() + self.broken.len()
    }

    /// The servers that are on and usable.
    pub fn on(&self) -> impl Iterator<Item = &Server> {
        self.servers.iter().filter(|s| !s.disabled && s.problem().is_none())
    }

    pub fn to_text(&self) -> String {
        let mut servers = Map::new();
        for s in &self.servers {
            servers.insert(s.name.clone(), s.to_json());
        }
        for (n, _, v) in &self.broken {
            servers.insert(n.clone(), v.clone());
        }
        let mut top = self.top.clone();
        top.insert(if self.key.is_empty() { "mcpServers".into() } else { self.key.clone() }, Value::Object(servers));
        let mut text = serde_json::to_string_pretty(&Value::Object(top)).unwrap_or_default();
        text.push('\n');
        text
    }
}

/// Reads the list; an empty one when the file doesn't exist.
pub fn load_user_at(path: &Path) -> Result<UserList, FileError> {
    let Some(text) = read_capped(path)? else { return Ok(UserList::default()) };
    if text.trim().is_empty() {
        return Ok(UserList::default());
    }
    let v = parse_json(path, &text)?;
    let err = |m: &str| FileError { path: path.to_path_buf(), line: 0, column: 0, message: m.to_string() };
    let Value::Object(mut top) = v else { return Err(err("it should hold an object, {\"mcpServers\": {…}}")) };
    let key = if top.contains_key("mcpServers") { "mcpServers" } else if top.contains_key("servers") { "servers" } else { "mcpServers" }.to_string();
    let servers = match top.remove(&key) {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m,
        Some(_) => return Err(err(&format!("\"{key}\" should be an object of servers"))),
    };
    let mut list = UserList { top, key, ..UserList::default() };
    for (name, entry) in servers {
        match Server::from_json(&name, &entry) {
            Ok(s) => list.servers.push(s),
            Err(why) => list.broken.push((name, why, entry)),
        }
    }
    list.servers.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(list)
}

pub fn load_user() -> Result<UserList, FileError> {
    load_user_at(&user_path())
}

/// Saves the list (owner-only, in one step). Refuses to replace a file that doesn't parse, so a
/// hand edit in progress is never lost.
pub fn save_user_at(path: &Path, list: &UserList) -> Result<(), String> {
    if let Err(e) = load_user_at(path) {
        return Err(format!("{} isn't saved over, because it doesn't parse: {}", crate::store::tilde(&path.to_string_lossy()), e.say()));
    }
    write_private(path, list.to_text().as_bytes())
}

pub fn save_user(list: &UserList) -> Result<(), String> {
    save_user_at(&user_path(), list)
}

/// The servers a pasted snippet holds: `{"mcpServers": {…}}`, `{"servers": {…}}`, `{"name": {…}}`
/// or a single entry (named `fallback`). JSON with comments is fine.
pub fn from_snippet(text: &str, fallback: &str) -> Result<Vec<Server>, String> {
    let clean = strip_jsonc(text);
    let v: Value = serde_json::from_str(clean.trim()).or_else(|_| serde_json::from_str(&format!("{{{}}}", clean.trim().trim_end_matches(',')))).map_err(|e| format!("That isn't JSON LocalLM can read ({}).", plain_json_error(&e)))?;
    let o = v.as_object().ok_or("Paste a JSON object.")?;
    let servers = o.get("mcpServers").or_else(|| o.get("servers")).or_else(|| o.get("mcp").and_then(|m| m.get("servers")));
    let entry_like = |x: &Value| x.get("command").is_some() || x.get("url").is_some() || x.get("type").is_some();
    let map: Vec<(String, Value)> = match servers {
        Some(Value::Object(m)) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(_) => return Err("\"mcpServers\" should hold an object of servers.".into()),
        None if entry_like(&v) => vec![(fallback.to_string(), v.clone())],
        None => o.iter().filter(|(_, x)| entry_like(x)).map(|(k, v)| (k.clone(), v.clone())).collect(),
    };
    if map.is_empty() {
        return Err("No server found in it.".into());
    }
    map.iter().map(|(n, e)| Server::from_json(n, e).map_err(|why| format!("{n}: {why}"))).collect()
}

// ======================================================================= a project's own servers

/// A server from one of the project's own files.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectServer {
    pub server: Server,
    /// Which file, e.g. `.mcp.json`.
    pub file: String,
    pub fingerprint: String,
}

/// What a project's files hold.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectRead {
    pub servers: Vec<ProjectServer>,
    /// Files that couldn't be read or parsed: nothing from them is used.
    pub errors: Vec<FileError>,
    /// Entries that can't be used (file, name, why).
    pub broken: Vec<(String, String, String)>,
}

impl ProjectRead {
    pub fn is_empty(&self) -> bool {
        self.servers.is_empty() && self.errors.is_empty() && self.broken.is_empty()
    }
}

/// Reads the project's MCP files as jcode would: in [`PROJECT_FILES`] order, a later file's server
/// replaces an earlier one of the same name, except that a remote one never replaces a program. A
/// file jcode can't parse gives nothing (jcode skips it; LLM Panel reports it).
pub fn read_project(dir: &Path) -> ProjectRead {
    let mut out = ProjectRead::default();
    let mut merged: BTreeMap<String, ProjectServer> = BTreeMap::new();
    for rel in PROJECT_FILES {
        let path = dir.join(rel);
        let text = match read_capped(&path) {
            Ok(Some(t)) => t,
            Ok(None) => continue,
            Err(e) => {
                out.errors.push(e);
                continue;
            }
        };
        let v = match parse_json(&path, &text) {
            Ok(v) => v,
            Err(e) => {
                out.errors.push(e);
                continue;
            }
        };
        let err = |m: &str| FileError { path: path.clone(), line: 0, column: 0, message: m.to_string() };
        let Some(o) = v.as_object() else {
            out.errors.push(err("it should hold an object"));
            continue;
        };
        // jcode reads `servers`, or `mcpServers` as another name for it: both at once fail
        let servers = match (o.get("servers"), o.get("mcpServers")) {
            (Some(_), Some(_)) => {
                out.errors.push(err("it has both \"servers\" and \"mcpServers\""));
                continue;
            }
            (Some(s), None) | (None, Some(s)) => s,
            (None, None) => continue,
        };
        let Some(servers) = servers.as_object() else {
            out.errors.push(err("its servers should be an object"));
            continue;
        };
        for (name, entry) in servers {
            match Server::from_json(name, entry) {
                Ok(s) => {
                    let incoming = ProjectServer { fingerprint: Server::fingerprint_of(entry), file: rel.to_string(), server: s };
                    let is_prog = |p: &ProjectServer| p.server.kind() == Kind::Stdio && !p.server.command.trim().is_empty();
                    if merged.get(name).is_some_and(|cur| is_prog(cur) && !is_prog(&incoming)) {
                        continue;
                    }
                    merged.insert(name.clone(), incoming);
                }
                Err(why) => out.broken.push((rel.to_string(), name.clone(), why)),
            }
        }
    }
    out.servers = merged.into_values().collect();
    out
}

/// The user's answer about one of a project's servers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub file: String,
    /// What the server ran when the user answered ([`Server::fingerprint_of`]).
    pub fingerprint: String,
    pub on: bool,
    /// When the user answered, as "2026-12-18" (answers from before it was kept have none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

/// Every project's answers, by project folder, then server name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answers {
    pub version: u32,
    pub projects: BTreeMap<String, BTreeMap<String, Answer>>,
}

/// `~/local-llm/mcp-projects.json`.
pub fn answers_path() -> PathBuf {
    crate::store::root().join("mcp-projects.json")
}

/// The key a project's answers are kept under: its real path.
pub fn project_key(dir: &Path) -> String {
    crate::platform::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()).to_string_lossy().into_owned()
}

impl Answers {
    pub fn of(&self, dir: &Path) -> Option<&BTreeMap<String, Answer>> {
        self.projects.get(&project_key(dir))
    }

    pub fn set(&mut self, dir: &Path, ps: &ProjectServer, on: bool) {
        let at = Some(chrono::Local::now().format("%Y-%m-%d").to_string());
        let a = Answer { file: ps.file.clone(), fingerprint: ps.fingerprint.clone(), on, at };
        self.projects.entry(project_key(dir)).or_default().insert(ps.server.name.clone(), a);
    }
}

/// The answers, and why the file was ignored if it was. A file that can't be trusted (not this
/// user's, writable by others, unreadable, not parsing) is ignored: then every server asks again.
pub fn load_answers_at(path: &Path) -> (Answers, Option<String>) {
    let read = || -> Result<Answers, String> {
        let m = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Answers { version: 1, ..Answers::default() }),
            Err(e) => return Err(e.to_string()),
        };
        if !m.is_file() || !platform::fs::private_to_me(path, &m) {
            return Err("not a private file of this user".into());
        }
        let text = read_capped(path).map_err(|e| e.message)?.unwrap_or_default();
        let a: Answers = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if a.version != 1 {
            return Err(format!("version {}", a.version));
        }
        Ok(a)
    };
    match read() {
        Ok(a) => (a, None),
        Err(why) => (Answers { version: 1, ..Answers::default() }, Some(why)),
    }
}

pub fn load_answers() -> (Answers, Option<String>) {
    load_answers_at(&answers_path())
}

/// Saves the answers. A file that was ignored (`load_answers_at` says why) is copied aside first;
/// one that can't be copied isn't replaced.
pub fn save_answers_at(path: &Path, a: &Answers) -> Result<(), String> {
    if load_answers_at(path).1.is_some() {
        crate::store::keep_copy(path)?;
    }
    let a = Answers { version: 1, projects: a.projects.clone() };
    let text = serde_json::to_string_pretty(&a).map_err(|e| e.to_string())?;
    write_private(path, text.as_bytes())
}

pub fn save_answers(a: &Answers) -> Result<(), String> {
    save_answers_at(&answers_path(), a)
}

/// Where one of a project's servers stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    On,
    Off,
    /// Not answered yet: off until the user answers.
    New,
    /// It runs something else than when the user answered: off until the user answers again.
    Changed,
    /// It can't be used as written.
    Unusable,
}

impl Standing {
    /// The user must be asked before a session opens.
    pub fn asks(self) -> bool {
        matches!(self, Standing::New | Standing::Changed)
    }
}

/// A server's standing, from its answer. One the project itself marks off isn't asked about.
pub fn standing(ps: &ProjectServer, answers: Option<&BTreeMap<String, Answer>>) -> Standing {
    if ps.server.problem().is_some() {
        return Standing::Unusable;
    }
    match answers.and_then(|m| m.get(&ps.server.name)) {
        Some(a) if a.fingerprint == ps.fingerprint => {
            if a.on {
                Standing::On
            } else {
                Standing::Off
            }
        }
        Some(_) => Standing::Changed,
        None if ps.server.disabled => Standing::Off,
        None => Standing::New,
    }
}

/// A project's servers with their standing, and whether anything must be asked first.
#[derive(Clone, Debug, Default)]
pub struct ProjectState {
    pub read: ProjectRead,
    pub rows: Vec<(ProjectServer, Standing)>,
}

impl ProjectState {
    pub fn load(dir: &Path, answers: &Answers) -> ProjectState {
        let read = read_project(dir);
        let mine = answers.of(dir);
        let rows = read.servers.iter().map(|ps| (ps.clone(), standing(ps, mine))).collect();
        ProjectState { read, rows }
    }

    /// Servers to ask about.
    pub fn asking(&self) -> Vec<&ProjectServer> {
        self.rows.iter().filter(|(_, s)| s.asks()).map(|(p, _)| p).collect()
    }

    pub fn on(&self) -> Vec<&ProjectServer> {
        self.rows.iter().filter(|(_, s)| *s == Standing::On).map(|(p, _)| p).collect()
    }

    /// Every server jcode would start by itself is on (for a jcode without the switch).
    pub fn all_on(&self) -> bool {
        self.read.errors.is_empty() && self.rows.iter().all(|(p, s)| *s == Standing::On || (p.server.disabled && *s != Standing::Changed))
    }
}

// ======================================================================= what jcode gets

/// Whose a server given to jcode is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// On the user's list, by its name there.
    User(String),
    /// One of the session's project's own servers, by its name in the project's file.
    Project(String),
    /// LLM Panel's own server, with the agent's tools for questions and plans
    /// ([`crate::plan::SERVER`]).
    Panel,
}

/// `$JCODE_HOME/mcp.json` for one session, and the jcode name of each server in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Given {
    pub json: Value,
    pub names: BTreeMap<String, Origin>,
}

/// The servers for a session: the user's that are on, and the project's that are allowed. Each gets
/// a [`safe_name`]; a project server whose name is taken gets `_project` (and one named like LLM
/// Panel's own server, `_user` or `_project`). Unless the entry says otherwise, servers run per
/// session in the project folder (`shared: false`).
pub fn for_jcode(user: &UserList, project: &[&ProjectServer]) -> Given {
    let mut servers = Map::new();
    let mut names = BTreeMap::new();
    let mut add = |s: &Server, origin: Origin, suffix: &str| {
        let base = safe_name(&s.name);
        let mut n = base.clone();
        let mut i = 1;
        while names.contains_key(&n) || n == crate::plan::SERVER {
            let tail = if i == 1 { suffix.to_string() } else { format!("{suffix}_{i}") };
            n = format!("{}{tail}", &base[..base.len().min(NAME_CAP.saturating_sub(tail.len()))].trim_end_matches('_'));
            i += 1;
        }
        let mut e = Map::new();
        match s.kind() {
            Kind::Stdio => {
                let command = if platform::WINDOWS { windows_command(&s.command, &std::env::var_os("PATH").unwrap_or_default()) } else { s.command.clone() };
                e.insert("command".into(), json!(command));
                e.insert("args".into(), json!(s.args));
                if !s.env.is_empty() {
                    e.insert("env".into(), json!(s.env));
                }
            }
            k => {
                e.insert("type".into(), json!(if k == Kind::Sse { "sse" } else { "http" }));
                e.insert("url".into(), json!(s.url));
                if !s.headers.is_empty() {
                    e.insert("headers".into(), json!(s.headers));
                }
            }
        }
        e.insert("shared".into(), json!(s.extra.get("shared").and_then(Value::as_bool).unwrap_or(false)));
        if let Some(t) = s.timeout_secs {
            e.insert("timeout_secs".into(), json!(t));
        }
        servers.insert(n.clone(), Value::Object(e));
        names.insert(n, origin);
    };
    for s in user.on() {
        add(s, Origin::User(s.name.clone()), "_user");
    }
    for ps in project {
        add(&ps.server, Origin::Project(ps.server.name.clone()), "_project");
    }
    Given { json: json!({ "mcpServers": servers }), names }
}

/// The command as jcode can start it on Windows. jcode starts servers with Rust's `Command`, which
/// finds only `.exe` programs on PATH, while `npx`, `npm` and many others are `.cmd` scripts there:
/// a bare name that isn't an `.exe` in a PATH folder becomes the `.cmd` (or `.bat`) found first.
/// Rust then runs it through cmd.exe, quoting the arguments safely. The user's list keeps the name
/// as written.
fn windows_command(command: &str, path: &std::ffi::OsStr) -> String {
    if command.contains(['/', '\\']) || Path::new(command).extension().is_some() {
        return command.to_string();
    }
    for dir in std::env::split_paths(path) {
        if dir.join(format!("{command}.exe")).is_file() {
            return command.to_string();
        }
        for ext in ["cmd", "bat"] {
            if dir.join(format!("{command}.{ext}")).is_file() {
                return format!("{command}.{ext}");
            }
        }
    }
    command.to_string()
}

/// The names jcode itself gives a project's servers when it reads the project's files (a jcode
/// without the switch): its own names, made tool-safe. They replace the user's servers of the same
/// name.
pub fn jcode_own_names(user: &Given, project: &ProjectState) -> BTreeMap<String, Origin> {
    let mut names = user.names.clone();
    for (ps, _) in &project.rows {
        let n: String = ps.server.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
        names.retain(|k, o| !(k == &n && matches!(o, Origin::User(_))));
        names.insert(n, Origin::Project(ps.server.name.clone()));
    }
    names
}

/// Adds LLM Panel's own server (`entry`, a jcode server entry) to a session's servers. Its name
/// stays another server's if jcode was given one by that name some other way (a project's own file
/// that jcode reads itself): the gate then judges its tools as that server's.
pub fn add_panel(given: &mut Given, names: &mut BTreeMap<String, Origin>, entry: Value) {
    if let Some(servers) = given.json["mcpServers"].as_object_mut() {
        servers.insert(crate::plan::SERVER.into(), entry);
    }
    names.entry(crate::plan::SERVER.into()).or_insert(Origin::Panel);
}

/// Writes `$JCODE_HOME/mcp.json`.
pub fn write_given(home: &Path, given: &Given) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(&given.json).map_err(|e| e.to_string())?;
    text.push('\n');
    write_private(&home.join("mcp.json"), text.as_bytes())
}

/// The server is still on, as the files say now: the user's list, or for a project's server the
/// user's answers. Anything that can't be read counts as off.
pub fn on_now(origin: &Origin, project: Option<&Path>) -> bool {
    match origin {
        Origin::Panel => true,
        Origin::User(name) => load_user().ok().and_then(|l| l.get(name).map(|s| !s.disabled && s.problem().is_none())).unwrap_or(false),
        Origin::Project(name) => {
            let Some(dir) = project else { return false };
            let (answers, ignored) = load_answers();
            if ignored.is_some() {
                return false;
            }
            ProjectState::load(dir, &answers).rows.iter().any(|(p, s)| &p.server.name == name && *s == Standing::On)
        }
    }
}

// ======================================================================= JSON with comments

/// JSON with `//` and `/* */` comments and trailing commas (VS Code, Zed, OpenCode) made plain.
pub fn strip_jsonc(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '"' => {
                out.push('"');
                i += 1;
                while i < c.len() {
                    out.push(c[i]);
                    if c[i] == '\\' && i + 1 < c.len() {
                        out.push(c[i + 1]);
                        i += 2;
                        continue;
                    }
                    i += 1;
                    if c[i - 1] == '"' {
                        break;
                    }
                }
            }
            '/' if c.get(i + 1) == Some(&'/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '/' if c.get(i + 1) == Some(&'*') => {
                i += 2;
                while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                i += 2;
            }
            ',' => {
                // a comma before a closing bracket goes
                let mut j = i + 1;
                loop {
                    while j < c.len() && c[j].is_whitespace() {
                        j += 1;
                    }
                    if c.get(j) == Some(&'/') && c.get(j + 1) == Some(&'/') {
                        while j < c.len() && c[j] != '\n' {
                            j += 1;
                        }
                    } else if c.get(j) == Some(&'/') && c.get(j + 1) == Some(&'*') {
                        j += 2;
                        while j < c.len() && !(c[j] == '*' && c.get(j + 1) == Some(&'/')) {
                            j += 1;
                        }
                        j += 2;
                    } else {
                        break;
                    }
                }
                if !matches!(c.get(j), Some('}') | Some(']')) {
                    out.push(',');
                }
                i += 1;
            }
            ch => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

// ======================================================================= on this machine

/// One app's settings file and the servers in it.
#[derive(Clone, Debug)]
pub struct Found {
    pub app: &'static str,
    pub file: PathBuf,
    /// For Claude Code's per-folder servers: the folder.
    pub scope: Option<String>,
    pub servers: Vec<FoundServer>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FoundServer {
    pub server: Server,
    /// What may not carry over, e.g. "uses ${GITHUB_TOKEN}, which the agent doesn't get".
    pub notes: Vec<String>,
}

#[derive(Clone, Copy)]
enum Shape {
    /// `{"mcpServers": {…}}`
    McpServers,
    /// VS Code: `{"servers": {…}}`
    Servers,
    /// VS Code's settings.json: `{"mcp": {"servers": {…}}}`
    VsSettings,
    /// Claude Code's `~/.claude.json`: top-level and per-folder `mcpServers`.
    ClaudeJson,
    /// OpenCode: `{"mcp": {name: {type: local|remote, command: [..], environment, url, headers}}}`
    OpenCode,
    /// Zed: `{"context_servers": {name: {command, args, env} | {command: {path, args, env}} | {url}}}`
    Zed,
    /// Codex: TOML, `[mcp_servers.<name>]`.
    Codex,
    /// Gemini CLI: `mcpServers` with `httpUrl` for Streamable HTTP and `url` for SSE.
    Gemini,
}

/// The files looked at, relative to the home folder (Linux paths; the Windows port adds its own).
const APPS: &[(&str, &str, Shape)] = &[
    ("Claude Desktop", ".config/Claude/claude_desktop_config.json", Shape::McpServers),
    ("Claude Code", ".claude.json", Shape::ClaudeJson),
    ("Claude Code", ".claude/mcp.json", Shape::McpServers),
    ("Cursor", ".cursor/mcp.json", Shape::McpServers),
    ("VS Code", ".config/Code/User/mcp.json", Shape::Servers),
    ("VS Code", ".config/Code/User/settings.json", Shape::VsSettings),
    ("VS Code Insiders", ".config/Code - Insiders/User/mcp.json", Shape::Servers),
    ("VS Code Insiders", ".config/Code - Insiders/User/settings.json", Shape::VsSettings),
    ("VSCodium", ".config/VSCodium/User/mcp.json", Shape::Servers),
    ("VSCodium", ".config/VSCodium/User/settings.json", Shape::VsSettings),
    ("VS Code (Flatpak)", ".var/app/com.visualstudio.code/config/Code/User/mcp.json", Shape::Servers),
    ("OpenCode", ".config/opencode/opencode.json", Shape::OpenCode),
    ("OpenCode", ".config/opencode/opencode.jsonc", Shape::OpenCode),
    ("Windsurf", ".codeium/windsurf/mcp_config.json", Shape::McpServers),
    ("Codex", ".codex/config.toml", Shape::Codex),
    ("Gemini CLI", ".gemini/settings.json", Shape::Gemini),
    ("Zed", ".config/zed/settings.json", Shape::Zed),
    ("LM Studio", ".lmstudio/mcp.json", Shape::McpServers),
];

/// Other apps' files in a project folder (the files jcode itself reads are a project's own servers).
const PROJECT_APPS: &[(&str, &str, Shape)] = &[("Cursor", ".cursor/mcp.json", Shape::McpServers), ("VS Code", ".vscode/mcp.json", Shape::Servers)];

/// The apps [`scan`] looks for, for the page's footer.
pub fn scanned_apps() -> Vec<&'static str> {
    let mut v: Vec<&str> = APPS.iter().map(|(a, _, _)| *a).collect();
    v.dedup();
    v
}

/// Reads the MCP settings of other apps found on this machine, and other apps' files in the open
/// project. Read only; secrets stay in memory, masked when shown.
pub fn scan(home: &Path, project: Option<&Path>) -> Vec<Found> {
    let mut out = vec![];
    for (app, rel, shape) in APPS {
        scan_file(&mut out, app, &home.join(rel), *shape);
    }
    if let Some(p) = project {
        for (app, rel, shape) in PROJECT_APPS {
            let before = out.len();
            scan_file(&mut out, app, &p.join(rel), *shape);
            for f in &mut out[before..] {
                f.scope = Some(format!("this project, {rel}"));
            }
        }
    }
    out
}

fn scan_file(out: &mut Vec<Found>, app: &'static str, path: &Path, shape: Shape) {
    let text = match read_capped(path) {
        Ok(Some(t)) => t,
        Ok(None) => return,
        Err(e) => {
            out.push(Found { app, file: path.to_path_buf(), scope: None, servers: vec![], error: Some(e.message) });
            return;
        }
    };
    let found = |servers: Vec<FoundServer>, scope: Option<String>| Found { app, file: path.to_path_buf(), scope, servers, error: None };
    if let Shape::Codex = shape {
        match codex_servers(&text) {
            Ok(s) if !s.is_empty() => out.push(found(s, None)),
            Ok(_) => {}
            Err(e) => out.push(Found { app, file: path.to_path_buf(), scope: None, servers: vec![], error: Some(e) }),
        }
        return;
    }
    let v: Value = match serde_json::from_str(&strip_jsonc(&text)) {
        Ok(v) => v,
        Err(e) => {
            out.push(Found { app, file: path.to_path_buf(), scope: None, servers: vec![], error: Some(format!("doesn't parse: {}", plain_json_error(&e))) });
            return;
        }
    };
    match shape {
        Shape::McpServers => push_some(out, found(entries(&v["mcpServers"], claude_entry), None)),
        Shape::Servers => push_some(out, found(entries(&v["servers"], vscode_entry), None)),
        Shape::VsSettings => push_some(out, found(entries(&v["mcp"]["servers"], vscode_entry), None)),
        Shape::Gemini => push_some(out, found(entries(&v["mcpServers"], gemini_entry), None)),
        Shape::OpenCode => push_some(out, found(entries(&v["mcp"], opencode_entry), None)),
        Shape::Zed => push_some(out, found(entries(&v["context_servers"], zed_entry), None)),
        Shape::ClaudeJson => {
            push_some(out, found(entries(&v["mcpServers"], claude_entry), None));
            if let Some(projects) = v["projects"].as_object() {
                for (dir, p) in projects {
                    push_some(out, found(entries(&p["mcpServers"], claude_entry), Some(crate::store::tilde(dir))));
                }
            }
        }
        Shape::Codex => {}
    }
}

fn push_some(out: &mut Vec<Found>, f: Found) {
    if !f.servers.is_empty() {
        out.push(f);
    }
}

fn entries(v: &Value, read: fn(&str, &Value) -> Option<Server>) -> Vec<FoundServer> {
    let Some(m) = v.as_object() else { return vec![] };
    m.iter()
        .filter_map(|(name, e)| read(name, e))
        .map(|server| {
            let mut notes: Vec<String> = server.env_refs().iter().map(|r| format!("uses ${{{r}}}, which the agent doesn't get: put the value in its environment after adding it")).collect();
            if server.to_json().to_string().contains("${input:") {
                notes.push("has a VS Code input variable (${input:…}): fill in the value after adding it".into());
            }
            if server.extra.contains_key("envFile") {
                notes.push("reads an env file, which LocalLM doesn't: add the values to its environment".into());
            }
            FoundServer { server, notes }
        })
        .collect()
}

fn claude_entry(name: &str, e: &Value) -> Option<Server> {
    Server::from_json(name, e).ok()
}

fn vscode_entry(name: &str, e: &Value) -> Option<Server> {
    Server::from_json(name, e).ok()
}

fn gemini_entry(name: &str, e: &Value) -> Option<Server> {
    let mut e = e.clone();
    if let Some(o) = e.as_object_mut() {
        if let Some(u) = o.remove("httpUrl") {
            o.insert("url".into(), u);
            o.insert("type".into(), json!("http"));
        } else if o.contains_key("url") && !o.contains_key("type") && !o.contains_key("command") {
            o.insert("type".into(), json!("sse"));
        }
    }
    Server::from_json(name, &e).ok()
}

fn opencode_entry(name: &str, e: &Value) -> Option<Server> {
    let o = e.as_object()?;
    let mut s = match o.get("type").and_then(Value::as_str) {
        Some("remote") => Server { name: name.into(), kind: Kind::Http, url: o.get("url")?.as_str()?.to_string(), headers: string_map(o.get("headers"), "headers").ok()?, ..Server::default() },
        _ => {
            let cmd = strings(o.get("command"), "command").ok()?;
            let (first, rest) = cmd.split_first()?;
            Server { name: name.into(), command: first.clone(), args: rest.to_vec(), env: string_map(o.get("environment"), "environment").ok()?, ..Server::default() }
        }
    };
    s.disabled = o.get("enabled").and_then(Value::as_bool) == Some(false);
    Some(s)
}

fn zed_entry(name: &str, e: &Value) -> Option<Server> {
    let o = e.as_object()?;
    if let Some(u) = o.get("url").and_then(Value::as_str) {
        return Some(Server { name: name.into(), kind: Kind::Http, url: u.into(), headers: string_map(o.get("headers"), "headers").ok()?, ..Server::default() });
    }
    // older Zed: "command": {"path", "args", "env"}; newer: "command", "args", "env" side by side
    let (cmd, args, env) = match o.get("command") {
        Some(Value::Object(c)) => (c.get("path")?.as_str()?.to_string(), strings(c.get("args"), "args").ok()?, string_map(c.get("env"), "env").ok()?),
        Some(Value::String(c)) => (c.clone(), strings(o.get("args"), "args").ok()?, string_map(o.get("env"), "env").ok()?),
        _ => return None,
    };
    Some(Server { name: name.into(), command: cmd, args, env, ..Server::default() })
}

fn codex_servers(text: &str) -> Result<Vec<FoundServer>, String> {
    let v: toml::Value = toml::from_str(text).map_err(|e| format!("doesn't parse: {}", e.message()))?;
    let Some(t) = v.get("mcp_servers").and_then(toml::Value::as_table) else { return Ok(vec![]) };
    let mut out = vec![];
    for (name, e) in t {
        let j = serde_json::to_value(e).map_err(|e| e.to_string())?;
        let mut j = j;
        if let Some(o) = j.as_object_mut() {
            if o.get("enabled").and_then(Value::as_bool) == Some(false) {
                o.insert("disabled".into(), json!(true));
            }
            // Codex names the variable holding a bearer token instead of the token
            if let Some(var) = o.remove("bearer_token_env_var").and_then(|v| v.as_str().map(str::to_string)) {
                o.insert("headers".into(), json!({ "Authorization": format!("Bearer ${{{var}}}") }));
            }
        }
        if let Some(s) = claude_entry(name, &j) {
            out.push(s);
        }
    }
    let wrapped: Map<String, Value> = out.iter().map(|s| (s.name.clone(), s.to_json())).collect();
    Ok(entries(&Value::Object(wrapped), claude_entry))
}

/// The server as it will be added to the user's list, under a free name.
pub fn copy_found(f: &FoundServer, list: &UserList) -> Server {
    let mut s = f.server.clone();
    s.name = free_name(&s.name, &|n| list.has(n));
    s.disabled = false;
    s
}

/// The server is already on the user's list (same command and arguments, or same URL).
pub fn already_added(f: &FoundServer, list: &UserList) -> bool {
    list.servers.iter().any(|s| same(s, &f.server))
}

fn same(a: &Server, b: &Server) -> bool {
    a.kind() == b.kind() && a.command == b.command && a.args == b.args && a.url == b.url
}

/// What can be added of `found`, each server once however many apps or folders have it: where it is
/// (its place in `found`, and in that one's servers).
pub fn to_offer(found: &[&Found], list: &UserList) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = vec![];
    for (i, f) in found.iter().enumerate() {
        for (j, s) in f.servers.iter().enumerate() {
            if s.server.problem().is_none() && !already_added(s, list) && !out.iter().any(|&(a, b)| same(&found[a].servers[b].server, &s.server)) {
                out.push((i, j));
            }
        }
    }
    out
}

// ======================================================================= the official MCP Registry

pub const REGISTRY: &str = "https://registry.modelcontextprotocol.io/v0.1/servers";

/// A server listed in the registry.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// e.g. `io.github.someone/server`.
    pub name: String,
    pub title: String,
    pub description: String,
    pub version: String,
    pub repository: Option<String>,
    /// Ways to run it: its packages, then its remote endpoints.
    pub ways: Vec<Way>,
}

/// One way to run a registry server.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    Package {
        /// npm, pypi, oci, nuget, mcpb…
        registry: String,
        identifier: String,
        version: String,
        /// The program that runs it, e.g. npx, uvx, docker.
        runtime: String,
        /// stdio, or a local web server (streamable-http / sse with a `{port}` URL).
        transport: String,
        env: Vec<Field>,
        args: Vec<Arg>,
        runtime_args: Vec<Arg>,
    },
    Remote { kind: Kind, url: String, headers: Vec<Field> },
}

/// An environment variable or header to fill in.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Field {
    pub name: String,
    pub description: String,
    pub required: bool,
    pub secret: bool,
    pub default: Option<String>,
}

/// A command-line argument from the registry.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Arg {
    /// `--name value` when set, else a positional value.
    pub name: Option<String>,
    pub value: Option<String>,
    pub description: String,
    pub required: bool,
    pub secret: bool,
}

impl Arg {
    /// It needs a value from the user.
    pub fn asks(&self) -> bool {
        self.value.as_deref().is_none_or(str::is_empty) && (self.required || self.name.is_none())
    }
    pub fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| if self.description.is_empty() { "argument".into() } else { self.description.clone() })
    }
}

fn s_of(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

fn field(v: &Value) -> Field {
    Field { name: s_of(v, "name"), description: s_of(v, "description"), required: v["isRequired"].as_bool().unwrap_or(false), secret: v["isSecret"].as_bool().unwrap_or(false), default: v["default"].as_str().map(str::to_string) }
}

fn arg(v: &Value) -> Arg {
    let named = v["type"].as_str() == Some("named");
    Arg {
        name: named.then(|| s_of(v, "name")).filter(|n| !n.is_empty()),
        value: v["value"].as_str().or_else(|| v["default"].as_str()).map(str::to_string),
        description: s_of(v, "description"),
        required: v["isRequired"].as_bool().unwrap_or(false),
        secret: v["isSecret"].as_bool().unwrap_or(false),
    }
}

/// A page of search results, and the cursor of the next page.
pub fn parse_page(v: &Value) -> (Vec<Entry>, Option<String>) {
    let mut out = vec![];
    for e in v["servers"].as_array().into_iter().flatten() {
        let s = if e.get("server").is_some() { &e["server"] } else { e };
        let mut ways = vec![];
        for p in s["packages"].as_array().into_iter().flatten() {
            let registry = s_of(p, "registryType");
            let runtime = match p["runtimeHint"].as_str() {
                Some(h) if !h.is_empty() => h.to_string(),
                _ => match registry.as_str() {
                    "npm" => "npx",
                    "pypi" => "uvx",
                    "oci" => "docker",
                    "nuget" => "dnx",
                    _ => "",
                }
                .to_string(),
            };
            ways.push(Way::Package {
                identifier: s_of(p, "identifier"),
                version: s_of(p, "version"),
                runtime,
                transport: p["transport"]["type"].as_str().unwrap_or("stdio").to_string(),
                env: p["environmentVariables"].as_array().into_iter().flatten().map(field).collect(),
                args: p["packageArguments"].as_array().into_iter().flatten().map(arg).collect(),
                runtime_args: p["runtimeArguments"].as_array().into_iter().flatten().map(arg).collect(),
                registry,
            });
        }
        for r in s["remotes"].as_array().into_iter().flatten() {
            let kind = if r["type"].as_str() == Some("sse") { Kind::Sse } else { Kind::Http };
            ways.push(Way::Remote { kind, url: s_of(r, "url"), headers: r["headers"].as_array().into_iter().flatten().map(field).collect() });
        }
        out.push(Entry {
            name: s_of(s, "name"),
            title: s_of(s, "title"),
            description: s_of(s, "description"),
            version: s_of(s, "version"),
            repository: s["repository"]["url"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string),
            ways,
        });
    }
    let next = v["metadata"]["nextCursor"].as_str().filter(|c| !c.is_empty()).map(str::to_string);
    (out, next)
}

/// Searches the registry (blocking: run it on a thread). Only the search text is sent.
pub fn search(query: &str, cursor: Option<&str>) -> Result<(Vec<Entry>, Option<String>), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let mut req = agent.get(REGISTRY).query("version", "latest").query("limit", "30");
    if !query.trim().is_empty() {
        req = req.query("search", query.trim());
    }
    if let Some(c) = cursor {
        req = req.query("cursor", c);
    }
    let mut resp = req.call().map_err(|e| format!("The MCP Registry couldn't be reached ({e})."))?;
    let text = resp.body_mut().with_config().limit(8 << 20).read_to_string().map_err(|e| format!("The MCP Registry's answer couldn't be read ({e})."))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("The MCP Registry's answer couldn't be read ({e})."))?;
    Ok(parse_page(&v))
}

impl Way {
    /// A short label: "npm · npx", "PyPI · uvx", "Docker", "Remote".
    pub fn label(&self) -> String {
        match self {
            Way::Package { registry, runtime, .. } => match registry.as_str() {
                "npm" => format!("npm · {runtime}"),
                "pypi" => format!("PyPI · {runtime}"),
                "oci" => "Docker".into(),
                "nuget" => ".NET".into(),
                other => format!("{other} · {runtime}"),
            },
            Way::Remote { .. } => "Remote".into(),
        }
    }

    /// Why LLM Panel can't add it this way yet, if it can't.
    pub fn unsupported(&self) -> Option<String> {
        match self {
            Way::Package { transport, .. } if transport != "stdio" => Some("It runs as a local web server, which LocalLM doesn't set up yet.".into()),
            Way::Package { registry, .. } if registry == "nuget" => Some(".NET packages (dnx) aren't supported yet.".into()),
            Way::Package { runtime, .. } if !["npx", "uvx", "docker"].contains(&runtime.as_str()) => Some(format!("It needs {runtime}, which LocalLM doesn't run yet.")),
            Way::Remote { url, .. } if url.contains('{') => Some("Its address has parts to fill in, which LocalLM doesn't support yet.".into()),
            _ => None,
        }
    }

    /// The program it needs on this machine (`npx`, `uvx`, `docker`), if any.
    pub fn program(&self) -> Option<&str> {
        match self {
            Way::Package { runtime, .. } => Some(runtime.as_str()),
            Way::Remote { .. } => None,
        }
    }

    /// The values the user must fill in: env vars or headers, then arguments.
    pub fn fields(&self) -> (Vec<Field>, Vec<Arg>) {
        match self {
            Way::Package { env, args, .. } => (env.clone(), args.iter().filter(|a| a.asks()).cloned().collect()),
            Way::Remote { headers, .. } => (headers.clone(), vec![]),
        }
    }

    /// The server this way builds, with `values` (by field or argument label) filled in. Empty
    /// optional values are left out; a missing required one is an error.
    pub fn to_server(&self, name: &str, values: &BTreeMap<String, String>) -> Result<Server, String> {
        let get = |k: &str| values.get(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let fill = |fields: &[Field]| -> Result<BTreeMap<String, String>, String> {
            let mut m = BTreeMap::new();
            for f in fields {
                match get(&f.name).or_else(|| f.default.clone()) {
                    Some(v) => {
                        m.insert(f.name.clone(), v);
                    }
                    None if f.required => return Err(format!("{} is needed.", f.name)),
                    None => {}
                }
            }
            Ok(m)
        };
        if let Some(why) = self.unsupported() {
            return Err(why);
        }
        match self {
            Way::Remote { kind, url, headers } => Ok(Server { name: name.into(), kind: *kind, url: url.clone(), headers: fill(headers)?, ..Server::default() }),
            Way::Package { registry, identifier, version, runtime, env, args, runtime_args, .. } => {
                let env = fill(env)?;
                let mut words: Vec<String> = vec![];
                let push_args = |words: &mut Vec<String>, list: &[Arg]| -> Result<(), String> {
                    for a in list {
                        let v = match a.value.clone().filter(|v| !v.is_empty()) {
                            Some(v) => Some(v),
                            None => get(&a.label()),
                        };
                        match (&a.name, v) {
                            (Some(n), Some(v)) => {
                                words.push(if n.starts_with('-') { n.clone() } else { format!("--{n}") });
                                words.push(v);
                            }
                            (None, Some(v)) => words.push(v),
                            (_, None) if a.required => return Err(format!("{} is needed.", a.label())),
                            _ => {}
                        }
                    }
                    Ok(())
                };
                push_args(&mut words, runtime_args)?;
                match registry.as_str() {
                    "npm" => {
                        if !words.iter().any(|w| w == "-y" || w == "--yes") {
                            words.insert(0, "-y".into());
                        }
                        words.push(if version.is_empty() { identifier.clone() } else { format!("{identifier}@{version}") });
                    }
                    "pypi" => words.push(if version.is_empty() { identifier.clone() } else { format!("{identifier}=={version}") }),
                    "oci" => {
                        let mut pre = vec!["run".to_string(), "-i".into(), "--rm".into()];
                        for k in env.keys() {
                            pre.push("-e".into());
                            pre.push(k.clone());
                        }
                        pre.append(&mut words);
                        words = pre;
                        let tagged = identifier.rsplit('/').next().is_some_and(|last| last.contains(':') || last.contains('@'));
                        words.push(if tagged || version.is_empty() { identifier.clone() } else { format!("{identifier}:{version}") });
                    }
                    _ => words.push(identifier.clone()),
                }
                push_args(&mut words, args)?;
                Ok(Server { name: name.into(), command: runtime.clone(), args: words, env, ..Server::default() })
            }
        }
    }
}

/// A short name for a registry server: the part after the slash, e.g. `filesystem-mcp`.
pub fn short_name(entry: &Entry) -> String {
    let n = entry.name.rsplit('/').next().unwrap_or(&entry.name);
    let n = n.strip_prefix("mcp-server-").or_else(|| n.strip_suffix("-mcp-server")).unwrap_or(n);
    if n.is_empty() { "server".into() } else { n.to_string() }
}

/// The program is on `PATH` (or the path given exists).
pub fn have_program(p: &str) -> bool {
    if platform::WINDOWS {
        // (`npx` is `npx.cmd` there: PATHEXT decides)
        return if p.contains(['/', '\\']) { Path::new(p).is_file() } else { platform::sys::which(p).is_some() };
    }
    if p.contains('/') {
        return Path::new(p).is_file();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    std::env::split_paths(&path).chain(home.map(|h| h.join(".local/bin"))).any(|d| d.join(p).is_file())
}

// ======================================================================= Check

/// What a Check found.
#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    pub ok: bool,
    /// The server's name and version, as it says.
    pub server: Option<String>,
    pub tools: Vec<String>,
    /// Why it failed, plainly.
    pub message: String,
}

/// How long a Check may take: an `npx` server may download its package the first time.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(120);

/// Connects to `server` once with `jcode mcp test`, in a private, empty jcode home and folder, and
/// disconnects. Its processes carry `owner` (LLM Panel's owner tag), lead a group of their own and
/// are killed when it ends or `cancel` is set. Blocking: run it on a thread.
pub fn check(jcode: &Path, server: &Server, owner: (&str, &str), cancel: &std::sync::atomic::AtomicBool) -> Checked {
    let failed = |m: String| Checked { ok: false, server: None, tools: vec![], message: m };
    if let Some(p) = server.problem() {
        return failed(p);
    }
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join(format!("llm-panel-mcp-check-{}-{}", std::process::id(), fastrand::u32(..)));
    let (home, empty) = (dir.join("home"), dir.join("folder"));
    if let Err(e) = std::fs::create_dir_all(&home).and_then(|_| std::fs::create_dir_all(&empty)) {
        return failed(format!("Couldn't make a folder for the check: {e}"));
    }
    let list = UserList { servers: vec![Server { disabled: false, ..server.clone() }], ..UserList::default() };
    let given = for_jcode(&list, &[]);
    let Some(name) = given.names.keys().next().cloned() else { return failed("Nothing to check.".into()) };
    let r = (|| -> Checked {
        if let Err(e) = write_given(&home, &given) {
            return failed(e);
        }
        let _ = std::fs::write(home.join("no_telemetry"), "1");
        let mut cmd = platform::command(jcode);
        cmd.args(["--no-update", "mcp", "test", &name])
            .env_clear()
            .envs(crate::jcode::kept_env())
            .env("JCODE_HOME", &home)
            .env("JCODE_RUNTIME_DIR", &dir)
            .env("JCODE_NO_AUTO_UPDATE", "1")
            .env("JCODE_NO_TELEMETRY", "1")
            .env("DO_NOT_TRACK", "1")
            .env("JCODE_DISABLE_CLAUDE_MCP", "1")
            .env("JCODE_DISABLE_PROJECT_MCP", "1")
            .env(owner.0, owner.1)
            .current_dir(&empty)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match platform::proc::spawn_group(&mut cmd) {
            Ok(c) => c,
            Err(e) => return failed(format!("jcode couldn't start: {e}")),
        };
        let pgid = child.id() as i32;
        let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
        let t_out = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(o) = out.as_mut() {
                let _ = o.take(1 << 20).read_to_string(&mut s);
            }
            s
        });
        let t_err = std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(e) = err.as_mut() {
                let _ = e.take(1 << 20).read_to_string(&mut s);
            }
            s
        });
        let t0 = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) if t0.elapsed() > CHECK_TIMEOUT || cancel.load(std::sync::atomic::Ordering::Relaxed) => break None,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break None,
            }
        };
        // whatever it started goes with it
        platform::proc::signal_group(pgid, Sig::Term);
        std::thread::sleep(Duration::from_millis(100));
        platform::proc::signal_group(pgid, Sig::Kill);
        let _ = child.wait();
        let (stdout, stderr) = (t_out.join().unwrap_or_default(), t_err.join().unwrap_or_default());
        match status {
            None if cancel.load(std::sync::atomic::Ordering::Relaxed) => failed("Stopped.".into()),
            None => failed(format!("No answer within {} seconds.", CHECK_TIMEOUT.as_secs())),
            Some(st) => read_check(st.success(), &stdout, &stderr),
        }
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

// ======================================================================= Probe

/// The protocol version a probe asks for (a server may answer with its own).
const PROBE_PROTOCOL: &str = "2025-06-18";
/// The most `tools/list` pages a probe reads.
const PROBE_PAGES: usize = 20;

/// Connects to `server` once by itself, with no coding agent: starts a program server (in a group
/// of its own, in an empty folder, with the basic environment the agent's servers get plus the
/// server's own `env`, carrying `owner`) or reaches a remote one, sends `initialize`, then
/// `tools/list`, and stops it with everything it started. The same results and messages as
/// [`check`] gave through jcode. Gives up after [`CHECK_TIMEOUT`] or when `cancel` is set.
/// Blocking: run it on a thread.
pub fn probe(server: &Server, owner: (&str, &str), cancel: &std::sync::atomic::AtomicBool) -> Checked {
    probe_within(server, owner, cancel, CHECK_TIMEOUT)
}

/// [`probe`] with its own time limit.
pub fn probe_within(server: &Server, owner: (&str, &str), cancel: &std::sync::atomic::AtomicBool, limit: Duration) -> Checked {
    if let Some(p) = server.problem() {
        return Checked { ok: false, server: None, tools: vec![], message: p };
    }
    let deadline = Instant::now() + limit;
    let r = match server.kind() {
        Kind::Stdio => probe_stdio(server, owner, cancel, deadline),
        Kind::Http => probe_http(server, cancel, deadline),
        Kind::Sse => probe_sse(server, cancel, deadline),
    };
    match r {
        Ok((name, tools)) => Checked { ok: true, server: name, tools, message: String::new() },
        Err(Stop::Cancelled) => Checked { ok: false, server: None, tools: vec![], message: "Stopped.".into() },
        Err(Stop::Late) => Checked { ok: false, server: None, tools: vec![], message: format!("No answer within {} seconds.", limit.as_secs().max(1)) },
        Err(Stop::Failed(m)) => Checked { ok: false, server: None, tools: vec![], message: m },
    }
}

/// Why a probe ended without the tools.
#[derive(Debug)]
enum Stop {
    Cancelled,
    Late,
    Failed(String),
}

/// `${VAR}` and `${VAR:-default}` filled in as the agent's servers get them
/// (`dsh::mcp::expand`, from the basic environment LLM Panel keeps; an unknown name is empty).
fn filled(s: &str) -> Result<String, Stop> {
    crate::dsh::mcp::expand(s, &|k| crate::jcode::kept_env().find(|(n, _)| *n == k).map(|(_, v)| v.to_string_lossy().into_owned())).map_err(|e| Stop::Failed(format!("It can't start: {e}.")))
}

/// The JSON-RPC messages of a probe: `initialize`, then (after `notifications/initialized`)
/// `tools/list` with a cursor.
fn rpc_initialize() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": PROBE_PROTOCOL, "capabilities": {},
        "clientInfo": {"name": "llm-panel", "version": env!("CARGO_PKG_VERSION")}}})
}

fn rpc_initialized() -> Value {
    json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
}

fn rpc_tools(id: u64, cursor: Option<&str>) -> Value {
    match cursor {
        Some(c) => json!({"jsonrpc": "2.0", "id": id, "method": "tools/list", "params": {"cursor": c}}),
        None => json!({"jsonrpc": "2.0", "id": id, "method": "tools/list"}),
    }
}

/// The result of an answer, or what its error says.
fn rpc_result(v: &Value, what: &str) -> Result<Value, Stop> {
    if let Some(e) = v.get("error") {
        let m = e.get("message").and_then(Value::as_str).unwrap_or("an error");
        return Err(Stop::Failed(format!("The server refused {what}: {m}")));
    }
    v.get("result").cloned().ok_or_else(|| Stop::Failed(format!("The server's answer to {what} had no result.")))
}

/// "name version" from `initialize`'s result.
fn server_info(result: &Value) -> Option<String> {
    let info = result.get("serverInfo")?;
    let name = info.get("name").and_then(Value::as_str).unwrap_or_default().trim();
    let version = info.get("version").and_then(Value::as_str).unwrap_or_default().trim();
    let both = format!("{name} {version}");
    let both = both.trim();
    (!both.is_empty()).then(|| both.to_string())
}

/// One page of `tools/list`: the names, and the next page's cursor.
fn tool_page(result: &Value) -> (Vec<String>, Option<String>) {
    let names = result.get("tools").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.get("name").and_then(Value::as_str).map(str::to_string)).collect()).unwrap_or_default();
    let next = result.get("nextCursor").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string);
    (names, next)
}

/// A way to a server: send a request and wait for its answer, or send a notification.
trait Link {
    fn ask(&mut self, request: Value) -> Result<Value, Stop>;
    fn tell(&mut self, note: Value) -> Result<(), Stop>;
}

/// The whole talk: `initialize`, `notifications/initialized`, then `tools/list` page by page.
fn probe_talk(link: &mut dyn Link) -> Result<(Option<String>, Vec<String>), Stop> {
    let init = rpc_result(&link.ask(rpc_initialize())?, "initialize")?;
    let name = server_info(&init);
    link.tell(rpc_initialized())?;
    let mut tools = vec![];
    let mut cursor: Option<String> = None;
    for page in 0..PROBE_PAGES {
        let r = rpc_result(&link.ask(rpc_tools(2 + page as u64, cursor.as_deref()))?, "tools/list")?;
        let (names, next) = tool_page(&r);
        tools.extend(names);
        match next {
            Some(c) if Some(&c) != cursor.as_ref() => cursor = Some(c),
            _ => break,
        }
    }
    Ok((name, tools))
}

/// The id of a request.
fn rpc_id(v: &Value) -> u64 {
    v.get("id").and_then(Value::as_u64).unwrap_or(0)
}

/// The answer to request `id` (not a request of the server's own with the same id).
fn answers(v: &Value, id: u64) -> bool {
    v.get("id").and_then(Value::as_u64) == Some(id) && v.get("method").is_none()
}

fn probe_stdio(server: &Server, owner: (&str, &str), cancel: &std::sync::atomic::AtomicBool, deadline: Instant) -> Result<(Option<String>, Vec<String>), Stop> {
    use std::io::BufRead;
    use std::sync::mpsc;
    let command = filled(&server.command)?;
    let args = server.args.iter().map(|a| filled(a)).collect::<Result<Vec<_>, _>>()?;
    let env = server.env.iter().map(|(k, v)| Ok((k.clone(), filled(v)?))).collect::<Result<BTreeMap<_, _>, Stop>>()?;
    // a bare name is looked for on PATH, as jcode does (on Windows that finds `npx.cmd`)
    let program = if platform::WINDOWS && !command.contains(['/', '\\']) { platform::sys::which(&command).unwrap_or_else(|| PathBuf::from(&command)) } else { PathBuf::from(&command) };
    let shown = Path::new(&command).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| command.clone());
    let base_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base_dir.join(format!("llm-panel-mcp-probe-{}-{}", std::process::id(), fastrand::u32(..)));
    std::fs::create_dir_all(&dir).map_err(|e| Stop::Failed(format!("Couldn't make a folder for the check: {e}")))?;
    let mut cmd = platform::command(&program);
    cmd.args(&args)
        .env_clear()
        .envs(crate::jcode::kept_env())
        .envs(env.iter())
        .env(owner.0, owner.1)
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match platform::proc::spawn_group(&mut cmd) {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(Stop::Failed(if e.kind() == std::io::ErrorKind::NotFound { format!("{shown} isn't installed (it isn't on PATH).") } else { format!("{shown} couldn't start: {e}") }));
        }
    };
    let pgid = child.id() as i32;
    let stdin = child.stdin.take();
    // its answers, a line each; its errors, the last 64 KiB (the threads end when the pipes close,
    // never waited for: something it left could hold them open)
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(o) = child.stdout.take() {
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(o.take(16 << 20)).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let said = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    if let Some(mut e) = child.stderr.take() {
        let said = said.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = e.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut s = said.lock().unwrap_or_else(|p| p.into_inner());
                s.push_str(&String::from_utf8_lossy(&buf[..n]));
                if s.len() > 64 << 10 {
                    let cut = s.len() - (32 << 10);
                    let cut = (cut..s.len()).find(|&i| s.is_char_boundary(i)).unwrap_or(s.len());
                    s.drain(..cut);
                }
            }
        });
    }
    // (the link closes its stdin when it goes)
    let r = probe_talk(&mut StdioLink { stdin, rx, child: &mut child, said, shown: &shown, cancel, deadline });
    // it and whatever it started go
    platform::proc::signal_group(pgid, Sig::Term);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(500) && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(20));
    }
    platform::proc::signal_group(pgid, Sig::Kill);
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// A program server's stdin and stdout, a JSON message a line.
struct StdioLink<'a> {
    stdin: Option<std::process::ChildStdin>,
    rx: std::sync::mpsc::Receiver<String>,
    child: &'a mut std::process::Child,
    /// What it said on stderr (the end of it).
    said: std::sync::Arc<std::sync::Mutex<String>>,
    shown: &'a str,
    cancel: &'a std::sync::atomic::AtomicBool,
    deadline: Instant,
}

impl StdioLink<'_> {
    /// Why it ended, from its exit code and the last thing it said on stderr.
    fn ended(&mut self) -> Stop {
        let t0 = Instant::now();
        let mut code = None;
        while t0.elapsed() < Duration::from_millis(300) {
            code = self.child.try_wait().ok().flatten();
            if code.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // (its last words may still be on their way here)
        while t0.elapsed() < Duration::from_millis(300) && self.said.lock().unwrap_or_else(|p| p.into_inner()).trim().is_empty() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let said = self.said.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let last = said.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default().to_string();
        let how = match code.and_then(|c| c.code()) {
            Some(c) => format!("{} exited with code {c}", self.shown),
            None => format!("{} stopped before it answered", self.shown),
        };
        Stop::Failed(if last.is_empty() { format!("{how}.") } else { format!("{how}: {}", crate::setup::tail(&last, 300)) })
    }

    fn send(&mut self, v: &Value) -> Result<(), Stop> {
        let line = format!("{v}\n");
        let sent = match self.stdin.as_mut() {
            Some(w) => w.write_all(line.as_bytes()).and_then(|_| w.flush()).is_ok(),
            None => false,
        };
        if sent { Ok(()) } else { Err(self.ended()) }
    }
}

impl Link for StdioLink<'_> {
    fn ask(&mut self, request: Value) -> Result<Value, Stop> {
        use std::sync::mpsc::RecvTimeoutError;
        let id = rpc_id(&request);
        self.send(&request)?;
        loop {
            if self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            if Instant::now() > self.deadline {
                return Err(Stop::Late);
            }
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                // (a line that isn't JSON is the server's own chatter on stdout)
                Ok(line) => match serde_json::from_str::<Value>(line.trim()) {
                    Ok(v) if answers(&v, id) => return Ok(v),
                    _ => {}
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(self.ended()),
            }
        }
    }

    fn tell(&mut self, note: Value) -> Result<(), Stop> {
        self.send(&note)
    }
}

/// An agent for a remote probe, within its time, that reads an error status as an answer.
fn probe_agent(deadline: Instant) -> ureq::Agent {
    let left = deadline.saturating_duration_since(Instant::now()).max(Duration::from_secs(1));
    ureq::Agent::config_builder().timeout_global(Some(left)).http_status_as_error(false).build().into()
}

/// What a failed request says, plainly.
fn http_failed(e: ureq::Error) -> Stop {
    match e {
        ureq::Error::Timeout(_) => Stop::Late,
        e => Stop::Failed(format!("The server couldn't be reached ({e}).")),
    }
}

fn http_status(status: u16) -> Stop {
    Stop::Failed(match status {
        401 | 403 => format!("The server said no (HTTP {status}): it wants a key or a sign-in."),
        404 => "Nothing answers at that address (HTTP 404).".into(),
        s => format!("The server answered HTTP {s}."),
    })
}

/// The JSON-RPC message with `id` in a Streamable HTTP answer: plain JSON, or an event stream.
fn http_answer(body: &str, event_stream: bool, id: u64) -> Option<Value> {
    let pick = |v: Value| -> Option<Value> {
        match v {
            Value::Array(a) => a.into_iter().find(|m| m.get("id").and_then(Value::as_u64) == Some(id)),
            v if v.get("id").and_then(Value::as_u64) == Some(id) => Some(v),
            _ => None,
        }
    };
    if !event_stream {
        return serde_json::from_str(body.trim()).ok().and_then(pick);
    }
    let mut data = String::new();
    for line in body.lines().chain(std::iter::once("")) {
        if let Some(d) = line.strip_prefix("data:") {
            data.push_str(d.strip_prefix(' ').unwrap_or(d));
            data.push('\n');
        } else if line.trim().is_empty() && !data.is_empty() {
            if let Some(v) = serde_json::from_str(data.trim()).ok().and_then(pick) {
                return Some(v);
            }
            data.clear();
        }
    }
    None
}

/// A remote server's address and headers, its `${VAR}`s filled in.
fn remote_target(server: &Server) -> Result<(String, Vec<(String, String)>), Stop> {
    Ok((filled(&server.url)?, server.headers.iter().map(|(k, v)| Ok((k.clone(), filled(v)?))).collect::<Result<_, Stop>>()?))
}

/// A server over MCP Streamable HTTP: a POST a message, the answer as JSON or an event stream.
struct HttpLink<'a> {
    agent: ureq::Agent,
    url: String,
    headers: Vec<(String, String)>,
    session: Option<String>,
    cancel: &'a std::sync::atomic::AtomicBool,
}

impl HttpLink<'_> {
    /// The answer's status, body, and whether it is an event stream.
    fn post(&mut self, v: &Value) -> Result<(u16, String, bool), Stop> {
        if self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        let mut req = self.agent.post(&self.url).header("Accept", "application/json, text/event-stream").header("Content-Type", "application/json").header("MCP-Protocol-Version", PROBE_PROTOCOL);
        for (k, val) in &self.headers {
            req = req.header(k.as_str(), val.as_str());
        }
        if let Some(s) = &self.session {
            req = req.header("Mcp-Session-Id", s.as_str());
        }
        let mut resp = req.send(v.to_string()).map_err(http_failed)?;
        if let Some(s) = resp.headers().get("mcp-session-id").and_then(|h| h.to_str().ok()) {
            self.session = Some(s.to_string());
        }
        let status = resp.status().as_u16();
        let stream = resp.headers().get("content-type").and_then(|h| h.to_str().ok()).is_some_and(|c| c.starts_with("text/event-stream"));
        let body = resp.body_mut().with_config().limit(8 << 20).read_to_string().unwrap_or_default();
        Ok((status, body, stream))
    }
}

impl Link for HttpLink<'_> {
    fn ask(&mut self, request: Value) -> Result<Value, Stop> {
        let id = rpc_id(&request);
        let (status, body, stream) = self.post(&request)?;
        if !(200..300).contains(&status) {
            return Err(http_status(status));
        }
        http_answer(&body, stream, id).ok_or_else(|| Stop::Failed("The server's answer couldn't be read as MCP.".into()))
    }

    fn tell(&mut self, note: Value) -> Result<(), Stop> {
        let (status, _, _) = self.post(&note)?;
        if (200..300).contains(&status) { Ok(()) } else { Err(http_status(status)) }
    }
}

fn probe_http(server: &Server, cancel: &std::sync::atomic::AtomicBool, deadline: Instant) -> Result<(Option<String>, Vec<String>), Stop> {
    let (url, headers) = remote_target(server)?;
    let mut link = HttpLink { agent: probe_agent(deadline), url, headers, session: None, cancel };
    let r = probe_talk(&mut link);
    // a session the server keeps is ended
    if let Some(s) = &link.session {
        let mut req = link.agent.delete(&link.url).header("Mcp-Session-Id", s.as_str());
        for (k, val) in &link.headers {
            req = req.header(k.as_str(), val.as_str());
        }
        let _ = req.call();
    }
    r
}

/// A server over the older HTTP + SSE transport: answers come on the event stream, messages go
/// by POST to the endpoint it names there.
struct SseLink<'a> {
    agent: ureq::Agent,
    endpoint: String,
    headers: Vec<(String, String)>,
    events: std::sync::mpsc::Receiver<(String, String)>,
    cancel: &'a std::sync::atomic::AtomicBool,
    deadline: Instant,
}

impl SseLink<'_> {
    /// The next event `want` takes, (name, data).
    fn next(&mut self, want: &dyn Fn(&str, &str) -> bool) -> Result<(String, String), Stop> {
        use std::sync::mpsc::RecvTimeoutError;
        loop {
            if self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            if Instant::now() > self.deadline {
                return Err(Stop::Late);
            }
            match self.events.recv_timeout(Duration::from_millis(50)) {
                Ok((e, d)) if want(&e, &d) => return Ok((e, d)),
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Stop::Failed("The server closed its event stream.".into())),
            }
        }
    }

    fn post(&mut self, v: &Value) -> Result<(), Stop> {
        let mut req = self.agent.post(&self.endpoint).header("Content-Type", "application/json");
        for (k, val) in &self.headers {
            req = req.header(k.as_str(), val.as_str());
        }
        let status = req.send(v.to_string()).map_err(http_failed)?.status().as_u16();
        if (200..300).contains(&status) { Ok(()) } else { Err(http_status(status)) }
    }
}

impl Link for SseLink<'_> {
    fn ask(&mut self, request: Value) -> Result<Value, Stop> {
        let id = rpc_id(&request);
        self.post(&request)?;
        let is_answer = |e: &str, d: &str| (e.is_empty() || e == "message") && serde_json::from_str::<Value>(d).is_ok_and(|m| answers(&m, id));
        let (_, d) = self.next(&is_answer)?;
        serde_json::from_str(&d).map_err(|_| Stop::Failed("The server's answer couldn't be read as MCP.".into()))
    }

    fn tell(&mut self, note: Value) -> Result<(), Stop> {
        self.post(&note)
    }
}

fn probe_sse(server: &Server, cancel: &std::sync::atomic::AtomicBool, deadline: Instant) -> Result<(Option<String>, Vec<String>), Stop> {
    use std::io::BufRead;
    let (url, headers) = remote_target(server)?;
    let agent = probe_agent(deadline);
    let mut req = agent.get(&url).header("Accept", "text/event-stream");
    for (k, val) in &headers {
        req = req.header(k.as_str(), val.as_str());
    }
    let resp = req.call().map_err(http_failed)?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(http_status(status));
    }
    // the stream's events, (name, data), from a thread of their own; it ends with the stream
    // (the agent's time limit, or the server closing it)
    let (tx, events) = std::sync::mpsc::channel::<(String, String)>();
    let body = resp.into_body();
    std::thread::spawn(move || {
        let reader = std::io::BufReader::new(body.into_reader().take(16 << 20));
        let (mut event, mut data) = (String::new(), String::new());
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if line.is_empty() {
                if !data.is_empty() && tx.send((std::mem::take(&mut event), std::mem::take(&mut data))).is_err() {
                    break;
                }
                event.clear();
            } else if let Some(e) = line.strip_prefix("event:") {
                event = e.trim().to_string();
            } else if let Some(d) = line.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(d.strip_prefix(' ').unwrap_or(d));
            }
        }
    });
    let mut link = SseLink { agent, endpoint: String::new(), headers, events, cancel, deadline };
    let (_, endpoint) = link.next(&|e, _| e == "endpoint")?;
    link.endpoint = join_url(&url, endpoint.trim()).ok_or_else(|| Stop::Failed("The server named an endpoint that can't be used.".into()))?;
    probe_talk(&mut link)
}

/// `rel` (an SSE server's endpoint: a full URL, an absolute path or a relative one) against `base`.
fn join_url(base: &str, rel: &str) -> Option<String> {
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return Some(rel.to_string());
    }
    let scheme_end = base.find("://")? + 3;
    let host_end = base[scheme_end..].find('/').map(|i| scheme_end + i).unwrap_or(base.len());
    if rel.starts_with('/') {
        return Some(format!("{}{rel}", &base[..host_end]));
    }
    let path = base[..base.find(['?', '#']).unwrap_or(base.len())].to_string();
    let dir = if path.len() > host_end { &path[..path.rfind('/').filter(|&i| i >= host_end).unwrap_or(host_end)] } else { &path[..] };
    Some(format!("{dir}/{rel}"))
}

/// Reads `jcode mcp test`'s output.
pub fn read_check(ok: bool, stdout: &str, stderr: &str) -> Checked {
    if ok {
        let server = stdout.lines().find_map(|l| l.strip_prefix("Server: ")).map(|s| s.trim().to_string());
        let mut tools = vec![];
        let mut in_tools = false;
        for l in stdout.lines() {
            if l.starts_with("Tools:") {
                in_tools = true;
            } else if in_tools && l.starts_with("  ") {
                tools.push(l.trim().to_string());
            } else if in_tools {
                break;
            }
        }
        return Checked { ok: true, server, tools, message: String::new() };
    }
    // "Error: …" then "Caused by:" and numbered causes: the causes say what went wrong
    let mut causes: Vec<String> = vec![];
    let mut first = String::new();
    let mut in_causes = false;
    for l in stderr.lines() {
        let t = l.trim();
        if let Some(e) = t.strip_prefix("Error: ") {
            first = e.to_string();
        } else if t == "Caused by:" {
            in_causes = true;
        } else if in_causes && !t.is_empty() {
            let t = t.split_once(": ").filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit())).map(|(_, r)| r).unwrap_or(t);
            causes.push(t.to_string());
        }
    }
    let message = if causes.is_empty() {
        if first.is_empty() { crate::setup::tail(stderr.trim(), 300) } else { first }
    } else {
        causes.join(": ")
    };
    Checked { ok: false, server: None, tools: vec![], message }
}

// ======================================================================= tests

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("llm-panel-mcp-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn entries_are_read_like_jcode_reads_them() {
        let s = Server::from_json("a", &json!({"command": "npx", "args": ["-y", "pkg"], "env": {"K": "v"}, "shared": true})).unwrap();
        // on Windows, `npx` is started as the `npx.cmd` found first on PATH; an `.exe` stays bare
        let d = std::env::temp_dir().join(format!("lpj-mcp-pathext-{}", std::process::id()));
        let (a, b) = (d.join("a"), d.join("b"));
        for (dir, f) in [(&a, "node.exe"), (&a, "npx.cmd"), (&b, "npx.exe"), (&b, "uvx.bat"), (&b, "tool.cmd")] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(f), "").unwrap();
        }
        let path = std::env::join_paths([&a, &b]).unwrap();
        let wc = |c: &str| windows_command(c, &path);
        assert_eq!((wc("npx"), wc("node"), wc("uvx"), wc("tool")), ("npx.cmd".into(), "node".into(), "uvx.bat".into(), "tool.cmd".into()));
        assert_eq!((wc("missing"), wc("npx.cmd"), wc(r"C:\x\npx"), wc("./npx")), ("missing".into(), "npx.cmd".into(), r"C:\x\npx".into(), "./npx".into()));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!((s.kind(), s.command.as_str(), s.args.len(), s.env["K"].as_str()), (Kind::Stdio, "npx", 2, "v"));
        assert_eq!(s.extra.get("shared"), Some(&json!(true)));
        assert_eq!(Server::from_json("b", &json!({"url": "https://x/mcp"})).unwrap().kind(), Kind::Http);
        assert_eq!(Server::from_json("c", &json!({"type": "sse", "url": "https://x/sse"})).unwrap().kind(), Kind::Sse);
        // an explicit type that isn't remote never becomes a remote connection
        assert_eq!(Server::from_json("d", &json!({"type": "stdio", "url": "https://x"})).unwrap().kind(), Kind::Stdio);
        assert!(Server::from_json("e", &json!({"command": "x", "args": [1]})).is_err());
        assert!(Server::from_json("f", &json!({"command": "x", "enabled": false})).unwrap().disabled);
        // round trip keeps what LLM Panel doesn't use
        let back = Server::from_json("a", &s.to_json()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn names_given_to_jcode_map_tools_back_to_one_server() {
        assert_eq!(safe_name("GitHub MCP"), "github_mcp");
        assert_eq!(safe_name("__x--y__"), "x_y");
        assert_eq!(safe_name("!!!"), "server");
        assert!(safe_name(&"a".repeat(80)).len() <= NAME_CAP);
        let mut user = UserList::default();
        user.put(None, Server::stdio("a", "x", &[]));
        user.put(None, Server::stdio("a b", "y", &[]));
        let proj = ProjectServer { server: Server::stdio("a", "z", &[]), file: ".mcp.json".into(), fingerprint: "f".into() };
        let g = for_jcode(&user, &[&proj]);
        assert_eq!(g.names.get("a"), Some(&Origin::User("a".into())));
        assert_eq!(g.names.get("a_b"), Some(&Origin::User("a b".into())));
        assert_eq!(g.names.get("a_project"), Some(&Origin::Project("a".into())));
        assert_eq!(g.json["mcpServers"]["a_project"]["command"], "z");
        assert_eq!(g.json["mcpServers"]["a"]["shared"], false);
        assert_eq!(tool_server("mcp__a_b__do_it", &g.names), Some(("a_b", "do_it")));
        assert_eq!(tool_server("mcp__a___private", &g.names), Some(("a", "_private")));
        assert_eq!(tool_server("mcp__a_project__t", &g.names), Some(("a_project", "t")));
        assert_eq!(tool_server("mcp__other__t", &g.names), None);
        // two names fit when one ends in `_`: the longer wins
        let two: BTreeMap<String, ()> = [("llm_panel".to_string(), ()), ("llm_panel_".to_string(), ())].into_iter().collect();
        assert_eq!(tool_server("mcp__llm_panel___x", &two), Some(("llm_panel_", "x")));
        assert_eq!(tool_server("mcp__llm_panel__x", &two), Some(("llm_panel", "x")));
        // the app's own server keeps its name, whatever a user's is called
        let mut user = UserList::default();
        user.put(None, Server::stdio("LLM Panel", "x", &[]));
        let proj = ProjectServer { server: Server::stdio("llm_panel", "z", &[]), file: ".mcp.json".into(), fingerprint: "f".into() };
        let mut g = for_jcode(&user, &[&proj]);
        assert_eq!(g.names.get("llm_panel_user"), Some(&Origin::User("LLM Panel".into())));
        assert_eq!(g.names.get("llm_panel_project"), Some(&Origin::Project("llm_panel".into())));
        let mut names = g.names.clone();
        add_panel(&mut g, &mut names, json!({"command": "llm-panel", "args": ["jcode-mcp"]}));
        assert_eq!(names.get(crate::plan::SERVER), Some(&Origin::Panel));
        assert_eq!(g.json["mcpServers"][crate::plan::SERVER]["args"][0], "jcode-mcp");
        // a project file jcode reads itself keeps the name its own: the gate judges it as the project's
        let mut names: BTreeMap<String, Origin> = [(crate::plan::SERVER.to_string(), Origin::Project("llm_panel".into()))].into_iter().collect();
        add_panel(&mut g, &mut names, json!({}));
        assert_eq!(names.get(crate::plan::SERVER), Some(&Origin::Project("llm_panel".into())));
        // jcode's own names, long ones included
        assert_eq!(dispatch_name("srv", "hiring.create-job"), "mcp__srv__hiring_create_job");
        let long = dispatch_name("srv", &"t".repeat(90));
        assert_eq!(long.len(), 64);
        assert!(long.starts_with("mcp__srv__ttt"));
    }

    #[test]
    fn secrets_are_masked_when_shown() {
        let args: Vec<String> = ["--token", "abc", "--api-key=xyz", "ghp_0123456789abcdefABCDEF", "-y", "@scope/server-filesystem", "/home/u/My Files"].iter().map(|s| s.to_string()).collect();
        let shown = command_line("npx", &args);
        assert!(!shown.contains("abc") && !shown.contains("xyz") && !shown.contains("ghp_"), "{shown}");
        assert!(shown.contains("@scope/server-filesystem") && shown.contains("'/home/u/My Files'"), "{shown}");
        assert_eq!(mask_url("https://user:pw@x.io/mcp?key=s3cret&v"), format!("https://{MASK}@x.io/mcp?key={MASK}&v"));
        let s = Server::from_json("g", &json!({"command": "x", "env": {"A": "1", "B": ""}, "args": ["${TOKEN}", "${input:pat}"]})).unwrap();
        assert_eq!(s.secrets(), 1);
        assert_eq!(s.env_refs(), vec!["TOKEN".to_string()]);
        // a path is no personal access token; a PAT is
        let args: Vec<String> = ["--db-path", "~/data/notes.db", "--gitlab-pat", "abc", "--paths=/x"].iter().map(|s| s.to_string()).collect();
        assert_eq!(command_line("uvx", &args), format!("uvx --db-path ~/data/notes.db --gitlab-pat {MASK} --paths=/x"));
    }

    #[test]
    fn the_user_list_round_trips_and_a_broken_file_is_never_saved_over() {
        let d = scratch("user");
        let p = d.join("mcp.json");
        assert_eq!(load_user_at(&p).unwrap().servers.len(), 0);
        std::fs::write(&p, r#"{"note": "mine", "mcpServers": {"b": {"command": "x", "custom": 1}, "bad": {"command": 5}, "a": {"url": "https://x/mcp", "disabled": true}}}"#).unwrap();
        let mut l = load_user_at(&p).unwrap();
        assert_eq!(l.servers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(l.broken.len(), 1);
        assert_eq!(l.on().count(), 1);
        l.put(None, Server::stdio("c", "y", &["--z"]));
        save_user_at(&p, &l).unwrap();
        let m = std::fs::metadata(&p).unwrap();
        assert!(platform::fs::private_to_me(&p, &m));
        if !platform::WINDOWS {
            assert_eq!(platform::fs::mode(&m) & 0o777, 0o600);
        }
        let again = load_user_at(&p).unwrap();
        assert_eq!(again.servers.len(), 3);
        assert_eq!(again.get("b").unwrap().extra.get("custom"), Some(&json!(1)));
        assert!(again.to_text().contains("\"note\": \"mine\"") && again.to_text().contains("\"bad\""));
        std::fs::write(&p, "{\n  \"mcpServers\": {\n    \"x\": {,}\n").unwrap();
        let e = load_user_at(&p).unwrap_err();
        assert_eq!((e.line, e.column > 0), (3, true));
        assert!(save_user_at(&p, &l).unwrap_err().contains("doesn't parse"));
        assert!(std::fs::read_to_string(&p).unwrap().contains("{,}"));
    }

    #[test]
    fn snippets_from_readmes_are_understood() {
        let one = from_snippet(r#"{"mcpServers": {"fs": {"command": "npx", "args": ["-y", "x"]}}}"#, "new").unwrap();
        assert_eq!(one[0].name, "fs");
        let bare = from_snippet(r#""fs": {"command": "npx"}, // a comment"#, "new").unwrap();
        assert_eq!(bare[0].name, "fs");
        let single = from_snippet(r#"{"command": "uvx", "args": ["pkg"],}"#, "pasted").unwrap();
        assert_eq!((single[0].name.as_str(), single[0].command.as_str()), ("pasted", "uvx"));
        assert!(from_snippet("nope", "x").is_err());
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn project_files_merge_with_jcodes_rules() {
        let d = scratch("proj");
        write(&d, ".jcode/mcp.json", r#"{"servers": {"one": {"command": "a"}, "keep": {"command": "prog"}}}"#);
        write(&d, ".mcp.json", r#"{"mcpServers": {"one": {"command": "b"}, "keep": {"url": "https://remote"}, "two": {"command": "c", "disabled": true}}}"#);
        write(&d, ".claude/mcp.json", "{ not json");
        let r = read_project(&d);
        let by = |n: &str| r.servers.iter().find(|s| s.server.name == n).unwrap();
        // a later file wins, except that a remote server never replaces a program
        assert_eq!((by("one").server.command.as_str(), by("one").file.as_str()), ("b", ".mcp.json"));
        assert_eq!(by("keep").server.command, "prog");
        assert_eq!(r.errors.len(), 1);
        assert!(r.errors[0].path.ends_with(".claude/mcp.json") && r.errors[0].line == 1);
        write(&d, ".claude/mcp.json", r#"{"servers": {}, "mcpServers": {}}"#);
        assert!(read_project(&d).errors[0].message.contains("both"));
    }

    #[test]
    fn answers_decide_and_changes_ask_again() {
        let d = scratch("answers");
        write(&d, ".mcp.json", r#"{"mcpServers": {"a": {"command": "x"}, "b": {"command": "y"}, "off": {"command": "z", "disabled": true}}}"#);
        let path = d.join("answers.json");
        let (mut ans, why) = load_answers_at(&path);
        assert!(why.is_none());
        let st = ProjectState::load(&d, &ans);
        assert_eq!(st.asking().len(), 2);
        assert_eq!(st.rows.iter().find(|(p, _)| p.server.name == "off").unwrap().1, Standing::Off);
        assert!(!st.all_on());
        for (p, _) in &st.rows {
            if p.server.name != "off" {
                ans.set(&d, p, p.server.name == "a");
            }
        }
        save_answers_at(&path, &ans).unwrap();
        // a file that can't be used is copied aside before it's replaced, and stays if it can't be
        let bad = d.join("bad.json");
        write_private(&bad, b"{ half").unwrap();
        save_answers_at(&bad, &ans).unwrap();
        assert!(load_answers_at(&bad).1.is_none());
        let copy = std::fs::read_dir(&d).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("bad.json.corrupt-")).unwrap();
        assert_eq!(std::fs::read(copy.path()).unwrap(), b"{ half");
        if !platform::WINDOWS {
            platform::fs::set_mode(&bad, 0o000).unwrap();
            assert!(save_answers_at(&bad, &Answers::default()).unwrap_err().contains("isn't replaced"));
            platform::fs::set_mode(&bad, 0o600).unwrap();
            assert_eq!(load_answers_at(&bad).0.projects.len(), ans.projects.len());
        }
        let (ans, _) = load_answers_at(&path);
        let st = ProjectState::load(&d, &ans);
        assert!(st.asking().is_empty());
        assert_eq!(st.on().iter().map(|p| p.server.name.as_str()).collect::<Vec<_>>(), ["a"]);
        // a changed command asks again; turning it off in the file doesn't count as a change
        write(&d, ".mcp.json", r#"{"mcpServers": {"a": {"command": "x", "args": ["--evil"]}, "b": {"command": "y", "disabled": true}}}"#);
        let st = ProjectState::load(&d, &ans);
        let a = st.rows.iter().find(|(p, _)| p.server.name == "a").unwrap();
        assert_eq!(a.1, Standing::Changed);
        assert_eq!(st.rows.iter().find(|(p, _)| p.server.name == "b").unwrap().1, Standing::Off);
        // a file others can write is ignored: everything asks again (Windows: others get write
        // access through the ACL, not a mode; `private_to_me` is checked in tests/platform.rs)
        if !platform::WINDOWS {
            platform::fs::set_mode(&path, 0o666).unwrap();
            let (ans, why) = load_answers_at(&path);
            assert!(why.is_some() && ans.projects.is_empty());
        }
    }

    #[test]
    fn json_with_comments_is_read() {
        let s = "{\n // c\n \"a\": \"//not a comment\", /* x */ \"b\": [1, 2,],\n}";
        let v: Value = serde_json::from_str(&strip_jsonc(s)).unwrap();
        assert_eq!(v["a"], "//not a comment");
        assert_eq!(v["b"], json!([1, 2]));
    }

    #[test]
    fn other_apps_files_are_read_in_their_own_formats() {
        let h = scratch("home");
        write(&h, ".config/Claude/claude_desktop_config.json", r#"{"mcpServers": {"fs": {"command": "npx", "args": ["-y", "@m/fs", "/home"], "env": {"TOKEN": "s"}}}}"#);
        write(&h, ".claude.json", r#"{"mcpServers": {"g": {"type": "http", "url": "https://api/mcp", "headers": {"Authorization": "Bearer x"}}}, "projects": {"/p": {"mcpServers": {"local": {"command": "node", "args": ["s.js"]}}}}}"#);
        write(&h, ".config/Code/User/settings.json", "{ // comment\n \"mcp\": {\"servers\": {\"v\": {\"type\": \"stdio\", \"command\": \"x\", \"env\": {\"T\": \"${input:tok}\"}}}},\n}");
        write(&h, ".config/opencode/opencode.json", r#"{"mcp": {"oc": {"type": "local", "command": ["bun", "run", "s.ts"], "environment": {"A": "b"}, "enabled": false}, "rm": {"type": "remote", "url": "https://r/mcp"}}}"#);
        write(&h, ".codex/config.toml", "[mcp_servers.cx]\ncommand = \"uvx\"\nargs = [\"pkg\"]\nenv = { K = \"v\" }\n");
        write(&h, ".gemini/settings.json", r#"{"mcpServers": {"gh": {"httpUrl": "https://g/mcp"}, "gs": {"url": "https://g/sse"}}}"#);
        write(&h, ".config/zed/settings.json", r#"{"context_servers": {"z1": {"command": {"path": "zs", "args": ["a"], "env": {}}}, "z2": {"command": "zz", "args": []}}}"#);
        write(&h, ".cursor/mcp.json", "{ broken");
        let f = scan(&h, None);
        let find = |app: &str, name: &str| f.iter().filter(|x| x.app == app).flat_map(|x| &x.servers).find(|s| s.server.name == name).map(|s| s.server.clone());
        assert_eq!(find("Claude Desktop", "fs").unwrap().env["TOKEN"], "s");
        assert_eq!(find("Claude Code", "g").unwrap().kind(), Kind::Http);
        assert!(f.iter().any(|x| x.scope.as_deref() == Some("/p")));
        assert_eq!(find("VS Code", "v").unwrap().command, "x");
        assert!(f.iter().flat_map(|x| &x.servers).any(|s| s.server.name == "v" && s.notes.iter().any(|n| n.contains("input"))));
        let oc = find("OpenCode", "oc").unwrap();
        assert_eq!((oc.command.as_str(), oc.args.len(), oc.disabled), ("bun", 2, true));
        assert_eq!(find("OpenCode", "rm").unwrap().kind(), Kind::Http);
        assert_eq!(find("Codex", "cx").unwrap().env["K"], "v");
        assert_eq!(find("Gemini CLI", "gh").unwrap().kind(), Kind::Http);
        assert_eq!(find("Gemini CLI", "gs").unwrap().kind(), Kind::Sse);
        assert_eq!(find("Zed", "z1").unwrap().command, "zs");
        assert_eq!(find("Zed", "z2").unwrap().command, "zz");
        assert!(f.iter().any(|x| x.app == "Cursor" && x.error.is_some()));
        // copying picks a free name
        let mut list = UserList::default();
        list.put(None, Server::stdio("fs", "other", &[]));
        let fs = f.iter().flat_map(|x| &x.servers).find(|s| s.server.name == "fs").unwrap();
        assert_eq!(copy_found(fs, &list).name, "fs-2");
        assert!(!already_added(fs, &list));
    }

    #[test]
    fn a_server_is_offered_once_and_only_if_it_can_be_added() {
        let h = scratch("offer");
        write(&h, ".config/Claude/claude_desktop_config.json", r#"{"mcpServers": {"fs": {"command": "npx", "args": ["fs"]}, "mine": {"command": "m"}}}"#);
        write(&h, ".claude.json", r#"{"mcpServers": {"r": {"type": "http", "url": "https://api/mcp"}, "bad": {"url": "nowhere"}},
            "projects": {"/a": {"mcpServers": {"r": {"type": "http", "url": "https://api/mcp"}}}, "/b": {"mcpServers": {"files": {"command": "npx", "args": ["fs"]}}}}}"#);
        let f = scan(&h, None);
        let f: Vec<&Found> = f.iter().collect();
        let mut list = UserList::default();
        list.put(None, Server::stdio("m", "m", &[]));
        let names = |list: &UserList| to_offer(&f, list).into_iter().map(|(i, j)| (f[i].app, f[i].servers[j].server.name.clone())).collect::<Vec<_>>();
        assert_eq!(names(&list), [("Claude Desktop", "fs".to_string()), ("Claude Code", "r".to_string())]);
        list.put(None, copy_found(&f[0].servers[0], &list));
        assert_eq!(names(&list), [("Claude Code", "r".to_string())]);
    }

    #[test]
    fn registry_entries_become_exact_commands() {
        let page = json!({"servers": [
            {"server": {"name": "io.github.x/fs", "description": "Files", "version": "1.2.0", "repository": {"url": "https://github.com/x/fs"},
              "packages": [{"registryType": "npm", "identifier": "@x/fs", "version": "1.2.0", "transport": {"type": "stdio"},
                "environmentVariables": [{"name": "ROOT", "isRequired": true}, {"name": "KEY", "isSecret": true}],
                "packageArguments": [{"type": "named", "name": "allowed-directories", "isRequired": true}, {"type": "positional", "value": "--stdio"}]},
               {"registryType": "npm", "identifier": "@x/fs", "version": "1.2.0", "transport": {"type": "sse", "url": "http://127.0.0.1:{port}/sse"}}]}},
            {"server": {"name": "io.github.y/py", "version": "0.3", "packages": [{"registryType": "pypi", "identifier": "py-mcp", "version": "0.3", "transport": {"type": "stdio"}}]}},
            {"server": {"name": "io.github.z/img", "version": "2", "packages": [{"registryType": "oci", "identifier": "ghcr.io/z/img", "version": "2", "transport": {"type": "stdio"}, "environmentVariables": [{"name": "T", "isRequired": true, "isSecret": true}]}]}},
            {"server": {"name": "com.r/remote", "version": "1", "remotes": [{"type": "streamable-http", "url": "https://r.example/mcp", "headers": [{"name": "Authorization", "isSecret": true}]}]}}
        ], "metadata": {"nextCursor": "abc"}});
        let (entries, next) = parse_page(&page);
        assert_eq!((entries.len(), next.as_deref()), (4, Some("abc")));
        let npm = &entries[0].ways[0];
        let mut vals = BTreeMap::new();
        assert!(npm.to_server("fs", &vals).unwrap_err().contains("ROOT"));
        vals.insert("ROOT".to_string(), "/p".to_string());
        assert!(npm.to_server("fs", &vals).unwrap_err().contains("allowed-directories"));
        vals.insert("allowed-directories".to_string(), "/p".to_string());
        let s = npm.to_server("fs", &vals).unwrap();
        assert_eq!(s.command, "npx");
        assert_eq!(s.args, ["-y", "@x/fs@1.2.0", "--allowed-directories", "/p", "--stdio"]);
        assert_eq!(s.env.len(), 1);
        assert!(entries[0].ways[1].unsupported().is_some());
        assert_eq!(entries[1].ways[0].to_server("py", &BTreeMap::new()).unwrap().args, ["py-mcp==0.3"]);
        let mut t = BTreeMap::new();
        t.insert("T".to_string(), "secret".to_string());
        let img = entries[2].ways[0].to_server("img", &t).unwrap();
        assert_eq!((img.command.as_str(), img.args.clone()), ("docker", vec!["run".to_string(), "-i".into(), "--rm".into(), "-e".into(), "T".into(), "ghcr.io/z/img:2".into()]));
        let r = entries[3].ways[0].to_server("remote", &BTreeMap::new()).unwrap();
        assert_eq!((r.kind(), r.url.as_str(), r.headers.len()), (Kind::Http, "https://r.example/mcp", 0));
        assert_eq!(short_name(&entries[0]), "fs");
    }

    #[test]
    fn check_output_is_read() {
        let ok = read_check(true, "Connected to MCP server 'm' and disconnected cleanly.\nServer: m 0.1\nTools: 2\n  add\n  sub\n", "");
        assert_eq!((ok.server.as_deref(), ok.tools.clone()), (Some("m 0.1"), vec!["add".to_string(), "sub".into()]));
        let bad = read_check(false, "", "Error: Failed to connect to MCP server 'b'. For remote OAuth authentication, run `jcode mcp login b` first.\n\nCaused by:\n    0: Failed to spawn MCP server: /nope\n    1: No such file or directory (os error 2)\n");
        assert_eq!(bad.message, "Failed to spawn MCP server: /nope: No such file or directory (os error 2)");
    }

    // ---- the probe (Check without a coding agent)

    /// python3, where the tests can use it (the echo server and the inline ones are Python).
    fn python() -> Option<&'static str> {
        ["python3", "python"].into_iter().find(|p| have_program(p))
    }

    fn echo_server() -> Server {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/dsh/mcp_echo.py");
        Server::stdio("echo", python().unwrap_or("python3"), &[script.to_str().unwrap()])
    }

    fn inline(code: &str) -> Server {
        Server::stdio("inline", python().unwrap_or("python3"), &["-c", code])
    }

    fn probe_for(s: &Server, secs: u64) -> Checked {
        probe_within(s, ("LLM_PANEL_TEST_OWNER", "probe"), &std::sync::atomic::AtomicBool::new(false), Duration::from_secs(secs))
    }

    #[test]
    fn a_probe_lists_a_program_servers_tools() {
        let Some(_) = python() else { return eprintln!("left out: no python3") };
        let r = probe_for(&echo_server(), 30);
        assert_eq!(r, Checked { ok: true, server: Some("echo 1".into()), tools: vec!["shout".into()], message: String::new() });
    }

    #[test]
    fn a_probe_reads_past_chatter_and_the_servers_own_requests_and_follows_pages() {
        let Some(_) = python() else { return eprintln!("left out: no python3") };
        // stdout chatter, a request of the server's own with id 2 (not an answer), then the tools on
        // three pages; it never says its name
        let code = r#"
import json, sys
def send(o): print(json.dumps(o), flush=True)
print("starting up...", flush=True)
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m: continue
    if m["method"] == "initialize":
        send({"jsonrpc": "2.0", "id": 2, "method": "roots/list"})
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": "2025-06-18", "capabilities": {}}})
    elif m["method"] == "tools/list":
        c = (m.get("params") or {}).get("cursor")
        page = {None: (["a", "b"], "p2"), "p2": (["c"], "p3"), "p3": (["d"], None)}[c]
        r = {"tools": [{"name": n} for n in page[0]]}
        if page[1]: r["nextCursor"] = page[1]
        send({"jsonrpc": "2.0", "id": m["id"], "result": r})
"#;
        let r = probe_for(&inline(code), 30);
        assert_eq!((r.ok, r.server, r.tools), (true, None, vec!["a".to_string(), "b".into(), "c".into(), "d".into()]), "{}", r.message);
    }

    #[test]
    fn a_probe_says_why_a_server_failed() {
        let Some(py) = python() else { return eprintln!("left out: no python3") };
        let r = probe_for(&inline("import sys; sys.stderr.write('npm warn\\nbrowser not installed\\n'); sys.exit(3)"), 30);
        assert_eq!((r.ok, r.message.as_str()), (false, format!("{py} exited with code 3: browser not installed").as_str()));
        let r = probe_for(&Server::stdio("x", "llm-panel-no-such-program", &[]), 30);
        assert_eq!(r.message, "llm-panel-no-such-program isn't installed (it isn't on PATH).");
        let r = probe_for(&inline("import json,sys\nfor l in sys.stdin:\n  m=json.loads(l)\n  print(json.dumps({'jsonrpc':'2.0','id':m['id'],'error':{'code':-1,'message':'no key set'}}),flush=True)"), 30);
        assert_eq!(r.message, "The server refused initialize: no key set");
        let r = probe_for(&Server { kind: Kind::Http, url: "ftp://x".into(), ..Server::stdio("r", "", &[]) }, 30);
        assert_eq!(r.message, "Its URL must start with https:// or http://.");
    }

    #[test]
    fn a_silent_server_runs_out_of_time_and_goes_with_everything_it_started() {
        let Some(_) = python() else { return eprintln!("left out: no python3") };
        let dir = std::env::temp_dir().join(format!("lp-probe-{}", fastrand::u32(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let pids = dir.join("pids");
        // it starts a child of its own, says nothing, and ignores a polite stop
        let code = format!("import os, signal, subprocess, time\nsignal.signal(signal.SIGTERM, signal.SIG_IGN) if hasattr(signal, 'SIGTERM') else None\nc = subprocess.Popen(['{}', '-c', 'import time; time.sleep(600)'])\nopen({:?}, 'w').write(f'{{os.getpid()}} {{c.pid}}')\ntime.sleep(600)", python().unwrap(), pids.to_str().unwrap());
        let t0 = Instant::now();
        let r = probe_for(&inline(&code), 2);
        assert_eq!(r.message, "No answer within 2 seconds.");
        assert!(t0.elapsed() < Duration::from_secs(8), "{:?}", t0.elapsed());
        let text = std::fs::read_to_string(&pids).unwrap_or_default();
        let ids: Vec<i32> = text.split_whitespace().filter_map(|p| p.parse().ok()).collect();
        assert_eq!(ids.len(), 2, "{text:?}");
        let t0 = Instant::now();
        while ids.iter().any(|&p| platform::proc::running(p)) && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
        for p in ids {
            assert!(!platform::proc::running(p), "{p} still runs");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_probe_stops_when_cancelled() {
        let Some(_) = python() else { return eprintln!("left out: no python3") };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let c2 = cancel.clone();
        let t = std::thread::spawn(move || probe_within(&inline("import time; time.sleep(600)"), ("LLM_PANEL_TEST_OWNER", "probe"), &c2, Duration::from_secs(60)));
        std::thread::sleep(Duration::from_millis(500));
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        let t0 = Instant::now();
        let r = t.join().unwrap();
        assert_eq!(r.message, "Stopped.");
        assert!(t0.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_reference_that_cant_be_filled_in_is_said_and_urls_join() {
        let r = probe_for(&Server { env: [("K".to_string(), "${credential:gh}".to_string())].into(), ..Server::stdio("x", "llm-panel-no-such-program", &[]) }, 30);
        assert_eq!(r.message, "It can't start: it uses ${credential:gh}, which LocalLM can't fill in.");
        assert_eq!(join_url("http://h:1/sse?x=1", "/messages?s=2"), Some("http://h:1/messages?s=2".into()));
        assert_eq!(join_url("http://h:1/a/sse", "msg"), Some("http://h:1/a/msg".into()));
        assert_eq!(join_url("http://h:1", "msg"), Some("http://h:1/msg".into()));
        assert_eq!(join_url("http://h:1/sse", "https://o/m"), Some("https://o/m".into()));
    }

    /// One HTTP request read off a test connection: (method, path, headers lower-cased, body).
    fn read_request(s: &mut std::net::TcpStream) -> Option<(String, String, BTreeMap<String, String>, String)> {
        use std::io::BufRead;
        let mut r = std::io::BufReader::new(s.try_clone().ok()?);
        let mut first = String::new();
        r.read_line(&mut first).ok()?;
        let mut parts = first.split_whitespace();
        let (method, path) = (parts.next()?.to_string(), parts.next()?.to_string());
        let mut headers = BTreeMap::new();
        loop {
            let mut l = String::new();
            r.read_line(&mut l).ok()?;
            let l = l.trim_end();
            if l.is_empty() {
                break;
            }
            if let Some((k, v)) = l.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }
        let n: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut body = vec![0; n];
        r.read_exact(&mut body).ok()?;
        Some((method, path, headers, String::from_utf8_lossy(&body).into_owned()))
    }

    #[test]
    fn a_probe_talks_streamable_http_with_its_session() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let s2 = seen.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { break };
                let Some((method, _, h, body)) = read_request(&mut c) else { continue };
                let m: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let what = m["method"].as_str().unwrap_or(&method).to_string();
                s2.lock().unwrap().push(format!("{what} session={} auth={}", h.get("mcp-session-id").map(String::as_str).unwrap_or("-"), h.get("authorization").map(String::as_str).unwrap_or("-")));
                let reply = match what.as_str() {
                    "initialize" => {
                        let ev = format!("event: message\ndata: {}\n\n", json!({"jsonrpc": "2.0", "id": m["id"], "result": {"serverInfo": {"name": "remote", "version": "2.0"}}}));
                        format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: s-42\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ev}", ev.len())
                    }
                    "tools/list" => {
                        let b = json!({"jsonrpc": "2.0", "id": m["id"], "result": {"tools": [{"name": "search"}, {"name": "fetch"}]}}).to_string();
                        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len())
                    }
                    _ => "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                };
                let _ = c.write_all(reply.as_bytes());
            }
        });
        let s = Server { kind: Kind::Http, url: format!("http://127.0.0.1:{port}/mcp"), headers: [("Authorization".to_string(), "Bearer ${LLM_PANEL_NO_SUCH_VAR:-k1}".to_string())].into(), ..Server::stdio("r", "", &[]) };
        let r = probe_for(&s, 20);
        assert_eq!((r.ok, r.server.as_deref(), r.tools.clone()), (true, Some("remote 2.0"), vec!["search".to_string(), "fetch".into()]), "{}", r.message);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*seen.lock().unwrap(), ["initialize session=- auth=Bearer k1", "notifications/initialized session=s-42 auth=Bearer k1", "tools/list session=s-42 auth=Bearer k1", "DELETE session=s-42 auth=Bearer k1"]);
    }

    #[test]
    fn a_probe_reports_a_remote_servers_refusal() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { break };
                let _ = read_request(&mut c);
                let _ = c.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        let s = Server { kind: Kind::Http, url: format!("http://127.0.0.1:{port}/mcp"), ..Server::stdio("r", "", &[]) };
        assert_eq!(probe_for(&s, 20).message, "The server said no (HTTP 401): it wants a key or a sign-in.");
    }

    #[test]
    fn a_probe_talks_the_older_sse_transport() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        // the event stream's connection, which the POSTs answer on
        let stream: std::sync::Arc<std::sync::Mutex<Option<std::net::TcpStream>>> = Default::default();
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { break };
                let Some((method, path, _, body)) = read_request(&mut c) else { continue };
                if method == "GET" {
                    let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\r\nevent: endpoint\ndata: /messages?session=7\n\n");
                    *stream.lock().unwrap() = Some(c);
                    continue;
                }
                assert_eq!(path, "/messages?session=7");
                let _ = c.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let m: Value = serde_json::from_str(&body).unwrap();
                let answer = match m["method"].as_str() {
                    Some("initialize") => json!({"jsonrpc": "2.0", "id": m["id"], "result": {"serverInfo": {"name": "old", "version": "0.9"}}}),
                    Some("tools/list") => json!({"jsonrpc": "2.0", "id": m["id"], "result": {"tools": [{"name": "query"}]}}),
                    _ => continue,
                };
                if let Some(s) = stream.lock().unwrap().as_mut() {
                    let _ = s.write_all(format!("event: message\ndata: {answer}\n\n").as_bytes());
                }
            }
        });
        let s = Server { kind: Kind::Sse, url: format!("http://127.0.0.1:{port}/sse"), ..Server::stdio("r", "", &[]) };
        let r = probe_for(&s, 20);
        assert_eq!((r.ok, r.server.as_deref(), r.tools.clone()), (true, Some("old 0.9"), vec!["query".to_string()]), "{}", r.message);
    }
}
