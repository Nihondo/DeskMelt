import Foundation

/// A Mac or Windows PC on the tailnet that may run DeskMelt Server.
public struct TailscalePeer: Sendable, Equatable, Identifiable {
    /// MagicDNS name without the trailing dot, e.g. `imac.tailnet.ts.net`; used to connect.
    public var dnsName: String
    /// First label of the MagicDNS name, e.g. `imac`; shown to the user.
    public var name: String
    public var addresses: [String]
    public var isOnline: Bool

    public var id: String { dnsName }
}

// parity: P-tailscale-status
/// Reads the output of `tailscale status --json`.
public enum TailscaleStatus {
    private struct Status: Decodable {
        var Peer: [String: Node]?
    }

    private struct Node: Decodable {
        var DNSName: String
        var OS: String
        var Online: Bool
        var TailscaleIPs: [String]?
    }

    private struct SelfStatus: Decodable {
        struct Node: Decodable {
            var UserID: Int64
            var DNSName: String?
            var TailscaleIPs: [String]?
        }
        var `Self`: Node?
    }

    private struct Whois: Decodable {
        struct Profile: Decodable {
            var ID: Int64
            var LoginName: String?
        }
        var UserProfile: Profile
    }

    /// The Tailscale user this Mac is logged in as, from `tailscale status --json`.
    public static func selfUserID(fromJSON data: Data) throws -> Int64? {
        try JSONDecoder().decode(SelfStatus.self, from: data).Self?.UserID
    }

    /// How clients reach this computer over the tailnet: its MagicDNS name without the trailing dot, else its first IPv4
    /// address. Nil when Tailscale is not logged in.
    public static func selfAddress(fromJSON data: Data) throws -> String? {
        guard let node = try JSONDecoder().decode(SelfStatus.self, from: data).Self else { return nil }
        if let name = node.DNSName?.trimmingCharacters(in: CharacterSet(charactersIn: ".")), !name.isEmpty { return name }
        return node.TailscaleIPs?.first { !$0.contains(":") } ?? node.TailscaleIPs?.first
    }

    /// The Tailscale user owning a peer, from `tailscale whois --json <address>`.
    public static func whoisUser(fromJSON data: Data) throws -> (id: Int64, loginName: String) {
        let profile = try JSONDecoder().decode(Whois.self, from: data).UserProfile
        return (profile.ID, profile.LoginName ?? "")
    }

    /// Systems DeskMelt Server runs on, as Tailscale names them.
    static let serverOperatingSystems: Set<String> = ["macOS", "windows"]

    /// macOS and Windows peers, online ones first, then by name. This computer itself is not listed: connecting to its
    /// own Tailscale address does not work, so it is reached through `localhost` instead.
    public static func serverPeers(fromJSON data: Data) throws -> [TailscalePeer] {
        let status = try JSONDecoder().decode(Status.self, from: data)
        return (status.Peer ?? [:]).values
            .filter { serverOperatingSystems.contains($0.OS) && !$0.DNSName.isEmpty }
            .map { node in
                let dnsName = node.DNSName.hasSuffix(".") ? String(node.DNSName.dropLast()) : node.DNSName
                return TailscalePeer(dnsName: dnsName, name: String(dnsName.prefix { $0 != "." }),
                                     addresses: node.TailscaleIPs ?? [], isOnline: node.Online)
            }
            .sorted { ($0.isOnline ? 0 : 1, $0.name) < ($1.isOnline ? 0 : 1, $1.name) }
    }
}
