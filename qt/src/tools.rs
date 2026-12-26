//! Tools: the programs the sidebar's Tools menu opens in a terminal, wired to the model in
//! use: OpenCode, DeepSeek Harness (with its privacy layer, `dsh.rs`)
//! and Aider in a project's folder, and Hermes Agent's own screen in the home folder. And what the
//! quit prompt names and "Quit and stop them" stops.
//!
//! Under test a tool never opens: the session's launcher is [`stand_in`], which says what would
//! run and starts a stand-in that quitting can stop by its process group, and that goes by itself
//! when the window does (`fake_server::stand_in_tool`).
use llm_panel_engine::platform::{self, Sig};
use llm_panel_engine::store::{self, ModelProfile};
use llm_panel_engine::{apps, dsh, programs, setup};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// A tool of the Tools menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Hermes,
    OpenCode,
    Dsh,
    Aider,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Hermes, Tool::OpenCode, Tool::Dsh, Tool::Aider];

    pub fn key(self) -> &'static str {
        match self {
            Tool::Hermes => "hermes",
            Tool::OpenCode => "opencode",
            Tool::Dsh => "dsh",
            Tool::Aider => "aider",
        }
    }

    pub fn from_key(key: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.key() == key)
    }

    /// Its name in the menu and in what quitting lists.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Hermes => "Hermes TUI",
            Tool::OpenCode => "OpenCode",
            Tool::Dsh => "DeepSeek Harness",
            Tool::Aider => "Aider",
        }
    }

    /// It opens in a project's folder (Hermes Agent's screen: in the home folder).
    pub fn per_project(self) -> bool {
        self != Tool::Hermes
    }

    /// It is offered here: Hermes Agent only on Linux.
    pub fn offered(self) -> bool {
        self != Tool::Hermes || cfg!(target_os = "linux")
    }

    /// Its program, if it is installed.
    pub fn program(self) -> Option<PathBuf> {
        match self {
            Tool::Hermes => apps::hermes_installed().then(apps::hermes_bin),
            Tool::OpenCode => setup::opencode_bin(),
            Tool::Dsh => Some(dsh::program()).filter(|p| p.is_file()),
            Tool::Aider => Some(home().join(".local/bin").join(programs::file_name("aider"))).filter(|p| p.is_file()),
        }
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

/// What a tool runs: its terminal's title, its folder, the program, its arguments and what it adds
/// to the environment (the API key among them, which is never logged).
#[derive(Debug)]
pub struct Launch {
    pub tool: Tool,
    pub title: String,
    pub dir: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// What went wrong on the way without stopping it (OpenCode's config not merged).
    pub warning: Option<String>,
}

impl Launch {
    /// The name the quit prompt lists it by: "OpenCode — panel-rs", "Hermes TUI".
    pub fn label(&self) -> String {
        if self.tool.per_project() { self.title.clone() } else { self.tool.name().to_string() }
    }
}

/// The model's address for a tool: the remote profile's, or the local server's.
pub fn base_url(prof: &ModelProfile) -> String {
    if prof.company() == Some(llm_panel_engine::vendor::Vendor::Anthropic) {
        // its OpenAI-style endpoint, for the tools that speak only that
        format!("{}/v1", prof.address())
    } else if prof.is_remote { prof.address().trim_end_matches('/').to_string() } else { format!("http://127.0.0.1:{}/v1", prof.port) }
}

fn key_or(prof: &ModelProfile, none: &str) -> String {
    let k = prof.request_key();
    if k.is_empty() { none.to_string() } else { k }
}

/// What `tool` runs in `dir` for the model of `prof` with an `n_ctx`-token context. Writes the
/// files it reads first: OpenCode's config (merged into the user's), DeepSeek
/// Harness's patch (the model, then the privacy layer: rewritten at every launch), and Aider's
/// model metadata.
pub fn plan(tool: Tool, dir: &str, prof: &ModelProfile, n_ctx: u64) -> Result<Launch, String> {
    let program = tool.program().ok_or_else(|| format!("{} isn't installed", tool.name()))?;
    let folder = Path::new(dir).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let title = if tool.per_project() { format!("{} — {folder}", tool.name()) } else { "Hermes Agent".to_string() };
    let model_id = prof.api_model_id().to_string();
    let mut warning = None;
    let (args, env): (Vec<String>, Vec<(String, String)>) = match tool {
        Tool::Hermes => {
            // it asks the address in its own settings, which may be another server: never Glimmer's key
            if prof.is_glimmer() {
                warning = Some("Hermes uses the model in its own settings, not Glimmer".into());
            }
            (vec![], vec![("OPENAI_API_KEY".into(), "local".into())])
        }
        Tool::OpenCode => {
            let key = key_or(prof, "local");
            if let Err(e) = setup::merge_opencode(setup::opencode_provider(prof), &base_url(prof), &key, &model_id, &prof.name, n_ctx) {
                warning = Some(e);
            }
            // (OpenCode's own default stays; Glimmer is named for this start)
            let args = if prof.is_glimmer() { vec!["--model".into(), format!("glimmer/{model_id}")] } else { vec![] };
            (args, vec![("OPENAI_API_KEY".into(), key)])
        }
        Tool::Dsh => {
            let patch = store::root().join("dsh-patch.yml");
            store::write_atomic(&patch, dsh::launch_patch(prof, n_ctx).as_bytes()).map_err(|e| format!("Couldn't write {}: {e}", patch.display()))?;
            let env = dsh::launch_env(prof).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            (vec!["web".into(), "--patch".into(), patch.to_string_lossy().into_owned()], env)
        }
        Tool::Aider => {
            let meta = store::root().join("aider-model.json");
            let key_name = format!("openai/{model_id}");
            let meta_json = json!({key_name.clone(): {"max_tokens": n_ctx, "max_input_tokens": n_ctx, "max_output_tokens": 32768,
                "input_cost_per_token": 0, "output_cost_per_token": 0, "litellm_provider": "openai", "mode": "chat"}});
            store::write_atomic(&meta, meta_json.to_string().as_bytes()).map_err(|e| format!("Couldn't write {}: {e}", meta.display()))?;
            let meta = meta.to_string_lossy().into_owned();
            let base = base_url(prof);
            let args = [
                "--model",
                &key_name,
                "--openai-api-base",
                &base,
                "--edit-format",
                "diff",
                "--model-metadata-file",
                &meta,
                "--analytics-disable",
                "--no-show-model-warnings",
                "--no-check-update",
            ];
            (args.map(String::from).to_vec(), vec![("OPENAI_API_KEY".into(), key_or(prof, "none"))])
        }
    };
    // (on Windows dsh's program is a script: Node.js runs it)
    let (program, args) = if platform::WINDOWS && tool == Tool::Dsh {
        let node = setup::agent::node_for(std::env::var_os("PATH").as_deref()).ok_or("Node.js isn't here any more: Settings › Setup wizard gets it")?;
        (node, std::iter::once(program.to_string_lossy().into_owned()).chain(args).collect())
    } else {
        (program, args)
    };
    Ok(Launch { tool, title, dir: dir.to_string(), program, args, env, warning })
}

/// Opens a tool: a function, so tests open stand-ins.
pub type Launcher = fn(&Launch) -> Result<Child, String>;

/// Opens the launch in the terminal app that is installed (`platform::desktop`).
pub fn open_in_terminal(l: &Launch) -> Result<Child, String> {
    let args: Vec<&str> = l.args.iter().map(String::as_str).collect();
    let env: Vec<(&str, &str)> = l.env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    platform::desktop::launch_in_terminal(&l.dir, &l.title, &l.program, &args, &env)
}

/// Under test: says what would open (the environment by its names only), and starts this program
/// as a stand-in in a process group of its own, as a terminal is started.
pub fn stand_in(l: &Launch) -> Result<Child, String> {
    let names: Vec<&str> = l.env.iter().map(|(k, _)| k.as_str()).collect();
    println!(
        "tool: would open \"{}\" in {}: {} {} (with {})",
        l.title,
        crate::app::tilde(Path::new(&l.dir)),
        crate::app::tilde(&l.program),
        l.args.join(" "),
        names.join(", ")
    );
    let exe = std::env::current_exe().map_err(|e| format!("Couldn't start the stand-in: {e}"))?;
    let mut c = Command::new(exe);
    c.env("LLM_PANEL_QT_TOOL", &l.title).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    platform::proc::spawn_group(&mut c).map_err(|e| format!("Couldn't start the stand-in: {e}"))
}

/// What quitting would leave running: the local model
/// (`local_model`, its profile's name, when it runs), the coding agents the panel launched (found by
/// what they run), and the tools this window opened that are still
/// open. `own_only` (under test): only what this window started, found by nothing else.
pub fn running(local_model: Option<&str>, opened: &mut Vec<(String, Child)>, own_only: bool) -> Vec<String> {
    opened.retain_mut(|(_, c)| matches!(c.try_wait(), Ok(None)));
    let mut items = Vec::new();
    if let Some(name) = local_model {
        items.push(format!("Local model ({name})"));
    }
    if !own_only {
        let n = apps::dsh_pids().len();
        if n > 0 {
            items.push(format!("DeepSeek Harness ({n} running)"));
        }
        let n = apps::aider_pids().len();
        if n > 0 {
            items.push(format!("Aider ({n} running)"));
        }
    }
    for (label, _) in opened.iter() {
        // (the coding agents are counted above, by what they run)
        if own_only || !(label.starts_with("DeepSeek Harness") || label.starts_with("Aider")) {
            items.push(label.clone());
        }
    }
    items
}

/// Stops what [`running`] names but the model (the core stops that): the coding agents the panel launched, and the tools this window opened (their process groups: the terminal and what it runs). `own_only` (under test):
/// only the tools this window opened.
pub fn stop_all(opened: &mut Vec<(String, Child)>, own_only: bool) {
    if !own_only {
        for pid in apps::dsh_pids() {
            platform::proc::signal(pid, Sig::Term);
        }
        for pid in apps::aider_pids() {
            platform::proc::signal(pid, Sig::Int);
        }
    }
    for (_, child) in opened.drain(..) {
        platform::proc::signal_group(child.id() as i32, Sig::Term);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home of its own: the plans write into it.
    fn with_home(name: &str, body: impl FnOnce(&Path)) {
        let home = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/qt-test/tools").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        body(&home);
        let _ = std::fs::remove_dir_all(&home);
    }

    fn stub(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "#!/bin/sh\nexit 1\n").unwrap();
    }

    #[test]
    fn each_tool_runs_for_the_model_in_use() {
        // (HOME is read by the engine: this test's process runs alone, in a home of its own)
        if std::env::var_os("LLM_PANEL_QT_TOOLS_CHILD").is_none() {
            let (ok, o, e) = crate::child_test::run(Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tools::tests::each_tool_runs_for_the_model_in_use", "--nocapture", "--test-threads=1"])
                .env("LLM_PANEL_QT_TOOLS_CHILD", "1"));
            assert!(ok && o.contains("1 passed"), "failed in its child process:\n{o}\n{e}");
            return;
        }
        with_home("plans", |home| {
            // (and a PATH with nothing on it: an OpenCode installed for real isn't found)
            std::fs::create_dir_all(home.join("empty")).unwrap();
            let path = std::env::var_os("PATH").unwrap_or_default();
            // SAFETY: this process runs this one test, on one thread
            unsafe {
                std::env::set_var("HOME", home);
                std::env::set_var("PATH", home.join("empty"));
            }
            let local = ModelProfile { name: "Scripted model".into(), port: 18081, ..Default::default() };
            let remote = ModelProfile {
                name: "Remote API".into(),
                is_remote: true,
                base_url: "http://127.0.0.1:11434/v1/".into(),
                model: "qwen3:latest".into(),
                api_key: "sk-test".into(),
                ..Default::default()
            };
            let project = home.join("proj");
            std::fs::create_dir_all(&project).unwrap();
            let dir = project.to_string_lossy().into_owned();
            // nothing installed: refused
            for t in Tool::ALL {
                let e = plan(t, &dir, &local, 65536).unwrap_err();
                assert_eq!(e, format!("{} isn't installed", t.name()));
            }
            stub(&home.join(".local/bin/hermes"));
            stub(&home.join(".local/bin/opencode"));
            stub(&dsh::program());
            stub(&home.join(".local/bin").join(programs::file_name("aider")));

            let h = plan(Tool::Hermes, &home.to_string_lossy(), &local, 65536).unwrap();
            assert_eq!((h.title.as_str(), h.label()), ("Hermes Agent", "Hermes TUI".to_string()));
            assert_eq!(h.env, [("OPENAI_API_KEY".to_string(), "local".to_string())]);

            let o = plan(Tool::OpenCode, &dir, &remote, 65536).unwrap();
            assert_eq!(o.title, "OpenCode — proj");
            assert_eq!(o.warning, None);
            assert_eq!(o.env, [("OPENAI_API_KEY".to_string(), "sk-test".to_string())]);
            let cfg = std::fs::read_to_string(home.join(".config/opencode/opencode.json")).unwrap();
            assert!(cfg.contains("http://127.0.0.1:11434/v1\"") && cfg.contains("qwen3:latest"), "{cfg}");

            // Glimmer: an entry of its own, named for this start; its key only in the environment
            let work = home.join("local-llm").join(llm_panel_engine::glimmer::FOLDER).join(".work/tabby");
            std::fs::create_dir_all(&work).unwrap();
            std::fs::write(work.join("api_tokens.yml"), r#"{"api_key":"g-secret","admin_key":"g-admin"}"#).unwrap();
            let glimmer = llm_panel_engine::glimmer::profile();
            let o = plan(Tool::OpenCode, &dir, &glimmer, 262_144).unwrap();
            assert_eq!(o.args, ["--model", "glimmer/honkware-uncensored-sc"]);
            assert_eq!(o.env, [("OPENAI_API_KEY".to_string(), "g-secret".to_string())]);
            let cfg = std::fs::read_to_string(home.join(".config/opencode/opencode.json")).unwrap();
            assert!(cfg.contains("127.0.0.1:8099/v1\"") && cfg.contains("127.0.0.1:11434/v1\"") && !cfg.contains("g-secret"), "both, and no key: {cfg}");
            let h = plan(Tool::Hermes, &dir, &glimmer, 262_144).unwrap();
            assert_eq!(h.env, [("OPENAI_API_KEY".to_string(), "local".to_string())]);
            assert!(h.warning.is_some());
            let a = plan(Tool::Aider, &dir, &glimmer, 262_144).unwrap();
            assert!(!a.args.iter().any(|x| x.contains("g-secret")) && a.env[0].1 == "g-secret");

            if platform::WINDOWS {
                // (Node.js runs dsh there: the computer's own)
                // SAFETY: as above
                unsafe { std::env::set_var("PATH", &path) };
            }
            let mut d = plan(Tool::Dsh, &dir, &local, 65536).unwrap();
            if platform::WINDOWS {
                assert_eq!(d.args.remove(0), dsh::program().to_string_lossy());
            }
            let patch = home.join("local-llm").join("dsh-patch.yml");
            assert_eq!(d.args, ["web", "--patch", &patch.to_string_lossy()]);
            assert_eq!(std::fs::read_to_string(&patch).unwrap(), dsh::launch_patch(&local, 65536), "the model, then the privacy layer");
            let want: Vec<(String, String)> = dsh::launch_env(&local).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            assert_eq!(d.env, want);

            let a = plan(Tool::Aider, &dir, &local, 32768).unwrap();
            let meta = home.join("local-llm/aider-model.json");
            let id = local.api_model_id().to_string();
            assert_eq!(&a.args[..4], ["--model", &format!("openai/{id}"), "--openai-api-base", "http://127.0.0.1:18081/v1"]);
            assert!(a.args.windows(2).any(|w| w[0] == "--model-metadata-file" && w[1] == meta.to_string_lossy()));
            let m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&meta).unwrap()).unwrap();
            assert_eq!(m[format!("openai/{id}")]["max_input_tokens"], 32768);
            assert_eq!(a.env, [("OPENAI_API_KEY".to_string(), "none".to_string())]);
        });
    }

    #[test]
    fn quitting_lists_and_stops_only_what_this_window_opened_under_test() {
        let mut opened = Vec::new();
        let mut c = Command::new("sleep");
        c.arg("30");
        opened.push(("OpenCode — proj".to_string(), platform::proc::spawn_group(&mut c).unwrap()));
        assert_eq!(running(Some("Scripted model"), &mut opened, true), ["Local model (Scripted model)", "OpenCode — proj"]);
        let pid = opened[0].1.id() as i32;
        stop_all(&mut opened, true);
        assert!(opened.is_empty());
        // (dropped unwaited, it stays a zombie of this process: ended all the same)
        let ended = || !platform::proc::running(pid);
        let t0 = std::time::Instant::now();
        while !ended() {
            assert!(t0.elapsed() < std::time::Duration::from_secs(5), "the tool's group got the signal");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(running(None, &mut opened, true), Vec::<String>::new());
    }

    /// This app never starts a Hermes dashboard (LLM Panel did): one that runs is somebody
    /// else's, so quitting neither names nor stops it.
    #[cfg(unix)]
    #[test]
    fn a_hermes_dashboard_isnt_this_apps_to_stop() {
        use std::os::unix::process::CommandExt;
        // what a dashboard looks like, waiting on a pipe
        let mut c = Command::new("sh").arg0("hermes").args(["-c", "read x; exit 0", "dashboard"]).stdin(Stdio::piped()).spawn().unwrap();
        let t0 = std::time::Instant::now();
        while !apps::hermes_dashboard_pids().contains(&(c.id() as i32)) {
            assert!(t0.elapsed() < std::time::Duration::from_secs(5), "the stand-in looks like a dashboard");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let named = running(None, &mut Vec::new(), false);
        c.kill().unwrap();
        c.wait().unwrap();
        assert!(!named.iter().any(|n| n.contains("Hermes")), "{named:?}");
    }
}
