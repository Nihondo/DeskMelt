//! What the user sees of a file transfer of this client (`DMFileTransfer`'s `FileTransferUpdate` and the Mac client's transfer
//! row): the `TransferUpdate` a window shows, made from what `dm_core::file_transfer_endpoint` reports. The transfers
//! themselves (offers, chunks, acknowledgements, the queue) are the endpoint's; the connection owns one
//! (`connection::FileTag` says what each transfer is for).

use dm_core::file_transfer_endpoint::FileTransferUpdate;
pub use dm_core::file_transfer_endpoint::{Direction, Phase};

/// What the user sees of a transfer.
#[derive(Clone, Debug, PartialEq)]
pub struct TransferUpdate {
    /// 0 for a failure that never became a transfer.
    pub transfer_id: u32,
    /// The stream of the window the files were dropped on or dragged out of.
    pub stream_id: u32,
    pub direction: Direction,
    /// The name of the first top-level item.
    pub name: String,
    pub item_count: usize,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub phase: Phase,
}

impl TransferUpdate {
    pub fn fraction(&self) -> f64 {
        if self.total_bytes == 0 { 1.0 } else { (self.done_bytes as f64 / self.total_bytes as f64).min(1.0) }
    }

    pub fn is_final(&self) -> bool {
        matches!(self.phase, Phase::Finished(_) | Phase::Failed(_))
    }

    /// Top-level item name shown in transfer badges.
    pub fn first_item_name(items: &[dm_protocol::FileItem]) -> String {
        FileTransferUpdate::first_item_name(items)
    }

    /// What the endpoint reports of a transfer of the window of `stream_id`.
    pub fn from_endpoint(update: FileTransferUpdate, stream_id: u32) -> Self {
        Self {
            transfer_id: update.transfer_id,
            stream_id,
            direction: update.direction,
            name: update.name,
            item_count: update.item_count,
            total_bytes: update.total_bytes,
            done_bytes: update.done_bytes,
            phase: update.phase,
        }
    }

    /// A drop that failed before it became a transfer.
    pub fn failed(stream_id: u32, name: String, item_count: usize, reason: String) -> Self {
        Self {
            transfer_id: 0,
            stream_id,
            direction: Direction::Sending,
            name,
            item_count,
            total_bytes: 0,
            done_bytes: 0,
            phase: Phase::Failed(reason),
        }
    }

    /// An incoming transfer update for a drag-out.
    pub fn receiving(
        transfer_id: u32,
        stream_id: u32,
        name: String,
        item_count: usize,
        total_bytes: u64,
        done_bytes: u64,
        phase: Phase,
    ) -> Self {
        Self { transfer_id, stream_id, direction: Direction::Receiving, name, item_count, total_bytes, done_bytes, phase }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_of_the_endpoint_is_shown_on_the_window_of_its_stream() {
        let update = FileTransferUpdate {
            transfer_id: 4,
            direction: Direction::Receiving,
            purpose: dm_protocol::FilePurpose::DragOut { drag_id: 1 },
            name: "a.txt".into(),
            item_count: 1,
            total_bytes: 100,
            done_bytes: 25,
            phase: Phase::Transferring,
        };
        let shown = TransferUpdate::from_endpoint(update, 9);
        assert_eq!((shown.transfer_id, shown.stream_id, shown.direction), (4, 9, Direction::Receiving));
        assert_eq!(shown.fraction(), 0.25);
        assert!(!shown.is_final());
    }
}
