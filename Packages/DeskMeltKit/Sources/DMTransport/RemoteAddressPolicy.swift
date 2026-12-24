import Network

// parity: P-remote-address
/// Which peers the server accepts: loopback and Tailscale addresses only, so a server is never exposed on the LAN.
public enum RemoteAddressPolicy {
    public static func isAllowed(_ endpoint: NWEndpoint) -> Bool {
        guard case .hostPort(let host, _) = endpoint else { return false }
        switch host {
        case .ipv4(let address):
            return isAllowed(ipv4: [UInt8](address.rawValue))
        case .ipv6(let address):
            return isAllowed(ipv6: [UInt8](address.rawValue))
        default:
            return false
        }
    }

    /// The peer's IP address as text (IPv4-mapped IPv6 addresses as IPv4), for `tailscale whois`.
    public static func address(of endpoint: NWEndpoint) -> String? {
        guard case .hostPort(let host, _) = endpoint else { return nil }
        switch host {
        case .ipv4(let address):
            return [UInt8](address.rawValue).map(String.init).joined(separator: ".")
        case .ipv6(let address):
            let bytes = [UInt8](address.rawValue)
            if bytes.prefix(12).elementsEqual([UInt8](repeating: 0, count: 10) + [0xFF, 0xFF]) {
                return bytes.suffix(4).map(String.init).joined(separator: ".")
            }
            return IPv6Address(address.rawValue).map { "\($0)" }?.split(separator: "%").first.map(String.init)
        default:
            return nil
        }
    }

    /// Connections from this Mac itself skip the Tailscale user check.
    public static func isLoopback(_ endpoint: NWEndpoint) -> Bool {
        guard case .hostPort(let host, _) = endpoint else { return false }
        switch host {
        case .ipv4(let address): return address.rawValue.first == 127
        case .ipv6(let address):
            let bytes = [UInt8](address.rawValue)
            return bytes == [UInt8](repeating: 0, count: 15) + [1]
                || (bytes.prefix(12).elementsEqual([UInt8](repeating: 0, count: 10) + [0xFF, 0xFF]) && bytes[12] == 127)
        default: return false
        }
    }

    /// 127.0.0.0/8 and 100.64.0.0/10 (Tailscale's CGNAT range).
    static func isAllowed(ipv4 bytes: [UInt8]) -> Bool {
        guard bytes.count == 4 else { return false }
        return bytes[0] == 127 || (bytes[0] == 100 && bytes[1] & 0xC0 == 64)
    }

    /// ::1, fd7a:115c:a1e0::/48 (Tailscale's ULA range) and IPv4-mapped addresses of the allowed IPv4 ranges.
    static func isAllowed(ipv6 bytes: [UInt8]) -> Bool {
        guard bytes.count == 16 else { return false }
        if bytes == [UInt8](repeating: 0, count: 15) + [1] { return true }
        if bytes.prefix(6).elementsEqual([0xFD, 0x7A, 0x11, 0x5C, 0xA1, 0xE0]) { return true }
        if bytes.prefix(12).elementsEqual([UInt8](repeating: 0, count: 10) + [0xFF, 0xFF]) {
            return isAllowed(ipv4: Array(bytes.suffix(4)))
        }
        return false
    }
}
