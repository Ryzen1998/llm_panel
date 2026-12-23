//! "Use from my other devices": the local model opened to the user's own Tailscale network.
//!
//! The model server listens on 127.0.0.1 only and stays as it is. While the setting is on
//! (`Settings::share`) and LocalLM is open, a small forwarder here listens on this computer's own
//! Tailscale addresses, never on another network's or on every address, and passes the model API
//! on to it. So the model needn't start again for it, any engine works, and LocalLM sees every
//! request: one on its way, or a recent one, keeps the idle unload away ([`Share::unload`]).
//!
//! - **Who gets in:** only an address of a tailnet ([`tailscale`]), and only with the key
//!   ([`key`]), which every request needs. Without it: 401, nothing reaches the model and nothing
//!   starts.
//! - **What passes** ([`serve`]): chat, completions, messages, responses, token counting and the
//!   list of models. Not the server's own page, its log, its controls. A request goes on with the
//!   few headers the model API uses and says that it was forwarded, so Basalt doesn't trust it as
//!   it trusts this computer (local files as pictures), and none may name a file or an address to
//!   fetch ([`http::fetches`]).
//! - **A stopped model:** with "Start the model when you send" on, a request with the key starts it
//!   and waits. Not for a while after the user pressed Stop: programs try again by themselves.
//!
//! The core tells it about the model ([`Share::set_model`]) and starts it when asked
//! ([`Share::take_wanted`]); [`ShareView`] is what Settings shows, never the key.
mod http;
pub mod key;
mod serve;
pub(crate) mod tailscale;

pub use tailscale::looks as real_looks;

use crate::platform;
use crate::repaint::Repaint;
use crate::server::Status;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How often the addresses are looked at while it's on: Tailscale comes and goes.
const LOOK: Duration = Duration::from_secs(4);
/// How long a device is still said to use the model after its last request ended.
const LINGER: Duration = Duration::from_secs(4);
/// After the user stopped the model, how long no request starts it again.
const AFTER_STOP: Duration = Duration::from_secs(30);
/// Connections at once, in all.
const MOST: usize = 64;

/// What Settings shows of it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ShareView {
    /// The setting.
    pub on: bool,
    /// "off", "windows" (not there yet), "elsewhere" (the profile in use is remote), "starting",
    /// "on", "no-tailscale", "taken" (the port, by another program) or "failed".
    pub state: String,
    /// What's wrong, in words, for the last three.
    pub note: String,
    /// The addresses for another device: by number, and by Tailscale's name for this computer ("" when
    /// it isn't known).
    pub url: String,
    pub name_url: String,
    /// While it's on for a model of this computer: the name another device's program gives in "model",
    /// and the context in tokens (0: not known until the model runs), as the list of models has them.
    pub model: String,
    pub context: u64,
    /// The devices using the model now, by name or address.
    pub using: Vec<String>,
}

/// The model as the core sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub port: u16,
    /// The name requests use, and the list of models gives, whether it runs or not.
    pub id: String,
    /// The context it runs with; while it's stopped, the one it would start with now. `None`: not
    /// known, and then none is given.
    pub ctx: Option<u64>,
    pub status: Status,
    /// A request may start it (the setting that starts it when a message is sent).
    pub auto_start: bool,
    /// It's Glimmer: fewer of the API's paths, and a key of its own.
    pub glimmer: bool,
    /// The preset whose limit pictures are held to (`pictures`); `None`: they go on as they come.
    pub pictures: Option<crate::glimmer::Preset>,
}

struct State {
    /// Settings has it on, and the profile in use is this computer's model.
    want: bool,
    on: bool,
    elsewhere: bool,
    model: Model,
    key: Option<String>,
    key_error: String,
    listeners: BTreeMap<IpAddr, Arc<TcpListener>>,
    /// The addresses there are now, among those listened on.
    present: Vec<IpAddr>,
    trouble: (&'static str, String),
    looked: bool,
    names: tailscale::Names,
    names_at: Option<Instant>,
    ask_names: bool,
    /// Open connections: who, and a handle to cut each.
    conns: HashMap<u64, (IpAddr, TcpStream)>,
    next: u64,
    /// Requests that use the model, by device.
    using: BTreeMap<IpAddr, usize>,
    /// The last moment each device used it.
    last: BTreeMap<IpAddr, Instant>,
    wanted: bool,
    /// Starting it for a request failed: when, and why.
    failed: Option<(Instant, String)>,
    user_stop: Option<Instant>,
    /// Bumped to end the thread that watches the addresses.
    watch: u64,
    /// Under test: only this address (of 127.0.0.0/8), or none, and names from a file.
    stand_in: Option<(Option<IpAddr>, Option<PathBuf>)>,
}

struct Inner {
    state: Mutex<State>,
    changed: Condvar,
    repaint: Repaint,
}

/// A handle on the forwarder; clones are the same one.
#[derive(Clone)]
pub struct Share(Arc<Inner>);

impl Share {
    pub fn new(repaint: Repaint) -> Share {
        Share(Arc::new(Inner {
            state: Mutex::new(State {
                want: false,
                on: false,
                elsewhere: false,
                model: Model { port: 0, id: String::new(), ctx: None, status: Status::Stopped, auto_start: false, glimmer: false, pictures: None },
                key: None,
                key_error: String::new(),
                listeners: BTreeMap::new(),
                present: Vec::new(),
                trouble: ("", String::new()),
                looked: false,
                names: Default::default(),
                names_at: None,
                ask_names: false,
                conns: HashMap::new(),
                next: 0,
                using: BTreeMap::new(),
                last: BTreeMap::new(),
                wanted: false,
                failed: None,
                user_stop: None,
                watch: 0,
                stand_in: None,
            }),
            changed: Condvar::new(),
            repaint,
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Under test: never the real Tailscale address. Listens on `addr` if there's one, which must be
    /// this computer's own loopback; `status` is a file in the form `tailscale status --json` gives.
    /// What was open or known before is closed and forgotten.
    pub fn stand_in(&self, addr: Option<IpAddr>, status: Option<PathBuf>) {
        let mut s = self.state();
        s.stand_in = Some((addr.filter(IpAddr::is_loopback), status));
        self.close(&mut s);
        (s.names, s.names_at) = (Default::default(), None);
        if s.want {
            self.watch(&mut s);
        }
        drop(s);
        self.0.changed.notify_all();
    }

    /// The setting, and whether the profile in use is a model elsewhere (then nothing is opened).
    pub fn set_on(&self, on: bool, elsewhere: bool) {
        let mut s = self.state();
        (s.on, s.elsewhere) = (on, elsewhere);
        let want = on && !elsewhere && !platform::WINDOWS;
        if want == s.want {
            return;
        }
        s.want = want;
        if want {
            s.looked = false;
            self.load_key(&mut s);
            self.watch(&mut s);
        } else {
            self.close(&mut s);
        }
        drop(s);
        self.0.changed.notify_all();
        self.0.repaint.request_repaint();
    }

    /// The core quits: nothing listens any more and every connection ends.
    pub fn shut(&self) {
        let mut s = self.state();
        s.want = false;
        self.close(&mut s);
        drop(s);
        self.0.changed.notify_all();
    }

    fn close(&self, s: &mut State) {
        s.watch += 1;
        for l in std::mem::take(&mut s.listeners).into_values() {
            platform::net::shut_listener(&l);
        }
        s.present.clear();
        s.wanted = false;
        s.trouble = ("", String::new());
        cut(s);
    }

    fn load_key(&self, s: &mut State) {
        match key::load_or_make() {
            Ok(k) => (s.key, s.key_error) = (Some(k), String::new()),
            Err(e) => (s.key, s.key_error) = (None, e),
        }
    }

    /// The key, for the user to copy; made if there's none yet.
    pub fn key(&self) -> Result<String, String> {
        key::load_or_make()
    }

    /// Another key. The one before stops working at once, for requests on their way too.
    pub fn new_key(&self) -> Result<String, String> {
        let k = key::make()?;
        let mut s = self.state();
        (s.key, s.key_error) = (Some(k.clone()), String::new());
        cut(&mut s);
        drop(s);
        self.0.changed.notify_all();
        self.0.repaint.request_repaint();
        Ok(k)
    }

    /// The model as it is now, at each look of the core's.
    pub fn set_model(&self, m: Model) {
        let mut s = self.state();
        if s.model == m {
            return;
        }
        let port = s.model.port != m.port;
        if matches!(m.status, Status::Loading | Status::Ready) {
            s.user_stop = None;
        }
        s.model = m;
        if port && s.want {
            // it listens on the model's own port number
            self.close(&mut s);
            self.watch(&mut s);
        }
        drop(s);
        self.0.changed.notify_all();
    }

    /// The user stopped the model: requests don't start it again for a while.
    pub fn stopped_by_user(&self) {
        let mut s = self.state();
        s.user_stop = Some(Instant::now());
        s.wanted = false;
        drop(s);
        self.0.changed.notify_all();
    }

    /// Whether a request waits for the model to be started (asked once per wish).
    pub fn take_wanted(&self) -> bool {
        std::mem::take(&mut self.state().wanted)
    }

    /// The model couldn't be started for the requests that wait: they're told why.
    pub fn start_failed(&self, why: &str) {
        self.state().failed = Some((Instant::now(), why.to_string()));
        self.0.changed.notify_all();
    }

    /// When a device last used the model; now, while one does.
    pub fn last_used(&self) -> Option<Instant> {
        let s = self.state();
        if s.using.is_empty() { s.last.values().max().copied() } else { Some(Instant::now()) }
    }

    /// Runs `stop`, which unloads the model, unless a request is on its way or came within `limit`;
    /// whether it did. A request that comes at the same moment either keeps the model or finds it
    /// stopping, and waits for the next start.
    pub fn unload(&self, limit: Duration, stop: impl FnOnce() -> bool) -> bool {
        let mut s = self.state();
        if !s.using.is_empty() || s.last.values().any(|t| t.elapsed() < limit) || !stop() {
            return false;
        }
        s.model.status = Status::Stopping;
        true
    }

    /// The devices with a request on its way: quitting would cut it off.
    pub fn active(&self) -> Vec<String> {
        let s = self.state();
        named(&s, s.using.keys())
    }

    pub fn view(&self) -> ShareView {
        let s = self.state();
        let mut v = ShareView { on: s.on, state: "off".into(), using: using(&s), ..Default::default() };
        if s.want {
            (v.model, v.context) = (s.model.id.clone(), s.model.ctx.unwrap_or(0));
        }
        if platform::WINDOWS {
            v.state = "windows".into();
        } else if s.elsewhere {
            v.state = "elsewhere".into();
        } else if s.on && !s.key_error.is_empty() {
            (v.state, v.note) = ("failed".into(), s.key_error.clone());
        } else if s.want && !s.looked {
            v.state = "starting".into();
        } else if s.want && s.present.is_empty() {
            (v.state, v.note) = (s.trouble.0.into(), s.trouble.1.clone());
        } else if s.want {
            v.state = "on".into();
            let first = s.present.iter().find(|a| a.is_ipv4()).or(s.present.first());
            v.url = first.map(|a| format!("http://{}/v1", SocketAddr::new(*a, s.model.port))).unwrap_or_default();
            if !s.names.own.is_empty() {
                v.name_url = format!("http://{}:{}/v1", s.names.own, s.model.port);
            }
        }
        v
    }

    // ------------------------------------------------------------ listening

    /// Starts the thread that keeps the listeners in step with the addresses there are.
    fn watch(&self, s: &mut State) {
        s.watch += 1;
        s.looked = false;
        let (me, mine) = (self.clone(), s.watch);
        let r = std::thread::Builder::new().name("share".into()).spawn(move || {
            while me.look(mine) {
                let s = me.state();
                let _ = me.0.changed.wait_timeout_while(s, LOOK, |s| s.watch == mine && !s.ask_names);
            }
        });
        if let Err(e) = r {
            s.looked = true;
            s.trouble = ("failed", format!("Couldn't start listening: {e}"));
        }
    }

    /// One look at the addresses; false when this watch is over.
    fn look(&self, mine: u64) -> bool {
        let (stand_in, port, had) = {
            let s = self.state();
            if s.watch != mine {
                return false;
            }
            (s.stand_in.clone(), s.model.port, s.listeners.keys().copied().collect::<Vec<_>>())
        };
        let addrs = match &stand_in {
            Some((a, _)) => a.iter().copied().collect(),
            None => tailscale::addresses(),
        };
        let mut trouble = ("no-tailscale", "Tailscale isn't running on this computer, or it's signed out. This opens by itself when it's back.".to_string());
        if stand_in.is_none() && !tailscale::own_home() {
            trouble = ("failed", "LocalLM runs with another home folder than your account's, so it isn't opened.".to_string());
        }
        let mut made = Vec::new();
        for a in addrs.iter().filter(|a| !had.contains(a)) {
            match listen(*a, port) {
                Ok(l) => made.push((*a, Arc::new(l))),
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                    trouble = ("taken", format!("Another program on this computer already uses port {port} on its Tailscale address. This opens by itself once it's free."));
                }
                // (an address that is just coming up: the next look has it)
                Err(e) if trouble.0 != "taken" => trouble = ("failed", format!("Couldn't listen on this computer's Tailscale address: {e}")),
                Err(_) => {}
            }
        }
        let mut s = self.state();
        if s.watch != mine {
            return false;
        }
        let was = (s.looked, s.present.clone(), s.trouble.clone(), s.names.own.clone());
        for (a, l) in made {
            s.listeners.insert(a, l.clone());
            let me = self.clone();
            let _ = std::thread::Builder::new().name("share-accept".into()).spawn(move || me.accept(&l, mine));
        }
        // a listener whose address went is kept: it works again when the address is back
        s.present = addrs.into_iter().filter(|a| s.listeners.contains_key(a)).collect();
        s.trouble = trouble;
        s.looked = true;
        let stale = s.names_at.is_none_or(|t| t.elapsed() > Duration::from_secs(60));
        let ask = !s.present.is_empty() && stale && (s.names_at.is_none() || s.ask_names || s.names.own.is_empty() || was.1 != s.present);
        s.ask_names = false;
        if ask {
            s.names_at = Some(Instant::now());
        }
        drop(s);
        if ask {
            // (the program answers in a moment, or it's given up on)
            let names = match &stand_in {
                Some((_, f)) => f.as_ref().and_then(|f| std::fs::read(f).ok()).map(|t| tailscale::names(&t)),
                None => tailscale::ask(),
            };
            let mut s = self.state();
            if s.watch != mine {
                return false;
            }
            if let Some(n) = names {
                s.names = n;
            }
        }
        let s = self.state();
        if was != (s.looked, s.present.clone(), s.trouble.clone(), s.names.own.clone()) {
            drop(s);
            self.0.repaint.request_repaint();
        }
        true
    }

    fn accept(&self, l: &TcpListener, mine: u64) {
        loop {
            let r = l.accept();
            let mut s = self.state();
            if s.watch != mine {
                return;
            }
            let (sock, peer) = match r {
                Ok((sock, peer)) => (sock, peer.ip().to_canonical()),
                Err(_) => {
                    drop(s);
                    // (out of files, or the like)
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            // the listener's address is reachable from a local network too, for one who knows how
            let known = if s.stand_in.is_some() { peer.is_loopback() } else { tailscale::in_tailnet(peer) };
            if !known || s.conns.len() >= MOST {
                continue; // (dropped: closed without a word)
            }
            let Ok(handle) = sock.try_clone() else { continue };
            s.next += 1;
            let id = s.next;
            s.conns.insert(id, (peer, handle));
            if !s.names.devices.contains_key(&peer) {
                s.ask_names = true;
            }
            drop(s);
            let me = self.clone();
            let r = std::thread::Builder::new().name("share-request".into()).spawn(move || {
                let _open = Open { share: &me, id };
                serve::connection(&me, id, &sock, peer);
            });
            if r.is_err() {
                self.state().conns.remove(&id);
            }
        }
    }

    /// Whether the connection is still wanted (not cut by a new key or the switch).
    fn open(&self, id: u64) -> bool {
        self.state().conns.contains_key(&id)
    }

    /// A request with the key that uses the model, from now until the guard goes. `None`: the
    /// connection was cut meanwhile.
    fn begin(&self, id: u64, peer: IpAddr) -> Option<Using> {
        let mut s = self.state();
        s.conns.contains_key(&id).then(|| *s.using.entry(peer).or_default() += 1)?;
        drop(s);
        self.0.repaint.request_repaint();
        Some(Using { share: self.clone(), peer })
    }
}

/// Listens there. The listener before may take a moment to let go of the port (the switch turned off
/// and on).
fn listen(a: IpAddr, port: u16) -> std::io::Result<TcpListener> {
    if port == 0 {
        return Err(std::io::ErrorKind::AddrNotAvailable.into());
    }
    let t0 = Instant::now();
    loop {
        match TcpListener::bind((a, port)) {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && t0.elapsed() < Duration::from_millis(500) => std::thread::sleep(Duration::from_millis(50)),
            r => return r,
        }
    }
}

/// Ends every connection.
fn cut(s: &mut State) {
    for (_, c) in std::mem::take(&mut s.conns).into_values() {
        let _ = c.shutdown(std::net::Shutdown::Both);
    }
}

fn using(s: &State) -> Vec<String> {
    named(s, s.using.keys().chain(s.last.iter().filter(|(_, t)| t.elapsed() < LINGER).map(|(a, _)| a)))
}

fn named<'a>(s: &State, ips: impl Iterator<Item = &'a IpAddr>) -> Vec<String> {
    let mut names: Vec<String> = ips.map(|a| s.names.devices.get(a).cloned().unwrap_or_else(|| a.to_string())).collect();
    names.sort();
    names.dedup();
    names
}

struct Open<'a> {
    share: &'a Share,
    id: u64,
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.share.state().conns.remove(&self.id);
    }
}

struct Using {
    share: Share,
    peer: IpAddr,
}

impl Drop for Using {
    fn drop(&mut self) {
        let mut s = self.share.state();
        s.last.insert(self.peer, Instant::now());
        if let Some(n) = s.using.get_mut(&self.peer) {
            *n -= 1;
            if *n == 0 {
                s.using.remove(&self.peer);
            }
        }
        drop(s);
        self.share.0.repaint.request_repaint();
    }
}

#[cfg(test)]
mod tests;
