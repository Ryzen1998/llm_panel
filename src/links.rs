//! Links from a reply or an artifact: only http, https and mailto open, with the system's default
//! program and no shell in between. Both front ends open links through here.

/// The URL a link in a reply hands to the system, or None for one that doesn't open: only http,
/// https and mailto (a reply can hold any scheme: `file:`, `javascript:`, an app's own). What
/// isn't printable ASCII (spaces, quotes, other scripts) is percent-encoded, as a browser would,
/// so the URL reaches the opener as one plain argument.
pub fn openable(url: &str) -> Option<String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    if url.chars().any(char::is_control) || !["http://", "https://", "mailto:"].iter().any(|p| lower.starts_with(p)) {
        return None;
    }
    let mut out = String::with_capacity(url.len());
    for b in url.bytes() {
        if b.is_ascii_graphic() && b != b'"' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

/// The command that opens `url` with the system's default program (the browser; the mail program
/// for `mailto:`), or None for a link that doesn't open. Linux: `xdg-open`. Windows: `rundll32
/// url.dll,FileProtocolHandler`, Windows' own lookup of the default program, with no shell in
/// between (so `&` and `%` in a URL are only characters).
pub fn link_command(url: &str) -> Option<std::process::Command> {
    let url = openable(url)?;
    let mut cmd = if crate::platform::WINDOWS {
        let mut c = crate::platform::command("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        crate::platform::command("xdg-open")
    };
    cmd.arg(url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    Some(cmd)
}

/// Opens a link from a reply (see [`link_command`]). True if the opener started.
pub fn open_link(url: &str) -> bool {
    link_command(url).is_some_and(run_opener)
}

/// Starts the opener in a session of its own, so a browser it starts outlives LLM Panel and the
/// terminal it runs in, and reaps it off the UI thread (`xdg-open` can wait for that browser).
fn run_opener(mut cmd: std::process::Command) -> bool {
    crate::platform::desktop::allow_raise();
    match crate::platform::proc::spawn_session(&mut cmd) {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOT_OPENED: [&str; 21] = [
        "file:///etc/passwd",
        "FILE:///C:/Windows/System32/calc.exe",
        "javascript:alert(1)",
        "JavaScript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript:msgbox(1)",
        "ms-msdt:/id PCWDiagnostic",
        "steam://run/10",
        "ftp://example.com/",
        "about:blank",
        "\\\\server\\share\\x.exe",
        "C:\\Windows\\notepad.exe",
        "/etc/passwd",
        "relative/page.html",
        "#anchor",
        "",
        "https:example.com",
        "http:/\\evil.example",
        "mailto",
        "https://example.com/\nfile:///etc/passwd",
        "java\tscript:alert(1)",
    ];

    #[test]
    fn only_http_https_and_mailto_links_open() {
        for url in ["https://example.com/a?b=1&c=%20d#e", "http://localhost:8080/", "HTTPS://EXAMPLE.COM", "mailto:someone@example.com?subject=Hi"] {
            assert_eq!(openable(url).as_deref(), Some(url), "{url}");
        }
        for url in NOT_OPENED {
            assert_eq!(openable(url), None, "{url:?}");
            assert!(link_command(url).is_none(), "{url:?}");
            // nothing is started for it
            assert!(!open_link(url), "{url:?}");
        }
    }

    #[test]
    fn a_link_reaches_the_opener_as_one_plain_argument() {
        assert_eq!(openable("https://de.wikipedia.org/wiki/Köln").as_deref(), Some("https://de.wikipedia.org/wiki/K%C3%B6ln"));
        assert_eq!(openable(" https://a.example/x y\"z ").as_deref(), Some("https://a.example/x%20y%22z"));
        let cmd = link_command("https://example.com/?a=1&b=2,3").unwrap();
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        if crate::platform::WINDOWS {
            assert_eq!(cmd.get_program(), "rundll32");
            assert_eq!(args, ["url.dll,FileProtocolHandler", "https://example.com/?a=1&b=2,3"]);
        } else {
            assert_eq!(cmd.get_program(), "xdg-open");
            assert_eq!(args, ["https://example.com/?a=1&b=2,3"]);
        }
    }

    /// The real opener command, started the way a click starts it, with a stub `xdg-open` first on
    /// its PATH: the stub gets the URL as its only argument. Nothing opens on screen.
    #[cfg(unix)]
    #[test]
    fn a_click_hands_the_url_to_the_opener() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("lp-open-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("args");
        let stub = dir.join("xdg-open");
        std::fs::write(&stub, format!("#!/bin/sh\nprintf '%s\\n' \"$#\" \"$@\" end > '{}'\n", out.display())).unwrap();
        std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut cmd = link_command("mailto:a@example.com?subject=Hello World").unwrap();
        cmd.env("PATH", &dir);
        let started = run_opener(cmd);
        let t0 = std::time::Instant::now();
        let mut got = String::new();
        while !got.ends_with("end\n") && t0.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            got = std::fs::read_to_string(&out).unwrap_or_default();
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(started);
        assert_eq!(got, "1\nmailto:a@example.com?subject=Hello%20World\nend\n");
    }
}
