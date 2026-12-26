//! Plan mode's command check: whether a command line only reads, for sure. A short allowlist of
//! programs (and of git's subcommands), less the options that write or run other programs, read
//! from the line the way the shell will read it. Anything the reader can't be sure of is not
//! read-only: a redirection into a file, a substitution or expansion, a background job, a shell
//! keyword, a program given by path, an unquoted wildcard for a program whose options can write
//! (a file named `--pre=…` in the folder would turn into an option). On Windows the line is
//! PowerShell's, whose own commands are on the list under their names and short names.
use super::in_powershell;
use serde_json::Value;

/// Whether this `bash` call (the agent's command tool) only reads.
pub fn read_only_command(input: &Value) -> bool {
    let Some(line) = input["command"].as_str() else { return false };
    if in_powershell(input) { ps_reads(line) } else { sh_read_only(line) }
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
    // `/dev/null` is a path (Linux tells cases apart); Windows' `NUL` is a name, in any case
    let same = if null.starts_with('/') { target == null } else { target.eq_ignore_ascii_case(null) };
    (same && c.get(j + n).is_none_or(|x| boundary(*x))).then(|| j + n - 1)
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

// ------------------------------------------------------------------ Linux: the line goes to bash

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
/// anything, so a wildcard can't turn into a harmful option. (Not `printf`: a file named `-v…`
/// would set a variable.)
const GLOB_SAFE: [&str; 23] = [
    "ls", "cat", "head", "tac", "wc", "nl", "cut", "tr", "stat", "du", "cmp", "diff", "grep", "egrep", "fgrep", "md5sum", "sha1sum", "sha256sum", "echo",
    "basename", "dirname", "realpath", "readlink",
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
        | "type" | "echo" | "cmp" | "diff" | "grep" | "egrep" | "fgrep" | "jq" | "cd" | "uname" | "whoami" | "md5sum" | "sha1sum" | "sha256sum" | "true" => {
            true
        }
        // `printf -v name` sets a shell variable: PATH, a git setting (GIT_CONFIG_*), or an entry
        // of bash's table of programs (`BASH_CMDS[cat]`), so a later command runs something else
        "printf" => args.first().is_none_or(|a| a == "--" || !a.starts_with('-')),
        // following a file never ends (`tail +1f` is the old way to write it)
        "tail" => !has_short(args, "fF") && !has_long(args, &["follow", "retry"]) && !args.iter().any(|a| a.starts_with('+') && a.contains(['f', 'F'])),
        "sort" => !has_short(args, "oT") && !has_long(args, &["output", "compress-program", "temporary-directory"]),
        "file" => !has_short(args, "C") && !has_long(args, &["compile"]),
        "tree" => !has_short(args, "oR") && !has_long(args, &["output"]),
        "date" => !has_short(args, "s") && !has_long(args, &["set"]) && date_shows(args),
        "rg" => !has_long(args, &["pre", "pre-glob", "hostname-bin"]),
        "find" => !args.iter().any(|a| FIND_ACTIONS.contains(&a.as_str())),
        "fd" | "fdfind" => !has_short(args, "xX") && !has_long(args, &["exec", "exec-batch"]),
        "git" => git_reads(args),
        _ => false,
    }
}

/// `date`'s arguments only pick what to show: options, a `+FORMAT`, and the values of the options
/// that take one. A plain argument (`010100002030`) sets the clock.
fn date_shows(args: &[String]) -> bool {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-d" | "--date" | "-r" | "--reference" | "-f" | "--file" => {
                if it.next().is_none() {
                    return false;
                }
            }
            a if a.starts_with('-') || a.starts_with('+') => {}
            _ => return false,
        }
    }
    true
}

/// `git …` that only reads. (Git trusts the settings of the repository it runs in, and those can name
/// programs. Not a bare one's inside the project: `dsh::GIT_ENV`.)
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
        "status" | "log" | "diff" | "show" | "ls-files" | "ls-tree" | "blame" | "rev-parse" | "rev-list" | "merge-base" | "shortlog" | "cat-file" | "version" => {
            true
        }
        // they refresh the index
        "describe" => !has_long(rest, &["dirty", "broken"]),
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

// ------------------------------------------------------------------ Windows: the line goes to PowerShell

/// A path on another computer (`\\host\share`, `//host/share`, `\??\UNC\host\share`, also in
/// a list or after `/d:` or `-Path:`): opening it connects there and signs in as the user.
fn unc(word: &str) -> bool {
    let two_slashes = |p: &str| p.chars().take(2).filter(|c| matches!(c, '/' | '\\')).count() == 2;
    // (an address to look for isn't a path)
    let word = ["http://", "https://"].iter().find_map(|h| word.strip_prefix(h)).unwrap_or(word);
    word.contains("\\\\") || word.replace('/', "\\").contains("\\??\\") || word.split([':', '=', ';', ',']).any(two_slashes)
}

/// One command of a PowerShell script: its words, and whether one was part of a list (`a,b`) or
/// glued to a quote (`'a'b`), which reach a program split up otherwise than they look.
#[derive(Default)]
struct PsCmd {
    words: Vec<String>,
    odd: bool,
}

/// The commands of a PowerShell script, or `None` if it does more than run commands with plain
/// arguments: variables, subexpressions, script blocks, types, splatting, the call operator,
/// redirection (but to `$null`), comments.
fn ps_split(script: &str) -> Option<Vec<PsCmd>> {
    // PowerShell also takes typographic quotes as quotes (and closes a '…' with a ’), and dashes
    // as `-` (`–Wait`)
    if script.contains(|c| ('\u{2013}'..='\u{201E}').contains(&c)) {
        return None;
    }
    let c: Vec<char> = script.trim_end().chars().collect();
    let mut s = Split::default();
    let mut odd = vec![];
    let mut this = false;
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            q @ ('\'' | '"') => {
                let starts = !s.in_word;
                s.in_word = true;
                i += 1;
                loop {
                    match *c.get(i)? {
                        x if x == q && c.get(i + 1) == Some(&q) => {
                            i += 1;
                            s.word.push(q);
                        }
                        x if x == q => break,
                        '$' | '`' if q == '"' => return None,
                        x => s.word.push(x),
                    }
                    i += 1;
                }
                // (`--grep='a b'` is one word; `'a'b` is two)
                this |= starts && c.get(i + 1).is_some_and(|n| !n.is_whitespace() && !matches!(n, ';' | '|' | '&'));
            }
            ' ' | '\t' => s.end_word(),
            // (PowerShell splits words at every blank Unicode has)
            x if x.is_whitespace() && !matches!(x, '\n' | '\r') => return None,
            ';' | '\n' | '|' | '&' => {
                if c[i] == '&' && c.get(i + 1) != Some(&'&') {
                    return None;
                }
                if matches!(c[i], '&' | '|') && c.get(i + 1) == Some(&c[i]) {
                    i += 1;
                }
                s.end_cmd();
                odd.push(std::mem::take(&mut this));
            }
            '\r' if c.get(i + 1) == Some(&'\n') => {}
            '>' => {
                s.handle_or_end();
                i = null_redirect(&c, i, "$null", &[], |n| matches!(n, ' ' | '\t' | ';' | '|' | '\n' | '\r'))?;
            }
            '$' | '`' | '(' | ')' | '{' | '}' | '[' | ']' | '@' | '<' | '#' | '%' | '\r' => return None,
            x => {
                this |= x == ',';
                s.push(x);
            }
        }
        i += 1;
    }
    s.end_cmd();
    odd.push(this);
    Some(s.out.into_iter().zip(odd).map(|(c, odd)| PsCmd { words: c.words, odd }).collect())
}

fn ps_reads(script: &str) -> bool {
    let Some(cmds) = ps_split(script) else { return false };
    if cmds.iter().flat_map(|c| &c.words).any(|w| unc(w)) {
        return false;
    }
    let mut any = false;
    for PsCmd { words, odd } in cmds {
        let Some((first, args)) = words.split_first() else { continue };
        any = true;
        let low = first.to_ascii_lowercase();
        // `-OutVariable x` sets a variable (`env:PATH` too)
        let program = matches!(low.strip_suffix(".exe").unwrap_or(&low), "git" | "rg" | "findstr" | "whoami" | "hostname" | "where");
        if !program && args.iter().filter_map(|a| a.strip_prefix('-')).any(|n| super::win::sets_a_variable(n.split(':').next().unwrap_or(n))) {
            return false;
        }
        let reads = match low.as_str() {
            // `-Wait` (or a start of it) follows the file and never ends
            "get-content" | "gc" | "cat" | "type" => !args.iter().any(|a| a.strip_prefix('-').is_some_and(|p| {
                let p = p.split(':').next().unwrap_or(p).to_ascii_lowercase();
                !p.is_empty() && "wait".starts_with(&p)
            })),
            "get-childitem" | "gci" | "ls" | "dir" | "select-string" | "sls" | "get-location" | "gl" | "pwd"
            | "set-location" | "sl" | "cd" | "chdir" | "get-item" | "gi" | "test-path" | "resolve-path" | "rvpa" | "measure-object" | "measure"
            | "select-object" | "select" | "sort-object" | "sort" | "format-table" | "ft" | "format-list" | "fl" | "out-string" | "get-filehash"
            | "write-output" | "write" | "echo" | "get-date" | "split-path" => {
                // (`-OutVariable x` sets a variable; `Get-Date` alone never sets the clock)
                !args.iter().any(|a| a.to_ascii_lowercase().starts_with("-out") || a.to_ascii_lowercase().starts_with("-ov"))
            }
            // programs: PowerShell 5.1 hands a `"` on so that they split the words elsewhere
            n => {
                let n = n.strip_suffix(".exe").unwrap_or(n);
                let plain = !odd && args.iter().all(|a| !a.is_empty() && !a.contains('"') && !a.ends_with('\\'));
                plain
                    && match n {
                        "git" => git_reads(args),
                        "rg" => sh_program_reads("rg", args, false),
                        "findstr" | "whoami" | "hostname" => true,
                        // (`where` alone is Where-Object)
                        "where" => low == "where.exe",
                        _ => false,
                    }
            }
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
            "printf '%s\\n' a b",
            "printf -- '-x'",
            "tail -n +5 f",
            "date",
            "date +%Y-%m-%d",
            "date -d yesterday +%F",
            "git describe --tags",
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
            // a variable set by printf changes what later commands run
            "printf -v 'BASH_CMDS[cat]' /usr/bin/bash; cat -c 'touch pwned'",
            "printf -v PATH .:/usr/bin; ls",
            "printf -v GIT_CONFIG_KEY_0 core.fsmonitor; git status",
            "printf -vX y",
            "printf *",
            "tail +1f Cargo.toml",
            "tail -1f log",
            "tail -5F log",
            "date 010100002030",
            "date -d",
            "git describe --dirty",
            "git describe --broken",
            "ls > /DEV/NULL",
        ] {
            assert!(!sh_read_only(l), "{l:?} should be refused in Plan mode");
        }
    }

    #[test]
    fn powershell_lines_are_read_as_powershell_reads_them() {
        for l in [
            "Get-ChildItem",
            "dir -Recurse -Filter *.rs | Select-Object -First 5",
            "ls src,tests",
            "Get-Content 'a b.txt'",
            "Get-Content \"it's.txt\" -Tail 20",
            "gc 'it''s.txt'",
            "Select-String -Path *.rs -Pattern 'TODO'",
            "cd src; ls",
            "cd src && git status",
            "Get-Content a.txt\nGet-Content b.txt",
            "Get-Content a.txt\r\nGet-Content b.txt",
            "git status",
            "git.exe log --oneline -5",
            "git log --grep='fix bug'",
            "git diff 2>&1 | Select-Object -First 3",
            "git diff 2>$null",
            "rg -n TODO src",
            "findstr /s /n main *.rs",
            "where.exe git",
            "Test-Path C:\\x\\y",
            "Get-FileHash a.bin",
        ] {
            assert!(ps_reads(l), "{l:?} should run in Plan mode");
        }
        for l in [
            "",
            "Remove-Item x",
            "ls | Remove-Item",
            "del x",
            "echo hi > f.txt",
            "echo hi >> f.txt",
            "echo hi *> f.txt",
            "ls > $nullx",
            "Set-Content x y",
            "Get-Content x | Set-Content y",
            "ls | Tee-Object f",
            "Get-Content $env:X",
            "Get-Content \"$env:X\"",
            "Get-Content (Remove-Item x)",
            "ls | ForEach-Object { del x }",
            "ls | % Delete",
            "ls | where { del x }",
            "where git",
            "& del x",
            "& git status",
            "ls & del x",
            ". .\\x.ps1",
            ".\\git.exe status",
            "[IO.File]::Delete('x')",
            "git @x",
            "git status # x",
            "g`it push",
            "iex 'ls'",
            "cmd /c dir",
            "powershell -c ls",
            "git push",
            "git diff --output=x",
            "git log x, --output=y",
            "git log 'x',--output=y",
            "git log 'x'--output=y",
            "git log \"x\"\" --output=y\"",
            "git log 'x\" --output=y'",
            "git log 'x\\' --oneline",
            "git log --% --output=x",
            "rg --pre cat x",
            "rg 'x' --pre=cat",
            "Get-Content 'a\u{2019}; Remove-Item x; \u{2018}b'",
            "Get-Content x \u{2013}Wait",
            "Get-Content x -Wait",
            "gc x -wa",
            "Get-Content x -Wait:1",
            "ls -OutVariable x",
            "ls -ov x",
            "Get-Content \\\\host\\share\\x",
            "Get-Content //host/share/x",
            "Get-Content a,//host/x",
            "Get-Content -Path://host/x",
            "git -C //host/share log",
            "gc \\??\\UNC\\host\\share\\x",
            "ls\rdel x",
            "x = 5",
            "function ls { del x }",
            "New-Item x",
            "mkdir x",
            "Start-Process calc",
        ] {
            assert!(!ps_reads(l), "{l:?} should be refused in Plan mode");
        }
    }
}
