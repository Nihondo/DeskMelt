//! `DMTransport/RemoteAddressPolicy.swift`: the server accepts loopback and Tailscale addresses only, so it is never
//! exposed on the LAN.

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};

// parity: P-remote-address
/// 127.0.0.0/8, 100.64.0.0/10 (Tailscale's CGNAT range), ::1, fd7a:115c:a1e0::/48 (Tailscale's ULA range) and
/// IPv4-mapped addresses of the allowed IPv4 ranges.
pub fn is_allowed(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_allowed_v4(address),
        IpAddr::V6(address) => match address.to_ipv4_mapped() {
            Some(mapped) => is_allowed_v4(mapped),
            None => address == Ipv6Addr::LOCALHOST || address.octets()[..6] == [0xFD, 0x7A, 0x11, 0x5C, 0xA1, 0xE0],
        },
    }
}

fn is_allowed_v4(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 127 || (first == 100 && second & 0xC0 == 64)
}

/// Connections from this computer itself skip the Tailscale user check.
pub fn is_loopback(address: IpAddr) -> bool {
    unmapped(address).is_loopback()
}

/// Whether a peer is this computer itself: a loopback address, or one of its own (its Tailscale address), which is one a
/// socket can be bound to. Counts as its own when that cannot be told.
pub fn is_own(address: IpAddr) -> bool {
    let address = unmapped(address);
    is_loopback(address)
        || !matches!(UdpSocket::bind((address, 0)), Err(error) if error.kind() == ErrorKind::AddrNotAvailable)
}

/// IPv4-mapped IPv6 addresses as IPv4, which is how `tailscale whois` wants them.
pub fn unmapped(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(address, IpAddr::V4),
        IpAddr::V4(_) => address,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(text: &str) -> bool {
        is_allowed(text.parse().unwrap())
    }

    #[test]
    fn ipv4() {
        for (text, expected) in [
            ("127.0.0.1", true),
            ("100.64.0.1", true),
            ("100.101.102.103", true),
            ("100.127.255.255", true),
            ("100.128.0.1", false),
            ("100.63.255.255", false),
            ("192.168.1.10", false),
            ("10.0.0.1", false),
        ] {
            assert_eq!(allowed(text), expected, "{text}");
        }
    }

    #[test]
    fn ipv6() {
        for (text, expected) in [
            ("::1", true),
            ("fd7a:115c:a1e0:ab12:4843:cd96:6258:b240", true),
            ("::ffff:100.100.1.1", true),
            ("::ffff:192.168.1.1", false),
            ("fe80::1", false),
            ("2001:db8::1", false),
        ] {
            assert_eq!(allowed(text), expected, "{text}");
        }
    }

    #[test]
    fn this_computer_by_its_addresses() {
        for own in ["127.0.0.1", "127.0.0.2", "::1", "::ffff:127.0.0.1"] {
            assert!(is_own(own.parse().unwrap()), "{own}");
        }
        // Documentation addresses: nobody has them.
        for other in ["192.0.2.1", "::ffff:192.0.2.1", "2001:db8::1"] {
            assert!(!is_own(other.parse().unwrap()), "{other}");
        }
    }

    #[test]
    fn addresses_for_whois() {
        assert_eq!(unmapped("::ffff:100.1.2.3".parse().unwrap()).to_string(), "100.1.2.3");
        assert_eq!(unmapped("fd7a:115c:a1e0::b033:df76".parse().unwrap()).to_string(), "fd7a:115c:a1e0::b033:df76");
        assert!(is_loopback("127.0.0.1".parse().unwrap()));
        assert!(is_loopback("::1".parse().unwrap()));
        assert!(is_loopback("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!is_loopback("100.101.102.103".parse().unwrap()));
    }
}
