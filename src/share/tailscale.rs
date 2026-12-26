//! Tailscale on this computer, only looked at: its addresses, from the network interfaces, and the
//! devices' names, from `tailscale status --json`. Nothing of it is ever changed.
use crate::platform;
use serde_json::Value;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// An address of a tailnet: 100.64.0.0/10, or Tailscale's own IPv6 network.
pub fn in_tailnet(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(a) => u32::from(a) >> 22 == 0x6440_0000 >> 22,
        IpAddr::V6(_) => own_v6(a),
    }
}

/// fd7a:115c:a1e0::/48, which is Tailscale's alone.
fn own_v6(a: IpAddr) -> bool {
    matches!(a, IpAddr::V6(a) if u128::from(a) >> 80 == u128::from(Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 0)) >> 80)
}

/// How often this process turned to the real Tailscale, let through or not: a test's never may.
static LOOKS: AtomicUsize = AtomicUsize::new(0);

pub fn looks() -> usize {
    LOOKS.load(Ordering::SeqCst)
}

/// Whether HOME is the account's own home folder. In any other (every test's and try-out's, the
/// daemon's too) the real Tailscale is never looked at, so nothing can listen on its address.
pub fn own_home() -> bool {
    let real = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
    match (std::env::var("HOME"), platform::user::real_home()) {
        (Ok(h), Some(r)) => real(&h) == real(&r),
        (Err(_), _) => false,
        (_, None) => true,
    }
}

fn may_look() -> bool {
    LOOKS.fetch_add(1, Ordering::SeqCst);
    own_home()
}

/// This computer's own addresses in its tailnet; none while Tailscale is off.
pub fn addresses() -> Vec<IpAddr> {
    if !may_look() {
        return Vec::new();
    }
    of(&platform::net::addresses_by_interface())
}

/// 100.64.0.0/10 is also what some internet providers and other VPNs give out, so an address there
/// counts only on an interface that is Tailscale's: by its name, or by the IPv6 address beside it.
fn of(all: &[(String, IpAddr)]) -> Vec<IpAddr> {
    let its = |name: &str| name.starts_with(if platform::WINDOWS { "Tailscale" } else { "tailscale" }) || all.iter().any(|(n, a)| n == name && own_v6(*a));
    all.iter().filter(|(n, a)| in_tailnet(*a) && its(n)).map(|(_, a)| *a).collect()
}

/// The names Tailscale has for this computer ("pc.tail1234.ts.net", "" when unknown) and the
/// others ("laptop").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub own: String,
    pub devices: HashMap<IpAddr, String>,
}

/// Reads `tailscale status --json`.
pub fn names(json: &[u8]) -> Names {
    let v: Value = serde_json::from_slice(json).unwrap_or_default();
    let plain = |s: &str| s.len() < 254 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    let dns = |n: &Value| n["DNSName"].as_str().map(|s| s.trim_end_matches('.').to_string()).filter(|s| plain(s)).unwrap_or_default();
    let mut out = Names::default();
    // (without MagicDNS the name leads nowhere)
    if v["CurrentTailnet"]["MagicDNSEnabled"].as_bool() != Some(false) {
        out.own = dns(&v["Self"]);
    }
    for n in v["Peer"].as_object().into_iter().flat_map(|p| p.values()).chain([&v["Self"]]) {
        let name = match dns(n).split('.').next().unwrap_or_default() {
            "" => n["HostName"].as_str().unwrap_or_default().chars().filter(|c| !c.is_control()).take(60).collect(),
            s => s.to_string(),
        };
        if name.is_empty() {
            continue;
        }
        for a in n["TailscaleIPs"].as_array().into_iter().flatten().filter_map(|a| a.as_str()?.parse().ok()) {
            out.devices.insert(a, name.clone());
        }
    }
    out
}

/// The `tailscale` program: on the PATH, or on Windows where its installer puts it.
fn program() -> Option<std::path::PathBuf> {
    platform::sys::which("tailscale").or_else(|| {
        let p = std::path::PathBuf::from(std::env::var_os("ProgramFiles").filter(|_| platform::WINDOWS)?).join("Tailscale").join("tailscale.exe");
        p.is_file().then_some(p)
    })
}

/// Asks the `tailscale` program; `None` when there's none or it doesn't answer.
pub fn ask() -> Option<Names> {
    use std::io::Read;
    if !may_look() {
        return None;
    }
    let mut c = platform::command(program()?).args(["status", "--json"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = c.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.by_ref().take(8 << 20).read_to_end(&mut b);
        let _ = tx.send(b);
    });
    let b = rx.recv_timeout(Duration::from_secs(4));
    let _ = c.kill();
    let _ = c.wait();
    b.ok().filter(|b| !b.is_empty()).map(|b| names(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn only_tailscales_own_addresses_count() {
        for (a, yes) in [("100.64.0.1", true), ("100.127.255.254", true), ("100.63.255.255", false), ("100.128.0.1", false), ("192.168.1.4", false), ("127.0.0.1", false), ("fd7a:115c:a1e0::5", true), ("fd7a:115c:a1e1::5", false), ("::1", false)] {
            assert_eq!(in_tailnet(ip(a)), yes, "{a}");
        }
        let own = if platform::WINDOWS { "Tailscale" } else { "tailscale0" };
        let all: Vec<(String, IpAddr)> = [
            ("lo", "127.0.0.1"),
            ("eth0", "192.168.1.4"),
            // an internet provider's, and another VPN's
            ("ppp0", "100.70.1.1"),
            ("wg0", "100.90.1.1"),
            (own, "100.100.1.2"),
            (own, "fd7a:115c:a1e0::102"),
            (own, "fe80::1"),
            // Tailscale's under another name
            ("ts-lab", "100.101.1.2"),
            ("ts-lab", "fd7a:115c:a1e0::103"),
        ]
        .map(|(n, a)| (n.to_string(), ip(a)))
        .into();
        assert_eq!(of(&all), ["100.100.1.2", "fd7a:115c:a1e0::102", "100.101.1.2", "fd7a:115c:a1e0::103"].map(ip));
        assert!(of(&all[..4]).is_empty());
    }

    #[test]
    fn names_come_from_tailscales_status() {
        let j = br#"{"Self":{"HostName":"PC","DNSName":"pc.tail1234.ts.net.","TailscaleIPs":["100.100.1.2"]},"CurrentTailnet":{"MagicDNSEnabled":true},
            "Peer":{"k1":{"HostName":"Ann's Laptop","DNSName":"laptop.tail1234.ts.net.","TailscaleIPs":["100.100.1.3","fd7a:115c:a1e0::3"]},"k2":{"HostName":"tab\u0007let","DNSName":"","TailscaleIPs":["100.100.1.4"]}}}"#;
        let n = names(j);
        assert_eq!(n.own, "pc.tail1234.ts.net");
        assert_eq!((n.devices[&ip("fd7a:115c:a1e0::3")].as_str(), n.devices[&ip("100.100.1.4")].as_str()), ("laptop", "tablet"));
        assert_eq!(names(b"{\"Self\":{\"DNSName\":\"pc.x.\"},\"CurrentTailnet\":{\"MagicDNSEnabled\":false}}").own, "");
        assert_eq!(names(b"<html>"), Names::default());
    }
}
