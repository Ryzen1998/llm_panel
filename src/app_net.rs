//! The internet for installed apps that have it on (`artifact_apps::Manifest::internet`).
//!
//! The app's web engine sends every connection, loopback included, to a small proxy in the app's
//! own process. The proxy opens tunnels (HTTP CONNECT) to the public internet only: never to this
//! computer, the local network or any other address that isn't public, whatever name led there.
//! A name is looked up once; if any address it gives isn't public the tunnel is refused, and
//! otherwise it goes to an address that was checked, so a name that changes its answer (DNS
//! rebinding) can't lead anywhere else. This computer's own addresses and the networks it reaches
//! directly count as local too, public or not (its global IPv6 addresses and their network, say).
//!
//! Only CONNECT, so only https and wss: an app's page is a secure context, and plain http or ws
//! from it is mixed content the web engine blocks anyway.
//!
//! An app with the internet off never has this proxy: its web engine keeps the artifact pane's
//! dead proxy. Nor does the chat's artifact pane. Turning the internet off in an app that has the
//! proxy refuses new tunnels and cuts the open ones at once ([`Proxy::set_open`]).
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// How long a client may take to send a request's head, and how long it may be.
const HEAD_WAIT: Duration = Duration::from_secs(10);
const HEAD_MAX: usize = 8 * 1024;
/// How long connecting to one address may take: shorter while other addresses are left to try.
const CONNECT_WAIT: Duration = Duration::from_secs(10);
const CONNECT_WAIT_MORE: Duration = Duration::from_secs(4);
/// Connections handled at once, at most (a web engine keeps a few dozen open).
const CONNECTIONS_MAX: usize = 256;
/// A network of this computer's with a shorter prefix (a VPN's route to everything, a default
/// route with no gateway) counts as its address alone: it says nothing about what's local.
const V4_PREFIX_MIN: u8 = 16;
const V6_PREFIX_MIN: u8 = 32;
/// Names that only ever mean this computer or the local network, refused before any lookup (a
/// `.local` lookup asks the whole local network).
const LOCAL_NAMES: [&str; 5] = ["localhost", "local", "home.arpa", "internal", "lan"];

/// Why the proxy refused a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The address, or one of those the name gave, is this computer, the local network, or not
    /// on the public internet.
    Local,
    /// The app's internet was turned off.
    Off,
    /// Not a tunnel: plain http, or another method than CONNECT.
    NotTunnel,
    /// Not a request the proxy understands.
    Malformed,
}

/// What the proxy did with a connection: a refusal shows in the app's window, and tests read them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A tunnel opened. `target` is what the web engine asked for (`host:port`), `to` where it went.
    Opened { target: String, to: SocketAddr },
    Refused { target: String, why: Why },
    /// The name didn't resolve, or nothing answered at its addresses.
    Failed { target: String },
}

type Lookup = dyn Fn(&str, u16) -> io::Result<Vec<IpAddr>> + Send + Sync;
type Allow = dyn Fn(&[IpAddr]) -> bool + Send + Sync;
type Sink = dyn Fn(&Event) + Send + Sync;

/// How the proxy finds a name's addresses and which addresses it may connect to: the real ones
/// ([`Rules::internet`]), or a test's.
struct Rules {
    lookup: Box<Lookup>,
    allow: Box<Allow>,
    head_wait: Duration,
}

impl Rules {
    fn internet() -> Rules {
        Rules {
            lookup: Box::new(lookup),
            allow: Box::new(|ips| internet_allows(ips, &crate::platform::net::local_networks())),
            head_wait: HEAD_WAIT,
        }
    }
}

struct Shared {
    rules: Rules,
    on_event: Box<Sink>,
    open: AtomicBool,
    stopped: AtomicBool,
    connections: AtomicUsize,
    /// Each open tunnel's two sockets, so that turning the internet off can cut them.
    tunnels: Mutex<HashMap<u64, [TcpStream; 2]>>,
    next: AtomicU64,
}

impl Shared {
    fn tunnels(&self) -> MutexGuard<'_, HashMap<u64, [TcpStream; 2]>> {
        self.tunnels.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A running proxy. It stops when dropped.
pub struct Proxy {
    port: u16,
    shared: Arc<Shared>,
}

impl Proxy {
    /// Its port on 127.0.0.1, for the web engine's `--proxy-server`.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Lets tunnels through again, or refuses new ones and cuts those open.
    pub fn set_open(&self, open: bool) {
        // under the same lock a tunnel is added with, so none slips in as it closes
        let tunnels = self.shared.tunnels();
        self.shared.open.store(open, SeqCst);
        if !open {
            for [a, b] in tunnels.values() {
                let _ = a.shutdown(Shutdown::Both);
                let _ = b.shutdown(Shutdown::Both);
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.shared.open.load(SeqCst)
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.set_open(false);
        self.shared.stopped.store(true, SeqCst);
        // wakes the loop that takes connections, which then ends
        let _ = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), Duration::from_secs(1));
    }
}

/// Starts the proxy with the real rules. `on_event` hears of every tunnel and refusal, on the
/// proxy's threads.
pub fn start(on_event: impl Fn(&Event) + Send + Sync + 'static) -> io::Result<Proxy> {
    start_with(Rules::internet(), Box::new(on_event))
}

fn start_with(rules: Rules, on_event: Box<Sink>) -> io::Result<Proxy> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let shared = Arc::new(Shared {
        rules,
        on_event,
        open: AtomicBool::new(true),
        stopped: AtomicBool::new(false),
        connections: AtomicUsize::new(0),
        tunnels: Mutex::new(HashMap::new()),
        next: AtomicU64::new(0),
    });
    let s = shared.clone();
    std::thread::Builder::new().name("app-net".into()).spawn(move || {
        for conn in listener.incoming() {
            if s.stopped.load(SeqCst) {
                break;
            }
            let Ok(conn) = conn else {
                // out of files, say: don't spin
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            // too many at once: this one is closed unanswered
            if s.connections.load(SeqCst) >= CONNECTIONS_MAX {
                continue;
            }
            let slot = Slot::take(&s);
            let _ = std::thread::Builder::new().name("app-net-conn".into()).spawn(move || serve(&slot.0, conn));
        }
    })?;
    Ok(Proxy { port, shared })
}

/// A connection being handled, counted until it ends (panics included).
struct Slot(Arc<Shared>);

impl Slot {
    fn take(s: &Arc<Shared>) -> Slot {
        s.connections.fetch_add(1, SeqCst);
        Slot(s.clone())
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, SeqCst);
    }
}

fn serve(s: &Shared, mut client: TcpStream) {
    let _ = client.set_read_timeout(Some(s.rules.head_wait));
    let _ = client.set_write_timeout(Some(s.rules.head_wait));
    let (head, rest) = match read_head(&mut client) {
        Ok(h) => h,
        // a web engine opens connections ahead of need and may close them unused: nothing to say
        Err(HeadError::Nothing) => return,
        Err(HeadError::TooBig) => return answer(&mut client, "431 Request Header Fields Too Large", ""),
    };
    let line = String::from_utf8_lossy(head.split(|&b| b == b'\n').next().unwrap_or_default()).trim_end().to_string();
    let parts: Vec<&str> = line.split(' ').collect();
    let refuse = |client: &mut TcpStream, target: &str, why: Why| {
        (s.on_event)(&Event::Refused { target: target.to_string(), why });
        let (status, body) = match why {
            Why::Local => ("403 Forbidden", "LocalLM: apps can't reach this computer or the local network.\n"),
            Why::Off => ("403 Forbidden", "LocalLM: this app's internet is off.\n"),
            Why::NotTunnel => ("405 Method Not Allowed", "LocalLM: apps reach the internet over https and wss only.\n"),
            Why::Malformed => ("400 Bad Request", ""),
        };
        answer(client, status, body);
    };
    let [method, target, version] = parts[..] else { return refuse(&mut client, "", Why::Malformed) };
    if !version.starts_with("HTTP/1.") {
        return refuse(&mut client, "", Why::Malformed);
    }
    if method != "CONNECT" {
        return refuse(&mut client, target, Why::NotTunnel);
    }
    let Some((host, port)) = parse_target(target) else { return refuse(&mut client, target, Why::Malformed) };
    if !s.open.load(SeqCst) {
        return refuse(&mut client, target, Why::Off);
    }
    let ips: Vec<IpAddr> = match host {
        Host::Ip(ip) => vec![ip.to_canonical()],
        Host::Name(name) if local_name(&name) => return refuse(&mut client, target, Why::Local),
        Host::Name(name) => match (s.rules.lookup)(&name, port) {
            Ok(found) => {
                let mut ips: Vec<IpAddr> = Vec::new();
                for ip in found.into_iter().map(|ip| ip.to_canonical()) {
                    if !ips.contains(&ip) {
                        ips.push(ip);
                    }
                }
                ips
            }
            Err(_) => Vec::new(),
        },
    };
    if ips.is_empty() {
        (s.on_event)(&Event::Failed { target: target.to_string() });
        return answer(&mut client, "502 Bad Gateway", &format!("LocalLM: couldn't find {target}.\n"));
    }
    // every address, before connecting to any
    if !(s.rules.allow)(&ips) {
        return refuse(&mut client, target, Why::Local);
    }
    let mut upstream = None;
    let mut timed_out = false;
    for (i, ip) in ips.iter().enumerate() {
        let wait = if i + 1 < ips.len() { CONNECT_WAIT_MORE } else { CONNECT_WAIT };
        match TcpStream::connect_timeout(&SocketAddr::new(*ip, port), wait) {
            Ok(u) => {
                upstream = Some(u);
                break;
            }
            Err(e) => timed_out = e.kind() == io::ErrorKind::TimedOut,
        }
    }
    let Some(mut upstream) = upstream else {
        (s.on_event)(&Event::Failed { target: target.to_string() });
        let status = if timed_out { "504 Gateway Timeout" } else { "502 Bad Gateway" };
        return answer(&mut client, status, &format!("LocalLM: couldn't reach {target}.\n"));
    };
    let to = upstream.peer_addr().unwrap_or_else(|_| SocketAddr::new(ips[0], port));
    let id = s.next.fetch_add(1, SeqCst);
    {
        let mut tunnels = s.tunnels();
        // turned off while this one looked up or connected
        if !s.open.load(SeqCst) {
            drop(tunnels);
            return refuse(&mut client, target, Why::Off);
        }
        let (Ok(a), Ok(b)) = (client.try_clone(), upstream.try_clone()) else { return };
        tunnels.insert(id, [a, b]);
    }
    let _ = client.set_read_timeout(None);
    let _ = client.set_write_timeout(None);
    let started = client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").is_ok() && (rest.is_empty() || upstream.write_all(&rest).is_ok());
    if started {
        (s.on_event)(&Event::Opened { target: target.to_string(), to });
        relay(client, upstream);
    }
    s.tunnels().remove(&id);
}

/// Copies both ways until both sides are done; each side's end is passed on as the other's.
fn relay(client: TcpStream, upstream: TcpStream) {
    let (Ok(mut c2), Ok(mut u2)) = (client.try_clone(), upstream.try_clone()) else { return };
    let back = std::thread::Builder::new().name("app-net-back".into()).spawn(move || {
        let _ = io::copy(&mut u2, &mut c2);
        let _ = c2.shutdown(Shutdown::Write);
    });
    let (mut c, mut u) = (client, upstream);
    let _ = io::copy(&mut c, &mut u);
    let _ = u.shutdown(Shutdown::Write);
    if let Ok(t) = back {
        let _ = t.join();
    }
}

enum HeadError {
    Nothing,
    TooBig,
}

/// A request's head, up to its blank line, and whatever came after it.
fn read_head(c: &mut TcpStream) -> Result<(Vec<u8>, Vec<u8>), HeadError> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        let n = match c.read(&mut chunk) {
            Ok(0) | Err(_) => return Err(HeadError::Nothing),
            Ok(n) => n,
        };
        let from = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf[from..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = from + i + 4;
            if end > HEAD_MAX {
                return Err(HeadError::TooBig);
            }
            return Ok((buf[..end].to_vec(), buf[end..].to_vec()));
        }
        if buf.len() > HEAD_MAX {
            return Err(HeadError::TooBig);
        }
    }
}

fn answer(c: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = c.flush();
    let _ = c.shutdown(Shutdown::Write);
    // takes what the client still sends until it closes (half a second at most after the last of
    // it): closing with unread data would reset the connection, and the answer could be lost
    let _ = c.set_read_timeout(Some(Duration::from_millis(500)));
    let mut sink = [0u8; 4096];
    let mut total = 0usize;
    while let Ok(n) = c.read(&mut sink) {
        total += n;
        if n == 0 || total > 1 << 20 {
            break;
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Host {
    Name(String),
    Ip(IpAddr),
}

/// The host and port of a CONNECT's target: `name:port`, `1.2.3.4:port` or `[v6]:port`.
fn parse_target(t: &str) -> Option<(Host, u16)> {
    let (host, port) = if let Some(r) = t.strip_prefix('[') {
        // no zone (`%eth0`): Rust's parser refuses one
        let (h, p) = r.split_once("]:")?;
        (Host::Ip(IpAddr::V6(h.parse().ok()?)), p)
    } else {
        let (h, p) = t.rsplit_once(':')?;
        if h.contains(':') {
            return None;
        }
        match h.parse::<Ipv4Addr>() {
            Ok(ip) => (Host::Ip(IpAddr::V4(ip)), p),
            Err(_) => (Host::Name(host_name(h)?), p),
        }
    };
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let port: u16 = port.parse().ok()?;
    (port != 0).then_some((host, port))
}

/// A host name as DNS has it (a web engine sends internationalised names in their ASCII form).
pub(crate) fn host_name(h: &str) -> Option<String> {
    let h = h.to_ascii_lowercase();
    let ok = !h.is_empty()
        && h.len() <= 253
        && !h.starts_with('.')
        && !h.contains("..")
        && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_');
    ok.then_some(h)
}

/// Whether a name can only mean this computer or the local network.
pub(crate) fn local_name(name: &str) -> bool {
    let bare = name.trim_end_matches('.');
    LOCAL_NAMES.iter().any(|n| bare == *n || bare.ends_with(&format!(".{n}")))
}

/// Every address a name has, as the system finds them (hosts file, DNS…).
pub(crate) fn lookup(name: &str, port: u16) -> io::Result<Vec<IpAddr>> {
    Ok((name, port).to_socket_addrs()?.map(|a| a.ip()).collect())
}

/// Whether every address is public and none is this computer's or on a network it reaches
/// directly (`nets`: addresses with their prefix lengths).
pub(crate) fn internet_allows(ips: &[IpAddr], nets: &[(IpAddr, u8)]) -> bool {
    !ips.is_empty() && ips.iter().all(|&ip| is_public(ip) && !nets.iter().any(|&(net, len)| same_network(ip, net, len)))
}

/// Whether `a` is on the network of `net` with prefix length `len` (a short prefix counts as the
/// address alone, see [`V4_PREFIX_MIN`]).
fn same_network(a: IpAddr, net: IpAddr, len: u8) -> bool {
    match (plain(a), net.to_canonical()) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let len = u32::from(if len < V4_PREFIX_MIN { 32 } else { len.min(32) });
            let mask = u32::MAX << (32 - len);
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let len = u32::from(if len < V6_PREFIX_MIN { 128 } else { len.min(128) });
            let mask = u128::MAX << (128 - len);
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
}

/// The IPv4 address an IPv6 one carries (mapped, or behind NAT64's well-known prefix, which is how
/// IPv6-only networks reach IPv4 sites); any other address as it is.
fn plain(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) if v6.segments()[..6] == [0x64, 0xff9b, 0, 0, 0, 0] => {
            let [.., a, b, c, d] = v6.octets();
            Ipv4Addr::new(a, b, c, d).into()
        }
        ip => ip,
    }
}

/// Whether `ip` is on the public internet: not this computer, and not a private, shared,
/// link-local, documentation, benchmarking, multicast or reserved range, in IPv4 or IPv6. An
/// IPv4 address inside IPv6 (mapped, or NAT64's well-known prefix) counts as the IPv4 address.
pub fn is_public(ip: IpAddr) -> bool {
    match plain(ip) {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0 // "this network"
        || a == 10 // private
        || (a == 100 && (64..128).contains(&b)) // shared: carrier NAT, Tailscale
        || a == 127 // loopback
        || (a == 169 && b == 254) // link-local, clouds' metadata
        || (a == 172 && (16..32).contains(&b)) // private
        || (a == 192 && b == 0 && (c == 0 || c == 2)) // protocol assignments, documentation
        || (a == 192 && b == 88 && c == 99) // 6to4 relays
        || (a == 192 && b == 168) // private
        || (a == 198 && (18..20).contains(&b)) // benchmarking
        || (a == 198 && b == 51 && c == 100) // documentation
        || (a == 203 && b == 0 && c == 113) // documentation
        || a >= 224) // multicast, reserved, broadcast
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // global unicast only (2000::/3), less protocol assignments (Teredo among them),
    // documentation (both ranges) and 6to4
    s[0] & 0xe000 == 0x2000
        && !(s[0] == 0x2001 && s[1] < 0x200)
        && !(s[0] == 0x2001 && s[1] == 0xdb8)
        && s[0] != 0x2002
        && !(s[0] == 0x3fff && s[1] < 0x1000)
}

/// Whether an app with the internet on may ask for `url` (its web engine's interceptor asks; the
/// proxy decides for real): https and wss only, to a name or a public address, never one of the
/// names that only mean this computer or the local network.
pub fn web_request_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("wss://")) else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host_port.strip_prefix('[') {
        Some(r) => match r.split_once(']') {
            Some((h, _)) => h,
            None => return false,
        },
        None => host_port.split(':').next().unwrap_or(""),
    };
    if host.is_empty() {
        return false;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_public(ip);
    }
    host_name(host).is_some_and(|h| !local_name(&h))
}

/// The rules (CSP) of an app's page with the internet on: the artifact pane's, with https added
/// to what the page may load (scripts, styles, pictures, fonts, sound and video) and https and
/// wss to what it may connect to. Frames stay on the app's own origin, `data:` and `blob:`;
/// forms and plugins stay off. `own` is the app's origin's scheme source (`lpart:`).
pub fn internet_csp(own: &str) -> String {
    format!(
        "default-src 'self' {own} data: blob: 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval' https:; \
         connect-src 'self' {own} data: blob: https: wss:; frame-src 'self' {own} data: blob:; \
         form-action 'none'; base-uri 'self'; object-src 'none'"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn only_public_internet_addresses_count_as_public() {
        for p in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.215.14",
            "100.63.255.255",
            "100.128.0.0",
            "172.15.255.255",
            "172.32.0.0",
            "192.167.255.255",
            "192.169.0.0",
            "198.17.255.255",
            "198.20.0.0",
            "223.255.255.255",
            "2606:4700::1111",
            "2a00:1450:4001::1",
            "2001:4860:4860::8888",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
        ] {
            assert!(is_public(ip(p)), "{p} is public");
        }
        for n in [
            "0.0.0.0",
            "0.1.2.3",
            "10.1.2.3",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "127.255.255.254",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.19.255.255",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "239.255.255.250",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.1",
            "::127.0.0.1",
            "64:ff9b::7f00:1",
            "64:ff9b::c0a8:101",
            "64:ff9b:1::1",
            "100::1",
            "fe80::1",
            "fec0::1",
            "fc00::1",
            "fd12:3456::1",
            "ff02::1",
            "2001::1",
            "2001:1ff::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff::1",
            "4000::1",
        ] {
            assert!(!is_public(ip(n)), "{n} is not public");
        }
    }

    #[test]
    fn this_computers_networks_count_as_local() {
        let nets = [
            (ip("2a01:4f8:c0c:1234::7"), 64),
            (ip("81.2.69.160"), 24),
            // a default route with no gateway, a VPN's route to all of IPv6: their address alone
            (ip("0.0.0.0"), 0),
            (ip("2000::"), 3),
        ];
        assert!(!internet_allows(&[ip("2a01:4f8:c0c:1234::99")], &nets));
        assert!(internet_allows(&[ip("2a01:4f8:c0c:1235::99")], &nets));
        assert!(!internet_allows(&[ip("81.2.69.7")], &nets));
        assert!(internet_allows(&[ip("81.2.70.7")], &nets));
        assert!(internet_allows(&[ip("1.1.1.1"), ip("2606:4700::1111")], &nets));
        assert!(!internet_allows(&[ip("1.1.1.1"), ip("81.2.69.7")], &nets), "one local address refuses all");
        assert!(!internet_allows(&[], &nets));

        // this computer's own: none is reachable, public or not
        let real = crate::platform::net::local_networks();
        if !crate::platform::sys::under_wine() {
            assert!(real.iter().any(|(ip, _)| ip.is_loopback()), "{real:?}");
        }
        for (ip, _) in &real {
            assert!(!internet_allows(&[*ip], &real), "{ip} of {real:?}");
        }
        // and the system's own lookup of localhost
        let found = lookup("localhost", 443).unwrap();
        assert!(!found.is_empty() && !internet_allows(&found, &real), "{found:?}");
    }

    #[test]
    fn connect_targets_are_read_strictly() {
        let name = |s: &str| Some((Host::Name(s.into()), 443));
        assert_eq!(parse_target("example.com:443"), name("example.com"));
        assert_eq!(parse_target("Cdn.Example.COM:443"), name("cdn.example.com"));
        assert_eq!(parse_target("xn--bcher-kva.example:443"), name("xn--bcher-kva.example"));
        assert_eq!(parse_target("1.2.3.4:8443"), Some((Host::Ip(ip("1.2.3.4")), 8443)));
        assert_eq!(parse_target("[2606:4700::1111]:443"), Some((Host::Ip(ip("2606:4700::1111")), 443)));
        assert_eq!(parse_target("[::ffff:127.0.0.1]:443"), Some((Host::Ip(ip("::ffff:127.0.0.1")), 443)));
        for bad in [
            "example.com",
            "example.com:",
            "example.com:0",
            "example.com:65536",
            "example.com:+443",
            "example.com:44 3",
            ":443",
            "[fe80::1%eth0]:443",
            "[fe80::1%25eth0]:443",
            "2606:4700::1111:443",
            "[2606:4700::1111]443",
            "exa mple.com:443",
            "example..com:443",
            ".example.com:443",
            "ex/ample.com:443",
            "user@example.com:443",
        ] {
            assert_eq!(parse_target(bad), None, "{bad}");
        }
        for local in ["localhost", "LOCALHOST.", "app.localhost", "printer.local", "nas.home.arpa", "router.lan", "db.internal"] {
            assert!(local_name(&local.to_ascii_lowercase()), "{local}");
        }
        for not in ["localhost.example.com", "local.example", "lan.example.org", "internal.example"] {
            assert!(!local_name(not), "{not}");
        }
    }

    #[test]
    fn pages_may_ask_for_https_and_wss_on_the_internet_only() {
        for ok in [
            "https://cdn.jsdelivr.net/npm/x@1/x.js",
            "https://fonts.gstatic.com/s/inter.woff2",
            "wss://echo.example.org/socket",
            "https://user@example.com:8443/?q=1#f",
            "https://[2606:4700::1111]/",
            "https://93.184.215.14/",
        ] {
            assert!(web_request_allowed(ok), "{ok}");
        }
        for no in [
            "http://example.com/",
            "ws://example.com/",
            "ftp://example.com/",
            "https://localhost/",
            "https://app.localhost:8080/",
            "https://127.0.0.1:8080/v1/models",
            "https://[::1]/",
            "https://[::ffff:7f00:1]/",
            "https://192.168.1.1/",
            "https://printer.local/",
            "https://169.254.169.254/latest/meta-data/",
            "https://[fd00::1]/",
            "https:///nohost",
            "https://[::1/",
            "lpart://localhost/a/x/",
            "data:text/html,x",
        ] {
            assert!(!web_request_allowed(no), "{no}");
        }
    }

    #[test]
    fn an_app_pages_rules_open_https_and_wss_and_nothing_else() {
        let csp = internet_csp("lpart:");
        let rule = |name: &str| csp.split("; ").find(|r| r.starts_with(name)).unwrap().to_string();
        assert!(rule("default-src").ends_with(" https:") && !rule("default-src").contains("http:"), "{csp}");
        assert_eq!(rule("connect-src"), "connect-src 'self' lpart: data: blob: https: wss:");
        assert_eq!(rule("frame-src"), "frame-src 'self' lpart: data: blob:");
        assert!(csp.contains("form-action 'none'") && csp.contains("object-src 'none'") && csp.contains("base-uri 'self'"), "{csp}");
        assert!(!csp.contains("ws:;") && !csp.contains(" ws: ") && !csp.contains('*'), "{csp}");
    }

    /// A listener on 127.0.0.1 that counts who reaches it: it must hear nothing.
    struct Canary {
        port: u16,
        hits: Arc<AtomicUsize>,
    }

    fn canary() -> Canary {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for c in l.incoming() {
                if c.is_ok() {
                    h.fetch_add(1, SeqCst);
                }
            }
        });
        Canary { port, hits }
    }

    /// A server on 127.0.0.1 that sends back what it gets.
    fn echo() -> u16 {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut r = c.try_clone().unwrap();
                    let mut w = c;
                    let _ = io::copy(&mut r, &mut w);
                });
            }
        });
        port
    }

    fn events() -> (Box<Sink>, Arc<Mutex<Vec<Event>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        (Box::new(move |e: &Event| s.lock().unwrap().push(e.clone())), seen)
    }

    /// Sends `head` and returns the answer's status line (without its line end) and the stream,
    /// after the answer's head.
    fn ask(port: u16, head: &str) -> (String, TcpStream) {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        s.write_all(head.as_bytes()).unwrap();
        let mut got = Vec::new();
        let mut b = [0u8; 1];
        while !got.ends_with(b"\r\n\r\n") {
            match s.read(&mut b) {
                Ok(1) => got.push(b[0]),
                _ => break,
            }
        }
        let text = String::from_utf8_lossy(&got).to_string();
        (text.lines().next().unwrap_or("").to_string(), s)
    }

    fn connect(port: u16, target: &str) -> (String, TcpStream) {
        ask(port, &format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"))
    }

    #[test]
    fn this_computer_and_the_local_network_are_refused_and_never_reached() {
        let c = canary();
        let (sink, seen) = events();
        let p = start_with(Rules::internet(), sink).unwrap();
        let port = c.port;
        for target in [
            format!("127.0.0.1:{port}"),
            format!("127.0.0.2:{port}"),
            format!("localhost:{port}"),
            format!("LocalHost.:{port}"),
            format!("app.localhost:{port}"),
            format!("[::1]:{port}"),
            format!("[::ffff:127.0.0.1]:{port}"),
            format!("[::ffff:7f00:1]:{port}"),
            format!("0.0.0.0:{port}"),
            format!("10.0.0.1:{port}"),
            format!("192.168.1.1:{port}"),
            format!("[fe80::1]:{port}"),
            format!("[fd00::1]:{port}"),
            format!("printer.local:{port}"),
            format!("nas.home.arpa:{port}"),
            "169.254.169.254:80".to_string(),
        ] {
            let (status, _) = connect(p.port(), &target);
            assert_eq!(status, "HTTP/1.1 403 Forbidden", "{target}");
        }
        // numbers the system's lookup reads as addresses: never through (refused, or not found
        // where the lookup doesn't read them so)
        for target in [format!("127.1:{port}"), format!("2130706433:{port}"), format!("0x7f.1:{port}")] {
            let (status, _) = connect(p.port(), &target);
            assert!(status.starts_with("HTTP/1.1 4") || status.starts_with("HTTP/1.1 502"), "{target}: {status}");
        }
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(c.hits.load(SeqCst), 0, "the listener heard someone");
        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|e| !matches!(e, Event::Opened { .. })), "{seen:?}");
        assert!(seen.contains(&Event::Refused { target: format!("[::1]:{port}"), why: Why::Local }), "{seen:?}");
    }

    #[test]
    fn a_name_that_leads_to_this_computer_is_refused_whatever_else_it_gives() {
        let c = canary();
        let lookups = Arc::new(AtomicUsize::new(0));
        let l = lookups.clone();
        let rules = Rules {
            lookup: Box::new(move |name, _| {
                l.fetch_add(1, SeqCst);
                match name {
                    // DNS rebinding: a public name whose answer is this computer
                    "rebind.example" => Ok(vec![ip("127.0.0.1")]),
                    "rebind6.example" => Ok(vec![ip("::1")]),
                    "mapped.example" => Ok(vec![ip("::ffff:127.0.0.1")]),
                    "lan.example" => Ok(vec![ip("192.168.1.20")]),
                    _ => Err(io::ErrorKind::NotFound.into()),
                }
            }),
            allow: Rules::internet().allow,
            head_wait: HEAD_WAIT,
        };
        let (sink, seen) = events();
        let p = start_with(rules, sink).unwrap();
        for name in ["rebind.example", "rebind6.example", "mapped.example", "lan.example"] {
            let (status, _) = connect(p.port(), &format!("{name}:{}", c.port));
            assert_eq!(status, "HTTP/1.1 403 Forbidden", "{name}");
        }
        let (status, _) = connect(p.port(), &format!("nowhere.example:{}", c.port));
        assert_eq!(status, "HTTP/1.1 502 Bad Gateway");
        assert_eq!(lookups.load(SeqCst), 5, "one lookup each");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(c.hits.load(SeqCst), 0);
        assert!(seen.lock().unwrap().contains(&Event::Failed { target: format!("nowhere.example:{}", c.port) }));

        // a name with one address refused is refused whole: no address of it is tried
        let rules = Rules {
            lookup: Box::new(|_, _| Ok(vec![ip("127.0.0.1"), ip("127.0.0.2")])),
            allow: Box::new(|ips| ips.iter().all(|ip| *ip != IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)))),
            head_wait: HEAD_WAIT,
        };
        let (sink, _) = events();
        let p = start_with(rules, sink).unwrap();
        let (status, _) = connect(p.port(), &format!("mixed.example:{}", c.port));
        assert_eq!(status, "HTTP/1.1 403 Forbidden");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(c.hits.load(SeqCst), 0);
    }

    /// Rules for a test that tunnels to its own echo server: `echo.test` is 127.0.0.1, and
    /// loopback counts as allowed (only here).
    fn echo_rules(lookups: Arc<AtomicUsize>) -> Rules {
        Rules {
            lookup: Box::new(move |name, _| {
                lookups.fetch_add(1, SeqCst);
                if name == "echo.test" { Ok(vec![ip("127.0.0.1")]) } else { Err(io::ErrorKind::NotFound.into()) }
            }),
            allow: Box::new(|ips| ips.iter().all(|ip| ip.is_loopback())),
            head_wait: HEAD_WAIT,
        }
    }

    fn roundtrip(s: &mut TcpStream, msg: &[u8]) -> Vec<u8> {
        s.write_all(msg).unwrap();
        let mut got = vec![0u8; msg.len()];
        s.read_exact(&mut got).unwrap();
        got
    }

    #[test]
    fn a_tunnel_carries_both_ways_and_turning_the_internet_off_cuts_it() {
        let port = echo();
        let lookups = Arc::new(AtomicUsize::new(0));
        let (sink, seen) = events();
        let p = start_with(echo_rules(lookups.clone()), sink).unwrap();
        let target = format!("echo.test:{port}");
        let (status, mut s) = connect(p.port(), &target);
        assert_eq!(status, "HTTP/1.1 200 Connection established");
        assert_eq!(roundtrip(&mut s, b"ping"), b"ping");
        assert_eq!(roundtrip(&mut s, &[7u8; 100_000]), vec![7u8; 100_000]);
        assert_eq!(lookups.load(SeqCst), 1, "looked up once; the tunnel went to the address checked");
        assert_eq!(seen.lock().unwrap()[0], Event::Opened { target: target.clone(), to: SocketAddr::from((Ipv4Addr::LOCALHOST, port)) });

        // what the client sends with its request goes along
        let (status, mut s2) = ask(p.port(), &format!("CONNECT {target} HTTP/1.1\r\n\r\nearly"));
        assert_eq!(status, "HTTP/1.1 200 Connection established");
        let mut got = [0u8; 5];
        s2.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"early");

        p.set_open(false);
        assert!(!p.is_open());
        let mut b = [0u8; 16];
        assert!(matches!(s.read(&mut b), Ok(0) | Err(_)), "the open tunnel was cut");
        let (status, _) = connect(p.port(), &target);
        assert_eq!(status, "HTTP/1.1 403 Forbidden");
        assert_eq!(seen.lock().unwrap().last(), Some(&Event::Refused { target: target.clone(), why: Why::Off }));
        p.set_open(true);
        let (status, mut s3) = connect(p.port(), &target);
        assert_eq!(status, "HTTP/1.1 200 Connection established");
        assert_eq!(roundtrip(&mut s3, b"again"), b"again");
    }

    #[test]
    fn only_tunnels_and_well_formed_requests_are_answered() {
        let port = echo();
        let lookups = Arc::new(AtomicUsize::new(0));
        let (sink, seen) = events();
        let mut rules = echo_rules(lookups.clone());
        rules.head_wait = Duration::from_millis(300);
        let p = start_with(rules, sink).unwrap();
        // plain http through the proxy: refused, and nothing looked up
        let (status, _) = ask(p.port(), &format!("GET http://echo.test:{port}/ HTTP/1.1\r\nHost: echo.test\r\n\r\n"));
        assert_eq!(status, "HTTP/1.1 405 Method Not Allowed");
        assert_eq!(seen.lock().unwrap()[0], Event::Refused { target: format!("http://echo.test:{port}/"), why: Why::NotTunnel });
        for head in [
            "CONNECT echo.test HTTP/1.1\r\n\r\n".to_string(),
            format!("CONNECT echo.test:{port} HTTP/2\r\n\r\n"),
            format!("CONNECT  echo.test:{port} HTTP/1.1\r\n\r\n"),
            format!("CONNECT [fe80::1%25lo]:{port} HTTP/1.1\r\n\r\n"),
            "hello\r\n\r\n".to_string(),
        ] {
            let (status, _) = ask(p.port(), &head);
            assert_eq!(status, "HTTP/1.1 400 Bad Request", "{head:?}");
        }
        let (status, _) = ask(p.port(), &format!("CONNECT echo.test:{port} HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(HEAD_MAX)));
        assert_eq!(status, "HTTP/1.1 431 Request Header Fields Too Large");
        // a connection that says nothing is closed after a while, unanswered
        let mut quiet = TcpStream::connect((Ipv4Addr::LOCALHOST, p.port())).unwrap();
        quiet.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut b = [0u8; 8];
        assert!(matches!(quiet.read(&mut b), Ok(0)), "closed unanswered");
        assert_eq!(lookups.load(SeqCst), 0);
    }

    /// By hand: this computer's addresses and the networks it reaches directly, as the proxy
    /// sees them (a check of the platform layer on a new system).
    #[test]
    #[ignore]
    fn this_computers_networks_by_hand() {
        for (ip, len) in crate::platform::net::local_networks() {
            println!("{ip}/{len} public: {}", is_public(ip));
        }
    }

    /// By hand: a proxy with the real rules for `LLM_PANEL_PROXY_HOLD` seconds (60 when unset),
    /// to try with curl or a web engine (qt/kit/apps/net_check.py, net_canary.py). Prints an app
    /// page's rules with the internet on, its port, then each event.
    #[test]
    #[ignore]
    fn a_proxy_to_try_by_hand() {
        let secs = std::env::var("LLM_PANEL_PROXY_HOLD").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let p = start(|e| println!("event: {e:?}")).unwrap();
        println!("csp: {}", internet_csp("lpart:"));
        println!("proxy on 127.0.0.1:{}", p.port());
        std::thread::sleep(Duration::from_secs(secs));
    }

    /// NAT64's form of an address on this computer's own (public) IPv4 network is on it too.
    #[test]
    fn this_computers_network_in_nat64_form_counts_as_local() {
        let nets = [(ip("81.2.69.160"), 24)];
        for (a, ok) in [("81.2.69.7", false), ("::ffff:81.2.69.7", false), ("64:ff9b::5102:4507", false), ("64:ff9b::5102:4607", true), ("81.2.70.7", true)] {
            assert_eq!(internet_allows(&[ip(a)], &nets), ok, "{a}");
        }
    }
}
