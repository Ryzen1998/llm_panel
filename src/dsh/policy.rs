//! What LLM Panel's gate decides about a dsh tool call before anyone is asked, as on jcode: the
//! four modes, the guard's list of what asks in every mode (`guard::still_asks`), Plan mode's
//! read-only commands (`guard::read_only_command`) and the Always-allow rules. dsh's tools are read
//! in jcode's terms first ([`as_jcode`]): an edit as `edit`, a command line as `bash`.
use crate::agent::{AlwaysRule, ApprovalMode};
use crate::platform;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// The gate's answer before the user is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(String),
    /// Ask the user; with the reason when the session's mode would have let it run.
    Ask(Option<String>),
}

/// The MCP servers dsh was given: by name, whether each is on. LLM Panel's own is [`crate::plan::SERVER`].
pub type Servers = BTreeMap<String, bool>;

/// Tools that read, show the user something, or keep the agent's own lists and helpers: they
/// never ask, in any mode. (Subagents' and goals' calls come through the gate themselves.)
pub const FREE: &[&str] = &[
    "read",
    "read_image",
    "grep",
    "glob",
    "todo_write",
    "job_list",
    "job_output",
    "job_kill",
    "terminal_read",
    "terminal_list",
    "terminal_signal",
    "terminal_close",
    "user_terminal_list",
    "user_terminal_read",
    "list_agents",
    "list_subagent_models",
    "wait_agent",
    "send_message",
    "subagent",
    "subagent_fork",
    "get_goal",
    "create_goal",
    "update_goal",
    "schedule_list",
    "schedule_view",
    "present",
    "skill",
    "ask_user_question",
    "exit_plan_mode",
];

/// Tools that change dsh itself (its plugins, its insides) or act later with nobody watching.
const REFUSED: &[(&str, &str)] = &[
    ("plugin_manager", NO_PLUGINS),
    ("plugin_market", NO_PLUGINS),
    ("cordis_inspect", NO_PLUGINS),
    ("schedule_create", NO_SCHEDULES),
    ("schedule_edit", NO_SCHEDULES),
];

const NO_PLUGINS: &str = "The coding agent's plugins and insides are managed by LLM Panel, so this tool doesn't run. Do the task with your other tools.";
const NO_SCHEDULES: &str = "Scheduled tasks don't run in LLM Panel: nothing runs while the user isn't watching. Do the work now, or tell the user what to run later.";
pub const NOT_OWNED: &str = "LLM Panel only approves tool calls of sessions open on its Code screen.";
const MCP_UNKNOWN: &str = "This MCP tool isn't from a server the user set up in LLM Panel, so it was not run.";
const MCP_OFF: &str = "The user turned this MCP server off in LLM Panel, so its tools don't run.";

// Plan mode's refusals: the model reads them as the tool's error, so they say why and what to do
// instead, and not to try again.
const PLAN_EDIT: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, so no file can be changed yet. Don't retry this or look for another way to change files. Keep exploring with read, grep and glob, ask the user with ask_user_question if something is unclear, and when your plan is ready, call exit_plan_mode with it. Once the user approves it, you can build.";
const PLAN_CMD: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, and this command isn't on its short list of commands that only read. Don't run it again or work around it. Plan mode runs simple commands such as ls, cat, head, tail, wc, grep, rg, find (without -exec or -delete) and git status, log, diff and show, with no redirection into files, no $ or backquotes, and wildcards only in quotes. Use read, grep and glob for the rest, ask the user with ask_user_question if something is unclear, and call exit_plan_mode when your plan is ready.";
const PLAN_CMD_WINDOWS: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, and this command isn't on its short list of commands that only read. Don't run it again or work around it. Plan mode runs simple commands such as dir, type, findstr, where, tree and git status, log, diff and show, and PowerShell's Get-ChildItem, Get-Content and Select-String, with no redirection into files and no % or $ variables. Use read, grep and glob for the rest, ask the user with ask_user_question if something is unclear, and call exit_plan_mode when your plan is ready.";
const PLAN_MCP: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, and it can't tell whether this MCP tool changes anything, so MCP tools don't run while planning. Don't retry it. Say in your plan where you would use it, and call exit_plan_mode when your plan is ready.";
const PLAN_OTHER: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, so this tool doesn't run while planning. Don't retry it. Explore with read, grep, glob and read-only commands, ask the user with ask_user_question if something is unclear, and call exit_plan_mode when your plan is ready.";
/// A sandbox escalation (dsh asks to go wider than the session's sandbox) in Plan mode.
pub const PLAN_ESCALATION: &str = "Blocked: LLM Panel is in Plan mode, which is read-only, so the sandbox stays read-only. Don't retry this. Call exit_plan_mode when your plan is ready.";

/// A dsh tool call in jcode's terms, for the guard and the Always-allow rules: edits as `edit`
/// (with the file as `path`), command lines as `bash` (`command`). Other calls as they are.
pub fn as_jcode(tool: &str, input: &Value) -> (String, Value) {
    match tool {
        "str_replace_editor" => ("edit".into(), input.clone()),
        "pwsh" => ("bash".into(), json!({"command": input["command"]})),
        // a line typed into one of the agent's terminals runs as a command does
        "terminal_send" => ("bash".into(), json!({"command": input["text"]})),
        _ => (tool.into(), input.clone()),
    }
}

/// What the gate does with a call of a session open on the Code screen.
pub struct Call<'a> {
    pub tool: &'a str,
    pub input: &'a Value,
    pub mode: ApprovalMode,
    pub rules: &'a [AlwaysRule],
    /// The session's project, and the folder the call runs in.
    pub project: Option<&'a Path>,
    pub cwd: Option<&'a Path>,
    pub servers: &'a Servers,
}

pub fn verdict(c: &Call) -> Verdict {
    let (tool, input) = as_jcode(c.tool, c.input);
    let (tool, input) = (tool.as_str(), &input);
    let mode = c.mode;
    if FREE.contains(&tool) || (c.tool == "str_replace_editor" && input["command"] == "view") {
        return Verdict::Allow;
    }
    if let Some((_, why)) = REFUSED.iter().find(|(t, _)| *t == tool) {
        return Verdict::Deny((*why).into());
    }
    let covered = || c.rules.iter().any(|r| r.covers(tool, input));
    if let Some(rest) = tool.strip_prefix("mcp__") {
        let server = c.servers.keys().filter(|s| rest.starts_with(&format!("{s}__"))).max_by_key(|s| s.len());
        return match server {
            None => Verdict::Deny(MCP_UNKNOWN.into()),
            // LLM Panel's own: the screenshot shows the agent the user's screen, so Ask asks
            Some(s) if s == crate::plan::SERVER => match mode {
                ApprovalMode::Ask if !covered() => Verdict::Ask(None),
                _ => Verdict::Allow,
            },
            Some(s) if !c.servers[s] => Verdict::Deny(MCP_OFF.into()),
            Some(_) => match mode {
                ApprovalMode::Plan => Verdict::Deny(PLAN_MCP.into()),
                ApprovalMode::Ask if covered() => Verdict::Allow,
                ApprovalMode::Ask => Verdict::Ask(None),
                ApprovalMode::Review | ApprovalMode::Turbo => Verdict::Allow,
            },
        };
    }
    let edit = crate::agent::EDIT_TOOLS.contains(&tool);
    if mode == ApprovalMode::Plan {
        return match tool {
            "bash" if crate::guard::read_only_command(input, c.project, c.cwd) => Verdict::Allow,
            "bash" => Verdict::Deny(if platform::WINDOWS { PLAN_CMD_WINDOWS } else { PLAN_CMD }.into()),
            _ if edit => Verdict::Deny(PLAN_EDIT.into()),
            _ => Verdict::Deny(PLAN_OTHER.into()),
        };
    }
    if edit || tool == "bash" {
        let why = crate::guard::still_asks(tool, input, c.project, c.cwd);
        return match mode {
            // "Always allow" for edits covers the project: an edit outside it, or in LLM Panel's own
            // folder, asks with the reason, so with no Always allow
            ApprovalMode::Ask => match why.filter(|_| edit) {
                Some(why) => Verdict::Ask(Some(why)),
                None if covered() => Verdict::Allow,
                None => Verdict::Ask(None),
            },
            _ => why.map_or(Verdict::Allow, |w| Verdict::Ask(Some(w))),
        };
    }
    match (tool, mode) {
        // the network and the agent's own terminals: as the mode says
        ("web_fetch" | "web_search" | "terminal_open", ApprovalMode::Ask) => Verdict::Ask(None),
        ("web_fetch" | "web_search" | "terminal_open", _) => Verdict::Allow,
        // a JavaScript script that runs inside the coding agent, where LLM Panel can't see it
        ("workflow", ApprovalMode::Ask) => Verdict::Ask(None),
        ("workflow", _) => Verdict::Ask(Some("it runs a JavaScript workflow script inside the coding agent".into())),
        // a tool LLM Panel doesn't know
        (_, ApprovalMode::Ask) => Verdict::Ask(None),
        _ => Verdict::Ask(Some("it isn't one of the coding agent's own file or command tools".into())),
    }
}

/// The rule "Always allow" adds for a dsh call; `None` if it can only be allowed once.
pub fn rule_for(tool: &str, input: &Value) -> Option<AlwaysRule> {
    let (t, i) = as_jcode(tool, input);
    AlwaysRule::for_call(&t, &i)
}

/// A rule lets a dsh call run without asking.
pub fn covers(rules: &[AlwaysRule], tool: &str, input: &Value) -> bool {
    let (t, i) = as_jcode(tool, input);
    rules.iter().any(|r| r.covers(&t, &i))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_hold_for_dshs_tools() {
        let dir = std::env::temp_dir().join(format!("lp-policy-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let proj = dir.as_path();
        let mut servers = Servers::new();
        servers.insert("files".into(), true);
        servers.insert("off".into(), false);
        servers.insert(crate::plan::SERVER.into(), true);
        let v = |tool: &str, input: Value, mode: ApprovalMode, rules: &[AlwaysRule]| {
            verdict(&Call { tool, input: &input, mode, rules, project: Some(proj), cwd: Some(proj), servers: &servers })
        };
        use ApprovalMode::*;
        let inside = json!({"file_path": proj.join("src/a.rs").to_string_lossy()});
        let outside = json!({"file_path": "/etc/hosts", "content": "x"});
        // reading never asks
        for m in ApprovalMode::ALL {
            assert_eq!(v("read", json!({"file_path": "/etc/passwd"}), m, &[]), Verdict::Allow);
            assert_eq!(v("str_replace_editor", json!({"command": "view", "path": "/x"}), m, &[]), Verdict::Allow);
            assert!(matches!(v("plugin_manager", json!({}), m, &[]), Verdict::Deny(_)));
            assert!(matches!(v("schedule_create", json!({}), m, &[]), Verdict::Deny(_)));
            assert!(matches!(v("mcp__nobody__x", json!({}), m, &[]), Verdict::Deny(_)));
            assert!(matches!(v("mcp__off__x", json!({}), m, &[]), Verdict::Deny(_)));
        }
        // Ask: edits and commands ask; Always allow covers edits inside the project only
        assert_eq!(v("edit", inside.clone(), Ask, &[]), Verdict::Ask(None));
        assert_eq!(v("edit", inside.clone(), Ask, &[AlwaysRule::Edits]), Verdict::Allow);
        assert_eq!(v("str_replace_editor", json!({"command": "str_replace", "path": proj.join("src/a.rs").to_string_lossy()}), Ask, &[AlwaysRule::Edits]), Verdict::Allow);
        assert!(matches!(v("write", outside.clone(), Ask, &[AlwaysRule::Edits]), Verdict::Ask(Some(_))));
        let cmd = AlwaysRule::Command { command: "cargo test".into() };
        assert_eq!(v("bash", json!({"command": "cargo test"}), Ask, std::slice::from_ref(&cmd)), Verdict::Allow);
        assert_eq!(v("terminal_send", json!({"sessionId": "t1", "text": "cargo test"}), Ask, std::slice::from_ref(&cmd)), Verdict::Allow);
        assert_eq!(v("bash", json!({"command": "cargo build"}), Ask, std::slice::from_ref(&cmd)), Verdict::Ask(None));
        assert_eq!(v("web_fetch", json!({"url": "https://x"}), Ask, &[]), Verdict::Ask(None));
        assert_eq!(v("mcp__files__write", json!({}), Ask, &[]), Verdict::Ask(None));
        assert_eq!(v("mcp__llm_panel__screenshot", json!({}), Ask, &[]), Verdict::Ask(None));
        // Review and Turbo: run, but the guard's list still asks
        for m in [Review, Turbo] {
            assert_eq!(v("edit", inside.clone(), m, &[]), Verdict::Allow);
            assert_eq!(v("bash", json!({"command": "ls"}), m, &[]), Verdict::Allow);
            assert!(matches!(v("write", outside.clone(), m, &[]), Verdict::Ask(Some(_))));
            assert!(matches!(v("bash", json!({"command": "sudo ls"}), m, &[]), Verdict::Ask(Some(_))));
            assert!(matches!(v("terminal_send", json!({"text": "git push"}), m, &[]), Verdict::Ask(Some(_))));
            assert!(matches!(v("pwsh", json!({"command": "sudo ls"}), m, &[]), Verdict::Ask(Some(_))));
            assert_eq!(v("mcp__files__write", json!({}), m, &[]), Verdict::Allow);
            assert_eq!(v("mcp__llm_panel__screenshot", json!({}), m, &[]), Verdict::Allow);
            assert!(matches!(v("workflow", json!({}), m, &[]), Verdict::Ask(Some(_))));
            assert!(matches!(v("something_new", json!({}), m, &[]), Verdict::Ask(Some(_))));
        }
        // Plan: read-only commands only, never a card
        assert_eq!(v("bash", json!({"command": "git status"}), Plan, &[]), Verdict::Allow);
        assert!(matches!(v("bash", json!({"command": "touch x"}), Plan, &[]), Verdict::Deny(w) if w.contains("exit_plan_mode")));
        assert!(matches!(v("edit", inside.clone(), Plan, &[AlwaysRule::Edits]), Verdict::Deny(w) if w.contains("no file can be changed")));
        assert!(matches!(v("terminal_open", json!({"type": "shell"}), Plan, &[]), Verdict::Deny(_)));
        assert!(matches!(v("mcp__files__read", json!({}), Plan, &[]), Verdict::Deny(_)));
        assert_eq!(v("mcp__llm_panel__screenshot", json!({}), Plan, &[]), Verdict::Allow);
        assert_eq!(v("todo_write", json!({"todos": []}), Plan, &[]), Verdict::Allow);
        // the rules dsh's calls make
        assert_eq!(rule_for("str_replace_editor", &json!({"command": "create", "path": "a"})), Some(AlwaysRule::Edits));
        assert_eq!(rule_for("terminal_send", &json!({"text": "make"})), Some(AlwaysRule::Command { command: "make".into() }));
        assert_eq!(rule_for("web_fetch", &json!({"url": "x"})), None);
        assert!(covers(&[AlwaysRule::Edits], "apply_patch", &json!({"input": "*** Begin Patch"})));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
