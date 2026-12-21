//! Long-term memory for chats: a plain Markdown note of facts about the user, kept in
//! `~/local-llm/memory.md`, one fact per line.
//!
//! - Only the user saves facts: "Remember this" on a message, or by editing the note in the app.
//!   The model never writes to it.
//! - When memory is on (`Settings::memory`), the note goes into the system prompt of every chat,
//!   capped at about [`BUDGET_TOKENS`]. Facts that don't fit are left out, oldest first.
//! - The Code screen reads the same file, so the path and the format are shared: keep them.
//!
//! Format: each fact is a Markdown list item, `- fact`, on its own line. When reading, the list
//! marker (`-`, `*` or `+`) is optional; blank lines and `#` headings are not facts.
use crate::store::{self, Settings, fold_lower};
use std::collections::HashSet;
use std::path::PathBuf;

/// About how much of the prompt the note may take, counted like the rest of the app (3 bytes a token).
pub const BUDGET_TOKENS: u64 = 2048;

/// The line above the facts in the system prompt.
pub const HEADER: &str =
    "Memory: facts about the user from earlier chats, saved by the user. Use them naturally when they're relevant; don't list them unless asked.";

pub fn path() -> PathBuf {
    store::root().join("memory.md")
}

/// The note's text; empty when the file doesn't exist yet. A byte-order mark (Notepad adds one) is
/// left out; Windows line ends are read like any other.
pub fn read() -> Result<String, String> {
    match std::fs::read(path()) {
        Ok(b) => Ok(decode(b.strip_prefix("\u{FEFF}".as_bytes()).unwrap_or(&b))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("Couldn't read {}: {e}", path().display())),
    }
}

/// The note's bytes as text: UTF-8, and any byte that isn't is the character Latin-1 has for it (an
/// old editor's "café"), so saving the note keeps its words.
fn decode(bytes: &[u8]) -> String {
    bytes.utf8_chunks().flat_map(|c| c.valid().chars().chain(c.invalid().iter().map(|&b| b as char))).collect()
}

/// Held while the note is read, changed and written, so changes made at once (Settings, a chat's
/// Remember this) are all kept.
static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The same between programs (two LLM Panels, the daemon): a lock on the folder, which goes with the
/// handle. One that can't be had within a second is done without. A text editor takes no lock: what
/// it saves in the few milliseconds of a change is lost.
fn lock_folder() -> Option<std::fs::File> {
    let f = std::fs::File::open(store::root()).ok()?;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while !crate::platform::fs::try_lock(&f, true).ok()? {
        if std::time::Instant::now() >= end {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    Some(f)
}

/// Reads the note, changes it and writes it back, with no other change of LLM Panel's between.
/// `change` gives the new text, or `None` to leave the note as it is.
pub fn change<T>(change: impl FnOnce(String) -> Result<(Option<String>, T), String>) -> Result<T, String> {
    let _held = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    let _folder = lock_folder();
    let (new, out) = change(read()?)?;
    if let Some(new) = new {
        write_held(&new)?;
    }
    Ok(out)
}

/// Replaces the note (atomically: temp file, fsync, rename). A note that can't be read isn't
/// replaced.
pub fn write(text: &str) -> Result<(), String> {
    change(|_| Ok((Some(text.to_string()), ())))
}

fn write_held(text: &str) -> Result<(), String> {
    store::write_atomic(&path(), text.as_bytes()).map_err(|e| format!("Couldn't save {}: {e}", path().display()))
}

/// The same tokens-from-bytes estimate the context meter uses.
pub fn tokens(s: &str) -> u64 {
    s.len() as u64 / 3
}

/// Text made one line: runs of whitespace, line breaks included, become one space.
pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The fact a line holds: the line without its list marker. `None` for blank lines and headings.
pub fn fact_of(line: &str) -> Option<&str> {
    let t = line.trim();
    if t.starts_with('#') {
        return None;
    }
    let t = ["- ", "* ", "+ "].iter().find_map(|m| t.strip_prefix(m)).unwrap_or(t).trim();
    (!t.is_empty() && !matches!(t, "-" | "*" | "+")).then_some(t)
}

/// Every fact in the note, in order.
pub fn facts(text: &str) -> Vec<&str> {
    text.lines().filter_map(fact_of).collect()
}

/// Facts compare the same whatever their case and spacing.
fn key(fact: &str) -> String {
    fold_lower(&one_line(fact))
}

/// Tokens one fact takes in the prompt (`- fact` and its line break).
fn fact_tokens(fact: &str) -> u64 {
    (fact.len() as u64 + 3).div_ceil(3)
}

/// What of the note goes into the prompt.
pub struct Fit {
    /// Line numbers (from 0) of the facts left out for want of room.
    pub left_out: HashSet<usize>,
    pub facts: usize,
    /// Tokens of the whole block: the header and the facts that fit.
    pub tokens: u64,
}

/// Which facts fit in [`BUDGET_TOKENS`]: the newest first (the bottom of the note), skipping any
/// that would overflow it, so a new fact is always in unless it alone is too long.
pub fn fit(text: &str) -> Fit {
    let lines: Vec<(usize, &str)> = text.lines().enumerate().filter_map(|(i, l)| fact_of(l).map(|f| (i, f))).collect();
    let mut used = tokens(HEADER) + 1;
    let mut left_out = HashSet::new();
    for &(i, f) in lines.iter().rev() {
        let t = fact_tokens(f);
        if used + t > BUDGET_TOKENS {
            left_out.insert(i);
        } else {
            used += t;
        }
    }
    let tokens = if left_out.len() == lines.len() { 0 } else { used };
    Fit { left_out, facts: lines.len(), tokens }
}

/// The note as a block for the system prompt, or `None` when no fact fits (or there are none).
pub fn prompt_block(text: &str) -> Option<String> {
    let fit = fit(text);
    let kept: Vec<&str> = text.lines().enumerate().filter(|(i, _)| !fit.left_out.contains(i)).filter_map(|(_, l)| fact_of(l)).collect();
    if kept.is_empty() {
        return None;
    }
    let mut s = HEADER.to_string();
    for f in kept {
        s.push_str("\n- ");
        s.push_str(f);
    }
    Some(s)
}

/// The block for the next request: `None` when memory is off, the note is empty, or it can't be read.
pub fn for_prompt(s: &Settings) -> Option<String> {
    if !s.memory {
        return None;
    }
    read().ok().and_then(|t| prompt_block(&t))
}

/// Tokens the memory block adds to every request right now.
pub fn prompt_tokens(s: &Settings) -> u64 {
    for_prompt(s).map(|b| tokens(&b)).unwrap_or(0)
}

/// The note tidied for saving: facts as `- fact`, headings kept, blank lines dropped.
pub fn normalize(text: &str) -> String {
    let mut out = String::new();
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('#') {
            out.push_str(t);
        } else if let Some(f) = fact_of(t) {
            out.push_str("- ");
            out.push_str(&one_line(f));
        } else {
            continue;
        }
        out.push('\n');
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    /// Saved, as this text (made one line).
    New(String),
    /// The note already holds it.
    Already,
}

/// Adds a fact at the end of the note.
pub fn add(fact: &str) -> Result<Added, String> {
    let fact = one_line(fact);
    if fact.is_empty() {
        return Err("There's nothing to remember".into());
    }
    change(|text| {
        let k = key(&fact);
        if facts(&text).iter().any(|f| key(f) == k) {
            return Ok((None, Added::Already));
        }
        let mut out = text;
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("- ");
        out.push_str(&fact);
        out.push('\n');
        Ok((Some(out), Added::New(fact)))
    })
}

/// Takes a fact out of the note (its last copy). `Ok(false)` if the note doesn't hold it, for
/// instance because it was edited since.
pub fn remove(fact: &str) -> Result<bool, String> {
    change(|text| {
        let k = key(fact);
        let lines: Vec<&str> = text.lines().collect();
        let Some(at) = lines.iter().rposition(|l| fact_of(l).is_some_and(|f| key(f) == k)) else { return Ok((None, false)) };
        let mut out: String = lines.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, l)| format!("{l}\n")).collect();
        if out.trim().is_empty() {
            out.clear();
        }
        Ok((Some(out), true))
    })
}

/// Text to start a "Remember this" from: the message made one line, cut at about `max` chars.
pub fn draft_from(message: &str, max: usize) -> String {
    let t = one_line(message);
    if t.chars().count() <= max {
        return t;
    }
    let cut: String = t.chars().take(max).collect();
    // end on a word, not half way through one
    let cut = match cut.rfind(' ') {
        Some(p) if p > max / 2 => cut[..p].to_string(),
        _ => cut,
    };
    format!("{}…", cut.trim_end_matches([',', ';', ':', ' ']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notepads_bom_and_line_ends_are_read() {
        assert_eq!(facts("- a\r\n\r\n* b\r\n"), vec!["a", "b"]);
    }

    #[test]
    fn facts_skip_markers_headings_and_blanks() {
        let t = "# About me\n- Prefers Rust\n* Lives in Lisbon\n\nVegetarian\n-\n+ Uses KDE  \n";
        assert_eq!(facts(t), vec!["Prefers Rust", "Lives in Lisbon", "Vegetarian", "Uses KDE"]);
        assert_eq!(fact_of("   "), None);
        assert_eq!(fact_of("## Work"), None);
    }

    #[test]
    fn normalize_writes_list_items() {
        let t = "# About me\nPrefers   Rust\n\n* Lives in Lisbon\n  - Uses KDE\n";
        assert_eq!(normalize(t), "# About me\n- Prefers Rust\n- Lives in Lisbon\n- Uses KDE\n");
        assert_eq!(normalize("\n\n"), "");
    }

    #[test]
    fn prompt_block_lists_facts_under_the_header() {
        assert_eq!(prompt_block(""), None);
        assert_eq!(prompt_block("# only a heading\n"), None);
        let b = prompt_block("- Prefers Rust\n- Lives in Lisbon\n").unwrap();
        assert_eq!(b, format!("{HEADER}\n- Prefers Rust\n- Lives in Lisbon"));
    }

    #[test]
    fn the_budget_keeps_the_newest_facts() {
        // 300 facts of ~31 bytes: far more than 2K tokens
        let text: String = (0..300).map(|i| format!("- fact number {i:03} about the user\n")).collect();
        let fit = fit(&text);
        assert!(fit.tokens <= BUDGET_TOKENS && fit.tokens > BUDGET_TOKENS - 20, "{}", fit.tokens);
        assert!(!fit.left_out.is_empty());
        // the oldest are left out, the newest kept
        assert!(fit.left_out.contains(&0));
        assert!(!fit.left_out.contains(&299));
        let block = prompt_block(&text).unwrap();
        assert!(block.contains("fact number 299") && !block.contains("fact number 000"));
        assert!(tokens(&block) <= BUDGET_TOKENS);
        // a single fact too long for the budget is skipped, the others still fit
        let huge = format!("- short one\n- {}\n", "x".repeat(7000));
        let fit2 = super::fit(&huge);
        assert_eq!(fit2.left_out, HashSet::from([1]));
        assert_eq!(prompt_block(&huge).unwrap(), format!("{HEADER}\n- short one"));
    }

    #[test]
    fn drafts_are_one_line_and_end_on_a_word() {
        assert_eq!(draft_from("I  live\nin Lisbon.", 100), "I live in Lisbon.");
        let d = draft_from(&"word ".repeat(100), 40);
        assert!(d.ends_with('…') && d.chars().count() <= 41, "{d}");
        assert!(!d.contains("wor…"), "{d}");
    }

    use crate::platform::user::real_home;

    /// add / remove against a real file: the tests run under a fake HOME (see CLAUDE.md), and this
    /// one refuses to touch the user's own note in case they don't.
    #[test]
    fn add_and_remove_round_trip() {
        let _g = audit_data::ONE.lock().unwrap_or_else(|e| e.into_inner());
        let home = std::env::var("HOME").unwrap_or_default();
        if home.is_empty() || real_home().is_some_and(|h| h.trim_end_matches('/') == home.trim_end_matches('/')) {
            eprintln!("skipped: HOME is the real home folder; run the tests under a fake HOME");
            return;
        }
        let _ = std::fs::remove_file(path());
        assert_eq!(add("  Prefers\nRust  ").unwrap(), Added::New("Prefers Rust".into()));
        assert_eq!(add("prefers rust").unwrap(), Added::Already);
        assert_eq!(add("Lives in Lisbon").unwrap(), Added::New("Lives in Lisbon".into()));
        assert_eq!(read().unwrap(), "- Prefers Rust\n- Lives in Lisbon\n");
        assert!(add("   ").is_err());
        assert!(remove("PREFERS RUST").unwrap());
        assert!(!remove("Prefers Rust").unwrap());
        assert_eq!(read().unwrap(), "- Lives in Lisbon\n");
        assert!(remove("Lives in Lisbon").unwrap());
        assert_eq!(read().unwrap(), "");
        let mut s = Settings::default();
        assert!(for_prompt(&s).is_none());
        add("Uses KDE").unwrap();
        assert!(for_prompt(&s).unwrap().ends_with("- Uses KDE"));
        s.memory = false;
        assert!(for_prompt(&s).is_none());
        assert_eq!(prompt_tokens(&s), 0);
        let _ = std::fs::remove_file(path());
    }
}

#[cfg(test)]
mod audit_data {
    use super::*;
    use crate::platform::user::real_home;

    fn fake_home_only() -> bool {
        let home = std::env::var("HOME").unwrap_or_default();
        !(home.is_empty() || real_home().is_some_and(|h| h.trim_end_matches('/') == home.trim_end_matches('/')))
    }

    /// One test at a time has the note.
    pub(super) static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A note saved in another encoding (Windows' ANSI "café" from an old Notepad) keeps its words
    /// when Remember this adds a fact.
    #[test]
    fn remember_keeps_a_notes_other_bytes() {
        assert!(fake_home_only(), "run under a fake HOME");
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(store::root()).unwrap();
        std::fs::write(path(), b"- Likes caf\xe9 au lait\n").unwrap();
        add("Uses KDE").unwrap();
        let bytes = std::fs::read(path()).unwrap();
        let _ = std::fs::remove_file(path());
        assert_eq!(String::from_utf8_lossy(&bytes), "- Likes caf\u{e9} au lait\n- Uses KDE\n");
    }

    /// A note that can't be read right now isn't replaced, by any change.
    #[test]
    #[cfg(unix)]
    fn a_note_that_cant_be_read_isnt_replaced() {
        assert!(fake_home_only(), "run under a fake HOME");
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(store::root()).unwrap();
        std::fs::write(path(), "- Mine\n").unwrap();
        crate::platform::fs::set_mode(&path(), 0o000).unwrap();
        let tried = [write("- Other\n").is_err(), add("New").is_err(), remove("Mine").is_err()];
        crate::platform::fs::set_mode(&path(), 0o600).unwrap();
        let text = read().unwrap();
        let _ = std::fs::remove_file(path());
        assert_eq!((tried, text.as_str()), ([true; 3], "- Mine\n"));
    }

    /// The same from two programs at once: each fact is kept.
    #[test]
    #[cfg(unix)]
    fn two_programs_at_once_keep_every_fact() {
        const WHO: &str = "LLM_PANEL_TEST_MEMORY_WRITER";
        if let Ok(who) = std::env::var(WHO) {
            for i in 0..60 {
                add(&format!("{who} fact {i}")).unwrap();
            }
            return;
        }
        assert!(fake_home_only(), "run under a fake HOME");
        let home = std::env::temp_dir().join(format!("lp-memory-two-{}", std::process::id()));
        std::fs::create_dir_all(home.join("local-llm")).unwrap();
        let run = |who: &str| {
            crate::platform::command(std::env::current_exe().unwrap())
                .args(["--exact", "memory::audit_data::two_programs_at_once_keep_every_fact"])
                .env(WHO, who)
                .env("HOME", &home)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let both = [run("one"), run("two")];
        for mut c in both {
            assert!(c.wait().unwrap().success());
        }
        let text = std::fs::read_to_string(home.join("local-llm/memory.md")).unwrap();
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(facts(&text).len(), 120);
    }

    /// Two "Remember this" at once (the Qt window's Settings › Memory on the GUI thread and a
    /// chat's Remember this on the chat thread): both facts must be kept.
    #[test]
    fn two_adds_at_once_keep_both_facts() {
        assert!(fake_home_only(), "run under a fake HOME");
        let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(store::root()).unwrap();
        let _ = std::fs::remove_file(path());
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let hs: Vec<_> = (0..2)
            .map(|t| {
                let b = barrier.clone();
                std::thread::spawn(move || {
                    b.wait();
                    for i in 0..100 {
                        let _ = add(&format!("thread {t} fact {i}"));
                    }
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        let text = read().unwrap_or_default();
        let _ = std::fs::remove_file(path());
        assert_eq!(facts(&text).len(), 200, "facts lost: {} of 200 kept", facts(&text).len());
    }
}
