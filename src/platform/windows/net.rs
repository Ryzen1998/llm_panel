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

const AF_UNSPEC: u16 = 0;
const AF_INET: u16 = 2;
const AF_INET6: u16 = 23;
const GAA_FLAG_SKIP_ANYCAST: u32 = 0x2;
const GAA_FLAG_SKIP_MULTICAST: u32 = 0x4;
const GAA_FLAG_SKIP_DNS_SERVER: u32 = 0x8;
const GAA_FLAG_SKIP_FRIENDLY_NAME: u32 = 0x20;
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

/// IP_ADAPTER_ADDRESSES_LH, up to FirstUnicastAddress
#[allow(dead_code)]
#[repr(C)]
struct Adapter {
    length: u32,
    if_index: u32,
    next: *const Adapter,
    adapter_name: *const u8,
    first_unicast: *const Unicast,
}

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

/// Not on Windows yet: the model isn't opened to other devices there (`share`), and says so.
pub fn addresses_by_interface() -> Vec<(String, IpAddr)> {
    Vec::new()
}

/// See Linux's; nothing listens for other devices on Windows yet.
pub fn shut_listener(_l: &TcpListener) {}

/// See Linux's.
pub fn watch_peer(_s: &TcpStream) {}

/// (Glimmer, which this is for, isn't there on Windows.)
pub fn connections_to(_port: u16) -> usize {
    0
}

fn adapters() -> Vec<(IpAddr, u8)> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_FRIENDLY_NAME;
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
            return Vec::new();
        }
        let mut out = Vec::new();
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
                    out.push((ip, unicast.on_link_prefix_length));
                }
                u = unicast.next;
            }
            a = adapter.next;
        }
        return out;
    }
    Vec::new()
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
