//! The networks this computer is on: its adapters' unicast addresses with their networks' prefixes
//! (`GetAdaptersAddresses`), and the networks its routes reach without a gateway
//! (`GetIpForwardTable2`), which also covers a network whose addresses come one by one (DHCPv6
//! gives an address alone, as a /128).
//!
//! The functions and structures are declared here (iphlpapi), as windows-sys has them only behind
//! features this crate doesn't build. The structures are declared whole for their layout, which
//! the asserts below pin; only some of their fields are read.
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::os::windows::io::AsRawSocket;

const AF_UNSPEC: u16 = 0;
const AF_INET: u16 = 2;
const AF_INET6: u16 = 23;
const GAA_FLAG_SKIP_ANYCAST: u32 = 0x2;
const GAA_FLAG_SKIP_MULTICAST: u32 = 0x4;
const GAA_FLAG_SKIP_DNS_SERVER: u32 = 0x8;
const ERROR_BUFFER_OVERFLOW: u32 = 111;

/// SOCKADDR_IN
#[allow(dead_code)]
#[repr(C)]
struct SockaddrIn {
    family: u16,
    port: u16,
    addr: [u8; 4],
    zero: [u8; 8],
}

/// SOCKADDR_IN6
#[allow(dead_code)]
#[repr(C)]
struct SockaddrIn6 {
    family: u16,
    port: u16,
    flowinfo: u32,
    addr: [u8; 16],
    scope_id: u32,
}

/// SOCKET_ADDRESS
#[repr(C)]
struct SocketAddress {
    sockaddr: *const u16,
    length: i32,
}

/// IP_ADAPTER_UNICAST_ADDRESS_LH, up to OnLinkPrefixLength
#[allow(dead_code)]
#[repr(C)]
struct Unicast {
    length: u32,
    flags: u32,
    next: *const Unicast,
    address: SocketAddress,
    prefix_origin: i32,
    suffix_origin: i32,
    dad_state: i32,
    valid_lifetime: u32,
    preferred_lifetime: u32,
    lease_lifetime: u32,
    on_link_prefix_length: u8,
}

/// IP_ADAPTER_ADDRESSES_LH, up to OperStatus
#[allow(dead_code)]
#[repr(C)]
struct Adapter {
    length: u32,
    if_index: u32,
    next: *const Adapter,
    adapter_name: *const u8,
    first_unicast: *const Unicast,
    first_anycast: *const c_void,
    first_multicast: *const c_void,
    first_dns_server: *const c_void,
    dns_suffix: *const u16,
    description: *const u16,
    friendly_name: *const u16,
    physical_address: [u8; 8],
    physical_address_length: u32,
    flags: u32,
    mtu: u32,
    if_type: u32,
    oper_status: i32,
}

/// IfOperStatusUp
const UP: i32 = 1;

/// SOCKADDR_INET: SOCKADDR_IN or SOCKADDR_IN6 in 28 bytes, the family first
#[repr(C)]
#[derive(Clone, Copy)]
struct SockaddrInet {
    words: [u32; 7],
}

/// IP_ADDRESS_PREFIX
#[repr(C)]
struct AddressPrefix {
    prefix: SockaddrInet,
    length: u8,
}

/// MIB_IPFORWARD_ROW2
#[allow(dead_code)]
#[repr(C)]
struct ForwardRow {
    interface_luid: u64,
    interface_index: u32,
    destination: AddressPrefix,
    next_hop: SockaddrInet,
    site_prefix_length: u8,
    valid_lifetime: u32,
    preferred_lifetime: u32,
    metric: u32,
    protocol: i32,
    loopback: u8,
    autoconfigure_address: u8,
    publish: u8,
    immortal: u8,
    age: u32,
    origin: i32,
}

/// MIB_IPFORWARD_TABLE2: the count, then the rows
#[repr(C)]
struct ForwardTable {
    count: u32,
    rows: [ForwardRow; 0],
}

// the layouts of Windows' headers (x64)
const _: () = assert!(std::mem::offset_of!(Unicast, on_link_prefix_length) == 56);
const _: () = assert!(std::mem::offset_of!(Adapter, first_unicast) == 24);
const _: () = assert!(std::mem::offset_of!(Adapter, friendly_name) == 72 && std::mem::offset_of!(Adapter, oper_status) == 104);
const _: () = assert!(std::mem::size_of::<SockaddrInet>() == 28 && std::mem::size_of::<AddressPrefix>() == 32);
const _: () = assert!(std::mem::offset_of!(ForwardRow, next_hop) == 44 && std::mem::size_of::<ForwardRow>() == 104);
const _: () = assert!(std::mem::offset_of!(ForwardTable, rows) == 8);

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetAdaptersAddresses(family: u32, flags: u32, reserved: *mut c_void, addresses: *mut Adapter, size: *mut u32) -> u32;
    fn GetIpForwardTable2(family: u16, table: *mut *mut ForwardTable) -> u32;
    fn FreeMibTable(memory: *const c_void);
}

/// Every unicast address of this computer's adapters, loopback included, with its network's
/// prefix length, and every network a route reaches directly. Read again on each call: networks
/// come and go (Wi-Fi, a VPN).
pub fn local_networks() -> Vec<(IpAddr, u8)> {
    let mut out = adapters();
    routes(&mut out);
    out
}

/// The addresses of this computer's adapters that are up, with each adapter's name as the user
/// sees it ("Tailscale", "Wi-Fi").
pub fn addresses_by_interface() -> Vec<(String, IpAddr)> {
    let mut out = Vec::new();
    each_address(|a, u, ip| {
        // (an address still being checked for a double, or a double, can't be listened on)
        if a.oper_status == UP && u.dad_state == DAD_PREFERRED && !a.friendly_name.is_null() {
            // SAFETY: the name is a NUL-terminated string in the list, which is still alive
            let name = unsafe { super::win::from_wide(a.friendly_name) };
            out.push((name, ip));
        }
    });
    out
}

/// IpDadStatePreferred
const DAD_PREFERRED: i32 = 4;

/// Ends a listener another thread waits on: its `accept` returns with an error, and nothing new
/// comes in. (`shutdown` does nothing to a listener on Windows: the wait is called off, and one
/// about to begin returns at once.)
pub fn shut_listener(l: &TcpListener) {
    let _ = l.set_nonblocking(true);
    call_off(l.as_raw_socket());
}

/// Ends a connection another thread may be reading from or writing to: on Windows the read goes on
/// waiting after a `shutdown` alone.
pub fn end_connection(s: &TcpStream) {
    let _ = s.shutdown(std::net::Shutdown::Both);
    call_off(s.as_raw_socket());
}

/// Everything that waits on this socket returns with an error.
fn call_off(socket: u64) {
    // SAFETY: the socket is open for as long as its owner is borrowed by the caller; no OVERLAPPED
    // named means all that's under way on it
    unsafe { windows_sys::Win32::System::IO::CancelIoEx(socket as usize as _, std::ptr::null()) };
}

/// Notices a connection whose other end went without a word, within about a minute: then reads
/// and writes on it fail.
pub fn watch_peer(s: &TcpStream) {
    let set = |level: i32, name: i32, value: i32| {
        // SAFETY: the option's value is an int that lives through the call; the socket is open
        unsafe { setsockopt(s.as_raw_socket() as usize, level, name, (&raw const value).cast(), 4) };
    };
    // SOL_SOCKET, SO_KEEPALIVE; then IPPROTO_TCP: TCP_KEEPIDLE, TCP_KEEPINTVL, TCP_KEEPCNT, TCP_MAXRT
    // (seconds a write may go unanswered)
    set(0xffff, 0x0008, 1);
    set(6, 3, 20);
    set(6, 17, 10);
    set(6, 16, 3);
    set(6, 5, 60);
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn setsockopt(s: usize, level: i32, name: i32, value: *const u8, len: i32) -> i32;
}

/// How many connections to `port` of this computer (IPv4) are open, seen from the side that listens.
pub fn connections_to(port: u16) -> usize {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetTcpTable, MIB_TCPTABLE};
    let mut size: u32 = 16 * 1024;
    for _ in 0..4 {
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let t = buf.as_mut_ptr().cast::<MIB_TCPTABLE>();
        // SAFETY: the buffer holds `size` bytes, and Windows writes the table into it
        match unsafe { GetTcpTable(t, &mut size, 0) } {
            // ERROR_INSUFFICIENT_BUFFER
            122 => continue,
            0 => {
                // SAFETY: the table's count says how many rows follow it, all in `buf`
                let rows = unsafe { std::slice::from_raw_parts((&raw const (*t).table).cast::<windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCPROW_LH>(), (*t).dwNumEntries as usize) };
                // (5: MIB_TCP_STATE_ESTAB; the port lies in network order)
                // SAFETY: the union's two forms are the same number
                return rows.iter().filter(|r| unsafe { r.Anonymous.dwState } == 5 && u16::from_be(r.dwLocalPort as u16) == port).count();
            }
            _ => return 0,
        }
    }
    0
}

fn adapters() -> Vec<(IpAddr, u8)> {
    let mut out = Vec::new();
    each_address(|_, u, ip| out.push((ip, u.on_link_prefix_length)));
    out
}

/// Every unicast address of every adapter.
fn each_address(mut f: impl FnMut(&Adapter, &Unicast, IpAddr)) {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    for _ in 0..4 {
        // 8-byte aligned, as the structures are
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: the buffer holds `size` bytes; Windows writes the list into it
        let r = unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size) };
        if r == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if r != 0 {
            return;
        }
        let mut a = buf.as_ptr().cast::<Adapter>();
        while !a.is_null() {
            // SAFETY: `a` points into the list in `buf`, which is still alive
            let adapter = unsafe { &*a };
            let mut u = adapter.first_unicast;
            while !u.is_null() {
                // SAFETY: as above, for the adapter's unicast addresses
                let unicast = unsafe { &*u };
                // SAFETY: the socket address is as long as its length says
                if let Some(ip) = unsafe { ip_of(&unicast.address) } {
                    f(adapter, unicast, ip);
                }
                u = unicast.next;
            }
            a = adapter.next;
        }
        return;
    }
}

/// The IP address in a SOCKET_ADDRESS, when it's an IPv4 or IPv6 one.
///
/// # Safety
/// `sa.sockaddr` is null or points to `sa.length` bytes of a socket address.
unsafe fn ip_of(sa: &SocketAddress) -> Option<IpAddr> {
    if sa.sockaddr.is_null() {
        return None;
    }
    let len = usize::try_from(sa.length).unwrap_or(0);
    // SAFETY: the caller's promise; each structure is read only when the length covers it
    match unsafe { *sa.sockaddr } {
        AF_INET if len >= std::mem::size_of::<SockaddrIn>() => {
            let sin = unsafe { &*sa.sockaddr.cast::<SockaddrIn>() };
            Some(IpAddr::V4(Ipv4Addr::from(sin.addr)))
        }
        AF_INET6 if len >= std::mem::size_of::<SockaddrIn6>() => {
            let sin6 = unsafe { &*sa.sockaddr.cast::<SockaddrIn6>() };
            Some(IpAddr::V6(Ipv6Addr::from(sin6.addr)))
        }
        _ => None,
    }
}

impl SockaddrInet {
    fn ip(&self) -> Option<IpAddr> {
        let b: Vec<u8> = self.words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        match u16::from_ne_bytes([b[0], b[1]]) {
            AF_INET => Some(IpAddr::V4(Ipv4Addr::new(b[4], b[5], b[6], b[7]))),
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&b[8..24]).ok()?))),
            _ => None,
        }
    }
}

/// Routes whose next hop is no address: the networks this computer reaches directly.
fn routes(out: &mut Vec<(IpAddr, u8)>) {
    let mut table: *mut ForwardTable = std::ptr::null_mut();
    // SAFETY: Windows allocates the table and gives it in `table`; freed below with FreeMibTable
    if unsafe { GetIpForwardTable2(AF_UNSPEC, &mut table) } != 0 || table.is_null() {
        return;
    }
    // SAFETY: the table holds `count` rows after its header, alive until it's freed
    let rows = unsafe { std::slice::from_raw_parts(std::ptr::addr_of!((*table).rows).cast::<ForwardRow>(), (*table).count as usize) };
    for row in rows {
        let direct = row.next_hop.ip().is_some_and(|hop| hop.is_unspecified());
        if let (true, Some(dest)) = (direct, row.destination.prefix.ip()) {
            out.push((dest, row.destination.length));
        }
    }
    // SAFETY: the table GetIpForwardTable2 gave, freed once
    unsafe { FreeMibTable(table.cast()) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, Instant};

    #[test]
    fn open_connections_are_counted_on_the_side_that_listens() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert_eq!(connections_to(port), 0, "listening alone is no connection");
        let c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let held = l.accept().unwrap();
        assert_eq!(connections_to(port), 1);
        drop((held, c));
        let t0 = Instant::now();
        while connections_to(port) != 0 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(connections_to(port), 0);
    }

    #[test]
    fn waits_on_a_socket_end_when_it_does() {
        let l = std::sync::Arc::new(TcpListener::bind("127.0.0.1:0").unwrap());
        let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (mut held, _) = l.accept().unwrap();
        let handle = held.try_clone().unwrap();
        let read = std::thread::spawn(move || held.read(&mut [0u8; 8]).map_or(0, |n| n));
        let l2 = l.clone();
        let accept = std::thread::spawn(move || l2.accept().is_err());
        std::thread::sleep(Duration::from_millis(200));
        let t0 = Instant::now();
        end_connection(&handle);
        shut_listener(&l);
        assert_eq!(read.join().unwrap(), 0);
        assert!(accept.join().unwrap());
        assert!(t0.elapsed() < Duration::from_secs(2));
        drop(c);
    }

    #[test]
    fn the_loopback_adapter_has_its_name_and_address() {
        let all = addresses_by_interface();
        assert!(all.iter().any(|(n, a)| a.is_loopback() && !n.is_empty()), "{all:?}");
    }
}
