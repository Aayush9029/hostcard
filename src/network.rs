use std::ffi::CStr;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::ptr;

pub fn lan_ip() -> Option<Ipv4Addr> {
    // Ask the kernel for its preferred source address without sending a packet.
    let route = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .ok()
        .and_then(|s| {
            s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
            Some(s.local_addr().ok()?.ip())
        });
    let mut list = ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return None;
    }
    let mut best = None;
    let mut cursor = list;
    while let Some(item) = unsafe { cursor.as_ref() } {
        cursor = item.ifa_next;
        if item.ifa_addr.is_null()
            || item.ifa_flags & libc::IFF_UP as u32 == 0
            || unsafe { (*item.ifa_addr).sa_family as i32 } != libc::AF_INET
            || item.ifa_name.is_null()
        {
            continue;
        }
        let name = unsafe { CStr::from_ptr(item.ifa_name) }.to_bytes();
        if !name.starts_with(b"en") && !name.starts_with(b"wl") && !name.starts_with(b"eth") {
            continue;
        }
        let addr = unsafe { &*item.ifa_addr.cast::<libc::sockaddr_in>() };
        let ip = Ipv4Addr::from(addr.sin_addr.s_addr.to_ne_bytes());
        if !ip.is_link_local() && !ip.is_unspecified() {
            best.get_or_insert(ip);
            if Some(IpAddr::V4(ip)) == route {
                best = Some(ip);
                break;
            }
        }
    }
    unsafe { libc::freeifaddrs(list) };
    best
}
