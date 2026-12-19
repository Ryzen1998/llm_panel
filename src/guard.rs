//! What still asks in Review and Turbo mode: a short deny list read from the tool call. Running a
//! command as another user (`sudo`), pushing with git, deleting a folder outside the project (or
//! the project itself), and editing a file outside the project. Command lines are split the way a
//! shell splits them, which catches the usual forms (`cd x && sudo …`, `bash -c '…'`, `$( … )`,
//! `xargs rm -rf`), but this is a safety net, not a sandbox. The modes cover jcode's own file and
//! command tools here; MCP tools have a policy of their own in the gate (`jcode::mcp_check`), which
//! decides them before this list is asked. Any other tool (one this list doesn't know) still asks.
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

/// Why this call asks even in Review and Turbo mode (it reads after "because"), or `None` if it
/// runs without asking. For tools that aren't read-only (those never ask). `project` is the
/// session's folder; `cwd` the folder the call runs in (the project when not known).
pub fn still_asks(tool: &str, input: &Value, project: Option<&Path>, cwd: Option<&Path>) -> Option<String> {
    let project = project.map(real);
    let cwd = cwd.map(Path::to_path_buf).or_else(|| project.clone());
    if crate::agent::EDIT_TOOLS.contains(&tool) {
        for f in edit_targets(input) {
            let inside = resolve(&f, cwd.as_deref()).zip(project.as_ref()).is_some_and(|(p, root)| {
                let p = real(&p);
                p.starts_with(root) && p != *root
            });
            if !inside {
                return Some(format!("it changes {f}, outside the project"));
            }
        }
        return None;
    }
    if tool == "bash" {
        let line = input["command"].as_str()?;
        let cwd = match input["workdir"].as_str().or_else(|| input["cwd"].as_str()) {
            Some(d) => resolve(d, cwd.as_deref()),
            None => cwd,
        };
        return command_risk(line, project.as_deref(), cwd, 0);
    }
    // not jcode's own: asks as in Ask mode (the gate decides MCP tools before this, so these are
    // only reached if that ever changes)
    Some(match tool.strip_prefix("mcp__") {
        Some(rest) => format!("it's a tool from an MCP server ({})", rest.split("__").next().unwrap_or(rest)),
        None => "it isn't one of jcode's own file or command tools".to_string(),
    })
}

/// The files an edit, write or patch call changes, as written in it.
fn edit_targets(input: &Value) -> Vec<String> {
    let mut out: Vec<String> = ["file_path", "path"].iter().filter_map(|k| input[*k].as_str()).map(String::from).collect();
    for k in ["patch_text", "patch", "input"] {
        let Some(text) = input[k].as_str() else { continue };
        for line in text.lines() {
            let header = ["*** Update File:", "*** Add File:", "*** Delete File:", "*** Move to:"].iter().find_map(|h| line.strip_prefix(h));
            let unified = || {
                let p = line.strip_prefix("+++ ").or_else(|| line.strip_prefix("--- "))?;
                let p = p.split('\t').next().unwrap_or(p).trim();
                (p != "/dev/null").then(|| p.strip_prefix("a/").or_else(|| p.strip_prefix("b/")).unwrap_or(p))
            };
            if let Some(p) = header.or_else(unified).map(str::trim).filter(|p| !p.is_empty()) {
                out.push(p.to_string());
            }
        }
    }
    out
}

/// Why this command line asks, if it does. `cwd` follows its `cd`s (`None`: not known).
fn command_risk(line: &str, project: Option<&Path>, mut cwd: Option<PathBuf>, depth: u32) -> Option<String> {
    if depth > 4 {
        return Some("it runs shells inside shells too deep to read".into());
    }
    for words in shell_commands(line, depth) {
        let (prog, args, via_xargs) = unwrap(&words);
        let Some(prog) = prog else { continue };
        let name = prog.rsplit('/').next().unwrap_or(prog);
        let why = match name {
            "sudo" | "doas" | "pkexec" | "su" | "run0" => Some(format!("it runs a command as another user ({name})")),
            "git" if git_subcommand(args) == Some("push") => Some("it pushes to a git remote (git push)".into()),
            "rm" => rm_risk(args, project, cwd.as_deref(), via_xargs),
            "find" => find_risk(args, project, cwd.as_deref()),
            "bash" | "sh" | "zsh" | "dash" | "ksh" | "mksh" | "fish" => shell_script(args).and_then(|s| command_risk(s, project, cwd.clone(), depth + 1)),
            "eval" => command_risk(&args.join(" "), project, cwd.clone(), depth + 1),
            "cd" | "pushd" => {
                cwd = change_dir(args, cwd.as_deref());
                None
            }
            _ => None,
        };
        if why.is_some() {
            return why;
        }
    }
    None
}

/// The program a simple command runs and its arguments, past variable assignments and the
/// programs that only run another (`env`, `nohup`, `time`, `timeout`, `xargs` …). True when its
/// arguments come from `xargs`.
fn unwrap(words: &[String]) -> (Option<&str>, &[String], bool) {
    let mut w = words;
    let mut xargs = false;
    loop {
        while w.first().is_some_and(|x| is_assignment(x)) {
            w = &w[1..];
        }
        let Some(first) = w.first() else { return (None, w, xargs) };
        let name = first.rsplit('/').next().unwrap_or(first);
        // their options that take a separate value
        let takes: &[&str] = match name {
            "env" => &["-u", "--unset", "-C", "--chdir"],
            "nice" => &["-n", "--adjustment"],
            "ionice" => &["-c", "-n", "-p", "--class", "--classdata"],
            "timeout" => &["-s", "--signal", "-k", "--kill-after"],
            "stdbuf" => &["-i", "-o", "-e"],
            "xargs" => &["-a", "-d", "-E", "-I", "-L", "-n", "-P", "-s", "--arg-file", "--delimiter", "--max-args", "--max-procs", "--max-chars", "--replace"],
            "command" | "builtin" | "exec" | "nohup" | "time" | "setsid" | "unbuffer" | "chronic" => &[],
            _ => return (Some(first.as_str()), &w[1..], xargs),
        };
        xargs |= name == "xargs";
        w = &w[1..];
        while let Some(o) = w.first().filter(|o| o.starts_with('-') && o.len() > 1) {
            w = &w[1..];
            if o == "--" {
                break;
            }
            if takes.contains(&o.as_str()) && !w.is_empty() {
                w = &w[1..];
            }
        }
        // timeout's duration
        if name == "timeout" && !w.is_empty() {
            w = &w[1..];
        }
    }
}

fn is_assignment(w: &str) -> bool {
    w.split_once('=').is_some_and(|(k, _)| k.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// `git [global options] <subcommand>`: the subcommand.
fn git_subcommand(args: &[String]) -> Option<&str> {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        match a.as_str() {
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--config-env" => i += 2,
            a if a.starts_with('-') => i += 1,
            a => return Some(a),
        }
    }
    None
}

/// `rm`: asks when it deletes recursively anything outside the project, or the project itself.
fn rm_risk(args: &[String], project: Option<&Path>, cwd: Option<&Path>, via_xargs: bool) -> Option<String> {
    let mut recursive = false;
    let mut targets = vec![];
    let mut opts = true;
    for a in args {
        if opts && a == "--" {
            opts = false;
        } else if opts && a.starts_with("--") {
            recursive |= a == "--recursive";
        } else if opts && a.starts_with('-') && a.len() > 1 {
            recursive |= a[1..].contains(['r', 'R']);
        } else {
            targets.push(a.as_str());
        }
    }
    if !recursive {
        return None;
    }
    if via_xargs {
        return Some("it deletes folders named by its input (xargs rm -r), which may be outside the project".into());
    }
    targets.into_iter().find_map(|t| match place(t, project, cwd) {
        Place::Inside => None,
        Place::Project => Some("it deletes the whole project folder".into()),
        Place::Outside => Some(format!("it deletes {t}, outside the project")),
        Place::Unknown => Some(format!("it deletes {t}, which may be outside the project")),
    })
}

/// `find … -delete` (or `-exec rm`): asks when it searches outside the project.
fn find_risk(args: &[String], project: Option<&Path>, cwd: Option<&Path>) -> Option<String> {
    let deletes = args.iter().enumerate().any(|(i, a)| {
        a == "-delete" || (matches!(a.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") && args.get(i + 1).is_some_and(|p| p.rsplit('/').next() == Some("rm")))
    });
    if !deletes {
        return None;
    }
    let mut roots: Vec<&str> = args.iter().map(String::as_str).take_while(|a| !a.starts_with('-') && *a != "(" && *a != "!").collect();
    if roots.is_empty() {
        roots.push(".");
    }
    // it deletes what it finds under a folder: judged like `folder/*`
    roots.into_iter().find_map(|r| match place(&format!("{}/*", r.trim_end_matches('/')), project, cwd) {
        Place::Inside | Place::Project => None,
        Place::Outside => Some(format!("it deletes files under {r}, outside the project")),
        Place::Unknown => Some(format!("it deletes files under {r}, which may be outside the project")),
    })
}

/// `bash -c '…'` and the like: the script.
fn shell_script(args: &[String]) -> Option<&str> {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "-o" || a == "+o" {
            i += 2;
            continue;
        }
        if !a.starts_with('-') || a.starts_with("--") {
            return None;
        }
        i += 1;
        if a[1..].contains('c') {
            return args.get(i).map(String::as_str);
        }
    }
    None
}

fn change_dir(args: &[String], cwd: Option<&Path>) -> Option<PathBuf> {
    match args.iter().find(|a| !a.starts_with('-') || *a == "-") {
        None => std::env::var_os("HOME").map(PathBuf::from),
        Some(d) if d == "-" => None,
        Some(d) => resolve(d, cwd),
    }
}

#[derive(Debug, PartialEq)]
enum Place {
    /// Inside the project folder.
    Inside,
    /// The project folder itself.
    Project,
    Outside,
    /// It depends on a variable, or on a folder that isn't known.
    Unknown,
}

/// Where a delete target is. A glob counts by the folder it lists (`src/*` is inside when `src`
/// is the project or in it).
fn place(t: &str, project: Option<&Path>, cwd: Option<&Path>) -> Place {
    let Some(root) = project else { return Place::Unknown };
    let (path, glob) = match t.find(['*', '?', '[']) {
        Some(at) => (&t[..t[..at].rfind('/').map_or(0, |p| p + 1)], true),
        None => (t, false),
    };
    let Some(p) = resolve(if path.is_empty() { "." } else { path }, cwd) else { return Place::Unknown };
    let p = real(&p);
    if !p.starts_with(root) {
        Place::Outside
    } else if p == root && !glob {
        Place::Project
    } else {
        Place::Inside
    }
}

/// A path as the shell would read it, made absolute: `~` and `$HOME` are the home folder. Any
/// other variable or a command's output can't be worked out (`None`), nor can a relative path
/// when the folder isn't known.
fn resolve(s: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let p = if s == "~" || s.starts_with("~/") {
        home()?.join(s[1..].trim_start_matches('/'))
    } else if let Some(r) = s.strip_prefix("${HOME}").or_else(|| s.strip_prefix("$HOME")) {
        if !r.is_empty() && !r.starts_with('/') {
            return None;
        }
        home()?.join(r.trim_start_matches('/'))
    } else if s.contains(['$', '`']) || s.starts_with('~') {
        return None;
    } else if Path::new(s).is_absolute() {
        PathBuf::from(s)
    } else {
        cwd?.join(s)
    };
    Some(normal(&p))
}

/// `p` with `.` and `..` worked out from the text alone.
fn normal(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// `p` with symlinks resolved as far as it exists (the rest kept as written).
fn real(p: &Path) -> PathBuf {
    let p = normal(p);
    let mut head = p.clone();
    let mut tail = vec![];
    loop {
        if let Ok(mut out) = std::fs::canonicalize(&head) {
            out.extend(tail.iter().rev());
            return out;
        }
        match (head.file_name().map(|n| n.to_os_string()), head.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name);
                head = parent.to_path_buf();
            }
            _ => return p,
        }
    }
}

/// The simple commands of a command line, each as its words with quotes and backslashes undone.
/// `;` `&&` `||` `|` `&`, newlines and parentheses end a command; what runs inside `$( … )` and
/// backticks is added as commands of its own; redirections, here-documents and comments are left
/// out. Enough to see which programs a line runs, and with what.
fn shell_commands(line: &str, depth: u32) -> Vec<Vec<String>> {
    let c: Vec<char> = line.chars().collect();
    let mut w = Words::default();
    let mut subs: Vec<String> = vec![];
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '\'' => {
                w.in_word = true;
                i += 1;
                while i < c.len() && c[i] != '\'' {
                    w.word.push(c[i]);
                    i += 1;
                }
            }
            '"' => {
                w.in_word = true;
                i += 1;
                while i < c.len() && c[i] != '"' {
                    match c[i] {
                        '\\' if i + 1 < c.len() => {
                            i += 1;
                            w.word.push(c[i]);
                        }
                        '$' if c.get(i + 1) == Some(&'(') => {
                            let end = closing(&c, i + 2);
                            subs.push(c[i + 2..end].iter().collect());
                            w.word.push_str("$(…)");
                            i = end;
                        }
                        '`' => {
                            let end = c[i + 1..].iter().position(|&x| x == '`').map_or(c.len(), |p| i + 1 + p);
                            subs.push(c[i + 1..end].iter().collect());
                            w.word.push_str("$(…)");
                            i = end;
                        }
                        x => w.word.push(x),
                    }
                    i += 1;
                }
            }
            '\\' => {
                if i + 1 < c.len() {
                    i += 1;
                    if c[i] != '\n' {
                        w.word.push(c[i]);
                        w.in_word = true;
                    }
                }
            }
            '$' if c.get(i + 1) == Some(&'(') => {
                let end = closing(&c, i + 2);
                subs.push(c[i + 2..end].iter().collect());
                w.word.push_str("$(…)");
                w.in_word = true;
                i = end;
            }
            '`' => {
                let end = c[i + 1..].iter().position(|&x| x == '`').map_or(c.len(), |p| i + 1 + p);
                subs.push(c[i + 1..end].iter().collect());
                w.word.push_str("$(…)");
                w.in_word = true;
                i = end;
            }
            '#' if !w.in_word => {
                while i + 1 < c.len() && c[i + 1] != '\n' {
                    i += 1;
                }
            }
            ' ' | '\t' => w.end_word(),
            '\n' => {
                w.end_cmd();
                // here-documents start on the next line: skip them up to their end marker
                for (delim, tabs) in std::mem::take(&mut w.heredocs) {
                    while i < c.len() {
                        let start = i + 1;
                        let end = c.get(start..).and_then(|r| r.iter().position(|&x| x == '\n')).map_or(c.len(), |p| start + p);
                        let text: String = c.get(start..end).unwrap_or_default().iter().collect();
                        i = end;
                        if (if tabs { text.trim_start_matches('\t') } else { &text }) == delim {
                            break;
                        }
                    }
                }
            }
            ';' | '&' | '|' | '(' | ')' => w.end_cmd(),
            '<' | '>' => {
                // a number before it is the redirected file descriptor
                if w.in_word && w.word.chars().all(|x| x.is_ascii_digit()) {
                    w.word.clear();
                    w.in_word = false;
                } else {
                    w.end_word();
                }
                let mut op = c[i].to_string();
                while i + 1 < c.len() && matches!(c[i + 1], '<' | '>' | '&' | '|' | '-') {
                    i += 1;
                    op.push(c[i]);
                }
                if op.starts_with("<<") && !op.starts_with("<<<") {
                    w.want_delim = Some(op.ends_with('-'));
                } else {
                    // its file (or here-string, or descriptor) isn't an argument
                    w.skip_next = true;
                }
            }
            x => {
                w.word.push(x);
                w.in_word = true;
            }
        }
        i += 1;
    }
    w.end_cmd();
    let mut out = w.out;
    if depth < 4 {
        for s in subs {
            out.extend(shell_commands(&s, depth + 1));
        }
    }
    out
}

/// Where `$(` opened at `start - 2` closes (its `)`), or the end of the line.
fn closing(c: &[char], start: usize) -> usize {
    let mut depth = 1;
    let mut i = start;
    while i < c.len() {
        match c[i] {
            '\\' => i += 1,
            '\'' => {
                i += 1;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
            }
            '"' => {
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
        i += 1;
    }
    c.len()
}

#[derive(Default)]
struct Words {
    out: Vec<Vec<String>>,
    cmd: Vec<String>,
    word: String,
    in_word: bool,
    /// The next word is a redirection's file.
    skip_next: bool,
    /// The next word ends a here-document (true: `<<-`, its lines may start with tabs).
    want_delim: Option<bool>,
    heredocs: Vec<(String, bool)>,
}

impl Words {
    fn end_word(&mut self) {
        if !self.in_word {
            return;
        }
        self.in_word = false;
        let w = std::mem::take(&mut self.word);
        if let Some(tabs) = self.want_delim.take() {
            self.heredocs.push((w, tabs));
        } else if !std::mem::take(&mut self.skip_next) {
            self.cmd.push(w);
        }
    }

    fn end_cmd(&mut self) {
        self.end_word();
        if !self.cmd.is_empty() {
            self.out.push(std::mem::take(&mut self.cmd));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn project() -> PathBuf {
        let d = std::env::temp_dir().join(format!("lpj-guard-{}", std::process::id()));
        std::fs::create_dir_all(d.join("src")).unwrap();
        std::fs::canonicalize(d).unwrap()
    }

    #[test]
    fn commands_are_split_like_a_shell_does() {
        let s = |l: &str| shell_commands(l, 0);
        assert_eq!(s("cd src && FOO=1 make -j4 | tee log; echo 'a b' \"c d\""), vec![vec!["cd", "src"], vec!["FOO=1", "make", "-j4"], vec!["tee", "log"], vec!["echo", "a b", "c d"]]);
        assert_eq!(s("ls 2>/dev/null >out.txt"), vec![vec!["ls"]]);
        assert_eq!(s("cat > f.py <<'EOF'\nsudo rm -rf /\nEOF\npython3 f.py"), vec![vec!["cat"], vec!["python3", "f.py"]]);
        assert_eq!(s("echo $(sudo id) # git push"), vec![vec!["echo", "$(…)"], vec!["sudo", "id"]]);
        assert_eq!(s("a\\ b `whoami`"), vec![vec!["a b", "$(…)"], vec!["whoami"]]);
    }

    #[test]
    fn review_and_turbo_still_ask_for_the_risky_few() {
        let proj = project();
        let ask = |cmd: &str| still_asks("bash", &json!({ "command": cmd }), Some(&proj), None);
        for c in [
            "ls -la && cargo test",
            "rm -rf target node_modules ./build/* src/*.o",
            "rm -f /tmp/x.log",
            "mkdir -p out && rm -r out",
            "git status && git commit -m 'push it'",
            "echo sudo; grep -rn 'git push' .",
            "cat > notes.md <<EOF\nsudo rm -rf /\ngit push\nEOF",
            "find . -name '*.pyc' -delete",
            "find src -exec rm -rf {} +",
            "python3 -m unittest 2>&1 | tail -40",
        ] {
            assert_eq!(ask(c), None, "{c}");
        }
        for c in [
            "sudo apt install x",
            "cd src && sudo make install",
            "ls; doas ls",
            "env FOO=1 nohup sudo x",
            "timeout -s KILL 5 sudo x",
            "git push origin main",
            "git -C ../other push",
            "FOO=1 git --no-pager push --force",
            "rm -rf /",
            "rm -rf ~",
            "rm -fr $HOME/x",
            "rm -r -- /etc",
            "rm -rf ../other",
            "cd .. && rm -rf proj2",
            "rm -rf .",
            "rm -rf $DIR",
            "rm -rf \"$(pwd)/..\"",
            "xargs rm -rf",
            "find / -name x -delete",
            "find ~ -exec rm {} \\;",
            "bash -c 'sudo ls'",
            "sh -lc \"git push\"",
            "echo $(sudo cat /etc/shadow)",
            "eval sudo ls",
        ] {
            assert!(ask(c).is_some(), "{c}");
        }
        assert_eq!(ask("sudo ls").unwrap(), "it runs a command as another user (sudo)");
        assert_eq!(ask("rm -rf /etc").unwrap(), "it deletes /etc, outside the project");
        // a command run in another folder
        assert!(still_asks("bash", &json!({ "command": "rm -rf x", "workdir": "/" }), Some(&proj), None).is_some());
        // edits: inside the project only
        let edit = |tool: &str, input: Value| still_asks(tool, &input, Some(&proj), None);
        assert_eq!(edit("edit", json!({ "file_path": "src/a.rs" })), None);
        assert_eq!(edit("write", json!({ "file_path": proj.join("new/b.rs").to_string_lossy() })), None);
        assert_eq!(edit("apply_patch", json!({ "patch": "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-a\n+b\n*** End Patch" })), None);
        assert!(edit("edit", json!({ "file_path": "/etc/hosts" })).is_some());
        assert!(edit("write", json!({ "file_path": "../x.rs" })).is_some());
        assert!(edit("write", json!({ "file_path": "~/.bashrc" })).is_some());
        assert!(edit("apply_patch", json!({ "patch": "*** Begin Patch\n*** Add File: /home/x/.profile\n+a\n*** End Patch" })).is_some());
        // other tools ask, and edits with no project
        assert!(edit("webfetch", json!({ "url": "https://example.com" })).is_some());
        assert!(still_asks("edit", &json!({ "file_path": "a.rs" }), None, None).is_some());
        let _ = std::fs::remove_dir_all(proj);
    }

    #[test]
    fn only_jcodes_own_file_and_command_tools_follow_the_mode() {
        let why = |tool: &str| still_asks(tool, &json!({ "prompt": "x" }), None, None);
        assert_eq!(why("mcp__pixellab__create_character").as_deref(), Some("it's a tool from an MCP server (pixellab)"));
        assert_eq!(why("mcp__blender").as_deref(), Some("it's a tool from an MCP server (blender)"));
        for tool in ["webfetch", "mcp", "browser", "something_new", ""] {
            assert_eq!(why(tool).as_deref(), Some("it isn't one of jcode's own file or command tools"), "{tool}");
        }
    }
}
