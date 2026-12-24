//! Whether a volume has room for the files a peer offers (G-84, 2026-12-07; Swift `TransferRoom` in `DMFileTransfer`). The
//! receiver keeps a margin free beyond the offer's size, so that a transfer never fills the disk. The size comes from the peer:
//! an offer near `u64::MAX` has no room, and the addition must not wrap. When the free space cannot be read, the offer is
//! taken (the write fails later if the disk really is full).

// parity: P-transfer-room
/// Bytes kept free beyond the offer.
pub const MARGIN: u64 = 64 << 20;

/// True when `free` bytes (`None`: unknown) leave room for an offer of `bytes`.
pub fn has_room(bytes: u64, free: Option<u64>) -> bool {
    let Some(free) = free else { return true };
    bytes.checked_add(MARGIN).is_some_and(|needed| free > needed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_margin_stays_free() {
        assert!(has_room(100, Some(MARGIN + 101)));
        assert!(!has_room(100, Some(MARGIN + 100)));
        assert!(!has_room(u64::MAX, Some(u64::MAX)));
        assert!(has_room(u64::MAX, None));
    }
}
