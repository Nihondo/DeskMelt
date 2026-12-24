import Foundation

// parity: P-pairing-link
/// What the server's QR code carries so that a client can add the server without typing: `deskmelt://pair?host=<host>&port=<port>&code=<code>&name=<name>`.
/// `name` is optional and only for people; the server names itself in `helloAck`. The Windows server writes the same URL.
public struct PairingLink: Sendable, Equatable {
    public static let scheme = "deskmelt"
    private static let action = "pair"

    public var host: String
    public var port: UInt16
    public var code: String
    public var name: String?

    public init(host: String, port: UInt16, code: String, name: String? = nil) {
        self.host = host
        self.port = port
        self.code = code
        self.name = name
    }

    public var url: URL? {
        var components = URLComponents()
        components.scheme = Self.scheme
        components.host = Self.action
        components.queryItems = [
            URLQueryItem(name: "host", value: host),
            URLQueryItem(name: "port", value: String(port)),
            URLQueryItem(name: "code", value: code),
        ] + (name.map { [URLQueryItem(name: "name", value: $0)] } ?? [])
        return components.url
    }

    /// Nil unless `text` is a DeskMelt pairing URL with a host, a port (1...65535) and a code.
    public init?(_ text: String) {
        guard let components = URLComponents(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
              components.scheme?.lowercased() == Self.scheme, components.host == Self.action else { return nil }
        func value(_ key: String) -> String? {
            components.queryItems?.first { $0.name == key }?.value.flatMap { $0.isEmpty ? nil : $0 }
        }
        guard let host = value("host"), let code = value("code"),
              let port = value("port").flatMap(UInt16.init), port > 0 else { return nil }
        self.init(host: host, port: port, code: code, name: value("name"))
    }
}
