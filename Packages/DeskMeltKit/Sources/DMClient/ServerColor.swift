/// Stable palette selection for a server. Never use Swift's randomized `hashValue` for a saved identity.
// parity: P-server-color
public enum ServerColor {
    public static let count = 6

    public static func index(for hostKey: String) -> Int {
        var hash: UInt64 = 14_695_981_039_346_656_037
        for byte in hostKey.utf8 {
            hash ^= UInt64(byte)
            hash &*= 1_099_511_628_211
        }
        return Int(hash % UInt64(count))
    }
}
