//! The Code screen, drawn with egui: pick a project folder, give the coding agent a task, watch each
//! step, and approve edits and commands. The state and its rules are the engine's
//! ([`crate::code_state`], shared with the Qt screen); this file draws them, keeps the view's own
//! parts (the terminal, the MCP page, file dialogs, small copies of pictures) and turns clicks and
//! keys into [`Act`]s.
use crate::agent::{self, AlwaysRule, ApprovalMode, DownReason, PermissionDecision, QuestionKind, TodoItem};
use crate::code_state::*;
use crate::effort::Effort;
use crate::effort_ui;
use crate::md::Md;
use crate::review;
use crate::mcp_page::{self, McpPage, PageOut};
use crate::plan;
use crate::server::Status;
use crate::store::fmt_k;
use crate::terminal::{TermOut, TerminalPanel};
use crate::theme::{self, icon};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, KeyboardShortcut, Label, Layout, Margin, Modifiers, RichText,
    Sense, Stroke, StrokeKind, Ui, vec2,
};
use std::collections::{BTreeMap, HashMap};
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

pub use crate::code_state::{Env, Out, PicIn, PicTx, pics_from_files};

const COLUMN: f32 = 760.0;

/// Icons this screen adds to the shared set (Phosphor, regular weight).
pub mod ic {
    pub const OPEN_OUT: &str = "\u{E5DE}"; // arrow-square-out
    pub const CHAT: &str = "\u{E16E}"; // chat-circle-text
    pub const CODE: &str = "\u{E1BC}"; // code
    pub const WRITE: &str = "\u{E236}"; // file-plus
    pub const PATCH: &str = "\u{E27C}"; // git-diff
    pub const TODO: &str = "\u{EADC}"; // list-checks
    pub const WEB: &str = "\u{E288}"; // globe
    pub const TOOL: &str = "\u{E5D4}"; // wrench
    pub const OK: &str = "\u{E184}"; // check-circle
    pub const ASK: &str = "\u{E412}"; // shield-warning
    pub const DENIED: &str = "\u{E3DE}"; // prohibit
    pub const REWIND: &str = "\u{E08A}"; // arrow-u-up-left
    pub const UNDO: &str = "\u{E038}"; // arrow-counter-clockwise
    pub const HISTORY: &str = "\u{E1A0}"; // clock-counter-clockwise
    pub const FOLDER_PLUS: &str = "\u{E258}"; // folder-plus
    pub const STEER: &str = "\u{E046}"; // arrow-elbow-down-right
    pub const PLUG: &str = "\u{E946}"; // plug
    pub const BUG: &str = "\u{E5F4}"; // bug
    pub const TODO_OPEN: &str = "\u{E18A}"; // circle
    pub const TODO_DROPPED: &str = "\u{E602}"; // circle-dashed
    pub const DOWNLOAD: &str = "\u{E20C}"; // download-simple
    pub const ALLOWED: &str = "\u{E40C}"; // shield-check
    pub const ASK_MODE: &str = "\u{E40A}"; // shield
    pub const REVIEW: &str = "\u{E220}"; // eye
    pub const TURBO: &str = "\u{E2DE}"; // lightning
    pub const DELETED: &str = "\u{E234}"; // file-minus
    pub const PLAN: &str = "\u{E31A}"; // map-trifold
    pub const QUESTION: &str = "\u{E3E8}"; // question
    pub const BUILD: &str = "\u{E80E}"; // hammer
    pub const CAMERA: &str = "\u{E10E}"; // camera
}

/// The glyph egui draws for one of the state's icons.
fn glyph(g: Glyph) -> &'static str {
    match g {
        Glyph::Stop => icon::STOP,
        Glyph::Warning => icon::WARNING,
        Glyph::Compact => icon::COMPACT,
        Glyph::Undo => ic::UNDO,
        Glyph::Plug => ic::PLUG,
        Glyph::File => icon::FILE,
        Glyph::Edit => icon::EDIT,
        Glyph::Write => ic::WRITE,
        Glyph::Patch => ic::PATCH,
        Glyph::Terminal => icon::TERMINAL,
        Glyph::Search => icon::SEARCH,
        Glyph::Todo => ic::TODO,
        Glyph::Web => ic::WEB,
        Glyph::Camera => ic::CAMERA,
        Glyph::Tool => ic::TOOL,
    }
}

fn tone(t: Tone) -> Color32 {
    match t {
        Tone::Faint => theme::FAINT,
        Tone::Warn => theme::WARN,
        Tone::Err => theme::ERR,
    }
}

/// A step's row: its glyph, verb and target.
fn step_row(s: &Step, project: Option<&str>) -> (&'static str, String, String) {
    let (g, verb, target) = step_label(s, project);
    (glyph(g), verb, target)
}

fn mode_look(m: ApprovalMode) -> (&'static str, Option<Color32>) {
    match m {
        ApprovalMode::Ask => (ic::ASK_MODE, None),
        ApprovalMode::Review => (ic::REVIEW, Some(theme::LILAC)),
        ApprovalMode::Turbo => (ic::TURBO, Some(theme::WARN)),
        // (green: read-only, nothing changes)
        ApprovalMode::Plan => (ic::PLAN, Some(theme::OK)),
    }
}

/// A test-hook screenshot: asked for at the next frame, done once the file is written.
struct Shot {
    path: String,
    asked: bool,
    done: Arc<AtomicBool>,
}

pub struct CodeScreen {
    /// The state and its rules (the engine's, shared with the Qt screen).
    st: CodeState,
    ctx: egui::Context,
    /// Small copies of the pictures on screen, by key (none if a picture couldn't be read). Dropped
    /// with the session.
    thumbs: HashMap<u64, Option<egui::TextureHandle>>,
    /// The session the small copies are of.
    thumbs_of: Option<String>,
    /// The user's shell in the project folder, under the composer.
    term: TerminalPanel,
    term_open: bool,
    /// The project the terminal and the MCP page were last given.
    term_project: Option<String>,
    /// The MCP page, when open (in place of the conversation).
    mcp_page: Option<Box<McpPage>>,
    /// The project folder dialog and the paperclip's file dialog.
    folder_rx: Option<Receiver<Option<PathBuf>>>,
    pick_rx: Option<Receiver<Vec<PathBuf>>>,
    /// Clicks collected while drawing, applied after.
    acts: Vec<Act>,
    /// When the screenshot hook's `WAIT` step started.
    test_wait: Option<Instant>,
    /// A screenshot the test hook asked for mid-run (`CODE:SHOT:<png>`).
    shot: Option<Shot>,
}

impl Deref for CodeScreen {
    type Target = CodeState;
    fn deref(&self) -> &CodeState {
        &self.st
    }
}

impl DerefMut for CodeScreen {
    fn deref_mut(&mut self) -> &mut CodeState {
        &mut self.st
    }
}

impl CodeScreen {
    pub fn new(ctx: egui::Context, projects: Vec<String>, modes: &BTreeMap<String, String>, runs: &BTreeMap<String, String>) -> Self {
        let st = CodeState::new(crate::waker(&ctx), jcode_starter(), projects, modes, runs);
        CodeScreen {
            st,
            term: TerminalPanel::new(ctx.clone()),
            ctx,
            thumbs: HashMap::new(),
            thumbs_of: None,
            term_open: false,
            term_project: None,
            mcp_page: None,
            folder_rx: None,
            pick_rx: None,
            acts: vec![],
            test_wait: None,
            shot: None,
        }
    }

    /// Tells the state what it needs of the terminal, and the terminal and the MCP page which
    /// project is open. Before anything that may reach Review mode, and after each change.
    fn sync_view(&mut self) {
        self.st.term = TermInfo { activity: self.term.activity(), busy: self.term.busy() };
        if self.term_project != self.st.project {
            self.term_project = self.st.project.clone();
            self.term.set_project(self.term_project.as_deref());
            self.term.set_run_command(self.st.run_command());
            if self.term_project.is_some() {
                self.mcp_page = None;
            }
        }
        if self.thumbs_of != self.st.session {
            self.thumbs_of = self.st.session.clone();
            self.thumbs.clear();
        }
    }

    /// Drains the engine, the install and the dialogs. Call every frame, shown or not.
    pub fn pump(&mut self, env: &Env) {
        self.sync_view();
        if let Some(rx) = &self.folder_rx {
            if let Ok(d) = rx.try_recv() {
                self.folder_rx = None;
                if let Some(d) = d {
                    self.st.open_project(d.to_string_lossy().into_owned());
                }
            }
        }
        if let Some(rx) = &self.pick_rx {
            match rx.try_recv() {
                Ok(files) => {
                    self.pick_rx = None;
                    self.st.add_files(files);
                    self.st.focus_input = true;
                }
                Err(TryRecvError::Disconnected) => self.pick_rx = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        self.st.pump(env);
        if let Some(at) = self.st.take_wake() {
            self.ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
        self.sync_view();
    }

    /// Stops the engine (and with it jcode and anything it runs), refusing any tool call still
    /// waiting for approval, and the terminal. Called when the app quits.
    pub fn shutdown(&mut self) {
        self.st.shutdown();
        self.term.shutdown();
    }

    /// Starts the engine the first time the screen is shown (see [`CodeState::ensure_engine`]).
    pub fn ensure_engine(&mut self, env: &Env) {
        self.st.ensure_engine(env);
    }

    /// A fresh session, created on the first message.
    pub fn new_session(&mut self) {
        self.st.new_session();
    }

    /// Clicks collected while drawing: the view's own first, the rest to the state.
    fn apply(&mut self, env: &Env) {
        self.sync_view();
        for a in std::mem::take(&mut self.acts) {
            match a {
                Act::OpenFolder => self.pick_folder(),
                Act::Attach => self.pick_pictures(),
                Act::ToggleTerminal => self.toggle_terminal(),
                Act::SystemTerminal => {
                    if let Some(dir) = self.st.project.clone() {
                        if let Err(e) = crate::terminal::open_system_terminal(Path::new(&dir)) {
                            self.st.out.push(Out::ToastErr(e));
                        }
                    }
                }
                Act::OpenMcp => self.open_mcp(),
                Act::CloseMcp => {
                    self.mcp_page = None;
                    self.st.act(Act::CloseMcp, env);
                }
                Act::CloseProject => {
                    self.st.act(Act::CloseProject, env);
                }
                a => self.st.act(a, env),
            }
            self.sync_view();
        }
    }

    /// The terminal panel is open.
    pub fn terminal_open(&self) -> bool {
        self.term_open
    }

    /// The terminal has the keyboard: the app's shortcuts leave keys to it.
    pub fn terminal_has_focus(&self) -> bool {
        self.term_open && self.term.has_focus()
    }

    /// Ctrl+` and the top bar's button: opens the terminal with the keyboard in it, or closes it.
    pub fn toggle_terminal(&mut self) {
        self.term_open = !self.term_open;
        if self.term_open {
            self.term.focus();
        } else {
            self.st.focus_input = true;
        }
    }

    /// The terminal (the app gives it a resizable panel under the composer).
    pub fn terminal_ui(&mut self, ui: &mut Ui, env: &Env) {
        for out in self.term.show(ui, env.sizes) {
            match out {
                TermOut::Hide => {
                    self.term_open = false;
                    self.st.focus_input = true;
                }
                TermOut::SaveRunCommand(cmd) => self.st.save_run_command(&cmd),
                TermOut::Toast(t) => self.st.out.push(Out::Toast(t)),
                TermOut::ToastErr(t) => self.st.out.push(Out::ToastErr(t)),
            }
        }
    }

    /// The MCP page is open (it takes the conversation's place).
    pub fn page_open(&self) -> bool {
        self.mcp_page.is_some()
    }

    fn open_mcp(&mut self) {
        self.mcp_page = Some(Box::new(McpPage::open(&self.ctx, self.st.project.as_deref(), self.st.jcode_switch)));
    }

    /// The MCP page, in place of the conversation and the composer.
    pub fn mcp_page_ui(&mut self, ui: &mut Ui, env: &Env) {
        let Some(page) = self.mcp_page.as_mut() else { return };
        page.set_switch(self.st.jcode_switch);
        let sid = self.st.session.clone().unwrap_or_default();
        let none = vec![];
        let live = mcp_page::Live { session: self.st.session.is_some(), tools: self.st.mcp.tools.get(&sid).unwrap_or(&none), ready: self.st.mcp.ready.get(&sid) };
        let outs = page.ui(ui, env.sizes, &live);
        for o in outs {
            match o {
                PageOut::Close => {
                    self.mcp_page = None;
                    self.refresh_mcp();
                    self.st.focus_input = true;
                }
                PageOut::Changed => self.refresh_mcp(),
            }
        }
    }

    pub fn pick_folder(&mut self) {
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let start = self
            .project
            .as_ref()
            .and_then(|p| Path::new(p).parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()));
        std::thread::spawn(move || {
            let d = rfd::FileDialog::new().set_title("Choose a project folder").set_directory(start).pick_folder();
            let _ = tx.send(d);
            ctx.request_repaint();
        });
        self.folder_rx = Some(rx);
    }

    /// The paperclip: pictures to attach, picked in a file dialog.
    fn pick_pictures(&mut self) {
        if self.pick_rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let start = self.st.project.clone().unwrap_or_else(home);
        std::thread::spawn(move || {
            let files = rfd::FileDialog::new()
                .set_title("Attach pictures")
                .set_directory(start)
                .add_filter("Pictures", &crate::store::IMAGE_EXTS)
                .pick_files()
                .unwrap_or_default();
            let _ = tx.send(files);
            ctx.request_repaint();
        });
        self.pick_rx = Some(rx);
    }

    /// The screenshot hook's `PASTE:` steps on this screen's composer (`REPORT` is the app's): `READY` (the window and the
    /// composer have focus; says so on stderr, for a driver to press the keys), `WAIT[:n]` (n pictures, none on its way),
    /// `TEXT:<s>`, `SEND`. False while it waits.
    pub fn paste_step(&mut self, step: &str, arg: &str, ctx: &egui::Context, env: &Env) -> bool {
        match step {
            "READY" => {
                // (asking for focus every frame keeps an X11 window from ever getting it)
                if !ctx.memory(|m| m.has_focus(composer_id())) {
                    self.st.focus_input = true;
                    return false;
                }
                if !ctx.input(|i| i.focused) {
                    return false;
                }
                eprintln!("PASTE:READY {arg}");
            }
            "WAIT" => {
                let done = self.st.pics_on_way == 0 && self.st.pics.len() >= arg.parse().unwrap_or(1);
                if done {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
                    eprintln!("PASTE:WAIT done at {now:.3}");
                }
                return done;
            }
            "TEXT" => return self.st.input.contains(arg),
            "SEND" => {
                if !self.can_send(env) || self.st.running {
                    return false;
                }
                self.send(env);
            }
            _ => {}
        }
        true
    }

    /// One step of the screenshot hook (`LLM_PANEL_PROMPTS`, without the `CODE:` prefix); false
    /// while it's still waiting for something.
    pub fn test_step(&mut self, step: &str, env: &Env) -> bool {
        let (cmd, arg) = step.split_once(':').unwrap_or((step, ""));
        match cmd {
            "SEND" | "STEER" => {
                if !self.can_send(env) || self.st.pics_on_way > 0 {
                    return false;
                }
                self.st.input = arg.to_string();
                self.send(env);
            }
            // pictures for the composer, as the paperclip's dialog gives them (or dropped on the window)
            "ATTACH" => self.add_files(arg.split(',').map(PathBuf::from).collect()),
            "DROP" => self.dropped(arg.split(',').map(PathBuf::from).collect()),
            // this many pictures in the composer, none still on its way
            "PICS" => return self.st.pics_on_way == 0 && self.st.pics.len() >= arg.parse().unwrap_or(1),
            "UNTIL" => {
                return match arg {
                    "approval" => self.waiting().is_some(),
                    // a question card, or a plan card, is up
                    "question" => self.open_question().is_some_and(|(_, k)| k == QuestionKind::Ask),
                    "planready" => self.open_question().is_some_and(|(_, k)| k == QuestionKind::Plan),
                    // either card, or the turn ended without one
                    "card" => self.open_question().is_some() || (self.st.server.is_some() && !self.st.running),
                    "installed" => self.st.install.is_none() && self.st.server.is_some(),
                    "cmd" => self.st.items.iter().any(|it| matches!(it, Item::Step(s) if s.kind() == Kind::Run && s.state == StepState::Running)),
                    "plan" => self.st.items.iter().any(|it| matches!(it, Item::Step(s) if s.todos.is_some())),
                    "idle" => self.st.server.is_some() && !self.st.running && !self.st.compacting,
                    "rules" => !self.st.rules.is_empty(),
                    "model" => env.status == Status::Ready,
                    "nomodel" => env.status == Status::Stopped,
                    "norules" => self.st.rules.is_empty(),
                    "running" => self.st.running,
                    "ready" => self.st.server.is_some() || self.st.down.is_some(),
                    // the review list is up (and no store job runs), or empty
                    "review" => !self.st.review.rows.is_empty() && self.review_idle() && !self.st.running,
                    "noreview" => self.st.review.rows.is_empty() && self.review_idle(),
                    // the project's MCP card is up; the session's MCP tools are known
                    "mcpcard" => self.st.mcp_ask.is_some(),
                    "mcp" => self.st.session.as_ref().is_some_and(|s| self.st.mcp.tools.contains_key(s)),
                    "checked" | "catalog" => self.mcp_page.as_mut().is_none_or(|p| p.test_step("UNTIL", arg)),
                    "termbusy" => self.term.busy(),
                    "termidle" => !self.term.busy(),
                    a => match a.strip_prefix("tools=").and_then(|n| n.parse::<usize>().ok()) {
                        Some(n) => self.st.items.iter().filter(|it| matches!(it, Item::Step(s) if s.finished())).count() >= n,
                        None => true,
                    },
                };
            }
            "WAIT" => {
                let t0 = *self.test_wait.get_or_insert_with(Instant::now);
                if t0.elapsed() < Duration::from_millis(arg.parse().unwrap_or(1000)) {
                    return false;
                }
                self.test_wait = None;
            }
            // answer the next card; skipped if the turn ends without one
            "ALLOW" | "ALWAYS" | "DENY" => {
                let Some(i) = self.waiting() else { return !self.st.running };
                let d = match cmd {
                    "ALLOW" => PermissionDecision::Allow,
                    "ALWAYS" => PermissionDecision::AllowAlways,
                    _ => PermissionDecision::Deny,
                };
                self.answer(i, d);
            }
            // answer every card the same way until the turn ends
            "ANSWERALL" => {
                if let Some(i) = self.waiting() {
                    let d = if arg == "always" { PermissionDecision::AllowAlways } else { PermissionDecision::Allow };
                    self.answer(i, d);
                }
                return !self.st.running && self.waiting().is_none();
            }
            // the question card: ANSWER:2 picks the second option, ANSWER:<words> answers in
            // words; skipped if the turn ends without one
            "ANSWER" => {
                let Some((i, QuestionKind::Ask)) = self.open_question() else { return !self.st.running };
                match arg.parse::<usize>() {
                    Ok(n) if n >= 1 => self.choose(i, n - 1),
                    _ => self.answer_question(i, arg),
                }
            }
            // the plan card: BUILD (in the mode it shows) or BUILD:turbo, KEEPPLANNING:<what to change>
            "BUILD" | "KEEPPLANNING" => {
                let Some((i, QuestionKind::Plan)) = self.open_question() else { return !self.st.running };
                if cmd == "KEEPPLANNING" {
                    self.keep_planning(i, arg);
                } else {
                    if !arg.is_empty() {
                        self.st.build_pick = Some(ApprovalMode::from_key(arg));
                    }
                    self.build(i);
                }
            }
            "BUILDIN" => self.st.build_pick = Some(ApprovalMode::from_key(arg)),
            // Plan mode on autopilot: each question gets its first option (or "Your call.") and
            // approval cards are refused (in Turbo only risky calls ask). With a mode, each plan is
            // built in it, until the turn ends; without one, until a plan card is up.
            "PLANALL" => {
                match self.open_question() {
                    Some((i, QuestionKind::Ask)) => {
                        let has_options = matches!(self.st.items.get(i), Some(Item::Step(s)) if s.ask.as_ref().is_some_and(|a| !a.options.is_empty()));
                        if has_options {
                            self.choose(i, 0);
                        } else {
                            self.answer_question(i, "Your call.");
                        }
                    }
                    Some((i, QuestionKind::Plan)) if !arg.is_empty() => {
                        self.st.build_pick = Some(ApprovalMode::from_key(arg));
                        self.build(i);
                    }
                    _ => {}
                }
                if let Some(i) = self.waiting() {
                    self.answer(i, PermissionDecision::Deny);
                }
                let plan_up = self.open_question().is_some_and(|(_, k)| k == QuestionKind::Plan);
                let ended = !self.st.running && self.open_question().is_none() && self.waiting().is_none() && self.st.pending_build.is_none();
                return ended || (arg.is_empty() && plan_up);
            }
            // a screenshot now, and the run goes on (LLM_PANEL_SHOT takes the last one)
            "SHOT" => match &self.shot {
                Some(s) if s.done.load(Ordering::Relaxed) => self.shot = None,
                Some(_) => return false,
                None => {
                    self.shot = Some(Shot { path: arg.to_string(), asked: false, done: Arc::default() });
                    return false;
                }
            },
            "PLANKEY" => self.toggle_plan(),
            // text in the composer, not sent
            "TYPE" => self.st.input = arg.to_string(),
            "THINK" => {
                let e = match arg {
                    "on" | "" if !self.st.think.thinks() => Effort::default(),
                    "on" => self.st.think,
                    "" => Effort::Off,
                    level => Effort::parse(level).unwrap_or(self.st.think),
                };
                if e != self.st.think {
                    self.st.think = e;
                    self.st.out.push(Out::Think(e));
                }
            }
            "THINKMENU" => effort_ui::open_menu(&self.ctx, "code"),
            "INSTALL" => self.start_install(),
            "PAUSE" => agent::MOCK_PAUSED.store(true, Ordering::Relaxed),
            "PLAY" => agent::MOCK_PAUSED.store(false, Ordering::Relaxed),
            "OPEN" => {
                let open = |i: usize, s: &Step| match arg {
                    "edits" => s.open || matches!(s.kind(), Kind::Edit | Kind::Write | Kind::Patch),
                    "all" => true,
                    "none" => false,
                    n => s.open || n.parse::<usize>().ok() == Some(i),
                };
                self.st.items.change(
                    |i, it| matches!(it, Item::Step(s) if open(i, s) != s.open),
                    |_, it| {
                        if let Item::Step(s) = it {
                            s.open = !s.open;
                        }
                    },
                );
            }
            "PROJECT" => self.open_project(arg.to_string()),
            "NOPROJECT" => self.close_project(),
            "NEW" => self.new_session(),
            "SESSION" => {
                let list = self.project_sessions();
                if list.is_empty() {
                    return false;
                }
                let n = arg.parse::<usize>().unwrap_or(0).min(list.len() - 1);
                self.resume(list[n].session_id.clone());
            }
            "SCROLL" => {
                // to the n-th tool step (0 = first), or to an item kind: "edit"
                let steps: Vec<usize> = self
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| match it {
                        Item::Step(s) => arg != "edit" || matches!(s.kind(), Kind::Edit | Kind::Write | Kind::Patch),
                        _ => false,
                    })
                    .map(|(i, _)| i)
                    .collect();
                let n = arg.parse::<usize>().unwrap_or(0);
                self.st.scroll_to_item = steps.get(n.min(steps.len().saturating_sub(1))).copied();
            }
            "COMPACT" => self.compact(),
            // open the session's rules list; REVOKE takes back the first rule (REVOKE:edits, that one)
            "RULES" => self.st.show_rules = true,
            "REVOKE" => {
                let pick = self.st.rules.iter().find(|r| arg != "edits" || **r == AlwaysRule::Edits);
                if let Some(r) = pick.cloned() {
                    self.acts.push(Act::Revoke(r));
                    self.apply(env);
                }
            }
            "REWIND" => self.rewind(),
            "UNDO" => self.undo_rewind(),
            "STOP" => self.cancel(),
            "MODE" => self.set_approval_mode(ApprovalMode::from_key(arg)),
            // the MCP page and the project's MCP card
            "MCP" => self.open_mcp(),
            "MCPCLOSE" => {
                self.mcp_page = None;
                self.refresh_mcp();
            }
            "MCPALLOW" | "MCPDENY" => self.answer_mcp(cmd == "MCPALLOW"),
            c if c.starts_with("MCP") => {
                if self.mcp_page.is_none() {
                    self.open_mcp();
                }
                return self.mcp_page.as_mut().is_none_or(|p| p.test_step(c, arg));
            }
            "MODEMENU" => self.st.show_mode_menu = true,
            "MENU" => self.st.show_menu = true,
            // the terminal: TERM shows or hides it, TERMTYPE types (\n is Enter), TERMRUN runs the
            // saved Run command, TERMASKRUN opens the Run command field
            "TERM" => self.toggle_terminal(),
            "TERMTYPE" => self.term.send_text(&arg.replace("\\n", "\n")),
            "TERMRUN" => return self.term.run(),
            "TERMASKRUN" => self.term.ask_run_command(),
            "REJECTASK" => self.st.review.confirm_reject = Some(arg.to_string()),
            // review rows by file (ACCEPT:src/a.py), or all of them as the buttons do (Reject all
            // leaves files that may hold the user's changes from the terminal)
            "ACCEPT" | "REJECT" | "ACCEPTALL" | "REJECTALL" => {
                let files: Vec<String> = self
                    .review
                    .rows
                    .iter()
                    .filter(|r| match cmd {
                        "ACCEPTALL" => true,
                        "REJECTALL" => r.change.can_reject && !r.yours,
                        _ => r.change.path == arg,
                    })
                    .map(|r| r.change.path.clone())
                    .collect();
                if files.is_empty() {
                    return self.review_idle();
                }
                self.acts.push(if cmd.starts_with("ACCEPT") { Act::Accept(files) } else { Act::Reject(files) });
                self.apply(env);
            }
            "REVIEWOPEN" => {
                for r in &mut self.st.review.rows {
                    r.open = arg.is_empty() || r.change.path == arg;
                }
            }
            _ => {}
        }
        true
    }

    /// Y / A / N answer an approval, digits a question (its options), Y / N a plan (and 1 to 3 pick
    /// the mode it's built in); Esc stops. Only while nothing has keyboard focus. Shift+Tab turns
    /// Plan mode on and off wherever the keyboard is, but in the terminal.
    pub fn keys(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.shot.as_mut().filter(|s| !s.asked) {
            s.asked = true;
            let (path, done, ctx2) = (s.path.clone(), s.done.clone(), ctx.clone());
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size;
                let buf: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                if let Some(im) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
                    let _ = im.save(&path);
                }
                done.store(true, Ordering::Relaxed);
                ctx2.request_repaint();
            })));
        }
        let popup = egui::Popup::is_any_open(ctx);
        if !popup && !self.terminal_has_focus() && self.plan_key_ok() && ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
            // (the key would also move the keyboard focus)
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            self.toggle_plan();
        }
        if ctx.egui_wants_keyboard_input() || popup || self.terminal_has_focus() {
            return;
        }
        if self.waiting().is_some() {
            let pressed = ctx.input(|i| {
                if i.modifiers.any() {
                    None
                } else if i.key_pressed(Key::Y) {
                    Some(PermissionDecision::Allow)
                } else if i.key_pressed(Key::A) {
                    Some(PermissionDecision::AllowAlways)
                } else if i.key_pressed(Key::N) {
                    Some(PermissionDecision::Deny)
                } else {
                    None
                }
            });
            if let (Some(d), Some(i)) = (pressed, self.waiting()) {
                self.answer(i, d);
            }
            return;
        }
        let Some((i, kind)) = self.open_question() else { return };
        const DIGITS: [Key; 9] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        let (digit, yes, no) = ctx.input(|i| {
            if i.modifiers.any() {
                (None, false, false)
            } else {
                (DIGITS.iter().position(|k| i.key_pressed(*k)), i.key_pressed(Key::Y), i.key_pressed(Key::N))
            }
        });
        match kind {
            QuestionKind::Ask => {
                if let Some(n) = digit {
                    self.choose(i, n);
                }
            }
            QuestionKind::Plan => {
                if let Some(m) = digit.and_then(|n| ApprovalMode::BUILD.get(n)) {
                    self.st.build_pick = Some(*m);
                }
                if yes {
                    self.build(i);
                } else if no {
                    self.keep_planning(i, "");
                }
            }
        }
    }

    /// Shift+Tab switches Plan mode: a project is open, and the MCP page isn't.
    fn plan_key_ok(&self) -> bool {
        self.st.project.is_some() && self.mcp_page.is_none()
    }
}

// ======================================================================= drawing helpers


fn column(ui: &Ui) -> (f32, f32) {
    let avail = ui.available_width();
    let w = (avail - 48.0).min(COLUMN);
    (w, ((avail - w) / 2.0).max(0.0))
}

/// A button for the approval card: `label` with its key on the right. `primary` uses the accent.
fn choice_btn(ui: &mut Ui, label: &str, key: &str, primary: bool, size: f32) -> egui::Response {
    let font = if primary { theme::semibold(size) } else { FontId::proportional(size) };
    let g = ui.painter().layout_no_wrap(label.to_string(), font, theme::STRONG);
    let kg = ui.painter().layout_no_wrap(key.to_string(), FontId::monospace(size - 2.0), theme::FAINT);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + kg.size().x + 34.0, 32.0), Sense::click());
    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let tint = theme::LILAC;
    let (fill, line) = if primary {
        let f = if down { 0.14 } else if hot { 0.28 } else { 0.18 };
        let l = if hot { 0.78 } else { 0.58 };
        (theme::mix(theme::SURFACE, tint, f), theme::mix(theme::BORDER_STRONG, tint, l))
    } else {
        (if hot { theme::HOVER } else { theme::RAISED }, theme::BORDER_STRONG)
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(theme::R), fill);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
    let y = rect.center().y;
    p.galley(egui::pos2(rect.left() + 14.0, y - g.size().y / 2.0), g.clone(), theme::STRONG);
    p.galley(egui::pos2(rect.right() - 12.0 - kg.size().x, y - kg.size().y / 2.0), kg, theme::FAINT);
    resp
}

/// A dark monospace block of `lines`, at most `limit` of them unless `all`. `tail` keeps the last
/// lines instead of the first. Returns true when "show more / fewer" was clicked.
fn mono_block(ui: &mut Ui, id: Id, text: &str, limit: usize, all: bool, tail: bool, size: f32, dropped: usize) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let n = lines.len();
    let mut toggled = false;
    let shown: &[&str] = if all || n <= limit {
        &lines
    } else if tail {
        &lines[n - limit..]
    } else {
        &lines[..limit]
    };
    let hidden = n - shown.len();
    Frame::new()
        .fill(theme::CODE)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::R_BOX))
        .inner_margin(Margin { left: 12, right: 12, top: 8, bottom: 8 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            let more = |ui: &mut Ui, label: String| -> bool {
                let r = ui.add(Label::new(RichText::new(label).size(size - 1.0).color(theme::FAINT)).sense(Sense::click()).selectable(false));
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    ui.painter().line_segment([r.rect.left_bottom(), r.rect.right_bottom()], Stroke::new(1.0, theme::FAINT));
                }
                r.clicked()
            };
            if hidden > 0 && tail && more(ui, format!("{} {hidden} earlier line{}", icon::UP, if hidden == 1 { "" } else { "s" })) {
                toggled = true;
            }
            if dropped > 0 && all {
                ui.label(RichText::new(format!("… {} of output not kept …", fmt_bytes(dropped))).size(size - 1.0).color(theme::FAINT));
            }
            let body = if shown.is_empty() { String::new() } else { shown.join("\n") };
            egui::ScrollArea::horizontal().id_salt(id.with("h")).show(ui, |ui| {
                let job = egui::text::LayoutJob::simple(body, FontId::monospace(size), theme::TEXT, f32::INFINITY);
                ui.add(Label::new(job).selectable(true).wrap_mode(egui::TextWrapMode::Extend));
            });
            if hidden > 0 && !tail && more(ui, format!("{} {hidden} more line{}", icon::DOWN, if hidden == 1 { "" } else { "s" })) {
                toggled = true;
            }
            if all && n > limit && more(ui, format!("{} Show less", icon::UP)) {
                toggled = true;
            }
        });
    toggled
}

fn fmt_bytes(n: usize) -> String {
    if n >= 1 << 20 { format!("{:.1} MB", n as f64 / (1 << 20) as f64) } else { format!("{} KB", n.div_ceil(1024)) }
}

/// Red/green unified diff. Returns true when "show more / fewer" was clicked.
fn diff_block(ui: &mut Ui, d: &Diff, limit: usize, all: bool, size: f32) -> bool {
    let font = FontId::monospace(size);
    let line_h = (size * 1.5).round();
    let n = d.lines.len();
    let shown = if all { n } else { n.min(limit) };
    let max_no = d.lines.iter().filter_map(|l| l.old.max(l.new)).max().unwrap_or(0);
    let digits = max_no.to_string().len().max(2);
    let char_w = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0'));
    let gutter = if d.exact { (digits as f32) * char_w * 2.0 + 20.0 } else { 0.0 };
    let mut toggled = false;
    Frame::new().fill(theme::CODE).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(theme::R_BOX)).inner_margin(Margin::symmetric(0, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width();
        for l in &d.lines[..shown] {
            let (rect, _) = ui.allocate_exact_size(vec2(w, line_h), Sense::hover());
            let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let (bg, sign, fg, sign_col) = match l.kind {
                DKind::Add => (Some(theme::mix(theme::CODE, theme::OK, 0.13)), "+", theme::mix(theme::TEXT, theme::OK, 0.25), theme::OK),
                DKind::Del => (Some(theme::mix(theme::CODE, theme::ERR, 0.13)), "−", theme::mix(theme::TEXT, theme::ERR, 0.25), theme::ERR),
                DKind::Hunk => (Some(theme::mix(theme::CODE, theme::SURFACE, 0.55)), "", theme::FAINT, theme::FAINT),
                DKind::Ctx => (None, "", theme::MUTED, theme::FAINT),
            };
            if let Some(bg) = bg {
                p.rect_filled(rect, 0.0, bg);
            }
            let y = rect.center().y;
            let mut x = rect.left() + 10.0;
            if d.exact && l.kind != DKind::Hunk {
                let num = |v: Option<u32>| v.map(|n| n.to_string()).unwrap_or_default();
                let col_w = digits as f32 * char_w;
                p.text(egui::pos2(x + col_w, y), Align2::RIGHT_CENTER, num(l.old), font.clone(), theme::FAINT);
                p.text(egui::pos2(x + col_w * 2.0 + 8.0, y), Align2::RIGHT_CENTER, num(l.new), font.clone(), theme::FAINT);
            }
            x += gutter;
            if l.kind == DKind::Hunk {
                p.text(egui::pos2(rect.left() + 10.0, y), Align2::LEFT_CENTER, &l.text, font.clone(), fg);
                continue;
            }
            p.text(egui::pos2(x, y), Align2::LEFT_CENTER, sign, font.clone(), sign_col);
            p.text(egui::pos2(x + char_w * 2.0, y), Align2::LEFT_CENTER, &l.text, font.clone(), fg);
        }
        if n > limit {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                let label = if all { format!("{} Show less", icon::UP) } else { format!("{} {} more line{}", icon::DOWN, n - shown, if n - shown == 1 { "" } else { "s" }) };
                let r = ui.add(Label::new(RichText::new(label).size(size - 1.0).color(theme::FAINT)).sense(Sense::click()).selectable(false));
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    toggled = true;
                }
            });
            ui.add_space(2.0);
        }
    });
    toggled
}

/// `+12 −3` in green and red.
fn counts(ui: &mut Ui, d: &Diff, size: f32) {
    if d.removed > 0 {
        ui.add(Label::new(RichText::new(format!("−{}", d.removed)).font(FontId::monospace(size)).color(theme::ERR)).selectable(false));
    }
    if d.added > 0 {
        ui.add(Label::new(RichText::new(format!("+{}", d.added)).font(FontId::monospace(size)).color(theme::OK)).selectable(false));
    }
}

// ======================================================================= drawing

impl CodeScreen {
    // ------------------------------------------------------------ sidebar
    /// The sidebar below the Chat / Code switch: project picker and this project's sessions.
    pub fn sidebar(&mut self, ui: &mut Ui, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        // project picker
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
        let hot = resp.hovered();
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(theme::R), if hot { theme::SURFACE } else { theme::BG });
        p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, if hot { theme::BORDER_STRONG } else { theme::BORDER }), StrokeKind::Inside);
        p.text(rect.left_center() + vec2(18.0, 0.0), Align2::CENTER_CENTER, icon::FOLDER, FontId::proportional(15.0), theme::MUTED);
        let tw = rect.width() - 34.0 - 30.0;
        match &self.st.project {
            Some(dir) => {
                let name = theme::elided(ui, &base_name(dir), theme::semibold(ui_sz), theme::STRONG, tw);
                let path = theme::elided(ui, &tilde(Path::new(dir).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default().as_str()), FontId::proportional(small), theme::FAINT, tw);
                let top = rect.center().y - (name.size().y + path.size().y) / 2.0;
                ui.painter().galley(egui::pos2(rect.left() + 34.0, top), name, theme::STRONG);
                ui.painter().galley(egui::pos2(rect.left() + 34.0, top + 18.0), path, theme::FAINT);
            }
            None => {
                ui.painter().text(rect.left_center() + vec2(34.0, 0.0), Align2::LEFT_CENTER, "Choose a project", FontId::proportional(ui_sz), theme::MUTED);
            }
        }
        ui.painter().text(rect.right_center() - vec2(16.0, 0.0), Align2::CENTER_CENTER, icon::DOWN, FontId::proportional(11.0), theme::FAINT);
        let resp = resp.on_hover_text("Switch project");
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(rect.width() - 8.0);
            for dir in self.st.projects.clone() {
                let cur = self.st.project.as_deref() == Some(dir.as_str());
                let label = format!("{}  {}", if cur { icon::CHECK } else { "    " }, tilde(&dir));
                if ui.button(label).clicked() {
                    self.acts.push(Act::OpenProject(dir));
                }
            }
            if !self.st.projects.is_empty() {
                ui.separator();
            }
            if ui.button(format!("{}  Open folder…", ic::FOLDER_PLUS)).clicked() {
                self.acts.push(Act::OpenFolder);
            }
            if self.st.project.is_some() && ui.button(format!("{}  Close project", icon::CLOSE)).clicked() {
                self.acts.push(Act::CloseProject);
            }
        });
        if resp.clicked() && self.st.projects.is_empty() {
            self.acts.push(Act::OpenFolder);
        }
        ui.add_space(12.0);
        if self.st.project.is_none() {
            self.apply(env);
            return;
        }
        // sessions
        ui.horizontal(|ui| {
            ui.set_height(24.0);
            ui.add_space(8.0);
            ui.add(Label::new(RichText::new("Sessions").size(small).color(theme::FAINT)).selectable(false));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_btn(ui, icon::PLUS, 24.0).on_hover_text("New session (Ctrl+N)").clicked() {
                    self.acts.push(Act::NewSession);
                }
            });
        });
        ui.add_space(2.0);
        let list = self.project_sessions();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let fresh = self.st.session.is_none();
            if fresh {
                self.session_row(ui, None, "New session", "", true, false, ui_sz, small);
            }
            for s in &list {
                let cur = self.st.session.as_deref() == Some(s.session_id.as_str());
                let title = s.title.clone().unwrap_or_else(|| "Untitled session".into());
                let running = cur && self.st.running;
                self.session_row(ui, Some(&s.session_id), &title, &ago(s.updated_at_ms), cur, running, ui_sz, small);
            }
            if list.is_empty() && !fresh {
                ui.add_space(4.0);
            }
        });
        self.apply(env);
    }

    #[allow(clippy::too_many_arguments)]
    fn session_row(&mut self, ui: &mut Ui, id: Option<&str>, title: &str, when: &str, selected: bool, running: bool, ui_sz: f32, small: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
        let hovered = ui.rect_contains_pointer(rect);
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, CornerRadius::same(theme::R), theme::SURFACE);
            let bar = egui::Rect::from_min_size(rect.min + vec2(0.0, 8.0), vec2(2.5, rect.height() - 16.0));
            p.rect_filled(bar, CornerRadius::same(2), theme::LILAC);
        } else if hovered {
            p.rect_filled(rect, CornerRadius::same(theme::R), theme::mix(theme::SIDE, theme::SURFACE, 0.6));
        }
        let right = if running || !when.is_empty() { 40.0 } else { 0.0 };
        let col = if selected { theme::STRONG } else { theme::TEXT };
        let g = theme::elided(ui, title, FontId::proportional(ui_sz), col, rect.width() - 20.0 - right);
        ui.painter().galley(egui::pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0), g, col);
        if running {
            ui.painter().circle_filled(rect.right_center() - vec2(14.0, 0.0), 3.0, theme::accent());
        } else if !when.is_empty() {
            ui.painter().text(rect.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, when, FontId::proportional(small), theme::FAINT);
        }
        if resp.clicked() {
            if let Some(id) = id {
                self.acts.push(Act::Resume(id.to_string()));
            }
        }
    }

    // ------------------------------------------------------------ top bar
    pub fn top_bar(&mut self, ui: &mut Ui, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if !env.sidebar_open {
                if theme::icon_btn(ui, icon::SIDEBAR, 32.0).on_hover_text("Show sidebar (Ctrl+B)").clicked() {
                    self.st.out.push(Out::ShowSidebar);
                }
                ui.add_space(4.0);
            }
            let right_w = 330.0;
            let room = (ui.available_width() - right_w).max(60.0);
            match self.st.project.clone() {
                Some(dir) => {
                    let name = base_name(&dir);
                    let parent = Path::new(&dir).parent().map(|d| format!("{}/", tilde(&d.to_string_lossy()))).unwrap_or_default();
                    let ng = ui.painter().layout_no_wrap(name.clone(), theme::semibold(ui_sz), theme::STRONG);
                    let pg = theme::elided(ui, &parent, FontId::proportional(ui_sz), theme::FAINT, (room - ng.size().x - 8.0).max(20.0));
                    let (r, resp) = ui.allocate_exact_size(vec2(pg.size().x + ng.size().x, 24.0), Sense::hover());
                    ui.painter().galley(egui::pos2(r.left(), r.center().y - pg.size().y / 2.0), pg.clone(), theme::FAINT);
                    ui.painter().galley(egui::pos2(r.left() + pg.size().x, r.center().y - ng.size().y / 2.0), ng, theme::STRONG);
                    resp.on_hover_text(&dir);
                }
                None => {
                    ui.add(Label::new(RichText::new("Code").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = theme::icon_btn(ui, icon::MORE, 32.0).on_hover_text("Session");
                let has_session = self.st.session.is_some();
                let has_turns = self.st.items.iter().any(|it| matches!(it, Item::User { .. }));
                let idle = !self.st.running && !self.st.compacting;
                let sessions = self.project_sessions();
                let mut menu = egui::Popup::menu(&more);
                if std::mem::take(&mut self.st.show_menu) {
                    menu = menu.open_memory(egui::SetOpenCommand::Bool(true));
                }
                menu.show(|ui| {
                    ui.set_min_width(220.0);
                    if ui.add_enabled(self.st.project.is_some(), egui::Button::new(format!("{}  New session  (Ctrl+N)", icon::PLUS))).clicked() {
                        self.acts.push(Act::NewSession);
                    }
                    ui.add_enabled_ui(!sessions.is_empty(), |ui| {
                        ui.menu_button(format!("{}  Resume session", ic::HISTORY), |ui| {
                            ui.set_min_width(260.0);
                            for s in &sessions {
                                let cur = self.st.session.as_deref() == Some(s.session_id.as_str());
                                let title = s.title.clone().unwrap_or_else(|| "Untitled session".into());
                                let label = format!("{}  {}   {}", if cur { icon::CHECK } else { "    " }, first_line(&title, 40), ago(s.updated_at_ms));
                                if ui.button(label).clicked() {
                                    self.acts.push(Act::Resume(s.session_id.clone()));
                                    ui.close();
                                }
                            }
                        });
                    });
                    ui.separator();
                    let can_compact = has_session && idle && self.st.msg_count > COMPACT_MIN;
                    let compact = ui.add_enabled(can_compact, egui::Button::new(format!("{}  Compact", icon::COMPACT)));
                    let compact = if can_compact || !has_session {
                        compact.on_hover_text("Summarize the session so far to free up context")
                    } else {
                        compact.on_disabled_hover_text(format!("Available once the session has more than {COMPACT_MIN} messages"))
                    };
                    if compact.clicked() {
                        self.acts.push(Act::Compact);
                    }
                    if ui.add_enabled(has_session && idle && has_turns, egui::Button::new(format!("{}  Rewind last turn", ic::REWIND))).on_hover_text("Remove your last message and everything after it").clicked() {
                        self.acts.push(Act::Rewind);
                    }
                    if self.st.undo.is_some() && ui.add_enabled(idle, egui::Button::new(format!("{}  Undo rewind", ic::UNDO))).clicked() {
                        self.acts.push(Act::UndoRewind);
                    }
                    ui.separator();
                    if ui.button(format!("{}  MCP servers…", ic::PLUG)).clicked() {
                        self.acts.push(Act::OpenMcp);
                    }
                    // Memory, with its switch (the Chat setting), as wide as the menu's other items
                    let w = ui.min_rect().width().max(220.0);
                    let (row, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(row, CornerRadius::same(4), ui.visuals().widgets.hovered.weak_bg_fill);
                    }
                    let fg = if resp.hovered() { theme::STRONG } else { ui.visuals().widgets.inactive.fg_stroke.color };
                    ui.painter().text(egui::pos2(row.left() + 4.0, row.center().y), Align2::LEFT_CENTER, format!("{}  Memory", crate::memory_ui::BRAIN), FontId::proportional(ui_sz), fg);
                    let track = egui::Rect::from_center_size(egui::pos2(row.right() - 18.0, row.center().y), vec2(28.0, 16.0));
                    let t = ui.ctx().animate_bool_with_time(resp.id, env.memory, 0.12);
                    ui.painter().rect_filled(track, CornerRadius::same(8), theme::mix(theme::RAISED, theme::mix(theme::SURFACE, theme::accent(), 0.62), t));
                    ui.painter().circle_filled(egui::pos2(egui::lerp(track.left() + 8.0..=track.right() - 8.0, t), track.center().y), 5.5, theme::mix(theme::MUTED, theme::STRONG, t));
                    let resp = resp.on_hover_text(if env.memory {
                        "Memory is on: new sessions get your memory note in their prompt. Click to turn it off (Chat too)."
                    } else {
                        "Memory is off. Click to turn it on (Chat too)."
                    });
                    if resp.clicked() {
                        self.acts.push(Act::ToggleMemory);
                    }
                    if ui.button(format!("{}  Edit memory…", icon::NOTE)).clicked() {
                        self.acts.push(Act::EditMemory);
                        ui.close();
                    }
                    ui.separator();
                    let term = if self.term_open { "Hide terminal  (Ctrl+`)" } else { "Terminal  (Ctrl+`)" };
                    if ui.button(format!("{}  {term}", icon::TERMINAL)).clicked() {
                        self.acts.push(Act::ToggleTerminal);
                    }
                    if ui
                        .add_enabled(self.st.project.is_some(), egui::Button::new(format!("{}  Open in system terminal", ic::OPEN_OUT)))
                        .on_hover_text("Open the project folder in your own terminal app")
                        .clicked()
                    {
                        self.acts.push(Act::SystemTerminal);
                    }
                    ui.separator();
                    if ui.button(format!("{}  Open folder…", ic::FOLDER_PLUS)).clicked() {
                        self.acts.push(Act::OpenFolder);
                    }
                    if self.st.project.is_some() && ui.button(format!("{}  Close project", icon::CLOSE)).clicked() {
                        self.acts.push(Act::CloseProject);
                    }
                });
                self.term_button(ui, env);
                self.mcp_button(ui, env);
                if has_session && !self.st.rules.is_empty() && self.mode() == ApprovalMode::Ask {
                    self.rules_button(ui, env);
                }
                // context meter, as in the chat top bar (once the session has reported its size)
                if let Some(used) = self.st.ctx_used.filter(|_| self.st.session.is_some()) {
                    let n = self.st.budget.unwrap_or(env.n_ctx).max(1);
                    // just compacted: the new size is known after the next reply
                    let used = if self.st.ctx_stale { 0 } else { used };
                    let frac = (used as f32 / n as f32).clamp(0.0, 1.0);
                    let col = if frac > 0.95 { theme::ERR } else if frac > 0.85 { theme::WARN } else { theme::MUTED };
                    ui.add_space(8.0);
                    let (label, tip) = if self.st.ctx_stale {
                        (format!("– / {}", fmt_k(n)), "Compacted. The new size shows after the next reply.".to_string())
                    } else {
                        (format!("{} / {}", fmt_k(used), fmt_k(n)), format!("Context used by this session: {used} of {n} tokens"))
                    };
                    ui.add(Label::new(RichText::new(label).size(small).color(theme::MUTED)).selectable(false)).on_hover_text(&tip);
                    ui.add_space(4.0);
                    let (r, resp) = ui.allocate_exact_size(vec2(56.0, 4.0), Sense::hover());
                    ui.painter().rect_filled(r, 2.0, theme::BORDER_STRONG);
                    let mut fr = r;
                    fr.set_width((r.width() * frac).max(if used > 0 { 3.0 } else { 0.0 }));
                    ui.painter().rect_filled(fr, 2.0, col);
                    resp.on_hover_text(tip);
                }
                // model
                ui.add_space(14.0);
                let (name, dot) = self.model_label(env);
                ui.add(Label::new(RichText::new(name).size(small).color(theme::MUTED)).selectable(false)).on_hover_text("Model the agent uses");
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.0, dot);
            });
        });
        self.apply(env);
    }

    /// The terminal button in the top bar, with a dot while a command runs in the terminal.
    fn term_button(&mut self, ui: &mut Ui, env: &Env) {
        let (_, _, small) = env.sizes;
        ui.add_space(4.0);
        let btn = theme::flat_btn(ui, icon::TERMINAL, small + 2.0, 28.0, true, self.term_open);
        let busy = self.term.busy();
        if busy {
            ui.painter().circle_filled(btn.rect.right_top() + vec2(-6.0, 6.0), 3.5, theme::OK);
        }
        let tip = match (self.term_open, busy) {
            (true, true) => "Hide the terminal (Ctrl+`). A command is running in it.",
            (false, true) => "Show the terminal (Ctrl+`). A command is running in it.",
            (true, false) => "Hide the terminal (Ctrl+`)",
            (false, false) => "Terminal: your shell in the project folder (Ctrl+`)",
        };
        if btn.on_hover_text(tip).clicked() {
            self.acts.push(Act::ToggleTerminal);
        }
    }

    /// The plug in the top bar: how many MCP servers are on, with a dot when something needs a look.
    fn mcp_button(&mut self, ui: &mut Ui, env: &Env) {
        let (_, _, small) = env.sizes;
        let (mine, theirs) = self.st.mcp_on;
        let total = mine + theirs;
        let sid = self.st.session.clone().unwrap_or_default();
        let ready = self.st.mcp.ready.get(&sid);
        let failed: Vec<String> = ready.map(|r| r.1.clone()).unwrap_or_default();
        let tools = self.st.mcp.tools.get(&sid).map(Vec::len).unwrap_or(0);
        let label = if total > 0 { format!("{}  {total}", ic::PLUG) } else { ic::PLUG.to_string() };
        ui.add_space(4.0);
        let btn = theme::flat_btn(ui, &label, small + 1.0, 28.0, true, self.mcp_page.is_some());
        let warn = self.st.mcp_ask.is_some() || !failed.is_empty() || self.st.mcp_broken;
        if warn {
            ui.painter().circle_filled(btn.rect.right_top() + vec2(-6.0, 6.0), 3.5, theme::WARN);
        }
        let mut tip = match total {
            0 => "MCP servers: none on".to_string(),
            1 => "MCP servers: 1 on".to_string(),
            n => format!("MCP servers: {n} on"),
        };
        if theirs > 0 {
            tip.push_str(&format!(" ({theirs} from this project)"));
        }
        if self.st.session.is_some() && ready.is_some() {
            tip.push_str(&format!("\nThis session: {tools} MCP tools"));
        }
        if !failed.is_empty() {
            tip.push_str(&format!("\nDidn't start: {}", failed.join(", ")));
        }
        if self.st.mcp_ask.is_some() {
            tip.push_str("\nThis project's own servers wait for your answer");
        }
        if self.st.mcp_broken {
            tip.push_str("\n~/local-llm/mcp.json can't be read");
        }
        if btn.on_hover_text(tip).clicked() {
            self.acts.push(if self.mcp_page.is_some() { Act::CloseMcp } else { Act::OpenMcp });
        }
    }

    /// The shield in the top bar: what this session may do without asking, each with a way to take
    /// it back.
    fn rules_button(&mut self, ui: &mut Ui, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        let n = self.st.rules.len();
        ui.add_space(4.0);
        let btn = theme::flat_btn(ui, &format!("{}  {n}", ic::ALLOWED), small + 1.0, 28.0, true, false).on_hover_text(if n == 1 {
            "1 rule: allowed without asking in this session".to_string()
        } else {
            format!("{n} rules: allowed without asking in this session")
        });
        let mut pop = egui::Popup::menu(&btn).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        if std::mem::take(&mut self.st.show_rules) {
            pop = pop.open_memory(egui::SetOpenCommand::Bool(true));
        }
        let rules = self.st.rules.clone();
        pop.show(|ui| {
            ui.set_width(340.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(Label::new(RichText::new("Allowed without asking").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                    ui.add(Label::new(RichText::new("In this session only. Remove a rule to be asked again.").size(small).color(theme::FAINT)).selectable(false));
                });
            });
            ui.add_space(8.0);
            for rule in rules {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
                let (ic_, text, font) = match &rule {
                    AlwaysRule::Edits => (icon::EDIT, "All file edits".to_string(), FontId::proportional(ui_sz)),
                    AlwaysRule::Command { command } => (icon::TERMINAL, first_line(command, 200), FontId::monospace(small)),
                    AlwaysRule::McpTool { tool } => {
                        let text = crate::mcp::split_tool(tool).map(|(t, server)| format!("{t}  ·  {server} (MCP)")).unwrap_or_else(|| tool.clone());
                        (ic::PLUG, text, FontId::proportional(ui_sz))
                    }
                };
                let p = ui.painter();
                p.text(egui::pos2(row.left() + 13.0, row.center().y), Align2::CENTER_CENTER, ic_, FontId::proportional(15.0), theme::MUTED);
                let x = egui::Rect::from_center_size(egui::pos2(row.right() - 18.0, row.center().y), vec2(28.0, 28.0));
                let g = theme::elided(ui, &text, font, theme::TEXT, x.left() - row.left() - 36.0);
                ui.painter().galley(egui::pos2(row.left() + 29.0, row.center().y - g.size().y / 2.0), g, theme::TEXT);
                if let AlwaysRule::Command { command } = &rule {
                    resp.on_hover_text(RichText::new(command).font(FontId::monospace(small)));
                }
                let r = ui.put(x, |ui: &mut Ui| theme::icon_btn(ui, icon::CLOSE, 28.0)).on_hover_text("Remove: ask again next time");
                if r.clicked() {
                    self.acts.push(Act::Revoke(rule.clone()));
                }
            }
            ui.add_space(4.0);
        });
    }

    fn model_label(&self, env: &Env) -> (String, Color32) {
        let name = match &self.st.model {
            Some(m) if *m == env.model_id => env.model_name.clone(),
            Some(m) => m.clone(),
            None => env.model_name.clone(),
        };
        if self.is_mock() {
            return (format!("{name} · demo engine"), theme::WARN);
        }
        if env.remote {
            return ("Local model needed".into(), theme::FAINT);
        }
        let dot = match env.status {
            Status::Ready => theme::OK,
            Status::Loading | Status::Stopping => theme::WARN,
            Status::Crashed => theme::ERR,
            Status::Stopped => theme::FAINT,
        };
        (name, dot)
    }

    // ------------------------------------------------------------ empty and error states
    fn centered(ui: &mut Ui, width: f32, top: f32, add: impl FnOnce(&mut Ui)) {
        let block = width.min(ui.available_width() - 56.0);
        let pad = ((ui.available_width() - block) / 2.0).max(0.0);
        ui.add_space((ui.available_height() * top).max(28.0));
        ui.horizontal_top(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(block);
                ui.spacing_mut().item_spacing.y = 8.0;
                add(ui);
            });
        });
    }

    /// `always`: Ask mode, where a card offers "Always allow".
    fn keys_hint(ui: &mut Ui, small: f32, mode: ApprovalMode) {
        let answers = match mode {
            ApprovalMode::Ask => (&["Y", "A", "N"][..], "Allow · Always · Deny"),
            ApprovalMode::Review | ApprovalMode::Turbo => (&["Y", "N"][..], "Allow · Deny"),
            ApprovalMode::Plan => (&["Y", "N"][..], "Build it · Keep planning"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
            for (keys, lbl) in [(&["Enter"][..], "Send"), (&["Shift+Enter"], "New line"), (&["Esc"], "Stop"), answers, (&["Shift+Tab"], "Plan mode")] {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for k in keys {
                        theme::keycap(ui, k, small - 0.5);
                    }
                    ui.add_space(2.0);
                    ui.add(Label::new(RichText::new(lbl).size(small).color(theme::FAINT)).selectable(false));
                });
            }
        });
    }

    fn down_state(&mut self, ui: &mut Ui, env: &Env, reason: DownReason, msg: &str) {
        let (body, ui_sz, small) = env.sizes;
        let (title, ic_) = match reason {
            DownReason::NotInstalled => ("Install the coding agent", ic::PLUG),
            DownReason::Unreachable => ("Couldn't start the coding agent", icon::WARNING),
            DownReason::Exited => ("The coding agent stopped", icon::WARNING),
        };
        let install = self.st.install.as_ref().map(|i| (i.frac, i.line.clone()));
        let error = self.st.install_error.clone();
        let acts = &mut self.acts;
        Self::centered(ui, 560.0, 0.2, |ui| {
            ui.add(Label::new(RichText::new(ic_).size(28.0).color(theme::MUTED)).selectable(false));
            ui.add(Label::new(RichText::new(title).font(theme::semibold(body + 6.0)).color(theme::STRONG)).selectable(false));
            if reason != DownReason::NotInstalled {
                ui.add(Label::new(RichText::new(msg).size(ui_sz).color(theme::MUTED)).wrap().selectable(true));
                ui.add_space(8.0);
                if theme::tinted_btn(ui, &format!("{}  Try again", icon::RETRY), theme::LILAC, ui_sz, vec2(124.0, 34.0), true).clicked() {
                    acts.push(Act::Retry);
                }
                return;
            }
            let mb = crate::jcode::ASSET_BYTES as f64 / 1e6;
            ui.add(
                Label::new(
                    RichText::new(format!(
                        "The Code screen runs tasks with jcode, an open-source coding agent (MIT licence). LLM Panel downloads jcode {} from GitHub ({mb:.0} MB), checks it against a known checksum, and keeps it in ~/local-llm/jcode.",
                        crate::jcode::VERSION
                    ))
                    .size(ui_sz)
                    .color(theme::MUTED),
                )
                .wrap()
                .selectable(false),
            );
            ui.add_space(8.0);
            match install {
                Some((frac, line)) => {
                    let w = ui.available_width();
                    let (r, _) = ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
                    ui.painter().rect_filled(r, 3.0, theme::BORDER_STRONG);
                    let mut fr = r;
                    fr.set_width((r.width() * frac.clamp(0.0, 1.0)).max(6.0));
                    ui.painter().rect_filled(fr, 3.0, theme::accent());
                    ui.horizontal(|ui| {
                        ui.add(Label::new(RichText::new(line).size(small).color(theme::MUTED)).selectable(false));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(egui::Button::new(RichText::new("Cancel").size(small))).clicked() {
                                acts.push(Act::CancelInstall);
                            }
                        });
                    });
                }
                None => {
                    if let Some(e) = &error {
                        let col = if e.ends_with("cancelled.") { theme::MUTED } else { theme::ERR };
                        ui.add(Label::new(RichText::new(e).size(small).color(col)).wrap().selectable(true));
                        ui.add_space(4.0);
                    }
                    let label = if error.is_some() { format!("{}  Try again", icon::RETRY) } else { format!("{}  Install jcode", ic::DOWNLOAD) };
                    if theme::tinted_btn(ui, &label, theme::LILAC, ui_sz, vec2(150.0, 34.0), true).clicked() {
                        acts.push(Act::Install);
                    }
                }
            }
        });
    }

    fn no_project_state(&mut self, ui: &mut Ui, env: &Env) {
        let (body, ui_sz, small) = env.sizes;
        let projects = self.st.projects.clone();
        let acts = &mut self.acts;
        Self::centered(ui, 600.0, 0.16, |ui| {
            ui.add(Label::new(RichText::new("Open a project").font(theme::semibold(body + 8.0)).color(theme::STRONG)).selectable(false));
            ui.add(
                Label::new(RichText::new("Pick a project folder. The agent reads files, edits them and runs commands there, and asks before it changes anything.").size(ui_sz).color(theme::MUTED))
                    .wrap()
                    .selectable(false),
            );
            ui.add_space(6.0);
            if theme::tinted_btn(ui, &format!("{}  Open folder…", ic::FOLDER_PLUS), theme::LILAC, ui_sz, vec2(150.0, 34.0), true).clicked() {
                acts.push(Act::OpenFolder);
            }
            if !projects.is_empty() {
                ui.add_space(16.0);
                ui.add(Label::new(RichText::new("Recent projects").size(small).color(theme::FAINT)).selectable(false));
                ui.spacing_mut().item_spacing.y = 2.0;
                for dir in projects.iter().take(6) {
                    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                    let hot = resp.hovered();
                    if hot {
                        ui.painter().rect_filled(rect, CornerRadius::same(theme::R), theme::SURFACE);
                    }
                    let p = ui.painter();
                    p.text(rect.left_center() + vec2(14.0, 0.0), Align2::CENTER_CENTER, icon::FOLDER, FontId::proportional(14.0), theme::MUTED);
                    let name = p.layout_no_wrap(base_name(dir), theme::semibold(ui_sz), if hot { theme::STRONG } else { theme::TEXT });
                    let nw = name.size().x;
                    p.galley(egui::pos2(rect.left() + 32.0, rect.center().y - name.size().y / 2.0), name, theme::TEXT);
                    let path = theme::elided(ui, &tilde(dir), FontId::proportional(small), theme::FAINT, (rect.width() - nw - 56.0).max(20.0));
                    ui.painter().galley(egui::pos2(rect.left() + 44.0 + nw, rect.center().y - path.size().y / 2.0), path, theme::FAINT);
                    if resp.clicked() {
                        acts.push(Act::OpenProject(dir.clone()));
                    }
                }
                ui.spacing_mut().item_spacing.y = 8.0;
            }
            ui.add_space(20.0);
            Self::keys_hint(ui, small, ApprovalMode::Ask);
        });
    }

    fn project_state(&mut self, ui: &mut Ui, env: &Env) {
        let (body, ui_sz, small) = env.sizes;
        let dir = self.st.project.clone().unwrap_or_default();
        let model_ok = self.model_ok(env);
        let starting = !model_ok && !env.remote && matches!(env.status, Status::Loading);
        let mock = self.is_mock();
        let mode = self.mode();
        let acts = &mut self.acts;
        Self::centered(ui, 600.0, 0.16, |ui| {
            ui.add(Label::new(RichText::new(base_name(&dir)).font(theme::semibold(body + 8.0)).color(theme::STRONG)).selectable(false));
            ui.add(Label::new(RichText::new(tilde(&dir)).font(FontId::monospace(small)).color(theme::FAINT)).selectable(true));
            ui.add_space(4.0);
            if !model_ok {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, if starting { theme::WARN } else { theme::FAINT });
                    let t = if env.remote {
                        "The agent runs on the local model. Switch to it in the model menu to start a task."
                    } else if starting {
                        "The model is loading…"
                    } else {
                        "The model is stopped. The agent needs it running."
                    };
                    ui.add(Label::new(RichText::new(t).size(ui_sz).color(theme::MUTED)).wrap().selectable(false));
                });
                if !starting && !env.remote {
                    ui.add_space(4.0);
                    if theme::tinted_btn(ui, &format!("{}  Start model", icon::PLAY), theme::LILAC, ui_sz, vec2(146.0, 34.0), true).clicked() {
                        acts.push(Act::StartModel);
                    }
                }
            } else {
                let t = match mode {
                    _ if mock => "Demo engine: a scripted run that edits only its own demo project.",
                    ApprovalMode::Ask => "Describe a task. You'll see each step and approve every edit and command.",
                    ApprovalMode::Review => "Describe a task. Edits and commands run without asking; then you accept or reject each changed file.",
                    ApprovalMode::Turbo => "Describe a task. Nothing asks, except sudo, git push, and changes outside the project.",
                    ApprovalMode::Plan => "Describe a task. The agent looks around and asks what it needs to, then proposes a plan. Nothing changes until you approve it.",
                };
                ui.add(Label::new(RichText::new(t).size(ui_sz).color(theme::MUTED)).wrap().selectable(false));
            }
            ui.add_space(20.0);
            let starters = [
                (icon::SEARCH, "Explain this project", "How it's laid out and where the logic lives", "Explain how this project is organized and where the main logic lives."),
                (ic::BUG, "Fix failing tests", "Run the tests, find the cause, fix it", "Run the tests, find out why any fail, and fix them."),
                (icon::EDIT, "Make a change", "Add a feature or change behaviour", "Add "),
                (ic::PATCH, "Review my changes", "Look over uncommitted work for bugs", "Review the uncommitted changes in this repository for bugs and risky edits."),
            ];
            let gap = 10.0;
            let card_w = ((ui.available_width() - gap) / 2.0).floor();
            for row in starters.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (ic_, title, desc, prompt) in row {
                        let (rect, resp) = ui.allocate_exact_size(vec2(card_w, 66.0), Sense::click());
                        let hot = resp.hovered();
                        let fill = if hot { theme::SURFACE } else { theme::mix(theme::BG, theme::SURFACE, 0.55) };
                        let stroke = if hot { theme::mix(theme::BORDER_STRONG, theme::LILAC, 0.55) } else { theme::BORDER };
                        let p = ui.painter();
                        p.rect_filled(rect, CornerRadius::same(theme::R), fill);
                        p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, stroke), StrokeKind::Inside);
                        let tc = if hot { theme::STRONG } else { theme::TEXT };
                        let tg = theme::elided(ui, &format!("{ic_}  {title}"), theme::semibold(ui_sz), tc, rect.width() - 28.0);
                        let dg = theme::elided(ui, desc, FontId::proportional(small), theme::MUTED, rect.width() - 28.0);
                        ui.painter().galley(rect.min + vec2(14.0, 15.0), tg, tc);
                        ui.painter().galley(rect.min + vec2(14.0, 38.0), dg, theme::MUTED);
                        if resp.clicked() {
                            acts.push(Act::Prompt((*prompt).to_string()));
                        }
                    }
                });
                ui.add_space(2.0);
            }
            ui.add_space(16.0);
            Self::keys_hint(ui, small, mode);
        });
    }

    // ------------------------------------------------------------ conversation
    pub fn conversation(&mut self, ui: &mut Ui, env: &Env, md: &mut Md) {
        if let Some((reason, msg)) = self.st.down.clone() {
            self.down_state(ui, env, reason, &msg);
        } else if self.st.server.is_none() && (self.st.engine.is_some() || self.st.want_engine) {
            Self::centered(ui, 600.0, 0.3, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(theme::MUTED));
                    ui.label(RichText::new("Starting the coding agent…").size(env.sizes.1).color(theme::MUTED));
                });
            });
        } else if self.st.project.is_none() {
            self.no_project_state(ui, env);
        } else if self.st.items.is_empty() && !self.st.running {
            self.project_state(ui, env);
        } else {
            self.transcript(ui, env, md);
        }
        self.apply(env);
    }

    fn transcript(&mut self, ui: &mut Ui, env: &Env, md: &mut Md) {
        let sizes = env.sizes;
        let (body, ui_sz, small) = sizes;
        let jump = std::mem::take(&mut self.st.scroll_bottom);
        let scroll_item = self.st.scroll_to_item.take();
        let project = self.st.project.clone();
        let running = self.st.running;
        let mock_name = self.st.session.clone().unwrap_or_default();
        let any_live = self.st.items.iter().any(|it| match it {
            Item::Step(s) => matches!(s.state, StepState::Running | StepState::Waiting | StepState::Preparing),
            Item::Thinking { live, .. } => *live,
            _ => false,
        });
        let status = if running && !any_live {
            let secs = self.st.turn_t0.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            let what = match self.st.phase.as_str() {
                "connecting" | "sending request" | "waiting for response" => "Waiting for the model",
                "snapshot" => "Taking a snapshot for review",
                p if p.starts_with("retrying") => "Retrying the model",
                _ => "Working",
            };
            Some(format!("{what}… {secs}s"))
        } else if self.st.compacting {
            Some("Compacting the session…".to_string())
        } else {
            None
        };
        let card = PlanCard { build: self.build_mode(), snapshot: self.st.pending_build.as_ref().map(|b| b.call_id.clone()) };
        let items = &self.st.items;
        let acts = &mut self.acts;
        let thumbs = &mut self.thumbs;
        egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(true).id_salt(("code-transcript", mock_name)).show(ui, |ui| {
            let (w, pad) = column(ui);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(24.0);
            let mut prev_step = false;
            for (i, it) in items.iter().enumerate() {
                let is_step = matches!(it, Item::Step(_));
                // steps sit close together; everything else gets air
                ui.add_space(if i == 0 { 0.0 } else if is_step && prev_step { 2.0 } else { 14.0 });
                prev_step = is_step;
                if scroll_item == Some(i) {
                    ui.scroll_to_rect(egui::Rect::from_min_size(ui.cursor().min - vec2(0.0, 12.0), vec2(1.0, 1.0)), Some(Align::TOP));
                }
                ui.horizontal_top(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 8.0;
                        match it {
                            Item::User { text, pics, steer, queued } => user_bubble(ui, i, text, pics, *steer, *queued, w, sizes, thumbs, acts),
                            Item::Thinking { text, secs, live, t0, open } => thinking(ui, i, text, *secs, *live, *t0, *open, sizes, acts),
                            Item::Text { text, .. } => md.show(ui, text, theme::TEXT),
                            Item::Step(s) => match panel_kind(s) {
                                Some(kind) => panel_step(ui, i, s, kind, md, sizes, &card, acts),
                                None => step(ui, i, s, project.as_deref(), sizes, acts),
                            },
                            Item::Note { icon: g, text, tone: t } => {
                                let color = tone(*t);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    ui.add(Label::new(RichText::new(glyph(*g)).size(small + 1.0).color(color)).selectable(false));
                                    ui.add(Label::new(RichText::new(text).size(small).color(color)).wrap().selectable(true));
                                });
                            }
                            // (this app has one model for the agent)
                            Item::Model { .. } => {}
                            Item::End { secs, ok, steps } => {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (ic_, col, word) = if *ok { (ic::OK, theme::FAINT, "Done") } else { (icon::STOP, theme::FAINT, "Stopped") };
                                    ui.add(Label::new(RichText::new(ic_).size(small).color(col)).selectable(false));
                                    let s = format!("{word} in {} · {steps} step{}", secs_label(*secs), if *steps == 1 { "" } else { "s" });
                                    ui.add(Label::new(RichText::new(s).size(small).color(theme::FAINT)).selectable(false));
                                });
                            }
                        }
                    });
                });
            }
            if let Some(st) = &status {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(egui::Spinner::new().size(13.0).color(theme::MUTED));
                    ui.label(RichText::new(st).size(body - 1.5).color(theme::MUTED));
                });
            }
            ui.add_space(24.0);
            if jump {
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
        });
        let _ = ui_sz;
    }

    // ------------------------------------------------------------ composer
    pub fn composer(&mut self, ui: &mut Ui, env: &Env) {
        let (body, _, small) = env.sizes;
        let (w, pad) = column(ui);
        let can = self.can_send(env);
        let running = self.st.running;
        let ready = self.st.project.is_some() && self.st.server.is_some();
        let mode = self.mode();
        let question = self.open_question().map(|(_, k)| k);
        let has_options = self.open_question().is_some_and(|(i, _)| matches!(&self.st.items[i], Item::Step(s) if s.ask.as_ref().is_some_and(|a| !a.options.is_empty())));
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(w);
                if !self.st.review.rows.is_empty() && !running {
                    self.review_panel(ui, env);
                    ui.add_space(8.0);
                }
                if self.st.mcp_ask.is_some() && !running {
                    self.mcp_card(ui, env);
                    ui.add_space(8.0);
                }
                let id = composer_id();
                let has_focus = ui.ctx().memory(|m| m.has_focus(id));
                Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(
                        if has_focus { 1.5 } else { 1.0 },
                        if has_focus { theme::mix(theme::BORDER_FOCUS, theme::accent(), 0.55) } else { theme::BORDER_STRONG },
                    ))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin { left: 16, right: 12, top: 14, bottom: 10 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 8.0;
                        let on_way = self.st.pics_on_way;
                        if !self.st.pics.is_empty() || on_way > 0 {
                            let (pics, thumbs, acts) = (&self.st.pics, &mut self.thumbs, &mut self.acts);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                for (j, p) in pics.iter().enumerate() {
                                    pic_chip(ui, j, p, thumbs, acts);
                                }
                                if on_way > 0 {
                                    pic_chip_coming(ui);
                                }
                            });
                            // (an answer is text)
                            if question.is_some() && !pics.is_empty() {
                                let what = if pics.len() == 1 { "This picture goes" } else { "These pictures go" };
                                ui.add(Label::new(RichText::new(format!("{what} with your next message, not with the answer.")).size(small).color(theme::FAINT)).selectable(false));
                            }
                        }
                        let n_pics = self.st.pics.len();
                        let hint = if self.st.down.is_some() {
                            if matches!(self.st.down, Some((DownReason::NotInstalled, _))) { "Install the coding agent to give it tasks" } else { "The coding agent isn't available" }
                        } else if !ready {
                            if self.st.project.is_none() { "Open a project folder to start" } else { "Waiting for the coding agent…" }
                        } else if !self.model_ok(env) && env.remote {
                            "The agent needs the local model"
                        } else if !self.model_ok(env) {
                            "Start the model to give the agent a task"
                        } else if question == Some(QuestionKind::Ask) && has_options {
                            "Type your own answer, or pick one above"
                        } else if question == Some(QuestionKind::Ask) {
                            "Type your answer"
                        } else if question == Some(QuestionKind::Plan) {
                            "Say what to change in the plan, or build it as it is"
                        } else if running {
                            "Steer the agent: it reads this at its next step"
                        } else if self.st.mcp_ask.is_some() {
                            "Answer about this project's MCP servers first"
                        } else if n_pics == 1 {
                            "Say what to do with the picture, or send it as it is"
                        } else if n_pics > 1 {
                            "Say what to do with the pictures, or send them as they are"
                        } else {
                            "Describe a task for the agent"
                        };
                        egui::ScrollArea::vertical().max_height(200.0).id_salt("code-composer-scroll").show(ui, |ui| {
                            let te = egui::TextEdit::multiline(&mut self.st.input)
                                .id(id)
                                .frame(Frame::new())
                                .margin(Margin::symmetric(2, 2))
                                .hint_text(RichText::new(hint).color(theme::FAINT))
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .font(FontId::proportional(body))
                                .return_key(Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)));
                            let r = ui.add_enabled(ready, te);
                            if self.st.blur_input {
                                r.surrender_focus();
                                self.st.blur_input = false;
                            } else if self.st.focus_input && ready {
                                if !self.terminal_has_focus() {
                                    r.request_focus();
                                }
                                self.st.focus_input = false;
                            }
                            if r.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift) {
                                if self.st.input.ends_with('\n') {
                                    self.st.input.pop();
                                }
                                self.acts.push(Act::Send);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.add_space(-4.0);
                            let clip = ui.add_enabled_ui(ready, |ui| theme::icon_btn(ui, icon::CLIP, 32.0)).inner;
                            if clip.on_hover_text("Attach pictures (or paste or drop them)").clicked() {
                                self.acts.push(Act::Attach);
                            }
                            let tip = "Thinking effort: higher is slower, but more reliable on harder tasks.\n\
                                       Changing it during a session makes the next reply slower, because the model rereads the session.";
                            let about = "How long the agent thinks before it acts.";
                            if let Some(e) = effort_ui::pill(ui, "code", self.st.think, effort_ui::Look::Chip, (env.sizes.1, small), tip, about) {
                                self.acts.push(Act::Think(e));
                            }
                            if ready {
                                self.mode_chip(ui, mode, env);
                            }
                            ui.add_space(4.0);
                            let note = match question {
                                Some(QuestionKind::Ask) => format!("{}  Enter answers · Esc stops", ic::QUESTION),
                                Some(QuestionKind::Plan) => format!("{}  Enter sends it back · Esc stops", ic::PLAN),
                                None if running => format!("{}  Enter steers · Esc stops", ic::STEER),
                                None => "Enter to send · Shift+Enter for a new line".to_string(),
                            };
                            ui.add(Label::new(RichText::new(note).size(small).color(theme::FAINT)).selectable(false));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // (pictures can't answer a question: they wait for the next message)
                                let has_text = !self.st.input.trim().is_empty() || (n_pics > 0 && question.is_none());
                                if running {
                                    if send_btn(ui, true, true).on_hover_text("Stop (Esc)").clicked() {
                                        self.acts.push(Act::Stop);
                                    }
                                    let what = match question {
                                        Some(QuestionKind::Ask) => "Answer (Enter)",
                                        Some(QuestionKind::Plan) => "Keep planning, with these changes (Enter)",
                                        None => "Steer (Enter)",
                                    };
                                    if has_text && send_btn(ui, false, can).on_hover_text(what).clicked() {
                                        self.acts.push(Act::Send);
                                    }
                                } else if send_btn(ui, false, can && has_text).on_hover_text("Send (Enter)").clicked() {
                                    self.acts.push(Act::Send);
                                }
                            });
                        });
                    });
            });
        });
        self.apply(env);
    }
}

/// The Code screen's composer (the app asks whether it has the keyboard, for pastes).
pub fn composer_id() -> Id {
    Id::unique("code-composer")
}

impl CodeScreen {
    /// The approval mode chip of the composer, and its menu.
    fn mode_chip(&mut self, ui: &mut Ui, mode: ApprovalMode, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        let (name, line) = mode_text(mode);
        let (glyph, tint) = mode_look(mode);
        let label = format!("{glyph}  {name}");
        let g = ui.painter().layout_no_wrap(label.clone(), FontId::proportional(small), theme::TEXT);
        let caret = ui.painter().layout_no_wrap(icon::DOWN.to_string(), FontId::proportional(small - 3.0), theme::FAINT);
        let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + caret.size().x + 24.0, 24.0), Sense::click());
        let hot = resp.hovered();
        let (fill, stroke, fg) = match tint {
            Some(t) => (theme::mix(theme::SURFACE, t, if hot { 0.30 } else { 0.20 }), theme::mix(theme::BORDER_STRONG, t, 0.6), theme::mix(theme::STRONG, t, 0.35)),
            None => (if hot { theme::mix(theme::SURFACE, theme::BORDER_STRONG, 0.4) } else { theme::SURFACE }, theme::BORDER_STRONG, if hot { theme::TEXT } else { theme::FAINT }),
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(12), fill);
        p.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0, stroke), StrokeKind::Inside);
        let y = rect.center().y;
        p.text(egui::pos2(rect.left() + 9.0, y), Align2::LEFT_CENTER, label, FontId::proportional(small), fg);
        p.text(egui::pos2(rect.right() - 9.0, y + 1.0), Align2::RIGHT_CENTER, icon::DOWN, FontId::proportional(small - 3.0), if tint.is_some() { fg } else { theme::FAINT });
        let resp = resp.on_hover_text(format!("{name} mode: {line}\nShift+Tab turns Plan mode on and off."));
        let mut pop = egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        if std::mem::take(&mut self.st.show_mode_menu) {
            pop = pop.open_memory(egui::SetOpenCommand::Bool(true));
        }
        pop.show(|ui| {
            ui.set_width(360.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(Label::new(RichText::new("Approval mode").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                    ui.add(Label::new(RichText::new("For this project, from the agent's next step.").size(small).color(theme::FAINT)).selectable(false));
                });
            });
            ui.add_space(6.0);
            for m in ApprovalMode::ALL {
                if m == ApprovalMode::Plan {
                    ui.add_space(3.0);
                    ui.separator();
                    ui.add_space(3.0);
                }
                let (name, line) = mode_text(m);
                let (glyph, tint) = mode_look(m);
                let on = m == mode;
                let text_w = ui.available_width() - 64.0;
                let lg = ui.painter().layout(line.to_string(), FontId::proportional(small), theme::MUTED, text_w);
                let h = 30.0 + lg.size().y;
                let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
                let col = tint.unwrap_or(theme::MUTED);
                if r.hovered() || on {
                    let f = if on { theme::mix(theme::SURFACE, tint.unwrap_or(theme::BORDER_STRONG), if r.hovered() { 0.22 } else { 0.14 }) } else { theme::HOVER };
                    ui.painter().rect_filled(row, CornerRadius::same(theme::R), f);
                }
                let p = ui.painter();
                p.text(egui::pos2(row.left() + 18.0, row.top() + 17.0), Align2::CENTER_CENTER, glyph, FontId::proportional(16.0), col);
                p.text(egui::pos2(row.left() + 38.0, row.top() + 17.0), Align2::LEFT_CENTER, name, theme::semibold(ui_sz), theme::STRONG);
                p.galley(egui::pos2(row.left() + 38.0, row.top() + 27.0), lg, theme::MUTED);
                if on {
                    p.text(egui::pos2(row.right() - 16.0, row.top() + 17.0), Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(14.0), theme::mix(theme::STRONG, col, 0.4));
                }
                if m == ApprovalMode::Plan {
                    // its key, as a keycap
                    let kg = p.layout_no_wrap("Shift+Tab".into(), FontId::proportional(small - 1.5), theme::FAINT);
                    let right = row.right() - if on { 34.0 } else { 12.0 };
                    let cap = egui::Rect::from_min_size(egui::pos2(right - kg.size().x - 12.0, row.top() + 8.0), vec2(kg.size().x + 12.0, 18.0));
                    p.rect_stroke(cap, CornerRadius::same(5), Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
                    p.galley(cap.center() - kg.size() / 2.0, kg, theme::FAINT);
                }
                if r.clicked() {
                    self.acts.push(Act::Mode(m));
                    ui.close();
                }
            }
            ui.add_space(4.0);
        });
    }

    /// Review mode's list of changed files, above the composer: each with its diff, Accept and
    /// Reject.
    /// The card that asks about the open project's own MCP servers, above the composer. Nothing is
    /// sent until it is answered.
    fn mcp_card(&mut self, ui: &mut Ui, env: &Env) {
        let (body, ui_sz, small) = env.sizes;
        let Some(ask) = &self.st.mcp_ask else { return };
        let n = ask.servers.len();
        let (it, they) = if n == 1 { ("it", "it") } else { ("them", "they") };
        let title = if ask.changed {
            "This project's MCP servers changed".to_string()
        } else if n == 1 {
            "This project has its own MCP server".to_string()
        } else {
            format!("This project has {n} MCP servers of its own")
        };
        let mut files: Vec<&str> = ask.servers.iter().map(|p| p.file.as_str()).collect();
        files.dedup();
        let text = format!(
            "{} {} {}. A server runs on this computer with your permissions each time a session starts, so allow {it} only if you trust this project. Your answer is remembered, and LLM Panel asks again if {they} change.",
            files.join(" and "),
            if files.len() == 1 { "names" } else { "name" },
            if n == 1 { "one" } else { "them" },
        );
        let acts = &mut self.acts;
        Frame::new()
            .fill(theme::SURFACE)
            .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::WARN, 0.45)))
            .corner_radius(CornerRadius::same(theme::R_BOX))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(Label::new(RichText::new(ic::PLUG).size(body + 2.0).color(theme::WARN)).selectable(false));
                    ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz + 1.0)).color(theme::STRONG)).selectable(false));
                });
                ui.add(Label::new(RichText::new(text).size(small + 0.5).color(theme::MUTED)).wrap().selectable(false));
                ui.add_space(2.0);
                for ps in &ask.servers {
                    Frame::new().fill(theme::CODE).corner_radius(CornerRadius::same(theme::R)).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add(Label::new(RichText::new(&ps.server.name).font(theme::semibold(ui_sz)).color(theme::TEXT)).selectable(false));
                            let remote = ps.server.kind().remote();
                            theme::pill(ui, if remote { "Remote" } else { "Local" }, if remote { theme::LILAC } else { theme::MUTED }, small - 1.0);
                            let target = ps.server.target();
                            let g = theme::elided(ui, &target, FontId::monospace(small - 0.5), theme::MUTED, ui.available_width());
                            let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                            ui.painter().galley(r.min, g, theme::MUTED);
                            resp.on_hover_text(RichText::new(target).font(FontId::monospace(small - 0.5)));
                        });
                    });
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if theme::tinted_btn(ui, &format!("Allow {it}"), theme::accent(), ui_sz, vec2(96.0, 30.0), true).clicked() {
                        acts.push(Act::McpAnswer(true));
                    }
                    if theme::flat_btn(ui, "Don't allow", ui_sz, 30.0, true, false).on_hover_text(format!("{} won't start; you can allow {it} later on the MCP page", if n == 1 { "It" } else { "They" })).clicked() {
                        acts.push(Act::McpAnswer(false));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::flat_btn(ui, &format!("{}  MCP page", ic::PLUG), small + 0.5, 28.0, true, false).on_hover_text("See them with your other servers").clicked() {
                            acts.push(Act::OpenMcp);
                        }
                    });
                });
            });
    }

    fn review_panel(&mut self, ui: &mut Ui, env: &Env) {
        let (_, ui_sz, small) = env.sizes;
        let busy = !self.review_idle();
        let n = self.st.review.rows.len();
        let tint = theme::LILAC;
        let collapsed = self.st.review.collapsed;
        let max_h = (ui.ctx().content_rect().height() * 0.4).max(160.0);
        let project = self.st.project.clone().unwrap_or_default();
        let rows = &self.st.review.rows;
        let confirm = self.st.review.confirm_reject.clone();
        let yours = rows.iter().filter(|r| r.yours).count();
        let acts = &mut self.acts;
        Frame::new()
            .fill(theme::SURFACE)
            .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, tint, 0.5)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin { left: 14, right: 10, top: 8, bottom: if collapsed { 8 } else { 6 } })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.set_height(32.0);
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(Label::new(RichText::new(ic::REVIEW).size(ui_sz + 2.0).color(tint)).selectable(false));
                    ui.add(Label::new(RichText::new("Review changes").font(theme::semibold(ui_sz)).color(theme::STRONG)).selectable(false));
                    ui.add(Label::new(RichText::new(format!("{n} file{} changed", if n == 1 { "" } else { "s" })).size(small).color(theme::MUTED)).selectable(false))
                        .on_hover_text(format!("Since the agent's task began, in {}", tilde(&project)));
                    if busy {
                        ui.add(egui::Spinner::new().size(12.0).color(theme::MUTED));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let caret = if collapsed { icon::UP } else { icon::DOWN };
                        if theme::icon_btn(ui, caret, 28.0).on_hover_text(if collapsed { "Show the files" } else { "Hide the files" }).clicked() {
                            acts.push(Act::ReviewCollapse);
                        }
                        let all: Vec<String> = rows.iter().map(|r| r.change.path.clone()).collect();
                        if review_btn(ui, icon::CHECK, "Accept all", Some(tint), !busy, small).on_hover_text("Keep every change as it is").clicked() {
                            acts.push(Act::Accept(all.clone()));
                        }
                        // (files that may hold the user's own changes from the terminal are rejected one by one)
                        let rejectable: Vec<String> = rows.iter().filter(|r| r.change.can_reject && !r.yours).map(|r| r.change.path.clone()).collect();
                        let tip = match yours {
                            0 => "Put every file back as it was before the agent changed it".to_string(),
                            n => format!("Put back the files the agent changed. The {n} changed while you used the terminal stay: reject {} one by one.", if n == 1 { "it" } else { "them" }),
                        };
                        let rj = review_btn(ui, ic::UNDO, "Reject all", None, !busy && !rejectable.is_empty(), small);
                        let rj = if rejectable.is_empty() { rj.on_disabled_hover_text(tip) } else { rj.on_hover_text(tip) };
                        if rj.clicked() {
                            acts.push(Act::Reject(rejectable));
                        }
                    });
                });
                if collapsed {
                    return;
                }
                if yours > 0 {
                    let text = format!(
                        "{}  {} changed while you used the terminal, so {} may hold your own changes. Reject all leaves {}, and rejecting one asks first.",
                        icon::TERMINAL,
                        if yours == 1 { "1 file".to_string() } else { format!("{yours} files") },
                        if yours == 1 { "it" } else { "they" },
                        if yours == 1 { "it" } else { "them" }
                    );
                    ui.add_space(2.0);
                    ui.add(Label::new(RichText::new(text).size(small).color(theme::WARN)).wrap().selectable(false));
                    ui.add_space(4.0);
                }
                ui.add_space(4.0);
                // (the panel grows only as far as asked: say how tall the list wants to be)
                let line_h = (small * 1.5).round();
                let asking = |r: &Row| confirm.as_deref() == Some(r.change.path.as_str());
                let want: f32 = rows
                    .iter()
                    .map(|r| 34.0 + if asking(r) { 6.0 * small + 30.0 } else { 0.0 } + if r.open { r.diff.as_ref().map_or(24.0, |d| d.lines.len().min(if r.all { usize::MAX } else { 20 }) as f32 * line_h + 44.0) } else { 0.0 })
                    .sum();
                egui::ScrollArea::vertical().max_height(max_h).min_scrolled_height(want.min(max_h)).id_salt("code-review-rows").auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, row) in rows.iter().enumerate() {
                        review_row(ui, i, row, busy, confirm.as_deref() == Some(row.change.path.as_str()), (ui_sz, small), acts);
                    }
                });
            });
    }
}

/// A small button of the review list: an icon and a word, tinted when `tint` is set.
fn review_btn(ui: &mut Ui, glyph: &str, label: &str, tint: Option<Color32>, enabled: bool, size: f32) -> egui::Response {
    let text = format!("{glyph}  {label}");
    let font = if tint.is_some() { theme::semibold(size) } else { FontId::proportional(size) };
    let g = ui.painter().layout_no_wrap(text.clone(), font.clone(), theme::TEXT);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 26.0), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let (fill, line, fg) = match (enabled, tint) {
        (false, _) => (theme::RAISED, theme::BORDER_STRONG, theme::FAINT),
        (true, Some(t)) => (theme::mix(theme::SURFACE, t, if down { 0.14 } else if hot { 0.30 } else { 0.20 }), theme::mix(theme::BORDER_STRONG, t, if hot { 0.8 } else { 0.6 }), theme::STRONG),
        (true, None) => (if hot { theme::HOVER } else { theme::RAISED }, theme::BORDER_STRONG, if hot { theme::STRONG } else { theme::TEXT }),
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(theme::R), fill);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, text, font, fg);
    resp
}

/// One changed file: what happened to it, its size of change, Accept and Reject, and its diff
/// when opened.
fn review_row(ui: &mut Ui, i: usize, row: &Row, busy: bool, confirm: bool, sizes: (f32, f32), acts: &mut Vec<Act>) {
    let (ui_sz, small) = sizes;
    let c = &row.change;
    let (glyph, col, tag) = match c.kind {
        review::ChangeKind::Added => (ic::WRITE, theme::OK, "new"),
        review::ChangeKind::Modified => (icon::EDIT, theme::MUTED, ""),
        review::ChangeKind::Deleted => (ic::DELETED, theme::ERR, "deleted"),
    };
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 32.0), Sense::hover());
    // the buttons, from the right
    let mut x = rect.right();
    let mut btn = |ui: &mut Ui, glyph: &str, label: &str, tint: Option<Color32>, enabled: bool| -> egui::Response {
        let probe = ui.painter().layout_no_wrap(format!("{glyph}  {label}"), FontId::proportional(small), theme::TEXT);
        let bw = probe.size().x + 20.0;
        x -= bw;
        let r = egui::Rect::from_min_size(egui::pos2(x, rect.center().y - 13.0), vec2(bw, 26.0));
        x -= 6.0;
        ui.put(r, |ui: &mut Ui| review_btn(ui, glyph, label, tint, enabled, small))
    };
    if btn(ui, icon::CHECK, "Accept", Some(theme::LILAC), !busy).on_hover_text("Keep this change").clicked() {
        acts.push(Act::Accept(vec![c.path.clone()]));
    }
    let reject_tip = match c.kind {
        _ if !c.can_reject => "This file was too big to keep a copy of, so it can't be put back",
        _ if row.yours => "Put this file back as it was before the task. It changed while you used the terminal: you'll be asked first.",
        review::ChangeKind::Added => "Remove this file the agent made",
        _ => "Put this file back as it was before the agent changed it",
    };
    let rj = btn(ui, ic::UNDO, "Reject", None, !busy && c.can_reject && !confirm);
    let rj = if c.can_reject { rj.on_hover_text(reject_tip) } else { rj.on_disabled_hover_text(reject_tip) };
    if rj.clicked() {
        acts.push(if row.yours { Act::RejectAsk(c.path.clone()) } else { Act::Reject(vec![c.path.clone()]) });
    }
    // the rest of the row opens the diff
    let left = egui::Rect::from_min_max(rect.min, egui::pos2(x - 4.0, rect.max.y));
    let resp = ui.interact(left, Id::unique(("code-review-row", &c.path)), Sense::click());
    let hot = resp.hovered();
    if hot {
        ui.painter().rect_filled(left.expand2(vec2(4.0, 0.0)), CornerRadius::same(theme::R), theme::mix(theme::SURFACE, theme::HOVER, 0.7));
    }
    let p = ui.painter().with_clip_rect(left.intersect(ui.clip_rect()));
    let y = rect.center().y;
    p.text(egui::pos2(rect.left() + 9.0, y), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), col);
    // counts and the caret, from the right of the clickable part
    let mut xr = left.right() - 8.0;
    let mut put = |text: String, font: FontId, color: Color32, gap: f32| {
        let g = p.layout_no_wrap(text, font, color);
        xr -= g.size().x;
        p.galley(egui::pos2(xr, y - g.size().y / 2.0), g, color);
        xr -= gap;
    };
    put((if row.open { icon::DOWN } else { icon::RIGHT }).to_string(), FontId::proportional(11.0), if hot { theme::TEXT } else { theme::FAINT }, 12.0);
    match &row.diff {
        Some(d) => {
            if d.added > 0 {
                put(format!("+{}", d.added), FontId::monospace(small), theme::OK, if d.removed > 0 { 6.0 } else { 12.0 });
            }
            if d.removed > 0 {
                put(format!("−{}", d.removed), FontId::monospace(small), theme::ERR, 12.0);
            }
        }
        None => put(if c.after == review::Content::Binary || c.before == review::Content::Binary { "binary".into() } else { "large".into() }, FontId::proportional(small), theme::FAINT, 12.0),
    }
    if !tag.is_empty() {
        put(tag.into(), FontId::proportional(small), theme::mix(theme::FAINT, col, 0.45), 10.0);
    }
    if row.yours {
        put(format!("{}  terminal", icon::TERMINAL), FontId::proportional(small), theme::mix(theme::FAINT, theme::WARN, 0.7), 10.0);
    }
    // the path: its folder quiet, its name bright
    let x0 = rect.left() + 26.0;
    let room = (xr - x0).max(20.0);
    let (dir, name) = match c.path.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n.to_string()),
        None => (String::new(), c.path.clone()),
    };
    let font = FontId::monospace(small + 0.5);
    let ng = p.layout_no_wrap(name, font.clone(), theme::TEXT);
    let dg = theme::elided(ui, &dir, font, theme::FAINT, (room - ng.size().x).max(0.0));
    let dw = if dir.is_empty() { 0.0 } else { dg.size().x };
    p.galley(egui::pos2(x0, y - dg.size().y / 2.0), dg, theme::FAINT);
    p.galley(egui::pos2(x0 + dw, y - ng.size().y / 2.0), ng, theme::TEXT);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        acts.push(Act::ReviewToggle(i));
    }
    if confirm {
        let what = match c.kind {
            review::ChangeKind::Added => "removes it",
            _ => "puts back the version from before the task",
        };
        Frame::new()
            .fill(theme::mix(theme::SURFACE, theme::WARN, 0.07))
            .stroke(Stroke::new(1.0, theme::mix(theme::BORDER, theme::WARN, 0.45)))
            .corner_radius(CornerRadius::same(theme::R))
            .inner_margin(Margin { left: 12, right: 8, top: 8, bottom: 8 })
            .outer_margin(Margin { left: 26, right: 4, top: 0, bottom: 6 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add(
                    Label::new(RichText::new(format!("{}  This file changed while you used the terminal, so it may hold your own changes. Rejecting it {what}, which undoes those too.", icon::WARNING)).size(small).color(theme::WARN))
                        .wrap()
                        .selectable(false),
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if review_btn(ui, ic::UNDO, "Reject anyway", None, !busy, small).clicked() {
                        acts.push(Act::Reject(vec![c.path.clone()]));
                    }
                    if review_btn(ui, icon::CLOSE, "Cancel", None, true, small).clicked() {
                        acts.push(Act::RejectCancel);
                    }
                });
            });
    }
    if !row.open {
        return;
    }
    Frame::new().inner_margin(Margin { left: 26, right: 4, top: 2, bottom: 8 }).show(ui, |ui| {
        match &row.diff {
            Some(d) if !d.lines.is_empty() => {
                if diff_block(ui, d, 20, row.all, small) {
                    acts.push(Act::ReviewShowAll(i));
                }
            }
            Some(_) => {
                ui.add(Label::new(RichText::new("An empty file.").size(small).color(theme::FAINT)).selectable(false));
            }
            None => {
                let why = if c.before == review::Content::TooBig || c.after == review::Content::TooBig { "Too big to show a diff." } else { "A binary file: no diff to show." };
                ui.add(Label::new(RichText::new(why).size(small).color(theme::FAINT)).selectable(false));
            }
        }
    });
    let _ = ui_sz;
}

/// The square send / stop button of the composer (same as the chat's).
fn send_btn(ui: &mut Ui, stop: bool, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    let hot = enabled && resp.hovered();
    let (fill, line, fg) = if !enabled {
        (theme::RAISED, theme::BORDER_STRONG, theme::FAINT)
    } else if stop {
        (theme::mix(theme::SURFACE, theme::ERR, if hot { 0.30 } else { 0.18 }), theme::mix(theme::BORDER_STRONG, theme::ERR, 0.70), theme::ERR)
    } else {
        (
            theme::mix(theme::SURFACE, theme::LILAC, if hot { 0.34 } else { 0.22 }),
            theme::mix(theme::BORDER_STRONG, theme::LILAC, if hot { 0.85 } else { 0.62 }),
            theme::STRONG,
        )
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(theme::R), fill);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, if stop { icon::STOP } else { icon::UP }, FontId::proportional(15.0), fg);
    resp
}

/// Small copies of pictures: at most this many pixels a side.
const THUMB_SIDE: u32 = 640;
/// How high the transcript shows the pictures a message carried (as Chat's).
const PIC_H: f32 = 160.0;
/// How high the composer shows its pictures (as Chat's).
const CHIP_H: f32 = 48.0;

/// A picture's small copy on screen, made the first time it's shown.
fn thumb(thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>, ctx: &egui::Context, p: &Pic) -> Option<egui::TextureHandle> {
    thumbs
        .entry(p.key)
        .or_insert_with(|| {
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD.decode(p.data.as_bytes()).ok()?;
            let img = image::load_from_memory(&bytes).ok()?.thumbnail(THUMB_SIDE, THUMB_SIDE).to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            Some(ctx.load_texture(format!("code-pic-{}", p.key), ci, egui::TextureOptions::LINEAR))
        })
        .clone()
}

/// A picture's size on screen: `h` high, unless that's wider than `max_w`.
fn pic_size(p: &Pic, h: f32, max_w: f32) -> egui::Vec2 {
    let [w0, h0] = p.size.map(|v| v as f32);
    if w0 < 1.0 || h0 < 1.0 {
        return vec2(h, h);
    }
    if w0 * h / h0 > max_w { vec2(max_w, (max_w * h0 / w0).max(8.0)) } else { vec2(w0 * h / h0, h) }
}

/// Draws a picture in `rect` (its small copy is made only once it's on screen), or a camera when it
/// can't be read.
fn paint_pic(ui: &mut Ui, rect: egui::Rect, p: &Pic, thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let r = CornerRadius::same(theme::R);
    match thumb(thumbs, ui.ctx(), p) {
        Some(t) => egui::Image::new(&t).uv(cover_uv(p, rect.size())).corner_radius(r).paint_at(ui, rect),
        None => {
            ui.painter().rect_filled(rect, r, theme::RAISED);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, ic::CAMERA, FontId::proportional(18.0), theme::FAINT);
        }
    }
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
}

/// The part of a picture that fills a box of `size` without squashing it: its middle.
fn cover_uv(p: &Pic, size: egui::Vec2) -> egui::Rect {
    let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let [w0, h0] = p.size.map(|v| v as f32);
    if w0 < 1.0 || h0 < 1.0 || size.x < 1.0 || size.y < 1.0 {
        return full;
    }
    let (pic, rect) = (w0 / h0, size.x / size.y);
    if pic > rect {
        let f = rect / pic;
        egui::Rect::from_min_max(egui::pos2((1.0 - f) / 2.0, 0.0), egui::pos2((1.0 + f) / 2.0, 1.0))
    } else {
        let f = pic / rect;
        egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - f) / 2.0), egui::pos2(1.0, (1.0 + f) / 2.0))
    }
}

/// A chip's size: always as high as Chat's, as wide as the picture within limits (a very wide or
/// tall picture shows its middle).
fn chip_size(p: &Pic) -> egui::Vec2 {
    let [w0, h0] = p.size.map(|v| v as f32);
    let w = if w0 < 1.0 || h0 < 1.0 { CHIP_H } else { (w0 * CHIP_H / h0).clamp(CHIP_H * 0.75, CHIP_H * 2.2) };
    vec2(w, CHIP_H)
}

/// A picture waiting in the composer, with a cross that takes it out (Chat's look).
fn pic_chip(ui: &mut Ui, j: usize, p: &Pic, thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>, acts: &mut Vec<Act>) {
    let (rect, _) = ui.allocate_exact_size(chip_size(p), Sense::hover());
    paint_pic(ui, rect, p, thumbs);
    let x = egui::Rect::from_center_size(rect.right_top() + vec2(-10.0, 10.0), vec2(16.0, 16.0));
    let b = ui.interact(x, Id::unique(("code-unpic", j)), Sense::click()).on_hover_text("Remove");
    ui.painter().rect_filled(x, CornerRadius::same(4), Color32::from_black_alpha(if b.hovered() { 235 } else { 190 }));
    ui.painter().text(x.center(), Align2::CENTER_CENTER, icon::CLOSE, FontId::proportional(10.0), Color32::WHITE);
    if b.clicked() {
        acts.push(Act::Unpic(j));
    }
}

/// A picture still being made (a big screenshot takes a moment), where its chip will be.
fn pic_chip_coming(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(CHIP_H, CHIP_H), Sense::hover());
    let r = CornerRadius::same(theme::R);
    ui.painter().rect_filled(rect, r, theme::RAISED);
    ui.painter().rect_stroke(rect, r, Stroke::new(1.0, theme::BORDER_STRONG), StrokeKind::Inside);
    ui.put(egui::Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), egui::Spinner::new().size(16.0).color(theme::MUTED));
}

/// The pictures a message carried, right-aligned above its text, in rows as wide as a bubble. A
/// click shows one big.
fn bubble_pics(ui: &mut Ui, i: usize, pics: &[Pic], max_w: f32, thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>, acts: &mut Vec<Act>) {
    const GAP: f32 = 6.0;
    let sizes: Vec<egui::Vec2> = pics.iter().map(|p| pic_size(p, PIC_H, max_w)).collect();
    let mut rows: Vec<Vec<usize>> = vec![];
    let mut width = 0.0;
    for (j, sz) in sizes.iter().enumerate() {
        match rows.last_mut() {
            Some(row) if width + GAP + sz.x <= max_w => {
                row.push(j);
                width += GAP + sz.x;
            }
            _ => {
                rows.push(vec![j]);
                width = sz.x;
            }
        }
    }
    for row in rows {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for &j in row.iter().rev() {
                let (rect, resp) = ui.allocate_exact_size(sizes[j], Sense::click());
                paint_pic(ui, rect, &pics[j], thumbs);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    acts.push(Act::OpenPic(i, j));
                }
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn user_bubble(ui: &mut Ui, i: usize, text: &str, pics: &[Pic], steer: bool, queued: bool, w: f32, sizes: (f32, f32, f32), thumbs: &mut HashMap<u64, Option<egui::TextureHandle>>, acts: &mut Vec<Act>) {
    let (body, _, small) = sizes;
    if steer {
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let (t, c) = if queued { ("Queued: the agent reads this at its next step", theme::WARN) } else { ("Sent while the agent was working", theme::FAINT) };
            ui.add(Label::new(RichText::new(format!("{}  {t}", ic::STEER)).size(small).color(c)).selectable(false));
        });
    }
    if !pics.is_empty() {
        bubble_pics(ui, i, pics, w * 0.8, thumbs, acts);
    }
    if text.is_empty() {
        return;
    }
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        let max = w * 0.8 - 28.0;
        let g = ui.painter().layout(text.to_string(), FontId::proportional(body), theme::TEXT, max);
        let tw = (g.size().x + 1.0).ceil().min(max);
        Frame::new()
            .fill(theme::mix(theme::SURFACE, theme::LILAC, 0.14))
            .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::LILAC, 0.32)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(tw);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add(Label::new(RichText::new(text).size(body).color(theme::STRONG)).wrap().selectable(true));
                });
            });
    });
}

#[allow(clippy::too_many_arguments)]
fn thinking(ui: &mut Ui, i: usize, text: &str, secs: Option<f64>, live: bool, t0: Instant, open: bool, sizes: (f32, f32, f32), acts: &mut Vec<Act>) {
    let (body, _, small) = sizes;
    let head = if live {
        format!("Thinking… {}s", t0.elapsed().as_secs())
    } else {
        let s = secs.unwrap_or(0.0).max(1.0);
        format!("Thought for {s:.0} second{}", if s < 1.5 { "" } else { "s" })
    };
    let font = FontId::proportional(body - 1.5);
    let g = ui.painter().layout_no_wrap(head, font.clone(), theme::MUTED);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 22.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let col = if resp.hovered() { theme::TEXT } else { theme::MUTED };
    ui.painter().text(r.left_center() + vec2(5.0, 0.0), Align2::CENTER_CENTER, if open { icon::DOWN } else { icon::RIGHT }, FontId::proportional(small), theme::FAINT);
    ui.painter().galley(egui::pos2(r.left() + 18.0, r.center().y - g.size().y / 2.0), g, col);
    if resp.clicked() {
        acts.push(Act::ToggleThought(i));
    }
    if open && !text.trim().is_empty() {
        let resp = Frame::new().inner_margin(Margin { left: 18, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
            let mut job = egui::text::LayoutJob::single_section(
                text.trim().to_string(),
                egui::text::TextFormat { font_id: font, color: theme::MUTED, line_height: Some((body - 1.5) * 1.5), ..Default::default() },
            );
            job.wrap.max_width = ui.available_width();
            ui.add(Label::new(job).selectable(true));
        });
        let r = resp.response.rect;
        ui.painter().rect_filled(egui::Rect::from_min_size(r.min + vec2(4.0, 0.0), vec2(2.0, r.height())), 1.0, theme::BORDER_STRONG);
    }
}


/// One tool call: a one-line row, and below it the details when open (always for an approval).
fn step(ui: &mut Ui, i: usize, s: &Step, project: Option<&str>, sizes: (f32, f32, f32), acts: &mut Vec<Act>) {
    let (body, ui_sz, small) = sizes;
    let mono = small;
    let (ic_, verb, target) = step_row(s, project);
    let waiting = s.state == StepState::Waiting;
    let expandable = !waiting && has_details(s);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), if expandable { Sense::click() } else { Sense::hover() });
    let hot = expandable && resp.hovered();
    if hot {
        ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), CornerRadius::same(theme::R), theme::mix(theme::BG, theme::SURFACE, 0.75));
    }
    // icon or spinner
    let icon_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 9.0, rect.center().y), vec2(16.0, 16.0));
    match s.state {
        StepState::Preparing | StepState::Running => {
            ui.put(icon_rect, egui::Spinner::new().size(13.0).color(theme::MUTED));
        }
        _ => {
            let col = match s.state {
                StepState::Failed if s.kind() == Kind::Todo => theme::FAINT,
                StepState::Failed => theme::ERR,
                StepState::Waiting => theme::WARN,
                StepState::Denied | StepState::Stopped => theme::FAINT,
                _ => theme::MUTED,
            };
            let shown = match s.state {
                StepState::Waiting => ic::ASK,
                StepState::Denied => ic::DENIED,
                _ => ic_,
            };
            ui.painter().text(icon_rect.center(), Align2::CENTER_CENTER, shown, FontId::proportional(15.0), col);
        }
    }
    // trailing details, laid out from the right
    let mut x_right = rect.right() - 4.0;
    let p = ui.painter().clone();
    let put = |x_right: &mut f32, text: String, font: FontId, color: Color32| {
        let g = p.layout_no_wrap(text, font, color);
        *x_right -= g.size().x;
        p.galley(egui::pos2(*x_right, rect.center().y - g.size().y / 2.0), g, color);
        *x_right -= 10.0;
    };
    let mut put_right = |text: String, font: FontId, color: Color32| put(&mut x_right, text, font, color);
    if expandable {
        put_right((if s.open { icon::DOWN } else { icon::RIGHT }).to_string(), FontId::proportional(11.0), if hot { theme::TEXT } else { theme::FAINT });
    }
    match s.state {
        StepState::Waiting => put_right("Needs approval".into(), FontId::proportional(small), theme::WARN),
        StepState::Denied => put_right(
            if s.decision == Some(PermissionDecision::Deny) {
                "Denied".into()
            } else if s.refused_in_plan() {
                "Refused · Plan mode".into()
            } else {
                "Not run".into()
            },
            FontId::proportional(small),
            theme::FAINT,
        ),
        StepState::Stopped => put_right(if s.unfinished { "Not finished" } else { "Stopped" }.into(), FontId::proportional(small), theme::FAINT),
        // the agent's own plan bookkeeping: shown quietly
        StepState::Failed if s.kind() == Kind::Todo => {}
        StepState::Failed => {
            let e = s.error.as_deref().unwrap_or("failed");
            let short = e.strip_prefix("exit status: ").map(|c| format!("exit {c}")).unwrap_or_else(|| first_line(e, 40));
            put_right(short, FontId::proportional(small), theme::ERR);
        }
        StepState::Running => {
            if let Some(t) = s.t0 {
                put_right(secs_label(t.elapsed().as_secs_f64()), FontId::proportional(small), theme::FAINT);
            }
        }
        _ => {
            if let Some(secs) = s.secs.filter(|v| *v >= 1.0) {
                put_right(secs_label(secs), FontId::proportional(small), theme::FAINT);
            }
            match s.kind() {
                Kind::Read => {
                    let n = s.output.lines().count();
                    if n > 0 {
                        put_right(format!("{n} line{}", if n == 1 { "" } else { "s" }), FontId::proportional(small), theme::FAINT);
                    }
                }
                Kind::Search => {
                    let n = search_count(&s.output);
                    put_right(if n == 0 { "no matches".into() } else { format!("{n} match{}", if n == 1 { "" } else { "es" }) }, FontId::proportional(small), theme::FAINT);
                }
                Kind::Todo => {
                    if let Some(t) = s.todos.as_ref().filter(|t| !t.is_empty()) {
                        let done = t.iter().filter(|x| matches!(x.status.as_str(), "completed" | "done")).count();
                        put_right(format!("{done} of {} done", t.len()), FontId::proportional(small), theme::FAINT);
                    }
                }
                _ => {}
            }
        }
    }
    // (a denied edit changed nothing: no counts)
    if let Some(d) = s.diff.as_ref().filter(|_| !matches!(s.state, StepState::Denied | StepState::Stopped)) {
        if d.added > 0 {
            put_right(format!("+{}", d.added), FontId::monospace(mono), theme::OK);
        }
        if d.removed > 0 {
            if d.added > 0 {
                // the two counts sit closer together than the other details
                put_right(String::new(), FontId::monospace(mono), theme::ERR);
            }
            put_right(format!("−{}", d.removed), FontId::monospace(mono), theme::ERR);
        }
    }
    // verb and target
    let left = rect.left() + 26.0;
    let quiet = matches!(s.state, StepState::Denied | StepState::Stopped) || (s.state == StepState::Failed && s.kind() == Kind::Todo);
    let vg = ui.painter().layout_no_wrap(verb, FontId::proportional(ui_sz), if quiet { theme::FAINT } else { theme::MUTED });
    let vw = vg.size().x;
    ui.painter().galley(egui::pos2(left, rect.center().y - vg.size().y / 2.0), vg, theme::MUTED);
    if !target.is_empty() {
        let room = (x_right - (left + vw + 8.0)).max(20.0);
        let col = if quiet { theme::FAINT } else { theme::TEXT };
        let tg = theme::elided(ui, &target, FontId::monospace(mono), col, room);
        ui.painter().galley(egui::pos2(left + vw + 8.0, rect.center().y - tg.size().y / 2.0), tg, col);
    }
    if expandable && resp.clicked() {
        acts.push(Act::Toggle(i));
    }
    if waiting {
        ui.add_space(4.0);
        approval_card(ui, i, s, project, sizes, acts);
        return;
    }
    if !s.open || !expandable {
        return;
    }
    // details
    ui.add_space(2.0);
    let id = Id::unique(("code-step", &s.call_id, i));
    Frame::new().inner_margin(Margin { left: 26, right: 0, top: 0, bottom: 6 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        match s.kind() {
            Kind::Edit | Kind::Write | Kind::Patch => {
                if let Some(d) = &s.diff {
                    if !d.lines.is_empty() && diff_block(ui, d, 16, s.all, mono) {
                        acts.push(Act::ShowAll(i));
                    }
                }
            }
            Kind::Run => {
                let cmd = s.input["command"].as_str().unwrap_or("");
                let text = if s.output.is_empty() && s.state == StepState::Running { String::new() } else { s.output.clone() };
                let shown = format!("$ {cmd}\n{text}");
                if mono_block(ui, id, shown.trim_end(), 12, s.all, true, mono, s.dropped) {
                    acts.push(Act::ShowAll(i));
                }
            }
            Kind::Todo if s.todos.as_ref().is_some_and(|t| !t.is_empty()) => checklist(ui, s.todos.as_deref().unwrap_or_default(), sizes),
            Kind::Read | Kind::Search | Kind::Web | Kind::Todo => {
                if !s.output.trim().is_empty() && mono_block(ui, id, s.output.trim_end(), 10, s.all, false, mono, s.dropped) {
                    acts.push(Act::ShowAll(i));
                }
            }
            Kind::Mcp if panel_tool(s) == Some(plan::SHOT_TOOL) => {
                if let Some(path) = s.output.lines().find_map(|l| l.strip_prefix("Small copy (")?.split_once("): ").map(|(_, p)| p.trim())) {
                    shot_thumb(ui, path, 260.0);
                }
                if !s.output.trim().is_empty() && mono_block(ui, id, s.output.trim_end(), 12, s.all, false, mono, s.dropped) {
                    acts.push(Act::ShowAll(i));
                }
            }
            Kind::Mcp | Kind::Other => {
                let input = serde_json::to_string_pretty(&s.input).unwrap_or_default();
                let text = if s.output.trim().is_empty() { input } else { format!("{input}\n\n{}", s.output.trim_end()) };
                if mono_block(ui, id, &text, 12, s.all, false, mono, s.dropped) {
                    acts.push(Act::ShowAll(i));
                }
            }
        }
        if let Some(e) = s.error.as_ref().filter(|_| s.state != StepState::Stopped) {
            if s.kind() != Kind::Run || !e.starts_with("exit status") {
                ui.add(Label::new(RichText::new(format!("{}  {e}", icon::WARNING)).size(body - 1.5).color(theme::ERR)).wrap().selectable(true));
            }
        }
    });
}

/// The agent's plan: one row per item, with its state.
fn checklist(ui: &mut Ui, todos: &[TodoItem], sizes: (f32, f32, f32)) {
    let (_, ui_sz, _) = sizes;
    ui.spacing_mut().item_spacing.y = 3.0;
    for t in todos {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, _) = ui.allocate_exact_size(vec2(16.0, ui_sz + 4.0), Sense::hover());
            let c = r.center();
            let p = ui.painter();
            let (text_col, strike) = match t.status.as_str() {
                "completed" | "done" => {
                    p.text(c, Align2::CENTER_CENTER, ic::OK, FontId::proportional(ui_sz), theme::OK);
                    (theme::MUTED, false)
                }
                "in_progress" | "active" => {
                    p.circle_stroke(c, 6.0, Stroke::new(1.3, theme::accent()));
                    p.circle_filled(c, 3.0, theme::accent());
                    (theme::STRONG, false)
                }
                "cancelled" | "canceled" => {
                    p.text(c, Align2::CENTER_CENTER, ic::TODO_DROPPED, FontId::proportional(ui_sz), theme::FAINT);
                    (theme::FAINT, true)
                }
                _ => {
                    p.text(c, Align2::CENTER_CENTER, ic::TODO_OPEN, FontId::proportional(ui_sz), theme::FAINT);
                    (theme::TEXT, false)
                }
            };
            let mut rt = RichText::new(t.content.trim()).size(ui_sz).color(text_col);
            if strike {
                rt = rt.strikethrough();
            }
            ui.add(Label::new(rt).wrap().selectable(true));
        });
    }
}



/// A screenshot's small copy as a picture in its step, at most `max_h` high (read once, kept
/// small).
fn shot_thumb(ui: &mut Ui, path: &str, max_h: f32) {
    let id = Id::unique(("shot-thumb", path));
    let tex = match ui.ctx().data(|d| d.get_temp::<Option<egui::TextureHandle>>(id)) {
        Some(t) => t,
        None => {
            let t = image::open(path).ok().map(|img| {
                let img = img.to_rgba8();
                let f = (960.0 / img.width() as f32).min(540.0 / img.height() as f32).min(1.0);
                let img = image::imageops::thumbnail(&img, ((img.width() as f32 * f) as u32).max(1), ((img.height() as f32 * f) as u32).max(1));
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                ui.ctx().load_texture(format!("shot:{path}"), ci, egui::TextureOptions::LINEAR)
            });
            ui.ctx().data_mut(|d| d.insert_temp(id, t.clone()));
            t
        }
    };
    if let Some(t) = tex {
        let size = t.size_vec2();
        let scale = (ui.available_width() / size.x).min(max_h / size.y).min(1.0);
        ui.add(egui::Image::new(&t).fit_to_exact_size(size * scale).corner_radius(theme::R));
    }
}



/// What the plan card needs from the screen.
struct PlanCard {
    /// The mode an approved plan is built in.
    build: ApprovalMode,
    /// The step whose approved plan waits for Review mode's snapshot.
    snapshot: Option<String>,
}

/// One of LLM Panel's own tools. While it waits, a question is a card with its options and a plan
/// is a card with Build it and Keep planning (what's typed in the composer answers either);
/// afterwards, a row with what the user said.
fn panel_step(ui: &mut Ui, i: usize, s: &Step, kind: QuestionKind, md: &mut Md, sizes: (f32, f32, f32), card: &PlanCard, acts: &mut Vec<Act>) {
    if s.ask.is_some() {
        ui.add_space(6.0);
    }
    match (&s.ask, kind) {
        (Some(ask), QuestionKind::Ask) => question_card(ui, i, ask, md, sizes, acts),
        (Some(ask), QuestionKind::Plan) => plan_card(ui, i, ask, md, sizes, card.build, acts),
        (None, QuestionKind::Ask) => answered_question(ui, s, sizes),
        (None, QuestionKind::Plan) => answered_plan(ui, i, s, md, sizes, card.snapshot.as_deref() == Some(s.call_id.as_str()), acts),
    }
}

/// The frame of the question and plan cards: the approval card's, in the accent.
fn ask_frame(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::accent(), 0.5)))
        .corner_radius(CornerRadius::same(theme::R_BOX))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            add(ui);
        });
}

/// A card's title line: its icon in the accent, then the title.
fn ask_title(ui: &mut Ui, glyph: &str, title: &str, ui_sz: f32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add(Label::new(RichText::new(glyph).size(ui_sz + 2.0).color(theme::accent())).selectable(false));
        ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz + 0.5)).color(theme::STRONG)).selectable(false));
    });
}

/// The agent's question: a button per option (with its number key); an answer in words goes in
/// the composer.
fn question_card(ui: &mut Ui, i: usize, ask: &Ask, md: &mut Md, sizes: (f32, f32, f32), acts: &mut Vec<Act>) {
    let (body, ui_sz, small) = sizes;
    ask_frame(ui, |ui| {
        ask_title(ui, ic::QUESTION, "The agent asks", ui_sz);
        md.show(ui, &ask.text, theme::TEXT);
        if !ask.options.is_empty() {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (n, opt) in ask.options.iter().enumerate() {
                if option_btn(ui, n + 1, opt, body - 0.5, small).clicked() {
                    acts.push(Act::Choose(i, n));
                }
            }
            ui.add_space(2.0);
        }
        let hint = match ask.options.len() {
            0 => "Type your answer below and press Enter.".to_string(),
            1 => "Press 1, or type your own answer below.".to_string(),
            2 => "Press 1 or 2, or type your own answer below.".to_string(),
            n => format!("Press 1 to {n}, or type your own answer below."),
        };
        ui.add(Label::new(RichText::new(hint).size(small).color(theme::FAINT)).selectable(false));
    });
}

/// An option of a question: its number key, then its text (wrapped).
fn option_btn(ui: &mut Ui, n: usize, text: &str, size: f32, small: f32) -> egui::Response {
    let w = ui.available_width();
    let g = ui.painter().layout(text.to_string(), FontId::proportional(size), theme::TEXT, w - 58.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, (g.size().y + 18.0).max(38.0)), Sense::click());
    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let tint = theme::accent();
    let (fill, line) = if hot {
        (theme::mix(theme::SURFACE, tint, if down { 0.10 } else { 0.16 }), theme::mix(theme::BORDER_STRONG, tint, 0.7))
    } else {
        (theme::RAISED, theme::BORDER_STRONG)
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(theme::R), fill);
    p.rect_stroke(rect, CornerRadius::same(theme::R), Stroke::new(1.0, line), StrokeKind::Inside);
    let cap = egui::Rect::from_center_size(egui::pos2(rect.left() + 22.0, rect.top() + 19.0), vec2(22.0, 20.0));
    p.rect_filled(cap, CornerRadius::same(5), if hot { theme::mix(theme::RAISED, tint, 0.3) } else { theme::SURFACE });
    p.rect_stroke(cap, CornerRadius::same(5), Stroke::new(1.0, if hot { theme::mix(theme::BORDER_STRONG, tint, 0.6) } else { theme::BORDER_STRONG }), StrokeKind::Inside);
    p.text(cap.center(), Align2::CENTER_CENTER, n.to_string(), FontId::monospace(small - 0.5), if hot { theme::STRONG } else { theme::MUTED });
    let col = if hot { theme::STRONG } else { theme::TEXT };
    p.galley(egui::pos2(rect.left() + 44.0, rect.top() + 9.0 + (rect.height() - 18.0 - g.size().y) / 2.0), g, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The agent's plan, with the mode to build it in, Build it and Keep planning.
fn plan_card(ui: &mut Ui, i: usize, ask: &Ask, md: &mut Md, sizes: (f32, f32, f32), build: ApprovalMode, acts: &mut Vec<Act>) {
    let (_, ui_sz, small) = sizes;
    ask_frame(ui, |ui| {
        ask_title(ui, ic::PLAN, "The agent's plan", ui_sz);
        Frame::new()
            .fill(theme::mix(theme::BG, theme::SURFACE, 0.35))
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(theme::R))
            .inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 10 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                md.show(ui, &ask.text, theme::TEXT);
            });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add(Label::new(RichText::new("Build in").size(small).color(theme::MUTED)).selectable(false));
            ui.add_space(4.0);
            for (n, m) in ApprovalMode::BUILD.into_iter().enumerate() {
                let (name, line) = mode_text(m);
                if mode_pill(ui, m, m == build, small).on_hover_text(format!("{name} mode: {line} (key {})", n + 1)).clicked() {
                    acts.push(Act::BuildIn(m));
                }
            }
        });
        ui.add(Label::new(RichText::new(mode_text(build).1).size(small).color(theme::FAINT)).wrap().selectable(false));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if choice_btn(ui, &format!("{}  Build it", ic::BUILD), "Y", true, ui_sz).on_hover_text(format!("Leave Plan mode and build this in {} mode", mode_text(build).0)).clicked() {
                acts.push(Act::Build(i));
            }
            if choice_btn(ui, "Keep planning", "N", false, ui_sz).on_hover_text("Send the plan back. What you type below goes with it; with nothing typed, the agent waits for your next message.").clicked() {
                acts.push(Act::KeepPlanning(i));
            }
            ui.add_space(4.0);
            ui.add(Label::new(RichText::new("Or type what to change below.").size(small).color(theme::FAINT)).selectable(false));
        });
    });
}

/// A mode on the plan card: its icon and name, in its colour when picked.
fn mode_pill(ui: &mut Ui, m: ApprovalMode, on: bool, small: f32) -> egui::Response {
    let (glyph, tint) = mode_look(m);
    let tint = tint.unwrap_or(theme::MUTED);
    let label = format!("{glyph}  {}", mode_text(m).0);
    let g = ui.painter().layout_no_wrap(label, FontId::proportional(small), theme::TEXT);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 26.0), Sense::click());
    let hot = resp.hovered();
    let (fill, line, fg) = if on {
        (theme::mix(theme::SURFACE, tint, if hot { 0.30 } else { 0.22 }), theme::mix(theme::BORDER_STRONG, tint, 0.75), theme::mix(theme::STRONG, tint, 0.3))
    } else {
        (if hot { theme::HOVER } else { theme::RAISED }, theme::BORDER_STRONG, if hot { theme::TEXT } else { theme::MUTED })
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(13), fill);
    p.rect_stroke(rect, CornerRadius::same(13), Stroke::new(1.0, line), StrokeKind::Inside);
    p.galley_with_override_text_color(rect.center() - g.size() / 2.0, g, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}



/// A question the user answered (or didn't): the question, then the answer under it.
fn answered_question(ui: &mut Ui, s: &Step, sizes: (f32, f32, f32)) {
    let (_, ui_sz, small) = sizes;
    let question = call_args(s)["question"].as_str().unwrap_or("").trim();
    let answer = plan::answer_in(told(s));
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (r, _) = ui.allocate_exact_size(vec2(16.0, ui_sz + 6.0), Sense::hover());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, ic::QUESTION, FontId::proportional(15.0), theme::MUTED);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(2.0);
            ui.add(Label::new(RichText::new(question).size(ui_sz).color(theme::MUTED)).wrap().selectable(true));
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                match answer {
                    Some(a) => {
                        ui.add(Label::new(RichText::new(ic::STEER).size(small + 1.0).color(theme::accent())).selectable(false));
                        ui.add(Label::new(RichText::new(a).size(ui_sz).color(theme::STRONG)).wrap().selectable(true));
                    }
                    None => {
                        let what = if s.finished() { "Not answered" } else { "Waiting for an answer" };
                        ui.add(Label::new(RichText::new(what).size(small).color(theme::FAINT)).selectable(false));
                    }
                }
            });
        });
    });
}

/// A plan the user approved or sent back (or that was closed): a row that opens to the plan, with
/// what the user said under it.
fn answered_plan(ui: &mut Ui, i: usize, s: &Step, md: &mut Md, sizes: (f32, f32, f32), snapshot: bool, acts: &mut Vec<Act>) {
    let (_, ui_sz, small) = sizes;
    let plan_text = call_args(s)["plan"].as_str().unwrap_or("").trim();
    let result = told(s);
    let first = plan_gist(plan_text);
    let (status, col) = match plan::approved_in(result) {
        Some(m) if snapshot => (format!("Approved · taking a snapshot for {}", mode_text(m).0), theme::FAINT),
        Some(m) => (format!("Approved · built in {} mode", mode_text(m).0), theme::mix(theme::OK, theme::TEXT, 0.25)),
        None if result.starts_with(plan::KEEP) => ("Sent back".to_string(), theme::MUTED),
        None if result.starts_with(plan::NOT_PLANNING) => ("Not in Plan mode: not reviewed".to_string(), theme::FAINT),
        None if s.finished() => ("Not answered".to_string(), theme::FAINT),
        None => ("Waiting".to_string(), theme::FAINT),
    };
    let expandable = !plan_text.is_empty();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), if expandable { Sense::click() } else { Sense::hover() });
    let hot = expandable && resp.hovered();
    if hot {
        ui.painter().rect_filled(rect.expand2(vec2(6.0, 0.0)), CornerRadius::same(theme::R), theme::mix(theme::BG, theme::SURFACE, 0.75));
    }
    let p = ui.painter().clone();
    let y = rect.center().y;
    p.text(egui::pos2(rect.left() + 9.0, y), Align2::CENTER_CENTER, ic::PLAN, FontId::proportional(15.0), theme::MUTED);
    let mut x_right = rect.right() - 4.0;
    if expandable {
        let g = p.layout_no_wrap((if s.open { icon::DOWN } else { icon::RIGHT }).to_string(), FontId::proportional(11.0), if hot { theme::TEXT } else { theme::FAINT });
        x_right -= g.size().x;
        p.galley(egui::pos2(x_right, y - g.size().y / 2.0), g, theme::FAINT);
        x_right -= 10.0;
    }
    if snapshot {
        x_right -= 14.0;
        ui.put(egui::Rect::from_center_size(egui::pos2(x_right + 7.0, y), vec2(14.0, 14.0)), egui::Spinner::new().size(12.0).color(theme::MUTED));
        x_right -= 8.0;
    }
    let sg = p.layout_no_wrap(status, FontId::proportional(small), col);
    x_right -= sg.size().x;
    p.galley(egui::pos2(x_right, y - sg.size().y / 2.0), sg, col);
    let left = rect.left() + 26.0;
    let vg = p.layout_no_wrap("Plan".to_string(), FontId::proportional(ui_sz), theme::MUTED);
    let vw = vg.size().x;
    p.galley(egui::pos2(left, y - vg.size().y / 2.0), vg, theme::MUTED);
    if !first.is_empty() {
        let room = (x_right - 12.0 - (left + vw + 8.0)).max(20.0);
        let tg = theme::elided(ui, &first, FontId::proportional(ui_sz), theme::TEXT, room);
        p.galley(egui::pos2(left + vw + 8.0, y - tg.size().y / 2.0), tg, theme::TEXT);
    }
    if expandable && resp.clicked() {
        acts.push(Act::Toggle(i));
    }
    if let Some(f) = plan::feedback_in(result) {
        ui.horizontal_top(|ui| {
            ui.add_space(26.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add(Label::new(RichText::new(ic::STEER).size(small + 1.0).color(theme::accent())).selectable(false));
            ui.add(Label::new(RichText::new(f).size(ui_sz).color(theme::STRONG)).wrap().selectable(true));
        });
    }
    if s.open && expandable {
        Frame::new().inner_margin(Margin { left: 26, right: 0, top: 2, bottom: 6 }).show(ui, |ui| {
            Frame::new()
                .fill(theme::mix(theme::BG, theme::SURFACE, 0.35))
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(CornerRadius::same(theme::R))
                .inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 10 })
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    md.show(ui, plan_text, theme::TEXT);
                });
        });
    }
}

/// The inline yes/no card for a permission request.
fn approval_card(ui: &mut Ui, i: usize, s: &Step, project: Option<&str>, sizes: (f32, f32, f32), acts: &mut Vec<Act>) {
    let (_, ui_sz, small) = sizes;
    let kind = s.kind();
    let shot = panel_tool(s) == Some(plan::SHOT_TOOL);
    let title = match kind {
        _ if shot => "Allow a screenshot of your screen?".to_string(),
        Kind::Edit | Kind::Patch => "Allow this edit?".to_string(),
        Kind::Write if s.diff.as_ref().is_some_and(|d| d.created) => "Allow creating this file?".to_string(),
        Kind::Write => "Allow overwriting this file?".to_string(),
        Kind::Run => "Allow this command?".to_string(),
        Kind::Mcp => match crate::mcp::split_tool(&s.name).or_else(|| {
            let server = s.input["server"].as_str()?;
            Some((crate::mcp::call_tool(server, s.input["tool"].as_str()?).to_string(), server.to_string()))
        }) {
            Some((tool, server)) => format!("Allow {tool} from the {server} MCP server?"),
            None => "Allow this MCP call?".to_string(),
        },
        _ => format!("Allow {}?", s.name),
    };
    // only edits (all of them) and one exact command can be allowed for good, and not when the
    // call asks despite the mode
    let always_tip = AlwaysRule::for_call(&s.name, &s.input).filter(|_| s.reason.is_none()).map(|r| match r {
        AlwaysRule::Edits => "Don't ask again for edits in this session",
        AlwaysRule::Command { .. } => "Don't ask again for this exact command in this session",
        AlwaysRule::McpTool { .. } if shot => "Don't ask again for screenshots in this session",
        AlwaysRule::McpTool { .. } => "Don't ask again for this MCP tool in this session",
    });
    Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::mix(theme::BORDER_STRONG, theme::WARN, 0.45)))
        .corner_radius(CornerRadius::same(theme::R_BOX))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(Label::new(RichText::new(ic::ASK).size(ui_sz + 2.0).color(theme::WARN)).selectable(false));
                ui.add(Label::new(RichText::new(title).font(theme::semibold(ui_sz + 0.5)).color(theme::STRONG)).selectable(false));
            });
            let path = s.input["file_path"].as_str().map(|p| shown_path(p, project)).unwrap_or_default();
            let cmd = s.input["command"].as_str().unwrap_or("");
            let repeats = (!path.is_empty() && s.description.contains(&path)) || (!cmd.is_empty() && s.description.contains(cmd));
            if !s.description.trim().is_empty() && !repeats {
                ui.add(Label::new(RichText::new(s.description.trim()).size(ui_sz).color(theme::TEXT)).wrap().selectable(true));
            }
            if shot {
                let delay = call_args(s)["delay_seconds"].as_f64().filter(|d| *d >= 1.0).map(|d| format!(" It's taken {d:.0} s after you allow it.")).unwrap_or_default();
                let what = format!("The agent will see everything on your screen, every monitor included.{delay}");
                ui.add(Label::new(RichText::new(what).size(ui_sz).color(theme::TEXT)).wrap().selectable(false));
            }
            if let Some(why) = &s.reason {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(Label::new(RichText::new(icon::WARNING).size(small + 1.0).color(theme::WARN)).selectable(false));
                    ui.add(Label::new(RichText::new(why).size(small).color(theme::mix(theme::TEXT, theme::WARN, 0.45))).wrap().selectable(true));
                });
            }
            match (&s.diff, kind) {
                (Some(d), _) if !d.lines.is_empty() => {
                    if !path.is_empty() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add(Label::new(RichText::new(&path).font(FontId::monospace(small)).color(theme::TEXT)).selectable(true));
                            counts(ui, d, small);
                        });
                    }
                    ui.spacing_mut().item_spacing.y = 10.0;
                    diff_block(ui, d, 400, true, small);
                }
                (_, Kind::Run) => {
                    let cwd = project.map(tilde).unwrap_or_default();
                    mono_block(ui, Id::unique(("approve-cmd", &s.call_id)), &format!("$ {cmd}"), 40, true, false, small + 0.5, 0);
                    if !cwd.is_empty() {
                        ui.add(Label::new(RichText::new(format!("in {cwd}")).size(small).color(theme::FAINT)).selectable(false));
                    }
                }
                _ if shot => {}
                _ if !s.input.is_null() => {
                    let text = serde_json::to_string_pretty(&s.input).unwrap_or_default();
                    mono_block(ui, Id::unique(("approve-input", &s.call_id)), &text, 24, false, false, small, 0);
                }
                _ => {}
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if choice_btn(ui, "Allow", "Y", true, ui_sz).clicked() {
                    acts.push(Act::Answer(i, PermissionDecision::Allow));
                }
                if let Some(tip) = always_tip {
                    if choice_btn(ui, "Always allow", "A", false, ui_sz).on_hover_text(tip).clicked() {
                        acts.push(Act::Answer(i, PermissionDecision::AllowAlways));
                    }
                }
                if choice_btn(ui, "Deny", "N", false, ui_sz).clicked() {
                    acts.push(Act::Answer(i, PermissionDecision::Deny));
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{Cmd, Engine, Ev, HistoryMessage};

    fn screen() -> CodeScreen {
        CodeScreen::new(egui::Context::default(), vec![], &BTreeMap::new(), &BTreeMap::new())
    }

    /// An engine that only records what the screen sends it.
    struct Recorder(std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>);

    impl agent::Backend for Recorder {
        fn name(&self) -> &'static str {
            "recorder"
        }
        fn run(self: Box<Self>, link: agent::Link) {
            while let Ok(c) = link.recv() {
                self.0.lock().unwrap().push(c);
            }
        }
    }

    fn png_b64(w: u32, h: u32) -> String {
        use base64::Engine as _;
        let mut bytes = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_pixel(w, h, image::Rgba([40, 90, 200, 255])).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
    }

    fn recorded() -> (CodeScreen, std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>) {
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let mut c = screen();
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), crate::repaint::Repaint::default()));
        c.server = Some("recorder".into());
        (c, log)
    }

    fn msg(role: &str, content: &str) -> HistoryMessage {
        HistoryMessage::new(role, content, None)
    }

    /// Runs the screen's store jobs until none is left (at most 10 s).
    fn settle(c: &mut CodeScreen) {
        let t0 = Instant::now();
        while !c.review_idle() && t0.elapsed() < Duration::from_secs(10) {
            c.pump_review();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(c.review_idle(), "the review store is stuck");
    }

    fn project_dir(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("lp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        crate::platform::fs::canonicalize(&d).unwrap().to_string_lossy().into_owned()
    }

    fn test_env() -> Env {
        Env {
            status: Status::Ready,
            n_ctx: 32_768,
            model_name: "m".into(),
            model_id: "qwen4-unbound".into(),
            sizes: (14.0, 13.0, 12.0),
            sidebar_open: true,
            port: 8080,
            remote: false,
            think: Effort::High,
            memory: false,
        }
    }

    /// The commands recorded so far, once `done` holds for them (or after 5 s).
    fn sent_until(log: &std::sync::Arc<std::sync::Mutex<Vec<Cmd>>>, done: impl Fn(&[Cmd]) -> bool) -> Vec<Cmd> {
        let t0 = Instant::now();
        while !done(&log.lock().unwrap()) && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(2));
        }
        log.lock().unwrap().clone()
    }

    /// A message is among them.
    fn a_message(cmds: &[Cmd]) -> bool {
        cmds.iter().any(|c| matches!(c, Cmd::SendMessage { .. }))
    }

    /// A chip is always 48 px high; a very wide or tall picture shows its middle rather than a
    /// sliver or a squashed copy.
    #[test]
    fn chips_keep_their_height_and_crop_odd_shapes() {
        let pic = |w: u32, h: u32| Pic::new("image/png", png_b64(w, h));
        assert_eq!(chip_size(&pic(1280, 720)), vec2(CHIP_H * 1280.0 / 720.0, CHIP_H));
        assert_eq!(chip_size(&pic(1280, 240)), vec2(CHIP_H * 2.2, CHIP_H));
        assert_eq!(chip_size(&pic(100, 400)), vec2(CHIP_H * 0.75, CHIP_H));
        assert_eq!(chip_size(&Pic::new("image/png", "not base64".into())), vec2(CHIP_H, CHIP_H));
        let wide = cover_uv(&pic(1280, 240), chip_size(&pic(1280, 240)));
        assert!((wide.width() - 2.2 * 240.0 / 1280.0).abs() < 1e-4 && wide.height() == 1.0 && (wide.center().x - 0.5).abs() < 1e-4);
        let tall = cover_uv(&pic(100, 400), vec2(36.0, 48.0));
        assert!(tall.width() == 1.0 && (tall.height() - 100.0 / 400.0 * 48.0 / 36.0).abs() < 1e-4);
        assert_eq!(cover_uv(&pic(160, 90), vec2(160.0, 90.0)), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)));
    }

    /// Try again after the coding agent stopped: the session shown goes back on (jcode gives its
    /// transcript back) and the next message goes on with it; a compaction it died in doesn't
    /// keep the composer locked. Try again starts a real engine unless `LLM_PANEL_CODE_MOCK` is
    /// set, so this runs only with it: `LLM_PANEL_CODE_MOCK=1 cargo test --release try_again`.
    #[test]
    fn try_again_puts_the_session_back_on() {
        if std::env::var("LLM_PANEL_CODE_MOCK").map_or(true, |v| v.is_empty()) {
            eprintln!("left out: needs LLM_PANEL_CODE_MOCK=1 (Try again would start the real jcode)");
            return;
        }
        let env = test_env();
        let mut c = screen();
        c.projects = vec!["/p".into()];
        c.project = Some("/p".into());
        c.server = Some("jcode".into());
        c.session = Some("s".into());
        c.title = Some("Fix the parser".into());
        c.items.push(Item::User { text: "Fix the parser".into(), pics: vec![], steer: false, queued: false });
        c.compacting = true;
        c.compaction = Some(Compaction { mark: None, t0: Instant::now(), next: Instant::now() });
        // it stops, and stops again while starting
        for _ in 0..2 {
            c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "jcode exited".into() });
            c.acts.push(Act::Retry);
            c.apply(&env);
        }
        // the new engine (a recorder here) says hello
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), crate::repaint::Repaint::default()));
        c.on_event(Ev::HelloOk { version: 1, server: "recorder".into(), capabilities: vec![] });
        assert_eq!(c.session.as_deref(), Some("s"));
        assert!(!c.compacting && c.compaction.is_none());
        let s = || "s".to_string();
        let cmds = sent_until(&log, |c| c.contains(&Cmd::GetHistory { session_id: s() }));
        assert!(cmds.contains(&Cmd::AttachSession { session_id: s() }) && cmds.contains(&Cmd::GetHistory { session_id: s() }), "{cmds:?}");
        c.on_event(Ev::History { session_id: s(), messages: vec![msg("user", "Fix the parser"), msg("assistant", "Fixed.")] });
        assert!(matches!(c.items.first(), Some(Item::User { text, .. }) if text == "Fix the parser"));
        assert!(c.can_send(&env));
        c.input = "now add tests".into();
        c.send(&env);
        let cmds = sent_until(&log, a_message);
        assert!(cmds.iter().any(|c| matches!(c, Cmd::SendMessage { session_id, content, .. } if session_id == "s" && content == "now add tests")), "{cmds:?}");
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::CreateSession { .. })));
    }

    /// Try again while Review takes the snapshot for a message: once taken, the message goes, to a
    /// new session as it would have, and the session put back doesn't drop it. Needs
    /// `LLM_PANEL_CODE_MOCK=1`, as above.
    #[test]
    fn try_again_keeps_a_message_waiting_for_its_snapshot() {
        if std::env::var("LLM_PANEL_CODE_MOCK").map_or(true, |v| v.is_empty()) {
            eprintln!("left out: needs LLM_PANEL_CODE_MOCK=1 (Try again would start the real jcode)");
            return;
        }
        let dir = project_dir("review-try-again");
        let env = test_env();
        let (mut c, _) = recorded();
        c.projects = vec![dir.clone()];
        c.open_project(dir.clone());
        settle(&mut c);
        c.set_approval_mode(ApprovalMode::Review);
        c.session = Some("s".into());
        let store = c.review.store.clone();
        let lock = store.lock().unwrap();
        c.input = "go on".into();
        c.send(&env);
        assert!(c.held.is_some());
        c.on_event(Ev::EngineDown { reason: agent::DownReason::Exited, message: "jcode exited".into() });
        c.acts.push(Act::Retry);
        c.apply(&env);
        let log = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        c.engine = Some(Engine::start(Box::new(Recorder(log.clone())), crate::repaint::Repaint::default()));
        drop(lock);
        settle(&mut c);
        assert!(c.queued_send.is_some());
        c.on_event(Ev::HelloOk { version: 1, server: "recorder".into(), capabilities: vec![] });
        assert!(c.queued_send.is_some() && c.session.is_none(), "the message still waits for its session");
        let cmds = sent_until(&log, |c| c.iter().any(|c| matches!(c, Cmd::ListSessions { .. })));
        assert!(cmds.iter().any(|c| matches!(c, Cmd::CreateSession { .. })), "{cmds:?}");
        assert!(!cmds.iter().any(|c| matches!(c, Cmd::AttachSession { .. })), "{cmds:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
