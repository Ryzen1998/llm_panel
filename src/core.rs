//! Headless application core used by the daemon: the same chat / model logic as the GUI
//! (sending, streaming, branching, compaction, auto-start, idle unload) with no UI attached.
//! Clients drive it with `proto::Cmd` and observe it through `proto::Ev`.
use crate::api::{self, Event, Sampling, Stream};
use crate::api::estimate_chat_tokens;
use crate::apps::{aider_pids, dsh_pids, hermes_in_use, notify_desktop, opencode_pids};
use crate::repaint::Repaint;
use crate::share::{self, Share};
use crate::proto::{ChatMeta, Cmd, Ev, FoundChat, LocalView, StateView};
use crate::{memory, search};
use crate::server::{self, CTX_CHOICES, Server, Status};
use crate::store::{self, Attachment, Chat, Compact, Message, ModelProfile, Settings};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// A reply with nothing but a thought, though Think is off.
pub const ONLY_THOUGHT: &str = "The model only thought about it and gave no answer. Its thought is above. Try again, or pick a higher Think level.";

struct Live {
    chat_id: String,
    stream: Stream,
    t0: Instant,
    t_answer: Option<Instant>,
    usage: Option<(u64, u64)>,
    speed: Option<f64>,
    /// With Think off: what a model that can't leave it altogether thought all the same. Shown only
    /// if nothing else comes.
    hushed: Option<String>,
}

struct Compacting {
    chat_id: String,
    upto: usize,
    then_reply: bool,
    /// The client whose command started it (gets the result toasts).
    client: u64,
    rx: Receiver<Result<(String, u64), String>>,
    /// Setting this aborts the summary request (`api::compact` then returns `Err(api::CANCELLED)`).
    cancel: Arc<AtomicBool>,
}

/// A `Cmd::Send` that has not reached the chat yet, and the client that sent it
/// (the one told if it is refused or dropped).
struct PendingSend {
    client: u64,
    chat_id: String,
    text: String,
    files: Vec<String>,
    /// Attachments the client loaded itself (`Core::send_with`): they go before those in `files`.
    atts: Vec<Attachment>,
    edit: Option<usize>,
    /// An edit that names no attachments keeps the message's own: for a client that can't show them
    /// (`Cmd::Send`). One that can has sent what's left of them.
    keeps: bool,
}

/// Settings a client may change with `Cmd::SetSetting`.
const SETTABLE: [&str; 31] = [
    "memory",
    "temperature",
    "top_p",
    "min_p",
    "repeat_penalty",
    "max_tokens",
    "seed",
    "system",
    "thinking",
    "think_effort",
    "show_thinking",
    "auto_compact",
    "compact_at",
    "notify_done",
    "auto_start",
    "idle_unload_mins",
    "share",
    "auto_title",
    "artifacts",
    // the sidebar's folded folders (the egui app saves them itself)
    "collapsed_folders",
    // the window's own: the text size, the send key, the prompt presets
    "text_size", "theme", "theme_light", "theme_dark",
    "enter_sends",
    "presets",
    // the Qt app's Code screen (the egui app saves them itself)
    "code_projects",
    "code_think",
    "code_effort",
    "code_modes",
    "code_run",
];

/// How long a queued send tolerates a Stopped/Crashed status right after launching the model:
/// the status poll (every 1.5 s) can still report the state from before the launch.
const START_GRACE: Duration = Duration::from_secs(4);

/// One local model on its way out for another: both don't fit on the card.
struct Swap {
    /// Who asked; `None`: another device's request.
    client: Option<u64>,
    /// The profiles' ids.
    to: String,
    from: String,
    /// It was picked in the list of models: Chat uses it too, whatever Chat used before.
    pick: bool,
    stage: Stage,
}

enum Stage {
    /// The one that runs is asked whether anybody uses it.
    Check(Receiver<Option<server::Usage>>),
    /// It was told to stop.
    Leaving(Instant),
    /// It's gone: the card's memory comes back.
    Settling(Receiver<Option<u64>>),
}

/// How long a model may take to stop for another, its kill included.
const LEAVE_TIME: Duration = Duration::from_secs(20);

pub struct Core {
    s: Settings,
    chats: Vec<Chat>,
    server: Server,
    /// The local model the Code screen works with while the profile in use is elsewhere
    /// (`code_models::wants_local`): its profile's id and its server.
    side: Option<(String, Server)>,
    swap: Option<Swap>,
    /// The model the last `Ev::AskSwitch` was about, if it was picked in the list.
    asked_pick: Option<String>,
    /// Models that stop for another, until they're gone.
    leaving: Vec<Server>,
    own_only: bool,
    ctx: Repaint,
    ctx_sel: u64,
    live: Option<Live>,
    compacting: Option<Compacting>,
    /// How each chat's last reply was asked for, by chat id: a summary of it is asked for likewise.
    asked: HashMap<String, api::Asked>,
    /// Chats whose last save failed (by id): what changed is only in memory. `shutdown` tries again.
    unsaved: HashSet<String>,
    /// Title being generated, and the client that asked (`None` for an automatic title).
    title_rx: Option<(Receiver<(String, Result<String, String>)>, Option<u64>)>,
    last_activity: Instant,
    /// The local model was ready at the last `tick`.
    was_ready: bool,
    /// What the Code screen's agent does with the model (the Qt app's; nothing for the daemon).
    pub agent: crate::agent_use::AgentUse,
    /// The model opened to the user's other devices (`share`, a setting).
    share: Share,
    /// A device's request asked for the model to be started: since when it's being tried.
    share_start: Option<Instant>,
    /// What other programs on this computer do with the model: asked of its server now and then.
    others: Others,
    /// A minute of the idle time (tests: less).
    pub idle_minute: Duration,
    /// A send waiting for the model to become ready, and when it was queued.
    queued: Option<(PendingSend, Instant)>,
    /// A send whose attachments are being read on a worker thread.
    loading: Option<(PendingSend, Receiver<Result<Vec<Attachment>, String>>)>,
    /// The fresh empty chat each client got from `NewChat`.
    fresh: HashMap<u64, String>,
    /// The temporary chat each client has open (`NewTempChat`), until it saves it or leaves it.
    temps: HashMap<u64, String>,
    connected: HashSet<u64>,
    out: Vec<(Option<u64>, Ev)>,
    last_state: Option<StateView>,
    list_dirty: bool,
    pub quit: bool,
    /// `shutdown` asked the model server to stop: `wait_model_gone` waits for it.
    stopping_model: bool,
    /// Chat search, built on the first `Search`.
    index: search::Index,
    /// The artifact rule of a client that shows artifacts (the Qt app), for replies while the
    /// Artifacts setting is on. `None` (the daemon): replies never get one.
    artifacts_rule: Option<String>,
}

/// Whether other programs on this computer use the model, as its own server tells
/// ([`server::usage`]): any of them, not only those LocalLM knows by name. Asked on a thread, once
/// an idle minute and right before an unload.
#[derive(Default)]
struct Others {
    asking: Option<Receiver<Option<server::Usage>>>,
    /// The last answer, and when it came (`None`: a server that doesn't tell).
    answer: Option<(Instant, Option<server::Usage>)>,
    used: Option<Instant>,
}

/// An answer this fresh still holds when the model is about to be unloaded.
const FRESH: Duration = Duration::from_secs(2);

impl Others {
    fn ask(&mut self, p: &ModelProfile) {
        if self.asking.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let p = p.clone();
            std::thread::spawn(move || tx.send(server::usage_of(&p)));
            self.asking = Some(rx);
        }
    }

    fn ask_now_and_then(&mut self, p: &ModelProfile, every: Duration) {
        self.take();
        if self.answer.as_ref().is_none_or(|(t, _)| t.elapsed() >= every) {
            self.ask(p);
        }
    }

    fn take(&mut self) {
        let Some(rx) = &self.asking else { return };
        let u = match rx.try_recv() {
            Ok(u) => u,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        self.asking = None;
        let now = Instant::now();
        if let Some(u) = &u {
            let before = self.answer.as_ref().and_then(|(_, a)| a.as_ref());
            let at = match u.ended {
                _ if u.busy => Some(now),
                Some(ago) => now.checked_sub(ago),
                // it tells only which request was the last: another one than before
                None => before.is_some_and(|b| b.mark != u.mark).then_some(now),
            };
            self.used = self.used.max(at);
        }
        self.answer = Some((now, u));
    }

    fn last_used(&self) -> Option<Instant> {
        self.used
    }

    /// Whether the server said just now that nobody uses the model, or can't say; else it's asked.
    fn sure_idle(&mut self, p: Option<&ModelProfile>) -> bool {
        let Some(p) = p else { return true };
        // (a request may have come since that answer: Glimmer's connections can be counted on the spot)
        let came = p.is_glimmer() && crate::platform::net::connections_to(p.port) > 0;
        if !came && self.answer.as_ref().is_some_and(|(t, u)| t.elapsed() < FRESH && !u.as_ref().is_some_and(|u| u.busy)) {
            return true;
        }
        self.ask(p);
        false
    }
}

fn strip(m: &mut Message) {
    for a in &mut m.attachments {
        a.data.clear();
    }
    // clients only need to know how many versions exist, not their contents
    let n = m.siblings.len();
    m.siblings = vec![Vec::new(); n];
}

/// `Server::start` refusing because a server is already on its way up (not a failure for a send).
fn already_starting(e: &str) -> bool {
    e == "the model is already starting" || e == "the model server is already running"
}

impl Core {
    /// The daemon's: the saved settings, and nothing to wake (its loop polls).
    pub fn new() -> Self {
        Self::with(Settings::load(), Repaint::default())
    }

    /// With these settings, and `ctx` called whenever there is something new to take in (a piece
    /// of a reply, a server status): an in-process client's way to call `tick` without polling.
    pub fn with(s: Settings, ctx: Repaint) -> Self {
        let ctx_sel = if CTX_CHOICES.iter().any(|c| c.0 == s.ctx) { s.ctx } else { 131072 };
        let server = Server::new(ctx.clone(), s.profile().clone(), s.profile().start_ctx(ctx_sel));
        let mut core = Core {
            chats: Chat::load_all(),
            s,
            server,
            side: None,
            swap: None,
            asked_pick: None,
            leaving: Vec::new(),
            own_only: false,
            ctx: ctx.clone(),
            ctx_sel,
            live: None,
            compacting: None,
            asked: HashMap::new(),
            unsaved: HashSet::new(),
            title_rx: None,
            last_activity: Instant::now(),
            was_ready: false,
            agent: Default::default(),
            share: Share::new(ctx),
            share_start: None,
            others: Others::default(),
            idle_minute: Duration::from_secs(60),
            queued: None,
            loading: None,
            fresh: HashMap::new(),
            temps: HashMap::new(),
            connected: HashSet::new(),
            out: vec![],
            last_state: None,
            list_dirty: false,
            quit: false,
            stopping_model: false,
            index: search::Index::default(),
            artifacts_rule: None,
        };
        core.sync_side();
        // (`share` hears of the setting at the first tick, not here: a test's stand-in for the
        // Tailscale address is set in between)
        core
    }

    /// What the forwarder for other devices has to know: the setting, and the model as it is.
    fn tell_share(&self) {
        let p = self.s.profile();
        if !p.is_remote {
            // (asked first: a start that was held is under way a moment after)
            let held = self.server.held();
            let i = self.server.info();
            // while it runs, what it runs with; else what it would start with now
            let ctx = if i.status.running() && !held { i.run_ctx } else { p.sure_ctx(self.ctx_sel) };
            self.share.set_model(share::Model { port: p.port, id: p.api_model_id().to_string(), ctx, status: i.status, auto_start: self.s.auto_start, glimmer: p.is_glimmer(), pictures: p.picture_preset() });
        }
        self.share.set_on(self.s.share, p.is_remote);
    }

    /// The key other devices send, for the user to copy; `new` makes another.
    pub fn share_key(&self, new: bool) -> Result<String, String> {
        if new { self.share.new_key() } else { self.share.key() }
    }

    /// Under test: where the model is opened instead of the real Tailscale address
    /// ([`Share::stand_in`]).
    pub fn share_stand_in(&self, addr: Option<std::net::IpAddr>, status: Option<std::path::PathBuf>) {
        self.share.stand_in(addr, status);
    }

    /// The devices whose requests are on their way now.
    pub fn share_active(&self) -> Vec<String> {
        self.share.active()
    }

    /// Starts the model for a request from another device, which waits for it.
    fn start_for_share(&mut self) {
        if self.share.take_wanted() && self.share_start.is_none() {
            self.share_start = Some(Instant::now());
        }
        let Some(since) = self.share_start else { return };
        let status = self.server.info().status;
        if status == Status::Ready || self.s.profile().is_remote {
            self.share_start = None;
        } else if matches!(status, Status::Stopped | Status::Crashed) {
            match self.start_local(None) {
                Ok(()) => {
                    self.last_activity = Instant::now();
                    self.share_start = Some(Instant::now());
                }
                Err(e) if already_starting(&e) && since.elapsed() < START_GRACE => {}
                // (the one before is still on its way out)
                Err(e) if e.contains("still shutting down") && since.elapsed() < Duration::from_secs(60) => {}
                Err(e) => {
                    self.share_start = None;
                    self.share.start_failed(&format!("The model didn't start: {e}"));
                }
            }
        }
    }

    /// The Code screen's local model gets a server of its own while the profile in use is
    /// elsewhere. One that runs stays until it's stopped, whatever is picked meanwhile.
    fn sync_side(&mut self) {
        if !self.s.profile().is_remote {
            self.side = None;
            return;
        }
        if self.side.as_ref().is_some_and(|(_, s)| s.info().status.running()) {
            return;
        }
        let want = crate::code_models::local_of(&self.s).filter(|_| crate::code_models::wants_local(&self.s)).cloned();
        match (want, &mut self.side) {
            (None, side) => *side = None,
            (Some(p), Some((id, server))) => {
                server.set_profile(p.clone());
                *id = p.id;
            }
            (Some(p), None) => {
                self.side = Some((p.id.clone(), self.new_server(&p)));
            }
        }
    }

    /// The local model's server: the profile in use's, or the Code screen's beside it.
    fn local_server(&self) -> Option<&Server> {
        if self.s.profile().is_remote { self.side.as_ref().map(|(_, s)| s) } else { Some(&self.server) }
    }

    /// The profile of [`Self::local_server`].
    fn local_profile(&self) -> Option<&ModelProfile> {
        let id = self.side.as_ref().map(|(id, _)| id);
        if self.s.profile().is_remote { self.s.profiles.iter().find(|p| Some(&p.id) == id) } else { Some(self.s.profile()) }
    }

    fn profile_of(&self, id: &str) -> Option<&ModelProfile> {
        self.s.profiles.iter().find(|p| p.id == id)
    }

    fn new_server(&self, p: &ModelProfile) -> Server {
        let server = Server::new(self.ctx.clone(), p.clone(), p.start_ctx(self.ctx_sel));
        if self.own_only {
            server.own_only();
        }
        server
    }

    // ------------------------------------------------------------ one local model at a time
    /// The local model to start: the one in use, or what the Code screen works with beside it.
    fn local_target(&self) -> Option<&ModelProfile> {
        if self.s.profile().is_remote {
            crate::code_models::local_of(&self.s).filter(|_| crate::code_models::wants_local(&self.s)).or_else(|| self.local_profile())
        } else {
            Some(self.s.profile())
        }
    }

    /// Another local model than `to` that runs: one LocalLM has, or one started some other way that a
    /// profile in the list names.
    fn other_running(&self, to: &ModelProfile) -> Option<String> {
        if let (Some(p), Some(s)) = (self.local_profile(), self.local_server())
            && p.id != to.id
            && s.info().status.running()
        {
            return Some(p.id.clone());
        }
        if self.own_only {
            return None;
        }
        let same = |p: &ModelProfile| p.port == to.port && p.is_glimmer() == to.is_glimmer();
        let gone = |p: &ModelProfile| self.leaving.iter().any(|s| s.profile().id == p.id);
        self.s.profiles.iter().find(|p| !p.is_remote && p.id != to.id && !same(p) && !gone(p) && server::server_pid(p).is_some()).map(|p| p.id.clone())
    }

    /// Starts the local model; when another runs, that one goes first. `Ok` also when it's only on
    /// its way.
    fn start_local(&mut self, client: Option<u64>) -> Result<(), String> {
        let Some(to) = self.local_target().cloned() else { return Err("no local model is set up".into()) };
        if self.swap.as_ref().is_some_and(|w| w.to == to.id) {
            return Ok(());
        }
        if let Some(from) = self.other_running(&to) {
            self.swap_to(client, &to.id, &from, false, false);
            return Ok(());
        }
        if !self.leaving.is_empty() {
            // (its start was taken back while the one before was still stopping)
            if let Some(s) = self.local_server() {
                s.hold("waiting for the other model to stop");
            }
            self.swap = Some(Swap { client, to: to.id, from: String::new(), pick: false, stage: Stage::Leaving(Instant::now()) });
            return Ok(());
        }
        let ctx = to.start_ctx(self.ctx_sel);
        self.local_server().map_or(Err("no local model is set up".into()), |s| s.start(ctx))
    }

    /// `to` comes in place of `from`, which runs. Asks first when somebody is using it, unless `force`.
    fn swap_to(&mut self, client: Option<u64>, to: &str, from: &str, pick: bool, force: bool) {
        let mut w = Swap { client, to: to.into(), from: from.into(), pick, stage: Stage::Leaving(Instant::now()) };
        if force {
            return self.swap_now(w);
        }
        let why = self.used_by(from);
        if !why.is_empty() {
            return self.ask_swap(w, why);
        }
        let Some(p) = self.profile_of(from).cloned() else { return };
        if self.local_target().is_some_and(|t| t.id == to)
            && let Some(s) = self.local_server().filter(|_| self.local_profile().is_some_and(|p| p.id == to))
        {
            s.hold(&format!("{} stops first", p.name));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(server::usage_of(&p));
            repaint.request_repaint();
        });
        w.stage = Stage::Check(rx);
        self.swap = Some(w);
    }

    /// Who LocalLM itself knows to be using the model `from` ("": nobody).
    fn used_by(&self, from: &str) -> &'static str {
        if self.s.profile().id == from && self.busy() {
            "It's answering in Chat."
        } else if self.agent.task() {
            "The coding agent is using it."
        } else if !self.share.active().is_empty() {
            "Another device is using it."
        } else {
            ""
        }
    }

    /// Nothing is stopped before the user says so. A message that waited for it goes back.
    fn ask_swap(&mut self, w: Swap, why: &str) {
        let name = |id: &str| self.profile_of(id).map(|p| p.name.clone()).unwrap_or_default();
        let (from, to) = (name(&w.from), name(&w.to));
        self.asked_pick = w.pick.then(|| w.to.clone());
        if self.local_profile().is_some_and(|p| p.id == w.to) {
            if let Some(s) = self.local_server().filter(|s| s.held()) {
                s.stop();
            }
            self.drop_pending(&format!("{from} is in use, so {to} wasn't started — message not sent"));
        }
        if self.share_start.take().is_some() {
            self.share.start_failed("Another model is in use on this computer.");
        }
        if let Some(client) = w.client {
            self.out.push((self.connected.contains(&client).then_some(client), Ev::AskSwitch { id: w.to, from, to, why: why.into() }));
        }
    }

    /// Stops `from` and shows `to` as the one that loads.
    fn swap_now(&mut self, mut w: Swap) {
        let (Some(to), Some(from)) = (self.profile_of(&w.to).cloned(), self.profile_of(&w.from).cloned()) else { return };
        let in_use = self.s.profile().id == from.id;
        if in_use {
            // what's on its way with it ends, as with Stop
            self.drop_pending("The model was changed — message not sent");
            if let Some(l) = &self.live {
                l.stream.cancel.store(true, Ordering::Relaxed);
            }
            self.cancel_compact();
        }
        self.share_start = self.share_start.filter(|_| !in_use);
        let side = self.side.as_ref().is_some_and(|(id, _)| *id == from.id);
        let old = if in_use {
            let new = self.new_server(&to);
            std::mem::replace(&mut self.server, new)
        } else if side {
            self.side.take().map(|(_, s)| s).unwrap_or_else(|| self.new_server(&from))
        } else {
            self.new_server(&from)
        };
        if in_use || w.pick || !self.s.profile().is_remote {
            if let Some(i) = self.s.profiles.iter().position(|p| p.id == to.id).filter(|i| *i != self.s.active_profile) {
                if !in_use {
                    self.server.set_profile(to.clone());
                }
                self.s.active_profile = i;
            }
            self.sync_side();
        } else if self.side.as_ref().is_none_or(|(id, _)| *id != to.id) {
            self.side = Some((to.id.clone(), self.new_server(&to)));
        }
        old.stop();
        self.leaving.push(old);
        if let Some(s) = self.local_server() {
            s.hold(&format!("{} stops first", from.name));
        }
        w.stage = Stage::Leaving(Instant::now());
        self.swap = Some(w);
        self.others = Others::default();
        self.toast(format!("{} stops, then {} starts.", from.name, to.name));
        self.save_settings();
    }

    fn pump_swap(&mut self) {
        self.leaving.retain(|s| s.info().status.running());
        let Some(mut w) = self.swap.take() else { return };
        let held = self.local_server().is_some_and(Server::held);
        match &w.stage {
            Stage::Check(rx) => match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => self.swap = Some(w),
                Ok(Some(u)) if u.busy => self.ask_swap(w, "Another program on this computer is using it."),
                // (the user stopped the start, or something came up meanwhile)
                _ if self.local_profile().is_some_and(|p| p.id == w.to) && !held => {}
                // (LocalLM's own use is looked at again: it may have begun after that answer)
                _ => match self.used_by(&w.from) {
                    "" => self.swap_now(w),
                    why => self.ask_swap(w, why),
                },
            },
            // taken back with Stop: the one before goes on stopping
            _ if !held => {}
            Stage::Leaving(since) => {
                if self.leaving.is_empty() {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let repaint = self.ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(server::settled_vram());
                        repaint.request_repaint();
                    });
                    w.stage = Stage::Settling(rx);
                } else if since.elapsed() > LEAVE_TIME {
                    if let Some(s) = self.local_server() {
                        s.stop();
                    }
                    self.toast_err("The other model didn't stop, so this one wasn't started.");
                    return;
                }
                self.swap = Some(w);
            }
            Stage::Settling(rx) => {
                if matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
                    self.swap = Some(w);
                    return;
                }
                self.last_activity = Instant::now();
                let ctx = self.local_profile().map_or(self.ctx_sel, |p| p.start_ctx(self.ctx_sel));
                // (what went wrong is told as any failed start is: `tick`)
                let _ = self.local_server().map(|s| s.start_held(ctx));
            }
        }
    }

    fn local_view(&self) -> Option<LocalView> {
        let id = if self.s.profile().is_remote { self.side.as_ref()?.0.clone() } else { self.s.profile().id.clone() };
        let name = self.s.profiles.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
        let info = self.local_server()?.info();
        Some(LocalView { id, name, status: info.status, n_ctx: info.n_ctx, note: info.note })
    }

    /// The profile at `idx` comes into use. The local model running now stays with the Code screen
    /// when that works with it, and comes back as it is when its own profile does.
    fn activate(&mut self, idx: usize) -> Result<(), String> {
        let to = self.s.profiles[idx].clone();
        let was = self.s.profile().clone();
        if !was.is_remote && self.server.info().status.running() {
            let shared = to.is_remote && crate::code_models::wants_local(&self.s) && [&self.s.code_plan_model, &self.s.code_build_model].contains(&&Some(was.id.clone()));
            if !shared {
                return Err("Stop the model before switching profile".into());
            }
            let new = self.new_server(&to);
            let server = std::mem::replace(&mut self.server, new);
            self.side = Some((was.id, server));
        } else if !to.is_remote && self.side.as_ref().is_some_and(|(id, _)| *id == to.id) {
            if let Some((_, server)) = self.side.take() {
                self.server = server;
            }
        } else if !to.is_remote && self.side.as_ref().is_some_and(|(_, s)| s.info().status.running()) {
            return Err("Stop the model the Code screen uses before switching to another on this computer".into());
        } else {
            self.server.set_profile(to);
        }
        self.s.active_profile = idx;
        self.sync_side();
        Ok(())
    }

    /// The profiles, keys and all, and the one in use: for an in-process client.
    pub fn profiles(&self) -> (Vec<ModelProfile>, usize) {
        (self.s.profiles.clone(), self.s.active_profile)
    }

    /// The models for the Code screen's Plan and Build (profile ids; `None`: the one in use).
    pub fn set_code_models(&mut self, plan: Option<String>, build: Option<String>) {
        (self.s.code_plan_model, self.s.code_build_model) = (plan, build);
        self.sync_side();
        self.save_settings();
    }

    /// What the Code screen's models come from (`code_models`), keys and all.
    pub fn code_settings(&self) -> Settings {
        Settings {
            profiles: self.s.profiles.clone(),
            active_profile: self.s.active_profile,
            code_plan_model: self.s.code_plan_model.clone(),
            code_build_model: self.s.code_build_model.clone(),
            ctx: crate::code_models::local_of(&self.s).map_or(self.ctx_sel, |p| p.start_ctx(self.ctx_sel)),
            auto_start: self.s.auto_start,
            ..Settings::default()
        }
    }

    /// Under test: the model server is stopped only by the pid of the process this core launched,
    /// never one found by its port or model file (`Server::own_only`).
    pub fn own_server_only(&mut self) {
        self.own_only = true;
        self.share.stand_in(None, None);
        self.server.own_only();
        if let Some((_, s)) = &self.side {
            s.own_only();
        }
    }

    /// The folders a tool was last opened in (the Tools menu), newest first.
    pub fn recent_projects(&self) -> Vec<String> {
        self.s.recent.clone()
    }

    /// A tool was opened in `dir`: it goes first among the recent projects, eight at most, as the
    /// egui app keeps them.
    pub fn remember_project(&mut self, dir: &str) {
        self.s.recent.retain(|r| r != dir);
        self.s.recent.insert(0, dir.to_string());
        self.s.recent.truncate(8);
        self.save_settings();
    }

    /// A recent project whose folder is gone.
    pub fn forget_project(&mut self, dir: &str) {
        let n = self.s.recent.len();
        self.s.recent.retain(|r| r != dir);
        if self.s.recent.len() != n {
            self.save_settings();
        }
    }

    /// The model profiles and the one in use, from an in-process client's Settings: the protocol
    /// doesn't carry profiles, which can hold API keys. While the local model runs, the profile in
    /// use may not change and another may not be chosen (Stop first, as the egui app has it).
    pub fn set_profiles(&mut self, profiles: Vec<ModelProfile>, active: usize) -> Result<(), String> {
        if profiles.is_empty() {
            return Err("Keep at least one model profile".into());
        }
        let active = active.min(profiles.len() - 1);
        let before = self.s.profile().clone();
        if !before.is_remote && self.server.info().status.running() && profiles[active] != before {
            return Err("Stop the model before changing the profile in use or choosing another".into());
        }
        if let Some((id, s)) = &self.side
            && s.info().status.running()
            && self.s.profiles.iter().find(|p| p.id == *id) != profiles.iter().find(|p| p.id == *id)
        {
            return Err("The Code screen's model on this computer is running. Stop it before changing its profile".into());
        }
        let had = self.s.profiles.iter().any(ModelProfile::is_glimmer);
        self.s.profiles = profiles;
        self.s.active_profile = active;
        // taken out by hand, it stays out
        self.s.glimmer_removed = !self.s.profiles.iter().any(ModelProfile::is_glimmer) && (had || self.s.glimmer_removed);
        crate::keys::settle(&mut self.s);
        if *self.s.profile() != before {
            self.server.set_profile(self.s.profile().clone());
        }
        self.sync_side();
        self.save_settings();
        Ok(())
    }

    /// Setup has put Glimmer in its folder: it joins the list, and is the one in use when there's no
    /// other model on this computer to start.
    pub fn glimmer_installed(&mut self) {
        let before = self.s.profile().clone();
        let at = self.s.active_profile;
        crate::setup::glimmer::installed(&mut self.s);
        if self.server.info().status.running() {
            self.s.active_profile = at;
        }
        crate::keys::settle(&mut self.s);
        if *self.s.profile() != before {
            self.server.set_profile(self.s.profile().clone());
        }
        self.sync_side();
        self.save_settings();
    }

    /// A client that shows artifacts gives its rule for the model here; replies get it while the
    /// `artifacts` setting is on (after the memory block, as the egui app had it).
    pub fn set_artifacts_rule(&mut self, rule: Option<String>) {
        self.artifacts_rule = rule;
    }

    /// The artifact rule for the next reply, if any.
    fn reply_rule(&self) -> Option<&str> {
        self.artifacts_rule.as_deref().filter(|_| self.s.artifacts)
    }

    /// Whether anything is kept of how this chat's last reply was asked for.
    pub fn asked_for(&self, chat_id: &str) -> bool {
        self.asked.contains_key(chat_id)
    }

    /// What a reply's system message gets besides the instructions: the memory block, then the
    /// artifact rule (a client's own, while its switch is on).
    fn reply_extra(&self) -> Option<String> {
        let extra: Vec<String> = memory::for_prompt(&self.s).into_iter().chain(self.reply_rule().map(String::from)).collect();
        (!extra.is_empty()).then(|| extra.join("\n\n"))
    }

    /// Tokens the artifact rule adds to every reply's request right now.
    fn rule_tokens(&self) -> u64 {
        self.reply_rule().map(memory::tokens).unwrap_or(0)
    }

    /// The speed the server reported for the reply streaming now, if it has said yet.
    pub fn live_speed(&self) -> Option<f64> {
        self.live.as_ref().and_then(|l| l.speed)
    }

    /// The chat a reply is streaming into right now.
    pub fn live_chat(&self) -> Option<&str> {
        self.live.as_ref().map(|l| l.chat_id.as_str())
    }

    /// The chat a send is waiting for (the model to load, or its attachments to be read).
    pub fn pending_chat(&self) -> Option<&str> {
        let queued = self.queued.as_ref().map(|(p, _)| p.chat_id.as_str());
        queued.or_else(|| self.loading.as_ref().map(|(p, _)| p.chat_id.as_str()))
    }

    /// The chat being compacted right now.
    pub fn compacting_chat(&self) -> Option<&str> {
        self.compacting.as_ref().map(|c| c.chat_id.as_str())
    }

    /// Like `Cmd::Send`, with attachments the client has loaded itself (a pasted picture, files
    /// read as they were added): for a client in the same process.
    pub fn send_with(&mut self, client: u64, chat_id: String, text: String, atts: Vec<Attachment>, edit: Option<usize>) {
        self.send(PendingSend { client, chat_id, text, files: vec![], atts, edit, keeps: false });
    }

    /// A message's attachments, whole (`Ev::Chat` leaves the pictures' data out).
    pub fn attachments(&self, chat_id: &str, idx: usize) -> Vec<Attachment> {
        self.idx(chat_id).and_then(|ci| self.chats[ci].messages.get(idx)).map(|m| m.attachments.clone()).unwrap_or_default()
    }

    // ------------------------------------------------------------ plumbing
    pub fn take_out(&mut self) -> Vec<(Option<u64>, Ev)> {
        std::mem::take(&mut self.out)
    }
    /// Why the settings couldn't be read, while the defaults are in use (`hello` tells it).
    pub fn load_error(&self) -> Option<&str> {
        self.s.load_error.as_deref()
    }
    /// True while text is streaming or attachments are loading, so the daemon loop should poll quickly.
    pub fn streaming(&self) -> bool {
        self.live.is_some() || self.loading.is_some()
    }
    fn idx(&self, id: &str) -> Option<usize> {
        self.chats.iter().position(|c| c.id == id)
    }
    /// Something is already headed for the model: a reply, a compaction, or a send in progress.
    fn busy(&self) -> bool {
        self.live.is_some() || self.compacting.is_some() || self.queued.is_some() || self.loading.is_some()
    }
    /// An answer to one client's command.
    fn note(&mut self, client: u64, t: impl Into<String>) {
        self.out.push((Some(client), Ev::Toast { text: t.into(), err: false }));
    }
    /// An error answering one client's command; everyone sees it if that client has gone.
    fn err(&mut self, client: u64, t: impl Into<String>) {
        let to = self.connected.contains(&client).then_some(client);
        self.out.push((to, Ev::Toast { text: t.into(), err: true }));
    }
    /// Something every client should know about.
    fn toast(&mut self, t: impl Into<String>) {
        self.out.push((None, Ev::Toast { text: t.into(), err: false }));
    }
    fn toast_err(&mut self, t: impl Into<String>) {
        self.out.push((None, Ev::Toast { text: t.into(), err: true }));
    }
    fn no_chat(&mut self, client: u64, id: &str) {
        self.out.push((Some(client), Ev::NoChat { id: id.to_string() }));
    }
    /// Hand a refused or dropped send back to its client so the text isn't lost.
    fn reject(&mut self, p: PendingSend, reason: impl Into<String>) {
        let reason = reason.into();
        self.forget_orphan(&p.chat_id);
        if self.connected.contains(&p.client) {
            let ev = Ev::SendRejected { chat_id: p.chat_id, text: p.text, files: p.files, attachments: p.atts, edit: p.edit, reason };
            self.out.push((Some(p.client), ev));
        } else {
            self.toast_err(reason);
        }
    }
    /// An empty chat kept only because a send was headed for it (`drop_fresh`): once that send is
    /// gone and no client has it as its new chat, nothing will ever use it.
    fn forget_orphan(&mut self, chat_id: &str) {
        let targeted = self.queued.as_ref().is_some_and(|(p, _)| p.chat_id == chat_id)
            || self.loading.as_ref().is_some_and(|(p, _)| p.chat_id == chat_id)
            || self.fresh.values().any(|f| f == chat_id)
            || self.temps.values().any(|f| f == chat_id);
        if let Some(ci) = self.idx(chat_id).filter(|&ci| self.chats[ci].messages.is_empty() && !targeted) {
            self.chats.remove(ci);
        }
    }
    /// Drop the queued send and any send whose attachments are loading.
    fn drop_pending(&mut self, reason: &str) {
        if let Some((p, _)) = self.queued.take() {
            self.reject(p, reason);
        }
        if let Some((p, _)) = self.loading.take() {
            self.reject(p, reason);
        }
    }
    fn chat_ev(&self, ci: usize) -> Ev {
        let mut c = self.chats[ci].clone();
        for m in &mut c.messages {
            strip(m);
        }
        Ev::Chat { chat: Box::new(c) }
    }
    /// Tell every client that this chat changed.
    fn changed(&mut self, ci: usize) {
        let ev = self.chat_ev(ci);
        self.out.push((None, ev));
        self.list_dirty = true;
    }
    /// The three saves say what went wrong; whether it worked, for a note that would say it did.
    fn save_chat(&mut self, ci: usize) -> bool {
        let r = self.chats[ci].save();
        self.saved(ci, r)
    }
    /// Save without bumping the chat's place in the list.
    fn save_keep_time(&mut self, ci: usize) -> bool {
        let r = self.chats[ci].save_keep_time();
        self.saved(ci, r)
    }
    fn saved(&mut self, ci: usize, r: Result<(), String>) -> bool {
        let id = &self.chats[ci].id;
        match r {
            Ok(()) => drop(self.unsaved.remove(id)),
            Err(e) => {
                self.unsaved.insert(id.clone());
                self.toast_err(e);
                return false;
            }
        }
        true
    }
    fn save_settings(&mut self) -> bool {
        let r = self.s.save();
        let ok = r.is_ok();
        if let Err(e) = r {
            self.toast_err(e);
        }
        ok
    }
    /// The chats whose changes aren't on disk (a save failed, and none worked since), by title.
    pub fn unsaved(&self) -> Vec<&str> {
        self.chats.iter().filter(|c| self.unsaved.contains(&c.id)).map(|c| c.title.as_str()).collect()
    }
    fn resort(&mut self) {
        self.chats.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated.total_cmp(&a.updated)));
    }
    fn n_ctx(&self) -> u64 {
        self.server.info().n_ctx.max(1)
    }
    fn cancel_compact(&mut self) {
        if let Some(c) = self.compacting.take() {
            c.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn state(&self) -> StateView {
        let info = self.server.info();
        let mut settings = serde_json::to_value(&self.s).unwrap_or(Value::Null);
        if let Some(o) = settings.as_object_mut() {
            o.remove("profiles");
        }
        StateView {
            version: env!("CARGO_PKG_VERSION").to_string(),
            status: info.status,
            n_ctx: info.n_ctx,
            ctx_sel: self.local_target().map_or(self.ctx_sel, |p| p.start_ctx(self.ctx_sel)),
            note: info.note.clone(),
            preset: self.local_target().filter(|p| p.is_glimmer()).map(|p| p.preset().key().to_string()),
            preset_now: self.local_server().map(|s| s.info().preset.to_string()).unwrap_or_default(),
            vram: info.vram,
            ram: info.ram,
            mtp: info.mtp,
            profile: self.s.profile().name.clone(),
            profiles: self.s.profiles.iter().map(|p| p.name.clone()).collect(),
            active_profile: self.s.active_profile,
            is_remote: self.s.profile().is_remote,
            local: self.local_view(),
            live_chat: self.live.as_ref().map(|l| l.chat_id.clone()),
            compacting: self.compacting.as_ref().map(|c| c.chat_id.clone()),
            queued: self.queued.is_some() || self.loading.is_some(),
            settings,
            share: self.share.view(),
            clients: self.connected.len(),
        }
    }

    fn chats_ev(&self) -> Ev {
        Ev::Chats {
            chats: self
                .chats
                .iter()
                .filter(|c| !c.messages.is_empty() && !c.temporary)
                .map(|c| ChatMeta {
                    id: c.id.clone(),
                    title: c.title.clone(),
                    pinned: c.pinned,
                    folder: c.folder.clone(),
                    updated: c.updated,
                    messages: c.messages.len(),
                })
                .collect(),
            folders: self.s.folders.clone(),
        }
    }

    /// A client attached: give it the whole picture.
    pub fn hello(&mut self, client: u64) {
        self.connected.insert(client);
        let st = self.state();
        self.out.push((Some(client), Ev::State(st)));
        let chats = self.chats_ev();
        self.out.push((Some(client), chats));
        if let Some(e) = self.s.load_error.clone() {
            self.out.push((Some(client), Ev::Toast { text: e, err: true }));
        }
    }

    /// A client detached.
    pub fn gone(&mut self, client: u64) {
        self.connected.remove(&client);
        self.drop_fresh(client, None);
        self.drop_temp(client, None);
    }

    /// The client left its temporary chat (unless it is `keep`): the chat goes, unsaved, and
    /// whatever was on its way in it stops.
    fn drop_temp(&mut self, client: u64, keep: Option<&str>) {
        let Some(id) = self.temps.get(&client).cloned() else { return };
        if keep == Some(id.as_str()) {
            return;
        }
        self.temps.remove(&client);
        if self.temps.values().any(|t| *t == id) {
            return;
        }
        self.asked.remove(&id);
        if self.live.as_ref().is_some_and(|l| l.chat_id == id) {
            if let Some(l) = self.live.take() {
                l.stream.cancel.store(true, Ordering::Relaxed);
            }
        }
        if self.compacting.as_ref().is_some_and(|c| c.chat_id == id) {
            self.cancel_compact();
        }
        if self.queued.as_ref().is_some_and(|(p, _)| p.chat_id == id) {
            let (p, _) = self.queued.take().unwrap();
            self.reject(p, "You left the temporary chat — message not sent");
        }
        if self.loading.as_ref().is_some_and(|(p, _)| p.chat_id == id) {
            let (p, _) = self.loading.take().unwrap();
            self.reject(p, "You left the temporary chat — message not sent");
        }
        if let Some(ci) = self.idx(&id).filter(|&ci| self.chats[ci].temporary) {
            self.chats.remove(ci);
        }
        self.list_dirty = true;
    }

    /// Forget the empty chat `NewChat` gave this client, unless it is `keep` or has been used.
    fn drop_fresh(&mut self, client: u64, keep: Option<&str>) {
        let Some(id) = self.fresh.get(&client).cloned() else { return };
        if keep == Some(id.as_str()) {
            return;
        }
        self.fresh.remove(&client);
        let targeted = self.queued.as_ref().is_some_and(|(p, _)| p.chat_id == id) || self.loading.as_ref().is_some_and(|(p, _)| p.chat_id == id);
        if let Some(ci) = self.idx(&id) {
            if self.chats[ci].messages.is_empty() && !targeted {
                self.chats.remove(ci);
            }
        }
    }

    // ------------------------------------------------------------ commands
    pub fn handle(&mut self, client: u64, cmd: Cmd) {
        // every command naming a chat that is gone gets `NoChat`, to that client only
        let named = match &cmd {
            Cmd::OpenChat { id } => Some(id),
            Cmd::Retry { chat_id, .. }
            | Cmd::Reply { chat_id }
            | Cmd::SwitchBranch { chat_id, .. }
            | Cmd::Compact { chat_id }
            | Cmd::Rename { chat_id, .. }
            | Cmd::Delete { chat_id }
            | Cmd::TogglePin { chat_id }
            | Cmd::MoveToFolder { chat_id, .. }
            | Cmd::SetInstructions { chat_id, .. }
            | Cmd::GenTitle { chat_id }
            | Cmd::Remember { chat_id, .. }
            | Cmd::Forget { chat_id, .. }
            | Cmd::Export { chat_id, .. }
            | Cmd::SaveChat { chat_id } => Some(chat_id),
            // `send` answers with `SendRejected` as well
            _ => None,
        };
        if let Some(id) = named {
            if self.idx(id).is_none() {
                let id = id.clone();
                self.no_chat(client, &id);
                return;
            }
        }
        match cmd {
            Cmd::OpenChat { id } => {
                self.drop_fresh(client, Some(&id));
                self.drop_temp(client, Some(&id));
                if let Some(ci) = self.idx(&id) {
                    let ev = self.chat_ev(ci);
                    self.out.push((Some(client), ev));
                }
            }
            Cmd::NewChat => {
                self.drop_temp(client, None);
                let reuse = self.fresh.get(&client).and_then(|id| self.idx(id)).filter(|&ci| self.chats[ci].messages.is_empty());
                let ci = match reuse {
                    Some(ci) => ci,
                    None => {
                        let c = Chat::default();
                        self.fresh.insert(client, c.id.clone());
                        self.chats.insert(0, c);
                        0
                    }
                };
                self.out.push((Some(client), Ev::Created { id: self.chats[ci].id.clone() }));
                let ev = self.chat_ev(ci);
                self.out.push((Some(client), ev));
            }
            Cmd::NewTempChat => {
                self.drop_fresh(client, None);
                self.drop_temp(client, None);
                let mut c = Chat::default();
                c.title = "Temporary chat".into();
                c.temporary = true;
                let id = c.id.clone();
                self.temps.insert(client, id.clone());
                self.chats.insert(0, c);
                self.out.push((Some(client), Ev::Created { id }));
                let ev = self.chat_ev(0);
                self.out.push((Some(client), ev));
            }
            Cmd::SaveChat { chat_id } => {
                if let Some(ci) = self.idx(&chat_id).filter(|&ci| self.chats[ci].temporary) {
                    if self.chats[ci].messages.is_empty() {
                        self.err(client, "Nothing to save yet");
                        return;
                    }
                    self.chats[ci].temporary = false;
                    match self.chats[ci].save() {
                        Ok(()) => {
                            self.temps.retain(|_, t| *t != chat_id);
                            self.changed(ci);
                            self.resort();
                            self.note(client, "Chat saved");
                        }
                        Err(e) => {
                            // not on disk: it stays temporary rather than pretend it's saved
                            self.chats[ci].temporary = true;
                            self.err(client, e);
                        }
                    }
                }
            }
            Cmd::Send { chat_id, text, files, edit } => self.send(PendingSend { client, chat_id, text, files, atts: vec![], edit, keeps: true }),
            Cmd::Stop => {
                self.drop_pending("Stopped — message not sent");
                if let Some(l) = &self.live {
                    l.stream.cancel.store(true, Ordering::Relaxed);
                }
                self.cancel_compact();
            }
            Cmd::Retry { chat_id, idx } => {
                if self.busy() {
                    self.err(client, "Busy — wait for the current reply");
                } else if self.server.info().status != Status::Ready {
                    self.err(client, "Start the model first");
                } else if self.idx(&chat_id).is_some_and(|ci| self.chats[ci].messages.get(idx).is_some_and(|m| m.role == "assistant")) {
                    self.request_reply_for(chat_id, Some(idx));
                }
            }
            Cmd::Reply { chat_id } => {
                if self.busy() {
                    self.err(client, "Busy — wait for the current reply");
                } else if self.server.info().status != Status::Ready {
                    self.err(client, "Start the model first");
                } else if self.idx(&chat_id).is_some_and(|ci| self.chats[ci].messages.last().is_some_and(|m| m.role == "user")) {
                    self.request_reply_for(chat_id, None);
                }
            }
            Cmd::SwitchBranch { chat_id, idx, target } => {
                if self.busy() {
                    self.err(client, "Busy — wait for the current reply");
                    return;
                }
                if let Some(ci) = self.idx(&chat_id) {
                    let rule = self.rule_tokens();
                    let c = &mut self.chats[ci];
                    c.switch_branch(idx, target);
                    c.ctx_tokens = estimate_chat_tokens(&self.s, c) + rule;
                    self.save_keep_time(ci);
                    self.changed(ci);
                }
            }
            Cmd::Compact { chat_id } => {
                if self.server.info().status != Status::Ready {
                    self.err(client, "Start the model first");
                } else if self.busy() {
                    self.err(client, "Busy — wait for the current reply");
                } else {
                    self.start_compact(&chat_id, false, client);
                }
            }
            Cmd::Rename { chat_id, title } => {
                let title = title.trim().to_string();
                if let Some(ci) = self.idx(&chat_id) {
                    if !title.is_empty() {
                        self.chats[ci].title = title;
                        self.save_keep_time(ci);
                        self.changed(ci);
                    }
                }
            }
            Cmd::Delete { chat_id } => {
                if let Some(ci) = self.idx(&chat_id) {
                    // the file first: a chat that can't be deleted stays, with all it's doing
                    if let Err(e) = self.chats[ci].delete() {
                        self.err(client, e);
                        return;
                    }
                    self.unsaved.remove(&chat_id);
                    if self.live.as_ref().is_some_and(|l| l.chat_id == chat_id) {
                        if let Some(l) = self.live.take() {
                            l.stream.cancel.store(true, Ordering::Relaxed);
                        }
                    }
                    if self.compacting.as_ref().is_some_and(|c| c.chat_id == chat_id) {
                        self.cancel_compact();
                    }
                    if self.queued.as_ref().is_some_and(|(p, _)| p.chat_id == chat_id) {
                        let (p, _) = self.queued.take().unwrap();
                        self.reject(p, "That chat was deleted — message not sent");
                    }
                    if self.loading.as_ref().is_some_and(|(p, _)| p.chat_id == chat_id) {
                        let (p, _) = self.loading.take().unwrap();
                        self.reject(p, "That chat was deleted — message not sent");
                    }
                    // looked up again: rejecting a send may already have dropped an empty chat
                    if let Some(ci) = self.idx(&chat_id) {
                        self.chats.remove(ci);
                    }
                    self.list_dirty = true;
                    self.note(client, "Chat deleted");
                }
            }
            Cmd::TogglePin { chat_id } => {
                if let Some(ci) = self.idx(&chat_id) {
                    self.chats[ci].pinned = !self.chats[ci].pinned;
                    let pinned = self.chats[ci].pinned;
                    let ok = self.save_keep_time(ci);
                    self.changed(ci);
                    self.resort();
                    if ok {
                        self.note(client, if pinned { "Chat pinned" } else { "Chat unpinned" });
                    }
                }
            }
            Cmd::MoveToFolder { chat_id, folder } => {
                if let Some(ci) = self.idx(&chat_id) {
                    if let Some(f) = &folder {
                        if !self.s.folders.contains(f) {
                            self.s.folders.push(f.clone());
                            self.save_settings();
                        }
                    }
                    self.chats[ci].folder = folder.clone();
                    let ok = self.save_keep_time(ci);
                    self.changed(ci);
                    if !ok {
                        return;
                    }
                    self.note(
                        client,
                        match folder {
                            Some(f) => format!("Moved to {f}"),
                            None => "Removed from folder".into(),
                        },
                    );
                }
            }
            Cmd::NewFolder { name } => {
                let name = name.trim().to_string();
                if !name.is_empty() && !self.s.folders.contains(&name) {
                    self.s.folders.push(name);
                    self.save_settings();
                    self.list_dirty = true;
                }
            }
            Cmd::DeleteFolder { name } => {
                self.s.folders.retain(|f| f != &name);
                self.s.collapsed_folders.retain(|f| f != &name);
                let mut ok = self.save_settings();
                for ci in 0..self.chats.len() {
                    if self.chats[ci].folder.as_deref() == Some(name.as_str()) {
                        self.chats[ci].folder = None;
                        ok &= self.save_keep_time(ci);
                    }
                }
                self.list_dirty = true;
                if ok {
                    self.note(client, "Folder deleted — chats moved out");
                }
            }
            Cmd::RenameFolder { name, to } => {
                let to = to.trim().to_string();
                if to.is_empty() || to == name {
                    return;
                }
                if self.s.folders.contains(&to) {
                    self.err(client, format!("There is already a folder named {to}"));
                    return;
                }
                for f in self.s.folders.iter_mut().chain(self.s.collapsed_folders.iter_mut()).filter(|f| **f == name) {
                    *f = to.clone();
                }
                self.save_settings();
                for ci in 0..self.chats.len() {
                    if self.chats[ci].folder.as_deref() == Some(name.as_str()) {
                        self.chats[ci].folder = Some(to.clone());
                        self.save_keep_time(ci);
                    }
                }
                self.list_dirty = true;
            }
            Cmd::SetInstructions { chat_id, text } => {
                if let Some(ci) = self.idx(&chat_id) {
                    self.chats[ci].system = text.trim().to_string();
                    let ok = self.save_keep_time(ci);
                    self.changed(ci);
                    if ok {
                        self.note(client, "Chat instructions saved");
                    }
                }
            }
            Cmd::GenTitle { chat_id } => {
                if self.server.info().status != Status::Ready {
                    self.err(client, "Start the model first");
                } else if let Some(ci) = self.idx(&chat_id) {
                    let c = &self.chats[ci];
                    let u = c.messages.iter().find(|m| m.role == "user").map(|m| m.content.clone()).unwrap_or_default();
                    let a = c.messages.iter().find(|m| m.role == "assistant").map(|m| m.content.clone()).unwrap_or_default();
                    if !u.is_empty() || !a.is_empty() {
                        self.note(client, "Generating title…");
                        let rx = api::generate_title(self.s.profile().clone(), chat_id, u, a, self.ctx.clone());
                        self.title_rx = Some((rx, Some(client)));
                    }
                }
            }
            Cmd::Export { chat_id, path, overwrite } => self.export(client, chat_id, path, overwrite),
            Cmd::StartModel => self.start_model(client),
            // a remote server isn't ours to stop: leave the reply and any waiting send alone
            Cmd::StopModel if self.s.profile().is_remote && self.side.is_some() => {
                if let Some(s) = self.local_server() {
                    s.stop();
                }
            }
            Cmd::StopModel if self.s.profile().is_remote => self.note(client, "This profile uses a remote server — nothing to stop"),
            Cmd::StopModel => {
                self.drop_pending("The model was stopped — message not sent");
                if let Some(l) = &self.live {
                    l.stream.cancel.store(true, Ordering::Relaxed);
                }
                self.cancel_compact();
                self.share_start = None;
                self.share.stopped_by_user();
                self.server.stop();
            }
            Cmd::SetCtx { ctx } => {
                if self.local_server().is_some_and(|s| s.info().status.running()) {
                    self.err(client, "Stop the model before changing the context size");
                } else if CTX_CHOICES.iter().any(|c| c.0 == ctx) {
                    self.ctx_sel = ctx;
                    self.s.ctx = ctx;
                    self.save_settings();
                }
            }
            Cmd::SelectProfile { idx } => {
                if idx < self.s.profiles.len() && idx != self.s.active_profile {
                    let to = self.s.profiles[idx].clone();
                    // the other one of this computer's: they change places
                    let runs = self.local_profile().filter(|p| p.id != to.id).map(|p| p.id.clone()).filter(|_| self.local_server().is_some_and(|s| s.info().status.running()));
                    if let Some(from) = runs.filter(|_| !to.is_remote) {
                        self.swap_to(Some(client), &to.id, &from, true, false);
                        return;
                    }
                    match self.activate(idx) {
                        Ok(()) => drop(self.save_settings()),
                        Err(e) => self.err(client, e),
                    }
                }
            }
            Cmd::SwitchModel { id } => {
                let Some(to) = self.profile_of(&id).filter(|p| !p.is_remote).cloned() else { return };
                let pick = self.asked_pick.take().is_some_and(|p| p == id);
                match self.other_running(&to) {
                    Some(from) => self.swap_to(Some(client), &id, &from, pick, true),
                    // (it stopped by itself meanwhile)
                    None => {
                        if let Some(idx) = self.s.profiles.iter().position(|p| p.id == id).filter(|i| *i != self.s.active_profile && (pick || !self.s.profile().is_remote)) {
                            if let Err(e) = self.activate(idx) {
                                return self.err(client, e);
                            }
                            self.save_settings();
                        }
                        self.start_model(client);
                    }
                }
            }
            Cmd::SetPreset { id, preset } => {
                let preset = crate::glimmer::Preset::parse(&preset);
                let runs = self.local_profile().is_some_and(|p| p.id == id) && self.local_server().is_some_and(|s| s.info().status.running());
                let Some(i) = self.s.profiles.iter().position(|p| p.id == id && p.is_glimmer()) else { return };
                if runs {
                    return self.err(client, "Stop the model before changing how it runs");
                }
                let p = &mut self.s.profiles[i];
                (p.preset, p.default_ctx) = (preset.key().into(), preset.ctx());
                let p = p.clone();
                if self.local_profile().is_some_and(|l| l.id == id)
                    && let Some(s) = self.local_server()
                {
                    s.set_profile(p);
                }
                self.save_settings();
            }
            Cmd::SetSetting { key, value } => {
                if !SETTABLE.contains(&key.as_str()) {
                    self.err(client, format!("Unknown setting: {key}"));
                    return;
                }
                let mut v = serde_json::to_value(&self.s).unwrap_or(Value::Null);
                v[key.as_str()] = value;
                match serde_json::from_value::<Settings>(v) {
                    Ok(mut s) => {
                        s.temperature = s.temperature.clamp(0.0, 2.0);
                        s.top_p = s.top_p.clamp(0.05, 1.0);
                        s.min_p = s.min_p.clamp(0.0, 1.0);
                        s.repeat_penalty = s.repeat_penalty.clamp(1.0, 2.0);
                        s.compact_at = s.compact_at.clamp(50, 95);
                        s.text_size = s.text_size.clamp(12.0, 19.0);
                        // not serialised: carry it over so later clients still hear about it
                        s.load_error = self.s.load_error.take();
                        // nor are the API keys
                        s.profiles = std::mem::take(&mut self.s.profiles);
                        s.keys_seen = std::mem::take(&mut self.s.keys_seen);
                        s.keep_file = self.s.keep_file;
                        self.s = s;
                        self.sync_side();
                        self.tell_share();
                        self.save_settings();
                    }
                    Err(e) => self.err(client, format!("Invalid value for {key}: {e}")),
                }
            }
            Cmd::GetLog => self.out.push((Some(client), Ev::Log { text: server::tail_log(400) })),
            Cmd::Shutdown { stop_model } => self.shutdown(stop_model),
            Cmd::Remember { chat_id, idx, fact } => self.remember(client, &chat_id, idx, &fact),
            Cmd::Forget { chat_id, idx, fact } => self.forget(client, &chat_id, idx, &fact),
            Cmd::SetMemory { text } => match memory::write(&memory::normalize(&text)) {
                Ok(()) => self.note(client, "Memory saved"),
                Err(e) => self.err(client, e),
            },
            Cmd::Search { query } => {
                let hits = search::find(&mut self.index, &self.chats, &query, 40)
                    .into_iter()
                    // a temporary chat is never found
                    .filter(|h| !self.chats[h.chat].temporary)
                    .map(|h| {
                        let c = &self.chats[h.chat];
                        FoundChat { id: c.id.clone(), title: c.title.clone(), idx: h.snip.msg, snippet: h.snip.text }
                    })
                    .collect();
                self.out.push((Some(client), Ev::Found { query, hits }));
            }
        }
    }

    /// "Remember this": the fact goes into the memory note, and onto the message so it shows there.
    fn remember(&mut self, client: u64, chat_id: &str, idx: usize, fact: &str) {
        let Some(ci) = self.idx(chat_id) else { return };
        match memory::add(fact) {
            Ok(memory::Added::New(f)) => {
                if let Some(m) = self.chats[ci].messages.get_mut(idx) {
                    m.remembered.push(f);
                    self.save_keep_time(ci);
                    self.changed(ci);
                }
                self.note(client, if self.s.memory { "Remembered" } else { "Remembered. Memory is off, so chats won't see it until you turn it on" });
            }
            Ok(memory::Added::Already) => self.note(client, "That's already in memory"),
            Err(e) => self.err(client, e),
        }
    }

    /// Undo of "Remember this".
    fn forget(&mut self, client: u64, chat_id: &str, idx: usize, fact: &str) {
        let Some(ci) = self.idx(chat_id) else { return };
        let r = memory::remove(fact);
        if r.is_ok() {
            if let Some(m) = self.chats[ci].messages.get_mut(idx) {
                m.remembered.retain(|f| f != fact);
                self.save_keep_time(ci);
                self.changed(ci);
            }
        }
        match r {
            Ok(true) => self.note(client, "Removed from memory"),
            Ok(false) => self.note(client, "That fact had already been changed or removed in memory"),
            Err(e) => self.err(client, e),
        }
    }

    /// Stop everything in flight, save what there is, and tell clients goodbye. Also used when
    /// the daemon is signalled (SIGTERM / SIGINT / SIGHUP).
    pub fn shutdown(&mut self, stop_model: bool) {
        if self.quit {
            return;
        }
        self.share.shut();
        self.drop_pending("The daemon is shutting down — message not sent");
        self.cancel_compact();
        if let Some(l) = &self.live {
            l.stream.cancel.store(true, Ordering::Relaxed);
        }
        // take in whatever has streamed so far (this finishes normally if `Done` already arrived)
        self.pump();
        if let Some(live) = self.live.take() {
            if let Some(ci) = self.idx(&live.chat_id) {
                let rule = self.rule_tokens();
                let chat = &mut self.chats[ci];
                if let Some(m) = chat.messages.last_mut().filter(|m| m.role == "assistant") {
                    m.stopped = true;
                    if !m.reasoning.is_empty() {
                        let end = live.t_answer.unwrap_or_else(Instant::now);
                        m.think_secs = Some((end - live.t0).as_secs_f64());
                    }
                }
                chat.ctx_tokens = estimate_chat_tokens(&self.s, chat) + rule;
                self.save_chat(ci);
                self.changed(ci);
            }
        }
        // what a full disk or the like kept from being saved, once more
        for ci in 0..self.chats.len() {
            if self.unsaved.contains(&self.chats[ci].id) {
                self.save_keep_time(ci);
            }
        }
        // whatever the last status said: a model launched a moment ago may not show as running yet
        // (a no-op when nothing runs, or for a remote profile)
        if stop_model {
            self.server.stop();
            if let Some((_, s)) = &self.side {
                s.stop();
            }
            self.stopping_model = self.local_server().is_some() || !self.leaving.is_empty();
        }
        self.save_settings();
        self.out.push((None, Ev::Bye));
        self.quit = true;
    }

    /// After `shutdown(true)`: give the model server time to exit before the daemon does, so the
    /// status poll's SIGKILL (10 s after the SIGINT) still happens if it ignores the SIGINT.
    pub fn wait_model_gone(&self) {
        let t0 = Instant::now();
        while self.stopping_model && t0.elapsed() < Duration::from_secs(14) && self.local_server().into_iter().chain(&self.leaving).any(|s| s.info().status.running()) {
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn export(&mut self, client: u64, chat_id: String, path: String, overwrite: bool) {
        let Some(ci) = self.idx(&chat_id) else { return };
        let p = Path::new(&path);
        // the daemon's working directory is wherever it happened to be started from
        if !p.is_absolute() {
            self.err(client, format!("Export failed: {path} is not an absolute path"));
            return;
        }
        if !overwrite && p.symlink_metadata().is_ok() {
            self.out.push((Some(client), Ev::ExportExists { chat_id, path }));
            return;
        }
        let c = &self.chats[ci];
        let mut md = format!("# {}\n\n", c.title);
        for m in &c.messages {
            md.push_str(&format!("## {}\n\n", if m.role == "user" { "You" } else { m.by() }));
            for a in &m.attachments {
                md.push_str(&format!("*Attached: {}*\n\n", a.name));
            }
            md.push_str(&m.content);
            md.push_str("\n\n");
        }
        match std::fs::write(p, md) {
            Ok(()) => self.note(client, format!("Exported to {path}")),
            Err(e) => self.err(client, format!("Export failed: {e}")),
        }
    }

    fn start_model(&mut self, client: u64) {
        // (running, unless the Code screen wants another one than the one that does)
        let want = self.local_target().map(|p| p.id.clone());
        let there = self.local_profile().map(|p| p.id.clone());
        if self.local_server().is_none_or(|s| s.info().status.running()) && want == there {
            return;
        }
        let started = self.start_local(Some(client));
        self.s.ctx = self.ctx_sel;
        self.save_settings();
        self.last_activity = Instant::now();
        match started {
            Ok(()) => {}
            Err(e) if already_starting(&e) => {}
            Err(e) => self.err(client, e),
        }
    }

    // ------------------------------------------------------------ sending
    fn edit_ok(&self, ci: usize, edit: Option<usize>) -> bool {
        edit.is_none_or(|ei| self.chats[ci].messages.get(ei).is_some_and(|m| m.role == "user"))
    }

    fn send(&mut self, mut p: PendingSend) {
        if self.queued.is_some() {
            self.reject(p, "Another message is already waiting for the model — this one wasn't sent");
            return;
        }
        if self.busy() {
            self.reject(p, "Busy — wait for the current reply");
            return;
        }
        let Some(ci) = self.idx(&p.chat_id) else {
            let (client, id) = (p.client, p.chat_id.clone());
            self.reject(p, "That chat no longer exists");
            self.no_chat(client, &id);
            return;
        };
        p.text = p.text.trim().to_string();
        if p.text.is_empty() && p.files.is_empty() && p.atts.is_empty() {
            return;
        }
        if !self.edit_ok(ci, p.edit) {
            self.reject(p, "The message being edited has changed — edit not sent");
            return;
        }
        let st = self.server.info().status;
        if st != Status::Ready {
            if !self.s.profile().is_remote && self.s.auto_start && matches!(st, Status::Stopped | Status::Crashed) {
                self.s.ctx = self.ctx_sel;
                self.save_settings();
                let r = self.start_local(Some(p.client));
                match r {
                    Err(e) if !already_starting(&e) => self.reject(p, e),
                    _ => {
                        self.last_activity = Instant::now();
                        let client = p.client;
                        self.queued = Some((p, Instant::now()));
                        self.note(client, "Starting model — will send when ready…");
                    }
                }
            } else if st == Status::Loading && self.s.auto_start {
                let client = p.client;
                self.queued = Some((p, Instant::now()));
                self.note(client, "Model is loading — will send when ready…");
            } else {
                self.reject(p, "Start the model first");
            }
            return;
        }
        if p.files.is_empty() {
            self.commit(p, vec![]);
            return;
        }
        // reading a big PDF or resizing an image takes a while: not on the loop every client shares
        let files = p.files.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let r = files.iter().map(|f| store::attachment_from_path(Path::new(f))).collect::<Result<Vec<_>, _>>();
            let _ = tx.send(r);
        });
        self.loading = Some((p, rx));
    }

    /// Put the message into the chat (attachments already loaded) and ask for the reply.
    fn commit(&mut self, mut p: PendingSend, loaded: Vec<Attachment>) {
        let Some(ci) = self.idx(&p.chat_id) else {
            let (client, id) = (p.client, p.chat_id.clone());
            self.reject(p, "That chat no longer exists");
            self.no_chat(client, &id);
            return;
        };
        if !self.edit_ok(ci, p.edit) {
            self.reject(p, "The message being edited has changed — edit not sent");
            return;
        }
        if self.server.info().status != Status::Ready {
            self.reject(p, "The model stopped — message not sent");
            return;
        }
        let mut atts = std::mem::take(&mut p.atts);
        atts.extend(loaded);
        let PendingSend { client, chat_id, text, edit, keeps, .. } = p;
        self.last_activity = Instant::now();
        let est_add: u64 = text.len() as u64 / 3 + atts.iter().map(|a| a.approx_tokens()).sum::<u64>() + self.rule_tokens();
        {
            let c = &mut self.chats[ci];
            match edit {
                Some(ei) => {
                    if atts.is_empty() && keeps {
                        atts = c.messages[ei].attachments.clone();
                    }
                    c.branch_at(ei, Message::user(text, atts));
                }
                None => {
                    if c.messages.is_empty() {
                        let first = if text.is_empty() { atts[0].name.clone() } else { text.clone() };
                        let first = first.lines().next().unwrap_or("").to_string();
                        c.title = if first.chars().count() > 48 {
                            format!("{}…", first.chars().take(48).collect::<String>().trim_end())
                        } else {
                            first
                        };
                    }
                    c.messages.push(Message::user(text, atts));
                }
            }
        }
        // on disk before anything else can go wrong (shutdown, crash, a hung reply)
        self.save_chat(ci);
        let mut est = self.chats[ci].ctx_tokens + est_add;
        if edit.is_some() {
            // (the size was with the messages the edit put aside)
            est = est.min(estimate_chat_tokens(&self.s, &self.chats[ci]) + self.rule_tokens());
        }
        let limit = self.n_ctx() * self.s.compact_at as u64 / 100;
        if self.s.auto_compact && est > limit && self.chats[ci].messages.len() > 2 {
            self.changed(ci);
            self.start_compact(&chat_id, true, client);
        } else {
            self.request_reply_for(chat_id, None);
        }
    }

    /// Start streaming an assistant reply. `branch_at_idx` replaces that message with a new version
    /// (the old one is kept as a sibling) instead of appending.
    fn request_reply_for(&mut self, chat_id: String, branch_at_idx: Option<usize>) {
        let Some(ci) = self.idx(&chat_id) else { return };
        let sampling = Sampling::from_settings(&self.s);
        let profile = self.s.profile().clone();
        let blank = Message { role: "assistant".into(), model: profile.name.clone(), ..Default::default() };
        match branch_at_idx {
            Some(i) => self.chats[ci].branch_at(i, blank),
            None => self.chats[ci].messages.push(blank),
        }
        // a chat's first reply: nothing has been counted yet, so the meter shows the estimate
        if self.chats[ci].ctx_tokens == 0 {
            self.chats[ci].ctx_tokens = estimate_chat_tokens(&self.s, &self.chats[ci]) + self.rule_tokens();
        }
        let n = self.chats[ci].messages.len();
        let start = self.chats[ci].compact.as_ref().map(|c| c.upto).unwrap_or(0).min(n - 1);
        let msgs = api::api_messages(&self.s, &self.chats[ci], &self.chats[ci].messages[start..n - 1], self.reply_extra().as_deref());
        self.asked.retain(|id, _| self.chats.iter().any(|c| c.id == *id));
        self.asked.insert(chat_id.clone(), api::Asked::new(&profile, &self.chats[ci], &msgs, &sampling));
        // (Think is off, but Glimmer can't leave thinking altogether: its scrap isn't shown)
        let hushed = (profile.is_glimmer() && !sampling.thinking).then(String::new);
        let stream = api::stream_reply(profile, msgs, sampling, self.ctx.clone());
        self.live = Some(Live { chat_id, stream, hushed, t0: Instant::now(), t_answer: None, usage: None, speed: None });
        self.changed(ci);
    }

    fn pump(&mut self) {
        let Some(live) = self.live.as_mut() else { return };
        let mut done: Option<Result<(), String>> = None;
        let mut reasoning = String::new();
        let mut content = String::new();
        loop {
            let ev = match live.stream.rx.try_recv() {
                Ok(ev) => ev,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                // the stream thread is gone without saying `Done` (it panicked)
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    done.get_or_insert(Err("the reply stream ended unexpectedly".to_string()));
                    break;
                }
            };
            match ev {
                Event::Reasoning(r) => reasoning.push_str(&r),
                Event::Content(c) => {
                    if live.t_answer.is_none() {
                        live.t_answer = Some(Instant::now());
                    }
                    content.push_str(&c);
                }
                Event::Usage { prompt, completion } => live.usage = Some((prompt, completion)),
                Event::Speed(s) => live.speed = Some(s),
                Event::Done(r) => done = Some(r),
            }
        }
        if let Some(h) = &mut live.hushed {
            h.push_str(&std::mem::take(&mut reasoning));
        }
        let id = live.chat_id.clone();
        let Some(ci) = self.idx(&id) else {
            if let Some(l) = self.live.take() {
                l.stream.cancel.store(true, Ordering::Relaxed);
            }
            return;
        };
        if !reasoning.is_empty() || !content.is_empty() {
            if let Some(m) = self.chats[ci].messages.last_mut().filter(|m| m.role == "assistant") {
                m.reasoning.push_str(&reasoning);
                m.content.push_str(&content);
            }
            self.out.push((None, Ev::Delta { chat_id: id.clone(), reasoning, content }));
        }
        let Some(r) = done else { return };
        self.last_activity = Instant::now();
        let live = self.live.take().unwrap();
        let cancelled = live.stream.cancel.load(Ordering::Relaxed);
        let rule = self.rule_tokens();
        let mut auto_title = None;
        let mut notify = None;
        {
            let chat = &mut self.chats[ci];
            if let Some(m) = chat.messages.last_mut() {
                if cancelled {
                    m.stopped = true;
                }
                if let Err(e) = &r {
                    m.error = Some(e.clone());
                }
                // the thought is all there is: better than an empty reply
                if let Some(h) = live.hushed.filter(|h| !cancelled && !h.trim().is_empty() && m.content.trim().is_empty()) {
                    m.reasoning = h;
                    m.error.get_or_insert_with(|| ONLY_THOUGHT.into());
                }
                if !m.reasoning.is_empty() {
                    let end = live.t_answer.unwrap_or_else(Instant::now);
                    m.think_secs = Some((end - live.t0).as_secs_f64());
                }
                m.tps = live.speed;
                if !cancelled && r.is_ok() && !m.content.is_empty() {
                    notify = Some((chat.title.clone(), m.content.clone()));
                }
            }
            chat.ctx_tokens = match live.usage {
                Some((p, c)) => p + c,
                None => estimate_chat_tokens(&self.s, chat) + rule,
            };
            if self.s.auto_title && !cancelled && r.is_ok() && chat.messages.len() == 2 && !chat.messages[1].content.is_empty() {
                auto_title = Some((chat.id.clone(), chat.messages[0].content.clone(), chat.messages[1].content.clone()));
            }
        }
        self.save_chat(ci);
        self.changed(ci);
        self.resort();
        if let Some((cid, u, a)) = auto_title {
            self.title_rx = Some((api::generate_title(self.s.profile().clone(), cid, u, a, self.ctx.clone()), None));
        }
        // nobody is attached to see it finish: say so on the desktop, if there is one
        if self.s.notify_done && self.connected.is_empty() {
            if let Some((title, reply)) = notify {
                notify_desktop(&format!("Reply ready — {title}"), &reply);
            }
        }
    }

    fn start_compact(&mut self, chat_id: &str, then_reply: bool, client: u64) {
        let Some(ci) = self.idx(chat_id) else { return };
        if self.live.is_some() || self.compacting.is_some() || self.chats[ci].messages.len() < 2 {
            return;
        }
        let chat = &self.chats[ci];
        let upto = chat.messages.len() - if then_reply { 1 } else { 0 };
        let start = chat.compact.as_ref().map(|c| c.upto).unwrap_or(0).min(upto);
        // asked for as the last reply was, for the server's prompt cache (the prompt keeps the memory
        // note out of the summary)
        let ask = api::summary_ask(&self.s, chat, &chat.messages[start..upto], self.reply_extra().as_deref(), self.asked.get(chat_id));
        let cancel = Arc::new(AtomicBool::new(false));
        let rx = api::compact(self.s.profile().clone(), ask, cancel.clone(), self.ctx.clone());
        self.compacting = Some(Compacting { chat_id: chat_id.to_string(), upto, then_reply, client, rx, cancel });
    }

    fn pump_compact(&mut self) {
        let Some(c) = &self.compacting else { return };
        let r = match c.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the request was dropped".to_string()),
        };
        let c = self.compacting.take().unwrap();
        self.last_activity = Instant::now();
        match r {
            Ok((summary, toks)) => {
                if let Some(ci) = self.idx(&c.chat_id) {
                    let chat = &mut self.chats[ci];
                    chat.compact = Some(Compact { upto: c.upto, summary });
                    chat.ctx_tokens = toks + 500;
                    self.save_chat(ci);
                    self.changed(ci);
                }
                self.note(c.client, "Conversation compacted");
                if c.then_reply {
                    self.request_reply_for(c.chat_id, None);
                }
            }
            // stopped on purpose: no toast, and no reply either
            Err(e) if e == api::CANCELLED => {}
            Err(e) => {
                self.err(c.client, format!("Compact failed: {e}"));
                // the message that triggered it is already in the chat: answer it anyway
                if c.then_reply {
                    self.request_reply_for(c.chat_id, None);
                }
            }
        }
    }

    // ------------------------------------------------------------ periodic work
    pub fn tick(&mut self) {
        self.pump();
        self.pump_compact();

        if let Some((rx, _)) = &self.title_rx {
            if let Ok((cid, res)) = rx.try_recv() {
                let (_, asker) = self.title_rx.take().unwrap();
                match res {
                    Ok(title) => {
                        if let Some(ci) = self.idx(&cid) {
                            self.chats[ci].title = title;
                            self.save_keep_time(ci);
                            self.changed(ci);
                        }
                    }
                    Err(e) => match asker {
                        Some(client) => self.err(client, format!("Title failed: {e}")),
                        None => self.toast_err(format!("Title failed: {e}")),
                    },
                }
            }
        }

        // attachments read: put the message in
        if let Some((_, rx)) = &self.loading {
            let r = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err("couldn't read the attachments".to_string())),
            };
            if let Some(r) = r {
                let (p, _) = self.loading.take().unwrap();
                match r {
                    Ok(atts) => self.commit(p, atts),
                    Err(e) => self.reject(p, e),
                }
            }
        }

        // send the queued message once the auto-started model is ready
        if let Some((_, at)) = &self.queued {
            let waited = at.elapsed();
            match self.server.info().status {
                Status::Ready => {
                    let (p, _) = self.queued.take().unwrap();
                    self.send(p);
                }
                // Loading lasts as long as the launched process is alive, so Stopped/Crashed means
                // it died — once the poll has had time to see the launch at all
                Status::Stopped | Status::Crashed if waited > START_GRACE => {
                    let (p, _) = self.queued.take().unwrap();
                    let note = self.server.info().note;
                    let why = if note.is_empty() { "The model didn't start — message not sent (see the log)".into() } else { note };
                    self.reject(p, why);
                }
                _ => {}
            }
        }

        self.pump_swap();
        let said: Vec<String> = [Some(&self.server), self.side.as_ref().map(|(_, s)| s)].into_iter().flatten().flat_map(Server::take_said).collect();
        for t in said {
            self.toast(t);
        }
        self.tell_share();
        self.start_for_share();

        // the idle time counts from when the model is ready, however long it took to load
        let ready = self.local_server().is_some_and(|s| s.info().status == Status::Ready);
        // (kept apart from `last_state`, which can have it ready first: the server changes meanwhile)
        if ready && !self.was_ready {
            self.last_activity = Instant::now();
            self.agent.ready();
        }
        self.was_ready = ready;
        // unload the local model after the idle timeout, unless an external agent is using it or it
        // was started some other way (it may be serving other clients)
        let limit = self.idle_minute * self.s.idle_unload_mins;
        if self.s.idle_unload_mins > 0 && ready {
            if let Some(p) = self.local_profile().cloned() {
                self.others.ask_now_and_then(&p, self.idle_minute);
            }
            // a device's last request, and other programs' on this computer, count as the app's own do
            for used in [self.share.last_used(), self.others.last_used()].into_iter().flatten() {
                self.last_activity = self.last_activity.max(used);
            }
        } else {
            self.others = Others::default();
        }
        if self.s.idle_unload_mins > 0
            && !self.busy()
            && ready
            && self.last_activity.elapsed() >= limit
            && self.agent.idle_for(limit)
        {
            let external = !self.local_server().is_some_and(Server::started_by_panel)
                || hermes_in_use()
                || !opencode_pids().is_empty()
                || !dsh_pids().is_empty()
                || !aider_pids().is_empty();
            if external {
                self.last_activity = Instant::now();
            } else if !self.others.sure_idle(self.local_profile().cloned().as_ref()) {
                // asked just now: the next look has the answer
            } else if self.share.unload(limit, || {
                self.agent.unload(limit, || {
                    if let Some(s) = self.local_server() {
                        s.stop();
                    }
                })
            }) {
                self.last_activity = Instant::now();
                self.toast(format!("Model unloaded after {} min idle", self.s.idle_unload_mins));
            }
        }

        if std::mem::take(&mut self.list_dirty) {
            let ev = self.chats_ev();
            self.out.push((None, ev));
        }
        let st = self.state();
        if self.last_state.as_ref() != Some(&st) {
            if st.status == Status::Crashed && self.last_state.as_ref().is_some_and(|l| l.status != Status::Crashed) {
                let why = if st.note.is_empty() { "The model stopped unexpectedly — see the log" } else { &st.note };
                self.toast_err(why);
            }
            self.last_state = Some(st.clone());
            self.out.push((None, Ev::State(st)));
        }
    }
}

#[cfg(test)]
mod audit_data {
    use super::*;
    use crate::platform::user::real_home;
    use serde_json::json;

    /// `panel-state.json` that can't be read right now (permissions, an I/O error) must not be
    /// replaced by the defaults: `Settings::load` can't back it up (the backup reads it too), and
    /// the core saves its settings on shutdown whatever happened, so the user's profiles (and
    /// their API keys) are gone.
    #[test]
    fn unreadable_settings_are_not_saved_over() {
        let home = std::env::var("HOME").unwrap_or_default();
        assert!(!home.is_empty() && !real_home().is_some_and(|h| h.trim_end_matches('/') == home.trim_end_matches('/')), "run under a fake HOME");
        std::fs::create_dir_all(store::root()).unwrap();
        let path = store::root().join("panel-state.json");
        let mine = r#"{"profiles":[{"name":"My remote","is_remote":true,"base_url":"https://example.invalid/v1","api_key":"sk-secret","model":"m"}],"system":"be brief"}"#;
        std::fs::write(&path, mine).unwrap();
        crate::platform::fs::set_mode(&path, 0o000).unwrap();
        let mut core = Core::with(Settings::load(), Repaint::default());
        core.own_server_only();
        assert!(core.s.load_error.is_some());
        // a setting changed makes new settings out of these: they stay unsaved too
        core.handle(1, Cmd::SetSetting { key: "system".into(), value: json!("x") });
        core.shutdown(false);
        crate::platform::fs::set_mode(&path, 0o600).unwrap();
        let now = std::fs::read_to_string(&path).unwrap();
        let backups: Vec<_> = std::fs::read_dir(store::root()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("corrupt")).collect();
        let _ = std::fs::remove_file(&path);
        assert!(now.contains("sk-secret") || !backups.is_empty(), "the user's settings were replaced by the defaults and no copy was kept:\n{}", &now[..now.len().min(200)]);
    }
}

#[cfg(test)]
mod saves {
    use super::*;
    use crate::platform::fs::set_mode;

    fn one(id: &str) -> Chat {
        let c = Chat { id: id.into(), title: "Before".into(), messages: vec![Message::user("hello".into(), vec![]), Message { role: "assistant".into(), content: "hi".into(), ..Default::default() }], ..Default::default() };
        c.save_keep_time().unwrap();
        c
    }

    /// A chat whose save failed once (a full disk, a folder that couldn't be written) is written
    /// again before the app quits.
    #[test]
    fn a_failed_chat_save_is_tried_again_at_quit() {
        let _alone = crate::keys::TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let c = one("audit-failed-save");
        let mut core = Core::with(Settings::default(), Repaint::default());
        core.own_server_only();
        core.connected.insert(1);
        set_mode(&store::chat_dir(), 0o500).unwrap();
        core.handle(1, Cmd::Rename { chat_id: c.id.clone(), title: "After".into() });
        set_mode(&store::chat_dir(), 0o700).unwrap();
        assert_eq!(core.unsaved(), ["After"]);
        core.shutdown(false);
        assert!(core.unsaved().is_empty());
        let t = std::fs::read_to_string(c.path()).unwrap();
        c.delete().unwrap();
        assert!(t.contains("After"), "the file still says: {}", &t[..90]);
    }

    /// "Saved", "pinned", "deleted": only when it is.
    #[test]
    fn nothing_is_said_to_be_done_that_isnt() {
        let _alone = crate::keys::TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let c = one("failed-notes");
        let mut core = Core::with(Settings::default(), Repaint::default());
        core.own_server_only();
        core.connected.insert(1);
        let id = || c.id.clone();
        let cmds = || [Cmd::SetInstructions { chat_id: id(), text: "x".into() }, Cmd::TogglePin { chat_id: id() }, Cmd::MoveToFolder { chat_id: id(), folder: None }];
        let mut said = |cmd| {
            core.handle(1, cmd);
            core.take_out().into_iter().filter_map(|(_, e)| if let Ev::Toast { err, .. } = e { Some(err) } else { None }).collect::<Vec<_>>()
        };
        set_mode(&store::chat_dir(), 0o500).unwrap();
        let failed: Vec<_> = cmds().into_iter().map(&mut said).collect();
        set_mode(&store::chat_dir(), 0o700).unwrap();
        let worked: Vec<_> = cmds().into_iter().map(&mut said).collect();
        c.delete().unwrap();
        assert_eq!((failed, worked), (vec![vec![true]; 3], vec![vec![false]; 3]));
    }

    /// Deleting a chat that can't be deleted says so.
    #[test]
    fn a_chat_that_wasnt_deleted_is_not_said_to_be() {
        let _alone = crate::keys::TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let c = one("audit-failed-delete");
        let mut core = Core::with(Settings::default(), Repaint::default());
        core.own_server_only();
        core.connected.insert(1);
        set_mode(&store::chat_dir(), 0o500).unwrap();
        core.handle(1, Cmd::Delete { chat_id: c.id.clone() });
        set_mode(&store::chat_dir(), 0o700).unwrap();
        let toasts = |core: &mut Core| -> Vec<(String, bool)> { core.take_out().into_iter().filter_map(|(_, e)| if let Ev::Toast { text, err } = e { Some((text, err)) } else { None }).collect() };
        // it's there still, on disk and in the list, and the reason is said
        assert!(c.path().exists() && core.idx(&c.id).is_some());
        let said = toasts(&mut core);
        assert!(said.len() == 1 && said[0].1 && said[0].0.contains("Couldn't delete"), "{said:?}");
        core.handle(1, Cmd::Delete { chat_id: c.id.clone() });
        assert!(!c.path().exists() && core.idx(&c.id).is_none());
        assert_eq!(toasts(&mut core), [("Chat deleted".to_string(), false)]);
    }
}
