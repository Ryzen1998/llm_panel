//! The MCP page of the Code screen: the MCP servers the coding agent may use. Three tabs:
//! **Installed** (the user's list in `~/local-llm/mcp.json`, and the open project's own servers
//! with the user's answer for each), **On this machine** (servers other apps set up, read-only,
//! secrets masked; Add copies one in) and **Catalog** (the official MCP Registry, fetched only when
//! the tab is opened; Install shows the exact command and adds nothing until the user says so).
//! The editor adds or changes one server; Check connects to it once with `jcode mcp test`.
//! State and drawing only: the data and its files are `mcp.rs`.
use crate::agent::ToolInfo;
use crate::mcp::{self, Kind, Server, Standing};
use crate::memory_ui::switch;
use crate::theme::{self, icon};
use egui::{Align, Color32, CornerRadius, FontId, Frame, Key, Label, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Phosphor icons used here.
pub mod ic {
    pub const BACK: &str = "\u{E058}"; // arrow-left
    pub const PLUG: &str = "\u{E946}"; // plug
    pub const MACHINE: &str = "\u{E560}"; // desktop
    pub const CATALOG: &str = "\u{E390}"; // package
    pub const INSTALL: &str = "\u{E20C}"; // download-simple
    pub const KEY: &str = "\u{E2D6}"; // key
    pub const RESCAN: &str = "\u{E036}"; // arrow-clockwise
    pub const FAILED: &str = "\u{E4F8}"; // x-circle
    pub const OK: &str = "\u{E184}"; // check-circle
    pub const INFO: &str = "\u{E2CE}"; // info
    pub const PASTE: &str = "\u{E198}"; // clipboard-text
    pub const GLOBE: &str = "\u{E288}"; // globe
    pub const LINK: &str = "\u{E2E2}"; // link
}

/// How wide the page's column is at most.
const WIDTH: f32 = 780.0;

/// What the page asks of the Code screen.
pub enum PageOut {
    Close,
    /// The servers or the answers changed (the screen updates its counts and the project card).
    Changed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Installed,
    Machine,
    Catalog,
}

/// The open session, as jcode reported it.
#[derive(Default)]
pub struct Live<'a> {
    pub session: bool,
    /// The MCP tools the session's model is offered.
    pub tools: &'a [ToolInfo],
    /// (tools, servers that failed), once the session's servers have started.
    pub ready: Option<&'a (usize, Vec<String>)>,
}

/// A Check of one server, running or done.
enum Check {
    Running { rx: Receiver<mcp::Checked>, cancel: Arc<AtomicBool>, t0: Instant },
    Done(mcp::Checked),
}

impl Check {
    fn start(ctx: &egui::Context, jcode: &Path, server: Server) -> Check {
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (c2, ctx, jcode) = (cancel.clone(), ctx.clone(), jcode.to_path_buf());
        let _ = std::thread::Builder::new().name("mcp-check".into()).spawn(move || {
            let (k, v) = crate::jcode::helper_tag();
            let _ = tx.send(mcp::check(&jcode, &server, (k, &v), &c2));
            ctx.request_repaint();
        });
        Check::Running { rx, cancel, t0: Instant::now() }
    }

    fn poll(&mut self) {
        if let Check::Running { rx, .. } = self {
            match rx.try_recv() {
                Ok(c) => *self = Check::Done(c),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => *self = Check::Done(mcp::Checked { ok: false, server: None, tools: vec![], message: "The check stopped.".into() }),
            }
        }
    }

    fn stop(&self) {
        if let Check::Running { cancel, .. } = self {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// A name and value, as edited (env variables, headers, values to fill in).
#[derive(Clone, Default)]
struct Pair {
    key: String,
    value: String,
}

/// Adding or changing one server.
struct Editor {
    /// The name it had (None: a new server).
    old: Option<String>,
    name: String,
    remote: bool,
    sse: bool,
    command: String,
    /// One per line.
    args: String,
    env: Vec<Pair>,
    url: String,
    headers: Vec<Pair>,
    timeout: String,
    disabled: bool,
    extra: Map<String, Value>,
    show_values: bool,
    error: Option<String>,
    check: Option<Check>,
    focus: bool,
}

impl Editor {
    fn new(s: &Server, old: Option<String>) -> Editor {
        let pairs = |m: &BTreeMap<String, String>| m.iter().map(|(k, v)| Pair { key: k.clone(), value: v.clone() }).collect();
        Editor {
            old,
            name: s.name.clone(),
            remote: s.kind().remote(),
            sse: s.kind() == Kind::Sse,
            command: s.command.clone(),
            args: s.args.join("\n"),
            env: pairs(&s.env),
            url: s.url.clone(),
            headers: pairs(&s.headers),
            timeout: s.timeout_secs.map(|t| t.to_string()).unwrap_or_default(),
            disabled: s.disabled,
            extra: s.extra.clone(),
            show_values: false,
            error: None,
            check: None,
            focus: true,
        }
    }

    fn server(&self) -> Result<Server, String> {
        let map = |v: &[Pair], what: &str| -> Result<BTreeMap<String, String>, String> {
            let mut m = BTreeMap::new();
            for p in v.iter().filter(|p| !p.key.trim().is_empty() || !p.value.is_empty()) {
                if p.key.trim().is_empty() {
                    return Err(format!("A {what} has a value but no name."));
                }
                m.insert(p.key.trim().to_string(), p.value.clone());
            }
            Ok(m)
        };
        let timeout = match self.timeout.trim() {
            "" => None,
            t => Some(t.parse::<u64>().ok().filter(|n| *n > 0).ok_or("The timeout must be a whole number of seconds.")?),
        };
        let s = Server {
            name: self.name.trim().to_string(),
            kind: match (self.remote, self.sse) {
                (false, _) => Kind::Stdio,
                (true, false) => Kind::Http,
                (true, true) => Kind::Sse,
            },
            command: if self.remote { String::new() } else { self.command.trim().to_string() },
            args: if self.remote { vec![] } else { self.args.lines().map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect() },
            env: if self.remote { BTreeMap::new() } else { map(&self.env, "variable")? },
            url: if self.remote { self.url.trim().to_string() } else { String::new() },
            headers: if self.remote { map(&self.headers, "header")? } else { BTreeMap::new() },
            disabled: self.disabled,
            timeout_secs: timeout,
            extra: self.extra.clone(),
        };
        match s.problem() {
            Some(p) => Err(p),
            None => Ok(s),
        }
    }
}

/// Pasting a server's settings from its README.
#[derive(Default)]
struct Paste {
    text: String,
    error: Option<String>,
    focus: bool,
}

/// The Catalog tab: a search of the MCP Registry.
#[derive(Default)]
struct Catalog {
    query: String,
    /// The query the results are for.
    shown: Option<String>,
    results: Vec<mcp::Entry>,
    next: Option<String>,
    loading: Option<(Receiver<Result<(Vec<mcp::Entry>, Option<String>), String>>, bool)>,
    error: Option<String>,
    /// When the query was last edited (searched after a pause).
    typed: Option<Instant>,
}

/// Installing an entry of the catalog: its way, a name, and the values to fill in.
struct Install {
    entry: mcp::Entry,
    way: usize,
    name: String,
    values: BTreeMap<String, String>,
    show_values: bool,
    /// Show the settings that may be left empty.
    optional: bool,
    error: Option<String>,
}

pub struct McpPage {
    ctx: egui::Context,
    pub tab: Tab,
    project: Option<PathBuf>,
    /// jcode's launcher, for Check; None when it isn't installed.
    jcode: Option<PathBuf>,
    /// The installed jcode leaves a project's own MCP files alone (None: not known yet).
    switch: Option<bool>,
    user: Result<mcp::UserList, mcp::FileError>,
    answers: mcp::Answers,
    /// Why mcp-projects.json was ignored, if it was.
    answers_note: Option<String>,
    proj: mcp::ProjectState,
    /// Checks of servers on the user's list, by name.
    checks: HashMap<String, Check>,
    editor: Option<Editor>,
    paste: Option<Paste>,
    /// The server whose Remove waits for a yes.
    removing: Option<String>,
    found: Option<Vec<mcp::Found>>,
    catalog: Catalog,
    install: Option<Install>,
    /// A line about the last save.
    status: Option<(String, Color32)>,
    outs: Vec<PageOut>,
}

impl McpPage {
    pub fn open(ctx: &egui::Context, project: Option<&str>, switch: Option<bool>) -> McpPage {
        let paths = crate::jcode::Paths::new();
        let mut p = McpPage {
            ctx: ctx.clone(),
            tab: Tab::Installed,
            project: project.map(PathBuf::from),
            jcode: paths.installed().then(|| paths.exe()),
            switch,
            user: Ok(mcp::UserList::default()),
            answers: mcp::Answers::default(),
            answers_note: None,
            proj: mcp::ProjectState::default(),
            checks: HashMap::new(),
            editor: None,
            paste: None,
            removing: None,
            found: None,
            catalog: Catalog::default(),
            install: None,
            status: None,
            outs: vec![],
        };
        p.reload();
        p
    }

    /// Reads the user's list, the answers and the project's own servers again.
    pub fn reload(&mut self) {
        self.user = mcp::load_user();
        let (answers, note) = mcp::load_answers();
        self.answers = answers;
        self.answers_note = note;
        self.proj = self.project.as_deref().map(|d| mcp::ProjectState::load(d, &self.answers)).unwrap_or_default();
    }

    pub fn set_switch(&mut self, switch: Option<bool>) {
        self.switch = switch;
    }

    /// Stops what runs in the background (checks, a catalog search).
    pub fn stop(&mut self) {
        for c in self.checks.values() {
            c.stop();
        }
        if let Some(c) = self.editor.as_ref().and_then(|e| e.check.as_ref()) {
            c.stop();
        }
    }

    fn save(&mut self, list: mcp::UserList, said: String) -> bool {
        match mcp::save_user(&list) {
            Ok(()) => {
                self.user = Ok(list);
                self.status = Some((said, theme::OK));
                self.outs.push(PageOut::Changed);
                true
            }
            Err(e) => {
                self.status = Some((e, theme::ERR));
                false
            }
        }
    }

    fn list(&self) -> Option<&mcp::UserList> {
        self.user.as_ref().ok()
    }

    fn set_answer(&mut self, i: usize, on: bool) {
        let Some(dir) = self.project.clone() else { return };
        let Some((ps, _)) = self.proj.rows.get(i).cloned() else { return };
        self.answers.set(&dir, &ps, on);
        match mcp::save_answers(&self.answers) {
            Ok(()) => {
                self.status = Some((format!("{} is {} for this project.", ps.server.name, if on { "allowed" } else { "not allowed" }), theme::OK));
                self.outs.push(PageOut::Changed);
            }
            Err(e) => self.status = Some((e, theme::ERR)),
        }
        self.reload();
    }

    fn start_check(&mut self, name: &str) {
        let (Some(jcode), Some(s)) = (self.jcode.clone(), self.list().and_then(|l| l.get(name)).cloned()) else { return };
        if let Some(old) = self.checks.insert(name.to_string(), Check::start(&self.ctx, &jcode, s)) {
            old.stop();
        }
    }

    fn search(&mut self, more: bool) {
        let q = self.catalog.query.trim().to_string();
        let cursor = if more { self.catalog.next.clone() } else { None };
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let fixture = std::env::var_os("LLM_PANEL_MCP_CATALOG").map(PathBuf::from);
        let _ = std::thread::Builder::new().name("mcp-registry".into()).spawn(move || {
            let r = match fixture {
                // screenshots: a saved page instead of the registry
                Some(f) => std::fs::read_to_string(&f)
                    .map_err(|e| e.to_string())
                    .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))
                    .map(|v| mcp::parse_page(&v)),
                None => mcp::search(&q, cursor.as_deref()),
            };
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.catalog.loading = Some((rx, more));
        self.catalog.error = None;
        self.catalog.shown = Some(self.catalog.query.trim().to_string());
    }

    fn poll(&mut self) {
        for c in self.checks.values_mut() {
            c.poll();
        }
        if let Some(c) = self.editor.as_mut().and_then(|e| e.check.as_mut()) {
            c.poll();
        }
        if let Some((rx, more)) = &self.catalog.loading {
            let more = *more;
            match rx.try_recv() {
                Ok(Ok((entries, next))) => {
                    if !more {
                        self.catalog.results.clear();
                    }
                    self.catalog.results.extend(entries);
                    self.catalog.next = next;
                    self.catalog.loading = None;
                }
                Ok(Err(e)) => {
                    self.catalog.error = Some(e);
                    self.catalog.loading = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.catalog.loading = None,
            }
        }
        // searched after a pause in typing
        if self.catalog.typed.is_some_and(|t| t.elapsed() > Duration::from_millis(450)) {
            self.catalog.typed = None;
            if self.catalog.shown.as_deref() != Some(self.catalog.query.trim()) {
                self.search(false);
            }
        }
    }

    pub fn running(&self) -> bool {
        self.checks.values().any(|c| matches!(c, Check::Running { .. }))
            || self.editor.as_ref().is_some_and(|e| matches!(e.check, Some(Check::Running { .. })))
            || self.catalog.loading.is_some()
    }

    fn open_tab(&mut self, t: Tab) {
        self.tab = t;
        self.editor = None;
        self.paste = None;
        self.install = None;
        match t {
            Tab::Machine if self.found.is_none() => self.scan(),
            Tab::Catalog if self.catalog.shown.is_none() && self.catalog.loading.is_none() => self.search(false),
            _ => {}
        }
    }

    fn scan(&mut self) {
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        self.found = Some(mcp::scan(&home, self.project.as_deref()));
    }

    fn free_name(&self, base: &str) -> String {
        let list = self.list();
        mcp::free_name(base, &|n| list.is_some_and(|l| l.has(n)))
    }

    /// Screenshot hook: `MCPTAB:machine`, `MCPEDIT:<name>` or `MCPEDIT:new`, `MCPCHECK:<name>`,
    /// `MCPPASTE:<json>`, `MCPINSTALL:<n>`, `MCPSEARCH:<text>`. Returns false to be asked again.
    pub fn test_step(&mut self, cmd: &str, arg: &str) -> bool {
        match cmd {
            "MCPTAB" => self.open_tab(match arg {
                "machine" => Tab::Machine,
                "catalog" => Tab::Catalog,
                _ => Tab::Installed,
            }),
            "MCPEDIT" => {
                self.open_tab(Tab::Installed);
                let s = if arg == "new" { None } else { self.list().and_then(|l| l.get(arg)).cloned() };
                self.editor = Some(match s {
                    Some(s) => Editor::new(&s, Some(s.name.clone())),
                    None => Editor::new(&Server::stdio("", "", &[]), None),
                });
            }
            "MCPCHECK" => match self.editor.as_mut() {
                Some(e) if arg.is_empty() => {
                    if let (Ok(s), Some(j)) = (e.server(), self.jcode.as_ref()) {
                        e.check = Some(Check::start(&self.ctx, j, s));
                    }
                }
                _ => self.start_check(arg),
            },
            "MCPPASTE" => {
                self.open_tab(Tab::Installed);
                self.paste = Some(Paste { text: arg.to_string(), error: None, focus: false });
            }
            "MCPSEARCH" => {
                self.open_tab(Tab::Catalog);
                self.catalog.query = arg.to_string();
                self.search(false);
            }
            // a project server's switch, as on the Installed tab: MCPPROJECT:docs:on
            "MCPPROJECT" => {
                self.open_tab(Tab::Installed);
                let (name, on) = arg.split_once(':').unwrap_or((arg, "on"));
                if let Some(i) = self.proj.rows.iter().position(|(ps, _)| ps.server.name == name) {
                    self.set_answer(i, on == "on");
                }
            }
            "MCPINSTALL" => {
                if self.catalog.loading.is_some() || self.catalog.results.is_empty() {
                    return self.catalog.loading.is_none() && self.catalog.shown.is_some();
                }
                let n = arg.parse::<usize>().unwrap_or(0).min(self.catalog.results.len() - 1);
                self.start_install(n);
            }
            "UNTIL" => {
                return match arg {
                    "checked" => !self.running(),
                    "catalog" => self.catalog.loading.is_none() && self.catalog.shown.is_some(),
                    _ => true,
                };
            }
            _ => {}
        }
        true
    }

    fn start_install(&mut self, n: usize) {
        let Some(entry) = self.catalog.results.get(n).cloned() else { return };
        let way = entry.ways.iter().position(|w| w.unsupported().is_none()).unwrap_or(0);
        let name = self.free_name(&mcp::short_name(&entry));
        self.install = Some(Install { entry, way, name, values: BTreeMap::new(), show_values: false, optional: false, error: None });
    }

    // ================================================================ drawing

    pub fn ui(&mut self, ui: &mut Ui, sizes: (f32, f32, f32), live: &Live) -> Vec<PageOut> {
        self.poll();
        if self.running() {
            self.ctx.request_repaint_after(Duration::from_millis(120));
        }
        let (body, ui_sz, small) = sizes;
        if ui.input(|i| i.key_pressed(Key::Escape)) && !ui.ctx().egui_wants_keyboard_input() {
            if self.editor.is_some() || self.paste.is_some() || self.install.is_some() {
                self.editor = None;
                self.paste = None;
                self.install = None;
            } else {
                self.outs.push(PageOut::Close);
            }
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt("mcp-page").show(ui, |ui| {
            let w = (ui.available_width() - 48.0).min(WIDTH);
            let pad = ((ui.available_width() - w) / 2.0).max(0.0);
            ui.add_space(14.0);
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    self.header(ui, body, ui_sz, small);
                    ui.add_space(6.0);
                    if self.editor.is_some() {
                        self.editor_ui(ui, ui_sz, small);
                    } else if self.paste.is_some() {
                        self.paste_ui(ui, ui_sz, small);
                    } else if self.install.is_some() {
                        self.install_ui(ui, ui_sz, small);
                    } else {
                        match self.tab {
                            Tab::Installed => self.installed(ui, ui_sz, small, live),
                            Tab::Machine => self.machine(ui, ui_sz, small),
                            Tab::Catalog => self.catalog_ui(ui, ui_sz, small),
                        }
                    }
                    ui.add_space(28.0);
                });
            });
        });
        std::mem::take(&mut self.outs)
    }

    fn header(&mut self, ui: &mut Ui, body: f32, ui_sz: f32, small: f32) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if theme::icon_btn(ui, ic::BACK, 30.0).on_hover_text("Back to the session (Esc)").clicked() {
                self.outs.push(PageOut::Close);
            }
            ui.add(Label::new(RichText::new("MCP servers").font(theme::semibold(body + 5.0)).color(theme::STRONG)).selectable(false));
        });
        note(ui, "Tools from MCP servers the coding agent can use. Only the servers set up here are given to it, and your approval mode applies to their tools.", ui_sz, theme::MUTED);
        ui.add_space(6.0);
        let n = self.list().map(|l| l.servers.len() + l.broken.len()).unwrap_or(0);
        let installed = if n > 0 { format!("{}  Installed  {n}", ic::PLUG) } else { format!("{}  Installed", ic::PLUG) };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (t, label, tip) in [
                (Tab::Installed, installed.as_str(), "Your servers, and this project's own"),
                (Tab::Machine, &*format!("{}  On this machine", ic::MACHINE), "Servers other apps on this computer have set up"),
                (Tab::Catalog, &*format!("{}  Catalog", ic::CATALOG), "The official MCP Registry"),
            ] {
                if theme::flat_btn(ui, label, ui_sz, 30.0, true, self.tab == t && self.editor.is_none() && self.paste.is_none() && self.install.is_none()).on_hover_text(tip).clicked() {
                    self.open_tab(t);
                }
            }
        });
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(r, 0.0, theme::BORDER);
        if let Some((text, color)) = self.status.clone() {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let glyph = if color == theme::ERR { icon::WARNING } else { ic::OK };
                ui.add(Label::new(RichText::new(format!("{glyph}  {text}")).size(small).color(color)).wrap().selectable(true));
            });
        }
        let _ = small;
    }

    // ------------------------------------------------------------ Installed

    fn installed(&mut self, ui: &mut Ui, ui_sz: f32, small: f32, live: &Live) {
        // which session tools are whose
        let mut tools_of: HashMap<mcp::Origin, Vec<String>> = HashMap::new();
        if let Ok(list) = &self.user {
            let given = mcp::for_jcode(list, &self.proj.on());
            for t in live.tools {
                if let Some((jname, rest)) = mcp::tool_server(&t.name, &given.names) {
                    if let Some(o) = given.names.get(jname) {
                        tools_of.entry(o.clone()).or_default().push(rest.to_string());
                    }
                }
            }
        }
        let failed: Vec<String> = live.ready.map(|r| r.1.clone()).unwrap_or_default();
        let writable = self.user.is_ok();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            section(ui, "YOUR SERVERS", small);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let add = theme::tinted_btn(ui, &format!("{}  Add server", icon::PLUS), theme::accent(), ui_sz, vec2(110.0, 30.0), writable);
                if add.clicked() {
                    self.editor = Some(Editor::new(&Server::stdio("", "", &[]), None));
                }
                let paste = theme::flat_btn(ui, &format!("{}  Paste JSON", ic::PASTE), ui_sz, 30.0, writable, false).on_hover_text("Paste a server's settings from its README");
                if paste.clicked() {
                    self.paste = Some(Paste { focus: true, ..Paste::default() });
                }
            });
        });
        match &self.user {
            Err(e) => {
                warn_box(ui, &format!("{} can't be read: {}. Fix the file in a text editor; LLM Panel won't save over it, and gives jcode none of its servers until it reads again.", crate::memory_ui::short_path(&e.path), e.say()), small, theme::ERR);
                if theme::flat_btn(ui, &format!("{}  Read it again", ic::RESCAN), ui_sz, 28.0, true, false).clicked() {
                    self.reload();
                }
            }
            Ok(list) if list.servers.is_empty() && list.broken.is_empty() => {
                empty_box(ui, "No servers yet.", "Add one, paste a server's settings, copy one from another app on this machine, or install one from the catalog.", ui_sz, small);
            }
            Ok(_) => {}
        }
        let servers: Vec<Server> = self.list().map(|l| l.servers.clone()).unwrap_or_default();
        let broken: Vec<(String, String)> = self.list().map(|l| l.broken.iter().map(|(n, w, _)| (n.clone(), w.clone())).collect()).unwrap_or_default();
        for s in &servers {
            let mine = tools_of.get(&mcp::Origin::User(s.name.clone())).cloned().unwrap_or_default();
            let jname_failed = failed.iter().any(|f| *f == mcp::safe_name(&s.name) || f.starts_with(&format!("{}_", mcp::safe_name(&s.name))));
            self.user_row(ui, s, &mine, jname_failed && live.session, ui_sz, small);
        }
        for (name, why) in &broken {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Label::new(RichText::new(name).font(theme::semibold(ui_sz)).color(theme::TEXT)).selectable(false));
                    theme::pill(ui, "Can't be used", theme::ERR, small - 1.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::icon_btn(ui, icon::TRASH, 28.0).on_hover_text("Remove it from your list").clicked() {
                            self.removing = Some(name.clone());
                        }
                    });
                });
                note(ui, why, small, theme::ERR);
                self.remove_confirm(ui, name, ui_sz, small);
            });
        }
        // the project's own servers
        if let Some(dir) = self.project.clone() {
            let read = self.proj.read.clone();
            if !read.is_empty() {
                ui.add_space(14.0);
                section(ui, &format!("THIS PROJECT  ·  {}", base(&dir)), small);
                note(ui, "Servers this project's own files name. They run with your permissions, so they start only after you allow them; LLM Panel remembers your answer and asks again if they change. The project's files are never edited.", small, theme::FAINT);
                if self.switch == Some(false) {
                    warn_box(ui, "The installed jcode starts a project's servers by itself, so a session opens only when all of them are allowed.", small, theme::WARN);
                }
                if let Some(n) = &self.answers_note {
                    warn_box(ui, &format!("Your earlier answers weren't used ({n}), so every server asks again."), small, theme::WARN);
                }
                for e in &read.errors {
                    warn_box(ui, &format!("{} can't be read: {}. None of its servers start.", e.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(), e.say()), small, theme::ERR);
                }
                let rows = self.proj.rows.clone();
                for (i, (ps, st)) in rows.iter().enumerate() {
                    let mine = tools_of.get(&mcp::Origin::Project(ps.server.name.clone())).cloned().unwrap_or_default();
                    self.project_row(ui, i, ps, *st, &mine, ui_sz, small);
                }
                for (name, file, why) in read.broken {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(Label::new(RichText::new(&name).font(theme::semibold(ui_sz)).color(theme::TEXT)).selectable(false));
                            theme::pill(ui, "Can't be used", theme::ERR, small - 1.0);
                        });
                        note(ui, &format!("{file}: {why}"), small, theme::ERR);
                    });
                }
            }
        }
        ui.add_space(14.0);
        let tip = if live.session { "Changes apply to new sessions, and to this one when you open it again. A server you turn off stops being used at once." } else { "Changes apply to the next session." };
        note(ui, &format!("{}  {tip}", ic::INFO), small, theme::FAINT);
        note(ui, &format!("{}  A server runs on your computer with your permissions; a remote one gets what the agent sends it. Add only servers you trust.", icon::WARNING), small, theme::FAINT);
    }

    fn user_row(&mut self, ui: &mut Ui, s: &Server, tools: &[String], failed: bool, ui_sz: f32, small: f32) {
        let writable = self.user.is_ok();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut on = !s.disabled;
                let sw = ui.add_enabled_ui(writable, |ui| switch(ui, &mut on)).inner.on_hover_text(if on { "On: the agent gets its tools. Click to turn it off." } else { "Off. Click to turn it on." });
                if sw.changed() {
                    if let Some(mut list) = self.list().cloned() {
                        let mut t = s.clone();
                        t.disabled = !on;
                        list.put(Some(&s.name), t);
                        self.save(list, format!("{} is {}.", s.name, if on { "on" } else { "off" }));
                    }
                }
                ui.add(Label::new(RichText::new(&s.name).font(theme::semibold(ui_sz)).color(if s.disabled { theme::MUTED } else { theme::STRONG })).selectable(false));
                theme::pill(ui, if s.kind().remote() { "Remote" } else { "Local" }, if s.kind().remote() { theme::LILAC } else { theme::MUTED }, small - 1.0);
                if s.secrets() > 0 {
                    ui.add(Label::new(RichText::new(format!("{}  {}", ic::KEY, s.secrets())).size(small).color(theme::FAINT)).selectable(false)).on_hover_text("Hidden values it carries (environment variables or headers)");
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if theme::icon_btn(ui, icon::TRASH, 28.0).on_hover_text("Remove").clicked() && writable {
                        self.removing = Some(s.name.clone());
                    }
                    if theme::icon_btn(ui, icon::EDIT, 28.0).on_hover_text("Edit").clicked() && writable {
                        self.editor = Some(Editor::new(s, Some(s.name.clone())));
                    }
                    let can = self.jcode.is_some() && s.problem().is_none();
                    let checking = matches!(self.checks.get(&s.name), Some(Check::Running { .. }));
                    let b = theme::flat_btn(ui, "Check", ui_sz, 28.0, can && !checking, false);
                    let b = if can { b.on_hover_text("Connect to it once and list its tools (a package may download the first time)") } else { b.on_disabled_hover_text("Install the coding agent first") };
                    if b.clicked() {
                        self.start_check(&s.name);
                    }
                });
            });
            mono_line(ui, &s.target(), small);
            if let Some(p) = s.problem() {
                note(ui, &format!("{}  {p}", icon::WARNING), small, theme::ERR);
            }
            let refs = s.env_refs();
            if !refs.is_empty() {
                note(ui, &format!("{}  Uses {} from the environment, which the agent doesn't pass on: put the values in the server's settings instead.", icon::WARNING, refs.join(", ")), small, theme::WARN);
            }
            if failed {
                note(ui, &format!("{}  It didn't start in this session.", ic::FAILED), small, theme::ERR);
            } else if !tools.is_empty() {
                tools_line(ui, &format!("{} tools in this session", tools.len()), tools, small);
            }
            if let Some(c) = self.checks.get(&s.name) {
                if let Some(stop) = check_line(ui, c, small) {
                    if stop {
                        c.stop();
                    }
                }
            }
            self.remove_confirm(ui, &s.name, ui_sz, small);
        });
    }

    fn remove_confirm(&mut self, ui: &mut Ui, name: &str, ui_sz: f32, small: f32) {
        if self.removing.as_deref() != Some(name) {
            return;
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add(Label::new(RichText::new(format!("Remove {name} from your list?")).size(small).color(theme::TEXT)).selectable(false));
            if theme::tinted_btn(ui, "Remove", theme::ERR, ui_sz, vec2(76.0, 28.0), true).clicked() {
                if let Some(mut list) = self.list().cloned() {
                    list.remove(name);
                    if self.save(list, format!("Removed {name}.")) {
                        self.checks.remove(name);
                    }
                }
                self.removing = None;
            }
            if theme::flat_btn(ui, "Cancel", ui_sz, 28.0, true, false).clicked() {
                self.removing = None;
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn project_row(&mut self, ui: &mut Ui, i: usize, ps: &mcp::ProjectServer, st: Standing, tools: &[String], ui_sz: f32, small: f32) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut on = st == Standing::On;
                let usable = st != Standing::Unusable;
                let sw = ui.add_enabled_ui(usable, |ui| switch(ui, &mut on)).inner.on_hover_text(if on { "Allowed for this project. Click to stop it." } else { "Not allowed. Click to allow it for this project." });
                if sw.changed() {
                    self.set_answer(i, on);
                }
                ui.add(Label::new(RichText::new(&ps.server.name).font(theme::semibold(ui_sz)).color(if on { theme::STRONG } else { theme::MUTED })).selectable(false));
                let (text, tint) = match st {
                    Standing::On => ("Allowed", theme::OK),
                    Standing::Off => ("Not allowed", theme::MUTED),
                    Standing::New => ("Not answered", theme::WARN),
                    Standing::Changed => ("Changed", theme::WARN),
                    Standing::Unusable => ("Can't be used", theme::ERR),
                };
                theme::pill(ui, text, tint, small - 1.0);
                ui.add(Label::new(RichText::new(&ps.file).size(small).color(theme::FAINT)).selectable(false));
            });
            mono_line(ui, &ps.server.target(), small);
            match st {
                Standing::Changed => note(ui, "It runs something else than when you answered, so it's off until you allow it again.", small, theme::WARN),
                Standing::Unusable => note(ui, &ps.server.problem().unwrap_or_default(), small, theme::ERR),
                _ => {}
            }
            if !tools.is_empty() {
                tools_line(ui, &format!("{} tools in this session", tools.len()), tools, small);
            }
        });
    }

    // ------------------------------------------------------------ editor

    fn editor_ui(&mut self, ui: &mut Ui, ui_sz: f32, small: f32) {
        let jcode = self.jcode.clone();
        let taken: Vec<String> = self.list().map(|l| l.servers.iter().map(|s| s.name.clone()).chain(l.broken.iter().map(|b| b.0.clone())).collect()).unwrap_or_default();
        let ctx = self.ctx.clone();
        let Some(e) = self.editor.as_mut() else { return };
        let mut close = false;
        let mut save: Option<Server> = None;
        ui.add_space(4.0);
        ui.add(Label::new(RichText::new(match &e.old {
            Some(n) => format!("Edit {n}"),
            None => "Add a server".into(),
        }).font(theme::semibold(ui_sz + 2.0)).color(theme::STRONG)).selectable(false));
        card(ui, |ui| {
            let lw = 110.0;
            let row = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui)| {
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(lw, 26.0), Sense::hover());
                    ui.painter().text(egui::pos2(r.left(), r.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(small + 0.5), theme::MUTED);
                    ui.vertical(|ui| add(ui));
                });
            };
            row(ui, "Name", &mut |ui| {
                let te = ui.add(egui::TextEdit::singleline(&mut e.name).desired_width(260.0).hint_text(RichText::new("e.g. files").color(theme::FAINT)));
                if std::mem::take(&mut e.focus) {
                    te.request_focus();
                }
            });
            row(ui, "Runs", &mut |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if theme::flat_btn(ui, &format!("{}  A command on this computer", icon::TERMINAL), ui_sz, 28.0, true, !e.remote).clicked() {
                        e.remote = false;
                    }
                    if theme::flat_btn(ui, &format!("{}  A remote URL", ic::GLOBE), ui_sz, 28.0, true, e.remote).clicked() {
                        e.remote = true;
                    }
                });
            });
            if e.remote {
                row(ui, "URL", &mut |ui| {
                    ui.add(egui::TextEdit::singleline(&mut e.url).desired_width(f32::INFINITY).font(FontId::monospace(small)).hint_text(RichText::new("https://example.com/mcp").color(theme::FAINT)));
                });
                row(ui, "Transport", &mut |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if theme::flat_btn(ui, "Streamable HTTP", small + 0.5, 26.0, true, !e.sse).clicked() {
                            e.sse = false;
                        }
                        if theme::flat_btn(ui, "SSE (older servers)", small + 0.5, 26.0, true, e.sse).clicked() {
                            e.sse = true;
                        }
                    });
                });
                row(ui, "Headers", &mut |ui| pairs_ui(ui, &mut e.headers, "Authorization", e.show_values, small));
            } else {
                row(ui, "Command", &mut |ui| {
                    ui.add(egui::TextEdit::singleline(&mut e.command).desired_width(f32::INFINITY).font(FontId::monospace(small)).hint_text(RichText::new("npx, uvx, docker or a program's path").color(theme::FAINT)));
                });
                row(ui, "Arguments", &mut |ui| {
                    ui.add(egui::TextEdit::multiline(&mut e.args).desired_rows(3).desired_width(f32::INFINITY).font(FontId::monospace(small)).hint_text(RichText::new("One per line").color(theme::FAINT)));
                });
                row(ui, "Environment", &mut |ui| pairs_ui(ui, &mut e.env, "API_KEY", e.show_values, small));
            }
            row(ui, "", &mut |ui| {
                ui.checkbox(&mut e.show_values, RichText::new("Show values").size(small).color(theme::MUTED));
            });
            row(ui, "Timeout", &mut |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut e.timeout).desired_width(96.0).hint_text(RichText::new("default").color(theme::FAINT)));
                    ui.add(Label::new(RichText::new("seconds for each tool call").size(small).color(theme::FAINT)).selectable(false));
                });
            });
        });
        let built = e.server();
        let name_taken = built.as_ref().is_ok_and(|s| taken.iter().any(|t| *t == s.name) && e.old.as_deref() != Some(s.name.as_str()));
        if let Err(why) = &built {
            if !e.name.trim().is_empty() || !e.command.trim().is_empty() || !e.url.trim().is_empty() {
                note(ui, &format!("{}  {why}", icon::WARNING), small, theme::WARN);
            }
        } else if name_taken {
            note(ui, &format!("{}  You already have a server named {}.", icon::WARNING, e.name.trim()), small, theme::WARN);
        }
        if let Some(c) = &e.check {
            if let Some(stop) = check_line(ui, c, small) {
                if stop {
                    c.stop();
                }
            }
        }
        if let Some(err) = &e.error {
            note(ui, err, small, theme::ERR);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let can_check = built.is_ok() && jcode.is_some() && !matches!(e.check, Some(Check::Running { .. }));
            let b = theme::flat_btn(ui, &format!("{}  Check", ic::PLUG), ui_sz, 30.0, can_check, false);
            let b = if jcode.is_some() { b.on_hover_text("Connect to it once and list its tools (a package may download the first time)") } else { b.on_disabled_hover_text("Install the coding agent first") };
            if b.clicked() {
                if let (Ok(s), Some(j)) = (&built, &jcode) {
                    if let Some(old) = e.check.replace(Check::start(&ctx, j, s.clone())) {
                        old.stop();
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::tinted_btn(ui, "Save", theme::accent(), ui_sz, vec2(76.0, 30.0), built.is_ok() && !name_taken).clicked() {
                    save = built.clone().ok();
                }
                if theme::flat_btn(ui, "Cancel", ui_sz, 30.0, true, false).clicked() {
                    close = true;
                }
            });
        });
        if let Some(s) = save {
            let old = e.old.clone();
            if let Some(c) = &e.check {
                c.stop();
            }
            if let Some(mut list) = self.list().cloned() {
                let name = s.name.clone();
                list.put(old.as_deref(), s);
                let said = if old.is_some() { format!("Saved {name}.") } else { format!("Added {name}. Press Check to try it.") };
                if self.save(list, said) {
                    self.editor = None;
                    if old.as_deref().is_some_and(|o| o != name) {
                        self.checks.remove(old.as_deref().unwrap_or_default());
                    }
                }
            }
        } else if close {
            if let Some(c) = e.check.as_ref() {
                c.stop();
            }
            self.editor = None;
        }
    }

    // ------------------------------------------------------------ paste

    fn paste_ui(&mut self, ui: &mut Ui, ui_sz: f32, small: f32) {
        let fallback = self.free_name("server");
        let Some(p) = self.paste.as_mut() else { return };
        let mut close = false;
        let mut got: Option<Vec<Server>> = None;
        ui.add_space(4.0);
        ui.add(Label::new(RichText::new("Paste a server's settings").font(theme::semibold(ui_sz + 2.0)).color(theme::STRONG)).selectable(false));
        note(ui, "The JSON from a server's README: an \"mcpServers\" block, a \"servers\" block, or one server's entry. Comments are fine.", small, theme::MUTED);
        let te = ui.add(
            egui::TextEdit::multiline(&mut p.text)
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .font(FontId::monospace(small))
                .margin(Margin::symmetric(10, 8))
                .hint_text(RichText::new("{\n  \"mcpServers\": {\n    \"files\": { \"command\": \"npx\", \"args\": [\"-y\", \"some-server\"] }\n  }\n}").color(theme::FAINT)),
        );
        if std::mem::take(&mut p.focus) {
            te.request_focus();
        }
        if te.changed() {
            p.error = None;
        }
        if let Some(e) = &p.error {
            note(ui, &format!("{}  {e}", icon::WARNING), small, theme::ERR);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if theme::tinted_btn(ui, "Continue", theme::accent(), ui_sz, vec2(90.0, 30.0), !p.text.trim().is_empty()).clicked() {
                    match mcp::from_snippet(&p.text, &fallback) {
                        Ok(v) if v.is_empty() => p.error = Some("No server found in it.".into()),
                        Ok(v) => got = Some(v),
                        Err(e) => p.error = Some(e),
                    }
                }
                if theme::flat_btn(ui, "Cancel", ui_sz, 30.0, true, false).clicked() {
                    close = true;
                }
            });
        });
        if let Some(v) = got {
            self.paste = None;
            if v.len() == 1 {
                // one server: reviewed in the editor before it's saved
                let mut s = v.into_iter().next().unwrap_or_else(|| Server::stdio("", "", &[]));
                s.name = self.free_name(&s.name);
                self.editor = Some(Editor::new(&s, None));
            } else if let Some(mut list) = self.list().cloned() {
                let mut names = vec![];
                for mut s in v {
                    s.name = mcp::free_name(&s.name, &|n| list.has(n));
                    names.push(s.name.clone());
                    list.put(None, s);
                }
                self.save(list, format!("Added {}.", names.join(", ")));
            }
        } else if close {
            self.paste = None;
        }
    }

    // ------------------------------------------------------------ On this machine

    fn machine(&mut self, ui: &mut Ui, ui_sz: f32, small: f32) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            note(ui, "Servers other apps on this computer have set up. LLM Panel only reads their files; Add copies a server into your list.", small, theme::MUTED);
        });
        ui.horizontal(|ui| {
            if theme::flat_btn(ui, &format!("{}  Look again", ic::RESCAN), ui_sz, 28.0, true, false).clicked() {
                self.scan();
            }
            ui.add(Label::new(RichText::new(format!("Looks in {}", mcp::scanned_apps().join(", "))).size(small - 0.5).color(theme::FAINT)).wrap().selectable(false));
        });
        let found = self.found.clone().unwrap_or_default();
        let any = found.iter().any(|f| !f.servers.is_empty() || f.error.is_some());
        if !any {
            empty_box(ui, "None found.", "No other app on this computer has MCP servers set up in a place LLM Panel knows.", ui_sz, small);
            return;
        }
        let writable = self.user.is_ok();
        for f in found.iter().filter(|f| !f.servers.is_empty() || f.error.is_some()) {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                section(ui, &f.app.to_uppercase(), small);
                let mut where_ = crate::memory_ui::short_path(&f.file);
                if let Some(s) = &f.scope {
                    where_ = format!("{where_}  ·  {s}");
                }
                ui.add(Label::new(RichText::new(where_).size(small - 0.5).color(theme::FAINT)).selectable(true));
            });
            if let Some(e) = &f.error {
                warn_box(ui, e, small, theme::ERR);
            }
            for fs in &f.servers {
                let added = self.list().is_some_and(|l| mcp::already_added(fs, l));
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add(Label::new(RichText::new(&fs.server.name).font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                        theme::pill(ui, if fs.server.kind().remote() { "Remote" } else { "Local" }, if fs.server.kind().remote() { theme::LILAC } else { theme::MUTED }, small - 1.0);
                        if fs.server.disabled {
                            theme::pill(ui, "Off there", theme::MUTED, small - 1.0);
                        }
                        if fs.server.secrets() > 0 {
                            ui.add(Label::new(RichText::new(format!("{}  {}", ic::KEY, fs.server.secrets())).size(small).color(theme::FAINT)).selectable(false)).on_hover_text("Hidden values it carries: copied with it, never shown here");
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if added {
                                ui.add(Label::new(RichText::new(format!("{}  Added", icon::CHECK)).size(small).color(theme::OK)).selectable(false));
                            } else {
                                let b = theme::flat_btn(ui, &format!("{}  Add", icon::PLUS), ui_sz, 28.0, writable && fs.server.problem().is_none(), false).on_hover_text("Copy it into your list");
                                if b.clicked() {
                                    if let Some(mut list) = self.list().cloned() {
                                        let s = mcp::copy_found(fs, &list);
                                        let name = s.name.clone();
                                        list.put(None, s);
                                        self.save(list, format!("Added {name} from {}.", f.app));
                                    }
                                }
                            }
                        });
                    });
                    mono_line(ui, &fs.server.target(), small);
                    for n in &fs.notes {
                        note(ui, &format!("{}  {n}", ic::INFO), small, theme::FAINT);
                    }
                    if let Some(p) = fs.server.problem() {
                        note(ui, &format!("{}  {p}", icon::WARNING), small, theme::ERR);
                    }
                });
            }
        }
    }

    // ------------------------------------------------------------ Catalog

    fn catalog_ui(&mut self, ui: &mut Ui, ui_sz: f32, small: f32) {
        ui.add_space(4.0);
        note(ui, "Servers listed in the official MCP Registry (registry.modelcontextprotocol.io). Anyone can publish there, so read what a server does before you install it.", small, theme::MUTED);
        ui.horizontal(|ui| {
            let te = ui.add(
                egui::TextEdit::singleline(&mut self.catalog.query)
                    .desired_width((ui.available_width() - 40.0).max(120.0))
                    .margin(Margin::symmetric(10, 6))
                    .hint_text(RichText::new(format!("{}  Search the catalog", icon::SEARCH)).color(theme::FAINT)),
            );
            if te.changed() {
                self.catalog.typed = Some(Instant::now());
            }
            if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.catalog.typed = None;
                self.search(false);
            }
            if self.catalog.loading.is_some() {
                ui.add(egui::Spinner::new().size(16.0).color(theme::MUTED));
            }
        });
        if let Some(e) = self.catalog.error.clone() {
            warn_box(ui, &format!("The catalog couldn't be reached: {e}"), small, theme::ERR);
            if theme::flat_btn(ui, &format!("{}  Try again", ic::RESCAN), ui_sz, 28.0, true, false).clicked() {
                self.search(false);
            }
        }
        if self.catalog.results.is_empty() && self.catalog.loading.is_none() && self.catalog.error.is_none() && self.catalog.shown.is_some() {
            empty_box(ui, "Nothing found.", "Try another word.", ui_sz, small);
        }
        let results = self.catalog.results.clone();
        let mut install = None;
        for (n, e) in results.iter().enumerate() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let title = if e.title.is_empty() { mcp::short_name(e) } else { e.title.clone() };
                    ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                    if !e.version.is_empty() {
                        ui.add(Label::new(RichText::new(format!("v{}", e.version)).size(small - 0.5).color(theme::FAINT)).selectable(false));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ok = e.ways.iter().any(|w| w.unsupported().is_none());
                        let b = theme::flat_btn(ui, &format!("{}  Install…", ic::INSTALL), ui_sz, 28.0, ok && self.user.is_ok(), false);
                        let b = if ok { b.on_hover_text("See what it runs, then add it") } else { b.on_disabled_hover_text(e.ways.iter().find_map(|w| w.unsupported()).unwrap_or_else(|| "It has no way to run that LLM Panel supports.".into())) };
                        if b.clicked() {
                            install = Some(n);
                        }
                    });
                });
                ui.add(Label::new(RichText::new(&e.name).font(FontId::monospace(small - 0.5)).color(theme::FAINT)).selectable(true));
                if !e.description.is_empty() {
                    note(ui, &e.description, small + 0.5, theme::TEXT);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for w in &e.ways {
                        theme::pill(ui, &w.label(), if w.unsupported().is_none() { theme::LILAC } else { theme::FAINT }, small - 1.5);
                    }
                    if let Some(r) = &e.repository {
                        ui.add(Label::new(RichText::new(format!("{}  {r}", ic::LINK)).size(small - 0.5).color(theme::FAINT)).selectable(true));
                    }
                });
            });
        }
        if let Some(n) = install {
            self.start_install(n);
        }
        if self.catalog.next.is_some() && self.catalog.loading.is_none() && !results.is_empty() {
            ui.add_space(6.0);
            if theme::flat_btn(ui, "Show more", ui_sz, 30.0, true, false).clicked() {
                self.search(true);
            }
        }
    }

    fn install_ui(&mut self, ui: &mut Ui, ui_sz: f32, small: f32) {
        let taken: Vec<String> = self.list().map(|l| l.servers.iter().map(|s| s.name.clone()).collect()).unwrap_or_default();
        let Some(st) = self.install.as_mut() else { return };
        let mut close = false;
        let mut add: Option<Server> = None;
        let e = st.entry.clone();
        ui.add_space(4.0);
        let title = if e.title.is_empty() { mcp::short_name(&e) } else { e.title.clone() };
        ui.add(Label::new(RichText::new(format!("Install {title}")).font(theme::semibold(ui_sz + 2.0)).color(theme::STRONG)).selectable(false));
        ui.add(Label::new(RichText::new(&e.name).font(FontId::monospace(small - 0.5)).color(theme::FAINT)).selectable(true));
        if !e.description.is_empty() {
            note(ui, &e.description, small + 0.5, theme::TEXT);
        }
        if e.ways.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (i, w) in e.ways.iter().enumerate() {
                    let b = theme::flat_btn(ui, &w.label(), small + 0.5, 26.0, w.unsupported().is_none(), st.way == i);
                    let b = match w.unsupported() {
                        Some(why) => b.on_disabled_hover_text(why),
                        None => b,
                    };
                    if b.clicked() {
                        st.way = i;
                        st.values.clear();
                        st.error = None;
                    }
                }
            });
        }
        let Some(way) = e.ways.get(st.way) else { return };
        let (fields, args) = way.fields();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(Label::new(RichText::new("Name").size(small + 0.5).color(theme::MUTED)).selectable(false));
                ui.add(egui::TextEdit::singleline(&mut st.name).desired_width(220.0));
            });
            let n_optional = fields.iter().filter(|f| !f.required).count();
            for f in fields.iter().filter(|f| f.required || st.optional) {
                ui.add_space(4.0);
                let label = format!("{}{}", f.name, if f.required { "" } else { "  (optional)" });
                ui.add(Label::new(RichText::new(label).font(FontId::monospace(small)).color(theme::TEXT)).selectable(false));
                if !f.description.is_empty() {
                    note(ui, &f.description, small - 0.5, theme::FAINT);
                }
                let v = st.values.entry(f.name.clone()).or_insert_with(|| f.default.clone().unwrap_or_default());
                ui.add(egui::TextEdit::singleline(v).desired_width(f32::INFINITY).password(f.secret && !st.show_values).font(FontId::monospace(small)));
            }
            for a in &args {
                ui.add_space(4.0);
                ui.add(Label::new(RichText::new(a.label()).font(FontId::monospace(small)).color(theme::TEXT)).selectable(false));
                if !a.description.is_empty() && a.name.is_some() {
                    note(ui, &a.description, small - 0.5, theme::FAINT);
                }
                let v = st.values.entry(a.label()).or_default();
                ui.add(egui::TextEdit::singleline(v).desired_width(f32::INFINITY).password(a.secret && !st.show_values).font(FontId::monospace(small)));
            }
            if n_optional > 0 {
                ui.add_space(2.0);
                let caret = if st.optional { icon::DOWN } else { icon::RIGHT };
                let label = format!("{caret}  {} optional setting{}", n_optional, if n_optional == 1 { "" } else { "s" });
                if theme::flat_btn(ui, &label, small + 0.5, 26.0, true, false).clicked() {
                    st.optional = !st.optional;
                }
            }
            if fields.iter().any(|f| f.secret && (f.required || st.optional)) || args.iter().any(|a| a.secret) {
                ui.checkbox(&mut st.show_values, RichText::new("Show values").size(small).color(theme::MUTED));
            }
            if fields.is_empty() && args.is_empty() {
                note(ui, "Nothing to fill in.", small, theme::FAINT);
            }
        });
        let built = way.to_server(st.name.trim(), &st.values).and_then(|s| match s.problem() {
            Some(p) => Err(p),
            None => Ok(s),
        });
        // what it runs, with <NAME> for what isn't filled in yet
        let mut filled = st.values.clone();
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
        let preview = way.to_server(if st.name.trim().is_empty() { "server" } else { st.name.trim() }, &filled);
        let name_taken = taken.iter().any(|t| t == st.name.trim());
        ui.add_space(4.0);
        section(ui, "WHAT IT RUNS", small);
        if let Ok(s) = &preview {
            Frame::new().fill(theme::CODE).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(theme::R)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(RichText::new(s.target()).font(FontId::monospace(small)).color(theme::TEXT)).wrap().selectable(true));
                let vars: Vec<&str> = s.env.keys().chain(s.headers.keys()).map(String::as_str).collect();
                if !vars.is_empty() {
                    let what = if s.kind().remote() { "Headers" } else { "Environment" };
                    ui.add(Label::new(RichText::new(format!("{what}: {}", vars.join(", "))).font(FontId::monospace(small - 0.5)).color(theme::MUTED)).wrap().selectable(true));
                }
            });
            let what = match way {
                mcp::Way::Package { registry, identifier, version, runtime, .. } => {
                    let from = match registry.as_str() {
                        "npm" => "npm",
                        "pypi" => "PyPI",
                        "oci" => "its container registry",
                        other => other,
                    };
                    format!("Adding it downloads nothing now. The first time a session starts it, or you press Check, {runtime} downloads {identifier} {version} from {from} and runs it on this computer with your permissions.")
                }
                mcp::Way::Remote { url, .. } => format!("Nothing runs on this computer: the agent sends requests to {}.", mcp::mask_url(url)),
            };
            note(ui, &what, small, theme::MUTED);
            if let Some(p) = way.program().filter(|p| !mcp::have_program(p)) {
                let need = match p {
                    "npx" => "Node.js",
                    "uvx" => "uv",
                    "docker" => "Docker",
                    other => other,
                };
                warn_box(ui, &format!("{p} isn't installed on this computer, so this server won't start until you install {need}."), small, theme::WARN);
            }
        }
        if let Err(why) = &built {
            note(ui, &format!("{}  {why}", icon::WARNING), small, theme::WARN);
        }
        if name_taken {
            note(ui, &format!("{}  You already have a server named {}.", icon::WARNING, st.name.trim()), small, theme::WARN);
        }
        if let Some(err) = &st.error {
            note(ui, err, small, theme::ERR);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if theme::tinted_btn(ui, "Add server", theme::accent(), ui_sz, vec2(100.0, 30.0), built.is_ok() && !name_taken).clicked() {
                    add = built.clone().ok();
                }
                if theme::flat_btn(ui, "Cancel", ui_sz, 30.0, true, false).clicked() {
                    close = true;
                }
            });
        });
        if let Some(s) = add {
            if let Some(mut list) = self.list().cloned() {
                let name = s.name.clone();
                list.put(None, s);
                if self.save(list, format!("Added {name}. Press Check to download and try it.")) {
                    self.install = None;
                    self.tab = Tab::Installed;
                }
            }
        } else if close {
            self.install = None;
        }
    }
}

impl Drop for McpPage {
    fn drop(&mut self) {
        // closing the page ends its checks: nothing runs behind the user's back
        self.stop();
    }
}

// ================================================================ drawing helpers

fn base(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

fn note(ui: &mut Ui, t: &str, size: f32, color: Color32) {
    ui.add(Label::new(RichText::new(t).size(size).color(color)).wrap().selectable(false));
}

fn section(ui: &mut Ui, t: &str, small: f32) {
    ui.add(Label::new(RichText::new(t).font(theme::semibold(small - 1.0)).color(theme::FAINT)).selectable(false));
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::R_BOX))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            add(ui)
        })
        .inner
}

fn warn_box(ui: &mut Ui, t: &str, small: f32, tint: Color32) {
    Frame::new()
        .fill(theme::mix(theme::BG, tint, 0.07))
        .stroke(Stroke::new(1.0, theme::mix(theme::BORDER, tint, 0.35)))
        .corner_radius(CornerRadius::same(theme::R))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let glyph = if tint == theme::ERR { icon::WARNING } else { ic::INFO };
            ui.add(Label::new(RichText::new(format!("{glyph}  {t}")).size(small).color(theme::mix(tint, theme::STRONG, 0.35))).wrap().selectable(true));
        });
}

fn empty_box(ui: &mut Ui, title: &str, t: &str, ui_sz: f32, small: f32) {
    Frame::new()
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::R_BOX))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz)).color(theme::TEXT)).selectable(false));
            note(ui, t, small, theme::MUTED);
        });
}

fn mono_line(ui: &mut Ui, t: &str, small: f32) {
    let g = theme::elided(ui, t, FontId::monospace(small - 0.5), theme::MUTED, ui.available_width());
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min, g, theme::MUTED);
    resp.on_hover_text(RichText::new(t).font(FontId::monospace(small - 0.5)));
}

fn tools_line(ui: &mut Ui, lead: &str, tools: &[String], small: f32) {
    let shown: Vec<&str> = tools.iter().take(6).map(String::as_str).collect();
    let more = if tools.len() > shown.len() { format!(" +{}", tools.len() - shown.len()) } else { String::new() };
    let text = format!("{}  {lead}:  {}{more}", ic::OK, shown.join(", "));
    ui.add(Label::new(RichText::new(text).size(small).color(theme::mix(theme::OK, theme::TEXT, 0.4))).wrap().selectable(false)).on_hover_text(tools.join("\n"));
}

/// A check's state; returns Some(true) when its Stop was clicked.
fn check_line(ui: &mut Ui, c: &Check, small: f32) -> Option<bool> {
    match c {
        Check::Running { t0, .. } => {
            let mut stop = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add(egui::Spinner::new().size(13.0).color(theme::MUTED));
                let s = t0.elapsed().as_secs();
                ui.add(Label::new(RichText::new(if s >= 5 { format!("Checking… {s} s (a package may be downloading)") } else { "Checking…".into() }).size(small).color(theme::MUTED)).selectable(false));
                stop = theme::flat_btn(ui, "Stop", small, 24.0, true, false).clicked();
            });
            Some(stop)
        }
        Check::Done(r) if r.ok => {
            let who = r.server.as_deref().map(|s| format!(" to {s}")).unwrap_or_default();
            let lead = format!("Connected{who}, {} tools", r.tools.len());
            if r.tools.is_empty() {
                note(ui, &format!("{}  {lead}", ic::OK), small, theme::OK);
            } else {
                tools_line(ui, &lead, &r.tools, small);
            }
            None
        }
        Check::Done(r) => {
            ui.add(Label::new(RichText::new(format!("{}  {}", ic::FAILED, r.message)).size(small).color(theme::ERR)).wrap().selectable(true));
            None
        }
    }
}

/// Name and value rows (environment variables or headers), with + to add one.
fn pairs_ui(ui: &mut Ui, pairs: &mut Vec<Pair>, hint: &str, show: bool, small: f32) {
    let mut drop_at = None;
    for (i, p) in pairs.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add(egui::TextEdit::singleline(&mut p.key).desired_width(150.0).font(FontId::monospace(small)).hint_text(RichText::new(hint).color(theme::FAINT)));
            ui.add(egui::TextEdit::singleline(&mut p.value).desired_width((ui.available_width() - 34.0).max(80.0)).password(!show).font(FontId::monospace(small)).hint_text(RichText::new("value").color(theme::FAINT)));
            if theme::icon_btn(ui, icon::CLOSE, 26.0).on_hover_text("Remove").clicked() {
                drop_at = Some(i);
            }
        });
    }
    if let Some(i) = drop_at {
        pairs.remove(i);
    }
    if theme::flat_btn(ui, &format!("{}  Add", icon::PLUS), small + 0.5, 26.0, true, false).clicked() {
        pairs.push(Pair::default());
    }
}
