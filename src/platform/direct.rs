//! Requests to this computer never go through a proxy. With `HTTPS_PROXY` or `HTTP_PROXY` set and no
//! `NO_PROXY`, everything goes to the proxy, the local model server's address too, which means another
//! computer there. So each program adds this computer to `NO_PROXY` as it starts: for its own
//! requests, and for the tools it opens (OpenCode, Aider), which talk to the same server.

/// This computer's names, as `NO_PROXY` has them (an address with a port goes by its host).
const HERE: [&str; 5] = ["localhost", "127.0.0.1", "::1", "[::1]", "127.*"];

/// `NO_PROXY` with this computer in it: what it was, then what it lacks.
pub fn with_here(was: &str) -> String {
    let mut all: Vec<&str> = was.split(',').map(str::trim).filter(|w| !w.is_empty()).collect();
    // (everything goes without a proxy already, and some programs know `*` only by itself)
    if all.contains(&"*") {
        return "*".into();
    }
    for h in HERE {
        if !all.iter().any(|w| w.eq_ignore_ascii_case(h)) {
            all.push(h);
        }
    }
    all.join(",")
}

/// Puts this computer into `NO_PROXY` and `no_proxy` when a proxy is set. Call it first thing in
/// `main`, before any thread starts.
pub fn init() {
    let set = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    if !["ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"].iter().any(|k| set(k).is_some()) {
        return;
    }
    let (upper, lower) = (set("NO_PROXY"), set("no_proxy"));
    for (k, was) in [("NO_PROXY", upper.as_ref().or(lower.as_ref())), ("no_proxy", lower.as_ref().or(upper.as_ref()))] {
        // SAFETY: no other thread runs yet (see above).
        unsafe { std::env::set_var(k, with_here(was.map_or("", |v| v))) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_joins_no_proxy_once() {
        assert_eq!(with_here(""), "localhost,127.0.0.1,::1,[::1],127.*");
        assert_eq!(with_here("corp.example, LOCALHOST"), "corp.example,LOCALHOST,127.0.0.1,::1,[::1],127.*");
        assert_eq!(with_here(&with_here("a")), with_here("a"));
        assert_eq!(with_here("a, *"), "*");
    }
}
