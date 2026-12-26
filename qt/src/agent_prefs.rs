//! `AgentPrefs`: the coding agent's own settings for Settings › Code agent › Limits
//! (`AgentSettings.qml`, design/system/SPEC.md section 9), read from and saved to the running
//! DeepSeek Harness (`dsh::settings`). Every call to dsh runs on a thread of its own; the answers
//! come back through `CxxQtThread::queue`. dsh starts only with the Code screen, so with no dsh
//! running the page says so and offers Try again.
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use llm_panel_engine::dsh::settings::{self as ds, ModelChoice, SaveError, Section, Settings};
use llm_panel_engine::keys;
use llm_panel_engine::web_search::{self, searxng};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::pin::Pin;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        // The rows, as JSON: [{section, title, key, label, hint, kind, unit, value, standard, min,
        // max, served, busy, problem}] (AgentSettings.qml's roles).
        #[qproperty(QString, rows, READ, NOTIFY)]
        // The models dsh offers: [{provider, model, name}].
        #[qproperty(QString, choices, READ, NOTIFY)]
        // "reading" | "ready" | "failed"
        #[qproperty(QString, phase, READ, NOTIFY)]
        #[qproperty(QString, failure, READ, NOTIFY)]
        #[qproperty(bool, writable, READ, NOTIFY)]
        #[qproperty(bool, conflict, READ, NOTIFY)]
        // Web search (SettingsCode.qml): {key, service, note, error, server: {url, user, password}
        // or null, busy: "" | "key" | "server" | "test", problem: {of, text}, tested}. The key and
        // the password never come this way, only whether there is one.
        #[qproperty(QString, search, READ, NOTIFY)]
        type AgentPrefs = super::AgentPrefsRust;
    }

    impl cxx_qt::Threading for AgentPrefs {}

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        /// Reads the settings (and the models) from the running dsh.
        #[qinvokable]
        fn load(self: Pin<&mut AgentPrefs>);
        /// `value` is JSON.
        #[qinvokable]
        fn save(self: Pin<&mut AgentPrefs>, section: &QString, key: &QString, value: &QString);
        #[qinvokable]
        fn reset(self: Pin<&mut AgentPrefs>, section: &QString, key: &QString);
        /// The note about a change made elsewhere was seen.
        #[qinvokable]
        fn seen(self: Pin<&mut AgentPrefs>);
        /// Reads which web search is set up and which one works now.
        #[qinvokable]
        fn load_search(self: Pin<&mut AgentPrefs>);
        /// The Tavily key: saved, or removed if empty.
        #[qinvokable]
        fn save_search_key(self: Pin<&mut AgentPrefs>, key: &QString);
        /// The user's own SearXNG server. `answer`: what to do with the password: "keep", "set" or
        /// "remove". An empty address removes the server and its password.
        #[qinvokable]
        fn save_search_server(self: Pin<&mut AgentPrefs>, url: &QString, user: &QString, answer: &QString, password: &QString);
        /// One search on it, to see whether it works.
        #[qinvokable]
        fn test_search_server(self: Pin<&mut AgentPrefs>);
        /// The General tab's engine line: JSON {installed, version, folder, shell, terminal}.
        #[qinvokable]
        fn engine(self: &AgentPrefs) -> QString;
    }
}

pub struct AgentPrefsRust {
    rows: QString,
    choices: QString,
    phase: QString,
    failure: QString,
    writable: bool,
    conflict: bool,
    search: QString,
    settings: Option<Settings>,
    models: Option<Vec<ModelChoice>>,
    busy: HashSet<String>,
    problems: HashMap<String, String>,
    // a read still on its way: its answer is dropped when another was asked for since
    round: u64,
}

impl Default for AgentPrefsRust {
    fn default() -> Self {
        AgentPrefsRust {
            rows: QString::from("[]"),
            choices: QString::from("[]"),
            phase: QString::from("reading"),
            failure: QString::default(),
            writable: true,
            conflict: false,
            search: QString::from(&search_json(&Default::default(), "", None, "")),
            settings: None,
            models: None,
            busy: HashSet::new(),
            problems: HashMap::new(),
            round: 0,
        }
    }
}

/// `AgentPrefs.search`.
fn search_json(s: &web_search::Status, busy: &str, problem: Option<(&str, &str)>, tested: &str) -> String {
    json!({
        "key": s.key, "service": s.service, "note": s.note, "error": s.error,
        "server": s.server.as_ref().map(|(url, user, password)| json!({"url": url, "user": user, "password": password})),
        "busy": busy,
        "problem": problem.map(|(of, text)| json!({"of": of, "text": text})),
        "tested": tested,
    })
    .to_string()
}

/// The section by the name the rows give it.
fn section_named(name: &str) -> Option<Section> {
    Section::ALL.into_iter().find(|s| format!("{s:?}") == name)
}

fn limit(n: Option<f64>) -> String {
    n.map(|n| if n.fract() == 0.0 { format!("{}", n as i64) } else { n.to_string() }).unwrap_or_default()
}

/// The rows for the page, in dsh's order.
pub fn rows_json(settings: &Settings, busy: &HashSet<String>, problems: &HashMap<String, String>) -> String {
    let mut out = vec![];
    for st in &settings.sections {
        for s in &st.settings {
            let f = s.field;
            out.push(json!({
                "section": format!("{:?}", st.section),
                "title": st.section.title(),
                "key": f.key,
                "label": f.label,
                "hint": f.hint,
                "kind": format!("{:?}", f.kind),
                "unit": f.unit.unwrap_or(""),
                "value": s.value.to_string(),
                "standard": s.default.to_string(),
                "min": limit(s.min),
                "max": limit(s.max),
                "served": st.served,
                "busy": busy.contains(f.key),
                "problem": problems.get(f.key).cloned().unwrap_or_default(),
            }));
        }
    }
    Value::Array(out).to_string()
}

fn choices_json(models: &[ModelChoice]) -> String {
    Value::Array(models.iter().map(|m| json!({"provider": m.provider, "model": m.model, "name": m.name})).collect()).to_string()
}

/// What goes into a row's `problem` (SPEC section 9); `None` for a conflict.
pub fn problem_of(e: &SaveError) -> Option<String> {
    match e {
        SaveError::Invalid(m) => Some(m.clone()),
        SaveError::Refused(m) => Some(format!("The agent refused this: {m}")),
        SaveError::Failed(e) => Some(format!("Not saved: the agent couldn't be reached ({e}).")),
        SaveError::Conflict => None,
    }
}

const NOT_RUNNING: &str = "The coding agent isn't running. Open a project on the Code screen to start it, then try again.";

/// dsh's program as the Code screen starts it (under test, `LLM_PANEL_DSH_PROGRAM`).
fn dsh_program() -> PathBuf {
    if std::env::var_os("LLM_PANEL_QT_FAKE").is_some() {
        if let Some(p) = std::env::var_os("LLM_PANEL_DSH_PROGRAM") {
            return PathBuf::from(p);
        }
    }
    llm_panel_engine::dsh::program()
}

/// The version in the package.json nearest above the program (the link followed).
fn dsh_version(program: &Path) -> Option<String> {
    let real = std::fs::canonicalize(program).ok()?;
    for dir in real.ancestors().skip(1).take(6) {
        let Ok(text) = std::fs::read_to_string(dir.join("package.json")) else { continue };
        let v: Value = serde_json::from_str(&text).ok()?;
        if let Some(version) = v.get("version").and_then(Value::as_str) {
            return Some(version.to_string());
        }
    }
    None
}

fn tilde(p: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    match p.strip_prefix(&home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

/// The terminal "Open in system terminal" starts: the first of the launch buttons' list
/// (`platform::desktop::terminal_command`) on the PATH.
fn system_terminal() -> String {
    if llm_panel_engine::platform::WINDOWS {
        return "Windows Terminal".into();
    }
    const NAMES: [(&str, &str); 11] = [
        ("konsole", "Konsole"),
        ("ptyxis", "Ptyxis"),
        ("kgx", "GNOME Console"),
        ("gnome-terminal", "GNOME Terminal"),
        ("kitty", "kitty"),
        ("alacritty", "Alacritty"),
        ("ghostty", "Ghostty"),
        ("wezterm", "WezTerm"),
        ("foot", "foot"),
        ("xdg-terminal-exec", "xdg-terminal-exec"),
        ("xterm", "xterm"),
    ];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    NAMES
        .iter()
        .find(|(bin, _)| dirs.iter().any(|d| d.join(bin).is_file()))
        .map(|(_, name)| name.to_string())
        .unwrap_or_else(|| "none found".into())
}

impl qobject::AgentPrefs {
    fn show(mut self: Pin<&mut Self>) {
        let (rows, choices) = {
            let r = self.rust();
            (
                r.settings.as_ref().map(|s| rows_json(s, &r.busy, &r.problems)).unwrap_or_else(|| "[]".into()),
                r.models.as_deref().map(choices_json).unwrap_or_else(|| "[]".into()),
            )
        };
        if self.rust().rows.to_string() != rows {
            self.as_mut().rust_mut().rows = QString::from(&rows);
            self.as_mut().rows_changed();
        }
        if self.rust().choices.to_string() != choices {
            self.as_mut().rust_mut().choices = QString::from(&choices);
            self.as_mut().choices_changed();
        }
    }

    fn set_phase_to(mut self: Pin<&mut Self>, phase: &str, failure: &str) {
        if self.rust().phase.to_string() != phase {
            self.as_mut().rust_mut().phase = QString::from(phase);
            self.as_mut().phase_changed();
        }
        if self.rust().failure.to_string() != failure {
            self.as_mut().rust_mut().failure = QString::from(failure);
            self.as_mut().failure_changed();
        }
    }

    fn set_conflict_to(mut self: Pin<&mut Self>, on: bool) {
        if self.rust().conflict != on {
            self.as_mut().rust_mut().conflict = on;
            self.as_mut().conflict_changed();
        }
    }

    pub fn load(mut self: Pin<&mut Self>) {
        let round = {
            let mut r = self.as_mut().rust_mut();
            r.round += 1;
            r.round
        };
        let Some(client) = crate::code::dsh_client() else {
            self.set_phase_to("failed", NOT_RUNNING);
            return;
        };
        if self.rust().settings.is_none() {
            self.as_mut().set_phase_to("reading", "");
        }
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let read = Settings::read(&client);
            let models = ModelChoice::read(&client).ok();
            let _ = qt.queue(move |o| o.loaded(round, read.map_err(|e| e.to_string()), models));
        });
    }

    fn loaded(mut self: Pin<&mut Self>, round: u64, read: Result<Settings, String>, models: Option<Vec<ModelChoice>>) {
        if round != self.rust().round {
            return;
        }
        match read {
            Ok(s) => {
                let w = s.writable;
                {
                    let mut r = self.as_mut().rust_mut();
                    r.settings = Some(s);
                    if models.is_some() {
                        r.models = models;
                    }
                }
                if self.rust().writable != w {
                    self.as_mut().rust_mut().writable = w;
                    self.as_mut().writable_changed();
                }
                self.as_mut().show();
                self.set_phase_to("ready", "");
            }
            Err(e) => {
                if self.rust().settings.is_none() {
                    self.set_phase_to("failed", &format!("The agent's settings couldn't be read: {e}"));
                }
            }
        }
    }

    pub fn save(self: Pin<&mut Self>, section: &QString, key: &QString, value: &QString) {
        let Ok(v) = serde_json::from_str::<Value>(&value.to_string()) else { return };
        self.change(section.to_string(), key.to_string(), Some(v));
    }

    pub fn reset(self: Pin<&mut Self>, section: &QString, key: &QString) {
        self.change(section.to_string(), key.to_string(), None);
    }

    /// A save (`Some`) or a reset (`None`) of one setting, on a thread.
    fn change(mut self: Pin<&mut Self>, section: String, key: String, value: Option<Value>) {
        let Some(sec) = section_named(&section) else { return };
        let state = self.rust().settings.as_ref().map(|s| s.section(sec).clone());
        let Some(state) = state else { return };
        self.as_mut().set_conflict_to(false);
        let Some(client) = crate::code::dsh_client() else {
            self.as_mut().rust_mut().problems.insert(key, NOT_RUNNING.into());
            self.show();
            return;
        };
        {
            let mut r = self.as_mut().rust_mut();
            r.problems.remove(&key);
            r.busy.insert(key.clone());
        }
        self.as_mut().show();
        let models = self.rust().models.clone();
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let r = match &value {
                Some(v) => ds::save(&client, &state, &key, v, None, models.as_deref()),
                None => ds::reset(&client, &state, &key),
            };
            let _ = qt.queue(move |o| o.changed(sec, key, r));
        });
    }

    fn changed(mut self: Pin<&mut Self>, sec: Section, key: String, r: Result<ds::SectionState, SaveError>) {
        self.as_mut().rust_mut().busy.remove(&key);
        match r {
            Ok(state) => {
                if let Some(s) = self.as_mut().rust_mut().settings.as_mut() {
                    if let Some(at) = s.sections.iter_mut().find(|x| x.section == sec) {
                        *at = state;
                    }
                }
                self.show();
            }
            Err(e) => match problem_of(&e) {
                Some(p) => {
                    self.as_mut().rust_mut().problems.insert(key, p);
                    self.show();
                }
                None => {
                    self.as_mut().set_conflict_to(true);
                    self.as_mut().show();
                    self.load();
                }
            },
        }
    }

    pub fn seen(self: Pin<&mut Self>) {
        self.set_conflict_to(false);
    }

    pub fn load_search(self: Pin<&mut Self>) {
        self.search_work("", || Ok(String::new()));
    }

    pub fn save_search_key(self: Pin<&mut Self>, key: &QString) {
        let key = key.to_string();
        self.search_work("key", move || {
            let key = Some(key.trim()).filter(|k| !k.is_empty());
            keys::set_one(keys::TAVILY, key).map(|_| String::new())
        });
    }

    pub fn save_search_server(self: Pin<&mut Self>, url: &QString, user: &QString, answer: &QString, password: &QString) {
        let (url, user, answer, password) = (url.to_string(), user.to_string(), answer.to_string(), password.to_string());
        self.search_work("server", move || {
            if url.trim().is_empty() {
                return searxng::remove().map(|_| String::new());
            }
            let password = match answer.as_str() {
                "set" => searxng::Password::Set(password),
                "remove" => searxng::Password::Remove,
                _ => searxng::Password::Keep,
            };
            searxng::save(&url, &user, password).map(|_| String::new())
        });
    }

    pub fn test_search_server(self: Pin<&mut Self>) {
        self.search_work("test", || {
            web_search::test_server().map(|n| match n {
                0 => "It answers, but found nothing for a test word.".to_string(),
                _ => format!("It works: {n} results for a test word."),
            })
        });
    }

    /// Does `work` on a thread (it reads and writes files, and may look a name up), then shows how
    /// things are. One at a time: the page's buttons wait.
    fn search_work(mut self: Pin<&mut Self>, busy: &'static str, work: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let now: Value = serde_json::from_str(&self.rust().search.to_string()).unwrap_or_default();
        if now["busy"].as_str().is_some_and(|b| !b.is_empty()) {
            return;
        }
        if !busy.is_empty() {
            let mut now = now;
            now["busy"] = json!(busy);
            now["problem"] = Value::Null;
            now["tested"] = json!("");
            self.as_mut().set_search_to(&now.to_string());
        }
        let qt = self.qt_thread();
        std::thread::spawn(move || {
            let r = work();
            let status = web_search::status();
            let said = match &r {
                Ok(tested) => search_json(&status, "", None, tested),
                Err(e) => search_json(&status, "", Some((busy, e)), ""),
            };
            let _ = qt.queue(move |o| o.set_search_to(&said));
        });
    }

    fn set_search_to(mut self: Pin<&mut Self>, json: &str) {
        let json = QString::from(json);
        if self.rust().search != json {
            self.as_mut().rust_mut().search = json;
            self.search_changed();
        }
    }

    pub fn engine(&self) -> QString {
        let program = dsh_program();
        let installed = program.exists();
        // the install folder: …/dsh/node_modules/.bin/dsh → …/dsh
        let folder = program.ancestors().nth(3).map(tilde).unwrap_or_default();
        let shell = if llm_panel_engine::platform::WINDOWS { llm_panel_engine::platform::term::user_shell() } else { std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into()) };
        let terminal = system_terminal();
        QString::from(
            &json!({
                "installed": installed,
                "version": if installed { dsh_version(&program) } else { None },
                "folder": folder,
                "shell": shell,
                "terminal": terminal,
            })
            .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use llm_panel_engine::dsh::client::CallError;

    #[test]
    fn rows_carry_every_role_and_problems_read_as_the_spec_says() {
        let s = Settings::from_describe(&json!({}));
        let mut busy = HashSet::new();
        busy.insert("maxDepth".to_string());
        let mut problems = HashMap::new();
        problems.insert("timeoutMs".to_string(), "too long".to_string());
        let rows: Vec<Value> = serde_json::from_str(&rows_json(&s, &busy, &problems)).unwrap();
        assert!(!rows.is_empty());
        for r in &rows {
            for k in ["section", "title", "key", "label", "hint", "kind", "unit", "value", "standard", "min", "max", "served", "busy", "problem"] {
                assert!(r.get(k).is_some(), "{k} missing in {r}");
            }
            assert!(section_named(r["section"].as_str().unwrap()).is_some());
        }
        assert!(rows.iter().any(|r| r["key"] == "maxDepth" && r["busy"] == true));
        assert!(rows.iter().any(|r| r["key"] == "timeoutMs" && r["problem"] == "too long"));
        assert_eq!(problem_of(&SaveError::Refused("no".into())).unwrap(), "The agent refused this: no");
        assert!(problem_of(&SaveError::Failed(CallError { code: "io".into(), message: "gone".into() })).unwrap().starts_with("Not saved: the agent couldn't be reached (gone"));
        assert_eq!(problem_of(&SaveError::Conflict), None);
        assert_eq!(limit(Some(600000.0)), "600000");
        assert_eq!(limit(None), "");
    }
}
