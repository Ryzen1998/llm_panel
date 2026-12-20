//! Review mode's snapshots. Before each task the agent runs in Review mode, the project's files
//! are noted, and copied up to a size, in a folder outside the project. When the task ends, the
//! files that differ are listed for the user to accept or reject. Rejecting a file puts it back as
//! it was, or removes it if the agent made it.
//!
//! It works with or without git, and never changes the project's git state: git is only asked,
//! read-only (`git ls-files`), which files it tracks and which it ignores.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
struct Stat {
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
    ino: u64,
}

impl Stat {
    fn of(m: &std::fs::Metadata) -> Stat {
        let (size, mtime, ctime, ino) = platform::fs::change_marks(m);
        Stat { size, mtime, ctime, ino }
    }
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

#[derive(Serialize, Deserialize, Default, Debug)]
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
    /// False when the old file was too big to keep a copy of.
    pub can_reject: bool,
}

/// One project's snapshot, kept in `~/local-llm/code-review/<name>-<hash>/`.
pub struct Store {
    dir: PathBuf,
    project: PathBuf,
    state: State,
}

impl Store {
    /// The project's store, made on first use.
    pub fn open(project: &Path) -> Result<Store, String> {
        Store::open_in(&crate::store::root().join("code-review"), project, true)?.ok_or_else(|| "Couldn't make the review store.".to_string())
    }

    /// The project's store if Review mode was ever used there; nothing is made otherwise.
    pub fn existing(project: &Path) -> Result<Option<Store>, String> {
        Store::open_in(&crate::store::root().join("code-review"), project, false)
    }

    pub fn open_in(root: &Path, project: &Path, make: bool) -> Result<Option<Store>, String> {
        let project = crate::platform::fs::canonicalize(project).map_err(|e| format!("Couldn't open {}: {e}", project.display()))?;
        let name: String = project.file_name().map(|n| n.to_string_lossy().chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')).take(40).collect()).unwrap_or_default();
        let leaf = format!("{name}-{:016x}", fnv1a(project.as_os_str().as_encoded_bytes()));
        if !make && !root.join(&leaf).join("state.json").is_file() {
            return Ok(None);
        }
        std::fs::create_dir_all(root).map_err(|e| format!("Couldn't create {}: {e}", root.display()))?;
        // the stores' folder spelled as the walk spells the project's paths (`HOME` may differ in
        // case or links), so a project that holds it leaves it out
        let root = crate::platform::fs::canonicalize(root).map_err(|e| format!("Couldn't open {}: {e}", root.display()))?;
        let dir = root.join(leaf);
        for d in [&dir, &dir.join("copies")] {
            std::fs::create_dir_all(d).map_err(|e| format!("Couldn't create {}: {e}", d.display()))?;
        }
        let _ = platform::fs::set_mode(&dir, 0o700);
        let key = project.to_string_lossy().into_owned();
        // a store that can't be read (or is another folder's) starts over
        let state = std::fs::read(dir.join("state.json")).ok().and_then(|b| serde_json::from_slice::<State>(&b).ok()).filter(|s| s.project == key).unwrap_or(State { project: key, ..State::default() });
        Ok(Some(Store { dir, project, state }))
    }

    /// A task was under way when the panel last closed: [`Store::finish`] is due.
    pub fn active(&self) -> bool {
        self.state.active
    }

    /// Before a task: notes (and copies) the project's files, except those with changes still
    /// under review, which keep their older copy.
    pub fn prepare(&mut self) -> Result<(), String> {
        let (files, dirs, unwatched, mut skipped) = self.walk()?;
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
            let Ok(meta) = std::fs::symlink_metadata(self.project.join(rel)) else { continue };
            let kept = old.get(rel).filter(|b| b.stat == Stat::of(&meta) && (b.copy.is_some() || b.stat.size > COPY_CAP)).cloned();
            let b = match kept {
                Some(b) => b,
                None => match self.note(rel, &meta, used) {
                    Ok(b) => b,
                    Err(e) => {
                        // as it was (the copies just made go)
                        self.state.base = old;
                        self.drop_unused_copies();
                        return Err(e);
                    }
                },
            };
            used += if b.copy.is_some() { b.stat.size } else { 0 };
            base.insert(rel.clone(), b);
        }
        // folders that may hold a new file still under review may be the agent's
        let made: BTreeSet<String> = self.state.pending.iter().filter(|r| !base.contains_key(*r)).flat_map(|r| ancestors(r)).collect();
        if self.state.pending.is_empty() {
            self.state.dirs = dirs;
        } else {
            self.state.dirs.extend(dirs.into_iter().filter(|d| !made.contains(d)));
        }
        skipped.retain(|d| !made.contains(d));
        self.state.unwatched = unwatched;
        self.state.skipped = skipped;
        self.state.base = base;
        self.state.active = true;
        self.state.prepared = true;
        self.drop_unused_copies();
        self.save()
    }

    /// A snapshot no task will follow.
    pub fn disarm(&mut self) -> Result<(), String> {
        if !self.state.active {
            return Ok(());
        }
        self.state.active = false;
        self.save()
    }

    /// After a task: works out which files changed since [`Store::prepare`].
    pub fn finish(&mut self) -> Result<(), String> {
        if !self.state.prepared {
            return Ok(());
        }
        let (files, ..) = self.walk()?;
        let mut pending = BTreeSet::new();
        for (rel, b) in &self.state.base {
            match std::fs::symlink_metadata(self.project.join(rel)) {
                Ok(m) if m.is_file() && self.same(b, &m, &self.project.join(rel)) => {}
                _ => {
                    pending.insert(rel.clone());
                }
            }
        }
        // new files are the agent's, but not one that was there unwatched (Reject would delete it)
        let st = &self.state;
        let there = |r: &String| st.unwatched.contains(r) || ancestors(r).iter().any(|d| st.skipped.contains(d));
        pending.extend(files.into_iter().filter(|r| !st.base.contains_key(r) && !there(r)));
        self.state.pending = pending;
        self.state.active = false;
        self.save()
    }

    /// The changes waiting for the user, by path.
    pub fn changes(&self) -> Vec<Change> {
        self.state
            .pending
            .iter()
            .map(|rel| {
                let path = self.project.join(rel);
                let base = self.state.base.get(rel);
                let now = std::fs::symlink_metadata(&path).ok().filter(|m| m.is_file());
                let kind = match (base, &now) {
                    (None, _) => ChangeKind::Added,
                    (Some(_), None) => ChangeKind::Deleted,
                    _ => ChangeKind::Modified,
                };
                let before = match base {
                    None => Content::Missing,
                    Some(Base { copy: Some(c), .. }) => content(&self.dir.join("copies").join(c)),
                    Some(_) => Content::TooBig,
                };
                let after = if now.is_some() { content(&path) } else { Content::Missing };
                Change { path: rel.clone(), kind, before, after, can_reject: base.is_none_or(|b| b.copy.is_some()) }
            })
            .collect()
    }

    /// Keeps the file as it is now.
    pub fn accept(&mut self, rel: &str) -> Result<(), String> {
        if !self.state.pending.contains(rel) {
            return Ok(());
        }
        let path = self.project.join(rel);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => {
                let used = self.state.base.iter().filter(|(r, b)| r.as_str() != rel && b.copy.is_some()).map(|(_, b)| b.stat.size).sum();
                let b = self.note(rel, &m, used)?;
                self.forget(rel);
                self.state.base.insert(rel.to_string(), b);
            }
            _ => self.forget(rel),
        }
        // its folders are the user's now
        self.state.dirs.extend(ancestors(rel));
        self.state.pending.remove(rel);
        self.save()
    }

    /// Puts the file back as it was, or removes it if the agent made it.
    pub fn reject(&mut self, rel: &str) -> Result<(), String> {
        if !self.state.pending.contains(rel) {
            return Ok(());
        }
        let path = self.project.join(rel);
        match self.state.base.get(rel).cloned() {
            None => {
                match std::fs::symlink_metadata(&path) {
                    Ok(m) if m.is_dir() => return Err(format!("{rel} is a folder now, so it was left as it is.")),
                    Ok(_) => std::fs::remove_file(&path).map_err(|e| format!("Couldn't remove {rel}: {e}"))?,
                    Err(_) => {}
                }
                // and the folders the agent made for it, once empty
                for d in ancestors(rel) {
                    if self.state.dirs.contains(&d) || std::fs::remove_dir(self.project.join(&d)).is_err() {
                        break;
                    }
                }
            }
            Some(Base { copy: None, .. }) => return Err(format!("{rel} was too big to keep a copy of, so it can't be put back.")),
            Some(Base { copy: Some(c), mode, .. }) => {
                let parent = path.parent().unwrap_or(&self.project).to_path_buf();
                std::fs::create_dir_all(&parent).map_err(|e| format!("Couldn't create {}: {e}", parent.display()))?;
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let tmp = parent.join(format!(".{name}.llm-panel-{}", std::process::id()));
                let _ = std::fs::remove_file(&tmp);
                let restored = copy_file(&self.dir.join("copies").join(&c), &tmp, mode)
                    .and_then(|_| platform::fs::set_mode(&tmp, mode).map_err(|e| e.to_string()))
                    .and_then(|_| std::fs::rename(&tmp, &path).map_err(|e| e.to_string()));
                if let Err(e) = restored {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!("Couldn't put back {rel}: {e}"));
                }
                // (its copy stays the same; the file is new, so note it again)
                if let (Ok(m), Some(b)) = (std::fs::symlink_metadata(&path), self.state.base.get_mut(rel)) {
                    b.stat = Stat::of(&m);
                }
            }
        }
        self.state.pending.remove(rel);
        self.save()
    }

    /// Notes a file, and copies it if it's small enough and there's room.
    fn note(&mut self, rel: &str, meta: &std::fs::Metadata, used: u64) -> Result<Base, String> {
        let mut b = Base { stat: Stat::of(meta), mode: platform::fs::mode(meta) & 0o7777, copy: None };
        if meta.len() <= COPY_CAP && used + meta.len() <= COPIES_CAP {
            self.state.next_copy += 1;
            let name = format!("{:016x}", self.state.next_copy);
            copy_file(&self.project.join(rel), &self.dir.join("copies").join(&name), 0o600).map_err(|e| format!("Couldn't copy {rel} for review: {e}"))?;
            b.copy = Some(name);
        }
        Ok(b)
    }

    /// Drops a file's note and its copy.
    fn forget(&mut self, rel: &str) {
        if let Some(Base { copy: Some(c), .. }) = self.state.base.remove(rel) {
            let _ = std::fs::remove_file(self.dir.join("copies").join(c));
        }
    }

    fn same(&self, b: &Base, m: &std::fs::Metadata, path: &Path) -> bool {
        if Stat::of(m) == b.stat {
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
        f.write_all(&text).map_err(|e| format!("Couldn't save the review: {e}"))?;
        std::fs::rename(&tmp, &path).map_err(|e| format!("Couldn't save the review: {e}"))
    }

    /// The files to watch and the folders there are, relative to the project. In a git work tree:
    /// the files git tracks, and the untracked ones it doesn't ignore. Otherwise every file. Never
    /// symlinks, nor untracked files in [`SKIP_DIRS`] or in this store. Then the files there that
    /// aren't watched (outside [`SKIP_DIRS`]), and the folders of [`SKIP_DIRS`] there are.
    fn walk(&self) -> Result<(BTreeSet<String>, BTreeSet<String>, BTreeSet<String>, BTreeSet<String>), String> {
        let (mut dirs, mut skip_dirs) = (BTreeSet::new(), BTreeSet::new());
        let mut found = vec![];
        let limit = MAX_FILES * 4;
        walk_dir(&self.project, "", self.stores(), &mut found, &mut dirs, &mut skip_dirs, limit);
        let files: BTreeSet<String> = match git_files(&self.project) {
            Some((tracked, others)) => {
                let skipped = |r: &String| r.split('/').any(|c| SKIP_DIRS.contains(&c));
                tracked.into_iter().chain(others.into_iter().filter(|r| !skipped(r))).filter(|r| self.is_file(r)).collect()
            }
            None if found.len() >= limit => return Err(too_many()),
            None => found.iter().cloned().collect(),
        };
        if files.len() > MAX_FILES {
            return Err(too_many());
        }
        for f in &files {
            dirs.extend(ancestors(f));
        }
        let unwatched = found.into_iter().filter(|f| !files.contains(f)).collect();
        Ok((files, dirs, unwatched, skip_dirs))
    }

    fn is_file(&self, rel: &str) -> bool {
        let p = self.project.join(rel);
        !p.starts_with(self.stores()) && std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
    }

    /// The folder of every project's store (left out of a project that holds it).
    fn stores(&self) -> &Path {
        self.dir.parent().unwrap_or(&self.dir)
    }
}

fn too_many() -> String {
    format!("This project has more than {MAX_FILES} files, too many to review. Use Ask or Turbo mode here.")
}

/// Every file and folder under `dir`, past symlinks and the folder `skip`; at most `limit` files.
/// The folders of [`SKIP_DIRS`] aren't looked into: they go in `skipped`.
fn walk_dir(dir: &Path, rel: &str, skip: &Path, files: &mut Vec<String>, dirs: &mut BTreeSet<String>, skipped: &mut BTreeSet<String>, limit: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if files.len() >= limit {
            return;
        }
        let Some(name) = e.file_name().to_str().map(String::from) else { continue };
        let Ok(ft) = e.file_type() else { continue };
        let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if ft.is_dir() {
            let p = e.path();
            if SKIP_DIRS.contains(&name.as_str()) {
                skipped.insert(r);
            } else if p != skip {
                dirs.insert(r.clone());
                walk_dir(&p, &r, skip, files, dirs, skipped, limit);
            }
        } else if ft.is_file() {
            files.push(r);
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

/// Copies `src` to a new file `dst` with `mode`: a reflink where the file system has them.
fn copy_file(src: &Path, dst: &Path, mode: u32) -> Result<(), String> {
    let mut from = std::fs::File::open(src).map_err(|e| e.to_string())?;
    let mut to = platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), mode | 0o600).open(dst).map_err(|e| e.to_string())?;
    let cloned = platform::fs::reflink(&from, &to);
    let copied = if cloned { Ok(0) } else { std::io::copy(&mut from, &mut to) };
    if let Err(e) = copied {
        drop(to);
        let _ = std::fs::remove_file(dst);
        return Err(e.to_string());
    }
    Ok(())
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
        s.finish().unwrap();
        assert!(!s.active());
        assert_eq!(
            kinds(&s),
            vec![("a.py".into(), ChangeKind::Modified), ("b.py".into(), ChangeKind::Modified), ("gone.txt".into(), ChangeKind::Deleted), ("new/deep/c.py".into(), ChangeKind::Added)]
        );
        let a = s.changes().into_iter().next().unwrap();
        assert_eq!((a.before, a.after, a.can_reject), (Content::Text("a = 1\n".into()), Content::Text("a = 2\n".into()), true));
        s.accept("a.py").unwrap();
        s.reject("b.py").unwrap();
        s.reject("new/deep/c.py").unwrap();
        s.reject("gone.txt").unwrap();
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
        s.finish().unwrap();
        let a = s.changes().into_iter().next().unwrap();
        assert_eq!((a.before, a.after), (Content::Text("a = 2\n".into()), Content::Text("a = 3\n".into())));
        // a change undone by the agent itself isn't listed
        s.prepare().unwrap();
        write(&proj, "b.py", "b = 9\n");
        write(&proj, "b.py", "b = 1\n");
        s.finish().unwrap();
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
        s.finish().unwrap();
        // another task before any review
        s.prepare().unwrap();
        write(&proj, "a.txt", "three\n");
        write(&proj, "empty/e.txt", "in a folder that was there\n");
        s.finish().unwrap();
        let a = s.changes().into_iter().find(|c| c.path == "a.txt").unwrap();
        assert_eq!((a.before, a.after), (Content::Text("one\n".into()), Content::Text("three\n".into())));
        for f in ["a.txt", "made/n.txt", "empty/e.txt"] {
            s.reject(f).unwrap();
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
        s.finish().unwrap();
        let ch = s.changes();
        let big_c = ch.iter().find(|c| c.path == "big.bin").unwrap();
        assert_eq!((big_c.before.clone(), big_c.can_reject), (Content::TooBig, false));
        assert!(s.reject("big.bin").is_err());
        let pic = ch.iter().find(|c| c.path == "pic.png").unwrap();
        assert_eq!((pic.before.clone(), pic.after.clone(), pic.can_reject), (Content::Binary, Content::Binary, true));
        s.reject("pic.png").unwrap();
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
        s.finish().unwrap();
        assert_eq!(kinds(&s), vec![("notes.md".into(), ChangeKind::Modified), ("src/main.rs".into(), ChangeKind::Modified)]);
        s.reject("src/main.rs").unwrap();
        s.reject("notes.md").unwrap();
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
        s.finish().unwrap();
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
        s.finish().unwrap();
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
                s.reject(&c.path).unwrap();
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
        s.finish().unwrap();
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
        s.finish().unwrap();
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
        s.finish().unwrap();
        assert_eq!(kinds(&s), vec![("dist/app.js".into(), ChangeKind::Added)], "only the folder the agent made");
        // still listed after the next task
        s.prepare().unwrap();
        s.finish().unwrap();
        assert_eq!(kinds(&s), vec![("dist/app.js".into(), ChangeKind::Added)]);
        reject_all(&mut s);
        assert!(!proj.join("dist").exists());
        assert_eq!(std::fs::read_to_string(proj.join("node_modules/left-pad/index.js")).unwrap(), "module.exports = 1\n");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&proj);
    }
}
