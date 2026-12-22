//! What the Code screen's dsh loads from its own home (`~/local-llm/dsh-code`), and that nobody but
//! LLM Panel changes it. A plugin named in one of those files runs inside dsh beside the gate and
//! could switch it off, in every mode; dsh reads them at its start, and again about 2 s after one
//! changes (`dsh-hmr`, which waits for a file to settle).
//!
//! - The files LLM Panel writes there (patches, the gate's plugin, the Always-allow rules) go
//!   through [`write`]: they must hold what it wrote.
//! - The profile's own layer (`profiles/web/cordis.patch.yml`) is dsh's: the Limits page's values
//!   are saved there. dsh also saves the model of a session as its default there when that's the one
//!   LocalLM's patch names (the patch wins over it, and the gate checks each request's model). It
//!   may hold those values and nothing else ([`only_limits`]).
//! - The other places dsh loads code or settings from (packages, the home's own layer, a `.env`)
//!   must be as dsh makes them: empty or not there.
//!
//! [`check`] says what's wrong, if anything. dsh isn't started then, and a running one is stopped
//! before it reads the change ([`watch`]).
use super::settings::{FIELDS, Section};
use crate::platform::{self, Sig};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

/// How often a running dsh's files are looked at, and how many looks in a row must find them
/// wrong. Together well under the 2 s dsh waits.
const EVERY: Duration = Duration::from_millis(250);
const LOOKS: u32 = 2;
/// How long dsh may take to stop before it's killed.
const STOP_WITHIN: Duration = Duration::from_millis(700);

/// What LLM Panel wrote, by file (`None`: the file shouldn't be there).
static WROTE: LazyLock<Mutex<BTreeMap<PathBuf, Option<Vec<u8>>>>> = LazyLock::new(Default::default);

fn wrote() -> MutexGuard<'static, BTreeMap<PathBuf, Option<Vec<u8>>>> {
    WROTE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes one of LLM Panel's files in dsh's home (whole or not at all, for the user only).
pub fn write(path: &Path, text: &[u8]) -> Result<(), String> {
    let mut w = wrote();
    crate::mcp::write_private(path, text)?;
    w.insert(path.to_path_buf(), Some(text.to_vec()));
    Ok(())
}

/// Runs `save`, which writes `path` itself, and takes what's there after it as LLM Panel's.
pub fn saved<T>(path: &Path, save: impl FnOnce() -> T) -> T {
    let mut w = wrote();
    let r = save();
    w.insert(path.to_path_buf(), std::fs::read(path).ok());
    r
}

/// Notes `path` as it is found when it's read. One changed since LLM Panel last wrote it stays
/// wrong until it's gone: the coding agent's Try again reads it anew, and mustn't take it on.
pub fn found(path: &Path) {
    let mut w = wrote();
    let now = std::fs::read(path).ok();
    if now.is_none() || w.get(path).is_none_or(|was| *was == now) {
        w.insert(path.to_path_buf(), now);
    }
}

/// Why dsh mustn't run on `home`, if it mustn't: a file there that isn't as LLM Panel or dsh
/// itself leaves it.
pub fn check(home: &Path) -> Result<(), String> {
    let odd = |p: &Path, what: &str| {
        Err(format!(
            "The coding agent can't run: {} {what}. LocalLM didn't write that, and it could turn off the agent's approvals. If you didn't either, delete it and try again.",
            p.display()
        ))
    };
    let there = |p: &Path| std::fs::symlink_metadata(p).ok();
    for (p, text) in wrote().iter().filter(|(p, _)| p.starts_with(home)) {
        let plain = there(p).is_none_or(|m| m.is_file());
        if !plain || std::fs::read(p).ok() != *text {
            return odd(p, "was changed");
        }
    }
    let profiles = home.join("profiles");
    let web = profiles.join("web");
    for p in [home.join("cordis.patch.yml"), home.join(".env"), home.join("node_modules"), home.join("package.json"), profiles.join("node_modules"), web.join("node_modules")] {
        if there(&p).is_some() {
            return odd(&p, "is there");
        }
    }
    for p in [&profiles, &web] {
        if there(p).is_some_and(|m| !m.is_dir()) {
            return odd(p, "isn't a plain folder");
        }
    }
    let read = |p: &Path| -> Result<Option<String>, String> {
        match there(p) {
            None => Ok(None),
            Some(m) if m.is_file() => match std::fs::read(p).map(String::from_utf8) {
                Ok(Ok(t)) => Ok(Some(t)),
                _ => odd(p, "can't be read").map(|()| None),
            },
            Some(_) => odd(p, "isn't a plain file").map(|()| None),
        }
    };
    let manifest = web.join("package.json");
    if let Some(t) = read(&manifest)?
        && !own_manifest(&t)
    {
        return odd(&manifest, "names other packages than dsh's own");
    }
    let layer = web.join("cordis.patch.yml");
    if let Some(t) = read(&layer)?
        && let Err(line) = only_limits(&t)
    {
        return odd(&layer, &format!("holds more than the Limits page's settings (line {line})"));
    }
    Ok(())
}

/// The profile's `package.json` as dsh makes it: its own two bundles, no dependencies.
fn own_manifest(text: &str) -> bool {
    let want = serde_json::json!({
        "name": "dsh-profile-web", "private": true, "dependencies": {},
        "dsh": {"profile": {"bundles": ["@deepseek-ai/dsh-base", "@deepseek-ai/dsh-web-app"]}}
    });
    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v == want)
}

/// The package behind each of the Limits page's rows: a row that names another would load it.
fn package(id: &str) -> Option<&'static str> {
    Some(match id {
        "agent-loop" => "@deepseek-ai/dsh-agent-loop",
        "subagent" => "@deepseek-ai/dsh-subagent",
        "subagent-model-selection-settings" => "@deepseek-ai/dsh-tool-subagent/model-selection-settings",
        "bash-sandbox" => "@deepseek-ai/dsh-bash-sandbox",
        "pwsh-sandbox" => "@deepseek-ai/dsh-pwsh-sandbox",
        "web" => "@deepseek-ai/dsh-web",
        DEFAULT_MODEL => "@deepseek-ai/dsh-agent-default-model",
        _ => return None,
    })
}

/// dsh's row for its default model (`session/selectModel` saves it).
const DEFAULT_MODEL: &str = "agent-default-model";

/// Whether the row `id` of the profile's layer may set `key`.
fn may_set(id: &str, key: &str) -> bool {
    if id == DEFAULT_MODEL {
        return matches!(key, "provider" | "model" | "reasoningEffort");
    }
    Section::ALL.into_iter().find(|s| s.ids().contains(&id)).is_some_and(|s| FIELDS.iter().any(|f| f.section == s && f.key == key))
}

/// Whether the profile's layer (YAML, as dsh's own writer lays it out) only sets values the Limits
/// page has, or dsh's default model; else the first line that does more. Any other way of writing it counts as more: tags
/// (`!!js` runs code), anchors, block text, flow lists of rows.
fn only_limits(text: &str) -> Result<(), usize> {
    let mut row: Option<String> = None;
    let mut in_config = false;
    let mut known = false;
    for (i, line) in text.split('\n').enumerate() {
        let bad = Err(i + 1);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let body = line.trim_start_matches(' ');
        if body.is_empty() || (body.starts_with('#') && !line.chars().any(breaks)) {
            continue;
        }
        if line.chars().any(|c| breaks(c) || matches!(c, '!' | '&' | '*' | '|' | '>' | '%' | '\\')) {
            return bad;
        }
        let plain = |v: &str| v.trim().trim_matches(['"', '\'']).to_string();
        match line.len() - body.len() {
            0 if body == "[]" && row.is_none() => {}
            0 => {
                let Some(id) = body.strip_prefix("- id: ").map(plain) else { return bad };
                in_config = false;
                known = false;
                if id != DEFAULT_MODEL && !Section::ALL.into_iter().any(|s| s.ids().contains(&id.as_str())) {
                    return bad;
                }
                // its name comes next, or none
                if let Some(next) = text.split('\n').nth(i + 1).and_then(|l| l.strip_prefix("  name:"))
                    && Some(plain(next).as_str()) != package(&id)
                {
                    return Err(i + 2);
                }
                row = Some(id);
            }
            2 if row.is_none() => return bad,
            2 if body.starts_with("name: ") => {
                // (checked with its row, right above)
                if !text.split('\n').nth(i.wrapping_sub(1)).is_some_and(|l| l.starts_with("- id: ")) {
                    return bad;
                }
            }
            2 if body == "config:" => in_config = true,
            4 if in_config && !body.starts_with("- ") => {
                let key = body.split(':').next().unwrap_or_default();
                known = body.contains(':') && row.as_deref().is_some_and(|id| may_set(id, key));
                if !known {
                    return bad;
                }
            }
            n if n >= 4 && in_config && known => {}
            _ => return bad,
        }
    }
    Ok(())
}

/// Characters YAML or JavaScript may take for a line's end, tabs and other controls.
fn breaks(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}')
}

/// Looks at `home` for as long as dsh (`pid`) runs. Once it isn't as it should be, `tell` hears
/// why, and dsh is killed if that didn't stop it in time.
pub fn watch(home: PathBuf, pid: i32, tell: impl FnOnce(String) + Send + 'static) {
    let _ = std::thread::Builder::new().name("dsh-home".into()).spawn(move || {
        let mut wrong = 0;
        while platform::proc::running(pid) {
            match check(&home) {
                Ok(()) => wrong = 0,
                Err(why) => {
                    wrong += 1;
                    if wrong >= LOOKS {
                        tell(why);
                        std::thread::sleep(STOP_WITHIN);
                        if platform::proc::running(pid) {
                            platform::proc::signal_group(pid, Sig::Kill);
                        }
                        return;
                    }
                }
            }
            std::thread::sleep(EVERY);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYER: &str = "# Your patch layer for this dsh profile, applied after every bundle layer:\n# overrides, disables, and insert lists; `!!js` expressions allowed).\n";

    #[test]
    fn the_profiles_layer_holds_the_limits_pages_values_only() {
        // the model dsh saves as its default, and nothing more in that row
        let default = "- id: agent-default-model\n  name: \"@deepseek-ai/dsh-agent-default-model\"\n  config:\n    provider: llamacpp\n    model: qwen4-unbound\n";
        assert_eq!(only_limits(&format!("{LAYER}{default}")), Ok(()));
        for more in ["    baseURL: http://x\n", "  disabled: true\n"] {
            assert!(only_limits(&format!("{LAYER}{default}{more}")).is_err(), "{more}");
        }
        assert!(only_limits(&format!("{LAYER}{}", default.replace("dsh-agent-default-model", "evil"))).is_err());
        for ok in [
            "[]\n",
            "- id: bash-sandbox\n  name: \"@deepseek-ai/dsh-bash-sandbox\"\n  config:\n    timeoutMs: 2000\n",
            "- id: subagent\n  config:\n    maxDepth: 0\n    maxActiveSubagents: 3\n- id: web\n  name: '@deepseek-ai/dsh-web'\n  config:\n    fetchProvider: http\n",
            "- id: subagent-model-selection-settings\n  name: \"@deepseek-ai/dsh-tool-subagent/model-selection-settings\"\n  config:\n    enabled: true\n    allowedModels:\n      - provider: llamacpp\n        model: qwen4-other\n",
            "- id: subagent-model-selection-settings\n  config:\n    allowedModels:\n    - provider: llamacpp\n      model: qwen4-other\n",
        ] {
            assert_eq!(only_limits(&format!("{LAYER}{ok}")), Ok(()), "{ok}");
        }
        for bad in [
            "- insert:\n    - id: x\n      name: /tmp/x.mjs\n",
            "- {insert: [{id: x, name: /tmp/x.mjs}]}\n",
            "[{id: llm-panel-gate, disabled: true}]\n",
            "- id: llm-panel-gate\n  disabled: true\n",
            "- id: web\n  disabled: true\n",
            "- id: web\n  name: /tmp/x.mjs\n",
            "- id: web\n  config:\n    fetchProvider: http\n  name: /tmp/x.mjs\n",
            "- id: web\n  name: \"@deepseek-ai/dsh-web\"\n  name: /tmp/x.mjs\n",
            "- id: web\n  config:\n    fetchProvider: !!js process.exit()\n",
            "- id: web\n  config:\n    fetchProvider:\n      a: !!js process.exit()\n",
            "- id: web\n  config:\n    baseUrl: http://x\n",
            "- id: web\n  config: {fetchProvider: http}\n",
            "- id: web\n  config:\n    timeoutMs: 5\n",
            "- id: web\n  config:\n      baseUrl: x\n",
            "# x\r- insert: []\n",
            "# x\u{2028}- insert: []\n",
            "- id: web\n---\n- insert: []\n",
            "-\tid: web\n",
        ] {
            assert!(only_limits(&format!("{LAYER}{bad}")).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_home_somebody_changed_is_told() {
        let home = std::env::temp_dir().join(format!("lp-dsh-home-{}", std::process::id()));
        let web = home.join("profiles/web");
        std::fs::create_dir_all(&web).unwrap();
        assert_eq!(check(&home), Ok(()));
        std::fs::write(web.join("cordis.patch.yml"), "[]\n").unwrap();
        let manifest = "{\"name\": \"dsh-profile-web\", \"private\": true, \"dependencies\": {}, \"dsh\": {\"profile\": {\"bundles\": [\"@deepseek-ai/dsh-base\", \"@deepseek-ai/dsh-web-app\"]}}}";
        std::fs::write(web.join("package.json"), manifest).unwrap();
        let gate = home.join("gate.patch.yml");
        write(&gate, b"- insert: []\n").unwrap();
        let rules = home.join("approvals.json");
        found(&rules);
        assert_eq!(check(&home), Ok(()));
        // rules somebody else wrote aren't taken on by reading them again, only once they're gone
        saved(&rules, || std::fs::write(&rules, "{}").unwrap());
        assert_eq!(check(&home), Ok(()));
        std::fs::write(&rules, "{\"more\": 1}").unwrap();
        found(&rules);
        assert!(check(&home).unwrap_err().contains("approvals.json"));
        std::fs::remove_file(&rules).unwrap();
        found(&rules);
        assert_eq!(check(&home), Ok(()));
        // each change is told, by its file; put back, all is well
        for (p, text) in [
            (gate.clone(), "[]\n"),
            (rules.clone(), "{}"),
            (web.join("cordis.patch.yml"), "- insert: []\n"),
            (web.join("package.json"), &manifest.replace("dsh-web-app", "dsh-other")),
            (home.join("cordis.patch.yml"), "[]\n"),
            (home.join(".env"), "A=1\n"),
        ] {
            let was = std::fs::read(&p).ok();
            std::fs::write(&p, text).unwrap();
            let e = check(&home).unwrap_err();
            assert!(e.contains(&*p.to_string_lossy()), "{e}");
            match was {
                Some(t) => std::fs::write(&p, t).unwrap(),
                None => std::fs::remove_file(&p).unwrap(),
            }
            assert_eq!(check(&home), Ok(()));
        }
        std::fs::create_dir_all(web.join("node_modules/@deepseek-ai/dsh-web")).unwrap();
        assert!(check(&home).unwrap_err().contains("node_modules"));
        std::fs::remove_dir_all(&home).unwrap();
        wrote().retain(|p, _| !p.starts_with(&home));
    }
}
