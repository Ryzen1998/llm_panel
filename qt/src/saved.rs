//! What artifacts save (localStorage), kept by LocalLM itself so that it's there again tomorrow. The
//! pane's web profile stays off the record: the browser writes nothing. A small page of ours on the
//! artifact's own host (`artifact-keep.html`) fills its storage as the artifact opens and hears of
//! each change; the changes come here and are written, a moment later, to one file an artifact:
//! `~/local-llm/artifact-data/<host>.json` (folder 0700, files 0600), whole or not at all.
//!
//! - Whose data it is goes by the host ([`host_of`]): the chat and the artifact's id. All its versions
//!   share it. The page around the artifact names the host; nothing an artifact says can change it.
//! - Only localStorage. Cookies, IndexedDB and the rest end with LocalLM, as before.
//! - A temporary chat's stays in memory ([`Saves::chat_kept`] writes it once the chat is saved).
//! - A deleted chat's goes with it ([`Saves::chat_gone`]); one deleted by another program is swept.
//! - A page may keep about five million characters (the browser's own limit, which pages know). All
//!   together [`TOTAL`]: beyond it the files unused the longest go.
#![cfg_attr(not(feature = "webengine"), allow(dead_code))]
use llm_panel_engine::platform::fs as pfs;
use llm_panel_engine::store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// All artifacts' files together.
const TOTAL: u64 = 100 << 20;
/// One artifact's words in bytes: more than the browser lets a page keep, whatever they're written in.
const ONE: usize = 20 << 20;
/// How long after a change it's written, and how far apart the writes of a page that never stops are.
const SOON: Duration = Duration::from_millis(300);
const APART: Duration = Duration::from_secs(2);

/// A string of a page's. JavaScript's may hold half a character, which JSON for Rust can't: such a
/// one comes, and is kept, as its own JSON text.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
enum Text {
    Whole(String),
    Odd { j: String },
}

impl Text {
    fn len(&self) -> usize {
        match self {
            Text::Whole(s) | Text::Odd { j: s } => s.len(),
        }
    }
}

type Items = BTreeMap<Text, Text>;

/// What a page changed: everything gone first, then these set (or removed).
#[derive(Deserialize)]
struct Change {
    #[serde(default)]
    clear: bool,
    items: Vec<(Text, Option<Text>)>,
}

#[derive(Deserialize)]
struct File {
    chat: String,
    artifact: String,
    items: Vec<(Text, Text)>,
}

type Stamp = Option<(SystemTime, u64)>;

struct One {
    chat: String,
    artifact: String,
    title: String,
    /// Not a temporary chat's.
    disk: bool,
    items: Items,
    /// Since the file was written.
    changed: BTreeMap<Text, Option<Text>>,
    wiped: bool,
    /// The file as it was last read or written here: another program may have written it since.
    stamp: Stamp,
    /// Goes up when the data is cleared: what a page from before still sends isn't taken.
    turn: u64,
}

impl One {
    fn dirty(&self) -> bool {
        self.disk && (self.wiped || !self.changed.is_empty())
    }
}

pub struct Saves {
    dir: PathBuf,
    total: u64,
    open: Mutex<HashMap<String, One>>,
    /// Held while files are written or removed; taken before `open`.
    io: Mutex<()>,
}

fn hex(s: &str, digits: usize) -> String {
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()[..digits].to_string()
}

fn chat_part(chat: &str) -> String {
    format!("a{}", hex(chat, 16))
}

/// The host of an artifact's page, and its file's name: from the chat's id and the artifact's.
pub fn host_of(chat: &str, artifact: &str) -> String {
    format!("{}{}", chat_part(chat), hex(&format!("{chat}/{artifact}"), 32))
}

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn apply(items: &mut Items, wiped: bool, changed: &BTreeMap<Text, Option<Text>>) {
    if wiped {
        items.clear();
    }
    for (k, v) in changed {
        match v {
            Some(v) => drop(items.insert(k.clone(), v.clone())),
            None => drop(items.remove(k)),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Saves {
    pub fn at(dir: PathBuf, total: u64) -> Saves {
        Saves { dir, total, open: Mutex::default(), io: Mutex::default() }
    }

    fn path(&self, host: &str) -> PathBuf {
        self.dir.join(format!("{host}.json"))
    }

    /// The artifact's data in its file; nothing if there's none, or it's another's. One that can't
    /// be read as what it should be is kept beside it before it's replaced.
    fn read(&self, host: &str, chat: &str, artifact: &str) -> Items {
        let path = self.path(host);
        let Ok(bytes) = std::fs::read(&path) else { return Items::new() };
        match serde_json::from_slice::<File>(&bytes) {
            Ok(f) if f.chat == chat && f.artifact == artifact => f.items.into_iter().collect(),
            Ok(_) => Items::new(),
            Err(e) => {
                eprintln!("artifact data: {} can't be read: {e}", path.display());
                let _ = store::set_aside(&path, &bytes);
                Items::new()
            }
        }
    }

    /// An artifact is about to be shown. `disk`: its chat isn't a temporary one.
    pub fn open(&self, chat: &str, artifact: &str, title: &str, disk: bool) -> String {
        let host = host_of(chat, artifact);
        let path = self.path(&host);
        let mut all = lock(&self.open);
        let one = all.entry(host.clone()).or_insert_with(|| One {
            chat: chat.into(),
            artifact: artifact.into(),
            title: String::new(),
            disk,
            items: Items::new(),
            changed: BTreeMap::new(),
            wiped: false,
            stamp: None,
            turn: 1,
        });
        one.title = title.to_string();
        if one.disk && !one.dirty() {
            let now = stamp(&path);
            if now != one.stamp {
                one.items = self.read(&host, chat, artifact);
            }
            // used today: the files unused the longest go first
            if now.is_some() {
                let _ = std::fs::OpenOptions::new().write(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
            }
            one.stamp = stamp(&path);
        }
        host
    }

    /// What the page that fills an artifact's storage needs: the data as `[[key, value], …]`, and the
    /// turn its changes have to name.
    pub fn page(&self, host: &str) -> Option<(String, u64)> {
        let all = lock(&self.open);
        let one = all.get(host)?;
        Some((serde_json::to_string(&one.items.iter().collect::<Vec<_>>()).ok()?, one.turn))
    }

    pub fn turn(&self, host: &str) -> Option<u64> {
        lock(&self.open).get(host).map(|o| o.turn)
    }

    /// A page changed something. Whether it has anything saved now; `None`: not taken.
    pub fn take(&self, host: &str, turn: u64, body: &[u8]) -> Option<bool> {
        let c: Change = serde_json::from_slice(body).ok()?;
        let mut all = lock(&self.open);
        let one = all.get_mut(host).filter(|o| o.turn == turn)?;
        if c.clear && !one.items.is_empty() {
            one.items.clear();
            one.changed.clear();
            one.wiped = true;
        }
        let mut size: usize = one.items.iter().map(|(k, v)| k.len() + v.len()).sum();
        for (k, v) in c.items {
            let old = one.items.get(&k);
            if old == v.as_ref() {
                continue;
            }
            let less = old.map_or(0, |o| k.len() + o.len());
            let more = v.as_ref().map_or(0, |v| k.len() + v.len());
            if more > less && size - less + more > ONE {
                return None;
            }
            size = size - less + more;
            match &v {
                Some(v) => drop(one.items.insert(k.clone(), v.clone())),
                None => drop(one.items.remove(&k)),
            }
            one.changed.insert(k, v);
        }
        Some(!one.items.is_empty())
    }

    pub fn has(&self, host: &str) -> bool {
        lock(&self.open).get(host).is_some_and(|o| !o.items.is_empty())
    }

    pub fn dirty(&self) -> bool {
        lock(&self.open).values().any(One::dirty)
    }

    /// Writes what changed. Whose couldn't be: the artifact's title and why (its data stays in memory,
    /// the file as it was).
    pub fn write(&self) -> Vec<(String, String)> {
        let hosts: Vec<String> = lock(&self.open).iter().filter(|(_, o)| o.dirty()).map(|(h, _)| h.clone()).collect();
        let mut failed = Vec::new();
        for host in hosts {
            let _io = lock(&self.io);
            let path = self.path(&host);
            let (chat, artifact, title, mut items, changed, wiped, was) = {
                let mut all = lock(&self.open);
                let Some(o) = all.get_mut(&host).filter(|o| o.dirty()) else { continue };
                (o.chat.clone(), o.artifact.clone(), o.title.clone(), o.items.clone(), std::mem::take(&mut o.changed), std::mem::take(&mut o.wiped), o.stamp)
            };
            // another LocalLM wrote it meanwhile: only what changed here goes over that
            let there = stamp(&path);
            if there.is_some() && there != was {
                items = self.read(&host, &chat, &artifact);
                apply(&mut items, wiped, &changed);
            }
            let done = if items.is_empty() {
                remove(&path)
            } else {
                let file = json!({"v": 1, "chat": chat, "artifact": artifact, "title": title, "items": items.iter().collect::<Vec<_>>()});
                self.put(&path, file.to_string().as_bytes())
            };
            let mut all = lock(&self.open);
            let Some(o) = all.get_mut(&host) else { continue };
            match done {
                Ok(()) => o.stamp = stamp(&path),
                Err(e) => {
                    // (what changed since counts more)
                    if !o.wiped {
                        for (k, v) in changed {
                            o.changed.entry(k).or_insert(v);
                        }
                        o.wiped = wiped;
                    }
                    failed.push((title, e.to_string()));
                    continue;
                }
            }
            drop(all);
            self.trim(&path);
        }
        failed
    }

    /// Whole or not at all, and only the user's.
    fn put(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(&self.dir)?;
        pfs::set_mode(&self.dir, 0o700)?;
        let new = path.with_extension(format!("{}.tmp", std::process::id()));
        let _ = std::fs::remove_file(&new);
        let r = pfs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600)
            .open(&new)
            .and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()))
            .and_then(|()| std::fs::rename(&new, path));
        if r.is_err() {
            let _ = std::fs::remove_file(&new);
        }
        r
    }

    /// (when it was used last, size, path) of each file.
    fn files(&self) -> Vec<(SystemTime, u64, PathBuf)> {
        std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.metadata().ok().filter(|m| m.is_file()).and_then(|m| Some((m.modified().ok()?, m.len(), e.path()))))
            .collect()
    }

    /// The files unused the longest go until the rest fit. Never `keep`, just written.
    fn trim(&self, keep: &Path) {
        let mut files = self.files();
        let mut all: u64 = files.iter().map(|f| f.1).sum();
        files.sort();
        for (_, size, path) in files {
            if all <= self.total {
                break;
            }
            if path != keep && std::fs::remove_file(&path).is_ok() {
                all -= size;
            }
        }
    }

    /// Forgets what an artifact saved. Its page has to be loaded again: what it still sends is of the
    /// turn before.
    pub fn clear(&self, host: &str) -> Result<(), String> {
        let _io = lock(&self.io);
        if let Some(o) = lock(&self.open).get_mut(host) {
            forget(o);
        }
        remove(&self.path(host)).map_err(|e| e.to_string())
    }

    /// Forgets what every artifact saved.
    pub fn clear_all(&self) -> Result<(), String> {
        let _io = lock(&self.io);
        lock(&self.open).values_mut().for_each(forget);
        let mut r = Ok(());
        for (_, _, path) in self.files() {
            if let Err(e) = remove(&path) {
                r = Err(e.to_string());
            }
        }
        r
    }

    /// The chat was deleted: its artifacts' data goes too.
    pub fn chat_gone(&self, chat: &str) {
        let _io = lock(&self.io);
        lock(&self.open).retain(|_, o| o.chat != chat);
        let part = chat_part(chat);
        for (_, _, path) in self.files() {
            if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&part)) {
                let _ = remove(&path);
            }
        }
    }

    /// The temporary chat is saved now, and so is what its artifacts saved.
    pub fn chat_kept(&self, chat: &str) {
        for o in lock(&self.open).values_mut().filter(|o| o.chat == chat && !o.disk) {
            o.disk = true;
            o.changed = o.items.iter().map(|(k, v)| (k.clone(), Some(v.clone()))).collect();
        }
    }

    /// Removes what is left of chats deleted by another program (the terminal's), and of a write cut
    /// off. Only what nobody used for a day, and nothing while there are no chats to go by.
    fn sweep(&self, chats: &Path) {
        let ids: HashSet<String> = std::fs::read_dir(chats)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(chat_part))
            .collect();
        if ids.is_empty() {
            return;
        }
        let _io = lock(&self.io);
        for (used, _, path) in self.files() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let left = name.ends_with(".tmp") || name.get(..17).is_some_and(|part| !ids.contains(part));
            if left && used.elapsed().is_ok_and(|d| d > Duration::from_secs(86_400)) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    /// How many artifacts have something saved on disk, and the bytes.
    pub fn size(&self) -> (usize, u64) {
        let files = self.files();
        (files.iter().filter(|f| f.2.extension().is_some_and(|e| e == "json")).count(), files.iter().map(|f| f.1).sum())
    }
}

fn forget(o: &mut One) {
    o.items.clear();
    o.changed.clear();
    o.wiped = false;
    o.stamp = None;
    o.turn += 1;
}

fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// ---- the window's own

fn here() -> &'static Saves {
    static S: OnceLock<Saves> = OnceLock::new();
    S.get_or_init(|| Saves::at(store::root().join("artifact-data"), TOTAL))
}

/// What waits for the writing thread: something changed.
static WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

fn wake() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new().name("artifact-data".into()).spawn(writer);
    });
    *lock(&WAKE.0) = true;
    WAKE.1.notify_one();
}

fn writer() {
    here().sweep(&store::chat_dir());
    // who was told that their data couldn't be written
    let mut told: HashSet<String> = HashSet::new();
    loop {
        {
            let mut w = lock(&WAKE.0);
            while !*w {
                // what couldn't be written is tried again now and then
                let wait = if told.is_empty() { Duration::from_secs(3600) } else { Duration::from_secs(10) };
                let (g, out) = WAKE.1.wait_timeout(w, wait).unwrap_or_else(|e| e.into_inner());
                w = g;
                if out.timed_out() && !told.is_empty() {
                    break;
                }
            }
            *w = false;
        }
        if !here().dirty() {
            continue;
        }
        std::thread::sleep(SOON);
        let t0 = Instant::now();
        let failed = here().write();
        for (title, why) in &failed {
            if told.insert(title.clone()) {
                crate::hub::hub().send(crate::hub::Msg::Toast(format!("What “{title}” saved couldn't be written to disk: {why}. It's kept until LocalLM quits."), true));
            }
        }
        if failed.is_empty() {
            told.clear();
        }
        std::thread::sleep(APART.saturating_sub(SOON).max(t0.elapsed() * 5));
    }
}

/// See [`Saves::open`].
pub fn open(chat: &str, artifact: &str, title: &str, disk: bool) -> String {
    let host = here().open(chat, artifact, title, disk);
    wake();
    host
}

pub fn page(host: &str) -> Option<(String, u64)> {
    here().page(host)
}

pub fn turn(host: &str) -> Option<u64> {
    here().turn(host)
}

/// `/keep/HOST/TURN`: what the page around an artifact sends on.
pub fn take(path: &str, body: &[u8]) -> Option<bool> {
    let (host, turn) = path.strip_prefix("/keep/")?.split_once('/')?;
    let has = here().take(host, turn.parse().ok()?, body)?;
    wake();
    Some(has)
}

pub fn has(chat: &str, artifact: &str) -> bool {
    here().has(&host_of(chat, artifact))
}

/// What an app made from the artifact starts with.
pub fn data_for_app(chat: &str, artifact: &str) -> Option<String> {
    let host = host_of(chat, artifact);
    here().has(&host).then(|| here().page(&host).map(|p| p.0)).flatten()
}

pub fn clear(chat: &str, artifact: &str) -> Result<(), String> {
    here().clear(&host_of(chat, artifact))
}

pub fn clear_all() -> Result<(), String> {
    here().clear_all()
}

pub fn size() -> Value {
    let (count, bytes) = here().size();
    json!({"count": count, "bytes": bytes})
}

/// A chat was deleted (`store` says so: its file is gone).
pub fn chat_gone(chat: &str) {
    here().chat_gone(chat);
}

pub fn chat_kept(chat: &str) {
    here().chat_kept(chat);
    wake();
}

/// As LocalLM quits: what changed in the last moments.
pub fn flush() {
    if here().dirty() {
        for (title, why) in here().write() {
            eprintln!("artifact data: what \"{title}\" saved couldn't be written: {why}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("lp-saved-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            Dir(d)
        }
        fn saves(&self) -> Saves {
            Saves::at(self.0.clone(), 1 << 20)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn set(s: &Saves, host: &str, k: &str, v: &str) {
        let body = json!({"items": [[k, v]]}).to_string();
        assert!(s.take(host, s.turn(host).unwrap(), body.as_bytes()).is_some());
    }
    fn data(s: &Saves, host: &str) -> String {
        s.page(host).unwrap().0
    }

    #[test]
    fn what_an_artifact_saved_is_there_after_a_restart_and_only_the_users() {
        let d = Dir::new("restart");
        let s = d.saves();
        let h = s.open("c1", "todo", "To do", true);
        set(&s, &h, "list", "[\"milk\", \"Größe — 日本語\"]");
        // half a character, as a page that packs its data may have
        assert_eq!(s.take(&h, 1, br#"{"items": [["packed", {"j": "\"\\ud800x\""}], ["gone", "x"], ["gone", null]]}"#), Some(true));
        assert!(!d.0.exists(), "written by `write` only");
        assert!(s.write().is_empty() && !s.dirty());

        let s = d.saves();
        assert_eq!(s.open("c1", "todo", "To do", true), h, "the same host");
        assert_eq!(data(&s, &h), r#"[["list","[\"milk\", \"Größe — 日本語\"]"],["packed",{"j":"\"\\ud800x\""}]]"#);
        let other = s.open("c1", "list", "Other", true);
        assert_eq!(data(&s, &other), "[]", "another's is another's");
        assert_ne!(h, s.open("c2", "todo", "To do", true));
        assert_eq!(s.size().0, 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&d.0), mode(&s.path(&h))), (0o700, 0o600));
        }
        // emptied by the page: no file is left
        assert_eq!(s.take(&h, 1, br#"{"clear": true, "items": []}"#), Some(false));
        assert!(s.write().is_empty() && !s.path(&h).exists());
    }

    #[test]
    fn a_temporary_chat_leaves_nothing_until_its_saved() {
        let d = Dir::new("temp");
        let s = d.saves();
        let h = s.open("t1", "x", "X", false);
        set(&s, &h, "a", "1");
        assert!(!s.dirty() && s.write().is_empty() && !d.0.exists());
        assert_eq!(data(&s, &h), r#"[["a","1"]]"#, "while LocalLM runs it's there");
        s.chat_kept("t1");
        s.write();
        assert!(s.path(&h).is_file());
    }

    #[test]
    fn a_deleted_chats_data_goes_and_doesnt_come_back() {
        let d = Dir::new("deleted");
        let s = d.saves();
        let (a, b) = (s.open("c1", "x", "X", true), s.open("c2", "x", "X", true));
        set(&s, &a, "k", "1");
        set(&s, &b, "k", "2");
        s.write();
        // one of the chat's that wasn't opened since the start
        let s = d.saves();
        s.chat_gone("c1");
        assert!(!s.path(&a).exists() && s.path(&b).exists());
        // the page is still open for a moment
        s.open("c2", "x", "X", true);
        s.chat_gone("c2");
        assert_eq!(s.take(&b, 1, br#"{"items": [["k", "3"]]}"#), None);
        assert!(s.write().is_empty() && !s.path(&b).exists());
    }

    #[test]
    fn cleared_data_isnt_brought_back_by_the_page_that_had_it() {
        let d = Dir::new("clear");
        let s = d.saves();
        let h = s.open("c", "x", "X", true);
        set(&s, &h, "k", "1");
        s.write();
        s.clear(&h).unwrap();
        assert!(!s.path(&h).exists() && data(&s, &h) == "[]" && !s.has(&h));
        assert_eq!(s.take(&h, 1, br#"{"items": [["k", "1"]]}"#), None, "of the turn before");
        assert_eq!(s.take(&h, 2, br#"{"items": [["k", "2"]]}"#), Some(true));
        s.write();
        s.clear_all().unwrap();
        assert_eq!((s.size(), s.turn(&h)), ((0, 0), Some(3)));
    }

    #[test]
    fn two_programs_at_once_lose_neither_ones_changes() {
        let d = Dir::new("two");
        let (a, b) = (d.saves(), d.saves());
        let h = a.open("c", "x", "X", true);
        b.open("c", "x", "X", true);
        set(&a, &h, "from-a", "1");
        a.write();
        set(&b, &h, "from-b", "2");
        b.write();
        a.open("c", "x", "X", true);
        assert_eq!(data(&a, &h), r#"[["from-a","1"],["from-b","2"]]"#);
    }

    #[test]
    fn a_write_that_fails_keeps_the_old_file_and_the_new_data() {
        let d = Dir::new("full");
        let s = d.saves();
        let h = s.open("c", "x", "Notes", true);
        set(&s, &h, "k", "old");
        s.write();
        // a folder where the new file would go stands for a full disk
        let block = s.path(&h).with_extension(format!("{}.tmp", std::process::id()));
        std::fs::create_dir_all(block.join("x")).unwrap();
        set(&s, &h, "k", "new");
        assert_eq!(s.write().first().map(|f| f.0.as_str()), Some("Notes"));
        assert!(s.dirty());
        assert!(std::fs::read_to_string(s.path(&h)).unwrap().contains("old"));
        std::fs::remove_dir_all(&block).unwrap();
        assert!(s.write().is_empty() && !s.dirty());
        assert!(std::fs::read_to_string(s.path(&h)).unwrap().contains("new"));
    }

    #[test]
    fn a_damaged_file_costs_its_own_data_only_and_is_kept() {
        let d = Dir::new("damaged");
        let s = d.saves();
        std::fs::create_dir_all(&d.0).unwrap();
        let h = host_of("c", "x");
        std::fs::write(s.path(&h), "{\"v\":1,\"chat\":\"c\",\"ar").unwrap();
        assert_eq!(s.open("c", "x", "X", true), h);
        assert_eq!(data(&s, &h), "[]");
        set(&s, &h, "k", "1");
        assert!(s.write().is_empty());
        let names: Vec<String> = std::fs::read_dir(&d.0).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!((names.len(), names.iter().filter(|n| n.contains(".corrupt-")).count()), (2, 1), "{names:?}");
        // a file that says it's another artifact's isn't read as this one's
        std::fs::write(s.path(&host_of("c", "y")), r#"{"chat":"c","artifact":"x","items":[["k","1"]]}"#).unwrap();
        let y = s.open("c", "y", "Y", true);
        assert_eq!(data(&s, &y), "[]");
    }

    #[test]
    fn the_longest_unused_go_when_there_is_too_much() {
        let d = Dir::new("much");
        let s = Saves::at(d.0.clone(), 3000);
        let hosts: Vec<String> = (0..4).map(|i| s.open("c", &format!("n{i}"), "N", true)).collect();
        let big = "x".repeat(900);
        for (i, h) in hosts.iter().enumerate().take(3) {
            set(&s, h, "k", &big);
            s.write();
            let day = SystemTime::now() - Duration::from_secs(86_400 * (10 - i as u64));
            std::fs::File::options().write(true).open(s.path(h)).unwrap().set_modified(day).unwrap();
        }
        // the oldest is used again
        s.open("c", "n0", "N", true);
        set(&s, &hosts[3], "k", &big);
        s.write();
        assert_eq!(hosts.iter().map(|h| s.path(h).exists()).collect::<Vec<_>>(), [true, false, true, true]);
        // one artifact can't take it all
        let s = d.saves();
        let h = s.open("c", "huge", "H", true);
        let body = json!({"items": [["k", "x".repeat(ONE)]]}).to_string();
        assert_eq!(s.take(&h, 1, body.as_bytes()), None);
    }

    #[test]
    fn leftovers_of_chats_deleted_elsewhere_are_swept_after_a_day() {
        let d = Dir::new("sweep");
        let s = Saves::at(d.0.join("data"), 1 << 20);
        let hosts = [("here", "x"), ("gone", "x"), ("gone-today", "x")].map(|(c, a)| {
            let h = s.open(c, a, "T", true);
            set(&s, &h, "k", "1");
            h
        });
        s.write();
        for h in &hosts[..2] {
            std::fs::File::options().write(true).open(s.path(h)).unwrap().set_modified(SystemTime::now() - Duration::from_secs(2 * 86_400)).unwrap();
        }
        let there = |s: &Saves| hosts.iter().map(|h| s.path(h).exists()).collect::<Vec<_>>();
        s.sweep(&d.0.join("chats"));
        assert_eq!(there(&s), [true, true, true], "no chats to go by");
        std::fs::create_dir_all(d.0.join("chats")).unwrap();
        std::fs::write(d.0.join("chats/here.json"), "{}").unwrap();
        s.sweep(&d.0.join("chats"));
        assert_eq!(there(&s), [true, false, true]);
    }
}
