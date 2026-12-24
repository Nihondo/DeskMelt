import Foundation
import Security

// parity: P-pairing-code
/// Shared secret a client must present in `hello`. Shown in the server's menu and entered once on the client.
/// It travels inside the Tailscale (WireGuard) tunnel or over loopback, so it is sent as is.
public enum PairingCode {
    /// Crockford base32 without I, L, O and U, so codes survive being read aloud or retyped.
    private static let alphabet = Array("0123456789ABCDEFGHJKMNPQRSTVWXYZ")

    /// 16 characters (80 bits) in groups of four, e.g. `7KQ2-M9XD-4R1F-ZB0C`.
    public static func generate() -> String {
        var bytes = [UInt8](repeating: 0, count: 16)
        let status = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        precondition(status == errSecSuccess, "SecRandomCopyBytes failed")
        let characters = bytes.map { alphabet[Int($0) % alphabet.count] }
        return stride(from: 0, to: characters.count, by: 4)
            .map { String(characters[$0..<($0 + 4)]) }
            .joined(separator: "-")
    }

    /// Ignores case, spaces and dashes. Compares in constant time.
    public static func matches(_ candidate: String, _ expected: String) -> Bool {
        let lhs = Array(normalized(candidate).utf8)
        let rhs = Array(normalized(expected).utf8)
        guard lhs.count == rhs.count, !rhs.isEmpty else { return false }
        return zip(lhs, rhs).reduce(UInt8(0)) { $0 | ($1.0 ^ $1.1) } == 0
    }

    static func normalized(_ code: String) -> String {
        code.uppercased().filter { $0 != "-" && !$0.isWhitespace }
    }
}

/// Generic passwords in the login keychain, readable only by the app that stored them without a prompt.
public enum KeychainStore {
    public static func read(service: String, account: String) -> String? {
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account,
            kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne,
        ]
        var result: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess, let data = result as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    @discardableResult
    public static func write(_ value: String, service: String, account: String) -> Bool {
        let query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account]
        let data = Data(value.utf8)
        if SecItemUpdate(query as CFDictionary, [kSecValueData: data] as CFDictionary) == errSecSuccess { return true }
        var item = query
        item[kSecValueData] = data
        return SecItemAdd(item as CFDictionary, nil) == errSecSuccess
    }

    public static func delete(service: String, account: String) {
        let query: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrAccount: account]
        SecItemDelete(query as CFDictionary)
    }
}
