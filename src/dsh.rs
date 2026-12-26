//! DeepSeek Harness (dsh), the coding agent installed in `~/local-llm/dsh`.
//!
//! - **The launcher button** (`App::open_dsh`) starts `dsh web --patch ~/local-llm/dsh-patch.yml`
//!   in a terminal. The patch is rewritten at every launch: the active profile's server and model,
//!   then LocalLM's privacy layer (`dsh/privacy.patch.yml`), so dsh uses the local model and
//!   sends nothing to DeepSeek. The agent's `web_fetch` stays as it was. Only dsh's own settings
//!   are used.
//! - **The Code screen's engine** (`run`, `client`, `procs`, `watch`) runs its own dsh under
//!   `~/local-llm/dsh-code` (`DSH_HOME`), with the same two layers and the terminal tools
//!   (`dsh/terminals.patch.yml`), and lists every process dsh starts for the agent.
use crate::store::{self, ModelProfile};
use std::path::PathBuf;

pub mod address;
pub mod backend;
pub mod client;
pub mod conv;
pub mod env;
pub mod gate;
pub mod home;
pub mod mcp;
pub mod models;
pub mod opened;
pub mod page;
pub mod policy;
pub mod procs;
mod rules;
pub mod run;
pub mod settings;
pub mod typed;
pub mod watch;

/// The variable dsh reads the model server's key from (`apiKeyEnv` in the patch).
pub const API_KEY_ENV: &str = "LLAMACPP_API_KEY";

/// LocalLM's privacy layer, after the model layer: telemetry, feedback, session logs sent to
/// DeepSeek, DeepSeek's account and models, its web search, the Plugins page (installs, update
/// checks, the market), recommendations and downloaded skills off. Every row it names must exist
/// in dsh's web profile (dsh warns about a row it can't find).
pub const PRIVACY_PATCH: &str = include_str!("dsh/privacy.patch.yml");

/// What dsh is started with besides the key: dsh's own telemetry switches (`DSH_TELEMETRY_DISABLED`
/// takes the telemetry row out after every layer, the user's included) and no update notices from
/// npm or pnpm when the plugin manager runs them. The patch alone already turns telemetry off,
/// for terminals that don't pass the environment on.
pub const PRIVACY_ENV: &[(&str, &str)] =
    &[("DSH_TELEMETRY_DISABLED", "1"), ("DSH_TELEMETRY_MODE", "DISABLED"), ("NO_UPDATE_NOTIFIER", "1"), ("npm_config_update_notifier", "false")];

/// The terminal tools (`terminal_open`, `terminal_send`, …), an optional group dsh leaves out by
/// default: the Code screen's dsh has them, so a server the agent starts in a terminal is one of
/// the listed processes.
pub const TERMINALS_PATCH: &str = include_str!("dsh/terminals.patch.yml");

/// What the Code screen's dsh leaves out: dsh's own list of changed files, which ran git in the
/// project at every turn without asking. (The button's dsh keeps it: its own window shows it.)
pub const CODE_PATCH: &str = include_str!("dsh/code.patch.yml");

/// dsh as installed by Setup.
pub fn program() -> PathBuf {
    program_in(&store::root().join("dsh"))
}

/// dsh's program in the folder it's installed in. On Windows its script itself: npm puts only `.cmd`
/// files into `.bin` there, and one of these between LocalLM and dsh would get dsh's Ctrl+C and quote
/// its arguments anew ([`command`]).
pub fn program_in(dir: &std::path::Path) -> PathBuf {
    if crate::platform::WINDOWS { ["node_modules", "@deepseek-ai", "dsh", "lib", "bin.js"].iter().fold(dir.to_path_buf(), |d, p| d.join(p)) } else { dir.join("node_modules/.bin/dsh") }
}

/// What runs dsh's program, with `path` as its `PATH`: itself, or on Windows Node.js with it.
pub fn command(program: &std::path::Path, path: Option<&std::ffi::OsStr>) -> std::process::Command {
    if crate::platform::WINDOWS && program.extension().is_some_and(|e| e == "js") {
        let mut c = crate::platform::command(crate::setup::agent::node_for(path).unwrap_or_else(|| "node.exe".into()));
        c.arg(program);
        return c;
    }
    crate::platform::command(program)
}

/// The Code screen's dsh keeps its data here (its `DSH_HOME`), apart from a standalone dsh's
/// `~/.dsh` and the button's.
pub fn code_home() -> PathBuf {
    store::root().join("dsh-code")
}

/// The patches the Code screen's dsh starts with, in order: the models (the first of `profs` is
/// dsh's default), privacy, what the screen leaves out, the terminals. No key is in them (`models::Key`).
pub fn code_patches(profs: &[&ModelProfile], n_ctx: u64) -> [(&'static str, String); 4] {
    [
        ("llm-panel-model.patch.yml", models::layer(profs, n_ctx, true)),
        ("llm-panel-privacy.patch.yml", PRIVACY_PATCH.to_string()),
        ("llm-panel-code.patch.yml", CODE_PATCH.to_string()),
        ("llm-panel-terminals.patch.yml", TERMINALS_PATCH.to_string()),
    ]
}

/// The key dsh gets: the profile's, or "local" (dsh wants one; a local server ignores it).
pub fn api_key(prof: &ModelProfile) -> String {
    let key = prof.request_key();
    if key.is_empty() { "local".into() } else { key }
}

/// The profile's address (`…/v1` for an OpenAI-compatible one).
pub fn base_url(prof: &ModelProfile) -> String {
    if prof.is_remote {
        prof.address()
    } else {
        format!("http://127.0.0.1:{}/v1", prof.port)
    }
}

/// The launcher button's model layer: the profile's server and model (`n_ctx` tokens of context),
/// made dsh's default model, its key from the environment.
pub fn model_patch(prof: &ModelProfile, n_ctx: u64) -> String {
    models::layer(&[prof], n_ctx, false)
}

/// The whole patch the button writes before each launch: the model layer, then the privacy layer.
pub fn launch_patch(prof: &ModelProfile, n_ctx: u64) -> String {
    format!("{}\n{PRIVACY_PATCH}", model_patch(prof, n_ctx))
}

/// The environment the launcher button's dsh is started with: the key, then `PRIVACY_ENV`. (The Code
/// screen's gets no key: [`code_env`].)
pub fn launch_env(prof: &ModelProfile) -> Vec<(&'static str, String)> {
    let name = prof.company().and_then(|v| v.key_name()).unwrap_or(API_KEY_ENV);
    std::iter::once((name, api_key(prof))).chain(PRIVACY_ENV.iter().map(|(k, v)| (*k, v.to_string()))).collect()
}

/// For every git the agent runs: a bare repository found on the way isn't used. A clone can bring one
/// along as an ordinary folder, and its settings can name programs (`core.fsmonitor`), so a plain
/// `git status` in there would run them, in Plan mode too. One named on purpose (`--git-dir`, `GIT_DIR`),
/// a `.git` folder, worktrees and submodules work as ever.
///
/// This is the variable `git -c` itself uses, and not `GIT_CONFIG_COUNT` with `GIT_CONFIG_KEY_0`: dsh
/// takes every variable with "KEY" in its name from what it starts, and a count without its key makes
/// every git fail. Git reads both, so a `GIT_CONFIG_COUNT` of a command's own counts beside it.
pub const GIT_ENV: (&str, &str) = ("GIT_CONFIG_PARAMETERS", "'safe.bareRepository=explicit'");

/// What the Code screen's dsh is started with besides `env`: `GIT_ENV`, "local" as the key of an
/// endpoint that has none (dsh wants one), a stand-in for the others' keys, then `PRIVACY_ENV`. Never a real key: the terminals the
/// agent opens can see dsh's environment.
pub fn code_env() -> Vec<(&'static str, &'static str)> {
    [(API_KEY_ENV, "local"), (models::NO_KEY_ENV, models::NO_KEY), GIT_ENV].into_iter().chain(PRIVACY_ENV.iter().copied()).collect()
}

/// Quote `s` as a YAML double-quoted scalar.
pub fn yaml_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' || c == '\u{85}' || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The top-level rows of a patch: each `- id:` with the lines under it, trimmed (comments and
    /// blank lines dropped).
    fn rows(patch: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for line in patch.lines() {
            if let Some(id) = line.strip_prefix("- id: ") {
                out.push((id.trim().to_string(), String::new()));
            } else if !line.trim_start().starts_with('#') && !line.trim().is_empty() {
                assert!(line.starts_with("  "), "a line outside any row: {line:?}");
                out.last_mut().expect("a row").1.push_str(&format!("{}\n", line.trim()));
            }
        }
        out
    }

    #[test]
    fn yaml_quoting() {
        assert_eq!(yaml_str("plain"), "\"plain\"");
        assert_eq!(yaml_str(r#"a "b" \c"#), r#""a \"b\" \\c""#);
        assert_eq!(yaml_str("l1\nl2\t\u{1}"), "\"l1\\nl2\\t\\u0001\"");
        assert_eq!(yaml_str("qwen3:32b #x"), "\"qwen3:32b #x\"");
    }

    #[test]
    fn the_patch_names_the_profiles_server_and_model() {
        let local = ModelProfile { name: "Qwen \"4\"".into(), port: 8090, ..Default::default() };
        let p = model_patch(&local, 262144);
        assert!(p.contains("baseURL: \"http://127.0.0.1:8090/v1\"\n"), "{p}");
        assert!(p.contains("displayName: \"LocalLM (Qwen \\\"4\\\")\"\n"), "{p}");
        assert!(p.contains("- id: \"qwen4-unbound\"\n") && p.contains("contextWindow: 262144\n"), "{p}");
        assert!(p.contains("input: [\"text\", \"image\"]\n") && p.contains("reasoning: \"high\"\n") && p.contains("              off: \"none\"\n"), "{p}");
        assert!(p.contains("apiKeyEnv: \"LLAMACPP_API_KEY\"\n") && p.ends_with("    model: \"qwen4-unbound\"\n"), "{p}");
        assert_eq!(api_key(&local), "local");

        let remote = ModelProfile {
            is_remote: true,
            base_url: "http://10.0.0.2:11434/v1/".into(),
            model: "qwen3:32b".into(),
            api_key: " sk-x ".into(),
            ..Default::default()
        };
        let p = model_patch(&remote, 32768);
        assert!(p.contains("baseURL: \"http://10.0.0.2:11434/v1\"\n") && p.contains("- id: \"qwen3:32b\"\n"), "{p}");
        assert!(!p.contains("reasoning"), "{p}");
        assert_eq!(api_key(&remote), "sk-x");
    }

    #[test]
    fn the_agents_git_leaves_a_bare_repository_it_comes_across() {
        assert!(code_env().contains(&GIT_ENV));
        // dsh takes names like these from what it starts; a GIT_CONFIG_COUNT without its key ends every git
        assert!(!["KEY", "PASSWORD", "SECRET", "TOKEN"].iter().any(|w| GIT_ENV.0.contains(w)));
        assert!(code_env().iter().all(|(k, _)| *k != "GIT_CONFIG_COUNT"));
    }

    /// The Code screen's patch: a provider per place, the company's in its own protocol, and no key.
    #[test]
    fn the_code_patch_has_every_model_and_no_key() {
        let local = ModelProfile { id: "a".into(), name: "Local".into(), port: 8090, ..Default::default() };
        let claude = |id: &str, m: &str| ModelProfile { id: id.into(), name: m.into(), is_remote: true, vendor: crate::vendor::Vendor::Anthropic, model: m.into(), api_key: "sk-ant-secret".into(), ..Default::default() };
        let (opus, haiku) = (claude("b", "claude-opus-5-6"), claude("c", "claude-haiku-5-5"));
        let far = ModelProfile { id: "d".into(), name: "Far".into(), is_remote: true, base_url: "http://10.0.0.2/v1".into(), model: "m".into(), api_key: "sk-far-secret".into(), default_ctx: 9000, ..Default::default() };
        let profs = [&local, &opus, &haiku, &far];
        let [(_, p), ..] = code_patches(&profs, 262144);
        assert!(!p.contains("secret") && !format!("{profs:?}").contains("secret"), "{p}");
        assert!(code_env().iter().all(|(_, v)| !v.contains("secret")));
        assert!(p.contains("      llamacpp:\n") && p.contains("      endpoint-d:\n") && p.contains("apiKeyEnv: \"LOCALLM_NO_KEY\"\n") && p.contains("contextWindow: 9000\n"), "{p}");
        assert_eq!(p.matches("      anthropic: ").count(), 1);
        let line = p.lines().find_map(|l| l.strip_prefix("      anthropic: ")).unwrap();
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!((v["api"].as_str(), v["baseURL"].as_str(), v["apiKeyEnv"].as_str()), (Some("anthropic-messages"), Some("https://api.anthropic.com"), Some("LOCALLM_NO_KEY")));
        assert_eq!(v["models"][0]["compat"]["forceAdaptiveThinking"], true);
        assert!(v["models"][0]["reasoningEfforts"].get("off").is_none());
        assert_eq!(v["models"][1], serde_json::json!({"id": "claude-haiku-5-5", "name": "Claude Haiku 5.5", "compat": {"supportsMessageThreads": false}}), "dsh's catalog knows it");
        let r = models::routes(&profs, 262144);
        let k = r[1].key.as_ref().unwrap();
        assert_eq!(k.for_gate(), serde_json::json!({"base": "https://api.anthropic.com", "header": "x-api-key", "value": "sk-ant-secret"}));
        assert_eq!(r[3].key.as_ref().unwrap().for_gate()["value"], "Bearer sk-far-secret");
        assert!(r[0].key.is_none() && !format!("{r:?}").contains("secret"));
        assert_eq!(r.iter().map(|r| r.provider.as_str()).collect::<Vec<_>>(), ["llamacpp", "anthropic", "anthropic", "endpoint-d"]);
        assert_eq!(r.iter().map(|r| r.goes_to.as_deref()).collect::<Vec<_>>(), [None, Some("Anthropic"), Some("Anthropic"), Some("10.0.0.2")]);
        // one endpoint alone keeps the provider it always had
        assert_eq!(models::routes(&[&far], 1)[0].provider, "llamacpp");
    }

    #[test]
    fn the_privacy_layer_turns_off_what_reaches_deepseek_and_keeps_web_fetch() {
        let rows = rows(PRIVACY_PATCH);
        let off = [
            "session-telemetry-otel",
            "desktop-product-telemetry",
            "product-analytics",
            "ui-message-feedback",
            "command-feedback",
            "ui-settings-session-log",
            "deepseek-account",
            "deepseek-auth",
            "llm-deepseek",
            "llm-deepseek-account",
            "ui-settings-account",
            "ui-account-notifications",
            "deepseek-chat-import",
            "web-search-deepseek",
            "web-deepseek-api",
            "ui-plugin-manager",
            "plugin-recommendations",
            "client-ui-plugin-recommendations",
            "creation-recommendations",
            "client-ui-creation-recommendations",
            "upstream-skills",
        ];
        for id in off {
            assert!(rows.iter().any(|(r, body)| r == id && body == "disabled: true\n"), "{id} isn't turned off");
        }
        assert!(rows.iter().any(|(r, body)| r == "session-log-deepseek" && body == "config:\nenabled: false\n"));
        assert_eq!(rows.len(), off.len() + 1, "a row nobody checked: {rows:?}");
        // the agent's way onto the web stays, and so does the plugin manager every preset waits for
        for kept in ["web-fetch-http", "plugin-manager", "tool-plugin-manager", "llm-pi-ai", "agent-default-model"] {
            assert!(rows.iter().all(|(r, _)| r != kept), "{kept} must be left alone");
        }
    }

    /// The Code screen's dsh runs no git of its own; the button's keeps the list its window shows.
    #[test]
    fn the_code_screens_dsh_keeps_no_list_of_changed_files() {
        let prof = ModelProfile { name: "Local".into(), port: 8080, ..Default::default() };
        let off: Vec<(String, String)> = ["workspace-changes", "ui-deliverables"].map(|id| (id.to_string(), "disabled: true\n".to_string())).into();
        assert_eq!(rows(CODE_PATCH), off);
        assert!(code_patches(&[&prof], 1).iter().any(|(n, t)| *n == "llm-panel-code.patch.yml" && t == CODE_PATCH));
        assert!(!launch_patch(&prof, 1).contains("workspace-changes"));
    }

    /// By hand, to run dsh as the button does somewhere else (a network jail):
    /// `LLM_PANEL_DSH_LAUNCH_OUT=<folder> [LLM_PANEL_DSH_LAUNCH_PORT=<model server's port>] cargo
    /// test --release -- --ignored --exact dsh::tests::write_a_launch` writes the patch the button
    /// writes (`dsh-patch.yml`, default profile) and its environment (`dsh-env`, `NAME=value` lines).
    #[test]
    #[ignore]
    fn write_a_launch() {
        let Some(out) = std::env::var_os("LLM_PANEL_DSH_LAUNCH_OUT").map(std::path::PathBuf::from) else { return };
        let port = std::env::var("LLM_PANEL_DSH_LAUNCH_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8080);
        let prof = ModelProfile { name: "Local".into(), port, ..Default::default() };
        std::fs::write(out.join("dsh-patch.yml"), launch_patch(&prof, 262144)).unwrap();
        let env: String = launch_env(&prof).iter().map(|(k, v)| format!("{k}={v}\n")).collect();
        std::fs::write(out.join("dsh-env"), env).unwrap();
    }

    #[test]
    fn a_launch_is_the_model_then_privacy_with_the_switches_in_its_environment() {
        let prof = ModelProfile { name: "Local".into(), port: 8080, ..Default::default() };
        let patch = launch_patch(&prof, 262144);
        assert!(patch.starts_with(&model_patch(&prof, 262144)) && patch.ends_with(PRIVACY_PATCH), "{patch}");
        let ids: Vec<String> = rows(&patch).into_iter().map(|(id, _)| id).collect();
        assert_eq!(&ids[..2], ["llm-pi-ai", "agent-default-model"]);
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "a row named twice: {ids:?}");

        let env = launch_env(&prof);
        assert_eq!(env[0], (API_KEY_ENV, "local".to_string()));
        for (k, v) in [("DSH_TELEMETRY_DISABLED", "1"), ("DSH_TELEMETRY_MODE", "DISABLED"), ("NO_UPDATE_NOTIFIER", "1"), ("npm_config_update_notifier", "false")] {
            assert!(env.contains(&(k, v.to_string())), "{k}={v} missing: {env:?}");
        }
    }
}
