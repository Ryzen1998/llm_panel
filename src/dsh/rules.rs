//! The "Always allow" answers, kept between starts.
use crate::agent::AlwaysRule;
use crate::platform;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

/// The "Always allow" rules of every session, kept in a file of their own (`approvals.json` in
/// dsh's folder) so that resuming a session after LocalLM restarts brings its rules back.
/// A new session starts with none. A file that can't be trusted (unreadable, not this user's, or
/// writable by others) is ignored: then nothing is allowed without asking.
pub(crate) struct RuleBook {
    path: PathBuf,
    sessions: BTreeMap<String, Vec<AlwaysRule>>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct RuleFile {
    version: u32,
    sessions: BTreeMap<String, Vec<AlwaysRule>>,
}

impl RuleBook {
    /// The rules in `path`, and why the file was ignored if it was.
    pub(crate) fn load(path: PathBuf) -> (RuleBook, Option<String>) {
        let read = || -> Result<BTreeMap<String, Vec<AlwaysRule>>, String> {
            let m = match std::fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
                Err(e) => return Err(e.to_string()),
            };
            if !m.is_file() || !platform::fs::private_to_me(&path, &m) {
                return Err("not a private file of this user".into());
            }
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let f: RuleFile = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            if f.version != 1 {
                return Err(format!("version {}", f.version));
            }
            Ok(f.sessions)
        };
        match read() {
            Ok(sessions) => (RuleBook { path, sessions }, None),
            Err(why) => (RuleBook { path, sessions: BTreeMap::new() }, Some(why)),
        }
    }

    pub(crate) fn rules(&self, session: &str) -> Vec<AlwaysRule> {
        self.sessions.get(session).cloned().unwrap_or_default()
    }

    /// Adds a rule; false if the session had it already.
    pub(crate) fn add(&mut self, session: &str, rule: AlwaysRule) -> bool {
        let rs = self.sessions.entry(session.to_string()).or_default();
        if rs.contains(&rule) {
            return false;
        }
        rs.push(rule);
        true
    }

    /// Drops a rule; false if the session didn't have it.
    pub(crate) fn revoke(&mut self, session: &str, rule: &AlwaysRule) -> bool {
        let Some(rs) = self.sessions.get_mut(session) else { return false };
        let n = rs.len();
        rs.retain(|r| r != rule);
        let gone = rs.len() != n;
        if rs.is_empty() {
            self.sessions.remove(session);
        }
        gone
    }

    /// Writes the file (owner-only), replacing it in one step. A file that was ignored is copied
    /// aside first; one that can't be copied isn't replaced.
    pub(crate) fn save(&self) -> Result<(), String> {
        if RuleBook::load(self.path.clone()).1.is_some() {
            crate::store::keep_copy(&self.path)?;
        }
        let text = serde_json::to_string_pretty(&RuleFile { version: 1, sessions: self.sessions.clone() }).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut f = platform::fs::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o600).open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_kept_per_session_and_can_be_taken_back() {
        let d = std::env::temp_dir().join(format!("lp-rules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("approvals.json");
        let (mut book, why) = RuleBook::load(path.clone());
        assert!(why.is_none() && book.rules("s1").is_empty(), "no file: no rules");
        let cmd = AlwaysRule::Command { command: "cargo test".into() };
        assert!(book.add("s1", AlwaysRule::Edits) && book.add("s1", cmd.clone()));
        assert!(!book.add("s1", AlwaysRule::Edits), "once");
        book.save().unwrap();
        if !platform::WINDOWS {
            assert_eq!(platform::fs::mode(&std::fs::metadata(&path).unwrap()) & 0o777, 0o600);
        }
        // a restart brings them back, for that session only
        let (mut book, why) = RuleBook::load(path.clone());
        assert!(why.is_none());
        assert_eq!(book.rules("s1"), vec![AlwaysRule::Edits, cmd.clone()]);
        assert!(book.rules("s2").is_empty(), "a new session starts with none");
        assert!(book.rules("s1").contains(&AlwaysRule::Edits) && book.rules("s2").is_empty());
        assert!(book.revoke("s1", &AlwaysRule::Edits) && !book.revoke("s1", &AlwaysRule::Edits));
        book.save().unwrap();
        let (book, _) = RuleBook::load(path.clone());
        assert_eq!(book.rules("s1"), vec![cmd.clone()]);
        assert!(!book.rules("s1").contains(&AlwaysRule::Edits));
        // a file that can't be trusted counts as no rules
        if !platform::WINDOWS {
            platform::fs::set_mode(&path, 0o666).unwrap();
            let (book, why) = RuleBook::load(path.clone());
            assert!(why.is_some() && book.rules("s1").is_empty(), "writable by others");
        }
        for bad in ["{", r#"{"version":2,"sessions":{}}"#, r#"{"version":1,"sessions":{"s1":[{"kind":"tool","name":"webfetch"}]}}"#] {
            std::fs::remove_file(&path).unwrap();
            std::fs::write(&path, bad).unwrap();
            platform::fs::set_mode(&path, 0o600).unwrap();
            let (book, why) = RuleBook::load(path.clone());
            assert!(why.is_some() && book.rules("s1").is_empty(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
