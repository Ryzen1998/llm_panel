//! The user's own SearXNG server, as a search service: its address and user name in
//! `~/local-llm/web-search.json`, its password with the other keys ([`crate::keys::SEARXNG`]), kept
//! together with the server it was saved for: changed to another one, the address gets none.
//!
//! The password goes as HTTP Basic, over https, or over http only to a private address (this
//! computer, the local network, Tailscale). A name's addresses are looked up for each such request, and
//! the request goes to the ones that were checked.
use super::{No, REACH, REQUEST, Source, ask_with, held, tidy};
use crate::dsh::address::{self, Place};
use crate::{keys, platform};
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};


#[derive(Clone, PartialEq, Eq)]
pub struct Server {
    /// Without a slash at its end: `https://search.example/searxng`.
    pub url: String,
    pub user: String,
    pub password: Option<String>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Server({}, {:?}, password: {})", self.url, self.user, self.password.is_some())
    }
}

/// What to do with the saved password when the server is saved.
#[derive(Clone, PartialEq, Eq)]
pub enum Password {
    Keep,
    Set(String),
    Remove,
}

pub fn path() -> PathBuf {
    crate::store::root().join("web-search.json")
}

/// Changes, one at a time: the address and the password are two files.
static ONE: Mutex<()> = Mutex::new(());

/// The server set up, if there is one.
pub fn load() -> Result<Option<Server>, String> {
    let p = path();
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Couldn't read {}: {e}", p.display())),
    };
    let broken = || format!("Couldn't read {}: it isn't in the form LocalLM writes.", p.display());
    let v: Value = serde_json::from_str(&text).map_err(|_| broken())?;
    let Some(s) = v.get("searxng").filter(|s| !s.is_null()) else { return Ok(None) };
    let url = clean(s["url"].as_str().ok_or_else(broken)?).map_err(|_| broken())?;
    let user = s["user"].as_str().unwrap_or_default().to_string();
    let password = saved_password(&url)?;
    Ok(Some(Server { url, user, password }))
}

/// The password saved for the server at `url`, not one saved for another.
fn saved_password(url: &str) -> Result<Option<String>, String> {
    let Some(kept) = keys::one(keys::SEARXNG)? else { return Ok(None) };
    let v: Value = serde_json::from_str(&kept).unwrap_or_default();
    let mine = v["server"].as_str().is_some_and(|s| keys::same_server(s, url));
    Ok(v["password"].as_str().filter(|_| mine).map(str::to_string))
}

/// Saves the server, or says why it can't be one. Looks a name up when there's a password for plain
/// http, so not on a window's thread.
pub fn save(url: &str, user: &str, password: Password) -> Result<(), String> {
    let _one = held(&ONE);
    let url = clean(url)?;
    let user = user.trim();
    if user.contains(':') || user.chars().any(char::is_control) {
        return Err("The user name can't have a colon in it.".into());
    }
    let was = saved_password(&url)?;
    let now = match &password {
        Password::Keep => was.clone(),
        Password::Set(p) if p.is_empty() => None,
        Password::Set(p) if p.chars().any(char::is_control) || p.len() > 1024 => return Err("That can't be a password: it has a line end or a tab in it, or is too long.".into()),
        Password::Set(p) => Some(p.clone()),
        Password::Remove => None,
    };
    if now.is_some() && user.is_empty() {
        return Err("A password needs its user name.".into());
    }
    if now.is_some() && addresses(&url).is_err_and(|e| e == Unsafe::Public) {
        return Err(NOT_PLAIN.into());
    }
    // the password first: if that fails, nothing changed
    if now != was || now.is_none() {
        keys::set_raw(keys::SEARXNG, now.map(|p| json!({"server": origin(&url), "password": p}).to_string()))?;
    }
    let text = serde_json::to_string_pretty(&json!({"searxng": {"url": url, "user": user}})).map_err(|e| e.to_string())?;
    crate::mcp::write_private(&path(), format!("{text}\n").as_bytes())
}

pub fn remove() -> Result<(), String> {
    let _one = held(&ONE);
    keys::set_raw(keys::SEARXNG, None)?;
    match std::fs::remove_file(path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn't remove {}: {e}", path().display())),
        _ => Ok(()),
    }
}

const NOT_PLAIN: &str = "The password would go over the internet unprotected: this address is http and isn't private. Use https, or an address in your own network or Tailscale.";

/// The address as it's kept: http or https, no slash at the end, and no `/search` (people copy it from
/// their browser).
fn clean(url: &str) -> Result<String, String> {
    let url = url.trim();
    let url = if url.contains("://") || url.is_empty() { url.to_string() } else { format!("https://{url}") };
    if url.is_empty() {
        return Err("Type the server's address.".into());
    }
    if url.split(['?', '#']).next().unwrap_or_default().split_once("://").is_some_and(|(_, r)| r.split('/').next().unwrap_or_default().contains('@')) {
        return Err("Put the user name and the password in their own fields, not in the address.".into());
    }
    if !url.is_ascii() || url.contains(char::is_whitespace) || url.len() > 500 || matches!(address::place(&url), Place::Odd | Place::NoPage) {
        return Err("That isn't an address LocalLM can use. It looks like https://search.example.com".into());
    }
    let url = url.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/');
    Ok(url.strip_suffix("/search").unwrap_or(url).trim_end_matches('/').to_string())
}

/// Its scheme, host and port.
fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    format!("{scheme}://{}", rest.split('/').next().unwrap_or_default())
}

#[derive(Debug, PartialEq, Eq)]
enum Unsafe {
    Public,
    Nowhere,
}

/// Where a request with the password may go: `None`, wherever the name says (https checks who
/// answers); over http only these addresses, each of them private.
fn addresses(url: &str) -> Result<Option<Vec<SocketAddr>>, Unsafe> {
    let Some(rest) = url.get(..7).filter(|s| s.eq_ignore_ascii_case("http://")).map(|_| &url[7..]) else { return Ok(None) };
    let authority = rest.split('/').next().unwrap_or_default();
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => (h, p.parse().unwrap_or(80)),
        _ => (authority, 80),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let ips = match host.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => crate::app_net::lookup(host, port).unwrap_or_default(),
    };
    if ips.is_empty() {
        return Err(Unsafe::Nowhere);
    }
    if !ips.iter().all(|ip| is_private(*ip)) {
        return Err(Unsafe::Public);
    }
    Ok(Some(ips.into_iter().map(|ip| SocketAddr::new(ip, port)).collect()))
}

/// This computer, a private network's range, or Tailscale's (100.64.0.0/10, and its IPv6 one, which
/// is among the unique local addresses).
fn is_private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])),
        IpAddr::V6(v6) => v6.is_loopback() || v6.segments()[0] & 0xfe00 == 0xfc00,
    }
}

/// Answers with the addresses that were checked, whatever the name says by now.
#[derive(Debug)]
struct Checked(Vec<SocketAddr>);

impl Resolver for Checked {
    fn resolve(&self, _: &ureq::http::Uri, _: &ureq::config::Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut out = self.empty();
        for a in self.0.iter().take(16) {
            out.push(*a);
        }
        Ok(out)
    }
}

/// Why it gave nothing, and whether it's worth asking it again soon.
pub(super) struct Down {
    pub why: String,
    /// It's not there, or won't have us: that won't pass in a moment.
    pub quiet: bool,
}

pub(super) enum Said {
    Results(Vec<Source>),
    Stopped,
    Down(Down),
}

/// The desktop's language as SearXNG takes it: two or three small letters, and the country in two
/// capitals where there is one (`de-AT`). Its rule is strict: anything of another form (`de_AT`,
/// `zh-Hant`) is an HTTP 400. One it doesn't know is no trouble; an engine without the country gets the language alone.
/// `C`, `POSIX` and nothing are English.
fn language_of(locale: &str) -> String {
    let mut parts = locale.split(['.', '@']).next().unwrap_or_default().split(['_', '-']);
    let lang = parts.next().unwrap_or_default().to_ascii_lowercase();
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|b| b.is_ascii_lowercase()) {
        return "en".into();
    }
    // (a script may stand before it: `zh-Hant-TW`)
    match parts.find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic())) {
        Some(country) => format!("{lang}-{}", country.to_ascii_uppercase()),
        None => lang,
    }
}

pub(super) fn search(s: &Server, q: &str, max: usize, cancel: &Arc<AtomicBool>) -> Said {
    let down = |why: &str, quiet| Said::Down(Down { why: format!("your SearXNG server {why}"), quiet });
    let mut auth = None;
    let mut only = None;
    if let Some(p) = &s.password {
        use base64::Engine;
        only = match addresses(&s.url) {
            Ok(a) => a,
            Err(Unsafe::Nowhere) => return down("couldn't be found: its name has no address", true),
            Err(Unsafe::Public) => return down("would get the password over plain http on the internet, so it wasn't asked", true),
        };
        auth = Some(format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{}:{p}", s.user))));
    }
    let (url, q) = (format!("{}/search", s.url), q.to_string());
    // Without a language the server goes by its own country: results and their dates in that one's words
    // and digits. The header is for its limiter, which takes a request without one for a robot's.
    let lang = language_of(&platform::user::locale());
    let make = move |c: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>| match only {
        // (never through a proxy, which would get to see it)
        Some(a) => ureq::Agent::with_parts(c.proxy(None).build(), DefaultConnector::new(), Checked(a)),
        None => c.build().into(),
    };
    let r = ask_with(cancel, REQUEST, REACH, make, move |a| {
        let mut req = a.get(&url).query("q", &q).query("format", "json").query("language", &lang).header("Accept-Language", &lang).header("Accept", "application/json");
        if let Some(auth) = &auth {
            req = req.header("Authorization", auth);
        }
        req.call()
    });
    let (code, text) = match r {
        None => return Said::Stopped,
        Some(Err(what)) => return down(what, true),
        Some(Ok(r)) => r,
    };
    match code {
        200 => {}
        300..=399 => return down("sends searches on to another address: the one in Settings isn't quite right", true),
        401 if s.password.is_some() => return down("refused the user name or the password", true),
        401 => return down("wants a user name and a password", true),
        403 => return down("doesn't give its results as JSON: turn on the json format in SearXNG's settings.yml (search, formats)", true),
        404 => return down("has no search page at the address in Settings", true),
        429 => return down("got too many searches for its limiter: turn the limiter off in SearXNG's settings.yml (server, limiter)", true),
        500..=599 => return down(&format!("has a problem of its own (HTTP {code})"), true),
        n => return down(&format!("refused the search (HTTP {n})"), true),
    }
    match read(&text, max) {
        Ok(all) => Said::Results(all),
        Err(No::Why(why)) => down(&why, false),
        Err(_) => down("gave an answer that couldn't be read: is it SearXNG?", true),
    }
}

/// Its JSON. No results is an answer, but not when engines that should have looked failed.
fn read(text: &str, max: usize) -> Result<Vec<Source>, No> {
    let v: Value = serde_json::from_str(text).map_err(|_| No::Blocked)?;
    let all = v["results"].as_array().ok_or(No::Blocked)?;
    let s = |r: &Value, k: &str| r[k].as_str().unwrap_or_default().to_string();
    let out = tidy(all.iter().map(|r| Source { url: s(r, "url"), title: s(r, "title"), snippet: s(r, "content"), date: s(r, "publishedDate") }), max)
        .ok_or_else(|| No::Why("found only results without an address".into()))?;
    let failed = v["unresponsive_engines"].as_array().map_or(0, Vec::len);
    if out.is_empty() && failed > 0 {
        return Err(No::Why(format!("found nothing: {}", if failed == 1 { "one of its search engines didn't answer it".into() } else { format!("{failed} of its search engines didn't answer it") })));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_taken_as_people_write_it() {
        for (typed, kept) in [
            ("https://s.example", "https://s.example"),
            (" https://s.example/ ", "https://s.example"),
            ("s.example", "https://s.example"),
            ("https://s.example/searxng/", "https://s.example/searxng"),
            ("https://s.example/search?q=x&format=json", "https://s.example"),
            ("http://100.101.102.103:8888//", "http://100.101.102.103:8888"),
            ("http://[fd7a::1]:8888/", "http://[fd7a::1]:8888"),
            ("http://localhost:8888", "http://localhost:8888"),
        ] {
            assert_eq!(clean(typed).as_deref(), Ok(kept), "{typed}");
        }
        for bad in ["", "ftp://s.example", "https://u:p@s.example/", "https://", "https://a b", "http://2130706433", "https://s.example:99999", "https://s.example\\x"] {
            let e = clean(bad).unwrap_err();
            assert!(!e.contains("u:p"), "{e}");
        }
    }

    #[test]
    fn the_desktops_language_is_named_as_searxng_takes_it() {
        for (locale, sent) in [
            ("en_US.UTF-8", "en-US"),
            ("de_AT", "de-AT"),
            ("de", "de"),
            ("sr_RS@latin", "sr-RS"),
            ("ca_ES.UTF-8@valencia", "ca-ES"),
            ("fil_PH.UTF-8", "fil-PH"),
            ("zh-Hant-TW", "zh-TW"),
            ("zh-Hans", "zh"),
            ("es-419", "es"),
            ("pt-br", "pt-BR"),
            ("", "en"),
            ("C", "en"),
            ("C.UTF-8", "en"),
            ("POSIX", "en"),
            ("american", "en"),
            ("é_FR", "en"),
            ("&q=x", "en"),
        ] {
            assert_eq!(language_of(locale), sent, "{locale:?}");
        }
    }

    #[test]
    fn a_password_goes_over_https_or_to_a_private_address() {
        assert_eq!(addresses("https://s.example"), Ok(None));
        for u in ["http://127.0.0.1:8888", "http://10.0.0.5", "http://192.168.1.4/x", "http://172.20.0.1", "http://100.64.0.1:80", "http://100.127.1.1", "http://[::1]:8888", "http://[fd7a:115c:a1e0::1]"] {
            assert!(matches!(addresses(u), Ok(Some(a)) if a.len() == 1), "{u}");
        }
        for u in ["http://8.8.8.8", "HTTP://8.8.8.8/", "http://100.63.0.1", "http://100.128.0.1", "http://172.32.0.1", "http://[2606:4700::1]:8888", "http://169.254.169.254"] {
            assert_eq!(addresses(u), Err(Unsafe::Public), "{u}");
        }
        // looked up: this computer's own name
        assert!(matches!(addresses("http://localhost:8888"), Ok(Some(_))));
        let s = Server { url: "http://8.8.8.8".into(), user: "u".into(), password: Some("hunter2-secret".into()) };
        assert!(matches!(search(&s, "q", 5, &Arc::default()), Said::Down(d) if d.why.contains("plain http") && !d.why.contains("hunter2")));
        assert!(!format!("{s:?}").contains("hunter2"));
    }

    #[test]
    fn its_answer_is_read_and_failed_engines_are_told_from_no_results() {
        let r = r#"{"query":"q","results":[{"url":"https://a.example","title":"A","content":"c","publishedDate":"2026-03-04T00:00:00","engine":"x"},{"url":"https://b.example","title":"B","content":null,"publishedDate":null}],"unresponsive_engines":[["google","CAPTCHA"]]}"#;
        let all = read(r, 10).ok().unwrap();
        assert_eq!((all.len(), all[0].date.as_str(), all[1].snippet.as_str()), (2, "2026-03-04", ""));
        assert!(matches!(read(r#"{"results":[],"unresponsive_engines":[]}"#, 10), Ok(a) if a.is_empty()));
        assert!(matches!(read(r#"{"results":[]}"#, 10), Ok(a) if a.is_empty()));
        assert!(matches!(read(r#"{"results":[],"unresponsive_engines":[["a","timeout"],["b","CAPTCHA"]]}"#, 10), Err(No::Why(w)) if w.contains("2 of its")));
        for bad in ["", "<html>", "[]", "{}", "{\"results\":3}"] {
            assert!(matches!(read(bad, 10), Err(No::Blocked)), "{bad}");
        }
    }
}
