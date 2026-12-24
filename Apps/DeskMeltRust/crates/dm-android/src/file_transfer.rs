//! What the app shows of file transfers (A-34): the files the user sends from a window (`Send Files…`), listed with their
//! progress until they end, and how they ended. The logic of the transfers is `dm_client_core::transfers`; this keeps the
//! reports (`WindowCommand::ShowTransfer`) of each window in a `dm_client_core::transfer_list::TransferList`, as the iPad's
//! `TransferListView` shows them (G-83 G, 2026-12-07): a row that ended goes after a few seconds, under way first, three rows
//! and a summary of the rest. Before this Android kept the last four that ended until the user dismissed them.

use std::collections::BTreeMap;
use std::time::Instant;

use dm_client_core::transfer_list::TransferList;
use dm_client_core::transfers::{Direction, Phase, TransferUpdate};
use dm_protocol::FileTransferOutcome;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TransferState {
    /// Behind earlier sends: the server has not been told.
    Queued,
    /// Offered or running.
    Active,
    /// The app there took the files.
    Dropped,
    /// The app took none: the server saved them (`detail`: the folder).
    Saved,
    Received,
    /// `detail` says why.
    Failed,
    Cancelled,
}

/// One transfer, as the stage lists it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TransferItem {
    pub window_id: u32,
    /// 0 for a send that failed before it became a transfer (nothing to cancel).
    pub transfer_id: u32,
    pub is_sending: bool,
    /// The name of the first item.
    pub name: String,
    pub item_count: u32,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub state: TransferState,
    /// The folder a `Saved` transfer went to, or the reason a `Failed` one did.
    pub detail: String,
}

impl TransferItem {
    pub fn is_finished(&self) -> bool {
        !matches!(self.state, TransferState::Queued | TransferState::Active)
    }

    fn from_update(window_id: u32, update: &TransferUpdate) -> Self {
        let (state, detail) = match &update.phase {
            Phase::Queued => (TransferState::Queued, String::new()),
            Phase::Waiting | Phase::Transferring => (TransferState::Active, String::new()),
            Phase::Finished(FileTransferOutcome::Dropped {}) => (TransferState::Dropped, String::new()),
            Phase::Finished(FileTransferOutcome::Saved { folder_name }) => (TransferState::Saved, folder_name.clone()),
            Phase::Finished(FileTransferOutcome::Received {}) => (TransferState::Received, String::new()),
            Phase::Finished(FileTransferOutcome::Failed { reason }) | Phase::Failed(reason) => (TransferState::Failed, reason.clone()),
            Phase::Finished(FileTransferOutcome::Cancelled {}) => (TransferState::Cancelled, String::new()),
        };
        Self {
            window_id,
            transfer_id: update.transfer_id,
            is_sending: update.direction == Direction::Sending,
            name: update.name.clone(),
            item_count: update.item_count as u32,
            total_bytes: update.total_bytes,
            done_bytes: update.done_bytes,
            state,
            detail,
        }
    }
}

/// The rows of a window beyond the three that are drawn: "N more transfers", and the transfers its Cancel All stops.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TransferSummary {
    pub window_id: u32,
    pub hidden_count: u32,
    pub cancellable: Vec<u32>,
}

#[derive(Default)]
pub(crate) struct TransferBoard {
    lists: BTreeMap<u32, TransferList>,
}

impl TransferBoard {
    /// A report for a transfer of `window_id`: the transfer's row is replaced, or added.
    pub(crate) fn update(&mut self, window_id: u32, update: &TransferUpdate, now: Instant) {
        self.lists.entry(window_id).or_default().show(update.clone(), now);
    }

    /// Takes out the rows whose time is up.
    pub(crate) fn remove_expired(&mut self, now: Instant) {
        for list in self.lists.values_mut() {
            list.remove_expired(now);
        }
        self.lists.retain(|_, list| !list.is_empty());
    }

    /// The rows that are drawn, window by window, in the order they are drawn in.
    pub(crate) fn items(&self) -> Vec<TransferItem> {
        self.lists.iter().flat_map(|(&window_id, list)| list.visible().into_iter().map(move |entry| TransferItem::from_update(window_id, &entry.update))).collect()
    }

    pub(crate) fn summaries(&self) -> Vec<TransferSummary> {
        self.lists.iter().filter_map(|(&window_id, list)| {
            let hidden = list.hidden().len();
            (hidden > 0).then(|| TransferSummary { window_id, hidden_count: hidden as u32, cancellable: list.hidden_to_cancel() })
        }).collect()
    }

    /// The window is no longer open here: nothing is listed for it.
    pub(crate) fn forget_window(&mut self, window_id: u32) {
        self.lists.remove(&window_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dm_client_core::transfer_list::FINAL_DISPLAY;

    fn update(id: u32, phase: Phase, done: u64) -> TransferUpdate {
        TransferUpdate { transfer_id: id, stream_id: 1, direction: Direction::Sending, name: format!("f{id}.txt"), item_count: 1, total_bytes: 100, done_bytes: done, phase }
    }

    #[test]
    fn a_transfer_is_one_entry_that_follows_its_reports_and_goes_after_it_ended() {
        let now = Instant::now();
        let mut board = TransferBoard::default();
        board.update(7, &update(1, Phase::Waiting, 0), now);
        board.update(7, &update(1, Phase::Transferring, 40), now);
        let items = board.items();
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].state, items[0].done_bytes, items[0].window_id), (TransferState::Active, 40, 7));
        board.update(7, &update(1, Phase::Finished(FileTransferOutcome::Saved { folder_name: "Downloads".into() }), 100), now);
        let items = board.items();
        assert_eq!((items[0].state, items[0].detail.as_str()), (TransferState::Saved, "Downloads"));
        assert!(items[0].is_finished());
        board.remove_expired(now + FINAL_DISPLAY);
        assert!(board.items().is_empty());
    }

    #[test]
    fn outcomes_map_to_states_and_reasons() {
        let now = Instant::now();
        let mut board = TransferBoard::default();
        board.update(1, &update(1, Phase::Queued, 0), now);
        board.update(2, &update(2, Phase::Finished(FileTransferOutcome::Dropped {}), 100), now);
        board.update(3, &update(3, Phase::Finished(FileTransferOutcome::Failed { reason: "disk full".into() }), 10), now);
        board.update(4, &update(4, Phase::Finished(FileTransferOutcome::Cancelled {}), 10), now);
        let states: Vec<_> = board.items().iter().map(|item| (item.state, item.detail.clone())).collect();
        assert_eq!(
            states,
            [
                (TransferState::Queued, String::new()),
                (TransferState::Dropped, String::new()),
                (TransferState::Failed, "disk full".into()),
                (TransferState::Cancelled, String::new()),
            ]
        );
    }

    #[test]
    fn three_rows_of_a_window_are_drawn_and_the_rest_summarized() {
        let now = Instant::now();
        let mut board = TransferBoard::default();
        board.update(1, &update(1, Phase::Finished(FileTransferOutcome::Received {}), 100), now);
        for id in 2..=5 {
            board.update(1, &update(id, Phase::Transferring, 1), now);
        }
        board.update(2, &update(9, Phase::Queued, 0), now);
        let window_one: Vec<u32> = board.items().iter().filter(|item| item.window_id == 1).map(|item| item.transfer_id).collect();
        assert_eq!(window_one, [2, 3, 4], "under way first, in the order they began");
        assert_eq!(board.summaries(), [TransferSummary { window_id: 1, hidden_count: 2, cancellable: vec![5] }]);
        board.forget_window(1);
        assert_eq!(board.items().len(), 1);
        assert!(board.summaries().is_empty());
    }
}
