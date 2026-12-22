//! Where a `web_fetch` goes, for Plan mode: a page of the public internet is only read, but a GET to
//! this computer or the local network (a router's page, a program's own server) can act on something,
//! and dsh's fetcher asks nobody about it. The URL is read more strictly than a browser reads it: one
//! that could mean two things isn't taken for a public one.
use crate::app_net;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Public,
    /// This computer or the local network.
    Local,
    /// Written so that what it names isn't sure.
    Odd,
    /// Only its addresses will tell ([`look_up`]).
    Name(String, u16),
    /// Nothing `web_fetch` opens (it takes http and https only, and says so).
    NoPage,
}

/// What a name's addresses are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Public,
    Local,
    Nowhere,
}

pub fn place(url: &str) -> Place {
    let url = url.trim_matches(' ');
    // (a browser's parser drops tabs and line ends wherever they are, and reads `\` as `/`)
    if url.chars().any(|c| c.is_control()) {
        return Place::Odd;
    }
    let Some((scheme, rest)) = url.split_once(':') else { return Place::NoPage };
    let port = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return Place::NoPage,
    };
    let Some(rest) = rest.strip_prefix("//") else { return Place::Odd };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    if rest[end..].starts_with('\\') {
        return Place::Odd;
    }
    let authority = &rest[..end];
    if let Some(r) = authority.strip_prefix('[') {
        let Some((ip, after)) = r.split_once(']') else { return Place::Odd };
        return match ip.parse::<Ipv6Addr>() {
            Ok(ip) if after.is_empty() || port_of(after).is_some() => address(ip.into()),
            _ => Place::Odd,
        };
    }
    let (host, port) = match authority.split_once(':') {
        None => (authority, Some(port)),
        Some((h, "")) => (h, Some(port)),
        Some((h, p)) => (h, port_of(&format!(":{p}"))),
    };
    let (Some(port), Some(name)) = (port, app_net::host_name(host)) else { return Place::Odd };
    // a name whose last part is a number is an IPv4 address to a browser, in any of its old forms
    // (`127.1`, `2130706433`, `0x7f.0.0.1`): only the plain one is taken here
    let last = name.trim_end_matches('.').rsplit('.').next().unwrap_or_default();
    if last.starts_with("0x") || (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())) {
        return name.parse::<Ipv4Addr>().map_or(Place::Odd, |ip| address(ip.into()));
    }
    if app_net::local_name(&name) || !name.trim_end_matches('.').contains('.') {
        return Place::Local;
    }
    Place::Name(name, port)
}

fn port_of(s: &str) -> Option<u16> {
    let p = s.strip_prefix(':')?;
    p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok())?
}

fn address(ip: IpAddr) -> Place {
    if public(&[ip]) { Place::Public } else { Place::Local }
}

fn public(ips: &[IpAddr]) -> bool {
    app_net::internet_allows(ips, &crate::platform::net::local_networks())
}

/// Asks for the name's addresses: every one must be public. It can take a while.
pub fn look_up(name: &str, port: u16) -> Found {
    match app_net::lookup(name, port) {
        Ok(ips) if ips.is_empty() => Found::Nowhere,
        Ok(ips) if public(&ips) => Found::Public,
        Ok(_) => Found::Local,
        Err(_) => Found::Nowhere,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plainly_public_address_counts_as_public() {
        for u in ["http://8.8.8.8/", "https://1.1.1.1", "https://8.8.8.8:8443/x", "http://[2606:4700:4700::1111]/", " https://9.9.9.9/ "] {
            assert_eq!(place(u), Place::Public, "{u}");
        }
        assert_eq!(place("https://Example.com/a:b@c?d=http://127.0.0.1"), Place::Name("example.com".into(), 443));
        assert_eq!(place("http://example.com:8080"), Place::Name("example.com".into(), 8080));
        assert_eq!(place("HTTP://example.com.:/"), Place::Name("example.com.".into(), 80));
        for u in [
            "http://127.0.0.1/", "http://127.9.9.9:3000", "http://localhost", "http://LOCALHOST:8080/v1", "http://localhost.", "http://a.localhost/", "http://router/", "http://nas.local/",
            "http://192.168.1.1/reboot", "http://10.0.0.2", "http://172.16.0.1", "http://169.254.169.254/latest", "http://0.0.0.0", "http://100.64.0.1", "http://[::1]:80/", "http://[::]/",
            "http://[fe80::1]/", "http://[fd00::1]/", "http://[::ffff:127.0.0.1]/", "http://[64:ff9b::7f00:1]/",
        ] {
            assert_eq!(place(u), Place::Local, "{u}");
        }
        for u in [
            "http://2130706433/", "http://127.1", "http://0x7f.0.0.1", "http://0x7f000001/", "http://0177.0.0.1", "http://127.0.0.1./", "http://user@127.0.0.1/", "http://example.com@127.0.0.1/", "http://example.com\\@127.0.0.1/",
            "http:\\\\127.0.0.1", "http:/127.0.0.1", "http:127.0.0.1", "http:///127.0.0.1", "ht\ntp://127.0.0.1", "http://127.0.0.1\t/", "http://%31%32%37.0.0.1/", "http://１２７.0.0.1/", "http://127。0。0。1/",
            "http://[::1%25lo]/", "http://[::1", "http://example.com:99999/", "http://example.com:80a/", "http://", "http://b\u{fc}cher.example/",
        ] {
            assert_eq!(place(u), Place::Odd, "{u}");
        }
        for u in ["", "example.com", "file:///etc/passwd", "ftp://127.0.0.1", "javascript:alert(1)"] {
            assert_eq!(place(u), Place::NoPage, "{u}");
        }
    }

    #[test]
    fn a_names_addresses_decide() {
        // (the hosts file knows this one, with no network)
        assert_eq!(look_up("localhost", 80), Found::Local);
    }
}
