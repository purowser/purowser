//! Whether this Mac is on a network at all, asked of its interfaces (not of any site: nothing is sent); and
//! whether a failed load is for want of one.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr}; // io-ok: address types only, nothing is opened or sent

/// Whether this Mac is on any network now: an interface that is up, not the loopback, with an address that leads
/// somewhere (`leads_somewhere`). Unknown counts as on one (no game offered on a guess).
pub fn on_a_network() -> bool {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: `getifaddrs` fills `list` with a linked list it owns until `freeifaddrs`; each entry's pointers are
    // valid (or null, checked) for as long.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return true;
        }
        let mut found = false;
        let mut at = list;
        while !at.is_null() && !found {
            let entry = &*at;
            let wanted = (libc::IFF_UP | libc::IFF_RUNNING) as libc::c_uint;
            let up = entry.ifa_flags & wanted == wanted
                && entry.ifa_flags & libc::IFF_LOOPBACK as libc::c_uint == 0;
            if up && !entry.ifa_addr.is_null() {
                found = match i32::from((*entry.ifa_addr).sa_family) {
                    libc::AF_INET => {
                        let a = &*(entry.ifa_addr as *const libc::sockaddr_in);
                        leads_somewhere(IpAddr::V4(Ipv4Addr::from(a.sin_addr.s_addr.to_ne_bytes())))
                    }
                    libc::AF_INET6 => {
                        let a = &*(entry.ifa_addr as *const libc::sockaddr_in6);
                        leads_somewhere(IpAddr::V6(Ipv6Addr::from(a.sin6_addr.s6_addr)))
                    }
                    _ => false,
                };
            }
            at = entry.ifa_next;
        }
        libc::freeifaddrs(list);
        found
    }
}

/// Whether an interface's address is one a network gave (or could route): not the loopback's, not one an
/// interface gives itself when nothing answers (169.254/16, fe80::/10), not the unspecified one.
fn leads_somewhere(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(a) => !(a.is_loopback() || a.is_link_local() || a.is_unspecified()),
        IpAddr::V6(a) => {
            !(a.is_loopback() || a.is_unspecified() || a.segments()[0] & 0xffc0 == 0xfe80)
        }
    }
}

/// Whether a load failed for want of a connection (not for anything about the site). The engine says so itself
/// only for what it loads directly; a tab's pages come through the browser's own proxy, and every failure there
/// reaches the engine as one of a few (a connection lost, a host not found), so then the Mac is asked: with no
/// network to be on, that is why. (Test builds: any failure counts when `PUROWSER_TEST_NO_CONNECTION` is set, a
/// Mac's network not being a test's to cut.)
pub fn no_connection(code: isize) -> bool {
    const NOT_CONNECTED: isize = -1009;
    const DATA_NOT_ALLOWED: isize = -1020;
    // Timed out, no such host, couldn't connect, the connection lost.
    const MAYBE: [isize; 4] = [-1001, -1003, -1004, -1005];
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("PUROWSER_TEST_NO_CONNECTION").is_some() {
        return true;
    }
    matches!(code, NOT_CONNECTED | DATA_NOT_ALLOWED) || (MAYBE.contains(&code) && !on_a_network())
}

/// An address of the web (the only kind the game is shown in place of).
pub fn web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_address_a_network_gave_leads_somewhere() {
        for yes in [
            "192.168.1.20",
            "10.0.0.4",
            "8.8.8.8",
            "2a02:ff0:1::5",
            "fd00::1",
        ] {
            assert!(leads_somewhere(yes.parse::<IpAddr>().unwrap()), "{yes}");
        }
        for no in [
            "127.0.0.1",
            "169.254.12.7",
            "0.0.0.0",
            "::1",
            "::",
            "fe80::1c2a:3bff:fe4d:5e6f",
            "febf::1",
        ] {
            assert!(!leads_somewhere(no.parse::<IpAddr>().unwrap()), "{no}");
        }
    }

    #[test]
    fn the_interfaces_can_be_read() {
        // Either answer is right for the machine the tests run on: reading them must not fail or crash.
        let _ = on_a_network();
    }
}
