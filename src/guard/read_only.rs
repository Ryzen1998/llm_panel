//! Plan mode's command check: whether a command line only reads, for sure. A short allowlist of
//! programs (and of git's subcommands), less the options that write or run other programs, read
//! from the line the way the shell will read it. Anything the reader can't be sure of is not
//! read-only: a redirection into a file, a substitution or expansion, a background job, a shell
//! keyword, a program given by path, an unquoted wildcard for a program whose options can write
//! (a file named `--pre=…` in the folder would turn into an option). On Windows the line is read
//! as cmd.exe reads it, with the PowerShell inside, and a program the project ships under the same
//! name (cmd.exe runs `git.bat` from the current folder before the real git) makes it not
//! read-only.
use super::{cmd_change_dir, real, resolve};
use crate::platform;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Whether this `bash` call (jcode's command tool) only reads. `project` is the session's folder,
/// `cwd` the folder the call runs in (the project when not known).
pub fn read_only_command(input: &Value, project: Option<&Path>, cwd: Option<&Path>) -> bool {
    let Some(line) = input["command"].as_str() else { return false };
    if !platform::WINDOWS {
        return sh_read_only(line);
    }
    let cwd = cwd.map(Path::to_path_buf).or_else(|| project.map(real));
    let cwd = match input["workdir"].as_str().or_else(|| input["cwd"].as_str()) {
        Some(d) => resolve(d, cwd.as_deref()),
        None => cwd,
    };
    cmd_read_only(line, cwd)
}

/// One simple command: its words, and whether one has an unquoted wildcard.
#[derive(Default)]
struct Cmd {
    words: Vec<String>,
    wild: bool,
}

#[derive(Default)]
struct Split {
    out: Vec<Cmd>,
    cur: Cmd,
    word: String,
    in_word: bool,
}

impl Split {
    fn push(&mut self, c: char) {
        self.word.push(c);
        self.in_word = true;
    }
    fn end_word(&mut self) {
        if self.in_word {
            self.cur.words.push(std::mem::take(&mut self.word));
            self.in_word = false;
        }
    }
    fn end_cmd(&mut self) {
        self.end_word();
        self.out.push(std::mem::take(&mut self.cur));
    }
    /// `2>`: the word read so far is the handle, not an argument.
    fn handle_or_end(&mut self) {
        if self.in_word && self.word.chars().all(|d| d.is_ascii_digit()) {
            self.word.clear();
            self.in_word = false;
        } else {
            self.end_word();
        }
    }
}

/// After the `>` at `c[i]`: `>>` (or bash's `>|`), then a copy of another handle (`&1`) or the
/// null device. The index of the last character it takes, or `None` if it writes anywhere else.
fn null_redirect(c: &[char], mut i: usize, null: &str, extra: &[char], boundary: fn(char) -> bool) -> Option<usize> {
    if c.get(i + 1) == Some(&'>') || c.get(i + 1).is_some_and(|n| extra.contains(n)) {
        i += 1;
    }
    if c.get(i + 1) == Some(&'&') {
        let start = i + 2;
        let mut j = start;
        while c.get(j).is_some_and(char::is_ascii_digit) {
            j += 1;
        }
        return (j > start && c.get(j).is_none_or(|n| boundary(*n))).then(|| j - 1);
    }
    let mut j = i + 1;
    while matches!(c.get(j), Some(' ' | '\t')) {
        j += 1;
    }
    let n = null.chars().count();
    let target: String = c.get(j..j + n)?.iter().collect();
    (target.eq_ignore_ascii_case(null) && c.get(j + n).is_none_or(|x| boundary(*x))).then(|| j + n - 1)
}

/// Long options (`--name`, `--name=value`, or a shorter start of the name, which GNU tools and
/// git also take) that pick one of `names`.
fn has_long(args: &[String], names: &[&str]) -> bool {
    args.iter().filter_map(|a| a.strip_prefix("--")).map(|a| a.split('=').next().unwrap_or(a)).any(|n| !n.is_empty() && names.iter().any(|d| d.starts_with(n)))
}

/// Short options (`-x`, or grouped: `-ux`) that include one of `letters`.
fn has_short(args: &[String], letters: &str) -> bool {
    args.iter().filter(|a| a.starts_with('-') && !a.starts_with("--") && a.len() > 1).any(|a| a[1..].contains(|c| letters.contains(c)))
}

// ------------------------------------------------------------------ Linux: jcode runs `bash -c`

/// `$` starts an expansion when one of these follows it.
fn expands(n: char) -> bool {
    n.is_ascii_alphanumeric() || matches!(n, '_' | '{' | '(' | '[' | '*' | '@' | '#' | '?' | '-' | '$' | '!')
}

fn sh_boundary(n: char) -> bool {
    matches!(n, ' ' | '\t' | '\n' | ';' | '|' | '&')
}

/// The simple commands of a shell line, or `None` if it does anything else (see the module).
fn sh_split(line: &str) -> Option<Vec<Cmd>> {
    let c: Vec<char> = line.chars().collect();
    let mut s = Split::default();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '\'' => {
                s.in_word = true;
                i += 1;
                while *c.get(i)? != '\'' {
                    s.word.push(c[i]);
                    i += 1;
                }
            }
            '"' => {
                s.in_word = true;
                i += 1;
                loop {
                    match *c.get(i)? {
                        '"' => break,
                        '`' => return None,
                        '$' if c.get(i + 1).is_some_and(|n| expands(*n)) => return None,
                        '\\' if c.get(i + 1) == Some(&'\n') => return None,
                        '\\' if c.get(i + 1).is_some_and(|n| matches!(n, '$' | '`' | '"' | '\\')) => {
                            i += 1;
                            s.word.push(c[i]);
                        }
                        x => s.word.push(x),
                    }
                    i += 1;
                }
            }
            '\\' => {
                let n = *c.get(i + 1)?;
                if n == '\n' {
                    return None;
                }
                s.push(n);
                i += 1;
            }
            ' ' | '\t' => s.end_word(),
            '\n' | ';' => s.end_cmd(),
            '|' => {
                // `||`, and `|&` (stderr too)
                if matches!(c.get(i + 1), Some('|' | '&')) {
                    i += 1;
                }
                s.end_cmd();
            }
            '&' => match c.get(i + 1) {
                Some('&') => {
                    i += 1;
                    s.end_cmd();
                }
                // `&>`: both outputs
                Some('>') => {
                    s.end_word();
                    i = null_redirect(&c, i + 1, "/dev/null", &['|'], sh_boundary)?;
                }
                // a background job
                _ => return None,
            },
            '>' => {
                s.handle_or_end();
                i = null_redirect(&c, i, "/dev/null", &['|'], sh_boundary)?;
            }
            // input from a file, here-documents, process substitution, subshells, groups, brace
            // expansion, every kind of `$` and backquote, comments, carriage returns
            '<' | '(' | ')' | '{' | '}' | '$' | '`' | '\r' => return None,
            '#' if !s.in_word => return None,
            x @ ('*' | '?' | '[') => {
                s.cur.wild = true;
                s.push(x);
            }
            x => s.push(x),
        }
        i += 1;
    }
    s.end_cmd();
    Some(s.out)
}

/// Programs that can take any file name as an argument: none of their options writes or runs
/// anything, so a wildcard can't turn into a harmful option.
const GLOB_SAFE: [&str; 24] = [
    "ls", "cat", "head", "tac", "wc", "nl", "cut", "tr", "stat", "du", "cmp", "diff", "grep", "egrep", "fgrep", "md5sum", "sha1sum", "sha256sum", "echo",
    "printf", "basename", "dirname", "realpath", "readlink",
];

/// find's actions that delete, write files or run programs.
const FIND_ACTIONS: [&str; 9] = ["-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf", "-fls"];

fn sh_read_only(line: &str) -> bool {
    let Some(cmds) = sh_split(line) else { return false };
    let mut any = false;
    for c in &cmds {
        let Some((name, args)) = c.words.split_first() else { continue };
        any = true;
        if !sh_program_reads(name, args, c.wild) {
            return false;
        }
    }
    any
}

fn sh_program_reads(name: &str, args: &[String], wild: bool) -> bool {
    if wild && !GLOB_SAFE.contains(&name) {
        return false;
    }
    match name {
        "ls" | "pwd" | "cat" | "head" | "tac" | "wc" | "nl" | "cut" | "tr" | "stat" | "du" | "df" | "basename" | "dirname" | "realpath" | "readlink" | "which"
        | "type" | "echo" | "printf" | "cmp" | "diff" | "grep" | "egrep" | "fgrep" | "jq" | "cd" | "uname" | "whoami" | "md5sum" | "sha1sum" | "sha256sum"
        | "true" => true,
        // following a file never ends
        "tail" => !has_short(args, "fF") && !has_long(args, &["follow", "retry"]),
        "sort" => !has_short(args, "oT") && !has_long(args, &["output", "compress-program", "temporary-directory"]),
        "file" => !has_short(args, "C") && !has_long(args, &["compile"]),
        "tree" => !has_short(args, "oR") && !has_long(args, &["output"]),
        "date" => !has_short(args, "s") && !has_long(args, &["set"]),
        "rg" => !has_long(args, &["pre", "pre-glob", "hostname-bin"]),
        "find" => !args.iter().any(|a| FIND_ACTIONS.contains(&a.as_str())),
        "fd" | "fdfind" => !has_short(args, "xX") && !has_long(args, &["exec", "exec-batch"]),
        "git" => git_reads(args),
        _ => false,
    }
}

/// `git …` that only reads.
fn git_reads(args: &[String]) -> bool {
    let mut i = 0;
    loop {
        match args.get(i).map(String::as_str) {
            Some("-C") if i + 1 < args.len() => i += 2,
            Some("--no-pager" | "--no-optional-locks") => i += 1,
            Some("--version") => return i + 1 == args.len(),
            Some(a) if a.starts_with('-') => return false,
            Some(_) => break,
            None => return false,
        }
    }
    let sub = args[i].as_str();
    let rest = &args[i + 1..];
    if has_long(rest, &["output", "open-files-in-pager"]) {
        return false;
    }
    let plain = |a: &&String| !a.starts_with('-');
    match sub {
        "status" | "log" | "diff" | "show" | "ls-files" | "ls-tree" | "blame" | "rev-parse" | "rev-list" | "merge-base" | "shortlog" | "describe" | "cat-file"
        | "version" => true,
        "grep" => !has_short(rest, "O"),
        // listing only: a name would create a branch
        "branch" => {
            const LIST: [&str; 12] = ["-a", "-r", "-v", "-vv", "-l", "--all", "--remotes", "--list", "--show-current", "--verbose", "--no-color", "--color"];
            let listing = rest.iter().any(|a| a == "-l" || a == "--list");
            rest.iter().all(|a| if a.starts_with('-') { LIST.contains(&a.as_str()) } else { listing })
        }
        "tag" => rest.is_empty() || (matches!(rest[0].as_str(), "-l" | "--list") && rest[1..].iter().all(|a| plain(&a))),
        "stash" => matches!(rest.first().map(String::as_str), Some("list" | "show")),
        "remote" => rest.iter().all(|a| a == "-v" || a == "--verbose") || (rest.first().map(String::as_str) == Some("get-url") && rest[1..].iter().all(|a| plain(&a))),
        _ => false,
    }
}

// ------------------------------------------------------------------ Windows: `cmd.exe /D /S /C`

fn cmd_boundary(n: char) -> bool {
    matches!(n, ' ' | '\t' | '&' | '|')
}

/// The commands of a cmd.exe line, or `None` if it does anything else: `%` and `!` expansions,
/// `^` escapes, input redirection, blocks, output into a file.
fn cmd_split(line: &str) -> Option<Vec<Vec<String>>> {
    // cmd.exe and the program it starts read `\"` differently
    if line.contains("\\\"") {
        return None;
    }
    let c: Vec<char> = line.chars().collect();
    let mut s = Split::default();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '"' => {
                s.in_word = true;
                i += 1;
                loop {
                    match *c.get(i)? {
                        '"' => break,
                        '%' | '!' | '\n' | '\r' => return None,
                        x => s.word.push(x),
                    }
                    i += 1;
                }
            }
            ' ' | '\t' => s.end_word(),
            // `&` runs the next command after this one, `&&` if it worked, `||` if it didn't
            '&' | '|' => {
                if c.get(i + 1) == Some(&c[i]) {
                    i += 1;
                }
                s.end_cmd();
            }
            '>' => {
                s.handle_or_end();
                i = null_redirect(&c, i, "nul", &[], cmd_boundary)?;
            }
            '%' | '!' | '^' | '<' | '(' | ')' | '\n' | '\r' => return None,
            x => s.push(x),
        }
        i += 1;
    }
    s.end_cmd();
    Some(s.out.into_iter().map(|c| c.words).collect())
}

fn cmd_read_only(line: &str, mut cwd: Option<PathBuf>) -> bool {
    let Some(cmds) = cmd_split(line) else { return false };
    let mut any = false;
    for words in cmds {
        let Some((first, args)) = words.split_first() else { continue };
        any = true;
        let low = first.to_ascii_lowercase();
        let (name, exe) = match low.strip_suffix(".exe") {
            Some(n) => (n, true),
            None => (low.as_str(), false),
        };
        // a bare name (cmd.exe's own commands only without `.exe`)
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return false;
        }
        let reads = match name {
            "dir" | "type" | "echo" if !exe => true,
            "cd" | "chdir" if !exe => {
                cwd = cmd_change_dir(args, cwd.as_deref());
                true
            }
            "findstr" | "where" | "tree" | "git" | "powershell" | "pwsh" => {
                !shadowed(name, cwd.as_deref())
                    && match name {
                        "git" => git_reads(args),
                        "powershell" | "pwsh" => ps_cli_reads(args),
                        _ => true,
                    }
            }
            _ => false,
        };
        if !reads {
            return false;
        }
    }
    any
}

/// cmd.exe runs a program from the current folder before one on the PATH: whether the folder has
/// one by this name (or the folder isn't known).
fn shadowed(name: &str, cwd: Option<&Path>) -> bool {
    let Some(dir) = cwd else { return true };
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD;.VBS;.VBE;.JS;.JSE;.WSF;.WSH;.MSC".into());
    exts.split(';').map(str::trim).filter(|e| !e.is_empty()).any(|e| dir.join(format!("{name}{}", e.to_ascii_lowercase())).exists())
}

/// `powershell [-NoProfile …] [-Command] <script>` whose script only reads.
fn ps_cli_reads(args: &[String]) -> bool {
    let mut i = 0;
    while let Some(a) = args.get(i) {
        let Some(opt) = a.strip_prefix('-').map(str::to_ascii_lowercase) else {
            return ps_reads(&args[i..].join(" "));
        };
        match opt.as_str() {
            "noprofile" | "nop" | "noninteractive" | "noni" | "nologo" => i += 1,
            "command" | "c" => return i + 1 < args.len() && ps_reads(&args[i + 1..].join(" ")),
            _ => return false,
        }
    }
    false
}

/// The commands of a PowerShell script, or `None` if it does more than run commands with plain
/// arguments: variables, subexpressions, script blocks, types, splatting, the call operator,
/// redirection, comments.
fn ps_split(script: &str) -> Option<Vec<Vec<String>>> {
    // PowerShell also takes typographic quotes as quotes, and closes a '…' with a ’
    if script.contains(|c| ('\u{2018}'..='\u{201E}').contains(&c)) {
        return None;
    }
    let c: Vec<char> = script.chars().collect();
    let mut s = Split::default();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '\'' => {
                s.in_word = true;
                i += 1;
                loop {
                    match *c.get(i)? {
                        '\'' if c.get(i + 1) == Some(&'\'') => {
                            i += 1;
                            s.word.push('\'');
                        }
                        '\'' => break,
                        x => s.word.push(x),
                    }
                    i += 1;
                }
            }
            '"' => {
                s.in_word = true;
                i += 1;
                loop {
                    match *c.get(i)? {
                        '"' => break,
                        '$' | '`' => return None,
                        x => s.word.push(x),
                    }
                    i += 1;
                }
            }
            ' ' | '\t' => s.end_word(),
            ';' => s.end_cmd(),
            '|' => {
                if c.get(i + 1) == Some(&'|') {
                    i += 1;
                }
                s.end_cmd();
            }
            '&' if c.get(i + 1) == Some(&'&') => {
                i += 1;
                s.end_cmd();
            }
            '$' | '`' | '(' | ')' | '{' | '}' | '[' | ']' | '@' | '&' | '>' | '<' | '#' | '%' | '\n' | '\r' => return None,
            x => s.push(x),
        }
        i += 1;
    }
    s.end_cmd();
    Some(s.out.into_iter().map(|c| c.words).collect())
}

fn ps_reads(script: &str) -> bool {
    let Some(cmds) = ps_split(script) else { return false };
    let mut any = false;
    for words in cmds {
        let Some((first, args)) = words.split_first() else { continue };
        any = true;
        let reads = match first.to_ascii_lowercase().as_str() {
            "get-childitem" | "gci" | "ls" | "dir" | "get-content" | "gc" | "cat" | "type" | "select-string" | "sls" | "get-location" | "gl" | "pwd"
            | "set-location" | "sl" | "cd" | "chdir" | "get-item" | "gi" | "test-path" | "resolve-path" | "rvpa" | "measure-object" | "measure"
            | "select-object" | "select" | "sort-object" | "sort" | "format-table" | "ft" | "format-list" | "fl" | "out-string" | "get-filehash"
            | "write-output" | "write" | "echo" => true,
            "git" => git_reads(args),
            _ => false,
        };
        if !reads {
            return false;
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_reading_commands_run() {
        for l in [
            "ls -la",
            "ls src/*.rs",
            "cat Cargo.toml",
            "head -n 50 src/main.rs && tail -n 20 src/main.rs",
            "wc -l src/*.rs",
            "grep -rn \"fn main\" src",
            "grep -c 'x$' f",
            "grep \"end$\" f",
            "grep -E \"a\\|b\" f",
            "rg -n 'TODO' --glob '*.rs'",
            "rg --pretty x",
            "find . -name '*.rs' -not -path './target/*'",
            "find . -name \\*.rs",
            "find . -type f | head -20",
            "find / -name x 2>/dev/null | head",
            "git status",
            "git log --oneline -n 10",
            "git diff HEAD~1 -- src/main.rs",
            "git -C sub show HEAD:README.md",
            "git --no-pager log -p",
            "git branch -a",
            "git branch --list 'feat*'",
            "git stash list",
            "git remote -v",
            "git log --format='%h %s'",
            "cd src && ls",
            "ls 2>/dev/null",
            "ls >/dev/null 2>&1",
            "ls &>/dev/null",
            "ls > /dev/null",
            "echo \"a b\" | wc -c",
            "sort -u names.txt",
            "jq '.name' package.json",
            "stat -c %s f",
            "du -sh .",
            "tree -L 2",
            "fd -e rs",
            "ls\ncat x",
            "ls; pwd",
            "ls || true",
        ] {
            assert!(sh_read_only(l), "{l:?} should run in Plan mode");
        }
    }

    #[test]
    fn anything_that_could_write_is_refused() {
        for l in [
            "",
            "rm -rf x",
            "touch f",
            "mkdir d",
            "cp a b",
            "mv a b",
            "ln -s a b",
            "chmod +x f",
            "echo hi > f",
            "echo hi >> f",
            "ls > /tmp/x",
            "ls >/dev/nullx",
            "ls 2>err.txt",
            "echo hi >&file",
            "cat < f",
            "ls <(rm x)",
            "ls >(cat)",
            "ls &",
            "sleep 1 & ls",
            "echo $(rm x)",
            "echo `id`",
            "echo $HOME",
            "echo \"$HOME\"",
            "echo \"`id`\"",
            "ls; rm x",
            "ls && touch f",
            "ls | tee f",
            "find . -delete",
            "find . -exec rm {} \\;",
            "find . -name x -fprint out",
            "find . *",
            "sort -o out in",
            "sort --out=x in",
            "sort -uo x in",
            "tail -f log",
            "tail --follow=name log",
            "rg --pre cat x",
            "rg --pre=cat x",
            "fd -x rm",
            "fd -Hx rm",
            "git push",
            "git commit -m x",
            "git checkout .",
            "git -c core.pager=x log",
            "git diff --output=x",
            "git diff --out=x",
            "git branch new",
            "git branch -D x",
            "git stash",
            "git stash pop",
            "git grep -Oless x",
            "git tag v1",
            "git diff *",
            "sed -i s/a/b/ f",
            "awk '{print}' f",
            "xargs rm",
            "env ls",
            "sudo ls",
            "FOO=1 ls",
            "/bin/ls",
            "./script.sh",
            "bash -c ls",
            "python3 x.py",
            "cargo test",
            "make",
            "npm test",
            "uniq a b",
            "tree -o out",
            "date -s 2020-01-01",
            "file -C -m x",
            "ls {a,b}",
            "find . -{exec,} rm",
            "cat 'unterminated",
            "ls # comment",
            "ls\r",
            "(ls)",
            "{ ls; }",
            "for f in a; do cat a; done",
            "ls \\\nrm x",
        ] {
            assert!(!sh_read_only(l), "{l:?} should be refused in Plan mode");
        }
    }

    #[test]
    fn windows_lines_are_read_as_cmd_reads_them() {
        let dir = std::env::temp_dir().join(format!("lp-readonly-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let ok = |l: &str| cmd_read_only(l, Some(dir.clone()));
        for l in [
            "dir",
            "dir /s /b *.rs",
            "type Cargo.toml",
            "findstr /s /n \"fn main\" *.rs",
            "where git",
            "tree /f",
            "git status",
            "git.exe log --oneline -5",
            "cd sub && dir",
            "dir 2>nul",
            "dir >nul 2>&1",
            "dir & type a.txt",
            "powershell -NoProfile -Command \"Get-ChildItem -Recurse -Filter *.rs | Select-Object -First 5\"",
            "powershell -Command \"Get-Content 'a b.txt'\"",
            "pwsh -c \"Select-String -Path *.rs -Pattern 'TODO'\"",
        ] {
            assert!(ok(l), "{l:?} should run in Plan mode");
        }
        for l in [
            "del x",
            "rd /s /q x",
            "echo hi > f.txt",
            "type a > b",
            "dir %USERPROFILE%",
            "echo !x!",
            "dir ^& del x",
            "(dir)",
            "copy a b",
            "move a b",
            "mkdir x",
            "git push",
            "findstr x < f",
            "sort /o out in",
            "dir.exe",
            ".\\script.bat",
            "C:\\Windows\\System32\\findstr.exe x",
            "cmd /c del x",
            "powershell -EncodedCommand ZABpAHIA",
            "powershell -File x.ps1",
            "powershell -Command \"Remove-Item x\"",
            "powershell -Command \"Get-ChildItem | Remove-Item\"",
            "powershell -Command \"Get-Content $env:X\"",
            "powershell -Command \"[IO.File]::WriteAllText('x','y')\"",
            "powershell -Command \"Get-Content x > y\"",
            "powershell -Command \"& rm x\"",
            "powershell -Command \"Get-Content 'a\u{2019}; Remove-Item x; \u{2018}b'\"",
            "powershell -Command \\\"Get-Content x\\\"",
        ] {
            assert!(!ok(l), "{l:?} should be refused in Plan mode");
        }
        // a program of the project's own runs instead of the real one
        std::fs::write(dir.join("sub").join("git.bat"), "@echo off").unwrap();
        assert!(ok("git status"));
        assert!(!ok("cd sub && git status"));
        assert!(ok("cd sub && dir"), "cmd.exe's own commands can't be replaced");
        // nor can a program be trusted where the folder isn't known
        assert!(!cmd_read_only("git status", None));
        assert!(cmd_read_only("dir", None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
