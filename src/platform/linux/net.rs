//! The networks this computer is on: its interfaces' addresses with their networks' prefixes
//! (`getifaddrs`), and the networks its routes reach without a gateway (`/proc/net/route`,
//! `/proc/net/ipv6_route`), which also covers a network whose addresses come one by one (DHCPv6
//! gives an address alone, as a /128).
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Every address of this computer's interfaces, loopback included, with its network's prefix
/// length, and every network a route reaches directly. Read again on each call: networks come
/// and go (Wi-Fi, a VPN).
pub fn local_networks() -> Vec<(IpAddr, u8)> {
    let mut out = interfaces();
    routes(&mut out);
    out
}

fn interfaces() -> Vec<(IpAddr, u8)> {
    let mut out = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list` with entries that stay valid until freeifaddrs below
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return out;
    }
    let mut p = list;
    while !p.is_null() {
        // SAFETY: `p` is an entry of the list getifaddrs gave, not yet freed
        let entry = unsafe { &*p };
        // SAFETY: the entry's address and netmask are null or point to socket addresses
        if let Some(addr) = unsafe { ip_of(entry.ifa_addr) } {
            let full = if addr.is_ipv4() { 32 } else { 128 };
            let prefix = match unsafe { ip_of(entry.ifa_netmask) } {
                Some(IpAddr::V4(m)) if addr.is_ipv4() => u32::from(m).leading_ones() as u8,
                Some(IpAddr::V6(m)) if addr.is_ipv6() => u128::from(m).leading_ones() as u8,
                _ => full,
            };
            out.push((addr, prefix));
        }
        p = entry.ifa_next;
    }
    // SAFETY: the list getifaddrs gave, freed once
    unsafe { libc::freeifaddrs(list) };
    out
}

/// The IP address in a socket address, when it's an IPv4 or IPv6 one.
///
/// # Safety
/// `sa` is null or points to a socket address as long as its family says.
unsafe fn ip_of(sa: *const libc::sockaddr) -> Option<IpAddr> {
    if sa.is_null() {
        return None;
    }
    // SAFETY: the caller's promise; the family says which structure it is
    match i32::from(unsafe { (*sa).sa_family }) {
        libc::AF_INET => {
            let sin = unsafe { &*(sa as *const libc::sockaddr_in) };
            Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr))))
        }
        libc::AF_INET6 => {
            let sin6 = unsafe { &*(sa as *const libc::sockaddr_in6) };
            Some(IpAddr::V6(Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
        }
        _ => None,
    }
}

const RTF_GATEWAY: u32 = 0x2;
const RTF_REJECT: u32 = 0x200;

/// Routes with no gateway that aren't refusals: the networks this computer reaches directly.
fn routes(out: &mut Vec<(IpAddr, u8)>) {
    if let Ok(text) = std::fs::read_to_string("/proc/net/route") {
        out.extend(text.lines().skip(1).filter_map(route_v4));
    }
    if let Ok(text) = std::fs::read_to_string("/proc/net/ipv6_route") {
        out.extend(text.lines().filter_map(route_v6));
    }
}

/// A line of `/proc/net/route`: interface, destination, gateway, flags, …, mask (field 8). The
/// kernel prints the addresses as they are in memory, so in network order read as this
/// computer's own.
fn route_v4(line: &str) -> Option<(IpAddr, u8)> {
    let f: Vec<&str> = line.split_whitespace().collect();
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    let (dest, gateway, flags, mask) = (hex(f.get(1)?)?, hex(f.get(2)?)?, hex(f.get(3)?)?, hex(f.get(7)?)?);
    if gateway != 0 || flags & (RTF_GATEWAY | RTF_REJECT) != 0 {
        return None;
    }
    let prefix = u32::from(Ipv4Addr::from(mask.to_ne_bytes())).leading_ones() as u8;
    Some((IpAddr::V4(Ipv4Addr::from(dest.to_ne_bytes())), prefix))
}

/// A line of `/proc/net/ipv6_route`: destination, its prefix length, source, its length, next
/// hop, metric, references, use, flags, interface; addresses as 32 hex digits.
fn route_v6(line: &str) -> Option<(IpAddr, u8)> {
    let f: Vec<&str> = line.split_whitespace().collect();
    let dest = u128::from_str_radix(f.first()?, 16).ok()?;
    let len = u8::from_str_radix(f.get(1)?, 16).ok()?;
    let next = u128::from_str_radix(f.get(4)?, 16).ok()?;
    let flags = u32::from_str_radix(f.get(8)?, 16).ok()?;
    if next != 0 || flags & (RTF_GATEWAY | RTF_REJECT) != 0 {
        return None;
    }
    Some((IpAddr::V6(Ipv6Addr::from(dest)), len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_without_a_gateway_are_read_as_the_kernel_prints_them() {
        let v4 = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                  eth0\t00000000\t0101A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
                  eth0\t0001A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n\
                  eth0\t0000000A\t00000000\t0201\t0\t0\t0\t000000FF\t0\t0\t0\n";
        let got: Vec<_> = v4.lines().skip(1).filter_map(route_v4).collect();
        // the default route goes through a gateway, the third refuses
        assert_eq!(got, [("192.168.1.0".parse().unwrap(), 24)]);
        let v6 = "2a0101234567890a0000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000001 00000000 00000001     eth0\n\
                  00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000400 00000003 00000000 00450003     eth0\n\
                  00000000000000000000000000000000 00 00000000000000000000000000000000 00 00000000000000000000000000000000 ffffffff 00000001 00000000 00200200       lo\n";
        let got: Vec<_> = v6.lines().filter_map(route_v6).collect();
        assert_eq!(got, [("2a01:123:4567:890a::".parse().unwrap(), 64)]);
    }
}
