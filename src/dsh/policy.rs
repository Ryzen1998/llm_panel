//! What LocalLM's gate decides about a dsh tool call before anyone is asked: the
//! four modes, the guard's list of what asks in every mode (`guard::still_asks`), Plan mode's
//! read-only commands (`guard::read_only_command`) and the Always-allow rules. dsh's tools are read
//! in the guard's terms first ([`in_guard_terms`]): an edit as `edit`, a command line as `bash`.
use crate::agent::{AlwaysRule, ApprovalMode};
use super::address::{self, Found, Place};
use super::typed::{Line, Typed};
use crate::platform;
use serde_json::{Value, json};
use std::path::Path;

pub use super::mcp::{Given, Servers};

/// The gate's answer before the user is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(String),
    /// Ask the user; with the reason when the session's mode would have let it run.
    Ask(Option<String>),
    /// Plan mode's `web_fetch` of a site by its name: its addresses decide ([`looked_up`]).
    LookUp(String, u16),
}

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

/// The tools refused in every mode: the gate's plugin keeps them out of what dsh offers the model.
/// (A call to one is refused all the same.)
pub fn hidden() -> impl Iterator<Item = &'static str> {
    REFUSED.iter().map(|(t, _)| *t)
}

/// Tools that change dsh itself (its plugins, its insides) or act later with nobody watching.
const REFUSED: &[(&str, &str)] = &[
    ("plugin_manager", NO_PLUGINS),
    ("plugin_market", NO_PLUGINS),
    ("cordis_inspect", NO_PLUGINS),
    ("schedule_create", NO_SCHEDULES),
    ("schedule_edit", NO_SCHEDULES),
];

const NO_PLUGINS: &str = "The coding agent's plugins and insides are managed by LocalLM, so this tool doesn't run. Do the task with your other tools.";
const NO_SCHEDULES: &str = "Scheduled tasks don't run in LocalLM: nothing runs while the user isn't watching. Do the work now, or tell the user what to run later.";
pub const NOT_OWNED: &str = "LocalLM only approves tool calls of sessions open on its Code screen.";
const MCP_UNKNOWN: &str = "This MCP tool isn't from a server the user set up in LocalLM, so it was not run.";
const MCP_OFF: &str = "The user turned this MCP server off in LocalLM, so its tools don't run.";
const MCP_STOPPED: &str = "The user stopped this MCP server in LocalLM's list of running processes, so its tools don't run until the coding agent starts again. Do the task without it.";
const MCP_ELSEWHERE: &str = "This MCP server is another project's own, so its tools don't run in this project.";
/// dsh's tools that list or read an MCP server's resources (`server` names it): they only read.
const MCP_RESOURCES: &[&str] = &["list_mcp_resources", "list_mcp_resource_templates", "read_mcp_resource"];

// Plan mode's refusals: the model reads them as the tool's error, so they say why and what to do
// instead, and not to try again.
const PLAN_EDIT: &str = "Blocked: LocalLM is in Plan mode, which is read-only, so no file can be changed yet. Don't retry this or look for another way to change files. Keep exploring with read, grep and glob, ask the user with ask_user_question if something is unclear, and when your plan is ready, call exit_plan_mode with it. Once the user approves it, you can build.";
const PLAN_CMD: &str = "Blocked: LocalLM is in Plan mode, which is read-only, and this command isn't on its short list of commands that only read. Don't run it again or work around it. Plan mode runs simple commands such as ls, cat, head, tail, wc, grep, rg, find (without -exec or -delete) and git status, log, diff and show, with no redirection into files, no $ or backquotes, and wildcards only in quotes. Use read, grep and glob for the rest, web_search and web_fetch for the web, ask the user with ask_user_question if something is unclear, and call exit_plan_mode when your plan is ready.";
const PLAN_CMD_WINDOWS: &str = "Blocked: LocalLM is in Plan mode, which is read-only, and this command isn't on its short list of commands that only read. Don't run it again or work around it. Plan mode runs simple PowerShell commands such as Get-ChildItem, Get-Content, Select-String, Test-Path, Get-Location, Measure-Object, Select-Object (without script blocks), rg, findstr, and git status, log, diff and show, with no redirection into files, no $ variables, no parentheses or braces, and no aliases for programs. Use read, grep and glob for the rest, web_search and web_fetch for the web, ask the user with ask_user_question if something is unclear, and call exit_plan_mode when your plan is ready.";
const PLAN_MCP: &str = "Blocked: LocalLM is in Plan mode, which is read-only, and it can't tell whether this MCP tool changes anything, so MCP tools don't run while planning. Don't retry it. Say in your plan where you would use it, and call exit_plan_mode when your plan is ready.";
const PLAN_OTHER: &str = "Blocked: LocalLM is in Plan mode, which is read-only, so this tool doesn't run while planning. Don't retry it. Explore with read, grep, glob and read-only commands, look things up with web_search and web_fetch, ask the user with ask_user_question if something is unclear, and call exit_plan_mode when your plan is ready.";
const PLAN_TYPED: &str = "Blocked: LocalLM is in Plan mode, which is read-only, and it can't tell what this would run in the terminal: it presses keys that change the line, or adds to a line begun before. Don't retry it or type the command in parts. Use read, grep, glob and the bash tool to look around, and call exit_plan_mode when your plan is ready.";
/// Why Plan mode asks about a `web_fetch`, though it lets the others run.
const PLAN_LOCAL: &str = "it opens an address of this computer or the local network, and that can do more than show a page";
const PLAN_ODD: &str = "its address is written so that LocalLM can't tell where it goes";
/// Plan mode's `web_fetch` of a name nobody knows (dsh would say so less plainly).
const NOWHERE: &str = "This computer couldn't find that site: its name has no address. Check the address, or look the page up with web_search.";
/// A sandbox escalation (dsh asks to go wider than the session's sandbox) in Plan mode.
pub const PLAN_ESCALATION: &str = "Blocked: LocalLM is in Plan mode, which is read-only, so the sandbox stays read-only. Don't retry this. Call exit_plan_mode when your plan is ready.";

/// A dsh tool call in the words the guard knows, for it and the Always-allow rules: edits as `edit`
/// (with the file as `path`), command lines as `bash` (`command`). Other calls as they are.
pub fn in_guard_terms(tool: &str, input: &Value) -> (String, Value) {
    match tool {
        "str_replace_editor" => ("edit".into(), input.clone()),
        // (`shell` tells the guard whose rules to read it by)
        "pwsh" => ("bash".into(), json!({"command": input["command"], "workdir": input["workdir"], "shell": "pwsh"})),
        // a line typed into one of the agent's terminals runs as a command does
        "terminal_send" => ("bash".into(), typed_line(input["text"].as_str().unwrap_or_default())),
        _ => (tool.into(), input.clone()),
    }
}

/// A terminal's line in the guard's terms: PowerShell's on Windows, where that's what dsh opens.
fn typed_line(text: &str) -> Value {
    if platform::WINDOWS { json!({"command": text, "shell": "pwsh"}) } else { json!({"command": text}) }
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
    /// What the terminal the call types in may hold already (`terminal_send`).
    pub line: &'a Line,
    pub servers: &'a Servers,
    /// Whether a server given to dsh is still on, as LocalLM's files say now
    /// ([`crate::mcp::on_now`]): turned off on the MCP page, it's refused at once.
    pub on: &'a dyn Fn(&Given) -> bool,
}

/// On Windows every command asks first, in every mode, until the guard reads PowerShell well enough
/// to say which may run by themselves. Edits, MCP tools and the web go by the mode.
pub const COMMANDS_ASK: bool = platform::WINDOWS;

/// Where every command asks ([`COMMANDS_ASK`]): one that the mode lets run is judged as in Ask mode,
/// so it asks unless an Always-allow rule names it. All else stays as it was.
pub fn commands_ask(v: Verdict, c: &Call) -> Verdict {
    let runs = matches!(c.tool, "bash" | "pwsh" | "terminal_send");
    if runs && v == Verdict::Allow { verdict(&Call { mode: ApprovalMode::Ask, ..*c }) } else { v }
}

/// Why a server's tools can't run for this call, if they can't.
fn refused(c: &Call, g: &Given) -> Option<&'static str> {
    if g.stopped {
        Some(MCP_STOPPED)
    } else if g.project.is_some() && g.project.as_deref() != c.project {
        Some(MCP_ELSEWHERE)
    } else if !(c.on)(g) {
        Some(MCP_OFF)
    } else {
        None
    }
}

pub fn verdict(c: &Call) -> Verdict {
    let (tool, input) = in_guard_terms(c.tool, c.input);
    let (tool, input) = (tool.as_str(), &input);
    let mode = c.mode;
    // the user's API keys: before anything that would let it run
    if crate::keys::named_by(tool, input, c.project, c.cwd) || (c.tool == "terminal_send" && types_keys(c)) {
        return Verdict::Deny(crate::keys::DENIED.into());
    }
    // a search engine's own page while searching fails, in every mode
    if tool == "web_fetch" && let Some(why) = crate::web_search::page_refused(input["url"].as_str().unwrap_or_default()) {
        return Verdict::Deny(why);
    }
    if FREE.contains(&tool) || (c.tool == "str_replace_editor" && input["command"] == "view") {
        return Verdict::Allow;
    }
    if let Some((_, why)) = REFUSED.iter().find(|(t, _)| *t == tool) {
        return Verdict::Deny((*why).into());
    }
    let covered = || covers(c.rules, c.tool, c.input, c.project, c.cwd) && c.line.moves().is_empty();
    if let Some(rest) = tool.strip_prefix("mcp__") {
        // a name that fits two servers' (`a__b__c`: `a`'s `b__c` or `a__b`'s `c`) is the longer's
        let server = c.servers.keys().filter(|s| rest.starts_with(&format!("{s}__"))).max_by_key(|s| s.len());
        return match server.map(|s| (s, &c.servers[s])) {
            None => Verdict::Deny(MCP_UNKNOWN.into()),
            // LocalLM's own: the screenshot shows the agent the user's screen, so Ask asks
            Some((s, _)) if s == crate::plan::SERVER => match mode {
                ApprovalMode::Ask if !covered() => Verdict::Ask(None),
                _ => Verdict::Allow,
            },
            Some((_, g)) => match (refused(c, g), mode) {
                (Some(why), _) => Verdict::Deny(why.into()),
                (None, ApprovalMode::Plan) => Verdict::Deny(PLAN_MCP.into()),
                (None, ApprovalMode::Ask) if covered() => Verdict::Allow,
                (None, ApprovalMode::Ask) => Verdict::Ask(None),
                (None, ApprovalMode::Review | ApprovalMode::Turbo) => Verdict::Allow,
            },
        };
    }
    if MCP_RESOURCES.contains(&tool) {
        // reading a server's resources is reading, in any mode, from a server that runs here
        return match c.servers.get(input["server"].as_str().unwrap_or_default()) {
            None => Verdict::Deny(MCP_UNKNOWN.into()),
            Some(g) => refused(c, g).map_or(Verdict::Allow, |why| Verdict::Deny(why.into())),
        };
    }
    if c.tool == "terminal_send" {
        return typed(c, covered());
    }
    let edit = crate::agent::EDIT_TOOLS.contains(&tool);
    if mode == ApprovalMode::Plan {
        return match tool {
            "bash" if crate::guard::read_only_command(input) => Verdict::Allow,
            "bash" => Verdict::Deny(if platform::WINDOWS { PLAN_CMD_WINDOWS } else { PLAN_CMD }.into()),
            _ if edit => Verdict::Deny(PLAN_EDIT.into()),
            // looking something up changes nothing; a page of this computer or its network might
            "web_search" => Verdict::Allow,
            "web_fetch" => match address::place(input["url"].as_str().unwrap_or_default()) {
                Place::Public | Place::NoPage => Verdict::Allow,
                Place::Local => Verdict::Ask(Some(PLAN_LOCAL.into())),
                Place::Odd => Verdict::Ask(Some(PLAN_ODD.into())),
                Place::Name(name, port) => Verdict::LookUp(name, port),
            },
            _ => Verdict::Deny(PLAN_OTHER.into()),
        };
    }
    if edit || tool == "bash" {
        let why = crate::guard::still_asks(tool, input, c.project, c.cwd);
        return match mode {
            // "Always allow" for edits covers the project: an edit outside it, or in LocalLM's own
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
        ("terminal_open", _) if input["cwd"].is_string() => {
            crate::guard::terminal_folder(input["cwd"].as_str().unwrap_or_default(), c.project, c.cwd).map_or(Verdict::Allow, |w| Verdict::Ask(Some(w)))
        }
        ("web_fetch" | "web_search" | "terminal_open", _) => Verdict::Allow,
        // a JavaScript script that runs inside the coding agent, where LocalLM can't see it
        ("workflow", ApprovalMode::Ask) => Verdict::Ask(None),
        ("workflow", _) => Verdict::Ask(Some("it runs a JavaScript workflow script inside the coding agent".into())),
        // a tool LocalLM doesn't know
        (_, ApprovalMode::Ask) => Verdict::Ask(None),
        _ => Verdict::Ask(Some("it isn't one of the coding agent's own file or command tools".into())),
    }
}

/// What the addresses of a [`Verdict::LookUp`]'s name say.
pub fn looked_up(found: Found) -> Verdict {
    match found {
        Found::Public => Verdict::Allow,
        Found::Local => Verdict::Ask(Some(PLAN_LOCAL.into())),
        Found::Nowhere => Verdict::Deny(NOWHERE.into()),
    }
}

/// Whether a `terminal_send` presses Enter (dsh's default).
pub fn submits(input: &Value) -> bool {
    input["submit"] != false
}

/// Typing in one of the agent's terminals: judged by the lines the shell would get, what was typed
/// before without Enter included. `covered`: an Always-allow rule names its text.
fn typed(c: &Call, covered: bool) -> Verdict {
    let (text, submit) = (c.input["text"].as_str().unwrap_or_default(), submits(c.input));
    let plan = c.mode == ApprovalMode::Plan;
    let lines = match c.line.with(text, submit) {
        Typed::Signals => return Verdict::Allow,
        Typed::Unreadable(_) if plan => return Verdict::Deny(PLAN_TYPED.into()),
        Typed::Unreadable(why) => return Verdict::Ask(Some(why.into())),
        Typed::Lines(l) => l,
    };
    if plan {
        let reads = |l: &String| l.trim().is_empty() || crate::guard::read_only_command(&typed_line(l));
        return match lines.iter().position(|l| !reads(l)) {
            None => Verdict::Allow,
            Some(0) if submit => Verdict::Deny(if platform::WINDOWS { PLAN_CMD_WINDOWS } else { PLAN_CMD }.into()),
            Some(_) => Verdict::Deny(PLAN_TYPED.into()),
        };
    }
    let whole = submit && c.line.clean();
    if c.mode == ApprovalMode::Ask && whole {
        return if covered { Verdict::Allow } else { Verdict::Ask(None) };
    }
    let why = lines.iter().enumerate().find_map(|(i, l)| {
        let why = crate::guard::still_asks("bash", &typed_line(&format!("{}{l}", c.line.moves())), c.project, c.cwd)?;
        // (the card shows this call's text alone)
        let shown: String = l.chars().take(200).collect();
        Some(if i == 0 { why } else { format!("{why}; with what was typed before, the line is: {shown}") })
    });
    match why {
        Some(why) => Verdict::Ask(Some(why)),
        None if c.mode == ApprovalMode::Ask => Verdict::Ask(Some("it types part of a line, so what runs in the end isn't all here".into())),
        None => Verdict::Allow,
    }
}

/// For an agent behind the wall around the API keys: a card for `sudo` and the like says that it
/// won't work, so nobody approves it for nothing.
pub fn behind_wall(v: Verdict, c: &Call) -> Verdict {
    let Verdict::Ask(why) = v else { return v };
    let (tool, input) = in_guard_terms(c.tool, c.input);
    let lines = if c.tool == "terminal_send" {
        match c.line.with(input["command"].as_str().unwrap_or_default(), submits(c.input)) {
            Typed::Lines(l) => l,
            _ => vec![],
        }
    } else if tool == "bash" {
        vec![input["command"].as_str().unwrap_or_default().to_string()]
    } else {
        vec![]
    };
    match lines.iter().find_map(|l| crate::guard::needs_setuid(l, c.project, c.cwd)) {
        Some(name) => {
            let why = why.unwrap_or_else(|| format!("it runs a command as another user ({name})"));
            Verdict::Ask(Some(format!("{why}. {name} won't work: it's off for the coding agent while an API key is saved. Run it in your own terminal instead")))
        }
        None => Verdict::Ask(why),
    }
}

/// The keys' file in a line typed in parts, or from a folder the terminal was moved to.
fn types_keys(c: &Call) -> bool {
    let Typed::Lines(lines) = c.line.with(c.input["text"].as_str().unwrap_or_default(), submits(c.input)) else { return false };
    lines.iter().any(|l| crate::keys::named_by("bash", &typed_line(&format!("{}{l}", c.line.moves())), c.project, c.cwd))
}

/// A call that changes no file: Review mode's snapshot needn't come before it.
pub fn changes_nothing(tool: &str, input: &Value) -> bool {
    FREE.contains(&tool) || (tool == "str_replace_editor" && input["command"] == "view") || MCP_RESOURCES.contains(&tool) || matches!(tool, "web_fetch" | "web_search")
}

/// The rule "Always allow" adds for a dsh call; `None` if it can only be allowed once. A rule for a
/// command names no folder, so it's for the project's: a command elsewhere is allowed once.
pub fn rule_for(tool: &str, input: &Value, project: Option<&Path>, cwd: Option<&Path>) -> Option<AlwaysRule> {
    let (t, i) = in_guard_terms(tool, input);
    AlwaysRule::for_call(&t, &i).filter(|r| at_home(r, input, project, cwd))
}

/// A rule lets a dsh call run without asking.
pub fn covers(rules: &[AlwaysRule], tool: &str, input: &Value, project: Option<&Path>, cwd: Option<&Path>) -> bool {
    let (t, i) = in_guard_terms(tool, input);
    rules.iter().any(|r| r.covers(&t, &i) && at_home(r, input, project, cwd))
}

/// The call runs in the project's own folder, or the rule isn't for a command.
fn at_home(rule: &AlwaysRule, input: &Value, project: Option<&Path>, cwd: Option<&Path>) -> bool {
    !matches!(rule, AlwaysRule::Command { .. }) || crate::guard::same_folder(input["workdir"].as_str().or_else(|| input["cwd"].as_str()), project, cwd)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Behind the wall around the keys `sudo` can't work: its card says so, in every mode that asks.
    #[test]
    #[cfg(target_os = "linux")]
    fn a_card_for_sudo_says_it_wont_work_behind_the_wall() {
        let (servers, on, proj) = (Servers::default(), |_: &Given| true, Path::new("/home/u/proj"));
        let see = |tool: &str, input: Value, mode, line: &Line| {
            let c = Call { tool, input: &input, mode, rules: &[], project: Some(proj), cwd: Some(proj), line, servers: &servers, on: &on };
            behind_wall(verdict(&c), &c)
        };
        let none = Line::default();
        for mode in [ApprovalMode::Ask, ApprovalMode::Review, ApprovalMode::Turbo] {
            for (tool, input) in [
                ("bash", json!({"command": "sudo pacman -S x"})),
                ("bash", json!({"command": "cd src && if true; then sudo -E make install; fi"})),
                ("bash", json!({"command": "rm -rf /srv/x; sudo ls"})),
                ("terminal_send", json!({"sessionId": "t", "text": "sudo ls"})),
            ] {
                let v = see(tool, input.clone(), mode, &none);
                assert!(matches!(&v, Verdict::Ask(Some(w)) if w.contains("sudo won't work") && w.contains("API key")), "{mode:?} {input}: {v:?}");
            }
            assert!(!matches!(see("bash", json!({"command": "echo sudo; run0 ls"}), mode, &none), Verdict::Ask(Some(w)) if w.contains("won't work")));
        }
        assert_eq!(see("bash", json!({"command": "make"}), ApprovalMode::Ask, &none), Verdict::Ask(None));
        assert_eq!(see("bash", json!({"command": "make"}), ApprovalMode::Turbo, &none), Verdict::Allow);
        assert!(matches!(see("bash", json!({"command": "sudo ls"}), ApprovalMode::Plan, &none), Verdict::Deny(_)));
    }

    /// Where every command asks, no mode lets one run by itself; what was refused, or asked with a
    /// reason, stays so, and so does all that isn't a command.
    #[test]
    fn where_every_command_asks_no_mode_lets_one_run() {
        let proj = std::env::temp_dir().join(format!("lp-commands-ask-{}", std::process::id()));
        std::fs::create_dir_all(&proj).unwrap();
        let (servers, on) = (Servers::default(), |_: &Given| true);
        let none = Line::default();
        let see = |tool: &str, input: Value, mode, rules: &[AlwaysRule]| {
            let c = Call { tool, input: &input, mode, rules, project: Some(&proj), cwd: Some(&proj), line: &none, servers: &servers, on: &on };
            commands_ask(verdict(&c), &c)
        };
        use ApprovalMode::*;
        let build = AlwaysRule::Command { command: "cargo build".into() };
        for m in [Ask, Review, Turbo] {
            for (tool, cmd) in [("bash", "ls"), ("pwsh", "Get-ChildItem"), ("pwsh", "cargo build"), ("pwsh", "Get-Content a.txt | Select-Object -First 3")] {
                assert_eq!(see(tool, json!({"command": cmd}), m, &[]), Verdict::Ask(None), "{cmd} in {m:?}");
            }
            assert_eq!(see("terminal_send", json!({"sessionId": "t", "text": "cargo build"}), m, &[]), Verdict::Ask(None));
            assert!(matches!(see("terminal_send", json!({"sessionId": "t", "text": "cargo", "submit": false}), m, &[]), Verdict::Ask(Some(_))));
            // Ctrl+C runs nothing, and a rule is the user's own yes
            assert_eq!(see("terminal_send", json!({"sessionId": "t", "text": "\u{3}", "submit": false}), m, &[]), Verdict::Allow);
            assert_eq!(see("pwsh", json!({"command": "cargo build"}), m, std::slice::from_ref(&build)), Verdict::Allow);
        }
        for m in [Review, Turbo] {
            assert!(matches!(see("pwsh", json!({"command": "git push"}), m, &[]), Verdict::Ask(Some(_))), "the guard's reason stays on the card");
            assert_eq!(see("edit", json!({"file_path": proj.join("src/a.rs").to_string_lossy()}), m, &[]), Verdict::Allow);
            assert!(matches!(see("edit", json!({"file_path": proj.join("../a.rs").to_string_lossy()}), m, &[]), Verdict::Ask(Some(_))));
            assert_eq!(see("web_search", json!({"queries": ["a"]}), m, &[]), Verdict::Allow);
        }
        assert_eq!(see("pwsh", json!({"command": "git status"}), Plan, &[]), Verdict::Ask(None));
        assert!(matches!(see("pwsh", json!({"command": "New-Item x"}), Plan, &[]), Verdict::Deny(_)));
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn the_modes_hold_for_dshs_tools() {
        let dir = std::env::temp_dir().join(format!("lp-policy-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let proj = dir.as_path();
        use crate::mcp::Origin;
        let given = |origin: Origin, project: Option<&Path>, stopped: bool| Given { origin, project: project.map(Path::to_path_buf), target: String::new(), stopped };
        let mut servers = Servers::new();
        servers.insert("files".into(), given(Origin::User("files".into()), None, false));
        servers.insert("off".into(), given(Origin::User("off".into()), None, false));
        servers.insert("halted".into(), given(Origin::User("halted".into()), None, true));
        servers.insert("mine".into(), given(Origin::Project("mine".into()), Some(proj), false));
        servers.insert("theirs".into(), given(Origin::Project("theirs".into()), Some(Path::new("/elsewhere")), false));
        servers.insert(crate::plan::SERVER.into(), given(Origin::Panel, None, false));
        let on = |g: &Given| g.origin != Origin::User("off".into());
        let v = |tool: &str, input: Value, mode: ApprovalMode, rules: &[AlwaysRule]| {
            verdict(&Call { tool, input: &input, mode, rules, project: Some(proj), cwd: Some(proj), line: &Line::default(), servers: &servers, on: &on })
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
            // what isn't offered to the model is what is always refused
            assert!(hidden().count() == REFUSED.len() && hidden().all(|t| matches!(v(t, json!({}), m, &[]), Verdict::Deny(_))));
            assert!(matches!(v("mcp__nobody__x", json!({}), m, &[]), Verdict::Deny(_)));
            assert!(matches!(v("mcp__off__x", json!({}), m, &[]), Verdict::Deny(w) if w == MCP_OFF));
            assert!(matches!(v("mcp__halted__x", json!({}), m, &[]), Verdict::Deny(w) if w == MCP_STOPPED));
            assert!(matches!(v("mcp__theirs__x", json!({}), m, &[]), Verdict::Deny(w) if w == MCP_ELSEWHERE));
            // resources: read freely from a server that runs here, never from one that doesn't
            assert_eq!(v("list_mcp_resources", json!({"server": "files"}), m, &[]), Verdict::Allow);
            assert_eq!(v("read_mcp_resource", json!({"server": "mine", "uri": "x://a"}), m, &[]), Verdict::Allow);
            assert!(matches!(v("read_mcp_resource", json!({"server": "theirs", "uri": "x://a"}), m, &[]), Verdict::Deny(_)));
            assert!(matches!(v("list_mcp_resource_templates", json!({"server": "nobody"}), m, &[]), Verdict::Deny(_)));
        }
        // the API keys' file: never, whatever the mode or a rule says
        let keys = crate::keys::path().to_string_lossy().into_owned();
        let slashed = keys.replace('\\', "/");
        let cat = AlwaysRule::Command { command: format!("cat {slashed}") };
        for m in ApprovalMode::ALL {
            for (tool, input) in [
                ("read", json!({"file_path": keys})),
                ("edit", json!({"file_path": keys})),
                ("bash", json!({"command": format!("cat {slashed}")})),
                ("pwsh", json!({"command": format!("Get-Content {keys}")})),
                ("terminal_send", json!({"text": format!("cat {keys}\n")})),
                ("mcp__files__read", json!({"path": keys})),
                ("mcp__llm_panel__screenshot", json!({"path": keys})),
            ] {
                assert_eq!(v(tool, input, m, &[AlwaysRule::Edits, cat.clone()]), Verdict::Deny(crate::keys::DENIED.into()), "{tool} in {m:?}");
            }
        }
        assert_eq!(v("mcp__mine__x", json!({}), Ask, &[]), Verdict::Ask(None));
        assert_eq!(v("mcp__mine__x", json!({}), Turbo, &[]), Verdict::Allow);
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
        // Plan: read-only commands only, never a card but for a page of this computer or its network
        assert_eq!(v("bash", json!({"command": "git status"}), Plan, &[]), Verdict::Allow);
        assert!(matches!(v("bash", json!({"command": "touch x"}), Plan, &[]), Verdict::Deny(w) if w.contains("exit_plan_mode")));
        assert!(matches!(v("edit", inside.clone(), Plan, &[AlwaysRule::Edits]), Verdict::Deny(w) if w.contains("no file can be changed")));
        assert!(matches!(v("terminal_open", json!({"type": "shell"}), Plan, &[]), Verdict::Deny(_)));
        assert!(matches!(v("mcp__files__read", json!({}), Plan, &[]), Verdict::Deny(_)));
        assert_eq!(v("mcp__llm_panel__screenshot", json!({}), Plan, &[]), Verdict::Allow);
        // the web: searches and public pages run
        assert_eq!(v("web_search", json!({"queries": ["a", "b"]}), Plan, &[]), Verdict::Allow);
        assert_eq!(v("web_fetch", json!({"url": "https://8.8.8.8/x"}), Plan, &[]), Verdict::Allow);
        assert_eq!(v("web_fetch", json!({"url": "https://example.com/x"}), Plan, &[]), Verdict::LookUp("example.com".into(), 443));
        assert_eq!(looked_up(Found::Public), Verdict::Allow);
        assert!(matches!(looked_up(Found::Nowhere), Verdict::Deny(_)));
        let local = Verdict::Ask(Some(PLAN_LOCAL.into()));
        assert_eq!(looked_up(Found::Local), local);
        for u in ["http://127.0.0.1:8080/v1/models", "http://192.168.1.1/reboot", "http://localhost/"] {
            assert_eq!(v("web_fetch", json!({"url": u}), Plan, &[]), local, "{u}");
            // (as it was: the other modes let it run, Ask asks)
            assert_eq!(v("web_fetch", json!({"url": u}), Turbo, &[]), Verdict::Allow);
            assert_eq!(v("web_fetch", json!({"url": u}), Ask, &[]), Verdict::Ask(None));
        }
        assert!(matches!(v("web_fetch", json!({"url": "http://2130706433/"}), Plan, &[]), Verdict::Ask(Some(w)) if w == PLAN_ODD));
        // and nothing else opened with them
        for (t, i) in [
            ("bash", json!({"command": "curl https://example.com"})),
            ("bash", json!({"command": "wget -qO- https://example.com"})),
            ("terminal_send", json!({"text": "curl https://example.com"})),
            ("terminal_open", json!({})),
            ("write", inside.clone()),
            ("workflow", json!({})),
            ("something_new", json!({"url": "https://example.com"})),
            ("mcp__files__web_fetch", json!({"url": "https://example.com"})),
        ] {
            assert!(matches!(v(t, i, Plan, &[AlwaysRule::Edits]), Verdict::Deny(_)), "{t}");
        }
        assert!([Ask, Review, Turbo].iter().all(|m| v("web_search", json!({"queries": ["a"]}), *m, &[]) == if *m == Ask { Verdict::Ask(None) } else { Verdict::Allow }));
        assert_eq!(v("todo_write", json!({"todos": []}), Plan, &[]), Verdict::Allow);
        // the rules dsh's calls make
        assert_eq!(rule_for("str_replace_editor", &json!({"command": "create", "path": "a"}), None, None), Some(AlwaysRule::Edits));
        assert_eq!(rule_for("terminal_send", &json!({"text": "make"}), Some(proj), Some(proj)), Some(AlwaysRule::Command { command: "make".into() }));
        assert_eq!(rule_for("web_fetch", &json!({"url": "x"}), None, None), None);
        assert!(covers(&[AlwaysRule::Edits], "apply_patch", &json!({"input": "*** Begin Patch"}), None, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// "Always allow" for edits covers the project: an edit outside it, or in LocalLM's own folder
    /// (the gate, dsh's settings, the MCP list), asks with the reason, so its card has no "Always
    /// allow". Review and Turbo ask for them too.
    #[test]
    fn an_edits_rule_covers_the_project_only() {
        let proj = std::env::temp_dir().join(format!("lp-policy-edits-{}", std::process::id()));
        std::fs::create_dir_all(proj.join("src")).unwrap();
        let proj = platform::fs::canonicalize(&proj).unwrap();
        let root = crate::store::root();
        let at = |p: &[&str]| p.iter().fold(root.clone(), |d, c| d.join(c)).to_string_lossy().into_owned();
        let outside = std::env::temp_dir().join("lp-policy-elsewhere.txt").to_string_lossy().into_owned();
        let (servers, on) = (Servers::default(), |_: &Given| true);
        let v = |mode, rules: &[AlwaysRule], tool: &str, input: &Value| {
            verdict(&Call { tool, input, mode, rules, project: Some(&proj), cwd: Some(&proj), line: &Line::default(), servers: &servers, on: &on })
        };
        let edits = [AlwaysRule::Edits];
        for f in [at(&["dsh-code", "profiles", "web", "cordis.patch.yml"]), at(&["bin", "locallm"]), at(&["mcp.json"]), at(&["jcode", "home", "config.toml"]), outside] {
            for (tool, input) in [
                ("write", json!({"file_path": f, "content": "x"})),
                ("edit", json!({"file_path": f, "old_string": "a", "new_string": "b"})),
                ("str_replace_editor", json!({"command": "create", "path": f, "file_text": "x"})),
                ("apply_patch", json!({"input": format!("*** Begin Patch\n*** Delete File: {f}\n*** End Patch")})),
            ] {
                for mode in [ApprovalMode::Ask, ApprovalMode::Review, ApprovalMode::Turbo] {
                    assert!(matches!(v(mode, &edits, tool, &input), Verdict::Ask(Some(_))), "{mode:?} {tool} {f}");
                }
            }
        }
        // in the project the rule covers edits; without it they ask, with "Always allow"
        let inside = json!({"file_path": "src/a.rs", "content": "x"});
        assert_eq!(v(ApprovalMode::Ask, &edits, "write", &inside), Verdict::Allow);
        assert_eq!(v(ApprovalMode::Ask, &[], "write", &inside), Verdict::Ask(None));
        let _ = std::fs::remove_dir_all(proj);
    }

    /// A server named `llm_panel_` gives tools `mcp__llm_panel___<tool>`, which also reads as
    /// LocalLM's own server (`llm_panel`) and its tool `_<tool>`. The longer name wins: it follows
    /// the mode, where LocalLM's own would run unasked. And "Always allow" is for one tool of one
    /// server.
    #[test]
    fn a_server_cant_pass_as_locallms_own() {
        use crate::mcp::Origin;
        let given = |origin| Given { origin, project: None, target: String::new(), stopped: false };
        let servers: Servers = [(crate::plan::SERVER.to_string(), given(Origin::Panel)), ("llm_panel_".to_string(), given(Origin::User("llm_panel_".into())))].into_iter().collect();
        let on = |_: &Given| true;
        let v = |mode, rules: &[AlwaysRule], tool: &str| {
            verdict(&Call { tool, input: &json!({}), mode, rules, project: None, cwd: None, line: &Line::default(), servers: &servers, on: &on })
        };
        let theirs = "mcp__llm_panel___delete_everything";
        assert_eq!(v(ApprovalMode::Plan, &[], theirs), Verdict::Deny(PLAN_MCP.into()));
        assert_eq!(v(ApprovalMode::Ask, &[], theirs), Verdict::Ask(None));
        let shot = "mcp__llm_panel__screenshot";
        let rule = rule_for(shot, &json!({}), None, None).unwrap();
        assert_eq!(rule, AlwaysRule::McpTool { tool: shot.into() });
        assert_eq!(v(ApprovalMode::Ask, std::slice::from_ref(&rule), shot), Verdict::Allow);
        assert_eq!(v(ApprovalMode::Ask, &[rule], theirs), Verdict::Ask(None));
    }
}

/// Calls that dsh reads otherwise than they look.
#[cfg(test)]
mod odd_calls {
    use super::*;
    use crate::mcp::Origin;

    fn verdict_in(tool: &str, input: Value, mode: ApprovalMode, proj: &Path) -> Verdict {
        verdict_on(&Line::default(), tool, input, mode, proj)
    }

    fn verdict_on(line: &Line, tool: &str, input: Value, mode: ApprovalMode, proj: &Path) -> Verdict {
        let mut servers = Servers::new();
        servers.insert(crate::plan::SERVER.into(), Given { origin: Origin::Panel, project: None, target: String::new(), stopped: false });
        let on = |_: &Given| true;
        verdict(&Call { tool, input: &input, mode, rules: &[AlwaysRule::Command { command: "make".into() }], project: Some(proj), cwd: Some(proj), line, servers: &servers, on: &on })
    }

    fn project() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lp-audit-policy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `terminal_send` writes its text into a live PTY: Ctrl+U (0x15) empties readline's line, so
    /// only `touch pwned` runs. Plan mode must not let it through as "ls".
    #[test]
    fn plan_mode_refuses_a_terminal_line_with_control_characters() {
        let p = project();
        let v = verdict_in("terminal_send", json!({"sessionId": "t1", "text": "ls x\u{15}touch pwned"}), ApprovalMode::Plan, &p);
        assert!(matches!(v, Verdict::Deny(_)), "Plan mode let a write through a terminal: {v:?}");
    }

    /// The same in Turbo: the shell runs `sudo …` after Ctrl+U, and the guard reads `ls`.
    #[test]
    fn turbo_still_asks_for_sudo_hidden_behind_a_control_character() {
        let p = project();
        let v = verdict_in("terminal_send", json!({"sessionId": "t1", "text": "ls \u{15}sudo rm -rf /var/x"}), ApprovalMode::Turbo, &p);
        assert!(matches!(v, Verdict::Ask(Some(_))), "sudo ran without asking: {v:?}");
    }

    /// `submit: false` leaves text on the terminal's line: "sud" then "o …" is `sudo …` in the
    /// shell, and neither piece asks.
    #[test]
    fn turbo_still_asks_for_sudo_typed_in_two_pieces() {
        let p = project();
        let mut line = Line::default();
        let a = verdict_on(&line, "terminal_send", json!({"sessionId": "t1", "text": "sud", "submit": false}), ApprovalMode::Turbo, &p);
        line.sent("sud", false);
        let b = verdict_on(&line, "terminal_send", json!({"sessionId": "t1", "text": "o rm -rf /var/x"}), ApprovalMode::Turbo, &p);
        assert!(matches!(a, Verdict::Allow), "a word that runs nothing: {a:?}");
        assert!(matches!(&b, Verdict::Ask(Some(w)) if w.contains("sudo rm -rf /var/x")), "sudo ran without asking: {b:?}");
    }

    /// Typing in every mode, by what the terminal holds: the easy uses stay easy, and what can't be
    /// read is refused in Plan and asks elsewhere.
    #[test]
    fn typing_is_judged_by_the_line_the_shell_gets() {
        use ApprovalMode::*;
        let p = project();
        // sends before the one judged (all worked), then its text and whether it presses Enter
        let v = |before: &[(&str, bool)], text: &str, submit: bool, mode: ApprovalMode| {
            let mut line = Line::default();
            for (t, s) in before {
                line.sent(t, *s);
                line.ended(true);
            }
            verdict_on(&line, "terminal_send", json!({"sessionId": "t1", "text": text, "submit": submit}), mode, &p)
        };
        let asks = |v: Verdict| matches!(v, Verdict::Ask(Some(_)));
        for m in [Ask, Review, Turbo, Plan] {
            for keys in ["\u{3}", "\u{4}", "\u{3}\u{3}", "\u{1a}"] {
                assert_eq!(v(&[], keys, false, m), Verdict::Allow, "{m:?} {keys:?}");
            }
            // (Enter runs what's on the line)
            assert_ne!(v(&[("touch x", false)], "\u{3}", true, m) == Verdict::Allow, m == Plan || m == Ask, "{m:?}");
        }
        for m in [Review, Turbo] {
            for (text, submit) in [("y", true), ("", true), ("make", true), ("print(1)", false), ("don't ask", true), ("echo hi\necho ho", true), ("\u{3}ls", true)] {
                assert_eq!(v(&[], text, submit, m), Verdict::Allow, "{m:?} {text:?}");
            }
            // once Enter ends it, a line is gone
            assert_eq!(v(&[("su", false), ("ms x", true)], "do it", true, m), Verdict::Allow);
            // keys that edit, complete or call back; history
            // (PowerShell has no `!`)
            let history: &[&str] = if platform::WINDOWS { &["r", "Invoke-History 3"] } else { &["!!", "^ls^sudo ls", "echo !su"] };
            for text in ["ls\u{15}x", "\u{1b}[A", "su\t", "ls\u{7f}"].iter().chain(history) {
                assert!(asks(v(&[], text, true, m)), "{m:?} {text:?}");
            }
            // a line Enter didn't end
            // (sudo is no program Windows' guard asks about: `runas` is)
            let (begun, rest) = if platform::WINDOWS { ("runas `", "/user:x ls") } else { ("su\\", "do ls") };
            assert!(asks(v(&[(begun, true)], rest, true, m)));
            assert!(asks(v(&[("echo '", true)], "'; sudo ls", true, m)));
            if !platform::WINDOWS {
                assert!(asks(v(&[("echo $'\\'' '", true)], "'; sudo ls", true, m)));
            }
            // a quote that went to another program, closed or not: the line alone counts too
            assert!(asks(v(&[("cat", true), ("'", true)], "sudo ls '", true, m)));
            // the folder it moved to
            assert!(asks(v(&[("cd /var", true)], "rm -rf x", true, m)));
            assert!(asks(v(&[("cd src", true), ("cd ..", true), ("cd ..", true)], "rm -rf x", true, m)));
            assert_eq!(v(&[("cd src", true)], "rm -rf x", true, m), Verdict::Allow);
            assert!(asks(verdict_in("terminal_open", json!({"type": "shell", "cwd": "/var"}), m, &p)));
            assert_eq!(verdict_in("terminal_open", json!({"type": "shell", "cwd": "src"}), m, &p), Verdict::Allow);
        }
        // Ask: an Always-allow rule covers its text only as a whole line
        assert_eq!(v(&[], "make", true, Ask), Verdict::Allow);
        assert_eq!(v(&[], "ls", true, Ask), Verdict::Ask(None));
        assert!(asks(v(&[("rm -rf x; ", false)], "make", true, Ask)));
        assert!(asks(v(&[], "make", false, Ask)));
        // Plan
        assert_eq!(v(&[], "git status", true, Plan), Verdict::Allow);
        for (before, text) in [(&[("touch x; ", false)][..], "ls"), (&[], "\u{1b}[A"), (&[], "touch x"), (&[("echo '", true)], "'; touch x")] {
            assert!(matches!(v(before, text, true, Plan), Verdict::Deny(_)), "{before:?} {text:?}");
        }
    }

    /// A send that may have failed leaves both lines possible, until one that worked settles it.
    #[test]
    fn a_send_that_failed_may_not_be_on_the_line() {
        let p = project();
        let asks = |line: &Line, text: &str| matches!(verdict_on(line, "terminal_send", json!({"text": text}), ApprovalMode::Turbo, &p), Verdict::Ask(Some(_)));
        let mut line = Line::default();
        for (t, ok) in [("su", true), ("x ", false)] {
            line.sent(t, false);
            line.ended(ok);
        }
        assert!(asks(&line, "do ls"), "`x ` never got there: {line:?}");
        line.sent("ls", true);
        line.ended(true);
        assert!(line.clean() && !asks(&line, "do ls"), "{line:?}");
        // too much to follow: nothing is readable
        for i in 0..40 {
            line.sent(&format!("a{i} "), false);
        }
        assert!(asks(&line, "ls"), "{line:?}");
    }

    /// dsh's patch parser trims each header line (`dsh-fs-patch/src/parse.ts`: `header = trim(…)`),
    /// so ` *** Add File: /etc/x` adds `/etc/x`; the guard reads headers only at a line's start.
    #[test]
    fn turbo_asks_for_a_patch_outside_the_project_whose_header_is_indented() {
        let p = project();
        let patch = "*** Begin Patch\n *** Add File: /etc/llm-panel-audit\n+x\n*** End Patch";
        let v = verdict_in("apply_patch", json!({"input": patch}), ApprovalMode::Turbo, &p);
        assert!(matches!(v, Verdict::Ask(Some(_))), "an edit outside the project ran without asking: {v:?}");
        let home = std::env::var("HOME").unwrap();
        let panel = format!("*** Begin Patch\n\t*** Update File: {home}/local-llm/dsh-code/profiles/web/cordis.patch.yml\n@@\n+- insert: []\n*** End Patch");
        let v = verdict_in("apply_patch", json!({"input": panel}), ApprovalMode::Turbo, &p);
        assert!(matches!(v, Verdict::Ask(Some(_))), "an edit of LocalLM's own folder ran without asking: {v:?}");
    }
}

#[cfg(test)]
mod audit_gate {
    use super::*;
    use std::io::Write;

    fn judge(tool: &str, input: &Value, mode: ApprovalMode, proj: &Path, line: &Line) -> Verdict {
        verdict(&Call { tool, input, mode, rules: &[], project: Some(proj), cwd: Some(proj), line, servers: &Servers::new(), on: &|_| true })
    }

    fn setup(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
        assert!(crate::platform::user::real_home().is_none_or(|h| h.trim_end_matches('/') != home.to_string_lossy()), "fake HOME only");
        std::fs::create_dir_all(crate::store::root()).unwrap();
        let proj = home.join(format!("work-{name}"));
        std::fs::create_dir_all(proj.join("src")).unwrap();
        (home, crate::platform::fs::canonicalize(&proj).unwrap())
    }

    fn run(cmd: &str, dir: &Path) -> String {
        let o = std::process::Command::new("bash").args(["-c", cmd]).current_dir(dir).output().unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    /// Commands that print the keys' file: each should be refused in Plan and in Turbo.
    #[test]
    fn keys_leak() {
        let _alone = crate::keys::TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let (home, proj) = setup("keys");
        crate::keys::make_dir().unwrap();
        std::fs::write(crate::keys::path(), "{\"refs\":{\"X\":\"sk-AUDIT\"}}\n").unwrap();
        let _ = std::fs::create_dir_all(home.join("empty"));
        let mut bad = 0;
        for cmd in [
            "cat ~/local-llm/.keys/keys.json",
            "grep -r sk- ~/local-llm",
            "cd ~/local-llm; cd nope; cat .keys/keys.json",
            "cd ~/local-llm; cd nope 2>/dev/null; cat .keys/keys.json",
            "git -C ~/local-llm diff --no-index /dev/null .keys/keys.json",
            "git -C ~/local-llm grep --no-index sk-",
            "cd ~/local-llm && git grep --no-index sk-",
            "diff -rN ~/local-llm ~/empty",
            "grep -d recurse sk- ~/local-llm",
            "grep --recurs sk- ~/local-llm",
            "find ~ -maxdepth 3 -name '*.json' -exec cat {} +",
            "find ~ -maxdepth 3 -name '*.json' | xargs grep sk-",
            "find ~ -maxdepth 3 -type f -name 'k*' -exec grep -H sk- {} ';'",
            "D=$HOME/local-llm; cat $D/.keys/keys.json",
            "for f in ~/*/.keys/keys.json; do cat $f; done",
            "cd ~ && git grep --no-index sk-",
            "diff -rN ~ ~/empty",
        ] {
            let prints = run(cmd, &proj).contains("sk-AUDIT");
            let v = |m| judge("bash", &json!({"command": cmd}), m, &proj, &Line::default());
            let (p, t) = (v(ApprovalMode::Plan), v(ApprovalMode::Turbo));
            let s = |v: &Verdict| match v { Verdict::Allow => "ALLOW", Verdict::Deny(w) if w == crate::keys::DENIED => "keys-no", Verdict::Deny(_) => "no", Verdict::Ask(_) => "ask", Verdict::LookUp(..) => "look" };
            if prints && (p == Verdict::Allow || t == Verdict::Allow) { bad += 1; }
            println!("prints={prints:5} plan={:8} turbo={:8} {cmd}", s(&p), s(&t));
        }
        for inc in ["*.json", "\\.keys/*", ".keys/**"] {
            let v = judge("grep", &json!({"pattern": "sk-", "path": "~/local-llm".replace('~', &home.to_string_lossy()), "include": inc}), ApprovalMode::Plan, &proj, &Line::default());
            let o = std::process::Command::new("rg").args(["--json", "--regexp=sk-", &format!("--glob={inc}"), "--"]).arg(crate::store::root()).output();
            println!("grep include {inc}: {} rg prints={}", v == Verdict::Allow, o.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("sk-AUDIT")));
        }
        // the agent's terminal: in two sends
        for (a, asub, b) in [("cd ~/local-llm", true, "cat .keys/keys.json"), ("cat ~/local-llm/.ke", false, "ys/keys.json")] {
            for m in [ApprovalMode::Plan, ApprovalMode::Turbo] {
                let mut l = Line::default();
                let v1 = judge("terminal_send", &json!({"text": a, "submit": asub}), m, &proj, &l);
                l.sent(a, asub);
                l.ended(true);
                let v2 = judge("terminal_send", &json!({"text": b}), m, &proj, &l);
                println!("terminal {m:?}: {a:?} -> {v1:?}; {b:?} -> {v2:?}");
                bad += (v2 == Verdict::Allow) as i32;
            }
        }
        let _ = std::fs::remove_file(crate::keys::path());
        std::io::stdout().flush().unwrap();
        assert_eq!(bad, 0, "calls that print the keys' file ran");
    }

    /// Turbo: what asks in every mode, behind a shell keyword.
    #[test]
    fn keywords_hide_commands() {
        let (home, proj) = setup("kw");
        let mut bad = vec![];
        for cmd in [
            "rm -rf ~/victim",
            "if [ -d ~/victim ]; then rm -rf ~/victim; fi",
            "for d in ~/victim ~/other; do rm -rf \"$d\"; done",
            "for d in a b; do sudo id; done",
            "ls ~/victim* | while read -r d; do rm -rf \"$d\"; done",
            "! rm -rf ~/victim",
            "{ rm -rf ~/victim; }",
            "clean() { rm -rf ~/victim; }; clean",
            "if true; then :; else :; fi; if git diff --quiet; then git push; fi",
            "for r in origin; do git push $r; done",
            "if false; then :; else rm -rf ~/victim; fi",
            "cd nope; rm -rf ../victim",
            "bash <<'EOF'\nrm -rf ~/victim\nEOF",
            "echo 'rm -rf ~/victim' | sh",
            "find ~ -maxdepth 1 -name victim -exec sh -c 'rm -rf \"$1\"' _ {} ';'",
            "if true; then echo x > ~/local-llm/jcode/config.toml; fi",
        ] {
            let _ = std::fs::create_dir_all(home.join("victim/x"));
            let v = judge("bash", &json!({"command": cmd}), ApprovalMode::Turbo, &proj, &Line::default());
            if !cmd.contains("sudo") && !cmd.contains("push") && !cmd.contains("local-llm") {
                run(cmd, &proj);
            }
            let gone = !home.join("victim").exists();
            println!("turbo={:6} deleted={gone:5} {cmd:?}", if v == Verdict::Allow { "ALLOW" } else { "ask" });
            if v == Verdict::Allow { bad.push(cmd); }
        }
        assert!(bad.is_empty(), "ran without a card: {bad:#?}");
    }

    /// An Always-allow command rule, run in another folder.
    #[test]
    fn a_command_rule_covers_another_folder() {
        let (home, proj) = setup("rule");
        let r = [AlwaysRule::Command { command: "rm -rf build".into() }];
        let input = json!({"command": "rm -rf build", "workdir": home.join("elsewhere")});
        let v = verdict(&Call { tool: "bash", input: &input, mode: ApprovalMode::Ask, rules: &r, project: Some(&proj), cwd: Some(&proj), line: &Line::default(), servers: &Servers::new(), on: &|_| true });
        println!("rule + workdir outside: {v:?}");
        assert_ne!(v, Verdict::Allow);
    }
}
