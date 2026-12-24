// parity: P-transfer-room
/// Whether a volume has room for the files a peer offers (G-84, 2026-12-07; Rust `dm_core::transfer_room`). The receiver keeps
/// a margin free beyond the offer's size, so that a transfer never fills the disk. The size comes from the peer: an offer near
/// `UInt64.max` has no room, and the addition must not trap. When the free space cannot be read, the offer is taken.
public enum TransferRoom {
    /// Bytes kept free beyond the offer.
    public static let margin: UInt64 = 64 << 20

    /// True when `free` bytes (nil: unknown) leave room for an offer of `bytes`.
    public static func hasRoom(for bytes: UInt64, free: UInt64?) -> Bool {
        guard let free else { return true }
        let (needed, overflow) = bytes.addingReportingOverflow(margin)
        return !overflow && free > needed
    }
}
