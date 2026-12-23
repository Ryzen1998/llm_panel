//! Everything that depends on the operating system lives in `src/platform/` (see its `mod.rs`).
//! This checks the rest of `src/`: no OS APIs, no `cfg` on the OS, no `/proc`, and no processes
//! started without `platform::command` (which keeps console windows from flashing up on Windows).
//! Tests, after a file's `#[cfg(test)]`, may use them for Linux-only checks marked `#[cfg(unix)]`.
use std::path::Path;

const FORBIDDEN: [(&str, &str); 9] = [
    ("libc::", "libc"),
    ("windows_sys", "windows-sys"),
    ("std::os::unix", "std::os::unix"),
    ("std::os::windows", "std::os::windows"),
    ("std::os::fd", "std::os::fd"),
    ("cfg(unix)", "a cfg on the OS"),
    ("cfg(windows)", "a cfg on the OS"),
    ("target_os", "a cfg on the OS"),
    ("Command::new(", "Command::new (use platform::command)"),
];

fn check(path: &Path, bad: &mut Vec<String>) {
    let text = std::fs::read_to_string(path).unwrap();
    for (n, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("#[cfg(test)]") {
            break;
        }
        let code = line.split("//").next().unwrap_or("");
        for (pat, what) in FORBIDDEN {
            if code.contains(pat) {
                bad.push(format!("{}:{}: {what}: {}", path.display(), n + 1, line.trim()));
            }
        }
        if code.contains("\"/proc") {
            bad.push(format!("{}:{}: /proc: {}", path.display(), n + 1, line.trim()));
        }
    }
}

#[test]
fn os_code_stays_in_the_platform_folder() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("src");
    let mut bad = Vec::new();
    let mut seen = 0;
    for e in std::fs::read_dir(&src).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "rs") {
            check(&p, &mut bad);
            seen += 1;
        }
    }
    assert!(seen > 20, "only {seen} source files found in {}", src.display());
    assert!(bad.is_empty(), "OS-specific code outside src/platform/:\n{}", bad.join("\n"));
}

#[test]
fn the_check_sees_what_it_looks_for() {
    let d = std::env::temp_dir().join(format!("lp-boundary-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("x.rs");
    std::fs::write(&f, "fn a() { unsafe { libc::getpid() }; }\n// libc:: in a comment\nfn b() { std::process::Command::new(\"ls\"); }\n#[cfg(test)]\nmod tests { fn c() { libc::getpid(); } }\n").unwrap();
    let mut bad = Vec::new();
    check(&f, &mut bad);
    let _ = std::fs::remove_dir_all(&d);
    assert_eq!(bad.len(), 2, "{bad:#?}");
}
