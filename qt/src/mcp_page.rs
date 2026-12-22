//! `Mcp`: the MCP page's data (Settings › MCP servers, design/screens/mcp*.png). It is the egui
//! app's MCP page (`src/mcp_page.rs`) on top of the same engine code (`mcp.rs`) and the same files:
//! the user's list `~/local-llm/mcp.json`, the answers about projects' own servers
//! `~/local-llm/mcp-projects.json`, what other apps on this machine have set up (read only), and
//! the official MCP Registry (fetched only when the Catalog tab asks). It edits LLM Panel's list;
//! which coding agent gets the servers is the Code screen's business.
//!
//! Check asks the Code screen's DeepSeek Harness (its mcp-manager's probe: connect, list the
//! tools, close) when dsh runs and was given the server (`code::dsh_probe`). Otherwise (dsh not
//! running, a server it wasn't given, the editor's unsaved draft) the engine connects once by
//! itself (`mcp::probe`: `initialize`, `tools/list`, then the server and everything it started
//! stop), with no coding agent. Under test (`LLM_PANEL_QT_FAKE`) nothing leaves the machine: Check
//! probes a stand-in MCP server in the fake home in place of the server, and the catalog is read
//! from `LLM_PANEL_MCP_CATALOG` or isn't read at all.
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use llm_panel_engine::mcp::{self, Kind, Server, Standing};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        // The Installed tab: JSON `{path, error, count, servers, broken, project}` (see `installed_json`).
        #[qproperty(QString, installed, READ, NOTIFY)]
        // On this machine: JSON `{scanned, sections, nothing, count, offer}` (`offer`: what can be added,
        // for an empty Installed tab: `{count, apps, rows}`).
        #[qproperty(QString, machine, READ, NOTIFY)]
        // The catalog: JSON `{query, loading, error, results, more, shown}`.
        #[qproperty(QString, catalog, READ, NOTIFY)]
        // The editor's Check: JSON `{state, ...}` ("" state: none).
        #[qproperty(QString, draft_check, READ, NOTIFY)]
        type Mcp = super::McpRust;
    }

    impl cxx_qt::Threading for Mcp {}
    impl cxx_qt::Initialize for Mcp {}

    #[auto_cxx_name]
    extern "RustQt" {
        /// Reads the user's list, the answers and the project's own servers again.
        #[qinvokable]
        fn reload(self: Pin<&mut Mcp>);
        /// Turns a server on the user's list on or off; false if it couldn't be saved.
        #[qinvokable]
        fn set_on(self: Pin<&mut Mcp>, name: &QString, on: bool) -> bool;
        /// Takes a server off the user's list.
        #[qinvokable]
        fn remove(self: Pin<&mut Mcp>, name: &QString);
        /// Allows or stops one of the project's own servers.
        #[qinvokable]
        fn set_answer(self: Pin<&mut Mcp>, name: &QString, on: bool);
        /// The editor's fields for a server on the list ("" for a new one): JSON.
        #[qinvokable]
        fn editor(self: &Mcp, name: &QString) -> QString;
        /// What's wrong with the editor's fields, and what they'd run: JSON `{error, target}`.
        #[qinvokable]
        fn review(self: &Mcp, fields: &QString) -> QString;
        /// Saves the editor's server; "" when saved, else why not.
        #[qinvokable]
        fn save(self: Pin<&mut Mcp>, fields: &QString) -> QString;
        /// Checks a server: "user:NAME" or "project:NAME".
        #[qinvokable]
        fn check(self: Pin<&mut Mcp>, key: &QString);
        /// Checks the server the editor holds now.
        #[qinvokable]
        fn check_draft(self: Pin<&mut Mcp>, fields: &QString);
        /// Stops a check ("" the editor's) and forgets the editor's.
        #[qinvokable]
        fn stop_check(self: Pin<&mut Mcp>, key: &QString);
        /// Forgets the editor's check (the editor closed).
        #[qinvokable]
        fn drop_draft(self: Pin<&mut Mcp>);
        /// What a pasted text holds: JSON `{error, names, fresh}`.
        #[qinvokable]
        fn paste_read(self: &Mcp, text: &QString) -> QString;
        /// Adds what a pasted text holds: JSON `{added: [names]}`, `{edit: fields}` (one server:
        /// reviewed in the editor first) or `{error}`.
        #[qinvokable]
        fn paste_add(self: Pin<&mut Mcp>, text: &QString) -> QString;
        /// Looks at other apps' settings (again), on a thread of its own.
        #[qinvokable]
        fn scan(self: Pin<&mut Mcp>);
        /// Copies server `server` of section `section` of On this machine into the user's list.
        #[qinvokable]
        fn add_found(self: Pin<&mut Mcp>, section: i32, server: i32);
        /// Searches the catalog (`more`: its next page).
        #[qinvokable]
        fn search(self: Pin<&mut Mcp>, query: &QString, more: bool);
        /// Catalog result `n` for the install dialog: JSON `{title, name, publisher, description,
        /// ways, way}`.
        #[qinvokable]
        fn install_form(self: &Mcp, n: i32) -> QString;
        /// The values way `way` of result `n` asks for: JSON `{fields, optional}`.
        #[qinvokable]
        fn install_fields(self: &Mcp, n: i32, way: i32) -> QString;
        /// What installing would add and run, with these values: JSON `{target, vars, what, need,
        /// error, name}`.
        #[qinvokable]
        fn install_preview(self: &Mcp, n: i32, way: i32, values: &QString) -> QString;
        /// Adds catalog result `n` to the user's list; "" when added, else why not.
        #[qinvokable]
        fn install(self: Pin<&mut Mcp>, n: i32, way: i32, values: &QString) -> QString;
        /// Something to tell the user for a moment.
        #[qsignal]
        fn said(self: Pin<&mut Mcp>, text: QString, bad: bool);
    }
}


/// A check of one server, running or done.
struct Run {
    cancel: Arc<AtomicBool>,
    t0: Instant,
    /// Which run this is (a later one replaces it).
    round: u64,
    /// What it found, how long it took (s) and when it ended (ms since 1970).
    done: Option<(mcp::Checked, f64, u64)>,
}

#[derive(Default)]
struct Catalog {
    query: String,
    results: Vec<mcp::Entry>,
    next: Option<String>,
    loading: bool,
    error: Option<String>,
    /// A search has been made.
    shown: bool,
    round: u64,
}

pub struct McpRust {
    installed: QString,
    machine: QString,
    catalog: QString,
    draft_check: QString,
    user: Result<mcp::UserList, mcp::FileError>,
    answers: mcp::Answers,
    answers_note: Option<String>,
    project: Option<PathBuf>,
    proj: mcp::ProjectState,
    checks: HashMap<String, Run>,
    draft: Option<Run>,
    found: Option<Vec<mcp::Found>>,
    /// How many times other apps' settings were looked at: only the last look counts.
    scans: u64,
    cat: Catalog,
    round: u64,
}

impl Default for McpRust {
    fn default() -> Self {
        Self {
            installed: QString::from("{}"),
            machine: QString::from("{}"),
            catalog: QString::from("{}"),
            draft_check: QString::from("{}"),
            user: Ok(mcp::UserList::default()),
            answers: mcp::Answers::default(),
            answers_note: None,
            project: None,
            proj: mcp::ProjectState::default(),
            checks: HashMap::new(),
            draft: None,
            found: None,
            scans: 0,
            cat: Catalog::default(),
            round: 0,
        }
    }
}

impl McpRust {
    fn list(&self) -> Option<&mcp::UserList> {
        self.user.as_ref().ok()
    }
}

impl Drop for McpRust {
    fn drop(&mut self) {
        // closing ends the checks: nothing runs behind the user's back
        for r in self.checks.values().chain(self.draft.iter()) {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn testing() -> bool {
    std::env::var_os("LLM_PANEL_QT_FAKE").is_some()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn q(s: &str) -> QString {
    QString::from(s)
}

/// The user's list as its file has it now: what a change is made to, so that one made elsewhere since
/// the page was read (by hand, by another window) isn't undone. `None` if it can't be read.
fn fresh_list() -> Option<mcp::UserList> {
    mcp::load_user().ok()
}

/// The list as it is now with one server switched on or off.
fn switched(name: &str, on: bool) -> Option<mcp::UserList> {
    let mut list = fresh_list()?;
    let mut s = list.get(name).cloned()?;
    s.disabled = !on;
    list.put(Some(name), s);
    Some(list)
}

impl qobject::Mcp {
    fn reload(mut self: Pin<&mut Self>) {
        let project = current_project();
        let mut r = self.as_mut().rust_mut();
        r.user = mcp::load_user();
        let (answers, note) = mcp::load_answers();
        r.answers = answers;
        r.answers_note = note;
        r.proj = project.as_deref().map(|d| mcp::ProjectState::load(d, &r.answers)).unwrap_or_default();
        r.project = project;
        self.publish();
    }

    /// Says what changed: the Installed tab and On this machine's "in your list" marks.
    fn publish(mut self: Pin<&mut Self>) {
        let installed = q(&installed_json(&self));
        if self.installed != installed {
            self.as_mut().rust_mut().installed = installed;
            self.as_mut().installed_changed();
        }
        if self.found.is_some() {
            let machine = q(&machine_json(&self));
            if self.machine != machine {
                self.as_mut().rust_mut().machine = machine;
                self.as_mut().machine_changed();
            }
        }
        if self.cat.shown {
            self.publish_catalog();
        }
    }

    fn publish_catalog(mut self: Pin<&mut Self>) {
        let c = q(&catalog_json(&self));
        if self.catalog != c {
            self.as_mut().rust_mut().catalog = c;
            self.as_mut().catalog_changed();
        }
    }

    fn publish_draft(mut self: Pin<&mut Self>) {
        let v = self.draft.as_ref().map(run_json).unwrap_or_else(|| json!({}));
        self.as_mut().rust_mut().draft_check = q(&v.to_string());
        self.as_mut().draft_check_changed();
    }

    fn tell(self: Pin<&mut Self>, text: &str, bad: bool) {
        if testing() {
            println!("mcp: {}{text}", if bad { "error: " } else { "" });
        }
        self.said(q(text), bad);
    }

    /// Saves the user's list; says so, or why it wasn't.
    fn save_list(mut self: Pin<&mut Self>, list: mcp::UserList, said: &str) -> bool {
        match mcp::save_user(&list) {
            Ok(()) => {
                self.as_mut().rust_mut().user = Ok(list);
                crate::code::servers_changed();
                self.as_mut().tell(said, false);
                self.publish();
                true
            }
            Err(e) => {
                self.tell(&e, true);
                false
            }
        }
    }

    fn set_on(self: Pin<&mut Self>, name: &QString, on: bool) -> bool {
        let name = name.to_string();
        let Some(list) = switched(&name, on) else { return false };
        self.save_list(list, &format!("{name} is {}.", if on { "on" } else { "off" }))
    }

    fn remove(mut self: Pin<&mut Self>, name: &QString) {
        let name = name.to_string();
        let Some(mut list) = fresh_list() else { return };
        if !list.remove(&name) {
            return;
        }
        if self.as_mut().save_list(list, &format!("Removed {name}.")) {
            if let Some(r) = self.as_mut().rust_mut().checks.remove(&format!("user:{name}")) {
                r.cancel.store(true, Ordering::Relaxed);
            }
            self.publish();
        }
    }

    fn set_answer(mut self: Pin<&mut Self>, name: &QString, on: bool) {
        let name = name.to_string();
        let Some(dir) = self.project.clone() else { return };
        let Some((ps, _)) = self.proj.rows.iter().find(|(ps, _)| ps.server.name == name).cloned() else { return };
        // (read again: the Code screen may have saved an answer since the page was read)
        let (mut answers, _) = mcp::load_answers();
        answers.set(&dir, &ps, on);
        let r = mcp::save_answers(&answers);
        match r {
            Ok(()) => self.as_mut().tell(&format!("{name} is {} for this project.", if on { "allowed" } else { "not allowed" }), false),
            Err(e) => self.as_mut().tell(&e, true),
        }
        crate::code::servers_changed();
        self.reload();
    }

    fn editor(&self, name: &QString) -> QString {
        let name = name.to_string();
        let s = self.list().and_then(|l| l.get(&name)).cloned();
        let old = s.as_ref().map(|s| s.name.clone());
        q(&editor_json(&s.unwrap_or_else(|| Server::stdio("", "", &[])), old.as_deref()).to_string())
    }

    fn review(&self, fields: &QString) -> QString {
        let v: Value = serde_json::from_str(&fields.to_string()).unwrap_or(Value::Null);
        let (error, target) = match from_editor(&v) {
            Err(e) => (e, String::new()),
            Ok(s) => {
                let taken = self.taken(&s.name, v["old"].as_str());
                (if taken { format!("You already have a server named {}.", s.name) } else { String::new() }, s.target())
            }
        };
        q(&json!({"error": error, "target": target}).to_string())
    }

    /// Another server on the list has this name.
    fn taken(&self, name: &str, old: Option<&str>) -> bool {
        old != Some(name) && self.list().is_some_and(|l| l.has(name) || l.broken.iter().any(|b| b.0 == name))
    }

    fn save(mut self: Pin<&mut Self>, fields: &QString) -> QString {
        let v: Value = serde_json::from_str(&fields.to_string()).unwrap_or(Value::Null);
        let s = match from_editor(&v) {
            Ok(s) => s,
            Err(e) => return q(&e),
        };
        let old = v["old"].as_str().filter(|o| !o.is_empty()).map(str::to_string);
        if self.taken(&s.name, old.as_deref()) {
            return q(&format!("You already have a server named {}.", s.name));
        }
        let Some(mut list) = fresh_list() else { return q("Your list can't be read, so it isn't saved over.") };
        let name = s.name.clone();
        list.put(old.as_deref(), s);
        let said = if old.is_some() { format!("Saved {name}.") } else { format!("Added {name}. Press Check to try it.") };
        if !self.as_mut().save_list(list, &said) {
            return q("It couldn't be saved.");
        }
        // the check of a renamed server goes with its old name
        if let Some(o) = old.filter(|o| *o != name)
            && let Some(r) = self.as_mut().rust_mut().checks.remove(&format!("user:{o}"))
        {
            r.cancel.store(true, Ordering::Relaxed);
        }
        self.as_mut().rust_mut().draft = None;
        self.publish();
        QString::default()
    }

    /// The server a check key names.
    fn server_of(&self, key: &str) -> Option<Server> {
        if let Some(n) = key.strip_prefix("user:") {
            return self.list().and_then(|l| l.get(n)).cloned();
        }
        let n = key.strip_prefix("project:")?;
        self.proj.rows.iter().find(|(ps, _)| ps.server.name == n).map(|(ps, _)| ps.server.clone())
    }

    fn check(mut self: Pin<&mut Self>, key: &QString) {
        let key = key.to_string();
        let Some(s) = self.server_of(&key) else { return };
        let run = self.as_mut().start_run(key.clone(), s);
        if let Some(old) = self.as_mut().rust_mut().checks.insert(key, run) {
            old.cancel.store(true, Ordering::Relaxed);
        }
        self.publish();
    }

    fn check_draft(mut self: Pin<&mut Self>, fields: &QString) {
        let v: Value = serde_json::from_str(&fields.to_string()).unwrap_or(Value::Null);
        let s = match from_editor(&v) {
            Ok(s) => s,
            Err(e) => return self.tell(&e, true),
        };
        let run = self.as_mut().start_run(String::new(), s);
        if let Some(old) = self.as_mut().rust_mut().draft.replace(run) {
            old.cancel.store(true, Ordering::Relaxed);
        }
        self.publish_draft();
    }

    /// Starts a check on a thread; its result comes back to `run_done`.
    fn start_run(mut self: Pin<&mut Self>, key: String, s: Server) -> Run {
        self.as_mut().rust_mut().round += 1;
        let round = self.round;
        let cancel = Arc::new(AtomicBool::new(false));
        let (c2, qt) = (cancel.clone(), self.qt_thread());
        let t0 = Instant::now();
        // the page's key → the server's origin, by which the Code screen's dsh knows it
        let origin = if let Some(n) = key.strip_prefix("user:") {
            Some(mcp::Origin::User(n.to_string()))
        } else {
            key.strip_prefix("project:").map(|n| mcp::Origin::Project(n.to_string()))
        };
        let _ = std::thread::Builder::new().name("mcp-check".into()).spawn(move || {
            let r = match origin.as_ref().and_then(crate::code::dsh_probe) {
                Some(r) => r,
                None => {
                    let (k, v) = llm_panel_engine::jcode::helper_tag();
                    mcp::probe(&checked(s), (k, &v), &c2)
                }
            };
            let secs = t0.elapsed().as_secs_f64();
            let _ = qt.queue(move |o| o.run_done(key, round, r, secs));
        });
        Run { cancel, t0, round, done: None }
    }

    fn run_done(mut self: Pin<&mut Self>, key: String, round: u64, r: mcp::Checked, secs: f64) {
        if testing() {
            println!("mcp: checked {} {} tools={} {}", if key.is_empty() { "(editor)" } else { &key }, if r.ok { "ok" } else { "failed" }, r.tools.len(), r.message);
        }
        let at = now_ms();
        let mut me = self.as_mut().rust_mut();
        let run = if key.is_empty() { me.draft.as_mut() } else { me.checks.get_mut(&key) };
        match run {
            Some(run) if run.round == round => run.done = Some((r, secs, at)),
            _ => return,
        }
        if key.is_empty() {
            self.publish_draft();
        } else {
            self.publish();
        }
    }

    fn stop_check(mut self: Pin<&mut Self>, key: &QString) {
        let key = key.to_string();
        let me = self.as_mut().rust_mut();
        let run = if key.is_empty() { me.draft.as_ref() } else { me.checks.get(&key) };
        if let Some(r) = run {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn drop_draft(mut self: Pin<&mut Self>) {
        if let Some(r) = self.as_mut().rust_mut().draft.take() {
            r.cancel.store(true, Ordering::Relaxed);
        }
        self.publish_draft();
    }

    fn paste_read(&self, text: &QString) -> QString {
        let text = text.to_string();
        if text.trim().is_empty() {
            return q(&json!({"error": "", "names": [], "fresh": 0}).to_string());
        }
        q(&match mcp::from_snippet(&text, "server") {
            Ok(v) if v.is_empty() => json!({"error": "No server found in it.", "names": [], "fresh": 0}),
            Ok(v) => {
                let names: Vec<&str> = v.iter().map(|s| s.name.as_str()).collect();
                let fresh = v.iter().filter(|s| !self.list().is_some_and(|l| l.has(&s.name))).count();
                json!({"error": "", "names": names, "fresh": fresh})
            }
            Err(e) => json!({"error": e, "names": [], "fresh": 0}),
        }
        .to_string())
    }

    fn paste_add(self: Pin<&mut Self>, text: &QString) -> QString {
        let Some(mut list) = fresh_list() else { return q(&json!({"error": "Your list can't be read, so nothing is added to it."}).to_string()) };
        let fallback = mcp::free_name("server", &|n| list.has(n));
        let v = match mcp::from_snippet(&text.to_string(), &fallback) {
            Ok(v) if v.is_empty() => return q(&json!({"error": "No server found in it."}).to_string()),
            Ok(v) => v,
            Err(e) => return q(&json!({"error": e}).to_string()),
        };
        if v.len() == 1 {
            // one server: reviewed in the editor before it's saved
            let mut s = v.into_iter().next().unwrap_or_default();
            s.name = mcp::free_name(&s.name, &|n| list.has(n));
            return q(&json!({"edit": editor_json(&s, None)}).to_string());
        }
        let mut names = vec![];
        for mut s in v {
            s.name = mcp::free_name(&s.name, &|n| list.has(n));
            names.push(s.name.clone());
            list.put(None, s);
        }
        let said = format!("Added {}.", and_list(&names));
        if self.save_list(list, &said) { q(&json!({"added": names}).to_string()) } else { q(&json!({"error": "It couldn't be saved."}).to_string()) }
    }

    fn scan(mut self: Pin<&mut Self>) {
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let project = self.project.clone();
        self.as_mut().rust_mut().scans += 1;
        let (scan, qt) = (self.scans, self.qt_thread());
        let _ = std::thread::Builder::new().name("mcp-scan".into()).spawn(move || {
            let found = mcp::scan(&home, project.as_deref());
            let _ = qt.queue(move |mut o| {
                if o.scans == scan {
                    o.as_mut().rust_mut().found = Some(found);
                    o.publish();
                }
            });
        });
    }

    fn add_found(self: Pin<&mut Self>, section: i32, server: i32) {
        let (Ok(i), Ok(j)) = (usize::try_from(section), usize::try_from(server)) else { return };
        let Some((app, fs)) = self.found.as_ref().and_then(|f| shown_sections(f).into_iter().nth(i)).and_then(|f| Some((f.app, f.servers.get(j)?.clone()))) else { return };
        let Some(mut list) = fresh_list() else { return };
        if mcp::already_added(&fs, &list) || fs.server.problem().is_some() {
            return;
        }
        let s = mcp::copy_found(&fs, &list);
        let name = s.name.clone();
        list.put(None, s);
        self.save_list(list, &format!("Added {name} from {app}."));
    }

    fn search(mut self: Pin<&mut Self>, query: &QString, more: bool) {
        let query = query.to_string().trim().to_string();
        let cursor = if more { self.cat.next.clone() } else { None };
        if more && cursor.is_none() {
            return;
        }
        let mut me = self.as_mut().rust_mut();
        me.cat.round += 1;
        let round = me.cat.round;
        me.cat.loading = true;
        me.cat.error = None;
        me.cat.shown = true;
        me.cat.query = query.clone();
        let qt = self.qt_thread();
        let _ = std::thread::Builder::new().name("mcp-registry".into()).spawn(move || {
            let r = registry_page(&query, cursor.as_deref());
            let _ = qt.queue(move |o| o.search_done(round, more, r));
        });
        self.publish_catalog();
    }

    fn search_done(mut self: Pin<&mut Self>, round: u64, more: bool, r: Result<(Vec<mcp::Entry>, Option<String>), String>) {
        let mut me = self.as_mut().rust_mut();
        if me.cat.round != round {
            return;
        }
        me.cat.loading = false;
        match r {
            Ok((entries, next)) => {
                if !more {
                    me.cat.results.clear();
                }
                me.cat.results.extend(entries);
                me.cat.next = next;
            }
            Err(e) => me.cat.error = Some(e),
        }
        if testing() {
            println!("mcp: catalog {:?} results={} error={:?}", self.cat.query, self.cat.results.len(), self.cat.error);
        }
        self.publish_catalog();
    }

    fn entry(&self, n: i32) -> Option<&mcp::Entry> {
        self.cat.results.get(usize::try_from(n).ok()?)
    }

    fn install_form(&self, n: i32) -> QString {
        let Some(e) = self.entry(n) else { return q("{}") };
        let ways: Vec<Value> = e.ways.iter().map(|w| json!({"label": w.label(), "ok": w.unsupported().is_none(), "why": w.unsupported().unwrap_or_default()})).collect();
        let way = e.ways.iter().position(|w| w.unsupported().is_none()).unwrap_or(0);
        q(&json!({
            "title": short_title(e),
            "name": e.name,
            "publisher": publisher(e),
            "description": e.description,
            "ways": ways,
            "way": way,
        })
        .to_string())
    }

    fn install_fields(&self, n: i32, way: i32) -> QString {
        let Some(w) = self.entry(n).and_then(|e| e.ways.get(usize::try_from(way).ok()?)) else { return q("{}") };
        let (fields, args) = w.fields();
        let mut out: Vec<Value> = fields
            .iter()
            .map(|f| json!({"key": f.name, "label": f.name, "description": f.description, "required": f.required, "secret": f.secret, "value": f.default.clone().unwrap_or_default(), "mono": true}))
            .collect();
        for a in &args {
            // a positional value is named by what it is ("Database URL"), a named one by its flag
            let (label, mono) = match &a.name {
                Some(n) => (n.clone(), true),
                None => (a.label(), false),
            };
            out.push(json!({"key": a.label(), "label": label, "description": if a.name.is_some() { a.description.as_str() } else { "" }, "required": a.required || a.name.is_none(), "secret": a.secret, "value": "", "mono": mono}));
        }
        let optional = out.iter().filter(|f| f["required"] == false).count();
        q(&json!({"fields": out, "optional": optional}).to_string())
    }

    /// The server catalog result `n` builds this way, with these values, and its name.
    fn built(&self, n: i32, way: i32, values: &BTreeMap<String, String>) -> Option<(String, &mcp::Way, Result<Server, String>)> {
        let e = self.entry(n)?;
        let w = e.ways.get(usize::try_from(way).ok()?)?;
        let list = self.list();
        let name = mcp::free_name(&mcp::short_name(e), &|n| list.is_some_and(|l| l.has(n)));
        let s = w.to_server(&name, values).and_then(|s| match s.problem() {
            Some(p) => Err(p),
            None => Ok(s),
        });
        Some((name, w, s))
    }

    fn install_preview(&self, n: i32, way: i32, values: &QString) -> QString {
        let values = values_of(values);
        let Some((name, w, built)) = self.built(n, way, &values) else { return q("{}") };
        // what it runs, with <NAME> for what isn't filled in yet
        let (fields, args) = w.fields();
        let mut filled = values.clone();
        let empty = |m: &BTreeMap<String, String>, k: &str| m.get(k).is_none_or(|v| v.trim().is_empty());
        for f in fields.iter().filter(|f| f.required && f.default.is_none()) {
            if empty(&filled, &f.name) {
                filled.insert(f.name.clone(), format!("<{}>", f.name));
            }
        }
        for a in &args {
            if empty(&filled, &a.label()) {
                filled.insert(a.label(), format!("<{}>", a.name.as_deref().unwrap_or("value").trim_start_matches('-')));
            }
        }
        let preview = w.to_server(&name, &filled);
        let (target, vars) = match &preview {
            Ok(s) => (s.target(), s.env.keys().chain(s.headers.keys()).cloned().collect::<Vec<_>>()),
            Err(_) => (String::new(), vec![]),
        };
        let (what, need) = install_words(w);
        q(&json!({
            "name": name,
            "target": target,
            "vars": vars,
            "what": what,
            "need": need,
            "error": built.err().unwrap_or_default(),
        })
        .to_string())
    }

    fn install(mut self: Pin<&mut Self>, n: i32, way: i32, values: &QString) -> QString {
        let values = values_of(values);
        let Some((_, _, built)) = self.built(n, way, &values) else { return q("That server isn't in the list any more.") };
        let s = match built {
            Ok(s) => s,
            Err(e) => return q(&e),
        };
        let Some(mut list) = fresh_list() else { return q("Your list can't be read, so nothing is added to it.") };
        let name = s.name.clone();
        list.put(None, s);
        if self.as_mut().save_list(list, &format!("Added {name}. Press Check to download and try it.")) { QString::default() } else { q("It couldn't be saved.") }
    }
}

impl cxx_qt::Initialize for qobject::Mcp {
    fn initialize(self: Pin<&mut Self>) {
        if testing() {
            write_stand_in_server();
        }
        self.reload();
    }
}

// ================================================================ the JSON the page reads

/// The project the page shows the own servers of: the Code screen's (its servers are asked about
/// and run there), else the last one opened from Tools, if its folder is still there.
fn current_project() -> Option<PathBuf> {
    project_of(&llm_panel_engine::store::Settings::load())
}

fn project_of(s: &llm_panel_engine::store::Settings) -> Option<PathBuf> {
    [s.code_projects.first(), s.recent.first()].into_iter().flatten().map(PathBuf::from).find(|p| p.is_dir())
}

fn run_json(r: &Run) -> Value {
    match &r.done {
        None => json!({"state": "running", "secs": r.t0.elapsed().as_secs()}),
        Some((c, secs, at)) => json!({
            "state": if c.ok { "ok" } else { "failed" },
            "tools": c.tools,
            "server": c.server.clone().unwrap_or_default(),
            "message": c.message,
            "secs": (secs * 10.0).round() / 10.0,
            "at": at,
        }),
    }
}

/// An icon for a server: what it seems to work on.
fn icon_of(name: &str, target: &str, remote: bool) -> &'static str {
    let t = format!("{name} {target}").to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&["filesystem", "files", "fs-"]) {
        "folder"
    } else if has(&["sql", "postgres", "mongo", "duckdb", "database", "-db", "notes.db"]) {
        "database"
    } else if has(&["redis", "qdrant", "clickhouse", "vector", "layer"]) {
        "layers"
    } else if has(&["neo4j", "graph"]) {
        "share-2"
    } else if has(&["github", "git"]) {
        "git-branch"
    } else if has(&["fetch", "download"]) {
        "download"
    } else if has(&["search"]) {
        "search"
    } else if has(&["memory", "brain"]) {
        "brain"
    } else if has(&["context7", "docs", "book"]) {
        "book-open"
    } else if has(&["linear", "task", "todo", "issue"]) {
        "square-check-big"
    } else if remote || has(&["playwright", "browser", "puppeteer", "http", "web"]) {
        "globe"
    } else if has(&["time", "clock"]) {
        "history"
    } else {
        "plug"
    }
}

fn installed_json(m: &McpRust) -> String {
    let path = crate::app::tilde(&mcp::user_path());
    let mut out = json!({"path": path, "error": "", "count": 0, "servers": [], "broken": [], "project": null});
    match &m.user {
        Err(e) => {
            out["error"] = json!(format!(
                "{path} can't be read: {}. Fix the file in a text editor; LocalLM won't save over it until it reads again.",
                e.say()
            ));
        }
        Ok(list) => {
            out["count"] = json!(list.servers.len() + list.broken.len());
            out["servers"] = list
                .servers
                .iter()
                .map(|s| {
                    let target = s.target();
                    json!({
                        "key": format!("user:{}", s.name),
                        "name": s.name,
                        "icon": icon_of(&s.name, &target, s.kind().remote()),
                        "target": target,
                        "remote": s.kind().remote(),
                        "disabled": s.disabled,
                        "secrets": s.secrets(),
                        "problem": s.problem().unwrap_or_default(),
                        "envRefs": s.env_refs(),
                        "check": m.checks.get(&format!("user:{}", s.name)).map(run_json).unwrap_or(json!({})),
                    })
                })
                .collect();
            out["broken"] = list.broken.iter().map(|(n, why, _)| json!({"name": n, "why": why})).collect();
        }
    }
    if let Some(dir) = &m.project {
        let read = &m.proj.read;
        let base = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string());
        let mut files: Vec<&str> = read.servers.iter().map(|ps| ps.file.as_str()).chain(read.broken.iter().map(|b| b.1.as_str())).collect();
        files.dedup();
        let answers = m.answers.of(dir);
        let rows: Vec<Value> = m
            .proj
            .rows
            .iter()
            .map(|(ps, st)| {
                let target = ps.server.target();
                let at = answers.and_then(|a| a.get(&ps.server.name)).and_then(|a| a.at.clone()).unwrap_or_default();
                json!({
                    "key": format!("project:{}", ps.server.name),
                    "name": ps.server.name,
                    "icon": icon_of(&ps.server.name, &target, ps.server.kind().remote()),
                    "file": ps.file,
                    "target": target,
                    "standing": match st {
                        Standing::On => "on",
                        Standing::Off => "off",
                        Standing::New => "new",
                        Standing::Changed => "changed",
                        Standing::Unusable => "unusable",
                    },
                    "at": at,
                    "problem": ps.server.problem().unwrap_or_default(),
                    "check": m.checks.get(&format!("project:{}", ps.server.name)).map(run_json).unwrap_or(json!({})),
                })
            })
            .collect();
        if !read.is_empty() {
            let n = out["count"].as_u64().unwrap_or(0) + rows.len() as u64;
            out["count"] = json!(n);
            out["project"] = json!({
                "name": base,
                "dir": crate::app::tilde(dir),
                "files": files.join(", "),
                "rows": rows,
                "errors": read.errors.iter().map(|e| format!("{} can't be read: {}. None of its servers start.", e.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(), e.say())).collect::<Vec<_>>(),
                "broken": read.broken.iter().map(|(n, f, why)| json!({"name": n, "file": f, "why": why})).collect::<Vec<_>>(),
                "answersNote": m.answers_note.clone().map(|n| format!("Your earlier answers weren't used ({n}), so every server asks again.")).unwrap_or_default(),
            });
        }
    }
    out.to_string()
}

/// The sections On this machine shows: apps with servers or an error.
fn shown_sections(found: &[mcp::Found]) -> Vec<&mcp::Found> {
    found.iter().filter(|f| !f.servers.is_empty() || f.error.is_some()).collect()
}

fn machine_json(m: &McpRust) -> String {
    let found = m.found.as_deref().unwrap_or_default();
    let shown = shown_sections(found);
    let sections: Vec<Value> = shown
        .iter()
        .map(|f| {
            let servers: Vec<Value> = f
                .servers
                .iter()
                .map(|fs| {
                    let target = fs.server.target();
                    json!({
                        "name": fs.server.name,
                        "icon": icon_of(&fs.server.name, &target, fs.server.kind().remote()),
                        "target": target,
                        "remote": fs.server.kind().remote(),
                        "off": fs.server.disabled,
                        "secrets": fs.server.secrets(),
                        "notes": fs.notes,
                        "problem": fs.server.problem().unwrap_or_default(),
                        "added": m.list().is_some_and(|l| mcp::already_added(fs, l)),
                    })
                })
                .collect();
            json!({
                "app": f.app,
                "path": crate::app::tilde(&f.file),
                "scope": f.scope.clone().unwrap_or_default(),
                "error": f.error.clone().unwrap_or_default(),
                "servers": servers,
            })
        })
        .collect();
    // the apps it looked in and found nothing in
    // (another edition of an app already shown, "VS Code Insiders" beside "VS Code", isn't named)
    let mut nothing: Vec<String> = mcp::scanned_apps()
        .into_iter()
        .filter(|a| !shown.iter().any(|f| a.starts_with(f.app)))
        .map(str::to_string)
        .collect();
    if nothing.len() > 4 {
        let more = nothing.len() - 3;
        nothing.truncate(3);
        nothing.push(format!("{more} other apps"));
    }
    let count: usize = shown.iter().map(|f| f.servers.len()).sum();
    let offer = m.list().map(|l| offer_json(&shown, &sections, l)).unwrap_or(json!({"count": 0, "apps": "", "rows": []}));
    json!({"scanned": m.found.is_some(), "sections": sections, "nothing": and_list(&nothing), "count": count, "offer": offer}).to_string()
}

/// What an empty Installed tab offers of the servers found: how many, in which apps, and each one's
/// row as On this machine has it, with its app and its place there.
fn offer_json(shown: &[&mcp::Found], sections: &[Value], list: &mcp::UserList) -> Value {
    let at = mcp::to_offer(shown, list);
    let mut apps: Vec<&str> = vec![];
    for (i, _) in &at {
        if !apps.contains(&shown[*i].app) {
            apps.push(shown[*i].app);
        }
    }
    let rows: Vec<Value> = at.iter().map(|&(i, j)| json!({"app": shown[i].app, "section": i, "server": j, "row": sections[i]["servers"][j]})).collect();
    let more = apps.len().saturating_sub(2);
    let others = format!("{more} other apps");
    if apps.len() > 3 {
        apps.truncate(2);
        apps.push(&others);
    }
    json!({"count": rows.len(), "apps": and_list(&apps), "rows": rows})
}

/// "time and git", "a, b and c"
fn and_list<S: AsRef<str>>(names: &[S]) -> String {
    match names {
        [] => String::new(),
        [one] => one.as_ref().to_string(),
        [rest @ .., last] => format!("{} and {}", rest.iter().map(|s| s.as_ref()).collect::<Vec<_>>().join(", "), last.as_ref()),
    }
}

/// Who published a registry server: "io.github.modelcontextprotocol/postgres" → "modelcontextprotocol".
fn publisher(e: &mcp::Entry) -> String {
    let ns = e.name.split('/').next().unwrap_or_default();
    ns.rsplit('.').next().unwrap_or(ns).to_string()
}

fn short_title(e: &mcp::Entry) -> String {
    if e.title.is_empty() { mcp::short_name(e) } else { e.title.clone() }
}

fn catalog_json(m: &McpRust) -> String {
    let list = m.list();
    let results: Vec<Value> = m
        .cat
        .results
        .iter()
        .enumerate()
        .map(|(n, e)| {
            let way = e.ways.iter().find(|w| w.unsupported().is_none());
            // what it runs, as the Install dialog shows it before anything is filled in
            let target = way
                .and_then(|w| {
                    let (fields, args) = w.fields();
                    let mut v = BTreeMap::new();
                    for f in fields.iter().filter(|f| f.required && f.default.is_none()) {
                        v.insert(f.name.clone(), format!("<{}>", f.name));
                    }
                    for a in args.iter().filter(|a| a.required && a.name.is_some()) {
                        v.insert(a.label(), format!("<{}>", a.name.as_deref().unwrap_or("value").trim_start_matches('-')));
                    }
                    w.to_server("x", &v).ok()
                })
                .map(|s| {
                    // a positional value left to fill in isn't shown in the list
                    s.target()
                })
                .unwrap_or_default();
            let in_list = list.is_some_and(|l| {
                l.servers.iter().any(|s| match way {
                    Some(mcp::Way::Package { identifier, .. }) => s.args.iter().any(|a| a == identifier || a.starts_with(&format!("{identifier}@")) || a.starts_with(&format!("{identifier}=="))),
                    Some(mcp::Way::Remote { url, .. }) => s.url == *url,
                    None => false,
                })
            });
            json!({
                "n": n,
                "title": short_title(e),
                "name": e.name,
                "publisher": publisher(e),
                "description": e.description,
                "target": target,
                "icon": icon_of(&e.name, &format!("{} {}", target, e.description), way.is_some_and(|w| matches!(w, mcp::Way::Remote { .. }))),
                "inList": in_list,
                "installable": way.is_some() && m.user.is_ok(),
                "why": if way.is_some() { String::new() } else { e.ways.iter().find_map(|w| w.unsupported()).unwrap_or_else(|| "It has no way to run that LocalLM supports.".into()) },
            })
        })
        .collect();
    json!({
        "query": m.cat.query,
        "loading": m.cat.loading,
        "error": m.cat.error.clone().unwrap_or_default(),
        "results": results,
        "more": m.cat.next.is_some(),
        "shown": m.cat.shown,
    })
    .to_string()
}

/// What installing a way means, in words, and the program it still needs ("" if none).
fn install_words(w: &mcp::Way) -> (String, String) {
    let what = match w {
        mcp::Way::Package { registry, runtime, .. } => {
            let from = match registry.as_str() {
                "npm" => "npm",
                "pypi" => "PyPI",
                "oci" => "its container registry",
                other => other,
            };
            format!("This adds the server to your list. The first time it starts, {runtime} downloads the package from {from} and runs it on this computer.")
        }
        mcp::Way::Remote { url, .. } => format!("This adds the server to your list. Nothing runs on this computer: the agent sends requests to {}.", mcp::mask_url(url)),
    };
    let need = match w.program().filter(|p| !mcp::have_program(p)) {
        Some(p) => {
            let need = match p {
                "npx" => "Node.js",
                "uvx" => "uv",
                "docker" => "Docker",
                other => other,
            };
            format!("{p} isn't installed on this computer, so this server won't start until you install {need}.")
        }
        None => String::new(),
    };
    (what, need)
}

fn values_of(values: &QString) -> BTreeMap<String, String> {
    serde_json::from_str::<BTreeMap<String, String>>(&values.to_string()).unwrap_or_default()
}

/// The editor's fields for a server.
fn editor_json(s: &Server, old: Option<&str>) -> Value {
    let pairs = |m: &BTreeMap<String, String>| m.iter().map(|(k, v)| json!({"key": k, "value": v, "secret": mcp::looks_secret(k) || mcp::looks_secret(v)})).collect::<Vec<_>>();
    json!({
        "old": old.unwrap_or_default(),
        "name": s.name,
        "remote": s.kind().remote(),
        "sse": s.kind() == Kind::Sse,
        "command": s.command,
        "args": join_args(&s.args),
        "env": pairs(&s.env),
        "url": s.url,
        "headers": pairs(&s.headers),
        "timeout": s.timeout_secs.map(|t| t.to_string()).unwrap_or_default(),
        "disabled": s.disabled,
        "extra": Value::Object(s.extra.clone()),
    })
}

/// The server the editor's fields make, or what's wrong with them.
fn from_editor(v: &Value) -> Result<Server, String> {
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    let remote = v["remote"].as_bool().unwrap_or(false);
    let map = |k: &str, what: &str| -> Result<BTreeMap<String, String>, String> {
        let mut m = BTreeMap::new();
        for p in v[k].as_array().into_iter().flatten() {
            let key = p["key"].as_str().unwrap_or_default().trim().to_string();
            let value = p["value"].as_str().unwrap_or_default().to_string();
            if key.is_empty() && value.is_empty() {
                continue;
            }
            if key.is_empty() {
                return Err(format!("A {what} has a value but no name."));
            }
            m.insert(key, value);
        }
        Ok(m)
    };
    let timeout = match s("timeout").trim() {
        "" => None,
        t => Some(t.parse::<u64>().ok().filter(|n| *n > 0).ok_or("The timeout must be a whole number of seconds.")?),
    };
    let server = Server {
        name: s("name").trim().to_string(),
        kind: match (remote, v["sse"].as_bool().unwrap_or(false)) {
            (false, _) => Kind::Stdio,
            (true, false) => Kind::Http,
            (true, true) => Kind::Sse,
        },
        command: if remote { String::new() } else { s("command").trim().to_string() },
        args: if remote { vec![] } else { split_args(&s("args"))? },
        env: if remote { BTreeMap::new() } else { map("env", "variable")? },
        url: if remote { s("url").trim().to_string() } else { String::new() },
        headers: if remote { map("headers", "header")? } else { BTreeMap::new() },
        disabled: v["disabled"].as_bool().unwrap_or(false),
        timeout_secs: timeout,
        extra: v["extra"].as_object().cloned().unwrap_or_else(Map::new),
    };
    match server.problem() {
        Some(p) => Err(p),
        None => Ok(server),
    }
}

/// The arguments as one line, quoted where they need it (`split_args` reads it back).
fn join_args(args: &[String]) -> String {
    args.iter().map(|a| mcp::quote(a)).collect::<Vec<_>>().join(" ")
}

/// A line of arguments as a shell splits it: spaces between words, '…' and "…" quote, \ escapes
/// the next character (outside '…').
fn split_args(line: &str) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut word = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if word {
                    out.push(std::mem::take(&mut cur));
                    word = false;
                }
            }
            '\'' => {
                word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => cur.push(c),
                        None => return Err("An argument has a ' that isn't closed.".into()),
                    }
                }
            }
            '"' => {
                word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c) if c == '"' || c == '\\' => cur.push(c),
                            Some(c) => {
                                cur.push('\\');
                                cur.push(c);
                            }
                            None => return Err("An argument has a \" that isn't closed.".into()),
                        },
                        Some(c) => cur.push(c),
                        None => return Err("An argument has a \" that isn't closed.".into()),
                    }
                }
            }
            '\\' => {
                word = true;
                if let Some(c) = chars.next() {
                    cur.push(c);
                }
            }
            c => {
                word = true;
                cur.push(c);
            }
        }
    }
    if word {
        out.push(cur);
    }
    Ok(out)
}

/// The server Check probes: the one given, or under test the stand-in in the fake home, named
/// after it (nothing it names is run, and nothing remote is reached).
fn checked(s: Server) -> Server {
    if !testing() {
        return s;
    }
    let path = stand_in_path();
    Server::stdio(&s.name, &path.to_string_lossy(), &[&s.name])
}

/// A page of the registry: the real one, or under test the file `LLM_PANEL_MCP_CATALOG` (its
/// servers whose name or description has the words), never the network.
fn registry_page(query: &str, cursor: Option<&str>) -> Result<(Vec<mcp::Entry>, Option<String>), String> {
    let fixture = std::env::var_os("LLM_PANEL_MCP_CATALOG").map(PathBuf::from);
    if fixture.is_none() && testing() {
        return Err("Under test the catalog is read from LLM_PANEL_MCP_CATALOG, and that isn't set.".into());
    }
    let Some(f) = fixture else { return mcp::search(query, cursor) };
    if testing() {
        // as slow as a real answer, so the page shows it loading
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    let text = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let (entries, next) = mcp::parse_page(&v);
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let hit = |e: &mcp::Entry| {
        let hay = format!("{} {} {}", e.name, e.title, e.description).to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str()))
    };
    Ok((entries.into_iter().filter(hit).collect(), next.filter(|_| cursor.is_none() && words.is_empty())))
}

/// (Named `npx`, as most servers' commands are, so a failure reads as one of theirs would.)
fn stand_in_path() -> PathBuf {
    llm_panel_engine::store::root().join("test-bin").join("npx")
}

/// Under test: a stand-in MCP server in the fake home, given the server's name. It answers
/// `initialize` and `tools/list` on stdio as the real ones would: `filesystem` lists 14 tools,
/// `fetch` one, `sqlite` takes 30 s, a server whose name has `playwright` or `fail` doesn't start,
/// any other lists three.
fn write_stand_in_server() {
    const SCRIPT: &str = r#"#!/bin/sh
# Test only (LocalLM's Qt app, fake home): stands in for an MCP server named $1.
name="$1"
case "$name" in
  *playwright*|*fail*)
    sleep 1
    echo 'npm warn exec The following package was not found and will be installed' >&2
    echo '"browser not installed"' >&2
    exit 1 ;;
  *sqlite*) sleep 30 ;;
  *) sleep 1 ;;
esac
case "$name" in
  *filesystem*) tools="read_file read_multiple_files write_file edit_file create_directory list_directory list_directory_with_sizes directory_tree move_file search_files get_file_info list_allowed_directories read_text_file read_media_file" ;;
  *fetch*) tools="fetch" ;;
  *) tools="first second third" ;;
esac
list=""
for t in $tools; do list="$list${list:+,}{\"name\":\"$t\",\"inputSchema\":{\"type\":\"object\"}}"; done
read -r line
echo "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"$name\",\"version\":\"1.0.0\"}}}"
read -r line
read -r line
echo "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[$list]}}"
cat > /dev/null
"#;
    let p = stand_in_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if std::fs::write(&p, SCRIPT).is_ok() {
        let _ = llm_panel_engine::platform::fs::set_mode(&p, 0o755);
    }
}

#[cfg(test)]
mod tests {
    use super::{McpRust, and_list, from_editor, icon_of, join_args, machine_json, mcp, project_of, split_args, switched};
    use serde_json::json;

    /// A server added by hand while the page is open stays when a switch is used; a list being
    /// edited, that doesn't read, isn't touched.
    #[test]
    fn a_change_starts_from_the_file_as_it_is_now() {
        let path = mcp::user_path();
        let home = std::env::var("HOME").unwrap_or_default();
        assert!(!llm_panel_engine::platform::user::real_home().is_some_and(|h| h.trim_end_matches('/') == home.trim_end_matches('/')), "run under a fake HOME");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"mcpServers": {"a": {"command": "a"}}}"#).unwrap();
        mcp::save_user(&switched("a", false).unwrap()).unwrap();
        // (an editor)
        std::fs::write(&path, r#"{"mcpServers": {"a": {"command": "a", "args": ["new"]}, "b": {"command": "b"}}, "mine": 1}"#).unwrap();
        mcp::save_user(&switched("a", false).unwrap()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v, json!({"mcpServers": {"a": {"command": "a", "args": ["new"], "disabled": true}, "b": {"command": "b"}}, "mine": 1}));
        std::fs::write(&path, r#"{"mcpServers": {"a": "#).unwrap();
        assert!(switched("a", true).is_none());
        let _ = std::fs::remove_file(&path);
    }

    /// An empty list says what other apps have: how many, where, and rows that Add finds again; what
    /// a server carries in its environment and headers isn't in what the window gets.
    #[test]
    fn an_empty_list_offers_what_other_apps_have() {
        let h = std::env::temp_dir().join(format!("lp-mcp-offer-{}", std::process::id()));
        let write = |rel: &str, v: serde_json::Value| {
            std::fs::create_dir_all(h.join(rel).parent().unwrap()).unwrap();
            std::fs::write(h.join(rel), v.to_string()).unwrap();
        };
        let page = |user: mcp::UserList| {
            let mut m = McpRust::default();
            m.user = Ok(user);
            m.found = Some(mcp::scan(&h, None));
            let text = machine_json(&m);
            assert!(!text.contains("s3cret"), "{text}");
            (serde_json::from_str::<serde_json::Value>(&text).unwrap(), m)
        };
        write(".cursor/mcp.json", json!({}));
        let (v, _) = page(Default::default());
        assert_eq!((&v["scanned"], &v["count"], &v["offer"]["count"]), (&json!(true), &json!(0), &json!(0)));
        write(".claude.json", json!({"mcpServers": {
            "local": {"command": "uvx", "args": ["x"], "env": {"TOKEN": "s3cret"}},
            "pixels": {"type": "http", "url": "https://api.example/mcp", "headers": {"Authorization": "Bearer s3cret"}},
        }}));
        let (v, m) = page(Default::default());
        assert_eq!((&v["offer"]["count"], &v["offer"]["apps"]), (&json!(2), &json!("Claude Code")));
        let row = &v["offer"]["rows"][1];
        let at = |k: &str| row[k].as_u64().unwrap() as usize;
        let s = &super::shown_sections(m.found.as_ref().unwrap())[at("section")].servers[at("server")];
        assert_eq!((row["row"]["name"].as_str(), s.server.headers["Authorization"].as_str()), (Some("pixels"), "Bearer s3cret"));
        // one added: the other is left, and both stay on the other tab
        let mut list = mcp::UserList::default();
        list.put(None, mcp::copy_found(s, &list));
        let (v, _) = page(list);
        assert_eq!((&v["count"], &v["offer"]["count"], &v["offer"]["rows"][0]["row"]["name"]), (&json!(2), &json!(1), &json!("local")));
        // many apps: two of them by name
        let one = |n: &str| json!({"mcpServers": {n: {"command": n}}});
        write(".cursor/mcp.json", one("a"));
        write(".codeium/windsurf/mcp_config.json", one("b"));
        assert_eq!(page(Default::default()).0["offer"]["apps"], "Claude Code, Cursor and Windsurf");
        write(".lmstudio/mcp.json", one("c"));
        assert_eq!(page(Default::default()).0["offer"]["apps"], "Claude Code, Cursor and 2 other apps");
        let _ = std::fs::remove_dir_all(&h);
    }

    #[test]
    fn the_page_shows_the_code_screens_project() {
        let d = std::env::temp_dir().join(format!("lp-mcp-project-{}", std::process::id()));
        let (tool, code) = (d.join("tool"), d.join("code"));
        std::fs::create_dir_all(&tool).unwrap();
        std::fs::create_dir_all(&code).unwrap();
        let name = |p: &std::path::Path| p.to_string_lossy().into_owned();
        let s = llm_panel_engine::store::Settings { code_projects: vec![name(&code)], recent: vec![name(&tool)], ..Default::default() };
        assert_eq!(project_of(&s), Some(code.clone()));
        // gone, or none yet: the last one from Tools
        std::fs::remove_dir(&code).unwrap();
        assert_eq!(project_of(&s), Some(tool));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn arguments_read_back_as_they_were_written() {
        for args in [vec!["-y", "@modelcontextprotocol/server-filesystem", "~/code"], vec!["--db-path", "/my data/notes.db", "it's", ""], vec![]] {
            let args: Vec<String> = args.into_iter().map(String::from).collect();
            assert_eq!(split_args(&join_args(&args)).unwrap(), args, "{}", join_args(&args));
        }
        assert_eq!(split_args(r#"run -e "A B" 'c d' e\ f"#).unwrap(), ["run", "-e", "A B", "c d", "e f"]);
        assert!(split_args("say 'unclosed").is_err());
    }

    #[test]
    fn the_editor_makes_the_server_it_shows() {
        let v = json!({"name": " files ", "remote": false, "command": "npx", "args": "-y @x/y ~/code",
                       "env": [{"key": "NODE_OPTIONS", "value": "--max-old-space-size=512"}, {"key": "", "value": ""}], "timeout": ""});
        let s = from_editor(&v).unwrap();
        assert_eq!((s.name.as_str(), s.command.as_str(), s.args.len(), s.env.len()), ("files", "npx", 3, 1));
        assert!(from_editor(&json!({"name": "a", "command": "npx", "env": [{"key": "", "value": "x"}]})).unwrap_err().contains("no name"));
        assert!(from_editor(&json!({"name": "a", "command": "npx", "timeout": "soon"})).unwrap_err().contains("whole number"));
        let r = from_editor(&json!({"name": "r", "remote": true, "sse": true, "url": "https://example.com/sse", "command": "ignored"})).unwrap();
        assert_eq!((r.command.as_str(), r.kind), ("", llm_panel_engine::mcp::Kind::Sse));
    }

    #[test]
    fn rows_get_the_designs_icons_and_words() {
        assert_eq!(icon_of("filesystem", "npx -y @modelcontextprotocol/server-filesystem ~/code", false), "folder");
        assert_eq!(icon_of("sqlite", "uvx mcp-server-sqlite --db-path ~/data/notes.db", false), "database");
        assert_eq!(icon_of("playwright", "npx -y @playwright/mcp@latest --headless", false), "globe");
        assert_eq!(icon_of("github", "docker run -i --rm ghcr.io/github/github-mcp-server", false), "git-branch");
        assert_eq!(icon_of("fetch", "uvx mcp-server-fetch", false), "download");
        assert_eq!(and_list(&["time", "git"]), "time and git");
        assert_eq!(and_list(&["OpenCode", "Windsurf", "Codex"]), "OpenCode, Windsurf and Codex");
    }
}
