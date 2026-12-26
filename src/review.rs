//! Review mode's snapshots. Before each task the agent runs in Review mode, the project's files
//! are noted, and copied up to a size, in a folder outside the project. When the task ends, the
//! files that differ are listed for the user to accept or reject. Rejecting a file puts it back as
//! it was, or takes it out of the project if the agent made it. The version it replaces is kept in
//! the store's `rejected/` folder for [`KEEP_DAYS`].
//!
//! The user works in the project too, so a listed file isn't taken for the agent's just because it
//! changed: [`Trace`] says what the agent's calls wrote and when its commands ran, and a change it
//! doesn't explain is listed with a [`Doubt`] (Reject all leaves it, rejecting it asks first). A file
//! that changed after it was listed isn't written over at all: see [`Refused::Changed`].
//!
//! It works with or without git, and never changes the project's git state: git is only asked,
//! read-only (`git ls-files`), which files it tracks and which it ignores.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Write};
use crate::platform;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Folders never looked into, unless git tracks files in them: version control, build output,
/// dependencies and caches.
pub const SKIP_DIRS: &[&str] = &[
    ".git", ".hg", ".svn", ".jj", "target", "node_modules", ".venv", "venv", "__pycache__", ".mypy_cache", ".pytest_cache", ".ruff_cache", ".tox", ".nox", "dist", "build", ".next", ".nuxt",
    ".svelte-kit", ".parcel-cache", ".cache", ".gradle", ".idea", ".direnv", ".terraform", "coverage", "bower_components", ".dart_tool", "Pods", "DerivedData", "zig-cache", "zig-out", ".zig-cache",
];

/// Files bigger than this aren't copied: their changes are listed but can't be undone.
pub const COPY_CAP: u64 = 8 << 20;
/// The copies kept for one project, at most. Past it, files are only noted.
const COPIES_CAP: u64 = 1 << 30;
/// A project with more files than this is too big to review.
const MAX_FILES: usize = 50_000;
/// Diffs are made of text files up to this size.
pub const TEXT_CAP: u64 = 2 << 20;
/// How long the versions Reject took out of a project are kept.
const KEEP_DAYS: u64 = 30;
/// How far a file's time may lie outside a command's and still be the command's work (the screen
/// hears of a command a moment after it starts, and file systems round their times).
const SLACK: i64 = 1;

/// Seconds and nanoseconds since 1970.
pub type Time = (i64, i64);

pub fn now() -> Time {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (d.as_secs() as i64, d.subsec_nanos() as i64)
}

/// What tells one version of a file from another without reading it.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
    ino: u64,
}

impl Stat {
    /// Of the file or link at `p`, whose metadata is `m`.
    fn of(p: &Path, m: &std::fs::Metadata) -> Stat {
        let (size, mtime, ctime, ino) = platform::fs::change_marks(p, m);
        Stat { size, mtime, ctime, ino }
    }

    /// The same file with the same content, moved or not (a move changes only `ctime`).
    fn same_but_moved(&self, o: &Stat) -> bool {
        (self.size, self.mtime, self.ino) == (o.size, o.mtime, o.ino)
    }
}

/// The version of a file at a moment; `None`: no file (or link) was there.
pub type Mark = Option<Stat>;

/// A stretch of time in which the agent may have changed files it didn't name: a command ran, or a
/// subagent worked.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Span {
    id: String,
    from: Time,
    /// `None`: it still goes on.
    to: Option<Time>,
}

/// What is known of the agent's work in a task: enough to tell its changes from the user's, who may
/// be editing in the same project. The screen keeps it, and a copy on disk ([`save_trace`]) for the
/// next start, should this one end before the task does.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Trace {
    /// The files its edits named, each as its last edit left it.
    wrote: BTreeMap<String, Mark>,
    spans: Vec<Span>,
    /// The user used the screen's terminal meanwhile.
    pub term: bool,
    /// The session it worked in.
    pub session: Option<String>,
}

impl Trace {
    /// An edit of the agent's just wrote (or removed) this file.
    pub fn wrote(&mut self, project: &Path, rel: &str) {
        let mut places = Places::new(project);
        self.wrote.insert(rel.to_string(), places.mark(rel));
        // (named through a link inside the project: the file it leads to)
        let real = platform::fs::canonicalize(&project.join(rel)).ok();
        if let Some(r) = real.as_deref().and_then(|p| p.strip_prefix(project).ok()).and_then(relative).filter(|r| r != rel) {
            let mark = places.mark(&r);
            self.wrote.insert(r, mark);
        }
    }

    /// The call `id` begins to run (or goes on after all).
    pub fn starts(&mut self, id: &str) {
        match self.spans.iter_mut().rev().find(|s| s.id == id) {
            Some(s) => s.to = None,
            None => self.spans.push(Span { id: id.into(), from: now(), to: None }),
        }
    }

    /// The call `id` ended, after `secs` (used if its start wasn't seen).
    pub fn ends(&mut self, id: &str, secs: f64) {
        let t = now();
        match self.spans.iter_mut().rev().find(|s| s.id == id) {
            Some(s) => s.to = Some(t),
            None => self.spans.push(Span { id: id.into(), from: (t.0 - secs.ceil() as i64, t.1), to: Some(t) }),
        }
    }

    /// The call `id` doesn't run: it waits for the user's yes, or was refused.
    pub fn waits(&mut self, id: &str) {
        self.spans.retain(|s| s.id != id);
    }

    /// Something of the agent's ran at `t`. One that goes on covers all since, but only if the
    /// task's end was `seen`: else nobody knows when it stopped.
    fn covers(&self, t: Time, seen: bool) -> bool {
        self.spans.iter().any(|s| t >= (s.from.0 - SLACK, s.from.1) && s.to.map_or(seen, |to| t <= (to.0 + SLACK, to.1)))
    }

    fn any(&self, seen: bool) -> bool {
        self.spans.iter().any(|s| seen || s.to.is_some())
    }
}

/// Why a changed file may hold the user's own work.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doubt {
    /// The user used the terminal during the task, and no edit of the agent's named the file.
    Terminal,
    /// The app went before the task's end was seen: the user may have worked on since.
    Unseen,
    /// It changed again after it was listed.
    Since,
    /// It changed when nothing of the agent's ran that could have.
    Aside,
    /// It's older than the task: a file that was elsewhere before, perhaps the user's only copy.
    Moved,
}

impl Doubt {
    /// Its tag in the list.
    pub fn tag(self) -> &'static str {
        if self == Doubt::Terminal { "terminal" } else { "yours?" }
    }

    /// Why `file` is asked about before it's rejected.
    pub fn why(self, file: &str) -> String {
        match self {
            Doubt::Terminal => format!("{file} changed while you were using the terminal, so it may hold your own work."),
            Doubt::Unseen => format!("LocalLM closed before the task ended, so it can't tell whether {file} holds the agent's work or yours."),
            Doubt::Since => format!("{file} changed again after the task ended, so it may hold your own work."),
            Doubt::Aside => format!("{file} changed while the agent wasn't changing files, so it may hold your own work."),
            Doubt::Moved => format!("{file} is older than the task, so it may be a file of yours that was moved here."),
        }
    }

    /// The line over a list with such files.
    pub fn banner(kinds: &BTreeSet<Doubt>) -> String {
        let mut out = vec![];
        if kinds.contains(&Doubt::Terminal) {
            out.push("Files marked TERMINAL changed while you were using the terminal, so they may be your own work.");
        }
        let others: Vec<&Doubt> = kinds.iter().filter(|d| **d != Doubt::Terminal).collect();
        match others[..] {
            [] => {}
            [Doubt::Unseen] => out.push("LocalLM closed before this task ended, so it can't tell whether files marked YOURS? hold the agent's work or yours."),
            [Doubt::Since] => out.push("Files marked YOURS? changed again after the task ended, so they may hold your own work."),
            [Doubt::Aside] => out.push("Files marked YOURS? changed while the agent wasn't changing files, so they may be your own work."),
            [Doubt::Moved] => out.push("Files marked YOURS? are older than the task, so they may be files of yours that were moved."),
            _ => out.push("Files marked YOURS? may be your own work."),
        }
        if out.is_empty() {
            return String::new();
        }
        format!("{} Reject all leaves them alone, and rejecting one asks first.", out.join(" "))
    }
}

/// Why a file wasn't put back.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// It isn't the version the user was shown any more.
    Changed,
    Failed(String),
}

/// A file as it was before the changes under review.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Base {
    stat: Stat,
    /// Permission bits.
    mode: u32,
    /// Its copy in `copies/`; `None` when it was too big to keep.
    copy: Option<String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
struct State {
    project: String,
    /// The files before the changes under review, by path relative to the project.
    base: BTreeMap<String, Base>,
    /// The folders there were then (a rejected new file takes only folders the agent made).
    dirs: BTreeSet<String>,
    /// Changed files the user hasn't accepted or rejected yet.
    pending: BTreeSet<String>,
    /// A task is under way, or was when the panel closed: its changes aren't listed yet.
    active: bool,
    /// A snapshot was taken (with none, there's nothing to compare with).
    prepared: bool,
    next_copy: u64,
    /// The files there were then that weren't watched (ignored by git, say): never taken for new
    /// files of the agent's when git starts to track them or stops ignoring them.
    #[serde(default)]
    unwatched: BTreeSet<String>,
    /// The folders of [`SKIP_DIRS`] there were then: what git starts to track in them isn't the
    /// agent's either (in a folder the agent made, it is).
    #[serde(default)]
    skipped: BTreeSet<String>,
    /// The symbolic links there were then, and where they pointed.
    #[serde(default)]
    links: BTreeMap<String, String>,
    /// There were too many files to note all of `unwatched`.
    #[serde(default)]
    cut: bool,
    /// When the snapshot was begun.
    #[serde(default)]
    at: Time,
    /// Each pending file as it was when the task ended.
    #[serde(default)]
    listed: BTreeMap<String, Mark>,
    /// The pending files that may hold the user's own work. A doubt stays until the file is
    /// accepted or rejected: what the agent writes over the user's work later doesn't undo it.
    #[serde(default)]
    doubts: BTreeMap<String, Doubt>,
    /// The session whose task changed each pending file.
    #[serde(default)]
    by: BTreeMap<String, String>,
}

/// What [`Store::walk`] found.
struct Walk {
    /// The files to watch.
    files: BTreeSet<String>,
    dirs: BTreeSet<String>,
    unwatched: BTreeSet<String>,
    skipped: BTreeSet<String>,
    links: BTreeMap<String, String>,
    cut: bool,
}

/// Looks at the project's files without following a link out of it: a folder the agent (or anyone)
/// replaced by a link leads to files that aren't the project's.
struct Places<'a> {
    project: &'a Path,
    /// Folders looked at, and whether each stands in the way (a link or a file).
    known: HashMap<String, bool>,
}

impl<'a> Places<'a> {
    fn new(project: &'a Path) -> Places<'a> {
        Places { project, known: HashMap::new() }
    }

    /// The outermost folder on the way to `rel` that is no folder now, but a link or a file.
    fn blocked(&mut self, rel: &str) -> Option<String> {
        ancestors(rel).into_iter().rev().find(|d| {
            if let Some(b) = self.known.get(d) {
                return *b;
            }
            let b = std::fs::symlink_metadata(self.project.join(d)).is_ok_and(|m| !m.is_dir());
            self.known.insert(d.clone(), b);
            b
        })
    }

    fn meta(&mut self, rel: &str) -> Option<std::fs::Metadata> {
        if self.blocked(rel).is_some() {
            return None;
        }
        std::fs::symlink_metadata(self.project.join(rel)).ok()
    }

    /// The file or link at `rel` (a folder is neither).
    fn mark(&mut self, rel: &str) -> Mark {
        self.meta(rel).filter(|m| !m.is_dir()).map(|m| Stat::of(&self.project.join(rel), &m))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

/// A side of a change.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    Binary,
    TooBig,
    Missing,
}

/// A changed file, for the review list.
#[derive(Clone, Debug)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
    pub before: Content,
    pub after: Content,
    /// False when there's no copy of the old file (too big, or it couldn't be read).
    pub can_reject: bool,
    /// It may hold the user's own work.
    pub doubt: Option<Doubt>,
    /// The version `after` shows: Reject writes over no other.
    pub mark: Mark,
    /// The session whose task changed it.
    pub by: Option<String>,
}

/// What a Reject did.
#[derive(Debug)]
pub struct Rejection {
    /// The files put back (or taken out).
    pub done: Vec<String>,
    /// Those left as they are, and why.
    pub left: Vec<(String, Refused)>,
    /// Where the versions taken out are kept.
    pub kept: Option<PathBuf>,
    /// Whether the list was saved. (If not, the files are done all the same.)
    pub saved: Result<(), String>,
}

/// One project's snapshot, kept in `~/local-llm/code-review/<name>-<hash>/`.
pub struct Store {
    dir: PathBuf,
    project: PathBuf,
    state: State,
    /// A task ended (or the app did, during it) and its changes aren't listed yet.
    owed: bool,
}

/// Every project's store.
fn stores_root() -> PathBuf {
    crate::store::root().join("code-review")
}

/// The name of a project's store (`project` as [`platform::fs::canonicalize`] spells it).
fn leaf(project: &Path) -> String {
    let name: String = project.file_name().map(|n| n.to_string_lossy().chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')).take(40).collect()).unwrap_or_default();
    format!("{name}-{:016x}", fnv1a(project.as_os_str().as_encoded_bytes()))
}

/// A small file of the project's store, apart from its state; `None` before Review was used there.
fn beside(project: &Path, file: &str) -> Option<PathBuf> {
    let dir = stores_root().join(leaf(&platform::fs::canonicalize(project).ok()?));
    dir.join("state.json").is_file().then(|| dir.join(file))
}

fn save_beside(project: &Path, file: &str, text: Option<String>) {
    let Some(path) = beside(project, file) else { return };
    let Some(text) = text else {
        let _ = std::fs::remove_file(path);
        return;
    };
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let made = platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&tmp).and_then(|mut f| f.write_all(text.as_bytes()));
    if made.is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

const TRACE: &str = "trace.json";
const UNHEARD: &str = "unheard.json";

/// Keeps the trace of the task under way, for a next start that has to list its changes.
pub fn save_trace(project: &Path, t: &Trace) {
    save_beside(project, TRACE, serde_json::to_string(t).ok());
}

/// The files the user rejected that a session's agent hasn't heard of yet, by session.
pub fn load_unheard(project: &Path) -> BTreeMap<String, Vec<String>> {
    beside(project, UNHEARD).and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_unheard(project: &Path, files: &BTreeMap<String, Vec<String>>) {
    save_beside(project, UNHEARD, (!files.is_empty()).then(|| serde_json::to_string(files).ok()).flatten());
}

impl Store {
    /// The project's store, made on first use.
    pub fn open(project: &Path) -> Result<Store, String> {
        Store::open_in(&stores_root(), project, true)?.ok_or_else(|| "Couldn't make the review store.".to_string())
    }

    /// The project's store if Review mode was ever used there; nothing is made otherwise.
    pub fn existing(project: &Path) -> Result<Option<Store>, String> {
        Store::open_in(&stores_root(), project, false)
    }

    pub fn open_in(root: &Path, project: &Path, make: bool) -> Result<Option<Store>, String> {
        let project = crate::platform::fs::canonicalize(project).map_err(|e| format!("Couldn't open {}: {e}", project.display()))?;
        let leaf = leaf(&project);
        if !make && !root.join(&leaf).join("state.json").is_file() {
            return Ok(None);
        }
        std::fs::create_dir_all(root).map_err(|e| format!("Couldn't create {}: {e}", root.display()))?;
        // the stores' folder spelled as the walk spells the project's paths (`HOME` may differ in
        // case or links), so a project that holds it leaves it out
        let root = crate::platform::fs::canonicalize(root).map_err(|e| format!("Couldn't open {}: {e}", root.display()))?;
        let dir = root.join(leaf);
        let key = project.to_string_lossy().into_owned();
        // a store that can't be read (or is another folder's) is put aside, never written over: it
        // may hold the only copies of the user's files
        let state = match std::fs::read(dir.join("state.json")) {
            Ok(b) => match serde_json::from_slice::<State>(&b).ok().filter(|s| s.project == key) {
                Some(s) => Some(s),
                None => {
                    let aside = dir.with_file_name(format!("{}.unreadable-{}", dir.file_name().unwrap_or_default().to_string_lossy(), now().0));
                    std::fs::rename(&dir, &aside).map_err(|e| format!("The review store {} can't be read, nor put aside: {e}", dir.display()))?;
                    None
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("Couldn't read the review store {}: {e}", dir.display())),
        };
        for d in [&dir, &dir.join("copies")] {
            std::fs::create_dir_all(d).map_err(|e| format!("Couldn't create {}: {e}", d.display()))?;
        }
        let _ = platform::fs::set_mode(&dir, 0o700);
        let state = state.unwrap_or(State { project: key, ..State::default() });
        let owed = state.active;
        Ok(Some(Store { dir, project, state, owed }))
    }

    /// A task was under way when the app last closed, or its changes couldn't be listed:
    /// [`Store::finish_unseen`] is due.
    pub fn owed(&self) -> bool {
        self.owed
    }

    #[cfg(test)]
    fn active(&self) -> bool {
        self.state.active
    }

    /// Before a task: notes (and copies) the project's files, except those with changes still
    /// under review, which keep their older copy.
    pub fn prepare(&mut self) -> Result<(), String> {
        // the last task's changes first: this snapshot would take them for the user's
        if self.owed {
            self.finish_unseen()?;
        }
        self.drop_old_rejected();
        self.drop_unused_copies();
        let was = self.state.clone();
        let done = self.note_all().and_then(|_| self.save());
        if done.is_err() {
            // as it was (the copies just made go)
            self.state = was;
        }
        self.drop_unused_copies();
        done
    }

    fn note_all(&mut self) -> Result<(), String> {
        let at = now();
        let Walk { files, dirs, unwatched, mut skipped, links, cut } = self.walk()?;
        // what waits for review and changed since it was listed isn't (all) the agent's
        let mut places = Places::new(&self.project);
        for rel in &self.state.pending {
            let since = match self.state.listed.get(rel) {
                Some(m) if *m == places.mark(rel) => continue,
                Some(_) => Doubt::Since,
                None => Doubt::Unseen,
            };
            self.state.doubts.entry(rel.clone()).or_insert(since);
        }
        let old = std::mem::take(&mut self.state.base);
        let mut base = BTreeMap::new();
        let mut used = 0;
        for rel in &self.state.pending {
            if let Some(b) = old.get(rel) {
                used += if b.copy.is_some() { b.stat.size } else { 0 };
                base.insert(rel.clone(), b.clone());
            }
        }
        let todo: Vec<&String> = files.iter().filter(|r| !self.state.pending.contains(*r)).collect();
        for rel in todo {
            let path = self.project.join(rel);
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            let kept = old.get(rel).filter(|b| b.stat == Stat::of(&path, &meta) && (b.copy.is_some() || b.stat.size > COPY_CAP)).cloned();
            let b = match kept {
                Some(b) => b,
                None => match self.note(rel, &meta, used) {
                    Ok(b) => b,
                    // (it went meanwhile)
                    Err(_) if std::fs::symlink_metadata(self.project.join(rel)).is_err() => continue,
                    Err(e) => return Err(e),
                },
            };
            used += if b.copy.is_some() { b.stat.size } else { 0 };
            base.insert(rel.clone(), b);
        }
        let st = &mut self.state;
        let old_links = std::mem::take(&mut st.links);
        st.links = links.into_iter().filter(|(r, _)| !st.pending.contains(r)).collect();
        st.links.extend(old_links.into_iter().filter(|(r, _)| st.pending.contains(r)));
        // folders that may hold a new file still under review may be the agent's
        let made: BTreeSet<String> = st.pending.iter().filter(|r| !base.contains_key(*r)).flat_map(|r| ancestors(r)).collect();
        if st.pending.is_empty() {
            st.dirs = dirs;
        } else {
            st.dirs.extend(dirs.into_iter().filter(|d| !made.contains(d)));
        }
        skipped.retain(|d| !made.contains(d));
        st.unwatched = unwatched;
        st.skipped = skipped;
        st.base = base;
        st.cut = cut;
        st.at = at;
        st.active = true;
        st.prepared = true;
        Ok(())
    }

    /// A snapshot no task will follow.
    pub fn disarm(&mut self) -> Result<(), String> {
        if !self.state.active {
            return Ok(());
        }
        self.state.active = false;
        self.save()
    }

    /// Lists the changes of a task whose end nobody saw (the app was closed or killed during it),
    /// with what its trace on disk says.
    pub fn finish_unseen(&mut self) -> Result<(), String> {
        let t = std::fs::read(self.dir.join(TRACE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        self.list(&t, false, false)
    }

    /// After a task: works out which files changed since [`Store::prepare`]. `more`: a subagent works
    /// on, so the snapshot stays in use.
    pub fn finish(&mut self, t: &Trace, more: bool) -> Result<(), String> {
        self.list(t, true, more)
    }

    fn list(&mut self, t: &Trace, seen: bool, more: bool) -> Result<(), String> {
        if !self.state.prepared {
            return Ok(());
        }
        self.owed = true;
        let files = self.walk()?.files;
        let mut places = Places::new(&self.project);
        let mut found: BTreeMap<String, Mark> = BTreeMap::new();
        let st = &self.state;
        for (rel, b) in &st.base {
            match places.meta(rel) {
                Some(m) if m.is_file() && self.same(b, &m, &self.project.join(rel)) => {}
                m => {
                    found.insert(rel.clone(), m.filter(|m| !m.is_dir()).map(|m| Stat::of(&self.project.join(rel), &m)));
                }
            }
        }
        for (rel, to) in &st.links {
            if !self.is_link_to(&mut places, rel, to) {
                found.insert(rel.clone(), places.mark(rel));
            }
        }
        // new files are the agent's, but not one that was there unwatched (Reject would take it)
        let there = |r: &String| st.unwatched.contains(r) || ancestors(r).iter().any(|d| st.skipped.contains(d));
        for rel in files {
            if st.base.contains_key(&rel) || st.links.contains_key(&rel) || there(&rel) {
                continue;
            }
            let mark = places.mark(&rel);
            // (with more files than could be noted, one that hasn't changed since before the snapshot
            // was one of those)
            if st.cut && !st.pending.contains(&rel) && mark.is_some_and(|m| m.ctime < st.at) {
                continue;
            }
            found.insert(rel, mark);
        }
        // the user's files with a copy, to know one that was only moved: nothing of it can be lost
        let safe: HashMap<u64, &Stat> = st.base.iter().filter(|(r, b)| b.copy.is_some() && found.contains_key(*r)).map(|(_, b)| (b.stat.ino, &b.stat)).collect();
        let (mut doubts, mut by) = (BTreeMap::new(), BTreeMap::new());
        for (rel, mark) in &found {
            let before = st.listed.get(rel).filter(|_| st.pending.contains(rel));
            let new = !st.base.contains_key(rel) && !st.links.contains_key(rel);
            let moved = new && mark.is_some_and(|m| m.ino != 0 && safe.get(&m.ino).is_some_and(|b| b.same_but_moved(&m)));
            let doubt = if let Some(d) = st.doubts.get(rel) {
                Some(*d)
            } else if t.wrote.get(rel) == Some(mark) || before == Some(mark) || (moved && t.any(seen)) {
                None
            } else if st.pending.contains(rel) && before.is_none() {
                Some(Doubt::Unseen)
            } else if t.term && !t.wrote.contains_key(rel) {
                Some(Doubt::Terminal)
            } else if !mark.map_or(t.any(seen), |m| t.covers(m.ctime, seen)) {
                Some(if before.is_some() {
                    Doubt::Since
                } else if !seen {
                    Doubt::Unseen
                } else {
                    Doubt::Aside
                })
            } else if new && mark.is_some_and(|m| m.mtime < st.at) {
                Some(Doubt::Moved)
            } else {
                None
            };
            doubts.extend(doubt.map(|d| (rel.clone(), d)));
            let session = if before == Some(mark) { st.by.get(rel) } else { t.session.as_ref().or(st.by.get(rel)) };
            by.extend(session.map(|s| (rel.clone(), s.clone())));
        }
        self.state.pending = found.keys().cloned().collect();
        self.state.listed = found;
        self.state.doubts = doubts;
        self.state.by = by;
        self.state.active = more;
        self.save()?;
        self.owed = false;
        if !more {
            let _ = std::fs::remove_file(self.dir.join(TRACE));
        }
        Ok(())
    }

    /// Drops from the list what needs no review any more: a file that is back as it was, or a new
    /// one that's gone.
    pub fn refresh(&mut self) {
        let mut places = Places::new(&self.project);
        let settled: Vec<String> = self
            .state
            .pending
            .iter()
            .filter(|rel| match (self.state.base.get(*rel), self.state.links.get(*rel)) {
                (Some(b), _) => places.meta(rel).is_some_and(|m| m.is_file() && self.same(b, &m, &self.project.join(rel))),
                (_, Some(to)) => self.is_link_to(&mut places, rel, to),
                _ => places.blocked(rel).is_none() && std::fs::symlink_metadata(self.project.join(rel)).is_err(),
            })
            .cloned()
            .collect();
        for rel in &settled {
            self.settle(rel);
        }
        if !settled.is_empty() {
            let _ = self.save();
        }
    }

    /// The changes waiting for the user, by path.
    pub fn changes(&self) -> Vec<Change> {
        let st = &self.state;
        let mut places = Places::new(&self.project);
        st.pending
            .iter()
            .map(|rel| {
                let path = self.project.join(rel);
                let (base, link) = (st.base.get(rel), st.links.get(rel));
                // (its mark first: a version written while it's read isn't the one shown)
                let meta = places.meta(rel).filter(|m| !m.is_dir());
                let mark = meta.as_ref().map(|m| Stat::of(&path, m));
                let kind = match (base.is_some() || link.is_some(), &mark) {
                    (false, _) => ChangeKind::Added,
                    (true, None) => ChangeKind::Deleted,
                    _ => ChangeKind::Modified,
                };
                let before = match (base, link) {
                    (Some(Base { copy: Some(c), .. }), _) => content(&self.dir.join("copies").join(c)),
                    (Some(_), _) => Content::TooBig,
                    (_, Some(to)) => link_text(Path::new(to)),
                    _ => Content::Missing,
                };
                let after = match &meta {
                    None => Content::Missing,
                    Some(m) if m.is_symlink() => std::fs::read_link(&path).map_or(Content::Missing, |to| link_text(&to)),
                    Some(m) if m.is_file() => content(&path),
                    Some(_) => Content::Binary,
                };
                let doubt = st.doubts.get(rel).copied().or(match st.listed.get(rel) {
                    Some(m) if *m == mark => None,
                    Some(_) => Some(Doubt::Since),
                    None => Some(Doubt::Unseen),
                });
                Change { path: rel.clone(), kind, before, after, can_reject: base.is_none_or(|b| b.copy.is_some()), doubt, mark, by: st.by.get(rel).cloned() }
            })
            .collect()
    }

    /// Keeps the files as they are now: those it could, and the first thing that went wrong.
    pub fn accept(&mut self, files: &[String]) -> (Vec<String>, Result<(), String>) {
        let (mut done, mut first) = (vec![], Ok(()));
        for rel in files.iter().filter(|r| self.state.pending.contains(*r)).cloned().collect::<Vec<_>>() {
            let noted = match Places::new(&self.project).meta(&rel) {
                Some(m) if m.is_file() => {
                    let used = self.state.base.iter().filter(|(r, b)| **r != rel && b.copy.is_some()).map(|(_, b)| b.stat.size).sum();
                    self.note(&rel, &m, used).map(Some)
                }
                _ => Ok(None),
            };
            match noted {
                Ok(b) => {
                    self.settle(&rel);
                    self.state.base.remove(&rel);
                    self.state.links.remove(&rel);
                    self.state.base.extend(b.map(|b| (rel.clone(), b)));
                    // its folders are the user's now
                    self.state.dirs.extend(ancestors(&rel));
                    done.push(rel);
                }
                Err(e) if first.is_ok() => first = Err(e),
                Err(_) => {}
            }
        }
        let saved = self.save();
        // (the copies accepted files had go only once nothing on disk names them)
        if saved.is_ok() {
            self.drop_unused_copies();
        }
        (done, first.and(saved))
    }

    /// Puts files back as they were before the task, or takes them out of the project if the agent
    /// made them. Each comes with the version the user was shown: one that isn't that version any
    /// more is left as it is ([`Refused::Changed`]). What was there goes to `rejected/`.
    pub fn reject(&mut self, files: &[(String, Mark)]) -> Rejection {
        let mut out = Rejection { done: vec![], left: vec![], kept: None, saved: Ok(()) };
        let keep = self.rejected_dir();
        // new files first: one may be in the way of a file or folder that was there
        let (new, old): (Vec<_>, Vec<_>) = files.iter().filter(|(r, _)| self.state.pending.contains(r)).partition(|(r, _)| !self.state.base.contains_key(r) && !self.state.links.contains_key(r));
        for (rel, shown) in new.into_iter().chain(old) {
            match self.put_back(rel, shown, &keep) {
                Ok(()) => {
                    self.settle(rel);
                    out.done.push(rel.clone());
                }
                Err(e) => out.left.push((rel.clone(), e)),
            }
        }
        out.done.sort();
        if keep.is_dir() {
            out.kept = Some(keep);
        }
        if !out.done.is_empty() {
            out.saved = self.save();
        }
        out
    }

    fn put_back(&mut self, rel: &str, shown: &Mark, keep: &Path) -> Result<(), Refused> {
        let failed = |e: String| Refused::Failed(e);
        let mut places = Places::new(&self.project);
        if let Some(d) = places.blocked(rel) {
            return Err(failed(format!("{d} isn't a folder any more, so {rel} was left as it is.")));
        }
        let path = self.project.join(rel);
        let is_dir = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        if places.mark(rel) != *shown {
            return Err(Refused::Changed);
        }
        let (base, link) = (self.state.base.get(rel).cloned(), self.state.links.get(rel).cloned());
        if base.is_none() && link.is_none() {
            if is_dir {
                return Err(failed(format!("{rel} is a folder now, so it was left as it is.")));
            }
            if let Some(shown) = shown {
                self.take_out(rel, &path, shown, &keep.join(rel))?;
            }
            // and the folders the agent made for it, once empty
            for d in ancestors(rel) {
                if self.state.dirs.contains(&d) || std::fs::remove_dir(self.project.join(&d)).is_err() {
                    break;
                }
            }
            return Ok(());
        }
        // the old version beside it first, whole, so the last step is one rename
        let parent = path.parent().unwrap_or(&self.project).to_path_buf();
        std::fs::create_dir_all(&parent).map_err(|e| failed(format!("Couldn't create {}: {e}", parent.display())))?;
        let t = now();
        let tmp = parent.join(format!(".llm-panel-{}-{}-{}", std::process::id(), t.0, t.1));
        let made = match (&base, &link) {
            (Some(Base { copy: Some(c), mode, stat }), _) => {
                let copy = self.dir.join("copies").join(c);
                if std::fs::metadata(&copy).is_ok_and(|m| m.len() != stat.size) {
                    return Err(failed(format!("The copy of {rel} isn't whole, so it can't be put back.")));
                }
                copy_file(&copy, &tmp, *mode, true).and_then(|_| platform::fs::set_mode(&tmp, *mode).map_err(|e| e.to_string()))
            }
            (Some(_), _) => return Err(failed(format!("There's no copy of {rel} (it was too big, or couldn't be read), so it can't be put back."))),
            (_, Some(to)) => platform::fs::symlink(Path::new(to), &tmp).map_err(|e| e.to_string()),
            _ => Ok(()),
        };
        let undo = |e: Refused| {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        };
        if let Err(e) = made {
            return undo(failed(format!("Couldn't put back {rel}: {e}")));
        }
        if shown.is_some() {
            if let Err(e) = keep_copy(&path, &keep.join(rel)) {
                return undo(failed(format!("Couldn't keep a copy of {rel} as it is now, so it was left alone: {e}")));
            }
            // (nobody wrote to it while it was copied)
            if places.mark(rel) != *shown {
                return undo(Refused::Changed);
            }
        } else if is_dir {
            // (only an empty one goes)
            if std::fs::remove_dir(&path).is_err() {
                return undo(failed(format!("{rel} is a folder with files now, so it was left as it is.")));
            }
        } else if std::fs::symlink_metadata(&path).is_ok() {
            return undo(Refused::Changed);
        }
        if let Err(e) = std::fs::rename(&tmp, &path) {
            return undo(failed(format!("Couldn't put back {rel}: {e}")));
        }
        // (its copy stays the same; the file is new, so note it again)
        if let (Ok(m), Some(b)) = (std::fs::symlink_metadata(&path), self.state.base.get_mut(rel)) {
            b.stat = Stat::of(&path, &m);
        }
        Ok(())
    }

    /// Moves a new file of the agent's out of the project, to `to`.
    fn take_out(&self, rel: &str, path: &Path, shown: &Stat, to: &Path) -> Result<(), Refused> {
        let failed = |e: String| Refused::Failed(format!("Couldn't keep a copy of {rel}, so it was left alone: {e}"));
        std::fs::create_dir_all(to.parent().unwrap_or(&self.dir)).map_err(|e| failed(e.to_string()))?;
        if std::fs::rename(path, to).is_ok() {
            // (the very version shown, not one written in the last instant)
            let same = std::fs::symlink_metadata(to).is_ok_and(|m| Stat::of(to, &m).same_but_moved(shown));
            if !same && std::fs::symlink_metadata(path).is_err() && std::fs::rename(to, path).is_ok() {
                return Err(Refused::Changed);
            }
            return Ok(());
        }
        // another disk
        keep_copy(path, to).map_err(failed)?;
        if Places::new(&self.project).mark(rel) != Some(*shown) {
            return Err(Refused::Changed);
        }
        std::fs::remove_file(path).map_err(|e| Refused::Failed(format!("Couldn't remove {rel}: {e}")))
    }

    /// The folder for what one Reject takes out (made when something goes in).
    fn rejected_dir(&self) -> PathBuf {
        let root = self.dir.join("rejected");
        let name = chrono::Local::now().format("%Y-%m-%d-%H%M%S").to_string();
        let mut dir = root.join(&name);
        let mut n = 2;
        while dir.exists() {
            dir = root.join(format!("{name}-{n}"));
            n += 1;
        }
        dir
    }

    fn drop_old_rejected(&self) {
        for e in std::fs::read_dir(self.dir.join("rejected")).into_iter().flatten().flatten() {
            let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a.as_secs() > KEEP_DAYS * 24 * 3600) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    /// The file needs no review any more.
    fn settle(&mut self, rel: &str) {
        self.state.pending.remove(rel);
        self.state.listed.remove(rel);
        self.state.doubts.remove(rel);
        self.state.by.remove(rel);
    }

    fn is_link_to(&self, places: &mut Places, rel: &str, to: &str) -> bool {
        places.meta(rel).is_some_and(|m| m.is_symlink()) && std::fs::read_link(self.project.join(rel)).is_ok_and(|t| t == Path::new(to))
    }

    /// Notes a file, and copies it if it's small enough and there's room.
    fn note(&mut self, rel: &str, meta: &std::fs::Metadata, used: u64) -> Result<Base, String> {
        let mut b = Base { stat: Stat::of(&self.project.join(rel), meta), mode: platform::fs::mode(meta) & 0o7777, copy: None };
        if meta.len() > COPY_CAP || used + meta.len() > COPIES_CAP {
            return Ok(b);
        }
        let path = self.project.join(rel);
        // a file nobody here may read has no copy; the others can still be reviewed
        if std::fs::File::open(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) {
            return Ok(b);
        }
        self.state.next_copy += 1;
        let name = format!("{:016x}", self.state.next_copy);
        let copy = self.dir.join("copies").join(&name);
        copy_file(&path, &copy, 0o600, false).map_err(|e| format!("Couldn't copy {rel} for review: {e}"))?;
        // (someone wrote to it since: the copy is of that version)
        if let Ok(m) = std::fs::symlink_metadata(&path).map(|m| Stat::of(&path, &m))
            && m != b.stat
            && std::fs::metadata(&copy).is_ok_and(|c| c.len() == m.size)
        {
            b.stat = m;
        }
        b.copy = Some(name);
        Ok(b)
    }

    fn same(&self, b: &Base, m: &std::fs::Metadata, path: &Path) -> bool {
        // (Windows' clock for files goes in steps of up to 16 ms: what was written right before the
        // snapshot can be written again with the same time and size, so its bytes are looked at)
        let sure = !platform::WINDOWS || b.copy.is_none() || b.stat.mtime.max(b.stat.ctime) < (self.state.at.0 - 1, self.state.at.1);
        if sure && Stat::of(path, m) == b.stat {
            return true;
        }
        match &b.copy {
            Some(c) if m.len() == b.stat.size => same_bytes(&self.dir.join("copies").join(c), path),
            _ => false,
        }
    }

    fn drop_unused_copies(&self) {
        let used: BTreeSet<&str> = self.state.base.values().filter_map(|b| b.copy.as_deref()).collect();
        for e in std::fs::read_dir(self.dir.join("copies")).into_iter().flatten().flatten() {
            if !used.contains(e.file_name().to_string_lossy().as_ref()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    fn save(&self) -> Result<(), String> {
        let path = self.dir.join("state.json");
        let tmp = self.dir.join("state.json.tmp");
        let _ = std::fs::remove_file(&tmp);
        let text = serde_json::to_vec(&self.state).map_err(|e| e.to_string())?;
        let mut f = platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&tmp).map_err(|e| format!("Couldn't save the review: {e}"))?;
        f.write_all(&text).and_then(|_| f.sync_all()).map_err(|e| format!("Couldn't save the review: {e}"))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("Couldn't save the review: {e}"))
    }

    /// The files to watch and the folders there are, relative to the project. In a git work tree:
    /// the files git tracks, and the untracked ones it doesn't ignore. Otherwise every file. Never
    /// what a link leads to, nor untracked files in [`SKIP_DIRS`] or in this store. Then the files
    /// there that aren't watched (outside [`SKIP_DIRS`]), the folders of [`SKIP_DIRS`] there are, and
    /// the links (the same ones as files; the others count as not watched).
    fn walk(&self) -> Result<Walk, String> {
        let limit = MAX_FILES * 4;
        let mut f = Found { skip: self.stores(), limit, files: vec![], links: vec![], dirs: BTreeSet::new(), skipped: BTreeSet::new() };
        f.look(&self.project, "");
        let cut = f.files.len() >= limit;
        let mut places = Places::new(&self.project);
        let mut watched_links: BTreeSet<String> = BTreeSet::new();
        let files: BTreeSet<String> = match git_files(&self.project) {
            Some((tracked, others)) => {
                let skipped = |r: &String| r.split('/').any(|c| SKIP_DIRS.contains(&c));
                let mut files = BTreeSet::new();
                for r in tracked.into_iter().chain(others.into_iter().filter(|r| !skipped(r))) {
                    match places.meta(&r) {
                        Some(m) if self.project.join(&r).starts_with(self.stores()) || m.is_dir() => {}
                        Some(m) if m.is_symlink() => drop(watched_links.insert(r)),
                        Some(m) if m.is_file() => drop(files.insert(r)),
                        _ => {}
                    }
                }
                files
            }
            None if cut => return Err(too_many()),
            None => {
                watched_links.extend(f.links.iter().cloned());
                f.files.iter().cloned().collect()
            }
        };
        if files.len() > MAX_FILES {
            return Err(too_many());
        }
        let mut dirs = f.dirs;
        for f in &files {
            dirs.extend(ancestors(f));
        }
        let unwatched = f.files.into_iter().filter(|r| !files.contains(r)).chain(f.links.into_iter().filter(|r| !watched_links.contains(r))).collect();
        let links = watched_links.into_iter().filter_map(|r| Some((r.clone(), std::fs::read_link(self.project.join(&r)).ok()?.to_str()?.to_string()))).collect();
        Ok(Walk { files, dirs, unwatched, skipped: f.skipped, links, cut })
    }

    /// The folder of every project's store (left out of a project that holds it).
    fn stores(&self) -> &Path {
        self.dir.parent().unwrap_or(&self.dir)
    }
}

fn too_many() -> String {
    format!("This project has more than {MAX_FILES} files, too many to review. Use Ask or Turbo mode here.")
}

/// Every file, link and folder of a project, past the folder `skip`; at most `limit` files. The
/// folders of [`SKIP_DIRS`] aren't looked into: they go in `skipped`.
struct Found<'a> {
    skip: &'a Path,
    limit: usize,
    files: Vec<String>,
    links: Vec<String>,
    dirs: BTreeSet<String>,
    skipped: BTreeSet<String>,
}

impl Found<'_> {
    fn look(&mut self, dir: &Path, rel: &str) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            if self.files.len() >= self.limit {
                return;
            }
            let Some(name) = e.file_name().to_str().map(String::from) else { continue };
            let Ok(ft) = e.file_type() else { continue };
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if ft.is_dir() {
                let p = e.path();
                if SKIP_DIRS.contains(&name.as_str()) {
                    self.skipped.insert(r);
                } else if p != self.skip {
                    self.dirs.insert(r.clone());
                    self.look(&p, &r);
                }
            } else if ft.is_symlink() {
                self.links.push(r);
            } else if ft.is_file() {
                self.files.push(r);
            }
        }
    }
}

/// Asks git, read-only, for the files it tracks under `project` and the untracked ones it
/// doesn't ignore, relative to `project`. `None` if it isn't a git work tree.
fn git_files(project: &Path) -> Option<(Vec<String>, Vec<String>)> {
    let ls = |extra: &[&str]| -> Option<Vec<String>> {
        let out = platform::command("git")
            .arg("-C")
            .arg(project)
            .args(["-c", "core.fsmonitor=false", "-c", "core.quotepath=false", "ls-files", "-z"])
            .args(extra)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        Some(out.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()).filter_map(|p| std::str::from_utf8(p).ok()).map(String::from).collect())
    };
    let tracked = ls(&["--cached"])?;
    let others = ls(&["--others", "--exclude-standard"])?;
    Some((tracked, others))
}

/// A path inside the project as the store names it, `/`-separated.
fn relative(p: &Path) -> Option<String> {
    p.components().map(|c| c.as_os_str().to_str()).collect::<Option<Vec<_>>>().map(|v| v.join("/"))
}

/// `a/b/c.rs` → `a/b`, `a`.
fn ancestors(rel: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = rel;
    while let Some((head, _)) = cur.rsplit_once('/') {
        out.push(head.to_string());
        cur = head;
    }
    out
}

/// What a diff shows of a symbolic link.
fn link_text(to: &Path) -> Content {
    Content::Text(format!("a link to {}\n", to.display()))
}

/// What a diff can show of a file.
fn content(path: &Path) -> Content {
    let Ok(m) = std::fs::metadata(path) else { return Content::Missing };
    if m.len() > TEXT_CAP {
        return Content::TooBig;
    }
    match std::fs::read(path) {
        Ok(b) if b.iter().take(8000).any(|c| *c == 0) => Content::Binary,
        Ok(b) => String::from_utf8(b).map(Content::Text).unwrap_or(Content::Binary),
        Err(_) => Content::Missing,
    }
}

/// Copies `src` to a new file `dst` with `mode`: a reflink where the file system has them. `synced`:
/// on disk when it returns (a disk may turn out to be full only then).
fn copy_file(src: &Path, dst: &Path, mode: u32, synced: bool) -> Result<(), String> {
    let mut from = std::fs::File::open(src).map_err(|e| e.to_string())?;
    let mut to = platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), mode | 0o600).open(dst).map_err(|e| e.to_string())?;
    let cloned = platform::fs::reflink(&from, &to);
    let copied = if cloned { Ok(0) } else { std::io::copy(&mut from, &mut to) };
    let copied = copied.and_then(|_| if synced { to.sync_all() } else { Ok(()) });
    if let Err(e) = copied {
        drop(to);
        let _ = std::fs::remove_file(dst);
        return Err(e.to_string());
    }
    Ok(())
}

/// Copies a file or link that Reject replaces into the store, `to`.
fn keep_copy(path: &Path, to: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    if m.is_symlink() {
        return std::fs::read_link(path).and_then(|t| platform::fs::symlink(&t, to)).map_err(|e| e.to_string());
    }
    if !m.is_file() {
        return Err("it isn't a file".into());
    }
    copy_file(path, to, platform::fs::mode(&m) & 0o777, true)
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let (mut ba, mut bb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let (Ok(na), Ok(nb)) = (read_full(&mut fa, &mut ba), read_full(&mut fb, &mut bb)) else { return false };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}

fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lpj-review-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        platform::fs::canonicalize(&d).unwrap()
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn kinds(s: &Store) -> Vec<(String, ChangeKind)> {
        s.changes().into_iter().map(|c| (c.path, c.kind)).collect()
    }

    /// A task's end in which the agent's command ran all the time.
    fn finish(s: &mut Store) {
        let mut t = Trace::default();
        t.spans.push(Span { id: "c".into(), from: s.state.at, to: None });
        s.finish(&t, false).unwrap();
    }

    /// Rejects a file as it's listed now.
    fn reject(s: &mut Store, rel: &str) -> Result<(), Refused> {
        let mark = s.changes().into_iter().find(|c| c.path == rel).map(|c| c.mark).unwrap_or_default();
        reject_as(s, rel, mark)
    }

    fn reject_as(s: &mut Store, rel: &str, shown: Mark) -> Result<(), Refused> {
        let r = s.reject(&[(rel.to_string(), shown)]);
        r.saved.unwrap();
        r.left.into_iter().next().map_or(Ok(()), |(_, e)| Err(e))
    }

    fn doubts(s: &Store) -> Vec<(String, Option<Doubt>)> {
        s.changes().into_iter().map(|c| (c.path, c.doubt)).collect()
    }

    fn read(root: &Path, rel: &str) -> String {
        std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| format!("({e})"))
    }

    /// Everything kept in `rejected/`, by name.
    fn kept(s: &Store) -> BTreeMap<String, String> {
        fn look(d: &Path, out: &mut BTreeMap<String, String>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                if e.file_type().unwrap().is_dir() {
                    look(&e.path(), out);
                } else {
                    let text = std::fs::read(e.path()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
                    out.insert(e.file_name().to_string_lossy().into_owned(), text);
                }
            }
        }
        let mut out = BTreeMap::new();
        look(&s.dir.join("rejected"), &mut out);
        out
    }

    /// A store and a project with these files, a snapshot taken.
    fn ready(name: &str, files: &[(&str, &str)]) -> (Store, PathBuf, impl Drop) {
        struct Gone(PathBuf, PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
                let _ = std::fs::remove_dir_all(&self.1);
            }
        }
        let (root, proj) = (tmp(&format!("{name}-store")), tmp(&format!("{name}-proj")));
        files.iter().for_each(|(f, text)| write(&proj, f, text));
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        (s, proj.clone(), Gone(root, proj))
    }

    #[test]
    fn what_was_rejected_is_kept() {
        let (mut s, p, _gone) = ready("kept", &[("a.txt", "old\n")]);
        write(&p, "a.txt", "the agent's\n");
        write(&p, "dir/new.txt", "new\n");
        finish(&mut s);
        reject(&mut s, "a.txt").unwrap();
        reject(&mut s, "dir/new.txt").unwrap();
        assert_eq!((read(&p, "a.txt").as_str(), p.join("dir").exists()), ("old\n", false));
        assert_eq!(kept(&s), BTreeMap::from([("a.txt".into(), "the agent's\n".into()), ("new.txt".into(), "new\n".into())]));
    }

    /// The version the user was shown is the only one Reject writes over: changed, removed or made
    /// since, the file stays as it is.
    #[test]
    fn a_file_that_changed_since_it_was_listed_is_left_alone() {
        let (mut s, p, _gone) = ready("since", &[("a.txt", "a\n"), ("b.txt", "b\n"), ("c.txt", "c\n")]);
        write(&p, "a.txt", "agent\n");
        write(&p, "b.txt", "agent\n");
        std::fs::remove_file(p.join("c.txt")).unwrap();
        write(&p, "n.txt", "agent\n");
        finish(&mut s);
        let shown: Vec<(String, Mark)> = s.changes().into_iter().map(|c| (c.path, c.mark)).collect();
        assert_eq!(shown.len(), 4);
        write(&p, "a.txt", "agent\nuser\n");
        std::fs::remove_file(p.join("b.txt")).unwrap();
        write(&p, "c.txt", "made again by the user\n");
        write(&p, "n.txt", "users\n");
        let r = s.reject(&shown);
        assert!(r.done.is_empty() && r.left.iter().all(|(_, e)| *e == Refused::Changed) && r.left.len() == 4, "{r:?}");
        assert_eq!((read(&p, "a.txt"), read(&p, "c.txt"), read(&p, "n.txt")), ("agent\nuser\n".into(), "made again by the user\n".into(), "users\n".into()));
        assert!(!p.join("b.txt").exists());
        assert!(doubts(&s).iter().all(|(_, d)| *d == Some(Doubt::Since)), "{:?}", doubts(&s));
        assert!(std::fs::read_dir(&p).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with('.')), "nothing left behind");
        // the user's own edit between two tasks, then the agent's over it: still the user's too
        s.prepare().unwrap();
        write(&p, "a.txt", "agent again\n");
        let mut t = Trace::default();
        t.wrote(&p, "a.txt");
        s.finish(&t, false).unwrap();
        assert_eq!(doubts(&s)[0], ("a.txt".into(), Some(Doubt::Since)));
    }

    #[test]
    fn what_the_agent_did_is_told_from_the_rest() {
        let (mut s, p, _gone) = ready("trace", &[("a.txt", "a\n"), ("b.txt", "b\n"), ("gone.txt", "g\n"), ("late.txt", "l\n")]);
        // a command long before and one long after the files' times
        let far = |from: i64, to: i64| Span { id: "x".into(), from: (s.state.at.0 + from, 0), to: Some((s.state.at.0 + to, 0)) };
        let mut t = Trace { spans: vec![far(-900, -800), far(800, 900)], ..Trace::default() };
        write(&p, "a.txt", "agent\n");
        t.wrote(&p, "a.txt");
        write(&p, "late.txt", "agent\n");
        t.wrote(&p, "late.txt");
        write(&p, "late.txt", "agent, then the user\n");
        write(&p, "b.txt", "user\n");
        std::fs::remove_file(p.join("gone.txt")).unwrap();
        s.finish(&t, false).unwrap();
        let want = |v: &[(&str, Option<Doubt>)]| v.iter().map(|(f, d)| (f.to_string(), *d)).collect::<Vec<_>>();
        assert_eq!(doubts(&s), want(&[("a.txt", None), ("b.txt", Some(Doubt::Aside)), ("gone.txt", None), ("late.txt", Some(Doubt::Aside))]));
        // they're kept over another start and the next task
        let (root, proj) = (s.stores().to_path_buf(), s.project.clone());
        let mut s = Store::open_in(&root, &proj, false).unwrap().unwrap();
        s.prepare().unwrap();
        s.finish(&Trace::default(), false).unwrap();
        assert_eq!(doubts(&s), want(&[("a.txt", None), ("b.txt", Some(Doubt::Aside)), ("gone.txt", None), ("late.txt", Some(Doubt::Aside))]));
    }

    /// The agent renames the user's big file, for which there is no copy: rejecting the "new" file
    /// would take the only one. The same for one that was ignored by git, say.
    #[test]
    fn a_file_the_agent_only_moved_isnt_new() {
        let (root, p) = (tmp("moved-store"), tmp("moved-proj"));
        let big = "x".repeat(COPY_CAP as usize + 1);
        write(&p, "video.mp4", &big);
        write(&p, "small.txt", "s\n");
        write(&p, "dist/build.txt", "the user's build\n");
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut s = Store::open_in(&root, &p, true).unwrap().unwrap();
        s.prepare().unwrap();
        std::fs::create_dir(p.join("assets")).unwrap();
        for (from, to) in [("video.mp4", "assets/video.mp4"), ("small.txt", "assets/small.txt"), ("dist/build.txt", "assets/build.txt")] {
            std::fs::rename(p.join(from), p.join(to)).unwrap();
        }
        finish(&mut s);
        if !platform::WINDOWS {
            let d: Vec<_> = doubts(&s).into_iter().filter(|(_, d)| d.is_some()).collect();
            assert_eq!(d, [("assets/build.txt".into(), Some(Doubt::Moved)), ("assets/video.mp4".into(), Some(Doubt::Moved))]);
        }
        reject(&mut s, "assets/video.mp4").unwrap();
        assert!(kept(&s)["video.mp4"] == big, "and a yes only moves it into the store");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(p);
    }

    /// The agent puts a link in place of a folder: what it leads to isn't the project's, and Reject
    /// doesn't write there.
    #[test]
    fn reject_never_writes_through_a_link() {
        if platform::WINDOWS {
            return;
        }
        let (mut s, p, _gone) = ready("through", &[("src/a.rs", "mine\n")]);
        let other = tmp("through-other");
        write(&other, "a.rs", "another project's\n");
        std::fs::rename(p.join("src"), p.join("old")).unwrap();
        platform::fs::symlink(&other, &p.join("src")).unwrap();
        finish(&mut s);
        assert!(kinds(&s).contains(&("src/a.rs".into(), ChangeKind::Deleted)), "{:?}", kinds(&s));
        assert!(matches!(reject(&mut s, "src/a.rs"), Err(Refused::Failed(e)) if e.contains("src isn't a folder")));
        assert_eq!(read(&other, "a.rs"), "another project's\n");
        assert_eq!(std::fs::read_dir(&other).unwrap().count(), 1);
        // nor does the next snapshot take it for the project's
        s.prepare().unwrap();
        assert_eq!(read(&other, "a.rs"), "another project's\n");
        let _ = std::fs::remove_dir_all(other);
    }

    /// A link of the user's that the agent replaced by a file (or removed, or pointed elsewhere)
    /// comes back as a link.
    #[test]
    fn a_link_comes_back_as_a_link() {
        if platform::WINDOWS {
            return;
        }
        let (root, p) = (tmp("link-store"), tmp("link-proj"));
        write(&p, "AGENTS.md", "rules\n");
        for l in ["CLAUDE.md", "gone.md", "other.md", "same.md"] {
            platform::fs::symlink(Path::new("AGENTS.md"), &p.join(l)).unwrap();
        }
        let mut s = Store::open_in(&root, &p, true).unwrap().unwrap();
        s.prepare().unwrap();
        std::fs::remove_file(p.join("CLAUDE.md")).unwrap();
        write(&p, "CLAUDE.md", "the agent's\n");
        std::fs::remove_file(p.join("gone.md")).unwrap();
        std::fs::remove_file(p.join("other.md")).unwrap();
        platform::fs::symlink(Path::new("/etc/hostname"), &p.join("other.md")).unwrap();
        finish(&mut s);
        assert_eq!(kinds(&s), [("CLAUDE.md".into(), ChangeKind::Modified), ("gone.md".into(), ChangeKind::Deleted), ("other.md".into(), ChangeKind::Modified)]);
        assert_eq!(s.changes()[2].after, Content::Text("a link to /etc/hostname\n".into()), "never what it leads to");
        for l in ["CLAUDE.md", "gone.md", "other.md"] {
            reject(&mut s, l).unwrap();
            assert_eq!(std::fs::read_link(p.join(l)).unwrap(), Path::new("AGENTS.md"));
        }
        assert_eq!(read(&p, "AGENTS.md"), "rules\n");
        assert!(s.changes().is_empty());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(p);
    }

    #[test]
    fn files_and_folders_that_traded_places() {
        let (mut s, p, _gone) = ready("trade", &[("data/x.txt", "x\n"), ("cfg", "c\n"), ("full", "f\n")]);
        std::fs::remove_dir_all(p.join("data")).unwrap();
        write(&p, "data", "now a file\n");
        std::fs::remove_file(p.join("cfg")).unwrap();
        write(&p, "cfg/a", "now a folder\n");
        std::fs::remove_file(p.join("full")).unwrap();
        write(&p, "full/a", "a\n");
        finish(&mut s);
        // something of the user's went into that folder since
        write(&p, "full/mine.txt", "mine\n");
        let all: Vec<_> = s.changes().into_iter().map(|c| (c.path, c.mark)).collect();
        let r = s.reject(&all);
        assert_eq!((read(&p, "data/x.txt"), read(&p, "cfg"), read(&p, "full/mine.txt")), ("x\n".into(), "c\n".into(), "mine\n".into()), "{r:?}");
        assert!(matches!(&r.left[..], [(f, Refused::Failed(_))] if f == "full"), "{r:?}");
    }

    /// Where no copy can be kept, or the old version isn't whole, the file stays as it is.
    #[test]
    fn a_reject_that_cant_be_whole_changes_nothing() {
        let (mut s, p, _gone) = ready("cant", &[("a.txt", "old version\n"), ("b.txt", "old\n")]);
        write(&p, "a.txt", "new\n");
        write(&p, "b.txt", "new\n");
        write(&p, "n.txt", "new\n");
        finish(&mut s);
        std::fs::write(s.dir.join("rejected"), "in the way").unwrap();
        for f in ["a.txt", "n.txt"] {
            assert!(matches!(reject(&mut s, f), Err(Refused::Failed(e)) if e.contains("Couldn't keep a copy")));
            assert_eq!(read(&p, f), "new\n");
        }
        std::fs::remove_file(s.dir.join("rejected")).unwrap();
        // (a copy cut short, as by a full disk and a power cut)
        let copy = s.state.base["a.txt"].copy.clone().unwrap();
        std::fs::write(s.dir.join("copies").join(copy), "old").unwrap();
        assert!(matches!(reject(&mut s, "a.txt"), Err(Refused::Failed(e)) if e.contains("isn't whole")));
        assert_eq!((read(&p, "a.txt"), s.changes().len()), ("new\n".into(), 3));
        assert_eq!(std::fs::read_dir(&p).unwrap().count(), 3, "no temporary file is left");
        reject(&mut s, "b.txt").unwrap();
        assert_eq!(read(&p, "b.txt"), "old\n");
    }

    /// A Reject on a disk that fills up in the middle. By hand, in a wall with small disks:
    /// `LLM_PANEL_SMALL_DISKS=<store's folder on one>:<project's folder on another>`.
    #[test]
    #[ignore]
    fn a_disk_that_fills_up_during_a_reject() {
        let v = std::env::var("LLM_PANEL_SMALL_DISKS").unwrap();
        let (root, p) = v.split_once(':').map(|(a, b)| (PathBuf::from(a), PathBuf::from(b))).unwrap();
        let text = |c: char| c.to_string().repeat(200_000);
        for f in ["a", "b", "c"] {
            write(&p, f, &text('o'));
        }
        let mut s = Store::open_in(&root, &p, true).unwrap().unwrap();
        s.prepare().unwrap();
        for f in ["a", "b", "c", "n"] {
            write(&p, f, &text('n'));
        }
        finish(&mut s);
        let fill = |d: &Path, leave: usize| {
            let mut f = std::fs::File::create(d.join("fill")).unwrap();
            while f.write_all(&[0; 4096]).is_ok() {}
            let len = f.metadata().unwrap().len();
            f.set_len(len - leave as u64).unwrap();
        };
        for (d, leave) in [(&root, 300_000), (&p, 100_000)] {
            fill(d, leave);
            let all: Vec<_> = s.changes().into_iter().filter(|c| c.path != "fill").map(|c| (c.path, c.mark)).collect();
            let r = s.reject(&all);
            eprintln!("{} full: done {:?}, left {:?}, saved {:?}", d.display(), r.done, r.left, r.saved);
            assert!(!r.left.is_empty());
            for (f, _) in &all {
                let want = if !r.done.contains(f) { text('n') } else { text('o') };
                assert!(read(&p, f) == want || (f == "n" && r.done.contains(f)), "{f} is neither version");
            }
            std::fs::remove_file(d.join("fill")).unwrap();
        }
        // and what the disk holds of the list still works after another start
        let mut s = Store::open_in(&root, &p, false).unwrap().unwrap();
        s.refresh();
        for c in s.changes() {
            s.reject(&[(c.path, c.mark)]).left.is_empty().then_some(()).unwrap();
        }
        for f in ["a", "b", "c"] {
            assert!(read(&p, f) == text('o'));
        }
    }

    #[test]
    fn a_store_that_cant_be_read_is_put_aside() {
        let (s, p, _gone) = ready("bad", &[("a.txt", "a\n")]);
        let root = s.stores().to_path_buf();
        std::fs::write(s.dir.join("state.json"), "{\"project\":").unwrap();
        let mut s = Store::open_in(&root, &p, true).unwrap().unwrap();
        s.prepare().unwrap();
        let aside = std::fs::read_dir(&root).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains(".unreadable-")).expect("kept");
        assert_eq!(std::fs::read_dir(aside.path().join("copies")).unwrap().count(), 1, "with its copies");
    }

    /// A list that couldn't be made is made before the next snapshot, which would take the agent's
    /// changes for the user's.
    #[test]
    fn a_task_not_listed_yet_is_listed_before_the_next() {
        let (mut s, p, _gone) = ready("owed", &[("a.txt", "a\n")]);
        write(&p, "a.txt", "agent\n");
        std::fs::create_dir(s.dir.join("state.json.tmp")).unwrap();
        assert!(s.finish(&Trace::default(), false).is_err());
        assert!(s.prepare().is_err());
        std::fs::remove_dir(s.dir.join("state.json.tmp")).unwrap();
        s.prepare().unwrap();
        assert_eq!(s.changes()[0].before, Content::Text("a\n".into()));
        // and so in the next start
        let root = s.stores().to_path_buf();
        write(&p, "b.txt", "b\n");
        let mut s = Store::open_in(&root, &p, true).unwrap().unwrap();
        s.prepare().unwrap();
        assert_eq!(kinds(&s).len(), 2);
    }

    /// Unreadable files, long names, names that aren't text.
    #[test]
    fn odd_files() {
        let long = "n".repeat(250);
        let (root, p) = (tmp("odd-store"), tmp("odd-proj"));
        write(&p, &long, "old\n");
        write(&p, "with\u{a0}space, comma.txt", "old\n");
        write(&p, "secret", "s\n");
        platform::fs::set_mode(&p.join("secret"), 0o000).unwrap();
        let mut s = Store::open_in(&root, &p, true).unwrap().unwrap();
        s.prepare().unwrap();
        write(&p, &long, "new\n");
        write(&p, "with\u{a0}space, comma.txt", "new\n");
        finish(&mut s);
        assert_eq!(s.changes().len(), 2);
        reject(&mut s, &long).unwrap();
        reject(&mut s, "with\u{a0}space, comma.txt").unwrap();
        assert_eq!((read(&p, &long), read(&p, "with\u{a0}space, comma.txt")), ("old\n".into(), "old\n".into()));
        let _ = platform::fs::set_mode(&p.join("secret"), 0o600);
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(p);
    }

    #[test]
    fn accept_keeps_reject_puts_back() {
        let (root, proj) = (tmp("store1"), tmp("proj1"));
        write(&proj, "a.py", "a = 1\n");
        write(&proj, "b.py", "b = 1\n");
        write(&proj, "gone.txt", "bye\n");
        write(&proj, "target/debug/x", "build output\n");
        platform::fs::set_mode(&proj.join("b.py"), 0o755).unwrap();
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        assert!(s.active());
        // the agent's task
        write(&proj, "a.py", "a = 2\n");
        write(&proj, "b.py", "b = 2\n");
        write(&proj, "new/deep/c.py", "c = 1\n");
        std::fs::remove_file(proj.join("gone.txt")).unwrap();
        write(&proj, "target/debug/x", "rebuilt\n");
        finish(&mut s);
        assert!(!s.active());
        assert_eq!(
            kinds(&s),
            vec![("a.py".into(), ChangeKind::Modified), ("b.py".into(), ChangeKind::Modified), ("gone.txt".into(), ChangeKind::Deleted), ("new/deep/c.py".into(), ChangeKind::Added)]
        );
        let a = s.changes().into_iter().next().unwrap();
        assert_eq!((a.before, a.after, a.can_reject), (Content::Text("a = 1\n".into()), Content::Text("a = 2\n".into()), true));
        s.accept(&["a.py".into()]).1.unwrap();
        reject(&mut s, "b.py").unwrap();
        reject(&mut s, "new/deep/c.py").unwrap();
        reject(&mut s, "gone.txt").unwrap();
        assert_eq!(std::fs::read_to_string(proj.join("a.py")).unwrap(), "a = 2\n");
        assert_eq!(std::fs::read_to_string(proj.join("b.py")).unwrap(), "b = 1\n");
        let mode = if platform::WINDOWS { 0o644 } else { 0o755 };
        assert_eq!(platform::fs::mode(&std::fs::metadata(proj.join("b.py")).unwrap()) & 0o777, mode, "its mode too");
        assert_eq!(std::fs::read_to_string(proj.join("gone.txt")).unwrap(), "bye\n");
        assert!(!proj.join("new").exists(), "the folders the agent made go with its file");
        assert!(s.changes().is_empty());
        // kept across restarts; the next task starts from the accepted file
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        write(&proj, "a.py", "a = 3\n");
        finish(&mut s);
        let a = s.changes().into_iter().next().unwrap();
        assert_eq!((a.before, a.after), (Content::Text("a = 2\n".into()), Content::Text("a = 3\n".into())));
        // a change undone by the agent itself isn't listed
        s.prepare().unwrap();
        write(&proj, "b.py", "b = 9\n");
        write(&proj, "b.py", "b = 1\n");
        finish(&mut s);
        assert_eq!(kinds(&s), vec![("a.py".into(), ChangeKind::Modified)], "a.py still waits; b.py is back as it was");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn unreviewed_changes_keep_their_first_copy() {
        let (root, proj) = (tmp("store2"), tmp("proj2"));
        write(&proj, "a.txt", "one\n");
        std::fs::create_dir_all(proj.join("empty")).unwrap();
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        write(&proj, "a.txt", "two\n");
        write(&proj, "made/n.txt", "new\n");
        finish(&mut s);
        // another task before any review
        s.prepare().unwrap();
        write(&proj, "a.txt", "three\n");
        write(&proj, "empty/e.txt", "in a folder that was there\n");
        finish(&mut s);
        let a = s.changes().into_iter().find(|c| c.path == "a.txt").unwrap();
        assert_eq!((a.before, a.after), (Content::Text("one\n".into()), Content::Text("three\n".into())));
        for f in ["a.txt", "made/n.txt", "empty/e.txt"] {
            reject(&mut s, f).unwrap();
        }
        assert_eq!(std::fs::read_to_string(proj.join("a.txt")).unwrap(), "one\n");
        assert!(!proj.join("made").exists());
        assert!(proj.join("empty").is_dir(), "a folder that was there stays");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn big_and_binary_files() {
        let (root, proj) = (tmp("store3"), tmp("proj3"));
        let big = vec![b'x'; (COPY_CAP + 1) as usize];
        std::fs::write(proj.join("big.bin"), &big).unwrap();
        std::fs::write(proj.join("pic.png"), [0x89, b'P', b'N', b'G', 0, 1, 2]).unwrap();
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        std::fs::write(proj.join("big.bin"), &big[1..]).unwrap();
        std::fs::write(proj.join("pic.png"), [0x89, b'P', b'N', b'G', 0, 9]).unwrap();
        finish(&mut s);
        let ch = s.changes();
        let big_c = ch.iter().find(|c| c.path == "big.bin").unwrap();
        assert_eq!((big_c.before.clone(), big_c.can_reject), (Content::TooBig, false));
        assert!(reject(&mut s, "big.bin").is_err());
        let pic = ch.iter().find(|c| c.path == "pic.png").unwrap();
        assert_eq!((pic.before.clone(), pic.after.clone(), pic.can_reject), (Content::Binary, Content::Binary, true));
        reject(&mut s, "pic.png").unwrap();
        assert_eq!(std::fs::read(proj.join("pic.png")).unwrap(), [0x89, b'P', b'N', b'G', 0, 1, 2]);
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn git_projects_skip_ignored_files_and_keep_git_as_it_was() {
        if platform::command("git").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_err() {
            eprintln!("left out: git isn't installed");
            return;
        }
        let (root, proj) = (tmp("store4"), tmp("proj4"));
        let git = |args: &[&str]| {
            let ok = platform::command("git").arg("-C").arg(&proj).args(args).env("GIT_CONFIG_GLOBAL", if platform::WINDOWS { "NUL" } else { "/dev/null" }).env("GIT_CONFIG_NOSYSTEM", "1").stdout(Stdio::null()).stderr(Stdio::null()).status();
            assert!(ok.is_ok_and(|s| s.success()), "git {args:?}");
        };
        git(&["init", "-q"]);
        write(&proj, ".gitignore", "*.log\nout/\n");
        write(&proj, "src/main.rs", "fn main() {}\n");
        git(&["add", "."]);
        git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "first"]);
        write(&proj, "notes.md", "untracked\n");
        let index = std::fs::read(proj.join(".git/index")).unwrap();
        let head = std::fs::read(proj.join(".git/HEAD")).unwrap();
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        write(&proj, "src/main.rs", "fn main() { println!(); }\n");
        write(&proj, "run.log", "ignored\n");
        write(&proj, "out/x.txt", "ignored\n");
        write(&proj, "node_modules/m/index.js", "skipped\n");
        write(&proj, "notes.md", "changed\n");
        finish(&mut s);
        assert_eq!(kinds(&s), vec![("notes.md".into(), ChangeKind::Modified), ("src/main.rs".into(), ChangeKind::Modified)]);
        reject(&mut s, "src/main.rs").unwrap();
        reject(&mut s, "notes.md").unwrap();
        assert_eq!(std::fs::read_to_string(proj.join("src/main.rs")).unwrap(), "fn main() {}\n");
        assert_eq!(std::fs::read(proj.join(".git/index")).unwrap(), index, "the index is untouched");
        assert_eq!(std::fs::read(proj.join(".git/HEAD")).unwrap(), head);
        assert!(!proj.join(".git/refs/stash").exists());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn nothing_is_made_or_listed_without_a_snapshot() {
        let (root, proj) = (tmp("store6"), tmp("proj6"));
        write(&proj, "a.txt", "a\n");
        assert!(Store::open_in(&root, &proj, false).unwrap().is_none(), "no store until Review is used");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        finish(&mut s);
        assert!(s.changes().is_empty(), "no snapshot: nothing to compare with");
        s.prepare().unwrap();
        s.disarm().unwrap();
        assert!(!Store::open_in(&root, &proj, false).unwrap().unwrap().active());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn the_store_lives_outside_the_project_and_is_left_out() {
        let (root, proj) = (tmp("store5"), tmp("proj5"));
        write(&proj, "a.txt", "a\n");
        // a project that holds the store itself (the user's home, say)
        let inner = proj.join("local-llm/code-review");
        let mut s = Store::open_in(&inner, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        write(&proj, "a.txt", "b\n");
        finish(&mut s);
        assert_eq!(kinds(&s), vec![("a.txt".into(), ChangeKind::Modified)], "its own files aren't changes");
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(proj);
    }

    /// A file there before the task but not watched (ignored by git, or in a folder of
    /// [`SKIP_DIRS`]) isn't taken for a new file of the agent's when the task makes git see it:
    /// rejecting it would delete it. The agent's new files are still listed, in a skipped folder
    /// it made too, and stay listed over the next task.
    #[test]
    fn files_there_unwatched_before_the_task_arent_the_agents() {
        if platform::command("git").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_err() {
            eprintln!("left out: git isn't installed");
            return;
        }
        let git = |proj: &Path, args: &[&str]| {
            let ok = platform::command("git").arg("-C").arg(proj).args(args).env("GIT_CONFIG_GLOBAL", if platform::WINDOWS { "NUL" } else { "/dev/null" }).env("GIT_CONFIG_NOSYSTEM", "1").stdout(Stdio::null()).stderr(Stdio::null()).status();
            assert!(ok.is_ok_and(|s| s.success()), "git {args:?}");
        };
        let reject_all = |s: &mut Store| {
            for c in s.changes() {
                reject(s, &c.path).unwrap();
            }
        };

        // the agent tidies .gitignore: the user's ignored files show up as untracked ones
        let (root, proj) = (tmp("store7"), tmp("proj7"));
        git(&proj, &["init", "-q"]);
        write(&proj, ".gitignore", ".env\n*.db\n");
        write(&proj, "main.py", "print(1)\n");
        git(&proj, &["add", "."]);
        git(&proj, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "first"]);
        write(&proj, ".env", "API_KEY=the-users\n");
        write(&proj, "data.db", "the user's rows\n");
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        write(&proj, ".gitignore", "__pycache__/\n");
        write(&proj, "new.py", "print(2)\n");
        finish(&mut s);
        assert_eq!(kinds(&s), vec![(".gitignore".into(), ChangeKind::Modified), ("new.py".into(), ChangeKind::Added)]);
        reject_all(&mut s);
        assert_eq!(std::fs::read_to_string(proj.join(".env")).unwrap(), "API_KEY=the-users\n");
        assert_eq!(std::fs::read_to_string(proj.join("data.db")).unwrap(), "the user's rows\n");
        assert!(!proj.join("new.py").exists());

        // it deletes .git: every file git ignored is just a file now (moved away here: git's
        // read-only files may not delete under Wine)
        s.prepare().unwrap();
        let gone = tmp("gone7");
        std::fs::rename(proj.join(".git"), gone.join(".git")).unwrap();
        finish(&mut s);
        assert!(kinds(&s).is_empty(), "{:?}", kinds(&s));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&proj);
        let _ = std::fs::remove_dir_all(&gone);

        // a folder that wasn't a repository: `git init && git add -A` tracks node_modules too
        let (root, proj) = (tmp("store8"), tmp("proj8"));
        write(&proj, "index.js", "require('left-pad')\n");
        write(&proj, "node_modules/left-pad/index.js", "module.exports = 1\n");
        let mut s = Store::open_in(&root, &proj, true).unwrap().unwrap();
        s.prepare().unwrap();
        write(&proj, "dist/app.js", "built\n");
        git(&proj, &["init", "-q"]);
        git(&proj, &["add", "-A"]);
        finish(&mut s);
        assert_eq!(kinds(&s), vec![("dist/app.js".into(), ChangeKind::Added)], "only the folder the agent made");
        // still listed after the next task
        s.prepare().unwrap();
        finish(&mut s);
        assert_eq!(kinds(&s), vec![("dist/app.js".into(), ChangeKind::Added)]);
        reject_all(&mut s);
        assert!(!proj.join("dist").exists());
        assert_eq!(std::fs::read_to_string(proj.join("node_modules/left-pad/index.js")).unwrap(), "module.exports = 1\n");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&proj);
    }
}
