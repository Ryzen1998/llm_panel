//! Setup as one: LocalLM itself, the models chosen, the coding agent and OpenCode, one after the other.
//!
//! - **The choice** ([`Choice`]) is kept in [`FILE`] until all of it is here, so an install that was
//!   stopped, or whose window was closed, is offered again as it was ([`unfinished`]).
//! - **This computer** ([`Look`]) says what's here, what can't be had and why, and what only an
//!   administrator can install ([`Look::missing`], [`Look::command`]). Nothing here uses `sudo`.
//! - **The run** ([`run`]): a part that fails is told of ([`Ev::Ended`]) and the next one goes on;
//!   Cancel stops them all. Each part knows by itself what's done already (`setup.rs`, `glimmer`, `agent`).
use super::{CANCELLED, SetupEvent, agent, glimmer, is_blackwell};
use crate::platform;
use crate::repaint::Repaint;
use crate::server;
use crate::store::{ModelProfile, Settings, root};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};

pub const FILE: &str = ".setup.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// LocalLM's programs, its command and its place in the app menu.
    Own,
    Qwen,
    Glimmer,
    Agent,
    OpenCode,
}

impl Part {
    /// In the order they're installed. The agent comes after the models: its Node.js can be installed
    /// while they download.
    pub const ALL: [Part; 5] = [Part::Own, Part::Qwen, Part::Glimmer, Part::Agent, Part::OpenCode];

    pub fn key(self) -> &'static str {
        match self {
            Part::Own => "own",
            Part::Qwen => "qwen",
            Part::Glimmer => "glimmer",
            Part::Agent => "agent",
            Part::OpenCode => "opencode",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Part::Own => "LocalLM in your app menu",
            Part::Qwen => "Qwen4 35B",
            Part::Glimmer => "Muse Glimmer 1.5 30B",
            Part::Agent => "Coding agent",
            Part::OpenCode => "OpenCode",
        }
    }

    pub fn what(self) -> &'static str {
        match self {
            Part::Own => "Its programs and the command locallm.",
            Part::Qwen => "Chats, writes code, reads pictures. Nothing to prepare. Needs an RTX 50 card.",
            Part::Glimmer => "Does the same on an engine of its own, built on this computer. Needs a 16 GB card, the CUDA toolkit and a compiler.",
            Part::Agent => "DeepSeek Harness, for the Code screen. Works with either model. Needs Node.js.",
            Part::OpenCode => "Another coding agent, in the terminal. LocalLM doesn't need it.",
        }
    }

    /// What it takes on the disk.
    pub fn size(self) -> u64 {
        match self {
            Part::Own => 0,
            // the engine's environment, the libraries, the model
            Part::Qwen => 1_600_000_000 + server::MODEL_FILE_BYTES,
            Part::Glimmer => glimmer::sizes(&glimmer::Source::real()).iter().sum(),
            Part::Agent => agent::SIZE,
            Part::OpenCode => 150_000_000,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub qwen: bool,
    pub glimmer: bool,
    pub agent: bool,
    pub opencode: bool,
    /// Qwen4's context size.
    pub ctx: u64,
    /// It was being installed when this was written: LocalLM was closed in the middle.
    pub running: bool,
}

impl Choice {
    pub fn has(&self, p: Part) -> bool {
        match p {
            Part::Own => true,
            Part::Qwen => self.qwen,
            Part::Glimmer => self.glimmer,
            Part::Agent => self.agent,
            Part::OpenCode => self.opencode,
        }
    }

    pub fn set(&mut self, p: Part, on: bool) {
        match p {
            Part::Own => {}
            Part::Qwen => self.qwen = on,
            Part::Glimmer => self.glimmer = on,
            Part::Agent => self.agent = on,
            Part::OpenCode => self.opencode = on,
        }
    }

    pub fn is_empty(&self) -> bool {
        !(self.qwen || self.glimmer || self.agent || self.opencode)
    }
}

/// The choice that isn't all here yet.
pub fn unfinished() -> Option<Choice> {
    let c: Choice = serde_json::from_str(&std::fs::read_to_string(root().join(FILE)).ok()?).ok()?;
    (!c.is_empty()).then_some(c)
}

fn keep(c: &Choice) {
    let (file, tmp) = (root().join(FILE), root().join(format!("{FILE}.tmp")));
    if c.is_empty() {
        let _ = std::fs::remove_file(file);
    } else {
        let _ = std::fs::create_dir_all(root());
        // (without it, setup only forgets what was ticked)
        let _ = std::fs::write(&tmp, serde_json::to_string(c).unwrap_or_default()).and_then(|_| std::fs::rename(&tmp, file));
    }
}

/// Whether LocalLM opens on setup: no model here, nor one elsewhere in use, or it was closed in the
/// middle of an install.
pub fn first_page() -> bool {
    unfinished().is_some_and(|c| c.running) || super::needs_setup() && !Settings::load().profile().is_remote
}

/// Where everything comes from.
#[derive(Clone, Debug)]
pub struct Sources {
    pub qwen: super::Source,
    pub glimmer: glimmer::Source,
    pub agent: agent::Source,
}

/// Stand-ins for the tests, a JSON file ([`Sources::here`]).
const STAND_INS: &str = "LLM_PANEL_SETUP_SOURCES";

impl Sources {
    pub fn real() -> Sources {
        Sources { qwen: super::Source::real(), glimmer: glimmer::Source::real(), agent: agent::Source::real() }
    }

    /// The real ones; under test the stand-ins the environment names. Those count only in a home that isn't the
    /// account's own: nobody's LocalLM can be made to install from elsewhere by a variable.
    pub fn here() -> Result<Sources, String> {
        let Some(file) = std::env::var_os(STAND_INS) else { return Ok(Sources::real()) };
        if crate::share::tailscale::own_home() {
            return Err(format!("{STAND_INS} is for tests, in a home of their own."));
        }
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{STAND_INS}: {e}"))?;
        Sources::stand_ins(&text).ok_or_else(|| format!("{STAND_INS} can't be read."))
    }

    fn stand_ins(text: &str) -> Option<Sources> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let web = v["web"].as_str()?;
        let word = |k: &str| v[k].as_str().map(String::from);
        let files = |k: &str| -> Option<Vec<glimmer::File>> {
            v[k].as_array()?.iter().map(|f| Some(glimmer::File { path: f["path"].as_str()?.into(), bytes: f["bytes"].as_u64()?, sha256: f["sha256"].as_str()?.into() })).collect()
        };
        Some(Sources {
            qwen: super::Source { basalt: format!("{web}/basalt.json"), cublas: format!("{web}/cublas.json"), model: format!("{web}/qwen/{}", server::MODEL_FILE) },
            glimmer: glimmer::Source {
                engine: word("engine")?,
                commit: word("commit")?,
                torch: format!("{web}/torch"),
                packages: Some(format!("{web}/pypi")),
                model: format!("{web}/model"),
                drafter: format!("{web}/drafter"),
                model_files: files("model")?,
                drafter_files: files("drafter")?,
                python_bytes: 1000,
                build_bytes: 1000,
            },
            agent: agent::Source {
                node: (format!("{web}/node.zip"), word("node_sha").unwrap_or_default()),
                registry: Some(format!("{web}/npm/")),
                package: word("dsh_package")?,
                lock: word("dsh_lock")?,
            },
        })
    }
}

/// What's on this computer, as far as setup asks.
#[derive(Clone, Debug)]
pub struct Look {
    pub machine: glimmer::Machine,
    pub ram_gb: u64,
    pub node: agent::Node,
    /// What's here, in the order of [`Part::ALL`].
    pub here: [bool; 5],
    pub glimmer: glimmer::State,
    pub agent: agent::State,
    pub basalt_foreign: bool,
    /// What each part still needs on the disk, some of it to spare; the same order.
    pub room: [u64; 5],
    pub ctx: u64,
    pub unfinished: Option<Choice>,
    /// Qwen4 on a card it isn't made for (`--force`).
    pub force: bool,
}

impl Look {
    pub fn now(src: &Sources) -> Look {
        let machine = glimmer::Machine::look();
        let (gdir, adir) = (crate::glimmer::folder(), agent::folder());
        let (gstate, astate) = (glimmer::state(&gdir), agent::state(&adir));
        let model = root().join("models").join(server::MODEL_FILE);
        let part = PathBuf::from(format!("{}.part", model.display())).metadata().map_or(0, |m| m.len());
        let basalt = super::basalt_complete();
        let mut qwen = server::MODEL_FILE_BYTES.saturating_sub(part);
        if super::has_basalt_model() {
            qwen = 0;
        }
        qwen += if basalt { 0 } else { 1_000_000_000 } + if super::has_cublas13() { 0 } else { 600_000_000 };
        let here = [
            crate::programs::installed(crate::programs::COMMAND).is_file(),
            super::has_qwen(),
            gstate == glimmer::State::Installed,
            // (Windows: its Node.js is setup's too)
            matches!(astate, agent::State::Installed(_)) && (!platform::WINDOWS || agent::node().runs()),
            super::has_opencode(),
        ];
        Look {
            ctx: super::first_ctx(machine.gpu.as_ref().map(|g| g.1)),
            ram_gb: platform::sys::total_ram_gb(),
            node: agent::node(),
            room: [0, qwen, glimmer::room_needed(&src.glimmer, &gdir), agent::ROOM, 200_000_000],
            basalt_foreign: super::basalt_foreign(),
            unfinished: unfinished(),
            glimmer: gstate,
            agent: astate,
            force: false,
            machine,
            here,
        }
    }

    /// A computer with none of the parts, for tests: nothing is looked at.
    pub fn made_up(machine: glimmer::Machine, node: agent::Node) -> Look {
        let src = Sources::real();
        Look {
            ram_gb: 64,
            node,
            here: [false; 5],
            glimmer: glimmer::State::Absent,
            agent: agent::State::Absent,
            basalt_foreign: false,
            room: [0, Part::Qwen.size(), glimmer::room_needed(&src.glimmer, std::path::Path::new("/nonexistent")), agent::ROOM, 200_000_000],
            ctx: 131072,
            unfinished: None,
            force: false,
            machine,
        }
    }

    pub fn has(&self, p: Part) -> bool {
        self.here[Part::ALL.iter().position(|x| *x == p).unwrap_or(0)]
    }

    pub fn blackwell(&self) -> bool {
        self.machine.gpu.as_ref().is_some_and(|(n, _, c)| is_blackwell(c, n))
    }

    /// Why a part can't be installed here at all ("" when it can).
    pub fn refused(&self, p: Part) -> String {
        let card = self.machine.gpu.as_ref().map(|(n, mib, _)| (n.as_str(), *mib as f64 / 1024.0));
        match (p, card) {
            _ if self.has(p) || p == Part::Qwen && self.force => String::new(),
            (Part::Qwen | Part::Glimmer, None) => "Needs an NVIDIA card. None was found; if there is one, its driver may be missing.".into(),
            (Part::Qwen, Some((name, _))) if !self.blackwell() => format!("Needs an NVIDIA RTX 50 card. Found: {name}."),
            (Part::Qwen, _) if self.basalt_foreign => super::BASALT_FOREIGN.into(),
            (Part::Glimmer, Some((name, gb))) if gb * 1024.0 < glimmer::CARD_MIB as f64 => format!("Needs a card with 16 GB of memory. {name} has {gb:.0}."),
            (Part::Glimmer, _) => match &self.glimmer {
                glimmer::State::Foreign(l) => glimmer::foreign_words(l),
                _ => String::new(),
            },
            (Part::Agent, _) if self.agent == agent::State::Foreign => agent::FOREIGN.into(),
            _ => String::new(),
        }
    }

    /// What's ticked when setup opens: what an earlier one didn't finish, else a model that runs here
    /// if there's none, and the coding agent.
    pub fn first_choice(&self) -> Choice {
        let mut c = self.unfinished.clone().unwrap_or_else(|| {
            let none = !self.has(Part::Qwen) && !self.has(Part::Glimmer);
            let qwen = none && self.refused(Part::Qwen).is_empty();
            Choice { qwen, glimmer: none && !qwen, agent: true, ..Choice::default() }
        });
        if c.ctx < 4096 {
            c.ctx = self.ctx;
        }
        c.running = false;
        self.possible(&c)
    }

    /// The choice without what's here or can't be had.
    pub fn possible(&self, c: &Choice) -> Choice {
        let mut c = c.clone();
        for p in Part::ALL {
            if self.has(p) || !self.refused(p).is_empty() {
                c.set(p, false);
            }
        }
        c
    }

    /// What's missing for the choice and only the user can install.
    pub fn missing(&self, c: &Choice) -> Vec<glimmer::Need> {
        let c = self.possible(c);
        // (the card is the row's own matter: `refused`)
        let mut l: Vec<glimmer::Need> = if c.glimmer { glimmer::needs(&self.machine).into_iter().filter(|n| n.state == "missing" && n.key != "card").collect() } else { vec![] };
        if c.agent {
            l.extend(Some(self.node.need(&self.machine.distro)).filter(|n| n.state == "missing"));
        }
        l
    }

    /// The one command for all of [`Self::missing`] that has a package here ("": none).
    pub fn command(&self, c: &Choice) -> String {
        let l = self.missing(c);
        let keys: Vec<&str> = l.iter().filter(|n| !n.fix.is_empty()).map(|n| n.key).collect();
        let cmd = glimmer::command(&self.machine.distro, &keys);
        if keys.contains(&"node") && matches!(self.node, agent::Node::Old(_)) { agent::whole_update(&cmd) } else { cmd }
    }

    /// Nothing can begin before the user installs something, or nothing is chosen. (Beside Qwen4 the rest
    /// can wait: it's looked at again when its turn comes.)
    pub fn blocked(&self, c: &Choice) -> bool {
        let c = self.possible(c);
        let missing = self.missing(&c);
        c.is_empty() || !c.qwen && if c.glimmer { missing.iter().any(|n| n.key != "node") } else { !c.opencode && !missing.is_empty() }
    }

    pub fn room_for(&self, c: &Choice) -> u64 {
        let c = self.possible(c);
        Part::ALL.iter().zip(self.room).filter(|(p, _)| **p != Part::Own && c.has(**p)).map(|(_, r)| r).sum()
    }
}

pub enum Ev {
    Began(Part),
    /// How far a part is (0–1), in words.
    At(Part, f64, String),
    Log(String),
    Ended(Part, Result<(), String>),
    /// Qwen4 is here: its profile and context size, for the settings.
    Qwen(ModelProfile, u64),
    /// Glimmer is here.
    Glimmer,
    /// All parts were tried, or it was stopped.
    Finished,
}

/// How far Glimmer's install is, from its row and the row's own part.
fn glimmer_at(row: usize, frac: f64) -> f64 {
    const FROM: [f64; 6] = [0.0, 0.01, 0.2, 0.32, 0.92, 1.0];
    let i = row.min(4);
    FROM[i] + (FROM[i + 1] - FROM[i]) * frac.clamp(0.0, 1.0)
}

/// Installs what's chosen and isn't here. True when all of it is. `rest`: what else stays remembered as
/// not finished (the Code screen installs the agent alone).
pub fn run(choice: &Choice, rest: &Choice, src: &Sources, tx: &Sender<Ev>, cancel: &Arc<AtomicBool>) -> bool {
    let send = |e| {
        let _ = tx.send(e);
    };
    let mut left = Choice { running: true, ..choice.clone() };
    for p in Part::ALL.into_iter().filter(|p| rest.has(*p)) {
        left.set(p, true);
    }
    keep(&left);
    let mut fine = true;
    for p in Part::ALL.into_iter().filter(|p| choice.has(*p)) {
        if cancel.load(Ordering::Relaxed) {
            fine = false;
            break;
        }
        send(Ev::Began(p));
        let r = match p {
            Part::Own => super::install_self().map(|l| l.into_iter().for_each(|l| send(Ev::Log(l)))),
            Part::Qwen => {
                let ctx = if choice.ctx >= 4096 { choice.ctx } else { 32768 };
                through(tx, p, |tx| super::install_qwen(&src.qwen, tx, cancel, &Repaint::default(), ctx, platform::sys::total_ram_gb())).map(|(prof, ctx)| send(Ev::Qwen(prof, ctx)))
            }
            Part::Glimmer => run_glimmer(&src.glimmer, tx, cancel).map(|_| send(Ev::Glimmer)),
            Part::Agent => agent::install(&src.agent, &agent::folder(), cancel, &|f, d| send(Ev::At(p, f, d)), &|l| send(Ev::Log(l))),
            Part::OpenCode => through(tx, p, |tx| super::install_opencode(tx, cancel, &Repaint::default(), super::has_qwen().then_some(choice.ctx))),
        };
        match &r {
            Ok(()) => left.set(p, false),
            Err(_) => fine = false,
        }
        keep(&left);
        send(Ev::Ended(p, r.map_err(|e| plain(e, platform::sys::disk_free(&root())))));
    }
    left.running = false;
    keep(&left);
    send(Ev::Finished);
    fine
}

/// Runs a part that sends [`SetupEvent`]s.
fn through<T>(tx: &Sender<Ev>, p: Part, f: impl FnOnce(&Sender<SetupEvent>) -> Result<T, String>) -> Result<T, String> {
    let (inner, rx) = channel();
    std::thread::scope(|s| {
        let tx = tx.clone();
        s.spawn(move || {
            let mut at = 0.0;
            for ev in rx {
                let _ = tx.send(match ev {
                    // "2/5 · Installing Basalt engine…"
                    SetupEvent::Step(s) => Ev::At(p, at, s.split_once(" · ").map_or(s.clone(), |x| x.1.to_string())),
                    SetupEvent::Progress(f, d) => {
                        at = f64::from(f);
                        Ev::At(p, at, d)
                    }
                    SetupEvent::Log(l) => Ev::Log(l),
                    SetupEvent::Done(_) => continue,
                });
            }
        });
        let r = f(&inner);
        drop(inner);
        r
    })
}

fn run_glimmer(src: &glimmer::Source, tx: &Sender<Ev>, cancel: &AtomicBool) -> Result<(), String> {
    let dir = crate::glimmer::folder();
    // (looked at now: the toolkit may have come while the first model was downloading)
    let plan = glimmer::plan(&glimmer::Machine::look())?;
    let (inner, rx) = channel();
    std::thread::scope(|s| {
        let tx = tx.clone();
        s.spawn(move || {
            let (mut row, mut at) = (0, 0.0);
            for ev in rx {
                let _ = tx.send(match ev {
                    glimmer::Event::Row(i) => {
                        (row, at) = (i, glimmer_at(i, 0.0));
                        Ev::At(Part::Glimmer, at, glimmer::ROWS[i].1.into())
                    }
                    glimmer::Event::Progress(f, d) => {
                        if f >= 0.0 {
                            at = glimmer_at(row, f);
                        }
                        Ev::At(Part::Glimmer, at, d)
                    }
                    glimmer::Event::Log(l) => Ev::Log(l),
                });
            }
        });
        let r = glimmer::run(src, &plan, &dir, &inner, cancel);
        drop(inner);
        r
    })
}

/// The two everyday reasons, whatever program ran into them, in words of our own.
fn plain(e: String, free: Option<u64>) -> String {
    if e.contains(CANCELLED) || e.starts_with("Download cancelled") {
        return CANCELLED.into();
    }
    let low = e.to_lowercase();
    let says = |l: &[&str]| l.iter().any(|w| low.contains(w));
    if says(&["no space left", "enospc", "disk quota exceeded"]) || free.is_some_and(|f| f < 50_000_000) {
        return "The disk is full. Make room, then try again: it carries on from here.".into();
    }
    if says(&["could not resolve host", "failed to lookup address", "name resolution", "enotfound", "eai_again", "network is unreachable", "enetunreach", "dns error"]) {
        return "There's no connection to the internet. Try again when there is: it carries on from here.".into();
    }
    e
}

/// Qwen4's place in the settings, in use from now on.
pub fn qwen_installed(s: &mut Settings, profile: ModelProfile, ctx: u64) {
    s.active_profile = super::place_setup_profile(&mut s.profiles, profile);
    s.ctx = ctx;
}

mod cli;
pub use cli::{run_cli, run_with};

#[cfg(test)]
mod tests;
